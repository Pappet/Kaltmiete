//! Gemeinsame Testhelfer: kleines Testviertel und Hilfen zum Wecken.

use crate::ai::{KnownPlaces, PlaceIndex};
use crate::components::{Agent, Needs};
use crate::economy::{AccountDirectory, AccountId, Ledger};
use crate::execution::{AbortReason, CurrentTask, TaskEvent, TaskEventKind};
use crate::goods::{CreateReason, ItemChange, ItemLocation, ItemStatus, Items};
use crate::objects::{ObjectIndex, SmartObject};
use crate::scheduler::{SimLod, WakeQueue};
use crate::world::{Clock, SimWorld};
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{AgentId, ItemId, Money, ObjectId, PlaceId, SimTime};
use city_nav::{
    AgentShape, NavBackend, NavBuildInput, NavError, NavMeshData, NavPath, NavSettings, TileId,
    Vec3,
};
use std::collections::BTreeMap;
use std::path::Path;

/// Kleines Testviertel: Wohnung (Wohnraum, Bad) und Bäckerei (Mo–Sa 07:00–18:00)
/// im selben Haus, verbunden über die Straße.
pub(crate) const DISTRICT: &str = r#"
DistrictDef(
    id: "ai_test",
    name: "KI-Testviertel",
    buildings: [
        BuildingDef(
            id: "house_a",
            name: "Haus A",
            address: "Teststraße 1",
            owner: "landlord_a",
            floors: 1,
            units: [
                UnitDef(
                    id: "apt_1",
                    kind: Apartment,
                    name: "Wohnung 1",
                    rooms: [
                        RoomDef(
                            id: "apt_1_living",
                            kind: "living",
                            floor: 0,
                            rect: GridRect(x: 0, y: 0, w: 8, h: 8),
                            access: HouseholdOnly,
                            capacity: 4,
                        ),
                        RoomDef(
                            id: "apt_1_bath",
                            kind: "bath",
                            floor: 0,
                            rect: GridRect(x: 8, y: 0, w: 4, h: 8),
                            access: HouseholdOnly,
                            capacity: 1,
                        ),
                    ],
                ),
                UnitDef(
                    id: "shop_bakery",
                    kind: Shop,
                    name: "Bäckerei",
                    rooms: [
                        RoomDef(
                            id: "bakery_floor",
                            kind: "bakery",
                            floor: 0,
                            rect: GridRect(x: 12, y: 0, w: 8, h: 8),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday],
                                open_minute: 420,
                                close_minute: 1080,
                            )),
                            capacity: 10,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: [
        OutdoorZoneDef(
            id: "street_main",
            kind: Street,
            rect: GridRect(x: 0, y: 8, w: 20, h: 6),
        ),
    ],
    portals: [
        PortalDef(a: "apt_1_living", b: "apt_1_bath", kind: Passage, position: Some((4.0, 2.0))),
        PortalDef(a: "apt_1_living", b: "street_main", kind: Door(lockable: true), position: Some((2.0, 4.0))),
        PortalDef(a: "bakery_floor", b: "street_main", kind: Door(lockable: true), position: Some((8.0, 4.0))),
    ],
)
"#;

/// Kiosk als zweite Ladeneinheit des Testviertels (Mo–Sa 08:00–18:00),
/// unterhalb der Straße.
pub(crate) const KIOSK_UNIT: &str = r#"
                UnitDef(
                    id: "shop_kiosk",
                    kind: Shop,
                    name: "Kiosk",
                    business: Some("kiosk"),
                    rooms: [
                        RoomDef(
                            id: "kiosk_floor",
                            kind: "kiosk",
                            floor: 0,
                            rect: GridRect(x: 12, y: 14, w: 8, h: 6),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday],
                                open_minute: 480,
                                close_minute: 1080,
                            )),
                            capacity: 6,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: ["#;

/// Frühstück an der Bäckerei-Theke als freie Ein-Akteur-Interaktion
/// (Testkopie, Issue #49).
pub(crate) const TEST_BREAKFAST: &str = "test.breakfast";
/// Imbiss an der Kiosk-Theke als freie Ein-Akteur-Interaktion (Testkopie).
pub(crate) const TEST_SNACK: &str = "test.snack";

pub(crate) fn registry() -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    reg.load_district_str(DISTRICT).unwrap();
    add_counter_meals(&mut reg);
    reg
}

/// Testfixture (Issue #49): Frühstück und Imbiss als freie Ein-Akteur-
/// Interaktionen am Kunden-Slot der Theken, unabhängig vom Content. Seit #49
/// sind `bakery.breakfast` und `kiosk.snack` Tasks über die Kasse; Tests, die
/// etwas anderes prüfen (Wahl, Ausführung, Kompensation, Schlange), nutzen
/// diese Kopien mit den früheren Werten der gleichnamigen Interaktionen.
pub(crate) fn add_counter_meals(reg: &mut Registry) {
    use city_content::{
        Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, Interruptibility,
    };
    use city_core::rules::{Condition, Effect};
    let meal = |id: &str, name: &str, tags: &[&str], minutes: (u64, u64), gains: [i32; 3]| {
        let gains = [
            ("hunger", gains[0]),
            ("thirst", gains[1]),
            ("social", gains[2]),
        ];
        Interaction {
            id: id.to_owned(),
            name: name.to_owned(),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            actors: vec![Actor {
                slot: "customer".into(),
                or_slots: Vec::new(),
                animation: "counter_buy".into(),
            }],
            conditions: vec![Condition::NotObjectFlag("broken".into())],
            duration: DurationSpec::Range(
                GameDuration::Minutes(minutes.0),
                GameDuration::Minutes(minutes.1),
            ),
            modes: vec![ExecutionMode::Npc, ExecutionMode::PlayerAuto],
            interruptible: Interruptibility::Priority(40),
            effects: gains
                .iter()
                .map(|(need, v)| Effect::ChangeNeed((*need).to_owned(), *v))
                .collect(),
            advertises: gains.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect(),
            ends_before_work: false,
            wake_below: Default::default(),
            autopilot_wakes_below: Default::default(),
            per_item: None,
        }
    };
    let meals = [
        (
            "bakery_counter",
            meal(
                TEST_BREAKFAST,
                "Frühstück beim Bäcker (Test)",
                &["eat", "drink", "breakfast"],
                (5, 12),
                [55, 20, 8],
            ),
        ),
        (
            "kiosk_counter",
            meal(
                TEST_SNACK,
                "Imbiss am Kiosk (Test)",
                &["eat", "drink", "shop"],
                (3, 8),
                [35, 35, 5],
            ),
        ),
    ];
    for (object, interaction) in meals {
        let id = interaction.id.clone();
        reg.insert_interaction(interaction).unwrap();
        reg.objects.get_mut(object).unwrap().interactions.push(id);
    }
}

/// Nimmt die Erkältung aus `reg` (Issue #57). Das kleine Testviertel hat keine
/// Heizung: Seine Räume liegen schon am ersten Tag unter 16 °C, und alle würden
/// krank. Für Tests zu Betrieben und Haushalten, die mehrere Tage mit gesunden
/// Bewohnern brauchen.
pub(crate) fn without_cold(reg: &mut Registry) {
    reg.status_effects
        .remove("cold")
        .expect("Status-Effekt `cold`");
}

/// Nimmt alle offenen Stellen aus `reg`: Dann sucht auch der Autopilot des Spielers keine
/// Arbeit (Notiz 0065).
pub(crate) fn without_openings(reg: &mut Registry) {
    for business in reg.businesses.values_mut() {
        business.openings.clear();
    }
}

/// Ohne Gelegenheitsjobs (Issue #170): Nichts hängt aus. Für Vergleiche des Autopilots mit
/// Bewohnern, die keine haben.
pub(crate) fn without_gigs(reg: &mut Registry) {
    for object in reg.objects.values_mut() {
        object
            .tags
            .retain(|tag| tag != city_content::GIG_PALLET_TAG);
        object.interactions.retain(|id| !id.starts_with("gig."));
    }
}

/// Ohne Pfandsammeln des Spielers (Issue #177). Für Vergleiche des Autopilots mit Bewohnern, die
/// das nicht tun.
pub(crate) fn without_foraging(reg: &mut Registry) {
    reg.tasks.retain(|id, _| !crate::ai::forage::is_task(id));
}

/// Ohne den Flaschensammler in `a_flat_1` (Notiz 0081): Er ist arbeitslos wie in
/// `a_flat_4`. Für Tests, in denen niemand Leergut anrühren soll.
pub(crate) fn without_collector(reg: &mut Registry) {
    set_roles(reg, &[("a_flat_1", 3, "unemployed")]);
}

/// Kochen ohne Zutat (Issue #52, Entwurf 3.5): Setzt `stove.cook` in `reg`
/// auf die Fassung vor #52, auch für NPCs. Für Tests, die Kochen als freie
/// Mahlzeit brauchen; sie rufen die Fixture ausdrücklich, damit sichtbar
/// bleibt, wer das alte Verhalten annimmt. Der Content liefert `stove.cook`
/// seit Commit 7 nur für NPCs und mit `ConsumeTag("ingredient")` aus.
pub(crate) fn free_cooking(reg: &mut Registry) {
    use city_content::{
        Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, Interruptibility,
    };
    use city_core::rules::{Condition, Effect};
    let cook = Interaction {
        id: "stove.cook".into(),
        name: "Kochen und essen".into(),
        tags: ["eat", "cook", "dinner"].map(String::from).to_vec(),
        actors: vec![Actor {
            slot: "cook".into(),
            or_slots: Vec::new(),
            animation: "cook_stand".into(),
        }],
        conditions: vec![Condition::NotObjectFlag("broken".into())],
        duration: DurationSpec::Range(GameDuration::Minutes(15), GameDuration::Minutes(30)),
        modes: vec![
            ExecutionMode::Npc,
            ExecutionMode::PlayerActive,
            ExecutionMode::PlayerAuto,
        ],
        interruptible: Interruptibility::Priority(40),
        effects: vec![
            Effect::ChangeNeed("hunger".into(), 65),
            Effect::ChangeNeed("energy".into(), -3),
        ],
        advertises: [("hunger".to_owned(), 65)].into_iter().collect(),
        ends_before_work: false,
        wake_below: Default::default(),
        autopilot_wakes_below: Default::default(),
        per_item: None,
    };
    reg.interactions.insert(cook.id.clone(), cook);
    let stove = reg.objects.get_mut("stove").expect("Objekttyp `stove`");
    if !stove.interactions.iter().any(|i| i == "stove.cook") {
        stove.interactions.push("stove.cook".into());
    }
}

/// Legt `qty` Stück `good` als Bestand des Betriebs in `object`
/// (`CreateReason::Initial`, Issue #51, Entwurf 13.0). Der Betrieb ist das
/// Konto, das [`AccountDirectory::business_by_place`] dem Ort des Objekts
/// zuordnet. Liefert die ID des Postens (ein Partner gleicher Ware wird
/// zusammengefasst).
pub(crate) fn stock(sim: &mut SimWorld, object: ObjectId, good: &str, qty: u32) -> ItemId {
    let world = sim.world_mut();
    let entity = world.resource::<ObjectIndex>().0[&object];
    let place = world
        .get::<SmartObject>(entity)
        .expect("Objekt ohne SmartObject")
        .place;
    let owner = world
        .resource::<AccountDirectory>()
        .business_by_place
        .get(&place)
        .cloned()
        .expect("kein Betrieb am Ort des Objekts");
    let applied = world
        .resource_mut::<Items>()
        .apply(&[ItemChange::Create {
            good: good.into(),
            qty,
            owner: Some(owner),
            status: ItemStatus::Owned,
            at: ItemLocation::InObject { object },
            reason: CreateReason::Initial,
        }])
        .expect("Bestand anlegen");
    applied.ids[0]
}

/// Der Alleinstehende in `a_flat_4` bekommt die Rolle `role`, wie in einem
/// Szenario. Der Flaschensammler aus `a_flat_1` setzt aus, es sammelt sonst niemand.
pub(crate) fn give_role(reg: &mut Registry, role: &str) {
    set_roles(reg, &[("a_flat_4", 1, role), ("a_flat_1", 3, "unemployed")]);
}

/// Setzt Rollen in `mini`: Wohnung, Person gezählt ab 1, Rolle.
fn set_roles(reg: &mut Registry, roles: &[(&str, u32, &str)]) {
    let households = roles.iter().map(|&(unit, member, role)| {
        let household = city_content::HouseholdOverride {
            member_roles: BTreeMap::from([(member, role.into())]),
            ..Default::default()
        };
        (unit.to_owned(), household)
    });
    let scenario = city_content::ScenarioDef {
        name: "Test".into(),
        households: households.collect(),
        ..city_content::ScenarioDef::ad_hoc("mini", 1, 1)
    };
    scenario.apply(reg).unwrap();
}

pub(crate) fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world()
        .resource::<PlaceIndex>()
        .place_id(key)
        .unwrap_or_else(|| panic!("Ort `{key}` fehlt"))
}

/// Setzt alle Bedürfnisse auf 90 (keine Ablenkung) und dann die angegebenen Werte.
pub(crate) fn set_needs(sim: &mut SimWorld, agent: Entity, values: &[(&str, f32)]) {
    let now = sim.now();
    let mut needs = sim.world_mut().get_mut::<Needs>(agent).unwrap();
    for v in needs.values.values_mut() {
        *v = 90.0;
    }
    for (k, v) in values {
        needs.values.insert((*k).to_owned(), *v);
    }
    needs.updated_at = now;
}

/// Weckt den Agenten im aktuellen Tick und lässt genau diesen Tick laufen.
pub(crate) fn decide_now(sim: &mut SimWorld, agent: Entity) {
    let now = sim.now();
    let id = sim.world().get::<Agent>(agent).unwrap().id;
    sim.world_mut().get_mut::<SimLod>(agent).unwrap().next_wake = now;
    sim.world_mut()
        .resource_mut::<WakeQueue>()
        .schedule(id, now);
    sim.step();
}

pub(crate) fn chosen(sim: &SimWorld, agent: Entity) -> Option<CurrentTask> {
    sim.world().get::<CurrentTask>(agent).cloned()
}

pub(crate) fn home_known(sim: &SimWorld) -> KnownPlaces {
    KnownPlaces {
        home: Some(place(sim, "apt_1_living")),
        recent: Vec::new(),
        permanent: Vec::new(),
    }
}

pub(crate) fn spawn_role_agent(
    sim: &mut SimWorld,
    id: u32,
    role: &str,
    workplace: Option<PlaceId>,
    at: PlaceId,
) -> Entity {
    let agent = sim
        .spawn_agent_with_role(AgentId(id), role, workplace)
        .unwrap();
    let known = home_known(sim);
    sim.place_agent(agent, at, known);
    agent
}

/// Sperre nach einem Abbruch in Ticks, wie ausgeliefert.
pub(crate) fn abort_cooldown() -> u64 {
    crate::ai::DecisionRules::default().abort_cooldown_ticks()
}

/// Kleine Welt mit Wohnungen, Bäckerei, Bäcker, Arbeitslosen und Rentnern.
pub(crate) fn busy_world(seed: u64, logging: bool) -> SimWorld {
    let mut reg = registry();
    free_cooking(&mut reg);
    let mut sim = SimWorld::new(seed, &reg);
    sim.set_decision_logging(logging);
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let bakery = place(&sim, "bakery_floor");
    for (id, (ty, at)) in [
        ("bed", living),
        ("stove", living),
        ("tv", living),
        ("sofa", living),
        ("faucet", living),
        ("toilet", bath),
        ("shower", bath),
        ("bakery_counter", bakery),
        ("bakery_oven", bakery),
    ]
    .into_iter()
    .enumerate()
    {
        sim.spawn_object(city_core::ObjectId(id as u32 + 1), ty, at)
            .unwrap();
    }
    spawn_role_agent(&mut sim, 1, "baker", Some(bakery), living);
    for (i, role) in ["unemployed", "retiree", "unemployed", "retiree"]
        .into_iter()
        .enumerate()
    {
        spawn_role_agent(&mut sim, i as u32 + 2, role, None, living);
    }
    sim.spawn_agent(AgentId(40)); // ohne Ort: wartet nur
    sim
}

/// Nimmt `entity` aus dem Dienst: Arbeitsblöcke seiner Tagespläne werden zu
/// Freizeit. Ein Bäcker außer Dienst wird nicht gerufen (#48); Tests, die das
/// Personal selbst steuern, bleiben so frei von Rufen.
pub(crate) fn off_duty(sim: &mut SimWorld, entity: Entity) {
    use crate::day_plan::{BlockKind, DayPlans};
    let mut plans = sim.world_mut().get_mut::<DayPlans>(entity).unwrap();
    let plans = plans.as_mut();
    for block in plans
        .current
        .blocks
        .iter_mut()
        .chain(plans.next.blocks.iter_mut())
    {
        if block.kind == BlockKind::Work {
            block.kind = BlockKind::Leisure;
        }
    }
}

/// Läuft Tick für Tick, bis ein Ereignis `pred` erfüllt (höchstens vier
/// Stunden).
pub(crate) fn run_until_event(
    sim: &mut SimWorld,
    events: &mut Vec<TaskEvent>,
    pred: impl Fn(&TaskEvent) -> bool,
) -> TaskEvent {
    let limit = sim.now() + 4 * SimTime::TICKS_PER_HOUR;
    loop {
        if let Some(e) = events.iter().find(|e| pred(e)) {
            return e.clone();
        }
        assert!(sim.now() < limit, "Ereignis bleibt aus: {events:?}");
        sim.step();
        events.extend(sim.drain_task_events());
    }
}

/// Erster Abbruch in den Ereignissen: Zeitpunkt und Grund.
pub(crate) fn aborted(events: &[TaskEvent]) -> Option<(SimTime, AbortReason)> {
    events.iter().find_map(|e| match e.kind {
        TaskEventKind::Aborted(reason) => Some((e.at, reason)),
        _ => None,
    })
}

/// Bucht `amount` aus der Haushaltskasse an die Außenwelt (echter Abfluss,
/// die Geld-Erhaltung hält), ohne die Schlangen zu benachrichtigen.
pub(crate) fn debit(sim: &mut SimWorld, household: &AccountId, amount: Money) {
    use crate::economy::{Party, post};
    let now = sim.now();
    sim.world_mut()
        .resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<crate::economy::Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::Account(household.clone()),
                Party::OutsideWorld(city_core::FlowCategory::Utilities),
                amount,
                crate::economy::BookingPurpose::SocialBenefit,
            )
        })
        .unwrap();
}

/// Bucht `amount` aus der Außenwelt auf die Haushaltskasse, wie der Wochentakt.
pub(crate) fn credit(sim: &mut SimWorld, household: &AccountId, amount: Money) {
    use crate::economy::{BookingPurpose, Bookings, Party, post};
    let now = sim.now();
    sim.world_mut()
        .resource_scope(|world, mut ledger: Mut<Ledger>| {
            let mut log = world.resource_mut::<Bookings>();
            post(
                &mut ledger,
                &mut log,
                now,
                Party::OutsideWorld(city_core::FlowCategory::SocialBenefit),
                Party::Account(household.clone()),
                amount,
                BookingPurpose::SocialBenefit,
            )
        })
        .unwrap();
    crate::goods::funds_changed(sim.world_mut(), household);
}

/// Stellt die Uhr auf `at` und ruft nur den Wochentakt.
pub(crate) fn pay_at(sim: &mut SimWorld, at: SimTime) {
    sim.world_mut().resource_mut::<Clock>().now = at;
    crate::economy::weekly_payments(sim.world_mut());
}

/// Stellt die Uhr auf `at` und ruft Wochentakt und Miettakt.
pub(crate) fn rent_at(sim: &mut SimWorld, at: SimTime) {
    pay_at(sim, at);
    crate::rent::rent_tick(sim.world_mut());
}

/// Von einem ausgezogenen Haushalt ist nichts übrig (Issue #55): kein Mitglied
/// in den Indizes, in Schlangen, Joints oder Rufen, keine Ware, kein laufender
/// Vertrag, leere Konten, abgeleitete Indizes wie neu gebaut. Geld und Waren
/// bleiben erhalten.
pub(crate) fn assert_moved_out(
    sim: &mut SimWorld,
    household: city_core::HouseholdId,
    members: &[AgentId],
) {
    use crate::maintenance::{Defects, UnitIndex, units_with_reporter};
    use crate::population::{HouseholdMember, Households};
    assert!(!members.is_empty());
    let account = AccountId::Household(household);
    let reporters = units_with_reporter(sim.world_mut());
    let mut query = sim.world_mut().query::<&HouseholdMember>();
    assert!(query.iter(sim.world()).all(|m| m.0 != household));

    let world = sim.world();
    let items = world.resource::<crate::goods::Items>();
    let queues = world.resource::<crate::queues::Queues>();
    for id in members {
        let index = &world.resource::<crate::scheduler::AgentIndex>().0;
        assert!(!index.contains_key(id), "{id}");
        let reservations = world.resource::<crate::reservations::Reservations>();
        assert!(reservations.of(*id).is_none(), "{id}");
        assert!(queues.queue_of(*id).is_none(), "{id}");
        assert!(!world.resource::<crate::joint::Joints>().contains(*id));
        for (key, call) in world.resource::<crate::events::Calls>().iter() {
            assert_ne!(call.recipient, Some(*id), "{key:?}");
            assert!(!call.declined.contains(id), "{key:?}");
        }
        assert_eq!(items.carried_by(*id).count(), 0, "{id}");
    }
    assert!(queues.is_settled());
    let owned = |item: &crate::goods::Item| item.owner.as_ref() == Some(&account);
    assert!(!items.iter().any(|(_, item)| owned(item)));
    assert_eq!(
        crate::goods::world_invariant_violations(world),
        Vec::<String>::new()
    );
    assert!(!world.resource::<Households>().0.contains_key(&household));
    let chores = world.resource::<crate::household::HouseholdChores>();
    assert!(!chores.days.contains_key(&household));

    let ledger = sim.ledger();
    assert_eq!(ledger.balance(&account), Some(Money::ZERO));
    let contracts = sim.contracts();
    assert!(contracts.of_tenant(household).is_none());
    for c in contracts.ended.values().filter(|c| c.tenant == household) {
        assert!(!contracts.by_unit.contains_key(&c.unit));
        assert_eq!(ledger.balance(&c.deposit_account()), Some(Money::ZERO));
        assert_eq!(c.arrears, Money::ZERO);
        let (stats, ended) = (c.stats, c.ended.expect("beendet").0);
        let open = stats.charged + stats.fees - stats.paid;
        assert!(ended <= sim.now());
        assert_eq!(open - stats.from_deposit - stats.written_off, Money::ZERO);
    }
    let indexes = (contracts.by_tenant.clone(), contracts.by_unit.clone());
    assert_eq!(indexes, contracts.rebuilt_indexes());
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
    for good in items.counters().created.keys().map(|(good, _)| good) {
        assert_eq!(items.conservation_gap(good), 0, "{good}");
    }
    let units = world.resource::<UnitIndex>();
    assert_eq!(units.with_reporter, reporters);
    let defects = world.resource::<Defects>();
    assert_eq!(defects.unreported, defects.rebuilt_indexes(units).1);
}

/// Testhilfe `drain_household` (Entwurf 10.3): bucht den ganzen Kassenstand
/// ab, dann `funds_changed` und `settle_queues` wie eine echte Belastung.
pub(crate) fn drain_household(sim: &mut SimWorld, household: &AccountId) {
    let balance = sim.world().resource::<Ledger>().balance(household).unwrap();
    debit(sim, household, balance);
    crate::goods::funds_changed(sim.world_mut(), household);
    crate::queues::settle_queues(sim.world_mut());
}

/// Rückgaben `(Posten, Grund)` in den Ereignissen.
pub(crate) fn returns(events: &[TaskEvent]) -> Vec<(ItemId, crate::goods::ReturnCause)> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            TaskEventKind::GoodsReturned { item, cause, .. } => Some((*item, *cause)),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Haushaltsaufgaben (Issue #52, Entwurf 14.3)
// ---------------------------------------------------------------------------

/// Task des Einkaufs in der Haushalt-Testwelt.
pub(crate) const GROCERIES_TASK: &str = "household.groceries";
/// Objekte der Haushalt-Testwelt.
pub(crate) const HH_FRIDGE: ObjectId = ObjectId(1);
pub(crate) const HH_COUNTER: ObjectId = ObjectId(21);
pub(crate) const HH_QUEUE: ObjectId = ObjectId(22);
pub(crate) const HH_DISPLAY_1: ObjectId = ObjectId(23);
pub(crate) const HH_DISPLAY_2: ObjectId = ObjectId(24);
/// Verkäufer der Haushalt-Testwelt (ohne Haushalt).
pub(crate) const HH_SHOPKEEPER: AgentId = AgentId(4);

/// Testregistry der Haushaltsaufgaben: Testviertel mit Kiosk als Betrieb
/// `kiosk` (Mo–Sa 08:00–18:00) und der Wohnung `apt_1` mit einem Haushalt aus
/// `roles`. Ware, Auslage und Task des Einkaufs ([`GROCERIES_TASK`]) kommen
/// aus dem ausgelieferten Content; angepasst werden nur das Kiosk-Sortiment
/// (`groceries` mit Zielbestand `stock`, stündliche Lieferung) und der
/// Startvorrat (0: die Tests beginnen mit leerem Kühlschrank, wie Abnahme 1
/// des Entwurfs). Ohne Laufkundschaft. Dazu die Testrolle
/// [`WEEKDAY_WORKER`].
pub(crate) fn household_registry(roles: &[&str], stock: u32) -> Registry {
    household_registry_in(roles, stock, false)
}

/// Testrolle der Haushaltstests (#105, Entwurf 4.1): wie `shopkeeper`
/// (Kiosk 08:00–18:00), aber nur Montag bis Freitag. Ein Haushalt nur aus
/// dieser Rolle hat ein Einkaufsfenster nur samstags (wie `b_flat_3`/
/// `b_flat_6` im Mini-Viertel, deren Pendler das Testviertel nicht kennt:
/// Es hat keinen Arbeitsort `outside_world`).
pub(crate) const WEEKDAY_WORKER: &str = "weekday_worker";

fn household_registry_in(roles: &[&str], stock: u32, food_bank: bool) -> Registry {
    use city_content::Supply;
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    without_cold(&mut reg);
    let members = roles
        .iter()
        .map(|r| format!("\"{r}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut district = DISTRICT
        .replacen(
            "name: \"Wohnung 1\",",
            &format!(
                "name: \"Wohnung 1\",\n                    occupancy: Some(Household(members: [{members}])),"
            ),
            1,
        )
        .replacen("            ],\n        ),\n    ],\n    outdoor: [", KIOSK_UNIT, 1)
        .replacen(
            "    ],\n)",
            "        PortalDef(a: \"kiosk_floor\", b: \"street_main\", kind: Door(lockable: true), position: Some((4.0, 0.0))),\n    ],\n)",
            1,
        );
    if food_bank {
        district = district
            .replacen("            ],\n        ),\n    ],\n    outdoor: [", FOOD_BANK_UNIT, 1)
            .replacen(
                "    ],\n)",
                "        PortalDef(a: \"food_bank_room\", b: \"street_main\", kind: Door(lockable: true), position: Some((4.0, 0.0))),\n    ],\n)",
                1,
            );
    }
    let mut weekday = reg.roles["shopkeeper"].clone();
    weekday.id = WEEKDAY_WORKER.to_owned();
    weekday.name = "Wochentags-Arbeiter (Test)".to_owned();
    for shift in &mut weekday.shifts {
        shift.days.retain(|&d| d != city_core::Weekday::Saturday);
    }
    reg.roles.insert(weekday.id.clone(), weekday);
    reg.load_district_str(&district).unwrap();
    reg.balance.businesses.walk_in.clear();
    reg.balance.businesses.walk_in_drinks.clear();
    reg.balance.household.start_pantry_per_member = 0;
    let offer = reg
        .businesses
        .get_mut("kiosk")
        .unwrap()
        .assortment
        .iter_mut()
        .find(|o| o.good == "groceries")
        .expect("`groceries` im Kiosk-Sortiment");
    offer.target = stock;
    offer.supply = Supply::Delivery {
        every_hours: 1,
        lead_minutes: 60,
    };
    reg
}

/// Tafel als dritte Einheit des Testviertels (Di/Do/Sa 10:00–14:00 wie in
/// `mini`), links unterhalb der Straße.
const FOOD_BANK_UNIT: &str = r#"
                UnitDef(
                    id: "community",
                    kind: Common,
                    name: "Gemeindezentrum",
                    rooms: [
                        RoomDef(
                            id: "food_bank_room",
                            kind: "food_bank",
                            floor: 0,
                            rect: GridRect(x: 0, y: 14, w: 8, h: 6),
                            access: Public,
                            opening_hours: Some(OpeningHours(
                                days: [Tuesday, Thursday, Saturday],
                                open_minute: 600,
                                close_minute: 840,
                            )),
                            capacity: 6,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: ["#;

/// Ausgaben der Tafel in der Tafel-Testwelt.
pub(crate) const HH_FOOD_BANK_1: ObjectId = ObjectId(31);
pub(crate) const HH_FOOD_BANK_2: ObjectId = ObjectId(32);

/// [`household_registry`] mit Tafelraum `food_bank_room` (Raumtyp
/// `food_bank`, Di/Do/Sa 10:00–14:00). Eigene Variante, damit die übrigen
/// Haushaltstests mit leerer Kasse nicht tafelberechtigt werden.
pub(crate) fn household_registry_with_food_bank(roles: &[&str], stock: u32) -> Registry {
    household_registry_in(roles, stock, true)
}

/// [`household_world_from`] mit den zwei Ausgaben der Tafel
/// ([`HH_FOOD_BANK_1`], [`HH_FOOD_BANK_2`]) aus
/// [`household_registry_with_food_bank`].
pub(crate) fn household_world_with_food_bank(
    reg: &Registry,
    seed: u64,
    start: SimTime,
) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    sim.world_mut().resource_mut::<crate::world::Clock>().now = start;
    let bank = place(&sim, "food_bank_room");
    for id in [HH_FOOD_BANK_1, HH_FOOD_BANK_2] {
        sim.spawn_object(id, "food_bank_counter", bank).unwrap();
    }
    spawn_household_objects(&mut sim);
    sim.populate_district(reg, "ai_test").unwrap();
    sim
}

/// Haushalt-Testwelt (Entwurf 14.3, `household_world`) aus
/// [`household_registry`]: Kühlschrank in `apt_1_living`, im Kiosk Theke,
/// Schlange und zwei Auslagen, der Verkäufer [`HH_SHOPKEEPER`] (ohne
/// Haushalt) im Laden; danach `populate_district` (Haushalt, Konten,
/// Betrieb, Startbestand). Die Uhr steht auf Montag 00:00, vor der
/// Verteilung um 04:00.
pub(crate) fn household_world(reg: &Registry, seed: u64) -> SimWorld {
    household_world_from(reg, seed, SimTime::at(0, 0, 0))
}

/// [`household_world`] mit der Uhr ab `start` (vor dem Aufbau gesetzt).
pub(crate) fn household_world_from(reg: &Registry, seed: u64, start: SimTime) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    sim.world_mut().resource_mut::<crate::world::Clock>().now = start;
    spawn_household_objects(&mut sim);
    sim.populate_district(reg, "ai_test").unwrap();
    sim
}

/// Kühlschrank, Kiosk-Einrichtung und Verkäufer der Haushalt-Testwelt.
fn spawn_household_objects(sim: &mut SimWorld) {
    let living = place(sim, "apt_1_living");
    let kiosk = place(sim, "kiosk_floor");
    for (id, ty, at) in [
        (HH_FRIDGE, "fridge", living),
        (HH_COUNTER, "kiosk_counter", kiosk),
        (HH_QUEUE, "queue", kiosk),
        (HH_DISPLAY_1, "kiosk_display", kiosk),
        (HH_DISPLAY_2, "kiosk_display", kiosk),
    ] {
        sim.spawn_object(id, ty, at).unwrap();
    }
    spawn_role_agent(sim, HH_SHOPKEEPER.raw(), "shopkeeper", Some(kiosk), kiosk);
}

/// Mitglieder des einzigen Haushalts der Haushalt-Testwelt, nach `AgentId`.
pub(crate) fn household_members(sim: &SimWorld) -> (city_core::HouseholdId, Vec<AgentId>) {
    let households = sim.world().resource::<crate::population::Households>();
    let (id, hh) = households.0.iter().next().expect("ein Haushalt");
    let mut members = hh.members.clone();
    members.sort_unstable();
    (*id, members)
}

/// `NavBackend` ohne Netz für Tests des Körpers: Jeder Weg ist gerade. Alles
/// ist begehbar außer dem Inneren von `blocked` (Möbel); von dort weicht
/// `nearest_walkable` zum nächsten Rand aus. In `cut_off` lässt sich stehen,
/// aber kein Weg führt hinein oder hinaus. Rechtecke in mm
/// `[min_x, min_z, max_x, max_z]`, für alle Kacheln und Höhen.
#[derive(Clone, Debug, Default)]
pub(crate) struct StraightBackend {
    pub blocked: Vec<[i32; 4]>,
    pub cut_off: Vec<[i32; 4]>,
}

fn strictly_inside(rects: &[[i32; 4]], p: Vec3) -> Option<[i32; 4]> {
    let [x, _, z] = crate::body::world_to_mm(p);
    rects
        .iter()
        .copied()
        .find(|&[x0, z0, x1, z1]| x0 < x && x < x1 && z0 < z && z < z1)
}

impl NavBackend for StraightBackend {
    fn build(&self, _: &NavBuildInput, _: &NavSettings) -> Result<NavMeshData, NavError> {
        Ok(NavMeshData::default())
    }

    fn rebuild_tile(
        &self,
        _: &mut NavMeshData,
        _: TileId,
        _: &NavBuildInput,
    ) -> Result<(), NavError> {
        Ok(())
    }

    fn find_path(&self, _: &NavMeshData, from: Vec3, to: Vec3, _: &AgentShape) -> Option<NavPath> {
        let ok = |p| {
            strictly_inside(&self.blocked, p).is_none()
                && strictly_inside(&self.cut_off, p).is_none()
        };
        (ok(from) && ok(to)).then(|| NavPath {
            points: vec![from, to],
        })
    }

    fn nearest_walkable(&self, _: &NavMeshData, point: Vec3) -> Option<Vec3> {
        let Some([x0, z0, x1, z1]) = strictly_inside(&self.blocked, point) else {
            return Some(point);
        };
        let [x, y, z] = crate::body::world_to_mm(point);
        [
            (x - x0, [x0, y, z]),
            (x1 - x, [x1, y, z]),
            (z - z0, [x, y, z0]),
            (z1 - z, [x, y, z1]),
        ]
        .into_iter()
        .min()
        .map(|(_, p)| crate::body::mm_to_world(p))
    }
}
