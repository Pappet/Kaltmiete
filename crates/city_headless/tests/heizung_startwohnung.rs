//! Der Spieler meldet seine kaputte Heizung (Issue #165): Ausfall → kalter Raum →
//! Erkältung, und Meldung → Frist → Auftrag → Reparatur → wieder warm. Das Szenario
//! `heizung_startwohnung.ron` auf den Seeds 1–3, je gegen einen Lauf ohne Meldung.
//!
//! `SimWorld::run_until` rechnet bis vor sein Ziel. Wie in `heizungsausfall` hält der
//! Test deshalb einen Tick nach jedem 5-Minuten-Takt und notiert den Takt.
//!
//! Mit `debug_assertions` ist der Test ignoriert. CI führt ihn im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test heizung_startwohnung -- --nocapture

use city_content::{Registry, ScenarioDef, ScenarioIntent};
use city_core::{AgentId, ObjectId, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::maintenance::{
    Defect, DefectId, FailureOrigin, MaintenanceEvent, MaintenanceEventKind as Repair,
};
use city_sim::player::{Message, MessageKind, PlayerEvent, PlayerEventKind};
use city_sim::{SimWorld, StatusEvent, StatusEventKind as Status, object_id};
use std::path::PathBuf;

/// Wie in der Abnahme des Issues, nicht aus dem Content.
const COLD: f32 = 16.0;
const WARM: f32 = 18.0;
const ONSET: u64 = 8 * SimTime::TICKS_PER_HOUR;
/// Die Politik „sparsam“ von `landlord_a`.
const REACTION: u64 = 20 * SimTime::TICKS_PER_HOUR;

const SLEEP_AT: SimTime = SimTime::at(0, 0, 5);
const REPORT_AT: SimTime = SimTime::at(0, 9, 0);

fn radiator() -> ObjectId {
    object_id("mini", "a_flat_2_radiator")
}

/// Das Szenario auf `seed`, mit oder ohne die Meldung.
fn scenario(seed: u64, with_report: bool) -> (RunConfig, Registry) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    let path = root.join("scenarios/heizung_startwohnung.ron");
    let mut scenario = ScenarioDef::load(path).unwrap();
    scenario.seed = seed;
    if !with_report {
        let is_report = |i: &ScenarioIntent| matches!(i, ScenarioIntent::ReportDefect { .. });
        scenario.intents.retain(|i| !is_report(i));
        assert_eq!(scenario.intents.len(), 1);
    }
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Was der Test in einem Lauf beobachtet.
struct Timeline {
    player: AgentId,
    repairs: Vec<MaintenanceEvent>,
    status: Vec<StatusEvent>,
    answers: Vec<PlayerEvent>,
    messages: Vec<Message>,
    /// Temperatur seines Zimmers je Takt. Dort stehen Bett und Heizung.
    room: Vec<(SimTime, f32)>,
    /// Der Mangel an der Heizung am Ende, falls er noch offen ist.
    open: Option<Defect>,
    hash: String,
}

fn observe(config: &RunConfig, registry: &Registry) -> Timeline {
    let (mut sim, _) = build_world(config, registry).unwrap();
    let layout = registry.district_layout("mini").unwrap();
    let place = layout.place_id("a_flat_2_room").unwrap();
    let mut t = Timeline {
        player: sim.player().unwrap(),
        repairs: Vec::new(),
        status: Vec::new(),
        answers: Vec::new(),
        messages: Vec::new(),
        room: Vec::new(),
        open: None,
        hash: String::new(),
    };
    let end = SimTime::at(config.days, 0, 0);
    let mut tick = SimTime::ZERO;
    while tick < end {
        sim.run_until(tick + 1, true);
        t.repairs.extend(sim.drain_maintenance_events());
        t.status.extend(sim.drain_status_events());
        t.answers.extend(sim.drain_player_events());
        let temperature = sim.room_climate().temperature(place).unwrap();
        t.room.push((tick, temperature));
        tick = tick + SimTime::NEEDS_PERIOD;
    }
    sim.run_until(end, true);
    t.messages = sim.player_messages().cloned().collect();
    t.open = sim.defects().open_at(radiator()).cloned();
    t.hash = hash(&mut sim);
    t
}

fn hash(sim: &mut SimWorld) -> String {
    format!("{:016x}", sim.state_hash())
}

impl Timeline {
    /// Der Ausfall ab Start.
    fn failure(&self) -> (SimTime, DefectId) {
        let failed = self.repairs.iter().find_map(|e| match e.kind {
            Repair::Failed {
                object,
                defect,
                origin: FailureOrigin::Start,
            } if object == radiator() => Some((e.at, defect)),
            _ => None,
        });
        failed.expect("Ausfall ab Start")
    }

    /// Der einzige Zeitpunkt, für den `pick` gilt; `None`, wenn es keinen gibt.
    fn once(&self, pick: impl Fn(&Repair) -> bool) -> Option<SimTime> {
        let mut found = self.repairs.iter().filter(|e| pick(&e.kind)).map(|e| e.at);
        let first = found.next();
        assert_eq!(found.next(), None, "mehr als einmal");
        first
    }

    fn reported(&self, defect: DefectId) -> Option<SimTime> {
        self.once(|k| {
            matches!(k, Repair::Reported { defect: d, reporter, .. }
                if *d == defect && *reporter == self.player)
        })
    }

    fn ordered(&self, defect: DefectId) -> Option<SimTime> {
        self.once(|k| matches!(k, Repair::Ordered { defect: Some(d), .. } if *d == defect))
    }

    fn repaired(&self) -> Option<SimTime> {
        self.once(|k| matches!(k, Repair::Repaired { object, .. } if *object == radiator()))
    }

    /// Erster Takt unter 16 °C in seinem Zimmer.
    fn cold(&self) -> SimTime {
        let cold = self.room.iter().find(|r| r.1 < COLD);
        cold.expect("Zimmer unter 16 °C").0
    }

    /// Beginn jeder Erkältung des Spielers und Ende der beendeten.
    fn colds(&self) -> (Vec<SimTime>, Vec<SimTime>) {
        let mine = || self.status.iter().filter(|e| e.agent == self.player);
        let started = mine()
            .filter(|e| matches!(&e.kind, Status::Started { status, .. } if status == "cold"));
        let ended =
            mine().filter(|e| matches!(&e.kind, Status::Ended { status, .. } if status == "cold"));
        (
            started.map(|e| e.at).collect(),
            ended.map(|e| e.at).collect(),
        )
    }

    /// Zeitpunkte der Nachrichten zur Heizung: Defekt, Reparatur.
    fn mail(&self) -> [Vec<SimTime>; 2] {
        let at = |pick: fn(&MessageKind) -> Option<ObjectId>| {
            let about = |m: &&Message| pick(&m.kind) == Some(radiator());
            self.messages.iter().filter(about).map(|m| m.at).collect()
        };
        [
            at(|k| match k {
                MessageKind::Defect { object, .. } => Some(*object),
                _ => None,
            }),
            at(|k| match k {
                MessageKind::Repair { object, .. } => Some(*object),
                _ => None,
            }),
        ]
    }

    /// Er hat sich um 00:05 wirklich schlafen gelegt.
    fn assert_slept(&self, ctx: &str) {
        let first = self.answers.first().expect("eine Antwort");
        assert_eq!(first.object, object_id("mini", "a_flat_2_bed"), "{ctx}");
        assert_eq!(first.at, SLEEP_AT, "{ctx}");
        let PlayerEventKind::Started { ends_at } = first.kind else {
            panic!("{ctx}: nicht begonnen: {first:?}");
        };
        let hours = 7 * SimTime::TICKS_PER_HOUR..=8 * SimTime::TICKS_PER_HOUR;
        assert!(hours.contains(&(ends_at.ticks() - SLEEP_AT.ticks())));
    }
}

/// Kurzform einer Zeit für die Ausgabe, Tage wie im Report ab 1.
fn at(t: SimTime) -> String {
    format!("T{} {:02}:{:02}", t.day() + 1, t.hour(), t.minute())
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn reported_heating_is_repaired_unreported_is_not() {
    for seed in 1..=3 {
        let ctx = format!("Seed {seed}");
        let (config, registry) = scenario(seed, true);
        let told = observe(&config, &registry);
        told.assert_slept(&ctx);

        // Ausfall → kalt → Erkältung, frühestens nach 8 h.
        let (failed, defect) = told.failure();
        let cold = told.cold();
        assert_eq!(failed, SimTime::ZERO, "{ctx}");
        assert!(failed < cold, "{ctx}");
        let (started, ended) = told.colds();
        let ([sick], [healthy]) = (&started[..], &ended[..]) else {
            panic!("{ctx}: genau eine Erkältung erwartet, {started:?} {ended:?}");
        };
        assert!(*sick >= cold + ONSET, "{ctx}: {sick:?}, kalt ab {cold:?}");

        // Meldung → Auftrag erst nach der Frist → Reparatur → warm.
        assert_eq!(told.reported(defect), Some(REPORT_AT), "{ctx}");
        let deadline = REPORT_AT + REACTION;
        let answer = told.answers.iter().find(|a| a.object == radiator());
        let kind = &answer.expect("Antwort auf die Meldung").kind;
        let accepted = PlayerEventKind::DefectReported {
            deadline: Some(deadline),
        };
        assert_eq!(*kind, accepted, "{ctx}");
        let ordered = told.ordered(defect).expect("Auftrag");
        assert!(ordered >= deadline, "{ctx}: Auftrag {ordered:?}");
        let repaired = told.repaired().expect("Reparatur");
        assert!(ordered < repaired, "{ctx}");
        let after = told.room.iter().skip_while(|r| r.0 <= repaired);
        let mut later = after.clone().skip_while(|r| r.1 < WARM);
        let warm = later.next().expect("wieder warm").0;
        assert!(later.all(|r| r.1 >= COLD), "{ctx}: wieder kalt");
        assert!(*sick < warm && warm < *healthy, "{ctx}");
        assert_eq!(told.open, None, "{ctx}");
        assert_eq!(told.mail(), [vec![failed], vec![repaired]], "{ctx}");
        println!(
            "{ctx}: kalt {}, krank {} bis {}, Auftrag {}, Reparatur {}, warm {}",
            at(cold),
            at(*sick),
            at(*healthy),
            at(ordered),
            at(repaired),
            at(warm)
        );

        // Alle Erwartungen halten, und der Report misst denselben Lauf.
        let report = run(&config, &registry).unwrap();
        assert!(report.violations.is_empty(), "{:?}", report.violations);
        assert_eq!(report.days.last().unwrap().hash, told.hash, "{ctx}");

        // Ohne Meldung wird er genauso krank, aber niemand kommt.
        let (config, registry) = scenario(seed, false);
        let silent = observe(&config, &registry);
        silent.assert_slept(&ctx);
        let (_, defect) = silent.failure();
        assert_eq!((silent.cold(), silent.colds().0[0]), (cold, *sick), "{ctx}");
        let chain = [
            silent.reported(defect),
            silent.ordered(defect),
            silent.repaired(),
        ];
        assert_eq!(chain, [None; 3], "{ctx}");
        let open = silent.open.as_ref().expect("Mangel noch offen");
        assert_eq!((&open.report, open.job), (&None, None), "{ctx}");
        assert!(silent.room.last().unwrap().1 < COLD, "{ctx}");
        assert_eq!(silent.mail(), [vec![failed], vec![]], "{ctx}");
    }
}

/// Voller Lauf und Ereignissprung enden gleich.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn full_run_equals_event_jump() {
    let (config, registry) = scenario(1, true);
    let end = SimTime::at(config.days, 0, 0);
    let [full, fast] = [false, true].map(|fast| {
        let mut sim = build_world(&config, &registry).unwrap().0;
        sim.run_until(end, fast);
        (hash(&mut sim), sim.drain_player_events())
    });
    assert_eq!(full, fast);
}
