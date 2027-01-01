//! Der Zufallsspieler (Issue #176): spielt wahllos, aber nachstellbar, und prüft nach jedem
//! Schritt, was immer gelten muss.
//!
//! Der Autopilot verhält sich vernünftig. Ein Mensch bricht mitten im Bezahlen ab, lädt im
//! Schlaf, geht mit voller Tasche zur falschen Kasse und kündigt am ersten Tag. Das tut er
//! hier ([`player`]), nur über Intents, wie sie die Ansicht schickt.
//!
//! | Geprüft | wann |
//! | --- | --- |
//! | kein Absturz, Geld, Ware, Pfand, Bedürfnisse, kein Hängen, auf jede Wahl eine Antwort | nach jedem Schritt |
//! | Laden ergibt denselben Hash, danach geht es mit der geladenen Welt weiter | an zufälligen Stellen |
//! | Nachspielen ohne das Laden hat unterwegs dieselben Hashes | am Ende |
//! | die Erwartungen für die Bewohner aus `testspieler.ron` | am Ende |
//! | keine Sackgasse, von Hand und im Autopilot ([`way_out`]) | am Ende |
//!
//! Ein Fund wird gekürzt und steht mit seinen Eingaben in der Fehlermeldung. Lange Suche, zum
//! Beispiel 200 Seeds zu je drei Tagen ab dem Tag vor der Räumung:
//!
//! ```text
//! ZUFALL_SEEDS=1-200 ZUFALL_TAGE=3 ZUFALL_VORLAGE=tag_vor_der_raeumung cargo test --release \
//!   -p city_headless --test zufallsspieler -- --ignored --nocapture
//! ```
//!
//! `ZUFALL_VORLAGE` ist eine Datei aus `scenarios/start/` `vertretung` oder `ratennot`, ohne
//! sie sind es alle.
//! `ZUFALL_NAV=grid` rechnet mit Körpern in LOD 0 wie das Spiel. Der Seed gilt dem Spieler, das
//! Viertel bleibt das der Vorlage.

mod game;
mod player;
mod way_out;

use city_content::{Expectation, ObjectOverride, PlayerStartDef, ScenarioDef};
use city_headless::NavMode;
use game::{Game, Sabotage, Start, Step, root, shrink};
use player::Player;
use std::collections::BTreeMap;

/// Eine Lage, die in keiner Vorlage vorkommt: Am Sonntag, Tag 21, sind beide Verkäufer des
/// Kiosks weggezogen, und am Brett hängt die Vertretung für Montag (Notiz 0094).
const SUBSTITUTE: &str = "vertretung";

/// Wie `makler`, aber mit einer Rate, die er kaum zahlen kann: Sonst fällt nie eine aus, und das
/// Haus geht nie zurück (Notiz 0093).
const STRAPPED: &str = "ratennot";

fn start(template: &str, nav: NavMode) -> Start {
    let scenario = if template == SUBSTITUTE {
        let path = root().join("scenarios/vertretung_28_tage.ron");
        ScenarioDef {
            start: Some("21 10:00".into()),
            player: Some(PlayerStartDef {
                place: Some("community_hall".into()),
                ..PlayerStartDef::default()
            }),
            ..ScenarioDef::load(path).unwrap()
        }
    } else {
        let file = if template == STRAPPED {
            "makler"
        } else {
            template
        };
        let path = root().join(format!("scenarios/start/{file}.ron"));
        let mut scenario = ScenarioDef::load(path).unwrap();
        if file == "makler" {
            // Im Haus, das er kaufen kann, ist gleich etwas zu entscheiden (Notiz 0097).
            for object in ["c_flat_1_radiator", "c_flat_2_stove", "c_flat_3_bed_1"] {
                let broken = ObjectOverride {
                    broken: Some(true),
                    ..ObjectOverride::default()
                };
                scenario.objects.insert(object.into(), broken);
            }
        }
        scenario
    };
    Start {
        scenario,
        nav,
        sabotage: None,
        high_rate: template == STRAPPED,
    }
}

fn templates() -> Vec<String> {
    let files = std::fs::read_dir(root().join("scenarios/start")).unwrap();
    let paths = files.map(|f| f.unwrap().path());
    let mut names: Vec<String> = paths
        .filter(|p| p.extension().is_some_and(|e| e == "ron"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    names.extend([SUBSTITUTE, STRAPPED].map(str::to_owned));
    names.sort_unstable();
    names
}

/// Was für die Bewohner gilt, auch neben einem Spieler, der Unsinn macht: die Erwartungen aus
/// `testspieler.ron` ohne die für den Spieler.
fn for_residents(scenario: &ScenarioDef) -> Vec<Expectation> {
    let path = root().join("scenarios/testspieler.ron");
    let mut all = ScenarioDef::load(path).unwrap().expectations;
    all.retain(|e| {
        !matches!(
            e,
            Expectation::PlayerSurvives { .. }
                | Expectation::PlayerRentOnTime { .. }
                | Expectation::PlayerLivesOnWork { .. }
        )
    });
    assert!(all.len() >= 7, "{all:?}");
    for e in &mut all {
        if let Expectation::OpeningTime { max_delay_minutes } = e
            && scenario.owners.contains_key("landlord_b")
        {
            // Nimmt er die Vertretung an und kommt nicht, wartet der Kiosk 30 Minuten, und die
            // Aushilfe kommt eine Stunde danach (Notiz 0094). Dazu der Weg.
            *max_delay_minutes = 100;
        }
    }
    all
}

type Check = fn(&mut Game) -> Result<(), String>;

/// Was erst am Ende eines Spiels geprüft wird.
const AT_END: [Check; 3] = [
    Game::replays,
    |game| game.meets(&for_residents(&game.start.scenario)),
    way_out::check,
];

/// Dieselben Schritte noch einmal, am Ende nur mit der Prüfung `last`.
fn again(start: &Start, steps: &[Step], last: Option<usize>) -> Result<(), String> {
    let mut game = Game::new(start);
    for step in steps {
        game.apply(step.clone())?;
    }
    last.map_or(Ok(()), |i| AT_END[i](&mut game))
}

/// Fehlermeldung ohne Zeiten und Zahlen: Beim Kürzen soll es derselbe Fehler bleiben.
fn kind(error: &str) -> String {
    let words = error.split_whitespace();
    let plain = words.filter(|w| !w.contains(|c: char| c.is_ascii_digit()) && !w.contains("day,"));
    plain.collect::<Vec<_>>().join(" ")
}

/// Ein Fund mit dem kürzesten Weg dorthin.
struct Found {
    error: String,
    steps: Vec<Step>,
}

/// Spielt `days` angefangene Spieltage. Liefert auch, was er wie oft tat.
fn play(start: &Start, seed: u64, days: u64) -> (BTreeMap<String, u64>, Result<(), Found>) {
    let mut game = Game::new(start);
    let mut player = Player::new(seed, &game);
    let end = city_core::SimTime::at(game.sim.now().day() + days, 0, 0);
    let mut result = player.play(&mut game, end).map_err(|e| (e, None));
    for (i, check) in AT_END.iter().enumerate() {
        result = result.and_then(|()| check(&mut game).map_err(|e| (e, Some(i))));
    }
    let found = result.map_err(|(error, last)| {
        let same = |steps: &[Step]| {
            let result = again(start, steps, last);
            result.is_err_and(|e| kind(&e) == kind(&error))
        };
        let steps = shrink(&game.steps, same);
        Found { error, steps }
    });
    (player.done, found)
}

fn must_hold(template: &str, nav: NavMode, seed: u64, days: u64) -> BTreeMap<String, u64> {
    let (done, result) = play(&start(template, nav), seed, days);
    if let Err(Found { error, steps }) = result {
        let steps: String = steps.iter().map(|s| format!("  {s:?}\n")).collect();
        panic!("{template}, Seed {seed}, {days} Tage: {error}\nKürzester Weg:\n{steps}");
    }
    done
}

/// Die Auswahl für die CI, auch mit `debug_assert`. Am Ende steht, dass er genug Verschiedenes
/// tat, sonst prüfte der Lauf nichts.
#[test]
fn kurze_auswahl() {
    let mut all: BTreeMap<String, u64> = BTreeMap::new();
    let games = [
        ("neues_spiel", 1),
        ("schichtbeginn", 3),
        ("neues_spiel", 2),
        ("kistenjob", 4),
    ];
    // Ohne Optimierung reicht die Hälfte: Die CI rechnet beides.
    let games = &games[..if cfg!(debug_assertions) { 2 } else { 4 }];
    for &(template, seed) in games {
        for (what, n) in must_hold(template, NavMode::Off, seed, 1) {
            *all.entry(what).or_default() += n;
        }
    }
    println!("{all:#?}");
    for what in [
        "speichern und laden",
        "abbrechen",
        "Autopilot an",
        "Zeitraffer",
    ] {
        assert!(all.contains_key(what), "nie: {what}");
    }
    // Eingerückt steht, was er begann; mit Doppelpunkt, was nicht ging.
    let begun = all
        .keys()
        .filter(|k| k.starts_with("  ") && !k.contains(':'));
    let begun = begun.count();
    assert!(begun >= 12, "nur {begun} verschiedene Tätigkeiten");
}

/// Mit Körpern in LOD 0, wie im Spiel.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn mit_koerpern() {
    must_hold("bewerbung", NavMode::Grid, 5, 1);
}

/// Die lange Suche, siehe oben.
#[test]
#[ignore = "lange Suche von Hand"]
fn lange_suche() {
    let var = |name: &str| std::env::var(name).ok();
    let seeds = var("ZUFALL_SEEDS").unwrap_or("1-10".into());
    let (first, last) = seeds.split_once('-').expect("ZUFALL_SEEDS=von-bis");
    let (first, last): (u64, u64) = (first.parse().unwrap(), last.parse().unwrap());
    let days = var("ZUFALL_TAGE").map_or(2, |n| n.parse().unwrap());
    let nav = var("ZUFALL_NAV").map_or(NavMode::Off, |n| NavMode::from_name(&n).unwrap());
    let mut failed = 0;
    let mut all: BTreeMap<String, u64> = BTreeMap::new();
    for template in var("ZUFALL_VORLAGE").map_or_else(templates, |t| vec![t]) {
        for seed in first..=last {
            let (done, result) = play(&start(&template, nav), seed, days);
            for (what, n) in done {
                *all.entry(what).or_default() += n;
            }
            match result {
                Ok(()) => println!("{template}, Seed {seed}: gut"),
                Err(Found { error, steps }) => {
                    failed += 1;
                    println!("{template}, Seed {seed}: {error}");
                    steps.iter().for_each(|s| println!("  {s:?}"));
                }
            }
        }
    }
    println!("{all:#?}");
    assert_eq!(failed, 0, "{failed} Funde");
}

/// Die Suche findet eingebaute Fehler und kürzt sie auf das, worauf es ankommt.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Build (Laufzeit)")]
fn findet_eingebaute_fehler() {
    for (sabotage, error, most) in [
        (Sabotage::CentOnAbort, "Geld: Lücke 0,01 €", 2),
        (Sabotage::LoseAutopilot, "Nachspielen weicht ab", 8),
        (Sabotage::NoFood, "hunger", 2),
    ] {
        let start = Start {
            sabotage: Some(sabotage),
            ..start("neues_spiel", NavMode::Off)
        };
        // Nicht in jedem Spiel kommt vor, was der Fehler braucht.
        let found = (1..=10).find_map(|seed| play(&start, seed, 1).1.err());
        let found = found.unwrap_or_else(|| panic!("{sabotage:?} bleibt verborgen"));
        println!("{sabotage:?}: {}\n{:#?}", found.error, found.steps);
        assert!(found.error.contains(error), "{sabotage:?}: {}", found.error);
        assert!(found.steps.len() <= most, "{sabotage:?}: {:?}", found.steps);
    }
}
