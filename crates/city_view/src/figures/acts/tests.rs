//! Ohne GLB-Dateien und ohne Bevy-App.

use std::path::Path;

use city_content::Registry;
use city_graybox::Furnishing;
use city_nav::{NavBackend, NavSettings};
use city_nav_grid::{GridBackend, GridView};
use city_scene::{Posture, agent_visuals, scene_time};
use city_sim::SimWorld;
use city_sim::population::object_id;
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
    state: Option<State>,
    lengths: Lengths,
}

impl Film {
    fn new(tag: &str, seconds: f64, scale: TimeScale) -> Self {
        Self {
            agent: AgentId(7),
            action: action(tag, seconds),
            now: now(scale),
            state: None,
            lengths: lengths(),
        }
    }

    fn frame(&mut self) -> Option<Play> {
        if self.state.is_some() && !self.now.paused {
            self.now.t += rate(&self.now).unwrap() / HZ;
        }
        self.show(true)
    }

    /// Dasselbe Bild, ohne dass Zeit vergeht; `acts`, ob die Szene die Tätigkeit meldet.
    fn show(&mut self, acts: bool) -> Option<Play> {
        let action = acts.then_some(&self.action);
        let last = self.state.as_ref();
        let state = advance(last, &self.now, self.agent, action, &self.lengths);
        self.state = Some(state);
        state.play
    }

    /// Ein Bild zwischen zwei Aufgaben, in dem er ohne Tätigkeit dasteht.
    fn gap(&mut self) -> Option<Play> {
        self.now.t += rate(&self.now).unwrap() / HZ;
        let state = between(self.state.as_ref(), &self.now, self.agent, &self.lengths);
        self.state = Some(state);
        state.play
    }

    /// Die nächste Tätigkeit beginnt sofort.
    fn next(&mut self, tag: &str, seconds: f64) {
        let start = SimTime(self.now.t.ceil() as u64);
        self.action = VisualAction {
            started_at: start,
            ends_at: start + (seconds * 30.0) as u64,
            ..action(tag, seconds)
        };
    }

    /// War schon da und kommt erst jetzt am Slot an, `ticks` nach dem Beginn.
    fn arrive(&mut self, ticks: u64) {
        self.show(false);
        self.now.t += ticks as f64;
    }

    /// Alle Bilder bis zum geplanten Ende.
    fn run(&mut self) -> Vec<Option<Play>> {
        let end = self.action.ends_at.ticks() as f64;
        let step = rate(&self.now).unwrap() / HZ;
        let mut out = Vec::new();
        while self.state.is_none() || self.now.t + step < end {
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
                let state = advance(None, &now, AgentId(agent), Some(&action), &lengths());
                used.extend(state.play.map(|p| p.clip));
            }
        }
    }
    assert_eq!(used, BTreeSet::from(Clip::ALL));
}

/// Welche Clips zu welchem Tag zu sehen sind, wie in Notiz 0054.
#[test]
fn clips_je_tag() {
    use Clip::*;
    let table: [(&str, &[Clip]); 20] = [
        ("sleep_lie", &[]),
        ("sit_relax", &[]),
        ("toilet_sit", &[]),
        ("shower_stand", &[]),
        ("work_abstract", &[]),
        ("sit_watch", &[FoldArms]),
        ("repair", &[Kneel]),
        ("search_ground", &[Kneel]),
        ("search_bin", &[PickUp]),
        ("pick_up", &[PickUp]),
        ("put_down", &[PickUp]),
        ("eat_stand", &[Consume]),
        ("drink_stand", &[Consume]),
        ("drink", &[Consume]),
        ("stand_wait", &[FoldArms, Phone]),
        ("counter_serve", &[Interact, Talk]),
        ("counter_buy", &[Interact, Talk]),
        ("cook_stand", &[Interact]),
        ("oven_bake", &[Interact]),
        ("wash_stand", &[Interact]),
    ];
    for (tag, want) in table {
        let mut shown = BTreeSet::new();
        for agent in 0..20 {
            let mut film = Film::new(tag, 20.0, TimeScale::X1);
            film.agent = AgentId(agent);
            shown.extend(film.run().into_iter().flatten().map(|p| p.clip));
        }
        assert_eq!(shown, want.iter().copied().collect(), "{tag}");
    }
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

/// Alle `item.*` haben kein Möbel, und nur beim Trinken ist etwas zu sehen. Alle anderen
/// brauchen einen Slot, sonst fielen auch sie weg.
#[test]
fn von_gegenstaenden_nur_das_trinken() {
    let mut items = 0;
    for (id, interaction) in &registry().interactions {
        for actor in &interaction.actors {
            let item = id.starts_with("item.");
            assert_eq!(actor.slot.is_empty(), item, "{}", id);
            if item {
                let mut film = Film::new(&actor.animation, 3.0, TimeScale::X1);
                film.action.slot.clear();
                let drinks = film.run().iter().flatten().any(|p| p.clip == Clip::Consume);
                assert_eq!(drinks, id == "item.consume", "{id}");
                assert_eq!(motion(&film.action) == Motion::Stand, !drinks, "{id}");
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
    let kneeling = ["gig.repair_bed", "repair.bed"].map(str::to_owned);
    assert_eq!(away, BTreeSet::from(kneeling));
    assert!(beds > 20, "{beds}");
    assert_eq!(site("sleep_lie", SlotPose::Lie), Site::Slot);
    assert_eq!(site("sit_watch", SlotPose::Sit), Site::Slot);
    assert_eq!(site("repair", SlotPose::Stand), Site::Slot);
}

/// Ein Bett geht kaputt und wird repariert. Die Szene zeigt den Handwerker dabei liegend auf
/// dem Bett, die Zuordnung kniend davor. Danach geht sein Körper vom Bett herunter, über die
/// Stelle, an der er kniet, und die Szene meldet auf diesem Stück keine Tätigkeit mehr. Wo die
/// Figur so lange bleibt, prüft `motion::tests::handwerker_am_bett`.
#[test]
fn reparatur_am_bett_in_mini() {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    let (content, mut sim, _) = crate::load(&args, SimTime::at(0, 6, 0)).unwrap();
    let furnishing = furnished(&content.registry);
    let mut beds = furnishing.placements.iter();
    let bed = beds.find(|p| p.object == "b_flat_3_bed_1").unwrap();
    assert!(sim.fail_object_for_test(object_id("mini", &bed.object)));
    let see = |sim: &SimWorld| {
        let t = scene_time(sim.now(), 0.0);
        agent_visuals(sim, &content.registry, "mini", &content.layout, t)
    };
    let slot = &bed.slots[0];
    let worker = loop {
        assert!(sim.now() < SimTime::at(5, 0, 0), "niemand repariert");
        sim.run_until(sim.now() + 600, true);
        let repairs = |a: &VisualAction| {
            a.tag == "repair" && a.object_type.as_deref() == Some("bed") && a.slot == slot.slot
        };
        let mut found = see(&sim).into_iter();
        if let Some(v) = found.find(|v| v.action.as_ref().is_some_and(repairs)) {
            break v;
        }
    };
    let action = worker.action.as_ref().unwrap();
    assert!(matches!(worker.posture, Posture::Lying { .. }));
    assert_eq!(site(&action.tag, slot.pose), Site::Access);
    let mut now = now(TimeScale::X1);
    now.t = scene_time(sim.now(), 0.0);
    let state = advance(None, &now, worker.agent, Some(action), &lengths());
    assert_eq!(state.play.unwrap().clip, Clip::Kneel);

    sim.set_full_for_test(worker.agent).unwrap();
    sim.run_until(action.ends_at, true);
    let (foot, _) = beside(bed, slot).unwrap();
    let mut on_bed = 0;
    loop {
        sim.run_until(sim.now() + 1, true);
        let v = see(&sim).into_iter().find(|v| v.agent == worker.agent);
        let v = v.unwrap();
        if v.walked.is_none() {
            assert_eq!(on_bed, 0);
            continue;
        }
        assert_eq!(v.action, None);
        let at = Vec3::new(v.position.x, v.position.y, v.position.z);
        if at.distance(foot) < 0.1 {
            break;
        }
        on_bed += 1;
        assert!(
            on_bed < 30,
            "kommt nicht am Zugangspunkt vorbei: {at} {foot}"
        );
    }
    // 1,3 m in weniger als einer halben Sekunde.
    assert!((10..16).contains(&on_bed), "{on_bed} Ticks");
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
/// Eine Interaktion kann schon laufen, während der Körper noch zum Slot geht. An der Kasse
/// ist trotzdem eine ganze Geste zu sehen. Beim Greifen ins Regal kommt das nicht vor, dort
/// bliebe sonst kaum etwas übrig.
#[test]
fn ein_tag_in_mini() {
    let (mut items, mut unknown) = (0, Unknown::default());
    let mut late: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    // Je Kauf die Stellen in `Interact`.
    let mut paid: BTreeMap<(AgentId, SimTime), Vec<f32>> = BTreeMap::new();
    for (start, hours, step, full) in [
        (SimTime::at(1, 7, 0), 1, 1, true),
        (SimTime::at(1, 6, 0), 10, 4, false),
    ] {
        let args = crate::args::parse(std::iter::empty()).unwrap();
        let (content, mut sim, _) = crate::load(&args, start).unwrap();
        let mut states: BTreeMap<AgentId, State> = BTreeMap::new();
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
            let before = std::mem::take(&mut states);
            for v in agent_visuals(&sim, &content.registry, "mini", &content.layout, now.t) {
                let last = before.get(&v.agent);
                let state = advance(last, &now, v.agent, v.action.as_ref(), &lengths());
                states.insert(v.agent, state);
                let Some(action) = &v.action else {
                    continue;
                };
                assert_eq!(unknown.note(&action.tag), None, "{}", v.label);
                // Der Papierkorb hat keinen Slot, sonst hat genau ein Gegenstand kein Möbel.
                let slotless = action
                    .object_type
                    .as_deref()
                    .is_none_or(|o| o == "street_trash_can");
                assert_eq!(slotless, action.slot.is_empty(), "{action:?}");
                items += usize::from(action.object_type.is_none());
                // Was vorher schon lief, sagt nichts über die Ankunft.
                if !full || action.started_at < start {
                    continue;
                }
                if last.is_none_or(|l| l.started_at != state.started_at) {
                    let ticks = to - action.started_at;
                    late.entry(action.tag.clone()).or_default().push(ticks);
                }
                if action.tag == "counter_buy" {
                    let times = paid.entry((v.agent, action.started_at)).or_default();
                    let shown = state.play.filter(|p| p.clip == Clip::Interact);
                    times.extend(shown.map(|p| p.seconds));
                }
            }
        }
    }
    assert!(items > 0);
    for (tag, late) in &late {
        let most = late.iter().max().unwrap();
        println!("{tag}: {} mal, höchstens {most} Ticks zu spät", late.len());
    }
    assert!(late["pick_up"].iter().all(|ticks| *ticks <= 3), "{late:?}");
    assert!(late["counter_buy"].iter().all(|ticks| *ticks > 30));
    assert!(paid.len() >= 4);
    for (who, times) in &paid {
        let whole = times.iter().any(|s| *s < 0.05) && times.iter().any(|s| *s > 0.95);
        assert!(whole, "{who:?}: {times:?}");
    }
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

/// In der Pause ändert auch eine andere Stufe nichts, weder an einer Geste noch zwischen
/// zweien. Danach geht es dort weiter.
#[test]
fn stufe_in_der_pause_aendert_nichts() {
    for (tag, seconds) in [("pick_up", 2.0), ("cook_stand", 20.0), ("counter_buy", 5.0)] {
        for frames in [30, 100] {
            for scale in [TimeScale::X5, TimeScale::X20, TimeScale::Headless] {
                let mut film = Film::new(tag, seconds, TimeScale::X1);
                let before = (0..frames).map(|_| film.frame()).last().unwrap();
                film.now.paused = true;
                for scale in [scale, TimeScale::X1, scale] {
                    film.now.scale = scale;
                    let shown = film.frame();
                    assert!(shown.is_none_or(|p| p.fixed));
                    let at = |p: Option<Play>| p.map(|p| (p.clip, p.seconds));
                    assert_eq!(at(shown), at(before), "{tag} {frames} {scale:?}");
                }
                (film.now.paused, film.now.scale) = (false, TimeScale::X1);
                if let (Some(before), Some(after)) = (before, film.frame()) {
                    let step = after.seconds - before.seconds;
                    assert!((step - 1.0 / 60.0).abs() < 1e-4, "{tag}: {step}");
                }
            }
        }
    }
}

/// Zwischen 1× und 5× läuft eine Geste ohne Sprung in ihrem Tempo weiter, und keine setzt
/// mittendrin ein. Nach dem Zeitraffer beginnt eine neue.
#[test]
fn stufenwechsel_ohne_sprung() {
    // Bei 1,5 s Dauer ist sie auf das Doppelte beschleunigt.
    for (tag, seconds, length, speed) in [
        ("pick_up", 4.0, 2.0, 1.0),
        ("pick_up", 1.5, 3.0, 2.0),
        ("cook_stand", 30.0, 1.0, 1.0),
    ] {
        for (from, to) in [
            (TimeScale::X1, TimeScale::X5),
            (TimeScale::X5, TimeScale::X1),
        ] {
            for frames in 1..60 {
                let mut film = Film::new(tag, seconds, from);
                film.lengths = Lengths::new([("PickUp_Table", length), ("Interact", length)]);
                let mut last = (0..frames).map(|_| film.frame()).last().unwrap();
                film.now.scale = to;
                while film.now.t < film.action.ends_at.ticks() as f64 {
                    let shown = film.frame();
                    match (last, shown) {
                        (Some(last), Some(shown)) => {
                            let step = f64::from(shown.seconds - last.seconds);
                            // Ganz am Schluss der Tätigkeit bleibt ihr letztes Bild stehen.
                            let ended = shown.seconds == length && step >= 0.0;
                            let ok = ended || (step - speed / HZ).abs() < 1e-3;
                            assert!(ok, "{tag} {from:?} Bild {frames}: {step}");
                        }
                        (None, Some(shown)) => assert!(shown.seconds < 0.04, "{shown:?}"),
                        (Some(last), None) => assert!(last.seconds > length - 0.05),
                        (None, None) => {}
                    }
                    last = shown;
                }
            }
        }
    }

    let mut film = Film::new("cook_stand", 100.0, TimeScale::X1);
    let before = (0..30).map(|_| film.frame()).last().unwrap();
    assert!(before.is_some());
    film.now.scale = TimeScale::X20;
    assert_eq!(film.frame(), None);
    film.now.scale = TimeScale::X1;
    let film: Vec<_> = (0..300).map(|_| film.frame()).collect();
    let runs = gestures(&film, Clip::Interact);
    assert!((85..=211).contains(&runs[0].0), "{}", runs[0].0);
    assert!(runs[0].1[0] < 0.02 && runs[0].1.len() >= 59);
}

/// Mit `--x1 60` vergehen doppelt so viele Ticks je Echtsekunde. Die Gesten bleiben gleich
/// schnell, es passen nur weniger hinein.
#[test]
fn vergleichstempo() {
    let film = |tag, seconds| {
        let mut film = Film::new(tag, seconds, TimeScale::X1);
        film.now.x1 = 60;
        film
    };
    let shown = film("cook_stand", 20.0).run();
    assert!((595..=600).contains(&shown.len()), "{}", shown.len());
    let runs = gestures(&shown, Clip::Interact);
    assert!(
        runs.iter()
            .all(|(_, times)| (59..=61).contains(&times.len()))
    );
    // Von 2 s bleibt eine, der Clip dauert 1,5 s.
    let shown = film("pick_up", 2.0).run();
    let times = &gestures(&shown, Clip::PickUp)[0].1;
    assert!((f64::from(times[1] - times[0]) - 1.5 / HZ).abs() < 1e-3);
    // Wer mittendrin erscheint, rechnet mit demselben Tempo.
    let mut film = film("cook_stand", 20.0);
    film.now.t += 30.0;
    assert_eq!(film.show(true).unwrap().seconds, 0.5);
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
            for _ in 0..50 {
                film.now.t += 10.0;
                let play = film.show(true);
                assert!(play.is_none_or(|p| p.fixed));
                shown.insert(play.map(|p| (p.clip, p.seconds.to_bits())));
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
    for (tag, seconds) in [
        ("repair", 12.0),
        ("cook_stand", 12.0),
        ("counter_serve", 12.0),
        ("pick_up", 12.0),
        // Bei 5× passte sie nicht.
        ("pick_up", 0.7),
        ("stand_wait", 12.0),
    ] {
        let mut film = Film::new(tag, seconds, TimeScale::X1);
        for _ in 0..(seconds * HZ) as u32 - 20 {
            let live = film.frame();
            let mut still = Now {
                held: true,
                ..film.now
            };
            let mut shots = Vec::new();
            for (scale, x1, last) in [
                (TimeScale::X1, 30, None),
                (TimeScale::X5, 30, film.state.as_ref()),
                (TimeScale::X20, 30, film.state.as_ref()),
                (TimeScale::Headless, 60, film.state.as_ref()),
            ] {
                (still.scale, still.x1) = (scale, x1);
                let action = Some(&film.action);
                shots.push(advance(last, &still, film.agent, action, &film.lengths).play);
            }
            assert!(shots.iter().all(|s| *s == shots[0]), "{tag}: {shots:?}");
            assert!(shots[0].is_none_or(|s| s.fixed));
            assert_eq!(live.map(|p| p.clip), shots[0].map(|p| p.clip), "{tag}");
            if let (Some(live), Some(shot)) = (live, shots[0]) {
                let length = film.lengths.of(shot.clip).unwrap() as f32;
                let apart = (live.seconds - shot.seconds).rem_euclid(length);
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
        (film.state, film.now.t) = (None, START as f64);
        let first = film.frame();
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
    let ends = film.action.ends_at;
    (film.action.started_at, film.action.ends_at) = (ends, ends + 240);
    film.now.t = ends.ticks() as f64;
    assert_eq!(film.show(true).unwrap().seconds, 0.0);

    film.now.t += 15.0;
    film.state = None;
    let shown = film.show(true).unwrap();
    assert_eq!((shown.clip, shown.seconds), (Clip::Interact, 0.5));
}

/// Unterbricht die nächste Aufgabe eine Geste, endet sie erst und beginnt dann neu, mit und
/// ohne Lücke dazwischen. Eine Schleife läuft weiter, wo sie war. Eine andere Geste und was
/// nach einem Weg kommt, beginnt dagegen von vorn.
#[test]
fn naechste_aufgabe_ohne_sprung() {
    for (scale, gap) in [
        (TimeScale::X1, 0),
        (TimeScale::X1, 4),
        (TimeScale::X5, 0),
        (TimeScale::X5, 1),
    ] {
        let mut film = Film::new("counter_serve", 600.0, scale);
        for _ in 0..30 {
            film.frame();
        }
        let mut shown = vec![film.state.unwrap().play.unwrap()];
        shown.extend((0..gap).map(|_| film.gap().unwrap()));
        film.next("counter_buy", 100.0);
        shown.extend((0..80).map(|_| film.frame().unwrap()));
        assert!(shown.iter().all(|p| p.clip == Clip::Interact));
        let mut again = 0;
        for pair in shown.windows(2) {
            let step = f64::from(pair[1].seconds - pair[0].seconds);
            if step < 0.0 {
                assert!(pair[0].seconds > 0.98 && pair[1].seconds < 0.02, "{pair:?}");
                again += 1;
            } else {
                assert!((step - 1.0 / HZ).abs() < 1e-3, "{pair:?}");
            }
        }
        assert_eq!(again, 1, "{scale:?} {gap}");

        let mut film = Film::new("sit_watch", 600.0, scale);
        let mut last = (0..50).map(|_| film.frame()).last().unwrap().unwrap();
        for bild in 0..gap + 20 {
            if bild == gap {
                film.next("sit_watch", 600.0);
            }
            let play = if bild < gap { film.gap() } else { film.frame() };
            let play = play.unwrap();
            let step = f64::from(play.seconds - last.seconds).rem_euclid(2.0);
            assert!((step - 1.0 / HZ).abs() < 1e-3, "{last:?} {play:?}");
            last = play;
        }

        let mut film = Film::new("counter_serve", 600.0, scale);
        for _ in 0..30 {
            film.frame();
        }
        film.next("eat_stand", 100.0);
        let eats = film.frame().unwrap();
        assert_eq!((eats.clip, eats.seconds), (Clip::Consume, 0.0));
        film.show(false);
        film.next("eat_stand", 100.0);
        assert_eq!(film.show(true).unwrap().seconds, 0.0);
    }
}

/// Ohne nächste Aufgabe endet die Anzeige nach zwei Ticks, und so lange beginnt keine Geste.
/// Endet eine gerade, bleibt ihr letztes Bild stehen, statt dass er kurz redet. In der Pause
/// ändert sich nichts, in Aufnahmen gibt es das alles nicht.
#[test]
fn luecke_haelt_zwei_ticks() {
    // Mitten in der Geste (1 s), an ihrem Ende und beim Reden.
    for (frames, want) in [(30, Clip::Interact), (60, Clip::Interact), (90, Clip::Talk)] {
        let mut film = Film::new("counter_serve", 600.0, TimeScale::X1);
        for _ in 0..frames {
            film.frame();
        }
        let shown: Vec<_> = (0..4).map(|_| film.gap().unwrap()).collect();
        assert!(shown.iter().all(|p| p.clip == want), "{frames}: {shown:?}");
        assert!(shown.is_sorted_by(|a, b| a.seconds <= b.seconds));

        let held = Now {
            held: true,
            ..film.now
        };
        let last = film.state.as_ref();
        assert_eq!(between(last, &held, film.agent, &film.lengths).play, None);
        film.now.paused = true;
        for _ in 0..9 {
            let still = film.gap().unwrap();
            assert_eq!((still.seconds, still.fixed), (shown[3].seconds, true));
        }
        film.now.t = START as f64 + 2_000.0;
        film.now.paused = false;
        assert_eq!(film.gap(), None);
        assert_eq!(film.state, Some(State::default()));
    }

    // Vor der ersten Geste einer Tätigkeit, die schon vorbei ist.
    let mut film = Film::new("counter_serve", 600.0, TimeScale::X20);
    film.frame();
    film.now.scale = TimeScale::X1;
    for _ in 0..4 {
        assert_eq!(film.gap().unwrap().clip, Clip::Talk);
    }
}

/// An der Kasse läuft die Interaktion schon rund 47 Ticks, bis der Kunde dasteht. Er zeigt
/// trotzdem bei jeder Dauer aus dem Content eine ganze Geste, und das sofort.
#[test]
fn wer_spaet_ankommt_zeigt_eine_ganze_geste() {
    let duration = registry().interactions["checkout.pay"].duration.min_ticks();
    assert_eq!(duration, 80);
    for length in [1.0, 1.5, 2.0] {
        for ticks in duration..=2 * duration + 20 {
            for agent in 0..20 {
                let mut film = Film::new("counter_buy", ticks as f64 / 30.0, TimeScale::X1);
                film.agent = AgentId(agent);
                film.lengths = Lengths::new([("Interact", length), ("Idle_Talking_Loop", 2.5)]);
                film.arrive(47);
                let shown = film.run();
                let runs = gestures(&shown, Clip::Interact);
                assert_eq!(runs[0].0, 0);
                for (_, times) in runs {
                    let whole = times[0] < 0.04 && *times.last().unwrap() > length - 0.07;
                    assert!(whole, "{length} s, {ticks} Ticks: {times:?}");
                }
            }
        }
    }
    // Beim Schnellerwerden zählt nur, was noch übrig ist: 33 Ticks für 1,5 s.
    let mut film = Film::new("counter_buy", 80.0 / 30.0, TimeScale::X1);
    film.lengths = Lengths::new([("Interact", 1.5)]);
    film.arrive(47);
    let (first, second) = (film.show(true).unwrap(), film.frame().unwrap());
    let speed = f64::from(second.seconds - first.seconds) * HZ;
    assert!((speed - 1.5 / 1.1).abs() < 1e-3, "{speed}");
    // Aufnahmen kennen die Ankunft nicht, für sie ist die Geste nach 1,5 s vorbei.
    film.now.held = true;
    assert_eq!(film.show(true), None);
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
                        let state = advance(None, &now, AgentId(3), Some(&action), &lengths());
                        if let Some(shown) = state.play {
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
