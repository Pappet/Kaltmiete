//! Die echten Szenarien aus `scenarios/`, mit Aufzeichnung und allen Ansichten.

use crate::buildings::{
    ChainKind, ChainRow, TempLevel, UnitRef, chain_rows, coldest_room, defect_rows_named,
    temp_chart, unit_rows,
};
use crate::contracts::{
    ContractRow, NoticeBy, SatisfactionState, contracts_view, is_notable, satisfaction_rules,
    tenancy,
};
use crate::economy::{Scope, economy_view};
use crate::history::History;
use crate::setup::{build_world, run_up};
use crate::views::{
    agent_detail, agent_rows, candidate_rows, control_note, day_summary, decision_for_task,
    departed, gantt_day, inventory_overview, known_name, need_series, status_series,
    task_for_decision, task_tooltip,
};
use crate::warnings::{
    Subject, WarningKind, WarningRow, conditions, jump_target, warning_rows, warning_rows_named,
};
use city_content::{Registry, ScenarioDef};
use city_core::{Intent, Money, SimTime};
use city_sim::maintenance::UnitKey;
use city_sim::{DunningStage, EndCause, RentEventKind, SimWorld, object_id};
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
    let name = |id| known_name(sim, history, id);
    defect_rows_named(sim, registry, &name);
    conditions(sim, history);
    for row in warning_rows_named(sim, registry, &history.warnings, None, &name) {
        jump_target(sim, history, &row);
    }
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

/// Nach dem Hauskauf (Notiz 0093) steht der Spieler als Eigentümer da, das Geld zählt nur einmal,
/// und jede Buchung hat ihren Namen.
#[test]
fn player_buys_a_house() {
    let (registry, mut sim) = scenario("hauskauf_29_tage");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let def = ScenarioDef::load(root.join("scenarios/hauskauf_29_tage.ron")).unwrap();
    let mut history = History::start(&mut sim);
    run_up(&mut sim, &mut history, &registry, &def).unwrap();
    let view = economy_view(&sim, &registry, &history, Scope::Total);
    assert_eq!(view.player_house, None);
    history.advance(&mut sim, SimTime::at(7, 8, 5));
    look_at_everything(&sim, &registry, &history);

    let view = economy_view(&sim, &registry, &history, Scope::Total);
    let house = view.player_house.as_ref().unwrap();
    assert_eq!((house.name.as_str(), house.tenants), ("Haus C", 2));
    assert_eq!(house.owed, Money(290_000));
    assert_eq!((house.open, house.rent_arrears), (Money::ZERO, Money::ZERO));
    let seller = view.owners.iter().find(|o| o.key == "mini/landlord_c");
    let seller = seller.unwrap();
    assert!(seller.buildings.is_empty());
    assert_eq!((seller.rent, seller.other), (Money::ZERO, Money(110_000)));
    let groups: Money = view.groups().iter().map(|g| g.balance).sum();
    assert_eq!(groups, view.total);
    for name in ["Hauskauf", "Hausraten", "Kaufnebenkosten", "Grundsteuer"] {
        assert!(view.flows.iter().any(|f| f.category == name), "{name}");
    }
    let units = unit_rows(&sim, &registry);
    let flat = units.iter().find(|u| u.key == unit("mini/c_flat_1"));
    assert!(flat.unwrap().owner.starts_with("Haushalt"));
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
    let chain = chain_rows(&sim, &registry, &history, Some(&unit(FLAT)), 0..29);
    assert!(chain.is_sorted_by_key(|r| r.at));
    let times = |kind: ChainKind, text: &str| times(&chain, kind, &[text]);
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

    // Eine zahlende Wohnung hat für dieselben Zahltage keine Zeile: Eine voll
    // gezahlte Miete steht nicht in der Kette.
    let contracts = contracts_view(&sim, &registry, &history).active;
    let is_rent = |c: &ContractRow| {
        let mine = history.rent.iter().filter(|e| e.contract == c.id);
        let paid: Vec<_> = mine.map(|e| is_notable(&e.kind)).collect();
        paid.len() >= 4 && !paid.contains(&true)
    };
    let quiet: Vec<_> = contracts.iter().filter(|c| is_rent(c)).collect();
    assert!(!quiet.is_empty(), "{:#?}", history.rent);
    for contract in quiet {
        let key = UnitRef::Unit(contract.unit.clone());
        let chain = chain_rows(&sim, &registry, &history, Some(&key), 0..29);
        assert!(
            chain.iter().all(|r| r.kind != ChainKind::Rent),
            "{chain:#?}"
        );
    }
    let all = chain_rows(&sim, &registry, &history, None, 0..29);
    assert!(all.iter().all(|r| !r.text.is_empty()), "{all:#?}");

    // Beim Eigentümer steht die einbehaltene Kaution getrennt von der Miete.
    let view = economy_view(&sim, &registry, &history, Scope::Day(28));
    let owner = view.owners.iter().find(|o| o.key == row.landlord).unwrap();
    assert_eq!(owner.deposits_kept, end.from_deposit);
    assert!(owner.deposits_kept.is_positive());
    assert_eq!(owner.other, Money::ZERO);
}

fn unit(key: &str) -> UnitRef {
    UnitRef::Unit(UnitKey(key.into()))
}

/// Zeiten der Zeilen dieser Art, deren Text alle Teile enthält.
fn times(chain: &[ChainRow], kind: ChainKind, parts: &[&str]) -> Vec<SimTime> {
    let hits = chain
        .iter()
        .filter(|r| r.kind == kind && parts.iter().all(|part| r.text.contains(part)));
    hits.map(|r| r.at).collect()
}

/// „Heizungsausfall“: Ausfall, Auskühlung, Meldung, Erkältung, Krankmeldung,
/// Reparatur, Genesung und Lohnausfall stehen in der Kette der Wohnung. Geprüft
/// werden Paare aus Ursache und Wirkung; die Meldung liegt zum Beispiel vor der
/// Auskühlung.
#[test]
fn heating_failure_chain_with_cold() {
    /// Ende des Szenarios.
    const DAYS: u64 = 9;
    let (registry, mut sim) = scenario("heizungsausfall");
    let (_, mut plain) = scenario("heizungsausfall");
    let mut history = History::start(&mut sim);
    let flat = unit("mini/c_flat_1");
    let ill =
        |chain: &[ChainRow], name: &str| times(chain, ChainKind::Illness, &[name, "erkältet"]);
    let well = |chain: &[ChainRow], name: &str| times(chain, ChainKind::Recovery, &[name]);

    let mut seen_sick = false;
    let mut chain = Vec::new();
    for day in 1..=DAYS {
        let end = SimTime::at(day, 0, 0);
        advance_and_look((&registry, &mut sim, &mut history), &mut plain, end);
        chain = chain_rows(&sim, &registry, &history, Some(&flat), 0..day);
        // Bewohnerliste und Kette sagen dasselbe.
        for row in agent_rows(&sim, &registry) {
            let home = history.agents[&row.id].home.as_ref();
            if home.map(|h| UnitRef::Unit(h.unit.clone())) != Some(flat.clone()) {
                continue;
            }
            let running = ill(&chain, &row.name).len() - well(&chain, &row.name).len();
            let shown = row.status.iter().filter(|s| s.id == "cold").count();
            assert_eq!(shown, running, "{} {end}: {chain:#?}", row.name);
            let notes = times(&chain, ChainKind::Illness, &[&row.name, "meldet sich"]);
            assert!(!row.sick || !notes.is_empty(), "{} {end}", row.name);
            seen_sick |= row.sick;
        }
        let colds = times(&chain, ChainKind::Illness, &["erkältet"]).len();
        let healthy = colds > 0 && colds == times(&chain, ChainKind::Recovery, &[]).len();
        let unpaid = times(&chain, ChainKind::Illness, &["fehlt Lohn"]);
        if healthy && !unpaid.is_empty() {
            break;
        }
    }
    assert!(seen_sick, "niemand als krankgemeldet gezeigt");

    let first = |kind: ChainKind, parts: &[&str]| -> SimTime {
        let at = times(&chain, kind, parts).first().copied();
        at.unwrap_or_else(|| panic!("{parts:?} fehlt: {chain:#?}"))
    };
    let radiator = "c_flat_1_radiator";
    let failure = first(ChainKind::Failure, &[radiator, "ab Start kaputt"]);
    let report = first(ChainKind::Report, &[radiator]);
    let order = first(ChainKind::Order, &[radiator, "vergeben"]);
    let repair = first(ChainKind::Repair, &[radiator]);
    let cold = first(ChainKind::Cooling(TempLevel::Cold), &["unter 16 °C"]);
    let warm = times(&chain, ChainKind::Warming(TempLevel::Warm), &["18 °C"]);
    let outbreak = first(ChainKind::Illness, &["erkältet"]);
    assert!(failure < cold && cold < repair, "{chain:#?}");
    assert!(failure < report && report < order, "{chain:#?}");
    assert!(order < repair, "{chain:#?}");
    assert!(warm.iter().any(|&at| repair < at), "{chain:#?}");
    assert!(cold < outbreak && outbreak < repair, "{chain:#?}");

    // Je Bewohner: Jede Erkältung endet, und jede Krankmeldung fällt in eine.
    let (mut noted, mut starts) = (0, 0);
    for agent in history.agents.values() {
        let name = agent.name.as_str();
        let (from, to) = (ill(&chain, name), well(&chain, name));
        if from.is_empty() {
            continue;
        }
        let spans: Vec<_> = agent.status.iter().filter(|s| s.status == "cold").collect();
        assert_eq!(from, spans.iter().map(|s| s.since).collect::<Vec<_>>());
        let ends: Vec<_> = spans.iter().filter_map(|s| s.end).collect();
        assert_eq!(to, ends, "{name}: {chain:#?}");
        assert_eq!(from.len(), to.len(), "{name}: {chain:#?}");
        let within = |at: SimTime| from.iter().zip(&to).any(|(&a, &b)| a < at && at < b);
        let notes = times(&chain, ChainKind::Illness, &[name, "meldet sich"]);
        assert!(notes.iter().all(|&at| within(at)), "{name}: {chain:#?}");
        // Wer Schichten verpasst hat, dem fehlt danach Lohn.
        for lost in times(&chain, ChainKind::Illness, &[name, "fehlt Lohn"]) {
            assert!(notes.iter().any(|&at| at < lost), "{name}: {chain:#?}");
            noted += 1;
        }
        starts += from.len();
    }
    assert!(noted > 0, "kein Lohnausfall: {chain:#?}");
    // Alle Erkältungen gehören Bewohnern dieser Wohnung und kommen von dort.
    let here = times(&chain, ChainKind::Illness, &["(Kälte in c_flat_1"]);
    assert_eq!(here.len(), starts, "{chain:#?}");
}

/// „Vernachlässigter Mangel“, Abnahme #60: Die Warnung kommt nach 72 Stunden,
/// also ab dem vierten Tag. Danach kündigt der Mieter und zieht aus; Termine
/// nennt der Vertrag. Alle Namen und Verläufe bleiben danach stehen.
#[test]
fn neglected_scenario_warns_from_day_four() {
    const FLAT: &str = "mini/c_flat_1";
    let (registry, mut sim) = scenario("vernachlaessigter_mangel");
    let (_, mut plain) = scenario("vernachlaessigter_mangel");
    let mut history = History::start(&mut sim);
    let flat = unit(FLAT);
    let mut see = |sim: &mut SimWorld, history: &mut History, end: SimTime| {
        advance_and_look((&registry, sim, history), &mut plain, end);
    };
    let old_defects = |sim: &SimWorld, history: &History| -> Vec<WarningRow> {
        let mut rows = warning_rows(sim, &registry, &history.warnings, None);
        rows.retain(|r| r.kind == WarningKind::OldDefect);
        rows
    };
    let chain = |sim: &SimWorld, history: &History| {
        chain_rows(sim, &registry, history, Some(&flat), 0..sim.now().day() + 1)
    };

    see(&mut sim, &mut history, SimTime::at(3, 0, 0));
    assert_eq!(old_defects(&sim, &history), []);
    let raised = SimTime::at(3, 0, 10);
    see(&mut sim, &mut history, raised);
    let warnings = old_defects(&sim, &history);
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:#?}");
    };
    let radiator = Subject::Object(object_id("mini", "c_flat_1_radiator"));
    assert_eq!(warning.subject, radiator);
    assert_eq!((warning.since, warning.raised), (SimTime::ZERO, raised));
    assert_eq!((warning.ended, warning.unit.as_ref()), (None, Some(&flat)));

    // Tag für Tag bis zur Kündigung.
    let (row, notice) = loop {
        let view = contracts_view(&sim, &registry, &history);
        let row = view.active.into_iter().find(|r| r.unit.0 == FLAT).unwrap();
        if let Some(notice) = row.notice {
            break (row, notice);
        }
        let next = SimTime::at(sim.now().day() + 1, 12, 0);
        assert!(next.day() < 21, "keine Kündigung: {row:#?}");
        see(&mut sim, &mut history, next);
    };
    assert_eq!(notice.by, NoticeBy::Tenant);
    assert!(raised < notice.at && notice.at < notice.moves_out_at);
    assert!(row.last_charge.unwrap().reduction.is_positive());
    let before = tenancy(&sim, &registry, &history, &flat).unwrap();
    let SatisfactionState::Rated {
        value_milli,
        low_days,
        ..
    } = before.satisfaction
    else {
        panic!("{before:#?}");
    };
    let rules = satisfaction_rules(&sim);
    assert!(value_milli < rules.notice_below * 1000, "{before:#?}");
    assert!(low_days >= rules.notice_after_days, "{before:#?}");
    let report = |chain: &[ChainRow]| -> ChainRow {
        let row = chain.iter().find(|r| r.kind == ChainKind::Report);
        row.unwrap_or_else(|| panic!("keine Meldung: {chain:#?}"))
            .clone()
    };
    let reported = report(&chain(&sim, &history));
    assert!(row.tenants.iter().all(|(_, _, here)| *here));
    let by_tenant = |(_, name, _): &(_, String, _)| reported.text.contains(name.as_str());
    assert!(row.tenants.iter().any(by_tenant), "{}", reported.text);

    // Nach dem Auszug und einen Tag später, wenn niemand mehr da ist.
    let out = notice.moves_out_at;
    for end in [
        out + 10 * SimTime::TICKS_PER_MINUTE,
        out + SimTime::TICKS_PER_DAY,
    ] {
        see(&mut sim, &mut history, end);
        let view = contracts_view(&sim, &registry, &history);
        assert!(view.active.iter().all(|r| r.unit.0 != FLAT));
        let gone = view.ended.iter().find(|r| r.unit.0 == FLAT).unwrap();
        let ended = gone.end.unwrap();
        assert_eq!((ended.at, ended.cause), (out, EndCause::TenantNotice));
        let names = |row: &ContractRow, here| {
            let names = row.tenants.iter().map(|t| (t.0, t.1.clone(), here));
            names.collect::<Vec<_>>()
        };
        assert_eq!(gone.tenants, names(&row, false));
        let after = tenancy(&sim, &registry, &history, &flat).unwrap();
        assert_eq!(after.satisfaction, SatisfactionState::Ended);

        let chain = chain(&sim, &history);
        assert_eq!(report(&chain), reported);
        let by_tenant = times(&chain, ChainKind::Notice, &["durch den Mieter"]);
        assert_eq!(by_tenant, [notice.at], "{chain:#?}");
        assert!(!times(&chain, ChainKind::Rent, &["gemindert"]).is_empty());
        let mut parts = vec!["ausgezogen"];
        parts.extend(row.tenants.iter().map(|(_, name, _)| name.as_str()));
        let moved = times(&chain, ChainKind::MoveOut, &parts);
        assert_eq!(moved, [out], "{chain:#?}");
        for (id, name, _) in &row.tenants {
            let gone = departed(&history, *id).unwrap();
            assert_eq!((&gone.name, gone.left), (name, out));
            assert_eq!(gone.unit, Some(UnitKey(FLAT.into())));
            let agent = &history.agents[id];
            assert!(agent.status.iter().all(|s| s.end.is_some()));
            // Am Tag nach dem Auszug steht kein Tagesplan mehr.
            let day = sim.now().day();
            let plan = gantt_day(agent.plans.get(&day), &agent.tasks, day, gone.left).plan;
            assert_eq!(plan.is_empty(), day > out.day(), "{name} {end}");
        }
        // Der Mangel bleibt offen, die Warnung dieselbe.
        let mut warnings = old_defects(&sim, &history);
        warnings.retain(|r| r.subject == radiator);
        assert_eq!(warnings.len(), 1, "{warnings:#?}");
        assert_eq!((warnings[0].raised, warnings[0].ended), (raised, None));
    }
}

/// Der Spieler im Autopilot: Der Kopf nennt, wer ihn steuert, jeder Task hat seine
/// Entscheidung, und die Kandidatentabelle erklärt jede Wahl. Von Hand kommt keine dazu.
#[test]
fn autopilot_explains_every_choice() {
    let (registry, mut sim) = scenario("autopilot_8_tage");
    let mut history = History::start(&mut sim);
    let id = sim.player().unwrap();
    let day = SimTime::at(1, 0, 0);
    history.advance(&mut sim, day);
    let note = |sim: &SimWorld| control_note(sim, id);
    assert_eq!(note(&sim).unwrap(), "Autopilot seit Tag 1 00:00");
    let resident = history.agents.keys().find(|&&other| other != id).unwrap();
    assert_eq!(control_note(&sim, *resident), None);

    let agent = &history.agents[&id];
    assert!(agent.tasks.len() >= 5, "{}", agent.tasks.len());
    for (i, task) in agent.tasks.iter().enumerate() {
        let decision = decision_for_task(&agent.decisions, task).expect("Entscheidung zum Task");
        let decision = &agent.decisions[decision];
        assert_eq!(task_for_decision(&agent.tasks, decision), Some(i));
    }
    let mut chosen = 0;
    for decision in agent.decisions.iter().filter(|d| d.chosen.is_some()) {
        let rows = candidate_rows(decision, |id| id.to_string(), |id| id.to_string());
        let picked: Vec<_> = rows.iter().filter(|r| r.chosen).collect();
        assert_eq!(picked.len(), 1);
        assert!(picked[0].share > 0.0, "{decision:?}");
        chosen += 1;
    }
    assert!(chosen >= 5, "{chosen}");
    look_at_everything(&sim, &registry, &history);

    sim.push_intent(sim.now(), Intent::SetAutopilot(false))
        .unwrap();
    history.advance(&mut sim, day + SimTime::TICKS_PER_HOUR);
    assert_eq!(note(&sim).unwrap(), "von Hand gesteuert");
    let last = history.agents[&id].decisions.last().unwrap();
    assert!(last.at < day, "{last:?}");
}
