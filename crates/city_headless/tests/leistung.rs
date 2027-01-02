//! Miete gegen Sozialleistung (Notiz 0099): ein Hausbesitzer ohne Stelle über acht Wochen. An
//! jedem Zahltag steht die Leistung fest: 150 € minus dem, was seit dem letzten von den Mieten
//! nach Nebenkosten, Grundsteuer und Raten blieb. Mit Nebenjobs hält er das Haus.
//!
//! `LEISTUNG_SEEDS=24` misst auf den Seeds 1–24, sonst sind es 1–3, mit Nebenjobs 1–9. Mit
//! `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   LEISTUNG_SEEDS=8 cargo test --release -p city_headless --test leistung -- --nocapture

use city_content::{GIG_PALLET_TAG, HouseholdOverride, ObjectOverride, Registry, ScenarioDef};
use city_core::Money;
use city_headless::{PlayerMetrics, RunConfig, run};
use std::path::PathBuf;

const NEED: Money = Money(15_000);
const DAYS: u64 = 57;

/// Die Seeds 1 bis `last`, sofern `LEISTUNG_SEEDS` nichts anderes sagt.
fn seeds(last: u64) -> std::ops::RangeInclusive<u64> {
    let wanted = std::env::var("LEISTUNG_SEEDS").map(|n| n.parse().unwrap());
    1..=wanted.unwrap_or(last)
}

/// Ein Thread je Seed; jeder Lauf für sich rechnet auf einem.
fn each_seed(last: u64, check: impl Fn(u64) + Sync) {
    std::thread::scope(|scope| {
        for seed in seeds(last) {
            let check = &check;
            scope.spawn(move || check(seed));
        }
    });
}

/// `file` über acht Wochen und ohne offene Stelle.
fn scenario(file: &str, seed: u64) -> ScenarioDef {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut scenario = ScenarioDef::load(root.join("scenarios").join(file)).unwrap();
    (scenario.seed, scenario.days) = (seed, DAYS);
    scenario.player.as_mut().unwrap().no_openings = true;
    scenario
}

/// Die Tage des Spielers. `jobs`: mit Gelegenheitsjobs und Pfand.
fn days(scenario: &ScenarioDef, jobs: bool) -> Vec<PlayerMetrics> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    if !jobs {
        registry.tasks.remove(city_content::FORAGE_TASK).unwrap();
        for object in registry.objects.values_mut() {
            object.tags.retain(|tag| tag != GIG_PALLET_TAG);
            object.interactions.retain(|id| !id.starts_with("gig."));
        }
    }
    let report = run(&RunConfig::from_scenario(scenario), &registry).unwrap();
    // Zieht er später ein, fehlen ihm die Tage davor.
    let days = report.days.into_iter();
    days.map(|d| d.player.unwrap_or_default()).collect()
}

/// Was an einem Tag vom Haus blieb.
fn kept(day: &PlayerMetrics) -> Money {
    let sum = |sums: &std::collections::BTreeMap<&str, Money>, kinds: &[&str]| {
        let found = kinds.iter().filter_map(|k| sums.get(k).copied());
        found.sum::<Money>()
    };
    sum(&day.income, &["miete", "mietrueckstand"])
        - sum(&day.expenses, &["nebenkosten", "grundsteuer", "hausrate"])
}

/// Jeder Zahltag auf den Cent, aus den Einnahmen und Ausgaben je Tag. Alles am Zahltag kommt nach
/// der Leistung, zählt also erst am nächsten.
fn check(name: &str, days: &[PlayerMetrics]) {
    for payday in (8..=days.len()).step_by(7) {
        let week = &days[payday.saturating_sub(8)..payday - 1];
        let from_house = week.iter().map(kept).sum::<Money>().max(Money::ZERO);
        let want = (NEED - from_house).max(Money::ZERO);
        let day = &days[payday - 1];
        let paid = day.income.get("sozialleistung").copied();
        assert_eq!(paid.unwrap_or_default(), want, "{name}, Tag {payday}");
        let told = day.messages.contains_key("sozialleistung_gekuerzt");
        assert_eq!(told, want < NEED, "{name}, Tag {payday}");
    }
}

/// Wie gut er das Haus hält.
#[derive(Debug)]
struct Kept {
    /// Es ist am Ende noch seins.
    house: bool,
    /// So viele Tage am Stück war eine Rate oder Steuer offen, höchstens.
    open_days: usize,
}

/// Überschuss je Woche über die Tage 9 bis 50, kleinste Kasse nach dem ersten Zahltag, die am
/// Ende, ob das Haus noch seins ist und wie lange eine Rate offen war.
fn describe(name: &str, days: &[PlayerMetrics]) -> Kept {
    let funds: Vec<Money> = days.iter().filter_map(|d| d.funds).collect();
    let at = |day: usize| funds[funds.len() + day - days.len() - 1];
    let weekly = Money((at(50) - at(8)).cents() / 6);
    let open = days[8..]
        .split(|d| d.house.is_none_or(|h| !h.open.is_positive()))
        .map(<[_]>::len)
        .max()
        .unwrap();
    let house = days.last().unwrap().house.is_some();
    println!(
        "{name}: je Woche {weekly}, kleinste Kasse {}, Tag {} {}, Haus {house}, Rate offen {open} Tage",
        days[7..].iter().filter_map(|d| d.funds).min().unwrap(),
        days.len(),
        at(days.len()),
    );
    Kept {
        house,
        open_days: open,
    }
}

/// Lage im Haus: nichts Besonderes, arme Mieter in C2 oder fast verschlissene Einrichtung in beiden
/// Wohnungen, die er auf eigene Kosten reparieren lässt (Notiz 0097).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lage {
    Normal,
    Rueckstand,
    Verschlissen,
}

/// Normale Balance und MVP-Profil, mit Nebenjobs, in jeder [`Lage`]: Das Haus bleibt seins, und
/// keine Rate bleibt offen.
///
/// Mit einer Ausnahme (festgelegt von Peter, 2027-01-02, Notiz 0107): Bei normaler Balance und
/// verschlissener Einrichtung kommen die ersten Reparaturen kurz vor der ersten Rate. Dort darf
/// sie offen sein, muss aber spätestens am nächsten Zahltag beglichen sein.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn mit_nebenjobs_haelt_er_das_haus() {
    each_seed(9, |seed| {
        for (file, label) in [
            ("hauskauf_29_tage.ron", "normal"),
            ("balance_mvp_29_tage.ron", "MVP"),
        ] {
            for lage in [Lage::Normal, Lage::Rueckstand, Lage::Verschlissen] {
                let mut scenario = scenario(file, seed);
                if label == "MVP" {
                    // Ohne Lohn reicht es an Tag 8 sonst nicht für den Kauf.
                    scenario.player.as_mut().unwrap().balance = Some(Money::from_euros(500));
                }
                if lage == Lage::Rueckstand {
                    let tenants = HouseholdOverride {
                        members: Some(vec!["unemployed".into(); 2]),
                        balance: Some(Money::ZERO),
                        housing_benefit: Some(false),
                        ..HouseholdOverride::default()
                    };
                    scenario.households.insert("c_flat_2".into(), tenants);
                }
                if lage == Lage::Verschlissen {
                    for flat in ["c_flat_1", "c_flat_2"] {
                        for object in ["radiator", "stove", "faucet"] {
                            let worn = ObjectOverride {
                                condition: Some(25),
                                ..ObjectOverride::default()
                            };
                            let key = format!("{flat}_{object}");
                            scenario.objects.insert(key, worn);
                        }
                    }
                }
                let days = days(&scenario, true);
                let name = format!("{label}, {lage:?}, Seed {seed}");
                let repairs = days.iter().filter_map(|d| d.expenses.get("reparatur"));
                let repairs: Money = repairs.copied().sum();
                println!("{name}: {repairs} für Reparaturen");
                assert!(
                    lage != Lage::Verschlissen || repairs.is_positive(),
                    "{name}"
                );
                check(&name, &days);
                let kept = describe(&name, &days);
                // Von einem Zahltag bis zum Tag vor dem nächsten.
                let allowed = match (label, lage) {
                    ("normal", Lage::Verschlissen) => 7,
                    _ => 0,
                };
                assert!(kept.house && kept.open_days <= allowed, "{name}: {kept:?}");
            }
        }
    });
}

/// Ganz ohne Arbeit, auch ohne Nebenjobs und Pfand. Ob das reicht, ist eine Frage der Balance und
/// steht in der Notiz; hier zählt nur die Rechnung.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn ohne_arbeit_stimmt_die_rechnung() {
    each_seed(3, |seed| {
        let scenario = scenario("hauskauf_29_tage.ron", seed);
        let days = days(&scenario, false);
        assert_eq!(days.iter().map(|d| d.gigs).sum::<u64>(), 0);
        let name = format!("normal, ohne jede Arbeit, Seed {seed}");
        check(&name, &days);
        describe(&name, &days);
    });
}

/// Ein dritter Mieter zieht ein: Seine erste Miete zählt, seine Kaution nicht.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn kaution_zaehlt_nicht() {
    let mut scenario = scenario("vermietung_29_tage.ron", 1);
    scenario.days = 29;
    let days = days(&scenario, true);
    assert_eq!(days[28].house.unwrap().tenants, 3);
    check("Vermietung", &days);
}
