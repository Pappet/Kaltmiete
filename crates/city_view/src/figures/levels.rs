//! Entfernungsstufen der Figuren: Wer weiter weg ist, hat weniger Dreiecke.
//!
//! | Stufe | Entfernung zur Kamera |
//! | --- | --- |
//! | voll | bis 8 m |
//! | mittel, rund 2.000 Dreiecke | bis 25 m |
//! | grob, rund 600 Dreiecke | darüber |
//!
//! Zurück zur feineren geht es erst 10 % näher ([`BACK`]), sonst flackerte eine Figur an der
//! Grenze. Aufnahmen kennen kein Bild davor, dort zählt allein die Entfernung.
//!
//! Getauscht wird nur das Mesh ([`choose`]). Skelett, Pose, Material und Lichtspalte
//! bleiben, ebenso die Schattenform. Alle Meshes entstehen beim Start, und Bevy lädt sie im
//! ersten Bild auf die Grafikkarte: Beim Wechsel ist jedes schon da.

use std::time::Instant;

use bevy::prelude::*;

use super::cost::{PoseSpent, Triangles};
use super::read::STAGES;
use super::show::FigureRoot;
use crate::agents::CAPSULE_HEIGHT;
use crate::bridge::Clockwork;

/// Bis hierher reichen die volle und die mittlere Stufe (Meter).
const REACH: [f32; 2] = [8.0, 25.0];
/// Bei diesem Teil der Grenze gilt wieder die feinere.
const BACK: f32 = 0.9;

/// Stufe einer Figur, in der Reihenfolge von [`STAGES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Full,
    Middle,
    Coarse,
}

/// Stufe in `distance` Metern Entfernung. `last` ist die aus dem Bild davor; `None`, wenn
/// allein die Entfernung zählt.
fn level(last: Option<Level>, distance: f32) -> Level {
    let beyond = |reach: f32, coarser: Level| {
        let already = last.is_some_and(|last| last >= coarser);
        distance > if already { reach * BACK } else { reach }
    };
    if beyond(REACH[1], Level::Coarse) {
        Level::Coarse
    } else if beyond(REACH[0], Level::Middle) {
        Level::Middle
    } else {
        Level::Full
    }
}

/// Ein Mesh, und wie viele Dreiecke es hat.
pub type Part = (Handle<Mesh>, Triangles);

/// Die Meshes einer Figur, an der Entity, die man sieht.
#[derive(Component, Clone, Debug)]
pub struct Levels {
    /// Zu [`Level`]. Fehlt eine Stufe, steht dort noch einmal die nächstfeinere.
    parts: [Part; STAGES.len()],
    /// `None`, solange sie noch nicht im Bild war.
    shown: Option<Level>,
}

impl Levels {
    pub fn new(parts: [Part; STAGES.len()]) -> Self {
        Self { parts, shown: None }
    }

    /// Was an die Figur gehört. Ihre Stufe bekommt sie noch vor dem ersten Bild.
    pub fn bundle(&self) -> impl Bundle {
        let (mesh, triangles) = self.parts[0].clone();
        (Mesh3d(mesh), triangles, self.clone())
    }
}

/// Gibt jeder Figur das Mesh zu ihrer Entfernung, auch verborgenen: Wer wieder erscheint,
/// hat gleich das richtige. Läuft, wenn die Kamera steht.
pub fn choose(
    clock: Res<Clockwork>,
    cams: Query<&Transform, With<Camera3d>>,
    roots: Query<&Transform, With<FigureRoot>>,
    mut bodies: Query<(&ChildOf, &mut Levels, &mut Mesh3d, &mut Triangles)>,
    mut spent: ResMut<PoseSpent>,
) {
    let start = Instant::now();
    for (above, mut levels, mut mesh, mut triangles) in &mut bodies {
        let Ok(at) = roots.get(above.parent()) else {
            continue;
        };
        // Halbe Körperhöhe über dem Fußpunkt, auch im Sitzen. Im Liegen ist er auf der
        // Liegefläche.
        let middle = at.translation + Vec3::Y * (CAPSULE_HEIGHT / 2.0);
        let distances = cams.iter().map(|cam| cam.translation.distance(middle));
        let Some(distance) = distances.min_by(f32::total_cmp) else {
            continue;
        };
        let next = level(levels.shown.filter(|_| !clock.held), distance);
        if levels.shown == Some(next) {
            continue;
        }
        levels.shown = Some(next);
        let (handle, count) = levels.parts[next as usize].clone();
        // Fehlt die Stufe, bleibt es dasselbe Mesh, und Bevy hat nichts zu tun.
        mesh.set_if_neq(Mesh3d(handle));
        triangles.set_if_neq(count);
    }
    spent.own += start.elapsed();
}

#[cfg(test)]
pub(crate) mod tests;
