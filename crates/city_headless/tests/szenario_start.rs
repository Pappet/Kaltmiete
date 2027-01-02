//! Einzug des Spielers mitten im Lauf (Notiz 0060) und die Vorlagen in
//! `scenarios/start/`.
//!
//! Die Läufe über alle Vorlagen sind mit `debug_assertions` ignoriert; CI führt sie im
//! Release aus:
//!   cargo test --release -p city_headless --test szenario_start

use city_content::{PlayerStartDef, Registry, ScenarioDef, content_checksum};
use city_core::{FlowCategory, Intent, Money, SimTime, Vec3};
use city_headless::perf::{TickMode, measure};
use city_headless::replay::replay;
use city_headless::save::{Targets, continue_run, load, run_saving, setup};
use city_headless::{NavMode, Report, RunConfig, build_world, run};
use city_save::file::Autosaves;
use city_save::game::SavedGame;
use city_save::replay::{REPLAY_FORMAT, ReplayEntry, ReplayHeader, ReplayWriter};
use city_sim::economy::AccountId;
use city_sim::player::MessageKind;
use city_sim::scheduler::AgentIndex;
use city_sim::{Location, ObjectIndex, ObjectState, PlaceIndex, Queues, SimWorld, object_id};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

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

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn template(name: &str) -> ScenarioDef {
    ScenarioDef::load(root().join(format!("scenarios/start/{name}.ron"))).unwrap()
}

fn applied(scenario: &ScenarioDef) -> Registry {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    registry
}

/// Die Welt beim Einzug.
fn world(scenario: &ScenarioDef) -> SimWorld {
    let config = RunConfig::from_scenario(scenario);
    build_world(&config, &applied(scenario)).unwrap().0
}

fn report(scenario: &ScenarioDef) -> Report {
    run(&RunConfig::from_scenario(scenario), &applied(scenario)).unwrap()
}

/// Tag 5 um 18:00, der Lauf endet nach Tag 6.
fn friday() -> ScenarioDef {
    template("tag_5_18_uhr")
}

fn without_player(scenario: &ScenarioDef) -> ScenarioDef {
    ScenarioDef {
        player: None,
        start: None,
        ..scenario.clone()
    }
}

fn hashes(report: &Report) -> Vec<&str> {
    report.days.iter().map(|d| d.hash.as_str()).collect()
}

/// Ein Knoten der mehrzeiligen Debug-Ausgabe: erste Zeile und alles, was tiefer
/// eingerückt darunter steht.
struct Node<'a> {
    head: &'a str,
    lines: &'a [&'a str],
}

fn nodes<'a>(lines: &'a [&'a str]) -> Vec<Node<'a>> {
    let depth = |line: &str| line.len() - line.trim_start().len();
    let Some(level) = lines.first().map(|l| depth(l)) else {
        return Vec::new();
    };
    // Schließende Klammern stehen so weit links wie der Kopf und gehören zu ihm.
    let closes = |line: &str| line.trim_start().starts_with(['}', ')', ']']);
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&i| depth(lines[i]) == level && !closes(lines[i]))
        .collect();
    let ends = starts.iter().skip(1).copied().chain([lines.len()]);
    let node = |(start, end): (usize, usize)| Node {
        head: lines[start].trim(),
        lines: &lines[start..end],
    };
    starts.iter().copied().zip(ends).map(node).collect()
}

/// Alles, worin sich zwei Zustände unterscheiden: `+pfad` nur in `b`, `-pfad` nur in `a`.
/// Ein geänderter Wert steht als beides da.
fn differences(a: &[&str], b: &[&str], path: &str, out: &mut Vec<String>) {
    let (mut left, mut right) = (nodes(a), nodes(b));
    let equal = |x: &Node, y: &Node| x.lines == y.lines;
    let same: Vec<bool> = left
        .iter()
        .map(|x| right.iter().any(|y| equal(x, y)))
        .collect();
    right.retain(|y| !left.iter().any(|x| equal(x, y)));
    let mut same = same.into_iter();
    left.retain(|_| !same.next().unwrap());
    let inner = |n: &Node| n.lines.len() > 2;
    for x in left {
        let twin = right.iter().position(|y| y.head == x.head && inner(y));
        if let Some(i) = twin.filter(|_| inner(&x)) {
            let y = right.remove(i);
            let path = format!("{path}/{}", x.head);
            differences(&x.lines[1..], &y.lines[1..], &path, out);
        } else {
            out.push(format!("-{path}/{}", x.head));
        }
    }
    out.extend(right.iter().map(|y| format!("+{path}/{}", y.head)));
}

/// Abnahme a: Bis zum Einzug ist jeder Hash der eines Laufs ohne Spieler, und mit ihm
/// kommen nur seine eigenen Dinge dazu. Kein Wert des Viertels ändert sich.
#[test]
fn nur_der_spieler_weicht_ab() {
    let scenario = friday();
    let at = scenario.start_time().unwrap().unwrap();
    let plain = without_player(&scenario);
    let (with, without) = (report(&scenario), report(&plain));
    assert_eq!(with.violations, []);
    assert_eq!(hashes(&with)[..4], hashes(&without)[..4]);
    assert_ne!(hashes(&with)[4], hashes(&without)[4]);
    let there: Vec<bool> = with.days.iter().map(|d| d.player.is_some()).collect();
    assert_eq!(there, [false, false, false, false, true, true]);

    // Der durchgehende Lauf rechnet jeden Tick, der Start springt.
    let mut quarter = world(&plain);
    quarter.run_until(at, false);
    let sim = world(&scenario);
    assert_eq!(sim.now(), at);
    let text = |sim: &SimWorld| format!("{:#?}", sim.snapshot());
    let (a, b) = (text(&quarter), text(&sim));
    let split = |text| str::lines(text).collect::<Vec<_>>();
    let mut found = Vec::new();
    differences(&split(&a), &split(&b), "", &mut found);
    // Sein Agent mit der ersten Weckzeit, sein Haushalt mit Kasse, Vertrag und Kaution,
    // sein Rückblick, ein Posten Vorrat (gezählt als Startbestand), und seine Wohnung kann jetzt
    // melden. Dazu die Jobs von heute am Schwarzen Brett mit einem Posten Kisten (gezählt als
    // Lieferung). Der Vergleich hält die zwei neuen Zähler für einen geänderten. Und abends
    // brennt zu Hause Licht (Notiz 0068).
    let ledger = "ledger: Ledger {/accounts: {";
    let items = "items: SavedItems {";
    let created = "counters: GoodsCounters {/created: {/(";
    let mut expected: Vec<String> = [
        "+wakes: [/(",
        "+households: Households(/{/HouseholdId(",
        &format!("+{ledger}/Household("),
        &format!("+{ledger}/RentDeposit("),
        "-ledger: Ledger {/recap: None,",
        "+ledger: Ledger {/recap: Some(",
        "+contracts: SavedContracts {/active: {/ContractId(",
        &format!("+{items}/posts: {{/ItemId("),
        &format!("+{items}/posts: {{/ItemId("),
        "-gigs: GigBoard {/day: None,",
        "+gigs: GigBoard {/day: Some(",
        "-gigs: GigBoard {/crates: None,",
        "+gigs: GigBoard {/crates: Some(",
        "-hand_lamps: HandLamps(/{},",
        "+hand_lamps: HandLamps(/{",
        &format!("-{items}/last_id: ,"),
        &format!("+{items}/last_id: ,"),
        &format!("+{items}/{created}"),
        &format!("-{items}/{created}/\"groceries\","),
        &format!("-{items}/{created}/Initial,"),
        &format!("+{items}/{created}/\"delivery_crate\","),
        &format!("+{items}/{created}/Delivery,"),
        "+defects: SavedDefects {/with_reporter: {/UnitKey(",
        "+agents: [/SavedAgent {",
    ]
    .iter()
    .map(|d| format!("{}/SimState {{/{}", &d[..1], &d[1..]))
    .collect();
    expected.sort();
    // Zahlen, etwa die letzte ID der Waren, hängen am Verlauf und nicht an der Aussage.
    let mut found: Vec<String> = found
        .iter()
        .map(|d| d.replace(|c: char| c.is_ascii_digit(), ""))
        .collect();
    found.sort();
    assert_eq!(found, expected);

    // Gegenprobe: Ist er seit Tick 0 da, weicht schon der erste Tag ab.
    let from_start = ScenarioDef {
        start: None,
        ..scenario
    };
    assert_ne!(hashes(&report(&from_start))[0], hashes(&without)[0]);
}

/// Abnahme b: gleiches Szenario, gleicher Hash; das Geld bleibt ab dem Start erhalten,
/// auch wenn die Konten mitten im Lauf entstehen.
#[test]
fn gleicher_start_gleicher_hash() {
    let scenario = friday();
    let (a, b) = (report(&scenario), report(&scenario));
    assert_eq!(hashes(&a), hashes(&b));
    assert_eq!(world(&scenario).state_hash(), world(&scenario).state_hash());
    // 250 € und die Kaution kamen dazu, protokolliert als Eröffnung.
    let plain = report(&without_player(&scenario));
    let (day5, before) = (&a.days[4].money, &plain.days[4].money);
    assert_eq!(day5.total - before.total, Money::from_euros(250 + 213));
}

/// Ein Lauf, der vor dem Einzug endet, sagt das. Ohne diese Prüfung liefe er still ohne
/// Spieler.
#[test]
fn lauf_endet_vor_dem_einzug() {
    let mut scenario = friday();
    scenario.days = 4;
    let error = run(&RunConfig::from_scenario(&scenario), &applied(&scenario)).unwrap_err();
    assert!(error.contains("erst an Tag 5"), "{error}");
}

/// Aufnahme mit spätem Start: Sie beginnt beim Einzug, das Nachspielen rechnet den
/// Vorlauf aus dem Kopf nach. Eine Zeile von davor ist ein Fehler, kein Rückwärtslauf.
#[test]
fn aufnahme_mit_spaetem_start() {
    let scenario = friday();
    let checksum = content_checksum(root().join("content")).unwrap();
    let mut sim = world(&scenario);
    let start = sim.now();
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(&scenario).unwrap(),
        content_checksum: checksum,
        load_agents: 0,
        nav: NavMode::Off.name().into(),
        start_tick: start.ticks(),
        save: None,
    };
    let pose = Intent::PlayerPose {
        position: Vec3::new(15.5, 1.65, -8.5),
        yaw: 0.0,
        pitch: 0.0,
    };
    let mut lines = vec![(start, ReplayEntry::Hash(sim.state_hash()))];
    sim.push_intent(start, pose.clone()).unwrap();
    lines.push((start, ReplayEntry::Intent(pose)));
    for minutes in [1, 30, 600] {
        let tick = start + minutes * SimTime::TICKS_PER_MINUTE;
        sim.run_until(tick, true);
        lines.push((tick, ReplayEntry::Hash(sim.state_hash())));
    }
    let played = |lines: &[(SimTime, ReplayEntry)]| {
        let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
        for (tick, entry) in lines {
            match entry {
                ReplayEntry::Intent(intent) => writer.intent(*tick, intent).unwrap(),
                ReplayEntry::Hash(hash) => writer.hash(*tick, *hash).unwrap(),
            }
        }
        let file = writer.finish().unwrap();
        let registry = Registry::load_dir(root().join("content")).unwrap();
        replay(file.as_slice(), registry, checksum)
    };
    let report = played(&lines).unwrap();
    assert_eq!((report.hashes, report.divergence), (4, None));
    lines.insert(0, (SimTime::at(1, 0, 0), ReplayEntry::Hash(0)));
    let error = played(&lines).unwrap_err();
    assert!(error.contains("vor dem Beginn"), "{error}");
}

/// Speichern: Vor dem Einzug entsteht kein Autosave, und jeder Stand danach läuft gleich
/// weiter. Ein Ort, den es im Content nicht mehr gibt, hält das Laden nicht auf: Der
/// Startwert steckt längst im Zustand.
#[test]
fn speicherstand_nach_spaetem_start() {
    let scenario = friday();
    let checksum = content_checksum(root().join("content")).unwrap();
    let dir = std::env::temp_dir().join(format!("szenario-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let targets = Targets {
        save: Some(dir.join("ende.kalt")),
        autosave: Some(dir.join("auto")),
    };
    let config = RunConfig::from_scenario(&scenario);
    let setup = setup(&scenario, NavMode::Off);
    let (full, unsaved) =
        run_saving(&config, &applied(&scenario), setup, checksum, targets).unwrap();
    assert_eq!(unsaved, None);
    let autosaves = Autosaves::new(dir.join("auto")).existing();
    assert_eq!(autosaves.len(), 1, "nur der von Tag 6");
    let read = |path: &Path| SavedGame::read(std::fs::File::open(path).unwrap()).unwrap();
    let (header, mut game) = read(&autosaves[0]);
    game.setup.scenario["player"]["place"] = "abgerissen".into();
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    let loaded = load(header, game, &mut registry, checksum).unwrap();
    assert!(loaded.sim.player().is_some() && loaded.same_hash);
    let (days, _) = continue_run(loaded, 6, checksum, Targets::default()).unwrap();
    assert_eq!(days.last().unwrap().hash, full.days[5].hash);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Das Terminal nennt je Spieltag den Stand des Vorlaufs und den Einzug; stdout bleibt
/// für Maschinen.
#[test]
fn vorlauf_im_terminal() {
    let out = Command::new(env!("CARGO_BIN_EXE_city_headless"))
        .current_dir(root())
        .args(["--scenario", "scenarios/start/kalte_wohnung.ron"])
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{stderr}");
    for line in [
        "Vorlauf: Tag 1 von 3 fertig",
        "Vorlauf: Tag 2 von 3 fertig",
        "Vorlauf fertig: Der Spieler beginnt an Tag 3 um 19:00",
    ] {
        assert!(stderr.contains(line), "{line}: {stderr}");
    }
    assert!(stdout.lines().count() == 4 && stdout.lines().all(|l| l.starts_with('{')));
}

/// Jede Vorlage zeigt die Lage, nach der sie heißt.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn lagen_der_vorlagen() {
    let files = std::fs::read_dir(root().join("scenarios/start")).unwrap();
    let files = files.map(|f| f.unwrap().file_name().into_string().unwrap());
    let listed = TEMPLATES.map(|name| format!("{name}.ron"));
    assert_eq!(files.collect::<BTreeSet<_>>(), BTreeSet::from(listed));

    let place = |sim: &SimWorld| {
        let entity = sim.world().resource::<AgentIndex>().0[&sim.player().unwrap()];
        let place = sim.world().get::<Location>(entity).unwrap().place;
        let index = sim.world().resource::<PlaceIndex>();
        index.meta(place).unwrap().key.clone()
    };
    // Neues Spiel: dieselben Bedürfnisse wie bisher, als er seit Mitternacht da war.
    let scenario = template("neues_spiel");
    let sim = world(&scenario);
    let start = scenario.start_time().unwrap().unwrap();
    assert_eq!(start, SimTime::at(0, 7, 0));
    assert_eq!(sim.player_funds(), Some(Money::from_euros(250)));
    let mut old = world(&ScenarioDef {
        player: Some(PlayerStartDef::default()),
        start: None,
        ..scenario
    });
    old.run_until(start, true);
    let (new, old) = (sim.player_needs().unwrap(), old.player_needs().unwrap());
    for (id, value) in &old.values {
        assert!((new.values[id] - value).abs() < 0.05, "{id}: {value}");
    }

    let sim = world(&template("schichtbeginn"));
    assert_eq!(place(&sim), "sidewalk_d");
    let job = sim.player_job().unwrap();
    assert_eq!(job.start, SimTime::at(1, 7, 0));

    let sim = world(&template("bewerbung"));
    assert_eq!(place(&sim), "bakery_shop");
    assert!(sim.player_job().is_none());
    let options = sim.player_options(object_id("mini", "bakery_counter_1"));
    assert!(options.iter().any(|o| o.interaction == "job.apply"));

    // Beide Jobs hängen aus und lassen sich sofort annehmen.
    let sim = world(&template("kistenjob"));
    assert_eq!(place(&sim), "community_hall");
    let board = sim.player_options(object_id("mini", "community_board"));
    assert_eq!(board.len(), 2);
    assert!(board.iter().all(|o| o.blocked.is_none()), "{board:?}");

    // Die Kneipe hat offen, es ist etwas los, und für ihn ist noch Platz.
    let sim = world(&template("kneipe"));
    assert_eq!(place(&sim), "sidewalk_b");
    let (mut free, mut taken) = (0, 0);
    for chair in 1..=10 {
        let chair = object_id("mini", &format!("pub_chair_{chair}"));
        let state = sim.world().resource::<ObjectIndex>().0[&chair];
        let state = sim.world().get::<ObjectState>(state).unwrap();
        match state.occupied_slots.is_empty() {
            true => free += 1,
            false => taken += 1,
        }
    }
    assert!(taken >= 3 && free >= 2, "{taken} besetzt, {free} frei");
    let bar = sim.player_options(object_id("mini", "pub_tap_1"));
    let bar = bar.iter().filter(|o| !o.staff_only);
    assert_eq!(bar.count(), 5);

    // Das Angebot hängt nach dem ersten 5-Minuten-Takt und lässt sich sofort annehmen.
    let mut sim = world(&template("makler"));
    assert_eq!(place(&sim), "agency_office");
    sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
    let board = sim.player_options(object_id("mini", "agency_board"));
    assert_eq!(board.len(), 1);
    assert_eq!(board[0].blocked, None);

    let mut sim = world(&template("kasse_mit_schlange"));
    assert_eq!(place(&sim), "bakery_shop");
    let queue = object_id("mini", "bakery_queue_1");
    let mut waiting = Vec::new();
    for _ in 0..10 {
        waiting.push(sim.world().resource::<Queues>().len(queue));
        sim.run_until(sim.now() + 20, true);
    }
    // Gleich beim Einzug steht jemand an, dann noch einer, und das eine Weile.
    assert!(
        waiting[0] > 0 && waiting.contains(&2) && waiting[8] > 0,
        "{waiting:?}"
    );

    let mut sim = world(&template("zahltag"));
    sim.run_until(SimTime::at(7, 8, 1), true);
    let funds = Money::from_euros(250 + 150) - Money(12_425);
    assert_eq!(sim.player_funds(), Some(funds));

    let sim = world(&template("kalte_wohnung"));
    let flat = sim.room_climate().apartment_temperature("mini/a_flat_2");
    assert!(flat.is_some_and(|t| t < 8.0), "{flat:?}");
    let defect = |m: &MessageKind| matches!(m, MessageKind::Defect { .. });
    assert!(sim.player_messages().any(|m| defect(&m.kind)));

    let mut sim = world(&template("tag_vor_der_raeumung"));
    let rent = sim.player_rent().unwrap();
    assert_eq!(rent.arrears, Money(37_896));
    let notice = |m: &MessageKind| matches!(m, MessageKind::Termination { .. });
    assert!(sim.player_messages().any(|m| notice(&m.kind)));
    sim.run_until(SimTime::at(28, 8, 0) + 1, true);
    // Geräumt lebt er ohne Wohnung weiter (Issue #171).
    assert!(sim.player_rent().is_none() && sim.player_homeless());
}

/// Abnahme d: Jede Vorlage läuft bis zum Ende des Tags nach dem Einzug, gleich in zwei
/// Läufen, mit Raster-Navigation und ohne, und auch mit Autopilot ohne Verstoß.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn vorlagen_laufen_einen_tag() {
    for name in TEMPLATES {
        let mut scenario = template(name);
        let start = scenario.start_time().unwrap().unwrap();
        assert_eq!(scenario.days, start.day() + 2, "{name}: ein ganzer Tag");
        let first = report(&scenario);
        assert_eq!(first.violations, [], "{name}");
        let grid = RunConfig {
            nav: NavMode::Grid,
            ..RunConfig::from_scenario(&scenario)
        };
        let second = run(&grid, &applied(&scenario)).unwrap();
        assert_eq!(hashes(&first), hashes(&second), "{name}");
        scenario.player.as_mut().unwrap().autopilot = true;
        let auto = report(&scenario);
        assert_eq!(auto.violations, [], "{name} mit Autopilot");
        assert_ne!(hashes(&first), hashes(&auto), "{name}");
    }
}

/// Der Report nennt seinen Haushalt ab dem Einzug mit der Wohnung, nicht mit der ID.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn report_nennt_seine_wohnung() {
    let report = report(&friday());
    let home = "mini/a_flat_2";
    for metrics in &report.days {
        let (day, pantry) = (metrics.day, &metrics.household.pantry);
        assert_eq!(pantry.contains_key(home), day >= 5, "Tag {day}");
        let raw: Vec<_> = pantry.keys().filter(|k| k.contains('#')).collect();
        assert_eq!(raw, Vec::<&String>::new(), "Tag {day}");
    }
}

/// Beide Messmodi rechnen, was der Report rechnet, und messen am Tag des Einzugs auch
/// die Stunden davor.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn messung_mit_spaetem_start() {
    let scenario = template("schichtbeginn");
    let expected = report(&scenario);
    let registry = applied(&scenario);
    let config = RunConfig::from_scenario(&scenario);
    for mode in [TickMode::Days, TickMode::Ticks] {
        let perf = measure(&config, &registry, mode, Duration::from_millis(8)).unwrap();
        assert!(perf.run_up_ms.is_some());
        let days: Vec<_> = (perf.days.iter())
            .map(|d| (&*d.hash, d.schedule_runs))
            .collect();
        let runs = expected.days.iter().map(|d| (&*d.hash, d.schedule_runs));
        assert_eq!(days, runs.collect::<Vec<_>>(), "{mode:?}");
        // Einzug an Tag 2 um 06:50.
        if let Some(ticks) = &perf.days[1].ticks {
            assert!(ticks.hour_max_us.iter().all(|&us| us > 0.0), "{ticks:?}");
        }
    }
}

/// `eigenes_haus` (Notiz 0098): Gekauft ist über den Weg des Aushangs, also mit Anzahlung,
/// Nebenkosten, Raten und Post. C3 lässt sich gleich inserieren, und wer am Dienstag oder danach
/// eine Zusage bekommt, zieht am Montag ein. Das Geld reicht für die erste Rate.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn eigenes_haus_bis_zum_einzug() {
    const FLAT: &str = "mini/c_flat_3";
    let mut sim = world(&template("eigenes_haus"));
    let house = sim.player_house().expect("das Haus gehört ihm");
    assert_eq!(house.building, "mini/house_c");
    assert_eq!((house.since, house.debt), (sim.now(), Money(300_000)));
    assert_eq!(sim.player_funds(), Some(Money(300_000 - 132_000)));
    let fees = sim.ledger().outflow(FlowCategory::ClosingCosts);
    assert_eq!(fees, Money(32_000));
    let bought = |m: &MessageKind| matches!(m, MessageKind::HouseBought { .. });
    assert_eq!(sim.player_messages().filter(|m| bought(&m.kind)).count(), 1);
    assert_eq!(sim.house_offer(), None, "am Aushang hängt nichts mehr");
    assert_eq!(sim.player_tenants().len(), 2);
    let empty = |sim: &SimWorld| {
        let flats = sim.player_flats().into_iter();
        let empty = flats.filter(|f| f.contract.is_none()).map(|f| f.unit);
        empty.collect::<Vec<_>>()
    };
    assert_eq!(empty(&sim), [FLAT]);

    let unit = FLAT.to_owned();
    sim.push_intent(sim.now(), Intent::AdvertiseFlat { unit, on: true })
        .unwrap();
    let move_in = SimTime::at(7, 18, 0);
    let mut days = (1..7).map(|day| SimTime::at(day, 10, 5));
    let applicant = loop {
        let at = days.next().expect("bis Sonntag kann jemand zahlen");
        sim.run_until(at, true);
        let all = sim.player_applicants();
        let able = all.iter().filter(|a| a.can_pay).count();
        println!(
            "Tag {}: {} Bewerber, {able} zahlen",
            at.day() + 1,
            all.len()
        );
        if let Some(one) = all.into_iter().find(|a| a.can_pay) {
            break one.number;
        }
    };
    let accept = Intent::AnswerApplicant {
        applicant,
        accept: true,
    };
    sim.push_intent(sim.now(), accept).unwrap();
    sim.run_until(SimTime(move_in.ticks() - 1), true);
    assert_eq!(empty(&sim), [FLAT]);
    sim.run_until(move_in + 1, true);
    assert!(empty(&sim).is_empty());
    let me = AccountId::Household(sim.player_household().unwrap());
    let contracts = sim.contracts().active.values();
    let tenant = contracts.into_iter().find(|c| c.unit.0 == FLAT).unwrap();
    assert_eq!((tenant.start, &tenant.landlord), (move_in, &me));
    let house = sim.player_house().unwrap();
    assert_eq!((house.debt, house.open()), (Money(290_000), Money::ZERO));
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}
