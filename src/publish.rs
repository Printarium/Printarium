//! One private snapshot and one transaction per package. No metadata in the delivery.
use crate::loader::{asset_path, folded};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

type Result<T> = io::Result<T>;

fn invalid(msg: &str) -> io::Error {
    io::Error::other(msg)
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn redirected(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

// try_exists follows symlinks and reports a dangling link as absent.
fn present(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if redirected(&m) => Err(invalid("output contains a link or redirection")),
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || redirected(&meta) {
        return Err(invalid("expected an output directory without redirections"));
    }
    Ok(())
}

fn ensure_directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => directory(path),
        Err(e) => Err(e),
    }
}

// Canonicalize the nearest existing ancestor so missing artwork and new output
// directories participate in overlap checks without requiring a file to exist.
fn physical(path: &Path) -> Result<PathBuf> {
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut path = path;
    loop {
        match fs::canonicalize(path) {
            Ok(mut prefix) => {
                prefix.extend(suffix.into_iter().rev());
                return Ok(prefix);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound && path.file_name().is_some() => {
                suffix.push(path.file_name().unwrap().to_owned());
                path = path.parent().unwrap();
            }
            Err(e) => return Err(e),
        }
    }
}

fn key(path: &Path) -> PathBuf {
    path.iter().map(|p| folded(&p.to_string_lossy())).collect()
}

fn state_path(dest: &Path) -> PathBuf {
    dest.parent()
        .unwrap()
        .join(".prtm")
        .join(digest(key(dest).to_string_lossy().as_bytes()))
}

// Check every existing ancestor before creating any directory. A nested build
// would leave a private snapshot and an untracked file in the outer delivery.
fn destination(out: &Path, inputs: &[PathBuf]) -> Result<PathBuf> {
    let mut dest = PathBuf::new();
    for part in std::path::absolute(out)?.components() {
        match part {
            Component::CurDir => continue,
            Component::ParentDir => {
                dest.pop();
            }
            Component::Normal(name) if folded(&name.to_string_lossy()) == ".prtm" => {
                return Err(invalid("reserved output location"));
            }
            _ => dest.push(part),
        }
    }
    if dest.parent().is_none() {
        return Err(invalid("choose an output below the filesystem root"));
    }
    for dir in dest
        .ancestors()
        .skip(1)
        .take_while(|d| d.parent().is_some())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let state = state_path(dir);
        if present(state.parent().unwrap())? && present(&state)? {
            return Err(invalid("cannot publish inside another managed output"));
        }
        if present(dir)? {
            directory(dir)?;
        }
    }
    let state = state_path(&dest);
    for p in [state.parent().unwrap(), &state] {
        if present(p)? {
            directory(p)?;
        }
    }
    if present(&dest)? && !archive(&dest) {
        directory(&dest)?;
    }
    let canonical = key(&physical(&dest)?);
    let private = key(&physical(&state)?);
    for path in inputs {
        let p = key(&physical(&std::path::absolute(path)?)?);
        if p.starts_with(&canonical) || canonical.starts_with(&p) || p.starts_with(&private) {
            return Err(invalid("input and output paths overlap"));
        }
    }
    Ok(dest)
}

fn regular(path: &Path, inputs: &[PathBuf]) -> Result<File> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || redirected(&meta) {
        return Err(invalid("output contains a link or a non-regular file"));
    }
    for input in inputs {
        if input.try_exists()? && same_file::is_same_file(path, input)? {
            return Err(invalid("input and output refer to the same file"));
        }
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file()
        || same_file::Handle::from_file(file.try_clone()?)? != same_file::Handle::from_path(path)?
    {
        return Err(invalid("file changed during publication"));
    }
    Ok(file)
}

type Index = BTreeMap<String, String>;
#[derive(serde::Serialize, serde::Deserialize, Default, PartialEq)]
struct Snapshot {
    owner: String,
    files: Index,
    zip: Option<String>,
}

fn archive(p: &Path) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip"))
}
fn hash_file(p: &Path, inputs: &[PathBuf]) -> Result<String> {
    let mut h = Sha256::new();
    io::copy(&mut regular(p, inputs)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

fn inspect(dir: &Path, inputs: &[PathBuf]) -> Result<Index> {
    fn walk(base: &Path, dir: &Path, inputs: &[PathBuf], index: &mut Index) -> Result<()> {
        directory(dir)?;
        let mut empty = true;
        for e in fs::read_dir(dir)? {
            empty = false;
            let e = e?;
            let path = e.path();
            if e.file_type()?.is_dir() {
                walk(base, &path, inputs, index)?;
            } else {
                let name = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_str()
                    .ok_or_else(|| invalid("invalid output name"))?
                    .replace('\\', "/");
                index.insert(name, hash_file(&path, inputs)?);
            }
        }
        if empty && base != dir {
            return Err(invalid("unknown empty directory in output"));
        }
        Ok(())
    }
    let mut index = Index::new();
    walk(dir, dir, inputs, &mut index)?;
    Ok(index)
}

impl Snapshot {
    fn load(path: &Path) -> Result<Self> {
        if path.try_exists()? {
            Ok(serde_json::from_reader(regular(path, &[])?)?)
        } else {
            Ok(Self::default())
        }
    }
    fn verify(&self, path: &Path, inputs: &[PathBuf]) -> Result<()> {
        let matches = if let Some(zip) = &self.zip {
            hash_file(path, inputs)? == *zip
        } else {
            inspect(path, inputs)? == self.files
        };
        if matches {
            Ok(())
        } else {
            Err(invalid(
                "unknown or modified output. Preserve edits and choose another --out",
            ))
        }
    }
    fn delta(&self, next: &Self) -> serde_json::Value {
        let changed = |a: &Index, b: &Index| {
            a.keys()
                .filter(|n| !b.contains_key(*n))
                .cloned()
                .collect::<Vec<_>>()
        };
        json!({"added":changed(&next.files,&self.files),"removed":changed(&self.files,&next.files),
            "modified":next.files.iter().filter_map(|(n,h)|self.files.get(n).filter(|old|*old!=h).map(|_|n)).collect::<Vec<_>>()})
    }
}

fn write_new(p: &Path, data: &[u8]) -> Result<()> {
    let mut file = File::create_new(p)?;
    file.write_all(data)?;
    file.sync_all()
}
fn discard(path: &Path, snapshot: &Snapshot) -> Result<()> {
    snapshot.verify(path, &[])?;
    if snapshot.zip.is_some() {
        fs::remove_file(path)
    } else {
        fs::remove_dir_all(path)
    }
}

fn stage(path: &Path, files: &[(String, Vec<u8>)], zip: bool, next: &mut Snapshot) -> Result<()> {
    if zip {
        let mut z = zip::ZipWriter::new(File::create_new(path)?);
        for (name, bytes) in files {
            z.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )?;
            z.write_all(bytes)?;
        }
        z.finish()?.sync_all()?;
        let mut z = zip::ZipArchive::new(File::open(path)?)?;
        for (name, bytes) in files {
            let mut data = Vec::new();
            z.by_name(name)?.read_to_end(&mut data)?;
            if data != *bytes {
                return Err(invalid("invalid ZIP member"));
            }
        }
        next.zip = Some(hash_file(path, &[])?);
    } else {
        fs::create_dir(path)?;
        for (name, bytes) in files {
            let f = path.join(name);
            let mut dir = path.to_owned();
            for component in name.split('/').take(name.matches('/').count()) {
                dir.push(component);
                ensure_directory(&dir)?;
            }
            write_new(&f, bytes)?;
        }
    }
    next.verify(path, &[])
}

// Only the last successful snapshot owns the destination. The next snapshot
// becomes the journal in one rename, then the index in another. An interrupted
// write before the journal never authorizes deleting an unknown file.
fn recover(state: &Path, dest: &Path) -> Result<()> {
    let index = state.join("index");
    let journal = state.join("transaction");
    let pending = state.join("next");
    let backup = state.join("backup");
    let stage = state.join("stage");
    if !present(&journal)? {
        if present(&backup)? {
            return Err(invalid("unclaimed backup. Inspect both packages"));
        }
        if present(&stage)? || present(&pending)? {
            if present(&pending)?
                && let Ok(snapshot) = Snapshot::load(&pending)
                && snapshot.verify(&stage, &[]).is_ok()
            {
                discard(&stage, &snapshot)?;
                return fs::remove_file(&pending);
            }
            // Missing proof of ownership or a partial write. Keep the bytes
            // for inspection but free both names for the next transaction.
            for n in 1..=4096 {
                let saved = state.join(format!("interrupted-{n}"));
                match fs::create_dir(&saved) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e),
                }
                for p in [&stage, &pending] {
                    if present(p)? {
                        fs::rename(p, saved.join(p.file_name().unwrap()))?;
                    }
                }
                return Ok(());
            }
            return Err(invalid(
                "too many interrupted builds. Inspect the private state",
            ));
        }
        return Ok(());
    }
    let old = Snapshot::load(&index)?;
    let new = Snapshot::load(&journal)?;
    if present(dest)? && !present(&stage)? && new.verify(dest, &[]).is_ok() {
        if present(&backup)? {
            discard(&backup, &old)?;
        }
        return fs::rename(journal, index);
    }
    if present(&backup)? {
        if present(dest)? {
            return Err(invalid("ambiguous recovery. Inspect both packages"));
        }
        old.verify(&backup, &[])?;
        fs::rename(&backup, dest)?;
    }
    if present(&stage)? {
        discard(&stage, &new)?;
    } else if present(dest)? {
        old.verify(dest, &[])?;
    }
    fs::remove_file(journal)
}

pub fn validate_names(files: &[(String, Vec<u8>)]) -> Result<()> {
    let mut seen = crate::loader::PathSet::default();
    for (name, _) in files {
        if name
            .split('/')
            .any(|s| matches!(s, "." | "..") || folded(s) == ".prtm")
            || asset_path(Path::new("root"), name).is_err()
        {
            return Err(invalid(&format!("invalid package path {name}")));
        }
        let p = Path::new(name);
        if seen.paths.contains(p) {
            return Err(invalid(&format!("duplicate package path {name}")));
        }
        seen.record(p).map_err(|e| invalid(&e))?;
    }
    Ok(())
}

fn fingerprints(inputs: &[PathBuf]) -> Result<Vec<Option<String>>> {
    inputs
        .iter()
        .map(|p| {
            if present(p)? {
                hash_file(p, &[]).map(Some)
            } else {
                Ok(None)
            }
        })
        .collect()
}

fn acquire(state: &Path, inputs: &[PathBuf]) -> Result<File> {
    for component in state
        .ancestors()
        .take_while(|p| p.parent().is_some())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if !present(component)? {
            ensure_directory(component)?;
        } else {
            directory(component)?;
        }
    }
    let path = state.join("lock");
    let lock = match File::create_new(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => regular(&path, inputs)?,
        Err(e) => return Err(e),
    };
    lock.try_lock()
        .map_err(|_| invalid("another build holds the publication lock"))?;
    Ok(lock)
}

pub fn publish(
    out: &Path,
    owner: &str,
    inputs: &[PathBuf],
    files: &[(String, Vec<u8>)],
    plan: bool,
) -> Result<serde_json::Value> {
    validate_names(files)?;
    let dest = destination(out, inputs)?;
    let state = state_path(&dest);
    let journal = state.join("transaction");
    let _lock = if plan {
        if present(&journal)? {
            return Err(invalid(
                "interrupted publication needs recovery before planning",
            ));
        }
        None
    } else {
        let lock = acquire(&state, inputs)?;
        recover(&state, &dest)?;
        Some(lock)
    };
    let old = Snapshot::load(&state.join("index"))?;
    if !old.owner.is_empty() && old.owner != owner {
        return Err(invalid(
            "output belongs to a different project, view or selection",
        ));
    }
    let exists = present(&dest)?;
    if exists {
        old.verify(&dest, inputs)?;
    }
    let mut next = Snapshot {
        owner: owner.into(),
        files: files.iter().map(|(n, b)| (n.clone(), digest(b))).collect(),
        zip: None,
    };
    let changes = old.delta(&next);
    if plan || exists && old.files == next.files && !old.owner.is_empty() {
        return Ok(changes);
    }
    let before = fingerprints(inputs)?;
    let tmp = state.join("stage");
    let pending = state.join("next");
    let result = (|| {
        stage(&tmp, files, archive(&dest), &mut next)?;
        write_new(&pending, &serde_json::to_vec(&next)?)?;
        fs::rename(&pending, &journal)?;
        destination(&dest, inputs)?;
        next.verify(&tmp, &[])?;
        if exists {
            old.verify(&dest, inputs)?;
        } else if present(&dest)? {
            return Err(invalid("output changed during the build"));
        }
        if before != fingerprints(inputs)? {
            return Err(invalid("input changed during publication"));
        }
        if exists && !archive(&dest) {
            fs::rename(&dest, state.join("backup"))?;
        }
        // Same-volume replacement leaves an existing ZIP visible until the
        // new file takes its name. Never remove the old archive first.
        fs::rename(&tmp, &dest)
    })();
    recover(&state, &dest)?;
    result?;
    Ok(changes)
}

#[cfg(test)]
mod tests;
