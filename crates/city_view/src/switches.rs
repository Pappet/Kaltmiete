//! Lichtschalter im Bild und im Fadenkreuz (Issue #247, Notiz 0068).
//!
//! Je Raum mit Schalter ein kleiner Kasten neben der Tür (`city_graybox::switches`). Sie
//! stehen fest: Je Gebäude und Stockwerk gibt es ein Mesh wie bei den Zargen, und kein
//! Schalter hat einen Kollider. Ob das Licht brennt, sagt `daylight::Lit`; gedrückt wird in
//! `hands`.

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_core::PlaceId;
use city_graybox::LightSwitch;
use city_graybox::coords::mm_to_meters;
use city_graybox::lit::Facing;
use city_materials::Shared;

use crate::graybox::{Cuboid, GrayPart, Look, ViewCut};
use crate::light::{LightMap, Sides};

/// So weit neben dem Schalter zählt der Blick noch (Meter): Er ist klein.
const PAD: f32 = 0.06;
/// Rand zwischen Platte und Wippe (Meter), und wie weit die Wippe vor der Platte steht.
const RIM: f32 = 0.014;
const RAISED: f32 = 0.004;
/// Dunkler Rand, damit man den Schalter auf der hellen Wand findet.
const PLATE: Color = Color::srgb(0.24, 0.24, 0.26);
const ROCKER: Color = Color::srgb(0.98, 0.98, 0.96);

/// Alle Schalter, nach Ort.
#[derive(Resource, Clone, Debug, Default)]
pub struct Switches(pub Vec<LightSwitch>);

/// Der Schalter im Fadenkreuz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchHit {
    /// Stelle in [`Switches`].
    pub index: usize,
    pub place: PlaceId,
}

fn meters(p: [i32; 3]) -> Vec3 {
    Vec3::from(p.map(mm_to_meters))
}

/// Wo der Strahl in die Box eintritt (Meter ab `eye`). Von innen zählt nicht.
pub fn ray_enters(eye: Vec3, dir: Dir3, min: Vec3, max: Vec3) -> Option<f32> {
    let inverse = dir.recip();
    let (a, b) = ((min - eye) * inverse, (max - eye) * inverse);
    let near = a.min(b).max_element();
    let far = a.max(b).min_element();
    (near <= far && near > 0.0).then_some(near)
}

impl Switches {
    /// Nächster Schalter auf dem Strahl bis `reach` und wie weit er weg ist.
    pub fn hit(&self, eye: Vec3, dir: Dir3, reach: f32) -> Option<(SwitchHit, f32)> {
        let hits = self.0.iter().enumerate().filter_map(|(index, s)| {
            let (min, max) = (meters(s.min_mm) - PAD, meters(s.max_mm) + PAD);
            let at = ray_enters(eye, dir, min, max).filter(|&t| t <= reach)?;
            // Von hinten, durch die Wand, sieht man ihn nicht.
            let normal = Vec3::from(s.facing.normal().map(|n| n as f32));
            let place = s.place;
            (dir.dot(normal) < 0.0).then_some((SwitchHit { index, place }, at))
        });
        hits.min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// Platte und Wippe eines Schalters.
fn boxes(s: &LightSwitch) -> [Cuboid; 2] {
    let (min, max) = (meters(s.min_mm), meters(s.max_mm));
    let normal = Vec3::from(s.facing.normal().map(|n| n as f32));
    let rim = (Vec3::ONE - normal.abs()) * RIM;
    // Die Platte ist flacher, die Wippe steht vor.
    let (back, front) = (
        normal.min(Vec3::ZERO) * -RAISED,
        normal.max(Vec3::ZERO) * RAISED,
    );
    [
        [(min + back).into(), (max - front).into()],
        [(min + rim).into(), (max - rim).into()],
    ]
}

/// Jede sichtbare Seite im Licht des Raums; die an der Wand fehlt.
fn sides(s: &LightSwitch) -> Sides {
    let normal = s.facing.normal();
    Facing::ALL.map(|facing| {
        let to_wall = facing.normal() == normal.map(|n| -n);
        (!to_wall).then_some((Some(s.place), facing))
    })
}

/// Schalter des Viertels, je Gebäude und Stockwerk ein Mesh für die Platten und eins für
/// die Wippen. Die Sichtbarkeit setzt danach `graybox::apply_cut`.
pub fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    all: Vec<LightSwitch>,
    cut: &ViewCut,
    light: &LightMap,
) {
    let paints = [PLATE, ROCKER].map(|base_color| {
        materials.add(light.lit(StandardMaterial {
            base_color,
            perceptual_roughness: 0.6,
            reflectance: 0.3,
            ..default()
        }))
    });
    let mut levels: BTreeMap<_, Vec<&LightSwitch>> = BTreeMap::new();
    for s in &all {
        let key = (s.building.clone(), s.floor);
        levels.entry(key).or_default().push(s);
    }
    for ((building, floor), switches) in levels {
        for (i, paint) in paints.iter().enumerate() {
            let part = GrayPart {
                building: building.clone(),
                floor,
                look: Look::Door,
            };
            let parts = switches.iter().map(|s| (boxes(s)[i], sides(s)));
            commands.spawn((
                Name::new(format!(
                    "schalter {} {floor}",
                    building.as_deref().unwrap_or("aussen")
                )),
                Mesh3d(meshes.add(light.sided_mesh(parts))),
                MeshMaterial3d(paint.clone()),
                Shared("plastic".into()),
                bevy::light::NotShadowCaster,
                match cut.shows(&part) {
                    true => Visibility::Inherited,
                    false => Visibility::Hidden,
                },
                part,
            ));
        }
    }
    commands.insert_resource(Switches(all));
}
