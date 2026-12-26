//! Ohne GLB-Dateien und ohne Bevy-App.

use std::path::Path;

use city_content::Registry;
use city_graybox::Furnishing;
use city_nav::{NavBackend, NavSettings};
use city_nav_grid::{GridBackend, GridView};
use city_scene::{agent_visuals, scene_time};
use city_sim::scheduler::AgentIndex;

use super::super::read::{Clips, tests::clips};
use super::*;
use crate::walk_tests::registry;

/// Runde Zahlen statt echter Clips.
fn lengths() -> Lengths {
    Lengths::new([
        ("Idle_Loop", 2.0),
        ("Fixing_Kneeling", 4.0),
        ("Consume", 3.0),
        ("Idle_FoldArms_Loop", 2.0),
        ("Idle_TalkingPhone_Loop", 5.0),
        ("Interact", 1.0),
        ("Idle_Talking_Loop", 2.5),
        ("PickUp_Table", 1.5),
    ])
}

const START: u64 = 10_000;
const HZ: f64 = 60.0;

/// Tätigkeit an einem Möbel, `seconds` Echtsekunden bei 1×.
fn action(tag: &str, seconds: f64) -> VisualAction {
    VisualAction {
        tag: tag.into(),
        object_type: Some("stove".into()),
        slot: "use".into(),
        started_at: SimTime(START),
        ends_at: SimTime(START + (seconds * 30.0).round() as u64),
    }
}

fn now(scale: TimeScale) -> Now {
    Now {
        t: START as f64,
        seconds: (1.0 / HZ) as f32,
        scale,
        x1: X1_TICKS,
        paused: false,
        held: false,
    }
}

fn held(seconds: f64) -> Now {
    Now {
        t: START as f64 + seconds * 30.0,
        held: true,
        ..now(TimeScale::X1)
    }
}

/// Eine Tätigkeit im Zeitlauf, jeder Schritt ist ein Bild.
struct Film {
    agent: AgentId,
    action: VisualAction,
    now: Now,
    clock: Option<Clock>,
    lengths: Lengths,
}

impl Film {
    fn new(tag: &str, seconds: f64, scale: TimeScale) -> Self {
        Self {
            agent: AgentId(7),
            action: action(tag, seconds),
            now: now(scale),
            clock: None,
            lengths: lengths(),
        }
    }

    fn frame(&mut self) -> Option<Play> {
        if self.clock.is_some() && !self.now.paused {
            self.now.t += rate(&self.now).unwrap() / HZ;
        }
        let clock = Clock::next(self.clock.as_ref(), &self.now, &self.action);
        self.clock = Some(clock);
        play(self.agent, &self.action, &clock, &self.now, &self.lengths)
    }

    /// Alle Bilder bis zum geplanten Ende.
    fn run(&mut self) -> Vec<Option<Play>> {
        let end = self.action.ends_at.ticks() as f64;
        let step = rate(&self.now).unwrap() / HZ;
        let mut out = Vec::new();
        while self.clock.is_none() || self.now.t + step < end {
            out.push(self.frame());
        }
        out
    }
}

/// Die Durchläufe der Geste als (erstes Bild, Zeiten im Clip).
fn gestures(film: &[Option<Play>], clip: Clip) -> Vec<(usize, Vec<f32>)> {
    let mut out: Vec<(usize, Vec<f32>)> = Vec::new();
    let mut before = None;
    for (frame, shown) in film.iter().enumerate() {
        let at = shown.filter(|p| p.clip == clip).map(|p| p.seconds);
        match (at, before) {
            (Some(at), Some(last)) if at >= last => out.last_mut().unwrap().1.push(at),
            (Some(at), _) => out.push((frame, vec![at])),
            _ => {}
        }
        before = at;
    }
    out
}

fn tags(registry: &Registry) -> BTreeSet<&str> {
    let all = registry.interactions.values();
    all.flat_map(|i| &i.actors)
        .map(|a| a.animation.as_str())
        .collect()
}

/// Jeder Tag im Content hat genau einen Eintrag, und jeder Eintrag wird gebraucht.
#[test]
fn jeder_tag_steht_in_der_tabelle() {
    let registry = registry();
    let table: BTreeSet<&str> = ACTS.iter().map(|(tag, _)| *tag).collect();
    assert_eq!(table.len(), ACTS.len(), "ein Tag steht zweimal da");
    assert_eq!(table, tags(&registry));
    // Und jeder Clip kommt vor.
    let mut used = BTreeSet::new();
    for (tag, _) in ACTS {
        for agent in 0..20 {
            for tenth in 0..200 {
                let (action, now) = (action(tag, 20.0), held(f64::from(tenth) / 10.0));
                let clock = Clock::next(None, &now, &action);
                let shown = play(AgentId(agent), &action, &clock, &now, &lengths());
                used.extend(shown.map(|p| p.clip));
            }
        }
    }
    assert_eq!(used, BTreeSet::from(Clip::ALL));
}

/// Dieselben Clips, die das Bauskript überträgt.
#[test]
fn clips_wie_im_bauskript() {
    let plan = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/figures/plan.py");
    let plan = std::fs::read_to_string(plan).unwrap();
    let block = plan.split("\nACTIVITY_CLIPS = {\n").nth(1).unwrap();
    let block = block.split("\n}").next().unwrap();
    let names: BTreeSet<&str> = block
        .lines()
        .map(|l| l.split('"').nth(1).unwrap())
        .collect();
    assert_eq!(names, Clip::ALL.map(Clip::name).into());
    let seamless = plan.split("\nSEAMLESS = (").nth(1).unwrap();
    let seamless = seamless.split(')').next().unwrap();
    let seamless: BTreeSet<&str> = seamless.split('"').skip(1).step_by(2).collect();
    let loops = Clip::ALL.into_iter().filter(|c| c.loops());
    assert_eq!(seamless, loops.map(Clip::name).collect());
}

/// In den Schleifen steht nie eine Geste und umgekehrt.
#[test]
fn schleifen_und_gesten() {
    for (tag, motion) in ACTS {
        match motion {
            Motion::Loop(clip) => assert!(clip.loops(), "{tag}"),
            Motion::Gesture(clip, between) => {
                assert!(!clip.loops(), "{tag}");
                assert!(between.is_none_or(Clip::loops), "{tag}");
            }
            Motion::Seat | Motion::Stand | Motion::Wait => {}
        }
    }
}

#[test]
fn unbekannter_tag_meldet_sich_einmal() {
    let mut unknown = Unknown::default();
    let note = unknown.note("juggle").unwrap();
    assert!(note.contains("`juggle`"), "{note}");
    assert_eq!(unknown.note("juggle"), None);
    assert!(unknown.note("dance").is_some());
    assert_eq!(unknown.note("repair"), None);
    assert_eq!(motion(&action("juggle", 5.0)), Motion::Stand);
    assert_eq!(Film::new("juggle", 5.0, TimeScale::X1).frame(), None);
}

/// Alle `item.*` haben kein Möbel, und bei keinem ist etwas zu sehen. Alle anderen
/// brauchen einen Slot, sonst fielen auch sie weg.
#[test]
fn gegenstaende_spielen_nichts() {
    let mut items = 0;
    for (id, interaction) in &registry().interactions {
        for actor in &interaction.actors {
            let item = id.starts_with("item.");
            assert_eq!(actor.slot.is_empty(), item, "{}", id);
            if item {
                let mut film = Film::new(&actor.animation, 3.0, TimeScale::X1);
                film.action.object_type = None;
                assert!(film.run().iter().all(Option::is_none));
                items += 1;
            }
        }
    }
    assert_eq!(items, 6);
}

fn furnished(registry: &Registry) -> Furnishing {
    city_graybox::furnish_registry(registry, "mini").unwrap().1
}

/// Wer auf den Beinen arbeitet, tut das nicht auf dem Bett, dem Sofa oder der Toilette.
/// Heute betrifft das nur, wer das Bett repariert. Er kniet, der Zugangspunkt ist frei,
/// und das Bett liegt vor ihm.
#[test]
fn handwerker_kniet_neben_dem_bett() {
    let registry = registry();
    let (def, plan) = (
        registry.district("mini").unwrap(),
        registry.district_layout("mini").unwrap(),
    );
    let (gb, furnishing) = city_graybox::furnish_registry(&registry, "mini").unwrap();
    let nav = city_graybox::nav_input(def, plan, &gb, &furnishing);
    let (mut away, mut beds) = (BTreeSet::new(), 0);
    for p in &furnishing.placements {
        for slot in &p.slots {
            for id in &registry.objects[p.object_type.as_str()].interactions {
                let actors = &registry.interactions[id.as_str()].actors;
                let here = actors.iter().filter(|a| a.slots().any(|s| s == slot.slot));
                for actor in here {
                    if site(&actor.animation, slot.pose) == Site::Slot {
                        continue;
                    }
                    away.insert(id.clone());
                    let shown = Film::new(&actor.animation, 80.0, TimeScale::X1).frame();
                    assert_eq!(shown.unwrap().clip, Clip::Kneel);

                    beds += 1;
                    let (foot, yaw) = beside(p, slot).unwrap();
                    let tile = nav.tile(p.place).unwrap();
                    let mesh = GridBackend
                        .build(&tile.input, &NavSettings::default())
                        .unwrap();
                    let [x, z] = slot.access_mm[0];
                    let floor = floor_elevation_mm(p.floor);
                    let view = GridView::decode(&mesh).unwrap();
                    assert!(view.is_walkable_point([x, floor, z]), "{}", p.object);
                    let foot_print = p.footprint.unwrap();
                    assert!(!foot_print.contains_point(x, z), "{}", p.object);
                    // Eine Armlänge weiter vorn ist das Bett.
                    let ahead = Quat::from_rotation_y(yaw.to_radians()) * Vec3::NEG_Z;
                    let hands = foot + ahead * 0.5;
                    let mm = |m: f32| city_graybox::coords::meters_to_mm(f64::from(m));
                    assert!(
                        foot_print.contains_point(mm(hands.x), mm(hands.z)),
                        "{}: {foot} {yaw}",
                        p.object
                    );
                    assert_eq!(mm(foot.y), floor);
                }
            }
        }
    }
    assert_eq!(away, BTreeSet::from(["repair.bed".to_owned()]));
    assert!(beds > 20, "{beds}");
    assert_eq!(site("sleep_lie", SlotPose::Lie), Site::Slot);
    assert_eq!(site("sit_watch", SlotPose::Sit), Site::Slot);
    assert_eq!(site("repair", SlotPose::Stand), Site::Slot);
}

/// Schleifen laufen bei 1× und 5× in Echtzeit, ohne Sprung am Ende des Clips.
#[test]
fn schleifen_in_echtzeit() {
    for (scale, seconds) in [(TimeScale::X1, 20.0), (TimeScale::X5, 100.0)] {
        let film = Film::new("repair", seconds, scale).run();
        assert!(film.len() > 1_100, "{}", film.len());
        let mut last: Option<Play> = None;
        for shown in film {
            let shown = shown.unwrap();
            assert_eq!((shown.clip, shown.fixed), (Clip::Kneel, false));
            assert!((0.0..4.0).contains(&shown.seconds));
            if let Some(last) = last {
                let step = (shown.seconds - last.seconds).rem_euclid(4.0);
                assert!((step - 1.0 / 60.0).abs() < 1e-4, "{scale:?}: {step}");
            }
            last = Some(shown);
        }
    }
}

/// Kochen: Die Geste in ihrem Tempo, dazwischen steht er 1,5 bis 3,5 s, und die letzte
/// wird fertig. An der Theke redet er in den Pausen.
#[test]
fn gesten_mit_pausen() {
    for scale in [TimeScale::X1, TimeScale::X5] {
        let real = 30.0;
        let sim = if scale == TimeScale::X1 {
            real
        } else {
            5.0 * real
        };
        for (tag, between) in [("cook_stand", None), ("counter_serve", Some(Clip::Talk))] {
            let mut pauses = BTreeSet::new();
            for agent in 0..30 {
                let mut film = Film::new(tag, sim, scale);
                film.agent = AgentId(agent);
                let film = film.run();
                let runs = gestures(&film, Clip::Interact);
                assert!(runs.len() >= 6, "{tag} {}", runs.len());
                assert_eq!(runs[0].0, 0, "beginnt sofort");
                for (first, times) in &runs {
                    assert!((59..=61).contains(&times.len()), "{first}: {}", times.len());
                    assert!(times[0] < 0.02 && *times.last().unwrap() > 0.98);
                }
                for pair in runs.windows(2) {
                    let pause = pair[1].0 - pair[0].0 - pair[0].1.len();
                    assert!((89..=211).contains(&pause), "{pause} Bilder");
                    pauses.insert(pause);
                }
                let rest = film
                    .iter()
                    .filter(|p| p.is_none_or(|p| p.clip != Clip::Interact));
                assert!(rest.map(|p| p.map(|p| p.clip)).all(|c| c == between));
            }
            assert!(pauses.len() > 20, "alle im Takt");
        }
    }
}

/// Aufheben: Reicht die Zeit nicht, geht es schneller, höchstens doppelt so schnell. Dann
/// bricht es bei 1× ab, und bei 5× fängt es nicht erst an.
#[test]
fn aufheben_hoechstens_doppelt_so_schnell() {
    // Dauer bei 1×, Tempo, wie weit der Clip (1,5 s) kommt.
    for (seconds, speed, end) in [(3.0, 1.0, 1.5), (1.0, 1.5, 1.5), (0.6, 2.0, 1.2)] {
        let film = Film::new("pick_up", seconds, TimeScale::X1).run();
        let runs = gestures(&film, Clip::PickUp);
        assert_eq!(runs.len(), 1, "{seconds} s");
        let times = &runs[0].1;
        for pair in times.windows(2) {
            let step = f64::from(pair[1] - pair[0]);
            assert!((step - speed / HZ).abs() < 1e-3, "{seconds} s: {step}");
        }
        let last = f64::from(*times.last().unwrap());
        assert!(
            (end - 0.06..end + 1e-3).contains(&last),
            "{seconds} s: {last}"
        );
    }
    // Bei 5× dauern 3 s nur 0,6 s, 5 s noch 1 s.
    let film = Film::new("pick_up", 3.0, TimeScale::X5).run();
    assert!(film.iter().all(Option::is_none));
    let film = Film::new("pick_up", 5.0, TimeScale::X5).run();
    assert_eq!(gestures(&film, Clip::PickUp).len(), 1);
    // An der Ausgabe der Tafel greift man mehrmals zu.
    let film = Film::new("pick_up", 15.0, TimeScale::X1).run();
    assert!(gestures(&film, Clip::PickUp).len() >= 3);
}

/// Passt die Geste gerade so in die Zeit, läuft sie bis zum Ende durch, auch wenn Bilder und
/// Ticks nicht genau zusammenlaufen.
#[test]
fn gerade_passend_bricht_nicht_ab() {
    // Doppelt so schnell braucht sie 0,75 s, also bei 5× 112,5 Ticks von 113.
    for drift in [0.95, 1.05] {
        let mut film = Film::new("pick_up", 113.0 / 30.0, TimeScale::X5);
        film.now.seconds *= drift;
        let film: Vec<_> = (0..60).map(|_| film.frame()).collect();
        let shown = film.iter().take_while(|p| p.is_some()).count();
        assert!(film[shown..].iter().all(Option::is_none), "{drift}");
        let last = film[shown - 1].unwrap().seconds;
        assert!(last > 1.45, "{drift}: endet bei {last}");
    }
}

/// Zieht die Simulation das Ende vor, fängt keine Geste mehr an, die nicht fertig wird.
#[test]
fn vorgezogenes_ende() {
    for ticks in 200..400 {
        let mut film = Film::new("cook_stand", 60.0, TimeScale::X1);
        film.frame();
        film.action.ends_at = SimTime(START + ticks);
        let film = film.run();
        let runs = gestures(&film, Clip::Interact);
        assert!(runs.len() >= 2);
        for (first, times) in runs {
            let last = *times.last().unwrap();
            assert!(
                last > 0.9,
                "Ende nach {ticks}: ab Bild {first} nur bis {last}"
            );
        }
    }
}

/// Eine Stunde am Morgen in `mini` auf echten Wegen und zehn Stunden auf den Linien von LOD 2:
/// Die Szene liefert, was die Zuordnung annimmt. Kein Tag ist unbekannt, und genau
/// Gegenstände haben kein Möbel.
///
/// Eine Interaktion kann schon laufen, während der Körper noch zum Slot geht. Dann fehlt
/// der Anfang der ersten Geste. Beim Greifen ins Regal kommt das nicht vor, dort bliebe
/// sonst kaum etwas übrig.
#[test]
fn ein_tag_in_mini() {
    let (mut items, mut unknown) = (0, Unknown::default());
    let mut late: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (start, hours, step, full) in [
        (SimTime::at(1, 6, 30), 1, 1, true),
        (SimTime::at(1, 6, 0), 10, 4, false),
    ] {
        let args = crate::args::parse(std::iter::empty()).unwrap();
        let (content, mut sim, _) = crate::load(&args, start).unwrap();
        let mut clocks: BTreeMap<AgentId, Clock> = BTreeMap::new();
        for _ in 0..hours * SimTime::TICKS_PER_HOUR / step {
            if full {
                let index = sim.world().resource::<AgentIndex>();
                for id in index.0.keys().copied().collect::<Vec<_>>() {
                    let _ = sim.set_full_for_test(id);
                }
            }
            let to = sim.now() + step;
            sim.run_until(to, true);
            let mut now = now(TimeScale::X1);
            (now.t, now.seconds) = (scene_time(to, 0.0), step as f32 / 30.0);
            let before = std::mem::take(&mut clocks);
            for v in agent_visuals(&sim, &content.registry, "mini", &content.layout, now.t) {
                let Some(action) = &v.action else {
                    continue;
                };
                assert_eq!(unknown.note(&action.tag), None, "{}", v.label);
                assert_eq!(action.object_type.is_none(), action.slot.is_empty());
                items += usize::from(action.object_type.is_none());
                let last = before.get(&v.agent);
                let clock = Clock::next(last, &now, action);
                let new = last.is_none_or(|l| l.started_at != action.started_at);
                if full && new && matches!(motion(action), Motion::Gesture(..)) {
                    let list = late.entry(action.tag.clone()).or_default();
                    list.push(clock.seconds);
                }
                clocks.insert(v.agent, clock);
            }
        }
    }
    assert!(items > 0);
    for (tag, late) in &late {
        let most = late.iter().copied().fold(0.0, f64::max);
        println!("{tag}: {} mal, höchstens {most:.2} s zu spät", late.len());
    }
    assert!(late["pick_up"].iter().all(|s| *s < 0.1), "{late:?}");
}

/// Pause und Zeitraffer halten die Uhr an; danach geht es an derselben Stelle weiter.
#[test]
fn pause_und_zeitraffer() {
    let mut film = Film::new("repair", 200.0, TimeScale::X1);
    let mut before = None;
    for _ in 0..50 {
        before = film.frame();
    }
    let before = before.unwrap();
    film.now.paused = true;
    for _ in 0..5 {
        let shown = film.frame().unwrap();
        assert_eq!(
            shown,
            Play {
                fixed: true,
                ..before
            }
        );
    }
    film.now.paused = false;
    for scale in [TimeScale::X20, TimeScale::X120] {
        film.now.scale = scale;
        let shown = film.frame().unwrap();
        assert_eq!(
            shown,
            Play {
                fixed: true,
                ..before
            }
        );
    }
    film.now.scale = TimeScale::X1;
    let after = film.frame().unwrap();
    let step = (after.seconds - before.seconds).rem_euclid(4.0);
    assert!((step - 1.0 / 60.0).abs() < 1e-4 && !after.fixed);
}

/// Ab 20× keine Gesten, nur was dazwischen zu sehen ist.
#[test]
fn feste_posen_ab_20x() {
    for scale in [TimeScale::X20, TimeScale::X120, TimeScale::Headless] {
        for (tag, want) in [
            ("cook_stand", None),
            ("pick_up", None),
            ("counter_buy", Some(Clip::Talk)),
            ("repair", Some(Clip::Kneel)),
        ] {
            let mut film = Film::new(tag, 600.0, scale);
            film.now.t += 100.0;
            let mut shown = BTreeSet::new();
            let mut clock = None;
            for _ in 0..50 {
                film.now.t += 10.0;
                let next = Clock::next(clock.as_ref(), &film.now, &film.action);
                let play = play(film.agent, &film.action, &next, &film.now, &film.lengths);
                assert!(play.is_none_or(|p| p.fixed));
                shown.insert(play.map(|p| (p.clip, p.seconds.to_bits())));
                clock = Some(next);
            }
            assert_eq!(shown.len(), 1, "{tag} bewegt sich");
            assert_eq!(shown.pop_first().unwrap().map(|(c, _)| c), want, "{tag}");
        }
    }
}

/// Aufnahmen hängen weder an der Stufe noch am Vergleichstempo noch daran, was vorher war,
/// und zeigen dasselbe wie das laufende Spiel bei 1×.
#[test]
fn aufnahmen_sind_wiederholbar() {
    for tag in [
        "repair",
        "cook_stand",
        "counter_serve",
        "pick_up",
        "stand_wait",
    ] {
        let mut film = Film::new(tag, 12.0, TimeScale::X1);
        for _ in 0..700 {
            let live = film.frame();
            let mut still = Now {
                held: true,
                ..film.now
            };
            let old = Clock::next(None, &held(9.0), &film.action);
            let mut shots = Vec::new();
            for (scale, x1, last) in [
                (TimeScale::X1, 30, None),
                (TimeScale::X20, 30, Some(&old)),
                (TimeScale::Headless, 60, Some(&old)),
            ] {
                (still.scale, still.x1) = (scale, x1);
                let clock = Clock::next(last, &still, &film.action);
                shots.push(play(
                    film.agent,
                    &film.action,
                    &clock,
                    &still,
                    &film.lengths,
                ));
            }
            assert!(shots.iter().all(|s| *s == shots[0]), "{tag}: {shots:?}");
            assert!(shots[0].is_none_or(|s| s.fixed));
            if let (Some(live), Some(shot)) = (live, shots[0]) {
                let length = film.lengths.of(shot.clip).unwrap() as f32;
                let apart = (live.seconds - shot.seconds).rem_euclid(length);
                assert_eq!(live.clip, shot.clip);
                assert!(apart.min(length - apart) < 1e-3, "{tag}: {live:?} {shot:?}");
            }
        }
    }
}

/// Beim Warten steht ein Bewohner immer gleich da, und nicht alle gleich.
#[test]
fn warten_je_bewohner() {
    let mut count = BTreeMap::new();
    let mut starts = BTreeSet::new();
    for agent in 0..30 {
        let mut film = Film::new("stand_wait", 8.0, TimeScale::X1);
        film.agent = AgentId(agent);
        let shown: Vec<Clip> = film.run().iter().map(|p| p.unwrap().clip).collect();
        assert!(shown.iter().all(|c| *c == shown[0]));
        *count.entry(shown[0]).or_insert(0) += 1;
        let first = play(
            film.agent,
            &film.action,
            &Clock::next(None, &now(TimeScale::X1), &film.action),
            &now(TimeScale::X1),
            &film.lengths,
        );
        starts.insert(first.unwrap().seconds.to_bits());
    }
    let count: Vec<_> = count.into_iter().collect();
    assert!(
        matches!(count[..], [(Clip::FoldArms, 8..), (Clip::Phone, 8..)]),
        "{count:?}"
    );
    assert_eq!(starts.len(), 30);
}

/// Eine neue Tätigkeit beginnt von vorn, auch am selben Ort; wer mittendrin erscheint, ist
/// schon so weit.
#[test]
fn neue_taetigkeit_beginnt_von_vorn() {
    let mut film = Film::new("cook_stand", 8.0, TimeScale::X1);
    film.run();
    let last = film.clock.unwrap();
    let mut next = film.action.clone();
    (next.started_at, next.ends_at) = (next.ends_at, next.ends_at + 240);
    film.now.t = next.started_at.ticks() as f64;
    let clock = Clock::next(Some(&last), &film.now, &next);
    assert_eq!((clock.seconds, clock.planned), (0.0, 8.0));

    film.now.t += 15.0;
    let clock = Clock::next(None, &film.now, &next);
    assert_eq!((clock.seconds, clock.planned), (0.5, 8.0));
    let shown = play(film.agent, &next, &clock, &film.now, &film.lengths);
    assert_eq!(shown.unwrap().seconds, 0.5);
}

/// Vor dem Beginn, nach dem Ende und ohne Dauer kommt nichts Unsinniges heraus.
#[test]
fn am_rand_der_zeit() {
    for (tag, _) in ACTS {
        for seconds in [0.0, 1.0 / 30.0, 5.0] {
            let action = action(tag, seconds);
            for at in [-0.05, 0.0, seconds, seconds + 0.05, seconds + 1_000.0] {
                for (scale, paused) in [
                    (TimeScale::X1, false),
                    (TimeScale::X1, true),
                    (TimeScale::X5, false),
                    (TimeScale::X20, false),
                    (TimeScale::Headless, false),
                ] {
                    for held in [false, true] {
                        let mut now = Now {
                            paused,
                            held,
                            ..now(scale)
                        };
                        now.t += at * 30.0;
                        let clock = Clock::next(None, &now, &action);
                        let shown = play(AgentId(3), &action, &clock, &now, &lengths());
                        if let Some(shown) = shown {
                            let length = lengths().of(shown.clip).unwrap() as f32;
                            let ok = (0.0..=length).contains(&shown.seconds);
                            assert!(ok, "{tag} {seconds} {at} {scale:?}: {shown:?}");
                        }
                    }
                }
            }
        }
    }
}

/// Eine Datei von früher, nur mit den Pflicht-Clips, liest sich weiter. Dann steht die Figur
/// bei jeder Tätigkeit, und eine Zeile sagt es. Mit einem neuen Clip geht genau der.
#[test]
fn aeltere_clips_gehen_weiter() {
    let of = |clips: &Clips| {
        let by_name = clips.by_name.iter();
        Lengths::new(by_name.map(|(name, clip)| (name.as_str(), clip.duration())))
    };
    let old = of(&Clips::read(&clips().bytes()).unwrap());
    let note = missing(&old, "figures/man_clips.glb").unwrap();
    assert!(note.starts_with("In figures/man_clips.glb fehlen Fixing_Kneeling, Consume, "));
    assert!(!note.contains('\n'));
    assert_eq!(note.matches("PickUp_Table").count(), 1);
    for (tag, _) in ACTS {
        let mut film = Film::new(tag, 10.0, TimeScale::X1);
        film.lengths = old.clone();
        assert!(film.run().iter().all(Option::is_none), "{tag}");
    }

    let mut film = Film::new("counter_buy", 10.0, TimeScale::X1);
    film.lengths = Lengths::new([("Interact", 1.0), ("Idle_Talking_Loop", f32::NAN)]);
    let shown: BTreeSet<_> = film.run().iter().map(|p| p.map(|p| p.clip)).collect();
    assert_eq!(shown, BTreeSet::from([None, Some(Clip::Interact)]));
    let note = missing(&film.lengths, "x").unwrap();
    assert!(!note.contains("Interact") && note.contains("Idle_Talking_Loop"));
    assert_eq!(missing(&lengths(), "x"), None);
}

/// Was der Content an Dauern hergibt: Bei 1× ist zu jeder Tätigkeit an einem Möbel etwas zu
/// sehen, auch bei der kürzesten.
#[test]
fn bei_1x_ist_immer_etwas_zu_sehen() {
    let registry = registry();
    let objects: Vec<_> = furnished(&registry)
        .placements
        .into_iter()
        .map(|p| p.object_type)
        .collect();
    let mut shortest = f64::MAX;
    for (id, interaction) in &registry.interactions {
        if !objects
            .iter()
            .any(|o| registry.objects[o.as_str()].interactions.contains(id))
        {
            continue;
        }
        let ticks = interaction.duration.min_ticks();
        for actor in &interaction.actors {
            if matches!(entry(&actor.animation), Some(Motion::Seat | Motion::Stand)) {
                continue;
            }
            let mut film = Film::new(&actor.animation, ticks as f64 / 30.0, TimeScale::X1);
            assert!(film.frame().is_some(), "{}", id);
            shortest = shortest.min(ticks as f64 / 30.0);
        }
    }
    assert!((0.4..1.0).contains(&shortest), "{shortest} s");
}
