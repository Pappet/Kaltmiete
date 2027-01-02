//! Intents: die einzige Schnittstelle, über die Spiel und Tools den
//! Simulationszustand verändern (Projektplan, „Datenfluss pro Tick“).
//!
//! Jeder Intent trägt einen Tick-Stempel und wird für Replays protokolliert.
//! Neue Varianten nur anhängen, nie umbenennen oder umsortieren – Replays und
//! Speicherstände referenzieren sie über ihren Namen.

use crate::geom::{MAX_COORD_MM, Vec3, cdeg_to_deg, deg_to_cdeg, mm_to_world, world_to_mm};
use crate::ids::{ItemId, ObjectId};
use crate::money::Money;
use crate::time::SimTime;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Zeitfaktor-Stufe. Die Tick-Länge ist fest; die Stufe bestimmt nur, wie
/// viele Ticks pro Echtsekunde gerechnet werden, und die LOD-Regeln.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum TimeScale {
    /// 1:15 – normales Spielen, einzige Stufe mit manueller Steuerung.
    #[default]
    X1,
    /// 1:75 – Beobachtermodus, Warten.
    X5,
    /// 1:300 – Warten, Autopilot, automatische Interaktionen.
    X20,
    /// 1:1800 – Schlafen, Pendelschicht.
    X120,
    /// Unbegrenzt – Szenario-Runner, Einschwingen.
    Headless,
}

impl TimeScale {
    /// Ticks pro Echtsekunde; `None` für headless (so viele wie möglich). 1× hat
    /// Peter vorerst gewählt, die übrigen Stufen sind Vielfache davon (Notiz 0038).
    pub const fn ticks_per_real_second(self) -> Option<u32> {
        match self {
            TimeScale::X1 => Some(30),
            TimeScale::X5 => Some(150),
            TimeScale::X20 => Some(600),
            TimeScale::X120 => Some(3_600),
            TimeScale::Headless => None,
        }
    }
}

/// Eingabe an die Simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Intent {
    /// Pose des Spielers aus dem First-Person-Controller (pro Tick).
    /// Spielerbewegung ist Eingabe; die Simulation rechnet sie nicht nach.
    /// `position` in Metern (Augenhöhe), `yaw` und `pitch` in Grad
    /// (`yaw` 0° = Blick entlang −Z, positiv nach links; `pitch` positiv nach oben).
    PlayerPose {
        position: Vec3,
        yaw: f32,
        pitch: f32,
    },
    /// Beobachter-Fokus für die LOD-Zuweisung (bei Wechsel der 16-m-Zelle).
    SetFocus { position: Vec3 },
    /// Der Spieler wählt eine Interaktion an einem Smart Object.
    ChooseInteraction {
        object: ObjectId,
        interaction: String,
    },
    /// Wechsel der Zeitfaktor-Stufe.
    SetTimeScale(TimeScale),
    /// Der Spieler bricht ab, was er gerade tut oder worauf er wartet. Ohne
    /// laufende Interaktion ohne Wirkung.
    AbortInteraction,
    /// Der Spieler ist mit einer aktiv ausgeführten Interaktion fertig.
    /// `quality` liegt in 0 bis 1, `elapsed` sind die gebrauchten Ticks; die
    /// Simulation hält beides in den Grenzen des Vertrags.
    CompleteInteraction { quality: f32, elapsed: u64 },
    /// Der Spieler hat sein Postfach bis einschließlich der Nachricht `up_to`
    /// gelesen. Geht auch nach einer Räumung.
    MarkMessagesRead { up_to: u64 },
    /// Der Spieler meldet den Mangel an `object` seinem Vermieter. Geht von
    /// überall, aber nur für seine Wohnung und je Mangel einmal.
    ReportDefect { object: ObjectId },
    /// Der Autopilot soll den Spieler steuern oder nicht mehr. Pose, Wahl, Abbruch
    /// und Abschluss schalten ihn ebenfalls aus.
    SetAutopilot(bool),
    /// Zeitraffer des Spielers beginnen (`Some`) oder beenden (`None`). Das Tempo selbst
    /// setzt [`Intent::SetTimeScale`]; hier geht es darum, wann er endet.
    SetLapse(Option<LapseGoal>),
    /// Der Spieler gibt den Rest einer aktiv ausgeführten Interaktion ab. Sie endet dann,
    /// wie sie ohne ihn geendet hätte.
    AutomateInteraction,
    /// Der Spieler stellt am Schalter das Licht in `place` (stabile Orts-ID) an oder aus
    /// (Notiz 0068).
    SwitchLamp { place: String, on: bool },
    /// Der Spieler öffnet oder schließt die Tür zwischen zwei Orten (stabile IDs). Er steht
    /// in `from`, das Blatt schwingt nach `to` (Notiz 0068).
    SetDoor {
        from: String,
        to: String,
        open: bool,
    },
    /// Der Spieler zahlt von Hand bis zu `amount` auf seinen Mietrückstand, auch aus dem
    /// Rest, den die Abbuchung in der Kasse lässt (Notiz 0070). Gezahlt wird höchstens der
    /// Rückstand und was da ist. Geht von überall.
    PayArrears { amount: Money },
    /// Der Spieler greift von Hand nach einem Gegenstand oder tut etwas mit einem, den er
    /// trägt (Notiz 0081).
    UseItem { item: ItemId, action: ItemAction },
    /// Der Spieler entscheidet, wer den Mangel an `object` in seinem eigenen Haus behebt
    /// (Notiz 0097). Geht von überall und darf sich ändern, bis der Handwerker zugeteilt ist.
    DecideRepair { object: ObjectId, by: RepairBy },
    /// Der Spieler zahlt die Rechnung mit der Nummer `bill`, die der Handwerker ihm geschrieben
    /// hat (Notiz 0097), so weit sein Geld reicht. Geht von überall.
    PayBill { bill: u32 },
    /// Der Spieler inseriert die freie Wohnung `unit` (`<viertel>/<wohnung>`) in seinem Haus
    /// oder zieht das Inserat zurück (Notiz 0098). Geht von überall.
    AdvertiseFlat { unit: String, on: bool },
    /// Der Spieler sagt dem Bewerber mit der Nummer `applicant` zu oder ab. Eine Zusage gilt,
    /// und die übrigen Bewerber um dieselbe Wohnung sind damit abgelehnt.
    AnswerApplicant { applicant: u32, accept: bool },
}

/// Wer einen Mangel im Haus des Spielers behebt ([`Intent::DecideRepair`]). Nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairBy {
    /// Der Handwerker, auf seine Rechnung.
    Craftsman,
    /// Er selbst, mit eigenem Werkzeug und Ersatzteil.
    Myself,
}

/// Was der Spieler mit einem Gegenstand tut ([`Intent::UseItem`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ItemAction {
    /// Aufheben: lose oder aus einem öffentlichen Behälter.
    PickUp,
    /// Hinlegen; er bleibt sein Eigentum. `position` in Metern, die Höhe zählt nicht,
    /// `yaw` in Grad wie bei der Pose. Wo nichts liegen kann, legt die Simulation ihn an
    /// den nächsten freien Punkt.
    PutDown { position: Vec3, yaw: f32 },
    /// Wegwerfen: hinlegen und das Eigentum aufgeben.
    Discard { position: Vec3, yaw: f32 },
    /// Von der Hand in die Tasche oder zurück.
    Stow,
    /// In einen Behälter legen.
    PutInto { container: ObjectId },
    /// Verbrauchen, zum Beispiel ein Getränk trinken.
    Consume,
}

impl ItemAction {
    fn quantized(self) -> Result<Self, IntentValueError> {
        Ok(match self {
            Self::PutDown { position, yaw } => Self::PutDown {
                position: quantized_position(position)?,
                yaw: quantized_yaw(yaw)?,
            },
            Self::Discard { position, yaw } => Self::Discard {
                position: quantized_position(position)?,
                yaw: quantized_yaw(yaw)?,
            },
            Self::PickUp | Self::Stow | Self::PutInto { .. } | Self::Consume => self,
        })
    }
}

/// Bis wann der Zeitraffer läuft, wenn vorher nichts geschieht. Schläft der Spieler, ist
/// das Ziel der Wecker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LapseGoal {
    /// `None`: bis etwas geschieht.
    pub until: Option<SimTime>,
}

/// Größte Neigung des Blicks in Hundertstelgrad, wie bei der Kamera.
const MAX_PITCH_CDEG: i32 = 8_900;

/// Eine volle Drehung in Hundertstelgrad.
const TURN_CDEG: f64 = 36_000.0;

/// Ein Intent trägt eine Zahl, mit der die Simulation nicht rechnen kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum IntentValueError {
    #[error("Position oder Winkel ist keine endliche Zahl")]
    NotFinite,
    #[error("Position liegt mehr als 8191,999 m vom Ursprung entfernt")]
    OutOfRange,
}

impl Intent {
    /// Der Intent mit gerundeten Werten: Positionen auf ganze Millimeter, Yaw
    /// auf 0,01° in `[−180°, 180°)`, Pitch auf 0,01° in `[−89°, 89°]`.
    ///
    /// Die einzige Rundungsstelle für Posen und Fokus. Simulation und
    /// Protokoll nutzen dieselbe, deshalb liefert ein Replay bitgleiche Werte.
    /// Alles läuft über ganze Zahlen; so entsteht auch kein −0,0, das der
    /// Zustands-Hash von 0,0 unterscheiden würde. Zweimal anwenden ändert
    /// nichts.
    pub fn quantized(self) -> Result<Intent, IntentValueError> {
        Ok(match self {
            Intent::PlayerPose {
                position,
                yaw,
                pitch,
            } => Intent::PlayerPose {
                position: quantized_position(position)?,
                yaw: quantized_yaw(yaw)?,
                pitch: quantized_pitch(pitch)?,
            },
            Intent::SetFocus { position } => Intent::SetFocus {
                position: quantized_position(position)?,
            },
            Intent::ChooseInteraction { .. }
            | Intent::SetTimeScale(_)
            | Intent::AbortInteraction
            | Intent::MarkMessagesRead { .. }
            | Intent::ReportDefect { .. }
            | Intent::SetLapse(_)
            | Intent::SetAutopilot(_)
            | Intent::AutomateInteraction
            | Intent::SwitchLamp { .. }
            | Intent::SetDoor { .. }
            | Intent::PayArrears { .. }
            | Intent::DecideRepair { .. }
            | Intent::PayBill { .. }
            | Intent::AdvertiseFlat { .. }
            | Intent::AnswerApplicant { .. } => self,
            Intent::CompleteInteraction { quality, elapsed } => Intent::CompleteInteraction {
                quality: f32::from(quality_permille(quality)?) / 1000.0,
                elapsed,
            },
            Intent::UseItem { item, action } => Intent::UseItem {
                item,
                action: action.quantized()?,
            },
        })
    }
}

/// Qualität in ganzen Promille, auf 0 bis 1000 geklemmt.
pub fn quality_permille(quality: f32) -> Result<u16, IntentValueError> {
    if !quality.is_finite() {
        return Err(IntentValueError::NotFinite);
    }
    Ok((quality.clamp(0.0, 1.0) * 1000.0).round() as u16)
}

fn quantized_position(p: Vec3) -> Result<Vec3, IntentValueError> {
    if ![p.x, p.y, p.z].into_iter().all(f32::is_finite) {
        return Err(IntentValueError::NotFinite);
    }
    // `world_to_mm` schneidet zu große Werte ab; auch der abgeschnittene Wert
    // liegt außerhalb der Grenze.
    let mm = world_to_mm(p);
    if mm.iter().any(|c| c.unsigned_abs() > MAX_COORD_MM as u32) {
        return Err(IntentValueError::OutOfRange);
    }
    Ok(mm_to_world(mm))
}

/// Erst runden, dann falten: 179,996° wird zu 180° und damit zu −180°.
fn quantized_yaw(deg: f32) -> Result<f32, IntentValueError> {
    if !deg.is_finite() {
        return Err(IntentValueError::NotFinite);
    }
    // In `f64` falten: Ein sehr großer Winkel passt nicht in eine Ganzzahl.
    let cdeg = (f64::from(deg) * 100.0).round().rem_euclid(TURN_CDEG) as i32;
    let half = TURN_CDEG as i32 / 2;
    Ok(cdeg_to_deg(if cdeg >= half {
        cdeg - 2 * half
    } else {
        cdeg
    }))
}

fn quantized_pitch(deg: f32) -> Result<f32, IntentValueError> {
    if !deg.is_finite() {
        return Err(IntentValueError::NotFinite);
    }
    Ok(cdeg_to_deg(
        deg_to_cdeg(deg).clamp(-MAX_PITCH_CDEG, MAX_PITCH_CDEG),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pose am Ursprung mit diesen Winkeln, gerundet, als `f32`-Bits.
    fn angles(yaw: f32, pitch: f32) -> [u32; 2] {
        let pose = Intent::PlayerPose {
            position: Vec3::ZERO,
            yaw,
            pitch,
        };
        let Ok(Intent::PlayerPose { yaw, pitch, .. }) = pose.quantized() else {
            panic!("{yaw}° / {pitch}° abgelehnt");
        };
        [yaw.to_bits(), pitch.to_bits()]
    }

    fn focus(x: f32, y: f32, z: f32) -> Intent {
        Intent::SetFocus {
            position: Vec3::new(x, y, z),
        }
    }

    #[test]
    fn yaw_is_rounded_then_wrapped() {
        for (raw, want) in [
            (0.0, 0.0),
            (-0.0, 0.0),
            (-0.001, 0.0),
            (12.5, 12.5),
            (90.0, 90.0),
            (179.99, 179.99),
            (179.996, -180.0),
            (180.0, -180.0),
            (-180.0, -180.0),
            (-180.004, -180.0),
            (-180.01, 179.99),
            (270.0, -90.0),
            (359.996, 0.0),
            (360.0, 0.0),
            (725.25, 5.25),
            // Als `f32` genau 999 999 995 904°; in Hundertstelgrad zu groß für
            // eine 32-Bit-Zahl.
            (1.0e12, 144.0),
            (-1.0e12, -144.0),
        ] {
            assert_eq!(angles(raw, 0.0)[0], f32::to_bits(want), "Yaw {raw}°");
        }
        for raw in [f32::MAX, f32::MIN] {
            let yaw = f32::from_bits(angles(raw, 0.0)[0]);
            assert!((-180.0..180.0).contains(&yaw), "Yaw {raw}° → {yaw}°");
        }
    }

    #[test]
    fn pitch_is_rounded_and_clamped() {
        for (raw, want) in [
            (-0.001, 0.0),
            (-0.0, 0.0),
            (-5.0, -5.0),
            (12.345, 12.35),
            (88.996, 89.0),
            (90.0, 89.0),
            (-1.0e30, -89.0),
        ] {
            assert_eq!(angles(0.0, raw)[1], f32::to_bits(want), "Pitch {raw}°");
        }
    }

    #[test]
    fn positions_are_rounded_to_millimeters() {
        let Ok(Intent::SetFocus { position }) = focus(1.234_56, -0.000_4, -8191.999).quantized()
        else {
            panic!("Fokus abgelehnt");
        };
        assert_eq!(
            [position.x, position.y, position.z].map(f32::to_bits),
            [1.235, 0.0, -8191.999].map(f32::to_bits)
        );
    }

    #[test]
    fn unusable_values_are_rejected() {
        let pose = |yaw, pitch| Intent::PlayerPose {
            position: Vec3::ZERO,
            yaw,
            pitch,
        };
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for intent in [
                focus(bad, 0.0, 0.0),
                focus(0.0, bad, 0.0),
                focus(0.0, 0.0, bad),
                pose(bad, 0.0),
                pose(0.0, bad),
            ] {
                assert_eq!(
                    intent.clone().quantized(),
                    Err(IntentValueError::NotFinite),
                    "{intent:?}"
                );
            }
        }
        for far in [8192.0, -8192.0, 9_000.0, f32::MAX, f32::MIN] {
            assert_eq!(
                focus(0.0, 0.0, far).quantized(),
                Err(IntentValueError::OutOfRange),
                "{far} m"
            );
        }
    }

    #[test]
    fn intents_without_coordinates_stay_unchanged() {
        for intent in [
            Intent::SetTimeScale(TimeScale::X20),
            Intent::AbortInteraction,
            Intent::AutomateInteraction,
            Intent::SetAutopilot(true),
            Intent::SetAutopilot(false),
            Intent::MarkMessagesRead { up_to: u64::MAX },
            Intent::ReportDefect {
                object: ObjectId(17),
            },
            Intent::DecideRepair {
                object: ObjectId(17),
                by: RepairBy::Myself,
            },
            Intent::SetLapse(None),
            Intent::SwitchLamp {
                place: "a_cellar".into(),
                on: true,
            },
            Intent::SetDoor {
                from: "a_stairs_0".into(),
                to: "a_flat_2_room".into(),
                open: true,
            },
            Intent::SetLapse(Some(LapseGoal {
                until: Some(SimTime(u64::MAX)),
            })),
            Intent::PayArrears {
                amount: Money(i64::MIN),
            },
            Intent::AdvertiseFlat {
                unit: "mini/c_flat_3".into(),
                on: true,
            },
            Intent::AnswerApplicant {
                applicant: u32::MAX,
                accept: false,
            },
            Intent::ChooseInteraction {
                object: ObjectId(17),
                interaction: "sit".into(),
            },
        ] {
            assert_eq!(intent.clone().quantized(), Ok(intent));
        }
    }

    /// Ablagepose wie jede Pose gerundet, zweimal ändert nichts; der Rest bleibt.
    #[test]
    fn drop_pose_is_rounded() {
        let item = ItemId(7);
        let at = |x, yaw| {
            let position = Vec3::new(x, 0.000_4, 2.0);
            [
                ItemAction::PutDown { position, yaw },
                ItemAction::Discard { position, yaw },
            ]
        };
        for (raw, want) in at(1.234_56, 270.0).into_iter().zip(at(1.235, -90.0)) {
            let use_item = |action| Intent::UseItem { item, action };
            let once = use_item(raw).quantized().unwrap();
            assert_eq!(once, use_item(want).quantized().unwrap());
            assert_eq!(once.clone().quantized(), Ok(once));
        }
        for bad in at(f32::NAN, 0.0).into_iter().chain(at(0.0, f32::NAN)) {
            let intent = Intent::UseItem { item, action: bad };
            assert_eq!(intent.quantized(), Err(IntentValueError::NotFinite));
        }
        for action in [
            ItemAction::PickUp,
            ItemAction::Stow,
            ItemAction::Consume,
            ItemAction::PutInto {
                container: ObjectId(1),
            },
        ] {
            let intent = Intent::UseItem { item, action };
            assert_eq!(intent.clone().quantized(), Ok(intent));
        }
    }

    /// Qualität auf 0 bis 1 geklemmt und auf Promille gerundet, zweimal ändert
    /// nichts.
    #[test]
    fn quality_is_clamped_and_rounded() {
        for (raw, want) in [(-1.0, 0), (0.0, 0), (0.123_4, 123), (0.7, 700), (3.0, 1000)] {
            let intent = Intent::CompleteInteraction {
                quality: raw,
                elapsed: 5,
            };
            let once = intent.quantized().unwrap();
            let Intent::CompleteInteraction { quality, elapsed } = once else {
                panic!("{once:?}");
            };
            assert_eq!((quality_permille(quality), elapsed), (Ok(want), 5));
            assert_eq!(once.clone().quantized(), Ok(once));
        }
        for bad in [f32::NAN, f32::INFINITY] {
            assert_eq!(quality_permille(bad), Err(IntentValueError::NotFinite));
        }
    }

    #[test]
    fn x1_runs_30_ticks_per_second() {
        // 1:15 bei 0,5 Spielsekunden pro Tick: 15 / 0,5 = 30. Der Name jeder
        // anderen Stufe nennt ihr Vielfaches.
        assert_eq!(TimeScale::X1.ticks_per_real_second(), Some(30));
        for (scale, times) in [
            (TimeScale::X5, 5),
            (TimeScale::X20, 20),
            (TimeScale::X120, 120),
        ] {
            assert_eq!(scale.ticks_per_real_second(), Some(30 * times), "{scale:?}");
        }
        assert_eq!(TimeScale::Headless.ticks_per_real_second(), None);
    }
}
