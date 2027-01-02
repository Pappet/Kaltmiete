//! Angebot, Kauf, Raten und Rückgabe von Haus C in `mini`, von Hand.

use super::*;
use crate::craft::CraftJobs;
use crate::economy::{Bookings, post};
use crate::execution::CurrentTask;
use crate::maintenance::{DefectId, file_report};
use crate::objects::ObjectIndex;
use crate::player::tests::{START, registry, stand_in};
use crate::player::{GigBoard, GigKind, HouseDefect, PlayerOption, RecapKind, RepairState};
use crate::population::object_id;
use crate::scheduler::AgentIndex;
use crate::test_support::place;
use city_content::PlayerStartDef;
use city_core::{AgentId, ContractId, Intent, RepairBy};
use std::collections::BTreeMap;

/// Miete gegen Sozialleistung.
mod benefit;
/// Nach der letzten Rate.
mod paid_off;

const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const BOARD: &str = "agency_board";
const BUY: &str = "estate.buy_house";
const DUE_NOW: Money = Money(132_000);
const RATE: Money = Money(10_000);
const TAX: Money = Money(2_000);
/// Zwei Mieter zu 144 € kalt und 24 € Nebenkosten.
const RENTS: Money = Money(33_600);
const UTILITIES: Money = Money(4_800);
/// Seine eigene Miete in Haus A.
const OWN_RENT: Money = Money(12_425);
/// Dienstag, der Makler hat offen.
const TUESDAY: SimTime = SimTime::at(1, 10, 0);

const fn payday(week: u64) -> SimTime {
    SimTime::at(7 * week, 8, 0)
}

pub(crate) struct Buyer {
    pub(crate) sim: SimWorld,
    pub(crate) entity: Entity,
}

/// Steht am Dienstag um 10:00 mit `cents` in der Kasse im Maklerbüro.
pub(crate) fn buyer(registry: &Registry, cents: i64) -> Buyer {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    let start = PlayerStartDef {
        balance: Some(Money(cents)),
        ..START
    };
    let id = sim
        .run_to_entry(registry, "mini", &start, TUESDAY, |_| {})
        .unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    stand_in(&mut sim, "agency_office");
    sim.step();
    Buyer { sim, entity }
}

/// Hat Haus C gekauft und danach `cents` in der Kasse.
pub(crate) fn landlord(registry: &Registry, cents: i64) -> Buyer {
    let mut b = buyer(registry, DUE_NOW.cents());
    b.buy();
    b.set_funds(Money(cents));
    b
}

/// Einmal mit Angebot und einmal mit gekauftem Haus, für die Tests der Speicherstände.
pub(crate) fn offered_and_owned(registry: &Registry) -> (SimWorld, SimWorld) {
    let mut offered = buyer(registry, DUE_NOW.cents());
    offered.until(TUESDAY + 6 * MINUTE);
    assert!(offered.sim.house_offer().is_some());
    (offered.sim, landlord(registry, 0).sim)
}

fn seller() -> AccountId {
    AccountId::owner("mini", "landlord_c")
}

impl Buyer {
    pub(crate) fn until(&mut self, at: SimTime) {
        self.sim.run_until(at, true);
    }

    fn option(&self) -> Option<PlayerOption> {
        let options = self.sim.player_options(object_id("mini", BOARD));
        options.into_iter().find(|o| o.interaction == BUY)
    }

    fn choose(&mut self) {
        let intent = Intent::ChooseInteraction {
            object: object_id("mini", BOARD),
            interaction: BUY.into(),
        };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
    }

    pub(crate) fn busy(&self) -> bool {
        self.sim.world().get::<CurrentTask>(self.entity).is_some()
    }

    pub(crate) fn buy(&mut self) {
        // Das Angebot kommt mit dem nächsten 5-Minuten-Takt.
        self.until(self.sim.now() + 5 * MINUTE);
        self.choose();
        assert!(self.busy(), "{:?}", self.option());
        while self.busy() {
            self.sim.step();
        }
        assert!(self.sim.player_house().is_some());
    }

    pub(crate) fn account(&self) -> AccountId {
        AccountId::Household(self.sim.player_household().unwrap())
    }

    fn of(&self, account: &AccountId) -> Money {
        self.sim.ledger().balance(account).unwrap()
    }

    pub(crate) fn funds(&self) -> Money {
        self.of(&self.account())
    }

    /// Bringt die Kasse von außen auf `wanted`.
    pub(crate) fn set_funds(&mut self, wanted: Money) {
        let account = Party::Account(self.account());
        let outside = Party::OutsideWorld(FlowCategory::OddJobs);
        let missing = wanted - self.funds();
        let (from, to, amount) = if missing.is_positive() {
            (outside, account, missing)
        } else {
            (account, outside, Money::ZERO - missing)
        };
        let now = self.sim.now();
        let world = self.sim.world_mut();
        world.resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            let purpose = BookingPurpose::Gig;
            let _ = post(&mut ledger, &mut log, now, from, to, amount, purpose);
        });
        assert_eq!(self.funds(), wanted);
    }

    fn house(&self) -> &House {
        self.sim.player_house().expect("Haus")
    }

    /// Vermieter je Wohnung mit laufendem Vertrag.
    fn landlords(&self) -> BTreeMap<String, AccountId> {
        let active = self.sim.contracts().active.values();
        active
            .map(|c| (c.unit.0.clone(), c.landlord.clone()))
            .collect()
    }

    fn deposits(&self) -> BTreeMap<ContractId, Money> {
        let active = self.sim.contracts().active.values();
        active
            .map(|c| (c.id, self.of(&c.deposit_account())))
            .collect()
    }

    /// Nachrichten zum Haus.
    fn mail(&self) -> Vec<MessageKind> {
        let all = self.sim.player_messages().map(|m| m.kind.clone());
        all.filter(|kind| {
            matches!(
                kind,
                MessageKind::HouseOffer { .. }
                    | MessageKind::HouseBought { .. }
                    | MessageKind::HouseRateOpen { .. }
                    | MessageKind::HouseTaxOpen { .. }
                    | MessageKind::HouseLost { .. }
                    | MessageKind::HousePaidOff { .. }
            )
        })
        .collect()
    }

    pub(crate) fn conserved(&self) {
        assert_eq!(self.sim.ledger().conservation_gap(), Money::ZERO);
    }

    /// `object` ist kaputt und gemeldet.
    pub(crate) fn break_and_report(&mut self, object: &str) -> DefectId {
        let object = object_id("mini", object);
        assert!(self.sim.fail_object_for_test(object));
        let now = self.sim.now();
        let defect = self.sim.world().resource::<Defects>().by_object[&object];
        file_report(self.sim.world_mut(), defect, AgentId(1), None, now);
        defect
    }
}

/// Ein Cent zu wenig: kein Angebot. Mit dem letzten Cent hängt es und bleibt, auch wenn er das
/// Geld ausgibt; kaufen kann er dann nicht.
#[test]
fn angebot_ab_genug_eigenkapital() {
    let registry = registry();
    let mut b = buyer(&registry, DUE_NOW.cents() - 1);
    b.until(TUESDAY + 30 * MINUTE);
    assert_eq!(b.sim.house_offer(), None);
    let blocked = b.option().unwrap().blocked;
    assert_eq!(blocked, Some(InteractionError::NotForSale));
    assert_eq!(b.mail(), []);

    b.set_funds(DUE_NOW);
    b.until(TUESDAY + 36 * MINUTE);
    let offer = HouseOffer {
        building: "mini/house_c".into(),
        price: Money(400_000),
        due_now: DUE_NOW,
        weekly_rate: RATE,
        weekly_tax: TAX,
        tenants: 2,
        weekly_rent: RENTS,
    };
    assert_eq!(b.sim.house_offer(), Some(offer));
    let letter = MessageKind::HouseOffer {
        building: "mini/house_c".into(),
        price: Money(400_000),
        due_now: DUE_NOW,
        weekly_rate: RATE,
        weekly_rent: RENTS,
    };
    assert_eq!(b.mail(), std::slice::from_ref(&letter));
    let option = b.option().unwrap();
    assert_eq!((option.price, option.blocked), (DUE_NOW, None));

    b.set_funds(Money(100));
    b.until(TUESDAY + 60 * MINUTE);
    let needed = InteractionError::TooExpensive { needed: DUE_NOW };
    assert_eq!(b.option().unwrap().blocked, Some(needed));
    b.choose();
    assert!(!b.busy());
    assert_eq!(b.mail(), [letter]);

    // Nach Büroschluss geht nichts, auch mit Geld.
    b.set_funds(DUE_NOW);
    b.until(SimTime::at(1, 18, 0));
    assert_eq!(
        b.option().unwrap().blocked,
        Some(InteractionError::RoomInaccessible)
    );
}

/// Beim Kauf geht alles auf den Cent über: Geld, Verträge, Kautionen. Andere Häuser bleiben.
#[test]
fn kauf_uebergibt_das_haus() {
    let registry = registry();
    let mut b = buyer(&registry, DUE_NOW.cents() + 12_345);
    let (landlords, deposits) = (b.landlords(), b.deposits());
    let before = b.of(&seller());

    // Abgebrochen kostet es nichts.
    b.until(TUESDAY + 5 * MINUTE);
    b.choose();
    assert!(b.busy());
    let now = b.sim.now();
    b.sim.push_intent(now, Intent::AbortInteraction).unwrap();
    b.sim.step();
    assert!(!b.busy() && b.sim.player_house().is_none());
    assert_eq!(b.of(&seller()), before);

    b.buy();
    assert_eq!(b.funds(), Money(12_345));
    assert_eq!(b.of(&seller()) - before, Money(100_000));
    let costs = b.sim.ledger().outflow(FlowCategory::ClosingCosts);
    assert_eq!(costs, Money(32_000));
    assert_eq!(b.house().debt, Money(300_000));
    assert!(b.option().is_none() && b.sim.house_offer().is_none());
    let units: Vec<_> = b.sim.player_tenants();
    let units: Vec<_> = units.iter().map(|c| c.unit.0.as_str()).collect();
    assert_eq!(units.len(), 2);

    let me = b.account();
    let expected: BTreeMap<String, AccountId> = landlords
        .into_iter()
        .map(|(unit, landlord)| {
            let mine = unit.starts_with("mini/c_flat_");
            (unit, if mine { me.clone() } else { landlord })
        })
        .collect();
    assert_eq!(b.landlords(), expected);
    assert_eq!(b.deposits(), deposits);
    let owners = b.sim.world().resource::<OwnerDirectory>();
    for (room, owner) in [
        ("c_flat_1_bath", Some(me)),
        ("c_stairs_1", Some(b.account())),
        (
            "a_flat_2_room",
            Some(AccountId::owner("mini", "landlord_a")),
        ),
        ("shelter_dorm", None),
    ] {
        assert_eq!(owners.owner_of(place(&b.sim, room)), owner.as_ref());
    }
    b.conserved();
}

/// Der erste Montag danach: Mieten kommen vollständig zu ihm, er zahlt Nebenkosten, Steuer und
/// Rate, und seine eigene Miete auch dann pünktlich, wenn nur die Mieter sie decken.
#[test]
fn erster_zahltag_als_vermieter() {
    let registry = registry();
    let mut b = landlord(&registry, 0);
    let before = b.of(&seller());
    b.until(payday(1));
    let food = b.funds();
    assert_eq!(food, Money::ZERO);
    b.until(payday(1) + 1);
    let benefit = Money(15_000);
    let costs = UTILITIES + OWN_RENT + TAX + RATE;
    assert_eq!(b.funds(), benefit + RENTS - costs);
    assert_eq!(b.of(&seller()) - before, RATE);
    let ledger = b.sim.ledger();
    assert_eq!(ledger.outflow(FlowCategory::PropertyTax), TAX);
    assert_eq!(b.house().debt, Money(290_000));
    assert_eq!(b.house().overdue_since, None);
    let own = b.sim.contracts().of_tenant(b.house().owner).unwrap();
    assert_eq!((own.stats.on_time, own.stats.late), (1, 0));

    let recap = &b.sim.player_recap().unwrap().open;
    let income = |kind| recap.income.get(&kind).copied();
    let expense = |kind| recap.expenses.get(&kind).copied();
    assert_eq!(income(RecapKind::Rent), Some(RENTS));
    assert_eq!(expense(RecapKind::HousePurchase), Some(DUE_NOW));
    assert_eq!(expense(RecapKind::HouseRate), Some(RATE));
    assert_eq!(expense(RecapKind::PropertyTax), Some(TAX));
    assert_eq!(expense(RecapKind::Utilities), Some(UTILITIES));
    b.conserved();
}

/// Mit der letzten Rate ist der Kaufpreis auf den Cent gezahlt; danach bleibt die Steuer.
#[test]
fn letzte_rate() {
    let mut registry = registry();
    // 3.000 € in drei Raten, die letzte kleiner.
    registry.balance.estate.weekly_rate = Money(130_000);
    let mut b = landlord(&registry, 400_000);
    let before = b.of(&seller());
    for (week, debt) in [(1, 170_000), (2, 40_000), (3, 0), (4, 0)] {
        b.until(payday(week) + 1);
        assert_eq!(b.house().debt, Money(debt), "Woche {week}");
        assert_eq!(b.house().open_rates, Money::ZERO);
        let paid_off = matches!(b.mail().last(), Some(MessageKind::HousePaidOff { .. }));
        assert_eq!(paid_off, week >= 3, "Woche {week}");
    }
    assert_eq!(b.of(&seller()) - before, Money(300_000));
    let tax = b.sim.ledger().outflow(FlowCategory::PropertyTax);
    assert_eq!(tax, TAX.times(4));
    assert_eq!(b.mail().len(), 3, "{:?}", b.mail());
    b.conserved();
}

/// Kann er nicht zahlen, geht das Haus bei der dritten offenen Rate zurück, mit Verträgen und
/// Kautionen und ohne Schulden. Seine Wohnung behält er, und das Angebot kann wiederkommen.
#[test]
fn ohne_raten_geht_das_haus_zurueck() {
    let mut registry = registry();
    registry.balance.estate.weekly_rate = Money(150_000);
    let mut b = buyer(&registry, DUE_NOW.cents());
    let landlords = b.landlords();
    b.buy();
    let deposits = b.deposits();
    b.until(payday(1) + 1);
    let first = b.house().clone();
    assert_eq!(first.overdue_since, Some(payday(1)));
    assert_eq!(first.debt, Money(150_000));
    assert!(first.open_rates.is_positive() && first.open_tax == Money::ZERO);
    // Der Grundbedarf bleibt ihm.
    assert_eq!(b.funds(), Money(15_000));
    let letter = MessageKind::HouseRateOpen {
        building: first.building.clone(),
        open: first.open_rates,
        back_at: payday(3),
    };
    assert_eq!(b.mail().last(), Some(&letter));

    b.until(payday(3));
    assert!(b.sim.player_house().is_some());
    b.until(payday(3) + 1);
    assert!(b.sim.player_house().is_none());
    assert!(matches!(
        b.mail().last(),
        Some(MessageKind::HouseLost { .. })
    ));
    assert_eq!(b.landlords(), landlords);
    assert_eq!(b.deposits(), deposits);
    let owners = b.sim.world().resource::<OwnerDirectory>();
    let owner = owners.owner_of(place(&b.sim, "c_flat_1_bath"));
    assert_eq!(owner, Some(&seller()));
    assert!(!b.sim.player_homeless());
    b.conserved();

    // Danach fließt nichts mehr vom oder zum Spieler.
    b.set_funds(DUE_NOW);
    let tax = b.sim.ledger().outflow(FlowCategory::PropertyTax);
    let now = b.sim.now();
    b.until(now + 5 * MINUTE);
    assert!(b.sim.house_offer().is_some());
    b.until(payday(4) + 1);
    assert_eq!(b.sim.ledger().outflow(FlowCategory::PropertyTax), tax);
    b.conserved();
}

/// Am letzten Termin zählt alles, was er hat, auch der Grundbedarf: Reicht es genau, behält er
/// das Haus. Fehlt ein Cent, ist es weg.
#[test]
fn letzter_termin_zaehlt_die_ganze_kasse() {
    let registry = registry();
    for (short, keeps) in [(0, true), (1, false)] {
        let mut b = landlord(&registry, 0);
        b.until(payday(3));
        // Drei Raten sind seit dem ersten Zahltag offen.
        let open = RATE.times(3);
        let world = b.sim.world_mut();
        let house = house_mut(world);
        house.open_rates = open;
        house.overdue_since = Some(payday(1));
        // Was am Morgen kommt und geht, steht fest: Mieten und eigene Miete. Sozialleistung gibt es
        // keine, letzte Woche blieben ihm 168 € aus dem Haus.
        let morning = RENTS - UTILITIES - OWN_RENT;
        b.set_funds(open + RATE + TAX - morning - Money(short));
        b.until(payday(3) + 1);
        assert_eq!(b.sim.player_house().is_some(), keeps, "{short} Cent fehlen");
        if keeps {
            assert_eq!(b.funds(), Money::ZERO);
            assert_eq!(b.house().overdue_since, None);
        }
        b.conserved();
    }
}

/// Solange der Kaufpreis nicht gezahlt ist, zählt offene Grundsteuer wie eine Rate: Post mit
/// Termin, und bei der dritten offenen Fälligkeit ist das Haus weg.
#[test]
fn offene_steuer_zaehlt_wie_eine_rate() {
    let mut registry = registry();
    registry.balance.estate.weekly_tax = Money(100_000);
    let mut b = landlord(&registry, 0);
    b.until(payday(1) + 1);
    let house = b.house().clone();
    assert!(!house.is_paid_off());
    assert!(house.open_tax.is_positive());
    assert_eq!(house.overdue_since, Some(payday(1)));
    let letter = MessageKind::HouseRateOpen {
        open: house.open(),
        building: house.building,
        back_at: payday(3),
    };
    assert_eq!(b.mail().last(), Some(&letter));
    // Ganz nachgezahlt beginnt die Frist von vorn.
    b.set_funds(Money(200_000));
    b.until(payday(1) + SimTime::TICKS_PER_DAY + 1);
    assert_eq!(b.house().overdue_since, None);
    b.set_funds(Money::ZERO);
    b.until(payday(4));
    assert_eq!(b.house().overdue_since, Some(payday(2)));
    b.until(payday(4) + 1);
    assert!(b.sim.player_house().is_none());
    b.conserved();
}

/// Über das, was vor dem Kauf kaputt und gemeldet war, entscheidet der Spieler, auch wenn die
/// Frist des Verkäufers noch läuft: Von selbst bestellt niemand (Notiz 0097). Einen Auftrag, den
/// der Verkäufer schon vergeben hat, zahlt der Verkäufer.
#[test]
fn maengel_gehen_ueber() {
    let registry = registry();
    let mut b = buyer(&registry, DUE_NOW.cents() + 50_000);
    // Um 14:00 gemeldet, am Mittwoch um 10:00 vergeben: kurz vor dem Kauf.
    b.until(SimTime::at(1, 14, 0));
    let ordered = b.break_and_report("c_flat_1_radiator");
    b.until(SimTime::at(2, 10, 30));
    let order = |b: &Buyer, defect: DefectId| {
        let defects = b.sim.world().resource::<Defects>();
        let job = defects.open.get(&defect)?.job?;
        let jobs = &b.sim.world().resource::<CraftJobs>().active;
        Some(jobs[&job].payer.clone())
    };
    let paid = |b: &Buyer, account: &AccountId| {
        let counters = &b.sim.world().resource::<CraftJobs>().counters;
        counters.cost_by_payer.get(account).copied()
    };
    assert_eq!(order(&b, ordered), Some(seller()));
    let open = b.break_and_report("c_flat_2_stove");
    stand_in(&mut b.sim, "agency_office");
    b.sim.step();
    b.buy();
    let me = b.account();
    let owner = b.sim.world().resource::<Defects>().open[&open]
        .owner
        .clone();
    assert_eq!(owner, Some(me.clone()));
    // Die 20 Stunden des Verkäufers sind um.
    b.until(SimTime::at(3, 11, 0));
    assert_eq!(order(&b, open), None);
    let intent = Intent::DecideRepair {
        object: object_id("mini", "c_flat_2_stove"),
        by: RepairBy::Craftsman,
    };
    b.sim.push_intent(b.sim.now(), intent).unwrap();
    b.sim.step();
    assert_eq!(order(&b, open), Some(me.clone()));
    b.until(SimTime::at(6, 0, 0));
    let defects = b.sim.world().resource::<Defects>();
    assert!(!defects.open.contains_key(&open) && !defects.open.contains_key(&ordered));
    // Anfahrt 35 €, Heizung 45 und Herd 60 Minuten zu 48 €, Ersatzteil 8 €.
    assert_eq!(paid(&b, &seller()), Some(Money(7_900)));
    assert_eq!(paid(&b, &me), Some(Money(9_100)));
    b.conserved();
}

/// In seinem Haus gibt es keinen Gelegenheitsjob: Er zahlte sich selbst. Einen angenommenen
/// beendet der Kauf, und der Spieler entscheidet neu.
#[test]
fn kein_lohn_im_eigenen_haus() {
    let registry = registry();
    let mut b = buyer(&registry, DUE_NOW.cents() + 50_000);
    // Um 14:00 gemeldet: Bis zum Mittwoch um 10:00 ist nichts vergeben, der Job hängt aus.
    b.until(SimTime::at(1, 14, 0));
    let defect = b.break_and_report("c_flat_1_faucet");
    b.until(SimTime::at(2, 9, 30));
    let posted = |b: &Buyer| b.sim.world().resource::<GigBoard>().repair;
    assert_eq!(posted(&b), Some(defect));
    stand_in(&mut b.sim, "community_hall");
    b.sim.step();
    let intent = Intent::ChooseInteraction {
        object: object_id("mini", "community_board"),
        interaction: "gig.take_repair".into(),
    };
    b.sim.push_intent(b.sim.now(), intent).unwrap();
    b.sim.step();
    while b.busy() {
        b.sim.step();
    }
    let taken = |b: &Buyer| b.sim.world().resource::<GigBoard>().taken;
    assert_eq!(taken(&b), Some(GigKind::Repair));
    stand_in(&mut b.sim, "agency_office");
    b.sim.step();
    b.buy();
    assert_eq!(taken(&b), None);
    b.until(SimTime::at(2, 12, 0));
    let mine = b.sim.player_house_defects();
    assert!(matches!(
        mine[..],
        [HouseDefect {
            state: RepairState::Open { .. },
            ..
        }]
    ));
    // Ein neuer Mangel dort hängt am nächsten Morgen nicht aus.
    b.break_and_report("c_flat_2_faucet");
    b.until(SimTime::at(3, 4, 5));
    assert_eq!(posted(&b), None);
    b.conserved();
}

/// Verlässt der Spieler das Viertel, gehört das Haus wieder dem Verkäufer.
#[test]
fn ohne_spieler_hat_das_haus_wieder_einen_eigentuemer() {
    let registry = registry();
    let mut b = landlord(&registry, 20_000);
    let (id, me) = (b.sim.player().unwrap(), b.account());
    assert!(b.sim.despawn_agent(id));
    assert!(b.landlords().values().all(|l| *l != me));
    assert!(b.sim.player_house().is_none());
    b.until(payday(1) + 1);
    b.conserved();
}

/// Der Ereignissprung rechnet dasselbe wie jeder Tick, vom Angebot bis zur Rückgabe.
#[test]
fn ereignissprung_gleich() {
    let mut registry = registry();
    registry.balance.estate.weekly_rate = Money(150_000);
    registry.balance.estate.max_open_rates = 1;
    let run = |fast: bool| {
        let mut b = buyer(&registry, DUE_NOW.cents());
        b.buy();
        let mut hashes = vec![b.sim.state_hash()];
        for at in [SimTime::at(3, 0, 0), payday(1), payday(1) + 1] {
            b.sim.run_until(at, fast);
            hashes.push(b.sim.state_hash());
        }
        assert!(b.sim.player_house().is_none());
        hashes
    };
    assert_eq!(run(true), run(false));
}

/// Ohne Angebot steht nichts im Hash, jedes Feld danach schon.
#[test]
fn hash_zaehlt_alles() {
    let hash = |estate: &Estate| {
        let mut h = StateHasher::default();
        estate.hash_into(&mut h);
        h.finish()
    };
    assert_eq!(hash(&Estate::default()), StateHasher::default().finish());
    let base = House {
        building: "mini/house_c".into(),
        owner: HouseholdId(1),
        seller: seller(),
        since: SimTime(1),
        weekly_rate: Money(1),
        weekly_tax: Money(2),
        debt: Money(3),
        open_rates: Money(4),
        open_tax: Money(5),
        overdue_since: None,
        own_repair: None,
        seen: BTreeSet::new(),
    };
    let edits: [fn(&mut House); 12] = [
        |h| h.building.push('x'),
        |h| h.owner = HouseholdId(2),
        |h| h.seller = AccountId::owner("mini", "landlord_a"),
        |h| h.since = SimTime(2),
        |h| h.weekly_rate = Money(9),
        |h| h.weekly_tax = Money(9),
        |h| h.debt = Money(9),
        |h| h.open_rates = Money(9),
        |h| h.open_tax = Money(9),
        |h| h.overdue_since = Some(SimTime(9)),
        |h| h.own_repair = Some(DefectId(0)),
        |h| _ = h.seen.insert(DefectId(0)),
    ];
    let with = |house: House| Estate {
        listed: None,
        house: Some(house),
        bills: BTreeMap::new(),
    };
    let listed = Estate {
        listed: Some(SimTime(3)),
        house: None,
        bills: BTreeMap::new(),
    };
    let mut seen = BTreeSet::from([hash(&listed), hash(&with(base.clone()))]);
    for edit in edits {
        let mut house = base.clone();
        edit(&mut house);
        assert!(seen.insert(hash(&with(house))));
    }
    assert_eq!(seen.len(), 14);
}

/// Der Aushang zählt ohne Spieler nicht zum Zustand.
#[test]
fn aushang_nur_mit_spieler() {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let board = object_id("mini", BOARD);
    let hash = sim.state_hash();
    let entity = sim.world().resource::<ObjectIndex>().0[&board];
    let mut state = sim
        .world_mut()
        .get_mut::<crate::objects::ObjectState>(entity)
        .unwrap();
    state.condition_milli = 1;
    assert_eq!(sim.state_hash(), hash);
    sim.run_until(SimTime::at(1, 0, 0), true);
    assert_eq!(sim.house_offer(), None);
    assert_eq!(sim.world().resource::<Estate>(), &Estate::default());
}
