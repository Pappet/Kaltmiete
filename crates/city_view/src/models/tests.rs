//! Alle GLBs entstehen hier im Speicher; keine Datei aus `assets/` ist nötig.

use super::*;
use city_graybox::Side;
use serde_json::{Value, json};

use crate::walk_tests::registry;

/// Teil eines Test-GLB: ein Quader.
struct Block {
    min: [f32; 3],
    max: [f32; 3],
    material: usize,
    /// Felder des Knotens (Verschiebung, Drehung).
    node: Value,
}

fn block(min: [f32; 3], max: [f32; 3], material: usize) -> Block {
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

fn pack(json: &Value, bin: &[u8]) -> Vec<u8> {
    let pad = |mut data: Vec<u8>, with: u8| {
        data.resize(data.len().next_multiple_of(4), with);
        data
    };
    let chunks = [
        (0x4E4F_534A_u32, pad(json.to_string().into_bytes(), b' ')),
        (0x004E_4942, pad(bin.to_vec(), 0)),
    ];
    let len = 12 + chunks.iter().map(|(_, c)| 8 + c.len()).sum::<usize>();
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend((len as u32).to_le_bytes());
    for (kind, data) in chunks {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(data);
    }
    out
}

fn glb(blocks: &[Block]) -> Vec<u8> {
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

/// Zahl der Typen, für die der Content ein Modell nennt.
fn wanted(registry: &Registry) -> u32 {
    let named = registry.objects.values().filter(|o| !o.model.is_empty());
    named.count() as u32
}

fn furnished(registry: &Registry) -> Furnishing {
    city_graybox::furnish_registry(registry, "mini").unwrap().1
}

fn light(furn: &Furnishing) -> LightMap {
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
    let cases: [(&str, Break); 12] = [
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
    assert_eq!(kept, want.into());
    // Kollider und Fadenkreuz lesen die Posen, die bleiben alle.
    assert_eq!(boxes.placements, furn.placements);
    let drawn: usize = merge(&furn, &set, &light(&furn))
        .iter()
        .map(|b| b.indices.len() / 36)
        .sum();
    assert_eq!(drawn + boxes.boxes.len(), furn.boxes.len());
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
    for p in furn.placements.iter().filter(|p| p.footprint.is_some()) {
        let one = Furnishing {
            placements: vec![p.clone()],
            ..default()
        };
        let [batch] = &merge(&one, &set, &light)[..] else {
            panic!("{}", p.object);
        };
        let points = || batch.positions.iter().copied().map(Vec3::from);
        let (min, max) = (points().reduce(Vec3::min), points().reduce(Vec3::max));
        let b = furn.boxes.iter().find(|b| b.object == p.object).unwrap();
        for (got, want) in [(min, b.min_mm), (max, b.max_mm)] {
            let off = got.unwrap() - Vec3::from(want.map(mm_to_meters));
            assert!(off.abs().max_element() < 0.0015, "{}: {off}", p.object);
        }
        assert_eq!((&batch.building, batch.floor), (&p.building, p.floor));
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
    for p in furn.placements.iter().filter(|p| p.footprint.is_some()) {
        let one = Furnishing {
            placements: vec![p.clone()],
            ..default()
        };
        let batch = &merge(&one, &set, &light)[0];
        assert_eq!(batch.uvs.len(), batch.positions.len());
        for t in batch.indices.chunks(3) {
            let normal = Vec3::from(batch.normals[t[0] as usize]);
            let facing = Facing::ALL
                .into_iter()
                .find(|f| normal.dot(Vec3::from(f.normal().map(|n| n as f32))) > 0.999);
            let want = light.uv(Some(p.place), facing.unwrap());
            assert!(
                t.iter().all(|&i| batch.uvs[i as usize] == want),
                "{}",
                p.object
            );
        }
    }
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

/// Gleiche Oberflächen fallen zusammen, Glas bleibt getrennt und wirft keinen Schatten.
/// Modelle folgen Schnitt und Taste `M` wie Kästen.
#[test]
fn meshes_folgen_schnitt_und_taste() {
    let registry = registry();
    let furn = furnished(&registry);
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
    let levels: std::collections::BTreeSet<_> = furn
        .placements
        .iter()
        .filter(|p| p.footprint.is_some())
        .map(|p| (&p.building, p.floor))
        .collect();
    assert_eq!(meshes.len(), 3 * levels.len());
    assert_eq!(materials.len(), 3, "ein Material je Oberfläche");

    let state = |app: &mut App| {
        app.update();
        let world = app.world_mut();
        let mut items = world.query::<(&FurnitureItem, &Visibility, Has<NotShadowCaster>)>();
        let mut shown = std::collections::BTreeSet::new();
        let mut no_shadow = 0;
        for (item, visible, clear) in items.iter(world) {
            no_shadow += usize::from(clear);
            if *visible != Visibility::Hidden {
                shown.insert(item.floor);
                assert!(item.building.is_none() || item.floor <= 0);
            }
        }
        assert_eq!(no_shadow, levels.len());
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
}

/// Wer liegt, liegt auf der Matratze und nicht auf dem Kopfteil, in jeder Drehung.
#[test]
fn liegehoehe_kommt_aus_dem_modell() {
    let registry = registry();
    let furn = furnished(&registry);
    let bed = glb(&[
        block([-0.58, 0.0, -1.015], [0.58, 0.5, 1.015], 0),
        block([-0.58, 0.5, -1.015], [0.58, 0.92, -0.95], 0),
    ]);
    let (set, _) = ModelSet::read(&registry, |m| {
        Ok((m == "props/furniture/bed.glb").then(|| bed.clone()))
    });
    let beds = furn.placements.iter().filter(|p| p.object_type == "bed");
    let mut count = 0;
    for p in beds {
        let top = set.surface(p, p.slots[0].point_mm).unwrap();
        assert!((top - 0.5).abs() < 1e-4, "{}: {top}", p.object);
        // Am Kopfteil, 0,98 m hinter dem Ursprung.
        let head = turn(p.pose.rot, Vec3::new(0.0, 0.0, -0.98)) * 1_000.0;
        let at = [p.pose.x_mm + head.x as i32, 0, p.pose.y_mm + head.z as i32];
        assert!((set.surface(p, at).unwrap() - 0.92).abs() < 1e-4);
        assert_eq!(set.surface(p, [at[0] + 5_000, 0, at[2]]), None);
        count += 1;
    }
    assert_eq!(count, 36);
}
