//! Strict SVG import. Both vector exports and the preview share the same
//! resolved paths and viewport. Only the outer map changes SVG's Y direction.
use crate::graphics::{Transform, mm};
use crate::ir::Point;
use usvg::{ImageHrefResolver, Options, Tree};

mod input;
mod pdf;
#[cfg(test)]
mod tests;

#[derive(Debug)]
pub struct Svg {
    pub size: Point,
    pub tree: Tree,
}

pub fn parse(bytes: &[u8], size: Option<Point>) -> Result<Svg, String> {
    let (size, xml) = input::normalize(bytes, size)?;
    // No filesystem or data URI resolution even if the input grammar changes.
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = Tree::from_str(&xml, &options).map_err(|e| format!("could not parse SVG: {e}"))?;
    Ok(Svg { size, tree })
}

impl Svg {
    /// CSS pixel coordinates to local PF millimetres.
    pub fn to_mm(&self) -> Transform {
        let (w, h) = mm(self.size);
        let px = self.tree.size();
        [
            w / f64::from(px.width()),
            0.,
            0.,
            -h / f64::from(px.height()),
            0.,
            h,
        ]
    }

    /// Nested SVG retains the viewport clip, including for "slice" alignment.
    /// Use a distinct id per placement to avoid collisions among clip paths.
    pub fn fragment(&self, id: usize) -> String {
        let [sx, _, _, sy, _, h] = self.to_mm();
        let svg = self.tree.to_string(&usvg::WriteOptions {
            id_prefix: Some(format!("pfsvg{id}_")),
            indent: usvg::Indent::None,
            ..Default::default()
        });
        format!(r#"<g transform="matrix({sx} 0 0 {sy} 0 {h})">{svg}</g>"#)
    }
}
