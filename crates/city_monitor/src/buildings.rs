//! Ansicht Gebäude: Einheiten mit Räumen und Objekten, Mängel mit Alter und
//! Auftragsstatus, Temperaturverlauf und die Ereigniskette vom Ausfall bis
//! „wieder warm“, dazu die Miet-Ereignisse der Einheit und die Erkältungen ihrer
//! Bewohner.
//!
//! Stände kommen aus der laufenden Simulation, Verlauf und Kette aus der
//! Aufzeichnung ([`History`]). Auftragsstatus ([`job_cell`]) und
//! Temperatur-Übergänge ([`temperature_crossings`]) rechnen ohne Welt.

use crate::contracts::{is_notable, rent_text};
use crate::economy::find_contract;
use crate::history::{History, SAMPLE_MINUTES, variant_name};
use crate::views::{
    agent_name, day_clock, known_name, object_label, place_name, placed_object_keys,
};
use city_content::{HEATING_TAG, Registry, StatusTrigger, UnitDef};
use city_core::{AgentId, ObjectId, PlaceId, SimTime};
use city_sim::craft::{Job, JobStatus};
use city_sim::maintenance::{
    Defect, DefectId, FailureOrigin, MaintenanceEventKind, MaintenanceRules, OwnerDirectory,
    RequeueCause, UnitIndex, UnitKey, WearCatalog,
};
use city_sim::{
    AccountId, ClimateRules, Households, ObjectIndex, ObjectState, PlaceIndex, RentEvent, SimWorld,
    SmartObject, StatusEventKind, StatusSource,
};
use std::cell::LazyCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// Einheit eines Viertels, oder alles außerhalb der Einheiten (Straße,
/// Außenwelt) je Viertel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnitRef {
    Unit(UnitKey),
    /// Viertel-ID; leer für Objekte an Orten ohne Viertel.
    Outside(String),
}

/// Eine Einheit mit allem, was in ihr steht.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitRow {
    pub key: UnitRef,
    pub name: String,
    /// Name des Gebäudes; leer außerhalb.
    pub building: String,
    pub owner: String,
    pub residents: Vec<(AgentId, String)>,
    /// In der Reihenfolge des Viertels.
    pub rooms: Vec<RoomRow>,
    /// Nach Schlüssel.
    pub objects: Vec<ObjectRow>,
    pub open_defects: usize,
    /// Temperatur des kältesten Raums.
    pub coldest: Option<f32>,
    /// Hat eine Heizquelle ([`HEATING_TAG`]), auch eine kaputte.
    pub heated: bool,
}

/// Temperaturstufe eines Raums. Die Schwellen sind die des Komforts
/// ([`ClimateRules`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempLevel {
    /// Einheit ohne Heizquelle: folgt der Außentemperatur, ohne Wertung.
    Unheated,
    Warm,
    /// Unter 18 °C.
    Cool,
    /// Unter 16 °C.
    Cold,
}

/// Ein Raum mit seiner jetzigen Temperatur.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomRow {
    pub place: PlaceId,
    pub key: String,
    pub temp: f32,
    pub level: TempLevel,
}

/// Ein Objekt mit Zustand und Defekt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectRow {
    pub object: ObjectId,
    pub key: String,
    pub type_name: String,
    pub place: String,
    /// Zustand 0–100.
    pub condition: u8,
    /// Das Flag am Objekt; ohne Ausfall gesetzt gibt es keinen `defect`.
    pub broken: bool,
    /// Kann ausfallen und liegt unter der Ausfallschwelle.
    pub at_risk: bool,
    /// Offener Defekt.
    pub defect: Option<DefectId>,
}

/// Ein Mangel, offen oder behoben.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefectRow {
    pub id: DefectId,
    pub object: ObjectId,
    pub object_label: String,
    pub unit: UnitRef,
    pub owner: String,
    pub urgent: bool,
    pub failed_at: SimTime,
    /// Ab Ausfall, bis jetzt oder bis zur Behebung.
    pub age_ticks: u64,
    pub report: Option<ReportCell>,
    pub job: JobCell,
    pub fixed_at: Option<SimTime>,
}

/// Die Meldung eines Mangels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportCell {
    pub at: SimTime,
    pub reporter: String,
    /// `None`: Der Eigentümer reagiert nicht.
    pub deadline: Option<SimTime>,
}

/// Auftragsstatus eines Mangels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobCell {
    /// Für die Farbe.
    pub state: JobState,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Unreported,
    /// Gemeldet, die Frist läuft.
    Reported,
    /// Gemeldet, aber niemand vergibt einen Auftrag.
    NoDeadline,
    /// Vergabe gescheitert oder aufgegeben, neuer Versuch später.
    Retry,
    Queued,
    Assigned,
    Underway,
    Fixed,
}

/// Ein Eintrag der Ereigniskette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainRow {
    pub at: SimTime,
    /// `None`, wenn sich das Ereignis keinem Objekt zuordnen ließ.
    pub unit: Option<UnitRef>,
    pub kind: ChainKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainKind {
    Failure,
    Report,
    /// Alles um den Auftrag, von der Vergabe bis zum Storno.
    Order,
    Repair,
    /// Abkühlung auf die genannte Stufe.
    Cooling(TempLevel),
    /// Erwärmung auf die genannte Stufe.
    Warming(TempLevel),
    /// Nicht voll gezahlte oder geminderte Miete, Nachzahlung, offene
    /// Nebenkosten.
    Rent,
    /// Mahnung, oder ihr Rückstand ist beglichen.
    Dunning,
    /// Kündigung, gleich von wem.
    Notice,
    /// Vertragsende mit Auszug und Abrechnung.
    MoveOut,
    /// Erkältung eines Bewohners, Krankmeldung, fehlender Lohn.
    Illness,
    /// Die Erkältung ist vorbei.
    Recovery,
    /// Ereignis ohne eigene Art, unter seinem Namen.
    Other,
}

// ---------------------------------------------------------------------------
// Kern ohne Welt
// ---------------------------------------------------------------------------

/// Auftragsstatus zu einem Mangel. `job` ist sein aktiver Auftrag; ihn kann
/// auch ein Bewohner vergeben haben, bevor jemand den Mangel gemeldet hat.
pub fn job_cell(
    defect: &Defect,
    job: Option<&Job>,
    agent_name: &dyn Fn(AgentId) -> String,
) -> JobCell {
    let cell = |state, text| JobCell { state, text };
    if let Some(at) = defect.fixed_at {
        return cell(JobState::Fixed, format!("behoben {}", day_clock(at)));
    }
    if let Some(job) = job {
        let nr = job.id.0;
        return match job.status {
            // Beginnt mit dem Task, also schon vor Vorbereitung und Weg.
            JobStatus::Underway { agent, since } => cell(
                JobState::Underway,
                format!("{} ist dran seit {}", agent_name(agent), day_clock(since)),
            ),
            JobStatus::Queued => cell(
                JobState::Queued,
                format!(
                    "Auftrag {nr} wartet, Beginn etwa {}",
                    day_clock(job.quoted_start)
                ),
            ),
            other => match other.agent() {
                Some(agent) => cell(
                    JobState::Assigned,
                    format!("zugeteilt an {}", agent_name(agent)),
                ),
                None => cell(
                    JobState::Queued,
                    format!("Auftrag {nr}: {}", variant_name(&other)),
                ),
            },
        };
    }
    let Some(report) = &defect.report else {
        return cell(JobState::Unreported, "nicht gemeldet".into());
    };
    // Der Eigentümer vergibt erst, wenn Frist und Neuversuch erreicht sind.
    match (report.deadline, defect.retry_at) {
        (None, _) => cell(
            JobState::NoDeadline,
            "keine Frist (Eigentümer reagiert nicht)".into(),
        ),
        (Some(deadline), Some(retry)) if retry > deadline => cell(
            JobState::Retry,
            format!("Neuversuch ab {}", day_clock(retry)),
        ),
        (Some(deadline), _) => cell(
            JobState::Reported,
            format!("gemeldet, Frist bis {}", day_clock(deadline)),
        ),
    }
}

/// Übergang der kältesten Temperatur über eine Schwelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crossing {
    BelowCool,
    BelowCold,
    AboveCold,
    AboveCool,
}

/// Temperaturstufe eines beheizten Raums; an der Schwelle zählt die wärmere,
/// wie beim Komfort.
fn temp_level(temp: f32, cold: f32, cool: f32) -> TempLevel {
    if temp < cold {
        TempLevel::Cold
    } else if temp < cool {
        TempLevel::Cool
    } else {
        TempLevel::Warm
    }
}

/// Übergänge der Reihe `coldest` über die Schwellen `cold` und `cool`. Vor
/// dem ersten Wert gilt der Raum als warm: Eine Reihe, die kalt beginnt,
/// beginnt mit den Übergängen nach unten.
pub fn temperature_crossings(
    times: &[SimTime],
    coldest: &[f32],
    cold: f32,
    cool: f32,
) -> Vec<(SimTime, Crossing)> {
    use Crossing::{AboveCold, AboveCool, BelowCold, BelowCool};
    use TempLevel::{Cold, Cool, Unheated, Warm};
    let mut crossings = Vec::new();
    let mut before = Warm;
    for (&at, &temp) in times.iter().zip(coldest) {
        let level = temp_level(temp, cold, cool);
        let passed: &[Crossing] = match (before, level) {
            (Warm, Cool) => &[BelowCool],
            (Warm, Cold) => &[BelowCool, BelowCold],
            (Cool, Cold) => &[BelowCold],
            (Cold, Cool) => &[AboveCold],
            (Cold, Warm) => &[AboveCold, AboveCool],
            (Cool, Warm) => &[AboveCool],
            (Warm, Warm) | (Cool, Cool) | (Cold, Cold) | (Unheated, _) | (_, Unheated) => &[],
        };
        crossings.extend(passed.iter().map(|&c| (at, c)));
        before = level;
    }
    crossings
}

// ---------------------------------------------------------------------------
// Aus der Welt
// ---------------------------------------------------------------------------

/// Einheit eines Orts, sonst das Außen seines Viertels.
fn unit_of_place(sim: &SimWorld, place: PlaceId) -> UnitRef {
    let world = sim.world();
    let units = world.resource::<UnitIndex>();
    if let Some(key) = units.unit_of(place).and_then(|nr| units.key(nr)) {
        return UnitRef::Unit(key.clone());
    }
    let district = world.resource::<PlaceIndex>().district_id(place);
    UnitRef::Outside(district.unwrap_or_default().to_owned())
}

/// Einheit des Orts, an dem ein Objekt steht.
pub(crate) fn unit_of_object(sim: &SimWorld, object: ObjectId) -> Option<UnitRef> {
    let world = sim.world();
    let &entity = world.resource::<ObjectIndex>().0.get(&object)?;
    let place = world.get::<SmartObject>(entity)?.place;
    Some(unit_of_place(sim, place))
}

/// Einheiten mit einer Heizquelle, auch einer kaputten.
fn heated_units(sim: &SimWorld, registry: &Registry) -> BTreeSet<UnitRef> {
    let world = sim.world();
    let objects = world.resource::<ObjectIndex>().0.values();
    objects
        .filter_map(|&entity| world.get::<SmartObject>(entity))
        .filter(|object| {
            let def = registry.objects.get(&object.type_id);
            def.is_some_and(|d| d.tags.iter().any(|t| t == HEATING_TAG))
        })
        .map(|object| unit_of_place(sim, object.place))
        .collect()
}

/// Eigentümer als Schlüssel seines Kontos. Gebäude der Stadt haben keins.
fn owner_name(owner: Option<&AccountId>, unit: &UnitRef) -> String {
    match (owner, unit) {
        (Some(AccountId::Owner(key)), _) => key.clone(),
        (Some(other), _) => other.to_string(),
        (None, UnitRef::Unit(_)) => "Stadt".into(),
        (None, UnitRef::Outside(_)) => "–".into(),
    }
}

/// Alle Einheiten der bevölkerten Viertel in der Reihenfolge des Contents,
/// danach je Viertel die Objekte außerhalb. Jedes Objekt steht genau einmal
/// darin.
pub fn unit_rows(sim: &SimWorld, registry: &Registry) -> Vec<UnitRow> {
    let world = sim.world();
    let known: BTreeSet<&UnitKey> = world.resource::<UnitIndex>().keys.iter().collect();
    let heated = heated_units(sim, registry);
    let mut objects = object_rows(sim, registry);
    let mut rows = Vec::new();
    for (district, def) in registry.districts() {
        for building in &def.buildings {
            for unit in &building.units {
                let key = UnitKey(format!("{district}/{}", unit.id));
                if !known.contains(&key) {
                    continue;
                }
                let key = UnitRef::Unit(key);
                let rooms = room_rows(sim, registry, district, unit, heated.contains(&key));
                let owner = rooms.first().and_then(|room| {
                    let owners = world.resource::<OwnerDirectory>();
                    owners.owner_of(room.place)
                });
                rows.push(UnitRow {
                    name: if unit.name.is_empty() {
                        unit.id.clone()
                    } else {
                        unit.name.clone()
                    },
                    building: building.name.clone(),
                    owner: owner_name(owner, &key),
                    residents: residents(sim, district, &unit.id),
                    coldest: coldest(&rooms).map(|room| room.temp),
                    rooms,
                    objects: objects.remove(&key).unwrap_or_default(),
                    open_defects: 0,
                    heated: heated.contains(&key),
                    key,
                });
            }
        }
    }
    for (key, objects) in objects {
        let (name, building) = match &key {
            UnitRef::Unit(unit) => (unit.0.clone(), String::new()),
            UnitRef::Outside(district) => {
                let def = registry.district(district);
                let name = def.map_or(district.as_str(), |d| d.name.as_str());
                (format!("Außerhalb {name}").trim_end().into(), String::new())
            }
        };
        rows.push(UnitRow {
            name,
            building,
            owner: owner_name(None, &key),
            residents: Vec::new(),
            rooms: Vec::new(),
            objects,
            open_defects: 0,
            coldest: None,
            heated: heated.contains(&key),
            key,
        });
    }
    for row in &mut rows {
        row.open_defects = row.objects.iter().filter(|o| o.defect.is_some()).count();
    }
    rows
}

fn room_rows(
    sim: &SimWorld,
    registry: &Registry,
    district: &str,
    unit: &UnitDef,
    heated: bool,
) -> Vec<RoomRow> {
    let comfort = &sim.world().resource::<ClimateRules>().0.comfort;
    let Some(layout) = registry.district_layout(district) else {
        return Vec::new();
    };
    unit.rooms
        .iter()
        .filter_map(|room| {
            let place = layout.place_id(&room.id)?;
            let temp = sim.room_climate().temperature(place)?;
            Some(RoomRow {
                place,
                key: room.id.clone(),
                temp,
                level: if heated {
                    temp_level(temp, comfort.cold_below, comfort.cool_below)
                } else {
                    TempLevel::Unheated
                },
            })
        })
        .collect()
}

fn residents(sim: &SimWorld, district: &str, unit: &str) -> Vec<(AgentId, String)> {
    let households = &sim.world().resource::<Households>().0;
    households
        .values()
        .filter(|h| h.district == district && h.unit == unit)
        .flat_map(|h| &h.members)
        .map(|&id| (id, agent_name(sim, id)))
        .collect()
}

fn object_rows(sim: &SimWorld, registry: &Registry) -> BTreeMap<UnitRef, Vec<ObjectRow>> {
    let world = sim.world();
    let keys = placed_object_keys(sim, registry);
    let wear = &world.resource::<WearCatalog>().0;
    let defects = &sim.defects().by_object;
    let mut units: BTreeMap<UnitRef, Vec<ObjectRow>> = BTreeMap::new();
    for (&id, &entity) in &world.resource::<ObjectIndex>().0 {
        let (Some(object), Some(state)) = (
            world.get::<SmartObject>(entity),
            world.get::<ObjectState>(entity),
        ) else {
            continue;
        };
        let type_id = &object.type_id;
        units
            .entry(unit_of_place(sim, object.place))
            .or_default()
            .push(ObjectRow {
                object: id,
                key: keys.get(&id).cloned().unwrap_or_else(|| id.to_string()),
                type_name: registry
                    .objects
                    .get(type_id)
                    .map(|def| def.name.clone())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| type_id.clone()),
                place: place_name(sim, object.place),
                condition: state.condition(),
                broken: state.flag("broken"),
                at_risk: state.wear_rng.is_some()
                    && wear
                        .get(type_id)
                        .is_some_and(|spec| state.condition_milli < spec.failure_below_milli),
                defect: defects.get(&id).copied(),
            });
    }
    for rows in units.values_mut() {
        rows.sort_by(|a, b| (&a.key, a.object).cmp(&(&b.key, b.object)));
    }
    units
}

/// Offene Mängel, der älteste zuerst, danach die behobenen, der letzte
/// zuerst. Behobene behält die Simulation nur `retain_closed_days` lang.
pub fn defect_rows(sim: &SimWorld, registry: &Registry) -> Vec<DefectRow> {
    defect_rows_named(sim, registry, &|id| agent_name(sim, id))
}

/// Wie [`defect_rows`], mit eigenen Namen für Melder und Handwerker. Das
/// Fenster nimmt [`known_name`], damit ein weggezogener Melder seinen behält.
pub fn defect_rows_named(
    sim: &SimWorld,
    registry: &Registry,
    agent_name: &dyn Fn(AgentId) -> String,
) -> Vec<DefectRow> {
    let world = sim.world();
    // Teuer bei vielen Kopien, nötig nur für Zeilen mit einem Objekt.
    let keys = LazyCell::new(|| placed_object_keys(sim, registry));
    let urgent = &world.resource::<MaintenanceRules>().urgent;
    let defects = sim.defects();
    let jobs = &sim.craft_jobs().active;
    let mut rows: Vec<DefectRow> = defects
        .open
        .values()
        .chain(defects.closed.values())
        .map(|defect| {
            let unit = unit_of_place(sim, defect.place);
            DefectRow {
                id: defect.id,
                object: defect.object,
                object_label: object_label(sim, registry, &keys, defect.object),
                owner: owner_name(defect.owner.as_ref(), &unit),
                unit,
                urgent: urgent.contains(&defect.type_id),
                failed_at: defect.failed_at,
                age_ticks: defect.fixed_at.unwrap_or(sim.now()) - defect.failed_at,
                report: defect.report.as_ref().map(|r| ReportCell {
                    at: r.reported_at,
                    reporter: agent_name(r.reporter),
                    deadline: r.deadline,
                }),
                job: job_cell(defect, defect.job.and_then(|id| jobs.get(&id)), agent_name),
                fixed_at: defect.fixed_at,
            }
        })
        .collect();
    rows.sort_by_key(|r| match r.fixed_at {
        None => (0, r.failed_at.ticks(), Reverse(0), r.id),
        Some(at) => (1, 0, Reverse(at.ticks()), r.id),
    });
    rows
}

/// Temperaturverlauf eines Innenraums am Spieltag `day`: Punkte (Minute seit
/// Mitternacht, °C) alle zehn Minuten, einschließlich 24:00. Leer für Orte
/// außerhalb der Einheiten; dort gilt [`outside_series`].
pub fn temperature_series(history: &History, place: PlaceId, day: u64) -> Vec<(f32, f32)> {
    let temps = history.climate.rooms.get(&place);
    day_points(
        &history.climate.times,
        temps.map_or(&[][..], Vec::as_slice),
        day,
    )
}

/// Temperaturverlauf eines Raums an einem Spieltag mit allem, was die Kurve
/// zum Zeichnen braucht.
#[derive(Clone, Debug, PartialEq)]
pub struct TempChart {
    pub points: Vec<TempPoint>,
    /// Schwellen der Stufen „kalt“ und „kühl“, °C.
    pub cold: f32,
    pub cool: f32,
    /// Senkrechte Achse, °C: 0 bis 25, in Fünferschritten erweitert, wenn ein
    /// Wert nicht passt. So bleiben Tage und Räume vergleichbar.
    pub range: (f32, f32),
}

/// Ein Messpunkt des Raums und die Außentemperatur dazu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TempPoint {
    /// Seit Mitternacht.
    pub minute: f32,
    pub temp: f32,
    pub level: TempLevel,
    pub outside: f32,
}

impl TempChart {
    /// Der Messpunkt, der `minute` am nächsten liegt; `None`, wenn dort nichts
    /// aufgezeichnet ist.
    pub fn nearest(&self, minute: f32) -> Option<&TempPoint> {
        let distance = |p: &TempPoint| (p.minute - minute).abs();
        let nearest = self
            .points
            .iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))?;
        (distance(nearest) <= SAMPLE_MINUTES as f32).then_some(nearest)
    }
}

/// Verlauf von `room` am Spieltag `day`. Ohne Heizquelle in der Einheit
/// (`heated`) hat kein Punkt eine Wertung.
pub fn temp_chart(
    sim: &SimWorld,
    history: &History,
    room: PlaceId,
    heated: bool,
    day: u64,
) -> TempChart {
    let comfort = &sim.world().resource::<ClimateRules>().0.comfort;
    let (cold, cool) = (comfort.cold_below, comfort.cool_below);
    // Beide Reihen liegen auf denselben Messzeiten.
    let points: Vec<TempPoint> = temperature_series(history, room, day)
        .into_iter()
        .zip(outside_series(history, day))
        .map(|((minute, temp), (_, outside))| TempPoint {
            minute,
            temp,
            level: if heated {
                temp_level(temp, cold, cool)
            } else {
                TempLevel::Unheated
            },
            outside,
        })
        .collect();
    let values = points.iter().flat_map(|p| [p.temp, p.outside]);
    let range = values.fold((0.0_f32, 25.0_f32), |(low, high), v| {
        (
            low.min((v / 5.0).floor() * 5.0),
            high.max((v / 5.0).ceil() * 5.0),
        )
    });
    TempChart {
        points,
        cold,
        cool,
        range,
    }
}

/// Der kälteste Raum einer Einheit; bei Gleichstand der erste.
pub fn coldest_room(unit: &UnitRow) -> Option<&RoomRow> {
    coldest(&unit.rooms)
}

fn coldest(rooms: &[RoomRow]) -> Option<&RoomRow> {
    let rooms = rooms.iter();
    rooms.min_by(|a, b| a.temp.total_cmp(&b.temp))
}

/// Dauer in den zwei größten Einheiten, z. B. „3 T 12 h“ oder „1 h 05 min“.
pub fn age_text(ticks: u64) -> String {
    let minutes = ticks / SimTime::TICKS_PER_MINUTE;
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    match (days, hours) {
        (0, 0) => format!("{minutes} min"),
        (0, _) => format!("{hours} h {:02} min", minutes % 60),
        _ => format!("{days} T {hours:02} h"),
    }
}

/// Verlauf der Außentemperatur, wie [`temperature_series`].
pub fn outside_series(history: &History, day: u64) -> Vec<(f32, f32)> {
    day_points(&history.climate.times, &history.climate.outside, day)
}

fn day_points(times: &[SimTime], temps: &[f32], day: u64) -> Vec<(f32, f32)> {
    let from = SimTime::at(day, 0, 0);
    let to = SimTime::at(day + 1, 0, 0);
    times
        .iter()
        .zip(temps)
        .filter(|&(&at, _)| at >= from && at <= to)
        .map(|(&at, &temp)| {
            let minute = (at - from) as f32 / SimTime::TICKS_PER_MINUTE as f32;
            (minute, temp)
        })
        .collect()
}

/// Ereigniskette der Spieltage `days` (ab 0), für eine Einheit oder alle:
/// Instandhaltung, die Temperatur-Übergänge des kältesten Raums jeder
/// beheizten Einheit, auf zehn Minuten genau, Miet-Ereignisse außer voll
/// gezahlten Mieten und die Erkältungen der Bewohner (`status_text`). Eine
/// Erkältung steht bei der Wohnung, auch wenn sie von anderswo kommt; den Raum
/// nennt der Text. Nach Zeit, dann Einheit; im selben Moment Instandhaltung,
/// Temperatur, Miete, Erkältung, je in ihrer Reihenfolge.
pub fn chain_rows(
    sim: &SimWorld,
    registry: &Registry,
    history: &History,
    unit: Option<&UnitRef>,
    days: Range<u64>,
) -> Vec<ChainRow> {
    let shown = |key: Option<&UnitRef>| unit.is_none() || key == unit;
    // Teuer bei vielen Kopien, nötig nur für Zeilen mit einem Objekt.
    let keys = LazyCell::new(|| placed_object_keys(sim, registry));
    let mut rows = Vec::new();
    for event in &history.maintenance {
        let place = event.object.and_then(|object| unit_of_object(sim, object));
        if !days.contains(&event.at.day()) || !shown(place.as_ref()) {
            continue;
        }
        let label = event.object.map_or_else(
            || "unbekanntes Objekt".into(),
            |object| object_label(sim, registry, &keys, object),
        );
        let (kind, text) = event_text(&event.kind, &label, &|id| known_name(sim, history, id));
        rows.push(ChainRow {
            at: event.at,
            unit: place,
            kind,
            text,
        });
    }

    let comfort = &sim.world().resource::<ClimateRules>().0.comfort;
    let (cold, cool) = (comfort.cold_below, comfort.cool_below);
    let mut rooms: BTreeMap<UnitRef, Vec<&[f32]>> = BTreeMap::new();
    for (&place, temps) in &history.climate.rooms {
        let key = unit_of_place(sim, place);
        if shown(Some(&key)) {
            rooms.entry(key).or_default().push(temps);
        }
    }
    let heated = heated_units(sim, registry);
    let times = &history.climate.times;
    for (key, rooms) in rooms.iter().filter(|(key, _)| heated.contains(key)) {
        let coldest: Vec<f32> = (0..times.len())
            .filter_map(|i| {
                let temps = rooms.iter().filter_map(|room| room.get(i).copied());
                temps.reduce(f32::min)
            })
            .collect();
        for (at, crossing) in temperature_crossings(times, &coldest, cold, cool) {
            if days.contains(&at.day()) {
                let (kind, text) = crossing_text(crossing, cold, cool);
                rows.push(ChainRow {
                    at,
                    unit: Some(key.clone()),
                    kind,
                    text,
                });
            }
        }
    }
    let ours = |event: &&RentEvent| days.contains(&event.at.day()) && is_notable(&event.kind);
    for event in history.rent.iter().filter(ours) {
        let contract = find_contract(sim, event.contract);
        let key = contract.map(|c| UnitRef::Unit(c.unit.clone()));
        if !shown(key.as_ref()) {
            continue;
        }
        let (kind, text) = rent_text(&event.kind, &|id| known_name(sim, history, id));
        rows.push(ChainRow {
            at: event.at,
            unit: key,
            kind,
            text,
        });
    }
    for event in &history.status {
        if !days.contains(&event.at.day()) {
            continue;
        }
        let home = history.agents.get(&event.agent);
        let home = home.and_then(|agent| agent.home.as_ref());
        let key = home.map(|h| UnitRef::Unit(h.unit.clone()));
        if !shown(key.as_ref()) {
            continue;
        }
        let name = || known_name(sim, history, event.agent);
        let from_cold = |status: &str| {
            let def = registry.status_effects.get(status);
            def.is_some_and(|d| matches!(d.trigger, StatusTrigger::ColdExposure { .. }))
        };
        let place = |place| place_name(sim, place);
        if let Some((kind, text)) = status_text(&event.kind, &name, &from_cold, &place) {
            rows.push(ChainRow {
                at: event.at,
                unit: key,
                kind,
                text,
            });
        }
    }
    // Stabil: Vergabe und Zuteilung fallen oft in denselben Tick.
    rows.sort_by(|a, b| (a.at, &a.unit).cmp(&(b.at, &b.unit)));
    rows
}

fn crossing_text(crossing: Crossing, cold: f32, cool: f32) -> (ChainKind, String) {
    use ChainKind::{Cooling, Warming};
    use TempLevel::{Cold, Cool, Warm};
    match crossing {
        Crossing::BelowCool => (Cooling(Cool), format!("unter {cool} °C")),
        Crossing::BelowCold => (Cooling(Cold), format!("unter {cold} °C")),
        Crossing::AboveCold => (Warming(Cool), format!("wieder über {cold} °C")),
        Crossing::AboveCool => (Warming(Warm), format!("wieder über {cool} °C")),
    }
}

/// Art und Text eines Status-Ereignisses; `None` für Effekte, die nicht von der
/// Kälte kommen ([`StatusTrigger::ColdExposure`]): Erschöpfung hat keine Ursache
/// im Gebäude und steht nur beim Bewohner. Krankmeldung und fehlender Lohn nennen
/// keinen Effekt; krank meldet sich heute nur, wer erkältet ist.
fn status_text(
    kind: &StatusEventKind,
    name: &dyn Fn() -> String,
    from_cold: &dyn Fn(&str) -> bool,
    place_name: &dyn Fn(PlaceId) -> String,
) -> Option<(ChainKind, String)> {
    Some(match kind {
        StatusEventKind::Started { status, source, .. } if from_cold(status) => {
            let cause = match source {
                StatusSource::Cold(place) => format!(" (Kälte in {})", place_name(*place)),
                _ => String::new(),
            };
            (ChainKind::Illness, format!("{} erkältet{cause}", name()))
        }
        StatusEventKind::Ended { status, .. } if from_cold(status) => {
            (ChainKind::Recovery, format!("{} wieder gesund", name()))
        }
        StatusEventKind::Started { .. } | StatusEventKind::Ended { .. } => return None,
        StatusEventKind::SickNote { day, .. } => (
            ChainKind::Illness,
            format!("{} meldet sich für Tag {} krank", name(), day + 1),
        ),
        StatusEventKind::WageLost { days, amount, .. } => {
            let shifts = if *days == 1 { "Schicht" } else { "Schichten" };
            (
                ChainKind::Illness,
                format!("{} fehlt Lohn: {amount} für {days} {shifts}", name()),
            )
        }
    })
}

/// Art und Text eines Ereignisses der Instandhaltung. Eine Art, die der
/// Monitor nicht kennt, erscheint unter ihrem Namen.
fn event_text(
    kind: &MaintenanceEventKind,
    object: &str,
    agent_name: &dyn Fn(AgentId) -> String,
) -> (ChainKind, String) {
    match kind {
        MaintenanceEventKind::Failed { origin, .. } => {
            let cause = match origin {
                FailureOrigin::Start => "ab Start kaputt".into(),
                FailureOrigin::Use => "nach einer Nutzung".into(),
                FailureOrigin::Day => "im Tagesverschleiß".into(),
                other => variant_name(other),
            };
            (
                ChainKind::Failure,
                format!("{object} ausgefallen ({cause})"),
            )
        }
        MaintenanceEventKind::Reported {
            reporter, urgent, ..
        } => {
            let urgent = if *urgent { ", dringend" } else { "" };
            (
                ChainKind::Report,
                format!("{object} gemeldet von {}{urgent}", agent_name(*reporter)),
            )
        }
        MaintenanceEventKind::Deferred { retry_at, .. } => (
            ChainKind::Order,
            format!(
                "{object}: Vergabe verschoben, Neuversuch ab {}",
                day_clock(*retry_at)
            ),
        ),
        MaintenanceEventKind::Ordered {
            job,
            quoted_start,
            price,
            ..
        } => (
            ChainKind::Order,
            format!(
                "Auftrag {} für {object} vergeben: {price}, Beginn etwa {}",
                job.0,
                day_clock(*quoted_start)
            ),
        ),
        MaintenanceEventKind::Assigned { job, agent } => (
            ChainKind::Order,
            format!("Auftrag {} zugeteilt an {}", job.0, agent_name(*agent)),
        ),
        MaintenanceEventKind::Underway { job, agent } => (
            ChainKind::Order,
            format!("{} beginnt Auftrag {}", agent_name(*agent), job.0),
        ),
        MaintenanceEventKind::Requeued { job, cause } => {
            let cause = match cause {
                RequeueCause::TaskAborted => "Arbeit abgebrochen".into(),
                RequeueCause::BlockEnded => "Schicht vorbei".into(),
                RequeueCause::NotCraftsman => "kein Handwerker mehr".into(),
                RequeueCause::Timeout => "nicht begonnen".into(),
                other => variant_name(other),
            };
            (
                ChainKind::Order,
                format!("Auftrag {} zurück in die Schlange ({cause})", job.0),
            )
        }
        MaintenanceEventKind::Repaired {
            agent, condition, ..
        } => (
            ChainKind::Repair,
            format!(
                "{object} repariert von {}, Zustand {condition}",
                agent_name(*agent)
            ),
        ),
        MaintenanceEventKind::RepairedFromOutside { condition, .. } => (
            ChainKind::Repair,
            format!("{object} repariert vom auswärtigen Betrieb, Zustand {condition}"),
        ),
        MaintenanceEventKind::Cancelled { job, call_out, .. } => {
            let cost = if *call_out {
                "Anfahrt berechnet"
            } else {
                "ohne Kosten"
            };
            (
                ChainKind::Order,
                format!("Auftrag {} storniert ({cost})", job.0),
            )
        }
        MaintenanceEventKind::Unpaid { job, call_out } => {
            let what = if *call_out { "Anfahrt" } else { "Reparatur" };
            (
                ChainKind::Order,
                format!("Auftrag {}: {what} nicht bezahlt", job.0),
            )
        }
        other => match variant_name(other).as_str() {
            "GaveUp" => (
                ChainKind::Order,
                format!("Betrieb gibt den Auftrag für {object} auf"),
            ),
            name => (ChainKind::Other, format!("{object}: {name}")),
        },
    }
}
