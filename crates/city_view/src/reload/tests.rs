//! Nach dem Laden zeigt die Ansicht dasselbe wie ein frisch gestartetes Programm mit demselben
//! Stand, auch wenn das Fenster davor ein ganz anderes Spiel zeigte.

use super::*;
use crate::act::ActPlugin;
use crate::agents::AgentsPlugin;
use crate::aim::AimPlugin;
use crate::args::{Args, PlayerChoice};
use crate::autopilot::AutopilotPlugin;
use crate::camera::CamPoint;
use crate::carry::{Bag, CarryPlugin, Drop, Palms};
use crate::daylight::DaylightPlugin;
use crate::doors::DoorsPlugin;
use crate::figures::FigureSet;
use crate::figures::show::FiguresPlugin;
use crate::gig_crates::{self, GigCratesPlugin, Stack};
use crate::hands::HandsPlugin;
use crate::lapse::LapsePlugin;
use crate::locks::{Locks, LocksPlugin};
use crate::loose::{LooseItems, LoosePlugin};
use crate::luggage::{LuggagePlugin, Suitcase};
use crate::menu::{Menu, MenuPlugin};
use crate::menu_hud::{self, MenuHudPlugin};
use crate::models::ModelSet;
use crate::player::tests::{frames, tap, view_app_with};
use crate::post::PostPlugin;
use crate::recap::RecapPlugin;
use crate::saves::tests::TempDir;
use crate::session::{Session, SessionPlugin};
use crate::till::TillPlugin;
use crate::tram::{OnStreet, TramPlugin};
use bevy::animation::AnimationPlugin;
use city_content::ScenarioDef;
use city_core::{AgentId, Intent, LapseGoal, SimTime};
use city_save::file::write_atomic;
use city_save::game::{SavedGame, Setup};
use city_sim::object_id;
use std::collections::BTreeMap;
use std::path::Path;

/// Aufruf ohne Optionen, mit den Ständen in `dir`.
pub(crate) fn args(dir: &Path) -> Args {
    Args {
        player: PlayerChoice::Game,
        menu: true,
        saves: Some(dir.to_owned()),
        ..Args::default()
    }
}

/// Das ganze Spiel beim Start, im Menü, ohne zu zeichnen. Figuren sind die der Tests.
pub(crate) fn program(dir: &Path) -> App {
    program_with(&args(dir), FigureSet::default(), |_| {})
}

/// Wie [`program`] mit diesen Parametern; `more` ergänzt die App vor dem ersten Bild.
pub(crate) fn program_with(args: &Args, figures: FigureSet, more: impl FnOnce(&mut App)) -> App {
    let mut app = view_app_with(60.0, false, !args.observe, |app| {
        // `setup` bringt seine eigene Kamera mit.
        let mut cams = app
            .world_mut()
            .query_filtered::<Entity, With<crate::camera::FlyCam>>();
        let old = cams.single(app.world()).unwrap();
        app.world_mut().despawn(old);
        let scenario = crate::read_scenario(args).unwrap();
        let built = crate::build(args, scenario, SimTime::ZERO, |_| ModelSet::default());
        let (content, mut sim, _, models) = built.unwrap();
        let mut clock = Clockwork::new(TimeScale::X1);
        clock.set_scale(&mut sim, TimeScale::X1);
        clock.paused = true;
        app.add_plugins(AnimationPlugin)
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_resource(content)
            .insert_resource(models)
            .insert_resource(figures)
            .insert_resource(Sim(sim))
            .insert_resource(clock)
            .insert_resource(Locks::new(true))
            .insert_resource(crate::Start {
                args: args.clone(),
                cam: CamPoint::looking(Vec3::new(50.0, 60.0, 50.0), Vec3::ZERO),
            })
            .insert_resource(Session::new(args).unwrap())
            .insert_resource(Menu::start())
            .add_plugins((DoorsPlugin, AgentsPlugin, FiguresPlugin, DaylightPlugin))
            .add_plugins((AimPlugin, LocksPlugin, ActPlugin, PostPlugin, LapsePlugin))
            .add_plugins((AutopilotPlugin, TillPlugin, HandsPlugin, GigCratesPlugin))
            .add_plugins(crate::letting::LettingPlugin)
            .add_plugins((RecapPlugin { auto: true }, MenuPlugin, MenuHudPlugin))
            .add_plugins((SessionPlugin, LuggagePlugin, LoosePlugin, TramPlugin))
            .add_plugins(CarryPlugin)
            .add_systems(
                Startup,
                (
                    crate::setup,
                    crate::hud::spawn,
                    crate::furniture::spawn,
                    gig_crates::spawn,
                    menu_hud::spawn,
                )
                    .chain(),
            );
        more(app);
    });
    frames(&mut app, 3);
    app
}

pub(crate) fn sim(app: &App) -> &SimWorld {
    &app.world().resource::<Sim>().0
}

/// Lädt einen Stand wie das Menü, bis die Welt da ist.
pub(crate) fn load(app: &mut App, path: &Path) {
    let mut menu = app.world_mut().resource_mut::<Menu>();
    menu.wish = Some(crate::menu::Wish::Load(path.to_owned()));
    app.update();
    let menu = app.world().resource::<Menu>();
    let why = menu.message.as_ref().map(|m| &m.text);
    assert!(menu.playing.is_some() && menu.page.is_none(), "{why:?}");
}

/// Alles, was die Ansicht aus dem Lauf zeigt oder sich merkt, ohne Nummern von Entities.
fn digest(app: &mut App) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    let world = app.world_mut();
    out.insert("Hash", {
        let sim = &mut world.resource_mut::<Sim>().0;
        format!("{} {:016x}", sim.now(), sim.state_hash())
    });
    macro_rules! res {
        ($($t:ty),*) => {$(
            out.insert(stringify!($t), format!("{:?}", world.resource::<$t>()));
        )*};
    }
    res!(
        CurrentScene,
        Doing,
        Offer,
        Note,
        Aim,
        AimedObject,
        Bag,
        Drop,
        Palms,
        Post,
        Toast,
        Ride,
        Desk,
        Lamps,
        Lit,
        Locks,
        Resting,
        ViewMode,
        OutgoingPose,
        Inspected,
        OnStreet,
        Aside
    );
    let player = world.resource::<Player>();
    let at = (
        player.walk,
        player.prev,
        player.yaw,
        player.pitch,
        player.ready,
    );
    out.insert("Spieler", format!("{at:?} {}", player.carried));
    let clock = world.resource::<Clockwork>();
    let pace = (
        clock.scale,
        clock.paused,
        clock.autopilot(),
        clock.fraction(),
    );
    out.insert("Takt", format!("{pace:?} {:?}", clock.log));
    let doors = world.resource::<Doors>().all.iter();
    let doors: Vec<_> = doors.map(|d| (d.state, d.held_from)).collect();
    out.insert("Türen", format!("{doors:?}"));
    let review = world.resource::<Review>();
    out.insert("Rückblick", format!("{} {}", review.open, review.auto));
    let mut stacks = world.query::<&Stack>();
    let mut stacks: Vec<_> = stacks.iter(world).map(|s| format!("{s:?}")).collect();
    stacks.sort();
    out.insert("Kisten", format!("{stacks:?}"));
    let loose = world.resource::<LooseItems>().digest();
    out.insert("Gegenstände", format!("{loose:?}"));
    out.insert("Koffer", format!("{:?}", suitcases(world)));
    let mut bodies = Vec::new();
    for (agent, e) in &world.resource::<Capsules>().0 {
        let at = world.get::<Transform>(e.capsule);
        let label = world.get::<Visibility>(e.capsule);
        bodies.push(format!("{agent} {at:?} {label:?}"));
    }
    out.insert("Körper", format!("{bodies:?}"));
    out
}

/// Die Koffer im Bild mit Träger und Lage.
fn suitcases(world: &mut World) -> Vec<(AgentId, String)> {
    let mut all = world.query::<(&Suitcase, &Transform, &Visibility)>();
    let all = all.iter(world);
    let mut all: Vec<_> = all
        .map(|(case, at, shown)| (case.agent, format!("{at:?} {shown:?}")))
        .collect();
    all.sort();
    all
}

fn assert_same(what: &str, frame: u32, left: &mut App, right: &mut App) {
    let (left, right) = (digest(left), digest(right));
    for (part, value) in &left {
        assert_eq!(value, &right[part], "{what}, Bild {frame}: {part}");
    }
}

/// Eine Vorlage aus `scenarios/start/`, darin `act`, dann der Stand als Datei.
pub(crate) fn saved(dir: &Path, name: &str, act: impl FnOnce(&mut SimWorld)) -> std::path::PathBuf {
    let args = args(dir);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = root.join(format!("scenarios/start/{name}.ron"));
    let scenario = ScenarioDef::load(scenario).unwrap();
    let built = crate::build(&args, scenario, SimTime::ZERO, |_| ModelSet::default());
    let (_, mut sim, scenario, _) = built.unwrap();
    act(&mut sim);
    let setup = Setup {
        scenario: serde_json::to_value(&scenario).unwrap(),
        nav: "grid".into(),
        name: Some(name.to_owned()),
    };
    let checksum = city_content::content_checksum(crate::content_dir(&args)).unwrap();
    let (header, game) = SavedGame::capture(&mut sim, setup, checksum);
    // Mehrere Lagen teilen sich eine Vorlage.
    let path = dir.join(format!("{name}-{}.kalt", sim.now().ticks()));
    assert!(!path.exists(), "{path:?}");
    write_atomic(&path, |out| game.write(&header, out)).unwrap();
    path
}

fn send(sim: &mut SimWorld, intent: Intent) {
    sim.push_intent(sim.now(), intent).unwrap();
}

fn choose(sim: &mut SimWorld, object: &str, interaction: &str) {
    let intent = Intent::ChooseInteraction {
        object: object_id("mini", object),
        interaction: interaction.into(),
    };
    send(sim, intent);
    sim.run_until(sim.now() + 2, true);
}

/// Ein Stand mitten im Auszug eines Nachbarn (Notiz 0080): kein Agent mehr, aber noch zu sehen.
fn moving_out(dir: &Path) -> std::path::PathBuf {
    saved(dir, "neues_spiel", |sim| {
        let eight = SimTime::at(sim.now().day() + 1, 8, 0);
        let contract = city_sim::contract_id("mini", "a_flat_6");
        assert!(sim.force_eviction_for_test(contract, eight));
        sim.run_until(eight + 2 * SimTime::TICKS_PER_MINUTE, true);
        assert!(!sim.departures().is_empty());
    })
}

/// Schwierige Lagen, je eine als Stand.
fn situations(dir: &Path) -> Vec<(&'static str, std::path::PathBuf)> {
    vec![
        // Er schläft im Zeitraffer, mit einem Wecker auf eine krumme Zeit.
        (
            "Schlaf",
            saved(dir, "neues_spiel", |sim| {
                choose(sim, "a_flat_2_bed", "bed.sleep");
                assert!(sim.player_task().is_some());
                let until = Some(sim.now() + 5 * SimTime::TICKS_PER_HOUR + 1_234);
                send(sim, Intent::SetLapse(Some(LapseGoal { until })));
                send(sim, Intent::SetTimeScale(TimeScale::X120));
                // Kurz: Sonst weckt ihn vorher ein Bedürfnis.
                sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
                assert!(sim.lapse().is_some());
            }),
        ),
        // Unterwegs im Autopilot, mit einem Licht und einer Tür von Hand.
        (
            "Autopilot",
            saved(dir, "tag_5_18_uhr", |sim| {
                let door = |open| Intent::SetDoor {
                    from: "a_flat_2_room".into(),
                    to: "a_stairs_0".into(),
                    open,
                };
                send(sim, door(true));
                let place = "a_flat_2_room".to_owned();
                send(sim, Intent::SwitchLamp { place, on: true });
                sim.run_until(sim.now() + 2, true);
                send(sim, Intent::SetAutopilot(true));
                sim.run_until(sim.now() + 3 * SimTime::TICKS_PER_HOUR, true);
                assert!(sim.autopilot());
            }),
        ),
        // Hinter der Kasse, während jemand bezahlt.
        (
            "Kasse",
            saved(dir, "kasse_uebernehmen", |sim| {
                let end = sim.now() + 6 * SimTime::TICKS_PER_HOUR;
                sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
                let object = sim.world().resource::<city_sim::ObjectIndex>();
                let object = *object
                    .0
                    .keys()
                    .find(|id| **id == object_id("mini", "kiosk_counter_1"))
                    .unwrap();
                let serve = sim.player_options(object).into_iter().find(|o| o.serves);
                let interaction = serve.expect("die Kasse").interaction;
                send(
                    sim,
                    Intent::ChooseInteraction {
                        object,
                        interaction,
                    },
                );
                while sim.player_till().is_none_or(|t| t.customer.is_none()) {
                    assert!(sim.now() < end, "niemand bezahlt");
                    sim.run_until(sim.now() + 10, true);
                }
            }),
        ),
        // Mit unbezahlter Ware im Laden.
        (
            "Ware",
            saved(dir, "bewerbung", |sim| {
                // Ein anderer Kunde kann davorstehen.
                let end = sim.now() + SimTime::TICKS_PER_HOUR;
                while !sim.player_carried().iter().any(|c| c.unpaid) {
                    assert!(sim.now() < end, "{:?}", sim.drain_player_events());
                    choose(sim, "bakery_display_2", "goods.take_breakfast");
                    sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
                }
            }),
        ),
        // Eine Kiste in den Händen, die übrigen auf der Palette.
        (
            "Kiste",
            saved(dir, "kistenjob", |sim| {
                choose(sim, "community_board", "gig.take_crates");
                sim.run_until(sim.now() + 2 * SimTime::TICKS_PER_MINUTE, true);
                let position = city_core::Vec3::new(20.6, 1.65, 11.3);
                let pose = Intent::PlayerPose {
                    position,
                    yaw: 180.0,
                    pitch: -45.0,
                };
                send(sim, pose);
                choose(sim, "kiosk_pallet", "gig.pick_crate");
                sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
                assert!(sim.player_carries_crate());
            }),
        ),
        // Ausgeschlafen: Es gibt einen Rückblick, den er schon kennt.
        (
            "Rückblick",
            saved(dir, "schichtbeginn", |sim| {
                send(sim, Intent::SetAutopilot(true));
                let end = sim.now() + 3 * SimTime::TICKS_PER_DAY;
                while crate::recap::data(sim).is_none() {
                    assert!(sim.now() < end, "kein Rückblick");
                    sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);
                }
                send(sim, Intent::SetAutopilot(false));
                sim.run_until(sim.now() + 2, true);
            }),
        ),
        // Ohne Wohnung, in der Notunterkunft (Notiz 0070).
        (
            "Geräumt",
            saved(dir, "tag_vor_der_raeumung", |sim| {
                sim.run_until(sim.now() + SimTime::TICKS_PER_DAY, true);
                assert!(sim.player().is_some() && sim.player_homeless());
            }),
        ),
        ("Auszug", moving_out(dir)),
        // Die Tram hält gerade, Pendler steigen ein und warten (Notiz 0087).
        (
            "Tram",
            saved(dir, "neues_spiel", |sim| {
                let day = sim.now().day() + 1;
                sim.run_until(SimTime::at(day, 7, 35) + 70, true);
            }),
        ),
        // Viel Post, darunter eine Kündigung.
        ("Post", saved(dir, "tag_vor_der_raeumung", |_| {})),
    ]
}

/// Der Kern: Das frisch gestartete Programm und eines, in dem gerade etwas ganz anderes lief,
/// zeigen nach dem Laden in jedem Bild dasselbe.
#[test]
fn geladen_wie_frisch_gestartet() {
    let dir = TempDir::new("reload");
    let all = situations(&dir.0);
    let mut used = program(&dir.0);
    for (what, path) in &all {
        let mut fresh = program(&dir.0);
        load(&mut fresh, path);
        // `used` steckt noch in der Lage davor und hat dazu einiges offen.
        load(&mut used, path);
        for frame in 0..40 {
            assert_same(what, frame, &mut fresh, &mut used);
            fresh.update();
            used.update();
        }
        frames(&mut used, 200);
        tap(&mut used, KeyCode::KeyP);
        tap(&mut used, KeyCode::KeyR);
        // Die Tasche bleibt offen.
        tap(&mut used, KeyCode::KeyI);
        let mut clock = used.world_mut().resource_mut::<Clockwork>();
        clock.request = Some(TimeScale::X20);
        frames(&mut used, 90);
    }
}

/// Auch als Figur steht nach dem Laden jeder genau einmal da, und von den alten bleibt keine.
#[test]
fn figuren_nach_dem_laden() {
    let dir = TempDir::new("figuren");
    let path = saved(&dir.0, "tag_5_18_uhr", |_| {});
    // Auch Ausgezogene haben eine Figur.
    let moving = moving_out(&dir.0);
    let mut app = program_with(&args(&dir.0), crate::figures::tests::mini_set(), |_| {});
    let mut before = Vec::new();
    for (round, path) in [&path, &path, &moving, &moving, &path].iter().enumerate() {
        load(&mut app, path);
        frames(&mut app, 5);
        let world = app.world_mut();
        let mut all = world.query_filtered::<Entity, With<crate::figures::show::FigureRoot>>();
        let mut drawn: Vec<_> = all.iter(world).collect();
        let mut known: Vec<_> = world.resource::<Figures>().roots().collect();
        drawn.sort();
        known.sort();
        assert!(!drawn.is_empty(), "Runde {round}");
        assert_eq!(drawn, known, "Runde {round}");
        for v in &world.resource::<CurrentScene>().0.agents {
            assert!(world.resource::<Figures>().shows(v.agent), "{}", v.label);
        }
        assert!(drawn.iter().all(|e| !before.contains(e)), "Runde {round}");
        before = drawn;
    }
}

/// Was der Stand sagt, ist auch zu sehen: Pose, Tätigkeit, Wecker, Autopilot, Tür, Licht,
/// Kunde, Nachrichten.
#[test]
fn ansicht_zeigt_den_stand() {
    let dir = TempDir::new("stand");
    let all = situations(&dir.0);
    let mut app = program(&dir.0);
    for (what, path) in &all {
        load(&mut app, path);
        frames(&mut app, 5);
        let world = app.world();
        let clock = world.resource::<Clockwork>();
        assert_eq!(
            (clock.scale, clock.paused),
            (TimeScale::X1, false),
            "{what}"
        );
        assert_eq!(*world.resource::<ViewMode>(), ViewMode::FirstPerson);
        assert!(sim(&app).lapse().is_none(), "1× beendet ihn");
        let toast = &world.resource::<Toast>().text;
        assert!(toast.is_none(), "{what}: alte Post ist nicht neu");
        assert!(!world.resource::<Review>().open);
        let doing = world.resource::<Doing>();
        let own = !sim(&app).autopilot();
        assert_eq!(doing.task, sim(&app).player_task().filter(|_| own));
        assert_eq!(clock.autopilot(), sim(&app).autopilot());
        if *what != "Auszug" {
            assert_eq!(suitcases(app.world_mut()), [], "{what}: alter Koffer");
        }
        let world = app.world();
        let doing = world.resource::<Doing>();
        match *what {
            "Schlaf" => {
                assert!(doing.holds());
                // `R` schlägt denselben Wecker wieder vor.
                let (_, game) = crate::saves::read(path).unwrap();
                let registry = &world.resource::<Content>().registry;
                let old = SimWorld::restore(game.state, registry, None).unwrap().0;
                let until = old.lapse().unwrap().until;
                tap(&mut app, KeyCode::KeyR);
                let panel = &app.world().resource::<Resting>().panel;
                assert_eq!(panel.as_ref().unwrap().until, until);
            }
            "Autopilot" => {
                let plan = world.resource::<Content>().plan().unwrap().1;
                let room = plan.place_id("a_flat_2_room").unwrap();
                assert_eq!(sim(&app).lamp_by_hand(room).is_some(), {
                    let lamps = world.resource::<Lit>();
                    lamps.0.contains(&room) || sim(&app).lamp_by_hand(room) == Some(false)
                });
                for door in &world.resource::<Doors>().all {
                    let o = &door.opening;
                    let open = sim(&app).door_opened_from(o.a, o.b).is_some();
                    assert_eq!(door.held_from.is_some(), open);
                    assert!(
                        !open || door.state.open() == 1.0,
                        "{} | {}",
                        o.a_key,
                        o.b_key
                    );
                }
            }
            "Kasse" => {
                assert!(world.resource::<Desk>().busy());
            }
            "Post" => {
                let unread = world.resource::<Post>().unread_count(sim(&app));
                assert_eq!(unread, sim(&app).player_unread());
                assert!(unread > 0);
            }
            "Ware" => {
                let carried = sim(&app).player_carried();
                assert!(carried.iter().any(|c| c.unpaid), "er steht noch im Laden");
            }
            "Geräumt" => {
                assert!(sim(&app).player_homeless());
                let room = crate::gig_crates::place(sim(&app)).unwrap();
                let content = world.resource::<Content>();
                let foot = world.resource::<Player>().walk.foot.to_array();
                let foot = foot.map(|m| city_graybox::coords::meters_to_mm(f64::from(m)));
                assert_eq!(content.layout.place_at_mm(foot), Some(room));
                let key = content.plan().unwrap().1.place_key(room);
                assert!(
                    !key.unwrap().starts_with("a_flat_2"),
                    "nicht in der alten Wohnung"
                );
            }
            "Kiste" => {
                assert!(sim(&app).player_carries_crate());
                let world = app.world_mut();
                let mut named = world.query::<&Name>();
                let mut hands = named
                    .iter(world)
                    .filter(|n| n.as_str() == "kiste in der hand");
                assert!(hands.next().is_some() && hands.next().is_none());
                let mut stacks = world.query::<&Stack>();
                let pallet = stacks.iter(world).find(|s| s.object == "kiosk_pallet");
                assert_eq!(pallet.unwrap().boxes.len(), 5);
            }
            "Rückblick" => {
                assert!(crate::recap::data(sim(&app)).is_some());
                tap(&mut app, KeyCode::KeyP);
                tap(&mut app, KeyCode::KeyB);
                assert!(app.world().resource::<Review>().open, "`B` zeigt ihn");
            }
            "Auszug" => {
                let world = app.world_mut();
                let scene = &world.resource::<CurrentScene>().0;
                let shown = scene.agents.iter().filter(|v| v.luggage);
                let shown: Vec<_> = shown.map(|v| v.agent).collect();
                assert!(!shown.is_empty());
                let cases = suitcases(world).into_iter().map(|(id, _)| id);
                assert_eq!(cases.collect::<Vec<_>>(), shown);
            }
            "Tram" => {
                let (_, since) = world.resource::<OnStreet>().car.expect("die Tram");
                assert!((70.0..90.0).contains(&since), "{since}");
                let people = world.resource::<CurrentScene>().0.agents.iter();
                let waits = people.filter(|v| v.label.contains("wartet auf die Tram"));
                assert!(waits.count() > 0);
            }
            other => unreachable!("{other}"),
        }
    }
}

/// Jede Ressource und jedes `Local` der Ansicht ist eingeordnet. Schlägt der Test an, gehört
/// der neue Zustand in [`enter`] und in die erste Liste, oder mit Grund in die zweite.
#[test]
fn jede_ressource_ist_eingeordnet() {
    const RENEWED: [&str; 35] = [
        "Aim",
        "AimedObject",
        "Aside",
        "Bag",
        "Capsules",
        "Clockwork",
        "Content",
        "CurrentScene",
        "Desk",
        "Doing",
        "Doors",
        "Drop",
        "FigureLight",
        "Figures",
        "Glide",
        "Inspected",
        "Lamps",
        "Leaving",
        "Lettings",
        "Lit",
        "Locks",
        "LooseItems",
        "Moves",
        "Note",
        "Offer",
        "OutgoingPose",
        "Palms",
        "Player",
        "Post",
        "Resting",
        "Review",
        "Ride",
        "Sim",
        "Toast",
        "ViewMode",
    ];
    // Folgt aus Content, Assets oder Kommandozeile, oder jedes Bild rechnet es neu.
    const KEPT: [(&str, &str); 43] = [
        ("AgentLabelRects", "je Bild"),
        ("CapsuleAssets", "Meshes und Materialien"),
        ("CaptureRequest", "nur Aufnahmen"),
        ("CaptureState", "nur Aufnahmen"),
        (
            "Carrying",
            "gehört zur Wurzel einer Figur; eine neue bekommt ihre Gegenstände neu",
        ),
        ("CrateLook", "Materialien"),
        ("FigureSet", "Assets"),
        (
            "Follow",
            "Kamera des Beobachters; wer fehlt, dem folgt sie nicht",
        ),
        ("Frames", "Content"),
        ("Furniture", "Content"),
        ("FurnitureView", "Schalter der Ansicht"),
        ("GhostLook", "Material der Vorschau"),
        ("GoodsLook", "Meshes und Materialien"),
        ("HudBoxes", "je Bild"),
        ("HudRoot", "Anzeige"),
        ("InspectRules", "Kommandozeile"),
        ("Labels", "Schalter der Ansicht"),
        ("LightMap", "Content; bemalt je Bild"),
        ("LightMode", "Schalter der Ansicht"),
        ("Looks", "Assets"),
        (
            "LuggageLook",
            "Mesh und Material; die Koffer selbst folgen jedes Bild der Szene",
        ),
        ("Menu", "stellt `session::begin` um"),
        ("ModelSet", "Assets"),
        ("Occluders", "folgt den Türen"),
        ("OffscreenTarget", "nur Aufnahmen"),
        ("OnStreet", "je Bild"),
        ("Panels", "Schalter der Ansicht"),
        ("PendingPipelines", "nur Aufnahmen"),
        ("PlayerBody", "Form des Spielers"),
        ("PoseSpent", "Messwert je Bild"),
        ("Rack", "Meshes und Materialien"),
        ("RecentFps", "Bildrate"),
        ("Recorder", "gibt es nicht mit Spielständen"),
        ("Rooms", "Content"),
        ("Session", "stellt `session::begin` um"),
        ("ShownLight", "folgt `LightMode`"),
        ("Sight", "Content"),
        ("Start", "Kommandozeile"),
        ("Switches", "Content"),
        ("TickSpent", "Messwert je Bild"),
        ("Track", "Content"),
        ("ViewCut", "Schalter der Ansicht"),
        (
            "Worn",
            "Content; der Zustand kommt jedes Bild aus der Simulation",
        ),
    ];
    // Zeiger, Kompass, Warmlauf der Schatten, Graphen der Clips: nichts davon kennt den Lauf.
    // `bridge::ticked` merkt sich den Tick und fragt dazu, ob neu geladen ist, `Painted` die
    // Textur, für die es gilt.
    const LOCALS: [&str; 7] = [
        "bridge.rs: Option<SimTime>",
        "compass.rs: Option<f32>",
        "daylight.rs: Painted",
        "daylight.rs: u32",
        "figures/motion.rs: bool",
        "inspect.rs: (Option<Vec2>, f32)",
        "inspect.rs: u32",
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut found, mut locals) = (Vec::new(), Vec::new());
    let mut open = vec![src.clone()];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
                continue;
            }
            let file = path.strip_prefix(&src).unwrap().display().to_string();
            // Die Messung lädt nie, und Tests haben eigene.
            if file.starts_with("measure") || file.ends_with("tests.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let text = text
                .split("#[cfg(test)]\npub(crate) mod tests {")
                .next()
                .unwrap();
            let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
            for part in text.split("#[derive(").skip(1) {
                let (traits, rest) = part.split_once(")]").unwrap();
                if !traits.split(',').any(|t| t.trim() == "Resource") {
                    continue;
                }
                let words = rest.split(|c: char| !c.is_alphanumeric() && c != '_');
                let mut words = words.skip_while(|w| !["struct", "enum"].contains(w));
                found.push(words.nth(1).unwrap().to_owned());
            }
            for part in text.split("Local<").skip(1) {
                let end = part.match_indices('>').map(|(i, _)| i);
                let depth =
                    |i: &usize| part[..*i].matches('<').count() == part[..*i].matches('>').count();
                let end = end.into_iter().find(depth).unwrap();
                locals.push(format!("{file}: {}", &part[..end]));
            }
        }
    }
    found.sort();
    locals.sort();
    let mut known: Vec<_> = RENEWED.iter().chain(KEPT.iter().map(|(n, _)| n)).collect();
    known.sort();
    let found: Vec<_> = found.iter().map(String::as_str).collect();
    let known: Vec<&str> = known.into_iter().copied().collect();
    let missing: Vec<_> = found.iter().filter(|f| !known.contains(f)).collect();
    let gone: Vec<_> = known.iter().filter(|k| !found.contains(k)).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "neu: {missing:?}, weg: {gone:?}"
    );
    assert_eq!(locals, LOCALS);
}
