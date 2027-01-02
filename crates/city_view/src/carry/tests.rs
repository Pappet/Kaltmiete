//! Aufheben, Tragen und Ablegen mit den Tasten des Spiels, ohne Fenster.

use super::*;
use crate::act_text::BagPage;
use crate::loose::tests::{assert_shows_the_sim, place, played, put};
use crate::player::tests::{frames, key, tap};
use crate::reload::tests::sim;
use crate::saves::tests::TempDir;
use city_core::TimeScale;
use city_physics::prelude::walk::WalkState;

const HOME: &str = "a_flat_2_room";

/// Stellt ihn 0,8 m südlich von `goal` auf den Boden und lässt ihn dorthin sehen.
fn look(app: &mut App, goal: Vec3) {
    let foot = goal.with_y((goal.y / 3.0).floor() * 3.0) + Vec3::Z * 0.8;
    let dir = goal - foot - Vec3::Y * EYE_HEIGHT;
    let mut player = app.world_mut().resource_mut::<Player>();
    (player.walk, player.prev) = (WalkState::at(foot), foot);
    player.yaw = (-dir.x).atan2(-dir.z).to_degrees();
    player.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
    frames(app, 3);
}

/// Wo ein Gegenstand lose liegt.
fn lies(app: &App, item: ItemId) -> Option<(PlaceId, LoosePose)> {
    match sim(app).world().resource::<Items>().get(item)?.location {
        ItemLocation::Loose { room, pose, .. } => Some((room, pose)),
        _ => None,
    }
}

fn spot(app: &App, item: ItemId) -> Vec3 {
    loose::stand(lies(app, item).unwrap().1, 0).translation
}

/// Legt etwas hin, sieht es an und hebt es mit `E` auf.
fn take(app: &mut App, good: &str, key: &str) -> ItemId {
    let item = put(app, good, key);
    app.update();
    look(app, spot(app, item) + Vec3::Y * 0.05);
    let offer = app.world().resource::<Offer>();
    let row = offer.row().expect("kein Angebot");
    assert_eq!((row.id.as_str(), &row.blocked), (PICK_UP, &None));
    tap(app, KeyCode::KeyE);
    frames(app, 3);
    assert!(slot(app, item).is_some(), "{}", note(app));
    item
}

fn slot(app: &App, item: ItemId) -> Option<CarrySlot> {
    let all = carried(sim(app));
    all.iter().find(|h| h.id == item).map(|h| h.slot)
}

fn note(app: &App) -> String {
    app.world().resource::<Note>().text.clone()
}

fn rows(app: &App) -> Vec<(String, Option<String>)> {
    let rows = app.world().resource::<Offer>().rows.iter();
    rows.map(|r| (r.name.clone(), r.blocked.clone())).collect()
}

fn names(app: &App) -> Vec<String> {
    rows(app).into_iter().map(|(name, _)| name).collect()
}

fn pick(app: &mut App, id: &str) {
    for _ in 0..6 {
        if app
            .world()
            .resource::<Offer>()
            .row()
            .is_some_and(|r| r.id == id)
        {
            return;
        }
        tap(app, KeyCode::KeyQ);
    }
    panic!("{id} fehlt in {:?}", rows(app));
}

fn ghosts(app: &mut App) -> Vec<LoosePose> {
    let world = app.world_mut();
    world
        .query::<&Ghost>()
        .iter(world)
        .map(|g| g.pose)
        .collect()
}

fn in_hand(app: &mut App) -> Vec<(ItemId, Vec3)> {
    let world = app.world_mut();
    let mut all = world.query::<(&InHand, &Transform)>();
    all.iter(world)
        .map(|(h, at)| (h.held.id, at.translation))
        .collect()
}

/// Wo der Gegenstand gerade gezeichnet wird.
fn drawn(app: &mut App, item: ItemId) -> Vec3 {
    let world = app.world_mut();
    let mut all = world.query::<(&Name, &Transform)>();
    let name = format!("lose {item}");
    let mut found = all.iter(world).filter(|(n, _)| n.as_str() == name);
    found.next().expect("nicht im Bild").1.translation
}

/// Er legt dort ab, wohin er sieht, aber nie weiter als 1,6 m und nie hinter eine Wand.
#[test]
fn ablegen_wohin_er_sieht() {
    let foot = Vec3::new(4.0, 3.0, 5.0);
    let eye = foot + Vec3::Y * EYE_HEIGHT;
    let to = |away: f32, hit: Option<f32>| {
        let dir = Dir3::new(foot + Vec3::NEG_Z * away - eye).unwrap();
        let spot = floor_spot(foot, dir, hit.map(|h| foot + Vec3::new(0.0, 1.0, -h)));
        assert!((spot.y - foot.y).abs() < 1e-5 && (spot.x - foot.x).abs() < 1e-5);
        foot.z - spot.z
    };
    for (away, hit, want) in [
        (1.0, None, 1.0),
        (5.0, None, DROP_FAR),
        (1.0, Some(0.6), 0.6),
        (0.1, None, DROP_NEAR),
    ] {
        assert!((to(away, hit) - want).abs() < 1e-3, "{away} {hit:?}");
    }
    // Geradeaus und nach oben gibt es keinen Boden.
    let up = floor_spot(foot, Dir3::new(Vec3::new(1.0, 0.5, 0.0)).unwrap(), None);
    assert!((up - foot - Vec3::X * DROP_FAR).length() < 1e-4);
}

/// Was nacheinander an dieselbe Stelle kommt, steht nebeneinander.
#[test]
fn nichts_steht_ineinander() {
    let want = Vec3::new(1.0, 0.0, 1.0);
    let mut lying: Vec<(Vec3, f32)> = Vec::new();
    for _ in 0..12 {
        let at = beside(want, 0.05, &lying);
        assert!(lying.iter().all(|(l, _)| l.distance(at) >= 0.13), "{at}");
        assert!(at.distance(want) < 0.6);
        lying.push((at, 0.05));
    }
    // Ein Werkzeugkasten braucht mehr Platz als eine Flasche.
    let at = beside(want, 0.21, &[(want, 0.05)]);
    assert!((0.29..0.45).contains(&at.distance(want)), "{at}");
}

/// Aufheben mit `E`, ablegen mit `V`: Die Vorschau steht genau da, wo er danach liegt. Im
/// Bild fällt er dorthin und ist nach höchstens einer Sekunde da.
#[test]
fn aufheben_und_mit_vorschau_ablegen() {
    let dir = TempDir::new("tragen");
    let mut app = played(&dir);
    let bottle = take(&mut app, "beer_empty", HOME);
    assert_eq!(slot(&app, bottle), Some(CarrySlot::Bag));
    assert_eq!(in_hand(&mut app), [], "in der Tasche sieht man sie nicht");
    assert_eq!(ghosts(&mut app), []);
    key(&mut app, KeyCode::KeyV, true);
    frames(&mut app, 5);
    let [pose] = ghosts(&mut app)[..] else {
        panic!("keine Vorschau: {:?}", ghosts(&mut app));
    };
    assert!(lies(&app, bottle).is_none(), "erst beim Loslassen");
    key(&mut app, KeyCode::KeyV, false);
    let mut path = Vec::new();
    for _ in 0..60 {
        app.update();
        if lies(&app, bottle).is_some() {
            path.push(drawn(&mut app, bottle));
        }
    }
    assert_eq!(lies(&app, bottle), Some((place(&app, HOME), pose)));
    assert_eq!(ghosts(&mut app), []);
    let goal = spot(&app, bottle);
    assert!(path[0].y > goal.y + 0.5, "beginnt in der Hand: {}", path[0]);
    assert!(path.windows(2).all(|w| w[1].y <= w[0].y + 1e-5), "{path:?}");
    assert_eq!(*path.last().unwrap(), goal);
    assert_shows_the_sim(&mut app, "nach dem Ablegen");
}

/// Großes hält er vor der Kamera: den Werkzeugkasten in einer Hand, den Bierkasten in beiden,
/// mittig. Mit vollen Händen sagt der Hinweis, warum es nicht geht, und `E` sagt es auch.
#[test]
fn haende_vor_der_kamera() {
    let dir = TempDir::new("haende");
    let mut app = played(&dir);
    let tools = take(&mut app, "tools", HOME);
    let held = in_hand(&mut app);
    assert!(
        held.len() == 1 && held[0].0 == tools && held[0].1.x > 0.2,
        "{held:?}"
    );
    let crate_ = put(&mut app, "beer_crate_empty", HOME);
    app.update();
    let at = spot(&app, crate_) + Vec3::Y * 0.1;
    look(&mut app, at);
    let full = Some("Hände und Tasche voll".to_owned());
    assert_eq!(rows(&app), [("Aufheben".to_owned(), full)]);
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(note(&app), "Geht nicht: Hände und Tasche voll");
    // Zur Seite, sonst landet er auf dem Bierkasten.
    look(&mut app, at + Vec3::X * 0.5);
    tap(&mut app, KeyCode::KeyV);
    frames(&mut app, 30);
    assert!(lies(&app, tools).is_some(), "{}", note(&app));
    assert_eq!(in_hand(&mut app), []);
    look(&mut app, at);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    assert_eq!(
        slot(&app, crate_),
        Some(CarrySlot::BothHands),
        "{}",
        note(&app)
    );
    let held = in_hand(&mut app);
    assert!(held.len() == 1 && held[0].1.x == 0.0, "{held:?}");
    tap(&mut app, KeyCode::Tab);
    assert_eq!(in_hand(&mut app), [], "im Beobachter nicht");
}

/// In der offenen Tasche wählt `C` den Gegenstand und `Q` die Zeile, `E` tut es: umlagern,
/// trinken, wegwerfen.
#[test]
fn tasche_mit_allen_griffen() {
    let dir = TempDir::new("tasche");
    let mut app = played(&dir);
    let beer = take(&mut app, "beer", HOME);
    let can = take(&mut app, "lemonade_empty", HOME);
    tap(&mut app, KeyCode::KeyI);
    frames(&mut app, 2);
    let all = ["Ablegen", "In die Hand nehmen", "Trinken", "Wegwerfen"];
    assert_eq!(names(&app), all);
    assert_eq!(ghosts(&mut app).len(), 1, "gewählt ist Ablegen");
    tap(&mut app, KeyCode::KeyC);
    frames(&mut app, 2);
    assert_eq!(
        names(&app),
        [all[0], all[1], all[3]],
        "Leergut trinkt niemand"
    );
    pick(&mut app, STOW);
    assert_eq!(ghosts(&mut app), []);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    assert_eq!(slot(&app, can), Some(CarrySlot::RightHand));
    assert_eq!(in_hand(&mut app).len(), 1);
    assert_eq!(names(&app)[1], "In die Tasche stecken");
    pick(&mut app, DISCARD);
    let [pose] = ghosts(&mut app)[..] else {
        panic!("keine Vorschau");
    };
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    assert_eq!(lies(&app, can).map(|(_, pose)| pose), Some(pose));
    let owner = |app: &App, id| {
        let items = sim(app).world().resource::<Items>();
        items.get(id).unwrap().owner.clone()
    };
    assert_eq!(owner(&app, can), None);
    pick(&mut app, CONSUME);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    let task = sim(&app).player_task().expect("trinkt");
    assert_eq!(task.interaction, CONSUME);
    assert!(app.world().resource::<Doing>().holds());
    assert!(slot(&app, beer).is_some());
    assert_eq!(ghosts(&mut app), [], "währenddessen legt er nichts ab");
}

/// Am Mülleimer kommt eine Zeile für den gewählten Gegenstand dazu.
#[test]
fn einlegen_in_den_muelleimer() {
    let dir = TempDir::new("einlegen");
    let mut app = played(&dir);
    let can = take(&mut app, "lemonade_empty", "sidewalk_a");
    let bin = Vec3::new(14.0, 0.6, 0.5);
    look(&mut app, bin);
    let rows = names(&app);
    assert_eq!(
        rows.last().unwrap(),
        "Leere Limodose hineinlegen",
        "{rows:?}"
    );
    pick(&mut app, PUT_INTO);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    assert_eq!(slot(&app, can), None, "{}", note(&app));
    assert!(lies(&app, can).is_none(), "nicht auf dem Boden");
    assert!(!names(&app).iter().any(|n| n.ends_with("hineinlegen")));
}

/// Auch bei höherem Tempo greift er zu, und das Bild zeigt danach dasselbe wie die
/// Simulation. Der Autopilot schließt die Tasche.
#[test]
fn bei_jedem_tempo_und_mit_autopilot() {
    let dir = TempDir::new("tempo");
    let mut app = played(&dir);
    let bottle = take(&mut app, "beer_empty", HOME);
    for scale in [TimeScale::X5, TimeScale::X20, TimeScale::X120] {
        app.world_mut().resource_mut::<Clockwork>().request = Some(scale);
        frames(&mut app, 2);
        tap(&mut app, KeyCode::KeyV);
        let mut last = f32::MAX;
        for _ in 0..40 {
            app.update();
            let y = drawn(&mut app, bottle).y;
            assert!(y <= last + 1e-5, "{scale:?}: hüpft");
            last = y;
        }
        assert_eq!(drawn(&mut app, bottle), spot(&app, bottle), "{scale:?}");
        let at = spot(&app, bottle) + Vec3::Y * 0.05;
        look(&mut app, at);
        tap(&mut app, KeyCode::KeyE);
        frames(&mut app, 3);
        assert!(slot(&app, bottle).is_some(), "{scale:?}: {}", note(&app));
    }
    tap(&mut app, KeyCode::KeyI);
    assert!(app.world().resource::<Bag>().open);
    tap(&mut app, KeyCode::KeyO);
    frames(&mut app, 2);
    assert!(!app.world().resource::<Bag>().open);
    assert_eq!(ghosts(&mut app), []);
}

/// Die Liste nennt Platz, Hand, Pfand und Unbezahltes, und der Gewählte fehlt nie.
#[test]
fn liste_der_tasche() {
    let registry = crate::walk_tests::registry();
    let held = |id: u32, good: &str, slot| Held {
        id: ItemId(id),
        good: good.into(),
        qty: 1,
        slot,
        unpaid: good == "beer",
    };
    let all = [
        held(1, "tools", CarrySlot::RightHand),
        held(2, "beer", CarrySlot::Bag),
        held(3, "water_empty", CarrySlot::Bag),
    ];
    let page = act_text::bag(&all, Some(ItemId(2)), 6, 10, &registry);
    let want = BagPage {
        title: "Tasche · Platz 3 von 6".into(),
        rows: vec![
            ("  Werkzeug · rechte Hand".into(), false),
            ("> Bier · 0,08 € Pfand · unbezahlt".into(), true),
            ("  Leere Wasserflasche · 0,25 € Pfand".into(), false),
        ],
        keys: "C nächster · V ablegen · I schließt",
    };
    assert_eq!(page, want);
    let many: Vec<_> = (0..12)
        .map(|i| held(i, "beer_empty", CarrySlot::Bag))
        .collect();
    let page = act_text::bag(&many, Some(ItemId(11)), 6, 10, &registry);
    assert_eq!(page.rows.len(), 10);
    assert_eq!(page.rows.iter().filter(|(_, picked)| *picked).count(), 1);
    assert_eq!(page.rows[9].0, "  und 3 weitere");
    assert_eq!(
        act_text::bag(&[], None, 6, 10, &registry).keys,
        "leer · I schließt"
    );
}

/// Ein Glas vom Tresen hält er vor sich, ohne dass die Simulation davon weiß: nur eins, und nur mit
/// einer freien Hand.
#[test]
fn glas_vom_tresen_in_der_hand() {
    let registry = crate::walk_tests::registry();
    let held = |id: u32, good: &str, slot: CarrySlot| Held {
        id: ItemId(id),
        good: good.into(),
        qty: 2,
        slot,
        unpaid: false,
    };
    let shown = |all: &[Held]| {
        let found = serving(all, &registry)?;
        Some((found.id.0, found.qty, found.slot))
    };
    let (beer, meal) = (
        held(1, "pub_beer", CarrySlot::Bag),
        held(2, "pub_meal", CarrySlot::Bag),
    );
    let tools = held(3, "tools", CarrySlot::RightHand);
    let crate_ = held(4, "beer_crate_empty", CarrySlot::BothHands);
    let snack = held(5, "snack", CarrySlot::Bag);
    assert_eq!(shown(&[snack.clone()]), None);
    let both = [snack, beer.clone(), meal];
    assert_eq!(shown(&both), Some((1, 1, CarrySlot::RightHand)));
    let busy = [beer.clone(), tools];
    assert_eq!(shown(&busy), Some((1, 1, CarrySlot::LeftHand)));
    assert_eq!(shown(&[beer, crate_]), None);
}
