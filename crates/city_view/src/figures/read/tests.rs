//! Alle GLBs entstehen hier im Speicher; keine Datei aus `assets/` ist nötig.
//!
//! Die Mini-Figur hat zwei Knochen: `Root` 0,5 m über dem Boden und darüber, 1 m höher,
//! `Arm.L`. Die Armature darüber ist um 90° um die Hochachse gedreht und um 0,25 m
//! gehoben, damit auffällt, wer sie vergisst. Am `Root` hängt ein rotes Dreieck, am
//! `Arm.L` ein weißes, dessen erste Ecke 1 m über dem Gelenk liegt.

use super::super::acts;
use super::*;
use crate::glb::pack;
use bevy::animation::AnimatedBy;
use bevy::animation::graph::{AnimationGraph, AnimationGraphHandle};
use serde_json::{Value, json};
use std::f32::consts::FRAC_1_SQRT_2;

const F32: u32 = 5126;
const U16: u32 = 5123;
const U8: u32 = 5121;

/// Ecke des weißen Dreiecks über dem Gelenk.
const TIP: Vec3 = Vec3::new(0.0, 2.5, 0.0);
const RED: [f32; 3] = [1.0, 0.0, 0.0];
const WHITE: [f32; 3] = [1.0; 3];

/// Ein GLB als JSON und Puffer, damit Tests beides verderben können.
pub struct Draft {
    pub json: Value,
    pub bin: Vec<u8>,
}

impl Draft {
    fn new(nodes: Value) -> Self {
        let json = json!({
            "asset": { "version": "2.0" },
            "scene": 0, "scenes": [{ "nodes": [0] }],
            "nodes": nodes, "accessors": [], "bufferViews": [], "buffers": [{}],
        });
        Self {
            json,
            bin: Vec::new(),
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut json = self.json.clone();
        json["buffers"][0]["byteLength"] = json!(self.bin.len());
        pack(&json, &self.bin)
    }

    /// Hängt `rows` an und nennt den Index des Accessors.
    fn add<const N: usize>(&mut self, component: u32, rows: &[[f32; N]]) -> usize {
        let shape = match N {
            1 => "SCALAR",
            3 => "VEC3",
            4 => "VEC4",
            _ => "MAT4",
        };
        let start = self.bin.len();
        for &x in rows.as_flattened() {
            match component {
                F32 => self.bin.extend(x.to_le_bytes()),
                U16 => self.bin.extend((x as u16).to_le_bytes()),
                _ => self.bin.push(x as u8),
            }
        }
        let views = self.json["bufferViews"].as_array_mut().unwrap();
        views.push(json!({
            "buffer": 0, "byteOffset": start, "byteLength": self.bin.len() - start,
        }));
        let view = views.len() - 1;
        let accessors = self.json["accessors"].as_array_mut().unwrap();
        accessors.push(json!({
            "bufferView": view, "componentType": component, "type": shape, "count": rows.len(),
        }));
        accessors.len() - 1
    }

    /// Wie [`Self::add`] mit Zahlen von 0 bis 1, als ganze Zahlen abgelegt.
    fn add_normalized<const N: usize>(&mut self, component: u32, rows: &[[f32; N]]) -> usize {
        let full = if component == U16 { 65_535.0 } else { 255.0 };
        let rows: Vec<[f32; N]> = rows.iter().map(|r| r.map(|x| (x * full).round())).collect();
        let index = self.add(component, &rows);
        self.json["accessors"][index]["normalized"] = json!(true);
        index
    }

    /// Attribut `name` von Mesh `mesh`.
    fn attribute(&mut self, mesh: usize, name: &str) -> &mut Value {
        &mut self.json["meshes"][mesh]["primitives"][0]["attributes"][name]
    }
}

fn push(list: &mut Value, item: Value) {
    list.as_array_mut().unwrap().push(item);
}

/// Armature und die zwei Knochen.
fn bones() -> Vec<Value> {
    vec![
        json!({ "name": "Armature", "children": [1], "translation": [0.0, 0.25, 0.0],
                "rotation": [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2] }),
        json!({ "name": "Root", "children": [2], "translation": [0.0, 0.25, 0.0] }),
        json!({ "name": "Arm.L", "translation": [0.0, 1.0, 0.0] }),
    ]
}

/// Eine gültige Figur. `lod0` hat beide Dreiecke, `lod1` und der Schatten nur das rote,
/// `lod2` nur das weiße. Zahlen stehen mal als Kommazahl und mal normiert da.
pub fn figure() -> Draft {
    let mut nodes = bones();
    for (i, name) in [SHADOW, "lod0", "lod1", "lod2"].iter().enumerate() {
        // Bei einem Skin zählt die Lage dieses Knotens nicht.
        nodes.push(json!({ "name": name, "mesh": i, "skin": 0, "translation": [9.0, 9.0, 9.0] }));
    }
    nodes[0]["children"] = json!([1, 3, 4, 5, 6]);
    let mut out = Draft::new(json!(nodes));

    let turn = Quat::from_rotation_y(90_f32.to_radians());
    let joint = |y| Mat4::from_rotation_translation(turn, Vec3::Y * y).inverse();
    let bind = out.add(F32, &[0.5, 1.5].map(|y| joint(y).to_cols_array()));
    out.json["skins"] = json!([{ "joints": [1, 2], "inverseBindMatrices": bind }]);
    out.json["materials"] = json!([{ "pbrMetallicRoughness": {
        "metallicFactor": 0.0, "roughnessFactor": 0.75 } }]);
    out.json["meshes"] = json!([]);

    let red = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.5, 0.0]];
    let white = [TIP.to_array(), [0.0, 1.5, 0.0], [1.0, 1.5, 0.0]];
    for (part, (red_too, white_too)) in [(true, false), (true, true), (true, false), (false, true)]
        .into_iter()
        .enumerate()
    {
        let mut corners = Vec::new();
        corners.extend(red.iter().filter(|_| red_too).map(|&p| (p, 0.0, RED)));
        corners.extend(white.iter().filter(|_| white_too).map(|&p| (p, 1.0, WHITE)));
        let positions: Vec<[f32; 3]> = corners.iter().map(|c| c.0).collect();
        let joints: Vec<[f32; 4]> = corners.iter().map(|c| [c.1, 0.0, 0.0, 0.0]).collect();
        let weights = vec![[1.0, 0.0, 0.0, 0.0]; corners.len()];
        let position = out.add(F32, &positions);
        for (key, value) in [("min", -9.0), ("max", 9.0)] {
            out.json["accessors"][position][key] = json!(vec![value; 3]);
        }
        let mut attributes = json!({ "POSITION": position });
        if part == 0 {
            attributes["JOINTS_0"] = json!(out.add(U8, &joints));
            attributes["WEIGHTS_0"] = json!(out.add_normalized(U8, &weights));
        } else {
            attributes["JOINTS_0"] = json!(out.add(U16, &joints));
            attributes["WEIGHTS_0"] = json!(out.add(F32, &weights));
            attributes["NORMAL"] = json!(out.add(F32, &vec![[0.0, 0.0, 2.0]; corners.len()]));
            let rgba: Vec<[f32; 4]> = corners
                .iter()
                .map(|&(_, _, [r, g, b])| [r, g, b, 1.0])
                .collect();
            let rgb: Vec<[f32; 3]> = corners.iter().map(|c| c.2).collect();
            attributes["COLOR_0"] = json!(match part {
                1 => out.add_normalized(U16, &rgba),
                2 => out.add_normalized(U8, &rgba),
                _ => out.add(F32, &rgb),
            });
        }
        let mesh = json!({ "primitives": [{ "attributes": attributes, "material": 0 }] });
        out.json["meshes"].as_array_mut().unwrap().push(mesh);
    }
    out
}

/// Wie [`figure`] ohne die genannten Teile.
pub fn figure_without(gone: &[&str]) -> Draft {
    let mut out = figure();
    for node in out.json["nodes"].as_array_mut().unwrap() {
        if gone.iter().any(|name| node["name"] == *name) {
            node.as_object_mut().unwrap().remove("mesh");
        }
    }
    out
}

/// Gültige Clips. In allen dreht sich `Arm.L` in 1 s um 120° um seine Z-Achse; nur
/// `Walk_Loop` hebt dazu `Root` an, in Stufen.
pub fn clips() -> Draft {
    let mut out = Draft::new(json!(bones()));
    let half = 60_f32.to_radians();
    let times = out.add(F32, &[[0.0], [1.0]]);
    let turns = out.add(
        F32,
        &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half.sin(), half.cos()]],
    );
    let lifts = out.add(F32, &[[0.0, 0.25, 0.0], [0.0, 0.75, 0.0]]);
    let animations = CLIPS.map(|name| {
        json!({
            "name": name,
            "channels": [{ "sampler": 0, "target": { "node": 2, "path": "rotation" } }],
            "samplers": [{ "input": times, "output": turns }],
        })
    });
    out.json["animations"] = json!(animations);
    let walk = &mut out.json["animations"][1];
    push(
        &mut walk["channels"],
        json!({ "sampler": 1, "target": { "node": 1, "path": "translation" } }),
    );
    push(
        &mut walk["samplers"],
        json!({ "input": times, "output": lifts, "interpolation": "STEP" }),
    );
    out.json["scenes"][0]["extras"] = json!({
        "leg_factor": 1.042,
        "stride_m": { "Walk_Loop": 1.355 },
        "clip_s": BTreeMap::from(CLIPS.map(|name| (name, 1.0))),
        "Notiz": "stört nicht",
    });
    out
}

/// Wie [`clips`], dazu alle Clips für Tätigkeiten, ebenfalls 1 s lang. Nur im Knien hält der
/// Arm still, um 90° nach hinten gekippt.
pub fn acting_clips() -> Draft {
    let mut out = clips();
    let times = out.add(F32, &[[0.0], [1.0]]);
    let still = out.add(F32, &[[0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2]; 2]);
    let turns = out.json["animations"][0].clone();
    for act in acts::Clip::ALL {
        let mut clip = turns.clone();
        clip["name"] = json!(act.name());
        if act == acts::Clip::Kneel {
            clip["samplers"] = json!([{ "input": times, "output": still }]);
        }
        push(&mut out.json["animations"], clip);
        out.json["scenes"][0]["extras"]["clip_s"][act.name()] = json!(1.0);
    }
    out
}

/// Wie [`acting_clips`], aber im Sitzen kippt der Arm um 90° nach hinten, und im Liegen liegt die
/// ganze Figur auf dem Boden, die Füße im Ursprung und der Kopf hinten (+Z).
pub fn resting_clips() -> Draft {
    let mut out = acting_clips();
    let times = out.add(F32, &[[0.0], [1.0]]);
    // Um die Z-Achse des Knochens; die Armature dreht sie auf die X-Achse der Figur.
    let turns = out.add(F32, &[[0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2]; 2]);
    let still = out.add(F32, &[[0.0, 0.0, 0.0, 1.0]; 2]);
    // Der Wurzelknochen sitzt im Stehen auf 0,5 m. Im Liegen ist er am Boden und so weit hinter
    // den Füßen; die Armature hebt um 0,25 m und dreht um 90°.
    let down = out.add(F32, &[[-0.5, -0.25, 0.0]; 2]);
    let channel = |sampler: usize, node: usize, path: &str| json!({ "sampler": sampler, "target": { "node": node, "path": path } });
    let sampler = |output: usize| json!({ "input": times, "output": output });
    for clip in out.json["animations"].as_array_mut().unwrap() {
        if clip["name"] == "Sitting_Idle_Loop" {
            clip["samplers"] = json!([sampler(turns)]);
        } else if clip["name"] == "LayToIdle" {
            clip["samplers"] = json!([sampler(turns), sampler(still), sampler(down)]);
            clip["channels"] = json!([
                channel(0, 1, "rotation"),
                channel(1, 2, "rotation"),
                channel(2, 1, "translation"),
            ]);
        }
    }
    out
}

/// Was an [`kneeler`] unter `Root` hängt, mit der Höhe (Meter) im Stehen.
pub const LIMBS: [(&str, f32); 7] = [
    ("UpperLeg.L", 0.9),
    ("LowerLeg.L", 0.5),
    ("Foot.L", 0.0),
    ("UpperLeg.R", 0.9),
    ("LowerLeg.R", 0.5),
    ("Foot.R", 0.0),
    ("Wrist.R", 1.0),
];

/// `Root` im Ursprung und daran einzeln alles aus [`LIMBS`], `L` bei −X.
fn limbs() -> Vec<Value> {
    let mut nodes = vec![
        json!({ "name": "Armature", "children": [1] }),
        json!({ "name": "Root", "children": [2, 3, 4, 5, 6, 7, 8] }),
    ];
    nodes.extend(LIMBS.map(|(name, height)| {
        let x = if name.ends_with(".L") { -0.1 } else { 0.1 };
        json!({ "name": name, "translation": [x, height, 0.0] })
    }));
    nodes
}

/// Eine Figur, die nur aus einem flachen Dreieck je Knochen aus [`LIMBS`] besteht, genau
/// auf der Höhe seines Gelenks. In jeder Stufe dieselbe.
pub fn kneeler() -> Draft {
    let mut nodes = limbs();
    for name in ["lod0", "lod1", "lod2", SHADOW] {
        nodes.push(json!({ "name": name, "mesh": 0, "skin": 0 }));
    }
    nodes[0]["children"] = json!([1, 9, 10, 11, 12]);
    let places = LIMBS.map(|(name, y)| [if name.ends_with(".L") { -0.1 } else { 0.1 }, y, 0.0]);
    let mut out = Draft::new(json!(nodes));
    let bind = |at: [f32; 3]| Mat4::from_translation(-Vec3::from(at)).to_cols_array();
    let binds: Vec<_> = [[0.0; 3]].into_iter().chain(places).map(bind).collect();
    let bind = out.add(F32, &binds);
    out.json["skins"] =
        json!([{ "joints": [1, 2, 3, 4, 5, 6, 7, 8], "inverseBindMatrices": bind }]);
    out.json["materials"] = json!([{ "pbrMetallicRoughness": { "metallicFactor": 0.0 } }]);
    let corners = places.map(|[x, y, z]| [[x, y, z], [x + 0.05, y, z], [x, y, z + 0.05]]);
    let joints: [[f32; 4]; 7] = std::array::from_fn(|i| [i as f32 + 1.0, 0.0, 0.0, 0.0]);
    let count = 3 * LIMBS.len();
    let position = out.add(F32, corners.as_flattened());
    for (key, value) in [("min", -9.0), ("max", 9.0)] {
        out.json["accessors"][position][key] = json!(vec![value; 3]);
    }
    let attributes = json!({
        "POSITION": position,
        "NORMAL": out.add(F32, &vec![[0.0, 1.0, 0.0]; count]),
        "COLOR_0": out.add(F32, &vec![WHITE; count]),
        "JOINTS_0": out.add(U16, joints.map(|j| [j; 3]).as_flattened()),
        "WEIGHTS_0": out.add(F32, &vec![[1.0, 0.0, 0.0, 0.0]; count]),
    });
    out.json["meshes"] = json!([{ "primitives": [{ "attributes": attributes, "material": 0 }] }]);
    out
}

/// Clips zu [`kneeler`], alle 1 s lang. Bewegt wird sie nur im Knien: `keys` nennt je
/// Stützstelle die Zeit und die Höhen der Knochen aus [`LIMBS`].
pub fn kneeling_clips(keys: &[(f32, [f32; LIMBS.len()])]) -> Draft {
    let mut out = Draft::new(json!(limbs()));
    let times = out.add(F32, &[[0.0], [1.0]]);
    let still = out.add(F32, &[[0.0, 0.0, 0.0, 1.0]; 2]);
    let acts = acts::Clip::ALL.map(acts::Clip::name);
    let names: Vec<&str> = CLIPS.into_iter().chain(acts).collect();
    let mut animations: Vec<Value> = names
        .iter()
        .map(|name| {
            json!({
                "name": name,
                "channels": [{ "sampler": 0, "target": { "node": 1, "path": "rotation" } }],
                "samplers": [{ "input": times, "output": still }],
            })
        })
        .collect();
    let own: Vec<[f32; 1]> = keys.iter().map(|k| [k.0]).collect();
    let own = out.add(F32, &own);
    let kneel = names
        .iter()
        .position(|n| *n == acts::Clip::Kneel.name())
        .unwrap();
    for i in 0..LIMBS.len() {
        let x = if i < 3 { -0.1 } else { 0.1 };
        let places: Vec<[f32; 3]> = keys.iter().map(|k| [x, k.1[i], 0.0]).collect();
        let output = out.add(F32, &places);
        push(
            &mut animations[kneel]["channels"],
            json!({ "sampler": i + 1, "target": { "node": i + 2, "path": "translation" } }),
        );
        push(
            &mut animations[kneel]["samplers"],
            json!({ "input": own, "output": output }),
        );
    }
    out.json["animations"] = json!(animations);
    let lengths: BTreeMap<&str, f32> = names.into_iter().map(|name| (name, 1.0)).collect();
    out.json["scenes"][0]["extras"] = json!({
        "leg_factor": 1.0, "stride_m": { "Walk_Loop": 1.3 }, "clip_s": lengths,
    });
    out
}

/// Wohin die Knochen eine Ecke tragen, wie es der Shader rechnet. `local` liefert die
/// Lage eines Knochens gegenüber dem über ihm.
fn carried(skeleton: &Skeleton, bone: usize, at: Vec3, local: impl Fn(&Bone) -> Mat4) -> Vec3 {
    let (mut to_scene, mut next) = (skeleton.inverse_bind[bone], Some(bone));
    while let Some(i) = next {
        to_scene = local(&skeleton.bones[i]) * to_scene;
        next = skeleton.bones[i].parent;
    }
    (skeleton.base.to_matrix() * to_scene).transform_point3(at)
}

#[track_caller]
fn assert_near(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-5, "{a} statt {b}");
}

#[test]
fn liest_stufen_und_farben() {
    let figure = Figure::read(&figure().bytes()).unwrap();
    assert_eq!(figure.colors, [RED, WHITE]);
    assert_eq!(figure.surface.roughness, 0.75);
    let [full, middle, coarse] = &figure.stages[..] else {
        panic!("{} Stufen", figure.stages.len());
    };
    assert_eq!(figure.drawn, [0, 1, 2]);
    let corners = [full, middle, coarse, &figure.shadow].map(Mesh::count_vertices);
    assert_eq!(corners, [6, 3, 3, 3]);

    let floats = |mesh: &Mesh, id| mesh.attribute(id).unwrap().as_float3().unwrap().to_vec();
    let positions = floats(full, Mesh::ATTRIBUTE_POSITION);
    assert_eq!(positions[1], [1.0, 0.0, 0.0]);
    assert_eq!(positions[3], TIP.to_array());
    assert_eq!(floats(full, Mesh::ATTRIBUTE_NORMAL), [[0.0, 0.0, 1.0]; 6]);
    let quads = |mesh: &Mesh, id| match mesh.attribute(id) {
        Some(VertexAttributeValues::Float32x4(v)) => v.clone(),
        other => panic!("{other:?}"),
    };
    let red = [1.0, 0.0, 0.0, 1.0];
    let want = [red, red, red, [1.0; 4], [1.0; 4], [1.0; 4]];
    assert_eq!(quads(full, Mesh::ATTRIBUTE_COLOR), want);
    // Normierte Bytes und Kommazahlen ergeben dieselben Farben.
    assert_eq!(quads(middle, Mesh::ATTRIBUTE_COLOR), [red; 3]);
    assert_eq!(quads(coarse, Mesh::ATTRIBUTE_COLOR), [[1.0; 4]; 3]);
    for (mesh, bones) in [
        (full, vec![0, 0, 0, 1, 1, 1]),
        (coarse, vec![1; 3]),
        (&figure.shadow, vec![0; 3]),
    ] {
        let Some(VertexAttributeValues::Uint16x4(index)) =
            mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
        else {
            panic!("Knochen fehlen");
        };
        assert_eq!(index.iter().map(|i| i[0]).collect::<Vec<_>>(), bones);
        let weights = quads(mesh, Mesh::ATTRIBUTE_JOINT_WEIGHT);
        assert!(weights.iter().all(|w| *w == [1.0, 0.0, 0.0, 0.0]));
        // Je benutztem Knochen eine Hülle, damit die Begrenzung ihm folgt.
        let hulls = mesh.skinned_mesh_bounds().unwrap().aabbs.len();
        assert_eq!(hulls, bones.iter().collect::<BTreeSet<_>>().len());
    }
    let indices: Vec<usize> = full.indices().unwrap().iter().collect();
    assert_eq!(indices, [0, 1, 2, 3, 4, 5]);
}

/// Fehlt eine der gröberen Stufen, gilt die nächstfeinere, und die Figur bleibt brauchbar.
#[test]
fn fehlende_stufe_gilt_die_feinere() {
    for (gone, drawn, corners, missing) in [
        (&[][..], [0, 1, 2], &[6, 3, 3][..], &[][..]),
        (&["lod1"], [0, 0, 1], &[6, 3], &["lod1"]),
        (&["lod2"], [0, 1, 1], &[6, 3], &["lod2"]),
        (&["lod1", "lod2"], [0, 0, 0], &[6], &["lod1", "lod2"]),
    ] {
        let figure = Figure::read(&figure_without(gone).bytes()).unwrap();
        assert_eq!(figure.drawn, drawn, "ohne {gone:?}");
        let found: Vec<usize> = figure.stages.iter().map(Mesh::count_vertices).collect();
        assert_eq!(found, corners, "ohne {gone:?}");
        assert_eq!(figure.missing().collect::<Vec<_>>(), missing);
    }
}

/// Die Grundfarbe des Materials gilt zusätzlich zu der an der Ecke.
#[test]
fn material_faerbt_die_ecken() {
    let mut draft = figure();
    draft.json["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"] =
        json!([0.5, 1.0, 0.25, 1.0]);
    let figure = Figure::read(&draft.bytes()).unwrap();
    assert_eq!(figure.colors, [[0.5, 0.0, 0.0], [0.5, 1.0, 0.25]]);
    assert_eq!(figure.surface.color, [1.0; 4]);
}

/// Kleine Rundungsfehler der Gewichte gleicht der Leser aus.
#[test]
fn gewichte_ergeben_genau_eins() {
    let mut draft = figure();
    let weights = draft.add(F32, &[[0.597, 0.398, 0.0, 0.0]; 6]);
    *draft.attribute(1, "WEIGHTS_0") = json!(weights);
    let figure = Figure::read(&draft.bytes()).unwrap();
    let Some(VertexAttributeValues::Float32x4(weights)) =
        figure.stages[0].attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
    else {
        panic!("Gewichte fehlen");
    };
    for found in weights {
        let want = Vec4::new(0.6, 0.4, 0.0, 0.0);
        assert!(Vec4::from(*found).distance(want) < 1e-6, "{found:?}");
    }
}

/// In Ruhe tragen die Knochen jede Ecke genau dorthin, wo sie schon ist. Mit gedrehtem
/// Arm stimmt sie mit der Rechnung von Hand überein.
#[test]
fn bindepose_mit_handrechnung() {
    let skeleton = Figure::read(&figure().bytes()).unwrap().skeleton;
    let names: Vec<&str> = skeleton.bones.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["Root", "Arm.L"]);
    let parents: Vec<_> = skeleton.bones.iter().map(|b| b.parent).collect();
    assert_eq!(parents, [None, Some(0)]);
    assert_near(skeleton.base.translation, Vec3::new(0.0, 0.25, 0.0));
    for (bone, at) in [(0, Vec3::new(1.0, 0.0, 0.0)), (1, TIP)] {
        assert_near(carried(&skeleton, bone, at, |b| b.rest.to_matrix()), at);
    }
    // Um 90° um die Z-Achse des Knochens: Sein Oben wird zu seinem −X, und das zeigt mit
    // der gedrehten Armature nach +Z.
    let raised = carried(&skeleton, 1, TIP, |bone| {
        let mut local = bone.rest;
        if bone.name == "Arm.L" {
            local.rotate_local_z(90_f32.to_radians());
        }
        local.to_matrix()
    });
    assert_near(raised, Vec3::new(0.0, 1.5, 1.0));
}

/// Peters erste Figuren haben noch den Laufclip samt Schrittlänge. Mit und ohne ihn liest die
/// Ansicht dasselbe.
#[test]
fn alte_clips_mit_laufen() {
    let new = Clips::read(&clips().bytes()).unwrap();
    assert!(!new.by_name.contains_key("Jog_Fwd_Loop"));
    let mut draft = clips();
    let mut jog = draft.json["animations"][0].clone();
    jog["name"] = json!("Jog_Fwd_Loop");
    draft.json["animations"]
        .as_array_mut()
        .unwrap()
        .insert(2, jog);
    let extras = &mut draft.json["scenes"][0]["extras"];
    extras["stride_m"]["Jog_Fwd_Loop"] = json!(4.2);
    extras["clip_s"]["Jog_Fwd_Loop"] = json!(1.0);
    let old = Clips::read(&draft.bytes()).unwrap();
    assert_eq!(old.by_name.len(), CLIPS.len() + 1);
    for clip in CLIPS {
        let length = |of: &Clips| (of.by_name[clip].duration(), of.measures.clip_s[clip]);
        assert_eq!(length(&old), length(&new), "{clip}");
    }
    let walk = |of: &Clips| of.measures.stride_m["Walk_Loop"];
    assert_eq!(walk(&old), walk(&new));
    let skeleton = Figure::read(&figure().bytes()).unwrap().skeleton;
    assert_eq!(old.fits(&skeleton), Ok(()));
}

#[test]
fn liest_clips_und_kennwerte() {
    let clips = Clips::read(&clips().bytes()).unwrap();
    assert_eq!(clips.by_name.len(), CLIPS.len());
    let measures = &clips.measures;
    assert_eq!(measures.leg_factor, 1.042);
    assert_eq!(measures.stride_m["Walk_Loop"], 1.355);
    let turn = |clip: &str, at| {
        let clip = &clips.by_name[clip];
        assert_eq!(clip.duration(), 1.0);
        let field = animated_field!(Transform::rotation);
        clip.sample_clamped(field, target("Arm.L"), at).unwrap()
    };
    // An den Stützstellen, dazwischen und dahinter. Bei einem Viertel läge das bloße
    // Mitteln der Zahlen 2° daneben.
    for (at, degrees) in [
        (0.0, 0.0),
        (0.25, 30.0),
        (0.5, 60.0),
        (1.0, 120.0),
        (3.0, 120.0),
    ] {
        let want = Quat::from_rotation_z(f32::to_radians(degrees));
        let found = turn("Idle_Loop", at);
        assert!(found.angle_between(want) < 1e-3, "{at}: {found}");
    }
    let height = |clip: &str, at| {
        let field = animated_field!(Transform::translation);
        let clip = &clips.by_name[clip];
        clip.sample_clamped(field, target("Root"), at).unwrap().y
    };
    // In Stufen.
    let steps = [0.0, 0.5, 0.99, 1.0].map(|at| height("Walk_Loop", at));
    assert_eq!(steps, [0.25, 0.25, 0.25, 0.75]);
    // Die anderen Clips heben `Root` nicht; nach dem Gehen muss er wieder herunter.
    for at in [0.0, 1.0] {
        assert_eq!(height("Idle_Loop", at), 0.25);
    }
}

/// `Walk_Loop` ändert Größe und Drehung von `Arm.L`, `Idle_Loop` keins von beiden: Dort
/// gilt die Ruhepose, auch wenn sie gedreht und nicht 1 groß ist.
#[test]
fn groesse_und_ruhepose() {
    let mut draft = clips();
    let rest = Quat::from_rotation_x(40_f32.to_radians());
    draft.json["nodes"][2]["rotation"] = json!(rest.to_array());
    draft.json["nodes"][2]["scale"] = json!([2.0, 3.0, 4.0]);
    let sizes = draft.add(F32, &[[1.0, 2.0, 3.0], [2.0, 3.0, 5.0]]);
    // Die Stützstellen, mit denen `Walk_Loop` `Root` hebt, hier ohne Stufen.
    let lift = draft.json["animations"][1]["samplers"][1].clone();
    let (times, lifts) = (&lift["input"], &lift["output"]);
    let idle = &mut draft.json["animations"][0];
    idle["channels"][0]["target"] = json!({ "node": 1, "path": "translation" });
    idle["samplers"][0]["output"] = lifts.clone();
    let walk = &mut draft.json["animations"][1];
    push(
        &mut walk["channels"],
        json!({ "sampler": 2, "target": { "node": 2, "path": "scale" } }),
    );
    push(
        &mut walk["samplers"],
        json!({ "input": times, "output": sizes }),
    );
    let clips = Clips::read(&draft.bytes()).unwrap();

    let size = |clip: &str, at| {
        let field = animated_field!(Transform::scale);
        let clip = &clips.by_name[clip];
        clip.sample_clamped(field, target("Arm.L"), at).unwrap()
    };
    assert_near(size("Walk_Loop", 0.0), Vec3::new(1.0, 2.0, 3.0));
    assert_near(size("Walk_Loop", 0.25), Vec3::new(1.25, 2.25, 3.5));
    assert_near(size("Walk_Loop", 1.0), Vec3::new(2.0, 3.0, 5.0));
    let idle = &clips.by_name["Idle_Loop"];
    for at in [0.0, 0.5, 1.0] {
        assert_near(size("Idle_Loop", at), Vec3::new(2.0, 3.0, 4.0));
        let field = animated_field!(Transform::rotation);
        let turn = idle.sample_clamped(field, target("Arm.L"), at).unwrap();
        assert!(turn.angle_between(rest) < 1e-3, "{at}: {turn}");
        let field = animated_field!(Transform::translation);
        let place = idle.sample_clamped(field, target("Root"), at).unwrap();
        assert_near(place, Vec3::Y * (0.25 + 0.5 * at));
    }
}

/// Eine einzige Stützstelle hält den Knochen fest.
#[test]
fn eine_stuetzstelle() {
    let mut draft = clips();
    let time = draft.add(F32, &[[0.5]]);
    let place = draft.add(F32, &[[1.0, 2.0, 3.0]]);
    let walk = &mut draft.json["animations"][1];
    walk["samplers"][1] = json!({ "input": time, "output": place });
    let clips = Clips::read(&draft.bytes()).unwrap();
    for at in [0.0, 0.5, 1.0] {
        let field = animated_field!(Transform::translation);
        let found = clips.by_name["Walk_Loop"].sample_clamped(field, target("Root"), at);
        assert_eq!(found, Some(Vec3::new(1.0, 2.0, 3.0)));
    }
}

/// Durch Bevys eigene Animation: Figur und Clip kommen aus verschiedenen Dateien, die
/// Zeit setzt die Ansicht. Nach einem Viertel steht der Arm bei 30°.
#[test]
fn bevy_bewegt_die_knochen() {
    let skeleton = Figure::read(&figure().bytes()).unwrap().skeleton;
    let clips = Clips::read(&clips().bytes()).unwrap();
    clips.fits(&skeleton).unwrap();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TransformPlugin,
        AnimationPlugin,
    ));
    let world = app.world_mut();
    let clip = world
        .resource_mut::<Assets<AnimationClip>>()
        .add(clips.by_name["Walk_Loop"].clone());
    let (graph, node) = AnimationGraph::from_clip(clip);
    let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
    let mut player = AnimationPlayer::default();
    player.play(node).pause().seek_to(0.25);
    let root = world
        .spawn((skeleton.base, player, AnimationGraphHandle(graph)))
        .id();
    let mut bones: Vec<Entity> = Vec::new();
    for bone in &skeleton.bones {
        let above = bone.parent.map_or(root, |p| bones[p]);
        let animated = (target(&bone.name), AnimatedBy(root));
        bones.push(world.spawn((bone.rest, animated, ChildOf(above))).id());
    }
    let tip = |app: &mut App, at: f32| {
        let mut player = app.world_mut().get_mut::<AnimationPlayer>(root).unwrap();
        player.animation_mut(node).unwrap().seek_to(at);
        app.update();
        app.update();
        let joint = app.world().get::<GlobalTransform>(bones[1]).unwrap();
        (joint.to_matrix() * skeleton.inverse_bind[1]).transform_point3(TIP)
    };
    let (sin, cos) = 30_f32.to_radians().sin_cos();
    assert_near(tip(&mut app, 0.25), Vec3::new(0.0, 1.5 + cos, sin));
    // Am Ende ist `Root` 0,5 m höher und der Arm bei 120°.
    let (sin, cos) = 120_f32.to_radians().sin_cos();
    assert_near(tip(&mut app, 1.0), Vec3::new(0.0, 2.0 + cos, sin));
}

type Break = fn(&mut Draft);

/// Jeder Eintrag verdirbt eine gültige Datei, der Text muss in der Meldung stehen.
fn reject<T: Debug>(
    good: fn() -> Draft,
    read: fn(&[u8]) -> Result<T, String>,
    cases: &[(&str, Break)],
) {
    let bytes = good().bytes();
    read(&bytes).unwrap();
    // So lautet die Meldung nach einer abgefangenen Panik.
    let error = |bytes: &[u8]| {
        let e = read(bytes).unwrap_err();
        assert_ne!(e, "kein lesbares GLB");
        assert!(!e.contains('\n'), "mehr als eine Zeile: {e}");
        e
    };
    for len in [0, 3, 12, 40, bytes.len() / 2, bytes.len() - 4] {
        error(&bytes[..len]);
    }
    error(b"kein GLB, sondern Text");
    for (i, (want, spoil)) in cases.iter().enumerate() {
        let mut draft = good();
        spoil(&mut draft);
        let e = error(&draft.bytes());
        assert!(e.contains(want), "Fall {i}, erwartet `{want}`: {e}");
    }
}

#[test]
fn defekte_figuren() {
    // Meshes: 0 Schatten, 1 bis 3 die Stufen. Knoten: 1 und 2 Knochen, 3 bis 6 die Teile.
    reject(
        figure,
        Figure::read,
        &[
            ("Positionen, die es nicht gibt", |d| {
                *d.attribute(1, "POSITION") = json!(99);
            }),
            ("kein lesbares GLB", |d| {
                *d.attribute(1, "JOINTS_0") = json!(99)
            }),
            ("kein lesbares GLB: ", |d| {
                d.json["skins"][0]["joints"] = json!([1, 99])
            }),
            ("Skin ohne Wurzelknochen", |d| {
                d.json["skins"][0]["joints"] = json!([])
            }),
            ("Skin ohne inverse Bindematrizen", |d| {
                d.json["skins"][0] = json!({ "joints": [1, 2] });
            }),
            ("Teil `lod0` ohne Skin", |d| {
                d.json["nodes"][4].as_object_mut().unwrap().remove("skin");
            }),
            ("Teil `lod0` fehlt", |d| {
                d.json["nodes"][4].as_object_mut().unwrap().remove("mesh");
            }),
            ("Teil `shadow` fehlt", |d| {
                d.json["nodes"][3].as_object_mut().unwrap().remove("mesh");
            }),
            ("Teil `Hut` ist weder", |d| {
                d.json["nodes"][6]["name"] = json!("Hut")
            }),
            ("Teil `lod1` gibt es zweimal", |d| {
                d.json["nodes"][6]["name"] = json!("lod1");
            }),
            ("nicht genau ein Material", |d| {
                let primitive = d.json["meshes"][1]["primitives"][0].clone();
                push(&mut d.json["meshes"][1]["primitives"], primitive);
            }),
            ("verschiedenen Skins", |d| {
                let skin = d.json["skins"][0].clone();
                push(&mut d.json["skins"], skin);
                d.json["nodes"][5]["skin"] = json!(1);
            }),
            ("1 Bindematrizen bei 2 Knochen", |d| {
                d.json["accessors"][0]["count"] = json!(1);
            }),
            ("Bindematrix am Knochen `Root`", |d| {
                d.bin[..4].copy_from_slice(&f32::NAN.to_le_bytes());
            }),
            ("3 statt 16 Zahlen", |d| {
                let other = d.attribute(1, "NORMAL").clone();
                d.json["skins"][0]["inverseBindMatrices"] = other;
            }),
            ("Knochen ohne Namen", |d| {
                d.json["nodes"][2].as_object_mut().unwrap().remove("name");
            }),
            ("Knochen `Root` gibt es zweimal", |d| {
                d.json["nodes"][2]["name"] = json!("Root");
            }),
            ("zweiter Wurzelknochen `Arm.L`", |d| {
                d.json["nodes"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("children");
                d.json["nodes"][0]["children"] = json!([1, 2, 3, 4, 5, 6]);
            }),
            ("steht nicht in der Szene", |d| {
                d.json["nodes"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("children");
            }),
            ("mehr als 32 Knoten ineinander", |d| {
                d.json["nodes"][2]["children"] = json!([7]);
                for next in 8..48 {
                    push(&mut d.json["nodes"], json!({ "children": [next] }));
                }
                push(&mut d.json["nodes"], json!({}));
            }),
            // Ein Kreis.
            ("an zwei Stellen", |d| {
                d.json["nodes"][2]["children"] = json!([1])
            }),
            ("an zwei Stellen", |d| {
                d.json["nodes"][0]["children"] = json!([1, 2, 3, 4, 5, 6]);
            }),
            ("257 Knochen, höchstens 256", |d| {
                d.json["skins"][0]["joints"] = json!(vec![1; 257]);
            }),
            ("Ecke am Knochen 7, es gibt 2", |d| {
                *d.attribute(1, "JOINTS_0") = json!(d.add(U16, &[[7.0, 0.0, 0.0, 0.0]; 6]));
            }),
            ("Gewichte [0.5, 0.25, 0.0, 0.0] einer Ecke", |d| {
                *d.attribute(1, "WEIGHTS_0") = json!(d.add(F32, &[[0.5, 0.25, 0.0, 0.0]; 6]));
            }),
            ("Gewichte [2.0, -1.0, 0.0, 0.0] einer Ecke", |d| {
                *d.attribute(1, "WEIGHTS_0") = json!(d.add(F32, &[[2.0, -1.0, 0.0, 0.0]; 6]));
            }),
            ("Teil `shadow`: Gewichte [NaN", |d| {
                *d.attribute(0, "WEIGHTS_0") = json!(d.add(F32, &[[f32::NAN, 1.0, 0.0, 0.0]; 3]));
            }),
            ("nicht zu jeder Ecke Knochen", |d| {
                let other = d.attribute(2, "WEIGHTS_0").clone();
                *d.attribute(1, "WEIGHTS_0") = other;
            }),
            ("mehr als vier Knochen", |d| {
                let joints = d.attribute(1, "JOINTS_0").clone();
                *d.attribute(1, "JOINTS_1") = joints;
            }),
            ("Knochen: keine vier ganzen Zahlen", |d| {
                let other = d.attribute(1, "WEIGHTS_0").clone();
                *d.attribute(1, "JOINTS_0") = other;
            }),
            ("Gewichte: keine Kommazahlen", |d| {
                let other = d.attribute(1, "JOINTS_0").clone();
                *d.attribute(1, "WEIGHTS_0") = other;
            }),
            ("Teil `lod1`: ohne Farben", |d| {
                let primitive = &mut d.json["meshes"][2]["primitives"][0];
                primitive["attributes"]
                    .as_object_mut()
                    .unwrap()
                    .remove("COLOR_0");
            }),
            ("Teil `lod1`: ohne Normalen", |d| {
                let primitive = &mut d.json["meshes"][2]["primitives"][0];
                primitive["attributes"]
                    .as_object_mut()
                    .unwrap()
                    .remove("NORMAL");
            }),
            ("Teil `lod0`: Farbe [NaN, 0.0, 0.0]", |d| {
                *d.attribute(1, "COLOR_0") = json!(d.add(F32, &[[f32::NAN, 0.0, 0.0]; 6]));
            }),
            ("Teil `lod0`: Farbe [0.0, -0.5, 0.0]", |d| {
                *d.attribute(1, "COLOR_0") = json!(d.add(F32, &[[0.0, -0.5, 0.0]; 6]));
            }),
            ("Teil `lod0`: Ecke ohne endliche Normale", |d| {
                *d.attribute(1, "NORMAL") = json!(d.add(F32, &[[0.0, f32::NAN, 0.0]; 6]));
            }),
            ("Teil `lod0`: nicht zu jeder Ecke Normale", |d| {
                *d.attribute(1, "NORMAL") = json!(d.add(F32, &[[0.0, 0.0, 1.0]; 5]));
            }),
            ("Teil `lod0`: nicht zu jeder Ecke Normale", |d| {
                *d.attribute(1, "COLOR_0") = json!(d.add(F32, &[RED; 7]));
            }),
            ("Dreieck mit zwei Farben", |d| {
                let colors = [RED, RED, WHITE, WHITE, WHITE, WHITE];
                *d.attribute(1, "COLOR_0") = json!(d.add(F32, &colors));
            }),
            ("mehr als 16 Farben", |d| {
                let many = |i: usize| [i as f32 / 51.0, 0.0, 0.0];
                let corners: Vec<usize> = (0..51).collect();
                let places: Vec<[f32; 3]> = corners.iter().map(|&i| many(i)).collect();
                let colors: Vec<[f32; 3]> = corners.iter().map(|&i| many(i / 3)).collect();
                let position = d.add(F32, &places);
                d.json["accessors"][position]["min"] = json!(vec![0.0; 3]);
                d.json["accessors"][position]["max"] = json!(vec![1.0; 3]);
                *d.attribute(1, "POSITION") = json!(position);
                *d.attribute(1, "NORMAL") = json!(position);
                *d.attribute(1, "COLOR_0") = json!(d.add(F32, &colors));
                *d.attribute(1, "JOINTS_0") = json!(d.add(U16, &[[0.0; 4]; 51]));
                *d.attribute(1, "WEIGHTS_0") = json!(d.add(F32, &[[0.25; 4]; 51]));
            }),
            ("Metall 1 statt 0", |d| {
                d.json["materials"][0] = json!({});
            }),
            ("Teil `lod2` hat eine andere Oberfläche", |d| {
                push(
                    &mut d.json["materials"],
                    json!({ "pbrMetallicRoughness": { "metallicFactor": 0.0 } }),
                );
                d.json["meshes"][3]["primitives"][0]["material"] = json!(1);
            }),
            ("Ecke ohne endliche Lage", |d| {
                let position = d.add(F32, &[[f32::INFINITY; 3]; 6]);
                d.json["accessors"][position]["min"] = json!(vec![0.0; 3]);
                d.json["accessors"][position]["max"] = json!(vec![1.0; 3]);
                *d.attribute(1, "POSITION") = json!(position);
            }),
            ("Lage nicht endlich", |d| {
                d.json["nodes"][2]["rotation"] = json!(vec![0.0; 4])
            }),
            ("über den Puffer hinaus", |d| {
                d.bin.truncate(200);
            }),
        ],
    );
}

#[test]
fn defekte_clips() {
    fn sampler<'a>(d: &'a mut Draft, clip: usize, key: &str) -> &'a mut Value {
        &mut d.json["animations"][clip]["samplers"][0][key]
    }
    // Knoten: 0 Armature, 1 `Root`, 2 `Arm.L`. Clip 0 ist `Idle_Loop`, 1 `Walk_Loop`.
    reject(
        clips,
        Clips::read,
        &[
            ("ohne Clip Sitting_Exit, LayToIdle", |d| {
                d.json["animations"].as_array_mut().unwrap().truncate(4);
            }),
            ("ohne Clip Idle_Loop, Walk_Loop", |d| {
                d.json.as_object_mut().unwrap().remove("animations");
            }),
            ("Clip `Idle_Loop` gibt es zweimal", |d| {
                d.json["animations"][1]["name"] = json!("Idle_Loop");
            }),
            ("Clip ohne Namen", |d| {
                d.json["animations"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("name");
            }),
            (
                "Clip `Idle_Loop`: `Arm.L`, Rotation: Zeiten steigen nicht",
                |d| {
                    *sampler(d, 0, "input") = json!(d.add(F32, &[[0.5], [0.5]]));
                },
            ),
            ("Zeiten steigen nicht", |d| {
                *sampler(d, 0, "input") = json!(d.add(F32, &[[-1.0], [1.0]]));
            }),
            ("Zeiten steigen nicht", |d| {
                *sampler(d, 0, "input") = json!(d.add(F32, &[[0.0], [f32::NAN]]));
            }),
            ("2 Werte zu 3 Zeiten", |d| {
                *sampler(d, 0, "input") = json!(d.add(F32, &[[0.0], [0.5], [1.0]]));
            }),
            ("Wert ist keine Drehung", |d| {
                *sampler(d, 0, "output") = json!(d.add(F32, &[[0.0; 4]; 2]));
            }),
            ("Wert ist keine Drehung", |d| {
                *sampler(d, 0, "output") = json!(d.add(F32, &[[f32::NAN; 4]; 2]));
            }),
            (
                "Clip `Walk_Loop`: `Root`, Translation: Wert nicht endlich",
                |d| {
                    let places = d.add(F32, &[[0.0; 3], [f32::NAN; 3]]);
                    d.json["animations"][1]["samplers"][1]["output"] = json!(places);
                },
            ),
            ("Splines", |d| {
                *sampler(d, 0, "interpolation") = json!("CUBICSPLINE")
            }),
            ("verformt das Mesh", |d| {
                d.json["animations"][0]["channels"][0]["target"]["path"] = json!("weights");
            }),
            ("zweimal bewegt", |d| {
                let channel = d.json["animations"][0]["channels"][0].clone();
                push(&mut d.json["animations"][0]["channels"], channel);
            }),
            ("kein lesbares GLB: ", |d| {
                d.json["animations"][0]["channels"][0]["sampler"] = json!(9);
            }),
            ("Knoten, den es nicht gibt", |d| {
                d.json["animations"][0]["channels"][0]["target"]["node"] = json!(99);
            }),
            ("unbekannte Eigenschaft", |d| {
                d.json["animations"][0]["channels"][0]["target"]["path"] = json!("farbe");
            }),
            ("Knoten ohne Namen", |d| {
                d.json["nodes"][2].as_object_mut().unwrap().remove("name");
            }),
            ("Knoten `Root` gibt es zweimal", |d| {
                d.json["nodes"][2]["name"] = json!("Root");
            }),
            ("ohne Kennwerte", |d| {
                d.json["scenes"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("extras");
            }),
            ("unlesbar: missing field `leg_factor`", |d| {
                let extras = &mut d.json["scenes"][0]["extras"];
                extras.as_object_mut().unwrap().remove("leg_factor");
            }),
            ("unlesbar", |d| {
                d.json["scenes"][0]["extras"]["leg_factor"] = json!("lang")
            }),
            ("nicht größer als 0", |d| {
                d.json["scenes"][0]["extras"]["leg_factor"] = json!(0.0);
            }),
            ("Kennwert `stride_m` ohne `Walk_Loop`", |d| {
                d.json["scenes"][0]["extras"]["stride_m"] = json!({ "Jog_Fwd_Loop": 1.0 });
            }),
            ("Kennwert `clip_s` ohne `Idle_Loop`", |d| {
                d.json["scenes"][0]["extras"]["clip_s"] = json!({});
            }),
            ("Clip `Walk_Loop` dauert 1 s statt 1.5 s", |d| {
                d.json["scenes"][0]["extras"]["clip_s"]["Walk_Loop"] = json!(1.5);
            }),
            ("keine Szene", |d| {
                let json = d.json.as_object_mut().unwrap();
                json.remove("scene");
                json.remove("scenes");
            }),
            ("über den Puffer hinaus", |d| d.bin.truncate(10)),
        ],
    );
}

/// Figur und Clips brauchen dasselbe Skelett.
#[test]
fn clips_muessen_zum_skelett_passen() {
    let skeleton = Figure::read(&figure().bytes()).unwrap().skeleton;
    let fits = |spoil: Break| {
        let mut draft = clips();
        spoil(&mut draft);
        Clips::read(&draft.bytes()).unwrap().fits(&skeleton)
    };
    assert_eq!(fits(|_| {}), Ok(()));
    // Was über der Wurzel steht, ist egal, ebenso weitere Knoten, die niemand bewegt.
    assert_eq!(
        fits(|d| d.json["nodes"][0]["name"] = json!("Mannequin")),
        Ok(())
    );
    let extra = |d: &mut Draft| {
        d.json["nodes"][2]["children"] = json!([3]);
        push(&mut d.json["nodes"], json!({ "name": "Hand.L" }));
    };
    assert_eq!(fits(extra), Ok(()));
    let error = |spoil| fits(spoil).unwrap_err();
    let renamed = error(|d| d.json["nodes"][2]["name"] = json!("Arm_L"));
    assert_eq!(renamed, "Knochen `Arm.L` fehlt bei den Clips");
    let moved = error(|d| {
        d.json["nodes"][0]["children"] = json!([1, 2]);
        d.json["nodes"][1]
            .as_object_mut()
            .unwrap()
            .remove("children");
    });
    assert_eq!(moved, "Knochen `Arm.L` hängt bei den Clips woanders");
    let foreign = error(|d| {
        d.json["nodes"][2]["children"] = json!([3]);
        push(&mut d.json["nodes"], json!({ "name": "Hand.L" }));
        d.json["animations"][1]["channels"][1]["target"]["node"] = json!(3);
    });
    assert_eq!(foreign, "die Clips bewegen `Hand.L`, das ist kein Knochen");
}
