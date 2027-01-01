//! Alle ohne Dateien und ohne Grafikkarte, bis auf [`masse_der_gegenstaende`].

use std::f32::consts::PI;

use super::*;
use city_core::{SimTime, TimeScale};
use city_scene::Scene;

use crate::figures::motion::tests::{break_bed, repairer};
use crate::figures::read::{Bone, Skeleton};
use crate::figures::tests::mini_set;
use crate::light::tests::{town_of, town_swapped};
use crate::models::ModelSet;
use crate::models::tests::leaf_glb;

const HAT: usize = 0;
const WRENCH: usize = 1;
const SUITCASE: usize = PROPS.len() - 1;

/// Was eine Regel außer der Simulation sieht.
struct Town {
    content: Content,
    furniture: Furnishing,
}

impl Town {
    fn new(content: Content) -> Self {
        let furnished = city_graybox::furnish_registry(&content.registry, &content.district);
        let furniture = furnished.unwrap().1;
        Self { content, furniture }
    }

    fn who<'a>(&'a self, sim: &'a SimWorld, v: &'a AgentVisual) -> Who<'a> {
        Who {
            v,
            sim,
            entity: sim
                .world()
                .resource::<AgentIndex>()
                .0
                .get(&v.agent)
                .copied(),
            content: &self.content,
            plan: self.content.plan().unwrap().1,
            furniture: &self.furniture,
            models: None,
        }
    }
}

/// Das Szenario der Bildserien: ein kaputtes Bett, ein kaputter Herd, eine Flaschensammlerin.
fn series_town(start: SimTime) -> (Town, SimWorld) {
    let scenario = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scenarios/figuren_taetigkeiten.ron"
    );
    let args = ["--scenario", scenario].map(str::to_owned);
    let args = crate::args::parse(args).unwrap();
    let (content, sim, _) = crate::load(&args, start).unwrap();
    (Town::new(content), sim)
}

/// Ein Gegenstand aus der Tabelle an einer erfundenen Stelle.
fn at(at: Anchor) -> Prop {
    Prop {
        at,
        turn: [0.0; 2],
        shift: Vec3::ZERO,
        ..PROPS[WRENCH]
    }
}

/// `figure` mit weiteren Knochen: Name, Lage gegenüber dem Punkt zwischen den Füßen und Drehung.
/// Alle hängen an `Root`.
fn with_bones(mut figure: Figure, bones: &[(&str, Vec3, Quat)]) -> Figure {
    let Skeleton {
        base,
        bones: all,
        inverse_bind,
    } = &mut figure.skeleton;
    let root = base.to_matrix() * all[0].rest.to_matrix();
    for &(name, at, turn) in bones {
        let place = Mat4::from_rotation_translation(turn, at);
        all.push(Bone {
            name: name.to_owned(),
            parent: Some(0),
            rest: Transform::from_matrix(root.inverse() * place),
        });
        inverse_bind.push(place.inverse());
    }
    figure
}

/// Rechte Hand mit der Handfläche nach unten, der Arm zeigt zur Seite. `turn` dreht die Achsen
/// jedes Knochens beliebig.
fn right_hand(turn: Quat) -> [(&'static str, Vec3, Quat); 4] {
    [
        ("Wrist.R", Vec3::new(0.70, 1.4, 0.0), turn),
        ("Thumb1.R", Vec3::new(0.72, 1.39, -0.04), turn),
        ("Index2.R", Vec3::new(0.80, 1.4, -0.03), turn),
        ("Pinky2.R", Vec3::new(0.80, 1.4, 0.03), turn),
    ]
}

/// [`right_hand`] gespiegelt.
fn left_hand() -> Vec<(String, Vec3, Quat)> {
    let mirrored = right_hand(Quat::IDENTITY)
        .into_iter()
        .map(|(name, at, turn)| {
            let at = at * Vec3::new(-1.0, 1.0, 1.0);
            (name.replace(".R", ".L"), at, turn)
        });
    mirrored.collect()
}

fn mini_figure() -> Figure {
    mini_set().figures["man_suit"].1.clone()
}

/// Wo der Gegenstand steht, gegenüber dem Punkt zwischen den Füßen.
fn stands(prop: &Prop, figure: &Figure) -> Transform {
    let rest = Rest::new(figure);
    let fit = prop.fit("man_suit", &rest).unwrap();
    let above = fit.bone.map_or(Mat4::IDENTITY, |bone| rest.bones[bone]);
    Transform::from_matrix(above * fit.local.to_matrix())
}

#[track_caller]
fn near(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 1e-4, "{a} statt {b}");
}

/// Der Hut ist so groß, dass der Kopf hineinpasst, und sitzt mittig. Eine Kugel ist auf der Höhe
/// der Öffnung am breitesten Punkt darin.
#[test]
fn hut_passt_auf_den_kopf() {
    let ball = |radius: Vec3, middle: Vec3| -> Vec<Vec3> {
        let point = |i: usize| {
            let (up, round) = ((i / 24) as f32 / 23.0 * PI, (i % 24) as f32 / 12.0 * PI);
            let on = Vec3::new(up.sin() * round.cos(), up.cos(), up.sin() * round.sin());
            middle + on * radius
        };
        (0..24 * 24).map(point).collect()
    };
    let (opening, depth) = ([0.20, 0.22], 0.10);
    let middle = Vec3::new(0.01, 1.6, -0.02);
    let mut last = 0.0;
    for radius in [0.08, 0.10, 0.12, 0.14] {
        let head = ball(Vec3::new(radius, 0.12, radius), middle);
        let (at, scale) = Anchor::head(&head, opening, depth).unwrap();
        assert!(scale > last && scale < HAT_SCALE[1], "{radius}: {scale}");
        last = scale;
        assert!(at.with_y(0.0).distance(middle.with_y(0.0)) < 2e-3, "{at}");
        assert!((at.y - (1.72 - depth * scale)).abs() < 1e-3, "{at}");
        let half = Vec2::from(opening) * scale / 2.0;
        for p in head.iter().filter(|p| p.y >= at.y) {
            let off = *p - at;
            assert!((Vec2::new(off.x, off.z) / half).length() <= 1.001, "{p}");
        }
    }
    // Sehr viel Haar: Der Hut wächst nicht ohne Ende.
    let wild = ball(Vec3::splat(0.4), middle);
    let (_, most) = Anchor::head(&wild, opening, depth).unwrap();
    assert_eq!(most, HAT_SCALE[1]);
    assert_eq!(Anchor::head(&[], opening, depth), None);
}

/// Der Griff liegt in der Handfläche, quer zu den Fingern, und das Maul schaut beim Daumen heraus.
/// Wie die Achsen der Knochen liegen, ist gleich.
#[test]
fn schluessel_liegt_in_der_faust() {
    let mut all = Vec::new();
    for turn in [
        Quat::IDENTITY,
        Quat::from_euler(EulerRot::XYZ, 0.4, 1.9, -2.5),
    ] {
        let figure = with_bones(mini_figure(), &right_hand(turn));
        let hand = stands(&at(Anchor::Hand(Side::Right)), &figure);
        // Arm zur Seite, Daumen nach vorn, Handfläche unten.
        near(hand.rotation * Vec3::NEG_Z, Vec3::X);
        near(hand.rotation * Vec3::Y, Vec3::NEG_Z);
        near(hand.translation, Vec3::new(0.775, 1.4 - 0.035, 0.0));
        let wrench = stands(&PROPS[WRENCH], &figure);
        near(wrench.rotation * Vec3::NEG_Z, Vec3::NEG_Z);
        near(wrench.scale, Vec3::ONE);
        // Das Ende des Griffs im Modell, 11 cm hinter der Mitte, ragt unten nur etwas heraus.
        let butt = wrench.transform_point(Vec3::Z * 0.11);
        assert!((butt.z - 0.06).abs() < 1e-3, "{butt}");
        all.push(wrench);
    }
    near(all[0].translation, all[1].translation);
}

/// Der Koffer hängt aufrecht unter der rechten Faust, die lange Seite in Laufrichtung. Wie Arm und
/// Hand gerade stehen, ist gleich (`teller_bleibt_waagerecht`).
#[test]
fn koffer_haengt_an_der_hand() {
    let case = &PROPS[SUITCASE];
    assert_eq!(case.model, "props/clutter/suitcase.glb");
    assert_eq!(case.at, Anchor::Level(Side::Right));
    // An derselben Stelle wie der Schlüssel: In der Hand ist nie beides.
    assert_eq!(case.at.spot(), PROPS[WRENCH].at.spot());
    let own = case.own(1.0);
    near(own.rotation * Vec3::Y, Vec3::Y);
    assert!((own.rotation * Vec3::X).z.abs() > 0.999);
    // Mitte des Griffs im Modell.
    near(own.transform_point(Vec3::Y * 0.63), Vec3::ZERO);
}

/// Wer ausgezogen ist, trägt den Koffer bis zur Tram, und sonst niemand. Er ist dabei kein Agent
/// mehr, Mütze und Schlüssel bekommt er nicht.
#[test]
fn koffer_auf_dem_weg_zur_tram() {
    let eight = SimTime::at(1, 8, 0);
    // Davor gibt es ihn schon als Bewohner: Die Figur bleibt dieselbe.
    let mut app = town_swapped(
        SimTime(eight.ticks() - 120),
        TimeScale::X5,
        |_| ModelSet::default(),
        dressed(),
        |_, mut sim| {
            let contract = city_sim::contract_id("mini", "a_flat_6");
            assert!(sim.force_eviction_for_test(contract, eight));
            sim
        },
    );
    // Eine neue Figur hat im ersten Bild noch keine Knochen.
    app.update();
    let root = |world: &World, id| Some(world.resource::<Figures>().standing(id)?.0);
    let mut roots = BTreeMap::new();
    let (mut with, mut gone) = (0, 0);
    for _ in 0..4_000 {
        app.update();
        let world = app.world();
        for v in &scene(world).agents {
            let now = root(world, v.agent);
            let first = *roots.entry(v.agent).or_insert(now);
            assert!(!v.luggage || now == first && now.is_some(), "neue Figur");
        }
        let held = &world.resource::<Carrying>().0;
        let held: Vec<_> = held.keys().filter(|(_, prop)| *prop == SUITCASE).collect();
        let shown = scene(world).agents.iter().filter(|v| v.luggage);
        let shown: Vec<_> = shown.map(|v| v.agent).collect();
        assert_eq!(held.iter().map(|(id, _)| *id).collect::<Vec<_>>(), shown);
        for &id in &shown {
            assert!(parts(world, id, HAT).is_empty() && parts(world, id, WRENCH).is_empty());
        }
        with += u32::from(!shown.is_empty());
        gone += u32::from(with > 0 && shown.is_empty());
        if gone > 3 {
            break;
        }
    }
    assert!(with > 20 && gone > 3, "{with} mit, {gone} danach");
}

/// Links ist gespiegelt: Die Handfläche zeigt auch dort nach unten.
#[test]
fn linke_hand() {
    let left = left_hand();
    let left: Vec<_> = left
        .iter()
        .map(|(n, at, q)| (n.as_str(), *at, *q))
        .collect();
    let figure = with_bones(mini_figure(), &left);
    let hand = stands(&at(Anchor::Hand(Side::Left)), &figure);
    near(hand.rotation * Vec3::NEG_Z, Vec3::NEG_X);
    near(hand.rotation * Vec3::Y, Vec3::NEG_Z);
    near(hand.translation, Vec3::new(-0.775, 1.4 - 0.035, 0.0));
}

/// Ohne Knochen kein Gegenstand, und wer schon einen Hut hat, bekommt keinen zweiten.
#[test]
fn wer_nichts_bekommt() {
    let bare = mini_figure();
    let rest = Rest::new(&bare);
    let on_bone = |p: &&Prop| p.at.spot() < 3;
    let mut on_bones = PROPS.iter().filter(on_bone);
    assert!(on_bones.all(|p| p.fit("man_suit", &rest).is_none()));
    let ground = at(Anchor::Ground).fit("man_suit", &rest).unwrap();
    assert_eq!((ground.bone, ground.local), (None, Transform::IDENTITY));
    let whole = wearer(bare);
    let rest = Rest::new(&whole);
    for outfit in HATTED {
        assert_eq!(PROPS[HAT].fit(outfit, &rest), None);
        assert!(PROPS[WRENCH].fit(outfit, &rest).is_some());
    }
    assert!(PROPS[HAT].fit("man_suit", &rest).is_some());
}

/// Mit Kopf und rechter Hand; am Kopf hängt, was sonst am `Arm.L` hängt.
fn wearer(figure: Figure) -> Figure {
    let figure = with_bones(figure, &right_hand(Quat::IDENTITY));
    let left = left_hand();
    let left: Vec<_> = left
        .iter()
        .map(|(n, at, q)| (n.as_str(), *at, *q))
        .collect();
    let mut figure = with_bones(figure, &left);
    figure.skeleton.bones[1].name = "Head".into();
    figure
}

/// Mini-Figuren, die alles tragen können. Statt der Modelle dient ein Türblatt.
fn dressed() -> FigureSet {
    let mut set = mini_set();
    for (_, figure) in set.figures.values_mut() {
        *figure = wearer(figure.clone());
    }
    let leaf = || leaf_glb(crate::doors::LeafKind::ALL[0]);
    let (gear, notes) = Gear::read(Path::new("assets"), |_| Ok(Some(leaf())));
    let models: BTreeSet<_> = PROPS.iter().map(|p| p.model).collect();
    assert_eq!((gear.0.len(), notes), (models.len(), Vec::new()));
    set.gear = gear;
    set
}

/// Zu jedem Modell der Tabelle gibt es die Quelle, zu jeder Regel den Content, und die Outfits
/// mit Hut gibt es.
#[test]
fn tabelle_passt_zu_den_daten() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for prop in &PROPS {
        let source = prop.model.replace(".glb", ".sculta");
        let source = root.join("assets/sources").join(source);
        assert!(source.is_file(), "{}", source.display());
        assert!(prop.reach > 0.0 && prop.scale > 0.0);
    }
    let all = super::super::OUTFITS.iter().flat_map(|(_, names)| *names);
    let all: Vec<_> = all.collect();
    assert!(HATTED.iter().all(|name| all.contains(&name)));
    let registry = crate::walk_tests::registry();
    assert!(registry.roles.contains_key("baker"));
    let mut actors = registry.interactions.values().flat_map(|i| &i.actors);
    assert!(actors.any(|a| a.animation == "repair"));
}

/// Was fehlt oder defekt ist, sagt der Start; der Rest bleibt.
#[test]
fn start_meldet_was_fehlt() {
    let assets = Path::new("assets");
    let leaf = leaf_glb(crate::doors::LeafKind::ALL[0]);
    let (gear, notes) = Gear::read(assets, |path| match path {
        "props/tools/wrench.glb" => Ok(None),
        "props/clothing/baker_hat.glb" => Ok(Some(b"glTF".to_vec())),
        _ => Ok(Some(leaf.clone())),
    });
    assert_eq!(gear.0.len(), 11);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].starts_with("Modell props/clothing/baker_hat.glb: kein lesbares GLB"));
    assert_eq!(
        notes[1],
        "Figuren ohne props/tools/wrench.glb (in assets). ./scripts/build-assets.sh baut sie."
    );
}

/// Eine Mütze trägt, wer als Bäcker in seinem Laden Schicht hat: beide Bäcker, in Backstube,
/// Laden und Personalraum, sonst niemand und nirgends.
#[test]
fn muetze_nur_in_der_schicht() {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    let (content, mut sim, _) = crate::load(&args, SimTime::at(1, 4, 0)).unwrap();
    let town = Town::new(content);
    let plan = town.content.plan().unwrap().1;
    let mut hats: BTreeMap<AgentId, u32> = BTreeMap::new();
    let (mut rooms, mut bare) = (BTreeSet::new(), 0);
    while sim.now() < SimTime::at(2, 0, 0) {
        sim.run_until(sim.now() + 300, true);
        for v in &CurrentScene::at(&sim, &town.content, 0.0).0.agents {
            let entity = sim.world().resource::<AgentIndex>().0[&v.agent];
            let who = town.who(&sim, v);
            let key = plan.place_key(v.place).unwrap();
            let baker = sim.world().get::<Role>(entity);
            let baker = baker.is_some_and(|r| r.role_id == "baker");
            if (PROPS[HAT].when)(&who) {
                assert!(baker, "{}", v.label);
                assert!((4..14).contains(&sim.now().hour()), "{:?}", sim.now());
                *hats.entry(v.agent).or_default() += 1;
                rooms.insert(key.to_owned());
            } else if baker {
                bare += 1;
            }
        }
    }
    println!("{hats:?} in {rooms:?}, {bare} mal Bäcker ohne");
    assert!(
        hats.len() >= 2 && hats.values().all(|n| *n > 100),
        "{hats:?}"
    );
    let shop = ["bakehouse", "bakery_shop", "bakery_staff_room"];
    assert!(
        rooms.iter().all(|r| shop.contains(&r.as_str())),
        "{rooms:?}"
    );
    assert!(rooms.len() > 1 && bare > 20);
}

/// Alle Teile von Gegenstand `prop`, die `agent` im Bild trägt.
fn parts(world: &World, agent: AgentId, prop: usize) -> Vec<Entity> {
    let held = world.resource::<Carrying>().0.get(&(agent, prop));
    held.map_or_else(Vec::new, |held| held.parts.clone())
}

fn scene(world: &World) -> &Scene {
    &world.resource::<CurrentScene>().0
}

/// `mini` mit kaputtem Bett, `lead` Ticks bevor die Reparatur beginnt.
fn before_repair(starts: SimTime, lead: u64, scale: TimeScale, set: FigureSet) -> App {
    let from = SimTime::at(0, 6, 0);
    town_swapped(
        from,
        scale,
        |_| ModelSet::default(),
        set,
        |_, mut sim| {
            break_bed(&mut sim);
            sim.run_until(SimTime(starts.ticks() - lead), true);
            sim
        },
    )
}

/// Der Schlüssel ist genau so lange in der Hand, wie die Reparatur zu sehen ist, bei jedem Tempo.
/// Er hängt am Knochen der Hand, und wer mittendrin neu erscheint, hat ihn auch.
#[test]
fn schluessel_kommt_und_geht_mit_der_reparatur() {
    let (worker, starts, ends) = repairer(SimTime::at(0, 6, 0));
    for scale in [TimeScale::X5, TimeScale::X20, TimeScale::X120] {
        let mut app = before_repair(starts, 120, scale, dressed());
        let (mut with, mut without) = (0, 0);
        while app.world().resource::<Sim>().0.now() < ends + 240 {
            app.update();
            let world = app.world();
            let v = scene(world).agents.iter().find(|v| v.agent == worker);
            let busy = v
                .and_then(|v| v.action.as_ref())
                .is_some_and(|a| a.tag == "repair");
            let held = parts(world, worker, WRENCH);
            assert_eq!(!held.is_empty(), busy, "{scale:?}");
            assert!(held.iter().all(|&e| world.get_entity(e).is_ok()));
            with += u32::from(busy);
            without += u32::from(!busy);
        }
        assert!(
            with > 3 && without > 1,
            "{scale:?}: {with} mit, {without} ohne"
        );
        let mut left = app.world_mut().query::<(&Worn, &Name)>();
        let mut left = left.iter(app.world());
        assert!(!left.any(|(_, name)| name.as_str() == PROPS[WRENCH].model));
    }

    // Wie nach dem Laden: Die Szene beginnt mitten in der Reparatur.
    let middle = SimTime((starts.ticks() + ends.ticks()) / 2);
    let mut app = before_repair(middle, 0, TimeScale::X1, dressed());
    app.update();
    app.update();
    let world = app.world();
    let held = parts(world, worker, WRENCH);
    assert!(!held.is_empty());
    let root = world.resource::<Figures>().standing(worker).unwrap().0;
    let children = world.get::<Children>(root).unwrap().iter();
    let skin = children.filter_map(|e| world.get::<SkinnedMesh>(e)).next();
    // Nach `Root` und `Head` kommt das Handgelenk.
    let wrist = skin.unwrap().joints[2];
    for &part in &held {
        assert_eq!(world.get::<ChildOf>(part).unwrap().parent(), wrist);
        assert!(world.entity(part).contains::<NotShadowCaster>());
        // Bis zur Figur hinauf erbt er die Sichtbarkeit. Er selbst ist hier zu weit weg.
        assert_eq!(world.get::<Visibility>(part), Some(&Visibility::Hidden));
        let mut above = wrist;
        while above != root {
            assert_eq!(world.get::<Visibility>(above), Some(&Visibility::Inherited));
            above = world.get::<ChildOf>(above).unwrap().parent();
        }
    }
    // Verschwindet die Figur, gehen die Teile mit, und eine neue bekommt neue.
    let world = app.world_mut();
    world.entity_mut(root).despawn();
    world.insert_resource(Figures::default());
    app.update();
    let world = app.world();
    let new = parts(world, worker, WRENCH);
    assert_eq!(new.len(), held.len());
    assert!(held.iter().all(|&e| world.get_entity(e).is_err()));
    assert!(new.iter().all(|&e| world.get_entity(e).is_ok()));
}

/// Die Mütze ist so hell wie der Raum, in dem der Bäcker steht, auch nach einem Wechsel, und
/// alle Träger teilen sich Meshes und Materialien.
#[test]
fn licht_des_raums() {
    let mut app = town_of(
        SimTime::at(1, 5, 30),
        TimeScale::X20,
        |_| ModelSet::default(),
        dressed(),
    );
    let (mut rooms, mut together) = (BTreeSet::new(), 0);
    for _ in 0..1500 {
        app.update();
        let world = app.world();
        let (light, content) = (world.resource::<LightMap>(), world.resource::<Content>());
        let rack = world.resource::<Rack>();
        let mut paints = Vec::new();
        let all = world.resource::<Carrying>().0.iter();
        for ((agent, _), held) in all.filter(|((_, prop), _)| *prop == HAT) {
            let v = scene(world).agents.iter().find(|v| v.agent == *agent);
            let room = agents::room_of(v.unwrap(), &content.layout, light);
            assert_eq!(held.room, room);
            let meshes = &rack.lit[&(HAT, room)];
            for (part, mesh) in held.parts.iter().zip(meshes) {
                assert_eq!(world.get::<Mesh3d>(*part).unwrap().0, *mesh);
            }
            let of = |e: &Entity| world.get::<MeshMaterial3d<StandardMaterial>>(*e).cloned();
            paints.push(held.parts.iter().map(of).collect::<Vec<_>>());
            rooms.insert(room);
        }
        together += usize::from(paints.len() > 1);
        assert!(paints.windows(2).all(|p| p[0] == p[1]));
    }
    assert!(rooms.len() > 1 && together > 10, "{rooms:?}, {together}");
    // Oben ist der Verlauf hell, die Mütze liegt ganz in seinem oberen Teil.
    let world = app.world();
    let (light, rack) = (world.resource::<LightMap>(), world.resource::<Rack>());
    let ((_, room), _) = rack.lit.iter().find(|((p, _), _)| *p == HAT).unwrap();
    let height = PROPS[HAT].at.height();
    let body = [-height, CAPSULE_HEIGHT - height];
    let lit = light.body_mesh(rack.parts[HAT][0].0.clone(), body, *room);
    let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) =
        lit.attribute(Mesh::ATTRIBUTE_UV_0)
    else {
        panic!("ohne Licht");
    };
    let lowest = light.body_uv(*room, height / CAPSULE_HEIGHT);
    assert!(
        uvs.iter()
            .all(|uv| uv[0] == lowest[0] && uv[1] <= lowest[1] + 1e-5)
    );
}

/// Weit weg ist nichts zu sehen, und an der Grenze flackert nichts. Aufnahmen kennen kein Bild
/// davor.
#[test]
fn entfernung() {
    let mut app = App::new();
    app.init_resource::<PoseSpent>()
        .insert_resource(Clockwork::new(TimeScale::X1))
        .add_systems(Update, by_distance);
    let world = app.world_mut();
    let agent = AgentId(1);
    let foot = Transform::from_xyz(3.0, 0.0, 0.0);
    let root = world.spawn((FigureRoot { agent }, foot)).id();
    let worn = Worn { root, reach: 10.0 };
    let part = world.spawn((worn, Visibility::Hidden)).id();
    let cam = world.spawn((Camera3d::default(), Transform::IDENTITY)).id();
    let mut shown = |distance: f32, held: bool| {
        app.world_mut().resource_mut::<Clockwork>().held = held;
        let at = Transform::from_xyz(3.0, CAPSULE_HEIGHT / 2.0, distance);
        app.world_mut().entity_mut(cam).insert(at);
        app.update();
        app.world().get::<Visibility>(part) != Some(&Visibility::Hidden)
    };
    for (distance, held, want) in [
        (9.5, false, false),
        (8.9, false, true),
        (9.9, false, true),
        (10.1, false, false),
        (9.9, false, false),
        (9.9, true, true),
        (10.1, true, false),
    ] {
        assert_eq!(
            shown(distance, held),
            want,
            "{distance} m, Aufnahme: {held}"
        );
    }
}

/// Ohne die Modelle entsteht nichts Neues.
#[test]
fn ohne_modelle_wie_bisher() {
    let start = SimTime::at(1, 6, 25);
    let mut app = town_of(start, TimeScale::X20, |_| ModelSet::default(), mini_set());
    for _ in 0..20 {
        app.update();
    }
    let world = app.world_mut();
    assert!(!world.contains_resource::<Rack>());
    assert_eq!(world.query::<&Worn>().iter(world).count(), 0);
}

/// Misst, wie Hut und Werkzeug an den gebauten Figuren sitzen. Fehlen die GLBs, meldet der Test
/// das und prüft nichts.
#[test]
fn masse_der_gegenstaende() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let (set, _) = FigureSet::load(&assets);
    if set.iter().next().is_none() {
        eprintln!("Übersprungen, ohne Figuren. ./scripts/build-figures.sh baut sie.");
        return;
    }
    let cm = |meters: f32| format!("{:.1}", meters * 100.0);
    for (outfit, _, figure, _) in set.iter() {
        let rest = Rest::new(figure);
        let head = rest.corners(rest.bone("Head").expect("Kopf"));
        let [min, max] = head.iter().fold([Vec3::MAX, Vec3::MIN], |[min, max], &p| {
            [min.min(p), max.max(p)]
        });
        let size = max - min;
        println!(
            "{outfit}: Kopf mit Haar {} breit, {} hoch, {} tief, Scheitel {} cm",
            cm(size.x),
            cm(size.y),
            cm(size.z),
            cm(max.y)
        );
        for prop in &PROPS {
            let Some(fit) = prop.fit(outfit, &rest) else {
                println!("  {}: trägt es nicht", prop.model);
                continue;
            };
            let above = fit.bone.map_or(Mat4::IDENTITY, |bone| rest.bones[bone]);
            let at = Transform::from_matrix(above * fit.local.to_matrix());
            let [x, y, z] = at.translation.to_array().map(cm);
            println!(
                "  {}: bei {x} / {y} / {z} cm, Größe {:.2}",
                prop.model, at.scale.x
            );
            assert!(at.scale.x > 0.5 && at.scale.x < 2.0, "{outfit}: {at:?}");
        }
    }
}

/// Auf den Bildern der beiden Serien trägt der Gezeigte wirklich, wonach das Bild heißt. Ändert
/// sich der Tagesablauf, brauchen sie neue Zeiten.
#[test]
fn serien_zeigen_die_gegenstaende() {
    let texts = [
        include_str!("../../../shots/figuren_gegenstaende.txt"),
        include_str!("../../../shots/figuren_gegenstaende_2.txt"),
    ];
    let shots = texts.map(|text| crate::shots::parse(text, Path::new("")).unwrap().shots);
    let mut shots = shots.concat();
    shots.sort_by_key(|s| s.at);
    let (town, mut sim) = series_town(SimTime::ZERO);
    let mut seen = [0; PROPS.len()];
    for shot in &shots {
        let crate::camera::CamSpec::Follow { name, .. } = &shot.cam else {
            continue;
        };
        sim.run_until(shot.at, true);
        let agent = crate::camera::find_agent(&sim, name).unwrap();
        let scene = CurrentScene::at(&sim, &town.content, 0.0).0;
        let who = town.who(
            &sim,
            scene.agents.iter().find(|v| v.agent == agent).unwrap(),
        );
        let outfit = city_scene::figure(agent, who.v.gender.unwrap());
        let path = shot.path.to_str().unwrap();
        let mut found = 0;
        for (i, prop) in PROPS.iter().enumerate() {
            let file = Path::new(prop.model).file_stem().unwrap();
            if path.contains(file.to_str().unwrap())
                && (prop.when)(&who)
                && who.stand(prop.at).is_some()
            {
                let hat = matches!(prop.at, Anchor::Head { .. });
                assert!(!hat || !HATTED.contains(&outfit), "{path}: {outfit}");
                seen[i] += 1;
                found += 1;
            }
        }
        assert!(found > 0, "{path}: {}", who.v.label);
    }
    // Den Koffer zeigt die Serie `auszug.txt` in einem anderen Szenario.
    seen[SUITCASE] += 1;
    let never = PROPS.iter().zip(seen).filter(|(_, n)| *n == 0);
    let never: Vec<_> = never.map(|(p, _)| p.model).collect();
    assert!(never.is_empty(), "auf keinem Bild: {never:?}");
}

/// Drei Tage im Szenario der Bildserien: Jeder Gegenstand kommt vor, bis auf die Getränke, die
/// niemand kauft, und jeder steht, wo er soll.
#[test]
fn alles_kommt_vor() {
    let (town, mut sim) = series_town(SimTime::at(0, 5, 0));
    let mut seen: Vec<Vec<String>> = vec![Vec::new(); PROPS.len()];
    let (mut free, mut tight) = (0, 0);
    while sim.now() < SimTime::at(3, 0, 0) {
        sim.run_until(sim.now() + 60, true);
        let scene = CurrentScene::at(&sim, &town.content, 0.0).0;
        for v in &scene.agents {
            let who = town.who(&sim, v);
            for (i, prop) in PROPS.iter().enumerate() {
                if !(prop.when)(&who) {
                    continue;
                }
                let at = who.stand(prop.at);
                match prop.at {
                    // Am Bett rückt erst die Ansicht die Figur vom Slot ans Fußende.
                    Anchor::Beside if v.label.ends_with("Bett reparieren") => {}
                    Anchor::Beside if at.is_none() => tight += 1,
                    Anchor::Beside => {
                        free += 1;
                        let far = at.unwrap().translation.distance(who.foot().translation);
                        assert!((0.5..0.9).contains(&far), "{}: {far}", v.label);
                    }
                    Anchor::Table => {
                        // Beide Tische sind 1,08 m hoch.
                        let Some(at) = at else { continue };
                        let above = at.translation - who.foot().translation;
                        assert!((above.y - 1.08).abs() < 1e-3, "{}: {above}", v.label);
                        let far = above.with_y(0.0).length();
                        assert!((0.3..0.7).contains(&far), "{}: {far}", v.label);
                    }
                    _ => {}
                }
                let time = city_scene::clock_text_seconds(sim.now());
                let outfit = city_scene::figure(v.agent, v.gender.unwrap());
                seen[i].push(format!("{time} {} {outfit} Blick {:.0}°", v.label, v.yaw));
            }
        }
    }
    println!("Werkzeugkasten: {free} mal frei, {tight} mal zu eng");
    for (prop, times) in PROPS.iter().zip(&seen) {
        let step = (times.len() / 6).max(1);
        let some: Vec<_> = times.iter().step_by(step).collect();
        println!(
            "{} {:?}: {} mal, {some:#?}",
            prop.model,
            prop.at,
            times.len()
        );
        let drink = prop.shift.y < 0.0 && prop.at == Anchor::Hand(Side::Right);
        // Hier zieht niemand aus, siehe `koffer_auf_dem_weg_zur_tram`.
        let moves = prop.model == PROPS[SUITCASE].model;
        assert!(drink || moves || !times.is_empty(), "{} nie", prop.model);
    }
    assert!(
        seen.iter()
            .zip(&PROPS)
            .any(|(t, p)| p.shift.y < 0.0 && !t.is_empty())
    );
    assert!(
        free > 20 && tight == 0,
        "{free} mal frei, {tight} mal zu eng"
    );
}

/// Kulisse auf dem Boden ist im Weg, eine Fußmatte und ein Hängeschrank nicht. Ist alles voll,
/// gibt es keinen Werkzeugkasten.
#[test]
fn werkzeugkasten_meidet_die_kulisse() {
    use city_graybox::{PlanRect, placement::decor::DecorPlacement};
    let (mut town, sim) = series_town(SimTime::at(1, 8, 50));
    let agent = crate::camera::find_agent(&sim, "Florian").unwrap();
    let scene = CurrentScene::at(&sim, &town.content, 0.0).0;
    let v = scene.agents.iter().find(|v| v.agent == agent).unwrap();
    let spot = |town: &Town| town.who(&sim, v).free_floor().map(|at| at.translation);
    let first = spot(&town).unwrap();
    // Ein Stück um `at`, so breit und von `low` bis `high` über dem Boden (mm).
    let piece = |at: Vec3, half: i32, [low, high]: [i32; 2]| {
        let [x, y, z] = at.to_array().map(|m| meters_to_mm(f64::from(m)));
        DecorPlacement {
            file: String::new(),
            key: String::new(),
            prop: String::new(),
            place: v.place,
            building: v.building.clone(),
            floor: v.floor,
            origin_mm: [x, y + low, z],
            rot: 0,
            min_mm: [x - half, y + low, z - half],
            max_mm: [x + half, y + high, z + half],
            blocks: false,
            way: PlanRect::new(x - half, z - half, x + half, z + half),
        }
    };
    for (range, moves) in [([0, 20], false), ([1_400, 2_000], false), ([0, 50], true)] {
        town.furniture.decor = vec![piece(first, 100, range)];
        let now = spot(&town);
        assert_eq!(now != Some(first), moves, "{range:?}: {now:?}");
    }
    town.furniture.decor = vec![piece(first, 3_000, [0, 50])];
    assert_eq!(spot(&town), None);
}

/// Zu jedem Getränk des Contents, das ein Modell hat, gibt es eine Zeile. Eine neue Flasche fiele
/// sonst nicht auf.
#[test]
fn jedes_getraenk_hat_eine_zeile() {
    let registry = crate::walk_tests::registry();
    let drinks = registry.goods.values();
    let drinks = drinks.filter(|g| g.tags.iter().any(|t| t == "drink"));
    let models: BTreeSet<_> = drinks.filter_map(|g| g.model.as_deref()).collect();
    assert!(models.len() > 1);
    for model in models {
        assert!(PROPS.iter().any(|p| p.model == model), "{model}");
    }
}

/// An einer Stelle hängt nie zweierlei: Der Handwerker mit Auftrag trägt draußen den Helm, keine
/// Wollmütze. Mehrere Hüte nennt die Tabelle deshalb in dieser Reihenfolge.
#[test]
fn eine_stelle_ein_gegenstand() {
    let mut app = town_of(
        SimTime::at(1, 6, 25),
        TimeScale::X120,
        |_| ModelSet::default(),
        dressed(),
    );
    let mut most = 0;
    for _ in 0..600 {
        app.update();
        let mut spots = BTreeSet::new();
        let held = &app.world().resource::<Carrying>().0;
        for (agent, prop) in held.keys() {
            assert!(spots.insert((*agent, PROPS[*prop].at.spot())), "{prop}");
        }
        most = most.max(held.len());
    }
    assert!(most > 2, "{most}");
}

/// Der Teller in der Hand bleibt waagerecht, egal wie Arm und Hand stehen, und seine Mitte liegt
/// vor dem Griff.
#[test]
fn teller_bleibt_waagerecht() {
    let mut app = App::new();
    app.add_systems(Update, keep_level);
    let world = app.world_mut();
    let root = world.spawn(Transform::from_xyz(5.0, 1.0, 2.0)).id();
    let arm = Transform::from_xyz(0.2, 1.4, 0.0).with_rotation(Quat::from_rotation_x(0.7));
    let arm = world.spawn((arm, ChildOf(root))).id();
    let hand = Transform::from_xyz(0.0, -0.5, 0.0).with_scale(Vec3::splat(0.5));
    let hand = world.spawn((hand, ChildOf(arm))).id();
    let own = Transform::from_xyz(0.0, 0.0, -0.11);
    let level = KeptLevel {
        grip: Vec3::new(0.0, -0.1, 0.0),
        own,
    };
    let worn = Worn { root, reach: 9.0 };
    let plate = (worn, level, Transform::IDENTITY, ChildOf(hand));
    let plate = world.spawn(plate).id();
    for turn in [0.0, 1.0, -2.3] {
        let world = app.world_mut();
        let mut at = world.get_mut::<Transform>(hand).unwrap();
        at.rotation = Quat::from_euler(EulerRot::XYZ, turn, 0.3, turn / 2.0);
        app.update();
        let of = |e: Entity| app.world().get::<Transform>(e).unwrap().to_matrix();
        let to_figure = of(arm) * of(hand);
        let shown = Transform::from_matrix(to_figure * of(plate));
        near(shown.rotation * Vec3::Y, Vec3::Y);
        near(shown.scale, Vec3::ONE);
        let grip = to_figure.transform_point3(level.grip);
        near(shown.translation, grip + own.translation);
    }
}
