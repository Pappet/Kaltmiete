//! Mietminderung und Zufriedenheit im Content (Issue #56, Notiz 0047): die
//! Warnungen des Validators am ausgelieferten Content.

use city_content::{ContentValidator, Finding, Rule, Severity};
use std::path::{Path, PathBuf};

fn content_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn warnings(validator: &ContentValidator) -> Vec<Finding> {
    validator.report().warnings().cloned().collect()
}

/// Ein Tag ohne Objekttyp ist ein Hinweis, kein Fehler.
#[test]
fn warns_about_required_tag_without_object_type() {
    let mut validator = ContentValidator::load_dir(content_dir());
    assert!(warnings(&validator).is_empty());
    let required = &mut validator.registry_mut().balance.rent_reduction.required;
    required.insert("elevator".into(), 10);
    let found = warnings(&validator);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].rule, Rule::Schema);
    assert_eq!(found[0].severity, Severity::Warning);
    assert_eq!(found[0].scope, "balance.ron");
    assert_eq!(found[0].id, "balance.rent_reduction.required.elevator");
    assert!(found[0].message.contains("`elevator`"), "{found:#?}");
    assert!(!validator.report().has_errors());
}

/// Ganz ohne Objekttypen (Datei fehlt oder ist kaputt) wäre die Warnung nur ein
/// Folgebefund.
#[test]
fn stays_silent_without_any_object_type() {
    let validator = ContentValidator::load_dir(content_dir().join("gibt_es_nicht"));
    let registry = validator.registry();
    assert!(registry.objects.is_empty());
    assert_eq!(registry.balance.rent_reduction.required.len(), 3);
    let found = warnings(&validator);
    assert!(found.iter().all(|f| f.scope != "balance.ron"), "{found:#?}");
}

/// Ausgeliefert: 20 von 90 sind 22,2 Punkte, unter der Grenze von 25. Genau
/// auf der Grenze zählt der Tag schon nicht mehr als unzufrieden.
#[test]
fn warns_when_temperature_alone_prevents_notice() {
    let mut validator = ContentValidator::load_dir(content_dir());
    let mut found = |temperature: u32, notice_below: u32| {
        let satisfaction = &mut validator.registry_mut().balance.satisfaction;
        satisfaction.weight_objects = 50;
        satisfaction.weight_reaction = 25;
        satisfaction.weight_temperature = temperature;
        satisfaction.notice_below = notice_below;
        assert!(!validator.report().has_errors());
        warnings(&validator)
    };
    assert!(found(24, 25).is_empty());
    assert!(found(25, 26).is_empty());
    let at_limit = found(25, 25);
    assert_eq!(at_limit.len(), 1, "{at_limit:#?}");
    assert_eq!(at_limit[0].scope, "balance.ron");
    assert_eq!(at_limit[0].id, "balance.satisfaction.weight_temperature");
    assert!(at_limit[0].message.contains("25 von 100"), "{at_limit:#?}");
}

/// Ohne Gewichte meldet die Ladeprüfung den Fehler; die Warnung schweigt.
#[test]
fn zero_weights_are_only_an_error() {
    let mut validator = ContentValidator::load_dir(content_dir());
    let satisfaction = &mut validator.registry_mut().balance.satisfaction;
    satisfaction.weight_objects = 0;
    satisfaction.weight_temperature = 0;
    satisfaction.weight_reaction = 0;
    let report = validator.report();
    assert_eq!(report.errors().count(), 1, "{report}");
    assert_eq!(report.warnings().count(), 0, "{report}");
}
