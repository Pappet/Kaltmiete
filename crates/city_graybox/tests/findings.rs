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
            floors: 4,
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
    // Gekürzt bis ans Ende der Wandlinie: Dort stößt die Öffnung an die
    // Außenwand zur Straße.
    assert_eq!(
        gb.findings,
        vec![
            Finding::OpeningExceedsEdge {
                a: "west".into(),
                b: "east".into(),
            },
            Finding::OpeningAtCorner {
                a: "west".into(),
                b: "east".into(),
            },
        ]
    );
    let o = gb
        .openings
        .iter()
        .find(|o| o.a_key == "west" && o.b_key == "east");
    assert_eq!(o.unwrap().width_mm(), 700);
}

/// Eine Tür bündig an der Hausecke (Öffnung x 0–1 m auf der Südwand) ergibt
/// einen Befund, ebenso eine Tür bündig an einer Querwand.
#[test]
fn door_in_a_corner_is_a_finding() {
    let mut def = two_rooms(door("west", "east", 4.0, -3.0));
    def.portals[0] = door("west", "street", 0.5, 0.0);
    let gb = build(&def);
    assert_eq!(
        gb.findings,
        vec![Finding::OpeningAtCorner {
            a: "west".into(),
            b: "street".into(),
        }]
    );
    let mut def = two_rooms(door("west", "east", 4.0, -3.0));
    def.portals[0] = door("west", "street", 3.5, 0.0);
    let gb = build(&def);
    assert_eq!(
        gb.findings,
        vec![Finding::OpeningAtCorner {
            a: "west".into(),
            b: "street".into(),
        }]
    );
}

fn stairs(a: &str, b: &str, x: f32, y: f32) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind: PortalKind::Stairs,
        position: Some((x, y)),
    }
}

/// Treppenhaus x 0–`w` m, y −12–0 m auf den Stockwerken 0 bis `top`, mit
/// Haustür und Treppen zwischen allen benachbarten Stockwerken.
fn stairwell(w: u32, top: i8, extra: Vec<PortalDef>) -> DistrictDef {
    let rooms = (0..=top)
        .map(|f| room(&format!("stairs_{f}"), f, GridRect::new(0, -24, 2 * w, 24)))
        .collect();
    let mut portals = vec![door("stairs_0", "street", 1.0, 0.0)];
    let x = w as f32 / 2.0;
    portals.extend((0..top).map(|f| {
        stairs(
            &format!("stairs_{f}"),
            &format!("stairs_{}", f + 1),
            x,
            -6.0,
        )
    }));
    portals.extend(extra);
    district(rooms, portals)
}

#[test]
fn stairwell_of_four_metres_fits() {
    let gb = build(&stairwell(4, 2, Vec::new()));
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    assert_eq!(gb.stairs.len(), 2);
}

#[test]
fn stairs_across_two_floors_are_a_finding() {
    let mut def = stairwell(4, 2, Vec::new());
    def.portals.retain(|p| p.kind != PortalKind::Stairs);
    def.portals.push(stairs("stairs_0", "stairs_1", 2.0, -6.0));
    def.portals.push(stairs("stairs_0", "stairs_2", 2.0, -6.0));
    let gb = build(&def);
    assert_eq!(
        gb.findings,
        vec![Finding::StairsSkipFloors {
            a: "stairs_0".into(),
            b: "stairs_2".into(),
        }]
    );
    assert_eq!(gb.stairs.len(), 1);
}

#[test]
fn narrow_stairwell_leaves_no_passage() {
    let gb = build(&stairwell(3, 1, Vec::new()));
    assert_eq!(
        gb.findings,
        vec![Finding::StairsPassageTooNarrow {
            a: "stairs_0".into(),
            b: "stairs_1".into(),
            passage_mm: 400,
        }]
    );
}

#[test]
fn stairwell_too_narrow_for_two_flights() {
    let gb = build(&stairwell(2, 1, Vec::new()));
    assert_eq!(
        gb.findings,
        vec![Finding::StairsDoNotFit {
            a: "stairs_0".into(),
            b: "stairs_1".into(),
        }]
    );
    assert!(gb.stairs.is_empty());
}

/// Eine Tür in der Ostwand vor der Treppe: Die Treppe weicht entlang der
/// Achse aus; reicht der Platz nicht, ist es ein Befund.
#[test]
fn stairs_move_away_from_a_door_apron() {
    // Treppenhaus 4 × 12 m, Nachbarraum im Osten, Tür bei y = −6 (Treppenmitte).
    let mut def = stairwell(4, 1, vec![door("stairs_0", "east", 4.0, -6.0)]);
    def.buildings[0].units[0]
        .rooms
        .push(room("east", 0, GridRect::new(8, -24, 8, 24)));
    let gb = build(&def);
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    let st = &gb.stairs[0];
    // Vorzone y −6,5 bis −5,5; die Treppe (3,4 m) beginnt erst bei −5,5.
    assert_eq!(st.footprint.y0, -5_500);
    assert_eq!(st.shift_mm, 2_200);

    // Treppenhaus nur 4 m lang: kein Ausweichen möglich.
    let mut short = district(
        vec![
            room("stairs_0", 0, GridRect::new(0, -8, 8, 8)),
            room("stairs_1", 1, GridRect::new(0, -8, 8, 8)),
            room("east", 0, GridRect::new(8, -8, 8, 8)),
        ],
        vec![
            door("stairs_0", "street", 1.0, 0.0),
            door("stairs_0", "east", 4.0, -2.0),
            stairs("stairs_0", "stairs_1", 2.0, -2.0),
        ],
    );
    short.id = "short".into();
    let gb = build(&short);
    assert_eq!(
        gb.findings,
        vec![Finding::StairsBlockDoor {
            a: "stairs_0".into(),
            b: "stairs_1".into(),
        }]
    );
}
