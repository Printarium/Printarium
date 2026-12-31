use super::*;

#[test]
fn pm_completes_the_current_slot_and_skips_assigned_fields() {
    let dir = tempfile::tempdir().unwrap();
    let pf = "input enabled: Bool = true\ninput take: Length = 6mm\ninput title: Text = \"Lac Bleu\"\nemit labels = [frame(size(2mm, 3mm), [])]";
    std::fs::write(dir.path().join("label.pf"), pf).unwrap();
    let complete = |tail: &str| {
        probe(
            dir.path(),
            "Printarium.pm",
            &format!("entry \"Label Set\" \"label.pf\"\n{tail}"),
            "completion",
        )
    };
    assert!(complete("  // label§").is_null());
    assert!(complete("  title = \"Layer §name\"").is_null());
    assert_eq!(labels(&complete("  enabled = §")), ["true", "false"]);
    assert_eq!(labels(&complete("  take = §")), ["6mm"]);
    assert_eq!(labels(&complete("  title = §")), ["\"Lac Bleu\""]);
    assert_eq!(
        labels(&complete("  enabled = false\n  §")),
        ["take", "title"]
    );
    assert_eq!(labels(&complete("export cards §")), ["from"]);
    assert_eq!(
        labels(&complete("export \"cards.pdf\" from §")),
        ["\"Label Set\""]
    );
    assert_eq!(
        labels(&complete("export cards from \"Label Set\".§")),
        ["labels"]
    );
    assert!(
        labels(&complete(
            "export cards from \"Label Set\".labels\n  take art §"
        ))
        .iter()
        .all(|x| *x != "art")
    );
    assert!(
        !labels(&complete(
            "export cards from \"Label Set\".labels\n  format pdf\n  §"
        ))
        .contains(&"format")
    );
}

#[test]
fn pm_selectors_and_mappings_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let pf = "stock = flat(size(80mm, 50mm))\nedge = path(point(5mm, 5mm), [line(point(12mm, 5mm))])\ncard = part(stock, marks = [trace(\"kisscut\", [edge])])\nemit cards = [instance(\"pass\", card), instance(\"second pass\", card)]";
    std::fs::write(dir.path().join("card.pf"), pf).unwrap();
    let query = |tail: &str| {
        probe(
            dir.path(),
            "Printarium.pm",
            &format!("entry Main \"card.pf\"\nexport set from Main.cards\n  {tail}"),
            "completion",
        )
    };
    assert!(labels(&query("take §")).contains(&"kisscut"));
    let map = query("map §");
    assert!(labels(&map).contains(&"kisscut"));
    assert!(!labels(&map).contains(&"layer"));
    assert_eq!(labels(&query("part §")), ["pass", "\"second pass\""]);
    assert!(labels(&query("map kisscut §")).contains(&"layer"));
    assert!(!labels(&query("map kisscut layer \"Cut\" §")).contains(&"layer"));
    assert_eq!(labels(&query("map kisscut layer §")), ["\"kisscut\""]);
    assert!(labels(&query("map kisscut process §")).contains(&"\"Structural.Cutting\""));
}

#[test]
fn pm_export_entry_and_group_share_a_spelling_but_not_a_target() {
    let dir = tempfile::tempdir().unwrap();
    let pf = dir.path().join("card.pf");
    std::fs::write(&pf, "emit card = [frame(size(2mm, 3mm), [])]").unwrap();
    let run = |line: &str, method| {
        probe(
            dir.path(),
            "Printarium.pm",
            &format!("entry card \"card.pf\"\n{line}"),
            method,
        )
    };
    let target = run("export card from card.ca§rd", "definition");
    assert_eq!(target["uri"], uri(&pf));
    assert_eq!(target["range"]["start"], json!({"line":0,"character":5}));
    let refs = run("export card from ca§rd.card", "references");
    assert_eq!(refs.as_array().unwrap().len(), 2);
}
