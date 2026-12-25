use super::registry;
use crate::buildings::UnitRef;
use crate::setup::*;
use city_content::ScenarioDef;
use city_sim::maintenance::UnitKey;

fn unit(key: &str) -> UnitRef {
    UnitRef::Unit(UnitKey(key.into()))
}

/// `--tab` kennt genau die sechs Ansichten; ein Fehler nennt sie alle.
#[test]
fn tab_option() {
    let parsed: Vec<Tab> = [
        "bewohner",
        "inventar",
        "wirtschaft",
        "vertraege",
        "gebaeude",
        "warnungen",
    ]
    .into_iter()
    .map(|name| parse_tab(name).unwrap())
    .collect();
    assert_eq!(parsed, Tab::ALL.map(|(tab, _)| tab));
    for wrong in ["", "Wirtschaft", "gebäude", "miete"] {
        let error = parse_tab(wrong).unwrap_err();
        assert!(error.contains(&format!("`{wrong}`")), "{error}");
        assert!(Tab::ALL.iter().all(|(_, name)| error.contains(name)));
    }
}

/// `--unit` nimmt nur Einheiten der bevölkerten Viertel, auch die einer Kopie.
#[test]
fn unit_option() {
    let mut registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.copies = 2;
    scenario.apply(&mut registry).unwrap();
    let sim = build_world(&registry, &scenario).unwrap();
    for key in ["mini/c_flat_1", "mini_2/c_flat_1", "mini/estate_agency"] {
        assert_eq!(parse_unit(&sim, key), Ok(unit(key)));
    }
    for wrong in ["", "c_flat_1", "mini/c_flat_9", "mini_3/c_flat_1"] {
        let error = parse_unit(&sim, wrong).unwrap_err();
        assert!(error.contains(&format!("`{wrong}`")), "{error}");
        assert!(error.contains("`mini/"), "ohne Beispiel: {error}");
    }
}

/// `--unit` öffnet die Gebäude, ein `--tab` daneben geht vor.
#[test]
fn unit_opens_buildings_unless_a_tab_is_given() {
    let flat = unit("mini/c_flat_1");
    assert_eq!(start_tab(None, None), Tab::Agent);
    assert_eq!(start_tab(None, Some(&flat)), Tab::Buildings);
    assert_eq!(start_tab(Some(Tab::Economy), Some(&flat)), Tab::Economy);
    assert_eq!(start_tab(Some(Tab::Warnings), None), Tab::Warnings);
}
