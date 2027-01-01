//! Eingerichtete Wohnungen in `mini` (Issues #273 und #274, Notizen 0083 und 0090). Mit `-- --nocapture` druckt
//! `jede_bewohnte_wohnung_ist_eingerichtet`, was wo steht.

use city_content::{Occupancy, Registry, UnitKind};
use city_graybox::{DecorPlacement, Furnishing};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn mini() -> (Registry, Furnishing) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let reg = Registry::load_dir(dir).expect("Content muss laden");
    let (_, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    (reg, furn)
}

/// Kulisse je Raum mit ihrem Schlüssel.
fn by_room<'a>(reg: &Registry, furn: &'a Furnishing) -> BTreeMap<String, Vec<&'a DecorPlacement>> {
    let layout = reg.district_layout("mini").unwrap();
    let mut out: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for d in &furn.decor {
        let key = layout.place_key(d.place).unwrap();
        out.entry(key.to_owned()).or_default().push(d);
    }
    out
}

/// Jede bewohnte Wohnung hat in Wohn- und Schlafzimmer Kulisse, die leere keine. Nirgends hat
/// der Validator etwas auszusetzen.
#[test]
fn jede_bewohnte_wohnung_ist_eingerichtet() {
    let (reg, furn) = mini();
    assert_eq!(furn.decor_findings, []);
    let rooms = by_room(&reg, &furn);
    for (room, all) in &rooms {
        println!("{room}");
        for d in all {
            let [x, y, z] = d.origin_mm.map(|v| f64::from(v) / 1_000.0);
            let what = d.key.rsplit(" › ").collect::<Vec<_>>().join(" ‹ ");
            println!("  {x:7.2} {y:6.2} {z:7.2} {:4}°  {what}", d.rot);
        }
    }
    for unit in reg
        .district("mini")
        .unwrap()
        .buildings
        .iter()
        .flat_map(|b| &b.units)
    {
        if unit.kind != UnitKind::Apartment {
            continue;
        }
        let household = matches!(unit.occupancy, Some(Occupancy::Household { .. }));
        for room in &unit.rooms {
            let count = rooms.get(&room.id).map_or(0, Vec::len);
            match (&unit.occupancy, room.kind.as_str()) {
                (Some(Occupancy::Vacant), _) => assert_eq!(count, 0, "{}", room.id),
                (_, "living") if household => assert!(count >= 10, "{}: {count}", room.id),
                (_, "bedroom") if household => assert!(count >= 2, "{}: {count}", room.id),
                _ => {}
            }
        }
    }
}

/// Jede bewohnte Wohnung hat eine Küche und ein Bad: neben dem Herd ein Unterschrank mit etwas
/// darauf und ein Hängeschrank, im Bad Waschtisch, Spiegel und Handtuch. Andere Bäder bleiben leer.
#[test]
fn jede_bewohnte_wohnung_hat_kueche_und_bad() {
    let (reg, furn) = mini();
    let rooms = by_room(&reg, &furn);
    let mut homes = 0;
    for unit in (reg.district("mini").unwrap().buildings.iter()).flat_map(|b| &b.units) {
        let household = matches!(unit.occupancy, Some(Occupancy::Household { .. }));
        homes += u32::from(household);
        for room in &unit.rooms {
            let here = rooms.get(&room.id).map_or(&[][..], Vec::as_slice);
            let mine = here.iter().filter(|d| d.file.contains("kuechen_baeder"));
            let props: BTreeSet<&str> = mine.map(|d| d.prop.as_str()).collect();
            let want: &[&str] = match room.kind.as_str() {
                "living" => &["base_cabinet", "upper_cabinet"],
                "bath" => &["faucet", "mirror_cabinet", "towel_rail"],
                _ => &[],
            };
            if !household || want.is_empty() {
                assert!(props.is_empty(), "{}: {props:?}", room.id);
                continue;
            }
            let missing: Vec<_> = want.iter().filter(|p| !props.contains(*p)).collect();
            assert!(missing.is_empty(), "{}: {missing:?} fehlt", room.id);
            assert!(props.len() > want.len(), "{}: {props:?}", room.id);
            let stove = format!("{}_stove", unit.id);
            let stove = furn.placements.iter().find(|p| p.object == stove);
            if room.kind == "living" {
                let stove = stove.and_then(|p| p.footprint).unwrap().grow(20);
                let mut row = here.iter().filter(|d| d.prop == "base_cabinet");
                assert!(row.any(|d| d.plan().overlaps(&stove)), "{}", room.id);
            }
        }
    }
    assert_eq!(homes, 13);
}

/// Zwei Wohnungen im selben Haus stehen nie gleich da, auch wenn die Räume gleich geschnitten
/// sind: weder dieselben Props noch dieselben Plätze.
#[test]
fn nachbarn_sehen_verschieden_aus() {
    let (reg, furn) = mini();
    let rooms = by_room(&reg, &furn);
    let layout = reg.district_layout("mini").unwrap();
    for kind in ["living", "bedroom", "bath"] {
        let mut seen: BTreeMap<Vec<&str>, &str> = BTreeMap::new();
        for (room, all) in &rooms {
            let meta = layout.place_meta(all[0].place).unwrap();
            if meta.kind != kind {
                continue;
            }
            let mut props: Vec<&str> = all.iter().map(|d| d.prop.as_str()).collect();
            props.sort_unstable();
            props.insert(0, meta.building_id.as_deref().unwrap());
            if let Some(twin) = seen.insert(props, room) {
                panic!("{room} und {twin} haben dieselben Props");
            }
        }
    }
}

/// Jede Gruppe der Vorlagen kommt irgendwo vor. Eine, die nie Platz findet, hat falsche Maße.
#[test]
fn jede_gruppe_kommt_vor() {
    let (reg, furn) = mini();
    let keys = furn.decor.iter().map(|d| (&*d.file, &*d.key));
    let shown: BTreeSet<(&str, &str)> = keys
        .filter_map(|(file, key)| Some((file, key.split(" › ").nth(1)?)))
        .collect();
    for (file, template) in &reg.decor.district("mini").unwrap().templates {
        for group in &template.groups {
            let found = shown.contains(&(file.as_str(), group.id.as_str()));
            assert!(found, "{file}: {} › {}", template.kind, group.id);
        }
    }
}
