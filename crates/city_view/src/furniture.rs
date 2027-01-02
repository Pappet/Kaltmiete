//! Möbel als Quader, Slot-Marker und Beschriftungen (Aufgabe 3.1b,
//! Notiz 0035).
//!
//! Typen mit gelesenem Modell zeichnet [`crate::models`]; die Quader hier sind der
//! Rest: Typen ohne GLB oder alle mit `--kaesten`.
//!
//! `city_graybox::furnish_registry` liefert je Objekt mit Rechteck eine
//! Pose und je Pose mit Grundfläche einen Quader. Hier entsteht daraus:
//!
//! - je (Gebäude, Stockwerk, Möbelart) ein zusammengeführtes Mesh
//!   ([`group`], [`Kind`]), dazu je (Gebäude, Stockwerk) ein Mesh dunkler
//!   Leisten oben an der Vorderseite ([`strips`], [`front_strip`]), damit man
//!   die Drehung im Bild prüfen kann;
//! - Quader, in denen ein Bewohner aufrecht steht (Dusche, Haltestellendach),
//!   durchscheinend und samt Leiste ohne Schatten, sonst wäre er in LOD 0 am
//!   Slot nicht zu sehen ([`see_through`]);
//! - je Slot eine flache Platte mit einer Nase in Blickrichtung
//!   ([`markers`]), Farbe nach Bindung; Taste `N` bzw. `--slots`;
//! - je Objekt eine Beschriftung mit dem Namen des Objekttyps, bis
//!   [`LABEL_RANGE`] Abstand, zusammen mit den Kapsel-Beschriftungen über
//!   Taste `L` geschaltet.
//!
//! Sichtbar nach dem Stockwerk-Schnitt wie die Graubox (Außenzonen immer);
//! Taste `M` bzw. `--keine-moebel` blendet die Möbel aus. Möbel verdecken
//! keine Beschriftungen (nicht in [`crate::graybox::Occluders`]), sonst
//! verschwänden die Namen schlafender Bewohner hinter den Betten.

use std::collections::{BTreeMap, BTreeSet};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use city_content::{ObjectType, SlotBinding, SlotPose};
use city_core::PlaceId;
use city_graybox::{Furnishing, FurnitureBox, Placement, Side};
use city_materials::Shared;

use crate::camera::FlyCam;
use crate::graybox::{Cuboid, Occluders, ViewCut, cuboids_mesh};
use crate::hud::{self, HudRoot, Labels};
use crate::light::LightMap;
use crate::models::{self, ModelSet};
use crate::player::ViewMode;

/// Beschriftungen der Möbel nur bis zu diesem Abstand zur Kamera (Meter).
pub const LABEL_RANGE: f32 = 15.0;

/// Leiste an der Vorderseite: Höhe, Tiefe in den Quader hinein und
/// Überstand nach vorn (Meter).
const STRIP_HEIGHT: f32 = 0.04;
const STRIP_INSET: f32 = 0.02;
const STRIP_OUTSET: f32 = 0.01;

/// Slot-Marker: Platte (Kante, Dicke) und Nase (Breite, Länge ab der
/// Plattenkante, Höhe), Meter.
const MARKER_SIZE: f32 = 0.25;
const MARKER_THICKNESS: f32 = 0.02;
const NOSE_WIDTH: f32 = 0.06;
const NOSE_LENGTH: f32 = 0.14;
const NOSE_HEIGHT: f32 = 0.03;
/// Abstand der Marker über Boden bzw. Möbel-Oberkante (gegen Flimmern).
const MARKER_LIFT_MM: i32 = 5;

/// Möbelart: nur Darstellung (Farbe).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Sleep,
    Sanitary,
    Kitchen,
    Seating,
    Shop,
    Heating,
    Street,
    /// Typ ohne Eintrag in der Tabelle.
    Other,
}

impl Kind {
    /// Art nach Objekttyp.
    pub fn of(object_type: &str) -> Kind {
        match object_type {
            "bed" | "bed_metal" => Kind::Sleep,
            "toilet" | "shower" | "faucet" => Kind::Sanitary,
            "stove" | "fridge" | "kitchen_sink" | "bakery_oven" => Kind::Kitchen,
            "sofa" | "tv" | "crt_tv" => Kind::Seating,
            "bakery_counter" | "kiosk_counter" | "bakery_display" | "kiosk_display"
            | "standing_table" | "staff_table" | "food_bank_counter" => Kind::Shop,
            "radiator" => Kind::Heating,
            "tram_stop" | "street_trash_can" => Kind::Street,
            _ => Kind::Other,
        }
    }

    pub fn color(self) -> Color {
        match self {
            Kind::Sleep => Color::srgb(0.36, 0.52, 0.78),
            Kind::Sanitary => Color::srgb(0.55, 0.82, 0.85),
            Kind::Kitchen => Color::srgb(0.85, 0.42, 0.36),
            Kind::Seating => Color::srgb(0.55, 0.40, 0.62),
            Kind::Shop => Color::srgb(0.88, 0.72, 0.30),
            Kind::Heating => Color::srgb(0.78, 0.30, 0.22),
            Kind::Street => Color::srgb(0.30, 0.55, 0.40),
            Kind::Other => Color::srgb(0.55, 0.55, 0.55),
        }
    }
}

/// Farbe der Leisten an der Vorderseite.
const STRIP_COLOR: Color = Color::srgb(0.10, 0.10, 0.12);

/// Farbe eines Slot-Markers nach Bindung.
pub fn binding_color(binding: SlotBinding) -> Color {
    match binding {
        SlotBinding::Any => Color::srgb(0.75, 0.75, 0.75),
        SlotBinding::Staff => Color::srgb(0.15, 0.35, 0.95),
        SlotBinding::Customer => Color::srgb(0.10, 0.80, 0.25),
    }
}

/// Ein Mesh oder Marker der Möbel, für Sichtbarkeit nach Schnitt.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FurnitureItem {
    /// `None` in Außenzonen.
    pub building: Option<String>,
    pub floor: i8,
    /// Slot-Marker (sonst Quader oder Leiste).
    pub marker: bool,
}

/// Was von den Möbeln gezeigt wird.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct FurnitureView {
    /// Quader, Leisten und Beschriftungen (Taste `M`).
    pub furniture: bool,
    /// Slot-Marker (Taste `N`).
    pub slots: bool,
}

impl FurnitureView {
    /// Ist ein Teil bei dieser Einstellung und diesem Schnitt zu sehen?
    pub fn shows(&self, cut: &ViewCut, item: &FurnitureItem) -> bool {
        let on = if item.marker {
            self.slots
        } else {
            self.furniture
        };
        on && cut.shows_level(item.building.is_some(), item.floor)
    }

    /// Sichtbarkeit eines Teils nach [`Self::shows`].
    pub fn visibility(&self, cut: &ViewCut, item: &FurnitureItem) -> Visibility {
        match self.shows(cut, item) {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        }
    }
}

/// Möbel des Viertels (Posen, Quader, Befunde), einmal beim Start berechnet.
#[derive(Resource)]
pub struct Furniture(pub Furnishing);

/// Beschriftung eines Möbels.
#[derive(Component, Clone, Debug)]
pub struct FurnitureLabel {
    pub building: Option<String>,
    pub floor: i8,
    /// Ankerpunkt über der Oberkante (Welt, Meter).
    pub anchor: Vec3,
    /// Punktobjekt ohne Quader (Warteschlange): beschriftet nur zusammen mit
    /// den Slot-Markern, sonst stünde der Name über leerem Boden.
    pub point: bool,
}

fn cuboid(b: &FurnitureBox) -> Cuboid {
    let (min, max) = (b.min(), b.max());
    [[min.x, min.y, min.z], [max.x, max.y, max.z]]
}

/// Deckkraft durchscheinender Quader ([`see_through`]).
const SEE_THROUGH_ALPHA: f32 = 0.3;

/// Schlüssel der Objekte, in deren Quader ein Bewohner aufrecht steht: Ein
/// Slot zum Stehen (oder Knien, gezeichnet wie Stehen) liegt auf der eigenen
/// Grundfläche und unter der Oberkante.
pub fn see_through(furn: &Furnishing) -> BTreeSet<&str> {
    furn.placements
        .iter()
        .filter(|p| {
            let top = city_graybox::coords::floor_elevation_mm(p.floor) + p.height_mm;
            p.slots.iter().any(|s| {
                let [x, y, z] = s.point_mm;
                let upright = matches!(s.pose, SlotPose::Stand | SlotPose::Kneel);
                upright && on_object(p, x, z) && y < top
            })
        })
        .map(|p| p.object.as_str())
        .collect()
}

/// Schlüssel eines Möbel-Meshes: (Gebäude, Stockwerk, Möbelart,
/// durchscheinend).
pub type FurnitureKey = (Option<String>, i8, Kind, bool);

/// Gruppiert die Möbel-Quader nach (Gebäude, Stockwerk, Möbelart), die
/// durchscheinenden ([`see_through`]) getrennt, in der Reihenfolge der
/// sortierten Liste. Jeder Quader kennt seinen Ort, für dessen Licht.
pub fn group(furn: &Furnishing) -> BTreeMap<FurnitureKey, Vec<(Cuboid, PlaceId)>> {
    let clear = see_through(furn);
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for b in &furn.boxes {
        let clear = clear.contains(b.object.as_str());
        let kind = Kind::of(&b.object_type);
        out.entry((b.building.clone(), b.floor, kind, clear))
            .or_default()
            .push((cuboid(b), b.place));
    }
    out
}

/// Leiste oben an der Vorderseite eines Quaders, über die ganze Breite.
pub fn front_strip(b: &FurnitureBox) -> Cuboid {
    let [[x0, _, z0], [x1, y1, z1]] = cuboid(b);
    let (y0, y1) = (y1 - STRIP_HEIGHT, y1 + 0.005);
    match b.front {
        Side::North => [[x0, y0, z0 - STRIP_OUTSET], [x1, y1, z0 + STRIP_INSET]],
        Side::South => [[x0, y0, z1 - STRIP_INSET], [x1, y1, z1 + STRIP_OUTSET]],
        Side::West => [[x0 - STRIP_OUTSET, y0, z0], [x0 + STRIP_INSET, y1, z1]],
        Side::East => [[x1 - STRIP_INSET, y0, z0], [x1 + STRIP_OUTSET, y1, z1]],
    }
}

/// Schlüssel der Leisten-Meshes: (Gebäude, Stockwerk, durchscheinender Quader).
pub type StripKey = (Option<String>, i8, bool);

/// Leisten aller Quader nach (Gebäude, Stockwerk), die der durchscheinenden
/// ([`see_through`]) getrennt.
pub fn strips(furn: &Furnishing) -> BTreeMap<StripKey, Vec<(Cuboid, PlaceId)>> {
    let clear = see_through(furn);
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for b in &furn.boxes {
        let clear = clear.contains(b.object.as_str());
        out.entry((b.building.clone(), b.floor, clear))
            .or_default()
            .push((front_strip(b), b.place));
    }
    out
}

/// Ein Slot-Marker.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// `objekt.slot`, für den Entity-Namen.
    pub name: String,
    pub building: Option<String>,
    pub floor: i8,
    pub binding: SlotBinding,
    /// Unterkante der Platte (Welt, Meter).
    pub pos: Vec3,
    /// Blickrichtung wie `PlayerPose.yaw` (Grad, 0 = Norden, positiv gegen
    /// den Uhrzeigersinn von oben).
    pub yaw_deg: f32,
}

impl Marker {
    pub fn transform(&self) -> Transform {
        Transform::from_translation(self.pos)
            .with_rotation(Quat::from_rotation_y(self.yaw_deg.to_radians()))
    }
}

/// Liegt der Grundriss-Punkt `(x, z)` (mm) im Inneren der Grundfläche?
fn on_object(p: &Placement, x: i32, z: i32) -> bool {
    p.footprint
        .is_some_and(|f| f.x0 < x && x < f.x1 && f.y0 < z && z < f.y1)
}

/// Marker aller Slots. Slots **auf** dem Objekt (Bett, Dusche, Sofa,
/// Haltestelle) lägen im Quader; ihre Marker sitzen auf der Oberkante.
pub fn markers(furn: &Furnishing) -> Vec<Marker> {
    let mut out = Vec::new();
    for p in &furn.placements {
        for s in &p.slots {
            let [x, mut y, z] = s.point_mm;
            if on_object(p, x, z) {
                y = city_graybox::coords::floor_elevation_mm(p.floor) + p.height_mm;
            }
            y += MARKER_LIFT_MM;
            out.push(Marker {
                name: format!("{}.{}", p.object, s.slot),
                building: p.building.clone(),
                floor: p.floor,
                binding: s.binding,
                pos: Vec3::new(x as f32, y as f32, z as f32) / 1000.0,
                yaw_deg: s.yaw_cdeg as f32 / 100.0,
            });
        }
    }
    out
}

/// Platte mit Nase in Richtung −Z (Blickrichtung bei `yaw` 0).
pub fn marker_mesh() -> Mesh {
    let h = MARKER_SIZE / 2.0;
    let w = NOSE_WIDTH / 2.0;
    cuboids_mesh(&[
        [[-h, 0.0, -h], [h, MARKER_THICKNESS, h]],
        [[-w, 0.0, -h - NOSE_LENGTH], [w, NOSE_HEIGHT, -h]],
    ])
}

/// Ankerpunkt der Beschriftung: über der Mitte der Oberkante (mit Versatz
/// nicht der Objektursprung), bei Punktobjekten über dem Ursprung.
pub fn label_anchor(p: &Placement) -> Vec3 {
    let y = city_graybox::coords::floor_elevation_mm(p.floor) + p.height_mm;
    let (x, z) = p
        .footprint
        .map_or((p.pose.x_mm as f32, p.pose.y_mm as f32), |f| {
            ((f.x0 + f.x1) as f32 / 2.0, (f.y0 + f.y1) as f32 / 2.0)
        });
    Vec3::new(x / 1000.0, y as f32 / 1000.0 + 0.35, z / 1000.0)
}

/// Startup (nach `hud::spawn`): Meshes, Marker und Beschriftungen.
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    furniture: Res<Furniture>,
    content: Res<crate::bridge::Content>,
    view: Res<FurnitureView>,
    cut: Res<ViewCut>,
    (light, models): (Res<LightMap>, Option<Res<ModelSet>>),
    root: Res<HudRoot>,
    labels: Res<Labels>,
) {
    let furn = &furniture.0;
    // Tests ohne `main` haben keine Modelle.
    let none = ModelSet::default();
    let models = models.as_deref().unwrap_or(&none);
    let boxes_only = models.leftover_boxes(furn);
    models::spawn(
        &mut commands,
        &mut meshes,
        &mut materials,
        (furn, models),
        &light,
        (&view, &cut),
    );
    let in_rooms = |boxes: Vec<(Cuboid, PlaceId)>| {
        light.cuboids_mesh(boxes.into_iter().map(|(b, place)| (b, Some(place))))
    };
    let visibility = |item: &FurnitureItem| view.visibility(&cut, item);
    let solid = |materials: &mut Assets<StandardMaterial>, color: Color| {
        materials.add(light.lit(StandardMaterial {
            base_color: color,
            perceptual_roughness: 0.8,
            reflectance: 0.2,
            ..default()
        }))
    };

    let mut mesh_count = 0usize;
    let mut kinds: BTreeMap<(Kind, bool), Handle<StandardMaterial>> = BTreeMap::new();
    for ((building, floor, kind, clear), boxes) in group(&boxes_only) {
        let material = kinds
            .entry((kind, clear))
            .or_insert_with(|| match clear {
                false => solid(&mut materials, kind.color()),
                true => materials.add(light.lit(StandardMaterial {
                    base_color: kind.color().with_alpha(SEE_THROUGH_ALPHA),
                    alpha_mode: AlphaMode::Blend,
                    perceptual_roughness: 0.8,
                    reflectance: 0.2,
                    ..default()
                })),
            })
            .clone();
        let item = FurnitureItem {
            building: building.clone(),
            floor,
            marker: false,
        };
        let mut mesh = commands.spawn((
            Name::new(format!(
                "moebel {} {} {:?}{}",
                building.as_deref().unwrap_or("aussen"),
                floor,
                kind,
                if clear { " durchscheinend" } else { "" }
            )),
            Mesh3d(meshes.add(in_rooms(boxes))),
            MeshMaterial3d(material),
            Shared::default(),
            visibility(&item),
            item,
        ));
        if clear {
            // Sonst stünde der Bewohner darin im Dunkeln.
            mesh.insert(NotShadowCaster);
        }
        mesh_count += 1;
    }

    let strip_material = solid(&mut materials, STRIP_COLOR);
    for ((building, floor, clear), boxes) in strips(&boxes_only) {
        let item = FurnitureItem {
            building: building.clone(),
            floor,
            marker: false,
        };
        let mut mesh = commands.spawn((
            Name::new(format!(
                "moebel-leisten {} {}{}",
                building.as_deref().unwrap_or("aussen"),
                floor,
                if clear { " durchscheinend" } else { "" }
            )),
            Mesh3d(meshes.add(in_rooms(boxes))),
            MeshMaterial3d(strip_material.clone()),
            Shared::default(),
            visibility(&item),
            item,
        ));
        if clear {
            // Der Quader wirft keinen Schatten, seine Leiste also auch nicht.
            mesh.insert(NotShadowCaster);
        }
        mesh_count += 1;
    }

    let marker_mesh = meshes.add(marker_mesh());
    let mut marker_materials: BTreeMap<u8, Handle<StandardMaterial>> = BTreeMap::new();
    let all_markers = markers(furn);
    for m in &all_markers {
        let material = marker_materials
            .entry(m.binding as u8)
            .or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: binding_color(m.binding),
                    unlit: true,
                    ..default()
                })
            })
            .clone();
        let item = FurnitureItem {
            building: m.building.clone(),
            floor: m.floor,
            marker: true,
        };
        commands.spawn((
            Name::new(format!("slot-marker {}", m.name)),
            Mesh3d(marker_mesh.clone()),
            MeshMaterial3d(material),
            // Unbeleuchtete Markierung, kein Teil der Szene.
            NotShadowCaster,
            m.transform(),
            visibility(&item),
            item,
        ));
    }

    for p in &furn.placements {
        let name = content
            .registry
            .objects
            .get(&p.object_type)
            .map_or(p.object_type.as_str(), |t: &ObjectType| t.name.as_str());
        let e = hud::spawn_text_label(
            &mut commands,
            &root,
            &labels,
            format!("Beschriftung {}", p.object),
            name.to_owned(),
            LABEL_COLOR,
        );
        commands.entity(e).insert(FurnitureLabel {
            building: p.building.clone(),
            floor: p.floor,
            anchor: label_anchor(p),
            point: p.footprint.is_none(),
        });
    }
    info!(
        "Möbel: {} Posen, {} Quader, {} Meshes, {} Slot-Marker, {} Befunde",
        furn.placements.len(),
        boxes_only.boxes.len(),
        mesh_count,
        all_markers.len(),
        furn.findings.len()
    );
    for f in &furn.findings {
        warn!("Möbel-Befund: {f:?}");
    }
}

/// Schrift der Möbel-Beschriftungen: gedämpft, damit die Bewohner vorne
/// bleiben.
const LABEL_COLOR: Color = Color::srgb(1.0, 0.92, 0.70);

/// Tasten `M` (Möbel) und `N` (Slot-Marker). `M` wirkt nur im Beobachter: Der
/// Spieler liefe sonst gegen unsichtbare Möbel.
pub fn keys(keys: Res<ButtonInput<KeyCode>>, mode: Res<ViewMode>, mut view: ResMut<FurnitureView>) {
    if keys.just_pressed(KeyCode::KeyM) && *mode == ViewMode::Observer {
        view.furniture = !view.furniture;
        info!("Möbel {}", if view.furniture { "an" } else { "aus" });
    }
    if keys.just_pressed(KeyCode::KeyN) {
        view.slots = !view.slots;
        info!("Slot-Marker {}", if view.slots { "an" } else { "aus" });
    }
}

/// Sichtbarkeit nach Schnitt und Schaltern.
pub fn apply_view(
    view: Res<FurnitureView>,
    cut: Res<ViewCut>,
    mut items: Query<(&FurnitureItem, &mut Visibility)>,
) {
    if !view.is_changed() && !cut.is_changed() {
        return;
    }
    for (item, mut vis) in &mut items {
        vis.set_if_neq(view.visibility(&cut, item));
    }
}

/// Setzt die Bildposition der Möbel-Beschriftungen. Gezeigt nur mit
/// `Labels.on` und eingeblendeten Möbeln (Punktobjekte nur mit den
/// Slot-Markern), auf gezeigten Stockwerken, bis [`LABEL_RANGE`] und ohne
/// gezeigte Box der Graubox zwischen Kamera und Anker; nähere zuerst. Am
/// Bildrand rückt eine Beschriftung ganz ins Bild. Eine, die eine nähere oder die eines Bewohners überdeckt, entfällt.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn place_labels(
    labels: Res<Labels>,
    view: Res<FurnitureView>,
    cut: Res<ViewCut>,
    occluders: Res<Occluders>,
    agent_rects: Res<hud::AgentLabelRects>,
    cams: Query<(&Camera, &Transform), With<FlyCam>>,
    mut nodes: Query<(
        Entity,
        &FurnitureLabel,
        &mut Node,
        &mut Visibility,
        &mut ZIndex,
        &ComputedNode,
    )>,
) {
    let Ok((camera, cam_tf)) = cams.single() else {
        return;
    };
    let cam_global = GlobalTransform::from(*cam_tf);
    let eye = cam_tf.translation;
    let viewport = camera.logical_viewport_size().unwrap_or(Vec2::ZERO);

    let mut candidates = Vec::new();
    if labels.on && view.furniture {
        for (e, label, ..) in &nodes {
            let distance = label.anchor.distance(eye);
            if distance > LABEL_RANGE
                || (label.point && !view.slots)
                || !cut.shows_level(label.building.is_some(), label.floor)
            {
                continue;
            }
            let Some(p) = camera
                .world_to_viewport(&cam_global, label.anchor)
                .ok()
                .filter(|p| p.x >= 0.0 && p.y >= 0.0 && p.x <= viewport.x && p.y <= viewport.y)
            else {
                continue;
            };
            if occluders.blocks(&cut, eye, label.anchor) {
                continue;
            }
            candidates.push((distance, e, p));
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

    let mut shown = std::collections::BTreeSet::new();
    let mut placed: Vec<Rect> = agent_rects.0.clone();
    for (distance, e, p) in candidates {
        let Ok((_, _, mut node, mut vis, mut z, computed)) = nodes.get_mut(e) else {
            continue;
        };
        let size = computed.size() * computed.inverse_scale_factor();
        // Ist das Bild schmaler als das Schild, zählt dessen Anfang.
        let at = Vec2::new(p.x - size.x / 2.0, p.y - size.y);
        let at = at.min(viewport - size).max(Vec2::ZERO);
        let rect = Rect::from_corners(at, at + size);
        if size.x > 0.0 && placed.iter().any(|r| !r.intersect(rect).is_empty()) {
            continue;
        }
        if size.x > 0.0 {
            placed.push(rect);
        }
        shown.insert(e);
        hud::set_position(&mut node, rect.min);
        // Hinter den Beschriftungen der Bewohner.
        z.set_if_neq(ZIndex(-10_000 - (distance * 10.0) as i32));
        vis.set_if_neq(Visibility::Inherited);
    }
    for (e, _, _, mut vis, _, _) in &mut nodes {
        if !shown.contains(&e) {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::Registry;
    use city_core::PlaceId;

    fn mini() -> (Registry, Furnishing) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let registry = Registry::load_dir(&dir).expect("Content lädt");
        let (_, furn) = city_graybox::furnish_registry(&registry, "mini").expect("mini");
        (registry, furn)
    }

    /// Welt mit einer Möbel-Beschriftung von 100 × 18 Pixeln an `anchor`, die Kamera 6 m vor dem
    /// Ursprung mit Blick darauf, und `boxes` als Kästen der Anzeige.
    fn labelled(anchor: Vec3, boxes: Vec<Rect>) -> (World, Entity) {
        let eye = 6.0 * Vec3::Z;
        let mut world = World::new();
        world.insert_resource(Labels {
            on: true,
            font: default(),
        });
        world.insert_resource(FurnitureView {
            furniture: true,
            slots: false,
        });
        world.insert_resource(ViewCut {
            floor: None,
            covers: false,
            levels: vec![0],
        });
        world.init_resource::<Occluders>();
        world.insert_resource(hud::AgentLabelRects(boxes));
        let pose = crate::camera::CamPoint::looking(eye, Vec3::ZERO);
        let at = Transform::from_translation(eye);
        world.spawn((hud::tests::camera(), at, FlyCam::new(&pose)));
        let label = FurnitureLabel {
            building: None,
            floor: 0,
            anchor,
            point: false,
        };
        let node = ComputedNode {
            size: LABEL,
            ..ComputedNode::DEFAULT
        };
        let label = world.spawn((label, Node::default(), node)).id();
        world.run_system_cached(place_labels).unwrap();
        (world, label)
    }

    const LABEL: Vec2 = Vec2::new(100.0, 18.0);

    /// Eine Möbel-Beschriftung hinter einem Kasten der Anzeige fehlt. Die Kästen stehen bei
    /// den Beschriftungen der Bewohner (`hud::place_labels`).
    #[test]
    fn labels_avoid_the_boxes() {
        for (rect, shown) in [
            (Rect::new(400.0, 300.0, 595.0, 400.0), false),
            (Rect::new(400.0, 300.0, 580.0, 400.0), true),
        ] {
            let (mut world, label) = labelled(Vec3::ZERO, vec![rect]);
            let want = crate::aim::shown(shown);
            assert_eq!(world.get(label), Some(&want), "{rect:?}");
            hud::tests::assert_stands_still(&mut world, label, place_labels);
        }
    }

    /// Am Bildrand steht das Schild ganz im Bild, sonst mittig über seinem Anker. Trifft es
    /// dort einen Kasten der Anzeige, fehlt es.
    #[test]
    fn labels_stay_in_the_picture() {
        let at = |x: f32, y: f32| {
            let (world, label) = labelled(Vec3::new(x, y, 0.0), Vec::new());
            assert_eq!(world.get(label), Some(&Visibility::Inherited), "{x}, {y}");
            let node = world.get::<Node>(label).unwrap();
            (node.left, node.top)
        };
        let (right, bottom) = (1280.0 - LABEL.x, 720.0 - LABEL.y);
        assert_eq!(at(0.0, 0.0), (Val::Px(590.0), Val::Px(342.0)));
        // 2,48 m neben der Mitte liegt der Anker knapp vor dem Rand.
        assert_eq!(at(-2.48, 0.0), (Val::Px(0.0), Val::Px(342.0)));
        assert_eq!(at(2.48, 0.0), (Val::Px(right), Val::Px(342.0)));
        assert_eq!(at(0.0, 2.48), (Val::Px(590.0), Val::Px(0.0)));
        assert_eq!(at(2.48, 2.48), (Val::Px(right), Val::Px(0.0)));
        let Val::Px(low) = at(0.0, -2.48).1 else {
            panic!("keine Pixel");
        };
        assert!(low > bottom - 2.0 && low <= bottom, "{low}");

        let corner = Rect::new(0.0, 300.0, 40.0, 400.0);
        let (world, label) = labelled(Vec3::new(-2.48, 0.0, 0.0), vec![corner]);
        assert_eq!(world.get(label), Some(&Visibility::Hidden));
    }

    /// Die 18 Typen mit Grundfläche aus `content/objects.ron` (Stand 3.1b)
    /// haben eine Möbelart. Neue Typen fallen auf Grau zurück, ohne dass
    /// dieser Test bricht (neuer Content braucht keinen neuen Code).
    #[test]
    fn known_types_have_a_kind() {
        let known = [
            "bed",
            "bed_metal",
            "toilet",
            "shower",
            "stove",
            "faucet",
            "kitchen_sink",
            "radiator",
            "sofa",
            "tv",
            "crt_tv",
            "bakery_counter",
            "bakery_oven",
            "kiosk_counter",
            "bakery_display",
            "kiosk_display",
            "standing_table",
            "staff_table",
            "food_bank_counter",
            "fridge",
            "tram_stop",
            "street_trash_can",
        ];
        for id in known {
            assert_ne!(Kind::of(id), Kind::Other, "{id}");
        }
        assert_eq!(Kind::of("neuer_typ"), Kind::Other);
    }

    /// Alle Quader landen in genau einer Gruppe, sortiert nach (Gebäude,
    /// Stockwerk, Art).
    #[test]
    fn furniture_is_grouped_by_building_floor_and_kind() {
        let (_, furn) = mini();
        let groups = group(&furn);
        let total: usize = groups.values().map(Vec::len).sum();
        assert_eq!(total, furn.boxes.len());
        assert!(
            groups.len() < furn.boxes.len() / 2,
            "{} Meshes",
            groups.len()
        );
        let beds = groups
            .iter()
            .filter(|((_, _, k, _), _)| *k == Kind::Sleep)
            .map(|(_, v)| v.len())
            .sum::<usize>();
        let is_bed = |b: &&FurnitureBox| ["bed", "bed_metal"].contains(&b.object_type.as_str());
        assert_eq!(beds, furn.boxes.iter().filter(is_bed).count());
    }

    /// Durchscheinend ist jeder Quader, in dem jemand aufrecht stünde, und
    /// kein anderer: Betten und Sofas nicht (dort liegt oder sitzt man auf
    /// dem Möbel), Herde nicht (der Slot liegt davor).
    #[test]
    fn boxes_around_standing_slots_are_see_through() {
        let (_, mut furn) = mini();
        let types = |furn: &Furnishing| -> BTreeSet<String> {
            let clear = see_through(furn);
            let of = furn.placements.iter();
            of.filter(|p| clear.contains(p.object.as_str()))
                .map(|p| p.object_type.clone())
                .collect()
        };
        let expected = ["shower", "tram_stop"].map(str::to_owned);
        assert_eq!(types(&furn), BTreeSet::from(expected));
        let all = |clear: bool| -> usize {
            let groups = group(&furn).into_iter();
            groups
                .filter(|(k, _)| k.3 == clear)
                .map(|(_, v)| v.len())
                .sum()
        };
        assert_eq!(all(true), see_through(&furn).len());
        assert_eq!(all(true) + all(false), furn.boxes.len());
        // Die Leisten sind genauso getrennt.
        let strips_of = |clear: bool| -> usize {
            let strips = strips(&furn).into_iter();
            strips
                .filter(|(k, _)| k.2 == clear)
                .map(|(_, v)| v.len())
                .sum()
        };
        assert_eq!((strips_of(true), strips_of(false)), (all(true), all(false)));
        // Die Haltung entscheidet, nicht der Typ.
        let shower = |p: &&mut Placement| p.object_type == "shower";
        for p in furn.placements.iter_mut().filter(shower) {
            p.slots[0].pose = SlotPose::Lie;
        }
        assert_eq!(types(&furn), BTreeSet::from(["tram_stop".to_owned()]));
        for p in &mut furn.placements {
            if p.object_type == "bed" {
                p.slots[0].pose = SlotPose::Stand;
            }
        }
        assert!(types(&furn).contains("bed"));
    }

    #[test]
    fn view_hides_upper_floors_and_toggles() {
        let cut = ViewCut {
            floor: Some(0),
            covers: false,
            levels: vec![-1, 0, 1, 2],
        };
        let item = |building: Option<&str>, floor, marker| FurnitureItem {
            building: building.map(str::to_owned),
            floor,
            marker,
        };
        let view = FurnitureView {
            furniture: true,
            slots: false,
        };
        assert!(view.shows(&cut, &item(Some("house_a"), 0, false)));
        assert!(!view.shows(&cut, &item(Some("house_a"), 1, false)));
        // Außenzonen immer.
        assert!(view.shows(&cut, &item(None, 0, false)));
        // Marker nur mit `slots`.
        assert!(!view.shows(&cut, &item(Some("house_a"), 0, true)));
        let both = FurnitureView {
            furniture: false,
            slots: true,
        };
        assert!(both.shows(&cut, &item(Some("house_a"), 0, true)));
        assert!(!both.shows(&cut, &item(Some("house_a"), 0, false)));
        assert!(!both.shows(&cut, &item(Some("house_a"), 2, true)));
    }

    fn fbox(front: Side) -> FurnitureBox {
        FurnitureBox {
            object: "o".into(),
            object_type: "stove".into(),
            building: None,
            floor: 0,
            place: PlaceId(0),
            min_mm: [1_000, 0, 2_000],
            max_mm: [1_600, 900, 2_600],
            front,
        }
    }

    /// Die Leiste sitzt oben an der Vorderseite: Nord = kleines Z, Süd =
    /// großes Z, West = kleines X, Ost = großes X.
    #[test]
    fn front_strip_sits_on_the_front() {
        let center = |c: Cuboid| Vec3::from(c[0]).lerp(Vec3::from(c[1]), 0.5);
        let n = center(front_strip(&fbox(Side::North)));
        let s = center(front_strip(&fbox(Side::South)));
        let w = center(front_strip(&fbox(Side::West)));
        let o = center(front_strip(&fbox(Side::East)));
        assert!(
            (n.z - 2.0).abs() < 0.02 && (s.z - 2.6).abs() < 0.02,
            "{n} {s}"
        );
        assert!(
            (w.x - 1.0).abs() < 0.02 && (o.x - 1.6).abs() < 0.02,
            "{w} {o}"
        );
        for c in [n, s, w, o] {
            assert!((c.y - 0.88).abs() < 0.02, "oben: {c}");
        }
        assert!((n.x - 1.3).abs() < 1e-4 && (w.z - 2.3).abs() < 1e-4);
    }

    /// Die Beschriftung sitzt über der Mitte des Quaders, auch bei Typen mit
    /// Versatz (Backofen 9 cm); bei Punktobjekten über dem Ursprung.
    #[test]
    fn label_sits_over_the_middle_of_the_box() {
        let (_, furn) = mini();
        let mut shifted = 0;
        for p in &furn.placements {
            let a = label_anchor(p);
            let origin = Vec2::new(p.pose.x_mm as f32, p.pose.y_mm as f32) / 1000.0;
            let Some(b) = furn.boxes.iter().find(|b| b.object == p.object) else {
                assert_eq!(Vec2::new(a.x, a.z), origin, "{}", p.object);
                continue;
            };
            let [min, max] = cuboid(b).map(Vec3::from);
            let mid = (min + max) / 2.0;
            assert!((a.x - mid.x).abs() < 1e-3, "{} {a} {mid}", p.object);
            assert!((a.z - mid.z).abs() < 1e-3, "{} {a} {mid}", p.object);
            assert!(a.y > max.y);
            shifted += usize::from(Vec2::new(a.x, a.z).distance(origin) > 0.08);
        }
        assert_eq!(shifted, 2, "die zwei Backöfen");
    }

    /// Herd mit rot 90 (Vorderseite nach Osten): der Slot `cook` liegt
    /// östlich, seine Nase zeigt nach Westen zum Herd.
    #[test]
    fn marker_nose_points_along_yaw() {
        let (_, furn) = mini();
        let stove = furn
            .placements
            .iter()
            .find(|p| p.object_type == "stove" && p.pose.rot == 90)
            .expect("ein Herd mit rot 90 in mini");
        let m = markers(&Furnishing {
            placements: vec![stove.clone()],
            boxes: Vec::new(),
            findings: Vec::new(),
            ..Furnishing::default()
        });
        assert_eq!(m.len(), 1);
        let nose = m[0].transform().rotation * Vec3::NEG_Z;
        assert!((nose - Vec3::NEG_X).length() < 1e-4, "{nose}");
        assert!(m[0].pos.x > stove.pose.x_mm as f32 / 1000.0);
        // Nase des Meshes zeigt bei yaw 0 nach Norden (−Z).
        let mesh = marker_mesh();
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("Positionen fehlen");
        };
        let min_z = pos.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let max_z = pos.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!(-min_z > max_z + 0.1, "{min_z} {max_z}");
    }

    /// Slots auf dem Objekt (Bett) sitzen auf der Oberkante, Slots daneben
    /// (Herd) auf dem Boden.
    #[test]
    fn markers_on_objects_sit_on_top() {
        let (_, furn) = mini();
        let all = markers(&furn);
        let slots: usize = furn.placements.iter().map(|p| p.slots.len()).sum();
        assert_eq!(all.len(), slots);
        let bed = furn
            .placements
            .iter()
            .find(|p| p.object_type == "bed")
            .expect("Bett");
        let m = &markers(&Furnishing {
            placements: vec![bed.clone()],
            boxes: Vec::new(),
            findings: Vec::new(),
            ..Furnishing::default()
        })[0];
        let floor = city_graybox::coords::floor_elevation_mm(bed.floor) as f32 / 1000.0;
        assert!(
            (m.pos.y - floor - bed.height_mm as f32 / 1000.0).abs() < 0.01,
            "{}",
            m.pos.y
        );
        let stove = furn
            .placements
            .iter()
            .find(|p| p.object_type == "stove")
            .expect("Herd");
        let m = &markers(&Furnishing {
            placements: vec![stove.clone()],
            boxes: Vec::new(),
            findings: Vec::new(),
            ..Furnishing::default()
        })[0];
        let floor = city_graybox::coords::floor_elevation_mm(stove.floor) as f32 / 1000.0;
        assert!((m.pos.y - floor).abs() < 0.01, "{}", m.pos.y);
    }
}
