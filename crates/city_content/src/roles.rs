//! Rollen-Definitionen und Schichtmuster in RON (`content/roles.ron`)
//! (Umsetzungsplan M1, Aufgabe 1.5; Projektplan „Rollen“).

use crate::registry::ContentError;
use city_core::{Money, Weekday};
use serde::{Deserialize, Serialize};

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
    /// Treffpunkt statt eines Arbeitsort-Typs: Schlüssel eines einzelnen Orts im
    /// Viertel (z. B. `"tram_stop"`, Issue #79). Wecker und Aufbruch zielen
    /// dorthin; gearbeitet wird in allen Außenbereichen.
    #[serde(default)]
    pub workplace_place: Option<String>,
    /// Schichtmuster je Wochentag; mehrere an einem Tag mit Abstand
    /// ([`MIN_SHIFT_GAP_MINUTES`]).
    #[serde(default)]
    pub shifts: Vec<ShiftDef>,
    /// Feste Arbeitszeit. `false`: Die Schicht ist eigene Sache und zählt nicht
    /// für die Erwartung `ShiftAttendance` (Issue #79).
    #[serde(default = "default_fixed_hours")]
    pub fixed_hours: bool,
    /// Pflichtaufgaben als Tags von Interaktionen (z. B. `["oven.bake",
    /// "counter.serve"]`) oder aus `allowed_in` eines Tasks.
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

const fn default_fixed_hours() -> bool {
    true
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

/// Mindestabstand zweier Schichten am selben Tag in Spielminuten, auch wenn die
/// Abweichungen sie aufeinander zu schieben. So lange vor einer Schicht fällt die
/// Entscheidung über eine Krankmeldung, die alle Schichten des Tages streicht:
/// Kürzer träfe sie die laufende.
pub const MIN_SHIFT_GAP_MINUTES: u16 = 180;

impl RoleDef {
    /// Die erste Schicht an `weekday`, falls an diesem Tag gearbeitet wird.
    pub fn shift_for(&self, weekday: Weekday) -> Option<&ShiftDef> {
        self.shifts_for(weekday).first().copied()
    }

    /// Alle Schichten an `weekday` nach Beginn.
    pub fn shifts_for(&self, weekday: Weekday) -> Vec<&ShiftDef> {
        let on_day = |s: &ShiftDef| s.days.iter().filter(|&&d| d == weekday).count();
        let mut shifts: Vec<&ShiftDef> = (self.shifts.iter())
            .flat_map(|s| std::iter::repeat_n(s, on_day(s)))
            .collect();
        shifts.sort_by_key(|s| s.start_minute);
        shifts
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
        if self.workplace_kind.is_some() && self.workplace_place.is_some() {
            return Err(ContentError::Invalid {
                id: self.id.clone(),
                reason: "Arbeitsort doppelt: entweder `workplace_kind` oder `workplace_place`"
                    .into(),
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
        for shift in &self.shifts {
            if shift.days.is_empty() {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: "Schichtmuster muss mindestens einen Wochentag enthalten".into(),
                });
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
        for day in Weekday::ALL {
            let too_close = |pair: &[&ShiftDef]| {
                let end = pair[0].end_minute + pair[0].jitter_minutes;
                pair[1].start_minute < end + pair[1].jitter_minutes + MIN_SHIFT_GAP_MINUTES
            };
            if self.shifts_for(day).windows(2).any(too_close) {
                return Err(ContentError::Invalid {
                    id: self.id.clone(),
                    reason: format!(
                        "doppelte Schicht am Wochentag {day:?}: zwischen zwei Schichten bleiben \
                         auch mit Jitter mindestens {MIN_SHIFT_GAP_MINUTES} min"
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

#[cfg(test)]
mod tests {
    use super::*;

    fn role(shifts: &[(u16, u16, u16)]) -> RoleDef {
        let shifts = shifts.iter().map(|&(start, end, jitter)| ShiftDef {
            days: vec![Weekday::Monday, Weekday::Tuesday],
            start_minute: start,
            end_minute: end,
            jitter_minutes: jitter,
        });
        RoleDef {
            id: "split".into(),
            name: "Test".into(),
            workplace_kind: None,
            workplace_place: None,
            shifts: shifts.collect(),
            fixed_hours: true,
            duty_tags: vec![],
            staff_access: vec![],
            weekly_wage: 0,
            income: IncomeKind::default(),
            sick_pay: SickPay::default(),
            age_range: default_age_range(),
            gear_bag: false,
        }
    }

    /// Ein Treffpunkt ersetzt die Art des Arbeitsorts und zahlt keinen Lohn.
    #[test]
    fn meeting_place_excludes_workplace_kind_and_wage() {
        let mut role = role(&[]);
        role.workplace_place = Some("tram_stop".into());
        role.validate().unwrap();
        let mut both = role.clone();
        both.workplace_kind = Some("kiosk".into());
        let message = both.validate().unwrap_err().to_string();
        assert!(message.contains("Arbeitsort doppelt"), "{message}");
        role.weekly_wage = 100;
        let message = role.validate().unwrap_err().to_string();
        assert!(message.contains("Lohn ohne Arbeitsort"), "{message}");
    }

    /// Mehrere Schichten am Tag (Issue #79): nach Beginn sortiert, mit
    /// mindestens drei Stunden dazwischen, auch bei ungünstigem Jitter.
    #[test]
    fn several_shifts_a_day_need_a_gap() {
        let split = role(&[(900, 1020, 10), (420, 540, 10)]);
        assert_eq!(split.validate().map_err(|e| e.to_string()), Ok(()));
        let starts = |day| -> Vec<u16> {
            let shifts = split.shifts_for(day);
            shifts.iter().map(|s| s.start_minute).collect()
        };
        assert_eq!(starts(Weekday::Monday), [420, 900]);
        assert_eq!(starts(Weekday::Sunday), [0_u16; 0]);
        assert_eq!(split.shift_for(Weekday::Monday).unwrap().start_minute, 420);
        assert_eq!(split.shift_for(Weekday::Sunday), None);

        assert!(role(&[(420, 540, 10), (740, 820, 10)]).validate().is_ok());
        for second in [
            (739, 820, 10),
            (740, 820, 11),
            (500, 700, 0),
            (420, 540, 10),
        ] {
            let message = role(&[(420, 540, 10), second]).validate().unwrap_err();
            let message = message.to_string();
            assert!(
                message.contains("doppelte Schicht am Wochentag Monday"),
                "{second:?}: {message}"
            );
        }
        // Derselbe Tag zweimal in einem Muster ist auch doppelt.
        let mut twice = role(&[(420, 540, 10)]);
        twice.shifts[0].days.push(Weekday::Monday);
        assert!(twice.validate().is_err());
    }
}
