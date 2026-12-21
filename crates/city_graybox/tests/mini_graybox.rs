//! Graubox des Mini-Viertels (`content/districts/mini.ron`, Aufgabe 3.1a).

use city_content::{DistrictDef, DistrictLayout, PortalKind, Registry};
use city_graybox::coords::floor_elevation_mm;
use city_graybox::walls::{DOOR_HEIGHT_MM, DOOR_WIDTH_MM, shared_edges};
use city_graybox::{BoxKind, Edge, Graybox, PlanRect, SLAB_MM, WallAxis};
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen")
}

fn mini(reg: &Registry) -> (&DistrictDef, &DistrictLayout) {
    (
        reg.district("mini").expect("Viertel `mini` fehlt"),
        reg.district_layout("mini").expect("Layout `mini` fehlt"),
    )
}

fn graybox(reg: &Registry) -> Graybox {
    let (def, layout) = mini(reg);
    city_graybox::build(def, layout)
}

/// Je Raum und Außenzone deckt der Boden genau das Rechteck, 0,1 m dick mit
/// Oberkante auf der Stockwerkshöhe; Außenzonen liegen bei `Y = 0`.
#[test]
fn floors_cover_every_rect() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let gb = graybox(&reg);
    let (spaces, findings) = city_graybox::spaces(def, layout);
    assert!(findings.is_empty(), "{findings:?}");
    // 64 Räume und 8 Außenzonen (content/districts/README.md).
    assert_eq!(spaces.iter().filter(|s| !s.is_outdoor()).count(), 64);
    assert_eq!(spaces.iter().filter(|s| s.is_outdoor()).count(), 8);
    for s in &spaces {
        let floors: Vec<_> = gb
            .boxes
            .iter()
            .filter(|b| b.kind == BoxKind::Floor && b.place == Some(s.place))
            .collect();
        let area: i64 = floors.iter().map(|b| b.plan().area()).sum();
        assert_eq!(area, s.rect.area(), "Bodenfläche von {}", s.key);
        for b in &floors {
            assert!(s.rect.contains_rect(&b.plan()), "{} {b:?}", s.key);
            assert_eq!(b.floor, s.floor);
            assert_eq!(b.building, s.building);
            assert_eq!(b.max_mm[1], floor_elevation_mm(s.floor));
            assert_eq!(b.max_mm[1] - b.min_mm[1], SLAB_MM);
        }
        if s.is_outdoor() {
            assert_eq!(floors[0].max_mm[1], 0, "{}", s.key);
        }
    }
    assert_eq!(
        gb.floors_by_building["house_a"],
        vec![-1, 0, 1, 2],
        "Haus A mit Keller"
    );
    assert_eq!(gb.floors_by_building["house_b"], vec![0, 1, 2, 3]);
}

/// Punkt `along` auf einer Kante in Weltkoordinaten (mm) bei Höhe `y`.
fn on_edge(edge: &Edge, along: i32, y: i32) -> [i32; 3] {
    match edge.axis {
        WallAxis::AlongX => [along, y, edge.line],
        WallAxis::AlongZ => [edge.line, y, along],
    }
}

fn in_wall(gb: &Graybox, p: [i32; 3]) -> bool {
    gb.boxes
        .iter()
        .any(|b| b.kind == BoxKind::Wall && b.contains_mm(p))
}

/// Die vier Kanten eines Rechtecks.
fn rect_edges(r: &PlanRect) -> [Edge; 4] {
    let e = |axis, line, from, to| Edge {
        axis,
        line,
        from,
        to,
    };
    [
        e(WallAxis::AlongX, r.y0, r.x0, r.x1),
        e(WallAxis::AlongX, r.y1, r.x0, r.x1),
        e(WallAxis::AlongZ, r.x0, r.y0, r.y1),
        e(WallAxis::AlongZ, r.x1, r.y0, r.y1),
    ]
}

/// Für jedes `Door`-Portal gibt es genau eine Öffnung von 1,0 × 2,1 m. Sie
/// liegt auf der gemeinsamen Kante der beiden Rechtecke, in einer Wand
/// zwischen ihnen, mit Sturz darüber; keine Wand-Box schneidet sie.
#[test]
fn every_door_has_an_opening_on_a_shared_wall() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let gb = graybox(&reg);
    assert!(gb.findings.is_empty(), "{:#?}", gb.findings);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let rect = |key: &str| spaces.iter().find(|s| s.key == key).unwrap().rect;

    let mut doors = 0;
    for (index, portal) in def.portals.iter().enumerate() {
        if !matches!(portal.kind, PortalKind::Door { .. } | PortalKind::Passage) {
            assert!(gb.openings.iter().all(|o| o.portal != index), "{portal:?}");
            continue;
        }
        doors += 1;
        let found: Vec<_> = gb.openings.iter().filter(|o| o.portal == index).collect();
        assert_eq!(found.len(), 1, "{portal:?}");
        let o = found[0];
        assert_eq!(
            (o.a_key.as_str(), o.b_key.as_str()),
            (portal.a.as_str(), portal.b.as_str())
        );
        assert_eq!(o.width_mm(), DOOR_WIDTH_MM);
        assert_eq!(o.height_mm, DOOR_HEIGHT_MM);
        assert!(shared_edges(&rect(&portal.a), &rect(&portal.b)).contains(&o.shared));
        assert!(
            o.shared.from <= o.edge.from && o.edge.to <= o.shared.to,
            "{o:?}"
        );
        let (px, py) = portal.position.unwrap();
        let c = o.center();
        assert_eq!((c.x, c.z), (px, py), "{o:?}");

        let clearance = o.clearance();
        for b in gb.boxes.iter().filter(|b| b.kind == BoxKind::Wall) {
            assert!(!b.intersects(&clearance), "Wand {b:?} in Öffnung {o:?}");
        }
        let base = floor_elevation_mm(o.floor);
        let mid = (o.edge.from + o.edge.to) / 2;
        assert!(
            in_wall(&gb, on_edge(&o.edge, mid, base + 2_500)),
            "Sturz {o:?}"
        );
        for along in [o.edge.from - 50, o.edge.to + 50] {
            if o.shared.from < along && along < o.shared.to {
                assert!(in_wall(&gb, on_edge(&o.edge, along, base + 1_000)), "{o:?}");
            }
        }
    }
    assert_eq!(doors, 60);
    assert_eq!(gb.openings.len(), 60);
}

/// Der Rand jedes Raums ist bis auf die Öffnungen von Wänden bedeckt, über
/// den Öffnungen vom Sturz; zwischen zwei Außenzonen steht keine Wand.
#[test]
fn walls_are_closed_except_openings() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let gb = graybox(&reg);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let mut samples = 0;
    for s in spaces.iter().filter(|s| !s.is_outdoor()) {
        let base = floor_elevation_mm(s.floor);
        for edge in rect_edges(&s.rect) {
            for along in (edge.from + 150..=edge.to - 150).step_by(50) {
                samples += 1;
                assert!(
                    in_wall(&gb, on_edge(&edge, along, base + 2_500)),
                    "{} {edge:?} bei {along} oben offen",
                    s.key
                );
                let opening = gb.openings.iter().any(|o| {
                    o.floor == s.floor
                        && o.edge.axis == edge.axis
                        && o.edge.line == edge.line
                        && o.edge.from <= along
                        && along <= o.edge.to
                });
                assert!(
                    opening || in_wall(&gb, on_edge(&edge, along, base + 1_000)),
                    "{} {edge:?} bei {along} offen",
                    s.key
                );
            }
        }
    }
    assert!(samples > 10_000, "{samples}");

    let outdoor: Vec<_> = spaces.iter().filter(|s| s.is_outdoor()).collect();
    let mut shared = 0;
    for (i, a) in outdoor.iter().enumerate() {
        for b in &outdoor[i + 1..] {
            for edge in shared_edges(&a.rect, &b.rect) {
                shared += 1;
                for along in (edge.from + 150..=edge.to - 150).step_by(50) {
                    assert!(
                        !in_wall(&gb, on_edge(&edge, along, 1_000)),
                        "Wand zwischen {} und {} bei {along}",
                        a.key,
                        b.key
                    );
                }
            }
        }
    }
    // Gehwege untereinander und zur Straße (content/districts/README.md).
    assert!(shared >= 10, "{shared}");
}
