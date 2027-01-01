//! Kulisse (Notiz 0075) an kleinen, im Code gebauten Grundrissen: jede Lage, jeder Befund des
//! Validators, Kollider und Navigation. Objekttypen und Props kommen aus `content/`.

mod common;

use city_content::{
    DistrictDef, Finding, GridRect, PlacedObjectDef, Registry, Rule, Severity, WallSide,
};
use city_graybox::{ColliderKind, Furnishing, Graybox, PlanRect};
use common::{district, door, object, room, stairs};
use std::path::Path;

const FILE: &str = "decor/test/probe.ron";

/// Viertel `test` mit der Kulisse `text`, die Einträge wie im Content.
fn registry(def: DistrictDef, text: &str) -> Registry {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut reg = Registry::load_dir(dir).expect("Content muss laden");
    reg.insert_district(def).expect("Fixture muss kompilieren");
    // `mini` samt seiner Kulisse prüfen andere Tests.
    reg.decor.districts.clear();
    reg.decor.add_str("test", FILE, text).unwrap();
    reg.validate().expect("gültige Verweise");
    reg
}

fn set_up(def: DistrictDef, text: &str) -> (Registry, Graybox, Furnishing) {
    let reg = registry(def, text);
    let (gb, furn) = city_graybox::furnish_registry(&reg, "test").unwrap();
    (reg, gb, furn)
}

/// Befunde zur Kulisse des Fixtures; andere darf es dort nicht geben.
fn findings(def: DistrictDef, text: &str) -> Vec<Finding> {
    let found = city_graybox::validate(&registry(def, text));
    let test = |f: &Finding| f.scope == FILE || f.scope == "Viertel `test`";
    let found: Vec<Finding> = found.into_iter().filter(test).collect();
    assert!(found.iter().all(|f| f.scope == FILE), "{found:#?}");
    found
}

/// Genau ein Befund mit diesem Text zu dieser Regel.
fn one(def: DistrictDef, text: &str, rule: Rule, want: &str) {
    let found = findings(def, text);
    let [f] = &found[..] else {
        panic!("{text}: {found:#?}");
    };
    assert!(f.message.contains(want), "{text}: {}", f.message);
    assert_eq!((f.rule, f.severity), (rule, Severity::Error), "{text}");
    assert!(f.id.starts_with("1 "), "{}", f.id);
}

/// Raum x 0–8 m, y −6…0 m mit Herd an der Nordwand (Ursprung 3 | −5,6), Tür zur Straße bei
/// x 6 m. Fenster hat er im Norden.
fn living() -> DistrictDef {
    living_with(vec![object("stove", "stove", Some((3.0, -5.59, 0)))])
}

fn living_with(objects: Vec<PlacedObjectDef>) -> DistrictDef {
    let mut r = room("living", 0, GridRect::new(0, -12, 16, 12));
    r.objects = objects;
    district(vec![r], vec![door("living", "street", 6.0, 0.0)])
}

/// Alle fünf Lagen ohne Befund, an der richtigen Stelle und richtig gedreht.
#[test]
fn jede_lage() {
    let (_, gb, furn) = set_up(
        living(),
        r#"
        OnObject(prop: "cooking_pot", object: "stove", x: 0.1, y: 0.91, z: 0.1, rot: 30),
        OnWall(prop: "upper_cabinet", room: "living", wall: West, along: -0.8, height: 1.45),
        OnCeiling(prop: "ceiling_lamp", room: "living", x: 4, y: -3),
        OnFloor(prop: "pizza_box", room: "living", x: 5, y: -3, rot: 20),
        Standing(prop: "coat_rack", room: "living", x: 7, y: -4, rot: 90),
        "#,
    );
    assert_eq!(furn.decor_findings, []);
    let [pot, cabinet, lamp, pizza, rack] = &furn.decor[..] else {
        panic!("{:#?}", furn.decor);
    };
    assert_eq!((pot.origin_mm, pot.rot), ([3_100, 910, -5_490], 30));
    // Rückseite an der Innenfläche der Westwand, Vorderseite nach Osten.
    assert_eq!(cabinet.rot, 90);
    assert_eq!(cabinet.min_mm, [100, 1_450, -1_310]);
    assert_eq!(cabinet.max_mm, [100 + 369, 1_450 + 720, -290]);
    assert_eq!(lamp.max_mm[1], 2_800, "Oberkante an der Decke");
    assert_eq!((pizza.rot, pizza.min_mm[1]), (20, 0));
    assert_eq!(rack.origin_mm, [7_000, 0, -4_000]);
    let living = furn.placements[0].place;
    assert!(furn.decor.iter().all(|d| d.place == living && d.floor == 0));

    // Im Weg: der Garderobenständer, und der Schrank ragt in Kopfhöhe vor.
    let blocks: Vec<&str> = furn
        .decor
        .iter()
        .filter(|d| d.blocks)
        .map(|d| &*d.prop)
        .collect();
    assert_eq!(blocks, ["upper_cabinet", "coat_rack"]);
    let colliders = city_graybox::colliders(&gb, &furn);
    let decor = colliders.iter().filter(|c| c.kind == ColliderKind::Decor);
    assert_eq!(decor.count(), 2);
}

/// Auch auf einem gedrehten Möbel zählen Punkt und Drehung in dessen Koordinaten.
#[test]
fn auf_gedrehtem_moebel() {
    let stove = object("stove", "stove", Some((3.0, -0.5, 180)));
    let text =
        r#"OnObject(prop: "cooking_pot", object: "stove", x: 0.1, y: 0.91, z: 0.05, rot: 200)"#;
    let (_, _, furn) = set_up(living_with(vec![stove]), text);
    assert_eq!(furn.decor_findings, []);
    let pot = &furn.decor[0];
    assert_eq!((pot.origin_mm, pot.rot), ([2_900, 910, -550], 20));
}

/// Was im Weg ist, fehlt im Boden der Navigation, alles andere ändert dort nichts.
#[test]
fn navigation() {
    let area = |text: &str| -> f32 {
        let (reg, gb, furn) = set_up(living(), text);
        let layout = reg.district_layout("test").unwrap();
        let input = city_graybox::nav_input(reg.district("test").unwrap(), layout, &gb, &furn);
        let tile = input.tile(layout.place_id("living").unwrap()).unwrap();
        let v = &tile.input.vertices;
        let half = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| v[i as usize]);
            ((b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)).abs() / 2.0
        };
        tile.input.triangles.iter().map(half).sum()
    };
    let bare = area("");
    let small = r#"
        OnObject(prop: "cooking_pot", object: "stove", x: 0, y: 0.91, z: 0),
        OnFloor(prop: "pizza_box", room: "living", x: 5, y: -3),
        OnCeiling(prop: "ceiling_lamp", room: "living", x: 4, y: -3),
    "#;
    assert_eq!(area(small), bare);
    let rack = r#"Standing(prop: "coat_rack", room: "living", x: 7, y: -4)"#;
    assert!((bare - area(rack) - 0.438 * 0.438).abs() < 1e-3);
}

#[test]
fn auf_dem_moebel() {
    let on = |prop: &str, x: f32, y: f32, z: f32| {
        format!(r#"OnObject(prop: "{prop}", object: "stove", x: {x}, y: {y}, z: {z})"#)
    };
    for (text, want) in [
        (on("cooking_pot", 0.4, 0.91, 0.0), "ragt über `stove`"),
        (on("cooking_pot", 0.0, 1.2, 0.0), "schwebt"),
        (on("cooking_pot", 0.0, -0.1, 0.0), "ragt über `stove`"),
    ] {
        let found = findings(living(), &text);
        assert!(
            found.iter().any(|f| f.message.contains(want)),
            "{text}: {found:#?}"
        );
    }
    let bed = || living_with(vec![object("bed", "bed", Some((3.0, -4.5, 0)))]);
    let (_, _, furn) = set_up(bed(), "");
    let [x, _, z] = furn.placements[0].slots[0].point_mm;
    let at = |v: i32, origin: i32| (v - origin) as f32 / 1000.0;
    let pizza = format!(
        r#"OnObject(prop: "pizza_box", object: "bed", x: {}, y: 0.5, z: {})"#,
        at(x, 3_000),
        at(z, -4_500),
    );
    one(bed(), &pizza, Rule::Placement, "liegt auf dem Slot `bed.");
}

/// Ein Möbel ohne Platz meldet die Kulisse nur, wenn sein Ort keinen Grundriss hat. Sonst ist
/// der Typ ungültig, und das meldet schon die Ladeprüfung.
#[test]
fn moebel_ohne_platz() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut reg = Registry::load_dir(dir).unwrap();
    reg.decor.districts.clear();
    let on = |object: &str| {
        format!(r#"OnObject(prop: "cooking_pot", object: "{object}", x: 0, y: 0.91, z: 0)"#)
    };
    let text = [on("outside_workplace_1"), on("a_flat_2_stove")].join(",");
    reg.decor.add_str("mini", FILE, &text).unwrap();
    let stove = reg.objects.get_mut("stove").unwrap();
    stove.footprint.as_mut().unwrap().width = -0.6;
    let found = city_graybox::validate(&reg);
    let [f] = &found[..] else {
        panic!("{found:#?}");
    };
    assert_eq!(f.id, "1 cooking_pot");
    assert!(f.message.contains("an keinem Platz"), "{}", f.message);
}

/// Steht ein Möbel falsch, bleibt es bei dessen Befund, auch wenn Kulisse darauf oder daran
/// steht.
#[test]
fn nur_der_verursacher() {
    let decor = r#"
        OnObject(prop: "cooking_pot", object: "stove", x: 0, y: 0.91, z: 0),
        Standing(prop: "coat_rack", room: "living", x: 1.25, y: -1.25),
        OnFloor(prop: "pizza_box", room: "living", x: 1.25, y: -1.8),
    "#;
    let tiny = |object_type: &str, pose| {
        let mut r = room("living", 0, GridRect::new(0, -5, 5, 5));
        r.objects = vec![object("stove", object_type, pose)];
        district(vec![r], vec![door("living", "street", 1.25, 0.0)])
    };
    // Rückfall in der Raummitte, wo auch Kulisse steht: Der Ofen lässt keinen Platz.
    let mut full = tiny("stove", None);
    let oven = object("oven", "bakery_oven", Some((1.25, -1.25, 0)));
    full.buildings[0].units[0].rooms[0].objects.push(oven);
    // Pose in der Wand.
    let in_wall = tiny("stove", Some((1.25, -2.45, 0)));
    for def in [full, in_wall] {
        let (_, _, furn) = set_up(def, decor);
        assert!(furn.findings.iter().any(|f| f.id() == "stove"));
        for f in &furn.decor_findings {
            let text = f.problem.to_string();
            assert!(
                !f.key.starts_with("1 ") && !text.contains("`stove"),
                "{f:?}"
            );
        }
    }
    // Unbekannter Typ: Die Ladeprüfung nennt ihn.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut reg = Registry::load_dir(dir).unwrap();
    reg.insert_district(tiny("gibtsnicht", None)).unwrap();
    reg.decor.districts.clear();
    let pot = decor.lines().nth(1).unwrap();
    reg.decor.add_str("test", FILE, pot).unwrap();
    assert!(reg.validate().is_err());
    assert_eq!(city_graybox::validate(&reg), []);
    // Unbekannter Raum: ebenso, und nur einmal.
    let lost = r#"OnFloor(prop: "rug", room: "nirgends", x: 1, y: -1)"#;
    reg.decor.districts.clear();
    reg.decor.add_str("mini", FILE, lost).unwrap();
    assert_eq!(city_graybox::validate(&reg), []);
}

#[test]
fn an_der_wand() {
    let wall = |side: WallSide, along: f32, height: f32| {
        format!(
            r#"OnWall(prop: "upper_cabinet", room: "living", wall: {side:?}, along: {along}, height: {height})"#
        )
    };
    let (_, gb, _) = set_up(living(), "");
    let north = gb.windows.iter().find(|w| w.edge.line == -6_000).unwrap();
    let pane = (north.edge.from + north.edge.to) as f32 / 2_000.0;
    let rule = Rule::Placement;
    one(
        living(),
        &wall(WallSide::North, pane, 1.45),
        rule,
        "Fenster",
    );
    // Über dem Herd, dessen Höhe 0,91 m ist.
    let found = findings(living(), &wall(WallSide::North, 3.0, 0.5));
    assert!(
        found
            .iter()
            .any(|f| f.message.contains("überlappt `stove`")),
        "{found:#?}"
    );
    // In der Türöffnung ist keine Wand; über dem Sturz schon.
    let found = findings(living(), &wall(WallSide::South, 6.0, 1.3));
    assert!(
        found.iter().any(|f| f.message.contains("vor einer Wand")),
        "{found:#?}"
    );
    assert!(
        found.iter().any(|f| f.message.contains("Vorzone der Tür")),
        "{found:#?}"
    );
    let small =
        r#"OnWall(prop: "wall_clock_retro", room: "living", wall: South, along: 6, height: 2.25)"#;
    assert_eq!(findings(living(), small), []);
    // Zu hoch steckt er in der Decke.
    let found = findings(living(), &wall(WallSide::West, -0.8, 2.3));
    assert!(
        found.iter().any(|f| f.message.contains("steckt in")),
        "{found:#?}"
    );
    // An der Straße steht im Norden das Haus, im Süden nichts.
    let sign = |side: &str| {
        format!(
            r#"OnWall(prop: "wall_clock_retro", room: "street", wall: {side}, along: 4, height: 2.2)"#
        )
    };
    assert_eq!(findings(living(), &sign("North")), []);
    one(living(), &sign("South"), rule, "vor einer Wand");
}

#[test]
fn vor_dem_lichtschalter() {
    let (reg, gb, furn) = set_up(living(), "");
    let layout = reg.district_layout("test").unwrap();
    let switches = city_graybox::light_switches(layout, &gb, &furn);
    let x = (switches[0].min_mm[0] + switches[0].max_mm[0]) as f32 / 2_000.0 + 0.17;
    let clock = |height: f32| {
        format!(
            r#"OnWall(prop: "wall_clock_retro", room: "living", wall: South, along: {x}, height: {height})"#
        )
    };
    one(living(), &clock(1.0), Rule::Placement, "Lichtschalter");
    assert_eq!(findings(living(), &clock(2.2)), []);
    let rack = format!(r#"Standing(prop: "coat_rack", room: "living", x: {x}, y: -0.4)"#);
    let found = findings(living(), &rack);
    assert!(
        found.iter().any(|f| f.message.contains("Lichtschalter")),
        "{found:#?}"
    );
}

#[test]
fn auf_dem_boden() {
    let at = |kind: &str, prop: &str, x: f32, y: f32| {
        format!(r#"{kind}(prop: "{prop}", room: "living", x: {x}, y: {y})"#)
    };
    let rule = Rule::Placement;
    // Flaches darf vor der Tür und unter Möbeln liegen, Höheres nicht.
    assert_eq!(findings(living(), &at("OnFloor", "doormat", 6.0, -0.4)), []);
    assert_eq!(findings(living(), &at("OnFloor", "rug", 3.0, -5.1)), []);
    one(
        living(),
        &at("OnFloor", "pizza_box", 6.0, -0.4),
        rule,
        "Vorzone der Tür",
    );
    one(
        living(),
        &at("OnFloor", "pizza_box", 3.0, -4.9),
        rule,
        "Freiquadrat vor dem Slot",
    );
    one(
        living(),
        &at("Standing", "coat_rack", 3.45, -5.59),
        rule,
        "überlappt `stove`",
    );
    let found = findings(living(), &at("OnFloor", "rug", 7.5, -3.0));
    assert!(
        found.iter().any(|f| f.message.contains("ragt aus")),
        "{found:#?}"
    );
}

/// Zwei Stücke übereinander: ein Befund beim ersten. Gestapelt berühren sie sich nur.
#[test]
fn kulisse_untereinander() {
    let two = |y: f32| {
        format!(
            r#"OnObject(prop: "pizza_box", object: "stove", x: 0, y: 0.91, z: 0),
               OnObject(prop: "pizza_box", object: "stove", x: 0.02, y: {y}, z: 0, rot: 10)"#
        )
    };
    one(
        living(),
        &two(0.92),
        Rule::Placement,
        "überlappt `2 pizza_box`",
    );
}

/// Auf anderer Kulisse: `height` zählt ab dem Boden, darunter muss etwas stehen.
#[test]
fn auf_anderer_kulisse() {
    let mug = |x: f32, height: f32| {
        format!(
            r#"OnDecor(prop: "coffee_mug", room: "living", x: {x}, y: -3, height: {height}),
               Standing(prop: "dining_table", room: "living", x: 5, y: -3)"#
        )
    };
    let (_, _, furn) = set_up(living(), &mug(5.2, 0.75));
    assert_eq!(furn.decor_findings, []);
    assert_eq!(furn.decor[0].origin_mm, [5_200, 750, -3_000]);
    assert!(!furn.decor[0].blocks);
    for text in [mug(5.2, 1.0), mug(4.0, 0.75)] {
        one(living(), &text, Rule::Placement, "steht auf keiner Kulisse");
    }
}

/// Ein Schrank quer im Flur: Beide Portale sind da, aber der Weg dazwischen ist zu. Slots
/// braucht der Raum dafür keine.
#[test]
fn versperrter_weg() {
    let hall = room("hall", 0, GridRect::new(0, -12, 3, 12));
    let back = room("back", 0, GridRect::new(0, -18, 3, 6));
    let def = || {
        district(
            vec![hall.clone(), back.clone()],
            vec![
                door("hall", "street", 0.75, 0.0),
                door("back", "hall", 0.75, -6.0),
            ],
        )
    };
    let wardrobe = r#"Standing(prop: "wardrobe", room: "hall", x: 0.75, y: -3)"#;
    let found = findings(def(), wardrobe);
    let way: Vec<_> = found.iter().filter(|f| f.rule == Rule::Slots).collect();
    assert_eq!(way.len(), 1, "{found:#?}");
    assert!(
        way[0].message.contains("versperrt den Weg zum Portal"),
        "{}",
        way[0].message
    );
    // Der zweite trägt keine Schuld.
    let both = format!(r#"{wardrobe}, Standing(prop: "coat_rack", room: "back", x: 0.4, y: -8.5)"#);
    let found = findings(def(), &both);
    assert!(found.iter().all(|f| f.id.starts_with("1 ")), "{found:#?}");
}

/// Der Weg zum Herd ist zu, sobald das zweite Stück steht; nur dieses wird gemeldet.
#[test]
fn versperrter_slot() {
    let narrow = || {
        let mut r = room("living", 0, GridRect::new(0, -12, 5, 12));
        r.objects = vec![object("stove", "stove", Some((1.25, -5.59, 0)))];
        district(vec![r], vec![door("living", "street", 1.25, 0.0)])
    };
    let coat = r#"Standing(prop: "coat_rack", room: "living", x: 1.7, y: -3)"#;
    let pair = format!(r#"Standing(prop: "coat_rack", room: "living", x: 0.8, y: -3), {coat}"#);
    assert_eq!(findings(narrow(), coat), []);
    let found = findings(narrow(), &pair);
    let [f] = &found[..] else {
        panic!("{found:#?}");
    };
    assert_eq!((f.rule, f.id.as_str()), (Rule::Slots, "2 coat_rack"));
    assert!(f.message.contains("zum Slot `stove."), "{}", f.message);
}

/// Vor dem Sofa bleibt Platz zum Hinsetzen, auch wenn man von der Seite noch herankäme.
#[test]
fn vor_dem_sofa() {
    let sofa = || living_with(vec![object("sofa", "sofa", Some((3.0, -5.4, 0)))]);
    let table = |y: f32| format!(r#"Standing(prop: "coffee_table", room: "living", x: 3, y: {y})"#);
    assert_eq!(findings(sofa(), &table(-4.0)), []);
    one(sofa(), &table(-4.3), Rule::Slots, "herantritt");
}

#[test]
fn an_der_treppe() {
    let def = || {
        let hall = |id: &str, floor| room(id, floor, GridRect::new(0, -16, 9, 16));
        district(
            vec![hall("eg", 0), hall("og", 1)],
            vec![
                door("eg", "street", 1.0, 0.0),
                stairs("eg", "og", 2.0, -4.0),
            ],
        )
    };
    let (_, gb, _) = set_up(def(), "");
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    let PlanRect { x0, x1, y0, y1 } = gb.stairs[0].footprint;
    let (x, y) = ((x0 + x1) as f32 / 2_000.0, (y0 + y1) as f32 / 2_000.0);
    for text in [
        format!(r#"Standing(prop: "coat_rack", room: "eg", x: {x}, y: {y})"#),
        format!(r#"OnFloor(prop: "pizza_box", room: "eg", x: {x}, y: {y})"#),
    ] {
        let found = findings(def(), &text);
        assert!(
            found.iter().any(|f| f.message.contains("Zone der Treppe")),
            "{found:#?}"
        );
    }
}

/// Kulisse steht nach den Möbeln: Posen, Quader und Befunde bleiben, wie sie sind.
#[test]
fn moebel_bleiben_stehen() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(&dir).unwrap();
    let mut bare = Registry::load_dir(&dir).unwrap();
    bare.decor.districts.clear();
    let (gb, with) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let (_, without) = city_graybox::furnish_registry(&bare, "mini").unwrap();
    assert_eq!(with.decor_findings, []);
    // Erst die einzelnen Stücke, dann die Vorlagen.
    let by_hand = &reg.decor.district("mini").unwrap().decor;
    let keys = by_hand.iter().map(|d| (&d.file, &d.key));
    let placed = with.decor.iter().map(|d| (&d.file, &d.key));
    assert!(placed.take(by_hand.len()).eq(keys));
    assert_eq!(
        (&with.placements, &with.boxes),
        (&without.placements, &without.boxes)
    );
    let layout = reg.district_layout("mini").unwrap();
    let switches = city_graybox::light_switches(layout, &gb, &with);
    assert_eq!(
        switches,
        city_graybox::light_switches(layout, &gb, &without)
    );
}

/// Was über Kopfhöhe auslädt, steht nur mit seiner Standfläche im Weg, darf über den Rand ragen
/// und stößt oben trotzdem an.
#[test]
fn baum_am_strassenrand() {
    let tree = |x: f32, y: f32| {
        format!(r#"Standing(prop: "tree_street", room: "street", x: {x}, y: {y}, rot: 90)"#)
    };
    let (reg, gb, furn) = set_up(living(), "");
    let layout = reg.district_layout("test").unwrap();
    let spaces = city_graybox::spaces(reg.district("test").unwrap(), layout).0;
    let street = spaces.iter().find(|s| s.key == "street").unwrap().rect;
    drop((gb, furn));
    // Der Stamm steht 0,3 m vor dem südlichen Rand, die Krone ragt darüber hinaus.
    let edge = (street.y1 - 300) as f32 / 1_000.0;
    let (_, gb, furn) = set_up(living(), &tree(3.0, edge));
    assert_eq!(furn.decor_findings, []);
    let [d] = &furn.decor[..] else { panic!() };
    assert!(d.plan().y1 > street.y1 && d.way.y1 < street.y1);
    assert!(d.way.width() < 400 && d.plan().width() > 2_500, "{d:?}");
    let colliders = city_graybox::colliders(&gb, &furn);
    let trunk = colliders.iter().find(|c| c.kind == ColliderKind::Decor);
    let city_graybox::ColliderShape::Cuboid { min_mm, max_mm } = trunk.unwrap().shape else {
        panic!("{trunk:?}");
    };
    assert_eq!((min_mm[0], max_mm[0]), (d.way.x0, d.way.x1));
    // Nah am Haus steckt die Krone in der Wand, zwei Bäume wachsen ineinander.
    one(living(), &tree(3.0, 0.8), Rule::Placement, "steckt in");
    let pair = [tree(3.0, edge), tree(5.0, edge)].join(",");
    one(
        living(),
        &pair,
        Rule::Placement,
        "überlappt `2 tree_street`",
    );
    // Darunter ist Platz.
    let bench = r#"Standing(prop: "park_bench", room: "street", x: 4.2, y: 2)"#;
    let under = format!("{}, {bench}", tree(3.0, 2.0));
    assert_eq!(findings(living(), &under), []);
}
