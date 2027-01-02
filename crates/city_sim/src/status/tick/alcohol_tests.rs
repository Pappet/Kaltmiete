//! Kater aus zu viel Alkohol (Notiz 0107), mit den Werten aus dem Content.

use super::super::tests::{active, fixed_room, idle_at};
use super::super::{StatusEventKind, drink_alcohol};
use super::*;
use crate::test_support::registry;
use crate::world::SimWorld;
use city_content::Registry;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const HANGOVER: &str = "hangover";

/// Testviertel mit dem Kater aus `content/`.
fn registry_with_hangover() -> Registry {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
    let content = Registry::load_dir(dir).unwrap();
    let mut reg = registry();
    let def = content.status_effects[HANGOVER].clone();
    reg.status_effects.insert(HANGOVER.into(), def);
    reg
}

fn one(reg: &Registry) -> (SimWorld, Entity) {
    let mut sim = SimWorld::new(1, reg);
    let room = fixed_room(&mut sim, "apt_1_living", 20.0);
    let agent = idle_at(&mut sim, 1, room);
    (sim, agent)
}

/// Trinkt zu diesen Minuten je ein Glas.
fn drink(sim: &mut SimWorld, agent: Entity, minutes: &[u64]) {
    for &m in minutes {
        sim.run_until(SimTime(m * SimTime::TICKS_PER_MINUTE), true);
        drink_alcohol(sim.world_mut(), agent, 1);
    }
}

fn progress(sim: &SimWorld, agent: Entity) -> Option<TriggerProgress> {
    let effects = sim.world().get::<StatusEffects>(agent)?;
    effects.progress.get(HANGOVER).copied()
}

/// Beginn und Ende aller Kater.
fn hangovers(sim: &mut SimWorld) -> Vec<(SimTime, bool)> {
    let events = sim.drain_status_events().into_iter();
    let ours = events.filter_map(|e| match e.kind {
        StatusEventKind::Started { status, source, .. } if status == HANGOVER => {
            assert_eq!(source, StatusSource::Alcohol);
            Some((e.at, true))
        }
        StatusEventKind::Ended { status, .. } if status == HANGOVER => Some((e.at, false)),
        _ => None,
    });
    ours.collect()
}

/// Zwei Bier am Abend oder drei weit auseinander: kein Kater, und danach ist alles wie vorher.
#[test]
fn moderate_drinking_has_no_consequence() {
    let reg = registry_with_hangover();
    for glasses in [&[60, 90][..], &[60, 180, 300], &[60, 120, 240]] {
        let (mut sim, agent) = one(&reg);
        drink(&mut sim, agent, glasses);
        assert!(progress(&sim, agent).is_some_and(|p| !p.sampled));
        sim.run_until(SimTime(20 * HOUR), true);
        assert_eq!(progress(&sim, agent), None, "{glasses:?}");
        assert_eq!(hangovers(&mut sim), [], "{glasses:?}");
    }
}

/// Drei Bier in einer Stunde: Der Kater beginnt, wenn alles abgebaut ist, und dauert 8 bis 12 h.
/// Solange sinken Energie und Spaß schneller.
#[test]
fn too_much_means_a_hangover_the_morning_after() {
    let reg = registry_with_hangover();
    let (mut sim, agent) = one(&reg);
    drink(&mut sim, agent, &[60, 90, 120]);
    assert!(progress(&sim, agent).unwrap().sampled);
    assert_eq!(active(&sim, agent, HANGOVER), None);
    let sober = agent_rates(sim.world(), agent).0["energy"];
    // Drei Gläser zu 2 h ab dem ersten um 01:00, abgebaut in Takten von 5 Minuten.
    sim.run_until(SimTime(7 * HOUR - 2 * PERIOD), true);
    assert_eq!(active(&sim, agent, HANGOVER), None);
    sim.run_until(SimTime(7 * HOUR + PERIOD), true);
    assert!(active(&sim, agent, HANGOVER).is_some());
    let rates = agent_rates(sim.world(), agent).into_owned().0;
    assert!((rates["energy"] - sober * 1.3).abs() < 1e-4);
    sim.run_until(SimTime(24 * HOUR), true);
    let seen = hangovers(&mut sim);
    let [(start, true), (end, false)] = seen[..] else {
        panic!("{seen:?}");
    };
    let hours = (end - start) / HOUR;
    assert!((8..=12).contains(&hours), "{hours} h");
    assert_eq!(agent_rates(sim.world(), agent).0["energy"], sober);
}

/// Wer verkatert weitertrinkt, bekommt keinen zweiten Kater obendrauf; wer es danach wieder
/// übertreibt, schon.
#[test]
fn a_hangover_does_not_stack() {
    let reg = registry_with_hangover();
    let (mut sim, agent) = one(&reg);
    drink(&mut sim, agent, &[60, 70, 80]);
    sim.run_until(SimTime(7 * HOUR + PERIOD), true);
    let first = active(&sim, agent, HANGOVER).unwrap();
    // Ein Glas dazu ist nach 2 h abgebaut, der Kater läuft unverändert weiter.
    drink_alcohol(sim.world_mut(), agent, 1);
    sim.run_until(SimTime(10 * HOUR), true);
    assert_eq!(progress(&sim, agent), None);
    assert_eq!(active(&sim, agent, HANGOVER).unwrap().since, first.since);
    sim.run_until(SimTime(24 * HOUR), true);
    drink(&mut sim, agent, &[24 * 60, 24 * 60 + 10, 24 * 60 + 20]);
    sim.run_until(SimTime(48 * HOUR), true);
    assert_eq!(hangovers(&mut sim).len(), 4);
}

/// Verkatert dauert Arbeit ein Viertel länger, alles andere wie immer.
#[test]
fn hungover_work_takes_longer() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
    let content = Registry::load_dir(dir).unwrap();
    let reg = registry_with_hangover();
    let (mut sim, agent) = one(&reg);
    let ticks = |sim: &SimWorld, id: &str| {
        crate::status::stretched(sim.world(), agent, &content.interactions[id], 1_000)
    };
    let work = [
        "checkout.pay",
        "oven.bake",
        "repair.radiator",
        "gig.repair_bed",
        "gig.drop_crate",
    ];
    for id in work {
        assert_eq!(ticks(&sim, id), 1_000, "{id}");
    }
    assert!(sim.set_status_for_test(city_core::AgentId(1), HANGOVER, 1.0));
    for id in work {
        assert_eq!(ticks(&sim, id), 1_250, "{id}");
    }
    for id in ["bed.sleep", "pub.sit", "counter.serve"] {
        assert_eq!(ticks(&sim, id), 1_000, "{id}");
    }
}
