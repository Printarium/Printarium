//! A single, unambiguous typo among the completions legal at this site.
use super::{Buffers, Issue, Path, Span};
use crate::loader::{self, Program};
use crate::lsp::{features, marks, workspace::Workspace};
use crate::syntax::lexer::{Tag, lex};

// PF identifiers and bare PM keys are ASCII. Accept a single insertion,
// deletion, substitution or adjacent transposition, or a case-only change.
fn near(old: &str, new: &str) -> bool {
    if old == new || !new.is_ascii() || new.starts_with('"') {
        return false;
    }
    if old.eq_ignore_ascii_case(new) {
        return true;
    }
    if old.len() < 2 || old.len().abs_diff(new.len()) > 1 {
        return false;
    }
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if a.len() != b.len() {
        return a[i + usize::from(a.len() > b.len())..] == b[i + usize::from(b.len() > a.len())..];
    }
    a[i + 1..] == b[i + 1..]
        || i + 1 < a.len() && a[i] == b[i + 1] && b[i] == a[i + 1] && a[i + 2..] == b[i + 2..]
}

fn pf_target(source: &str, site: Span, issue: &Issue) -> Option<(Span, &'static [u64])> {
    let kinds = match issue {
        Issue::Function(_) => &[3, 20, 22][..],
        Issue::Parameter | Issue::Field => &[5][..],
        Issue::Undefined(_) => &[6, 20][..],
        Issue::Type(_) => &[13, 22, 25][..],
        Issue::ScalarInput => &[25][..],
        _ => return None,
    };
    // A field or qualified name can include a receiver and a dot.
    let tokens = lex(&source[site.start..site.end]).ok()?;
    let word = tokens.iter().rev().find(|t| t.tag != Tag::Eof)?;
    let span = Span {
        start: site.start + word.span.start,
        end: site.start + word.span.end,
    };
    (word.tag == Tag::Name).then_some((span, kinds))
}

pub(super) fn suggest(
    path: &Path,
    root: Option<&Path>,
    buffers: &Buffers,
    source: &str,
    site: Span,
    issue: &Issue,
    program: &mut Option<Program>,
) -> Option<(Span, String)> {
    let pm = path.extension().is_some_and(|e| e == "pm");
    let ws = Workspace::default();
    let (edit, kinds, items) = if pm {
        let old = &source[site.start..site.end];
        if !matches!(issue, Issue::PmName) || old.starts_with('"') || old.is_empty() {
            return None;
        }
        (
            site,
            &[14][..],
            marks::answer(
                &ws,
                path,
                source,
                site.start,
                "textDocument/completion",
                buffers,
            ),
        )
    } else {
        let (edit, kinds) = pf_target(source, site, issue)?;
        if program.is_none() {
            *program = Some(loader::load_document(path, root, buffers).ok()?);
        }
        let items = features::answer(
            &ws,
            "textDocument/completion",
            source,
            edit.start,
            program.as_ref(),
        );
        (edit, kinds, items)
    };
    let mut options = items.as_array()?.iter().filter_map(|c| {
        let label = c["label"].as_str()?;
        (kinds.contains(&c["kind"].as_u64()?) && near(&source[edit.start..edit.end], label))
            .then_some(label)
    });
    let name = options.next()?;
    if options.any(|other| other != name) {
        return None;
    }
    Some((edit, name.to_owned()))
}
