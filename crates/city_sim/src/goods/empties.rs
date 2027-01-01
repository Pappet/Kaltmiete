//! Ereignisse rund um Leergut (Issue #79) für den Report: Wo entsteht es, wo
//! bleibt es, wer bekommt Pfand zurück.

use bevy_ecs::prelude::Resource;
use city_core::{AgentId, Money, PlaceId, SimTime};
use std::collections::VecDeque;

use crate::economy::AccountId;

/// Höchstzahl gepufferter [`EmptiesEvent`]s; ältere fallen heraus.
pub const EMPTIES_EVENT_CAPACITY: usize = 4096;

/// Wer das Getränk (oder den Kasten) gekauft hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buyer {
    Resident,
    WalkIn,
}

/// Wo neues Leergut zuerst bleibt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EmptiesFate {
    /// Im Mülleimer.
    Bin,
    /// Neben den Mülleimer gestellt.
    Beside,
    /// Liegen gelassen.
    Left,
    /// Behalten, zum Zurückgeben.
    Kept,
}

impl EmptiesFate {
    /// Alternativen der Regel `EMPTIES_CHOICE` in ihrer Reihenfolge.
    pub(crate) fn of_choice(index: u16) -> Option<Self> {
        let all = [Self::Bin, Self::Beside, Self::Left, Self::Kept];
        all.get(usize::from(index)).copied()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmptiesEventKind {
    /// Ein Stück Leergut mit Pfand ist neu in `place`: Rest eines Getränks oder
    /// ein stehen gelassener Kasten.
    New {
        good: String,
        place: PlaceId,
        buyer: Buyer,
    },
    /// Was mit neuem Leergut geschah.
    Fate(EmptiesFate),
    /// Ein Automat hat `agent` Pfand an die Kasse `household` ausgezahlt.
    /// `amount` ist gebucht, `value` der Pfandwert der Posten, die im Automaten
    /// ankamen.
    PaidOut {
        agent: AgentId,
        household: AccountId,
        amount: Money,
        value: Money,
        /// Angenommene Stücke.
        units: u32,
    },
    /// `agent` hat aufgehört, den ganzen Außenbereich `place` abzusuchen, auch
    /// durch Abbruch, und dabei `units` Stück genommen, auch keins.
    Collected {
        agent: AgentId,
        place: PlaceId,
        units: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptiesEvent {
    pub at: SimTime,
    pub kind: EmptiesEventKind,
}

/// Ringpuffer der Leergut-Ereignisse. Wie `TaskEvents` weder im Hash noch im
/// Speicherstand; Abnehmer leeren ihn mit `SimWorld::drain_empties_events`.
#[derive(Resource, Debug, Default)]
pub struct EmptiesEvents(VecDeque<EmptiesEvent>);

impl EmptiesEvents {
    pub(crate) fn push(&mut self, at: SimTime, kind: EmptiesEventKind) {
        if self.0.len() == EMPTIES_EVENT_CAPACITY {
            self.0.pop_front();
        }
        self.0.push_back(EmptiesEvent { at, kind });
    }

    pub fn drain(&mut self) -> Vec<EmptiesEvent> {
        self.0.drain(..).collect()
    }
}
