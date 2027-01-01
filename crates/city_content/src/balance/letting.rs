//! Abschnitt „Neuvermietung“ des Balancing-Profils (M5, Notiz 0098).

use super::check_range;
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::Money;
use serde::{Deserialize, Serialize};

/// Wer sich auf ein Inserat des Spielers meldet und wann er einzieht. Der Standard im Code
/// kennt keine Bewerber.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LettingBalance {
    /// Volle Stunde, zu der sich jeden Tag neue Bewerber melden.
    pub applications_hour: u32,
    /// Höchstens so viele am Tag und je Inserat, wenn alle seine Mieter zufrieden sind.
    pub max_per_day: u32,
    /// So viele Tage wartet ein Bewerber auf die Zusage.
    pub patience_days: u32,
    /// Volle Stunde am Montag, zu der der neue Mieter einzieht; nach dem Zahltag um 08:00.
    pub move_in_hour: u32,
    pub profiles: Vec<ApplicantProfile>,
}

/// Ein Haushalt, wie er sich bewirbt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicantProfile {
    /// Rollen der Mitglieder (`roles.ron`).
    pub roles: Vec<String>,
    /// Häufigkeit im Verhältnis zu den anderen, die in die Wohnung passen.
    pub weight: u32,
    /// Erspartes des Haushalts: kleinster und größter Betrag.
    pub savings: (Money, Money),
}

impl Default for LettingBalance {
    fn default() -> Self {
        Self {
            applications_hour: 10,
            max_per_day: 4,
            patience_days: 3,
            move_in_hour: 18,
            profiles: Vec::new(),
        }
    }
}

impl LettingBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let mut number = |field: &str, value, min, max| {
            check_range(&mut out, &format!("letting.{field}"), value, min, max);
        };
        number("applications_hour", self.applications_hour, 5, 21);
        number("max_per_day", self.max_per_day, 1, 20);
        number("patience_days", self.patience_days, 1, 28);
        number("move_in_hour", self.move_in_hour, 9, 21);
        let most = Money::from_euros(1_000_000);
        for (i, profile) in self.profiles.iter().enumerate() {
            let at = |field: &str| format!("letting.profiles[{i}].{field}");
            let members = u32::try_from(profile.roles.len()).unwrap_or(u32::MAX);
            check_range(&mut out, &at("roles"), members, 1, 8);
            check_range(&mut out, &at("weight"), profile.weight, 1, 1_000);
            let (least, highest) = profile.savings;
            check_range(&mut out, &at("savings"), highest, Money::ZERO, most);
            check_range(&mut out, &at("savings"), least, Money::ZERO, highest);
        }
        out
    }
}

/// Jede Rolle der Bewerber gibt es, und keine arbeitet in einem Betrieb des Viertels: Dort
/// zahlte der Betrieb einen Lohn, für den er niemanden gesucht hat.
pub(crate) fn check_letting(registry: &Registry, issues: &mut Issues) {
    let shop = |kind: &str| {
        let units = registry.districts().values().flat_map(|d| &d.buildings);
        let mut units = units.flat_map(|b| &b.units);
        units.any(|u| u.kind == crate::UnitKind::Shop && u.rooms.iter().any(|r| r.kind == kind))
    };
    for (i, profile) in registry.balance.letting.profiles.iter().enumerate() {
        for id in &profile.roles {
            let reason = match registry.roles.get(id) {
                None => format!("unbekannte Rolle `{id}`"),
                Some(role) if role.workplace_kind.as_deref().is_some_and(shop) => {
                    format!("Rolle `{id}` arbeitet in einem Betrieb des Viertels")
                }
                Some(_) => continue,
            };
            let error = ContentError::Invalid {
                id: format!("balance.letting.profiles[{i}]"),
                reason,
            };
            issues.push(Rule::References, "balance.ron", error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BalanceDef;

    const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

    /// Ausgeliefert ist der Standard im Code, dazu die Bewerber. Einen für ein einzelnes Bett
    /// gibt es immer, sonst fände Wohnung C3 nie jemanden.
    #[test]
    fn standard_und_bereiche() {
        let registry = Registry::load_dir(CONTENT).unwrap();
        let shipped = &registry.balance.letting;
        let standard = LettingBalance {
            profiles: shipped.profiles.clone(),
            ..LettingBalance::default()
        };
        assert_eq!(shipped, &standard);
        assert!(shipped.profiles.iter().any(|p| p.roles.len() == 1));
        for (part, field) in [
            (r#"roles: [], weight: 1, savings: (0, 1)"#, "roles"),
            (r#"roles: ["a"], weight: 0, savings: (0, 1)"#, "weight"),
            (r#"roles: ["a"], weight: 1, savings: (2, 1)"#, "savings"),
            (r#"roles: ["a"], weight: 1, savings: (-1, 1)"#, "savings"),
        ] {
            let text = format!("Balance(letting: (profiles: [({part})]))");
            let def: BalanceDef = ron::from_str(&text).unwrap();
            let error = def.validate().unwrap_err().to_string();
            let field = format!("letting.profiles[0].{field}");
            assert!(error.contains(&field), "{part}: {error}");
        }
    }

    #[test]
    fn rollen_passen() {
        for (role, problem) in [
            ("astronaut", "unbekannte Rolle"),
            ("baker", "arbeitet in einem Betrieb"),
        ] {
            let mut registry = Registry::load_dir(CONTENT).unwrap();
            registry.balance.letting.profiles[0].roles = vec![role.into()];
            let mut issues = Issues::default();
            check_letting(&registry, &mut issues);
            let found: Vec<String> = issues.0.iter().map(|i| i.error.to_string()).collect();
            assert!(
                matches!(&found[..], [only] if only.contains(problem)),
                "{role}: {found:?}"
            );
        }
    }
}
