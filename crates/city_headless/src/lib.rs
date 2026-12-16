//! Szenario-Runner als Bibliothek: Kennzahlen-Report und feste
//! Szenario-Erwartungen (Umsetzungsplan M1, Aufgabe 1.11; Issue #14).
//!
//! [`run`] simuliert ein Viertel Tag für Tag, liest dabei die Task-Ereignisse
//! (Debug-Daten, nicht im Hash) und misst alle 10 Spielminuten die
//! Bedürfnisse. Daraus entstehen Kennzahlen je Tag und die Verstöße gegen die
//! Erwartungen des Szenarios. Die Simulation selbst wird nur gelesen.
//!
//! Geld-Kennzahlen und die Geld-Erhaltung (2.4) lesen die Summen des
//! Kontenbuchs (Zustand) am Ende jedes Tages, nicht den Buchungs-Ringpuffer.
//!
//! Raumklima-Kennzahlen (2.7) messen die Wohnungstemperaturen im selben
//! 10-Minuten-Raster (Stand des letzten 5-Minuten-Takts).
//!
//! Warteschlangen und Unterbrechungen (2.2, Issue #48) kommen aus den
//! Task-Ereignissen: Wartezeit von `QueueJoined` bis `QueueLeft` je Schlange,
//! Abbrüche wegen Ungeduld, Unterbrechungen nach Priorität des Ereignisses.
//!
//! Waren-Kennzahlen und die Waren-Erhaltung (Issue #49) lesen am Ende jedes
//! Tages die Zähler in `GoodsCounters` und die Posten in `Items` (Zustand),
//! nicht die Waren-Ereignisse.

use city_content::{Expectation, Registry, ScenarioDef};
use city_core::{AgentId, FlowCategory, Money, ObjectId, PlaceId, SimTime, Weekday};
use city_sim::climate::outside_temperature;
use city_sim::day_plan::generate_day_plan;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, AccountId, BlockHardness, BlockKind, CurrentTask, DayPlans, GoodsCounters,
    Households, ItemLocation, Items, Ledger, ObjectIndex, PlaceIndex, ReturnCause, Role, SimWorld,
    SmartObject, TaskEvent, TaskEventKind,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

pub mod perf;
#[cfg(feature = "profile")]
pub mod profile;

/// Messraster für Bedürfnisse und steckende Agenten.
pub const SAMPLE_MINUTES: u64 = 10;

/// Interaktion des Personalessens im Personalraum (Notiz 0025).
const STAFF_MEAL: &str = "staff.meal";

/// Kennzahlen eines Spieltags.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DayMetrics {
    /// Spieltag, 1-basiert wie in der Anzeige („Tag 1“).
    pub day: u64,
    /// Zustands-Hash am Ende des Tages.
    pub hash: String,
    /// Schedule-Läufe an diesem Tag (Statistik, nicht Teil des Hashes).
    pub schedule_runs: u64,
    /// Schlafstunden je Bewohner (Mittel).
    pub sleep_hours: f64,
    /// Mahlzeiten je Bewohner (Mittel).
    pub meals: f64,
    /// Arbeitsstunden je Erwerbstätigem, nach Rolle (Mittel, Weg zur Pflicht
    /// eingeschlossen).
    pub work_hours: BTreeMap<String, f64>,
    /// Wegzeit je Bewohner in Minuten (Mittel), abgebrochene Wege eingeschlossen.
    pub travel_minutes: f64,
    /// Niedrigster gemessener Wert je Bedürfnis über alle Bewohner.
    pub min_needs: BTreeMap<String, f32>,
    /// Abgebrochene Tasks nach Grund.
    pub aborts: BTreeMap<String, u32>,
    /// Agenten, deren Task mindestens einmal überfällig war.
    pub stuck_agents: u32,
    /// Wartezeit je Warteschlange (`<viertel>/<objekt>`), gezählt am Tag des
    /// Verlassens (Issue #48). Nur Schlangen, die an diesem Tag jemand
    /// verlassen hat.
    pub queue_wait: BTreeMap<String, QueueWait>,
    /// Abbrüche wegen Ungeduld (auch in `aborts` unter „Ungeduld“).
    pub impatience: u32,
    /// Unterbrechungen laufender Tasks nach Priorität des Ereignisses.
    pub interruptions: BTreeMap<u8, u32>,
    /// Geld am Ende des Tages (ganze Cent).
    pub money: MoneyMetrics,
    /// Raumklima des Tages (2.7).
    pub climate: ClimateMetrics,
    /// Waren des Tages (Issue #49).
    pub goods: GoodsMetrics,
}

/// Waren-Kennzahlen eines Spieltags (Issue #49). Ströme sind Tagesdifferenzen
/// der Zähler in `GoodsCounters` (Zustand), Bestände gelten am Tagesende.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct GoodsMetrics {
    /// Einkäufe (Stück) je `<betrieb>/<ware>`, z. B. `mini/bakery/bread`.
    pub purchases: BTreeMap<String, u64>,
    /// Umsatz je Betrieb (`<viertel>/<einheit>`).
    pub revenue: BTreeMap<String, Money>,
    /// Zurückgegebene Ware (Stück) je Grund („Ungeduld“, „Wegzug“ …).
    pub returned: BTreeMap<String, u64>,
    /// Verzehr (Stück) je Warentyp.
    pub consumed: BTreeMap<String, u64>,
    /// Eigene Ware der Haushalte in Objekten (Kühlschrank) je Warentyp am
    /// Tagesende (Stück).
    pub stock_households: BTreeMap<String, u64>,
    /// Posten ohne Eigentümer am Tagesende (immer 0).
    pub ownerless: u64,
    /// Unbezahlte Posten bei Agenten ohne Task am Tagesende (immer 0).
    pub unpaid_without_task: u64,
}

/// Wartezeiten an einer Warteschlange über einen Spieltag (Issue #48),
/// gemessen vom Einreihen (`QueueJoined`) bis zum Verlassen (`QueueLeft`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct QueueWait {
    /// Mittlere Wartezeit in Minuten über alle, die die Schlange verlassen
    /// haben (bedient oder nicht).
    pub mean_minutes: f64,
    /// Längste Wartezeit in Minuten.
    pub max_minutes: f64,
    /// Vorne angekommen und bedient.
    pub served: u32,
    /// Vorher gegangen (Abbruch, z. B. Ungeduld).
    pub left: u32,
}

/// Laufende Messung einer Warteschlange an einem Tag.
#[derive(Clone, Debug, Default)]
struct QueueSamples {
    sum_ticks: u64,
    max_ticks: u64,
    served: u32,
    left: u32,
}

/// Kennzahlen zu Warteschlangen und Unterbrechungen aus den Task-Ereignissen
/// (Issue #48). Getrennt von den Task-Zeilen: `QueueLeft` beendet keinen
/// Task, und nach einem Abbruch kommt es erst nach `Aborted`.
#[derive(Debug, Default)]
struct WaitStats {
    /// Eingereihte: Schlange und Zeitpunkt von `QueueJoined`. Wer ohne
    /// `QueueLeft` verschwindet (Despawn) oder am Laufende noch ansteht,
    /// zählt nicht.
    queued: BTreeMap<AgentId, (ObjectId, SimTime)>,
    /// Je Tag (des Verlassens) und Schlange.
    waits: BTreeMap<u64, BTreeMap<ObjectId, QueueSamples>>,
    /// Abbrüche wegen Ungeduld je Tag.
    impatience: BTreeMap<u64, u32>,
    /// Unterbrechungen je Tag und Priorität.
    interruptions: BTreeMap<u64, BTreeMap<u8, u32>>,
}

impl WaitStats {
    fn observe(&mut self, ev: &TaskEvent) {
        let day = ev.at.day();
        match &ev.kind {
            TaskEventKind::QueueJoined { queue, .. } => {
                self.queued.insert(ev.agent, (*queue, ev.at));
            }
            TaskEventKind::QueueLeft { served, .. } => {
                let Some((queue, joined)) = self.queued.remove(&ev.agent) else {
                    return;
                };
                let wait = ev.at - joined;
                let s = self.waits.entry(day).or_default().entry(queue).or_default();
                s.sum_ticks += wait;
                s.max_ticks = s.max_ticks.max(wait);
                if *served {
                    s.served += 1;
                } else {
                    s.left += 1;
                }
            }
            TaskEventKind::Aborted(AbortReason::Impatience) => {
                *self.impatience.entry(day).or_default() += 1;
            }
            TaskEventKind::InterruptedBy { priority, .. } => {
                *self
                    .interruptions
                    .entry(day)
                    .or_default()
                    .entry(*priority)
                    .or_default() += 1;
            }
            _ => {}
        }
    }

    /// Wartezeiten des Tages `day` (0-basiert) nach Schlüssel der Schlange;
    /// unbekannte Objekte unter ihrer ID.
    fn queue_wait(
        &mut self,
        day: u64,
        keys: &BTreeMap<ObjectId, String>,
    ) -> BTreeMap<String, QueueWait> {
        let minutes = |ticks: u64| ticks as f64 / SimTime::TICKS_PER_MINUTE as f64;
        self.waits
            .remove(&day)
            .unwrap_or_default()
            .into_iter()
            .map(|(queue, s)| {
                let key = keys
                    .get(&queue)
                    .cloned()
                    .unwrap_or_else(|| queue.to_string());
                let n = u64::from(s.served + s.left).max(1);
                let wait = QueueWait {
                    mean_minutes: minutes(s.sum_ticks) / n as f64,
                    max_minutes: minutes(s.max_ticks),
                    served: s.served,
                    left: s.left,
                };
                (key, wait)
            })
            .collect()
    }
}

/// Raumklima-Kennzahlen eines Spieltags (2.7).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ClimateMetrics {
    /// Je Wohnung (`<viertel>/<einheit>`): Mittel der Raumtemperaturen.
    pub apartments: BTreeMap<String, ApartmentClimate>,
    /// Außentemperatur zu jeder vollen Stunde 00–23, berechnet aus der Kurve
    /// in `balance.ron` (nicht gemessen). Dass die Simulation dieselbe Kurve
    /// führt, prüfen `city_sim::climate` und der Report-Test.
    pub outside_hourly: Vec<f32>,
}

/// Temperatur einer Wohnung über einen Spieltag.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ApartmentClimate {
    /// Niedrigster gemessener Wert in °C.
    pub min: f32,
    /// Mittel der Messungen in °C.
    pub mean: f32,
    /// Stunden unter der Kälteschwelle (16 °C, `comfort.cold_below`).
    pub hours_below_cold: f64,
}

/// Laufende Messung einer Wohnung.
#[derive(Default)]
struct ClimateSamples {
    min: f32,
    sum: f64,
    count: u32,
    below: u32,
}

/// Geld-Kennzahlen eines Spieltags (2.4), alle Beträge in ganzen Cent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MoneyMetrics {
    /// Geldmenge im Viertel: Summe aller Konten am Ende des Tages.
    pub total: Money,
    /// Zuflüsse aus der Außenwelt an diesem Tag, je Kategorie.
    pub inflows: BTreeMap<String, Money>,
    /// Abflüsse in die Außenwelt an diesem Tag, je Kategorie.
    pub outflows: BTreeMap<String, Money>,
    /// Kleinster Kontostand einer Haushaltskasse.
    pub household_min: Money,
    /// Median der Haushaltskassen (bei gerader Anzahl der untere).
    pub household_median: Money,
    /// Kontostand je Betrieb (`<viertel>/<einheit>`).
    pub businesses: BTreeMap<String, Money>,
}

/// Ein Verstoß gegen eine Szenario-Erwartung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Violation {
    /// Spieltag, 1-basiert.
    pub day: u64,
    /// Zeitpunkt des Verstoßes (zum Sortieren).
    #[serde(skip)]
    pub at: SimTime,
    /// Betroffener Agent mit Rolle, falls die Regel einen Agenten betrifft.
    pub agent: Option<String>,
    pub rule: String,
    pub message: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tag {}", self.day)?;
        if let Some(agent) = &self.agent {
            write!(f, ", {agent}")?;
        }
        write!(f, ", Regel „{}“: {}", self.rule, self.message)
    }
}

/// Ergebnis eines Laufs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub scenario: String,
    pub district: String,
    /// Exemplare des Viertels (Original eingeschlossen).
    pub copies: usize,
    pub seed: u64,
    pub residents: usize,
    pub days: Vec<DayMetrics>,
    /// Alle Verstöße, nach Tag sortiert; der erste ist der früheste.
    pub violations: Vec<Violation>,
}

impl Report {
    /// Kennzahlen als CSV im Langformat: `tag,kennzahl,schluessel,wert`.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("tag,kennzahl,schluessel,wert\n");
        let mut row = |day: u64, metric: &str, key: &str, value: String| {
            out.push_str(&format!("{day},{metric},{key},{value}\n"));
        };
        for d in &self.days {
            row(d.day, "hash", "", d.hash.clone());
            row(d.day, "schedule_runs", "", d.schedule_runs.to_string());
            row(d.day, "schlafstunden", "", format!("{:.2}", d.sleep_hours));
            row(d.day, "mahlzeiten", "", format!("{:.2}", d.meals));
            for (role, hours) in &d.work_hours {
                row(d.day, "arbeitsstunden", role, format!("{hours:.2}"));
            }
            row(d.day, "wegminuten", "", format!("{:.1}", d.travel_minutes));
            for (need, value) in &d.min_needs {
                row(d.day, "min_bedarf", need, format!("{value:.1}"));
            }
            for (reason, count) in &d.aborts {
                row(d.day, "abbrueche", reason, count.to_string());
            }
            // Warteschlangen und Unterbrechungen (Issue #48): nur mit Werten.
            for (queue, w) in &d.queue_wait {
                row(
                    d.day,
                    "warten_mittel_min",
                    queue,
                    format!("{:.1}", w.mean_minutes),
                );
                row(
                    d.day,
                    "warten_max_min",
                    queue,
                    format!("{:.1}", w.max_minutes),
                );
            }
            if d.impatience > 0 {
                row(d.day, "ungeduld", "", d.impatience.to_string());
            }
            for (priority, count) in &d.interruptions {
                row(
                    d.day,
                    "unterbrechungen",
                    &priority.to_string(),
                    count.to_string(),
                );
            }
            row(d.day, "steckend", "", d.stuck_agents.to_string());
            let m = &d.money;
            row(d.day, "geldmenge_cent", "", m.total.cents().to_string());
            for (cat, sum) in &m.inflows {
                row(d.day, "zufluss_cent", cat, sum.cents().to_string());
            }
            for (cat, sum) in &m.outflows {
                row(d.day, "abfluss_cent", cat, sum.cents().to_string());
            }
            row(
                d.day,
                "haushalt_min_cent",
                "",
                m.household_min.cents().to_string(),
            );
            row(
                d.day,
                "haushalt_median_cent",
                "",
                m.household_median.cents().to_string(),
            );
            for (business, balance) in &m.businesses {
                row(d.day, "betrieb_cent", business, balance.cents().to_string());
            }
            for (flat, c) in &d.climate.apartments {
                row(d.day, "temp_min_wohnung", flat, format!("{:.1}", c.min));
                row(d.day, "temp_mittel_wohnung", flat, format!("{:.1}", c.mean));
                row(
                    d.day,
                    "stunden_unter_16_wohnung",
                    flat,
                    format!("{:.2}", c.hours_below_cold),
                );
            }
            // Waren (Issue #49): Ströme und Vorrat nur mit Werten, die beiden
            // Invarianten immer.
            let g = &d.goods;
            for (key, n) in &g.purchases {
                row(d.day, "einkaeufe", key, n.to_string());
            }
            for (business, sum) in &g.revenue {
                row(d.day, "umsatz_cent", business, sum.cents().to_string());
            }
            for (cause, n) in &g.returned {
                row(d.day, "rueckgaben", cause, n.to_string());
            }
            for (good, n) in &g.consumed {
                row(d.day, "verzehr", good, n.to_string());
            }
            for (good, n) in &g.stock_households {
                row(d.day, "vorrat_stueck", good, n.to_string());
            }
            row(d.day, "ware_ohne_eigentuemer", "", g.ownerless.to_string());
            row(
                d.day,
                "unbezahlt_ohne_task",
                "",
                g.unpaid_without_task.to_string(),
            );
            for (hour, temp) in d.climate.outside_hourly.iter().enumerate() {
                row(
                    d.day,
                    "aussentemperatur",
                    &format!("{hour:02}"),
                    format!("{temp:.1}"),
                );
            }
        }
        for v in &self.violations {
            let key = v.agent.clone().unwrap_or_default().replace(',', ";");
            row(v.day, "verstoss", &key, v.rule.clone());
        }
        out
    }
}

/// Was simuliert wird: Viertel, Seed, Dauer und Erwartungen.
#[derive(Clone, Debug)]
pub struct RunConfig {
    pub name: String,
    /// Viertel in Bevölkerungsreihenfolge; das erste ist das Original, die
    /// übrigen sind Kopien aus [`ScenarioDef::districts`].
    pub districts: Vec<String>,
    pub seed: u64,
    pub days: u64,
    /// Zusätzliche anonyme Last-Agenten ohne Ort.
    pub load_agents: u32,
    pub expectations: Vec<Expectation>,
}

impl RunConfig {
    pub fn from_scenario(scenario: &ScenarioDef) -> Self {
        Self {
            name: scenario.name.clone(),
            districts: scenario.districts(),
            seed: scenario.seed,
            days: scenario.days,
            load_agents: 0,
            expectations: scenario.expectations.clone(),
        }
    }
}

/// Ein abgeschlossener (oder am Laufende noch offener) Task eines Agenten.
#[derive(Clone, Debug)]
struct Task {
    agent: AgentId,
    /// Task-ID eines zusammengesetzten Tasks aus `tasks.ron`, sonst die
    /// Interaktion des ersten `Interact`-Schritts (Entwurf #49, 8.3).
    interaction: String,
    /// Objekt der ersten Ankunft (Tasks, die mit `GoTo` beginnen, kennen es
    /// erst dann).
    object: Option<ObjectId>,
    start: SimTime,
    /// Geplante Reisezeit aller Schritte (Summe der `StepStarted`, auch der
    /// Heimweg eines Einkaufs).
    route: u64,
    arrived: Option<SimTime>,
    end: SimTime,
    duty: bool,
}

impl Task {
    /// Dauer ohne die geplante Reisezeit: Interaktion plus Verzögerungen
    /// unterwegs (Erwartung „Task-Dauer“).
    fn duration_without_route(&self) -> u64 {
        (self.end - self.start).saturating_sub(self.route)
    }
}

/// Agent mit Rolle und Pflicht-Tags.
struct Resident {
    role: Option<String>,
    duty_tags: Vec<String>,
    /// Orte der Einheit seines Arbeitsorts (Laden mit Personalraum bzw.
    /// Lager), leer ohne Arbeitsort im Viertel. Für die Schichtzeit: Das
    /// Personalessen zählt nur hier (Notiz 0025, E2).
    workplace: BTreeSet<PlaceId>,
}

/// Bewohner mit Ort (ohne Last-Agenten ohne `Location`), je mit Rolle,
/// Pflicht-Tags und den Orten der Einheit des Arbeitsorts.
fn residents_of(sim: &SimWorld, registry: &Registry) -> BTreeMap<AgentId, Resident> {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    world
        .resource::<AgentIndex>()
        .0
        .iter()
        .filter_map(|(&id, &e)| {
            world.get::<city_sim::Location>(e)?;
            let role_component = world.get::<Role>(e);
            let role = role_component.map(|r| r.role_id.clone());
            let duty_tags = role
                .as_ref()
                .and_then(|r| registry.roles.get(r))
                .map(|def| def.duty_tags.clone())
                .unwrap_or_default();
            let workplace = role_component
                .and_then(|r| r.workplace)
                .map(|w| places.places_in_unit(w).into_iter().collect())
                .unwrap_or_default();
            Some((
                id,
                Resident {
                    role,
                    duty_tags,
                    workplace,
                },
            ))
        })
        .collect()
}

/// Ort eines platzierten Objekts.
fn place_of_object(sim: &SimWorld, object: ObjectId) -> Option<PlaceId> {
    let world = sim.world();
    world
        .resource::<ObjectIndex>()
        .0
        .get(&object)
        .and_then(|&e| world.get::<SmartObject>(e))
        .map(|o| o.place)
}

/// Simuliert das Viertel und erstellt den Report. Ein Fehler betrifft nur den
/// Aufbau (z. B. unbekanntes Viertel), nie verletzte Erwartungen.
pub fn run(config: &RunConfig, registry: &Registry) -> Result<Report, String> {
    run_with_hook(config, registry, |_| {})
}

/// Wie [`run`], ruft aber nach jedem Messabschnitt (alle
/// [`SAMPLE_MINUTES`] Spielminuten, vor der Messung) `hook` auf. Für Tests,
/// die absichtlich in die Simulation eingreifen (z. B. eine Buchung ohne
/// Gegenbuchung für die Geld-Erhaltung).
pub(crate) fn run_with_hook(
    config: &RunConfig,
    registry: &Registry,
    mut hook: impl FnMut(&mut SimWorld),
) -> Result<Report, String> {
    let mut sim = SimWorld::new(config.seed, registry);
    let mut resident_count = 0;
    for district in &config.districts {
        resident_count += sim
            .populate_district(registry, district)
            .map_err(|e| format!("Viertel `{district}`: {e}"))?
            .residents;
    }
    // Anonyme Last-Agenten; kleine IDs kollidieren nie mit generierten.
    for i in 0..config.load_agents {
        sim.spawn_agent(AgentId(i));
    }
    let residents = residents_of(&sim, registry);

    let mut tasks: Vec<Task> = Vec::new();
    let mut open: BTreeMap<AgentId, Task> = BTreeMap::new();
    let mut meals: BTreeMap<u64, u32> = BTreeMap::new();
    let mut aborts: BTreeMap<u64, BTreeMap<String, u32>> = BTreeMap::new();
    let mut min_needs: BTreeMap<u64, BTreeMap<String, f32>> = BTreeMap::new();
    let mut stuck: BTreeMap<u64, BTreeSet<AgentId>> = BTreeMap::new();
    let mut wait_stats = WaitStats::default();
    // Schlüssel `<viertel>/<objekt>` je platziertem Objekt (für die
    // Warteschlangen), auch in Kopien des Viertels.
    let object_keys: BTreeMap<ObjectId, String> = config
        .districts
        .iter()
        .filter_map(|d| Some((d, registry.district_layout(d)?)))
        .flat_map(|(d, layout)| {
            layout
                .placed_objects()
                .iter()
                .map(move |o| (city_sim::object_id(d, &o.key), format!("{d}/{}", o.key)))
        })
        .collect();
    // Strähne je Erwartung, Agent und Bedürfnis: mehrere Erwartungen zum
    // selben Bedürfnis (z. B. verschiedene Schwellen) zählen unabhängig.
    let mut need_streaks: BTreeMap<(usize, AgentId, String), u64> = BTreeMap::new();
    let mut violations: Vec<Violation> = Vec::new();
    let mut hashes = Vec::new();

    let critical: Vec<(Vec<String>, f32, u64)> = config
        .expectations
        .iter()
        .filter_map(|e| match e {
            Expectation::CriticalNeeds {
                needs,
                below,
                max_minutes,
            } => Some((needs.clone(), *below, u64::from(*max_minutes))),
            _ => None,
        })
        .collect();
    let label = |id: AgentId| -> String {
        let role = residents.get(&id).and_then(|r| r.role.as_deref());
        match role.and_then(|r| registry.roles.get(r)) {
            Some(def) => format!("{id} ({})", def.name),
            None => id.to_string(),
        }
    };

    let conserve = config
        .expectations
        .contains(&Expectation::MoneyConservation);
    let mut money_days: Vec<MoneyMetrics> = Vec::new();
    let mut money_before = sim.ledger().clone();
    let conserve_items = config.expectations.contains(&Expectation::ItemConservation);
    let mut goods_days: Vec<GoodsMetrics> = Vec::new();
    let mut goods_before = sim.world().resource::<Items>().counters().clone();
    let mut item_gaps: BTreeMap<String, i64> = BTreeMap::new();
    let climate_rules = &registry.balance.climate;
    let mut climate_samples: BTreeMap<u64, BTreeMap<String, ClimateSamples>> = BTreeMap::new();

    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    let mut runs_before = sim.schedule_runs();
    while sim.now() < end {
        let target = SimTime::from_ticks((sim.now().ticks() + step).min(end.ticks()));
        sim.run_until(target, true);
        hook(&mut sim);
        let now = sim.now();
        // Ereignisse liegen im abgelaufenen Abschnitt.
        for ev in sim.drain_task_events() {
            let Some(resident) = residents.get(&ev.agent) else {
                continue;
            };
            handle_event(
                registry,
                resident,
                &ev,
                &mut open,
                &mut tasks,
                &mut meals,
                &mut aborts,
            );
            wait_stats.observe(&ev);
        }
        // Messung zum Ende des Abschnitts; sie zählt zum Tag davor.
        let day = SimTime::from_ticks(now.ticks() - 1).day();
        let climate = sim.room_climate();
        let flats = climate_samples.entry(day).or_default();
        for key in climate.apartments().keys() {
            let Some(temp) = climate.apartment_temperature(key) else {
                continue;
            };
            let s = flats.entry(key.clone()).or_insert(ClimateSamples {
                min: temp,
                ..Default::default()
            });
            s.min = s.min.min(temp);
            s.sum += f64::from(temp);
            s.count += 1;
            s.below += u32::from(temp < climate_rules.comfort.cold_below);
        }
        let world = sim.world();
        for (&id, &entity) in &world.resource::<AgentIndex>().0 {
            if !residents.contains_key(&id) {
                continue;
            }
            if let Some(task) = world.get::<CurrentTask>(entity)
                && task.expected_end < now
            {
                stuck.entry(day).or_default().insert(id);
            }
            let Some(needs) = sim.needs_now(entity) else {
                continue;
            };
            let mins = min_needs.entry(day).or_default();
            for (need, &value) in &needs.values {
                let m = mins.entry(need.clone()).or_insert(value);
                *m = m.min(value);
            }
            for (rule, (watched, below, max)) in critical.iter().enumerate() {
                for need in watched {
                    let Some(&value) = needs.values.get(need) else {
                        continue;
                    };
                    let streak = need_streaks.entry((rule, id, need.clone())).or_insert(0);
                    if value >= *below {
                        *streak = 0;
                        continue;
                    }
                    *streak += SAMPLE_MINUTES;
                    // Genau einmal je Strähne melden.
                    if *streak > *max && *streak - SAMPLE_MINUTES <= *max {
                        let doing = world
                            .get::<CurrentTask>(entity)
                            .map_or("untätig", |t| t.interaction_id().unwrap_or(&t.task_id));
                        let block = world
                            .get::<DayPlans>(entity)
                            .and_then(|p| p.block_at(now))
                            .map_or("-", |b| b.kind.as_str());
                        violations.push(Violation {
                            day: day + 1,
                            at: now,
                            agent: Some(label(id)),
                            rule: "kritische Bedürfnisse".into(),
                            message: format!(
                                "{need} seit mehr als {max} min unter {below} (bis {:02}:{:02}, \
                                 zuletzt `{doing}` im Block {block})",
                                now.hour(),
                                now.minute()
                            ),
                        });
                    }
                }
            }
        }
        if now.tick_of_day() == 0 {
            let runs = sim.schedule_runs();
            hashes.push((format!("{:016x}", sim.state_hash()), runs - runs_before));
            runs_before = runs;
            let ledger = sim.ledger().clone();
            let day = now.day();
            if conserve && let Some(v) = check_money_conservation(&money_before, &ledger, day) {
                violations.push(Violation { at: now, ..v });
            }
            money_days.push(money_metrics(
                &money_before,
                &ledger,
                sim.world().resource::<Households>(),
            ));
            money_before = ledger;
            let goods = goods_metrics(&goods_before, &sim);
            if conserve_items {
                for v in check_item_conservation(
                    registry,
                    &sim,
                    &goods_before,
                    &goods,
                    &mut item_gaps,
                    day,
                ) {
                    violations.push(Violation { at: now, ..v });
                }
            }
            goods_before = sim.world().resource::<Items>().counters().clone();
            goods_days.push(goods);
        }
    }
    // Am Laufende offene Tasks zählen bis zum Ende.
    for (_, mut task) in std::mem::take(&mut open) {
        task.end = end;
        tasks.push(task);
    }

    let mut days = Vec::new();
    let residents_n = residents.len().max(1) as f64;
    let mut role_counts: BTreeMap<String, usize> = BTreeMap::new();
    for r in residents.values() {
        if let Some(role) = &r.role
            && registry
                .roles
                .get(role)
                .is_some_and(|d| !d.shifts.is_empty())
        {
            *role_counts.entry(role.clone()).or_default() += 1;
        }
    }
    for (day, (hash, schedule_runs)) in hashes.into_iter().enumerate() {
        let day = day as u64;
        let window = (SimTime::at(day, 0, 0), SimTime::at(day + 1, 0, 0));
        let mut sleep = 0;
        let mut travel = 0;
        let mut work: BTreeMap<String, u64> = BTreeMap::new();
        for t in &tasks {
            let tags = tags_of(registry, &t.interaction);
            if tags.iter().any(|tag| tag == "sleep")
                && let Some(arrived) = t.arrived
            {
                sleep += overlap((arrived, t.end), window);
            }
            // Ohne Ankunft (abgebrochen oder ersetzt) zählt der Weg bis
            // zum Ende des Tasks.
            travel += overlap((t.start, t.arrived.unwrap_or(t.end)), window);
            if t.duty
                && let Some(role) = residents.get(&t.agent).and_then(|r| r.role.clone())
            {
                *work.entry(role).or_default() += overlap((t.start, t.end), window);
            }
        }
        let hours = |ticks: u64| ticks as f64 / SimTime::TICKS_PER_HOUR as f64;
        days.push(DayMetrics {
            day: day + 1,
            hash,
            schedule_runs,
            sleep_hours: hours(sleep) / residents_n,
            meals: f64::from(meals.get(&day).copied().unwrap_or(0)) / residents_n,
            work_hours: role_counts
                .iter()
                .map(|(role, &n)| {
                    let w = work.get(role).copied().unwrap_or(0);
                    (role.clone(), hours(w) / n as f64)
                })
                .collect(),
            travel_minutes: travel as f64 / SimTime::TICKS_PER_MINUTE as f64 / residents_n,
            min_needs: min_needs.remove(&day).unwrap_or_default(),
            aborts: aborts.remove(&day).unwrap_or_default(),
            stuck_agents: stuck.get(&day).map_or(0, |s| s.len() as u32),
            queue_wait: wait_stats.queue_wait(day, &object_keys),
            impatience: wait_stats.impatience.get(&day).copied().unwrap_or(0),
            interruptions: wait_stats.interruptions.remove(&day).unwrap_or_default(),
            money: money_days.get(day as usize).cloned().unwrap_or_default(),
            goods: goods_days.get(day as usize).cloned().unwrap_or_default(),
            climate: ClimateMetrics {
                apartments: climate_samples
                    .remove(&day)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(flat, s)| {
                        let c = ApartmentClimate {
                            min: s.min,
                            mean: (s.sum / f64::from(s.count.max(1))) as f32,
                            hours_below_cold: f64::from(s.below) * SAMPLE_MINUTES as f64 / 60.0,
                        };
                        (flat, c)
                    })
                    .collect(),
                outside_hourly: (0..24)
                    .map(|h| {
                        outside_temperature(&climate_rules.outside_curve, SimTime::at(day, h, 0))
                    })
                    .collect(),
            },
        });
    }

    for expectation in &config.expectations {
        match expectation {
            Expectation::TaskDuration {
                max_minutes,
                allowed_tags,
            } => {
                let max = u64::from(*max_minutes) * SimTime::TICKS_PER_MINUTE;
                for t in &tasks {
                    let tags = tags_of(registry, &t.interaction);
                    let duration = t.duration_without_route();
                    if duration > max && !tags.iter().any(|tag| allowed_tags.contains(tag)) {
                        violations.push(Violation {
                            day: t.start.day() + 1,
                            at: t.start,
                            agent: Some(label(t.agent)),
                            rule: expectation.rule().into(),
                            message: format!(
                                "`{}` dauert ohne Weg {} min (ab {:02}:{:02}, erlaubt \
                                 {max_minutes} min)",
                                t.interaction,
                                duration / SimTime::TICKS_PER_MINUTE,
                                t.start.hour(),
                                t.start.minute()
                            ),
                        });
                    }
                }
            }
            Expectation::ShiftAttendance { min_share } => {
                let place_of = |object: ObjectId| place_of_object(&sim, object);
                check_attendance(
                    config,
                    registry,
                    &residents,
                    &tasks,
                    *min_share,
                    &label,
                    &place_of,
                    &mut violations,
                );
            }
            // während des Laufs geprüft
            Expectation::CriticalNeeds { .. }
            | Expectation::MoneyConservation
            | Expectation::ItemConservation => {}
            Expectation::OpeningTime { max_delay_minutes } => {
                check_opening(
                    config,
                    registry,
                    &sim,
                    &tasks,
                    u64::from(*max_delay_minutes),
                    &mut violations,
                );
            }
        }
    }
    // Stabil nach Zeitpunkt: Der erste Verstoß ist der früheste.
    violations.sort_by_key(|v| v.at);

    Ok(Report {
        scenario: config.name.clone(),
        district: config.districts.first().cloned().unwrap_or_default(),
        copies: config.districts.len(),
        seed: config.seed,
        residents: resident_count,
        days,
        violations,
    })
}

/// Geld-Erhaltung über einen Spieltag (`day` ist der 1-basierte Tag, der
/// gerade endete): Die Geldmenge darf sich nur um die protokollierten
/// Außenwelt-Ströme des Tages ändern, auf den Cent genau.
pub fn check_money_conservation(before: &Ledger, after: &Ledger, day: u64) -> Option<Violation> {
    let change = after.total_balance() - before.total_balance();
    let net = |l: &Ledger| l.total_inflow() - l.total_outflow();
    let flows = net(after) - net(before);
    let opened = after.total_opening() - before.total_opening();
    let gap = change - flows - opened;
    (gap != Money::ZERO).then(|| Violation {
        day,
        at: SimTime::at(day, 0, 0),
        agent: None,
        rule: Expectation::MoneyConservation.rule().into(),
        message: format!(
            "Geldmenge änderte sich um {change}, protokollierte Außenwelt-Ströme um {flows}: \
             {gap} ohne Gegenbuchung"
        ),
    })
}

/// Schlüssel eines Kontos im Report: `<viertel>/<einheit>` bei Betrieben.
fn account_key(account: &AccountId) -> String {
    match account {
        AccountId::Business(key) => key.clone(),
        other => other.to_string(),
    }
}

/// Waren-Kennzahlen am Ende eines Tages; Ströme als Differenz der Zähler zum
/// Vortag (`before`).
fn goods_metrics(before: &GoodsCounters, sim: &SimWorld) -> GoodsMetrics {
    let world = sim.world();
    let items = world.resource::<Items>();
    let after = items.counters();
    fn diff<K: Ord + Clone>(now: &BTreeMap<K, u64>, then: &BTreeMap<K, u64>) -> Vec<(K, u64)> {
        now.iter()
            .filter_map(|(k, n)| {
                let d = n - then.get(k).copied().unwrap_or(0);
                (d > 0).then(|| (k.clone(), d))
            })
            .collect()
    }
    let mut m = GoodsMetrics::default();
    for ((business, good), n) in diff(&after.sold, &before.sold) {
        *m.purchases
            .entry(format!("{}/{good}", account_key(&business)))
            .or_default() += n;
    }
    for (business, sum) in &after.revenue {
        let d = *sum - before.revenue.get(business).copied().unwrap_or_default();
        if d != Money::ZERO {
            *m.revenue.entry(account_key(business)).or_default() += d;
        }
    }
    for ((_, cause), n) in diff(&after.returned, &before.returned) {
        *m.returned.entry(cause.as_str().to_owned()).or_default() += n;
    }
    m.consumed = diff(&after.consumed, &before.consumed)
        .into_iter()
        .collect();
    for (_, item) in items.iter() {
        if matches!(item.location, ItemLocation::InObject { .. })
            && matches!(item.owner, Some(AccountId::Household(_)))
        {
            *m.stock_households.entry(item.good.clone()).or_default() += u64::from(item.qty);
        }
    }
    m.ownerless = items.ownerless_count() as u64;
    m.unpaid_without_task = city_sim::goods::unpaid_without_task(world) as u64;
    m
}

/// Waren-Erhaltung am Ende des Tages `day` (1-basiert, Issue #49): je
/// Warentyp die Erhaltungslücke, gemeldet an dem Tag, an dem sie sich ändert
/// (`gaps` hält die Lücke vom Vortag; eine bleibende Lücke wird nicht jeden
/// Tag neu gemeldet), dazu herrenlose Ware, unbezahlte Ware ohne Task, die
/// Welt-Invarianten und das Sicherheitsnetz (Rückgabe bei Taskende).
pub fn check_item_conservation(
    registry: &Registry,
    sim: &SimWorld,
    before: &GoodsCounters,
    metrics: &GoodsMetrics,
    gaps: &mut BTreeMap<String, i64>,
    day: u64,
) -> Vec<Violation> {
    let world = sim.world();
    let items = world.resource::<Items>();
    let violation = |message: String| Violation {
        day,
        at: SimTime::at(day, 0, 0),
        agent: None,
        rule: Expectation::ItemConservation.rule().into(),
        message,
    };
    let mut goods: BTreeSet<String> = registry.goods.keys().cloned().collect();
    goods.extend(items.iter().map(|(_, item)| item.good.clone()));
    let mut out = Vec::new();
    for good in goods {
        let gap = items.conservation_gap(&good);
        let previous = gaps.insert(good.clone(), gap).unwrap_or(0);
        if gap != previous {
            out.push(violation(format!("Ware `{good}`: Lücke {gap} (Tag {day})")));
        }
    }
    if metrics.ownerless > 0 {
        out.push(violation(format!(
            "{} Posten ohne Eigentümer",
            metrics.ownerless
        )));
    }
    // Enthält „unbezahlte Ware ohne Task“.
    for v in city_sim::goods::world_invariant_violations(world) {
        out.push(violation(v));
    }
    let net = |c: &GoodsCounters| -> u64 {
        c.returned
            .iter()
            .filter(|((_, cause), _)| *cause == ReturnCause::TaskEnded)
            .map(|(_, n)| n)
            .sum()
    };
    let caught = net(items.counters()) - net(before);
    if caught > 0 {
        out.push(violation(format!(
            "{caught} Stück zurückgegeben, weil ein Task mit unbezahlter Ware endete"
        )));
    }
    out
}

/// Geld-Kennzahlen am Ende eines Tages; Ströme als Differenz zum Vortag.
/// Minimum und Median zählen nur Kassen bestehender Haushalte: Die Kasse
/// eines weggezogenen Haushalts bleibt mit Stand null im Kontenbuch stehen
/// (Entscheidungsnotiz 0019).
fn money_metrics(before: &Ledger, after: &Ledger, current: &Households) -> MoneyMetrics {
    let diff = |now: &BTreeMap<FlowCategory, Money>, then: &BTreeMap<FlowCategory, Money>| {
        now.iter()
            .map(|(cat, sum)| {
                let previous = then.get(cat).copied().unwrap_or_default();
                (cat.as_str().to_owned(), *sum - previous)
            })
            .filter(|(_, d)| *d != Money::ZERO)
            .collect()
    };
    let mut households: Vec<Money> = Vec::new();
    let mut businesses = BTreeMap::new();
    for (id, account) in after.accounts() {
        match id {
            AccountId::Household(hh) if current.0.contains_key(hh) => {
                households.push(account.balance);
            }
            AccountId::Business(key) => {
                businesses.insert(key.clone(), account.balance);
            }
            _ => {}
        }
    }
    households.sort_unstable();
    MoneyMetrics {
        total: after.total_balance(),
        inflows: diff(after.inflows(), before.inflows()),
        outflows: diff(after.outflows(), before.outflows()),
        household_min: households.first().copied().unwrap_or_default(),
        household_median: households
            .get(households.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or_default(),
        businesses,
    }
}

fn handle_event(
    registry: &Registry,
    resident: &Resident,
    ev: &TaskEvent,
    open: &mut BTreeMap<AgentId, Task>,
    tasks: &mut Vec<Task>,
    meals: &mut BTreeMap<u64, u32>,
    aborts: &mut BTreeMap<u64, BTreeMap<String, u32>>,
) {
    match &ev.kind {
        TaskEventKind::Started { .. } => {
            if let Some(mut previous) = open.remove(&ev.agent) {
                previous.end = ev.at;
                tasks.push(previous);
            }
            // Bezeichnung und Pflicht (Entwurf #49, 8.3): Ein zusammengesetzter
            // Task aus `tasks.ron` heißt nach seiner ID und trägt die Tags aus
            // `allowed_in`; sonst zählt die Interaktion des ersten Schritts.
            let label = task_label(registry, ev);
            let duty = tags_of(registry, &label)
                .iter()
                .any(|t| resident.duty_tags.contains(t));
            open.insert(
                ev.agent,
                Task {
                    agent: ev.agent,
                    interaction: label,
                    object: ev.object_id,
                    start: ev.at,
                    // Summe aller Schrittwege (`StepStarted`, auch der des
                    // ersten Schritts).
                    route: 0,
                    arrived: None,
                    end: ev.at,
                    duty,
                },
            );
        }
        TaskEventKind::StepStarted { route_ticks } => {
            if let Some(task) = open.get_mut(&ev.agent) {
                task.route += route_ticks;
            }
        }
        TaskEventKind::Arrived { .. } => {
            // Bei mehrschrittigen Tasks zählt die erste Ankunft.
            if let Some(task) = open.get_mut(&ev.agent)
                && task.arrived.is_none()
            {
                task.arrived = Some(ev.at);
                task.object = task.object.or(ev.object_id);
            }
            // Mahlzeit: nur eine Interaktion mit Tag `eat`, nie die Tags
            // eines Tasks (Nehmen und Bezahlen sind keine Mahlzeit).
            if ev
                .interaction_id
                .as_deref()
                .is_some_and(|i| tags_of(registry, i).iter().any(|t| t == "eat"))
            {
                *meals.entry(ev.at.day()).or_default() += 1;
            }
        }
        TaskEventKind::Finished | TaskEventKind::Aborted(_) => {
            if let TaskEventKind::Aborted(reason) = ev.kind {
                *aborts
                    .entry(ev.at.day())
                    .or_default()
                    .entry(reason.as_str().to_owned())
                    .or_default() += 1;
            }
            if let Some(mut task) = open.remove(&ev.agent) {
                task.end = ev.at;
                tasks.push(task);
            }
        }
        // Schritt- und Kompensationsereignisse (Notiz 0021) zählt der Report
        // nicht; ein Task bleibt eine Zeile von Beginn bis Ende.
        TaskEventKind::StepFinished | TaskEventKind::CompensationRan { .. } => {}
        // Waren (Issue #49): Kennzahlen lesen die Zähler im Zustand
        // (`GoodsCounters`), nicht diese Ereignisse.
        TaskEventKind::GoodsTaken { .. }
        | TaskEventKind::GoodsPaid { .. }
        | TaskEventKind::GoodsReturned { .. } => {}
        // Warteschlangen und Unterbrechungen (Issue #48) zählt `WaitStats`;
        // eine Task-Zeile endet erst mit `Finished` oder `Aborted`.
        // `AwaitingPartners` zählt nie als Ankunft; `Arrived` kommt beim
        // gemeinsamen Start genau einmal.
        TaskEventKind::QueueJoined { .. }
        | TaskEventKind::QueueLeft { .. }
        | TaskEventKind::InterruptedBy { .. }
        | TaskEventKind::AwaitingPartners { .. } => {}
    }
}

/// Bezeichnung einer Task-Zeile (Entwurf #49, 8.3): die Task-ID bei einem
/// zusammengesetzten Task aus `tasks.ron`, sonst die Interaktion des ersten
/// Schritts (bei Ein-Schritt-Tasks gleich der Task-ID).
fn task_label(registry: &Registry, ev: &TaskEvent) -> String {
    if registry.tasks.contains_key(&ev.task_id) {
        return ev.task_id.clone();
    }
    ev.interaction_id
        .clone()
        .unwrap_or_else(|| ev.task_id.clone())
}

/// Tags einer Interaktion oder, für einen zusammengesetzten Task ohne
/// bekannte Interaktion, seine Planblock-Tags (`allowed_in`).
fn tags_of<'a>(registry: &'a Registry, interaction: &str) -> &'a [String] {
    match registry.interactions.get(interaction) {
        Some(i) => i.tags.as_slice(),
        None => registry
            .tasks
            .get(interaction)
            .map_or(&[], |t| t.allowed_in.as_slice()),
    }
}

/// Überlappung zweier halboffener Zeitintervalle in Ticks.
fn overlap((a0, a1): (SimTime, SimTime), (b0, b1): (SimTime, SimTime)) -> u64 {
    let start = a0.max(b0);
    let end = a1.min(b1);
    end.ticks().saturating_sub(start.ticks())
}

const fn weekday_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Montag",
        Weekday::Tuesday => "Dienstag",
        Weekday::Wednesday => "Mittwoch",
        Weekday::Thursday => "Donnerstag",
        Weekday::Friday => "Freitag",
        Weekday::Saturday => "Samstag",
        Weekday::Sunday => "Sonntag",
    }
}

/// Schichtzeit: Anteil des harten Arbeitsblocks, in dem der Agent einen
/// Pflicht-Task hatte (Weg dorthin eingeschlossen) oder am eigenen
/// Arbeitsort Personalessen hatte (Notiz 0025, E2: Pause im Laden). Das
/// Personalessen zählt ab der Ankunft am Tisch und nur, wenn der Tisch in
/// der Einheit des Arbeitsorts steht; Essen anderswo zählt nicht.
#[allow(clippy::too_many_arguments)]
fn check_attendance(
    config: &RunConfig,
    registry: &Registry,
    residents: &BTreeMap<AgentId, Resident>,
    tasks: &[Task],
    min_share: f32,
    label: &dyn Fn(AgentId) -> String,
    place_of: &dyn Fn(ObjectId) -> Option<PlaceId>,
    violations: &mut Vec<Violation>,
) {
    for (&id, resident) in residents {
        let Some(def) = resident.role.as_ref().and_then(|r| registry.roles.get(r)) else {
            continue;
        };
        for day in 0..config.days {
            let plan = generate_day_plan(config.seed, id, day, def);
            let minute = SimTime::TICKS_PER_MINUTE;
            let base = SimTime::at(day, 0, 0).ticks();
            for block in plan
                .blocks
                .iter()
                .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
            {
                let window = (
                    SimTime::from_ticks(base + u64::from(block.start_minute) * minute),
                    SimTime::from_ticks(base + u64::from(block.end_minute) * minute),
                );
                let worked: u64 = tasks
                    .iter()
                    .filter(|t| t.agent == id)
                    .filter_map(|t| {
                        if t.duty {
                            Some((t.start, t.end))
                        } else if t.interaction == STAFF_MEAL
                            && t.object
                                .and_then(place_of)
                                .is_some_and(|p| resident.workplace.contains(&p))
                        {
                            t.arrived.map(|a| (a, t.end))
                        } else {
                            None
                        }
                    })
                    .map(|interval| overlap(interval, window))
                    .sum();
                let length = window.1 - window.0;
                let share = worked as f64 / length as f64;
                if share < f64::from(min_share) {
                    violations.push(Violation {
                        day: day + 1,
                        at: window.0,
                        agent: Some(label(id)),
                        rule: "Schichtzeit".into(),
                        message: format!(
                            "{}: {:.0} % der Schicht {:02}:{:02}–{:02}:{:02} gearbeitet, \
                             verlangt {:.0} %",
                            weekday_name(Weekday::from_day_index(day)),
                            share * 100.0,
                            block.start_minute / 60,
                            block.start_minute % 60,
                            block.end_minute / 60,
                            block.end_minute % 60,
                            f64::from(min_share) * 100.0
                        ),
                    });
                }
            }
        }
    }
}

/// Öffnungszeit: Jeder Raum mit Öffnungszeiten, dessen Art Arbeitsplatz einer
/// Rolle ist, hat an jedem Öffnungstag spätestens `max_delay` Minuten nach
/// Öffnung Personal im Dienst (erste Ankunft an einer Pflicht in derselben
/// Einheit).
fn check_opening(
    config: &RunConfig,
    registry: &Registry,
    sim: &SimWorld,
    tasks: &[Task],
    max_delay: u64,
    violations: &mut Vec<Violation>,
) {
    let world = sim.world();
    let places = world.resource::<PlaceIndex>();
    let objects = world.resource::<ObjectIndex>();
    let unit_of = |place: PlaceId| places.meta(place).and_then(|m| m.unit_id.clone());
    let place_of = |object: ObjectId| {
        objects
            .0
            .get(&object)
            .and_then(|&e| world.get::<SmartObject>(e))
            .map(|o| o.place)
    };
    let workplace_kinds: BTreeSet<&str> = registry
        .roles
        .values()
        .filter_map(|r| r.workplace_kind.as_deref())
        .collect();
    let copies = config.districts.len() > 1;
    for district in &config.districts {
        let (Some(def), Some(layout)) = (
            registry.district(district),
            registry.district_layout(district),
        ) else {
            continue;
        };
        for unit in def.buildings.iter().flat_map(|b| &b.units) {
            for room in &unit.rooms {
                let Some(hours) = &room.opening_hours else {
                    continue;
                };
                if !workplace_kinds.contains(room.kind.as_str()) {
                    continue; // Betrieb ohne Personal-Rolle (z. B. Tafel)
                }
                let Some(unit_id) = layout.place_id(&room.id).and_then(unit_of) else {
                    continue;
                };
                for day in 0..config.days {
                    let weekday = Weekday::from_day_index(day);
                    if !hours.days.contains(&weekday) {
                        continue;
                    }
                    let open_at = SimTime::at(day, 0, 0)
                        + u64::from(hours.open_minute) * SimTime::TICKS_PER_MINUTE;
                    let first = tasks
                        .iter()
                        .filter(|t| t.duty)
                        .filter_map(|t| t.arrived.zip(t.object))
                        .filter(|&(a, _)| a.day() == day)
                        .filter(|&(_, o)| place_of(o).and_then(unit_of).as_ref() == Some(&unit_id))
                        .map(|(a, _)| a)
                        .min();
                    let deadline = open_at + max_delay * SimTime::TICKS_PER_MINUTE;
                    let opens = format!(
                        "{}{} ({}) öffnet am {} um {:02}:{:02}",
                        if copies {
                            format!("{district}: ")
                        } else {
                            String::new()
                        },
                        unit.name,
                        room.id,
                        weekday_name(weekday),
                        hours.open_minute / 60,
                        hours.open_minute % 60
                    );
                    let message = match first {
                        None => Some(format!("{opens}, aber den ganzen Tag kommt kein Personal")),
                        Some(at) if at > deadline => Some(format!(
                            "{opens}, Personal kommt erst {:02}:{:02}",
                            at.hour(),
                            at.minute()
                        )),
                        Some(_) => None,
                    };
                    if let Some(message) = message {
                        violations.push(Violation {
                            day: day + 1,
                            at: deadline,
                            agent: None,
                            rule: "Öffnungszeit".into(),
                            message,
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
