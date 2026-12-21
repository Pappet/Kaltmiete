//! Graubox des Mini-Viertels (`content/districts/mini.ron`, Aufgabe 3.1a).

use city_content::{DistrictDef, DistrictLayout, Registry};
use city_graybox::{BoxKind, Graybox, SLAB_MM, coords::floor_elevation_mm};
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
