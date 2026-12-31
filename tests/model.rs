//! Consume the published GLB through standard glTF buffers, accessors,
//! materials and image views, independently of Printarium's mesh builder.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn run(entry: &str, out: &Path, target: &str) -> Output {
    let path = Path::new(entry);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_prtm"));
    cmd.arg("build");
    if path.is_absolute() {
        cmd.arg(path);
    } else {
        cmd.current_dir("tests/fixtures")
            .arg("--entry")
            .arg(path.file_stem().unwrap());
    }
    cmd.args(["--view", target, "--out"])
        .arg(out)
        .output()
        .unwrap()
}

fn build(entry: &str, out: &Path, target: &str) -> PathBuf {
    let result = run(entry, out, target);
    assert!(
        result.status.success(),
        "{entry} {target}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    out.to_owned()
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn index(value: &Value) -> usize {
    value.as_u64().unwrap().try_into().unwrap()
}

type Xyz = [f64; 3];

struct Face {
    points: Vec<Xyz>,
    uv: Vec<[f64; 2]>,
    triangles: Vec<[usize; 3]>,
    normals: Vec<Xyz>,
    area: f64,
    image: Option<usize>,
}

struct Model {
    faces: BTreeMap<(usize, usize, bool), Face>,
    walls: BTreeMap<(usize, usize), Face>,
    thickness: BTreeMap<usize, f64>,
    images: Vec<Vec<u8>>,
}

fn view<'a>(gltf: &Value, bin: &'a [u8], id: usize) -> &'a [u8] {
    let view = &gltf["bufferViews"][id];
    assert_eq!(view["buffer"], 0);
    let start = view["byteOffset"].as_u64().unwrap_or(0) as usize;
    assert_eq!(start % 4, 0);
    &bin[start..start + index(&view["byteLength"])]
}

fn words<const N: usize>(gltf: &Value, bin: &[u8], id: &Value) -> Vec<[u32; N]> {
    let accessor = &gltf["accessors"][index(id)];
    assert_eq!(accessor["type"], ["", "SCALAR", "VEC2", "VEC3"][N]);
    assert_eq!(accessor["componentType"], if N == 1 { 5125 } else { 5126 });
    assert!(!accessor["normalized"].as_bool().unwrap_or(false));
    let view_id = index(&accessor["bufferView"]);
    let data = view(gltf, bin, view_id);
    let start = accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = gltf["bufferViews"][view_id]["byteStride"]
        .as_u64()
        .map_or(4 * N, |v| v as usize);
    assert!(stride >= N * 4 && stride.is_multiple_of(4) && start.is_multiple_of(4));
    let count = index(&accessor["count"]);
    assert!(count > 0 && start + (count - 1) * stride + 4 * N <= data.len());
    (0..count)
        .map(|i| std::array::from_fn(|j| word(data, start + i * stride + 4 * j)))
        .collect()
}

fn floats<const N: usize>(gltf: &Value, bin: &[u8], id: &Value) -> Vec<[f64; N]> {
    words::<N>(gltf, bin, id)
        .into_iter()
        .map(|row| {
            row.map(|v| {
                let n = f32::from_bits(v);
                assert!(n.is_finite());
                f64::from(n)
            })
        })
        .collect()
}

fn sub(a: Xyz, b: Xyz) -> Xyz {
    std::array::from_fn(|i| a[i] - b[i])
}
fn near(a: Xyz, b: Xyz) {
    assert!(sub(a, b).iter().all(|v| v.abs() < 0.0001), "{a:?} vs {b:?}");
}

impl Face {
    fn read(gltf: &Value, bin: &[u8], primitive: &Value) -> Self {
        assert_eq!(primitive["mode"].as_u64().unwrap_or(4), 4);
        let attributes = &primitive["attributes"];
        let points = floats::<3>(gltf, bin, &attributes["POSITION"]);
        let normals = floats::<3>(gltf, bin, &attributes["NORMAL"]);
        let wall = primitive["extras"]["side"] == "edge";
        let uv = if wall {
            assert!(attributes.get("TEXCOORD_0").is_none());
            Vec::new()
        } else {
            let uv = floats::<2>(gltf, bin, &attributes["TEXCOORD_0"]);
            assert_eq!(points.len(), uv.len());
            uv
        };
        assert_eq!(points.len(), normals.len());
        assert!(uv.iter().flatten().all(|v| (-1e-6..=1.000001).contains(v)));
        let positions = &gltf["accessors"][index(&attributes["POSITION"])];
        for axis in 0..3 {
            let min = points.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
            let max = points
                .iter()
                .map(|p| p[axis])
                .fold(f64::NEG_INFINITY, f64::max);
            assert!((min - positions["min"][axis].as_f64().unwrap()).abs() < 1e-7);
            assert!((max - positions["max"][axis].as_f64().unwrap()).abs() < 1e-7);
        }
        // Invert glTF's [x,z,-y] metre convention back to PF millimetres.
        let pf = |[x, z, ny]: Xyz| [x, -ny, z];
        let points: Vec<_> = points
            .into_iter()
            .map(|p| pf(p).map(|v| v * 1000.))
            .collect();
        let normals: Vec<_> = normals.into_iter().map(pf).collect();
        for normal in &normals {
            assert!((normal.iter().map(|v| v * v).sum::<f64>() - 1.).abs() < 1e-5);
        }
        let indices = words::<1>(gltf, bin, &primitive["indices"]);
        assert_eq!(indices.len() % 3, 0);
        let mut triangles = Vec::new();
        let mut area = 0.;
        for ids in indices.as_chunks::<3>().0 {
            let tri = std::array::from_fn(|i| ids[i][0] as usize);
            let [p, q, r] = tri.map(|i| points[i]);
            let [x, y, z] = sub(q, p);
            let [u, v, w] = sub(r, p);
            let cross = [y * w - z * v, z * u - x * w, x * v - y * u];
            for i in tri {
                let signed = cross
                    .into_iter()
                    .zip(normals[i])
                    .map(|(a, b)| a * b)
                    .sum::<f64>();
                assert!(signed > 0., "degenerate or reversed triangle {tri:?}");
            }
            area += cross.iter().map(|x| x * x).sum::<f64>().sqrt() / 2.;
            triangles.push(tri);
        }
        let material = &gltf["materials"][index(&primitive["material"])];
        assert!(!material["doubleSided"].as_bool().unwrap_or(false));
        let texture = &material["pbrMetallicRoughness"]["baseColorTexture"];
        let image = if wall {
            assert!(texture.is_null());
            assert_eq!(
                material["pbrMetallicRoughness"]["baseColorFactor"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );
            None
        } else {
            assert_eq!(texture["texCoord"].as_u64().unwrap_or(0), 0);
            Some(index(&gltf["textures"][index(&texture["index"])]["source"]))
        };
        Self {
            points,
            normals,
            uv,
            triangles,
            area,
            image,
        }
    }

    /// Find a physical point by sampling the actual indexed triangles in UV space.
    fn at(&self, u: f64, v: f64) -> Option<Xyz> {
        for &[a, b, c] in &self.triangles {
            let [[x, y], [s, t], [p, q]] = [a, b, c].map(|i| self.uv[i]);
            let det = (s - x) * (q - y) - (p - x) * (t - y);
            assert!(det.abs() > 1e-14);
            let i = ((u - x) * (q - y) - (v - y) * (p - x)) / det;
            let j = ((v - y) * (s - x) - (u - x) * (t - y)) / det;
            if i >= -1e-6 && j >= -1e-6 && i + j <= 1.000001 {
                return Some(std::array::from_fn(|axis| {
                    (1. - i - j) * self.points[a][axis]
                        + i * self.points[b][axis]
                        + j * self.points[c][axis]
                }));
            }
        }
        None
    }
}

impl Model {
    fn load(entry: &str, out: &Path) -> Self {
        let path = build(entry, out, "model");
        assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
        let bytes = fs::read(path.join("model.glb")).unwrap();
        assert_eq!(&bytes[..4], b"glTF");
        assert_eq!(word(&bytes, 4), 2);
        assert_eq!(word(&bytes, 8) as usize, bytes.len());
        let n = word(&bytes, 12) as usize;
        assert_eq!(n % 4, 0);
        assert_eq!(&bytes[16..20], b"JSON");
        let gltf: Value = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
        assert_eq!(gltf["asset"]["version"], "2.0");
        let length = word(&bytes, 20 + n) as usize;
        assert_eq!(&bytes[24 + n..28 + n], b"BIN\0");
        assert_eq!(length % 4, 0);
        assert_eq!(bytes.len(), 28 + n + length);
        assert_eq!(gltf["buffers"].as_array().unwrap().len(), 1);
        let buffer = &gltf["buffers"][0];
        assert!(buffer.get("uri").is_none());
        let size = index(&buffer["byteLength"]);
        assert!((size..=size + 3).contains(&length));
        let bin = &bytes[28 + n..28 + n + size];
        let images: Vec<_> = gltf["images"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                assert!(item.get("uri").is_none());
                assert_eq!(item["mimeType"], "image/png");
                let data = view(&gltf, bin, index(&item["bufferView"]));
                image::load_from_memory_with_format(data, image::ImageFormat::Png).unwrap();
                data.to_vec()
            })
            .collect();
        let scene = &gltf["scenes"][gltf["scene"].as_u64().unwrap_or(0) as usize];
        let mut pending: Vec<_> = scene["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(index)
            .collect();
        let mut seen = BTreeSet::new();
        let mut faces = BTreeMap::new();
        let mut walls = BTreeMap::new();
        let mut thickness = BTreeMap::new();
        while let Some(id) = pending.pop() {
            assert!(seen.insert(id), "cyclic scene graph");
            let node = &gltf["nodes"][id];
            if let Some(children) = node["children"].as_array() {
                pending.extend(children.iter().map(index));
            }
            let Some(mesh) = node.get("mesh") else {
                continue;
            };
            let t = node["extras"]["thicknessMm"].as_f64().unwrap();
            assert!(t >= 0.);
            assert!(thickness.insert(index(mesh), t).is_none());
            for prim in gltf["meshes"][index(mesh)]["primitives"]
                .as_array()
                .unwrap()
            {
                let e = &prim["extras"];
                let sheet = index(&e["sheet"]);
                let face = index(&e["face"]);
                let side = e["side"].as_str().unwrap();
                assert_eq!(sheet, index(mesh));
                let parsed = Face::read(&gltf, bin, prim);
                if side == "edge" {
                    assert!(t > 0.);
                    assert!(walls.insert((sheet, face), parsed).is_none());
                    continue;
                }
                assert!(matches!(side, "front" | "reverse"));
                assert_eq!(
                    parsed.image.unwrap(),
                    2 * sheet + usize::from(side == "reverse")
                );
                assert!(parsed.image.unwrap() < images.len());
                assert!(
                    faces
                        .insert((sheet, face, side == "reverse"), parsed)
                        .is_none()
                );
            }
        }
        assert_eq!(
            gltf["asset"]["extras"]["zeroThickness"],
            thickness.values().all(|&t| t == 0.)
        );
        for (&(s, f, back), face) in &faces {
            let other = &faces[&(s, f, !back)];
            let t = thickness[&s];
            if t == 0. {
                assert!((face.area - other.area).abs() < 0.001);
            }
            assert_eq!(face.points.len(), other.points.len());
            for (i, &n) in face.normals.iter().enumerate() {
                near(n, other.normals[i].map(|v| -v));
                near(sub(face.points[i], other.points[i]), n.map(|v| t * v));
                let [u, v] = face.uv[i];
                let [x, y] = other.uv[i];
                assert!((u + x - 1.).abs() < 1e-6 && (v - y).abs() < 1e-6);
            }
        }
        let model = Self {
            faces,
            walls,
            thickness,
            images,
        };
        for (&sheet, &t) in &model.thickness {
            if t > 0. {
                model.assert_closed(sheet);
            }
        }
        model
    }

    /// The skins and cut walls use different glTF indices. Across primitives,
    /// each directed geometric edge must be matched in the opposite direction.
    fn assert_closed(&self, sheet: usize) {
        let mut balance = BTreeMap::new();
        let skins = self
            .faces
            .iter()
            .filter(|((s, _, _), _)| *s == sheet)
            .map(|(_, v)| v);
        let walls = self
            .walls
            .iter()
            .filter(|((s, _), _)| *s == sheet)
            .map(|(_, v)| v);
        for face in skins.chain(walls) {
            for tri in &face.triangles {
                let [p, q, r] = tri.map(|id| face.points[id].map(|x| (x * 1e5).round() as i64));
                for (a, b) in [(p, q), (q, r), (r, p)] {
                    *balance.entry((a.min(b), a.max(b))).or_insert(0) += a.cmp(&b) as i32;
                }
            }
        }
        balance.retain(|_, n| *n != 0);
        assert!(
            balance.is_empty(),
            "sheet {sheet}, {} unmatched edges, first {:?}",
            balance.len(),
            balance.first_key_value()
        );
    }

    fn ranges(&self, sheet: usize) -> (Xyz, Xyz) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for (&(s, _, _), f) in &self.faces {
            if s == sheet {
                for p in &f.points {
                    for i in 0..3 {
                        lo[i] = lo[i].min(p[i]);
                        hi[i] = hi[i].max(p[i]);
                    }
                }
            }
        }
        (lo, hi)
    }
}

#[test]
fn fold_card_dot_and_embedded_textures_follow_the_same_uv() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = "tests/fixtures/fold.pf";
    let model = Model::load(entry, &tmp.path().join("geometry"));
    assert_eq!(model.faces.len(), 4);
    assert_eq!(model.thickness[&0], 0.);
    assert!(model.walls.is_empty());
    let right = &model.faces[&(0, 1, false)];
    near(right.normals[0], [1., 0., 0.]);
    near(right.at(95. / 100., 5. / 60.).unwrap(), [60., 55., -35.]);
    near(
        model.faces[&(0, 1, true)].at(5. / 100., 5. / 60.).unwrap(),
        [60., 55., -35.],
    );
    let textures = build(entry, &tmp.path().join("images"), "textures");
    for (side, back) in [("front", false), ("reverse", true)] {
        let png = fs::read(textures.join(format!("part-1-{side}.png"))).unwrap();
        for face in 0..2 {
            assert_eq!(
                model.images[model.faces[&(0, face, back)].image.unwrap()].as_slice(),
                png.as_slice()
            );
        }
    }
    let front = image::load_from_memory(&model.images[right.image.unwrap()])
        .unwrap()
        .to_rgba8();
    let red = front
        .get_pixel(front.width() * 95 / 100, front.height() * 5 / 60)
        .0;
    assert!(red[0] > 150 && red[1] < 125 && red[2] < 110, "{red:?}");
}

#[test]
fn tag_hole_excludes_triangles_on_both_sides() {
    let tmp = tempfile::tempdir().unwrap();
    let model = Model::load("tests/fixtures/tag/tag.pf", tmp.path());
    assert_eq!(model.faces.len(), 2);
    for (back, cx) in [(false, 12.), (true, 43.)] {
        let face = &model.faces[&(0, 0, back)];
        assert!(
            (face.area - (55. * 90. - std::f64::consts::PI * 2.5f64.powi(2))).abs() < 0.5,
            "{}",
            face.area
        );
        assert!(face.at(cx / 55., 10. / 90.).is_none());
        for (x, y) in [(1., 0.), (-1., 0.), (0., 1.), (0., -1.)] {
            assert!(
                face.at((cx + x * 2.35) / 55., (10. - y * 2.35) / 90.)
                    .is_none()
            );
            let point = face
                .at((cx + x * 2.65) / 55., (10. - y * 2.65) / 90.)
                .unwrap();
            near(
                point,
                [12. + if back { -x } else { x } * 2.65, 80. + y * 2.65, 0.],
            );
        }
    }
}

fn thick_hinge(root: &Path, angle: i32) -> Model {
    let entry = root.join("hinge.pf");
    let (outline, _) = include_str!("fixtures/hinge.pf")
        .split_once("seam =")
        .unwrap();
    let angled = if angle == 0 {
        ""
    } else {
        ", draw.path((29mm, 2mm), [draw.line((29.95mm, 8mm))])"
    };
    let source = format!(
        r#"{outline}

slit = draw.path((0mm, 5mm), [draw.line((5mm, 5mm))])

blank = form.fold([[left], [right]], joints = [paper.join(0, 1, {angle}deg)],

thickness = 0.40mm, radius = 0.30mm)

emit [part(blank, marks = [tool.trace("slit", [slit{angled}])])]
    "#
    );
    fs::write(&entry, source).unwrap();
    Model::load(entry.to_str().unwrap(), &root.join("out"))
}

#[test]
fn thick_flat_hinge_closes_hole_and_both_slit_banks_but_not_the_join() {
    let tmp = tempfile::tempdir().unwrap();
    let model = thick_hinge(tmp.path(), 0);
    assert_eq!(model.thickness[&0], 0.4);
    assert_eq!(model.walls.len(), 2);
    let (lo, hi) = model.ranges(0);
    near(lo, [0., 0., -0.2]);
    near(hi, [60., 30., 0.2]);
    let mut banks = [false; 2];
    let mut area = 0.;
    for wall in model.walls.values() {
        area += wall.area;
        for &tri in &wall.triangles {
            let [x, y, _] =
                std::array::from_fn(|j| tri.iter().map(|&i| wall.points[i][j]).sum::<f64>() / 3.);
            let [a, b, _] = wall.normals[tri[0]];
            if x < 5. && (y - 5.).abs() < 1e-5 {
                assert!(b.abs() > 0.9999);
                banks[usize::from(b > 0.)] = true;
            } else if (x - 30.).hypot(y - 15.) < 5.01 {
                assert!(
                    a * (30. - x) + b * (15. - y) > 4.99,
                    "hole wall faces away from hole"
                );
            } else {
                assert!(
                    a * (x - 30.) + b * (y - 15.) > 14.99,
                    "unexpected interior wall"
                );
            }
        }
    }
    assert_eq!(banks, [true, true]);
    let expected = 0.4 * (180. + 10. * std::f64::consts::PI + 10.);
    assert!((area - expected).abs() < 0.02, "{area} vs {expected}");
}

#[test]
fn only_joined_intervals_omit_walls_and_glb_precision_loss_keeps_last_publication() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = tmp.path().join("partial.pf");
    let entry = entry.to_str().unwrap();
    let out = tmp.path().join("out");
    fs::write(
        tmp.path().join("geometry.pf"),
        include_str!("fixtures/geometry.pf"),
    )
    .unwrap();
    let source = r#"import geometry as g

a = g.rect(0mm,0mm,20mm,10mm)

b = g.rect(0mm,10mm,10mm,10mm)

c = g.rect(10mm,10mm,10mm,10mm)

card = form.fold([a,b,c], joints = [paper.join(0,1,0deg),paper.join(0,2,0deg)],

thickness = 0.4mm)

emit [instance("card", part(card),

pose = ((0mm,0mm,1000mm),(1.0,0.0,0.0),(0.0,1.0,0.0))),
              part(form.fold([a]))]
    "#;
    fs::write(entry, source).unwrap();
    let model = Model::load(entry, &out);
    assert_eq!(model.walls.len(), 3);
    for (id, length) in [(0, 40.), (1, 30.), (2, 30.)] {
        let measured = model.walls[&(0, id)].area;
        assert!((measured - 0.4 * length).abs() < 0.01, "{id} {measured}");
    }
    let old = fs::read(out.join("model.glb")).unwrap();
    fs::write(entry, source.replace("0.4mm", "0.000001mm")).unwrap();
    let rejected = run(entry, &out, "model");
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("single precision"));
    assert_eq!(fs::read(out.join("model.glb")).unwrap(), old);
}

#[test]
fn printed_uv_stays_on_the_material_through_both_directions_of_a_round_hinge() {
    let width = 785_398. / 1e6; // nominal bend width on the nanometre grid
    let tangent = 30. - width / 2.;
    let radius = width / std::f64::consts::FRAC_PI_2;
    for angle in [90, -90] {
        let tmp = tempfile::tempdir().unwrap();
        let model = thick_hinge(tmp.path(), angle);
        let sign = f64::from(angle.signum());
        assert_eq!(model.walls.len(), 2);
        // An oblique zero-width cut in a bend must have coincident banks,
        // including the diagonals of the non-planar wall quads.
        let mut unmatched = BTreeMap::new();
        let mut pairs = 0;
        let wall = &model.walls[&(0, 0)];
        for tri in &wall.triangles {
            if tri.iter().all(|&i| {
                let [x, y, _] = wall.points[i];
                x > 28. && (1.9..8.1).contains(&y)
            }) {
                let mut key = tri.map(|i| wall.points[i].map(f64::to_bits));
                key.sort();
                let n = wall.normals[tri[0]];
                if let Some(other) = unmatched.remove(&key) {
                    near(other, n.map(|v| -v));
                    pairs += 1;
                } else {
                    unmatched.insert(key, n);
                }
            }
        }
        assert!(pairs > 4 && unmatched.is_empty(), "{pairs} pairs");
        for f in 0..2 {
            let face = &model.faces[&(0, f, false)];
            assert!(face.at(0.5, 0.5).is_none(), "hinge hole filled");
            let mut sampled = [false; 3];
            for (i, &[u, v]) in face.uv.iter().enumerate() {
                let x = u * 60.;
                let y = (1. - v) * 30.;
                let phi = (x - tangent).clamp(0., width) / radius;
                let (sin, cos) = phi.sin_cos();
                let n = [sign * sin, 0., cos];
                let cx = x.min(tangent) + radius * sin;
                let cz = sign * (radius * (cos - 1.) - (x - tangent - width).max(0.));
                near(face.normals[i], n);
                near(face.points[i], [cx + 0.2 * n[0], y, cz + 0.2 * n[2]]);
                let dx = (x - 30.).abs();
                if dx < 1e-5 {
                    assert!(!(10.0001..19.9999).contains(&y));
                    sampled[0] = true;
                } else if (dx - width / 2.).abs() < 1e-5 {
                    sampled[1] = true;
                } else if dx < width / 2. - 1e-5 {
                    sampled[2] = true;
                }
            }
            assert_eq!(
                sampled, [true; 3],
                "missing center, tangent, or arc samples"
            );
        }
    }
}

#[test]
fn closed_box_is_in_metres_and_uses_outward_winding() {
    let tmp = tempfile::tempdir().unwrap();
    let model = Model::load("tests/fixtures/box.pf", tmp.path());
    assert_eq!(model.faces.len(), 12);
    let (lo, hi) = model.ranges(0);
    near(lo, [0., 0., -15.]);
    near(hi, [100., 45., 0.]);
    let mut area = 0.;
    for (i, n) in [
        [0., 0., 1.],
        [-1., 0., 0.],
        [1., 0., 0.],
        [0., -1., 0.],
        [0., 1., 0.],
        [0., 0., -1.],
    ]
    .into_iter()
    .enumerate()
    {
        let face = &model.faces[&(0, i, false)];
        for &normal in &face.normals {
            near(normal, n);
        }
        area += face.area;
    }
    assert!((area - 13350.).abs() < 0.01, "{area}");
}

#[test]
fn conflicting_cycle_fails_only_the_spatial_target() {
    let tmp = tempfile::tempdir().unwrap();
    let accepted = Model::load("tests/fixtures/cycle/closed.pf", &tmp.path().join("valid"));
    near(
        accepted.faces[&(0, 3, false)].at(1., 0.).unwrap(),
        [10., 20., -10.],
    );
    let entry = "tests/fixtures/cycle/conflict.pf";
    let out = tmp.path().join("invalid");
    let result = run(entry, &out, "model");
    assert!(!result.status.success());
    let message = String::from_utf8_lossy(&result.stderr);
    assert!(
        message.contains("0→1→3") && message.contains("0→2→3"),
        "{message}"
    );
    assert!(!out.join("model.glb").exists());
    build(entry, &tmp.path().join("flat"), "tool");
}

#[test]
fn thick_carton_keeps_design_face_ids_and_embedded_atlases_on_both_sheets() {
    let tmp = tempfile::tempdir().unwrap();
    let entry = "tests/fixtures/carton/board.pf";
    let model = Model::load(entry, &tmp.path().join("geometry"));
    let textures = build(entry, &tmp.path().join("textures"), "textures");
    assert_eq!(model.faces.len(), 30);
    assert_eq!(model.walls.len(), 15);
    for (sheet, count, t) in [(0, 13, 0.40), (1, 2, 0.08)] {
        assert_eq!(model.thickness[&sheet], t);
        for (side, back) in [("front", false), ("reverse", true)] {
            let png =
                fs::read(textures.join(format!("{}-{side}.png", ["body", "tape"][sheet]))).unwrap();
            for f in 0..count {
                let face = &model.faces[&(sheet, f, back)];
                assert_eq!(model.images[face.image.unwrap()].as_slice(), png.as_slice());
                assert!(
                    face.normals
                        .iter()
                        .any(|n| n.iter().all(|x| x.abs() < 0.99)),
                    "no bend on sheet {sheet}, face {f}"
                );
            }
        }
    }
}

#[cfg(feature = "typeset")]
#[test]
fn pine_seal_has_its_own_two_panels_and_follows_the_box() {
    let tmp = tempfile::tempdir().unwrap();
    let model = Model::load("tests/fixtures/carton/flat.pf", tmp.path());
    assert_eq!(model.faces.len(), 30);
    let (lo, hi) = model.ranges(0);
    near(lo, [0., 68., -15.]);
    near(hi, [100., 113., 0.]);
    let (lo, hi) = model.ranges(1);
    near(lo, [92., 86., -15.]);
    near(hi, [100., 96., -9.]);
    let back = &model.faces[&(1, 0, false)];
    let cap = &model.faces[&(1, 1, false)];
    near(back.normals[0], [0., 0., -1.]);
    near(cap.normals[0], [1., 0., 0.]);
    for face in [back, cap] {
        near(face.at(8. / 14., 0.5).unwrap(), [100., 91., -15.]);
    }
    assert!((back.area + cap.area - 140.).abs() < 0.001);
}
