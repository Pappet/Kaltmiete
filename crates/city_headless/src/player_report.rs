//! Kennzahlen des Spielers und die Erwartungen an ihn: Postfach (Issue #165), Einnahmen und
//! Ausgaben nach Art, Schichten und kritische Stunden je Bedürfnis (Issue #167). Ohne
//! Spieler im Szenario steht davon nichts im Report.

use crate::Violation;
use city_content::{Expectation, Registry};
use city_core::{Money, SimTime};
use city_sim::SimWorld;
use city_sim::household::HouseholdChores;
use city_sim::player::{FlatView, MessageKind, RecapKind, RecapPeriod, RecapSums};
use city_sim::rent::ContractStats;
use serde::Serialize;
use std::collections::BTreeMap;

/// Der Spieler an einem Spieltag, auch ohne Wohnung.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PlayerMetrics {
    /// An diesem Tag gekommene Nachrichten je Art (`post_neu`). Was die Obergrenze
    /// des Postfachs noch am selben Tag verdrängt, fehlt.
    pub messages: BTreeMap<&'static str, u64>,
    /// Ungelesene Nachrichten am Tagesende (`post_ungelesen`).
    pub unread: u64,
    /// Kasse am Tagesende (`spieler_kasse`); `None`, wenn es ihn nicht mehr gibt.
    pub funds: Option<Money>,
    /// Hat er am Tagesende keine Wohnung (`spieler_ohne_wohnung`, 0 oder 1)?
    pub homeless: bool,
    /// Einnahmen und Ausgaben des Tages nach Art (`spieler_einnahmen`,
    /// `spieler_ausgaben`), wie im Tagesrückblick.
    pub income: BTreeMap<&'static str, Money>,
    pub expenses: BTreeMap<&'static str, Money>,
    /// Schichten, zu denen er kam (`spieler_schichten`), und seine Minuten im Betrieb
    /// (`spieler_schicht_minuten`). Kündigt er in der Schicht, fehlen bis zu
    /// [`crate::SAMPLE_MINUTES`].
    pub shifts: u64,
    pub shift_minutes: u64,
    /// Bezahlte Gelegenheitsjobs (`spieler_jobs`).
    pub gigs: u64,
    /// Stunden im roten Bereich der Anzeige (`player.critical_urgency_milli`) je Bedürfnis
    /// (`spieler_kritisch_h`), nur Bedürfnisse mit Werten.
    pub critical_hours: BTreeMap<String, f64>,
    /// Portionen von der Tafel (`spieler_tafel`).
    pub food_bank_portions: u64,
    /// Sein Haus am Tagesende; fehlt ohne Haus (Notiz 0093).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub house: Option<HouseMetrics>,
}

/// Das Haus des Spielers an einem Spieltag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct HouseMetrics {
    /// Was vom Kaufpreis noch zu zahlen ist, mit offenen Raten (`haus_restschuld`).
    pub owed: Money,
    /// Fällige Raten und Grundsteuer, die er nicht gezahlt hat (`haus_rueckstand`).
    pub open: Money,
    /// Laufende Mietverträge (`haus_mieter`) und ihr Mietrückstand (`haus_mietrueckstand`).
    pub tenants: u64,
    pub rent_arrears: Money,
    /// Leere Wohnungen (`haus_leer`), Inserate (`haus_inserate`) und Bewerber darauf
    /// (`haus_bewerber`, Notiz 0098).
    pub vacant: u64,
    pub listed: u64,
    pub applicants: u64,
}

impl PlayerMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert); Arten nur mit Werten.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let mut rows: Vec<(&'static str, &str, String)> = Vec::new();
        for (kind, n) in &self.messages {
            rows.push(("post_neu", kind, n.to_string()));
        }
        rows.push(("post_ungelesen", "", self.unread.to_string()));
        if let Some(funds) = self.funds {
            rows.push(("spieler_kasse", "", funds.cents().to_string()));
        }
        for (metric, sums) in [
            ("spieler_einnahmen", &self.income),
            ("spieler_ausgaben", &self.expenses),
        ] {
            let sums = sums.iter();
            rows.extend(sums.map(|(kind, sum)| (metric, *kind, sum.cents().to_string())));
        }
        let homeless = u64::from(self.homeless);
        rows.push(("spieler_ohne_wohnung", "", homeless.to_string()));
        rows.push(("spieler_schichten", "", self.shifts.to_string()));
        rows.push((
            "spieler_schicht_minuten",
            "",
            self.shift_minutes.to_string(),
        ));
        rows.push(("spieler_jobs", "", self.gigs.to_string()));
        for (need, hours) in &self.critical_hours {
            rows.push(("spieler_kritisch_h", need, format!("{hours:.2}")));
        }
        rows.push(("spieler_tafel", "", self.food_bank_portions.to_string()));
        if let Some(house) = self.house {
            for (metric, value) in [
                ("haus_restschuld", house.owed.cents()),
                ("haus_rueckstand", house.open.cents()),
                ("haus_mieter", house.tenants as i64),
                ("haus_mietrueckstand", house.rent_arrears.cents()),
                ("haus_leer", house.vacant as i64),
                ("haus_inserate", house.listed as i64),
                ("haus_bewerber", house.applicants as i64),
            ] {
                rows.push((metric, "", value.to_string()));
            }
        }
        rows
    }
}

/// Was die drei Erwartungen an den Spieler verlangen.
#[derive(Default)]
struct Rules {
    /// Bedürfnisse, Schwelle und Frist in Minuten.
    survives: Vec<(Vec<String>, f32, u64)>,
    min_payments: Option<u32>,
    work: Option<(Money, Money)>,
}

/// Misst den Spieler im Lauf und prüft die Erwartungen an ihn.
pub(crate) struct PlayerLog<'a> {
    registry: &'a Registry,
    rules: Rules,
    /// Die erste Nachricht, die noch kein Tag gezählt hat, am ersten Tag also 0: Was beim
    /// Einzug kaputt ist, meldet das Postfach schon beim Aufbau.
    next_message: u64,
    today: PlayerMetrics,
    /// Der laufende Zeitraum seines Rückblicks bei der letzten Messung.
    period: Option<RecapPeriod>,
    /// Die laufende Schicht und die Ticks darin bei der letzten Messung.
    shift: Option<(SimTime, u64)>,
    /// Minuten am Stück unter der Schwelle je Regel und Bedürfnis.
    streaks: BTreeMap<(usize, String), u64>,
    food_bank: u64,
    rent: ContractStats,
    in_arrears: bool,
    homeless: bool,
    wages: Money,
    bottle_deposit: Money,
}

impl<'a> PlayerLog<'a> {
    pub(crate) fn new(registry: &'a Registry, expectations: &[Expectation]) -> Self {
        let mut rules = Rules::default();
        for expectation in expectations {
            match expectation {
                Expectation::PlayerSurvives {
                    needs,
                    below,
                    max_minutes,
                } => {
                    let max = u64::from(*max_minutes);
                    rules.survives.push((needs.clone(), *below, max));
                }
                Expectation::PlayerRentOnTime { min_payments } => {
                    let least = rules.min_payments.unwrap_or(0);
                    rules.min_payments = Some(least.max(*min_payments));
                }
                Expectation::PlayerLivesOnWork {
                    min_wage,
                    max_bottle_deposit: most,
                } => {
                    let (wage, deposit) = rules.work.unwrap_or((*min_wage, *most));
                    rules.work = Some((wage.max(*min_wage), deposit.min(*most)));
                }
                _ => {}
            }
        }
        Self {
            registry,
            rules,
            next_message: 0,
            today: PlayerMetrics::default(),
            period: None,
            shift: None,
            streaks: BTreeMap::new(),
            food_bank: 0,
            rent: ContractStats::default(),
            in_arrears: false,
            homeless: false,
            wages: Money::ZERO,
            bottle_deposit: Money::ZERO,
        }
    }

    /// Misst am Ende eines Abschnitts von `minutes` Spielminuten. Er zählt zum Tag davor.
    pub(crate) fn sample(&mut self, sim: &SimWorld, minutes: u64, found: &mut Vec<Violation>) {
        self.count_money(sim, found);
        self.count_shift(sim);
        self.count_food_bank(sim, found);
        // Eine Räumung meldet das Tagesende.
        let Some(needs) = sim.player_needs() else {
            return;
        };
        let from = self.registry.balance.player.critical_urgency_milli as f32 / 1000.0;
        for (need, &value) in &needs.values {
            let def = self.registry.needs.get(need);
            if def.is_some_and(|def| def.urgency_at(value) >= from) {
                let hours = self.today.critical_hours.entry(need.clone()).or_default();
                *hours += minutes as f64 / 60.0;
            }
        }
        for (rule, (watched, below, max)) in self.rules.survives.iter().enumerate() {
            for need in watched {
                let streak = self.streaks.entry((rule, need.clone())).or_default();
                if needs.values.get(need).is_none_or(|value| value >= below) {
                    *streak = 0;
                    continue;
                }
                *streak += minutes;
                // Genau einmal je Strähne melden.
                if *streak > *max && *streak - minutes <= *max {
                    let message = format!("{need} seit mehr als {max} min unter {below}");
                    found.push(violation(sim.now(), SURVIVES, message));
                }
            }
        }
    }

    /// Buchungen seit der letzten Messung, aus dem Rückblick: Der Ringpuffer der Buchungen
    /// verdrängt. Ein Zeitraum endet erst nach Stunden Schlaf, zwischen zwei Messungen also
    /// höchstens einer.
    fn count_money(&mut self, sim: &SimWorld, found: &mut Vec<Violation>) {
        let Some(recap) = sim.player_recap() else {
            return;
        };
        let mut parts: Vec<(Option<RecapPeriod>, &RecapPeriod)> = Vec::new();
        let before = self.period.take();
        match before {
            Some(before) if before.since != recap.open.since => {
                let closed = recap.last.as_ref().map(|last| &last.period);
                parts.extend(closed.map(|closed| (Some(before), closed)));
                parts.push((None, &recap.open));
            }
            before => parts.push((before, &recap.open)),
        }
        for (before, now) in parts {
            let (income, expenses) = before.map(|b| (b.income, b.expenses)).unwrap_or_default();
            for (kind, sum) in added(&income, &now.income) {
                *self.today.income.entry(kind_key(kind)).or_default() += sum;
                if kind == RecapKind::Gig {
                    // Jeder Job bringt denselben Lohn.
                    let wage = self.registry.balance.gigs.wage;
                    self.today.gigs += (sum.cents() / wage.cents()) as u64;
                }
                self.check_income(sim.now(), kind, sum, found);
            }
            for (kind, sum) in added(&expenses, &now.expenses) {
                *self.today.expenses.entry(kind_key(kind)).or_default() += sum;
            }
        }
        self.period = Some(recap.open.clone());
    }

    fn check_income(
        &mut self,
        at: SimTime,
        kind: RecapKind,
        sum: Money,
        found: &mut Vec<Violation>,
    ) {
        let Some((_, max_deposit)) = self.rules.work else {
            return;
        };
        let message = match kind {
            RecapKind::Wage => {
                self.wages += sum;
                return;
            }
            RecapKind::Gig => return,
            RecapKind::BottleDeposit => {
                self.bottle_deposit += sum;
                let all = self.bottle_deposit;
                if all <= max_deposit {
                    return;
                }
                format!("{all} Pfand seit Beginn, erlaubt {max_deposit}")
            }
            kind => format!("Einnahme `{}`: {sum}", kind_key(kind)),
        };
        found.push(violation(at, WORKS, message));
    }

    fn count_shift(&mut self, sim: &SimWorld) {
        let job = sim.player_job();
        let now = job.and_then(|job| Some((job.start, job.worked?)));
        if let Some((start, worked)) = now {
            let before = self.shift.filter(|&(at, _)| at == start);
            let before = before.map_or(0, |(_, worked)| worked);
            self.today.shifts += u64::from(before == 0 && worked > 0);
            // Ganze Minuten seit Schichtbeginn, damit die Summe stimmt.
            let minutes = |ticks: u64| ticks / SimTime::TICKS_PER_MINUTE;
            self.today.shift_minutes += minutes(worked) - minutes(before);
        }
        self.shift = now;
    }

    fn count_food_bank(&mut self, sim: &SimWorld, found: &mut Vec<Violation>) {
        let chores = sim.world().resource::<HouseholdChores>();
        let all = sim
            .player_household()
            .and_then(|hh| chores.counters.food_bank_portions.get(&hh).copied());
        let new = all.unwrap_or(self.food_bank) - self.food_bank;
        self.food_bank += new;
        self.today.food_bank_portions += new;
        if new > 0 && self.rules.work.is_some() {
            let message = format!("{new} Portionen von der Tafel");
            found.push(violation(sim.now(), WORKS, message));
        }
    }

    /// Schließt den Spieltag ab, der gerade endet.
    pub(crate) fn day_end(&mut self, sim: &SimWorld, found: &mut Vec<Violation>) -> PlayerMetrics {
        let now = sim.now();
        let contract = sim
            .player_household()
            .and_then(|household| sim.contracts().of_tenant(household));
        if contract.is_none() && !self.homeless && !self.rules.survives.is_empty() {
            found.push(violation(now, SURVIVES, "hat keine Wohnung mehr".into()));
        }
        self.homeless = contract.is_none();
        if let Some(contract) = contract {
            let stats = contract.stats;
            let short = stats.late > self.rent.late;
            // Ein Rückstand einmal, eine zu knapp gezahlte Miete jedes Mal.
            let owes = contract.arrears.is_positive();
            if self.rules.min_payments.is_some() && (short || owes && !self.in_arrears) {
                let message = format!("{} Rückstand", contract.arrears);
                found.push(violation(now, RENT, message));
            }
            self.in_arrears = owes;
            self.rent = stats;
        }

        let mut m = std::mem::take(&mut self.today);
        m.unread = sim.player_unread() as u64;
        m.funds = sim.player_funds();
        m.homeless = sim.player_homeless();
        m.house = sim.player_house().map(|house| {
            let tenants = sim.player_tenants();
            let flats = sim.player_flats();
            let count = |pick: fn(&&FlatView) -> bool| flats.iter().filter(pick).count() as u64;
            HouseMetrics {
                owed: house.owed(),
                open: house.open(),
                tenants: tenants.len() as u64,
                rent_arrears: tenants.iter().map(|c| c.arrears).sum(),
                vacant: count(|f| f.contract.is_none()),
                listed: count(|f| f.listing.is_some()),
                applicants: sim.player_applicants().len() as u64,
            }
        });
        let from = self.next_message;
        for message in sim.player_messages().filter(|m| m.id >= from) {
            *m.messages.entry(key(&message.kind)).or_default() += 1;
            self.next_message = message.id + 1;
        }
        m
    }

    /// Am Laufende: Kam genug zusammen?
    pub(crate) fn finish(&self, end: SimTime, found: &mut Vec<Violation>) {
        if let Some(least) = self.rules.min_payments
            && self.rent.on_time < least
        {
            let paid = self.rent.on_time;
            let message = format!("{paid} Mieten pünktlich gezahlt, verlangt {least}");
            found.push(violation(end, RENT, message));
        }
        if let Some((least, _)) = self.rules.work
            && self.wages < least
        {
            let message = format!("{} Lohn, verlangt {least}", self.wages);
            found.push(violation(end, WORKS, message));
        }
    }
}

const SURVIVES: &Expectation = &Expectation::PlayerSurvives {
    needs: Vec::new(),
    below: 0.0,
    max_minutes: 0,
};
const RENT: &Expectation = &Expectation::PlayerRentOnTime { min_payments: 0 };
const WORKS: &Expectation = &Expectation::PlayerLivesOnWork {
    min_wage: Money::ZERO,
    max_bottle_deposit: Money::ZERO,
};

/// Ein Verstoß im Abschnitt, der mit `at` endet.
fn violation(at: SimTime, rule: &Expectation, message: String) -> Violation {
    Violation {
        day: SimTime::from_ticks(at.ticks().saturating_sub(1)).day() + 1,
        at,
        agent: Some("Spieler".into()),
        rule: rule.rule().into(),
        message,
    }
}

/// Was in `now` je Art gegenüber `before` dazukam.
fn added<'a>(
    before: &'a RecapSums,
    now: &'a RecapSums,
) -> impl Iterator<Item = (RecapKind, Money)> + 'a {
    let new = now.iter().map(|(kind, &sum)| {
        let old = before.get(kind).copied().unwrap_or_default();
        (*kind, sum - old)
    });
    new.filter(|&(_, sum)| sum != Money::ZERO)
}

/// Name der Buchungsart im Report.
fn kind_key(kind: RecapKind) -> &'static str {
    match kind {
        RecapKind::Wage => "lohn",
        RecapKind::Gig => "gelegenheitsjobs",
        RecapKind::Pension => "rente",
        RecapKind::SocialBenefit => "sozialleistung",
        RecapKind::HousingBenefit => "wohnkostenanteil",
        RecapKind::BottleDeposit => "pfand",
        RecapKind::RentDeposit => "kaution",
        RecapKind::Rent => "miete",
        RecapKind::RentArrears => "mietrueckstand",
        RecapKind::Purchase => "einkauf",
        RecapKind::Repair => "reparatur",
        RecapKind::MovingAway => "wegzug",
        RecapKind::Other => "sonstiges",
        RecapKind::StorageFee => "lagergebuehr",
        RecapKind::HousePurchase => "hauskauf",
        RecapKind::HouseRate => "hausrate",
        RecapKind::PropertyTax => "grundsteuer",
        RecapKind::Utilities => "nebenkosten",
    }
}

/// Name der Nachricht im Report.
fn key(kind: &MessageKind) -> &'static str {
    match kind {
        MessageKind::SocialBenefit { .. } => "sozialleistung",
        MessageKind::HouseTaxOpen { .. } => "grundsteuer_offen",
        MessageKind::BenefitCut { .. } => "sozialleistung_gekuerzt",
        MessageKind::Rent { .. } => "miete",
        MessageKind::Reminder { .. } => "mahnung",
        MessageKind::SecondReminder { .. } => "zweite_mahnung",
        MessageKind::Termination { .. } => "kuendigung",
        MessageKind::Eviction { .. } => "raeumung",
        MessageKind::Defect { .. } => "defekt",
        MessageKind::Repair { .. } => "reparatur",
        MessageKind::Hired { .. } => "zusage",
        MessageKind::Wage { .. } => "lohn",
        MessageKind::Warning { .. } => "verwarnung",
        MessageKind::Dismissal { .. } => "stelle_gekuendigt",
        MessageKind::GigCrates { .. } => "kistenjob",
        MessageKind::GigShift { .. } => "vertretung",
        MessageKind::GigRepair { .. } => "reparaturjob",
        MessageKind::Stored { .. } => "eingelagert",
        MessageKind::MovedIn { .. } => "eingezogen",
        MessageKind::Reinstated { .. } => "kuendigung_vom_tisch",
        MessageKind::HouseOffer { .. } => "hausangebot",
        MessageKind::HouseBought { .. } => "haus_gekauft",
        MessageKind::HouseRateOpen { .. } => "hausrate_offen",
        MessageKind::HouseLost { .. } => "haus_verloren",
        MessageKind::HousePaidOff { .. } => "haus_abbezahlt",
        MessageKind::HouseDefect { .. } => "haus_defekt",
        MessageKind::HouseRepaired { .. } => "haus_reparatur",
        MessageKind::Applications { .. } => "bewerber",
        MessageKind::TenantMovedIn { .. } => "mieter_eingezogen",
        MessageKind::TenantCancelled { .. } => "einzug_geplatzt",
        MessageKind::RentReduced { .. } => "mietminderung",
        MessageKind::RepairBill { .. } => "handwerkerrechnung",
        MessageKind::BillOverdue { .. } => "rechnung_ueberfaellig",
        MessageKind::TenantUnhappy { .. } => "mieter_unzufrieden",
        MessageKind::TenantLeaves { .. } => "mieter_gekuendigt",
        MessageKind::TenantMovedOut { .. } => "mieter_ausgezogen",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunConfig, run};
    use city_content::{ObjectOverride, PlayerStartDef, ScenarioDef};
    use city_sim::AccountId;
    use city_sim::economy::{BookingPurpose, Party};
    use std::path::Path;

    fn report(player: bool, days: u64) -> crate::Report {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let mut registry = Registry::load_dir(content).unwrap();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, days);
        scenario.player = player.then(PlayerStartDef::default);
        let broken = ObjectOverride {
            broken: Some(true),
            ..ObjectOverride::default()
        };
        scenario.objects.insert("a_flat_2_radiator".into(), broken);
        scenario.apply(&mut registry).unwrap();
        run(&RunConfig::from_scenario(&scenario), &registry).unwrap()
    }

    /// Jede Nachricht zählt an ihrem Tag: der Defekt vom Einzug am ersten, das Geld
    /// am ersten Zahltag. Ohne Spieler steht nichts im Report.
    #[test]
    fn postfach_im_report() {
        let with = report(true, 8);
        let csv = with.to_csv();
        let rows: Vec<&str> = csv.lines().filter(|l| l.contains(",post_")).collect();
        let mut want = vec!["1,post_neu,defekt,1".to_owned()];
        want.extend((1..=7).map(|day| format!("{day},post_ungelesen,,1")));
        want.push("8,post_neu,miete,1".to_owned());
        want.push("8,post_neu,sozialleistung,1".to_owned());
        want.push("8,post_ungelesen,,3".to_owned());
        assert_eq!(rows, want);
        let json = serde_json::to_value(&with).unwrap();
        assert_eq!(json["days"][7]["player"]["messages"]["miete"], 1);
        assert_eq!(json["days"][7]["player"]["unread"], 3);

        let without = report(false, 1);
        assert!(!without.to_csv().contains("post_"));
        let json = serde_json::to_value(&without).unwrap();
        assert_eq!(json["days"][0].get("player"), None);
    }

    fn content() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    /// Ein Lauf mit Spieler und den drei Erwartungen, dazu ein Eingriff je Messung.
    fn lived(
        days: u64,
        player: PlayerStartDef,
        expectations: Vec<Expectation>,
        mut registry: Registry,
        hook: impl FnMut(&mut SimWorld),
    ) -> crate::Report {
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, days);
        scenario.player = Some(player);
        scenario.expectations = expectations;
        scenario.apply(&mut registry).unwrap();
        let config = RunConfig::from_scenario(&scenario);
        crate::run_with_hook(&config, &registry, hook).unwrap()
    }

    fn found(report: &crate::Report) -> Vec<(u64, &str)> {
        let found = report.violations.iter();
        found.map(|v| (v.day, v.message.as_str())).collect()
    }

    fn survives(max_minutes: u32) -> Vec<Expectation> {
        let needs = vec!["hunger".into(), "thirst".into()];
        let below = 10.0;
        vec![Expectation::PlayerSurvives {
            needs,
            below,
            max_minutes,
        }]
    }

    /// Genau so lange wie erlaubt unter der Schwelle ist in Ordnung, eine Messung (10 min)
    /// länger nicht. Gemeldet wird jede Strähne einmal, und nach einer Pause zählt es neu.
    #[test]
    fn unter_der_schwelle_bis_zur_frist() {
        for (minutes, expected) in [(60, 0), (70, 1), (600, 1)] {
            let (from, to) = (SimTime::at(0, 6, 0), SimTime::at(0, 6, 0) + minutes * 120);
            let hold = |sim: &mut SimWorld| {
                let id = sim.player().unwrap();
                // Ein Bedürfnis fällt von allein: Außerhalb wird es gefüllt.
                let value = if sim.now() > from && sim.now() <= to {
                    9.5
                } else {
                    90.0
                };
                assert!(sim.set_need_for_test(id, "hunger", value));
                assert!(sim.set_need_for_test(id, "thirst", 90.0));
            };
            let report = lived(1, PlayerStartDef::default(), survives(60), content(), hold);
            let want = vec![(1, "hunger seit mehr als 60 min unter 10"); expected];
            assert_eq!(found(&report), want, "{minutes} min");
            // Darunter ist es auch kritisch.
            let hours = &report.days[0].player.as_ref().unwrap().critical_hours;
            assert!((hours["hunger"] - minutes as f64 / 60.0).abs() < 1e-9);
        }
        // Zweimal 40 min mit einer Pause dazwischen sind keine 80.
        let twice = |sim: &mut SimWorld| {
            let id = sim.player().unwrap();
            let low = [6, 7].into_iter().any(|hour| {
                let from = SimTime::at(0, hour, 0);
                sim.now() > from && sim.now() <= from + 40 * SimTime::TICKS_PER_MINUTE
            });
            assert!(sim.set_need_for_test(id, "hunger", if low { 9.5 } else { 90.0 }));
            assert!(sim.set_need_for_test(id, "thirst", 90.0));
        };
        let report = lived(1, PlayerStartDef::default(), survives(60), content(), twice);
        assert_eq!(found(&report), []);
    }

    /// Endet zwischen zwei Messungen ein Zeitraum des Rückblicks, zählt auch, was davor noch
    /// gebucht wurde.
    #[test]
    fn zeitraum_endet_zwischen_zwei_messungen() {
        let mut registry = content();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 5);
        scenario.player = Some(PlayerStartDef {
            autopilot: true,
            ..PlayerStartDef::default()
        });
        scenario.apply(&mut registry).unwrap();
        let config = RunConfig::from_scenario(&scenario);
        let mut sim = crate::build_world(&config, &registry).unwrap().0;
        let mut log = PlayerLog::new(&registry, &[]);
        log.sample(&sim, 0, &mut Vec::new());
        let (start, mut ended) = (sim.player_funds().unwrap(), 0);
        // Gemessen wird erst, wenn wieder einer zu Ende ist.
        while sim.now() < SimTime::at(5, 0, 0) {
            let since = sim.player_recap().unwrap().open.since;
            sim.run_until(sim.now() + 10 * SimTime::TICKS_PER_MINUTE, true);
            if sim.player_recap().unwrap().open.since == since {
                continue;
            }
            ended += 1;
            log.sample(&sim, 10, &mut Vec::new());
            let sum = |sums: &BTreeMap<_, Money>| sums.values().copied().sum::<Money>();
            let funds = start + sum(&log.today.income) - sum(&log.today.expenses);
            assert_eq!(sim.player_funds(), Some(funds), "{}", sim.now());
        }
        assert!(ended >= 3, "{ended}");
    }

    /// Wer am Tagesende ohne Wohnung ist, hat nicht überlebt. Mit 50 € und der Kaution reicht es
    /// in den drei Tagen danach nicht für eine neue; gemeldet wird es einmal.
    #[test]
    fn ohne_wohnung() {
        let mut ended = false;
        let evict = |sim: &mut SimWorld| {
            if !std::mem::replace(&mut ended, true) {
                let household = sim.player_household().unwrap();
                let contract = sim.contracts().of_tenant(household).unwrap().id;
                assert!(sim.force_eviction_for_test(contract, SimTime::at(1, 8, 0)));
            }
        };
        let start = PlayerStartDef {
            autopilot: true,
            balance: Some(Money(5_000)),
            // Nötig sind 337,25 €, mit Kaution und Jobs hat er 333,20 €. Schon 9 € Pfand brächten
            // ihn am vierten Tag zurück (Notiz 0081).
            no_foraging: true,
            ..PlayerStartDef::default()
        };
        let report = lived(4, start, survives(120), content(), evict);
        assert_eq!(found(&report), [(2, "hat keine Wohnung mehr")]);
        let days = report.days.iter().map(|d| d.player.as_ref().unwrap());
        let days: Vec<_> = days.map(|m| (m.homeless, m.funds.is_some())).collect();
        assert_eq!(
            days,
            [(false, true), (true, true), (true, true), (true, true)]
        );
        assert!(report.to_csv().contains(",spieler_ohne_wohnung,,1"));
    }

    /// Reicht das Geld nicht, meldet es die Regel am Zahltag und am Ende des Laufs. Ein Lauf
    /// ohne Zahltag erfüllt sie nicht.
    #[test]
    fn miete_nicht_voll() {
        let rent = || vec![Expectation::PlayerRentOnTime { min_payments: 1 }];
        let poor = PlayerStartDef {
            balance: Some(Money::ZERO),
            ..PlayerStartDef::default()
        };
        let missing = "0 Mieten pünktlich gezahlt, verlangt 1";
        let report = lived(9, poor, rent(), content(), |_| {});
        let arrears = (8, "124,25 € Rückstand");
        assert_eq!(found(&report), [arrears, (9, missing)]);
        // Eine zweite zu knapp gezahlte Miete steht wieder da.
        let poor = PlayerStartDef {
            balance: Some(Money::ZERO),
            ..PlayerStartDef::default()
        };
        let report = lived(15, poor, rent(), content(), |_| {});
        let days: Vec<u64> = report.violations.iter().map(|v| v.day).collect();
        assert_eq!(days, [8, 15, 15], "{:?}", report.violations);
        let report = lived(1, PlayerStartDef::default(), rent(), content(), |_| {});
        assert_eq!(found(&report), [(1, missing)]);
        let report = lived(8, PlayerStartDef::default(), rent(), content(), |_| {});
        assert_eq!(found(&report), []);
    }

    /// Nur Lohn und Gelegenheitsjobs zählen als Einnahme, Pfand bis zur Grenze. Den Lohn der
    /// Stelle ersetzen die Jobs nicht.
    #[test]
    fn nur_lohn() {
        let registry = content();
        let rule = Expectation::PlayerLivesOnWork {
            min_wage: Money(500),
            max_bottle_deposit: Money(50),
        };
        let at = SimTime::at(3, 12, 0);
        for kind in [
            RecapKind::Pension,
            RecapKind::SocialBenefit,
            RecapKind::HousingBenefit,
            RecapKind::RentDeposit,
            RecapKind::Other,
        ] {
            let mut log = PlayerLog::new(&registry, std::slice::from_ref(&rule));
            let mut found = Vec::new();
            log.check_income(at, kind, Money(1), &mut found);
            assert_eq!(found.len(), 1, "{kind:?}");
            assert_eq!(found[0].rule, rule.rule());
        }
        let mut log = PlayerLog::new(&registry, std::slice::from_ref(&rule));
        let mut found = Vec::new();
        log.check_income(at, RecapKind::Wage, Money(499), &mut found);
        log.check_income(at, RecapKind::Gig, Money(2_000), &mut found);
        log.check_income(at, RecapKind::BottleDeposit, Money(50), &mut found);
        assert!(found.is_empty());
        log.finish(at, &mut found);
        assert_eq!(found.pop().unwrap().message, "4,99 € Lohn, verlangt 5,00 €");
        log.check_income(at, RecapKind::Wage, Money(1), &mut found);
        log.finish(at, &mut found);
        assert!(found.is_empty());
        log.check_income(at, RecapKind::BottleDeposit, Money(1), &mut found);
        assert_eq!(found.len(), 1);
    }

    /// Ohne Geld und ohne Stelle holt er im Autopilot bei der Tafel; das zählt der Report,
    /// und die Regel meldet es.
    #[test]
    fn tafel() {
        let mut registry = content();
        for business in registry.businesses.values_mut() {
            business.openings.clear();
        }
        let poor = PlayerStartDef {
            balance: Some(Money::ZERO),
            pantry: Some(0),
            autopilot: true,
            ..PlayerStartDef::default()
        };
        let rule = Expectation::PlayerLivesOnWork {
            min_wage: Money(1),
            max_bottle_deposit: Money::ZERO,
        };
        let report = lived(5, poor, vec![rule], registry, |_| {});
        let players = report.days.iter().map(|d| d.player.as_ref().unwrap());
        let portions: u64 = players.map(|m| m.food_bank_portions).sum();
        assert!(portions > 0);
        let told = found(&report);
        let told = told.iter().filter(|(_, m)| m.ends_with("von der Tafel"));
        assert!(told.count() > 0);
        assert!(report.to_csv().contains(",spieler_tafel,,"));
    }

    /// Die Tagessummen treffen jede Buchung seiner Kasse, auch über das Ende eines Zeitraums im
    /// Rückblick hinweg. Report und CSV nennen dieselben Zahlen.
    #[test]
    fn geld_und_schichten_im_report() {
        let start = PlayerStartDef {
            autopilot: true,
            job: Some("bakery".into()),
            ..PlayerStartDef::default()
        };
        let mut booked = BTreeMap::<u64, (Money, Money)>::new();
        let mut seen = SimTime::ZERO;
        let mut wages = 0;
        let report = lived(8, start, Vec::new(), content(), |sim| {
            let own = AccountId::Household(sim.player_household().unwrap());
            let own = Party::Account(own);
            for b in sim.bookings().iter().filter(|b| b.at >= seen) {
                let day = booked.entry(b.at.day()).or_default();
                if b.to == own {
                    day.0 += b.amount;
                    wages += usize::from(matches!(b.purpose, BookingPurpose::Wage(_)));
                } else if b.from == own {
                    day.1 += b.amount;
                }
            }
            seen = sim.now();
        });
        assert_eq!(wages, 1);
        let sum = |sums: &BTreeMap<_, Money>| sums.values().copied().sum::<Money>();
        let players = report.days.iter().map(|d| d.player.as_ref().unwrap());
        for (day, m) in (0..).zip(players) {
            let want = booked.get(&day).copied().unwrap_or_default();
            assert_eq!((sum(&m.income), sum(&m.expenses)), want, "Tag {}", day + 1);
            // Montag bis Freitag, ganze Schichten.
            let works = u64::from(!(5..7).contains(&(day % 7)));
            assert_eq!((m.shifts, m.shift_minutes), (works, works * 360), "{day}");
        }
        let csv = report.to_csv();
        for row in [
            "8,spieler_einnahmen,lohn,26500",
            "8,spieler_ausgaben,miete,12425",
            "2,spieler_schichten,,1",
            "2,spieler_schicht_minuten,,360",
        ] {
            assert!(csv.lines().any(|line| line == row), "{row}");
        }
    }
}
