//! Der Spieler-Agent im Mini-Viertel (Notiz 0050): Szenario, Determinismus, Ort
//! aus der Pose mit und ohne Navigation.

use city_content::{ObjectOverride, PlayerStartDef, Registry, ScenarioDef};
use city_core::geom::mm_to_world;
use city_core::{Intent, ItemAction, Money, SimTime, Vec3};
use city_headless::replay::replay;
use city_headless::{NavMode, RunConfig, build_world, run};
use city_nav::geometry::NavPlace;
use city_nav::motion::place_at;
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayWriter};
use city_sim::goods::{ItemLocation, Items};
use city_sim::player::PlayerEventKind;
use city_sim::population::object_id;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, ContractStatus, EndCause, Households, InteractionError, Location, PlaceIndex,
    SimWorld,
};
use std::path::{Path, PathBuf};

const EYE_MM: i32 = 1_650;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registry() -> Registry {
    Registry::load_dir(root().join("content")).unwrap()
}

fn scenario() -> ScenarioDef {
    ScenarioDef::load(root().join("scenarios/spieler_8_tage.ron")).unwrap()
}

/// Mini-Viertel mit Spieler ohne Erwartungen.
fn world(registry: &Registry, nav: NavMode, player: bool) -> SimWorld {
    let scenario = ScenarioDef {
        player: player.then(PlayerStartDef::default),
        ..ScenarioDef::ad_hoc("mini", 1, 1)
    };
    let config = RunConfig {
        nav,
        ..RunConfig::from_scenario(&scenario)
    };
    build_world(&config, registry).unwrap().0
}

fn pose(position: Vec3) -> Intent {
    Intent::PlayerPose {
        position,
        yaw: 0.0,
        pitch: 0.0,
    }
}

fn nav_places(registry: &Registry) -> Vec<NavPlace> {
    city_graybox::registry_nav_geometry(registry, "mini")
        .unwrap()
        .places
}

/// Augen in der Mitte eines Orts.
fn eye_in(place: &NavPlace) -> Vec3 {
    let [x0, z0, x1, z1] = place.rect_mm;
    mm_to_world([(x0 + x1) / 2, place.floor_mm + EYE_MM, (z0 + z1) / 2])
}

/// Das Szenario erfüllt seine Erwartungen, und zwei Läufe sind gleich. Der Spieler
/// zählt nicht als Bewohner: Mit seinen leeren Bedürfnissen wären die kritischen
/// Bedürfnisse sonst verletzt.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn szenario_spieler() {
    let mut registry = registry();
    let scenario = scenario();
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let report = run(&config, &registry).unwrap();
    assert!(report.violations.is_empty(), "{:?}", report.violations);
    assert_eq!(report, run(&config, &registry).unwrap());
    let without = RunConfig {
        player: None,
        ..config
    };
    let other = run(&without, &registry).unwrap();
    assert_ne!(report.days[0].hash, other.days[0].hash);
    // Den Bewohnern ist er egal, und in ihren Kennzahlen kommt er nicht vor. In der
    // Geldmenge schon: bis zum Zahltag 250 € Startgeld und 213 € Kaution, danach
    // auch 150 € Sozialleistung, von denen 17,75 € Nebenkosten an den Versorger
    // gehen. Die Kaltmiete bleibt beim Vermieter im Viertel.
    for (with, without) in report.days.iter().zip(&other.days) {
        assert_eq!(with.min_needs, without.min_needs);
        assert_eq!(with.money.household_min, without.money.household_min);
        assert_eq!(with.money.household_median, without.money.household_median);
        assert_eq!(
            with.household.benefit_recipients,
            without.household.benefit_recipients
        );
    }
    let more = |day: usize| report.days[day].money.total - other.days[day].money.total;
    assert_eq!([more(6), more(7)], [46_300, 59_525].map(Money));
}

/// Vier Wochen in einer kalten Wohnung bei gedeckter Kasse: Die KI kündigt nicht für
/// ihn, sein Vertrag hat keinen Zufriedenheitswert, und jede Miete kommt pünktlich.
/// Seine Nachbarn haben einen Wert.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn niemand_kuendigt_fuer_den_spieler() {
    let mut sim = world(&registry(), NavMode::Off, true);
    let radiator = object_id("mini", "a_flat_2_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let household = sim.player_household().unwrap();
    for day in 1..=28 {
        sim.run_until(SimTime::at(day, 12, 0), true);
        let contract = sim.contracts().of_tenant(household).unwrap();
        assert_eq!(contract.status, ContractStatus::Active, "Tag {day}");
        let rated = &sim.satisfaction().0;
        assert!(!rated.contains_key(&contract.id), "Tag {day}");
        assert_eq!(rated.len(), sim.contracts().active.len() - 1, "Tag {day}");
    }
    let contract = sim.contracts().of_tenant(household).unwrap();
    let stats = (
        contract.stats.charges,
        contract.stats.on_time,
        contract.arrears,
    );
    assert_eq!(stats, (4, 4, Money::ZERO));
    assert!(sim.defects().open.values().any(|d| d.object == radiator));
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Der Spieler kann die Miete nicht zahlen: Räumung an Tag 28 um 08:00, mitten im
/// Schlaf. Danach steht er in der Notunterkunft, seine alte Pose holt ihn nicht zurück, und
/// das Geld stimmt. Ohne Startgeld allein käme es nie dazu: Jede Miete wäre
/// spätestens am nächsten Zahltag bezahlt. Deshalb kostet die Wohnung hier 200 € kalt.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn raeumung_des_spielers() {
    let mut registry = registry();
    let mut def = registry.district("mini").unwrap().clone();
    def.id = "teure_bruchbude".into();
    let mut units = def.buildings.iter_mut().flat_map(|b| &mut b.units);
    let flat = units.find(|u| u.id == "a_flat_2").unwrap();
    flat.rent = Some(Money::from_euros(200));
    drop(units);
    registry.insert_district(def).unwrap();
    let scenario = ScenarioDef {
        player: Some(PlayerStartDef {
            balance: Some(Money::ZERO),
            ..PlayerStartDef::default()
        }),
        ..ScenarioDef::ad_hoc("teure_bruchbude", 1, 30)
    };
    let mut sim = build_world(&RunConfig::from_scenario(&scenario), &registry)
        .unwrap()
        .0;
    let household = sim.player_household().unwrap();
    let id = sim.contracts().of_tenant(household).unwrap().id;
    let choose = Intent::ChooseInteraction {
        object: object_id("teure_bruchbude", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    let eviction = SimTime::at(28, 8, 0);
    sim.push_intent(SimTime::at(28, 7, 0), choose.clone())
        .unwrap();
    sim.run_until(eviction, true);
    let kinds = |sim: &mut SimWorld| -> Vec<_> {
        let events = sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    };
    assert!(sim.player_task().is_some());
    assert!(matches!(
        kinds(&mut sim)[..],
        [PlayerEventKind::Started { .. }]
    ));
    let status = sim.contracts().active[&id].status;
    assert_eq!(status.moves_out_at(), Some(eviction));
    sim.step();
    let events = kinds(&mut sim);
    let [aborted, PlayerEventKind::Evicted { to: moved }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(*aborted, PlayerEventKind::Aborted(AbortReason::MovedOut));
    let places = sim.world().resource::<PlaceIndex>();
    let meta = places.meta(*moved).unwrap();
    assert_eq!(meta.key, "shelter_dorm");
    assert_eq!(places.district_id(*moved), Some("teure_bruchbude"));
    let ended = &sim.contracts().ended[&id];
    assert_eq!(ended.ended, Some((eviction, EndCause::Eviction)));
    assert_eq!(sim.player_household(), Some(household));
    assert!(sim.player_homeless());
    assert_eq!(sim.player_task(), None);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);

    let now = sim.now();
    sim.push_intent(now, pose(Vec3::new(15.5, 1.65, -8.5)))
        .unwrap();
    sim.push_intent(now, choose).unwrap();
    sim.push_intent(now + 1, Intent::AbortInteraction).unwrap();
    sim.run_until(SimTime::at(30, 0, 0), true);
    // In der alten Wohnung kann er nichts mehr beginnen.
    let rejected = InteractionError::OutOfReach;
    assert_eq!(kinds(&mut sim), [PlayerEventKind::Rejected(rejected)]);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Der Ort aus der Pose ist der, den die Navigation dem Fokus gäbe: an Mitte und
/// Ecken jedes Raums, knapp innen und außen, und auf jedem Stockwerk.
#[test]
fn ort_wie_in_der_navigation() {
    let registry = registry();
    let mut sim = world(&registry, NavMode::Off, true);
    let entity = sim.world().resource::<AgentIndex>().0[&sim.player().unwrap()];
    let places = nav_places(&registry);
    let mut last = sim.world().get::<Location>(entity).unwrap().place;
    let mut missed = 0;
    for p in &places {
        let [x0, z0, x1, z1] = p.rect_mm;
        for (x, z) in [
            ((x0 + x1) / 2, (z0 + z1) / 2),
            (x0, z0),
            (x1 - 1, z1 - 1),
            (x0 - 1, z0),
            (x1, z1),
        ] {
            for y in [p.floor_mm - 100, p.floor_mm + EYE_MM, p.floor_mm + 2_900] {
                let point = [x, y, z];
                sim.push_intent(sim.now(), pose(mm_to_world(point)))
                    .unwrap();
                sim.step();
                let want = place_at(point, places.iter().map(NavPlace::place_box));
                missed += u32::from(want.is_none());
                last = want.unwrap_or(last);
                let got = sim.world().get::<Location>(entity).unwrap().place;
                assert_eq!(got, last, "{point:?}");
            }
        }
    }
    assert!(missed > 0, "kein Punkt außerhalb aller Orte");
}

/// Ein Gang durch alle Orte ergibt mit und ohne Ereignissprung denselben Hash.
/// Mit Navigation ist er bis auf die Körper der Bewohner gleich, und der Spieler
/// selbst bekommt nie einen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn gang_durch_alle_orte() {
    let registry = registry();
    let places = nav_places(&registry);
    let start = SimTime::at(0, 5, 0);
    let end = SimTime::at(0, 13, 0);
    let mut worlds = [
        (world(&registry, NavMode::Off, true), false),
        (world(&registry, NavMode::Off, true), true),
        (world(&registry, NavMode::Grid, true), true),
    ];
    for (sim, _) in &mut worlds {
        for (i, place) in places.iter().cycle().take(150).enumerate() {
            let at = start + i as u64 * 700;
            sim.push_intent(at, pose(eye_in(place))).unwrap();
        }
    }
    let mut bodies = 0;
    for hour in 1..=end.ticks() / SimTime::TICKS_PER_HOUR {
        let at = SimTime(hour * SimTime::TICKS_PER_HOUR);
        for (sim, fast) in &mut worlds {
            sim.run_until(at, *fast);
        }
        let [(full, _), (fast, _), (nav, _)] = &mut worlds;
        assert_eq!(full.state_hash(), fast.state_hash(), "{at}");
        assert_eq!(full.state_hash_masked(), nav.state_hash_masked(), "{at}");
        assert!(nav.body(nav.player().unwrap()).is_none(), "{at}");
        let agents = nav.world().resource::<AgentIndex>().0.keys();
        bodies += agents.filter(|&&id| nav.body(id).is_some()).count();
    }
    assert!(bodies > 0, "niemand in LOD 0");
}

/// Mit Kopien des Viertels wohnt der Spieler im ersten Exemplar.
#[test]
fn spieler_im_ersten_exemplar() {
    let mut registry = registry();
    let scenario = ScenarioDef {
        copies: 2,
        ..scenario()
    };
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let (sim, residents) = build_world(&config, &registry).unwrap();
    let household = sim.player_household().unwrap();
    let households = &sim.world().resource::<Households>().0;
    assert_eq!(households[&household].district, "mini");
    assert_eq!(residents, 60, "der Spieler ist kein Bewohner");
}

/// Ohne Wohnung für den Spieler scheitert das Szenario schon beim Anwenden.
#[test]
fn szenario_braucht_eine_wohnung() {
    let mut registry = registry();
    let mut def = registry.district("mini").unwrap().clone();
    for unit in def.buildings.iter_mut().flat_map(|b| &mut b.units) {
        if unit.id == "a_flat_2" {
            unit.occupancy = Some(city_content::Occupancy::Vacant);
        }
    }
    def.id = "ohne_spielerwohnung".into();
    let homeless = ScenarioDef {
        district: def.id.clone(),
        ..scenario()
    };
    registry.insert_district(def).unwrap();
    let error = homeless.apply(&mut registry).unwrap_err().to_string();
    assert!(error.contains("Spieler ohne Wohnung"), "{error}");

    // Das Startguthaben im Szenario hat denselben Bereich wie in `balance.ron`.
    for balance in [Money(-1), Money(i64::MAX)] {
        let outside = ScenarioDef {
            player: Some(PlayerStartDef {
                balance: Some(balance),
                ..PlayerStartDef::default()
            }),
            ..scenario()
        };
        let error = outside
            .apply(&mut self::registry())
            .unwrap_err()
            .to_string();
        let range = format!("{balance}, erlaubt 0,00 € bis 1000000,00 €");
        assert!(
            error.contains("balance.player.balance") && error.contains(&range),
            "{error}"
        );
    }
}

/// Ein Tag mit Eingaben: schlafen, abbrechen, kochen, dazwischen Wege.
/// Ohne und mit Ereignissprung und mit Navigation gleich, und das Protokoll samt
/// Abbruch lässt sich nachspielen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn tag_mit_eingaben() {
    let registry = registry();
    let places = nav_places(&registry);
    let layout = registry.district_layout("mini").unwrap();
    let stand = |key: &str| {
        let id = layout.place_id(key).unwrap();
        pose(eye_in(places.iter().find(|p| p.place == id).unwrap()))
    };
    let choose = |key: &str, interaction: &str| Intent::ChooseInteraction {
        object: object_id("mini", &format!("a_flat_2_{key}")),
        interaction: interaction.into(),
    };
    let day = [
        (SimTime::at(0, 0, 10), choose("bed", "bed.sleep")),
        (SimTime::at(0, 6, 0), Intent::AbortInteraction),
        (SimTime::at(0, 6, 5), choose("fridge", "pantry.take")),
        (SimTime::at(0, 6, 10), choose("stove", "stove.cook")),
        (SimTime::at(0, 7, 0), stand("a_flat_2_bath")),
        (SimTime::at(0, 7, 30), choose("toilet", "toilet.use")),
        (SimTime::at(0, 8, 0), stand("main_street")),
        (SimTime::at(0, 9, 0), stand("a_flat_2_room")),
        (SimTime::at(0, 9, 0), choose("faucet", "faucet.drink")),
        (SimTime::at(0, 10, 0), choose("bed", "bed.sleep")),
        // Er steht auf und geht: Das bricht ab.
        (SimTime::at(0, 11, 0), stand("a_stairs_0")),
    ];
    let end = SimTime::at(0, 12, 0);
    let run = |nav: NavMode, fast: bool| {
        let mut sim = world(&registry, nav, true);
        for (tick, intent) in &day {
            sim.push_intent(*tick, intent.clone()).unwrap();
        }
        sim.run_until(end, fast);
        sim
    };
    let mut full = run(NavMode::Off, false);
    let mut fast = run(NavMode::Off, true);
    let mut nav = run(NavMode::Grid, true);
    assert_eq!(full.state_hash(), fast.state_hash());
    assert_eq!(full.state_hash_masked(), nav.state_hash_masked());
    let events = fast.drain_player_events();
    let count =
        |want: fn(&PlayerEventKind) -> bool| events.iter().filter(|e| want(&e.kind)).count();
    assert_eq!(count(|k| matches!(k, PlayerEventKind::Started { .. })), 6);
    assert_eq!(count(|k| matches!(k, PlayerEventKind::Finished)), 4);
    assert_eq!(count(|k| matches!(k, PlayerEventKind::Aborted(_))), 2);
    assert_eq!(events.len(), 12, "{events:?}");
    assert_eq!(events, full.drain_player_events());
    assert_eq!(events, nav.drain_player_events());

    assert_replay(&with_player(), &day, end, full.state_hash());
}

/// Flaschen von Hand: aufheben, umlagern, daheim ablegen, holen und abgeben, dazu Absagen. Ohne
/// und mit Ereignissprung und nachgespielt gleich (Issue #177).
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn flaschen_mit_eingaben() {
    let registry = registry();
    let places = nav_places(&registry);
    let layout = registry.district_layout("mini").unwrap();
    let eye = |key: &str| {
        let id = layout.place_id(key).unwrap();
        eye_in(places.iter().find(|p| p.place == id).unwrap())
    };
    let mut sim = world(&registry, NavMode::Off, true);
    let mut day: Vec<(SimTime, Intent)> = Vec::new();
    let mut send = |sim: &mut SimWorld, intent: Intent| {
        day.push((sim.now(), intent.clone()));
        sim.push_intent(sim.now(), intent).unwrap();
        sim.run_until(sim.now() + 20, true);
    };
    sim.run_until(SimTime::at(0, 12, 0), true);
    // Die erste lose Flasche, neben die er sich stellt.
    let (bottle, at) = (sim.world().resource::<Items>().iter())
        .find_map(|(id, item)| match item.location {
            ItemLocation::Loose { pose, .. } if item.owner.is_none() => {
                let meters = |cm: i32| cm as f32 / 100.0;
                Some((id, Vec3::new(meters(pose.x_cm), 1.65, meters(pose.y_cm))))
            }
            _ => None,
        })
        .unwrap();
    let using = |action| Intent::UseItem {
        item: bottle,
        action,
    };
    send(&mut sim, pose(at));
    send(&mut sim, using(ItemAction::PickUp));
    send(&mut sim, using(ItemAction::PickUp));
    send(&mut sim, using(ItemAction::Stow));
    let home = eye("a_flat_2_room");
    let drop = ItemAction::PutDown {
        position: home,
        yaw: 45.0,
    };
    send(&mut sim, using(drop));
    send(&mut sim, pose(home));
    send(&mut sim, using(drop));
    send(&mut sim, using(ItemAction::PickUp));
    send(&mut sim, pose(eye("kiosk_shop")));
    send(
        &mut sim,
        Intent::ChooseInteraction {
            object: object_id("mini", "kiosk_deposit_machine"),
            interaction: "deposit.return".into(),
        },
    );
    let end = SimTime::at(0, 13, 0);
    sim.run_until(end, true);
    let events = sim.drain_player_events();
    let count =
        |want: fn(&PlayerEventKind) -> bool| events.iter().filter(|e| want(&e.kind)).count();
    assert_eq!(count(|k| matches!(k, PlayerEventKind::ItemUsed { .. })), 4);
    assert_eq!(
        count(|k| matches!(k, PlayerEventKind::ItemRejected { .. })),
        2
    );
    assert_eq!(
        count(|k| matches!(k, PlayerEventKind::DepositPaid { .. })),
        1
    );

    for fast in [false, true] {
        let mut again = world(&registry, NavMode::Off, true);
        for (tick, intent) in &day {
            again.push_intent(*tick, intent.clone()).unwrap();
        }
        again.run_until(end, fast);
        assert_eq!(
            again.state_hash(),
            sim.state_hash(),
            "Ereignissprung {fast}"
        );
        assert_eq!(again.drain_player_events(), events);
    }
    assert_replay(&with_player(), &day, end, sim.state_hash());
}

/// Zwei Tage, in denen der Autopilot an- und ausgeht: durch den Schalter, durch Gehen
/// und durch eine Wahl. Ohne und mit Ereignissprung, mit Navigation und nachgespielt
/// gleich (Issue #167).
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn umschalten_mit_eingaben() {
    let registry = registry();
    let places = nav_places(&registry);
    let layout = registry.district_layout("mini").unwrap();
    let stand = |key: &str| {
        let id = layout.place_id(key).unwrap();
        pose(eye_in(places.iter().find(|p| p.place == id).unwrap()))
    };
    let sleep = Intent::ChooseInteraction {
        object: object_id("mini", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    let set = Intent::SetAutopilot;
    let at = SimTime::at;
    let focus = Intent::SetFocus {
        position: eye_in(&places[0]),
    };
    // Dazu der Stand nach jeder Eingabe.
    let day = [
        (at(0, 0, 0), focus, false),
        (at(0, 0, 0), sleep.clone(), false),
        (at(0, 3, 0), set(true), true),
        (at(0, 9, 0), stand("main_street"), false),
        (at(0, 9, 30), set(true), true),
        (at(0, 13, 17), set(false), false),
        (at(0, 13, 17), set(true), true),
        (at(0, 18, 0), stand("a_flat_2_room"), false),
        (at(0, 18, 0), set(true), true),
        (at(0, 23, 0), stand("a_flat_2_room"), false),
        (at(0, 23, 0), sleep, false),
        (at(1, 7, 0), set(true), true),
    ];
    let end = at(2, 0, 0);
    let run = |nav: NavMode, fast: bool| {
        let mut sim = world(&registry, nav, true);
        for (i, (tick, intent, on)) in day.iter().enumerate() {
            sim.run_until(*tick, fast);
            sim.push_intent(*tick, intent.clone()).unwrap();
            if day.get(i + 1).is_none_or(|next| next.0 > *tick) {
                sim.run_until(*tick + 1, fast);
                assert_eq!(sim.autopilot_since().is_some(), *on, "{tick}: {intent:?}");
            }
        }
        sim.run_until(end, fast);
        sim
    };
    let mut full = run(NavMode::Off, false);
    let mut fast = run(NavMode::Off, true);
    let mut nav = run(NavMode::Grid, true);
    assert_eq!(full.state_hash(), fast.state_hash());
    assert_eq!(full.state_hash_masked(), nav.state_hash_masked());
    let events = fast.drain_player_events();
    assert!(!events.is_empty());
    assert_eq!(events, full.drain_player_events());
    assert_eq!(events, nav.drain_player_events());

    let day = day.map(|(tick, intent, _)| (tick, intent));
    assert_replay(&with_player(), &day, end, full.state_hash());
}

/// Ein Einkauf mit Eingaben: nehmen, anstehen, bezahlen, zu Hause aktiv einräumen;
/// danach mit unbezahlter Ware hinaus. Ohne und mit Ereignissprung, mit Navigation
/// und nachgespielt gleich.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn einkauf_mit_eingaben() {
    let registry = registry();
    let places = nav_places(&registry);
    let layout = registry.district_layout("mini").unwrap();
    let stand = |key: &str, yaw: f32| {
        let id = layout.place_id(key).unwrap();
        let position = eye_in(places.iter().find(|p| p.place == id).unwrap());
        Intent::PlayerPose {
            position,
            yaw,
            pitch: 0.0,
        }
    };
    let choose = |key: &str, interaction: &str| Intent::ChooseInteraction {
        object: object_id("mini", key),
        interaction: interaction.into(),
    };
    let at = |hour, minute| SimTime::at(0, hour, minute);
    let day = [
        (at(12, 0), stand("kiosk_shop", 0.0)),
        (at(12, 0), choose("kiosk_display_2", "goods.take_groceries")),
        (at(12, 1), choose("kiosk_display_2", "goods.take_snack")),
        (at(12, 2), choose("kiosk_counter_1", "checkout.pay")),
        // Umsehen hält den Platz.
        (at(12, 6), stand("kiosk_shop", 0.5)),
        (at(12, 10), stand("kiosk_shop", 1.0)),
        (at(13, 0), stand("a_flat_2_room", 0.0)),
        (at(13, 0), choose("a_flat_2_fridge", "pantry.store")),
        (
            at(13, 0) + 10,
            Intent::CompleteInteraction {
                quality: 0.9,
                elapsed: 40,
            },
        ),
        (at(14, 0), stand("kiosk_shop", 0.0)),
        (at(14, 0), choose("kiosk_display_2", "goods.take_snack")),
        (at(14, 2), stand("main_street", 0.0)),
    ];
    let end = at(14, 30);
    let run = |nav: NavMode, fast: bool| {
        let mut sim = world(&registry, nav, true);
        for (tick, intent) in &day {
            sim.push_intent(*tick, intent.clone()).unwrap();
        }
        sim.run_until(end, fast);
        sim
    };
    let mut full = run(NavMode::Off, false);
    let mut fast = run(NavMode::Off, true);
    let mut nav = run(NavMode::Grid, true);
    assert_eq!(full.state_hash(), fast.state_hash());
    assert_eq!(full.state_hash_masked(), nav.state_hash_masked());
    let events = fast.drain_player_events();
    let count =
        |want: fn(&PlayerEventKind) -> bool| events.iter().filter(|e| want(&e.kind)).count();
    assert_eq!(count(|k| matches!(k, PlayerEventKind::Queued { .. })), 1);
    assert_eq!(count(|k| matches!(k, PlayerEventKind::Started { .. })), 5);
    assert_eq!(count(|k| matches!(k, PlayerEventKind::Finished)), 5);
    let last = &events.last().unwrap().kind;
    assert!(
        matches!(last, PlayerEventKind::GoodsReturned { good, qty: 1, .. } if good == "snack"),
        "{events:?}"
    );
    assert_eq!(events.len(), 12, "{events:?}");
    assert_eq!(events, full.drain_player_events());
    assert_eq!(events, nav.drain_player_events());
    assert_replay(&with_player(), &day, end, full.state_hash());
}

/// Ein Tag mit Spieler im Mini-Viertel.
fn with_player() -> ScenarioDef {
    ScenarioDef {
        player: Some(PlayerStartDef::default()),
        ..ScenarioDef::ad_hoc("mini", 1, 1)
    }
}

/// Der Spieler meldet die Heizung, die beim Einzug kaputt ist, und liest die Nachricht
/// dazu. Ohne und mit Ereignissprung und nachgespielt gleich.
#[test]
fn melden_und_lesen() {
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    let mut scenario = with_player();
    scenario.objects.insert("a_flat_2_radiator".into(), broken);
    let mut registry = registry();
    scenario.apply(&mut registry).unwrap();
    let object = object_id("mini", "a_flat_2_radiator");
    let reported_at = SimTime::at(0, 0, 30) + 7;
    let day = [
        (reported_at, Intent::ReportDefect { object }),
        (SimTime::at(0, 1, 0), Intent::MarkMessagesRead { up_to: 0 }),
    ];
    let end = SimTime::at(0, 2, 0);
    let run = |fast: bool, day: &[(SimTime, Intent)]| {
        let config = RunConfig::from_scenario(&scenario);
        let mut sim = build_world(&config, &registry).unwrap().0;
        for (tick, intent) in day {
            sim.push_intent(*tick, intent.clone()).unwrap();
        }
        sim.run_until(SimTime::at(0, 1, 0), fast);
        assert_eq!(sim.player_unread(), 1);
        sim.run_until(end, fast);
        assert_eq!(sim.player_messages().len(), 1);
        sim
    };
    let mut full = run(false, &day);
    let mut fast = run(true, &day);
    let silent = run(true, &[]);
    assert_eq!([full.player_unread(), silent.player_unread()], [0, 1]);
    let reported = |sim: &SimWorld| sim.player_defects()[0].reported_at;
    assert_eq!(
        [reported(&full), reported(&silent)],
        [Some(reported_at), None]
    );
    assert_eq!(full.drain_player_events(), fast.drain_player_events());
    assert_eq!(full.state_hash(), fast.state_hash());
    assert_replay(&scenario, &day, end, full.state_hash());
}

/// Defekt, Sozialleistung und Miete kommen im vollen Lauf und mit Ereignissprung zur
/// selben Zeit ins Postfach.
#[test]
fn nachrichten_am_zahltag() {
    let registry = registry();
    let radiator = object_id("mini", "a_flat_2_radiator");
    let run = |fast: bool| {
        let mut sim = world(&registry, NavMode::Off, true);
        sim.run_until(SimTime::at(7, 7, 0), true);
        assert!(sim.fail_object_for_test(radiator));
        sim.run_until(SimTime::at(7, 9, 0), fast);
        sim
    };
    let (mut full, mut fast) = (run(false), run(true));
    let at: Vec<_> = full.player_messages().map(|m| m.at).collect();
    let [seven, eight] = [7, 8].map(|hour| SimTime::at(7, hour, 0));
    assert_eq!(at, [seven, eight, eight]);
    assert!(full.player_messages().eq(fast.player_messages()));
    assert_eq!(full.state_hash(), fast.state_hash());
}

/// Das Protokoll der Eingaben ergibt beim Nachspielen denselben Hash.
fn assert_replay(scenario: &ScenarioDef, day: &[(SimTime, Intent)], end: SimTime, hash: u64) {
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(scenario).unwrap(),
        content_checksum: 7,
        load_agents: 0,
        nav: "off".into(),
        start_tick: 0,
        save: None,
    };
    let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
    for (tick, intent) in day {
        writer.intent(*tick, intent).unwrap();
    }
    writer.hash(end, hash).unwrap();
    let file = writer.finish().unwrap();
    let report = replay(file.as_slice(), registry(), 7).unwrap();
    assert_eq!(report.divergence, None);
    assert_eq!((report.intents, report.hashes), (day.len() as u64, 1));
}
