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
//! [`TEXEL_BRIGHTNESS`]. Das ist mehr als der helle Tag braucht, denn Lampen sind
//! drinnen heller als das Himmelslicht.
//!
//! Jedes Mesh, dessen Material aus [`LightMap::lit`] kommt, braucht UVs aus dieser
//! Textur. Ohne sie leuchtet es voll, und Bevy meldet nichts.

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

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "das nutzt erst, was die Figuren zeichnet")
)]
pub mod figure;

/// Farbe des Umgebungslichts.
pub const AMBIENT_COLOR: Color = Color::srgb(0.85, 0.90, 1.0);
/// Stärke des Umgebungslichts.
pub const AMBIENT_BRIGHTNESS: f32 = 500.0;
/// So hell ist ein weißes Texel, gemessen wie [`AMBIENT_BRIGHTNESS`]. Heller kann
/// die Textur nichts zeigen.
pub const TEXEL_BRIGHTNESS: f32 = 900.0;

/// Zeilen für runde Körper unter denen je [`Facing`]: ein Verlauf von oben nach
/// unten. Die Stufen sind so fein, dass man sie nicht sieht.
const BODY_ROWS: u32 = 16;
/// Zeilen der Textur.
const ROWS: u32 = Facing::ALL.len() as u32 + BODY_ROWS;

/// Zeile im Verlauf für runde Körper, von 0 (oben) an; `height` läuft von 0 (unten) bis 1.
fn body_row(height: f32) -> f32 {
    (1.0 - height.clamp(0.0, 1.0)) * (BODY_ROWS - 1) as f32
}

/// Licht je Seite eines Quaders: der Raum und die Richtung, in die sie blickt.
pub type Sides = [Option<(Option<PlaceId>, Facing)>; 6];

/// Die Lichttextur. Spalte 0 ist draußen, danach kommen die Räume nach `PlaceId`.
#[derive(Resource, Clone, Debug, Default)]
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

    /// Orte mit eigener Spalte; `None` ist draußen.
    pub fn places(&self) -> impl Iterator<Item = Option<PlaceId>> {
        std::iter::once(None).chain(self.columns.keys().copied().map(Some))
    }

    /// `place`, wenn er eine eigene Spalte hat, sonst `None` für draußen.
    pub fn room(&self, place: Option<PlaceId>) -> Option<PlaceId> {
        place.filter(|p| self.columns.contains_key(p))
    }

    /// Mitte des Texels einer Fläche.
    pub fn uv(&self, place: Option<PlaceId>, facing: Facing) -> [f32; 2] {
        let width = self.columns.len() as f32 + 1.0;
        let (x, y) = (self.column(place) as f32, facing as u32 as f32);
        [(x + 0.5) / width, (y + 0.5) / ROWS as f32]
    }

    /// Stelle im Verlauf für runde Körper; `height` läuft von 0 (unten) bis 1.
    fn body_uv(&self, place: Option<PlaceId>, height: f32) -> [f32; 2] {
        let [u, _] = self.uv(place, Facing::Up);
        let row = Facing::ALL.len() as f32 + body_row(height);
        [u, (row + 0.5) / ROWS as f32]
    }

    /// Farben des Verlaufs für runde Körper, von oben nach unten.
    fn body_light(
        &self,
        images: &Assets<Image>,
        place: Option<PlaceId>,
    ) -> Option<[[u8; 4]; BODY_ROWS as usize]> {
        let image = images.get(&self.image)?;
        let (column, first) = (self.column(place), Facing::ALL.len() as u32);
        let mut out = [[0; 4]; BODY_ROWS as usize];
        for (texel, row) in out.iter_mut().zip(first..) {
            let bytes = image.pixel_bytes(UVec3::new(column, row, 0)).ok()?;
            *texel = bytes.try_into().ok()?;
        }
        Some(out)
    }

    /// Schreibt alle Texel neu: `light` nennt das Licht je Raum (`None` =
    /// draußen) und Blickrichtung, linear von 0 bis 1. Runde Körper bekommen den
    /// Verlauf von [`Facing::Up`] nach [`Facing::Down`]. Ändert sich kein Byte,
    /// geht nichts an die Grafikkarte; zurück kommt, ob sich etwas änderte.
    ///
    /// Größe und Format bleiben gleich. Bevy schreibt dann in dieselbe Textur
    /// (`GpuImage::prepare_asset`), und kein Material wird neu gebaut.
    pub fn paint(
        &self,
        images: &mut Assets<Image>,
        light: impl Fn(Option<PlaceId>, Facing) -> LinearRgba,
    ) -> bool {
        let sides = Facing::ALL
            .into_iter()
            .flat_map(|facing| self.places().map(move |place| (place, facing)))
            .map(|(place, facing)| light(place, facing));
        let bodies = (0..BODY_ROWS).flat_map(|row| {
            let down = row as f32 / (BODY_ROWS - 1) as f32;
            self.places()
                .map(|place| (light(place, Facing::Up), light(place, Facing::Down)))
                .map(move |(top, bottom)| top.mix(&bottom, down))
        });
        let data: Vec<u8> = sides
            .chain(bodies)
            .flat_map(|color| Srgba::from(color.with_alpha(1.0)).to_u8_array())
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
            emissive: ambient_reflection(&material) * (TEXEL_BRIGHTNESS / alpha),
            emissive_exposure_weight: 1.0,
            emissive_texture: Some(self.image.clone()),
            ..material
        }
    }

    /// Wie [`graybox::cuboids_mesh`], jeder Quader ganz im Licht seines Orts. Für
    /// alles, was nicht an Raumgrenzen geteilt wird.
    pub fn cuboids_mesh(&self, boxes: impl IntoIterator<Item = (Cuboid, Option<PlaceId>)>) -> Mesh {
        let sides = |(b, place)| (b, Facing::ALL.map(|facing| Some((place, facing))));
        self.sided_mesh(boxes.into_iter().map(sides))
    }

    /// Quader, deren Seiten jede ihr eigenes Licht haben, in der Reihenfolge von
    /// [`Facing::ALL`]. `None` lässt eine Seite weg, die nie zu sehen ist.
    pub fn sided_mesh(&self, boxes: impl IntoIterator<Item = (Cuboid, Sides)>) -> Mesh {
        let boxes: Vec<(Cuboid, Sides)> = boxes.into_iter().collect();
        // `sides_mesh` legt je Quader die Seiten in dieser Reihenfolge an, jede mit
        // vier eigenen Ecken.
        let uvs: Vec<[f32; 2]> = boxes
            .iter()
            .flat_map(|(_, sides)| sides.iter().flatten())
            .flat_map(|&(place, facing)| [self.uv(place, facing); 4])
            .collect();
        let drawn = boxes
            .into_iter()
            .map(|(b, sides)| (b, sides.map(|side| side.is_some())));
        graybox::sides_mesh(drawn).with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    }

    /// `mesh` im Verlauf für runde Körper, oben hell und unten dunkel. `y` ist seine
    /// Ausdehnung nach unten und oben.
    pub fn body_mesh(&self, mesh: Mesh, y: [f32; 2], place: Option<PlaceId>) -> Mesh {
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
        let positions = positions.and_then(|p| p.as_float3()).unwrap_or_default();
        let height = |p: &[f32; 3]| (p[1] - y[0]) / (y[1] - y[0]);
        let uvs: Vec<[f32; 2]> = positions
            .iter()
            .map(|p| self.body_uv(place, height(p)))
            .collect();
        mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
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

/// Anteil des Umgebungslichts, den ein Material zurückwirft, wie in Bevys Shader
/// (`ambient_light` in `pbr_ambient.wesl`, `F_AB` ohne das Feature `dfg_lut`): rund
/// 45 % der Farbe und ein grauer Glanz, bei Metall ein Glanz in seiner Farbe. Der
/// Glanz hängt dort vom Blickwinkel ab, hier gilt der senkrechte Blick. Bei matten
/// Materialien wie denen der Graubox sieht man das nicht; an glänzenden wie den
/// Kapseln fehlt der helle Rand.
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
    let [scale, bias] = f_ab(material.perceptual_roughness);
    let color = material.base_color.to_linear().to_vec3();
    // Metall streut nichts und spiegelt in seiner Farbe.
    let plain = 0.16 * material.reflectance * material.reflectance;
    let f0 = Vec3::splat(plain).lerp(color, material.metallic);
    let gloss = (f0 * scale + bias) * (50.0 * 0.33 * f0.element_sum()).min(1.0);
    let sum = color * (1.0 - material.metallic) * diffuse + offset + gloss;
    LinearRgba::rgb(sum.x, sum.y, sum.z)
}

#[cfg(test)]
pub(crate) mod tests;
