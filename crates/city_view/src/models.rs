//! Modelle für Möbel und Türblätter aus `assets/` (Issue #207, Notiz 0055).
//!
//! `ObjectType::model` nennt je Objekttyp ein GLB. [`ModelSet::load`] liest sie beim
//! Start, bevor Bevy läuft: Aufnahmen und Messungen müssen auf nichts warten. Fehlt
//! eine Datei oder ist sie defekt, bleibt der Typ ein Kasten
//! ([`crate::furniture`]). [`merge`] stellt die Modelle an ihre Pose und fasst sie je
//! (Gebäude, Stockwerk, Raum, Oberfläche) zu einem Mesh zusammen. Das Raumlicht hängt an den
//! Ecken ([`LightMap::uv`]), deshalb kann kein Mesh zweimal gebraucht werden.
//!
//! Schatten werfen nicht die Modelle, sondern vergröberte Formen davon ([`Shadow`]), je
//! (Gebäude, Stockwerk, Raum) ein Mesh, das nur die Sonne sieht. Draußen steht für den Raum
//! ein Feld von [`CELL_MM`]. So lässt [`crate::sight`] weg, was hinter Wänden liegt.
//!
//! Türblätter ([`LeafKind`]) nennt der Content nicht, ihre Pfade stehen in [`crate::doors`].
//! Jedes bleibt ein eigenes Mesh, denn es schwingt ([`Model::leaf_meshes`]).
//!
//! Gelesen werden Dreiecke mit Lage, Normale und einfarbigem Material, wie Sculta sie
//! schreibt. Texturen, ausgelagerte Puffer und Animationen kennt der Leser nicht.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::RenderLayers,
    light::NotShadowCaster,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use city_content::{GIG_CRATE_TAG, Registry};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::lit::Facing;
use city_graybox::{Furnishing, Placement};
use city_materials::Shared;

use crate::doors::{HANDLE_REACH, LEAF, LeafKind};
use crate::furniture::{FurnitureItem, FurnitureView};
use crate::gig_crates;
use crate::glb::{self, MAX_DEPTH};
use crate::graybox::{SHADOW_LAYER, ViewCut};
use crate::light::LightMap;
use crate::sight::{InRoom, Node};
use crate::wear::{DECOR_ROW, FURNITURE_ROW, owner};

pub mod decor;
mod goods;
pub mod windows;

/// Weicht das Modell seitlich mehr als so weit von der Grundfläche ab (Meter), passt es
/// nicht zu Kollider und Platzierung.
const FIT_TOLERANCE: f32 = 0.01;

/// Tag der Objekttypen, deren Modell an der Wand hängt.
const WALL_TAG: &str = "wall_mounted";

/// Raster, auf das die Ecken der Schattenform zusammenfallen (Meter). Ein Punkt der
/// Schattenkarte ist drinnen einige Zentimeter groß, Feineres zeigt sie nicht.
const SHADOW_GRID: f32 = 0.05;

/// Oberfläche eines Teils, alle Farben linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Eigenes Leuchten, Stärke eingerechnet.
    pub glow: [f32; 3],
    pub see_through: bool,
    pub double_sided: bool,
}

/// Innenraum der Tram hinter einer offenen Tür.
pub const TRAM_INSIDE: Surface = Surface {
    color: [0.05, 0.042, 0.03, 1.0],
    metallic: 0.0,
    roughness: 0.9,
    glow: [0.5, 0.38, 0.19],
    see_through: false,
    double_sided: false,
};

/// Sortierbare Form einer [`Surface`]: Gleiche Oberflächen verschiedener Modelle fallen
/// zusammen.
type SurfaceKey = [u32; 11];

impl Surface {
    fn key(&self) -> SurfaceKey {
        let [r, g, b, a] = self.color.map(f32::to_bits);
        let [x, y, z] = self.glow.map(f32::to_bits);
        [
            u32::from(self.see_through),
            r,
            g,
            b,
            a,
            self.metallic.to_bits(),
            self.roughness.to_bits(),
            x,
            y,
            z,
            u32::from(self.double_sided),
        ]
    }

    fn glows(&self) -> bool {
        self.glow.iter().any(|&c| c > 0.0)
    }

    /// Material ohne Raumlicht, mit dem eigenen Leuchten in `emissive`.
    fn plain(&self) -> StandardMaterial {
        let [r, g, b, a] = self.color;
        let [x, y, z] = self.glow;
        StandardMaterial {
            base_color: LinearRgba::new(r, g, b, a).into(),
            metallic: self.metallic,
            perceptual_roughness: self.roughness,
            emissive: LinearRgba::rgb(x, y, z),
            alpha_mode: match self.see_through {
                true => AlphaMode::Blend,
                false => AlphaMode::Opaque,
            },
            double_sided: self.double_sided,
            cull_mode: StandardMaterial::default()
                .cull_mode
                .filter(|_| !self.double_sided),
            ..default()
        }
    }

    /// Material im Raumlicht. Leuchtendes bleibt, wie es ist: Dort trägt `emissive`
    /// schon das eigene Licht. Lampen gehen mit dem Raumlicht an und aus
    /// ([`LightMap::lamp_material`]).
    fn material(&self, light: &LightMap) -> StandardMaterial {
        match self.glows() {
            true => self.plain(),
            false => light.lit(self.plain()),
        }
    }
}

/// Teil eines Modells mit einer Oberfläche, im System des Objekts: Boden bei 0,
/// Vorderseite +Z.
#[derive(Clone, Debug)]
struct Part {
    /// Name des Materials im GLB: Nach ihm richtet sich, wie es altert.
    name: Arc<str>,
    surface: Surface,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

/// Vergröberte Form eines Modells, nur für den Schatten: Ecken eines Teils in derselben
/// Zelle von [`SHADOW_GRID`] fallen auf ihren Mittelpunkt, was dabei keine Fläche behält,
/// entfällt. So rücken gewölbte Flächen nach innen und verdunkeln das Modell nicht selbst;
/// der Hüllquader täte das (Bett bis zum Kopfteil, Dusche mit Bewohner).
#[derive(Clone, Debug, Default)]
struct Shadow {
    positions: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
}

impl Shadow {
    /// Glas verdunkelt nicht, was dahinter steht.
    fn of(parts: &[Part]) -> Self {
        let mut out = Self::default();
        for part in parts.iter().filter(|p| !p.surface.see_through) {
            let mut cells: BTreeMap<[i32; 3], (u32, f32)> = BTreeMap::new();
            let mut corner = Vec::with_capacity(part.positions.len());
            for &p in &part.positions {
                let cell = (p / SHADOW_GRID).floor().as_ivec3().to_array();
                let (index, count) = cells.entry(cell).or_insert_with(|| {
                    out.positions.push(Vec3::ZERO);
                    (out.positions.len() as u32 - 1, 0.0)
                });
                *count += 1.0;
                let mean = &mut out.positions[*index as usize];
                *mean += (p - *mean) / *count;
                corner.push(*index);
            }
            let mut seen = BTreeSet::new();
            for t in &part.triangles {
                let mut t = t.map(|i| corner[i as usize]);
                // Dieselbe Fläche beginnt immer mit derselben Ecke.
                while t[0] > t[1] || t[0] > t[2] {
                    t.rotate_left(1);
                }
                let [a, b, c] = t;
                if a != b && b != c && a != c && seen.insert(t) {
                    out.triangles.push(t);
                }
            }
        }
        out
    }

    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_indices(Indices::U32(self.triangles.into_flattened()))
    }
}

/// Material dessen, wovon nur der Schatten zu sehen ist. Flaches, das zu einer Schicht
/// zusammenfiel, wirft ihn von beiden Seiten.
pub fn shadow_material() -> StandardMaterial {
    StandardMaterial {
        cull_mode: None,
        ..default()
    }
}

/// Dreiecke im Raumlicht, aus denen ein Mesh wird.
#[derive(Clone, Debug, Default)]
struct Shape {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    /// Wem die Ecke gehört ([`Shared`]); leer, wenn das Mesh nicht altert.
    owners: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Shape {
    /// Hängt `part` an, mit `turn` gedreht und dann um `origin` verschoben. `uv` nennt
    /// das Licht eines gedrehten Dreiecks, das in diese Richtung blickt. Ecken teilen
    /// sich nur Dreiecke mit derselben Richtung und demselben Licht.
    fn push(
        &mut self,
        part: &Part,
        (turn, origin): (impl Fn(Vec3) -> Vec3, Vec3),
        uv: impl Fn([Vec3; 3], Facing) -> [f32; 2],
    ) {
        let points: Vec<Vec3> = part.positions.iter().map(|&v| turn(v)).collect();
        let mut used = vec![[None::<([f32; 2], u32)>; Facing::ALL.len()]; points.len()];
        for t in &part.triangles {
            let corners @ [a, b, c] = t.map(|i| points[i as usize]);
            let across = (b - a).cross(c - a).normalize_or(Vec3::Y);
            let facing = facing(across);
            let uv = uv(corners, facing);
            for i in t.map(|i| i as usize) {
                let index = match used[i][facing as usize] {
                    Some((known, index)) if known == uv => index,
                    _ => {
                        self.positions.push((origin + points[i]).into());
                        self.normals.push(turn(part.normals[i]).into());
                        self.uvs.push(uv);
                        self.positions.len() as u32 - 1
                    }
                };
                used[i][facing as usize] = Some((uv, index));
                self.indices.push(index);
            }
        }
    }

    /// Alle Ecken seit dem letzten Aufruf gehören zu `owner`.
    fn own(&mut self, owner: [f32; 2]) {
        self.owners.resize(self.positions.len(), owner);
    }

    fn mesh(self) -> Mesh {
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_indices(Indices::U32(self.indices));
        match self.owners.is_empty() {
            true => mesh,
            false => mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.owners),
        }
    }
}

/// Je Material seine Oberfläche, sein Name und das Mesh.
fn named(
    parts: BTreeMap<(SurfaceKey, Arc<str>), (Surface, Shape)>,
) -> Vec<(Surface, Shared, Mesh)> {
    let parts = parts.into_iter();
    let parts = parts.map(|((_, name), (s, shape))| (s, Shared(name.to_string()), shape.mesh()));
    parts.collect()
}

/// Ein Material je Oberfläche, gemeinsam für alle Möbel oder alle Türblätter.
#[derive(Default)]
pub struct Paints(BTreeMap<SurfaceKey, Handle<StandardMaterial>>);

impl Paints {
    pub fn of(
        &mut self,
        surface: &Surface,
        materials: &mut Assets<StandardMaterial>,
        light: &LightMap,
    ) -> Handle<StandardMaterial> {
        let new = || materials.add(surface.material(light));
        self.0.entry(surface.key()).or_insert_with(new).clone()
    }
}

/// Ein gelesenes Modell.
#[derive(Clone, Debug)]
pub struct Model {
    parts: Vec<Part>,
    shadow: Shadow,
}

impl Model {
    /// Liest ein GLB. Der Fehler sagt, was daran nicht stimmt.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        glb::read(bytes, Self::parse)
    }

    fn parse(document: &gltf::Document, blob: &[u8]) -> Result<Self, String> {
        let scene = glb::scene(document)?;
        let mut parts = Vec::new();
        for node in scene.nodes() {
            read_node(&node, Mat4::IDENTITY, 0, blob, &mut parts)?;
        }
        if parts.is_empty() {
            return Err("keine Dreiecke".into());
        }
        let shadow = Shadow::of(&parts);
        Ok(Self { parts, shadow })
    }

    fn triangles(&self) -> u32 {
        self.parts.iter().map(|p| p.triangles.len() as u32).sum()
    }

    /// Vorn und hinten vertauscht. Gespiegelt und nicht gedreht: So bleibt rechts rechts
    /// und die Klinke eines Türblatts dem Band gegenüber.
    pub fn mirrored(&self) -> Self {
        let back = |v: &mut Vec3| v.z = -v.z;
        let mut out = self.clone();
        for part in &mut out.parts {
            part.positions.iter_mut().for_each(back);
            part.normals.iter_mut().for_each(back);
            // Sonst läge die Vorderseite innen.
            part.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        }
        out.shadow.positions.iter_mut().for_each(back);
        out.shadow.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        out
    }

    /// Um `rot` gedreht, ein Vielfaches von 90° wie bei [`turn`].
    pub fn turned(&self, rot: u16) -> Self {
        let mut out = self.moved(|p| turn(rot, p));
        for normal in out.parts.iter_mut().flat_map(|p| &mut p.normals) {
            *normal = turn(rot, *normal);
        }
        out
    }

    /// Die grobe Form für den Schatten. Ihr Material ist [`shadow_material`].
    pub fn shadow_mesh(&self) -> Mesh {
        self.shadow.clone().mesh()
    }

    /// Alle Ecken mit `by` verschoben.
    fn moved(&self, by: impl Fn(Vec3) -> Vec3) -> Self {
        let mut out = self.clone();
        for part in &mut out.parts {
            part.positions.iter_mut().for_each(|p| *p = by(*p));
        }
        out.shadow.positions.iter_mut().for_each(|p| *p = by(*p));
        out
    }

    /// Hängt an der Wand: Oberkante bei `f.height`, Rückseite an der der Grundfläche.
    fn on_wall(&self, f: &city_content::Footprint) -> Self {
        let [min, max] = self.hull();
        let back = f.offset.1 - f.depth / 2.0;
        let by = Vec3::new(0.0, f.height - max.y, back - min.z);
        self.moved(|p| p + by)
    }

    /// Mehrere Kopien, um `rot` gedreht und um `at` verschoben: ein Mesh je Material.
    pub fn copies(
        &self,
        rot: u16,
        at: &[Vec3],
        uv: impl Fn(Facing) -> [f32; 2],
    ) -> Vec<(Surface, Shared, Mesh)> {
        let mut out: BTreeMap<_, (Surface, Shape)> = BTreeMap::new();
        for part in &self.parts {
            let (_, shape) = out
                .entry((part.surface.key(), part.name.clone()))
                .or_insert_with(|| (part.surface, Shape::default()));
            for &at in at {
                shape.push(part, (|v| turn(rot, v), at), |_, facing| uv(facing));
            }
        }
        named(out)
    }

    /// Das Modell als bewegliches Türblatt, um `by` verschoben: ein Mesh je Material.
    /// `uv` nennt das Licht eines Dreiecks (ohne die Verschiebung), `owner` seinen Zustand.
    pub fn leaf_meshes(
        &self,
        by: Vec3,
        owner: [f32; 2],
        uv: impl Fn([Vec3; 3], Facing) -> [f32; 2],
    ) -> Vec<(Surface, Arc<str>, Mesh)> {
        let mut out: BTreeMap<_, (Surface, Shape)> = BTreeMap::new();
        for part in &self.parts {
            let (_, shape) = out
                .entry((part.surface.key(), part.name.clone()))
                .or_insert_with(|| (part.surface, Shape::default()));
            shape.push(part, (|v| v, by), &uv);
            shape.own(owner);
        }
        let meshes = out.into_iter();
        let meshes = meshes.map(|((_, name), (s, shape))| (s, name, shape.mesh()));
        meshes.collect()
    }

    /// Ein Mesh je Material; `uv` nennt das Licht einer Oberfläche, die in diese Richtung
    /// blickt, `owner` ihren Zustand.
    pub fn surface_meshes(
        &self,
        owner: [f32; 2],
        uv: impl Fn(&Surface, Facing) -> [f32; 2],
    ) -> Vec<(Surface, Shared, Mesh)> {
        let mut out: BTreeMap<_, (Surface, Shape)> = BTreeMap::new();
        for part in &self.parts {
            let (surface, shape) = out
                .entry((part.surface.key(), part.name.clone()))
                .or_insert_with(|| (part.surface, Shape::default()));
            let at = (|v| v, Vec3::ZERO);
            shape.push(part, at, |_, facing| uv(surface, facing));
            shape.own(owner);
        }
        named(out)
    }

    /// Was ein Türblatt mit diesem Modell an Schatten wirft, um `by` verschoben: der
    /// Quader des Blatts, bei Glas die grobe Form ohne die Scheibe. Ihr Material ist
    /// [`shadow_material`].
    pub fn leaf_shadow(&self, by: Vec3) -> Mesh {
        if self.parts.iter().any(|p| p.surface.see_through) {
            let mut shadow = self.shadow.clone();
            shadow.positions.iter_mut().for_each(|p| *p += by);
            shadow.mesh()
        } else {
            // Dieselben Attribute wie die groben Formen: So bleibt es ein Sammelaufruf.
            let mut leaf = crate::graybox::cuboids_mesh(&[LEAF]);
            leaf.remove_attribute(Mesh::ATTRIBUTE_NORMAL);
            leaf
        }
    }

    /// Hüllquader (kleinste und größte Ecke).
    pub fn hull(&self) -> [Vec3; 2] {
        let points = self.parts.iter().flat_map(|p| &p.positions);
        points.fold([Vec3::MAX, Vec3::MIN], |[min, max], &p| {
            [min.min(p), max.max(p)]
        })
    }

    /// Höhe der obersten Fläche senkrecht über `at` (x, z); `None` neben dem Modell.
    pub fn top_at(&self, at: Vec2) -> Option<f32> {
        let tops = self.parts.iter().flat_map(|part| {
            part.triangles.iter().filter_map(|t| {
                let [a, b, c] = t.map(|i| part.positions[i as usize]);
                let flat = |v: Vec3| Vec2::new(v.x, v.z);
                let (u, v, w) = (flat(b) - flat(a), flat(c) - flat(a), at - flat(a));
                let area = u.perp_dot(v);
                // Senkrecht stehende Flächen tragen niemanden.
                if area.abs() < 1e-9 {
                    return None;
                }
                let (s, t) = (w.perp_dot(v) / area, u.perp_dot(w) / area);
                let inside = s >= -1e-4 && t >= -1e-4 && s + t <= 1.0 + 1e-4;
                inside.then_some(a.y + s * (b.y - a.y) + t * (c.y - a.y))
            })
        });
        tops.reduce(f32::max)
    }
}

fn read_node(
    node: &gltf::Node,
    parent: Mat4,
    depth: usize,
    blob: &[u8],
    out: &mut Vec<Part>,
) -> Result<(), String> {
    if depth >= MAX_DEPTH {
        return Err(format!("mehr als {MAX_DEPTH} Knoten ineinander"));
    }
    let to_object = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    for primitive in node.mesh().iter().flat_map(|mesh| mesh.primitives()) {
        let name = node.name().unwrap_or("ohne Namen");
        let part = read_part(&primitive, to_object, blob);
        out.push(part.map_err(|e| format!("Teil `{name}`: {e}"))?);
    }
    for child in node.children() {
        read_node(&child, to_object, depth + 1, blob, out)?;
    }
    Ok(())
}

fn read_part(primitive: &gltf::Primitive, to_object: Mat4, blob: &[u8]) -> Result<Part, String> {
    let vectors = |semantic, name| {
        let read = |a: &gltf::Accessor| glb::vectors(a, blob);
        glb::attribute(primitive, (semantic, name), read)
    };
    let mut positions = vectors(gltf::Semantic::Positions, "Positionen")?;
    let mut normals = vectors(gltf::Semantic::Normals, "Normalen")?;
    if positions.len() != normals.len() {
        return Err("verschieden viele Positionen und Normalen".into());
    }
    let mut triangles = glb::triangles(primitive, positions.len(), blob)?;
    let flat = Mat3::from_mat4(to_object);
    if flat.determinant().abs() < 1e-12 {
        return Err("Knoten staucht das Teil auf null".into());
    }
    let turn = flat.inverse().transpose();
    for (p, n) in positions.iter_mut().zip(&mut normals) {
        *p = to_object.transform_point3(*p);
        *n = (turn * *n).normalize_or(Vec3::Y);
        if !p.is_finite() || !n.is_finite() {
            return Err("Ecke ohne endliche Lage oder Normale".into());
        }
    }
    if flat.determinant() < 0.0 {
        // Gespiegelt läge die Vorderseite sonst innen.
        triangles.iter_mut().for_each(|t| t.swap(1, 2));
    }
    Ok(Part {
        name: primitive.material().name().unwrap_or_default().into(),
        surface: read_surface(&primitive.material())?,
        positions,
        normals,
        triangles,
    })
}

pub fn read_surface(material: &gltf::Material) -> Result<Surface, String> {
    let pbr = material.pbr_metallic_roughness();
    let textured = pbr.base_color_texture().is_some()
        || pbr.metallic_roughness_texture().is_some()
        || material.emissive_texture().is_some();
    if textured {
        return Err("hat eine Textur, das kann die Ansicht nicht".into());
    }
    let strength = material.emissive_strength().unwrap_or(1.0);
    Ok(Surface {
        color: pbr.base_color_factor(),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        glow: material.emissive_factor().map(|c| c * strength),
        see_through: material.alpha_mode() == gltf::material::AlphaMode::Blend,
        double_sided: material.double_sided(),
    })
}

/// Modelle je Objekttyp. Leer (`--kaesten`, Tests) sind alle Möbel Kästen.
#[derive(Resource, Clone, Debug, Default)]
pub struct ModelSet {
    by_type: BTreeMap<String, Arc<Model>>,
    /// Typen, für die der Content ein Modell nennt; `None` ohne Leseversuch.
    wanted: Option<u32>,
    leaves: BTreeMap<LeafKind, Arc<Model>>,
    /// Die Kiste des Kistenjobs, schon so klein wie im Spiel.
    carton: Option<Arc<Model>>,
    /// Waren, die lose liegen können.
    goods: BTreeMap<String, Arc<Model>>,
    /// Kulisse (Notiz 0075).
    decor: decor::DecorModels,
    /// Fensterrahmen (Notiz 0102).
    windows: windows::WindowModels,
    /// Der Wagen der Tram und die Durchfahrt an den Enden ihrer Strecke (Notiz 0087).
    tram: Option<Arc<Model>>,
    gate: Option<Arc<Model>>,
    /// Was an ihr leuchtet, je Oberfläche einmal. In der [`LightMap`] kommen sie nach den Lampen
    /// der Kulisse.
    tram_lamps: Vec<Surface>,
}

/// Was beim Lesen auffiel.
#[derive(Debug, Default, PartialEq)]
struct Report {
    /// Typen und Türblätter ohne Datei.
    missing: Vec<String>,
    /// Defekte Dateien mit Grund.
    broken: Vec<String>,
    /// Modelle, die nicht zur Grundfläche passen.
    misfits: Vec<String>,
}

impl ModelSet {
    /// Der Wagen der Tram.
    pub fn tram(&self) -> Option<&Model> {
        self.tram.as_deref()
    }

    /// Nummer dieser Oberfläche der Tram in der [`LightMap`], wenn sie leuchtet. Sie geht mit
    /// den Straßenlaternen an und aus (Notiz 0085).
    pub fn tram_lamp(&self, surface: &Surface) -> Option<usize> {
        let i = self.tram_lamps.iter().position(|s| s == surface)?;
        Some(self.decor.lamps().len() + i)
    }

    /// Materialien dessen, was an Lampen leuchtet, für [`LightMap::with_lamps`].
    pub fn lamps(&self) -> impl Iterator<Item = StandardMaterial> {
        let all = self.decor.lamps().iter().chain(&self.tram_lamps);
        all.map(Surface::plain)
    }

    /// Die Durchfahrt an den Enden ihrer Strecke.
    pub fn gate(&self) -> Option<&Model> {
        self.gate.as_deref()
    }

    /// Liest die Modelle aller Objekttypen aus `dir` und meldet auf stderr, was fehlt.
    /// Das Log von Bevy gibt es hier noch nicht.
    pub fn load(registry: &Registry, dir: &Path) -> Self {
        let file = |model: &str| match std::fs::read(dir.join(model)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            other => other.map(Some).map_err(|e| e.to_string()),
        };
        let (mut set, mut report) = Self::read(registry, file);
        set.read_leaves(file, &mut report);
        set.read_carton(registry, file, &mut report);
        set.read_goods(registry, file, &mut report);
        let (decor, notes) = decor::DecorModels::read(registry, file);
        set.decor = decor;
        let (windows, more) = windows::WindowModels::read(file);
        set.windows = windows;
        for tram in registry.decor.trams.values() {
            let mut read = |id: &str| {
                let prop = registry.decor.props.get(id)?;
                match file(&prop.model).and_then(|f| f.map(|b| Model::read(&b)).transpose()) {
                    Ok(Some(model)) => return Some(Arc::new(model)),
                    Ok(None) => report.missing.push(prop.model.clone()),
                    Err(e) => report.broken.push(format!("{}: {e}", prop.model)),
                }
                None
            };
            (set.tram, set.gate) = (read(&tram.prop), read(&tram.gate.prop));
            if let Some(model) = &set.tram {
                let glowing = model.parts.iter().map(|p| p.surface);
                let glowing = glowing.chain([TRAM_INSIDE]).filter(Surface::glows);
                set.tram_lamps = BTreeMap::from_iter(glowing.map(|s| (s.key(), s)))
                    .into_values()
                    .collect();
            }
        }
        for line in set.notes(&report, dir).into_iter().chain(notes).chain(more) {
            eprintln!("{line}");
        }
        set
    }

    /// Was der Start dazu sagt.
    fn notes(&self, report: &Report, dir: &Path) -> Vec<String> {
        let odd = report.broken.iter().chain(&report.misfits);
        let mut out: Vec<String> = odd.map(|line| format!("Modell {line}")).collect();
        let (loaded, wanted) = self.count().unwrap_or_default();
        if loaded < wanted {
            out.push(format!(
                "Modelle: {loaded} von {wanted} Typen, die übrigen als Kästen"
            ));
        }
        let (loaded, wanted) = self.leaf_count().unwrap_or_default();
        if loaded < wanted {
            out.push(format!(
                "Türblätter: {loaded} von {wanted} Arten, die übrigen als Quader"
            ));
        }
        if !report.missing.is_empty() {
            out.push(format!(
                "Ohne GLB in {}: {}. ./scripts/build-assets.sh baut sie.",
                dir.display(),
                report.missing.join(", ")
            ));
        }
        out
    }

    /// Liest die Türblätter; `file` wie bei [`Self::read`].
    fn read_leaves(
        &mut self,
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
        report: &mut Report,
    ) {
        for kind in LeafKind::ALL {
            let path = kind.path();
            let read = || file(path)?.map(|b| Model::read(&b)).transpose();
            match read() {
                Ok(Some(model)) => {
                    let misfit = leaf_misfit(&model).map(|m| format!("{path}: {m}"));
                    report.misfits.extend(misfit);
                    self.leaves.insert(kind, Arc::new(model));
                }
                Ok(None) => report.missing.push(path.to_owned()),
                Err(e) => report.broken.push(format!("{path}: {e}")),
            }
        }
    }

    /// Liest die Kiste des Kistenjobs: das Modell der Ware mit dem Tag [`GIG_CRATE_TAG`].
    /// `file` wie bei [`Self::read`].
    fn read_carton(
        &mut self,
        registry: &Registry,
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
        report: &mut Report,
    ) {
        let is_crate = |tags: &[String]| tags.iter().any(|t| t == GIG_CRATE_TAG);
        let mut goods = registry.goods.values();
        let good = goods.find(|g| is_crate(&g.tags));
        let Some(path) = good.and_then(|g| g.model.as_deref()) else {
            return;
        };
        let read = || file(path)?.map(|b| Model::read(&b)).transpose();
        match read() {
            Ok(Some(model)) => {
                let [min, max] = model.hull();
                let size = (max - min).to_array();
                let off = [("Breite", 0), ("Höhe", 1), ("Tiefe", 2)]
                    .map(|(side, k)| (side, size[k] - gig_crates::CARTON[k]));
                let off = deviations(&off);
                if !off.is_empty() {
                    report.misfits.push(format!("{path}: {}", off.join(", ")));
                }
                self.carton = Some(Arc::new(model.moved(|p| p * gig_crates::SCALE)));
            }
            Ok(None) => report.missing.push(path.to_owned()),
            Err(e) => report.broken.push(format!("{path}: {e}")),
        }
    }

    /// Modell der Kiste; ohne bleibt sie ein Quader.
    pub fn carton(&self) -> Option<&Model> {
        self.carton.as_deref()
    }

    /// Modell eines Türblatts; ohne bleibt es ein Quader.
    pub fn leaf(&self, kind: LeafKind) -> Option<&Model> {
        self.leaves.get(&kind).map(Arc::as_ref)
    }

    /// (gelesene Türblätter, Arten); `None` mit `--kaesten`.
    pub fn leaf_count(&self) -> Option<(u32, u32)> {
        self.wanted?;
        Some((self.leaves.len() as u32, LeafKind::ALL.len() as u32))
    }

    /// Dreiecke der Türblätter mit Modell, ohne die Schatten.
    pub fn leaf_triangles(&self, doors: impl Iterator<Item = LeafKind>) -> u32 {
        let models = doors.filter_map(|kind| self.leaf(kind));
        models.map(Model::triangles).sum()
    }

    /// Möbelmodelle wie [`Self::load`]; `file` liefert die Bytes zu einem Pfad aus dem Content,
    /// `None` ohne Datei.
    fn read(
        registry: &Registry,
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> (Self, Report) {
        let mut files: BTreeMap<&str, Result<Option<Arc<Model>>, String>> = BTreeMap::new();
        let (mut set, mut report) = (Self::default(), Report::default());
        let mut wanted = 0;
        for (id, object) in registry.objects.iter().filter(|(_, o)| !o.model.is_empty()) {
            wanted += 1;
            let path = object.model.as_str();
            let known = files.contains_key(path);
            let model = files.entry(path).or_insert_with(|| {
                let bytes = file(path)?;
                bytes.map(|b| Model::read(&b).map(Arc::new)).transpose()
            });
            match model {
                Ok(Some(model)) => {
                    let on_wall = object.tags.iter().any(|t| t == WALL_TAG);
                    let model = match object.footprint.filter(|_| on_wall) {
                        Some(f) => &Arc::new(model.on_wall(&f)),
                        None => &*model,
                    };
                    let misfit = |model: &Model, f: &_| misfit(model, f, on_wall);
                    if let Some(misfit) = object.footprint.and_then(|f| misfit(model, &f)) {
                        report.misfits.push(format!("{id}: {misfit}"));
                    }
                    set.by_type.insert(id.to_string(), model.clone());
                }
                Ok(None) => report.missing.push(id.to_string()),
                Err(_) if known => {}
                Err(e) => report.broken.push(format!("{path}: {e}")),
            }
        }
        set.wanted = Some(wanted);
        (set, report)
    }

    /// (gelesene Modelle, Typen mit Modell im Content); `None` mit `--kaesten`.
    pub fn count(&self) -> Option<(u32, u32)> {
        Some((self.by_type.len() as u32, self.wanted?))
    }

    /// Dreiecke aller Modelle an ihren Posen, ohne die Schatten.
    pub fn triangles(&self, furn: &Furnishing) -> u32 {
        let models = furn.placements.iter().filter_map(|p| self.of(p));
        models.map(Model::triangles).sum()
    }

    fn of(&self, p: &Placement) -> Option<&Model> {
        self.by_type.get(&p.object_type).map(Arc::as_ref)
    }

    /// Ob Möbel dieses Typs als Modell erscheinen, sonst als Kasten.
    pub fn has(&self, object_type: &str) -> bool {
        self.by_type.contains_key(object_type)
    }

    /// Möbel ohne Modell: nur sie zeichnet [`crate::furniture`] als Kasten.
    pub fn leftover_boxes(&self, furn: &Furnishing) -> Furnishing {
        let mut furn = furn.clone();
        furn.boxes.retain(|b| !self.has(&b.object_type));
        furn
    }

    /// Fläche des Modells senkrecht über einem Slot-Punkt (mm, Welt), in Metern über
    /// dem Boden: Darauf liegt, wer den Slot benutzt.
    pub fn surface(&self, p: &Placement, [x, _, z]: [i32; 3]) -> Option<f32> {
        let from_origin = [x - p.pose.x_mm, 0, z - p.pose.y_mm].map(mm_to_meters);
        let back = (360 - p.pose.rot % 360) % 360;
        let at = turn(back, from_origin.into());
        self.of(p)?.top_at(Vec2::new(at.x, at.z))
    }
}

/// Wie weit das Modell seitlich von der Grundfläche abweicht oder wie viel ihm oben
/// fehlt. Höher darf es sein: Auslauf und Haltestellenschild ragen mit Absicht über
/// ihren Kollider. Was an der Wand hängt, reicht nicht bis zum Boden und darf flacher sein
/// (Grundflächen beginnen bei 10 cm).
fn misfit(model: &Model, f: &city_content::Footprint, on_wall: bool) -> Option<String> {
    let [min, max] = model.hull();
    let (x, z) = (f.offset.0, f.offset.1);
    let front = max.z - z - f.depth / 2.0;
    let sides = [
        ("links", x - f.width / 2.0 - min.x),
        ("rechts", max.x - x - f.width / 2.0),
        ("hinten", z - f.depth / 2.0 - min.z),
        ("vorn", if on_wall { front.max(0.0) } else { front }),
        ("Boden", if on_wall { 0.0 } else { -min.y }),
    ];
    let mut off = deviations(&sides);
    let short = f.height - max.y;
    if short > FIT_TOLERANCE {
        off.push(format!("oben {:+.0} mm", -short * 1_000.0));
    }
    (!off.is_empty()).then(|| format!("passt nicht zur Grundfläche ({})", off.join(", ")))
}

fn deviations(sides: &[(&str, f32)]) -> Vec<String> {
    let far = sides.iter().filter(|(_, by)| by.abs() > FIT_TOLERANCE);
    far.map(|(side, by)| format!("{side} {:+.0} mm", by * 1_000.0))
        .collect()
}

/// Wie weit ein Türblatt von dem Quader abweicht, mit dem die Ansicht rechnet. Klinken
/// dürfen vorn und hinten bis [`HANDLE_REACH`] vorstehen.
fn leaf_misfit(model: &Model) -> Option<String> {
    let [min, max] = model.hull();
    let [_, [width, height, half]] = LEAF;
    // Unter der Dicke des Blatts fehlt etwas, über der Klinke steht etwas vor.
    let deep = |z: f32| z - z.clamp(half, HANDLE_REACH);
    let off = deviations(&[
        ("links", -width / 2.0 - min.x),
        ("rechts", max.x - width / 2.0),
        ("hinten", deep(-min.z)),
        ("vorn", deep(max.z)),
        ("Boden", -min.y),
        ("oben", max.y - height),
    ]);
    (!off.is_empty()).then(|| format!("passt nicht zum Türblatt ({})", off.join(", ")))
}

/// Dreht um die Hochachse wie `PoseDef::rot`: gegen den Uhrzeigersinn von oben, die
/// Vorderseite +Z zeigt bei 90° nach Osten. Tabelle statt Winkelfunktionen, damit
/// Kanten genau auf den Achsen bleiben.
pub fn turn(rot: u16, v: Vec3) -> Vec3 {
    match rot {
        90 => Vec3::new(v.z, v.y, -v.x),
        180 => Vec3::new(-v.x, v.y, -v.z),
        270 => Vec3::new(-v.z, v.y, v.x),
        _ => v,
    }
}

/// Blickrichtung einer schrägen Fläche für das Raumlicht: die längste Achse. Bei
/// Gleichstand (Fasen mit 45°) entscheidet die Reihenfolge und nicht die Rundung, sonst
/// wären zwei Dreiecke derselben Fase verschieden hell.
fn facing(normal: Vec3) -> Facing {
    use Facing::{Down, East, North, South, Up, West};
    let along = |f: Facing| normal.dot(Vec3::from(f.normal().map(|n| n as f32)));
    let mut best = Up;
    for f in [South, North, East, West, Down] {
        if along(f) > along(best) + 0.01 {
            best = f;
        }
    }
    best
}

/// Ursprung eines Möbels in der Welt (Meter).
pub fn origin(p: &Placement) -> Vec3 {
    [p.pose.x_mm, floor_elevation_mm(p.floor), p.pose.y_mm]
        .map(mm_to_meters)
        .into()
}

/// Kante der Felder, in die zerfällt, was draußen steht.
const CELL_MM: i32 = 8_000;

/// Woran ein Mesh liegt: Raum, draußen `None` und das Feld. Was hinter Wänden liegt, lässt
/// [`crate::sight`] damit weg.
type Spot = (Node, [i32; 2]);

fn spot(node: Node, [x, _, z]: [i32; 3]) -> Spot {
    let cell = [x, z].map(|mm| mm.div_euclid(CELL_MM));
    (node, if node.is_some() { [0; 2] } else { cell })
}

fn furniture_spot(p: &Placement) -> Spot {
    let node = p.building.is_some().then_some(p.place);
    spot(node, [p.pose.x_mm, 0, p.pose.y_mm])
}

/// Hüllquader (kleinste und größte Ecke).
fn hull(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::MAX, Vec3::MIN), |(min, max), p| {
        (min.min(p), max.max(p))
    })
}

/// Alle Teile eines Raums mit derselben Oberfläche.
#[derive(Clone, Debug)]
struct Batch {
    building: Option<String>,
    floor: i8,
    node: Node,
    name: Arc<str>,
    surface: Surface,
    shape: Shape,
}

impl Batch {
    /// Hängt `part` an der Pose von `p` an, im Licht seines Raums und mit der Nummer des
    /// Möbels.
    fn push(&mut self, part: &Part, (i, p): (usize, &Placement), light: &LightMap) {
        let at = (|v| turn(p.pose.rot, v), origin(p));
        self.shape
            .push(part, at, |_, facing| light.uv(Some(p.place), facing));
        self.shape.own(owner(FURNITURE_ROW, i));
    }
}

/// Alle Möbel mit Modell an ihrer Pose, zusammengefasst je (Gebäude, Stockwerk, Raum,
/// Material).
fn merge(furn: &Furnishing, models: &ModelSet, light: &LightMap) -> Vec<Batch> {
    let mut out: BTreeMap<_, Batch> = BTreeMap::new();
    for (i, p) in furn.placements.iter().enumerate() {
        for part in models.of(p).iter().flat_map(|m| &m.parts) {
            let spot = furniture_spot(p);
            let key = (p.building.as_deref(), p.floor, spot, part.surface.key());
            out.entry((key, part.name.clone()))
                .or_insert_with(|| Batch {
                    building: p.building.clone(),
                    floor: p.floor,
                    node: spot.0,
                    name: part.name.clone(),
                    surface: part.surface,
                    shape: Shape::default(),
                })
                .push(part, (i, p), light);
        }
    }
    out.into_values().collect()
}

/// Schattenformen aller Möbel mit Modell, je (Gebäude, Stockwerk, Raum).
fn merge_shadows<'a>(
    furn: &'a Furnishing,
    models: &ModelSet,
) -> BTreeMap<(Option<&'a str>, i8, Spot), Shadow> {
    let mut out: BTreeMap<_, Shadow> = BTreeMap::new();
    for p in &furn.placements {
        let Some(model) = models.of(p) else {
            continue;
        };
        let key = (p.building.as_deref(), p.floor, furniture_spot(p));
        let all = out.entry(key).or_default();
        let (base, origin) = (all.positions.len() as u32, origin(p));
        let points = model.shadow.positions.iter();
        all.positions
            .extend(points.map(|&v| origin + turn(p.pose.rot, v)));
        let triangles = model.shadow.triangles.iter();
        all.triangles.extend(triangles.map(|t| t.map(|i| base + i)));
    }
    out
}

/// Legt die Meshes aller Modelle an; ein Material je Oberfläche. Schatten werfen nur die
/// vergröberten Formen: Mit den Modellen selbst wäre der größte Teil aller Dreiecke für
/// die beiden Stufen der Schattenkarte.
pub fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    (furn, models): (&Furnishing, &ModelSet),
    light: &LightMap,
    (view, cut): (&FurnitureView, &ViewCut),
) {
    let mut paints = Paints::default();
    let batches = merge(furn, models, light);
    let (count, mut triangles) = (batches.len(), 0);
    for batch in batches {
        triangles += batch.shape.indices.len() / 3;
        let points = batch.shape.positions.iter().map(|&p| Vec3::from(p));
        let room = InRoom::new(batch.node, hull(points), false);
        let material = paints.of(&batch.surface, materials, light);
        let mesh = meshes.add(batch.shape.mesh());
        let item = FurnitureItem {
            building: batch.building,
            floor: batch.floor,
            marker: false,
        };
        let place = item.building.as_deref().unwrap_or("aussen");
        commands.spawn((
            Name::new(format!("modell {place} {}", item.floor)),
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Shared(batch.name.to_string()),
            NotShadowCaster,
            room,
            view.visibility(cut, &item),
            item,
        ));
    }
    let shadows = merge_shadows(furn, models);
    let mut shadow_triangles = 0;
    if !shadows.is_empty() {
        let material = materials.add(shadow_material());
        for ((building, floor, (node, _)), shadow) in shadows {
            shadow_triangles += shadow.triangles.len();
            let room = InRoom::new(node, hull(shadow.positions.iter().copied()), true);
            let item = FurnitureItem {
                building: building.map(str::to_owned),
                floor,
                marker: false,
            };
            commands.spawn((
                Name::new(format!("schatten {} {floor}", building.unwrap_or("aussen"))),
                Mesh3d(meshes.add(shadow.mesh())),
                MeshMaterial3d(material.clone()),
                RenderLayers::layer(SHADOW_LAYER),
                room,
                view.visibility(cut, &item),
                item,
            ));
        }
    }
    decor::spawn(
        commands,
        meshes,
        materials,
        &mut paints,
        (furn, models),
        light,
        (view, cut),
    );
    if count > 0 {
        let types = models.by_type.len();
        info!(
            "Modelle: {types} Typen, {count} Meshes, {} Materialien, {triangles} Dreiecke, \
             {shadow_triangles} für die Schatten",
            paints.0.len()
        );
    }
}

#[cfg(test)]
pub(crate) mod tests;
