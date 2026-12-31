use std::fmt::{self, Display, Formatter};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ty {
    Atom(&'static str),
    Array(Box<Ty>),
    Tuple(Vec<Ty>),
    // Identified by defining module and declared name, never by field shape.
    Named(usize, String, Vec<Ty>),
    Param(usize),
    // Empty sequences and generic constructors may need a contextual type.
    Hole,
}

use Ty::*;

impl Display for Ty {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Atom(s) => f.write_str(s),
            Array(t) => write!(f, "[{t}]"),
            Tuple(items) => {
                f.write_str("(")?;
                for (i, t) in items.iter().enumerate() {
                    if i != 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{t}")?;
                }
                f.write_str(")")
            }
            Named(_, name, args) => {
                f.write_str(name)?;
                if !args.is_empty() {
                    f.write_str("[")?;
                    for (i, t) in args.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "{t}")?;
                    }
                    f.write_str("]")?;
                }
                Ok(())
            }
            Param(i) => write!(f, "T{i}"),
            Hole => f.write_str("?"),
        }
    }
}

impl Ty {
    /// Public PF types for both the checker and the editor.
    pub fn names() -> impl Iterator<Item = &'static str> {
        [
            "Bool",
            "Text",
            "Int",
            "Real",
            "Length",
            "Angle",
            "Point",
            "Size",
            "Point3",
            "Axis",
            "Pose",
            "Matrix",
            "Region",
            "Segment",
            "Path",
            "Joint",
            "Blank",
            "Check",
            "Part",
            "Step",
            "Side",
            "Coverage",
            "CodeFormat",
            "Layer",
            "Graphic",
            "Color",
            "Ink",
            "Panel",
            "Seam",
            "Face",
            "Tile",
            "Placement",
        ]
        .into_iter()
    }

    pub fn input(&self) -> bool {
        self.numeric() || matches!(self, Atom("Text" | "Bool"))
    }

    pub fn array(t: Ty) -> Self {
        Array(Box::new(t))
    }

    pub fn named(name: &str) -> Option<Self> {
        let length = Atom("Length");
        let real = Atom("Real");
        let axis = || Tuple(vec![real.clone(); 3]);
        let point3 = || Tuple(vec![length.clone(); 3]);
        Some(match name {
            "Point3" => point3(),
            "Axis" => axis(),
            "Pose" => Tuple(vec![point3(), axis(), axis()]),
            "Matrix" => Tuple(vec![
                real.clone(),
                real.clone(),
                real.clone(),
                real,
                length.clone(),
                length,
            ]),
            "Region" => Self::array(Atom("Path")),
            _ => Atom(Self::names().find(|&ty| ty == name)?),
        })
    }

    /// Infer the type arguments of a top-level signature without mutating the
    /// caller's type parameters. Empty arrays leave holes until more is known.
    pub fn infer(&self, actual: &Ty, args: &mut [Ty]) -> Option<()> {
        match (self, actual) {
            (_, Hole) => Some(()),
            (Param(i), t) => {
                args[*i] = args[*i].merge(t)?;
                Some(())
            }
            (Array(a), Array(b)) => a.infer(b, args),
            (Named(m, n, ts), Named(p, q, us)) if m == p && n == q => {
                for (a, b) in ts.iter().zip(us) {
                    a.infer(b, args)?;
                }
                Some(())
            }
            (Tuple(ts), Tuple(us)) if ts.len() == us.len() => {
                for (a, b) in ts.iter().zip(us) {
                    a.infer(b, args)?;
                }
                Some(())
            }
            _ => self.merge(actual).map(drop),
        }
    }
    pub fn instantiate(&self, args: &[Ty]) -> Option<Ty> {
        fn apply(ty: &Ty, args: &[Ty], left: &mut usize) -> Option<Ty> {
            *left = left.checked_sub(1)?;
            Some(match ty {
                Param(i) => {
                    let t = args.get(*i)?;
                    *left = left.checked_sub(t.size() - 1)?;
                    t.clone()
                }
                Named(id, name, items) => Named(
                    *id,
                    name.clone(),
                    items
                        .iter()
                        .map(|t| apply(t, args, left))
                        .collect::<Option<_>>()?,
                ),
                Tuple(items) => Tuple(
                    items
                        .iter()
                        .map(|t| apply(t, args, left))
                        .collect::<Option<_>>()?,
                ),
                Array(t) => Ty::array(apply(t, args, left)?),
                _ => ty.clone(),
            })
        }
        apply(self, args, &mut 4096)
    }

    pub fn number(s: &str) -> Self {
        if s.ends_with("mm") || s.ends_with("pt") {
            Atom("Length")
        } else if s.ends_with("deg") {
            Atom("Angle")
        } else if s.contains(['.', 'e', 'E']) {
            Atom("Real")
        } else {
            Atom("Int")
        }
    }

    pub fn numeric(&self) -> bool {
        matches!(self, Atom("Int" | "Real" | "Length" | "Angle"))
    }

    pub fn binary(&self, op: &str, rhs: &Ty) -> Option<Self> {
        let same = self == rhs;
        let scalar = |t: &Ty| matches!(t, Atom("Int" | "Real"));
        let quantity = |t: &Ty| matches!(t, Atom("Length" | "Angle"));
        match op {
            "+" if matches!(self, Array(_)) && matches!(rhs, Array(_)) => self.merge(rhs),
            "+" if same && self == &Atom("Text") => Some(Atom("Text")),
            "+" | "-" if same && self.numeric() => Some(self.clone()),
            "*" | "/" if same && scalar(self) => Some(self.clone()),
            "*" | "/" if quantity(self) && scalar(rhs) => Some(self.clone()),
            "*" if scalar(self) && quantity(rhs) => Some(rhs.clone()),
            "/" if same && quantity(self) => Some(Atom("Real")),
            "%" if same && self == &Atom("Int") => Some(Atom("Int")),
            "==" | "!=" if same && matches!(self, Atom("Bool" | "Text" | "Point" | "Size")) => {
                Some(Atom("Bool"))
            }
            "<" | "<=" | ">" | ">=" | "==" | "!=" if same && self.numeric() => Some(Atom("Bool")),
            "&&" | "||" if same && self == &Atom("Bool") => Some(Atom("Bool")),
            _ => None,
        }
    }

    pub fn merge(&self, other: &Ty) -> Option<Self> {
        match (self, other) {
            (Hole, t) | (t, Hole) => Some(t.clone()),
            (Array(l), Array(r)) => l.merge(r).map(Self::array),
            (Tuple(l), Tuple(r)) if l.len() == r.len() => l
                .iter()
                .zip(r)
                .map(|(a, b)| a.merge(b))
                .collect::<Option<_>>()
                .map(Tuple),
            (v @ Atom("Point" | "Size"), Tuple(ts)) | (Tuple(ts), v @ Atom("Point" | "Size"))
                if ts.as_slice() == [Atom("Length"), Atom("Length")] =>
            {
                Some(v.clone())
            }
            (Named(i, n, ts), Named(j, m, us)) if i == j && n == m && ts.len() == us.len() => {
                let args = ts
                    .iter()
                    .zip(us)
                    .map(|(a, b)| a.merge(b))
                    .collect::<Option<_>>()?;
                Some(Named(*i, n.clone(), args))
            }
            _ if self == other => Some(self.clone()),
            _ => None,
        }
    }

    pub fn resolved(&self) -> bool {
        match self {
            Hole => false,
            Atom(_) | Param(_) => true,
            Array(element) => element.resolved(),
            Tuple(ts) | Named(_, _, ts) => ts.iter().all(Ty::resolved),
        }
    }

    // Deeply nested let-bindings can synthesize types far larger than the source.
    pub fn depth(&self) -> usize {
        1 + match self {
            Array(element) => element.depth(),
            Tuple(ts) | Named(_, _, ts) => ts.iter().map(Ty::depth).max().unwrap_or(0),
            _ => 0,
        }
    }

    pub fn size(&self) -> usize {
        1 + match self {
            Array(element) => element.size(),
            Tuple(ts) | Named(_, _, ts) => ts.iter().map(Ty::size).sum(),
            _ => 0,
        }
    }
}
