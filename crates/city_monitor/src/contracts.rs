//! Ansicht Mietverträge: laufende und beendete Verträge mit Miete, Minderung,
//! Rückstand, Mahnstufe, Kündigung und Auszug. Dazu das Mietverhältnis einer
//! Einheit mit der Zufriedenheit und ihren Teilfaktoren ([`tenancy`]).
//!
//! Die Zeilen zeigen den Stand von jetzt; den Verlauf zeigt die Ereigniskette
//! der Einheit ([`crate::buildings::chain_rows`]). [`contract_row`], die Texte
//! und die Sortierung rechnen ohne Welt.

use crate::buildings::{ChainKind, UnitRef};
use crate::history::History;
use crate::views::{day_clock, known_name};
use city_content::{Registry, SatisfactionBalance};
use city_core::{AgentId, ContractId, HouseholdId, Money, SimTime};
use city_sim::maintenance::UnitKey;
use city_sim::satisfaction::{SatisfactionParts, SatisfactionRules, TenantSatisfaction};
use city_sim::{
    AccountId, Charge, Contract, ContractStatus, DunningStage, EndCause, RentEventKind, SimWorld,
};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Alle Verträge des Viertels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractsView {
    /// Wer auszieht zuerst, der früheste Termin oben; dann Mahnstufe,
    /// Rückstand, Wohnung.
    pub active: Vec<ContractRow>,
    /// Der zuletzt beendete zuerst.
    pub ended: Vec<ContractRow>,
    pub summary: ContractsSummary,
}

/// Summen über die laufenden Verträge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContractsSummary {
    pub active: usize,
    /// Davon gekündigt, gleich von wem.
    pub noticed: usize,
    /// Davon mit Rückstand.
    pub in_arrears: usize,
    pub arrears: Money,
    /// Beendete Verträge seit dem Start.
    pub ended: usize,
}

/// Ein Mietvertrag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractRow {
    pub id: ContractId,
    pub unit: UnitKey,
    /// Name des Gebäudes.
    pub building: String,
    /// Mieter mit Namen, auch nach dem Auszug; `false`: wohnt nicht mehr hier.
    pub tenants: Vec<(AgentId, String, bool)>,
    /// Schlüssel des Eigentümerkontos.
    pub landlord: String,
    /// Kaltmiete und Nebenkosten je Woche, wie vereinbart.
    pub cold: Money,
    pub utilities: Money,
    pub deposit: Money,
    /// Letzte Fälligkeit mit ihrer Minderung; `None` vor dem ersten Zahltag.
    pub last_charge: Option<Charge>,
    /// Offen; nach dem Ende der Rückstand vor der Verrechnung mit der Kaution.
    pub arrears: Money,
    pub overdue_since: Option<SimTime>,
    pub dunning: DunningStage,
    pub notice: Option<Notice>,
    pub end: Option<ContractEnd>,
    /// Zufriedenheit in Tausendsteln; `None` vor der ersten Bewertung und nach
    /// dem Ende.
    pub satisfaction_milli: Option<u32>,
}

/// Kündigung eines Vertrags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub by: NoticeBy,
    pub at: SimTime,
    pub moves_out_at: SimTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeBy {
    /// Wegen Rückstands; am Ende steht die Räumung.
    Landlord,
    /// Wegen Unzufriedenheit.
    Tenant,
}

/// Ende eines Vertrags und seine Abrechnung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContractEnd {
    pub at: SimTime,
    pub cause: EndCause,
    /// Aus der Kaution gedeckter Rückstand.
    pub from_deposit: Money,
    pub written_off: Money,
}

/// Mietverhältnis einer Einheit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tenancy {
    pub contract: ContractRow,
    pub satisfaction: SatisfactionState,
}

/// Was über die Zufriedenheit der Mieter bekannt ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SatisfactionState {
    /// Der Vertrag ist beendet.
    Ended,
    /// Vor der ersten Bewertung.
    Pending,
    /// Der Spieler: Über seine Zufriedenheit entscheidet er selbst.
    NotRated,
    Rated {
        /// In Tausendsteln eines Punkts.
        value_milli: u32,
        /// Bewertungen in Folge unter der Grenze zur Kündigung.
        low_days: u32,
        /// `None` nach der ersten Bewertung und nach dem Laden, jeweils bis zum
        /// nächsten Morgen.
        parts: Option<SatisfactionParts>,
    },
}

/// Ein Teilfaktor der letzten Bewertung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartRow {
    pub label: &'static str,
    pub value_milli: u32,
    pub weight: u32,
}

// ---------------------------------------------------------------------------
// Kern ohne Welt
// ---------------------------------------------------------------------------

/// Was eine Zeile zeigt und nicht im Vertrag steht.
#[derive(Clone, Debug, Default)]
pub struct ContractContext {
    pub building: String,
    pub tenants: Vec<(AgentId, String, bool)>,
    pub satisfaction_milli: Option<u32>,
}

/// Zeile zu einem Vertrag. Die Simulation setzt `arrears` beim Vertragsende
/// auf 0; der Rückstand davor steckt in der Abrechnung.
pub fn contract_row(contract: &Contract, context: ContractContext) -> ContractRow {
    let stats = &contract.stats;
    ContractRow {
        id: contract.id,
        unit: contract.unit.clone(),
        building: context.building,
        tenants: context.tenants,
        landlord: match &contract.landlord {
            AccountId::Owner(key) => key.clone(),
            other => other.to_string(),
        },
        cold: contract.cold_rent,
        utilities: contract.utilities,
        deposit: contract.deposit,
        last_charge: contract.last_charge,
        arrears: match contract.ended {
            Some(_) => stats.from_deposit + stats.written_off,
            None => contract.arrears,
        },
        overdue_since: contract.overdue_since,
        dunning: contract.dunning,
        notice: match contract.status {
            ContractStatus::Active => None,
            ContractStatus::Terminated { at, eviction_at } => Some(Notice {
                by: NoticeBy::Landlord,
                at,
                moves_out_at: eviction_at,
            }),
            ContractStatus::NoticeByTenant { at, moves_out_at } => Some(Notice {
                by: NoticeBy::Tenant,
                at,
                moves_out_at,
            }),
        },
        end: contract.ended.map(|(at, cause)| ContractEnd {
            at,
            cause,
            from_deposit: stats.from_deposit,
            written_off: stats.written_off,
        }),
        satisfaction_milli: context.satisfaction_milli,
    }
}

/// Sortiert die Zeilen und zählt sie zusammen.
pub fn arrange(mut active: Vec<ContractRow>, mut ended: Vec<ContractRow>) -> ContractsView {
    active.sort_by_cached_key(|row| {
        let moves_out = row.notice.map(|n| n.moves_out_at);
        (
            moves_out.is_none(),
            moves_out,
            Reverse(row.dunning),
            Reverse(row.arrears),
            row.unit.clone(),
        )
    });
    ended.sort_by_cached_key(|row| (Reverse(row.end.map(|e| e.at)), row.unit.clone()));
    let summary = ContractsSummary {
        active: active.len(),
        noticed: active.iter().filter(|r| r.notice.is_some()).count(),
        in_arrears: active.iter().filter(|r| r.arrears.is_positive()).count(),
        arrears: active.iter().map(|r| r.arrears).sum(),
        ended: ended.len(),
    };
    ContractsView {
        active,
        ended,
        summary,
    }
}

pub const fn dunning_label(stage: DunningStage) -> &'static str {
    match stage {
        DunningStage::None => "–",
        DunningStage::Reminder => "1. Mahnung",
        DunningStage::SecondReminder => "2. Mahnung",
        DunningStage::Terminated => "gekündigt",
    }
}

/// Wer wann gekündigt hat, z. B. „Vermieter, Tag 22 08:00“.
pub fn notice_text(notice: &Notice) -> String {
    let by = match notice.by {
        NoticeBy::Landlord => "Vermieter",
        NoticeBy::Tenant => "Mieter",
    };
    format!("{by}, {}", day_clock(notice.at))
}

/// Wie und wann die Mieter gehen müssen, z. B. „Räumung Tag 29 08:00“.
pub fn moves_out_text(notice: &Notice) -> String {
    let what = match notice.by {
        NoticeBy::Landlord => "Räumung",
        NoticeBy::Tenant => "Auszug",
    };
    format!("{what} {}", day_clock(notice.moves_out_at))
}

pub const fn end_label(cause: EndCause) -> &'static str {
    match cause {
        EndCause::Eviction => "geräumt",
        EndCause::Dissolved => "aufgelöst",
        EndCause::TenantNotice => "ausgezogen",
    }
}

/// Zufriedenheit in Punkten mit einer Nachkommastelle, abgeschnitten: Knapp
/// unter einer Schwelle steht nie die Schwelle.
pub fn satisfaction_text(milli: u32) -> String {
    format!("{},{}", milli / 1000, milli % 1000 / 100)
}

/// Zustand der Zufriedenheit. Ein beendeter Vertrag hat in der Simulation
/// keinen Eintrag mehr, ein neuer noch keinen und der des Spielers nie einen.
pub fn satisfaction_state(
    ended: bool,
    of_player: bool,
    rating: Option<&TenantSatisfaction>,
    parts: Option<SatisfactionParts>,
) -> SatisfactionState {
    match rating {
        _ if ended => SatisfactionState::Ended,
        None if of_player => SatisfactionState::NotRated,
        None => SatisfactionState::Pending,
        Some(rating) => SatisfactionState::Rated {
            value_milli: rating.value_milli,
            low_days: rating.low_days,
            parts,
        },
    }
}

/// Zeile anstelle eines Werts; `None`, wenn es einen gibt oder der Vertrag
/// beendet ist.
pub const fn satisfaction_note(state: &SatisfactionState) -> Option<&'static str> {
    match state {
        SatisfactionState::Pending => Some("Zufriedenheit: ab der ersten Bewertung am Morgen"),
        SatisfactionState::NotRated => Some("Zufriedenheit: wird beim Spieler nicht bewertet"),
        SatisfactionState::Ended | SatisfactionState::Rated { .. } => None,
    }
}

/// Wie nah die Mieter einer Kündigung sind, z. B. „3 von 7 Tagen unter 25“, und
/// danach „8 Tage unter 25, Kündigung nach 7“.
pub fn low_days_text(low_days: u32, rules: &SatisfactionBalance) -> String {
    let (after, below) = (rules.notice_after_days, rules.notice_below);
    if low_days > after {
        return format!("{low_days} Tage unter {below}, Kündigung nach {after}");
    }
    format!("{low_days} von {after} Tagen unter {below}")
}

/// Die drei Teilfaktoren mit ihrem Gewicht.
pub fn part_rows(parts: &SatisfactionParts, rules: &SatisfactionBalance) -> [PartRow; 3] {
    let row = |label, value_milli, weight| PartRow {
        label,
        value_milli,
        weight,
    };
    [
        row("Pflichtobjekte", parts.objects, rules.weight_objects),
        row("Temperatur", parts.temperature, rules.weight_temperature),
        row("Reaktionszeit", parts.reaction, rules.weight_reaction),
    ]
}

/// Steht das Ereignis in der Kette? Eine voll und ungemindert gezahlte Miete
/// nicht, sie wäre jede Woche dieselbe Zeile.
pub fn is_notable(kind: &RentEventKind) -> bool {
    match kind {
        RentEventKind::Charged { charge, paid, .. } => {
            *paid < charge.total() || charge.reduction.is_positive()
        }
        _ => true,
    }
}

/// Art und Text eines Miet-Ereignisses in der Ereigniskette.
pub fn rent_text(
    kind: &RentEventKind,
    agent_name: &dyn Fn(AgentId) -> String,
) -> (ChainKind, String) {
    match kind {
        RentEventKind::Charged {
            charge,
            paid,
            arrears,
        } => {
            let total = charge.total();
            let mut parts = Vec::new();
            if charge.reduction.is_positive() {
                parts.push(format!("Miete um {} gemindert", charge.reduction));
            }
            if *paid < total {
                parts.push(format!(
                    "Miete: {paid} von {total} gezahlt, Rückstand {arrears}"
                ));
            }
            (ChainKind::Rent, parts.join("; "))
        }
        RentEventKind::PaidLate { amount, arrears } => (
            ChainKind::Rent,
            format!("{amount} nachgezahlt, Rückstand {arrears}"),
        ),
        RentEventKind::UtilitiesUnpaid { amount } => (
            ChainKind::Rent,
            format!("Eigentümer kann die Nebenkosten nicht abführen ({amount})"),
        ),
        RentEventKind::Reminder { arrears } => (
            ChainKind::Dunning,
            format!("1. Mahnung, Rückstand {arrears}"),
        ),
        RentEventKind::SecondReminder { arrears, fee } => (
            ChainKind::Dunning,
            format!("2. Mahnung, Gebühr {fee}, Rückstand {arrears}"),
        ),
        RentEventKind::Settled => (ChainKind::Dunning, "Rückstand beglichen".into()),
        RentEventKind::Reinstated => (
            ChainKind::Dunning,
            "Rückstand beglichen, Kündigung vom Tisch".into(),
        ),
        RentEventKind::Terminated {
            arrears,
            eviction_at,
        } => (
            ChainKind::Notice,
            format!(
                "Kündigung durch den Vermieter, Rückstand {arrears}, Räumung {}",
                day_clock(*eviction_at)
            ),
        ),
        RentEventKind::NoticeByTenant {
            satisfaction_milli,
            moves_out_at,
        } => (
            ChainKind::Notice,
            format!(
                "Kündigung durch den Mieter (Zufriedenheit {}), Auszug {}",
                satisfaction_text(*satisfaction_milli),
                day_clock(*moves_out_at)
            ),
        ),
        RentEventKind::Ended {
            cause,
            members,
            from_deposit,
            refund,
            written_off,
            ..
        } => {
            let mut text = end_label(*cause).to_owned();
            if !members.is_empty() {
                let names: Vec<_> = members.iter().map(|&id| agent_name(id)).collect();
                text = format!("{text}: {}", names.join(", "));
            }
            for (amount, what) in [
                (from_deposit, "aus der Kaution"),
                (written_off, "abgeschrieben"),
                (refund, "Kaution zurück"),
            ] {
                if amount.is_positive() {
                    text = format!("{text}; {amount} {what}");
                }
            }
            (ChainKind::MoveOut, text)
        }
    }
}

// ---------------------------------------------------------------------------
// Aus der Welt
// ---------------------------------------------------------------------------

/// Alle Verträge mit ihrem Stand von jetzt. Liest nur.
pub fn contracts_view(sim: &SimWorld, registry: &Registry, history: &History) -> ContractsView {
    let buildings = building_names(registry);
    let tenants = tenants_by_household(sim, history, None);
    let row =
        |contract: &Contract| contract_row(contract, context(sim, contract, &buildings, &tenants));
    let contracts = sim.contracts();
    arrange(
        contracts.active.values().map(row).collect(),
        contracts.ended.values().map(row).collect(),
    )
}

/// Mietverhältnis einer Einheit: der laufende Vertrag, sonst der zuletzt
/// beendete. `None` ohne Vertrag: leere Wohnung, Betrieb, Gebäude der Stadt,
/// Wohnung des Spielers.
pub fn tenancy(
    sim: &SimWorld,
    registry: &Registry,
    history: &History,
    unit: &UnitRef,
) -> Option<Tenancy> {
    let UnitRef::Unit(unit) = unit else {
        return None;
    };
    let contracts = sim.contracts();
    let running = contracts.active.values().find(|c| c.unit == *unit);
    let contract = running.or_else(|| {
        let ended = contracts.ended.values().filter(|c| c.unit == *unit);
        ended.max_by_key(|c| c.ended.map(|(at, _)| at))
    })?;
    let buildings = building_names(registry);
    let tenants = tenants_by_household(sim, history, Some(contract.tenant));
    let satisfaction = satisfaction_state(
        contract.ended.is_some(),
        sim.player_household() == Some(contract.tenant),
        sim.satisfaction().0.get(&contract.id),
        sim.satisfaction_details().0.get(&contract.id).copied(),
    );
    Some(Tenancy {
        contract: contract_row(contract, context(sim, contract, &buildings, &tenants)),
        satisfaction,
    })
}

/// Regeln der Zufriedenheit, für Grenzen und Gewichte in der Anzeige.
pub fn satisfaction_rules(sim: &SimWorld) -> SatisfactionBalance {
    sim.world().resource::<SatisfactionRules>().balance
}

type Tenants = BTreeMap<HouseholdId, Vec<(AgentId, String, bool)>>;

fn context(
    sim: &SimWorld,
    contract: &Contract,
    buildings: &BTreeMap<String, &str>,
    tenants: &Tenants,
) -> ContractContext {
    let building = buildings.get(&contract.unit.0);
    let rating = sim.satisfaction().0.get(&contract.id);
    ContractContext {
        building: building.map_or_else(String::new, |name| (*name).to_owned()),
        tenants: tenants.get(&contract.tenant).cloned().unwrap_or_default(),
        satisfaction_milli: rating.map(|s| s.value_milli),
    }
}

/// Name des Gebäudes je Einheit.
fn building_names(registry: &Registry) -> BTreeMap<String, &str> {
    let mut buildings: BTreeMap<String, &str> = BTreeMap::new();
    for (district, def) in registry.districts() {
        for building in &def.buildings {
            for unit in &building.units {
                buildings.insert(format!("{district}/{}", unit.id), &building.name);
            }
        }
    }
    buildings
}

/// Bewohner je Haushalt, auch weggezogene, oder nur die von `only`. Aus der
/// Aufzeichnung: `Households` vergisst einen Haushalt mit dem Auszug.
fn tenants_by_household(sim: &SimWorld, history: &History, only: Option<HouseholdId>) -> Tenants {
    let mut tenants = Tenants::new();
    for (&id, agent) in &history.agents {
        if let Some(home) = &agent.home
            && only.is_none_or(|household| household == home.household)
        {
            let tenant = (id, known_name(sim, history, id), agent.left.is_none());
            tenants.entry(home.household).or_default().push(tenant);
        }
    }
    tenants
}
