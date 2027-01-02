//! Intent-Protokoll für Replays: JSONL, eine Zeile je Eintrag.
//!
//! Die erste Zeile ist der Kopf ([`ReplayHeader`]), danach folgen Intents und
//! Zustands-Hashes, jeweils mit ihrem Tick:
//!
//! ```json
//! {"format":1,"scenario":{…},"content_checksum":"16 hex","load_agents":0,"nav":"grid","start_tick":0}
//! {"tick":180000,"focus":[10000,0,-6000]}
//! {"tick":180000,"scale":"X1"}
//! {"tick":180001,"pose":[10000,1650,-6000,9000,-250]}
//! {"tick":180002,"choose":{"object":17,"interaction":"sit"}}
//! {"tick":180900,"abort":true}
//! {"tick":180950,"complete":{"quality":850,"elapsed":1200}}
//! {"tick":180960,"read":5}
//! {"tick":180970,"report":17}
//! {"tick":180975,"lapse":{"until":230400}}
//! {"tick":180980,"autopilot":true}
//! {"tick":180993,"pay_arrears":37896}
//! {"tick":180995,"flat":{"unit":"mini/c_flat_3","on":true}}
//! {"tick":180996,"applicant":{"number":2,"accept":true}}
//! {"tick":180997,"repair":{"object":17,"by":"craftsman"}}
//! {"tick":180998,"pay_bill":4}
//! {"tick":181200,"hash":"bdefdfdb5bdf255d"}
//! ```
//!
//! - Positionen sind ganze Millimeter, Winkel (Yaw, Pitch) Hundertstelgrad:
//!   genau die Werte aus [`Intent::quantized`].
//! - Die Dateireihenfolge ist die Reihenfolge der `push_intent`-Aufrufe;
//!   Ticks steigen nie ab.
//! - Die Qualität (`complete`) steht in ganzen Promille, die Dauer in Ticks.
//! - `read` nennt die letzte gelesene Nachricht im Postfach.
//! - `report` nennt das Objekt, dessen Mangel der Spieler meldet.
//! - `lapse` beginnt den Zeitraffer: `until` nennt den Tick des Ziels, `{}` heißt ohne
//!   Ziel. `{"off":true}` beendet ihn. Dass er von selbst endete, steht nicht im Protokoll.
//! - `autopilot` schaltet ihn ein (`true`) oder aus (`false`).
//! - `pay_arrears` nennt in Cent, wie viel der Spieler höchstens auf den Mietrückstand zahlt.
//! - `repair` nennt, wer einen Mangel in seinem Haus behebt: `craftsman` oder `myself`.
//! - `pay_bill` nennt die Nummer der Handwerkerrechnung, die er zahlt.
//! - `flat` inseriert eine Wohnung im Haus des Spielers oder beendet das Inserat, `applicant` sagt
//!   einem Bewerber zu oder ab (Notiz 0098).
//! - Ein Hash gilt für den Stand bei `now == tick`, **vor** den Intents
//!   dieses Ticks.
//! - Beginnt das Protokoll an einem Spielstand, nennt der Kopf ihn (Notiz 0071):
//!   `"save":{"checksum":"16 hex","state_hash":"16 hex"}`. Der Stand liegt daneben und
//!   heißt gleich ([`crate::file::save_beside`]). Ohne `save` beginnt es bei Tick 0.
//! - Wie dicht die Hashes stehen, entscheidet der Schreiber. [`crate::session`] setzt
//!   einen vor und nach jedem Tick mit Intents.
//! - Jede Zeile endet mit einem Zeilenumbruch. Fehlt er am Dateiende, ist die
//!   letzte Zeile unvollständig, und das Lesen meldet einen Fehler.
//! - Zugesagt ist nur diese Schreibweise. Der Leser nimmt auch gleichwertiges
//!   JSON mit denselben Werten an, etwa andere Leerzeichen oder Listen statt
//!   Objekten.
//!
//! Neue Arten von Einträgen bekommen ein eigenes Feld. Ältere Leser lehnen sie
//! als unbekannt ab, statt sie zu übergehen.

use crate::SaveHeader;
use crate::game::Setup;
use city_core::geom::{cdeg_to_deg, deg_to_cdeg, mm_to_world, world_to_mm};
use city_core::hash::StateHasher;
use city_core::intent::quality_permille;
use city_core::{
    Intent, IntentValueError, ItemAction, ItemId, LapseGoal, Money, ObjectId, RepairBy, SimTime,
    TimeScale,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::io::{self, BufRead, Write};
use thiserror::Error;

/// Aktuelle Version des Protokollformats.
pub const REPLAY_FORMAT: u32 = 1;

/// Kopf eines Protokolls: alles, was ein Replay zum Aufbau der Welt braucht.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayHeader {
    /// Formatversion ([`REPLAY_FORMAT`]).
    pub format: u32,
    /// Das ganze Szenario als JSON-Wert, ohne seine Intents: Die stehen als
    /// Zeilen im Protokoll und liefen sonst doppelt.
    pub scenario: serde_json::Value,
    /// Prüfsumme des Contents (`city_content::content_checksum`).
    #[serde(with = "hex64")]
    pub content_checksum: u64,
    /// Zusätzliche Agenten für Lasttests.
    pub load_agents: u32,
    /// Lokale Navigation (`off`, `grid`).
    pub nav: String,
    /// Beginn der Aufzeichnung. Mit `save` der Tick des Stands. Ohne ihn nur zur
    /// Information: Dann rechnet ein Replay ab Tick 0.
    pub start_tick: u64,
    /// Spielstand, an dem das Protokoll beginnt. Ältere Leser lehnen das Feld ab.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save: Option<SaveRef>,
}

/// Woran ein Protokoll seinen Spielstand erkennt. Einen Dateinamen nennt es nicht: Die
/// Autosaves rücken weiter, und ein Pfad gehört nicht in einen Fehlerbericht.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveRef {
    /// Prüfsumme über die ganze Datei. Der Zustands-Hash genügt nicht, er enthält etwa
    /// die anstehenden Intents nicht.
    #[serde(with = "hex64")]
    pub checksum: u64,
    /// Zustands-Hash aus dem Kopf des Stands.
    #[serde(with = "hex64")]
    pub state_hash: u64,
}

/// Prüfsumme eines geschriebenen Spielstands für [`SaveRef`].
pub fn save_checksum(file: &[u8]) -> u64 {
    let mut hasher = StateHasher::default();
    hasher.write(file);
    hasher.finish()
}

impl ReplayHeader {
    /// Kopf eines Protokolls ab dem Spielstand `file` mit dem Kopf `save` und dem Aufbau
    /// `setup`. Last-Agenten stecken schon im Zustand.
    pub fn from_save(save: &SaveHeader, setup: &Setup, file: &[u8]) -> Self {
        Self {
            format: REPLAY_FORMAT,
            scenario: setup.scenario.clone(),
            content_checksum: save.content_checksum,
            load_agents: 0,
            nav: setup.nav.clone(),
            start_tick: save.sim_time.ticks(),
            save: Some(SaveRef {
                checksum: save_checksum(file),
                state_hash: save.state_hash,
            }),
        }
    }
}

/// Inhalt einer Protokollzeile.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplayEntry {
    /// Eingabe an die Simulation, gerundet ([`Intent::quantized`]).
    Intent(Intent),
    /// Erwarteter Zustands-Hash.
    Hash(u64),
}

/// Eine Protokollzeile nach dem Kopf.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplayLine {
    pub tick: SimTime,
    pub entry: ReplayEntry,
}

/// Fehler beim Schreiben oder Lesen eines Protokolls.
#[derive(Debug, Error)]
pub enum ReplayError {
    #[error("E/A-Fehler: {0}")]
    Io(#[from] io::Error),
    /// `line` zählt ab 1, der Kopf ist Zeile 1.
    #[error("Protokoll, Zeile {line}: {source}")]
    Line { line: u64, source: ReplayLineError },
}

/// Was an einer Protokollzeile nicht stimmt.
#[derive(Debug, PartialEq, Error)]
pub enum ReplayLineError {
    #[error("Kopf fehlt, das Protokoll ist leer")]
    MissingHeader,
    #[error("Format {0} ist unbekannt, lesbar ist {REPLAY_FORMAT}")]
    UnknownFormat(u32),
    #[error("das Szenario im Kopf enthält Intents; sie gehören als Zeilen ins Protokoll")]
    ScenarioIntents,
    #[error("Zeile ist unvollständig (Zeilenumbruch fehlt)")]
    Truncated,
    #[error("ungültiger Eintrag: {0}")]
    Syntax(String),
    #[error("neben `tick` steht {0}-mal ein Eintrag, erlaubt ist genau einer")]
    EntryCount(usize),
    #[error("Tick {tick} liegt vor dem Tick {previous} der Zeile davor")]
    TickDescends { previous: u64, tick: u64 },
    #[error(transparent)]
    Value(#[from] IntentValueError),
    #[error("Winkel außerhalb des Bereichs (Yaw −18000 bis 17999, Pitch −8900 bis 8900)")]
    AngleOutOfRange,
}

impl From<serde_json::Error> for ReplayLineError {
    fn from(error: serde_json::Error) -> Self {
        // `serde_json` zählt Zeilen nur innerhalb der einen Zeile („line 1“);
        // neben der echten Zeilennummer wäre das irreführend.
        Self::Syntax(error.to_string().replace(" at line 1 column", ", Spalte"))
    }
}

/// Eine Zeile, wie sie in der Datei steht: `tick` und genau ein weiteres Feld.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLine {
    tick: SimTime,
    /// X, Y, Z in mm.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    focus: Option<[i32; 3]>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    scale: Option<TimeScale>,
    /// X, Y, Z in mm, Yaw und Pitch in Hundertstelgrad.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pose: Option<[i32; 5]>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    choose: Option<RawChoose>,
    /// Immer `true`; `false` ist ein Fehler.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    abort: Option<bool>,
    /// Immer `true`; `false` ist ein Fehler.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    automate: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    complete: Option<RawComplete>,
    /// `id` der letzten gelesenen Nachricht.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<u64>,
    /// Objekt des gemeldeten Mangels.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<ObjectId>,
    /// An oder aus.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    autopilot: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    lapse: Option<RawLapse>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    lamp: Option<RawLamp>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    door: Option<RawDoor>,
    /// Höchstbetrag einer Zahlung auf den Mietrückstand, in Cent.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pay_arrears: Option<Money>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    repair: Option<RawRepair>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pay_bill: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    item: Option<RawItem>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    flat: Option<RawFlat>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    applicant: Option<RawApplicant>,
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    hash: Option<Hex64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChoose {
    object: ObjectId,
    interaction: String,
}

/// Mangel an einem Objekt in seinem Haus, und wer ihn behebt.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRepair {
    object: ObjectId,
    by: RawRepairBy,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawRepairBy {
    Craftsman,
    Myself,
}

impl From<RepairBy> for RawRepairBy {
    fn from(by: RepairBy) -> Self {
        match by {
            RepairBy::Craftsman => Self::Craftsman,
            RepairBy::Myself => Self::Myself,
        }
    }
}

impl From<RawRepairBy> for RepairBy {
    fn from(raw: RawRepairBy) -> Self {
        match raw {
            RawRepairBy::Craftsman => Self::Craftsman,
            RawRepairBy::Myself => Self::Myself,
        }
    }
}

/// Lampe eines Raums, mit seiner Orts-ID.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLamp {
    place: String,
    on: bool,
}

/// Tür zwischen zwei Orten, mit ihren IDs.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDoor {
    from: String,
    to: String,
    open: bool,
}

/// Griff nach einem Gegenstand.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawItem {
    id: ItemId,
    #[serde(rename = "do")]
    action: RawAction,
}

/// Inserat für eine Wohnung oder sein Ende.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFlat {
    unit: String,
    on: bool,
}

/// Zu- oder Absage an einen Bewerber.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawApplicant {
    number: u32,
    accept: bool,
}

/// Ablageposen als X, Y, Z in mm und Yaw in Hundertstelgrad.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawAction {
    PickUp,
    PutDown([i32; 4]),
    Discard([i32; 4]),
    Stow,
    PutInto(ObjectId),
    Consume,
}

impl From<ItemAction> for RawAction {
    fn from(action: ItemAction) -> Self {
        let raw = |position, yaw| {
            let [x, y, z] = world_to_mm(position);
            [x, y, z, deg_to_cdeg(yaw)]
        };
        match action {
            ItemAction::PickUp => Self::PickUp,
            ItemAction::PutDown { position, yaw } => Self::PutDown(raw(position, yaw)),
            ItemAction::Discard { position, yaw } => Self::Discard(raw(position, yaw)),
            ItemAction::Stow => Self::Stow,
            ItemAction::PutInto { container } => Self::PutInto(container),
            ItemAction::Consume => Self::Consume,
        }
    }
}

impl From<RawAction> for ItemAction {
    fn from(raw: RawAction) -> Self {
        match raw {
            RawAction::PickUp => Self::PickUp,
            RawAction::PutDown([x, y, z, yaw]) => Self::PutDown {
                position: mm_to_world([x, y, z]),
                yaw: cdeg_to_deg(yaw),
            },
            RawAction::Discard([x, y, z, yaw]) => Self::Discard {
                position: mm_to_world([x, y, z]),
                yaw: cdeg_to_deg(yaw),
            },
            RawAction::Stow => Self::Stow,
            RawAction::PutInto(container) => Self::PutInto { container },
            RawAction::Consume => Self::Consume,
        }
    }
}

/// Qualität in Promille, Dauer in Ticks.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawComplete {
    quality: u16,
    elapsed: u64,
}

/// Beginn mit oder ohne Ziel oder, mit `off`, das Ende des Zeitraffers.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLapse {
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    until: Option<SimTime>,
    /// Immer `true`; `false` ist ein Fehler.
    #[serde(default, deserialize_with = "present")]
    #[serde(skip_serializing_if = "Option::is_none")]
    off: Option<bool>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
struct Hex64(#[serde(with = "hex64")] u64);

/// Ein vorhandenes Feld muss einen Wert tragen; `null` ist ein Fehler.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// 64-Bit-Werte als genau 16 Hex-Ziffern (JSON-Zahlen verlieren in vielen
/// Werkzeugen Stellen).
mod hex64 {
    use super::*;

    pub fn serialize<S: Serializer>(value: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{value:016x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let text = String::deserialize(d)?;
        // `from_str_radix` nähme auch ein Vorzeichen an.
        if text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            u64::from_str_radix(&text, 16).map_err(serde::de::Error::custom)
        } else {
            Err(serde::de::Error::custom(format!(
                "`{text}` hat nicht genau 16 Hex-Ziffern"
            )))
        }
    }
}

impl RawLine {
    fn from_intent(tick: SimTime, intent: &Intent) -> Result<Self, IntentValueError> {
        let mut raw = Self {
            tick,
            ..Self::default()
        };
        match intent.clone().quantized()? {
            Intent::PlayerPose {
                position,
                yaw,
                pitch,
            } => {
                let [x, y, z] = world_to_mm(position);
                raw.pose = Some([x, y, z, deg_to_cdeg(yaw), deg_to_cdeg(pitch)]);
            }
            Intent::SetFocus { position } => raw.focus = Some(world_to_mm(position)),
            Intent::ChooseInteraction {
                object,
                interaction,
            } => {
                raw.choose = Some(RawChoose {
                    object,
                    interaction,
                })
            }
            Intent::SetTimeScale(scale) => raw.scale = Some(scale),
            Intent::AbortInteraction => raw.abort = Some(true),
            Intent::AutomateInteraction => raw.automate = Some(true),
            Intent::CompleteInteraction { quality, elapsed } => {
                raw.complete = Some(RawComplete {
                    quality: quality_permille(quality)?,
                    elapsed,
                });
            }
            Intent::MarkMessagesRead { up_to } => raw.read = Some(up_to),
            Intent::ReportDefect { object } => raw.report = Some(object),
            Intent::SetLapse(goal) => {
                raw.lapse = Some(RawLapse {
                    until: goal.and_then(|g| g.until),
                    off: goal.is_none().then_some(true),
                });
            }
            Intent::SetAutopilot(on) => raw.autopilot = Some(on),
            Intent::SwitchLamp { place, on } => raw.lamp = Some(RawLamp { place, on }),
            Intent::SetDoor { from, to, open } => raw.door = Some(RawDoor { from, to, open }),
            Intent::PayArrears { amount } => raw.pay_arrears = Some(amount),
            Intent::PayBill { bill } => raw.pay_bill = Some(bill),
            Intent::DecideRepair { object, by } => {
                raw.repair = Some(RawRepair {
                    object,
                    by: by.into(),
                });
            }
            Intent::UseItem { item, action } => {
                raw.item = Some(RawItem {
                    id: item,
                    action: action.into(),
                });
            }
            Intent::AdvertiseFlat { unit, on } => raw.flat = Some(RawFlat { unit, on }),
            Intent::AnswerApplicant { applicant, accept } => {
                raw.applicant = Some(RawApplicant {
                    number: applicant,
                    accept,
                });
            }
        }
        Ok(raw)
    }

    /// Zerlegt die Zeile ohne `..`, und jedes Feld muss benutzt sein: Ein neuer Intent,
    /// den nur der Schreiber kennt, bricht den Bau.
    #[deny(unused_variables)]
    fn into_entry(self) -> Result<ReplayEntry, ReplayLineError> {
        let Self {
            tick: _,
            focus,
            scale,
            pose,
            choose,
            abort,
            automate,
            complete,
            read,
            report,
            autopilot,
            lapse,
            lamp,
            door,
            pay_arrears,
            repair,
            pay_bill,
            item,
            flat,
            applicant,
            hash,
        } = self;
        let focus = focus.map(|mm| Intent::SetFocus {
            position: mm_to_world(mm),
        });
        let scale = scale.map(Intent::SetTimeScale);
        let pose = pose.map(|[x, y, z, yaw, pitch]| Intent::PlayerPose {
            position: mm_to_world([x, y, z]),
            yaw: cdeg_to_deg(yaw),
            pitch: cdeg_to_deg(pitch),
        });
        let choose = choose.map(|c| Intent::ChooseInteraction {
            object: c.object,
            interaction: c.interaction,
        });
        let abort = match abort {
            Some(false) => {
                return Err(ReplayLineError::Syntax("`abort` ist immer `true`".into()));
            }
            abort => abort.map(|_| Intent::AbortInteraction),
        };
        let automate = match automate {
            Some(false) => {
                return Err(ReplayLineError::Syntax(
                    "`automate` ist immer `true`".into(),
                ));
            }
            automate => automate.map(|_| Intent::AutomateInteraction),
        };
        let complete = match complete {
            Some(c) if c.quality > 1000 => {
                return Err(ReplayLineError::Syntax(
                    "`quality` liegt über 1000 Promille".into(),
                ));
            }
            complete => complete.map(|c| Intent::CompleteInteraction {
                quality: f32::from(c.quality) / 1000.0,
                elapsed: c.elapsed,
            }),
        };
        let read = read.map(|up_to| Intent::MarkMessagesRead { up_to });
        let report = report.map(|object| Intent::ReportDefect { object });
        let lapse = match lapse {
            None => None,
            Some(RawLapse { until, off: None }) => Some(Some(LapseGoal { until })),
            Some(RawLapse {
                until: None,
                off: Some(true),
            }) => Some(None),
            Some(_) => {
                return Err(ReplayLineError::Syntax(
                    "`off` ist immer `true` und steht allein".into(),
                ));
            }
        };
        let lapse = lapse.map(Intent::SetLapse);
        let autopilot = autopilot.map(Intent::SetAutopilot);
        let lamp = lamp.map(|RawLamp { place, on }| Intent::SwitchLamp { place, on });
        let door = door.map(|RawDoor { from, to, open }| Intent::SetDoor { from, to, open });
        let pay = pay_arrears.map(|amount| Intent::PayArrears { amount });
        let bill = pay_bill.map(|bill| Intent::PayBill { bill });
        let repair = repair.map(|RawRepair { object, by }| Intent::DecideRepair {
            object,
            by: by.into(),
        });
        let item = item.map(|RawItem { id, action }| Intent::UseItem {
            item: id,
            action: action.into(),
        });
        let flat = flat.map(|RawFlat { unit, on }| Intent::AdvertiseFlat { unit, on });
        let applicant = applicant.map(|a| Intent::AnswerApplicant {
            applicant: a.number,
            accept: a.accept,
        });
        let hash = hash.map(|Hex64(hash)| ReplayEntry::Hash(hash));
        let mut entries = [
            focus, scale, pose, choose, abort, automate, complete, read, report, lapse, autopilot,
            lamp, door, pay, repair, bill, item, flat, applicant,
        ]
        .into_iter()
        .flatten()
        .map(ReplayEntry::Intent)
        .chain(hash);
        let entry = match (entries.next(), entries.count()) {
            (Some(entry), 0) => entry,
            (None, _) => return Err(ReplayLineError::EntryCount(0)),
            (Some(_), more) => return Err(ReplayLineError::EntryCount(more + 1)),
        };
        // Der Schreiber legt nur gerundete Werte ab. Alles andere stammt nicht
        // von ihm und würde beim Einreihen still zu einem anderen Wert.
        if let ReplayEntry::Intent(intent) = &entry
            && intent.clone().quantized()? != *intent
        {
            return Err(ReplayLineError::AngleOutOfRange);
        }
        Ok(entry)
    }
}

fn check_header(header: &ReplayHeader) -> Result<(), ReplayLineError> {
    if header.format != REPLAY_FORMAT {
        return Err(ReplayLineError::UnknownFormat(header.format));
    }
    match header.scenario.get("intents") {
        None => Ok(()),
        Some(serde_json::Value::Array(intents)) if intents.is_empty() => Ok(()),
        Some(_) => Err(ReplayLineError::ScenarioIntents),
    }
}

/// Zählt Zeilen und prüft, dass Ticks nie absteigen; gleich für beide
/// Richtungen.
#[derive(Debug, Default)]
struct Position {
    /// Nummer der letzten fertigen Zeile.
    line: u64,
    tick: SimTime,
}

impl Position {
    fn check_tick(&self, tick: SimTime) -> Result<(), ReplayLineError> {
        if tick < self.tick {
            return Err(ReplayLineError::TickDescends {
                previous: self.tick.ticks(),
                tick: tick.ticks(),
            });
        }
        Ok(())
    }

    /// Ordnet einen Fehler der Zeile zu, die gerade bearbeitet wird.
    fn error(&self, source: impl Into<ReplayLineError>) -> ReplayError {
        ReplayError::Line {
            line: self.line + 1,
            source: source.into(),
        }
    }
}

/// Schreibt ein Protokoll. Jeder Eintrag geht als ganze Zeile in einem
/// einzigen Aufruf an den Ausgabestrom; puffern muss der Aufrufer.
///
/// Nach einem abgelehnten Eintrag ([`ReplayError::Line`]) steht nichts davon
/// in der Ausgabe, und das Protokoll lässt sich fortsetzen. Nach
/// [`ReplayError::Io`] nicht: Die letzte Zeile kann halb geschrieben sein,
/// und jede weitere hinge sich daran an.
#[derive(Debug)]
pub struct ReplayWriter<W: Write> {
    out: W,
    at: Position,
}

impl<W: Write> ReplayWriter<W> {
    /// Beginnt ein Protokoll und schreibt den Kopf.
    pub fn new(out: W, header: &ReplayHeader) -> Result<Self, ReplayError> {
        let mut writer = Self {
            out,
            at: Position::default(),
        };
        check_header(header).map_err(|e| writer.at.error(e))?;
        writer.write_line(header)?;
        Ok(writer)
    }

    /// Protokolliert einen Intent mit den Werten, die `push_intent` daraus
    /// macht.
    pub fn intent(&mut self, tick: SimTime, intent: &Intent) -> Result<(), ReplayError> {
        let raw = RawLine::from_intent(tick, intent).map_err(|e| self.at.error(e))?;
        self.entry(&raw)
    }

    /// Protokolliert den Zustands-Hash bei `now == tick`, vor den Intents
    /// dieses Ticks.
    pub fn hash(&mut self, tick: SimTime, hash: u64) -> Result<(), ReplayError> {
        self.entry(&RawLine {
            tick,
            hash: Some(Hex64(hash)),
            ..RawLine::default()
        })
    }

    /// Leert die Puffer des Ausgabestroms. Danach übersteht alles bisher
    /// Geschriebene ein Ende des Programms.
    pub fn flush(&mut self) -> Result<(), ReplayError> {
        Ok(self.out.flush()?)
    }

    /// Leert die Puffer und gibt den Ausgabestrom zurück.
    pub fn finish(mut self) -> Result<W, ReplayError> {
        self.flush()?;
        Ok(self.out)
    }

    fn entry(&mut self, raw: &RawLine) -> Result<(), ReplayError> {
        self.at.check_tick(raw.tick).map_err(|e| self.at.error(e))?;
        self.write_line(raw)?;
        self.at.tick = raw.tick;
        Ok(())
    }

    fn write_line(&mut self, value: &impl Serialize) -> Result<(), ReplayError> {
        let mut line = serde_json::to_vec(value).map_err(|e| self.at.error(e))?;
        line.push(b'\n');
        self.out.write_all(&line)?;
        self.at.line += 1;
        Ok(())
    }
}

/// Liest ein Protokoll Zeile für Zeile. Nach dem ersten Fehler endet die
/// Folge.
#[derive(Debug)]
pub struct ReplayReader<R: BufRead> {
    input: R,
    at: Position,
    failed: bool,
}

impl<R: BufRead> ReplayReader<R> {
    /// Liest den Kopf und prüft seine Version.
    pub fn new(input: R) -> Result<(Self, ReplayHeader), ReplayError> {
        /// Nur die Version: Der Kopf eines anderen Formats darf andere Felder
        /// haben und soll trotzdem diesen Fehler melden.
        #[derive(Deserialize)]
        struct FormatOnly {
            format: u32,
        }

        let mut reader = Self {
            input,
            at: Position::default(),
            failed: false,
        };
        let Some(line) = reader.read_line()? else {
            return Err(reader.at.error(ReplayLineError::MissingHeader));
        };
        let FormatOnly { format } =
            serde_json::from_slice(&line).map_err(|e| reader.at.error(e))?;
        if format != REPLAY_FORMAT {
            return Err(reader.at.error(ReplayLineError::UnknownFormat(format)));
        }
        let header = serde_json::from_slice(&line).map_err(|e| reader.at.error(e))?;
        check_header(&header).map_err(|e| reader.at.error(e))?;
        reader.at.line += 1;
        Ok((reader, header))
    }

    /// Nächste Zeile ohne Umbruch; `None` am Dateiende.
    fn read_line(&mut self) -> Result<Option<Vec<u8>>, ReplayError> {
        let mut line = Vec::new();
        self.input.read_until(b'\n', &mut line)?;
        match line.pop() {
            None => Ok(None),
            Some(b'\n') => Ok(Some(line)),
            Some(_) => Err(self.at.error(ReplayLineError::Truncated)),
        }
    }

    fn next_line(&mut self) -> Result<Option<ReplayLine>, ReplayError> {
        let Some(line) = self.read_line()? else {
            return Ok(None);
        };
        let raw: RawLine = serde_json::from_slice(&line).map_err(|e| self.at.error(e))?;
        let tick = raw.tick;
        self.at.check_tick(tick).map_err(|e| self.at.error(e))?;
        let entry = raw.into_entry().map_err(|e| self.at.error(e))?;
        self.at.line += 1;
        self.at.tick = tick;
        Ok(Some(ReplayLine { tick, entry }))
    }
}

impl<R: BufRead> Iterator for ReplayReader<R> {
    type Item = Result<ReplayLine, ReplayError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        let line = self.next_line();
        self.failed = line.is_err();
        line.transpose()
    }
}

#[cfg(test)]
mod tests;
