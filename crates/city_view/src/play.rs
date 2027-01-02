//! Alles, was nur ein Lauf mit Spieler braucht: seine Tasten, Kästen und Abläufe.
//!
//! Die Reihenfolge der Plugins steht fest. Sie bestimmt, in welcher Reihenfolge die Knoten der
//! Anzeige entstehen, und die Aufnahmeserien sollen pixelgleich bleiben.

use bevy::prelude::*;

use crate::{
    act, act_hud, aim, autopilot, carry, carry_hud, furniture, gig_crates, hands, hud, lapse,
    lapse_hud, letting, letting_hud, post, post_hud, recap, recap_hud, seated, till, till_hud,
};

/// Braucht die Plugins und `spawn`-Systeme der Ansicht aus `main`.
pub struct PlayPlugin {
    /// Der Tagesrückblick kommt von selbst.
    pub auto_recap: bool,
}

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            act::ActPlugin,
            act_hud::ActHudPlugin,
            hands::HandsPlugin,
            post::PostPlugin,
            post_hud::PostHudPlugin,
        ))
        .add_systems(
            Startup,
            (act_hud::spawn, post_hud::spawn).chain().after(aim::spawn),
        );
        app.add_plugins((carry::CarryPlugin, carry_hud::CarryHudPlugin))
            .add_systems(Startup, carry_hud::spawn.after(hud::spawn));
        app.add_plugins(seated::SeatedPlugin);
        app.add_plugins(gig_crates::GigCratesPlugin)
            .add_systems(Startup, gig_crates::spawn.after(furniture::spawn));
        app.add_plugins((lapse::LapsePlugin, lapse_hud::LapseHudPlugin))
            .add_systems(Startup, lapse_hud::spawn.after(aim::spawn));
        app.add_plugins((
            recap::RecapPlugin {
                auto: self.auto_recap,
            },
            recap_hud::RecapHudPlugin,
        ))
        .add_systems(Startup, recap_hud::spawn.after(hud::spawn));
        app.add_plugins(autopilot::AutopilotPlugin)
            .add_systems(Startup, autopilot::spawn.after(act_hud::spawn));
        app.add_plugins((till::TillPlugin, till_hud::TillHudPlugin))
            .add_systems(Startup, till_hud::spawn.after(act_hud::spawn));
        app.add_plugins((letting::LettingPlugin, letting_hud::LettingHudPlugin))
            .add_systems(Startup, letting_hud::spawn.after(post_hud::spawn));
    }
}
