//! Obergrenze für die Dreiecke der Kulisse (Issue #371, Notiz 0072).
//!
//! Zählt je Haus und draußen zusammen, was die aufgestellten Props laut Katalog an Dreiecken
//! haben, und vergleicht mit `kulisse_dreiecke.txt`. Die Modelle braucht es dafür nicht.
//!
//! Nicht gezählt: Möbel, Figuren, die fahrende Tram und die groben Formen für die Schatten.

use city_content::Registry;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Über dem Sollwert erlaubt (%). Vorläufig, Vorschlag aus Issue #371.
const LIMIT_PERCENT: u64 = 10;
/// Zeile für alles, was in keinem Haus steht.
const OUTSIDE: &str = "draussen";
const TARGETS: &str = include_str!("kulisse_dreiecke.txt");

type Counts = BTreeMap<String, u64>;

/// Dreiecke der Kulisse von `mini`, je Haus und draußen.
fn count() -> Counts {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let registry = Registry::load_dir(dir).expect("Content muss laden");
    let (_, furn) = city_graybox::furnish_registry(&registry, "mini").unwrap();
    let mut counts = Counts::new();
    for d in &furn.decor {
        let place = d.building.as_deref().unwrap_or(OUTSIDE);
        let triangles = registry.decor.props[&d.prop].triangles;
        *counts.entry(place.into()).or_default() += u64::from(triangles);
    }
    counts
}

/// Zeilen `<Haus> <Dreiecke>`, `#` leitet einen Kommentar ein.
fn parse(text: &str) -> Counts {
    let lines = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty());
    lines
        .map(|line| {
            let (place, count) = line.split_once(' ').expect(line);
            (place.into(), count.trim().parse().expect(line))
        })
        .collect()
}

/// Was nicht zum Sollwert passt, eine Zeile je Haus.
fn problems(counts: &Counts, targets: &Counts) -> Vec<String> {
    let places: BTreeSet<&String> = counts.keys().chain(targets.keys()).collect();
    let check = |place: &String| match (counts.get(place), targets.get(place)) {
        (Some(count), Some(target)) => {
            let change = (*count as f64 / *target as f64 - 1.0) * 100.0;
            (count * 100 > target * (100 + LIMIT_PERCENT)).then(|| {
                format!(
                    "{place}: {count} Dreiecke, Sollwert {target}, {change:+.1} % \
                     (erlaubt +{LIMIT_PERCENT} %)"
                )
            })
        }
        (Some(count), None) => Some(format!("{place}: {count} Dreiecke, kein Sollwert")),
        _ => Some(format!("{place}: Sollwert ohne Kulisse")),
    };
    places.into_iter().filter_map(check).collect()
}

#[test]
fn kulisse_bleibt_unter_der_grenze() {
    let counts = count();
    let problems = problems(&counts, &parse(TARGETS));
    let lines: Vec<String> = counts.iter().map(|(p, n)| format!("{p} {n}")).collect();
    assert!(
        problems.is_empty(),
        "{}\n\nGewollt? Dann in crates/city_graybox/tests/kulisse_dreiecke.txt nachziehen und im \
         Pull Request begründen (Notiz 0072). Alle Werte:\n{}",
        problems.join("\n"),
        lines.join("\n")
    );
}

#[test]
fn grenze_gilt_je_haus() {
    let targets = parse("# Kommentar\na 1000\nb 1000\n");
    let found = |text| problems(&parse(text), &targets);
    assert!(found("a 1100\nb 10").is_empty(), "genau 10 % und weniger");
    let over = found("a 1101\nb 10");
    assert!(
        over.len() == 1 && over[0].starts_with("a: 1101"),
        "{over:?}"
    );
    assert_eq!(found("a 1000"), ["b: Sollwert ohne Kulisse"]);
    let new = found("a 1000\nb 1000\nc 1");
    assert_eq!(new, ["c: 1 Dreiecke, kein Sollwert"]);
}
