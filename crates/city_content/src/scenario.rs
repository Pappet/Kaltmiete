//! Szenarien für den Szenario-Runner `city_headless --scenario` (Issue #14).
//!
//! Ein Szenario legt Viertel, Seed, Dauer und die zu prüfenden festen
//! Szenario-Erwartungen fest (Projektplan, „Feste Szenario-Erwartungen“).
//! Absichtlich kaputte Szenarien verändern den Content vor dem Start, z. B.
//! eine Bäckerei ohne Personal über [`ScenarioDef::role_replacements`].

use crate::balance::PlayerStartDef;
use crate::district::{GRID_CELL_METERS, Occupancy, UnitKind};
use crate::objects::ExecutionMode;
use crate::registry::{ContentError, Registry, read_ron};
use city_core::geom::mm_to_world;
use city_core::ids::object_id;
use city_core::{Intent, Money, ObjectId, RepairBy, SimTime, TimeScale, Vec3};
use city_nav::FLOOR_HEIGHT_METERS;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Ein Szenario in RON (z. B. `scenarios/mini_7_tage.ron`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Scenario")]
pub struct ScenarioDef {
    /// Lesbarer Name für Meldungen und Reports.
    pub name: String,
    pub district: String,
    pub seed: u64,
    /// Anzahl der simulierten Spieltage ab Tag 0, 00:00.
    pub days: u64,
    /// Ersetzt vor dem Start in allen Haushalten des Viertels eine Rolle durch
    /// eine andere (z. B. `{"baker": "unemployed"}` für eine Bäckerei ohne
    /// Personal).
    #[serde(default)]
    pub role_replacements: BTreeMap<String, String>,
    /// Anzahl der Exemplare des Viertels (Original eingeschlossen), z. B.
    /// `10` für den Lasttest mit 300 Bewohnern. Die Kopien heißen `<id>_2` …
    /// und sind voneinander unabhängig.
    #[serde(default = "one")]
    pub copies: u32,
    #[serde(default)]
    pub expectations: Vec<Expectation>,
    /// Überschreibungen je Wohnung (Einheits-ID im Viertel, Issue #52, #55
    /// Q34), angewandt nach den Rollenersetzungen und vor dem Kopieren des
    /// Viertels: Kopien erben die Werte.
    #[serde(default)]
    pub households: BTreeMap<String, HouseholdOverride>,
    /// Startzustand je platziertem Objekt (ID im Viertel, z. B.
    /// `"c_flat_1_radiator"`; Issue #54, #61 Q34), angewandt nach den
    /// Wohnungen und vor dem Kopieren des Viertels: Kopien erben ihn.
    #[serde(default)]
    pub objects: BTreeMap<String, ObjectOverride>,
    /// Politik je Eigentümer-ID (z. B. `{"landlord_c": "nie"}`; Issue #54);
    /// ersetzt für dieses Szenario die Zuordnung aus `balance.ron`
    /// (Abschnitt `maintenance`, #56, #57).
    #[serde(default)]
    pub owners: BTreeMap<String, String>,
    /// Eingaben zu festen Zeiten (Issue #120), z. B. ein Fokus, um den Agenten
    /// in LOD 0 gehen. Wer den Lauf startet, löst sie mit [`resolve_intents`]
    /// auf und reiht sie ein.
    #[serde(default)]
    pub intents: Vec<ScenarioIntent>,
    /// Spieler in der ersten Wohnung mit `occupancy: Player` (Notiz 0050), z. B.
    /// `player: Some(())`. Fehlt das Feld, gibt es keinen. Kopien des Viertels
    /// bekommen keinen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<PlayerStartDef>,
    /// Einzug des Spielers als Spieltag ab 1 und Uhrzeit, z. B. `Some("5 18:00")` (Notiz
    /// 0060). Bis dahin rechnet das Viertel ohne ihn. Ohne das Feld ist er von Tag 1,
    /// 00:00 an da.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Balance-Profil, z. B. `Some("mvp")` für `balance_mvp.ron` (Notiz 0099). Ohne das Feld
    /// gilt `balance.ron`. Es steht auch im Spielstand und im Protokoll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<String>,
}

/// Eingabe an die Simulation zu einer Spielzeit (Issue #120). `at` ist Spieltag
/// ab 1 und Uhrzeit, `"2 04:00"` oder `"2 04:00:30"`. Neue Varianten nur
/// anhängen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScenarioIntent {
    /// Fokus in der Mitte eines Orts, auf Bodenhöhe. `place` ist sein
    /// Schlüssel im Viertel.
    Focus {
        at: String,
        place: String,
    },
    TimeScale {
        at: String,
        scale: TimeScale,
    },
    /// Der Spieler meldet den Mangel an `object`, dem Schlüssel des Objekts im
    /// Viertel. Braucht wie `Choose` das Feld `player`.
    ReportDefect {
        at: String,
        object: String,
    },
    /// Der Spieler beginnt `interaction` an `object`.
    Choose {
        at: String,
        object: String,
        interaction: String,
    },
    /// Der Autopilot des Spielers an oder aus (Issue #171).
    Autopilot {
        at: String,
        on: bool,
    },
    /// Der Spieler entscheidet über den Mangel an `object` in seinem Haus (Notiz 0097).
    DecideRepair {
        at: String,
        object: String,
        by: RepairBy,
    },
    /// Der Spieler zahlt von Hand bis zu `amount` Cent auf seinen Mietrückstand.
    PayArrears {
        at: String,
        amount: Money,
    },
    /// Der Spieler inseriert die Wohnung `unit` (Schlüssel im Viertel) oder zieht das Inserat
    /// zurück (Notiz 0098).
    AdvertiseFlat {
        at: String,
        unit: String,
        on: bool,
    },
    /// Der Spieler sagt dem Bewerber `applicant` zu oder ab. Die Nummern zählen ab 1.
    AnswerApplicant {
        at: String,
        applicant: u32,
        accept: bool,
    },
    /// Der Spieler steht in der Mitte des Orts `place` (Notiz 0099), ohne Weg dorthin: Den geht
    /// sonst die Ansicht. Wie jede Pose bricht das ab, was er woanders tat, und schaltet den
    /// Autopilot aus.
    StandAt {
        at: String,
        place: String,
    },
    /// Der Spieler zahlt die Rechnung `bill` des Handwerkers, so weit sein Geld reicht (Notiz
    /// 0097). Aufträge zählen im ganzen Viertel ab 0, die Rechnung trägt die Nummer ihres Auftrags.
    PayBill {
        at: String,
        bill: u32,
    },
}

impl ScenarioIntent {
    fn at(&self) -> &str {
        match self {
            Self::Focus { at, .. }
            | Self::TimeScale { at, .. }
            | Self::ReportDefect { at, .. }
            | Self::DecideRepair { at, .. }
            | Self::Choose { at, .. }
            | Self::Autopilot { at, .. }
            | Self::PayArrears { at, .. }
            | Self::AdvertiseFlat { at, .. }
            | Self::AnswerApplicant { at, .. }
            | Self::StandAt { at, .. }
            | Self::PayBill { at, .. } => at,
        }
    }

    /// Objekt (sonst die Zeit) und Bezeichnung, wenn es eine Eingabe des Spielers ist.
    pub fn of_player(&self) -> Option<(&str, &'static str)> {
        match self {
            Self::ReportDefect { object, .. } => Some((object, "ReportDefect")),
            Self::DecideRepair { object, .. } => Some((object, "DecideRepair")),
            Self::Choose { object, .. } => Some((object, "Choose")),
            Self::Autopilot { at, .. } => Some((at, "Autopilot")),
            Self::PayArrears { at, .. } => Some((at, "PayArrears")),
            Self::AdvertiseFlat { unit, .. } => Some((unit, "AdvertiseFlat")),
            Self::AnswerApplicant { at, .. } => Some((at, "AnswerApplicant")),
            Self::StandAt { place, .. } => Some((place, "StandAt")),
            Self::PayBill { at, .. } => Some((at, "PayBill")),
            Self::Focus { .. } | Self::TimeScale { .. } => None,
        }
    }
}

/// Löst die Eingaben eines Szenarios für das Viertel `district` auf: nach Tick
/// sortiert, im selben Tick in der Reihenfolge des Szenarios.
///
/// Zeiten nach dem Ende eines Laufs sind kein Fehler; ein kürzerer Lauf
/// desselben Szenarios soll möglich bleiben.
///
/// # Errors
/// Unlesbare Zeit, unbekanntes Viertel, unbekannter Ort, Ort ohne Rechteck oder
/// zu weit vom Ursprung, unbekanntes Objekt oder eine Interaktion, die sein Typ
/// nicht oder nicht für Spieler anbietet. Ob es einen Spieler gibt, prüft [`ScenarioDef::apply`].
pub fn resolve_intents(
    registry: &Registry,
    district: &str,
    intents: &[ScenarioIntent],
) -> Result<Vec<(SimTime, Intent)>, ContentError> {
    let time = parse_time;
    let mut resolved = intents
        .iter()
        .map(|intent| match intent {
            ScenarioIntent::Focus { at, place } => {
                let position = middle_of(registry, district, place, 0)?;
                Ok((time(at)?, Intent::SetFocus { position }))
            }
            ScenarioIntent::TimeScale { at, scale } => {
                Ok((time(at)?, Intent::SetTimeScale(*scale)))
            }
            ScenarioIntent::ReportDefect { at, object } => {
                let object = placed_object(registry, district, object, None)?;
                Ok((time(at)?, Intent::ReportDefect { object }))
            }
            ScenarioIntent::DecideRepair { at, object, by } => {
                let object = placed_object(registry, district, object, None)?;
                Ok((time(at)?, Intent::DecideRepair { object, by: *by }))
            }
            ScenarioIntent::Choose {
                at,
                object,
                interaction,
            } => {
                let object = placed_object(registry, district, object, Some(interaction))?;
                let interaction = interaction.clone();
                let intent = Intent::ChooseInteraction {
                    object,
                    interaction,
                };
                Ok((time(at)?, intent))
            }
            ScenarioIntent::Autopilot { at, on } => Ok((time(at)?, Intent::SetAutopilot(*on))),
            ScenarioIntent::PayArrears { at, amount } => {
                Ok((time(at)?, Intent::PayArrears { amount: *amount }))
            }
            ScenarioIntent::AdvertiseFlat { at, unit, on } => {
                let unit = apartment(registry, district, unit)?;
                Ok((time(at)?, Intent::AdvertiseFlat { unit, on: *on }))
            }
            ScenarioIntent::AnswerApplicant {
                at,
                applicant,
                accept,
            } => {
                let (applicant, accept) = (*applicant, *accept);
                Ok((time(at)?, Intent::AnswerApplicant { applicant, accept }))
            }
            ScenarioIntent::PayBill { at, bill } => {
                Ok((time(at)?, Intent::PayBill { bill: *bill }))
            }
            ScenarioIntent::StandAt { at, place } => {
                let pose = Intent::PlayerPose {
                    position: middle_of(registry, district, place, EYES_MM)?,
                    yaw: 0.0,
                    pitch: 0.0,
                };
                Ok((time(at)?, pose))
            }
        })
        .collect::<Result<Vec<_>, ContentError>>()?;
    resolved.sort_by_key(|&(tick, _)| tick);
    Ok(resolved)
}

/// `<viertel>/<wohnung>` der Wohnung `key`.
fn apartment(registry: &Registry, district: &str, key: &str) -> Result<String, ContentError> {
    let buildings = registry.district(district).map(|d| &d.buildings);
    let mut units = buildings.into_iter().flatten().flat_map(|b| &b.units);
    if units.any(|u| u.id == key && u.kind == UnitKind::Apartment) {
        return Ok(format!("{district}/{key}"));
    }
    Err(ContentError::Invalid {
        id: key.to_owned(),
        reason: format!("unbekannte Wohnung im Viertel `{district}`"),
    })
}

/// Spieltag ab 1 und Uhrzeit, wie sie in Szenarien steht.
fn parse_time(at: &str) -> Result<SimTime, ContentError> {
    SimTime::parse_day_clock(at).ok_or_else(|| ContentError::Invalid {
        id: at.to_owned(),
        reason: "Zeit ist nicht lesbar, erwartet wird `2 04:00` oder `2 04:00:30` \
                 (Spieltag ab 1)"
            .into(),
    })
}

/// ID des Objekts `key` im Viertel; sein Typ muss `interaction` anbieten, und zwar im
/// Modus `PlayerAuto`, in dem eine Wahl läuft. Sonst bliebe die Eingabe ohne Wirkung.
fn placed_object(
    registry: &Registry,
    district: &str,
    key: &str,
    interaction: Option<&str>,
) -> Result<ObjectId, ContentError> {
    let invalid = |reason: String| ContentError::Invalid {
        id: key.to_owned(),
        reason,
    };
    let placed = registry
        .district_layout(district)
        .and_then(|layout| layout.placed_objects().iter().find(|o| o.key == key))
        .ok_or_else(|| invalid(format!("unbekanntes Objekt im Viertel `{district}`")))?;
    if let Some(interaction) = interaction {
        let object_type = registry.objects.get(&placed.object_type);
        if !object_type.is_some_and(|t| t.interactions.iter().any(|i| i == interaction)) {
            return Err(invalid(format!(
                "`{}` bietet `{interaction}` nicht an",
                placed.object_type
            )));
        }
        let modes = registry.interactions.get(interaction).map(|i| &i.modes);
        if !modes.is_some_and(|m| m.contains(&ExecutionMode::PlayerAuto)) {
            return Err(invalid(format!(
                "`{interaction}` ist nicht für Spieler (Modus `PlayerAuto` fehlt)"
            )));
        }
    }
    Ok(object_id(district, key))
}

/// Augenhöhe des Spielers über dem Boden, wie `city_sim::player::EYE_HEIGHT_MM`.
const EYES_MM: i32 = 1_650;

/// Die Mitte des Orts `key`, `above_mm` über seinem Boden.
fn middle_of(
    registry: &Registry,
    district: &str,
    key: &str,
    above_mm: i32,
) -> Result<Vec3, ContentError> {
    let invalid = |reason: String| ContentError::Invalid {
        id: key.to_owned(),
        reason: format!("Eingabe: {reason}"),
    };
    let meta = registry
        .district_layout(district)
        .and_then(|layout| layout.place_meta(layout.place_id(key)?))
        .ok_or_else(|| invalid(format!("unbekannter Ort im Viertel `{district}`")))?;
    let rect = meta
        .rect
        .ok_or_else(|| invalid("der Ort hat kein Rechteck im Grundriss".into()))?;
    // Halbe Zellen sind ganze Viertelmeter.
    let half_mm = (GRID_CELL_METERS * 500.0) as i32;
    let middle = |start: i32, extent: u32| (2 * start + extent as i32) * half_mm;
    let floor_mm = i32::from(meta.floor) * (FLOOR_HEIGHT_METERS * 1000.0) as i32;
    let (x, z) = (middle(rect.x, rect.w), middle(rect.y, rect.h));
    let position = mm_to_world([x, floor_mm + above_mm, z]);
    let usable = Intent::SetFocus { position }.quantized();
    usable.map(|_| position).map_err(|e| invalid(e.to_string()))
}

/// Überschreibung des Startzustands eines platzierten Objekts (Issue #54,
/// #61 Q34). Gesetzte Werte ersetzen die des Viertels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectOverride {
    /// Startzustand 0–100.
    #[serde(default)]
    pub condition: Option<u8>,
    /// Ab Start kaputt (nur Typen mit Zustandsfeld `broken`).
    #[serde(default)]
    pub broken: Option<bool>,
}

/// Überschreibung einer Wohnung im Szenario (Issue #52, #55 Q34).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdOverride {
    /// Neue Rollen der Mitglieder, gleiche Anzahl wie im Viertel (Betten =
    /// Mitglieder). Einkommen folgt den Rollen; ein Haushalt ohne Einkommen
    /// bekommt Rollen ohne Einkommen (z. B. `unemployed`).
    #[serde(default)]
    pub members: Option<Vec<String>>,
    /// Neue Rolle einzelner Mitglieder: Platz im Haushalt ab 1 → Rolle (Issue
    /// #79), z. B. `{1: "bottle_collector"}`. Die übrigen behalten ihre. Nicht
    /// zusammen mit `members`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub member_roles: BTreeMap<u32, String>,
    /// Startguthaben in Cent (wie [`crate::HouseholdStartDef::balance`]).
    #[serde(default)]
    pub balance: Option<Money>,
    /// Startvorrat je Mitglied in Portionen (wie
    /// [`crate::HouseholdStartDef::pantry_per_member`]).
    #[serde(default)]
    pub pantry_per_member: Option<u32>,
    /// Wohnkostenanteil der Sozialleistung (wie
    /// [`crate::HouseholdStartDef::housing_benefit`], Issue #55).
    #[serde(default)]
    pub housing_benefit: Option<bool>,
}

/// Feste Szenario-Erwartung mit ihren Parametern.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Expectation {
    /// Kein Agent ist länger als `max_minutes` im selben Task (ohne die
    /// geplante Reisezeit), außer der Task trägt einen der `allowed_tags`
    /// (Schlaf, Arbeit, Pendelschicht).
    TaskDuration {
        max_minutes: u32,
        allowed_tags: Vec<String>,
    },
    /// Jeder Erwerbstätige ist an Arbeitstagen mindestens `min_share` seiner
    /// Schichtzeit mit Pflichtaufgaben beschäftigt (Weg dorthin eingeschlossen).
    /// Krankgemeldete Schichten zählen nicht. `roles` senkt den Anteil für einzelne Rollen,
    /// etwa für die Kollegen einer Aushilfe (Notiz 0065).
    ShiftAttendance {
        min_share: f32,
        #[serde(default)]
        roles: BTreeMap<String, f32>,
    },
    /// Kein Bedürfnis aus `needs` liegt länger als `max_minutes` am Stück
    /// unter `below`.
    CriticalNeeds {
        needs: Vec<String>,
        below: f32,
        max_minutes: u32,
    },
    /// Jeder Betrieb, für den eine Rolle Personal stellt, hat an jedem
    /// Öffnungstag spätestens `max_delay_minutes` nach Öffnung Personal im
    /// Dienst. Entfällt an Tagen, an denen das ganze Personal krankgemeldet ist.
    OpeningTime { max_delay_minutes: u32 },
    /// Die Summe aller Konten im Viertel ändert sich an jedem Spieltag nur um
    /// die protokollierten Ströme zur und von der Außenwelt (geprüft am Ende
    /// jedes Spieltags, auf den Cent genau; Entscheidungsnotiz 0019).
    MoneyConservation,
    /// Waren entstehen und verschwinden nur über die gezählten Wege (Issue
    /// #49): An jedem Tagesende ist je Warentyp die Erhaltungslücke 0, kein
    /// Posten ist herrenlos, niemand ohne Task trägt unbezahlte Ware, die
    /// Welt-Invarianten der Waren gelten, und das Sicherheitsnetz (Rückgabe
    /// bei Taskende) griff nie.
    ItemConservation,
    /// Kein Kunde ist `max_minutes_after_close` Spielminuten nach einem
    /// Ladenschluss noch in der Einheit eines Betriebs, und um 03:00 ist
    /// niemand ohne Dienst in einer Betriebseinheit (über Nacht
    /// eingeschlossen). Ladenschluss ist das Ende eines Kundenfensters aus dem
    /// Simulationszustand (Issue #51). Spieler zählen nicht.
    ClosingTime { max_minutes_after_close: u32 },
    /// Jeder gemeldete Mangel ist spätestens `max_hours` nach der Meldung
    /// behoben, und am Laufende ist kein gemeldeter Mangel älter (Issue #54,
    /// Entwurf 9.2). Geprüft an jedem Tagesende; ungemeldete Defekte zählen
    /// nicht.
    RepairTime { max_hours: u32 },
    /// Kein Task eines Bewohners bricht ab, weil sein Ziel unerreichbar wurde.
    /// Findet ein Task schon vor dem Losgehen keinen Weg, beginnt er nicht und
    /// zählt nicht.
    NoUnreachable,
    /// Kein Körper in LOD 0 geht durch Wände, springt oder kommt weit nach
    /// seinem Agenten an (Issue #121). Damit die Regel nicht grün ist, weil
    /// niemand geht, müssen Körper an jedem Spieltag mindestens
    /// `min_walks_per_day` Wege gehen; ohne Navigation ist sie immer verletzt.
    /// Geprüft an jedem Tagesende. Wer nach einem Abbruch auf der Kante stehen
    /// bleibt, zählt nicht (Notiz 0042).
    NoStuckBodies { min_walks_per_day: u32 },
    /// Jede Wochenmiete wird bei Fälligkeit voll gezahlt, und kein laufender
    /// Mietvertrag hat am Tagesende einen Rückstand (Issue #55). Geprüft an jedem
    /// Tagesende, ein Verstoß je Vertrag und Tag. Vor dem ersten Zahltag (Tag 8)
    /// ist nichts fällig.
    RentOnTime,
    /// Jede Wochenmiete ist genau um das gemindert, was gemeldete, nicht behobene
    /// Mängel an Pflichtobjekten der Wohnung ergeben (Issue #56): je Kalendertag
    /// ab dem dritten (Meldetag = Tag 1) `heating_percent` der Kaltmiete für die
    /// Heizung, `other_percent` für Wasserhahn und Herd, bei mehreren der höchste
    /// Satz. Die Sätze stehen hier und nicht aus `balance.ron`, damit eine
    /// Änderung dort auffällt. Verletzt ist sie auch, wenn grundlos gemindert
    /// wurde. Geprüft am Ende jedes Zahltags; ohne Zahltag im Lauf prüft sie
    /// nichts.
    RentReduction {
        heating_percent: u32,
        other_percent: u32,
    },
    /// Pfanddeckung an jedem Tagesende (Issue #79): Je Betrieb ist genau das
    /// Pfand des angenommenen Leerguts ausgezahlt und das des abgeholten
    /// erstattet. Über alle Betriebe zusammen erstattet der Großhandel
    /// höchstens, was mit Lieferungen und Startbestand hereinkam; eine Flasche
    /// darf an einem anderen Kiosk zurückgehen.
    DepositBacked,
    /// Neues Leergut mit Pfand (Issue #79): An jedem Öffnungstag entstehen
    /// `min_per_open_day` bis `max_per_open_day` Stück, Kästen eingeschlossen.
    /// Über den ganzen Lauf sind es mindestens `min_zones` Außenzonen, und an
    /// der Kasse gehen mindestens `min_resident_drinks` Getränke mit Pfand weg.
    /// Ein Öffnungstag hat ein offenes Kundenfenster bei einem Betrieb, der
    /// Ware mit Pfand führt. Fehlt gegenüber den festen Öffnungszeiten eine
    /// Stunde oder mehr, etwa ohne Personal, gilt an dem Tag nur die Obergrenze.
    NewEmpties {
        min_per_open_day: u32,
        max_per_open_day: u32,
        min_zones: u32,
        min_resident_drinks: u32,
    },
    /// Jeder Flaschensammler bekommt in jeder vollen Woche des Laufs (Montag
    /// bis Sonntag) `min` bis `max` Pfand ausgezahlt, eigenes Leergut
    /// eingeschlossen (Issue #79). Wer in der Woche auszieht, zählt nicht; für
    /// wen eine Krankmeldung in die Woche fällt, gilt nur `max`. Ohne Sammler
    /// oder volle Woche ist die Regel verletzt.
    CollectorIncome { min: Money, max: Money },
    /// Eine Kennzahl bleibt über den ganzen Lauf im Band, Grenzen eingeschlossen,
    /// z. B. `Band(metric: Evictions, max: Some(0))`. Mindestens eine Grenze ist
    /// gesetzt. Sie gilt für alle Viertel zusammen: Mit `copies` wächst die
    /// Geldmenge entsprechend stärker.
    Band {
        metric: BandMetric,
        #[serde(default)]
        min: Option<i64>,
        #[serde(default)]
        max: Option<i64>,
    },
    /// Der Spieler überlebt (Issue #167): Keines seiner `needs` liegt länger als
    /// `max_minutes` am Stück unter `below`, wie [`Expectation::CriticalNeeds`], und an jedem Tagesende hat er seine Wohnung. Wie die
    /// beiden nächsten gilt sie nur für ihn und braucht einen Spieler im Szenario.
    PlayerSurvives {
        needs: Vec<String>,
        below: f32,
        max_minutes: u32,
    },
    /// Der Spieler zahlt jede Miete voll am Tag der Fälligkeit und hat an keinem Tagesende
    /// einen Rückstand (Issue #167). Im Lauf werden mindestens `min_payments` fällig, sonst
    /// ist die Regel verletzt.
    PlayerRentOnTime { min_payments: u32 },
    /// Der Spieler lebt von seiner Arbeit (Issue #167): Er bekommt im Lauf mindestens
    /// `min_wage` Lohn aus einer Stelle, dazu Geld aus Gelegenheitsjobs, sonst keines und
    /// nichts von der Tafel. Erlaubt ist nur Pfand bis
    /// `max_bottle_deposit` im ganzen Lauf: Er hat es beim Kauf seiner Getränke bezahlt und
    /// bekommt es zurück.
    PlayerLivesOnWork {
        min_wage: Money,
        max_bottle_deposit: Money,
    },
    /// Der Spieler im Autopilot sammelt Pfand (Issue #177): Vom Leergut, das im Lauf alle
    /// zusammen abgeben, kommen mindestens `min_share_percent` von ihm, und je Stunde Sammeln
    /// samt Wegen bekommt er `min_per_hour` bis `max_per_hour`.
    PlayerForages {
        min_share_percent: u32,
        min_per_hour: Money,
        max_per_hour: Money,
    },
}

/// Kennzahl eines Bands ([`Expectation::Band`]). Varianten nur anhängen, nie
/// umbenennen: Spielstände tragen das Szenario mit ihren Namen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BandMetric {
    /// Wachstum der Geldmenge je Spielwoche in Cent, vom Ende des ersten Zahltags
    /// an (mit `first_payment_week` 1 von Tag 8 bis 15, 15 bis 22 …). Jede Woche
    /// enthält so genau einen Zahltag. Tage vor der ersten und nach der letzten
    /// ganzen Woche prüft das Band nicht; ohne ganze Woche ist es verletzt.
    MoneyGrowthPerWeek,
    /// Räumungen seit Beginn. Eine untere Grenze gilt am Laufende.
    Evictions,
    /// Auszüge nach Kündigung durch den Mieter seit Beginn. Eine untere Grenze
    /// gilt am Laufende.
    TenantMoveOuts,
    /// Tage in Folge, an deren Ende ein Betrieb im Minus steht. Nur mit oberer
    /// Grenze.
    BusinessDaysNegative,
}

impl Expectation {
    /// Kurzer Name der Regel für Meldungen.
    pub const fn rule(&self) -> &'static str {
        match self {
            Expectation::TaskDuration { .. } => "Task-Dauer",
            Expectation::ShiftAttendance { .. } => "Schichtzeit",
            Expectation::CriticalNeeds { .. } => "kritische Bedürfnisse",
            Expectation::OpeningTime { .. } => "Öffnungszeit",
            Expectation::MoneyConservation => "Geld-Erhaltung",
            Expectation::ItemConservation => "Waren-Erhaltung",
            Expectation::ClosingTime { .. } => "Ladenschluss",
            Expectation::RepairTime { .. } => "Reparaturzeit",
            Expectation::NoUnreachable => "Erreichbarkeit",
            Expectation::NoStuckBodies { .. } => "Festhänger",
            Expectation::RentOnTime => "Miete pünktlich",
            Expectation::RentReduction { .. } => "Mietminderung",
            Expectation::DepositBacked => "Pfanddeckung",
            Expectation::NewEmpties { .. } => "Neues Leergut",
            Expectation::CollectorIncome { .. } => "Ertrag des Sammlers",
            Expectation::Band { .. } => "Band",
            Expectation::PlayerSurvives { .. } => "Spieler überlebt",
            Expectation::PlayerRentOnTime { .. } => "Spieler zahlt Miete",
            Expectation::PlayerLivesOnWork { .. } => "Spieler lebt von Arbeit",
            Expectation::PlayerForages { .. } => "Spieler sammelt Pfand",
        }
    }

    /// Kritische Bedürfnisse gibt es, und sie können unter die Schwelle fallen.
    fn check_critical_needs(&self, registry: &Registry) -> Result<(), ContentError> {
        let Expectation::CriticalNeeds { needs, below, .. } = self else {
            return Ok(());
        };
        watches_nothing(registry, needs, *below).map_or(Ok(()), |reason| {
            Err(ContentError::Invalid {
                id: self.rule().into(),
                reason,
            })
        })
    }

    /// Die Schichtzeit verlangt einen Anteil über 0 und höchstens 1. Eine Ausnahme nennt eine
    /// Rolle, die es gibt, und senkt ihn.
    fn check_attendance(&self, registry: &Registry) -> Result<(), ContentError> {
        let Expectation::ShiftAttendance { min_share, roles } = self else {
            return Ok(());
        };
        if !(*min_share > 0.0 && *min_share <= 1.0) {
            return Err(ContentError::Invalid {
                id: self.rule().into(),
                reason: format!("`min_share` ist {min_share}, nötig ist über 0 und höchstens 1"),
            });
        }
        for (role, share) in roles {
            let known = registry.roles.contains_key(role);
            if !known || !(0.0..*min_share).contains(share) {
                return Err(ContentError::Invalid {
                    id: self.rule().into(),
                    reason: format!(
                        "Ausnahme `{role}`: {share} (Rolle bekannt? Anteil ab 0 und unter {min_share}?)"
                    ),
                });
            }
        }
        Ok(())
    }

    /// Erwartungen an den Spieler brauchen einen, und eine Regel, die nichts prüft, ist ein
    /// Schreibfehler.
    fn check_player(&self, registry: &Registry, player: bool) -> Result<(), ContentError> {
        let reason = match self {
            Expectation::PlayerSurvives { needs, below, .. } => {
                watches_nothing(registry, needs, *below)
            }
            Expectation::PlayerRentOnTime { min_payments } => {
                (*min_payments == 0).then(|| "`min_payments` ist 0".into())
            }
            Expectation::PlayerLivesOnWork {
                min_wage,
                max_bottle_deposit,
            } => {
                let sane = min_wage.is_positive() && *max_bottle_deposit >= Money::ZERO;
                (!sane).then(|| "`min_wage` über 0 und `max_bottle_deposit` ab 0 nötig".into())
            }
            Expectation::PlayerForages {
                min_share_percent,
                min_per_hour,
                max_per_hour,
            } => {
                let sane = (1..=100).contains(min_share_percent)
                    && min_per_hour.is_positive()
                    && min_per_hour <= max_per_hour;
                (!sane).then(|| {
                    "Anteil 1 bis 100 %, `min_per_hour` über 0 und bis `max_per_hour` nötig".into()
                })
            }
            _ => return Ok(()),
        };
        let missing = || (!player).then(|| "ohne Spieler (Feld `player` fehlt)".into());
        reason.or_else(missing).map_or(Ok(()), |reason: String| {
            Err(ContentError::Invalid {
                id: self.rule().into(),
                reason,
            })
        })
    }

    /// Prüft die Parameter eines Bands: Ein Band, das nie oder immer verletzt
    /// wäre, ist ein Schreibfehler.
    fn check_band(&self) -> Result<(), ContentError> {
        let Expectation::Band { metric, min, max } = *self else {
            return Ok(());
        };
        let negative = [min, max].into_iter().flatten().find(|&limit| limit < 0);
        let reason = match (min, max) {
            (None, None) => "Band ohne Grenze, `min` oder `max` fehlt".into(),
            (Some(min), Some(max)) if min > max => {
                format!("Band mit `min` {min} über `max` {max}")
            }
            (Some(_), _) if metric == BandMetric::BusinessDaysNegative => {
                "Band kennt hier nur `max`".into()
            }
            _ => match negative {
                Some(limit) if metric != BandMetric::MoneyGrowthPerWeek => {
                    format!("Band mit negativer Grenze {limit}")
                }
                _ => return Ok(()),
            },
        };
        Err(ContentError::Invalid {
            id: format!("{metric:?}"),
            reason,
        })
    }
}

/// Warum eine Regel über `needs` unter `below` nie etwas melden könnte.
fn watches_nothing(registry: &Registry, needs: &[String], below: f32) -> Option<String> {
    let unknown = needs.iter().find(|n| !registry.needs.contains_key(*n));
    match unknown {
        Some(need) => Some(format!("unbekanntes Bedürfnis `{need}`")),
        // Unter 0 liegt nie ein Bedürfnis.
        None if below.is_nan() || below <= 0.0 => Some("`below` ist nicht über 0".into()),
        None => needs.is_empty().then(|| "ohne Bedürfnis".into()),
    }
}

impl ScenarioDef {
    /// Liest ein Szenario aus einer RON-Datei.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ContentError> {
        read_ron(path.as_ref())
    }

    /// Das Szenario, wie es [`apply`](Self::apply) für einen Spielstand braucht.
    ///
    /// Startwerte einzelner Objekte und des Spielers stecken längst im Zustand. `apply`
    /// lehnte sie ab, wenn der Content Objekt, Ort oder Wert nicht mehr kennt. Erwartungen
    /// prüft nur der Report, den ein geladener Lauf nicht hat; die an den Spieler scheiterten
    /// hier an `player: None`. Eingaben ebenso: Die anstehenden stehen im Zustand.
    pub fn for_restore(&self) -> Self {
        Self {
            objects: BTreeMap::new(),
            player: None,
            start: None,
            expectations: Vec::new(),
            intents: Vec::new(),
            ..self.clone()
        }
    }

    /// Wendet die Content-Änderungen des Szenarios auf `registry` an und
    /// prüft das Ergebnis.
    pub fn apply(&self, registry: &mut Registry) -> Result<(), ContentError> {
        if registry.district(&self.district).is_none() {
            return Err(ContentError::Invalid {
                id: self.district.clone(),
                reason: format!("Szenario `{}`: unbekanntes Viertel", self.name),
            });
        }
        self.apply_balance(registry)?;
        for expectation in &self.expectations {
            expectation
                .check_band()
                .and_then(|()| expectation.check_attendance(registry))
                .and_then(|()| expectation.check_critical_needs(registry))
                .and_then(|()| expectation.check_player(registry, self.player.is_some()))
                .map_err(|e| self.invalid_in_scenario(e))?;
        }
        for (from, to) in &self.role_replacements {
            registry.replace_household_role(&self.district, from, to)?;
        }
        for (unit, change) in &self.households {
            self.apply_household(registry, unit, change)?;
        }
        for (object, change) in &self.objects {
            registry
                .override_placed_object(&self.district, object, change)
                .map_err(|e| self.invalid_in_scenario(e))?;
        }
        self.apply_owners(registry)?;
        self.check_player(registry)
            .map_err(|e| self.invalid_in_scenario(e))?;
        self.limit_player(registry);
        // Kopien nach den Ersetzungen, damit sie für alle Exemplare gelten.
        registry.copy_district(&self.district, self.copies)?;
        registry.validate()?;
        // Nur prüfen: Einreihen muss sie, wer die Simulation baut.
        resolve_intents(registry, &self.district, &self.intents)
            .map(|_| ())
            .map_err(|e| self.invalid_in_scenario(e))
    }

    /// Setzt die Werte des Balance-Profils.
    fn apply_balance(&self, registry: &mut Registry) -> Result<(), ContentError> {
        let Some(name) = &self.balance else {
            return Ok(());
        };
        let Some(profile) = registry.balance_profiles.get(name) else {
            let known = registry.balance_profiles.keys();
            let known: Vec<String> = known.map(|name| format!("`{name}`")).collect();
            return Err(ContentError::Invalid {
                id: name.clone(),
                reason: format!(
                    "Szenario `{}`: unbekanntes Balance-Profil, es gibt: {}",
                    self.name,
                    known.join(", ")
                ),
            });
        };
        profile.apply(&mut registry.balance);
        Ok(())
    }

    /// Fehler einer Überschreibung mit dem Namen des Szenarios.
    fn invalid_in_scenario(&self, error: ContentError) -> ContentError {
        match error {
            ContentError::Invalid { id, reason } => ContentError::Invalid {
                id,
                reason: format!("Szenario `{}`: {reason}", self.name),
            },
            other => other,
        }
    }

    /// Schaltet ab, was dem Spieler in diesem Szenario fehlt (`no_benefit`, `no_openings`,
    /// `no_foraging`).
    /// Das gilt den ganzen Lauf und steht nicht im Zustand: Wer einen Spielstand lädt, muss
    /// es wieder tun.
    pub fn limit_player(&self, registry: &mut Registry) {
        let Some(player) = &self.player else {
            return;
        };
        if player.no_benefit {
            registry.balance.player.social_benefit = false;
        }
        if player.no_foraging {
            registry.tasks.remove(crate::tasks::FORAGE_TASK);
        }
        if player.no_openings {
            for business in registry.businesses.values_mut() {
                business.openings.clear();
            }
        }
    }

    /// Ein Spieler braucht eine Wohnung und mögliche Startwerte, und nur mit ihm gibt es
    /// seine Eingaben und eine Startzeit.
    fn check_player(&self, registry: &Registry) -> Result<(), ContentError> {
        let start = self.start_time()?;
        let Some(player) = &self.player else {
            if let Some(start) = &self.start {
                return Err(ContentError::Invalid {
                    id: start.clone(),
                    reason: "`start` ohne Spieler (Feld `player` fehlt)".into(),
                });
            }
            let orphan = self.intents.iter().find_map(ScenarioIntent::of_player);
            return orphan.map_or(Ok(()), |(object, intent)| {
                Err(ContentError::Invalid {
                    id: object.to_owned(),
                    reason: format!("`{intent}` ohne Spieler (Feld `player` fehlt)"),
                })
            });
        };
        let district = registry
            .district(&self.district)
            .filter(|d| d.player_unit().is_some())
            .ok_or_else(|| ContentError::Invalid {
                id: self.district.clone(),
                reason: "Spieler ohne Wohnung (`occupancy: Player`)".into(),
            })?;
        let start = start.unwrap_or(SimTime::ZERO);
        for intent in &self.intents {
            let Some((object, name)) = intent.of_player() else {
                continue;
            };
            // Unlesbare Zeiten meldet `resolve_intents`.
            if SimTime::parse_day_clock(intent.at()).is_some_and(|at| at < start) {
                return Err(ContentError::Invalid {
                    id: object.to_owned(),
                    reason: format!("`{name}` um {} liegt vor dem Einzug", intent.at()),
                });
            }
        }
        player.check(registry, district, start)
    }

    /// Politik je Eigentümer (Issue #54, Ladeprüfung Regel 6): Die Politik ist
    /// in `balance.ron` bekannt, die Eigentümer-ID besitzt ein Gebäude des
    /// Viertels.
    fn apply_owners(&self, registry: &mut Registry) -> Result<(), ContentError> {
        for (owner, policy) in &self.owners {
            let invalid = |reason: String| ContentError::Invalid {
                id: owner.clone(),
                reason: format!("Szenario `{}`: {reason}", self.name),
            };
            if !registry.balance.maintenance.policies.contains_key(policy) {
                return Err(invalid(format!("unbekannte Eigentümer-Politik `{policy}`")));
            }
            let owns_building = registry
                .district(&self.district)
                .is_some_and(|d| d.buildings.iter().any(|b| &b.owner == owner));
            if !owns_building {
                return Err(invalid(format!(
                    "Eigentümer besitzt kein Gebäude im Viertel `{}`",
                    self.district
                )));
            }
            registry
                .balance
                .maintenance
                .owners
                .insert(owner.clone(), policy.clone());
        }
        Ok(())
    }

    /// Überschreibung einer Wohnung (Issue #52): erst die Rollen, dann die
    /// gesetzten Startwerte.
    fn apply_household(
        &self,
        registry: &mut Registry,
        unit_id: &str,
        change: &HouseholdOverride,
    ) -> Result<(), ContentError> {
        let invalid = |reason: String| ContentError::Invalid {
            id: unit_id.to_owned(),
            reason: format!("Szenario `{}`: {reason}", self.name),
        };
        if change.members.is_some() && !change.member_roles.is_empty() {
            return Err(invalid(
                "`members` und `member_roles` schließen sich aus".into(),
            ));
        }
        let mut roles = (change.members.iter().flatten()).chain(change.member_roles.values());
        if let Some(unknown) = roles.find(|r| !registry.roles.contains_key(*r)) {
            return Err(invalid(format!("unbekannte Rolle `{unknown}`")));
        }
        if change.balance.is_some_and(Money::is_negative) {
            return Err(invalid("`balance` darf nicht negativ sein".into()));
        }
        let unit = registry
            .unit_mut(&self.district, unit_id)
            .ok_or_else(|| invalid("unbekannte Wohnung im Viertel".into()))?;
        let Some(Occupancy::Household { members }) = &mut unit.occupancy else {
            return Err(invalid("Wohnung hat keinen NPC-Haushalt".into()));
        };
        if let Some(new) = &change.members {
            if new.len() != members.len() {
                return Err(invalid(format!(
                    "{} Rollen statt {} (Mitgliederzahl bleibt)",
                    new.len(),
                    members.len()
                )));
            }
            members.clone_from(new);
        }
        let count = members.len();
        for (&person, role) in &change.member_roles {
            let index = (person as usize).checked_sub(1);
            let Some(member) = index.and_then(|i| members.get_mut(i)) else {
                return Err(invalid(format!(
                    "Person {person} gibt es nicht, die Wohnung hat {count}"
                )));
            };
            member.clone_from(role);
        }
        if change.balance.is_some() {
            unit.start.balance = change.balance;
        }
        if change.pantry_per_member.is_some() {
            unit.start.pantry_per_member = change.pantry_per_member;
        }
        if change.housing_benefit.is_some() {
            unit.start.housing_benefit = change.housing_benefit;
        }
        Ok(())
    }

    /// IDs aller Exemplare des Viertels in Reihenfolge (Original zuerst),
    /// wie sie [`ScenarioDef::apply`] anlegt.
    pub fn districts(&self) -> Vec<String> {
        std::iter::once(self.district.clone())
            .chain((2..=self.copies).map(|k| format!("{}_{k}", self.district)))
            .collect()
    }

    /// Szenario ohne Erwartungen für Läufe von der Kommandozeile.
    pub fn ad_hoc(district: impl Into<String>, seed: u64, days: u64) -> Self {
        Self {
            name: "ad hoc".into(),
            district: district.into(),
            seed,
            days,
            role_replacements: BTreeMap::new(),
            copies: 1,
            expectations: Vec::new(),
            households: BTreeMap::new(),
            objects: BTreeMap::new(),
            owners: BTreeMap::new(),
            intents: Vec::new(),
            player: None,
            start: None,
            balance: None,
        }
    }

    /// Wann der Spieler einzieht; `None` ohne [`ScenarioDef::start`].
    ///
    /// # Errors
    /// Unlesbare Zeit.
    pub fn start_time(&self) -> Result<Option<SimTime>, ContentError> {
        self.start.as_deref().map(parse_time).transpose()
    }
}

fn one() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    fn members<'a>(reg: &'a Registry, district: &str, unit: &str) -> &'a crate::UnitDef {
        reg.district(district)
            .unwrap()
            .buildings
            .iter()
            .flat_map(|b| &b.units)
            .find(|u| u.id == unit)
            .unwrap()
    }

    fn without_money(members: Option<Vec<String>>) -> ScenarioDef {
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.copies = 2;
        scenario.households.insert(
            "c_flat_2".into(),
            HouseholdOverride {
                members,
                member_roles: BTreeMap::new(),
                balance: Some(Money::ZERO),
                pantry_per_member: Some(6),
                housing_benefit: None,
            },
        );
        scenario
    }

    /// Issue #52 (Entwurf 1.9): Die Überschreibung gilt vor dem Kopieren,
    /// also auch in jeder Kopie; andere Wohnungen bleiben unberührt.
    #[test]
    fn households_override_applies_before_copy() {
        let mut reg = content();
        let unemployed = vec!["unemployed".to_owned(), "unemployed".to_owned()];
        without_money(Some(unemployed.clone()))
            .apply(&mut reg)
            .unwrap();
        for district in ["mini", "mini_2"] {
            let unit = members(&reg, district, "c_flat_2");
            assert_eq!(
                unit.occupancy,
                Some(Occupancy::Household {
                    members: unemployed.clone()
                })
            );
            assert_eq!(unit.start.balance, Some(Money::ZERO));
            assert_eq!(unit.start.pantry_per_member, Some(6));
            assert_eq!(unit.start.housing_benefit, None);
            // Andere Wohnungen bleiben unberührt.
            assert!(members(&reg, district, "c_flat_1").start.is_default());
            assert!(matches!(
                &members(&reg, district, "a_flat_3").occupancy,
                Some(Occupancy::Household { members }) if members == &["retiree", "retiree"]
            ));
        }
    }

    /// Bänder aus RON: Fehlende Grenzen sind `None`, und als JSON (Spielstand,
    /// Protokollkopf) kommt dasselbe zurück.
    #[test]
    fn band_reads_from_ron_and_json() {
        let text = r#"Scenario(name: "x", district: "mini", seed: 1, days: 1, expectations: [
            Band(metric: MoneyGrowthPerWeek, min: Some(-1_185_000), max: Some(1_245_000)),
            Band(metric: Evictions, max: Some(0)),
            Band(metric: TenantMoveOuts, min: Some(1)),
            Band(metric: BusinessDaysNegative, max: Some(7)),
        ])"#;
        let scenario: ScenarioDef = ron::from_str(text).unwrap();
        let band = |metric, min, max| Expectation::Band { metric, min, max };
        assert_eq!(
            scenario.expectations,
            [
                band(
                    BandMetric::MoneyGrowthPerWeek,
                    Some(-1_185_000),
                    Some(1_245_000)
                ),
                band(BandMetric::Evictions, None, Some(0)),
                band(BandMetric::TenantMoveOuts, Some(1), None),
                band(BandMetric::BusinessDaysNegative, None, Some(7)),
            ]
        );
        assert!(scenario.expectations.iter().all(|e| e.rule() == "Band"));
        scenario.apply(&mut content()).unwrap();
        let json = serde_json::to_value(&scenario).unwrap();
        assert_eq!(
            serde_json::from_value::<ScenarioDef>(json).unwrap(),
            scenario
        );
    }

    /// Ein sinnloses Band lehnt schon `apply` ab, mit Kennzahl und Szenario.
    #[test]
    fn senseless_bands_are_rejected() {
        use BandMetric::*;
        for (metric, min, max, expected) in [
            (Evictions, None, None, "Band ohne Grenze"),
            (MoneyGrowthPerWeek, Some(2), Some(1), "`min` 2 über `max` 1"),
            (Evictions, None, Some(-1), "negativer Grenze -1"),
            (TenantMoveOuts, Some(-2), Some(3), "negativer Grenze -2"),
            (BusinessDaysNegative, None, Some(-3), "negativer Grenze -3"),
            (BusinessDaysNegative, Some(0), Some(7), "nur `max`"),
        ] {
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            scenario
                .expectations
                .push(Expectation::Band { metric, min, max });
            let error = scenario.apply(&mut content()).unwrap_err().to_string();
            for part in [expected, &format!("{metric:?}"), "Szenario `ad hoc`"] {
                assert!(error.contains(part), "{part}: {error}");
            }
        }
        // Gleiche Grenzen sind erlaubt.
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.expectations.push(Expectation::Band {
            metric: MoneyGrowthPerWeek,
            min: Some(-5),
            max: Some(-5),
        });
        scenario.apply(&mut content()).unwrap();
    }

    /// Eingaben aus RON: nach Tick sortiert, im selben Tick in der Reihenfolge
    /// des Szenarios. Unlesbare Zeit, unbekannter Ort und Ort ohne Rechteck
    /// sind Fehler schon in `apply`; eine Zeit nach dem Laufende ist keiner.
    #[test]
    fn szenario_intents() {
        let parse = |intents: &str| -> ScenarioDef {
            let text = format!(
                r#"Scenario(name: "x", district: "mini", seed: 1, days: 1, intents: [{intents}])"#
            );
            ron::from_str(&text).unwrap()
        };
        let scenario = parse(
            r#"TimeScale(at: "9 12:00", scale: X1),
               Focus(at: "2 04:00:30", place: "a_flat_4_living"),
               TimeScale(at: "2 04:00", scale: X5),
               Focus(at: "2 04:00", place: "tram_stop")"#,
        );
        let mut reg = content();
        scenario.apply(&mut reg).unwrap();
        let got = resolve_intents(&reg, "mini", &scenario.intents).unwrap();
        let at = SimTime::at(1, 4, 0);
        let focus = |key: &str, floor: i8| {
            let layout = reg.district_layout("mini").unwrap();
            let meta = layout.place_meta(layout.place_id(key).unwrap()).unwrap();
            assert_eq!(meta.floor, floor, "{key}");
            let (x, z) = meta.rect.unwrap().center_meters();
            let y = f32::from(floor) * 3.0;
            Intent::SetFocus {
                position: city_core::Vec3::new(x as f32, y, z as f32),
            }
        };
        assert_eq!(
            got,
            [
                (at, Intent::SetTimeScale(TimeScale::X5)),
                (at, focus("tram_stop", 0)),
                (at + 60, focus("a_flat_4_living", 1)),
                (SimTime::at(8, 12, 0), Intent::SetTimeScale(TimeScale::X1)),
            ]
        );

        for (intents, expected) in [
            (r#"Focus(at: "2 04:00", place: "mond")"#, "unbekannter Ort"),
            (
                r#"Focus(at: "2 04:00", place: "outside_work")"#,
                "kein Rechteck",
            ),
            (r#"Focus(at: "4 Uhr", place: "tram_stop")"#, "nicht lesbar"),
            (r#"TimeScale(at: "0 04:00", scale: X1)"#, "nicht lesbar"),
        ] {
            let error = parse(intents).apply(&mut content()).unwrap_err();
            let error = error.to_string();
            assert!(
                error.contains(expected) && error.contains("Szenario `x`"),
                "{error}"
            );
        }
        assert!(parse("").intents.is_empty());
    }

    /// Eingaben des Spielers nennen Objekte des Viertels. Unbekanntes Objekt, eine
    /// Interaktion, die es dort nicht gibt, und ein Szenario ohne Spieler sind Fehler
    /// schon in `apply`.
    #[test]
    fn spieler_intents() {
        let parse = |player: &str, intent: &str| -> ScenarioDef {
            let text = format!(
                r#"Scenario(name: "x", district: "mini", seed: 1, days: 1, {player}
                    intents: [{intent}])"#
            );
            ron::from_str(&text).unwrap()
        };
        // Er steht in der Mitte des Raums, die Augen über dessen Boden.
        let stand = r#"StandAt(at: "1 09:00", place: "a_flat_4_living")"#;
        let scenario = parse("player: Some(()),", stand);
        let mut reg = content();
        scenario.apply(&mut reg).unwrap();
        let layout = reg.district_layout("mini").unwrap();
        let room = layout.place_meta(layout.place_id("a_flat_4_living").unwrap());
        let (x, z) = room.unwrap().rect.unwrap().center_meters();
        let pose = Intent::PlayerPose {
            position: Vec3::new(x as f32, 3.0 + 1.65, z as f32),
            yaw: 0.0,
            pitch: 0.0,
        };
        assert_eq!(
            resolve_intents(&reg, "mini", &scenario.intents).unwrap(),
            [(SimTime::at(0, 9, 0), pose)]
        );
        let error = parse("", stand).apply(&mut content()).unwrap_err();
        assert!(error.to_string().contains("ohne Spieler"), "{error}");

        let report = r#"ReportDefect(at: "1 09:00", object: "a_flat_2_radiator")"#;
        let sleep = r#"Choose(at: "1 00:05", object: "a_flat_2_bed", interaction: "bed.sleep")"#;
        let player = "player: Some(()),";
        let scenario = parse(player, &format!("{report}, {sleep}"));
        let mut reg = content();
        scenario.apply(&mut reg).unwrap();
        assert_eq!(
            resolve_intents(&reg, "mini", &scenario.intents).unwrap(),
            [
                (
                    SimTime::at(0, 0, 5),
                    Intent::ChooseInteraction {
                        object: object_id("mini", "a_flat_2_bed"),
                        interaction: "bed.sleep".into(),
                    }
                ),
                (
                    SimTime::at(0, 9, 0),
                    Intent::ReportDefect {
                        object: object_id("mini", "a_flat_2_radiator"),
                    }
                ),
            ]
        );
        // Räumung und Rückweg (Issue #171).
        let on = r#"Autopilot(at: "2 08:00", on: true)"#;
        let pay = r#"PayArrears(at: "1 08:00", amount: 7_425)"#;
        let alone = "player: Some((no_benefit: true, no_openings: true, no_foraging: true)),";
        let scenario = parse(alone, &format!("{on}, {pay}"));
        let mut reg = content();
        let open = |reg: &Registry| reg.businesses.values().any(|b| !b.openings.is_empty());
        let forages = |reg: &Registry| reg.tasks.contains_key(crate::FORAGE_TASK);
        assert!(reg.balance.player.social_benefit && open(&reg) && forages(&reg));
        scenario.apply(&mut reg).unwrap();
        assert!(!reg.balance.player.social_benefit && !open(&reg) && !forages(&reg));
        let amount = Money(7_425);
        assert_eq!(
            resolve_intents(&reg, "mini", &scenario.intents).unwrap(),
            [
                (SimTime::at(0, 8, 0), Intent::PayArrears { amount }),
                (SimTime::at(1, 8, 0), Intent::SetAutopilot(true)),
            ]
        );
        // Mängel im eigenen Haus (Notiz 0097).
        let decide = r#"DecideRepair(at: "1 09:00", object: "c_flat_1_bed_1", by: Craftsman)"#;
        let pay_bill = r#"PayBill(at: "2 18:00", bill: 3)"#;
        let scenario = parse(player, &format!("{decide}, {pay_bill}"));
        let object = object_id("mini", "c_flat_1_bed_1");
        let by = RepairBy::Craftsman;
        assert_eq!(
            resolve_intents(&content(), "mini", &scenario.intents).unwrap(),
            [
                (SimTime::at(0, 9, 0), Intent::DecideRepair { object, by }),
                (SimTime::at(1, 18, 0), Intent::PayBill { bill: 3 }),
            ]
        );
        for (player, intent, expected) in [
            ("", on, "`Autopilot` ohne Spieler"),
            ("", pay, "`PayArrears` ohne Spieler"),
            ("", report, "`ReportDefect` ohne Spieler"),
            ("", decide, "`DecideRepair` ohne Spieler"),
            ("", pay_bill, "`PayBill` ohne Spieler"),
            ("", sleep, "`Choose` ohne Spieler"),
            (
                "",
                r#"AdvertiseFlat(at: "1 09:00", unit: "c_flat_3", on: true)"#,
                "`AdvertiseFlat` ohne Spieler",
            ),
            (
                "",
                r#"AnswerApplicant(at: "1 09:00", applicant: 1, accept: true)"#,
                "`AnswerApplicant` ohne Spieler",
            ),
            (
                player,
                r#"AdvertiseFlat(at: "1 09:00", unit: "bakery", on: true)"#,
                "unbekannte Wohnung im Viertel `mini`",
            ),
            (
                player,
                r#"ReportDefect(at: "1 09:00", object: "mond")"#,
                "`mond`: Szenario `x`: unbekanntes Objekt",
            ),
            (
                player,
                r#"Choose(at: "1 09:00", object: "mond", interaction: "bed.sleep")"#,
                "unbekanntes Objekt",
            ),
            (
                player,
                r#"Choose(at: "1 09:00", object: "a_flat_2_stove", interaction: "bed.sleep")"#,
                "`stove` bietet `bed.sleep` nicht an",
            ),
            (
                player,
                r#"Choose(at: "1 09:00", object: "a_flat_2_stove", interaction: "stove.eat_cold")"#,
                "`stove.eat_cold` ist nicht für Spieler",
            ),
            (
                player,
                r#"ReportDefect(at: "neun", object: "a_flat_2_bed")"#,
                "nicht lesbar",
            ),
        ] {
            let error = parse(player, intent).apply(&mut content()).unwrap_err();
            let error = error.to_string();
            assert!(
                error.contains(expected) && error.contains("Szenario `x`"),
                "{error}"
            );
        }
    }

    /// Ohne `members` bleiben die Rollen; nur gesetzte Startwerte wirken.
    #[test]
    fn override_without_members_keeps_roles() {
        let mut reg = content();
        without_money(None).apply(&mut reg).unwrap();
        let unit = members(&reg, "mini", "c_flat_2");
        assert!(matches!(
            &unit.occupancy,
            Some(Occupancy::Household { members }) if members == &["retiree", "unemployed"]
        ));
        assert_eq!(unit.start.balance, Some(Money::ZERO));
    }

    /// Issue #55: Der Schalter `housing_benefit` landet in den
    /// Startwerten der Wohnung, auch in jeder Kopie; ohne Angabe bleibt er
    /// beim Viertel.
    #[test]
    fn override_sets_housing_benefit_flag() {
        let mut reg = content();
        let mut scenario = without_money(None);
        scenario
            .households
            .get_mut("c_flat_2")
            .unwrap()
            .housing_benefit = Some(false);
        scenario.apply(&mut reg).unwrap();
        for district in ["mini", "mini_2"] {
            let unit = members(&reg, district, "c_flat_2");
            assert_eq!(unit.start.housing_benefit, Some(false));
            assert_eq!(unit.start.balance, Some(Money::ZERO));
            assert_eq!(
                members(&reg, district, "c_flat_1").start.housing_benefit,
                None
            );
        }
        // Nur der Schalter: Die Wohnung gilt als überschrieben.
        let mut reg = content();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.households.insert(
            "a_flat_4".into(),
            HouseholdOverride {
                housing_benefit: Some(false),
                ..HouseholdOverride::default()
            },
        );
        scenario.apply(&mut reg).unwrap();
        let unit = members(&reg, "mini", "a_flat_4");
        assert_eq!(unit.start.housing_benefit, Some(false));
        assert!(!unit.start.is_default());
        reg.validate().unwrap();
    }

    /// Gleiche Anzahl Rollen (Betten = Mitglieder), nur bekannte Rollen,
    /// kein negatives Guthaben.
    #[test]
    fn override_members_keeps_count() {
        let reason = |scenario: ScenarioDef| match scenario.apply(&mut content()).unwrap_err() {
            ContentError::Invalid { id, reason } => format!("{id}: {reason}"),
            other => panic!("{other}"),
        };
        assert_eq!(
            reason(without_money(Some(vec!["unemployed".into()]))),
            "c_flat_2: Szenario `ad hoc`: 1 Rollen statt 2 (Mitgliederzahl bleibt)"
        );
        assert_eq!(
            reason(without_money(Some(vec![
                "unemployed".into(),
                "pirat".into()
            ]))),
            "c_flat_2: Szenario `ad hoc`: unbekannte Rolle `pirat`"
        );
        let mut negative = without_money(None);
        negative.households.get_mut("c_flat_2").unwrap().balance = Some(Money(-1));
        assert_eq!(
            reason(negative),
            "c_flat_2: Szenario `ad hoc`: `balance` darf nicht negativ sein"
        );
    }

    /// `member_roles` ändert nur die genannte Person, auch in Kopien, und
    /// übersteht JSON: So hält der Speicherstand das Szenario, dort sind die
    /// Schlüssel Zeichenketten.
    #[test]
    fn member_roles_change_one_person() {
        let text = |change: &str| {
            format!(
                r#"Scenario(name: "x", district: "mini", seed: 1, days: 1, copies: 2,
                    households: {{ "c_flat_2": ({change}) }})"#
            )
        };
        let parse = |change: &str| ron::from_str::<ScenarioDef>(&text(change)).unwrap();
        let scenario = parse(r#"member_roles: {2: "bottle_collector"}"#);
        let json = serde_json::to_value(&scenario).unwrap();
        assert_eq!(
            json["households"]["c_flat_2"]["member_roles"],
            serde_json::json!({ "2": "bottle_collector" })
        );
        let back: ScenarioDef = serde_json::from_value(json).unwrap();
        assert_eq!(back, scenario);
        let mut reg = content();
        back.apply(&mut reg).unwrap();
        for district in ["mini", "mini_2"] {
            assert!(matches!(
                &members(&reg, district, "c_flat_2").occupancy,
                Some(Occupancy::Household { members })
                    if members == &["retiree", "bottle_collector"]
            ));
        }
        // Ohne das Feld steht nichts davon im Szenario.
        let json = serde_json::to_value(parse("balance: Some(0)")).unwrap();
        assert_eq!(json["households"]["c_flat_2"].get("member_roles"), None);

        for (change, expected) in [
            (
                r#"member_roles: {3: "unemployed"}"#,
                "Person 3 gibt es nicht, die Wohnung hat 2",
            ),
            (
                r#"member_roles: {0: "unemployed"}"#,
                "Person 0 gibt es nicht, die Wohnung hat 2",
            ),
            (r#"member_roles: {1: "pirat"}"#, "unbekannte Rolle `pirat`"),
            (
                r#"members: Some(["retiree", "unemployed"]), member_roles: {1: "unemployed"}"#,
                "`members` und `member_roles` schließen sich aus",
            ),
        ] {
            let error = parse(change).apply(&mut content()).unwrap_err().to_string();
            let expected = format!("Szenario `x`: {expected}");
            assert!(
                error.contains("c_flat_2") && error.contains(&expected),
                "{error}"
            );
        }
    }

    /// Unbekannte Wohnung, Laden und Spielerwohnung werden abgewiesen.
    #[test]
    fn unknown_household_unit_is_rejected() {
        for (unit, expected) in [
            ("z_flat_9", "unbekannte Wohnung im Viertel"),
            ("estate_agency", "Wohnung hat keinen NPC-Haushalt"),
            ("a_flat_2", "Wohnung hat keinen NPC-Haushalt"),
        ] {
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            scenario
                .households
                .insert(unit.into(), HouseholdOverride::default());
            let err = scenario.apply(&mut content()).unwrap_err();
            assert!(err.to_string().contains(expected), "{unit}: {err}");
        }
    }

    /// Das RON-Format aus dem Entwurf (9.1) liest sich.
    #[test]
    fn households_parse_from_ron() {
        let scenario: ScenarioDef = ron::from_str(
            r#"Scenario(name: "x", district: "mini", seed: 1, days: 14,
                households: {
                    "a_flat_4": (balance: Some(0), pantry_per_member: Some(6), housing_benefit: Some(false)),
                    "c_flat_2": (members: Some(["unemployed", "unemployed"]), balance: Some(0)),
                })"#,
        )
        .unwrap();
        assert_eq!(scenario.households.len(), 2);
        assert_eq!(scenario.households["a_flat_4"].members, None);
        assert_eq!(scenario.households["a_flat_4"].pantry_per_member, Some(6));
        assert_eq!(scenario.households["a_flat_4"].housing_benefit, Some(false));
        assert_eq!(scenario.households["c_flat_2"].housing_benefit, None);
        assert_eq!(
            scenario.households["c_flat_2"].members.as_deref(),
            Some(&["unemployed".to_owned(), "unemployed".to_owned()][..])
        );
    }

    fn placed<'a>(reg: &'a Registry, district: &str, key: &str) -> &'a crate::PlacedObject {
        reg.district_layout(district)
            .unwrap()
            .placed_objects()
            .iter()
            .find(|o| o.key == key)
            .unwrap()
    }

    /// Issue #54 (Entwurf 1.3, 13.2): Die Überschreibung gilt vor dem
    /// Kopieren, im Layout des Viertels und in jeder Kopie; andere Objekte
    /// bleiben unberührt.
    #[test]
    fn override_condition_and_broken_from_scenario() {
        let mut reg = content();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.copies = 2;
        scenario.objects.insert(
            "c_flat_1_radiator".into(),
            ObjectOverride {
                condition: None,
                broken: Some(true),
            },
        );
        scenario.objects.insert(
            "c_flat_1_faucet".into(),
            ObjectOverride {
                condition: Some(34),
                broken: None,
            },
        );
        let shipped = content();
        let shipped = |key: &str| placed(&shipped, "mini", key).condition;
        scenario.apply(&mut reg).unwrap();
        for district in ["mini", "mini_2"] {
            // Ohne Angabe bleibt der Wert des Viertels.
            let radiator = placed(&reg, district, "c_flat_1_radiator");
            let expected = (shipped("c_flat_1_radiator"), Some(true));
            assert_eq!((radiator.condition, radiator.broken), expected);
            let faucet = placed(&reg, district, "c_flat_1_faucet");
            assert_eq!((faucet.condition, faucet.broken), (Some(34), None));
            let other = placed(&reg, district, "c_flat_2_faucet");
            let expected = (shipped("c_flat_2_faucet"), None);
            assert_eq!((other.condition, other.broken), expected);
        }
        // Auch die Definition trägt den Wert (für spätere Kopien).
        let def = reg
            .district("mini")
            .unwrap()
            .buildings
            .iter()
            .flat_map(|b| &b.units)
            .flat_map(|u| &u.rooms)
            .flat_map(|r| &r.objects)
            .find(|o| o.id == "c_flat_1_faucet")
            .unwrap();
        assert_eq!(def.condition, Some(34));
    }

    /// Issue #54 (Entwurf 2.8 Regel 6): unbekanntes Objekt, Startzustand über
    /// 100, `broken` am Typ ohne Zustandsfeld, unbekannte Politik, fremder
    /// Eigentümer.
    #[test]
    fn scenario_objects_and_owners_are_checked() {
        let apply = |change: fn(&mut ScenarioDef)| {
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            change(&mut scenario);
            scenario.apply(&mut content()).unwrap_err().to_string()
        };
        let err = apply(|s| {
            s.objects
                .insert("z_flat_9_faucet".into(), ObjectOverride::default());
        });
        assert!(
            err.contains("z_flat_9_faucet") && err.contains("unbekanntes Objekt im Viertel"),
            "{err}"
        );
        let err = apply(|s| {
            s.objects.insert(
                "c_flat_1_faucet".into(),
                ObjectOverride {
                    condition: Some(120),
                    broken: None,
                },
            );
        });
        assert!(err.contains("liegt nicht in 0–100"), "{err}");
        let err = apply(|s| {
            s.objects.insert(
                "kiosk_table_1".into(),
                ObjectOverride {
                    condition: None,
                    broken: Some(true),
                },
            );
        });
        assert!(err.contains("kein Zustandsfeld `broken"), "{err}");
        let err = apply(|s| {
            s.owners.insert("landlord_c".into(), "faul".into());
        });
        assert!(
            err.contains("landlord_c") && err.contains("unbekannte Eigentümer-Politik `faul`"),
            "{err}"
        );
        let err = apply(|s| {
            s.owners.insert("landlord_z".into(), "nie".into());
        });
        assert!(
            err.contains("Eigentümer besitzt kein Gebäude im Viertel `mini`"),
            "{err}"
        );
    }

    /// `owners` ersetzt die Zuordnung aus `balance.ron` (Issue #54); `objects`
    /// und `owners` lesen sich aus RON.
    #[test]
    fn objects_and_owners_parse_and_apply() {
        let scenario: ScenarioDef = ron::from_str(
            r#"Scenario(name: "x", district: "mini", seed: 1, days: 2,
                objects: { "c_flat_1_radiator": (broken: Some(true)) },
                owners: { "landlord_c": "gewissenhaft" })"#,
        )
        .unwrap();
        assert_eq!(
            scenario.objects["c_flat_1_radiator"],
            ObjectOverride {
                condition: None,
                broken: Some(true)
            }
        );
        let mut reg = content();
        assert_eq!(reg.balance.maintenance.owners["landlord_c"], "sparsam");
        scenario.apply(&mut reg).unwrap();
        assert_eq!(reg.balance.maintenance.owners["landlord_c"], "gewissenhaft");
        assert_eq!(reg.balance.maintenance.owners["landlord_a"], "sparsam");
        assert_eq!(reg.balance.maintenance.owners["landlord_b"], "normal");
    }

    /// `ClosingTime` liest sich aus RON wie in den Szenarien (Issue #51).
    #[test]
    fn closing_time_parses_from_ron() {
        let e: Expectation = ron::from_str("ClosingTime(max_minutes_after_close: 15)").unwrap();
        assert_eq!(
            e,
            Expectation::ClosingTime {
                max_minutes_after_close: 15
            }
        );
        assert_eq!(e.rule(), "Ladenschluss");
    }

    /// `RepairTime` liest sich aus RON wie in den Mängel-Szenarien (#54).
    #[test]
    fn repair_time_parses_from_ron() {
        let e: Expectation = ron::from_str("RepairTime(max_hours: 72)").unwrap();
        assert_eq!(e, Expectation::RepairTime { max_hours: 72 });
        assert_eq!(e.rule(), "Reparaturzeit");
    }

    /// „Miete pünktlich“ liest sich aus RON (Issue #55).
    #[test]
    fn rent_on_time_parses_from_ron() {
        let e: Expectation = ron::from_str("RentOnTime").unwrap();
        assert_eq!(e, Expectation::RentOnTime);
        assert_eq!(e.rule(), "Miete pünktlich");
    }

    /// „Mietminderung“ liest sich mit beiden Sätzen aus RON (Issue #56).
    #[test]
    fn rent_reduction_parses_from_ron() {
        let text = "RentReduction(heating_percent: 40, other_percent: 20)";
        let e: Expectation = ron::from_str(text).unwrap();
        let expected = Expectation::RentReduction {
            heating_percent: 40,
            other_percent: 20,
        };
        assert_eq!(e, expected);
        assert_eq!(e.rule(), "Mietminderung");
    }

    /// Die Erwartungen rund um Pfand lesen sich aus RON (Issue #79).
    #[test]
    fn deposit_expectations_parse_from_ron() {
        let text = "[DepositBacked, NewEmpties(min_per_open_day: 40, max_per_open_day: 80, \
                    min_zones: 4, min_resident_drinks: 1), CollectorIncome(min: 2000, max: 7500)]";
        let all: Vec<Expectation> = ron::from_str(text).unwrap();
        let expected = [
            Expectation::DepositBacked,
            Expectation::NewEmpties {
                min_per_open_day: 40,
                max_per_open_day: 80,
                min_zones: 4,
                min_resident_drinks: 1,
            },
            Expectation::CollectorIncome {
                min: Money::from_euros(20),
                max: Money::from_euros(75),
            },
        ];
        assert_eq!(all, expected);
        let rules = ["Pfanddeckung", "Neues Leergut", "Ertrag des Sammlers"];
        assert_eq!(all.iter().map(Expectation::rule).collect::<Vec<_>>(), rules);
    }

    /// Die Erwartungen an LOD 0 lesen sich aus RON wie in `lod0_3_tage`
    /// (Issue #121).
    #[test]
    fn body_expectations_parse_from_ron() {
        let all: Vec<Expectation> =
            ron::from_str("[NoUnreachable, NoStuckBodies(min_walks_per_day: 50)]").unwrap();
        let expected = [
            Expectation::NoUnreachable,
            Expectation::NoStuckBodies {
                min_walks_per_day: 50,
            },
        ];
        assert_eq!(all, expected);
        let rules = ["Erreichbarkeit", "Festhänger"];
        assert_eq!(all.iter().map(Expectation::rule).collect::<Vec<_>>(), rules);
    }

    /// `ShiftAttendance` liest sich mit und ohne Ausnahmen. Eine unbekannte Rolle und eine
    /// Ausnahme, die nichts senkt, lehnt das Laden ab.
    #[test]
    fn attendance_roles() {
        let apply = |text: &str| {
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            scenario.expectations = vec![ron::from_str(text).unwrap()];
            let result = scenario.apply(&mut content());
            result.map_err(|e| e.to_string())
        };
        apply("ShiftAttendance(min_share: 0.9)").unwrap();
        apply("ShiftAttendance(min_share: 0.9, roles: {\"baker\": 0.5})").unwrap();
        for role in ["\"backer\": 0.5", "\"baker\": 0.9", "\"baker\": -0.1"] {
            let text = format!("ShiftAttendance(min_share: 0.9, roles: {{{role}}})");
            assert!(apply(&text).unwrap_err().contains("Ausnahme"), "{role}");
        }
        for share in ["0.0", "-0.5", "1.1", "NaN"] {
            let text = format!("ShiftAttendance(min_share: {share})");
            assert!(apply(&text).unwrap_err().contains("`min_share`"), "{share}");
        }
    }

    /// Was `CriticalNeeds` still nicht prüfte, lehnt das Laden ab (Issue #253).
    #[test]
    fn critical_needs_watch_something() {
        let apply = |needs: &str, below: &str| {
            let text = format!("CriticalNeeds(needs: [{needs}], below: {below}, max_minutes: 60)");
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            scenario.expectations = vec![ron::from_str(&text).unwrap()];
            let result = scenario.apply(&mut content());
            result.map_err(|e| e.to_string())
        };
        apply("\"hunger\", \"thirst\"", "10.0").unwrap();
        for (needs, below, expected) in [
            ("\"hunger\", \"hungr\"", "10.0", "`hungr`"),
            ("", "10.0", "ohne Bedürfnis"),
            ("\"hunger\"", "0.0", "`below`"),
            ("\"hunger\"", "NaN", "`below`"),
        ] {
            let error = apply(needs, below).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    /// Die Erwartungen an den Spieler lesen sich aus RON und brauchen ihn im Szenario
    /// (Issue #167). Was nichts prüfte, lehnt das Laden ab.
    #[test]
    fn player_expectations() {
        let text = "[PlayerSurvives(needs: [\"hunger\"], below: 10.0, max_minutes: 60), \
                    PlayerRentOnTime(min_payments: 2), \
                    PlayerLivesOnWork(min_wage: 42400, max_bottle_deposit: 100), \
                    PlayerForages(min_share_percent: 40, min_per_hour: 176, max_per_hour: 265)]";
        let all: Vec<Expectation> = ron::from_str(text).unwrap();
        let rules = [
            "Spieler überlebt",
            "Spieler zahlt Miete",
            "Spieler lebt von Arbeit",
            "Spieler sammelt Pfand",
        ];
        assert_eq!(all.iter().map(Expectation::rule).collect::<Vec<_>>(), rules);
        let apply = |expectation: Expectation, player: bool| {
            let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
            scenario.player = player.then(PlayerStartDef::default);
            scenario.expectations = vec![expectation];
            let result = scenario.apply(&mut content());
            result.map_err(|e| e.to_string())
        };
        for expectation in all {
            apply(expectation.clone(), true).unwrap();
            let error = apply(expectation, false).unwrap_err();
            assert!(error.contains("ohne Spieler"), "{error}");
        }
        for (text, expected) in [
            (
                "PlayerSurvives(needs: [], below: 10.0, max_minutes: 60)",
                "ohne Bedürfnis",
            ),
            (
                "PlayerSurvives(needs: [\"mut\"], below: 10.0, max_minutes: 60)",
                "`mut`",
            ),
            (
                "PlayerSurvives(needs: [\"hunger\"], below: 0.0, max_minutes: 60)",
                "`below`",
            ),
            (
                "PlayerSurvives(needs: [\"hunger\"], below: NaN, max_minutes: 60)",
                "`below`",
            ),
            ("PlayerRentOnTime(min_payments: 0)", "`min_payments`"),
            (
                "PlayerLivesOnWork(min_wage: 0, max_bottle_deposit: 0)",
                "`min_wage`",
            ),
            (
                "PlayerLivesOnWork(min_wage: 1, max_bottle_deposit: -1)",
                "`max_bottle_deposit`",
            ),
            (
                "PlayerForages(min_share_percent: 0, min_per_hour: 1, max_per_hour: 2)",
                "Anteil",
            ),
            (
                "PlayerForages(min_share_percent: 101, min_per_hour: 1, max_per_hour: 2)",
                "Anteil",
            ),
            (
                "PlayerForages(min_share_percent: 40, min_per_hour: 3, max_per_hour: 2)",
                "`max_per_hour`",
            ),
        ] {
            let error = apply(ron::from_str(text).unwrap(), true).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}
