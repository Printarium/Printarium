//! Print-specific editor queries. These inspect the current buffer without
//! evaluating a design, loading artwork, or applying an output profile.
use super::{
    features,
    outline::Lines,
    semantic,
    workspace::{byte, range},
};
use crate::{
    ast::Span,
    check, eval,
    loader::Program,
    syntax::{
        self,
        lexer::{Tag, layout},
    },
};
use serde_json::{Value, json};

/// Only a direct hex argument is editable. In particular, spot names, filenames,
/// computed strings and calls to locally defined functions are not swatches.
fn swatches(source: &str) -> Vec<(Span, [u8; 3])> {
    if !source.contains("\"#") {
        return vec![];
    }
    let Ok(tokens) = layout(source) else {
        return vec![];
    };
    let file = syntax::parse(source).ok();
    let local = |name: &str| {
        file.as_ref().is_some_and(|f| {
            f.functions.iter().any(|v| v.name == name)
                || f.types.iter().any(|v| v.name == name)
                || f.imports.iter().any(|i| i.alias == name)
        })
    };
    let rgb = !local("rgb");
    let spot = !local("spot");
    let module = !file
        .as_ref()
        .is_some_and(|f| f.imports.iter().any(|i| i.alias == "color"));
    let mut out = vec![];
    let mut stack = vec![];
    for (i, t) in tokens.iter().enumerate() {
        match t.text {
            "(" | "[" => {
                let name = i.checked_sub(1).map(|j| tokens[j].text);
                let qualified = i >= 2 && tokens[i - 2].text == ".";
                let index = match name {
                    Some("rgb")
                        if (!qualified && rgb)
                            || (qualified && i >= 3 && module && tokens[i - 3].text == "color") =>
                    {
                        Some(0)
                    }
                    Some("spot") if !qualified && spot => Some(1),
                    _ => None,
                };
                stack.push((index.filter(|_| t.text == "("), 0, i + 1))
            }
            ")" | "]" => {
                stack.pop();
            }
            "," => {
                if let Some((_, arg, start)) = stack.last_mut() {
                    *arg += 1;
                    *start = i + 1;
                }
            }
            _ if t.tag == Tag::String && t.text.len() == 9 && t.text.starts_with("\"#") => {
                let Some(&(Some(hex), arg, start)) = stack.last() else {
                    continue;
                };
                let named =
                    i == start + 2 && tokens[start].text == "hex" && tokens[start + 1].text == "=";
                let direct = i == start && hex == arg;
                if (named || direct)
                    && tokens
                        .get(i + 1)
                        .is_some_and(|n| matches!(n.text, "," | ")" | ""))
                    && let Ok(bytes) = eval::rgb_bytes(&t.text[1..8])
                {
                    out.push((
                        Span {
                            start: t.span.start + 1,
                            end: t.span.end - 1,
                        },
                        bytes,
                    ));
                }
            }
            _ => {}
        }
    }
    out
}

pub(super) fn colors(source: &str, params: &Value, present: bool) -> Value {
    let lines = Lines::new(source);
    let mut results = vec![];
    for (span, bytes) in swatches(source) {
        let range = lines.range(span);
        if present {
            if range != params["range"] {
                continue;
            }
            let color = &params["color"];
            let channel = |name: &str| {
                color[name]
                    .as_f64()
                    .filter(|v| (0.0..=1.0).contains(v))
                    .map(|v| (255.0 * v).round() as u8)
            };
            if let (Some(r), Some(g), Some(b)) = (channel("red"), channel("green"), channel("blue"))
            {
                let hex = format!("#{r:02X}{g:02X}{b:02X}");
                results.push(json!({"label":hex,"textEdit":{"range":range,"newText":hex}}));
            }
            break;
        } else {
            let [r, g, b] = bytes.map(|v| f64::from(v) / 255.0);
            results.push(json!({"range":range,"color":{"red":r,"green":g,"blue":b,"alpha":1.0}}));
        }
    }
    Value::Array(results)
}

fn decimal(n: f64) -> String {
    format!("{n:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

pub(super) fn quantity(source: &str, at: usize, pm: bool) -> Option<Value> {
    let tokens = semantic::scan(source, pm);
    let i = tokens.partition_point(|t| t.span.end < at);
    let t = tokens.get(i)?;
    if t.tag != Tag::Number || at < t.span.start {
        return None;
    }
    let mut span = t.span;
    let negative = i > 0
        && tokens[i - 1].text == "-"
        && (i == 1
            || matches!(
                tokens[i - 2].text,
                "=" | "(" | "[" | "," | "+" | "-" | "*" | "/" | ".." | "=>"
            ));
    if negative {
        span.start = tokens[i - 1].span.start
    }
    let literal = if negative {
        format!("-{}", t.text)
    } else {
        t.text.to_owned()
    };
    use crate::units::{Quantity, quantity};
    let detail = match quantity(&literal).ok()?? {
        Quantity::Angle(n) => {
            let angle = n as f64 / 1e6;
            format!(
                "Angle · {}° ≈ {} rad · {} turns",
                decimal(angle),
                decimal(angle.to_radians()),
                decimal(angle / 360.)
            )
        }
        Quantity::Length(nm) => {
            let mm = nm as f64 / 1e6;
            format!(
                "Length · {} mm · {} pt · {} in\n{nm} nm",
                decimal(mm),
                decimal(mm * 72. / 25.4),
                decimal(mm / 25.4)
            )
        }
    };
    Some(json!({"contents":{"kind":"plaintext","value":detail},"range":range(source,span)}))
}

// Only inferred bindings need a type hint. Suppress explicit inputs, function
// parameters, synthetic repair tokens and names outside the requested range.
pub(super) fn inlay(source: &str, program: Option<&Program>, params: &Value) -> Value {
    let Some(p) = program else { return json!([]) };
    let tokens = semantic::scan(&p.modules[0].source, false);
    let start = byte(source, &params["range"]["start"]).unwrap_or(0);
    let end = byte(source, &params["range"]["end"]).unwrap_or(source.len());
    let types = check::binding_types(p);
    let lines = Lines::new(source);
    let mut items = vec![];
    for (t, _, site) in features::bindings(&tokens, Some(p)) {
        if !(start..=end).contains(&t.span.end)
            || source.get(t.span.start..t.span.end) != Some(t.text)
        {
            continue;
        }
        let i = tokens.partition_point(|q| q.span.start < t.span.start);
        if tokens.get(i + 1).is_some_and(|q| q.text == ":") {
            continue;
        }
        if let Some(ty) = types.get(&(site, t.text.to_owned())) {
            items.push((
                t.span.end,
                json!({"kind":1,"position":lines.position(t.span.end),"label":format!(": {ty}")}),
            ));
        }
    }
    items.sort_unstable_by_key(|(offset, _)| *offset);
    Value::Array(items.into_iter().map(|(_, hint)| hint).collect())
}
