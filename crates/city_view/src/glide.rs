//! Weiche Übergänge der Kapseln: Springt die Lage eines Bewohners in der
//! [`CurrentScene`], gleitet er von dort, wo man ihn zuletzt sah, in
//! [`GLIDE_SECONDS`] zur neuen Stelle.
//!
//! Die Szene kennt nur den Zustand zu einem Zeitpunkt. In LOD 2 führen Wege von
//! Standpunkt zu Standpunkt, wer etwas tut, steht aber am Slot; beim Wechsel der
//! Stufe liegt der Körper neben der Linie von LOD 2 (Notiz 0040). Dazwischen lägen
//! Sprünge.
//!
//! Läuft gleich nach der Szene und vor allem, was sie liest: Kapseln, Schilder
//! und Folgekamera sehen dieselbe Lage. Nur Ansicht, in Aufnahmen aus.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use city_core::{AgentId, PlaceId};
use city_scene::{AgentVisual, Posture, Scene, VisualState, scene_time};

use crate::bridge::{Clockwork, CurrentScene, Sim};

/// Dauer eines Übergangs in Echtsekunden.
pub const GLIDE_SECONDS: f32 = 0.25;
/// Weiter gleitet niemand (Meter): Das sähe nach Flug aus. In `mini` sind es
/// vom Slot zum Standpunkt höchstens 6,02 m, im Wohnzimmer zum Kühlschrank oft
/// 6,503 m.
const MAX_GLIDE: f32 = 6.75;
/// So weit geht ein Bewohner höchstens je Tick (Meter): das Höchsttempo der
/// Körper mit etwas Luft für Rundung. Mehr ist ein Sprung.
const REACH_PER_TICK: f32 = 0.125;
/// Sprünge darunter sieht man nicht (Meter).
const REACH_MIN: f32 = 0.02;
/// Kosinus der kleinsten Drehung, für die sich [`Glide::turning`] Zeit nimmt (10°).
const TURN_COS: f32 = 0.985;
/// Laufen mehr Ticks je Echtsekunde, gleitet niemand: Bei 120× (3600) dauern
/// Wege kaum länger als der Übergang. Bei 20× sind es 600.
const MAX_TICKS_PER_S: f64 = 1_000.0;
/// So lange bleibt stehen, wer zwischen zwei Aufgaben keinen Task hat. Die
/// nächste kommt meist einen Tick später.
pub const HOLD_TICKS: f64 = 2.0;

/// Lage, Blick und Haltung aus der Szene.
#[derive(Clone, Copy, Debug)]
struct Pose {
    position: Vec3,
    yaw: f32,
    posture: Posture,
    floor: i8,
    place: PlaceId,
}

impl Pose {
    fn of(v: &AgentVisual) -> Self {
        Self {
            position: Vec3::new(v.position.x, v.position.y, v.position.z),
            yaw: v.yaw,
            posture: v.posture,
            floor: v.floor,
            place: v.place,
        }
    }
}

/// Was von einem Sprung noch übrig ist.
#[derive(Clone, Copy, Debug)]
struct Rest {
    /// Von der neuen zur zuletzt gezeigten Lage.
    way: Vec3,
    /// Dasselbe für den Blick (Grad, −180 bis 180).
    turn: f32,
    /// Echtsekunden seit dem Sprung.
    age: f32,
}

/// Ein sichtbarer Bewohner im letzten Frame.
#[derive(Clone, Copy, Debug)]
struct Track {
    /// Lage ohne den Übergang.
    pose: Pose,
    shown: Vec3,
    shown_yaw: f32,
    rest: Option<Rest>,
    /// Seit wann er keinen Task hat (Ticks).
    idle_since: Option<f64>,
}

/// Gedächtnis der Übergänge, je sichtbarem Bewohner.
#[derive(Resource, Clone, Debug, Default)]
pub struct Glide {
    /// In der Pause steht auch, wer gerade gleitet. Das setzen nur die Figuren
    /// ([`crate::figures::show`]): Ihre Beine stehen dann, und der Körper rutschte weiter.
    /// Kapseln gleiten zu Ende.
    pub rests_in_pause: bool,
    /// Wer an einem Platz zum Sitzen steht. Er dreht sich dort in [`GLIDE_SECONDS`] um, auch
    /// wenn die Lage kaum springt; sonst stünde er im nächsten Bild andersherum. Auch das
    /// setzen nur die Figuren ([`crate::figures`]), je Bild.
    pub turning: BTreeSet<AgentId>,
    time: f64,
    tracks: BTreeMap<AgentId, Track>,
}

impl Glide {
    /// Ein anderer Spielstand: Niemand gleitet von dort, wo er im alten war.
    pub fn restart(&mut self) {
        *self = Self {
            rests_in_pause: self.rests_in_pause,
            ..Self::default()
        };
    }

    /// Glättet die Szene zur Zeit `t` (Ticks, [`scene_time`]), `seconds`
    /// Echtsekunden nach der letzten.
    pub fn apply(&mut self, scene: &mut Scene, t: f64, seconds: f32) {
        let ticks = (t - self.time).max(0.0);
        self.time = t;
        // Wer fehlt (Außenwelt, Tram), fällt heraus und erscheint danach neu.
        let last = std::mem::take(&mut self.tracks);
        for v in &mut scene.agents {
            let track = last.get(&v.agent);
            let turns = self.turning.contains(&v.agent);
            let track = follow(track, v, turns, t, (ticks, seconds));
            self.tracks.insert(v.agent, track);
        }
    }

    /// Waagerechte Länge des Übergangs, in dem ein Bewohner gerade gleitet (Meter).
    pub fn way(&self, agent: AgentId) -> Option<f32> {
        let rest = self.tracks.get(&agent)?.rest?;
        Some(rest.way.xz().length())
    }
}

/// So weit kann jemand in `ticks` gehen.
pub fn reach(ticks: f64) -> f32 {
    REACH_MIN + REACH_PER_TICK * ticks as f32
}

fn follow(
    last: Option<&Track>,
    v: &mut AgentVisual,
    turns: bool,
    t: f64,
    (ticks, seconds): (f64, f32),
) -> Track {
    let mut pose = Pose::of(v);
    let idle = v.state == VisualState::Idle;
    let idle_since = idle.then(|| last.and_then(|l| l.idle_since).unwrap_or(t));
    let mut rest = None;
    if let Some(last) = last {
        let old = last.pose;
        // Ohne Task fehlt der Slot; bis zur nächsten Aufgabe bleibt er dort.
        let holds = idle_since.is_some_and(|since| t < since + HOLD_TICKS)
            && (old.place, old.floor) == (pose.place, pose.floor)
            && old.position.distance(pose.position) > reach(ticks.min(HOLD_TICKS));
        if holds {
            pose = old;
        }
        rest = last.rest;
        let turned = turns
            && (Vec2::from_angle(old.yaw.to_radians()))
                .dot(Vec2::from_angle(pose.yaw.to_radians()))
                < TURN_COS;
        if turned || old.position.distance(pose.position) > reach(ticks) {
            let way = last.shown - pose.position;
            rest = (old.floor == pose.floor && way.length() <= MAX_GLIDE).then(|| Rest {
                way,
                turn: (last.shown_yaw - pose.yaw + 180.0).rem_euclid(360.0) - 180.0,
                age: 0.0,
            });
        }
    }
    let rest = rest
        .filter(|_| ticks <= MAX_TICKS_PER_S * f64::from(seconds))
        .map(|r| Rest {
            age: r.age + seconds,
            ..r
        })
        .filter(|r| r.age < GLIDE_SECONDS);
    let (mut shown, mut shown_yaw, mut posture) = (pose.position, pose.yaw, pose.posture);
    if let Some(rest) = rest {
        let x = rest.age / GLIDE_SECONDS;
        let left = 1.0 - x * x * (3.0 - 2.0 * x);
        shown += rest.way * left;
        shown_yaw = (shown_yaw + rest.turn * left).rem_euclid(360.0);
        // Sitzen und Liegen erst am Slot, wie bei echten Wegen.
        posture = Posture::Standing;
    }
    v.position = city_core::Vec3::new(shown.x, shown.y, shown.z);
    (v.yaw, v.posture) = (shown_yaw, posture);
    Track {
        pose,
        shown,
        shown_yaw,
        rest,
        idle_since,
    }
}

/// Glättet die [`CurrentScene`] des Frames.
pub fn soften(
    time: Res<Time<Real>>,
    sim: Res<Sim>,
    clock: Res<Clockwork>,
    mut glide: ResMut<Glide>,
    mut current: ResMut<CurrentScene>,
) {
    // In Aufnahmen zeigt jedes Bild genau die Szene seines Zeitpunkts.
    if clock.held {
        return;
    }
    let t = scene_time(sim.0.now(), clock.fraction());
    let rests = glide.rests_in_pause && clock.paused;
    let seconds = if rests { 0.0 } else { time.delta_secs() };
    glide.apply(&mut current.0, t, seconds);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;
    use crate::bridge::{BridgePlugin, Content};
    use crate::focus::FocusWish;
    use bevy::time::TimeUpdateStrategy;
    use city_core::{SimTime, TimeScale};
    use city_scene::{SceneCounters, role_color};
    use std::time::Duration;

    const START: Vec3 = Vec3::new(1.0, 3.0, 2.0);
    const BED: Posture = Posture::Lying { surface: 0.5 };

    fn visual(position: Vec3, yaw: f32) -> AgentVisual {
        AgentVisual {
            agent: AgentId(7),
            position: city_core::Vec3::new(position.x, position.y, position.z),
            yaw,
            posture: Posture::Standing,
            floor: 1,
            building: None,
            place: PlaceId(1),
            bound_for: None,
            color: role_color(None),
            label: String::new(),
            state: VisualState::Interacting,
            asleep: false,
            gender: None,
            action: None,
            walked: None,
            slot_step: None,
            luggage: false,
        }
    }

    fn show(glide: &mut Glide, v: AgentVisual, t: f64, seconds: f32) -> AgentVisual {
        let mut scene = Scene {
            agents: vec![v],
            counters: SceneCounters::default(),
            clock: String::new(),
        };
        glide.apply(&mut scene, t, seconds);
        scene.agents.remove(0)
    }

    fn at(v: &AgentVisual) -> Vec3 {
        Vec3::new(v.position.x, v.position.y, v.position.z)
    }

    /// Vom Standpunkt ans Bett: Bei jeder Bildrate gleitet er stehend und immer
    /// näher heran, dreht sich über den kürzeren Weg und liegt nach
    /// [`GLIDE_SECONDS`] genau dort, wo die Szene ihn zeigt.
    #[test]
    fn gleitet_und_endet_auf_der_szene() {
        for hz in [30.0_f32, 60.0, 144.0] {
            let seconds = 1.0 / hz;
            let tps = TimeScale::X5.ticks_per_real_second().unwrap();
            let ticks = f64::from(tps as f32 / hz);
            let mut glide = Glide::default();
            show(&mut glide, visual(START, 350.0), 100.0, seconds);
            let mut bed = visual(START + Vec3::new(3.0, 0.0, 0.0), 20.0);
            bed.posture = BED;
            let (mut last, mut frames) = (0.0, 0);
            loop {
                frames += 1;
                let t = 100.0 + ticks * f64::from(frames);
                let v = show(&mut glide, bed.clone(), t, seconds);
                if v == bed {
                    break;
                }
                let way = at(&v).x - START.x;
                assert!(way > last && way < 3.0, "{hz} Hz: {way} nach {last}");
                assert!(way - last < 3.0 * 7.0 * seconds, "{hz} Hz: {way}");
                assert!(v.yaw >= 350.0 || v.yaw <= 20.0, "{}", v.yaw);
                assert_eq!(v.posture, Posture::Standing);
                last = way;
            }
            let end = (GLIDE_SECONDS * hz).ceil() as i32;
            assert!((end..=end + 1).contains(&frames), "{hz} Hz: {frames}");
        }
    }

    /// Am Platz zum Sitzen dreht er sich weich um, ohne vom Fleck zu kommen, und wackelt bei
    /// kleinen Drehungen nicht. Ohne Figuren steht er wie immer sofort andersherum.
    #[test]
    fn umdrehen_am_platz() {
        for (yaw, turns, soft) in [
            (180.0, true, true),
            (8.0, true, false),
            (180.0, false, false),
        ] {
            let mut glide = Glide::default();
            if turns {
                glide.turning.insert(AgentId(7));
            }
            show(&mut glide, visual(START, 0.0), 0.0, 1.0 / 60.0);
            let (mut last, mut frames) = (0.0, 0);
            while last != yaw {
                frames += 1;
                let t = f64::from(frames) / 2.0;
                let v = show(&mut glide, visual(START, yaw), t, 1.0 / 60.0);
                let turned = (v.yaw - last + 180.0).rem_euclid(360.0) - 180.0;
                assert!(!soft || turned.abs() < 25.0, "{turned}°");
                assert_eq!(at(&v), START);
                last = v.yaw;
            }
            let want = if soft { 15..=16 } else { 1..=1 };
            assert!(want.contains(&frames), "{yaw}°, {turns}: {frames}");
        }
    }

    /// Wer geht, bleibt unverändert, auch beim Höchsttempo. Beim Aufbruch vom
    /// Slot gleitet er in seinen laufenden Weg hinein.
    #[test]
    fn wege_bleiben_und_werden_eingeholt() {
        let mut glide = Glide::default();
        for tick in 0..50_i16 {
            let v = visual(START + Vec3::X * 0.12 * f32::from(tick), 90.0);
            assert_eq!(show(&mut glide, v.clone(), tick.into(), 0.02), v);
        }
        let far = |tick: i16| {
            visual(
                START + Vec3::new(5.88, 0.0, 4.0 + 0.1 * f32::from(tick - 50)),
                0.0,
            )
        };
        let mut last = f32::MAX;
        for tick in 50..70 {
            let v = far(tick);
            let shown = show(&mut glide, v.clone(), tick.into(), 0.02);
            let rest = at(&shown).distance(at(&v));
            assert!(rest < last || rest == 0.0, "{rest} nach {last}");
            assert_eq!(rest == 0.0, tick >= 62, "{tick}: {rest}");
            last = rest;
        }
    }

    /// Kein Gleiten beim ersten Erscheinen, nach einer Lücke, in ein anderes
    /// Stockwerk, über mehr als [`MAX_GLIDE`] und bei 120×.
    #[test]
    fn manches_springt_weiter() {
        let near = visual(START + Vec3::X * 3.0, 0.0);
        let mut up = near.clone();
        up.floor = 2;
        let far = visual(START + Vec3::X * 7.0, 0.0);
        let fast = f64::from(TimeScale::X120.ticks_per_real_second().unwrap());
        for (next, ticks, seconds) in [
            (&up, 2.0, 0.02),
            (&far, 2.0, 0.02),
            (&near, fast * 0.005, 0.005),
        ] {
            let mut glide = Glide::default();
            let first = visual(START, 0.0);
            assert_eq!(show(&mut glide, first.clone(), 5.0, 0.02), first);
            let v = show(&mut glide, next.clone(), 5.0 + ticks, seconds);
            assert_eq!(&v, next);
        }
        let mut glide = Glide::default();
        show(&mut glide, visual(START, 0.0), 5.0, 0.02);
        let mut empty = CurrentScene::default().0;
        glide.apply(&mut empty, 6.0, 0.02);
        assert_eq!(show(&mut glide, near.clone(), 7.0, 0.02), near);
    }

    /// Zwischen zwei Aufgaben ohne Task: Er bleibt am Slot, höchstens zwei Ticks,
    /// und geht danach zum Standpunkt.
    #[test]
    fn haelt_zwischen_zwei_aufgaben() {
        let mut slot = visual(START, 90.0);
        slot.posture = BED;
        let mut idle = visual(START + Vec3::X * 3.0, 0.0);
        idle.state = VisualState::Idle;
        let held = |v: &AgentVisual| {
            (v.position, v.yaw, v.posture) == (slot.position, slot.yaw, slot.posture)
        };
        let mut glide = Glide::default();
        show(&mut glide, slot.clone(), 9.6, 0.02);
        for t in [10.0, 10.4, 10.8] {
            assert!(held(&show(&mut glide, idle.clone(), t, 0.02)), "{t}");
        }
        assert_eq!(show(&mut glide, slot.clone(), 11.2, 0.02), slot);

        for t in [12.0, 13.0, 13.9] {
            assert!(held(&show(&mut glide, idle.clone(), t, 0.02)), "{t}");
        }
        let v = show(&mut glide, idle.clone(), 14.1, 0.02);
        assert!(!held(&v) && v.posture == Posture::Standing);
        assert_eq!(show(&mut glide, idle.clone(), 20.0, 0.3), idle);
        // Wer schon länger nichts tut, wird nicht noch einmal gehalten.
        let mut other = idle.clone();
        other.position = city_core::Vec3::new(START.x, START.y, START.z + 2.0);
        assert_ne!(show(&mut glide, other, 20.5, 0.02), idle);
    }

    /// Die Welt des Spiels ab `start`, ohne Bild und ohne Tasten.
    fn app(start: SimTime, clock: Clockwork) -> App {
        let (content, sim, _) = crate::load(&Args::default(), start).unwrap();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
                1.0 / 60.0,
            )))
            .insert_resource(Sim(sim))
            .insert_resource(content)
            .insert_resource(clock)
            .add_plugins(BridgePlugin);
        app.update();
        app
    }

    fn scene(app: &App) -> &Scene {
        &app.world().resource::<CurrentScene>().0
    }

    /// Jemand kocht am Morgen am Herd. Beim Wechsel von 1× auf 5× und zurück
    /// bleiben Lage, Blick und Haltung in jedem Frame gleich. Kochen mehrere,
    /// verfolgt der Test den ersten davon.
    #[test]
    fn koch_bleibt_am_herd() {
        let mut app = app(SimTime::at(1, 6, 5), Clockwork::new(TimeScale::X1));
        let cooking = |v: &&AgentVisual| v.label.contains("Kochen");
        let first = scene(&app).agents.iter().find(cooking);
        let first = first.expect("jemand kocht").clone();
        app.world_mut()
            .resource_scope(|world, mut clock: Mut<Clockwork>| {
                clock.focus = FocusWish::at(at(&first), &world.resource::<Content>().layout);
            });
        for (scale, full) in [
            (TimeScale::X1, true),
            (TimeScale::X5, false),
            (TimeScale::X1, true),
            (TimeScale::X20, false),
        ] {
            app.world_mut().resource_mut::<Clockwork>().request = Some(scale);
            for frame in 0..30 {
                app.update();
                let v = scene(&app).agents.iter().find(|v| v.agent == first.agent);
                let v = v.expect("der Koch ist zu sehen");
                assert_eq!(v, &first, "{scale:?}, Frame {frame}");
                let sim = &app.world().resource::<Sim>().0;
                assert!(sim.body(v.agent).is_some() == full || frame < 3);
            }
        }
        let layout = &app.world().resource::<Content>().layout;
        let home = layout.standpoint(first.agent, first.place).unwrap();
        let away = at(&first).distance(Vec3::new(home.x, home.y, home.z));
        assert!(away > 3.0, "der Standpunkt ist {away} m weg");
    }

    /// Pause mitten im Gleiten: Kapseln gleiten zu Ende. Nur mit Figuren bleibt jeder
    /// stehen, bis es weitergeht.
    #[test]
    fn gleiten_in_der_pause() {
        for rests in [false, true] {
            let mut app = app(SimTime::at(1, 7, 0), Clockwork::new(TimeScale::X5));
            app.world_mut().resource_mut::<Glide>().rests_in_pause = rests;
            let gliding = |app: &App| {
                let glide = app.world().resource::<Glide>();
                let all = scene(app).agents.iter();
                all.filter(|v| glide.way(v.agent).is_some()).count()
            };
            while gliding(&app) == 0 {
                app.update();
            }
            app.world_mut().resource_mut::<Clockwork>().paused = true;
            let before = scene(&app).clone();
            for _ in 0..30 {
                app.update();
                assert!(!rests || scene(&app) == &before);
            }
            assert_eq!(gliding(&app) > 0, rests);
        }
    }

    /// Im Spiel gleitet jeder, der im Zeitraffer an seinem Platz ankommt: Nach
    /// dem Sprung der Szene kommt er von seiner letzten gezeigten Lage her näher
    /// und steht nach [`GLIDE_SECONDS`] genau dort, wo die Szene ihn zeigt.
    #[test]
    fn ankunft_gleitet_im_spiel() {
        let mut app = app(SimTime::at(1, 7, 0), Clockwork::new(TimeScale::X5));
        let raw = |app: &App| {
            let (sim, clock) = (
                app.world().resource::<Sim>(),
                app.world().resource::<Clockwork>(),
            );
            let content = app.world().resource::<Content>();
            CurrentScene::at(&sim.0, content, clock.fraction()).0
        };
        let find = |scene: &Scene, id| scene.agents.iter().find(|v| v.agent == id).cloned();
        let end = (GLIDE_SECONDS * 60.0).ceil() as u32 + 1;
        let (mut last_raw, mut last_shown) = (raw(&app), scene(&app).clone());
        // Bewohner nach der Ankunft: Platz, Abstand dahin, Frames seither.
        let mut arriving: BTreeMap<AgentId, (AgentVisual, f32, u32)> = BTreeMap::new();
        let mut arrived = 0;
        for _ in 0..1_800 {
            app.update();
            let (raw, shown) = (raw(&app), scene(&app).clone());
            for (v, s) in raw.agents.iter().zip(&shown.agents) {
                let rest = at(s).distance(at(v));
                if let Some((slot, before, frames)) = arriving.remove(&v.agent) {
                    // Geht er schon wieder, zählt er nicht.
                    if v.position != slot.position {
                        continue;
                    }
                    assert!(rest < before, "{}: {rest} m nach {before} m", v.label);
                    if s == v {
                        arrived += 1;
                        continue;
                    }
                    assert!(frames < end, "{} kommt nicht an", v.label);
                    arriving.insert(v.agent, (slot, rest, frames + 1));
                    continue;
                }
                let (Some(old), Some(old_shown)) =
                    (find(&last_raw, v.agent), find(&last_shown, v.agent))
                else {
                    continue;
                };
                let way = at(&old).distance(at(v));
                let walked = matches!(old.state, VisualState::Travelling { .. });
                if walked
                    && v.state == VisualState::Interacting
                    && old.floor == v.floor
                    && way > 1.0
                {
                    let step = at(&old_shown).distance(at(s));
                    assert!(step < 0.5 && rest > 0.5, "{} springt {step} m", v.label);
                    arriving.insert(v.agent, (v.clone(), rest, 1));
                }
            }
            (last_raw, last_shown) = (raw, shown);
        }
        println!("{arrived} Ankünfte");
        assert!(arrived >= 3, "{arrived} Ankünfte");
    }

    /// Aufnahmen rechnen zwischen zwei Bildern vor. Jedes zeigt genau die Szene
    /// seines Zeitpunkts.
    #[test]
    fn aufnahmen_gleiten_nicht() {
        let mut clock = Clockwork::new(TimeScale::X1);
        clock.held = true;
        let mut app = app(SimTime::at(1, 7, 0), clock);
        let mut moved = 0;
        for _ in 0..600 {
            let last = scene(&app).clone();
            {
                let sim = &mut app.world_mut().resource_mut::<Sim>().0;
                sim.run_until(sim.now() + 1, true);
            }
            app.update();
            let world = app.world();
            let (sim, content) = (&world.resource::<Sim>().0, world.resource::<Content>());
            assert_eq!(scene(&app), &CurrentScene::at(sim, content, 0.0).0);
            let jumps = |v: &&AgentVisual| {
                let mut old = last.agents.iter().filter(|o| o.agent == v.agent);
                old.next()
                    .is_some_and(|o| at(o).distance(at(v)) > reach(1.0))
            };
            moved += scene(&app).agents.iter().filter(jumps).count();
        }
        assert!(moved > 5, "{moved} Sprünge in der Zeit");
    }

    /// Was an einem Tag zu sehen war.
    #[derive(Debug, Default)]
    struct Seen {
        /// Sprünge der Szene über 0,5 m.
        jumps: u32,
        /// Davon bleiben, nach dem Halten zwischen zwei Aufgaben, so viele
        /// Übergänge.
        glides: u32,
        /// Lücken bis zu zwei Ticks, danach am selben oder an einem anderen Slot.
        same_slot: u32,
        other_slot: u32,
        /// Frames, in denen jemand ging und genau auf der Szene war.
        walking: u32,
        /// Sprünge, die auch im Bild bleiben: weiter als [`MAX_GLIDE`].
        far: u32,
        /// Größter Schritt sonst von einem Frame zum nächsten (Meter).
        largest: f32,
    }

    /// Ein Tag bei 5× mit 144 Bildern je Sekunde: Zwischen zwei Aufgaben bleibt
    /// jeder am Slot, statt zum Standpunkt und zurück zu zucken. Wer geht, gleitet
    /// nicht. Nur ganz weite Sprünge bleiben.
    #[test]
    fn ein_tag_im_zeitraffer() {
        let (content, mut sim, _) = crate::load(&Args::default(), SimTime::at(1, 0, 0)).unwrap();
        let mut clock = Clockwork::new(TimeScale::X5);
        clock.set_scale(&mut sim, TimeScale::X5);
        let frame = Duration::from_secs_f64(1.0 / 144.0);
        let mut glide = Glide::default();
        let mut seen = Seen::default();
        let mut last: BTreeMap<AgentId, (AgentVisual, AgentVisual)> = BTreeMap::new();
        // Wer eben am Slot fertig wurde: seine Lage dort.
        let mut gaps: BTreeMap<AgentId, AgentVisual> = BTreeMap::new();
        while sim.now() < SimTime::at(2, 0, 0) {
            clock.frame(&mut sim, frame, None);
            let raw = CurrentScene::at(&sim, &content, clock.fraction()).0;
            let mut shown = raw.clone();
            let t = scene_time(sim.now(), clock.fraction());
            glide.apply(&mut shown, t, frame.as_secs_f32());
            let mut now = BTreeMap::new();
            for (raw, shown) in raw.agents.into_iter().zip(shown.agents) {
                let id = raw.agent;
                let old = last.remove(&id);
                now.insert(id, (raw.clone(), shown.clone()));
                let Some((old_raw, old_shown)) = old else {
                    gaps.remove(&id);
                    continue;
                };
                let settled = old_raw.position == old_shown.position;
                let jump = at(&old_raw).distance(at(&raw)) > 0.5;
                seen.jumps += u32::from(jump);
                let track = &glide.tracks[&id];
                let starts = |r: Rest| r.age == frame.as_secs_f32() && r.way.length() > 0.5;
                seen.glides += u32::from(track.rest.is_some_and(starts));
                let step = at(&old_shown).distance(at(&shown));
                if step > MAX_GLIDE {
                    seen.far += 1;
                } else {
                    seen.largest = seen.largest.max(step);
                }

                let walks = |v: &AgentVisual| matches!(v.state, VisualState::Travelling { .. });
                if walks(&raw) && walks(&old_raw) && settled {
                    assert_eq!(raw, shown, "geht und gleitet");
                    seen.walking += 1;
                }
                let pose = |v: &AgentVisual| (v.position, v.yaw, v.posture);
                let idle = raw.state == VisualState::Idle;
                if idle && old_raw.state != VisualState::Idle && jump && settled {
                    gaps.insert(id, old_shown);
                }
                let Some(before) = gaps.get(&id) else {
                    continue;
                };
                if idle && t < track.idle_since.unwrap() + HOLD_TICKS {
                    assert_eq!(pose(&shown), pose(before), "{} zuckt", raw.label);
                    continue;
                }
                if !idle && raw.position == before.position {
                    assert_eq!(shown, raw);
                    seen.same_slot += 1;
                } else if !idle {
                    seen.other_slot += 1;
                }
                gaps.remove(&id);
            }
            last = now;
        }
        println!("{seen:#?}");
        assert!(seen.same_slot > 20 && seen.other_slot > 50, "{seen:?}");
        assert!(seen.walking > 100_000 && seen.glides < seen.jumps);
        assert!(seen.far < 3 && seen.largest < 0.3, "{seen:?}");
    }
}
