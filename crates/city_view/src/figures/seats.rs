//! Wo eine Figur steht, sitzt oder liegt, wenn der Slot allein es nicht sagt.
//!
//! Die Simulation behält ihre Slots; der Slot des Sofas liegt im Polster, der der Toilette
//! weit vor dem Becken. Die Tabelle [`SEATS`] sagt je Objekttyp und Slot, wohin die Figur
//! gehört, gegenüber der Mitte des Möbels. Es blickt jeder wie sein Slot.
//!
//! Wer an einem Platz zum Sitzen oder Liegen etwas anderes tut, etwa das Bett repariert,
//! steht davor ([`acts::beside`]). In LOD 0 führt der Weg des Körpers trotzdem bis zum Slot,
//! am Bett also hinein. Die Figur bleibt dann vor dem Möbel, sobald der Körper das letzte
//! Stück beginnt, und geht von dort weiter, wenn er wieder heraus ist
//! ([`city_scene::SlotStep`]).
//!
//! Auch der Slot des Sofas liegt hinter dem Fußpunkt. Wer kommt oder geht, bleibt so lange
//! am Fußpunkt, wie der Körper weiter hinten ist, und läuft deshalb nicht ins Polster.
//!
//! Die Werte sind an den Modellen gemessen; `tests::masse_der_modelle` prüft sie an den
//! GLBs, wenn sie gebaut sind. Die oberste Fläche am Slot-Punkt
//! ([`crate::models::ModelSet::surface`]) taugt nicht: Beim Sofa ist das die Fuge zwischen
//! den Kissen, vor der Toilette liegt dort nichts.

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_content::SlotPose;
use city_core::PlaceId;
use city_graybox::coords::{meters_to_mm, mm_to_meters};
use city_graybox::{Furnishing, Placement, SlotPlacement};
use city_scene::{AgentVisual, Posture, SlotStep, VisualState};

use super::acts::{self, Site};
use crate::glide::HOLD_TICKS;
use crate::models::{origin, turn};

/// So weit steht der Fußpunkt beim Sitzen vor der Hüfte (Meter), bei der Beinlänge der
/// Clip-Bibliothek. Aus dem Spike: 0,25 m vor der Mitte des Stuhls, mal Beinfaktor.
const HIPS_TO_FOOT: f32 = 0.25;

/// Haltung einer Figur an ihrem Platz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    Stand,
    Sit,
    Lie,
}

/// Platz an einem Möbel. Längen in Metern.
#[derive(Debug, PartialEq)]
struct Seat {
    object: &'static str,
    slot: &'static str,
    /// Nur für diese Tätigkeit: Wer das Bett repariert, nutzt denselben Slot und liegt
    /// nicht.
    tag: &'static str,
    stance: Stance,
    /// Punkt vor der Mitte des Möbels: beim Sitzen die Hüfte, sonst der Ursprung der Figur.
    /// Ohne gilt der Slot.
    ahead: Option<f32>,
    /// Höhe des Ursprungs der Figur über dem Boden, mit Modell und als Kasten.
    height: [f32; 2],
}

/// Alle Plätze. `tests::jeder_platz_steht_in_der_tabelle` hält sie mit dem Content zusammen.
const SEATS: [Seat; 8] = [
    // Die Sitzfläche reicht bis 0,40 vor die Mitte und liegt 0,445 hoch.
    Seat {
        object: "sofa",
        slot: "sit",
        tag: "sit_relax",
        stance: Stance::Sit,
        ahead: Some(0.20),
        height: [0.0, 0.0],
    },
    // Kneipe (Notiz 0107): Die Sitzfläche reicht bis 0,22 vor die Mitte und liegt 0,471 hoch. Der
    // Slot liegt hinter der Lehne, weil vorn der Tisch steht.
    Seat {
        object: "pub_chair",
        slot: "guest",
        tag: "sit_relax",
        stance: Stance::Sit,
        ahead: Some(0.02),
        height: [0.0, 0.0],
    },
    // Das Becken reicht bis 0,30 vor die Mitte, die Brille liegt 0,436 hoch.
    Seat {
        object: "toilet",
        slot: "use",
        tag: "toilet_sit",
        stance: Stance::Sit,
        ahead: Some(0.13),
        height: [0.0, 0.0],
    },
    // Wie im Spike. Die Decke liegt 0,51 hoch, das Kissen 0,58. Der Kasten ist so hoch wie
    // das Kopfteil.
    Seat {
        object: "bed",
        slot: "sleep",
        tag: "sleep_lie",
        stance: Stance::Lie,
        ahead: Some(0.15),
        height: [0.58, 0.92],
    },
    // Die Wolldecke liegt 0,46 hoch, das Kissen 0,52 und 3 cm weiter hinten als am Bett.
    Seat {
        object: "bed_metal",
        slot: "sleep",
        tag: "sleep_lie",
        stance: Stance::Lie,
        ahead: Some(0.12),
        height: [0.52, 0.80],
    },
    // Auf dem Boden der Wanne.
    Seat {
        object: "shower",
        slot: "use",
        tag: "shower_stand",
        stance: Stance::Stand,
        ahead: None,
        height: [0.07, 0.0],
    },
    // Der Slot liegt 1,8 m vor dem Fernseher frei im Raum, dort gibt es keinen Sitz.
    // Vorläufig, Frage an Peter: stehend fernsehen, bis das Sofa gegenüber steht.
    Seat {
        object: "tv",
        slot: "watch",
        tag: "sit_watch",
        stance: Stance::Stand,
        ahead: None,
        height: [0.0, 0.0],
    },
    Seat {
        object: "crt_tv",
        slot: "watch",
        tag: "sit_watch",
        stance: Stance::Stand,
        ahead: None,
        height: [0.0, 0.0],
    },
];

/// Kein Platz am Möbel, sondern davor auf dem Boden.
static BESIDE: Seat = Seat {
    object: "",
    slot: "",
    tag: "",
    stance: Stance::Stand,
    ahead: None,
    height: [0.0, 0.0],
};

/// Ein Platz in der Welt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    seat: &'static Seat,
    /// [`Seat::ahead`] am Boden.
    base: Vec3,
    /// Nach vorn, waagerecht.
    forward: Vec3,
    /// Blick des Slots in Grad wie `AgentVisual::yaw`.
    yaw: f32,
    height: f32,
}

impl Spot {
    pub fn stance(&self) -> Stance {
        self.seat.stance
    }

    /// Ursprung der Figur am Boden. `leg_factor` ist ihre Beinlänge gegenüber der
    /// Clip-Bibliothek ([`super::read::Measures`]).
    pub fn foot(&self, leg_factor: f32) -> Vec3 {
        match self.seat.stance {
            Stance::Sit => self.base + self.forward * (HIPS_TO_FOOT * leg_factor),
            Stance::Stand | Stance::Lie => self.base,
        }
    }

    fn is_beside(&self) -> bool {
        *self.seat == BESIDE
    }

    /// Bleibt die Figur hier, während der Körper `v` auf dem festen Stück zwischen Slot und
    /// Netz geht?
    fn keeps(&self, v: &AgentVisual, leg_factor: f32) -> bool {
        let body = Vec3::new(v.position.x, v.position.y, v.position.z);
        let behind = (body - self.foot(leg_factor)).dot(self.forward) < 0.0;
        self.is_beside() || (self.stance() == Stance::Sit && behind)
    }

    /// Um so viel höher als der Boden steht die Figur, sobald sie die Haltung einnimmt.
    pub fn height(&self) -> f32 {
        self.height
    }
}

/// Wo ein Bewohner in diesem Bild ist, zugleich die Erinnerung für das nächste.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// Fußpunkt aus der Szene (mm).
    at: [i32; 3],
    place: PlaceId,
    posture: Posture,
    /// Seit wann er keinen Task hat (Ticks).
    idle_since: Option<f64>,
    pub spot: Option<Spot>,
}

impl Seen {
    /// Rückt den Bewohner in der Szene an seinen Platz. Die Höhe des Bodens bleibt, auf den
    /// Platz hebt ihn erst die Pose ([`super::pose::Pose::lift`]).
    pub fn apply(&self, v: &mut AgentVisual, leg_factor: f32) {
        if let Some(spot) = &self.spot {
            let foot = spot.foot(leg_factor);
            (v.position.x, v.position.z) = (foot.x, foot.z);
            // Der Körper geht noch durch das Möbel, die Figur nicht.
            v.walked = None;
            (v.yaw, v.posture) = (spot.yaw, self.posture);
        }
    }
}

/// Alle Plätze eines Viertels nach dem Weltpunkt ihres Slots (mm).
#[derive(Clone, Debug, Default)]
pub struct Spots {
    seats: BTreeMap<[i32; 3], Spot>,
    /// Vor dem Möbel, zu jedem Slot zum Sitzen oder Liegen.
    beside: BTreeMap<[i32; 3], (SlotPose, Spot)>,
}

/// Schlüssel in [`Spots`] zu einem Punkt der Szene.
fn key(at: city_core::Vec3) -> [i32; 3] {
    [at.x, at.y, at.z].map(|m| meters_to_mm(f64::from(m)))
}

impl Spots {
    /// `modelled` sagt, ob ein Möbel als Modell erscheint oder als Kasten
    /// ([`crate::models::ModelSet::has`]).
    pub fn new(furnishing: &Furnishing, modelled: impl Fn(&Placement) -> bool) -> Self {
        let slots = furnishing.placements.iter();
        let slots = slots.flat_map(|p| p.slots.iter().map(move |s| (p, s)));
        let beside = |(p, s): (&Placement, &SlotPlacement)| {
            if !matches!(s.pose, SlotPose::Sit | SlotPose::Lie) {
                return None;
            }
            let (base, yaw) = acts::beside(p, s)?;
            let spot = Spot {
                seat: &BESIDE,
                base,
                forward: Quat::from_rotation_y(yaw.to_radians()) * Vec3::NEG_Z,
                yaw,
                height: 0.0,
            };
            Some((s.point_mm, (s.pose, spot)))
        };
        let seat = |(p, s): (&Placement, &SlotPlacement)| {
            let of = |seat: &&Seat| seat.object == p.object_type && seat.slot == s.slot;
            let seat = SEATS.iter().find(of)?;
            let forward = turn(p.pose.rot, Vec3::Z);
            let base = match seat.ahead {
                Some(ahead) => origin(p) + forward * ahead,
                None => s.point_mm.map(mm_to_meters).into(),
            };
            let height = seat.height[usize::from(!modelled(p))];
            let spot = Spot {
                seat,
                base,
                forward,
                yaw: s.yaw_cdeg as f32 / 100.0,
                height,
            };
            Some((s.point_mm, spot))
        };
        Self {
            seats: slots.clone().filter_map(seat).collect(),
            beside: slots.filter_map(beside).collect(),
        }
    }

    /// Platz am Slot `at` für eine Tätigkeit.
    fn at(&self, at: [i32; 3], tag: &str) -> Option<Spot> {
        match self.beside.get(&at) {
            Some((pose, spot)) if acts::site(tag, *pose) == Site::Access => Some(*spot),
            _ => self.seats.get(&at).filter(|s| s.seat.tag == tag).copied(),
        }
    }

    /// Platz eines Bewohners in der Szene zur Zeit `t` (Ticks), bevor [`crate::glide`] sie
    /// glättet. `last` ist der aus dem letzten Bild, in Aufnahmen `None`. An allen anderen
    /// Slots gibt es keinen, unterwegs nur vor einem Möbel, durch das der Körper geht
    /// ([`Spot::keeps`], `leg_factor` wie bei [`Spot::foot`]). Ohne `last` ist nicht klar, was
    /// jemand dort getan hat, der weggeht: In Aufnahmen kommt er dann aus dem Möbel.
    pub fn follow(&self, last: Option<&Seen>, v: &AgentVisual, leg_factor: f32, t: f64) -> Seen {
        let idle = v.state == VisualState::Idle;
        let idle_since = idle.then(|| last.and_then(|l| l.idle_since).unwrap_or(t));
        // Zwischen zwei Aufgaben fehlt der Task einen Tick lang, und in LOD 2 springt die
        // Szene dafür zum Standpunkt. So lange bleibt er, wie er war.
        if let Some(last) = last
            && idle_since.is_some_and(|since| t < since + HOLD_TICKS)
            && last.place == v.place
        {
            return Seen {
                idle_since,
                ..*last
            };
        }
        let at = key(v.position);
        let kept = last.and_then(|l| l.spot);
        let keeps = |spot: &Spot| spot.keeps(v, leg_factor);
        let spot = match (&v.slot_step, &v.action) {
            (Some(SlotStep::Arriving { slot, tag }), _) => self.at(key(*slot), tag).filter(keeps),
            (Some(SlotStep::Leaving), _) => kept.filter(keeps),
            (None, _) if v.walked.is_some() => None,
            (None, Some(action)) => self.at(at, &action.tag),
            // In LOD 0 bleibt er danach am Slot. Wer das Bett repariert hat, liegt dann
            // trotzdem nicht darin.
            (None, None) if last.is_some_and(|l| l.at == at) => kept,
            (None, None) => {
                let here = self.seats.get(&at).copied();
                here.filter(|_| v.posture != Posture::Standing)
            }
        };
        Seen {
            at,
            place: v.place,
            posture: match spot.map(|s| s.stance()) {
                Some(Stance::Stand) => Posture::Standing,
                _ => v.posture,
            },
            idle_since,
            spot,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
