//! Balancing-Profil `content/balance.ron` (Projektplan, „Balancing-Ziele“;
//! Umsetzungsplan M2; Entscheidungsnotiz 0019).
//!
//! Das Profil ist in Abschnitte gegliedert. Jedes Issue, das Balancing-Werte
//! braucht, ergänzt **einen eigenen Abschnitt** als weiteres Feld von
//! [`BalanceDef`] (mit eigenem Typ, eigener Validierung und
//! `#[serde(default)]`, damit ältere Profile weiter laden), statt bestehende
//! Abschnitte umzubauen. Vorgesehen sind u. a. Außentemperatur (2.7,
//! Untermodul `climate`), Verschleiß und Handwerker (2.8) und Miete (2.9).
//!
//! Auch die Strukturen innerhalb eines Abschnitts tragen `#[serde(default)]`
//! auf Containerebene: Fehlende Felder bekommen ihren Standardwert, ein
//! teilweise angegebener Abschnitt lädt also. Ein neues Feld in einem
//! bestehenden Abschnitt braucht deshalb nur einen passenden `Default`.
//!
//! Geldbeträge stehen in ganzen Cent ([`Money`]); Wochenlöhne bleiben als
//! ganze Euro in `roles.ron` (`RoleDef::weekly_wage`).

use crate::registry::ContentError;
use city_core::Money;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Display;

pub(crate) mod choices;
mod climate;
mod decision;
mod estate;
mod gigs;
mod items;
mod letting;
mod pastime;
mod player;
mod profile;
#[cfg(test)]
mod range_tests;
mod satisfaction;
pub use choices::ChoiceWeight;
pub(crate) use climate::check_heat_loss;
pub use climate::{ClimateBalance, ComfortClimateDef, HOURS_PER_DAY, MAX_CLIMATE_RATE_PER_HOUR};
pub use decision::DecisionBalance;
pub use estate::EstateBalance;
pub(crate) use estate::check_estate;
pub use gigs::GigBalance;
pub use items::ItemsBalance;
pub(crate) use letting::check_letting;
pub use letting::{ApplicantProfile, LettingBalance};
pub(crate) use pastime::check_pastime;
pub use pastime::{
    PASTIME_GOAL, PASTIME_HOME_TASK, PASTIME_SHOP_TASK, PASTIME_WALK_TASK, PastimeBalance,
};
pub use player::{PlayerBalance, PlayerStartDef};
pub use profile::{BalanceProfile, EstateProfile, PlayerProfile};
pub use satisfaction::{RentReductionBalance, SatisfactionBalance};

/// Meldet `value`, wenn er nicht in `min..=max` liegt (auch NaN), mit Pfad unter
/// `balance`, Wert und Bereich.
fn check_range<T: PartialOrd + Display + Copy>(
    out: &mut Vec<ContentError>,
    field: &str,
    value: T,
    min: T,
    max: T,
) {
    if !(min..=max).contains(&value) {
        out.push(ContentError::Invalid {
            id: format!("balance.{field}"),
            reason: format!("{value}, erlaubt {min} bis {max}"),
        });
    }
}

/// Obergrenzen gegen Tippfehler, weit über den ausgelieferten Werten.
const MINUTES_PER_DAY: u32 = 1_440;
const MAX_FEE: Money = Money::from_euros(10_000);
pub(crate) const MAX_START_BALANCE: Money = Money::from_euros(1_000_000);

/// Inhalt von `content/balance.ron`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Balance", deny_unknown_fields)]
pub struct BalanceDef {
    /// Geld: Startguthaben, Sozialleistung, Lohntakt (2.4).
    #[serde(default)]
    pub money: MoneyBalance,
    /// Raumklima: Außentemperatur-Kurve, Heizen, Wärmeverlust, Komfort (2.7).
    #[serde(default)]
    pub climate: ClimateBalance,
    /// Warteschlangen und Mehrpersonen-Interaktionen: Ungeduld, Wartefrist
    /// auf Mitakteure (2.2).
    #[serde(default)]
    pub queues: QueueBalance,
    /// Waren: Herkunft der Ware bis zur Lieferung (2.3, Issue #49).
    #[serde(default)]
    pub goods: GoodsBalance,
    /// Betriebe: letzter Einlass, Toleranz beim Öffnen, Halten des Personals,
    /// Laufkundschaft (2.5, Issue #51).
    #[serde(default)]
    pub businesses: BusinessBalance,
    /// Haushalt: Vorrat, Haushaltsaufgaben, Tafel (2.6, Issue #52).
    #[serde(default)]
    pub household: HouseholdBalance,
    /// Instandhaltung: Eigentümer-Politik, Handwerksbetrieb, Reparaturen
    /// (2.8, Issue #54, Notiz 0028).
    #[serde(default)]
    pub maintenance: MaintenanceBalance,
    /// Gegenstände in der Welt: Taschen, Räumfrist, Obergrenzen (Issue #79).
    #[serde(default)]
    pub items: ItemsBalance,
    /// Miete: Grundpreise je m², Kaution, Grundbedarf-Rest, Mahnwesen (2.9,
    /// Issue #55, Notiz 0031). Ohne Abschnitt gibt es keine Miete.
    #[serde(default)]
    pub rent: RentBalance,
    /// Mietminderung: Pflichtobjekte und ihre Sätze (2.10, Issue #56, Notiz
    /// 0047).
    #[serde(default)]
    pub rent_reduction: RentReductionBalance,
    /// Zufriedenheit der Mieter: Gewichte, Tagesschritte, Kündigung (2.10,
    /// Issue #56, Notiz 0047).
    #[serde(default)]
    pub satisfaction: SatisfactionBalance,
    /// Spieler: Startausstattung (Notiz 0050).
    #[serde(default)]
    pub player: PlayerBalance,
    /// Gelegenheitsjobs am Schwarzen Brett (Issue #170, Notiz 0064).
    #[serde(default)]
    pub gigs: GigBalance,
    /// Hauskauf des Spielers beim Makler (M5, Notiz 0093).
    #[serde(default)]
    pub estate: EstateBalance,
    /// Neuvermietung im Haus des Spielers: Bewerber und Einzug (M5, Notiz 0098).
    #[serde(default)]
    pub letting: LettingBalance,
    /// Aktionswahl: Gewichte und Schwellen der Bewertung (Issue #58, Notiz 0048).
    #[serde(default)]
    pub decision: DecisionBalance,
    /// Freizeit der Untätigen: zu Hause, spazieren, im Laden (Notiz 0067).
    #[serde(default)]
    pub pastime: PastimeBalance,
    /// Gewichte für `WeightedOf`: je Regel eine Zeile je Alternative, in
    /// derselben Reihenfolge (Issue #79).
    #[serde(default)]
    pub choices: BTreeMap<String, Vec<ChoiceWeight>>,
}

/// Abschnitt „Miete“ (2.9, Issue #55, Notiz 0031). Beträge in Cent, Fristen
/// in Spieltagen (Zeitpunkt immer 08:00).
///
/// Anders als `household` und `maintenance` folgt der Abschnitt der
/// Geld-Konvention ([`MoneyBalance`]): Der Standard im Code hat die Beträge 0,
/// ein Profil ohne Abschnitt kennt also keine Miete. Die Fristen und die
/// Gebühr haben gültige Standards, damit ein Teilabschnitt lädt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RentBalance {
    /// Kaltmiete je m² und Woche in Cent; 0 = keine Kaltmiete. Gilt für jede
    /// Wohnung ohne eigenes `UnitDef::rent`.
    pub cold_cents_per_sqm: u32,
    /// Nebenkostenpauschale je m² und Woche in Cent.
    pub utilities_cents_per_sqm: u32,
    /// Kaution in Wochen-Kaltmieten.
    pub deposit_weeks: u32,
    /// Grundbedarf-Rest je Mitglied: So viel bleibt bei der Abbuchung in der
    /// Kasse.
    pub keep_per_member: Money,
    /// Säumnisgebühr bei der zweiten Mahnung, Prozent des überfälligen
    /// Rückstands.
    pub late_fee_percent: u32,
    /// Mahnung so viele Tage nach der Fälligkeit.
    pub reminder_after_days: u32,
    /// Zweite Mahnung so viele Tage nach der Fälligkeit.
    pub second_reminder_after_days: u32,
    /// Kündigung so viele Tage nach der Fälligkeit.
    pub termination_after_days: u32,
    /// Räumung so viele Tage nach der Kündigung.
    pub eviction_after_days: u32,
    /// So viele Spielminuten nach dem Auszug sind die Ausgezogenen spätestens
    /// fort, auch wenn sie die Tram nicht erreichen (Issue #206).
    pub move_out_minutes: u32,
}

impl Default for RentBalance {
    /// Beträge 0 (keine Miete), Kaution zwei Wochen, Gebühr 5 %, Fristen
    /// 1/7/14 Tage ab der Fälligkeit und 7 Tage bis zur Räumung, danach 30
    /// Minuten für den Weg zur Tram.
    fn default() -> Self {
        Self {
            cold_cents_per_sqm: 0,
            utilities_cents_per_sqm: 0,
            deposit_weeks: 2,
            keep_per_member: Money::ZERO,
            late_fee_percent: 5,
            reminder_after_days: 1,
            second_reminder_after_days: 7,
            termination_after_days: 14,
            eviction_after_days: 7,
            move_out_minutes: 30,
        }
    }
}

/// Höchste Kaution in Wochen-Kaltmieten (Ladeprüfung).
pub const MAX_DEPOSIT_WEEKS: u32 = 52;

/// Höchste Kaltmiete und höchste Nebenkosten einer Wohnung je Woche
/// (Ladeprüfung). Die Simulation addiert Beträge ungesättigt und liefe bei
/// unsinnig hohen Mieten über.
pub const MAX_WEEKLY_RENT: Money = Money::from_euros(1_000_000);

impl RentBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let invalid = |field: &str, reason: String| ContentError::Invalid {
            id: format!("balance.rent.{field}"),
            reason,
        };
        let mut out = Vec::new();
        for (field, value, min, max) in [
            // 20.000 € je m² und Woche; ob die Miete einer Wohnung zu hoch ist,
            // prüft das Viertel ([`MAX_WEEKLY_RENT`]).
            ("cold_cents_per_sqm", self.cold_cents_per_sqm, 0, 2_000_000),
            (
                "utilities_cents_per_sqm",
                self.utilities_cents_per_sqm,
                0,
                2_000_000,
            ),
            ("deposit_weeks", self.deposit_weeks, 0, MAX_DEPOSIT_WEEKS),
            ("late_fee_percent", self.late_fee_percent, 0, 100),
            ("reminder_after_days", self.reminder_after_days, 1, 365),
            (
                "second_reminder_after_days",
                self.second_reminder_after_days,
                0,
                365,
            ),
            (
                "termination_after_days",
                self.termination_after_days,
                0,
                365,
            ),
            ("eviction_after_days", self.eviction_after_days, 1, 365),
            ("move_out_minutes", self.move_out_minutes, 1, 720),
        ] {
            check_range(&mut out, &format!("rent.{field}"), value, min, max);
        }
        let keep = self.keep_per_member;
        check_range(&mut out, "rent.keep_per_member", keep, Money::ZERO, MAX_FEE);
        if self.second_reminder_after_days <= self.reminder_after_days {
            out.push(invalid(
                "second_reminder_after_days",
                format!(
                    "{} liegt nicht nach reminder_after_days ({})",
                    self.second_reminder_after_days, self.reminder_after_days
                ),
            ));
        }
        if self.termination_after_days <= self.second_reminder_after_days {
            out.push(invalid(
                "termination_after_days",
                format!(
                    "{} liegt nicht nach second_reminder_after_days ({})",
                    self.termination_after_days, self.second_reminder_after_days
                ),
            ));
        }
        out
    }
}

/// Wochenbetrag aus der Fläche (Issue #55): `cells` Rasterzellen zu je
/// 0,25 m² mal `cents_per_sqm`, kaufmännisch auf den Cent gerundet über die
/// einzige Rundungsstelle [`Money::fraction`] (Notiz 0019). Für die
/// Kaltmiete (`cold_cents_per_sqm`) und die Nebenkosten
/// (`utilities_cents_per_sqm`). Ein Produkt jenseits von `i64` (nur bei
/// unsinnigen Flächen oder Preisen) sättigt, statt überzulaufen: Der Validator
/// soll einen Befund melden, nicht abbrechen.
pub fn cold_rent(cells: u64, cents_per_sqm: u32) -> Money {
    let product = i128::from(cells) * i128::from(cents_per_sqm);
    Money(i64::try_from(product).unwrap_or(i64::MAX)).basis_points(2_500)
}

/// Abschnitt „Instandhaltung“ (2.8, Issue #54, Notiz 0028). Zeiten in
/// Spielminuten, Beträge in Cent. Der Standard im Code ist der ausgelieferte
/// Wert, damit Testinhalte ohne Abschnitt dasselbe laden wie das Repo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MaintenanceBalance {
    /// Eigentümer-Politik je Name.
    pub policies: BTreeMap<String, PolicyDef>,
    /// Eigentümer-ID (`BuildingDef::owner`) → Politik; fehlende bekommen
    /// [`Self::default_policy`]. Ein Szenario kann einzelne ersetzen
    /// (`ScenarioDef::owners`).
    pub owners: BTreeMap<String, String>,
    pub default_policy: String,
    /// Handwerksbetrieb.
    pub craft: CraftBalance,
    /// Je Objekttyp: Arbeitszeit und Ersatzteil.
    pub repairs: BTreeMap<String, RepairDef>,
    /// Behobene Defekte so viele Tage behalten. Mindestens 8 und mehr als
    /// `satisfaction.reaction_memory_days`.
    pub retain_closed_days: u32,
    /// Objekttypen, deren Meldung als dringend gilt (Report, Monitor).
    pub urgent: Vec<String>,
}

/// Politik eines Eigentümers: Reaktionszeit ab Meldung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PolicyDef {
    /// Minuten ab Meldung bis zum Auftrag; `None` = nie (#56
    /// „Vernachlässigter Mangel“).
    pub reaction_minutes: Option<u32>,
}

/// Handwerksbetrieb (Issue #54, Entwurf 6.2): Preise und Zeiten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CraftBalance {
    /// Rolle der Handwerker (`roles.ron`).
    pub role: String,
    /// Anfahrt je Auftrag.
    pub call_out_fee: Money,
    /// Arbeitszeit je Stunde.
    pub labor_per_hour: Money,
    /// Fester Aufschlag je Auftrag in der Wartezeit-Schätzung (Vorbereiten,
    /// Abschluss, Wege), nicht im Preis.
    pub overhead_minutes: u32,
    /// Frühestens so viele Minuten nach der Vergabe beginnt ein Auftrag.
    pub lead_minutes: u32,
    /// Eine Zuteilung, die so lange nicht begonnen wurde, geht zurück in die
    /// Schlange.
    pub assign_timeout_minutes: u32,
    /// Nach so vielen abgebrochenen Versuchen gibt der Betrieb auf.
    pub max_attempts: u8,
    /// Liegt der Hunger in der Schicht unter diesem Wert (0 bis 100), isst der
    /// Handwerker in der Werkstatt, bevor er weiterarbeitet (Notiz 0077). 0
    /// schaltet die Regel ab.
    pub meal_break_below: u8,
    /// Auswärtiger Betrieb, sobald der letzte Handwerker des Viertels
    /// weggezogen ist (Issue #221): Anfahrt und Arbeitszeit in Prozent der
    /// Preise oben.
    pub outside_price_percent: u32,
    /// So viele Minuten nach der Vergabe beginnt er frühestens.
    pub outside_lead_minutes: u32,
}

impl Default for CraftBalance {
    /// Ausgelieferte Werte (Entwurf #54, 2.6; O4).
    fn default() -> Self {
        Self {
            role: "craftsman".into(),
            call_out_fee: Money::from_euros(35),
            labor_per_hour: Money::from_euros(48),
            overhead_minutes: 60,
            lead_minutes: 30,
            assign_timeout_minutes: 60,
            max_attempts: 3,
            meal_break_below: 30,
            outside_price_percent: 150,
            outside_lead_minutes: 2880,
        }
    }
}

/// Reparatur eines Objekttyps: Arbeitszeit für Preis und Schätzung,
/// Ersatzteil als Ware aus `goods.ron` (Materialpreis = deren `price`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RepairDef {
    pub labor_minutes: u32,
    pub part: String,
}

impl Default for MaintenanceBalance {
    /// Ausgelieferte Werte (Entwurf #54, 2.6; O3: 2 h, 8 h, 24 h).
    fn default() -> Self {
        let policy = |minutes: Option<u32>| PolicyDef {
            reaction_minutes: minutes,
        };
        let repair = |minutes: u32| RepairDef {
            labor_minutes: minutes,
            part: "spare_parts".into(),
        };
        let names = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        Self {
            policies: [
                ("gewissenhaft", policy(Some(120))),
                ("normal", policy(Some(480))),
                ("sparsam", policy(Some(1440))),
                ("nie", policy(None)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            owners: names(&[
                ("landlord_a", "sparsam"),
                ("landlord_b", "normal"),
                ("landlord_c", "sparsam"),
            ]),
            default_policy: "normal".into(),
            craft: CraftBalance::default(),
            repairs: [
                ("radiator", repair(45)),
                ("faucet", repair(30)),
                ("kitchen_sink", repair(30)),
                ("stove", repair(60)),
                ("bed", repair(40)),
                ("bed_metal", repair(40)),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            retain_closed_days: 14,
            urgent: vec!["radiator".into(), "faucet".into(), "kitchen_sink".into()],
        }
    }
}

impl MaintenanceBalance {
    /// Alle Befunde der Wertebereiche. Verweise auf Politiken, Rolle und
    /// Ersatzteile prüft `Registry::check`.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        for (name, policy) in &self.policies {
            // Zwei Wochen; `None` heißt nie.
            if let Some(minutes) = policy.reaction_minutes {
                let field = format!("maintenance.policies.{name}.reaction_minutes");
                check_range(&mut out, &field, minutes, 0, 14 * MINUTES_PER_DAY);
            }
        }
        let craft = &self.craft;
        for (field, value) in [
            ("call_out_fee", craft.call_out_fee),
            ("labor_per_hour", craft.labor_per_hour),
        ] {
            let field = format!("maintenance.craft.{field}");
            check_range(&mut out, &field, value, Money::ZERO, MAX_FEE);
        }
        for (field, value, min) in [
            ("overhead_minutes", craft.overhead_minutes, 0),
            ("lead_minutes", craft.lead_minutes, 0),
            ("assign_timeout_minutes", craft.assign_timeout_minutes, 1),
        ] {
            let field = format!("maintenance.craft.{field}");
            check_range(&mut out, &field, value, min, MINUTES_PER_DAY);
        }
        let lead = craft.outside_lead_minutes;
        let field = "maintenance.craft.outside_lead_minutes";
        check_range(&mut out, field, lead, 0, 14 * MINUTES_PER_DAY);
        let percent = craft.outside_price_percent;
        let field = "maintenance.craft.outside_price_percent";
        check_range(&mut out, field, percent, 100, 1_000);
        let attempts = craft.max_attempts;
        check_range(&mut out, "maintenance.craft.max_attempts", attempts, 1, 100);
        let below = craft.meal_break_below;
        check_range(
            &mut out,
            "maintenance.craft.meal_break_below",
            below,
            0,
            100,
        );
        for (ty, repair) in &self.repairs {
            let field = format!("maintenance.repairs.{ty}.labor_minutes");
            check_range(&mut out, &field, repair.labor_minutes, 1, MINUTES_PER_DAY);
        }
        // Die Untergrenze hängt an der Zufriedenheit
        // (`BalanceDef::check_defect_retention`).
        let days = self.retain_closed_days;
        check_range(&mut out, "maintenance.retain_closed_days", days, 0, 365);
        out
    }
}

/// Abschnitt „Haushalt“ (2.6, Issue #52): Vorrat, Haushaltsaufgaben, Tafel.
/// Portionen sind Stück der Zutat (`groceries`, Tafel-Portion); Zeiten in
/// Spielminuten. Der Standard im Code ist der ausgelieferte Wert.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HouseholdBalance {
    /// Startvorrat im Kühlschrank je Mitglied, falls Viertel oder Szenario
    /// nichts anderes sagen. Ohne Vorgabe bekommt ein Haushalt mindestens
    /// das Ziel bis zum ersten Fenstertag (s1, Notiz 0032).
    pub start_pantry_per_member: u32,
    /// Auslöser: Portionen je Mitglied und Tag bis zur nächsten Öffnung.
    pub daily_portions_per_member: u32,
    /// Auslöser bei verlängerter Deckung bis zum nächsten Fenstertag (Entwurf
    /// #105, 2.5): Portionen je Mitglied und Tag für die Tage über die
    /// nächste Öffnung hinaus. Höchstens `daily_portions_per_member`.
    pub extended_daily_portions_per_member: u32,
    /// Reserve über den Auslöser hinaus, je Mitglied.
    pub reserve_per_member: u32,
    /// Zusätzliche Tage Deckung, wenn um 04:00 niemand zuständig werden kann.
    pub open_extra_days: u32,
    /// Höchstens so viele erledigte Haushaltsaufgaben je Haushalt und Tag.
    pub max_chores_per_day: u32,
    /// Ein Mitglied kommt für die Verteilung nur in Frage, wenn es heute
    /// mindestens so lange im passenden Planblock ist, während der Ort offen
    /// ist.
    pub min_window_minutes: u16,
    /// Nach dem heutigen Arbeitsblock zählt die Verfügbarkeit erst so viel
    /// später (Heimweg, Pendelbahn).
    pub after_shift_minutes: u16,
    /// Frist der Zuständigen: höchstens so lange nach Beginn ihres Fensters …
    pub assignment_window_minutes: u16,
    /// … und mindestens so lange.
    pub min_deadline_minutes: u16,
    /// Die Frist endet möglichst so lange vor der letzten Startzeit, damit danach
    /// Zeit für eine Neuverteilung bleibt. Wo das passt, geht das Fenster in der
    /// Rangfolge vor.
    pub reassign_slack_minutes: u16,
    /// Letzte Startzeit = letzter Einlass bzw. Schluss minus dieser Rand.
    pub start_margin_minutes: u16,
    /// Wiedervorlage (#105, E11): Eine untätige Zuständige, die ihre
    /// zugewiesene Aufgabe jetzt nehmen dürfte, entscheidet spätestens nach
    /// so vielen Minuten neu (sonst nach 10–60 min). Höchstens 60.
    pub assigned_idle_recheck_minutes: u16,
    /// Tafel: berechtigt, wenn die Haushaltskasse unter diesem Betrag mal der
    /// Zahl der Mitglieder liegt (Cent).
    pub food_bank_threshold_per_member: Money,
    /// Vorlauf für den Weg: So lange vor Beginn ihres Fensters darf die
    /// Zuständige beginnen, und dann weckt sie der Weckruf.
    pub lead_minutes: u16,
    /// Eine offene Aufgabe wird nur angelegt, wenn bis zur letzten Startzeit
    /// noch so viel Zeit bleibt.
    pub min_remaining_minutes: u16,
    /// Dringlichkeit (0 bis 1) der Aufgabe zu Beginn ihrer Rampe. Auch der
    /// Festwert für Einräumen, Leergutgang, Aufheben und Ereignis-Tasks.
    pub base_urgency: f32,
}

impl Default for HouseholdBalance {
    /// Ausgelieferte Werte (Entwurf #52, 2.7; Festlegungen O2, O9, O16).
    fn default() -> Self {
        Self {
            start_pantry_per_member: 6,
            daily_portions_per_member: 3,
            extended_daily_portions_per_member: 1,
            reserve_per_member: 2,
            open_extra_days: 1,
            max_chores_per_day: 2,
            min_window_minutes: 60,
            after_shift_minutes: 30,
            assignment_window_minutes: 120,
            min_deadline_minutes: 60,
            reassign_slack_minutes: 60,
            start_margin_minutes: 10,
            assigned_idle_recheck_minutes: 5,
            food_bank_threshold_per_member: Money::from_euros(50),
            lead_minutes: 30,
            min_remaining_minutes: 30,
            base_urgency: 0.5,
        }
    }
}

impl HouseholdBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let invalid = |field: &str, reason: String| ContentError::Invalid {
            id: format!("balance.household.{field}"),
            reason,
        };
        let mut out = Vec::new();
        for (field, value, min, max) in [
            (
                "start_pantry_per_member",
                self.start_pantry_per_member,
                0,
                100,
            ),
            (
                "daily_portions_per_member",
                self.daily_portions_per_member,
                1,
                100,
            ),
            (
                "extended_daily_portions_per_member",
                self.extended_daily_portions_per_member,
                1,
                100,
            ),
            ("reserve_per_member", self.reserve_per_member, 0, 100),
            ("open_extra_days", self.open_extra_days, 0, 14),
            ("max_chores_per_day", self.max_chores_per_day, 1, 24),
        ] {
            check_range(&mut out, &format!("household.{field}"), value, min, max);
        }
        for (field, value, min, max) in [
            ("min_window_minutes", self.min_window_minutes, 1, 1440),
            ("after_shift_minutes", self.after_shift_minutes, 0, 1440),
            (
                "assignment_window_minutes",
                self.assignment_window_minutes,
                1,
                1440,
            ),
            ("min_deadline_minutes", self.min_deadline_minutes, 1, 1440),
            (
                "reassign_slack_minutes",
                self.reassign_slack_minutes,
                0,
                1440,
            ),
            ("start_margin_minutes", self.start_margin_minutes, 0, 1440),
            // 60 ist die längste Untätigkeit (`IDLE_MINUTES` in `city_sim`).
            (
                "assigned_idle_recheck_minutes",
                self.assigned_idle_recheck_minutes,
                1,
                60,
            ),
            ("lead_minutes", self.lead_minutes, 0, 240),
            ("min_remaining_minutes", self.min_remaining_minutes, 0, 240),
        ] {
            check_range(&mut out, &format!("household.{field}"), value, min, max);
        }
        if self.min_deadline_minutes > self.assignment_window_minutes {
            out.push(invalid(
                "min_deadline_minutes",
                format!(
                    "{} liegt über assignment_window_minutes ({})",
                    self.min_deadline_minutes, self.assignment_window_minutes
                ),
            ));
        }
        // Mit `daily_portions_per_member` 0 meldet schon die Schleife oben.
        if self.daily_portions_per_member > 0
            && self.extended_daily_portions_per_member > self.daily_portions_per_member
        {
            out.push(invalid(
                "extended_daily_portions_per_member",
                format!(
                    "{} liegt über daily_portions_per_member ({})",
                    self.extended_daily_portions_per_member, self.daily_portions_per_member
                ),
            ));
        }
        check_range(
            &mut out,
            "household.food_bank_threshold_per_member",
            self.food_bank_threshold_per_member,
            Money::ZERO,
            MAX_FEE,
        );
        // Weckruf und Aufgaben laufen im 5-Minuten-Raster.
        for (field, value) in [
            ("lead_minutes", self.lead_minutes),
            ("min_remaining_minutes", self.min_remaining_minutes),
        ] {
            if value % 5 != 0 {
                out.push(invalid(field, format!("{value} ist kein Vielfaches von 5")));
            }
        }
        let base = self.base_urgency;
        check_range(&mut out, "household.base_urgency", base, 0.0, 1.0);
        out
    }
}

/// Abschnitt „Betriebe“ (2.5, Issue #51). Alle Zeiten in Spielminuten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BusinessBalance {
    /// Letzter Einlass vor Ladenschluss (Projektplan, Randfall 1).
    pub last_entry_minutes: u16,
    /// Beginnt der erste Dienst höchstens so spät nach der Öffnungszeit,
    /// öffnet das Kundenfenster mit der Öffnungszeit.
    pub open_tolerance_minutes: u16,
    /// So lange über `now` hinaus gilt gehaltenes Personal als im Dienst;
    /// erneuert an jedem 5-Minuten-Takt. Muss größer als 5 sein.
    pub hold_minutes: u16,
    /// Fällt das Personal aus, kommt die Aushilfe frühestens so lange nach der Anfrage. So lange
    /// vor der Schicht kann sie auch der Spieler noch übernehmen (Notiz 0094).
    pub substitute_lead_minutes: u16,
    /// Fehlt der Spieler in einer übernommenen Schicht so lange am Stück, sucht der Betrieb
    /// jemand anderen.
    pub substitute_wait_minutes: u16,
    /// Laufkundschaft je Betriebstyp (Schlüssel aus `businesses.ron`).
    pub walk_in: BTreeMap<String, WalkInDef>,
    /// Getränke der Laufkundschaft je Betriebstyp (Issue #79).
    pub walk_in_drinks: BTreeMap<String, WalkInDrinksDef>,
}

impl Default for BusinessBalance {
    /// Startwerte aus dem Entwurf zu #51; ohne Laufkundschaft.
    fn default() -> Self {
        Self {
            last_entry_minutes: 15,
            open_tolerance_minutes: 15,
            hold_minutes: 10,
            substitute_lead_minutes: 60,
            substitute_wait_minutes: 30,
            walk_in: BTreeMap::new(),
            walk_in_drinks: BTreeMap::new(),
        }
    }
}

/// Laufkundschaft von außerhalb je Öffnungstag (Kulisse, Issue #51).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WalkInDef {
    /// Zufluss je Öffnungstag (Cent) von `WalkInCustomers` an den Betrieb.
    pub daily_cents: u32,
    /// Pauschaler Abgang je Öffnungstag (Stück je Ware, höchstens der Bestand).
    pub units: BTreeMap<String, u32>,
}

/// Getränke mit Pfand, die Laufkundschaft zu jeder vollen Stunde mit offenem
/// Kundenfenster kauft (Issue #79). Bezahlt werden Preis und Pfand.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WalkInDrinksDef {
    /// Stück je Stunde und Ware, höchstens der Bestand.
    pub per_hour: BTreeMap<String, u32>,
    /// Anteil, der im Viertel getrunken wird und dort Leergut hinterlässt; der
    /// Rest verlässt das Viertel.
    pub drunk_here_permille: u32,
    /// Leerer Kasten, den höchstens einmal am Tag jemand kauft und stehen lässt.
    #[serde(rename = "crate")]
    pub crate_offer: Option<CrateDef>,
    pub place_weights: PlaceWeights,
}

/// Der stehen gelassene Kasten aus [`WalkInDrinksDef`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrateDef {
    pub good: String,
    /// Wahrscheinlichkeit je Öffnungstag.
    pub day_permille: u32,
}

/// Wo getrunken wird: Gewicht je Außenort nach seiner Art. So gilt der Abschnitt
/// für jedes Viertel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlaceWeights {
    /// Außenort mit einer Haltestelle, gleich welcher Art.
    pub tram_stop: u32,
    pub sidewalk: u32,
    pub courtyard: u32,
    pub street: u32,
}

impl PlaceWeights {
    /// Höchstes Gewicht je Ort.
    pub const MAX: u32 = 1_000;

    pub const fn all(&self) -> [u32; 4] {
        [self.tram_stop, self.sidewalk, self.courtyard, self.street]
    }
}

impl BusinessBalance {
    /// Alle Befunde der Wertebereiche. Verweise auf Betriebstypen und Waren
    /// prüft `Registry::check`.
    pub fn findings(&self) -> Vec<ContentError> {
        let invalid = |field: &str, reason: String| ContentError::Invalid {
            id: format!("balance.businesses.{field}"),
            reason,
        };
        let mut out = Vec::new();
        for (field, value, min, max) in [
            // Länger als der 5-Minuten-Takt des Haltens.
            ("hold_minutes", self.hold_minutes, 6, 240),
            (
                "substitute_lead_minutes",
                self.substitute_lead_minutes,
                1,
                180,
            ),
            (
                "substitute_wait_minutes",
                self.substitute_wait_minutes,
                1,
                240,
            ),
            ("last_entry_minutes", self.last_entry_minutes, 0, 59),
            ("open_tolerance_minutes", self.open_tolerance_minutes, 0, 59),
        ] {
            check_range(&mut out, &format!("businesses.{field}"), value, min, max);
        }
        for (business, def) in &self.walk_in {
            let field = format!("businesses.walk_in.{business}");
            // 100.000 € je Öffnungstag.
            let cents = def.daily_cents;
            check_range(
                &mut out,
                &format!("{field}.daily_cents"),
                cents,
                0,
                10_000_000,
            );
            for (good, &units) in &def.units {
                let field = format!("{field}.units.{good}");
                check_range(&mut out, &field, units, 1, 10_000);
            }
        }
        for (business, def) in &self.walk_in_drinks {
            let field = |name: &str| format!("walk_in_drinks.{business}.{name}");
            for (good, &pieces) in &def.per_hour {
                let field = format!("businesses.{}.{good}", field("per_hour"));
                check_range(&mut out, &field, pieces, 0, 1_000);
            }
            let day = def.crate_offer.as_ref().map_or(0, |c| c.day_permille);
            for (name, value) in [
                ("drunk_here_permille", def.drunk_here_permille),
                ("crate.day_permille", day),
            ] {
                if value > 1_000 {
                    out.push(invalid(&field(name), format!("{value} liegt über 1000")));
                }
            }
            let weights = def.place_weights.all();
            if let Some(w) = weights.iter().find(|w| **w > PlaceWeights::MAX) {
                let reason = format!("{w} liegt über {}", PlaceWeights::MAX);
                out.push(invalid(&field("place_weights"), reason));
            }
            let litters = def.drunk_here_permille > 0 || day > 0;
            if litters && weights == [0; 4] {
                let reason = "alle 0, das Leergut hat keinen Ort".to_owned();
                out.push(invalid(&field("place_weights"), reason));
            }
        }
        out
    }
}

/// Abschnitt „Waren“ (2.3, Issue #49). Seit Issue #51 leer: Bestand kommt
/// aus Startbestand, Lieferung und Backen, eine leere Auslage ist
/// ausverkauft. Die Tragkapazität steht im Abschnitt `items`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoodsBalance {}

/// Abschnitt „Geld“ (2.4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoneyBalance {
    #[serde(default)]
    pub start_balance: StartBalances,
    #[serde(default)]
    pub social_benefit: SocialBenefitDef,
    #[serde(default)]
    pub wages: WagesDef,
}

/// Startguthaben je Kontoart in Cent. Negative Werte sind ungültig.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StartBalances {
    /// Haushaltskasse eines Haushalts.
    pub household: Money,
    /// Konto eines Betriebs (Ladeneinheit).
    pub business: Money,
    /// Konto eines NPC-Eigentümers (`BuildingDef::owner`).
    pub owner: Money,
}

/// Sozialleistung: Grundbedarf (2.4) und Wohnkostenanteil (2.9, Issue #55).
///
/// Grundbedarf: Ein Haushalt, dessen Wocheneinkommen (Löhne und Renten aller
/// Mitglieder) unter `income_threshold_per_member` mal Mitgliederzahl liegt,
/// bekommt die Differenz zum Grundbedarf (`basic_need_per_member` mal
/// Mitgliederzahl) – eine Aufstockung, keine Pauschale.
///
/// Wohnkostenanteil: Reicht das Einkommen eines Haushalts mit Mietvertrag nicht
/// für Grundbedarf plus Bruttomiete, übernimmt die Stadt die Bruttomiete bis
/// `housing_cap_per_household`, gemindert um das Einkommen über dem
/// Grundbedarf. Die Minderung wirkt Cent für Cent, es gibt also keine Schwelle,
/// an der mehr Lohn weniger Geld bedeutet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SocialBenefitDef {
    /// Wöchentlicher Grundbedarf je Haushaltsmitglied in Cent.
    pub basic_need_per_member: Money,
    /// Einkommensschwelle je Haushaltsmitglied in Cent pro Woche.
    pub income_threshold_per_member: Money,
    /// Höchste Bruttomiete je Haushalt und Woche in Cent, die der
    /// Wohnkostenanteil anerkennt (Issue #55); 0 = kein Wohnkostenanteil.
    pub housing_cap_per_household: Money,
}

/// Lohntakt. Die Beträge stehen in `roles.ron`, der Zahltag ist der
/// Wochentakt Montag 08:00 (`PERIODIC_TICKS` in `city_sim`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WagesDef {
    /// Erste Spielwoche mit Zahltag: `0` heißt Tag 0 (Montag 08:00 des
    /// Starttags), `1` heißt Tag 7. Das Startguthaben deckt die Wochen davor.
    pub first_payment_week: u64,
}

impl Default for WagesDef {
    fn default() -> Self {
        Self {
            first_payment_week: 1,
        }
    }
}

/// Abschnitt „Warteschlangen“ (2.2, Issue #48). Zeiten in Spielminuten.
///
/// Die Ungeduldsgrenze beim Einreihen ist `patience_base_minutes` mal einem
/// Faktor aus Persönlichkeit und Dringlichkeit, begrenzt auf
/// `patience_min_minutes` bis `patience_max_minutes`. Wer bei einer
/// Mehrpersonen-Interaktion zuerst am Slot steht, wartet höchstens
/// `partner_wait_minutes` auf die übrigen Akteure.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QueueBalance {
    /// Grundwert der Ungeduldsgrenze.
    pub patience_base_minutes: u32,
    /// Untergrenze der Ungeduldsgrenze (größer als null).
    pub patience_min_minutes: u32,
    /// Obergrenze der Ungeduldsgrenze (mindestens die Untergrenze).
    pub patience_max_minutes: u32,
    /// Höchste Wartezeit am Slot auf fehlende Mitakteure (größer als null).
    pub partner_wait_minutes: u32,
    /// So viel länger (Anteil) wartet, wer ganz gewissenhaft ist (1.0).
    pub patience_conscientiousness: f32,
    /// So viel kürzer (Anteil) wartet, wer ganz aktiv ist (1.0).
    pub patience_activity: f32,
    /// So viel länger (Anteil) wartet, wessen beworbenes Bedürfnis ganz
    /// dringend ist (1).
    pub patience_urgency: f32,
}

impl Default for QueueBalance {
    /// Startwerte wie im Entwurf zu #48, damit ein Profil ohne diesen
    /// Abschnitt gültige Warteschlangen hat.
    fn default() -> Self {
        Self {
            patience_base_minutes: 8,
            patience_min_minutes: 2,
            patience_max_minutes: 20,
            partner_wait_minutes: 10,
            patience_conscientiousness: 0.3,
            patience_activity: 0.3,
            patience_urgency: 0.5,
        }
    }
}

impl QueueBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let (base, min, max) = (
            self.patience_base_minutes,
            self.patience_min_minutes,
            self.patience_max_minutes,
        );
        for (field, value) in [
            ("patience_base_minutes", base),
            ("patience_min_minutes", min),
            ("patience_max_minutes", max),
            ("partner_wait_minutes", self.partner_wait_minutes),
        ] {
            check_range(&mut out, &format!("queues.{field}"), value, 1, 240);
        }
        for (field, value) in [
            (
                "patience_conscientiousness",
                self.patience_conscientiousness,
            ),
            ("patience_activity", self.patience_activity),
            ("patience_urgency", self.patience_urgency),
        ] {
            check_range(&mut out, &format!("queues.{field}"), value, 0.0, 1.0);
        }
        let mut invalid = |field: &str, reason: String| {
            out.push(ContentError::Invalid {
                id: format!("balance.queues.{field}"),
                reason,
            });
        };
        if max < min {
            let reason = format!("{max} liegt unter patience_min_minutes ({min})");
            invalid("patience_max_minutes", reason);
        } else if !(min..=max).contains(&base) {
            let reason = format!(
                "{base} liegt nicht zwischen patience_min_minutes ({min}) und \
                 patience_max_minutes ({max})"
            );
            invalid("patience_base_minutes", reason);
        }
        // Persönlichkeitswerte reichen von −1 bis 1: Darüber könnte die Geduld
        // negativ werden.
        let sum = self.patience_conscientiousness + self.patience_activity;
        if sum > 1.0 {
            invalid(
                "patience_activity",
                format!("mit patience_conscientiousness zusammen {sum}, erlaubt höchstens 1"),
            );
        }
        out
    }
}

impl BalanceDef {
    /// Alle Befunde der Wertebereiche, Abschnitt für Abschnitt. Verweise auf
    /// anderen Content prüft der Validator (`Registry::check`).
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = self.money.findings();
        out.extend(self.climate.findings());
        out.extend(self.queues.findings());
        out.extend(self.businesses.findings());
        out.extend(self.household.findings());
        out.extend(self.maintenance.findings());
        out.extend(self.check_defect_retention().err());
        out.extend(self.items.findings());
        out.extend(self.rent.findings());
        out.extend(self.rent_reduction.findings());
        out.extend(self.satisfaction.findings());
        out.extend(self.player.findings());
        out.extend(self.gigs.findings());
        out.extend(self.estate.findings());
        out.extend(self.letting.findings());
        out.extend(self.decision.findings());
        out.extend(self.pastime.findings());
        out.extend(choices::findings(&self.choices));
        out
    }

    /// Erster Befund aller Abschnitte.
    pub fn validate(&self) -> Result<(), ContentError> {
        self.findings().into_iter().next().map_or(Ok(()), Err)
    }
}

impl MoneyBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let (start, benefit) = (&self.start_balance, &self.social_benefit);
        for (field, value, max) in [
            (
                "start_balance.household",
                start.household,
                MAX_START_BALANCE,
            ),
            ("start_balance.business", start.business, MAX_START_BALANCE),
            ("start_balance.owner", start.owner, MAX_START_BALANCE),
            (
                "social_benefit.basic_need_per_member",
                benefit.basic_need_per_member,
                MAX_FEE,
            ),
            (
                "social_benefit.income_threshold_per_member",
                benefit.income_threshold_per_member,
                MAX_FEE,
            ),
            (
                "social_benefit.housing_cap_per_household",
                benefit.housing_cap_per_household,
                MAX_FEE,
            ),
        ] {
            check_range(&mut out, &format!("money.{field}"), value, Money::ZERO, max);
        }
        let week = self.wages.first_payment_week;
        check_range(&mut out, "money.wages.first_payment_week", week, 0, 8);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> BalanceDef {
        ron::from_str(text).unwrap()
    }

    /// Issue #52 (Entwurf 2.7): Der Standard im Code ist der ausgelieferte
    /// Abschnitt `household`; ein Teilabschnitt nimmt für den Rest die
    /// Standards.
    #[test]
    fn balance_household_defaults_match_shipped() {
        let shipped: BalanceDef = crate::registry::read_ron(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/balance.ron"),
        )
        .unwrap();
        assert_eq!(shipped.household, HouseholdBalance::default());
        let def = parse("Balance(household: (food_bank_threshold_per_member: 7_500))");
        assert_eq!(
            def.household.food_bank_threshold_per_member,
            Money::from_euros(75)
        );
        assert_eq!(def.household.daily_portions_per_member, 3);
        assert_eq!(def.household.start_pantry_per_member, 6);
        def.validate().unwrap();
    }

    /// Issue #54 (Entwurf 2.6): Der Standard im Code ist der ausgelieferte
    /// Abschnitt `maintenance`; ein Teilabschnitt nimmt für den Rest die
    /// Standards.
    #[test]
    fn balance_maintenance_defaults_match_shipped() {
        let shipped: BalanceDef = crate::registry::read_ron(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/balance.ron"),
        )
        .unwrap();
        assert_eq!(shipped.maintenance, MaintenanceBalance::default());
        let def = parse(
            r#"Balance(maintenance: (owners: {"landlord_c": "nie"}, craft: (call_out_fee: 4_000)))"#,
        );
        assert_eq!(def.maintenance.owners.len(), 1);
        assert_eq!(def.maintenance.policies["nie"].reaction_minutes, None);
        assert_eq!(def.maintenance.craft.call_out_fee, Money::from_euros(40));
        assert_eq!(def.maintenance.craft.labor_per_hour, Money::from_euros(48));
        assert_eq!(def.maintenance.repairs["radiator"].labor_minutes, 45);
        def.validate().unwrap();
    }

    #[test]
    fn household_balance_findings() {
        let def = HouseholdBalance {
            daily_portions_per_member: 0,
            min_deadline_minutes: 150,
            food_bank_threshold_per_member: Money(-1),
            ..HouseholdBalance::default()
        };
        let found: Vec<String> = def.findings().iter().map(ToString::to_string).collect();
        assert_eq!(found.len(), 3, "{found:#?}");
        assert!(found[0].contains("daily_portions_per_member"), "{found:#?}");
        assert!(
            found[1].contains("liegt über assignment_window_minutes"),
            "{found:#?}"
        );
        assert!(
            found[2].contains("-0,01 €, erlaubt 0,00 € bis "),
            "{found:#?}"
        );
        // Wiedervorlage (#105, E11): größer als 0, höchstens 60.
        for (value, reason) in [(0, "0, erlaubt 1 bis 60"), (61, "61, erlaubt 1 bis 60")] {
            let def = HouseholdBalance {
                assigned_idle_recheck_minutes: value,
                ..HouseholdBalance::default()
            };
            let found: Vec<String> = def.findings().iter().map(ToString::to_string).collect();
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(
                found[0].contains("assigned_idle_recheck_minutes"),
                "{found:#?}"
            );
            assert!(found[0].contains(reason), "{found:#?}");
        }
        // Verlängerte Deckung (#105): mindestens 1, höchstens der volle Satz.
        for (value, reason) in [
            (0, "0, erlaubt 1 bis 100"),
            (4, "liegt über daily_portions_per_member"),
        ] {
            let def = HouseholdBalance {
                extended_daily_portions_per_member: value,
                ..HouseholdBalance::default()
            };
            let found: Vec<String> = def.findings().iter().map(ToString::to_string).collect();
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(
                found[0].contains("extended_daily_portions_per_member"),
                "{found:#?}"
            );
            assert!(found[0].contains(reason), "{found:#?}");
        }
    }

    #[test]
    fn missing_sections_take_defaults() {
        let def = parse("Balance()");
        assert_eq!(def, BalanceDef::default());
        assert_eq!(def.money.wages.first_payment_week, 1);
        def.validate().unwrap();
    }

    /// Teilweise angegebene Abschnitte laden; fehlende Felder bekommen den
    /// Standardwert.
    #[test]
    fn missing_fields_take_defaults() {
        let def = parse("Balance(money: (start_balance: (household: 100)))");
        assert_eq!(def.money.start_balance.household, Money(100));
        assert_eq!(def.money.start_balance.business, Money::ZERO);
        assert_eq!(def.money.start_balance.owner, Money::ZERO);
        let def = parse("Balance(money: (wages: ()))");
        assert_eq!(def.money.wages, WagesDef::default());
        assert_eq!(def.money.wages.first_payment_week, 1);
        let def = parse("Balance(money: (social_benefit: (basic_need_per_member: 5)))");
        assert_eq!(def.money.social_benefit.basic_need_per_member, Money(5));
        assert_eq!(
            def.money.social_benefit.income_threshold_per_member,
            Money::ZERO
        );
        def.validate().unwrap();
    }

    /// Abnahme #50: Ein negatives Startguthaben wird abgelehnt.
    #[test]
    fn negative_start_balance_is_rejected() {
        let def =
            parse("Balance(money: (start_balance: (household: 100, business: -1, owner: 0)))");
        let err = def.validate().unwrap_err().to_string();
        assert!(
            err.contains("balance.money.start_balance.business"),
            "{err}"
        );
        assert!(err.contains("-0,01 €"), "{err}");
    }

    /// Abschnitt `queues` (#48): Standardwerte ohne Abschnitt, teilweise
    /// Angaben laden, ungültige Werte werden mit Feldnamen gemeldet.
    #[test]
    fn queue_section_defaults_and_validation() {
        let def = parse("Balance()");
        assert_eq!(
            def.queues,
            QueueBalance {
                patience_base_minutes: 8,
                patience_min_minutes: 2,
                patience_max_minutes: 20,
                partner_wait_minutes: 10,
                patience_conscientiousness: 0.3,
                patience_activity: 0.3,
                patience_urgency: 0.5,
            }
        );
        let def = parse("Balance(queues: (partner_wait_minutes: 5))");
        assert_eq!(def.queues.partner_wait_minutes, 5);
        assert_eq!(def.queues.patience_base_minutes, 8);
        def.validate().unwrap();

        let err = parse("Balance(queues: (partner_wait_minutes: 0))")
            .validate()
            .unwrap_err()
            .to_string();
        assert!(err.contains("balance.queues.partner_wait_minutes"), "{err}");
        let err = parse("Balance(queues: (patience_min_minutes: 30))")
            .validate()
            .unwrap_err()
            .to_string();
        assert!(err.contains("balance.queues.patience_max_minutes"), "{err}");
    }

    /// Issue #58: Die Geduldsfaktoren sind Anteile und zusammen nie so groß,
    /// dass die Geduld negativ wird.
    #[test]
    fn patience_shares_are_checked() {
        let error = |section: &str| {
            let def = parse(&format!("Balance(queues: ({section}))"));
            def.validate().expect_err(section).to_string()
        };
        for field in [
            "patience_conscientiousness",
            "patience_activity",
            "patience_urgency",
        ] {
            for value in ["-0.5", "1.5", "NaN", "inf"] {
                let error = error(&format!("{field}: {value}"));
                let expected = format!("balance.queues.{field}`: {value}, erlaubt 0 bis 1");
                assert!(error.contains(&expected), "{error}");
            }
        }
        let error = error("patience_conscientiousness: 0.75, patience_activity: 0.5");
        assert!(error.contains("zusammen 1.25"), "{error}");
    }

    /// Issue #58: Vorlauf und Rest im 5-Minuten-Raster, Dringlichkeit als Anteil.
    #[test]
    fn household_lead_and_urgency_are_checked() {
        for (field, value, reason) in [
            ("lead_minutes", "245", "245, erlaubt 0 bis 240"),
            ("lead_minutes", "33", "33 ist kein Vielfaches von 5"),
            ("min_remaining_minutes", "245", "245, erlaubt 0 bis 240"),
            (
                "min_remaining_minutes",
                "33",
                "33 ist kein Vielfaches von 5",
            ),
            ("base_urgency", "-0.5", "-0.5, erlaubt 0 bis 1"),
            ("base_urgency", "1.5", "1.5, erlaubt 0 bis 1"),
            ("base_urgency", "NaN", "NaN, erlaubt 0 bis 1"),
            ("base_urgency", "inf", "inf, erlaubt 0 bis 1"),
        ] {
            let def = parse(&format!("Balance(household: ({field}: {value}))"));
            let error = def.validate().unwrap_err().to_string();
            let expected = format!("balance.household.{field}`: {reason}");
            assert!(error.contains(&expected), "{error}");
        }
    }

    #[test]
    fn negative_social_benefit_is_rejected() {
        let def = parse(
            "Balance(money: (social_benefit: (basic_need_per_member: -5, \
             income_threshold_per_member: 0)))",
        );
        assert!(def.validate().is_err());
    }

    /// Abschnitt `businesses` (#51): Standardwerte ohne Abschnitt, teilweise
    /// Angaben laden, ungültige Werte werden mit Feldnamen gemeldet.
    #[test]
    fn businesses_section_defaults() {
        let def = parse("Balance()");
        assert_eq!(def.businesses, BusinessBalance::default());
        assert_eq!(def.businesses.last_entry_minutes, 15);
        assert_eq!(def.businesses.open_tolerance_minutes, 15);
        assert_eq!(def.businesses.hold_minutes, 10);
        assert!(def.businesses.walk_in.is_empty());
        let def = parse(
            "Balance(businesses: (hold_minutes: 12, walk_in: { \"kiosk\": (daily_cents: 22_000) }))",
        );
        assert_eq!(def.businesses.hold_minutes, 12);
        assert_eq!(def.businesses.last_entry_minutes, 15);
        assert_eq!(def.businesses.walk_in["kiosk"].daily_cents, 22_000);
        assert!(def.businesses.walk_in["kiosk"].units.is_empty());
        def.validate().unwrap();

        let err = parse("Balance(businesses: (hold_minutes: 5))")
            .validate()
            .unwrap_err()
            .to_string();
        assert!(err.contains("balance.businesses.hold_minutes"), "{err}");
        let def =
            parse("Balance(businesses: (last_entry_minutes: 60, open_tolerance_minutes: 90))");
        let found: Vec<String> = def
            .businesses
            .findings()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(found.len(), 2, "{found:#?}");
        assert!(found[0].contains("last_entry_minutes"), "{found:#?}");
        assert!(found[1].contains("open_tolerance_minutes"), "{found:#?}");
    }
}
