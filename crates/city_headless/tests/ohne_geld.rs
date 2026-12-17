//! Szenario „Ohne Geld“ (Issue #52, Abnahme 4, Notiz 0027): zwei Haushalte
//! ohne Guthaben und ohne Einkommen kommen über 14 Spieltage mit Tafel,
//! Sozialleistung und Einkauf aus, ohne dass eine Erwartung verletzt wird.
//!
//! Mit `debug_assertions` ist der Test ignoriert (O14): Im Dev-Profil
//! (optimiert, mit Debug-Prüfungen) braucht er rund 30 s, im Release-Build
//! 17 s. CI führt ihn im Job „Simulation“ als eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test ohne_geld

use city_content::{HouseholdKind, Registry, ScenarioDef};
use city_core::{HouseholdId, SimTime};
use city_headless::{Report, RunConfig, run};
use city_sim::household::{ChoreStatus, ExpireReason, HouseholdChores};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AccountId, BenefitStats, CreateReason, HouseholdMember, Households, Items, Role, SimWorld,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Die beiden Wohnungen des Szenarios ohne Geld.
const UNITS: [&str; 2] = ["a_flat_4", "c_flat_2"];
/// Ware der Tafel (content/goods.ron).
const FOOD_PARCEL: &str = "food_parcel";
/// Zahltag der Sozialleistung: Tag 7 (0-basiert), Montag 08:00.
const PAYDAY: u64 = 7;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Registry mit angewandtem Szenario und die Lauf-Konfiguration für `seed`.
fn setup(seed: u64) -> (Registry, ScenarioDef, RunConfig) {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root().join("scenarios/ohne_geld_14_tage.ron")).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    (registry, scenario, config)
}

/// Was der Test aus dem Sim-Zustand braucht und der Report nicht zeigt.
#[derive(Debug, Default)]
struct Observed {
    /// Haushalte der Szenario-Wohnungen.
    households: BTreeMap<&'static str, HouseholdId>,
    /// Kassenstand je Wohnung beim Start.
    start_balance: BTreeMap<&'static str, i64>,
    /// Rollen der Mitglieder je Wohnung beim Start.
    roles: BTreeMap<&'static str, Vec<String>>,
    /// Erledigte Einkäufe am Kiosk je Wohnung: Zeitpunkte der Buchung.
    groceries_done: BTreeMap<&'static str, BTreeSet<SimTime>>,
    /// Verfallene Einkaufsaufgaben je Wohnung: Zeitpunkt und Grund.
    groceries_expired: BTreeMap<&'static str, BTreeSet<(SimTime, ExpireReason)>>,
    /// Zustands-Hash um Mitternacht je Spieltag (1-basiert).
    hashes: Vec<String>,
    /// `created[(food_parcel, FoodBank)]` am Ende.
    parcels_created: u64,
    /// Bezieher der Sozialleistung am Zahltag.
    recipients: BTreeSet<HouseholdId>,
}

/// Zweiter Lauf derselben Welt im 5-Minuten-Raster, der den Sim-Zustand
/// liest. Er muss je Tag denselben Hash wie der Report-Lauf haben.
fn observe(registry: &Registry, config: &RunConfig) -> Observed {
    let mut sim = SimWorld::new(config.seed, registry);
    for district in &config.districts {
        sim.populate_district(registry, district).unwrap();
    }
    let mut seen = Observed::default();
    {
        let world = sim.world();
        for hh in world.resource::<Households>().0.values() {
            if let Some(unit) = UNITS.iter().find(|u| **u == hh.unit) {
                seen.households.insert(unit, hh.id);
            }
        }
        let ledger = sim.ledger();
        for (unit, hh) in &seen.households {
            let balance = ledger.balance(&AccountId::Household(*hh)).unwrap();
            seen.start_balance.insert(unit, balance.cents());
        }
        for &entity in world.resource::<AgentIndex>().0.values() {
            let (Some(member), Some(role)) = (
                world.get::<HouseholdMember>(entity),
                world.get::<Role>(entity),
            ) else {
                continue;
            };
            if let Some((unit, _)) = seen.households.iter().find(|(_, hh)| **hh == member.0) {
                seen.roles
                    .entry(unit)
                    .or_default()
                    .push(role.role_id.clone());
            }
        }
    }
    let step = 5 * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        let target = SimTime::from_ticks(sim.now().ticks() + step);
        sim.run_until(target, true);
        sim.drain_task_events();
        let chores = sim.world().resource::<HouseholdChores>();
        for (unit, hh) in &seen.households {
            if let Some(day) = chores.days.get(hh)
                && let Some(chore) = &day.current
                && chore.kind == HouseholdKind::Groceries
            {
                match chore.status {
                    ChoreStatus::Done { at, .. } => {
                        seen.groceries_done.entry(unit).or_default().insert(at);
                    }
                    ChoreStatus::Expired { at, reason } => {
                        seen.groceries_expired
                            .entry(unit)
                            .or_default()
                            .insert((at, reason));
                    }
                    _ => {}
                }
            }
        }
        if sim.now().tick_of_day() == 0 {
            seen.hashes.push(format!("{:016x}", sim.state_hash()));
        }
    }
    let world = sim.world();
    seen.parcels_created = world
        .resource::<Items>()
        .counters()
        .created
        .get(&(FOOD_PARCEL.to_owned(), CreateReason::FoodBank))
        .copied()
        .unwrap_or(0);
    seen.recipients = world
        .resource::<BenefitStats>()
        .recipients
        .get(&PAYDAY)
        .cloned()
        .unwrap_or_default();
    seen
}

/// Tafel-Portionen je Wohnung über die Report-Tage `days` (1-basiert).
fn parcels(report: &Report, unit: &str, days: std::ops::RangeInclusive<u64>) -> u64 {
    let key = format!("mini/{unit}");
    report
        .days
        .iter()
        .filter(|d| days.contains(&d.day))
        .filter_map(|d| d.household.food_bank_portions.get(&key))
        .sum()
}

/// Prüft einen Seed; gibt die Wohnungen zurück, die in Woche 2 am Kiosk
/// eingekauft haben.
fn check_seed(seed: u64) -> BTreeSet<&'static str> {
    let (registry, scenario, config) = setup(seed);
    assert_eq!(scenario.days, 14);
    let report = run(&config, &registry).unwrap();
    let seen = observe(&registry, &config);
    let ctx = format!("Seed {seed}");

    // Vorbedingungen: Das Szenario greift wirklich (sonst wäre es ein
    // normales `mini`).
    assert_eq!(seen.households.len(), 2, "{ctx}: {:?}", seen.households);
    for unit in UNITS {
        assert_eq!(seen.start_balance[unit], 0, "{ctx}: Startguthaben {unit}");
    }
    assert_eq!(seen.roles["a_flat_4"], ["unemployed"], "{ctx}");
    assert_eq!(
        seen.roles["c_flat_2"],
        ["unemployed", "unemployed"],
        "{ctx}: Rollen c_flat_2"
    );
    // Der zweite Lauf ist derselbe Lauf.
    let report_hashes: Vec<&str> = report.days.iter().map(|d| d.hash.as_str()).collect();
    assert_eq!(seen.hashes, report_hashes, "{ctx}: Hash je Tag");

    // Alle Erwartungen über 14 Tage.
    assert!(
        report.violations.is_empty(),
        "{ctx}: {}",
        report
            .violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );

    // Tafel in Woche 1 (Tage 1–7) für beide Haushalte.
    for unit in UNITS {
        assert!(
            parcels(&report, unit, 1..=7) > 0,
            "{ctx}: keine Tafel für {unit}"
        );
    }
    // Jede Tafel-Portion ist als Zufluss gezählt (Summe über alle Haushalte).
    let all: u64 = report
        .days
        .iter()
        .flat_map(|d| d.household.food_bank_portions.values())
        .sum();
    assert!(all > 0, "{ctx}");
    assert_eq!(all, seen.parcels_created, "{ctx}: Tafel-Portionen");

    // Sozialleistung am Zahltag (Tag 7, Montag 08:00) für beide.
    for unit in UNITS {
        assert!(
            seen.recipients.contains(&seen.households[unit]),
            "{ctx}: {unit} ohne Sozialleistung: {:?}",
            seen.recipients
        );
    }
    assert_eq!(
        report.days[PAYDAY as usize].household.benefit_recipients as usize,
        seen.recipients.len(),
        "{ctx}: Bezieher im Report"
    );

    // Woche 2 (ab dem Zahltag): Geld ist kein Hindernis mehr; keine
    // Einkaufsaufgabe verfällt, weil die Kasse nicht reicht. Ob ein Haushalt
    // in Woche 2 überhaupt einkaufen muss, hängt vom Vorrat ab (wer öfter
    // auswärts isst, erreicht den Auslöser nicht) und ob jemand Zeit hat
    // (`NoOneAvailable`); beides ist je Seed Zufall. Dass eingekauft wird,
    // prüft deshalb `ohne_geld_14_tage` über alle Seeds.
    let week2 = SimTime::at(PAYDAY, 0, 0);
    for unit in UNITS {
        let expired = seen
            .groceries_expired
            .get(unit)
            .cloned()
            .unwrap_or_default();
        assert!(
            !expired
                .iter()
                .any(|(at, reason)| *at >= week2 && *reason == ExpireReason::CannotAfford),
            "{ctx}: Einkauf in Woche 2 für {unit} mangels Geld verfallen: {expired:?}"
        );
    }
    UNITS
        .into_iter()
        .filter(|unit| {
            seen.groceries_done
                .get(unit)
                .is_some_and(|done| done.iter().any(|at| *at >= week2))
        })
        .collect()
}

/// Abnahme 4 (Issue #52): „Ohne Geld“ über 14 Spieltage auf den Seeds 1–3.
/// Alle Erwartungen grün; Tafel in Woche 1 und Sozialleistung am Zahltag
/// für beide Haushalte; Einkauf am Kiosk in Woche 2 je Haushalt in
/// mindestens einem Seed, in keinem Seed mangels Geld verfallen; die
/// Tafel-Ausgaben im Report ergeben `created[(food_parcel, FoodBank)]`.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn ohne_geld_14_tage() {
    let mut bought: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    for seed in 1..=3 {
        for unit in check_seed(seed) {
            bought.entry(unit).or_default().push(seed);
        }
    }
    // Einkauf am Kiosk in Woche 2: je Haushalt in mindestens einem Seed.
    for unit in UNITS {
        assert!(
            bought.contains_key(unit),
            "kein Einkauf in Woche 2 für {unit} auf den Seeds 1–3: {bought:?}"
        );
    }
}
