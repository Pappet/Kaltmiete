//! Speichern mitten im Kauf eines Getränks, im Verbleib des Leerguts und am
//! Pfandautomaten (Issue #79).

use super::*;
use crate::ai::begin_candidate_for_test;
use crate::choice::RETURN_EMPTIES_TASK;
use crate::economy::household_balance;
use crate::test_support::set_needs;

const BUY: &str = "kiosk.buy_drink";
const FINISH: &str = "kiosk.finish_drink";

/// Aktueller Schritt von `task` und ob er unterwegs, am Handeln oder anderes ist.
fn step_of(world: &World, id: AgentId, task: &str) -> Option<(u16, bool, bool)> {
    let entity = *world.resource::<AgentIndex>().0.get(&id)?;
    let current = world.get::<CurrentTask>(entity)?;
    let frame = current.frames.first().filter(|f| f.task_id == task)?;
    let handles = matches!(current.phase, TaskPhase::Interacting { .. });
    Some((frame.index, current.is_travelling(), handles))
}

fn held(sim: &SimWorld, id: AgentId) -> Vec<(String, u32)> {
    let items = sim.world().resource::<Items>().carried_by(id);
    items.map(|(_, i)| (i.good.clone(), i.qty)).collect()
}

/// Ein echter Kauf: auf dem Weg vor der Wahl des Getränks, mit unbezahlter Ware,
/// beim Trinken und nach der Wahl, wohin mit dem Leergut.
#[test]
fn buying_a_drink_survives() {
    let (registry, mut sim) = mini();
    let counters = |sim: &SimWorld| {
        let kiosk = AccountId::business("mini", "kiosk");
        let businesses = sim.world().resource::<Businesses>();
        businesses.by_account[&kiosk].counters.deposit.clone()
    };
    let id = run_until_found(&mut sim, |world| {
        let mut ids = world.resource::<AgentIndex>().0.keys();
        ids.find(|&&id| matches!(step_of(world, id, BUY), Some((_, true, _))))
            .copied()
    });
    check_reloads(&sim, &registry, "unterwegs zum Kiosk", 2);

    let unpaid = |world: &World| {
        let mut items = world.resource::<Items>().carried_by(id);
        items
            .any(|(_, i)| matches!(i.status, ItemStatus::Unpaid { .. }))
            .then_some(())
    };
    run_until_found(&mut sim, unpaid);
    check_reloads(&sim, &registry, "unbezahltes Getränk", 2);

    let before = counters(&reload(&sim, &registry));
    run_until_found(&mut sim, |world| {
        matches!(step_of(world, id, BUY), Some((5, _, true))).then_some(())
    });
    // Beim Trinken ist das Pfand bezahlt und gezählt.
    assert!(counters(&sim).collected > before.collected);
    assert_eq!(counters(&reload(&sim, &registry)), counters(&sim));
    check_reloads(&sim, &registry, "trinkt", 2);

    // Die Wahl steht im Rahmen des Tasks. „Behalten“ ist sofort fertig und kommt
    // nicht hierher; dann gilt die des nächsten, der wählt.
    run_until_found(&mut sim, |world| {
        let mut agents = world.resource::<AgentIndex>().0.values();
        agents.find_map(|&entity| {
            let frame = world.get::<CurrentTask>(entity)?.frames.first()?;
            let chosen = frame.task_id == BUY && frame.index == 6;
            (chosen && !frame.alternatives.is_empty()).then_some(())
        })
    });
    check_reloads(&sim, &registry, "Verbleib gewählt", 2);
}

/// Behaltenes Leergut mit eigenem Gang am Automaten und eine bezahlte Flasche, die
/// später ausgetrunken wird. Beides kommt in den Szenarien kaum vor, hier trifft es
/// einen Kranken. Geladen laufen Auszahlung und Verbleib gleich.
#[test]
fn kept_empties_and_paid_drinks_survive() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime::at(0, 10, 0), true);
    let homes = &sim.world().resource::<Households>().0;
    let id = homes
        .values()
        .find(|h| h.unit == "b_flat_5")
        .unwrap()
        .members[0];
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let owner = crate::economy::household_account(sim.world(), entity);
    let shop = place(&sim, "kiosk_shop");
    let until = sim.now() + SimTime::TICKS_PER_HOUR;
    assert!(sim.park_agent_for_test(id, shop, until));
    assert!(sim.set_status_for_test(id, "cold", 0.9));
    let hold = |sim: &mut SimWorld, good: &str, qty| {
        let change = ItemChange::Create {
            good: good.into(),
            qty,
            owner: owner.clone(),
            status: ItemStatus::Owned,
            at: ItemLocation::Carried {
                agent: id,
                slot: CarrySlot::Bag,
            },
            reason: CreateReason::Initial,
        };
        let mut items = sim.world_mut().resource_mut::<Items>();
        items.apply(&[change]).unwrap();
    };
    let handling = |sim: &mut SimWorld, task: &str| {
        run_until_found(sim, |world| match step_of(world, id, task) {
            Some((_, _, handles)) => handles.then_some(()),
            None => panic!("`{task}` endet vorher"),
        });
    };
    let done = |sim: &mut SimWorld, task: &str| {
        run_until_found(sim, |world| {
            step_of(world, id, task).is_none().then_some(())
        });
    };

    hold(&mut sim, "beer_empty", 3);
    set_needs(&mut sim, entity, &[("fun", 20.0)]);
    begin_candidate_for_test(sim.world_mut(), id, RETURN_EMPTIES_TASK).unwrap();
    handling(&mut sim, RETURN_EMPTIES_TASK);
    check_reloads(&sim, &registry, "am Automaten", 2);
    let mut loaded = reload(&sim, &registry);
    for sim in [&mut sim, &mut loaded] {
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let before = household_balance(sim.world(), entity).unwrap();
        done(sim, RETURN_EMPTIES_TASK);
        let after = household_balance(sim.world(), entity).unwrap();
        assert_eq!(after - before, city_core::Money(3 * 8));
    }

    let until = sim.now() + SimTime::TICKS_PER_HOUR;
    assert!(sim.park_agent_for_test(id, shop, until));
    hold(&mut sim, "beer", 1);
    set_needs(&mut sim, entity, &[("fun", 20.0)]);
    begin_candidate_for_test(sim.world_mut(), id, FINISH).unwrap();
    check_reloads(&sim, &registry, "volle Flasche in der Tasche", 2);
    handling(&mut sim, FINISH);
    check_reloads(&sim, &registry, "trinkt aus", 2);
    let mut loaded = reload(&sim, &registry);
    for sim in [&mut sim, &mut loaded] {
        done(sim, FINISH);
        assert!(held(sim, id).iter().all(|(good, _)| good != "beer"));
    }
    assert_eq!(held(&loaded, id), held(&sim, id));
    assert!(bytes(&loaded) == bytes(&sim));
}
