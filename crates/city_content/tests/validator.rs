//! Gebäude- und Content-Validator (Issue #59, Notiz 0020): je Regel ein
//! absichtlich kaputtes Mini-Fixture, mehrere Verstöße auf einmal, der
//! ausgelieferte Content und Pflicht-Tags allein aus RON.

use city_content::{
    AccessRule, ContentValidator, DistrictDef, Finding, PlacedObjectDef, PortalDef, PortalKind,
    Rule, Severity, SlotBinding, StatusTrigger, ValidationReport, validate_dir,
};
use city_core::rules::{Condition, Effect};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn content_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

/// Kleines, gültiges Viertel: Treppenhaus, eine Wohnung mit allen
/// Pflichtobjekten außer der Heizquelle, eine Bäckerei mit Backstube.
const FIXTURE: &str = r#"
DistrictDef(
    id: "fx",
    name: "Fixture",
    buildings: [
        BuildingDef(
            id: "fx_house",
            name: "Haus",
            floors: 2,
            units: [
                UnitDef(
                    id: "fx_common",
                    kind: Common,
                    rooms: [
                        RoomDef(id: "fx_stairs_0", kind: "stairwell", rect: GridRect(x: 0, y: 0, w: 8, h: 8), capacity: 4),
                    ],
                ),
                UnitDef(
                    id: "fx_flat",
                    kind: Apartment,
                    occupancy: Some(Household(members: ["retiree"])),
                    rooms: [
                        RoomDef(
                            id: "fx_flat_living",
                            kind: "living",
                            rect: GridRect(x: 8, y: 0, w: 8, h: 8),
                            access: HouseholdOnly,
                            capacity: 4,
                            objects: [
                                PlacedObjectDef(id: "fx_bed", object_type: "bed"),
                                PlacedObjectDef(id: "fx_stove", object_type: "stove"),
                                PlacedObjectDef(id: "fx_faucet", object_type: "faucet"),
                                PlacedObjectDef(id: "fx_radiator", object_type: "radiator"),
                            ],
                        ),
                        RoomDef(
                            id: "fx_flat_bath",
                            kind: "bath",
                            rect: GridRect(x: 16, y: 0, w: 4, h: 8),
                            access: HouseholdOnly,
                            capacity: 1,
                            objects: [
                                PlacedObjectDef(id: "fx_toilet", object_type: "toilet"),
                            ],
                        ),
                    ],
                ),
            ],
        ),
        BuildingDef(
            id: "fx_shop_house",
            name: "Bäckerei",
            units: [
                UnitDef(
                    id: "fx_bakery",
                    kind: Shop,
                    rooms: [
                        RoomDef(
                            id: "fx_bakery_shop",
                            kind: "bakery",
                            rect: GridRect(x: 24, y: 0, w: 8, h: 8),
                            capacity: 6,
                            objects: [
                                PlacedObjectDef(id: "fx_counter", object_type: "bakery_counter"),
                            ],
                        ),
                        RoomDef(
                            id: "fx_bakehouse",
                            kind: "bakehouse",
                            rect: GridRect(x: 32, y: 0, w: 8, h: 8),
                            access: StaffOnly,
                            capacity: 2,
                            objects: [
                                PlacedObjectDef(id: "fx_oven", object_type: "bakery_oven"),
                            ],
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: [
        OutdoorZoneDef(id: "fx_street", kind: Street, rect: GridRect(x: 0, y: 8, w: 48, h: 8)),
    ],
    portals: [
        PortalDef(a: "fx_stairs_0", b: "fx_street", kind: Door(lockable: true)),
        PortalDef(a: "fx_flat_living", b: "fx_stairs_0", kind: Door(lockable: true)),
        PortalDef(a: "fx_flat_living", b: "fx_flat_bath", kind: Door(lockable: false)),
        PortalDef(a: "fx_bakery_shop", b: "fx_street", kind: Door(lockable: true)),
        PortalDef(a: "fx_bakery_shop", b: "fx_bakehouse", kind: Door(lockable: false)),
    ],
)
"#;

fn fixture() -> DistrictDef {
    ron::from_str(FIXTURE).expect("Fixture muss parsen")
}

/// Repository-Content; jeder Befund ist damit einem Fixture zuzuordnen.
fn validator() -> ContentValidator {
    ContentValidator::load_dir(content_dir())
}

fn report_for(def: DistrictDef) -> ValidationReport {
    let mut v = validator();
    v.add_district(def);
    v.report()
}

fn portal(a: &str, b: &str) -> PortalDef {
    PortalDef {
        a: a.into(),
        b: b.into(),
        kind: PortalKind::Door { lockable: false },
        position: None,
    }
}

fn room_mut<'a>(def: &'a mut DistrictDef, id: &str) -> &'a mut city_content::RoomDef {
    def.buildings
        .iter_mut()
        .flat_map(|b| &mut b.units)
        .flat_map(|u| &mut u.rooms)
        .find(|r| r.id == id)
        .unwrap()
}

/// Genau diese Regel, mit Ort (ID) und lesbarer Meldung.
#[track_caller]
fn assert_only(report: &ValidationReport, rule: Rule, ids: &[&str]) {
    assert_eq!(
        report.rules(),
        BTreeSet::from([rule]),
        "erwartet nur {rule}:\n{report}"
    );
    let found: BTreeSet<&str> = report.findings.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(found, ids.iter().copied().collect(), "Orte:\n{report}");
    for f in &report.findings {
        assert_eq!(f.severity, Severity::Error, "{f}");
        assert!(!f.message.is_empty() && !f.scope.is_empty(), "{f}");
        let line = f.to_string();
        assert!(
            line.contains(&rule.to_string()) && line.contains(&f.id),
            "{line}"
        );
    }
}

#[test]
fn fixture_and_repository_content_are_clean() {
    let report = report_for(fixture());
    assert!(report.findings.is_empty(), "{report}");
}

#[test]
fn rule_numbers_follow_projektplan() {
    assert_eq!(Rule::Reachability.number(), Some(1));
    assert_eq!(Rule::Portals.number(), Some(2));
    assert_eq!(Rule::Units.number(), Some(3));
    assert_eq!(Rule::RequiredObjects.number(), Some(4));
    assert_eq!(Rule::Slots.number(), Some(5));
    assert_eq!(Rule::ObjectTypes.number(), Some(6));
    assert_eq!(Rule::References.number(), Some(7));
    assert_eq!(Rule::StaffRooms.number(), Some(8));
    assert_eq!(Rule::Duties.number(), Some(9));
    assert_eq!(Rule::Capacity.number(), Some(12));
    assert_eq!(Rule::Placement.number(), Some(10));
    assert_eq!(Rule::Placement.to_string(), "Regel 10");
    assert_eq!(Rule::Schema.number(), None);
    assert_eq!(Rule::Capacity.to_string(), "Regel 12");
}

/// Regel 1: Ein Keller ohne Tür ist von der Straße nicht erreichbar.
#[test]
fn rule_1_unreachable_room() {
    let mut def = fixture();
    let mut cellar = room_mut(&mut def, "fx_stairs_0").clone();
    cellar.id = "fx_cellar".into();
    cellar.kind = "cellar".into();
    cellar.floor = -1;
    def.buildings[0].units[0].rooms.push(cellar);
    let report = report_for(def);
    assert_only(&report, Rule::Reachability, &["fx_cellar"]);
    assert!(report.findings[0].message.contains("nicht erreichbar"));
}

/// Regel 2: Portal zu einem unbekannten Ort und Portal auf sich selbst.
#[test]
fn rule_2_broken_portals() {
    let mut def = fixture();
    def.portals.push(portal("fx_flat_bath", "fx_nowhere"));
    def.portals.push(portal("fx_street", "fx_street"));
    let report = report_for(def);
    assert_only(&report, Rule::Portals, &["fx_nowhere", "fx_street"]);
    assert_eq!(report.findings.len(), 2, "{report}");
}

/// Regel 2: Ein abgelehntes Portal zählt für die übrigen Regeln nicht. Eine
/// Treppe im selben Stockwerk ist kein zweiter Wohnungszugang (Regel 3), und
/// ein ungültiges Ladenportal ist kein Straßenzugang (Regel 4).
#[test]
fn rule_2_rejected_portals_have_no_effect_on_other_rules() {
    let mut def = fixture();
    def.portals.push(PortalDef {
        kind: PortalKind::Stairs,
        ..portal("fx_flat_bath", "fx_street")
    });
    let report = report_for(def);
    assert_only(&report, Rule::Portals, &["fx_flat_bath"]);
    assert!(report.findings[0].message.contains("Stockwerk"), "{report}");

    let mut def = fixture();
    for p in &mut def.portals {
        if p.a == "fx_bakery_shop" && p.b == "fx_street" {
            p.kind = PortalKind::Stairs;
        }
    }
    let report = report_for(def);
    assert_eq!(
        report.rules(),
        BTreeSet::from([Rule::Reachability, Rule::Portals, Rule::RequiredObjects]),
        "{report}"
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule == Rule::RequiredObjects && f.id == "fx_bakery"),
        "{report}"
    );
}

/// Regel 3: zweiter Zugang direkt von der Straße.
#[test]
fn rule_3_apartment_with_two_accesses() {
    let mut def = fixture();
    def.portals.push(portal("fx_flat_bath", "fx_street"));
    let report = report_for(def);
    assert_only(&report, Rule::Units, &["fx_flat"]);
    assert!(report.findings[0].message.contains("2 Zugänge"), "{report}");
}

/// Regel 3: Bad nur über das Treppenhaus erreichbar (nicht zusammenhängend)
/// und ein Zugang, der durch einen Laden führt.
#[test]
fn rule_3_detached_rooms_and_access_through_shop() {
    let mut def = fixture();
    def.portals
        .retain(|p| !(p.a == "fx_flat_living" && p.b == "fx_flat_bath"));
    def.portals.push(portal("fx_flat_bath", "fx_stairs_0"));
    let report = report_for(def);
    assert_only(&report, Rule::Units, &["fx_flat"]);
    let text = report.to_string();
    assert!(text.contains("hängen nicht zusammen"), "{text}");
    assert!(text.contains("2 Zugänge"), "{text}");

    let mut def = fixture();
    for p in &mut def.portals {
        if p.a == "fx_flat_living" && p.b == "fx_stairs_0" {
            p.b = "fx_bakery_shop".into();
        }
    }
    let report = report_for(def);
    assert_only(&report, Rule::Units, &["fx_flat"]);
    assert!(report.findings[0].message.contains("weder ins Treppenhaus"));
}

/// Regel 3 nach einer doppelten Raum-ID: Der Ort gehört der ersten Wohnung,
/// die zweite wird nur mit ihren eigenen Räumen geprüft. Es bleibt beim
/// Schema-Befund, ohne Folgebefunde aus den Portalen der ersten Wohnung.
#[test]
fn rule_3_duplicate_room_id_has_no_follow_ups() {
    let mut def = fixture();
    let mut flat = def.buildings[0].units[1].clone();
    flat.id = "fx_flat_2".into();
    flat.occupancy = None;
    flat.rooms[0].id = "fx_flat_2_living".into();
    flat.rooms[0].rect = city_content::GridRect::new(48, 0, 8, 8);
    for (i, obj) in flat
        .rooms
        .iter_mut()
        .flat_map(|r| &mut r.objects)
        .enumerate()
    {
        obj.id = format!("fx_flat_2_obj_{i}");
    }
    // `fx_flat_bath` bleibt: doppelte ID.
    def.buildings[0].units.push(flat);
    def.outdoor[0].rect.w = 64;
    def.portals.push(portal("fx_flat_2_living", "fx_street"));
    let report = report_for(def);
    assert_only(&report, Rule::Schema, &["fx_flat_bath"]);
    assert_eq!(report.findings.len(), 1, "{report}");
}

/// Festlegung 22: Treppenhäuser (Gemeinschaftseinheiten) dürfen mehrere
/// Zugänge haben.
#[test]
fn rule_3_does_not_apply_to_common_units() {
    let mut def = fixture();
    let mut yard = def.outdoor[0].clone();
    yard.id = "fx_yard".into();
    yard.kind = city_content::OutdoorZoneKind::Courtyard;
    yard.rect = city_content::GridRect::new(0, -8, 8, 8);
    def.outdoor.push(yard);
    def.portals.push(portal("fx_stairs_0", "fx_yard"));
    let report = report_for(def);
    assert!(report.findings.is_empty(), "{report}");
}

/// Regel 4: Wohnung ohne Toilette; Ladenfläche ohne öffentlichen Zugang von
/// der Straße (nur noch über die Backstube erreichbar).
#[test]
fn rule_4_missing_required_object_and_shop_access() {
    let mut def = fixture();
    room_mut(&mut def, "fx_flat_bath").objects.clear();
    let report = report_for(def);
    assert_only(&report, Rule::RequiredObjects, &["fx_flat"]);
    assert!(report.findings[0].message.contains("Toilette"), "{report}");

    let mut def = fixture();
    def.portals
        .retain(|p| !(p.a == "fx_bakery_shop" && p.b == "fx_street"));
    def.portals.push(portal("fx_bakehouse", "fx_street"));
    let report = report_for(def);
    assert_only(&report, Rule::RequiredObjects, &["fx_bakery"]);
    assert!(report.findings[0].message.contains("Ladenfläche"));
}

/// Regel 4 mit Raumklima (2.7): Eine Wohnung ohne Heizquelle ist ein Fehler.
#[test]
fn rule_4_missing_heating_is_an_error() {
    let mut def = fixture();
    room_mut(&mut def, "fx_flat_living")
        .objects
        .retain(|o| o.object_type != "radiator");
    let report = report_for(def);
    assert_only(&report, Rule::RequiredObjects, &["fx_flat"]);
    assert!(
        report.findings[0].message.contains("Heizquelle"),
        "{report}"
    );
    assert!(report.has_errors(), "{report}");
}

/// Pflicht-Tags mit Schweregrad `Warning` (für Mechaniken, die noch fehlen)
/// sind keine Fehler.
#[test]
fn rule_4_pending_tags_are_warnings() {
    let mut v = validator();
    for tag in &mut v
        .registry_mut()
        .validation
        .as_mut()
        .expect("validation.ron fehlt")
        .apartment_required_tags
    {
        if tag.tag == "heating" {
            tag.severity = Severity::Warning;
        }
    }
    let mut def = fixture();
    room_mut(&mut def, "fx_flat_living")
        .objects
        .retain(|o| o.object_type != "radiator");
    v.add_district(def);
    let report = v.report();
    assert!(!report.has_errors(), "{report}");
    let warned: BTreeSet<&str> = report.warnings().map(|f| f.id.as_str()).collect();
    assert_eq!(warned, BTreeSet::from(["fx_flat"]), "{report}");
    assert!(
        report
            .warnings()
            .all(|f| f.rule == Rule::RequiredObjects && f.message.contains("Heizquelle"))
    );
}

/// Regel 5: Pflichtaufgabe auf einem Kunden-Slot, Kunden-Interaktion auf
/// einem Personal-Slot, fehlender Slot und zwei Akteure auf einem Slot.
#[test]
fn rule_5_slots_and_bindings() {
    let mut v = validator();
    // Theke mit fester Liste: Pflicht, Übergabe und Kasse (beide Slots) und
    // eine Mahlzeit nur für Kundschaft (Issue #49: unabhängig vom Content;
    // ohne Kasse meldete Regel 9 die Pflicht `checkout.pay` des Bäckers).
    let reg = v.registry_mut();
    let mut meal = reg.interactions["counter.serve"].clone();
    meal.id = "test.meal".into();
    meal.tags = vec!["eat".into()];
    meal.actors[0].slot = "customer".into();
    reg.insert_interaction(meal).unwrap();
    let counter = reg.objects.get_mut("bakery_counter").unwrap();
    counter.interactions = vec![
        "counter.serve".into(),
        "counter.handover".into(),
        "checkout.pay".into(),
        "test.meal".into(),
    ];
    for slot in &mut counter.slots {
        slot.binding = match slot.binding {
            SlotBinding::Staff => SlotBinding::Customer,
            _ => SlotBinding::Staff,
        };
    }
    let report = v.report();
    assert_only(&report, Rule::Slots, &["bakery_counter", "checkout.pay"]);
    assert_eq!(report.findings.len(), 3, "{report}");
    let text = report.to_string();
    assert!(text.contains("Pflichtaufgabe nur auf Kunden-Slots: Interaktion `counter.serve`"));
    assert!(text.contains("nur auf Personal-Slots: Interaktion `test.meal`"));
    // Mit getauschten Slots zahlte das Personal (Issue #49).
    assert!(text.contains("zahlender Akteur (Slot `customer`) steht an `bakery_counter`"));

    let mut v = validator();
    let reg = v.registry_mut();
    reg.objects
        .get_mut("tv")
        .unwrap()
        .interactions
        .push("sofa.relax".into());
    let actors = &mut reg.interactions.get_mut("tv.watch").unwrap().actors;
    actors.push(actors[0].clone());
    let report = v.report();
    assert_only(&report, Rule::Slots, &["tv", "tv.watch"]);
    assert!(
        report.to_string().contains("fehlender Slot `sit`"),
        "{report}"
    );
}

/// Regel 5: Personal und Kunde gemeinsam an der Theke (Mehrpersonen-
/// Interaktion wie die Kasse aus 2.2) passt zur Bindung, als Pflichtaufgabe
/// und als Kunden-Interaktion.
#[test]
fn rule_5_staff_and_customer_together_are_fine() {
    for tags in [vec!["counter.serve"], vec!["eat"]] {
        let mut v = validator();
        let reg = v.registry_mut();
        let mut checkout = reg.interactions["counter.serve"].clone();
        checkout.id = "counter.checkout".into();
        checkout.tags = tags.iter().map(|t| (*t).into()).collect();
        checkout.actors = vec![
            city_content::Actor {
                slot: "staff".into(),
                or_slots: Vec::new(),
                animation: String::new(),
            },
            city_content::Actor {
                slot: "customer".into(),
                or_slots: Vec::new(),
                animation: String::new(),
            },
        ];
        reg.insert_interaction(checkout).unwrap();
        reg.objects
            .get_mut("bakery_counter")
            .unwrap()
            .interactions
            .push("counter.checkout".into());
        let report = v.report();
        assert!(report.findings.is_empty(), "{tags:?}:\n{report}");
    }
}

/// Regel 6: Objekttyp der Möblierung existiert nicht.
#[test]
fn rule_6_unknown_object_type() {
    let mut def = fixture();
    room_mut(&mut def, "fx_flat_living")
        .objects
        .push(PlacedObjectDef {
            id: "fx_ghost".into(),
            object_type: "ghost_object".into(),
            condition: None,
            broken: None,
            pose: None,
        });
    let report = report_for(def);
    assert_only(&report, Rule::ObjectTypes, &["fx_ghost"]);
    assert!(report.findings[0].message.contains("ghost_object"));
}

/// Ein Außenbereich (Issue #79) steht für die ganze Zone: nur draußen, nur mit
/// Zugang `Public`, nur einmal.
#[test]
fn outdoor_area_needs_a_public_zone_of_its_own() {
    let area = |id: &str| PlacedObjectDef {
        id: id.into(),
        object_type: "outdoor_area".into(),
        condition: None,
        broken: None,
        pose: None,
    };
    let mut def = fixture();
    def.outdoor[0].objects.push(area("fx_area"));
    assert!(report_for(def.clone()).findings.is_empty());

    let mut twice = def.clone();
    twice.outdoor[0].objects.push(area("fx_area_2"));
    let report = report_for(twice);
    assert_only(&report, Rule::Schema, &["fx_area_2"]);
    let message = &report.findings[0].message;
    assert_eq!(message, "`fx_street` hat schon den Außenbereich `fx_area`");

    let mut inside = def.clone();
    room_mut(&mut inside, "fx_bakery_shop")
        .objects
        .push(area("fx_in"));
    let report = report_for(inside);
    assert_only(&report, Rule::Schema, &["fx_in"]);
    assert!(report.findings[0].message.contains("`fx_bakery_shop`"));

    // Ein Hof nur für die Bewohner, neben der Straße.
    let mut yard = def.outdoor[0].clone();
    yard.id = "fx_yard".into();
    yard.rect.y += 8;
    yard.access = AccessRule::HouseholdOnly;
    yard.objects = vec![area("fx_yard_area")];
    def.outdoor.push(yard);
    def.portals.push(portal("fx_street", "fx_yard"));
    let report = report_for(def);
    let found = report.findings.iter().find(|f| f.id == "fx_yard_area");
    assert!(found.unwrap().message.contains("`fx_yard`"), "{report}");
}

/// Regel 7: unbekanntes Bedürfnis in Effekt und `advertises`, unbekannte
/// Rolle im Haushalt, Pflicht-Tag ohne Interaktion, unbekanntes Personalrecht.
#[test]
fn rule_7_unknown_references() {
    let mut def = fixture();
    def.buildings[0].units[1].occupancy = Some(city_content::Occupancy::Household {
        members: vec!["astronaut".into()],
    });
    let mut v = validator();
    v.add_district(def);
    let reg = v.registry_mut();
    let sleep = reg.interactions.get_mut("bed.sleep").unwrap();
    sleep
        .effects
        .push(city_core::rules::Effect::ChangeNeed("appetite".into(), 5));
    sleep.advertises.insert("glamour".into(), 10);
    // Rentner: ohne Arbeitsort, damit Regel 9 nicht mitspricht.
    let retiree = reg.roles.get_mut("retiree").unwrap();
    retiree.duty_tags.push("juggle".into());
    retiree.staff_access.push("fx_moon".into());
    let report = v.report();
    assert_only(
        &report,
        Rule::References,
        &["fx_flat", "bed.sleep", "retiree"],
    );
    let text = report.to_string();
    for needle in ["astronaut", "appetite", "glamour", "juggle", "fx_moon"] {
        assert!(text.contains(needle), "`{needle}` fehlt:\n{text}");
    }
}

/// Regel 7 für Status-Effekte (Issue #57): unbekannte Bedürfnisse und Tags im
/// Effekt, unbekannte Effekte in Bedingung und Effekt einer Interaktion.
#[test]
fn rule_7_unknown_status_references() {
    let mut v = validator();
    let reg = v.registry_mut();
    let mut effect = reg.status_effects["exhaustion"].clone();
    effect.id = "test.effect".into();
    effect.trigger = StatusTrigger::LowNeed {
        need: "glamour".into(),
        below: 15.0,
        hours: 4.0,
    };
    effect.need_decay.insert("appetite".into(), 1.5);
    effect.utility_by_tag.insert("juggle".into(), 2.0);
    reg.insert_status_effect(effect).unwrap();
    let sleep = reg.interactions.get_mut("bed.sleep").unwrap();
    // Bekannte Effekte sind kein Befund.
    for status in ["exhaustion", "hangover"] {
        sleep.conditions.push(Condition::HasStatus(status.into()));
        sleep.effects.push(Effect::SetStatus {
            status: status.into(),
            intensity: 0.5,
        });
    }
    let report = v.report();
    assert_only(&report, Rule::References, &["bed.sleep", "test.effect"]);
    assert_eq!(report.findings.len(), 5, "{report}");
    let text = report.to_string();
    for needle in [
        "`glamour` im Auslöser",
        "`appetite` in `need_decay`",
        "`juggle` in `utility_by_tag`",
        "`hangover` in HasStatus",
        "`hangover` in SetStatus",
    ] {
        assert!(text.contains(needle), "`{needle}` fehlt:\n{text}");
    }
}

/// Regel 7, `workplace_kind`: Jede Art eines Orts im Layout ist erlaubt, auch
/// die einer Außenzone (so wählt die Simulation den Arbeitsort); eine
/// unbekannte Art ist ein Befund.
#[test]
fn rule_7_workplace_kind() {
    let mut v = validator();
    v.add_district(fixture());
    v.registry_mut()
        .roles
        .get_mut("retiree")
        .unwrap()
        .workplace_kind = Some("street".into());
    let report = v.report();
    assert!(report.findings.is_empty(), "{report}");

    v.registry_mut()
        .roles
        .get_mut("retiree")
        .unwrap()
        .workplace_kind = Some("moon_base".into());
    let report = v.report();
    assert_only(&report, Rule::References, &["retiree"]);
    assert!(report.findings[0].message.contains("moon_base"), "{report}");
}

/// Regel 8: Personalraum der Bäckerei mit Tür ins fremde Treppenhaus.
#[test]
fn rule_8_staff_room_reachable_through_other_unit() {
    let mut def = fixture();
    let mut back = room_mut(&mut def, "fx_bakehouse").clone();
    back.id = "fx_back_room".into();
    back.kind = "storage".into();
    back.rect = city_content::GridRect::new(40, 0, 8, 8);
    back.objects.clear();
    def.buildings[1].units[0].rooms.push(back);
    def.portals.push(portal("fx_back_room", "fx_stairs_0"));
    let report = report_for(def);
    assert_only(&report, Rule::StaffRooms, &["fx_back_room"]);
    assert!(report.findings[0].message.contains("fx_common"));
}

/// Regel 9: Bäckerei ohne Ofen – die Pflichtaufgabe `oven.bake` der Bäcker
/// hat kein Objekt.
#[test]
fn rule_9_business_without_duty_object() {
    let mut def = fixture();
    room_mut(&mut def, "fx_bakehouse").objects.clear();
    let report = report_for(def);
    assert_only(&report, Rule::Duties, &["fx_bakery"]);
    assert!(report.findings[0].message.contains("oven.bake"));
}

/// Regel 9, Betriebe (Issue #51): Ist die Einheit mit Betriebsverweis für
/// keine Rolle aus `staff_roles` Arbeitsort, warnt der Validator.
#[test]
fn rule_9_business_without_staff_is_a_warning() {
    let report = |roles: &[&str]| {
        let mut def = fixture();
        room_mut(&mut def, "fx_bakery_shop").opening_hours = Some(city_content::OpeningHours {
            days: vec![],
            open_minute: 420,
            close_minute: 780,
        });
        def.buildings[1].units[0].business = Some("probe".into());
        // Der Ofen backt Brot und Frühstück (`oven.bake`, Issue #51): Der
        // Probe-Betrieb führt beides als eigene Ware und hat eine Auslage.
        room_mut(&mut def, "fx_bakery_shop")
            .objects
            .push(PlacedObjectDef {
                id: "fx_display".into(),
                object_type: "bakery_display".into(),
                condition: None,
                broken: None,
                pose: None,
            });
        let mut v = validator();
        let produced = |good: &str| city_content::OfferDef {
            good: good.into(),
            target: 10,
            supply: city_content::Supply::Produced,
        };
        v.registry_mut()
            .insert_business(city_content::BusinessDef {
                id: "probe".into(),
                name: "Probe".into(),
                staff_roles: roles.iter().map(|r| (*r).to_owned()).collect(),
                assortment: vec![produced("bread"), produced("breakfast")],
                openings: Vec::new(),
            })
            .unwrap();
        v.add_district(def);
        v.report()
    };
    let found = report(&["shopkeeper"]);
    assert_eq!(found.findings.len(), 1, "{found}");
    let f = &found.findings[0];
    assert_eq!((f.rule, f.severity), (Rule::Duties, Severity::Warning));
    assert_eq!(f.id, "fx_bakery");
    assert_eq!(
        f.message,
        "Betrieb `probe` hat kein Personal: immer geschlossen"
    );
    let found = report(&["baker"]);
    assert!(found.findings.is_empty(), "{found}");
}

/// Regel 12: 20 Personen in einem Bad mit 8 m².
#[test]
fn rule_12_capacity_exceeds_area() {
    let mut def = fixture();
    room_mut(&mut def, "fx_flat_bath").capacity = 20;
    let report = report_for(def);
    assert_only(&report, Rule::Capacity, &["fx_flat_bath"]);
    assert!(report.findings[0].message.contains("8.0 m²"), "{report}");
}

/// Schema der neuen Listen: Objekt-Tags und Sonderschlüssel ohne leere oder
/// doppelte Einträge.
#[test]
fn empty_and_duplicate_tags_and_advertise_keys() {
    let mut v = validator();
    let reg = v.registry_mut();
    let tags = &mut reg.objects.get_mut("toilet").unwrap().tags;
    tags.push(String::new());
    tags.push("toilet".into());
    let keys = &mut reg.validation.as_mut().unwrap().advertise_keys;
    keys.push(String::new());
    keys.push("duty".into());
    let report = v.report();
    assert_only(&report, Rule::Schema, &["toilet", "advertise_keys", "duty"]);
    assert_eq!(report.findings.len(), 4, "{report}");
}

/// Mehrere Verstöße in einer Datei werden alle gemeldet, auch solche, bei
/// denen `DistrictLayout::compile` heute abbricht, und auch mehrere zur
/// selben Regel.
#[test]
fn reports_all_violations_not_only_the_first() {
    let mut def = fixture();
    def.portals.push(portal("fx_flat_bath", "fx_nowhere")); // Regel 2
    def.portals.push(portal("fx_flat_bath", "fx_street")); // Regel 3
    room_mut(&mut def, "fx_flat_bath").objects.clear(); // Regel 4
    room_mut(&mut def, "fx_flat_bath").capacity = 20; // Regel 12
    room_mut(&mut def, "fx_bakery_shop").capacity = 50; // Regel 12
    for (id, floor) in [("fx_cellar_1", -1), ("fx_attic", 1)] {
        let mut room = room_mut(&mut def, "fx_stairs_0").clone();
        room.id = id.into();
        room.floor = floor;
        def.buildings[0].units[0].rooms.push(room); // Regel 1, zweimal
    }
    assert!(city_content::DistrictLayout::compile(&def).is_err());

    let report = report_for(def);
    assert_eq!(
        report.rules(),
        BTreeSet::from([
            Rule::Reachability,
            Rule::Portals,
            Rule::Units,
            Rule::RequiredObjects,
            Rule::Capacity,
        ]),
        "{report}"
    );
    let ids = |rule: Rule| -> BTreeSet<&str> {
        report
            .findings
            .iter()
            .filter(|f| f.rule == rule)
            .map(|f| f.id.as_str())
            .collect()
    };
    assert_eq!(
        ids(Rule::Reachability),
        BTreeSet::from(["fx_cellar_1", "fx_attic"])
    );
    assert_eq!(
        ids(Rule::Capacity),
        BTreeSet::from(["fx_flat_bath", "fx_bakery_shop"])
    );
    assert_eq!(report.errors().count(), 7, "{report}");
}

/// Abnahme: `content/` mit `districts/mini.ron` ist fehlerfrei und ohne
/// Warnung; seit 2.7 (#53) hat jede Wohnung ihre Heizquelle.
#[test]
fn shipped_content_has_no_errors() {
    let report = validate_dir(content_dir());
    assert!(!report.has_errors(), "{report}");
    assert_eq!(report.warnings().count(), 0, "{report}");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Abnahme: Ein neuer Pflicht-Tag nur in `validation.ron` macht jede Wohnung
/// ohne passendes Objekt ungültig, ohne Code-Änderung; ein Objekttyp mit dem
/// Tag in `objects.ron` behebt es für die Wohnungen, die ihn haben.
#[test]
fn new_required_tag_in_ron_invalidates_apartments() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("validator_new_required_tag");
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&content_dir(), &dir);
    let path = dir.join("validation.ron");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replacen(
        "apartment_required_tags: [",
        "apartment_required_tags: [\n        RequiredTag(tag: \"fridge\", name: \"Kühlschrank\"),",
        1,
    );
    std::fs::write(&path, text).unwrap();

    let report = validate_dir(&dir);
    let flagged: BTreeSet<&str> = report
        .errors()
        .filter(|f| f.rule == Rule::RequiredObjects && f.message.contains("`fridge`"))
        .map(|f| f.id.as_str())
        .collect();
    assert_eq!(
        flagged.len(),
        15,
        "jede Wohnung ohne Kühlschrank:\n{report}"
    );
    assert_eq!(report.errors().count(), 15, "{report}");

    // Der Herd trägt den Tag: Alle Wohnungen haben einen Herd.
    let objects = dir.join("objects.ron");
    let text = std::fs::read_to_string(&objects).unwrap();
    let text = text.replacen("tags: [\"cooking\"]", "tags: [\"cooking\", \"fridge\"]", 1);
    std::fs::write(&objects, text).unwrap();
    let report = validate_dir(&dir);
    assert!(!report.has_errors(), "{report}");
}

/// Ladefehler (RON-Syntax) werden Befunde; die übrigen Dateien werden
/// trotzdem geprüft.
#[test]
fn load_errors_are_findings_and_validation_continues() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("validator_load_error");
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&content_dir(), &dir);
    std::fs::write(dir.join("names.ron"), "NameLists(kaputt").unwrap();
    std::fs::write(dir.join("districts/zz_broken.ron"), FIXTURE.replace(
        "PortalDef(a: \"fx_flat_living\", b: \"fx_flat_bath\", kind: Door(lockable: false)),",
        "PortalDef(a: \"fx_flat_living\", b: \"fx_flat_bath\", kind: Door(lockable: false)),\n        PortalDef(a: \"fx_flat_bath\", b: \"fx_street\", kind: Door(lockable: false)),",
    ))
    .unwrap();
    let report = validate_dir(&dir);
    let load: Vec<&Finding> = report.errors().filter(|f| f.rule == Rule::Load).collect();
    assert_eq!(load.len(), 1, "{report}");
    assert_eq!(load[0].scope, "names.ron");
    assert!(
        report
            .errors()
            .any(|f| f.rule == Rule::Units && f.id == "fx_flat"),
        "{report}"
    );
}

/// Task-Schicht (Notiz 0021): Fehlerhafte Tasks sind Befunde nach Regel 7 im
/// Bereich `tasks.ron`, je Task einer, und brechen den Validator nicht nach
/// dem ersten ab.
#[test]
fn broken_tasks_are_collected_per_task() {
    let mut v = validator();
    v.registry_mut()
        .load_tasks_str(
            r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.unknown_interaction",
            name: "Unbekannte Interaktion",
            bind_at_start: { "home": Home },
            steps: [ Interact(id: "nowhere.dance", at: "$home") ],
            max_duration: Minutes(30),
        ),
        Task(
            id: "test.wait_without_object",
            name: "Warten ohne Objekt-Binding",
            bind_at_start: { "home": Home },
            steps: [ Wait(until: ObjectFlag("$home", "broken", false), timeout: Minutes(5)) ],
            max_duration: Minutes(30),
        ),
    ],
)
"#,
        )
        .unwrap();
    let report = v.report();
    assert_only(
        &report,
        Rule::References,
        &["test.unknown_interaction", "test.wait_without_object"],
    );
    assert!(report.findings.iter().all(|f| f.scope == "tasks.ron"));
    assert!(report.to_string().contains("nowhere.dance"), "{report}");
}

/// Issue #54, Ladeprüfung 2.8 Regel 1: Verschleißprofil endlich, nicht
/// negativ, Schwelle höchstens 100, `failure_scale` bei Schwelle ganzzahlig
/// und mindestens 1. Profil 0 mit beliebigem `failure_scale` ist erlaubt.
#[test]
fn wear_profile_is_checked() {
    let mut v = validator();
    let reg = v.registry_mut();
    reg.objects.get_mut("faucet").unwrap().wear.per_use = -0.1;
    reg.objects.get_mut("stove").unwrap().wear.per_day = f32::NAN;
    reg.objects.get_mut("bed").unwrap().wear.failure_below = 101;
    reg.objects.get_mut("radiator").unwrap().wear.failure_scale = 400.5;
    // Ohne Schwelle zählt `failure_scale` nicht (wie `food_bank_counter`).
    reg.objects.get_mut("toilet").unwrap().wear.failure_scale = 0.0;
    let report = v.report();
    assert_only(
        &report,
        Rule::Schema,
        &["bed", "faucet", "radiator", "stove"],
    );
    let text = report.to_string();
    assert!(text.contains("`per_use` -0.1 ist negativ"), "{report}");
    assert!(text.contains("`per_day` NaN"), "{report}");
    assert!(
        text.contains("`failure_below` 101 liegt über 100"),
        "{report}"
    );
    assert!(
        text.contains("`failure_scale` 400.5 muss bei einer Ausfallschwelle ganzzahlig"),
        "{report}"
    );

    let mut v = validator();
    v.registry_mut()
        .objects
        .get_mut("faucet")
        .unwrap()
        .wear
        .failure_scale = 0.0;
    assert_only(&v.report(), Rule::Schema, &["faucet"]);
}

/// Issue #54, Ladeprüfung 2.8 Regel 5: Startzustand 0–100; `broken` nur bei
/// Typen mit Zustandsfeld `broken`; ab Start kaputt nur, was der Betrieb
/// reparieren kann (Eintrag in `maintenance.repairs`).
#[test]
fn placed_object_start_state_is_checked() {
    let mut def = fixture();
    let living = room_mut(&mut def, "fx_flat_living");
    for obj in &mut living.objects {
        match obj.id.as_str() {
            "fx_faucet" => obj.condition = Some(101),
            "fx_stove" => {
                obj.condition = Some(0);
                obj.broken = Some(true);
            }
            _ => {}
        }
    }
    // Der Stehtisch führt kein `broken`.
    living.objects.push(PlacedObjectDef {
        id: "fx_table".into(),
        object_type: "standing_table".into(),
        condition: Some(100),
        broken: Some(false),
        pose: None,
    });
    // Die Toilette führt `broken`, hat aber keine Reparatur; heil ist sie
    // erlaubt.
    living.objects.push(PlacedObjectDef {
        id: "fx_toilet_broken".into(),
        object_type: "toilet".into(),
        condition: None,
        broken: Some(true),
        pose: None,
    });
    living.objects.push(PlacedObjectDef {
        id: "fx_toilet_whole".into(),
        object_type: "toilet".into(),
        condition: None,
        broken: Some(false),
        pose: None,
    });
    let report = report_for(def);
    assert_only(
        &report,
        Rule::Schema,
        &["fx_faucet", "fx_table", "fx_toilet_broken"],
    );
    let text = report.to_string();
    assert!(
        text.contains("`toilet` hat keinen Eintrag in `maintenance.repairs`"),
        "{report}"
    );
    assert!(
        text.contains("Startzustand `condition` 101 liegt nicht in 0–100"),
        "{report}"
    );
    assert!(
        text.contains("Objekttyp `standing_table` führt kein Zustandsfeld `broken"),
        "{report}"
    );
}

/// Issue #54, Ladeprüfung 2.8 Regel 2: Ein ausfallfähiger Typ führt
/// `broken`, hat eine Reparatur (Tag `repair`) und einen Eintrag in
/// `maintenance.repairs`, dessen Ersatzteil eine Ware ist. Ein Typ ohne
/// Ausfallschwelle braucht nichts davon.
#[test]
fn failing_type_needs_repair_and_part() {
    let mut v = validator();
    let reg = v.registry_mut();
    // Hahn ohne Reparatur, Herd ohne Eintrag, Bett ohne `broken`.
    reg.objects
        .get_mut("faucet")
        .unwrap()
        .interactions
        .retain(|i| i != "repair.faucet");
    reg.balance.maintenance.repairs.remove("stove");
    reg.objects.get_mut("bed").unwrap().state.remove("broken");
    // Heizung mit unbekanntem Ersatzteil.
    reg.balance
        .maintenance
        .repairs
        .get_mut("radiator")
        .unwrap()
        .part = "unobtainium".into();
    let report = v.report();
    let ids: BTreeSet<&str> = report.findings.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(
        ids,
        BTreeSet::from(["bed", "faucet", "radiator", "stove"]),
        "{report}"
    );
    assert!(
        report
            .findings
            .iter()
            .all(|f| f.severity == Severity::Error)
    );
    let text = report.to_string();
    assert!(
        text.contains("keine Interaktion mit Tag `repair`"),
        "{report}"
    );
    assert!(
        text.contains("keinen Eintrag in `maintenance.repairs`"),
        "{report}"
    );
    assert!(text.contains("kein Zustandsfeld `broken"), "{report}");
    assert!(
        text.contains("Ersatzteil `unobtainium` ist keine Ware"),
        "{report}"
    );

    // Ohne Verschleiß (Toilette, Profil 0) fällt nichts aus, auch mit
    // Schwelle: keine Pflicht.
    let mut v = validator();
    let toilet = v.registry_mut().objects.get_mut("toilet").unwrap();
    toilet.state.remove("broken");
    toilet.wear.failure_below = 30;
    let report = v.report();
    assert!(report.findings.is_empty(), "{report}");
}

/// Ladeprüfung 2.8 Regel 3 (seit Notiz 0097): Ohne Gelegenheitsjob repariert der Spieler nur
/// mit eigenem Werkzeug.
#[test]
fn player_repairs_with_own_tools() {
    let mut v = validator();
    let stove = v.registry_mut().interactions.get_mut("repair.stove");
    let toolbox = city_core::rules::Condition::InventoryHasTag("toolbox".into());
    stove.unwrap().conditions.retain(|c| *c != toolbox);
    let report = v.report();
    assert_only(&report, Rule::Schema, &["repair.stove"]);
    assert!(
        report.to_string().contains("MayModify mit Spielermodus"),
        "{report}"
    );
}

/// Issue #54, Ladeprüfung 2.8 Regel 4: bekannte Politiken und eine bekannte
/// Rolle des Handwerksbetriebs. Ein Eigentümer, den kein Viertel kennt, ist
/// kein Fehler.
#[test]
fn maintenance_policies_and_role_are_known() {
    let mut v = validator();
    let m = &mut v.registry_mut().balance.maintenance;
    m.owners.insert("landlord_c".into(), "großzügig".into());
    m.owners.insert("nobody".into(), "normal".into());
    m.default_policy = "irgendwie".into();
    m.craft.role = "plumber".into();
    let report = v.report();
    assert_only(&report, Rule::References, &["landlord_c", "maintenance"]);
    let text = report.to_string();
    assert!(text.contains("unbekannte Politik `großzügig`"), "{report}");
    assert!(text.contains("unbekannte Politik `irgendwie`"), "{report}");
    assert!(text.contains("unbekannte Rolle `plumber`"), "{report}");
}

/// Issue #54, Ladeprüfung 2.8 Regel 8: Ausrüstung (Ersatzteil und Werkzeug)
/// trägt keinen Tag, den ein Einlagern oder Verzehren außerhalb einer
/// Reparatur nimmt. Der Verzehr in `repair.*` selbst ist erlaubt.
#[test]
fn equipment_goods_are_never_stored_or_eaten() {
    let mut v = validator();
    let reg = v.registry_mut();
    reg.goods
        .get_mut("spare_parts")
        .unwrap()
        .tags
        .push("food".into());
    reg.goods
        .get_mut("tools")
        .unwrap()
        .tags
        .push("ingredient".into());
    let report = v.report();
    assert_only(&report, Rule::Schema, &["spare_parts", "tools"]);
    assert!(report.findings.iter().all(|f| f.scope == "goods.ron"));
    assert!(
        report.to_string().contains("Ausrüstung des Handwerkers"),
        "{report}"
    );

    // Verzehr eines Werkzeug-Tags außerhalb einer Reparatur.
    let mut v = validator();
    v.registry_mut()
        .interactions
        .get_mut("faucet.drink")
        .unwrap()
        .effects
        .push(city_core::rules::Effect::ConsumeTag("toolbox".into()));
    let report = v.report();
    assert_only(&report, Rule::Schema, &["tools"]);
}

/// Issue #54, Reparaturweg (6.6): Nur eine Interaktion, die auch den
/// Zustand setzt (`SetCondition`), darf `broken` auf `false` setzen; sonst
/// bliebe der Defekt am heilen Objekt offen.
#[test]
fn unbreaking_needs_set_condition() {
    let mut v = validator();
    v.registry_mut()
        .interactions
        .get_mut("repair.faucet")
        .unwrap()
        .effects
        .retain(|e| !matches!(e, city_core::rules::Effect::SetCondition { .. }));
    let report = v.report();
    assert_only(&report, Rule::Schema, &["repair.faucet"]);
    assert!(
        report
            .to_string()
            .contains("setzt `broken` auf `false` ohne `SetCondition`"),
        "{report}"
    );
}

/// Issue #54, Ladeprüfung 2.8 Regel 7: `AssignedJob` bindet ein Objekt
/// (dort darf `Wait(ObjectFlag)` lesen), `Home` einen Ort.
#[test]
fn assigned_job_binds_an_object() {
    let mut v = validator();
    v.registry_mut()
        .load_tasks_str(
            r#"
TasksFile(
    tasks: [
        Task(
            id: "test.wait_for_job",
            name: "Auf den Auftrag warten",
            bind_at_start: { "job": AssignedJob },
            steps: [ Wait(until: ObjectFlag("$job", "broken", false), timeout: Minutes(5)) ],
            max_duration: Minutes(30),
        ),
        Task(
            id: "test.wait_at_home",
            name: "Warten an einem Ort",
            bind_at_start: { "job": Home },
            steps: [ Wait(until: ObjectFlag("$job", "broken", false), timeout: Minutes(5)) ],
            max_duration: Minutes(30),
        ),
    ],
)
"#,
        )
        .unwrap();
    let report = v.report();
    assert_only(&report, Rule::References, &["test.wait_at_home"]);
}

/// Regel 7 mit Issue #54: Eine Rolle ohne Inhaber braucht keinen Arbeitsort;
/// sobald ein Haushalt sie hat, schon. Seit der Werkstatt in `mini` (Entwurf
/// Commit 6a) hat der Handwerker einen Arbeitsort; geprüft wird deshalb eine
/// Kopie mit einer Arbeitsort-Art, die kein Viertel kennt.
#[test]
fn meeting_place_must_exist_where_the_role_is_held() {
    let mut v = validator();
    let mut role = v.registry_mut().roles["bottle_collector"].clone();
    role.id = "test.collector".into();
    role.workplace_place = Some("fx_moon".into());
    v.registry_mut().roles.insert(role.id.clone(), role);
    assert!(v.report().findings.is_empty(), "ohne Inhaber kein Befund");
    let mut def = fixture();
    for unit in def.buildings.iter_mut().flat_map(|b| &mut b.units) {
        if let Some(city_content::Occupancy::Household { members }) = &mut unit.occupancy {
            members.push("test.collector".into());
        }
    }
    v.add_district(def);
    let report = v.report();
    assert_only(&report, Rule::References, &["test.collector"]);
    let text = report.to_string();
    assert!(
        text.contains("Treffpunkt `fx_moon` ist kein Ort im Viertel `fx`"),
        "{text}"
    );
    let role = v.registry_mut().roles.get_mut("test.collector").unwrap();
    role.workplace_place = Some("fx_stairs_0".into());
    let report = v.report();
    assert!(report.findings.is_empty(), "{report}");
}

/// Ein Pflicht-Tag darf auch nur in `allowed_in` eines Tasks stehen (Issue #79).
#[test]
fn duty_tags_may_name_tasks() {
    let mut v = validator();
    let reg = v.registry_mut();
    let retiree = reg.roles.get_mut("retiree").unwrap();
    retiree.duty_tags.push("test.round".into());
    assert_only(&v.report(), Rule::References, &["retiree"]);
    let reg = v.registry_mut();
    let task = reg.tasks.get_mut("deposit.return_own").unwrap();
    task.allowed_in.push("test.round".into());
    let report = v.report();
    assert!(report.findings.is_empty(), "{report}");
}

#[test]
fn workplace_kind_only_for_held_roles() {
    let mut v = validator();
    assert!(v.report().findings.is_empty());
    let mut role = v.registry_mut().roles["craftsman"].clone();
    role.id = "test.craftsman".into();
    role.workplace_kind = Some("test_workshop".into());
    v.registry_mut().roles.insert(role.id.clone(), role);
    assert!(v.report().findings.is_empty(), "ohne Inhaber kein Befund");
    let mut def = fixture();
    for unit in def.buildings.iter_mut().flat_map(|b| &mut b.units) {
        if let Some(city_content::Occupancy::Household { members }) = &mut unit.occupancy {
            members.push("test.craftsman".into());
        }
    }
    v.add_district(def);
    let report = v.report();
    assert_only(&report, Rule::References, &["test.craftsman"]);
    assert!(report.to_string().contains("`test_workshop`"), "{report}");
}
