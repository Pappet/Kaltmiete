//! Postfach des Spielers: was ihm passiert ist, zum Nachlesen.
//!
//! Eine Nachricht entsteht dort, wo das Ereignis passiert, und nur, wenn es den
//! Spieler betrifft. Die Zeitleisten (`RentEvents`, `MaintenanceEvents`) taugen
//! dafür nicht: Sie verdrängen und stehen nicht im Speicherstand.
//!
//! Das Postfach hängt nicht an der Entity des Spielers und bleibt nach einer
//! Räumung lesbar. Ohne Spieler bleibt es leer und ändert keinen Hash.

use super::estate::{bills, repair};
use super::{Player, household_of_player, lives_at, tenants};
use crate::craft::JobId;
use crate::determinism::StateHasher;
use crate::economy::AccountId;
use crate::maintenance::{Defect, DefectId, Defects, hash_time};
use crate::rent::{Contracts, EndCause, RentEventKind, RentRules};
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{AgentId, ContractId, HouseholdId, Money, ObjectId, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Nachrichten nach `id` aufsteigend, höchstens [`MailboxRules::limit`].
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mailbox {
    pub(crate) messages: VecDeque<Message>,
    /// `id` der nächsten Nachricht; 0 heißt, es gab noch keine.
    pub(crate) next_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    /// Fortlaufend ab 0, nie neu vergeben.
    pub id: u64,
    pub at: SimTime,
    pub kind: MessageKind,
    pub read: bool,
}

/// Worum es geht. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageKind {
    /// Sozialleistung in der Kasse (0).
    SocialBenefit { amount: Money },
    /// Wochenmiete fällig, davon `paid` gezahlt (1). `arrears` ist hier und bei den
    /// folgenden der ganze Rückstand danach.
    Rent {
        contract: ContractId,
        charged: Money,
        paid: Money,
        arrears: Money,
    },
    /// Erste Mahnung (2). Bleibt etwas offen, kommt um `next` die zweite.
    Reminder {
        contract: ContractId,
        arrears: Money,
        /// Fehlt in Ständen vor Issue #171.
        #[serde(default)]
        next: Option<SimTime>,
    },
    /// Zweite Mahnung mit Säumnisgebühr (3). Bleibt etwas offen, kommt um `next` die
    /// Kündigung.
    SecondReminder {
        contract: ContractId,
        arrears: Money,
        fee: Money,
        #[serde(default)]
        next: Option<SimTime>,
    },
    /// Kündigung durch den Vermieter (4).
    Termination {
        contract: ContractId,
        arrears: Money,
        eviction_at: SimTime,
    },
    /// Räumung (5): Rückstand vor der Verrechnung und erstattete Kaution.
    Eviction {
        contract: ContractId,
        arrears: Money,
        refund: Money,
    },
    /// In seiner Wohnung ist etwas kaputt (6). Der Objekttyp steht dabei, weil
    /// behobene Defekte nach einer Weile verfallen.
    Defect {
        defect: DefectId,
        object: ObjectId,
        type_id: String,
    },
    /// Es ist repariert (7).
    Repair {
        defect: DefectId,
        object: ObjectId,
        type_id: String,
    },
    /// Zusage einer Stelle (8): Um `first` beginnt die erste Schicht.
    Hired { business: AccountId, first: SimTime },
    /// Lohn in der Kasse (9).
    Wage { business: AccountId, amount: Money },
    /// Verwarnung nach einer Fehlschicht (10): die wievielte, und bei welcher der Betrieb
    /// kündigt.
    Warning {
        business: AccountId,
        count: u8,
        limit: u8,
    },
    /// Der Betrieb hat gekündigt (11) und nimmt vor `rehire_at` keine Bewerbung an.
    Dismissal {
        business: AccountId,
        rehire_at: SimTime,
    },
    /// Kistenjob angenommen (12): `count` Kisten fehlen noch im Lager am Ort `shop`. Diese
    /// und die nächste Nachricht verschwinden mit dem Ende des Jobs.
    GigCrates {
        shop: PlaceId,
        count: u32,
        until: SimTime,
    },
    /// Kleine Reparatur angenommen (13): das Objekt vom Typ `type_id` am Ort `place`.
    GigRepair {
        place: PlaceId,
        type_id: String,
        until: SimTime,
    },
    /// Nach der Räumung (14): `count` Stück aus seiner Wohnung lagern im Karton im
    /// Gemeindezentrum, Abholung gegen `fee`.
    Stored { count: u32, fee: Money },
    /// Neuer Mietvertrag (15) mit gezahlter Kaution und erster Wochenmiete.
    MovedIn {
        contract: ContractId,
        deposit: Money,
        rent: Money,
    },
    /// Alles bezahlt, die Kündigung ist vom Tisch (16).
    Reinstated { contract: ContractId },
    /// Vertretung im Laden `shop` angenommen (17). Verschwindet mit dem Ende der Schicht.
    GigShift {
        shop: PlaceId,
        start: SimTime,
        end: SimTime,
    },
    /// Der Makler bietet ihm das Haus `building` (`<viertel>/<gebäude>`) an (18): beim Kauf
    /// `due_now`, der Rest in Wochenraten. `weekly_rent` zahlen die Mieter darin brutto.
    HouseOffer {
        building: String,
        price: Money,
        due_now: Money,
        weekly_rate: Money,
        weekly_rent: Money,
    },
    /// Es gehört ihm (19). `debt` ist noch in Raten zu zahlen.
    HouseBought {
        building: String,
        debt: Money,
        weekly_rate: Money,
        weekly_tax: Money,
    },
    /// Rate oder Grundsteuer nicht voll gezahlt (20). Ist um `back_at` noch etwas offen, geht
    /// das Haus zurück.
    HouseRateOpen {
        building: String,
        open: Money,
        back_at: SimTime,
    },
    /// Das Haus ging an den Verkäufer zurück (21).
    HouseLost { building: String },
    /// Die letzte Rate ist gezahlt (22).
    HousePaidOff { building: String },
    /// Im Haus, das ihm gehört, ist am Ort `place` etwas kaputt (23), gemeldet vom Mieter. Was
    /// geschieht, entscheidet er (`Intent::DecideRepair`).
    HouseDefect {
        defect: DefectId,
        object: ObjectId,
        type_id: String,
        place: PlaceId,
    },
    /// Es ist repariert, aber nicht von ihm (24).
    HouseRepaired {
        defect: DefectId,
        object: ObjectId,
        type_id: String,
        place: PlaceId,
    },
    /// Auf sein Inserat für die Wohnung `unit` (`<viertel>/<wohnung>`) haben sich `count`
    /// Haushalte gemeldet (30, Notiz 0098).
    Applications { unit: String, count: u32 },
    /// Der neue Mieter ist eingezogen und hat Kaution und erste Woche gezahlt (31).
    TenantMovedIn {
        contract: ContractId,
        unit: String,
        /// Familienname.
        tenant: String,
        deposit: Money,
        rent: Money,
    },
    /// Der Einzug ist geplatzt, die Wohnung bleibt inseriert (32).
    TenantCancelled { unit: String, tenant: String },
    /// Der Handwerker ist fertig und schreibt ihm eine Rechnung (29, Notiz 0097): `amount`, zu
    /// zahlen bis `due`.
    RepairBill {
        job: JobId,
        type_id: String,
        place: PlaceId,
        amount: Money,
        due: SimTime,
    },
    /// Die Frist ist um, `open` nicht gezahlt (42), darin die Mahngebühr `fee`. Der Handwerker kommt erst wieder, wenn alles
    /// bezahlt ist.
    BillOverdue {
        job: JobId,
        type_id: String,
        place: PlaceId,
        open: Money,
        fee: Money,
    },
    /// Der Mieter der Wohnung `unit` in seinem Haus zahlt wegen des Mangels an einem Objekt vom Typ
    /// `type_id` weniger (25, Notiz 0100), diese Woche um `amount`. Je Mangel ein Brief.
    RentReduced {
        contract: ContractId,
        unit: String,
        defect: DefectId,
        type_id: String,
        amount: Money,
    },
    /// Sein Mieter ist unzufrieden (26). Ändert sich nichts, kündigt er um `notice_at`.
    TenantUnhappy {
        contract: ContractId,
        unit: String,
        notice_at: SimTime,
    },
    /// Der Vertrag ist gekündigt (27), vom Mieter oder wegen Rückstands (`cause`). Um
    /// `moves_out_at` zieht der Mieter aus.
    TenantLeaves {
        contract: ContractId,
        unit: String,
        moves_out_at: SimTime,
        cause: EndCause,
    },
    /// Der Mieter ist ausgezogen, die Wohnung leer (28). Aus der Kaution kamen `from_deposit`
    /// an den Spieler und `refund` an den Mieter; `written_off` bleibt unbezahlt.
    TenantMovedOut {
        contract: ContractId,
        unit: String,
        cause: EndCause,
        from_deposit: Money,
        refund: Money,
        written_off: Money,
    },
    /// Sozialleistung wie in (0), aber kleiner oder 0, weil ihm seit dem letzten Zahltag
    /// `from_house` von den Mieten blieb (40, Notiz 0099).
    BenefitCut { amount: Money, from_house: Money },
    /// Grundsteuer für sein abbezahltes Haus nicht voll gezahlt (41): `open` ist der ganze
    /// Rückstand. Verlieren kann er es nicht mehr.
    HouseTaxOpen { building: String, open: Money },
}

/// Obergrenze aus `balance.ron`, nicht im Hash.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailboxRules {
    pub limit: usize,
}

impl MailboxRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self {
            limit: registry.balance.player.mailbox_limit as usize,
        }
    }
}

impl Mailbox {
    /// Legt eine Nachricht ab. Über der Obergrenze fällt die älteste gelesene weg,
    /// ohne gelesene die älteste; die neue bleibt immer.
    fn push(&mut self, at: SimTime, kind: MessageKind, limit: usize) {
        // Nach dem Laden kann die Grenze kleiner sein als das Postfach.
        while !self.messages.is_empty() && self.messages.len() >= limit {
            let oldest_read = self.messages.iter().position(|m| m.read);
            self.messages.remove(oldest_read.unwrap_or(0));
        }
        self.messages.push_back(Message {
            id: self.next_id,
            at,
            kind,
            read: false,
        });
        self.next_id += 1;
    }

    /// Markiert alle Nachrichten bis einschließlich `up_to` als gelesen.
    pub(crate) fn mark_read(&mut self, up_to: u64) {
        for message in self.messages.iter_mut().filter(|m| m.id <= up_to) {
            message.read = true;
        }
    }

    /// Entfernt die Post zu Gelegenheitsjobs. Es gibt sie nur, solange der Job läuft.
    pub(crate) fn forget_gigs(&mut self) {
        self.messages.retain(|m| {
            !matches!(
                m.kind,
                MessageKind::GigCrates { .. }
                    | MessageKind::GigRepair { .. }
                    | MessageKind::GigShift { .. }
            )
        });
    }

    /// Schreibt die Zahl der fehlenden Kisten in der Post fort.
    pub(crate) fn set_gig_crates(&mut self, left: u32) {
        for message in &mut self.messages {
            if let MessageKind::GigCrates { count, .. } = &mut message.kind {
                *count = left;
            }
        }
    }

    /// Entfernt, was mit dem Verlust des Hauses droht: Es ist abbezahlt.
    pub(crate) fn forget_house_threats(&mut self) {
        let threat = |kind: &MessageKind| matches!(kind, MessageKind::HouseRateOpen { .. });
        self.messages.retain(|m| !threat(&m.kind));
    }

    /// Entfernt die Nachrichten zu Objekten, für die `lost` gilt.
    pub(crate) fn forget_objects(&mut self, lost: impl Fn(ObjectId) -> bool) {
        self.messages.retain(|m| match &m.kind {
            MessageKind::Defect { object, .. }
            | MessageKind::Repair { object, .. }
            | MessageKind::HouseDefect { object, .. }
            | MessageKind::HouseRepaired { object, .. } => !lost(*object),
            MessageKind::SocialBenefit { .. }
            | MessageKind::BenefitCut { .. }
            | MessageKind::HouseTaxOpen { .. }
            | MessageKind::Rent { .. }
            | MessageKind::Reminder { .. }
            | MessageKind::SecondReminder { .. }
            | MessageKind::Termination { .. }
            | MessageKind::Eviction { .. }
            | MessageKind::Hired { .. }
            | MessageKind::Wage { .. }
            | MessageKind::Warning { .. }
            | MessageKind::Dismissal { .. }
            | MessageKind::GigCrates { .. }
            | MessageKind::GigRepair { .. }
            | MessageKind::GigShift { .. }
            | MessageKind::Stored { .. }
            | MessageKind::MovedIn { .. }
            | MessageKind::Reinstated { .. }
            | MessageKind::HouseOffer { .. }
            | MessageKind::HouseBought { .. }
            | MessageKind::HouseRateOpen { .. }
            | MessageKind::HouseLost { .. }
            | MessageKind::HousePaidOff { .. }
            | MessageKind::Applications { .. }
            | MessageKind::TenantMovedIn { .. }
            | MessageKind::TenantCancelled { .. }
            | MessageKind::RentReduced { .. }
            | MessageKind::RepairBill { .. }
            | MessageKind::BillOverdue { .. }
            | MessageKind::TenantUnhappy { .. }
            | MessageKind::TenantLeaves { .. }
            | MessageKind::TenantMovedOut { .. } => true,
        });
    }

    /// Schreibt nichts, solange es nie eine Nachricht gab: Läufe ohne Spieler
    /// behalten ihren Hash.
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if self.next_id == 0 {
            return;
        }
        h.write_u64(self.next_id);
        h.write_u64(self.messages.len() as u64);
        for message in &self.messages {
            h.write_u64(message.id);
            h.write_u64(message.at.ticks());
            h.write_u64(u64::from(message.read));
            message.kind.hash_into(h);
        }
    }
}

impl MessageKind {
    fn hash_into(&self, h: &mut StateHasher) {
        let money = |h: &mut StateHasher, amount: Money| h.write_u64(amount.cents() as u64);
        match self {
            Self::SocialBenefit { amount } => {
                h.write_u64(0);
                money(h, *amount);
            }
            Self::Rent {
                contract,
                charged,
                paid,
                arrears,
            } => {
                h.write_u64(1);
                h.write_u64(u64::from(contract.raw()));
                money(h, *charged);
                money(h, *paid);
                money(h, *arrears);
            }
            Self::Reminder {
                contract,
                arrears,
                next,
            } => {
                h.write_u64(2);
                h.write_u64(u64::from(contract.raw()));
                money(h, *arrears);
                hash_time(h, *next);
            }
            Self::SecondReminder {
                contract,
                arrears,
                fee,
                next,
            } => {
                h.write_u64(3);
                h.write_u64(u64::from(contract.raw()));
                money(h, *arrears);
                money(h, *fee);
                hash_time(h, *next);
            }
            Self::Termination {
                contract,
                arrears,
                eviction_at,
            } => {
                h.write_u64(4);
                h.write_u64(u64::from(contract.raw()));
                money(h, *arrears);
                h.write_u64(eviction_at.ticks());
            }
            Self::Eviction {
                contract,
                arrears,
                refund,
            } => {
                h.write_u64(5);
                h.write_u64(u64::from(contract.raw()));
                money(h, *arrears);
                money(h, *refund);
            }
            Self::Defect {
                defect,
                object,
                type_id,
            } => {
                h.write_u64(6);
                h.write_u64(u64::from(defect.0));
                h.write_u64(u64::from(object.raw()));
                h.write_str(type_id);
            }
            Self::Repair {
                defect,
                object,
                type_id,
            } => {
                h.write_u64(7);
                h.write_u64(u64::from(defect.0));
                h.write_u64(u64::from(object.raw()));
                h.write_str(type_id);
            }
            Self::Hired { business, first } => {
                h.write_u64(8);
                business.hash_into(h);
                h.write_u64(first.ticks());
            }
            Self::Wage { business, amount } => {
                h.write_u64(9);
                business.hash_into(h);
                money(h, *amount);
            }
            Self::Warning {
                business,
                count,
                limit,
            } => {
                h.write_u64(10);
                business.hash_into(h);
                h.write_u64(u64::from(*count));
                h.write_u64(u64::from(*limit));
            }
            Self::Dismissal {
                business,
                rehire_at,
            } => {
                h.write_u64(11);
                business.hash_into(h);
                h.write_u64(rehire_at.ticks());
            }
            Self::GigCrates { shop, count, until } => {
                h.write_u64(12);
                h.write_u64(u64::from(shop.raw()));
                h.write_u64(u64::from(*count));
                h.write_u64(until.ticks());
            }
            Self::GigRepair {
                place,
                type_id,
                until,
            } => {
                h.write_u64(13);
                h.write_u64(u64::from(place.raw()));
                h.write_str(type_id);
                h.write_u64(until.ticks());
            }
            Self::Stored { count, fee } => {
                h.write_u64(14);
                h.write_u64(u64::from(*count));
                money(h, *fee);
            }
            Self::MovedIn {
                contract,
                deposit,
                rent,
            } => {
                h.write_u64(15);
                h.write_u64(u64::from(contract.raw()));
                money(h, *deposit);
                money(h, *rent);
            }
            Self::Reinstated { contract } => {
                h.write_u64(16);
                h.write_u64(u64::from(contract.raw()));
            }
            Self::GigShift { shop, start, end } => {
                h.write_u64(17);
                h.write_u64(u64::from(shop.raw()));
                h.write_u64(start.ticks());
                h.write_u64(end.ticks());
            }
            Self::HouseOffer {
                building,
                price,
                due_now,
                weekly_rate,
                weekly_rent,
            } => {
                h.write_u64(18);
                h.write_str(building);
                for amount in [price, due_now, weekly_rate, weekly_rent] {
                    money(h, *amount);
                }
            }
            Self::HouseBought {
                building,
                debt,
                weekly_rate,
                weekly_tax,
            } => {
                h.write_u64(19);
                h.write_str(building);
                for amount in [debt, weekly_rate, weekly_tax] {
                    money(h, *amount);
                }
            }
            Self::HouseRateOpen {
                building,
                open,
                back_at,
            } => {
                h.write_u64(20);
                h.write_str(building);
                money(h, *open);
                h.write_u64(back_at.ticks());
            }
            Self::HouseLost { building } => {
                h.write_u64(21);
                h.write_str(building);
            }
            Self::HousePaidOff { building } => {
                h.write_u64(22);
                h.write_str(building);
            }
            Self::HouseDefect {
                defect,
                object,
                type_id,
                place,
            }
            | Self::HouseRepaired {
                defect,
                object,
                type_id,
                place,
            } => {
                let repaired = matches!(self, Self::HouseRepaired { .. });
                h.write_u64(23 + u64::from(repaired));
                h.write_u64(u64::from(defect.0));
                h.write_u64(u64::from(object.raw()));
                h.write_str(type_id);
                h.write_u64(u64::from(place.raw()));
            }
            Self::Applications { unit, count } => {
                h.write_u64(30);
                h.write_str(unit);
                h.write_u64(u64::from(*count));
            }
            Self::TenantMovedIn {
                contract,
                unit,
                tenant,
                deposit,
                rent,
            } => {
                h.write_u64(31);
                h.write_u64(u64::from(contract.raw()));
                h.write_str(unit);
                h.write_str(tenant);
                money(h, *deposit);
                money(h, *rent);
            }
            Self::RepairBill {
                job,
                type_id,
                place,
                amount,
                due,
            } => {
                h.write_u64(29);
                h.write_u64(u64::from(job.0));
                h.write_str(type_id);
                h.write_u64(u64::from(place.raw()));
                money(h, *amount);
                h.write_u64(due.ticks());
            }
            Self::BillOverdue {
                job,
                type_id,
                place,
                open,
                fee,
            } => {
                h.write_u64(42);
                h.write_u64(u64::from(job.0));
                h.write_str(type_id);
                h.write_u64(u64::from(place.raw()));
                money(h, *open);
                money(h, *fee);
            }
            Self::RentReduced {
                contract,
                unit,
                defect,
                type_id,
                amount,
            } => {
                h.write_u64(25);
                h.write_u64(u64::from(contract.raw()));
                h.write_str(unit);
                h.write_u64(u64::from(defect.0));
                h.write_str(type_id);
                money(h, *amount);
            }
            Self::TenantUnhappy {
                contract,
                unit,
                notice_at,
            } => {
                h.write_u64(26);
                h.write_u64(u64::from(contract.raw()));
                h.write_str(unit);
                h.write_u64(notice_at.ticks());
            }
            Self::TenantLeaves {
                contract,
                unit,
                moves_out_at,
                cause,
            } => {
                h.write_u64(27);
                h.write_u64(u64::from(contract.raw()));
                h.write_str(unit);
                h.write_u64(moves_out_at.ticks());
                h.write_u64(cause.hash_tag());
            }
            Self::TenantMovedOut {
                contract,
                unit,
                cause,
                from_deposit,
                refund,
                written_off,
            } => {
                h.write_u64(28);
                h.write_u64(u64::from(contract.raw()));
                h.write_str(unit);
                h.write_u64(cause.hash_tag());
                for amount in [from_deposit, refund, written_off] {
                    money(h, *amount);
                }
            }
            Self::TenantCancelled { unit, tenant } => {
                h.write_u64(32);
                h.write_str(unit);
                h.write_str(tenant);
            }
            Self::BenefitCut { amount, from_house } => {
                h.write_u64(40);
                money(h, *amount);
                money(h, *from_house);
            }
            Self::HouseTaxOpen { building, open } => {
                h.write_u64(41);
                h.write_str(building);
                money(h, *open);
            }
        }
    }
}

pub(super) fn deliver(world: &mut World, now: SimTime, kind: MessageKind) {
    let limit = world.resource::<MailboxRules>().limit;
    world.resource_mut::<Mailbox>().push(now, kind, limit);
}

/// `household` hat am Zahltag Sozialleistung bekommen.
pub(crate) fn note_benefit(world: &mut World, household: HouseholdId, amount: Money, now: SimTime) {
    if household_of_player(world) == Some(household) {
        deliver(world, now, MessageKind::SocialBenefit { amount });
    }
}

/// Dem Spieler ist am Zahltag die Sozialleistung um den Ertrag seines Hauses gekürzt.
pub(crate) fn note_benefit_cut(world: &mut World, amount: Money, from_house: Money, now: SimTime) {
    deliver(world, now, MessageKind::BenefitCut { amount, from_house });
}

/// Ereignis eines Mietvertrags: als Vermieter [`tenants::note_rent`], als Mieter hier.
/// Nachzahlungen und was der Vermieter mit dem Versorger abrechnet, geben keine Nachricht.
pub(crate) fn note_rent(
    world: &mut World,
    contract: ContractId,
    event: &RentEventKind,
    now: SimTime,
) {
    let Some(household) = household_of_player(world) else {
        return;
    };
    tenants::note_rent(world, contract, event, now);
    // Mahnfristen zählen ab der ältesten offenen Fälligkeit.
    let rules = world.resource::<RentRules>().rent;
    let overdue = world.resource::<Contracts>().active.get(&contract);
    let overdue = overdue.and_then(|c| c.overdue_since);
    let after = |days: u32| overdue.map(|at| at + u64::from(days) * SimTime::TICKS_PER_DAY);
    let kind = match *event {
        RentEventKind::Charged {
            charge,
            paid,
            arrears,
        } => MessageKind::Rent {
            contract,
            charged: charge.total(),
            paid,
            arrears,
        },
        RentEventKind::Reminder { arrears } => MessageKind::Reminder {
            contract,
            arrears,
            next: after(rules.second_reminder_after_days),
        },
        RentEventKind::SecondReminder { arrears, fee } => MessageKind::SecondReminder {
            contract,
            arrears,
            fee,
            next: after(rules.termination_after_days),
        },
        RentEventKind::Terminated {
            arrears,
            eviction_at,
        } => MessageKind::Termination {
            contract,
            arrears,
            eviction_at,
        },
        RentEventKind::Ended {
            cause: EndCause::Eviction,
            arrears,
            refund,
            ..
        } => MessageKind::Eviction {
            contract,
            arrears,
            refund,
        },
        RentEventKind::Reinstated => MessageKind::Reinstated { contract },
        RentEventKind::Ended {
            cause: EndCause::Dissolved | EndCause::TenantNotice,
            ..
        }
        | RentEventKind::PaidLate { .. }
        | RentEventKind::Settled
        | RentEventKind::UtilitiesUnpaid { .. }
        | RentEventKind::NoticeByTenant { .. } => return,
    };
    // Bei `Ended` steht der Vertrag schon unter den beendeten.
    let contracts = world.resource::<Contracts>();
    let of = contracts.active.get(&contract);
    let of = of.or_else(|| contracts.ended.get(&contract));
    if of.is_some_and(|c| c.tenant == household) {
        deliver(world, now, kind);
    }
}

/// Offener Defekt `id`: gerade entstanden oder beim Einzug schon da.
pub(crate) fn note_failure(world: &mut World, id: DefectId, now: SimTime) {
    let defect = world.resource::<Defects>().open.get(&id);
    if let Some((defect, object, type_id)) = at_home(world, defect) {
        let kind = MessageKind::Defect {
            defect,
            object,
            type_id,
        };
        deliver(world, now, kind);
    }
}

/// Der offene Defekt `id` ist gerade gemeldet, und der Spieler ist der Eigentümer. Je Defekt
/// höchstens ein Brief, und keiner für seine eigene Wohnung.
pub(crate) fn note_house_defect(world: &mut World, id: DefectId, now: SimTime) {
    let defect = world.resource::<Defects>().open.get(&id);
    let Some(d) = defect.filter(|d| repair::is_known(world, d) && !lives_at(world, d.place)) else {
        return;
    };
    let told = world
        .resource::<Mailbox>()
        .messages
        .iter()
        .any(|m| matches!(m.kind, MessageKind::HouseDefect { defect, .. } if defect == id));
    if !told {
        let kind = MessageKind::HouseDefect {
            defect: id,
            object: d.object,
            type_id: d.type_id.clone(),
            place: d.place,
        };
        deliver(world, now, kind);
    }
}

/// Der Defekt `id` ist eben repariert worden und geschlossen, von `by` oder einem Betrieb von
/// außerhalb.
pub(crate) fn note_repair(world: &mut World, id: DefectId, by: Option<AgentId>, now: SimTime) {
    let defect = world.resource::<Defects>().closed.get(&id);
    if defect.is_some_and(|d| bills::just_issued(world, d.object, now)) {
        return;
    }
    if let Some((defect, object, type_id)) = at_home(world, defect) {
        let kind = MessageKind::Repair {
            defect,
            object,
            type_id,
        };
        deliver(world, now, kind);
        return;
    }
    // Was er selbst repariert hat, weiß er.
    let player = world.get_resource::<Player>().map(|p| p.id);
    let defect = world.resource::<Defects>().closed.get(&id);
    let defect = defect.filter(|d| repair::is_known(world, d) && (by.is_none() || by != player));
    if let Some(d) = defect {
        let kind = MessageKind::HouseRepaired {
            defect: id,
            object: d.object,
            type_id: d.type_id.clone(),
            place: d.place,
        };
        deliver(world, now, kind);
    }
}

/// Angaben zum Defekt, wenn er in der Wohnung des Spielers ist.
fn at_home(world: &World, defect: Option<&Defect>) -> Option<(DefectId, ObjectId, String)> {
    let defect = defect.filter(|d| lives_at(world, d.place))?;
    Some((defect.id, defect.object, defect.type_id.clone()))
}

#[cfg(test)]
mod tests;
