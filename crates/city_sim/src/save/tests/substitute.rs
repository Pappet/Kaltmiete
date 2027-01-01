//! Speichern mit Vertretungen (Issue #170 Teil B, Notiz 0094) und Stände von davor.

use super::status::catch_cold;
use super::*;
use crate::business::Substitutes;

fn substitutes(sim: &SimWorld) -> Substitutes {
    sim.world().resource::<Businesses>().substitutes.clone()
}

/// Eingeteilt, in der Schicht, nach ihr und mit verwaistem Betrieb: Jede Lage wird gespeichert,
/// und die geladene Welt läuft weiter wie die ohne Laden.
#[test]
fn substitutes_survive() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime::at(0, 20, 0), true);
    let keepers = catch_cold(&mut sim, "shopkeeper", 1.0);
    let end = SimTime::at(3, 9, 0);
    let mut saves = Vec::new();
    let mut save = |sim: &SimWorld| {
        let loaded = reload(sim, &registry);
        same_indexes(sim, &loaded);
        assert!(bytes(&loaded) == bytes(sim), "{}", sim.now());
        saves.push(loaded);
    };
    for (hour, active) in [(6, 1), (13, 1), (19, 0)] {
        sim.run_until(SimTime::at(1, hour, 7), true);
        assert_eq!(substitutes(&sim).active.len(), active, "{hour}");
        save(&sim);
    }
    for id in keepers {
        sim.despawn_agent(id);
    }
    sim.run_until(SimTime::at(2, 12, 7), true);
    assert_eq!(substitutes(&sim).vacant.len(), 1);
    save(&sim);
    // Den Wegzug gab es nur in der ersten Welt: Vergleichbar ist, was danach gespeichert wurde.
    sim.run_until(end, true);
    let mut last = saves.pop().unwrap();
    last.run_until(end, true);
    assert_eq!(last.state_hash(), sim.state_hash());
    assert!(bytes(&last) == bytes(&sim));
    let [mut a, mut b, mut c] = <[SimWorld; 3]>::try_from(saves).ok().unwrap();
    for world in [&mut a, &mut b, &mut c] {
        world.run_until(end, true);
    }
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(b.state_hash(), c.state_hash());
}

/// Ein Stand von vor der Vertretung kennt das Feld nicht. Er lädt ohne jede Aushilfe, läuft
/// weiter wie vorher, und fällt danach Personal aus, kommt jemand.
#[test]
fn state_without_substitutes_loads() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime::at(0, 20, 1), true);
    // MessagePack: Schlüssel samt leerem Wert fort, in `Businesses` ein Feld weniger.
    let mut old = bytes(&sim);
    let field = b"\xabsubstitutes\x83\xa6active\x80\xa6vacant\x90\xa8counters\x80";
    let at = old.windows(field.len()).position(|w| w == field).unwrap();
    old.drain(at..at + field.len());
    let header = b"\xaabusinesses\x84";
    let at = old.windows(header.len()).position(|w| w == header).unwrap();
    old[at + header.len() - 1] = 0x83;
    let state = rmp_serde::from_slice(&old).unwrap();
    let (mut loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert!(report.corrections.is_empty(), "{report:?}");
    assert_eq!(substitutes(&loaded), Substitutes::default());
    assert!(bytes(&loaded) == bytes(&sim));
    for world in [&mut loaded, &mut sim] {
        catch_cold(world, "shopkeeper", 1.0);
        world.run_until(SimTime::at(1, 12, 0), true);
        assert_eq!(substitutes(world).active.len(), 1);
    }
    assert_eq!(loaded.state_hash(), sim.state_hash());
}
