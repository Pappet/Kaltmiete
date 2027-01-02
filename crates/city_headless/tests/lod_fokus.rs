//! LOD-Zuweisung über Intents (Issue #120): Abnahmeläufe auf `mini` mit
//! wanderndem Fokus und Wechseln des Zeitfaktors, das Protokoll daraus und die
//! Kennzahlen des Reports.
//!
//! Läufe über viele Stunden sind mit `debug_assertions` ignoriert; CI führt
//! sie im Release aus:
//!   cargo test --release -p city_headless --test lod_fokus
//!
//! Zähler und Rechenzeiten stehen mit `-- --nocapture` auf stdout.

use city_content::{
    ObjectOverride, Registry, ScenarioDef, ScenarioIntent, content_checksum, resolve_intents,
};
use city_core::{Intent, ObjectId, SimTime, TimeScale, Vec3};
use city_headless::replay::{Divergence, ReplayReport, replay};
use city_headless::{LodMetrics, NavMode, RunConfig, build_world, run};
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayWriter};
use city_sim::goods::{ItemLocation, Items};
use city_sim::scheduler::AgentIndex;
use city_sim::{LodStats, SimWorld};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const DISTRICT: &str = "mini";
/// Abstand der verglichenen Hashes.
const HASH_TICKS: u64 = 10 * SimTime::TICKS_PER_MINUTE;

fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

fn registry() -> Registry {
    Registry::load_dir(content()).unwrap()
}

/// Zeit so, wie ein Szenario sie schreibt.
fn at(t: SimTime) -> String {
    let secs = t.tick_of_day() / SimTime::TICKS_PER_SECOND % 60;
    let (day, hour, minute) = (t.day() + 1, t.hour(), t.minute());
    format!("{day} {hour:02}:{minute:02}:{secs:02}")
}

fn focus(t: SimTime, place: &str) -> ScenarioIntent {
    ScenarioIntent::Focus {
        at: at(t),
        place: place.into(),
    }
}

fn scale(t: SimTime, scale: TimeScale) -> ScenarioIntent {
    ScenarioIntent::TimeScale { at: at(t), scale }
}

fn scenario(days: u64, intents: Vec<ScenarioIntent>) -> ScenarioDef {
    ScenarioDef {
        intents,
        ..ScenarioDef::ad_hoc(DISTRICT, 1, days)
    }
}

fn config(scenario: &ScenarioDef, nav: NavMode) -> RunConfig {
    RunConfig {
        nav,
        ..RunConfig::from_scenario(scenario)
    }
}

/// Fokus alle `period` Ticks am nächsten Ort aus `places`, reihum.
fn wandering(
    from: SimTime,
    to: SimTime,
    period: u64,
    places: &[impl AsRef<str>],
) -> Vec<ScenarioIntent> {
    (from.ticks()..to.ticks())
        .step_by(period as usize)
        .zip(places.iter().cycle())
        .map(|(t, place)| focus(SimTime(t), place.as_ref()))
        .collect()
}

/// Kamerafahrt der Abnahme: Bäckerwohnung, Treppenhaus, Gehweg, Bäckerei, jede
/// Spielminute ein Ort; von 05:30 bis 06:00 läuft die Zeit fünffach.
const GATE: [u64; 2] = [4, 8];
const FAST: [(u64, u64); 2] = [(5, 30), (6, 0)];

fn gate_scenario() -> ScenarioDef {
    let [from, to] = GATE.map(|hour| SimTime::at(1, hour, 0));
    let places = ["a_flat_5_living", "a_stairs_1", "sidewalk_a", "bakery_shop"];
    let mut intents = wandering(from, to, SimTime::TICKS_PER_MINUTE, &places);
    let [fast, slow] = FAST.map(|(h, m)| SimTime::at(1, h, m));
    intents.push(scale(fast, TimeScale::X5));
    intents.push(scale(slow, TimeScale::X1));
    scenario(2, intents)
}

/// Ergebnis eines Laufs der Kamerafahrt.
#[derive(Debug, PartialEq)]
struct Drive {
    /// Hash bei jedem Vielfachen von [`HASH_TICKS`].
    hashes: Vec<(SimTime, u64)>,
    stats: LodStats,
    /// Schedule-Läufe, solange die Zeit fünffach läuft.
    fast_runs: u64,
}

fn drive(registry: &Registry, jump: bool) -> Drive {
    let scenario = gate_scenario();
    let (mut sim, _) = build_world(&config(&scenario, NavMode::Grid), registry).unwrap();
    let [from, to] = GATE.map(|hour| SimTime::at(1, hour, 0));
    sim.run_until(from, jump);
    let mut hashes = vec![(from, sim.state_hash())];
    let mut runs = Vec::new();
    while sim.now() < to {
        let now = sim.now();
        if FAST.contains(&(now.hour(), now.minute())) {
            runs.push(sim.schedule_runs());
        }
        sim.run_until(now + HASH_TICKS, jump);
        hashes.push((sim.now(), sim.state_hash()));
    }
    Drive {
        hashes,
        stats: sim.lod_stats(),
        fast_runs: runs[1] - runs[0],
    }
}

/// Die Kamerafahrt mit Ereignissprung, einmal gerechnet.
fn jump_drive() -> &'static Drive {
    static RUN: OnceLock<Drive> = OnceLock::new();
    RUN.get_or_init(|| drive(&registry(), true))
}

/// Gate: zwei volle Läufe und einer mit Ereignissprung haben alle zehn
/// Spielminuten denselben Hash, auch über die Wechsel des Zeitfaktors hinweg.
#[test]
fn fokus_gate() {
    let registry = registry();
    let jump = jump_drive();
    println!("{jump:#?}");
    let full = drive(&registry, false);
    let again = drive(&registry, false);
    assert_eq!(full, again);
    assert_eq!(jump.hashes, full.hashes);
    assert_eq!(jump.stats, full.stats);
    let distinct: BTreeSet<u64> = jump.hashes.iter().map(|h| h.1).collect();
    assert_eq!((jump.hashes.len(), distinct.len()), (25, 25));
    // Sonst prüfte der Lauf nichts.
    let stats = jump.stats;
    assert!(stats.promotions > 0 && stats.demotions > 0 && stats.promoted_en_route > 0);
    // Bei 5× springt die Simulation wieder: eine halbe Stunde hat 3600 Ticks.
    assert_eq!(full.fast_runs, 3_600);
    assert!(jump.fast_runs < 1_200, "{} Läufe", jump.fast_runs);
}

/// Protokoll eines Laufs: im selben Tick der Hash vor den Intents.
fn protocol(
    scenario: &ScenarioDef,
    intents: &[(SimTime, Intent)],
    hashes: &[(SimTime, u64)],
) -> String {
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(ScenarioDef {
            intents: Vec::new(),
            ..scenario.clone()
        })
        .unwrap(),
        content_checksum: content_checksum(content()).unwrap(),
        load_agents: 0,
        nav: NavMode::Grid.name().into(),
        start_tick: hashes.first().map_or(0, |h| h.0.ticks()),
        save: None,
    };
    let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
    let mut open = intents.iter().peekable();
    for &(tick, hash) in hashes {
        while let Some((t, intent)) = open.next_if(|(t, _)| *t < tick) {
            writer.intent(*t, intent).unwrap();
        }
        writer.hash(tick, hash).unwrap();
    }
    String::from_utf8(writer.finish().unwrap()).unwrap()
}

/// `city_headless` mit einer Protokolldatei: Exit-Code und stderr.
fn replay_file(name: &str, text: &str, more: &[&str]) -> (Option<i32>, String) {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_city_headless"))
        .arg("--content")
        .arg(content())
        .arg("--replay")
        .arg(&path)
        .args(more)
        .output()
        .expect("city_headless startet");
    assert!(out.stdout.is_empty(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code(), stderr)
}

/// Das Protokoll der Kamerafahrt ergibt dieselben Hashes, als Funktion und auf
/// der Kommandozeile. Ein um 1 mm verschobener Fokus fällt beim nächsten Hash
/// auf, solange er dann noch gilt.
#[test]
fn replay_gleich() {
    let scenario = gate_scenario();
    let intents = resolve_intents(&registry(), DISTRICT, &scenario.intents).unwrap();
    let hashes = &jump_drive().hashes;
    let text = protocol(&scenario, &intents, hashes);
    let checksum = content_checksum(content()).unwrap();
    let report = replay(text.as_bytes(), registry(), checksum).unwrap();
    let want = ReplayReport {
        intents: 242,
        hashes: 25,
        last_equal: Some(SimTime::at(1, 8, 0)),
        ..ReplayReport::default()
    };
    assert_eq!(report, want);
    let (code, stderr) = replay_file("fahrt.jsonl", &text, &[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("25 Hashes gleich, 242 Intents"), "{stderr}");

    // Letzter Fokus vor dem Hash um 05:10.
    let moved = SimTime::at(1, 5, 9);
    let mut wrong = intents.clone();
    let (_, intent) = wrong.iter_mut().find(|(t, _)| *t == moved).unwrap();
    let Intent::SetFocus { position } = intent else {
        unreachable!();
    };
    position.x += 0.001;
    let broken = protocol(&scenario, &wrong, hashes);
    let changed = text.lines().zip(broken.lines()).filter(|(a, b)| a != b);
    assert_eq!(changed.count(), 1);
    let report = replay(broken.as_bytes(), registry(), checksum).unwrap();
    assert_eq!(report.last_equal, Some(SimTime::at(1, 5, 0)));
    let Divergence {
        tick,
        expected,
        actual,
    } = report.divergence.unwrap();
    assert_eq!((tick, expected), hashes[7]);
    assert_eq!(tick, SimTime::at(1, 5, 10));
    let (code, stderr) = replay_file("fahrt-verfaelscht.jsonl", &broken, &[]);
    assert_eq!(code, Some(1), "{stderr}");
    for part in [
        format!("Tick {}", tick.ticks()),
        "05:10".into(),
        format!("Protokoll {expected:016x}"),
        format!("Replay {actual:016x}"),
        format!("Tick {}", SimTime::at(1, 5, 0).ticks()),
    ] {
        assert!(stderr.contains(&part), "{part} fehlt: {stderr}");
    }
}

/// Das Replay baut die Welt nach dem Kopf: Startwert, Last-Agenten, Navigation
/// und Überschreibungen des Szenarios. Fehlt eine Angabe oder ist sie eine
/// andere, weicht schon ein früher Hash ab.
#[test]
fn replay_folgt_dem_kopf() {
    let mut scenario = scenario(1, Vec::new());
    scenario.seed = 7;
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    scenario.objects = BTreeMap::from([("c_flat_1_radiator".into(), broken)]);
    let mut content = registry();
    scenario.apply(&mut content).unwrap();
    let config = RunConfig {
        load_agents: 3,
        ..config(&scenario, NavMode::Off)
    };
    let (mut sim, _) = build_world(&config, &content).unwrap();
    let home = [focus(SimTime(0), "a_flat_5_living")];
    let intents = resolve_intents(&content, DISTRICT, &home).unwrap();
    sim.push_intent(SimTime(0), intents[0].1.clone()).unwrap();
    let mut hashes = vec![(sim.now(), sim.state_hash())];
    sim.run_until(SimTime(10), true);
    hashes.push((sim.now(), sim.state_hash()));
    let text = protocol(&scenario, &intents, &hashes)
        .replace("\"load_agents\":0", "\"load_agents\":3")
        .replace("\"nav\":\"grid\"", "\"nav\":\"off\"");
    let checksum = content_checksum(self::content()).unwrap();
    let replayed = |text: &str| replay(text.as_bytes(), registry(), checksum).unwrap();
    let report = replayed(&text);
    assert_eq!((report.hashes, report.divergence), (2, None));

    for (from, to, equal) in [
        ("\"seed\":7", "\"seed\":8", 0),
        ("\"load_agents\":3", "\"load_agents\":2", 0),
        ("\"broken\":true", "\"broken\":false", 0),
        // Erst mit dem Fokus gibt es Körper.
        ("\"nav\":\"off\"", "\"nav\":\"grid\"", 1),
    ] {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        let report = replayed(&text.replace(from, to));
        assert!(report.divergence.is_some(), "{from}");
        assert_eq!(report.hashes, equal, "{from}");
    }
}

/// Ein kurzes Protokoll mit jeder Art von Intent läuft durch; unbrauchbare
/// enden mit Exit-Code 2 und sagen, warum.
#[test]
fn replay_fehler() {
    let scenario = scenario(1, Vec::new());
    let (mut sim, _) = build_world(&config(&scenario, NavMode::Grid), &registry()).unwrap();
    let eye = Vec3::new(4.0, 1.65, 4.0);
    let intents = [
        Intent::SetFocus { position: eye },
        Intent::PlayerPose {
            position: eye,
            yaw: 270.0,
            pitch: -0.001,
        },
        Intent::ChooseInteraction {
            object: ObjectId(17),
            interaction: "sit".into(),
        },
        Intent::SetTimeScale(TimeScale::X5),
    ];
    let intents: Vec<_> = (0..).map(SimTime).zip(intents).collect();
    let mut hashes = vec![(sim.now(), sim.state_hash())];
    for (tick, intent) in &intents {
        sim.push_intent(*tick, intent.clone()).unwrap();
        sim.step();
        hashes.push((sim.now(), sim.state_hash()));
    }
    let good = protocol(&scenario, &intents, &hashes);
    let (code, stderr) = replay_file("kurz.jsonl", &good, &[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("5 Hashes gleich, 4 Intents"), "{stderr}");

    let checksum = format!("{:016x}", content_checksum(content()).unwrap());
    let foreign = good.replace(&checksum, "0123456789abcdef");
    let lines = || good.lines().map(|l| format!("{l}\n"));
    let without_hash: String = lines().filter(|l| !l.contains("\"hash\"")).collect();
    let unknown_nav = good.replace("\"nav\":\"grid\"", "\"nav\":\"quatsch\"");
    let unknown_district = good.replace("\"district\":\"mini\"", "\"district\":\"maxi\"");
    let garbage = good.replace("\"scale\"", "\"tempo\"");
    for (name, text, parts) in [
        (
            "fremd",
            foreign.as_str(),
            vec!["0123456789abcdef", checksum.as_str()],
        ),
        ("ohne-hash", without_hash.as_str(), vec!["keinen Hash"]),
        ("nav", unknown_nav.as_str(), vec!["`quatsch`"]),
        ("viertel", unknown_district.as_str(), vec!["maxi"]),
        ("feld", garbage.as_str(), vec!["Zeile 9", "tempo"]),
        ("leer", "", vec!["Kopf fehlt"]),
        ("halber-kopf", &good[..99], vec!["Zeile 1", "unvollständig"]),
    ] {
        let (code, stderr) = replay_file(&format!("{name}.jsonl"), text, &[]);
        assert_eq!(code, Some(2), "{name}: {stderr}");
        for part in parts {
            assert!(stderr.contains(part), "{name}: {part} fehlt: {stderr}");
        }
    }
    // Ohne die letzte, abgeschnittene Zeile läuft der Rest (Notiz 0071).
    let (code, stderr) = replay_file("halb.jsonl", good.trim_end(), &[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains("4 Hashes gleich, 4 Intents"), "{stderr}");
    assert!(stderr.contains("abgeschnitten"), "{stderr}");
    for more in [
        vec!["--scenario", "scenarios/mini_7_tage.ron"],
        vec!["--district", "mini"],
        vec!["--seed", "1"],
        vec!["--days", "1"],
        vec!["--nav", "grid"],
        vec!["--agents", "3"],
        vec!["--check-determinism"],
    ] {
        let (code, stderr) = replay_file("kurz.jsonl", &good, &more);
        assert_eq!(code, Some(2), "{more:?}: {stderr}");
        assert!(stderr.contains(more[0]), "{more:?}: {stderr}");
    }
}

/// Je Haus ein Ort, dazu alle Außenorte mit Fläche.
fn one_place_per_building(registry: &Registry) -> Vec<String> {
    let layout = registry.district_layout(DISTRICT).unwrap();
    let geometry = city_graybox::registry_nav_geometry(registry, DISTRICT).unwrap();
    let mut houses = BTreeSet::new();
    (geometry.places.iter())
        .filter(|p| match &layout.place_meta(p.place).unwrap().building_id {
            Some(building) => houses.insert(building.clone()),
            None => true,
        })
        .map(|p| layout.place_key(p.place).unwrap().to_owned())
        .collect()
}

/// LOD 0 ändert am Ablauf nichts: Ein Tag mit wanderndem Fokus hat ohne die
/// Körper jede Stunde denselben Hash wie derselbe Lauf ohne Navigation.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn maskiert_gleich_lod2() {
    let registry = registry();
    let places = one_place_per_building(&registry);
    let (start, end) = (SimTime::at(1, 0, 0), SimTime::at(2, 0, 0));
    // Nicht in ganzen Stunden, damit jeder Ort zu vielen Tageszeiten kommt.
    let scenario = scenario(
        2,
        wandering(start, end, 7 * SimTime::TICKS_PER_MINUTE, &places),
    );
    let [mut full, mut plain] = [NavMode::Grid, NavMode::Off]
        .map(|nav| build_world(&config(&scenario, nav), &registry).unwrap().0);
    let mut different = 0;
    for hour in 0..=24 {
        let t = start + hour * SimTime::TICKS_PER_HOUR;
        full.run_until(t, true);
        plain.run_until(t, true);
        assert_eq!(full.state_hash_masked(), plain.state_hash(), "{t}");
        different += u32::from(full.state_hash() != plain.state_hash());
    }
    let stats = full.lod_stats();
    println!("{} Orte, {stats:?}, {:?}", places.len(), full.nav_stats());
    println!("{different} von 25 Hashes nur ohne Körper gleich");
    assert!(different > 12, "kaum Körper zu den Vergleichszeiten");
    assert!(stats.promoted_en_route > 0 && stats.demotions > 0);
    assert_eq!(plain.lod_stats(), LodStats::default());
    assert!(plain.schedule_runs() * 5 < full.schedule_runs());
}

/// Notiz 0092: Nach dem Ablegen in LOD 0 unterscheidet sich über mehrere Tage und Seeds nichts
/// als x, y und Drehung des Abgelegten. Raum, Zeitpunkt, Eigentümer und Status sind gleich, und
/// der Rest der Welt auch (maskierter Hash). Ein Lauf mit Ereignissprung gleicht dem ohne.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn nur_ablageposen_weichen_ab() {
    let mut registry = registry();
    // Getränke am Kiosk locken mehr als sonst, damit auf jedem Seed genug Leergut liegen bleibt.
    let drink = registry.tasks.get_mut("kiosk.buy_drink").unwrap();
    drink.advertises.insert("fun".into(), 25);
    let places = one_place_per_building(&registry);
    let (start, end) = (SimTime::at(0, 6, 0), SimTime::at(3, 0, 0));
    for seed in [1, 2, 3] {
        let scenario = ScenarioDef {
            seed,
            ..scenario(
                3,
                wandering(start, end, 23 * SimTime::TICKS_PER_MINUTE, &places),
            )
        };
        let [mut full, mut plain] = [NavMode::Grid, NavMode::Off]
            .map(|nav| build_world(&config(&scenario, nav), &registry).unwrap().0);
        // Der Einzelschritt ist teuer; ein Seed reicht.
        let grid = config(&scenario, NavMode::Grid);
        let mut single = (seed == 1).then(|| build_world(&grid, &registry).unwrap().0);
        let (mut moved, mut compared) = (BTreeSet::new(), 0);
        for quarter in 0..(end - start) / (15 * SimTime::TICKS_PER_MINUTE) {
            let t = start + quarter * 15 * SimTime::TICKS_PER_MINUTE;
            full.run_until(t, true);
            plain.run_until(t, true);
            assert_eq!(full.state_hash_masked(), plain.state_hash(), "{seed}: {t}");
            if let Some(single) = &mut single {
                single.run_until(t, false);
                assert_eq!(full.state_hash(), single.state_hash(), "Einzelschritt: {t}");
            }
            let [a, b] = [&full, &plain].map(|sim| sim.world().resource::<Items>());
            assert_eq!(a.iter().count(), b.iter().count());
            for ((id, one), (other, two)) in a.iter().zip(b.iter()) {
                assert_eq!(id, other);
                let mut same = two.clone();
                if let ItemLocation::Loose { pose, .. } = &mut same.location
                    && let ItemLocation::Loose { pose: own, .. } = one.location
                {
                    compared += 1;
                    if *pose != own {
                        moved.insert(id);
                        *pose = own;
                    }
                }
                assert_eq!(*one, same, "{seed}: {t}, {id:?}");
            }
        }
        println!(
            "Seed {seed}: {} Posen anders, {compared} lose verglichen",
            moved.len()
        );
        assert!(!moved.is_empty(), "Seed {seed}: nichts in LOD 0 abgelegt");
    }
}

/// Kein Hash hängt von der Kulisse ab (Notizen 0075 und 0092): Ohne sie läuft `mini` genauso, auch
/// wo etwas abgelegt wird. Ohne Navigation, denn der Weg eines Körpers führt um Kulisse herum.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn kulisse_aendert_keinen_hash() {
    let with = registry();
    assert!(with.decor.district(DISTRICT).is_some());
    let mut without = registry();
    without.decor = Default::default();
    let config = config(&scenario(3, Vec::new()), NavMode::Off);
    let [mut a, mut b] = [&with, &without].map(|reg| build_world(&config, reg).unwrap().0);
    for day in 1..=3 {
        let t = SimTime::at(day, 0, 0);
        a.run_until(t, true);
        b.run_until(t, true);
        assert_eq!(a.state_hash(), b.state_hash(), "{t}");
    }
    let items = a.world().resource::<Items>().iter();
    let loose = items.filter(|(_, i)| matches!(i.location, ItemLocation::Loose { .. }));
    assert!(loose.count() > 0, "nichts liegt lose");
}

/// Der Report zählt LOD 0 je Tag; ohne Navigation bleibt alles 0, und das CSV
/// nennt es nicht.
#[test]
fn kennzahlen_je_tag() {
    let registry = registry();
    let late = SimTime::at(0, 23, 0);
    let fast = SimTime::at(1, 0, 10);
    let scenario = scenario(
        2,
        vec![
            focus(late, "a_flat_5_living"),
            scale(fast, TimeScale::X5),
            // Nach dem Laufende: kein Fehler, keine Wirkung.
            focus(SimTime::at(5, 0, 0), "bakery_shop"),
        ],
    );
    let report = run(&config(&scenario, NavMode::Grid), &registry).unwrap();
    let [first, second] = [0, 1].map(|day: usize| report.days[day].lod);
    println!("{first:?}\n{second:?}");
    assert_eq!(first.full_ticks, SimTime::TICKS_PER_HOUR);
    assert_eq!(second.full_ticks, 10 * SimTime::TICKS_PER_MINUTE);
    assert!(first.promotions > 0);
    assert_eq!(
        first.promotions + second.promotions,
        first.demotions + second.demotions
    );
    let csv = report.to_csv();
    for line in [
        "1,lod0_ticks,,7200".to_owned(),
        "2,lod0_ticks,,1200".to_owned(),
        format!("1,lod0_aufgestuft,,{}", first.promotions),
        format!("2,lod0_ausgewichen,,{}", second.sidesteps),
        format!("2,lod0_heimgegangen,,{}", second.sent_home),
        format!("1,lod0_wege,,{}", first.walks),
        "1,lod0_festhaenger,,0".to_owned(),
        "1,lod0_versetzt,,0".to_owned(),
    ] {
        assert!(csv.lines().any(|l| l == line), "{line} fehlt");
    }
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["days"][1]["lod"]["full_ticks"], 1_200);

    let plain = run(&config(&scenario, NavMode::Off), &registry).unwrap();
    assert!(plain.days.iter().all(|d| d.lod == LodMetrics::default()));
    assert!(!plain.to_csv().contains("lod0_"));
}

/// `--scenario` reiht die Intents ein. Der Runner sagt, wenn ein Fokus ohne
/// Navigation nichts bewirkt und wie viele Intents nach dem Laufende liegen.
#[test]
fn szenario_auf_der_kommandozeile() {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fokus.ron");
    let text = r#"Scenario(name: "Fokus", district: "mini", seed: 1, days: 1, intents: [
        Focus(at: "2 00:00", place: "bakery_shop"),
        Focus(at: "1 23:50", place: "a_flat_5_living"),
    ])"#;
    std::fs::write(&path, text).unwrap();
    let headless = |more: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_city_headless"))
            .arg("--content")
            .arg(content())
            .arg("--scenario")
            .arg(&path)
            .args(["--report", "csv"])
            .args(more)
            .output()
            .expect("city_headless startet");
        assert!(out.status.success(), "{out:?}");
        [out.stdout, out.stderr].map(|text| String::from_utf8(text).unwrap())
    };
    let late = "1 Intent(s) des Szenarios liegen nach dem Laufende";
    let [csv, stderr] = headless(&["--nav", "grid"]);
    assert!(csv.lines().any(|l| l == "1,lod0_ticks,,1200"), "{csv}");
    assert!(stderr.contains(late), "{stderr}");
    assert!(!stderr.contains("Warnung"), "{stderr}");
    let [csv, stderr] = headless(&[]);
    assert!(!csv.contains("lod0_"), "{csv}");
    assert!(stderr.contains(late), "{stderr}");
    assert!(
        stderr.contains("Fokus im Szenario ohne `--nav grid`"),
        "{stderr}"
    );
}

fn median(mut times: Vec<Duration>) -> [Duration; 3] {
    times.sort_unstable();
    [times[0], times[times.len() / 2], times[times.len() - 1]]
}

/// Rechenzeit (nur Ausgabe): der Tick, in dem 5× um 07:30 auf 1× wechselt und
/// alle Nahen auf einmal einen Körper bekommen, und die Dauerlast mit Fokus.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn wechseltick_perf() {
    let registry = registry();
    let start = SimTime::at(1, 7, 30);
    let world = |places: &[&str], nav| {
        let mut intents = vec![scale(SimTime(0), TimeScale::X5)];
        intents.extend(places.first().map(|place| focus(SimTime(0), place)));
        intents.push(scale(start, TimeScale::X1));
        let scenario = scenario(2, intents);
        let (mut sim, _) = build_world(&config(&scenario, nav), &registry).unwrap();
        // Zweiter Fokuspunkt: der Spieler.
        if let Some(second) = places.get(1) {
            let at = resolve_intents(&registry, DISTRICT, &[focus(start, second)]).unwrap();
            let Intent::SetFocus { position } = at[0].1 else {
                unreachable!();
            };
            let pose = Intent::PlayerPose {
                position,
                yaw: 0.0,
                pitch: 0.0,
            };
            sim.push_intent(start, pose).unwrap();
        }
        sim.run_until(start, true);
        sim
    };
    println!("Wechsel 5× → 1× um 07:30, je 20-mal: kleinster / Median / größter Tick");
    for places in [
        vec![],
        vec!["a_flat_5_living"],
        vec!["b_stairs_1"],
        vec!["c_stairs_0"],
        vec!["bakery_shop"],
        vec!["main_street_west"],
        vec!["a_flat_5_living", "b_stairs_1"],
        vec!["b_stairs_1", "c_stairs_0"],
    ] {
        let mut sim = world(&places, NavMode::Grid);
        let mut times = Vec::new();
        for _ in 0..20 {
            let clock = Instant::now();
            sim.step();
            times.push(clock.elapsed());
            // Ein Tick bei 5× nimmt allen den Körper wieder.
            sim.push_intent(sim.now(), Intent::SetTimeScale(TimeScale::X5))
                .unwrap();
            sim.step();
            sim.push_intent(sim.now(), Intent::SetTimeScale(TimeScale::X1))
                .unwrap();
        }
        let stats = sim.lod_stats();
        println!(
            "{places:?}: {:.2?}, im Mittel {:.1} aufgestuft, davon {:.1} unterwegs",
            median(times),
            stats.promotions as f64 / 20.0,
            stats.promoted_en_route as f64 / 20.0
        );
        assert_eq!(stats.promotions, stats.demotions);
        assert_eq!(stats.promotions > 0, !places.is_empty());
    }

    // Alle, die nicht unterwegs sind, ohne die Zuweisung.
    let agents = |sim: &SimWorld| -> Vec<_> {
        let index = sim.world().resource::<AgentIndex>();
        index.0.keys().copied().collect()
    };
    let mut raised = 0;
    let times = (0..20)
        .map(|_| {
            let mut sim = world(&[], NavMode::Grid);
            let ids = agents(&sim);
            let clock = Instant::now();
            raised = (ids.iter())
                .filter(|&&id| sim.set_full_for_test(id).is_ok())
                .count();
            clock.elapsed()
        })
        .collect();
    println!("{raised} Ruhende aufstufen: {:.2?}", median(times));

    println!("Je Tick von 07:30 bis 08:30: p50 / p99 / größter");
    for (what, places, nav) in [
        ("LOD 2", vec![], NavMode::Off),
        ("Fokus im Haus b", vec!["b_stairs_1"], NavMode::Grid),
        (
            "Fokus auf der Straße",
            vec!["main_street_west"],
            NavMode::Grid,
        ),
        (
            "Fokus und Spieler",
            vec!["b_stairs_1", "c_stairs_0"],
            NavMode::Grid,
        ),
    ] {
        let mut sim = world(&places, nav);
        let mut times: Vec<Duration> = (0..SimTime::TICKS_PER_HOUR)
            .map(|_| {
                let clock = Instant::now();
                sim.step();
                clock.elapsed()
            })
            .collect();
        times.sort_unstable();
        let q = |permille: usize| times[(times.len() - 1) * permille / 1000];
        println!("{what}: {:.1?} / {:.1?} / {:.2?}", q(500), q(990), q(1000));
    }
}
