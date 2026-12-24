use super::*;
use crate::{RunConfig, build_world, run_with_hook};
use city_content::ScenarioDef;
use city_core::{AgentId, PlaceId};
use city_sim::maintenance::{DefectId, DefectReport, FailureOrigin, UnitKey};
use city_sim::{AccountId, Charge, EndCause, RentEventKind, contract_id, object_id};
use std::path::PathBuf;

const PLAN: ReductionRates = ReductionRates {
    heating: 40,
    other: 20,
};

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn registry() -> Registry {
    Registry::load_dir(repo("content")).unwrap()
}

/// `heizung_reparatur` (Heizung in `c_flat_1` ab Start kaputt) mit einem
/// Eigentümer, der nie repariert.
fn neglected_radiator(days: u64, expectations: Vec<Expectation>) -> (RunConfig, Registry) {
    let mut registry = registry();
    let mut scenario = ScenarioDef::load(repo("scenarios/heizung_reparatur.ron")).unwrap();
    scenario.owners.insert("landlord_c".into(), "nie".into());
    scenario.days = days;
    scenario.expectations = expectations;
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Verträge von `mini` ohne Lauf; nur `c_flat_1` ist belastet, fällig um `due`
/// mit der Minderung `reduction`.
fn charged(registry: &Registry, due: SimTime, reduction: i64) -> Contracts {
    let config = RunConfig {
        expectations: Vec::new(),
        ..RunConfig::from_scenario(&ScenarioDef::ad_hoc("mini", 1, 1))
    };
    let (sim, _) = build_world(&config, registry).unwrap();
    let mut contracts = sim.contracts().clone();
    let flat = contracts
        .active
        .get_mut(&contract_id("mini", "c_flat_1"))
        .unwrap();
    flat.last_charge = Some(Charge {
        due,
        cold: Money::from_euros(144),
        reduction: Money(reduction),
        utilities: Money::from_euros(24),
    });
    contracts
}

/// Mängel in `c_flat_1`: Objekttyp, Meldung, Behebung.
fn defects(flaws: &[(&str, Option<SimTime>, Option<SimTime>)]) -> Defects {
    let mut defects = Defects::default();
    for (id, &(type_id, reported, fixed_at)) in (0..).zip(flaws) {
        let defect = Defect {
            id: DefectId(id),
            object: object_id("mini", &format!("c_flat_1_{type_id}")),
            type_id: type_id.into(),
            place: PlaceId::new(1),
            unit: Some(UnitKey("mini/c_flat_1".into())),
            owner: Some(AccountId::owner("mini", "landlord_c")),
            origin: FailureOrigin::Test,
            failed_at: SimTime::ZERO,
            report: reported.map(|reported_at| DefectReport {
                reported_at,
                reporter: AgentId(7),
                household: None,
                deadline: None,
            }),
            fixed_at,
            job: None,
            retry_at: None,
        };
        let map = match fixed_at {
            Some(_) => &mut defects.closed,
            None => &mut defects.open,
        };
        map.insert(DefectId(id), defect);
    }
    defects
}

fn messages(
    registry: &Registry,
    contracts: &Contracts,
    defects: &Defects,
    rates: ReductionRates,
    end: SimTime,
) -> Vec<String> {
    let keys = ["radiator", "faucet", "stove"].map(|ty| {
        let key = format!("c_flat_1_{ty}");
        (object_id("mini", &key), format!("mini/{key}"))
    });
    check_rent_reduction(contracts, defects, registry, &keys.into(), rates, end)
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Im echten Lauf ist die Erwartung mit den Sätzen des Plans grün. Mit einem
/// falschen Heizungssatz gibt es genau einen Verstoß zur Fälligkeit; die Meldung
/// nennt Wohnung, beide Beträge und das Objekt.
#[test]
fn rent_reduction_reports_wrong_rate() {
    let expect = |heating_percent| Expectation::RentReduction {
        heating_percent,
        other_percent: 20,
    };
    let (config, registry) = neglected_radiator(8, vec![expect(40), expect(30)]);
    let contract = contract_id("mini", "c_flat_1");
    let mut reported = None;
    let report = run_with_hook(&config, &registry, |sim| {
        let unit = &sim.contracts().active[&contract].unit;
        let radiator = sim
            .defects()
            .of_unit(unit)
            .find(|d| d.type_id == "radiator");
        reported = radiator.and_then(|d| Some(d.report.as_ref()?.reported_at));
    })
    .unwrap();
    let reported = reported.unwrap();
    let days = 7 - (reported.day() + 2) as i64;
    let amount = |percent: i64| Money::from_euros(144).fraction(percent * days, 700);
    // Andere Wohnungen dürfen im Lauf eigene Mängel haben.
    let all = report.violations.iter().map(ToString::to_string);
    let found: Vec<String> = all.filter(|v| v.contains("`mini/c_flat_1`")).collect();
    assert_eq!(
        found,
        [format!(
            "Tag 8, Regel „Mietminderung“: `mini/c_flat_1`: Fälligkeit Tag 8 08:00, Minderung {}, \
             erwartet {} ({days} Tage; `mini/c_flat_1_radiator` gemeldet {}, 30 % ab Tag {})",
            amount(40),
            amount(30),
            clock(reported),
            reported.day() + 3,
        )]
    );
}

/// Beträge der Tagesbeispiele aus Notiz 0047, hier noch einmal von Hand: Die
/// Prüfung rechnet unabhängig von der Simulation. Auch Fälligkeiten vor Tag 7,
/// jede nur an ihrem Tag.
#[test]
fn rent_reduction_counts_day_by_day() {
    let registry = registry();
    let at = SimTime::at;
    let faucet = ("faucet", Some(at(7, 9, 0)), None);
    let radiator = |reported, fixed| ("radiator", Some(reported), fixed);
    for (flaws, due_day, cents) in [
        (vec![radiator(at(0, 9, 0), None)], 0, 0),
        (vec![radiator(at(0, 9, 0), None)], 3, 823),
        (vec![radiator(at(0, 9, 0), None)], 7, 4_114),
        (vec![radiator(at(0, 9, 0), None)], 14, 5_760),
        (vec![radiator(at(8, 9, 0), Some(at(10, 15, 0)))], 14, 0),
        (vec![radiator(at(8, 9, 0), Some(at(11, 7, 0)))], 14, 823),
        (vec![radiator(at(4, 18, 0), Some(at(7, 10, 0)))], 7, 823),
        (vec![radiator(at(4, 18, 0), Some(at(7, 10, 0)))], 14, 0),
        (vec![faucet], 14, 2_057),
        (vec![("stove", Some(at(7, 9, 0)), None)], 14, 2_057),
        (vec![faucet, radiator(at(9, 9, 0), None)], 14, 3_291),
        (vec![("radiator", None, None)], 14, 0),
        (vec![("bed", Some(at(0, 9, 0)), None)], 14, 0),
    ] {
        let (due, end) = (at(due_day, 8, 0), at(due_day + 1, 0, 0));
        let defects = defects(&flaws);
        let check = |cents, end| {
            let contracts = charged(&registry, due, cents);
            messages(&registry, &contracts, &defects, PLAN, end).len()
        };
        assert_eq!(check(cents, end), 0, "{flaws:?}");
        assert_eq!(check(cents + 1, end), 1, "{flaws:?}");
        assert_eq!(check(cents + 1, at(due_day + 2, 0, 0)), 0, "{flaws:?}");
    }
}

/// Tage vor dem Vertragsbeginn zählen nicht: Beginn an Tag 10, gemindert wird für
/// Tag 10 bis 13.
#[test]
fn rent_reduction_counts_from_the_contract_start() {
    let registry = registry();
    let (due, end) = (SimTime::at(14, 8, 0), SimTime::at(15, 0, 0));
    let defects = defects(&[("radiator", Some(SimTime::ZERO), None)]);
    for (cents, violations) in [(3_291, 0), (5_760, 1)] {
        let mut contracts = charged(&registry, due, cents);
        let id = contract_id("mini", "c_flat_1");
        contracts.active.get_mut(&id).unwrap().start = SimTime::at(10, 12, 0);
        let found = messages(&registry, &contracts, &defects, PLAN, end);
        assert_eq!(found.len(), violations, "{found:?}");
    }
}

/// Wer mindert, ohne dass ein Mangel zählt, verstößt ebenso, auch wenn der
/// Vertrag am selben Tag noch endete.
#[test]
fn rent_reduction_flags_unfounded_reduction() {
    let registry = registry();
    let (due, end) = (SimTime::at(14, 8, 0), SimTime::at(15, 0, 0));
    let mut contracts = charged(&registry, due, 823);
    let fixed_early = (
        "radiator",
        Some(SimTime::at(8, 9, 0)),
        Some(SimTime::at(10, 7, 0)),
    );
    let expected = "Tag 15, Regel „Mietminderung“: `mini/c_flat_1`: Fälligkeit Tag 15 08:00, \
                    Minderung 8,23 €, erwartet 0,00 € (0 Tage)";
    for flaws in [vec![], vec![fixed_early]] {
        let found = messages(&registry, &contracts, &defects(&flaws), PLAN, end);
        assert_eq!(found, [expected]);
    }
    let id = contract_id("mini", "c_flat_1");
    let mut contract = contracts.active.remove(&id).unwrap();
    contract.ended = Some((SimTime::at(14, 12, 0), EndCause::Dissolved));
    contracts.ended.insert(id, contract);
    let found = messages(&registry, &contracts, &defects(&[]), PLAN, end);
    assert_eq!(found, [expected]);
}

/// Kennzahlen eines Tages mit den Werten `tenants`.
fn metrics(tenants: &[(&str, u32)]) -> SatisfactionMetrics {
    let tenants: BTreeMap<String, u32> = tenants
        .iter()
        .map(|&(unit, milli)| (unit.to_owned(), milli))
        .collect();
    SatisfactionMetrics {
        mean_milli: mean(tenants.values().copied()),
        min_milli: tenants.values().copied().min(),
        tenants,
        ..SatisfactionMetrics::default()
    }
}

/// Die CSV schneidet nach einer Stelle ab: 24,96 bleibt unter 25. Ohne Verträge
/// gibt es nur die Zeilen zu Minderung, Kündigung und Auszug.
#[test]
fn csv_values_are_cut_not_rounded() {
    let rows = |m: &SatisfactionMetrics| -> Vec<String> {
        let rows = m.csv_rows();
        rows.map(|(metric, key, value)| format!("{metric},{key},{value}"))
            .collect()
    };
    let day = metrics(&[("mini/a_flat_1", 24_960), ("mini/a_flat_4", 100_000)]);
    let none = [
        "mietminderungen,,0",
        "mietminderung_cent,,0",
        "kuendigungen_mieter,,0",
        "auszuege_mieter,,0",
    ];
    let mut expected = vec![
        "zufriedenheit,mini/a_flat_1,24.9",
        "zufriedenheit,mini/a_flat_4,100.0",
        "zufriedenheit_mittel,,62.4",
        "zufriedenheit_min,,24.9",
    ];
    expected.extend(none);
    assert_eq!(rows(&day), expected);
    assert_eq!(rows(&SatisfactionMetrics::default()), none);
    assert_eq!(points(1_050), "1.0");
}

/// Über einen Lauf mit nie reparierter Heizung gleichen die Tageswerte dem
/// Zustand am Tagesende, die Minderung steht am Zahltag, und die Zeile am
/// Laufende nennt den kleinsten Wert mit Wohnung und Tag.
#[test]
fn satisfaction_metrics_follow_the_state() {
    const FLAT: &str = "mini/c_flat_1";
    let (config, registry) = neglected_radiator(8, Vec::new());
    let mut states = Vec::new();
    let mut own = Money::ZERO;
    let mut reduced = Vec::new();
    let report = run_with_hook(&config, &registry, |sim| {
        if sim.now().tick_of_day() == 0 {
            let contracts = &sim.contracts().active;
            let values = sim.satisfaction().0.iter();
            states.push(
                values
                    .map(|(id, s)| (contracts[id].unit.0.clone(), s.value_milli))
                    .collect::<BTreeMap<_, _>>(),
            );
            // Minderungen des vergangenen Tages, hier selbst gezählt. Andere
            // Wohnungen dürfen eigene haben; in acht Tagen endet kein Vertrag.
            let (mut count, mut sum) = (0, Money::ZERO);
            for contract in contracts.values() {
                let Some(charge) = contract.last_charge else {
                    continue;
                };
                if charge.due.day() + 1 == sim.now().day() && charge.reduction > Money::ZERO {
                    count += 1;
                    sum += charge.reduction;
                    if contract.unit.0 == FLAT {
                        own = charge.reduction;
                    }
                }
            }
            reduced.push((count, sum));
        }
    })
    .unwrap();
    assert!(own.is_positive());
    // Belastet wurden am Zahltag alle, gemindert nicht alle.
    assert_eq!(report.days[7].rent.charges, 13);
    assert!((1..13).contains(&reduced[7].0), "{reduced:?}");
    assert_eq!(states.len(), 8);
    for ((metrics, state), reduced) in report.days.iter().zip(&states).zip(&reduced) {
        let (day, m) = (metrics.day, &metrics.satisfaction);
        assert_eq!(&m.tenants, state, "Tag {day}");
        assert_eq!(m.tenants.len(), 13);
        assert_eq!(m.mean_milli, Some(state.values().sum::<u32>() / 13));
        assert_eq!(m.min_milli, state.values().copied().min());
        assert_eq!((m.reductions, m.reduction), *reduced, "Tag {day}");
        assert_eq!(m.reductions > 0, day == 8, "Tag {day}");
    }
    // Startwert am ersten Tag, danach fällt die Wohnung ohne Heizung ab. Wie weit
    // und ob als tiefste, hängt auch an Kälte und Mängeln anderer.
    assert!(states[0].values().all(|&v| v == 80_000));
    assert!(states[7][FLAT] < 80_000);
    let days = (1u64..).zip(&states);
    let values = days.flat_map(|(day, s)| s.iter().map(move |(unit, &v)| (v, day, unit)));
    let (lowest, day, unit) = values.min().unwrap();
    let summary = run_summary(&report).unwrap();
    let end = format!("kleinster Wert {} (`{unit}`, Tag {day})", points(lowest));
    assert!(summary.ends_with(&end), "{summary}");

    // Der Block steht vor der Miete.
    let csv = report.to_csv();
    let last = &report.days[7].satisfaction;
    let (n, cents) = (last.reductions, last.reduction.cents());
    let expected = format!(
        "\n8,mietminderungen,,{n}\n8,mietminderung_cent,,{cents}\n8,kuendigungen_mieter,,{}\n\
         8,auszuege_mieter,,{}\n8,miete_faellig,",
        last.notices, last.move_outs
    );
    assert!(csv.contains(&expected));
    assert!(csv.contains(&format!("\n1,zufriedenheit,{FLAT},80.0\n")));
}

/// Kündigung und Auszug stehen an ihrem Tag im Report, so oft wie in den
/// Mietereignissen, und zählen nicht als Räumung. Kurze Fristen: zwei Tage unter
/// 75, ein Tag bis zum Auszug.
#[test]
fn notices_and_move_outs_are_counted_on_their_day() {
    let (mut config, mut registry) = neglected_radiator(5, Vec::new());
    config.expectations = vec![Expectation::MoneyConservation];
    let rules = &mut registry.balance.satisfaction;
    rules.notice_below = 75;
    rules.notice_after_days = 2;
    rules.notice_period_days = 1;
    let flat = contract_id("mini", "c_flat_1");
    let (mut notices, mut move_outs) = (vec![0; 6], vec![0; 6]);
    let mut own = Vec::new();
    let report = run_with_hook(&config, &registry, |sim| {
        for event in sim.drain_rent_events() {
            let day = event.at.day() as usize + 1;
            match event.kind {
                RentEventKind::NoticeByTenant { .. } => notices[day] += 1,
                RentEventKind::Ended {
                    cause: EndCause::TenantNotice,
                    ..
                } => move_outs[day] += 1,
                _ => continue,
            }
            if event.contract == flat {
                own.push(day);
            }
        }
    })
    .unwrap();
    assert_eq!(report.violations, Vec::new());
    assert_eq!(own, [3, 4]);
    let vacant_before = report.days[0].rent.vacant;
    let mut gone = 0;
    for metrics in &report.days {
        let (day, m) = (metrics.day as usize, &metrics.satisfaction);
        assert_eq!(
            (m.notices, m.move_outs),
            (notices[day], move_outs[day]),
            "Tag {day}"
        );
        gone += m.move_outs;
        assert_eq!(m.tenants.contains_key("mini/c_flat_1"), day < 4);
        let rent = &metrics.rent;
        assert_eq!(
            (rent.terminations, rent.evictions, rent.dissolutions),
            (0, 0, 0)
        );
        assert_eq!(rent.vacant, vacant_before + gone);
    }
    let csv = report.to_csv();
    assert!(csv.contains(&format!("\n3,kuendigungen_mieter,,{}\n", notices[3])));
    assert!(csv.contains(&format!("\n4,auszuege_mieter,,{}\n", move_outs[4])));
}
