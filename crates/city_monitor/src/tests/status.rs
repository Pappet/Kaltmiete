//! Zufriedenheit und Status-Effekte.

use super::scenarios::look_at_everything;
use super::{mini, registry, task};
use crate::buildings::{ChainKind, UnitRef, chain_rows};
use crate::contracts::{
    SatisfactionState, Tenancy, contracts_view, low_days_text, part_rows, satisfaction_note,
    satisfaction_rules, satisfaction_state, tenancy,
};
use crate::history::{AgentHistory, History};
use crate::views::*;
use city_content::SatisfactionBalance;
use city_core::{AgentId, Money, PlaceId, SimTime};
use city_sim::maintenance::UnitKey;
use city_sim::satisfaction::{SatisfactionParts, TenantSatisfaction};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveStatus, EndCause, PlaceIndex, RentEvent, RentEventKind, SickLeave, SimWorld,
    StatusEffects, StatusEvent, StatusEventKind, StatusSource,
};
use std::collections::BTreeSet;

fn at(day: u64, hour: u64, minute: u64) -> SimTime {
    SimTime::at(day, hour, minute)
}

fn unit(key: &str) -> UnitRef {
    UnitRef::Unit(UnitKey(key.into()))
}

fn started(status: &str, intensity: f32, source: StatusSource) -> StatusEventKind {
    StatusEventKind::Started {
        status: status.into(),
        intensity,
        source,
    }
}

fn ended(status: &str, since: SimTime) -> StatusEventKind {
    StatusEventKind::Ended {
        status: status.into(),
        since,
    }
}

/// `StatusEffects` mit einem laufenden Effekt.
fn effects(status: &str, since: SimTime, intensity: f32, sick_note: bool) -> StatusEffects {
    let active = ActiveStatus {
        intensity,
        remaining: 1,
        since,
        source: StatusSource::Test,
        sick_note,
        asleep: false,
    };
    StatusEffects {
        active: [(status.to_owned(), active)].into(),
        ..StatusEffects::default()
    }
}

/// Jetzige Effekte eines Bewohners in der Simulation.
fn live(sim: &SimWorld, id: AgentId) -> Option<&StatusEffects> {
    let entity = sim.world().resource::<AgentIndex>().0.get(&id)?;
    sim.world().get::<StatusEffects>(*entity)
}

fn row(sim: &SimWorld, id: AgentId) -> AgentRow {
    let rows = agent_rows(sim, &registry());
    rows.into_iter().find(|r| r.id == id).unwrap()
}

/// Der Spieler hat einen Vertrag, aber nie einen Wert, und das steht da. Nach seinem
/// Auszug gilt der beendete Vertrag wie bei allen.
#[test]
fn player_is_not_rated() {
    let registry = registry();
    let mut sim = mini(&registry);
    let start = city_content::PlayerStartDef::default();
    sim.spawn_player(&registry, "mini", &start).unwrap();
    let mut history = History::start(&mut sim);
    const FLAT: &str = "mini/a_flat_2";
    let of = |sim: &SimWorld, history: &History, key: &str| {
        tenancy(sim, &registry, history, &unit(key)).unwrap()
    };
    let note = |sim: &SimWorld, history: &History, key: &str| {
        satisfaction_note(&of(sim, history, key).satisfaction)
    };
    assert_eq!(
        note(&sim, &history, "mini/a_flat_4"),
        Some("Zufriedenheit: ab der ersten Bewertung am Morgen")
    );
    for time in [at(0, 3, 50), at(0, 5, 20), at(1, 5, 20)] {
        history.advance(&mut sim, time);
        let here = of(&sim, &history, FLAT);
        assert_eq!(here.satisfaction, SatisfactionState::NotRated);
        assert_eq!(here.contract.satisfaction_milli, None);
        assert_eq!(
            note(&sim, &history, FLAT),
            Some("Zufriedenheit: wird beim Spieler nicht bewertet")
        );
        look_at_everything(&sim, &registry, &history);
    }
    assert_eq!(
        note(&sim, &history, "mini/a_flat_4"),
        None,
        "hat einen Wert"
    );

    assert!(sim.despawn_agent(sim.player().unwrap()));
    let gone = of(&sim, &history, FLAT);
    assert_eq!(gone.satisfaction, SatisfactionState::Ended);
    assert_eq!(gone.contract.end.unwrap().cause, EndCause::Dissolved);
}

/// Ohne Vertrag nichts, vor dem ersten Morgen offen, danach mit Wert, ab dem
/// zweiten Morgen mit Teilfaktoren, nach dem Ende keine Zufriedenheit mehr.
#[test]
fn satisfaction_has_three_states() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let of = |sim: &SimWorld, history: &History, key: &str| -> Option<Tenancy> {
        tenancy(sim, &registry, history, &unit(key))
    };
    const FLAT: &str = "mini/a_flat_4";

    history.advance(&mut sim, at(0, 3, 50));
    let pending = of(&sim, &history, FLAT).unwrap();
    assert_eq!(pending.satisfaction, SatisfactionState::Pending);
    assert_eq!(pending.contract.unit.0, FLAT);

    history.advance(&mut sim, at(0, 5, 20));
    let first = of(&sim, &history, FLAT).unwrap().satisfaction;
    let rules = satisfaction_rules(&sim);
    assert_eq!(
        first,
        SatisfactionState::Rated {
            value_milli: rules.start * 1000,
            low_days: 0,
            parts: None,
        }
    );

    history.advance(&mut sim, at(1, 5, 20));
    let second = of(&sim, &history, FLAT).unwrap();
    let id = second.contract.id;
    let SatisfactionState::Rated {
        value_milli,
        parts: Some(parts),
        ..
    } = second.satisfaction
    else {
        panic!("{second:#?}");
    };
    assert_eq!(value_milli, sim.satisfaction().0[&id].value_milli);
    assert_eq!(Some(value_milli), second.contract.satisfaction_milli);
    assert_eq!(parts, sim.satisfaction_details().0[&id]);
    assert_eq!(parts.at.day(), 1);
    // Hier können Werte gleich sein, deshalb noch einmal mit lauter
    // verschiedenen.
    let parts = SatisfactionParts {
        objects: 11_000,
        temperature: 22_000,
        reaction: 33_000,
        ..parts
    };
    let weights = SatisfactionBalance {
        weight_objects: 1,
        weight_temperature: 2,
        weight_reaction: 3,
        ..rules
    };
    assert_eq!(
        part_rows(&parts, &weights).map(|p| (p.label, p.value_milli, p.weight)),
        [
            ("Pflichtobjekte", 11_000, 1),
            ("Temperatur", 22_000, 2),
            ("Reaktionszeit", 33_000, 3),
        ]
    );

    // Dieselbe Zeile wie in der Vertragsansicht, für jede vermietete Einheit.
    let view = contracts_view(&sim, &registry, &history);
    for contract in &view.active {
        let here = of(&sim, &history, &contract.unit.0).unwrap();
        assert_eq!(here.contract, *contract);
    }
    // Leere Wohnung, Laden und Straße haben keinen Vertrag.
    for key in ["mini/a_flat_2", "mini/bakery"] {
        assert_eq!(of(&sim, &history, key), None, "{key}");
    }
    let street = UnitRef::Outside("mini".into());
    assert_eq!(tenancy(&sim, &registry, &history, &street), None);

    // Nach dem Auszug gilt der beendete Vertrag, mit den früheren Mietern.
    assert!(sim.force_eviction_for_test(id, at(1, 8, 0)));
    history.advance(&mut sim, at(1, 8, 10));
    let gone = of(&sim, &history, FLAT).unwrap();
    assert_eq!(gone.satisfaction, SatisfactionState::Ended);
    assert_eq!(gone.contract.end.unwrap().cause, EndCause::Eviction);
    assert_eq!(gone.contract.satisfaction_milli, None);
    assert!(
        gone.contract
            .tenants
            .iter()
            .all(|(_, name, here)| { !name.is_empty() && !here })
    );
    look_at_everything(&sim, &registry, &history);

    // Wie nach dem Laden: ein Wert ohne Teilfaktoren, dazu die Grenze.
    let low = TenantSatisfaction {
        value_milli: 24_960,
        low_days: 3,
        cool_seen: 0,
    };
    assert_eq!(
        satisfaction_state(false, false, Some(&low), None),
        SatisfactionState::Rated {
            value_milli: 24_960,
            low_days: 3,
            parts: None,
        }
    );
    let (after, below) = (rules.notice_after_days, rules.notice_below);
    for (days, text) in [
        (3, format!("3 von {after} Tagen unter {below}")),
        (after, format!("{after} von {after} Tagen unter {below}")),
        (
            after + 1,
            format!("{} Tage unter {below}, Kündigung nach {after}", after + 1),
        ),
    ] {
        assert_eq!(low_days_text(days, &rules), text);
    }
}

/// Filter und Suche nach Status-Effekt. Krankgemeldet ist erst, wer sich vor der
/// Schicht krankmeldet, gleich wie stark der Effekt ist.
#[test]
fn status_filter_and_sick_note() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(0, 20, 0));
    let rows = agent_rows(&sim, &registry);
    let mut commuters = rows
        .iter()
        .filter(|r| r.role.as_deref() == Some("commuter"));
    let sick = commuters.next().unwrap().id;
    let tired = rows.iter().map(|r| r.id).find(|&id| id != sick).unwrap();
    assert!(sim.set_status_for_test(sick, "cold", 0.9));
    assert!(sim.set_status_for_test(tired, "exhaustion", 1.0));

    let rows = agent_rows(&sim, &registry);
    let hits = |rows: &[AgentRow], filter: &AgentFilter| -> Vec<AgentId> {
        assert!(filter.is_active());
        let hits = rows.iter().filter(|r| filter.matches(r));
        hits.map(|r| r.id).collect()
    };
    let by_status = |status: &str| AgentFilter {
        status: Some(status.into()),
        ..AgentFilter::default()
    };
    let search = |text: &str| AgentFilter {
        text: text.into(),
        ..AgentFilter::default()
    };
    let sick_only = AgentFilter {
        sick_only: true,
        ..AgentFilter::default()
    };
    assert_eq!(hits(&rows, &by_status("cold")), [sick]);
    assert_eq!(hits(&rows, &by_status("exhaustion")), [tired]);
    assert_eq!(hits(&rows, &search("ERKÄLTUNG")), [sick]);
    assert_eq!(hits(&rows, &search("erschöpf")), [tired]);
    let cell = &row(&sim, sick).status[0];
    assert_eq!(
        (cell.id.as_str(), cell.name.as_str(), cell.intensity),
        ("cold", "Erkältung", 0.9)
    );
    // Zusammen mit den anderen Filtern.
    let mut both = by_status("cold");
    both.role = Some("commuter".into());
    assert_eq!(hits(&rows, &both), [sick]);
    both.role = Some("baker".into());
    assert_eq!(hits(&rows, &both), []);

    // Starke Erkältung, aber noch keine Krankmeldung.
    assert!(!row(&sim, sick).sick);
    assert_eq!(hits(&rows, &sick_only), []);
    let noted = |history: &History| {
        let note = |e: &&StatusEvent| matches!(e.kind, StatusEventKind::SickNote { .. });
        history.status.iter().filter(note).any(|e| e.agent == sick)
    };
    while !noted(&history) {
        assert!(sim.now() < at(1, 12, 0), "keine Krankmeldung");
        assert!(!row(&sim, sick).sick);
        let next = sim.now() + 10 * SimTime::TICKS_PER_MINUTE;
        history.advance(&mut sim, next);
    }
    let rows = agent_rows(&sim, &registry);
    assert_eq!(hits(&rows, &sick_only), [sick]);
    assert_eq!(hits(&rows, &search("krankgemeldet")), [sick]);

    // Ohne Welt: Meldung unter der Schwelle, Effekt vorbei und Tag noch offen,
    // Tag vorbei.
    let since = at(0, 20, 0);
    assert!(is_sick(Some(&effects("cold", since, 0.1, true)), None, 5));
    assert!(!is_sick(Some(&effects("cold", since, 1.0, false)), None, 5));
    let leave = SickLeave {
        days: BTreeSet::from([3, 5]),
    };
    assert!(is_sick(None, Some(&leave), 4));
    assert!(is_sick(None, Some(&leave), 5));
    assert!(!is_sick(None, Some(&leave), 6));
    assert!(!is_sick(None, None, 0));
}

/// Der Verlauf beginnt mit dem Effekt, folgt den Rasterwerten und reicht bis zum
/// jetzigen Wert; er endet mit ihm, geht über Mitternacht weiter, und auch ein
/// kurzer Effekt hat eine Strecke.
#[test]
fn status_series_follows_the_effect() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(0, 22, 3));
    let id = *history.agents.keys().next().unwrap();
    assert!(sim.set_status_for_test(id, "cold", 0.5));
    let now = at(1, 1, 7);
    history.advance(&mut sim, now);

    let agent = &history.agents[&id];
    let [span] = agent.status.as_slice() else {
        panic!("{:#?}", agent.status);
    };
    assert_eq!((span.since, span.end), (at(0, 22, 3), None));
    assert_eq!(span.samples[0], (at(0, 22, 3), 0.5));
    // 22:10 bis 01:00 alle zehn Minuten.
    assert_eq!(span.samples.len(), 1 + 18);
    assert_eq!(span.samples[1].0, at(0, 22, 10));

    let current = live(&sim, id);
    let of_day = |day| status_series(agent, &registry, day, now, current);
    let [evening] = of_day(0).try_into().unwrap();
    assert_eq!(evening.name, "Erkältung");
    let from = registry.status_effects["cold"].sick_leave_from.unwrap();
    assert_eq!(evening.sick_from, Some(from * 100.0));
    let [run] = evening.runs.as_slice() else {
        panic!("{evening:#?}");
    };
    assert_eq!(run[0], (1323.0, 50.0));
    assert_eq!(run.last().unwrap().0, 1440.0);
    let [night] = of_day(1).try_into().unwrap();
    let run = &night.runs[0];
    assert_eq!(run[0].0, 0.0);
    let (minute, value) = *run.last().unwrap();
    assert_eq!(minute, 67.0);
    assert_eq!(value, current.unwrap().active["cold"].intensity * 100.0);
    // Ohne den jetzigen Wert bis zum letzten Rasterpunkt.
    let [recorded] = status_series(agent, &registry, 1, now, None)
        .try_into()
        .unwrap();
    assert_eq!(recorded.runs[0].last().unwrap().0, 60.0);
    assert_eq!(of_day(2), []);

    // Zwei kurze Effekte an einem Tag, einer genau bis Mitternacht.
    let mut history = History::default();
    let agent = AgentId(1);
    let mut say = |at, kind| history.apply_status(StatusEvent { at, agent, kind });
    for (since, end) in [(at(0, 9, 1), at(0, 9, 4)), (at(0, 23, 55), at(1, 0, 0))] {
        say(since, started("cold", 0.4, StatusSource::Test));
        say(end, ended("cold", since));
    }
    let agent = &history.agents[&agent];
    let [day] = status_series(agent, &registry, 0, at(1, 9, 0), None)
        .try_into()
        .unwrap();
    let minutes = day.runs.iter().map(|run| (run[0].0, run[1].0, run.len()));
    let minutes: Vec<_> = minutes.collect();
    assert_eq!(minutes, [(541.0, 544.0, 2), (1435.0, 1440.0, 2)]);
    assert_eq!(status_series(agent, &registry, 1, at(1, 9, 0), None), []);
    assert_eq!(history.status.len(), 4);

    // Fehlt das Ende einer Erkrankung, bekommt sie nicht den jetzigen Wert der
    // nächsten.
    let mut history = History::default();
    history.apply_status(StatusEvent {
        at: at(0, 9, 0),
        agent: AgentId(1),
        kind: started("cold", 0.4, StatusSource::Test),
    });
    let runs = |since| {
        let live = effects("cold", since, 0.9, false);
        let agent = &history.agents[&AgentId(1)];
        let [series] = status_series(agent, &registry, 0, at(0, 11, 0), Some(&live))
            .try_into()
            .unwrap();
        series.runs
    };
    assert_eq!(runs(at(0, 10, 0)), [vec![(540.0, 40.0)]]);
    assert_eq!(runs(at(0, 9, 0)), [vec![(540.0, 40.0), (660.0, 90.0)]]);
}

/// Lief ein Effekt schon vor der Aufzeichnung, wie nach dem Laden, beginnt seine
/// Spanne mit dem ersten Rasterwert.
#[test]
fn status_from_before_the_recording_is_shown() {
    let registry = registry();
    let mut sim = mini(&registry);
    sim.run_until(at(0, 9, 3), true);
    let id = *sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .next()
        .unwrap();
    assert!(sim.set_status_for_test(id, "cold", 0.5));
    // Der Beginn ist kein Ereignis dieser Aufzeichnung.
    sim.drain_status_events();
    let mut history = History::start(&mut sim);
    assert_eq!(history.status, []);
    history.advance(&mut sim, at(0, 9, 30));

    let agent = &history.agents[&id];
    let [span] = agent.status.as_slice() else {
        panic!("{:#?}", agent.status);
    };
    assert_eq!((span.since, span.end), (at(0, 9, 3), None));
    let times: Vec<_> = span.samples.iter().map(|&(at, _)| at).collect();
    assert_eq!(times, [at(0, 9, 10), at(0, 9, 20), at(0, 9, 30)]);
}

/// Wer weggezogen ist, behält Namen, Wohnung und Verlauf bis zu diesem
/// Zeitpunkt; was offen blieb, läuft danach nicht weiter.
#[test]
fn departed_resident_keeps_his_history() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(0, 18, 0));
    let id = *history.agents.keys().next().unwrap();
    assert_eq!(departed(&history, id), None);
    let name = agent_name(&sim, id);
    assert!(sim.set_status_for_test(id, "cold", 0.5));
    history.advance(&mut sim, at(0, 18, 30));
    // Von Hand: Wer gerade etwas tut, hängt vom Tagesablauf ab.
    let running = task(at(0, 18, 20), Some(at(0, 18, 20)), None);
    history.agents.get_mut(&id).unwrap().tasks.push(running);
    assert!(sim.despawn_agent(id));
    history.advance(&mut sim, at(1, 6, 0));

    assert_eq!(agent_detail(&sim, &registry, id), None);
    let gone = departed(&history, id).unwrap();
    let left = at(0, 18, 40);
    assert_eq!((&gone.name, gone.left), (&name, left));
    let agent: &AgentHistory = &history.agents[&id];
    assert_eq!(gone.unit.as_ref(), agent.home.as_ref().map(|h| &h.unit));
    assert!(gone.unit.is_some());
    // Der Klick auf ihn öffnet diesen Tag, gerechnet bis zum Wegzug.
    let day = gone.left.day();
    let now = agent.until(sim.now());
    assert_eq!((day, now), (0, left));
    assert_eq!(day_for_agent(&history, id, None), Some(0));
    assert_eq!(day_for_agent(&history, id, Some(1)), Some(0));
    // Bei allen anderen bleibt der gewählte Tag.
    let other = *history.agents.keys().find(|&&other| other != id).unwrap();
    for shown in [None, Some(1)] {
        assert_eq!(day_for_agent(&history, other, shown), shown);
    }

    let [span] = agent.status.as_slice() else {
        panic!("{:#?}", agent.status);
    };
    assert_eq!(span.end, Some(left));
    let [status] = status_series(agent, &registry, day, now, live(&sim, id))
        .try_into()
        .unwrap();
    let last = status.runs[0].last().unwrap();
    assert_eq!(last.0, 1120.0);

    let open = agent.tasks.last().unwrap();
    assert_eq!(open.end, None);
    let gantt = gantt_day(agent.plans.get(&day), &agent.tasks, day, now);
    assert!(!gantt.plan.is_empty());
    assert_eq!(gantt.tasks.last().unwrap().end_minute, 1120.0);
    let tip = task_tooltip(open, &sim, now);
    assert!(tip.contains("18:20–18:40 (20 min)"), "{tip}");
    // Den Plan für morgen gab es schon, gelebt hat er ihn nicht.
    assert!(agent.plans.contains_key(&1));
    let tomorrow = gantt_day(agent.plans.get(&1), &agent.tasks, 1, now);
    assert_eq!(tomorrow, GanttDay::default());
    assert!(day_summary(agent, day, now).decisions > 0);
    assert!(!need_series(&agent.needs, day).is_empty());
    look_at_everything(&sim, &registry, &history);
}

/// Eine Erkältung steht nur in der Kette der Wohnung, auch wenn sie aus der
/// Bäckerei kommt; Erschöpfung steht in keiner.
#[test]
fn cold_belongs_to_the_home() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let baker = agent_rows(&sim, &registry)
        .into_iter()
        .find(|r| r.role.as_deref() == Some("baker"))
        .unwrap();
    let home = UnitRef::Unit(history.agents[&baker.id].home.clone().unwrap().unit);
    let bakery = unit("mini/bakery");
    let shop: PlaceId = {
        let units = sim.world().resource::<city_sim::maintenance::UnitIndex>();
        let in_bakery = |place: &PlaceId| {
            let key = units.unit_of(*place).and_then(|nr| units.key(nr));
            key.is_some_and(|k| UnitRef::Unit(k.clone()) == bakery)
        };
        *units.by_place.keys().find(|p| in_bakery(p)).unwrap()
    };
    let room = &sim.world().resource::<PlaceIndex>().meta(shop).unwrap().key;

    let since = at(0, 9, 0);
    let lost = |days, cents| StatusEventKind::WageLost {
        week: 1,
        days,
        amount: Money::from_cents(cents),
    };
    for (time, kind) in [
        (since, started("cold", 0.4, StatusSource::Cold(shop))),
        (
            at(0, 10, 0),
            started("exhaustion", 1.0, StatusSource::LowNeed),
        ),
        (
            at(0, 22, 0),
            StatusEventKind::SickNote {
                day: 1,
                intensity: 0.8,
            },
        ),
        (at(1, 7, 0), ended("exhaustion", at(0, 10, 0))),
        (at(2, 9, 0), ended("cold", since)),
        (at(7, 8, 0), lost(2, 16_000)),
        (at(7, 8, 1), lost(1, 8_000)),
    ] {
        history.apply_status(StatusEvent {
            at: time,
            agent: baker.id,
            kind,
        });
    }
    // Im selben Tick wie der Ausbruch eine Mahnung.
    let contracts = sim.contracts().active.values();
    let contract = contracts
        .map(|c| (UnitRef::Unit(c.unit.clone()), c.id))
        .find_map(|(unit, id)| (unit == home).then_some(id))
        .unwrap();
    history.rent.push(RentEvent {
        at: since,
        contract,
        kind: RentEventKind::Reminder {
            arrears: Money::from_cents(100),
        },
    });
    let chain = |unit| chain_rows(&sim, &registry, &history, unit, 0..8);
    let ill = |rows: Vec<crate::buildings::ChainRow>| -> Vec<_> {
        rows.into_iter()
            .filter(|r| matches!(r.kind, ChainKind::Illness | ChainKind::Recovery))
            .collect()
    };
    let at_home = ill(chain(Some(&home)));
    let name = &baker.name;
    let expected = [
        (
            since,
            ChainKind::Illness,
            format!("{name} erkältet (Kälte in {room})"),
        ),
        (
            at(0, 22, 0),
            ChainKind::Illness,
            format!("{name} meldet sich für Tag 2 krank"),
        ),
        (
            at(2, 9, 0),
            ChainKind::Recovery,
            format!("{name} wieder gesund"),
        ),
        (
            at(7, 8, 0),
            ChainKind::Illness,
            format!("{name} fehlt Lohn: 160,00 € für 2 Schichten"),
        ),
        (
            at(7, 8, 1),
            ChainKind::Illness,
            format!("{name} fehlt Lohn: 80,00 € für 1 Schicht"),
        ),
    ];
    let shown: Vec<_> = at_home
        .iter()
        .map(|r| (r.at, r.kind, r.text.clone()))
        .collect();
    assert_eq!(shown, expected);
    // Im selben Tick steht die Miete vor der Erkältung.
    let mut same_tick = chain(Some(&home));
    same_tick.retain(|r| r.at == since);
    let kinds: Vec<_> = same_tick.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [ChainKind::Dunning, ChainKind::Illness]);
    assert_eq!(ill(chain(Some(&bakery))), []);
    // Die Kette der Wohnung ist ein Ausschnitt der ganzen, und jede Zeile steht
    // dort genau einmal.
    assert_eq!(ill(chain(None)), at_home);
    let mut all = chain(None);
    all.retain(|r| r.unit.as_ref() == Some(&home));
    assert_eq!(all, chain(Some(&home)));
}
