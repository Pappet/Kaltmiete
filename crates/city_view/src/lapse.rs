//! Warten und Schlafen im Zeitraffer (Issue #166, Notiz 0059): der Kasten dafür, die
//! Zeittasten zu Fuß und warum der Zeitraffer endete.
//!
//! `R` öffnet „Warten“, `E` am Bett den Wecker, wer schläft, bekommt mit `R`
//! „Weiterschlafen“. Pfeil hoch und runter stellen die Zeit, Eingabe beginnt, am Bett auch
//! `E`. `2` und `3` warten ohne Ziel oder wechseln das Tempo, `4` nur im Schlaf. Bei offenem
//! Kasten beginnt eine Ziffer mit dessen Ziel. Gehen und `1` beenden.
//!
//! Wann ein Zeitraffer von selbst endet, entscheidet die Simulation (`city_sim::player`).
//! Hier entsteht nur der Wunsch: Tempo und `SetLapse` gehen im selben Bild an den Takt, zu
//! Fuß läuft also nie etwas über 1× ohne die Halteregeln. Schlafen braucht zwei Schritte:
//! erst die Wahl, und sobald er schläft, den Zeitraffer mit dem Wecker.
//!
//! | Zeitpunkt | System |
//! | --- | --- |
//! | vor den festen Schritten, vor `act::keys` und `player::look` | [`keys`] |
//! | nach allen Tasten, vor dem Takt | [`launch`], [`sync`] |
//! | `BridgeSet::Tick` | der Takt sendet und rechnet bis zum Halt |
//! | danach, nach `act::answers` | [`settle`] |
//! | danach | Anzeige (`hud`, `lapse_hud`) |
//!
//! [`launch`] steht hinter den Tasten des Takts: Erst dort steht fest, ob er pausiert, und
//! in der Pause verfiele `SetLapse`, das Tempo aber nicht.
//!
//! Das Plugin gehört nur in Läufe mit Spieler und braucht die von `act` und `post`. In
//! Aufnahmen ruht alles davon: Die Serie beginnt den Zeitraffer selbst, die Zeile stellt
//! [`Resting::still`], den Kasten [`pose`].

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use city_content::Registry;
use city_core::{Intent, LapseGoal, ObjectId, SimTime, TimeScale};
use city_sim::SimWorld;
use city_sim::player::{Halt, PlayerPhase, SHORTEST_LAPSE};

use crate::act::{self, Doing, NOTE_SECONDS, Note, Offer, ticks_at_x1};
use crate::act_text::Row;
use crate::autopilot::steers;
use crate::bridge::{BridgeSet, Clockwork, Content, SCALE_KEYS, Sim, clock_keys};
use crate::camera::{ViewWindow, unfocused};
use crate::lapse_text;
use crate::player::{self, MOVE_KEYS, Player, ViewMode, first_person, toggle};
use crate::post::{self, Post, Repeat};
use crate::till::Desk;

/// Tempo aus dem Kasten; danach wechseln es die Ziffern.
const WAIT_SCALE: TimeScale = TimeScale::X20;
const SLEEP_SCALE: TimeScale = TimeScale::X120;
/// Die Pfeile stellen auf volle halbe Stunden.
const STEP: u64 = 30 * SimTime::TICKS_PER_MINUTE;
/// So weit reicht das Warten höchstens.
const LONGEST_WAIT: u64 = SimTime::TICKS_PER_DAY;
/// So lange steht der Grund des Endes (Echtsekunden).
const ENDED_SECONDS: f32 = 6.0;

/// Was der Kasten beginnt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Wait,
    /// Das Bett, wie es beim Öffnen im Fadenkreuz stand.
    Sleep {
        object: ObjectId,
        interaction: String,
    },
    /// Er schläft schon.
    SleepOn {
        interaction: String,
    },
}

/// Der offene Kasten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    pub what: What,
    /// Ziel oder Wecker; `None`: bis etwas geschieht.
    pub until: Option<SimTime>,
    /// Ziel oder Wecker von vorher, noch nicht erreicht. Es bleibt wählbar, auch wenn es
    /// näher liegt als eine halbe Stunde.
    pub set: Option<SimTime>,
}

/// Das Ziel, mit dem zuletzt ein Zeitraffer begann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Goal {
    until: SimTime,
    /// Er schlief dabei: Es ist sein Wecker.
    sleeps: bool,
}

fn half_hour_from(at: SimTime) -> SimTime {
    SimTime::from_ticks(at.ticks().next_multiple_of(STEP))
}

impl Panel {
    /// `set` ist das Ziel von vorher; liegt es noch vor ihm, schlägt der Kasten es vor.
    fn wait(sim: &SimWorld, set: Option<SimTime>) -> Self {
        let set = set.filter(|&at| at > sim.now());
        let mut panel = Self {
            what: What::Wait,
            until: None,
            set,
        };
        panel.until = set.or(Some(panel.bounds(sim).0));
        panel
    }

    fn sleep(sim: &SimWorld, what: What, set: Option<SimTime>) -> Self {
        let id = what.interaction().unwrap_or_default();
        let set = set.filter(|&at| at > sim.now());
        let until = set.or(sim.suggested_alarm(id));
        Self { what, until, set }
    }

    /// Früheste halbe Stunde und spätestes Ziel. Früher geht nur das Ziel von vorher.
    fn bounds(&self, sim: &SimWorld) -> (SimTime, SimTime) {
        let now = sim.now();
        let latest = match self.what.interaction() {
            Some(id) => sim.latest_alarm(id).unwrap_or(now),
            None => SimTime::from_ticks((now + LONGEST_WAIT).ticks() / STEP * STEP),
        };
        let mut earliest = half_hour_from(now + SHORTEST_LAPSE).min(latest);
        if let Some(set) = self.set.filter(|&at| at > now) {
            earliest = earliest.min(set);
        }
        (earliest, latest)
    }

    /// Eine halbe Stunde später oder früher. Vor dem frühesten Ziel wartet er ohne eines.
    fn step(&mut self, sim: &SimWorld, later: bool) {
        let (earliest, latest) = self.bounds(sim);
        self.until = match self.until {
            None if later => Some(earliest),
            None => None,
            Some(at) if later => Some(at.next_aligned(STEP).min(latest)),
            Some(at) => {
                let before = SimTime::from_ticks((at.ticks() - 1) / STEP * STEP);
                match self.what {
                    What::Wait if before < earliest => None,
                    _ => Some(before.max(earliest)),
                }
            }
        };
    }

    /// Hält das Ziel gültig, während die Zeit läuft. `false`: Der Kasten passt nicht mehr.
    fn follow(&mut self, sim: &SimWorld, clock: &Clockwork, doing: &Doing) -> bool {
        let (earliest, latest) = self.bounds(sim);
        if let Some(until) = &mut self.until {
            if *until < earliest.min(sim.now() + SHORTEST_LAPSE) {
                *until = earliest;
            }
            *until = (*until).min(latest);
        }
        match &self.what {
            What::Wait => sim.player().is_some(),
            What::Sleep { .. } => sim.player().is_some() && !doing.busy() && !steers(sim, clock),
            What::SleepOn { .. } => asleep(sim, clock).is_some(),
        }
    }

    /// Höchstdauer des Schlafs, wenn an diesem Ziel keine halbe Stunde mehr hinzukommt.
    pub fn limit(&self, sim: &SimWorld) -> Option<u64> {
        let latest = sim.latest_alarm(self.what.interaction()?)?;
        let from = match (&self.what, sim.player_task().map(|t| t.phase)) {
            (What::SleepOn { .. }, Some(PlayerPhase::Running { started_at, .. })) => started_at,
            _ => sim.now(),
        };
        let full = self.until.is_some_and(|at| at.next_aligned(STEP) > latest);
        full.then(|| latest - from)
    }
}

impl What {
    /// Interaktion mit Wecker.
    fn interaction(&self) -> Option<&str> {
        match self {
            Self::Wait => None,
            Self::Sleep { interaction, .. } | Self::SleepOn { interaction } => Some(interaction),
        }
    }
}

/// Ein Zeitraffer, der im nächsten Takt beginnt.
#[derive(Clone, Debug, PartialEq)]
struct Start {
    until: Option<SimTime>,
    scale: TimeScale,
    /// Erst, wenn diese gewählte Interaktion läuft.
    after: Option<String>,
}

/// Warten und Schlafen in der Ansicht, nie gespeichert.
#[derive(Resource, Clone, Debug, Default)]
pub struct Resting {
    pub panel: Option<Panel>,
    start: Option<Start>,
    goal: Option<Goal>,
    /// `E` gilt in diesem Bild dem Kasten oder öffnet ihn, `act::keys` lässt es aus.
    pub owns_e: bool,
    repeat: Repeat,
    /// Letzter gesehener Halt.
    seen: Option<Halt>,
    /// Warum der letzte endete und wie lange das noch steht.
    ended: Option<(String, f32)>,
    /// Zeile unter dem Kompass, außer in der Pause.
    pub line: Option<String>,
    /// Tick, in dem das Ende schon an die Simulation geht.
    told: Option<SimTime>,
    /// Aufnahme mit offenem Kasten.
    pub posed: bool,
}

impl Resting {
    /// Nach dem Laden. Ein Zeitraffer im Stand endet mit 1×, aber sein Ziel bleibt
    /// vorgeschlagen: Sonst stellte „Weiterschlafen“ den Wecker um.
    pub fn resumed(sim: &SimWorld) -> Self {
        let sleeps = sim.player_task().is_some_and(|task| {
            let running = matches!(task.phase, PlayerPhase::Running { .. });
            running && sim.latest_alarm(&task.interaction).is_some()
        });
        let until = sim.lapse().and_then(|lapse| lapse.until);
        Self {
            goal: until.map(|until| Goal { until, sleeps }),
            seen: sim.last_halt().cloned(),
            ..Self::default()
        }
    }

    fn sleep_panel(&self) -> bool {
        let what = self.panel.as_ref().map(|p| &p.what);
        matches!(what, Some(What::Sleep { .. } | What::SleepOn { .. }))
    }

    /// Merkt sich, warum der Zeitraffer endete, wenn der letzte Halt neu ist. Im Tick des Halts
    /// aufrufen: Im Tick danach ist der Schlaf mit dem Wecker schon zu Ende.
    pub fn note_halt(&mut self, sim: &SimWorld, clock: &Clockwork, registry: &Registry) -> bool {
        if sim.last_halt() == self.seen.as_ref() {
            return false;
        }
        self.seen = sim.last_halt().cloned();
        let sleeps = asleep(sim, clock).is_some();
        let text = self.seen.as_ref();
        let text = text.and_then(|h| lapse_text::ended(h, sleeps, sim, registry));
        self.ended = text.map(|text| (text, ENDED_SECONDS));
        true
    }

    /// Zeile für eine Aufnahme aus seinen Augen, wie sie das Spiel zeigte, wenn es seit dem
    /// Ende bei 1× gelaufen wäre; von außen keine.
    pub fn still(&mut self, sim: &SimWorld, clock: &Clockwork, eyes: bool) {
        let halt = sim.last_halt();
        let fresh = halt.is_some_and(|h| sim.now() < h.at + ticks_at_x1(ENDED_SECONDS));
        self.line = match sim.lapse() {
            _ if !eyes => None,
            Some(lapse) => Some(running(lapse.until, sim, clock)),
            None => self.ended.as_ref().filter(|_| fresh).map(|e| e.0.clone()),
        };
    }
}

/// Zeile, solange er läuft.
fn running(until: Option<SimTime>, sim: &SimWorld, clock: &Clockwork) -> String {
    lapse_text::running(until, asleep(sim, clock).is_some(), steers(sim, clock))
}

/// Gelten die Ziffern dem Warten und Schlafen? Zu Fuß mit lebendem Spieler; sonst schalten
/// sie wie im Beobachter ([`clock_keys`]).
pub fn owns_digits(resting: Option<&Resting>, mode: ViewMode, sim: &SimWorld) -> bool {
    resting.is_some() && mode == ViewMode::FirstPerson && sim.player().is_some()
}

/// Läuft diese Interaktion des Spielers?
fn runs(sim: &SimWorld, id: &str) -> bool {
    let task = sim.player_task();
    task.is_some_and(|t| t.interaction == id && matches!(t.phase, PlayerPhase::Running { .. }))
}

/// Die laufende Interaktion, wenn sie einen Wecker hat: Er schläft. Im Autopilot `None`, da
/// steht er nach seinem Tagesplan auf.
fn asleep(sim: &SimWorld, clock: &Clockwork) -> Option<String> {
    if steers(sim, clock) {
        return None;
    }
    let id = sim.player_task()?.interaction;
    (runs(sim, &id) && sim.latest_alarm(&id).is_some()).then_some(id)
}

pub struct LapsePlugin;

impl Plugin for LapsePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Resting>()
            .add_systems(
                RunFixedMainLoop,
                keys.run_if(first_person)
                    .after(toggle)
                    .before(act::keys)
                    .before(post::keys)
                    .before(player::look)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                (
                    (launch, sync)
                        .chain()
                        .after(clock_keys)
                        .after(BridgeSet::Input)
                        .before(BridgeSet::Tick),
                    settle.after(act::answers).before(BridgeSet::Scene),
                    pose.after(settle).after(act::answers),
                ),
            );
    }
}

/// Das Bett im Fadenkreuz, wenn er sich hineinlegen kann. Was gesperrt ist, sagt `act::keys`.
fn bed(sim: &SimWorld, offer: &Offer, doing: &Doing) -> Option<What> {
    let free = |(_, row): &(ObjectId, &Row)| {
        !doing.busy() && row.blocked.is_none() && sim.latest_alarm(&row.id).is_some()
    };
    let (object, row) = offer.chosen().filter(free)?;
    Some(What::Sleep {
        object,
        interaction: row.id.clone(),
    })
}

/// Der Kasten einer Aufnahme: der, den `R` im Schlaf oder `E` am Bett öffnete, sonst „Warten“.
fn pose(
    (sim, offer): (Res<Sim>, Res<Offer>),
    (clock, doing): (Res<Clockwork>, Res<Doing>),
    mut resting: ResMut<Resting>,
) {
    if !clock.held {
        return;
    }
    let sim = &sim.0;
    let panel = (resting.posed && sim.player().is_some()).then(|| {
        let on = asleep(sim, &clock).map(|interaction| What::SleepOn { interaction });
        match on.or_else(|| bed(sim, &offer, &doing)) {
            Some(what) => Panel::sleep(sim, what, None),
            None => Panel::wait(sim, None),
        }
    });
    if resting.panel != panel {
        resting.panel = panel;
    }
}

/// Alles, was die Tasten verändern.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Wishes<'w> {
    clock: ResMut<'w, Clockwork>,
    doing: ResMut<'w, Doing>,
    player: ResMut<'w, Player>,
    note: ResMut<'w, Note>,
    fixed: Res<'w, Time<Fixed>>,
}

/// `R`, `E` am Bett, Pfeil hoch und runter, Eingabe und die Ziffern.
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    time: Res<Time<Real>>,
    (sim, offer, desk): (Res<Sim>, Res<Offer>, Option<Res<Desk>>),
    mut wishes: Wishes,
    mut post: ResMut<Post>,
    mut resting: ResMut<Resting>,
) {
    let (sim, resting) = (&sim.0, &mut *resting);
    resting.owns_e = false;
    if wishes.clock.held || unfocused(&window) || sim.player().is_none() {
        return;
    }
    if desk.is_some_and(|d| d.busy()) {
        // Wer kassiert, wartet nicht: Eingabe und Pfeile gehören der Kasse.
        (resting.panel, resting.start) = (None, None);
        return;
    }
    let bed = bed(sim, &offer, &wishes.doing);
    resting.owns_e = resting.sleep_panel() || bed.is_some();
    if keys.any_just_pressed(MOVE_KEYS) {
        // Auf 1× geht `player::input`.
        (resting.panel, resting.start) = (None, None);
        return;
    }
    let e = keys.just_pressed(KeyCode::KeyE) && resting.owns_e;
    let enter = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    if keys.just_pressed(KeyCode::KeyR) {
        let open = resting
            .panel
            .is_none()
            .then(|| match asleep(sim, &wishes.clock) {
                Some(interaction) => {
                    let what = What::SleepOn { interaction };
                    Panel::sleep(sim, what, resting.goal(true))
                }
                // Wer selbst beendet hat, wartet nicht mehr darauf.
                None => {
                    let waits = sim.lapse().is_some() || sim.last_halt().is_some();
                    Panel::wait(sim, resting.goal(false).filter(|_| waits))
                }
            });
        resting.open(open, &mut post, sim);
    } else if e && !resting.sleep_panel() {
        let panel = bed.map(|what| Panel::sleep(sim, what, None));
        resting.open(panel, &mut post, sim);
    } else if e || enter {
        let scale = match resting.sleep_panel() {
            true => SLEEP_SCALE,
            false => WAIT_SCALE,
        };
        resting.confirm(scale, &mut wishes);
    }
    if let Some(panel) = &mut resting.panel {
        let step = resting.repeat.steps(&keys, time.delta_secs());
        if step != 0 {
            panel.step(sim, step < 0);
        }
    }
    let digit = SCALE_KEYS.iter().find(|(key, _)| keys.just_pressed(*key));
    if let Some(&(_, scale)) = digit {
        resting.digit(scale, sim, &mut wishes);
    }
}

impl Resting {
    /// Das letzte Ziel, wenn es dem Schlaf oder dem Warten galt.
    fn goal(&self, sleeps: bool) -> Option<SimTime> {
        let goal = self.goal.filter(|g| g.sleeps == sleeps);
        goal.map(|g| g.until)
    }

    /// Öffnet oder schließt. Postfach und Kasten liegen am selben Platz.
    fn open(&mut self, panel: Option<Panel>, post: &mut Post, sim: &SimWorld) {
        if panel.is_some() && post.open {
            post.close(sim);
        }
        (self.panel, self.repeat) = (panel, Repeat::default());
    }

    /// Beginnt, was im Kasten steht. In der Pause bleibt er offen.
    fn confirm(&mut self, scale: TimeScale, wishes: &mut Wishes) {
        if wishes.clock.paused {
            return;
        }
        let Some(Panel { what, until, .. }) = self.panel.take() else {
            return;
        };
        let mut start = Start {
            until,
            scale,
            after: None,
        };
        if let What::Sleep {
            object,
            interaction,
        } = what
        {
            start.after = Some(interaction.clone());
            let overstep = wishes.fixed.overstep_fraction();
            let Wishes {
                clock,
                doing,
                player,
                ..
            } = wishes;
            act::choose(object, interaction, overstep, clock, doing, player);
        }
        self.start = Some(start);
    }

    fn digit(&mut self, scale: TimeScale, sim: &SimWorld, wishes: &mut Wishes) {
        // Über 1× läuft zu Fuß nur ein Zeitraffer. Bei 1× steht sein Ende schon fest, auch
        // wenn die Simulation es erst im nächsten Tick erfährt.
        let running = sim.lapse().is_some() && wishes.clock.scale != TimeScale::X1;
        let at_bed = matches!(&self.panel, Some(p) if matches!(p.what, What::Sleep { .. }));
        match scale {
            TimeScale::X1 => {
                self.start = None;
                wishes.clock.request = Some(scale);
            }
            TimeScale::Headless => {
                let text = lapse_text::NO_MAX.to_owned();
                wishes.note.show(text, NOTE_SECONDS);
            }
            _ if let Some(start) = &mut self.start => start.scale = scale,
            _ if at_bed => self.confirm(scale, wishes),
            _ if scale > sim.max_scale() => {
                let text = lapse_text::ONLY_ASLEEP.to_owned();
                wishes.note.show(text, NOTE_SECONDS);
            }
            _ if running => wishes.clock.request = Some(scale),
            _ if self.panel.is_some() => self.confirm(scale, wishes),
            _ => {
                self.start = Some(Start {
                    until: None,
                    scale,
                    after: None,
                });
            }
        }
    }
}

/// Beginnt den Zeitraffer: Tempo und Ziel im selben Bild. In der Pause beginnt keiner. Läuft
/// nach `till::rest` und ersetzt dessen Tempo: Was der Spieler wählt, geht vor.
pub(crate) fn launch(
    mode: Res<ViewMode>,
    (sim, post): (Res<Sim>, Res<Post>),
    mut clock: ResMut<Clockwork>,
    mut resting: ResMut<Resting>,
) {
    if clock.held {
        return;
    }
    if *mode == ViewMode::Observer {
        (resting.panel, resting.start) = (None, None);
    }
    if post.open {
        resting.panel = None;
    }
    let ready = |start: &mut Start| start.after.as_ref().is_none_or(|id| runs(&sim.0, id));
    // Eine Wahl, die schon läuft, wartet die Pause ab.
    if clock.paused {
        resting.start.take_if(|start| start.after.is_none());
        return;
    }
    if let Some(Start { until, scale, .. }) = resting.start.take_if(ready) {
        clock.request = Some(scale);
        let sleeps = asleep(&sim.0, &clock).is_some();
        // Ohne Ziel schläft er weiter bis zum Wecker von vorher.
        match until {
            Some(until) => resting.goal = Some(Goal { until, sleeps }),
            None => resting.goal = resting.goal.filter(|g| sleeps && g.sleeps),
        }
        let goal = Some(LapseGoal { until });
        clock.acts.push(Intent::SetLapse(goal));
    }
}

/// Beendet einen Zeitraffer, der im Beobachter oder bei 1× noch läuft: Er hielte dort an,
/// ohne dass jemand wartet. Je Tick einmal, denn erst der Tick beendet ihn.
fn sync(
    mode: Res<ViewMode>,
    sim: Res<Sim>,
    mut clock: ResMut<Clockwork>,
    mut resting: ResMut<Resting>,
) {
    if clock.held {
        return;
    }
    let now = sim.0.now();
    let slow = clock.request.unwrap_or(clock.scale) == TimeScale::X1;
    if slow && clock.scale != TimeScale::X1 {
        // Den Wechsel auf 1× sendet der Takt, auch in der Pause. Er beendet ihn schon.
        resting.told = Some(now);
    }
    let ends = slow || *mode == ViewMode::Observer;
    if ends && !clock.paused && sim.0.lapse().is_some() && resting.told != Some(now) {
        clock.acts.push(Intent::SetLapse(None));
        resting.told = Some(now);
    }
}

/// Räumt nach dem Takt auf: eine Wahl ohne Schlaf, das Ziel im Kasten, der Grund des Endes
/// und die Zeile unter dem Kompass.
pub fn settle(
    time: Res<Time<Real>>,
    (sim, content): (Res<Sim>, Res<Content>),
    (clock, doing): (Res<Clockwork>, Res<Doing>),
    mut resting: ResMut<Resting>,
) {
    if clock.held {
        return;
    }
    let (sim, resting) = (&sim.0, &mut *resting);
    let idle = clock.acts_lost || !doing.busy();
    resting.start.take_if(|s| s.after.is_some() && idle);
    resting.panel.take_if(|p| !p.follow(sim, &clock, &doing));

    if !resting.note_halt(sim, &clock, &content.registry)
        && let Some((_, left)) = &mut resting.ended
        && !clock.paused
    {
        *left -= time.delta_secs();
    }
    resting.ended.take_if(|(_, left)| *left <= 0.0);
    // Der Rest eines Kunden läuft nur einen Augenblick nach (`till`).
    let serves = sim.player_till().is_some_and(|t| t.customer.is_some());
    let lapse = sim
        .lapse()
        .filter(|_| clock.scale != TimeScale::X1 && !serves);
    resting.line = match lapse {
        Some(lapse) => Some(running(lapse.until, sim, &clock)),
        None => resting.ended.as_ref().map(|(text, _)| text.clone()),
    };
}

#[cfg(test)]
mod tests;
