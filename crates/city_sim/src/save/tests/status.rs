//! Speichern mitten in Erkältung, Krankmeldung und Erschöpfung (Issue #57).

use super::*;
use crate::day_plan::BlockKind;
use crate::needs::ModifierSource;
use crate::scheduler::AgentIndex;
use crate::status::{StatusEventKind, StatusSource, drink_alcohol, set_status};
use crate::test_support::set_needs;

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

fn effects(sim: &SimWorld, id: AgentId) -> StatusEffects {
    let effects = sim.world().get::<StatusEffects>(entity(sim, id));
    effects.cloned().unwrap_or_default()
}

fn with_role(sim: &SimWorld, role: &str) -> Vec<AgentId> {
    let world = sim.world();
    let index = world.resource::<AgentIndex>().0.iter();
    let ids: Vec<AgentId> = index
        .filter(|&(_, &e)| world.get::<Role>(e).is_some_and(|r| r.role_id == role))
        .map(|(&id, _)| id)
        .collect();
    assert!(!ids.is_empty());
    ids
}

/// Lässt alle Agenten mit `role` erkranken.
pub(super) fn catch_cold(sim: &mut SimWorld, role: &str, intensity: f32) -> Vec<AgentId> {
    let ids = with_role(sim, role);
    for &id in &ids {
        assert!(sim.set_status_for_test(id, "cold", intensity));
    }
    ids
}

/// Rechnet in Schritten von 7 Minuten bis `found`.
fn until(sim: &mut SimWorld, name: &str, found: impl Fn(&SimWorld) -> bool) {
    let end = sim.now() + 2 * SimTime::TICKS_PER_DAY;
    while !found(sim) {
        assert!(sim.now() < end, "`{name}` kommt nicht vor");
        sim.run_until(sim.now() + 7 * SimTime::TICKS_PER_MINUTE + 1, true);
    }
}

/// Erst kühlt eine Wohnung aus, dann werden alle Pendler, die Bäcker und der
/// Spieler krank, zwei davon erschöpft. Jede Lage dazwischen wird gespeichert; von jeder läuft die
/// geladene Welt bis nach dem Zahltag wie die ohne Laden, auch mit denselben
/// Ereignissen.
#[test]
fn illness_survives() {
    let (registry, mut sim) = mini();
    let player = spawn_player(&registry, &mut sim);
    // Der Eigentümer von `c_flat_1` reagiert langsam genug.
    let radiator = object_id("mini", "c_flat_1_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let mut saves: Vec<(&str, SimTime, SimState)> = Vec::new();
    let mut save = |sim: &SimWorld, name: &'static str| {
        let loaded = reload(sim, &registry);
        same_indexes(sim, &loaded);
        assert!(bytes(&loaded) == bytes(sim), "{name}");
        saves.push((name, sim.now(), round_trip(sim)));
    };
    let any = |sim: &SimWorld, found: &dyn Fn(&StatusEffects) -> bool| {
        let index = &sim.world().resource::<AgentIndex>().0;
        index.keys().any(|&id| found(&effects(sim, id)))
    };

    // Der Zähler läuft, noch ist niemand krank.
    until(&mut sim, "Kältezähler", |sim| {
        any(sim, &|e| {
            e.progress.get("cold").is_some_and(|p| p.ticks > 0) && e.active.is_empty()
        })
    });
    save(&sim, "Kältezähler");
    until(&mut sim, "Erkältung aus Kälte", |sim| {
        any(sim, &|e| {
            let cold = e.active.get("cold");
            cold.is_some_and(|a| matches!(a.source, StatusSource::Cold(_)))
        })
    });
    save(&sim, "Erkältung aus Kälte");

    // Ein leicht Kranker geht arbeiten; dort heilt er langsamer.
    let mut commuters = with_role(&sim, "commuter").into_iter();
    let worker = commuters
        .find(|&id| effects(&sim, id).active.is_empty())
        .unwrap();
    assert!(sim.set_status_for_test(worker, "cold", 0.4));
    let left = |sim: &SimWorld| effects(sim, worker).active["cold"].remaining;
    until(&mut sim, "krank bei der Arbeit", |sim| {
        let entity = entity(sim, worker);
        let workplace = sim.world().get::<Role>(entity).unwrap().workplace;
        workplace == sim.world().get::<Location>(entity).map(|l| l.place)
    });
    // Der Abschnitt, in dem die Erkältung begann, zählt nicht.
    sim.run_until(sim.now() + SimTime::NEEDS_PERIOD, true);
    let arrived = left(&sim);
    sim.run_until(sim.now() + SimTime::TICKS_PER_HOUR, true);
    assert_eq!(arrived - left(&sim), SimTime::TICKS_PER_HOUR / 2);
    save(&sim, "krank bei der Arbeit");

    // Dienstagabend: Pendler und alle Bäcker krank, der Spieler dazu.
    sim.run_until(SimTime::at(1, 21, 0) + 3, true);
    let healthy = |sim: &SimWorld, id: AgentId| effects(sim, id).active.is_empty();
    let commuters = with_role(&sim, "commuter");
    let tired = *commuters.iter().find(|&&id| healthy(&sim, id)).unwrap();
    catch_cold(&mut sim, "commuter", 0.95);
    let bakers = catch_cold(&mut sim, "baker", 0.95);
    assert!(sim.set_status_for_test(player, "cold", 0.95));
    let (tired_entity, player_entity) = (entity(&sim, tired), entity(&sim, player));
    set_needs(&mut sim, player_entity, &[("energy", 14.0)]);
    until(&mut sim, "Schlaf eines Kranken", |sim| {
        effects(sim, tired).active["cold"].asleep
    });
    save(&sim, "Schlaf eines Kranken");
    let on_leave = |sim: &SimWorld, id: AgentId| {
        let leave = sim.world().get::<SickLeave>(entity(sim, id));
        leave.is_some_and(|l| !l.days.is_empty())
    };
    until(&mut sim, "Bäcker krankgemeldet", |sim| {
        bakers.iter().any(|&id| on_leave(sim, id))
    });
    save(&sim, "Bäcker krankgemeldet");
    until(&mut sim, "Pendler krankgemeldet", |sim| {
        on_leave(sim, tired)
    });
    // Zwischen Meldung und ausgefallener Schicht.
    let block = |sim: &SimWorld| {
        let plans = sim.world().get::<DayPlans>(entity(sim, tired)).unwrap();
        plans.block_at(sim.now()).map(|b| b.kind)
    };
    assert_ne!(block(&sim), Some(BlockKind::Sick));
    save(&sim, "vor der ausgefallenen Schicht");
    until(&mut sim, "Krank-Block", |sim| {
        block(sim) == Some(BlockKind::Sick)
    });
    save(&sim, "in der ausgefallenen Schicht");

    // Der Spieler schläft nie: erst zählt sein Mangel, dann ist er erschöpft.
    until(&mut sim, "Spieler erschöpft", |sim| {
        effects(sim, player).active.contains_key("exhaustion")
    });
    save(&sim, "Spieler erschöpft");
    // Ein Bewohner zählt noch, ein anderer schläft seine Erschöpfung aus.
    sim.run_until(SimTime::at(3, 18, 0) + 3, true);
    set_needs(&mut sim, tired_entity, &[("energy", 5.0)]);
    sim.run_until(sim.now() + 1_300, true);
    let low = effects(&sim, tired).progress.get("exhaustion").copied();
    assert!(low.is_some_and(|p| p.ticks > 0), "{low:?}");
    save(&sim, "Mangel zählt");
    assert!(sim.set_status_for_test(tired, "exhaustion", 1.0));
    let full = effects(&sim, tired).active["exhaustion"].remaining;
    until(&mut sim, "Erholungsschlaf", |sim| {
        let effects = effects(sim, tired);
        let left = effects.active.get("exhaustion").map(|a| a.remaining);
        left.is_some_and(|left| left < full)
    });
    save(&sim, "Erholungsschlaf");
    // Gesund, aber der Lohn ist noch nicht gekürzt.
    sim.run_until(SimTime::at(6, 12, 0) + 3, true);
    assert!(on_leave(&sim, tired));
    save(&sim, "vor dem Zahltag");

    drop(sim.drain_status_events());
    let end = SimTime::at(8, 1, 0) + 5;
    sim.run_until(end, true);
    let events = sim.drain_status_events();
    let lost = |id: AgentId| {
        let mut of = events.iter().filter(|e| e.agent == id);
        of.any(|e| matches!(e.kind, StatusEventKind::WageLost { .. }))
    };
    assert!(lost(tired) && !bakers.iter().any(|&id| lost(id)));
    let last = bytes(&sim);
    // Nach dem letzten Stand greift der Test nicht mehr ein: Ihn vergleicht er mit
    // dem Lauf ohne Laden, die früheren mit einem, der nur einmal geladen hat.
    let (name, from, state) = saves.pop().unwrap();
    let (mut loaded, _) = SimWorld::restore(state, &registry, None).unwrap();
    assert_eq!(loaded.now(), from);
    loaded.run_until(end, true);
    assert_eq!(loaded.drain_status_events(), events, "{name}");
    assert!(bytes(&loaded) == last, "{name}");
    for (name, from, state) in saves {
        let (mut once, report) = SimWorld::restore(state, &registry, None).unwrap();
        assert_eq!(report, LoadReport::default());
        let mut often = reload(&once, &registry);
        for step in 1..=12 {
            let t = from + step * 14_407;
            once.run_until(t, true);
            often.run_until(t, step % 4 == 0);
            assert!(bytes(&often) == bytes(&once), "{name}, {t}");
            assert_eq!(often.drain_status_events(), once.drain_status_events());
            often = reload(&often, &registry);
        }
    }
}

/// Der Spieler wird krank und erschöpft wie jeder, mit schnellerem
/// Energieverlust. Ohne Stelle gibt es keine Krankmeldung und keinen Lohnausfall.
#[test]
fn sick_player_has_no_shift_to_miss() {
    let (registry, mut sim) = mini();
    let player = spawn_player(&registry, &mut sim);
    let player_entity = entity(&sim, player);
    assert!(sim.set_status_for_test(player, "cold", 1.0));
    set_needs(&mut sim, player_entity, &[("energy", 90.0)]);
    let energy = |sim: &SimWorld| sim.needs_now(player_entity).unwrap().values["energy"];
    let before = energy(&sim);
    sim.run_until(SimTime::at(0, 4, 0), true);
    let decay = registry.needs["energy"].decay_per_hour;
    let factor = registry.status_effects["cold"].need_decay["energy"];
    assert!(factor > 1.0);
    assert!((before - energy(&sim) - 4.0 * factor * decay).abs() < 0.01);
    assert!(sim.world().get::<NeedModifiers>(player_entity).is_some());

    let mut loaded = reload(&sim, &registry);
    for sim in [&mut sim, &mut loaded] {
        sim.run_until(SimTime::at(7, 9, 0), true);
    }
    same_indexes(&sim, &loaded);
    assert!(bytes(&loaded) == bytes(&sim));
    assert!(sim.world().get::<SickLeave>(player_entity).is_none());
    let events = sim.drain_status_events();
    let own: Vec<_> = events.iter().filter(|e| e.agent == player).collect();
    let started = |id: &str| {
        own.iter()
            .any(|e| matches!(&e.kind, StatusEventKind::Started { status, .. } if status == id))
    };
    assert!(started("cold") && started("exhaustion"));
    assert!(!own.iter().any(|e| matches!(
        e.kind,
        StatusEventKind::SickNote { .. } | StatusEventKind::WageLost { .. }
    )));
    // Er schläft nie, also endet die Erschöpfung nicht.
    assert!(effects(&sim, player).active.contains_key("exhaustion"));
}

/// Nennt der Content andere Faktoren, gelten sie ab dem Laden auch für laufende
/// Effekte. Zu berichten ist das nicht, wie bei jedem anderen Zahlenwert.
#[test]
fn changed_factor_applies_to_running_effects() {
    let (_, mut sim) = mini();
    let sick = catch_cold(&mut sim, "commuter", 0.5)[0];
    sim.run_until(SimTime::at(0, 5, 0) + 7, true);
    let factor = |sim: &SimWorld| {
        let modifiers = sim.world().get::<NeedModifiers>(entity(sim, sick)).unwrap();
        modifiers.0[&ModifierSource::StatusEffects]["energy"].factor
    };
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let cold = registry.status_effects.get_mut("cold").unwrap();
    let old = cold.need_decay.insert("energy".into(), 1.75).unwrap();
    assert_eq!(factor(&sim), old);
    assert_ne!(old, 1.75);
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    assert_eq!(factor(&loaded), 1.75);
    runs_on(&loaded, &registry);
}

/// Laufende Effekte und Zähler, die der Content nicht mehr kennt, lehnt das
/// Laden ab. Kennt sie der Stand nicht, stört ihr Fehlen nicht.
#[test]
fn missing_effects_are_refused_by_name() {
    let (_, mut sim) = mini();
    let without = |id: &str| {
        let mut registry = Registry::load_dir(content_dir()).unwrap();
        registry.status_effects.remove(id).unwrap();
        registry
    };
    let refusal =
        |sim: &SimWorld, id: &str| match SimWorld::restore(round_trip(sim), &without(id), None) {
            Err(RestoreError::Content(problems)) => Some(problems.join("\n")),
            Err(other) => panic!("{other}"),
            Ok(_) => None,
        };
    assert_eq!(refusal(&sim, "cold"), None);
    let ids = catch_cold(&mut sim, "commuter", 0.5);
    let message = |id: &str| Some(format!("Status-Effekt `{id}` fehlt"));
    assert_eq!(refusal(&sim, "cold"), message("cold"));
    assert_eq!(refusal(&sim, "exhaustion"), None);
    // Auch ein Zähler allein nennt seinen Effekt.
    let tired = entity(&sim, ids[0]);
    set_needs(&mut sim, tired, &[("energy", 5.0)]);
    sim.run_until(SimTime(1), true);
    assert!(
        effects(&sim, ids[0]).progress.contains_key("exhaustion"),
        "die Stichprobe von Tick 0"
    );
    assert_eq!(refusal(&sim, "exhaustion"), message("exhaustion"));
}

/// Die Kälte eines Raums als Quelle folgt dem Raum, wenn sich die Nummern
/// verschieben.
pub(super) fn cold_from(sim: &mut SimWorld, place: PlaceId) {
    let index = &sim.world().resource::<AgentIndex>().0;
    let (_, &entity) = index.first_key_value().unwrap();
    let source = StatusSource::Cold(place);
    let world = sim.world_mut();
    crate::status::end_status(world, entity, "cold");
    assert!(set_status(world, entity, "cold", 0.5, source));
}

/// Gespeichert beim Trinken und mitten im Kater: Die geladene Welt läuft wie die ohne Laden.
#[test]
fn hangover_survives_saving() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime::at(0, 21, 0), true);
    let drinkers = with_role(&sim, "retiree");
    for &id in &drinkers {
        let entity = entity(&sim, id);
        drink_alcohol(sim.world_mut(), entity, 3);
    }
    let hungover_now = |sim: &SimWorld| effects(sim, drinkers[0]).active.contains_key("hangover");
    let mut drunk = reload(&sim, &registry);
    sim.run_until(SimTime::at(1, 6, 0), true);
    drunk.run_until(SimTime::at(1, 6, 0), false);
    assert_eq!(drunk.state_hash(), sim.state_hash());
    assert!(hungover_now(&sim));
    let mut hungover = reload(&sim, &registry);
    sim.run_until(SimTime::at(2, 0, 0), true);
    hungover.run_until(SimTime::at(2, 0, 0), true);
    assert_eq!(hungover.state_hash(), sim.state_hash());
    assert!(!hungover_now(&sim));
}
