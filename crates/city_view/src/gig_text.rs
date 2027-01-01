//! Texte der Gelegenheitsjobs (Issue #170, Notiz 0064): Zeilen am Schwarzen Brett, Meldungen
//! und Post. Solange ein Job läuft, nennen sie den nächsten Schritt.

use city_content::Registry;
use city_core::{PlaceId, SimTime};
use city_scene::clock_text;
use city_sim::player::{GIG_POSTED_HOUR, GigKind, GigView, GigWork};

use crate::post_text::{due_in, when};

/// Zeilen am Brett. Sie wählt nur `Q`, wie die Bewerbung an der Theke. Mieten kostet auf
/// einen Schlag Kaution und erste Woche.
pub const AT_BOARD: [&str; 5] = [CRATES, REPAIR, SHIFT, "gig.give_back", "home.rent"];
const CRATES: &str = "gig.take_crates";
const REPAIR: &str = "gig.take_repair";
const SHIFT: &str = "gig.take_shift";
/// Nach dieser Interaktion trägt er eine Kiste.
pub const PICK_UP: &str = "gig.pick_crate";
/// An der Palette ohne den Job dazu.
pub const ASK_BOARD: &str = "Job am Schwarzen Brett";
/// Angenommen, als er schon weg war.
pub const GONE: &str = "Der Job hängt nicht mehr aus";

/// Aushang, den es gerade nicht gibt.
pub fn not_posted() -> String {
    format!("nächster Aushang {GIG_POSTED_HOUR:02}:00")
}

/// Einheit, Haus und Stockwerk zum Ort.
fn find(registry: &Registry, place: PlaceId) -> Option<(&str, &str, i8)> {
    registry.districts().iter().find_map(|(id, district)| {
        let meta = registry.district_layout(id)?.place_meta(place)?;
        let mut buildings = district.buildings.iter();
        let building = buildings.find(|b| Some(&b.id) == meta.building_id.as_ref())?;
        let mut units = building.units.iter();
        let unit = units.find(|u| Some(&u.id) == meta.unit_id.as_ref())?;
        Some((unit.name.as_str(), building.name.as_str(), meta.floor))
    })
}

/// Name der Einheit: „Kiosk“, „Wohnung B5“.
pub fn unit_name(registry: &Registry, place: PlaceId) -> &str {
    find(registry, place).map_or("Laden", |(unit, ..)| unit)
}

/// Mit Haus und Stockwerk: „Wohnung B5, Haus B, 3. Stock“. Heißt das Haus wie die Einheit,
/// steht der Name nur einmal da: „Kiosk, Erdgeschoss“.
pub fn address(registry: &Registry, place: PlaceId) -> String {
    let Some((unit, house, floor)) = find(registry, place) else {
        return "Unbekannt".to_owned();
    };
    let floor = match floor {
        0 => "Erdgeschoss".to_owned(),
        floor => format!("{floor}. Stock"),
    };
    if house == unit {
        format!("{unit}, {floor}")
    } else {
        format!("{unit}, {house}, {floor}")
    }
}

fn object_name<'a>(registry: &'a Registry, type_id: &str) -> &'a str {
    let found = registry.objects.get(type_id);
    found.map_or("Etwas", |o| o.name.as_str())
}

fn clock(at: SimTime) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

/// Zeile am Brett mit Arbeit, Ort und Lohn; `None`, wenn `interaction` keinen Aushang
/// annimmt oder keiner hängt.
pub fn posted(interaction: &str, gigs: &[GigView], registry: &Registry) -> Option<String> {
    let gig = gigs.iter().find(|g| match g.work {
        GigWork::Crates { .. } => interaction == CRATES,
        GigWork::Repair { .. } => interaction == REPAIR,
        GigWork::Shift { .. } => interaction == SHIFT,
    })?;
    let unit = |place| unit_name(registry, place);
    let work = match &gig.work {
        GigWork::Crates { shop, left: 1, .. } => format!("1 Kiste tragen, {}", unit(*shop)),
        GigWork::Crates { shop, left, .. } => format!("{left} Kisten tragen, {}", unit(*shop)),
        GigWork::Repair { type_id, place, .. } => {
            let object = object_name(registry, type_id);
            format!("{object} reparieren, {}", unit(*place))
        }
        GigWork::Shift { shop, start, end } => {
            format!(
                "Vertretung {}–{}, {}",
                clock(*start),
                clock(*end),
                unit(*shop)
            )
        }
    };
    Some(format!("Job: {work} · {} Lohn", gig.wage))
}

/// Meldung nach dem Annehmen: was als Nächstes zu tun ist.
pub fn taken(work: &GigWork, until: SimTime, registry: &Registry) -> String {
    let until = clock(until);
    match work {
        GigWork::Crates { shop, .. } => format!(
            "Job angenommen, bis {until}\nDie Kisten stehen vor der Tür: {}",
            unit_name(registry, *shop)
        ),
        GigWork::Repair { type_id, place, .. } => format!(
            "Job angenommen, bis {until}\n{} in {}",
            object_name(registry, type_id),
            address(registry, *place)
        ),
        GigWork::Shift { shop, start, .. } => format!(
            "Vertretung angenommen: {}\nVon {} bis {until} an der Kasse",
            unit_name(registry, *shop),
            clock(*start)
        ),
    }
}

pub const CARRYING: &str = "Bring die Kiste hinten ins Lager\nF stellt sie zurück";
pub const RETURNED: &str = "Du hast den Job zurückgegeben";
pub const CRATE_BACK: &str = "Die Kiste steht wieder auf der Palette";

pub fn crates_left(left: u32) -> String {
    format!("Die Kiste steht im Regal\nNoch {left} auf der Palette vor der Tür")
}

pub fn expired(kind: GigKind) -> &'static str {
    match kind {
        GigKind::Crates => "Zu spät: Der Kistenjob ist vorbei",
        GigKind::Repair => "Zu spät: Die Reparatur macht jemand anderes",
        GigKind::Shift => "Du warst nicht da: Die Schicht macht jemand anderes",
    }
}

/// Einzelheiten zur Post, höchstens drei Zeilen. Es gibt sie nur, solange der Job läuft;
/// `left` Kisten fehlen noch.
pub fn crates_detail(
    (shop, left): (PlaceId, u32),
    until: SimTime,
    now: SimTime,
    registry: &Registry,
) -> String {
    let shop = unit_name(registry, shop);
    let crates = match left {
        1 => "1 Kiste fehlt".to_owned(),
        n => format!("{n} Kisten fehlen"),
    };
    format!(
        "{crates} noch im Lager: {shop}.\nDie Palette steht vor der Tür.\n{}",
        deadline(until, now)
    )
}

pub fn repair_detail(place: PlaceId, until: SimTime, now: SimTime, registry: &Registry) -> String {
    format!(
        "{}.\nWerkzeug hast du dabei.\n{}",
        address(registry, place),
        deadline(until, now)
    )
}

pub fn shift_detail(
    shop: PlaceId,
    (start, end): (SimTime, SimTime),
    now: SimTime,
    registry: &Registry,
) -> String {
    let from = if start > now {
        format!("{}, {}", clock_text(start), due_in(start, now))
    } else {
        when(start, now)
    };
    format!(
        "{}.\nBeginn: {from}, bis {}.\nLohn gibt es am Ende der Schicht.",
        address(registry, shop),
        clock(end)
    )
}

fn deadline(until: SimTime, now: SimTime) -> String {
    let at = when(until, now);
    if until > now {
        format!("Zeit hast du bis {at}.")
    } else {
        format!("Zeit war bis {at}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_core::Money;
    use city_sim::object_id;

    fn registry() -> Registry {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        Registry::load_dir(dir).unwrap()
    }

    fn place(registry: &Registry, key: &str) -> PlaceId {
        let layout = registry.district_layout("mini").unwrap();
        layout.place_id(key).unwrap()
    }

    /// Jeder Text nennt Arbeit, Ort und Lohn oder Frist.
    #[test]
    fn texte_nennen_ort_und_lohn() {
        let r = registry();
        let until = SimTime::at(1, 20, 0);
        let crates = |left| GigWork::Crates {
            pallet: object_id("mini", "kiosk_pallet"),
            shop: place(&r, "kiosk_storage"),
            left,
            total: 6,
        };
        let repair = GigWork::Repair {
            object: object_id("mini", "b_flat_5_faucet"),
            type_id: "kitchen_sink".into(),
            place: place(&r, "b_flat_5_living"),
        };
        let gigs = |left| {
            [crates(left), repair.clone()].map(|work| GigView {
                work,
                wage: Money(2_000),
                until,
                taken: false,
            })
        };
        let row = |id, left| posted(id, &gigs(left), &r);
        assert_eq!(
            row(CRATES, 6).unwrap(),
            "Job: 6 Kisten tragen, Kiosk · 20,00 € Lohn"
        );
        assert_eq!(
            row(CRATES, 1).unwrap(),
            "Job: 1 Kiste tragen, Kiosk · 20,00 € Lohn"
        );
        assert_eq!(
            row(REPAIR, 6).unwrap(),
            "Job: Küchenspüle reparieren, Wohnung B5 · 20,00 € Lohn"
        );
        assert_eq!(row("gig.give_back", 6), None);
        assert_eq!(posted(CRATES, &[], &r), None);
        assert_eq!(
            taken(&crates(6), until, &r),
            "Job angenommen, bis 20:00\nDie Kisten stehen vor der Tür: Kiosk"
        );
        assert_eq!(
            taken(&repair, until, &r),
            "Job angenommen, bis 20:00\nKüchenspüle in Wohnung B5, Haus B, 3. Stock"
        );
        let shop = place(&r, "kiosk_storage");
        assert_eq!(address(&r, shop), "Kiosk, Erdgeschoss");
        assert_eq!(
            crates_detail((shop, 6), until, SimTime::at(1, 9, 0), &r),
            "6 Kisten fehlen noch im Lager: Kiosk.\nDie Palette steht vor der Tür.\n\
             Zeit hast du bis heute 20:00."
        );
        let flat = place(&r, "b_flat_5_living");
        assert_eq!(
            repair_detail(flat, until, SimTime::at(2, 9, 0), &r),
            "Wohnung B5, Haus B, 3. Stock.\nWerkzeug hast du dabei.\nZeit war bis gestern 20:00."
        );
    }

    /// Die Vertretung nennt Zeiten, Laden und Lohn, morgen auch den Tag.
    #[test]
    fn texte_der_vertretung() {
        let r = registry();
        let shop = place(&r, "kiosk_shop");
        let (start, end) = (SimTime::at(1, 8, 3), SimTime::at(1, 18, 3));
        let work = GigWork::Shift { shop, start, end };
        let gig = GigView {
            work: work.clone(),
            wage: Money(8_667),
            until: SimTime::at(1, 7, 3),
            taken: false,
        };
        assert_eq!(
            posted(SHIFT, &[gig], &r).unwrap(),
            "Job: Vertretung 08:03–18:03, Kiosk · 86,67 € Lohn"
        );
        assert_eq!(posted(SHIFT, &[], &r), None);
        assert_eq!(
            taken(&work, end, &r),
            "Vertretung angenommen: Kiosk\nVon 08:03 bis 18:03 an der Kasse"
        );
        let detail = |now| shift_detail(shop, (start, end), now, &r);
        assert_eq!(
            detail(SimTime::at(0, 20, 0)),
            "Kiosk, Erdgeschoss.\nBeginn: Di 08:03, morgen, bis 18:03.\n\
             Lohn gibt es am Ende der Schicht."
        );
        assert_eq!(
            detail(SimTime::at(1, 9, 0)),
            "Kiosk, Erdgeschoss.\nBeginn: heute 08:03, bis 18:03.\n\
             Lohn gibt es am Ende der Schicht."
        );
    }

    /// Die Namen hier gibt es im Content.
    #[test]
    fn interaktionen_gibt_es() {
        let r = registry();
        let board = &r.objects["notice_board"].interactions;
        assert_eq!(board, &AT_BOARD.map(str::to_owned));
        assert!(r.interactions.contains_key(PICK_UP));
    }
}
