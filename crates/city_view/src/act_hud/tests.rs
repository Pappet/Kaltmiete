//! Die Knoten der Anzeige im laufenden Spiel, ohne zu zeichnen.

use super::*;
use crate::act::ActPlugin;
use crate::aim::{Aim, AimPlugin, AimedObject, Crosshair};
use crate::args::Args;
use crate::doors::tests::{drawn_app, player_app_with};
use crate::furniture::Furniture;
use crate::hud::{AgentLabel, TEXT_BACKGROUND};
use crate::models::ModelSet;
use crate::player::tests::{frames, key, tap};
use crate::player::{EYE_HEIGHT, Player};
use crate::post::{Post, Toast};
use crate::post_hud::{PostBox, ToastBox, UnreadLine};
use bevy::ecs::system::RunSystemOnce;
use city_content::ScenarioDef;
use city_graybox::Side;
use city_physics::prelude::walk::WalkState;
use city_sim::object_id;
use city_sim::player::{PlayerPhase, PlayerTask};

/// Das Spiel mit Anzeige, der Spieler zu Fuß in seiner Wohnung.
fn acting() -> App {
    let mut app = player_app_with(|app| {
        assert!(app.is_plugin_added::<AimPlugin>());
        app.add_plugins((ActPlugin, ActHudPlugin))
            .add_systems(Startup, spawn.after(aim::spawn));
    });
    tap(&mut app, KeyCode::Tab);
    app
}

/// Stellt ihn vor ein Möbel und sieht es an.
fn look(app: &mut App, object: &str) {
    let furn = &app.world().resource::<Furniture>().0;
    let b = furn.boxes.iter().find(|b| b.object == object).unwrap();
    let vec = |p: city_core::Vec3| Vec3::new(p.x, p.y, p.z);
    let (min, max) = (vec(b.min()), vec(b.max()));
    let out = match b.front {
        Side::North => Vec3::NEG_Z,
        Side::South => Vec3::Z,
        Side::West => Vec3::NEG_X,
        Side::East => Vec3::X,
    };
    let goal = (min + max) / 2.0 + out * (max - min) / 2.0;
    let foot = (goal + out * 0.7).with_y(0.0);
    let dir = goal - foot - Vec3::Y * EYE_HEIGHT;
    let mut player = app.world_mut().resource_mut::<Player>();
    (player.walk, player.prev) = (WalkState::at(foot), foot);
    player.yaw = (-dir.x).atan2(-dir.z).to_degrees();
    player.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
    frames(app, 5);
    // Ohne Spieler nennt das Fadenkreuz nur den Typ.
    if let Some(aimed) = app.world().get_resource::<AimedObject>() {
        let object = object_id("mini", object);
        assert_eq!(aimed.0.map(|a| a.object), Some(object));
    }
}

/// Hinweis unter dem Fadenkreuz mit allen Zeilen; `None`, wenn er verborgen ist.
fn hint(app: &mut App) -> Option<String> {
    let mut hints = app
        .world_mut()
        .query_filtered::<(&Text, &Visibility, &Children), With<AimHint>>();
    let (name, vis, children) = hints.single(app.world()).unwrap();
    let mut text = name.0.clone();
    let mut lines: Vec<_> = children
        .iter()
        .filter_map(|c| {
            let line = app.world().get::<OfferLine>(c)?.0;
            Some((line, app.world().get::<TextSpan>(c)?.0.clone()))
        })
        .collect();
    assert_eq!(lines.len(), OFFER_LINES);
    assert!(lines.is_sorted_by_key(|l| l.0));
    text.extend(lines.drain(..).map(|l| l.1));
    (*vis != Visibility::Hidden).then_some(text)
}

fn text<T: Component>(app: &mut App) -> String {
    let mut found = app.world_mut().query_filtered::<&Text, With<T>>();
    found.single(app.world()).unwrap().0.clone()
}

fn visible<T: Component>(app: &mut App) -> bool {
    let mut found = app.world_mut().query_filtered::<&Visibility, With<T>>();
    *found.single(app.world()).unwrap() != Visibility::Hidden
}

fn node<T: Component>(app: &mut App) -> Node {
    let mut found = app.world_mut().query_filtered::<&Node, With<T>>();
    found.single(app.world()).unwrap().clone()
}

/// Name, dann jede Interaktion für ihn einmal, dann die Tasten. Was nur Personal darf,
/// fehlt, und nach einem Möbel bleibt keine Zeile stehen.
#[test]
fn hinweis_nennt_das_angebot() {
    let mut app = acting();
    look(&mut app, "a_flat_2_bed");
    assert_eq!(
        hint(&mut app).as_deref(),
        Some("Metallbett\n> Schlafen · 7–8 h\nE beginnen")
    );
    look(&mut app, "a_flat_2_stove");
    assert_eq!(
        hint(&mut app).as_deref(),
        Some("Herd\n> Kochen und essen · 15–30 min – keine Zutat dabei")
    );
    look(&mut app, "a_flat_2_fridge");
    let fridge = hint(&mut app).unwrap();
    assert_eq!(
        fridge,
        "Kühlschrank\n  Vorrat einräumen · 20–60 s – nichts zum Einräumen dabei\n\
         > Zutat aus dem Kühlschrank holen · 10–20 s\n\
         \u{20} Essen · 5–12 min – nichts zu essen dabei\nE beginnen · Q nächste"
    );
    let colors = |app: &mut App| {
        let mut spans = app.world_mut().query::<(&OfferLine, &TextColor)>();
        let mut all: Vec<_> = spans.iter(app.world()).map(|(l, c)| (l.0, c.0)).collect();
        all.sort_by_key(|l| l.0);
        all.into_iter().map(|l| l.1).collect::<Vec<_>>()
    };
    assert_eq!(colors(&mut app)[..4], [BLOCKED, PICKED, BLOCKED, FREE]);
    tap(&mut app, KeyCode::KeyQ);
    assert_eq!(colors(&mut app)[..4], [BLOCKED, FREE, BLOCKED_PICKED, FREE]);
    look(&mut app, "a_flat_2_bed");
    assert_eq!(hint(&mut app).unwrap().lines().count(), 3);
    // An der Theke bedient nur Personal; die Bäckerei sucht eine Aushilfe (Notiz 0063).
    look(&mut app, "bakery_counter_1");
    let counter = hint(&mut app).unwrap();
    assert!(
        counter.starts_with("Bäckerei-Theke\n> Bezahlen an der Kasse"),
        "{counter}"
    );
    let offer = counter.lines().nth(2);
    assert!(offer.is_some_and(|l| l.starts_with("  Als Aushilfe bewerben")));
    assert_eq!(counter.lines().count(), 3, "{counter}");
}

/// Von der Wahl bis zum Ende: Fortschritt mit Balken statt des Hinweises, „F bricht ab“
/// nur zu Fuß, danach die Meldung über dem Fadenkreuz.
#[test]
fn fortschritt_und_meldung() {
    let mut app = acting();
    look(&mut app, "a_flat_2_faucet");
    assert!(!visible::<ProgressBox>(&mut app) && !visible::<NoteText>(&mut app));
    key(&mut app, KeyCode::KeyE, true);
    app.update();
    assert_eq!(hint(&mut app), None, "ab dem Tastendruck");
    key(&mut app, KeyCode::KeyE, false);
    frames(&mut app, 3);
    assert!(visible::<ProgressBox>(&mut app));
    assert_eq!(hint(&mut app), None);
    let now = text::<ProgressText>(&mut app);
    assert!(now.contains(" · noch ") && now.ends_with("min"), "{now}");
    let fill = |app: &mut App| match node::<ProgressFill>(app).width {
        Val::Percent(p) => p,
        w => panic!("{w:?}"),
    };
    let before = fill(&mut app);
    frames(&mut app, 60);
    assert!(fill(&mut app) > before + 5.0);
    assert_eq!(node::<ProgressBar>(&mut app).display, Display::Flex);
    assert_eq!(node::<AbortHint>(&mut app).display, Display::Flex);
    tap(&mut app, KeyCode::Tab);
    assert!(visible::<ProgressBox>(&mut app), "auch im Beobachter");
    assert_eq!(node::<AbortHint>(&mut app).display, Display::None);
    tap(&mut app, KeyCode::Tab);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    assert!(!visible::<ProgressBox>(&mut app));
    assert!(visible::<NoteText>(&mut app));
    assert!(text::<NoteText>(&mut app).starts_with("Abgebrochen: "));
    assert!(hint(&mut app).is_some());
    frames(&mut app, 60 * 4);
    assert!(!visible::<NoteText>(&mut app));
}

/// Dass Umsehen den Platz hält, steht nur dort, wo es stimmt: zu Fuß, bei 1× und ohne
/// Pause.
#[test]
fn umsehen_haelt_den_platz() {
    use city_core::TimeScale;
    let mut app = acting();
    let idle_at = app.world().resource::<Sim>().0.now() + 60;
    let queued = PlayerTask {
        object: object_id("mini", "kiosk_counter_1"),
        interaction: "checkout.pay".into(),
        phase: PlayerPhase::Queued { ahead: 0, idle_at },
    };
    app.world_mut().resource_mut::<Doing>().task = Some(queued);
    let mut shown = |mode: ViewMode, scale, paused| {
        app.insert_resource(mode);
        let mut clock = app.world_mut().resource_mut::<Clockwork>();
        (clock.scale, clock.paused) = (scale, paused);
        app.world_mut().run_system_once(show_progress).unwrap();
        let text = text::<ProgressText>(&mut app);
        assert!(text.contains("Platz verfällt in "), "{text}");
        text.ends_with(" – umsehen")
    };
    assert!(shown(ViewMode::FirstPerson, TimeScale::X1, false));
    assert!(!shown(ViewMode::Observer, TimeScale::X1, false));
    assert!(!shown(ViewMode::FirstPerson, TimeScale::X5, false));
    assert!(!shown(ViewMode::FirstPerson, TimeScale::X1, true));
}

/// Während etwas läuft, steht an einer gesperrten Tür kein „Abgeschlossen“: Beides liegt am
/// selben Platz.
#[test]
fn fortschritt_statt_abgeschlossen() {
    use crate::locks::tests::{beside, door};
    let mut app = acting();
    let o = door(&app, "a_stairs_0", "a_flat_1_living");
    let at_door = |app: &mut App| {
        let foot = beside(&o, o.b, 1.2, 0.0);
        let dir = beside(&o, o.b, 0.0, 0.0) + Vec3::Y - foot - Vec3::Y * EYE_HEIGHT;
        let mut player = app.world_mut().resource_mut::<Player>();
        (player.walk, player.prev) = (WalkState::at(foot), foot);
        player.yaw = (-dir.x).atan2(-dir.z).to_degrees();
        player.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
        frames(app, 3);
        assert_eq!(*app.world().resource::<Aim>(), Aim::Locked(o.portal));
    };
    look(&mut app, "a_flat_2_faucet");
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    // In der Pause geht keine Pose hinaus, die Interaktion bleibt.
    tap(&mut app, KeyCode::Space);
    at_door(&mut app);
    assert!(app.world().resource::<Doing>().task.is_some());
    assert!(visible::<ProgressBox>(&mut app));
    assert_eq!(hint(&mut app), None);
    tap(&mut app, KeyCode::Space);
    tap(&mut app, KeyCode::KeyF);
    frames(&mut app, 3);
    at_door(&mut app);
    assert!(!visible::<ProgressBox>(&mut app));
    assert_eq!(hint(&mut app).as_deref(), Some(aim::LOCKED));
}

/// Kasse, Bedürfnisse und Status-Effekte stehen in der Spalte mit der Uhr und sind mit dem
/// Spieler weg.
#[test]
fn spalte_unter_der_uhr() {
    let mut app = acting();
    frames(&mut app, 5);
    let sim = &app.world().resource::<Sim>().0;
    let funds = sim.player_funds().unwrap();
    assert_eq!(text::<PlayerLine>(&mut app), format!("Konto {funds}"));
    let parent = |app: &mut App, entity: Entity| app.world().get::<ChildOf>(entity).unwrap().0;
    let mut clock = app
        .world_mut()
        .query_filtered::<&ChildOf, With<ClockText>>();
    let column = clock.single(app.world()).unwrap().0;
    let mut lines = app
        .world_mut()
        .query_filtered::<Entity, Or<(With<PlayerLine>, With<NeedsBox>, With<StatusLine>)>>();
    let lines: Vec<_> = lines.iter(app.world()).collect();
    assert_eq!(lines.len(), 3);
    for line in lines {
        assert_eq!(parent(&mut app, line), column);
    }
    let shown = |app: &mut App| {
        [
            node::<PlayerLine>(app).display,
            node::<NeedsBox>(app).display,
            node::<StatusLine>(app).display,
        ]
        .map(|d| d != Display::None)
    };
    assert_eq!(shown(&mut app), [true, true, false]);
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    assert!(sim.set_status_for_test(id, "cold", 0.4));
    frames(&mut app, 2);
    assert_eq!(shown(&mut app), [true, true, true]);
    let line = text::<StatusLine>(&mut app);
    assert!(line.starts_with("Erkältung · noch etwa "), "{line}");
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    assert!(sim.despawn_agent(id));
    frames(&mut app, 2);
    assert_eq!(shown(&mut app), [false; 3]);
    assert_eq!(text::<PlayerLine>(&mut app), "");
    assert_eq!(text::<NoteText>(&mut app), act_text::EVICTED);
}

/// Die Anzeigen, die nur mit der Simulation gehen (`bridge::ticked`), stehen in der Pause
/// still, folgen aber einem geladenen Spiel, auch wenn es im selben Tick steht.
#[test]
fn geladenes_spiel_in_der_pause() {
    let mut app = acting();
    app.world_mut().resource_mut::<Clockwork>().paused = true;
    frames(&mut app, 2);
    let (at, before) = (app.world().resource::<Sim>().0.now(), bars(&mut app));
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    // So stünde es im anderen Spiel.
    assert!(sim.set_need_for_test(id, "hunger", 5.0));
    assert!(sim.set_status_for_test(id, "cold", 0.4));
    frames(&mut app, 2);
    assert_eq!(bars(&mut app), before);
    // Wie `reload::enter`.
    let scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    let loaded = crate::stage(&Args::default(), &scenario, |_| ModelSet::default());
    app.insert_resource(loaded.unwrap().0.content);
    app.update();
    assert_eq!(app.world().resource::<Sim>().0.now(), at);
    assert_ne!(bars(&mut app), before);
    assert!(text::<StatusLine>(&mut app).starts_with("Erkältung"));
}

/// Name, Breite des Balkens und die drei Farben jedes Bedürfnisses.
fn bars(app: &mut App) -> Vec<(String, Val, [Color; 3])> {
    let world = app.world_mut();
    let mut names = world.query::<(&NeedName, &Text, &TextColor)>();
    let mut backs = world.query::<(&NeedBar, &BackgroundColor)>();
    let mut fills = world.query::<(&NeedFill, &Node, &BackgroundColor)>();
    let mut all: Vec<_> = names
        .iter(world)
        .map(|(n, text, color)| {
            let back = backs.iter(world).find(|b| b.0.0 == n.0).unwrap().1;
            let (_, node, fill) = fills.iter(world).find(|f| f.0.0 == n.0).unwrap();
            let colors = [color.0, fill.0, back.0];
            (n.0, (text.0.clone(), node.width, colors))
        })
        .collect();
    all.sort_by_key(|b| b.0);
    all.into_iter().map(|b| b.1).collect()
}

/// So oft wurde ein Balken angefasst.
#[derive(Resource, Default)]
struct Touched(usize);

/// Die Balken folgen den Bedürfnissen in Breite und Farbe und werden nur bei einem neuen
/// ganzen Prozent angefasst.
#[test]
fn balken_folgen_den_beduerfnissen() {
    let mut app = acting();
    app.init_resource::<Touched>().add_systems(
        Last,
        |fills: Query<Ref<Node>, With<NeedFill>>, mut touched: ResMut<Touched>| {
            touched.0 += fills.iter().filter(|n| n.is_changed()).count();
        },
    );
    frames(&mut app, 5);
    let mut levels = std::collections::BTreeSet::new();
    let mut last = bars(&mut app);
    let mut steps = 0;
    app.world_mut().resource_mut::<Touched>().0 = 0;
    tap(&mut app, KeyCode::Digit4);
    for _ in 0..60 * 60 {
        app.update();
        let now = bars(&mut app);
        steps += now.iter().zip(&last).filter(|(a, b)| a.1 != b.1).count();
        let world = app.world();
        let sim = &world.resource::<Sim>().0;
        let needs = sim.player_needs().unwrap();
        let rows = act_text::need_rows(&needs, sim, &world.resource::<Content>().registry);
        assert_eq!(rows.len(), NEEDS.len());
        for (bar, row) in now.iter().zip(rows) {
            let want = match row.level {
                NeedLevel::Fine => [FREE, FREE, BAR_BACK],
                NeedLevel::Low => [FREE, NOTICE, BAR_BACK],
                NeedLevel::Critical => [ALARM, ALARM, BAR_BACK_ALARM],
            };
            levels.insert(row.level);
            assert_eq!(*bar, (row.label(), percent(row.fill()), want));
        }
        last = now;
    }
    assert_eq!(levels.len(), 3, "alle Stufen gesehen: {levels:?}");
    let touched = app.world().resource::<Touched>().0;
    assert!(steps > 50, "{steps}");
    // Der eine Schritt Spielraum: `tap` rechnet zwei Bilder vor dem ersten Vergleich.
    assert!(touched <= steps + 5, "{touched} statt {steps}");
}

/// Erschöpfung steht da, bis genug Schlaf beisammen ist.
#[test]
fn erschoepfung_endet_mit_schlaf() {
    let mut app = acting();
    let sim = &mut app.world_mut().resource_mut::<Sim>().0;
    let id = sim.player().unwrap();
    assert!(sim.set_status_for_test(id, "exhaustion", 1.0));
    look(&mut app, "a_flat_2_bed");
    assert_eq!(
        text::<StatusLine>(&mut app),
        "Erschöpfung · noch 6 h Schlaf"
    );
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    let later = |app: &mut App, minutes: u64| {
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let until = sim.now() + minutes * city_core::SimTime::TICKS_PER_MINUTE;
        sim.run_until(until, true);
        frames(app, 2);
        text::<StatusLine>(app)
    };
    assert_eq!(later(&mut app, 210), "Erschöpfung · noch 3 h Schlaf");
    assert_eq!(later(&mut app, 180), "");
    assert_eq!(node::<StatusLine>(&mut app).display, Display::None);
}

/// Kästen sind die sichtbaren Knoten mit [`HudBox`], in logischen Pixeln. Beschriftungen haben
/// denselben Hintergrund und zählen nicht, sonst verbärgen sie sich selbst.
#[test]
fn kaesten_fuer_die_schilder() {
    let mut world = World::new();
    world.init_resource::<HudBoxes>();
    let node = |visible| {
        (
            ComputedNode {
                size: Vec2::new(200.0, 80.0),
                inverse_scale_factor: 0.5,
                ..ComputedNode::DEFAULT
            },
            UiGlobalTransform::from(bevy::math::Affine2::from_translation(Vec2::new(
                300.0, 100.0,
            ))),
            visible,
            BackgroundColor(TEXT_BACKGROUND),
        )
    };
    let on = InheritedVisibility::VISIBLE;
    world.spawn((node(on), HudBox));
    world.spawn((node(InheritedVisibility::HIDDEN), HudBox));
    world.spawn((node(on), AgentLabel));
    world.spawn((
        ComputedNode::DEFAULT,
        UiGlobalTransform::default(),
        on,
        hud::text_box(),
    ));
    for _ in 0..2 {
        world.run_system_cached(collect_boxes).unwrap();
        let want = Rect::new(100.0, 30.0, 200.0, 70.0);
        assert_eq!(world.resource::<HudBoxes>().0, [want]);
    }
}

/// Fortschritt und Meldung hängen an der Bildmitte, der eine darunter, die andere darüber. Mit
/// diesen Werten rechnet [`mitte_bleibt_frei`].
#[test]
fn an_der_bildmitte_verankert() {
    fn row<T: Component>(app: &mut App) -> Node {
        let mut found = app.world_mut().query_filtered::<&ChildOf, With<T>>();
        let row = found.single(app.world()).unwrap().0;
        app.world().get::<Node>(row).unwrap().clone()
    }
    let mut app = acting();
    let progress = row::<ProgressBox>(&mut app);
    let note = row::<NoteText>(&mut app);
    for node in [&progress, &note] {
        assert_eq!(node.position_type, PositionType::Absolute);
    }
    assert_eq!((progress.top, progress.bottom), (percent(50), auto()));
    assert_eq!(progress.margin, UiRect::top(px(HINT_GAP)));
    assert_eq!((note.top, note.bottom), (auto(), percent(50)));
    assert_eq!(note.margin, UiRect::bottom(px(NOTE_GAP)));
}

/// Rechnung zur Aufteilung, bei geschlossener Tastenliste: Über und unter dem Fadenkreuz
/// bleibt Platz, und die Spalten oben berühren die Felder der Mitte nicht.
#[test]
fn mitte_bleibt_frei() {
    let line = |size: f32| 1.2 * size;
    for height in [530.0, 540.0, 720.0, 900.0] {
        let middle = height / 2.0;
        // Zwei Zeilen Text, Balken und Taste; Angebot mit Namen und allen Zeilen.
        let progress = 2.0 * line(TEXT_SIZE) + BAR.y + line(LABEL_SIZE) + 2.0 * 3.0 + 8.0;
        let offer = line(TEXT_SIZE) + OFFER_LINES as f32 * line(LABEL_SIZE) + 8.0;
        // Das Fadenkreuz reicht 4 Pixel weit.
        const { assert!(HINT_GAP > 4.0) };
        let below = middle + HINT_GAP + progress.max(offer);
        // Unten rechts steht der Bewohner im Blick.
        assert!(below < height - 100.0, "{height}: {below}");
        // Hinweis unter dem Kompass in zwei Zeilen, Meldung in drei.
        let hint = hud::TOP_COLUMN + 2.0 * line(TEXT_SIZE) + 8.0;
        let note = middle - NOTE_GAP - 3.0 * line(TEXT_SIZE) - 8.0;
        assert!(hint < note, "{height}: {hint} und {note}");
    }
}

/// Ohne Spieler bleibt es beim Namen, und in Aufnahmen entsteht nicht einmal das
/// Fadenkreuz. Eine Aufnahme mit Spieler hat alle Knoten.
#[test]
fn ohne_spieler_nur_der_name() {
    let mut app = drawn_app();
    // Schon die Ressource änderte in Aufnahmen einzelne Pixel.
    assert!(!app.world().contains_resource::<AimedObject>());
    assert!(!app.world().contains_resource::<Post>() && !app.world().contains_resource::<Toast>());
    tap(&mut app, KeyCode::Tab);
    look(&mut app, "a_flat_2_stove");
    assert_eq!(*app.world().resource::<Aim>(), Aim::Object("stove".into()));
    assert_eq!(text::<AimHint>(&mut app), "Herd");
    let mut spans = app.world_mut().query::<&OfferLine>();
    assert_eq!(spans.iter(app.world()).count(), 0);
    let mut post = app
        .world_mut()
        .query_filtered::<(), Or<(With<PostBox>, With<UnreadLine>, With<ToastBox>)>>();
    assert_eq!(post.iter(app.world()).count(), 0);

    let dots = |app: &mut App| {
        let mut dots = app.world_mut().query::<&Crosshair>();
        dots.iter(app.world()).count()
    };
    assert_eq!(dots(&mut app), 1);
    app.world_mut().resource_mut::<Clockwork>().held = true;
    app.world_mut().run_system_once(aim::spawn).unwrap();
    assert_eq!(dots(&mut app), 1, "Aufnahme ohne Spieler");
    assert!(!app.world().contains_resource::<HudBoxes>());
    let columns = |app: &mut App| {
        let mut columns = app.world_mut().query::<&hud::TopColumn>();
        columns.iter(app.world()).count()
    };
    assert_eq!(columns(&mut app), 1, "im Spiel");
    app.world_mut().run_system_once(hud::spawn).unwrap();
    assert_eq!(columns(&mut app), 1, "Aufnahme ohne Spieler");

    let mut held = player_app_with(|app| {
        app.world_mut().resource_mut::<Clockwork>().held = true;
        app.add_plugins((ActPlugin, ActHudPlugin))
            .add_systems(Startup, spawn.after(aim::spawn));
    });
    assert_eq!(dots(&mut held), 1, "Aufnahme mit Spieler");
    let mut boxes = held.world_mut().query::<&ProgressBox>();
    assert_eq!(boxes.iter(held.world()).count(), 1);
    // Der Platz unter dem Kompass ist da, der Pausenhinweis fehlt.
    let mut columns = held
        .world_mut()
        .query_filtered::<Option<&Children>, With<hud::TopColumn>>();
    assert!(columns.single(held.world()).unwrap().is_none());
}

/// Am kaputten Heizkörper seiner Wohnung steht, was zu tun ist, bis er gemeldet ist. Am heilen
/// und an einem fremden steht nur der Name.
#[test]
fn kaputtes_sagt_es_am_fadenkreuz() {
    let mut app = acting();
    look(&mut app, "a_flat_2_radiator");
    assert_eq!(hint(&mut app).as_deref(), Some("Heizkörper"));
    let radiator = object_id("mini", "a_flat_2_radiator");
    let sim = |app: &mut App, act: &dyn Fn(&mut city_sim::SimWorld)| {
        act(&mut app.world_mut().resource_mut::<Sim>().0);
        frames(app, 20);
    };
    sim(&mut app, &|sim| {
        assert!(sim.fail_object_for_test(radiator));
    });
    look(&mut app, "a_flat_2_radiator");
    let hinted = hint(&mut app).unwrap();
    assert!(
        hinted.starts_with("Heizkörper · kaputt · P melden"),
        "{hinted}"
    );
    sim(&mut app, &|sim| {
        let now = sim.now();
        let report = city_core::Intent::ReportDefect { object: radiator };
        sim.push_intent(now, report).unwrap();
    });
    look(&mut app, "a_flat_2_radiator");
    let hinted = hint(&mut app).unwrap();
    assert!(
        hinted.starts_with("Heizkörper · kaputt, gemeldet"),
        "{hinted}"
    );
}

/// Vor dem geschlossenen Kiosk steht, wann er öffnet.
#[test]
fn geschlossener_laden_nennt_die_oeffnung() {
    use crate::locks::tests::{beside, door};
    let mut app = acting();
    let o = door(&app, "sidewalk_d", "kiosk_shop");
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    let street = plan.place_id("sidewalk_d").unwrap();
    let foot = beside(&o, street, 1.0, 0.0);
    let dir = beside(&o, street, 0.0, 0.0) - foot;
    let mut player = app.world_mut().resource_mut::<Player>();
    (player.walk, player.prev) = (WalkState::at(foot), foot);
    (player.yaw, player.pitch) = ((-dir.x).atan2(-dir.z).to_degrees(), 0.0);
    frames(&mut app, 5);
    assert_eq!(*app.world().resource::<Aim>(), Aim::Locked(o.portal));
    let sign = hint(&mut app).unwrap();
    assert!(
        sign.starts_with("Öffnet ") && sign.ends_with("08:00"),
        "{sign}"
    );
}
