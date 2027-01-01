//! Abnahme #79: Räumen. Die Welt ist leer, damit niemand einen
//! vergessenen Gegenstand heimholt.

use super::*;
use crate::economy::AccountId;
use crate::goods::loose::public_count;
use crate::goods::{CreateReason, Item, ItemClaims, ItemStatus};
use crate::reservations::Reservations;
use crate::scheduler::PERIODIC_TICKS;
use crate::test_support::{DISTRICT, place, registry};
use crate::world::SimWorld;
use city_content::Registry;
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId, Weekday};
use std::path::Path;

const DAY: u64 = SimTime::TICKS_PER_DAY;

/// Die elf Außenzonen von `mini`.
const OUTDOOR: [&str; 11] = [
    "backyard",
    "backyard_east",
    "sidewalk_a",
    "sidewalk_b",
    "sidewalk_c",
    "main_street_west",
    "main_street",
    "main_street_east",
    "sidewalk_d",
    "sidewalk_e",
    "tram_stop",
];

struct Site(SimWorld);

impl Site {
    fn new() -> Self {
        Self(SimWorld::new(3, &registry()))
    }

    /// Das Testviertel mit verschlossener Straße: eine Außenzone, die nicht
    /// öffentlich ist.
    fn with_locked_street() -> Self {
        let zone = "            kind: Street,\n";
        let district = DISTRICT
            .replace("ai_test", "locked_test")
            .replace(zone, &format!("{zone}            access: Locked,\n"));
        assert_ne!(district, DISTRICT.replace("ai_test", "locked_test"));
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let mut reg = Registry::load_dir(content).unwrap();
        reg.load_district_str(&district).unwrap();
        Self(SimWorld::new(3, &reg))
    }

    fn place(&self, key: &str) -> PlaceId {
        place(&self.0, key)
    }

    fn drop(&mut self, owned: bool, key: &str, since: SimTime) -> ItemId {
        let owner = owned.then_some(AccountId::Household(HouseholdId(1)));
        let at = self.place(key);
        self.0.place_loose_for_test("snack", owner, at, since)
    }

    fn items(&self) -> &Items {
        self.0.world().resource::<Items>()
    }

    fn count(&self, key: &str) -> usize {
        self.items().loose_in(self.place(key)).count()
    }

    /// `Some(true)`: hat einen Eigentümer; `None`: weg.
    fn owned(&self, id: ItemId) -> Option<bool> {
        self.items().get(id).map(|i| i.owner.is_some())
    }

    fn disposed(&self) -> u64 {
        let key = ("snack".to_owned(), DepartReason::Disposal);
        let departed = &self.items().counters().departed;
        departed.get(&key).copied().unwrap_or(0)
    }

    /// Die Reinigung am Tag `day` allein, ohne die übrige Simulation.
    fn clean(&mut self, day: u64) {
        let world = self.0.world_mut();
        world.resource_mut::<Clock>().now = SimTime::at(day, 4, 0);
        city_cleaning(world);
        assert!(self.items().check_invariants());
        assert_eq!(self.items().conservation_gap("snack"), 0);
    }

    fn limit(&mut self, room: u32, total: u32) {
        let mut rules = self.0.world_mut().resource_mut::<ItemRules>();
        rules.0.max_loose_public_room = room;
        rules.0.max_loose_public_total = total;
    }

    fn reserve(&mut self, agent: u32, item: ItemId) {
        let mut reservations = self.0.world_mut().resource_mut::<Reservations>();
        let now = SimTime(0);
        reservations.reserve(AgentId(agent), item, now).unwrap();
    }

    fn release(&mut self, agent: u32) {
        let mut reservations = self.0.world_mut().resource_mut::<Reservations>();
        reservations.release(AgentId(agent)).unwrap();
    }
}

#[test]
fn cleaning_tick_is_periodic() {
    assert!(PERIODIC_TICKS.contains(&(DAY, CLEANING_TICK_OF_DAY)));
    assert_eq!(SimTime::at(2, 4, 0).tick_of_day(), CLEANING_TICK_OF_DAY);
}

/// Eigenes auf der Straße: an Tag 3 genau um 04:00 herrenlos, an Tag 4 genau
/// um 04:00 weg, beide Male nicht einen Tick früher oder später. Die Frist
/// zählt ab dem Ablegen und gilt einschließlich.
#[test]
fn own_item_expires_then_is_cleared() {
    let mut site = Site::new();
    let start = SimTime(0);
    let own = site.drop(true, "main_street", start);
    // Auf den Tick genau drei Tage vor der Reinigung, und einen zu spät.
    let exact = site.drop(true, "main_street", SimTime::at(0, 4, 0));
    let late = site.drop(true, "main_street", SimTime::at(0, 4, 0) + 1);
    let ownerless = site.drop(false, "main_street", start);
    // Drinnen verliert Eigenes den Eigentümer und bleibt liegen, in der
    // Wohnung bleibt alles, wie es ist.
    let shop = site.drop(true, "kiosk_shop", start);
    let shop_ownerless = site.drop(false, "kiosk_shop", start);
    let home = site.drop(true, "a_flat_1_living", start);
    let home_ownerless = site.drop(false, "a_flat_1_living", start);
    let all = [
        own,
        exact,
        late,
        ownerless,
        shop,
        shop_ownerless,
        home,
        home_ownerless,
    ];
    let state = |site: &Site| all.map(|id| site.owned(id));
    let before: Vec<Item> = all
        .iter()
        .map(|&id| site.items().get(id).unwrap().clone())
        .collect();

    let (mine, free) = (Some(true), Some(false));
    let day_0 = [mine, mine, mine, free, mine, free, mine, free];
    let day_3 = [free, free, mine, None, free, free, mine, free];
    let day_4 = [None, None, free, None, free, free, mine, free];
    let day_5 = [None, None, None, None, free, free, mine, free];
    let mut last = day_0;
    for (day, expected, disposed) in [(3, day_3, 1), (4, day_4, 3), (5, day_5, 4)] {
        let at = SimTime::at(day, 4, 0);
        site.0.run_until(at, true);
        assert_eq!(state(&site), last, "vor 04:00 an Tag {day}");
        site.0.step();
        assert_eq!(site.0.now(), at + 1);
        assert_eq!(state(&site), expected, "um 04:00 an Tag {day}");
        assert_eq!(site.disposed(), disposed);
        last = expected;
    }
    // Lange danach liegt drinnen noch alles; nur der Eigentümer wechselt.
    site.0.run_until(SimTime::at(12, 0, 0), true);
    assert_eq!(state(&site), day_5);
    for (&id, before) in all.iter().zip(before).filter(|(id, _)| **id >= shop) {
        let owner = before.owner.clone().filter(|_| id != shop);
        assert_eq!(*site.items().get(id).unwrap(), Item { owner, ..before });
    }
    assert_eq!(site.items().conservation_gap("snack"), 0);
}

/// Die ausgelieferten Grenzen: 40 je öffentlichem Raum, 400 in allen
/// zusammen. Private Räume räumt die Stadtreinigung nie.
#[test]
fn limits_hold() {
    let mut site = Site::new();
    let mut n = 0;
    for key in OUTDOOR
        .into_iter()
        .chain(["bakery_shop", "a_flat_1_living"])
    {
        for _ in 0..45 {
            // Noch lange nicht verfallen.
            site.drop(false, key, SimTime(n));
            n += 1;
        }
    }
    assert_eq!(public_count(site.0.world()), 12 * 45);
    site.clean(1);
    assert_eq!(public_count(site.0.world()), 400);
    assert_eq!(site.disposed(), 12 * 45 - 400);
    assert_eq!(site.count("a_flat_1_living"), 45);
    // Je Raum bleiben 40; die 80 über 400 sind die ältesten, also die ersten
    // zwei Zonen.
    let counts = OUTDOOR.map(|key| site.count(key));
    assert_eq!(counts, [0, 0, 40, 40, 40, 40, 40, 40, 40, 40, 40]);
    assert_eq!(site.count("bakery_shop"), 40);
    // An der Grenze ändert sich nichts mehr.
    let items = site.items().clone();
    site.clean(2);
    assert_eq!(*site.items(), items);
}

/// Eigenes über der Grenze bleibt, bis die Räumfrist es herrenlos macht; es
/// zählt aber mit und verdrängt Herrenloses.
#[test]
fn own_surplus_waits_for_the_deadline() {
    let mut site = Site::new();
    site.limit(3, 4);
    let own: Vec<ItemId> = (0..5)
        .map(|t| site.drop(true, "main_street", SimTime(t)))
        .collect();
    let ownerless = site.drop(false, "main_street", SimTime(9));
    let elsewhere = site.drop(false, "sidewalk_a", SimTime(9));
    site.clean(1);
    assert_eq!(site.owned(ownerless), None);
    assert_eq!(site.owned(elsewhere), None);
    let state = |site: &Site| -> Vec<Option<bool>> { own.iter().map(|&i| site.owned(i)).collect() };
    assert_eq!(state(&site), [Some(true); 5]);
    site.clean(3);
    assert_eq!(state(&site), [Some(false); 5]);
    site.clean(4);
    assert_eq!(state(&site), [None; 5]);
}

/// Über der Grenze gehen die ältesten zuerst, bei Gleichstand die kleinere
/// ID, erst je Raum, dann über alle Räume.
#[test]
fn cleaning_removes_oldest_first() {
    let mut site = Site::new();
    site.limit(3, 4);
    // Die ID-Reihenfolge ist absichtlich nicht die Reihenfolge des Alters.
    let street = [50, 20, 40, 20, 30].map(|t| site.drop(false, "main_street", SimTime(t)));
    let walk = [45, 10, 60].map(|t| site.drop(false, "sidewalk_a", SimTime(t)));
    site.clean(1);
    // Je Raum: Auf der Straße gehen die beiden mit 20. Zusammen sind es dann
    // 6; die ältesten zwei sind 10 (Gehweg) und 30 (Straße).
    let left = |site: &Site, ids: &[ItemId]| -> Vec<bool> {
        ids.iter().map(|&id| site.owned(id).is_some()).collect()
    };
    assert_eq!(left(&site, &street), [true, false, true, false, false]);
    assert_eq!(left(&site, &walk), [true, false, true]);

    let mut site = Site::new();
    site.limit(1, 4);
    let same = [7, 7, 7].map(|t| site.drop(false, "main_street", SimTime(t)));
    site.clean(1);
    assert_eq!(left(&site, &same), [false, false, true]);
}

/// Was gerade jemand holt, bleibt unberührt und kommt am nächsten Tag dran.
/// Über der Grenze geht an seiner Stelle der nächstälteste.
#[test]
fn reserved_item_is_skipped() {
    let mut site = Site::new();
    let start = SimTime(0);
    let ownerless = site.drop(false, "main_street", start);
    let own = site.drop(true, "main_street", start);
    site.reserve(1, ownerless);
    site.reserve(2, own);
    site.clean(3);
    assert_eq!(site.owned(ownerless), Some(false));
    assert_eq!(site.owned(own), Some(true));
    site.release(1);
    site.release(2);
    site.clean(4);
    assert_eq!(site.owned(ownerless), None);
    assert_eq!(site.owned(own), Some(false));

    let mut site = Site::new();
    site.limit(2, 3);
    let ids = [1, 2, 3].map(|t| site.drop(false, "main_street", SimTime(t)));
    let other = [4, 5].map(|t| site.drop(false, "sidewalk_a", SimTime(t)));
    site.reserve(1, ids[0]);
    site.clean(1);
    // Im Raum geht 2 statt 1, über alle Räume dann 3.
    let all = [ids[0], ids[1], ids[2], other[0], other[1]];
    let left = all.map(|id| site.owned(id).is_some());
    assert_eq!(left, [true, false, false, true, true]);
}

/// In einer Außenzone, die nicht öffentlich ist, räumt die Reinigung
/// Herrenloses nach der Frist. Eigentum und Obergrenzen gelten dort nicht.
#[test]
fn private_outdoor_zone_is_cleared_without_limits() {
    let mut site = Site::with_locked_street();
    site.limit(1, 1);
    let start = SimTime(0);
    let own = site.drop(true, "street_main", start);
    let old = site.drop(false, "street_main", start);
    let fresh = [1, 2].map(|_| site.drop(false, "street_main", SimTime::at(2, 0, 0)));
    assert_eq!(public_count(site.0.world()), 0);
    site.clean(3);
    assert_eq!(site.owned(old), None);
    assert_eq!(site.owned(own), Some(true));
    assert_eq!(fresh.map(|id| site.owned(id)), [Some(false); 2]);
    assert_eq!(site.disposed(), 1);
}

/// Außerhalb von 04:00 geschieht nichts, auch über Frist und Grenze.
#[test]
fn cleaning_only_at_four() {
    let mut site = Site::new();
    site.limit(1, 1);
    for owned in [true, false, false] {
        site.drop(owned, "main_street", SimTime(0));
    }
    let items = site.items().clone();
    for at in [
        SimTime::at(5, 3, 59),
        SimTime::at(5, 4, 0) + 1,
        SimTime::at(5, 16, 0),
    ] {
        let world = site.0.world_mut();
        world.resource_mut::<Clock>().now = at;
        city_cleaning(world);
        assert_eq!(*site.items(), items, "{at}");
    }
}

/// Mülleimer auf der Straße und Pfandautomat im Kiosk.
const BIN: ObjectId = ObjectId(1);
const MACHINE: ObjectId = ObjectId(2);

impl Site {
    fn with_bin() -> Self {
        let mut site = Self::new();
        for (id, ty, key) in [
            (BIN, "trash_bin", "main_street"),
            (MACHINE, "deposit_machine", "kiosk_shop"),
        ] {
            let at = site.place(key);
            site.0.spawn_object(id, ty, at).unwrap();
        }
        site
    }

    fn put(&mut self, owner: Option<AccountId>, object: ObjectId) -> ItemId {
        let create = ItemChange::Create {
            good: "beer_empty".into(),
            qty: 1,
            owner,
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object },
            reason: CreateReason::Remains,
        };
        let mut items = self.0.world_mut().resource_mut::<Items>();
        items.apply(&[create]).unwrap().ids[0]
    }

    fn thrown_away(&self) -> u64 {
        let key = ("beer_empty".to_owned(), DepartReason::Disposal);
        let departed = &self.items().counters().departed;
        departed.get(&key).copied().unwrap_or(0)
    }
}

/// Montag, Mittwoch und Freitag um 04:00 sind die Mülleimer leer, an den
/// übrigen Tagen bleibt alles. Der Automat des Kiosks ist kein Mülleimer.
#[test]
fn bins_are_emptied_on_their_days() {
    let mut site = Site::with_bin();
    let kiosk = AccountId::business("mini", "kiosk");
    let inside = site.put(Some(kiosk), MACHINE);
    let mut emptied = 0;
    for day in 0..14 {
        let bottles = [(); 2].map(|()| site.put(None, BIN));
        site.clean(day);
        let left = site.items().in_object(BIN).count();
        if [0, 2, 4].contains(&(day % 7)) {
            assert_eq!(left, 0, "Tag {day}");
            assert_eq!(site.owned(bottles[0]), None);
        } else {
            assert!(left >= 2, "Tag {day}");
        }
        emptied += u64::from(left == 0);
        assert_eq!(site.owned(inside), Some(true));
    }
    assert_eq!(emptied, 6);
    // Samstag und Sonntag der zweiten Woche liegen noch da.
    assert_eq!(site.thrown_away(), 2 * 14 - 4);

    let mut rules = site.0.world_mut().resource_mut::<ItemRules>();
    rules.0.bin_days = vec![Weekday::Sunday];
    site.clean(14);
    assert_eq!(site.thrown_away(), 2 * 14 - 4);
    site.clean(20);
    assert_eq!(site.items().in_object(BIN).count(), 0);
    site.put(None, BIN);
    let mut rules = site.0.world_mut().resource_mut::<ItemRules>();
    rules.0.bin_days.clear();
    for day in 21..28 {
        site.clean(day);
    }
    assert_eq!(site.items().in_object(BIN).count(), 1);
}

/// Was jemand gerade herausholt oder beansprucht, bleibt bis zum nächsten
/// Leerungstag.
#[test]
fn locked_bin_contents_are_skipped() {
    let mut site = Site::with_bin();
    let [free, reserved, claimed] = [(); 3].map(|()| site.put(None, BIN));
    site.reserve(1, reserved);
    let mut claims = site.0.world_mut().resource_mut::<ItemClaims>();
    claims.claim(AgentId(2), vec![claimed], SimTime(0));
    site.clean(0);
    let owned = |site: &Site| [free, reserved, claimed].map(|id| site.owned(id));
    assert_eq!(owned(&site), [None, Some(false), Some(false)]);
    site.release(1);
    let mut claims = site.0.world_mut().resource_mut::<ItemClaims>();
    claims.release(AgentId(2)).unwrap();
    site.clean(1);
    assert_eq!(owned(&site), [None, Some(false), Some(false)]);
    site.clean(2);
    assert_eq!(owned(&site), [None; 3]);
}

/// Eine Woche `mini` mit Leergut in allen Mülleimern: derselbe Zustand mit und
/// ohne Ereignissprung, auch über die Leerungstage. Kein Bewohner rührt es an.
#[test]
fn emptying_days_match_on_the_fast_path() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut reg = Registry::load_dir(content).unwrap();
    // Nur, was der Test einwirft, und niemand holt es heraus.
    crate::test_support::without_collector(&mut reg);
    reg.balance.businesses.walk_in_drinks.clear();
    reg.tasks.remove("kiosk.buy_drink").unwrap();
    let mut worlds = [(); 2].map(|()| {
        let mut sim = SimWorld::new(5, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        Site(sim)
    });
    let bins = ["a", "b", "c", "d", "e", "tram"];
    let bins = bins.map(|key| crate::population::object_id("mini", &format!("trash_bin_{key}")));
    let mut thrown_away = 0;
    for day in 0..5 {
        // Ein Tick vor und nach der Leerung.
        let four = SimTime::at(day, 4, 0);
        for site in &mut worlds {
            for bin in bins {
                site.put(None, bin);
            }
        }
        let left = |site: &Site| {
            let in_bin = |&bin: &ObjectId| site.items().in_object(bin).count();
            bins.iter().map(in_bin).sum::<usize>()
        };
        let filled = left(&worlds[0]);
        for (until, expected) in [
            (four, filled),
            (four + 1, if day % 2 == 0 { 0 } else { filled }),
            (
                SimTime::at(day + 1, 0, 0),
                if day % 2 == 0 { 0 } else { filled },
            ),
        ] {
            let [fast, full] = &mut worlds;
            fast.0.run_until(until, true);
            full.0.run_until(until, false);
            assert_eq!(left(fast), expected, "{until}");
            assert_eq!(fast.0.state_hash(), full.0.state_hash(), "{until}");
        }
        if day % 2 == 0 {
            thrown_away += filled as u64;
        }
        assert_eq!(worlds[0].thrown_away(), thrown_away);
    }
}
