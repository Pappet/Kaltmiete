//! Wahllose Tasten im ganzen Spiel ohne Bild (Issue #176): Was auch gedrückt wird, es stürzt
//! nichts ab, die Tasten führen immer ins Spiel zurück, und jedes Protokoll spielt gleich nach.
//!
//! Die Regeln der Simulation prüft der Zufallsspieler in `city_headless`
//! (`tests/zufallsspieler`), hier geht es um Tasten, Kästen, Takt und Spielstände. Der Zufall
//! kommt aus einem Seed. Mehr davon:
//!   AFFE_SEEDS=1-50 AFFE_TASTEN=3000 cargo test --release -p city_view monkey_tests -- --nocapture

use bevy::input::mouse::MouseMotion;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use city_core::hash::splitmix64;
use city_core::{PlaceId, TimeScale};
use city_graybox::Side;
use city_sim::Location;
use city_sim::access::door_blocked;
use city_sim::scheduler::AgentIndex;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::act::{Doing, Offer};
use crate::bridge::{Clockwork, Content};
use crate::furniture::Furniture;
use crate::menu::tests::begin;
use crate::menu::{Menu, Page};
use crate::player::tests::{frames, key, tap};
use crate::player::{Player, ViewMode};
use crate::reload::tests::{args, program, sim};
use crate::saves::tests::TempDir;

/// Tasten mit ihrem Gewicht. Die meisten tun etwas, ein paar gibt es nur daneben.
const KEYS: [(KeyCode, u64); 40] = [
    (KeyCode::KeyE, 30),
    (KeyCode::KeyQ, 12),
    (KeyCode::KeyF, 8),
    (KeyCode::Enter, 8),
    (KeyCode::Escape, 4),
    (KeyCode::KeyP, 4),
    (KeyCode::KeyR, 4),
    (KeyCode::KeyO, 4),
    (KeyCode::Tab, 4),
    (KeyCode::Space, 3),
    (KeyCode::Digit1, 4),
    (KeyCode::Digit2, 4),
    (KeyCode::Digit3, 6),
    (KeyCode::Digit4, 5),
    (KeyCode::Digit5, 2),
    (KeyCode::KeyI, 3),
    (KeyCode::KeyC, 3),
    (KeyCode::KeyV, 5),
    (KeyCode::ArrowUp, 4),
    (KeyCode::ArrowDown, 4),
    (KeyCode::ArrowLeft, 3),
    (KeyCode::ArrowRight, 3),
    (KeyCode::KeyK, 2),
    (KeyCode::KeyT, 2),
    (KeyCode::KeyH, 1),
    (KeyCode::KeyN, 1),
    (KeyCode::KeyL, 1),
    (KeyCode::KeyG, 1),
    (KeyCode::KeyM, 1),
    (KeyCode::KeyB, 1),
    (KeyCode::KeyU, 1),
    (KeyCode::KeyJ, 1),
    (KeyCode::KeyX, 1),
    (KeyCode::F7, 1),
    (KeyCode::F8, 2),
    (KeyCode::F9, 2),
    (KeyCode::F10, 1),
    (KeyCode::PageUp, 1),
    (KeyCode::PageDown, 1),
    (KeyCode::ShiftLeft, 1),
];

const FLOOR: f32 = city_nav::FLOOR_HEIGHT_METERS as f32;

const WALK: [KeyCode; 4] = [KeyCode::KeyW, KeyCode::KeyS, KeyCode::KeyA, KeyCode::KeyD];

struct Monkey {
    dice: u64,
    /// Die letzten Tasten, für die Fehlermeldung.
    pressed: VecDeque<String>,
    /// Bilder ohne Antwort auf eine Wahl.
    waiting: u32,
    task: Option<String>,
    /// Was er wie oft begann.
    begun: BTreeMap<String, u64>,
    /// Was im Fadenkreuz lag, wenn er vor einem Möbel `E` drückte.
    tried: BTreeMap<&'static str, u64>,
}

impl Monkey {
    fn below(&mut self, n: u64) -> u64 {
        self.dice = self.dice.wrapping_add(1);
        splitmix64(splitmix64(self.dice)) % n.max(1)
    }

    fn note(&mut self, what: String) {
        if self.pressed.len() == 60 {
            self.pressed.pop_front();
        }
        self.pressed.push_back(what);
    }

    /// Bilder ungleicher Länge, nach jedem die Prüfung.
    fn run(&mut self, app: &mut App, n: u64) {
        for _ in 0..n {
            let ms = [8, 16, 16, 16, 33, 50, 250][self.below(7) as usize];
            app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                ms,
            )));
            let before = sim(app).now();
            app.update();
            let doing = app.world().resource::<Doing>();
            let task = doing.task.as_ref().map(|t| t.interaction.clone());
            if task != self.task {
                if let Some(begun) = &task {
                    *self.begun.entry(begun.clone()).or_default() += 1;
                }
                self.task = task;
            }
            let open = doing.busy() && doing.task.is_none();
            // Zählt nur Bilder, in denen Zeit vergeht: Die Antwort kommt mit dem Tick.
            if !open {
                self.waiting = 0;
            } else if sim(app).now() > before {
                self.waiting += 1;
            }
            assert!(
                self.waiting < 20,
                "wartet ewig auf eine Antwort: {doing:?}\n{:?}",
                self.pressed
            );
        }
    }

    fn turn(&mut self, app: &mut App) {
        match self.below(100) {
            0..20 => {
                // Sonst drückte er meist in der Pause oder im Beobachter ins Leere.
                self.back_to_game(app);
                self.step_to(app);
                for _ in 0..self.below(4) {
                    self.note("KeyQ".into());
                    tap(app, KeyCode::KeyQ);
                }
                let offer = app.world().resource::<Offer>();
                let what = match offer.row() {
                    None => "nichts im Fadenkreuz",
                    Some(row) if row.blocked.is_some() => "gesperrt",
                    Some(_) => "geht",
                };
                *self.tried.entry(what).or_default() += 1;
                self.note("KeyE".into());
                key(app, KeyCode::KeyE, true);
                self.run(app, 1);
                key(app, KeyCode::KeyE, false);
            }
            20..25 => {
                let code = WALK[self.below(4) as usize];
                self.note(format!("{code:?} lang"));
                key(app, code, true);
                let n = 5 + self.below(60);
                self.run(app, n);
                key(app, code, false);
                self.run(app, 1);
            }
            25..30 => {
                let delta = Vec2::new(
                    self.below(900) as f32 - 450.0,
                    self.below(300) as f32 - 150.0,
                );
                self.note(format!("Maus {delta}"));
                app.world_mut().write_message(MouseMotion { delta });
                self.run(app, 2);
            }
            _ => {
                let sum = KEYS.iter().map(|(_, weight)| weight).sum();
                let mut at = self.below(sum);
                let (code, _) = KEYS
                    .iter()
                    .find(|(_, weight)| {
                        let hit = at < *weight;
                        at = at.saturating_sub(*weight);
                        hit
                    })
                    .unwrap();
                self.note(format!("{code:?}"));
                key(app, *code, true);
                let long = self.below(12) == 0;
                self.run(app, if long { 30 } else { 1 });
                key(app, *code, false);
                // Manchmal zwei Tasten im selben Bild.
                if self.below(10) > 0 {
                    self.run(app, 1);
                }
            }
        }
        let n = match self.below(20) {
            0..12 => 0,
            12..19 => self.below(20),
            _ => self.below(300),
        };
        self.run(app, n);
    }

    /// Stellt ihn vor ein Möbel, zu dem er hinkäme, und sieht es an. Den Weg prüft
    /// `walk_tests`.
    fn step_to(&mut self, app: &mut App) {
        if *app.world().resource::<ViewMode>() != ViewMode::FirstPerson
            || app.world().resource::<Doing>().busy()
            || sim(app).autopilot()
            || app.world().resource::<Menu>().page.is_some()
            || app.world().resource::<Clockwork>().paused
        {
            return;
        }
        let places = reachable(app);
        let boxes = &app.world().resource::<Furniture>().0.boxes;
        let near: Vec<_> = boxes.iter().filter(|b| places.contains(&b.place)).collect();
        let b = near[self.below(near.len() as u64) as usize];
        let (min, max) = (b.min(), b.max());
        let mid = Vec3::new(min.x + max.x, min.y + max.y, min.z + max.z) / 2.0;
        let floor = f32::from(b.floor) * FLOOR;
        let out = match b.front {
            Side::North => Vec3::NEG_Z,
            Side::South => Vec3::Z,
            Side::West => Vec3::NEG_X,
            Side::East => Vec3::X,
        };
        let half = (Vec3::new(max.x, max.y, max.z) - Vec3::new(min.x, min.y, min.z)) / 2.0;
        let foot = (mid + out * (half.dot(out.abs()) + 0.7)).with_y(floor);
        let look = mid - foot - Vec3::Y * crate::player::EYE_HEIGHT;
        let yaw = (-look.x).atan2(-look.z).to_degrees();
        let pitch = look.y.atan2(look.xz().length()).to_degrees();
        let name = b.object.clone();
        self.note(format!("vor {name}"));
        app.world_mut()
            .resource_mut::<Player>()
            .place(foot, yaw, pitch);
        self.run(app, 4);
    }

    /// Drückt, was ihn zurück ins Spiel bringt, höchstens zwölfmal.
    fn back_to_game(&mut self, app: &mut App) {
        for _ in 0..12 {
            let world = app.world();
            let menu = world.resource::<Menu>();
            let clock = world.resource::<Clockwork>();
            let code = if menu.page == Some(Page::Home) && menu.playing.is_none() {
                panic!("im Startmenü: {:?}", self.pressed);
            } else if menu.page.is_some() {
                KeyCode::Escape
            } else if clock.paused {
                KeyCode::Space
            } else if *world.resource::<ViewMode>() == ViewMode::Observer {
                KeyCode::Tab
            } else if sim(app).autopilot() {
                KeyCode::KeyO
            } else if clock.scale != TimeScale::X1 {
                KeyCode::Digit1
            } else if world.resource::<Doing>().busy() {
                KeyCode::KeyF
            } else {
                break;
            };
            tap(app, code);
            frames(app, 4);
        }
    }

    /// Nur mit Tasten zurück ins Spiel: kein Kasten, keine Pause, zu Fuß, 1×, nichts zu tun.
    /// Dann muss er gehen können.
    fn come_to_rest(&mut self, app: &mut App) {
        self.back_to_game(app);
        // Ein Kasten hält die Tasten noch.
        tap(app, KeyCode::Escape);
        if app.world().resource::<Menu>().page.is_some() {
            tap(app, KeyCode::Escape);
        }
        frames(app, 4);
        let world = app.world();
        let clock = world.resource::<Clockwork>();
        let state = format!(
            "Menü {:?}, Pause {}, {:?}, {:?}, {:?}\n{:?}",
            world.resource::<Menu>().page,
            clock.paused,
            clock.scale,
            world.resource::<ViewMode>(),
            world.resource::<Doing>(),
            self.pressed
        );
        assert!(
            !clock.paused
                && clock.scale == TimeScale::X1
                && !world.resource::<Doing>().busy()
                && *world.resource::<ViewMode>() == ViewMode::FirstPerson,
            "kommt nicht zur Ruhe: {state}"
        );
        let from = app.world().resource::<Player>().walk.foot;
        let mut way = 0.0_f32;
        for code in WALK {
            key(app, code, true);
            for _ in 0..30 {
                app.update();
                let foot = app.world().resource::<Player>().walk.foot;
                way = way.max(foot.distance(from));
            }
            key(app, code, false);
            app.update();
        }
        assert!(way > 0.1, "kann nicht gehen, {way} m von {from}: {state}");
        frames(app, 20);
        // Und die Simulation sieht ihn dort, wo er steht.
        let foot = app.world().resource::<Player>().walk.foot;
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        let cell = city_content::GRID_CELL_METERS as f32;
        let inside = |v: f32, from: i32, size: u32| {
            (from as f32 * cell + 0.1..(from + size as i32) as f32 * cell - 0.1).contains(&v)
        };
        let stands = plan.place_ids().iter().find(|(_, id)| {
            let meta = plan.place_meta(**id).unwrap();
            let level = f32::from(meta.floor) * FLOOR;
            (foot.y - level).abs() < 0.5
                && meta
                    .rect
                    .is_some_and(|r| inside(foot.x, r.x, r.w) && inside(foot.z, r.y, r.h))
        });
        // Auf dem Gelände zwischen den Orten bleibt der letzte (Notiz 0050).
        if let Some((key, place)) = stands {
            let sees = plan.place_key(place_of(app));
            assert!(
                place_of(app) == *place,
                "steht bei {foot} in {key}, für die Simulation in {sees:?}: {state}"
            );
        }
        self.waiting = 0;
    }
}

/// Wo ihn die Simulation hat.
fn place_of(app: &App) -> PlaceId {
    let sim = sim(app);
    let entity = sim.world().resource::<AgentIndex>().0[&sim.player().unwrap()];
    sim.world().get::<Location>(entity).unwrap().place
}

/// Orte, zu denen er durch Türen käme, die für ihn offen sind.
fn reachable(app: &App) -> BTreeSet<PlaceId> {
    let sim = sim(app);
    let (_, plan) = app.world().resource::<Content>().plan().unwrap();
    let access = sim.player_access().unwrap();
    let from = place_of(app);
    let mut found = BTreeSet::from([from]);
    let mut open = vec![from];
    while let Some(here) = open.pop() {
        for edge in plan.graph().neighbors(here) {
            if !door_blocked(plan, here, edge.to, &access) && found.insert(edge.to) {
                open.push(edge.to);
            }
        }
    }
    found
}

/// Spielt jedes Protokoll nach, neben dem ein Stand liegt. Liefert ihre Zahl.
fn replay_all(dir: &Path) -> usize {
    let content = crate::content_dir(&args(dir));
    let checksum = city_content::content_checksum(&content).unwrap();
    let mut open = vec![dir.to_owned()];
    let mut logs: BTreeMap<PathBuf, ()> = BTreeMap::new();
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|e| e == "jsonl") {
                logs.insert(path, ());
            }
        }
    }
    for path in logs.keys() {
        let registry = city_content::Registry::load_dir(&content).unwrap();
        let report = city_headless::replay::replay_file(path, registry, checksum);
        let report = report.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(report.divergence, None, "{}", path.display());
    }
    logs.len()
}

fn number(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Ein Affe je Seed an der Tastatur, alle 30 Einfälle muss er zurück ins Spiel finden.
#[test]
fn affe_an_der_tastatur() {
    let seeds = number("AFFE_SEEDS").unwrap_or("1-1".into());
    let (first, last) = seeds.split_once('-').expect("AFFE_SEEDS=von-bis");
    let turns: u64 = number("AFFE_TASTEN").map_or(120, |n| n.parse().unwrap());
    let mut all: BTreeSet<String> = BTreeSet::new();
    for seed in first.parse::<u64>().unwrap()..=last.parse().unwrap() {
        let dir = TempDir::new(&format!("affe-{seed}"));
        let mut app = program(&dir.0);
        // „Max“ rechnet je Bild, so viel die Wanduhr hergibt. Ohne Budget ist es immer ein Stück,
        // sonst liefe derselbe Seed jedes Mal anders.
        app.world_mut().resource_mut::<Clockwork>().frame_budget = Duration::ZERO;
        begin(&mut app, "Test");
        let mut monkey = Monkey {
            dice: splitmix64(seed),
            pressed: VecDeque::new(),
            waiting: 0,
            task: None,
            begun: BTreeMap::new(),
            tried: BTreeMap::new(),
        };
        for turn in 1..=turns {
            monkey.turn(&mut app);
            if app.should_exit().is_some() {
                println!("Seed {seed}: beendet nach {turn}");
                break;
            }
            // Im Beobachter läuft die Zeit sonst davon.
            if turn % 30 == 0 {
                monkey.come_to_rest(&mut app);
            }
        }
        let now = sim(&app).now();
        app.world_mut().write_message(AppExit::Success);
        app.update();
        drop(app);
        let logs = replay_all(&dir.0);
        println!(
            "Seed {seed}: bis {now}, {logs} Protokolle, {:?}, {:?}",
            monkey.tried, monkey.begun
        );
        all.extend(monkey.begun.into_keys());
    }
    // Sonst prüfte der Lauf nichts.
    assert!(all.len() >= 3, "nur {all:?}");
}
