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
//!
//! LOD-Kennzahlen (Issue #120) kommen aus den Zählern der Zuweisung und der
//! Körperwege (Statistik, nicht im Hash).
//!
//! Betriebs-Kennzahlen (Issue #51) sind Tagesdifferenzen der Zähler in
//! `BusinessCounters` und der Bestand des Betriebs in `Items` am Tagesende;
//! „heute geschlossen“ liest den Öffnungsplan des Tages. Die Erwartung
//! „Ladenschluss“ und `restkunden_max_min` messen die Kundschaft in der
//! Einheit an zusätzlichen Haltepunkten nach jedem Ladenschluss aus dem
//! Zustand (`SimWorld::business_closings`, `SimWorld::customers_in`). Weil der
//! Lauf mit Ereignissprung gleich dem ohne ist, ändern sie nichts.
//!
//! Haushalts-Kennzahlen (Issue #52) sind Tagesdifferenzen der Zähler in
//! `HouseholdChores` und `GoodsCounters`, die Bezieher aus `BenefitStats`
//! und der Vorrat am Tagesende (alles Zustand). Nur
//! `notunterkunft_mit_wohnung` kommt aus den Task-Ereignissen.
//!
//! Instandhaltungs-Kennzahlen (Issue #54, Entwurf 9.1) lesen am Ende jedes
//! Tages die gehashten Zähler (`DefectCounters`, `CraftCounters`) und den
//! Zustand (`Defects`, `CraftJobs`, `ObjectState`); nur die Auslastung des
//! Handwerkers kommt aus den Task-Ereignissen. Die Erwartung
//! „Reparaturzeit“ prüft je Tag die an diesem Tag behobenen gemeldeten
//! Defekte und am Laufende die noch offenen (9.2).
//!
//! Kennzahlen zu Pfand und Leergut (Issue #79) stehen in [`deposit_report`], die
//! der Flaschensammler in [`collector_report`], die des Spielers in [`player_report`].
//!
//! Miet-Kennzahlen (Issue #55) lesen am Ende jedes Tages die gehashten
//! Verträge (`Contracts`), nie die Mietereignisse: Ströme sind
//! Tagesdifferenzen der Summen je Vertrag und der Zähler, Räumungen und
//! Auflösungen zählen aus den beendeten Verträgen.
//!
//! Zufriedenheit, Mietminderung und Auszüge aus Unzufriedenheit (Issue #56)
//! stehen in [`satisfaction`].
//!
//! Bänder über den ganzen Lauf und das Geldwachstum je Woche (Issue #58) stehen in
//! `bands`.
//!
//! Krankmeldungen (Issue #57) kommen aus den Ereignissen der Status-Effekte und
//! nehmen Tage aus „Schichtzeit“ und „Öffnungszeit“ aus. Aus denselben Ereignissen
//! und den laufenden Effekten am Tagesende entstehen die Kennzahlen zu Fällen,
//! Dauer, Krankmeldungen und Lohnausfall (Modul `status`).

use city_content::{
    AccessRule, BandMetric, Expectation, HouseholdKind, Occupancy, PlayerStartDef, Registry,
    ScenarioDef, ScenarioIntent, Supply, UnitKind, resolve_intents,
};
use city_core::{AgentId, FlowCategory, HouseholdId, Money, ObjectId, PlaceId, SimTime, Weekday};
use city_nav::NavBackend;
use city_nav::geometry::NavGeometry;
use city_nav_grid::GridBackend;
use city_sim::business::{
    BusinessCatalog, BusinessCounters, Businesses, DepositCounters, is_deposit_machine,
};
use city_sim::climate::outside_temperature;
use city_sim::components::PlayerControlled;
use city_sim::craft::{CRAFT_JOB_TASK, CraftJobs, JobStatus, STANDBY_TAG};
use city_sim::day_plan::generate_day_plan;
use city_sim::economy::CITY_OWNER;
use city_sim::household::{ChoreCounters, HouseholdChores, pantry_stock};
use city_sim::maintenance::{Defect, DefectCounters, Defects, UnitKey, WearCatalog};
use city_sim::objects::ObjectState;
use city_sim::player::run_up_line;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AbortReason, AccountId, BenefitStats, BlockHardness, BlockKind, Contract, ContractStats,
    Contracts, CurrentTask, DayPlans, EndCause, GoodsCounters, HouseholdMember, Households,
    ItemLocation, ItemStatus, Items, KnownPlaces, Ledger, LodStats, NavStats, ObjectIndex,
    PlaceIndex, ReturnCause, Role, SimWorld, SmartObject, StatusEvent, StuckKind, TaskEvent,
    TaskEventKind,
};
use satisfaction::SatisfactionMetrics;
use serde::Serialize;
use status::SickDays;
pub use status::StatusMetrics;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod bands;
pub mod collector_report;
pub mod deposit_report;
pub mod forage_report;
mod items_report;
pub mod package;
pub mod perf;
pub mod player_report;
#[cfg(feature = "profile")]
pub mod profile;
pub mod replay;
pub mod satisfaction;
pub mod save;
mod status;

pub use collector_report::{CollectorDay, CollectorMetrics, CollectorWeek};
pub use deposit_report::DepositMetrics;
pub use forage_report::ForageMetrics;
pub use items_report::LooseMetrics;
use player_report::PlayerLog;
pub use player_report::PlayerMetrics;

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
    /// Betriebe des Tages je Konto (`<viertel>/<einheit>`, Issue #51); leer
    /// ohne Betriebe.
    pub businesses: BTreeMap<String, BusinessMetrics>,
    /// Haushalte des Tages (Issue #52).
    pub household: HouseholdMetrics,
    /// Verschleiß, Defekte und Aufträge (Issue #54).
    pub maintenance: MaintenanceMetrics,
    /// Agenten in LOD 0 (Issue #120); ohne Fokus alles 0.
    pub lod: LodMetrics,
    /// Zufriedenheit der Mieter und Mietminderung (Issue #56).
    pub satisfaction: SatisfactionMetrics,
    /// Mietverträge (Issue #55).
    pub rent: RentMetrics,
    /// Status-Effekte, Krankmeldungen und Lohnausfall (Issue #57).
    pub status: StatusMetrics,
    /// Pfand und Leergut (Issue #79).
    pub deposit: DepositMetrics,
    /// Flaschensammler (Issue #79); ohne Sammler fehlt der Schlüssel.
    #[serde(skip_serializing_if = "CollectorMetrics::is_empty")]
    pub collectors: CollectorMetrics,
    /// Der Spieler: Postfach (Issue #165), Geld, Schichten und Bedürfnisse (#167); ohne
    /// Spieler im Szenario fehlt der Schlüssel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<PlayerMetrics>,
    /// Pfandsammeln des Spielers (Issue #177); ohne Spieler fehlt der Schlüssel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foraging: Option<ForageMetrics>,
}

/// Miete eines Spieltags (Issue #55). Ströme sind Tagesdifferenzen, Bestände
/// gelten am Tagesende. Schlüssel der Wohnungen ist `<viertel>/<wohnung>`, der
/// Eigentümer `<viertel>/<eigentümer>`. Der Spieler hat keinen Mietvertrag und
/// kommt nicht vor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RentMetrics {
    /// Belastungen des Tages (`miete_faellig`), davon voll (`miete_puenktlich`)
    /// und nicht voll gezahlt (`miete_verspaetet`).
    pub charges: u64,
    pub on_time: u64,
    pub late: u64,
    /// Aus Haushaltskassen gezahlt, pünktlich und nachgezahlt
    /// (`miete_gezahlt`).
    pub paid: Money,
    /// Rückstand (`rueckstand`) und Mahnstufe 0–3 (`mahnstufe`) jedes laufenden
    /// Vertrags.
    pub arrears: BTreeMap<String, Money>,
    pub dunning: BTreeMap<String, u64>,
    /// `mahnungen`, `zweite_mahnungen`, `kuendigungen` (des Vermieters).
    pub reminders: u64,
    pub second_reminders: u64,
    pub terminations: u64,
    /// Vertragsenden des Tages nach Grund (`raeumungen`, `aufloesungen`).
    pub evictions: u64,
    pub dissolutions: u64,
    /// `saeumnisgebuehren` und `forderungsausfall` (abgeschriebener Rückstand).
    pub fees: Money,
    pub written_off: Money,
    /// Je Eigentümer: gezahlte Bruttomiete ohne verrechnete Kaution
    /// (`miete_brutto`) und an den Versorger abgeführte Nebenkosten
    /// (`nebenkosten`), nur mit Werten.
    pub gross_by_owner: BTreeMap<String, Money>,
    pub utilities_by_owner: BTreeMap<String, Money>,
    /// Vermietbare Wohnungen ohne laufenden Vertrag (`leerstand`), siehe
    /// [`lettable_units`].
    pub vacant: u64,
    /// Summe der Kautionskonten (`kaution`).
    pub deposits: Money,
    /// Haushalte mit Wohnkostenanteil am Zahltag dieses Tages
    /// (`wohnkostenanteil_bezieher`).
    pub housing_recipients: u64,
}

/// LOD-Zuweisung eines Spieltags (Issue #120).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LodMetrics {
    /// Ticks dieses Tages mit mindestens einem Agenten in LOD 0.
    pub full_ticks: u64,
    /// Auf- und Abstufungen dieses Tages.
    pub promotions: u64,
    pub demotions: u64,
    /// Aufstufungen mitten auf einer Kante.
    pub promoted_en_route: u64,
    /// Größter waagerechter Abstand beim Aufstufen unterwegs zwischen dem
    /// Punkt aus LOD 2 und dem Körper, in mm seit dem Start.
    pub max_promote_offset_mm: u64,
    /// Größter Verzug eines Körpers hinter der Simulation, in Ticks seit dem
    /// Start.
    pub max_lag_ticks: u64,
    /// Wege, die Körper an diesem Tag gingen, auf Kanten und im Raum zu einem
    /// Slot.
    pub walks: u64,
    /// Festhänger dieses Tages (Issue #121): Körper gingen durch Wände,
    /// sprangen oder kamen weit nach ihrem Agenten an.
    pub stuck: u64,
    /// Unerreichbare Anfänge und Ziele, durch einen Punkt daneben ersetzt.
    pub displaced: u64,
    /// Wege Untätiger, die jemandem auswichen.
    pub sidesteps: u64,
    /// Wege Untätiger nach Hause, die ein Abbruch auf der Kante stehen ließ.
    pub sent_home: u64,
}

impl LodMetrics {
    /// Kennzahlen des Tages, an dessen Beginn die Zähler auf `before` standen und
    /// an dessen Ende auf `now`.
    fn since(
        (before, nav_before): &(LodStats, NavStats),
        (now, nav): &(LodStats, NavStats),
    ) -> Self {
        Self {
            full_ticks: now.full_ticks - before.full_ticks,
            promotions: now.promotions - before.promotions,
            demotions: now.demotions - before.demotions,
            promoted_en_route: now.promoted_en_route - before.promoted_en_route,
            max_promote_offset_mm: now.max_promote_offset_mm,
            max_lag_ticks: nav.max_lag_ticks,
            walks: walks(nav) - walks(nav_before),
            stuck: nav.stuck() - nav_before.stuck(),
            displaced: nav.displaced - nav_before.displaced,
            sidesteps: nav.sidesteps - nav_before.sidesteps,
            sent_home: nav.sent_home - nav_before.sent_home,
        }
    }
}

/// Wege der Körper seit dem Start, ohne die Untätiger.
const fn walks(stats: &NavStats) -> u64 {
    stats.edges + stats.inner
}

/// Instandhaltung am Ende eines Spieltags (Issue #54, Entwurf 9.1). Zähler
/// sind kumuliert seit dem Start, Bestände gelten am Tagesende. Schlüssel
/// der Typen ist die Objekttyp-ID (`faucet`, `radiator` …).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MaintenanceMetrics {
    /// Je Objekttyp: Ausfälle, Meldungen, Behebungen (mit und ohne Meldung).
    pub failures: BTreeMap<String, u64>,
    pub reports: BTreeMap<String, u64>,
    pub fixes: BTreeMap<String, u64>,
    /// Mittlere und größte Reaktionszeit Meldung → Behebung in Minuten, je
    /// Typ. Das Mittel teilt durch die Behebungen gemeldeter Defekte, nicht
    /// durch alle Behebungen (Kritik 1 I11).
    pub reaction_mean_minutes: BTreeMap<String, u32>,
    pub reaction_max_minutes: BTreeMap<String, u32>,
    /// Offene Defekte, davon ungemeldet.
    pub open_defects: u32,
    pub unreported_defects: u32,
    /// Alter des ältesten offenen gemeldeten Defekts in Minuten (für #60).
    pub oldest_open_minutes: Option<u32>,
    /// Aufträge in `Queued`, `Assigned` oder `Underway`.
    pub open_jobs: u32,
    /// Aufträge: vergeben, erledigt, storniert, mit Anfahrt, zurück in die
    /// Schlange (davon `Unreachable`), Zuteilung abgelaufen, aufgegeben,
    /// ohne Kosten storniert, Buchung gescheitert (Reparatur, Anfahrt).
    pub jobs_ordered: u64,
    pub jobs_done: u64,
    pub jobs_cancelled: u64,
    pub call_outs: u64,
    pub requeued: u64,
    pub requeued_unreachable: u64,
    pub assign_expired: u64,
    pub gave_up: u64,
    pub stale_cancelled: u64,
    pub unpaid: u64,
    pub call_out_unpaid: u64,
    /// Von der Eigentümer-Regel mangels Geld verschoben.
    pub deferred_for_funds: u64,
    /// Mittlere gemeldete Wartezeit über alle Vergaben, Minuten.
    pub quoted_wait_mean_minutes: u32,
    /// Auslastung der Handwerker an diesem Tag: Zeit in `craft.job` durch
    /// Zeit in `craft.job` und `craft.standby`, Promille; 0 ohne beides.
    pub craftsman_utilization_permille: u32,
    /// Gebuchte Kosten je Zahler (Reparatur und Anfahrt), ganze Cent.
    pub cost_by_payer: BTreeMap<String, i64>,
    /// Objekte mit Objekt-RNG unter ihrer Ausfallschwelle, je Typ (#58).
    pub below_threshold: BTreeMap<String, u32>,
    /// Verstöße gegen „Reparaturzeit“ an diesem Tag (9.2).
    pub repair_time_violations: u32,
}

impl MaintenanceMetrics {
    /// Ausfälle über alle Typen.
    pub fn failures_total(&self) -> u64 {
        self.failures.values().sum()
    }
}

/// Haushalts-Kennzahlen eines Spieltags (Issue #52, Entwurf 10). Ströme sind
/// Tagesdifferenzen gehashter Zähler, Bestände gelten am Tagesende.
/// Schlüssel der Aufgaben ist die Art (`groceries`, `food_bank`), der
/// Haushalte `<viertel>/<einheit>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HouseholdMetrics {
    /// Verteilt: um 04:00, neu verteilt und offen übernommen
    /// (`aufgaben_verteilt`).
    pub chores_assigned: BTreeMap<String, u64>,
    /// Offen angelegt (`aufgaben_offen`).
    pub chores_opened: BTreeMap<String, u64>,
    /// Erledigt (`aufgaben_erledigt`).
    pub chores_done: BTreeMap<String, u64>,
    /// Neu verteilt (`aufgaben_neu_verteilt`).
    pub chores_reassigned: BTreeMap<String, u64>,
    /// Doppelt erledigt, soll 0 sein (`aufgaben_doppelt`).
    pub chores_duplicate: BTreeMap<String, u64>,
    /// Verfallen, über alle Gründe (`aufgaben_verfallen`).
    pub chores_expired: BTreeMap<String, u64>,
    /// Tafel: ausgegebene Portionen je Haushalt (`tafel_ausgaben`).
    pub food_bank_portions: BTreeMap<String, u64>,
    /// Haushalte mit Sozialleistung am Zahltag dieses Tages
    /// (`sozialleistung_bezieher`).
    pub benefit_recipients: u32,
    /// Verbrauchte Portionen nach Quelle (`verbrauch_quelle`): „tafel“
    /// (Tag `food_bank`), sonst „gekocht“ (Tag `ingredient`), sonst
    /// „gekauft“ (Tag `food`). Zählt Verbrauch, nicht Mahlzeiten.
    pub consumed_by_source: BTreeMap<String, u64>,
    /// Vorrat (Portionen mit Tag `ingredient`) je Haushalt am Tagesende
    /// (`vorrat`), jeder Haushalt.
    pub pantry: BTreeMap<String, u64>,
    /// Tasks von Bewohnern mit Wohnung an Objekten der Notunterkunft
    /// (`notunterkunft_mit_wohnung`, soll 0 sein, solange nichts kaputt ist).
    /// Aus Ereignissen abgeleitet, kein Sim-Zustand.
    pub shelter_with_home: u64,
}

/// Kennzahlen eines Betriebs an einem Spieltag (Issue #51, Entwurf 9).
/// Ströme sind Tagesdifferenzen der Zähler in `BusinessCounters` (Zustand);
/// Bestand und „heute geschlossen“ gelten am Tagesende.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BusinessMetrics {
    /// Zufluss von Laufkundschaft (`laufkundschaft_cent`).
    pub walk_in_revenue: Money,
    /// Wareneinkauf: Lieferungen und Zutaten (`wareneinkauf_cent`, O6).
    pub purchase_cost: Money,
    /// Eigener Bestand in Objekten (Auslagen) je Ware am Tagesende
    /// (`bestand_stueck`), jede Ware des Sortiments.
    pub stock: BTreeMap<String, u64>,
    /// Geliefert je Ware (`geliefert_stueck`), nur gelieferte Waren.
    pub delivered: BTreeMap<String, u64>,
    /// Gebacken je Ware (`gebacken_stueck`), nur selbst hergestellte Waren.
    pub produced: BTreeMap<String, u64>,
    /// Abgang an Laufkundschaft je Ware (`laufkundschaft_stueck`).
    pub walk_in_units: BTreeMap<String, u64>,
    /// Ausverkauft-Minuten je Ware bei offenem Fenster (`ausverkauft_min`).
    pub sold_out_minutes: BTreeMap<String, u64>,
    /// Minuten mit offenem Kundenfenster (`geoeffnet_min`).
    pub open_minutes: u64,
    /// Ein Verkaufsraum wäre offen gewesen, hatte aber kein Kundenfenster
    /// (`heute_geschlossen`).
    pub closed_today: bool,
    /// Schichtverlängerung des gehaltenen Personals (`schichtverlaengerung_min`).
    pub extension_minutes: u64,
    /// Kundschaft, die zum Ladenschluss „Laden schließt“ bekam, auch
    /// Untätige ohne Task (`ladenschluss_gekehrt`, bis Issue #100
    /// `ladenschluss_abbrueche`). Echte Abbrüche stehen in `abbrueche` unter
    /// „Laden schließt“.
    pub swept: u64,
    /// Größter Abstand von einem Ladenschluss des Tages bis zum ersten
    /// Haltepunkt ohne Kundschaft in der Einheit (`restkunden_max_min`).
    /// Haltepunkte: der Tick nach dem Schluss und danach jede Minute, bis
    /// die Einheit leer ist (Issue #100), dazu die Prüfticks der Erwartung
    /// „Ladenschluss“.
    pub rest_max_minutes: u64,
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
    /// Posten ohne Eigentümer am Tagesende, die weder lose liegen noch in
    /// einem öffentlichen Behälter stecken (immer 0).
    pub ownerless: u64,
    /// Unbezahlte Posten bei Agenten ohne Task am Tagesende (immer 0).
    pub unpaid_without_task: u64,
    /// Lose Gegenstände (Issue #79).
    pub loose: LooseMetrics,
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
    /// Wachstum der Geldmenge in der Woche, die mit diesem Tag endet, vom Ende
    /// des ersten Zahltags an (`geldmenge_woche`, in Cent; Issue #58). An allen
    /// anderen Tagen fehlt der Schlüssel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week_growth: Option<Money>,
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
    /// Kontostand je NPC-Eigentümer (`<viertel>/<eigentümer>`, Issue #54).
    pub owners: BTreeMap<String, Money>,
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
    /// Ertrag der Flaschensammler je voller Woche (Issue #79); ohne fehlt der
    /// Schlüssel.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub collector_weeks: Vec<CollectorWeek>,
    /// Pfandsammeln des Spielers über den ganzen Lauf (Issue #177); ohne Spieler fehlt der
    /// Schlüssel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foraging: Option<ForageMetrics>,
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
            for (metric, key, n) in g.loose.csv_rows() {
                row(d.day, metric, key, n.to_string());
            }
            for (metric, key, value) in d.deposit.csv_rows() {
                row(d.day, metric, key, value);
            }
            for (metric, key, value) in d.collectors.csv_rows() {
                row(d.day, metric, key, value);
            }
            for (metric, key, n) in d.player.iter().flat_map(PlayerMetrics::csv_rows) {
                row(d.day, metric, key, n);
            }
            for (metric, key, n) in d.foraging.iter().flat_map(ForageMetrics::csv_rows) {
                row(d.day, metric, key, n);
            }
            // Betriebe (Issue #51): nur Konten mit Betriebsdefinition.
            for (business, b) in &d.businesses {
                row(
                    d.day,
                    "laufkundschaft_cent",
                    business,
                    b.walk_in_revenue.cents().to_string(),
                );
                row(
                    d.day,
                    "wareneinkauf_cent",
                    business,
                    b.purchase_cost.cents().to_string(),
                );
                for (metric, per_good) in [
                    ("bestand_stueck", &b.stock),
                    ("geliefert_stueck", &b.delivered),
                    ("gebacken_stueck", &b.produced),
                    ("laufkundschaft_stueck", &b.walk_in_units),
                    ("ausverkauft_min", &b.sold_out_minutes),
                ] {
                    for (good, n) in per_good {
                        row(d.day, metric, &format!("{business}/{good}"), n.to_string());
                    }
                }
                row(d.day, "geoeffnet_min", business, b.open_minutes.to_string());
                row(
                    d.day,
                    "heute_geschlossen",
                    business,
                    u8::from(b.closed_today).to_string(),
                );
                row(
                    d.day,
                    "schichtverlaengerung_min",
                    business,
                    b.extension_minutes.to_string(),
                );
                row(d.day, "ladenschluss_gekehrt", business, b.swept.to_string());
                row(
                    d.day,
                    "restkunden_max_min",
                    business,
                    b.rest_max_minutes.to_string(),
                );
            }
            // Haushalte (Issue #52): Ströme je Art bzw. Haushalt nur mit
            // Werten, Bezieher, Vorrat je Haushalt und Notunterkunft immer.
            let h = &d.household;
            for (metric, per_kind) in [
                ("aufgaben_verteilt", &h.chores_assigned),
                ("aufgaben_offen", &h.chores_opened),
                ("aufgaben_erledigt", &h.chores_done),
                ("aufgaben_neu_verteilt", &h.chores_reassigned),
                ("aufgaben_doppelt", &h.chores_duplicate),
                ("aufgaben_verfallen", &h.chores_expired),
                ("tafel_ausgaben", &h.food_bank_portions),
                ("verbrauch_quelle", &h.consumed_by_source),
            ] {
                for (key, n) in per_kind {
                    row(d.day, metric, key, n.to_string());
                }
            }
            row(
                d.day,
                "sozialleistung_bezieher",
                "",
                h.benefit_recipients.to_string(),
            );
            for (household, n) in &h.pantry {
                row(d.day, "vorrat", household, n.to_string());
            }
            row(
                d.day,
                "notunterkunft_mit_wohnung",
                "",
                h.shelter_with_home.to_string(),
            );
            for (hour, temp) in d.climate.outside_hourly.iter().enumerate() {
                row(
                    d.day,
                    "aussentemperatur",
                    &format!("{hour:02}"),
                    format!("{temp:.1}"),
                );
            }
            // Instandhaltung (Issue #54, Entwurf 9.1): angehängt; das Alter
            // des ältesten Mangels nur, wenn einer offen und gemeldet ist.
            let mm = &d.maintenance;
            row(d.day, "failures_total", "", mm.failures_total().to_string());
            row(d.day, "open_defects", "", mm.open_defects.to_string());
            row(d.day, "jobs_done", "", mm.jobs_done.to_string());
            if let Some(minutes) = mm.oldest_open_minutes {
                row(d.day, "oldest_open_minutes", "", minutes.to_string());
            }
            for (owner, balance) in &d.money.owners {
                row(
                    d.day,
                    "eigentuemer_cent",
                    owner,
                    balance.cents().to_string(),
                );
            }
            // LOD 0 (Issue #120): nur an Tagen, an denen es vorkam.
            let lod = &d.lod;
            if (lod.full_ticks, lod.promotions, lod.demotions) != (0, 0, 0) {
                for (metric, value) in [
                    ("lod0_ticks", lod.full_ticks),
                    ("lod0_aufgestuft", lod.promotions),
                    ("lod0_abgestuft", lod.demotions),
                    ("lod0_aufgestuft_unterwegs", lod.promoted_en_route),
                    ("lod0_abstand_max_mm", lod.max_promote_offset_mm),
                    ("lod0_verzug_max_ticks", lod.max_lag_ticks),
                    ("lod0_wege", lod.walks),
                    ("lod0_festhaenger", lod.stuck),
                    ("lod0_versetzt", lod.displaced),
                    ("lod0_ausgewichen", lod.sidesteps),
                    ("lod0_heimgegangen", lod.sent_home),
                ] {
                    row(d.day, metric, "", value.to_string());
                }
            }
            // Zufriedenheit, Mietminderung, Auszüge daraus (Issue #56).
            for (metric, key, value) in d.satisfaction.csv_rows() {
                row(d.day, metric, key, value);
            }
            // Miete (Issue #55): angehängt; je Eigentümer nur mit Werten.
            let r = &d.rent;
            let cents = |amount: Money| amount.cents().to_string();
            for (metric, value) in [
                ("miete_faellig", r.charges.to_string()),
                ("miete_puenktlich", r.on_time.to_string()),
                ("miete_verspaetet", r.late.to_string()),
                ("miete_gezahlt", cents(r.paid)),
            ] {
                row(d.day, metric, "", value);
            }
            for (unit, &arrears) in &r.arrears {
                row(d.day, "rueckstand", unit, cents(arrears));
            }
            for (unit, stage) in &r.dunning {
                row(d.day, "mahnstufe", unit, stage.to_string());
            }
            for (metric, value) in [
                ("mahnungen", r.reminders.to_string()),
                ("zweite_mahnungen", r.second_reminders.to_string()),
                ("kuendigungen", r.terminations.to_string()),
                ("raeumungen", r.evictions.to_string()),
                ("aufloesungen", r.dissolutions.to_string()),
                ("saeumnisgebuehren", cents(r.fees)),
                ("forderungsausfall", cents(r.written_off)),
            ] {
                row(d.day, metric, "", value);
            }
            for (metric, by_owner) in [
                ("miete_brutto", &r.gross_by_owner),
                ("nebenkosten", &r.utilities_by_owner),
            ] {
                for (owner, &amount) in by_owner {
                    row(d.day, metric, owner, cents(amount));
                }
            }
            for (metric, value) in [
                ("leerstand", r.vacant.to_string()),
                ("kaution", cents(r.deposits)),
                (
                    "wohnkostenanteil_bezieher",
                    r.housing_recipients.to_string(),
                ),
            ] {
                row(d.day, metric, "", value);
            }
            for (metric, key, value) in d.status.csv_rows() {
                row(d.day, metric, key, value);
            }
            if let Some(growth) = d.money.week_growth {
                row(d.day, "geldmenge_woche", "", cents(growth));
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
    /// Lokale Navigation für Körper in LOD 0 (Issue #119).
    pub nav: NavMode,
    /// Eingaben zu festen Zeiten für das erste Viertel (Issue #120).
    pub intents: Vec<ScenarioIntent>,
    /// Spieler im ersten Viertel (Notiz 0050).
    pub player: Option<PlayerStartDef>,
    /// Wann er einzieht; `None`: mit den Bewohnern bei Tick 0 (Notiz 0060).
    pub start: Option<SimTime>,
}

/// Lokale Navigation eines Laufs. Ohne Agenten in LOD 0 ändert sie weder
/// Verlauf noch Hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavMode {
    #[default]
    Off,
    /// Raster je Ort (`city_nav_grid`). Nur für ein einzelnes Viertel.
    Grid,
}

impl NavMode {
    /// Name auf der Kommandozeile und im Protokollkopf.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Grid => "grid",
        }
    }

    /// Umkehrung von [`name`](Self::name); `None` für einen unbekannten Namen.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Off, Self::Grid]
            .into_iter()
            .find(|mode| mode.name() == name)
    }
}

impl RunConfig {
    /// Lauf zu einem Szenario, das [`ScenarioDef::apply`] schon angenommen hat.
    pub fn from_scenario(scenario: &ScenarioDef) -> Self {
        Self {
            name: scenario.name.clone(),
            districts: scenario.districts(),
            seed: scenario.seed,
            days: scenario.days,
            load_agents: 0,
            expectations: scenario.expectations.clone(),
            nav: NavMode::Off,
            intents: scenario.intents.clone(),
            player: scenario.player.clone(),
            start: scenario.start_time().ok().flatten(),
        }
    }

    /// Ein Spieler, der erst im Lauf einzieht, mit Viertel und Zeit.
    fn late_player(&self) -> Option<(&str, &PlayerStartDef, SimTime)> {
        let district = self.districts.first()?;
        Some((district, self.player.as_ref()?, self.start?))
    }

    /// Wie [`Self::late_player`]. Ein Lauf, der vor dem Einzug endet, hätte nie einen
    /// Spieler und sagt das lieber gleich.
    fn entry(&self) -> Result<Option<SimTime>, String> {
        let entry = self.late_player().map(|(.., at)| at);
        match entry.filter(|&at| at >= SimTime::at(self.days, 0, 0)) {
            Some(at) => Err(format!(
                "Der Spieler zieht erst an Tag {} ein, der Lauf endet nach Tag {}; `--days` \
                 verlängert ihn",
                at.day() + 1,
                self.days
            )),
            None => Ok(entry),
        }
    }
}

/// Lässt den Spieler einziehen, der erst jetzt kommt.
fn move_in(sim: &mut SimWorld, config: &RunConfig, registry: &Registry) -> Result<(), String> {
    let Some((district, player, _)) = config.late_player() else {
        return Ok(());
    };
    sim.spawn_player(registry, district, player)
        .map(|_| ())
        .map_err(|e| format!("Spieler: {e}"))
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
    /// Haushalt beim Start; sein Abgang beendet die Schichten.
    household: Option<HouseholdId>,
    /// Orte der Einheit seines Arbeitsorts (Laden mit Personalraum bzw.
    /// Lager), leer ohne Arbeitsort im Viertel. Für die Schichtzeit: Das
    /// Personalessen zählt nur hier (Notiz 0025, E2).
    workplace: BTreeSet<PlaceId>,
}

/// Bewohner mit Ort (ohne Last-Agenten ohne `Location` und ohne Spieler, denn
/// der entscheidet nicht selbst), je mit Rolle,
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
            if world.get::<PlayerControlled>(e).is_some() {
                return None;
            }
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
                    household: world.get::<HouseholdMember>(e).map(|m| m.0),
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

/// Baut die Welt eines Laufs, wie sie der Spieler vorfindet: Viertel in Reihenfolge,
/// Spieler, Last-Agenten, Navigation, Intents, auch die nach dem Ende des Laufs; die
/// bleiben ungenutzt. Zieht der Spieler später ein, rechnet sie bis dahin vor
/// ([`SimWorld::run_to_entry`]). Liefert die Welt mit der Zahl der Bewohner.
pub fn build_world(config: &RunConfig, registry: &Registry) -> Result<(SimWorld, usize), String> {
    let (mut sim, residents) = build_quarter(config, registry)?;
    if let Some((district, player, at)) = config.late_player() {
        sim.run_to_entry(registry, district, player, at, |_| ())
            .map_err(|e| format!("Spieler: {e}"))?;
    }
    Ok((sim, residents))
}

/// [`build_world`] bei Tick 0. Ein Spieler mit [`RunConfig::start`] fehlt noch, für ihn
/// ist [`move_in`].
fn build_quarter(config: &RunConfig, registry: &Registry) -> Result<(SimWorld, usize), String> {
    let mut sim = SimWorld::new(config.seed, registry);
    let mut residents = 0;
    for district in &config.districts {
        residents += sim
            .populate_district(registry, district)
            .map_err(|e| format!("Viertel `{district}`: {e}"))?
            .residents;
    }
    if let (Some(player), Some(district), None) =
        (&config.player, config.districts.first(), config.start)
    {
        sim.spawn_player(registry, district, player)
            .map_err(|e| format!("Spieler: {e}"))?;
    }
    // Anonyme Last-Agenten; kleine IDs kollidieren nie mit generierten.
    for i in 0..config.load_agents {
        sim.spawn_agent(AgentId(i));
    }
    if config.nav == NavMode::Grid {
        let (backend, geometry) = grid_nav(registry, &config.districts)?;
        sim.set_nav(backend, geometry)
            .map_err(|e| format!("Raster-Navigation: {e}"))?;
    }
    if let Some(district) = config.districts.first() {
        let intents =
            resolve_intents(registry, district, &config.intents).map_err(|e| e.to_string())?;
        for (tick, intent) in intents {
            sim.push_intent(tick, intent)
                .map_err(|e| format!("Intent für {tick}: {e}"))?;
        }
    }
    Ok((sim, residents))
}

/// Raster-Navigation des einzigen Viertels. Eine Geometrie gilt für genau ein
/// Viertel; Kopien lehnt sie ab.
fn grid_nav(
    registry: &Registry,
    districts: &[String],
) -> Result<(Arc<dyn NavBackend>, NavGeometry), String> {
    let [district] = districts else {
        return Err(format!(
            "Raster-Navigation: nur ein Viertel, nicht {}",
            districts.len()
        ));
    };
    let geometry = city_graybox::registry_nav_geometry(registry, district)
        .ok_or_else(|| format!("Raster-Navigation: Viertel `{district}` fehlt"))?;
    Ok((Arc::new(GridBackend), geometry))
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
    // Der Report zählt ab Tag 1, auch wenn der Spieler später einzieht: So stehen die
    // Hashes des Viertels davor mit da und sind die eines Laufs ohne ihn (Notiz 0060).
    let entry = config.entry()?;
    let (mut sim, resident_count) = build_quarter(config, registry)?;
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
    let no_unreachable = config.expectations.contains(&Expectation::NoUnreachable);
    let min_walks: Vec<u32> = config
        .expectations
        .iter()
        .filter_map(|e| match e {
            Expectation::NoStuckBodies { min_walks_per_day } => Some(*min_walks_per_day),
            _ => None,
        })
        .collect();
    let place_key = |place: PlaceId| -> String {
        let mut layouts = config.districts.iter();
        let key = layouts.find_map(|d| registry.district_layout(d)?.place_key(place));
        key.map_or_else(|| format!("{place:?}"), str::to_owned)
    };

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
    let deposit_backed = config.expectations.contains(&Expectation::DepositBacked);
    let mut goods_days: Vec<GoodsMetrics> = Vec::new();
    let mut goods_before = sim.world().resource::<Items>().counters().clone();
    let mut item_gaps: BTreeMap<String, i64> = BTreeMap::new();
    let climate_rules = &registry.balance.climate;
    let mut climate_samples: BTreeMap<u64, BTreeMap<String, ClimateSamples>> = BTreeMap::new();
    // Betriebe (Issue #51): Kennzahlen je Tag und Ladenschluss-Haltepunkte.
    let mut business_days: Vec<BTreeMap<String, BusinessMetrics>> = Vec::new();
    let mut business_before = business_counters(&sim);
    let mut closings = ClosingWatch::new(&config.expectations);
    // Haushalte (Issue #52): Schlüssel aller Haushalte vom Start und des Spielers ab
    // seinem Einzug (auch nach einem Wegzug), Zähler für die Tagesdifferenzen, Orte der Notunterkunft.
    let mut household_keys = household_keys_of(&sim);
    let mut household_days: Vec<HouseholdMetrics> = Vec::new();
    let mut chores_before = sim.world().resource::<HouseholdChores>().counters.clone();
    let shelter = shelter_places(registry, &config.districts);
    let mut shelter_with_home: BTreeMap<u64, u64> = BTreeMap::new();
    // Instandhaltung (Issue #54): Kennzahlen je Tag und die Erwartung
    // „Reparaturzeit“, geprüft an jedem Tagesende für die seit der letzten
    // Prüfung behobenen Defekte (Entwurf 9.2, Kritik 1 I11).
    let mut maintenance_days: Vec<MaintenanceMetrics> = Vec::new();
    let repair_limits: Vec<u32> = config
        .expectations
        .iter()
        .filter_map(|e| match e {
            Expectation::RepairTime { max_hours } => Some(*max_hours),
            _ => None,
        })
        .collect();
    let mut repair_checked = sim.now();
    let lettable = lettable_units(registry, &config.districts);
    let player_units = player_units(registry, &config.districts);
    let mut satisfaction_days: Vec<SatisfactionMetrics> = Vec::new();
    let mut rent_days: Vec<RentMetrics> = Vec::new();
    let mut rent_before = sim.contracts().clone();
    let rent_on_time = config.expectations.contains(&Expectation::RentOnTime);
    let reduction_rates: Vec<satisfaction::ReductionRates> = config
        .expectations
        .iter()
        .filter_map(|e| match *e {
            Expectation::RentReduction {
                heating_percent: heating,
                other_percent: other,
            } => Some(satisfaction::ReductionRates { heating, other }),
            _ => None,
        })
        .collect();
    // Status-Effekte (Issue #57): alle Ereignisse des Laufs.
    let mut status_events: Vec<StatusEvent> = Vec::new();
    let mut status_days: Vec<StatusMetrics> = Vec::new();
    let mut deposit_days: Vec<DepositMetrics> = Vec::new();
    let mut empties = deposit_report::EmptiesLog::default();
    let round = |r: &Resident| {
        r.duty_tags
            .iter()
            .any(|t| t == collector_report::ROUND_TASK)
    };
    let collectors = residents.iter().filter(|(_, r)| round(r));
    let mut collectors =
        collector_report::CollectorLog::new(collectors.map(|(&id, _)| id).collect());
    let mut player_days: Vec<Option<PlayerMetrics>> = Vec::new();
    let mut player_log = PlayerLog::new(registry, &config.expectations);
    let mut forage_log = forage_report::ForageLog::default();
    let mut lod_days: Vec<LodMetrics> = Vec::new();
    let mut lod_before = (sim.lod_stats(), sim.nav_stats());

    let step = SAMPLE_MINUTES * SimTime::TICKS_PER_MINUTE;
    let end = SimTime::at(config.days, 0, 0);
    let mut runs_before = sim.schedule_runs();
    while sim.now() < end {
        let target = SimTime::from_ticks((sim.now().ticks() + step).min(end.ticks()));
        // Zusätzliche Haltepunkte nach den Ladenschlüssen im Abschnitt
        // (Entwurf 8, F10) und beim Einzug des Spielers; der letzte ist `target`.
        for stop in closings.plan(&sim, target) {
            if let Some(at) = entry.filter(|&at| at >= sim.now() && at < stop) {
                sim.run_until(at, true);
                move_in(&mut sim, config, registry)?;
                household_keys.extend(household_keys_of(&sim));
                eprintln!("{}", run_up_line(at, at));
            }
            sim.run_until(stop, true);
            closings.observe(&sim, &label, &mut violations);
        }
        hook(&mut sim);
        let now = sim.now();
        // Ereignisse liegen im abgelaufenen Abschnitt.
        let has_player = config.player.is_some() && entry.is_none_or(|at| at < now);
        if has_player {
            player_log.sample(&sim, SAMPLE_MINUTES, &mut violations);
        }
        let player = sim.player();
        for ev in sim.drain_task_events() {
            forage_log.observe_task(player, &ev);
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
            if no_unreachable {
                violations.extend(check_unreachable(&ev, &label, &object_keys));
            }
            if uses_shelter_with_home(&sim, &shelter, &ev) {
                *shelter_with_home.entry(ev.at.day()).or_default() += 1;
            }
        }
        status_events.extend(sim.drain_status_events());
        let empties_events = sim.drain_empties_events();
        collectors.observe(&sim, &empties_events);
        forage_log.observe_empties(&sim, &empties_events);
        empties.extend(empties_events);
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
        if now.tick_of_day() == 3 * SimTime::TICKS_PER_HOUR {
            closings.night(&sim, &label, &mut violations);
        }
        if now.tick_of_day() == 0 {
            if let Some(at) = entry.filter(|&at| at > now) {
                eprintln!("{}", run_up_line(now, at));
            }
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
                sim.player_household(),
            ));
            money_before = ledger;
            let goods = goods_metrics(&goods_before, &sim);
            if deposit_backed {
                let counters = business_counters(&sim);
                for message in check_deposit_backed(&counters) {
                    violations.push(Violation {
                        day,
                        at: now,
                        agent: None,
                        rule: Expectation::DepositBacked.rule().into(),
                        message,
                    });
                }
            }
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
            deposit_days.push(DepositMetrics::measure(
                &goods_before,
                &business_before,
                &mut empties,
                &sim,
                day - 1,
            ));
            goods_before = sim.world().resource::<Items>().counters().clone();
            household_days.push(household_metrics(
                registry,
                &chores_before,
                &sim,
                &goods,
                &household_keys,
                day - 1,
            ));
            chores_before = sim.world().resource::<HouseholdChores>().counters.clone();
            goods_days.push(goods);
            business_days.push(business_metrics(&business_before, &sim, day - 1));
            business_before = business_counters(&sim);
            closings.forget_before(now);
            let mut maintenance = maintenance_metrics(&sim, now);
            for &max_hours in &repair_limits {
                let found = check_repair_time(
                    sim.defects(),
                    sim.craft_jobs(),
                    &object_keys,
                    max_hours,
                    (repair_checked, now),
                    None,
                );
                maintenance.repair_time_violations += found.len() as u32;
                violations.extend(found);
            }
            repair_checked = now;
            maintenance_days.push(maintenance);
            satisfaction_days.push(SatisfactionMetrics::of(&sim, day - 1));
            rent_days.push(rent_metrics(&rent_before, &sim, &lettable, day - 1));
            if rent_on_time {
                violations.extend(check_rent_on_time(
                    &rent_before,
                    sim.contracts(),
                    &player_units,
                    now,
                ));
            }
            for &rates in &reduction_rates {
                violations.extend(satisfaction::check_rent_reduction(
                    sim.contracts(),
                    sim.defects(),
                    registry,
                    &object_keys,
                    rates,
                    now,
                ));
            }
            rent_before = sim.contracts().clone();
            let active = status::active_cases(&sim, &residents);
            status_days.push(status::metrics(&status_events, active, &residents, day - 1));
            // Nach dem Szenario und nicht nach dem Agenten: Den gibt es nach einer
            // Räumung nicht mehr, ihre Nachricht schon.
            player_days.push(has_player.then(|| player_log.finish_day(&sim, &mut violations)));
            let lod_now = (sim.lod_stats(), sim.nav_stats());
            lod_days.push(LodMetrics::since(&lod_before, &lod_now));
            for &min in &min_walks {
                let (before, stats) = (&lod_before.1, &lod_now.1);
                let found = check_stuck_bodies(before, stats, min, now, &label, &place_key);
                violations.extend(found);
            }
            lod_before = lod_now;
        }
    }
    // „Reparaturzeit“ am Laufende: offene gemeldete Defekte (9.2).
    for &max_hours in &repair_limits {
        let found = check_repair_time(
            sim.defects(),
            sim.craft_jobs(),
            &object_keys,
            max_hours,
            (repair_checked, sim.now()),
            Some(sim.now()),
        );
        if let Some(last) = maintenance_days.last_mut() {
            last.repair_time_violations += found.len() as u32;
        }
        violations.extend(found);
    }
    player_log.finish(end, &mut violations);
    let (forage_days, foraging) = forage_log.finish(end);
    for rule in &config.expectations {
        violations.extend(forage_report::check(rule, &foraging, end));
    }
    // Am Laufende noch nicht leer gesehene Einheiten zählen bis zum Ende.
    closings.flush(end);
    // Am Laufende offene Tasks zählen bis zum Ende.
    for (_, mut task) in std::mem::take(&mut open) {
        task.end = end;
        tasks.push(task);
    }

    let mut days = Vec::new();
    // Kennzahlen je Kopf und je Rolle teilen durch den Stand vom Start, auch
    // nach einem Auszug.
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
        // Handwerker (Issue #54): Zeit im Auftrag und in Bereitschaft.
        let mut craft_job = 0;
        let mut craft_standby = 0;
        for t in &tasks {
            let tags = tags_of(registry, &t.interaction);
            if t.interaction == CRAFT_JOB_TASK {
                craft_job += overlap((t.start, t.end), window);
            } else if tags.iter().any(|tag| tag == STANDBY_TAG) {
                craft_standby += overlap((t.start, t.end), window);
            }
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
        let collected = |agent: AgentId| -> u64 {
            let own = tasks.iter().filter(|t| {
                let task = t.interaction.as_str();
                t.agent == agent
                    && [collector_report::ROUND_TASK, collector_report::RETURN_TASK].contains(&task)
            });
            own.map(|t| overlap((t.start, t.end), window)).sum()
        };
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
            deposit: deposit_days.get(day as usize).cloned().unwrap_or_default(),
            collectors: collectors.finish_day(day, collected),
            player: player_days.get(day as usize).cloned().flatten(),
            foraging: (config.player.is_some())
                .then(|| forage_days.get(&day).cloned().unwrap_or_default()),
            goods: goods_days.get(day as usize).cloned().unwrap_or_default(),
            household: HouseholdMetrics {
                shelter_with_home: shelter_with_home.get(&day).copied().unwrap_or(0),
                ..household_days
                    .get(day as usize)
                    .cloned()
                    .unwrap_or_default()
            },
            maintenance: MaintenanceMetrics {
                craftsman_utilization_permille: permille(craft_job, craft_job + craft_standby),
                ..maintenance_days
                    .get(day as usize)
                    .cloned()
                    .unwrap_or_default()
            },
            businesses: {
                let mut b = business_days.get(day as usize).cloned().unwrap_or_default();
                for (key, minutes) in closings.rest_max.remove(&day).unwrap_or_default() {
                    if let Some(m) = b.get_mut(&key) {
                        m.rest_max_minutes = minutes;
                    }
                }
                b
            },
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
            lod: lod_days.get(day as usize).copied().unwrap_or_default(),
            satisfaction: satisfaction_days
                .get(day as usize)
                .cloned()
                .unwrap_or_default(),
            rent: rent_days.get(day as usize).cloned().unwrap_or_default(),
            status: status_days.get(day as usize).cloned().unwrap_or_default(),
        });
    }

    let totals: Vec<Money> = days.iter().map(|d| d.money.total).collect();
    let first_payment_week = registry.balance.money.wages.first_payment_week;
    let weeks = bands::weekly_growth(&totals, first_payment_week);
    for &(day, growth) in &weeks {
        days[day as usize - 1].money.week_growth = Some(growth);
    }
    let departed = departures(sim.contracts());
    let left = |agent| departed.get(&residents.get(&agent)?.household?).copied();
    let collector_days: Vec<&CollectorMetrics> = days.iter().map(|d| &d.collectors).collect();
    let sick = status::sick_days(&status_events);
    let collector_weeks = collectors.weeks(&collector_days, left, &sick);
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
            Expectation::ShiftAttendance { min_share, roles } => {
                let place_of = |object: ObjectId| place_of_object(&sim, object);
                check_attendance(
                    config,
                    registry,
                    &residents,
                    &sick,
                    &departures(sim.contracts()),
                    &tasks,
                    *min_share,
                    roles,
                    &label,
                    &place_of,
                    &mut violations,
                );
            }
            Expectation::NewEmpties {
                min_per_open_day,
                max_per_open_day,
                min_zones,
                min_resident_drinks,
            } => {
                let deposit: Vec<&DepositMetrics> = days.iter().map(|d| &d.deposit).collect();
                let per_day = u64::from(*min_per_open_day)..=u64::from(*max_per_open_day);
                let least = [*min_zones, *min_resident_drinks].map(u64::from);
                for (day, message) in deposit_report::check_new_empties(&deposit, &per_day, least) {
                    violations.push(Violation {
                        day,
                        at: SimTime::at(day, 0, 0),
                        agent: None,
                        rule: expectation.rule().into(),
                        message,
                    });
                }
            }
            Expectation::CollectorIncome { min, max } => {
                let found =
                    collector_report::check_income(&collector_weeks, (*min, *max), config.days);
                for (day, agent, message) in found {
                    violations.push(Violation {
                        day,
                        at: SimTime::at(day, 0, 0),
                        agent: agent.map(label),
                        rule: expectation.rule().into(),
                        message,
                    });
                }
            }
            Expectation::Band { metric, min, max } => {
                let limits = bands::Limits {
                    min: *min,
                    max: *max,
                };
                let found = match metric {
                    BandMetric::MoneyGrowthPerWeek => {
                        bands::check_growth(&weeks, limits, config.days)
                    }
                    BandMetric::Evictions => {
                        let per_day: Vec<u64> = days.iter().map(|d| d.rent.evictions).collect();
                        bands::check_total("Räumungen", &per_day, limits)
                    }
                    BandMetric::TenantMoveOuts => {
                        let per_day = days.iter().map(|d| d.satisfaction.move_outs);
                        let per_day: Vec<u64> = per_day.collect();
                        bands::check_total("Auszüge nach Kündigung des Mieters", &per_day, limits)
                    }
                    BandMetric::BusinessDaysNegative => {
                        let balances: Vec<_> = days.iter().map(|d| &d.money.businesses).collect();
                        bands::check_negative_days(&balances, limits)
                    }
                };
                for (day, message) in found {
                    violations.push(Violation {
                        day,
                        at: SimTime::at(day, 0, 0),
                        agent: None,
                        rule: expectation.rule().into(),
                        message,
                    });
                }
            }
            // während des Laufs geprüft
            Expectation::CriticalNeeds { .. }
            | Expectation::MoneyConservation
            | Expectation::ItemConservation
            | Expectation::ClosingTime { .. }
            | Expectation::RepairTime { .. }
            | Expectation::NoUnreachable
            | Expectation::NoStuckBodies { .. }
            | Expectation::RentOnTime
            | Expectation::RentReduction { .. }
            | Expectation::DepositBacked
            | Expectation::PlayerSurvives { .. }
            | Expectation::PlayerRentOnTime { .. }
            | Expectation::PlayerLivesOnWork { .. }
            | Expectation::PlayerForages { .. } => {}
            Expectation::OpeningTime { max_delay_minutes } => {
                check_opening(
                    config,
                    registry,
                    &sim,
                    &residents,
                    &sick,
                    &departures(sim.contracts()),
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
        collector_weeks,
        foraging: config.player.is_some().then_some(foraging),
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

/// Erreichbarkeit: Bricht der Task eines Bewohners mit „Ziel unerreichbar“ ab,
/// ist das ein Verstoß; das Objekt am Ziel nennt er, soweit das Ereignis es
/// kennt. Andere Ereignisse und Gründe zählen nicht.
fn check_unreachable(
    ev: &TaskEvent,
    label: &impl Fn(AgentId) -> String,
    object_keys: &BTreeMap<ObjectId, String>,
) -> Option<Violation> {
    let hit = ev.kind == TaskEventKind::Aborted(AbortReason::Unreachable);
    let target = ev.object_id.and_then(|object| object_keys.get(&object));
    let target = target.map_or_else(String::new, |key| format!(": `{key}`"));
    hit.then(|| Violation {
        day: ev.at.day() + 1,
        at: ev.at,
        agent: Some(label(ev.agent)),
        rule: Expectation::NoUnreachable.rule().into(),
        message: format!("`{}` bricht ab, Ziel unerreichbar{target}", ev.task_id),
    })
}

/// Festhänger des Spieltags, der um `end` endet und an dessen Beginn die Zähler
/// auf `before` standen: ein Verstoß für alle zusammen, mit Ort, Agent und Zeit
/// des letzten, und einer, wenn Körper weniger als `min_walks` Wege gingen.
fn check_stuck_bodies(
    before: &NavStats,
    stats: &NavStats,
    min_walks: u32,
    end: SimTime,
    label: &impl Fn(AgentId) -> String,
    place_key: &impl Fn(PlaceId) -> String,
) -> Vec<Violation> {
    let rule = Expectation::NoStuckBodies {
        min_walks_per_day: min_walks,
    };
    let violation = |at, agent, message| Violation {
        day: end.day(),
        at,
        agent,
        rule: rule.rule().into(),
        message,
    };
    let mut out = Vec::new();
    let stuck = stats.stuck() - before.stuck();
    if stuck > 0 {
        let (at, agent, last) = match stats.last_stuck {
            Some(s) => {
                let what = match s.kind {
                    StuckKind::Fallback => "kein Weg",
                    StuckKind::Resync => "umgesetzt",
                    StuckKind::Late => "zu spät",
                };
                let last = format!("; zuletzt {what} in `{}`", place_key(s.place));
                (s.at, Some(label(s.agent)), last)
            }
            None => (end, None, String::new()),
        };
        let message = format!(
            "{stuck} Festhänger: {} Ersatzstrecken, {} Abgleiche, {} Verspätungen{last}",
            stats.fallbacks - before.fallbacks,
            stats.resyncs - before.resyncs,
            stats.late - before.late
        );
        out.push(violation(at, agent, message));
    }
    let walks = walks(stats) - walks(before);
    if walks < u64::from(min_walks) {
        let message = format!("Körper gehen {walks} Wege, erwartet sind mindestens {min_walks}");
        out.push(violation(end, None, message));
    }
    out
}

/// Schlüssel eines Kontos im Report: `<viertel>/<einheit>` bei Betrieben.
fn account_key(account: &AccountId) -> String {
    match account {
        AccountId::Business(key) => key.clone(),
        other => other.to_string(),
    }
}

/// Schlüssel eines Zahlers in den Instandhaltungs-Kennzahlen (Issue #54):
/// `<viertel>/<eigentümer>` bzw. `<viertel>/<einheit>` ohne Kontoart, sonst
/// die Anzeige des Kontos (Haushalt).
fn payer_key(account: &AccountId) -> String {
    match account {
        AccountId::Owner(key) | AccountId::Business(key) => key.clone(),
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
    m.ownerless = city_sim::goods::loose::ownerless_misplaced(world) as u64;
    m.unpaid_without_task = city_sim::goods::unpaid_without_task(world) as u64;
    m.loose = LooseMetrics::measure(before, sim);
    m
}

/// Wohnungen, die ein privater Eigentümer vermietet: ohne die Spielerwohnung und
/// ohne Gebäude der Stadt.
fn lettable_units(registry: &Registry, districts: &[String]) -> Vec<UnitKey> {
    let mut units = Vec::new();
    for def in districts.iter().filter_map(|d| registry.district(d)) {
        let private = def.buildings.iter().filter(|b| b.owner != CITY_OWNER);
        let flats = private.flat_map(|b| &b.units).filter(|u| {
            u.kind == UnitKind::Apartment && !matches!(u.occupancy, Some(Occupancy::Player))
        });
        units.extend(flats.map(|u| UnitKey(format!("{}/{}", def.id, u.id))));
    }
    units
}

/// Wohnungen mit `occupancy: Player`. Über den Schlüssel erkennt man den Vertrag des
/// Spielers auch, wenn es ihn nicht mehr gibt.
fn player_units(registry: &Registry, districts: &[String]) -> Vec<UnitKey> {
    let defs = districts.iter().filter_map(|d| registry.district(d));
    defs.filter_map(|def| {
        let (_, unit) = def.player_unit()?;
        Some(UnitKey(format!("{}/{}", def.id, unit.id)))
    })
    .collect()
}

/// Alle Verträge, laufende und beendete, je mit den Summen, die sie in `before`
/// hatten.
fn contracts_since<'a>(
    before: &'a Contracts,
    now: &'a Contracts,
) -> impl Iterator<Item = (&'a Contract, ContractStats)> {
    now.active.values().chain(now.ended.values()).map(|c| {
        let then = before.active.get(&c.id).or(before.ended.get(&c.id));
        (c, then.map(|c| c.stats).unwrap_or_default())
    })
}

/// Miet-Kennzahlen des Tages `day` (0-basiert) am Tagesende; `before` sind die
/// Verträge am Ende des Vortags.
fn rent_metrics(before: &Contracts, sim: &SimWorld, lettable: &[UnitKey], day: u64) -> RentMetrics {
    let now = sim.contracts();
    let (counters, then) = (&now.counters, &before.counters);
    let vacant = lettable.iter().filter(|u| !now.by_unit.contains_key(u));
    let deposits = sim.ledger().accounts();
    let deposits = deposits.filter(|(id, _)| matches!(id, AccountId::RentDeposit(_)));
    let recipients = &sim.world().resource::<BenefitStats>().housing;
    let mut m = RentMetrics {
        reminders: counters.reminders - then.reminders,
        second_reminders: counters.second_reminders - then.second_reminders,
        terminations: counters.terminations - then.terminations,
        vacant: vacant.count() as u64,
        deposits: deposits.map(|(_, account)| account.balance).sum(),
        housing_recipients: recipients.get(&day).map_or(0, |r| r.len() as u64),
        ..Default::default()
    };
    for (contract, then) in contracts_since(before, now) {
        let stats = &contract.stats;
        m.charges += u64::from(stats.charges - then.charges);
        m.on_time += u64::from(stats.on_time - then.on_time);
        m.late += u64::from(stats.late - then.late);
        m.fees += stats.fees - then.fees;
        m.written_off += stats.written_off - then.written_off;
        let paid = stats.paid - then.paid;
        m.paid += paid;
        for (by_owner, amount) in [
            (&mut m.gross_by_owner, paid),
            (
                &mut m.utilities_by_owner,
                stats.utilities_paid - then.utilities_paid,
            ),
        ] {
            if amount != Money::ZERO {
                *by_owner.entry(payer_key(&contract.landlord)).or_default() += amount;
            }
        }
        match contract.ended {
            Some((at, cause)) if at.day() == day => match cause {
                EndCause::Eviction => m.evictions += 1,
                EndCause::Dissolved => m.dissolutions += 1,
                // Steht in `SatisfactionMetrics`.
                EndCause::TenantNotice => {}
            },
            Some(_) => {}
            None => {
                let unit = &contract.unit.0;
                m.arrears.insert(unit.clone(), contract.arrears);
                m.dunning.insert(unit.clone(), contract.dunning.level());
            }
        }
    }
    m
}

/// Erwartung „Miete pünktlich“ für den Spieltag, der um `end` endet: ein
/// Verstoß je Vertrag, der an diesem Tag nicht voll zahlte oder noch einen
/// Rückstand hat. Ein beendeter Vertrag hat keinen Rückstand mehr; er zählt nur,
/// wenn er am Tag des Endes noch eine Miete schuldig blieb, dann mit dem
/// Rückstand vor der Verrechnung mit der Kaution. Bei einer Räumung kommt das
/// nicht vor: Sie liegt vor der neuen Miete. Die Wohnungen `player` zählen nicht:
/// Erwartungen gelten für Bewohner (Notiz 0050).
fn check_rent_on_time(
    before: &Contracts,
    now: &Contracts,
    player: &[UnitKey],
    end: SimTime,
) -> Vec<Violation> {
    let late = contracts_since(before, now)
        .filter(|(c, _)| !player.contains(&c.unit))
        .filter(|(c, then)| c.stats.late > then.late || c.arrears.is_positive());
    late.map(|(c, _)| {
        let owed = c.arrears + c.stats.from_deposit + c.stats.written_off;
        let since = c.overdue_since.map_or_else(String::new, clock);
        Violation {
            day: end.day(),
            at: end,
            agent: None,
            rule: Expectation::RentOnTime.rule().into(),
            message: format!(
                "`{}` hat {owed} Rückstand seit {since}, Mahnstufe {}",
                c.unit.0,
                c.dunning.level()
            ),
        }
    })
    .collect()
}

/// Schlüssel einer Haushaltsaufgabe in Report und CSV.
const fn chore_kind_key(kind: HouseholdKind) -> &'static str {
    match kind {
        HouseholdKind::Groceries => "groceries",
        HouseholdKind::FoodBank => "food_bank",
    }
}

/// Haushalts-Kennzahlen des Tages `day` (0-basiert) am Tagesende: Differenz
/// der Aufgabenzähler zu `before`, Bezieher aus `BenefitStats`, Verbrauch
/// nach Quelle aus dem Waren-Verbrauch des Tages (`goods.consumed`) und der
/// Vorrat je Haushalt. `shelter_with_home` setzt der Aufrufer.
fn household_metrics(
    registry: &Registry,
    before: &ChoreCounters,
    sim: &SimWorld,
    goods: &GoodsMetrics,
    keys: &BTreeMap<HouseholdId, String>,
    day: u64,
) -> HouseholdMetrics {
    let world = sim.world();
    let mut m = chore_metrics(before, &world.resource::<HouseholdChores>().counters, keys);
    let stats = world.resource::<BenefitStats>();
    // Der Spieler ist kein Bewohner und zählt nicht als Bezieher (Notiz 0050).
    let paid = |hh: &HouseholdId| stats.recipients.get(&day).is_some_and(|r| r.contains(hh));
    let player = usize::from(sim.player_household().as_ref().is_some_and(paid));
    m.benefit_recipients = (stats.count_on(day) - player) as u32;
    for (good, &n) in &goods.consumed {
        let tags = registry.goods.get(good).map_or(&[][..], |g| &g.tags[..]);
        let has = |tag: &str| tags.iter().any(|t| t == tag);
        let source = if has("food_bank") {
            "tafel"
        } else if has("ingredient") {
            "gekocht"
        } else if has("food") {
            "gekauft"
        } else {
            continue;
        };
        *m.consumed_by_source.entry(source.to_owned()).or_default() += n;
    }
    for &hh in world.resource::<Households>().0.keys() {
        m.pantry
            .insert(household_key(keys, hh), u64::from(pantry_stock(world, hh)));
    }
    m
}

/// Schlüssel `<viertel>/<einheit>` eines Haushalts; ohne Eintrag (nicht vom
/// Start) die ID in Anzeigeform.
/// Schlüssel `<viertel>/<einheit>` der Haushalte, die jetzt da sind.
fn household_keys_of(sim: &SimWorld) -> BTreeMap<HouseholdId, String> {
    let households = sim.world().resource::<Households>().0.values();
    households
        .map(|h| (h.id, format!("{}/{}", h.district, h.unit)))
        .collect()
}

fn household_key(keys: &BTreeMap<HouseholdId, String>, hh: HouseholdId) -> String {
    keys.get(&hh).cloned().unwrap_or_else(|| hh.to_string())
}

/// Tagesdifferenzen der Aufgabenzähler (`after − before`): je Art, verfallen
/// über alle Gründe; Tafel-Portionen je Haushalt. Nur Einträge > 0.
fn chore_metrics(
    before: &ChoreCounters,
    after: &ChoreCounters,
    keys: &BTreeMap<HouseholdId, String>,
) -> HouseholdMetrics {
    fn per_kind<K: Ord>(
        now: &BTreeMap<K, u64>,
        then: &BTreeMap<K, u64>,
        kind_of: impl Fn(&K) -> HouseholdKind,
    ) -> BTreeMap<String, u64> {
        let mut out: BTreeMap<String, u64> = BTreeMap::new();
        for (k, n) in now {
            let d = n - then.get(k).copied().unwrap_or(0);
            if d > 0 {
                *out.entry(chore_kind_key(kind_of(k)).to_owned())
                    .or_default() += d;
            }
        }
        out
    }
    let mut m = HouseholdMetrics {
        chores_assigned: per_kind(&after.assigned, &before.assigned, |k| *k),
        chores_opened: per_kind(&after.opened, &before.opened, |k| *k),
        chores_done: per_kind(&after.done, &before.done, |k| *k),
        chores_reassigned: per_kind(&after.reassigned, &before.reassigned, |k| *k),
        chores_duplicate: per_kind(&after.duplicate, &before.duplicate, |k| *k),
        chores_expired: per_kind(&after.expired, &before.expired, |(k, _)| *k),
        ..Default::default()
    };
    for (&hh, n) in &after.food_bank_portions {
        let d = n - before.food_bank_portions.get(&hh).copied().unwrap_or(0);
        if d > 0 {
            *m.food_bank_portions
                .entry(household_key(keys, hh))
                .or_default() += d;
        }
    }
    m
}

/// Orte der Notunterkunft: Zugang nur für Wohnungslose (`HomelessOnly`) oder
/// zusätzlich bei fehlender Ausstattung der Wohnung (`HomelessOrLacking`).
fn shelter_places(registry: &Registry, districts: &[String]) -> BTreeSet<PlaceId> {
    districts
        .iter()
        .filter_map(|d| registry.district_layout(d))
        .flat_map(|layout| {
            layout.place_ids().values().filter(|&&id| {
                layout.place_meta(id).is_some_and(|m| {
                    matches!(
                        m.access,
                        AccessRule::HomelessOnly | AccessRule::HomelessOrLacking { .. }
                    )
                })
            })
        })
        .copied()
        .collect()
}

/// Beginnt ein Bewohner mit Wohnung einen Task an einem Objekt der
/// Notunterkunft? (wie `housed_residents_never_use_the_shelter`)
fn uses_shelter_with_home(sim: &SimWorld, shelter: &BTreeSet<PlaceId>, ev: &TaskEvent) -> bool {
    if !matches!(ev.kind, TaskEventKind::Started { .. }) {
        return false;
    }
    let Some(place) = ev.object_id.and_then(|o| place_of_object(sim, o)) else {
        return false;
    };
    if !shelter.contains(&place) {
        return false;
    }
    let world = sim.world();
    world
        .resource::<AgentIndex>()
        .0
        .get(&ev.agent)
        .and_then(|&e| world.get::<KnownPlaces>(e))
        .is_some_and(|k| k.home.is_some())
}

/// Zähler aller Betriebe (Zustand), für die Tagesdifferenzen.
fn business_counters(sim: &SimWorld) -> BTreeMap<AccountId, BusinessCounters> {
    sim.world()
        .resource::<Businesses>()
        .by_account
        .iter()
        .map(|(account, state)| (account.clone(), state.counters.clone()))
        .collect()
}

/// Betriebs-Kennzahlen am Ende des Spieltags `day` (0-basiert, Issue #51,
/// Entwurf 9); Ströme als Differenz der Zähler zum Vortag (`before`). Nur
/// Konten mit Betriebsdefinition, jede Ware ihres Sortiments.
fn business_metrics(
    before: &BTreeMap<AccountId, BusinessCounters>,
    sim: &SimWorld,
    day: u64,
) -> BTreeMap<String, BusinessMetrics> {
    let world = sim.world();
    let catalog = world.resource::<BusinessCatalog>();
    if catalog.0.is_empty() {
        return BTreeMap::new();
    }
    let businesses = world.resource::<Businesses>();
    // Eigener Bestand je Betrieb und Ware in einem Durchlauf, ohne Leergut im
    // Pfandautomaten.
    let mut stock: BTreeMap<(&AccountId, &str), u64> = BTreeMap::new();
    for (_, item) in world.resource::<Items>().iter() {
        if let Some(owner) = &item.owner
            && item.status == ItemStatus::Owned
            && let ItemLocation::InObject { object } = item.location
            && catalog.0.contains_key(owner)
            && !is_deposit_machine(world, object)
        {
            *stock.entry((owner, item.good.as_str())).or_default() += u64::from(item.qty);
        }
    }
    let empty = BusinessCounters::default();
    catalog
        .0
        .iter()
        .map(|(account, spec)| {
            let now = businesses
                .by_account
                .get(account)
                .map_or(&empty, |s| &s.counters);
            let then = before.get(account).unwrap_or(&empty);
            let per_good = |now: &BTreeMap<String, u64>,
                            then: &BTreeMap<String, u64>,
                            keep: &dyn Fn(&Supply) -> bool| {
                spec.def
                    .assortment
                    .iter()
                    .filter(|o| keep(&o.supply))
                    .map(|o| {
                        let n = now.get(&o.good).copied().unwrap_or(0);
                        let t = then.get(&o.good).copied().unwrap_or(0);
                        (o.good.clone(), n - t)
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            let all = |_: &Supply| true;
            let delivered = |s: &Supply| matches!(s, Supply::Delivery { .. });
            let produced = |s: &Supply| matches!(s, Supply::Produced);
            let m = BusinessMetrics {
                walk_in_revenue: now.walk_in_revenue - then.walk_in_revenue,
                purchase_cost: now.purchase_cost - then.purchase_cost,
                stock: spec
                    .def
                    .assortment
                    .iter()
                    .map(|o| {
                        let n = stock.get(&(account, o.good.as_str())).copied().unwrap_or(0);
                        (o.good.clone(), n)
                    })
                    .collect(),
                delivered: per_good(&now.delivered, &then.delivered, &delivered),
                produced: per_good(&now.produced, &then.produced, &produced),
                walk_in_units: per_good(&now.walk_in_units, &then.walk_in_units, &all),
                sold_out_minutes: per_good(&now.sold_out_minutes, &then.sold_out_minutes, &all),
                open_minutes: now.open_minutes - then.open_minutes,
                closed_today: sim.business_closed_on(account, day).unwrap_or(false),
                extension_minutes: now.extension_minutes - then.extension_minutes,
                swept: now.swept - then.swept,
                rest_max_minutes: 0,
            };
            (account_key(account), m)
        })
        .collect()
}

/// Haltepunkte und Prüfungen nach Ladenschlüssen (Issue #51, Entwurf 8 und
/// 9): Erwartung „Ladenschluss“ (`closes + max_minutes_after_close`, nachts
/// um 03:00) und die Kennzahl `restkunden_max_min`.
struct ClosingWatch {
    /// Minuten der Erwartungen „Ladenschluss“ (leer ohne Erwartung).
    checks: Vec<u64>,
    /// Schon erfasste Ladenschlüsse (Konto, Schluss). Zwei Verkaufsräume
    /// mit demselben Schluss zählen einmal.
    seen: BTreeSet<(AccountId, SimTime)>,
    /// Fällige Prüfungen: (Prüftick, Konto, Schluss, Minuten).
    due: BTreeSet<(SimTime, AccountId, SimTime, u64)>,
    /// Schlüsse, nach denen die Einheit noch nicht leer gesehen wurde.
    rest_open: BTreeSet<(AccountId, SimTime)>,
    /// Größter Rest je Spieltag des Schlusses (0-basiert) und Betrieb.
    rest_max: BTreeMap<u64, BTreeMap<String, u64>>,
}

impl ClosingWatch {
    fn new(expectations: &[Expectation]) -> Self {
        let checks = expectations
            .iter()
            .filter_map(|e| match e {
                Expectation::ClosingTime {
                    max_minutes_after_close,
                } => Some(u64::from(*max_minutes_after_close)),
                _ => None,
            })
            .collect();
        Self {
            checks,
            seen: BTreeSet::new(),
            due: BTreeSet::new(),
            rest_open: BTreeSet::new(),
            rest_max: BTreeMap::new(),
        }
    }

    /// Erfasst die Ladenschlüsse, deren Tick vor `target` liegt, und liefert
    /// die Haltepunkte im Abschnitt bis einschließlich `target` (aufsteigend;
    /// der letzte ist `target`). Ein Schluss, den ein Neubau in die
    /// Vergangenheit klemmte, wird am ersten Haltepunkt geprüft.
    fn plan(&mut self, sim: &SimWorld, target: SimTime) -> Vec<SimTime> {
        let now = sim.now();
        for day in now.day().saturating_sub(1)..=target.day() {
            for (account, _, closes) in sim.business_closings(day) {
                if closes >= target || !self.seen.insert((account.clone(), closes)) {
                    continue;
                }
                self.rest_open.insert((account.clone(), closes));
                for &m in &self.checks {
                    let at = closes + m * SimTime::TICKS_PER_MINUTE;
                    self.due.insert((at, account.clone(), closes, m));
                }
            }
        }
        let mut stops: BTreeSet<SimTime> = self
            .rest_open
            .iter()
            .flat_map(|&(_, closes)| {
                // Der Tick nach dem Schluss, dann jede Minute (Issue #100).
                (closes.ticks() + 1..target.ticks())
                    .step_by(SimTime::TICKS_PER_MINUTE as usize)
                    .map(SimTime::from_ticks)
            })
            .chain(self.due.iter().map(|(at, ..)| *at))
            .filter(|&t| t > now && t < target)
            .collect();
        stops.insert(target);
        stops.into_iter().collect()
    }

    /// Prüfungen und Rest-Messung am Haltepunkt `sim.now()`.
    fn observe(
        &mut self,
        sim: &SimWorld,
        label: &dyn Fn(AgentId) -> String,
        violations: &mut Vec<Violation>,
    ) {
        let now = sim.now();
        while let Some(first) = self.due.first()
            && first.0 <= now
        {
            let (at, account, _, minutes) = self.due.pop_first().expect("nicht leer");
            let customers = sim.customers_in(&account);
            if customers.is_empty() {
                continue;
            }
            let n = customers.len();
            let names: Vec<String> = customers.into_iter().map(label).collect();
            violations.push(Violation {
                day: at.day() + 1,
                at: now,
                agent: None,
                rule: "Ladenschluss".into(),
                message: format!(
                    "{n} {} in `{}` {minutes} min nach Schluss (Tag {}, {:02}:{:02}): {}",
                    if n == 1 { "Kunde" } else { "Kunden" },
                    account_key(&account),
                    at.day() + 1,
                    at.hour(),
                    at.minute(),
                    names.join(", ")
                ),
            });
        }
        let done: Vec<(AccountId, SimTime)> = self
            .rest_open
            .iter()
            .filter(|(account, closes)| *closes < now && sim.customers_in(account).is_empty())
            .cloned()
            .collect();
        for (account, closes) in done {
            self.rest_open.remove(&(account.clone(), closes));
            self.record_rest(&account, closes, now);
        }
    }

    /// Rest von `closes` bis zum Haltepunkt `until`. Der Haltepunkt
    /// `closes + 1` zeigt den Zustand direkt nach dem Schluss-Tick: leer heißt
    /// 0 Minuten.
    fn record_rest(&mut self, account: &AccountId, closes: SimTime, until: SimTime) {
        let ticks = (until.ticks() - closes.ticks()).saturating_sub(1);
        let minutes = ticks.div_ceil(SimTime::TICKS_PER_MINUTE);
        let m = self
            .rest_max
            .entry(closes.day())
            .or_default()
            .entry(account_key(account))
            .or_default();
        *m = (*m).max(minutes);
    }

    /// Laufende: Einheiten, die seit ihrem Schluss nie leer waren, zählen bis
    /// `end` (sonst stünde dort 0).
    fn flush(&mut self, end: SimTime) {
        for (account, closes) in std::mem::take(&mut self.rest_open) {
            if closes < end {
                self.record_rest(&account, closes, end);
            }
        }
    }

    /// Nachtprüfung um 03:00 (nur mit Erwartung): niemand ohne Dienst in einer
    /// Betriebseinheit (Personal und Spieler zählen nicht).
    fn night(
        &self,
        sim: &SimWorld,
        label: &dyn Fn(AgentId) -> String,
        violations: &mut Vec<Violation>,
    ) {
        if self.checks.is_empty() {
            return;
        }
        let now = sim.now();
        for account in sim.world().resource::<BusinessCatalog>().0.keys() {
            for id in sim.customers_in(account) {
                violations.push(Violation {
                    day: now.day() + 1,
                    at: now,
                    agent: Some(label(id)),
                    rule: "Ladenschluss".into(),
                    message: format!(
                        "um 03:00 in `{}` ohne Dienst (Tag {})",
                        account_key(account),
                        now.day() + 1
                    ),
                });
            }
        }
    }

    /// Vergisst erfasste Schlüsse, die mehr als einen Tag zurückliegen.
    fn forget_before(&mut self, now: SimTime) {
        let keep = |closes: &SimTime| closes.day() + 1 >= now.day();
        self.seen.retain(|(_, c)| keep(c));
    }
}

/// Pfanddeckung (Issue #79): Je Betrieb entsprechen die gebuchten Beträge dem
/// Pfandwert der bewegten Gegenstände. Die Ungleichung gilt über alle Betriebe
/// zusammen, denn Leergut darf an einem anderen Kiosk zurückgehen.
pub fn check_deposit_backed(counters: &BTreeMap<AccountId, BusinessCounters>) -> Vec<String> {
    let mut out = Vec::new();
    for (account, c) in counters {
        let d = &c.deposit;
        for (what, booked, value) in [
            ("ausgezahlt", d.paid_out, d.accepted),
            ("vom Großhandel erstattet", d.refunded, d.picked_up),
        ] {
            if booked != value {
                let key = account_key(account);
                out.push(format!("`{key}`: {what} {booked}, Pfandwert {value}"));
            }
        }
    }
    let total = |of: fn(&DepositCounters) -> Money| -> Money {
        counters.values().map(|c| of(&c.deposit)).sum()
    };
    let (refunded, backed) = (total(|d| d.refunded), total(|d| d.paid + d.initial));
    if refunded > backed {
        out.push(format!(
            "alle Betriebe: {refunded} erstattet, aber nur {backed} mit der Ware gekommen"
        ));
    }
    out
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
            "{} Posten ohne Eigentümer, weder lose noch im öffentlichen Behälter",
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
/// (Entscheidungsnotiz 0019). Der Haushalt `player` des Spielers zählt dabei nicht
/// mit, in der Geldmenge schon (Notiz 0050).
fn money_metrics(
    before: &Ledger,
    after: &Ledger,
    current: &Households,
    player: Option<HouseholdId>,
) -> MoneyMetrics {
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
    let mut owners = BTreeMap::new();
    for (id, account) in after.accounts() {
        match id {
            AccountId::Household(hh) if current.0.contains_key(hh) && Some(*hh) != player => {
                households.push(account.balance);
            }
            AccountId::Business(key) => {
                businesses.insert(key.clone(), account.balance);
            }
            AccountId::Owner(key) => {
                owners.insert(key.clone(), account.balance);
            }
            _ => {}
        }
    }
    households.sort_unstable();
    MoneyMetrics {
        total: after.total_balance(),
        week_growth: None,
        inflows: diff(after.inflows(), before.inflows()),
        outflows: diff(after.outflows(), before.outflows()),
        household_min: households.first().copied().unwrap_or_default(),
        household_median: households
            .get(households.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or_default(),
        businesses,
        owners,
    }
}

/// `part / whole` in Promille, 0 bei `whole == 0`.
fn permille(part: u64, whole: u64) -> u32 {
    if whole == 0 {
        return 0;
    }
    u32::try_from(part * 1000 / whole).unwrap_or(u32::MAX)
}

/// Ticks in ganzen Minuten, gekappt auf `u32`.
fn whole_minutes(ticks: u64) -> u32 {
    u32::try_from(ticks / SimTime::TICKS_PER_MINUTE).unwrap_or(u32::MAX)
}

/// Mittel Meldung → Behebung je Objekttyp in ganzen Minuten. Nenner sind
/// die Behebungen gemeldeter Defekte (`reported_fixes`), nicht alle
/// Behebungen: Ungemeldete haben keine Reaktionszeit.
fn reaction_mean_minutes(c: &DefectCounters) -> BTreeMap<String, u32> {
    c.reaction_ticks
        .iter()
        .filter_map(|(kind, &sum)| {
            let n = c.reported_fixes.get(kind).copied().filter(|&n| n > 0)?;
            Some((kind.clone(), whole_minutes(sum / n)))
        })
        .collect()
}

/// Instandhaltungs-Kennzahlen am Ende eines Tages (Issue #54, Entwurf 9.1)
/// aus Zählern und Zustand; Auslastung und Verstöße setzt [`run`].
fn maintenance_metrics(sim: &SimWorld, now: SimTime) -> MaintenanceMetrics {
    let world = sim.world();
    let defects = sim.defects();
    let jobs = sim.craft_jobs();
    let c = &defects.counters;
    let k = &jobs.counters;
    let reaction_mean_minutes = reaction_mean_minutes(c);
    let reaction_max_minutes = c
        .reaction_max_ticks
        .iter()
        .map(|(kind, &ticks)| (kind.clone(), whole_minutes(ticks)))
        .collect();
    let oldest_open_minutes = defects
        .open
        .values()
        .filter_map(|d| d.report.as_ref())
        .map(|r| whole_minutes(now - r.reported_at))
        .max();
    let wear = world.resource::<WearCatalog>();
    let mut below_threshold: BTreeMap<String, u32> = BTreeMap::new();
    for &entity in world.resource::<ObjectIndex>().0.values() {
        let (Some(object), Some(state)) = (
            world.get::<SmartObject>(entity),
            world.get::<ObjectState>(entity),
        ) else {
            continue;
        };
        if state.wear_rng.is_none() {
            continue;
        }
        if wear
            .0
            .get(&object.type_id)
            .is_some_and(|spec| state.condition_milli < spec.failure_below_milli)
        {
            *below_threshold.entry(object.type_id.clone()).or_default() += 1;
        }
    }
    MaintenanceMetrics {
        failures: c.failures.clone(),
        reports: c.reports.clone(),
        fixes: c.fixes.clone(),
        reaction_mean_minutes,
        reaction_max_minutes,
        open_defects: defects.open.len() as u32,
        unreported_defects: defects.open.values().filter(|d| d.is_unreported()).count() as u32,
        oldest_open_minutes,
        open_jobs: jobs.active.len() as u32,
        jobs_ordered: k.ordered,
        jobs_done: k.done,
        jobs_cancelled: k.cancelled,
        call_outs: k.call_outs,
        requeued: k.requeued,
        requeued_unreachable: k.requeued_unreachable,
        assign_expired: k.assign_expired,
        gave_up: k.gave_up,
        stale_cancelled: k.stale_cancelled,
        unpaid: k.unpaid,
        call_out_unpaid: k.call_out_unpaid,
        deferred_for_funds: c.deferred_for_funds,
        quoted_wait_mean_minutes: whole_minutes(
            k.quoted_wait_ticks.checked_div(k.ordered).unwrap_or(0),
        ),
        craftsman_utilization_permille: 0,
        cost_by_payer: k
            .cost_by_payer
            .iter()
            .map(|(payer, cost)| (payer_key(payer), cost.cents()))
            .collect(),
        below_threshold,
        repair_time_violations: 0,
    }
}

/// Erwartung „Reparaturzeit“ (Issue #54, Entwurf 9.2): Jeder gemeldete
/// Defekt mit Behebung in `fixed_in` (`(von, bis]`) ist spätestens
/// `max_hours` nach der Meldung behoben; mit `open_at` zusätzlich jeder zu
/// diesem Zeitpunkt offene gemeldete Defekt nicht älter. Ungemeldete
/// Defekte zählen nicht. Der Tag des Verstoßes ist der Tag, der mit `bis`
/// endet bzw. in dem `open_at` liegt.
pub(crate) fn check_repair_time(
    defects: &Defects,
    jobs: &CraftJobs,
    object_keys: &BTreeMap<ObjectId, String>,
    max_hours: u32,
    (from, to): (SimTime, SimTime),
    open_at: Option<SimTime>,
) -> Vec<Violation> {
    let max = u64::from(max_hours) * SimTime::TICKS_PER_HOUR;
    let mut found = Vec::new();
    let mut check = |d: &Defect, until: SimTime, fixed: bool| {
        let Some(report) = &d.report else {
            return;
        };
        let age = until - report.reported_at;
        if age <= max {
            return;
        }
        let object = object_keys
            .get(&d.object)
            .cloned()
            .unwrap_or_else(|| d.object.to_string());
        let owner = d.owner.as_ref().map_or("kein Konto".into(), payer_key);
        let state = if fixed {
            format!("behoben {}", clock(until))
        } else {
            format!("offen, Auftrag {}", job_state(d, jobs))
        };
        let last = SimTime::from_ticks(until.ticks().saturating_sub(1));
        found.push(Violation {
            day: if fixed {
                last.day() + 1
            } else {
                until.day().max(1)
            },
            at: until,
            agent: None,
            rule: Expectation::RepairTime { max_hours }.rule().into(),
            message: format!(
                "`{object}` ({}, Eigentümer {owner}) gemeldet {}, nach {:.1} h {state} \
                 (erlaubt {max_hours} h)",
                d.type_id,
                clock(report.reported_at),
                age as f64 / SimTime::TICKS_PER_HOUR as f64,
            ),
        });
    };
    for d in defects.closed.values() {
        if let Some(fixed) = d.fixed_at
            && fixed > from
            && fixed <= to
        {
            check(d, fixed, true);
        }
    }
    if let Some(at) = open_at {
        for d in defects.open.values() {
            check(d, at, false);
        }
    }
    found
}

/// Zeitpunkt für Meldungen: „Tag 3 14:05“ (Tag 1-basiert).
fn clock(t: SimTime) -> String {
    format!("Tag {} {:02}:{:02}", t.day() + 1, t.hour(), t.minute())
}

/// Zustand des Auftrags eines offenen Defekts für die Meldung.
fn job_state(d: &Defect, jobs: &CraftJobs) -> String {
    let Some(job) = d.job.and_then(|id| jobs.active.get(&id)) else {
        return match d.retry_at {
            Some(t) => format!("keiner, Neuversuch {}", clock(t)),
            None => "keiner".into(),
        };
    };
    match job.status {
        JobStatus::Queued => format!("{} in der Schlange", job.id.0),
        JobStatus::Assigned { agent, .. } => format!("{} zugeteilt an {agent}", job.id.0),
        JobStatus::Underway { agent, .. } => format!("{} unterwegs mit {agent}", job.id.0),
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

/// Wann ein Haushalt das Viertel verlassen hat: das Ende seines Mietvertrags,
/// gleich aus welchem Grund.
fn departures(contracts: &Contracts) -> BTreeMap<HouseholdId, SimTime> {
    let ended = contracts.ended.values();
    ended.filter_map(|c| Some((c.tenant, c.ended?.0))).collect()
}

/// Schichtzeit: Anteil des harten Arbeitsblocks, in dem der Agent einen
/// Pflicht-Task hatte (Weg dorthin eingeschlossen) oder am eigenen
/// Arbeitsort Personalessen hatte (Notiz 0025, E2: Pause im Laden). Das
/// Personalessen zählt ab der Ankunft am Tisch und nur, wenn der Tisch in
/// der Einheit des Arbeitsorts steht; Essen anderswo zählt nicht. Tage mit
/// Krankmeldung (`sick`) zählen nicht mit. Nach dem Abgang des Haushalts
/// (`departures`) gibt es keine Schicht mehr, eine laufende zählt bis dahin.
/// Verlangt ist `min_share`, für die Rollen in `role_shares` deren Wert.
#[allow(clippy::too_many_arguments)]
fn check_attendance(
    config: &RunConfig,
    registry: &Registry,
    residents: &BTreeMap<AgentId, Resident>,
    sick: &SickDays,
    departures: &BTreeMap<HouseholdId, SimTime>,
    tasks: &[Task],
    min_share: f32,
    role_shares: &BTreeMap<String, f32>,
    label: &dyn Fn(AgentId) -> String,
    place_of: &dyn Fn(ObjectId) -> Option<PlaceId>,
    violations: &mut Vec<Violation>,
) {
    for (&id, resident) in residents {
        let Some(role) = &resident.role else {
            continue;
        };
        let Some(def) = registry.roles.get(role) else {
            continue;
        };
        let min_share = role_shares.get(role).copied().unwrap_or(min_share);
        if !def.fixed_hours {
            continue; // niemand wartet auf ihn (Issue #79)
        }
        let departure = resident.household.and_then(|h| departures.get(&h));
        for day in (0..config.days).filter(|&day| !sick.contains(&(id, day))) {
            let plan = generate_day_plan(config.seed, id, day, def);
            let minute = SimTime::TICKS_PER_MINUTE;
            let base = SimTime::at(day, 0, 0).ticks();
            for block in plan
                .blocks
                .iter()
                .filter(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard)
            {
                let mut window = (
                    SimTime::from_ticks(base + u64::from(block.start_minute) * minute),
                    SimTime::from_ticks(base + u64::from(block.end_minute) * minute),
                );
                if let Some(&departure) = departure {
                    if window.0 >= departure {
                        continue;
                    }
                    window.1 = window.1.min(departure);
                }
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
/// Einheit). Ein Tag entfällt nur, wenn alle krankgemeldet sind, die dort
/// Schicht hätten ([`status::all_staff_sick`]).
#[allow(clippy::too_many_arguments)]
fn check_opening(
    config: &RunConfig,
    registry: &Registry,
    sim: &SimWorld,
    residents: &BTreeMap<AgentId, Resident>,
    sick: &SickDays,
    departures: &BTreeMap<HouseholdId, SimTime>,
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
                let Some((place, unit_id)) = layout
                    .place_id(&room.id)
                    .and_then(|place| Some((place, unit_of(place)?)))
                else {
                    continue;
                };
                for day in 0..config.days {
                    let weekday = Weekday::from_day_index(day);
                    if !hours.days.contains(&weekday)
                        || status::all_staff_sick(registry, residents, sick, departures, place, day)
                    {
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

/// Vollständige Content-Validierung für `--validate` (Issue #59, #116):
/// Lade-, Schema- und Regel-Befunde des Content-Validators, dazu die
/// Geometrie-Befunde der Graubox (Möbel, Türen, Treppen; Regeln 2, 5 und 10).
/// Die Befunde sind stabil sortiert nach Regel, Bereich, ID und Meldung.
pub fn validation_report(content: impl AsRef<std::path::Path>) -> city_content::ValidationReport {
    let validator = city_content::ContentValidator::load_dir(content);
    let mut report = validator.report();
    report
        .findings
        .extend(city_graybox::validate(validator.registry()));
    report.findings.sort_by(|a, b| {
        (a.rule, &a.scope, &a.id, &a.message).cmp(&(b.rule, &b.scope, &b.id, &b.message))
    });
    report
}

#[cfg(test)]
mod tests;
