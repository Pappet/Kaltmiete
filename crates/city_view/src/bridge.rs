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
//! - In First-Person geht mit jedem gerechneten Tick bei 1× eine
//!   `PlayerPose` hinaus ([`OutgoingPose`], Notiz 0041). [`Clockwork::send`] ist
//!   die einzige Sendestelle der Ansicht und führt das Protokoll.
//! - Was der Spieler wählt oder abbricht, sind Wünsche ([`Clockwork::acts`], gesetzt
//!   von `act`). Der Takt sendet sie vor den Ticks des Bilds, eine Wahl mit der
//!   Pose davor. In der Pause verfallen sie.
//! - Solange der Autopilot an ist ([`Clockwork::autopilot`], Notiz 0058), geht keine Pose
//!   hinaus: Schon eine schaltete ihn aus.
//! - Der Fokus der LOD-Zuweisung ist ein Wunsch ([`Clockwork::focus`], gesetzt
//!   von `focus`); der Takt sendet ihn vor jedem Wechsel auf 1× und bei 1×, wenn
//!   er Zelle oder Gebäude wechselt.
//! - Endet der Zeitraffer des Spielers in der Simulation (Notiz 0059), sendet der Takt
//!   für denselben Tick 1×.
//! - Zum Vergleich der Tempi (Notiz 0038) lässt sich mit `--x1` und der Taste
//!   `X` wählen, wie viele Ticks je Echtsekunde 1× sind ([`Clockwork::x1`]). Das
//!   ist kein Intent: Es ändert nur, wie schnell die Ticks kommen.
//! - Nach dem Takt entsteht einmal je Frame die [`CurrentScene`] aus
//!   `city_scene`, und `glide` glättet darin Sprünge; alle Darstellungssysteme
//!   lesen nur sie.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use city_content::{DistrictDef, DistrictLayout, Registry};
use city_core::{Intent, SimTime, TimeScale};
use city_graybox::{Furnishing, Graybox};
use city_save::session::Cadence;
use city_scene::{AgentVisual, Scene, SceneCounters, SceneLayout, VisualState, scene, scene_time};
use city_sim::intents::wants_autopilot;
use city_sim::player::Stop;
use city_sim::{IntentError, SimWorld};

use crate::args::X1_STEPS;
use crate::focus::FocusWish;
use crate::glide::{self, Glide};
use crate::intent_log::{HASH_EVERY, IntentLog, LogEntry, OutgoingPose, ViewPose};
use crate::lapse::{self, Resting};
use crate::player::ViewMode;

/// Nanosekunden je Sekunde, Einheit des Akkus.
const NS_PER_SECOND: u128 = 1_000_000_000;

/// Stückgröße bei „Max“: 5 Spielminuten. `SimWorld::next_event_tick` ist
/// nicht öffentlich; der Ereignissprung innerhalb eines Stücks bleibt.
pub const MAX_CHUNK_TICKS: u64 = 600;

/// Wanduhr-Budget je Frame bei „Max“.
pub const FRAME_BUDGET: Duration = Duration::from_millis(8);

/// Ticks je Echtsekunde bei 1× im Spiel.
pub const X1_TICKS: u32 = match TimeScale::X1.ticks_per_real_second() {
    Some(n) => n,
    None => unreachable!(),
};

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
    /// Graubox und Möbel des Viertels. Sie kosten beim Start am meisten und entstehen nur einmal.
    pub built: Arc<(Graybox, Furnishing)>,
}

impl Content {
    /// Das gezeigte Viertel und sein Ortsgraph.
    pub fn plan(&self) -> Option<(&DistrictDef, &DistrictLayout)> {
        let reg = &self.registry;
        Some((
            reg.district(&self.district)?,
            reg.district_layout(&self.district)?,
        ))
    }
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

impl CurrentScene {
    /// Szene am aktuellen Tick; `fraction` ist der Anteil des nächsten.
    ///
    /// Von Hand gesteuert fehlt der Spieler darin, auch im Beobachter: `city_scene` stellte
    /// ihn als Bewohner an den Platz seines Raums und nicht dorthin, wo er steht. Ohne ihn
    /// hier hat er auch keine Figur, kein Schild und hält keine Tür auf. Steuert der
    /// Autopilot, steht er darin wie jeder Bewohner; in First-Person nimmt ihn `autopilot`
    /// nach dem Glätten heraus.
    pub fn at(sim: &SimWorld, content: &Content, fraction: f64) -> Self {
        let scene = scene(
            sim,
            &content.registry,
            &content.district,
            &content.layout,
            scene_time(sim.now(), fraction),
        );
        let mut current = Self(scene);
        if sim.autopilot_since().is_none() {
            current.take_player(sim);
        } else if let Some(me) = sim.player() {
            // Der Spieler hat keinen Namen, `city_scene` zeigte seine Nummer.
            let agents = current.0.agents.iter_mut();
            for v in agents.filter(|v| v.agent == me) {
                if let Some((_, activity)) = v.label.split_once(" · ") {
                    v.label = format!("Du · {activity}");
                }
            }
        }
        current
    }

    /// Nimmt den Spieler heraus, auch aus den Zählern.
    pub fn take_player(&mut self, sim: &SimWorld) -> Option<AgentVisual> {
        let player = sim.player()?;
        let scene = &mut self.0;
        let i = scene.agents.iter().position(|v| v.agent == player)?;
        let gone = scene.agents.remove(i);
        let n = &mut scene.counters;
        n.visible -= 1;
        n.travelling -= usize::from(matches!(gone.state, VisualState::Travelling { .. }));
        n.full -= usize::from(sim.body(player).is_some());
        Some(gone)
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
    /// Ticks je Echtsekunde bei 1×; ohne `--x1` der Wert des Spiels.
    pub x1: u32,
    /// `--x1` war angegeben: Taste `X` und Anzeige sind an.
    pub compare_x1: bool,
    /// Punkt, um den Bewohner in LOD 0 gehen sollen; der Takt sendet ihn. In
    /// Aufnahmen und ohne Ansicht `None`.
    pub focus: Option<FocusWish>,
    /// Zuletzt gesendeter Fokus.
    focus_sent: Option<FocusWish>,
    /// Wahl und Abbruch des Spielers; der Takt sendet sie im nächsten Bild.
    pub acts: Vec<Intent>,
    /// Wünsche aus [`acts`](Self::acts) gingen im letzten Bild nicht hinaus: Pause oder
    /// Fehler. Auf sie kommt keine Antwort.
    pub acts_lost: bool,
    /// Ein Wunsch ist gesendet, sein Tick aber noch nicht gerechnet.
    act_waiting: bool,
    /// Wunsch, dass der Autopilot den Spieler steuert, siehe
    /// [`autopilot`](Self::autopilot). `None` vor dem ersten Bild.
    autopilot: Option<bool>,
    /// Wanduhr-Budget je Frame bei „Max“.
    pub frame_budget: Duration,
    /// Akku in Nanosekunden × Ticks je Sekunde, stets kleiner als 10⁹.
    acc: u128,
    /// Gesendete Intents in Reihenfolge.
    pub log: IntentLog,
    /// Eine unbrauchbare Pose ist schon gemeldet.
    pose_refused: bool,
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
            x1: X1_TICKS,
            compare_x1: false,
            focus: None,
            focus_sent: None,
            acts: Vec::new(),
            acts_lost: false,
            act_waiting: false,
            autopilot: None,
            frame_budget: FRAME_BUDGET,
            acc: 0,
            log: IntentLog::default(),
            pose_refused: false,
            dropped: 0,
        }
    }

    /// Takt für einen anderen Spielstand: 1×, ohne Pause. Was die Kommandozeile gewählt hat,
    /// bleibt.
    pub fn renewed(&self) -> Self {
        Self {
            x1: self.x1,
            compare_x1: self.compare_x1,
            frame_budget: self.frame_budget,
            log: IntentLog {
                entries: Vec::new(),
                full: self.log.full,
                // Ein neues Protokoll beginnt erst an einem Stand.
                dense: None,
            },
            ..Self::new(TimeScale::X1)
        }
    }

    /// Wählt die Ticks je Echtsekunde bei 1× und schaltet den Vergleich ein
    /// (`--x1`).
    pub fn compare(&mut self, x1: u32) {
        (self.x1, self.compare_x1) = (x1, true);
    }

    /// Nächste Vergleichsstufe (Taste `X`), nach der letzten wieder die erste.
    /// Ohne `--x1` geschieht nichts. Der Akku bleibt wie bei
    /// [`set_scale`](Self::set_scale).
    pub fn next_x1(&mut self) {
        if self.compare_x1 {
            let next = X1_STEPS.iter().find(|&&n| n > self.x1);
            self.x1 = *next.unwrap_or(&X1_STEPS[0]);
        }
    }

    /// Ticks je Echtsekunde beim aktuellen Zeitfaktor; `None` bei „Max“.
    pub fn ticks_per_second(&self) -> Option<u32> {
        match self.scale {
            TimeScale::X1 => Some(self.x1),
            scale => scale.ticks_per_real_second(),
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

    /// Sendet einen Intent für `tick` und trägt ihn gerundet ins Protokoll ein.
    /// Bei einem Fehler wird weder gesendet noch protokolliert.
    pub(crate) fn send(
        &mut self,
        sim: &mut SimWorld,
        tick: SimTime,
        intent: Intent,
    ) -> Result<(), IntentError> {
        let intent = intent.quantized()?;
        if let Some(cadence) = &self.log.dense {
            debug_assert_eq!(
                tick,
                sim.now(),
                "das Protokoll kennt nur den aktuellen Tick"
            );
            if cadence.lacks(tick) {
                self.mark(sim);
            }
        }
        sim.push_intent(tick, intent.clone())?;
        if let Some(on) = wants_autopilot(&intent) {
            self.autopilot = Some(on);
        }
        self.log.sent(tick, intent);
        Ok(())
    }

    /// Soll der Autopilot den Spieler steuern? Der zuletzt gesendete Wunsch. Aus der
    /// Simulation kommt er nur nach einem gerechneten Tick: Vorher liegt der Intent noch in
    /// ihrer Schlange, und der alte Wert ließe die nächste Pose hinaus, die den Autopilot im
    /// selben Tick wieder ausschaltete.
    pub fn autopilot(&self) -> bool {
        self.autopilot.unwrap_or_default()
    }

    /// Trägt den Hash des aktuellen Ticks ein. Der Takt tut das an jedem
    /// Vielfachen von [`HASH_EVERY`], am Anfang und am Ende einer Aufnahme
    /// `recorder`.
    pub fn log_hash(&mut self, sim: &mut SimWorld) {
        let entry = LogEntry::Hash(sim.now(), sim.state_hash());
        self.log.entries.push(entry);
    }

    /// Setzt einen Hash in das Protokoll des laufenden Spiels.
    fn mark(&mut self, sim: &mut SimWorld) {
        self.log_hash(sim);
        self.log.dense = Some(Cadence::at(sim.now()));
    }

    /// Sendet den gewünschten Fokus für den aktuellen Tick.
    fn send_focus(&mut self, sim: &mut SimWorld) {
        let Some(wish) = self.focus.clone() else {
            return;
        };
        let intent = Intent::SetFocus {
            position: wish.position,
        };
        if let Err(e) = self.send(sim, sim.now(), intent) {
            error!("Fokus nicht gesendet: {e} ({wish:?})");
        }
        // Auch nach einem Fehler, sonst käme er in jedem Frame wieder.
        self.focus_sent = Some(wish);
    }

    /// Weicht der gewünschte Fokus in Zelle oder Gebäude vom gesendeten ab?
    fn focus_moved(&self) -> bool {
        match (&self.focus, &self.focus_sent) {
            (Some(wish), Some(sent)) => !wish.same_spot(sent),
            (wish, _) => wish.is_some(),
        }
    }

    /// Setzt den Zeitfaktor und sendet ihn als Intent für den aktuellen Tick.
    /// Der Akku bleibt: Sein Wert ist ein Tick-Anteil und hängt nicht vom
    /// Zeitfaktor ab.
    ///
    /// Vor 1× geht der Fokus hinaus, auch ein unveränderter: Im ersten Tick bei
    /// 1× weist die Simulation die Stufen zu.
    pub fn set_scale(&mut self, sim: &mut SimWorld, scale: TimeScale) {
        if scale == TimeScale::X1 {
            self.send_focus(sim);
        }
        let now = sim.now();
        self.send(sim, now, Intent::SetTimeScale(scale))
            .expect("Intent für den aktuellen Tick ist immer erlaubt");
        self.scale = scale;
        if scale.ticks_per_real_second().is_none() {
            self.acc = 0;
        }
    }

    /// Rechnet bis ausschließlich `target`, im vollen Protokoll mit Halt an
    /// jedem Vielfachen von [`HASH_EVERY`]. Jeder Tick bekommt dieselbe Pose.
    ///
    /// Über 1× endet es mit dem Zeitraffer des Spielers. Bei 1× nicht: Die Posen des
    /// Bilds sind schon bis `stop` gesendet.
    fn advance(&mut self, sim: &mut SimWorld, target: SimTime, pose: Option<&ViewPose>) -> Stop {
        while sim.now() < target {
            let now = sim.now().ticks();
            let stop = if let Some(cadence) = &self.log.dense {
                // Mit Pose je Tick auch je Tick ein Hash davor und danach.
                let target = pose.map_or(target, |_| target.min(sim.now() + 1));
                cadence.next_stop(sim.now(), target)
            } else if self.log.full {
                target.min(sim.now().next_aligned(HASH_EVERY))
            } else {
                target
            };
            if let Some(pose) = pose {
                for tick in now..stop.ticks() {
                    self.send_pose(sim, SimTime::from_ticks(tick), pose);
                }
            }
            let ended = if self.scale == TimeScale::X1 {
                sim.run_until(stop, true);
                Stop::Reached
            } else {
                sim.run_until_halt(stop, true)
            };
            if let Some(cadence) = &self.log.dense {
                if cadence.due(sim.now()) {
                    self.mark(sim);
                }
            } else if self.log.full && sim.now() == stop && stop.is_aligned(HASH_EVERY) {
                self.log_hash(sim);
            }
            if ended == Stop::Halt {
                return ended;
            }
        }
        Stop::Reached
    }

    fn send_pose(&mut self, sim: &mut SimWorld, tick: SimTime, pose: &ViewPose) {
        if let Err(e) = self.send(sim, tick, pose.intent())
            && !self.pose_refused
        {
            self.pose_refused = true;
            error!("Pose des Spielers nicht gesendet: {e} ({pose:?})");
        }
    }

    /// Sendet Wahl, Abbruch und Autopilot für den aktuellen Tick. Vor jeder Wahl und jedem
    /// Umschalten geht die Pose hinaus: Über 1× kennt die Simulation sonst nur die letzte von
    /// 1×, und wer noch ausrollte, stünde für sie im falschen Raum.
    fn send_acts(&mut self, sim: &mut SimWorld, pose: Option<&ViewPose>) {
        let now = sim.now();
        for intent in std::mem::take(&mut self.acts) {
            let places = matches!(
                intent,
                Intent::ChooseInteraction { .. }
                    | Intent::SetAutopilot(_)
                    | Intent::SwitchLamp { .. }
                    | Intent::SetDoor { .. }
                    | Intent::UseItem { .. }
            );
            if let Some(pose) = pose.filter(|_| places) {
                self.send_pose(sim, now, pose);
            }
            match self.send(sim, now, intent) {
                Ok(()) => self.act_waiting = true,
                Err(e) => {
                    error!("Eingabe des Spielers nicht gesendet: {e}");
                    self.acts_lost = true;
                }
            }
        }
    }

    /// Ein Frame: Intents bei Wechsel von Zeitfaktor und Fokus, Wünsche des Spielers,
    /// dann Ticks nach Zeitfaktor. `pose` geht bei 1× mit jedem Tick hinaus, sonst nur
    /// vor einer Wahl; steuert der Autopilot, auch bei 1× nicht. Gibt die Zahl der
    /// gerechneten Ticks zurück.
    ///
    /// Über 1× rechnet ein Bild mit Wahl oder Abbruch genau einen Tick, der Rest
    /// entfällt: Bei „Max“ verfiele der Platz in der Schlange sonst im selben Bild,
    /// bevor die Ansicht auf 1× gehen kann.
    ///
    /// Endet der Zeitraffer des Spielers, gilt noch im selben Tick 1×, und der Rest des
    /// Bilds verfällt. Solange er läuft, ist das Tempo auf [`SimWorld::max_scale`]
    /// begrenzt.
    pub fn frame(&mut self, sim: &mut SimWorld, dt: Duration, pose: Option<&ViewPose>) -> u64 {
        self.acts_lost = (self.held || self.paused) && !self.acts.is_empty();
        if self.acts_lost {
            self.acts.clear();
        }
        if self.held {
            // Hier rechnet der Aufnahme-Ablauf, es bleibt nie ein Intent liegen.
            self.autopilot = Some(sim.autopilot());
            return 0;
        }
        // Mit einem Szenario kann er von Anfang an steuern.
        self.autopilot.get_or_insert_with(|| sim.autopilot());
        if let Some(scale) = self.request.take()
            && scale != self.scale
        {
            self.set_scale(sim, scale);
        }
        if self.paused {
            return 0;
        }
        if self.scale == TimeScale::X1 && self.focus_moved() {
            self.send_focus(sim);
        }
        self.send_acts(sim, pose);
        let start = sim.now();
        let stop = match self.ticks_per_second() {
            tps if self.act_waiting && self.scale != TimeScale::X1 => {
                if tps.is_none() {
                    self.acc = 0;
                }
                self.advance(sim, start + 1, None)
            }
            Some(tps) => {
                let dt_ns = u64::try_from(dt.as_nanos()).unwrap_or(u64::MAX);
                let n = self.accumulate(dt_ns, tps);
                let pose = pose.filter(|_| self.scale == TimeScale::X1 && !self.autopilot());
                self.advance(sim, start + n, pose)
            }
            None => {
                // „Max“: feste Stücke bis zum Wanduhr-Budget, mindestens eins.
                self.acc = 0;
                let t0 = Instant::now();
                loop {
                    let now = sim.now();
                    let stop = self.advance(sim, now + MAX_CHUNK_TICKS, None);
                    if stop == Stop::Halt || t0.elapsed() >= self.frame_budget {
                        break stop;
                    }
                }
            }
        };
        let ticks = sim.now().ticks() - start.ticks();
        self.act_waiting &= ticks == 0;
        if ticks > 0 {
            // Ohne Spieler gibt es auch keinen Autopilot.
            self.autopilot = Some(sim.autopilot());
        }
        if stop == Stop::Halt {
            self.acc = 0;
            self.set_scale(sim, TimeScale::X1);
        } else if sim.lapse().is_some() && self.scale > sim.max_scale() {
            self.set_scale(sim, sim.max_scale());
        }
        ticks
    }
}

/// Text des Zeitfaktors für die Anzeige.
pub fn scale_text(scale: TimeScale) -> &'static str {
    match scale {
        TimeScale::X1 => "1×",
        TimeScale::X5 => "5×",
        TimeScale::X20 => "20×",
        TimeScale::X120 => "120×",
        TimeScale::Headless => "Max",
    }
}

/// Rechenzeit des Takts im letzten Bild, für die Messung (`measure`).
#[derive(Resource, Default)]
pub struct TickSpent(pub Duration);

/// Reihenfolge der Brücken-Systeme in `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum BridgeSet {
    /// Eingaben (Tasten, Aufnahme-Ablauf) setzen Wünsche an den Takt.
    Input,
    /// Takt der Simulation.
    Tick,
    /// [`CurrentScene`] aus dem Zustand, Sprünge geglättet.
    Scene,
}

/// Takt und Szene; braucht die Ressourcen [`Sim`], [`Content`] und
/// [`Clockwork`]. Läuft auch ohne Fenster und ohne Eingabe-Plugin.
pub struct BridgePlugin;

impl Plugin for BridgePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CurrentScene>()
            .init_resource::<Glide>()
            .init_resource::<TickSpent>()
            .configure_sets(
                Update,
                (BridgeSet::Input, BridgeSet::Tick, BridgeSet::Scene).chain(),
            )
            .add_systems(
                Update,
                (
                    tick.in_set(BridgeSet::Tick),
                    (update_scene, glide::soften)
                        .chain()
                        .in_set(BridgeSet::Scene),
                ),
            );
    }
}

/// Hat die Simulation seit dem letzten Bild gerechnet, oder ist ein anderes Spiel geladen?
/// Bedingung für Anzeigen, die nur vom Zustand der Simulation abhängen (Issue #259). Wer auch
/// auf Eingaben, Blick oder Echtzeit antwortet, darf sie nicht nehmen: In der Pause bliebe er
/// stehen.
///
/// Ein geladenes Spiel kann im selben Tick stehen; `reload::enter` setzt dabei [`Content`] neu.
pub fn ticked(sim: Res<Sim>, content: Res<Content>, mut last: Local<Option<SimTime>>) -> bool {
    let now = Some(sim.0.now());
    last.replace(sim.0.now()) != now || content.is_changed()
}

/// Läuft im Hauptthread: `SimWorld::run_until` startet einen eigenen Ablauf
/// im selben Thread-Vorrat und wartet darauf. Auf einem Arbeitsthread nähme der
/// Takt ihm einen Platz weg; sind alle so belegt (ein Kern, oder zwei Apps in
/// parallelen Tests), warteten sie ewig aufeinander.
fn tick(
    _main_thread: NonSendMarker,
    time: Res<Time<Real>>,
    mut sim: ResMut<Sim>,
    mut clock: ResMut<Clockwork>,
    mut spent: ResMut<TickSpent>,
    pose: Option<Res<OutgoingPose>>,
) {
    let dt = time.delta();
    let pose = pose.and_then(|p| p.0);
    let start = Instant::now();
    clock.frame(&mut sim.0, dt, pose.as_ref());
    spent.0 = start.elapsed();
}

pub fn update_scene(
    sim: Res<Sim>,
    content: Res<Content>,
    clock: Res<Clockwork>,
    mut current: ResMut<CurrentScene>,
) {
    *current = CurrentScene::at(&sim.0, &content, clock.fraction());
}

/// Ziffer je Zeitfaktor.
pub const SCALE_KEYS: [(KeyCode, TimeScale); 5] = [
    (KeyCode::Digit1, TimeScale::X1),
    (KeyCode::Digit2, TimeScale::X5),
    (KeyCode::Digit3, TimeScale::X20),
    (KeyCode::Digit4, TimeScale::X120),
    (KeyCode::Digit5, TimeScale::Headless),
];

/// Tasten 1–5 (Zeitfaktor), Leertaste (Pause) und mit `--x1` die Taste `X`
/// (nächste Vergleichsstufe); Entwurf §2.3. Zu Fuß gehören die Ziffern dem Warten und
/// Schlafen, sobald es einen Spieler gibt (`lapse`).
pub fn clock_keys(
    keys: Res<ButtonInput<KeyCode>>,
    (mode, sim): (Res<ViewMode>, Res<Sim>),
    resting: Option<Res<Resting>>,
    mut clock: ResMut<Clockwork>,
) {
    let taken = lapse::owns_digits(resting.as_deref(), *mode, &sim.0);
    for (key, scale) in SCALE_KEYS {
        if keys.just_pressed(key) && !taken {
            info!("Zeitfaktor {}", scale_text(scale));
            clock.request = Some(scale);
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        clock.paused = !clock.paused;
        info!("{}", if clock.paused { "Pause" } else { "weiter" });
    }
    if clock.compare_x1 && keys.just_pressed(KeyCode::KeyX) {
        clock.next_x1();
        info!("{}", crate::hud::x1_text(clock.x1));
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

    /// Ticks je Echtsekunde im Spiel.
    fn tps(scale: TimeScale) -> u64 {
        scale.ticks_per_real_second().unwrap().into()
    }

    #[test]
    fn clockwork_counts_ticks() {
        // 600 Frames à 16 666 667 ns ergeben genau zehn Sekunden an Ticks, in
        // den Stufen des Spiels und in denen von `--x1`.
        let game = [
            TimeScale::X1,
            TimeScale::X5,
            TimeScale::X20,
            TimeScale::X120,
        ];
        let game = game.map(|scale| tps(scale) as u32);
        for tps in game.into_iter().chain(X1_STEPS) {
            let want = 10 * u64::from(tps);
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
        // 10 s Hänger bei 1×: höchstens 4 s werden nachgeholt.
        let tps = tps(TimeScale::X1);
        assert_eq!(clock.accumulate(10 * 1_000_000_000, tps as u32), 4 * tps);
        assert_eq!(clock.dropped, 6 * tps);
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
                built: default(),
            })
            .insert_resource(Clockwork::new(TimeScale::X1))
            .add_plugins(BridgePlugin);
        app
    }

    /// Bei „Max“ rechnet der Takt mindestens sein Budget lang.
    #[test]
    fn tick_reports_its_time() {
        let registry = registry();
        let sim = new_sim(&registry);
        let mut app = bridge_app(registry, sim);
        app.world_mut().resource_mut::<Clockwork>().request = Some(TimeScale::Headless);
        app.update();
        app.update();
        let spent = app.world().resource::<TickSpent>().0;
        assert!(spent >= FRAME_BUDGET, "{spent:?}");
    }

    fn now(app: &App) -> SimTime {
        app.world().resource::<Sim>().0.now()
    }

    fn request(app: &mut App, scale: TimeScale) {
        app.world_mut().resource_mut::<Clockwork>().request = Some(scale);
    }

    /// `--x1` ändert nur die Stufe 1×: 600 Frames ergeben genau 200, 240 und 300
    /// Ticks, bei 5× immer gleich viele. Ein Wechsel unterwegs behält den
    /// Tick-Anteil.
    #[test]
    fn x1_stellt_nur_die_stufe_1() {
        let registry = registry();
        let mut sim = new_sim(&registry);
        let mut run = |clock: &mut Clockwork, frames: u32| -> u64 {
            let dt = Duration::from_nanos(FRAME_NS);
            (0..frames).map(|_| clock.frame(&mut sim, dt, None)).sum()
        };
        for (x1, want) in [(20, 200), (24, 240), (30, 300)] {
            let mut clock = Clockwork::new(TimeScale::X1);
            clock.compare(x1);
            assert_eq!(run(&mut clock, 600), want, "{x1} Ticks/s");
            clock = Clockwork::new(TimeScale::X5);
            clock.compare(x1);
            let want = 10 * tps(TimeScale::X5);
            assert_eq!(run(&mut clock, 600), want, "5× mit {x1} Ticks/s");
        }
        // Je Stufe 50 Frames, vier volle Runden: Aus den Anteilen aller Stufen
        // werden zusammen ganze Ticks.
        let mut clock = Clockwork::new(TimeScale::X1);
        clock.compare(20);
        let (mut ticks, mut carried, mut acc) = (0, 0, 0);
        for i in 0..12 {
            assert_eq!(clock.x1, X1_STEPS[i % 3]);
            ticks += run(&mut clock, 50);
            acc += 50 * u128::from(FRAME_NS) * u128::from(clock.x1);
            carried += u32::from(clock.acc > 0);
            clock.next_x1();
        }
        assert!(carried > 6, "{carried} Wechsel mit Rest im Akku");
        assert_eq!(u128::from(ticks), acc / NS_PER_SECOND);
        assert_eq!(clock.acc, acc % NS_PER_SECOND);
        assert_eq!(clock.dropped, 0);
    }

    #[test]
    fn x1_ohne_flag_wie_bisher() {
        for scale in [
            TimeScale::X1,
            TimeScale::X5,
            TimeScale::X20,
            TimeScale::X120,
            TimeScale::Headless,
        ] {
            let mut clock = Clockwork::new(scale);
            let before = clock.clone();
            assert_eq!(Some(clock.x1), TimeScale::X1.ticks_per_real_second());
            assert_eq!(clock.ticks_per_second(), scale.ticks_per_real_second());
            clock.next_x1();
            assert_eq!(clock, before, "ohne --x1 tut X nichts");
        }
    }

    /// Bis zum selben Tick gerechnet, ergeben alle Stufen denselben Zustand und
    /// dasselbe Protokoll, auch mit Wechseln unterwegs und mit Bewohnern in
    /// LOD 0.
    #[test]
    fn x1_aendert_den_zustand_nicht() {
        let start = SimTime::at(1, 7, 34);
        let end = start + HASH_EVERY;
        let run = |x1: Option<u32>, switch: bool| {
            let (content, mut sim, _) = crate::load(&crate::args::Args::default(), start).unwrap();
            let mut clock = recording(TimeScale::X1);
            if let Some(x1) = x1 {
                clock.compare(x1);
            }
            // Auf dem Gehweg vor der Bäckerei.
            clock.focus = FocusWish::at(Vec3::new(4.0, 1.65, 11.5), &content.layout);
            clock.set_scale(&mut sim, TimeScale::X1);
            let (mut frames, mut full) = (0, 0);
            while sim.now() < end {
                // Höchstens ein Tick je Frame, damit alle genau bei `end` stehen.
                clock.frame(&mut sim, Duration::from_millis(33), None);
                frames += 1;
                if switch && frames % 100 == 0 {
                    clock.next_x1();
                }
                let agents = &sim.world().resource::<AgentIndex>().0;
                full = full.max(agents.keys().filter(|&&id| sim.body(id).is_some()).count());
            }
            assert_eq!(sim.now(), end);
            assert!(full > 0, "niemand in LOD 0");
            (frames, sim.state_hash(), clock.log)
        };
        let (frames, hash, log) = run(None, false);
        assert_eq!(log.entries.len(), 3, "Fokus, 1× und ein Hash");
        for (x1, switch) in [(20, false), (24, false), (30, false), (20, true)] {
            let (n, h, l) = run(Some(x1), switch);
            assert_eq!((h, &l), (hash, &log), "{x1} Ticks/s, Wechsel: {switch}");
            assert_eq!(n == frames, x1 == X1_TICKS, "{n} statt {frames} Frames");
        }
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
        let tps = tps(TimeScale::X20);
        // Anlaufen mit Rest im Akku.
        let mut ticks = 0;
        for _ in 0..7 {
            ticks += clock.frame(&mut sim, Duration::from_nanos(FRAME_NS), None);
        }
        assert_eq!(ticks, 7 * FRAME_NS * tps / 1_000_000_000);
        let acc = clock.acc;
        assert!(acc > 0, "Rest im Akku");
        clock.paused = true;
        let at = sim.now();
        for _ in 0..10 {
            assert_eq!(clock.frame(&mut sim, Duration::from_secs(1), None), 0);
        }
        assert_eq!((sim.now(), clock.acc), (at, acc), "Pause zählt kein dt");
        clock.paused = false;
        let n = clock.frame(&mut sim, Duration::from_nanos(FRAME_NS), None);
        let want = (acc + u128::from(FRAME_NS * tps)) / NS_PER_SECOND;
        assert_eq!(u128::from(n), want);
        assert_eq!(sim.now().ticks() - at.ticks(), n);
        assert_eq!(clock.dropped, 0);
        assert!(clock.log.entries.is_empty(), "Pause sendet keinen Intent");
    }

    /// Entwurf §2.4 Nr. 9: ein Spieltag bei „Max“ und danach 1× → 5× → 20×
    /// mit Pause über die Brücke ergeben denselben Hash wie dieselben
    /// Intents mit einem einzigen `run_until` außerhalb der Brücke.
    ///
    /// Die Referenz kommt nicht aus `Clockwork::log`: Der Test merkt sich
    /// selbst vor jedem Wechsel den Tick (`now`), vergleicht das Protokoll damit und
    /// spielt seine eigene Liste nach. Die Tickzahlen je Stufe sind exakt:
    /// Bei fester Schrittweite und durchgereichtem Akku ergeben 120 Frames
    /// die Ticks von zwei Sekunden; ein Zusatz-Tick beim Wechsel fiele auf.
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
        for scale in [TimeScale::X1, TimeScale::X5, TimeScale::X20] {
            let before = now(&app);
            expected_sent.push((before, scale));
            request(&mut app, scale);
            for _ in 0..120 {
                app.update();
            }
            let ticks = now(&app).ticks() - before.ticks();
            assert_eq!(ticks, 2 * tps(scale), "{scale:?}");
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
        let want = (acc + u128::from(FRAME_NS * tps(TimeScale::X20))) / NS_PER_SECOND;
        assert_eq!(u128::from(now(&app).ticks() - paused_at.ticks()), want);

        let clock = app.world().resource::<Clockwork>().clone();
        let expected_log: Vec<LogEntry> = expected_sent
            .iter()
            .map(|&(tick, scale)| LogEntry::Intent(tick, Intent::SetTimeScale(scale)))
            .collect();
        assert_eq!(
            clock.log.entries, expected_log,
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

    /// Eine Pose mit krummen Werten; `i` verschiebt sie ein wenig.
    fn pose(i: u64) -> ViewPose {
        let t = i as f32 * 0.013;
        ViewPose {
            eye: Vec3::new(11.3 + t.sin() * 0.7, 1.650_49, -8.5 + t.cos() * 0.7),
            yaw_deg: 270.004_9 + t * 40.0,
            pitch_deg: -12.345_6 * t.sin(),
        }
    }

    fn poses(clock: &Clockwork) -> usize {
        let is_pose = |e: &&LogEntry| matches!(e, LogEntry::Intent(_, Intent::PlayerPose { .. }));
        clock.log.entries.iter().filter(is_pose).count()
    }

    fn recording(scale: TimeScale) -> Clockwork {
        let mut clock = Clockwork::new(scale);
        clock.log.full = true;
        clock
    }

    /// Was im Protokoll steht, ist schon gerundet und genau das, was die
    /// Simulation bekommt. Eine unbrauchbare Pose wird weder gesendet noch
    /// protokolliert.
    #[test]
    fn gesendet_ist_gerundet() {
        let registry = registry();
        let mut sim = new_sim(&registry);
        let mut clock = recording(TimeScale::X1);
        for i in 0..200 {
            clock.frame(&mut sim, Duration::from_nanos(FRAME_NS), Some(&pose(i)));
        }
        // Eine je Tick: 200 Frames zu 1/60 s.
        assert_eq!(poses(&clock) as u64, 200 * tps(TimeScale::X1) / 60);
        for entry in &clock.log.entries {
            if let LogEntry::Intent(_, intent) = entry {
                assert_eq!(intent.clone().quantized().as_ref(), Ok(intent));
            }
        }
        let west = ViewPose {
            yaw_deg: 270.0,
            ..pose(0)
        };
        clock.frame(&mut sim, Duration::from_millis(50), Some(&west));
        let Some(LogEntry::Intent(_, Intent::PlayerPose { yaw, position, .. })) =
            clock.log.entries.last()
        else {
            panic!("keine Pose: {:?}", clock.log.entries.last());
        };
        assert_eq!((*yaw, position.y), (-90.0, 1.65));
        let seen = sim.inputs().player_pose.expect("Pose angekommen");
        assert_eq!((seen.yaw, seen.position), (*yaw, *position));

        // Dieselben Ticks ohne Pose und mit unbrauchbarer Pose: gleicher Hash.
        let (mut a, mut b) = (new_sim(&registry), new_sim(&registry));
        let (mut plain, mut broken) = (recording(TimeScale::X1), recording(TimeScale::X1));
        let nan = ViewPose {
            pitch_deg: f32::NAN,
            ..west
        };
        let far = ViewPose {
            eye: Vec3::splat(9_000.0),
            ..west
        };
        for bad in [nan, far] {
            let dt = Duration::from_secs(1);
            assert_eq!(plain.frame(&mut a, dt, None), tps(TimeScale::X1));
            assert_eq!(broken.frame(&mut b, dt, Some(&bad)), tps(TimeScale::X1));
        }
        assert!(broken.log.entries.is_empty() && broken.pose_refused);
        assert_eq!(b.inputs().player_pose, None);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    /// Eine Pose je gerechnetem Tick, nur bei 1×, nicht bei Pause, nicht bei
    /// gehaltenem Takt und nicht ohne Spieler. Ohne `full` wächst das Protokoll
    /// nicht mit.
    #[test]
    fn pose_je_tick() {
        let registry = registry();
        let mut app = bridge_app(self::registry(), new_sim(&registry));
        app.world_mut().resource_mut::<Clockwork>().log.full = true;
        let run = |app: &mut App, frames: u64, pose: Option<ViewPose>| {
            app.insert_resource(OutgoingPose(pose));
            let (ticks, sent) = (now(app).ticks(), poses(app.world().resource()));
            for _ in 0..frames {
                app.update();
            }
            (
                now(app).ticks() - ticks,
                (poses(app.world().resource()) - sent) as u64,
            )
        };
        // Der erste Frame hat noch keine Dauer.
        app.update();
        let n = 100 * FRAME_NS * tps(TimeScale::X1) / 1_000_000_000;
        assert_eq!(run(&mut app, 100, Some(pose(3))), (n, n), "1×");
        assert_eq!(run(&mut app, 100, None), (n, 0), "ohne Spieler");
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        assert_eq!(run(&mut app, 50, Some(pose(3))), (0, 0), "Pause");
        app.world_mut().resource_mut::<Clockwork>().paused = false;
        request(&mut app, TimeScale::X5);
        let fast = 100 * FRAME_NS * tps(TimeScale::X5) / 1_000_000_000;
        assert_eq!(run(&mut app, 100, Some(pose(3))), (fast, 0), "5×");
        app.world_mut().resource_mut::<Clockwork>().held = true;
        assert_eq!(run(&mut app, 50, Some(pose(3))), (0, 0), "gehalten");
        app.world_mut().resource_mut::<Clockwork>().held = false;
        request(&mut app, TimeScale::X1);
        app.world_mut().resource_mut::<Clockwork>().log.full = false;
        assert_eq!(run(&mut app, 100, Some(pose(3))), (n, 0), "nicht voll");
        let sim = &app.world().resource::<Sim>().0;
        assert_eq!(
            sim.inputs().last_intent_tick,
            Some(SimTime(now(&app).ticks() - 1))
        );
    }

    /// Ordnung im vollen Protokoll: Ticks steigen nie ab, ein Hash steht vor
    /// den Intents seines Ticks, und jedes Vielfache von [`HASH_EVERY`] kommt
    /// genau einmal vor.
    fn check_order(clock: &Clockwork, from: SimTime, to: SimTime) {
        let mut last = SimTime::ZERO;
        let mut hashes = Vec::new();
        let mut intents_at = None;
        for entry in &clock.log.entries {
            let tick = match entry {
                LogEntry::Intent(tick, _) => {
                    intents_at = Some(*tick);
                    *tick
                }
                LogEntry::Hash(tick, _) => {
                    assert_ne!(intents_at, Some(*tick), "Hash nach Intents");
                    hashes.push(tick.ticks());
                    *tick
                }
            };
            assert!(tick >= last, "{tick:?} nach {last:?}");
            last = tick;
        }
        let want: Vec<u64> = (from.ticks() + 1..=to.ticks())
            .filter(|t| t.is_multiple_of(HASH_EVERY))
            .collect();
        assert_eq!(hashes, want);
    }

    /// Gesendete Fokuspunkte und Zeitfaktoren mit ihrem Tick.
    fn sent(clock: &Clockwork) -> Vec<(SimTime, Intent)> {
        let entry = |e: &LogEntry| match e {
            LogEntry::Intent(_, Intent::PlayerPose { .. }) | LogEntry::Hash(..) => None,
            LogEntry::Intent(tick, intent) => Some((*tick, intent.clone())),
        };
        clock.log.entries.iter().filter_map(entry).collect()
    }

    /// Der Fokus geht nur hinaus, wenn er Zelle oder Gebäude wechselt, und dann
    /// einmal. Schneller als 1×, bei gehaltenem Takt und in der Pause ruht er.
    #[test]
    fn fokus_bei_zelle_und_haus() {
        let registry = registry();
        let layout = SceneLayout::from_registry(&registry, "mini").unwrap();
        let mut sim = new_sim(&registry);
        let mut clock = Clockwork::new(TimeScale::X1);
        let mut look = |clock: &mut Clockwork, x: f32, z: f32| {
            clock.focus = FocusWish::at(Vec3::new(x, 0.0, z), &layout);
            assert!(clock.focus.is_some());
            let before = sent(clock).len();
            for _ in 0..3 {
                clock.frame(&mut sim, Duration::from_nanos(FRAME_NS), None);
            }
            sent(clock).split_off(before)
        };
        let focus = |x: f32, z: f32| Intent::SetFocus {
            position: city_core::Vec3::new(x, 0.0, z),
        };
        let intents = |sent: Vec<(SimTime, Intent)>| -> Vec<Intent> {
            sent.into_iter().map(|(_, intent)| intent).collect()
        };
        assert_eq!(intents(look(&mut clock, 3.0, -6.0)), [focus(3.0, -6.0)]);
        assert_eq!(look(&mut clock, 9.0, -2.0), [], "gleiche Zelle");
        // Aus dem Haus auf den Hof und zurück, in derselben Zelle.
        assert_eq!(intents(look(&mut clock, 9.0, -13.0)), [focus(9.0, -13.0)]);
        assert_eq!(intents(look(&mut clock, 9.0, -2.0)), [focus(9.0, -2.0)]);
        // Auf der Straße in die nächste Zelle, beide Male draußen.
        let outside = |x| layout.building_at([x, 0, 6_500]).is_none();
        assert!(outside(3_000) && outside(19_000));
        assert_eq!(intents(look(&mut clock, 3.0, 6.5)), [focus(3.0, 6.5)]);
        assert_eq!(intents(look(&mut clock, 19.0, 6.5)), [focus(19.0, 6.5)]);

        clock.paused = true;
        assert_eq!(look(&mut clock, 3.0, 6.0), [], "Pause");
        clock.paused = false;
        clock.held = true;
        assert_eq!(look(&mut clock, 3.0, 6.0), [], "gehalten");
        clock.held = false;
        clock.request = Some(TimeScale::X5);
        let fast = intents(look(&mut clock, 3.0, 6.0));
        assert_eq!(fast, [Intent::SetTimeScale(TimeScale::X5)]);
        assert_eq!(look(&mut clock, 9.0, -13.0), [], "5×");
    }

    /// Vor 1× steht der Fokus im selben Tick, auch wenn er sich nicht geändert
    /// hat: Danach weist die Simulation die Stufen zu. Das volle Protokoll bleibt
    /// in Ordnung.
    #[test]
    fn fokus_vor_1x() {
        let registry = registry();
        let layout = SceneLayout::from_registry(&registry, "mini").unwrap();
        let mut sim = new_sim(&registry);
        let mut clock = recording(TimeScale::X1);
        clock.focus = FocusWish::at(Vec3::new(3.0, 1.65, -6.0), &layout);
        let focus = Intent::SetFocus {
            position: city_core::Vec3::new(3.0, 1.65, -6.0),
        };
        let start = sim.now();
        let mut want = Vec::new();
        for scale in [TimeScale::X1, TimeScale::X5, TimeScale::X1] {
            if want.is_empty() {
                clock.set_scale(&mut sim, scale);
            } else {
                clock.request = Some(scale);
            }
            if scale == TimeScale::X1 {
                want.push((sim.now(), focus.clone()));
            }
            want.push((sim.now(), Intent::SetTimeScale(scale)));
            // 5× bis genau auf einen Hash: Er steht vor den Intents seines Ticks.
            let ticks = match scale {
                TimeScale::X5 => 2 * HASH_EVERY - sim.now().ticks(),
                _ => 5,
            };
            for _ in 0..ticks {
                clock.acc = NS_PER_SECOND - 1;
                clock.frame(&mut sim, Duration::from_nanos(1), Some(&pose(0)));
            }
        }
        assert_eq!(sent(&clock), want);
        assert_eq!(sim.now().ticks(), 2 * HASH_EVERY + 5);
        assert_eq!(sim.inputs().focus.map(|f| f.x), Some(3.0));
        check_order(&clock, start, sim.now());
    }

    #[test]
    fn protokoll_an_der_grenze() {
        let registry = registry();
        let mut sim = new_sim(&registry);
        sim.run_until(SimTime::from_ticks(2 * HASH_EVERY - 3), true);
        let start = sim.now();
        let mut clock = recording(TimeScale::X1);
        // Etwas mehr als `n` Ticks bei 1×.
        let lasting = |n: u64| Duration::from_nanos(n * 1_000_000_000 / tps(TimeScale::X1) + 1);
        // 5 Ticks in einem Frame, über das Vielfache hinweg.
        let n = clock.frame(&mut sim, lasting(5), Some(&pose(0)));
        assert_eq!(n, 5);
        assert_eq!(poses(&clock), 5);
        assert_eq!(clock.log.entries.len(), 6);
        // Weiter bis genau auf ein Vielfaches.
        clock.acc = 0;
        let left = 3 * HASH_EVERY - sim.now().ticks();
        for _ in 0..left {
            clock.acc = 0;
            assert_eq!(clock.frame(&mut sim, lasting(1), Some(&pose(1))), 1);
        }
        assert_eq!(sim.now().ticks(), 3 * HASH_EVERY);
        assert!(matches!(clock.log.entries.last(), Some(LogEntry::Hash(..))));
        // „Max“ mit Stücken neben dem Raster, danach wieder 1×.
        clock.acc = 0;
        clock.frame(&mut sim, lasting(7), Some(&pose(2)));
        assert_eq!(sim.now().ticks() % MAX_CHUNK_TICKS, 7);
        clock.frame_budget = Duration::ZERO;
        clock.request = Some(TimeScale::Headless);
        for _ in 0..9 {
            assert_eq!(
                clock.frame(&mut sim, Duration::ZERO, Some(&pose(2))),
                MAX_CHUNK_TICKS
            );
        }
        clock.request = Some(TimeScale::X1);
        clock.frame(&mut sim, Duration::from_secs(1), Some(&pose(3)));
        check_order(&clock, start, sim.now());
    }

    /// Spielt ein Protokoll in einer frischen Simulation nach und gibt die
    /// Ticks der abweichenden Hashes zurück.
    fn replay(registry: &Registry, start: SimTime, log: &IntentLog) -> Vec<u64> {
        let mut sim = new_sim(registry);
        sim.run_until(start, true);
        let mut wrong = Vec::new();
        for entry in &log.entries {
            match entry {
                LogEntry::Intent(tick, intent) => {
                    sim.push_intent(*tick, intent.clone()).unwrap();
                }
                LogEntry::Hash(tick, hash) => {
                    sim.run_until(*tick, true);
                    if sim.state_hash() != *hash {
                        wrong.push(tick.ticks());
                    }
                }
            }
        }
        wrong
    }

    /// Eine Fahrt von zwei Minuten mit ungleichen Frames und 1× → 5× → 1×,
    /// nur aus dem Protokoll nachgespielt: gleicher Hash am Anfang, an jedem
    /// Vielfachen von [`HASH_EVERY`] und am Ende. Wie viele Ticks ein Frame
    /// gerechnet hat, geht nicht ein.
    #[test]
    fn fahrt_im_speicher() {
        let registry = registry();
        let start = SimTime::at(1, 3, 30);
        let mut sim = new_sim(&registry);
        sim.run_until(start, true);
        let mut clock = recording(TimeScale::X1);
        clock.log_hash(&mut sim);
        clock.set_scale(&mut sim, TimeScale::X1);
        let frame_ms = [16, 17, 8, 33, 7, 250, 16, 41, 5, 100];
        let mut elapsed = 0;
        for i in 0.. {
            // 60 s bei 1×, 15 s bei 5×, dann wieder 1×.
            clock.request = match elapsed {
                0..60_000 => None,
                60_000..75_000 => Some(TimeScale::X5),
                _ => Some(TimeScale::X1),
            };
            let ms = frame_ms[i as usize % frame_ms.len()];
            clock.frame(&mut sim, Duration::from_millis(ms), Some(&pose(i)));
            elapsed += ms;
            if elapsed >= 120_000 {
                break;
            }
        }
        clock.log_hash(&mut sim);
        let ticks = sim.now().ticks() - start.ticks();
        let want = 105 * tps(TimeScale::X1) + 15 * tps(TimeScale::X5);
        assert!(ticks.abs_diff(want) <= 10, "{ticks}");
        let hashes = clock.log.entries.iter();
        let hashes = hashes.filter(|e| matches!(e, LogEntry::Hash(..))).count();
        assert_eq!(hashes as u64, 1 + want / HASH_EVERY + 1);
        assert!(
            poses(&clock) as u64 > 100 * tps(TimeScale::X1),
            "{}",
            poses(&clock)
        );
        assert!(replay(&registry, start, &clock.log).is_empty());

        // Gegenprobe: 1 mm in der letzten Pose fällt am Ende auf.
        let mut forged = clock.log.clone();
        let last = forged.entries.iter_mut().rev().find_map(|e| match e {
            LogEntry::Intent(_, Intent::PlayerPose { position, .. }) => Some(position),
            _ => None,
        });
        last.unwrap().x += 0.001;
        assert_eq!(replay(&registry, start, &forged), [sim.now().ticks()]);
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

    const FAUCET: &str = "faucet.drink";

    /// Mo 07:00 mit Spieler, seine Pose in der Wohnung und die Wahl am Wasserhahn dort.
    fn thirsty(at: SimTime) -> (SimWorld, ViewPose, Intent) {
        let (_, sim, _) = crate::load(&crate::locks::tests::game(), at).unwrap();
        let pose = ViewPose {
            eye: crate::player::HOME_FOOT + Vec3::Y * crate::player::EYE_HEIGHT,
            yaw_deg: 0.0,
            pitch_deg: 0.0,
        };
        let choice = Intent::ChooseInteraction {
            object: city_sim::object_id("mini", "a_flat_2_faucet"),
            interaction: FAUCET.into(),
        };
        (sim, pose, choice)
    }

    /// Über 1× rechnet das Bild mit der Wahl einen Tick, das nächste wieder alle. Die Pose
    /// geht davor hinaus, für denselben Tick, und der Hash bei [`HASH_EVERY`] fehlt nicht.
    #[test]
    fn wahl_im_zeitraffer_rechnet_einen_tick() {
        let hash_at = SimTime::at(0, 7, 0).next_aligned(HASH_EVERY);
        for scale in [TimeScale::X5, TimeScale::X120, TimeScale::Headless] {
            let start = SimTime::from_ticks(hash_at.ticks() - 1);
            let (mut sim, pose, choice) = thirsty(start);
            let mut clock = recording(scale);
            clock.acts = vec![choice.clone()];
            let dt = Duration::from_millis(500);
            assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 1, "{scale:?}");
            assert!(clock.acts.is_empty() && !clock.acts_lost);
            let sent = |i: Intent| LogEntry::Intent(start, i.quantized().unwrap());
            let want = [
                sent(pose.intent()),
                sent(choice),
                LogEntry::Hash(hash_at, sim.state_hash()),
            ];
            assert_eq!(clock.log.entries, want, "{scale:?}");
            assert_eq!(sim.player_task().unwrap().interaction, FAUCET);
            assert!(clock.frame(&mut sim, dt, Some(&pose)) > 1, "{scale:?}");
            // Ein Abbruch braucht keine Pose.
            clock.log.entries.clear();
            clock.acts = vec![Intent::AbortInteraction];
            let now = sim.now();
            assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 1);
            let abort = LogEntry::Intent(now, Intent::AbortInteraction);
            assert_eq!(clock.log.entries.first(), Some(&abort));
            assert_eq!(sim.player_task(), None);
        }
    }

    /// Wird bei 1× gewählt und noch vor dem nächsten Tick auf „Max“ geschaltet, rechnet
    /// auch dieses Bild nur einen Tick.
    #[test]
    fn wahl_kurz_vor_dem_zeitraffer() {
        let (mut sim, pose, choice) = thirsty(SimTime::at(0, 7, 0));
        let mut clock = Clockwork::new(TimeScale::X1);
        clock.acts = vec![choice];
        let dt = Duration::from_millis(1);
        assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 0);
        assert!(sim.player_task().is_none() && !clock.acts_lost);
        clock.request = Some(TimeScale::Headless);
        assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 1);
        assert!(sim.player_task().is_some());
        assert!(clock.frame(&mut sim, dt, Some(&pose)) >= MAX_CHUNK_TICKS);
    }

    /// In der Pause geht nichts hinaus, auch nicht danach. Der Takt sagt es, denn auf
    /// diese Wahl kommt keine Antwort.
    #[test]
    fn pause_verwirft_die_wahl() {
        let (mut sim, pose, choice) = thirsty(SimTime::at(0, 7, 0));
        let mut clock = Clockwork::new(TimeScale::X1);
        (clock.paused, clock.acts) = (true, vec![choice]);
        let dt = Duration::from_millis(100);
        assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 0);
        assert!(clock.acts.is_empty() && clock.acts_lost);
        clock.paused = false;
        assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 3);
        assert!(!clock.acts_lost && clock.log.entries.is_empty());
        assert_eq!(sim.player_task(), None);
        assert!(sim.drain_player_events().is_empty());
    }

    fn lapse(until: SimTime) -> Intent {
        Intent::SetLapse(Some(city_core::LapseGoal { until: Some(until) }))
    }

    /// Der Zeitraffer endet mitten im Bild: Der Rest verfällt, der Hash des Halts steht vor
    /// dem Fokus und dem 1×, und beide gelten für denselben Tick. So in jedem Zweig, auch
    /// im Bild der Wahl.
    #[test]
    fn zeitraffer_endet_im_bild() {
        let hash_at = SimTime::at(0, 7, 0).next_aligned(HASH_EVERY);
        let faster = [
            TimeScale::X5,
            TimeScale::X20,
            TimeScale::X120,
            TimeScale::Headless,
        ];
        let dt = Duration::from_millis(550);
        for (scale, until) in faster
            .into_iter()
            .flat_map(|s| [(s, hash_at), (s, hash_at + 1)])
        {
            for ticks in [1, 4] {
                let start = SimTime::from_ticks(until.ticks() - ticks);
                let (mut sim, pose, _) = thirsty(start);
                let layout = SceneLayout::from_registry(&registry(), "mini").unwrap();
                let mut clock = recording(scale);
                clock.focus = FocusWish::at(pose.eye, &layout);
                if ticks == 1 {
                    clock.acts = vec![lapse(until)];
                } else {
                    clock.send(&mut sim, start, lapse(until)).unwrap();
                }
                assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), ticks, "{scale:?}");
                assert_eq!(
                    (sim.now(), clock.scale, clock.acc),
                    (until, TimeScale::X1, 0)
                );
                assert_eq!(sim.last_halt().unwrap().at, until);
                assert!(!clock.act_waiting);
                let sent = sent(&clock).split_off(1);
                assert!(
                    matches!(
                        sent[..],
                        [
                            (a, Intent::SetFocus { .. }),
                            (b, Intent::SetTimeScale(TimeScale::X1)),
                        ] if (a, b) == (until, until)
                    ),
                    "{sent:?}"
                );
                // Weiter mit dem Tempo von 1×, ohne Nachholen.
                let second = Duration::from_secs(1);
                assert_eq!(
                    clock.frame(&mut sim, second, Some(&pose)),
                    tps(TimeScale::X1)
                );
                check_order(&clock, start, sim.now());
            }
        }
    }

    /// Mit Zeitraffer höchstens 20×, im Schlaf 120×; ohne ihn bleibt „Max“. Bei 1× hält ihn
    /// der Takt nicht an.
    #[test]
    fn tempo_im_zeitraffer_begrenzt() {
        let start = SimTime::at(0, 7, 0);
        let until = start + SimTime::TICKS_PER_HOUR;
        let bed = Intent::ChooseInteraction {
            object: city_sim::object_id("mini", "a_flat_2_bed"),
            interaction: "bed.sleep".into(),
        };
        let dt = Duration::from_millis(100);
        for (acts, want) in [
            (vec![lapse(until)], TimeScale::X20),
            (vec![bed.clone(), lapse(until)], TimeScale::X120),
            (vec![bed], TimeScale::Headless),
        ] {
            let (mut sim, pose, _) = thirsty(start);
            let mut clock = recording(TimeScale::Headless);
            clock.acts = acts;
            assert_eq!(clock.frame(&mut sim, dt, Some(&pose)), 1);
            assert_eq!(clock.scale, want);
            let scales = sent(&clock)
                .into_iter()
                .filter(|(_, i)| matches!(i, Intent::SetTimeScale(_)));
            let limit =
                (want != TimeScale::Headless).then_some((start + 1, Intent::SetTimeScale(want)));
            assert_eq!(scales.collect::<Vec<_>>(), Vec::from_iter(limit));
        }

        let (mut sim, pose, _) = thirsty(start);
        let mut clock = recording(TimeScale::X1);
        clock.acts = vec![lapse(start + 5)];
        let second = Duration::from_secs(1);
        let ticks = clock.frame(&mut sim, second, Some(&pose));
        assert_eq!(ticks, tps(TimeScale::X1));
        assert_eq!(sim.last_halt().unwrap().at, start + 5);
        // Eine Pose je Tick und keine doppelt.
        assert_eq!(poses(&clock) as u64, ticks);
        assert_eq!(sent(&clock).len(), 1);
    }
}
