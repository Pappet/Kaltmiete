//! Ein anderer Spielstand im laufenden Fenster (Notiz 0074).
//!
//! Häuser, Möbel, Kamera und Anzeige bleiben, denn sie folgen aus dem Content. Alles, was sich
//! die Ansicht über den Lauf gemerkt hat, beginnt neu; danach zeigt das nächste Bild dasselbe
//! wie ein frisch gestartetes Programm mit diesem Stand.
//!
//! **Neuer Zustand der Ansicht** gehört hierher. `reload::tests::jede_ressource_ist_eingeordnet`
//! zählt jede Ressource und jedes `Local` in `city_view` auf und wird rot, wenn eine fehlt.

use bevy::ecs::world::CommandQueue;
use bevy::prelude::*;
use city_core::TimeScale;
use city_sim::SimWorld;

use crate::act::{Doing, Note, Offer};
use crate::agents::Capsules;
use crate::aim::{Aim, AimedObject};
use crate::autopilot::Ride;
use crate::bridge::{Clockwork, Content, CurrentScene, Sim};
use crate::carry::{Bag, Drop, Palms};
use crate::daylight::{Lamps, Lit};
use crate::doors::Doors;
use crate::figures::motion::Moves;
use crate::figures::show::Figures;
use crate::focus::FocusWish;
use crate::glide::Glide;
use crate::inspect::Inspected;
use crate::intent_log::OutgoingPose;
use crate::lapse::Resting;
use crate::letting::Lettings;
use crate::light::figure::FigureLight;
use crate::locks;
use crate::loose;
use crate::player::{EYE_HEIGHT, Player, ViewMode};
use crate::post::{Post, Toast};
use crate::recap::Review;
use crate::till::Desk;
use crate::tram::{Aside, Leaving};

/// Setzt eine Ressource, wenn es sie in diesem Lauf gibt.
fn renew<R: Resource>(world: &mut World, new: R) {
    if world.contains_resource::<R>() {
        world.insert_resource(new);
    }
}

/// Tauscht die Simulation und vergisst die alte. Danach läuft der Takt bei 1×, zu Fuß, und der
/// Spieler steht bei `at` (Fuß, Yaw, Pitch).
pub fn enter(world: &mut World, content: Content, mut sim: SimWorld, at: (Vec3, f32, f32)) {
    // Was der Stand über den Zeitraffer sagt, bevor 1× ihn beendet.
    renew(world, Resting::resumed(&sim));
    renew(world, Toast::known(&sim));
    let auto = world.get_resource::<Review>().map(|r| r.auto);
    renew(world, Review::new(auto.unwrap_or(true)));

    let mut clock = world.resource::<Clockwork>().renewed();
    clock.focus = FocusWish::at(at.0 + Vec3::Y * EYE_HEIGHT, &content.layout);
    clock.set_scale(&mut sim, TimeScale::X1);
    let observes = *world.resource::<ViewMode>() == ViewMode::Observer;
    world.resource_mut::<Player>().restart(at, observes);

    world.insert_resource(clock);
    world.insert_resource(content);
    world.insert_resource(Sim(sim));
    world.insert_resource(CurrentScene::default());
    renew(world, OutgoingPose::default());
    renew(world, Doing::default());
    renew(world, Offer::default());
    renew(world, Note::default());
    renew(world, Aim::default());
    renew(world, AimedObject::default());
    renew(world, Inspected::default());
    renew(world, Bag::default());
    renew(world, Drop::default());
    renew(world, Palms::default());
    renew(world, Post::default());
    renew(world, Lettings::default());
    renew(world, Ride::default());
    renew(world, Desk::default());
    renew(world, Lamps::default());
    renew(world, Lit::default());
    renew(world, Aside::default());
    renew(world, Leaving::default());
    if let Some(mut doors) = world.get_resource_mut::<Doors>() {
        doors.restart();
    }
    if let Some(mut glide) = world.get_resource_mut::<Glide>() {
        glide.restart();
    }
    if let Some(mut moves) = world.get_resource_mut::<Moves>() {
        moves.restart();
    }
    locks::release(world);
    loose::restart(world);

    // Dieselbe Nummer kann in einem anderen Spiel ein anderer Mensch sein.
    let mut queue = CommandQueue::default();
    let mut commands = Commands::new(&mut queue, world);
    let capsules = world.get_resource::<Capsules>();
    for bodies in capsules.iter().flat_map(|c| c.0.values()) {
        commands.entity(bodies.capsule).despawn();
        commands.entity(bodies.label).despawn();
    }
    let figures = world.get_resource::<Figures>();
    for root in figures.iter().flat_map(|f| f.roots()) {
        commands.entity(root).despawn();
    }
    queue.apply(world);
    renew(world, Capsules::default());
    renew(world, Figures::default());
    if let Some(mut light) = world.get_resource_mut::<FigureLight>() {
        light.release_all();
    }
}

#[cfg(test)]
pub(crate) mod tests;
