//! Immutable print data. All lengths are integer nanometres, angles are microdegrees.
use std::{path::PathBuf, sync::Arc};
pub type Point = (i64, i64);
pub type Region = Vec<Arc<Path>>;
pub type Matrix = (f64, f64, f64, f64, i64, i64);
pub type Axis = [f64; 3];
pub(crate) fn dot(a: Axis, b: Axis) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross([x, y, z]: Axis, [u, v, w]: Axis) -> Axis {
    [y * w - z * v, z * u - x * w, x * v - y * u]
}
pub(crate) fn sub(a: Axis, b: Axis) -> Axis {
    std::array::from_fn(|i| a[i] - b[i])
}
#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    Cubic(Point, Point, Point),
    Arc { center: Point, to: Point, ccw: bool },
}
impl Segment {
    pub fn end(&self) -> Point {
        match *self {
            Self::Line(p) | Self::Cubic(_, _, p) | Self::Arc { to: p, .. } => p,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub closed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Appearance {
    Rgb([u8; 3]),
    Lab([f64; 3]),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub name: String,
    pub alternate: Option<Appearance>,
}
pub(crate) const PROCESS: [&str; 4] = ["Cyan", "Magenta", "Yellow", "Black"];

impl Color {
    pub(crate) fn black() -> Self {
        Self::Tints(vec![(
            Ink {
                name: PROCESS[3].into(),
                alternate: None,
            },
            1.,
        )])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Color {
    Appearance(Appearance),
    Tints(Vec<(Ink, f64)>),
}
#[derive(Debug, Hash, PartialEq, Eq)]
pub enum Art {
    Variable {
        id: String,
        field: String,
    },
    Typst {
        params: Vec<(String, String)>,
        inputs: Vec<PathBuf>,
    },
    Svg,
    Raster,
    Pdf {
        page: std::num::NonZeroUsize,
    },
}
#[derive(Debug, Hash, PartialEq, Eq)]
pub struct Graphic {
    pub file: PathBuf,
    pub size: Option<Point>,
    pub art: Art,
}
#[derive(Debug)]
pub enum Layer {
    Fill {
        region: Region,
        color: Color,
        overprint: bool,
    },
    Stroke {
        path: Arc<Path>,
        color: Color,
        width: i64,
        overprint: bool,
    },
    Group {
        layers: Vec<Arc<Layer>>,
        opacity: f64,
    },
    Transform(Matrix, Arc<Layer>),
    Clip(Region, Arc<Layer>),
    Bleed {
        layer: Arc<Layer>,
        edges: Option<Region>,
        id: Option<String>,
    },
    Resource(Arc<Graphic>),
}
#[derive(Debug, Clone)]
pub struct Joint {
    pub a: usize,
    pub b: usize,
    pub angle: i64,
    pub mark: String,
}
#[derive(Clone, Debug)]
pub struct Link {
    pub joint: Joint,
    pub width: Option<i64>,
}
/// Completed material geometry. The active pose never changes the flat widths.
#[derive(Clone, Debug, Default)]
pub struct Material {
    pub thickness: i64,
    pub widths: Vec<i64>,
    pub angles: std::collections::BTreeMap<usize, i64>,
}
#[cfg(test)]
impl Material {
    pub(crate) fn ideal(count: usize) -> Self {
        Self {
            widths: vec![0; count],
            ..Self::default()
        }
    }
}
#[derive(Clone, Debug)]
pub struct Placement {
    pub key: String,
    pub origin: Point,
    pub size: Point,
}

#[derive(Clone, Debug)]
pub struct Blank {
    pub names: std::collections::BTreeMap<String, usize>,
    pub faces: Vec<Region>,
    pub joints: Vec<Joint>,
    pub material: Material,
    pub offsets: Vec<Point>,
}
#[derive(Clone, Debug)]
pub enum Check {
    Gap {
        inner: usize,
        outer: usize,
        clearance: i64,
    },
    Bond {
        inner: usize,
        outer: usize,
        region: Region,
        separation: i64,
    },
    Contact {
        face: usize,
        other: (usize, usize),
        separation: i64,
    },
}
#[derive(Debug, Clone)]
pub struct Pose {
    pub origin: [i64; 3],
    pub x: Axis,
    pub y: Axis,
}
impl Pose {
    pub(crate) fn validate_axes(&self) -> Result<(), String> {
        let (x, y) = (self.x, self.y);
        let unit_error = |a| libm::sqrt(dot(a, a)) - 1.;
        if [unit_error(x), unit_error(y), dot(x, y)]
            .iter()
            .all(|r| r.abs() <= 1e-12)
        {
            Ok(())
        } else {
            Err("root pose axes must be perpendicular unit vectors".into())
        }
    }
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            origin: [0; 3],
            x: [1., 0., 0.],
            y: [0., 1., 0.],
        }
    }
}
#[derive(Debug, Clone, Default)]
pub struct Artwork {
    pub layers: Vec<Arc<Layer>>,
    pub covers: Vec<Cover>,
}

#[derive(Debug, Clone, Default)]
pub struct Cover {
    pub needs_blend: bool,
    pub recipe: String,
    pub id: Option<String>,
    pub layers: Vec<Arc<Layer>>,
    pub ink: Option<Ink>,
}

/// The order is shared by side plans, production pages and model textures.
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Front,
    Reverse,
}

impl Side {
    pub(crate) const ALL: [Self; 2] = [Self::Front, Self::Reverse];

    pub(crate) fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn is_reverse(self) -> bool {
        self == Self::Reverse
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::Reverse => "reverse",
        }
    }
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Part {
    pub placements: Vec<Placement>,
    pub faces: Vec<Region>,
    pub joints: Vec<Joint>,
    pub material: Material,
    pub checks: Vec<Check>,
    pub tracks: Vec<(String, Arc<Path>)>,
    pub id: Option<String>,
    pub front: Artwork,
    pub reverse: Artwork,
    pub plans: [SidePlan; 2],
    pub pose: Pose,
}
#[derive(Debug, Clone, Default)]
pub struct SidePlan {
    pub steps: Vec<Operation>,
    pub checks: Vec<Evidence>,
    pub variables: Vec<Variable>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Variable {
    pub id: String,
    pub field: String,
    pub size_mm: (f64, f64),
    pub matrix_mm: crate::graphics::Transform,
    pub modules: Option<usize>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Operation {
    pub recipe: String,
    pub id: Option<String>,
    pub after: Vec<String>,
    #[serde(flatten)]
    pub action: Process,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Process {
    Trace {
        layer: String,
        #[serde(skip)]
        tracks: std::ops::Range<usize>,
    },
    Cover {
        #[serde(skip)]
        index: usize,
        under: bool,
        ink: Option<String>,
    },
    Place {
        frame_mm: [(f64, f64); 2],
        angle_deg: f64,
        field: String,
        format: &'static str,
    },
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Evidence {
    pub id: &'static str,
    pub before: Option<String>,
    pub(crate) status: crate::preflight::Status,
    pub bounds_mm: [(f64, f64); 2],
}

pub type Design = Vec<Arc<Part>>;

/// A named sequence of pages or material instances in a design.
#[derive(Debug, Clone)]
pub struct OutputGroup {
    pub name: String,
    pub range: std::ops::Range<usize>,
    pub graphic: bool,
}

/// An immutable view shared by all output paths. Material indices are local to
/// the assembly, while group ranges preserve the author's declaration order.
#[derive(Debug, Clone, Copy)]
pub struct DesignView<'a> {
    pub parts: &'a [Arc<Part>],
    pub groups: &'a [OutputGroup],
}
impl<'a> DesignView<'a> {
    pub fn materials(&self) -> &'a [Arc<Part>] {
        let count = self
            .groups
            .iter()
            .filter(|g| !g.graphic)
            .map(|g| g.range.len())
            .sum::<usize>();
        &self.parts[..count]
    }
    pub fn ordered_items(
        &self,
    ) -> impl Iterator<Item = (&'a OutputGroup, usize, &'a Arc<Part>)> + '_ {
        self.groups.iter().flat_map(move |group| {
            group
                .range
                .clone()
                .map(move |index| (group, index, &self.parts[index]))
        })
    }
}

impl Part {
    pub(crate) fn artwork(&self, side: Side) -> &Artwork {
        match side {
            Side::Front => &self.front,
            Side::Reverse => &self.reverse,
        }
    }

    pub(crate) fn artwork_mut(&mut self, side: Side) -> &mut Artwork {
        match side {
            Side::Front => &mut self.front,
            Side::Reverse => &mut self.reverse,
        }
    }

    pub fn plan(&self, side: Side) -> &SidePlan {
        &self.plans[side.index()]
    }

    pub(crate) fn plan_mut(&mut self, side: Side) -> &mut SidePlan {
        &mut self.plans[side.index()]
    }

    /// Flat views always include the front and omit a completely unused back.
    /// Physical surfaces use Side::ALL, including the unprinted reverse.
    pub(crate) fn printed_sides(&self) -> impl Iterator<Item = (Side, &Artwork)> {
        Side::ALL
            .into_iter()
            .map(|side| (side, self.artwork(side)))
            .filter(|&(side, art)| {
                side == Side::Front
                    || !art.layers.is_empty()
                    || !art.covers.is_empty()
                    || !self.plan(side).steps.is_empty()
                    || !self.plan(side).checks.is_empty()
            })
    }
    pub(crate) fn angle(&self, id: usize) -> i64 {
        self.material
            .angles
            .get(&id)
            .copied()
            .unwrap_or(self.joints[id].angle)
    }
    pub(crate) fn needs_axis(&self, id: usize) -> bool {
        self.joints[id].angle != 0 || self.angle(id) != 0 || self.material.widths[id] > 0
    }
}
