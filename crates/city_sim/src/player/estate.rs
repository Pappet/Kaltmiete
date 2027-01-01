//! Der Spieler kauft ein Haus (M5, Notiz 0093).
//!
//! - **Angebot** ([`estate_tick`]): Sobald seine Kasse für Anzahlung und Nebenkosten reicht,
//!   hängt es im Maklerbüro und bleibt dort, auch wenn er das Geld wieder ausgibt.
//! - **Kauf** ([`apply_effects`]): Er zahlt beides, und das Haus geht über ([`hand_over`]):
//!   laufende Mietverträge mit Rückstand und Anspruch auf die Kaution, offene Mängel und
//!   alles, was ab jetzt dort kaputtgeht.
//! - **Danach** montags 08:00, nach der Miete ([`settle`]): Grundsteuer an die Stadt und eine
//!   Rate an den Verkäufer, bis der Kaufpreis gezahlt ist. Was fehlt, wird Rückstand, den er
//!   täglich nachzahlt.
//! - **Mängel** darin: Modul [`repair`], Rechnungen des Handwerkers: [`bills`].
//! - **Rückgabe** ([`give_back`]): Solange der Kaufpreis nicht ganz gezahlt ist, geht das Haus an
//!   den Verkäufer zurück, wenn bei der dritten Fälligkeit in Folge noch etwas offen ist, Rate oder
//!   Steuer. Gezahltes ist weg, Schulden bleiben keine. Ein abbezahltes Haus verliert er nie
//!   ([`House::is_paid_off`]), offene Steuer wächst dann nur als Rückstand.
//!
//! Ein Haus ohne den Spieler als Eigentümer verhält sich, wie der Content es sagt. Ohne Spieler
//! steht nichts davon im Hash.

use self::bills::Bill;
use super::interact::PlayerEventKind;
use super::job::answer;
use super::mailbox::{self, Mailbox, MessageKind};
use super::{Player, gig, household_of_player, letting, tenants};
use crate::ai::PlaceIndex;
use crate::craft::JobId;
use crate::determinism::StateHasher;
use crate::economy::{
    AccountId, BookingPurpose, Ledger, MoneyRules, PAYDAY_OFFSET_TICKS, Party, payday_week,
};
use crate::maintenance::{
    DefectId, Defects, OwnerDirectory, OwnerPolicies, OwnerPolicy, UnitIndex, UnitKey,
    ceil_to_grid, hash_time,
};
use crate::objects::InteractionError;
use crate::population::Households;
use crate::rent::{self, Contract, Contracts};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::{EstateBalance, Interaction, Registry, estate_steps};
use city_core::{FlowCategory, HouseholdId, Money, PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Aus `balance.ron`, nicht im Hash.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct EstateRules(pub EstateBalance);

impl EstateRules {
    pub fn from_registry(registry: &Registry) -> Self {
        Self(registry.balance.estate.clone())
    }
}

/// Angebot des Maklers und das Haus des Spielers. Gehört zum Zustand.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Estate {
    /// Seit wann das Angebot hängt; `None` auch, sobald er gekauft hat.
    pub(crate) listed: Option<SimTime>,
    pub(crate) house: Option<House>,
    /// Offene Rechnungen des Handwerkers ([`bills`]). Sie bleiben seine, auch ohne Haus.
    #[serde(default)]
    pub(crate) bills: BTreeMap<JobId, Bill>,
}

/// Ein gekauftes Haus. Rate und Steuer gelten, wie sie beim Kauf waren, auch wenn die Balance
/// sich ändert.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct House {
    /// `<viertel>/<gebäude>`.
    pub building: String,
    pub owner: HouseholdId,
    pub seller: AccountId,
    pub since: SimTime,
    pub weekly_rate: Money,
    pub weekly_tax: Money,
    /// Teil des Kaufpreises, der noch nicht fällig war.
    pub debt: Money,
    /// Fällige Raten und Grundsteuer, die er noch nicht gezahlt hat.
    pub open_rates: Money,
    pub open_tax: Money,
    /// Fälligkeit, seit der etwas von Raten oder Steuer offen ist.
    pub overdue_since: Option<SimTime>,
    /// Mangel darin, den er sich selbst vorgenommen hat ([`repair`]). Fehlt in Ständen vor 5.3.
    #[serde(default)]
    pub own_repair: Option<DefectId>,
    /// Mängel, die niemand gemeldet hat, die er aber selbst gesehen hat.
    #[serde(default)]
    pub seen: BTreeSet<DefectId>,
}

impl House {
    /// Was er dem Verkäufer insgesamt noch schuldet.
    pub fn owed(&self) -> Money {
        self.debt + self.open_rates
    }

    /// Ist der Kaufpreis ganz gezahlt, ohne Restschuld und ohne offene Rate? Dann bleibt es ihm.
    pub fn is_paid_off(&self) -> bool {
        self.owed() == Money::ZERO
    }

    /// Was davon und von der Steuer überfällig ist.
    pub fn open(&self) -> Money {
        self.open_rates + self.open_tax
    }

    pub(super) fn account(&self) -> AccountId {
        AccountId::Household(self.owner)
    }
}

impl Estate {
    /// Schreibt nichts, solange es kein Angebot gab.
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        if *self == Self::default() {
            return;
        }
        h.write_str("estate");
        hash_time(h, self.listed);
        // Nur mit Rechnung, damit ältere Hashes gelten.
        if !self.bills.is_empty() {
            h.write_str("bills");
            for (id, bill) in &self.bills {
                let Bill {
                    object,
                    type_id,
                    place,
                    amount,
                    open,
                    fee,
                    issued,
                    due,
                } = bill;
                for id in [id.0, object.raw(), place.raw()] {
                    h.write_u64(u64::from(id));
                }
                h.write_str(type_id);
                for amount in [amount, open, fee] {
                    h.write_u64(amount.cents() as u64);
                }
                for at in [issued, due] {
                    h.write_u64(at.ticks());
                }
            }
        }
        h.write_u64(u64::from(self.house.is_some()));
        let Some(house) = &self.house else {
            return;
        };
        let House {
            building,
            owner,
            seller,
            since,
            weekly_rate,
            weekly_tax,
            debt,
            open_rates,
            open_tax,
            overdue_since,
            own_repair,
            seen,
        } = house;
        h.write_str(building);
        h.write_u64(u64::from(owner.raw()));
        seller.hash_into(h);
        h.write_u64(since.ticks());
        for amount in [weekly_rate, weekly_tax, debt, open_rates, open_tax] {
            h.write_u64(amount.cents() as u64);
        }
        hash_time(h, *overdue_since);
        // Nur mit Vorhaben, damit Hashes aus 5.2 gelten.
        if let Some(defect) = own_repair {
            h.write_str("own_repair");
            h.write_u64(u64::from(defect.0));
        }
        if !seen.is_empty() {
            h.write_str("seen");
            for defect in seen {
                h.write_u64(u64::from(defect.0));
            }
        }
    }
}

/// Was der Makler anbietet, für Anzeige und Monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HouseOffer {
    /// `<viertel>/<gebäude>`.
    pub building: String,
    pub price: Money,
    /// Anzahlung und Nebenkosten, beim Kauf fällig.
    pub due_now: Money,
    pub weekly_rate: Money,
    pub weekly_tax: Money,
    /// Laufende Mietverträge darin und ihre Bruttomiete je Woche.
    pub tenants: usize,
    pub weekly_rent: Money,
}

// ---------------------------------------------------------------------------
// Gebäude
// ---------------------------------------------------------------------------

/// Alle Orte des Gebäudes `<viertel>/<gebäude>`.
fn places_of(world: &World, building: &str) -> BTreeSet<PlaceId> {
    let Some((district, id)) = building.split_once('/') else {
        return BTreeSet::new();
    };
    let places = world.resource::<PlaceIndex>();
    let inside = |&place: &PlaceId| {
        let meta = places.meta(place);
        places.district_id(place) == Some(district)
            && meta.and_then(|m| m.building_id.as_deref()) == Some(id)
    };
    places.places().filter(inside).collect()
}

/// Laufende Verträge über Wohnungen mit einem der Orte `places`.
fn contracts_in<'a>(
    world: &'a World,
    places: &BTreeSet<PlaceId>,
) -> impl Iterator<Item = &'a Contract> + use<'a> {
    let index = world.resource::<UnitIndex>();
    let units = places.iter().filter_map(|&p| index.key(index.unit_of(p)?));
    let units: BTreeSet<&UnitKey> = units.collect();
    let active = world.resource::<Contracts>().active.values();
    active.filter(move |c| units.contains(&c.unit))
}

/// Das Haus, das es für `household` zu kaufen gibt, und sein Eigentümer.
fn for_sale(world: &World, household: HouseholdId) -> Option<(String, AccountId)> {
    let id = world.resource::<EstateRules>().0.building.as_ref()?;
    let district = &world.resource::<Households>().0.get(&household)?.district;
    let building = format!("{district}/{id}");
    let owners = world.resource::<OwnerDirectory>();
    let mut places = places_of(world, &building).into_iter();
    let owner = places.find_map(|place| owners.owner_of(place).cloned())?;
    Some((building, owner))
}

fn offer(world: &World) -> Option<HouseOffer> {
    world.resource::<Estate>().listed?;
    let (building, _) = for_sale(world, household_of_player(world)?)?;
    let rules = &world.resource::<EstateRules>().0;
    let rents: Vec<Money> = contracts_in(world, &places_of(world, &building))
        .map(|c| c.cold_rent + c.utilities)
        .collect();
    Some(HouseOffer {
        building,
        price: rules.price,
        due_now: rules.due_at_purchase(),
        weekly_rate: rules.weekly_rate.min(rules.financed()),
        weekly_tax: rules.weekly_tax,
        tenants: rents.len(),
        weekly_rent: rents.into_iter().sum(),
    })
}

/// Gibt das Haus `building` an `to`: Mieten, Rückstände und der Anspruch auf die Kaution
/// stehen am Vertrag, die Kautionen selbst bleiben auf ihren Konten. Für offene Mängel sorgt
/// der neue Eigentümer; einen Auftrag, der schon vergeben ist, zahlt noch der alte.
fn hand_over(world: &mut World, building: &str, to: &AccountId) {
    let places = places_of(world, building);
    let contracts: Vec<_> = contracts_in(world, &places).map(|c| c.id).collect();
    let mut active = world.resource_mut::<Contracts>();
    for id in contracts {
        if let Some(contract) = active.active.get_mut(&id) {
            contract.landlord = to.clone();
        }
    }
    let mut defects = world.resource_mut::<Defects>();
    for defect in defects.open.values_mut() {
        if places.contains(&defect.place) {
            defect.owner = Some(to.clone());
        }
    }
    let mut owners = world.resource_mut::<OwnerDirectory>();
    for place in places {
        if let Some(owner) = owners.by_place.get_mut(&place) {
            *owner = to.clone();
        }
    }
}

/// Trägt den Spieler als Eigentümer in die Verzeichnisse ein, die das Laden aus dem Content
/// baut. Für ihn bestellt niemand von selbst: Eine Meldung bekommt keine Frist.
pub(crate) fn relink(world: &mut World) {
    let Some(house) = world.resource::<Estate>().house.clone() else {
        return;
    };
    hand_over(world, &house.building, &house.account());
    let mut policies = world.resource_mut::<OwnerPolicies>();
    let never = OwnerPolicy { reaction: None };
    policies.by_owner.insert(house.account(), never);
}

// ---------------------------------------------------------------------------
// Kauf
// ---------------------------------------------------------------------------

/// Gibt es `interaction` für ihn? Am Aushang, bis er das Haus hat.
pub(super) fn offers(world: &World, interaction: &Interaction) -> bool {
    estate_steps(interaction).next().is_none() || world.resource::<Estate>().house.is_none()
}

/// Was er beim Kauf sofort zahlt; 0 für alles andere.
pub(super) fn price(world: &World, interaction: &Interaction) -> Money {
    let asked = estate_steps(interaction).next().and_then(|_| offer(world));
    asked.map_or(Money::ZERO, |offer| offer.due_now)
}

/// Hängt kein Angebot, oder fehlt ihm das Geld?
pub(super) fn refused(world: &World, interaction: &Interaction) -> Result<(), InteractionError> {
    if estate_steps(interaction).next().is_none() {
        return Ok(());
    }
    let needed = offer(world).ok_or(InteractionError::NotForSale)?.due_now;
    let account = household_of_player(world).map(AccountId::Household);
    let funds = account.and_then(|a| world.resource::<Ledger>().balance(&a));
    if funds.is_none_or(|funds| funds < needed) {
        return Err(InteractionError::TooExpensive { needed });
    }
    Ok(())
}

/// Kauft, wenn `interaction` zu Ende gebracht ist und er es sich noch leisten kann.
pub(crate) fn apply_effects(world: &mut World, entity: Entity, interaction: &Interaction) {
    if estate_steps(interaction).next().is_none() {
        return;
    }
    let now = world.resource::<Clock>().now;
    if refused(world, interaction).is_ok()
        && let Some(building) = buy(world, now)
    {
        answer(world, entity, PlayerEventKind::HouseBought { building });
    }
}

/// Der Kauf selbst; ob er darf, prüft [`refused`].
pub(crate) fn buy(world: &mut World, now: SimTime) -> Option<String> {
    let owner = household_of_player(world)?;
    let (building, seller) = for_sale(world, owner)?;
    let rules = world.resource::<EstateRules>().0.clone();
    let house = House {
        building: building.clone(),
        owner,
        seller,
        since: now,
        weekly_rate: rules.weekly_rate,
        weekly_tax: rules.weekly_tax,
        debt: rules.financed(),
        open_rates: Money::ZERO,
        open_tax: Money::ZERO,
        overdue_since: None,
        own_repair: None,
        seen: BTreeSet::new(),
    };
    let account = house.account();
    for (to, amount) in [
        (Party::Account(house.seller.clone()), rules.down_payment),
        (
            Party::OutsideWorld(FlowCategory::ClosingCosts),
            rules.closing_costs(),
        ),
    ] {
        let purpose = BookingPurpose::HousePurchase;
        let booked = rent::book(world, now, account.clone(), to, amount, purpose);
        // Dass es für beides reicht, ist vorher geprüft.
        debug_assert_eq!(booked, amount.is_positive(), "Hauskauf");
    }
    let message = MessageKind::HouseBought {
        building: building.clone(),
        debt: house.debt,
        weekly_rate: house.weekly_rate,
        weekly_tax: house.weekly_tax,
    };
    let mut estate = world.resource_mut::<Estate>();
    estate.listed = None;
    estate.house = Some(house);
    relink(world);
    // Eine Reparatur, die er dort für Lohn angenommen hat, müsste er jetzt selbst bezahlen.
    gig::owner_changed(world);
    mailbox::deliver(world, now, message);
    tenants::note_bought(world);
    crate::goods::funds_changed(world, &account);
    Some(building)
}

// ---------------------------------------------------------------------------
// Takt
// ---------------------------------------------------------------------------

/// Auf dem 5-Minuten-Raster, das auch der Ereignissprung rechnet (`SimSet::Periodic`, nach
/// `rent_tick`): um 08:00 Raten und Steuer, danach das Angebot.
pub(crate) fn estate_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) || world.get_resource::<Player>().is_none() {
        return;
    }
    if now.tick_of_day() == PAYDAY_OFFSET_TICKS {
        if world.resource::<Estate>().house.is_some() {
            settle(world, now);
        }
        // Nach Miete, Rate und Steuer: Am Haus hängt mehr.
        bills::collect(world, now);
    }
    bills::autopilot_pays(world, now);
    repair::discover(world);
    repair::autopilot_orders(world, now);
    list(world, now);
}

/// Hängt das Angebot aus, sobald er es bezahlen kann.
fn list(world: &mut World, now: SimTime) {
    let estate = world.resource::<Estate>();
    if estate.listed.is_some() || estate.house.is_some() {
        return;
    }
    let needed = world.resource::<EstateRules>().0.due_at_purchase();
    let Some(household) = household_of_player(world) else {
        return;
    };
    let account = AccountId::Household(household);
    let funds = world.resource::<Ledger>().balance(&account);
    if funds.is_none_or(|funds| funds < needed) || for_sale(world, household).is_none() {
        return;
    }
    world.resource_mut::<Estate>().listed = Some(now);
    if let Some(offer) = offer(world) {
        let message = MessageKind::HouseOffer {
            building: offer.building,
            price: offer.price,
            due_now: offer.due_now,
            weekly_rate: offer.weekly_rate,
            weekly_rent: offer.weekly_rent,
        };
        mailbox::deliver(world, now, message);
    }
}

fn house_mut(world: &mut World) -> &mut House {
    let estate = world.resource_mut::<Estate>().into_inner();
    estate.house.as_mut().expect("er hat ein Haus")
}

/// Zahlt von Steuer und Raten, was offen ist, höchstens `limit`, die Steuer zuerst.
fn collect(world: &mut World, limit: Money, now: SimTime) {
    let house = house_mut(world).clone();
    let (tax, rates) = (house.open_tax.min(limit), house.open_rates);
    let rates = rates.min(limit - tax);
    let (from, seller) = (house.account(), house.seller.clone());
    let city = Party::OutsideWorld(FlowCategory::PropertyTax);
    if rent::book(
        world,
        now,
        from.clone(),
        city,
        tax,
        BookingPurpose::PropertyTax,
    ) {
        house_mut(world).open_tax -= tax;
    }
    let (to, purpose) = (Party::Account(seller), BookingPurpose::HouseRate);
    if rent::book(world, now, from.clone(), to, rates, purpose) {
        house_mut(world).open_rates -= rates;
    }
    let house = house_mut(world);
    if house.open() == Money::ZERO {
        house.overdue_since = None;
    }
    crate::goods::funds_changed(world, &from);
}

/// Der Takt um 08:00: erst Rückstand, montags dann Steuer und Rate dazu. Wie bei der Miete
/// bleibt der Grundbedarf in der Kasse. Nur bevor das Haus zurückgeht, zählt alles, was er hat.
/// Ein abbezahltes geht nicht zurück.
fn settle(world: &mut World, now: SimTime) {
    let owner = house_mut(world).owner;
    let before = house_mut(world).owed();
    collect(world, rent::payable(world, owner), now);
    let first_week = world.resource::<MoneyRules>().0.wages.first_payment_week;
    let due = payday_week(now).is_some_and(|week| week >= first_week);
    if due {
        let house = house_mut(world);
        let rate = house.weekly_rate.min(house.debt);
        house.debt -= rate;
        house.open_rates += rate;
        house.open_tax += house.weekly_tax;
        collect(world, rent::payable(world, owner), now);
        let house = house_mut(world);
        if house.open().is_positive() {
            house.overdue_since.get_or_insert(now);
        }
    }
    let house = house_mut(world).clone();
    if let Some(since) = house.overdue_since.filter(|_| due) {
        let rates = u64::from(world.resource::<EstateRules>().0.max_open_rates);
        let back_at = since + rates.saturating_sub(1) * SimTime::TICKS_PER_WEEK;
        if house.is_paid_off() {
            let (open, building) = (house.open(), house.building);
            mailbox::deliver(world, now, MessageKind::HouseTaxOpen { building, open });
        } else if now >= back_at {
            let funds = world.resource::<Ledger>().balance(&house.account());
            let open = house.open();
            if funds.is_some_and(|funds| funds >= open) {
                collect(world, open, now);
            } else {
                give_back(world, now);
                let building = house.building;
                mailbox::deliver(world, now, MessageKind::HouseLost { building });
            }
        } else {
            let message = MessageKind::HouseRateOpen {
                open: house.open(),
                building: house.building,
                back_at,
            };
            mailbox::deliver(world, now, message);
        }
    }
    let house = world.resource::<Estate>().house.as_ref();
    if let Some(building) = house.filter(|h| h.is_paid_off()).map(|h| &h.building) {
        let building = building.clone();
        // Was ihm den Verlust androhte, gilt nicht mehr.
        world.resource_mut::<Mailbox>().forget_house_threats();
        if before.is_positive() {
            mailbox::deliver(world, now, MessageKind::HousePaidOff { building });
        }
    }
    crate::queues::settle_queues(world);
}

/// Das Haus geht an den Verkäufer zurück, mit allem, was inzwischen dort gilt. Was der Spieler
/// gezahlt hat, ist weg, was offen war, verfällt. Das Angebot kann danach wiederkommen.
/// Um gemeldete Mängel kümmert sich wieder der Verkäufer, in seiner Frist ab jetzt.
fn give_back(world: &mut World, now: SimTime) {
    repair::drop_own(world);
    let mut estate = world.resource_mut::<Estate>();
    estate.listed = None;
    let Some(house) = estate.house.take() else {
        return;
    };
    repair::withdraw_orders(world, &house.account(), now);
    hand_over(world, &house.building, &house.seller);
    letting::close_all(world);
    let mut policies = world.resource_mut::<OwnerPolicies>();
    policies.by_owner.remove(&house.account());
    let reaction = policies.of(&house.seller).reaction;
    let deadline = reaction.map(|ticks| ceil_to_grid(now + ticks));
    let places = places_of(world, &house.building);
    for defect in world.resource_mut::<Defects>().open.values_mut() {
        if places.contains(&defect.place)
            && let Some(report) = &mut defect.report
        {
            report.deadline = report.deadline.or(deadline);
        }
    }
}

/// Sein Haushalt löst sich auf: Das Haus darf keinem Konto gehören, das gleich schließt.
pub(crate) fn on_household_dissolved(world: &mut World, household: HouseholdId) {
    let house = &world.resource::<Estate>().house;
    if house.as_ref().is_some_and(|h| h.owner == household) {
        let now = world.resource::<Clock>().now;
        give_back(world, now);
    }
    // Mit dem Konto verfallen seine Rechnungen.
    if household_of_player(world) == Some(household) {
        world.resource_mut::<Estate>().bills.clear();
    }
}

/// Wem das Gebäude der Einheit `unit` laut Zustand gehört, wenn nicht dem Eigentümer aus dem
/// Content: dem Spieler. Für die Prüfung beim Laden.
pub(crate) fn owner_instead(
    estate: &Estate,
    registry: &Registry,
    unit: &UnitKey,
) -> Option<AccountId> {
    let house = estate.house.as_ref()?;
    let (district, building) = house.building.split_once('/')?;
    let (in_district, unit) = unit.0.split_once('/')?;
    let mut buildings = registry.district(district)?.buildings.iter();
    let building = buildings.find(|b| b.id == building)?;
    (in_district == district && building.units.iter().any(|u| u.id == unit))
        .then(|| house.account())
}

/// Was am gespeicherten Haus nicht mehr zum Content passt.
pub(crate) fn check_saved(estate: &Estate, registry: &Registry) -> Option<String> {
    let house = estate.house.as_ref()?;
    let found = house.building.split_once('/').and_then(|(district, id)| {
        let mut buildings = registry.district(district)?.buildings.iter();
        let building = buildings.find(|b| b.id == id)?;
        Some(AccountId::owner(district, &building.owner))
    });
    (found.as_ref() != Some(&house.seller)).then(|| {
        let now = found.map_or_else(|| "keiner".into(), |owner| owner.to_string());
        format!(
            "Verkäufer von `{}`: im Stand {}, im Content {now}",
            house.building, house.seller
        )
    })
}

impl SimWorld {
    /// Das Angebot im Maklerbüro, solange es hängt.
    pub fn house_offer(&self) -> Option<HouseOffer> {
        offer(self.world())
    }

    /// Das Haus des Spielers, wenn er eins hat.
    pub fn player_house(&self) -> Option<&House> {
        self.world().resource::<Estate>().house.as_ref()
    }

    /// Laufende Mietverträge in seinem Haus.
    pub fn player_tenants(&self) -> Vec<&Contract> {
        let Some(house) = self.player_house() else {
            return Vec::new();
        };
        contracts_in(self.world(), &places_of(self.world(), &house.building)).collect()
    }
}

pub(crate) mod bills;
pub(crate) mod repair;
#[cfg(test)]
pub(crate) mod tests;
