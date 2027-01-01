//! Orts-Hierarchie (Viertel, Gebäude, Einheiten, Räume, Außenzonen, Außenwelt)
//! als RON-Schema inklusive Validierung und Aufbau des [`PlaceGraph`].
//!
//! Die Raum-Rechtecke im Rastermaß 0,5 m dienen gleichzeitig als Geometriequelle
//! für den Graubox-Generator in M3 (Entscheidung 0005).

use crate::balance::{MAX_WEEKLY_RENT, check_heat_loss};
use crate::registry::ContentError;
use crate::validator::{Issues, Rule, district_scope};
use city_core::{Money, PlaceId, SimTime, Weekday};
use city_nav::{
    CostSearch, EdgeKind, PlaceEdge, PlaceGraph, Route, stairs_cost_ticks, stairs_path_meters,
    tram_cost_ticks, walk_cost_ticks,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// Kantenlänge einer Rasterzelle im Grundriss (in Metern).
pub const GRID_CELL_METERS: f64 = 0.5;

/// Maximale erlaubte Grundriss-Koordinate in Rasterzellen (±10 km bei 0,5 m/Zelle).
pub const MAX_GRID_COORD: i32 = 20_000;

/// Maximale erlaubte Rechteck-Ausdehnung in Rasterzellen (10 km).
pub const MAX_GRID_EXTENT: u32 = 20_000;

/// Maximale erlaubte Portal-Koordinate in Metern (±10 km).
pub const MAX_PORTAL_COORD_METERS: f32 = 10_000.0;

/// Rechteck im Grundriss-Raster (Einheit: 0,5 m).
///
/// Ganzzahlige Koordinaten ermöglichen eine exakte Überlappungsprüfung ohne
/// Fließkomma-Ungenauigkeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GridRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl GridRect {
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// Mittelpunkt des Rechtecks in Metern.
    pub fn center_meters(&self) -> (f64, f64) {
        let cx = (f64::from(self.x) + f64::from(self.w) * 0.5) * GRID_CELL_METERS;
        let cy = (f64::from(self.y) + f64::from(self.h) * 0.5) * GRID_CELL_METERS;
        (cx, cy)
    }

    /// Prüft echte Flächenüberlappung; gemeinsame Kanten zählen nicht als Überlappung.
    pub fn overlaps(&self, other: &Self) -> bool {
        let a_x0 = i64::from(self.x);
        let a_x1 = a_x0 + i64::from(self.w);
        let a_y0 = i64::from(self.y);
        let a_y1 = a_y0 + i64::from(self.h);

        let b_x0 = i64::from(other.x);
        let b_x1 = b_x0 + i64::from(other.w);
        let b_y0 = i64::from(other.y);
        let b_y1 = b_y0 + i64::from(other.h);

        a_x0 < b_x1 && b_x0 < a_x1 && a_y0 < b_y1 && b_y0 < a_y1
    }
}

/// Zugangsregel eines Raums oder Orts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessRule {
    /// Frei zugänglich (sofern innerhalb eventueller Öffnungszeiten).
    #[default]
    Public,
    /// Nur Personal der zugehörigen Einheit, des Gebäudes oder des Orts selbst.
    StaffOnly,
    /// Nur Mitglieder des Haushalts dieser Einheit bzw. des Orts selbst.
    HouseholdOnly,
    /// Verschlossen; nur mit expliziter Freigabe (z. B. Schlüssel) betretbar.
    Locked,
    /// Nur für Wohnungslose und Personal, z. B. die Notunterkunft
    /// (Randfall-Regel 3, Notiz 0017). Wohnungslos ist, wer keinem Haushalt
    /// angehört ([`AccessContext::is_homeless`]). Öffnungszeiten gelten wie
    /// bei `Public`.
    HomelessOnly,
    /// Notunterkunft (Issue #52, Randfall-Regel 3): Agenten ohne Wohnung,
    /// Personal und Mitglieder eines Haushalts, dessen Wohnung ein Bedürfnis
    /// gerade nicht erfüllt (Bett, Bad kaputt oder zu wenige). `stay`: Mangel,
    /// der Aufenthalt und Aktivitäten erlaubt; `pass`: Mangel, der nur den
    /// Durchgang erlaubt (etwa durch den Schlafsaal ins Notbad). Öffnungszeiten
    /// gelten wie bei `Public`.
    HomelessOrLacking {
        stay: Vec<HomeNeed>,
        #[serde(default)]
        pass: Vec<HomeNeed>,
    },
}

/// Ein Bedürfnis an die eigene Wohnung für [`AccessRule::HomelessOrLacking`]
/// (Issue #52). Der Tag ist ein Objekt-Tag aus `objects.ron`; im Code ist
/// keiner fest verdrahtet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeNeed {
    /// Objekt-Tag, z. B. `"sleep_place"`, `"toilet"`, `"shower"`.
    pub tag: String,
    /// `true`: je Mitglied ein funktionierendes Objekt nötig (Betten);
    /// `false`: eines genügt.
    #[serde(default)]
    pub per_member: bool,
}

/// Öffnungszeiten eines Orts in Spielminuten seit Mitternacht.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningHours {
    /// Wochentage, an denen geöffnet ist; leer bedeutet jeden Tag.
    #[serde(default)]
    pub days: Vec<Weekday>,
    /// Öffnungszeit in Minuten seit Mitternacht (0..1440), z. B. 420 für 07:00.
    pub open_minute: u16,
    /// Schließzeit in Minuten seit Mitternacht (1..=1440), z. B. 1140 für 19:00.
    pub close_minute: u16,
}

impl OpeningHours {
    /// Prüft, ob der Ort zum Zeitpunkt `time` geöffnet ist.
    ///
    /// Bei Öffnungszeiten über Mitternacht (`open_minute > close_minute`) gehört
    /// der Abschnitt nach Mitternacht (`minute < close_minute`) zum Vortag.
    pub fn is_open(&self, time: SimTime) -> bool {
        let minute = (time.hour() * 60 + time.minute()) as u16;
        let matches_day = |wd: Weekday| self.days.is_empty() || self.days.contains(&wd);

        if self.open_minute < self.close_minute {
            matches_day(time.weekday()) && minute >= self.open_minute && minute < self.close_minute
        } else if minute >= self.open_minute {
            matches_day(time.weekday())
        } else if minute < self.close_minute {
            matches_day(previous_weekday(time.weekday()))
        } else {
            false
        }
    }

    fn validate(&self, owner_id: &str) -> Result<(), ContentError> {
        if self.open_minute >= 1440 || self.close_minute > 1440 {
            return Err(ContentError::Invalid {
                id: owner_id.to_owned(),
                reason: format!(
                    "Öffnungszeiten außerhalb 0..=1440 Minuten ({}..{})",
                    self.open_minute, self.close_minute
                ),
            });
        }
        if self.open_minute == self.close_minute {
            return Err(ContentError::Invalid {
                id: owner_id.to_owned(),
                reason: "Öffnungs- und Schließzeit dürfen nicht identisch sein".into(),
            });
        }
        Ok(())
    }
}

const fn previous_weekday(weekday: Weekday) -> Weekday {
    match weekday {
        Weekday::Monday => Weekday::Sunday,
        Weekday::Tuesday => Weekday::Monday,
        Weekday::Wednesday => Weekday::Tuesday,
        Weekday::Thursday => Weekday::Wednesday,
        Weekday::Friday => Weekday::Thursday,
        Weekday::Saturday => Weekday::Friday,
        Weekday::Sunday => Weekday::Saturday,
    }
}

/// Art einer Nutzungseinheit innerhalb eines Gebäudes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitKind {
    Apartment,
    Shop,
    Common,
    Staff,
}

/// Art einer Außenzone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutdoorZoneKind {
    Sidewalk,
    Street,
    Courtyard,
}

/// Art einer Verbindung zwischen zwei Orten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortalKind {
    Door {
        #[serde(default)]
        lockable: bool,
    },
    Stairs,
    Passage,
    Sidewalk,
    Tram {
        minutes: u32,
    },
}

impl PortalKind {
    pub const fn edge_kind(self) -> EdgeKind {
        match self {
            PortalKind::Door { .. } => EdgeKind::Door,
            PortalKind::Stairs => EdgeKind::Stairs,
            PortalKind::Passage => EdgeKind::Passage,
            PortalKind::Sidewalk => EdgeKind::Sidewalk,
            PortalKind::Tram { .. } => EdgeKind::Tram,
        }
    }
}

/// Definition eines Viertels in RON (`content/districts/*.ron`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DistrictDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub buildings: Vec<BuildingDef>,
    #[serde(default)]
    pub outdoor: Vec<OutdoorZoneDef>,
    #[serde(default)]
    pub outside_world: Vec<AbstractPlaceDef>,
    #[serde(default)]
    pub portals: Vec<PortalDef>,
}

impl DistrictDef {
    /// Erste Wohnung des Spielers (`occupancy: Player`) mit ihrem Gebäude.
    pub fn player_unit(&self) -> Option<(&BuildingDef, &UnitDef)> {
        self.buildings
            .iter()
            .flat_map(|b| b.units.iter().map(move |u| (b, u)))
            .find(|(_, u)| u.occupancy == Some(Occupancy::Player))
    }
}

/// Definition eines Gebäudes innerhalb eines Viertels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default = "default_floors")]
    pub floors: u8,
    /// Wärmeverlust der Räume ohne laufende Heizung: Anteil der Differenz zur
    /// Außentemperatur pro Spielstunde (Raumklima 2.7, Notiz 0023). `None`
    /// heißt Standardwert aus `balance.ron`; ein Raum kann ihn überschreiben.
    #[serde(default)]
    pub heat_loss_per_hour: Option<f32>,
    #[serde(default)]
    pub units: Vec<UnitDef>,
}

fn default_floors() -> u8 {
    1
}

/// Definition einer Nutzungseinheit (Wohnung, Laden, Gemeinschafts- oder Personalbereich).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnitDef {
    pub id: String,
    pub kind: UnitKind,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub rooms: Vec<RoomDef>,
    /// Belegung einer Wohnung als Vorgabe für die Bewohner-Generierung (1.10).
    /// Nur bei [`UnitKind::Apartment`] erlaubt.
    #[serde(default)]
    pub occupancy: Option<Occupancy>,
    /// Betriebstyp aus `businesses.ron` (Issue #51). Nur bei
    /// [`UnitKind::Shop`] erlaubt; ohne Verweis ist ein Laden kein Betrieb
    /// (keine Kundenfenster, kein Bestand), z. B. das Maklerbüro.
    #[serde(default)]
    pub business: Option<String>,
    /// Startwerte des Haushalts (Issue #52, gemeinsam mit 2.9/#55). Nur bei
    /// `occupancy: Some(Household(..))` erlaubt; fehlende Werte nehmen die
    /// Balance-Standards.
    #[serde(default, skip_serializing_if = "HouseholdStartDef::is_default")]
    pub start: HouseholdStartDef,
    /// Kaltmiete je Woche in Cent (Issue #55). `None`: Fläche mal Grundpreis
    /// aus `balance.rent` ([`crate::cold_rent`]). Nur bei
    /// [`UnitKind::Apartment`] erlaubt, von 0 bis [`MAX_WEEKLY_RENT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rent: Option<Money>,
}

impl UnitDef {
    /// Grundfläche in Rasterzellen (Issue #55): Summe der Raum-Rechtecke über
    /// alle Stockwerke. Eine Zelle ist 0,25 m² ([`GRID_CELL_METERS`]).
    /// Sättigt bei unsinnig großen Räumen, statt überzulaufen.
    pub fn floor_cells(&self) -> u64 {
        self.rooms
            .iter()
            .map(|r| u64::from(r.rect.w) * u64::from(r.rect.h))
            .fold(0, u64::saturating_add)
    }
}

/// Eigentümer-Kennung der Stadt (`BuildingDef::owner`): Ihre Gebäude gehören
/// zur Außenwelt, bekommen kein Eigentümerkonto und keine Mietverträge.
pub const CITY_OWNER: &str = "city";

/// Startwerte eines Haushalts (Issue #52, gemeinsam mit 2.9/#55). Fehlend =
/// Balance-Standard.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseholdStartDef {
    /// Startguthaben in Cent; `None`: `money.start_balance.household`.
    #[serde(default)]
    pub balance: Option<Money>,
    /// Startvorrat je Mitglied in Portionen; `None`:
    /// `household.start_pantry_per_member`.
    #[serde(default)]
    pub pantry_per_member: Option<u32>,
    /// Wohnkostenanteil der Sozialleistung (Issue #55); `None` = ja.
    /// `Some(false)` macht einen Haushalt ohne Einkommen zahlungsunfähig.
    #[serde(default)]
    pub housing_benefit: Option<bool>,
}

impl HouseholdStartDef {
    /// Keine Überschreibung gesetzt.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Belegung einer Wohnung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Occupancy {
    /// Steht leer.
    Vacant,
    /// Startwohnung des Spielers.
    Player,
    /// NPC-Haushalt; je Mitglied die Rollen-ID (Haushaltsgröße = Anzahl).
    Household { members: Vec<String> },
}

/// Ein Smart Object der Möblierung an einem Ort.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedObjectDef {
    /// Stabile ID, eindeutig im Viertel.
    pub id: String,
    /// Objekttyp aus `objects.ron`.
    pub object_type: String,
    /// Startzustand 0–100 (Issue #54); fehlend = 100.
    #[serde(default)]
    pub condition: Option<u8>,
    /// Ab Start kaputt (Issue #54); fehlend = Zustand des Typs. Nur bei Typen,
    /// deren `state` ein Bool `broken` führt.
    #[serde(default)]
    pub broken: Option<bool>,
    /// Pose im Grundriss (Notiz 0035); fehlend = automatische Platzierung in
    /// `city_graybox`. Nur in Räumen und Außenzonen.
    #[serde(default)]
    pub pose: Option<PoseDef>,
}

impl PlacedObjectDef {
    /// Objekt ohne Startzustand und ohne Pose.
    pub fn new(id: impl Into<String>, object_type: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            object_type: object_type.into(),
            condition: None,
            broken: None,
            pose: None,
        }
    }
}

/// Pose eines Objekts im Grundriss (Notiz 0035). Im RON in Metern wie die
/// Portalpositionen (`PoseDef(x: 1.5, y: 18.4, rot: 180)`), intern ganze
/// Millimeter: deterministisch, ohne Gleitkomma-Rauschen, mit `Eq`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PoseDef {
    /// Objektursprung, Grundriss-x (Osten), mm. Ohne Versatz
    /// (`Footprint::offset`) die Mitte der Grundfläche.
    #[serde(rename = "x", with = "meters_as_mm")]
    pub x_mm: i32,
    /// Objektursprung, Grundriss-y (Süden), mm.
    #[serde(rename = "y", with = "meters_as_mm")]
    pub y_mm: i32,
    /// Drehung um die Hochachse in Grad, gegen den Uhrzeigersinn von oben
    /// (wie `PlayerPose.yaw`); 0 = Vorderseite (+Z) zeigt nach Süden. Nur 0,
    /// 90, 180 oder 270 (Ladeprüfung).
    #[serde(default)]
    pub rot: u16,
}

impl PoseDef {
    /// Erlaubte Drehungen.
    pub const ROTATIONS: [u16; 4] = [0, 90, 180, 270];

    pub const fn new(x_mm: i32, y_mm: i32, rot: u16) -> Self {
        Self { x_mm, y_mm, rot }
    }
}

/// Meter im RON, ganze Millimeter im Speicher. Gleiche Rundung wie
/// `city_graybox::coords::meters_to_mm`; nicht endliche Werte und Beträge
/// über [`MAX_PORTAL_COORD_METERS`] lehnt das Lesen ab (`NaN as i32` wäre 0).
pub(crate) mod meters_as_mm {
    use super::MAX_PORTAL_COORD_METERS;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(mm: &i32, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(f64::from(*mm) / 1000.0)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
        let meters = f64::deserialize(deserializer)?;
        if !meters.is_finite() || meters.abs() > f64::from(MAX_PORTAL_COORD_METERS) {
            return Err(serde::de::Error::custom(format!(
                "ungültige Koordinate {meters} m (endlich, Betrag höchstens \
                 {MAX_PORTAL_COORD_METERS} m)"
            )));
        }
        Ok((meters * 1000.0).round() as i32)
    }
}

/// Kompiliertes Objekt der Möblierung mit seinem Ort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedObject {
    pub key: String,
    pub object_type: String,
    pub place: PlaceId,
    /// Startzustand aus [`PlacedObjectDef::condition`] (Issue #54).
    pub condition: Option<u8>,
    /// Startflag aus [`PlacedObjectDef::broken`] (Issue #54).
    pub broken: Option<bool>,
    /// Pose aus [`PlacedObjectDef::pose`] (Notiz 0035), geprüft beim
    /// Kompilieren; `None`: automatische Platzierung.
    pub pose: Option<PoseDef>,
}

/// Definition eines Innenraums mit Grundriss-Rechteck und Zugangsregeln.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomDef {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub floor: i8,
    pub rect: GridRect,
    #[serde(default)]
    pub access: AccessRule,
    #[serde(default)]
    pub opening_hours: Option<OpeningHours>,
    #[serde(default = "default_room_capacity")]
    pub capacity: u16,
    /// Wärmeverlust nur dieses Raums; überschreibt den des Gebäudes
    /// ([`BuildingDef::heat_loss_per_hour`]).
    #[serde(default)]
    pub heat_loss_per_hour: Option<f32>,
    #[serde(default)]
    pub objects: Vec<PlacedObjectDef>,
}

fn default_room_capacity() -> u16 {
    8
}

/// Definition einer Außenzone (Gehweg, Straße, Hinterhof) auf Stockwerk 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutdoorZoneDef {
    pub id: String,
    pub kind: OutdoorZoneKind,
    pub rect: GridRect,
    #[serde(default)]
    pub access: AccessRule,
    #[serde(default)]
    pub opening_hours: Option<OpeningHours>,
    #[serde(default = "default_outdoor_capacity")]
    pub capacity: u16,
    #[serde(default)]
    pub objects: Vec<PlacedObjectDef>,
}

fn default_outdoor_capacity() -> u16 {
    64
}

/// Abstrakter Ort in der Außenwelt (Arbeitsplätze für Pendler, Großhandel),
/// immer in LOD 2 und per Tram angebunden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AbstractPlaceDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub access: AccessRule,
    #[serde(default)]
    pub opening_hours: Option<OpeningHours>,
    #[serde(default)]
    pub objects: Vec<PlacedObjectDef>,
}

/// Verbindung (Kante) zwischen zwei Orten im Ortsgraphen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PortalDef {
    pub a: String,
    pub b: String,
    pub kind: PortalKind,
    /// Position des Portals im Grundriss in Metern (optional, z. B. `None` bei Tram).
    #[serde(default)]
    pub position: Option<(f32, f32)>,
}

/// Kategorie eines kompilierten Orts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceCategory {
    Room,
    Outdoor(OutdoorZoneKind),
    OutsideWorld,
}

/// Kompilierte Metadaten zu einem Ort im Viertel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceMeta {
    pub id: PlaceId,
    pub key: String,
    pub category: PlaceCategory,
    pub kind: String,
    pub building_id: Option<String>,
    pub unit_id: Option<String>,
    pub unit_kind: Option<UnitKind>,
    pub floor: i8,
    pub rect: Option<GridRect>,
    pub access: AccessRule,
    pub opening_hours: Option<OpeningHours>,
    pub capacity: u16,
}

/// Wer das Licht eines Raums schaltet (Notiz 0068). Vorläufig, Frage an Peter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LampControl {
    /// Zeitlicht: brennt, solange jemand da ist, im Treppenhaus auf allen Stockwerken.
    /// Treppenhäuser und Keller.
    Timer,
    /// Laden: brennt während der Öffnungszeit, sonst wie ein Zeitlicht.
    Hours,
    /// Ein Schalter neben der Tür.
    Switch,
}

impl PlaceMeta {
    /// Wie das Licht dieses Orts geschaltet wird, `None` draußen.
    pub fn lamp(&self) -> Option<LampControl> {
        if self.category != PlaceCategory::Room {
            return None;
        }
        Some(
            if self.access == AccessRule::Public && self.opening_hours.is_some() {
                LampControl::Hours
            } else if ["stairwell", "cellar"].contains(&self.kind.as_str()) {
                LampControl::Timer
            } else {
                LampControl::Switch
            },
        )
    }
}

/// Kontext eines Agenten zur Auswertung von Zugangsregeln bei der Wegsuche.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccessContext {
    /// Aktuelle Spielzeit zur Prüfung von Öffnungszeiten (`None` = Öffnungszeiten ignorieren).
    pub time: Option<SimTime>,
    /// Einheits- oder Orts-IDs, zu deren Haushalt der Agent gehört.
    pub household_units: BTreeSet<String>,
    /// Orts-, Einheits- oder Gebäude-IDs, in denen der Agent Personal ist.
    /// (Gebäude-, Einheits- und Orts-IDs sind innerhalb eines Viertels disjunkt.)
    pub staff_places: BTreeSet<String>,
    /// Explizit entsperrte Orte (z. B. durch Schlüssel).
    pub unlocked_places: BTreeSet<PlaceId>,
    /// Dynamisch abgeschlossene Orte (überschreiben regulären Zugang, sofern nicht entsperrt).
    pub locked_places: BTreeSet<PlaceId>,
    /// Kundenfenster der Betriebe (Issue #51); `None` = nur Öffnungszeiten.
    pub customer_hours: Option<Arc<CustomerHours>>,
    /// Ort, von dem aus betreten wird: aktueller Ort des Agenten bzw.
    /// Startort der Schätzung (Issue #51, Notiz 0008).
    pub inside: Option<PlaceId>,
    /// Weg oder neue Aktivität (Standard [`AccessPurpose::Move`]).
    pub purpose: AccessPurpose,
    /// Tags aus [`HomeNeed`], die die eigene Wohnung gerade nicht erfüllt
    /// (Issue #52): Zugang zu [`AccessRule::HomelessOrLacking`]. Leer ohne
    /// Haushalt (dann gilt [`Self::is_homeless`]) und in Vierteln ohne diese
    /// Regel; meist leer, Klonen also billig.
    pub home_lacking: BTreeSet<String>,
}

/// Unter welchen Umständen ein Ort betreten wird, soweit das vom
/// [`AccessContext`] abweicht. So braucht eine Prüfung für eine andere Zeit
/// oder einen anderen Zweck keine Kopie des Kontexts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Wie [`AccessContext::time`].
    pub time: Option<SimTime>,
    /// Wie [`AccessContext::inside`].
    pub inside: Option<PlaceId>,
    /// Wie [`AccessContext::purpose`].
    pub purpose: AccessPurpose,
}

/// Kundenfenster eines Verkaufsraums (Issue #51): die Zeit, in der Kundschaft
/// eingelassen wird und Neues beginnen darf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomerWindow {
    pub opens: SimTime,
    /// Letzter Einlass von außen: `closes − last_entry_minutes`, nie vor `opens`.
    pub last_entry: SimTime,
    /// Ladenschluss dieses Fensters.
    pub closes: SimTime,
}

/// Wozu ein Ort betreten oder genutzt wird (Notiz 0008: Zugang gilt beim
/// Betreten). Varianten nur anhängen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccessPurpose {
    /// Weg: Kante betreten (Wegsuche, Ankunft je Ort).
    #[default]
    Move,
    /// Etwas Neues beginnen (Kandidat, Schätzung von Ankunft und Ende).
    Activity,
}

/// Kundenfenster aller Betriebe (Issue #51), aus dem Zustand der Simulation
/// abgeleitet. Für Orte von Betrieben ersetzt es die Öffnungszeiten der
/// Räume für Kundschaft; jedes Fenster liegt in ihnen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomerHours {
    /// Fenster je Verkaufsraum und Spieltag; Tage ohne Eintrag sind für
    /// Kundschaft zu.
    pub windows: BTreeMap<PlaceId, BTreeMap<u64, Vec<CustomerWindow>>>,
    /// Ort → Einheit (laufende Nummer), nur für Orte von Betriebseinheiten.
    /// Verglichen wird über die Nummer, nicht über die Einheits-ID: Die ist
    /// in Kopien des Viertels gleich.
    pub unit_of: BTreeMap<PlaceId, u32>,
}

impl CustomerHours {
    /// Keine Betriebe: Es gelten überall die Öffnungszeiten.
    pub fn is_empty(&self) -> bool {
        self.unit_of.is_empty()
    }

    /// Zugang für Kundschaft zum Verkaufsraum `place` um `time`, betreten von
    /// `from` aus. `None`: `place` ist kein Verkaufsraum eines Betriebs, es
    /// gilt die alte Regel (Öffnungszeiten). Sonst:
    /// - `from` in derselben Einheit und [`AccessPurpose::Move`]: immer
    ///   `Some(true)`, ohne Uhr (niemand wird eingeschlossen);
    /// - `from` in derselben Einheit und [`AccessPurpose::Activity`]:
    ///   `opens <= time < closes`;
    /// - sonst (von außen): `opens <= time < last_entry`.
    ///
    /// Ein Tag ohne Fenster (auch ein unbekannter Tag) ergibt `Some(false)`.
    pub fn admits(
        &self,
        place: PlaceId,
        time: SimTime,
        from: Option<PlaceId>,
        purpose: AccessPurpose,
    ) -> Option<bool> {
        let days = self.windows.get(&place)?;
        let unit = self.unit_of.get(&place);
        let inside = unit.is_some() && from.and_then(|f| self.unit_of.get(&f)) == unit;
        if inside && purpose == AccessPurpose::Move {
            return Some(true);
        }
        let windows = days.get(&time.day()).map_or(&[][..], Vec::as_slice);
        Some(windows.iter().any(|w| {
            let until = if inside { w.closes } else { w.last_entry };
            w.opens <= time && time < until
        }))
    }
}

impl AccessContext {
    /// Ohne Haushalt gilt ein Agent als wohnungslos und darf in Orte mit
    /// [`AccessRule::HomelessOnly`] (Notiz 0017).
    pub fn is_homeless(&self) -> bool {
        self.household_units.is_empty()
    }
}

/// Kompilierter Zustand eines Viertels: deterministische `PlaceId`-Zuordnung,
/// Raum-Metadaten und fertiger [`PlaceGraph`].
///
/// Hinweis zu Speicherständen: `PlaceId`s werden deterministisch aus den sortierten
/// String-IDs ab einem von der `Registry` vergebenen Basisversatz erzeugt.
/// Speicherstände (`city_save`) sichern die stabile String-ID-Zuordnung, damit
/// spätere Ergänzungen am Viertel bestehende Spielstände nicht umnummerieren.
#[derive(Clone, Debug)]
pub struct DistrictLayout {
    pub district_id: String,
    place_ids: BTreeMap<String, PlaceId>,
    place_keys: BTreeMap<PlaceId, String>,
    places: BTreeMap<PlaceId, PlaceMeta>,
    graph: PlaceGraph,
    /// Möblierung, nach stabiler Objekt-ID sortiert.
    objects: Vec<PlacedObject>,
    /// Gültige, im Graphen verbundene Portale als Schlüsselpaare in
    /// Definitionsreihenfolge (Validator, Notiz 0020). Abgelehnte Portale
    /// (Regel 2) fehlen.
    connected_portals: Vec<(String, String)>,
}

impl DistrictLayout {
    /// Validiert eine [`DistrictDef`] und baut die deterministische ID-Tabelle
    /// ab `PlaceId(0)` sowie den [`PlaceGraph`] auf.
    pub fn compile(def: &DistrictDef) -> Result<Self, ContentError> {
        Self::compile_with_offset(def, 0)
    }

    /// Validiert eine [`DistrictDef`] und vergibt deterministische [`PlaceId`]s
    /// ab `start_place_id` (genutzt von [`crate::Registry`] für eindeutige IDs
    /// über mehrere geladene Viertel hinweg). Liefert den ersten Befund von
    /// [`Self::compile_checked`] als Fehler.
    pub fn compile_with_offset(
        def: &DistrictDef,
        start_place_id: u32,
    ) -> Result<Self, ContentError> {
        let mut issues = Issues::default();
        let layout = Self::compile_checked(def, start_place_id, &mut issues);
        issues.into_result().map(|()| layout)
    }

    /// Wie [`Self::compile_with_offset`], meldet aber **alle** Befunde in
    /// `issues` (Validator, Notiz 0020) und baut das Layout aus allem, was
    /// gültig ist: Doppelte Orte und fehlerhafte Portale fehlen darin.
    pub(crate) fn compile_checked(
        def: &DistrictDef,
        start_place_id: u32,
        issues: &mut Issues,
    ) -> Self {
        let scope = district_scope(&def.id);
        let scope = scope.as_str();
        if def.id.trim().is_empty() {
            issues.push(
                Rule::Schema,
                scope,
                ContentError::Invalid {
                    id: String::new(),
                    reason: "Viertel-ID darf nicht leer sein".into(),
                },
            );
        }

        // 1. Eindeutigkeit aller IDs (auch über Gebäude, Einheiten und Orte hinweg
        //    disjunkt) prüfen und Orte einsammeln.
        let mut all_scope_ids = BTreeSet::new();
        let mut raw_places: BTreeMap<String, RawPlace> = BTreeMap::new();
        let mut street_keys = Vec::new();
        // Objekt-ID → (Definition, Ort); eigener Namensraum neben den Orten.
        let mut raw_objects: BTreeMap<String, (PlacedObjectDef, String)> = BTreeMap::new();
        let mut add_objects = |issues: &mut Issues, place: &str, objects: &[PlacedObjectDef]| {
            for obj in objects {
                let ok = issues.check(Rule::Schema, scope, ensure_non_empty(&obj.id, "object"))
                    & issues.check(
                        Rule::Schema,
                        scope,
                        ensure_non_empty(&obj.object_type, "object_type"),
                    );
                if !ok {
                    continue;
                }
                if raw_objects.contains_key(&obj.id) {
                    issues.push(
                        Rule::Schema,
                        scope,
                        ContentError::DuplicateId {
                            kind: "object",
                            id: obj.id.clone(),
                        },
                    );
                    continue;
                }
                raw_objects.insert(obj.id.clone(), (obj.clone(), place.to_owned()));
            }
        };

        for building in &def.buildings {
            issues.check(
                Rule::Schema,
                scope,
                ensure_non_empty(&building.id, "building"),
            );
            if building.floors == 0 {
                issues.push(
                    Rule::Schema,
                    scope,
                    ContentError::Invalid {
                        id: building.id.clone(),
                        reason: "Gebäude muss mindestens 1 Stockwerk (floors >= 1) haben".into(),
                    },
                );
            }
            if let Some(Err(reason)) = building.heat_loss_per_hour.map(check_heat_loss) {
                issues.push(
                    Rule::Schema,
                    scope,
                    ContentError::Invalid {
                        id: building.id.clone(),
                        reason,
                    },
                );
            }
            if !all_scope_ids.insert(building.id.clone()) {
                issues.push(
                    Rule::Schema,
                    scope,
                    ContentError::DuplicateId {
                        kind: "building",
                        id: building.id.clone(),
                    },
                );
            }
            for unit in &building.units {
                issues.check(Rule::Schema, scope, ensure_non_empty(&unit.id, "unit"));
                if !all_scope_ids.insert(unit.id.clone()) {
                    issues.push(
                        Rule::Schema,
                        scope,
                        ContentError::DuplicateId {
                            kind: "unit",
                            id: unit.id.clone(),
                        },
                    );
                }
                issues.check(Rule::Schema, scope, validate_occupancy(unit));
                issues.check(Rule::Schema, scope, validate_unit_rent(unit));
                for room in &unit.rooms {
                    issues.check(Rule::Schema, scope, ensure_non_empty(&room.id, "place"));
                    if i32::from(room.floor) >= i32::from(building.floors) {
                        issues.push(
                            Rule::Schema,
                            scope,
                            ContentError::Invalid {
                                id: room.id.clone(),
                                reason: format!(
                                    "Stockwerk {} liegt außerhalb von Gebäude `{}` (floors: {})",
                                    room.floor, building.id, building.floors
                                ),
                            },
                        );
                    }
                    issues.check(Rule::Schema, scope, validate_rect(&room.id, &room.rect));
                    if let Some(Err(reason)) = room.heat_loss_per_hour.map(check_heat_loss) {
                        issues.push(
                            Rule::Schema,
                            scope,
                            ContentError::Invalid {
                                id: room.id.clone(),
                                reason,
                            },
                        );
                    }
                    if let Some(hours) = &room.opening_hours {
                        issues.check(Rule::Schema, scope, hours.validate(&room.id));
                    }
                    if !all_scope_ids.insert(room.id.clone()) {
                        issues.push(
                            Rule::Schema,
                            scope,
                            ContentError::DuplicateId {
                                kind: "place",
                                id: room.id.clone(),
                            },
                        );
                        continue;
                    }
                    add_objects(issues, &room.id, &room.objects);
                    raw_places.insert(
                        room.id.clone(),
                        RawPlace {
                            category: PlaceCategory::Room,
                            kind: room.kind.clone(),
                            building_id: Some(building.id.clone()),
                            unit_id: Some(unit.id.clone()),
                            unit_kind: Some(unit.kind),
                            floor: room.floor,
                            rect: Some(room.rect),
                            access: room.access.clone(),
                            opening_hours: room.opening_hours.clone(),
                            capacity: room.capacity,
                        },
                    );
                }
            }
        }

        for zone in &def.outdoor {
            issues.check(Rule::Schema, scope, ensure_non_empty(&zone.id, "place"));
            issues.check(Rule::Schema, scope, validate_rect(&zone.id, &zone.rect));
            if let Some(hours) = &zone.opening_hours {
                issues.check(Rule::Schema, scope, hours.validate(&zone.id));
            }
            if !all_scope_ids.insert(zone.id.clone()) {
                issues.push(
                    Rule::Schema,
                    scope,
                    ContentError::DuplicateId {
                        kind: "place",
                        id: zone.id.clone(),
                    },
                );
                continue;
            }
            if zone.kind == OutdoorZoneKind::Street {
                street_keys.push(zone.id.clone());
            }
            add_objects(issues, &zone.id, &zone.objects);
            let kind_str = match zone.kind {
                OutdoorZoneKind::Sidewalk => "sidewalk",
                OutdoorZoneKind::Street => "street",
                OutdoorZoneKind::Courtyard => "courtyard",
            };
            raw_places.insert(
                zone.id.clone(),
                RawPlace {
                    category: PlaceCategory::Outdoor(zone.kind),
                    kind: kind_str.to_owned(),
                    building_id: None,
                    unit_id: None,
                    unit_kind: None,
                    floor: 0,
                    rect: Some(zone.rect),
                    access: zone.access.clone(),
                    opening_hours: zone.opening_hours.clone(),
                    capacity: zone.capacity,
                },
            );
        }

        for place in &def.outside_world {
            issues.check(Rule::Schema, scope, ensure_non_empty(&place.id, "place"));
            if let Some(hours) = &place.opening_hours {
                issues.check(Rule::Schema, scope, hours.validate(&place.id));
            }
            if !all_scope_ids.insert(place.id.clone()) {
                issues.push(
                    Rule::Schema,
                    scope,
                    ContentError::DuplicateId {
                        kind: "place",
                        id: place.id.clone(),
                    },
                );
                continue;
            }
            add_objects(issues, &place.id, &place.objects);
            raw_places.insert(
                place.id.clone(),
                RawPlace {
                    category: PlaceCategory::OutsideWorld,
                    kind: place.kind.clone(),
                    building_id: None,
                    unit_id: None,
                    unit_kind: None,
                    floor: 0,
                    rect: None,
                    access: place.access.clone(),
                    opening_hours: place.opening_hours.clone(),
                    capacity: u16::MAX,
                },
            );
        }

        // 2. Deterministische PlaceId-Vergabe: `raw_places` ist bereits eine BTreeMap
        //    und damit lexikographisch nach String-ID sortiert.
        let mut place_ids = BTreeMap::new();
        let mut place_keys = BTreeMap::new();
        let mut places = BTreeMap::new();
        let mut graph = PlaceGraph::new();
        let mut connected_portals = Vec::new();

        for (index, (key, raw)) in raw_places.into_iter().enumerate() {
            let raw_id = u32::try_from(index)
                .ok()
                .and_then(|local| start_place_id.checked_add(local));
            let Some(raw_id) = raw_id else {
                issues.push(
                    Rule::Schema,
                    scope,
                    ContentError::Invalid {
                        id: def.id.clone(),
                        reason: "PlaceId-Bereich erschöpft".into(),
                    },
                );
                break;
            };
            let id = PlaceId(raw_id);
            place_ids.insert(key.clone(), id);
            place_keys.insert(id, key.clone());
            places.insert(
                id,
                PlaceMeta {
                    id,
                    key,
                    category: raw.category,
                    kind: raw.kind,
                    building_id: raw.building_id,
                    unit_id: raw.unit_id,
                    unit_kind: raw.unit_kind,
                    floor: raw.floor,
                    rect: raw.rect,
                    access: raw.access,
                    opening_hours: raw.opening_hours,
                    capacity: raw.capacity,
                },
            );
            graph.add_node(id);
        }

        // 3. Überlappungsprüfung pro Stockwerk (Räume + Außenzonen auf Stockwerk 0).
        let mut by_floor: BTreeMap<i8, Vec<(&str, GridRect)>> = BTreeMap::new();
        for meta in places.values() {
            if let Some(rect) = meta.rect {
                by_floor
                    .entry(meta.floor)
                    .or_default()
                    .push((meta.key.as_str(), rect));
            }
        }
        for (floor, rects) in &by_floor {
            for (i, (id_a, rect_a)) in rects.iter().enumerate() {
                for (id_b, rect_b) in &rects[i + 1..] {
                    if rect_a.overlaps(rect_b) {
                        issues.push(
                            Rule::Schema,
                            scope,
                            ContentError::Invalid {
                                id: (*id_a).to_owned(),
                                reason: format!(
                                    "Rechteck überlappt mit `{id_b}` auf Stockwerk {floor}"
                                ),
                            },
                        );
                    }
                }
            }
        }

        // 4. Portale validieren und als Kanten in den Ortsgraphen eintragen
        //    (Regel 2). Ein fehlerhaftes Portal wird nicht verbunden.
        for portal in &def.portals {
            if portal.a == portal.b {
                issues.push(
                    Rule::Portals,
                    scope,
                    ContentError::Invalid {
                        id: portal.a.clone(),
                        reason: "Portal verbindet einen Ort mit sich selbst".into(),
                    },
                );
                continue;
            }
            if let Some((px, py)) = portal.position
                && (!px.is_finite()
                    || !py.is_finite()
                    || px.abs() > MAX_PORTAL_COORD_METERS
                    || py.abs() > MAX_PORTAL_COORD_METERS)
            {
                issues.push(
                    Rule::Portals,
                    scope,
                    ContentError::Invalid {
                        id: portal.a.clone(),
                        reason: format!(
                            "ungültige Portal-Position ({px}, {py}) nach `{}`",
                            portal.b
                        ),
                    },
                );
                continue;
            }
            let mut endpoint = |key: &str| {
                let id = place_ids.get(key).copied();
                if id.is_none() {
                    issues.push(
                        Rule::Portals,
                        scope,
                        ContentError::Invalid {
                            id: key.to_owned(),
                            reason: format!("unbekannter Portal-Endpunkt `{key}`"),
                        },
                    );
                }
                id
            };
            let (Some(id_a), Some(id_b)) = (endpoint(&portal.a), endpoint(&portal.b)) else {
                continue;
            };

            let meta_a = &places[&id_a];
            let meta_b = &places[&id_b];
            match compute_portal_cost(portal, meta_a, meta_b) {
                Ok(cost_ticks) => {
                    graph.connect(id_a, id_b, portal.kind.edge_kind(), cost_ticks);
                    connected_portals.push((portal.a.clone(), portal.b.clone()));
                }
                Err(error) => issues.push(Rule::Portals, scope, error),
            }
        }

        // 5. Erreichbarkeit von der Straße prüfen (Regel 1).
        if street_keys.is_empty() {
            issues.push(
                Rule::Reachability,
                scope,
                ContentError::Invalid {
                    id: def.id.clone(),
                    reason: "Viertel enthält keine Straße (OutdoorZoneKind::Street)".into(),
                },
            );
        } else {
            let mut visited = BTreeSet::new();
            let mut queue = VecDeque::new();
            for key in &street_keys {
                let Some(&id) = place_ids.get(key) else {
                    continue;
                };
                if visited.insert(id) {
                    queue.push_back(id);
                }
            }
            while let Some(cur) = queue.pop_front() {
                for edge in graph.neighbors(cur) {
                    if visited.insert(edge.to) {
                        queue.push_back(edge.to);
                    }
                }
            }
            for (id, meta) in &places {
                if !visited.contains(id) {
                    issues.push(
                        Rule::Reachability,
                        scope,
                        ContentError::Invalid {
                            id: meta.key.clone(),
                            reason: "Ort ist von der Straße nicht erreichbar".into(),
                        },
                    );
                }
            }
        }

        check_poses(&raw_objects, &place_ids, &places, scope, issues);

        let objects = raw_objects
            .into_iter()
            .filter_map(|(key, (obj, place))| {
                place_ids.get(&place).map(|&place| PlacedObject {
                    key,
                    object_type: obj.object_type,
                    place,
                    condition: obj.condition,
                    broken: obj.broken,
                    pose: obj.pose,
                })
            })
            .collect();

        Self {
            district_id: def.id.clone(),
            place_ids,
            place_keys,
            places,
            graph,
            objects,
            connected_portals,
        }
    }

    /// Möblierung des Viertels, nach stabiler Objekt-ID sortiert.
    pub fn placed_objects(&self) -> &[PlacedObject] {
        &self.objects
    }

    /// Ein Objekt der Möblierung zum Ändern (Szenario-Überschreibung des
    /// Startzustands, Issue #54); Ort und Typ bleiben.
    pub(crate) fn placed_object_mut(&mut self, key: &str) -> Option<&mut PlacedObject> {
        let index = self
            .objects
            .binary_search_by(|o| o.key.as_str().cmp(key))
            .ok()?;
        self.objects.get_mut(index)
    }

    /// Gültige Portale des Viertels als Schlüsselpaare `(a, b)` in
    /// Definitionsreihenfolge; abgelehnte Portale fehlen (Validator, Notiz 0020).
    pub(crate) fn connected_portals(&self) -> &[(String, String)] {
        &self.connected_portals
    }

    pub fn place_count(&self) -> usize {
        self.places.len()
    }

    pub fn place_id(&self, key: &str) -> Option<PlaceId> {
        self.place_ids.get(key).copied()
    }

    pub fn place_key(&self, id: PlaceId) -> Option<&str> {
        self.place_keys.get(&id).map(String::as_str)
    }

    pub fn place_meta(&self, id: PlaceId) -> Option<&PlaceMeta> {
        self.places.get(&id)
    }

    pub fn place_ids(&self) -> &BTreeMap<String, PlaceId> {
        &self.place_ids
    }

    pub fn graph(&self) -> &PlaceGraph {
        &self.graph
    }

    /// Geht die Tür zwischen `a` und `b` von selbst auf? Das tun nur Ladentüren zur Straße
    /// (Peter, 2026-12-30: „außer vielleicht in Geschäften“, Notiz 0068).
    pub fn opens_itself(&self, a: PlaceId, b: PlaceId) -> bool {
        let shop = |place| {
            self.place_meta(place).is_some_and(|m| {
                m.unit_kind == Some(UnitKind::Shop) && m.access == AccessRule::Public
            })
        };
        let outside = |place| (self.place_meta(place)).is_some_and(|m| m.building_id.is_none());
        shop(a) && outside(b) || shop(b) && outside(a)
    }

    /// Prüft, ob ein Agent mit dem gegebenen [`AccessContext`] den Ort `place`
    /// betreten darf. Betreten wird von `ctx.inside` aus.
    pub fn can_enter(&self, place: PlaceId, ctx: &AccessContext) -> bool {
        self.can_enter_as(
            place,
            ctx,
            Entry {
                time: ctx.time,
                inside: ctx.inside,
                purpose: ctx.purpose,
            },
        )
    }

    /// Wie [`Self::can_enter`], aber betreten von `from` aus (Wegsuche je
    /// Kante, Issue #51).
    pub fn can_enter_from(&self, from: PlaceId, place: PlaceId, ctx: &AccessContext) -> bool {
        self.can_enter_as(
            place,
            ctx,
            Entry {
                time: ctx.time,
                inside: Some(from),
                purpose: ctx.purpose,
            },
        )
    }

    /// Wie [`Self::can_enter`], aber unter den Umständen `entry` statt denen
    /// aus `ctx`.
    pub fn can_enter_as(&self, place: PlaceId, ctx: &AccessContext, entry: Entry) -> bool {
        let Entry {
            time,
            inside,
            purpose,
        } = entry;
        let Some(meta) = self.places.get(&place) else {
            return false;
        };
        if ctx.unlocked_places.contains(&place) {
            return true;
        }
        if ctx.locked_places.contains(&place) {
            return false;
        }
        // Erst bei Bedarf: Die Wegsuche fragt je Kante, und an den meisten
        // Orten (öffentlich, ohne Uhrzeit) ist es gleich.
        let is_staff = || {
            !ctx.staff_places.is_empty()
                && (ctx.staff_places.contains(&meta.key)
                    || meta
                        .unit_id
                        .as_ref()
                        .is_some_and(|u| ctx.staff_places.contains(u))
                    || meta
                        .building_id
                        .as_ref()
                        .is_some_and(|b| ctx.staff_places.contains(b)))
        };

        // Kundschaft: an Orten von Betrieben das Kundenfenster (Issue #51),
        // sonst die Öffnungszeiten. Personal ist von beidem ausgenommen.
        let open = || {
            let Some(time) = time else {
                return true;
            };
            if is_staff() {
                return true;
            }
            if let Some(admitted) = ctx
                .customer_hours
                .as_ref()
                .and_then(|c| c.admits(place, time, inside, purpose))
            {
                return admitted;
            }
            meta.opening_hours
                .as_ref()
                .is_none_or(|hours| hours.is_open(time))
        };
        // Wer schon in der Einheit steht, darf sich in ihr bewegen und sie
        // verlassen (Issue #54, Entwurf 1.9; wie W7 in #51 und Fall 2 in #52):
        // etwa der Handwerker nach Ende oder Storno seines Auftrags. Neues
        // beginnen (`Activity`) bleibt verboten. Liefert den Ort, an dem er steht.
        let from_same_unit = || {
            let from = self.places.get(&inside?)?;
            (purpose == AccessPurpose::Move
                && from.unit_id.is_some()
                && from.unit_id == meta.unit_id
                && from.building_id == meta.building_id)
                .then_some(from)
        };
        match meta.access {
            AccessRule::Public => open(),
            AccessRule::HomelessOnly => (is_staff() || ctx.is_homeless()) && open(),
            // Notunterkunft (Issue #52): Neues beginnen nur mit einem Mangel
            // aus `stay`; betreten (Weg) auch mit einem Mangel aus `pass`.
            // Hinaus und innerhalb der Notunterkunft geht immer, sonst säße
            // fest, wessen Mangel behoben ist (Reparatur, Wegzug).
            AccessRule::HomelessOrLacking { ref stay, ref pass } => {
                let lacks =
                    |needs: &[HomeNeed]| needs.iter().any(|n| ctx.home_lacking.contains(&n.tag));
                let admitted = is_staff()
                    || ctx.is_homeless()
                    || match purpose {
                        AccessPurpose::Activity => lacks(stay),
                        AccessPurpose::Move => {
                            lacks(stay)
                                || lacks(pass)
                                || inside.is_some_and(|p| self.is_homeless_or_lacking(p))
                        }
                    };
                admitted && open()
            }
            // Nur von einem Personalraum aus: Kundschaft kommt aus dem Laden
            // nicht in die Backstube (Issue #189).
            AccessRule::StaffOnly => {
                is_staff() || from_same_unit().is_some_and(|m| m.access == AccessRule::StaffOnly)
            }
            AccessRule::HouseholdOnly => {
                ctx.household_units.contains(&meta.key)
                    || meta
                        .unit_id
                        .as_ref()
                        .is_some_and(|u| ctx.household_units.contains(u))
                    || from_same_unit().is_some()
            }
            AccessRule::Locked => false,
        }
    }

    /// Ist `place` ein Ort der Notunterkunft mit
    /// [`AccessRule::HomelessOrLacking`]?
    fn is_homeless_or_lacking(&self, place: PlaceId) -> bool {
        self.places
            .get(&place)
            .is_some_and(|m| matches!(m.access, AccessRule::HomelessOrLacking { .. }))
    }

    /// Wegsuche über den [`PlaceGraph`] unter Berücksichtigung der Zugangsregeln
    /// über das `allowed`-Callback.
    pub fn find_route(&self, from: PlaceId, to: PlaceId, ctx: &AccessContext) -> Option<Route> {
        self.graph
            .find_route(from, to, |edge_from: PlaceId, edge: &PlaceEdge| {
                self.can_enter_from(edge_from, edge.to, ctx)
            })
    }

    /// Kosten von [`Self::find_route`] vom Start von `search` nach `to`,
    /// fortgesetzt in `search` (Issue #88). Jeder Aufruf mit derselben
    /// `search` muss denselben `ctx` übergeben.
    pub fn route_cost(
        &self,
        search: &mut CostSearch,
        to: PlaceId,
        ctx: &AccessContext,
    ) -> Option<u64> {
        search.cost_to(&self.graph, to, |edge_from: PlaceId, edge: &PlaceEdge| {
            self.can_enter_from(edge_from, edge.to, ctx)
        })
    }
}

struct RawPlace {
    category: PlaceCategory,
    kind: String,
    building_id: Option<String>,
    unit_id: Option<String>,
    unit_kind: Option<UnitKind>,
    floor: i8,
    rect: Option<GridRect>,
    access: AccessRule,
    opening_hours: Option<OpeningHours>,
    capacity: u16,
}

/// Belegung nur bei Wohnungen; ein Haushalt hat mindestens ein Mitglied.
fn validate_occupancy(unit: &UnitDef) -> Result<(), ContentError> {
    let Some(occupancy) = &unit.occupancy else {
        return Ok(());
    };
    if unit.kind != UnitKind::Apartment {
        return Err(ContentError::Invalid {
            id: unit.id.clone(),
            reason: format!(
                "Belegung ist nur bei Wohnungen erlaubt, nicht bei {:?}",
                unit.kind
            ),
        });
    }
    if let Occupancy::Household { members } = occupancy {
        if members.is_empty() {
            return Err(ContentError::Invalid {
                id: unit.id.clone(),
                reason: "Haushalt ohne Mitglieder".into(),
            });
        }
        if let Some(empty) = members.iter().find(|m| m.trim().is_empty()) {
            return Err(ContentError::Invalid {
                id: unit.id.clone(),
                reason: format!("leere Rollen-ID `{empty}` im Haushalt"),
            });
        }
    }
    Ok(())
}

/// Kaltmiete je Wohnung (Issue #55): nur bei Wohnungen, nicht negativ,
/// höchstens [`MAX_WEEKLY_RENT`]. Die Miete aus der Fläche prüft die Registry.
fn validate_unit_rent(unit: &UnitDef) -> Result<(), ContentError> {
    let Some(rent) = unit.rent else {
        return Ok(());
    };
    if unit.kind != UnitKind::Apartment {
        return Err(ContentError::Invalid {
            id: unit.id.clone(),
            reason: format!(
                "Miete (`rent`) ist nur bei Wohnungen erlaubt, nicht bei {:?}",
                unit.kind
            ),
        });
    }
    if rent.is_negative() {
        return Err(ContentError::Invalid {
            id: unit.id.clone(),
            reason: format!("Miete {rent} darf nicht negativ sein"),
        });
    }
    if rent > MAX_WEEKLY_RENT {
        return Err(ContentError::Invalid {
            id: unit.id.clone(),
            reason: format!("Miete {rent} liegt über {MAX_WEEKLY_RENT}"),
        });
    }
    Ok(())
}

fn ensure_non_empty(id: &str, kind: &'static str) -> Result<(), ContentError> {
    if id.trim().is_empty() {
        return Err(ContentError::Invalid {
            id: String::new(),
            reason: format!("leere ID in {kind}"),
        });
    }
    Ok(())
}

/// Ladeprüfung der Posen (Notiz 0035, Regel Schema): Drehung in
/// 90°-Schritten, nur an Orten mit Rechteck (Räume und Außenzonen), der
/// Objektursprung im Rechteck des Orts (Rand eingeschlossen). Ob die ganze
/// Grundfläche frei steht, prüft `city_graybox` (Regel 10): Treppen und
/// Öffnungen entstehen erst dort.
fn check_poses(
    raw_objects: &BTreeMap<String, (PlacedObjectDef, String)>,
    place_ids: &BTreeMap<String, PlaceId>,
    places: &BTreeMap<PlaceId, PlaceMeta>,
    scope: &str,
    issues: &mut Issues,
) {
    for (key, (obj, place)) in raw_objects {
        let Some(pose) = obj.pose else {
            continue;
        };
        let mut invalid = |reason: String| {
            issues.push(
                Rule::Schema,
                scope,
                ContentError::Invalid {
                    id: key.clone(),
                    reason,
                },
            );
        };
        if !PoseDef::ROTATIONS.contains(&pose.rot) {
            invalid(format!(
                "Drehung {}° der Pose ist kein Vielfaches von 90° (0, 90, 180, 270)",
                pose.rot
            ));
        }
        let Some(meta) = place_ids.get(place).and_then(|id| places.get(id)) else {
            continue;
        };
        let Some(rect) = meta.rect else {
            invalid(format!(
                "Pose an `{place}`: nur Räume und Außenzonen haben einen Grundriss"
            ));
            continue;
        };
        let cell_mm = (GRID_CELL_METERS * 1000.0).round() as i64;
        let mm = |cells: i64| cells * cell_mm;
        let (x0, y0) = (mm(i64::from(rect.x)), mm(i64::from(rect.y)));
        let (x1, y1) = (x0 + mm(i64::from(rect.w)), y0 + mm(i64::from(rect.h)));
        let (x, y) = (i64::from(pose.x_mm), i64::from(pose.y_mm));
        if !(x0 <= x && x <= x1 && y0 <= y && y <= y1) {
            invalid(format!(
                "Ursprung der Pose ({} m | {} m) liegt außerhalb von `{place}`",
                f64::from(pose.x_mm) / 1000.0,
                f64::from(pose.y_mm) / 1000.0
            ));
        }
    }
}

fn validate_rect(id: &str, rect: &GridRect) -> Result<(), ContentError> {
    if rect.w == 0 || rect.h == 0 {
        return Err(ContentError::Invalid {
            id: id.to_owned(),
            reason: format!(
                "Rechteck muss positive Ausdehnung haben ({}×{})",
                rect.w, rect.h
            ),
        });
    }
    if rect.x.abs() > MAX_GRID_COORD
        || rect.y.abs() > MAX_GRID_COORD
        || rect.w > MAX_GRID_EXTENT
        || rect.h > MAX_GRID_EXTENT
    {
        return Err(ContentError::Invalid {
            id: id.to_owned(),
            reason: format!(
                "Rechteck liegt außerhalb der erlaubten Grenzen ({}, {}, {}×{})",
                rect.x, rect.y, rect.w, rect.h
            ),
        });
    }
    Ok(())
}

fn compute_portal_cost(
    portal: &PortalDef,
    a: &PlaceMeta,
    b: &PlaceMeta,
) -> Result<u64, ContentError> {
    match portal.kind {
        PortalKind::Tram { minutes } => {
            if minutes == 0 {
                return Err(ContentError::Invalid {
                    id: portal.a.clone(),
                    reason: format!(
                        "Tram-Portal nach `{}` braucht eine Fahrzeit > 0 Minuten",
                        portal.b
                    ),
                });
            }
            Ok(tram_cost_ticks(minutes))
        }
        PortalKind::Door { .. } | PortalKind::Passage | PortalKind::Sidewalk => {
            if a.floor != b.floor {
                return Err(ContentError::Invalid {
                    id: portal.a.clone(),
                    reason: format!(
                        "Portal `{}` ↔ `{}` verbindet verschiedene Stockwerke ({} ≠ {}) ohne Treppe",
                        portal.a, portal.b, a.floor, b.floor
                    ),
                });
            }
            let dist = horizontal_distance(portal, a, b)?;
            Ok(walk_cost_ticks(dist))
        }
        PortalKind::Stairs => {
            if a.floor == b.floor {
                return Err(ContentError::Invalid {
                    id: portal.a.clone(),
                    reason: format!(
                        "Treppen-Portal `{}` ↔ `{}` verbindet Orte im selben Stockwerk ({})",
                        portal.a, portal.b, a.floor
                    ),
                });
            }
            let horiz = horizontal_distance(portal, a, b)?;
            Ok(stairs_cost_ticks(stairs_path_meters(
                horiz,
                a.floor.abs_diff(b.floor),
            )))
        }
    }
}

fn horizontal_distance(
    portal: &PortalDef,
    a: &PlaceMeta,
    b: &PlaceMeta,
) -> Result<f64, ContentError> {
    let (Some(rect_a), Some(rect_b)) = (a.rect, b.rect) else {
        return Err(ContentError::Invalid {
            id: portal.a.clone(),
            reason: format!(
                "Verbindung zu abstraktem Ort (`{}` ↔ `{}`) ist nur per Tram erlaubt",
                portal.a, portal.b
            ),
        });
    };
    let ca = rect_a.center_meters();
    let cb = rect_b.center_meters();
    let dist = match portal.position {
        Some((px, py)) => {
            let p = (f64::from(px), f64::from(py));
            euclid(ca, p) + euclid(p, cb)
        }
        None => euclid(ca, cb),
    };
    Ok(dist)
}

/// Euklidischer Abstand über IEEE-754-`sqrt` (plattformübergreifend korrekt gerundet,
/// im Gegensatz zu `f64::hypot`, das von der System-libm abhängt).
fn euclid(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;

    /// Fixture-Viertel laut Abnahme (#4): 2 Räume (EG + OG per Treppe), Tür zur Straße,
    /// Außenwelt per Tram.
    const FIXTURE_DISTRICT_RON: &str = r#"
DistrictDef(
    id: "test_district",
    name: "Testviertel",
    buildings: [
        BuildingDef(
            id: "house_a",
            name: "Haus A",
            address: "Teststraße 1",
            owner: "landlord_a",
            floors: 2,
            units: [
                UnitDef(
                    id: "apt_1",
                    kind: Apartment,
                    name: "Wohnung 1",
                    rooms: [
                        RoomDef(
                            id: "room_ground",
                            kind: "living",
                            floor: 0,
                            rect: GridRect(x: 0, y: 0, w: 8, h: 8),
                            access: HouseholdOnly,
                            capacity: 4,
                        ),
                        RoomDef(
                            id: "room_upper",
                            kind: "bedroom",
                            floor: 1,
                            rect: GridRect(x: 0, y: 0, w: 8, h: 8),
                            access: HouseholdOnly,
                            capacity: 2,
                        ),
                    ],
                ),
                UnitDef(
                    id: "shop_bakery",
                    kind: Shop,
                    name: "Bäckerei",
                    rooms: [
                        RoomDef(
                            id: "bakery_floor",
                            kind: "shop_floor",
                            floor: 0,
                            rect: GridRect(x: 8, y: 0, w: 8, h: 8),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday],
                                open_minute: 420,
                                close_minute: 1080,
                            )),
                            capacity: 10,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: [
        OutdoorZoneDef(
            id: "street_main",
            kind: Street,
            rect: GridRect(x: 0, y: 8, w: 16, h: 8),
        ),
    ],
    outside_world: [
        AbstractPlaceDef(
            id: "outside_work",
            name: "Gewerbegebiet",
            kind: "workplace",
        ),
    ],
    portals: [
        PortalDef(
            a: "room_ground",
            b: "room_upper",
            kind: Stairs,
            position: Some((2.0, 2.0)),
        ),
        PortalDef(
            a: "room_ground",
            b: "street_main",
            kind: Door(lockable: true),
            position: Some((2.0, 4.0)),
        ),
        PortalDef(
            a: "bakery_floor",
            b: "street_main",
            kind: Door(lockable: true),
            position: Some((6.0, 4.0)),
        ),
        PortalDef(
            a: "street_main",
            b: "outside_work",
            kind: Tram(minutes: 20),
        ),
    ],
)
"#;

    fn load_fixture() -> Registry {
        let mut reg = Registry::default();
        reg.load_district_str(FIXTURE_DISTRICT_RON)
            .expect("Fixture-Viertel muss gültig sein");
        reg
    }

    #[test]
    fn fixture_loads_and_assigns_deterministic_place_ids() {
        let reg = load_fixture();
        let layout = reg.district_layout("test_district").unwrap();
        assert_eq!(layout.graph().node_count(), 5);

        // Alphabetische Reihenfolge bestimmt die PlaceId.
        assert_eq!(
            reg.place_id("test_district", "bakery_floor"),
            Some(PlaceId(0))
        );
        assert_eq!(
            reg.place_id("test_district", "outside_work"),
            Some(PlaceId(1))
        );
        assert_eq!(
            reg.place_id("test_district", "room_ground"),
            Some(PlaceId(2))
        );
        assert_eq!(
            reg.place_id("test_district", "room_upper"),
            Some(PlaceId(3))
        );
        assert_eq!(
            reg.place_id("test_district", "street_main"),
            Some(PlaceId(4))
        );
    }

    #[test]
    fn multiple_districts_get_disjoint_place_ids_in_registry() {
        let mut reg = load_fixture();
        let mut second = base_district();
        second.id = "second_district".into();
        reg.insert_district(second).unwrap();

        // Erstes Viertel belegt PlaceId(0..5), zweites Viertel beginnt bei PlaceId(5).
        assert_eq!(
            reg.place_id("test_district", "street_main"),
            Some(PlaceId(4))
        );
        assert_eq!(
            reg.place_id("second_district", "bakery_floor"),
            Some(PlaceId(5))
        );
        assert_eq!(
            reg.place_id("second_district", "street_main"),
            Some(PlaceId(9))
        );
    }

    #[test]
    fn route_costs_match_door_stairs_and_tram() {
        let reg = load_fixture();
        let layout = reg.district_layout("test_district").unwrap();

        let room_ground = layout.place_id("room_ground").unwrap();
        let room_upper = layout.place_id("room_upper").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let outside = layout.place_id("outside_work").unwrap();

        let mut ctx = AccessContext::default();
        ctx.household_units.insert("apt_1".into());

        // Treppe: gleicher Mittelpunkt (2, 2), 1 Stockwerk = 6,5 m Lauflänge
        // (STAIR_PATH_METERS_PER_FLOOR) bei 60 % Tempo: 6,5 * (16 / 0,6) = 173 Ticks.
        let stairs_route = layout.find_route(room_ground, room_upper, &ctx).unwrap();
        assert_eq!(stairs_route.places, vec![room_ground, room_upper]);
        assert_eq!(stairs_route.cost_ticks, 173);

        // Tür: room_ground Zentrum (2, 2) -> Tür (2, 4) = 2,0 m,
        // Tür (2, 4) -> street_main Zentrum (4, 6) = sqrt(8) m.
        // Gesamt: (2 + sqrt(8)) * 16 = 77,25 -> 77 Ticks.
        let door_route = layout.find_route(room_ground, street, &ctx).unwrap();
        assert_eq!(door_route.places, vec![room_ground, street]);
        assert_eq!(door_route.cost_ticks, walk_cost_ticks(2.0 + 8.0_f64.sqrt()));

        // Tram: 20 Spielminuten = 20 * 120 = 2400 Ticks.
        let tram_route = layout.find_route(street, outside, &ctx).unwrap();
        assert_eq!(tram_route.places, vec![street, outside]);
        assert_eq!(tram_route.cost_ticks, 2400);

        // Kombinierte Route: OG -> EG (173) -> Straße (77) -> Außenwelt (2400).
        let full = layout.find_route(room_upper, outside, &ctx).unwrap();
        assert_eq!(full.places, vec![room_upper, room_ground, street, outside]);
        assert_eq!(full.cost_ticks, 173 + door_route.cost_ticks + 2400);
    }

    #[test]
    fn access_rules_and_opening_hours_filter_routes() {
        let reg = load_fixture();
        let layout = reg.district_layout("test_district").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let room_ground = layout.place_id("room_ground").unwrap();
        let bakery = layout.place_id("bakery_floor").unwrap();

        // Fremder Agent darf nicht in fremde Wohnung (HouseholdOnly).
        let stranger = AccessContext {
            time: Some(SimTime::at(0, 10, 0)), // Montag 10:00
            ..Default::default()
        };
        assert!(layout.find_route(street, room_ground, &stranger).is_none());

        // Bäckerei am Montag um 10:00 offen, um 20:00 geschlossen, am Sonntag geschlossen.
        assert!(layout.find_route(street, bakery, &stranger).is_some());

        let evening = AccessContext {
            time: Some(SimTime::at(0, 20, 0)), // Montag 20:00
            ..Default::default()
        };
        assert!(layout.find_route(street, bakery, &evening).is_none());

        let sunday = AccessContext {
            time: Some(SimTime::at(6, 10, 0)), // Sonntag 10:00
            ..Default::default()
        };
        assert!(layout.find_route(street, bakery, &sunday).is_none());

        // Bäckerei-Personal darf auch außerhalb der Öffnungszeiten hinein.
        let mut baker = evening;
        baker.staff_places.insert("shop_bakery".into());
        assert!(layout.find_route(street, bakery, &baker).is_some());

        // Dynamisch abgeschlossener Raum sperrt Zugang, Schlüssel hebt Sperre auf.
        let mut locked = stranger.clone();
        locked.locked_places.insert(bakery);
        assert!(layout.find_route(street, bakery, &locked).is_none());
        locked.unlocked_places.insert(bakery);
        assert!(layout.find_route(street, bakery, &locked).is_some());
    }

    /// Issue #54, Entwurf 1.9, 13.2: Ein Fremder, der schon in der Wohnung
    /// steht (Handwerker nach dem Auftrag), darf sich in ihr bewegen und sie
    /// verlassen, aber nicht hinein und dort nichts Neues beginnen.
    #[test]
    fn household_only_allows_move_out_from_inside() {
        let reg = load_fixture();
        let layout = reg.district_layout("test_district").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let ground = layout.place_id("room_ground").unwrap();
        let upper = layout.place_id("room_upper").unwrap();
        let stranger = |inside: PlaceId, purpose: AccessPurpose| AccessContext {
            inside: Some(inside),
            purpose,
            ..Default::default()
        };
        // Von innen: weiter in den nächsten Raum und hinaus auf die Straße.
        assert!(layout.can_enter(ground, &stranger(upper, AccessPurpose::Move)));
        let out = layout
            .find_route(upper, street, &stranger(upper, AccessPurpose::Move))
            .expect("Weg hinaus");
        assert_eq!(out.places, vec![upper, ground, street]);
        // Von außen: nicht hinein, auch nicht als Weg.
        assert!(!layout.can_enter(ground, &stranger(street, AccessPurpose::Move)));
        assert!(
            layout
                .find_route(street, upper, &stranger(street, AccessPurpose::Move))
                .is_none()
        );
        // Drin, aber Neues beginnen: verboten, auch im eigenen Raum.
        assert!(!layout.can_enter(ground, &stranger(upper, AccessPurpose::Activity)));
        assert!(!layout.can_enter(upper, &stranger(upper, AccessPurpose::Activity)));
        // Ohne `inside` wie bisher kein Zugang.
        assert!(!layout.can_enter(ground, &AccessContext::default()));
    }

    /// Testviertel mit einem zweiten Verkaufsraum hinter der Bäckerei (nur
    /// über `bakery_floor` erreichbar) und Kundenfenstern am Montag
    /// 07:00–13:00, letzter Einlass 12:45 (Issue #51).
    fn two_room_shop() -> (Registry, CustomerHours) {
        let text = FIXTURE_DISTRICT_RON
            .replace(
                r#"                            capacity: 10,
                        ),
                    ],"#,
                r#"                            capacity: 10,
                        ),
                        RoomDef(
                            id: "bakery_back",
                            kind: "shop_floor",
                            floor: 0,
                            rect: GridRect(x: 16, y: 0, w: 8, h: 8),
                            access: Public,
                            opening_hours: Some(OpeningHours(open_minute: 420, close_minute: 1080)),
                            capacity: 10,
                        ),
                    ],"#,
            )
            .replace(
                r#"    portals: ["#,
                r#"    portals: [
        PortalDef(a: "bakery_floor", b: "bakery_back", kind: Passage, position: Some((8.0, 4.0))),"#,
            );
        let mut reg = Registry::default();
        reg.load_district_str(&text).unwrap();
        let layout = reg.district_layout("test_district").unwrap();
        let window = CustomerWindow {
            opens: SimTime::at(0, 7, 0),
            last_entry: SimTime::at(0, 12, 45),
            closes: SimTime::at(0, 13, 0),
        };
        let mut hours = CustomerHours::default();
        for key in ["bakery_floor", "bakery_back"] {
            let place = layout.place_id(key).unwrap();
            hours.unit_of.insert(place, 0);
            hours
                .windows
                .insert(place, BTreeMap::from([(0, vec![window])]));
        }
        (reg, hours)
    }

    /// Das Zugangsprädikat mit drei Fällen (Entwurf #51, 1.3): von außen bis
    /// zum letzten Einlass, innerhalb der Einheit bewegen immer, Neues
    /// beginnen bis Ladenschluss; Tage ohne Fenster sind zu, Orte ohne
    /// Fenster folgen der alten Regel.
    #[test]
    fn customer_hours_admit_by_origin_and_purpose() {
        use AccessPurpose::{Activity, Move};
        let (reg, hours) = two_room_shop();
        let layout = reg.district_layout("test_district").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let floor = layout.place_id("bakery_floor").unwrap();
        let back = layout.place_id("bakery_back").unwrap();
        let at = |h, m| SimTime::at(0, h, m);

        // Von außen: ab Öffnung bis vor dem letzten Einlass, egal wozu.
        for purpose in [Move, Activity] {
            assert_eq!(
                hours.admits(floor, at(6, 59), Some(street), purpose),
                Some(false)
            );
            assert_eq!(
                hours.admits(floor, at(7, 0), Some(street), purpose),
                Some(true)
            );
            assert_eq!(
                hours.admits(floor, at(12, 44), Some(street), purpose),
                Some(true)
            );
            assert_eq!(
                hours.admits(floor, at(12, 45), Some(street), purpose),
                Some(false)
            );
            assert_eq!(hours.admits(floor, at(12, 45), None, purpose), Some(false));
        }
        // Drin: Bewegen immer, auch nachts und in den zweiten Raum.
        assert_eq!(hours.admits(back, at(20, 0), Some(floor), Move), Some(true));
        assert_eq!(
            hours.admits(floor, at(20, 0), Some(floor), Move),
            Some(true)
        );
        assert_eq!(
            hours.admits(back, SimTime::at(3, 2, 0), Some(floor), Move),
            Some(true)
        );
        // Drin: Neues bis Ladenschluss.
        assert_eq!(
            hours.admits(floor, at(12, 59), Some(back), Activity),
            Some(true)
        );
        assert_eq!(
            hours.admits(floor, at(13, 0), Some(back), Activity),
            Some(false)
        );
        // Tag ohne Fenster: zu (K7), von außen wie von drinnen.
        assert_eq!(
            hours.admits(floor, SimTime::at(1, 10, 0), Some(street), Move),
            Some(false)
        );
        assert_eq!(
            hours.admits(floor, SimTime::at(1, 10, 0), Some(floor), Activity),
            Some(false)
        );
        // Kein Verkaufsraum eines Betriebs: alte Regel.
        assert_eq!(hours.admits(street, at(10, 0), Some(floor), Activity), None);
        assert!(!hours.is_empty());
        assert!(CustomerHours::default().is_empty());
    }

    /// `can_enter` liest das Kundenfenster nur für Kundschaft mit Uhrzeit;
    /// Personal, Sperren und Orte ohne Betrieb bleiben wie bisher, ohne
    /// Kundenfenster gelten die Öffnungszeiten.
    #[test]
    fn can_enter_uses_customer_hours_only_for_customers() {
        let (reg, hours) = two_room_shop();
        let layout = reg.district_layout("test_district").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let floor = layout.place_id("bakery_floor").unwrap();
        let ctx = |time: SimTime, with_hours: bool| AccessContext {
            time: Some(time),
            customer_hours: with_hours.then(|| Arc::new(hours.clone())),
            inside: Some(street),
            ..Default::default()
        };
        let afternoon = SimTime::at(0, 15, 0);
        // Ohne Kundenfenster: Öffnungszeiten (07–18).
        assert!(layout.can_enter(floor, &ctx(afternoon, false)));
        // Mit Kundenfenster: nach 13:00 zu.
        assert!(!layout.can_enter(floor, &ctx(afternoon, true)));
        assert!(layout.can_enter(floor, &ctx(SimTime::at(0, 10, 0), true)));
        // Ohne Uhrzeit (Wege) gilt keine Uhr.
        let mut static_ctx = ctx(afternoon, true);
        static_ctx.time = None;
        assert!(layout.can_enter(floor, &static_ctx));
        // Personal ignoriert das Fenster, aber nicht die Sperre.
        let mut staff = ctx(afternoon, true);
        staff.staff_places.insert("shop_bakery".into());
        assert!(layout.can_enter(floor, &staff));
        staff.locked_places.insert(floor);
        assert!(!layout.can_enter(floor, &staff));
        // Ort ohne Fenster: unverändert.
        assert!(layout.can_enter(street, &ctx(afternoon, true)));
        // `can_enter_from`: drin bewegen, egal was `inside` sagt.
        assert!(layout.can_enter_from(floor, floor, &ctx(afternoon, true)));
    }

    /// Wegsuche je Kante mit dem Startort der Kante (W7): Nach Ladenschluss
    /// kommt man durch den zweiten Verkaufsraum hinaus, aber nicht hinein.
    #[test]
    fn routes_check_each_edge_from_its_start() {
        let (reg, hours) = two_room_shop();
        let layout = reg.district_layout("test_district").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let back = layout.place_id("bakery_back").unwrap();
        let night = AccessContext {
            time: Some(SimTime::at(0, 20, 0)),
            customer_hours: Some(Arc::new(hours)),
            ..Default::default()
        };
        let out = layout.find_route(back, street, &night).unwrap();
        assert_eq!(out.places.len(), 3, "{out:?}");
        assert!(layout.find_route(street, back, &night).is_none());
    }

    #[test]
    fn overnight_opening_hours_check_previous_weekday_after_midnight() {
        // Kneipe nur freitags 20:00–02:00 geöffnet (Tag 4 = Freitag, Tag 5 = Samstag).
        let bar_hours = OpeningHours {
            days: vec![Weekday::Friday],
            open_minute: 20 * 60,
            close_minute: 2 * 60,
        };
        // Freitag 01:00 gehört zu Donnerstag -> geschlossen.
        assert!(!bar_hours.is_open(SimTime::at(4, 1, 0)));
        // Freitag 20:00 und 23:30 -> geöffnet.
        assert!(bar_hours.is_open(SimTime::at(4, 20, 0)));
        assert!(bar_hours.is_open(SimTime::at(4, 23, 30)));
        // Samstag 01:00 gehört zur Freitagsöffnung -> geöffnet.
        assert!(bar_hours.is_open(SimTime::at(5, 1, 0)));
        // Samstag 02:00 -> geschlossen.
        assert!(!bar_hours.is_open(SimTime::at(5, 2, 0)));
    }

    #[test]
    fn staff_and_household_access_work_on_places_without_unit() {
        let mut def = base_district();
        def.outside_world[0].access = AccessRule::StaffOnly;
        def.outdoor.push(OutdoorZoneDef {
            id: "private_courtyard".into(),
            kind: OutdoorZoneKind::Courtyard,
            rect: GridRect::new(16, 0, 8, 8),
            access: AccessRule::HouseholdOnly,
            opening_hours: None,
            capacity: 8,
            objects: Vec::new(),
        });
        def.portals.push(PortalDef {
            a: "street_main".into(),
            b: "private_courtyard".into(),
            kind: PortalKind::Passage,
            position: Some((8.0, 4.0)),
        });

        let layout = DistrictLayout::compile(&def).unwrap();
        let street = layout.place_id("street_main").unwrap();
        let outside = layout.place_id("outside_work").unwrap();
        let courtyard = layout.place_id("private_courtyard").unwrap();

        let empty = AccessContext::default();
        assert!(layout.find_route(street, outside, &empty).is_none());
        assert!(layout.find_route(street, courtyard, &empty).is_none());

        let mut allowed = AccessContext::default();
        allowed.staff_places.insert("outside_work".into());
        allowed.household_units.insert("private_courtyard".into());
        assert!(layout.find_route(street, outside, &allowed).is_some());
        assert!(layout.find_route(street, courtyard, &allowed).is_some());
    }

    #[test]
    fn homeless_only_admits_homeless_and_staff_but_not_households() {
        // `HomelessOrLacking` (Issue #52) ohne Mangel der Wohnung
        // (`home_lacking` leer) gilt wie `HomelessOnly`; die Fälle mit Mangel
        // prüft `can_enter_homeless_or_lacking`.
        let lacking: AccessRule = ron::from_str(
            r#"HomelessOrLacking(stay: [(tag: "sleep_place", per_member: true)],
                                 pass: [(tag: "toilet")])"#,
        )
        .unwrap();
        assert_eq!(
            lacking,
            AccessRule::HomelessOrLacking {
                stay: vec![HomeNeed {
                    tag: "sleep_place".into(),
                    per_member: true
                }],
                pass: vec![HomeNeed {
                    tag: "toilet".into(),
                    per_member: false
                }],
            }
        );
        for rule in [AccessRule::HomelessOnly, lacking] {
            let mut def = base_district();
            def.outdoor.push(OutdoorZoneDef {
                id: "shelter_yard".into(),
                kind: OutdoorZoneKind::Courtyard,
                rect: GridRect::new(16, 0, 8, 8),
                access: rule.clone(),
                opening_hours: None,
                capacity: 8,
                objects: Vec::new(),
            });
            def.portals.push(PortalDef {
                a: "street_main".into(),
                b: "shelter_yard".into(),
                kind: PortalKind::Passage,
                position: Some((8.0, 4.0)),
            });
            let layout = DistrictLayout::compile(&def).unwrap();
            let street = layout.place_id("street_main").unwrap();
            let shelter = layout.place_id("shelter_yard").unwrap();

            // Ohne Haushalt: wohnungslos, darf hinein.
            let homeless = AccessContext::default();
            assert!(homeless.is_homeless());
            assert!(layout.find_route(street, shelter, &homeless).is_some());

            // Mit eigener Wohnung nicht.
            let mut housed = AccessContext::default();
            housed.household_units.insert("flat_1".into());
            assert!(!housed.is_homeless());
            assert!(!layout.can_enter(shelter, &housed));
            assert!(layout.find_route(street, shelter, &housed).is_none());

            // Personal (z. B. Sozialarbeit) auch mit Wohnung.
            let mut staff = housed.clone();
            staff.staff_places.insert("shelter_yard".into());
            assert!(layout.find_route(street, shelter, &staff).is_some());
        }
    }

    fn base_district() -> DistrictDef {
        ron::from_str(FIXTURE_DISTRICT_RON).unwrap()
    }

    /// Entwurf #52, 7.2 (Kriterium 6): Tabelle über `stay`/`pass`,
    /// `Move`/`Activity` und den Ort, von dem aus betreten wird. Schlafsaal
    /// `stay: sleep_place (je Mitglied)`, `pass: toilet, shower`; Notbad
    /// `stay: toilet, shower`; Straße ↔ Schlafsaal ↔ Notbad.
    #[test]
    fn can_enter_homeless_or_lacking() {
        let need = |tag: &str, per_member| HomeNeed {
            tag: tag.into(),
            per_member,
        };
        let mut def = base_district();
        for (id, x, rule) in [
            (
                "dorm",
                16,
                AccessRule::HomelessOrLacking {
                    stay: vec![need("sleep_place", true)],
                    pass: vec![need("toilet", false), need("shower", false)],
                },
            ),
            (
                "bath",
                24,
                AccessRule::HomelessOrLacking {
                    stay: vec![need("toilet", false), need("shower", false)],
                    pass: Vec::new(),
                },
            ),
        ] {
            def.outdoor.push(OutdoorZoneDef {
                id: id.into(),
                kind: OutdoorZoneKind::Courtyard,
                rect: GridRect::new(x, 0, 8, 8),
                access: rule,
                opening_hours: None,
                capacity: 8,
                objects: Vec::new(),
            });
        }
        for (a, b) in [("street_main", "dorm"), ("dorm", "bath")] {
            def.portals.push(PortalDef {
                a: a.into(),
                b: b.into(),
                kind: PortalKind::Passage,
                position: Some((8.0, 4.0)),
            });
        }
        let layout = DistrictLayout::compile(&def).unwrap();
        let street = layout.place_id("street_main").unwrap();
        let dorm = layout.place_id("dorm").unwrap();
        let bath = layout.place_id("bath").unwrap();
        let ctx = |lacking: &[&str], purpose| {
            let mut c = AccessContext {
                purpose,
                home_lacking: lacking.iter().map(|t| (*t).to_owned()).collect(),
                ..AccessContext::default()
            };
            c.household_units.insert("flat_1".into());
            c
        };
        use AccessPurpose::{Activity, Move};
        // (Mangel, von, nach, Zweck, erwartet)
        let table: &[(&[&str], PlaceId, PlaceId, AccessPurpose, bool)] = &[
            // Heile Wohnung: weder hinein noch etwas beginnen.
            (&[], street, dorm, Move, false),
            (&[], street, dorm, Activity, false),
            (&[], dorm, bath, Activity, false),
            // Hinaus und innerhalb der Notunterkunft geht immer (Reparatur,
            // Wegzug), Neues beginnen nicht.
            (&[], bath, dorm, Move, true),
            (&[], dorm, bath, Move, true),
            (&[], bath, dorm, Activity, false),
            (&[], dorm, street, Move, true),
            // Bett fehlt: Schlafsaal ja, Notbad nur als Weg aus dem Schlafsaal.
            (&["sleep_place"], street, dorm, Move, true),
            (&["sleep_place"], street, dorm, Activity, true),
            (&["sleep_place"], dorm, bath, Move, true),
            (&["sleep_place"], dorm, bath, Activity, false),
            // Dusche kaputt: durch den Schlafsaal ins Notbad, dort duschen,
            // im Schlafsaal nichts beginnen (keine Betten).
            (&["shower"], street, dorm, Move, true),
            (&["shower"], street, dorm, Activity, false),
            (&["shower"], bath, dorm, Activity, false),
            (&["shower"], dorm, bath, Move, true),
            (&["shower"], dorm, bath, Activity, true),
            // Toilette kaputt: wie Dusche.
            (&["toilet"], street, dorm, Move, true),
            (&["toilet"], dorm, bath, Activity, true),
            // Ein Mangel, den keine Regel nennt, öffnet nichts.
            (&["water"], street, dorm, Move, false),
            (&["water"], dorm, bath, Activity, false),
        ];
        for &(lacking, from, to, purpose, expected) in table {
            assert_eq!(
                layout.can_enter_from(from, to, &ctx(lacking, purpose)),
                expected,
                "{lacking:?} {from:?} → {to:?} {purpose:?}"
            );
        }
        // Wege: Mit kaputter Dusche führt einer bis ins Notbad, ohne Mangel
        // keiner; aus dem Notbad heraus immer.
        assert!(
            layout
                .find_route(street, bath, &ctx(&["shower"], Move))
                .is_some()
        );
        assert!(layout.find_route(street, bath, &ctx(&[], Move)).is_none());
        assert!(layout.find_route(bath, street, &ctx(&[], Move)).is_some());
        // Ohne Haushalt und als Personal wie bisher, für beide Zwecke.
        for purpose in [Move, Activity] {
            let homeless = AccessContext {
                purpose,
                ..AccessContext::default()
            };
            assert!(layout.can_enter_from(street, dorm, &homeless));
            assert!(layout.can_enter_from(dorm, bath, &homeless));
            let mut staff = ctx(&[], purpose);
            staff.staff_places.insert("bath".into());
            assert!(layout.can_enter_from(street, bath, &staff));
        }
    }

    #[test]
    fn rejects_duplicate_place_id() {
        let mut def = base_district();
        def.outdoor.push(OutdoorZoneDef {
            id: "room_ground".into(),
            kind: OutdoorZoneKind::Sidewalk,
            rect: GridRect::new(20, 0, 4, 4),
            access: AccessRule::Public,
            opening_hours: None,
            capacity: 10,
            objects: Vec::new(),
        });
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(matches!(
            err,
            ContentError::DuplicateId { kind: "place", ref id } if id == "room_ground"
        ));
    }

    #[test]
    fn rejects_duplicate_building_and_unit_ids_and_cross_scope_collision() {
        let mut def = base_district();
        def.buildings.push(BuildingDef {
            id: "house_a".into(),
            name: "Duplikat".into(),
            address: String::new(),
            owner: String::new(),
            floors: 1,
            heat_loss_per_hour: None,
            units: vec![],
        });
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(matches!(
            err,
            ContentError::DuplicateId { kind: "building", ref id } if id == "house_a"
        ));

        let mut def2 = base_district();
        def2.buildings[0].units.push(UnitDef {
            id: "apt_1".into(),
            kind: UnitKind::Apartment,
            name: String::new(),
            rooms: vec![],
            occupancy: None,
            business: None,
            start: HouseholdStartDef::default(),
            rent: None,
        });
        let err2 = DistrictLayout::compile(&def2).unwrap_err();
        assert!(matches!(
            err2,
            ContentError::DuplicateId { kind: "unit", ref id } if id == "apt_1"
        ));

        // Einheit mit derselben ID wie ein Gebäude wird abgelehnt (disjunkte Namensräume).
        let mut def3 = base_district();
        def3.buildings[0].units.push(UnitDef {
            id: "house_a".into(),
            kind: UnitKind::Common,
            name: String::new(),
            rooms: vec![],
            occupancy: None,
            business: None,
            start: HouseholdStartDef::default(),
            rent: None,
        });
        let err3 = DistrictLayout::compile(&def3).unwrap_err();
        assert!(matches!(
            err3,
            ContentError::DuplicateId { kind: "unit", ref id } if id == "house_a"
        ));
    }

    #[test]
    fn rejects_unknown_portal_endpoint() {
        let mut def = base_district();
        def.portals.push(PortalDef {
            a: "street_main".into(),
            b: "does_not_exist".into(),
            kind: PortalKind::Passage,
            position: None,
        });
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(matches!(err, ContentError::Invalid { ref id, .. } if id == "does_not_exist"));
    }

    #[test]
    fn rejects_self_loop_portal() {
        let mut def = base_district();
        def.portals.push(PortalDef {
            a: "street_main".into(),
            b: "street_main".into(),
            kind: PortalKind::Passage,
            position: None,
        });
        assert!(DistrictLayout::compile(&def).is_err());
    }

    #[test]
    fn rejects_invalid_portal_positions() {
        for bad_pos in [(f32::INFINITY, 0.0), (f32::NAN, 1.0), (1e30, 0.0)] {
            let mut def = base_district();
            def.portals[1].position = Some(bad_pos);
            assert!(
                DistrictLayout::compile(&def).is_err(),
                "Portal-Position {bad_pos:?} muss abgelehnt werden"
            );
        }
    }

    #[test]
    fn rejects_invalid_building_floors_and_portal_floor_mismatches() {
        // floors == 0
        let mut def_zero = base_district();
        def_zero.buildings[0].floors = 0;
        assert!(DistrictLayout::compile(&def_zero).is_err());

        // Raum auf Etage 7 in einem 2-geschossigen Gebäude
        let mut def_high = base_district();
        def_high.buildings[0].units[0].rooms[1].floor = 7;
        assert!(DistrictLayout::compile(&def_high).is_err());

        // Tür zwischen verschiedenen Stockwerken
        let mut def_door = base_district();
        def_door.portals[0].kind = PortalKind::Door { lockable: false };
        assert!(DistrictLayout::compile(&def_door).is_err());

        // Treppe innerhalb desselben Stockwerks
        let mut def_stairs = base_district();
        def_stairs.portals[1].kind = PortalKind::Stairs;
        assert!(DistrictLayout::compile(&def_stairs).is_err());
    }

    #[test]
    fn rejects_overlapping_rects_on_same_floor() {
        let mut def = base_district();
        // bakery_floor (bisher x=8..16) auf x=6..14 verschoben -> überlappt mit room_ground (0..8).
        def.buildings[0].units[1].rooms[0].rect = GridRect::new(6, 0, 8, 8);
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(
            matches!(err, ContentError::Invalid { ref reason, .. } if reason.contains("überlappt"))
        );
    }

    #[test]
    fn rejects_zero_size_rect() {
        let mut def = base_district();
        def.buildings[0].units[0].rooms[0].rect = GridRect::new(0, 0, 0, 8);
        assert!(DistrictLayout::compile(&def).is_err());
    }

    #[test]
    fn rejects_unreachable_room_from_street() {
        let mut def = base_district();
        def.buildings[0].units[0].rooms.push(RoomDef {
            id: "isolated_room".into(),
            kind: "cellar".into(),
            floor: -1,
            rect: GridRect::new(0, 0, 8, 8),
            access: AccessRule::Public,
            opening_hours: None,
            capacity: 2,
            heat_loss_per_hour: None,
            objects: Vec::new(),
        });
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(matches!(
            err,
            ContentError::Invalid { ref id, ref reason }
                if id == "isolated_room" && reason.contains("nicht erreichbar")
        ));
    }

    /// Raumklima (2.7): Wärmeverlust von Gebäude und Raum liegt in
    /// `[0, MAX_CLIMATE_RATE_PER_HOUR]`; beide Befunde werden gemeldet.
    #[test]
    fn rejects_invalid_heat_loss() {
        let mut def = base_district();
        def.buildings[0].heat_loss_per_hour = Some(0.08);
        def.buildings[0].units[0].rooms[0].heat_loss_per_hour = Some(0.0);
        DistrictLayout::compile(&def).unwrap();

        def.buildings[0].heat_loss_per_hour = Some(-0.1);
        def.buildings[0].units[0].rooms[0].heat_loss_per_hour = Some(f32::INFINITY);
        let mut issues = Issues::default();
        DistrictLayout::compile_checked(&def, 0, &mut issues);
        let messages: Vec<String> = issues.0.iter().map(|i| i.error.to_string()).collect();
        assert_eq!(messages.len(), 2, "{messages:#?}");
        assert!(
            messages.iter().all(|m| m.contains("Wärmeverlust")),
            "{messages:#?}"
        );
        assert!(messages[0].contains("house_a"), "{messages:#?}");
    }

    #[test]
    fn rejects_district_without_street() {
        let mut def = base_district();
        def.outdoor[0].kind = OutdoorZoneKind::Sidewalk;
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(
            matches!(err, ContentError::Invalid { ref reason, .. } if reason.contains("keine Straße"))
        );
    }

    #[test]
    fn rejects_invalid_opening_hours_and_zero_tram_minutes() {
        let mut def = base_district();
        def.buildings[0].units[1].rooms[0].opening_hours = Some(OpeningHours {
            days: vec![],
            open_minute: 600,
            close_minute: 600,
        });
        assert!(DistrictLayout::compile(&def).is_err());

        let mut def2 = base_district();
        def2.portals[3].kind = PortalKind::Tram { minutes: 0 };
        assert!(DistrictLayout::compile(&def2).is_err());
    }

    #[test]
    fn rejects_non_tram_portal_to_outside_world() {
        let mut def = base_district();
        def.portals[3].kind = PortalKind::Sidewalk;
        assert!(DistrictLayout::compile(&def).is_err());
    }

    #[test]
    fn placed_objects_are_compiled_with_their_place() {
        let mut def = base_district();
        def.buildings[0].units[0].rooms[0].objects = vec![
            PlacedObjectDef {
                id: "obj_stove".into(),
                object_type: "stove".into(),
                condition: None,
                broken: None,
                pose: None,
            },
            PlacedObjectDef {
                id: "obj_bed".into(),
                object_type: "bed".into(),
                condition: Some(40),
                broken: Some(true),
                pose: None,
            },
        ];
        def.outdoor[0].objects = vec![PlacedObjectDef {
            id: "obj_bench".into(),
            object_type: "sofa".into(),
            condition: None,
            broken: None,
            pose: None,
        }];
        let layout = DistrictLayout::compile(&def).unwrap();
        let room = layout.place_id("room_ground").unwrap();
        let street = layout.place_id("street_main").unwrap();
        let got: Vec<_> = layout
            .placed_objects()
            .iter()
            .map(|o| (o.key.as_str(), o.object_type.as_str(), o.place))
            .collect();
        // Nach Schlüssel sortiert, unabhängig von der Reihenfolge in der Datei.
        assert_eq!(
            got,
            [
                ("obj_bed", "bed", room),
                ("obj_bench", "sofa", street),
                ("obj_stove", "stove", room),
            ]
        );
        // Startzustand wird durchgereicht (Issue #54).
        let start: Vec<_> = layout
            .placed_objects()
            .iter()
            .map(|o| (o.condition, o.broken))
            .collect();
        assert_eq!(start, [(Some(40), Some(true)), (None, None), (None, None)]);
    }

    #[test]
    fn rejects_duplicate_object_id() {
        let mut def = base_district();
        let obj = PlacedObjectDef {
            id: "obj_x".into(),
            object_type: "bed".into(),
            condition: None,
            broken: None,
            pose: None,
        };
        def.buildings[0].units[0].rooms[0].objects = vec![obj.clone()];
        def.buildings[0].units[0].rooms[1].objects = vec![obj];
        let err = DistrictLayout::compile(&def).unwrap_err();
        assert!(matches!(
            err,
            ContentError::DuplicateId { kind: "object", ref id } if id == "obj_x"
        ));
    }

    #[test]
    fn rejects_invalid_occupancy() {
        let mut def = base_district();
        def.buildings[0].units[0].occupancy = Some(Occupancy::Household {
            members: vec!["baker".into()],
        });
        assert!(DistrictLayout::compile(&def).is_ok());

        // Nur Wohnungen haben eine Belegung.
        let mut shop = base_district();
        shop.buildings[0].units[1].occupancy = Some(Occupancy::Vacant);
        assert!(DistrictLayout::compile(&shop).is_err());

        for members in [vec![], vec![" ".to_owned()]] {
            let mut bad = base_district();
            bad.buildings[0].units[0].occupancy = Some(Occupancy::Household { members });
            assert!(DistrictLayout::compile(&bad).is_err());
        }
    }

    /// Issue #55: Miete nur bei Wohnungen, nicht negativ.
    #[test]
    fn rent_rejected_on_non_apartment() {
        let mut def = base_district();
        def.buildings[0].units[0].rent = Some(Money::from_euros(162));
        assert!(DistrictLayout::compile(&def).is_ok());
        def.buildings[0].units[0].rent = Some(Money::ZERO);
        assert!(DistrictLayout::compile(&def).is_ok());

        let mut shop = base_district();
        shop.buildings[0].units[1].rent = Some(Money::from_euros(100));
        let err = DistrictLayout::compile(&shop).unwrap_err().to_string();
        assert!(err.contains("shop_bakery"), "{err}");
        assert!(err.contains("nur bei Wohnungen"), "{err}");

        let mut negative = base_district();
        negative.buildings[0].units[0].rent = Some(Money(-1));
        let err = DistrictLayout::compile(&negative).unwrap_err().to_string();
        assert!(err.contains("apt_1"), "{err}");
        assert!(err.contains("darf nicht negativ sein"), "{err}");
    }

    /// Issue #55: Die Grundfläche zählt die Raum-Rechtecke aller Stockwerke.
    #[test]
    fn floor_cells_sum_rooms_of_all_floors() {
        let def = base_district();
        // Zwei Räume zu 8 × 8 Zellen, Erdgeschoss und erster Stock.
        assert_eq!(def.buildings[0].units[0].floor_cells(), 128);
        assert_eq!(def.buildings[0].units[1].floor_cells(), 64);
        let mut empty = def.buildings[0].units[0].clone();
        empty.rooms.clear();
        assert_eq!(empty.floor_cells(), 0);
    }

    /// Notiz 0035: Posen stehen im RON in Metern, intern in ganzen mm.
    #[test]
    fn pose_reads_meters_as_mm() {
        let pose: PoseDef = ron::from_str("PoseDef(x: 1.5, y: -0.35, rot: 90)").unwrap();
        assert_eq!(pose, PoseDef::new(1_500, -350, 90));
        let text = ron::to_string(&pose).unwrap();
        assert_eq!(ron::from_str::<PoseDef>(&text).unwrap(), pose);
        // Ganzzahlige Literale und fehlende Drehung.
        let pose: PoseDef = ron::from_str("PoseDef(x: 4, y: 18.4)").unwrap();
        assert_eq!(pose, PoseDef::new(4_000, 18_400, 0));
        // Gerundet wie `city_graybox::coords::meters_to_mm`.
        let pose: PoseDef = ron::from_str("PoseDef(x: 0.0004, y: -0.0006)").unwrap();
        assert_eq!((pose.x_mm, pose.y_mm), (0, -1));
    }

    #[test]
    fn pose_rejects_non_finite() {
        for text in [
            "PoseDef(x: NaN, y: 1.0)",
            "PoseDef(x: inf, y: 1.0)",
            "PoseDef(x: 1.0, y: -inf)",
            "PoseDef(x: 1e9, y: 1.0)",
        ] {
            assert!(ron::from_str::<PoseDef>(text).is_err(), "{text}");
        }
    }

    fn with_pose(place: usize, pose: PoseDef) -> DistrictDef {
        let mut def = base_district();
        let mut stove = PlacedObjectDef::new("obj_stove", "stove");
        stove.pose = Some(pose);
        match place {
            0 => def.buildings[0].units[0].rooms[0].objects = vec![stove],
            1 => def.outdoor[0].objects = vec![stove],
            _ => def.outside_world[0].objects = vec![stove],
        }
        def
    }

    fn pose_error(def: &DistrictDef) -> String {
        match DistrictLayout::compile(def).unwrap_err() {
            ContentError::Invalid { id, reason } => {
                assert_eq!(id, "obj_stove");
                reason
            }
            other => panic!("unerwarteter Fehler {other}"),
        }
    }

    #[test]
    fn pose_rot_must_be_right_angle() {
        for rot in PoseDef::ROTATIONS {
            assert!(
                DistrictLayout::compile(&with_pose(0, PoseDef::new(2_000, 2_000, rot))).is_ok()
            );
        }
        let reason = pose_error(&with_pose(0, PoseDef::new(2_000, 2_000, 45)));
        assert!(reason.contains("45°"), "{reason}");
    }

    #[test]
    fn pose_only_for_places_with_rect() {
        // Außenzone ja, Außenwelt nein.
        assert!(DistrictLayout::compile(&with_pose(1, PoseDef::new(4_000, 6_000, 0))).is_ok());
        let reason = pose_error(&with_pose(2, PoseDef::new(0, 0, 0)));
        assert!(reason.contains("outside_work"), "{reason}");
    }

    #[test]
    fn pose_center_inside_rect() {
        // `room_ground`: x 0–4 m, y 0–4 m; der Rand gehört dazu.
        assert!(DistrictLayout::compile(&with_pose(0, PoseDef::new(4_000, 0, 0))).is_ok());
        let reason = pose_error(&with_pose(0, PoseDef::new(4_001, 2_000, 0)));
        assert!(reason.contains("außerhalb von `room_ground`"), "{reason}");
    }

    #[test]
    fn placed_object_keeps_pose() {
        let pose = PoseDef::new(1_500, 2_500, 270);
        let layout = DistrictLayout::compile(&with_pose(0, pose)).unwrap();
        let obj = &layout.placed_objects()[0];
        assert_eq!((obj.key.as_str(), obj.pose), ("obj_stove", Some(pose)));
        let plain = DistrictLayout::compile(&base_district()).unwrap();
        assert!(plain.placed_objects().iter().all(|o| o.pose.is_none()));
    }
}
