//! Alle GLBs entstehen hier im Speicher; keine Datei aus `assets/` ist nötig.

use super::*;
use city_graybox::Side;
use serde_json::{Value, json};

use crate::args;
use crate::bridge::Content;
use crate::furniture::Furniture;
use crate::glb::pack;
use crate::light::tests::town_with;
use crate::walk_tests::registry;
use city_core::{SimTime, TimeScale};
use city_scene::Posture;

/// Teil eines Test-GLB: ein Quader.
pub(crate) struct Block {
    min: [f32; 3],
    max: [f32; 3],
    material: usize,
    /// Felder des Knotens (Verschiebung, Drehung).
    node: Value,
}

pub(crate) fn block(min: [f32; 3], max: [f32; 3], material: usize) -> Block {
    Block {
        min,
        max,
        material,
        node: json!({}),
    }
}

/// Glas, Leuchtendes, Metall und Holz.
fn materials() -> Value {
    json!([
        { "pbrMetallicRoughness": {
            "baseColorFactor": [0.5, 0.25, 0.125, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.75 } },
        { "alphaMode": "BLEND", "pbrMetallicRoughness": {
            "baseColorFactor": [0.8, 0.9, 1.0, 0.25], "metallicFactor": 0.0, "roughnessFactor": 0.125 } },
        { "emissiveFactor": [0.5, 0.25, 0.0],
          "extensions": { "KHR_materials_emissive_strength": { "emissiveStrength": 1.5 } } },
        { "pbrMetallicRoughness": { "metallicFactor": 0.75, "roughnessFactor": 0.5 } }
    ])
}

/// GLB als JSON und Puffer, damit Tests beides verderben können.
fn parts(blocks: &[Block]) -> (Value, Vec<u8>) {
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors) = (Vec::new(), Vec::new());
    let (mut meshes, mut nodes) = (Vec::new(), Vec::new());
    for b in blocks {
        let mesh = crate::graybox::cuboids_mesh(&[[b.min, b.max]]);
        let floats = |id| mesh.attribute(id).unwrap().as_float3().unwrap().to_vec();
        let base = accessors.len();
        for data in [
            floats(Mesh::ATTRIBUTE_POSITION),
            floats(Mesh::ATTRIBUTE_NORMAL),
        ] {
            views.push(
                json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": 12 * data.len() }),
            );
            let bounds = |pick: fn(f32, f32) -> f32| -> Vec<f32> {
                let axis = |k: usize| data.iter().map(|p| p[k]).reduce(pick).unwrap();
                (0..3).map(axis).collect()
            };
            accessors.push(json!({
                "bufferView": views.len() - 1, "componentType": 5126, "type": "VEC3",
                "count": data.len(), "min": bounds(f32::min), "max": bounds(f32::max),
            }));
            bin.extend(data.iter().flatten().flat_map(|x| x.to_le_bytes()));
        }
        let indices: Vec<usize> = mesh.indices().unwrap().iter().collect();
        views
            .push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": 2 * indices.len() }));
        accessors.push(json!({
            "bufferView": views.len() - 1, "componentType": 5123, "type": "SCALAR",
            "count": indices.len(),
        }));
        bin.extend(indices.iter().flat_map(|&i| (i as u16).to_le_bytes()));
        meshes.push(json!({ "primitives": [{
            "attributes": { "POSITION": base, "NORMAL": base + 1 },
            "indices": base + 2, "material": b.material,
        }]}));
        let mut node = b.node.clone();
        node["mesh"] = json!(meshes.len() - 1);
        nodes.push(node);
    }
    let roots: Vec<usize> = (0..nodes.len()).collect();
    let json = json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["KHR_materials_emissive_strength"],
        "scene": 0, "scenes": [{ "nodes": roots }],
        "nodes": nodes, "meshes": meshes, "materials": materials(),
        "accessors": accessors, "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }],
    });
    (json, bin)
}

pub(crate) fn glb(blocks: &[Block]) -> Vec<u8> {
    let (json, bin) = parts(blocks);
    pack(&json, &bin)
}

/// Je Objekttyp ein Quader so groß wie seine Grundfläche.
fn hull_of(registry: &Registry, model: &str) -> Vec<u8> {
    let object = registry.objects.values().find(|o| o.model == model);
    let f = object.unwrap().footprint.unwrap();
    let ((x, z), w, d) = (f.offset, f.width / 2.0, f.depth / 2.0);
    glb(&[block([x - w, 0.0, z - d], [x + w, f.height, z + d], 0)])
}

/// Jedes Möbel als Modell, so groß wie seine Grundfläche.
pub(crate) fn solid_set(registry: &Registry) -> ModelSet {
    ModelSet::read(registry, |m| Ok(Some(hull_of(registry, m)))).0
}

/// Türblatt mit einer Klinke je Seite bei +X und einem leuchtenden Spion vorn. Das der
/// Ladentür hat über dem Sockel nur Glas.
pub(crate) fn leaf_glb(kind: LeafKind) -> Vec<u8> {
    let handle = |z: [f32; 2]| block([0.34, 1.0, z[0]], [0.42, 1.04, z[1]], 3);
    let handles = [handle([-0.05, -0.02]), handle([0.02, 0.05])];
    let leaf = match kind {
        LeafKind::Glass => vec![
            block([-0.45, 0.0, -0.02], [0.45, 0.5, 0.02], 0),
            block([-0.45, 0.5, -0.01], [0.45, 2.05, 0.01], 1),
        ],
        _ => vec![
            block([-0.45, 0.0, -0.02], [0.45, 2.05, 0.02], 0),
            block([-0.01, 1.5, 0.02], [0.01, 1.52, 0.03], 2),
        ],
    };
    glb(&leaf.into_iter().chain(handles).collect::<Vec<_>>())
}

/// Nur Türblätter; `file` liefert das GLB einer Art.
pub(crate) fn leaf_set(file: impl Fn(LeafKind) -> Option<Vec<u8>>) -> ModelSet {
    let mut set = ModelSet {
        wanted: Some(0),
        ..default()
    };
    let kind = |path: &str| LeafKind::ALL.into_iter().find(|k| k.path() == path);
    set.read_leaves(|path| Ok(file(kind(path).unwrap())), &mut Report::default());
    set
}

impl Model {
    /// Hülle dessen, was leuchtet.
    pub(crate) fn hull_of_glow(&self) -> [Vec3; 2] {
        let parts = self.parts.iter().filter(|p| p.surface.glows());
        let parts = parts.cloned().collect();
        let shadow = Shadow::default();
        Model { parts, shadow }.hull()
    }
}

/// Zahl der Typen, für die der Content ein Modell nennt.
fn wanted(registry: &Registry) -> u32 {
    let named = registry.objects.values().filter(|o| !o.model.is_empty());
    named.count() as u32
}

pub(crate) fn furnished(registry: &Registry) -> Furnishing {
    city_graybox::furnish_registry(registry, "mini").unwrap().1
}

pub(crate) fn light(furn: &Furnishing) -> LightMap {
    LightMap::new(
        &mut Assets::default(),
        furn.placements
            .iter()
            .filter(|p| p.building.is_some())
            .map(|p| p.place),
    )
}

#[test]
fn liest_knoten_und_oberflaechen() {
    let mut turned = block([0.0; 3], [1.0, 2.0, 3.0], 2);
    // Um 90° um die Hochachse gedreht, dann verschoben.
    let half = std::f32::consts::FRAC_1_SQRT_2;
    turned.node = json!({ "translation": [10.0, 0.0, 0.0], "rotation": [0.0, half, 0.0, half] });
    let model = Model::read(&glb(&[
        turned,
        block([0.0; 3], [1.0; 3], 1),
        block([0.0; 3], [1.0; 3], 3),
    ]))
    .unwrap();
    let triangles = model.parts.iter().map(|p| p.triangles.len());
    assert_eq!(triangles.sum::<usize>(), 36);
    let hull = Model {
        parts: vec![model.parts[0].clone()],
        shadow: Shadow::default(),
    }
    .hull();
    assert!(
        (hull[0] - Vec3::new(10.0, 0.0, -1.0)).length() < 1e-5,
        "{hull:?}"
    );
    assert!(
        (hull[1] - Vec3::new(13.0, 2.0, 0.0)).length() < 1e-5,
        "{hull:?}"
    );
    // Außen bleibt außen, auch die Normalen drehen mit.
    for part in &model.parts {
        for t in &part.triangles {
            let [a, b, c] = t.map(|i| part.positions[i as usize]);
            let normal = part.normals[t[0] as usize];
            assert!((b - a).cross(c - a).normalize().dot(normal) > 0.999);
        }
    }
    let [glow, glass, metal] = [0, 1, 2].map(|i| model.parts[i].surface);
    assert_eq!(glow.glow, [0.75, 0.375, 0.0]);
    assert!(glow.glows() && !glass.glows());
    assert_eq!((glass.see_through, glass.color[3]), (true, 0.25));
    assert_eq!((metal.metallic, metal.roughness), (0.75, 0.5));
}

/// Ein gespiegelter Knoten dreht die Dreiecke um, sonst sähe man hinein.
#[test]
fn gespiegelter_knoten() {
    let mut b = block([0.0; 3], [1.0; 3], 0);
    b.node = json!({ "scale": [-1.0, 1.0, 1.0] });
    let model = Model::read(&glb(&[b])).unwrap();
    let part = &model.parts[0];
    for t in &part.triangles {
        let [a, b, c] = t.map(|i| part.positions[i as usize]);
        assert!((b - a).cross(c - a).dot(part.normals[t[0] as usize]) > 0.0);
    }
}

/// Defekte Dateien geben einen Grund und keine Panik.
#[test]
fn defekte_glbs() {
    let good = glb(&[block([0.0; 3], [1.0; 3], 0)]);
    assert!(Model::read(&good).is_ok());
    for len in [0, 3, 12, 40, good.len() / 2, good.len() - 4] {
        assert!(Model::read(&good[..len]).is_err(), "{len} Bytes");
    }
    assert!(Model::read(b"kein GLB, sondern Text").is_err());

    type Break = fn(&mut Value, &mut Vec<u8>);
    let cases: [(&str, Break); 13] = [
        // Daran bräche die Crate `gltf` mit einer Panik ab.
        ("Positionen, die es nicht gibt", |j, _| {
            j["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(99);
        }),
        ("reichen über den Puffer", |j, _| {
            j["accessors"][0]["count"] = json!(25);
        }),
        ("reichen über den Puffer", |j, _| {
            j["accessors"][1]["byteOffset"] = json!(4);
        }),
        ("reichen über den Puffer", |j, _| {
            j["bufferViews"][0]["byteOffset"] = json!(1_000_000);
        }),
        ("reichen über den Puffer", |_, bin| bin.truncate(100)),
        ("Index 999 bei 24 Ecken", |_, bin| {
            let at = bin.len() - 2;
            bin[at..].copy_from_slice(&999_u16.to_le_bytes());
        }),
        ("endliche Lage", |_, bin| {
            bin[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        }),
        ("keine ganzen Dreiecke", |j, _| {
            j["accessors"][2]["count"] = json!(35);
        }),
        ("ohne Normalen", |j, _| {
            let attributes = &mut j["meshes"][0]["primitives"][0]["attributes"];
            attributes.as_object_mut().unwrap().remove("NORMAL");
        }),
        ("nicht aus Dreiecken", |j, _| {
            j["meshes"][0]["primitives"][0]["mode"] = json!(1);
        }),
        ("staucht", |j, _| {
            j["nodes"][0]["scale"] = json!([1.0, 0.0, 1.0]);
        }),
        ("ineinander", |j, _| j["nodes"][0]["children"] = json!([0])),
        ("keine Dreiecke", |j, _| {
            j["nodes"][0].as_object_mut().unwrap().remove("mesh");
        }),
    ];
    for (i, (want, spoil)) in cases.into_iter().enumerate() {
        let (mut json, mut bin) = parts(&[block([0.0; 3], [1.0; 3], 0)]);
        spoil(&mut json, &mut bin);
        let e = Model::read(&pack(&json, &bin)).unwrap_err();
        assert!(e.contains(want), "Fall {i}: {e}");
    }
}

/// Ohne GLBs bleiben alle Möbel Kästen, genau wie mit `--kaesten`. Der Ordner muss nicht
/// einmal da sein.
#[test]
fn ohne_glbs_bleiben_kaesten() {
    let registry = registry();
    let furn = furnished(&registry);
    let set = ModelSet::load(&registry, Path::new("/gibt/es/nicht"));
    assert_eq!(set.count(), Some((0, wanted(&registry))));
    assert_eq!(ModelSet::default().count(), None);
    for set in [set, ModelSet::default()] {
        assert_eq!(set.leftover_boxes(&furn), furn);
        assert!(merge(&furn, &set, &light(&furn)).is_empty());
        assert!(furn.placements.iter().all(|p| {
            let slot = p.slots.first().map_or([0; 3], |s| s.point_mm);
            set.surface(p, slot).is_none()
        }));
    }
}

/// Fehlt ein Türblatt oder ist es defekt, sagt es der Start.
#[test]
fn start_meldet_fehlende_tueren() {
    let file = |path: &str| match path {
        "props/building/door_apartment.glb" => Ok(None),
        "props/building/door_interior.glb" => Ok(Some(b"glTF".to_vec())),
        _ => Ok(Some(leaf_glb(LeafKind::Glass))),
    };
    let mut set = ModelSet {
        wanted: Some(0),
        ..default()
    };
    let mut report = Report::default();
    set.read_leaves(file, &mut report);
    assert_eq!(set.leaf_count(), Some((1, 3)));
    assert!(set.leaf(LeafKind::Glass).is_some());
    assert!(set.leaf(LeafKind::Apartment).is_none() && set.leaf(LeafKind::Interior).is_none());
    let notes = set.notes(&report, Path::new("assets"));
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes[0].starts_with("Modell props/building/door_interior.glb: kein lesbares GLB"));
    assert_eq!(
        notes[1],
        "Türblätter: 1 von 3 Arten, die übrigen als Quader"
    );
    let missing = "Ohne GLB in assets: props/building/door_apartment.glb. ";
    assert!(notes[2].starts_with(missing), "{}", notes[2]);
    // Vollständig oder mit `--kaesten` sagt er nichts.
    let all = leaf_set(|kind| Some(leaf_glb(kind)));
    let none = Report::default();
    assert!(all.notes(&none, Path::new("")).is_empty());
    assert!(ModelSet::default().notes(&none, Path::new("")).is_empty());
    assert_eq!(ModelSet::default().leaf_count(), None);
}

/// Steht eine Klinke zu weit vor, sagt es der Start: So fallen die Türmodelle aus #208
/// auf. Zu sehen ist das Blatt trotzdem.
#[test]
fn start_meldet_zu_lange_klinken() {
    let leaf = glb(&[
        block([-0.45, 0.0, -0.02], [0.45, 2.05, 0.02], 0),
        block([0.34, 1.0, 0.02], [0.42, 1.04, 0.08], 3),
    ]);
    let mut set = ModelSet {
        wanted: Some(0),
        ..default()
    };
    let mut report = Report::default();
    set.read_leaves(|_| Ok(Some(leaf.clone())), &mut report);
    assert_eq!(set.leaf_count(), Some((3, 3)));
    let want = LeafKind::ALL.map(|kind| {
        let path = kind.path();
        format!("Modell {path}: passt nicht zum Türblatt (vorn +30 mm)")
    });
    assert_eq!(set.notes(&report, Path::new("assets")), want);
}

/// Gespiegelt liegt auch der Schatten auf der anderen Seite, mit der Vorderseite außen.
#[test]
fn gespiegelt_mit_schatten() {
    let bytes = glb(&[block([0.1, 0.0, 0.1], [0.4, 0.5, 0.4], 0)]);
    let model = Model::read(&bytes).unwrap();
    let mirrored = model.mirrored();
    let flip = |v: Vec3| v * Vec3::new(1.0, 1.0, -1.0);
    let faces = |s: &Shadow| -> Vec<(Vec3, Vec3)> {
        let face = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| s.positions[i as usize]);
            ((a + b + c) / 3.0, (b - a).cross(c - a))
        };
        s.triangles.iter().map(face).collect()
    };
    let (before, after) = (faces(&model.shadow), faces(&mirrored.shadow));
    assert_eq!((before.len(), after.len()), (12, 12));
    for ((at, normal), (at_back, normal_back)) in before.into_iter().zip(after) {
        assert!(at_back.distance(flip(at)) < 1e-6);
        assert!(normal_back.distance(flip(normal)) < 1e-6);
    }
}

/// Zwei Dreiecke einer Fläche in verschiedenem Licht teilen sich keine Ecke.
#[test]
fn ecken_trennen_verschiedenes_licht() {
    let part = &Model::read(&glb(&[block([0.0; 3], [1.0; 3], 0)]))
        .unwrap()
        .parts[0];
    let corners = |uv: &dyn Fn([Vec3; 3], Facing) -> [f32; 2]| {
        let mut shape = Shape::default();
        shape.push(part, (|v| v, Vec3::ZERO), uv);
        for t in shape.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
            let at = [a, b, c].map(|i| Vec3::from(shape.positions[i]));
            let facing = facing((at[1] - at[0]).cross(at[2] - at[0]).normalize());
            let want = uv(at, facing);
            assert!([a, b, c].iter().all(|&i| shape.uvs[i] == want));
        }
        shape.positions.len()
    };
    assert_eq!(corners(&|_, _| [0.0; 2]), 24);
    // Jedes Dreieck hat sein eigenes Licht.
    let middle = |[a, b, c]: [Vec3; 3], _| {
        let sum = a + 2.0 * b + 4.0 * c;
        [sum.x + 8.0 * sum.y, sum.z]
    };
    assert_eq!(corners(&middle), 36);
}

/// Ein Türblatt muss den Quader füllen, mit dem die Ansicht rechnet. Klinken dürfen vorn
/// und hinten vorstehen, aber nicht weiter als bis [`HANDLE_REACH`].
#[test]
fn tuerblatt_muss_passen() {
    let misfit = |min, max| leaf_misfit(&Model::read(&glb(&[block(min, max, 0)])).unwrap());
    assert_eq!(misfit([-0.45, 0.0, -0.02], [0.45, 2.05, 0.02]), None);
    assert_eq!(misfit([-0.45, 0.0, -0.05], [0.45, 2.05, 0.05]), None);
    for (min, max, want) in [
        ([-0.45, 0.0, -0.02], [0.45, 2.05, 0.08], "vorn +30 mm"),
        ([-0.45, 0.0, 0.0], [0.45, 2.05, 0.02], "hinten -20 mm"),
        (
            [-0.4, 0.0, -0.02],
            [0.5, 2.05, 0.02],
            "links -50 mm, rechts +50 mm",
        ),
        ([-0.45, 0.0, -0.02], [0.45, 2.1, 0.02], "oben +50 mm"),
    ] {
        let want = format!("passt nicht zum Türblatt ({want})");
        assert_eq!(misfit(min, max), Some(want));
    }
}

/// Jedes Möbel erscheint genau einmal: als Modell oder, wenn die Datei fehlt oder defekt
/// ist, als Kasten. Zwei Typen können sich eine Datei teilen.
#[test]
fn modell_oder_kasten() {
    let registry = registry();
    let furn = furnished(&registry);
    let (set, report) = ModelSet::read(&registry, |model| match model {
        "props/furniture/bed.glb" => Ok(None),
        "props/furniture/sofa.glb" => Ok(Some(b"glTF".to_vec())),
        "props/furniture/tv.glb" => Err("Zugriff verweigert".into()),
        "props/kitchen/stove.glb" => Ok(Some(glb(&[block([-0.3; 3], [0.35; 3], 0)]))),
        "props/shop/bar_table.glb" => Ok(Some(b"glTF".to_vec())),
        model => Ok(Some(hull_of(&registry, model))),
    });
    assert_eq!(report.missing, ["bed"]);
    assert_eq!(report.broken.len(), 3, "je Datei einmal: {report:?}");
    let denied = "props/furniture/tv.glb: Zugriff verweigert";
    assert!(report.broken.iter().any(|b| b == denied), "{report:?}");
    assert_eq!(report.misfits.len(), 1, "{report:?}");
    assert!(report.misfits[0].starts_with("stove: passt nicht"));
    let all = wanted(&registry);
    assert_eq!(set.count(), Some((all - 5, all)));

    let boxes = set.leftover_boxes(&furn);
    let kept: std::collections::BTreeSet<&str> =
        boxes.boxes.iter().map(|b| b.object_type.as_str()).collect();
    let want = ["bed", "sofa", "staff_table", "standing_table", "tv"];
    assert_eq!(kept, want.into_iter().collect());
    // Kollider und Fadenkreuz lesen die Posen, die bleiben alle.
    assert_eq!(boxes.placements, furn.placements);
    let drawn: usize = merge(&furn, &set, &light(&furn))
        .iter()
        .map(|b| b.shape.indices.len() / 36)
        .sum();
    assert_eq!(drawn + boxes.boxes.len(), furn.boxes.len());
}

/// Das Brett hängt mit der Rückseite an der Wand, die Oberkante auf der Höhe der
/// Grundfläche. Die Kiste ist so klein, wie [`gig_crates`] sie stapelt, und eine mit anderen
/// Maßen fällt auf.
#[test]
fn brett_haengt_und_kiste_passt() {
    let registry = registry();
    let board = block([-0.6, 0.0, -0.02], [0.6, 0.9, 0.016], 0);
    let (set, report) = ModelSet::read(&registry, |model| {
        Ok(Some(match model {
            "props/furniture/notice_board.glb" => glb(std::slice::from_ref(&board)),
            model => hull_of(&registry, model),
        }))
    });
    assert_eq!(report, Report::default());
    let [min, max] = set.by_type["notice_board"].hull();
    let f = registry.objects["notice_board"].footprint.unwrap();
    assert!((max.y - f.height).abs() < 1e-5 && (max.y - min.y - 0.9).abs() < 1e-5);
    assert!((min.z + f.depth / 2.0).abs() < 1e-5, "{min}");

    let read = |size: Vec3| {
        let (x, z) = (size.x / 2.0, size.z / 2.0);
        let file = glb(&[block([-x, 0.0, -z], [x, size.y, z], 0)]);
        let (mut set, mut report) = (ModelSet::default(), Report::default());
        set.read_carton(&registry, |_| Ok(Some(file.clone())), &mut report);
        (set, report)
    };
    let (set, report) = read(gig_crates::CARTON);
    assert_eq!(report, Report::default());
    let [min, max] = set.carton().unwrap().hull();
    let want = gig_crates::CARTON * gig_crates::SCALE;
    assert!((max - min).abs_diff_eq(want, 1e-5) && min.y == 0.0);
    assert_eq!(read(gig_crates::CARTON * 1.2).1.misfits.len(), 1);
    let (mut none, mut report) = (ModelSet::default(), Report::default());
    none.read_carton(&registry, |_| Ok(None), &mut report);
    assert!(none.carton().is_none());
    assert_eq!(report.missing, ["props/clutter/cardboard_box.glb"]);
}

fn has_model(registry: &Registry, p: &Placement) -> bool {
    !registry.objects[&p.object_type].model.is_empty()
}

/// Jedes Modell steht an seiner Pose auf dem Boden und deckt die Grundfläche, in allen
/// vier Drehungen und mit Versatz.
#[test]
fn modelle_decken_ihre_grundflaeche() {
    let registry = registry();
    let furn = furnished(&registry);
    let light = light(&furn);
    let (set, report) = ModelSet::read(&registry, |m| Ok(Some(hull_of(&registry, m))));
    assert_eq!(report, Report::default());
    let mut turns = std::collections::BTreeSet::new();
    for p in furn.placements.iter().filter(|p| has_model(&registry, p)) {
        let one = Furnishing {
            placements: vec![p.clone()],
            ..default()
        };
        let [batch] = &merge(&one, &set, &light)[..] else {
            panic!("{}", p.object);
        };
        let points: Vec<Vec3> = batch
            .shape
            .positions
            .iter()
            .copied()
            .map(Vec3::from)
            .collect();
        let b = furn.boxes.iter().find(|b| b.object == p.object).unwrap();
        let level = (p.building.as_deref(), p.floor, furniture_spot(p));
        let shadows = merge_shadows(&one, &set);
        assert!(shadows.keys().eq([&level]));
        // Der Schatten eines Quaders ist genau dieser Quader.
        assert_eq!(shadows[&level].triangles.len(), 12);
        for points in [&points, &shadows[&level].positions] {
            let points = || points.iter().copied();
            let (min, max) = (points().reduce(Vec3::min), points().reduce(Vec3::max));
            for (got, want) in [(min, b.min_mm), (max, b.max_mm)] {
                let off = got.unwrap() - Vec3::from(want.map(mm_to_meters));
                assert!(off.abs().max_element() < 0.0015, "{}: {off}", p.object);
            }
        }
        let of_batch = (batch.building.as_deref(), batch.floor, batch.node);
        assert_eq!(of_batch, (level.0, level.1, level.2.0));
        turns.insert(p.pose.rot);
    }
    assert_eq!(turns.len(), 4);
}

/// Die Vorderseite +Z zeigt dorthin, wo sie Daten und Leisten haben.
#[test]
fn vorderseite_wie_in_den_daten() {
    for rot in [0, 90, 180, 270] {
        let want = match Side::front_of(rot) {
            Side::North => Vec3::NEG_Z,
            Side::South => Vec3::Z,
            Side::West => Vec3::NEG_X,
            Side::East => Vec3::X,
        };
        assert_eq!(turn(rot, Vec3::Z), want, "{rot}");
        assert_eq!(turn((360 - rot) % 360, turn(rot, Vec3::ONE)), Vec3::ONE);
    }
}

/// Alle Ecken eines Dreiecks zeigen auf dasselbe Texel: den Raum des Möbels und die
/// Richtung, in die es nach der Drehung blickt.
#[test]
fn licht_je_raum_und_richtung() {
    let registry = registry();
    let furn = furnished(&registry);
    let light = light(&furn);
    let (set, _) = ModelSet::read(&registry, |m| Ok(Some(hull_of(&registry, m))));
    for p in furn.placements.iter().filter(|p| has_model(&registry, p)) {
        let one = Furnishing {
            placements: vec![p.clone()],
            ..default()
        };
        let batch = &merge(&one, &set, &light)[0];
        assert_eq!(batch.shape.uvs.len(), batch.shape.positions.len());
        for t in batch.shape.indices.chunks(3) {
            let normal = Vec3::from(batch.shape.normals[t[0] as usize]);
            let facing = Facing::ALL
                .into_iter()
                .find(|f| normal.dot(Vec3::from(f.normal().map(|n| n as f32))) > 0.999);
            let want = light.uv(Some(p.place), facing.unwrap());
            assert!(
                t.iter().all(|&i| batch.shape.uvs[i as usize] == want),
                "{}",
                p.object
            );
        }
    }
    // Zusammengefasst nennt jede Ecke noch ihr Möbel.
    let mut owners = std::collections::BTreeSet::new();
    for batch in merge(&furn, &set, &light) {
        assert_eq!(batch.shape.owners.len(), batch.shape.positions.len());
        for [i, row] in batch.shape.owners {
            assert_eq!(row, FURNITURE_ROW as f32);
            let p = &furn.placements[i as usize];
            assert_eq!((&p.building, p.floor), (&batch.building, batch.floor));
            assert_eq!(p.building.is_some().then_some(p.place), batch.node);
            owners.insert(i as usize);
        }
    }
    let modelled = |i: &usize| has_model(&registry, &furn.placements[*i]);
    assert!((0..furn.placements.len()).filter(modelled).eq(owners));
    // Fasen mit 45° hängen nicht an der Rundung.
    for noise in [-1e-4, 0.0, 1e-4] {
        assert_eq!(
            facing(Vec3::new(1.0 + noise, 1.0, 0.0).normalize()),
            Facing::Up
        );
        assert_eq!(
            facing(Vec3::new(-1.0, 0.0, 1.0 + noise).normalize()),
            Facing::South
        );
    }
}

/// Gleiche Oberflächen fallen zusammen, Glas bleibt getrennt. Schatten wirft je Stockwerk
/// nur eine eigene Form, die die Kamera nicht sieht.
/// Modelle folgen Schnitt und Taste `M` wie Kästen.
#[test]
fn meshes_folgen_schnitt_und_taste() {
    let registry = registry();
    let mut furn = furnished(&registry);
    // Die Kulisse prüft `decor::tests`.
    furn.decor.clear();
    let light = light(&furn);
    let (set, _) = ModelSet::read(&registry, |_| {
        Ok(Some(glb(&[
            block([-0.2, 0.0, -0.2], [0.2, 0.5, 0.2], 0),
            block([-0.1, 0.5, -0.1], [0.1, 0.6, 0.1], 0),
            block([-0.2, 0.0, 0.2], [0.2, 0.5, 0.21], 1),
            block([-0.1, 0.6, -0.1], [0.1, 0.7, 0.1], 2),
        ])))
    });
    let cut = ViewCut {
        floor: Some(0),
        covers: false,
        levels: vec![-1, 0, 1, 2],
    };
    let mut app = App::new();
    app.insert_resource(FurnitureView {
        furniture: true,
        slots: false,
    })
    .insert_resource(cut)
    .add_systems(Update, crate::furniture::apply_view);
    let (mut meshes, mut materials) = (Assets::default(), Assets::default());
    let (view, cut) = (
        *app.world().resource::<FurnitureView>(),
        app.world().resource::<ViewCut>().clone(),
    );
    spawn(
        &mut app.world_mut().commands(),
        &mut meshes,
        &mut materials,
        (&furn, &set),
        &light,
        (&view, &cut),
    );
    app.world_mut().flush();
    let rooms: std::collections::BTreeSet<_> = furn
        .placements
        .iter()
        .filter(|p| p.footprint.is_some())
        .map(|p| (&p.building, p.floor, furniture_spot(p)))
        .collect();
    assert_eq!(meshes.len(), (3 + 1) * rooms.len());
    assert_eq!(materials.len(), 3 + 1, "je Oberfläche und für die Schatten");
    let world = app.world_mut();
    let mut items = world.query::<(&FurnitureItem, &Visibility)>();
    for (item, visible) in items.iter(world) {
        assert_eq!(*visible, view.visibility(&cut, item), "schon beim Anlegen");
    }

    let state = |app: &mut App| {
        app.update();
        let world = app.world_mut();
        let mut items = world.query::<(
            &FurnitureItem,
            &Visibility,
            Has<NotShadowCaster>,
            Option<&RenderLayers>,
        )>();
        let mut shown = std::collections::BTreeSet::new();
        let mut casters = 0;
        for (item, visible, no_shadow, layers) in items.iter(world) {
            casters += usize::from(!no_shadow);
            let hidden = RenderLayers::layer(SHADOW_LAYER);
            assert_eq!(layers == Some(&hidden), !no_shadow);
            if *visible != Visibility::Hidden {
                shown.insert(item.floor);
                assert!(item.building.is_none() || item.floor <= 0);
            }
        }
        assert_eq!(casters, rooms.len());
        shown.len()
    };
    let first = state(&mut app);
    assert!(first > 0);
    app.world_mut().resource_mut::<FurnitureView>().furniture = false;
    assert_eq!(state(&mut app), 0);
    app.world_mut().resource_mut::<FurnitureView>().furniture = true;
    assert_eq!(state(&mut app), first);
}

/// Nur Leuchtendes behält sein eigenes `emissive`; alles andere nimmt das Raumlicht.
#[test]
fn material_im_raumlicht() {
    let map = LightMap::new(&mut Assets::default(), []);
    let plain = Surface {
        color: [0.5, 0.25, 0.125, 1.0],
        metallic: 0.0,
        roughness: 0.75,
        glow: [0.0; 3],
        see_through: false,
        double_sided: false,
    };
    assert!(plain.material(&map).emissive_texture.is_some());
    let glow = Surface {
        glow: [0.75, 0.375, 0.0],
        ..plain
    };
    let material = glow.material(&map);
    assert!(material.emissive_texture.is_none());
    assert_eq!(material.emissive, LinearRgba::rgb(0.75, 0.375, 0.0));
    let glass = Surface {
        see_through: true,
        ..plain
    };
    assert_eq!(glass.material(&map).alpha_mode, AlphaMode::Blend);
    assert_ne!(glass.key(), plain.key());
    let metal = Surface {
        metallic: 0.75,
        double_sided: true,
        ..plain
    };
    let material = metal.material(&map);
    assert_eq!(
        (material.metallic, material.perceptual_roughness),
        (0.75, 0.75)
    );
    assert!(material.double_sided && material.cull_mode.is_none());
    assert!(plain.material(&map).cull_mode.is_some());
}

/// Ein Teil aus einem Mesh von Bevy.
fn part_of(mesh: &Mesh, surface: Surface) -> Part {
    let vectors = |id| -> Vec<Vec3> {
        let values = mesh.attribute(id).unwrap().as_float3().unwrap();
        values.iter().copied().map(Vec3::from).collect()
    };
    let indices: Vec<u32> = mesh.indices().unwrap().iter().map(|i| i as u32).collect();
    Part {
        name: "".into(),
        surface,
        positions: vectors(Mesh::ATTRIBUTE_POSITION),
        normals: vectors(Mesh::ATTRIBUTE_NORMAL),
        triangles: indices.as_chunks::<3>().0.to_vec(),
    }
}

/// Die Schattenform ist gröber und liegt im Modell, sonst verdunkelte sie es. Dünnes und
/// Glas werfen keinen Schatten.
#[test]
fn schattenform_ist_grob_und_liegt_innen() {
    let surface = Surface {
        color: [1.0; 4],
        metallic: 0.0,
        roughness: 0.5,
        glow: [0.0; 3],
        see_through: false,
        double_sided: false,
    };
    let ball = part_of(&Sphere::new(0.3).mesh().uv(64, 32), surface);
    let shadow = Shadow::of(std::slice::from_ref(&ball));
    let (fine, coarse) = (ball.triangles.len(), shadow.triangles.len());
    assert!(coarse > 100 && 2 * coarse < fine, "{coarse} statt {fine}");
    for p in &shadow.positions {
        let r = p.length();
        assert!(r < 0.3 + 1e-4 && r > 0.3 - SHADOW_GRID / 2.0, "{r}");
    }
    let glass = Surface {
        see_through: true,
        ..surface
    };
    let rod = Cylinder::new(0.01, 0.8).mesh().build();
    let rod = rod.translated_by(Vec3::splat(0.025));
    for part in [
        part_of(&rod, surface),
        Part {
            surface: glass,
            ..ball
        },
    ] {
        assert!(Shadow::of(&[part]).triangles.is_empty());
    }
}

/// Bett mit Matratze in 0,5 m und Kopfteil bis 0,92 m.
fn bed() -> Vec<u8> {
    bed_of([0.58, 0.92, 1.015])
}

fn bed_of([x, head, z]: [f32; 3]) -> Vec<u8> {
    glb(&[
        block([-x, 0.0, -z], [x, 0.5, z], 0),
        block([-x, 0.5, -z], [x, head, -z + 0.065], 0),
    ])
}

/// Die ganze Ansicht, wie `main` sie aufbaut: Jedes Möbel ist genau einmal gezeichnet,
/// als Modell oder als Kasten, und wer im Bett liegt, liegt auf der Matratze.
#[test]
fn ansicht_zeigt_modell_oder_kasten() {
    let mut app = town_with(SimTime::at(1, 3, 30), TimeScale::X1, |registry| {
        let file = |model: &str| match model {
            "props/furniture/sofa.glb" => None,
            "props/furniture/bed.glb" => Some(bed()),
            "props/furniture/bed_metal.glb" => Some(bed_of([0.45, 0.8, 1.0])),
            model => Some(hull_of(registry, model)),
        };
        let mut set = ModelSet::read(registry, |model| Ok(file(model))).0;
        set.leaves = leaf_set(|kind| (kind != LeafKind::Interior).then(|| leaf_glb(kind))).leaves;
        set
    });
    let world = app.world_mut();
    let mut drawn: BTreeMap<String, usize> = BTreeMap::new();
    let mut things = world.query::<(&Name, &Mesh3d)>();
    let meshes = world.resource::<Assets<Mesh>>();
    for (name, mesh) in things.iter(world) {
        let kind = name.split(' ').next().unwrap();
        let quaders = meshes.get(&mesh.0).unwrap().indices().unwrap().len() / 36;
        *drawn.entry(kind.to_owned()).or_default() += quaders;
    }
    let furn = &world.resource::<Furniture>().0;
    let of = |kind: &str| furn.boxes.iter().filter(|b| b.object_type == kind).count();
    let (sofas, beds) = (of("sofa"), of("bed") + of("bed_metal"));
    let models = furn.boxes.len() - sofas + beds;
    assert!(sofas > 0 && beds > 0);
    assert_eq!((drawn["moebel"], drawn["moebel-leisten"]), (sofas, sofas));
    assert_eq!((drawn["modell"], drawn["schatten"]), (models, models));
    let triangles = world.resource::<ModelSet>().triangles(furn);
    assert_eq!(triangles as usize, 12 * models);

    // Vier Quader je Modell. Dazu kommt je Tür die Form für den Schatten oder, bei den
    // Zimmertüren, das alte Blatt.
    let doors = &world.resource::<crate::doors::Doors>().all;
    let of = |kind| doors.iter().filter(|d| d.kind == kind).count();
    assert_eq!(drawn["türblatt"], 4 * (61 - of(LeafKind::Interior)));
    assert_eq!(drawn["tür"], 61);
    let kinds = doors.iter().map(|d| d.kind);
    let triangles = world.resource::<ModelSet>().leaf_triangles(kinds);
    assert_eq!(triangles as usize, 12 * drawn["türblatt"]);

    let layout = &world.resource::<Content>().layout;
    let postures = (0..10_000).map(|slot| layout.posture(slot));
    let lying: Vec<f32> = postures
        .filter_map(|p| match p {
            Posture::Lying { surface } => Some(surface),
            _ => None,
        })
        .collect();
    assert_eq!(lying.len(), beds);
    assert!(lying.iter().all(|y| (y - 0.5).abs() < 1e-4), "{lying:?}");
}

/// `--assets` nennt den Ordner, `--kaesten` liest gar nichts.
#[test]
fn optionen_waehlen_die_modelle() {
    let registry = registry();
    let dir = std::env::temp_dir().join(format!("modelle-{}", std::process::id()));
    let file = dir.join("props/furniture/bed.glb");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, bed()).unwrap();
    let door = dir.join(LeafKind::Glass.path());
    std::fs::create_dir_all(door.parent().unwrap()).unwrap();
    std::fs::write(&door, leaf_glb(LeafKind::Glass)).unwrap();
    let count = |more: &[&str]| {
        let list = ["--assets", dir.to_str().unwrap()];
        let list = list.iter().chain(more).map(|&s| s.to_owned());
        let set = crate::read_models(&args::parse(list).unwrap(), &registry);
        (set.count(), set.leaf_count())
    };
    let (with, without) = (count(&[]), count(&["--kaesten"]));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(with, (Some((1, wanted(&registry))), Some((1, 3))));
    assert_eq!(without, (None, None));
}

/// Wer liegt, liegt auf der Matratze und nicht auf dem Kopfteil, in jeder Drehung.
#[test]
fn liegehoehe_kommt_aus_dem_modell() {
    let registry = registry();
    let furn = furnished(&registry);
    for (kind, size, wanted) in [
        ("bed", [0.58, 0.92, 1.015], 31),
        ("bed_metal", [0.45, 0.8, 1.0], 5),
    ] {
        let file = &registry.objects[kind].model;
        let (set, _) = ModelSet::read(&registry, |m| Ok((m == file).then(|| bed_of(size))));
        let mut count = 0;
        for p in furn.placements.iter().filter(|p| p.object_type == kind) {
            let top = set.surface(p, p.slots[0].point_mm).unwrap();
            assert!((top - 0.5).abs() < 1e-4, "{}: {top}", p.object);
            // Am Kopfteil, gut 3 cm vor seiner Rückseite.
            let head = turn(p.pose.rot, Vec3::new(0.0, 0.0, 0.035 - size[2])) * 1_000.0;
            let at = [p.pose.x_mm + head.x as i32, 0, p.pose.y_mm + head.z as i32];
            assert!((set.surface(p, at).unwrap() - size[1]).abs() < 1e-4);
            assert_eq!(set.surface(p, [at[0] + 5_000, 0, at[2]]), None);
            count += 1;
        }
        assert_eq!(count, wanted, "{kind}");
    }
}
