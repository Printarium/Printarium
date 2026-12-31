//! One GLB, independent sheet nodes, two skins and any free cut walls per face.
//! glTF is right-handed, Y-up and measured in metres.
use crate::{
    artwork::Files,
    graphics::Resources,
    ir::{Axis, Part, Side},
    pose,
    surface::{self, Surface},
    textures, topology,
};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Default)]
struct Writer {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
    edge_material: Option<usize>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
}

type Vertex = [f32; 3];
const MAX_BYTES: usize = 256 * 1024 * 1024;

fn orient([x, y, z]: Axis) -> Axis {
    [x, z, -y]
}

/// Offset along the analytic normal before rounding to the GLB coordinate grid.
fn skin(s: &Surface, offset: f64) -> Vec<Vertex> {
    s.centers
        .iter()
        .zip(&s.normals)
        .map(|(p, n)| {
            let world = std::array::from_fn(|i| p[i] + offset * n[i]);
            orient(world).map(|v| (v / 1000.) as f32)
        })
        .collect()
}

fn cross([p, q, r]: [Vertex; 3]) -> Axis {
    let sub = |a: Vertex| -> Axis { std::array::from_fn(|i| f64::from(a[i]) - f64::from(p[i])) };
    let [x, y, z] = sub(q);
    let [u, v, w] = sub(r);
    [y * w - z * v, z * u - x * w, x * v - y * u]
}

fn check_skin(s: &Surface, vertices: &[Vertex]) -> Result<(), String> {
    for tri in &s.triangles {
        let area = cross(tri.map(|i| vertices[i as usize]));
        for &i in tri {
            let n = orient(s.normals[i as usize]);
            let signed = area[0] * n[0] + area[1] * n[1] + area[2] * n[2];
            if !signed.is_finite() || signed <= 0. {
                return Err("a triangle collapsed or flipped at GLB single precision".into());
            }
        }
    }
    Ok(())
}

fn pad(bytes: &mut Vec<u8>, v: u8) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(v);
    }
}
fn chunk(out: &mut Vec<u8>, s: &[u8], tag: &[u8; 4]) {
    out.extend((s.len() as u32).to_le_bytes());
    out.extend(tag);
    out.extend(s);
}

impl Writer {
    fn view(&mut self, data: &[u8], target: Option<u32>) -> usize {
        pad(&mut self.bin, 0);
        let mut v = json!({"buffer":0,"byteOffset":self.bin.len(),"byteLength":data.len()});
        if let Some(t) = target {
            v["target"] = json!(t);
        }
        self.bin.extend(data);
        self.views.push(v);
        self.views.len() - 1
    }
    fn floats<const N: usize>(&mut self, data: &[[f32; N]], position: bool) -> usize {
        let bytes = data
            .iter()
            .flatten()
            .flat_map(|n| n.to_le_bytes())
            .collect::<Vec<u8>>();
        let view = self.view(&bytes, Some(34962));
        let mut attr = json!({"bufferView":view,"componentType":5126,"count":data.len(),"type":format!("VEC{N}")});
        if position {
            let mut lo = data[0];
            let mut hi = lo;
            for p in data {
                for i in 0..N {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            attr["min"] = json!(lo.as_slice());
            attr["max"] = json!(hi.as_slice());
        }
        self.accessors.push(attr);
        self.accessors.len() - 1
    }
    fn indices(&mut self, faces: &[[u32; 3]], back: bool) -> usize {
        let mut bytes = Vec::with_capacity(faces.len() * 12);
        for &[a, b, c] in faces {
            for i in if back { [a, c, b] } else { [a, b, c] } {
                bytes.extend(i.to_le_bytes());
            }
        }
        let id = self.view(&bytes, Some(34963));
        self.accessors.push(
            json!({"bufferView":id,"componentType":5125,"type":"SCALAR","count":faces.len()*3}),
        );
        self.accessors.len() - 1
    }
    fn material(&mut self, png: &[u8]) -> usize {
        let view = self.view(png, None);
        let id = self.images.len();
        self.images
            .push(json!({"mimeType":"image/png","bufferView":view}));
        self.textures.push(json!({"source":id,"sampler":0}));
        self.materials.push(json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":id},"metallicFactor":0,"roughnessFactor":1}}));
        self.materials.len() - 1
    }

    fn walls(
        &mut self,
        sheet: usize,
        face: usize,
        data: &Surface,
        front: &[Vertex],
        back: &[Vertex],
    ) -> Result<Value, String> {
        let mut positions = Vec::with_capacity(6 * data.walls.len());
        let mut normals = Vec::with_capacity(positions.capacity());
        let mut triangles = Vec::with_capacity(2 * data.walls.len());
        for edge in &data.walls {
            // Directed material boundary. Viewed from the front, the cut
            // wall faces right. Do not smooth normals across cut corners.
            let [a, b] = edge.map(|id| id as usize);
            // A slit crossing a bend can have non-planar quads. Its banks
            // must choose the same diagonal while retaining opposite winding.
            let reverse = data.points[a] > data.points[b];
            let (a, b) = if reverse { (b, a) } else { (a, b) };
            for mut tri in [[front[a], back[a], back[b]], [front[a], back[b], front[b]]] {
                if reverse {
                    tri.swap(1, 2);
                }
                let n = cross(tri);
                let len = libm::sqrt(n.iter().map(|v| v * v).sum());
                if !len.is_finite() || len == 0. {
                    return Err("a cut wall collapsed at GLB single precision".into());
                }
                let first = positions.len() as u32;
                positions.extend(tri);
                normals.extend([n.map(|v| (v / len) as f32); 3]);
                triangles.push([first, first + 1, first + 2]);
            }
        }
        let position = self.floats(&positions, true);
        let normal = self.floats(&normals, false);
        let indices = self.indices(&triangles, false);
        let material = *self.edge_material.get_or_insert_with(|| {
            self.materials
                .push(json!({"name":"cut","pbrMetallicRoughness":{
                    "baseColorFactor":[0.8,0.8,0.8,1.0],"metallicFactor":0,"roughnessFactor":1
                }}));
            self.materials.len() - 1
        });
        Ok(json!({
            "attributes":{"POSITION":position,"NORMAL":normal},
            "indices":indices,"material":material,"mode":4,
            "extras":{"sheet":sheet,"face":face,"side":"edge"}
        }))
    }

    fn sheet(
        &mut self,
        i: usize,
        item: &Part,
        surfaces: &[Surface],
        map: textures::Map,
        images: [Vec<u8>; 2],
    ) -> Result<(), String> {
        let mats = images.map(|png| self.material(&png));
        let mut primitives = Vec::new();
        let thickness = item.material.thickness as f64 / 1e6;
        for (face, data) in surfaces.iter().enumerate() {
            let front = skin(data, thickness * 0.5);
            check_skin(data, &front)?;
            let position_front = self.floats(&front, true);
            let reverse = (thickness > 0.).then(|| skin(data, -thickness * 0.5));
            let position_reverse = if let Some(back) = &reverse {
                check_skin(data, back)?;
                if front.iter().zip(back).any(|(a, b)| a == b) {
                    return Err("material thickness collapsed at GLB single precision".into());
                }
                self.floats(back, true)
            } else {
                position_front
            };
            for (side, material) in Side::ALL.into_iter().zip(mats) {
                let back = side.is_reverse();
                let position = if back {
                    position_reverse
                } else {
                    position_front
                };
                let ns = data
                    .normals
                    .iter()
                    .map(|&n| orient(n).map(|v| if back { -v as f32 } else { v as f32 }))
                    .collect::<Vec<_>>();
                let normals = self.floats(&ns, false);
                let uv = data
                    .points
                    .iter()
                    .map(|&p| {
                        let [u, v] = map.uv(p, side);
                        [u as f32, (1. - v) as f32]
                    })
                    .collect::<Vec<_>>();
                let tex = self.floats(&uv, false);
                let indices = self.indices(&data.triangles, back);
                primitives.push(json!({
                    "attributes":{"POSITION":position,"NORMAL":normals,"TEXCOORD_0":tex},
                    "indices":indices,"material":material,"mode":4,
                    "extras":{"sheet":i,"face":face,"side":side}
                }));
            }
            if let Some(back) = &reverse
                && !data.walls.is_empty()
            {
                primitives.push(self.walls(i, face, data, &front, back)?);
            }
            if self.bin.len() > MAX_BYTES {
                return Err("model buffer exceeds 256 MiB".into());
            }
        }
        self.meshes.push(json!({"primitives":primitives}));
        self.nodes.push(
            json!({"name":format!("sheet-{i:03}"),"mesh":i,"extras":{"thicknessMm":thickness}}),
        );
        Ok(())
    }
    fn encode(mut self, zero_thickness: bool) -> Result<Vec<u8>, String> {
        let root = json!({
            "asset":{"version":"2.0","generator":"Printarium","extras":{"zeroThickness":zero_thickness,"units":"m","preview":"sRGB approximation"}},
            "scene":0,"scenes":[{"nodes":(0..self.nodes.len()).collect::<Vec<_>>()}],
            "nodes":self.nodes,"meshes":self.meshes,"materials":self.materials,
            "images":self.images,"textures":self.textures,"samplers":[{"wrapS":33071,"wrapT":33071,"minFilter":9729,"magFilter":9729}],
            "accessors":self.accessors,"bufferViews":self.views,"buffers":[{"byteLength":self.bin.len()}],
        });
        let mut header = serde_json::to_vec(&root).map_err(|e| e.to_string())?;
        pad(&mut header, b' ');
        pad(&mut self.bin, 0);
        let size = u32::try_from(header.len() + self.bin.len() + 28)
            .map_err(|_| "GLB size exceeds the format limit")?;
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend(size.to_le_bytes());
        chunk(&mut out, &header, b"JSON");
        chunk(&mut out, &self.bin, b"BIN\0");
        verify(&out, &root, &self.bin)?;
        Ok(out)
    }
}

fn verify(bytes: &[u8], expected: &Value, bin: &[u8]) -> Result<(), String> {
    let num = |n| u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap()) as usize;
    if bytes.len() < 28
        || &bytes[..4] != b"glTF"
        || num(4) != 2
        || num(8) != bytes.len()
        || &bytes[16..20] != b"JSON"
    {
        return Err("invalid GLB header".into());
    }
    let end = 20 + num(12);
    if end + 8 > bytes.len()
        || &bytes[end + 4..end + 8] != b"BIN\0"
        || num(end) != bin.len()
        || &bytes[end + 8..] != bin
    {
        return Err("GLB buffer verification failed".into());
    }
    let data: Value = serde_json::from_slice(&bytes[20..end]).map_err(|e| e.to_string())?;
    if data != *expected {
        return Err("GLB metadata changed on readback".into());
    }
    for v in data["bufferViews"]
        .as_array()
        .ok_or("GLB has no buffer views")?
    {
        let n = v["byteOffset"]
            .as_u64()
            .ok_or("GLB buffer view has no byte offset")?;
        let len = v["byteLength"]
            .as_u64()
            .ok_or("GLB buffer view has no byte length")?;
        if n % 4 != 0 || len == 0 || n + len > bin.len() as u64 {
            return Err("GLB buffer view out of bounds".into());
        }
    }
    Ok(())
}

/// Share the same developed surfaces between fit checks and model export.
pub(crate) struct Assembly<'a> {
    design: &'a [Arc<Part>],
    pub topologies: Vec<topology::Topology>,
    surfaces: Vec<Vec<surface::Surface>>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static ASSEMBLIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn assemble(design: &[Arc<Part>]) -> Result<Assembly<'_>, String> {
    #[cfg(test)]
    ASSEMBLIES.set(ASSEMBLIES.get() + 1);
    // Validate every assembly before sampling any artwork.
    let geometry = design
        .iter()
        .map(|s| {
            let top = topology::resolve(s)?;
            let poses = pose::solve(s, &top)?;
            Ok::<_, String>((top, poses))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // Cache exactly the geometry that fit checks and the export share, within
    // the GLB buffer budget (positions, normals, UV pairs and u32 indices).
    let mut surfaces = Vec::with_capacity(design.len());
    let mut remaining = MAX_BYTES;
    for (i, (top, poses)) in geometry.iter().enumerate() {
        let mut faces = Vec::with_capacity(poses.len());
        let thick = design[i].material.thickness > 0;
        for face in 0..poses.len() {
            let data = surface::build(&design[i], top, poses, face)
                .map_err(|e| format!("sheet {i} face {face}: {e}"))?;
            if data.points.is_empty() || data.triangles.is_empty() {
                return Err("mesh is empty".into());
            }
            // The two skins share positions only at zero thickness. Each
            // wall uses six flat-shaded vertices with one index per vertex.
            let position_words = if thick { 6 } else { 3 };
            let words = data.points.len() * (position_words + 2 * (3 + 2))
                + data.triangles.len() * 2 * 3
                + if thick {
                    data.walls.len() * 6 * (3 + 3 + 1)
                } else {
                    0
                };
            remaining = remaining
                .checked_sub(4 * words)
                .ok_or("model buffer exceeds 256 MiB")?;
            faces.push(data);
        }
        surface::check_seams(&design[i], &faces).map_err(|e| format!("sheet {i}: {e}"))?;
        surfaces.push(faces);
    }
    crate::fit::validate(design, &geometry, &surfaces)?;
    crate::collision::validate(design, &surfaces)?;
    let topologies = geometry.into_iter().map(|(top, _)| top).collect();
    Ok(Assembly {
        design,
        topologies,
        surfaces,
    })
}

pub fn build(design: &[Arc<Part>], assets: &mut Resources) -> Result<Files, String> {
    Ok(vec![(
        "model.glb".into(),
        assemble(design)?.encode(assets)?,
    )])
}

impl Assembly<'_> {
    pub(crate) fn encode(&self, assets: &mut Resources) -> Result<Vec<u8>, String> {
        let mut writer = Writer::default();
        let mut remaining = textures::PIXEL_BUDGET;
        for (i, (sheet, top)) in self.design.iter().zip(&self.topologies).enumerate() {
            let map = textures::Map::new(top.bounds)?;
            let mut images = [Vec::new(), Vec::new()];
            map.sample(sheet, assets, &mut remaining, false, |side, _, png| {
                images[side.index()] = png;
            })?;
            writer
                .sheet(i, sheet, &self.surfaces[i], map, images)
                .map_err(|e| format!("sheet {i}: {e}"))?;
        }
        let zero_thickness = self.design.iter().all(|s| s.material.thickness == 0);
        writer.encode(zero_thickness)
    }
}
