//! Kachelbare Retro-Pixeltexturen für die Graubox (`docs/style/README.md`).
//!
//! Die Graubox nutzt [`crate::light::LightMap`] als `emissive_texture` auf `UV_0`.
//! Um kachelbare Albedo-Texturen damit zu kombinieren, liegen die Welt-UVs der
//! Texturen auf `UV_1` (`base_color_channel: UvChannel::Uv1`), und [`LitTextureExt`]
//! multipliziert das Raumlicht im Fragment-Shader mit der gesampelten Albedo-Farbe.
//! So bleiben die Pixeltexturen sowohl in direkter Sonne als auch im Schatten und in
//! Innenräumen unverfälscht sichtbar.

use std::collections::BTreeMap;
use std::path::Path;

use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    image::{
        CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageSampler,
        ImageSamplerDescriptor, ImageType,
    },
    mesh::UvChannel,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
use city_graybox::coords::mm_to_meters;
use city_graybox::lit::{Facing, LitFace};

use crate::light::LightMap;

/// Kantenlänge einer `128×128`-Texturkachel in Weltmetern (64 px/m).
pub const TILE_METERS: f32 = 2.0;

/// Shader-Pfad für [`LitTextureExt`], über `embedded_asset!` eingebettet.
const SHADER_PATH: &str = "embedded://city_view/textures_lit.wgsl";

/// Erweiterung für [`StandardMaterial`], die das Raumlicht mit der Texturfarbe verrechnet.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct LitTextureExt {}

impl MaterialExtension for LitTextureExt {
    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }
}

/// Texturiertes Graubox-Material mit Raumlicht-Unterstützung.
pub type LitTextureMaterial = ExtendedMaterial<StandardMaterial, LitTextureExt>;

/// Registriert den eingebetteten Shader und das [`MaterialPlugin`] für [`LitTextureMaterial`].
pub struct TexturePlugin;

impl Plugin for TexturePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "textures_lit.wgsl");
        app.add_plugins(MaterialPlugin::<LitTextureMaterial>::default());
    }
}

/// Verfügbare Basistexturen unter `assets/textures/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SurfaceTexture {
    PlasterExterior,
    SidewalkSlabs,
    AsphaltWet,
    WallpaperRaufaser,
    LinoleumKiosk,
    FloorboardsWood,
}

impl SurfaceTexture {
    const ALL: [Self; 6] = [
        Self::PlasterExterior,
        Self::SidewalkSlabs,
        Self::AsphaltWet,
        Self::WallpaperRaufaser,
        Self::LinoleumKiosk,
        Self::FloorboardsWood,
    ];

    fn filename(self) -> &'static str {
        match self {
            Self::PlasterExterior => "plaster_exterior.png",
            Self::SidewalkSlabs => "sidewalk_slabs.png",
            Self::AsphaltWet => "asphalt_wet.png",
            Self::WallpaperRaufaser => "wallpaper_raufaser.png",
            Self::LinoleumKiosk => "linoleum_kiosk.png",
            Self::FloorboardsWood => "floorboards_wood.png",
        }
    }
}

/// Synchron geladene Graubox-Texturen mit Nearest-Neighbor-Repeat-Sampler.
#[derive(Clone, Debug, Default)]
pub struct GrayTextures {
    handles: BTreeMap<SurfaceTexture, Handle<Image>>,
}

impl GrayTextures {
    /// Lädt alle vorhandenen PNGs aus `<assets_dir>/textures/`. Fehlende Dateien werden
    /// stillschweigend übersprungen (die jeweilige Fläche bleibt dann einfarbig).
    pub fn load(assets_dir: &Path, images: &mut Assets<Image>) -> Self {
        let dir = assets_dir.join("textures");
        let mut handles = BTreeMap::new();
        let sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Nearest,
            min_filter: ImageFilterMode::Nearest,
            mipmap_filter: ImageFilterMode::Nearest,
            ..default()
        });
        for kind in SurfaceTexture::ALL {
            let path = dir.join(kind.filename());
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            match Image::from_buffer(
                &bytes,
                ImageType::Extension("png"),
                CompressedImageFormats::NONE,
                true,
                sampler.clone(),
                RenderAssetUsages::RENDER_WORLD,
            ) {
                Ok(image) => {
                    handles.insert(kind, images.add(image));
                }
                Err(err) => {
                    warn!("Textur {} nicht lesbar: {err}", path.display());
                }
            }
        }
        if !handles.is_empty() {
            info!(
                "Graubox-Texturen: {} von {} geladen ({})",
                handles.len(),
                SurfaceTexture::ALL.len(),
                dir.display()
            );
        }
        Self { handles }
    }

    pub fn get(&self, kind: SurfaceTexture) -> Option<Handle<Image>> {
        self.handles.get(&kind).cloned()
    }

    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }
}

/// Erzeugt ein [`LitTextureMaterial`] mit Raumlicht auf `UV_0` und Kacheltextur auf `UV_1`.
pub fn lit_material(light: &LightMap, texture: Handle<Image>) -> LitTextureMaterial {
    let base = light.lit(StandardMaterial {
        base_color: Color::WHITE,
        base_color_texture: Some(texture),
        base_color_channel: UvChannel::Uv1,
        emissive_channel: UvChannel::Uv0,
        perceptual_roughness: 0.9,
        reflectance: 0.2,
        ..default()
    });
    ExtendedMaterial {
        base,
        extension: LitTextureExt {},
    }
}

/// Weltmeter-UVs für eine Ecke auf einer achsparallelen Fläche (1.0 UV = [`TILE_METERS`]).
fn world_uv(pos: [f32; 3], facing: Facing) -> [f32; 2] {
    let [x, y, z] = pos;
    let inv = 1.0 / TILE_METERS;
    match facing {
        Facing::Up | Facing::Down => [x * inv, z * inv],
        Facing::East | Facing::West => [z * inv, -y * inv],
        Facing::North | Facing::South => [x * inv, -y * inv],
    }
}

/// Ergänzt ein aus [`LightMap::faces_mesh`] gebautes Mesh um Weltmeter-UVs auf `UV_1`.
pub fn with_world_uvs(mesh: Mesh, faces: &[LitFace]) -> Mesh {
    let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(faces.len() * 4);
    for face in faces {
        for corner in face.quad {
            let pos = corner.map(mm_to_meters);
            uvs.push(world_uv(pos, face.facing));
        }
    }
    mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uvs)
}
