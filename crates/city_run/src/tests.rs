use super::*;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(scenario: &str) -> (Registry, ScenarioDef) {
    let scenario = ScenarioDef::load(root().join("scenarios").join(scenario)).unwrap();
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    (registry, scenario)
}

/// Ob die Navigation fehlt, aus dem Content kommt oder fertig übergeben wird, ändert den
/// Verlauf nicht, auch nicht über den Einzug hinweg. Darauf bauen die Protokolle aus der
/// Ansicht.
#[test]
fn jede_navigation_ergibt_dieselbe_welt() {
    let (registry, scenario) = load("start/schichtbeginn.ron");
    let geometry = city_graybox::registry_nav_geometry(&registry, "mini").unwrap();
    let hashes = [Nav::Off, Nav::Grid, Nav::Geometry(geometry)].map(|nav| {
        let plan = Plan {
            nav,
            ..Plan::from_scenario(&scenario).unwrap()
        };
        let arrival = plan.arrival().unwrap();
        let (mut sim, residents) = build(plan, &registry).unwrap();
        assert!(residents > 0);
        assert_eq!(sim.player(), None);
        let mut stops = Vec::new();
        let advance = |sim: &mut SimWorld, to| {
            sim.run_until(to, true);
            stops.push(to);
        };
        arrival.run_up(&mut sim, &registry, advance).unwrap();
        assert!(sim.player().is_some());
        assert_eq!(sim.now(), arrival.at);
        assert_eq!(stops, [SimTime::at(1, 0, 0), arrival.at]);
        sim.state_hash()
    });
    assert_eq!(hashes, [hashes[0]; 3]);
}

/// Ohne Startzeit wohnt der Spieler von Anfang an da, und es gibt keinen Vorlauf.
#[test]
fn ohne_startzeit_ist_der_spieler_sofort_da() {
    let (registry, mut scenario) = load("start/schichtbeginn.ron");
    scenario.start = None;
    let plan = Plan::from_scenario(&scenario).unwrap();
    assert!(plan.arrival().is_none());
    assert!(build(plan, &registry).unwrap().0.player().is_some());
}

/// Das Raster aus dem Content gilt für ein Viertel; eine fertige Geometrie stört Kopien nicht.
#[test]
fn kopien_nehmen_nur_eine_fertige_geometrie() {
    let (_, mut scenario) = load("mini_7_tage.ron");
    scenario.copies = 2;
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    let geometry = city_graybox::registry_nav_geometry(&registry, "mini").unwrap();
    let with = |nav| {
        let plan = Plan::from_scenario(&scenario).unwrap();
        build(Plan { nav, ..plan }, &registry).map(|(_, residents)| residents)
    };
    let error = with(Nav::Grid).unwrap_err();
    assert!(error.contains("nur ein Viertel, nicht 2"), "{error}");
    assert_eq!(with(Nav::Geometry(geometry)), with(Nav::Off));
}
