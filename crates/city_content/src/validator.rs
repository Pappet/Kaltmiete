//! Gebäude- und Content-Validator (Umsetzungsplan M2, Zeile 2.13; Projektplan
//! „Gebäude-Validator: Regeln“; Notiz 0020).
//!
//! Der Validator meldet **alle** Verstöße als [`Finding`] mit Regel, Ort,
//! lesbarer Meldung und Schweregrad, statt beim ersten Fehler abzubrechen. Er
//! nutzt dieselben Prüfungen wie [`Registry::load_dir`] und
//! [`DistrictLayout::compile`] (dort führt der erste Befund zum Fehler) und
//! ergänzt die Regeln, die nur der Validator prüft (3, 4, 5, 7, 8, 9, 12).
//! Dazu kommen die Warnungen zur Miete (Issue #55) und zur Zufriedenheit der
//! Mieter (Issue #56) sowie der Standort der Außenbereiche (Issue #79), alle
//! unter [`Rule::Schema`].
//!
//! Die Regeln 3, 4, 8, 9 und 12 gelten bewusst nicht beim Laden: Test-Fixtures
//! der Simulation dürfen unvollständige Wohnungen haben.

use crate::balance::cold_rent;
use crate::district::{AccessRule, DistrictDef, DistrictLayout, OutdoorZoneKind, PlaceCategory};
use crate::district::{CITY_OWNER, GRID_CELL_METERS, Occupancy, UnitKind};
use crate::registry::{ContentError, PUBLIC_OUTDOOR_TAG, Registry};
use city_core::Money;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::Path;

/// Regel eines Befunds. Die Nummern folgen dem Projektplan („Gebäude-Validator:
/// Regeln“); Prüfungen ohne Regelnummer heißen [`Rule::Load`] und [`Rule::Schema`].
///
/// Varianten werden nur angehängt. Die Sortierung folgt der
/// Variantenreihenfolge (`Ord`), deshalb stehen Befunde zu Regel 10 hinter
/// denen zu Regel 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// Datei fehlt oder ist kein gültiges RON für ihr Schema.
    Load,
    /// Grundlegende Gültigkeit ohne Regelnummer: doppelte oder leere IDs,
    /// Wertebereiche, Geometrie, Öffnungszeiten, Belegung.
    Schema,
    /// Regel 1: Jeder Ort ist von der Straße aus erreichbar.
    Reachability,
    /// Regel 2: Jedes Portal verbindet genau zwei existierende, verschiedene Orte.
    Portals,
    /// Regel 3: Wohnungen sind zusammenhängend und haben genau einen Zugang.
    Units,
    /// Regel 4: Pflichtobjekte jeder Wohnung, Straßenzugang jeder Ladenfläche.
    RequiredObjects,
    /// Regel 5: Slots der Interaktionen existieren und passen zur Bindung.
    /// Der geometrische Teil (Slot begehbar, von jedem Portal des Raums
    /// erreichbar) steht in `city_graybox::validate`.
    Slots,
    /// Regel 6: Jeder Objekttyp der Möblierung existiert.
    ObjectTypes,
    /// Regel 7: Verweise auf Bedürfnisse, Rollen, Interaktionen und Tags.
    References,
    /// Regel 8: Personalräume sind nur über Räume desselben Betreibers erreichbar.
    StaffRooms,
    /// Regel 9: Jeder Betrieb hat die Objekte für die Pflichtaufgaben seiner Rollen.
    Duties,
    /// Regel 12: Die Kapazität jedes Raums passt zu seiner Fläche.
    Capacity,
    /// Regel 10: Platzierung, keine Überlappung mit Möbeln, Wänden,
    /// Türöffnungen und Treppen (geprüft in `city_graybox::validate`,
    /// Notiz 0035).
    Placement,
}

impl Rule {
    /// Regelnummer laut Projektplan, `None` für Laden und Schema.
    pub const fn number(self) -> Option<u8> {
        match self {
            Rule::Load | Rule::Schema => None,
            Rule::Reachability => Some(1),
            Rule::Portals => Some(2),
            Rule::Units => Some(3),
            Rule::RequiredObjects => Some(4),
            Rule::Slots => Some(5),
            Rule::ObjectTypes => Some(6),
            Rule::References => Some(7),
            Rule::StaffRooms => Some(8),
            Rule::Duties => Some(9),
            Rule::Capacity => Some(12),
            Rule::Placement => Some(10),
        }
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self, self.number()) {
            (_, Some(n)) => write!(f, "Regel {n}"),
            (Rule::Load, None) => f.write_str("Laden"),
            _ => f.write_str("Schema"),
        }
    }
}

/// Schweregrad eines Befunds. Fehler lassen die Kommandozeile scheitern,
/// Warnungen nicht (z. B. Pflichtobjekte, deren Mechanik erst später kommt).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Severity {
    #[default]
    Error,
    Warning,
}

/// Ein Regelverstoß.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    pub severity: Severity,
    /// Datei oder Viertel, z. B. `interactions.ron` oder ``Viertel `mini` ``.
    pub scope: String,
    /// Stabile ID des betroffenen Elements (Raum, Einheit, Objekttyp …), leer
    /// wenn die ganze Datei betroffen ist.
    pub id: String,
    pub message: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Error => "Fehler",
            Severity::Warning => "Warnung",
        };
        write!(f, "{severity} [{}] {}", self.rule, self.scope)?;
        if !self.id.is_empty() {
            write!(f, " › {}", self.id)?;
        }
        write!(f, ": {}", self.message)
    }
}

/// Ergebnis eines Validator-Laufs in deterministischer Reihenfolge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationReport {
    pub findings: Vec<Finding>,
}

impl ValidationReport {
    pub fn errors(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Warning)
    }

    pub fn has_errors(&self) -> bool {
        self.errors().next().is_some()
    }

    /// Alle Regeln mit mindestens einem Befund.
    pub fn rules(&self) -> BTreeSet<Rule> {
        self.findings.iter().map(|f| f.rule).collect()
    }
}

impl fmt::Display for ValidationReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for finding in &self.findings {
            writeln!(f, "{finding}")?;
        }
        write!(
            f,
            "{} Fehler, {} Warnungen",
            self.errors().count(),
            self.warnings().count()
        )
    }
}

/// Pflicht-Tag einer Wohnung (Regel 4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequiredTag {
    /// Objekt-Tag (`tags` in `objects.ron`).
    pub tag: String,
    /// Anzeigename für Meldungen, z. B. „Heizquelle“.
    #[serde(default)]
    pub name: String,
    /// `Warning`, solange die Mechanik dahinter fehlt (z. B. Heizquelle vor 2.7).
    #[serde(default)]
    pub severity: Severity,
}

/// Validator-Regeln aus `content/validation.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValidationRules {
    /// Regel 4: Pflichtobjekte jeder Wohnung als Objekt-Tags.
    #[serde(default)]
    pub apartment_required_tags: Vec<RequiredTag>,
    /// Regel 12: Mindestfläche je Person in m² (Kapazität × Faktor ≤ Fläche).
    pub min_area_per_person_m2: f64,
    /// Regel 7: Schlüssel in `advertises`, die keine Bedürfnisse sind
    /// (z. B. `duty` für Pflichtaufgaben).
    #[serde(default)]
    pub advertise_keys: Vec<String>,
}

/// Ein Befund aus den gemeinsamen Prüfungen von Laden und Validator. Trägt
/// den ursprünglichen [`ContentError`], damit [`Registry::load_dir`] und
/// [`DistrictLayout::compile`] weiter genau diesen Fehler liefern.
#[derive(Debug)]
pub(crate) struct Issue {
    pub rule: Rule,
    pub scope: String,
    pub error: ContentError,
}

impl Issue {
    pub fn into_finding(self) -> Finding {
        let (id, message) = match self.error {
            ContentError::Invalid { id, reason } => (id, reason),
            ContentError::DuplicateId { kind, id } => (id, format!("doppelte ID in {kind}")),
            other @ (ContentError::Io { .. } | ContentError::Ron { .. }) => {
                (String::new(), other.to_string())
            }
        };
        Finding {
            rule: self.rule,
            severity: Severity::Error,
            scope: self.scope,
            id,
            message,
        }
    }
}

/// Sammelt [`Issue`]s; der erste ist der Fehler der fail-fast-Aufrufer.
#[derive(Debug, Default)]
pub(crate) struct Issues(pub Vec<Issue>);

impl Issues {
    pub fn push(&mut self, rule: Rule, scope: &str, error: ContentError) {
        self.0.push(Issue {
            rule,
            scope: scope.to_owned(),
            error,
        });
    }

    /// Meldet den Fehler von `result`; `true`, wenn es keinen gab.
    pub fn check(&mut self, rule: Rule, scope: &str, result: Result<(), ContentError>) -> bool {
        match result {
            Ok(()) => true,
            Err(error) => {
                self.push(rule, scope, error);
                false
            }
        }
    }

    /// Erster Befund als Fehler (fail-fast wie vor dem Validator).
    pub fn into_result(self) -> Result<(), ContentError> {
        self.0.into_iter().next().map_or(Ok(()), |i| Err(i.error))
    }
}

/// Bereichsname eines Viertels in Befunden (auch für die Geometrie-Befunde
/// aus `city_graybox`).
pub fn district_scope(district_id: &str) -> String {
    format!("Viertel `{district_id}`")
}

/// Prüft das Content-Verzeichnis `root` vollständig (Kommandozeile und CI).
pub fn validate_dir(root: impl AsRef<Path>) -> ValidationReport {
    ContentValidator::load_dir(root).report()
}

/// Prüft bereits geladenen Content mit allen Validator-Regeln. Strukturfehler
/// der Viertel (Regeln 1 und 2, Schema) kann es hier nicht geben, wenn die
/// Registry über [`Registry::load_dir`] entstanden ist.
pub fn validate_registry(registry: &Registry) -> ValidationReport {
    let mut issues = Issues::default();
    registry.check(&mut issues);
    let mut report = ValidationReport {
        findings: issues.0.into_iter().map(Issue::into_finding).collect(),
    };
    check_rules(registry, &mut report.findings);
    report
}

/// Lädt Content nachsichtig: Fehler beim Laden werden Befunde, und auch
/// fehlerhafte Viertel bleiben für die übrigen Regeln erhalten.
#[derive(Debug)]
pub struct ContentValidator {
    registry: Registry,
    load_findings: Vec<Finding>,
}

impl ContentValidator {
    /// Lädt alle Content-Dateien aus `root` und sammelt Ladefehler.
    pub fn load_dir(root: impl AsRef<Path>) -> Self {
        let mut issues = Issues::default();
        let registry = Registry::load_dir_collecting(root.as_ref(), &mut issues);
        Self {
            registry,
            load_findings: issues.0.into_iter().map(Issue::into_finding).collect(),
        }
    }

    /// Fügt ein Viertel hinzu, auch wenn es Strukturfehler hat (Fixtures).
    pub fn add_district(&mut self, def: DistrictDef) {
        let mut issues = Issues::default();
        self.registry.insert_district_collecting(def, &mut issues);
        self.load_findings
            .extend(issues.0.into_iter().map(Issue::into_finding));
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Für Tests: Definitionen gezielt verändern. Nicht Teil der stabilen
    /// Schnittstelle.
    #[doc(hidden)]
    pub fn registry_mut(&mut self) -> &mut Registry {
        &mut self.registry
    }

    /// Alle Befunde: Laden, gemeinsame Prüfungen und Validator-Regeln.
    pub fn report(&self) -> ValidationReport {
        let mut report = validate_registry(&self.registry);
        let mut findings = self.load_findings.clone();
        findings.append(&mut report.findings);
        report.findings = findings;
        report
    }
}

/// Regeln, die nur der Validator prüft.
fn check_rules(registry: &Registry, out: &mut Vec<Finding>) {
    let rules = match &registry.validation {
        Some(rules) => {
            check_validation_rules(rules, out);
            Some(rules)
        }
        None => {
            out.push(Finding {
                rule: Rule::Load,
                severity: Severity::Warning,
                scope: "validation.ron".into(),
                id: String::new(),
                message: "keine Validator-Regeln geladen; Pflichtobjekte (Regel 4) und \
                          Kapazität (Regel 12) bleiben ungeprüft"
                    .into(),
            });
            None
        }
    };
    check_object_tags(registry, out);
    check_slot_bindings(registry, out);
    check_references(registry, rules, out);
    check_rent(registry, out);
    check_satisfaction(registry, out);
    for (district_id, def) in registry.districts() {
        let Some(layout) = registry.district_layout(district_id) else {
            continue;
        };
        let ctx = DistrictCheck {
            registry,
            def,
            layout,
            scope: district_scope(district_id),
        };
        ctx.check_apartments(out);
        ctx.check_outdoor_areas(out);
        if let Some(rules) = rules {
            ctx.check_required_objects(rules, out);
            ctx.check_capacity(rules, out);
        }
        ctx.check_shop_access(out);
        ctx.check_staff_rooms(out);
        ctx.check_duties(out);
        ctx.check_business_staff(out);
    }
}

fn warning(rule: Rule, scope: &str, id: &str, message: String) -> Finding {
    Finding {
        severity: Severity::Warning,
        ..error(rule, scope, id, message)
    }
}

/// Miete (Issue #55): Hinweise auf Werte, die gültig sind, aber Haushalte
/// dauerhaft in den Rückstand treiben oder ohne Vertrag lassen. Nur Warnungen,
/// weil Szenarien das gezielt so wollen können. Gemeldet wird unter
/// [`Rule::Schema`].
fn check_rent(registry: &Registry, out: &mut Vec<Finding>) {
    const BALANCE: &str = "balance.ron";
    let rent = &registry.balance.rent;
    let social = &registry.balance.money.social_benefit;
    let cap = social.housing_cap_per_household;
    // Wer vom Grundbedarf lebt, kann den Rest nie überschreiten.
    if rent.keep_per_member > social.basic_need_per_member {
        out.push(warning(
            Rule::Schema,
            BALANCE,
            "balance.rent.keep_per_member",
            format!(
                "Grundbedarf-Rest {} liegt über dem Grundbedarf {} \
                 (`money.social_benefit.basic_need_per_member`): Ein Bezieher \
                 des Grundbedarfs zahlt nie die volle Miete",
                rent.keep_per_member, social.basic_need_per_member
            ),
        ));
    }
    let mut any_cold_rent = rent.cold_cents_per_sqm > 0;
    for (district_id, def) in registry.districts() {
        let scope = district_scope(district_id);
        for building in &def.buildings {
            for unit in &building.units {
                if !matches!(unit.occupancy, Some(Occupancy::Household { .. })) {
                    continue;
                }
                // Gebäude der Stadt haben keinen Vermieter.
                if building.owner == CITY_OWNER {
                    out.push(warning(
                        Rule::Schema,
                        &scope,
                        &unit.id,
                        format!(
                            "NPC-Haushalt im Gebäude `{}` der Stadt: kein Mietvertrag",
                            building.id
                        ),
                    ));
                    continue;
                }
                let cells = unit.floor_cells();
                let cold = unit
                    .rent
                    .unwrap_or_else(|| cold_rent(cells, rent.cold_cents_per_sqm));
                any_cold_rent |= cold.is_positive();
                // Sättigend: Eine unsinnig hohe Miete soll warnen, nicht abbrechen.
                let gross = cold
                    .checked_add(cold_rent(cells, rent.utilities_cents_per_sqm))
                    .unwrap_or(Money(i64::MAX));
                // Der Anteil deckt die Bruttomiete nicht.
                if cap < gross {
                    out.push(warning(
                        Rule::Schema,
                        &scope,
                        &unit.id,
                        format!(
                            "Bruttomiete {gross} liegt über der Obergrenze des \
                             Wohnkostenanteils {cap}: Ein Bezieher bleibt jede Woche \
                             im Rückstand"
                        ),
                    ));
                }
            }
        }
    }
    // Miete ohne Wohnkostenanteil.
    if any_cold_rent && !cap.is_positive() {
        out.push(warning(
            Rule::Schema,
            BALANCE,
            "balance.money.social_benefit.housing_cap_per_household",
            "Kaltmiete über 0, aber kein Wohnkostenanteil: Haushalte ohne \
             Einkommen werden auf Dauer geräumt"
                .into(),
        ));
    }
}

/// Mietminderung und Zufriedenheit (Issue #56): Hinweise auf gültige Werte, mit
/// denen ein Teil der Mechanik nie greift.
fn check_satisfaction(registry: &Registry, out: &mut Vec<Finding>) {
    const BALANCE: &str = "balance.ron";
    // Ohne Objekttypen (kaputte `objects.ron`) wäre jedes Tag ein Folgebefund.
    if !registry.objects.is_empty() {
        for tag in registry.balance.rent_reduction.required.keys() {
            if !registry.objects.values().any(|ty| ty.tags.contains(tag)) {
                out.push(warning(
                    Rule::Schema,
                    BALANCE,
                    &format!("balance.rent_reduction.required.{tag}"),
                    format!(
                        "kein Objekttyp trägt das Tag `{tag}`: Dieses Pflichtobjekt \
                         mindert nie die Miete"
                    ),
                ));
            }
        }
    }
    // Ein nie behobener Mangel ohne Kälte (Wasser, Herd) lässt nur den
    // Teilfaktor Temperatur übrig.
    let satisfaction = &registry.balance.satisfaction;
    let sum = satisfaction.weight_sum();
    let rest = 100 * u64::from(satisfaction.weight_temperature);
    if sum > 0 && rest >= u64::from(satisfaction.notice_below) * sum {
        out.push(warning(
            Rule::Schema,
            BALANCE,
            "balance.satisfaction.weight_temperature",
            format!(
                "Gewicht {} von {sum} hält die Zufriedenheit auch bei einem nie behobenen \
                 Mangel ohne Kälte auf notice_below ({}) oder darüber: Ein kaputter \
                 Wasserhahn führt nie zur Kündigung",
                satisfaction.weight_temperature, satisfaction.notice_below
            ),
        ));
    }
}

fn error(rule: Rule, scope: &str, id: &str, message: String) -> Finding {
    Finding {
        rule,
        severity: Severity::Error,
        scope: scope.to_owned(),
        id: id.to_owned(),
        message,
    }
}

/// Gültigkeit von `validation.ron` selbst.
fn check_validation_rules(rules: &ValidationRules, out: &mut Vec<Finding>) {
    const SCOPE: &str = "validation.ron";
    if !rules.min_area_per_person_m2.is_finite() || rules.min_area_per_person_m2 <= 0.0 {
        out.push(error(
            Rule::Schema,
            SCOPE,
            "min_area_per_person_m2",
            format!(
                "Mindestfläche je Person {} m² muss endlich und größer 0 sein",
                rules.min_area_per_person_m2
            ),
        ));
    }
    check_string_list(
        rules.apartment_required_tags.iter().map(|r| r.tag.as_str()),
        SCOPE,
        "apartment_required_tags",
        "Pflicht-Tag",
        out,
    );
    check_string_list(
        rules.advertise_keys.iter().map(String::as_str),
        SCOPE,
        "advertise_keys",
        "Sonderschlüssel",
        out,
    );
}

/// Meldet leere und doppelte Einträge einer Liste: leere unter `list_id`,
/// doppelte unter dem Eintrag selbst.
fn check_string_list<'a>(
    items: impl Iterator<Item = &'a str>,
    scope: &str,
    list_id: &str,
    what: &str,
    out: &mut Vec<Finding>,
) {
    let mut seen = BTreeSet::new();
    for item in items {
        if item.trim().is_empty() {
            out.push(error(
                Rule::Schema,
                scope,
                list_id,
                format!("leerer {what}"),
            ));
        } else if !seen.insert(item) {
            out.push(error(Rule::Schema, scope, item, format!("{what} doppelt")));
        }
    }
}

/// Tags der Objekttypen (`objects.ron`) sind nicht leer und je Typ eindeutig.
/// Nur der Validator prüft das; Laden bleibt unverändert (Notiz 0020).
fn check_object_tags(registry: &Registry, out: &mut Vec<Finding>) {
    for object in registry.objects.values() {
        let mut seen = BTreeSet::new();
        for tag in &object.tags {
            let message = if tag.trim().is_empty() {
                "leerer Objekt-Tag".to_owned()
            } else if !seen.insert(tag.as_str()) {
                format!("Objekt-Tag `{tag}` doppelt")
            } else {
                continue;
            };
            out.push(error(Rule::Schema, "objects.ron", &object.id, message));
        }
    }
}

/// Alle Interaktions-Tags, die Pflichtaufgabe irgendeiner Rolle sind.
fn duty_tags(registry: &Registry) -> BTreeSet<&str> {
    registry
        .roles
        .values()
        .flat_map(|r| r.duty_tags.iter().map(String::as_str))
        .collect()
}

/// Regel 5 (reduziert, Notiz 0020): Akteure einer Interaktion nutzen
/// verschiedene Slots. Eine Pflichtaufgabe hat mindestens einen Akteur, der
/// nicht auf einem Kunden-Slot steht, und eine Interaktion ohne Pflichtaufgabe
/// mindestens einen, der nicht auf einem Personal-Slot steht (Personal und
/// Kunde gemeinsam an der Kasse sind erlaubt). Dass jeder Slot am Objekttyp
/// existiert, prüft schon [`Registry::check`].
fn check_slot_bindings(registry: &Registry, out: &mut Vec<Finding>) {
    use crate::objects::SlotBinding;
    for interaction in registry.interactions.values() {
        let mut slots = BTreeSet::new();
        for actor in &interaction.actors {
            if !slots.insert(actor.slot.as_str()) {
                out.push(error(
                    Rule::Slots,
                    "interactions.ron",
                    &interaction.id,
                    format!("mehrere Akteure auf demselben Slot `{}`", actor.slot),
                ));
            }
        }
    }
    if registry.roles.is_empty() {
        return;
    }
    let duties = duty_tags(registry);
    for object in registry.objects.values() {
        for interaction in object
            .interactions
            .iter()
            .filter_map(|id| registry.interactions.get(id))
        {
            let is_duty = interaction.tags.iter().any(|t| duties.contains(t.as_str()));
            // Fehlende Slots meldet schon Registry::check.
            let slots: Vec<_> = interaction
                .actors
                .iter()
                .filter_map(|a| object.slot(&a.slot))
                .collect();
            let all = |binding: SlotBinding| {
                !slots.is_empty() && slots.iter().all(|s| s.binding == binding)
            };
            let mismatch = if is_duty && all(SlotBinding::Customer) {
                Some("Pflichtaufgabe nur auf Kunden-Slots")
            } else if !is_duty && all(SlotBinding::Staff) {
                Some("Interaktion ohne Pflichtaufgabe nur auf Personal-Slots")
            } else {
                None
            };
            if let Some(what) = mismatch {
                let list: Vec<String> = slots
                    .iter()
                    .map(|s| format!("`{}` ({:?})", s.id, s.binding))
                    .collect();
                out.push(error(
                    Rule::Slots,
                    "objects.ron",
                    &object.id,
                    format!(
                        "{what}: Interaktion `{}` nutzt {}",
                        interaction.id,
                        list.join(", ")
                    ),
                ));
            }
        }
    }
}

/// Regel 7, Ergänzungen zu [`Registry::check`]: `advertises` nennt nur
/// Bedürfnisse oder erlaubte Sonderschlüssel; Pflicht-Tags der Rollen sind
/// Interaktions-Tags; Personalrechte und Arbeitsort-Arten der Rollen gibt es
/// in einem Viertel.
fn check_references(registry: &Registry, rules: Option<&ValidationRules>, out: &mut Vec<Finding>) {
    if !registry.needs.is_empty() {
        let extra: BTreeSet<&str> = rules
            .map(|r| r.advertise_keys.iter().map(String::as_str).collect())
            .unwrap_or_default();
        for interaction in registry.interactions.values() {
            for key in interaction.advertises.keys() {
                if !registry.needs.contains_key(key) && !extra.contains(key.as_str()) {
                    out.push(error(
                        Rule::References,
                        "interactions.ron",
                        &interaction.id,
                        format!(
                            "unbekanntes Bedürfnis `{key}` in `advertises` \
                             (weder in needs.ron noch in `advertise_keys`)"
                        ),
                    ));
                }
            }
        }
    }
    let interaction_tags: BTreeSet<&str> = registry
        .interactions
        .values()
        .flat_map(|i| i.tags.iter().map(String::as_str))
        .collect();
    let mut district_ids = BTreeSet::new();
    for def in registry.districts().values() {
        for building in &def.buildings {
            district_ids.insert(building.id.as_str());
            for unit in &building.units {
                district_ids.insert(unit.id.as_str());
                for room in &unit.rooms {
                    district_ids.insert(room.id.as_str());
                }
            }
        }
        for zone in &def.outdoor {
            district_ids.insert(zone.id.as_str());
        }
        for place in &def.outside_world {
            district_ids.insert(place.id.as_str());
        }
    }
    // Arten aller kompilierten Orte, auch der Außenzonen (`street`,
    // `sidewalk`, `courtyard`): dieselbe Quelle, aus der die Simulation den
    // Arbeitsort wählt (`city_sim::population::workplace_of`).
    let place_kinds: BTreeSet<&str> = registry
        .districts()
        .keys()
        .filter_map(|id| registry.district_layout(id))
        .flat_map(|layout| {
            layout
                .place_ids()
                .values()
                .filter_map(|&p| layout.place_meta(p))
                .map(|m| m.kind.as_str())
        })
        .collect();
    // Rollen mit Inhabern in einem Viertel: Nur sie brauchen einen
    // Arbeitsort. Eine Rolle ohne Inhaber ist vorbereiteter Content, etwa der
    // Handwerker vor seiner Werkstatt in `mini` (Issue #54, Entwurf 2.8
    // Regel 4).
    let held_roles: BTreeSet<&str> = registry
        .districts()
        .values()
        .flat_map(residents_roles)
        .collect();
    // Ein Pflicht-Tag nennt Interaktionen oder ganze Tasks.
    let task_tags: BTreeSet<&str> = (registry.tasks.values())
        .flat_map(|t| t.allowed_in.iter().map(String::as_str))
        .collect();
    for role in registry.roles.values() {
        if !registry.interactions.is_empty() {
            for tag in &role.duty_tags {
                if !interaction_tags.contains(tag.as_str()) && !task_tags.contains(tag.as_str()) {
                    out.push(error(
                        Rule::References,
                        "roles.ron",
                        &role.id,
                        format!("Pflicht-Tag `{tag}` gehört zu keiner Interaktion"),
                    ));
                }
            }
        }
        if registry.districts().is_empty() {
            continue;
        }
        for access in &role.staff_access {
            if !district_ids.contains(access.as_str()) {
                out.push(error(
                    Rule::References,
                    "roles.ron",
                    &role.id,
                    format!(
                        "Personalrecht `{access}` nennt keinen Ort, keine Einheit und kein Gebäude"
                    ),
                ));
            }
        }
        if let Some(kind) = &role.workplace_kind
            && held_roles.contains(role.id.as_str())
            && !place_kinds.contains(kind.as_str())
        {
            out.push(error(
                Rule::References,
                "roles.ron",
                &role.id,
                format!("Arbeitsort-Art `{kind}` kommt in keinem Viertel vor"),
            ));
        }
        // Der Treffpunkt ist ein einzelner Ort: Jedes Viertel mit Inhabern
        // braucht ihn.
        if let Some(place) = &role.workplace_place {
            for (district, def) in registry.districts() {
                let held = residents_roles(def).any(|r| r == role.id);
                let layout = registry.district_layout(district);
                if held && layout.is_some_and(|l| l.place_id(place).is_none()) {
                    out.push(error(
                        Rule::References,
                        "roles.ron",
                        &role.id,
                        format!("Treffpunkt `{place}` ist kein Ort im Viertel `{district}`"),
                    ));
                }
            }
        }
    }
}

/// Rollen aller Bewohner eines Viertels, je Person eine.
fn residents_roles(def: &DistrictDef) -> impl Iterator<Item = &str> {
    (def.buildings.iter())
        .flat_map(|b| &b.units)
        .filter_map(|u| match &u.occupancy {
            Some(Occupancy::Household { members }) => Some(members),
            _ => None,
        })
        .flatten()
        .map(String::as_str)
}

/// Prüfkontext eines Viertels mit (ggf. teilweisem) Layout.
struct DistrictCheck<'a> {
    registry: &'a Registry,
    def: &'a DistrictDef,
    layout: &'a DistrictLayout,
    scope: String,
}

impl DistrictCheck<'_> {
    fn error(&self, rule: Rule, id: &str, message: String) -> Finding {
        error(rule, &self.scope, id, message)
    }

    /// Gültige Portale als Schlüsselpaare. Portale, die Regel 2 ablehnt,
    /// fehlen im Graphen und zählen auch hier nicht (sonst Folgebefunde).
    fn portals(&self) -> impl Iterator<Item = (&str, &str)> {
        self.layout
            .connected_portals()
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
    }

    fn meta(&self, key: &str) -> Option<&crate::district::PlaceMeta> {
        self.layout
            .place_id(key)
            .and_then(|id| self.layout.place_meta(id))
    }

    /// Außenbereiche (Tag [`PUBLIC_OUTDOOR_TAG`], Issue #79) stehen nur in
    /// Außenzonen mit Zugang `Public`, höchstens einer je Zone: Er steht für
    /// die ganze Zone.
    fn check_outdoor_areas(&self, out: &mut Vec<Finding>) {
        let mut first: BTreeMap<&str, &str> = BTreeMap::new();
        for obj in self.layout.placed_objects() {
            let types = &self.registry.objects;
            let is_area = types
                .get(&obj.object_type)
                .is_some_and(|o| o.tags.iter().any(|t| t == PUBLIC_OUTDOOR_TAG));
            let Some(meta) = self.layout.place_meta(obj.place).filter(|_| is_area) else {
                continue;
            };
            let zone = self.def.outdoor.iter().find(|z| z.id == meta.key);
            let message = if zone.is_none_or(|z| z.access != AccessRule::Public) {
                format!(
                    "Außenbereich an `{}`: erlaubt nur in einer Außenzone mit Zugang `Public`",
                    meta.key
                )
            } else if let Some(other) = first.insert(&meta.key, &obj.key) {
                format!("`{}` hat schon den Außenbereich `{other}`", meta.key)
            } else {
                continue;
            };
            out.push(self.error(Rule::Schema, &obj.key, message));
        }
    }

    /// Regel 3 (Festlegung 22): nur Wohnungen. Ihre Räume hängen über Portale
    /// innerhalb der Wohnung zusammen, und genau ein Portal führt hinaus, in
    /// einen Raum einer Gemeinschaftseinheit (Treppenhaus) oder ins Freie.
    fn check_apartments(&self, out: &mut Vec<Finding>) {
        for unit in self.def.buildings.iter().flat_map(|b| &b.units) {
            if unit.kind != UnitKind::Apartment {
                continue;
            }
            // Nur Räume, die im Layout zu dieser Wohnung gehören: Nach einer
            // doppelten ID (Schema-Befund) gehört der Ort der anderen Einheit.
            let rooms: BTreeSet<&str> = unit
                .rooms
                .iter()
                .map(|r| r.id.as_str())
                .filter(|id| {
                    self.meta(id)
                        .is_some_and(|m| m.unit_id.as_deref() == Some(unit.id.as_str()))
                })
                .collect();
            let Some(&first) = rooms.iter().next() else {
                out.push(self.error(Rule::Units, &unit.id, "Wohnung ohne Räume".into()));
                continue;
            };
            let mut inner: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            let mut exits = Vec::new();
            for (a, b) in self.portals() {
                match (rooms.contains(a), rooms.contains(b)) {
                    (true, true) => {
                        inner.entry(a).or_default().push(b);
                        inner.entry(b).or_default().push(a);
                    }
                    (true, false) => exits.push((a, b)),
                    (false, true) => exits.push((b, a)),
                    (false, false) => {}
                }
            }
            let mut seen = BTreeSet::from([first]);
            let mut queue = VecDeque::from([first]);
            while let Some(cur) = queue.pop_front() {
                for &next in inner.get(cur).into_iter().flatten() {
                    if seen.insert(next) {
                        queue.push_back(next);
                    }
                }
            }
            let detached: Vec<&str> = rooms.difference(&seen).copied().collect();
            if !detached.is_empty() {
                out.push(self.error(
                    Rule::Units,
                    &unit.id,
                    format!(
                        "Räume hängen nicht zusammen: {} ohne Verbindung zu `{first}` innerhalb der Wohnung",
                        quoted(&detached)
                    ),
                ));
            }
            if exits.len() != 1 {
                let list: Vec<String> = exits
                    .iter()
                    .map(|(a, b)| format!("`{a}` → `{b}`"))
                    .collect();
                out.push(self.error(
                    Rule::Units,
                    &unit.id,
                    format!(
                        "Wohnung hat {} Zugänge statt genau einem{}",
                        exits.len(),
                        if list.is_empty() {
                            String::new()
                        } else {
                            format!(" ({})", list.join(", "))
                        }
                    ),
                ));
            }
            for (inside, outside) in &exits {
                let Some(meta) = self.meta(outside) else {
                    continue;
                };
                let ok = matches!(meta.category, PlaceCategory::Outdoor(_))
                    || (meta.category == PlaceCategory::Room
                        && meta.unit_kind == Some(UnitKind::Common));
                if !ok {
                    out.push(self.error(
                        Rule::Units,
                        &unit.id,
                        format!(
                            "Zugang `{inside}` → `{outside}` führt weder ins Treppenhaus \
                             (Gemeinschaftseinheit) noch ins Freie"
                        ),
                    ));
                }
            }
        }
    }

    /// Regel 4, Wohnungen: Objekte der Wohnung tragen jeden Pflicht-Tag aus
    /// `validation.ron` (Tags der Objekttypen in `objects.ron`).
    fn check_required_objects(&self, rules: &ValidationRules, out: &mut Vec<Finding>) {
        for unit in self.def.buildings.iter().flat_map(|b| &b.units) {
            if unit.kind != UnitKind::Apartment {
                continue;
            }
            let tags: BTreeSet<&str> = unit
                .rooms
                .iter()
                .flat_map(|r| &r.objects)
                .filter_map(|o| self.registry.objects.get(&o.object_type))
                .flat_map(|t| t.tags.iter().map(String::as_str))
                .collect();
            for required in &rules.apartment_required_tags {
                if tags.contains(required.tag.as_str()) {
                    continue;
                }
                let name = if required.name.is_empty() {
                    &required.tag
                } else {
                    &required.name
                };
                out.push(Finding {
                    rule: Rule::RequiredObjects,
                    severity: required.severity,
                    scope: self.scope.clone(),
                    id: unit.id.clone(),
                    message: format!(
                        "Pflichtobjekt „{name}“ fehlt (kein Objekt mit Tag `{}`)",
                        required.tag
                    ),
                });
            }
        }
    }

    /// Regel 4, Ladenflächen: Mindestens ein öffentlicher Raum hat ein Portal
    /// zur Straße oder zum Gehweg.
    fn check_shop_access(&self, out: &mut Vec<Finding>) {
        for unit in self.def.buildings.iter().flat_map(|b| &b.units) {
            if unit.kind != UnitKind::Shop {
                continue;
            }
            let has_access = self.portals().any(|(a, b)| {
                [(a, b), (b, a)].into_iter().any(|(inside, outside)| {
                    let (Some(room), Some(out)) = (self.meta(inside), self.meta(outside)) else {
                        return false;
                    };
                    room.unit_id.as_deref() == Some(unit.id.as_str())
                        && room.access == AccessRule::Public
                        && matches!(
                            out.category,
                            PlaceCategory::Outdoor(
                                OutdoorZoneKind::Street | OutdoorZoneKind::Sidewalk
                            )
                        )
                })
            });
            if !has_access {
                out.push(self.error(
                    Rule::RequiredObjects,
                    &unit.id,
                    "Ladenfläche ohne öffentlichen Zugang von der Straße oder dem Gehweg".into(),
                ));
            }
        }
    }

    /// Regel 8: Jeder Nachbar eines Personalraums (`StaffOnly`) ist ein Raum
    /// derselben Einheit (Betreiber) oder eine Außenzone (eigener
    /// Personaleingang, z. B. die Backstube).
    fn check_staff_rooms(&self, out: &mut Vec<Finding>) {
        for (a, b) in self.portals() {
            for (staff, other) in [(a, b), (b, a)] {
                let (Some(room), Some(neighbor)) = (self.meta(staff), self.meta(other)) else {
                    continue;
                };
                if room.category != PlaceCategory::Room || room.access != AccessRule::StaffOnly {
                    continue;
                }
                let same_operator =
                    neighbor.category == PlaceCategory::Room && neighbor.unit_id == room.unit_id;
                let outdoor = matches!(neighbor.category, PlaceCategory::Outdoor(_));
                if !same_operator && !outdoor {
                    out.push(self.error(
                        Rule::StaffRooms,
                        staff,
                        format!(
                            "Personalraum ist über `{other}` (Einheit `{}`) erreichbar, nicht nur \
                             über Räume desselben Betreibers (`{}`)",
                            neighbor.unit_id.as_deref().unwrap_or("–"),
                            room.unit_id.as_deref().unwrap_or("–"),
                        ),
                    ));
                }
            }
        }
    }

    /// Regel 9: Ein Betrieb ist eine Ladeneinheit. Arbeitet eine Rolle dort
    /// (`workplace_kind` gleich der Art eines ihrer Räume), bietet ein Objekt
    /// der Einheit für jeden Pflicht-Tag der Rolle eine Interaktion mit diesem
    /// Tag an.
    fn check_duties(&self, out: &mut Vec<Finding>) {
        for unit in self.def.buildings.iter().flat_map(|b| &b.units) {
            if unit.kind != UnitKind::Shop {
                continue;
            }
            let kinds: BTreeSet<&str> = unit.rooms.iter().map(|r| r.kind.as_str()).collect();
            let offered: BTreeSet<&str> = unit
                .rooms
                .iter()
                .flat_map(|r| &r.objects)
                .filter_map(|o| self.registry.objects.get(&o.object_type))
                .flat_map(|t| &t.interactions)
                .filter_map(|id| self.registry.interactions.get(id))
                .flat_map(|i| i.tags.iter().map(String::as_str))
                .collect();
            for role in self.registry.roles.values() {
                if !role
                    .workplace_kind
                    .as_deref()
                    .is_some_and(|k| kinds.contains(k))
                {
                    continue;
                }
                for tag in &role.duty_tags {
                    if !offered.contains(tag.as_str()) {
                        out.push(self.error(
                            Rule::Duties,
                            &unit.id,
                            format!(
                                "kein Objekt für die Pflichtaufgabe `{tag}` der Rolle `{}`",
                                role.id
                            ),
                        ));
                    }
                }
            }
        }
    }

    /// Regel 9, Betriebe (Issue #51): Eine Einheit mit Betriebsverweis ist
    /// Arbeitsort (`workplace_kind` gleich der Art eines ihrer Räume) einer
    /// Rolle aus `staff_roles`. Sonst ist der Betrieb für Kundschaft immer
    /// geschlossen; das ist erlaubt (Szenarien), aber selten gewollt.
    fn check_business_staff(&self, out: &mut Vec<Finding>) {
        for unit in self.def.buildings.iter().flat_map(|b| &b.units) {
            let Some(business) = unit
                .business
                .as_ref()
                .and_then(|id| self.registry.businesses.get(id))
            else {
                continue;
            };
            let kinds: BTreeSet<&str> = unit.rooms.iter().map(|r| r.kind.as_str()).collect();
            let staffed = business.staff_roles.iter().any(|role| {
                self.registry
                    .roles
                    .get(role)
                    .and_then(|r| r.workplace_kind.as_deref())
                    .is_some_and(|k| kinds.contains(k))
            });
            if !staffed {
                out.push(Finding {
                    rule: Rule::Duties,
                    severity: Severity::Warning,
                    scope: self.scope.clone(),
                    id: unit.id.clone(),
                    message: format!(
                        "Betrieb `{}` hat kein Personal: immer geschlossen",
                        business.id
                    ),
                });
            }
        }
    }

    /// Regel 12: Kapazität × Mindestfläche je Person ≤ Fläche des Raums.
    /// Außenzonen zählen nicht (Gehwege haben eine Pauschal-Kapazität).
    fn check_capacity(&self, rules: &ValidationRules, out: &mut Vec<Finding>) {
        let factor = rules.min_area_per_person_m2;
        if !factor.is_finite() || factor <= 0.0 {
            return; // Befund aus check_validation_rules
        }
        for unit in self.def.buildings.iter().flat_map(|b| &b.units) {
            for room in &unit.rooms {
                let area = f64::from(room.rect.w)
                    * f64::from(room.rect.h)
                    * GRID_CELL_METERS
                    * GRID_CELL_METERS;
                if f64::from(room.capacity) * factor > area {
                    out.push(self.error(
                        Rule::Capacity,
                        &room.id,
                        format!(
                            "Kapazität {} braucht mindestens {:.1} m², der Raum hat {area:.1} m² \
                             ({factor} m² je Person)",
                            room.capacity,
                            f64::from(room.capacity) * factor
                        ),
                    ));
                }
            }
        }
    }
}

fn quoted(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("`{id}`"))
        .collect::<Vec<_>>()
        .join(", ")
}
