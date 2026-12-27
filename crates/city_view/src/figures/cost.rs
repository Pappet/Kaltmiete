//! Was die Figuren je Bild kosten, für die Tabelle von `--messen`.

use std::time::{Duration, Instant};

use bevy::{
    app::AnimationSystems, ecs::system::SystemParam, mesh::skinning::SkinnedMesh, prelude::*,
};

use super::FigureSet;
use super::show::FigurePart;

/// Dreiecke eines Teils der Figur, in der gezeigten Stufe. Das Mesh selbst liegt nur noch
/// bei der Grafikkarte.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Triangles(pub u32);

/// Rechenzeit, um Lage und Haltung aller Figuren in diesem Bild zu bestimmen. Was Bevy
/// danach mit den Knochen tut, fehlt darin: die Lagen weitergeben, die Begrenzungen
/// nachführen und beides an die Grafikkarte übergeben. Die Zahl steht also nicht für alles,
/// was Figuren kosten.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct PoseSpent {
    /// Eigene Rechnung: Plätze und Clips in [`super::motion`], Pose und Lage in
    /// [`super::show`].
    pub own: Duration,
    /// Bevys Animation. Nur während einer Messung ([`time_animation`]).
    bevy: Duration,
    /// Beginn von Bevys Animation in diesem Bild.
    started: Option<Instant>,
}

/// Setzt in `PostUpdate` die Clips, vor Bevys Animation. Zählt zu [`PoseSpent::own`].
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PoseSystems;

/// Misst Bevys Animation mit, sobald es einen [`AnimationPlayer`] gibt. Zwischen den beiden
/// Marken können andere Systeme laufen und sie aufhalten: Dieser Anteil ist eher zu hoch
/// als zu niedrig. Ohne etwas zu bewegen, wäre er nur dieses Warten.
pub fn time_animation(app: &mut App) {
    let start = |mut spent: ResMut<PoseSpent>, players: Query<(), With<AnimationPlayer>>| {
        spent.started = (!players.is_empty()).then(Instant::now);
    };
    let stop = |mut spent: ResMut<PoseSpent>| {
        spent.bevy = spent.started.take().map_or(Duration::ZERO, |t| t.elapsed());
    };
    app.add_systems(
        PostUpdate,
        (
            start.after(PoseSystems).before(AnimationSystems),
            stop.after(AnimationSystems)
                .before(TransformSystems::Propagate),
        )
            .run_if(resource_exists::<PoseSpent>),
    );
}

/// Alle Figuren in einem Bild.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FigureLoad {
    /// Im Sichtkegel der Kamera, auch hinter Wänden.
    pub drawn: u32,
    /// Deren Clips Bevy in diesem Bild ausgewertet hat. Feste Posen zählen nur einmal.
    pub animated: u32,
    /// Dreiecke der gezeichneten, jede in der Stufe, die sie gerade zeigt.
    pub triangles: u32,
    /// Dreiecke der Schattenformen, die in der Schattenkarte liegen, einfach gezählt.
    pub shadow_triangles: u32,
    pub pose: Duration,
}

/// Zählt die Figuren, nachdem Bevy über die Sichtbarkeit entschieden hat.
#[derive(SystemParam)]
pub struct FigureCost<'w, 's> {
    set: Option<Res<'w, FigureSet>>,
    spent: Option<Res<'w, PoseSpent>>,
    parts: Query<
        'w,
        's,
        (
            &'static FigurePart,
            &'static Triangles,
            &'static ViewVisibility,
            &'static SkinnedMesh,
        ),
    >,
    bones: Query<'w, 's, Ref<'static, Transform>>,
}

impl FigureCost<'_, '_> {
    /// Outfits, die es gibt, und wie viele es sein sollen; `None`, wenn alle Kapseln sind.
    pub fn count(&self) -> Option<(u32, u32)> {
        self.set.as_ref().map(|set| set.count())
    }

    /// `None`, wenn alle Kapseln sind.
    pub fn load(&self) -> Option<FigureLoad> {
        self.set.as_ref()?;
        let spent = self.spent.as_deref().copied().unwrap_or_default();
        let mut load = FigureLoad {
            pose: spent.own + spent.bevy,
            ..default()
        };
        // Das Anlegen einer Figur bewegt noch keinen Knochen.
        let moved = |bone: &Entity| {
            let bone = self.bones.get(*bone);
            bone.is_ok_and(|b| b.is_changed() && b.last_changed() != b.added())
        };
        for (part, triangles, visible, skin) in &self.parts {
            let triangles = if visible.get() { triangles.0 } else { 0 };
            match part {
                FigurePart::Body => {
                    load.drawn += u32::from(visible.get());
                    load.triangles += triangles;
                    load.animated += u32::from(skin.joints.iter().any(moved));
                }
                FigurePart::Shadow => load.shadow_triangles += triangles,
            }
        }
        Some(load)
    }
}

#[cfg(test)]
pub(crate) mod tests;
