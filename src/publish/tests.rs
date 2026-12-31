use super::*;
fn files(v: &[u8]) -> Vec<(String, Vec<u8>)> {
    vec![
        ("print/A.pdf".into(), v.to_vec()),
        ("tool/B.pdf".into(), b"cut".to_vec()),
    ]
}
#[test]
fn no_writes_on_plan_and_clean_replacement() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("out");
    let changes = publish(&p, "a", &[], &files(b"a"), true).unwrap();
    assert_eq!(changes["added"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_dir(t.path()).unwrap().count(), 0);
    publish(&p, "a", &[], &files(b"a"), false).unwrap();
    let mut next = files(b"b");
    next.pop();
    let delta = publish(&p, "a", &[], &next, false).unwrap();
    assert_eq!(delta["modified"], json!(["print/A.pdf"]));
    assert_eq!(delta["removed"], json!(["tool/B.pdf"]));
    assert!(!p.join("tool").exists());
    assert!(publish(&p, "b", &[], &files(b"c"), false).is_err());
    assert_eq!(fs::read(p.join("print/A.pdf")).unwrap(), b"b");
}
#[test]
fn rejects_collisions_and_overlapping_inputs() {
    for bad in [
        "../foo", "C:/test", "/root", "a/./b", "a/../b", "nul.pdf", "a\\b", "a//b", "a.",
    ] {
        assert!(validate_names(&[(bad.into(), vec![])]).is_err(), "{bad}");
    }
    for pair in [
        ["abc", "ABC"],
        ["A/b", "a"],
        ["a", "A/b"],
        ["Café", "Cafe\u{301}"],
    ] {
        assert!(validate_names(&pair.map(|s| (s.into(), vec![]))).is_err());
    }
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("data");
    assert!(publish(&p, "a", &[p.join("missing.pdf")], &files(b"ok"), false).is_err());
}
#[test]
fn preserve_changes_and_unrecognized_material() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("out");
    publish(&p, "a", &[], &files(b"a"), false).unwrap();
    let note = p.join("my notes");
    fs::write(&note, "keep").unwrap();
    assert!(publish(&p, "a", &[], &files(b"b"), false).is_err());
    assert_eq!(fs::read_to_string(&note).unwrap(), "keep");
    fs::remove_file(note).unwrap();
    let a = p.join("print/A.pdf");
    fs::write(&a, "hand edit").unwrap();
    assert!(publish(&p, "a", &[], &files(b"c"), false).is_err());
    assert_eq!(fs::read_to_string(a).unwrap(), "hand edit");
}
#[test]
fn transaction_recovers_on_either_side_of_switch() {
    for finished in [true, false] {
        let t = tempfile::tempdir().unwrap();
        let state = t.path();
        let p = state.join("delivery");
        let mut old = Snapshot {
            files: [
                ("print/A.pdf".into(), digest(b"a")),
                ("tool/B.pdf".into(), digest(b"cut")),
            ]
            .into(),
            ..Default::default()
        };
        let mut new = Snapshot {
            files: old.files.clone(),
            ..Default::default()
        };
        new.files.insert("print/A.pdf".into(), digest(b"b"));
        stage(&state.join("backup"), &files(b"a"), false, &mut old).unwrap();
        stage(&state.join("stage"), &files(b"b"), false, &mut new).unwrap();
        write_new(&state.join("index"), &serde_json::to_vec(&old).unwrap()).unwrap();
        write_new(
            &state.join("transaction"),
            &serde_json::to_vec(&new).unwrap(),
        )
        .unwrap();
        if finished {
            fs::rename(state.join("stage"), &p).unwrap()
        }
        recover(state, &p).unwrap();
        if finished { new } else { old }.verify(&p, &[]).unwrap();
    }
}
#[test]
fn archive_reopens_and_keeps_modified_input() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("pack.zip");
    for v in [b"one", b"two"] {
        publish(&path, "pack", &[], &files(v), false).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut b = vec![];
        zip.by_name("print/A.pdf")
            .unwrap()
            .read_to_end(&mut b)
            .unwrap();
        assert_eq!(b, v)
    }
    fs::write(&path, b"hand edit").unwrap();
    assert!(publish(&path, "pack", &[], &files(b"xyz"), false).is_err());
    assert_eq!(fs::read(path).unwrap(), b"hand edit");
}
#[test]
fn hard_link_to_input_is_never_adopted() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("out");
    let input = root.path().join("source");
    fs::write(&input, b"test").unwrap();
    publish(&dest, "p", &[], &files(b"test"), false).unwrap();
    let p = dest.join("print/A.pdf");
    fs::remove_file(&p).unwrap();
    fs::hard_link(&input, p).unwrap();
    assert!(publish(&dest, "p", &[input], &files(b"new"), false).is_err());
}

#[test]
fn no_state_or_subdirectories_inside_a_package() {
    let root = tempfile::tempdir().unwrap();
    let out = root.path().join("nested/first/delivery");
    publish(&out, "p", &[], &files(b"a"), false).unwrap();
    for plan in [true, false] {
        assert!(publish(&out.join("print/review/out"), "b", &[], &files(b"a"), plan).is_err());
        assert!(publish(&out.join("send.zip"), "b", &[], &files(b"a"), plan).is_err());
    }
    assert!(!out.join("print/review").exists());
    assert!(!out.join(".prtm").exists());
    publish(&out, "p", &[], &files(b"b"), false).unwrap();
}

#[test]
fn lock_conflict_and_pre_journal_failure_do_not_poison_output() {
    let t = tempfile::tempdir().unwrap();
    let out = t.path().join("delivery");
    publish(&out, "p", &[], &files(b"a"), false).unwrap();
    let state = state_path(&out);
    let lock = acquire(&state, &[]).unwrap();
    assert!(
        publish(&out, "p", &[], &files(b"b"), false)
            .unwrap_err()
            .to_string()
            .contains("lock")
    );
    drop(lock);
    fs::create_dir(state.join("stage")).unwrap();
    fs::write(state.join("stage/partial"), b"incomplete").unwrap();
    fs::write(state.join("next"), b"{").unwrap();
    publish(&out, "p", &[], &files(b"b"), false).unwrap();
    assert_eq!(fs::read(out.join("print/A.pdf")).unwrap(), b"b");
    assert_eq!(
        fs::read(state.join("interrupted-1/stage/partial")).unwrap(),
        b"incomplete"
    );
    assert!(!state.join("stage").exists());
}

#[test]
fn reject_redirected_private_or_public_locations() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as link;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as link;
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("real");
    fs::create_dir(&real).unwrap();
    let alias = root.path().join("alias");
    if let Err(e) = link(&real, &alias) {
        if cfg!(windows) && e.raw_os_error() == Some(1314) {
            return;
        }
        panic!("{e}");
    }
    let data = files(b"b");
    assert!(publish(&alias.join("out"), "p", &[], &data, false).is_err());
    link(&real, root.path().join(".prtm")).unwrap();
    assert!(publish(&root.path().join("out"), "p", &[], &data, true).is_err());
    assert!(publish(&root.path().join("out"), "p", &[], &data, false).is_err());
    assert_eq!(fs::read_dir(real).unwrap().count(), 0);
}

#[test]
fn fingerprints_notice_replaced_or_new_resources() {
    let root = tempfile::tempdir().unwrap();
    let paths = [
        root.path().join("entry.pf"),
        root.path().join("missing.png"),
    ];
    fs::write(&paths[0], b"let a").unwrap();
    let before = fingerprints(&paths).unwrap();
    fs::write(&paths[0], b"let b").unwrap();
    assert_ne!(before, fingerprints(&paths).unwrap());
    fs::write(&paths[0], b"let a").unwrap();
    fs::write(&paths[1], b"a").unwrap();
    assert_ne!(before, fingerprints(&paths).unwrap());
}
