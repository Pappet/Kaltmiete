//! Lose Gegenstände (Issue #127, Notiz 0089): Flaschen auf dem Gehweg, Leergut in der Wohnung.
//!
//! Jeder Posten an `ItemLocation::Loose` steht an seiner Pose auf dem Boden seines Raums, als
//! Modell der Ware oder ohne GLB als Quader. [`sync`] gleicht jedes Bild mit der Simulation ab.
//! Deshalb stimmt es nach dem Laden, bei jedem Tempo und in Aufnahmen von selbst, und wie genau
//! die Bewohner drumherum gerechnet werden (LOD), ist gleich.
//!
//! **Viele gleiche** teilen sich ein Mesh je Ware, Oberfläche und Raumlicht und ein Material je
//! Oberfläche; Bevy zeichnet sie zusammen. Draußen ist das Licht überall dasselbe, dort reicht
//! also ein Satz für alle Straßen und Höfe. Das Licht läuft von oben nach unten wie bei runden
//! Körpern ([`LightMap::body_mesh`]), denn ein gemeinsames Mesh weiß nicht, wie das einzelne
//! Stück gedreht ist.
//!
//! **Was der Spieler ablegt,** fällt aus seiner Hand an seine Stelle ([`fall`]), nur im Bild:
//! In der Simulation liegt es sofort dort.
//!
//! Einen Körper haben sie nicht, man geht durch sie hindurch. Das Fadenkreuz fragt
//! [`LooseItems::ahead`]. Schatten wirft nur, was nicht in die Tasche passt.

use std::collections::BTreeMap;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_content::{ItemSize, Registry};
use city_core::{ItemId, PlaceId};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_materials::Shared;
use city_sim::goods::LoosePose;
use city_sim::{ItemLocation, Items};

use crate::aim;
use crate::bridge::{BridgeSet, Content, Sim};
use crate::carry::{self, Palms};
use crate::furniture::{self, FurnitureItem, FurnitureView};
use crate::graybox::{ViewCut, segment_enters_box};
use crate::light::LightMap;
use crate::models::{ModelSet, Paints};

/// Farbe der Quader ohne Modell.
const COLOR: Color = Color::srgb(0.36, 0.52, 0.34);
/// So weit daneben trifft das Fadenkreuz noch (Meter). Eine Flasche ist 7 cm breit; aus zwei
/// Metern wäre sie sonst nur mit Mühe zu treffen. Vorläufig, Frage an Peter.
const AIM_MARGIN: f32 = 0.04;
/// So lange fällt Abgelegtes (Echtsekunden). Vorläufig, Frage an Peter.
const FALL_SECONDS: f32 = 0.3;

/// Breite, Höhe und Tiefe des Quaders ohne Modell (Meter).
fn plain_size(size: Option<ItemSize>) -> Vec3 {
    match size {
        None | Some(ItemSize::Small) => Vec3::new(0.07, 0.20, 0.07),
        Some(ItemSize::Medium) => Vec3::new(0.10, 0.26, 0.10),
        Some(ItemSize::Large) => Vec3::new(0.42, 0.22, 0.24),
        Some(ItemSize::Bulky) => Vec3::new(0.40, 0.26, 0.30),
    }
}

/// Hüllquader ohne Modell, der Fußpunkt im Ursprung.
pub fn plain_hull(size: Option<ItemSize>) -> [Vec3; 2] {
    let size = plain_size(size);
    let half = (size / 2.0).with_y(0.0);
    [-half, half.with_y(size.y)]
}

/// So weit reicht ein Hüllquader vom Fußpunkt zur Seite.
pub fn radius([min, max]: [Vec3; 2]) -> f32 {
    let reach = min.abs().max(max.abs());
    reach.x.max(reach.z)
}

/// Lage in der Welt: auf dem Boden des Stockwerks, gedreht wie `PoseDef::rot`.
pub fn stand(pose: LoosePose, floor: i8) -> Transform {
    let meters = |cm: i32| mm_to_meters(cm * 10);
    let y = mm_to_meters(floor_elevation_mm(floor));
    Transform::from_xyz(meters(pose.x_cm), y, meters(pose.y_cm))
        .with_rotation(Quat::from_rotation_y(f32::from(pose.yaw_deg).to_radians()))
}

/// Ein Gegenstand im Bild.
#[derive(Debug)]
struct Shown {
    good: String,
    room: PlaceId,
    pose: LoosePose,
    at: Transform,
    /// Kleinste und größte Ecke um seinen Fußpunkt, vor der Drehung.
    hull: [Vec3; 2],
    parts: Vec<Entity>,
    fall: Option<Fall>,
}

/// Unterwegs aus der Hand an seine Stelle.
#[derive(Clone, Copy, Debug)]
struct Fall {
    from: Transform,
    age: f32,
}

impl Fall {
    /// Lage auf dem Weg nach `to`: gleichmäßig zur Seite, immer schneller nach unten.
    fn at(&self, to: &Transform) -> Transform {
        let t = (self.age / FALL_SECONDS).clamp(0.0, 1.0);
        let way = to.translation - self.from.translation;
        let along = Vec3::new(way.x * t, way.y * t * t, way.z * t);
        Transform::from_translation(self.from.translation + along)
            .with_rotation(self.from.rotation.slerp(to.rotation, t))
    }
}

/// Was lose zu sehen ist.
#[derive(Resource, Debug, Default)]
pub struct LooseItems(BTreeMap<ItemId, Shown>);

impl LooseItems {
    /// Der Gegenstand, den ein Strahl vor `limit` (Meter) trifft oder um höchstens
    /// [`AIM_MARGIN`] verfehlt, mit Ware und Entfernung; von mehreren der nächste.
    pub fn ahead(&self, eye: Vec3, dir: Dir3, limit: f32) -> Option<(ItemId, &str, f32)> {
        let near = self.0.iter().filter_map(|(&id, item)| {
            let back = item.at.rotation.inverse();
            let (from, along) = (back * (eye - item.at.translation), back * *dir);
            let [min, max] = item.hull;
            // So weit vorn kommt der Strahl seiner Mitte am nächsten. Steckt er in einem Möbel,
            // liegt das dahinter: Dann zählt das Möbel.
            let middle = (min.midpoint(max) - from).dot(along);
            let to = from + along * limit;
            let hit = |by: f32| segment_enters_box(from, to, min - by, max + by);
            let hit = hit(0.0).or_else(|| hit(AIM_MARGIN).filter(|_| middle <= limit))?;
            Some((id, item.good.as_str(), hit * limit))
        });
        near.min_by(|a, b| a.2.total_cmp(&b.2))
    }

    /// Wo Gegenstände liegen, auf dem Boden, und wie weit sie zur Seite reichen.
    pub fn spots(&self, room: PlaceId) -> impl Iterator<Item = (Vec3, f32)> {
        let here = self.0.values().filter(move |s| s.room == room);
        here.map(|s| (s.at.translation, radius(s.hull)))
    }

    /// Ware, Raum und Lage je Stück, für den Vergleich in Tests.
    #[cfg(test)]
    pub(crate) fn digest(&self) -> Vec<String> {
        let line = |(id, s): (&ItemId, &Shown)| format!("{id} {} {:?} {:?}", s.good, s.room, s.at);
        self.0.iter().map(line).collect()
    }
}

/// Mesh und Material einer Oberfläche, und wie sie altert.
pub type Part = (Handle<Mesh>, Handle<StandardMaterial>, Shared);

/// Wie eine Ware aussieht.
#[derive(Debug)]
struct Look {
    hull: [Vec3; 2],
    casts_shadow: bool,
    /// Das Mesh noch ohne Licht.
    bare: Vec<(Mesh, Handle<StandardMaterial>, Shared)>,
    /// Im Licht eines Raums, angelegt beim ersten Mal.
    lit: BTreeMap<Option<PlaceId>, Vec<Part>>,
}

/// Meshes und Materialien aller Waren, angelegt, wenn die erste zu sehen ist.
#[derive(Resource, Default)]
pub struct GoodsLook {
    plain: Option<Handle<StandardMaterial>>,
    paints: Paints,
    of: BTreeMap<String, Look>,
}

/// Woraus [`GoodsLook`] neue Meshes macht.
pub struct Source<'a> {
    pub registry: &'a Registry,
    pub models: Option<&'a ModelSet>,
    pub light: &'a LightMap,
    pub meshes: &'a mut Assets<Mesh>,
    pub materials: &'a mut Assets<StandardMaterial>,
}

impl GoodsLook {
    /// Alle Teile einer Ware im Licht von `room`, der Fußpunkt im Ursprung.
    pub fn parts(&mut self, good: &str, room: Option<PlaceId>, source: &mut Source) -> &[Part] {
        let room = source.light.room(room);
        self.of(good, source).lit(room, source)
    }

    fn of(&mut self, good: &str, source: &mut Source) -> &mut Look {
        if !self.of.contains_key(good) {
            let look = self.build(good, source);
            self.of.insert(good.to_owned(), look);
        }
        self.of.get_mut(good).expect("gerade angelegt")
    }

    fn build(&mut self, good: &str, source: &mut Source) -> Look {
        let size = source.registry.goods.get(good).and_then(|g| g.size);
        let (hull, bare) = match source.models.and_then(|m| m.good(good)) {
            Some(model) => {
                // Das Licht kommt je Raum dazu.
                let parts = model.copies(0, &[Vec3::ZERO], |_| [0.0; 2]).into_iter();
                let paint = |(surface, name, mesh)| {
                    let paint = self.paints.of(&surface, source.materials, source.light);
                    (mesh, paint, name)
                };
                (model.hull(), parts.map(paint).collect())
            }
            None => {
                let plain = self.plain.get_or_insert_with(|| {
                    source.materials.add(source.light.lit(StandardMaterial {
                        base_color: COLOR,
                        perceptual_roughness: 0.7,
                        ..default()
                    }))
                });
                let hull = plain_hull(size);
                let size = plain_size(size);
                let mesh =
                    Mesh::from(Cuboid::from_size(size)).translated_by(Vec3::Y * size.y / 2.0);
                (hull, vec![(mesh, plain.clone(), Shared::default())])
            }
        };
        Look {
            hull,
            casts_shadow: matches!(size, Some(ItemSize::Large | ItemSize::Bulky)),
            bare,
            lit: BTreeMap::new(),
        }
    }
}

impl Look {
    fn lit(&mut self, room: Option<PlaceId>, source: &mut Source) -> &[Part] {
        let [min, max] = self.hull;
        let bare = self.bare.iter();
        self.lit.entry(room).or_insert_with(|| {
            bare.map(|(mesh, paint, name)| {
                let mesh = source.light.body_mesh(mesh.clone(), [min.y, max.y], room);
                (source.meshes.add(mesh), paint.clone(), name.clone())
            })
            .collect()
        })
    }
}

pub struct LoosePlugin;

impl Plugin for LoosePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LooseItems>()
            .init_resource::<GoodsLook>()
            .add_systems(
                Update,
                (sync, fall)
                    .chain()
                    .after(BridgeSet::Scene)
                    .before(carry::remember)
                    .before(aim::aim)
                    .before(furniture::apply_view),
            );
    }
}

/// Zeigt genau, was die Simulation lose liegen hat. Was sich nicht geändert hat, bleibt stehen.
#[allow(clippy::too_many_arguments)]
fn sync(
    mut commands: Commands,
    (sim, content): (Res<Sim>, Res<Content>),
    (view, cut): (Res<FurnitureView>, Res<ViewCut>),
    (light, models): (Res<LightMap>, Option<Res<ModelSet>>),
    (mut shown, mut looks): (ResMut<LooseItems>, ResMut<GoodsLook>),
    palms: Option<Res<Palms>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some((_, plan)) = content.plan() else {
        return;
    };
    let mut source = Source {
        registry: &content.registry,
        models: models.as_deref(),
        light: &light,
        meshes: &mut meshes,
        materials: &mut materials,
    };
    let items = sim.0.world().resource::<Items>();
    let mut old = std::mem::take(&mut shown.0);
    for (room, _) in items.loose_rooms() {
        // Ohne Eintrag liegt er in einem Viertel, das nicht zu sehen ist.
        let Some(meta) = plan.place_meta(room) else {
            continue;
        };
        for (id, item) in items.loose_in(room) {
            let ItemLocation::Loose { pose, .. } = item.location else {
                continue;
            };
            if let Some(last) = old.remove(&id) {
                if (last.room, last.pose) == (room, pose) && last.good == item.good {
                    shown.0.insert(id, last);
                    continue;
                }
                old.insert(id, last);
            }
            let look = looks.of(&item.good, &mut source);
            let (at, hull, casts_shadow) = (stand(pose, meta.floor), look.hull, look.casts_shadow);
            let level = FurnitureItem {
                building: meta.building_id.clone(),
                floor: meta.floor,
                marker: false,
            };
            let parts = look.lit(light.room(Some(room)), &mut source).iter();
            let parts = parts.map(|(mesh, paint, name)| {
                let mut part = commands.spawn((
                    Name::new(format!("lose {id}")),
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(paint.clone()),
                    name.clone(),
                    at,
                    view.visibility(&cut, &level),
                    level.clone(),
                ));
                if !casts_shadow {
                    part.insert(NotShadowCaster);
                }
                part.id()
            });
            let now = Shown {
                good: item.good.clone(),
                room,
                pose,
                at,
                hull,
                parts: parts.collect(),
                fall: palms
                    .as_ref()
                    .and_then(|p| p.of(id))
                    .map(|from| Fall { from, age: 0.0 }),
            };
            shown.0.insert(id, now);
        }
    }
    for part in old.into_values().flat_map(|gone| gone.parts) {
        commands.entity(part).despawn();
    }
}

/// Bewegt, was noch fällt.
fn fall(
    time: Res<Time<Real>>,
    mut shown: ResMut<LooseItems>,
    mut parts: Query<&mut Transform, With<Mesh3d>>,
) {
    for item in shown.0.values_mut() {
        let Some(falling) = &mut item.fall else {
            continue;
        };
        falling.age += time.delta_secs();
        let at = match falling.age < FALL_SECONDS {
            true => falling.at(&item.at),
            false => item.at,
        };
        if falling.age >= FALL_SECONDS {
            item.fall = None;
        }
        for &part in &item.parts {
            if let Ok(mut part) = parts.get_mut(part) {
                part.set_if_neq(at);
            }
        }
    }
}

/// Nach dem Laden fällt nichts mehr aus dem alten Spiel.
pub fn restart(world: &mut World) {
    let old = world.get_resource_mut::<LooseItems>();
    let old = old
        .map(|mut l| std::mem::take(&mut l.0))
        .unwrap_or_default();
    for part in old.into_values().flat_map(|gone| gone.parts) {
        world.despawn(part);
    }
}

#[cfg(test)]
pub(crate) mod tests;
