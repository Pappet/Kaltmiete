//! Gebäude-Validator, Regeln 5 und 10 aus der Geometrie (Aufgabe 3.1b,
//! Notiz 0035, Entwurf M3 E21).
//!
//! Die Regeln brauchen Treppen, Öffnungen und Posen, die erst in dieser
//! Crate entstehen; `city_content` kann sie nicht prüfen (ein Zyklus
//! `city_content → city_graybox` wäre nötig). Die Befunde nutzen deshalb den
//! `Finding`-Typ aus `city_content`, und `city_headless --validate` meldet
//! beide Listen zusammen.
//!
//! - Regel 5 (`Rule::Slots`): Jeder Slot ist begehbar und von jedem Portal
//!   seines Orts erreichbar.
//! - Regel 10 (`Rule::Placement`): keine Überlappung mit Möbeln, Wänden,
//!   Türöffnungen und Treppen; Freiquadrate verschiedener Objekte im selben
//!   Ort überlappen nicht (Mindestabstand 0,6 m, Issue #140); ein Platz für
//!   jedes Objekt; Typen mit Modell haben eine Grundfläche (Warnung).
//! - Die Befunde der Graubox selbst ([`crate::Finding`]) werden auf Regel 2
//!   bzw. 10 abgebildet. Hat ein Viertel solche Befunde, läuft die
//!   Platzierung nicht: Auf einem kaputten Grundriss entstünden nur
//!   Folgebefunde.

use crate::placement::decor::{DecorFinding, decorate};
use crate::placement::{PlacementFinding, furnish};
use crate::{Finding as GrayFinding, build};
use city_content::{Finding, Registry, Rule, Severity, district_scope};

/// Bereich der Befunde zu Objekttypen.
const OBJECTS: &str = "objects.ron";

/// Regel und betroffenes Element eines Graubox-Befunds.
fn graybox_rule(finding: &GrayFinding) -> (Rule, &str) {
    match finding {
        GrayFinding::UnknownPlace { key } => (Rule::Schema, key),
        GrayFinding::PortalWithoutRect { a, .. }
        | GrayFinding::PortalWithoutPosition { a, .. }
        | GrayFinding::PortalNotOnSharedEdge { a, .. }
        | GrayFinding::OpeningExceedsEdge { a, .. }
        | GrayFinding::OpeningWithoutWall { a, .. }
        | GrayFinding::StairsSkipFloors { a, .. }
        | GrayFinding::StairsWithoutStairwell { a, .. }
        | GrayFinding::StairsDoNotFit { a, .. } => (Rule::Portals, a),
        GrayFinding::OpeningAtCorner { a, .. }
        | GrayFinding::StairsPassageTooNarrow { a, .. }
        | GrayFinding::StairsBlockDoor { a, .. } => (Rule::Placement, a),
    }
}

/// Befund der Platzierung als `city_content::Finding`.
pub fn placement_finding(scope: &str, finding: &PlacementFinding) -> Finding {
    Finding {
        rule: if finding.is_reachability() {
            Rule::Slots
        } else {
            Rule::Placement
        },
        severity: Severity::Error,
        scope: scope.to_owned(),
        id: finding.id().to_owned(),
        message: finding.to_string(),
    }
}

/// Befund der Kulisse (Notiz 0075); der Bereich ist ihre Datei.
fn decor_finding(finding: &DecorFinding) -> Finding {
    Finding {
        rule: if finding.problem.is_reachability() {
            Rule::Slots
        } else {
            Rule::Placement
        },
        severity: Severity::Error,
        scope: finding.file.clone(),
        id: finding.key.clone(),
        message: finding.problem.to_string(),
    }
}

/// Regeln 5 und 10 (Geometrie) für alle Viertel der Registry, sortiert nach
/// (Regel, Bereich, ID, Meldung).
pub fn validate(registry: &Registry) -> Vec<Finding> {
    let mut out = Vec::new();
    for object in registry.objects.values() {
        if !object.model.is_empty() && object.footprint.is_none() {
            out.push(Finding {
                rule: Rule::Placement,
                severity: Severity::Warning,
                scope: OBJECTS.to_owned(),
                id: object.id.clone(),
                message: format!(
                    "Typ mit Modell `{}` hat keine Grundfläche (`footprint`): Punktobjekt \
                     ohne Quader und Kollision",
                    object.model
                ),
            });
        }
    }
    for (id, def) in registry.districts() {
        let Some(layout) = registry.district_layout(id) else {
            continue;
        };
        let scope = district_scope(id);
        let gb = build(def, layout);
        if !gb.findings.is_empty() {
            for f in &gb.findings {
                let (rule, id) = graybox_rule(f);
                out.push(Finding {
                    rule,
                    severity: Severity::Error,
                    scope: scope.clone(),
                    id: id.to_owned(),
                    message: f.to_string(),
                });
            }
            continue;
        }
        let furn = furnish(def, layout, &registry.objects, &gb);
        out.extend(furn.findings.iter().map(|f| placement_finding(&scope, f)));
        if let Some(decor) = registry.decor.district(id) {
            let (_, findings) = decorate(def, layout, (&registry.decor, decor), &gb, &furn);
            out.extend(findings.iter().map(decor_finding));
        }
    }
    out.sort_by(|a, b| {
        (a.rule, &a.scope, &a.id, &a.message).cmp(&(b.rule, &b.scope, &b.id, &b.message))
    });
    out
}
