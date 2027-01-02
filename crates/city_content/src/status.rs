//! Status-Effekte in `content/status_effects.ron` und ihre Ladeprüfung
//! (Issue #57).
//!
//! Die Arten von Auslösern und Endbedingungen sind Enums im Code, alle Werte
//! stehen im Content. Welcher Agent welchen Effekt hat, ist Zustand der
//! Simulation (`city_sim::status`).

use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::rules::{Condition, Effect};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Bereich der Befunde zu Status-Effekten.
const STATUS_EFFECTS: &str = "status_effects.ron";
/// Bereich der Befunde zu Interaktionen.
const INTERACTIONS: &str = "interactions.ron";

/// Inhalt von `content/status_effects.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusEffectsFile {
    pub effects: Vec<StatusEffectDef>,
}

/// Definition eines Status-Effekts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusEffectDef {
    /// Stabile String-ID (z. B. `"exhaustion"`).
    pub id: String,
    /// Anzeigename auf Deutsch.
    pub name: String,
    /// Woher er kommt, als kurzer Text für die Anzeige des Spielers, etwa „zu viel getrunken“.
    #[serde(default)]
    pub cause: Option<String>,
    pub trigger: StatusTrigger,
    pub intensity: IntensityDef,
    pub end: StatusEnd,
    /// Faktor auf die Abbaurate je Bedürfnis, solange der Effekt läuft. Nicht
    /// erlaubt sind Bedürfnisse mit Weckschwelle (`wake_below`), siehe
    /// [`check_status_effects`].
    #[serde(default)]
    pub need_decay: BTreeMap<String, f32>,
    /// Faktor auf den Bedürfnisanteil der Bewertung je Interaktions-Tag.
    #[serde(default)]
    pub utility_by_tag: BTreeMap<String, f32>,
    /// Änderung der Arbeitsqualität (−0,3 heißt 30 % schlechter). Wirkt nur beim Spieler
    /// an der Kasse (Notiz 0076); die Arbeit der Bewohner hat keine Qualität (#61 Q29).
    #[serde(default)]
    pub work_quality: f32,
    /// Faktor auf die Dauer von Interaktionen mit diesem Tag (1,25 heißt ein Viertel länger),
    /// für Bewohner und Spieler gleich. Bei zwei Akteuren zählt, wer bedient.
    #[serde(default)]
    pub duration_by_tag: BTreeMap<String, f32>,
    /// Ab dieser Intensität meldet sich der Agent krank. `None`: nie.
    #[serde(default)]
    pub sick_leave_from: Option<f32>,
}

/// Auslöser eines Status-Effekts. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StatusTrigger {
    /// `hours` Spielstunden in Innenräumen unter `below_c` °C. Ab
    /// `warm_from_c` sinkt der Zähler mit dem Anteil `recovery` der
    /// Geschwindigkeit, mit der er in der Kälte steigt; dazwischen und
    /// draußen bleibt er stehen.
    ColdExposure {
        below_c: f32,
        hours: f32,
        warm_from_c: f32,
        recovery: f32,
    },
    /// Bedürfnis `need` ununterbrochen `hours` Spielstunden unter `below`.
    LowNeed {
        need: String,
        below: f32,
        hours: f32,
    },
    /// Zu viel Alkohol (Notiz 0107): Jedes Glas (`GoodsDef::alcohol`) wirkt `hours_per_glass`
    /// Spielstunden nach, mehrere nacheinander. Stehen nach einem Glas mindestens
    /// `from_hours` an, beginnt der Effekt, sobald alles abgebaut ist, also am Morgen danach.
    Alcohol {
        hours_per_glass: f32,
        from_hours: f32,
    },
}

/// Verlauf der Intensität (0–1), Änderungen je Spielstunde. Ohne Raten bleibt
/// sie beim Startwert.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntensityDef {
    pub start: f32,
    /// Anstieg im Innenraum unter der Auslösetemperatur, auch im Schlaf.
    #[serde(default)]
    pub rise_cold: f32,
    /// Abnahme in Wärme, wach.
    #[serde(default)]
    pub fall_warm: f32,
    /// Abnahme in Wärme, schlafend.
    #[serde(default)]
    pub fall_warm_asleep: f32,
    /// Untergrenze, solange der Effekt läuft.
    #[serde(default)]
    pub min: f32,
}

/// Endbedingung eines Status-Effekts. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StatusEnd {
    /// Beim Beginn gezogene Restdauer zwischen `min_hours` und `max_hours`. In
    /// Wärme läuft sie mit `warm_percent` Prozent ab, sonst (auch in der Kälte)
    /// mit 100. Im Schlaf kommen `asleep_percent` Prozentpunkte dazu. Wer in der
    /// eigenen Schicht am Arbeitsplatz ist, heilt stattdessen immer mit
    /// `working_percent` (1–100); auch die Intensität sinkt dann nur mit diesem
    /// Anteil von `fall_warm`.
    Duration {
        min_hours: f32,
        max_hours: f32,
        warm_percent: u32,
        asleep_percent: u32,
        working_percent: u32,
    },
    /// Nach `hours` Spielstunden Schlaf, seit dem Beginn zusammengezählt.
    Sleep { hours: f32 },
}

/// Längste erlaubte Dauer in Spielstunden: ein Spieljahr (56 Tage).
const MAX_HOURS: f32 = 56.0 * 24.0;

/// Dauer von mindestens einem Takt (5 Spielminuten) und höchstens [`MAX_HOURS`].
/// Kürzere lösen sofort aus, sehr große sprengen die Rechnung in Ticks.
fn valid_hours(hours: f32) -> bool {
    hours * 60.0 >= 5.0 && hours <= MAX_HOURS
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn not_negative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

impl StatusEffectDef {
    /// Alle Schemabefunde dieses Effekts (Wertebereiche ohne Verweise).
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let mut require = |ok: bool, reason: String| {
            if !ok {
                out.push(ContentError::Invalid {
                    id: self.id.clone(),
                    reason,
                });
            }
        };
        require(
            !self.id.trim().is_empty(),
            "Effekt-ID darf nicht leer sein".into(),
        );
        match &self.trigger {
            StatusTrigger::ColdExposure {
                below_c,
                hours,
                warm_from_c,
                recovery,
            } => {
                require(
                    below_c.is_finite() && warm_from_c.is_finite() && warm_from_c >= below_c,
                    format!("`warm_from_c` {warm_from_c} liegt unter `below_c` {below_c}"),
                );
                require(
                    valid_hours(*hours),
                    format!(
                        "Auslösedauer {hours} h liegt nicht zwischen 5 Minuten und {MAX_HOURS} h"
                    ),
                );
                require(
                    not_negative(*recovery),
                    format!("`recovery` {recovery} ist negativ oder nicht endlich"),
                );
            }
            StatusTrigger::LowNeed { below, hours, .. } => {
                require(
                    *below > 0.0 && *below <= 100.0,
                    format!("Schwelle {below} liegt nicht in 0–100"),
                );
                require(
                    valid_hours(*hours),
                    format!(
                        "Auslösedauer {hours} h liegt nicht zwischen 5 Minuten und {MAX_HOURS} h"
                    ),
                );
            }
            StatusTrigger::Alcohol {
                hours_per_glass,
                from_hours,
            } => require(
                valid_hours(*hours_per_glass) && valid_hours(*from_hours),
                format!(
                    "Alkohol: {hours_per_glass} h je Glas und Schwelle {from_hours} h müssen \
                     zwischen 5 Minuten und {MAX_HOURS} h liegen"
                ),
            ),
        }
        let i = &self.intensity;
        require(
            (0.0..=1.0).contains(&i.min) && i.start >= i.min && i.start <= 1.0 && i.start > 0.0,
            format!(
                "Intensität: Start {} und Untergrenze {} müssen in 0–1 liegen, der Start über \
                 null und nicht unter der Untergrenze",
                i.start, i.min
            ),
        );
        for (field, rate) in [
            ("rise_cold", i.rise_cold),
            ("fall_warm", i.fall_warm),
            ("fall_warm_asleep", i.fall_warm_asleep),
        ] {
            require(
                not_negative(rate),
                format!("Intensität: `{field}` {rate} ist negativ oder nicht endlich"),
            );
        }
        match &self.end {
            StatusEnd::Duration {
                min_hours,
                max_hours,
                warm_percent,
                working_percent,
                ..
            } => {
                require(
                    valid_hours(*min_hours) && valid_hours(*max_hours) && min_hours <= max_hours,
                    format!(
                        "ungültige Dauer ({min_hours}..={max_hours} h; erwartet min <= max, \
                         beide zwischen 5 Minuten und {MAX_HOURS} h)"
                    ),
                );
                require(
                    *warm_percent >= 100,
                    format!("`warm_percent` {warm_percent} liegt unter 100"),
                );
                // Mit 0 bliebe krank, wer am Arbeitsplatz wohnt.
                require(
                    (1..=100).contains(working_percent),
                    format!("`working_percent` {working_percent} liegt nicht in 1–100"),
                );
            }
            StatusEnd::Sleep { hours } => require(
                valid_hours(*hours),
                format!(
                    "Schlaf bis zum Ende {hours} h liegt nicht zwischen 5 Minuten und {MAX_HOURS} h"
                ),
            ),
        }
        for (field, factors) in [
            ("need_decay", &self.need_decay),
            ("utility_by_tag", &self.utility_by_tag),
            ("duration_by_tag", &self.duration_by_tag),
        ] {
            for (key, factor) in factors {
                require(
                    positive(*factor),
                    format!("Faktor {factor} für `{key}` in `{field}` ist nicht größer als null"),
                );
            }
        }
        require(
            (-1.0..=1.0).contains(&self.work_quality),
            format!(
                "Arbeitsqualität {} liegt nicht in -1 bis 1",
                self.work_quality
            ),
        );
        if let Some(from) = self.sick_leave_from {
            require(
                from > 0.0 && from <= 1.0,
                format!("`sick_leave_from` {from} liegt nicht in 0–1"),
            );
        }
        out
    }
}

/// Ladeprüfung der Status-Effekte (aus `Registry::check`): Schema, Verweise
/// (Regel 7, auch aus `HasStatus` und `SetStatus` der Interaktionen) und das
/// Verbot von Abbaufaktoren auf Bedürfnisse mit Weckschwelle. Bedürfnisse und
/// Tags bleiben ungeprüft, wenn deren Datei in einer Test-Registry fehlt.
///
/// Zum Verbot: Endet der Effekt mitten im Schlaf, sinkt die Abbaurate, und der
/// Weckreiz läge später. `rewake_after_rate_change` in der Simulation
/// verlängert eine laufende Interaktion aber nicht (Notiz 0023), der Schläfer
/// würde also zu früh geweckt.
pub(crate) fn check_status_effects(registry: &Registry, issues: &mut Issues) {
    check_interactions(registry, issues);
    let wake_needs: BTreeSet<&str> = registry
        .interactions
        .values()
        .flat_map(|i| i.wake_below.keys().map(String::as_str))
        .collect();
    let tags: BTreeSet<&str> = registry
        .interactions
        .values()
        .flat_map(|i| i.tags.iter().map(String::as_str))
        .collect();
    for def in registry.status_effects.values() {
        for error in def.findings() {
            issues.push(Rule::Schema, STATUS_EFFECTS, error);
        }
        let invalid = |reason: String| ContentError::Invalid {
            id: def.id.clone(),
            reason,
        };
        let known_need =
            |need: &str| registry.needs.is_empty() || registry.needs.contains_key(need);
        if let StatusTrigger::LowNeed { need, .. } = &def.trigger
            && !known_need(need)
        {
            issues.push(
                Rule::References,
                STATUS_EFFECTS,
                invalid(format!("unbekanntes Bedürfnis `{need}` im Auslöser")),
            );
        }
        for need in def.need_decay.keys() {
            if !known_need(need) {
                issues.push(
                    Rule::References,
                    STATUS_EFFECTS,
                    invalid(format!("unbekanntes Bedürfnis `{need}` in `need_decay`")),
                );
            }
            if wake_needs.contains(need.as_str()) {
                issues.push(
                    Rule::Schema,
                    STATUS_EFFECTS,
                    invalid(format!(
                        "`need_decay` ändert `{need}`, das in einem `wake_below` steht: Endet der \
                         Effekt im Schlaf, bliebe der Weckreiz zu früh"
                    )),
                );
            }
        }
        let by_tag = [
            ("utility_by_tag", &def.utility_by_tag),
            ("duration_by_tag", &def.duration_by_tag),
        ];
        for (field, tag) in by_tag
            .iter()
            .flat_map(|(f, t)| t.keys().map(move |k| (f, k)))
        {
            if !registry.interactions.is_empty() && !tags.contains(tag.as_str()) {
                issues.push(
                    Rule::References,
                    STATUS_EFFECTS,
                    invalid(format!(
                        "Tag `{tag}` in `{field}` gehört zu keiner Interaktion"
                    )),
                );
            }
        }
    }
}

/// `HasStatus` und `SetStatus` nennen einen bekannten Effekt; die gesetzte
/// Intensität liegt über null und höchstens bei 1.
fn check_interactions(registry: &Registry, issues: &mut Issues) {
    for interaction in registry.interactions.values() {
        let mut push = |rule: Rule, reason: String| {
            issues.push(
                rule,
                INTERACTIONS,
                ContentError::Invalid {
                    id: interaction.id.clone(),
                    reason,
                },
            );
        };
        let known = |status: &str| registry.status_effects.contains_key(status);
        for condition in &interaction.conditions {
            if let Condition::HasStatus(status) = condition
                && !known(status)
            {
                push(
                    Rule::References,
                    format!("unbekannter Status-Effekt `{status}` in HasStatus"),
                );
            }
        }
        for effect in &interaction.effects {
            let Effect::SetStatus { status, intensity } = effect else {
                continue;
            };
            if !known(status) {
                push(
                    Rule::References,
                    format!("unbekannter Status-Effekt `{status}` in SetStatus"),
                );
            }
            if !(*intensity > 0.0 && *intensity <= 1.0) {
                push(
                    Rule::Schema,
                    format!("SetStatus: Intensität {intensity} für `{status}` liegt nicht in 0–1"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goods::{findings, fixture};

    /// Erkältung mit festen Werten, unabhängig vom Balancing im Content.
    fn cold() -> StatusEffectDef {
        ron::from_str(
            r#"StatusEffectDef(
                id: "cold",
                name: "Erkältung",
                trigger: ColdExposure(below_c: 16.0, hours: 8.0, warm_from_c: 18.0, recovery: 0.5),
                intensity: (start: 0.4, rise_cold: 0.05, fall_warm: 0.01, fall_warm_asleep: 0.015, min: 0.1),
                end: Duration(min_hours: 48.0, max_hours: 96.0, warm_percent: 125, asleep_percent: 25, working_percent: 50),
                need_decay: { "energy": 1.5 },
                work_quality: -0.3,
                sick_leave_from: Some(0.7),
            )"#,
        )
        .unwrap()
    }

    /// Content, in dem `def` den Effekt gleicher ID ersetzt.
    fn with(def: StatusEffectDef) -> Registry {
        let mut reg = fixture();
        reg.status_effects.insert(def.id.clone(), def);
        reg
    }

    #[test]
    fn shipped_content_has_its_effects() {
        let reg = fixture();
        let ids: Vec<&str> = reg.status_effects.keys().map(String::as_str).collect();
        assert_eq!(ids, ["cold", "exhaustion", "hangover"]);
        let def = &reg.status_effects["cold"];
        assert_eq!(
            def.trigger,
            StatusTrigger::ColdExposure {
                below_c: 16.0,
                hours: 8.0,
                warm_from_c: 18.0,
                recovery: 0.5
            }
        );
        assert_eq!(
            def.end,
            StatusEnd::Duration {
                min_hours: 48.0,
                max_hours: 96.0,
                warm_percent: 125,
                asleep_percent: 25,
                working_percent: 50
            }
        );
        assert_eq!(
            def.intensity,
            IntensityDef {
                start: 0.4,
                rise_cold: 0.05,
                fall_warm: 0.01,
                fall_warm_asleep: 0.015,
                min: 0.1
            }
        );
        assert_eq!(def.need_decay, BTreeMap::from([("energy".into(), 1.25)]));
        assert_eq!(def.work_quality, -0.3);
        assert_eq!(def.sick_leave_from, Some(0.7));
        let def = &reg.status_effects["exhaustion"];
        assert_eq!(
            def.trigger,
            StatusTrigger::LowNeed {
                need: "energy".into(),
                below: 15.0,
                hours: 4.0
            }
        );
        assert_eq!(def.end, StatusEnd::Sleep { hours: 6.0 });
        assert_eq!(def.utility_by_tag["sleep"], 2.0);
        assert_eq!(
            def.intensity,
            IntensityDef {
                start: 1.0,
                rise_cold: 0.0,
                fall_warm: 0.0,
                fall_warm_asleep: 0.0,
                min: 0.0
            }
        );
        assert_eq!(def.work_quality, -0.4);
        assert!(def.need_decay.is_empty() && def.sick_leave_from.is_none());
    }

    #[test]
    fn duplicate_id_is_rejected_and_valid_effect_has_no_findings() {
        let mut reg = with(cold());
        assert_eq!(findings(&reg), Vec::<String>::new());
        assert!(matches!(
            reg.insert_status_effect(cold()),
            Err(ContentError::DuplicateId { .. })
        ));
    }

    /// Je Wertebereich ein kaputter Wert: genau ein Schemabefund.
    #[test]
    fn schema_ranges_are_checked() {
        type Break = fn(&mut StatusEffectDef);
        fn trigger(d: &mut StatusEffectDef, below_c: f32, hours: f32, warm: f32, recovery: f32) {
            d.trigger = StatusTrigger::ColdExposure {
                below_c,
                hours,
                warm_from_c: warm,
                recovery,
            };
        }
        fn low_need(d: &mut StatusEffectDef, below: f32, hours: f32) {
            d.trigger = StatusTrigger::LowNeed {
                need: "energy".into(),
                below,
                hours,
            };
        }
        fn duration(d: &mut StatusEffectDef, min_hours: f32, max_hours: f32, warm_percent: u32) {
            d.end = StatusEnd::Duration {
                min_hours,
                max_hours,
                warm_percent,
                asleep_percent: 25,
                working_percent: 50,
            };
        }
        fn working(d: &mut StatusEffectDef, percent: u32) {
            let StatusEnd::Duration {
                working_percent, ..
            } = &mut d.end
            else {
                unreachable!()
            };
            *working_percent = percent;
        }
        let cases: Vec<(&str, Break)> = vec![
            ("Effekt-ID", |d| d.id = " ".into()),
            ("warm_from_c", |d| trigger(d, 16.0, 8.0, 15.0, 0.5)),
            ("Auslösedauer", |d| trigger(d, 16.0, 0.0, 18.0, 0.5)),
            ("Auslösedauer", |d| trigger(d, 16.0, 1e30, 18.0, 0.5)),
            ("recovery", |d| trigger(d, 16.0, 8.0, 18.0, -0.5)),
            ("Schwelle", |d| low_need(d, 101.0, 4.0)),
            ("Auslösedauer", |d| low_need(d, 15.0, f32::NAN)),
            ("Start 0", |d| {
                d.intensity.start = 0.0;
                d.intensity.min = 0.0;
            }),
            ("Start 1.2", |d| d.intensity.start = 1.2),
            ("Untergrenze 0.5", |d| d.intensity.min = 0.5),
            ("rise_cold", |d| d.intensity.rise_cold = -0.1),
            ("fall_warm_asleep", |d| {
                d.intensity.fall_warm_asleep = f32::INFINITY
            }),
            ("ungültige Dauer", |d| duration(d, 96.0, 48.0, 125)),
            ("ungültige Dauer", |d| duration(d, 0.0, 48.0, 125)),
            ("ungültige Dauer", |d| duration(d, 0.01, 48.0, 125)),
            ("ungültige Dauer", |d| duration(d, 48.0, 1e30, 125)),
            ("warm_percent", |d| duration(d, 48.0, 96.0, 99)),
            ("working_percent", |d| working(d, 0)),
            ("working_percent", |d| working(d, 101)),
            ("Schlaf bis zum Ende", |d| {
                d.end = StatusEnd::Sleep { hours: 0.0 }
            }),
            ("need_decay", |d| {
                d.need_decay.insert("energy".into(), 0.0);
            }),
            ("utility_by_tag", |d| {
                d.utility_by_tag.insert("sleep".into(), -1.0);
            }),
            ("Arbeitsqualität", |d| d.work_quality = -1.5),
            ("sick_leave_from", |d| d.sick_leave_from = Some(1.1)),
        ];
        for (needle, change) in cases {
            let mut def = cold();
            change(&mut def);
            let found = findings(&with(def));
            assert_eq!(found.len(), 1, "{needle}: {found:?}");
            assert!(
                found[0].starts_with("Schema status_effects.ron") && found[0].contains(needle),
                "{needle}: {found:?}"
            );
        }
    }

    #[test]
    fn set_status_intensity_is_checked() {
        for (intensity, ok) in [(0.0, false), (0.5, true), (1.0, true), (1.5, false)] {
            let mut reg = fixture();
            let sleep = reg.interactions.get_mut("bed.sleep").unwrap();
            sleep.effects.push(Effect::SetStatus {
                status: "exhaustion".into(),
                intensity,
            });
            let found = findings(&reg);
            assert_eq!(found.is_empty(), ok, "{intensity}: {found:?}");
            assert!(ok || found[0].starts_with("Schema interactions.ron"));
        }
    }

    /// Ein Abbaufaktor auf ein Bedürfnis mit Weckschwelle scheitert beim
    /// Laden; ohne die Schwelle ist derselbe Faktor erlaubt.
    #[test]
    fn need_decay_must_not_touch_wake_thresholds() {
        let mut def = cold();
        def.need_decay.insert("thirst".into(), 1.2);
        let mut reg = with(def);
        let found = findings(&reg);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("Schema status_effects.ron")
                && found[0].contains("`thirst`")
                && found[0].contains("wake_below"),
            "{found:?}"
        );
        assert!(reg.validate().is_err());
        for interaction in reg.interactions.values_mut() {
            interaction.wake_below.remove("thirst");
        }
        assert_eq!(findings(&reg), Vec::<String>::new());
    }
}
