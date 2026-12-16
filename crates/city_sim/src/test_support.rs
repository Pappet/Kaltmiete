//! Gemeinsame Testhelfer: kleines Testviertel und Hilfen zum Wecken.

use crate::ai::{KnownPlaces, PlaceIndex};
use crate::components::{Agent, Needs};
use crate::execution::CurrentTask;
use crate::scheduler::{SimLod, WakeQueue};
use crate::world::SimWorld;
use bevy_ecs::prelude::*;
use city_content::Registry;
use city_core::{AgentId, PlaceId};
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

pub(crate) fn registry() -> Registry {
    let mut reg =
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap();
    reg.load_district_str(DISTRICT).unwrap();
    reg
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

/// Kleine Welt mit Wohnungen, Bäckerei, Bäcker, Arbeitslosen und Rentnern.
pub(crate) fn busy_world(seed: u64, logging: bool) -> SimWorld {
    let mut sim = SimWorld::new(seed, &registry());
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
