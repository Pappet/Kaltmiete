//! Rundreise durch den Speicherstand in allen Szenarien (Notiz 0051).
//!
//! Ein ununterbrochener Lauf legt an vielen Zeitpunkten seinen Stand ab. Von
//! jedem wird geladen und bis zum nächsten gerechnet; dort müssen die
//! geschriebenen Bytes gleich sein. Das ist strenger als der Zustands-Hash, der
//! nicht alles enthält, wovon der Verlauf abhängt. Einzelne Stände laufen bis zum
//! Ende durch.
//!
//! Lange Läufe sind mit `debug_assertions` ignoriert; CI führt sie im Release aus:
//!   cargo test --release -p city_headless --test speicherstand

use city_content::{Registry, ScenarioDef, content_checksum};
use city_core::{AgentId, ItemId, SimTime};
use city_headless::save::{Loaded, load, setup};
use city_headless::{NavMode, RunConfig, build_world};
use city_save::game::SavedGame;
use city_sim::business::{Businesses, WindowPhase};
use city_sim::craft::JobStatus;
use city_sim::events::{Calls, Inbox, Interrupted};
use city_sim::maintenance::MaintenanceEventKind as Repair;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AccountId, Body, CurrentTask, Households, ItemLocation, ItemStatus, Items, Joints, LoadReport,
    PlaceIndex, Role, SickLeave, SimWorld, StatusEffects, TaskPenalties, TaskPhase, object_id,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registry() -> Registry {
    Registry::load_dir(root().join("content")).unwrap()
}

/// Ein Szenario mit allem, was ein Laden braucht.
struct Case {
    scenario: ScenarioDef,
    nav: NavMode,
    checksum: u64,
    /// Untätige gehen in ihrer Freizeit weg (Notiz 0067). Ohne sie steht zum Ladenschluss
    /// öfter noch Kundschaft herum.
    leisure: bool,
    /// Brot für zu Hause lockt mehr als sonst. Nur `shop.buy_bread` hat einen Untertask, und
    /// sonst kauft nur etwa einmal am Tag jemand Brot.
    bread: bool,
}

impl Case {
    fn new(scenario: ScenarioDef) -> Self {
        // Fokus wirkt nur mit Navigation.
        let nav = if scenario.intents.is_empty() {
            NavMode::Off
        } else {
            NavMode::Grid
        };
        Self {
            scenario,
            nav,
            checksum: content_checksum(root().join("content")).unwrap(),
            leisure: true,
            bread: false,
        }
    }

    fn registry(&self) -> Registry {
        let mut registry = registry();
        if !self.leisure {
            registry.balance.pastime = Default::default();
        }
        if self.bread {
            let task = registry.tasks.get_mut("shop.buy_bread").unwrap();
            task.advertises.insert("hunger".into(), 80);
        }
        registry
    }

    fn file(name: &str) -> Self {
        let path = root().join("scenarios").join(name);
        Self::new(ScenarioDef::load(path).unwrap())
    }

    fn start(&self) -> SimWorld {
        let mut registry = self.registry();
        self.scenario.apply(&mut registry).unwrap();
        let config = RunConfig {
            nav: self.nav,
            ..RunConfig::from_scenario(&self.scenario)
        };
        build_world(&config, &registry).unwrap().0
    }

    fn save(&self, sim: &mut SimWorld) -> Vec<u8> {
        let setup = setup(&self.scenario, self.nav);
        let (header, game) = SavedGame::capture(sim, setup, self.checksum);
        let mut bytes = Vec::new();
        game.write(&header, &mut bytes).unwrap();
        bytes
    }

    /// Lädt aus Bytes; ohne Änderung am Content gibt es nichts zu berichten.
    fn load(&self, bytes: &[u8]) -> SimWorld {
        let (header, game) = SavedGame::read(bytes).unwrap();
        let Loaded {
            sim,
            report,
            same_content,
            same_hash,
            scenario,
            ..
        } = load(header, game, &mut self.registry(), self.checksum).unwrap();
        assert_eq!(report, LoadReport::default());
        assert_eq!(scenario.expectations, self.scenario.expectations);
        assert!(
            same_content && same_hash,
            "Hash nach dem Laden bei {}",
            sim.now()
        );
        sim
    }

    /// Rechnet `sim` bis `points` und hält an jedem den Stand fest.
    fn record(&self, sim: &mut SimWorld, points: &[SimTime], fast: bool) -> Vec<Vec<u8>> {
        let mut record = |&t| {
            sim.run_until(t, fast);
            self.save(sim)
        };
        points.iter().map(&mut record).collect()
    }

    /// Kette: von jedem Stand zum nächsten. `fast` gilt für die geladenen Läufe.
    fn check_chain(&self, points: &[SimTime], saves: &[Vec<u8>], fast: bool) {
        for (i, pair) in saves.windows(2).enumerate() {
            let (from, to) = (points[i], points[i + 1]);
            let mut sim = self.load(&pair[0]);
            assert_eq!(sim.now(), from);
            sim.run_until(to, fast);
            assert!(
                self.save(&mut sim) == pair[1],
                "Stand von {from}, Bytes bei {to}"
            );
        }
    }
}

/// Zeitpunkte bis zum Ende von Tag `days`, nie auf einem periodischen Takt.
fn crooked_points(start: SimTime, days: u64, minutes: u64) -> Vec<SimTime> {
    let step = minutes * SimTime::TICKS_PER_MINUTE + 7;
    let end = SimTime::at(days, 0, 0);
    let mut points: Vec<_> = (0..)
        .map(|i| start + i * step)
        .take_while(|&t| t < end)
        .collect();
    points.push(end);
    points
}

/// Ein Szenario über seine ganze Dauer. Ohne `through` nur die Kette.
fn check_scenario(name: &str, minutes: u64, through: bool) {
    let case = Case::file(name);
    // Zieht der Spieler später ein, gibt es davor keine Stände.
    let mut straight = case.start();
    let points = crooked_points(straight.now(), case.scenario.days, minutes);
    let saves = case.record(&mut straight, &points, true);
    case.check_chain(&points, &saves, true);
    // Status-Effekte (Issue #57), für die das Szenario in dieser Kette steht.
    let expected: &[&str] = match name {
        "heizung_startwohnung.ron" => &["Kältezähler", "Erkältung"],
        "heizungsausfall.ron" => &["Kältezähler", "Erkältung", "Krankmeldung"],
        "spieler_8_tage.ron" => &["Erschöpfung"],
        // Notiz 0094: eingeteilt oder in der Schicht, und nach dem Auszug des Personals.
        "vertretung_28_tage.ron" => &["Vertretung", "verwaister Betrieb"],
        _ => &[],
    };
    for lage in expected {
        let there = |save: &Vec<u8>| situations(&case.load(save), &[]).contains(lage);
        assert!(saves.iter().any(there), "{name}: nie `{lage}`");
    }
    if !through {
        return;
    }
    // Bis zum Ende durch: Ein falscher Index wirkt vielleicht erst später.
    let last = saves.last().unwrap();
    for i in [1, points.len() / 2] {
        let mut sim = case.load(&saves[i]);
        sim.run_until(*points.last().unwrap(), true);
        assert!(
            case.save(&mut sim) == *last,
            "{name}: Stand von {}",
            points[i]
        );
    }
    // Der Lauf selbst bleibt vom Speichern unberührt.
    let mut unsaved = case.start();
    unsaved.run_until(*points.last().unwrap(), true);
    assert_eq!(unsaved.state_hash(), straight.state_hash(), "{name}");
}

macro_rules! scenarios {
    ($($test:ident: $file:literal, $minutes:literal, $through:literal;)*) => {
        $(
            #[test]
            #[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
            fn $test() {
                check_scenario($file, $minutes, $through);
            }
        )*

        /// Ein neues Szenario kommt hier dazu.
        #[test]
        fn every_scenario_is_listed() {
            let listed = BTreeSet::from([$($file.to_owned()),*]);
            let names = |folder: &str| {
                let files = std::fs::read_dir(root().join("scenarios").join(folder)).unwrap();
                let names = files.map(|f| f.unwrap().file_name().into_string().unwrap());
                let names = names.filter(|n| n.ends_with(".ron"));
                names.map(|n| format!("{folder}{n}")).collect::<Vec<_>>()
            };
            let present = [names(""), names("start/")].concat();
            assert_eq!(listed, present.into_iter().collect::<BTreeSet<_>>());
        }
    };
}

scenarios! {
    aushilfe_8_tage: "aushilfe_8_tage.ron", 97, true;
    autopilot_8_tage: "autopilot_8_tage.ron", 97, true;
    baeckerei_ohne_personal: "baeckerei_ohne_personal.ron", 47, true;
    balance_mvp_29_tage: "balance_mvp_29_tage.ron", 97, true;
    behobener_mangel: "behobener_mangel.ron", 97, true;
    figuren_taetigkeiten: "figuren_taetigkeiten.ron", 47, true;
    gelegenheitsjobs_8_tage: "gelegenheitsjobs_8_tage.ron", 97, true;
    gepflegtes_haus: "gepflegtes_haus.ron", 2_503, false;
    hauskauf_29_tage: "hauskauf_29_tage.ron", 97, true;
    heizung_reparatur: "heizung_reparatur.ron", 47, true;
    heizung_startwohnung: "heizung_startwohnung.ron", 47, true;
    heizungsausfall: "heizungsausfall.ron", 47, true;
    kneipe_28_tage: "kneipe_28_tage.ron", 1_111, false;
    last_300: "last_300.ron", 1_111, false;
    lod0_3_tage: "lod0_3_tage.ron", 47, true;
    maengel_14_tage: "maengel_14_tage.ron", 97, true;
    maengel_7_tage: "maengel_7_tage.ron", 97, true;
    mieter_zum_vermieter_36_tage: "mieter_zum_vermieter_36_tage.ron", 307, true;
    mini_14_tage: "mini_14_tage.ron", 97, true;
    mini_56_tage: "mini_56_tage.ron", 2_503, false;
    mini_56_tage_gebraucht: "mini_56_tage_gebraucht.ron", 2_503, true;
    mini_7_tage: "mini_7_tage.ron", 47, true;
    raeumung_spieler: "raeumung_spieler.ron", 1_111, false;
    spieler_8_tage: "spieler_8_tage.ron", 97, true;
    ohne_geld_14_tage: "ohne_geld_14_tage.ron", 97, true;
    pfand_7_tage: "pfand_7_tage.ron", 47, true;
    pfand_spieler: "pfand_spieler.ron", 47, true;
    testspieler: "testspieler.ron", 97, true;
    vernachlaessigtes_haus: "vernachlaessigtes_haus.ron", 2_503, true;
    vernachlaessigter_mangel: "vernachlaessigter_mangel.ron", 97, true;
    vermietung_29_tage: "vermietung_29_tage.ron", 97, true;
    vertretung_28_tage: "vertretung_28_tage.ron", 211, true;
    wasserhahn_baeckerei: "wasserhahn_baeckerei.ron", 47, true;
    zahlungsunfaehiger_mieter: "zahlungsunfaehiger_mieter.ron", 97, true;
    start_bewerbung: "start/bewerbung.ron", 47, true;
    start_eigenes_haus: "start/eigenes_haus.ron", 47, true;
    start_kalte_wohnung: "start/kalte_wohnung.ron", 47, true;
    start_kasse_mit_schlange: "start/kasse_mit_schlange.ron", 47, true;
    start_kasse_uebernehmen: "start/kasse_uebernehmen.ron", 97, true;
    start_kistenjob: "start/kistenjob.ron", 47, true;
    start_kneipe: "start/kneipe.ron", 47, true;
    start_makler: "start/makler.ron", 47, true;
    start_neues_spiel: "start/neues_spiel.ron", 47, true;
    start_schichtbeginn: "start/schichtbeginn.ron", 47, true;
    start_tag_5_18_uhr: "start/tag_5_18_uhr.ron", 47, true;
    start_tag_vor_der_raeumung: "start/tag_vor_der_raeumung.ron", 47, true;
    start_zahltag: "start/zahltag.ron", 47, true;
}

/// Lagen, in denen ein Stand etwas Besonderes trägt. `litter` lag zu Beginn lose.
fn situations(sim: &SimWorld, litter: &[ItemId]) -> BTreeSet<&'static str> {
    let world = sim.world();
    let mut seen = BTreeSet::new();
    let mut note = |name, there: bool| {
        if there {
            seen.insert(name);
        }
    };
    let joints = world.resource::<Joints>();
    note(
        "Joint läuft",
        joints.iter().any(|(_, j)| j.ends_at.is_some()),
    );
    note(
        "Joint wartet",
        joints.iter().any(|(_, j)| j.ends_at.is_none()),
    );
    let calls = world.resource::<Calls>();
    note("Ruf", !calls.is_empty());
    note(
        "Ruf abgelehnt",
        calls.iter().any(|(_, c)| !c.declined.is_empty()),
    );
    let businesses = world.resource::<Businesses>();
    let mut days = businesses.by_account.values().flat_map(|b| b.days.values());
    note(
        "Ladenschluss",
        days.any(|d| {
            d.windows
                .values()
                .flatten()
                .any(|w| w.phase == WindowPhase::Closing)
        }),
    );
    note(
        "Personal gehalten",
        businesses.by_account.values().any(|b| !b.held.is_empty()),
    );
    note("Lieferung offen", !businesses.pending.is_empty());
    let substitutes = &businesses.substitutes;
    note("Vertretung", !substitutes.active.is_empty());
    note("verwaister Betrieb", !substitutes.vacant.is_empty());
    note("Defekt ungemeldet", !sim.defects().unreported.is_empty());
    note("Defekt offen", !sim.defects().open.is_empty());
    for job in sim.craft_jobs().active.values() {
        match job.status {
            JobStatus::Queued => note("Auftrag wartet", true),
            JobStatus::Assigned { .. } => note("Auftrag zugeteilt", true),
            JobStatus::Underway { .. } => note("Reparatur", true),
        }
    }
    let unpaid = |status: &ItemStatus| matches!(status, ItemStatus::Unpaid { .. });
    let items = world.resource::<Items>();
    note(
        "Ware unbezahlt",
        items.iter().any(|(_, i)| unpaid(&i.status)),
    );
    note(
        "Gegenstand lose",
        items
            .iter()
            .any(|(_, i)| matches!(i.location, ItemLocation::Loose { .. })),
    );
    // Nicht die Ausrüstung des Handwerkers.
    note(
        "Aufgehobenes in der Hand",
        litter.iter().any(|&id| {
            let location = items.get(id).map(|i| i.location);
            matches!(location, Some(ItemLocation::Carried { slot, .. }) if slot.is_hand())
        }),
    );
    let bins = ["a", "b", "c", "d", "e", "tram"];
    let bins = bins.map(|name| object_id("mini", &format!("trash_bin_{name}")));
    note(
        "Leergut im Mülleimer",
        bins.iter()
            .any(|&bin| items.in_object(bin).next().is_some()),
    );
    note(
        "Leergut behalten",
        items.iter().any(|(_, i)| {
            i.good.ends_with("_empty") && matches!(i.location, ItemLocation::Carried { .. })
        }),
    );
    for &entity in world.resource::<AgentIndex>().0.values() {
        note("Ereignis eingereiht", world.get::<Inbox>(entity).is_some());
        note("Unterbrochen", world.get::<Interrupted>(entity).is_some());
        note("Malus", world.get::<TaskPenalties>(entity).is_some());
        if let Some(status) = world.get::<StatusEffects>(entity) {
            note("Kältezähler", status.progress.contains_key("cold"));
            note("Erkältung", status.active.contains_key("cold"));
            note("Erschöpfung", status.active.contains_key("exhaustion"));
        }
        let leave = world.get::<SickLeave>(entity);
        note("Krankmeldung", leave.is_some_and(|l| !l.days.is_empty()));
        if let Some(body) = world.get::<Body>(entity) {
            note("Körper steht", body.leg.is_none());
            note("Körper geht", body.leg.is_some());
            note("Körper am Slot", body.at_slot.is_some());
        }
        let Some(task) = world.get::<CurrentTask>(entity) else {
            continue;
        };
        if task.task_id == "kiosk.buy_drink" {
            let interaction = task.target.as_ref().map(|t| t.interaction_id.as_str());
            let handles = matches!(task.phase, TaskPhase::Interacting { .. });
            note(
                "Getränk trinken",
                handles && interaction == Some("item.consume"),
            );
            let first = task.frames.first();
            note("Leergut-Regel gewählt", first.is_some_and(|f| f.index == 6));
        }
        if task.target.as_ref().is_some_and(|t| t.item.is_some()) {
            note("Unterwegs zum Gegenstand", task.is_travelling());
            let handles = matches!(task.phase, TaskPhase::Interacting { .. });
            note("Gegenstand aufheben", handles);
        }
        note("Untertask", task.frames.len() > 1);
        note(
            "Kompensation",
            task.compensations.iter().any(|c| !c.discharged),
        );
        note(
            match task.phase {
                TaskPhase::Travelling { .. } => "Kante",
                TaskPhase::Interacting { .. } => "Interaktion",
                TaskPhase::Waiting { .. } => "Warten",
                TaskPhase::AwaitingPartners { .. } => "Wartet auf Mitakteure",
                TaskPhase::Queued { .. } => "Schlange",
            },
            true,
        );
    }
    seen
}

/// Vergessenes Werkzeug je Haushalt im Kiosk: Es passt nur in die Hand. In den
/// Szenarien liegt nur Leergut lose, und das hebt noch niemand auf.
fn litter(sim: &mut SimWorld) -> Vec<ItemId> {
    let world = sim.world();
    let kiosk = world.resource::<PlaceIndex>().place_id("kiosk_shop");
    let homes: Vec<_> = world.resource::<Households>().0.keys().copied().collect();
    let drop = |id| {
        let owner = Some(AccountId::Household(id));
        sim.place_loose_for_test("tools", owner, kiosk.unwrap(), SimTime(0))
    };
    homes.into_iter().map(drop).collect()
}

/// Jede Lage eines Tages, Tick für Tick gesucht: An den ersten Ticks, an denen
/// eine auftritt, wird gespeichert, geladen und weitergerechnet, mit und ohne
/// Ereignissprung. Fokus und Zeitfaktor wechseln dabei LOD 0.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn every_situation() {
    /// So viele Auftritte je Lage.
    const EACH: usize = 3;
    /// Diese kommen vor; fehlt eine, prüft der Test sie nicht mehr. Ladenschluss
    /// mit Kundschaft, abgelehnter Ruf und `Wait` kommen in den Szenarien nicht
    /// vor; sie stellt `city_sim::save::tests::forced_situations` nach. Erschöpft
    /// ist hier niemand, das prüft `spieler_8_tage`.
    const EXPECTED: [&str; 34] = [
        "Joint läuft",
        "Joint wartet",
        "Ruf",
        "Personal gehalten",
        "Lieferung offen",
        "Defekt ungemeldet",
        "Defekt offen",
        "Auftrag wartet",
        "Auftrag zugeteilt",
        "Reparatur",
        "Ware unbezahlt",
        "Ereignis eingereiht",
        "Unterbrochen",
        "Malus",
        "Kältezähler",
        "Erkältung",
        "Krankmeldung",
        "Körper steht",
        "Körper geht",
        "Körper am Slot",
        "Kompensation",
        "Kante",
        "Interaktion",
        "Wartet auf Mitakteure",
        "Schlange",
        "Untertask",
        "Gegenstand lose",
        "Unterwegs zum Gegenstand",
        "Gegenstand aufheben",
        "Aufgehobenes in der Hand",
        "Getränk trinken",
        "Leergut-Regel gewählt",
        "Leergut im Mülleimer",
        "Leergut behalten",
    ];
    let mut scenario = ScenarioDef::load(root().join("scenarios/maengel_7_tage.ron")).unwrap();
    let focus = ScenarioDef::load(root().join("scenarios/lod0_3_tage.ron")).unwrap();
    scenario.intents = focus.intents;
    let mut case = Case::new(scenario);
    // Sonst wird auf diesem Seed in zwei Tagen kein Personal gehalten; Stände mit Freizeit
    // prüfen alle Szenarien oben.
    case.leisure = false;
    case.bread = true;
    let end = SimTime::at(2, 0, 0);

    let mut straight = case.start();
    let litter = litter(&mut straight);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut before = BTreeSet::new();
    let mut points = Vec::new();
    let mut saves = Vec::new();
    while straight.now() < end {
        straight.run_until(straight.now() + 1, false);
        let seen = situations(&straight, &litter);
        let mut wanted = false;
        for &name in seen.difference(&before) {
            let count = counts.entry(name).or_default();
            *count += 1;
            wanted |= *count <= EACH;
        }
        before = seen;
        if wanted || straight.now() == end {
            points.push(straight.now());
            saves.push(case.save(&mut straight));
        }
    }
    println!("{} Stände, Auftritte: {counts:?}", points.len());
    let missing: Vec<_> = EXPECTED
        .iter()
        .filter(|&n| !counts.contains_key(n))
        .collect();
    assert!(missing.is_empty(), "nie vorgekommen: {missing:?}");

    case.check_chain(&points, &saves, true);
    case.check_chain(&points, &saves, false);
    for (from, save) in points.iter().zip(&saves).step_by(5) {
        let mut sim = case.load(save);
        sim.run_until(end, true);
        assert!(
            case.save(&mut sim) == *saves.last().unwrap(),
            "Stand von {from}"
        );
    }
}

/// Der einzige Handwerker ist krank, wenn morgens über seine Schicht entschieden
/// wird: mit und ohne Auftrag in der eigenen Wohnung (Notiz 0045). Kein Szenario
/// kommt dorthin. Geladene Stände laufen gleich weiter, mit und ohne Ereignissprung.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn sick_craftsman() {
    const MONDAY: u64 = 7;
    // Heizkörper, Ausfall, dabei schon krank, am Montag ein Auftrag zu Hause (sonst
    // krankgemeldet), Tage. `a_flat_5` ist seine Wohnung.
    let cases = [
        ("a_flat_5_radiator", SimTime::at(5, 13, 0), false, true, 9),
        // Der Auftrag kommt erst nach der Meldezeit und hebt die Krankmeldung am
        // Dienstag auf.
        ("a_flat_5_radiator", SimTime::at(7, 3, 0), true, false, 9),
        // Der Nachbar wartet, bis der Handwerker gesund ist.
        ("a_flat_1_radiator", SimTime::at(6, 13, 0), true, false, 12),
    ];
    for (seed, (radiator, failure, ill, job_on_monday, days)) in
        (1..=3).flat_map(|seed| cases.map(|case| (seed, case)))
    {
        let name = format!("Seed {seed}, {radiator} ab {failure}");
        let own = radiator.starts_with("a_flat_5");
        let radiator = object_id("mini", radiator);
        let mut case = Case::file("mini_7_tage.ron");
        case.scenario.seed = seed;
        let mut sim = case.start();
        sim.run_until(failure, true);
        let index = &sim.world().resource::<AgentIndex>().0;
        let craftsman = |entity| {
            let role = sim.world().get::<Role>(entity);
            role.is_some_and(|r| r.role_id == "craftsman")
        };
        let craftsman = *index.iter().find(|&(_, &e)| craftsman(e)).unwrap().0;
        assert!(sim.fail_object_for_test(radiator));
        if ill {
            assert!(sim.set_status_for_test(craftsman, "cold", 1.0));
        }

        let mut points = crooked_points(SimTime::ZERO, days, 37);
        points.retain(|&t| t >= failure);
        let mut saves = Vec::new();
        let mut decisions = 0;
        let mut repaired = None;
        for &t in &points {
            sim.run_until(t, true);
            saves.push(case.save(&mut sim));
            for e in sim.drain_maintenance_events() {
                if matches!(e.kind, Repair::Repaired { object, .. } if object == radiator) {
                    repaired = Some(e.at);
                }
            }
            // Vor und nach der Entscheidung am Montag, drei Stunden vor 07:30.
            if (SimTime::at(MONDAY, 3, 30)..SimTime::at(MONDAY, 5, 30)).contains(&t) {
                let entity = sim.world().resource::<AgentIndex>().0[&craftsman];
                let effects = sim.world().get::<StatusEffects>(entity).unwrap();
                assert!(effects.active["cold"].intensity >= 0.7, "{name}: {t}");
                let job = own && sim.craft_jobs().for_object(radiator).is_some();
                assert_eq!(job, job_on_monday, "{name}: {t}");
                decisions += 1;
            }
        }
        assert!(decisions >= 2, "{name}");
        let entity = sim.world().resource::<AgentIndex>().0[&craftsman];
        let leave = sim.world().get::<SickLeave>(entity);
        let absent = |day| leave.is_some_and(|l| l.days.contains(&day));
        assert_eq!(absent(MONDAY), !job_on_monday, "{name}");
        let repaired = repaired.unwrap_or_else(|| panic!("{name}: nicht repariert"));
        println!("{name}: repariert {repaired}, {} Stände", points.len());
        assert!(!absent(repaired.day()), "{name}");
        if own {
            let expected = if job_on_monday { MONDAY } else { MONDAY + 1 };
            assert_eq!(repaired.day(), expected, "{name}");
        } else {
            assert!((MONDAY..repaired.day()).all(absent), "{name}");
        }

        case.check_chain(&points, &saves, true);
        case.check_chain(&points, &saves, false);
    }
}

/// Ohne die Navigation, mit der gespeichert wurde, fallen die Körper weg. Die
/// Bewohner tun dasselbe wie zuvor.
#[test]
fn without_nav_bodies_are_dropped() {
    let case = Case::file("lod0_3_tage.ron");
    let mut sim = case.start();
    sim.run_until(SimTime::at(0, 6, 40), true);
    let body = |sim: &SimWorld, id: AgentId| sim.body(id).is_some();
    let ids: Vec<AgentId> = sim
        .world()
        .resource::<AgentIndex>()
        .0
        .keys()
        .copied()
        .collect();
    let count = ids.iter().filter(|&&id| body(&sim, id)).count();
    assert!(count > 0);
    let (_, game) = SavedGame::read(case.save(&mut sim).as_slice()).unwrap();
    let mut registry = registry();
    case.scenario.apply(&mut registry).unwrap();
    let (mut loaded, report) = SimWorld::restore(game.state, &registry, None).unwrap();
    let dropped = city_sim::Correction::BodiesDropped { count };
    assert_eq!(report.corrections, [dropped]);
    assert!(ids.iter().all(|&id| !body(&loaded, id)));
    for sim in [&mut sim, &mut loaded] {
        sim.run_until(SimTime::at(0, 9, 0), true);
    }
    assert_eq!(loaded.state_hash_masked(), sim.state_hash_masked());
}

/// Eine andere Geometrie zählt wie keine: Alte Kacheln und Slots bedeuteten dort
/// etwas anderes. Die Zuweisung hebt danach neu.
#[test]
fn other_nav_drops_bodies() {
    let case = Case::file("lod0_3_tage.ron");
    let mut sim = case.start();
    sim.run_until(SimTime::at(0, 6, 40), true);
    let (_, game) = SavedGame::read(case.save(&mut sim).as_slice()).unwrap();
    let mut registry = registry();
    case.scenario.apply(&mut registry).unwrap();
    let mut geometry = city_graybox::registry_nav_geometry(&registry, "mini").unwrap();
    geometry.slots[0].yaw_cdeg += 100;
    let nav: std::sync::Arc<dyn city_nav::NavBackend> =
        std::sync::Arc::new(city_nav_grid::GridBackend);
    let (mut loaded, report) =
        SimWorld::restore(game.state, &registry, Some((nav, geometry))).unwrap();
    assert!(matches!(
        report.corrections.as_slice(),
        [city_sim::Correction::BodiesDropped { count: 1.. }]
    ));
    for sim in [&mut sim, &mut loaded] {
        sim.run_until(SimTime::at(0, 9, 0), true);
    }
    assert_eq!(loaded.state_hash_masked(), sim.state_hash_masked());
    assert!(loaded.lod_stats().promotions > 0);
}

// ---------------------------------------------------------------------------
// Kommandozeile
// ---------------------------------------------------------------------------

/// Eigener leerer Ordner je Test, am Ende gelöscht.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let name = format!("kaltmiete-stand-{}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn headless(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_city_headless"))
        .arg("--content")
        .arg(root().join("content"))
        .args(args)
        .output()
        .expect("city_headless startet")
}

fn lines(output: &Output) -> Vec<String> {
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout.clone()).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// Werte der Kommandozeile stehen im Stand, auch Kopien und Last-Agenten; der
/// geladene Lauf gibt dieselben Zeilen aus wie der ununterbrochene.
#[test]
fn command_line_round_trip() {
    let dir = TempDir::new("cli");
    let save = dir.path("stand.kalt");
    let again = dir.path("weiter.kalt");
    let autosaves = dir.path("auto");
    let world = ["--seed", "7", "--copies", "2", "--agents", "3"];
    let run = |more: &[&str]| headless(&[&world[..], more].concat());
    let whole = lines(&run(&["--days", "3"]));
    assert_eq!(whole.len(), 3);
    let first = run(&["--days", "1", "--save", &save, "--autosave", &autosaves]);
    assert_eq!(lines(&first), whole[..1]);
    let second = headless(&["--load", &save, "--days", "2", "--save", &again]);
    assert_eq!(lines(&second), whole[1..2]);
    let third = headless(&["--load", &again, "--days", "3"]);
    assert_eq!(lines(&third), whole[2..]);

    // Der Autosave von 04:10; der erste Tag zählt nur seinen Rest.
    let auto = format!("{autosaves}/autosave_1.kalt");
    let from_auto = lines(&headless(&["--load", &auto, "--days", "2"]));
    let hash = |line: &String| line.split('"').nth(5).unwrap().to_owned();
    assert_eq!(hash(&from_auto[0]), hash(&whole[0]));
    assert_eq!(from_auto[1], whole[1]);
}

/// Fünf Spieltage, fünf Autosaves: Drei bleiben, jeder lässt sich laden und
/// führt zum selben Ende. Der Lauf mit Autosave gleicht dem ohne.
#[test]
fn five_days_of_autosaves() {
    let dir = TempDir::new("auto");
    let autosaves = dir.path("auto");
    let plain = lines(&headless(&["--days", "5"]));
    let saving = headless(&["--days", "5", "--autosave", &autosaves]);
    assert_eq!(lines(&saving), plain);
    // Je Stand ein Protokoll (Notiz 0071).
    assert_eq!(std::fs::read_dir(&autosaves).unwrap().count(), 6);
    for (slot, day) in [(1, 4), (2, 3), (3, 2)] {
        let path = format!("{autosaves}/autosave_{slot}.kalt");
        let file = std::fs::File::open(&path).unwrap();
        let header = city_save::read_header(file).unwrap();
        assert_eq!(header.sim_time, SimTime::at(day, 4, 10), "Platz {slot}");
        // Bis zum nächsten Autosave oder zum Laufende, alle zehn Minuten ein Hash.
        let played = headless(&["--replay", &path.replace(".kalt", ".jsonl")]);
        let stderr = String::from_utf8_lossy(&played.stderr);
        assert!(played.status.success(), "Platz {slot}: {stderr}");
        let hashes = if slot == 1 { 120 } else { 145 };
        let hashes = format!("{hashes} Hashes gleich, 0 Intents");
        assert!(stderr.contains(&hashes), "Platz {slot}: {stderr}");
        let rest = lines(&headless(&["--load", &path, "--days", "5"]));
        assert_eq!(rest.len() as u64, 5 - day);
        // Der angebrochene Tag zählt nur den Rest seiner Schedule-Läufe.
        let hash = |line: &String| line.split('"').nth(5).unwrap().to_owned();
        let hashes = |lines: &[String]| lines.iter().map(hash).collect::<Vec<_>>();
        assert_eq!(hashes(&rest), hashes(&plain[day as usize..]));
    }
}

/// Größe und Dauer für das Mini-Viertel und zehn Kopien (Notiz 0051):
///   cargo test --release -p city_headless --test speicherstand messung -- --ignored --nocapture
#[test]
#[ignore = "Messung"]
fn messung() {
    for name in ["mini_7_tage.ron", "last_300.ron"] {
        let case = Case::file(name);
        let mut sim = case.start();
        sim.run_until(SimTime::at(3, 10, 0), true);
        let time = |what: &mut dyn FnMut()| {
            let start = std::time::Instant::now();
            for _ in 0..20 {
                what();
            }
            start.elapsed().as_secs_f64() * 1_000.0 / 20.0
        };
        let bytes = case.save(&mut sim);
        let write = time(&mut || drop(case.save(&mut sim)));
        let mut registry = registry();
        case.scenario.apply(&mut registry).unwrap();
        let read = time(&mut || {
            let (_, game) = SavedGame::read(bytes.as_slice()).unwrap();
            drop(SimWorld::restore(game.state, &registry, None).unwrap());
        });
        println!(
            "{name}: {} Byte, schreiben {write:.1} ms, laden {read:.1} ms",
            bytes.len()
        );
    }
}

/// Das Szenario setzt Startwerte für Objekte, die der Content nicht mehr hat:
/// Laden berichtigt das, statt am Szenario zu scheitern.
#[test]
fn scenario_objects_may_be_gone() {
    let dir = TempDir::new("szenario");
    std::fs::create_dir_all(dir.0.join("districts")).unwrap();
    let case = Case::file("maengel_7_tage.ron");
    let key = case.scenario.objects.keys().next().unwrap().clone();
    for sub in ["", "districts/"] {
        for entry in std::fs::read_dir(root().join("content").join(sub)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "ron") {
                let text = std::fs::read_to_string(&path).unwrap();
                let keep = |l: &&str| !l.contains(&format!("PlacedObjectDef(id: \"{key}\""));
                let text: Vec<&str> = text.lines().filter(keep).collect();
                let name = path.file_name().unwrap();
                std::fs::write(dir.0.join(sub).join(name), text.join("\n")).unwrap();
            }
        }
    }
    let mut sim = case.start();
    sim.run_until(SimTime::at(0, 5, 0), true);
    let (header, game) = SavedGame::read(case.save(&mut sim).as_slice()).unwrap();
    let mut changed = Registry::load_dir(&dir.0).unwrap();
    assert!(
        case.scenario
            .apply(&mut Registry::load_dir(&dir.0).unwrap())
            .is_err()
    );
    let loaded = load(header, game, &mut changed, 0).unwrap();
    let object = city_sim::object_id("mini", &key);
    assert!(loaded.report.corrections.iter().any(
        |c| matches!(c, city_sim::Correction::ObjectRemoved { object: o, .. } if *o == object)
    ));
    assert!(!loaded.is_broken());
}

/// Der Typ lässt den Startwert des Szenarios nicht mehr zu: Der Wert steckt schon
/// im Zustand, das Laden scheitert nicht daran.
#[test]
fn scenario_start_values_may_be_invalid() {
    let case = Case::file("maengel_7_tage.ron");
    let mut sim = case.start();
    let bytes = case.save(&mut sim);
    let (header, mut game) = SavedGame::read(bytes.as_slice()).unwrap();
    // Irgendein Objekt, das nicht kaputtgehen kann.
    let registry = registry();
    let layout = registry.district_layout("mini").unwrap();
    let object = layout
        .placed_objects()
        .iter()
        .map(|o| o.key.to_string())
        .find(|key| {
            let mut scenario = case.scenario.clone();
            let broken = *scenario.objects.values().next().unwrap();
            scenario.objects = [(key.clone(), broken)].into();
            scenario.apply(&mut self::registry()).is_err()
        })
        .expect("ein Objekt ohne Mangel");
    let objects = game.setup.scenario["objects"].as_object_mut().unwrap();
    let broken = objects.values().next().unwrap().clone();
    objects.insert(object, broken);
    let loaded = load(header, game, &mut self::registry(), case.checksum).unwrap();
    assert!(loaded.same_hash);
}

/// Scheitert erst das Schreiben am Laufende, ist die Ausgabe trotzdem da.
#[test]
fn failed_save_keeps_the_output() {
    let dir = TempDir::new("spaet");
    std::fs::create_dir_all(&dir.0).unwrap();
    let save = dir.path("stand.kalt");
    // Am Platz der Zwischendatei liegt ein Ordner.
    let blocked = dir.path("laufend.kalt");
    std::fs::create_dir_all(dir.path("laufend.kalt.tmp")).unwrap();
    lines(&headless(&["--days", "1", "--save", &save]));
    for args in [
        vec!["--days", "1", "--save", &blocked],
        vec!["--load", &save, "--days", "2", "--save", &blocked],
    ] {
        let out = headless(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains("laufend.kalt"), "{args:?}: {stderr}");
        assert!(!out.stdout.is_empty(), "{args:?}: Ausgabe fehlt");
    }
}

#[test]
fn command_line_errors() {
    let dir = TempDir::new("errors");
    let save = dir.path("stand.kalt");
    lines(&headless(&["--days", "1", "--save", &save]));
    let foreign = dir.path("fremd.kalt");
    std::fs::write(&foreign, "kein Stand").unwrap();
    let missing = dir.path("fehlt/stand.kalt");
    for (args, message) in [
        (vec!["--load", &save], "endet nach Spieltag 1"),
        (
            vec!["--load", &save, "--seed", "2"],
            "verträgt sich nicht mit --seed",
        ),
        (vec!["--load", &foreign], "keine Speicherstand-Datei"),
        (vec!["--load", &missing], "fehlt/stand.kalt"),
        (vec!["--save", &missing], "fehlt/stand.kalt"),
        (vec!["--days", "0", "--save", &save], "ohne Spieltag"),
        (
            vec!["--save", &save, "--perf", "days"],
            "--perf schreibt keine Spielstände",
        ),
    ] {
        let out = headless(&args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
}
