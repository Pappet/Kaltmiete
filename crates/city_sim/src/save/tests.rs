//! Rundreisen durch den Speicherstand in der Simulation. Ganze Szenarien prüft
//! `city_headless/tests/speicherstand.rs`.

use super::*;
use crate::AbortReason;
use crate::business::{BusinessCatalog, BusinessSchedule, CustomerHoursView, WindowPhase};
use crate::craft::{JobOrigin, OrderRequest, place_order};
use crate::economy::AccountId;
use crate::execution::{BeginOutcome, TaskPhase};
use crate::goods::{
    CarrySlot, CreateReason, DepartReason, ItemChange, ItemLocation, ItemStatus, LoosePose,
};
use crate::maintenance::WearSlots;
use crate::objects::ObjectsByPlace;
use crate::player::PlayerEventKind;
use crate::player::autopilot::Autopilot;
use crate::player::till::{Serving, Till};
use crate::population::object_id;
use crate::reservations::ReservationKey;
use crate::tasks::Binding;
use crate::test_support::{give_role, place};
use city_content::ContainerDef;
use city_core::{HouseholdId, Intent, Money, TimeScale, Vec3};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

mod deposit;
mod pub_guest;
mod status;
mod substitute;

fn content_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

pub(super) fn mini() -> (Registry, SimWorld) {
    let registry = Registry::load_dir(content_dir()).unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    (registry, sim)
}

fn spawn_player(registry: &Registry, sim: &mut SimWorld) -> AgentId {
    let start = city_content::PlayerStartDef::default();
    sim.spawn_player(registry, "mini", &start).unwrap()
}

/// Lose Gegenstände, wo Bewohner vorbeikommen, je Haushalt: Werkzeug, das nur in
/// die Hand passt, im Kiosk; Brot in der Bäckerei; Herrenloses an der Haltestelle.
/// Liefert das Werkzeug.
fn litter(sim: &mut SimWorld) -> Vec<ItemId> {
    let mut tools = Vec::new();
    let homes = &sim.world().resource::<Households>().0;
    let homes: Vec<HouseholdId> = homes.keys().copied().collect();
    for (good, key, owned) in [
        ("tools", "kiosk_shop", true),
        ("bread", "bakery_shop", true),
        ("snack", "tram_stop", false),
    ] {
        let at = place(sim, key);
        for &id in &homes {
            let owner = owned.then_some(AccountId::Household(id));
            let item = sim.place_loose_for_test(good, owner, at, sim.now());
            if good == "tools" {
                tools.push(item);
            }
        }
    }
    // Eines gedreht, wie nach echtem Ablegen.
    let street = place(sim, "main_street");
    let straight = sim.place_loose_for_test("snack", None, street, sim.now());
    let mut items = sim.world_mut().resource_mut::<Items>();
    let ItemLocation::Loose { room, pose, since } = items.get(straight).unwrap().location else {
        panic!("liegt nicht lose");
    };
    let pose = LoosePose {
        yaw_deg: 90,
        ..pose
    };
    let turned = ItemChange::Create {
        good: "snack".into(),
        qty: 1,
        owner: None,
        status: ItemStatus::Owned,
        at: ItemLocation::Loose { room, pose, since },
        reason: CreateReason::Initial,
    };
    items.apply(&[turned]).unwrap();
    tools
}

/// Der Pfandautomat ist voll, wie nach vielen Rückgaben seit der letzten Lieferung.
fn fill_machine(sim: &mut SimWorld) {
    let machine = object_id("mini", "kiosk_deposit_machine");
    let world = sim.world_mut();
    let fill = ItemChange::Create {
        good: "beer_empty".into(),
        qty: 200,
        owner: Some(AccountId::business("mini", "kiosk")),
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: machine },
        reason: CreateReason::Remains,
    };
    world
        .resource_mut::<Items>()
        .apply(&[fill])
        .expect("Platz im Automaten");
    let entity = world.resource::<ObjectIndex>().0[&machine];
    let mut state = world.get_mut::<ObjectState>(entity).unwrap();
    state.set_flag(crate::objects::FULL_FLAG, true);
}

const BIN: &str = "trash_bin_b";

/// `n` weggeworfene Flaschen im Mülleimer [`BIN`].
fn fill_bin(sim: &mut SimWorld, n: usize) -> Vec<ItemId> {
    let bottle = ItemChange::Create {
        good: "beer_empty".into(),
        qty: 1,
        owner: None,
        status: ItemStatus::Owned,
        at: ItemLocation::InObject {
            object: object_id("mini", BIN),
        },
        reason: CreateReason::Remains,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&vec![bottle; n]).unwrap().ids
}

/// Ein Bewohner aus `b_flat_5` durchsucht den Mülleimer [`BIN`]. Von selbst tut
/// das noch niemand.
fn start_search(sim: &mut SimWorld) -> AgentId {
    start_on_sidewalk(sim, "trash_bin.search", BIN)
}

/// Ein Bewohner aus `b_flat_5` steht auf `sidewalk_b` und beginnt `interaction`
/// am Objekt `key`.
fn start_on_sidewalk(sim: &mut SimWorld, interaction: &str, key: &str) -> AgentId {
    let id = member(sim, "b_flat_5", 0);
    let object = Binding::Object(object_id("mini", key));
    begin_on_sidewalk(sim, id, interaction, ("object", object));
    id
}

fn member(sim: &SimWorld, unit: &str, index: usize) -> AgentId {
    let homes = &sim.world().resource::<Households>().0;
    let household = homes.values().find(|h| h.unit == unit).unwrap();
    household.members[index]
}

/// `id` beginnt auf `sidewalk_b` die Runde des Flaschensammlers.
fn start_round(sim: &mut SimWorld, id: AgentId) {
    let zone = Binding::Place(place(sim, "sidewalk_b"));
    begin_on_sidewalk(sim, id, "deposit.collect_round", ("zone", zone));
}

/// `id` steht auf `sidewalk_b` und beginnt dort `task`.
fn begin_on_sidewalk(sim: &mut SimWorld, id: AgentId, task: &str, binding: (&str, Binding)) {
    let at = place(sim, "sidewalk_b");
    let until = sim.now() + SimTime::TICKS_PER_HOUR;
    assert!(sim.park_agent_for_test(id, at, until));
    let world = sim.world_mut();
    let entity = world.resource::<AgentIndex>().0[&id];
    let choice = crate::execution::TaskChoice {
        task_id: task.into(),
        bindings: BTreeMap::from([(binding.0.to_owned(), binding.1)]),
        first_target: None,
    };
    let access = crate::ai::agent_access(world, entity);
    let outcome = crate::execution::begin_task(world, id, entity, choice, &access);
    assert!(
        matches!(outcome, BeginOutcome::Interacting { .. }),
        "{outcome:?}"
    );
}

/// Zwei Spieltage mit Ausfällen, kranken Bäckern und losen Gegenständen, dazu der
/// Spieler, jemand am Mülleimer und jemand auf der Flaschenrunde: Danach hat die
/// Welt jede Komponente gesehen.
pub(super) fn busy_days(registry: &Registry, sim: &mut SimWorld) {
    spawn_player(registry, sim);
    litter(sim);
    // Der letzte ist in der Wohnung des Spielers und füllt sein Postfach.
    for key in [
        "a_flat_1_radiator",
        "a_flat_1_faucet",
        "b_flat_5_bed_1",
        "a_flat_2_faucet",
    ] {
        assert!(sim.fail_object_for_test(object_id("mini", key)));
    }
    sim.run_until(SimTime::at(1, 0, 0), true);
    status::catch_cold(sim, "baker", 0.9);
    sim.run_until(SimTime::at(2, 0, 0), true);
    fill_machine(sim);
    fill_bin(sim, 3);
    start_search(sim);
    let second = member(sim, "b_flat_5", 1);
    start_round(sim, second);
    assert_eq!(sim.player_unread(), 1, "das Postfach ist nicht leer");
    // Direkt gesetzt: Ein eigener Tick brächte `start_round` durcheinander.
    sim.world_mut().resource_mut::<crate::player::Lapse>().0 = Some(crate::player::ActiveLapse {
        since: SimTime::at(1, 0, 0),
        until: Some(SimTime::at(3, 0, 0)),
        next_message: 1,
        critical: BTreeSet::from(["thirst".to_owned()]),
        task: None,
        shift: Some(SimTime::at(2, 7, 0)),
    });
    // Ein abgeschlossener und ein laufender Rückblick, beide mit Buchungen.
    let household = sim.player_household().unwrap();
    let account = crate::economy::AccountId::Household(household);
    crate::test_support::credit(sim, &account, Money(300));
    crate::player::recap::close(sim.world_mut(), household, SimTime::at(1, 7, 0));
    crate::test_support::debit(sim, &account, Money(200));
    // Ohne eigenen Tick, damit alles andere bleibt, wie es ist.
    sim.world_mut().resource_mut::<SimInputs>().autopilot = true;
    crate::player::autopilot::engage(sim.world_mut());
    let player = {
        let id = sim.player().unwrap();
        sim.world().resource::<AgentIndex>().0[&id]
    };
    let mut till = Till::new(object_id("mini", "kiosk_counter_1"));
    till.serving = Some(Serving {
        since: SimTime::at(1, 9, 0),
        auto_end: SimTime(SimTime::at(1, 9, 0).ticks() + 100),
        active: true,
    });
    sim.world_mut().entity_mut(player).insert(till);
    let place = place(sim, "bakery_shop");
    let id = sim.player().unwrap();
    crate::player::job::start(sim.world_mut(), id, player, place);
    let now = sim.now();
    crate::player::gig::fill(sim.world_mut(), now);
    let bath = self::place(sim, "a_flat_2_bath");
    let lamp = crate::player::lamp::HandLamp {
        on: true,
        users: vec![id],
    };
    let mut lamps = sim.world_mut().resource_mut::<crate::player::HandLamps>();
    lamps.0.insert(bath, lamp);
    let home = self::place(sim, "a_flat_2_room");
    let mut doors = sim.world_mut().resource_mut::<crate::player::OpenDoors>();
    doors.0.insert((home, bath));
    // Fragt auch nach Körpern, die ohne Navigation nie entstehen.
    sim.state_hash();
}

fn bytes(sim: &SimWorld) -> Vec<u8> {
    rmp_serde::to_vec_named(&sim.snapshot()).unwrap()
}

/// Schreibt und liest den Stand als Bytes.
fn round_trip(sim: &SimWorld) -> SimState {
    rmp_serde::from_slice(&bytes(sim)).unwrap()
}

pub(super) fn reload(sim: &SimWorld, registry: &Registry) -> SimWorld {
    let (loaded, report) = SimWorld::restore(round_trip(sim), registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    loaded
}

/// Debug-Text ohne die Nummern der Entities: Die sind in jeder Welt andere.
fn without_entities(mut text: String) -> String {
    while let Some((before, rest)) = text.split_once("entity: ") {
        let after = rest.split_once(',').expect("es folgen Felder").1;
        text = format!("{before}{after}");
    }
    text
}

/// Jede gespeicherte und abgeleitete Ressource ist gleich, soweit sie nicht an
/// [`Entity`] hängt; dort zählen die stabilen IDs. Die Bytes sehen von den Indizes
/// nichts. Fehlt hier eine Ressource, sagt das der letzte Schritt.
fn same_indexes(a: &SimWorld, b: &SimWorld) {
    let (a, b) = (a.world(), b.world());
    super::classes::same_presence(a, b);
    let mut compared = BTreeSet::new();
    // Direkt oder über das, was ein Ausdruck aus der Ressource liest.
    macro_rules! same {
        ($($resource:ty),* $(,)?) => {$(same!($resource, |r| r);)*};
        ($resource:ty, |$r:ident| $view:expr) => {{
            let view = |world: &World| {
                let $r = world.get_resource::<$resource>();
                without_entities(format!("{:?}", $r.map(|$r| $view)))
            };
            assert_eq!(view(a), view(b));
            compared.insert(std::any::TypeId::of::<$resource>());
        }};
    }
    same!(
        Clock,
        WorldSeed,
        Districts,
        IntentQueue,
        SimInputs,
        WakeCounter
    );
    same!(PlaceLocks, Reservations, ItemClaims, Queues, Joints, Calls);
    same!(
        Households,
        HouseholdChores,
        Ledger,
        StandingOrders,
        BenefitStats,
        Contracts,
        crate::Departures,
        Satisfaction,
        Mailbox,
        crate::player::Lapse,
        crate::player::GigBoard,
        crate::player::Lodging,
        crate::player::Estate,
        crate::player::Letting,
        crate::player::HandLamps,
        crate::player::OpenDoors
    );
    same!(
        Items,
        Businesses,
        Defects,
        CraftJobs,
        CraftCatalog,
        UnitIndex
    );
    same!(
        crate::goods::ground::Ground,
        BusinessCatalog,
        OwnerDirectory,
        OwnerPolicies,
        AccountDirectory
    );
    same!(
        InteractionSchedule,
        DayPlanTracker,
        FullCount,
        BusinessStaff,
        WearSlots
    );
    same!(CustomerHoursView, BusinessSchedule, crate::player::Player);
    same!(WakeQueue, |r| r.saved());
    same!(Nav, |r| r.fingerprint());
    same!(RoomClimate, |r| (
        r.saved(),
        r.apartments().clone(),
        r.heater_ids()
    ));
    same!(AgentIndex, |r| r.0.keys().collect::<Vec<_>>());
    same!(ObjectIndex, |r| r.0.keys().collect::<Vec<_>>());
    same!(ObjectsByPlace, |r| {
        let ids =
            r.0.iter()
                .map(|(p, os)| (p, os.iter().map(|o| o.0).collect()));
        ids.collect::<Vec<(_, Vec<_>)>>()
    });
    super::classes::all_resources_compared(a, &compared);
    same_components(a, b);
}

/// Jede Komponente direkt verglichen, ohne den Weg über `snapshot`: Was dort
/// verloren ginge, fehlte in den Bytes beider Welten.
fn same_components(a: &World, b: &World) {
    fn text<C: Component + std::fmt::Debug>(world: &World, entity: Entity, out: &mut String) {
        out.push_str(&without_entities(format!("{:?}", world.get::<C>(entity))));
        out.push('\n');
    }
    macro_rules! all {
        ($world:ident, $entity:ident: $($component:ty),* $(,)?) => {{
            let mut out = String::new();
            $(text::<$component>($world, $entity, &mut out);)*
            out
        }};
    }
    let agent = |world: &World, entity: Entity| {
        let components = all!(world, entity:
            Agent, Needs, SimLod, WakeStats, Personality, PlayerControlled,
            crate::player::PlayerActivity, Autopilot, Role, DayPlans,
            Location, KnownPlaces, VisitedPlaces, Identity, HouseholdMember, CurrentTask, ActiveInteraction,
            TaskPenalties, Inbox, Interrupted, NeedModifiers, ClimateExposure, Body,
            CarryCapacity,
            StatusEffects, SickLeave,
        );
        let rng = &world.get::<AgentRng>(entity).unwrap().0;
        (components, rng.clone())
    };
    let object = |world: &World, entity: Entity| {
        let ObjectState {
            values,
            occupied_slots,
            condition_milli,
            wear_rng,
        } = world.get::<ObjectState>(entity).unwrap().clone();
        let smart = all!(world, entity: SmartObject);
        (smart, values, occupied_slots, condition_milli, wear_rng)
    };
    let agents = |w: &World| -> Vec<_> {
        let index = &w.resource::<AgentIndex>().0;
        index.values().map(|&e| agent(w, e)).collect()
    };
    let objects = |w: &World| -> Vec<_> {
        let index = &w.resource::<ObjectIndex>().0;
        index.values().map(|&e| object(w, e)).collect()
    };
    for (a, b) in agents(a).iter().zip(&agents(b)) {
        assert_eq!(a.0, b.0);
        assert!(a.1 == b.1, "Zufall: {}", a.0);
    }
    for (a, b) in objects(a).iter().zip(&objects(b)) {
        assert!(a == b, "{} / {}", a.0, b.0);
    }
}

/// Nach dem Laden sind Hash, Bytes und alle Indizes gleich, zu jeder halben
/// Stunde eines Tages mit Ausfällen, und der Weiterlauf bleibt bitgleich.
#[test]
fn reload_changes_nothing() {
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    litter(&mut sim);
    for key in ["a_flat_1_radiator", "a_flat_1_faucet", "b_flat_5_bed_1"] {
        assert!(sim.fail_object_for_test(object_id("mini", key)));
    }
    let mut loaded = reload(&sim, &registry);
    for step in 1..=48 {
        // Krumme Ticks, nie auf einem periodischen Takt.
        let t = SimTime(step * 3_607);
        sim.run_until(t, true);
        loaded.run_until(t, step % 4 == 0);
        assert_eq!(loaded.state_hash(), sim.state_hash(), "{t}");
        assert!(bytes(&loaded) == bytes(&sim), "Bytes bei {t}");
        loaded = reload(&sim, &registry);
        assert_eq!(loaded.state_hash(), sim.state_hash(), "{t}");
        assert!(
            bytes(&loaded) == bytes(&sim),
            "Bytes nach dem Laden bei {t}"
        );
        same_indexes(&sim, &loaded);
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig {
        cases: 12,
        ..Default::default()
    })]

    /// Beliebiger Seed und Tick: laden und einen Spieltag weiterrechnen ergibt
    /// dasselbe wie der Lauf ohne Speichern.
    #[test]
    fn any_tick_round_trips(seed in 0..1_000_u64, tick in 0..2 * SimTime::TICKS_PER_DAY) {
        let registry = Registry::load_dir(content_dir()).unwrap();
        let mut sim = SimWorld::new(seed, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        sim.fail_object_for_test(object_id("mini", "a_flat_1_faucet"));
        litter(&mut sim);
        sim.run_until(SimTime(tick), true);
        let mut loaded = reload(&sim, &registry);
        proptest::prop_assert_eq!(loaded.state_hash(), sim.state_hash());
        same_indexes(&sim, &loaded);
        for sim in [&mut sim, &mut loaded] {
            sim.run_until(SimTime(tick) + SimTime::TICKS_PER_DAY, true);
        }
        proptest::prop_assert_eq!(loaded.state_hash(), sim.state_hash());
        proptest::prop_assert!(bytes(&loaded) == bytes(&sim));
    }
}

/// Zustand, den kein Szenario setzt: Pose, gesammelte Wahl des Spielers, Sperren,
/// anstehende Intents und ihre Reihenfolge, Ortswissen, ausgesetzte Lieferungen.
#[test]
fn rare_state_survives() {
    let (registry, mut sim) = mini();
    let pose = |yaw| Intent::PlayerPose {
        position: Vec3::new(12.5, 1.65, -7.25),
        yaw,
        pitch: -12.5,
    };
    let choose = Intent::ChooseInteraction {
        object: object_id("mini", "a_flat_1_tv"),
        interaction: "tv.watch".into(),
    };
    sim.push_intent(SimTime(3), pose(90.0)).unwrap();
    sim.push_intent(SimTime(3), choose).unwrap();
    sim.push_intent(SimTime(3), Intent::AbortInteraction)
        .unwrap();
    let object = object_id("mini", "a_flat_2_radiator");
    sim.push_intent(SimTime(3), Intent::ReportDefect { object })
        .unwrap();
    let hall = sim.world().resource::<PlaceIndex>().place_id("a_stairs_0");
    sim.set_place_locked(hall.unwrap(), true);
    let bakery = AccountId::business("mini", "bakery");
    sim.world_mut()
        .resource_mut::<Businesses>()
        .suspend_deliveries_for_test(&bakery, "bread", true);
    let order = crate::economy::StandingOrder {
        from: bakery,
        to: crate::economy::Party::OutsideWorld(city_core::FlowCategory::Utilities),
        amount: city_core::Money(1_234),
    };
    sim.world_mut()
        .resource_mut::<StandingOrders>()
        .0
        .insert("strom".into(), order);
    sim.run_until(SimTime(10), true);
    // Zwei Intents im selben Tick: Der spätere gilt.
    let later = SimTime(5_000);
    sim.push_intent(later, pose(10.0)).unwrap();

    let mut loaded = reload(&sim, &registry);
    assert_eq!(loaded.inputs(), sim.inputs());
    assert_eq!(loaded.inputs().pending_choices.len(), 3);
    for sim in [&mut sim, &mut loaded] {
        sim.push_intent(later, pose(20.0)).unwrap();
        sim.push_intent(later, Intent::SetTimeScale(TimeScale::X5))
            .unwrap();
        sim.run_until(SimTime::at(7, 9, 0), true);
        assert_eq!(sim.inputs().player_pose.unwrap().yaw, 20.0);
    }
    same_indexes(&sim, &loaded);
    assert_eq!(loaded.state_hash(), sim.state_hash());
    assert!(bytes(&loaded) == bytes(&sim));
}

/// Mietverträge mit Rückstand, in jeder Mahnstufe, gekündigt und beendet
/// (Issue #55): Ein Stand kurz vor und kurz nach jedem Miettakt lädt
/// unverändert, und die geladene Welt rechnet den Takt genauso.
#[test]
fn rent_state_survives() {
    use crate::rent::{ContractStatus, DunningStage, EndCause};
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    // Ohne Guthaben und Wohnkostenanteil kann nicht jeder die Miete zahlen.
    let money = &mut registry.balance.money;
    money.wages.first_payment_week = 0;
    money.start_balance.household = city_core::Money::ZERO;
    money.social_benefit.housing_cap_per_household = city_core::Money::ZERO;
    let rent = &mut registry.balance.rent;
    rent.reminder_after_days = 1;
    rent.second_reminder_after_days = 2;
    rent.termination_after_days = 3;
    rent.eviction_after_days = 1;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let mut loaded = reload(&sim, &registry);
    let mut stages = BTreeSet::new();
    let mut terminated = false;
    for day in 0..=4 {
        for ticks in [SimTime::at(day, 7, 55), SimTime::at(day, 8, 0) + 1] {
            sim.run_until(ticks, true);
            loaded.run_until(ticks, day % 2 == 0);
            assert!(bytes(&loaded) == bytes(&sim), "Bytes bei {ticks}");
            loaded = reload(&sim, &registry);
            assert_eq!(loaded.state_hash(), sim.state_hash(), "{ticks}");
            same_indexes(&sim, &loaded);
            for contract in sim.contracts().active.values() {
                if contract.arrears.is_positive() {
                    stages.insert(contract.dunning);
                }
                terminated |= matches!(contract.status, ContractStatus::Terminated { .. });
            }
        }
    }
    let all = [
        DunningStage::None,
        DunningStage::Reminder,
        DunningStage::SecondReminder,
        DunningStage::Terminated,
    ];
    assert_eq!(stages, BTreeSet::from(all));
    assert!(terminated);
    let evicted = |c: &Contract| {
        c.ended
            .is_some_and(|(_, cause)| cause == EndCause::Eviction)
    };
    let ended = &loaded.contracts().ended;
    assert!(!ended.is_empty() && ended.values().all(evicted));
    assert!(!loaded.contracts().active.is_empty());
}

/// Zufriedenheit der Mieter (Issue #56): Gespeichert wird mitten in der
/// Staffel, ein Teil der Verträge ist an diesem Tag schon bewertet und einer
/// zählt unzufriedene Tage. Die geladene Welt bewertet den Rest und den nächsten
/// Morgen genauso.
#[test]
fn satisfaction_state_survives() {
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    registry.balance.satisfaction.notice_below = 75;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    assert!(sim.fail_object_for_test(object_id("mini", "c_flat_1_radiator")));
    sim.run_until(SimTime::at(2, 4, 37), true);
    let today = |p: &&crate::satisfaction::SatisfactionParts| p.at.day() == 2;
    let details = sim.satisfaction_details().0.values();
    let assessed = details.clone().filter(today).count();
    assert!((1..details.len()).contains(&assessed), "{assessed}");
    assert!(sim.satisfaction().0.values().any(|s| s.low_days > 0));

    let mut loaded = reload(&sim, &registry);
    assert_eq!(loaded.satisfaction(), sim.satisfaction());
    assert_eq!(loaded.satisfaction().0.len(), 13);
    assert!(loaded.satisfaction_details().0.is_empty());
    same_indexes(&sim, &loaded);
    for (t, fast) in [
        (SimTime::at(2, 5, 16), false),
        (SimTime::at(3, 4, 52), true),
        (SimTime::at(3, 5, 16), true),
    ] {
        let before = sim.satisfaction().clone();
        sim.run_until(t, true);
        loaded.run_until(t, fast);
        assert_ne!(*sim.satisfaction(), before);
        assert_eq!(loaded.state_hash(), sim.state_hash(), "{t}");
        assert!(bytes(&loaded) == bytes(&sim), "Bytes bei {t}");
    }
    // Die Teilfaktoren sind nach einem Morgen wieder da.
    assert_eq!(loaded.satisfaction_details(), sim.satisfaction_details());
}

/// Eine Kündigung durch den Mieter steht im Stand: Kurz nach der Kündigung, am
/// Morgen des Auszugs und danach lädt er unverändert, und die geladene Welt
/// vollzieht den Auszug genauso. Die Wohnung ohne Heizung liegt ohne Rücksicht
/// auf die Kälte an Tag 1 und 2 unter 75.
#[test]
fn tenant_notice_survives() {
    use crate::rent::{ContractStatus, EndCause};
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let rules = &mut registry.balance.satisfaction;
    rules.notice_below = 75;
    rules.notice_after_days = 2;
    rules.notice_period_days = 1;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    assert!(sim.fail_object_for_test(object_id("mini", "c_flat_1_radiator")));
    let id = crate::population::contract_id("mini", "c_flat_1");
    sim.run_until(SimTime::at(2, 5, 16), true);
    let leaves = SimTime::at(3, 8, 0);
    let mut loaded = reload(&sim, &registry);
    for (t, fast) in [
        (SimTime::at(2, 5, 17), true),
        (SimTime::at(3, 5, 16), true),
        (leaves, false),
        (leaves + 1, false),
        (SimTime::at(3, 12, 0), true),
    ] {
        sim.run_until(t, true);
        loaded.run_until(t, fast);
        assert_eq!(loaded.state_hash(), sim.state_hash(), "{t}");
        assert!(bytes(&loaded) == bytes(&sim), "Bytes bei {t}");
        loaded = reload(&sim, &registry);
        same_indexes(&sim, &loaded);
        for sim in [&sim, &loaded] {
            let contracts = sim.contracts();
            if t <= leaves {
                let status = contracts.active[&id].status;
                assert!(matches!(status, ContractStatus::NoticeByTenant { .. }));
                assert_eq!(status.moves_out_at(), Some(leaves));
            } else {
                let ended = contracts.ended[&id].ended;
                assert_eq!(ended, Some((leaves, EndCause::TenantNotice)));
                assert!(!sim.satisfaction().0.contains_key(&id));
            }
        }
    }
}

/// Ein Bewohner lässt sein kaputtes Bett reparieren und wartet darauf.
fn order_repair(sim: &mut SimWorld) -> (AgentId, ObjectId) {
    let bed = object_id("mini", "b_flat_5_bed_1");
    let owner = {
        let households = &sim.world().resource::<Households>().0;
        let mut homes = households.values();
        homes.find(|h| h.unit == "b_flat_5").unwrap().members[0]
    };
    assert!(sim.fail_object_for_test(bed));
    let until = sim.now() + SimTime::TICKS_PER_DAY;
    let entity = sim.world().resource::<AgentIndex>().0[&owner];
    let home = {
        let world = sim.world();
        world.resource::<Households>().0[&world.get::<HouseholdMember>(entity).unwrap().0].home
    };
    assert!(sim.park_agent_for_test(owner, home.unwrap(), until));
    let world = sim.world_mut();
    let access = crate::ai::agent_access(world, entity);
    let choice = crate::execution::TaskChoice {
        task_id: "defect.order_repair".into(),
        bindings: BTreeMap::from([("object".to_owned(), Binding::Object(bed))]),
        first_target: None,
    };
    let BeginOutcome::Waiting { until } =
        crate::execution::begin_task(world, owner, entity, choice, &access)
    else {
        panic!("wartet nicht");
    };
    let poll = SimTime(
        sim.now()
            .ticks()
            .next_multiple_of(SimTime::TICKS_PER_MINUTE)
            + 1,
    );
    crate::execution::schedule_wake(sim.world_mut(), owner, entity, poll.min(until));
    assert!(sim.craft_jobs().for_object(bed).is_some());
    (owner, bed)
}

/// Lädt `sim` und rechnet `hours` Stunden weiter, einmal am Stück und einmal mit
/// Speichern und Laden alle Viertelstunde.
fn check_reloads(sim: &SimWorld, registry: &Registry, name: &str, hours: u64) {
    let mut straight = reload(sim, registry);
    same_indexes(sim, &straight);
    assert!(bytes(&straight) == bytes(sim), "{name}");
    let mut twice = reload(&straight, registry);
    straight.run_until(sim.now() + 40, false);
    for step in 1..=hours * 4 {
        let t = sim.now() + 40 + step * 1_799;
        straight.run_until(t, true);
        twice.run_until(t, step % 2 == 0);
        assert!(bytes(&twice) == bytes(&straight), "{name}, {t}");
        twice = reload(&twice, registry);
    }
}

/// Lagen, die in den Szenarien nicht vorkommen: Kundschaft über den
/// Ladenschluss hinaus, ein abgelehnter Ruf und ein `Wait`-Schritt.
#[test]
fn forced_situations() {
    let (registry, mut sim) = mini();
    let check = |sim: &SimWorld, name: &str, hours| check_reloads(sim, &registry, name, hours);

    // Ruf ablehnen, solange die Kundschaft wartet.
    let (key, recipient) = run_until_found(&mut sim, |world| {
        let mut calls = world.resource::<Calls>().iter();
        calls.find_map(|(key, call)| Some((key.clone(), call.recipient?)))
    });
    let world = sim.world_mut();
    let entity = world.resource::<AgentIndex>().0[&recipient];
    crate::events::decline(world, recipient, entity, &key);
    crate::queues::settle_queues(world);
    let calls = sim.world().resource::<Calls>();
    assert!(
        calls
            .get(&key)
            .is_some_and(|c| c.declined.contains(&recipient))
    );
    check(&sim, "Ruf abgelehnt", 6);

    // Das offene Fenster des Ladens endet mitten in einer Bedienung.
    let counter = run_until_found(&mut sim, |world| {
        let mut joints = world.resource::<Joints>().iter();
        joints.find_map(|(key, joint)| joint.ends_at.map(|_| key.object))
    });
    let now = sim.now();
    let world = sim.world_mut();
    let entity = world.resource::<ObjectIndex>().0[&counter];
    let place = world.get::<SmartObject>(entity).unwrap().place;
    let mut businesses = world.resource_mut::<Businesses>();
    let days = businesses
        .by_account
        .values_mut()
        .flat_map(|b| b.days.values_mut());
    let mut windows = days.filter_map(|d| d.windows.get_mut(&place)).flatten();
    let window = windows
        .find(|w| w.window.opens < now && now < w.window.last_entry)
        .expect("der Laden ist offen");
    window.window.last_entry = now;
    window.window.closes = now + 1;
    crate::business::refresh_derived(world, now);
    sim.run_until(now + 2, false);
    let closing = |sim: &SimWorld| {
        let businesses = sim.world().resource::<Businesses>();
        let days = businesses.by_account.values().flat_map(|b| b.days.values());
        let mut windows = days.flat_map(|d| d.windows.values().flatten());
        windows.any(|w| w.phase == WindowPhase::Closing)
    };
    assert!(closing(&sim));
    check(&sim, "Ladenschluss", 30);

    order_repair(&mut sim);
    check(&sim, "Warten", 40);
}

/// Der Gegenstand, auf den die laufende Interaktion von `entity` wirkt.
fn handled(world: &World, entity: Entity) -> Option<ItemId> {
    world.get::<ActiveInteraction>(entity)?.item
}

/// Wer gerade ohne Objekt zu einem reservierten Gegenstand unterwegs ist.
fn on_the_way(world: &World) -> Option<(AgentId, ItemId)> {
    let mut agents = world.resource::<AgentIndex>().0.iter();
    agents.find_map(|(&id, &entity)| {
        let task = world.get::<CurrentTask>(entity)?;
        let target = task.target.as_ref().filter(|t| t.object().is_none())?;
        let reserved = world.resource::<Reservations>().of(id)?;
        let same = reserved.key == ReservationKey::Item(target.item?);
        (task.is_travelling() && same).then_some((id, target.item?))
    })
}

fn picking_up(world: &World) -> Option<(AgentId, ItemId)> {
    let mut agents = world.resource::<AgentIndex>().0.iter();
    agents.find_map(|(&id, &entity)| Some((id, handled(world, entity)?)))
}

/// Gegenstände in der Welt (Issue #79): auf dem Weg zu einem gespeichert, beim
/// Aufheben, mit Ware in der Hand und über die Räumung um 04:00 hinweg.
#[test]
fn items_in_the_world_survive() {
    let (registry, mut sim) = mini();
    // Nicht seit Tick 0: Ein verlorenes `since` fiele sonst nicht auf.
    sim.run_until(SimTime::at(0, 1, 0), true);
    let tools = litter(&mut sim);
    let is_loose = |world: &World, item| {
        let item = world.resource::<Items>().get(item).unwrap();
        matches!(item.location, ItemLocation::Loose { .. })
    };

    let (_, item) = run_until_found(&mut sim, on_the_way);
    assert!(is_loose(sim.world(), item));
    check_reloads(&sim, &registry, "unterwegs", 4);

    // Beim Aufheben bleibt er reserviert und liegt noch da.
    let (id, item) = run_until_found(&mut sim, picking_up);
    assert!(is_loose(sim.world(), item));
    let reserved = sim.world().resource::<Reservations>().of(id).unwrap();
    assert_eq!(reserved.key, ReservationKey::Item(item));
    check_reloads(&sim, &registry, "hebt auf", 4);

    // Eines von der Straße, nicht die Ausrüstung des Handwerkers.
    run_until_found(&mut sim, |world| {
        let items = world.resource::<Items>();
        tools.iter().find(|&&id| {
            let location = items.get(id).map(|i| i.location);
            matches!(location, Some(ItemLocation::Carried { slot, .. }) if slot.is_hand())
        })
    });
    check_reloads(&sim, &registry, "in der Hand", 12);

    // An Tag 3 räumt die Stadt Herrenloses, Eigenes wird herrenlos: beides
    // hängt am gespeicherten `since`.
    sim.run_until(SimTime::at(2, 23, 1), true);
    let ownerless = |sim: &SimWorld| {
        let items = sim.world().resource::<Items>();
        let loose = |key| items.loose_in(place(sim, key));
        let shop = loose("kiosk_shop").filter(|(_, i)| i.owner.is_none());
        // Ohne das Leergut der Laufkundschaft.
        let street = loose("tram_stop").filter(|(_, i)| i.good == "snack");
        (street.count(), shop.count())
    };
    let households = sim.world().resource::<Households>().0.len();
    assert_eq!(ownerless(&sim), (households, 0));
    let mut loaded = reload(&sim, &registry);
    check_reloads(&sim, &registry, "Räumung", 8);
    loaded.run_until(SimTime::at(3, 4, 1), true);
    let (outside, inside) = ownerless(&loaded);
    assert_eq!(outside, 0);
    assert!(inside > 0, "im Kiosk liegt nichts mehr");
}

/// Beim Durchsuchen gespeichert (Issue #79), über das Leeren um 04:00 hinweg:
/// Beanspruchtes überlebt es, das übrige nicht, und geladen läuft es gleich.
#[test]
fn running_search_survives() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime(SimTime::at(2, 4, 0).ticks() - 20), true);
    let all = fill_bin(&mut sim, 10);
    let id = start_search(&mut sim);
    let claimed = sim.world().resource::<ItemClaims>().of(id).unwrap();
    assert_eq!(claimed.items, all[..8]);
    check_reloads(&sim, &registry, "durchsucht", 2);
    let mut loaded = reload(&sim, &registry);
    loaded.run_until(SimTime::at(2, 4, 5), true);
    let items = loaded.world().resource::<Items>();
    let held: u32 = items.carried_by(id).map(|(_, i)| i.qty).sum();
    assert!(held >= 8, "{held}");
    assert_eq!(items.in_object(object_id("mini", BIN)).count(), 0);
    assert!(loaded.world().resource::<ItemClaims>().0.is_empty());
}

/// Die Tragkapazität steht nicht im Stand und folgt der Rolle: Eine Tasche über
/// dem Volumen der anderen ist nach dem Laden noch gültig.
#[test]
fn carry_capacity_follows_the_role() {
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    registry.roles.get_mut("baker").unwrap().gear_bag = true;
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let (id, entity) = {
        let world = sim.world();
        let mut agents = world.resource::<AgentIndex>().0.iter();
        let baker = agents.find(|&(_, &e)| {
            let role = world.get::<Role>(e);
            role.is_some_and(|r| r.role_id == "baker")
        });
        baker.map(|(&id, &entity)| (id, entity)).unwrap()
    };
    let bags = |sim: &SimWorld| -> Vec<u32> {
        let agents = sim.world().resource::<AgentIndex>().0.values();
        let capacities = agents.map(|&e| sim.world().get::<CarryCapacity>(e).unwrap());
        capacities.map(|c| c.bag_volume).collect()
    };
    assert_eq!(BTreeSet::from_iter(bags(&sim)), BTreeSet::from([6, 20]));
    // Auch mit leerer Tasche, wenn beim Laden keine Prüfung anschlägt.
    assert_eq!(bags(&reload(&sim, &registry)), bags(&sim));

    let owner = crate::economy::household_account(sim.world(), entity);
    let bread = ItemChange::Create {
        good: "bread".into(),
        qty: 10,
        owner,
        status: ItemStatus::Owned,
        at: ItemLocation::Carried {
            agent: id,
            slot: CarrySlot::Bag,
        },
        reason: CreateReason::Initial,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&[bread]).unwrap();
    check_reloads(&sim, &registry, "volle Tasche", 6);

    // Ohne die Ausrüstung passt der Inhalt nicht mehr: Der Content hat sich
    // geändert, der Stand widerspricht sich nicht.
    registry.roles.get_mut("baker").unwrap().gear_bag = false;
    let error = SimWorld::restore(round_trip(&sim), &registry, None);
    let Err(RestoreError::Content(problems)) = error else {
        panic!("geladen");
    };
    let expected = format!("Tasche von {id} überfüllt: Volumen 20 von 6");
    assert_eq!(problems, [expected]);
}

/// Pose in Augenhöhe in der Mitte des Orts `key`.
fn stand_in(sim: &SimWorld, key: &str) -> Intent {
    let index = sim.world().resource::<PlaceIndex>();
    let meta = index.meta(index.place_id(key).unwrap()).unwrap();
    let (x, z) = meta.rect.unwrap().center_meters();
    let y = f32::from(meta.floor) * city_nav::FLOOR_HEIGHT_METERS as f32 + 1.65;
    Intent::PlayerPose {
        position: Vec3::new(x as f32, y, z as f32),
        yaw: 0.0,
        pitch: 0.0,
    }
}

/// Der Spieler schläft und wartet später an der Theke auf Bedienung. Mitten darin
/// gespeichert, geht beides weiter wie ohne Laden, auch sein Abbruch und sein Weg
/// hinaus.
#[test]
fn player_survives() {
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    // Im Content bleibt die Übergabe den Bewohnern.
    let handover = registry.interactions.get_mut("counter.handover").unwrap();
    handover.modes.push(city_content::ExecutionMode::PlayerAuto);
    // Ohne diesen Baustein geht er direkt an die Theke, statt sich anzustellen.
    assert!(registry.tasks.remove("shop.queue_at_counter").is_some());
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let id = spawn_player(&registry, &mut sim);
    let choose = |key: &str, interaction: &str| Intent::ChooseInteraction {
        object: object_id("mini", key),
        interaction: interaction.into(),
    };
    let phase = |sim: &SimWorld| {
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let task = sim.world().get::<CurrentTask>(entity);
        task.map(|t| t.phase.clone())
    };
    // Lädt, rechnet beide Welten mit denselben Eingaben weiter und vergleicht.
    let check = |sim: &SimWorld, name: &str, inputs: &[(u64, Intent)]| {
        let [mut straight, mut loaded] = [reload(sim, &registry), reload(sim, &registry)];
        same_indexes(sim, &loaded);
        assert_eq!(loaded.player(), Some(id));
        assert_eq!(loaded.player_household(), sim.player_household());
        assert_eq!(loaded.state_hash(), straight.state_hash());
        for (after, intent) in inputs {
            for sim in [&mut straight, &mut loaded] {
                sim.push_intent(sim.now() + *after, intent.clone()).unwrap();
            }
        }
        for step in 1..=24 {
            let t = sim.now() + step * 1_201;
            straight.run_until(t, false);
            loaded.run_until(t, true);
            assert!(bytes(&loaded) == bytes(&straight), "{name}, {t}");
            let answers = straight.drain_player_events();
            assert_eq!(loaded.drain_player_events(), answers, "{name}, {t}");
            loaded = reload(&loaded, &registry);
        }
    };

    sim.push_intent(SimTime(5), choose("a_flat_2_bed", "bed.sleep"))
        .unwrap();
    sim.run_until(SimTime(20), true);
    assert!(matches!(phase(&sim), Some(TaskPhase::Interacting { .. })));
    check(&sim, "schläft", &[]);
    check(&sim, "bricht ab", &[(700, Intent::AbortInteraction)]);
    let street = stand_in(&sim, "main_street");
    check(&sim, "geht weg", &[(900, street.clone())]);
    // Und die Welt ohne jedes Laden.
    let mut loaded = reload(&sim, &registry);
    for sim in [&mut sim, &mut loaded] {
        sim.push_intent(SimTime(9_001), street.clone()).unwrap();
        sim.run_until(SimTime::at(1, 11, 0), true);
    }
    assert_eq!(loaded.state_hash(), sim.state_hash());

    // Gerade darf niemand anstehen, sonst wäre er ein Vordrängler.
    let shop = stand_in(&sim, "kiosk_shop");
    sim.push_intent(sim.now(), shop).unwrap();
    let end = sim.now() + 6 * SimTime::TICKS_PER_HOUR;
    while !matches!(phase(&sim), Some(TaskPhase::AwaitingPartners { .. })) {
        assert!(sim.now() < end, "der Spieler wartet nie");
        if phase(&sim).is_some() {
            sim.push_intent(sim.now(), Intent::AbortInteraction)
                .unwrap();
        }
        sim.run_until(sim.now() + 601, true);
        sim.push_intent(sim.now(), choose("kiosk_counter_1", "counter.handover"))
            .unwrap();
        sim.run_until(sim.now() + 1, false);
    }
    check(&sim, "wartet", &[]);
    check(&sim, "wartet nicht mehr", &[(1, Intent::AbortInteraction)]);
    check(&sim, "geht aus dem Laden", &[(1, street)]);
}

/// Der Mietvertrag des Spielers: Gespeichert am Tag vor der ersten Miete und mit
/// Rückstand und Mahnung an Tag 9, rechnet die geladene Welt den nächsten Zahltag
/// genauso, mit und ohne Ereignissprung.
#[test]
fn player_contract_survives() {
    let (registry, mut sim) = mini();
    let broke = city_content::PlayerStartDef {
        balance: Some(city_core::Money::ZERO),
        ..city_content::PlayerStartDef::default()
    };
    sim.spawn_player(&registry, "mini", &broke).unwrap();
    let household = sim.player_household().unwrap();
    let contract = |sim: &SimWorld| sim.contracts().of_tenant(household).unwrap().clone();
    for (day, payday) in [(6, 7), (9, 14)] {
        sim.run_until(SimTime::at(day, 12, 0), true);
        let before = contract(&sim);
        assert_eq!(before.arrears.is_positive(), day == 9);
        assert_eq!(before.dunning.level(), u64::from(day == 9));
        let mut loaded = reload(&sim, &registry);
        assert!(bytes(&loaded) == bytes(&sim), "Tag {day}");
        same_indexes(&sim, &loaded);
        same_components(sim.world(), loaded.world());
        assert_eq!(contract(&loaded), before);
        for (hour, fast) in [(7, true), (9, false)] {
            let t = SimTime::at(payday, hour, 0);
            sim.run_until(t, true);
            loaded.run_until(t, fast);
            assert!(bytes(&loaded) == bytes(&sim), "{t}");
            loaded = reload(&loaded, &registry);
        }
        assert_eq!(contract(&loaded).stats.charges, before.stats.charges + 1);
        assert_eq!(loaded.ledger().conservation_gap(), city_core::Money::ZERO);
    }
}

/// Mit Angebot, mit eigenem Haus und mit offener Rate geht es weiter wie ohne Laden, auch über
/// den Zahltag und die Rückgabe an den Verkäufer.
#[test]
fn house_survives() {
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    registry.balance.estate.weekly_rate = city_core::Money(150_000);
    let (offered, mut owned) = crate::player::estate::tests::offered_and_owned(&registry);
    check_reloads(&offered, &registry, "Angebot", 1);
    check_reloads(&owned, &registry, "gekauft", 1);
    for (day, name) in [(7, "erste Rate"), (21, "Rückgabe")] {
        owned.run_until(SimTime::at(day, 7, 40), true);
        assert!(owned.player_house().is_some(), "{name}");
        check_reloads(&owned, &registry, name, 1);
    }
    owned.run_until(SimTime::at(21, 9, 0), true);
    assert!(owned.player_house().is_none());
}

/// Mitten in der Reparatur im eigenen Haus und mit wartendem Auftrag geht es weiter wie ohne
/// Laden, bis beides fertig ist (Notiz 0097).
#[test]
fn house_repairs_survive() {
    let registry = Registry::load_dir(content_dir()).unwrap();
    let (own, ordered) = crate::player::estate::repair::tests::repairing_and_ordered(&registry);
    check_reloads(&own, &registry, "Reparatur", 1);
    check_reloads(&ordered, &registry, "Auftrag", 2);
    for sim in crate::player::estate::bills::tests::open_and_overdue(&registry) {
        check_reloads(&sim, &registry, "Rechnung", 1);
    }
    let mut loaded = reload(&own, &registry);
    loaded.run_until(own.now() + SimTime::TICKS_PER_HOUR * 2, true);
    assert!(own.player_house_defects().len() > loaded.player_house_defects().len());
}

/// Kurz vor jedem Schritt vom ersten Brief bis zum Auszug seines Mieters geladen, geht es gleich
/// weiter (Notiz 0100).
#[test]
fn neglected_house_survives() {
    let registry = Registry::load_dir(content_dir()).unwrap();
    for (step, sim) in crate::player::tenants::tests::before_each_step()
        .iter()
        .enumerate()
    {
        check_reloads(sim, &registry, &format!("Schritt {step}"), 1);
    }
}

/// Inserat, Bewerber, Zusage und der Abend des Einzugs überstehen das Laden, und der Rest läuft
/// bitgleich weiter bis über den Einzug (Notiz 0098).
#[test]
fn letting_survives() {
    let registry = Registry::load_dir(content_dir()).unwrap();
    for (name, mut sim) in crate::player::letting::tests::stages(&registry) {
        check_reloads(&sim, &registry, name, 1);
        if name == "zugesagt" {
            sim.run_until(SimTime::at(7, 17, 50), true);
            check_reloads(&sim, &registry, "vor dem Einzug", 1);
        }
    }
}

/// Ein Stand von vor Hauskauf und Neuvermietung kennt die Felder nicht und lädt ohne Angebot und
/// ohne Inserat.
#[test]
fn old_state_without_house() {
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    // Das Feld aus den Bytes schneiden und die Zahl der Felder im Kopf (`map16`) mindern.
    let mut old = bytes(&sim);
    let estate = rmp_serde::to_vec_named(&crate::player::Estate::default()).unwrap();
    let letting = rmp_serde::to_vec_named(&crate::player::Letting::default()).unwrap();
    for (name, none) in [("estate", estate), ("letting", letting)] {
        let mut field = rmp_serde::to_vec_named(name).unwrap();
        field.extend(none);
        let at = old.windows(field.len()).position(|w| w == field).unwrap();
        old.drain(at..at + field.len());
    }
    assert_eq!(old[0], 0xde);
    let fields = u16::from_be_bytes([old[1], old[2]]) - 2;
    old[1..3].copy_from_slice(&fields.to_be_bytes());
    let old: SimState = rmp_serde::from_slice(&old).unwrap();
    let (mut loaded, _) = SimWorld::restore(old, &registry, None).unwrap();
    assert_eq!(loaded.state_hash(), sim.state_hash());
}

/// Gehört das gekaufte Haus im Content inzwischen jemand anderem, lehnt das Laden ab.
#[test]
fn house_needs_its_seller() {
    let registry = Registry::load_dir(content_dir()).unwrap();
    let (_, owned) = crate::player::estate::tests::offered_and_owned(&registry);
    let changed = replaced(
        "house_seller",
        "districts/mini.ron",
        "owner: \"landlord_c\"",
        "owner: \"landlord_b\"",
    );
    let error = SimWorld::restore(round_trip(&owned), &changed, None)
        .err()
        .expect("abgelehnt")
        .to_string();
    assert!(error.contains("Verkäufer von `mini/house_c`"), "{error}");
}

/// Mitten im Einkauf gespeichert, geht er weiter wie ohne Laden: mit Ware in der
/// Hand, in der Schlange und beim aktiven Bezahlen, bis zu Untätigkeit,
/// Weggehen und Ladenschluss.
#[test]
fn shopping_survives() {
    let (registry, mut sim) = mini();
    let id = spawn_player(&registry, &mut sim);
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let choose = |key: &str, interaction: &str| Intent::ChooseInteraction {
        object: object_id("mini", key),
        interaction: interaction.into(),
    };
    let check = |sim: &SimWorld, name: &str, inputs: &[(u64, Intent)]| {
        let [mut straight, mut loaded] = [reload(sim, &registry), reload(sim, &registry)];
        same_indexes(sim, &loaded);
        assert_eq!(loaded.state_hash(), straight.state_hash());
        for (after, intent) in inputs {
            for sim in [&mut straight, &mut loaded] {
                sim.push_intent(sim.now() + *after, intent.clone()).unwrap();
            }
        }
        let mut kinds = Vec::new();
        for step in 1..=40 {
            let t = sim.now() + step * 1_201;
            straight.run_until(t, false);
            loaded.run_until(t, true);
            assert!(bytes(&loaded) == bytes(&straight), "{name}, {t}");
            let answers = straight.drain_player_events();
            assert_eq!(loaded.drain_player_events(), answers, "{name}, {t}");
            kinds.extend(answers.into_iter().map(|e| e.kind));
            loaded = reload(&loaded, &registry);
        }
        kinds
    };
    let returned = |kinds: &[PlayerEventKind], reason: AbortReason| {
        let back = |k: &&PlayerEventKind| matches!(k, PlayerEventKind::GoodsReturned { reason: r, .. } if *r == reason);
        assert_eq!(kinds.iter().filter(back).count(), 1, "{kinds:?}");
    };
    sim.run_until(SimTime::at(1, 14, 0), true);
    sim.push_intent(sim.now(), stand_in(&sim, "kiosk_shop"))
        .unwrap();
    let end = sim.now() + SimTime::TICKS_PER_HOUR;
    while sim.world().resource::<Items>().carried_by(id).count() == 0 {
        assert!(sim.now() < end, "er bekommt keine Ware");
        sim.push_intent(sim.now(), choose("kiosk_display_1", "goods.take_snack"))
            .unwrap();
        sim.run_until(sim.now() + 60, true);
    }
    sim.drain_player_events();
    let street = stand_in(&sim, "main_street");
    returned(&check(&sim, "trägt Ware", &[]), AbortReason::ShopClosing);
    let left = check(&sim, "geht mit Ware", &[(700, street)]);
    returned(&left, AbortReason::PlayerAborted);

    // Ohne Personal bleibt er in der Schlange, bis er untätig ist.
    let mut waiting = reload(&sim, &registry);
    let counters = ["kiosk_counter_1", "kiosk_counter_2"].map(|key| object_id("mini", key));
    // Wer dort gerade bezahlt, gäbe den belegten Platz mit seinem Ende wieder frei.
    let busy = |sim: &SimWorld| {
        counters.iter().any(|c| {
            let state = sim.world().resource::<ObjectIndex>().0[c];
            let state = sim.world().get::<ObjectState>(state).unwrap();
            state.occupied_slots.contains_key("customer")
        })
    };
    while busy(&waiting) {
        assert!(waiting.now() < end, "die Kasse wird nie frei");
        waiting.step();
    }
    for key in counters {
        let entity = waiting.world().resource::<ObjectIndex>().0[&key];
        let world = waiting.world_mut();
        let mut state = world.get_mut::<ObjectState>(entity).unwrap();
        state.occupied_slots.insert("customer".into(), AgentId(7));
    }
    waiting
        .push_intent(waiting.now(), choose("kiosk_counter_1", "checkout.pay"))
        .unwrap();
    waiting.run_until(waiting.now() + 1, false);
    let e = waiting.world().resource::<AgentIndex>().0[&id];
    let task = waiting.world().get::<CurrentTask>(e).unwrap();
    assert!(matches!(task.phase, TaskPhase::Queued { .. }));
    returned(&check(&waiting, "steht an", &[]), AbortReason::PlayerIdle);

    // Aktiv bezahlt: Die gemeldete Qualität steht im Stand.
    sim.push_intent(sim.now(), choose("kiosk_counter_1", "checkout.pay"))
        .unwrap();
    while sim.world().get::<ActiveInteraction>(entity).is_none() {
        assert!(sim.now() < end, "er wird nicht bedient");
        sim.step();
    }
    let done = Intent::CompleteInteraction {
        quality: 0.7,
        elapsed: 170,
    };
    sim.push_intent(sim.now(), done).unwrap();
    sim.step();
    let active = sim.world().get::<ActiveInteraction>(entity).unwrap();
    assert_eq!(active.quality, Some(700));
    let paid = check(&sim, "bezahlt", &[]);
    assert!(paid.contains(&PlayerEventKind::Finished), "{paid:?}");
}

/// Die Marke nach einer Unterbrechung verfällt, wenn sich der unterbrochene Task
/// geändert hat.
#[test]
fn changed_task_is_not_resumed() {
    let (_, mut sim) = mini();
    let (id, resume) = run_until_found(&mut sim, |world| {
        let mut agents = world.resource::<AgentIndex>().0.iter();
        agents.find_map(|(&id, &entity)| {
            let marker = world.get::<Interrupted>(entity)?;
            Some((id, marker.resume_task.clone()))
        })
    });
    let marked = |sim: &SimWorld| {
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        sim.world().get::<Interrupted>(entity).is_some()
    };
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    assert!(marked(&reload(&sim, &registry)));
    match registry.tasks.get_mut(&resume) {
        Some(task) => task.max_duration = city_content::GameDuration::Hours(95),
        None => {
            let interaction = registry.interactions.get_mut(&resume).unwrap();
            interaction.tags.push("neu".into());
        }
    }
    let (loaded, _) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert!(!marked(&loaded));
    runs_on(&loaded, &registry);
}

/// Ein Agent weniger, auch der einzige Handwerker: Personal und Melder folgen
/// nicht mehr aus dem jetzigen Stand.
#[test]
fn moved_out_residents_stay_gone() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime::at(0, 9, 0), true);
    let role = |world: &World, name: &str| -> AgentId {
        let index = &world.resource::<AgentIndex>().0;
        let mut ids = index.iter();
        *ids.find(|&(_, &e)| world.get::<Role>(e).is_some_and(|r| r.role_id == name))
            .unwrap()
            .0
    };
    let craft = sim.world().resource::<CraftCatalog>().role.clone();
    for name in [craft.as_str(), "baker"] {
        let id = role(sim.world(), name);
        assert!(sim.despawn_agent(id));
    }
    let mut loaded = reload(&sim, &registry);
    same_indexes(&sim, &loaded);
    for sim in [&mut sim, &mut loaded] {
        sim.run_until(SimTime::at(1, 12, 0), true);
    }
    same_indexes(&sim, &loaded);
    assert!(bytes(&loaded) == bytes(&sim));
}

/// Der ganze Stand als Text, mit Namen statt Nummern für jeden Ort.
fn named(sim: &SimWorld) -> String {
    // Gelesen statt frisch: Darin steht keine `Entity`.
    let mut state = round_trip(sim);
    let places = std::mem::take(&mut state.places);
    let text = format!("{state:?}");
    let mut parts = text.split("PlaceId(");
    let mut out = parts.next().unwrap().to_owned();
    for part in parts {
        let (raw, rest) = part.split_once(')').unwrap();
        let place = PlaceId(raw.parse().unwrap());
        out.push_str(places.get(&place).map_or("?", String::as_str));
        out.push_str(rest);
    }
    assert!(!out.contains('?'), "Nummer ohne Namen");
    out
}

/// Der Stand nennt keine Orte über ihre Nummer: Mit einem Viertel davor
/// verschieben sich alle, der Verlauf bleibt derselbe.
#[test]
fn shifted_places_are_translated() {
    let (registry, mut sim) = mini();
    let shifted = edited("shift", |file, text| {
        if file != "districts/mini.ron" {
            return vec![(file.to_owned(), text)];
        }
        // Dieselben Orte noch einmal unter einem Namen, der vorn einsortiert.
        let other = text.replacen("id: \"mini\"", "id: \"aaa\"", 1);
        vec![
            (file.to_owned(), text),
            ("districts/aaa.ron".to_owned(), other),
        ]
    });
    let place = |registry: &Registry| {
        let layout = registry.district_layout("mini").unwrap();
        layout.place_id("bakery_shop").unwrap()
    };
    assert_ne!(place(&registry), place(&shifted));

    // Jeder Ort im ganzen Zustand heißt nach dem Laden noch gleich, zu Zeiten mit
    // Schlange und Ruf, mit laufendem Auftrag und gehaltenem Personal.
    let same_names = |sim: &SimWorld| {
        let (moved, _) = SimWorld::restore(round_trip(sim), &shifted, None).unwrap();
        assert_eq!(named(&moved), named(sim), "{}", sim.now());
    };
    let (_, mut early) = mini();
    litter(&mut early);
    assert!(early.fail_object_for_test(object_id("mini", "b_flat_5_bed_1")));
    same_names(&early);
    run_until_found(&mut early, |world| {
        let queued = world.resource::<Queues>().iter().next().is_some();
        (queued && !world.resource::<Calls>().is_empty()).then_some(())
    });
    same_names(&early);
    run_until_found(&mut early, |world| {
        let mut jobs = world.resource::<CraftJobs>().active.values();
        jobs.next().map(|_| ())
    });
    // Umwege um einen gesperrten Ort sind selten, hier hat jeder einen gemerkt.
    let avoided = place(&registry);
    let world = early.world_mut();
    let mut tasks = world.query::<&mut CurrentTask>();
    assert!(tasks.iter(world).next().is_some());
    for mut task in tasks.iter_mut(world) {
        task.avoided.insert(avoided);
    }
    status::cold_from(&mut early, avoided);
    same_names(&early);

    // Mitten am Vormittag, damit Reisen, Fenster und Aufträge offen sind.
    litter(&mut sim);
    assert!(sim.fail_object_for_test(object_id("mini", "b_flat_5_bed_1")));
    sim.set_place_locked(place(&registry), false);
    let locked = registry
        .district_layout("mini")
        .unwrap()
        .place_id("a_cellar");
    sim.set_place_locked(locked.unwrap(), true);
    for hour in [7, 10, 16] {
        sim.run_until(SimTime::at(0, hour, 7) + 11, true);
        let (mut moved, report) = SimWorld::restore(round_trip(&sim), &shifted, None).unwrap();
        assert_eq!(report, LoadReport::default());
        // Einen Tag in der verschobenen Welt, dann zurück.
        let mut straight = reload(&sim, &registry);
        let later = sim.now() + SimTime::TICKS_PER_DAY;
        moved.run_until(later, true);
        straight.run_until(later, true);
        let (mut back, _) = SimWorld::restore(round_trip(&moved), &registry, None).unwrap();
        assert_eq!(back.state_hash(), straight.state_hash(), "ab {hour} Uhr");
        assert!(bytes(&back) == bytes(&straight), "ab {hour} Uhr");
    }
}

// ---------------------------------------------------------------------------
// Geänderter Content
// ---------------------------------------------------------------------------

/// Lädt den Content mit Änderungen: `edit` bekommt jede Datei (relativer Pfad,
/// Text) und liefert, was stattdessen dort steht.
fn edited(name: &str, edit: impl Fn(&str, String) -> Vec<(String, String)>) -> Registry {
    // Tests laufen gleichzeitig: Jeder Aufruf braucht einen eigenen Ordner, auch bei
    // gleichem Namen.
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let name = format!("kaltmiete-save-{}-{call}-{name}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("districts")).unwrap();
    for sub in ["", "districts/"] {
        for entry in std::fs::read_dir(content_dir().join(sub)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "ron") {
                continue;
            }
            let file = format!("{sub}{}", path.file_name().unwrap().to_str().unwrap());
            for (file, text) in edit(&file, std::fs::read_to_string(&path).unwrap()) {
                std::fs::write(dir.join(file), text).unwrap();
            }
        }
    }
    let registry = Registry::load_dir(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    registry.unwrap()
}

/// Content mit einer Ersetzung in `file`.
fn replaced(name: &str, file: &str, from: &str, to: &str) -> Registry {
    edited(name, |f, text| {
        let text = if f == file {
            assert_eq!(text.matches(from).count(), 1, "`{from}` in {file}");
            text.replace(from, to)
        } else {
            text
        };
        vec![(f.to_owned(), text)]
    })
}

/// Zeile des platzierten Objekts `key` in `mini.ron`.
fn placement(key: &str) -> String {
    let text = std::fs::read_to_string(content_dir().join("districts/mini.ron")).unwrap();
    let start = format!("PlacedObjectDef(id: \"{key}\",");
    text.lines()
        .find(|l| l.trim().starts_with(&start))
        .unwrap_or_else(|| panic!("{key} steht in einer Zeile"))
        .to_owned()
}

/// Content ohne das Objekt `key`, bzw. mit `instead` an seiner Stelle.
fn without(name: &str, key: &str, instead: &str) -> Registry {
    replaced(name, "districts/mini.ron", &placement(key), instead)
}

/// Kein Verweis auf `object` steht mehr im Stand, außer in Behobenem.
fn assert_unreferenced(sim: &SimWorld, object: ObjectId) {
    let mut state = sim.snapshot();
    state.defects.closed.clear();
    let text = format!("{state:?}");
    let id = format!("ObjectId({})", object.raw());
    let at = text.find(&id);
    assert!(
        at.is_none(),
        "{}",
        &text[at.unwrap().saturating_sub(300)..][..600]
    );
}

/// Läuft nach einer Korrektur zwei Tage ohne verletzte Invariante (Debug-Build)
/// und mit und ohne Ereignissprung gleich.
fn runs_on(sim: &SimWorld, registry: &Registry) {
    let [mut fast, mut full] = [reload(sim, registry), reload(sim, registry)];
    same_indexes(sim, &fast);
    let until = sim.now() + 3 * SimTime::TICKS_PER_HOUR;
    fast.run_until(until, true);
    full.run_until(until, false);
    assert_eq!(fast.state_hash(), full.state_hash());
    fast.run_until(until + 2 * SimTime::TICKS_PER_DAY, true);
}

fn removed(report: &LoadReport) -> Vec<ObjectId> {
    let removed = report.corrections.iter().filter_map(|c| match c {
        Correction::ObjectRemoved { object, .. } => Some(*object),
        _ => None,
    });
    removed.collect()
}

fn aborted(report: &LoadReport) -> Vec<AgentId> {
    let aborted = report.corrections.iter().filter_map(|c| match c {
        Correction::TaskAborted { agent, .. } => Some(*agent),
        _ => None,
    });
    aborted.collect()
}

/// Das Bett eines Schlafenden fehlt: Er bricht ab, ohne Malus; Defekt und
/// Auftrag am Bett enden ohne Kosten.
#[test]
fn missing_bed_wakes_the_sleeper() {
    let (_, mut sim) = mini();
    sim.run_until(SimTime::at(1, 1, 0) + 5, true);
    let (sleeper, bed) = {
        let world = sim.world();
        let agents = world.resource::<AgentIndex>().0.iter();
        let mut sleeping = agents.filter_map(|(&id, &entity)| {
            let active = world.get::<ActiveInteraction>(entity)?;
            (active.interaction_id == "bed.sleep").then_some((id, active.object_id))
        });
        sleeping.next().expect("nachts schläft jemand")
    };
    let layout_key = {
        let registry = Registry::load_dir(content_dir()).unwrap();
        let layout = registry.district_layout("mini").unwrap();
        let mut objects = layout.placed_objects().iter();
        let found = objects.find(|o| object_id("mini", &o.key) == bed);
        found.unwrap().key.clone()
    };
    // Defekt mit Auftrag, während er noch liegt.
    assert!(sim.fail_object_for_test(bed));
    let now = sim.now();
    let payer = sim.defects().open_at(bed).unwrap().owner.clone().unwrap();
    let request = OrderRequest {
        object: bed,
        payer: payer.clone(),
        origin: JobOrigin::OwnerPolicy,
        defect: sim.defects().open_at(bed).map(|d| d.id),
    };
    place_order(sim.world_mut(), request, now).unwrap();
    let balance = sim.ledger().balance(&payer);

    let registry = without("bed", &layout_key, "");
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(removed(&report), [bed]);
    assert_eq!(aborted(&report), [sleeper]);
    assert_unreferenced(&loaded, bed);
    assert_eq!(loaded.ledger().balance(&payer), balance);
    assert_eq!(loaded.craft_jobs().counters.stale_cancelled, 1);
    let entity = loaded.world().resource::<AgentIndex>().0[&sleeper];
    let penalties = loaded.world().get::<TaskPenalties>(entity);
    assert!(penalties.is_none_or(|p| !p.active("bed.sleep", now)));
    runs_on(&loaded, &registry);
}

/// Erster Tick ab Tag 0, an dem `found` etwas findet, im Schritt von 1 s.
fn run_until_found<T>(sim: &mut SimWorld, found: impl Fn(&World) -> Option<T>) -> T {
    let end = SimTime::at(2, 0, 0);
    while sim.now() < end {
        if let Some(value) = found(sim.world()) {
            return value;
        }
        sim.run_until(sim.now() + 2, true);
    }
    panic!("in zwei Tagen nicht vorgekommen");
}

fn keys() -> BTreeMap<ObjectId, String> {
    let registry = Registry::load_dir(content_dir()).unwrap();
    let layout = registry.district_layout("mini").unwrap();
    let objects = layout.placed_objects().iter();
    objects
        .map(|o| (object_id("mini", &o.key), o.key.clone()))
        .collect()
}

/// Theke, Schlange oder Auslage fehlen, während jemand ansteht, bedient wird
/// oder unbezahlte Ware trägt. Dieselbe ID kommt einmal mit anderem Typ zurück.
#[test]
fn missing_shop_furniture_with_customers() {
    let (_, mut sim) = mini();
    let keys = keys();
    let mut cases = Vec::new();
    // In der Schlange, mit laufender Bedienung.
    let (queue, counter) = run_until_found(&mut sim, |world| {
        let (queue, _) = world.resource::<Queues>().iter().next()?;
        let (key, _) = world.resource::<Joints>().iter().next()?;
        Some((queue, key.object))
    });
    cases.push(("queue", round_trip(&sim), queue));
    cases.push(("counter", round_trip(&sim), counter));
    // Ein offener Ruf an das Personal.
    let called = run_until_found(&mut sim, |world| {
        let (key, _) = world.resource::<Calls>().iter().next()?;
        Some(key.object)
    });
    cases.push(("call", round_trip(&sim), called));
    // Unbezahlte Ware auf dem Weg zur Kasse.
    let display = run_until_found(&mut sim, |world| {
        let mut items = world.resource::<Items>().iter();
        items.find_map(|(_, item)| match item.status {
            crate::goods::ItemStatus::Unpaid { display } => Some(display),
            crate::goods::ItemStatus::Owned => None,
        })
    });
    cases.push(("display", round_trip(&sim), display));

    for (name, state, object) in cases {
        let key = &keys[&object];
        let bench = format!("PlacedObjectDef(id: \"{key}\", object_type: \"tv\"),");
        for (kind, instead) in [("weg", ""), ("tv", bench.as_str())] {
            let registry = without(&format!("{name}-{kind}"), key, instead);
            let (loaded, report) = SimWorld::restore(state.clone(), &registry, None).unwrap();
            assert_eq!(removed(&report), [object], "{name} {kind}");
            assert!(
                !aborted(&report).is_empty() || name == "call",
                "{name} {kind}"
            );
            if kind == "weg" {
                assert_unreferenced(&loaded, object);
            } else {
                let added = report.corrections.iter().any(
                    |c| matches!(c, Correction::ObjectAdded { object: o, .. } if *o == object),
                );
                assert!(added, "{name}");
            }
            let held = loaded.world().resource::<Items>().in_object(object);
            assert_eq!(held.count(), 0, "{name} {kind}");
            for good in registry.goods.keys() {
                let items = loaded.world().resource::<Items>();
                assert_eq!(items.conservation_gap(good), 0, "{name} {kind}: {good}");
            }
            runs_on(&loaded, &registry);
        }
    }
}

/// Wer zu einem Gegenstand unterwegs ist oder ihn aufhebt, bricht ab, wenn sich die
/// Interaktion geändert hat oder der Behälter fehlt. Danach ist er wieder frei; was
/// im Behälter lag, geht mit ihm ab.
#[test]
fn item_users_are_released() {
    let (_, mut sim) = mini();
    litter(&mut sim);
    let mut changed = Registry::load_dir(content_dir()).unwrap();
    let pick_up = changed.interactions.get_mut("item.pick_up").unwrap();
    pick_up.tags.push("neu".into());
    let mut cases = Vec::new();
    let (id, item) = run_until_found(&mut sim, on_the_way);
    cases.push((round_trip(&sim), id, item));
    let (id, item) = run_until_found(&mut sim, picking_up);
    cases.push((round_trip(&sim), id, item));
    for (state, id, item) in cases {
        let (loaded, report) = SimWorld::restore(state, &changed, None).unwrap();
        assert!(aborted(&report).contains(&id));
        let world = loaded.world();
        assert_eq!(crate::item_actions::locked_by(world, item), None);
        let post = world.resource::<Items>().get(item).unwrap();
        assert!(matches!(post.location, ItemLocation::Loose { .. }));
        runs_on(&loaded, &changed);
    }

    // Im Content gibt es noch keinen Behälter: Der Stehtisch wird einer.
    let binned = |mut registry: Registry| {
        let table = registry.objects.get_mut("standing_table").unwrap();
        table.container = Some(ContainerDef {
            volume: 4,
            accepts: Vec::new(),
            public: true,
        });
        registry
    };
    let registry = binned(Registry::load_dir(content_dir()).unwrap());
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let key = "kiosk_table_1";
    let bin = object_id("mini", key);
    let create = ItemChange::Create {
        good: "snack".into(),
        qty: 1,
        owner: None,
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: bin },
        reason: CreateReason::Initial,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    let item = items.apply(&[create]).unwrap().ids[0];
    let now = sim.now();
    let (id, home) = {
        let homes = &sim.world().resource::<Households>().0;
        let household = homes.values().find(|h| h.unit == "b_flat_5").unwrap();
        (household.members[0], household.home)
    };
    assert!(sim.park_agent_for_test(id, home.unwrap(), now + SimTime::TICKS_PER_HOUR));
    let world = sim.world_mut();
    let entity = world.resource::<AgentIndex>().0[&id];
    let access = crate::ai::agent_access(world, entity);
    let choice = crate::execution::TaskChoice {
        task_id: "item.pick_up".into(),
        bindings: BTreeMap::from([("object".to_owned(), Binding::Item(item))]),
        first_target: None,
    };
    let outcome = crate::execution::begin_task(world, id, entity, choice, &access);
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    let task = world.get::<CurrentTask>(entity).unwrap();
    assert_eq!(task.object_id(), Some(bin));
    check_reloads(&sim, &registry, "unterwegs zum Behälter", 1);

    let gone = binned(without("bin", key, ""));
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &gone, None).unwrap();
    assert_eq!(removed(&report), [bin]);
    assert!(aborted(&report).contains(&id));
    assert_unreferenced(&loaded, bin);
    let items = loaded.world().resource::<Items>();
    assert!(items.get(item).is_none());
    assert_eq!(items.conservation_gap("snack"), 0);
    assert!(loaded.world().resource::<Reservations>().of(id).is_none());
    runs_on(&loaded, &gone);
}

/// Fehlt der Mülleimer, bricht das Durchsuchen ab und bringt nichts, ob
/// Bewohner (Task) oder Spieler; hat sich nur die Interaktion geändert, bleibt
/// der Anteil bis dahin.
#[test]
fn missing_bin_takes_the_claim_along() {
    let bin = object_id("mini", BIN);
    let gone = without("bin", BIN, "");
    let mut changed = Registry::load_dir(content_dir()).unwrap();
    let search = changed.interactions.get_mut("trash_bin.search").unwrap();
    search.tags.push("neu".into());
    for by_player in [false, true] {
        let (registry, mut sim) = mini();
        let player = spawn_player(&registry, &mut sim);
        sim.run_until(SimTime::at(1, 12, 0), true);
        let intent = stand_in(&sim, "sidewalk_b");
        sim.push_intent(sim.now(), intent).unwrap();
        sim.step();
        let all = fill_bin(&mut sim, 4);
        let id = if by_player {
            let search = Intent::ChooseInteraction {
                object: bin,
                interaction: "trash_bin.search".into(),
            };
            sim.push_intent(sim.now(), search).unwrap();
            sim.step();
            player
        } else {
            start_search(&mut sim)
        };
        let count = |sim: &SimWorld| -> u32 {
            let items = sim.world().resource::<Items>();
            let held = items.carried_by(id).filter(|(_, i)| i.good == "beer_empty");
            held.map(|(_, i)| i.qty).sum()
        };
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let active = sim.world().get::<ActiveInteraction>(entity).unwrap();
        let (from, end) = (active.started_at.ticks(), active.ends_at.ticks());
        sim.run_until(SimTime(from + (end - from) / 2 + 1), true);
        assert_eq!(count(&sim), 0);

        let (loaded, report) = SimWorld::restore(round_trip(&sim), &gone, None).unwrap();
        assert_eq!(removed(&report), [bin]);
        assert_eq!(count(&loaded), 0, "Spieler: {by_player}");
        assert!(loaded.world().resource::<ItemClaims>().0.is_empty());
        assert_unreferenced(&loaded, bin);
        let items = loaded.world().resource::<Items>();
        assert!(all.iter().all(|&item| items.get(item).is_none()));
        assert_eq!(items.conservation_gap("beer_empty"), 0);
        runs_on(&loaded, &gone);

        let (loaded, _) = SimWorld::restore(round_trip(&sim), &changed, None).unwrap();
        assert_eq!(count(&loaded), 2, "Spieler: {by_player}");
        assert!(loaded.world().resource::<ItemClaims>().0.is_empty());
        let items = loaded.world().resource::<Items>();
        assert_eq!(items.in_object(bin).count(), 2);
        runs_on(&loaded, &changed);
    }
}

/// Sammelt jemand die ganze Zone ab und fehlt danach ihr Mülleimer, macht er mit
/// dem weiter, was lose liegt, auch wenn das nichts ist.
#[test]
fn area_collector_goes_on_without_the_bin() {
    let (registry, mut sim) = mini();
    let gone = without("bin", BIN, "");
    sim.run_until(SimTime::at(1, 12, 0), true);
    let start = round_trip(&sim);
    for loose in [0, 2] {
        let mut sim = SimWorld::restore(start.clone(), &registry, None).unwrap().0;
        let at = place(&sim, "sidewalk_b");
        // Nur was der Test hinlegt, liegt da.
        let mut items = sim.world_mut().resource_mut::<Items>();
        let bin = items.in_object(object_id("mini", BIN));
        let swept: Vec<ItemChange> = items
            .loose_in(at)
            .chain(bin)
            .map(|(item, _)| ItemChange::Depart {
                item,
                reason: DepartReason::Disposal,
            })
            .collect();
        items.apply(&swept).unwrap();
        let binned = fill_bin(&mut sim, 2);
        let now = sim.now();
        let lying: Vec<ItemId> = (0..loose)
            .map(|_| sim.place_loose_for_test("beer_empty", None, at, now))
            .collect();
        let id = start_on_sidewalk(&mut sim, "area.collect_deposit", "area_sidewalk_b");
        let claim = |sim: &SimWorld| {
            let claims = sim.world().resource::<ItemClaims>();
            claims.of(id).map(|c| c.items.clone())
        };
        let all: Vec<ItemId> = binned.iter().chain(&lying).copied().collect();
        assert_eq!(claim(&sim), Some(all));
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let ends_at = sim
            .world()
            .get::<ActiveInteraction>(entity)
            .unwrap()
            .ends_at;

        let (mut loaded, report) = SimWorld::restore(round_trip(&sim), &gone, None).unwrap();
        assert_eq!(removed(&report), [object_id("mini", BIN)]);
        assert!(!aborted(&report).contains(&id));
        assert_eq!(claim(&loaded), Some(lying.clone()));
        assert_eq!(
            crate::goods::world_invariant_violations(loaded.world()),
            Vec::<String>::new()
        );
        runs_on(&loaded, &gone);

        loaded.run_until(ends_at + 1, true);
        assert_eq!(claim(&loaded), None);
        let items = loaded.world().resource::<Items>();
        let held = items.carried_by(id).filter(|(_, i)| i.good == "beer_empty");
        assert_eq!(held.map(|(_, i)| i.qty).sum::<u32>(), loose);
        // Inzwischen kann die Laufkundschaft Neues abgestellt haben.
        assert!(items.loose_in(at).all(|(item, _)| !lying.contains(&item)));
        assert_eq!(items.conservation_gap("beer_empty"), 0);
    }
}

/// Content, in dem in `a_flat_4` ein Flaschensammler wohnt.
fn collector_registry() -> Registry {
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    give_role(&mut registry, "bottle_collector");
    registry
}

fn collector_world(registry: &Registry) -> (SimWorld, AgentId) {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim.run_until(SimTime::at(0, 18, 0), true);
    let id = member(&sim, "a_flat_4", 0);
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let visited = sim.world().get::<VisitedPlaces>(entity).unwrap();
    assert!(visited.0.len() > 3, "{visited:?}");
    (sim, id)
}

/// Stand mitten in der Runde des Flaschensammlers (Issue #79), mit und ohne
/// Fund, und nach seinem Auszug: Bytes, Hash und der weitere Verlauf bleiben.
#[test]
fn collector_round_survives_saving() {
    let registry = collector_registry();
    let (sim, id) = collector_world(&registry);
    for found in [0, 3] {
        let mut sim = reload(&sim, &registry);
        let at = place(&sim, "sidewalk_b");
        let bin = object_id("mini", BIN);
        let mut items = sim.world_mut().resource_mut::<Items>();
        let empties = items.carried_by(id).filter(|(_, i)| i.good == "beer_empty");
        let lying: Vec<ItemId> = (items.loose_in(at).chain(items.in_object(bin)))
            .chain(empties)
            .map(|(item, _)| item)
            .collect();
        let gone: Vec<ItemChange> = lying
            .into_iter()
            .map(|item| ItemChange::Depart {
                item,
                reason: DepartReason::Disposal,
            })
            .collect();
        items.apply(&gone).unwrap();
        for _ in 0..found {
            let now = sim.now();
            sim.place_loose_for_test("beer_empty", None, at, now);
        }
        start_round(&mut sim, id);
        let claims = sim.world().resource::<ItemClaims>();
        assert_eq!(claims.of(id).map_or(0, |c| c.items.len()), found);
        let mut loaded = reload(&sim, &registry);
        same_indexes(&sim, &loaded);
        assert!(bytes(&loaded) == bytes(&sim));
        assert_eq!(loaded.state_hash(), sim.state_hash());
        runs_on(&loaded, &registry);
    }
    let mut left = reload(&sim, &registry);
    assert!(left.despawn_agent(id));
    let mut loaded = reload(&left, &registry);
    same_indexes(&left, &loaded);
    for sim in [&mut left, &mut loaded] {
        sim.run_until(SimTime::at(1, 12, 0), true);
    }
    assert!(bytes(&loaded) == bytes(&left));
}

/// Ersetzt jedes Vorkommen von `from` und zählt sie.
fn replace_bytes(bytes: &[u8], from: &[u8], to: &[u8]) -> (Vec<u8>, usize) {
    let (mut out, mut found, mut rest) = (Vec::new(), 0, bytes);
    while let Some(&first) = rest.first() {
        if rest.starts_with(from) {
            out.extend_from_slice(to);
            (found, rest) = (found + 1, &rest[from.len()..]);
        } else {
            out.push(first);
            rest = &rest[1..];
        }
    }
    (out, found)
}

/// Ein Stand von vor dem Besuchsgedächtnis kennt das Feld `visited` nicht. Er lädt
/// wie einer, in dem noch niemand eine Runde begonnen hat.
#[test]
fn state_without_visits_loads_them_empty() {
    let registry = collector_registry();
    let (mut sim, id) = collector_world(&registry);
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    sim.world_mut().entity_mut(entity).remove::<VisitedPlaces>();
    let agents = sim.world().resource::<AgentIndex>().0.len();
    // MessagePack: Schlüssel samt leerem Wert fort, je Agent ein Feld weniger.
    let (old, fields) = replace_bytes(&bytes(&sim), b"\xa7visited\xc0", b"");
    let (old, headers) = replace_bytes(&old, b"\xde\x00\x1c\xa2id", b"\xde\x00\x1b\xa2id");
    assert_eq!((fields, headers), (agents, agents));
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    assert!(bytes(&loaded) == bytes(&sim));
    runs_on(&loaded, &registry);
}

/// Ein Stand von vor dem Autopilot kennt weder den Wunsch noch den Stand. Er lädt mit
/// ausgeschaltetem Autopilot.
#[test]
fn state_without_autopilot_loads() {
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    let agents = sim.world().resource::<AgentIndex>().0.len();
    // Wie oben, dazu ein Feld weniger in den Eingaben.
    let (old, wish) = replace_bytes(&bytes(&sim), b"\xa9autopilot\xc2", b"");
    let (old, inputs) = replace_bytes(&old, b"\x86\xaatime_scale", b"\x85\xaatime_scale");
    let (old, fields) = replace_bytes(&old, b"\xa9autopilot\xc0", b"");
    let (old, headers) = replace_bytes(&old, b"\xde\x00\x1c\xa2id", b"\xde\x00\x1b\xa2id");
    assert_eq!((wish, inputs, fields, headers), (1, 1, agents, agents));
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    assert!(!loaded.autopilot() && loaded.autopilot_since().is_none());
    assert!(bytes(&loaded) == bytes(&sim));
    runs_on(&loaded, &registry);
}

/// Ein Stand von vor dem Kassieren: Kein Agent hat das Feld `till`.
#[test]
fn state_without_till_loads() {
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    let agents = sim.world().resource::<AgentIndex>().0.len();
    let (old, fields) = replace_bytes(&bytes(&sim), b"\xa4till\xc0", b"");
    let (old, headers) = replace_bytes(&old, b"\xde\x00\x1c\xa2id", b"\xde\x00\x1b\xa2id");
    assert_eq!((fields, headers), (agents, agents));
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    assert!(loaded.player_till().is_none());
    assert!(bytes(&loaded) == bytes(&sim));
    runs_on(&loaded, &registry);
}

/// Ein Stand von vor den Stellen: Kein Agent hat das Feld `employment`, und einer
/// Kasse aus dem Szenario fehlt `at`.
#[test]
fn state_without_employment_loads() {
    let (registry, mut sim) = mini();
    let player = spawn_player(&registry, &mut sim);
    let entity = sim.world().resource::<AgentIndex>().0[&player];
    let till = Till::new(object_id("mini", "kiosk_counter_1"));
    sim.world_mut().entity_mut(entity).insert(till);
    let agents = sim.world().resource::<AgentIndex>().0.len();
    let (old, fields) = replace_bytes(&bytes(&sim), b"\xaaemployment\xc0", b"");
    let (old, headers) = replace_bytes(&old, b"\xde\x00\x1c\xa2id", b"\xde\x00\x1b\xa2id");
    let (old, at) = replace_bytes(&old, b"\xa2at\xc0", b"");
    let (old, tills) = replace_bytes(&old, b"\xa4till\x84", b"\xa4till\x83");
    assert_eq!((fields, headers, at, tills), (agents, agents, 1, 1));
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    assert!(loaded.player_job().is_none());
    assert!(bytes(&loaded) == bytes(&sim));
    runs_on(&loaded, &registry);
}

/// Die Stelle übersteht das Laden im Vorlauf, mitten in der Schicht, nach einer
/// Fehlschicht und in der Sperrfrist; danach läuft alles gleich weiter.
#[test]
fn employment_survives() {
    let (registry, mut sim) = mini();
    let start = city_content::PlayerStartDef {
        job: Some("bakery".into()),
        ..Default::default()
    };
    sim.spawn_player(&registry, "mini", &start).unwrap();
    let check = |sim: &mut SimWorld, at: SimTime| {
        sim.run_until(at, true);
        let loaded = reload(sim, &registry);
        same_indexes(sim, &loaded);
        runs_on(&loaded, &registry);
        assert_eq!(loaded.player_job(), sim.player_job());
        *sim = loaded;
    };
    let stand_in = |sim: &mut SimWorld, key: &str| {
        let id = sim.player().unwrap();
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let place = place(sim, key);
        sim.world_mut()
            .entity_mut(entity)
            .insert(crate::ai::Location { place });
        crate::climate::refresh_agent(sim.world_mut(), entity);
    };
    stand_in(&mut sim, "bakery_shop");
    check(&mut sim, SimTime::at(0, 6, 20));
    check(&mut sim, SimTime::at(0, 9, 0) + 7);
    stand_in(&mut sim, "sidewalk_d");
    check(&mut sim, SimTime::at(0, 14, 0));
    assert_eq!(sim.player_job().unwrap().warnings, 1);
    check(&mut sim, SimTime::at(3, 0, 0));
    assert!(sim.player_job().is_none());
    check(&mut sim, SimTime::at(7, 8, 1));
}

/// Die Wertung der Schicht übersteht das Laden, auch mitten in einer Bezahlung, und einem
/// Stand von vor dem Bonus fehlt sie: Dort beginnt sie bei null.
#[test]
fn shift_rating_survives() {
    let (registry, mut sim) = mini();
    let start = city_content::PlayerStartDef {
        job: Some("bakery".into()),
        place: Some("bakery_shop".into()),
        ..Default::default()
    };
    sim.spawn_player(&registry, "mini", &start).unwrap();
    sim.run_until(SimTime::at(0, 7, 0) + 1, true);
    let old = {
        let (old, counts) = replace_bytes(&bytes(&sim), b"\xa6served\x00\xa7quality\x00", b"");
        let (old, shifts) = replace_bytes(&old, b"\xa5shift\x86", b"\xa5shift\x84");
        assert_eq!((counts, shifts), (1, 1));
        old
    };
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, _) = SimWorld::restore(state, &registry, None).unwrap();
    assert!(bytes(&loaded) == bytes(&sim));

    sim.push_intent(
        sim.now(),
        Intent::ChooseInteraction {
            object: object_id("mini", "bakery_counter_1"),
            interaction: "checkout.pay".into(),
        },
    )
    .unwrap();
    sim.step();
    for served in 0..2 {
        while !sim
            .player_till()
            .unwrap()
            .customer
            .is_some_and(|c| c.active)
        {
            assert!(sim.now() < SimTime::at(0, 12, 0), "niemand kam");
            sim.step();
        }
        let loaded = reload(&sim, &registry);
        same_indexes(&sim, &loaded);
        assert_eq!(loaded.player_till(), sim.player_till());
        assert_eq!(sim.player_till().unwrap().shift.unwrap().served, served);
        sim = loaded;
        let done = Intent::CompleteInteraction {
            quality: 0.8,
            elapsed: 80,
        };
        sim.push_intent(sim.now(), done).unwrap();
        sim.step();
        // Fertig kassiert, die Mindestdauer läuft noch.
        sim = reload(&sim, &registry);
        sim.run_until(sim.now() + 90, true);
        runs_on(&sim, &registry);
    }
}

/// Der Autopilot auf dem Weg zur Bewerbung und an der Theke: Geladen bewirbt er sich genauso.
#[test]
fn job_search_survives() {
    let (registry, mut sim) = mini();
    let start = city_content::PlayerStartDef {
        autopilot: true,
        ..Default::default()
    };
    sim.spawn_player(&registry, "mini", &start).unwrap();
    let entity = |sim: &SimWorld| {
        let id = sim.player().unwrap();
        sim.world().resource::<AgentIndex>().0[&id]
    };
    for at_counter in [false, true] {
        let seeking = |sim: &SimWorld| {
            let task = sim.world().get::<CurrentTask>(entity(sim));
            let task = task.filter(|t| t.task_id == "job.seek");
            task.is_some_and(|t| t.is_travelling() != at_counter)
        };
        while !seeking(&sim) {
            assert!(sim.now() < SimTime::at(0, 12, 0), "bewirbt sich nicht");
            sim.step();
        }
        let loaded = reload(&sim, &registry);
        same_indexes(&sim, &loaded);
        runs_on(&loaded, &registry);
        sim = loaded;
        assert!(sim.player_job().is_none());
    }
    sim.run_until(SimTime::at(0, 12, 0), true);
    assert!(sim.player_job().is_some());
}

/// Ein Besuch an einem Ort, den der Content vergessen hat, verhindert das Laden
/// nicht; er fällt weg. Der Außenbereich selbst ist ein Objekt mit festem Platz:
/// Steht er noch im Stand, wird dieser wie bisher mit dem Namen abgelehnt.
#[test]
fn forgotten_zone_drops_only_the_visit() {
    let registry = collector_registry();
    let (mut sim, id) = collector_world(&registry);
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let zone = place(&sim, "main_street");
    let mut visited = sim.world_mut().get_mut::<VisitedPlaces>(entity).unwrap();
    visited.0.insert(zone, SimTime(7));
    let mut known = sim.world_mut().get_mut::<KnownPlaces>(entity).unwrap();
    known.recent.retain(|&p| p != zone);
    let mut renamed = edited("zone", |file, text| {
        let text = text.replace("\"main_street\"", "\"allee\"");
        vec![(file.to_owned(), text)]
    });
    give_role(&mut renamed, "bottle_collector");
    let mut items = sim.world_mut().resource_mut::<Items>();
    let loose: Vec<ItemChange> = (items.loose_in(zone))
        .map(|(item, _)| ItemChange::Depart {
            item,
            reason: DepartReason::Disposal,
        })
        .collect();
    items.apply(&loose).unwrap();
    let state = round_trip(&sim);
    let Err(RestoreError::Content(problems)) = SimWorld::restore(state.clone(), &renamed, None)
    else {
        panic!("geladen");
    };
    assert_eq!(problems, ["Ort `mini/main_street` fehlt"]);

    let visits = |sim: &SimWorld| -> BTreeMap<String, SimTime> {
        let names = sim.snapshot().places;
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let visited = sim.world().get::<VisitedPlaces>(entity).unwrap();
        let named = visited.0.iter().map(|(p, &at)| (names[p].clone(), at));
        named.collect()
    };
    let mut expected = visits(&sim);
    assert_eq!(expected.remove("mini/main_street"), Some(SimTime(7)));
    // Nichts sonst im Stand steht noch auf dem Platz.
    let mut state = state;
    state.objects.retain(|o| o.place != zone);
    let (loaded, _) = SimWorld::restore(state, &renamed, None).unwrap();
    assert_eq!(visits(&loaded), expected);
    runs_on(&loaded, &renamed);
}

/// Content, in dem der Stehtisch der Behälter `container` ist, mit einem Task,
/// der etwas hineinlegt.
fn with_bin(container: Option<ContainerDef>) -> Registry {
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let task = r#"#![enable(implicit_some)]
        TasksFile(tasks: [Task(
            id: "test.put_into",
            inputs: ["item", "bin"],
            steps: [Interact(id: "item.put_into", at: "$bin", item: "$item")],
            max_duration: Hours(1),
        )])"#;
    registry.load_tasks_str(task).unwrap();
    registry
        .objects
        .get_mut("standing_table")
        .unwrap()
        .container = container;
    registry
}

fn public_bin() -> ContainerDef {
    ContainerDef {
        volume: 4,
        accepts: Vec::new(),
        public: true,
    }
}

fn refusals(state: SimState, registry: &Registry) -> Vec<String> {
    match SimWorld::restore(state, registry, None) {
        Err(RestoreError::Content(problems)) => problems,
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("geladen"),
    }
}

/// Herrenloses, das nach einer Änderung am Content niemand mehr nehmen könnte,
/// lehnt das Laden mit Namen ab; mit dem Objekt darf es verschwinden.
#[test]
fn stranded_items_are_refused_by_name() {
    let registry = with_bin(Some(public_bin()));
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let key = "kiosk_table_1";
    let bin = object_id("mini", key);
    let create = ItemChange::Create {
        good: "snack".into(),
        qty: 1,
        owner: None,
        status: ItemStatus::Owned,
        at: ItemLocation::InObject { object: bin },
        reason: CreateReason::Initial,
    };
    let mut items = sim.world_mut().resource_mut::<Items>();
    let item = items.apply(&[create]).unwrap().ids[0];
    let state = round_trip(&sim);
    let edited = |edit: &dyn Fn(&mut ContainerDef)| {
        let mut container = public_bin();
        edit(&mut container);
        with_bin(Some(container))
    };
    let mut sizeless = with_bin(Some(public_bin()));
    sizeless.goods.get_mut("snack").unwrap().size = None;
    for (name, changed) in [
        ("kein Behälter", with_bin(None)),
        ("privat", edited(&|c| c.public = false)),
        ("andere Ware", edited(&|c| c.accepts = vec!["tool".into()])),
        ("ohne Größe", sizeless),
    ] {
        let problems = refusals(state.clone(), &changed);
        let start = format!("{item} (snack, ");
        let is_named = |p: &String| p.starts_with(&start) && p.contains(&format!("in {bin}"));
        assert!(
            problems.len() == 1 && is_named(&problems[0]),
            "{name}: {problems:?}"
        );
    }
    let snack = edited(&|c| c.accepts = registry.goods["snack"].tags.clone());
    for unchanged in [&snack, &edited(&|c| c.volume = 9)] {
        let (_, report) = SimWorld::restore(state.clone(), unchanged, None).unwrap();
        assert_eq!(report, LoadReport::default());
    }

    // Tisch fort und sein Typ kein Behälter mehr: Der Inhalt geht mit ihm ab.
    let gone = without("bin_gone", key, "");
    let (loaded, report) = SimWorld::restore(state, &gone, None).unwrap();
    assert_eq!(removed(&report), [bin]);
    assert!(loaded.world().resource::<Items>().get(item).is_none());
    runs_on(&loaded, &gone);

    // Lose liegt nur, was eine Größe hat.
    let (mut registry, mut sim) = mini();
    let stop = place(&sim, "tram_stop");
    let item = sim.place_loose_for_test("snack", None, stop, SimTime(0));
    registry.goods.get_mut("snack").unwrap().size = None;
    let problems = refusals(round_trip(&sim), &registry);
    assert_eq!(
        problems,
        [format!("{item} (snack) lose in {stop}, ohne Größe")]
    );
}

/// Wer etwas in einen Behälter legen will, den es so nicht mehr gibt, bricht beim
/// Laden ohne Malus ab und behält es.
#[test]
fn changed_container_releases_who_is_on_the_way() {
    let registry = with_bin(Some(public_bin()));
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let (id, home) = {
        let homes = &sim.world().resource::<Households>().0;
        let household = homes.values().find(|h| h.unit == "b_flat_5").unwrap();
        (household.members[0], household.home)
    };
    let now = sim.now();
    assert!(sim.park_agent_for_test(id, home.unwrap(), now + SimTime::TICKS_PER_HOUR));
    let world = sim.world_mut();
    let entity = world.resource::<AgentIndex>().0[&id];
    let create = ItemChange::Create {
        good: "snack".into(),
        qty: 1,
        owner: crate::economy::household_account(world, entity),
        status: ItemStatus::Owned,
        at: ItemLocation::Carried {
            agent: id,
            slot: CarrySlot::RightHand,
        },
        reason: CreateReason::Initial,
    };
    let mut items = world.resource_mut::<Items>();
    let item = items.apply(&[create]).unwrap().ids[0];
    let bin = object_id("mini", "kiosk_table_1");
    let choice = crate::execution::TaskChoice {
        task_id: "test.put_into".into(),
        bindings: BTreeMap::from([
            ("item".to_owned(), Binding::Item(item)),
            ("bin".to_owned(), Binding::Object(bin)),
        ]),
        first_target: None,
    };
    let access = crate::ai::agent_access(world, entity);
    let outcome = crate::execution::begin_task(world, id, entity, choice, &access);
    assert!(matches!(outcome, BeginOutcome::Travelling { .. }));
    check_reloads(&sim, &registry, "unterwegs zum Einlegen", 1);

    let changed = with_bin(None);
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &changed, None).unwrap();
    assert!(aborted(&report).contains(&id), "{report:?}");
    let world = loaded.world();
    let entity = world.resource::<AgentIndex>().0[&id];
    assert!(world.get::<CurrentTask>(entity).is_none());
    let penalties = world.get::<TaskPenalties>(entity);
    assert!(penalties.is_none_or(|p| !p.active("test.put_into", now)));
    let post = world.resource::<Items>().get(item).unwrap();
    assert!(matches!(post.location, ItemLocation::Carried { agent, .. } if agent == id));
    runs_on(&loaded, &changed);
}

/// Neue Möbel stehen nach dem Laden da; ein ab Start kaputtes hat seinen Defekt.
#[test]
fn new_furniture_appears() {
    let (_, mut sim) = mini();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let line = placement("a_flat_1_radiator");
    let more = format!(
        "{line}\nPlacedObjectDef(id: \"neu\", object_type: \"radiator\", broken: Some(true)),"
    );
    let registry = without("new", "a_flat_1_radiator", &more);
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    let id = object_id("mini", "neu");
    assert!(matches!(
        report.corrections.as_slice(),
        [Correction::ObjectAdded { object, .. }] if *object == id
    ));
    assert!(loaded.defects().open_at(id).is_some());
    runs_on(&loaded, &registry);
}

/// Eine geänderte Interaktion bricht genau die ab, die sie gerade nutzen; eine
/// Änderung an etwas Unbenutztem niemanden.
#[test]
fn changed_definitions_abort_their_users() {
    let (_, mut sim) = mini();
    sim.run_until(SimTime::at(1, 1, 0) + 5, true);
    let sleepers: Vec<AgentId> = {
        let world = sim.world();
        let agents = world.resource::<AgentIndex>().0.iter();
        let sleeping = agents.filter(|&(_, &e)| {
            world
                .get::<CurrentTask>(e)
                .is_some_and(|t| t.task_id == "bed.sleep")
        });
        sleeping.map(|(&id, _)| id).collect()
    };
    assert!(sleepers.len() > 5);
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let sleep = registry.interactions.get_mut("bed.sleep").unwrap();
    sleep.tags.push("neu".into());
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(aborted(&report), sleepers);
    assert_eq!(report.corrections.len(), sleepers.len());
    runs_on(&loaded, &registry);

    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let tv = registry.interactions.get_mut("tv.watch").unwrap();
    tv.tags.push("neu".into());
    // Ein anderer Anzeigename weckt niemanden.
    registry.interactions.get_mut("bed.sleep").unwrap().name = "Schlummern".into();
    let (_, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
}

/// Kann ein Typ erst nach dem Speichern ausfallen und führt er einen neuen
/// Zustand, bekommen seine Objekte beides; umgekehrt endet der Zufall.
#[test]
fn objects_follow_their_type() {
    let (_, mut sim) = mini();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let state_of = |sim: &SimWorld, key: &str| {
        let world = sim.world();
        let entity = world.resource::<ObjectIndex>().0[&object_id("mini", key)];
        world.get::<ObjectState>(entity).unwrap().clone()
    };
    assert!(state_of(&sim, "a_flat_1_tv").wear_rng.is_none());
    assert!(state_of(&sim, "a_flat_1_faucet").wear_rng.is_some());
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let sink = registry.objects["kitchen_sink"].wear;
    let tv = registry.objects.get_mut("tv").unwrap();
    tv.wear = sink;
    tv.state.insert("staub".into(), StateValue::Int(3));
    registry.objects.get_mut("kitchen_sink").unwrap().wear = Default::default();
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    let updated: BTreeSet<&str> = report
        .corrections
        .iter()
        .map(|c| match c {
            Correction::ObjectUpdated { type_id, .. } => type_id.as_str(),
            other => panic!("{other}"),
        })
        .collect();
    assert_eq!(updated, BTreeSet::from(["kitchen_sink", "tv"]));
    let tv = state_of(&loaded, "a_flat_1_tv");
    assert!(tv.wear_rng.is_some());
    assert_eq!(tv.values["staub"], StateValue::Int(3));
    assert!(state_of(&loaded, "a_flat_1_faucet").wear_rng.is_none());
    runs_on(&loaded, &registry);
}

/// Ein Ruf auf eine geänderte Interaktion verfällt; wer noch ansteht, ruft neu.
#[test]
fn changed_interaction_drops_its_calls() {
    let (_, mut sim) = mini();
    // Nicht im Tick des Rufs, sonst gliche ein neuer dem alten.
    let (key, raised_at) = run_until_found(&mut sim, |world| {
        let now = world.resource::<Clock>().now;
        let mut calls = world.resource::<Calls>().iter();
        calls.find_map(|(key, call)| (call.raised_at < now).then(|| (key.clone(), call.raised_at)))
    });
    let name = format!("task:{}", key.interaction);
    assert!(sim.snapshot().definitions.contains_key(&name));
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let interaction = registry.interactions.get_mut(&key.interaction).unwrap();
    interaction.tags.push("neu".into());
    let (loaded, _) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    let calls = loaded.world().resource::<Calls>();
    assert!(calls.get(&key).is_none_or(|c| c.raised_at > raised_at));
    runs_on(&loaded, &registry);
}

/// Wer auf die Reparatur wartet, steht nicht am Objekt, ist aber daran gebunden:
/// Fehlt es oder ändert sich der Task, endet das Warten, ohne dass die Anfahrt
/// etwas kostet.
#[test]
fn waiting_customer_is_released_for_free() {
    let (_, mut sim) = mini();
    sim.run_until(SimTime::at(0, 9, 0), true);
    let (owner, bed) = order_repair(&mut sim);
    run_until_found(&mut sim, |world| {
        let job = world.resource::<CraftJobs>().for_object(bed)?;
        matches!(job.status, crate::craft::JobStatus::Underway { .. }).then_some(())
    });
    let gone = without("ordered", "b_flat_5_bed_1", "");
    let mut changed = Registry::load_dir(content_dir()).unwrap();
    let task = changed.tasks.get_mut("defect.order_repair").unwrap();
    task.max_duration = city_content::GameDuration::Hours(95);
    for registry in [gone, changed] {
        let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
        assert!(aborted(&report).contains(&owner));
        assert_eq!(loaded.ledger(), sim.ledger());
        assert_eq!(loaded.craft_jobs().counters.call_outs, 0);
        assert!(loaded.craft_jobs().for_object(bed).is_none());
        runs_on(&loaded, &registry);
    }
}

/// Eine fehlende Heizung heizt nicht mehr und steht in keinem Index.
#[test]
fn missing_radiator_is_gone_from_the_climate() {
    let (_, mut sim) = mini();
    sim.run_until(SimTime::at(0, 12, 0), true);
    let id = object_id("mini", "a_flat_1_radiator");
    let heaters = |sim: &SimWorld| sim.world().resource::<RoomClimate>().heater_ids();
    assert!(heaters(&sim).contains(&id));
    let registry = without("radiator", "a_flat_1_radiator", "");
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(removed(&report), [id]);
    assert!(!heaters(&loaded).contains(&id));
    runs_on(&loaded, &registry);
}

/// Nachrichten zu einem verschwundenen Objekt fallen weg, die übrigen bleiben. Eine
/// Reparatur meldet das Laden nicht.
#[test]
fn messages_about_missing_objects_are_dropped() {
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    let [radiator, faucet] = ["radiator", "faucet"].map(|key| {
        let id = object_id("mini", &format!("a_flat_2_{key}"));
        assert!(sim.fail_object_for_test(id));
        id
    });
    sim.run_until(SimTime::at(0, 1, 0), true);
    let messages = |sim: &SimWorld| sim.player_messages().cloned().collect::<Vec<_>>();
    let before = messages(&sim);
    assert_eq!(before.len(), 2);
    let registry = without("radiator_mail", "a_flat_2_radiator", "");
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(removed(&report), [radiator]);
    assert_eq!(messages(&loaded), before[1..]);
    assert!(matches!(
        &before[1].kind,
        crate::player::MessageKind::Defect { object, .. } if *object == faucet
    ));
    assert_unreferenced(&loaded, radiator);
    runs_on(&loaded, &registry);
}

/// Wahl und Meldung zu einem verschwundenen Objekt fallen weg, die übrigen Eingaben
/// bleiben liegen. Ohne Spieler arbeitet sie niemand ab.
#[test]
fn pending_input_about_missing_objects_is_dropped() {
    use crate::intents::PlayerCommand;
    let (_, mut sim) = mini();
    let [radiator, faucet] =
        ["radiator", "faucet"].map(|key| object_id("mini", &format!("a_flat_2_{key}")));
    for object in [radiator, faucet] {
        let choose = Intent::ChooseInteraction {
            object,
            interaction: "faucet.drink".into(),
        };
        for intent in [choose, Intent::ReportDefect { object }] {
            sim.push_intent(SimTime(3), intent).unwrap();
        }
    }
    sim.run_until(SimTime(10), true);
    let before = sim.inputs().pending_choices.clone();
    assert_eq!(before.len(), 4);
    let registry = without("radiator_input", "a_flat_2_radiator", "");
    let (loaded, _) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(loaded.inputs().pending_choices, before[2..]);
    assert_eq!(before[3], PlayerCommand::ReportDefect { object: faucet });
}

/// Ein Stand von vor dem Postfach lädt mit leerem.
#[test]
fn state_without_mailbox_loads_it_empty() {
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    sim.run_until(SimTime::at(0, 1, 0), true);
    assert_eq!(sim.player_messages().len(), 0);
    let new = bytes(&sim);
    // MessagePack: Schlüssel samt leerem Wert fort, im Stand ein Feld weniger.
    let field = b"\xa7mailbox\x82\xa8messages\x90\xa7next_id\x00";
    let (mut old, found) = replace_bytes(&new, field, b"");
    assert_eq!((found, old[0]), (1, 0xde), "Kopf mit 16-Bit-Länge");
    old[2] -= 1;
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert_eq!(report, LoadReport::default());
    assert!(bytes(&loaded) == new);
    runs_on(&loaded, &registry);
}

/// Mitten im Zeitraffer gespeichert endet er im selben Tick aus demselben Grund, und
/// ein Stand von vorher lädt ohne.
#[test]
fn lapse_survives_and_is_absent_in_old_states() {
    let (registry, mut sim) = mini();
    let player = spawn_player(&registry, &mut sim);
    for need in registry.needs.keys() {
        assert!(sim.set_need_for_test(player, need, 100.0));
    }
    let new = bytes(&sim);
    let (mut old, found) = replace_bytes(&new, b"\xa5lapse\xc0", b"");
    assert_eq!((found, old[0]), (1, 0xde), "Kopf mit 16-Bit-Länge");
    old[2] -= 1;
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, _) = SimWorld::restore(state, &registry, None).unwrap();
    assert!(bytes(&loaded) == new);

    let choose = Intent::ChooseInteraction {
        object: object_id("mini", "a_flat_2_bed"),
        interaction: "bed.sleep".into(),
    };
    let until = Some(SimTime(50_001));
    let goal = Intent::SetLapse(Some(city_core::LapseGoal { until }));
    // Auch in der Warteschlange, und dort mit Namen statt Nummer.
    sim.push_intent(SimTime(0), choose).unwrap();
    sim.push_intent(SimTime(0), goal).unwrap();
    let (_, named) = replace_bytes(&bytes(&sim), b"\xa8SetLapse\x81\xa5until\xcd\xc3\x51", b"");
    assert_eq!(named, 1);
    // Schon beim Beginn kritisch: Ginge das beim Laden verloren, hielte er sofort.
    assert!(sim.set_need_for_test(player, "hunger", 10.0));
    let mut loaded = reload(&sim, &registry);
    for run in [&mut sim, &mut loaded] {
        run.run_until(SimTime(20_000), true);
    }
    let lapse = sim.lapse().unwrap();
    assert!(lapse.critical.contains("hunger") && lapse.task.is_some());
    assert_eq!(sim.lapse(), loaded.lapse());
    let mut again = reload(&loaded, &registry);
    assert_eq!(again.lapse(), loaded.lapse());
    for run in [&mut sim, &mut loaded, &mut again] {
        let stop = run.run_until_halt(SimTime(60_000), true);
        assert_eq!(
            (stop, run.now()),
            (crate::player::Stop::Halt, SimTime(50_001))
        );
    }
    assert_eq!(sim.last_halt(), again.last_halt());
    let hashes = [&mut sim, &mut loaded, &mut again].map(|s| s.state_hash());
    assert_eq!(hashes, [hashes[0]; 3]);
    // Mit dem Laden ist der Grund vergessen, er war nur für die Anzeige.
    assert_eq!(reload(&again, &registry).last_halt(), None);
}

/// Eine geänderte Definition kostet weder den Handwerker einen Versuch noch
/// jemanden eine Anfahrt.
#[test]
fn changed_craft_job_is_free() {
    let (_, mut sim) = mini();
    let bed = object_id("mini", "b_flat_5_bed_1");
    assert!(sim.fail_object_for_test(bed));
    run_until_found(&mut sim, |world| {
        let mut jobs = world.resource::<CraftJobs>().active.values();
        jobs.any(|j| matches!(j.status, crate::craft::JobStatus::Underway { .. }))
            .then_some(())
    });
    let mut registry = Registry::load_dir(content_dir()).unwrap();
    let craft = registry.tasks.get_mut("craft.job").unwrap();
    craft.max_duration = city_content::GameDuration::Hours(9);
    let before = sim.craft_jobs().for_object(bed).unwrap().clone();
    let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
    assert_eq!(aborted(&report), [before.status.agent().unwrap()]);
    let after = loaded.craft_jobs().for_object(bed).unwrap();
    assert_eq!(after.attempts, before.attempts);
    assert_eq!(after.status, crate::craft::JobStatus::Queued);
    assert_eq!(loaded.craft_jobs().counters.call_outs, 0);
    assert_eq!(loaded.ledger(), sim.ledger());
    runs_on(&loaded, &registry);
}

/// Was das Laden nicht richten kann, nennt der Fehler beim Namen.
#[test]
fn other_changes_are_refused_by_name() {
    let (registry, sim) = mini();
    let state = round_trip(&sim);
    let fresh = || Registry::load_dir(content_dir()).unwrap();
    let refusal = |edit: &dyn Fn(&mut Registry)| {
        let mut registry = fresh();
        edit(&mut registry);
        match SimWorld::restore(state.clone(), &registry, None) {
            Err(RestoreError::Content(problems)) => problems.join("\n"),
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("geladen"),
        }
    };
    let role = refusal(&|r| drop(r.roles.remove("baker")));
    assert_eq!(role, "Rolle `baker` fehlt");
    let good = refusal(&|r| drop(r.goods.remove("bread")));
    assert_eq!(good, "Ware `bread` fehlt");
    let empties = refusal(&|r| drop(r.goods.remove("beer_crate_empty")));
    assert_eq!(empties, "Ware `beer_crate_empty` fehlt");
    let need = refusal(&|r| drop(r.needs.remove("fun")));
    assert_eq!(need, "Bedürfnis `fun` fehlt im Content");

    // Ein umbenannter Ort, den Bewohner kennen.
    let renamed = edited("rename", |file, text| {
        vec![(
            file.to_owned(),
            text.replace("\"bakery_shop\"", "\"laden\""),
        )]
    });
    let Err(RestoreError::Content(problems)) = SimWorld::restore(state.clone(), &renamed, None)
    else {
        panic!("geladen");
    };
    assert_eq!(problems, ["Ort `mini/bakery_shop` fehlt"]);

    // Ein Ort, den nur ein loser Gegenstand nennt. Vorläufig, Frage an Peter
    // (Notiz 0046).
    let renamed = edited("loose", |file, text| {
        vec![(file.to_owned(), text.replace("\"a_cellar\"", "\"gewölbe\""))]
    });
    assert!(SimWorld::restore(state.clone(), &renamed, None).is_ok());
    let (_, mut lost) = mini();
    let cellar = place(&lost, "a_cellar");
    lost.place_loose_for_test("snack", None, cellar, SimTime(0));
    let Err(RestoreError::Content(problems)) = SimWorld::restore(round_trip(&lost), &renamed, None)
    else {
        panic!("geladen");
    };
    assert_eq!(problems, ["Ort `mini/a_cellar` fehlt"]);

    // Eine umbenannte Wohnung mit denselben Räumen.
    let renamed = edited("unit", |file, text| {
        vec![(
            file.to_owned(),
            text.replace("\"a_flat_1\"", "\"a_flat_neu\""),
        )]
    });
    let Err(RestoreError::Content(problems)) = SimWorld::restore(state.clone(), &renamed, None)
    else {
        panic!("geladen");
    };
    assert_eq!(problems, ["Einheit `mini/a_flat_1` fehlt"]);

    // Zwei Gebäude tauschen die Eigentümer: Alle Konten gibt es noch, aber die
    // laufenden Verträge zahlten an den falschen Vermieter.
    let swapped = edited("landlord", |file, text| {
        let text = text.replace("\"landlord_a\"", "\"tausch\"");
        let text = text.replace("\"landlord_b\"", "\"landlord_a\"");
        vec![(
            file.to_owned(),
            text.replace("\"tausch\"", "\"landlord_b\""),
        )]
    });
    let Err(RestoreError::Content(problems)) = SimWorld::restore(state.clone(), &swapped, None)
    else {
        panic!("geladen");
    };
    let moved = |c: &&Contract| c.unit.0.starts_with("mini/a_") || c.unit.0.starts_with("mini/b_");
    let expected = sim.contracts().active.values().filter(moved).count();
    assert_eq!(problems.len(), expected, "{problems:#?}");
    let first = "Vermieter von `mini/a_flat_1`: im Stand Eigentümer mini/landlord_a, \
                 im Content Eigentümer mini/landlord_b";
    assert!(problems.iter().any(|p| p == first), "{problems:#?}");

    // Gehört das Haus jetzt der Stadt, gibt es dort keine Mietverträge.
    let city = edited("city", |file, text| {
        vec![(file.to_owned(), text.replace("\"landlord_c\"", "\"city\""))]
    });
    let Err(RestoreError::Content(problems)) = SimWorld::restore(state.clone(), &city, None) else {
        panic!("geladen");
    };
    let none = "Vermieter von `mini/c_flat_1`: im Stand Eigentümer mini/landlord_c, \
                im Content keiner";
    assert!(problems.iter().any(|p| p == none), "{problems:#?}");

    let mut unknown = state;
    unknown.districts = vec!["nirgends".into()];
    let error = SimWorld::restore(unknown, &registry, None).err().unwrap();
    assert!(
        error.to_string().contains("Viertel `nirgends` fehlt"),
        "{error}"
    );
}

/// Ein Stand, der sich selbst widerspricht, ist ein Fehler und kein Absturz.
#[test]
fn contradictions_are_errors() {
    let (registry, mut sim) = mini();
    sim.run_until(SimTime::at(1, 1, 0), true);
    let mut state = round_trip(&sim);
    state.objects.clear();
    let error = SimWorld::restore(state, &registry, None).err().unwrap();
    assert!(matches!(error, RestoreError::Corrupt(_)), "{error}");

    // Ein Ziel ohne Objekt und ohne Gegenstand gibt es nicht.
    let mut state = round_trip(&sim);
    let mut targets = state.agents.iter_mut().filter_map(|a| a.task.as_mut());
    let target = targets.find_map(|t| t.target.as_mut()).unwrap();
    target.object_id = ObjectId::NONE;
    let error = SimWorld::restore(state, &registry, None).err().unwrap();
    assert!(matches!(error, RestoreError::Corrupt(_)), "{error}");

    // Ansprüche (Issue #79): ohne Interaktion, ohne Posten, und Durchsuchen ohne
    // Anspruch.
    fill_bin(&mut sim, 2);
    let searcher = start_search(&mut sim);
    let idle = AgentId(searcher.raw() + 1);
    let corrupt = |change: &dyn Fn(&mut ItemClaims)| {
        let mut state = round_trip(&sim);
        change(&mut state.claims);
        let error = SimWorld::restore(state, &registry, None).err();
        assert!(matches!(error, Some(RestoreError::Corrupt(_))), "{error:?}");
    };
    corrupt(&|claims| drop(claims.0.remove(&searcher)));
    corrupt(&|claims| {
        let claim = claims.0.remove(&searcher).unwrap();
        claims.0.insert(idle, claim);
    });
    corrupt(&|claims| {
        let claim = claims.0.get_mut(&searcher).unwrap();
        claim.items.push(ItemId(u32::MAX));
    });
}

/// Ein Stand von vor dem Rückblick beginnt ihn beim Laden, mit dem Kontostand und dem
/// Postfach von da: Der nächste stimmt mit der Kasse überein. Ohne Spieler steht nichts
/// davon im Stand.
#[test]
fn state_without_recap_begins_it_on_load() {
    let (registry, mut sim) = mini();
    assert!(sim.player_recap().is_none());
    assert_eq!(replace_bytes(&bytes(&sim), b"\xa5recap", b"").1, 0);
    let player = spawn_player(&registry, &mut sim);
    let household = sim.player_household().unwrap();
    let account = crate::economy::AccountId::Household(household);
    assert!(sim.fail_object_for_test(object_id("mini", "a_flat_2_faucet")));
    sim.run_until(SimTime::at(0, 1, 0), true);
    assert_eq!(sim.player_messages().len(), 1);
    crate::test_support::debit(&mut sim, &account, Money(1_234));
    let balance = sim.ledger().balance(&account).unwrap();
    // Was ein Stand von vorher nicht hat.
    sim.world_mut().resource_mut::<Ledger>().recap = None;
    assert_eq!(replace_bytes(&bytes(&sim), b"\xa5recap", b"").1, 0);
    let mut loaded = reload(&sim, &registry);
    let open = &loaded.player_recap().unwrap().open;
    assert_eq!((open.since, open.opening), (sim.now(), balance));
    assert_eq!((open.first_message, open.change()), (1, Money::ZERO));
    // Beim zweiten Laden bleibt er, wie er ist.
    let later = SimTime::at(0, 2, 0);
    loaded.run_until(later, true);
    assert_eq!(
        reload(&loaded, &registry).player_recap(),
        loaded.player_recap()
    );
    assert_eq!(loaded.player(), Some(player));
}

/// Ein Stand von vor den Gelegenheitsjobs (Issue #170) kennt weder das Brett noch die drei
/// Möbel dafür. Er lädt mit leerem Brett, und der nächste Takt hängt aus, was es heute gibt.
#[test]
fn state_without_gigs_loads() {
    use crate::player::{GigBoard, GigWork};
    let keys = ["community_board", "kiosk_pallet", "kiosk_rack"];
    let before = edited("gigs", |file, mut text| {
        if file == "districts/mini.ron" {
            for key in keys {
                text = text.replace(&placement(key), "");
            }
        }
        vec![(file.to_owned(), text)]
    });
    let mut sim = SimWorld::new(1, &before);
    sim.populate_district(&before, "mini").unwrap();
    spawn_player(&before, &mut sim);
    sim.run_until(SimTime::at(0, 10, 1), true);
    sim.world_mut().insert_resource(GigBoard::default());
    // MessagePack: Schlüssel samt leerem Wert fort, im Stand ein Feld weniger.
    let field = b"\xa4gigs\x85\xa3day\xc0\xa6crates\xc0\xa6repair\xc0\xa5taken\xc0\xa6passed\x90";
    let (mut old, found) = replace_bytes(&bytes(&sim), field, b"");
    assert_eq!((found, old[0]), (1, 0xde), "Kopf mit 16-Bit-Länge");
    old[2] -= 1;
    let registry = Registry::load_dir(content_dir()).unwrap();
    let state = rmp_serde::from_slice(&old).unwrap();
    let (mut loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    let added = report.corrections.iter().filter_map(|c| match c {
        Correction::ObjectAdded { object, .. } => Some(*object),
        _ => None,
    });
    let want = keys.map(|key| object_id("mini", key));
    assert_eq!(added.collect::<BTreeSet<_>>(), BTreeSet::from(want));
    assert_eq!(report.corrections.len(), 3, "{report:?}");
    assert!(loaded.player_gigs().is_empty());
    loaded.run_until(SimTime::at(0, 10, 6), true);
    let gigs = loaded.player_gigs();
    assert!(
        matches!(gigs[..], [ref g] if matches!(g.work, GigWork::Crates { left: 6, .. })),
        "{gigs:?}"
    );
    runs_on(&loaded, &registry);
}

/// Fehlt die Palette oder das Regal, fällt der angenommene Kistenjob weg, samt der Kiste in
/// der Hand; die Reparatur hängt weiter aus.
#[test]
fn missing_pallet_or_rack_ends_the_crate_gig() {
    use crate::player::{GigBoard, GigKind, GigWork};
    let (registry, mut sim) = mini();
    let faucet = object_id("mini", "b_flat_5_faucet");
    sim.run_until(SimTime::at(0, 8, 59), true);
    assert!(sim.fail_object_for_test(faucet));
    let defect = sim
        .world()
        .resource::<crate::maintenance::Defects>()
        .by_object[&faucet];
    let now = sim.now();
    crate::maintenance::file_report(sim.world_mut(), defect, AgentId(1), None, now);
    let id = spawn_player(&registry, &mut sim);
    sim.run_until(SimTime::at(0, 9, 6), true);
    assert_eq!(sim.player_gigs().len(), 2, "{:?}", sim.player_gigs());
    sim.world_mut().resource_mut::<GigBoard>().taken = Some(GigKind::Crates);
    sim.push_intent(sim.now(), stand_in(&sim, "sidewalk_d"))
        .unwrap();
    sim.step();
    let pick = Intent::ChooseInteraction {
        object: object_id("mini", "kiosk_pallet"),
        interaction: "gig.pick_crate".into(),
    };
    sim.push_intent(sim.now(), pick).unwrap();
    sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
    assert!(sim.player_carries_crate());
    for key in ["kiosk_pallet", "kiosk_rack"] {
        let registry = without(key, key, "");
        let (loaded, report) = SimWorld::restore(round_trip(&sim), &registry, None).unwrap();
        let object = object_id("mini", key);
        assert_eq!(removed(&report), [object]);
        let items = loaded.world().resource::<Items>();
        assert!(items.iter().all(|(_, i)| i.good != "delivery_crate"));
        assert_eq!(items.conservation_gap("delivery_crate"), 0);
        assert_eq!(items.carried_by(id).count(), 0);
        let gigs = loaded.player_gigs();
        assert!(
            matches!(gigs[..], [ref g] if !g.taken && matches!(g.work, GigWork::Repair { .. })),
            "{key}: {gigs:?}"
        );
        assert_unreferenced(&loaded, object);
        runs_on(&loaded, &registry);
    }
}

/// Ein Stand von vor den Lichtschaltern (Issue #247) kennt weder gestellte Lampen noch
/// offene Türen. Er lädt ohne beide und läuft weiter.
#[test]
fn state_without_lamps_and_doors_loads() {
    use crate::player::{HandLamps, OpenDoors};
    let (registry, mut sim) = mini();
    spawn_player(&registry, &mut sim);
    sim.run_until(SimTime::at(0, 10, 1), true);
    sim.world_mut().insert_resource(HandLamps::default());
    // MessagePack: beide Schlüssel samt leerem Wert fort, im Stand zwei Felder weniger.
    let mut old = bytes(&sim);
    for field in [b"\xaahand_lamps\x80", b"\xaaopen_doors\x90"] {
        let (less, found) = replace_bytes(&old, field, b"");
        assert_eq!((found, less[0]), (1, 0xde), "Kopf mit 16-Bit-Länge");
        old = less;
        old[2] -= 1;
    }
    let state = rmp_serde::from_slice(&old).unwrap();
    let (loaded, report) = SimWorld::restore(state, &registry, None).unwrap();
    assert!(report.corrections.is_empty(), "{report:?}");
    let world = loaded.world();
    assert_eq!(*world.resource::<HandLamps>(), HandLamps::default());
    assert_eq!(*world.resource::<OpenDoors>(), OpenDoors::default());
    assert!(bytes(&loaded) == bytes(&sim));
    runs_on(&loaded, &registry);
}
