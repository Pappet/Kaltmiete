//! Der Spieler kassiert (Issue #169, Notiz 0061): Tasten und Stand des Kunden.
//!
//! Die Simulation sagt, wer an der Kasse steht und was er bezahlt (`SimWorld::player_till`),
//! den Ablauf rechnet `till_flow`. Zurück geht nur ein Wunsch: `CompleteInteraction` mit der
//! Qualität oder `AutomateInteraction`. Der Ablauf selbst steht nirgends im Zustand: Nach
//! dem Laden beginnt er beim laufenden Kunden von vorn.
//!
//! Er hat beliebig viel Zeit (Notiz 0066). Solange jemand bezahlt, gehören Eingabe und Pfeile
//! der Kasse, und der Zeitraffer ruht (`lapse`). Ist er früher fertig, läuft der Rest von selbst mit 20× nach.
//!
//! | Zeitpunkt | System |
//! | --- | --- |
//! | vor den festen Schritten, vor `lapse::keys` und `player::look` | [`keys`] |
//! | vor dem Takt und `lapse::launch` | [`rest`]: der Rest mit 20×, im Beobachter die Automatik |
//! | nach dem Takt und `act::answers` | [`follow`] |
//! | danach | Anzeige (`till_hud`) |
//!
//! In Aufnahmen tippt die Serie (Zeile `kasse`), die Tasten ruhen.

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use city_content::Registry;
use city_core::{AgentId, Intent, LapseGoal, SimTime, TimeScale};
use city_sim::SimWorld;
use city_sim::player::{Customer, ShiftRating, rated};

use crate::act;
use crate::act_text;
use crate::autopilot;
use crate::bridge::{BridgeSet, Clockwork, Content, Sim, clock_keys};
use crate::camera::{ViewWindow, unfocused};
use crate::lapse::{self, Resting};
use crate::player::{self, ViewMode, first_person, toggle};
use crate::post::{self, Post};
use crate::till_flow::{Line, Press, Sale, Step, quality};
use crate::till_text;

/// Gibt den Rest des Kunden ab.
const AUTOMATE: KeyCode = KeyCode::KeyK;
const REST_SCALE: TimeScale = TimeScale::X20;
/// Für weniger Ticks lohnt kein Zeitraffer.
const SHORT_REST: u64 = 6;

/// Der Kunde, der gerade bezahlt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Serving {
    agent: AgentId,
    pub since: SimTime,
    pub sale: Sale,
    /// Schritt und Ergebnis vor einem Abschluss, der in diesem Bild hinausgeht.
    before: Option<(Step, Option<String>)>,
}

/// Die Kasse in der Ansicht, nie gespeichert.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Desk {
    /// Er steht im Dienst.
    pub on_duty: bool,
    pub serving: Option<Serving>,
    /// Wie der letzte Kunde ausging.
    pub last: Option<String>,
    /// Beginn des Kunden, dessen Rest schon nachläuft.
    rushed: Option<SimTime>,
    /// Um wie viel Promille Erkältung oder Erschöpfung seine Arbeit gerade drücken.
    pub hampered: u16,
    /// Stand der laufenden Schicht (Notiz 0076).
    pub shift: Option<ShiftRating>,
}

impl Desk {
    /// Bedient er gerade jemanden? Dann gehören ihm Eingabe und Pfeile.
    pub fn busy(&self) -> bool {
        self.open().is_some()
    }

    /// Der Kunde, mit dem er noch nicht fertig ist.
    pub fn open(&self) -> Option<&Serving> {
        self.serving.as_ref().filter(|s| s.sale.step != Step::Done)
    }

    /// Gleicht den Stand mit der Simulation ab.
    pub fn sync(&mut self, sim: &SimWorld, registry: &Registry) {
        let Some(till) = sim.player_till() else {
            *self = Self::default();
            return;
        };
        self.on_duty = true;
        self.hampered = 1_000 - till.work.min(1_000);
        self.shift = till.shift;
        let same = |s: &Serving, c: &Customer| (s.agent, s.since) == (c.agent, c.since);
        let customer = till.customer;
        if let Some(old) = &mut self.serving {
            match customer.as_ref().filter(|c| same(old, c)) {
                Some(c) if c.active || old.sale.step == Step::Done => {}
                // Ohne sein Zutun abgegeben.
                Some(_) => {
                    old.sale.step = Step::Done;
                    self.last = Some(till_text::AUTOMATED.to_owned());
                }
                None => {
                    if old.sale.step != Step::Done {
                        self.last = Some(till_text::GONE.to_owned());
                    }
                    self.serving = None;
                }
            }
        }
        if let Some(c) = customer
            && self.serving.is_none()
        {
            let lines = c.goods.iter().map(|(good, qty, price)| Line {
                name: act_text::goods_line(registry, good, *qty),
                price: *price,
            });
            let seed = u64::from(c.agent.0);
            let mut sale = Sale::new(lines.collect(), c.since.ticks().rotate_left(32) ^ seed);
            if !c.active {
                // Hier hat er nie selbst kassiert.
                sale.step = Step::Done;
                self.last = Some(till_text::AUTOMATED.to_owned());
            }
            self.serving = Some(Serving {
                agent: c.agent,
                since: c.since,
                sale,
                before: None,
            });
        }
    }

    /// Ein Tastendruck im Ablauf; am Ende der Abschluss für die Simulation.
    pub fn press(&mut self, press: Press, now: SimTime) -> Option<Intent> {
        let serving = self.serving.as_mut()?;
        let step = serving.sale.step;
        if !serving.sale.press(press) {
            return None;
        }
        serving.before = Some((step, self.last.take()));
        let elapsed = now.ticks().saturating_sub(serving.since.ticks());
        let error = serving.sale.error();
        let permille = quality(error);
        // Die Simulation wertet mit denselben Status-Effekten.
        let counts = rated(Some(permille), 1_000 - self.hampered);
        self.last = Some(till_text::result(error, counts));
        Some(Intent::CompleteInteraction {
            quality: f32::from(permille) / 1_000.0,
            elapsed,
        })
    }

    #[cfg(test)]
    pub fn serving_for_test(sale: Sale) -> Self {
        Self {
            on_duty: true,
            serving: Some(Serving {
                agent: AgentId(1),
                since: SimTime::ZERO,
                sale,
                before: None,
            }),
            ..Self::default()
        }
    }

    fn automate(&mut self) -> Option<Intent> {
        let serving = self.serving.as_mut()?;
        if serving.sale.step == Step::Done {
            return None;
        }
        serving.before = Some((serving.sale.step, self.last.take()));
        serving.sale.step = Step::Done;
        self.last = Some(till_text::AUTOMATED.to_owned());
        Some(Intent::AutomateInteraction)
    }
}

pub struct TillPlugin;

impl Plugin for TillPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Desk>()
            .add_systems(
                RunFixedMainLoop,
                keys.run_if(first_person)
                    .after(toggle)
                    .before(lapse::keys)
                    .before(act::keys)
                    .before(post::keys)
                    .before(player::look)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                (
                    // Davor: Wählt der Spieler im selben Bild ein Tempo, gilt seins.
                    rest.after(clock_keys)
                        .after(BridgeSet::Input)
                        .before(lapse::launch)
                        .before(BridgeSet::Tick),
                    follow
                        .after(act::answers)
                        .after(BridgeSet::Tick)
                        .before(lapse::settle)
                        .before(BridgeSet::Scene),
                ),
            );
    }
}

const NEXT: [KeyCode; 2] = [KeyCode::Enter, KeyCode::NumpadEnter];
const PRESSES: [(KeyCode, Press); 4] = [
    (KeyCode::ArrowLeft, Press::Smaller),
    (KeyCode::ArrowRight, Press::Larger),
    (KeyCode::ArrowUp, Press::Put),
    (KeyCode::ArrowDown, Press::Take),
];

/// Eingabe, Pfeile und `K`, solange jemand bezahlt. In der Pause ruhen sie: Ein Abschluss
/// ginge nicht hinaus. Ein offenes Postfach behält seine Tasten.
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    (sim, post): (Res<Sim>, Res<Post>),
    mut clock: ResMut<Clockwork>,
    mut desk: ResMut<Desk>,
) {
    if unfocused(&window)
        || (clock.held || clock.paused || post.open)
        || !desk.busy()
        || autopilot::steers(&sim.0, &clock)
    {
        return;
    }
    let now = sim.0.now();
    if keys.just_pressed(AUTOMATE) {
        let wish = desk.automate();
        clock.acts.extend(wish);
        return;
    }
    let arrows = PRESSES.iter().filter(|(key, _)| keys.just_pressed(*key));
    let next = keys.any_just_pressed(NEXT).then_some(Press::Next);
    for press in arrows.map(|&(_, press)| press).chain(next) {
        let wish = desk.press(press, now);
        clock.acts.extend(wish);
    }
}

/// Was ohne Taste geschieht: Ist er mit dem Kunden fertig, läuft der Rest mit 20×. Sieht er
/// als Beobachter zu, kassiert es automatisch, denn dort fehlen Kasten und Tasten. In der
/// Pause beginnt nichts: Tempo und Wunsch gehen nur zusammen hinaus.
fn rest(
    (sim, mode): (Res<Sim>, Res<ViewMode>),
    mut clock: ResMut<Clockwork>,
    mut desk: ResMut<Desk>,
) {
    if clock.held || clock.paused {
        return;
    }
    let sim = &sim.0;
    if *mode == ViewMode::Observer {
        if desk.busy() {
            let wish = desk.automate();
            clock.acts.extend(wish);
        }
        return;
    }
    let customer = sim.player_till().and_then(|t| t.customer);
    if let Some(rest) = customer.filter(|c| !c.active && desk.rushed != Some(c.since))
        && clock.scale == TimeScale::X1
        && sim.lapse().is_none()
        && rest.ends_at > sim.now() + SHORT_REST
    {
        desk.rushed = Some(rest.since);
        clock.request = Some(REST_SCALE);
        clock
            .acts
            .push(Intent::SetLapse(Some(LapseGoal { until: None })));
    }
}

/// Folgt der Simulation: neuer Kunde und wie er endet.
pub fn follow(
    (sim, content): (Res<Sim>, Res<Content>),
    clock: Res<Clockwork>,
    (mut desk, mut post, mut resting): (ResMut<Desk>, ResMut<Post>, ResMut<Resting>),
) {
    let sim = &sim.0;
    let mut next = desk.clone();
    // Was die Pause verschluckt hat, steht noch aus.
    if let Some(serving) = &mut next.serving
        && let Some((step, last)) = serving.before.take()
        && clock.acts_lost
    {
        serving.sale.step = step;
        next.last = last;
    }
    next.sync(sim, &content.registry);
    let since = |d: &Desk| d.open().map(|s| s.since);
    if !clock.held && since(&next).is_some() && since(&next) != since(&desk) {
        // Jetzt gehören ihm die Tasten der Kästen.
        if post.open {
            post.close(sim);
        }
        resting.panel = None;
    }
    desk.set_if_neq(next);
}

#[cfg(test)]
mod tests;
