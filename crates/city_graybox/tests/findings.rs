//! Geometrie-Befunde an kleinen, im Code gebauten Grundrissen.

use city_content::{
    AccessRule, BuildingDef, DistrictDef, DistrictLayout, GridRect, OutdoorZoneDef,
    OutdoorZoneKind, PortalDef, PortalKind, RoomDef, UnitDef, UnitKind,
};
use city_graybox::{Finding, Graybox};

fn room(id: &str, floor: i8, rect: GridRect) -> RoomDef {
    RoomDef {
        id: id.into(),
        kind: "room".into(),
        floor,
        rect,
        access: AccessRule::default(),
        opening_hours: None,
        capacity: 8,
        heat_loss_per_hour: None,
        objects: Vec::new(),
    }
}

fn door(a: &str, b: &str, x: f32, y: f32) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind: PortalKind::Door { lockable: false },
        position: Some((x, y)),
    }
}

/// Straße y 0–5 m; Haus nördlich davon mit `rooms`, verbunden über `portals`.
fn district(rooms: Vec<RoomDef>, portals: Vec<PortalDef>) -> DistrictDef {
    DistrictDef {
        id: "test".into(),
        name: "Test".into(),
        buildings: vec![BuildingDef {
            id: "house".into(),
            name: "Haus".into(),
            address: String::new(),
            owner: String::new(),
            floors: 2,
            heat_loss_per_hour: None,
            units: vec![UnitDef {
                id: "common".into(),
                kind: UnitKind::Common,
                name: String::new(),
                rooms,
                occupancy: None,
                business: None,
                start: Default::default(),
            }],
        }],
        outdoor: vec![OutdoorZoneDef {
            id: "street".into(),
            kind: OutdoorZoneKind::Street,
            rect: GridRect::new(0, 0, 40, 10),
            access: AccessRule::default(),
            opening_hours: None,
            capacity: 64,
            objects: Vec::new(),
        }],
        outside_world: Vec::new(),
        portals,
    }
}

fn build(def: &DistrictDef) -> Graybox {
    let layout = DistrictLayout::compile(def).expect("Testviertel muss kompilieren");
    city_graybox::build(def, &layout)
}

/// Zwei Räume nebeneinander (x 0–4 und 4–8 m, y −6–0 m), Tür zur Straße.
fn two_rooms(inner: PortalDef) -> DistrictDef {
    district(
        vec![
            room("west", 0, GridRect::new(0, -12, 8, 12)),
            room("east", 0, GridRect::new(8, -12, 8, 12)),
        ],
        vec![door("west", "street", 2.0, 0.0), inner],
    )
}

#[test]
fn valid_door_gives_no_finding() {
    let gb = build(&two_rooms(door("west", "east", 4.0, -3.0)));
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    assert_eq!(gb.openings.len(), 2);
}

#[test]
fn door_off_the_shared_edge_is_a_finding() {
    let gb = build(&two_rooms(door("west", "east", 3.5, -3.0)));
    assert_eq!(
        gb.findings,
        vec![Finding::PortalNotOnSharedEdge {
            a: "west".into(),
            b: "east".into(),
            x_mm: 3_500,
            y_mm: -3_000,
        }]
    );
    assert_eq!(gb.openings.len(), 1, "keine Öffnung für das falsche Portal");
}

#[test]
fn door_at_the_end_of_the_edge_is_shortened() {
    let gb = build(&two_rooms(door("west", "east", 4.0, -0.2)));
    assert_eq!(
        gb.findings,
        vec![Finding::OpeningExceedsEdge {
            a: "west".into(),
            b: "east".into(),
        }]
    );
    let o = gb
        .openings
        .iter()
        .find(|o| o.a_key == "west" && o.b_key == "east");
    assert_eq!(o.unwrap().width_mm(), 700);
}
