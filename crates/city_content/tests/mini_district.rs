//! Abnahme #5 (Umsetzungsplan 1.2): Mini-Viertel `content/districts/mini.ron`.

use city_content::{
    AccessContext, AccessPurpose, DistrictDef, DistrictLayout, GRID_CELL_METERS, GridRect,
    Occupancy, OutdoorZoneKind, PlaceCategory, PortalKind, Registry, UnitDef, UnitKind,
};
use city_core::{PlaceId, SimTime};
use city_nav::CostSearch;
use std::collections::BTreeMap;
use std::path::Path;

/// Wegzeit-Obergrenze im Viertel: 250 m entsprechen knapp 34 Spielminuten.
const MAX_TICKS: u64 = 34 * SimTime::TICKS_PER_MINUTE;

/// Ziele, die von jeder Wohnung aus erreichbar sein müssen.
const AMENITIES: [&str; 6] = [
    "bakery_shop",
    "kiosk_shop",
    "community_hall",
    "food_bank",
    "shelter_dorm",
    "tram_stop",
];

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

/// Rollen der Bewohner des Viertels.
fn held_roles(def: &DistrictDef) -> std::collections::BTreeSet<&str> {
    apartments(def)
        .into_iter()
        .filter_map(|(_, u)| match u.occupancy.as_ref() {
            Some(Occupancy::Household { members }) => Some(members),
            _ => None,
        })
        .flatten()
        .map(String::as_str)
        .collect()
}

fn apartments(def: &DistrictDef) -> Vec<(&str, &UnitDef)> {
    def.buildings
        .iter()
        .flat_map(|b| b.units.iter().map(move |u| (b.id.as_str(), u)))
        .filter(|(_, u)| u.kind == UnitKind::Apartment)
        .collect()
}

fn id(layout: &DistrictLayout, key: &str) -> PlaceId {
    layout
        .place_id(key)
        .unwrap_or_else(|| panic!("Ort `{key}` fehlt"))
}

fn household(unit: &str) -> AccessContext {
    AccessContext {
        household_units: [unit.to_owned()].into(),
        ..AccessContext::default()
    }
}

#[test]
fn mini_district_has_houses_shops_and_thirty_residents() {
    let reg = registry();
    let (def, _) = mini(&reg);
    let buildings: Vec<&str> = def.buildings.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(
        buildings,
        [
            "house_a",
            "house_b",
            "house_c",
            "bakery_house",
            "kiosk_house",
            "community_center"
        ]
    );

    let flats = apartments(def);
    let per_house = |house: &str| flats.iter().filter(|(b, _)| *b == house).count();
    assert_eq!(
        (
            per_house("house_a"),
            per_house("house_b"),
            per_house("house_c")
        ),
        (6, 6, 3)
    );

    let mut households = 0;
    let mut residents = 0;
    let mut player = Vec::new();
    let mut vacant = Vec::new();
    let mut roles: BTreeMap<&str, usize> = BTreeMap::new();
    for (house, unit) in &flats {
        match unit.occupancy.as_ref() {
            Some(Occupancy::Household { members }) => {
                households += 1;
                residents += members.len();
                for m in members {
                    *roles.entry(m.as_str()).or_default() += 1;
                }
            }
            Some(Occupancy::Player) => player.push((*house, unit.id.as_str())),
            Some(Occupancy::Vacant) => vacant.push((*house, unit.id.as_str())),
            None => panic!("Wohnung `{}` ohne Belegung", unit.id),
        }
    }
    assert_eq!((households, residents), (13, 30));
    assert_eq!(player, [("house_a", "a_flat_2")]);
    assert_eq!(vacant, [("house_c", "c_flat_3")]);
    // Betriebe brauchen Personal: zwei Bäcker, zwei Verkäufer.
    assert_eq!(roles["baker"], 2);
    assert_eq!(roles["shopkeeper"], 2);
    for role in roles.keys() {
        assert!(reg.roles.contains_key(*role), "Rolle `{role}` fehlt");
    }

    // Maklerbüro im Erdgeschoss von Haus B.
    let house_b = def.buildings.iter().find(|b| b.id == "house_b").unwrap();
    let agency = house_b
        .units
        .iter()
        .find(|u| u.id == "estate_agency")
        .unwrap();
    assert_eq!(agency.kind, UnitKind::Shop);
    assert!(agency.rooms.iter().all(|r| r.floor == 0));
}

/// Abnahme: Von jeder Wohnung (jedem ihrer Räume) sind Bäckerei, Kiosk,
/// Gemeindezentrum und Tram erreichbar, hin und zurück, in unter 34 Minuten.
/// Kein Weg führt durch einen Ort mit Öffnungszeiten (Notiz 0008).
///
/// Die Notunterkunft ist `HomelessOrLacking` (Notiz 0017, Issue #52):
/// Bewohner mit heiler Wohnung (`home_lacking` leer) kommen nicht hinein,
/// Personal (z. B. Sozialarbeit) schon. Ihre Lage prüft der Test deshalb mit
/// Personalrechten.
#[test]
fn every_flat_reaches_the_amenities_within_34_minutes() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let shelter = id(layout, "shelter_dorm");
    for (_, unit) in apartments(def) {
        let resident = household(&unit.id);
        assert!(
            !layout.can_enter(shelter, &resident),
            "Haushalt `{}` darf nicht in die Notunterkunft",
            unit.id
        );
        let mut staff = resident.clone();
        staff.staff_places.insert("shelter_dorm".into());
        for room in &unit.rooms {
            let home = id(layout, &room.id);
            for target in AMENITIES {
                let to = id(layout, target);
                let ctx = if to == shelter { &staff } else { &resident };
                for (a, b) in [(home, to), (to, home)] {
                    let route = layout.find_route(a, b, ctx).unwrap_or_else(|| {
                        panic!("kein Weg {} ↔ {target}", room.id);
                    });
                    assert!(
                        route.cost_ticks < MAX_TICKS,
                        "{} ↔ {target}: {} Ticks",
                        room.id,
                        route.cost_ticks
                    );
                    let inner = &route.places[1..route.places.len() - 1];
                    for p in inner {
                        let meta = layout.place_meta(*p).unwrap();
                        assert!(
                            meta.opening_hours.is_none(),
                            "Weg {} ↔ {target} führt durch `{}` mit Öffnungszeiten",
                            room.id,
                            meta.key
                        );
                    }
                }
            }
        }
    }
}

/// Issue #88: Die fortgesetzte Kostensuche (`DistrictLayout::route_cost`)
/// liefert für alle Ortspaare dieselben Kosten wie `find_route`, auch wo der
/// Zugang vom Ort abhängt, von dem aus betreten wird (Notunterkunft).
#[test]
fn route_cost_matches_find_route_for_all_pairs() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let (_, flat) = apartments(def)[0];
    let lacking = |tags: &[&str], purpose| AccessContext {
        home_lacking: tags.iter().map(|t| (*t).to_owned()).collect(),
        purpose,
        ..household(&flat.id)
    };
    let contexts = [
        AccessContext::default(),
        household(&flat.id),
        lacking(&["toilet"], AccessPurpose::Move),
        lacking(&["sleep_place"], AccessPurpose::Activity),
        AccessContext {
            staff_places: ["shelter_dorm".to_owned(), "bakery".to_owned()].into(),
            ..household(&flat.id)
        },
    ];
    let places: Vec<PlaceId> = layout.place_ids().values().copied().collect();
    for ctx in &contexts {
        for &from in &places {
            let mut search = CostSearch::new(from);
            for &to in places.iter().rev().chain(&places) {
                assert_eq!(
                    layout.route_cost(&mut search, to, ctx),
                    layout.find_route(from, to, ctx).map(|r| r.cost_ticks),
                    "{from:?} → {to:?}"
                );
            }
        }
    }
}

/// Die Außenwelt ist nur per Tram angebunden und von jeder Wohnung erreichbar,
/// auch die Werkstatt des Handwerkers (Issue #54, 15 Minuten wie die
/// Arbeitsplätze der Pendler).
#[test]
fn outside_world_is_reached_by_tram() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    for (_, unit) in apartments(def) {
        let ctx = AccessContext {
            staff_places: ["outside_work".to_owned()].into(),
            ..household(&unit.id)
        };
        let from = id(layout, &unit.rooms[0].id);
        for target in ["outside_work", "wholesale", "craft_shop"] {
            let route = layout.find_route(from, id(layout, target), &ctx);
            assert!(route.is_some(), "{} → {target}", unit.id);
        }
    }
    let stop = id(layout, "tram_stop");
    for target in ["outside_work", "wholesale", "craft_shop"] {
        let to = id(layout, target);
        let edges = layout.graph().neighbors(to);
        assert_eq!(edges.len(), 1, "{target}");
        assert_eq!(edges[0].to, stop);
    }
    let tram = |target: &str| {
        def.portals
            .iter()
            .find(|p| p.a == "tram_stop" && p.b == target)
            .map(|p| p.kind)
    };
    assert_eq!(tram("craft_shop"), tram("outside_work"));
}

/// Jede bewohnte Wohnung hat mindestens so viele Betten wie Bewohner und eine
/// Toilette; die leere Wohnung hat genau das Pflicht-Bett (Validator-Regel 4)
/// und keine Wohnmöbel.
#[test]
fn flats_are_furnished_for_their_households() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let mut by_place: BTreeMap<PlaceId, Vec<&str>> = BTreeMap::new();
    for obj in layout.placed_objects() {
        by_place
            .entry(obj.place)
            .or_default()
            .push(obj.object_type.as_str());
    }
    for (_, unit) in apartments(def) {
        let count = |ty: &str| {
            unit.rooms
                .iter()
                .flat_map(|r| by_place.get(&id(layout, &r.id)).into_iter().flatten())
                .filter(|t| **t == ty)
                .count()
        };
        let residents = match unit.occupancy.as_ref().unwrap() {
            Occupancy::Household { members } => members.len(),
            Occupancy::Player => 1,
            Occupancy::Vacant => 0,
        };
        let beds = count("bed") + count("bed_metal");
        assert!(beds >= residents, "{}: zu wenig Betten", unit.id);
        assert!(count("toilet") >= 1, "{}: keine Toilette", unit.id);
        if residents == 0 {
            assert_eq!(
                count("bed"),
                1,
                "{}: leere Wohnung ohne Pflicht-Bett",
                unit.id
            );
            assert_eq!(
                count("sofa") + count("tv") + count("crt_tv"),
                0,
                "{}: leere Wohnung möbliert",
                unit.id
            );
        }
    }
    // Arbeitsplätze in der Außenwelt für alle Pendler.
    let commuters = apartments(def)
        .iter()
        .filter_map(|(_, u)| match u.occupancy.as_ref() {
            Some(Occupancy::Household { members }) => Some(members),
            _ => None,
        })
        .flatten()
        .filter(|m| *m == "commuter")
        .count();
    let workplaces = layout
        .placed_objects()
        .iter()
        .filter(|o| o.object_type == "outside_workplace")
        .count();
    assert!(workplaces >= commuters, "{workplaces} < {commuters}");
}

/// Issue #189: Wer ohne Rolle schon in einem Personalraum steht (Handwerker
/// nach dem Auftrag), kommt durch die anderen Personalräume der Einheit hinaus.
/// Aus dem Laden und von draußen kommt er nicht hinein, und Neues beginnen darf
/// er dort nicht.
#[test]
fn staff_only_allows_move_out_from_inside() {
    let reg = registry();
    let (_, layout) = mini(&reg);
    let [staff_room, bakehouse, shop, storage, street] = [
        "bakery_staff_room",
        "bakehouse",
        "bakery_shop",
        "kiosk_storage",
        "main_street",
    ]
    .map(|key| id(layout, key));
    let stranger = |inside: PlaceId, purpose: AccessPurpose| AccessContext {
        inside: Some(inside),
        purpose,
        ..AccessContext::default()
    };
    let moving = |inside| stranger(inside, AccessPurpose::Move);

    // Hinaus, und in der Einheit in beide Richtungen.
    for from in [staff_room, bakehouse] {
        let out = layout.find_route(from, street, &moving(from));
        assert!(out.is_some(), "Weg hinaus");
    }
    assert!(layout.can_enter(bakehouse, &moving(staff_room)));
    assert!(layout.can_enter(staff_room, &moving(bakehouse)));
    // Hinein: aus keinem Nachbarort außerhalb der Personalräume und aus keinem
    // Personalraum eines anderen Betriebs.
    for edge in layout.graph().neighbors(bakehouse) {
        let allowed = edge.to == staff_room;
        assert_eq!(layout.can_enter(bakehouse, &moving(edge.to)), allowed);
    }
    for from in [shop, street, storage] {
        assert!(!layout.can_enter(staff_room, &moving(from)));
        assert!(layout.find_route(from, staff_room, &moving(from)).is_none());
    }
    assert!(!layout.can_enter(bakehouse, &AccessContext::default()));
    // Neues beginnen: verboten, auch im eigenen Raum.
    for (from, to) in [(staff_room, staff_room), (staff_room, bakehouse)] {
        assert!(!layout.can_enter(to, &stranger(from, AccessPurpose::Activity)));
    }
    // Eine Sperre geht vor.
    let mut locked = moving(staff_room);
    locked.locked_places.insert(bakehouse);
    assert!(!layout.can_enter(bakehouse, &locked));
}

/// Personal der Bäckerei und des Kiosks kommt in die Personalräume, andere
/// nicht. Arbeitsorte sind über den Raumtyp eindeutig auffindbar.
#[test]
fn staff_rooms_and_workplaces() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let held = held_roles(def);
    let outsider = AccessContext::default();
    for (staff, rooms) in [
        ("bakery", ["bakehouse", "bakery_staff_room"].as_slice()),
        ("kiosk", ["kiosk_storage"].as_slice()),
    ] {
        let ctx = AccessContext {
            staff_places: [staff.to_owned()].into(),
            ..AccessContext::default()
        };
        for room in rooms {
            let p = id(layout, room);
            assert!(layout.can_enter(p, &ctx), "{staff} → {room}");
            assert!(!layout.can_enter(p, &outsider), "Fremde → {room}");
        }
    }
    // Nur Rollen mit Inhabern in `mini`; seit Issue #54 (Commit 6a) gehört
    // der Handwerker in `a_flat_5` dazu, mit der Werkstatt `craft_shop`.
    assert!(held.contains("craftsman"));
    for role in reg.roles.values().filter(|r| held.contains(r.id.as_str())) {
        let Some(kind) = role.workplace_kind.as_deref() else {
            continue;
        };
        let places: Vec<&str> = layout
            .place_ids()
            .values()
            .filter_map(|&p| layout.place_meta(p))
            .filter(|m| m.kind == kind)
            .map(|m| m.key.as_str())
            .collect();
        assert_eq!(
            places.len(),
            1,
            "Arbeitsort `{kind}` von `{}`: {places:?}",
            role.id
        );
    }
}

fn rect_of(layout: &DistrictLayout, key: &str) -> GridRect {
    layout.place_meta(id(layout, key)).unwrap().rect.unwrap()
}

/// `(x0, y0, x1, y1)` in Metern.
fn bounds(r: GridRect) -> (f64, f64, f64, f64) {
    let m = |v: i32| f64::from(v) * GRID_CELL_METERS;
    (
        m(r.x),
        m(r.y),
        m(r.x) + f64::from(r.w) * GRID_CELL_METERS,
        m(r.y) + f64::from(r.h) * GRID_CELL_METERS,
    )
}

fn inside(r: GridRect, (x, y): (f64, f64)) -> bool {
    let (x0, y0, x1, y1) = bounds(r);
    (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
}

fn on_edge(r: GridRect, (x, y): (f64, f64)) -> bool {
    let (x0, y0, x1, y1) = bounds(r);
    inside(r, (x, y)) && (x == x0 || x == x1 || y == y0 || y == y1)
}

/// Türen, Durchgänge und Gehweg-Übergänge liegen auf der gemeinsamen Kante
/// beider Orte, Treppen innerhalb beider Grundrisse. (Die Validierung prüft
/// das nicht; eine falsche Position verfälscht nur die Wegkosten.)
#[test]
fn portals_lie_on_shared_edges() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let mut seen = std::collections::BTreeSet::new();
    for portal in &def.portals {
        let mut pair = [portal.a.as_str(), portal.b.as_str()];
        pair.sort_unstable();
        let pos = portal.position.map(|(x, y)| (x.to_bits(), y.to_bits()));
        assert!(seen.insert((pair, pos)), "Portal doppelt: {portal:?}");
        let Some((px, py)) = portal.position else {
            assert!(matches!(portal.kind, PortalKind::Tram { .. }), "{portal:?}");
            continue;
        };
        let p = (f64::from(px), f64::from(py));
        let (a, b) = (rect_of(layout, &portal.a), rect_of(layout, &portal.b));
        let ok = match portal.kind {
            PortalKind::Stairs => inside(a, p) && inside(b, p),
            _ => on_edge(a, p) && on_edge(b, p),
        };
        assert!(ok, "Portal {} ↔ {} bei {p:?}", portal.a, portal.b);
    }
}

/// Jede Rolle mit Arbeitsort findet genug Pflicht-Slots für alle Bewohner
/// dieser Rolle gleichzeitig. Beginnt eine Schicht vor Ladenöffnung oder an
/// einem Ruhetag, zählen nur Slots in Räumen ohne Öffnungszeiten (Backstube).
#[test]
fn workplaces_have_a_duty_slot_for_every_worker() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let mut workers: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, unit) in apartments(def) {
        if let Some(Occupancy::Household { members }) = &unit.occupancy {
            for m in members {
                *workers.entry(m.as_str()).or_default() += 1;
            }
        }
    }
    // Rollen ohne Inhaber in `mini` (Handwerker bis 2.8b, Issue #54) haben
    // keinen Arbeitsort.
    for role in reg
        .roles
        .values()
        .filter(|r| workers.contains_key(r.id.as_str()))
    {
        let Some(kind) = role.workplace_kind.as_deref() else {
            continue;
        };
        let count = workers.get(role.id.as_str()).copied().unwrap_or(0);
        let workplace = layout
            .place_ids()
            .values()
            .filter_map(|&p| layout.place_meta(p))
            .find(|m| m.kind == kind)
            .unwrap();
        let outside_hours = workplace.opening_hours.as_ref().is_some_and(|h| {
            role.shifts.iter().any(|s| {
                s.start_minute < h.open_minute || s.days.iter().any(|d| !h.days.contains(d))
            })
        });
        let mut slots = 0;
        for obj in layout.placed_objects() {
            let meta = layout.place_meta(obj.place).unwrap();
            let same_unit = match &workplace.unit_id {
                Some(u) => meta.unit_id.as_ref() == Some(u),
                None => meta.key == workplace.key,
            };
            if !same_unit || (outside_hours && meta.opening_hours.is_some()) {
                continue;
            }
            let ty = &reg.objects[&obj.object_type];
            let mut duty_slots = std::collections::BTreeSet::new();
            for id in &ty.interactions {
                let interaction = &reg.interactions[id];
                if interaction.tags.iter().any(|t| role.duty_tags.contains(t)) {
                    duty_slots.extend(interaction.actors.iter().map(|a| a.slot.as_str()));
                }
            }
            slots += duty_slots.len();
        }
        assert!(
            slots >= count,
            "{}: {count} Bewohner, aber nur {slots} Pflicht-Slots",
            role.id
        );
    }
}

/// Issue #51, Entwurf 2.5 (I7, O2): Die Laufkundschaft trägt jeden Betrieb
/// in `mini` ohne die Marge der Bewohner. Je Woche gilt:
/// Öffnungstage × Tageszufluss − Wochenlohn des Personals − Öffnungstage ×
/// Einkaufswert des pauschalen Abgangs ≥ 0. Personal sind die Bewohner mit
/// einer Rolle aus `staff_roles`, deren Arbeitsort in der Einheit liegt, dazu
/// die offenen Stellen für den Spieler (Issue #168).
#[test]
fn walk_in_covers_wages_and_goods() {
    let reg = registry();
    let (def, _) = mini(&reg);
    let members: Vec<&str> = def
        .buildings
        .iter()
        .flat_map(|b| &b.units)
        .filter_map(|u| match &u.occupancy {
            Some(Occupancy::Household { members }) => Some(members),
            _ => None,
        })
        .flatten()
        .map(String::as_str)
        .collect();
    let mut checked = 0;
    for unit in def.buildings.iter().flat_map(|b| &b.units) {
        let Some(business) = unit.business.as_deref().map(|id| &reg.businesses[id]) else {
            continue;
        };
        let walk_in = &reg.balance.businesses.walk_in[&business.id];
        let mut days = Vec::new();
        for hours in unit.rooms.iter().filter_map(|r| r.opening_hours.as_ref()) {
            for day in &hours.days {
                if !days.contains(day) {
                    days.push(*day);
                }
            }
        }
        let open_days = i64::try_from(days.len()).unwrap();
        assert!(open_days > 0, "{}", unit.id);
        let wages: i64 = members
            .iter()
            .map(|m| &reg.roles[*m])
            .filter(|r| business.staff_roles.contains(&r.id))
            .filter(|r| {
                r.workplace_kind
                    .as_deref()
                    .is_some_and(|k| unit.rooms.iter().any(|room| room.kind == k))
            })
            .map(|r| r.weekly_income().cents())
            .sum();
        // Offene Stellen muss er sich leisten können, auch wenn sie heute niemand hat.
        let openings = business.openings.iter();
        let openings: i64 = openings
            .map(|o| reg.roles[&o.role].weekly_income().cents())
            .sum();
        assert!(wages > 0, "{}: kein Personal", unit.id);
        let goods: i64 = walk_in
            .units
            .iter()
            .map(|(good, &n)| reg.goods[good].purchase_price.cents() * i64::from(n))
            .sum();
        let saldo =
            open_days * i64::from(walk_in.daily_cents) - wages - openings - open_days * goods;
        assert!(
            saldo >= 0,
            "{}: Wochensaldo ohne Marge {saldo} Cent (Lohn {wages}, offene Stellen {openings}, Ware {goods} je Tag)",
            unit.id
        );
        checked += 1;
    }
    assert_eq!(checked, 3, "Bäckerei, Kiosk und Kneipe");
}

/// Kriterium 5 (Issue #52, Entwurf 7.2) statisch: In jeder NPC-Wohnung von
/// `mini` gibt es mindestens so viele Betten wie Mitglieder, eine Toilette und
/// eine Dusche. Ohne kaputtes Objekt (#54) erfüllt also jede Wohnung die
/// Bedürfnisse der Notunterkunft, und kein Haushalt kommt hinein.
#[test]
fn mini_households_have_beds_and_bath() {
    let reg = registry();
    let (def, _) = mini(&reg);
    let mut households = 0;
    for (_, unit) in apartments(def) {
        let Some(Occupancy::Household { members }) = unit.occupancy.as_ref() else {
            continue;
        };
        households += 1;
        let count = |tag: &str| {
            unit.rooms
                .iter()
                .flat_map(|r| &r.objects)
                .filter(|o| reg.objects[&o.object_type].tags.iter().any(|t| t == tag))
                .count()
        };
        assert!(
            count("sleep_place") >= members.len(),
            "`{}`: {} Betten für {} Mitglieder",
            unit.id,
            count("sleep_place"),
            members.len()
        );
        assert!(count("toilet") >= 1, "`{}` ohne Toilette", unit.id);
        assert!(count("shower") >= 1, "`{}` ohne Dusche", unit.id);
    }
    assert_eq!(households, 13);
}

/// Startzustand (Issue #54, O7; Notiz 0106): In `mini` sind ab Start nur die
/// Spielerwohnung `a_flat_2` abgenutzt (Hahn 45, Heizung 48, Bett 35) und die
/// drei Wohnungen in Haus C, mit abgestuften Werten. Alle anderen Objekte
/// starten bei 100. Nach 7 Tagen Tagesverschleiß liegt jedes noch über seiner
/// Ausfallschwelle; den Verschleiß durch Nutzung prüft
/// `mini_7_tage_has_no_failures`. In 14-Tage-Läufen erreicht die Heizung (48 − 14 · 0,6) am letzten Tag die
/// Schwelle 40 und würfelt ab dann.
#[test]
fn only_player_flat_and_house_c_start_worn() {
    let reg = registry();
    let (def, _) = mini(&reg);
    let mut worn = BTreeMap::new();
    let mut objects = Vec::new();
    for building in &def.buildings {
        for unit in &building.units {
            for room in &unit.rooms {
                objects.extend(room.objects.iter().map(|o| (unit.id.as_str(), o)));
            }
        }
    }
    for zone in &def.outdoor {
        objects.extend(zone.objects.iter().map(|o| (zone.id.as_str(), o)));
    }
    for place in &def.outside_world {
        objects.extend(place.objects.iter().map(|o| (place.id.as_str(), o)));
    }
    for (owner, obj) in objects {
        if let Some(condition) = obj.condition {
            let expected = owner == "a_flat_2" || owner.starts_with("c_flat_");
            assert!(expected, "{} abgenutzt", obj.id);
            worn.insert(obj.id.as_str(), (obj.object_type.as_str(), condition));
        }
    }
    // In Haus C alles, was verschleißt, und nirgends mehr als 60.
    let wears = |id: &str| {
        let wear = &reg.objects[id].wear;
        wear.per_day > 0.0 || wear.per_use > 0.0
    };
    let house_c = apartments(def).into_iter().map(|(_, unit)| unit);
    let house_c = house_c.filter(|unit| unit.id.starts_with("c_flat_"));
    let objects = house_c.flat_map(|unit| unit.rooms.iter().flat_map(|room| &room.objects));
    let mut count = 0;
    for object in objects.filter(|o| wears(&o.object_type)) {
        let (_, condition) = worn[object.id.as_str()];
        assert!(condition <= 60, "{}: {condition}", object.id);
        count += 1;
    }
    assert_eq!(count, 15);
    assert_eq!(
        worn.iter()
            .filter(|(id, _)| id.starts_with("a_flat_2"))
            .map(|(id, (_, c))| (*id, *c))
            .collect::<Vec<_>>(),
        [
            ("a_flat_2_bed", 35),
            ("a_flat_2_faucet", 45),
            ("a_flat_2_radiator", 48)
        ]
    );
    let player_flat = apartments(def)
        .into_iter()
        .find(|(_, u)| u.id == "a_flat_2")
        .expect("a_flat_2 fehlt")
        .1;
    assert_eq!(player_flat.occupancy, Some(Occupancy::Player));
    for (id, (object_type, condition)) in worn {
        let wear = &reg.objects[object_type].wear;
        let after_week = f32::from(condition) - 7.0 * wear.per_day;
        assert!(
            after_week > f32::from(wear.failure_below),
            "{id}: nach 7 Tagen {after_week}, Schwelle {}",
            wear.failure_below
        );
    }
}

/// Weg des Bäckers vom Schlafzimmer in die Backstube (Abnahme Issue #115):
/// aus Haus A quer über die Straße bei x = 11 m (927 statt 1344 Ticks), aus
/// Haus B über den Gehweg der Südseite (1279 statt 1044 Ticks; bisher lag
/// die Straßenmitte vor seiner Haustür).
#[test]
fn baker_route_costs() {
    let reg = registry();
    let (_, layout) = mini(&reg);
    let baker = |unit: &str| AccessContext {
        staff_places: ["bakery".to_owned()].into(),
        ..household(unit)
    };
    let keys = |places: &[PlaceId]| -> Vec<String> {
        places
            .iter()
            .map(|&p| layout.place_key(p).unwrap().to_owned())
            .collect()
    };
    let bakehouse = id(layout, "bakehouse");
    let a = layout
        .find_route(
            id(layout, "a_flat_5_bedroom"),
            bakehouse,
            &baker("a_flat_5"),
        )
        .unwrap();
    assert_eq!(a.cost_ticks, 927);
    assert_eq!(
        keys(&a.places),
        [
            "a_flat_5_bedroom",
            "a_flat_5_living",
            "a_stairs_2",
            "a_stairs_1",
            "a_stairs_0",
            "sidewalk_a",
            "main_street_west",
            "sidewalk_d",
            "bakehouse",
        ]
    );
    let b = layout
        .find_route(
            id(layout, "b_flat_4_bedroom"),
            bakehouse,
            &baker("b_flat_4"),
        )
        .unwrap();
    assert_eq!(b.cost_ticks, 1279);
}

/// Jede Außenzone ist ein Abschnitt von höchstens 22 m (Issue #115, Notiz
/// 0039): Die Wegkosten laufen über den Mittelpunkt, bei längeren Zonen läge
/// er weit von den Übergängen.
#[test]
fn outdoor_sections_at_most_22_m() {
    let reg = registry();
    let (def, _) = mini(&reg);
    let max_cells = (22.0 / GRID_CELL_METERS) as u32;
    assert_eq!(def.outdoor.len(), 11);
    for zone in &def.outdoor {
        let long = zone.rect.w.max(zone.rect.h);
        assert!(
            long <= max_cells,
            "{}: {} m",
            zone.id,
            f64::from(long) * GRID_CELL_METERS
        );
    }
}

/// Kein Weg zwischen zwei Orten, die selbst keine Straßen- oder
/// Hofabschnitte sind, läuft längs über zwei aufeinanderfolgende Straßen-
/// oder Hofabschnitte: Die Straße wird gequert, längs geht es über die
/// Gehwege (Issue #115, Notiz 0039). Bei gleich teuren Routen entscheidet
/// `find_route` über `(Kosten, PlaceId)`; der Test hält fest, dass das nicht
/// still auf die Fahrbahn umroutet. Geprüft mit allen Orten entsperrt und je
/// Wohnung mit dem Zugang ihres Haushalts.
#[test]
fn no_route_walks_along_the_roadway() {
    let reg = registry();
    let (def, layout) = mini(&reg);
    let lengthwise = |p: PlaceId| match layout.place_meta(p).unwrap().category {
        PlaceCategory::Outdoor(OutdoorZoneKind::Street) => Some(OutdoorZoneKind::Street),
        PlaceCategory::Outdoor(OutdoorZoneKind::Courtyard) => Some(OutdoorZoneKind::Courtyard),
        _ => None,
    };
    let ends: Vec<PlaceId> = layout
        .place_ids()
        .values()
        .copied()
        .filter(|&p| lengthwise(p).is_none())
        .collect();
    let check = |from: PlaceId, ctx: &AccessContext| {
        for &to in &ends {
            let Some(route) = layout.find_route(from, to, ctx) else {
                continue;
            };
            for w in route.places.windows(2) {
                let (a, b) = (lengthwise(w[0]), lengthwise(w[1]));
                assert!(
                    a.is_none() || a != b,
                    "{} → {}: längs über {} und {}",
                    layout.place_key(from).unwrap(),
                    layout.place_key(to).unwrap(),
                    layout.place_key(w[0]).unwrap(),
                    layout.place_key(w[1]).unwrap()
                );
            }
        }
    };
    let open = AccessContext {
        unlocked_places: layout.place_ids().values().copied().collect(),
        ..AccessContext::default()
    };
    for &from in &ends {
        check(from, &open);
    }
    let mut routes = 0;
    for (_, unit) in apartments(def) {
        let resident = household(&unit.id);
        for room in &unit.rooms {
            check(id(layout, &room.id), &resident);
            routes += ends.len();
        }
    }
    assert!(routes > 1000, "{routes}");
}

/// Alle Kanten des Ortsgraphen von `mini` mit ihren Kosten (Issue #115):
/// je ungeordnetes Ortspaar eine Zeile mit den Schlüsseln, der Art und den
/// Ticks der billigsten Kante, sortiert nach Schlüsseln. Ohne `PlaceId`, damit
/// neue Orte nur ihre eigenen Zeilen ändern. Jede Änderung an Portalen,
/// Rechtecken oder der Kostenformel wird so als Diff sichtbar.
#[test]
fn mini_edge_costs() {
    let reg = registry();
    let (_, layout) = mini(&reg);
    let key = |p: PlaceId| layout.place_key(p).unwrap().to_owned();
    let mut pairs: BTreeMap<(String, String), (u64, city_nav::EdgeKind)> = BTreeMap::new();
    let graph = layout.graph();
    for from in graph.nodes() {
        for edge in graph.neighbors(from) {
            let (a, b) = (key(from), key(edge.to));
            let pair = if a <= b { (a, b) } else { (b, a) };
            let cand = (edge.cost_ticks, edge.kind);
            pairs
                .entry(pair)
                .and_modify(|best| {
                    if cand.0 < best.0 {
                        *best = cand;
                    }
                })
                .or_insert(cand);
        }
    }
    let mut out = format!(
        "{} Kanten (ungerichtet, je Paar die billigste)\n",
        pairs.len()
    );
    for ((a, b), (ticks, kind)) in &pairs {
        out.push_str(&format!(
            "{a:<20} ↔ {b:<20} {:<8} {ticks:>5}\n",
            format!("{kind:?}")
        ));
    }
    insta::assert_snapshot!("mini_edge_costs", out);
}
