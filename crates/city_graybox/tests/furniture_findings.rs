//! Regeln 5 und 10 an kleinen, im Code gebauten Grundrissen (Aufgabe 3.1b,
//! Notiz 0035). Die Objekttypen kommen aus `content/objects.ron`, das
//! Fixture-Viertel `test` liegt neben `mini` in derselben Registry; geprüft
//! werden nur Befunde im Bereich ``Viertel `test` ``.

mod common;

use city_content::{
    AccessRule, DistrictDef, Finding, GridRect, OutdoorZoneDef, OutdoorZoneKind, PortalDef,
    PortalKind, Registry, Rule, Severity,
};
use city_graybox::{Furnishing, PoseSource};
use common::{district, door, object, room, stairs};
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden")
}

/// Befunde des Fixtures (Bereich ``Viertel `test` ``).
fn findings_in(reg: &mut Registry, def: DistrictDef) -> Vec<Finding> {
    reg.insert_district(def).expect("Fixture muss kompilieren");
    city_graybox::validate(reg)
        .into_iter()
        .filter(|f| f.scope == "Viertel `test`")
        .collect()
}

fn findings(def: DistrictDef) -> Vec<Finding> {
    findings_in(&mut registry(), def)
}

fn count(findings: &[Finding], rule: Rule) -> usize {
    findings.iter().filter(|f| f.rule == rule).count()
}

fn furnish(reg: &Registry, def: &DistrictDef) -> Furnishing {
    let layout = city_content::DistrictLayout::compile(def).unwrap();
    let gb = city_graybox::build(def, &layout);
    assert!(gb.findings.is_empty(), "{:?}", gb.findings);
    city_graybox::furnish(def, &layout, &reg.objects, &gb)
}

/// Raum x 0–8 m, y −6…0 m, Tür zur Straße bei (`door_x` | 0).
fn living(door_x: f32, objects: Vec<city_content::PlacedObjectDef>) -> DistrictDef {
    let mut r = room("living", 0, GridRect::new(0, -12, 16, 12));
    r.objects = objects;
    district(vec![r], vec![door("living", "street", door_x, 0.0)])
}

/// Abnahme #116: Ein Herd per Pose in der Türvorzone ergibt genau einen
/// Befund. Er schneidet nur den Rand der Vorzone (x 3,5–4,5 m, y −0,9…0 m)
/// und lässt den Zugangspunkt der Tür und den Weg frei.
#[test]
fn stove_in_door_apron() {
    let found = findings(living(
        4.0,
        vec![object("stove", "stove", Some((4.7, -0.6, 90)))],
    ));
    assert_eq!(count(&found, Rule::Placement), 1, "{found:#?}");
    assert_eq!(count(&found, Rule::Slots), 0, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.severity, f.id.as_str()), (Severity::Error, "stove"));
    assert!(
        f.message.contains("Vorzone der Tür `living ↔ street`"),
        "{}",
        f.message
    );
}

/// Abnahme #116: Ein Wasserhahn, von drei Betten eingeschlossen, ergibt genau
/// einen Befund zu Regel 5. Die Betten lassen sein Freiquadrat frei; der
/// Spalt zum Raum ist 0,355 m breit (schmaler als 0,6 m, breiter als 0,1 m;
/// Betten 1,16 × 2,03 m).
#[test]
fn faucet_enclosed_by_beds() {
    let found = findings(living(
        6.0,
        vec![
            object("faucet", "faucet", Some((3.0, -5.65, 0))),
            object("bed_left", "bed", Some((1.9, -4.85, 0))),
            object("bed_right", "bed", Some((4.1, -4.85, 0))),
            object("bed_bottom", "bed", Some((3.0, -2.9, 90))),
        ],
    ));
    assert_eq!(count(&found, Rule::Slots), 1, "{found:#?}");
    assert_eq!(count(&found, Rule::Placement), 0, "{found:#?}");
    let f = &found[0];
    assert_eq!(f.id, "faucet");
    assert!(
        f.message
            .contains("Slot `faucet.use` von Portal `living ↔ street` nicht erreichbar"),
        "{}",
        f.message
    );
}

/// Ein Herd per Pose halb in der Westwand: genau ein Befund, die Grundfläche
/// ragt aus der Innenfläche (x ab 0,1 m).
#[test]
fn stove_in_the_wall() {
    let found = findings(living(
        4.0,
        vec![object("stove", "stove", Some((0.25, -3.0, 90)))],
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Placement, "stove"));
    assert!(
        f.message
            .contains("Grundfläche von `stove` ragt aus der Innenfläche von `living`"),
        "{}",
        f.message
    );
}

/// Herd per Pose mit der Vorderseite zur Nordwand: Sein Slot liegt hinter der
/// Wand, das Freiquadrat ragt aus der Innenfläche. Dafür gibt es keinen
/// eigenen Befund zu Regel 10 (Issue #137): Ein Zugangspunkt, dessen
/// Quadrat ±0,3 m nicht in der Innenfläche liegt, ist nicht begehbar, und
/// Regel 5 nennt den Slot. Genau ein Befund.
#[test]
fn stove_facing_the_wall() {
    let found = findings(living(
        4.0,
        vec![object("stove", "stove", Some((3.0, -5.5, 180)))],
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Slots, "stove"));
    assert!(
        f.message
            .contains("Slot `stove.cook`: kein Zugangspunkt begehbar"),
        "{}",
        f.message
    );
}

/// Das Freiquadrat vor dem Herd (x 2,7–3,3 m, y −2,6…−2,0 m) schneidet einen
/// Heizkörper (x 2,585–2,725 m, Vorderseite nach Westen) um 25 mm. Beide
/// Zugangspunkte bleiben begehbar: genau ein Befund.
#[test]
fn radiator_in_front_of_the_stove() {
    let found = findings(living(
        4.0,
        vec![
            object("stove", "stove", Some((3.0, -3.0, 0))),
            object("radiator", "radiator", Some((2.655, -2.1, 270))),
        ],
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Placement, "stove"));
    assert!(
        f.message
            .contains("Freiquadrat vor Slot `stove.cook` schneidet die Grundfläche von `radiator`"),
        "{}",
        f.message
    );
}

/// Der Herd steht frei vor der Tür, sein Freiquadrat (y −1,44…−0,84 m) reicht
/// 0,06 m in die Vorzone (y −0,9…0 m): genau ein Befund.
#[test]
fn stove_clearance_in_door_apron() {
    let found = findings(living(
        4.0,
        vec![object("stove", "stove", Some((4.0, -1.85, 0)))],
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Placement, "stove"));
    assert!(
        f.message.contains(
            "Freiquadrat vor Slot `stove.cook` liegt in der Vorzone der Tür `living ↔ street`"
        ),
        "{}",
        f.message
    );
}

/// Herd per Pose vor der Tür, auf ihrem Zugangspunkt (4,0 | −0,45): gemeldet
/// wird nur der Verursacher, Regel 10 für den Herd (Vorzone) und Regel 5 für
/// das Portal. Die übrigen Objekte schaffen kein neues Problem und stehen an
/// der Wand, ohne Folgebefunde „kein gültiger Platz“ (Peter, 2026-12-21).
#[test]
fn door_blocked_by_a_pose_names_only_the_cause() {
    let def = living(
        4.0,
        vec![
            object("stove", "stove", Some((4.0, -0.5, 180))),
            object("bed", "bed", None),
            object("faucet", "faucet", None),
            object("fridge", "fridge", None),
            object("radiator", "radiator", None),
        ],
    );
    let furn = furnish(&registry(), &def);
    assert_eq!(furn.placements.len(), 5);
    for p in furn.placements.iter().filter(|p| p.object != "stove") {
        assert!(
            matches!(p.source, PoseSource::Wall(_)),
            "{}: {:?}",
            p.object,
            p.source
        );
    }
    let found = findings(def);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert_eq!(
        (found[0].rule, found[0].id.as_str()),
        (Rule::Slots, "living")
    );
    assert!(
        found[0]
            .message
            .contains("Portal `living ↔ street`: Zugangspunkt im Ort nicht begehbar"),
        "{}",
        found[0].message
    );
    assert_eq!(
        (found[1].rule, found[1].id.as_str()),
        (Rule::Placement, "stove")
    );
    assert!(
        found[1]
            .message
            .contains("Vorzone der Tür `living ↔ street`"),
        "{}",
        found[1].message
    );
}

/// Zwei Herde 0,3 m nebeneinander: Grundflächen und Freiquadrate überlappen,
/// je ein Befund.
#[test]
fn overlapping_poses() {
    let found = findings(living(
        4.0,
        vec![
            object("stove_a", "stove", Some((3.0, -3.0, 0))),
            object("stove_b", "stove", Some((3.3, -3.0, 0))),
        ],
    ));
    assert_eq!(count(&found, Rule::Placement), 2, "{found:#?}");
    assert_eq!(count(&found, Rule::Slots), 0, "{found:#?}");
    assert!(
        found[0]
            .message
            .contains("Slot `stove_a.cook` überlappt das vor `stove_b.cook`")
    );
    assert!(
        found[1]
            .message
            .contains("Grundfläche von `stove_a` überlappt `stove_b`")
    );
}

/// Mindestabstand 0,6 m (Issue #140): Zwei Herde stehen sich gegenüber. Bei
/// y −1,984 m berühren sich die Freiquadrate an der Kante (y −2,992 m), das ist
/// erlaubt; 10 mm näher überlappen sie, genau ein Befund je Paar.
#[test]
fn clearances_of_two_objects_must_not_overlap() {
    let facing = |y: f64| {
        findings(living(
            6.0,
            vec![
                object("stove_a", "stove", Some((3.0, -4.0, 0))),
                object("stove_b", "stove", Some((3.0, y, 180))),
            ],
        ))
    };
    let touching = facing(-1.984);
    assert!(touching.is_empty(), "{touching:#?}");
    let found = facing(-1.994);
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!(
        (f.rule, f.severity, f.id.as_str()),
        (Rule::Placement, Severity::Error, "stove_a")
    );
    assert_eq!(
        f.message,
        "Freiquadrat vor Slot `stove_a.cook` überlappt das vor `stove_b.cook`"
    );
}

/// Warteplätze zählen wie jeder Slot (Issue #140): w1 der Schlange (3,0 | −2,8)
/// steht im Freiquadrat vor dem Herd, w2 nicht. Slots **desselben** Objekts
/// vergleicht die Regel nicht, auch wenn sie enger stehen als 0,6 m.
#[test]
fn queue_slots_count_against_other_objects_only() {
    let mut reg = registry();
    let mut dense = reg.objects["queue"].clone();
    dense.id = "dense_queue".into();
    for (i, slot) in dense.slots.iter_mut().enumerate() {
        slot.offset.2 = 1.2 + 0.4 * i as f32;
    }
    reg.objects.insert(dense.id.clone(), dense);
    let def = living(6.0, vec![object("queue", "dense_queue", None)]);
    assert!(findings_in(&mut reg, def).is_empty());

    let found = findings(living(
        7.0,
        vec![
            object("queue", "queue", Some((1.8, -2.8, 90))),
            object("stove", "stove", Some((3.0, -4.0, 0))),
        ],
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0]
            .message
            .contains("Slot `queue.w1` überlappt das vor `stove.cook`"),
        "{}",
        found[0].message
    );
}

/// Slots auf dem Objekt (Bett, Dusche, Sofa, Haltestelle) haben kein
/// Freiquadrat: Der Zugang des Sofas (y −3,25 m) liegt 0,54 m vor dem des Herds
/// gegenüber (y −2,708 m), ohne Befund.
#[test]
fn slots_on_objects_have_no_clearance() {
    let def = living(
        6.0,
        vec![
            object("sofa", "sofa", Some((3.0, -4.0, 0))),
            object("stove", "stove", Some((3.0, -2.0, 180))),
        ],
    );
    let furn = furnish(&registry(), &def);
    let access: Vec<_> = furn
        .placements
        .iter()
        .map(|p| p.slots[0].access_mm[0])
        .collect();
    assert_eq!(access, [[3_000, -3_250], [3_000, -2_708]]);
    let found = findings(def);
    assert!(found.is_empty(), "{found:#?}");
}

/// Treppenhaus x 0–4 m, y −12…0 m auf zwei Stockwerken, Treppe an der
/// Ostwand (x 1,5–3,9 m, y −7,7…−4,3 m), Antritt bei y −7,7 m.
fn stairwell(
    lower: Vec<city_content::PlacedObjectDef>,
    upper: Vec<city_content::PlacedObjectDef>,
) -> DistrictDef {
    stairwell_at(-6.0, lower, upper)
}

/// Wie [`stairwell`], die Treppe auf Portalposition y = `stair_y` (Mitte
/// der Treppe; an der Nordwand geklemmt auf Antritt y −11,9 m).
fn stairwell_at(
    stair_y: f32,
    lower: Vec<city_content::PlacedObjectDef>,
    upper: Vec<city_content::PlacedObjectDef>,
) -> DistrictDef {
    let mut ground = room("stairs_0", 0, GridRect::new(0, -24, 8, 24));
    ground.objects = lower;
    let mut first = room("stairs_1", 1, GridRect::new(0, -24, 8, 24));
    first.objects = upper;
    district(
        vec![ground, first],
        vec![
            door("stairs_0", "street", 1.0, 0.0),
            stairs("stairs_0", "stairs_1", 2.0, stair_y),
        ],
    )
}

/// Oben auf dem Loch der Treppe und unten im Antritt: Befunde zu Regel 10,
/// die Slots bleiben erreichbar. Oben liegt auch das Freiquadrat vor dem Herd
/// in der Zone (Issue #137), unten zeigt es von der Treppe weg.
#[test]
fn objects_on_the_stairs() {
    let found = findings(stairwell(
        vec![object("stove_low", "stove", Some((1.0, -9.0, 180)))],
        vec![object("stove_high", "stove", Some((1.8, -6.0, 270)))],
    ));
    assert_eq!(count(&found, Rule::Slots), 0, "{found:#?}");
    for (id, n) in [("stove_low", 1), ("stove_high", 2)] {
        let mine: Vec<_> = found.iter().filter(|f| f.id == id).collect();
        assert_eq!(mine.len(), n, "{id}: {found:#?}");
        for f in mine {
            assert_eq!(f.rule, Rule::Placement);
            assert!(
                f.message.contains("Zone der Treppe `stairs_0 ↔ stairs_1`"),
                "{}",
                f.message
            );
        }
    }
}

/// Der Herd steht südlich der Treppenzone (Zone ab y −8,9 m), sein Slot zeigt
/// zur Treppe: Die Grundfläche ist frei, das Freiquadrat (y −9,2…−8,6 m)
/// reicht in die Zone. Die Automatik verbietet das, die Prüfung meldet es
/// seit Issue #137 ebenso: genau ein Befund zu Regel 10.
#[test]
fn clearance_in_stair_zone() {
    let found = findings(stairwell(
        vec![object("stove", "stove", Some((1.0, -9.6, 0)))],
        Vec::new(),
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Placement, "stove"));
    assert!(
        f.message.contains(
            "Freiquadrat vor Slot `stove.cook` liegt in der Zone der Treppe `stairs_0 ↔ stairs_1`"
        ),
        "{}",
        f.message
    );
}

/// Ohne Pose meidet die Automatik Treppe, Antritt, Austritt und Durchgang.
/// Die Treppe steht im Norden (y −10,6…−7,2 m, Antritt 1,3 m vor der
/// Nordwand), ihre Zone deckt die ganze Nordwand ab: Ohne die Zone stünden
/// die Objekte dort (kleinste Belegung, bei Gleichstand Nord zuerst).
#[test]
fn automatic_placement_avoids_the_stairs() {
    let reg = registry();
    let def = stairwell_at(
        -8.9,
        vec![object("radiator_low", "radiator", None)],
        vec![
            object("radiator_high", "radiator", None),
            object("fridge_high", "fridge", None),
        ],
    );
    let furn = furnish(&reg, &def);
    assert!(furn.findings.is_empty(), "{:#?}", furn.findings);
    assert_eq!(furn.placements.len(), 3);
    let zone = city_graybox::PlanRect::new(100, -11_800, 3_900, -7_200);
    for p in &furn.placements {
        assert_ne!(p.source, PoseSource::Fallback);
        assert!(
            !p.footprint.unwrap().overlaps(&zone),
            "{} {:?}",
            p.object,
            p.pose
        );
    }
    assert!(findings(def).is_empty());
}

const STAIR_PORTAL_BLOCKED: &str =
    "Portal `stairs_0 ↔ stairs_1`: Zugangspunkt im Ort nicht begehbar";

/// Antritt bündig an der Nordwand (Treppe y −11,9…−8,5 m): Der Zugangspunkt
/// 0,45 m vor dem Antritt liegt hinter der Wand. Der Ort hat ein Objekt mit
/// Slot (Heizkörper per Pose an der Westwand), also meldet Regel 5 das
/// Treppenportal, statt es ungeprüft zu lassen.
#[test]
fn stairs_flush_with_the_wall_block_their_portal() {
    let found = findings(stairwell_at(
        -10.2,
        vec![object("radiator", "radiator", Some((0.225, -4.0, 90)))],
        Vec::new(),
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Slots, "stairs_0"));
    assert!(f.message.contains(STAIR_PORTAL_BLOCKED), "{}", f.message);
}

/// Antritt 0,5 m vor der Nordwand: Der Zugangspunkt liegt im Raum, ist aber
/// nicht begehbar. Gemeldet wird nur die Ursache, das Treppenportal; der
/// Heizkörper schafft kein neues Problem und bekommt einen Platz (Peter,
/// 2026-12-21: ein Kandidat gilt, wenn er kein neues Erreichbarkeitsproblem
/// schafft).
#[test]
fn stairs_too_close_to_the_wall_name_the_portal() {
    let reg = registry();
    let def = stairwell_at(-9.7, vec![object("radiator", "radiator", None)], Vec::new());
    let furn = furnish(&reg, &def);
    assert_eq!(furn.placements.len(), 1);
    assert_ne!(furn.placements[0].source, PoseSource::Fallback);
    let found = findings(def);
    assert_eq!(found.len(), 1, "{found:#?}");
    let f = &found[0];
    assert_eq!((f.rule, f.id.as_str()), (Rule::Slots, "stairs_0"));
    assert!(f.message.contains(STAIR_PORTAL_BLOCKED), "{}", f.message);
}

/// Ein Bett passt nicht in einen Raum von 1,5 × 1,5 m: Rückfall-Pose in der
/// Mitte und genau ein Befund, keine Folgebefunde.
#[test]
fn bed_in_a_tiny_room_falls_back() {
    let mut r = room("closet", 0, GridRect::new(0, -3, 3, 3));
    r.objects = vec![object("bed", "bed", None)];
    let def = district(vec![r], vec![door("closet", "street", 0.75, 0.0)]);
    let reg = registry();
    let furn = furnish(&reg, &def);
    let p = &furn.placements[0];
    assert_eq!(p.source, PoseSource::Fallback);
    assert_eq!((p.pose.x_mm, p.pose.y_mm, p.pose.rot), (750, -750, 0));
    let found = findings(def);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].rule, Rule::Placement);
    assert!(found[0].message.contains("kein gültiger Platz für `bed`"));
}

/// Ein Typ mit Modell ohne Grundfläche ist eine Warnung (Regel 10); das
/// Objekt steht als Punkt im freien Durchgang.
#[test]
fn type_without_footprint_is_a_warning() {
    let mut reg = registry();
    let mut plain = reg.objects["stove"].clone();
    plain.id = "stove_plain".into();
    plain.footprint = None;
    reg.objects.insert(plain.id.clone(), plain);
    let def = living(4.0, vec![object("stove", "stove_plain", None)]);
    let furn = furnish(&reg, &def);
    let p = &furn.placements[0];
    assert_eq!((p.footprint, p.source), (None, PoseSource::Free));
    let all = {
        reg.insert_district(def).unwrap();
        city_graybox::validate(&reg)
    };
    let warnings: Vec<_> = all
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .collect();
    assert_eq!(warnings.len(), 1, "{all:#?}");
    let w = warnings[0];
    assert_eq!(
        (w.rule, w.scope.as_str(), w.id.as_str()),
        (Rule::Placement, "objects.ron", "stove_plain")
    );
    assert!(
        all.iter().all(|f| f.severity == Severity::Warning),
        "{all:#?}"
    );
}

fn zone(id: &str, rect: GridRect) -> OutdoorZoneDef {
    OutdoorZoneDef {
        id: id.into(),
        kind: OutdoorZoneKind::Sidewalk,
        rect,
        access: AccessRule::default(),
        opening_hours: None,
        capacity: 16,
        objects: Vec::new(),
    }
}

fn sidewalk(a: &str, b: &str, x: f32, y: f32) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind: PortalKind::Sidewalk,
        position: Some((x, y)),
    }
}

/// Außenzone `stop` (x 4–10 m, y 5–8 m) mit Nachbarzonen im Norden, Westen
/// und Osten: Die Haltestelle steht an der freien Südkante, die Vorderseite
/// zeigt nach Norden zur Straße.
#[test]
fn outdoor_object_at_the_free_edge() {
    let mut def = living(4.0, Vec::new());
    let mut stop = zone("stop", GridRect::new(8, 10, 12, 6));
    stop.objects = vec![object("tram_stop", "tram_stop", None)];
    def.outdoor.extend([
        stop,
        zone("walk_west", GridRect::new(0, 10, 8, 6)),
        zone("walk_east", GridRect::new(20, 10, 20, 6)),
    ]);
    def.portals.extend([
        sidewalk("street", "stop", 7.0, 5.0),
        sidewalk("walk_west", "stop", 4.0, 6.5),
        sidewalk("stop", "walk_east", 10.0, 6.5),
    ]);
    let reg = registry();
    let furn = furnish(&reg, &def);
    assert!(furn.findings.is_empty(), "{:#?}", furn.findings);
    let p = &furn.placements[0];
    assert_eq!(p.source, PoseSource::Wall(city_graybox::Side::South));
    assert_eq!(p.pose.rot, 180);
    assert_eq!(p.footprint.unwrap().y1, 8_000, "Rücken an der Südkante");
    // Blick nach Norden (yaw 0).
    assert_eq!(p.slots[0].yaw_cdeg, 0);
    assert!(findings(def).is_empty());
}

/// Eine Warteschlange ohne Pose steht im freien Durchgang; alle sechs
/// Warteplätze sind erreichbar.
#[test]
fn queue_without_pose_is_placed_freely() {
    let reg = registry();
    let def = living(4.0, vec![object("queue", "queue", None)]);
    let furn = furnish(&reg, &def);
    assert!(furn.findings.is_empty(), "{:#?}", furn.findings);
    let p = &furn.placements[0];
    assert_eq!(p.source, PoseSource::Free);
    assert_eq!(p.slots.len(), 6);
    assert!(furn.boxes.is_empty(), "Punktobjekt ohne Quader");
    assert!(findings(def).is_empty());
}

/// Eine Tür ohne Position ist ein Fehler zu Regel 2 (Peter, 2026-12-21); die
/// Platzierung läuft dann nicht (keine Folgebefunde).
#[test]
fn door_without_position_is_rule_2() {
    let mut def = living(4.0, vec![object("stove", "stove", Some((4.0, -0.4, 0)))]);
    def.buildings[0].units[0]
        .rooms
        .push(room("side", 0, GridRect::new(16, -12, 8, 12)));
    def.portals.push(door("side", "street", 10.0, 0.0));
    def.portals.push(PortalDef {
        position: None,
        ..door("living", "side", 8.0, -3.0)
    });
    let found = findings(def);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        (found[0].rule, found[0].id.as_str()),
        (Rule::Portals, "living")
    );
    assert!(found[0].message.contains("keine Position"));
}

/// `content/` hat keine Befunde zu den Regeln 5 und 10 (Abnahme #116).
#[test]
fn content_has_no_geometry_findings() {
    let reg = registry();
    let found = city_graybox::validate(&reg);
    assert!(found.is_empty(), "{found:#?}");
}
