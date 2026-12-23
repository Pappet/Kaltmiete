//! Zugang des Spielers je Tür im Mini-Viertel (Issue #123, Notiz 0043): Welche Tür
//! sperrt den Haushalt der Bruchbude, in welche Richtung und wann? Die Tabelle liegt
//! als Snapshot daneben, einige Werte prüft der Test fest.
//!
//! Aktualisieren: `cargo insta review` (oder `INSTA_UPDATE=always cargo test
//! -p city_sim --test zugang_spieler`), dann den Diff im Pull Request begründen.

use city_content::{DistrictLayout, PortalKind, Registry};
use city_core::{PlaceId, SimTime};
use city_sim::SimWorld;
use city_sim::access::{door_blocked, household_access, player_home};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::PathBuf;

/// Spaltenkopf und Zeit (Tag ab 0, Stunde, Minute). 12:50 und 17:50 liegen zwischen
/// letztem Einlass und Ladenschluss.
const TIMES: [(&str, (u64, u64, u64)); 6] = [
    ("Di 06:30", (1, 6, 30)),
    ("Di 07:30", (1, 7, 30)),
    ("Di 10:30", (1, 10, 30)),
    ("Di 12:50", (1, 12, 50)),
    ("Di 17:50", (1, 17, 50)),
    ("Mi 10:30", (2, 10, 30)),
];

struct Mini {
    registry: Registry,
    sim: SimWorld,
    home: PlaceId,
}

impl Mini {
    fn new() -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(dir).unwrap();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        let layout = registry.district_layout("mini").unwrap();
        let home = player_home(registry.district("mini").unwrap(), layout).unwrap();
        Self {
            registry,
            sim,
            home,
        }
    }

    fn layout(&self) -> &DistrictLayout {
        self.registry.district_layout("mini").unwrap()
    }

    /// Je Portal und Richtung `(Portal, Tür?, von, nach)`.
    fn ways(&self) -> Vec<(usize, bool, PlaceId, PlaceId)> {
        let portals = &self.registry.district("mini").unwrap().portals;
        let place = |key: &String| self.layout().place_id(key).unwrap();
        let ways = portals.iter().enumerate().flat_map(|(i, p)| {
            let door = matches!(p.kind, PortalKind::Door { .. });
            let (a, b) = (place(&p.a), place(&p.b));
            [(i, door, a, b), (i, door, b, a)]
        });
        ways.collect()
    }

    /// Orte, von denen man jetzt nicht auf die Straße kommt. Gesucht wird über alle
    /// Portale, gesperrte Türen fallen weg.
    fn trapped(&self) -> Vec<&str> {
        let ctx = household_access(self.sim.world(), self.home);
        let layout = self.layout();
        let ways = self.ways();
        let mut free = vec![layout.place_id("main_street").unwrap()];
        let mut next = 0;
        while next < free.len() {
            let to = free[next];
            for &(_, _, a, b) in &ways {
                if b == to && !free.contains(&a) && !door_blocked(layout, a, b, &ctx) {
                    free.push(a);
                }
            }
            next += 1;
        }
        let connected = ways.iter().map(|w| w.2);
        let mut caught: Vec<_> = connected.filter(|p| !free.contains(p)).collect();
        caught.sort_unstable();
        caught.dedup();
        let key = |p: PlaceId| layout.place_key(p).unwrap();
        caught.into_iter().map(key).collect()
    }
}

/// 60 Türen in beide Richtungen zu sechs Zeiten. Alle anderen Portale (Treppe,
/// Gehweg, Tram) sind immer frei. Zu jeder vollen Stunde und jeder Tabellenzeit kommt
/// man von jedem Ort auf die Straße.
#[test]
fn zugang_je_portal() {
    let mut mini = Mini::new();
    let ways = mini.ways();
    let mut blocked: BTreeMap<&str, Vec<bool>> = BTreeMap::new();
    let times = TIMES.map(|(name, (d, h, m))| (SimTime::at(d, h, m), Some(name)));
    let mut stops: Vec<_> = (0..=58).map(|h| (SimTime::at(0, h, 0), None)).collect();
    stops.extend(times);
    stops.sort();
    for (at, name) in stops {
        // Eine Simulation von Halt zu Halt: Kundenfenster gibt es nur für heute und
        // morgen.
        mini.sim.run_until(at, true);
        assert_eq!(mini.trapped(), Vec::<&str>::new(), "{at:?}");
        let Some(name) = name else { continue };
        let ctx = household_access(mini.sim.world(), mini.home);
        let row = ways
            .iter()
            .map(|&(_, _, from, to)| door_blocked(mini.layout(), from, to, &ctx));
        blocked.insert(name, row.collect());
    }

    let layout = mini.layout();
    let key = |p: PlaceId| layout.place_key(p).unwrap();
    let state = |i: usize, time: &str| if blocked[time][i] { "zu" } else { "frei" };
    let mut table = format!("{:>3} {:<44}", "Nr.", "von → nach");
    for (name, _) in TIMES {
        write!(table, " {name}").unwrap();
    }
    table.push('\n');
    let (mut doors, mut others, mut shut) = (0, 0, 0);
    for (i, &(portal, door, from, to)) in ways.iter().enumerate() {
        let row: Vec<_> = TIMES.iter().map(|(name, _)| state(i, name)).collect();
        if !door {
            assert!(row.iter().all(|s| *s == "frei"), "Portal {portal}: {row:?}");
            others += 1;
            continue;
        }
        doors += 1;
        shut += usize::from(row.contains(&"zu"));
        let way = format!("{} → {}", key(from), key(to));
        write!(table, "{portal:>3} {way:<44}").unwrap();
        for s in row {
            write!(table, " {s:<8}").unwrap();
        }
        table.truncate(table.trim_end().len());
        table.push('\n');
    }
    assert_eq!((doors, others), (2 * 60, 2 * 23));
    writeln!(table, "{shut} von {doors} Richtungen je gesperrt").unwrap();

    // Hängt nicht am Snapshot, damit ihn niemand versehentlich übernimmt.
    let way = |a: &str, b: &str| {
        let mut found = ways.iter().map(|w| (key(w.2), key(w.3)));
        found.position(|w| w == (a, b)).unwrap()
    };
    let bakery = way("sidewalk_d", "bakery_shop");
    assert_eq!(state(bakery, "Di 07:30"), "frei");
    assert_eq!(state(bakery, "Di 12:50"), "zu");
    for (name, _) in TIMES {
        assert_eq!(state(way("a_stairs_0", "a_flat_1_living"), name), "zu");
        assert_eq!(state(way("a_flat_1_living", "a_stairs_0"), name), "frei");
        assert_eq!(state(way("a_stairs_0", "a_flat_2_room"), name), "frei");
        assert_eq!(state(way("bakery_shop", "sidewalk_d"), name), "frei");
    }
    insta::assert_snapshot!(table);
}
