//! Wer den Spieler steuert (Notiz 0058).

use crate::components::PlayerControlled;
use bevy_ecs::prelude::*;

/// Steuert ein Mensch diesen Agenten? Danach fragen alle Regeln, die für den Spieler
/// anders sind, weil er selbst wählt und seinen Körper selbst bewegt. Was am Mieter
/// hängt (Kündigung, Postfach, Kennzahlen), fragt weiter nach [`PlayerControlled`].
pub(crate) fn by_hand(world: &World, entity: Entity) -> bool {
    world.get::<PlayerControlled>(entity).is_some()
}
