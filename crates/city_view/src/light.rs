//! Lichttextur: Helligkeit je Raum und Blickrichtung (Issue #126).
//!
//! Umgebungslicht gilt in Bevy für das ganze Bild, nie für einen Raum. Alle
//! Flächen sind aber einfarbig. Deshalb trägt [`LightMap`] eine kleine Textur mit
//! einer Spalte je Raum und einer Zeile je [`Facing`], und jede Fläche zeigt mit
//! allen Ecken auf die **Mitte ihres Texels**. Als `emissive_texture` ersetzt sie
//! das Umgebungslicht: Ein Texel ändert genau die Flächen eines Raums mit einer
//! Blickrichtung, die Materialien bleiben unberührt.
//!
//! Ein weißes Texel ist so hell wie weißes Umgebungslicht der Stärke
//! [`AMBIENT_BRIGHTNESS`]. Das Umgebungslicht des Spiels ist bläulich; ihm
//! entspricht ein Texel in [`AMBIENT_COLOR`]. So bleibt Platz für warmes Licht.
//!
//! Im Spiel ist die Textur noch nicht eingeschaltet (`graybox::spawn` bekommt
//! `None`).
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "wird mit dem Raumlicht eingeschaltet")
)]

use std::collections::BTreeMap;

use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use city_core::PlaceId;
use city_graybox::coords::mm_to_meters;
use city_graybox::lit::{Facing, LitFace};

use crate::graybox::{self, Cuboid};

/// Farbe des Umgebungslichts.
pub const AMBIENT_COLOR: Color = Color::srgb(0.85, 0.90, 1.0);
/// Stärke des Umgebungslichts.
pub const AMBIENT_BRIGHTNESS: f32 = 500.0;

/// Zeilen der Textur: eine je [`Facing`].
const ROWS: u32 = Facing::ALL.len() as u32;

/// Die Lichttextur. Spalte 0 ist draußen, danach kommen die Räume nach `PlaceId`.
#[derive(Resource, Clone, Debug)]
pub struct LightMap {
    image: Handle<Image>,
    columns: BTreeMap<PlaceId, u32>,
}

impl LightMap {
    /// Schwarze Textur für `rooms`. Außenzonen gehören nicht hinein, sie sind
    /// draußen.
    pub fn new(images: &mut Assets<Image>, rooms: impl IntoIterator<Item = PlaceId>) -> Self {
        let mut columns: BTreeMap<PlaceId, u32> = rooms.into_iter().map(|p| (p, 0)).collect();
        for (column, i) in columns.values_mut().zip(1..) {
            *column = i;
        }
        let size = Extent3d {
            width: columns.len() as u32 + 1,
            height: ROWS,
            depth_or_array_layers: 1,
        };
        let mut image = Image::new_fill(
            size,
            TextureDimension::D2,
            &[0, 0, 0, 255],
            TextureFormat::Rgba8UnormSrgb,
            // Auch in der Hauptwelt: `paint` vergleicht mit dem letzten Stand.
            RenderAssetUsages::default(),
        );
        // Mit linearem Filter färbt ein Texel auf die Nachbarspalte ab, wenn auch nur
        // um 1 von 255: Die Texelmitten sind als Kommazahl nicht genau.
        image.sampler = ImageSampler::nearest();
        Self {
            image: images.add(image),
            columns,
        }
    }

    /// Spalte eines Orts; Außenzonen und Unbekanntes sind draußen.
    fn column(&self, place: Option<PlaceId>) -> u32 {
        place
            .and_then(|p| self.columns.get(&p))
            .copied()
            .unwrap_or(0)
    }

    /// Mitte des Texels einer Fläche.
    pub fn uv(&self, place: Option<PlaceId>, facing: Facing) -> [f32; 2] {
        let width = self.columns.len() as f32 + 1.0;
        let (x, y) = (self.column(place) as f32, facing as u32 as f32);
        [(x + 0.5) / width, (y + 0.5) / ROWS as f32]
    }

    /// Schreibt alle Texel neu: `light` nennt das Licht je Raum (`None` =
    /// draußen) und Blickrichtung, linear von 0 bis 1. Ändert sich kein Byte,
    /// geht nichts an die Grafikkarte; zurück kommt, ob sich etwas änderte.
    ///
    /// Größe und Format bleiben gleich. Bevy schreibt dann in dieselbe Textur
    /// (`GpuImage::prepare_asset`), und kein Material wird neu gebaut.
    pub fn paint(
        &self,
        images: &mut Assets<Image>,
        light: impl Fn(Option<PlaceId>, Facing) -> LinearRgba,
    ) -> bool {
        let columns = || std::iter::once(None).chain(self.columns.keys().copied().map(Some));
        let texels = Facing::ALL
            .into_iter()
            .flat_map(|facing| columns().map(move |place| (place, facing)));
        let data: Vec<u8> = texels
            .flat_map(|(place, facing)| {
                Srgba::from(light(place, facing).with_alpha(1.0)).to_u8_array()
            })
            .collect();
        let Some(mut image) = images.get_mut(&self.image) else {
            return false;
        };
        // Erst der schreibende Zugriff meldet die Textur als geändert.
        if image.data.as_ref() == Some(&data) {
            return false;
        }
        image.data = Some(data);
        true
    }

    /// `material`, das sein Umgebungslicht aus der Textur nimmt. Das Mesh braucht
    /// dafür `ATTRIBUTE_UV_0` ([`Self::uv`]), und [`GlobalAmbientLight`] muss auf 0
    /// stehen, sonst zählt es doppelt.
    pub fn lit(&self, material: StandardMaterial) -> StandardMaterial {
        // Durchscheinendes multipliziert Bevy zweimal mit dem Alphawert: im Shader
        // (`apply_pbr_lighting`, nur `emissive`) und beim Mischen.
        let alpha = match material.alpha_mode {
            AlphaMode::Blend => material.base_color.alpha(),
            _ => 1.0,
        };
        StandardMaterial {
            emissive: ambient_reflection(&material) * (AMBIENT_BRIGHTNESS / alpha),
            emissive_exposure_weight: 1.0,
            emissive_texture: Some(self.image.clone()),
            ..material
        }
    }

    /// Wie [`graybox::cuboids_mesh`], ganz im Licht eines Orts. Für alles, was
    /// nicht an Raumgrenzen geteilt wird.
    pub fn cuboids_mesh(&self, boxes: &[Cuboid], place: Option<PlaceId>) -> Mesh {
        // `cuboids_mesh` legt je Quader die Seiten in der Reihenfolge von
        // `Facing::ALL` an, jede mit vier eigenen Ecken.
        let sides = Facing::ALL.map(|facing| [self.uv(place, facing); 4]);
        graybox::cuboids_mesh(boxes).with_inserted_attribute(
            Mesh::ATTRIBUTE_UV_0,
            sides.as_flattened().repeat(boxes.len()),
        )
    }

    /// Ein Mesh aus Flächen, jede mit dem Licht ihres Raums.
    pub fn faces_mesh(&self, faces: &[LitFace]) -> Mesh {
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(faces.len() * 4);
        let mut normals: Vec<[f32; 3]> = Vec::with_capacity(faces.len() * 4);
        let mut uvs: Vec<[f32; 2]> = Vec::with_capacity(faces.len() * 4);
        let mut indices: Vec<u32> = Vec::with_capacity(faces.len() * 6);
        for face in faces {
            let base = positions.len() as u32;
            positions.extend(face.quad.map(|corner| corner.map(mm_to_meters)));
            normals.extend([face.facing.normal().map(|n| n as f32); 4]);
            uvs.extend([self.uv(face.place, face.facing); 4]);
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices))
    }
}

/// Anteil des Umgebungslichts, den ein nicht metallisches Material zurückwirft,
/// wie in Bevys Shader (`ambient_light` in `pbr_ambient.wesl`, `F_AB` ohne das
/// Feature `dfg_lut`): rund 45 % der Farbe und ein grauer Glanz. Der Glanz hängt
/// dort vom Blickwinkel ab, hier gilt der senkrechte Blick. Bei matten Materialien
/// wie denen der Graubox sieht man das nicht; an glänzenden wie den Kapseln fehlt
/// der helle Rand.
fn ambient_reflection(material: &StandardMaterial) -> LinearRgba {
    /// `F_AB` bei senkrechtem Blick (`NdotV` = 1).
    fn f_ab(roughness: f32) -> [f32; 2] {
        let r = [
            1.0 - roughness,
            0.0425 - 0.0275 * roughness,
            1.04 - 0.572 * roughness,
            0.022 * roughness - 0.04,
        ];
        let a004 = (r[0] * r[0]).min((-9.28_f32).exp2()) * r[0] + r[1];
        [-1.04 * a004 + r[2], 1.04 * a004 + r[3]].map(|x| x.max(0.00005))
    }
    let [diffuse, offset] = f_ab(1.0);
    let f0 = 0.16 * material.reflectance * material.reflectance;
    let [scale, bias] = f_ab(material.perceptual_roughness);
    let gloss = (f0 * scale + bias) * (3.0 * 50.0 * 0.33 * f0).min(1.0);
    let color = material.base_color.to_linear() * diffuse;
    let grey = offset + gloss;
    LinearRgba::rgb(color.red + grey, color.green + grey, color.blue + grey)
}

#[cfg(test)]
mod tests;
