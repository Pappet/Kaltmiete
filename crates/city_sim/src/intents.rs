//! Intent-Puffer: Eingaben mit Tick-Stempel, verarbeitet zu Beginn ihres Ticks.
//!
//! Reihenfolge innerhalb eines Ticks ist die Eingangsreihenfolge. Der
//! Ereignissprung überspringt nie einen Tick, für den ein Intent vorliegt.

use crate::determinism::StateHasher;
use crate::goods::loose::LoosePose;
use crate::player::Mailbox;
use crate::player::door::DoorRequests;
use crate::player::lamp::SwitchRequests;
use crate::player::lapse::LapseInput;
use crate::world::Clock;
use bevy_ecs::prelude::*;
use city_core::intent::quality_permille;
use city_core::{
    Intent, IntentValueError, ItemAction, ItemId, Money, ObjectId, RepairBy, SimTime, TimeScale,
    Vec3,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum IntentError {
    #[error("Intent für {tick:?} liegt vor der aktuellen Spielzeit {now:?}")]
    TickInPast { tick: SimTime, now: SimTime },
    #[error("Intent mit unbrauchbarem Wert: {0}")]
    Value(#[from] IntentValueError),
}

/// Noch nicht verarbeitete Intents, sortiert nach (Tick, Eingangsnummer).
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct IntentQueue {
    pending: BTreeMap<(SimTime, u64), Intent>,
    next_seq: u64,
}

impl IntentQueue {
    /// Reiht einen Intent ein. `now` ist die aktuelle Spielzeit; Intents für
    /// den aktuellen Tick sind erlaubt, für vergangene nicht.
    pub fn push(&mut self, now: SimTime, tick: SimTime, intent: Intent) -> Result<(), IntentError> {
        if tick < now {
            return Err(IntentError::TickInPast { tick, now });
        }
        self.pending.insert((tick, self.next_seq), intent);
        self.next_seq += 1;
        Ok(())
    }

    /// Frühester Tick mit ausstehendem Intent.
    pub fn next_tick(&self) -> Option<SimTime> {
        self.pending.keys().next().map(|(tick, _)| *tick)
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Entnimmt alle Intents bis einschließlich `tick` in fester Reihenfolge.
    fn drain_until(&mut self, tick: SimTime) -> Vec<Intent> {
        // Alles ab `(tick + 1, 0)` bleibt liegen; bei `u64::MAX` gibt es keinen
        // späteren Tick, dann wird alles entnommen.
        let rest = match tick.ticks().checked_add(1) {
            Some(next) => self.pending.split_off(&(SimTime(next), 0)),
            None => BTreeMap::new(),
        };
        std::mem::replace(&mut self.pending, rest)
            .into_values()
            .collect()
    }
}

/// Pose des Spieler-Agenten, wie sie der First-Person-Controller meldet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerPose {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

/// Eine Eingabe des Spielers an seinen Agenten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerCommand {
    /// Interaktion an einem Objekt beginnen.
    Choose {
        object: ObjectId,
        interaction: String,
    },
    /// Abbrechen, was gerade läuft.
    Abort,
    /// Aktiv ausgeführt und fertig: Qualität in Promille, gebrauchte Ticks.
    Complete { quality: u16, elapsed: u64 },
    /// Den Mangel an einem Objekt melden.
    ReportDefect { object: ObjectId },
    /// Den Rest der aktiven Ausführung abgeben.
    Automate,
    /// Bis zu `amount` auf den Mietrückstand zahlen.
    PayArrears { amount: Money },
    /// Wer den Mangel an einem Objekt in seinem Haus behebt.
    DecideRepair { object: ObjectId, by: RepairBy },
    /// Eine Rechnung des Handwerkers zahlen.
    PayBill { bill: u32 },
    /// Nach einem Gegenstand greifen oder etwas mit einem getragenen tun.
    UseItem { item: ItemId, action: HandAction },
    /// Eine Wohnung inserieren oder das Inserat zurückziehen.
    AdvertiseFlat { unit: String, on: bool },
    /// Einem Bewerber zu- oder absagen.
    AnswerApplicant { applicant: u32, accept: bool },
}

/// [`ItemAction`] mit eingerasteter Ablagepose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandAction {
    PickUp,
    PutDown { pose: LoosePose },
    Discard { pose: LoosePose },
    Stow,
    PutInto { container: ObjectId },
    Consume,
}

impl From<ItemAction> for HandAction {
    fn from(action: ItemAction) -> Self {
        // Nach Osten x, nach Süden z: das y des Grundrisses.
        let snapped = |at: Vec3, yaw: f32| {
            LoosePose::snapped(f64::from(at.x), f64::from(at.z), f64::from(yaw))
        };
        match action {
            ItemAction::PickUp => Self::PickUp,
            ItemAction::PutDown { position, yaw } => Self::PutDown {
                pose: snapped(position, yaw),
            },
            ItemAction::Discard { position, yaw } => Self::Discard {
                pose: snapped(position, yaw),
            },
            ItemAction::Stow => Self::Stow,
            ItemAction::PutInto { container } => Self::PutInto { container },
            ItemAction::Consume => Self::Consume,
        }
    }
}

impl HandAction {
    fn hash_into(self, h: &mut StateHasher) {
        let mut write = |tag: u64, values: [u64; 3]| {
            h.write_u64(tag);
            for value in values {
                h.write_u64(value);
            }
        };
        let of = |pose: LoosePose| {
            let LoosePose {
                x_cm,
                y_cm,
                yaw_deg,
            } = pose;
            [x_cm as u64, y_cm as u64, u64::from(yaw_deg)]
        };
        match self {
            Self::PickUp => write(0, [0; 3]),
            Self::PutDown { pose } => write(1, of(pose)),
            Self::Discard { pose } => write(2, of(pose)),
            Self::Stow => write(3, [0; 3]),
            Self::PutInto { container } => write(4, [u64::from(container.raw()), 0, 0]),
            Self::Consume => write(5, [0; 3]),
        }
    }
}

/// Zustand, der aus Intents entsteht. Gehört zum deterministischen Zustand
/// (geht in den Hash), weil LOD-Zuweisung und Spieler-Aktionen davon abhängen.
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SimInputs {
    pub time_scale: TimeScale,
    pub player_pose: Option<PlayerPose>,
    pub focus: Option<Vec3>,
    /// Wahl, Abbruch und Meldung des Spielers in der Reihenfolge des Eingangs.
    /// `player::act` arbeitet sie im selben Tick ab; ohne Spieler-Agenten
    /// bleiben sie liegen.
    pub pending_choices: Vec<PlayerCommand>,
    /// Tick, zu dem zuletzt ein Intent angewendet wurde.
    pub last_intent_tick: Option<SimTime>,
    /// Der Autopilot soll den Spieler steuern (Wunsch, Notiz 0058). Ob er es schon
    /// tut, steht am Agenten (`player::autopilot::Autopilot`). Gilt auch ohne Spieler.
    #[serde(default)]
    pub autopilot: bool,
}

impl SimInputs {
    /// Schreibt den Zustand in den Zustands-Hash.
    pub fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.time_scale as u64);
        match &self.player_pose {
            Some(p) => {
                h.write_u64(1);
                write_vec3(h, p.position);
                h.write_f32(p.yaw);
                h.write_f32(p.pitch);
            }
            None => h.write_u64(0),
        }
        match self.focus {
            Some(f) => {
                h.write_u64(1);
                write_vec3(h, f);
            }
            None => h.write_u64(0),
        }
        h.write_u64(self.pending_choices.len() as u64);
        for command in &self.pending_choices {
            match command {
                PlayerCommand::Choose {
                    object,
                    interaction,
                } => {
                    h.write_u64(u64::from(object.raw()));
                    h.write_str(interaction);
                }
                // Größer als jede `ObjectId`.
                PlayerCommand::Abort => h.write_u64(u64::MAX),
                PlayerCommand::Complete { quality, elapsed } => {
                    h.write_u64(u64::MAX - 1);
                    h.write_u64(u64::from(*quality));
                    h.write_u64(*elapsed);
                }
                PlayerCommand::ReportDefect { object } => {
                    h.write_u64(u64::MAX - 2);
                    h.write_u64(u64::from(object.raw()));
                }
                PlayerCommand::Automate => h.write_u64(u64::MAX - 3),
                PlayerCommand::PayArrears { amount } => {
                    h.write_u64(u64::MAX - 4);
                    h.write_u64(amount.cents() as u64);
                }
                PlayerCommand::PayBill { bill } => {
                    h.write_u64(u64::MAX - 7);
                    h.write_u64(u64::from(*bill));
                }
                PlayerCommand::DecideRepair { object, by } => {
                    h.write_u64(u64::MAX - 6);
                    h.write_u64(u64::from(object.raw()));
                    h.write_u64(match by {
                        RepairBy::Craftsman => 0,
                        RepairBy::Myself => 1,
                    });
                }
                PlayerCommand::UseItem { item, action } => {
                    h.write_u64(u64::MAX - 5);
                    h.write_u64(u64::from(item.raw()));
                    action.hash_into(h);
                }
                PlayerCommand::AdvertiseFlat { unit, on } => {
                    h.write_u64(u64::MAX - 10);
                    h.write_str(unit);
                    h.write_u64(u64::from(*on));
                }
                PlayerCommand::AnswerApplicant { applicant, accept } => {
                    h.write_u64(u64::MAX - 11);
                    h.write_u64(u64::from(*applicant));
                    h.write_u64(u64::from(*accept));
                }
            }
        }
        match self.last_intent_tick {
            Some(t) => {
                h.write_u64(1);
                h.write_u64(t.ticks());
            }
            None => h.write_u64(0),
        }
        // Nur wenn er an sein soll, damit ältere Hashes gelten.
        if self.autopilot {
            h.write_str("autopilot");
        }
    }
}

fn write_vec3(h: &mut StateHasher, v: Vec3) {
    h.write_f32(v.x);
    h.write_f32(v.y);
    h.write_f32(v.z);
}

/// Wunsch nach dem Autopilot aus `intent`, `None`, wenn er nichts daran ändert: Wer steuert,
/// schaltet ihn aus, auch mit unveränderter Pose. Umsehen als Beobachter, Tempo, Meldung und
/// Postfach nicht. Auch die Ansicht fragt hier, solange der Intent noch aussteht.
pub fn wants_autopilot(intent: &Intent) -> Option<bool> {
    match intent {
        Intent::SetAutopilot(on) => Some(*on),
        Intent::PlayerPose { .. }
        | Intent::ChooseInteraction { .. }
        | Intent::AbortInteraction
        | Intent::CompleteInteraction { .. }
        | Intent::AutomateInteraction
        | Intent::UseItem { .. } => Some(false),
        Intent::ReportDefect { .. }
        | Intent::MarkMessagesRead { .. }
        | Intent::SetFocus { .. }
        | Intent::SwitchLamp { .. }
        | Intent::SetDoor { .. }
        | Intent::PayArrears { .. }
        | Intent::DecideRepair { .. }
        | Intent::PayBill { .. }
        | Intent::AdvertiseFlat { .. }
        | Intent::AnswerApplicant { .. }
        | Intent::SetLapse(_)
        | Intent::SetTimeScale(_) => None,
    }
}

/// Erstes System jedes Ticks: wendet alle fälligen Intents an.
pub fn apply_intents(
    clock: Res<Clock>,
    mut queue: ResMut<IntentQueue>,
    mut inputs: ResMut<SimInputs>,
    mut mailbox: ResMut<Mailbox>,
    mut lapse: LapseInput,
    (mut switches, mut doors): (ResMut<SwitchRequests>, ResMut<DoorRequests>),
) {
    let due = queue.drain_until(clock.now);
    if due.is_empty() {
        return;
    }
    for intent in due {
        lapse.apply(&intent, clock.now, &mailbox);
        inputs.autopilot = wants_autopilot(&intent).unwrap_or(inputs.autopilot);
        match intent {
            Intent::PlayerPose {
                position,
                yaw,
                pitch,
            } => {
                inputs.player_pose = Some(PlayerPose {
                    position,
                    yaw,
                    pitch,
                })
            }
            Intent::SetFocus { position } => inputs.focus = Some(position),
            Intent::ChooseInteraction {
                object,
                interaction,
            } => inputs.pending_choices.push(PlayerCommand::Choose {
                object,
                interaction,
            }),
            Intent::AbortInteraction => inputs.pending_choices.push(PlayerCommand::Abort),
            Intent::CompleteInteraction { quality, elapsed } => {
                // `push_intent` hat unbrauchbare Werte schon abgelehnt.
                if let Ok(quality) = quality_permille(quality) {
                    inputs
                        .pending_choices
                        .push(PlayerCommand::Complete { quality, elapsed });
                }
            }
            Intent::SetTimeScale(scale) => inputs.time_scale = scale,
            // Nicht über `pending_choices`: Nach einer Räumung arbeitet sie niemand
            // ab. Lesen zählt deshalb auch nicht als Lebenszeichen in der Schlange.
            Intent::MarkMessagesRead { up_to } => mailbox.mark_read(up_to),
            Intent::ReportDefect { object } => {
                inputs
                    .pending_choices
                    .push(PlayerCommand::ReportDefect { object });
            }
            Intent::AutomateInteraction => inputs.pending_choices.push(PlayerCommand::Automate),
            Intent::PayArrears { amount } => {
                inputs
                    .pending_choices
                    .push(PlayerCommand::PayArrears { amount });
            }
            Intent::PayBill { bill } => {
                inputs.pending_choices.push(PlayerCommand::PayBill { bill });
            }
            Intent::DecideRepair { object, by } => {
                inputs
                    .pending_choices
                    .push(PlayerCommand::DecideRepair { object, by });
            }
            Intent::UseItem { item, action } => {
                let action = action.into();
                inputs
                    .pending_choices
                    .push(PlayerCommand::UseItem { item, action });
            }
            Intent::AdvertiseFlat { unit, on } => {
                inputs
                    .pending_choices
                    .push(PlayerCommand::AdvertiseFlat { unit, on });
            }
            Intent::AnswerApplicant { applicant, accept } => {
                inputs
                    .pending_choices
                    .push(PlayerCommand::AnswerApplicant { applicant, accept });
            }
            // Erst nach allen Posen des Ticks steht fest, was er erreicht (`player::lamp`,
            // `player::door`).
            Intent::SwitchLamp { place, on } => switches.0.push((place, on)),
            Intent::SetDoor { from, to, open } => doors.0.push((from, to, open)),
            // Oben erledigt.
            Intent::SetLapse(_) | Intent::SetAutopilot(_) => {}
        }
    }
    inputs.last_intent_tick = Some(clock.now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::registry;
    use crate::world::SimWorld;

    #[test]
    fn queue_orders_by_tick_then_arrival() {
        let mut q = IntentQueue::default();
        let now = SimTime(10);
        q.push(now, SimTime(20), Intent::SetTimeScale(TimeScale::X5))
            .unwrap();
        q.push(now, SimTime(15), Intent::SetTimeScale(TimeScale::X20))
            .unwrap();
        q.push(now, SimTime(15), Intent::SetTimeScale(TimeScale::X120))
            .unwrap();
        assert_eq!(q.next_tick(), Some(SimTime(15)));
        assert_eq!(
            q.drain_until(SimTime(15)),
            vec![
                Intent::SetTimeScale(TimeScale::X20),
                Intent::SetTimeScale(TimeScale::X120)
            ]
        );
        assert_eq!(q.next_tick(), Some(SimTime(20)));
    }

    #[test]
    fn drain_at_last_tick_takes_everything() {
        let mut q = IntentQueue::default();
        let last = SimTime(u64::MAX);
        q.push(SimTime(0), last, Intent::SetTimeScale(TimeScale::X5))
            .unwrap();
        assert_eq!(
            q.drain_until(last),
            vec![Intent::SetTimeScale(TimeScale::X5)]
        );
        assert!(q.is_empty());
    }

    #[test]
    fn past_tick_is_rejected() {
        let mut q = IntentQueue::default();
        let err = q
            .push(SimTime(10), SimTime(9), Intent::SetTimeScale(TimeScale::X5))
            .unwrap_err();
        assert_eq!(
            err,
            IntentError::TickInPast {
                tick: SimTime(9),
                now: SimTime(10)
            }
        );
        assert!(q.is_empty());
    }

    fn pose(position: Vec3, yaw: f32, pitch: f32) -> Intent {
        Intent::PlayerPose {
            position,
            yaw,
            pitch,
        }
    }

    /// Wahl, Abbruch und Meldung stehen mit ihrer Reihenfolge im Hash.
    #[test]
    fn eingaben_und_reihenfolge_im_hash() {
        let choose = PlayerCommand::Choose {
            object: ObjectId(1),
            interaction: "sit".into(),
        };
        let hash = |pending_choices: Vec<PlayerCommand>| {
            let mut h = StateHasher::default();
            let inputs = SimInputs {
                pending_choices,
                ..SimInputs::default()
            };
            inputs.hash_into(&mut h);
            h.finish()
        };
        let abort = PlayerCommand::Abort;
        let report = |id| PlayerCommand::ReportDefect {
            object: ObjectId(id),
        };
        let using = |action| PlayerCommand::UseItem {
            item: ItemId(1),
            action,
        };
        let pose = LoosePose::snapped(1.0, -2.0, 90.0);
        let hashes = [
            hash(vec![]),
            hash(vec![choose.clone()]),
            hash(vec![abort.clone()]),
            hash(vec![abort.clone(), choose.clone()]),
            hash(vec![choose, abort]),
            hash(vec![report(1)]),
            hash(vec![report(2)]),
            hash(vec![PlayerCommand::Automate]),
            hash(vec![using(HandAction::PickUp)]),
            hash(vec![using(HandAction::Stow)]),
            hash(vec![using(HandAction::PutDown { pose })]),
            hash(vec![using(HandAction::Discard { pose })]),
        ];
        let distinct: std::collections::BTreeSet<u64> = hashes.into_iter().collect();
        assert_eq!(distinct.len(), hashes.len());
    }

    /// Jede Zeile der Tabelle „Wunsch aus den Intents“ (Notiz 0058), bei beiden
    /// Ausgangswerten und mit dem Einschalten davor und danach im selben Tick.
    #[test]
    fn wunsch_aus_den_intents() {
        let object = ObjectId(1);
        let interaction = "sit".to_owned();
        let steers = [
            pose(Vec3::ZERO, 0.0, 0.0),
            Intent::ChooseInteraction {
                object,
                interaction,
            },
            Intent::AbortInteraction,
            Intent::CompleteInteraction {
                quality: 1.0,
                elapsed: 1,
            },
            Intent::AutomateInteraction,
            Intent::UseItem {
                item: ItemId(1),
                action: ItemAction::PickUp,
            },
            Intent::SetAutopilot(false),
        ];
        let neutral = [
            Intent::ReportDefect { object },
            Intent::MarkMessagesRead { up_to: 1 },
            Intent::SetFocus {
                position: Vec3::ZERO,
            },
            Intent::SetTimeScale(TimeScale::X5),
        ];
        let reg = registry();
        let send = |sim: &mut SimWorld, intent: &Intent| {
            sim.push_intent(sim.now(), intent.clone()).unwrap();
        };
        let wish = |intents: &[&Intent]| {
            let mut sim = SimWorld::new(1, &reg);
            for &intent in intents {
                send(&mut sim, intent);
            }
            sim.step();
            sim.inputs().autopilot
        };
        let on = Intent::SetAutopilot(true);
        assert!(wish(&[&on]));
        for intent in &steers {
            assert!(!wish(&[intent]), "{intent:?}");
            assert!(!wish(&[&on, intent]), "{intent:?}");
            assert!(wish(&[intent, &on]), "{intent:?}");
            // Auch über einen Tick hinweg.
            let mut sim = SimWorld::new(1, &reg);
            send(&mut sim, &on);
            sim.step();
            send(&mut sim, intent);
            sim.step();
            assert!(!sim.inputs().autopilot, "{intent:?}");
        }
        for intent in &neutral {
            assert!(!wish(&[intent]), "{intent:?}");
            assert!(wish(&[&on, intent]), "{intent:?}");
            assert!(wish(&[intent, &on]), "{intent:?}");
        }
    }

    /// Der Wunsch steht im Hash, aber nur, wenn er an ist.
    #[test]
    fn wunsch_im_hash() {
        let hash = |autopilot| {
            let mut h = StateHasher::default();
            let inputs = SimInputs {
                autopilot,
                ..SimInputs::default()
            };
            inputs.hash_into(&mut h);
            h.finish()
        };
        assert_ne!(hash(true), hash(false));
    }

    /// Unbrauchbare Werte kommen nicht bis in den Zustand, alle anderen nur
    /// gerundet.
    #[test]
    fn intent_werte() {
        let mut sim = SimWorld::new(1, &registry());
        sim.run_until(SimTime(10), true);
        let before = sim.state_hash();
        let at = |x| Vec3::new(x, 0.0, 0.0);
        for (intent, error) in [
            (
                Intent::SetFocus {
                    position: at(f32::NAN),
                },
                IntentValueError::NotFinite,
            ),
            (
                Intent::SetFocus {
                    position: at(9_000.0),
                },
                IntentValueError::OutOfRange,
            ),
            (
                pose(Vec3::ZERO, f32::INFINITY, 0.0),
                IntentValueError::NotFinite,
            ),
            (pose(Vec3::ZERO, 0.0, f32::NAN), IntentValueError::NotFinite),
        ] {
            assert_eq!(
                sim.push_intent(SimTime(10), intent),
                Err(IntentError::Value(error))
            );
        }
        assert!(sim.world().resource::<IntentQueue>().is_empty());
        assert_eq!(*sim.inputs(), SimInputs::default());
        assert_eq!(sim.state_hash(), before);

        // Roh und schon gerundet ergeben denselben Zustand. Der Hash sieht
        // die Bits, also auch ein −0,0.
        let run = |intent: Intent| {
            let mut sim = SimWorld::new(1, &registry());
            sim.push_intent(SimTime(3), intent).unwrap();
            sim.run_until(SimTime(10), true);
            sim.state_hash()
        };
        assert_eq!(
            run(pose(Vec3::new(10.000_4, 1.65, -0.000_2), 270.0, -0.001)),
            run(pose(Vec3::new(10.0, 1.65, 0.0), -90.0, 0.0))
        );
        let focus = |position| run(Intent::SetFocus { position });
        assert_eq!(
            focus(Vec3::new(10.000_4, 0.0, -0.000_2)),
            focus(Vec3::new(10.0, 0.0, 0.0))
        );
    }
}
