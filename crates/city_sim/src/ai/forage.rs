//! Pfand sammeln im Autopilot (Issue #177, Notiz 0081).
//!
//! Vier Tätigkeiten hängen zusammen: absuchen, abgeben, zu Hause lagern und von dort holen.
//! [`due`] nennt immer höchstens eine davon. Sonst stünden sie in der
//! Aktionswahl nebeneinander, und gelegentlich gewänne die falsche.

use super::*;
use crate::goods::{GoodsCatalog, Items, carry};
use city_content::DEPOSIT_TAG;

/// Raumtyp des Ladens mit dem Automaten, wie in den Tasks.
const SHOP_KIND: &str = "kiosk";
/// Tag der Außenbereiche, wie in `deposit.forage`.
const ZONE_TAG: &str = "public_outdoor";

/// Einen Außenbereich absuchen.
pub(super) const FORAGE_TASK: &str = "deposit.forage";
/// Alles getragene Leergut abgeben.
pub(super) const RETURN_TASK: &str = "deposit.forage_return";
/// Ein Stück zu Hause ablegen.
pub(super) const STORE_TASK: &str = "deposit.store";
/// Ein gelagertes Stück einstecken.
pub(super) const FETCH_TASK: &str = "deposit.fetch";

/// Gehört der Task zum Sammeln des Spielers?
pub(crate) fn is_task(id: &str) -> bool {
    [FORAGE_TASK, RETURN_TASK, STORE_TASK, FETCH_TASK].contains(&id)
}

/// Eigenes, zu Hause gelagertes Stück mit dem Tag, das der Agent mit `held` noch tragen
/// kann, das mit der kleinsten ID (`BindingSource::StoredGoods`). Was ein anderer gerade
/// holt, zählt nicht.
pub(super) fn stored_goods(
    world: &World,
    agent: AgentId,
    known: Option<&KnownPlaces>,
    household: Option<&AccountId>,
    held: &[HeldGoods],
    capacity: CarryCapacity,
    tag: &str,
) -> Option<Binding> {
    let (home, household) = (known?.home?, household?);
    let items = world.resource::<Items>();
    let catalog = world.resource::<GoodsCatalog>();
    let rooms = world.resource::<PlaceIndex>().places_in_unit(home);
    let own = rooms.into_iter().flat_map(|room| items.loose_in(room));
    own.filter(|(_, item)| item.owner.as_ref() == Some(household))
        .filter(|(_, item)| catalog.has_tag(&item.good, tag))
        .filter(|(_, item)| {
            let size = catalog.size(&item.good);
            carry::choose_slot(held, size, capacity, catalog).is_some()
        })
        .map(|(id, _)| id)
        .filter(|&id| crate::item_actions::locked_by(world, id).is_none_or(|by| by == agent))
        .min()
        .map(Binding::Item)
}

/// Was der Spieler im Autopilot jetzt für sein Leergut tut, als Task.
///
/// - Voll, oder unterwegs ist nichts mehr zu tun: abgeben, solange der Laden offen ist, sonst
///   zu Hause ablegen. Ist er mit Leergut zu Hause und der Laden zu, legt er alles ab.
/// - Zu Hause nimmt er Gelagertes mit, wenn der Laden offen ist. Eigens dafür geht er erst
///   heim, wenn kein Außenbereich dran ist.
/// - Sonst sucht er den nächsten Außenbereich ab, wenn seit dem letzten Besuch lange genug
///   Getränke verkauft wurden.
///
/// Gelagertes bringt er auch weg, wenn er nicht mehr sammelt.
pub(super) fn due(
    view: &AgentView,
    places: &PlaceIndex,
    world: &World,
    candidates: &[(PlaceId, CandidateTier)],
    here: PlaceId,
) -> Option<&'static str> {
    let tasks = &world.resource::<TaskCatalog>().tasks;
    if !crate::player::is_on_autopilot(world, view.id) || !tasks.contains_key(FORAGE_TASK) {
        return None;
    }
    let forages = crate::player::job::forages(world, view.id, view.money);
    let stored = stored_goods(
        world,
        view.id,
        view.known,
        view.household.as_ref(),
        &view.carried,
        view.capacity,
        DEPOSIT_TAG,
    )
    .is_some();
    if !forages && !stored {
        return None;
    }
    let rules = &world.resource::<ItemRules>().0;
    let routes = view.routes(places);
    let open = best_place_of_type(&routes, candidates, SHOP_KIND, here, view.now).is_some();
    let home = view.known.and_then(|k| k.home);
    let at_home = home.is_some_and(|home| places.places_in_unit(home).contains(&here));
    let rested = |place: Binding| {
        let Binding::Place(place) = place else {
            return false;
        };
        let last = view.visited.and_then(|v| v.0.get(&place));
        let hours = if open {
            rules.forage_rest_hours
        } else {
            rules.forage_rest_hours.min(rules.forage_evening_hours)
        };
        last.is_none_or(|&at| crate::business::sold_for_hours(world, place, at, view.now, hours))
    };
    let zone = forages
        && drinking_spot(world, &routes, view.visited, ZONE_TAG, here, view.now)
            .is_some_and(rested);
    let carried = choice::empties_volume(
        world.resource::<GoodsCatalog>(),
        &view.carried,
        view.household.as_ref(),
    );
    let full = carried >= rules.forage_return_from;
    if open && stored && !full && (at_home || !zone) {
        return Some(FETCH_TASK);
    }
    if carried > 0 && open && (full || !zone) {
        return Some(RETURN_TASK);
    }
    if carried > 0 && !open && (full || !zone || at_home) {
        return Some(STORE_TASK);
    }
    (zone && !full).then_some(FORAGE_TASK)
}
