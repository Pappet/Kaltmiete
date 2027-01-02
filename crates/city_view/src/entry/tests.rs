use super::*;
use crate::act::tests::{doing, note, offered, playing, sim, stand_at};
use crate::args::PlayerChoice;
use crate::locks::tests::now;
use crate::player::tests::{frames, tap};
use crate::player::{HOME_FOOT, HOME_YAW, Player};
use bevy::prelude::*;
use city_content::{AccessContext, Registry};
use std::collections::BTreeSet;

/// Dateien in `scenarios/start/`; eine neue kommt hier dazu.
const TEMPLATES: [&str; 13] = [
    "bewerbung",
    "eigenes_haus",
    "kalte_wohnung",
    "kasse_mit_schlange",
    "kasse_uebernehmen",
    "kistenjob",
    "kneipe",
    "makler",
    "neues_spiel",
    "schichtbeginn",
    "tag_5_18_uhr",
    "tag_vor_der_raeumung",
    "zahltag",
];

fn file(name: &str) -> String {
    let root = env!("CARGO_MANIFEST_DIR");
    format!("{root}/../../scenarios/start/{name}.ron")
}

/// Wie `main` mit diesen Optionen beginnt.
fn begin(options: &[&str]) -> (Args, ScenarioDef) {
    let args = args::parse(options.iter().map(|s| s.to_string())).unwrap();
    let mut scenario = crate::read_scenario(&args).unwrap();
    let args = start_of(&args, &mut scenario).unwrap();
    (args, scenario)
}

/// Die Startzeit steht im Szenario; die Kommandozeile verschiebt den Einzug, und ein
/// fehlender Teil kommt aus dem Szenario. Ansicht und Kopf der Aufnahme nennen immer
/// dieselbe Zeit.
#[test]
fn wann_es_beginnt() {
    let friday = file("tag_5_18_uhr");
    let friday = ["--scenario", &friday];
    let new: [&str; 0] = [];
    for (base, more, at) in [
        (&new[..], &[][..], SimTime::at(0, 7, 0)),
        (&new, &["--day", "3"], SimTime::at(2, 7, 0)),
        (&new, &["--at", "05:30:30"], SimTime::at(0, 5, 30) + 60),
        (&new, &["--tick", "1235"], SimTime::from_ticks(1236)),
        (&friday, &[], SimTime::at(4, 18, 0)),
        (&friday, &["--cam", "haus_a"], SimTime::at(4, 18, 0)),
        (&friday, &["--at", "19:00"], SimTime::at(4, 19, 0)),
        (&friday, &["--day", "2"], SimTime::at(1, 18, 0)),
    ] {
        let (args, scenario) = begin(&[base, more].concat());
        assert_eq!(scenario.start_time().unwrap(), Some(at), "{more:?}");
        let ahead = at.ticks() - args.start_time().ticks();
        assert!(ahead <= 1, "{more:?}");
        assert_ne!(args.player, PlayerChoice::None);
    }
    // Ohne Spieler gibt es auch keinen Einzug: Aufnahmen und Beobachter bleiben, wie sie
    // sind.
    for more in [&["--beobachter"][..], &["--shots", "a.txt"]] {
        let (args, scenario) = begin(&[&friday[..], more].concat());
        assert_eq!((scenario.player, scenario.start), (None, None), "{more:?}");
        assert_eq!(args.start_time(), SimTime::at(1, 3, 30));
    }
}

/// Wo immer er beginnen darf, steht er im Ort und neben den Möbeln.
#[test]
fn startpunkt_an_jedem_ort() {
    let (args, mut scenario) = begin(&[]);
    let (content, _, _) = crate::load(&Args::default(), SimTime::ZERO).unwrap();
    assert_eq!(
        start_point(&args, &scenario, &content),
        (HOME_FOOT, HOME_YAW, 0.0)
    );
    let (district, plan) = content.plan().unwrap();
    let (_, furniture) = city_graybox::furnish_registry(&content.registry, "mini").unwrap();
    let home = AccessContext {
        household_units: [district.player_unit().unwrap().1.id.clone()].into(),
        ..AccessContext::default()
    };
    let beside_furniture = |foot: bevy::math::Vec3, floor: i8, name: &str| {
        for b in furniture.boxes.iter().filter(|b| b.floor == floor) {
            let (min, max) = (b.min(), b.max());
            let beside = |v: f32, min: f32, max: f32| (min - v).max(v - max).max(0.0);
            let away = beside(foot.x, min.x, max.x).hypot(beside(foot.z, min.z, max.z));
            assert!(away >= 0.35, "{name} an {}: {away} m", b.object);
        }
    };
    for till in ["kiosk_counter_1", "kiosk_counter_2", "bakery_counter_1"] {
        scenario.player.as_mut().unwrap().till = Some(till.into());
        let (foot, _, pitch) = start_point(&args, &scenario, &content);
        assert_ne!(foot, HOME_FOOT, "{till}");
        assert!((-30.0..-10.0).contains(&pitch), "{till}: {pitch}");
        beside_furniture(foot, 0, till);
    }
    scenario.player.as_mut().unwrap().till = None;
    let mut seen = 0;
    for &id in plan.place_ids().values() {
        let meta = plan.place_meta(id).unwrap();
        let Some(rect) = meta.rect.filter(|_| plan.can_enter(id, &home)) else {
            continue;
        };
        scenario.player.as_mut().unwrap().place = Some(meta.key.clone());
        let (foot, ..) = start_point(&args, &scenario, &content);
        assert_ne!(foot, HOME_FOOT, "{}: keine Tür", meta.key);
        let (x, z) = (foot.x * 2.0, foot.z * 2.0);
        let inside =
            |v: f32, from: i32, size: u32| v > from as f32 && v < (from + size as i32) as f32;
        assert!(
            inside(x, rect.x, rect.w) && inside(z, rect.y, rect.h),
            "{}: {foot}",
            meta.key
        );
        beside_furniture(foot, meta.floor, &meta.key);
        seen += 1;
    }
    assert!(seen > 10, "{seen}");
}

/// Jede Vorlage beginnt in der Ansicht: Er steht, wo er soll, für die Simulation wie für
/// das Auge, und rutscht nirgends weg.
#[test]
fn vorlagen_in_der_ansicht() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenarios/start");
    let files = std::fs::read_dir(folder).unwrap();
    let files = files.map(|f| f.unwrap().file_name().into_string().unwrap());
    let listed = TEMPLATES.map(|name| format!("{name}.ron"));
    assert_eq!(files.collect::<BTreeSet<_>>(), BTreeSet::from(listed));
    for name in TEMPLATES {
        let (args, scenario) = begin(&["--scenario", &file(name)]);
        let at = scenario.start_time().unwrap().unwrap();
        let mut app = playing(&args, 60.0, at, None);
        // Die ersten Bilder sind schon gerechnet.
        assert!(
            (0..20).contains(&(now(&app) - at)),
            "{name}: {:?}",
            now(&app)
        );
        let foot = app.world().resource::<Player>().walk.foot;
        frames(&mut app, 60);
        let player = app.world().resource::<Player>();
        assert!(player.ready && player.walk.ground.is_some(), "{name}");
        let slid = (player.walk.foot - foot).with_y(0.0).length();
        assert!(slid < 0.05, "{name}: {slid} m");
        let start = scenario.player.unwrap();
        let place = match start.till {
            Some(_) => "kiosk_shop".to_owned(),
            None => start.place.unwrap_or("a_flat_2_room".into()),
        };
        assert_eq!(crate::act::tests::place(&app), place, "{name}");
        assert!(sim(&app).player().is_some());
    }
}

/// `eigenes_haus` ist sofort zum Ausprobieren da: `M` und Eingabe inserieren Wohnung C3, und um 10:00
/// kommt der Tag mit den ersten Bewerbern.
#[test]
fn eigenes_haus_mit_den_tasten() {
    let (args, scenario) = begin(&["--scenario", &file("eigenes_haus")]);
    let at = scenario.start_time().unwrap().unwrap();
    let mut app = playing(&args, 60.0, at, None);
    tap(&mut app, KeyCode::KeyM);
    tap(&mut app, KeyCode::Enter);
    frames(&mut app, 10);
    assert_eq!(note(&app), "Wohnung C3 ist inseriert");
    let flats = sim(&app).player_flats();
    let listed = flats.iter().filter(|f| f.listing.is_some());
    assert_eq!(listed.count(), 1);
}

/// Der Hauskauf mit den Tasten (Notiz 0093): `E` allein kauft nichts, `Q` und `E` beginnen, und
/// nach einer halben Stunde gehört Haus C ihm.
#[test]
fn haus_kaufen_mit_den_tasten() {
    let (args, scenario) = begin(&["--scenario", &file("makler")]);
    let at = scenario.start_time().unwrap().unwrap();
    let mut app = playing(&args, 60.0, at, None);
    let wait = |app: &mut App, ticks: u64| {
        let mut sim = app.world_mut().resource_mut::<crate::bridge::Sim>();
        for _ in 0..ticks {
            sim.0.step();
        }
        frames(app, 5);
    };
    // Das Angebot kommt mit dem ersten 5-Minuten-Takt.
    wait(&mut app, 5 * SimTime::TICKS_PER_MINUTE);
    stand_at(&mut app, "agency_board");
    let row = &offered(&app).rows[0];
    assert_eq!(row.name, "Haus C kaufen");
    assert_eq!(row.price, city_core::Money(132_000));
    assert_eq!(row.blocked, None);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 5);
    assert!(!doing(&app).busy());
    tap(&mut app, KeyCode::KeyQ);
    frames(&mut app, 2);
    tap(&mut app, KeyCode::KeyE);
    frames(&mut app, 3);
    assert!(doing(&app).busy());
    wait(&mut app, 31 * SimTime::TICKS_PER_MINUTE);
    assert!(sim(&app).player_house().is_some());
    assert!(
        note(&app).starts_with("Haus C gehört jetzt dir"),
        "{}",
        note(&app)
    );
    assert!(offered(&app).rows.is_empty());
}

/// Beim Start von `kistenjob` ist das Schwarze Brett im Bild: vor ihm und nicht am Rand.
#[test]
fn kistenjob_beginnt_mit_blick_aufs_brett() {
    let (args, scenario) = begin(&["--scenario", &file("kistenjob")]);
    let content = crate::load(&args, SimTime::ZERO).unwrap().0;
    let (foot, yaw, _) = start_point(&args, &scenario, &content);
    let (_, furniture) =
        city_graybox::furnish_registry(&content.registry, &content.district).unwrap();
    let board = furniture
        .boxes
        .iter()
        .find(|b| b.object == "community_board");
    let board = board.unwrap();
    let [min, max] = [board.min(), board.max()];
    let to = Vec3::new((min.x + max.x) / 2.0, foot.y, (min.z + max.z) / 2.0) - foot;
    let ahead = Quat::from_rotation_y(yaw.to_radians()) * Vec3::NEG_Z;
    let off = to.angle_between(ahead).to_degrees();
    assert!(
        off < 25.0 && to.length() < 7.0,
        "{off}°, {} m, {foot} {yaw}",
        to.length()
    );
}

/// Eine Aufnahme mit spätem Start spielt `city_headless` ohne Abweichung nach, auch wenn
/// die Kommandozeile den Einzug verschoben hat.
#[test]
fn aufnahme_ab_dem_einzug() {
    let (args, scenario) = begin(&["--scenario", &file("schichtbeginn"), "--at", "06:55"]);
    let at = scenario.start_time().unwrap().unwrap();
    assert_eq!(at, SimTime::at(1, 6, 55));
    let path = std::env::temp_dir().join(format!("einzug-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = crate::act::tests::playing_scenario(&args, scenario, 60.0, at, Some(&path));
    frames(&mut app, 600);
    app.world_mut().write_message(AppExit::Success);
    app.update();
    let end = now(&app);
    let content = crate::content_dir(&args);
    let checksum = city_content::content_checksum(&content).unwrap();
    let file = std::io::BufReader::new(std::fs::File::open(&path).unwrap());
    let registry = Registry::load_dir(&content).unwrap();
    let report = city_headless::replay::replay(file, registry, checksum).unwrap();
    assert_eq!((report.divergence, report.last_equal), (None, Some(end)));
    std::fs::remove_file(&path).unwrap();
}

/// Als Beobachter läuft jedes Szenario mit Spieler auch ohne ihn, selbst wenn es Erwartungen
/// an ihn oder Eingaben von ihm hat.
#[test]
fn beobachter_ohne_spieler_des_szenarios() {
    let root = env!("CARGO_MANIFEST_DIR");
    let mut players = 0;
    for file in std::fs::read_dir(format!("{root}/../../scenarios")).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|e| e != "ron") {
            continue;
        }
        players += u32::from(ScenarioDef::load(&path).unwrap().player.is_some());
        let path = path.to_str().unwrap();
        let (_, scenario) = begin(&["--beobachter", "--scenario", path]);
        assert!(scenario.player.is_none(), "{path}");
        let mut registry = Registry::load_dir(format!("{root}/../../content")).unwrap();
        if let Err(e) = scenario.apply(&mut registry) {
            panic!("{path}: {e}");
        }
    }
    assert!(players > 1);
}
