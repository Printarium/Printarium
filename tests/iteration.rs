use printarium::{check, diagnostic::Diagnostic, eval, graphics::Resources, ir::Design, loader};
use std::path::Path;

fn program(text: &str) -> Result<loader::Program, Diagnostic> {
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/iteration.pf");
    loader::load_with(&entry, None, &[(entry.clone(), text.into())].into())
}

fn run(source: &str) -> Result<Design, Diagnostic> {
    eval::evaluate(&program(source)?)
}

#[test]
fn scalar_inputs_bind_once_in_the_entry_scope() {
    let p = program(
        r#"
input copies: Int = 2
input w: Length = 35mm
input prefix: Text = "tag"
input offset: Angle = -90deg
input visible: Bool = false
input scale: Real = 1.0
tile = part(paper.flat((w * scale, 40mm)))
groups = for i in range(copies)
  if i == 0 or (visible and offset == 0deg)
    [instance(prefix + text(i), tile)]
  else
    []
emit concat(groups)"#,
    )
    .unwrap();
    let default = eval::evaluate(&p).unwrap();
    assert_eq!(default.len(), 1);
    assert_eq!(default[0].id.as_deref(), Some("tag0"));
    let args = [
        ("w", "72pt"),
        ("scale", "2.0"),
        ("prefix", r#""名""#),
        ("offset", "0deg"),
        ("visible", "true"),
    ]
    .map(|(k, v)| (k.into(), v.into()))
    .into();
    let design = eval::prepare_with(&p, Resources::new(&p.root).unwrap(), None, &args)
        .unwrap()
        .design;
    assert_eq!(design.len(), 2);
    assert_eq!(design[1].id.as_deref(), Some("名1"));
    assert_eq!(design[0].faces[0][0].segments[0].end(), (50_800_000, 0));
    for (key, v) in [
        ("lang", "0"),
        ("copies", "0.5"),
        ("w", "3"),
        ("visible", "1"),
        ("prefix", "hidden"),
        ("offset", "1pt"),
        ("scale", "1"),
        ("copies", "3 + 2"),
    ] {
        assert!(
            check::with_bindings(&p, &[(key.into(), v.into())].into()).is_err(),
            "{key}={v}"
        );
    }
}

#[test]
fn nesting_brackets_and_filters_preserve_order() {
    let result = run(r#"
groups = for n in [-1, 0, 1]
  if n != 0
    x = 6 / n
    [x, x + 1]
  else
    []
rows = for y in concat(groups)
  for x in range(2)
    y * 10 + x
empty = for n in range(0)
  8 / 0
xs = [0] + concat(rows) + empty + [9]
piece = part(flat(size(5mm, 5mm)))
emit for x in xs
  instance(text(x), piece)
"#)
    .unwrap();
    let ids: Vec<_> = result.iter().map(|p| p.id.as_deref().unwrap()).collect();
    assert_eq!(
        ids,
        ["0", "-60", "-59", "-50", "-49", "60", "61", "70", "71", "9"]
    );
}

#[test]
fn empty_ranges_are_checked_and_loops_are_lexical() {
    for body in [
        "input n: Real = 1",
        "input n: Int = 1 + 1",
        "input n: Text = 1",
        "input n: Int = 1\nn = 2",
        "v = for i in range(0)\n  [1mm, true]",
        "v = for i in range(1mm)\n  i",
        "v = for i in range(5.0)\n  i",
        "v = for i in range(1)\n  if 1\n    i\n  else\n    0",
        "v = for i in range(1)\n  x = i",
        "v = for i in range(1)\n  i\nz = i",
        "v = for i in range(1)\n  x = i\n  x\nz = x",
        "v = for x in []\n  x",
        "v = for x in 3\n  x",
    ] {
        assert!(
            program(&format!("{body}\nemit []"))
                .and_then(|p| check::check(&p))
                .is_err(),
            "{body}"
        );
    }
    let invalid = run("emit for i in range(0)\n  part(flat(size(5mm,5mm)))").unwrap_err();
    assert!(invalid.message.contains("at least one part"));
}

#[test]
fn failure_reports_iteration_without_disclosing_array_values() {
    let p = program(
        r#"v = for s in ["private"]
  for i in [2,3,4,5]
    8 / (4 - i)
emit []"#,
    )
    .unwrap();
    let err = eval::evaluate(&p).unwrap_err();
    assert_eq!(
        &p.modules[0].source[err.span.start..err.span.end],
        "8 / (4 - i)"
    );
    assert!(err.message.contains("index 2") && err.message.contains("index 0"));
    assert!(!err.message.contains("private"));
    let repeat = run(r#"a = instance("A", part(paper.flat((1mm,1mm))))
emit for i in range(2)
  a"#)
    .unwrap_err();
    assert!(repeat.message.contains("indices 0 and 1"));
}

#[test]
fn huge_filtered_ranges_stop_at_the_shared_budget() {
    let err = run("a = range(999999999)\nemit []").unwrap_err();
    assert!(err.message.contains("budget"), "{err}");
}

#[test]
fn bleed_id_is_local_to_a_side_and_cannot_nest() {
    let card = r#"b = paper.flat((30mm,40mm))
ink = draw.fill(b.region,color.black())
red = draw.bleed(ink, id = "rim")
emit [part(b, front = [red], reverse = [red])]"#;
    run(card).unwrap();
    for bad in [
        "red, red",
        "draw.bleed(draw.group([red]))",
        "draw.bleed(ink, edges = [])",
    ] {
        assert!(
            run(&card.replace("front = [red]", &format!("front = [{bad}]"))).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn independent_marks_can_repeat_but_named_references_must_be_unique() {
    let source = r#"b = paper.flat((30mm,40mm))
a = finish.varnish(b.region, id = "a")
c = finish.varnish(b.region, id = "c")
middle = finish.cover("glue",finish.solid(b.region), id = "middle")
emit [part(b, marks = [step.after(c,middle), step.after(middle,a), a])]"#;
    run(source).unwrap();
    let version =
        |steps| run(&source.replace("step.after(c,middle), step.after(middle,a), a", steps));
    version("a, c").unwrap();
    version("a, finish.varnish(b.region)").unwrap();
    assert!(version("a, a").unwrap_err().message.contains("duplicate"));
}
