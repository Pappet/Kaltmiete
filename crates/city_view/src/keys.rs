//! Tasten der Ansicht und wann sie ruhen. Eigenes Plugin, damit die Tests von
//! [`player`](crate::player) dieselben Systeme und Bedingungen haben wie das
//! Spiel.

use bevy::prelude::*;

use crate::bridge::{self, BridgeSet};
use crate::inspect::Inspected;
use crate::player::observer;
use crate::{camera, colliders, furniture, graybox};

/// Tasten und Kamera des Beobachters, nach der Szene des Frames.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeySet;

/// Takt, Schnitt, Möbel, Kollider-Ansicht und Beobachterkamera. In First-Person
/// ruhen Schnitt und Kamera ganz, bei den Möbeln die Taste `M`.
pub struct KeysPlugin;

impl Plugin for KeysPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Inspected>()
            .configure_sets(Update, KeySet.after(BridgeSet::Scene))
            .add_systems(
                Update,
                (
                    bridge::clock_keys.in_set(BridgeSet::Input),
                    (
                        (
                            graybox::cut_keys.run_if(observer),
                            furniture::keys,
                            colliders::keys,
                        ),
                        (camera::fly, camera::follow_key, camera::follow)
                            .chain()
                            .run_if(observer),
                    )
                        .chain()
                        .in_set(KeySet),
                ),
            );
    }
}
