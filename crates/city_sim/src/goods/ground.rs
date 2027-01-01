//! Wo im Raum etwas liegen kann (Notizen 0081 und 0092): neben Möbeln, Türöffnungen und
//! Treppen.
//!
//! Jede Ablagepose rückt hier auf den nächsten freien Punkt, ob sie ein Bewohner, der Spieler
//! oder die Laufkundschaft wählt ([`settled`]). Hat der Agent einen Körper, legt er vor dessen
//! Füßen ab ([`before_feet`]).
//!
//! Die Flächen kommen aus dem Grundriss des Viertels und nicht aus der Navigation, wie die
//! Orte der Spieler-Pose. Sonst hinge der Verlauf an `--nav grid`. Sie sind abgeleitet: Das
//! Bevölkern und das Laden bauen sie je Viertel ([`add_district`]).

use crate::goods::loose::LoosePose;
use crate::goods::{ItemLocation, ItemRules, Items};
use bevy_ecs::prelude::{Resource, World};
use city_content::Registry;
use city_core::ids::object_id;
#[cfg(any(test, feature = "test-hooks"))]
use city_core::{ItemId, SimTime};
use city_core::{ObjectId, PlaceId};
use city_graybox::boxes::PlanRect;
use city_graybox::placement::furnish;
use city_graybox::spaces;
use std::collections::BTreeMap;

/// Millimeter je Zentimeter: Grundrisse rechnen in mm, Ablageposen in cm.
const MM_PER_CM: i32 = 10;

/// Platz um Möbel und Treppen in mm, damit nichts in ihnen steckt.
const ITEM_RADIUS_MM: i32 = 100;

/// So weit vor und hinter der Wand hält er eine Türöffnung frei, in mm.
const DOOR_DEPTH_MM: i32 = 300;

/// Abstand, den ein vor den Füßen abgelegtes Stück zu anderen hält, in mm, und bis wohin die
/// Suche darauf achtet.
const ITEM_GAP_MM: i32 = 120;
const ITEM_SEARCH_MM: i32 = 800;

/// Freie Flächen und Möbel aller bevölkerten Viertel.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ground {
    rooms: BTreeMap<PlaceId, Room>,
    furniture: BTreeMap<ObjectId, PlanRect>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Room {
    rect: PlanRect,
    /// Hier liegt nichts, der Rand schon.
    blocked: Vec<PlanRect>,
}

/// Quadrat des Abstands in mm².
fn squared([ax, ay]: [i32; 2], [bx, by]: [i32; 2]) -> i64 {
    i64::from(ax - bx).pow(2) + i64::from(ay - by).pow(2)
}

/// Punkt einer Ablagepose in mm.
pub(crate) const fn point(pose: LoosePose) -> [i32; 2] {
    [pose.x_cm * MM_PER_CM, pose.y_cm * MM_PER_CM]
}

/// Ist `at` höchstens `reach` mm von `from` entfernt?
pub(crate) fn within(from: [i32; 2], at: [i32; 2], reach: i32) -> bool {
    squared(from, at) <= i64::from(reach).pow(2)
}

/// Nimmt die Flächen des Viertels `district` auf.
pub(crate) fn add_district(world: &mut World, registry: &Registry, district: &str) {
    let new = Ground::of(registry, district);
    let mut ground = world.resource_mut::<Ground>();
    ground.rooms.extend(new.rooms);
    ground.furniture.extend(new.furniture);
}

/// `wanted`, oder der nächste freie Punkt in `place`. Kennt das Viertel den Raum nicht, bleibt
/// die Pose.
pub(crate) fn settled(world: &World, place: PlaceId, wanted: LoosePose) -> LoosePose {
    let margin = world.resource::<ItemRules>().0.drop_margin_cm;
    let ground = world.resource::<Ground>();
    let free = ground.nearest_free(place, wanted, margin, None);
    free.unwrap_or(wanted)
}

/// Freier Punkt in `place` bei `feet` (mm), mit der Drehung von `drawn` und neben dem, was dort
/// schon liegt: Wer zu Hause eine Flasche nach der anderen hinstellt, steht jedes Mal am selben
/// Fleck. Ist nichts frei, gilt [`settled`] für `drawn`.
pub(crate) fn before_feet(
    world: &World,
    place: PlaceId,
    feet: [i32; 2],
    drawn: LoosePose,
) -> LoosePose {
    let margin = world.resource::<ItemRules>().0.drop_margin_cm;
    let [x_cm, y_cm] = feet.map(|mm| mm.div_euclid(MM_PER_CM));
    let wanted = LoosePose {
        x_cm,
        y_cm,
        ..drawn
    };
    let lying = world.resource::<Items>().loose_in(place);
    let near = lying.filter_map(|(_, item)| match item.location {
        ItemLocation::Loose { pose, .. } => Some(point(pose)),
        _ => None,
    });
    let taken: Vec<PlanRect> = near
        .filter(|&at| within(feet, at, ITEM_SEARCH_MM))
        .map(|[x, y]| PlanRect::new(x, y, x, y).grow(ITEM_GAP_MM))
        .collect();
    let ground = world.resource::<Ground>();
    let free = ground.nearest_beside(place, wanted, margin, None, &taken);
    free.unwrap_or_else(|| settled(world, place, drawn))
}

impl Ground {
    /// Viertel `district` aus dem Content; leer, wenn es fehlt.
    pub(crate) fn of(registry: &Registry, district: &str) -> Self {
        let layout = registry.district_layout(district);
        let Some((def, layout)) = registry.district(district).zip(layout) else {
            return Self::default();
        };
        let graybox = city_graybox::build(def, layout);
        // Ohne Kulisse: Von ihr hängt kein Hash ab (Notiz 0075).
        let furnishing = furnish(def, layout, &registry.objects, &graybox);
        let mut rooms: BTreeMap<PlaceId, Room> = (spaces(def, layout).0.iter())
            .map(|s| {
                let blocked = Vec::new();
                (
                    s.place,
                    Room {
                        rect: s.rect,
                        blocked,
                    },
                )
            })
            .collect();
        let mut block = |place, area: PlanRect| {
            if let Some(room) = rooms.get_mut(&place) {
                room.blocked.push(area);
            }
        };
        let mut furniture = BTreeMap::new();
        for placed in &furnishing.placements {
            if let Some(area) = placed.footprint {
                block(placed.place, area.grow(ITEM_RADIUS_MM));
                furniture.insert(object_id(district, &placed.object), area);
            }
        }
        for opening in &graybox.openings {
            for place in [opening.a, opening.b] {
                block(place, opening.edge.band(DOOR_DEPTH_MM));
            }
        }
        for stair in &graybox.stairs {
            for place in [stair.lower, stair.upper] {
                block(place, stair.footprint.grow(ITEM_RADIUS_MM));
            }
        }
        Self { rooms, furniture }
    }

    /// Erreicht jemand mit den Füßen auf `foot` das Möbel? Ein Objekt ohne Grundfläche gilt
    /// als erreicht: Dass er im selben Raum steht, prüft der Aufrufer.
    pub(crate) fn reaches_object(&self, foot: [i32; 2], object: ObjectId, reach: i32) -> bool {
        self.furniture.get(&object).is_none_or(|area| {
            let nearest = [
                foot[0].clamp(area.x0, area.x1),
                foot[1].clamp(area.y0, area.y1),
            ];
            within(foot, nearest, reach)
        })
    }

    /// Der freie Punkt in `place`, der `wanted` am nächsten liegt, mindestens `margin_cm` von
    /// der Raumkante und, wenn `near` gesetzt ist, höchstens so weit (mm) von dessen Punkt.
    /// Bei gleichem Abstand gewinnt das kleinere x, dann das kleinere y. `None`: Dort ist
    /// nichts frei.
    ///
    /// Der nächste freie Punkt liegt entweder auf derselben Achse wie `wanted` oder auf der
    /// Kante einer Sperre. Es reicht also, diese Achsen zu kreuzen.
    pub(crate) fn nearest_free(
        &self,
        place: PlaceId,
        wanted: LoosePose,
        margin_cm: u32,
        near: Option<([i32; 2], i32)>,
    ) -> Option<LoosePose> {
        self.nearest_beside(place, wanted, margin_cm, near, &[])
    }

    /// Wie [`Self::nearest_free`], dazu außerhalb von `taken`.
    fn nearest_beside(
        &self,
        place: PlaceId,
        wanted: LoosePose,
        margin_cm: u32,
        near: Option<([i32; 2], i32)>,
        taken: &[PlanRect],
    ) -> Option<LoosePose> {
        let room = self.rooms.get(&place)?;
        let mut inner = room.rect.grow(-(margin_cm as i32) * MM_PER_CM);
        // Zu schmal für den Rand: die Mittellinie, wie bei `loose::drop_pose`.
        for (from, to) in [
            (&mut inner.x0, &mut inner.x1),
            (&mut inner.y0, &mut inner.y1),
        ] {
            if *from > *to {
                let middle = (*from + *to) / 2 / MM_PER_CM * MM_PER_CM;
                (*from, *to) = (middle, middle);
            }
        }
        let [x, y] = point(wanted);
        let start = [x.clamp(inner.x0, inner.x1), y.clamp(inner.y0, inner.y1)];
        let free = |[x, y]: [i32; 2]| {
            let blocked = |b: &PlanRect| b.x0 < x && x < b.x1 && b.y0 < y && y < b.y1;
            inner.contains_point(x, y)
                && !room.blocked.iter().chain(taken).any(blocked)
                && near.is_none_or(|(foot, reach)| within(foot, [x, y], reach))
        };
        let whole = |mm: i32, up: bool| {
            let down = mm.div_euclid(MM_PER_CM) * MM_PER_CM;
            if up && down < mm {
                down + MM_PER_CM
            } else {
                down
            }
        };
        let mut xs = vec![start[0]];
        let mut ys = vec![start[1]];
        for b in room.blocked.iter().chain(taken) {
            xs.extend([whole(b.x0, false), whole(b.x1, true)]);
            ys.extend([whole(b.y0, false), whole(b.y1, true)]);
        }
        let found = if free(start) {
            Some(start)
        } else {
            let crossings = xs.iter().flat_map(|&x| ys.iter().map(move |&y| [x, y]));
            let crossings = crossings.filter(|&p| free(p));
            crossings.min_by_key(|&p| (squared(p, [x, y]), p))
        };
        found.map(|[x, y]| LoosePose {
            x_cm: x / MM_PER_CM,
            y_cm: y / MM_PER_CM,
            ..wanted
        })
    }

    /// Nur der Raum `place` mit seinen Sperren, alles als x0, y0, x1, y1 in mm.
    #[cfg(test)]
    pub(crate) fn one_room_for_test(place: PlaceId, rect: [i32; 4], blocked: &[[i32; 4]]) -> Self {
        let area = |[x0, y0, x1, y1]: [i32; 4]| PlanRect::new(x0, y0, x1, y1);
        let room = Room {
            rect: area(rect),
            blocked: blocked.iter().copied().map(area).collect(),
        };
        Self {
            rooms: BTreeMap::from([(place, room)]),
            furniture: BTreeMap::new(),
        }
    }

    /// Liegt `pose` in `place` auf freier Fläche?
    #[cfg(test)]
    pub(crate) fn is_free(&self, place: PlaceId, pose: LoosePose) -> bool {
        self.nearest_free(place, pose, 0, None) == Some(pose)
    }

    /// Grundfläche eines Möbels: x0, y0, x1, y1 in mm.
    #[cfg(test)]
    pub(crate) fn furniture_for_test(&self, object: ObjectId) -> [i32; 4] {
        let area = self.furniture[&object];
        [area.x0, area.y0, area.x1, area.y1]
    }
}

/// Wohin gelegt worden wäre, was ein Körper vor seinen Füßen ablegte, ohne diesen Körper: je
/// Gegenstand der Zeitpunkt des Ablegens und die Pose. Nur für den Vergleich mit LOD 2
/// (`SimWorld::state_hash_masked`), nichts entscheidet danach.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct BodyDrops(pub BTreeMap<ItemId, (SimTime, LoosePose)>);

#[cfg(test)]
mod tests;
