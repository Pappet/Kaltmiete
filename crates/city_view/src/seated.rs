//! Der Spieler sitzt (Notiz 0108): Solange er am Tisch isst oder trinkt, was er am Tresen bekommen
//! hat, sieht er vom Stuhl aus.
//!
//! Nur die Kamera wandert auf den Stuhl und danach zurück. Der Läufer steht weiter, wo er sich
//! gesetzt hat, und die Pose für die Simulation bleibt die seine: Für sie ändert sich nichts.
//!
//! Das Plugin gehört nur in Läufe mit Spieler.

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use city_content::{Registry, SERVING_TAG};
use city_core::ObjectId;
use city_core::rules::Effect;
use city_graybox::Furnishing;
use city_sim::object_id;
use city_sim::player::{PlayerPhase, PlayerTask};

use crate::act::Doing;
use crate::bridge::{Clockwork, Content};
use crate::camera::FlyCam;
use crate::furniture::Furniture;
use crate::models::{origin, turn};
use crate::player::{self, Player, first_person};

/// Augenhöhe im Sitzen über dem Boden (Meter), bei einer Sitzfläche von 0,47.
const SEATED_EYE: f32 = 1.22;
/// So weit liegen die Augen vor der Mitte des Stuhls (Meter).
const AHEAD: f32 = 0.08;
/// Blick auf den Tisch beim Hinsetzen (Grad).
const TO_TABLE: f32 = -18.0;
/// Hinsetzen und Aufstehen (Echtsekunden).
const SECONDS: f32 = 0.5;

/// Wo er sitzt.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Chair {
    object: ObjectId,
    eye: Vec3,
    /// Blickrichtung zum Tisch wie [`Player::yaw`].
    yaw: f32,
}

/// Auf dem Stuhl, auf dem Weg dorthin oder zurück.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Seated {
    /// Der letzte Stuhl, auch noch beim Aufstehen.
    chair: Option<Chair>,
    /// Anteil des Wegs, 1: Er sitzt.
    part: f32,
}

pub struct SeatedPlugin;

impl Plugin for SeatedPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Seated>().add_systems(
            RunFixedMainLoop,
            sit.run_if(first_person)
                .after(player::camera)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
    }
}

/// Der Stuhl zu dem, was er tut, wenn er dabei am Tisch sitzt.
fn chair_of(
    task: &PlayerTask,
    registry: &Registry,
    furn: &Furnishing,
    district: &str,
) -> Option<Chair> {
    let interaction = registry.interactions.get(&task.interaction)?;
    let at_table = |e: &Effect| matches!(e, Effect::ConsumeTag(tag) if tag == SERVING_TAG);
    if !matches!(task.phase, PlayerPhase::Running { .. })
        || !interaction.effects.iter().any(at_table)
    {
        return None;
    }
    let mut all = furn.placements.iter();
    let chair = all.find(|p| object_id(district, &p.object) == task.object)?;
    let ahead = turn(chair.pose.rot, Vec3::Z);
    Some(Chair {
        object: task.object,
        eye: origin(chair) + ahead * AHEAD + Vec3::Y * SEATED_EYE,
        yaw: (-ahead.x).atan2(-ahead.z).to_degrees(),
    })
}

/// Setzt die Kamera auf den Stuhl. Beim Hinsetzen sieht er einmal zum Tisch, danach frei umher.
/// In Aufnahmen gibt es den Weg nicht, und der Blick ist der des Bilds.
fn sit(
    time: Res<Time<Real>>,
    (doing, clock, content): (Res<Doing>, Res<Clockwork>, Res<Content>),
    furn: Option<Res<Furniture>>,
    mut seated: ResMut<Seated>,
    mut player: ResMut<Player>,
    mut cam: Single<&mut Transform, With<FlyCam>>,
) {
    let chair = doing
        .task
        .as_ref()
        .zip(furn)
        .and_then(|(task, furn)| chair_of(task, &content.registry, &furn.0, &content.district));
    let step = if clock.held {
        1.0
    } else {
        time.delta_secs() / SECONDS
    };
    let mut now = *seated;
    if let Some(chair) = chair {
        if now.chair.map(|c| c.object) != Some(chair.object) || now.part == 0.0 {
            now.part = 0.0;
            if !clock.held {
                (player.yaw, player.pitch) = (chair.yaw, TO_TABLE);
            }
        }
        now.chair = Some(chair);
        now.part = (now.part + step).min(1.0);
    } else {
        now.part = (now.part - step).max(0.0);
        if now.part == 0.0 {
            now.chair = None;
        }
    }
    seated.set_if_neq(now);
    if let Some(chair) = now.chair {
        let eased = now.part * now.part * (3.0 - 2.0 * now.part);
        cam.translation = cam.translation.lerp(chair.eye, eased);
    }
}

#[cfg(test)]
mod tests;
