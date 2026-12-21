//! Brücke zwischen Simulation und Darstellung (Aufgabe 3.3, Entwurf M3 §1.5,
//! Notiz 0034).
//!
//! - [`Sim`] hält die `SimWorld` als normale Bevy-Ressource. Die Ansicht
//!   liest nur; Eingaben gehen ausschließlich als `Intent` über
//!   `SimWorld::push_intent`.
//! - [`Clockwork`] taktet die Simulation in `Update` (nicht in
//!   `FixedUpdate`, siehe Notiz 0034): Je Frame kommen
//!   `dt × ticks_per_real_second` Ticks dazu, gezählt mit einem ganzzahligen
//!   Akku in Nanosekunden mal Ticks je Sekunde. Der Rest ist der Anteil für
//!   die Interpolation der Kapseln.
//! - „Max“ (`TimeScale::Headless`) rechnet je Frame in festen Stücken von
//!   [`MAX_CHUNK_TICKS`] Ticks, bis [`FRAME_BUDGET`] Wanduhr verbraucht ist.
//! - Ein Zeitfaktor-Wechsel ist ein `SetTimeScale`-Intent für den aktuellen
//!   Tick; Pause ist keiner, denn ohne Ticks ändert sich der Zustand nicht.
//! - Nach dem Takt entsteht einmal je Frame die [`CurrentScene`] aus
//!   `city_scene`; alle Darstellungssysteme lesen nur sie.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use city_content::Registry;
use city_core::{Intent, SimTime, TimeScale};
use city_scene::{Scene, SceneCounters, SceneLayout, scene, scene_time};
use city_sim::SimWorld;

/// Nanosekunden je Sekunde, Einheit des Akkus.
const NS_PER_SECOND: u128 = 1_000_000_000;

/// Stückgröße bei „Max“: 5 Spielminuten. `SimWorld::next_event_tick` ist
/// nicht öffentlich; der Ereignissprung innerhalb eines Stücks bleibt.
pub const MAX_CHUNK_TICKS: u64 = 600;

/// Wanduhr-Budget je Frame bei „Max“.
pub const FRAME_BUDGET: Duration = Duration::from_millis(8);

/// Höchstens so viele Echtsekunden an Ticks je Frame (Schutz gegen die
/// Todesspirale nach einem Hänger); der Rest wird verworfen.
pub const MAX_SECONDS_PER_FRAME: u64 = 4;

/// Die Simulation als Ressource.
#[derive(Resource)]
pub struct Sim(pub SimWorld);

/// Geladener Content und das gezeigte Viertel.
#[derive(Resource)]
pub struct Content {
    pub registry: Registry,
    pub district: String,
    pub layout: SceneLayout,
}

/// Szene des aktuellen Frames (nach dem Takt berechnet).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct CurrentScene(pub Scene);

impl Default for CurrentScene {
    fn default() -> Self {
        Self(Scene {
            agents: Vec::new(),
            counters: SceneCounters::default(),
            clock: String::new(),
        })
    }
}

/// Takt der Simulation.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Clockwork {
    /// Aktueller Zeitfaktor (zuletzt als Intent gesendet).
    pub scale: TimeScale,
    /// Pause der Darstellung: keine Ticks, kein Intent.
    pub paused: bool,
    /// Aufnahme-Modus: Der Takt steht, Ticks rechnet nur der Aufnahme-Ablauf.
    pub held: bool,
    /// Gewünschter Zeitfaktor (Taste); das Takt-System sendet den Intent.
    pub request: Option<TimeScale>,
    /// Wanduhr-Budget je Frame bei „Max“.
    pub frame_budget: Duration,
    /// Akku in Nanosekunden × Ticks je Sekunde, stets kleiner als 10⁹.
    acc: u128,
    /// Gesendete `SetTimeScale`-Intents (Tick, Zeitfaktor), in Reihenfolge.
    pub sent: Vec<(SimTime, TimeScale)>,
    /// Wegen [`MAX_SECONDS_PER_FRAME`] verworfene Ticks.
    pub dropped: u64,
}

impl Clockwork {
    pub fn new(scale: TimeScale) -> Self {
        Self {
            scale,
            paused: false,
            held: false,
            request: None,
            frame_budget: FRAME_BUDGET,
            acc: 0,
            sent: Vec::new(),
            dropped: 0,
        }
    }

    /// Anteil des nächsten Ticks in `[0, 1)` für die Interpolation.
    pub fn fraction(&self) -> f64 {
        self.acc as f64 / NS_PER_SECOND as f64
    }

    /// Zählt `dt_ns` Nanosekunden bei `ticks_per_second` in den Akku und gibt
    /// die fälligen Ganz-Ticks zurück (höchstens
    /// [`MAX_SECONDS_PER_FRAME`] × `ticks_per_second`).
    pub fn accumulate(&mut self, dt_ns: u64, ticks_per_second: u32) -> u64 {
        self.acc += u128::from(dt_ns) * u128::from(ticks_per_second);
        let due = u64::try_from(self.acc / NS_PER_SECOND).unwrap_or(u64::MAX);
        self.acc %= NS_PER_SECOND;
        let cap = MAX_SECONDS_PER_FRAME * u64::from(ticks_per_second);
        if due > cap {
            self.dropped += due - cap;
            cap
        } else {
            due
        }
    }

    /// Setzt den Zeitfaktor und sendet ihn als Intent für den aktuellen Tick.
    /// Der Akku bleibt: Sein Wert ist ein Tick-Anteil und hängt nicht vom
    /// Zeitfaktor ab.
    pub fn set_scale(&mut self, sim: &mut SimWorld, scale: TimeScale) {
        let now = sim.now();
        sim.push_intent(now, Intent::SetTimeScale(scale))
            .expect("Intent für den aktuellen Tick ist immer erlaubt");
        self.sent.push((now, scale));
        self.scale = scale;
        if scale.ticks_per_real_second().is_none() {
            self.acc = 0;
        }
    }

    /// Ein Frame: Intent bei Wechsel, dann Ticks nach Zeitfaktor. Gibt die
    /// Zahl der gerechneten Ticks zurück.
    pub fn frame(&mut self, sim: &mut SimWorld, dt: Duration) -> u64 {
        if self.held {
            return 0;
        }
        if let Some(scale) = self.request.take()
            && scale != self.scale
        {
            self.set_scale(sim, scale);
        }
        if self.paused {
            return 0;
        }
        let start = sim.now();
        match self.scale.ticks_per_real_second() {
            Some(tps) => {
                let dt_ns = u64::try_from(dt.as_nanos()).unwrap_or(u64::MAX);
                let n = self.accumulate(dt_ns, tps);
                if n > 0 {
                    sim.run_until(start + n, true);
                }
            }
            None => {
                // „Max“: feste Stücke bis zum Wanduhr-Budget, mindestens eins.
                self.acc = 0;
                let t0 = Instant::now();
                loop {
                    let now = sim.now();
                    sim.run_until(now + MAX_CHUNK_TICKS, true);
                    if t0.elapsed() >= self.frame_budget {
                        break;
                    }
                }
            }
        }
        sim.now().ticks() - start.ticks()
    }
}

/// Text des Zeitfaktors für das Overlay.
pub fn scale_text(scale: TimeScale) -> &'static str {
    match scale {
        TimeScale::X1 => "1×",
        TimeScale::X5 => "5×",
        TimeScale::X20 => "20×",
        TimeScale::X120 => "120×",
        TimeScale::Headless => "Max",
    }
}

/// Reihenfolge der Brücken-Systeme in `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum BridgeSet {
    /// Eingaben (Tasten, Aufnahme-Ablauf) setzen Wünsche an den Takt.
    Input,
    /// Takt der Simulation.
    Tick,
    /// [`CurrentScene`] aus dem Zustand.
    Scene,
}

/// Takt und Szene; braucht die Ressourcen [`Sim`], [`Content`] und
/// [`Clockwork`]. Läuft auch ohne Fenster und ohne Eingabe-Plugin.
pub struct BridgePlugin;

impl Plugin for BridgePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CurrentScene>()
            .configure_sets(
                Update,
                (BridgeSet::Input, BridgeSet::Tick, BridgeSet::Scene).chain(),
            )
            .add_systems(
                Update,
                (
                    tick.in_set(BridgeSet::Tick),
                    update_scene.in_set(BridgeSet::Scene),
                ),
            );
    }
}

fn tick(time: Res<Time<Real>>, mut sim: ResMut<Sim>, mut clock: ResMut<Clockwork>) {
    let dt = time.delta();
    clock.frame(&mut sim.0, dt);
}

fn update_scene(
    sim: Res<Sim>,
    content: Res<Content>,
    clock: Res<Clockwork>,
    mut current: ResMut<CurrentScene>,
) {
    let t = scene_time(sim.0.now(), clock.fraction());
    current.0 = scene(
        &sim.0,
        &content.registry,
        &content.district,
        &content.layout,
        t,
    );
}

/// Tasten 1–5 (Zeitfaktor) und Leertaste (Pause); Entwurf §2.3.
pub fn clock_keys(keys: Res<ButtonInput<KeyCode>>, mut clock: ResMut<Clockwork>) {
    for (key, scale) in [
        (KeyCode::Digit1, TimeScale::X1),
        (KeyCode::Digit2, TimeScale::X5),
        (KeyCode::Digit3, TimeScale::X20),
        (KeyCode::Digit4, TimeScale::X120),
        (KeyCode::Digit5, TimeScale::Headless),
    ] {
        if keys.just_pressed(key) {
            info!("Zeitfaktor {}", scale_text(scale));
            clock.request = Some(scale);
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        clock.paused = !clock.paused;
        info!("{}", if clock.paused { "Pause" } else { "weiter" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use city_sim::scheduler::AgentIndex;
    use std::path::Path;

    /// 1/60 s, gerundet wie ein 60-Hz-Bildschirm.
    const FRAME_NS: u64 = 16_666_667;

    #[test]
    fn clockwork_counts_ticks() {
        // Entwurf §2.4 Nr. 10: 600 Frames à 16 666 667 ns ergeben genau
        // 240 Ticks bei 1×; ebenso 20 und 30 Ticks je Echtsekunde (3.10) und
        // die übrigen Stufen bis 120× (2 880 Ticks je Echtsekunde).
        for (tps, want) in [
            (24, 240),
            (20, 200),
            (30, 300),
            (120, 1_200),
            (480, 4_800),
            (2_880, 28_800),
        ] {
            let mut clock = Clockwork::new(TimeScale::X1);
            let total: u64 = (0..600).map(|_| clock.accumulate(FRAME_NS, tps)).sum();
            assert_eq!(total, want, "{tps} Ticks/s");
            assert!(clock.fraction() < 1.0);
            assert_eq!(clock.dropped, 0);
        }
    }

    #[test]
    fn clockwork_drops_ticks_after_a_hang() {
        let mut clock = Clockwork::new(TimeScale::X1);
        // 10 s Hänger bei 24 Ticks/s: höchstens 4 s werden nachgeholt.
        assert_eq!(clock.accumulate(10 * 1_000_000_000, 24), 96);
        assert_eq!(clock.dropped, 240 - 96);
    }

    fn registry() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
            .expect("Content")
    }

    fn new_sim(registry: &Registry) -> SimWorld {
        let mut sim = SimWorld::new(1, registry);
        sim.populate_district(registry, "mini").unwrap();
        sim
    }

    fn bridge_app(registry: Registry, sim: SimWorld) -> App {
        let layout = SceneLayout::from_registry(&registry, "mini").unwrap();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
                FRAME_NS,
            )))
            .insert_resource(Sim(sim))
            .insert_resource(Content {
                registry,
                district: "mini".into(),
                layout,
            })
            .insert_resource(Clockwork::new(TimeScale::X1))
            .add_plugins(BridgePlugin);
        app
    }

    fn now(app: &App) -> SimTime {
        app.world().resource::<Sim>().0.now()
    }

    fn request(app: &mut App, scale: TimeScale) {
        app.world_mut().resource_mut::<Clockwork>().request = Some(scale);
    }

    /// Pause rechnet nichts und holt danach nichts nach: Der erste Frame
    /// nach der Pause zählt nur sein eigenes `dt` zum Akku. Direkt an
    /// [`Clockwork::frame`] mit freiem `dt`, denn in der App wäre ein
    /// Nachholschub bei fester Schrittweite unsichtbar.
    #[test]
    fn pause_does_not_catch_up() {
        let registry = registry();
        let mut sim = new_sim(&registry);
        let mut clock = Clockwork::new(TimeScale::X20);
        let tps = u128::from(TimeScale::X20.ticks_per_real_second().unwrap());
        // Anlaufen mit Rest im Akku.
        let mut ticks = 0;
        for _ in 0..7 {
            ticks += clock.frame(&mut sim, Duration::from_nanos(FRAME_NS));
        }
        assert_eq!(ticks, 7 * FRAME_NS * 480 / 1_000_000_000);
        let acc = clock.acc;
        assert!(acc > 0, "Rest im Akku");
        clock.paused = true;
        let at = sim.now();
        for _ in 0..10 {
            assert_eq!(clock.frame(&mut sim, Duration::from_secs(1)), 0);
        }
        assert_eq!((sim.now(), clock.acc), (at, acc), "Pause zählt kein dt");
        clock.paused = false;
        let n = clock.frame(&mut sim, Duration::from_nanos(FRAME_NS));
        let want = (acc + u128::from(FRAME_NS) * tps) / NS_PER_SECOND;
        assert_eq!(u128::from(n), want);
        assert_eq!(sim.now().ticks() - at.ticks(), n);
        assert_eq!(clock.dropped, 0);
        assert!(clock.sent.is_empty(), "Pause sendet keinen Intent");
    }

    /// Entwurf §2.4 Nr. 9: ein Spieltag bei „Max“ und danach 1× → 5× → 20×
    /// mit Pause über die Brücke ergeben denselben Hash wie dieselben
    /// Intents mit einem einzigen `run_until` außerhalb der Brücke.
    ///
    /// Die Referenz kommt nicht aus `Clockwork::sent`: Der Test merkt sich
    /// selbst vor jedem Wechsel den Tick (`now`), vergleicht `sent` damit und
    /// spielt seine eigene Liste nach. Die Tickzahlen je Stufe sind exakt:
    /// Bei fester Schrittweite und durchgereichtem Akku ergeben 120 Frames
    /// 48, 240 und 960 Ticks; ein Zusatz-Tick beim Wechsel fiele auf.
    #[test]
    fn bridge_ticks_match_headless() {
        let registry = registry();
        let mut app = bridge_app(self::registry(), new_sim(&registry));
        let mut expected_sent = Vec::new();

        expected_sent.push((now(&app), TimeScale::Headless));
        request(&mut app, TimeScale::Headless);
        let mut frames = 0;
        while now(&app) < SimTime::at(1, 0, 0) {
            let before = now(&app);
            app.update();
            let n = now(&app).ticks() - before.ticks();
            assert!(
                n > 0 && n.is_multiple_of(MAX_CHUNK_TICKS),
                "Max: {n} Ticks im Frame {frames}"
            );
            frames += 1;
            assert!(frames < 100_000, "Max kommt nicht voran");
        }
        assert_eq!(app.world().resource::<Clockwork>().acc, 0, "Max nullt");

        // Je 120 Frames (2 s) bei 1×, 5× und 20×: genau 2 s × Ticks/s.
        for (scale, want) in [
            (TimeScale::X1, 48),
            (TimeScale::X5, 240),
            (TimeScale::X20, 960),
        ] {
            let before = now(&app);
            expected_sent.push((before, scale));
            request(&mut app, scale);
            for _ in 0..120 {
                app.update();
            }
            let ticks = now(&app).ticks() - before.ticks();
            assert_eq!(ticks, want, "{scale:?}");
            assert_eq!(want, 2 * u64::from(scale.ticks_per_real_second().unwrap()));
        }

        // Pause: 30 Frames ohne Tick; der erste Frame danach rechnet nur
        // sein eigenes dt.
        let acc = app.world().resource::<Clockwork>().acc;
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        let paused_at = now(&app);
        for _ in 0..30 {
            app.update();
        }
        assert_eq!(now(&app), paused_at, "Pause rechnet keine Ticks");
        assert_eq!(app.world().resource::<Clockwork>().acc, acc);
        app.world_mut().resource_mut::<Clockwork>().paused = false;
        app.update();
        let want = (acc + u128::from(FRAME_NS) * 480) / NS_PER_SECOND;
        assert_eq!(u128::from(now(&app).ticks() - paused_at.ticks()), want);

        let clock = app.world().resource::<Clockwork>().clone();
        assert_eq!(
            clock.sent, expected_sent,
            "Intents mit dem Tick des Wechsels"
        );
        assert_eq!(clock.dropped, 0);
        let end = now(&app);
        let bridge_hash = app.world_mut().resource_mut::<Sim>().0.state_hash();

        let mut reference = new_sim(&registry);
        for (tick, scale) in &expected_sent {
            reference
                .push_intent(*tick, Intent::SetTimeScale(*scale))
                .unwrap();
        }
        reference.run_until(end, true);
        assert_eq!(reference.now(), end);
        assert_eq!(reference.state_hash(), bridge_hash);
    }

    #[test]
    fn scene_follows_the_clock() {
        let registry = registry();
        let mut sim = new_sim(&registry);
        sim.run_until(SimTime::at(1, 2, 0), true);
        let mut app = bridge_app(registry, sim);
        app.world_mut().resource_mut::<Clockwork>().held = true;
        app.update();
        let scene = &app.world().resource::<CurrentScene>().0;
        assert_eq!(scene.clock, "Di 02:00");
        let agents = app
            .world()
            .resource::<Sim>()
            .0
            .world()
            .resource::<AgentIndex>()
            .0
            .len();
        assert!(agents > 0);
        assert_eq!(scene.counters.visible + scene.counters.outside, agents);
        assert_eq!(now(&app), SimTime::at(1, 2, 0), "gehaltener Takt");
    }
}
