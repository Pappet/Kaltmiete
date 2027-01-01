use super::*;
use crate::economy::BookingPurpose;
use crate::maintenance::{DAILY_WEAR_START, DefectId, DefectReport, FailureOrigin};
use crate::objects::{ObjectIndex, SmartObject};
use crate::population::{contract_id, household_id, object_id};
use crate::test_support::rent_at;
use crate::world::SimWorld;
use city_core::{AgentId, Money};
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn required(registry: &Registry) -> Vec<(String, u32)> {
    let sim = SimWorld::new(1, registry);
    let map = sim.world().resource::<RequiredObjects>().0.clone();
    map.into_iter().collect()
}

fn expect(pairs: &[(&str, u32)]) -> Vec<(String, u32)> {
    pairs.iter().map(|(ty, p)| ((*ty).into(), *p)).collect()
}

/// Heizkörper, Wasserhahn, Küchenspüle und Herd; Bett, Toilette und Dusche nicht (Festlegung 16 aus #61).
#[test]
fn shipped_required_objects() {
    assert_eq!(
        required(&registry()),
        expect(&[
            ("faucet", 20),
            ("kitchen_sink", 20),
            ("radiator", 40),
            ("stove", 20)
        ])
    );
}

/// Wasserhahn und Küchenspüle tragen `water` und `washing`, die Dusche nur `washing`: Trägt
/// ein Typ mehrere Pflicht-Tags, gilt der höchste Satz, gleich in welcher
/// Reihenfolge sie stehen.
#[test]
fn highest_rate_of_several_tags_applies() {
    let mut registry = registry();
    for (water, washing, faucet) in [(20, 30, 30), (30, 20, 30)] {
        registry.balance.rent_reduction.required =
            [("water".to_owned(), water), ("washing".to_owned(), washing)].into();
        assert_eq!(
            required(&registry),
            expect(&[
                ("faucet", faucet),
                ("kitchen_sink", faucet),
                ("shower", washing)
            ])
        );
    }
}

// ---------------------------------------------------------------------------
// Bewertung mit direkt gesetzten Defekten und Zählern
// ---------------------------------------------------------------------------

/// Wohnung der Prüfungen: drei Mitglieder, Heizkörper, Wasserhahn, Herd.
const FLAT: &str = "c_flat_1";
const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const DAY: u64 = SimTime::TICKS_PER_DAY;

fn mini() -> SimWorld {
    mini_with(|_| {})
}

/// `mini` mit geänderten Regeln im Content.
fn mini_with(change: impl FnOnce(&mut Registry)) -> SimWorld {
    let mut registry = registry();
    change(&mut registry);
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim
}

fn flat() -> ContractId {
    contract_id("mini", FLAT)
}

/// Bewertung des Vertrags `id` am Tag `day`.
fn morning(id: ContractId, day: u64) -> SimTime {
    SimTime(day * DAY + DAILY_WEAR_START + slot_of(id) as u64 * SimTime::NEEDS_PERIOD)
}

/// Stellt die Uhr auf die Staffel von [`FLAT`] am Tag `day` und ruft nur das
/// System. Liefert Wert und `low_days`.
fn assess_on(sim: &mut SimWorld, day: u64) -> (u32, u32) {
    let world = sim.world_mut();
    world.resource_mut::<Clock>().now = morning(flat(), day);
    satisfaction_tick(world);
    let entry = &sim.satisfaction().0[&flat()];
    (entry.value_milli, entry.low_days)
}

fn parts(sim: &SimWorld) -> SatisfactionParts {
    sim.satisfaction_details().0[&flat()]
}

/// Setzt einen Defekt am Objekt `key`, ohne dass die Welt weiterläuft.
fn defect(
    sim: &mut SimWorld,
    key: &str,
    failed_at: SimTime,
    reported_at: Option<SimTime>,
    fixed_at: Option<SimTime>,
) {
    let world = sim.world_mut();
    let object = object_id("mini", key);
    let entity = world.resource::<ObjectIndex>().0[&object];
    let SmartObject { type_id, place, .. } = world.get::<SmartObject>(entity).unwrap().clone();
    let unit = key.split_once("_flat_").map(|(house, rest)| {
        let nr = rest.split_once('_').unwrap().0;
        UnitKey(format!("mini/{house}_flat_{nr}"))
    });
    let mut defects = world.resource_mut::<Defects>();
    let id = DefectId(1_000 + (defects.open.len() + defects.closed.len()) as u32);
    let defect = Defect {
        id,
        object,
        type_id,
        place,
        unit,
        owner: None,
        origin: FailureOrigin::Test,
        failed_at,
        report: reported_at.map(|reported_at| DefectReport {
            reported_at,
            reporter: AgentId(1),
            household: None,
            deadline: None,
        }),
        fixed_at,
        job: None,
        retry_at: None,
    };
    let map = if fixed_at.is_some() {
        &mut defects.closed
    } else {
        &mut defects.open
    };
    map.insert(id, defect);
}

/// Behebt alle offenen Defekte.
fn fix_all(sim: &mut SimWorld, at: SimTime) {
    let defects = sim.world_mut().resource_mut::<Defects>().into_inner();
    for (id, mut defect) in std::mem::take(&mut defects.open) {
        defect.fixed_at = Some(at);
        defects.closed.insert(id, defect);
    }
}

fn members(sim: &SimWorld) -> Vec<AgentId> {
    let households = &sim.world().resource::<Households>().0;
    households[&household_id("mini", FLAT)].members.clone()
}

/// `minutes` wache Minuten unter 18 °C mehr für ein Mitglied.
fn chill(sim: &mut SimWorld, member: AgentId, minutes: u64) {
    let world = sim.world_mut();
    let entity = world.resource::<AgentIndex>().0[&member];
    // Die Komponente kommt sonst mit dem ersten Klimatakt.
    let mut exposure = world
        .get::<ClimateExposure>(entity)
        .copied()
        .unwrap_or_default();
    exposure.cool_awake_ticks += minutes * SimTime::TICKS_PER_MINUTE;
    world.entity_mut(entity).insert(exposure);
}

fn chill_all(sim: &mut SimWorld, minutes: u64) {
    for member in members(sim) {
        chill(sim, member, minutes);
    }
}

type Lay = fn(&mut SimWorld, SimTime);

/// Jeder Teilfaktor einzeln, die beiden anderen bleiben bei 100. Bewertet wird
/// an Tag 20, der Vergleich beginnt an Tag 19.
#[test]
fn factors_follow_formula() {
    let cases: &[(&str, Lay, [u32; 4])] = &[
        ("nichts", |_, _| {}, [FULL, FULL, FULL, 100_000]),
        // Pflichtobjekte: 6 von 24 Stunden, auch ungemeldet.
        (
            "Heizung seit 6 h",
            |sim, now| defect(sim, "c_flat_1_radiator", ago(now, 6 * HOUR), None, None),
            [75_000, FULL, FULL, 86_111],
        ),
        (
            "Herd ganz im Fenster",
            |sim, now| {
                let (from, to) = (ago(now, 20 * HOUR), ago(now, 8 * HOUR));
                defect(sim, "c_flat_1_stove", from, None, Some(to));
            },
            [50_000, FULL, FULL, 72_222],
        ),
        (
            "Hahn seit Tagen",
            |sim, now| defect(sim, "c_flat_1_faucet", ago(now, 5 * DAY), None, None),
            [0, FULL, FULL, 44_444],
        ),
        (
            "vor dem Fenster behoben",
            |sim, now| {
                let (from, to) = (ago(now, 3 * DAY), ago(now, DAY));
                defect(sim, "c_flat_1_faucet", from, None, Some(to));
            },
            [FULL, FULL, FULL, 100_000],
        ),
        (
            "Bett ist kein Pflichtobjekt",
            |sim, now| defect(sim, "c_flat_1_bed_1", ago(now, 5 * DAY), None, None),
            [FULL, FULL, FULL, 100_000],
        ),
        (
            "Mangel beim Nachbarn",
            |sim, now| {
                let failed = ago(now, 5 * DAY);
                defect(sim, "c_flat_2_radiator", failed, Some(failed), None);
            },
            [FULL, FULL, FULL, 100_000],
        ),
        // Temperatur: bis 60 Minuten je Kopf frei, ab 120 voll.
        (
            "60 Minuten kühl",
            |sim, _| chill_all(sim, 60),
            [FULL, FULL, FULL, 100_000],
        ),
        (
            "103 Minuten kühl",
            |sim, _| chill_all(sim, 103),
            [FULL, 28_333, FULL, 84_074],
        ),
        (
            "120 Minuten kühl",
            |sim, _| chill_all(sim, 120),
            [FULL, 0, FULL, 77_777],
        ),
        (
            "einer von dreien 270 Minuten",
            |sim, _| {
                let first = members(sim)[0];
                chill(sim, first, 270);
            },
            [FULL, 50_000, FULL, 88_888],
        ),
        // Reaktionszeit: ein Tag frei, ab sieben Tagen voll.
        (
            "Bett seit einem Tag gemeldet",
            |sim, now| {
                let failed = ago(now, DAY);
                defect(sim, "c_flat_1_bed_1", failed, Some(failed), None);
            },
            [FULL, FULL, FULL, 100_000],
        ),
        (
            "Bett seit vier Tagen gemeldet",
            |sim, now| {
                let (failed, reported) = (ago(now, 6 * DAY), ago(now, 4 * DAY));
                defect(sim, "c_flat_1_bed_1", failed, Some(reported), None);
            },
            [FULL, FULL, 50_000, 88_888],
        ),
        (
            "nach vier Tagen behoben, vor sechs Tagen",
            |sim, now| {
                let (failed, fixed) = (ago(now, 10 * DAY), ago(now, 6 * DAY));
                defect(sim, "c_flat_1_faucet", failed, Some(failed), Some(fixed));
            },
            [FULL, FULL, 50_000, 88_888],
        ),
        (
            "nach vier Tagen behoben, vor sieben Tagen",
            |sim, now| {
                let (failed, fixed) = (ago(now, 11 * DAY), ago(now, 7 * DAY));
                defect(sim, "c_flat_1_faucet", failed, Some(failed), Some(fixed));
            },
            [FULL, FULL, FULL, 100_000],
        ),
        (
            "der langsamste Mangel zählt",
            |sim, now| {
                for (key, days) in [("bed_1", 2), ("bed_2", 7), ("bed_3", 3)] {
                    let failed = ago(now, days * DAY);
                    let key = format!("c_flat_1_{key}");
                    defect(sim, &key, failed, Some(failed), None);
                }
            },
            [FULL, FULL, 0, 77_777],
        ),
    ];
    for (name, lay, [objects, temperature, reaction, target]) in cases {
        let mut sim = mini();
        assert_eq!(members(&sim).len(), 3);
        // Was vor der letzten Bewertung war, zählt nicht mehr.
        chill_all(&mut sim, 500);
        assert_eq!(assess_on(&mut sim, 19), (80_000, 0), "{name}");
        let now = morning(flat(), 20);
        lay(&mut sim, now);
        // Vom Startwert 80 läuft der Wert auf das Ziel zu, höchstens 12 hinunter
        // und 6 hinauf: Auch Kälte allein (77.777) drückt ihn.
        let value = (*target).clamp(68_000, 86_000);
        assert_eq!(assess_on(&mut sim, 20), (value, 0), "{name}");
        let got = parts(&sim);
        assert_eq!(got.at, now, "{name}");
        assert_eq!(
            (got.objects, got.temperature, got.reaction, got.target),
            (*objects, *temperature, *reaction, *target),
            "{name}"
        );
    }
}

fn ago(now: SimTime, ticks: u64) -> SimTime {
    SimTime(now.ticks() - ticks)
}

/// Dieselbe Stunde mit mehreren defekten Pflichtobjekten zählt einmal; getrennte
/// Zeiten zählen zusammen.
#[test]
fn overlapping_defects_count_once() {
    let now = morning(flat(), 20);
    let expected = |hours: u64| falling(hours * HOUR, 0, DAY);
    // Stunden vor der Bewertung: von, bis.
    for (spans, hours) in [
        (&[(10, 4), (6, 0), (9, 8)][..], 10),
        (&[(6, 0), (9, 8), (10, 4)], 10),
        (&[(20, 18), (5, 0)], 7),
        (&[(40, 20), (22, 19)], 5),
        (&[(12, 6), (6, 0)], 12),
        (&[(30, 0), (30, 0), (1, 0)], 24),
    ] {
        let mut sim = mini();
        assess_on(&mut sim, 19);
        for (key, &(from, to)) in ["radiator", "faucet", "stove"].iter().zip(spans) {
            let fixed = (to > 0).then(|| ago(now, to * HOUR));
            let key = format!("c_flat_1_{key}");
            defect(&mut sim, &key, ago(now, from * HOUR), None, fixed);
        }
        assess_on(&mut sim, 20);
        assert_eq!(parts(&sim).objects, expected(hours), "{spans:?}");
    }
}

/// Höchstens 12 Punkte am Tag hinunter und 6 hinauf; `low_days` zählt in Folge
/// und beginnt wieder bei 0, sobald der Wert 25 erreicht.
#[test]
fn value_drops_and_recovers_stepwise() {
    let mut sim = mini();
    assert_eq!(assess_on(&mut sim, 0), (80_000, 0));
    assert!(sim.satisfaction_details().0.is_empty());
    let start = morning(flat(), 0);
    defect(&mut sim, "c_flat_1_radiator", start, Some(start), None);
    let mut day = 0;
    let mut next = |sim: &mut SimWorld, cool| {
        day += 1;
        chill_all(sim, cool);
        assess_on(sim, day)
    };
    // Tag 5: Reaktion 33,3 und sonst 0, Ziel 7,4.
    for expected in [
        (68_000, 0),
        (56_000, 0),
        (44_000, 0),
        (32_000, 0),
        (20_000, 1),
        (8_000, 2),
        (0, 3),
        (0, 4),
    ] {
        assert_eq!(next(&mut sim, 200), expected);
    }
    fix_all(&mut sim, morning(flat(), 8));
    for expected in [
        (6_000, 5),
        (12_000, 6),
        (18_000, 7),
        (24_000, 8),
        (30_000, 0),
    ] {
        assert_eq!(next(&mut sim, 0), expected);
    }
    // Die späte Behebung wirkt noch bis Tag 15 nach, danach geht es bis 100.
    let values: Vec<u32> = (0..13).map(|_| next(&mut sim, 0).0).collect();
    assert_eq!(values[0], 36_000);
    assert!(values.windows(2).all(|w| w[1] == (w[0] + 6_000).min(FULL)));
    assert_eq!(values[12], FULL);
}

/// Ein Wasserhahn, den niemand repariert, drückt den Wert allein unter 25, ohne
/// jede Kälte: auf 22,2 ab Tag 7.
#[test]
fn neglected_faucet_alone_goes_below_threshold() {
    let mut sim = mini();
    assess_on(&mut sim, 0);
    let start = morning(flat(), 0);
    defect(&mut sim, "c_flat_1_faucet", start, Some(start), None);
    let days: Vec<_> = (1..=14).map(|day| assess_on(&mut sim, day)).collect();
    let values = [68_000, 56_000, 44_000, 33_333, 29_629, 25_925, 22_222];
    for (day, value) in (1..).zip(values) {
        assert_eq!(days[day - 1].0, value, "Tag {day}");
    }
    let low: Vec<u32> = days.iter().map(|d| d.1).collect();
    assert_eq!(low, [0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
}

/// Der erste Morgen legt den Startwert aus dem Content an.
#[test]
fn first_morning_uses_the_start_from_the_content() {
    let mut sim = mini_with(|registry| registry.balance.satisfaction.start = 63);
    assert_eq!(assess_on(&mut sim, 0), (63_000, 0));
}

/// Zieht ein Mitglied allein aus, fehlt sein Zähler in der Summe: Der nächste
/// Tag gilt als warm, danach zählt wieder jede Minute.
#[test]
fn leaving_member_does_not_count_as_cold() {
    let mut sim = mini();
    chill_all(&mut sim, 300);
    assess_on(&mut sim, 0);
    let leaving = members(&sim)[0];
    assert!(sim.despawn_agent(leaving));
    chill_all(&mut sim, 100);
    assess_on(&mut sim, 1);
    assert_eq!(parts(&sim).cool_minutes_per_head, 0);
    chill_all(&mut sim, 90);
    assess_on(&mut sim, 2);
    assert_eq!(parts(&sim).cool_minutes_per_head, 90);
}

// ---------------------------------------------------------------------------
// Lauf der Welt
// ---------------------------------------------------------------------------

/// Am ersten Morgen bekommt jeder Vertrag den Startwert, ab dem zweiten wird er
/// einmal am Tag in seiner Staffel bewertet. Die Spielerwohnung ohne Vertrag hat
/// keinen Eintrag.
#[test]
fn every_contract_is_assessed_once_a_day() {
    let mut sim = mini();
    let ids: Vec<ContractId> = sim.contracts().active.keys().copied().collect();
    assert_eq!(ids.len(), 13);
    let slots: std::collections::BTreeSet<usize> = ids.iter().map(|&id| slot_of(id)).collect();
    assert!(slots.len() > 4, "gestaffelt: {slots:?}");
    sim.run_until(SimTime::at(0, 4, 0), true);
    assert!(sim.satisfaction().0.is_empty());
    sim.run_until(SimTime::at(0, 5, 15) + 1, true);
    assert!(sim.satisfaction().0.keys().eq(&ids));
    for entry in sim.satisfaction().0.values() {
        assert_eq!((entry.value_milli, entry.low_days), (80_000, 0));
    }
    assert!(sim.satisfaction_details().0.is_empty());
    for day in 1..=2 {
        let before = sim.satisfaction().clone();
        sim.run_until(SimTime::at(day, 4, 0), true);
        assert_eq!(*sim.satisfaction(), before);
        sim.run_until(SimTime::at(day, 5, 15) + 1, true);
        assert!(sim.satisfaction_details().0.keys().eq(&ids));
        for (&id, parts) in &sim.satisfaction_details().0 {
            assert_eq!(parts.at, morning(id, day));
        }
        for (id, entry) in &sim.satisfaction().0 {
            let (last, now) = (before.0[id].value_milli, entry.value_milli);
            assert!(now + 12_000 >= last && now <= last + 6_000, "{last} {now}");
        }
    }
}

/// Endet der Vertrag, verschwinden Zufriedenheit und Teilfaktoren: wenn das
/// letzte Mitglied einzeln geht und nach einer Räumung. Die nächste Staffel
/// prüft, dass kein Eintrag ohne Vertrag bleibt.
#[test]
fn dissolved_household_drops_satisfaction() {
    let mut sim = mini();
    let evicted = contract_id("mini", "b_flat_5");
    sim.run_until(SimTime::at(1, 6, 0), true);
    for id in [flat(), evicted] {
        assert!(sim.satisfaction().0.contains_key(&id));
        assert!(sim.satisfaction_details().0.contains_key(&id));
    }
    for member in members(&sim) {
        assert!(sim.satisfaction().0.contains_key(&flat()));
        assert!(sim.despawn_agent(member));
    }
    assert!(!sim.satisfaction().0.contains_key(&flat()));
    assert!(!sim.satisfaction_details().0.contains_key(&flat()));

    let eight = SimTime::at(1, 8, 0);
    assert!(sim.force_eviction_for_test(evicted, eight));
    sim.run_until(eight, true);
    assert!(sim.satisfaction().0.contains_key(&evicted));
    sim.run_until(eight + 1, true);
    assert!(sim.contracts().ended.contains_key(&evicted));
    assert!(!sim.satisfaction_details().0.contains_key(&evicted));

    sim.run_until(SimTime::at(2, 6, 0), true);
    let active = sim.contracts().active.keys();
    assert!(sim.satisfaction().0.keys().eq(active));
    assert_eq!(sim.satisfaction().0.len(), 11);
}

/// Wert, Zähler, Kältestand und Vertrag gehen in den Hash, ebenso, ob es einen
/// Eintrag gibt.
#[test]
fn hash_changes_with_every_satisfaction_field() {
    let entry = TenantSatisfaction {
        value_milli: 80_000,
        low_days: 1,
        cool_seen: 2,
    };
    let (id, other) = (flat(), contract_id("mini", "c_flat_2"));
    let with = |entry: TenantSatisfaction| BTreeMap::from([(id, entry)]);
    let states = [
        ("leer", BTreeMap::new()),
        ("Eintrag", with(entry.clone())),
        ("ID", BTreeMap::from([(other, entry.clone())])),
        (
            "Anzahl",
            BTreeMap::from([(id, entry.clone()), (other, entry.clone())]),
        ),
        (
            "value_milli",
            with(TenantSatisfaction {
                value_milli: 80_001,
                ..entry.clone()
            }),
        ),
        (
            "low_days",
            with(TenantSatisfaction {
                low_days: 2,
                ..entry.clone()
            }),
        ),
        (
            "cool_seen",
            with(TenantSatisfaction {
                cool_seen: 3,
                ..entry
            }),
        ),
    ];
    let mut sim = mini();
    let mut seen = BTreeMap::new();
    for (name, state) in states {
        sim.world_mut().resource_mut::<Satisfaction>().0 = state;
        assert_eq!(seen.insert(sim.state_hash(), name), None, "{name}");
    }
}

/// Der Zeitraum einer Mietminderung folgt aus Meldung und Behebung des Defekts.
/// Beide gehen in den Hash, ein eigenes Feld gibt es nicht.
#[test]
fn hash_changes_with_report_and_repair_time() {
    let day = |d| SimTime::at(d, 9, 0);
    let mut seen = BTreeMap::new();
    for (reported, fixed) in [
        (None, Some(5)),
        (Some(1), Some(5)),
        (Some(2), Some(5)),
        (Some(1), Some(6)),
        (Some(1), None),
        (Some(2), None),
    ] {
        let mut sim = mini();
        let (reported_at, fixed_at) = (reported.map(day), fixed.map(day));
        defect(&mut sim, "c_flat_1_radiator", day(0), reported_at, fixed_at);
        let case = (reported, fixed);
        assert_eq!(seen.insert(sim.state_hash(), case), None, "{case:?}");
    }
}

/// Teilfaktoren, Regeln und Pflichtobjekte sind kein Zustand.
#[test]
fn details_are_not_hashed() {
    let mut sim = mini();
    assess_on(&mut sim, 0);
    let details = |sim: &SimWorld| sim.satisfaction_details().clone();
    assess_on(&mut sim, 1);
    let hash = sim.state_hash();
    let before = details(&sim);
    assert!(!before.0.is_empty());
    let world = sim.world_mut();
    world.resource_mut::<SatisfactionDetails>().0.clear();
    world
        .resource_mut::<SatisfactionRules>()
        .balance
        .notice_below = 99;
    world.resource_mut::<RequiredObjects>().0.clear();
    assert_ne!(details(&sim), before);
    assert_eq!(sim.state_hash(), hash);
}

/// Voller Lauf und Ereignissprung bewerten gleich, mit Mangel und unzufriedenen
/// Tagen, vor, in und nach der Staffel.
#[test]
fn satisfaction_fast_path_matches_full_run() {
    let run = |fast: bool| {
        let mut registry = registry();
        registry.balance.satisfaction.notice_below = 100;
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        assert!(sim.fail_object_for_test(object_id("mini", "c_flat_1_radiator")));
        let mut trace = Vec::new();
        for day in 0..=2 {
            for (hour, minute) in [(4, 0), (4, 37), (5, 15), (5, 20)] {
                sim.run_until(SimTime::at(day, hour, minute) + 1, fast);
                trace.push((sim.state_hash(), sim.satisfaction().clone()));
            }
        }
        (trace, sim.satisfaction_details().clone())
    };
    let fast = run(true);
    let last = &fast.0.last().unwrap().1.0[&flat()];
    assert!(last.low_days == 2 && last.cool_seen > 0, "{last:?}");
    assert_eq!(fast, run(false));
}

// ---------------------------------------------------------------------------
// Mietminderung
// ---------------------------------------------------------------------------

/// Mangel an `object` der Wohnung [`FLAT`], gemeldet und behoben zu festen
/// Zeiten.
type Flaw = (&'static str, SimTime, Option<SimTime>);

/// Setzt statt aller bisherigen Defekte die Mängel `flaws`, wie sie zum
/// Zeitpunkt `now` in der Welt stehen: Spätere Meldungen und Behebungen fehlen.
fn set_flaws(sim: &mut SimWorld, flat: &str, flaws: &[Flaw], now: SimTime) {
    *sim.world_mut().resource_mut::<Defects>() = Defects::default();
    for &(object, reported, fixed) in flaws {
        let key = format!("{flat}_{object}");
        let reported_by_now = (reported <= now).then_some(reported);
        let fixed_by_now = fixed.filter(|&at| at <= now);
        defect(sim, &key, reported, reported_by_now, fixed_by_now);
    }
}

/// Minderung für [`FLAT`] zur Zeit `now`.
fn reduction_at(sim: &mut SimWorld, flaws: &[Flaw], now: SimTime) -> Money {
    set_flaws(sim, FLAT, flaws, now);
    let contract = &sim.contracts().active[&flat()];
    assert_eq!(contract.cold_rent, Money::from_euros(144));
    crate::rent::reduction_for(sim.world(), contract, now)
}

const fn payday(day: u64) -> SimTime {
    SimTime::at(day, 8, 0)
}

/// Fälligkeitstag und erwartete Minderung in Cent.
type Due = (u64, i64);

/// Die Tagesbeispiele aus Notiz 0047 bei 144 € Kaltmiete, dazu Fälligkeiten vor
/// Tag 7: Dort beginnt das Fenster mit dem Spiel.
#[test]
fn reduction_day_examples() {
    let at = SimTime::at;
    let examples: [(&str, &[Flaw], &[Due]); 8] = [
        (
            "Heizung ab Montag, nie behoben",
            &[("radiator", at(0, 9, 0), None)],
            &[(7, 4_114), (14, 5_760), (21, 5_760)],
        ),
        (
            "am dritten Tag behoben",
            &[("radiator", at(8, 9, 0), Some(at(10, 15, 0)))],
            &[(14, 0)],
        ),
        (
            "am vierten Tag behoben",
            &[("radiator", at(8, 9, 0), Some(at(11, 7, 0)))],
            &[(14, 823)],
        ),
        (
            "über das Wochenende, am Zahltag behoben",
            &[("radiator", at(4, 18, 0), Some(at(7, 10, 0)))],
            &[(7, 823), (14, 0)],
        ),
        (
            "Hahn ab Samstag, nie behoben",
            &[("faucet", at(5, 12, 0), None)],
            &[(7, 0), (14, 2_880)],
        ),
        (
            "Hahn und später Heizung, höchster Satz",
            &[
                ("faucet", at(7, 12, 0), None),
                ("radiator", at(9, 12, 0), None),
            ],
            &[(14, 3_291)],
        ),
        (
            "Fälligkeit vor Tag 7",
            &[("radiator", at(0, 0, 30), None)],
            &[(0, 0), (2, 0), (3, 823), (6, 3_291)],
        ),
        (
            "Bett ist kein Pflichtobjekt",
            &[("bed_1", at(0, 9, 0), None)],
            &[(7, 0), (14, 0)],
        ),
    ];
    let mut sim = mini();
    for (name, flaws, dues) in examples {
        for &(day, cents) in dues {
            let found = reduction_at(&mut sim, flaws, payday(day));
            assert_eq!(found, Money(cents), "{name}, Tag {day}");
        }
    }
}

/// Meldung an Tag n: nichts für n und n+1, ab n+2 ein Tagessatz, gleich ob kurz
/// nach oder kurz vor Mitternacht gemeldet. Ein Tag zählt erst, wenn er vorbei
/// ist. Ohne Meldung nie.
#[test]
fn reduction_starts_two_days_after_report() {
    let mut sim = mini();
    for reported in [SimTime::at(3, 0, 5), SimTime::at(3, 23, 55)] {
        let flaw = [("radiator", reported, None)];
        for (now, cents) in [(4, 0), (5, 0), (6, 823), (7, 1_646)] {
            assert_eq!(reduction_at(&mut sim, &flaw, payday(now)), Money(cents));
        }
    }
    set_flaws(&mut sim, FLAT, &[], payday(14));
    defect(&mut sim, "c_flat_1_radiator", SimTime::ZERO, None, None);
    let contract = &sim.contracts().active[&flat()];
    let found = crate::rent::reduction_for(sim.world(), contract, payday(14));
    assert_eq!(found, Money::ZERO, "ungemeldet");
}

/// Der erste geminderte Tag kommt aus dem Content: Mit `from_day` 1 zählt schon
/// der Meldetag, mit 5 erst der vierte danach.
#[test]
fn reduction_start_comes_from_the_content() {
    let radiator = [("radiator", SimTime::at(5, 9, 0), None)];
    for (from_day, cents) in [(1, 1_646), (3, 0), (5, 0)] {
        let mut sim = mini_with(|registry| registry.balance.rent_reduction.from_day = from_day);
        assert_eq!(reduction_at(&mut sim, &radiator, payday(7)), Money(cents));
    }
    let mut sim = mini_with(|registry| registry.balance.rent_reduction.from_day = 5);
    // Tag 9 bis 13.
    assert_eq!(reduction_at(&mut sim, &radiator, payday(14)), Money(4_114));
}

/// Heizung mindert doppelt so stark wie Hahn und Herd; 1 bis 7 volle Tage.
#[test]
fn heating_rate_is_higher() {
    let mut sim = mini();
    let heating = [823, 1_646, 2_469, 3_291, 4_114, 4_937, 5_760];
    let other = [411, 823, 1_234, 1_646, 2_057, 2_469, 2_880];
    for (object, amounts) in [("radiator", heating), ("faucet", other), ("stove", other)] {
        for (full_days, cents) in (1..).zip(amounts) {
            // Der letzte zählende Tag ist Tag 13.
            let reported = SimTime::at(12 - full_days, 12, 0);
            let found = reduction_at(&mut sim, &[(object, reported, None)], payday(14));
            assert_eq!(found, Money(cents), "{object}, {full_days} Tage");
        }
    }
}

/// Nach der Behebung endet die Minderung; ein neuer Mangel am selben Objekt
/// beginnt wieder bei Tag 1.
#[test]
fn reduction_ends_with_repair() {
    let mut sim = mini();
    let first = ("radiator", SimTime::at(5, 9, 0), Some(SimTime::at(9, 9, 0)));
    let again = ("radiator", SimTime::at(11, 9, 0), None);
    // Tag 7 und 8, danach ist die Heizung heil.
    assert_eq!(reduction_at(&mut sim, &[first], payday(14)), Money(1_646));
    assert_eq!(reduction_at(&mut sim, &[first], payday(21)), Money::ZERO);
    // Dazu Tag 13; 11 und 12 sind die ersten beiden Tage des neuen Mangels.
    assert_eq!(
        reduction_at(&mut sim, &[first, again], payday(14)),
        Money(2_469)
    );
}

/// Eine volle Woche zu 40 % sind genau 57,60 €, nicht siebenmal gerundete
/// 8,23 € (57,61 €). Beide Fälligkeiten in Folge belasten 110,40 €.
#[test]
fn full_week_rounds_once() {
    let mut sim = mini();
    let radiator = [("radiator", SimTime::at(0, 9, 0), None)];
    for (day, reduction) in [(7, 4_114), (14, 5_760)] {
        set_flaws(&mut sim, FLAT, &radiator, payday(day));
        rent_at(&mut sim, payday(day));
        let contract = &sim.contracts().active[&flat()];
        let charge = contract.last_charge.unwrap();
        assert_eq!(
            (charge.due, charge.reduction),
            (payday(day), Money(reduction))
        );
        assert_eq!(charge.total(), Money(16_800 - reduction));
        // Wer den geminderten Betrag zahlt, ist pünktlich.
        assert_eq!((contract.stats.late, contract.arrears), (0, Money::ZERO));
    }
    let contract = &sim.contracts().active[&flat()];
    assert_eq!(contract.stats.paid, Money(12_686 + 11_040));
    // Die Nebenkosten führt der Eigentümer voll ab, und den Nachbarn trifft nichts.
    assert_eq!(contract.stats.utilities_paid, Money::from_euros(48));
    let neighbour = &sim.contracts().active[&contract_id("mini", "c_flat_2")];
    assert_eq!(neighbour.last_charge.unwrap().reduction, Money::ZERO);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Der Wohnkostenanteil rechnet mit derselben Minderung wie die Belastung im
/// selben Takt: Die Stadt zahlt weniger, der Mieter hat nichts übrig.
#[test]
fn reduction_same_in_benefit_and_charge() {
    const JOBLESS: &str = "a_flat_4";
    let id = contract_id("mini", JOBLESS);
    let mut sim = mini();
    let radiator = [("radiator", SimTime::at(0, 9, 0), None)];
    for (day, reduction) in [(7, 4_114), (14, 5_760)] {
        set_flaws(&mut sim, JOBLESS, &radiator, payday(day));
        sim.drain_bookings();
        rent_at(&mut sim, payday(day));
        let benefit: Vec<Money> = sim
            .drain_bookings()
            .iter()
            .filter(|b| b.purpose == BookingPurpose::HousingBenefit { contract: id })
            .map(|b| b.amount)
            .collect();
        let charge = sim.contracts().active[&id].last_charge.unwrap();
        assert_eq!(charge.reduction, Money(reduction));
        assert_eq!(benefit, [charge.total()], "Tag {day}");
        assert_eq!(charge.total(), Money(16_800 - reduction));
    }
}

/// Vor Vertragsbeginn zählt kein Tag, und eine Belastung an Tag 0 rechnet mit
/// einem leeren Fenster.
#[test]
fn reduction_window_starts_with_the_contract() {
    let mut registry = registry();
    registry.balance.money.wages.first_payment_week = 0;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let radiator = [("radiator", SimTime::ZERO, None)];
    set_flaws(&mut sim, FLAT, &radiator, payday(0));
    rent_at(&mut sim, payday(0));
    let charge = sim.contracts().active[&flat()].last_charge.unwrap();
    assert_eq!((charge.due, charge.reduction), (payday(0), Money::ZERO));

    let contracts = sim.world_mut().resource_mut::<Contracts>().into_inner();
    contracts.active.get_mut(&flat()).unwrap().start = SimTime::at(10, 12, 0);
    // Tag 10 bis 13.
    let found = reduction_at(&mut sim, &radiator, payday(14));
    assert_eq!(found, Money(3_291));
}

mod notice;
