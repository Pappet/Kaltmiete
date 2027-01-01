//! Hausnummern und Ladenschilder in `mini` (Notiz 0075): Jedes hängt draußen neben der Tür, zu
//! der es gehört, und die Nummer stimmt mit der Adresse des Hauses überein.

use city_content::{BuildingDef, DistrictDef, Registry, UnitKind};
use city_graybox::{DecorPlacement, Graybox, Opening};
use std::collections::BTreeMap;
use std::path::Path;

const NUMBER: &str = "house_number";
const SHOP: &str = "shop_sign";
/// So weit ist die Mitte eines Schilds höchstens von der Mitte seiner Tür entfernt. Schmaler als
/// der Abstand zweier Haustüren, damit es nur zu einer gehören kann.
const NEAR_MM: i32 = 1_200;

/// Schilder, deren ID so beginnt, je mit dem Raum hinter der Haus- oder Ladentür daneben.
fn signs(prefix: &str) -> (DistrictDef, Vec<(DecorPlacement, String)>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(dir).unwrap();
    let def = reg.district("mini").unwrap().clone();
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let found = furn
        .decor
        .into_iter()
        .filter(|d| d.prop.starts_with(prefix));
    let signs = found.map(|d| {
        let room = door_beside(&def, &gb, &d);
        (d, room)
    });
    let signs = signs.collect();
    (def, signs)
}

/// Raum hinter der einen Außentür, neben der das Schild hängt.
fn door_beside(def: &DistrictDef, gb: &Graybox, sign: &DecorPlacement) -> String {
    let outside = |key: &str| def.outdoor.iter().any(|z| z.id == key);
    let [x, _, y] = sign.origin_mm;
    let near = |o: &&Opening| {
        // Alle Schilder hängen an Wänden entlang der Straße.
        let mid = (o.edge.from + o.edge.to) / 2;
        (outside(&o.a_key) != outside(&o.b_key))
            && (x - mid).abs() <= NEAR_MM
            && (y - o.edge.line).abs() <= 500
    };
    let doors: Vec<&Opening> = gb.openings.iter().filter(near).collect();
    let [door] = doors[..] else {
        panic!("{}: {} Türen daneben", sign.prop, doors.len());
    };
    // Die Türöffnung bleibt frei.
    let plan = sign.plan();
    let beside = plan.x1 <= door.edge.from || plan.x0 >= door.edge.to;
    assert!(beside, "{} hängt vor der Tür", sign.prop);
    let room = if outside(&door.a_key) {
        &door.b_key
    } else {
        &door.a_key
    };
    room.clone()
}

fn house<'a>(def: &'a DistrictDef, room: &str) -> &'a BuildingDef {
    let has = |b: &&BuildingDef| b.units.iter().flat_map(|u| &u.rooms).any(|r| r.id == room);
    def.buildings.iter().find(has).unwrap()
}

/// Jedes Wohnhaus hat genau ein Nummernschild, und es zeigt die Nummer aus der Adresse.
#[test]
fn hausnummer_wie_in_der_adresse() {
    let (def, signs) = signs(NUMBER);
    let mut shown: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (sign, room) in &signs {
        let number = sign.prop.strip_prefix("house_number_");
        let number = number.expect("`house_number` zeigt die 14, die es hier nicht gibt");
        shown.entry(&house(&def, room).id).or_default().push(number);
        assert!(!sign.blocks, "{} ist im Weg", sign.prop);
    }
    let homes = def.buildings.iter();
    let homes = homes.filter(|b| b.units.iter().any(|u| u.kind == UnitKind::Apartment));
    let want: BTreeMap<&str, Vec<&str>> = homes
        .map(|b| (b.id.as_str(), vec![b.address.rsplit(' ').next().unwrap()]))
        .collect();
    assert_eq!(want.len(), 3);
    assert_eq!(shown, want);
}

/// Jeder Laden hat sein eigenes Zeichen, und niemand stößt sich daran.
#[test]
fn ladenschild_am_richtigen_laden() {
    let (_, signs) = signs(SHOP);
    let shown = signs.iter().map(|(sign, room)| {
        assert!(!sign.blocks, "{} ist im Weg", sign.prop);
        (room.as_str(), sign.prop.as_str())
    });
    let want = [
        ("agency_office", "shop_sign"),
        ("bakery_shop", "shop_sign_bakery"),
        ("kiosk_shop", "shop_sign_kiosk"),
    ];
    assert_eq!(shown.collect::<BTreeMap<_, _>>(), BTreeMap::from(want));
    assert_eq!(signs.len(), want.len());
}
