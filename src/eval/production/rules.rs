//! Validate one complete instance. Edges point from an earlier operation to a later one.
use super::*;
use crate::graphics::mm;

struct Order {
    next: Vec<Vec<usize>>,
    prev: Vec<Vec<usize>>,
}

impl Order {
    fn edge(&mut self, a: usize, b: usize) {
        self.next[a].push(b);
        self.prev[b].push(a)
    }
    fn reachable(edges: &[Vec<usize>], from: usize) -> Vec<bool> {
        let mut seen = vec![false; edges.len()];
        let mut work = vec![from];
        while let Some(i) = work.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                work.extend(&edges[i])
            }
        }
        seen
    }
}

pub(super) fn bind(
    d: &Draft,
    part: &mut Part,
    program: &Program,
    bytes: &mut usize,
) -> super::super::Result<()> {
    let err = |(id, span): Site, e: &str| program.error(id, span, e);
    let n = d.steps.len();
    let mut named = HashMap::new();
    let mut trim = None;
    let mut ids = HashSet::new();
    for var in part.plans.iter().flat_map(|side| &side.variables) {
        if !ids.insert(var.id.clone()) {
            return Err(err(
                d.site,
                &format!("duplicate code or step id {}", var.id),
            ));
        }
    }
    let mut graph = Order {
        next: vec![vec![]; n + 2],
        prev: vec![vec![]; n + 2],
    };
    for (i, s) in d.steps.iter().enumerate() {
        let Key { ref id, side, .. } = s.key;
        if let Some(id) = id {
            if !ids.insert(id.clone()) {
                return Err(err(s.site, &format!("duplicate step or code id {id}")));
            }
            named.insert(id, i);
        }
        let main = n + side.index();
        match &s.key.role {
            Role::Trace => (),
            Role::Cover(_, under) => {
                if *under {
                    graph.edge(i, main)
                } else {
                    graph.edge(main, i)
                }
            }
            Role::Place(_) => {
                let &bounds = trim
                    .get_or_insert_with(|| shapes::extents(part.faces.iter().flatten()))
                    .as_ref()
                    .map_err(|e| err(s.site, e))?;
                if let Action::Place { envelope, .. } = &*s.action
                    && !encloses(bounds, *envelope)
                {
                    return Err(err(
                        s.site,
                        "rotated code frame extends beyond the blank bounds",
                    ));
                }
                graph.edge(main, i);
            }
        };
    }
    let resolve = |key: &Key, site| {
        let id = key.id.as_ref().expect("named step reference");
        let i = *named
            .get(id)
            .ok_or_else(|| err(site, &format!("unknown step {id}")))?;
        if d.steps[i].key != *key {
            return Err(err(
                site,
                &format!("step {id} has a different recipe, side or operation details"),
            ));
        }
        Ok::<_, Diagnostic>(i)
    };
    for (i, s) in d.steps.iter().enumerate() {
        for key in &s.after {
            graph.edge(resolve(key, s.site)?, i)
        }
    }
    // The two last vertices are the front and reverse main impressions.
    let mut count: Vec<_> = graph.prev.iter().map(Vec::len).collect();
    // Stable topological order also preserves declaration order for independent peers.
    let mut todo: std::collections::BTreeSet<_> = (0..n + 2).filter(|&i| count[i] == 0).collect();
    while let Some(i) = todo.pop_first() {
        for &j in &graph.next[i] {
            count[j] -= 1;
            if count[j] == 0 {
                todo.insert(j);
            }
        }
        if i < n {
            let s = &d.steps[i];
            // Repeated marks are independent unless the author supplied an edge.
            publish(s, part, bytes).map_err(|e| err(s.site, &e))?;
        }
    }
    if let Some(i) = (0..n).find(|&i| count[i] > 0) {
        let s = &d.steps[i];
        return Err(err(
            s.site,
            &format!(
                "cyclic step order involving {}",
                s.key.id.as_ref().unwrap_or(&s.key.recipe)
            ),
        ));
    }
    let mut budget = 1_000_000usize;
    let mut registries = [None, None];
    for r in &d.checks {
        let Condition::Surface {
            area,
            before,
            side,
            test,
        } = &r.kind
        else {
            continue;
        };
        budget = budget
            .checked_sub(n + d.layers[side.index()].len() + 1)
            .ok_or_else(|| err(r.site, "surface checks exceed the operation budget"))?;
        let target = before.as_ref().map(|k| resolve(k, r.site)).transpose()?;
        let positive = matches!(test, Test::Solid(_));
        // A prohibition must hold even for unordered passes that could run first.
        // Guaranteed coverage can only use passes known to run first.
        let selected =
            target.map(|t| Order::reachable(if positive { &graph.prev } else { &graph.next }, t));
        let eligible =
            |i| target != Some(i) && selected.as_ref().is_none_or(|seen| seen[i] == positive);
        // Registries borrow artwork while evidence is appended to the plans.
        let art = match side {
            Side::Front => &part.front,
            Side::Reverse => &part.reverse,
        };
        // A rule cannot give a known colorant a second alternate.
        let registry = registries[side.index()]
            .get_or_insert_with(|| crate::plates::validate(art))
            .as_mut()
            .map_err(|e| err(r.site, e))?;
        let inks: &[Ink] = match test {
            Test::Solid(ink) => std::slice::from_ref(ink),
            Test::NoInk(inks) => inks,
            Test::NoVarnish => &[],
        };
        for ink in inks {
            registry
                .register(ink, "surface check", false)
                .map_err(|e| err(r.site, &e))?
        }
        let bounds = shapes::bounds(area).map_err(|e| err(r.site, &e))?;
        let mut passes = vec![];
        if eligible(n + side.index()) && !matches!(test, Test::NoVarnish) {
            // A knockout can erase earlier draws in the main impression only.
            let mut stack = art.layers.as_slice();
            for (i, layer) in stack.iter().enumerate().rev() {
                if let Layer::Fill {
                    region,
                    color,
                    overprint: false,
                } = &**layer
                    && (region == area
                        || shapes::rectangle(region).is_ok_and(|rect| encloses(rect, bounds)))
                {
                    let clear = matches!(color,Color::Tints(tints) if tints.is_empty());
                    stack = &stack[i + usize::from(clear)..];
                    break;
                }
            }
            passes.push(Pass::Main(stack))
        }
        for (i, s) in d.steps.iter().enumerate() {
            if !eligible(i) || s.key.side != *side {
                continue;
            }
            match (&*s.action, test) {
                (
                    Action::Cover {
                        layers, ink: None, ..
                    },
                    Test::NoVarnish,
                ) if s.key.recipe == "varnish" => passes.push(Pass::Mask(layers)),
                (
                    Action::Cover {
                        layers,
                        ink: Some(ink),
                        ..
                    },
                    Test::NoInk(except),
                ) if !except.contains(ink) => passes.push(Pass::Mask(layers)),
                (
                    Action::Cover {
                        layers,
                        ink: Some(ink),
                        ..
                    },
                    Test::Solid(want),
                ) if ink == want => passes.push(Pass::Mask(layers)),
                (Action::Place { .. }, Test::NoVarnish) => (),
                (Action::Place { envelope, .. }, _) => passes.push(Pass::Later(*envelope)),
                _ => (),
            }
        }
        let id = match test {
            Test::NoInk(_) => "no_ink",
            Test::NoVarnish => "no_varnish",
            Test::Solid(_) => "solid_ink",
        };
        let before = before.as_ref().and_then(|k| k.id.clone());
        let result = verify(area, bounds, test, &passes).map_err(|e| err(r.site, &e))?;
        if let Verdict::Failed(point) = result {
            let source = err(d.site, "");
            let stage = before.as_deref().unwrap_or("completion");
            let (x, y) = mm(point);
            return Err(err(
                r.site,
                &format!(
                    "{id} failed on {side} before {stage} near ({x}, {y}) mm in an allowed order\n  part assembled at {}:{}:{}",
                    source.path.display(),
                    source.start.line,
                    source.start.column
                ),
            ));
        }
        part.plans[side.index()].checks.push(Evidence {
            id,
            before,
            bounds_mm: [mm(bounds.0), mm(bounds.1)],
            status: if matches!(result, Verdict::Passed) {
                Status::Passed
            } else {
                Status::Unverified
            },
        })
    }
    Ok(())
}

fn publish(step: &Step, p: &mut Part, bytes: &mut usize) -> Result<()> {
    let Key {
        ref recipe,
        ref id,
        side,
        ..
    } = step.key;
    let action = match &*step.action {
        Action::Trace(paths) => {
            let paths = if side.is_reverse() {
                shapes::reserve(bytes, paths)?;
                shapes::reflect(paths, &p.faces)?
            } else {
                paths.clone()
            };
            let layer = match (recipe.as_str(), id) {
                ("slit", _) | (_, None) => recipe.clone(),
                (_, Some(key)) => format!("{recipe}/{key}"),
            };
            let start = p.tracks.len();
            for path in paths {
                charge(bytes, layer.len() + size_of::<(String, Arc<Path>)>())?;
                p.tracks.push((layer.clone(), path))
            }
            Process::Trace {
                layer,
                tracks: start..p.tracks.len(),
            }
        }
        Action::Cover {
            layers,
            ink,
            under,
            needs_blend,
        } => {
            let art = p.artwork_mut(side);
            charge(bytes, size_of_val(layers.as_slice()))?;
            art.covers.push(Cover {
                needs_blend: *needs_blend,
                id: id.clone(),
                recipe: recipe.clone(),
                layers: layers.clone(),
                ink: ink.clone(),
            });
            Process::Cover {
                index: art.covers.len() - 1,
                under: *under,
                ink: ink.as_ref().map(|k| k.name.clone()),
            }
        }
        Action::Place {
            frame,
            field,
            angle,
            ..
        } => Process::Place {
            frame_mm: [mm(frame.0), mm(frame.1)],
            angle_deg: *angle as f64 / 1e6,
            field: field.clone(),
            format: "qr",
        },
    };
    let after = step.after.iter().filter_map(|k| k.id.clone()).collect();
    p.plan_mut(side).steps.push(Operation {
        recipe: recipe.clone(),
        id: id.clone(),
        after,
        action,
    });
    Ok(())
}

enum Pass<'a> {
    Main(&'a [Arc<Layer>]),
    Mask(&'a [Arc<Layer>]),
    Later(Edge),
}
enum Verdict {
    Passed,
    Failed(Point),
    Unknown,
}

fn overlaps(((x, y), (u, v)): Edge, ((l, b), (r, t)): Edge) -> bool {
    x < r && y < t && l < u && b < v
}

fn encloses(((l, b), (r, t)): Edge, ((x, y), (u, v)): Edge) -> bool {
    l <= x && b <= y && u <= r && v <= t
}

fn midpoint(((x, y), (u, v)): Edge) -> Point {
    (x.midpoint(u), y.midpoint(v))
}

// Subdivide at contour bounds. A probe represents the entire open cell only
// when all relevant fills and clips are constant there.
fn uniform(layer: &Layer, cell: Edge) -> bool {
    let constant = |region: &Region| {
        let ((x, y), (u, v)) = cell;
        if let Ok(rect) = shapes::rectangle(region) {
            return !overlaps(cell, rect) || encloses(rect, cell);
        }
        if let [path] = &region[..]
            && let [
                Segment::Arc {
                    center: (cx, cy),
                    to,
                    ..
                },
            ] = &path.segments[..]
            && path.start == *to
        {
            let d = |(a, b): Point| {
                u128::from(cx.abs_diff(a))
                    .pow(2)
                    .saturating_add(u128::from(cy.abs_diff(b)).pow(2))
            };
            let radius = d(*to);
            return d(((*cx).clamp(x, u), (*cy).clamp(y, v))) >= radius
                || [(x, y), (x, v), (u, y), (u, v)]
                    .into_iter()
                    .all(|point| d(point) <= radius);
        }
        shapes::bounds(region).is_ok_and(|b| !overlaps(cell, b))
    };
    match layer {
        Layer::Bleed { layer, .. } => uniform(layer, cell),
        Layer::Fill { region, .. } => constant(region),
        Layer::Clip(r, child) => {
            shapes::bounds(r).is_ok_and(|b| !overlaps(cell, b))
                || (constant(r) && uniform(child, cell))
        }
        Layer::Transform((1., 0., 0., 1., x, y), child) => {
            let local = |(u, v): Point| Some((u.checked_sub(*x)?, v.checked_sub(*y)?));
            local(cell.0)
                .zip(local(cell.1))
                .is_some_and(|c| uniform(child, c))
        }
        Layer::Resource(_) => false,
        Layer::Stroke { path, width, .. } => {
            let grow = width / 2 + width % 2;
            shapes::bounds(&vec![path.clone()]).is_ok_and(|((l, b), (r, t))| {
                !overlaps(
                    (
                        (l.saturating_sub(grow), b.saturating_sub(grow)),
                        (r.saturating_add(grow), t.saturating_add(grow)),
                    ),
                    cell,
                )
            })
        }
        Layer::Group { layers, opacity } => {
            *opacity == 0. || layers.iter().all(|l| uniform(l, cell))
        }
        Layer::Transform(..) => false,
    }
}

impl Pass<'_> {
    fn matches(&self, cell: Edge, test: &Test) -> Option<bool> {
        let layers = match self {
            Self::Main(l) | Self::Mask(l) => l,
            Self::Later(frame) => return (!overlaps(cell, *frame)).then_some(false),
        };
        let ((x, y), (u, v)) = cell;
        if x.abs_diff(u) < 2 || y.abs_diff(v) < 2 || !layers.iter().all(|l| uniform(l, cell)) {
            return None;
        }
        let mask = matches!(self, Self::Mask(_));
        let sample = crate::plates::sample(layers, midpoint(cell), mask).ok()?;
        if mask {
            return Some(if matches!(test, Test::Solid(_)) {
                sample.alpha == 1.
            } else {
                sample.alpha > 0.
            });
        }
        if sample.appearance.is_some() {
            return None;
        }
        Some(match test {
            Test::NoInk(allowed) => sample
                .tints
                .iter()
                .any(|(k, &v)| v > 0. && !allowed.iter().any(|a| a.name == *k)),
            Test::Solid(ink) => sample.tint(&ink.name) == 1.,
            Test::NoVarnish => false,
        })
    }
}

fn verify(area: &Region, bounds: Edge, test: &Test, passes: &[Pass<'_>]) -> Result<Verdict> {
    let ((x, y), (u, v)) = bounds;
    if x >= u || y >= v {
        return Err("a check requires a nonempty region".into());
    }
    if shapes::rectangle(area).is_err() {
        let guard = Part {
            faces: vec![area.clone()],
            ..Default::default()
        };
        crate::topology::resolve(&guard).map_err(|e| format!("invalid check region: {e}"))?;
    }
    let mut xs = vec![x, u];
    let mut ys = vec![y, v];
    let mut layers = Vec::new();
    for p in passes {
        if let Pass::Main(l) | Pass::Mask(l) = p {
            layers.extend(l.iter())
        }
    }
    let mut count = 0;
    while let Some(l) = layers.pop() {
        count += 1;
        if count > 20_000 {
            return Ok(Verdict::Unknown);
        }
        let r = match &**l {
            Layer::Bleed { layer, .. } => {
                layers.push(layer);
                continue;
            }
            Layer::Group { layers: ls, .. } => {
                layers.extend(ls);
                continue;
            }
            Layer::Clip(r, child) => {
                layers.push(child);
                r
            }
            Layer::Fill { region, .. } => region,
            _ => continue,
        };
        let Ok(b) = shapes::bounds(r) else {
            return Ok(Verdict::Unknown);
        };
        if overlaps(bounds, b) {
            xs.extend([b.0.0.max(x), b.1.0.min(u)]);
            ys.extend([b.0.1.max(y), b.1.1.min(v)]);
        }
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    if xs
        .len()
        .saturating_mul(ys.len())
        .saturating_mul(count + passes.len())
        > 500_000
    {
        return Ok(Verdict::Unknown);
    }
    let positive = matches!(test, Test::Solid(_));
    let mut status = Verdict::Passed;
    let observe = |cell| {
        let mut found = Some(false);
        for pass in passes {
            match pass.matches(cell, test) {
                Some(true) => return Some(positive),
                None => found = None,
                _ => (),
            }
        }
        found.map(|_| !positive)
    };
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            let cell = ((x[0], y[0]), (x[1], y[1]));
            if observe(cell) == Some(true) {
                continue;
            }
            let pt = midpoint(cell);
            if pt.0 > x[0]
                && pt.0 < x[1]
                && pt.1 > y[0]
                && pt.1 < y[1]
                && crate::plates::inside_region(area, pt)?
                && observe(((pt.0 - 1, pt.1 - 1), (pt.0 + 1, pt.1 + 1))) == Some(false)
            {
                return Ok(Verdict::Failed(pt));
            }
            status = Verdict::Unknown
        }
    }
    Ok(status)
}
