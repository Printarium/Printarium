use super::*;

fn run(source: &str) -> Result<Prepared> {
    let entry = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/groups.pf");
    let p = crate::loader::load_with(&entry, None, &[(entry.clone(), source.into())].into())?;
    prepare(&p)
}

#[test]
fn standard_library_examples_produce_material() {
    let reference = include_str!("../../docs/pf/standard-library.md");
    for block in reference.split("```").skip(1).step_by(2) {
        if let Some(source) = block.strip_prefix("pf") {
            let job = run(source).unwrap_or_else(|e| panic!("{source}: {e}"));
            assert!(!job.view().materials().is_empty(), "{source}");
        }
    }
}

#[test]
fn parameter_defaults_are_evaluated_only_for_omitted_arguments() {
    let job = run(r#"
page(w: Length, h: Length = 1mm / 0, title: Text = text(true)): Graphic =
  require title == "true", "Wrong title"
  art.frame(size(w, h), [])
emit [page(h = 3mm, w = 7mm)]"#)
    .unwrap();
    assert_eq!(
        shapes::bounds(&job.design[0].faces[0]).unwrap().1,
        (7_000_000, 3_000_000)
    );
}

#[test]
fn mixed_groups_keep_declaration_order_and_material_contact_indices() {
    let prepared = run(r#"
blank = paper.flat((8mm, 4mm), 1mm)
part = part(blank)
page = art.frame(part.size, [])
sizes = [blank.height, part.width, blank.thickness + part.thickness]
pages = for w in sizes
  art.frame((w, page.trim[1][1]), [page.layer])
emit body = reverse(pages[1..]) + pages[..1]
emit base = [paper.add(part, checks = [fit.contact(0, "top", 0)])]
emit fly = repeat(art.frame((page.bounds[1][0], page.bleed[1][1]), []), 2)
emit top = [part]"#)
    .unwrap();
    assert_eq!(prepared.view().materials().len(), 2);
    assert_eq!(
        prepared
            .groups
            .iter()
            .map(|g| (g.name.as_str(), g.range.clone(), g.graphic))
            .collect::<Vec<_>>(),
        [
            ("body", 2..5, true),
            ("base", 0..1, false),
            ("fly", 5..7, true),
            ("top", 1..2, false)
        ]
    );
    let d = &prepared.design;
    assert!(matches!(
        d[0].checks[..],
        [ir::Check::Contact { other: (1, 0), .. }]
    ));
    assert_eq!(d[5].id.as_deref(), Some("fly-001"));
    assert_eq!(d[6].front.layers.len(), 1);
    let sizes = d[2..]
        .iter()
        .map(|p| shapes::bounds(&p.faces[0]).unwrap().1)
        .collect::<Vec<_>>();
    assert_eq!(sizes, [2, 8, 4, 8, 8].map(|w| (w * 1_000_000, 4_000_000)));
}

#[test]
fn slice_bounds_and_allocation_errors_keep_the_expression_span() {
    for (expr, reason) in [
        ("[1][..2]", "slice"),
        ("[1][1..0]", "slice"),
        ("repeat(1, 1000000000)", "memory budget"),
        ("art.frame((0mm, 1mm), [])", "positive"),
    ] {
        let src = format!("a = {expr}\nemit []");
        let d = run(&src).err().unwrap();
        assert_eq!(&src[d.span.start..d.span.end], expr);
        assert!(d.message.contains(reason), "{d}");
    }
    for (emit, reason) in [
        ("emit a = [p]\nemit b = [p][0..0]", "at least one"),
        (
            r#"emit body = [p]
emit top = [part(paper.flat(p.size), checks = [fit.contact(0,"body-001",0)])]"#,
            "physical",
        ),
    ] {
        let d = run(&format!("p=art.frame((1mm,1mm),[])\n{emit}"))
            .err()
            .unwrap();
        assert!(d.message.contains(reason), "{d}");
    }
}

#[test]
fn generic_records_choices_and_feedback_layout() {
    let input = r#"type Maybe[A] = none | some(A)
type Run(width: Length, rows: [Graphic])
page(w: Length, h: Length = 3mm): Graphic = art.frame(size(w,h), [])
unpack[A](value: Maybe[A], fallback: A): A =
  match value
    some(x) => x
    none => fallback
copies = [some(2mm), none, some(1mm)]
run = fold s = Run(1mm, []) for x in copies
  next = s.width + unpack(x, 4mm)
  g = page(next)
  Run(g.size.w, append(s.rows, g))
require run.width == 8mm and len(run.rows) == 3, "Bad accumulation"
emit rows = run.rows"#;
    let prepared = run(input).unwrap();
    let widths = prepared
        .design
        .iter()
        .map(|p| shapes::bounds(&p.faces[0]).unwrap().1.0)
        .collect::<Vec<_>>();
    assert_eq!(widths, [3_000_000, 7_000_000, 8_000_000]);
}

#[test]
fn only_selected_branches_are_evaluated() {
    let src = r#"xs = for i in range(3)
  if i == 0 or 3 / i > 0
    [art.frame((1mm, 2mm), [])]
  else
    [art.frame((1mm / 0, 2mm), [])]
empty = fold s = 1 for i in range(0)
  s / i
require empty == 1, "Wrong seed"
emit pages = concat(xs)"#;
    assert_eq!(run(src).unwrap().design.len(), 3);
    let error = run("require false, \"No room\"\nemit []").err().unwrap();
    assert!(error.message.contains("No room"));
}

#[test]
fn append_in_records_preserves_snapshots_under_the_allocation_budget() {
    let src = r#"type State(rows: [Int], previous: [Int])
push[A](xs: [A], x: A): [A] = append(xs, x)
run = fold s = State([], []) for i in 0..5000
  require len(s.rows) == i, "Length changed"
  require i == 0 or s.rows[i - 1] == i - 1, "Wrong last item"
  State(push(s.rows, i), s.rows)
require len(run.rows) == 5000 and len(run.previous) == 4999, "Snapshot changed"
fork = append(run.previous, 7000)
require fork[4999] == 7000 and run.rows[4999] == 4999, "Fork changed the source"
more = append(run.rows, 5000)
copy = for i in more
  i
require len(copy) == 5001 and copy[5000] == 5000, "Short copy"
values = fold xs = [] for i in range(5000)
  append(xs, i)
require (values + [5])[5000] == 5 and len(values) == 5000, "Concatenation changed the source"
emit [frame(size(1mm, 1mm), [])]"#;
    assert_eq!(run(src).unwrap().design.len(), 1);
    let err = run("s = append([1], 2)\nt = append(s, 3)\nv = s[2]\nemit []")
        .err()
        .unwrap();
    assert!(err.message.contains("out of bounds"));
}

#[test]
fn repeated_forks_and_unbounded_growth_stop_at_the_budget() {
    for source in [
        "s = append(range(5000), 0)\nxs = for i in 0..5000\n  append(s, i)\nemit []",
        "xs = fold s = [] for i in 0..100000000\n  append(s, i)\nemit []",
    ] {
        let err = run(source).err().unwrap();
        assert!(err.message.contains("budget"), "{err}");
    }
}
