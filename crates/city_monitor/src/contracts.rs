//! Ansicht Mietverträge: laufende und beendete Verträge mit Miete, Minderung,
//! Rückstand, Mahnstufe, Kündigung und Auszug.
//!
//! Die Zeilen zeigen den Stand von jetzt; den Verlauf zeigt die Ereigniskette
//! der Einheit ([`crate::buildings::chain_rows`]). [`contract_row`], die Texte
//! und die Sortierung rechnen ohne Welt.

use crate::buildings::ChainKind;
use crate::history::History;
use crate::views::{day_clock, known_name};
use city_content::Registry;
use city_core::{AgentId, ContractId, HouseholdId, Money, SimTime};
use city_sim::maintenance::UnitKey;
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
    let mut buildings: BTreeMap<String, &str> = BTreeMap::new();
    for (district, def) in registry.districts() {
        for building in &def.buildings {
            for unit in &building.units {
                buildings.insert(format!("{district}/{}", unit.id), &building.name);
            }
        }
    }
    // Aus der Aufzeichnung: `Households` vergisst einen Haushalt mit dem Auszug.
    let mut tenants: BTreeMap<HouseholdId, Vec<(AgentId, String, bool)>> = BTreeMap::new();
    for (&id, agent) in &history.agents {
        if let Some(home) = &agent.home {
            let tenant = (id, known_name(sim, history, id), agent.left.is_none());
            tenants.entry(home.household).or_default().push(tenant);
        }
    }
    let satisfaction = &sim.satisfaction().0;
    let row = |contract: &Contract| {
        let context = ContractContext {
            building: buildings
                .get(&contract.unit.0)
                .map(|name| (*name).to_owned())
                .unwrap_or_default(),
            tenants: tenants.get(&contract.tenant).cloned().unwrap_or_default(),
            satisfaction_milli: satisfaction.get(&contract.id).map(|s| s.value_milli),
        };
        contract_row(contract, context)
    };
    let contracts = sim.contracts();
    arrange(
        contracts.active.values().map(row).collect(),
        contracts.ended.values().map(row).collect(),
    )
}
