//! Schichtmaterial (Notiz 0069): Bauflächen aus Stapeln, Modelle mit generischen Auflagen,
//! und beides nimmt Rücksicht auf die Umgebung.
//!
//! - [`Layered`] macht aus einem Mesh eine Baufläche (`surfaces`) oder ein Modellteil
//!   (`props`); [`LayeredModel`] erledigt das für alle Teile eines GLB.
//! - [`Source`] macht aus einer Entity eine Quelle (`sources`), etwa eine Mülltonne.
//!
//! Der Shader rechnet die Masken je Texel. Steht eine Quelle woanders oder ändert sich der
//! Zustand, ändern sich nur Zahlen im Material, keine Texturen und keine Meshes.

mod atlas;
mod bake;
mod depth;
pub mod pattern;
mod props;

use std::cmp::Ordering;

pub use crate::depth::Walls;
use crate::props::dress_shared;
pub use crate::props::{PropMaterial, Shared};
use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    camera::primitives::Aabb,
    gltf::GltfMaterialName,
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
        TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
        TextureViewDimension,
    },
    shader::{ShaderRef, load_shader_library},
};
use city_content::materials::{
    Aging, Breaks, MAX_COLORED_OVERLAYS, MAX_LAYERS, MAX_OVERLAYS, MaterialsDef, Noise, RAMP_STEPS,
    SourceShape, aged, parse_color,
};
use std::collections::BTreeMap;

use crate::{
    atlas::{Pages, Rect},
    bake::Order,
};

/// So viele Quellen wirken höchstens auf ein Mesh.
pub const MAX_SOURCES: usize = 32;
const SHADER_PATH: &str = "embedded://city_materials/layered.wesl";
const NONE: i32 = -1;
/// Farben, die eine Fläche höchstens zeigt: Schichten, ihre Fugen, dann Auflagen.
const SLOTS: usize = FIRST_OVERLAY + MAX_COLORED_OVERLAYS;
const FIRST_OVERLAY: usize = 2 * MAX_LAYERS;

#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
struct LayerParams {
    wear: Vec4,
    look: IVec4,
    piece: IVec4,
}

#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
struct OverlayParams {
    amount: Vec4,
    look: IVec4,
}

#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
struct SourceParams {
    lo: Vec4,
    hi: Vec4,
    effects_a: Vec4,
    effects_b: Vec4,
    wear: Vec4,
}

/// Aufbau wie `Params` in `layers.wesl`.
#[derive(ShaderType, Clone, Debug, Default, PartialEq)]
struct Params {
    texture_from_world: Mat4,
    world_from_texture: Mat4,
    counts: IVec4,
    layers: [LayerParams; MAX_LAYERS],
    overlays: [OverlayParams; MAX_OVERLAYS],
    sources: [SourceParams; MAX_SOURCES],
    slots: [Vec4; SLOTS],
}

impl Params {
    /// Gibt jeder Farbe ihren Platz in `slots`: Schichten, Fugen, Auflagen mit eigener Rampe.
    /// Mehr als vier davon verbietet `MaterialsDef::load`.
    fn number_colors(&mut self) {
        let wet = self.overlays.iter().map(|o| o.amount.z);
        let wet = wet.filter(|r| *r >= 0.0).fold(1.0, f32::min);
        let slot = |ramp: i32, dry: f32| Vec4::new(ramp as f32, dry, wet, 0.0);
        for (i, layer) in self.layers.iter_mut().enumerate() {
            layer.piece.w = (MAX_LAYERS + i) as i32;
            self.slots[i] = slot(layer.look.y, -1.0);
            self.slots[MAX_LAYERS + i] = slot(layer.look.z.max(0), -1.0);
        }
        let colored = self.overlays.iter_mut().filter(|o| o.look.x != NONE);
        for (i, overlay) in colored.enumerate().take(MAX_COLORED_OVERLAYS) {
            overlay.look.z = (FIRST_OVERLAY + i) as i32;
            self.slots[FIRST_OVERLAY + i] = slot(overlay.look.x, overlay.amount.z);
        }
    }
}

/// Erweiterung von [`StandardMaterial`] um Schichten und Auflagen.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
#[bind_group_data(LayeredKey)]
pub struct LayeredExt {
    #[uniform(100)]
    params: Params,
    #[texture(101, dimension = "2d_array")]
    base: Handle<Image>,
    #[texture(102)]
    noise: Handle<Image>,
    #[texture(103)]
    palette: Handle<Image>,
    #[texture(105, dimension = "2d_array", sample_type = "u_int")]
    atlas: Handle<Image>,
    #[texture(106, dimension = "3d")]
    #[sampler(107)]
    field: Option<Handle<Image>>,
    #[texture(108)]
    field_grids: Option<Handle<Image>>,
    /// Die Texel stehen fertig im Atlas.
    baked: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayeredKey {
    baked: bool,
    field: bool,
}

impl From<&LayeredExt> for LayeredKey {
    fn from(ext: &LayeredExt) -> Self {
        Self {
            baked: ext.baked,
            field: ext.field.is_some(),
        }
    }
}

impl MaterialExtension for LayeredExt {
    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(fragment) = &mut descriptor.fragment {
            if key.bind_group_data.baked {
                fragment.shader_defs.push("BAKED".into());
            }
            if key.bind_group_data.field {
                fragment.shader_defs.push("FIELD".into());
            }
        }
        Ok(())
    }
}

pub type LayeredMaterial = ExtendedMaterial<StandardMaterial, LayeredExt>;

/// Woraus ein Mesh besteht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Baufläche mit Schichten. Das Raster liegt fest in der Welt, damit es über Mesh-Grenzen
    /// hinweg passt.
    Surface(String),
    /// Baufläche, deren Raster am Mesh hängt, etwa eine Dachschräge.
    TiltedSurface(String),
    /// Modellteil mit dem Namen seines GLB-Materials. Das Raster wandert mit.
    Prop(String),
}

/// Abgeschlossener Bereich, in dem Quellen wirken. Welche Zahl wofür steht, legt fest, wer
/// die Meshes erzeugt; ohne Angabe liegt alles in Zone 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zone(pub u32);

/// Schichtmaterial an einem Mesh. Zustand und Zone dürfen sich ändern, die Art einer Baufläche
/// und ihr Ort nicht: Sie steht dann schon im Atlas.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Layered {
    pub kind: Kind,
    /// 1 = gut, 0 = verfallen.
    pub condition: f32,
    /// Gleiche Zahl, gleiches Zufallsmuster.
    pub seed: u16,
    /// Diese Quelle wirkt nicht auf das Mesh: Die Tonne steht nicht in ihrem eigenen Dreck.
    pub ignores: Option<Entity>,
    /// Nur Quellen derselben Zone wirken: Der Herd verdreckt nicht die Wand der Nachbarn.
    pub zone: Zone,
}

impl Layered {
    pub fn new(kind: Kind, condition: f32, seed: u16) -> Self {
        Self {
            kind,
            condition,
            seed,
            ignores: None,
            zone: Zone::default(),
        }
    }
}

/// Lage, in der eine Baufläche zu sehen ist. Nötig, wenn ihr `Transform` davon abweicht, solange
/// die Kamera sie nicht zeigt: Atlas und Tiefe entstehen beim ersten Bild, und dann kann sie
/// gerade anders stehen.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct SeenAt(pub GlobalTransform);

/// Gibt allen Teilen des GLB darunter ein Schichtmaterial, sobald es geladen ist.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LayeredModel {
    pub condition: f32,
    pub seed: u16,
}

/// Quelle in der Umgebung: Name aus `sources` und Quader im Raum der Entity.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Source {
    pub kind: String,
    pub min: Vec3,
    pub max: Vec3,
    pub zone: Zone,
}

/// Licht je Ort statt je Raum (Notiz 0101, Messprobe): Es verteilt das Licht, das die
/// Lichttextur einem Raum gibt, auf seine Messpunkte.
#[derive(Clone, Debug)]
pub struct LightField {
    /// 3D-Textur, je Raum ein Gitter: X und Z der Welt liegen in X und Y, die Höhe in Z, dort
    /// sechs Richtungen übereinander (−X +X −Y +Y −Z +Z). Werte als Wurzel, 1 heißt 4-fach.
    pub light: Handle<Image>,
    /// Eine Spalte je Raum wie in der Lichttextur, drei Zeilen: erster Messpunkt und Abstand
    /// in Metern, erstes Texel, Messpunkte je Achse.
    pub grids: Handle<Image>,
}

/// Definitionen und die daraus gebauten Texturen.
#[derive(Resource)]
pub struct Materials {
    pub def: MaterialsDef,
    base: Handle<Image>,
    noise: Handle<Image>,
    palette: Handle<Image>,
    states: Handle<Image>,
    spots: Handle<Image>,
    atlas: Handle<Image>,
    field: Option<LightField>,
    pages: Pages,
    orders: Vec<Order>,
    /// Geteilte Materialien fertiger Flächen, je Baufläche und bisherigem Material.
    shared: BTreeMap<(String, Option<AssetId<StandardMaterial>>), Handle<LayeredMaterial>>,
}

/// Fläche im Atlas. Ändern sich Zustand oder Quellen, rechnet die Grafikkarte nur sie neu.
#[derive(Component)]
struct Baked {
    rects: Vec<Rect>,
    params: Option<Box<Params>>,
}

/// Registriert Shader, Texturen und Systeme.
pub struct LayeredMaterialPlugin(pub MaterialsDef);

impl Plugin for LayeredMaterialPlugin {
    fn build(&self, app: &mut App) {
        load_shader_library!(app, "grid.wesl");
        load_shader_library!(app, "field.wesl");
        load_shader_library!(app, "layers.wesl");
        embedded_asset!(app, "layered.wesl");
        bake::build(app);
        props::build(app);
        depth::build(app);
        app.add_plugins(MaterialPlugin::<LayeredMaterial>::default());
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let materials = Materials::build(self.0.clone(), &mut images);
        app.insert_resource(materials).add_systems(
            PostUpdate,
            (dress_models, dress_shared, lay_out, update_materials)
                .chain()
                .after(TransformSystems::Propagate)
                .after(bevy::camera::visibility::VisibilitySystems::CalculateBounds),
        );
    }
}

fn index_of<T>(map: &BTreeMap<String, T>, id: &str) -> i32 {
    let at = map.keys().position(|k| k == id);
    at.and_then(|i| i32::try_from(i).ok()).unwrap_or(NONE)
}

fn flat(width: usize, height: usize, data: Vec<u8>, format: TextureFormat) -> Image {
    let size = Extent3d {
        width: width as u32,
        height: height as u32,
        depth_or_array_layers: 1,
    };
    let usage = RenderAssetUsages::RENDER_WORLD;
    Image::new(size, TextureDimension::D2, data, format, usage)
}

/// Ein Byte je Zustand, auch in der Hauptwelt: [`Materials::set_states`] vergleicht damit.
fn states_image(width: usize, data: Vec<u8>) -> Image {
    let height = data.len() / width;
    let mut image = flat(width, height, data, TextureFormat::R8Unorm);
    image.asset_usage = RenderAssetUsages::default();
    image
}

/// Leerer Atlas; füllen wird ihn die Grafikkarte.
fn atlas_image(pages: Pages, width: i32) -> Image {
    let size = Extent3d {
        width: width as u32,
        height: pages.height as u32,
        depth_or_array_layers: pages.count as u32,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        TextureFormat::R8Uint,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = None;
    image.texture_descriptor.mip_level_count = atlas::MIPS;
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image
}

impl Materials {
    /// Baut die drei Texturen, die sich alle Materialien teilen.
    pub fn build(def: MaterialsDef, images: &mut Assets<Image>) -> Self {
        let textures = def.textures.values().enumerate();
        let data = textures
            .flat_map(|(i, t)| pattern::texture_rg(t.pattern, 100 * (i as u32 + 1)))
            .collect();
        let size = Extent3d {
            width: pattern::TILE as u32,
            height: pattern::TILE as u32,
            depth_or_array_layers: def.textures.len() as u32,
        };
        let mut base = Image::new_uninit(
            size,
            TextureDimension::D2,
            TextureFormat::Rg8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        base.data = Some(data);
        base.texture_descriptor.mip_level_count = pattern::MIPS as u32;
        base.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        });

        let colors = def.ramps.values().flatten();
        let palette = colors
            .flat_map(|c| {
                // Beim Laden geprüft.
                let [r, g, b] = parse_color(c).unwrap_or_default();
                [r, g, b, 255]
            })
            .collect();
        let palette = flat(
            RAMP_STEPS,
            def.ramps.len(),
            palette,
            TextureFormat::Rgba8UnormSrgb,
        );
        let noise = flat(
            pattern::NOISE,
            pattern::NOISE,
            pattern::noise_rgba(),
            TextureFormat::Rgba8Unorm,
        );
        Self {
            base: images.add(base),
            noise: images.add(noise),
            palette: images.add(palette),
            states: images.add(states_image(1, vec![255])),
            spots: images.add(props::spots_image(&def)),
            atlas: images.add(atlas_image(
                Pages {
                    height: 32,
                    count: 1,
                },
                32,
            )),
            field: None,
            pages: Pages::default(),
            orders: Vec::new(),
            shared: BTreeMap::new(),
            def,
        }
    }

    /// Ab jetzt lesen neue Materialien ihr Licht aus `field`. Das muss vor dem ersten Bild
    /// geschehen, fertige Materialien bleiben, wie sie sind.
    pub fn set_light_field(&mut self, field: LightField) {
        self.field = Some(field);
    }

    /// Setzt den Zustand (1 = gut, 0 = verfallen) aller Dinge mit [`Shared`], je Zeile gleich
    /// viele. Die Größe muss vor dem ersten Bild feststehen: Danach schreibt Bevy in dieselbe
    /// Textur, und kein Material wird neu gebaut.
    pub fn set_states(&self, images: &mut Assets<Image>, width: usize, states: &[f32]) {
        debug_assert!(states.len().is_multiple_of(width.max(1)));
        let byte = |s: &f32| (s.clamp(0.0, 1.0) * 255.0).round() as u8;
        let data: Vec<u8> = states.iter().map(byte).collect();
        let same = |image: &Image| image.data.as_ref() == Some(&data);
        if data.is_empty() || images.get(&self.states).is_none_or(same) {
            return;
        }
        if let Some(mut image) = images.get_mut(&self.states) {
            *image = states_image(width, data);
        }
    }

    /// Die Bytes aus [`Self::set_states`].
    pub fn states<'a>(&self, images: &'a Assets<Image>) -> &'a [u8] {
        let image = images.get(&self.states);
        image.and_then(|i| i.data.as_deref()).unwrap_or_default()
    }

    fn material(
        &self,
        base: Option<StandardMaterial>,
        params: Params,
        baked: bool,
    ) -> LayeredMaterial {
        LayeredMaterial {
            base: base.unwrap_or_else(|| StandardMaterial {
                perceptual_roughness: 0.92,
                reflectance: 0.2,
                ..default()
            }),
            extension: LayeredExt {
                params,
                base: self.base.clone(),
                noise: self.noise.clone(),
                palette: self.palette.clone(),
                atlas: self.atlas.clone(),
                field: self.field.as_ref().map(|f| f.light.clone()),
                field_grids: self.field.as_ref().map(|f| f.grids.clone()),
                baked,
            },
        }
    }

    fn layers(&self, surface: &str, condition: f32) -> Vec<LayerParams> {
        let layers = self.def.surfaces.get(surface).map(|s| s.layers.as_slice());
        let layers = layers.unwrap_or_default().iter();
        layers
            .filter_map(|layer| {
                let texture = self.def.textures.get(&layer.texture)?;
                let ramp = layer.ramp.as_ref().unwrap_or(&texture.ramp);
                let joint = texture.joint.as_ref();
                let [w, h] = pattern::piece(texture.pattern).map(|v| v as i32);
                Some(LayerParams {
                    wear: Vec4::new(
                        aged(layer.wear, condition),
                        layer.thickness,
                        layer.fineness,
                        0.0,
                    ),
                    look: IVec4::new(
                        index_of(&self.def.textures, &layer.texture),
                        index_of(&self.def.ramps, ramp),
                        joint.map_or(NONE, |j| index_of(&self.def.ramps, j)),
                        i32::from(layer.breaks == Breaks::Piece),
                    ),
                    piece: IVec4::new(w, h, pattern::row_shift(texture.pattern) as i32, 0),
                })
            })
            .collect()
    }

    /// Alle Auflagen in fester Reihenfolge; was nicht haftet, hat einen negativen Anteil.
    fn overlays(&self, sticks: &BTreeMap<String, Aging>, condition: f32) -> Vec<OverlayParams> {
        let all = self.def.overlays.iter();
        all.map(|(id, o)| {
            let amount = sticks.get(id).map_or(-1.0, |&a| aged(a, condition));
            let ramp = o.ramp.as_ref();
            OverlayParams {
                amount: Vec4::new(amount, o.shade, o.roughness.unwrap_or(-1.0), o.fineness),
                look: IVec4::new(
                    ramp.map_or(NONE, |r| index_of(&self.def.ramps, r)),
                    match o.noise {
                        Noise::Patch => 0,
                        Noise::Streak => 1,
                        Noise::Crack => 2,
                    },
                    0,
                    0,
                ),
            }
        })
        .collect()
    }

    /// Eine Quelle mit ihrem Quader in der Welt; `None`, wenn es die Art nicht gibt.
    fn source(&self, kind: &str, (lo, hi): (Vec3, Vec3)) -> Option<SourceParams> {
        let def = self.def.sources.get(kind)?;
        let shape = match def.shape {
            SourceShape::Around => 0.0,
            SourceShape::Below => 1.0,
            SourceShape::Above => 2.0,
        };
        let mut effects = [0.0; MAX_OVERLAYS];
        for (slot, id) in effects.iter_mut().zip(self.def.overlays.keys()) {
            *slot = def.effects.get(id).copied().unwrap_or(0.0);
        }
        let [a, b, c, d, e, f, g, h] = effects;
        Some(SourceParams {
            lo: lo.extend(def.reach),
            hi: hi.extend(shape),
            effects_a: Vec4::new(a, b, c, d),
            effects_b: Vec4::new(e, f, g, h),
            wear: Vec4::new(def.wear, 0.0, 0.0, 0.0),
        })
    }

    fn params(
        &self,
        layered: &Layered,
        place: &GlobalTransform,
        sources: &[SourceParams],
    ) -> Params {
        let (stack, overlays) = match &layered.kind {
            Kind::Surface(id) | Kind::TiltedSurface(id) => (
                self.layers(id, layered.condition),
                self.def.surfaces.get(id).map(|s| &s.overlays),
            ),
            Kind::Prop(name) => (Vec::new(), self.def.prop(name).map(|p| &p.overlays)),
        };
        let world_from_texture = match layered.kind {
            Kind::Surface(_) => Mat4::IDENTITY,
            // Ohne Skalierung, damit ein Texel überall gleich groß ist.
            Kind::TiltedSurface(_) | Kind::Prop(_) => {
                let (_, rotation, translation) = place.to_scale_rotation_translation();
                Mat4::from_rotation_translation(rotation, translation)
            }
        };
        let nothing = BTreeMap::new();
        let overlays = self.overlays(overlays.unwrap_or(&nothing), layered.condition);
        let mut params = Params {
            texture_from_world: world_from_texture.inverse(),
            world_from_texture,
            counts: IVec4::new(
                stack.len() as i32,
                overlays.len() as i32,
                sources.len() as i32,
                i32::from(layered.seed),
            ),
            ..default()
        };
        params.layers[..stack.len()].copy_from_slice(&stack);
        if let Kind::Prop(name) = &layered.kind
            && let Some(prop) = self.def.prop(name)
            && let Some((texture, strength)) = &prop.texture
        {
            params.layers[0].look.y = i32::from(prop.upright);
            params.layers[0].look.x = index_of(&self.def.textures, texture);
            params.layers[0].wear.x = *strength;
        }
        params.overlays[..overlays.len()].copy_from_slice(&overlays);
        params.number_colors();
        params.sources[..sources.len()].copy_from_slice(sources);
        params
    }
}

/// Quader in der Welt, der einen gedrehten Quader umschließt.
fn world_box(place: &GlobalTransform, min: Vec3, max: Vec3) -> (Vec3, Vec3) {
    let affine = place.affine();
    let center = affine.transform_point3((min + max) / 2.0);
    let half = (max - min) / 2.0;
    let m = affine.matrix3;
    let half = Vec3::from(m.x_axis.abs()) * half.x
        + Vec3::from(m.y_axis.abs()) * half.y
        + Vec3::from(m.z_axis.abs()) * half.z;
    (center - half, center + half)
}

fn gap((alo, ahi): (Vec3, Vec3), (blo, bhi): (Vec3, Vec3)) -> f32 {
    (alo - bhi).max(blo - ahi).max(Vec3::ZERO).length()
}

/// Teile frisch geladener Modelle bekommen [`Layered`] mit dem Namen ihres Materials.
#[allow(clippy::type_complexity)]
fn dress_models(
    mut commands: Commands,
    parts: Query<(Entity, &GltfMaterialName), (With<Mesh3d>, Without<Layered>)>,
    parents: Query<&ChildOf>,
    models: Query<&LayeredModel>,
) {
    for (part, name) in &parts {
        let owner = parents.iter_ancestors(part).find(|&e| models.contains(e));
        let Some((owner, model)) = owner.and_then(|e| Some((e, models.get(e).ok()?))) else {
            continue;
        };
        commands.entity(part).insert(Layered {
            kind: Kind::Prop(name.0.clone()),
            condition: model.condition,
            seed: model.seed,
            ignores: Some(owner),
            zone: Zone::default(),
        });
    }
}

/// Teilt allen Bauflächen, die beim ersten Mal da sind, ihren Platz im Atlas zu. Was später
/// kommt, schräg liegt oder zu groß ist, rechnet der Shader weiter in jedem Bild.
fn lay_out(
    mut commands: Commands,
    mut materials: ResMut<Materials>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut walls: ResMut<depth::Walls>,
    parts: Query<(Entity, &Layered, &Mesh3d, &GlobalTransform, Option<&SeenAt>)>,
) {
    if materials.pages != Pages::default() {
        return;
    }
    let flat = parts
        .iter()
        .filter_map(|(entity, layered, mesh, place, seen)| {
            let place = seen.map_or(place, |seen| &seen.0);
            let faces = match layered.kind {
                Kind::Surface(_) => atlas::faces(meshes.get(&mesh.0)?, place)?,
                _ => return None,
            };
            Some((entity, mesh.0.clone(), *place, faces))
        });
    let flat: Vec<_> = flat.collect();
    let all: Vec<_> = flat.iter().flat_map(|(.., faces)| faces).collect();
    if all.is_empty() {
        return;
    }
    let (pages, rects) = atlas::pack(&all);
    let mut rects = rects.into_iter();
    let surfaces = flat.len();
    for (entity, handle, place, faces) in flat {
        let rects: Vec<Rect> = rects.by_ref().take(faces.len()).collect();
        let parts: Vec<_> = faces.into_iter().zip(rects.iter().copied()).collect();
        // Ohne Meldung: Neu ist das Mesh ohnehin, und nach dem ersten Bild hat Bevy seine
        // Daten nicht mehr.
        if let Some(mesh) = meshes.get_mut_untracked(&handle) {
            walls.add(entity, mesh, &place);
            let corners = atlas::corners(mesh, &place, &parts);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, corners);
        }
        let params = None;
        commands.entity(entity).insert(Baked { rects, params });
    }
    if let Some(mut image) = images.get_mut(&materials.atlas) {
        *image = atlas_image(pages, atlas::WIDTH);
    }
    materials.pages = pages;
    let bytes = |mip: u32| i64::from(atlas::WIDTH >> mip) * i64::from(pages.height >> mip);
    let bytes = (0..atlas::MIPS).map(bytes).sum::<i64>() * i64::from(pages.count);
    info!(
        "Schichtmaterial: {surfaces} Meshes vorab gerechnet, {} MB Grafikspeicher",
        bytes / 1_000_000
    );
}

type Part = (
    Entity,
    &'static Layered,
    &'static GlobalTransform,
    Option<&'static Aabb>,
    Option<&'static MeshMaterial3d<StandardMaterial>>,
    Option<&'static MeshMaterial3d<LayeredMaterial>>,
    Option<&'static mut Baked>,
);

/// Rechnet die Materialien neu, wenn sich ein Teil, sein Ort oder eine Quelle geändert hat.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update_materials(
    mut commands: Commands,
    mut materials: ResMut<Materials>,
    standard: Res<Assets<StandardMaterial>>,
    mut layered: ResMut<Assets<LayeredMaterial>>,
    mut parts: Query<Part>,
    sources: Query<(Entity, &Source, &GlobalTransform)>,
    changed_parts: Query<
        Entity,
        (
            With<Layered>,
            Or<(Changed<Layered>, Changed<GlobalTransform>, Added<Aabb>)>,
        ),
    >,
    changed_sources: Query<
        (),
        (
            With<Source>,
            Or<(Changed<Source>, Changed<GlobalTransform>)>,
        ),
    >,
    mut removed: RemovedComponents<Source>,
) {
    let all = !changed_sources.is_empty() || removed.read().count() > 0;
    if !all && changed_parts.is_empty() {
        return;
    }
    let known: Vec<_> = sources
        .iter()
        .filter_map(|(entity, source, place)| {
            let bounds = world_box(place, source.min, source.max);
            let params = materials.source(&source.kind, bounds);
            if params.is_none() {
                warn_once!("Quelle „{}“ steht nicht in `sources`", source.kind);
            }
            Some(((entity, source.zone), bounds, params?))
        })
        .collect();
    for (entity, part, place, aabb, plain, own, baked) in &mut parts {
        if !all && !changed_parts.contains(entity) {
            continue;
        }
        let bounds = aabb.map(|b| world_box(place, b.min().into(), b.max().into()));
        let mut near: Vec<_> = known
            .iter()
            .filter(|((source, zone), ..)| part.ignores != Some(*source) && part.zone == *zone)
            .map(|(_, at, params)| (bounds.map_or(0.0, |b| gap(b, *at)), params))
            .filter(|(gap, params)| *gap < params.lo.w)
            .collect();
        // Die nächsten zuerst; bei Gleichstand nach dem Ort, nie nach der Entity.
        near.sort_by(|(a, x), (b, y)| {
            let place = |p: &SourceParams| p.lo.to_array().map(f32::to_bits);
            a.partial_cmp(b)
                .unwrap_or(Ordering::Equal)
                .then_with(|| place(x).cmp(&place(y)))
        });
        if near.len() > MAX_SOURCES {
            warn_once!("Mehr als {MAX_SOURCES} Quellen an einem Mesh, die fernsten fehlen");
            near.truncate(MAX_SOURCES);
        }
        let near: Vec<_> = near.into_iter().map(|(_, params)| *params).collect();
        let params = materials.params(part, place, &near);
        if let (Some(mut baked), Kind::Surface(surface)) = (baked, &part.kind) {
            if baked.params.as_deref() == Some(&params) {
                continue;
            }
            // Zustand und Quellen stecken in den Texeln, das Material kennt nur die Farben.
            let plain_id = plain.map(|m| m.0.id());
            let known = own.map(|m| m.0.clone());
            if known.is_none() {
                let key = (surface.clone(), plain_id);
                let material = match materials.shared.get(&key) {
                    Some(material) => material.clone(),
                    None => {
                        let base = plain.and_then(|m| standard.get(&m.0)).cloned();
                        let all = Params {
                            sources: default(),
                            counts: IVec4::ZERO,
                            ..params.clone()
                        };
                        let material = layered.add(materials.material(base, all, true));
                        materials.shared.insert(key, material.clone());
                        material
                    }
                };
                commands
                    .entity(entity)
                    .remove::<MeshMaterial3d<StandardMaterial>>()
                    .insert(MeshMaterial3d(material));
            }
            materials.orders.push(Order {
                params: params.clone(),
                rects: baked.rects.clone(),
            });
            baked.params = Some(Box::new(params));
            continue;
        }
        if let Some(own) = own {
            if layered
                .get(&own.0)
                .is_some_and(|m| m.extension.params != params)
                && let Some(mut material) = layered.get_mut(&own.0)
            {
                material.extension.params = params;
            }
            continue;
        }
        let base = plain.and_then(|m| standard.get(&m.0)).cloned();
        let material = layered.add(materials.material(base, params, false));
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(material));
    }
}

#[cfg(test)]
mod tests;
