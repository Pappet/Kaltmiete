//! Bauhelfer für kleine, im Code gebaute Grundrisse (Tests von
//! `city_graybox`). Jede Datei unter `tests/` ist eine eigene Crate; dieses
//! Modul binden sie mit `mod common;` ein.

#![allow(dead_code)]

use city_content::{
    AccessRule, BuildingDef, DistrictDef, DistrictLayout, GridRect, OutdoorZoneDef,
    OutdoorZoneKind, PlacedObjectDef, PortalDef, PortalKind, PoseDef, RoomDef, UnitDef, UnitKind,
};
use city_graybox::Graybox;

pub fn room(id: &str, floor: i8, rect: GridRect) -> RoomDef {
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

pub fn door(a: &str, b: &str, x: f32, y: f32) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind: PortalKind::Door { lockable: false },
        position: Some((x, y)),
    }
}

pub fn stairs(a: &str, b: &str, x: f32, y: f32) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind: PortalKind::Stairs,
        position: Some((x, y)),
    }
}

/// Gemeinschaftliche Einheit mit `rooms`; die einzige Stelle mit einem
/// `UnitDef`-Literal.
pub fn unit(id: &str, rooms: Vec<RoomDef>) -> UnitDef {
    UnitDef {
        id: id.into(),
        kind: UnitKind::Common,
        name: String::new(),
        rooms,
        occupancy: None,
        business: None,
        start: Default::default(),
        rent: None,
    }
}

/// Objekt ohne oder mit Pose (Meter, Grad).
pub fn object(id: &str, object_type: &str, pose: Option<(f64, f64, u16)>) -> PlacedObjectDef {
    let mut obj = PlacedObjectDef::new(id, object_type);
    obj.pose = pose.map(|(x, y, rot)| {
        PoseDef::new(
            (x * 1000.0).round() as i32,
            (y * 1000.0).round() as i32,
            rot,
        )
    });
    obj
}

/// Straße y 0–5 m; Haus nördlich davon mit `rooms`, verbunden über `portals`.
pub fn district(rooms: Vec<RoomDef>, portals: Vec<PortalDef>) -> DistrictDef {
    DistrictDef {
        id: "test".into(),
        name: "Test".into(),
        buildings: vec![BuildingDef {
            id: "house".into(),
            name: "Haus".into(),
            address: String::new(),
            owner: String::new(),
            floors: 4,
            heat_loss_per_hour: None,
            units: vec![unit("common", rooms)],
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

pub fn build(def: &DistrictDef) -> Graybox {
    let layout = DistrictLayout::compile(def).expect("Testviertel muss kompilieren");
    city_graybox::build(def, &layout)
}
