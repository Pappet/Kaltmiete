//! Die echten Szenarien aus `scenarios/`, mit Aufzeichnung und allen Ansichten.

use crate::buildings::{
    ChainKind, UnitRef, chain_rows, coldest_room, defect_rows_named, temp_chart, unit_rows,
};
use crate::contracts::{ContractRow, NoticeBy, SatisfactionState, contracts_view, tenancy};
use crate::economy::{Scope, economy_view};
use crate::history::History;
use crate::setup::build_world;
use crate::views::{
    agent_detail, agent_rows, day_summary, departed, gantt_day, inventory_overview, known_name,
    need_series, status_series, task_tooltip,
};
use crate::warnings::{conditions, warning_rows};
use city_content::{Registry, ScenarioDef};
use city_core::{Money, SimTime};
use city_sim::maintenance::UnitKey;
use city_sim::{DunningStage, EndCause, RentEventKind, SimWorld};
use std::path::PathBuf;

/// Welt aus `scenarios/<name>.ron`.
pub(super) fn scenario(name: &str) -> (Registry, SimWorld) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ScenarioDef::load(root.join(format!("scenarios/{name}.ron"))).unwrap();
    let mut registry = super::registry();
    scenario.apply(&mut registry).unwrap();
    let sim = build_world(&registry, &scenario).unwrap();
    (registry, sim)
}

/// Rechnet jede Ansicht einmal, auch für Weggezogene. Keine darf abbrechen.
pub(super) fn look_at_everything(sim: &SimWorld, registry: &Registry, history: &History) {
    let day = sim.now().day();
    for scope in [Scope::Day(day), Scope::Total] {
        economy_view(sim, registry, history, scope).groups();
    }
    let contracts = contracts_view(sim, registry, history);
    let units = unit_rows(sim, registry);
    for unit in &units {
        if let Some(room) = coldest_room(unit) {
            temp_chart(sim, history, room.place, unit.heated, day);
        }
        chain_rows(sim, registry, history, Some(&unit.key), day..day + 1);
        // Jede Einheit mit Vertrag hat ein Mietverhältnis, sonst keine.
        let here = tenancy(sim, registry, history, &unit.key);
        let mut rows = contracts.active.iter().chain(&contracts.ended);
        let listed = rows.find(|c| UnitRef::Unit(c.unit.clone()) == unit.key);
        assert_eq!(here.as_ref().map(|t| &t.contract), listed);
        if let Some(here) = here {
            let ended = here.satisfaction == SatisfactionState::Ended;
            assert_eq!(ended, here.contract.end.is_some());
        }
    }
    chain_rows(sim, registry, history, None, 0..day + 1);
    defect_rows_named(sim, registry, &|id| known_name(sim, history, id));
    conditions(sim, history);
    warning_rows(sim, registry, &history.warnings, None);
    inventory_overview(sim, registry);
    agent_rows(sim, registry);
    for (&id, agent) in &history.agents {
        let detail = agent_detail(sim, registry, id);
        assert_eq!(detail.is_none(), agent.left.is_some(), "{id}");
        let gone = departed(history, id);
        assert_eq!(gone.map(|d| d.left), agent.left, "{id}");
        // Nur der Spieler hat keinen Namen.
        let unnamed = known_name(sim, history, id) == id.to_string();
        assert_eq!(unnamed, sim.player() == Some(id), "{id}");
        let now = agent.until(sim.now());
        for day in [0, now.day(), day] {
            day_summary(agent, day, now);
            gantt_day(agent.plans.get(&day), &agent.tasks, day, now);
            need_series(&agent.needs, day);
            status_series(agent, registry, day, now, None);
        }
        if let Some(task) = agent.tasks.last() {
            task_tooltip(task, sim, now);
        }
    }
}

/// Rückt bis `end` vor, sieht sich alles an und vergleicht den Hash mit einem
/// Lauf ohne Monitor.
fn advance_and_look(
    (registry, sim, history): (&Registry, &mut SimWorld, &mut History),
    plain: &mut SimWorld,
    end: SimTime,
) {
    history.advance(sim, end);
    look_at_everything(sim, registry, history);
    plain.run_until(end, true);
    assert_eq!(sim.state_hash(), plain.state_hash(), "{end}");
}

/// „Zahlungsunfähiger Mieter“: Zeile und Kette zeigen jede Mahnstufe bis zur
/// Räumung zu den Fristen aus `balance.ron`, danach bleibt der Mieter mit
/// Namen stehen.
#[test]
fn insolvent_tenant_goes_through_all_stages() {
    const FLAT: &str = "mini/a_flat_4";
    let (registry, mut sim) = scenario("zahlungsunfaehiger_mieter");
    let (_, mut plain) = scenario("zahlungsunfaehiger_mieter");
    let mut history = History::start(&mut sim);
    let at = |day| SimTime::at(day, 8, 0);
    let mut see = |sim: &mut SimWorld, day| -> ContractRow {
        let end = SimTime::at(day, 8, 10);
        advance_and_look((&registry, sim, &mut history), &mut plain, end);
        let view = contracts_view(sim, &registry, &history);
        assert_eq!(view.summary.active + view.summary.ended, 13);
        // Er hat als Einziger einen Rückstand und steht deshalb oben.
        let rows = if day < 28 { &view.active } else { &view.ended };
        assert_eq!(rows[0].unit.0, FLAT);
        assert_eq!(view.summary.in_arrears, usize::from(day < 28));
        rows[0].clone()
    };
    let stage = |row: &ContractRow| (row.dunning, row.notice.is_some(), row.end.is_some());

    let row = see(&mut sim, 7);
    let tenants = row.tenants.clone();
    let [(tenant, name, true)] = tenants.as_slice() else {
        panic!("{tenants:?}");
    };
    assert_eq!(stage(&row), (DunningStage::None, false, false));
    assert_eq!(row.overdue_since, Some(at(7)));
    assert_eq!(row.arrears, row.last_charge.unwrap().total());
    assert_eq!(row.last_charge.unwrap().due, at(7));

    let row = see(&mut sim, 8);
    assert_eq!(stage(&row), (DunningStage::Reminder, false, false));
    let row = see(&mut sim, 14);
    assert_eq!(stage(&row), (DunningStage::SecondReminder, false, false));
    let row = see(&mut sim, 21);
    assert_eq!(stage(&row), (DunningStage::Terminated, true, false));
    let notice = row.notice.unwrap();
    assert_eq!(
        (notice.by, notice.at, notice.moves_out_at),
        (NoticeBy::Landlord, at(21), at(28))
    );
    assert_eq!(row.overdue_since, Some(at(7)));
    let owed = row.arrears;

    let row = see(&mut sim, 28);
    assert_eq!(stage(&row), (DunningStage::Terminated, true, true));
    let end = row.end.unwrap();
    assert_eq!((end.at, end.cause), (at(28), EndCause::Eviction));
    assert!(row.arrears.is_positive() && owed.is_positive());
    assert_eq!(row.arrears, end.from_deposit + end.written_off);
    assert_eq!(row.tenants, [(*tenant, name.clone(), false)]);
    let gone = &history.agents[tenant];
    assert_eq!((gone.left, &gone.name), (Some(at(28)), name));

    // Dieselben Zeiten in der Kette der Einheit, jede Stufe genau einmal.
    let flat = UnitRef::Unit(UnitKey(FLAT.into()));
    let chain = chain_rows(&sim, &registry, &history, Some(&flat), 0..29);
    assert!(chain.is_sorted_by_key(|r| r.at));
    let times = |kind: ChainKind, text: &str| -> Vec<SimTime> {
        let hits = chain
            .iter()
            .filter(|r| r.kind == kind && r.text.contains(text));
        hits.map(|r| r.at).collect()
    };
    let unpaid = times(ChainKind::Rent, "0,00 € von");
    assert_eq!(unpaid.first(), Some(&at(7)), "{chain:#?}");
    for (kind, text, day) in [
        (ChainKind::Dunning, "1. Mahnung", 8),
        (ChainKind::Dunning, "2. Mahnung", 14),
        (ChainKind::Notice, "Vermieter", 21),
        (ChainKind::MoveOut, "geräumt", 28),
    ] {
        assert_eq!(times(kind, text), [at(day)], "{text}: {chain:#?}");
    }
    let moved = chain.iter().find(|r| r.kind == ChainKind::MoveOut).unwrap();
    assert!(moved.text.contains(name.as_str()), "{}", moved.text);
    // Nachzahlungen erklären, warum der Rückstand zwischen den Stufen sinkt.
    let late = |kind: &RentEventKind| matches!(kind, RentEventKind::PaidLate { .. });
    let paid_late = history.rent.iter().filter(|e| late(&e.kind)).count();
    assert!(paid_late > 0);
    assert_eq!(times(ChainKind::Rent, "nachgezahlt").len(), paid_late);

    // Beim Eigentümer steht die einbehaltene Kaution getrennt von der Miete.
    let view = economy_view(&sim, &registry, &history, Scope::Day(28));
    let owner = view.owners.iter().find(|o| o.key == row.landlord).unwrap();
    assert_eq!(owner.deposits_kept, end.from_deposit);
    assert!(owner.deposits_kept.is_positive());
    assert_eq!(owner.other, Money::ZERO);
}
