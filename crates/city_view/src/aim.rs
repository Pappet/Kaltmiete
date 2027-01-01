//! Fadenkreuz und Hinweis in First-Person (Issue #123).
//!
//! Je Frame geht ein Strahl von der Kamera nach vorn, höchstens [`REACH`] weit.
//! Trifft er zuerst einen Möbel-Körper, nennt der Treffpunkt das Möbel
//! (`Furnishing::box_at`, Notiz 0035). Eine Kiste des Kistenjobs zählt als die Palette oder
//! das Regal, wo sie steht (Notiz 0066). Wände, Böden, Decken und Türblätter
//! halten ihn auf, auch ein offenes Blatt, das im Blick steht. An einer gesperrten
//! Tür (`locks`) steht „Abgeschlossen“. Lichtschalter haben keinen Körper; sie zählen, wenn
//! nichts davor liegt (`hands`). Dort steht auch, welche Tür der Spieler bedienen kann.
//! Lose Gegenstände (`loose`) haben auch keinen; wer sie nur knapp verfehlt, trifft sie noch.
//!
//! Unter dem Fadenkreuz steht dann der Name. Was der Spieler damit tun kann, fügt
//! `act_hud` darunter ein; ohne Spieler im Viertel bleibt es beim Namen.
//!
//! Im Beobachter und in Aufnahmen ohne Spieler ist beides aus. Bei Pause und Zeitraffer steht
//! der Spieler, der Hinweis folgt trotzdem dem Blick. Während der Spieler etwas tut,
//! ruht der Hinweis.

use bevy::prelude::*;
use city_content::Registry;
use city_core::{ItemId, ObjectId, PlaceId};
use city_graybox::{Furnishing, FurnitureBox};
use city_physics::prelude::*;
use city_sim::{SimWorld, object_id};

use crate::act::Doing;
use crate::act_text;
use crate::bridge::{Clockwork, Content, Sim};
use crate::camera::FlyCam;
use crate::carry::Bag;
use crate::colliders::{ColliderLevel, Layer};
use crate::daylight::Lit;
use crate::doors::Doors;
use crate::furniture::Furniture;
use crate::gig_crates::Stack;
use crate::graybox::{Occluders, segment_enters_box};
use crate::hands::Hands;
use crate::hours;
use crate::hud::{HudRoot, Labels};
use crate::keys::KeySet;
use crate::locks::LockFace;
use crate::loose::LooseItems;
use crate::player::{Player, ViewMode};

/// Reichweite des Strahls ab dem Auge (Meter, Projektplan).
pub const REACH: f32 = 2.0;

/// Hinweis an einer gesperrten Tür, ohne Grund. Sperrt nur die Uhrzeit, steht dort, wann sie
/// aufgeht (`hours`, Notiz 0043).
pub const LOCKED: &str = "Abgeschlossen";

/// Was im Fadenkreuz liegt.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub enum Aim {
    #[default]
    Nothing,
    /// Ein Möbel mit diesem Objekttyp.
    Object(String),
    /// Die gesperrte Tür dieses Portals.
    Locked(usize),
    /// Der Lichtschalter dieses Raums.
    Switch(PlaceId),
    /// Eine Tür, die der Spieler mit `E` öffnet oder schließt.
    Door { portal: usize, open: bool },
    /// Ein loser Gegenstand und seine Ware.
    Item { item: ItemId, good: String },
}

/// Das Möbel von [`Aim::Object`]: welches genau, und in welchem Raum es steht. Nur mit
/// Spieler (`act`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AimedObject(pub Option<Aimed>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aimed {
    pub object: ObjectId,
    pub place: PlaceId,
}

#[derive(Component)]
pub struct Crosshair;

#[derive(Component)]
pub struct AimHint;

pub struct AimPlugin;

impl Plugin for AimPlugin {
    fn build(&self, app: &mut App) {
        // Die Kamera des Spielers steht schon vor `Update`.
        app.init_resource::<Aim>()
            .init_resource::<Occluders>()
            .add_systems(
                Update,
                (aim, (show_crosshair, show_hint))
                    .chain()
                    .after(KeySet)
                    .after(crate::doors::update),
            );
    }
}

/// Was ein Strahl zuerst trifft.
enum Target<'a> {
    Object(&'a FurnitureBox),
    Locked(usize),
    Switch(PlaceId),
    Door(usize),
    Item(ItemId, &'a str),
}

/// Die Kiste, die ein Strahl vor `limit` (Meter) zuerst trifft: ihr Möbel und die Entfernung.
fn crate_ahead<'a>(
    stacks: &'a Query<&Stack>,
    eye: Vec3,
    dir: Dir3,
    limit: f32,
) -> Option<(&'a str, f32)> {
    let end = eye + dir * limit;
    let hits = stacks.iter().flat_map(|stack| {
        let hits = stack.boxes.iter().filter_map(move |&[min, max]| {
            segment_enters_box(eye, end, Vec3::from(min), Vec3::from(max))
        });
        hits.map(|share| (stack.object.as_str(), share * limit))
    });
    hits.min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Möbel oder gesperrte Tür, die ein Strahl zuerst trifft. Türblätter haben keinen
/// Körper und halten ihn trotzdem auf, Kisten zählen als ihr Möbel.
#[allow(clippy::too_many_arguments)]
fn target<'a>(
    query: &SpatialQuery,
    bodies: &Query<&ColliderLevel>,
    faces: &Query<&LockFace>,
    stacks: &Query<&Stack>,
    occluders: &Occluders,
    furn: &'a Furnishing,
    eye: Vec3,
    dir: Dir3,
) -> Option<Target<'a>> {
    let hit = first_hit(query, eye, dir, REACH);
    let limit = hit.map_or(REACH, |hit| hit.point.distance(eye));
    if let Some((object, distance)) = crate_ahead(stacks, eye, dir, limit)
        && !occluders.door_between(eye, eye + dir * distance, None)
    {
        let mut boxes = furn.boxes.iter();
        return boxes.find(|b| b.object == object).map(Target::Object);
    }
    let hit = hit?;
    if let Ok(face) = faces.get(hit.body) {
        // Ihr eigenes Blatt und ihre Zarge gehören dazu.
        let free = !occluders.door_between(eye, hit.point, Some(face.portal));
        return free.then_some(Target::Locked(face.portal));
    }
    // Sonst zählte die Wand dicht neben einem Schrank als Schrank.
    if bodies.get(hit.body).ok()?.layer != Layer::Furniture
        || occluders.door_between(eye, hit.point, None)
    {
        return None;
    }
    let at = (hit.point * 1000.0).round().as_ivec3();
    furn.box_at(at.to_array()).map(Target::Object)
}

#[allow(clippy::too_many_arguments)]
pub fn aim(
    mode: Res<ViewMode>,
    query: SpatialQuery,
    bodies: Query<&ColliderLevel>,
    (faces, stacks, loose): (Query<&LockFace>, Query<&Stack>, Option<Res<LooseItems>>),
    occluders: Res<Occluders>,
    (furniture, content): (Res<Furniture>, Res<Content>),
    cam: Single<&Transform, With<FlyCam>>,
    hands: Hands,
    (mut aim, aimed): (ResMut<Aim>, Option<ResMut<AimedObject>>),
) {
    let found = (*mode == ViewMode::FirstPerson)
        .then(|| {
            let (eye, dir) = (cam.translation, cam.forward());
            // Ein Schalter sitzt auf der Wand: Er ist getroffen, wenn der Strahl nicht vorher
            // endet.
            let wall = first_hit(&query, eye, dir, REACH).map(|h| h.point.distance(eye));
            let wall = wall.map_or(REACH, |r| r + 0.01);
            // Kisten haben keinen Kollider, verdecken Schalter und Tür dahinter aber auch.
            let ahead = crate_ahead(&stacks, eye, dir, wall);
            let reach = ahead.map_or(wall, |(_, distance)| distance);
            // Vor allem anderen: Er liegt davor, sonst hielte ihn die Wand oder ein Türblatt auf.
            let item = loose.as_ref().and_then(|l| l.ahead(eye, dir, reach));
            if let Some((item, good, at)) = item
                && !occluders.door_between(eye, eye + dir * at, None)
            {
                return Some(Target::Item(item, good));
            }
            if let Some(portal) = hands.leaf(eye, dir, reach) {
                return Some(Target::Door(portal));
            }
            let switch = hands
                .switch(eye, dir, reach)
                .filter(|(_, at)| !occluders.door_between(eye, eye + dir * *at, None));
            switch
                .map(|(hit, _)| Target::Switch(hit.place))
                .or_else(|| {
                    let furn = &furniture.0;
                    target(&query, &bodies, &faces, &stacks, &occluders, furn, eye, dir)
                })
                .map(|found| match found {
                    // Dieselbe Fläche steht auch in einer Tür, die nur zu ist.
                    Target::Locked(portal) if !hands.locked(portal) => Target::Door(portal),
                    found => found,
                })
                // Durch eine offene Tür zählt erst, was dahinter in Reichweite steht.
                .or_else(|| hands.opening(eye, dir, reach).map(Target::Door))
        })
        .flatten();
    if let Some(mut aimed) = aimed {
        aimed.set_if_neq(AimedObject(match found {
            Some(Target::Object(b)) => Some(Aimed {
                object: object_id(&content.district, &b.object),
                place: b.place,
            }),
            _ => None,
        }));
    }
    aim.set_if_neq(match found {
        Some(Target::Object(b)) => Aim::Object(b.object_type.clone()),
        Some(Target::Locked(portal)) => Aim::Locked(portal),
        Some(Target::Switch(place)) => Aim::Switch(place),
        Some(Target::Door(portal)) => Aim::Door {
            portal,
            open: hands.is_open(portal),
        },
        Some(Target::Item(item, good)) => Aim::Item {
            item,
            good: good.to_owned(),
        },
        None => Aim::Nothing,
    });
}

/// Name eines Objekttyps.
fn object_name<'a>(registry: &'a Registry, object_type: &'a str) -> &'a str {
    let object = registry.objects.get(object_type);
    object.map_or(object_type, |o| &o.name)
}

const NAME_SIZE: f32 = 16.0;
/// Abstand des Hinweises unter der Bildmitte.
pub const HINT_GAP: f32 = 24.0;
const DOT_IDLE: Color = Color::srgba(1.0, 1.0, 1.0, 0.55);
const DOT_HIT: Color = Color::WHITE;
const DOT_EDGE: Color = Color::srgba(0.0, 0.0, 0.0, 0.75);
/// Durchmesser des Punkts mit Rand (logische Pixel).
const DOT_SIZE: f32 = 8.0;

/// Startup (nach `hud::spawn`): Punkt in der Bildmitte und Hinweis darunter,
/// beide verborgen. Aufnahmen bekommen sie nur mit Spieler.
pub fn spawn(
    mut commands: Commands,
    root: Res<HudRoot>,
    labels: Res<Labels>,
    clock: Res<Clockwork>,
    doing: Option<Res<Doing>>,
) {
    if clock.held && doing.is_none() {
        return;
    }
    let row = |top: Val, margin: f32| Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        top,
        margin: UiRect::top(px(margin)),
        justify_content: JustifyContent::Center,
        ..default()
    };
    commands
        .spawn((row(percent(50), -DOT_SIZE / 2.0), ChildOf(root.0)))
        .with_child((
            Crosshair,
            Node {
                width: px(DOT_SIZE),
                height: px(DOT_SIZE),
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(DOT_IDLE),
            BorderColor::all(DOT_EDGE),
            Visibility::Hidden,
        ));
    commands
        .spawn((row(percent(50), HINT_GAP), ChildOf(root.0)))
        .with_child((
            AimHint,
            Text::new(""),
            TextFont {
                font: labels.font.clone().into(),
                font_size: FontSize::Px(NAME_SIZE),
                ..default()
            },
            TextColor(Color::WHITE),
            TextLayout::justify(Justify::Center),
            Node {
                padding: UiRect::axes(px(8), px(4)),
                ..default()
            },
            crate::hud::text_box(),
            Visibility::Hidden,
        ));
}

pub fn shown(on: bool) -> Visibility {
    if on {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

/// Der Punkt: in First-Person zu sehen, heller, wenn er etwas trifft.
fn show_crosshair(
    mode: Res<ViewMode>,
    aim: Res<Aim>,
    mut dots: Query<(&mut BackgroundColor, &mut Visibility), With<Crosshair>>,
) {
    for (mut color, mut vis) in &mut dots {
        color.set_if_neq(BackgroundColor(match *aim {
            Aim::Nothing => DOT_IDLE,
            Aim::Object(_)
            | Aim::Locked(_)
            | Aim::Switch(_)
            | Aim::Door { .. }
            | Aim::Item { .. } => DOT_HIT,
        }));
        vis.set_if_neq(shown(*mode == ViewMode::FirstPerson));
    }
}

/// Was an einem kaputten Objekt seiner Wohnung neben dem Namen steht.
fn damage(sim: &SimWorld, content: &Content, at: Aimed) -> Option<&'static str> {
    let defects = sim.player_defects();
    let defect = defects.iter().find(|d| d.object == at.object)?;
    let (_, plan) = content.plan()?;
    let building = plan.place_meta(at.place)?.building_id.as_ref()?;
    let house = sim.player_house().map(|h| h.building.as_str());
    let own = house == Some(format!("{}/{building}", content.district).as_str());
    Some(act_text::broken(defect.reported_at.is_some(), own))
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn show_hint(
    aim: Res<Aim>,
    doing: Option<Res<Doing>>,
    content: Res<Content>,
    lit: Option<Res<Lit>>,
    (bag, sim): (Option<Res<Bag>>, Option<Res<Sim>>),
    (aimed, doors, player): (
        Option<Res<AimedObject>>,
        Option<Res<Doors>>,
        Option<Res<Player>>,
    ),
    mut hints: Query<(&mut Text, &mut Visibility), With<AimHint>>,
) {
    let (busy, running) = doing.map_or((false, false), |d| (d.busy(), d.task.is_some()));
    // In der offenen Tasche gilt das Angebot dem gewählten Gegenstand, nicht dem Ziel.
    let held = bag.filter(|b| b.open).zip(sim.as_ref());
    let held = held.and_then(|(bag, sim)| bag.chosen(&sim.0));
    for (mut name, mut vis) in &mut hints {
        if let Some(held) = &held {
            crate::hud::set_text(&mut name, act_text::item(&content.registry, &held.good));
            vis.set_if_neq(shown(!busy));
            continue;
        }
        let text = match &*aim {
            Aim::Nothing => None,
            Aim::Object(object_type) => {
                let name = object_name(&content.registry, object_type);
                let aimed = aimed.as_ref().and_then(|a| a.0).zip(sim.as_ref());
                let broken = aimed.and_then(|(at, sim)| damage(&sim.0, &content, at));
                Some(format!("{name}{}", broken.unwrap_or_default()))
            }
            Aim::Locked(portal) => {
                let here = player.as_ref().map(|p| p.walk.foot);
                let door = doors.iter().flat_map(|d| &d.all);
                let door = door.map(|d| &d.opening).find(|o| o.portal == *portal);
                let found = door.zip(here).zip(sim.as_ref());
                let sign = found.and_then(|((door, foot), sim)| {
                    let foot = city_core::Vec3::new(foot.x, foot.y, foot.z);
                    let (now, access) = (sim.0.now(), sim.0.player_access()?);
                    let (_, plan) = content.plan()?;
                    let next = hours::next_opening(plan, door.from_to(foot), &access, now)?;
                    Some(hours::opens(next, now))
                });
                Some(sign.unwrap_or_else(|| LOCKED.to_owned()))
            }
            Aim::Door { open, .. } => Some(act_text::door(*open)),
            Aim::Item { good, .. } => Some(act_text::item(&content.registry, good)),
            Aim::Switch(place) => {
                let on = lit.as_ref().is_some_and(|l| l.0.contains(place));
                Some(act_text::switch(on))
            }
        };
        if let Some(text) = text {
            crate::hud::set_text(&mut name, text);
        }
        let on = match &*aim {
            Aim::Nothing => false,
            Aim::Object(_) | Aim::Switch(_) | Aim::Door { .. } | Aim::Item { .. } => !busy,
            // Dort steht dann die laufende Interaktion.
            Aim::Locked(_) => !running,
        };
        vis.set_if_neq(shown(on));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::CamPoint;
    use crate::doors::tests::{drawn_app, player_app};
    use crate::doors::{Doors, DoorsPlugin};
    use crate::graybox::segment_hits_box;
    use crate::locks::tests::{beside, door, set_active};
    use crate::player::tests::{frames, tap, view_app_with};
    use crate::player::{EYE_HEIGHT, Player};
    use crate::walk_tests::{physics_app, registry, spawn_mini};
    use bevy::ecs::system::RunSystemOnce;
    use city_graybox::{BoxKind, Graybox, Side, WallAxis};
    use city_physics::prelude::walk::WalkState;

    /// Das Viertel mit seinen Kollidern, ohne Fenster.
    struct Mini {
        app: App,
        gb: Graybox,
        furn: Furnishing,
    }

    impl Mini {
        fn new() -> Self {
            let (gb, furn) = city_graybox::furnish_registry(&registry(), "mini").unwrap();
            let mut app = physics_app();
            app.finish();
            app.cleanup();
            spawn_mini(&mut app, &gb, &furn);
            frames(&mut app, 5);
            Self { app, gb, furn }
        }

        /// Was jeder Strahl (Auge, Richtung) zuerst trifft und welches Möbel
        /// er meldet.
        fn cast(&mut self, rays: Vec<(Vec3, Dir3)>) -> Vec<(Option<RayHit>, Option<String>)> {
            let furn = self.furn.clone();
            let system = move |query: SpatialQuery,
                               bodies: Query<&ColliderLevel>,
                               faces: Query<&LockFace>,
                               stacks: Query<&Stack>| {
                let none = Occluders::default();
                rays.iter()
                    .map(|&(eye, dir)| {
                        let found =
                            target(&query, &bodies, &faces, &stacks, &none, &furn, eye, dir);
                        let hit = first_hit(&query, eye, dir, REACH);
                        let object = found.map(|t| match t {
                            Target::Object(b) => b.object.clone(),
                            Target::Locked(portal) => panic!("Portal {portal} gesperrt"),
                            Target::Switch(place) => panic!("Schalter in {place}"),
                            Target::Door(portal) => panic!("Tür {portal}"),
                            Target::Item(item, _) => panic!("{item}"),
                        });
                        (hit, object)
                    })
                    .collect::<Vec<_>>()
            };
            self.app.world_mut().run_system_once(system).unwrap()
        }

        /// Böden, Wände, Decken und Dächer, durch die eine Strecke geht.
        fn walls_between(&self, a: Vec3, b: Vec3) -> usize {
            let boxes = self.gb.boxes.iter();
            // Stufen liegen unter der Rampe, gegen die der Strahl wirklich geht.
            let solid = boxes.filter(|w| !matches!(w.kind, BoxKind::Stairs | BoxKind::Landing));
            solid
                .filter(|w| segment_hits_box(a, b, vec3(w.min()), vec3(w.max())))
                .count()
        }
    }

    fn vec3(p: city_core::Vec3) -> Vec3 {
        Vec3::new(p.x, p.y, p.z)
    }

    const OUTWARD: [(Side, Vec3); 4] = [
        (Side::North, Vec3::NEG_Z),
        (Side::South, Vec3::Z),
        (Side::West, Vec3::NEG_X),
        (Side::East, Vec3::X),
    ];

    /// Mitte einer senkrechten Seite eines Möbels.
    fn face(b: &FurnitureBox, outward: Vec3) -> Vec3 {
        let (min, max) = (vec3(b.min()), vec3(b.max()));
        (min + max) / 2.0 + outward * (max - min) / 2.0
    }

    /// Jedes Möbel in `mini` meldet sich auf jeder freien Seite, auf die man
    /// aus 0,3 m gerade und schräg von oben sieht.
    #[test]
    fn jedes_moebel_wird_erkannt() {
        let mut mini = Mini::new();
        let (mut rays, mut want) = (Vec::new(), Vec::new());
        for b in &mini.furn.boxes {
            for (_, outward) in OUTWARD {
                let at = face(b, outward);
                for up in [0.0, 0.2] {
                    let eye = at + outward * 0.3 + Vec3::Y * up;
                    rays.push((eye, Dir3::new(at - eye).unwrap()));
                    want.push((b.object.clone(), at));
                }
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let results = mini.cast(rays);
        for ((hit, found), (object, at)) in results.into_iter().zip(want) {
            // Frei ist eine Seite, wenn nichts davor steht.
            if hit.is_some_and(|h| h.point.distance(at) < 0.001) {
                assert_eq!(found.as_ref(), Some(&object), "{at}");
                seen.insert(object);
            }
        }
        let missing: Vec<_> = mini
            .furn
            .boxes
            .iter()
            .filter(|b| !seen.contains(&b.object))
            .map(|b| &b.object)
            .collect();
        assert!(missing.is_empty(), "nie gesehen: {missing:?}");
        assert_eq!(seen.len(), mini.furn.boxes.len());
    }

    /// Was aus 1,95 m zu sehen ist, ist aus 2,05 m zu weit weg.
    #[test]
    fn reicht_zwei_meter() {
        let mut mini = Mini::new();
        let mut rays = Vec::new();
        for b in &mini.furn.boxes {
            for (_, outward) in OUTWARD {
                for away in [1.95, 2.05] {
                    let eye = face(b, outward) + outward * away;
                    rays.push((eye, Dir3::new(-outward).unwrap()));
                }
            }
        }
        let results = mini.cast(rays.clone());
        // Aus einem anderen Möbel heraus schaut niemand.
        let inside = |eye: Vec3| {
            let at = (eye * 1000.0).round().as_ivec3();
            mini.furn.box_at(at.to_array()).is_some()
        };
        let mut seen = 0;
        for (pair, ray) in results.chunks(2).zip(rays.chunks(2)) {
            if inside(ray[1].0) {
                continue;
            }
            // Frei steht ein Möbel, wenn nichts davor getroffen wird.
            let hit = pair[0].0.filter(|_| pair[0].1.is_some());
            if hit.is_some_and(|h| h.point.distance(ray[0].0) > 1.94) {
                assert_eq!(pair[1].1, None, "{}", ray[1].0);
                seen += 1;
            }
        }
        assert!(seen > 50, "{seen}");
    }

    /// Rundblick in Augenhöhe aus der Mitte jedes Orts und von vor jeder Wand:
    /// Zwischen Auge und gemeldetem Möbel liegt nie eine Wand, ein Boden oder
    /// eine Decke. Der Test zählt mit, wie oft dahinter eins läge.
    #[test]
    fn nie_durch_waende() {
        let mut mini = Mini::new();
        let mut eyes = Vec::new();
        for b in &mini.furn.boxes {
            for (_, outward) in OUTWARD {
                for away in [0.6, 1.0, 1.5] {
                    let at = face(b, outward) + outward * away;
                    let floor = f32::from(b.floor) * 3.0;
                    eyes.push(at.with_y(floor + EYE_HEIGHT));
                }
            }
        }
        let mut rays = Vec::new();
        for &eye in &eyes {
            for yaw in 0..24_u8 {
                for pitch in [-70.0_f32, -45.0, -25.0, 0.0, 30.0] {
                    let yaw = Quat::from_rotation_y(f32::from(yaw) * 15_f32.to_radians());
                    let dir = yaw * Quat::from_rotation_x(pitch.to_radians()) * Vec3::NEG_Z;
                    rays.push((eye, Dir3::new(dir).unwrap()));
                }
            }
        }
        let results = mini.cast(rays.clone());
        let (mut named, mut hidden) = (0, 0);
        for ((eye, dir), (hit, found)) in rays.into_iter().zip(results) {
            if let Some(object) = found {
                named += 1;
                let point = hit.unwrap().point - dir * 0.001;
                assert_eq!(mini.walls_between(eye, point), 0, "{object} von {eye}");
            } else if hit.is_some_and(|h| h.point.distance(eye) > 0.0) {
                let end = eye + dir * REACH;
                hidden += usize::from(
                    mini.furn
                        .boxes
                        .iter()
                        .any(|b| segment_hits_box(eye, end, vec3(b.min()), vec3(b.max()))),
                );
            }
        }
        eprintln!("{named} Treffer, {hidden} Strahlen mit einem Möbel hinter der Wand");
        assert!(named > 1_000 && hidden > 1_000, "{named}, {hidden}");
    }

    /// Ein Treffer auf der Wand 3 mm neben einem Möbel ist kein Möbel, obwohl
    /// der Punkt nah genug am Quader liegt.
    #[test]
    fn wand_dicht_neben_dem_moebel() {
        let mut mini = Mini::new();
        let (mut rays, mut points) = (Vec::new(), Vec::new());
        for b in &mini.furn.boxes {
            for (_, outward) in OUTWARD {
                // 3 mm über der Rückseite, von vorn oben gesehen.
                let point = face(b, outward).with_y(b.max().y + 0.003);
                let eye = point - outward * 0.8;
                rays.push((eye, Dir3::new(outward).unwrap()));
                points.push((point, b.object.clone()));
            }
        }
        let mut beside = 0;
        for ((hit, found), (point, object)) in mini.cast(rays).into_iter().zip(points) {
            let Some(hit) = hit.filter(|h| h.point.distance(point) < 0.002) else {
                continue;
            };
            let near = (hit.point * 1000.0).round().as_ivec3().to_array();
            assert!(mini.furn.box_at(near).is_some(), "{object}: nah genug");
            assert_eq!(found, None, "{object}");
            beside += 1;
        }
        assert!(beside > 20, "nur {beside} Möbel dicht an der Wand");
    }

    /// Der Hinweis nennt jedes Möbel beim Namen. Die Zeilen darunter prüft `act_hud`.
    #[test]
    fn hinweis_nennt_das_moebel() {
        let registry = registry();
        for (id, name) in [
            ("bed", "Bett"),
            ("bed_metal", "Metallbett"),
            ("stove", "Herd"),
            ("bakery_counter", "Bäckerei-Theke"),
            ("queue", "Warteschlange"),
        ] {
            assert_eq!(object_name(&registry, id), name);
        }
        for (id, object) in &registry.objects {
            assert_eq!(object_name(&registry, id), object.name);
        }
    }

    /// Was im Fadenkreuz liegt. Punkt und Hinweis im Bild müssen dazu passen.
    fn shown_aim(app: &mut App) -> Aim {
        let aim = app.world().resource::<Aim>().clone();
        let world = app.world_mut();
        let first_person = *world.resource::<ViewMode>() == ViewMode::FirstPerson;
        let mut dots = world.query_filtered::<(&Visibility, &BackgroundColor), With<Crosshair>>();
        let (dot, color) = dots.single(world).unwrap();
        assert_eq!(*dot, shown(first_person), "Punkt");
        let bright = color.0 == DOT_HIT;
        assert_eq!(bright, aim != Aim::Nothing, "Farbe des Punkts");
        let mut hints = world.query_filtered::<(&Visibility, &Text), With<AimHint>>();
        let (hint, name) = hints.single(world).unwrap();
        assert_eq!(*hint, shown(aim != Aim::Nothing), "Hinweis");
        if aim != Aim::Nothing {
            let text = name.0.clone();
            let registry = &world.resource::<Content>().registry;
            let want = match &aim {
                Aim::Object(object_type) => object_name(registry, object_type).to_owned(),
                Aim::Door { open, .. } => act_text::door(*open),
                _ => "Abgeschlossen".to_owned(),
            };
            assert_eq!(text, want);
        }
        aim
    }

    /// Im laufenden Spiel: Der Hinweis kommt mit dem Blick aufs Bett, bleibt bei
    /// Pause und Zeitraffer, folgt der Drehung und endet im Beobachter.
    #[test]
    fn nur_in_first_person() {
        let mut app = drawn_app();
        let furn = app.world().resource::<Furniture>().0.clone();
        let bed = furn.boxes.iter().find(|b| b.object == "a_flat_2_bed");
        let bed = bed.expect("Bett der Bruchbude").clone();
        let (_, outward) = OUTWARD
            .into_iter()
            .find(|(side, _)| *side == bed.front)
            .unwrap();
        // Vor dem Fußende, Blick hinunter aufs Bett.
        let foot = face(&bed, outward).with_y(0.0) + outward * 0.6;
        let yaw = outward.x.atan2(outward.z).to_degrees();
        let set = |app: &mut App, yaw: f32| {
            let mut p = app.world_mut().resource_mut::<Player>();
            p.walk = WalkState::at(foot);
            (p.prev, p.yaw, p.pitch) = (foot, yaw, -45.0);
            frames(app, 3);
        };
        let on_bed = Aim::Object("bed_metal".into());
        set(&mut app, yaw);
        assert_eq!(shown_aim(&mut app), Aim::Nothing, "Beobachter");
        tap(&mut app, KeyCode::Tab);
        set(&mut app, yaw);
        assert_eq!(shown_aim(&mut app), on_bed);
        for code in [KeyCode::Space, KeyCode::Digit3] {
            tap(&mut app, code);
            set(&mut app, yaw + 180.0);
            assert_ne!(shown_aim(&mut app), on_bed, "umgedreht, {code:?}");
            set(&mut app, yaw);
            assert_eq!(shown_aim(&mut app), on_bed, "{code:?}");
        }
        // Auch wenn die Beobachterkamera genau dort steht.
        let mut cams = app.world_mut().query::<(&mut Transform, &mut FlyCam)>();
        let eye = *cams.single(app.world()).unwrap().0;
        tap(&mut app, KeyCode::Tab);
        let there = CamPoint::looking(eye.translation, eye.translation + *eye.forward());
        *cams.single_mut(app.world_mut()).unwrap().1 = FlyCam::new(&there);
        *cams.single_mut(app.world_mut()).unwrap().0 = eye;
        app.update();
        let now = *cams.single(app.world()).unwrap().0;
        assert!(
            now.rotation.angle_between(eye.rotation) < 0.01 && now.translation == eye.translation
        );
        assert_eq!(shown_aim(&mut app), Aim::Nothing, "zurück im Beobachter");
    }

    /// An einer gesperrten Tür steht nur „Abgeschlossen“, auch wenn der Blick auf ihrer
    /// Zarge liegt, und nur bis 2 m. Ohne Sperre hält ihr Blatt den Blick auf, und nach
    /// einem Möbel bleibt keine Zeile stehen.
    #[test]
    fn gesperrte_tuer_meldet_sich() {
        let mut app = player_app();
        let o = door(&app, "a_stairs_0", "a_flat_1_living");
        let furn = app.world().resource::<Furniture>().0.clone();
        let bed = furn.boxes.iter().find(|b| b.object == "a_flat_2_bed");
        let bed = (vec3(bed.unwrap().min()) + vec3(bed.unwrap().max())) / 2.0;
        tap(&mut app, KeyCode::Tab);
        let look = |app: &mut App, foot: Vec3, goal: Vec3| {
            let dir = goal - foot - Vec3::Y * EYE_HEIGHT;
            let mut p = app.world_mut().resource_mut::<Player>();
            p.walk = WalkState::at(foot);
            (p.prev, p.yaw) = (foot, (-dir.x).atan2(-dir.z).to_degrees());
            p.pitch = dir.y.atan2(dir.xz().length()).to_degrees();
            frames(app, 3);
            shown_aim(app)
        };
        let shut = Aim::Locked(o.portal);
        let at = |depth: f32, along: f32| beside(&o, o.a, depth, along);
        assert_eq!(
            (o.a_key.as_str(), o.b_key.as_str()),
            ("a_flat_1_living", "a_stairs_0")
        );
        let hall = |depth: f32| beside(&o, o.b, depth, 0.0);
        let goal = |along: f32, up: f32| at(0.0, along) + Vec3::Y * up;
        assert_eq!(look(&mut app, hall(1.2), goal(0.0, 1.0)), shut);
        // Zarge: neben dem Blatt und darüber. Sie steht 1 cm vor der Fläche, ohne die
        // Ausnahme hielte sie den Blick auf.
        let occluders = app.world().resource::<Occluders>().clone();
        for (along, up) in [(0.475, 1.0), (-0.475, 1.0), (0.0, 2.075)] {
            let eye = hall(1.2) + Vec3::Y * EYE_HEIGHT;
            let front = beside(&o, o.b, 0.105, along) + Vec3::Y * up;
            let to = eye + (front - eye) * 1.2;
            let name = format!("{along}, {up}");
            assert!(occluders.door_between(eye, front, None), "{name}");
            assert!(!occluders.door_between(eye, to, Some(o.portal)), "{name}");
            assert!(
                occluders.door_between(eye, to, Some(o.portal + 1)),
                "{name}"
            );
            assert_eq!(look(&mut app, hall(1.2), to), shut, "{name}");
        }
        assert_eq!(
            look(&mut app, hall(2.2), goal(0.0, 1.65)),
            Aim::Nothing,
            "zu weit"
        );
        // Auf und ab vor dem Bett der Bruchbude und zurück zur Tür.
        let beside_bed = bed.with_y(0.0) + Vec3::X * 0.9;
        assert_eq!(
            look(&mut app, beside_bed, bed),
            Aim::Object("bed_metal".into())
        );
        assert_eq!(look(&mut app, hall(1.2), goal(0.0, 1.0)), shut);
        set_active(&mut app, false);
        frames(&mut app, 2);
        assert_eq!(
            look(&mut app, hall(1.2), goal(0.0, 1.0)),
            Aim::Nothing,
            "ohne Sperre"
        );
        set_active(&mut app, true);
        frames(&mut app, 2);
        assert_eq!(look(&mut app, hall(1.2), goal(0.0, 1.0)), shut);
        // Von innen ist sie nur zu.
        assert_eq!(
            look(&mut app, at(1.2, 0.0), goal(0.0, 1.0)),
            Aim::Door {
                portal: o.portal,
                open: false
            },
            "von innen"
        );
    }

    /// Ein Türblatt hält den Blick auf, wo es steht, zu wie offen. Durch die offene
    /// Tür sieht man daran vorbei. Geprüft am Bad: Die Dusche liegt hinter dem
    /// offenen Blatt, die Toilette frei daneben.
    #[test]
    fn nicht_durch_tuerblaetter() {
        let reg = registry();
        let mut mini = Mini::new();
        let o = mini.gb.openings.iter().find(|o| {
            [&o.a_key, &o.b_key].map(String::as_str) == ["a_flat_1_living", "a_flat_1_bath"]
        });
        let o = o.unwrap().clone();
        let c = vec3(o.center());
        let bounds = |object: &str| {
            let b = mini.furn.boxes.iter().find(|b| b.object == object).unwrap();
            (vec3(b.min()), vec3(b.max()))
        };
        let (min, max) = bounds("a_flat_1_shower");
        // Das Bad liegt südlich der Wand, die Dusche westlich der Tür und das Band
        // auf derselben Seite. Er steht im Wohnraum und sieht schräg hinein.
        assert!(o.edge.axis == WallAxis::AlongX && min.z > c.z && max.x < c.x);
        let shower = Vec3::new(max.x - 0.1, c.y + EYE_HEIGHT, (min.z + max.z) / 2.0);
        let (min, max) = bounds("a_flat_1_toilet");
        let toilet = Vec3::new(min.x + 0.1, max.y - 0.05, min.z);
        let (outside, inside) = (Vec3::new(0.35, 0.0, -0.95), Vec3::new(0.35, 0.0, -0.8));
        let close = Vec3::new(-0.1, 0.0, -0.2);

        // Ohne Türblätter lägen beide im Blick.
        let ray = |foot: Vec3, goal: Vec3| {
            let eye = c + foot + Vec3::Y * EYE_HEIGHT;
            (eye, Dir3::new(goal - eye).unwrap())
        };
        let rays = [(outside, shower), (inside, shower), (close, toilet)];
        let seen = mini.cast(rays.map(|(foot, goal)| ray(foot, goal)).to_vec());
        let seen = seen.into_iter().map(|(_, object)| object.unwrap());
        assert_eq!(
            seen.collect::<Vec<_>>(),
            ["a_flat_1_shower", "a_flat_1_shower", "a_flat_1_toilet"]
        );

        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let doors = Doors::new(def.unwrap(), layout.unwrap(), &mini.gb);
        let mut app = view_app_with(60.0, true, true, |app| {
            app.insert_resource(Furniture(mini.furn.clone()))
                .insert_resource(doors)
                .add_plugins((AimPlugin, DoorsPlugin));
        });
        let mut look = |foot: Vec3, goal: Vec3, n: usize| {
            let dir = ray(foot, goal).1;
            for _ in 0..n {
                let mut p = app.world_mut().resource_mut::<Player>();
                p.walk = WalkState::at(c + foot);
                (p.prev, p.yaw) = (c + foot, (-dir.x).atan2(-dir.z).to_degrees());
                p.pitch = dir.y.asin().to_degrees();
                app.update();
            }
            app.world().resource::<Aim>().clone()
        };
        let free = Aim::Object("toilet".into());
        assert_eq!(look(outside, shower, 10), Aim::Nothing, "zu");
        assert_eq!(look(close, toilet, 1), Aim::Nothing, "noch fast zu");
        assert_eq!(look(close, toilet, 20), free, "offen, am Blatt vorbei");
        assert_eq!(look(inside, shower, 1), Aim::Nothing, "offen, Blatt davor");
        assert_eq!(look(close, toilet, 1), free);
        assert_eq!(look(outside, shower, 150), Aim::Nothing, "wieder zu");
    }
}
