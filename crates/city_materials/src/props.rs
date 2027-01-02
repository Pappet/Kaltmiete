//! Material zusammengefasster Möbel und Türen ([`Shared`], Notiz 0069, Punkt 10).
//!
//! Alle Ecken eines Dings nennen dessen Nummer, eine kleine Textur den Zustand dazu. Wo eine
//! Auflage bei welchem Zustand erscheint, rechnet [`spots_image`] beim Start aus. Die Daten
//! aller Materialien liegen in gemeinsamen Feldern (bindless), damit Bevy gebündelt zeichnet.

use std::collections::BTreeMap;

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::image::Image;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::shader::ShaderRef;
use city_content::materials::{MAX_OVERLAYS, MaterialsDef, Noise};

use crate::pattern::{MIPS, NOISE, noise_rgba};
use crate::{Materials, NONE, index_of};

/// Breite der Textur mit den Flecken in Texeln. Danach wiederholen sie sich.
const SPOTS: usize = 1024;
const CHANNELS: usize = 4;

#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
struct PropOverlay {
    amount: Vec4,
    look: IVec4,
}

/// Aufbau wie `Prop` in `props.wesl`.
#[derive(ShaderType, Clone, Debug, PartialEq)]
struct PropParams {
    look: IVec4,
    strength: Vec4,
    overlays: [PropOverlay; MAX_OVERLAYS],
}

impl PropParams {
    fn new(def: &MaterialsDef, name: &str) -> Self {
        let mut out = Self {
            look: IVec4::new(NONE, 0, 0, 0),
            strength: Vec4::ZERO,
            overlays: default(),
        };
        let Some(prop) = def.prop(name) else {
            return out;
        };
        if let Some((texture, strength)) = &prop.texture {
            out.look.x = index_of(&def.textures, texture);
            out.look.y = i32::from(prop.upright);
            out.strength.x = *strength;
        }
        for (id, &(good, bad)) in &prop.overlays {
            let Some(o) = def.overlays.get(id) else {
                continue;
            };
            let ramp = o.ramp.as_ref().map_or(NONE, |r| index_of(&def.ramps, r));
            out.overlays[out.look.z as usize] = PropOverlay {
                amount: Vec4::new(good, bad, o.shade, o.roughness.unwrap_or(-1.0)),
                look: IVec4::new(ramp, index_of(&def.overlays, id), 0, 0),
            };
            out.look.z += 1;
        }
        out
    }
}

/// Erweiterung von [`StandardMaterial`] um Auflagen und Maserung.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
#[bind_group_data(PropKey)]
#[data(50, PropParams, binding_array(101))]
#[bindless(index_table(range(50..58), binding(100)))]
pub struct PropExt {
    params: PropParams,
    #[texture(51, dimension = "2d_array")]
    base: Handle<Image>,
    #[texture(52, dimension = "2d_array")]
    spots: Handle<Image>,
    #[texture(53)]
    palette: Handle<Image>,
    #[texture(54)]
    states: Handle<Image>,
    #[texture(55, dimension = "3d")]
    #[sampler(56)]
    field: Option<Handle<Image>>,
    #[texture(57)]
    field_grids: Option<Handle<Image>>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropKey {
    field: bool,
}

impl From<&PropExt> for PropKey {
    fn from(ext: &PropExt) -> Self {
        Self {
            field: ext.field.is_some(),
        }
    }
}

impl From<&PropExt> for PropParams {
    fn from(ext: &PropExt) -> Self {
        ext.params.clone()
    }
}

impl MaterialExtension for PropExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://city_materials/props.wesl".into()
    }

    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if key.bind_group_data.field
            && let Some(fragment) = &mut descriptor.fragment
        {
            fragment.shader_defs.push("FIELD".into());
        }
        Ok(())
    }
}

pub type PropMaterial = ExtendedMaterial<StandardMaterial, PropExt>;

/// Teil vieler zusammengefasster Dinge mit dem Namen seines GLB-Materials. Das Material ist
/// geteilt; welches Ding eine Ecke gehört, steht in `ATTRIBUTE_UV_1` als (Spalte, Zeile) der
/// Zustände aus [`Materials::set_states`]. Das Raster hängt am Mesh, Quellen wirken nicht.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Shared(pub String);

pub fn build(app: &mut App) {
    embedded_asset!(app, "props.wesl");
    app.add_plugins(MaterialPlugin::<PropMaterial>::default());
}

/// Wie `blend` in `layers.wesl`: mischt zwei gleichverteilte Werte wieder gleichverteilt.
fn blend(a: f32, b: f32, share: f32) -> f32 {
    let t = a + (b - a) * share;
    let small = share.min(1.0 - share);
    let large = 1.0 - small;
    if small < 0.001 {
        t
    } else if t < small {
        t * t / (2.0 * small * large)
    } else if t > large {
        1.0 - (1.0 - t) * (1.0 - t) / (2.0 * small * large)
    } else {
        (t - small * 0.5) / large
    }
}

/// Ab welchem Anteil eine Auflage ein Texel bedeckt: je Auflage ein Kanal, vier je Lage, mit
/// allen Mipstufen. 1 heißt nie.
fn spots(def: &MaterialsDef) -> Vec<u8> {
    let noise = noise_rgba();
    let at = |x: usize, y: usize, salt: usize, channel: usize| {
        let (x, y) = ((x + salt * 37) % NOISE, (y + salt * 91) % NOISE);
        f32::from(noise[(y * NOISE + x) * 4 + channel]) / 255.0
    };
    let kinds: Vec<_> = def
        .overlays
        .values()
        .map(|o| (o.noise, o.fineness))
        .collect();
    let mut out = Vec::new();
    for layer in 0..MAX_OVERLAYS / CHANNELS {
        for mip in 0..MIPS {
            let (step, calm) = (1 << mip, 1.0 - 0.2 * mip as f32);
            for cell in 0..(SPOTS >> mip) * (SPOTS >> mip) {
                let x = cell % (SPOTS >> mip) * step + step / 2;
                let y = cell / (SPOTS >> mip) * step + step / 2;
                for i in layer * CHANNELS..(layer + 1) * CHANNELS {
                    let limit = match kinds.get(i) {
                        None => 1.0,
                        Some((Noise::Patch, fineness)) => {
                            // Das doppelt so grobe Feld verdeckt, dass sich das Rauschen wiederholt.
                            let slow = at(x / 2, y / 2, 82 + i, 0);
                            let wide = blend(at(x, y, 11 + i, 0), slow, 0.45);
                            blend(wide, at(x, y, 23 + i, 1), fineness * calm)
                        }
                        Some((Noise::Streak, _)) => {
                            blend(at(x, y, 11 + i, 2), at(x, y, 23 + i, 0), 0.35)
                        }
                        Some((Noise::Crack, _)) if mip > 1 => 1.0,
                        Some((Noise::Crack, _)) => at(x, y, 0, 3),
                    };
                    out.push((limit * 255.0).round() as u8);
                }
            }
        }
    }
    out
}

/// Die Textur zu [`spots`], 11 MB.
pub fn spots_image(def: &MaterialsDef) -> Image {
    let size = Extent3d {
        width: SPOTS as u32,
        height: SPOTS as u32,
        depth_or_array_layers: (MAX_OVERLAYS / CHANNELS) as u32,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(spots(def));
    image.texture_descriptor.mip_level_count = MIPS as u32;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image
}

/// Teile mit [`Shared`] tauschen ihr Material gegen das geteilte mit Auflagen: eines je
/// bisherigem Material und Eintrag in `props`.
#[allow(clippy::type_complexity)]
pub fn dress_shared(
    mut commands: Commands,
    materials: Res<Materials>,
    standard: Res<Assets<StandardMaterial>>,
    mut props: ResMut<Assets<PropMaterial>>,
    mut known: Local<BTreeMap<(AssetId<StandardMaterial>, String), Handle<PropMaterial>>>,
    parts: Query<(Entity, &Shared, &MeshMaterial3d<StandardMaterial>)>,
) {
    for (entity, Shared(name), plain) in &parts {
        let Some(base) = standard.get(&plain.0) else {
            continue;
        };
        let key = materials.def.prop_key(name).unwrap_or_default().to_owned();
        let material = known.entry((plain.0.id(), key)).or_insert_with(|| {
            props.add(PropMaterial {
                base: base.clone(),
                extension: PropExt {
                    params: PropParams::new(&materials.def, name),
                    base: materials.base.clone(),
                    spots: materials.spots.clone(),
                    palette: materials.palette.clone(),
                    states: materials.states.clone(),
                    field: materials.field.as_ref().map(|f| f.light.clone()),
                    field_grids: materials.field.as_ref().map(|f| f.grids.clone()),
                },
            })
        });
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(material.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bei einem Anteil von 0,3 liegen etwa 30 % der Fläche unter Schmutz.
    #[test]
    fn spots_cover_their_share() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let def = MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap();
        let data = spots(&def);
        let texels: usize = (0..MIPS).map(|m| (SPOTS >> m) * (SPOTS >> m)).sum();
        assert_eq!(data.len(), texels * MAX_OVERLAYS);
        for (i, (id, o)) in def.overlays.iter().enumerate() {
            if o.noise != Noise::Patch {
                continue;
            }
            let start = i / CHANNELS * texels * CHANNELS + i % CHANNELS;
            let near = data[start..].iter().step_by(CHANNELS).take(SPOTS * SPOTS);
            let covered = near.filter(|&&limit| limit < 77).count() as f32;
            let share = covered / (SPOTS * SPOTS) as f32;
            assert!((share - 0.3).abs() < 0.06, "{id}: {share}");
        }
    }

    #[test]
    fn params_name_only_what_sticks() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let def = MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap();
        let door = PropParams::new(&def, "door_beech");
        assert_eq!(door.look.x, index_of(&def.textures, "grain"));
        assert_eq!((door.look.y, door.look.z), (1, 2));
        let clean = PropParams::new(&def, "bread");
        assert_eq!((clean.look.x, clean.look.z), (NONE, 0));
    }
}
