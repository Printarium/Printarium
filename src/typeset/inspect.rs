//! Inspect finished frame items. The page's own baseline defaults to its
//! bottom edge, even for multiline text, and is not a text baseline.
use super::{Snapshot, nm};
use typst::layout::{Abs, FrameItem, Point, Rect, Transform};
use typst::syntax::Span;
use typst_layout::Page;

pub(super) fn baseline(world: &Snapshot, page: &Page) -> Result<Option<i64>, String> {
    let mut line = None;
    let mut ambiguous = false;
    let mut pending = vec![(&page.frame, Transform::identity(), false)];
    while let Some((frame, parent, clipped)) = pending.pop() {
        for (pos, item) in frame.items() {
            let t = parent.pre_concat(Transform::translate(pos.x, pos.y));
            let (bounds, span) = match item {
                FrameItem::Group(group) => {
                    pending.push((
                        &group.frame,
                        t.pre_concat(group.transform),
                        clipped || group.clip.is_some(),
                    ));
                    continue;
                }
                FrameItem::Text(text) => {
                    if let Some(missing) = text.glyphs.iter().find(|glyph| glyph.id == 0) {
                        let glyph = text.text.get(missing.range()).unwrap_or("�");
                        return Err(format!(
                            "{}: missing glyph {glyph:?} in the available fonts",
                            world.location(missing.span.0)
                        ));
                    }
                    if text.text.trim().is_empty() {
                        continue;
                    }
                    if !t.ky.is_zero()
                        || t.sx.is_zero()
                        || text
                            .glyphs
                            .iter()
                            .any(|g| g.y_advance.at(text.size) != Abs::zero())
                        || *line.get_or_insert(t.ty) != t.ty
                    {
                        ambiguous = true;
                    }
                    let span = text.glyphs.first().map_or(Span::detached(), |g| g.span.0);
                    (text.bbox(), span)
                }
                FrameItem::Shape(shape, span) => (shape.bbox(true), *span),
                FrameItem::Image(_, size, span) => {
                    (Rect::from_pos_size(Point::zero(), *size), *span)
                }
                FrameItem::Link(..) | FrameItem::Tag(_) => continue,
            };
            // An enclosing rectangle alone cannot prove ink overflow after a
            // clip or an oblique transform. Leave these cases to preflight.
            if !clipped
                && t.kx.is_zero()
                && t.ky.is_zero()
                && [bounds.min, bounds.max]
                    .into_iter()
                    .any(|p| outside(p.transform(t), page))
            {
                return Err(format!(
                    "{}: Typst content overflows the page",
                    world.location(span)
                ));
            }
        }
    }
    if ambiguous {
        return Ok(None);
    }
    line.map(|top| nm(page.frame.height() - top)).transpose()
}

fn outside(p: Point, page: &Page) -> bool {
    let bleed = page.bleed;
    !bleed.left.fits(-p.x)
        || !bleed.top.fits(-p.y)
        || !(page.frame.width() + bleed.right).fits(p.x)
        || !(page.frame.height() + bleed.bottom).fits(p.y)
}
