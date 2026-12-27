use super::buildings::broken_heating;
use super::scenarios::look_at_everything;
use super::{mini, registry, task};
use crate::buildings::UnitRef;
use crate::contracts::{contracts_view, tenancy};
use crate::economy::{Scope, economy_view};
use crate::history::{
    AgentHistory, History, NeedSample, SAMPLE_MINUTES, TaskPhaseKind, TaskPhaseSpan,
};
use crate::setup::build_world;
use crate::views::{agent_name, known_name};
use crate::warnings::*;
use city_content::{ObjectOverride, PlayerStartDef, Registry, ScenarioDef};
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime};
use city_sim::craft::CRAFT_JOB_TASK;
use city_sim::maintenance::{Defect, DefectId, DefectReport, FailureOrigin, UnitKey};
use city_sim::scheduler::AgentIndex;
use city_sim::{AbortReason, AccountId, Ledger, SimWorld, TaskEvent, TaskEventKind, object_id};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

fn at(day: u64, hour: u64, minute: u64) -> SimTime {
    SimTime::at(day, hour, minute)
}

fn tags(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|&t| t.to_owned()).collect()
}

/// Alle Warnungen des Laufs.
fn rows(sim: &SimWorld, registry: &Registry, history: &History) -> Vec<WarningRow> {
    warning_rows(sim, registry, &history.warnings, None)
}

/// Die ersten lebenden Bewohner.
fn residents<const N: usize>(sim: &SimWorld) -> [AgentId; N] {
    let mut ids = sim.world().resource::<AgentIndex>().0.keys().copied();
    std::array::from_fn(|_| ids.next().unwrap())
}

// ---------------------------------------------------------------------------
// Grenzen ohne Welt
// ---------------------------------------------------------------------------

/// Genau 60 Minuten sind erlaubt, ein Tick mehr nicht; Wege zählen nicht,
/// Schlaf und Arbeit dürfen länger.
#[test]
fn long_task_warns_unless_allowed() {
    let start = at(0, 8, 0);
    let limit = at(0, 9, 0);
    let none = tags(&["eat"]);
    let mut bar = task(start, Some(start), None);
    assert!(!task_too_long(&bar, &none, limit));
    assert!(task_too_long(&bar, &none, limit + 1));
    assert!(task_too_long(&bar, &[], limit + 1));
    for allowed in LONG_TASK_TAGS {
        let allowed = tags(&["eat", allowed]);
        assert!(!task_too_long(&bar, &allowed, at(1, 8, 0)));
    }

    // Zwei Wege, 10 und 5 Minuten; der zweite läuft noch. Das Warten
    // dazwischen zählt.
    let phase = |kind, start, end| TaskPhaseSpan {
        kind,
        label: "x.do".into(),
        object: None,
        start,
        end,
        queue_info: None,
        aborted: false,
    };
    bar.phases = vec![
        phase(TaskPhaseKind::Travel, start, Some(at(0, 8, 10))),
        phase(TaskPhaseKind::Waiting, at(0, 8, 10), Some(at(0, 9, 10))),
    ];
    assert!(!task_too_long(&bar, &none, at(0, 9, 10)));
    assert!(task_too_long(&bar, &none, at(0, 9, 10) + 1));
    bar.phases
        .push(phase(TaskPhaseKind::Travel, at(0, 9, 10), None));
    assert!(!task_too_long(&bar, &none, at(0, 9, 15)));

    // Ein beendeter Task warnt nicht mehr.
    let ended = task(start, Some(start), Some(at(0, 12, 0)));
    assert!(!task_too_long(&ended, &none, at(0, 12, 0)));
}

fn need_samples(need: &str, values: &[f32]) -> Vec<NeedSample> {
    let sample = |(i, &value): (usize, &f32)| NeedSample {
        at: at(0, 6, 0) + i as u64 * SAMPLE_MINUTES * MINUTE,
        values: BTreeMap::from([(need.to_owned(), value)]),
    };
    values.iter().enumerate().map(sample).collect()
}

/// Zwölf Messungen unter 10 warnen nicht, die dreizehnte schon.
#[test]
fn critical_need_warns_after_two_hours() {
    let since = |values: &[f32]| critical_since(&need_samples("hunger", values), "hunger");
    assert_eq!(since(&[]), None);
    assert_eq!(since(&[9.9; 12]), None);
    assert_eq!(since(&[9.9; 13]), Some(at(0, 6, 0)));
    // Genau 10 ist nicht kritisch und unterbricht die Strähne.
    assert_eq!(since(&[10.0; 13]), None);
    let mut values = vec![5.0; 20];
    values[3] = 10.0;
    assert_eq!(since(&values), Some(at(0, 6, 40)));
    values[8] = 10.0;
    assert_eq!(since(&values), None);
    // Nur die Strähne bis zur letzten Messung zählt.
    values = vec![5.0; 20];
    values[19] = 50.0;
    assert_eq!(since(&values), None);
    // Ein Bedürfnis, das der Bewohner nicht hat.
    assert_eq!(
        critical_since(&need_samples("hunger", &[5.0; 20]), "thirst"),
        None
    );
}

/// Drei Tage alt ist erlaubt, ein Rasterpunkt später nicht.
#[test]
fn old_defect_boundary() {
    let mut defect = Defect {
        id: DefectId(4),
        object: ObjectId(1),
        type_id: "radiator".into(),
        place: PlaceId(1),
        unit: None,
        owner: None,
        origin: FailureOrigin::Start,
        failed_at: at(2, 5, 30),
        report: None,
        fixed_at: None,
        job: None,
        retry_at: None,
    };
    assert!(!defect_too_old(&defect, at(5, 5, 30)));
    assert!(defect_too_old(&defect, at(5, 5, 40)));
    defect.fixed_at = Some(at(5, 5, 35));
    assert!(!defect_too_old(&defect, at(5, 5, 40)));

    assert_eq!(report_note(&defect, true), ", nicht gemeldet");
    assert_eq!(report_note(&defect, false), ", niemand kann melden");
    defect.report = Some(DefectReport {
        reported_at: at(2, 6, 0),
        reporter: AgentId(1),
        household: None,
        deadline: None,
    });
    assert_eq!(report_note(&defect, false), "");
}

/// Null ist noch kein Minus, und andere Konten warnen nicht. In der Welt
/// beginnt die Warnung am nächsten Rasterpunkt.
#[test]
fn business_in_the_red_warns() {
    let mut ledger = Ledger::default();
    let business = |key: &str| AccountId::Business(key.into());
    let mut open = |id, cents| {
        let opening = Money::from_cents(cents);
        ledger.open_account(id, opening, true).unwrap();
    };
    open(business("x/zero"), 0);
    open(business("x/red"), -1);
    open(AccountId::Owner("x/landlord".into()), -500);
    assert_eq!(
        negative_businesses(&ledger),
        [(business("x/red"), Money::from_cents(-1))]
    );

    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let bakery = business("mini/bakery");
    let balance = sim.ledger().balance(&bakery).unwrap();
    let red = Money::ZERO - balance - Money::from_cents(1234);
    sim.inject_unbalanced_booking(&bakery, red).unwrap();
    history.advance(&mut sim, at(0, 0, 10));
    let kind = Some(WarningKind::BusinessNegative);
    let warnings = warning_rows(&sim, &registry, &history.warnings, kind);
    let [row] = warnings.as_slice() else {
        panic!("{warnings:?}");
    };
    assert_eq!(row.subject, Subject::Account(bakery));
    assert_eq!(row.text, "Kontostand -12,34 €");
    assert!(!row.subject_name.contains('/'), "{}", row.subject_name);
    assert_eq!((row.since, row.ended), (at(0, 0, 10), None));
}

/// Nur zwei Abbruchgründe sind Warnungen; sie sind sofort beendet.
#[test]
fn expired_reservation_and_missing_path_warn() {
    let mut history = History::default();
    let mut send = |minute, kind| {
        history.apply_event(&TaskEvent {
            at: at(0, 8, minute),
            agent: AgentId(1),
            task_id: "x.do".into(),
            step: 0,
            object_id: None,
            interaction_id: None,
            kind,
        });
        history.warnings.counts()
    };
    let started = || TaskEventKind::Started { route_ticks: 0 };
    send(0, started());
    for reason in [
        AbortReason::SlotTaken,
        AbortReason::ContractFailed,
        AbortReason::TimeLimit,
        AbortReason::Interrupted,
        AbortReason::ShopClosing,
    ] {
        assert_eq!(
            send(1, TaskEventKind::Aborted(reason)),
            WarningCounts::default()
        );
    }
    assert_eq!(send(2, TaskEventKind::Finished), WarningCounts::default());
    let count = |total| WarningCounts {
        total,
        ..Default::default()
    };
    send(3, started());
    let expired = TaskEventKind::Aborted(AbortReason::ReservationExpired);
    assert_eq!(send(4, expired), count(1));
    // Auch ohne offenen Balken geht das Ereignis nicht verloren.
    let unreachable = TaskEventKind::Aborted(AbortReason::Unreachable);
    assert_eq!(send(5, unreachable), count(2));

    let registry = registry();
    let rows = rows(&mini(&registry), &registry, &history);
    let short: Vec<_> = rows
        .iter()
        .map(|r| (r.kind, r.since, r.raised, r.ended, r.text.as_str()))
        .collect();
    let (four, five) = (at(0, 8, 4), at(0, 8, 5));
    assert_eq!(
        short,
        [
            (
                WarningKind::PathNotFound,
                five,
                five,
                Some(five),
                "`x.do` abgebrochen: Ziel unerreichbar"
            ),
            (
                WarningKind::ReservationExpired,
                four,
                four,
                Some(four),
                "`x.do` abgebrochen: Reservierung verfallen"
            ),
        ]
    );
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

fn key(kind: WarningKind, subject: Subject, topic: &str) -> WarningKey {
    WarningKey {
        kind,
        subject,
        topic: topic.into(),
    }
}

fn condition(since: SimTime, text: &str) -> Condition {
    Condition {
        since,
        text: text.into(),
    }
}

/// Reihenfolge, Filter, Zähler, Namen und Sprungziel. Eine bleibende Warnung
/// behält Beginn und Zeitpunkt und bekommt den neuen Text; kommt ein Zustand
/// wieder, ist es eine neue Warnung.
#[test]
fn warning_rows_sort_filter_and_count() {
    let registry = registry();
    let mut sim = mini(&registry);
    let [resident, gone] = residents(&sim);
    assert!(sim.despawn_agent(gone));
    let radiator = object_id("mini", "c_flat_1_radiator");
    let defect = key(WarningKind::OldDefect, Subject::Object(radiator), "4");
    let money = key(WarningKind::MoneyNotConserved, Subject::District, "");
    let hunger = |id| key(WarningKind::NeedCritical, Subject::Agent(id), "hunger");

    let mut log = WarningLog::default();
    assert_eq!(log.counts(), WarningCounts::default());
    let set = |conditions: &[(&WarningKey, Condition)]| {
        let conditions = conditions.iter().map(|(k, c)| ((*k).clone(), c.clone()));
        conditions.collect::<BTreeMap<_, _>>()
    };
    let (early, late) = (at(3, 1, 0), at(3, 2, 0));
    log.update(
        at(3, 1, 0),
        set(&[
            (&money, condition(early, "alt")),
            (&hunger(gone), condition(at(3, 0, 50), "hunger")),
        ]),
    );
    log.record_abort(
        at(3, 1, 5),
        resident,
        "x.do",
        AbortReason::ReservationExpired,
    );
    log.update(
        at(3, 1, 10),
        set(&[(&money, condition(at(3, 1, 10), "neu"))]),
    );
    let broken = log.counts();
    assert_eq!((broken.active, broken.total), (1, 3));
    assert!(broken.money_broken);
    log.update(
        late,
        set(&[
            (&hunger(resident), condition(at(3, 0, 0), "hunger")),
            (&defect, condition(at(0, 0, 0), "kaputt")),
        ]),
    );
    log.update(
        at(3, 2, 10),
        set(&[
            (&money, condition(at(3, 2, 10), "wieder")),
            (&hunger(resident), condition(at(3, 0, 0), "hunger")),
            (&defect, condition(at(0, 0, 0), "kaputt")),
        ]),
    );

    let rows = warning_rows(&sim, &registry, &log, None);
    let short: Vec<_> = rows
        .iter()
        .map(|r| (r.subject_name.as_str(), r.text.as_str(), r.raised, r.ended))
        .collect();
    let name = agent_name(&sim, resident);
    let former = gone.to_string();
    let aborted = "`x.do` abgebrochen: Reservierung verfallen";
    assert_eq!(
        short,
        [
            ("Heizkörper (c_flat_1_radiator)", "kaputt", late, None),
            (name.as_str(), "hunger", late, None),
            ("Viertel", "wieder", at(3, 2, 10), None),
            ("Viertel", "neu", early, Some(late)),
            (former.as_str(), "hunger", early, Some(at(3, 1, 10))),
            (name.as_str(), aborted, at(3, 1, 5), Some(at(3, 1, 5))),
        ]
    );
    assert_eq!(rows[3].since, early);
    let flat = UnitRef::Unit(UnitKey("mini/c_flat_1".into()));
    assert_eq!(rows[0].unit, Some(flat));
    assert!(rows[1..].iter().all(|r| r.unit.is_none()));
    // Ein Klick führt zum Objekt, zum Bewohner oder zum Geld, nicht zu einem
    // Bewohner, den die Aufzeichnung nicht kennt.
    let unknown = History::default();
    let targets: Vec<_> = rows
        .iter()
        .map(|r| jump_target(&sim, &unknown, r))
        .collect();
    assert_eq!(
        targets,
        [
            Some(Jump::Unit(UnitRef::Unit(UnitKey("mini/c_flat_1".into())))),
            Some(Jump::Agent(resident)),
            Some(Jump::Economy),
            Some(Jump::Economy),
            None,
            Some(Jump::Agent(resident)),
        ]
    );
    // Eine Geld-Warnung zeigt den laufenden Tag, auch wenn ein früherer
    // gewählt war.
    let days = targets.iter().flatten().map(|jump| jump.day_after(Some(1)));
    let days: Vec<_> = days.collect();
    assert_eq!(days, [Some(1), Some(1), None, None, Some(1)]);
    let counts = log.counts();
    assert_eq!((counts.active, counts.total), (3, 6));
    assert!(counts.money_broken);

    let mut filtered = Vec::new();
    for kind in WarningKind::ALL {
        let part = warning_rows(&sim, &registry, &log, Some(kind));
        assert!(part.iter().all(|r| r.kind == kind));
        filtered.push(part.len());
    }
    assert_eq!(filtered, [0, 2, 1, 0, 1, 0, 2]);
}

// ---------------------------------------------------------------------------
// In der Welt
// ---------------------------------------------------------------------------

/// Eine vergangene Warnung behält nach dem Wegzug den Namen des Bewohners und
/// führt weiter zu ihm.
#[test]
fn warning_of_departed_resident_keeps_name_and_target() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    let [id] = residents(&sim);
    let name = agent_name(&sim, id);
    let expired = AbortReason::ReservationExpired;
    history
        .warnings
        .record_abort(sim.now(), id, "x.do", expired);
    assert!(sim.despawn_agent(id));
    history.advance(&mut sim, at(0, 0, 10));

    let known = |id| known_name(&sim, &history, id);
    let kind = Some(WarningKind::ReservationExpired);
    let rows = warning_rows_named(&sim, &registry, &history.warnings, kind, &known);
    let row = rows.iter().find(|r| r.subject == Subject::Agent(id));
    let row = row.unwrap();
    assert_eq!(row.subject_name, name);
    assert_eq!(jump_target(&sim, &history, row), Some(Jump::Agent(id)));
}

/// Die Prüfung findet Task und Bedürfnis eines lebenden Bewohners, und nach
/// seinem Wegzug nichts mehr.
#[test]
fn conditions_only_for_living_residents() {
    let registry = registry();
    let mut sim = mini(&registry);
    History::start(&mut sim).advance(&mut sim, at(0, 9, 0));
    let [id] = residents(&sim);
    let mut history = History::default();
    let mut needs = need_samples("thirst", &[3.0; 19]);
    assert_eq!(needs.last().unwrap().at, sim.now());
    // Komfort warnt nie.
    for sample in &mut needs {
        sample.values.insert("comfort".into(), 0.0);
    }
    let agent = AgentHistory {
        tasks: vec![task(at(0, 7, 30), Some(at(0, 7, 30)), None)],
        needs,
        ..Default::default()
    };
    history.agents.insert(id, agent);
    let found: Vec<_> = conditions(&sim, &history).into_iter().collect();
    let long = "`x.do` dauert ohne Weg schon 90 min (erlaubt 60 min)";
    let subject = || Subject::Agent(id);
    let topic = format!("x.do@{}", at(0, 7, 30).ticks());
    assert_eq!(
        found,
        [
            (
                key(WarningKind::TaskTooLong, subject(), &topic),
                condition(at(0, 7, 30), long)
            ),
            (
                key(WarningKind::NeedCritical, subject(), "thirst"),
                condition(at(0, 6, 0), "thirst seit 180 min unter 10")
            ),
        ]
    );
    // Alle fünf überwachten Bedürfnisse warnen, die anderen nicht.
    let agent = history.agents.get_mut(&id).unwrap();
    agent.tasks.clear();
    let watched = ["hunger", "thirst", "energy", "bladder", "hygiene"];
    for sample in &mut agent.needs {
        for need in watched.iter().chain(&["comfort", "social", "fun"]) {
            sample.values.insert((*need).into(), 0.0);
        }
    }
    let topics: BTreeSet<String> = conditions(&sim, &history)
        .into_keys()
        .map(|key| key.topic)
        .collect();
    assert_eq!(topics, watched.map(String::from).into());

    assert!(sim.despawn_agent(id));
    assert_eq!(conditions(&sim, &history), BTreeMap::new());
}

/// Abnahme #60: Eine Heizung ab Start kaputt, der Eigentümer reagiert nicht.
/// Nach genau drei Tagen warnt noch nichts, einen Rasterpunkt später genau
/// der Mangel. Der Lauf selbst bleibt unverändert.
#[test]
fn neglected_defect_warns_from_day_four() {
    let (registry, mut sim) = broken_heating(1, Some("nie"));
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(3, 0, 0));
    assert_eq!(rows(&sim, &registry, &history), []);
    history.advance(&mut sim, at(3, 0, 10));
    let warnings = rows(&sim, &registry, &history);
    let [row] = warnings.as_slice() else {
        panic!("{warnings:#?}");
    };
    assert_eq!(row.kind, WarningKind::OldDefect);
    let radiator = object_id("mini", "c_flat_1_radiator");
    assert_eq!(row.subject, Subject::Object(radiator));
    assert_eq!((row.since, row.raised), (at(0, 0, 0), at(3, 0, 10)));
    assert_eq!(row.ended, None);
    assert_eq!(row.text, "kaputt seit Tag 1 00:00, länger als 3 Tage");
    let flat = UnitRef::Unit(UnitKey("mini/c_flat_1".into()));
    assert_eq!(row.unit, Some(flat));

    // Heil geworden: Die Warnung endet und bleibt in der Liste.
    history.advance(&mut sim, at(3, 6, 0));
    let (_, mut plain) = broken_heating(1, Some("nie"));
    plain.run_until(at(3, 6, 0), true);
    assert_eq!(sim.state_hash(), plain.state_hash());
    assert!(sim.set_object_flag(radiator, "broken", false));
    history.advance(&mut sim, at(3, 6, 10));
    let warnings = rows(&sim, &registry, &history);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert_eq!(warnings[0].ended, Some(at(3, 6, 10)));

    // Gegenprobe: Ein gewissenhafter Eigentümer lässt rechtzeitig reparieren.
    let (registry, mut sim) = broken_heating(1, Some("gewissenhaft"));
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(4, 0, 0));
    assert_eq!(rows(&sim, &registry, &history), []);
    assert!(sim.defects().closed.values().any(|d| d.object == radiator));
}

/// In einer Einheit ohne Bewohner und Personal meldet niemand den Mangel. Die
/// Warnung sagt es dazu, denn von selbst endet sie nicht.
#[test]
fn old_defect_nobody_can_report() {
    let registry = registry();
    let mut sim = mini(&registry);
    let radiator = object_id("mini", "community_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(3, 0, 10));
    let warnings = rows(&sim, &registry, &history);
    let [row] = warnings.as_slice() else {
        panic!("{warnings:#?}");
    };
    assert_eq!(row.subject, Subject::Object(radiator));
    let text = "kaputt seit Tag 1 00:00, länger als 3 Tage, niemand kann melden";
    assert_eq!(row.text, text);
}

/// Abnahme #60: Geld ohne Gegenbuchung warnt mit dem Betrag in Cent, bis es
/// ausgeglichen ist.
#[test]
fn broken_conservation_warns_with_cents() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(0, 1, 0));
    assert_eq!(history.warnings, WarningLog::default());
    let bakery = AccountId::Business("mini/bakery".into());
    let five = Money::from_cents(500);
    sim.inject_unbalanced_booking(&bakery, five).unwrap();
    history.advance(&mut sim, at(0, 2, 0));
    let view = economy_view(&sim, &registry, &history, Scope::Total);
    assert!(!view.conservation.ok());
    assert!(history.warnings.counts().money_broken);
    let warnings = rows(&sim, &registry, &history);
    let [row] = warnings.as_slice() else {
        panic!("{warnings:#?}");
    };
    assert_eq!(row.kind, WarningKind::MoneyNotConserved);
    assert_eq!(row.text, "Abweichung +500 Cent");
    assert_eq!((row.since, row.ended), (at(0, 1, 10), None));

    sim.inject_unbalanced_booking(&bakery, Money::ZERO - five)
        .unwrap();
    history.advance(&mut sim, at(0, 2, 10));
    let warnings = rows(&sim, &registry, &history);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert_eq!(warnings[0].ended, Some(at(0, 2, 10)));
    let counts = history.warnings.counts();
    assert_eq!((counts.active, counts.total), (0, 1));
    assert!(!counts.money_broken);
}

/// Lange Handwerkeraufträge sind Arbeit, obwohl ihr erster Schritt das Tag
/// nicht trägt.
#[test]
fn craft_jobs_do_not_warn() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 2);
    for object in [
        "a_flat_1_stove",
        "a_flat_3_stove",
        "b_flat_1_stove",
        "b_flat_2_radiator",
        "c_flat_1_stove",
    ] {
        let broken = ObjectOverride {
            condition: None,
            broken: Some(true),
        };
        scenario.objects.insert(object.into(), broken);
    }
    for owner in ["landlord_b", "landlord_c"] {
        scenario.owners.insert(owner.into(), "gewissenhaft".into());
    }
    scenario.apply(&mut registry).unwrap();
    let mut sim = build_world(&registry, &scenario).unwrap();
    let mut history = History::start(&mut sim);
    // Aufträge, die nach den Tags ihres ersten Schritts warnen würden.
    let mut long = BTreeMap::new();
    while sim.now() < at(2, 0, 0) {
        let next = sim.now() + SAMPLE_MINUTES * MINUTE;
        history.advance(&mut sim, next);
        for (&id, agent) in &history.agents {
            let Some(bar) = agent.tasks.last() else {
                continue;
            };
            let first_step = registry.interactions.get(&bar.interaction);
            let step_tags = first_step.map_or(&[][..], |i| &i.tags);
            if bar.task_id == CRAFT_JOB_TASK && task_too_long(bar, step_tags, next) {
                long.insert((id, bar.start), bar.interaction.clone());
            }
        }
    }
    assert!(!long.is_empty());
    assert!(long.values().all(|i| i == "craft.prepare"), "{long:?}");
    assert_eq!(rows(&sim, &registry, &history), []);
}

/// Wer mitten in einem Task wegzieht, hinterlässt einen Balken ohne Ende.
/// Der warnt nicht.
#[test]
fn removed_agent_does_not_warn() {
    let registry = registry();
    let mut sim = mini(&registry);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(0, 18, 0));
    // Der Task steht von Hand da: Wer um diese Zeit gerade etwas tut, hängt
    // vom Tagesablauf ab.
    let [id] = residents(&sim);
    let running = task(at(0, 17, 50), Some(at(0, 17, 50)), None);
    history.agents.get_mut(&id).unwrap().tasks.push(running);
    assert!(sim.despawn_agent(id));
    history.advance(&mut sim, at(0, 20, 0));
    // Er ist noch offen und würde bei einem Lebenden warnen.
    let stale = history.agents[&id].tasks.last().unwrap();
    assert!(task_too_long(stale, task_tags(&sim, stale), sim.now()));
    let warnings = rows(&sim, &registry, &history);
    let subject = Subject::Agent(id);
    assert!(
        warnings.iter().all(|r| r.subject != subject),
        "{warnings:#?}"
    );
}

/// Der Spieler zählt nicht als Bewohner: Tut er nichts, sind seine Bedürfnisse
/// lange kritisch, und niemand wird gewarnt. Der Lauf bleibt unverändert.
#[test]
fn player_does_not_warn() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 2);
    scenario.player = Some(PlayerStartDef::default());
    scenario.apply(&mut registry).unwrap();
    let mut sim = build_world(&registry, &scenario).unwrap();
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(1, 6, 0));
    let player = sim.player().unwrap();
    let needs = &history.agents[&player].needs;
    assert!(critical_since(needs, "thirst").is_some());
    assert_eq!(rows(&sim, &registry, &history), []);
    // Alle Ansichten kommen mit ihm zurecht; er steht als Mieter in der Liste.
    look_at_everything(&sim, &registry, &history);
    let home = &history.agents[&player].home.as_ref().unwrap().unit;
    let contracts = contracts_view(&sim, &registry, &history);
    let row = contracts.active.iter().find(|c| c.unit == *home).unwrap();
    assert!(row.tenants.iter().map(|t| t.0).eq([player]));
    let home = UnitRef::Unit(home.clone());
    let here = tenancy(&sim, &registry, &history, &home).unwrap();
    assert_eq!(here.contract, *row);
    let mut plain = build_world(&registry, &scenario).unwrap();
    plain.run_until(at(1, 6, 0), true);
    assert_eq!(sim.state_hash(), plain.state_hash());
}

/// Im normalen Viertel ist acht Tage lang nichts zu warnen, auch nicht am
/// Zahltag.
#[test]
fn quiet_run_has_no_warnings() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ScenarioDef::load(root.join("scenarios/mini_7_tage.ron")).unwrap();
    let mut registry = registry();
    scenario.apply(&mut registry).unwrap();
    let mut sim = build_world(&registry, &scenario).unwrap();
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, at(8, 0, 0));
    assert_eq!(rows(&sim, &registry, &history), []);
}

/// Die Liste ist dieselbe, ob der Lauf in einem Stück oder in kleinen
/// Schritten vorrückt.
#[test]
fn warnings_do_not_depend_on_step_size() {
    let run = |step: Option<u64>| {
        let (registry, mut sim) = broken_heating(1, Some("nie"));
        let mut history = History::start(&mut sim);
        let bakery = AccountId::Business("mini/bakery".into());
        // Eine beendete Geld-Warnung und ein offener alter Mangel; die
        // Eingriffe liegen neben dem Raster.
        for (end, cents) in [(at(0, 1, 3), 500), (at(0, 3, 5), -500), (at(3, 1, 0), 0)] {
            while sim.now() < end {
                let next = step.map_or(end, |minutes| end.min(sim.now() + minutes * MINUTE));
                history.advance(&mut sim, next);
            }
            sim.inject_unbalanced_booking(&bakery, Money::from_cents(cents))
                .unwrap();
        }
        (rows(&sim, &registry, &history), history.warnings)
    };
    let whole = run(None);
    let kinds: Vec<_> = whole.0.iter().map(|r| (r.kind, r.ended)).collect();
    assert_eq!(
        kinds,
        [
            (WarningKind::OldDefect, None),
            (WarningKind::MoneyNotConserved, Some(at(0, 3, 10))),
        ]
    );
    for step in [1, 7, 60] {
        assert_eq!(run(Some(step)), whole, "Schritt {step} min");
    }
}
