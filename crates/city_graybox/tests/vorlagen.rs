//! Vorlagen je Raumart (Notiz 0083) an kleinen, im Code gebauten Grundrissen.

mod common;

use city_content::{GridRect, Occupancy, PlacedObjectDef, Registry, UnitKind};
use city_graybox::{DecorPlacement, PlanRect};
use common::{district, door, object, room};
use std::path::Path;

/// Ein Wohnzimmer `living`, x 0–6 m, y −6…0 m, Tür zur Straße bei x 3 m.
fn registry(objects: Vec<PlacedObjectDef>, files: &[(&str, &str)]) -> Registry {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut reg = Registry::load_dir(dir).expect("Content muss laden");
    let mut r = room("living", 0, GridRect::new(0, -12, 12, 12));
    r.kind = "living".into();
    r.objects = objects;
    let mut def = district(vec![r], vec![door("living", "street", 3.0, 0.0)]);
    let members = vec!["retiree".to_owned()];
    let unit = &mut def.buildings[0].units[0];
    unit.kind = UnitKind::Apartment;
    unit.occupancy = Some(Occupancy::Household { members });
    reg.insert_district(def).expect("Fixture muss kompilieren");
    reg.decor.districts.clear();
    for (file, text) in files {
        reg.decor.add_file_str("test", file, text).unwrap();
    }
    reg.validate().expect("gültige Verweise");
    reg
}

fn template(groups: &str) -> String {
    format!(r#"DecorFile(templates: [RoomTemplate(kind: "living", groups: [{groups}])])"#)
}

/// Aufgestellte Kulisse; Befunde darf es mit Vorlagen nie geben.
fn placed(reg: &Registry) -> Vec<DecorPlacement> {
    let (_, furn) = city_graybox::furnish_registry(reg, "test").unwrap();
    assert_eq!(furn.decor_findings, []);
    furn.decor
}

fn stove() -> PlacedObjectDef {
    object("stove", "stove", Some((3.0, -5.59, 0)))
}

const TABLE: &str = r#"DecorGroup(id: "tisch", props: ["dining_table"], place: Free(), clear: 0.5, parts: [
    Beside(props: ["chair"], x: 0, z: 0.48, rot: 180),
    On(props: ["coffee_mug"], x: 0.2, z: 0.1, turn: 90),
])"#;

/// Tisch mit Stuhl und Tasse: Der Stuhl ragt unter den Tisch, die Tasse steht darauf.
#[test]
fn gruppe_steht_zusammen() {
    let all = placed(&registry(vec![stove()], &[("a", &template(TABLE))]));
    let [table, chair, mug] = &all[..] else {
        panic!("{all:#?}");
    };
    assert_eq!(mug.min_mm[1], table.max_mm[1]);
    assert!(table.plan().contains_rect(&mug.plan()));
    assert!(chair.plan().overlaps(&table.plan()));
    assert!(table.blocks && chair.blocks && !mug.blocks);
    let stove = PlanRect::new(2_700, -5_900, 3_300, -5_230);
    assert!(!table.plan().grow(500).overlaps(&stove));
}

/// Neben einem Möbel an der Wand entsteht eine Zeile, mit 1 cm Fuge.
#[test]
fn neben_dem_herd() {
    let group =
        r#"DecorGroup(id: "schrank", props: ["base_cabinet"], place: Wall(near: Some("stove")))"#;
    let all = placed(&registry(vec![stove()], &[("a", &template(group))]));
    let plan = all[0].plan();
    assert_eq!(plan.y0, -5_900, "an derselben Wand");
    assert!(plan.x1 == 2_690 || plan.x0 == 3_310, "{plan:?}");
}

/// Mit `within` steht es nah am Möbel oder gar nicht: Der zweite Schrank passt noch daneben,
/// der dritte stünde weiter weg.
#[test]
fn nur_nah_am_herd() {
    let group = |i: u8| {
        format!(
            r#"DecorGroup(id: "s{i}", props: ["base_cabinet"], place: Wall(near: Some("stove")), within: Some(0.1))"#
        )
    };
    let groups: Vec<String> = (0..3).map(group).collect();
    let all = placed(&registry(
        vec![stove()],
        &[("a", &template(&groups.join(",")))],
    ));
    let mut left: Vec<i32> = all.iter().map(|d| d.plan().x0).collect();
    left.sort_unstable();
    assert_eq!(left, [2_070, 3_310]);
}

/// Was keinen Platz findet oder wonach es sich richten soll, fehlt ohne Befund.
#[test]
fn ohne_platz_entfaellt() {
    let missing = r#"DecorGroup(id: "regal", props: ["bookshelf"], place: Wall(near: Some("sofa"))),
        DecorGroup(id: "zu_gross", props: ["dining_table"], place: Free(), clear: 2.8),
        DecorGroup(id: "topf", props: ["cooking_pot"], place: OnTop(object: "stove", y: 0.91, spots: [(x: 2, z: 0)]))"#;
    assert_eq!(
        placed(&registry(vec![stove()], &[("a", &template(missing))])),
        []
    );
    let pot = r#"DecorGroup(id: "topf", props: ["cooking_pot"], place: OnTop(object: "stove", y: 0.91, spots: [(x: 2, z: 0), (x: 0.1, z: 0)]))"#;
    let all = placed(&registry(vec![stove()], &[("a", &template(pot))]));
    assert_eq!(all[0].origin_mm, [3_100, 910, -5_590], "zweiter Platz");
}

/// Ein Stück, das den einzigen Weg versperrt, steht nicht dort: Der Herd bleibt erreichbar,
/// wie voll der Raum auch wird.
#[test]
fn wege_bleiben_frei() {
    let many: Vec<String> = (0..25)
        .map(|i| format!(r#"DecorGroup(id: "s{i}", props: ["wardrobe", "chair"], place: Free())"#))
        .collect();
    let reg = registry(vec![stove()], &[("a", &template(&many.join(",")))]);
    assert!(placed(&reg).len() > 8);
    assert_eq!(
        city_graybox::validate(&reg)
            .iter()
            .filter(|f| f.scope.contains("test"))
            .count(),
        0
    );
}

/// Einzelne Stücke stehen zuerst, dann gilt die Reihenfolge der Dateien.
#[test]
fn reihenfolge() {
    let by_hand = r#"DecorFile(decor: [Standing(prop: "coat_rack", room: "living", x: 1, y: -1)])"#;
    let chair = template(r#"DecorGroup(id: "stuhl", props: ["chair"], place: Wall())"#);
    let plant = template(r#"DecorGroup(id: "pflanze", props: ["houseplant"], place: Wall())"#);
    let files = [("a", &*chair), ("b", &*plant), ("c", by_hand)];
    let props: Vec<String> = placed(&registry(vec![stove()], &files))
        .into_iter()
        .map(|d| d.prop)
        .collect();
    assert_eq!(props, ["coat_rack", "chair", "houseplant"]);
}

/// Vorhänge hängen vor jedem Fenster und stehen niemandem im Weg. Schränke lassen Fenster frei.
#[test]
fn vor_dem_fenster() {
    let text = r#"DecorGroup(id: "vorhang", props: ["curtains"], place: Window()),
        DecorGroup(id: "schrank", props: ["wardrobe"], place: Wall())"#;
    let reg = registry(Vec::new(), &[("a", &template(text))]);
    let (gb, _) = city_graybox::furnish_registry(&reg, "test").unwrap();
    let all = placed(&reg);
    let curtains: Vec<_> = all.iter().filter(|d| d.prop == "curtains").collect();
    assert!(!curtains.is_empty());
    assert_eq!(curtains.len(), gb.windows.len());
    assert!(curtains.iter().all(|d| !d.blocks));
    let wardrobe = all.iter().find(|d| d.prop == "wardrobe").unwrap();
    for w in &gb.windows {
        assert!(!w.edge.band(600).overlaps(&wardrobe.plan()));
    }
}

/// Leere Wohnungen und die des Spielers bleiben, wie sie sind.
#[test]
fn nur_bewohnte_wohnungen() {
    for occupancy in [Some(Occupancy::Vacant), Some(Occupancy::Player), None] {
        let mut reg = registry(vec![stove()], &[("a", &template(TABLE))]);
        let mut def = reg.district("test").unwrap().clone();
        def.id = "zwei".into();
        def.buildings[0].units[0].occupancy = occupancy;
        reg.insert_district(def).unwrap();
        let decor = reg.decor.districts["test"].clone();
        reg.decor.districts.insert("zwei".into(), decor);
        let (_, furn) = city_graybox::furnish_registry(&reg, "zwei").unwrap();
        assert_eq!(furn.decor, []);
    }
}

/// Mit `only_homes` bleibt ein Raum derselben Art außerhalb von Wohnungen leer.
#[test]
fn nur_in_wohnungen() {
    let chair = r#"DecorGroup(id: "stuhl", props: ["chair"], place: Wall())"#;
    for (only, want) in [(false, 2), (true, 1)] {
        let text = format!(
            r#"DecorFile(templates: [RoomTemplate(kind: "living", only_homes: {only}, groups: [{chair}])])"#
        );
        let mut reg = registry(Vec::new(), &[("a", &text)]);
        let mut def = reg.district("test").unwrap().clone();
        def.id = "zwei".into();
        let mut unit = def.buildings[0].units[0].clone();
        (unit.id, unit.kind, unit.occupancy) = ("laden".into(), UnitKind::Shop, None);
        unit.rooms[0].id = "hinten".into();
        unit.rooms[0].rect = GridRect::new(12, -12, 12, 12);
        def.buildings[0].units.push(unit);
        def.portals.push(door("hinten", "street", 9.0, 0.0));
        reg.insert_district(def).unwrap();
        reg.decor.add_file_str("zwei", "a", &text).unwrap();
        let (_, furn) = city_graybox::furnish_registry(&reg, "zwei").unwrap();
        assert_eq!(furn.decor.len(), want, "{only}");
    }
}
