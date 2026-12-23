//! Graubox des Mini-Viertels (`content/districts/mini.ron`, Aufgabe 3.1a).

use city_content::{DistrictDef, DistrictLayout, PortalKind, Registry};
use city_graybox::coords::{FLOOR_HEIGHT_MM, floor_elevation_mm};
use city_graybox::stairs::{MIN_PASSAGE_MM, STAIR_LENGTH_MM, STAIR_WIDTH_MM};
use city_graybox::walls::{DOOR_HEIGHT_MM, DOOR_WIDTH_MM, WALL_THICKNESS_MM, shared_edges};
use city_graybox::{BoxKind, Edge, Graybox, PlanRect, SLAB_MM, WallAxis};
use city_nav::NavSettings;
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

/// Je Raum und Außenzone deckt der Boden das Rechteck innerhalb der Wände
/// ganz (ohne die Aussparungen über Treppen, siehe
/// `floor_cutout_above_every_stair`) und bleibt im Rechteck, 0,1 m dick mit
/// Oberkante auf der Stockwerkshöhe; Außenzonen liegen bei `Y = 0`. Kein
/// Bodenstück liegt ganz im Wandband.
#[test]
fn floors_cover_every_rect() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let gb = graybox(&reg);
    let (spaces, findings) = city_graybox::spaces(def, layout);
    assert!(findings.is_empty(), "{findings:?}");
    // 64 Räume und 11 Außenzonen (content/districts/README.md).
    assert_eq!(spaces.iter().filter(|s| !s.is_outdoor()).count(), 64);
    assert_eq!(spaces.iter().filter(|s| s.is_outdoor()).count(), 11);
    for s in &spaces {
        let floors: Vec<_> = gb
            .boxes
            .iter()
            .filter(|b| b.kind == BoxKind::Floor && b.place == Some(s.place))
            .collect();
        let inner = s.rect.grow(-WALL_THICKNESS_MM / 2);
        let area: i64 = floors
            .iter()
            .filter_map(|b| b.plan().intersect(&inner))
            .map(|r| r.area())
            .sum();
        let cut: i64 = gb
            .stairs
            .iter()
            .filter(|st| st.floor + 1 == s.floor)
            .filter_map(|st| st.footprint.intersect(&inner))
            .map(|r| r.area())
            .sum();
        assert_eq!(area, inner.area() - cut, "Bodenfläche von {}", s.key);
        for b in &floors {
            assert!(s.rect.contains_rect(&b.plan()), "{} {b:?}", s.key);
            assert!(b.plan().overlaps(&inner), "Boden im Wandband {b:?}");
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

fn in_kind(gb: &Graybox, kind: BoxKind, p: [i32; 3]) -> bool {
    gb.boxes.iter().any(|b| b.kind == kind && b.contains_mm(p))
}

fn in_wall(gb: &Graybox, p: [i32; 3]) -> bool {
    in_kind(gb, BoxKind::Wall, p)
}

/// Punkt `along` auf der Kante, `off` mm quer zur Kante versetzt.
fn beside_edge(edge: &Edge, along: i32, off: i32, y: i32) -> [i32; 3] {
    match edge.axis {
        WallAxis::AlongX => [along, y, edge.line + off],
        WallAxis::AlongZ => [edge.line + off, y, along],
    }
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
                // Die Wand reicht bis zur Unterkante der Bodenplatte.
                assert!(in_wall(&gb, on_edge(&o.edge, along, base - 50)), "{o:?}");
            }
        }
        // Unter der Öffnung schließen die Böden beider Orte die Wandlinie.
        for off in [-50, 50] {
            assert!(
                in_kind(
                    &gb,
                    BoxKind::Floor,
                    beside_edge(&o.edge, mid, off, base - 50)
                ),
                "Schwelle {o:?}"
            );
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

/// Alle sieben Treppen liegen im Treppenhaus beider Stockwerke, überwinden
/// genau ein Stockwerk mit Steigungen unter `max_step_height`, lassen neben
/// sich 1,2 m Durchgang und berühren keine Türvorzone.
#[test]
fn stairs_fit_in_stairwell() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let gb = graybox(&reg);
    let (spaces, _) = city_graybox::spaces(def, layout);
    let space = |p| spaces.iter().find(|s| s.place == p).unwrap();
    let max_step = (NavSettings::default().max_step_height * 1000.0).round() as i32;
    assert_eq!(gb.stairs.len(), 7);
    for st in &gb.stairs {
        let (lower, upper) = (space(st.lower), space(st.upper));
        assert_eq!(upper.floor - lower.floor, 1, "{st:?}");
        assert_eq!(st.floor, lower.floor);
        for room in [lower, upper] {
            let inner = room.rect.grow(-WALL_THICKNESS_MM / 2);
            assert!(inner.contains_rect(&st.footprint), "{} {st:?}", room.key);
        }
        let (w, d) = (st.footprint.width(), st.footprint.depth());
        let (along, across) = match st.axis {
            WallAxis::AlongX => (w, d),
            WallAxis::AlongZ => (d, w),
        };
        assert_eq!((along, across), (STAIR_LENGTH_MM, STAIR_WIDTH_MM), "{st:?}");
        // Lange Seite des Treppenhauses, Ostwand (alle Treppenhäuser 4 × 12 m).
        assert_eq!(st.axis, WallAxis::AlongZ);
        assert_eq!(st.footprint.x1, st.stairwell.x1 - WALL_THICKNESS_MM / 2);
        assert!(st.passage_mm >= MIN_PASSAGE_MM, "{st:?}");
        assert_eq!(st.passage_mm, 1_400);
        assert_eq!(st.shift_mm, 0, "{st:?}");

        // Stufenhöhen aus den Boxen: von Boden zu Boden ein Stockwerk.
        let base = floor_elevation_mm(st.floor);
        let mut tops: Vec<i32> = gb
            .boxes
            .iter()
            .filter(|b| {
                matches!(b.kind, BoxKind::Stairs | BoxKind::Landing)
                    && b.plan().overlaps(&st.footprint)
                    && b.floor == st.floor
            })
            .map(|b| b.max_mm[1] - base)
            .collect();
        tops.push(0);
        tops.push(FLOOR_HEIGHT_MM);
        tops.sort_unstable();
        tops.dedup();
        assert_eq!(tops.len(), 19, "{tops:?}");
        for pair in tops.windows(2) {
            assert!(pair[1] - pair[0] <= max_step, "{tops:?}");
        }

        for o in &gb.openings {
            if o.floor == lower.floor || o.floor == upper.floor {
                assert!(
                    !o.apron().overlaps(&st.footprint),
                    "Treppe {}–{} in der Vorzone von {} ↔ {}",
                    st.lower_key,
                    st.upper_key,
                    o.a_key,
                    o.b_key
                );
            }
        }
    }
    // Nachrechnung im Entwurf (§1.3): Haus A, x 9,5–11,9, y −7,7 bis −4,3.
    let a = gb
        .stairs
        .iter()
        .find(|s| s.upper_key == "a_stairs_1")
        .unwrap();
    assert_eq!(a.footprint, PlanRect::new(9_500, -7_700, 11_900, -4_300));
    // Kellertreppe gestapelt unter der Treppe EG → 1. OG. Im Keller steht sie
    // frei: Das Treppenhaus ist dort der Schnitt mit `a_stairs_0`, der Keller
    // selbst hat an dieser Stelle keine Wand.
    let cellar = gb
        .stairs
        .iter()
        .find(|s| s.lower_key == "a_cellar")
        .unwrap();
    assert_eq!(cellar.footprint, a.footprint);
    assert_eq!(cellar.floor, -1);
}

/// Stufen und Podeste schneiden keine andere Box, und über jedem Auftritt
/// bleiben mindestens 2,1 m bis zur nächsten Box darüber (gestapelte Treppen).
#[test]
fn stairs_have_headroom() {
    let reg = registry();
    let gb = graybox(&reg);
    let steps: Vec<_> = gb
        .boxes
        .iter()
        .filter(|b| matches!(b.kind, BoxKind::Stairs | BoxKind::Landing))
        .collect();
    assert_eq!(steps.len(), 7 * 17);
    for s in &steps {
        let mut clearance = i32::MAX;
        for b in &gb.boxes {
            if std::ptr::eq(*s, b) {
                continue;
            }
            assert!(!s.intersects(b), "{s:?} schneidet {b:?}");
            if b.plan().overlaps(&s.plan()) && b.min_mm[1] >= s.max_mm[1] {
                clearance = clearance.min(b.min_mm[1] - s.max_mm[1]);
            }
        }
        assert!(clearance >= DOOR_HEIGHT_MM, "{clearance} über {s:?}");
    }
}

/// Über jeder Treppe sind die Decke des unteren und der Boden des oberen
/// Stockwerks ausgespart, sonst nirgends.
#[test]
fn floor_cutout_above_every_stair() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let gb = graybox(&reg);
    let (spaces, _) = city_graybox::spaces(def, layout);
    for st in &gb.stairs {
        for b in &gb.boxes {
            let slab = (b.kind == BoxKind::Ceiling && b.floor == st.floor)
                || (b.kind == BoxKind::Floor && b.floor == st.floor + 1);
            assert!(
                !(slab && b.plan().overlaps(&st.footprint)),
                "{b:?} über {st:?}"
            );
        }
    }
    let mut cut_rooms = 0;
    for s in &spaces {
        for (kind, floor) in [(BoxKind::Floor, s.floor - 1), (BoxKind::Ceiling, s.floor)] {
            if s.is_outdoor() && kind == BoxKind::Ceiling {
                continue;
            }
            // Verglichen wird innerhalb der Wände: Die Decke liegt nur dort,
            // der Boden reicht bis zur Kante (Schwellen unter den Türen).
            let inner = s.rect.grow(-WALL_THICKNESS_MM / 2);
            let area: i64 = gb
                .boxes
                .iter()
                .filter(|b| b.kind == kind && b.place == Some(s.place))
                .filter_map(|b| b.plan().intersect(&inner))
                .map(|r| r.area())
                .sum();
            let cut: i64 = gb
                .stairs
                .iter()
                .filter(|st| st.floor == floor)
                .filter_map(|st| st.footprint.intersect(&inner))
                .map(|r| r.area())
                .sum();
            cut_rooms += usize::from(cut > 0);
            assert_eq!(area, inner.area() - cut, "{kind:?} {}", s.key);
            let bound = if kind == BoxKind::Ceiling {
                inner
            } else {
                s.rect
            };
            for b in gb
                .boxes
                .iter()
                .filter(|b| b.kind == kind && b.place == Some(s.place))
            {
                assert!(bound.contains_rect(&b.plan()), "{b:?}");
            }
        }
    }
    // Je Treppe eine Decke und ein Boden.
    assert_eq!(cut_rooms, 2 * gb.stairs.len());
}

/// Die fünf Lücken aus dem Ist-Stand werden genau als `Filler` erzeugt
/// (25, 96, 96, 40 und 24 m²) und sind ringsum von Wänden umschlossen.
#[test]
fn holes_are_filled() {
    let reg = registry();
    let gb = graybox(&reg);
    let fillers: Vec<_> = gb
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Filler)
        .collect();
    assert_eq!(fillers.len(), gb.holes.len());
    // Der Block liegt innerhalb der Wände und ist ein Stockwerk hoch.
    for (b, hole) in fillers.iter().zip(&gb.holes) {
        assert_eq!(b.plan(), hole.rect.grow(-WALL_THICKNESS_MM / 2), "{hole:?}");
        let base = floor_elevation_mm(hole.floor);
        assert_eq!((b.min_mm[1], b.max_mm[1]), (base - SLAB_MM, base + 2_900));
    }
    let fillers: Vec<_> = gb
        .holes
        .iter()
        .map(|h| (h.building.clone(), h.floor, h.rect.area() / 1_000_000))
        .collect();
    let expected = [
        ("bakery_house", 0, 40),
        ("community_center", 0, 24),
        ("house_a", 0, 25),
        ("house_b", 0, 96),
        ("house_c", 1, 96),
    ]
    .map(|(b, f, a)| (b.to_owned(), f, a));
    assert_eq!(fillers, expected);
    assert_eq!(gb.holes.len(), 5);
    let h = gb.holes.iter().find(|h| h.building == "house_a").unwrap();
    assert_eq!(h.rect, PlanRect::new(15_000, -5_000, 20_000, 0));
    for hole in &gb.holes {
        let base = floor_elevation_mm(hole.floor);
        for edge in rect_edges(&hole.rect) {
            for along in (edge.from + 150..=edge.to - 150).step_by(50) {
                assert!(
                    in_wall(&gb, on_edge(&edge, along, base + 1_000)),
                    "{hole:?}"
                );
            }
        }
    }
}

/// Je Gebäude ein Flachdach über dem obersten Stockwerk, über die Hülle.
#[test]
fn one_roof_per_building() {
    let reg = registry();
    let gb = graybox(&reg);
    let roofs: Vec<_> = gb
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Roof)
        .collect();
    assert_eq!(roofs.len(), 6);
    for r in roofs {
        let building = r.building.as_ref().unwrap();
        let top = *gb.floors_by_building[building].last().unwrap();
        assert_eq!(r.floor, top);
        assert_eq!(r.min_mm[1], floor_elevation_mm(top + 1) - SLAB_MM);
        let below = gb
            .boxes
            .iter()
            .filter(|b| b.building.as_ref() == Some(building) && b.kind != BoxKind::Roof);
        for b in below {
            assert!(
                r.plan().contains_rect(&b.plan()),
                "{b:?} ragt unter {r:?} hervor"
            );
            assert!(b.max_mm[1] <= r.min_mm[1], "{b:?}");
        }
    }
}

/// Hüllrechteck je Gebäude aus den Böden (alle Räume liegen in der Hülle).
fn hulls(gb: &Graybox) -> std::collections::BTreeMap<String, PlanRect> {
    let mut out: std::collections::BTreeMap<String, PlanRect> = Default::default();
    for b in gb.boxes.iter().filter(|b| b.kind == BoxKind::Floor) {
        if let Some(name) = &b.building {
            out.entry(name.clone())
                .and_modify(|r| *r = r.union_bounds(&b.plan()))
                .or_insert_with(|| b.plan());
        }
    }
    for h in &gb.holes {
        let r = out.get_mut(&h.building).unwrap();
        *r = r.union_bounds(&h.rect);
    }
    out
}

/// Die Fassade hat keine Fuge: Die Außenhälfte der Wand ist auf jeder Höhe
/// besetzt, auch auf Höhe der Bodenplatte zwischen zwei Stockwerken
/// (`(floor + 1) × 3,0 − 0,05 m`), und die vier Außenecken jeder Hülle sind
/// auf jedem Stockwerk geschlossen. Über dem obersten Stockwerk liegt das Dach.
#[test]
fn facade_is_closed_between_floors_and_at_corners() {
    let reg = registry();
    let gb = graybox(&reg);
    let hulls = hulls(&gb);
    assert_eq!(hulls.len(), 6);
    let mut samples = 0;
    for (building, hull) in &hulls {
        let floors = &gb.floors_by_building[building];
        let top = *floors.last().unwrap();
        for &floor in floors {
            let base = floor_elevation_mm(floor);
            // Außenecken, 5 cm außerhalb der Kanten.
            for (x, z) in [
                (hull.x0 - 50, hull.y0 - 50),
                (hull.x1 + 50, hull.y0 - 50),
                (hull.x0 - 50, hull.y1 + 50),
                (hull.x1 + 50, hull.y1 + 50),
            ] {
                for y in [base - 50, base + 1_000, base + 2_850] {
                    assert!(in_wall(&gb, [x, y, z]), "{building} Ecke {x}|{z} bei {y}");
                }
            }
            // Außenhälfte der Wand auf Höhe der Bodenplatte darüber.
            let y = floor_elevation_mm(floor + 1) - 50;
            for (edge, off) in rect_edges(hull).into_iter().zip([-50, 50, -50, 50]) {
                for along in (edge.from..=edge.to).step_by(250) {
                    samples += 1;
                    let p = beside_edge(&edge, along, off, y);
                    let kind = if floor == top {
                        BoxKind::Roof
                    } else {
                        BoxKind::Wall
                    };
                    let door = gb.openings.iter().any(|o| {
                        o.floor == floor + 1
                            && o.edge.axis == edge.axis
                            && o.edge.line == edge.line
                            && o.edge.from <= along
                            && along <= o.edge.to
                    });
                    // Unter einer Haustür liegt dort der Boden der Außenzone.
                    let ok = in_kind(&gb, kind, p) || (door && in_kind(&gb, BoxKind::Floor, p));
                    assert!(ok, "{building} Fuge bei {p:?} über Stockwerk {floor}");
                }
            }
        }
    }
    assert!(samples > 1_000, "{samples}");
}

/// Eine gemeinsame Kante ergibt genau eine Wand: Keine zwei Wand-Boxen
/// gleicher Richtung schneiden sich. Wände verschiedener Richtung schneiden
/// sich nur an Ecken und T-Stößen (höchstens 0,2 × 0,2 m im Grundriss).
#[test]
fn walls_do_not_overlap_along_a_line() {
    let reg = registry();
    let gb = graybox(&reg);
    let walls: Vec<_> = gb
        .boxes
        .iter()
        .filter(|b| b.kind == BoxKind::Wall)
        .collect();
    // Richtung aus der Grundfläche: die Seite mit Wandstärke liegt quer.
    let axis = |b: &city_graybox::GrayBox| {
        let (w, d) = (b.plan().width(), b.plan().depth());
        match (w == WALL_THICKNESS_MM, d == WALL_THICKNESS_MM) {
            (false, true) => Some(WallAxis::AlongX),
            (true, false) => Some(WallAxis::AlongZ),
            _ => None,
        }
    };
    let mut crossings = 0;
    for (i, a) in walls.iter().enumerate() {
        for b in &walls[i + 1..] {
            if !a.intersects(b) {
                continue;
            }
            crossings += 1;
            let (ax, bx) = (axis(a), axis(b));
            assert!(
                ax.is_none() || bx.is_none() || ax != bx,
                "doppelte Wand {a:?} {b:?}"
            );
            let both = a.plan().intersect(&b.plan()).unwrap();
            assert!(
                both.width() <= WALL_THICKNESS_MM && both.depth() <= WALL_THICKNESS_MM,
                "{a:?} {b:?}"
            );
        }
    }
    assert!(crossings > 100, "{crossings}");
}

/// Meter mit zwei Nachkommastellen aus ganzen Zentimetern.
fn meters(mm: i32) -> String {
    let cm = (f64::from(mm) / 10.0).round() as i64;
    let sign = if cm < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", cm.abs() / 100, cm.abs() % 100)
}

/// Box-Liste von `mini` als Text: Art, Gebäude, Stockwerk, Ort, min, max
/// (Welt X, Y, Z in Metern, auf cm gerundet). Jede Änderung der Geometrie
/// wird so im PR sichtbar.
#[test]
fn mini_boxes_snapshot() {
    let reg = registry();
    let (_, layout) = mini(&reg);
    let gb = graybox(&reg);
    let mut counts = std::collections::BTreeMap::new();
    for b in &gb.boxes {
        *counts.entry(b.kind.name()).or_insert(0_usize) += 1;
    }
    let mut out = format!("{} Boxen:", gb.boxes.len());
    for (kind, n) in &counts {
        out.push_str(&format!(" {kind} {n},"));
    }
    out.pop();
    out.push('\n');
    out.push_str(&format!(
        "{} Öffnungen, {} Treppen, {} Lücken, {} Befunde\n",
        gb.openings.len(),
        gb.stairs.len(),
        gb.holes.len(),
        gb.findings.len()
    ));
    for f in &gb.findings {
        out.push_str(&format!("Befund: {f}\n"));
    }
    for b in &gb.boxes {
        let place = b
            .place
            .map(|p| layout.place_key(p).expect("Ort im Layout"))
            .unwrap_or("-");
        let [x0, y0, z0] = b.min_mm.map(meters);
        let [x1, y1, z1] = b.max_mm.map(meters);
        out.push_str(&format!(
            "{:<7} {:<16} {:+} {:<20} ({x0}, {y0}, {z0}) .. ({x1}, {y1}, {z1})\n",
            b.kind.name(),
            b.building.as_deref().unwrap_or("-"),
            b.floor,
            place,
        ));
    }
    insta::assert_snapshot!("mini_boxes", out);
}

/// Zweimal erzeugt ergibt dieselbe Liste; sie ist sortiert und hängt nicht
/// von der Reihenfolge der Räume und Portale in der Definition ab.
#[test]
fn boxes_are_sorted_and_deterministic() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let first = city_graybox::build(def, layout);
    let second = city_graybox::build(def, layout);
    assert_eq!(first, second);

    let mut sorted = first.boxes.clone();
    city_graybox::boxes::sort_boxes(&mut sorted);
    assert_eq!(sorted, first.boxes);

    let mut reversed = def.clone();
    reversed.buildings.reverse();
    for b in &mut reversed.buildings {
        b.units.reverse();
        for u in &mut b.units {
            u.rooms.reverse();
        }
    }
    reversed.outdoor.reverse();
    reversed.portals.reverse();
    let other = city_graybox::build(&reversed, layout);
    assert_eq!(other.boxes, first.boxes);
    assert_eq!(other.windows, first.windows);
    assert_eq!(other.findings, first.findings);
}
