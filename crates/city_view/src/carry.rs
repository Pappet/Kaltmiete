//! Was der Spieler trägt (Issue #177 Teil B, Notiz 0089): Tasche, Griffe, Vorschau der
//! Ablagestelle und was er vor der Kamera in der Hand hält.
//!
//! | Taste | Wirkung |
//! | --- | --- |
//! | `E`, `Q` | am losen Gegenstand aufheben, in der Tasche die gewählte Zeile (`act`) |
//! | `I` | Tasche auf und zu |
//! | `C` | nächster Gegenstand in der Tasche |
//! | `V` | legt den gewählten ab; gehalten zeigt sie erst, wo |
//!
//! Entschieden wird nichts: Ob ein Griff geht und wo etwas landet, sagt
//! `SimWorld::player_item_option`, und nur danach wird gefragt, was gerade zu sehen ist. Gesendet
//! wird `UseItem` über [`Clockwork::acts`].
//!
//! Die Kiste des Kistenjobs zeigt weiter `gig_crates`.
//!
//! Das Plugin gehört nur in Läufe mit Spieler.

use std::collections::BTreeMap;

use bevy::app::RunFixedMainLoop;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_content::{GIG_CRATE_TAG, ItemSize, Registry, SERVING_TAG};
use city_core::{Intent, ItemAction, ItemId, Money, ObjectId, PlaceId};
use city_physics::prelude::{SpatialQuery, first_hit};
use city_sim::goods::GoodsError;
use city_sim::goods::loose::container_of;
use city_sim::{
    CarrySlot, GoodsCatalog, InteractionError, ItemLocation, ItemStatus, Items, LoosePose, SimWorld,
};

use crate::act::{self, Doing, NOTE_SECONDS, Note, Offer};
use crate::act_text::{self, Row};
use crate::aim;
use crate::autopilot;
use crate::bridge::{BridgeSet, Clockwork, Content, Sim};
use crate::camera::FlyCam;
use crate::camera::{ViewWindow, unfocused};
use crate::gig_crates;
use crate::intent_log::ViewPose;
use crate::light::LightMap;
use crate::loose::{self, GoodsLook, LooseItems, Source};
use crate::models::ModelSet;
use crate::player::{self, EYE_HEIGHT, Player, ViewMode, first_person, toggle};
use crate::shots::Grip;

/// So weit und so nah legt er etwas ab, waagerecht vom Fuß (Meter). Die Simulation erlaubt 2 m.
/// Vorläufig, Frage an Peter.
const DROP_FAR: f32 = 1.6;
const DROP_NEAR: f32 = 0.35;
/// So viel Luft bleibt zu dem, was schon liegt (Meter), und in solchen Schritten rückt die
/// Stelle daneben.
const DROP_GAP: f32 = 0.04;
const DROP_STEP: f32 = 0.14;
/// Farbe der Vorschau.
const GHOST: Color = Color::srgba(0.75, 0.95, 1.0, 0.45);

pub const PICK_UP: &str = "item.pick_up";
pub const PUT_DOWN: &str = "item.put_down";
pub const DISCARD: &str = "item.discard";
pub const STOW: &str = "item.stow";
pub const CONSUME: &str = "item.consume";
pub const PUT_INTO: &str = "item.put_into";

/// Ein getragener Posten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub id: ItemId,
    pub good: String,
    pub qty: u32,
    pub slot: CarrySlot,
    pub unpaid: bool,
}

/// Was er trägt: erst die Hände, die rechte zuerst, dann die Tasche, darin nach ID.
pub fn carried(sim: &SimWorld) -> Vec<Held> {
    let Some(player) = sim.player() else {
        return Vec::new();
    };
    let items = sim.world().resource::<Items>().carried_by(player);
    let mut all: Vec<Held> = items
        .filter_map(|(id, item)| {
            let ItemLocation::Carried { slot, .. } = item.location else {
                return None;
            };
            Some(Held {
                id,
                good: item.good.clone(),
                qty: item.qty,
                slot,
                unpaid: matches!(item.status, ItemStatus::Unpaid { .. }),
            })
        })
        .collect();
    all.sort_by_key(|held| (order(held.slot), held.id));
    all
}

fn order(slot: CarrySlot) -> u8 {
    match slot {
        CarrySlot::BothHands => 0,
        CarrySlot::RightHand => 1,
        CarrySlot::LeftHand => 2,
        CarrySlot::Bag => 3,
    }
}

/// Die Tasche: ob sie offen ist und was darin gewählt ist.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Bag {
    pub open: bool,
    /// Mit `C` gewählt. Trägt er es nicht mehr, gilt wieder der erste.
    picked: Option<ItemId>,
}

impl Bag {
    /// Der Gegenstand, dem `V` und die Zeilen der Tasche gelten.
    pub fn chosen(&self, sim: &SimWorld) -> Option<Held> {
        let all = carried(sim);
        let picked = all.iter().position(|held| Some(held.id) == self.picked);
        all.into_iter().nth(picked.unwrap_or(0))
    }

    /// Wählt den nächsten, nach dem letzten den ersten.
    fn next(&mut self, sim: &SimWorld) {
        let all = carried(sim);
        let now = self.chosen(sim).map(|held| held.id);
        let at = all.iter().position(|held| Some(held.id) == now);
        let next = at.map_or(0, |i| (i + 1) % all.len());
        self.picked = all.get(next).map(|held| held.id);
    }
}

/// Wo etwas hinkäme.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Drop {
    /// `V` ist gedrückt.
    held: bool,
    /// Stelle auf dem Boden und Drehung, nach dem Blick dieses Bilds. Nur, solange sie
    /// jemand braucht.
    pub want: Option<(Vec3, f32)>,
}

/// Stellen vor der Kamera, aus denen Getragenes fällt, Stand des letzten Bilds.
#[derive(Resource, Clone, Debug, Default)]
pub struct Palms(BTreeMap<ItemId, Transform>);

impl Palms {
    pub fn of(&self, item: ItemId) -> Option<Transform> {
        self.0.get(&item).copied()
    }
}

/// Fragt die Simulation nach Griffen.
pub struct Reach<'a> {
    pub sim: &'a SimWorld,
    pub registry: &'a Registry,
    /// Über 1× kennt sie seinen Standort nicht genau. Mit dem Griff geht die Pose hinaus, dann
    /// entscheidet sie.
    pub stale: bool,
}

impl Reach<'_> {
    fn blocked(&self, item: ItemId, action: ItemAction) -> Option<InteractionError> {
        let error = self.sim.player_item_option(item, action).err();
        error.filter(|e| !(self.stale && *e == InteractionError::OutOfReach))
    }

    fn row(&self, id: &str, name: &str, item: ItemId, action: ItemAction) -> Row {
        let blocked = self.blocked(item, action);
        Row {
            id: id.to_owned(),
            name: name.to_owned(),
            price: Money::ZERO,
            ticks: (0, 0),
            blocked: blocked.map(|e| act_text::grip_blocked(&e, self.sim.now())),
            does: Some((item, action)),
        }
    }

    /// Zeile am losen Gegenstand.
    pub fn pick_up(&self, item: ItemId) -> Row {
        self.row(PICK_UP, "Aufheben", item, ItemAction::PickUp)
    }

    /// Zeilen in der offenen Tasche: was mit `held` einen Sinn hat, auch wenn es gerade nicht
    /// geht. `spot` ist die Stelle vor ihm.
    pub fn in_bag(&self, held: &Held, spot: Option<(Vec3, f32)>) -> Vec<Row> {
        let good = self.registry.goods.get(&held.good);
        let size = good.and_then(|g| g.size);
        // Portionsware und die Kiste eines Jobs legt niemand hin.
        let Some(size) = size.filter(|_| !is_crate(self.registry, &held.good)) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        if let Some((position, yaw)) = spot {
            let put = ItemAction::PutDown {
                position: sim_vec(position),
                yaw,
            };
            rows.push(self.row(PUT_DOWN, "Ablegen", held.id, put));
        }
        if matches!(size, ItemSize::Small | ItemSize::Medium) {
            let name = match held.slot {
                CarrySlot::Bag => "In die Hand nehmen",
                _ => "In die Tasche stecken",
            };
            rows.push(self.row(STOW, name, held.id, ItemAction::Stow));
        }
        let has = |tag: &str| good.is_some_and(|g| g.tags.iter().any(|t| t == tag));
        let verb = match (has("drink"), has("food")) {
            (true, _) => Some("Trinken"),
            (_, true) => Some("Essen"),
            _ => None,
        };
        rows.extend(verb.map(|verb| self.row(CONSUME, verb, held.id, ItemAction::Consume)));
        if let Some((position, yaw)) = spot {
            let away = ItemAction::Discard {
                position: sim_vec(position),
                yaw,
            };
            rows.push(self.row(DISCARD, "Wegwerfen", held.id, away));
        }
        rows
    }

    /// Zeile an einem öffentlichen Behälter: den gewählten Gegenstand hinein, wenn er so etwas
    /// nimmt.
    pub fn at_container(&self, held: &Held, container: ObjectId) -> Option<Row> {
        let (_, def) = container_of(self.sim.world(), container)?;
        if !def.public || is_crate(self.registry, &held.good) {
            return None;
        }
        let into = ItemAction::PutInto { container };
        if let Some(InteractionError::Goods(GoodsError::ContainerRejects { .. })) =
            self.blocked(held.id, into)
        {
            return None;
        }
        let name = act_text::put_into(self.registry, &held.good);
        Some(self.row(PUT_INTO, &name, held.id, into))
    }
}

fn has_tag(registry: &Registry, good: &str, tag: &str) -> bool {
    let good = registry.goods.get(good);
    good.is_some_and(|g| g.tags.iter().any(|t| t == tag))
}

fn is_crate(registry: &Registry, good: &str) -> bool {
    has_tag(registry, good, GIG_CRATE_TAG)
}

/// Glas oder Teller vom Tresen trägt er vor sich her, obwohl es für die Simulation in der Tasche
/// steckt (Notiz 0108): das erste, in einer freien Hand.
fn serving(all: &[Held], registry: &Registry) -> Option<Held> {
    let taken = |slot| {
        let in_use = |h: &Held| h.slot == slot || h.slot == CarrySlot::BothHands;
        all.iter().any(in_use)
    };
    let mut hands = [CarrySlot::RightHand, CarrySlot::LeftHand].into_iter();
    let slot = hands.find(|&slot| !taken(slot))?;
    let first = (all.iter()).find(|h| has_tag(registry, &h.good, SERVING_TAG))?;
    let held = Held {
        slot,
        qty: 1,
        ..first.clone()
    };
    Some(held)
}

fn sim_vec(v: Vec3) -> city_core::Vec3 {
    city_core::Vec3::new(v.x, v.y, v.z)
}

/// Stelle auf dem Boden, auf die er sieht: höchstens [`DROP_FAR`] vor dem Fuß, und nicht weiter
/// als bis `hit`, wo der Blick auf Wand, Möbel oder Boden trifft. Sieht er vor seine Füße, liegt
/// es [`DROP_NEAR`] davor.
pub fn floor_spot(foot: Vec3, dir: Dir3, hit: Option<Vec3>) -> Vec3 {
    let flat = dir.with_y(0.0);
    let ahead = flat.normalize_or(Vec3::NEG_Z);
    let away = hit.map_or(DROP_FAR, |hit| (hit - foot).with_y(0.0).length());
    let down = -dir.y;
    // Der Boden selbst zählt auch ohne Kollider.
    let floor = (down > 1e-3).then(|| EYE_HEIGHT * flat.length() / down);
    let away = floor.map_or(away, |floor| away.min(floor));
    foot + ahead * away.clamp(DROP_NEAR, DROP_FAR)
}

/// `want`, oder die nächste Stelle daneben, an der etwas mit dem Radius `own` frei steht. Was
/// schon liegt, nennt `lying` mit Stelle und Radius. Zwei Flaschen an genau einer Stelle sähen
/// aus wie eine.
pub fn beside(want: Vec3, own: f32, lying: &[(Vec3, f32)]) -> Vec3 {
    let free = |at: &Vec3| {
        let mut near = lying.iter();
        !near.any(|(l, r)| (*l - *at).with_y(0.0).length() < r + own + DROP_GAP - 0.005)
    };
    let rings = (1..=5_u8).flat_map(|ring| {
        (0..8_u8).map(move |i| {
            let turn = Quat::from_rotation_y(f32::from(i) * std::f32::consts::FRAC_PI_4);
            want + turn * Vec3::X * (DROP_STEP * f32::from(ring))
        })
    });
    std::iter::once(want)
        .chain(rings)
        .find(free)
        .unwrap_or(want)
}

/// Ein Griff in einer Aufnahme, vom Auge `eyes` aus.
pub fn posed(what: Grip, eyes: &ViewPose, sim: &SimWorld) -> Result<Intent, String> {
    let foot = eyes.eye - Vec3::Y * EYE_HEIGHT;
    let turn = Quat::from_euler(
        EulerRot::YXZ,
        eyes.yaw_deg.to_radians(),
        eyes.pitch_deg.to_radians(),
        0.0,
    );
    let dir = Dir3::new(turn * Vec3::NEG_Z).map_err(|e| e.to_string())?;
    let spot = floor_spot(foot, dir, None);
    let size = |good: &str| sim.world().resource::<GoodsCatalog>().size(good);
    let reach = |good: &str| loose::radius(loose::plain_hull(size(good)));
    let items = sim.world().resource::<Items>().iter();
    let lying: Vec<_> = items
        .filter_map(|(id, item)| match item.location {
            ItemLocation::Loose { pose, .. } => {
                Some((id, loose::stand(pose, 0).translation, reach(&item.good)))
            }
            _ => None,
        })
        .collect();
    let away = |at: Vec3| (at - spot).with_y(0.0).length();
    let (item, own) = if what == Grip::PickUp {
        let near = lying.iter().min_by(|a, b| away(a.1).total_cmp(&away(b.1)));
        let &(id, at, own) = near.ok_or("nirgends liegt etwas")?;
        if away(at) > 0.5 {
            return Err(format!("dort liegt nichts, das nächste bei {at}"));
        }
        (id, own)
    } else {
        let held = Bag::default().chosen(sim).ok_or("er trägt nichts")?;
        (held.id, reach(&held.good))
    };
    // Wie im Spiel neben das, was dort schon liegt.
    let lying: Vec<_> = lying
        .iter()
        .map(|&(_, at, r)| (at.with_y(foot.y), r))
        .collect();
    let (position, yaw) = (sim_vec(beside(spot, own, &lying)), eyes.yaw_deg);
    let action = match what {
        Grip::PickUp => ItemAction::PickUp,
        Grip::PutDown => ItemAction::PutDown { position, yaw },
        Grip::Discard => ItemAction::Discard { position, yaw },
        Grip::Stow => ItemAction::Stow,
    };
    Ok(Intent::UseItem { item, action })
}

pub struct CarryPlugin;

impl Plugin for CarryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Bag>()
            .init_resource::<Drop>()
            .init_resource::<Palms>()
            .init_resource::<GhostLook>()
            .add_systems(
                RunFixedMainLoop,
                keys.after(toggle)
                    .before(act::keys)
                    .before(player::input)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                (
                    remember.after(BridgeSet::Scene),
                    in_hands.after(BridgeSet::Scene),
                    look_down.after(aim::aim).before(act::offer),
                    ghost.after(act::offer).after(look_down),
                ),
            );
    }
}

/// `I`, `C` und `V`, nur zu Fuß und nicht im Autopilot.
#[allow(clippy::too_many_arguments)]
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    fixed: Res<Time<Fixed>>,
    (sim, content, mode): (Res<Sim>, Res<Content>, Res<ViewMode>),
    (mut bag, mut drop): (ResMut<Bag>, ResMut<Drop>),
    mut clock: ResMut<Clockwork>,
    (mut doing, mut note, mut player): (ResMut<Doing>, ResMut<Note>, ResMut<Player>),
) {
    let free = first_person(mode)
        && !unfocused(&window)
        && !clock.paused
        && !clock.held
        && !autopilot::steers(&sim.0, &clock);
    if !free {
        if drop.held {
            drop.held = false;
        }
        if bag.open && !clock.held && autopilot::steers(&sim.0, &clock) {
            bag.open = false;
        }
        return;
    }
    if keys.just_pressed(KeyCode::KeyI) {
        bag.open = !bag.open;
    }
    if keys.just_pressed(KeyCode::KeyC) && bag.open {
        bag.next(&sim.0);
    }
    if keys.just_pressed(KeyCode::KeyV) && !doing.busy() {
        match bag.chosen(&sim.0) {
            Some(_) => drop.held = true,
            None => note.show(act_text::refused("nichts dabei"), NOTE_SECONDS),
        }
    }
    if !drop.held || !keys.just_released(KeyCode::KeyV) {
        return;
    }
    drop.held = false;
    let Some((held, (position, yaw))) = bag.chosen(&sim.0).zip(drop.want) else {
        return;
    };
    let reach = Reach {
        sim: &sim.0,
        registry: &content.registry,
        stale: clock.scale != city_core::TimeScale::X1,
    };
    let put = ItemAction::PutDown {
        position: sim_vec(position),
        yaw,
    };
    match reach.blocked(held.id, put) {
        Some(error) => {
            let why = act_text::grip_blocked(&error, sim.0.now());
            note.show(act_text::refused(&why), NOTE_SECONDS);
        }
        None => {
            let overstep = fixed.overstep_fraction();
            act::grip(
                (held.id, put),
                overstep,
                &mut clock,
                &mut doing,
                &mut player,
            );
        }
    }
}

/// Die Stelle vor ihm, solange die Tasche offen ist oder er `V` hält.
fn look_down(
    (mode, bag, sim): (Res<ViewMode>, Res<Bag>, Res<Sim>),
    content: Res<Content>,
    query: SpatialQuery,
    cam: Single<&Transform, With<FlyCam>>,
    player: Res<Player>,
    loose: Option<Res<LooseItems>>,
    mut drop: ResMut<Drop>,
) {
    let wanted = *mode == ViewMode::FirstPerson && (bag.open || drop.held);
    let held = bag.chosen(&sim.0).filter(|_| wanted);
    let want = held.map(|held| {
        let size = content.registry.goods.get(&held.good).and_then(|g| g.size);
        let (eye, dir) = (cam.translation, cam.forward());
        let foot = eye - Vec3::Y * EYE_HEIGHT;
        let hit = first_hit(&query, eye, dir, 3.0).map(|hit| hit.point);
        let room = gig_crates::place(&sim.0);
        let lying = loose
            .iter()
            .zip(room)
            .flat_map(|(loose, room)| loose.spots(room));
        let spot = beside(
            floor_spot(foot, dir, hit),
            loose::radius(loose::plain_hull(size)),
            &lying.collect::<Vec<_>>(),
        );
        (spot, player.yaw)
    });
    drop.set_if_neq(Drop { want, ..*drop });
}

/// Lage vor der Kamera, der Fußpunkt des Modells im Ursprung.
fn in_front(slot: CarrySlot, size: Option<ItemSize>) -> Transform {
    let large = matches!(size, Some(ItemSize::Large | ItemSize::Bulky));
    let (down, ahead) = if large {
        (-0.52, -0.72)
    } else {
        (-0.33, -0.52)
    };
    let aside = match slot {
        CarrySlot::BothHands => 0.0,
        CarrySlot::LeftHand => -1.0,
        CarrySlot::RightHand | CarrySlot::Bag => 1.0,
    };
    let aside = aside * if large { 0.36 } else { 0.25 };
    Transform::from_xyz(aside, down, ahead)
}

/// Merkt sich, woher Getragenes fiele. Nur zu Fuß: Von außen gesehen trägt er nichts sichtbar,
/// und in Aufnahmen fällt nichts.
pub fn remember(
    (mode, clock): (Res<ViewMode>, Res<Clockwork>),
    (sim, content): (Res<Sim>, Res<Content>),
    cam: Single<&Transform, With<FlyCam>>,
    mut palms: ResMut<Palms>,
) {
    palms.0.clear();
    if *mode != ViewMode::FirstPerson || clock.held {
        return;
    }
    palms.0.extend(carried(&sim.0).into_iter().map(|held| {
        let size = content.registry.goods.get(&held.good).and_then(|g| g.size);
        (held.id, **cam * in_front(held.slot, size))
    }));
}

/// Was vor der Kamera hängt, im Licht dieses Raums.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct InHand {
    pub held: Held,
    room: Option<PlaceId>,
}

#[allow(clippy::too_many_arguments)]
fn in_hands(
    mut commands: Commands,
    (sim, content, mode): (Res<Sim>, Res<Content>, Res<ViewMode>),
    (light, models): (Res<LightMap>, Option<Res<ModelSet>>),
    mut looks: ResMut<GoodsLook>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    cam: Single<Entity, With<FlyCam>>,
    shown: Query<(Entity, &InHand)>,
) {
    let on_foot = *mode == ViewMode::FirstPerson;
    let room = gig_crates::place(&sim.0);
    let mut held = carried(&sim.0);
    held.extend(serving(&held, &content.registry));
    let held = held.into_iter().filter(|_| on_foot);
    let held = held.filter(|h| h.slot.is_hand() && !is_crate(&content.registry, &h.good));
    let mut now: Vec<InHand> = held.map(|held| InHand { held, room }).collect();
    for (entity, old) in &shown {
        match now.iter().position(|new| new == old) {
            Some(i) => {
                now.swap_remove(i);
            }
            None => commands.entity(entity).despawn(),
        }
    }
    let mut source = Source {
        registry: &content.registry,
        models: models.as_deref(),
        light: &light,
        meshes: &mut meshes,
        materials: &mut materials,
    };
    for hand in now {
        let size = content
            .registry
            .goods
            .get(&hand.held.good)
            .and_then(|g| g.size);
        let at = in_front(hand.held.slot, size);
        let parts = looks.parts(&hand.held.good, room, &mut source).to_vec();
        commands
            .spawn((
                Name::new("in der hand"),
                at,
                Visibility::Inherited,
                hand,
                ChildOf(*cam),
            ))
            .with_children(|hand| {
                for (mesh, paint, name) in parts {
                    hand.spawn((Mesh3d(mesh), MeshMaterial3d(paint), name, NotShadowCaster));
                }
            });
    }
}

/// Material der Vorschau.
#[derive(Resource, Default)]
struct GhostLook(Option<Handle<StandardMaterial>>);

/// Vorschau: So läge der Gegenstand.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ghost {
    good: String,
    pub pose: LoosePose,
}

/// Zeigt, wo der Gegenstand läge, wenn er ihn jetzt ablegte: solange er `V` hält oder in der
/// Tasche „Ablegen“ oder „Wegwerfen“ gewählt ist. Geht es nicht, fehlt sie.
#[allow(clippy::too_many_arguments)]
fn ghost(
    mut commands: Commands,
    (sim, content, doing): (Res<Sim>, Res<Content>, Res<Doing>),
    (bag, drop, offer): (Res<Bag>, Res<Drop>, Res<Offer>),
    (light, models): (Res<LightMap>, Option<Res<ModelSet>>),
    (mut looks, mut paint): (ResMut<GoodsLook>, ResMut<GhostLook>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shown: Query<(Entity, &mut Ghost, &mut Transform)>,
) {
    let now = (|| {
        let held = bag.chosen(&sim.0).filter(|_| !doing.busy())?;
        let action = if drop.held {
            let (position, yaw) = drop.want?;
            ItemAction::PutDown {
                position: sim_vec(position),
                yaw,
            }
        } else {
            let row = offer.row().filter(|_| bag.open)?;
            let lays = [PUT_DOWN, DISCARD].contains(&row.id.as_str());
            row.does.filter(|_| lays)?.1
        };
        let pose = sim.0.player_item_option(held.id, action).ok()??;
        let room = gig_crates::place(&sim.0)?;
        let floor = content.plan()?.1.place_meta(room)?.floor;
        let good = held.good;
        Some((Ghost { good, pose }, loose::stand(pose, floor)))
    })();
    let mut old = shown.iter_mut().next();
    if let (Some((_, ghost, at)), Some((new, stand))) = (&mut old, &now)
        && ghost.good == new.good
    {
        ghost.set_if_neq(new.clone());
        at.set_if_neq(*stand);
        return;
    }
    if let Some((entity, ..)) = old {
        commands.entity(entity).despawn();
    }
    let Some((ghost, stand)) = now else {
        return;
    };
    let material = paint.0.get_or_insert_with(|| {
        materials.add(StandardMaterial {
            base_color: GHOST,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })
    });
    let material = material.clone();
    let mut source = Source {
        registry: &content.registry,
        models: models.as_deref(),
        light: &light,
        meshes: &mut meshes,
        materials: &mut materials,
    };
    let parts = looks.parts(&ghost.good, None, &mut source).to_vec();
    commands
        .spawn((Name::new("vorschau"), stand, Visibility::Inherited, ghost))
        .with_children(|ghost| {
            for (mesh, ..) in parts {
                ghost.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material.clone()),
                    NotShadowCaster,
                ));
            }
        });
}

#[cfg(test)]
mod tests;
