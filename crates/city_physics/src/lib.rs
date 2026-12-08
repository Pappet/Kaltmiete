//! Einziger Ort, an dem Avian 3D eingebunden wird. Fällt Avian aus oder
//! hinkt einem Bevy-Upgrade hinterher, wird nur diese Crate ersetzt
//! (Rückfallebene: Rapier 3D).
//!
//! Der kinematische First-Person-Controller entsteht im Spike „First-Person“
//! in Phase 0.

use bevy::prelude::*;

/// Bindet die Physik ein. Das Frontend kennt nur dieses Plugin.
pub struct CityPhysicsPlugin;

impl Plugin for CityPhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(avian3d::prelude::PhysicsPlugins::default());
    }
}

/// Re-Exporte, die das Frontend für Kollider braucht – ohne direkt von Avian abzuhängen.
pub mod prelude {
    pub use super::CityPhysicsPlugin;
    pub use avian3d::prelude::{Collider, RigidBody};
}
