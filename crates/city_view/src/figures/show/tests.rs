//! Alle mit der Mini-Figur aus den Tests des Lesers, ohne Dateien und ohne Grafikkarte.

use super::*;
use bevy::animation::graph::AnimationGraph;
use bevy::camera::{
    primitives::Aabb,
    visibility::{RenderLayers, VisibilityPlugin, VisibilitySystems},
};
use bevy::light::NotShadowCaster;
use bevy::mesh::MeshPlugin;
use city_content::Gender;
use city_core::{SimTime, TimeScale};
use city_scene::Posture;
use serde_json::json;

use crate::agents::Capsules;
use crate::agents::tests::visual;
use crate::bridge::Clockwork;
use crate::figures::motion::tests::{break_bed, from_above, repairer};
use crate::figures::read::tests as glb;
use crate::figures::tests::{mini_set, set_without};
use crate::figures::{OUTFITS, Report};
use crate::light::figure::tests::glow;
use crate::light::tests::{town_of, town_swapped};
use crate::models::ModelSet;

fn town(at: SimTime, set: FigureSet) -> App {
    town_of(at, TimeScale::X1, |_| ModelSet::default(), set)
}

fn hidden(world: &World, e: Entity) -> bool {
    *world.get::<Visibility>(e).unwrap() == Visibility::Hidden
}

/// Eines der Meshes einer Figur. Jedes gibt es genau einmal.
fn part(world: &World, root: Entity, which: FigurePart) -> Entity {
    let children = world.get::<Children>(root).unwrap().iter();
    let skins: Vec<_> = children
        .filter(|&e| world.get::<SkinnedMesh>(e).is_some())
        .collect();
    assert_eq!(skins.len(), 2, "Figur und Schatten");
    let mut parts = skins
        .into_iter()
        .filter(|&e| world.get::<FigurePart>(e) == Some(&which));
    let found = parts.next().unwrap();
    assert_eq!(parts.next(), None);
    found
}

/// Mesh-Entity, die man von einer Figur sieht.
fn skin(world: &World, root: Entity) -> Entity {
    part(world, root, FigurePart::Body)
}

/// Im Bild ist immer genau eins von beiden: wer eine Figur hat, als Figur im Licht seines
/// Raums, wessen Outfit fehlt, als Kapsel. Auch an der Tür, im Gleiten, im Sitzen und Liegen,
/// im Zeitraffer und wenn der Schnitt das Stockwerk verbirgt.
#[test]
fn figur_oder_kapsel() {
    const GONE: &str = "woman_suit";
    let mut app = town(SimTime::at(1, 6, 0), set_without(GONE));
    let (mut standing, mut resting, mut without) = (0, 0, 0);
    let (mut cut_away, mut changes) = (0, 0);
    let mut last = BTreeMap::new();
    let paces = [
        TimeScale::X5,
        TimeScale::X20,
        TimeScale::X120,
        TimeScale::X1,
    ];
    for i in 0..4 * 400 {
        if i % 400 == 0 {
            app.world_mut()
                .resource_scope(|world, mut clock: Mut<Clockwork>| {
                    clock.set_scale(&mut world.resource_mut::<Sim>().0, paces[i / 400]);
                });
        }
        if i % 25 == 0 {
            let floor = [None, Some(0)][i / 25 % 2];
            app.world_mut().resource_mut::<ViewCut>().floor = floor;
        }
        app.update();
        let world = app.world();
        let (map, cut) = (world.resource::<LightMap>(), world.resource::<ViewCut>());
        let layout = &world.resource::<Content>().layout;
        let images = world.resource::<Assets<Image>>();
        let materials = world.resource::<Assets<StandardMaterial>>();
        let figures = world.resource::<Figures>();
        let capsules = &world.resource::<Capsules>().0;
        let mut seen = BTreeSet::new();
        for v in &world.resource::<CurrentScene>().0.agents {
            seen.insert(v.agent);
            let capsule = hidden(world, capsules[&v.agent].capsule);
            let shown = capsule_shown(cut, v);
            cut_away += usize::from(!shown);
            let figure = figures.0.get(&v.agent);
            if city_scene::figure(v.agent, v.gender.unwrap()) == GONE {
                assert!(figure.is_none(), "{}", v.label);
                assert_eq!(capsule, !shown, "{}", v.label);
                without += 1;
                continue;
            }
            let figure = figure.unwrap();
            let root = figure.root;
            assert!(capsule, "{}", v.label);
            assert_eq!(hidden(world, root), !shown, "{}", v.label);
            match v.posture {
                Posture::Standing => standing += 1,
                Posture::Sitting | Posture::Lying { .. } => resting += 1,
            }
            let at = world.get::<Transform>(root).unwrap();
            assert_eq!(*at, place(v, figure.lift), "{}", v.label);
            let look = Quat::from_rotation_y(v.yaw.to_radians()) * Vec3::NEG_Z;
            assert!(at.forward().dot(look) > 0.9999, "{}", v.label);

            // Die Mini-Figur hat zwei Farben, Weiß ist die zweite.
            let room = agents::room_of(v, layout, map);
            let material = &world.get::<MeshMaterial3d<StandardMaterial>>(skin(world, root));
            let figure = materials.get(&material.unwrap().0).unwrap();
            let capsule = map.lit(StandardMaterial {
                base_color: Color::WHITE,
                perceptual_roughness: figure.perceptual_roughness,
                ..default()
            });
            for height in [0.0, 0.4, 1.0] {
                let want = glow(images, &capsule, map.body_uv(room, height));
                let got = glow(images, figure, FigureLight::uv(1, height));
                assert!(got.distance(want) < 2e-3 * want.length(), "{}", v.label);
            }
            let before = last.insert(v.agent, room);
            changes += usize::from(before.is_some_and(|b| b != room));
        }
        // Wer in der Außenwelt ist, ist auch als Figur weg.
        for (agent, figure) in &figures.0 {
            assert!(seen.contains(agent) || hidden(world, figure.root));
        }
    }
    println!(
        "{standing} mal Figur im Stehen, {resting} im Sitzen und Liegen, {without} mal ohne, \
         {changes} Wechsel des Raums"
    );
    assert!(standing > 5_000 && resting > 1_000 && without > 500 && cut_away > 1_000);
    assert!(changes > 40, "nur {changes} Wechsel");
}

/// Sichtbar nach der Regel, nach der Bevy vererbt. Der Test-App fehlt das Plugin dazu, das
/// auch jedem Mesh eine `Visibility` gibt.
fn inherited(world: &World, e: Entity) -> bool {
    match world.get::<Visibility>(e).copied().unwrap_or_default() {
        Visibility::Visible => true,
        Visibility::Hidden => false,
        Visibility::Inherited => {
            let above = world.get::<ChildOf>(e);
            above.is_none_or(|above| inherited(world, above.parent()))
        }
    }
}

/// Von jeder Figur sieht die Kamera nur eine ihrer Entfernungsstufen, und Schatten wirft
/// nur die grobe Form am selben Skelett. Verbirgt der Schnitt das Stockwerk, bleibt am Tag
/// der Schatten, im Arbeitslicht nichts. Ist jemand in der Außenwelt, ist auch sein Schatten
/// weg.
#[test]
fn schatten_wirft_nur_die_grobe_form() {
    // Schnell genug, dass jemand zur Arbeit fährt.
    let start = SimTime::at(1, 6, 25);
    let mut app = town_of(start, TimeScale::X20, |_| ModelSet::default(), mini_set());
    app.update();
    let world = app.world_mut();
    let mut suns = world.query_filtered::<&RenderLayers, With<daylight::Sun>>();
    let sun = suns.single(world).unwrap().clone();
    let mut cams = world.query_filtered::<Option<&RenderLayers>, With<Camera3d>>();
    let camera = cams.single(world).unwrap().cloned().unwrap_or_default();
    // Je Fall, wie oft er vorkam: in der Szene, gezeigtes Stockwerk, Tag.
    let mut seen = BTreeMap::<(bool, bool, bool), usize>::new();
    for i in 0..800 {
        if i % 20 == 0 {
            app.insert_resource([LightMode::Day, LightMode::Fixed][i / 20 % 2]);
            app.world_mut().resource_mut::<ViewCut>().floor = [None, Some(0)][i / 40 % 2];
        }
        app.update();
        let world = app.world();
        let day = world.resource::<ShownLight>().0 == LightMode::Day;
        let cut = world.resource::<ViewCut>();
        let meshes = world.resource::<Assets<Mesh>>();
        let materials = world.resource::<Assets<StandardMaterial>>();
        let shape = |e| meshes.get(&world.get::<Mesh3d>(e).unwrap().0).unwrap();
        let agents = &world.resource::<CurrentScene>().0.agents;
        for (agent, figure) in &world.resource::<Figures>().0 {
            let v = agents.iter().find(|v| v.agent == *agent);
            let there = v.is_some();
            let shown = v.is_some_and(|v| capsule_shown(cut, v));
            let (body, shadow) = (
                part(world, figure.root, FigurePart::Body),
                part(world, figure.root, FigurePart::Shadow),
            );
            let default = RenderLayers::default();
            let drawn = |e, by: &RenderLayers| {
                let layers = world.get::<RenderLayers>(e).unwrap_or(&default);
                inherited(world, e) && layers.intersects(by)
            };
            let casts = |e| drawn(e, &sun) && !world.entity(e).contains::<NotShadowCaster>();
            assert_eq!(drawn(body, &camera), shown, "{agent:?}");
            assert_eq!(casts(shadow), there && (shown || day), "{agent:?}");
            assert!(!drawn(shadow, &camera) && !casts(body), "{agent:?}");
            // Nur die Schattenform der Mini-Figur kennt keine Farben.
            let colors = [body, shadow].map(|e| shape(e).contains_attribute(Mesh::ATTRIBUTE_COLOR));
            assert_eq!(colors, [true, false], "{agent:?}");
            assert_eq!(world.get::<Triangles>(shadow), Some(&Triangles(1)));
            // Beidseitig, sonst hätte der Schatten offener Teile Lücken.
            let paint = world.get::<MeshMaterial3d<StandardMaterial>>(shadow);
            let paint = materials.get(&paint.unwrap().0).unwrap();
            assert_eq!(paint.cull_mode, None);
            let skins = [body, shadow].map(|e| world.get::<SkinnedMesh>(e).unwrap());
            assert_eq!(skins[0].joints, skins[1].joints);
            assert_eq!(skins[0].inverse_bindposes, skins[1].inverse_bindposes);
            *seen.entry((there, shown, day)).or_default() += 1;
        }
    }
    println!("in der Szene, gezeigt, Tag: {seen:?}");
    for (there, shown, day) in [
        (true, true, true),
        (true, true, false),
        (true, false, true),
        (true, false, false),
        (false, false, true),
        (false, false, false),
    ] {
        let count = seen.get(&(there, shown, day));
        assert!(count.is_some_and(|n| *n > 20), "{seen:?}");
    }
}

/// Ohne Figuren entsteht nichts Neues, alle bleiben Kapseln.
#[test]
fn ohne_figuren_wie_bisher() {
    let mut app = town(SimTime::at(1, 6, 25), FigureSet::default());
    app.update();
    let world = app.world_mut();
    assert!(!world.contains_resource::<Looks>() && !world.contains_resource::<FigureLight>());
    let mut skins = world.query::<&SkinnedMesh>();
    assert_eq!(skins.iter(world).count(), 0);
    assert!(!world.resource::<Glide>().rests_in_pause, "Kapseln gleiten");
    let cut = world.resource::<ViewCut>();
    for v in &world.resource::<CurrentScene>().0.agents {
        let capsule = world.resource::<Capsules>().0[&v.agent].capsule;
        assert_eq!(hidden(world, capsule), !capsule_shown(cut, v));
    }
}

/// Nur mit Figuren ruht in der Pause auch das Gleiten.
#[test]
fn mit_figuren_ruht_das_gleiten_in_der_pause() {
    let mut app = town(SimTime::at(1, 6, 25), mini_set());
    app.update();
    assert!(app.world().resource::<Glide>().rests_in_pause);
}

/// Kapsel bleibt, wessen Outfit fehlt und wer kein Geschlecht hat. Die Haltung ist gleich.
#[test]
fn wer_kapsel_bleibt() {
    let mut v = visual(Some("house_a"), 1, 0.0);
    v.gender = Some(Gender::Male);
    let outfit = city_scene::figure(v.agent, Gender::Male);
    let looks = |set: FigureSet| {
        let mut app = town(SimTime::at(1, 3, 30), set);
        app.world_mut().remove_resource::<Looks>().unwrap()
    };
    let (all, without) = (looks(mini_set()), looks(set_without(outfit)));
    assert_eq!((all.0.len(), without.0.len()), (11, 10));
    for posture in [
        Posture::Standing,
        Posture::Sitting,
        Posture::Lying { surface: 0.5 },
    ] {
        v.posture = posture;
        assert_eq!(all.of(&v).map(|(name, _)| name), Some(outfit));
        assert!(without.of(&v).is_none());
    }
    v.gender = None;
    assert!(all.of(&v).is_none());
}

/// Zieht jemand weg, gehen Figur, Knochen, Material und Spalte mit.
#[test]
fn wegzug_raeumt_auf() {
    let mut app = town(SimTime::at(1, 6, 25), mini_set());
    app.update();
    let world = app.world_mut();
    let count = |world: &mut World| {
        let entities = world.query::<&FigureRoot>().iter(world).count();
        let materials = world.resource::<Assets<StandardMaterial>>().len();
        (entities, materials)
    };
    let (figures, materials) = count(world);
    let (&agent, &gone) = world.resource::<Figures>().0.iter().next().unwrap();
    let joints = world.get::<SkinnedMesh>(skin(world, gone.root)).unwrap();
    let joints = joints.joints.clone();
    assert_eq!(joints.len(), 2);
    assert_eq!(gone.shadow, part(world, gone.root, FigurePart::Shadow));
    assert!(world.resource_mut::<Sim>().0.despawn_agent(agent));
    app.update();
    app.update();
    let world = app.world_mut();
    assert!(!world.resource::<Figures>().0.contains_key(&agent));
    let all = joints.iter().chain([&gone.root, &gone.shadow]);
    assert!(all.copied().all(|e| world.get_entity(e).is_err()));
    // Andere Figuren können in den zwei Frames dazugekommen sein, nie weg.
    let (figures_now, materials_now) = count(world);
    assert_eq!(materials_now - figures_now, materials - figures);
    assert_eq!(figures_now, world.resource::<Figures>().0.len());
    let mut light = world.resource_mut::<FigureLight>();
    let next = light.claim();
    assert!(next <= Some(gone.column), "{next:?} statt {}", gone.column);
}

/// Mehr Bewohner als Spalten: Wer keine mehr bekommt, bleibt Kapsel.
#[test]
fn ohne_freie_spalte_kapsel() {
    let mut app = town(SimTime::at(1, 6, 25), mini_set());
    let world = app.world_mut();
    let small = FigureLight::new(&mut world.resource_mut::<Assets<Image>>(), 1);
    world.insert_resource(small);
    world.insert_resource(Figures::default());
    app.update();
    let world = app.world();
    let figures = world.resource::<Figures>();
    assert_eq!(figures.0.len(), 1);
    let cut = world.resource::<ViewCut>();
    for v in &world.resource::<CurrentScene>().0.agents {
        let capsule = world.resource::<Capsules>().0[&v.agent].capsule;
        let want = capsule_shown(cut, v) && !figures.0.contains_key(&v.agent);
        assert_eq!(hidden(world, capsule), !want, "{}", v.label);
    }
}

/// Clips, in denen der Arm im ersten Bild von [`STAND`] um `angle` Grad gekippt ist und
/// danach noch weiter dreht.
fn tilted_clips(angle: f32) -> Vec<u8> {
    let mut draft = glb::clips();
    let idle = &mut draft.json["animations"][0];
    assert_eq!(idle["name"], STAND);
    let half = (angle / 2.0).to_radians();
    let output = idle["samplers"][0]["output"].clone();
    let view = draft.json["accessors"][output.as_u64().unwrap() as usize]["bufferView"].clone();
    let view = &draft.json["bufferViews"][view.as_u64().unwrap() as usize];
    let start = view["byteOffset"].as_u64().unwrap() as usize;
    let first = [0.0, 0.0, half.sin(), half.cos()].map(f32::to_le_bytes);
    draft.bin[start..start + 16].copy_from_slice(first.as_flattened());
    draft.bytes()
}

/// Mini-Figur mit einem um 90° gekippten Arm.
fn tilted() -> (Figure, Clips) {
    let clips = Clips::read(&tilted_clips(90.0)).unwrap();
    (Figure::read(&glb::figure().bytes()).unwrap(), clips)
}

/// Woran die Tests ein Outfit erkennen: Helligkeit der Farben, Rauheit und ob es
/// zweiseitig ist.
fn marks(outfit: &str) -> (f32, f32, bool) {
    let mut all = OUTFITS.iter().flat_map(|(_, names)| *names);
    let i = all.position(|name| *name == outfit).unwrap();
    (1.0 - 0.05 * i as f32, 0.3 + 0.05 * i as f32, i / 2 % 2 == 0)
}

/// Um wie viel Grad der Arm in Standhaltung gekippt ist.
fn tilt(gender: Gender) -> f32 {
    match gender {
        Gender::Male => 90.0,
        Gender::Female => 50.0,
    }
}

/// Elf unterscheidbare Outfits, und Männer stehen anders da als Frauen.
fn distinct_set() -> FigureSet {
    let (set, report) = FigureSet::read(|path| {
        let name = path.strip_prefix("figures/").unwrap();
        let name = name.strip_suffix(".glb").unwrap();
        Ok(Some(match name {
            "man_clips" => tilted_clips(tilt(Gender::Male)),
            "woman_clips" => tilted_clips(tilt(Gender::Female)),
            outfit => {
                let (shade, roughness, double_sided) = marks(outfit);
                let mut draft = glb::figure();
                draft.json["materials"][0] = json!({
                    "doubleSided": double_sided,
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [shade, shade, shade, 1.0],
                        "metallicFactor": 0.0,
                        "roughnessFactor": roughness,
                    },
                });
                draft.bytes()
            }
        }))
    });
    assert_eq!(report, Report::default());
    set
}

/// Um wie viel Grad der Arm in `pose` gekippt ist. Jeder Clip aus [`tilted_clips`] dreht ihn
/// in 1 s gleichmäßig von `start` bis 120°.
fn arm(pose: &Pose, start: f32) -> f32 {
    let plays = [Some(pose.play), pose.fading];
    let plays = plays.iter().flatten();
    plays
        .map(|p| p.weight * (start + (120.0 - start) * p.seconds))
        .sum()
}

/// Jeder Bewohner trägt sein eigenes Outfit, mit dessen Oberfläche und im Licht für dessen
/// Farben. Wen man sieht, dessen Knochen stehen unter der Armature wie in seiner Pose, auch
/// mitten im Überblenden.
#[test]
fn jeder_traegt_sein_outfit_in_seiner_pose() {
    let mut app = town(SimTime::at(1, 6, 25), distinct_set());
    let (mut outfits, mut people) = (BTreeSet::new(), BTreeSet::new());
    let (mut posed, mut blended) = (0, 0);
    from_above(&mut app);
    for _ in 0..400 {
        app.update();
        let world = app.world();
        let (map, content) = (world.resource::<LightMap>(), world.resource::<Content>());
        let images = world.resource::<Assets<Image>>();
        for v in &world.resource::<CurrentScene>().0.agents {
            let gender = v.gender.unwrap();
            let outfit = city_scene::figure(v.agent, gender);
            let (shade, roughness, double_sided) = marks(outfit);
            let root = world.resource::<Figures>().0[&v.agent].root;
            let skin = skin(world, root);

            // Oberfläche und Licht
            let material = world.get::<MeshMaterial3d<StandardMaterial>>(skin).unwrap();
            let materials = world.resource::<Assets<StandardMaterial>>();
            let material = materials.get(&material.0).unwrap();
            let found = material.perceptual_roughness;
            assert!((found - roughness).abs() < 1e-6, "{outfit}: {found}");
            assert_eq!(material.double_sided, double_sided, "{outfit}");
            assert_eq!(material.cull_mode.is_none(), double_sided, "{outfit}");
            let room = agents::room_of(v, &content.layout, map);
            let capsule = map.lit(StandardMaterial {
                base_color: LinearRgba::rgb(shade, shade, shade).into(),
                perceptual_roughness: roughness,
                ..default()
            });
            let want = glow(images, &capsule, map.body_uv(room, 0.4));
            let got = glow(images, material, FigureLight::uv(1, 0.4));
            assert!(got.distance(want) < 2e-3 * want.length(), "{outfit}");

            // Mesh: Farbe des Outfits, und die Höhe im Verlauf nach der Haltung. Von so weit
            // oben sieht man die grobe Stufe, sie hat nur das Dreieck am Arm.
            let mesh = &world.get::<Mesh3d>(skin).unwrap().0;
            let mesh = world.resource::<Assets<Mesh>>().get(mesh).unwrap();
            let Some(VertexAttributeValues::Float32x4(colors)) =
                mesh.attribute(Mesh::ATTRIBUTE_COLOR)
            else {
                panic!("ohne Farben");
            };
            assert_eq!(colors[..], [[shade, shade, shade, 1.0]; 3], "{outfit}");
            let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
            else {
                panic!("ohne UV");
            };
            // Die Spitze des Arms liegt 1 m vom Gelenk, das Gelenk auf 1,5 m.
            let degrees = tilt(gender);
            let tilt = degrees.to_radians();
            let tip = Vec2::from(FigureLight::uv(1, (1.5 + tilt.cos()) / CAPSULE_HEIGHT));
            assert!(Vec2::from(uvs[0]).distance(tip) < 1e-5, "{outfit}");

            // Knochen, von oben nach unten: Figur, Armature, `Root`, `Arm.L`
            let joints = &world.get::<SkinnedMesh>(skin).unwrap().joints;
            let above = |e| world.get::<ChildOf>(e).unwrap().parent();
            let armature = above(joints[0]);
            assert_eq!((above(armature), above(joints[1])), (root, joints[0]));
            let quarter = Quat::from_rotation_y(90_f32.to_radians());
            let pose = world.get::<Puppet>(root).unwrap().want.unwrap();
            let turn = arm(&pose, degrees).to_radians();
            posed += 1;
            blended += usize::from(pose.fading.is_some());
            for (bone, height, turn) in [
                (armature, 0.25, quarter),
                (joints[0], 0.25, Quat::IDENTITY),
                (joints[1], 1.0, Quat::from_rotation_z(turn)),
            ] {
                let at = world.get::<Transform>(bone).unwrap();
                let place = Vec3::Y * height;
                assert!(at.translation.distance(place) < 1e-5, "{outfit}: {at:?}");
                let off = (at.rotation - turn).length();
                assert!(off < 1e-4, "{outfit}: {at:?} statt {turn} in {pose:?}");
            }
            outfits.insert(outfit);
            people.insert(v.agent);
        }
    }
    println!("{} Bewohner mit {outfits:?}", people.len());
    println!("{posed} Posen, {blended} davon beim Überblenden");
    assert!(posed > 2_000 && blended > 20);
    assert!(outfits.len() > 5, "nur {outfits:?}");
    for prefix in ["man_", "woman_"] {
        assert!(outfits.iter().any(|o| o.starts_with(prefix)));
    }
    for double_sided in [true, false] {
        let mut seen = outfits.iter().filter(|o| marks(o).2 == double_sided);
        assert!(seen.nth(1).is_some(), "{outfits:?}");
    }
}

/// Die Haltung ist das erste Bild des Clips, und danach richtet sich die Höhe im Verlauf.
#[test]
fn haltung_und_hoehe_aus_dem_ersten_bild() {
    let (figure, clips) = tilted();
    let pose = first(&figure.skeleton, &clips, STAND);
    assert_eq!(pose[0], figure.skeleton.bones[0].rest);
    let quarter = Quat::from_rotation_z(90_f32.to_radians());
    assert!(pose[1].rotation.angle_between(quarter) < 1e-3);
    assert_eq!(
        pose[1].translation,
        figure.skeleton.bones[1].rest.translation
    );

    let mesh = with_light(figure.stages[0].clone(), &figure, &pose);
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!("ohne UV");
    };
    // Das rote Dreieck hängt am ruhenden Knochen. Das weiße liegt gekippt ganz auf der
    // Höhe des Gelenks; aufrecht reichte es bis 2,5 m.
    let want = [(0, 0.0), (0, 0.0), (0, 0.5), (1, 1.5), (1, 1.5), (1, 1.5)];
    for (uv, (color, height)) in uvs.iter().zip(want) {
        let want = Vec2::from(FigureLight::uv(color, height / 1.8));
        assert!(Vec2::from(*uv).distance(want) < 1e-5, "{uv:?} statt {want}");
    }
    assert_eq!(uvs.len(), want.len());
}

/// Eine Figur allein, mit Bevys Begrenzung und ohne Clips. Gibt sie und ihre Schattenform
/// zurück.
fn alone(figure: &Figure, clips: &Clips, at: Transform) -> (App, Entity, Entity) {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        TransformPlugin,
        MeshPlugin,
        VisibilityPlugin,
    ))
    .init_asset::<SkinnedMeshInverseBindposes>()
    .init_asset::<StandardMaterial>();
    let motion = Motion::new(
        clips,
        &mut Assets::default(),
        &mut Assets::<AnimationGraph>::default(),
    );
    let look = app
        .world_mut()
        .resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            let paint = Handle::default();
            Look::new(
                figure,
                (clips, &motion),
                &mut meshes,
                &mut world.resource_mut(),
                &paint,
            )
        });
    let world = app.world_mut();
    let material = Handle::default();
    let who = (AgentId(1), &look);
    let (root, shadow) = spawn(
        &mut world.commands(),
        who,
        material,
        (at, [Visibility::Inherited; 2], None),
    );
    world.flush();
    (app, root, shadow)
}

/// Bewegt sich ein Knochen, folgt die Begrenzung. Sonst verschwände die Figur am Bildrand,
/// obwohl ein Teil von ihr noch im Bild ist.
#[test]
fn begrenzung_folgt_dem_skelett() {
    let (figure, clips) = tilted();
    let at = Transform::from_xyz(10.0, 3.0, 0.0);
    let (mut app, root, shadow) = alone(&figure, &clips, at);
    let world = app.world_mut();
    let skin = skin(world, root);
    let joints = &world.get::<SkinnedMesh>(skin).unwrap().joints;
    let (root_bone, arm) = (joints[0], joints[1]);
    let bounds_of = |app: &mut App, part: Entity| {
        app.update();
        app.update();
        let aabb = app.world().get::<Aabb>(part).unwrap();
        let at = app.world().get::<GlobalTransform>(part).unwrap();
        // Die Figur steht ungedreht, also genügt das Verschieben.
        let (min, max) = (aabb.min(), aabb.max());
        (
            Vec3::from(min) + at.translation(),
            Vec3::from(max) + at.translation(),
        )
    };
    let bounds = |app: &mut App| bounds_of(app, skin);
    // Gekippt endet sie beim Gelenk, 1,5 m über dem Boden. Aufrecht gebaut wären es 2,5 m.
    let (low, high) = bounds(&mut app);
    assert!(
        (high.y - 4.5).abs() < 1e-3 && (low.y - 3.0).abs() < 1e-3,
        "{low} {high}"
    );
    // Richtet sich der Arm auf, wächst sie mit.
    app.world_mut().get_mut::<Transform>(arm).unwrap().rotation = Quat::IDENTITY;
    let (_, high) = bounds(&mut app);
    assert!((high.y - 5.5).abs() < 1e-3, "{high}");
    // Und geht die Figur, geht sie mit.
    app.world_mut()
        .get_mut::<Transform>(root)
        .unwrap()
        .translation
        .x = 20.0;
    let (low, high) = bounds(&mut app);
    assert!(low.x > 18.0 && high.x < 22.0, "{low} {high}");
    // Ebenso die Schattenform, sonst fehlte der Schatten am Rand seiner Karte. Von ihr
    // gibt es nur das untere Dreieck.
    let (low, high) = bounds_of(&mut app, shadow);
    assert!(low.x > 18.0 && high.x < 22.0, "{low} {high}");
    assert!(
        (high.y - 3.5).abs() < 1e-3 && (low.y - 3.0).abs() < 1e-3,
        "{low} {high}"
    );
    let mut joint = app.world_mut().get_mut::<Transform>(root_bone).unwrap();
    joint.translation.y += 1.0;
    let (low, _) = bounds_of(&mut app, shadow);
    assert!((low.y - 4.0).abs() < 1e-3, "{low}");
}

/// Wechselt die Entfernungsstufe, gilt schon in diesem Bild die Begrenzung des neuen Meshes,
/// in der Haltung, die die Knochen gerade haben. Danach folgt sie ihnen weiter.
#[test]
fn begrenzung_nach_dem_wechsel_der_stufe() {
    let (figure, clips) = tilted();
    let (mut app, root, _) = alone(&figure, &clips, Transform::default());
    let camera = Transform::from_xyz(0.0, 1.0, 5.0);
    app.insert_resource(Clockwork::new(TimeScale::X1))
        .init_resource::<PoseSpent>()
        .add_systems(
            PostUpdate,
            levels::choose.before(VisibilitySystems::CalculateBounds),
        );
    let camera = app.world_mut().spawn((Camera3d::default(), camera)).id();
    let skin = skin(app.world(), root);
    let arm = app.world().get::<SkinnedMesh>(skin).unwrap().joints[1];
    let heights = |app: &mut App| {
        app.update();
        let aabb = app.world().get::<Aabb>(skin).unwrap();
        (aabb.min().y, aabb.max().y)
    };
    let near = |found: (f32, f32), want: (f32, f32)| {
        let off = (found.0 - want.0).abs() + (found.1 - want.1).abs();
        assert!(off < 1e-3, "{found:?} statt {want:?}");
    };
    heights(&mut app);
    near(heights(&mut app), (0.0, 1.5));
    // Die grobe Stufe hat nur den Arm, und der ist um 90° gekippt.
    let go = |app: &mut App, z: f32| {
        let mut at = app.world_mut().get_mut::<Transform>(camera).unwrap();
        at.translation.z = z;
    };
    go(&mut app, 40.0);
    near(heights(&mut app), (1.5, 1.5));
    app.world_mut().get_mut::<Transform>(arm).unwrap().rotation = Quat::IDENTITY;
    near(heights(&mut app), (1.5, 2.5));
    // Die mittlere hat nur das Dreieck am Boden.
    go(&mut app, 15.0);
    near(heights(&mut app), (0.0, 0.5));
}

/// Wer im Bett liegt, ist nach hinten so lang, wie er stehend hoch ist, und genau das umfasst
/// die Begrenzung. Mit der aus dem Stehen verschwände er, sobald das Bett am Bildrand liegt.
#[test]
fn begrenzung_im_liegen() {
    let figure = Figure::read(&glb::figure().bytes()).unwrap();
    let clips = Clips::read(&glb::resting_clips().bytes()).unwrap();
    let at = Transform::from_xyz(10.0, 3.0, 0.0);
    let (mut app, root, _) = alone(&figure, &clips, at);
    let skin = skin(app.world(), root);
    let mut bounds = |clip: &str| {
        let world = app.world_mut();
        let joints = world.get::<SkinnedMesh>(skin).unwrap().joints.clone();
        for (joint, at) in joints.iter().zip(first(&figure.skeleton, &clips, clip)) {
            *world.get_mut::<Transform>(*joint).unwrap() = at;
        }
        app.update();
        app.update();
        let aabb = app.world().get::<Aabb>(skin).unwrap();
        let foot = app.world().get::<GlobalTransform>(skin).unwrap();
        let foot = foot.translation() - at.translation;
        [aabb.min(), aabb.max()].map(|p| Vec3::from(p) + foot)
    };
    let near = |found: [Vec3; 2], want: [Vec3; 2]| {
        let off = found[0].distance(want[0]) + found[1].distance(want[1]);
        assert!(off < 1e-3, "{found:?} statt {want:?}");
    };
    near(bounds(STAND), [Vec3::ZERO, Vec3::new(1.0, 2.5, 0.0)]);
    near(
        bounds(Clip::Lie.name()),
        [Vec3::ZERO, Vec3::new(1.0, 0.0, 2.5)],
    );
}

/// Umriss für Schild und Fadenkreuz: von den Füßen zum Kopf, gemessen im ersten Bild des
/// Clips. Im Liegen steht das Schild über der Mitte.
#[test]
fn umriss_aus_dem_clip() {
    let figure = Figure::read(&glb::figure().bytes()).unwrap();
    let clips = Clips::read(&glb::resting_clips().bytes()).unwrap();
    let near = |clip, want: Body| {
        let found = outline(&figure, &clips, clip);
        let off = found.axis.0.distance(want.axis.0)
            + found.axis.1.distance(want.axis.1)
            + found.top.distance(want.top);
        assert!(off < 1e-5, "{clip:?}: {found:?} statt {want:?}");
    };
    // Die beiden unteren Ecken der Mini-Figur liegen 1 m auseinander.
    let feet = Vec3::X * 0.5;
    // Im Sitzen kippt der Arm auf 1,5 m Höhe nach hinten.
    let head = Vec3::new(0.0, 1.5, 1.0);
    near(
        Clip::Sit,
        Body {
            axis: (feet, head),
            top: head,
        },
    );
    let head = Vec3::Z * 2.5;
    near(
        Clip::Lie,
        Body {
            axis: (feet, head),
            top: Vec3::new(0.25, 0.0, 1.25),
        },
    );
}

/// Regel für eine Stelle, von Hand gerechnet: anheben, bis das Bein aufliegt, aber den
/// vorderen Fuß und das Knie höchstens 3 cm hoch.
#[test]
fn anhebung_mit_handrechnung() {
    for (knee, feet, front, want) in [
        // Das Knie steckt 8 cm tief, der Fuß steht richtig: Er begrenzt.
        (-0.08, 0.0, 0.0, 0.03),
        // Beide stecken: hoch, bis das Knie aufliegt. Der Fuß steht danach auf 1 cm.
        (-0.08, -0.07, -0.07, 0.08),
        (-0.08, -0.08, -0.08, 0.08),
        // Der vordere Fuß steckt viel tiefer: Das Knie begrenzt, sonst hinge es 4,8 cm hoch.
        (-0.088, -0.136, -0.136, 0.118),
        // Ebenso, wenn der hintere so tief steckt.
        (-0.02, -0.08, -0.08, 0.05),
        (-0.02, -0.08, 0.0, 0.03),
        (-0.08, 0.04, 0.04, 0.0),
        (0.04, -0.05, -0.05, 0.0),
        (-0.02, 0.0, 0.0, 0.02),
        (0.01, 0.01, 0.01, 0.0),
        (0.0, 0.0, 0.0, 0.0),
    ] {
        let found = Contact { knee, feet, front }.raise();
        assert!(
            (found - want).abs() < 1e-6,
            "{knee} {feet} {front}: {found}"
        );
    }
}

/// Höhen aus [`glb::LIMBS`]: Sie kniet links, der rechte Fuß steht vorn. Der hintere ist auf
/// den Zehen, seine Ferse steht hoch.
fn kneeling(knee: f32, front: f32) -> [f32; 7] {
    [0.5, knee, 0.1, 0.5, 0.5, front, 0.6]
}

fn mirrored([a, b, c, d, e, f, hand]: [f32; 7]) -> [f32; 7] {
    [d, e, f, a, b, c, hand]
}

fn kneel_of(keys: &[(f32, [f32; 7])]) -> f32 {
    let figure = Figure::read(&glb::kneeler().bytes()).unwrap();
    let clips = Clips::read(&glb::kneeling_clips(keys).bytes()).unwrap();
    clips.fits(&figure.skeleton).unwrap();
    assert_eq!(contacts(&figure, &clips).len(), KNEEL_SAMPLES);
    kneel(&figure, &clips)
}

/// Gemessen wird an beiden Beinen über den ganzen Clip, und der vordere Fuß und das Knie
/// begrenzen.
#[test]
fn knien_wird_gemessen() {
    let near = |found: f32, want: f32, what: &str| {
        assert!((found - want).abs() < 1e-5, "{what}: {found} statt {want}");
    };
    let all = |pose| kneel_of(&[(0.0, pose), (1.0, pose)]);
    for (knee, front, want) in [
        (0.02, 0.0, 0.0),
        (-0.02, 0.0, 0.02),
        (-0.08, 0.0, 0.03),
        (-0.08, -0.07, 0.08),
        // Auch der Fuß zählt zum Bein, aber das Knie schwebt nicht.
        (-0.03, -0.05, 0.05),
        (0.0, -0.05, 0.03),
        (-0.088, -0.136, 0.118),
    ] {
        let pose = kneeling(knee, front);
        near(all(pose), want, "links kniend");
        near(all(mirrored(pose)), want, "rechts kniend");
        let mut reaching = pose;
        reaching[6] = -0.5;
        near(all(reaching), want, "Hand unter dem Boden");
    }
    // Sinkt sie an einer Stelle weniger ein, gilt das im ganzen Clip.
    let (deep, shallow) = (kneeling(-0.08, -0.07), kneeling(-0.01, 0.0));
    near(
        kneel_of(&[(0.0, deep), (0.4, shallow), (1.0, deep)]),
        0.01,
        "Mitte",
    );
    near(
        kneel_of(&[(0.0, deep), (1.0, shallow)]),
        0.01,
        "letztes Bild",
    );
    near(
        kneel_of(&[(0.0, shallow), (1.0, deep)]),
        0.01,
        "erstes Bild",
    );
    // Wechselt sie das Knie, wechselt auch der Fuß, der begrenzt.
    let turned = kneel_of(&[
        (0.0, kneeling(-0.08, 0.0)),
        (1.0, mirrored(kneeling(-0.08, 0.0))),
    ]);
    assert!(turned <= 0.03, "{turned}");
}

/// Fehlt der Clip oder ein Knochen der Beine, bleibt alles, wie es ist.
#[test]
fn ohne_beine_keine_anhebung() {
    let deep = kneeling(-0.08, -0.07);
    let clips = || glb::kneeling_clips(&[(0.0, deep), (1.0, deep)]);
    let measure = |figure: &glb::Draft, clips: &glb::Draft| {
        let figure = Figure::read(&figure.bytes()).unwrap();
        kneel(&figure, &Clips::read(&clips.bytes()).unwrap())
    };
    assert!(measure(&glb::kneeler(), &clips()) > 0.07);
    for (i, (name, _)) in glb::LIMBS.iter().enumerate().take(6) {
        let (mut figure, mut moved) = (glb::kneeler(), clips());
        for draft in [&mut figure, &mut moved] {
            assert_eq!(draft.json["nodes"][i + 2]["name"], *name);
            draft.json["nodes"][i + 2]["name"] = json!("anders");
        }
        assert_eq!(measure(&figure, &moved), 0.0, "{name}");
    }
    let mut older = clips();
    let animations = older.json["animations"].as_array_mut().unwrap();
    animations.retain(|clip| clip["name"] != "Fixing_Kneeling");
    assert_eq!(measure(&glb::kneeler(), &older), 0.0);
    let mini = Figure::read(&glb::figure().bytes()).unwrap();
    let clips = Clips::read(&glb::acting_clips().bytes()).unwrap();
    assert_eq!(kneel(&mini, &clips), 0.0, "Mini-Figur ohne Beine");
}

/// Wer kniet, steht um die gemessene Anhebung höher, beim Überblenden anteilig. Alle anderen
/// stehen genau so hoch, wie die Pose es sagt. Das gilt beim Hinknien wie beim Aufstehen.
/// Wurzel, Schild und Fadenkreuz folgen, in der Pause und bei einer neu angelegten Figur ist
/// es dasselbe.
#[test]
fn nur_knien_hebt() {
    let pose = kneeling(-0.08, -0.07);
    let file = |path: &str| {
        Ok(Some(match path.ends_with("_clips.glb") {
            true => glb::kneeling_clips(&[(0.0, pose), (1.0, pose)]).bytes(),
            false => glb::kneeler().bytes(),
        }))
    };
    let from = SimTime::at(0, 6, 0);
    let (worker, starts, ends) = repairer(from);
    let town = |around: SimTime| {
        let models = |_: &_| ModelSet::default();
        let set = FigureSet::read(file).0;
        let mut app = town_swapped(from, TimeScale::X1, models, set, |_, mut sim| {
            break_bed(&mut sim);
            sim.run_until(SimTime(around.ticks() - 60), true);
            sim
        });
        from_above(&mut app);
        app
    };
    let (mut kneels, mut blends, mut others) = (0, 0, BTreeSet::new());
    let mut check = |app: &App| {
        let world = app.world();
        for v in &world.resource::<CurrentScene>().0.agents {
            let shown = world.resource::<Figures>().0[&v.agent];
            let look = &world.resource::<Looks>().0[shown.outfit];
            assert!((look.kneel - 0.08).abs() < 1e-5, "{}", look.kneel);
            let pose = world.get::<Puppet>(shown.root).unwrap().want.unwrap();
            let plays = [Some(pose.play), pose.fading];
            let kneeling = plays.iter().flatten();
            let kneeling = kneeling.filter(|p| p.clip == Clip::Act(acts::Clip::Kneel));
            let weights: Vec<f32> = kneeling.map(|p| p.weight).collect();
            match weights[..] {
                [] => {
                    assert_eq!(shown.lift, pose.lift, "{}", v.label);
                    others.insert(pose.play.clip.name());
                }
                [weight] => {
                    let want = pose.lift + weight * look.kneel;
                    assert!((shown.lift - want).abs() < 1e-6, "{}", v.label);
                    kneels += 1;
                    blends += usize::from(weight > 0.0 && weight < 1.0);
                }
                _ => panic!("{pose:?}"),
            }
            let at = *world.get::<Transform>(shown.root).unwrap();
            assert_eq!(at, place(v, shown.lift), "{}", v.label);
            let body = world.resource::<Figures>().body(v);
            assert_eq!(body.top, look.body(&pose.play).at(&at).top, "{}", v.label);
        }
        world.resource::<Figures>().0[&worker].lift
    };
    let mut app = town(ends);
    app.update();
    let lift = check(&app);
    assert!((lift - 0.08).abs() < 1e-5, "vor dem Aufstehen: {lift}");
    let mut steps = vec![lift];
    for _ in 0..200 {
        app.update();
        steps.push(check(&app));
    }
    assert!(steps.last().unwrap().abs() < 1e-5, "nach dem Aufstehen");
    let between = steps.iter().filter(|l| (0.005..0.075).contains(*l));
    assert!(between.count() > 3, "Sie fällt beim Aufstehen: {steps:?}");
    let mut app = town(starts);
    for _ in 0..200 {
        app.update();
        check(&app);
    }
    let lift = check(&app);
    assert!((lift - 0.08).abs() < 1e-5, "{lift}");
    app.world_mut().resource_mut::<Clockwork>().paused = true;
    app.update();
    assert_eq!(check(&app), lift, "Pause");
    app.world_mut().insert_resource(Figures::default());
    app.update();
    assert_eq!(check(&app), lift, "neu angelegt");
    println!("{kneels} mal kniend, {blends} davon im Überblenden, sonst {others:?}");
    assert!(kneels > 50 && blends > 3 && others.len() > 1);
}

/// Misst die gebauten Figuren: wie tief sie beim Knien einsinken, woran das liegt, wie weit
/// die Ansicht sie anhebt und wie tief sie liegen. Fehlen die GLBs, meldet der Test das und
/// prüft nichts.
#[test]
fn masse_der_figuren() {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let (set, _) = FigureSet::read_dir(&assets);
    if set.iter().next().is_none() {
        eprintln!("Übersprungen, ohne Figuren. ./scripts/build-figures.sh baut sie.");
        return;
    }
    let cm = |meters: f32| format!("{:+.1}", meters * 100.0);
    for (outfit, _, figure, clips) in set.iter() {
        let (mesh, skeleton) = (&figure.stages[0], &figure.skeleton);
        let main = main_bones(mesh);
        // Tiefster Punkt und der Knochen, zu dem er gehört.
        let lowest = |clip: &str, at: f32| {
            let bones = skeleton.bones.iter();
            let pose: Vec<Transform> = bones.map(|b| clips.pose(clip, b, at)).collect();
            let corners = posed(mesh, skeleton, &pose).into_iter().zip(&main);
            let low = corners.min_by(|a, b| a.0.y.total_cmp(&b.0.y)).unwrap();
            (low.0.y, &skeleton.bones[*low.1].name)
        };
        let (lies, lying) = lowest(Clip::Lie.name(), 0.0);
        let lies = format!("liegt {} cm ({lying})", cm(lies));
        let name = Clip::Act(acts::Clip::Kneel).name();
        let Some(clip) = clips.by_name.get(name) else {
            println!("{outfit}: ohne {name}, {lies}");
            continue;
        };
        let samples = 0..KNEEL_SAMPLES;
        let samples = samples.map(|i| clip.duration() * i as f32 / (KNEEL_SAMPLES - 1) as f32);
        let deepest = samples.map(|at| lowest(name, at));
        let (deep, bone) = deepest.min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        let contacts = contacts(figure, clips);
        assert!(!contacts.is_empty(), "{outfit}: Knochen der Beine fehlen");
        let range = |of: fn(&Contact) -> f32| {
            let all = contacts.iter().map(of);
            let ends = (all.clone().reduce(f32::min), all.reduce(f32::max));
            (ends.0.unwrap(), ends.1.unwrap())
        };
        let (low, front) = (range(|c| c.low()), range(|c| c.front));
        let knee = range(|c| c.knee);
        let lift = kneel(figure, clips);
        println!(
            "{outfit}: kniet, tiefster Punkt {} cm ({bone}), Beine {} bis {}, Knie {} bis {}, \
             vorderer Fuß {} bis {}, Anhebung {}; {lies}",
            cm(deep),
            cm(low.0),
            cm(low.1),
            cm(knee.0),
            cm(knee.1),
            cm(front.0),
            cm(front.1),
            cm(lift)
        );
        for (what, highest) in [("Der vordere Fuß", front.1), ("Das Knie", knee.1)] {
            assert!(
                lift == 0.0 || highest + lift <= KNEEL_AIR + 1e-4,
                "{outfit}: {what} schwebt {} cm",
                cm(highest + lift)
            );
        }
    }
    let (ready, all) = set.count();
    println!("{ready} von {all} Figuren gemessen, Fehlendes und Defektes steht hier nicht.");
}
