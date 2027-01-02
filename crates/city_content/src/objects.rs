//! Schemas für Smart Objects, Slots und Ein-Schritt-Interaktionen
//! (Projektplan, Kapitel „Smart Objects und Interaktionsvertrag“).

use crate::items::ContainerDef;
use city_core::SimTime;
use city_core::rules::{Condition, Effect};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Wert eines dynamischen Zustandsfelds an einem Smart Object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StateValue {
    Bool(bool),
    Int(i64),
    Float(f32),
    Text(String),
}

/// Verschleißprofil eines Objekttyps (wird ab M2 ausgewertet).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WearProfile {
    #[serde(default)]
    pub per_use: f32,
    #[serde(default)]
    pub per_day: f32,
    #[serde(default)]
    pub failure_below: u8,
    #[serde(default)]
    pub failure_scale: f32,
}

/// Körperhaltung eines Akteurs an einem Slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotPose {
    #[default]
    Stand,
    Sit,
    Lie,
    Kneel,
}

/// Rollen-Bindung eines Slots (Personal, Kunde, beliebig).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SlotBinding {
    #[default]
    Any,
    Staff,
    Customer,
}

/// Konkreter Nutzungsplatz mit Position und Blickrichtung relativ zum Objekt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub id: String,
    #[serde(default)]
    pub offset: (f32, f32, f32),
    /// Blickrichtung in Grad.
    #[serde(default)]
    pub facing: f32,
    #[serde(default)]
    pub pose: SlotPose,
    #[serde(default)]
    pub binding: SlotBinding,
}

/// Standardhöhe einer Grundfläche ohne Angabe (Meter).
pub const DEFAULT_FOOTPRINT_HEIGHT_METERS: f32 = 1.0;
/// Untere Grenze für Breite und Tiefe einer Grundfläche (mm, **größer als**
/// dieser Wert; Peter, 2026-12-22, Issue #140): die Rasterzelle der Navigation.
/// Eine Seite von genau 0,1 m kann zwischen zwei Zellmitten liegen, das Möbel
/// verschwände dann aus dem Nav-Raster (Notiz 0036).
pub const MIN_FOOTPRINT_SIDE_MM: i32 = 100;
/// Größte Breite bzw. Tiefe einer Grundfläche (Meter, Ladeprüfung).
pub const MAX_FOOTPRINT_SIDE_METERS: f32 = 10.0;
/// Größte Höhe einer Grundfläche: die lichte Raumhöhe der Graubox (Meter).
pub const MAX_FOOTPRINT_HEIGHT_METERS: f32 = 2.8;

/// Grundfläche und Höhe eines Objekts in Metern (Notiz 0035). Die Breite
/// liegt entlang Objekt-x, die Tiefe entlang Objekt-z (Vorderseite +Z), die
/// Mitte im Objektursprung, sofern `offset` nichts anderes sagt.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Footprint {
    pub width: f32,
    pub depth: f32,
    #[serde(default = "default_footprint_height")]
    pub height: f32,
    /// Versatz `(x, z)` der Mitte gegen den Objektursprung (Issue #141), für
    /// Modelle, die nicht mittig im Ursprung sitzen. Er dreht mit dem Objekt.
    /// Pose und Slots bleiben am Ursprung, dort sitzt auch das Modell.
    #[serde(default)]
    pub offset: (f32, f32),
}

fn default_footprint_height() -> f32 {
    DEFAULT_FOOTPRINT_HEIGHT_METERS
}

impl Footprint {
    /// Ladeprüfung (`Rule::Schema`): alle Maße endlich und positiv, Breite
    /// und Tiefe größer als [`MIN_FOOTPRINT_SIDE_MM`] (auf mm gerundet, wie die
    /// Geometrie rechnet) und höchstens [`MAX_FOOTPRINT_SIDE_METERS`], Höhe höchstens
    /// [`MAX_FOOTPRINT_HEIGHT_METERS`]. Der Versatz ist endlich und je Achse
    /// kleiner als die halbe Seite: Der Ursprung liegt echt in der Grundfläche.
    pub fn check(&self) -> Result<(), String> {
        let ok = |v: f32, max: f32| v.is_finite() && v > 0.0 && v <= max;
        let side = |v: f32| {
            ok(v, MAX_FOOTPRINT_SIDE_METERS)
                && (f64::from(v) * 1000.0).round() > f64::from(MIN_FOOTPRINT_SIDE_MM)
        };
        if side(self.width) && side(self.depth) && ok(self.height, MAX_FOOTPRINT_HEIGHT_METERS) {
            self.check_offset()
        } else {
            Err(format!(
                "ungültige Grundfläche {} × {} × {} m (erwartet Breite und Tiefe \
                 > {} m und ≤ {MAX_FOOTPRINT_SIDE_METERS} m, Höhe > 0 und \
                 ≤ {MAX_FOOTPRINT_HEIGHT_METERS} m)",
                self.width,
                self.depth,
                self.height,
                f64::from(MIN_FOOTPRINT_SIDE_MM) / 1000.0
            ))
        }
    }

    /// Technische Schranke: Auf welcher Seite der Zugang eines Slots liegt und
    /// ob er auf dem Objekt liegt, entscheidet `city_graybox` am Ursprung.
    /// Gerechnet in ganzen mm mit abgerundeter Hälfte wie dort, sonst läge der
    /// Ursprung bei ungerader Seite auf der Kante oder daneben.
    fn check_offset(&self) -> Result<(), String> {
        let mm = |v: f32| (f64::from(v) * 1000.0).round();
        let ok = |v: f32, side: f32| v.is_finite() && mm(v).abs() < (mm(side) / 2.0).floor();
        let (x, z) = self.offset;
        if ok(x, self.width) && ok(z, self.depth) {
            Ok(())
        } else {
            Err(format!(
                "ungültiger Versatz ({x} | {z}) m der Grundfläche {} × {} m (endlich, je Achse \
                 kleiner als die halbe Seite, in ganzen mm)",
                self.width, self.depth
            ))
        }
    }
}

/// Definition eines Smart-Object-Typs in `content/objects.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectType {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub model: String,
    /// Eigenschaften des Objekts als Tags, z. B. `sleep_place` oder `water`.
    /// Der Validator prüft damit die Pflichtobjekte jeder Wohnung (Regel 4,
    /// Liste in `validation.ron`).
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub state: BTreeMap<String, StateValue>,
    #[serde(default)]
    pub wear: WearProfile,
    #[serde(default)]
    pub slots: Vec<Slot>,
    #[serde(default)]
    pub interactions: Vec<String>,
    #[serde(default)]
    pub price: u32,
    /// Grundfläche (Notiz 0035); `None`: Punktobjekt ohne Kollision und
    /// ohne Quader (Außenwelt, Warteschlange).
    #[serde(default)]
    pub footprint: Option<Footprint>,
    /// Behälter für einzelne Gegenstände (Issue #79), z. B. ein Mülleimer.
    /// Auslagen und Kühlschrank sind keine.
    #[serde(default)]
    pub container: Option<ContainerDef>,
}

impl ObjectType {
    /// Sucht einen Slot anhand seiner ID.
    pub fn slot(&self, slot_id: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == slot_id)
    }
}

/// Dauer in Spielzeit (Konvention aus `CLAUDE.md`: Content-Dauern immer in Spielzeit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameDuration {
    Seconds(u64),
    Minutes(u64),
    Hours(u64),
}

impl GameDuration {
    pub const fn to_ticks(self) -> u64 {
        match self {
            GameDuration::Seconds(s) => s * SimTime::TICKS_PER_SECOND,
            GameDuration::Minutes(m) => m * SimTime::TICKS_PER_MINUTE,
            GameDuration::Hours(h) => h * SimTime::TICKS_PER_HOUR,
        }
    }
}

/// Dauerspezifikation einer Interaktion in Spielzeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DurationSpec {
    Range(GameDuration, GameDuration),
    Fixed(GameDuration),
}

impl DurationSpec {
    pub const fn min_ticks(self) -> u64 {
        match self {
            DurationSpec::Range(min, _) => min.to_ticks(),
            DurationSpec::Fixed(d) => d.to_ticks(),
        }
    }

    pub const fn max_ticks(self) -> u64 {
        match self {
            DurationSpec::Range(_, max) => max.to_ticks(),
            DurationSpec::Fixed(d) => d.to_ticks(),
        }
    }
}

/// Erlaubte Ausführungsmodi einer Interaktion (Vertrag gleich, Ausführung asymmetrisch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionMode {
    Npc,
    PlayerActive,
    PlayerAuto,
}

/// Unterbrechbarkeit einer laufenden Interaktion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interruptibility {
    Never,
    Always,
    Priority(u8),
}

/// Zuordnung eines Akteurs zu einem Slot und einer Animation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub slot: String,
    /// Ausweich-Slots: Ist `slot` nicht frei, nimmt der Akteur den ersten freien
    /// davon. Nur bei Interaktionen mit einem Akteur und mit derselben Bindung
    /// wie `slot`. Gilt für Task-Schritte an einem Ort und für den Start; ein
    /// am Objekt gebundener Schritt zielt immer auf `slot`.
    #[serde(default)]
    pub or_slots: Vec<String>,
    #[serde(default)]
    pub animation: String,
}

impl Actor {
    /// Alle Slots, die der Akteur nehmen darf, der bevorzugte zuerst.
    pub fn slots(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.slot)
            .chain(&self.or_slots)
            .map(String::as_str)
    }
}

/// Vertrag einer Ein-Schritt-Interaktion in `content/interactions.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interaction {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub actors: Vec<Actor>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    pub duration: DurationSpec,
    #[serde(default = "default_modes")]
    pub modes: Vec<ExecutionMode>,
    #[serde(default = "default_interruptible")]
    pub interruptible: Interruptibility,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub advertises: BTreeMap<String, i32>,
    /// Bei NPCs endet die Interaktion spätestens zur Weckzeit vor dem nächsten
    /// harten Arbeitsblock (Wegzeit und Morgenpuffer abgezogen), auch wenn die
    /// gezogene Dauer länger wäre (Notiz 0012). Beginnt sie in der
    /// Schlafenszeit, endet sie spätestens an deren Ende (Notiz 0014). Für
    /// Schlaf.
    #[serde(default)]
    pub ends_before_work: bool,
    /// Weckreiz (Notiz 0016): Bei NPCs endet die Interaktion spätestens, wenn
    /// eines dieser Bedürfnisse unter den angegebenen Wert fiele. Für Schlaf,
    /// der sich sonst nicht unterbrechen lässt.
    #[serde(default)]
    pub wake_below: BTreeMap<String, f32>,
    /// Weckreiz nur für den Spieler im Autopilot (Notiz 0107): Er wacht auf,
    /// wenn das Bedürfnis nach einer Stunde oder später unter den Wert fällt.
    /// Wer sich schon darunter hinlegt, schläft durch.
    #[serde(default)]
    pub autopilot_wakes_below: BTreeMap<String, f32>,
    /// Zusätzliche Dauer je Gegenstand, den die Interaktion bewegt (Issue #79);
    /// nur mit `ReturnDeposit` und `CollectDeposit`.
    #[serde(default)]
    pub per_item: Option<GameDuration>,
}

fn default_modes() -> Vec<ExecutionMode> {
    vec![ExecutionMode::Npc, ExecutionMode::PlayerAuto]
}

fn default_interruptible() -> Interruptibility {
    Interruptibility::Priority(50)
}

/// Inhalt von `content/objects.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectsFile {
    pub objects: Vec<ObjectType>,
}

/// Inhalt von `content/interactions.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InteractionsFile {
    pub interactions: Vec<Interaction>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Das Beispiel aus dem Projektplan („Beispiel-Definition in RON“) muss
    /// unverändert durch die Schemas geparst werden können.
    #[test]
    fn parses_projektplan_ron_example() {
        let object_ron = r#"
ObjectType(
    id: "radiator_old",
    model: "props/heating/radiator_old.glb",
    state: { "on": Bool(true), "target_temp": Float(21.0) },
    wear: WearProfile(per_use: 0.0, per_day: 0.6, failure_below: 40, failure_scale: 400.0),
    slots: [ Slot(id: "work", offset: (0.0, 0.0, 0.6), facing: 180.0, pose: Kneel, binding: Any) ],
    interactions: ["heating.adjust", "heating.bleed", "repair.radiator"],
    price: 180,
)
"#;
        let obj: ObjectType = ron::from_str(object_ron).expect("ObjectType muss parsen");
        assert_eq!(obj.id, "radiator_old");
        assert_eq!(obj.price, 180);
        assert_eq!(obj.slots.len(), 1);
        assert_eq!(obj.slots[0].pose, SlotPose::Kneel);

        let interaction_ron = r#"
Interaction(
    id: "repair.radiator",
    actors: [ Actor(slot: "work", animation: "repair_kneel") ],
    conditions: [ ObjectFlag("broken"), InventoryHasTag("toolbox"), InventoryHasTag("part_valve"), MayModify ],
    duration: Range(Minutes(20), Minutes(60)),
    modes: [Npc, PlayerActive, PlayerAuto],
    interruptible: Priority(50),
    effects: [
        ConsumeTag("part_valve"),
        SetFlag("broken", false),
        SetCondition(min: 55, max: 95, by_quality: true),
        ChangeNeed("energy", -8),
    ],
    advertises: { "duty": 30 },
)
"#;
        let interaction: Interaction =
            ron::from_str(interaction_ron).expect("Interaction muss parsen");
        assert_eq!(interaction.id, "repair.radiator");
        assert_eq!(
            interaction.duration.min_ticks(),
            20 * SimTime::TICKS_PER_MINUTE
        );
        assert_eq!(
            interaction.duration.max_ticks(),
            60 * SimTime::TICKS_PER_MINUTE
        );
        assert_eq!(interaction.advertises.get("duty"), Some(&30));
    }
}
