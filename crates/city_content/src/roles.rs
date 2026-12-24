//! Rollen-Definitionen und Schichtmuster in RON (`content/roles.ron`)
//! (Umsetzungsplan M1, Aufgabe 1.5; Projektplan „Rollen“).

use crate::registry::ContentError;
use city_core::{Money, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Maximale erlaubte zufällige Startzeit-Abweichung in Minuten.
pub const MAX_SHIFT_JITTER_MINUTES: u16 = 60;

/// Schichtmuster einer Rolle für bestimmte Wochentage (in Spielminuten seit Mitternacht).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShiftDef {
    /// Wochentage, an denen diese Schicht stattfindet.
    pub days: Vec<Weekday>,
    /// Schichtbeginn in Spielminuten seit Mitternacht (0..1440), z. B. 300 für 05:00.
    pub start_minute: u16,
    /// Schichtende in Spielminuten seit Mitternacht (1..=1440), z. B. 780 für 13:00.
    pub end_minute: u16,
    /// Maximale zufällige Abweichung der Startzeit in Minuten (±jitter).
    #[serde(default = "default_shift_jitter")]
    pub jitter_minutes: u16,
}

fn default_shift_jitter() -> u16 {
    10
}

/// Datendefinition einer Bewohner-Rolle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleDef {
    /// Stabile String-ID (z. B. `"baker"`, `"shopkeeper"`, `"commuter"`, `"retiree"`, `"unemployed"`).
    pub id: String,
    /// Anzeigename auf Deutsch.
    pub name: String,
    /// Arbeitsort-Typ (z. B. `"bakery"`, `"kiosk"`, `"outside_world"`), falls vorhanden.
    #[serde(default)]
    pub workplace_kind: Option<String>,
    /// Schichtmuster je Wochentag.
    #[serde(default)]
    pub shifts: Vec<ShiftDef>,
    /// Pflichtaufgaben als Interaktions-Tags (z. B. `["oven.bake", "counter.serve"]`).
    #[serde(default)]
    pub duty_tags: Vec<String>,
    /// Zugangsrechte für Personalräume (z. B. `["bakery"]`).
    #[serde(default)]
    pub staff_access: Vec<String>,
    /// Wöchentlicher Grundlohn bzw. Rente in ganzen Euro; die Simulation
    /// rechnet ihn beim Laden in Cent um ([`RoleDef::weekly_income`]).
    #[serde(default)]
    pub weekly_wage: u32,
    /// Woher das Wocheneinkommen kommt (Entscheidungsnotiz 0019).
    #[serde(default)]
    pub income: IncomeKind,
    /// Lohn an Tagen mit Krankmeldung (Issue #57, #61 Q20).
    #[serde(default)]
    pub sick_pay: SickPay,
    /// Altersspanne in Jahren `(min, max)` für die Bewohner-Generierung.
    #[serde(default = "default_age_range")]
    pub age_range: (u8, u8),
    /// Trägt zur Arbeit eine große Tasche (`balance.ron`,
    /// `items.bag_volume_gear`; Issue #79).
    #[serde(default)]
    pub gear_bag: bool,
}

/// Art des wöchentlichen Einkommens einer Rolle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IncomeKind {
    /// Lohn vom Arbeitgeber: vom Betrieb des Arbeitsorts, liegt der
    /// Arbeitsort außerhalb eines Betriebs (Pendeljob), aus der Außenwelt.
    #[default]
    Wage,
    /// Rente aus der Außenwelt.
    Pension,
}

/// Was der Arbeitgeber für krankgemeldete Schichten zahlt. Varianten nur
/// anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SickPay {
    /// Lohnfortzahlung: Die Krankmeldung kürzt den Wochenlohn nicht.
    #[default]
    Continued,
    /// Kein Lohn für ausgefallene Schichten, anteilig am Wochenlohn.
    Unpaid,
}

fn default_age_range() -> (u8, u8) {
    (18, 64)
}

/// Kleinste und größte erlaubte Altersgrenze einer Rolle in Jahren.
pub const MIN_AGE: u8 = 16;
pub const MAX_AGE: u8 = 100;

/// Frühester zulässiger effektiver Schichtbeginn (04:30 = 270 min), damit nach
/// der 04:00-Planerzeugung mindestens 30 Minuten Morgenroutine bleiben.
pub const MIN_EFFECTIVE_SHIFT_START_MINUTE: u16 = 270;

/// Spätestes zulässiges effektives Schichtende (23:30 = 1410 min), damit noch
/// mindestens 30 Minuten Nachtblock vor Mitternacht bleiben.
pub const MAX_EFFECTIVE_SHIFT_END_MINUTE: u16 = 1410;

/// Mindestdauer einer Schicht in Spielminuten.
pub const MIN_SHIFT_DURATION_MINUTES: u16 = 30;

impl RoleDef {
    /// Liefert das Schichtmuster für `weekday`, falls an diesem Tag gearbeitet wird.
    pub fn shift_for(&self, weekday: Weekday) -> Option<&ShiftDef> {
        self.shifts.iter().find(|s| s.days.contains(&weekday))
    }

    /// Wocheneinkommen in Cent (`weekly_wage` ist in ganzen Euro).
    pub fn weekly_income(&self) -> Money {
        Money::from_euros(i64::from(self.weekly_wage))
    }

    pub fn validate(&self) -> Result<(), ContentError> {
        if self.id.trim().is_empty() {
            return Err(ContentError::Invalid {
                id: String::new(),
                reason: "Rollen-ID darf nicht leer sein".into(),
            });
        }
        let (min_age, max_age) = self.age_range;
        if min_age > max_age || min_age < MIN_AGE || max_age > MAX_AGE {
            return Err(ContentError::Invalid {
                id: self.id.clone(),
                reason: format!(
                    "ungültige Altersspanne ({min_age}..={max_age}; erlaubt {MIN_AGE}..={MAX_AGE})"
                ),
            });
        }
        if self.income == IncomeKind::Wage && self.weekly_wage > 0 && self.workplace_kind.is_none()
        {
            return Err(ContentError::Invalid {
                id: self.id.clone(),
                reason: "Lohn ohne Arbeitsort: niemand zahlt ihn (Rente als `income: Pension`)"
                    .into(),
            });
        }
        let mut seen_days = BTreeSet::new();
        for shift in &self.shifts {
            if shift.days.is_empty() {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: "Schichtmuster muss mindestens einen Wochentag enthalten".into(),
                });
            }
            for &day in &shift.days {
                if !seen_days.insert(day) {
                    return Err(ContentError::Invalid {
                        id: self.id.clone(),
                        reason: format!("doppelte Schicht am Wochentag {day:?}"),
                    });
                }
            }
            if shift.start_minute >= shift.end_minute || shift.end_minute > 1440 {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: format!(
                        "ungültige Schichtzeit ({}..{} Minuten)",
                        shift.start_minute, shift.end_minute
                    ),
                });
            }
            if shift.end_minute - shift.start_minute < MIN_SHIFT_DURATION_MINUTES {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: format!(
                        "Schichtdauer unter Minimum ({MIN_SHIFT_DURATION_MINUTES} min)"
                    ),
                });
            }
            if shift.jitter_minutes > MAX_SHIFT_JITTER_MINUTES {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: format!(
                        "Schicht-Abweichung {} min überschreitet Maximum {MAX_SHIFT_JITTER_MINUTES} min",
                        shift.jitter_minutes
                    ),
                });
            }
            if shift.start_minute < MIN_EFFECTIVE_SHIFT_START_MINUTE + shift.jitter_minutes {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: format!(
                        "Schichtbeginn {} min minus ±{} min Jitter unterschreitet 04:30 ({MIN_EFFECTIVE_SHIFT_START_MINUTE} min)",
                        shift.start_minute, shift.jitter_minutes
                    ),
                });
            }
            if shift.end_minute + shift.jitter_minutes > MAX_EFFECTIVE_SHIFT_END_MINUTE {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: format!(
                        "Schichtende {} min plus ±{} min Jitter überschreitet 23:30 ({MAX_EFFECTIVE_SHIFT_END_MINUTE} min)",
                        shift.end_minute, shift.jitter_minutes
                    ),
                });
            }
        }
        Ok(())
    }
}

/// Inhalt von `content/roles.ron`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolesFile {
    pub roles: Vec<RoleDef>,
}
