//! Der Report: Kennzahlen je Spieltag aus den Bereichen, Verstöße und das CSV.

use crate::satisfaction::SatisfactionMetrics;
use crate::{
    BusinessMetrics, ClimateMetrics, CollectorMetrics, CollectorWeek, DepositMetrics,
    ForageMetrics, GoodsMetrics, HouseholdMetrics, LodMetrics, MaintenanceMetrics, MoneyMetrics,
    PlayerMetrics, QueueWait, RentMetrics, StatusMetrics,
};
use city_core::SimTime;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};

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
    /// Besuche in der Kneipe, alle Bewohner zusammen.
    pub pub_visits: u32,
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

impl DayMetrics {
    /// Die Zeilen des Tages. Neue Kennzahlen hängen hinten an, deshalb stehen einige
    /// Bereiche nicht an einem Stück.
    fn write_csv(&self, csv: &mut Csv) {
        let day = self.day;
        csv.add(day, self.activity_rows());
        for (queue, wait) in &self.queue_wait {
            csv.add(day, wait.csv_rows(queue));
        }
        if self.impatience > 0 {
            csv.add(day, [("ungeduld", "", self.impatience)]);
        }
        let interruptions = self.interruptions.iter();
        csv.add(day, interruptions.map(|(p, n)| ("unterbrechungen", p, n)));
        csv.add(day, [("steckend", "", self.stuck_agents)]);
        csv.add(day, self.money.csv_rows());
        csv.add(day, self.climate.csv_rows());
        csv.add(day, self.goods.csv_rows());
        csv.add(day, self.deposit.csv_rows());
        csv.add(day, self.collectors.csv_rows());
        csv.add(day, self.player.iter().flat_map(PlayerMetrics::csv_rows));
        csv.add(day, self.foraging.iter().flat_map(ForageMetrics::csv_rows));
        for (business, metrics) in &self.businesses {
            csv.add(day, metrics.csv_rows(business));
        }
        csv.add(day, self.household.csv_rows());
        csv.add(day, self.climate.outside_rows());
        csv.add(day, self.maintenance.csv_rows());
        csv.add(day, self.money.owner_rows());
        csv.add(day, self.lod.csv_rows());
        csv.add(day, self.satisfaction.csv_rows());
        csv.add(day, self.rent.csv_rows());
        csv.add(day, self.status.csv_rows());
        csv.add(day, self.money.week_row());
    }

    /// Hash, Tagesablauf und Bedürfnisse.
    fn activity_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows: Vec<(&'static str, &str, String)> = vec![
            ("hash", "", self.hash.clone()),
            ("schedule_runs", "", self.schedule_runs.to_string()),
            ("schlafstunden", "", format!("{:.2}", self.sleep_hours)),
            ("mahlzeiten", "", format!("{:.2}", self.meals)),
            ("kneipenbesuche", "", self.pub_visits.to_string()),
        ];
        for (role, hours) in &self.work_hours {
            rows.push(("arbeitsstunden", role, format!("{hours:.2}")));
        }
        rows.push(("wegminuten", "", format!("{:.1}", self.travel_minutes)));
        for (need, value) in &self.min_needs {
            rows.push(("min_bedarf", need, format!("{value:.1}")));
        }
        for (reason, count) in &self.aborts {
            rows.push(("abbrueche", reason, count.to_string()));
        }
        rows
    }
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
        let mut csv = Csv("tag,kennzahl,schluessel,wert\n".into());
        for day in &self.days {
            day.write_csv(&mut csv);
        }
        for v in &self.violations {
            let key = v.agent.clone().unwrap_or_default().replace(',', ";");
            csv.add(v.day, [("verstoss", key, &v.rule)]);
        }
        csv.0
    }
}

/// Ein CSV im Aufbau.
struct Csv(String);

impl Csv {
    /// Hängt Zeilen aus (Kennzahl, Schlüssel, Wert) an.
    fn add<K: Display, V: Display>(
        &mut self,
        day: u64,
        rows: impl IntoIterator<Item = (&'static str, K, V)>,
    ) {
        for (metric, key, value) in rows {
            writeln!(self.0, "{day},{metric},{key},{value}").expect("ein String nimmt alles");
        }
    }
}
