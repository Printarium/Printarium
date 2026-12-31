//! Geometry is shared within one evaluated entry. A subgroup has its own
//! contact indices, collision sweep and budgets, so it is a separate assembly.
use crate::{
    graphics::Resources,
    ir::{Check, OutputGroup, Part},
    model::{self, Assembly},
    pm::{Export, Format},
    topology::{self, Topology},
};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    sync::Arc,
};

pub(super) struct Geometry<'a> {
    material: &'a [Arc<Part>],
    assembly: Option<Assembly<'a>>,
    flat: BTreeMap<usize, Topology>,
}

impl<'a> Geometry<'a> {
    pub fn new(material: &'a [Arc<Part>]) -> Self {
        Self {
            material,
            assembly: None,
            flat: BTreeMap::new(),
        }
    }

    pub fn check_fit(&mut self, groups: &[OutputGroup], specs: &[Export]) -> Result<bool, String> {
        if self.material.iter().all(|part| part.checks.is_empty()) {
            return Ok(false);
        }
        let solved = model::assemble(self.material)?;
        // Do not keep a mesh alive while producing flat outputs alone.
        let complete = groups
            .iter()
            .find(|g| !g.graphic && g.range == (0..self.material.len()));
        if complete.is_some_and(|group| {
            specs
                .iter()
                .any(|spec| spec.format == Format::Glb && spec.group == group.name)
        }) {
            self.assembly = Some(solved);
        } else {
            self.flat.extend(solved.topologies.into_iter().enumerate());
        }
        Ok(true)
    }

    pub fn topology(&mut self, i: usize, part: &Part) -> Result<&Topology, String> {
        if let Some(top) = self.assembly.as_ref().and_then(|a| a.topologies.get(i)) {
            return Ok(top);
        }
        Ok(match self.flat.entry(i) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(topology::resolve(part)?),
        })
    }

    pub fn model(
        &mut self,
        group: &OutputGroup,
        assets: &mut Resources,
    ) -> Result<Vec<u8>, String> {
        if group.graphic {
            return Err("glb needs a material group".into());
        }
        if group.range == (0..self.material.len()) {
            let assembly = match &self.assembly {
                Some(solved) => solved,
                None => self.assembly.insert(model::assemble(self.material)?),
            };
            return assembly.encode(assets);
        }
        let mut parts = self.material[group.range.clone()].to_vec();
        for p in &mut parts {
            if p.checks.is_empty() {
                continue;
            }
            for check in &mut Arc::make_mut(p).checks {
                if let Check::Contact { other, .. } = check {
                    if !group.range.contains(&other.0) {
                        return Err("glb group has a contact outside the selected assembly".into());
                    }
                    other.0 -= group.range.start;
                }
            }
        }
        model::assemble(&parts)?.encode(assets)
    }
}

#[test]
fn complete_glb_reuses_fit_mesh_but_subgroups_keep_contact_boundaries() {
    let sheet = Part {
        faces: vec![crate::shapes::rect((0, 0), (1_000_000, 1_000_000)).unwrap()],
        ..Part::default()
    };
    let mut sticker = sheet.clone();
    sticker.checks.push(Check::Contact {
        face: 0,
        other: (0, 0),
        separation: 0,
    });
    let parts = [Arc::new(sheet), Arc::new(sticker)];
    let mut geometry = Geometry::new(&parts);
    let group = OutputGroup {
        name: "kit".into(),
        range: 0..2,
        graphic: false,
    };
    let mut spec = Export::new("model".into(), "A".into(), group.name.clone());
    spec.format = Format::Glb;
    let before = model::ASSEMBLIES.get();
    assert!(
        geometry
            .check_fit(std::slice::from_ref(&group), &[spec])
            .unwrap()
    );
    let root = tempfile::tempdir().unwrap();
    let mut assets = Resources::new(root.path()).unwrap();
    assert_eq!(
        geometry.topology(0, &parts[0]).unwrap().bounds.1,
        (1_000_000, 1_000_000)
    );
    let bytes = geometry.model(&group, &mut assets).unwrap();
    assert!(bytes.starts_with(b"glTF"));
    assert_eq!(model::ASSEMBLIES.get() - before, 1);
    let subset = OutputGroup {
        range: 1..2,
        ..group
    };
    let error = geometry.model(&subset, &mut assets).unwrap_err();
    assert!(error.contains("outside the selected assembly"), "{error}");
}
