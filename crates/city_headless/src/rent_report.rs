//! Miet-Kennzahlen (Issue #55): am Ende jedes Tages die gehashten Verträge
//! (`Contracts`), nie die Mietereignisse. Ströme sind Tagesdifferenzen der Summen
//! je Vertrag und der Zähler, Räumungen und Auflösungen zählen aus den beendeten
//! Verträgen.

use crate::context::RunContext;
use crate::satisfaction::{ReductionRates, check_rent_reduction};
use crate::{Violation, clock, payer_key};
use city_content::{Expectation, Occupancy, Registry, UnitKind};
use city_core::{Money, SimTime};
use city_sim::economy::CITY_OWNER;
use city_sim::maintenance::UnitKey;
use city_sim::{AccountId, BenefitStats, Contract, ContractStats, Contracts, EndCause, SimWorld};
use serde::Serialize;
use std::collections::BTreeMap;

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
    /// Je Eigentümer (`spieler` für sein gekauftes Haus): gezahlte Bruttomiete ohne verrechnete Kaution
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

impl RentMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert); je Eigentümer nur mit Werten.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, String)> {
        let cents = |amount: Money| amount.cents().to_string();
        let mut rows: Vec<(&'static str, &str, String)> = vec![
            ("miete_faellig", "", self.charges.to_string()),
            ("miete_puenktlich", "", self.on_time.to_string()),
            ("miete_verspaetet", "", self.late.to_string()),
            ("miete_gezahlt", "", cents(self.paid)),
        ];
        for (unit, &arrears) in &self.arrears {
            rows.push(("rueckstand", unit, cents(arrears)));
        }
        for (unit, stage) in &self.dunning {
            rows.push(("mahnstufe", unit, stage.to_string()));
        }
        rows.extend([
            ("mahnungen", "", self.reminders.to_string()),
            ("zweite_mahnungen", "", self.second_reminders.to_string()),
            ("kuendigungen", "", self.terminations.to_string()),
            ("raeumungen", "", self.evictions.to_string()),
            ("aufloesungen", "", self.dissolutions.to_string()),
            ("saeumnisgebuehren", "", cents(self.fees)),
            ("forderungsausfall", "", cents(self.written_off)),
        ]);
        for (metric, by_owner) in [
            ("miete_brutto", &self.gross_by_owner),
            ("nebenkosten", &self.utilities_by_owner),
        ] {
            let owners = by_owner.iter();
            rows.extend(owners.map(|(owner, &amount)| (metric, &**owner, cents(amount))));
        }
        let recipients = self.housing_recipients.to_string();
        rows.extend([
            ("leerstand", "", self.vacant.to_string()),
            ("kaution", "", cents(self.deposits)),
            ("wohnkostenanteil_bezieher", "", recipients),
        ]);
        rows
    }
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

/// Alle Verträge, laufende und beendete, je mit den Summen und dem Vermieter, die sie in
/// `before` hatten.
fn contracts_since<'a>(
    before: &'a Contracts,
    now: &'a Contracts,
) -> impl Iterator<Item = (&'a Contract, ContractStats, &'a AccountId)> {
    now.active.values().chain(now.ended.values()).map(|c| {
        let then = before.active.get(&c.id).or(before.ended.get(&c.id));
        let landlord = then.map_or(&c.landlord, |c| &c.landlord);
        (c, then.map(|c| c.stats).unwrap_or_default(), landlord)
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
    for (contract, then, landlord) in contracts_since(before, now) {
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
                // Mieten fließen um 08:00. Ein Haus wechselt den Eigentümer erst danach
                // (Notiz 0093), die des Tages gehören also noch dem vorigen.
                let owner = match landlord {
                    AccountId::Household(_) => "spieler".to_owned(),
                    landlord => payer_key(landlord),
                };
                *by_owner.entry(owner).or_default() += amount;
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
        .filter(|(c, ..)| !player.contains(&c.unit))
        .filter(|(c, then, _)| c.stats.late > then.late || c.arrears.is_positive());
    late.map(|(c, ..)| {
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

/// Misst die Mieten je Tag und prüft „Miete pünktlich“ und „Mietminderung“.
pub(crate) struct RentLog {
    on_time: bool,
    reductions: Vec<ReductionRates>,
    lettable: Vec<UnitKey>,
    player_units: Vec<UnitKey>,
    /// Verträge am Ende des Vortags.
    before: Contracts,
}

impl RentLog {
    pub(crate) fn new(ctx: &RunContext, sim: &SimWorld) -> Self {
        let expectations = &ctx.config.expectations;
        let reductions = expectations.iter().filter_map(|e| match *e {
            Expectation::RentReduction {
                heating_percent: heating,
                other_percent: other,
            } => Some(ReductionRates { heating, other }),
            _ => None,
        });
        Self {
            on_time: expectations.contains(&Expectation::RentOnTime),
            reductions: reductions.collect(),
            lettable: lettable_units(ctx.registry, &ctx.config.districts),
            player_units: player_units(ctx.registry, &ctx.config.districts),
            before: sim.contracts().clone(),
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet.
    pub(crate) fn day_end(
        &mut self,
        ctx: &RunContext,
        sim: &SimWorld,
        day: u64,
        violations: &mut Vec<Violation>,
    ) -> RentMetrics {
        let (now, contracts) = (sim.now(), sim.contracts());
        let metrics = rent_metrics(&self.before, sim, &self.lettable, day);
        if self.on_time {
            let player = &self.player_units;
            violations.extend(check_rent_on_time(&self.before, contracts, player, now));
        }
        for &rates in &self.reductions {
            violations.extend(check_rent_reduction(
                contracts,
                sim.defects(),
                ctx.registry,
                &ctx.object_keys,
                rates,
                now,
            ));
        }
        self.before = contracts.clone();
        metrics
    }
}
