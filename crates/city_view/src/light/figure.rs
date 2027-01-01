//! Raumlicht der Figuren (Issue #210): eine zweite Lichttextur neben [`LightMap`].
//!
//! Eine Figur ist ein Mesh mit mehreren Farben an den Ecken. Bevy rechnet Vertexfarben
//! nur auf die Grundfarbe an, nicht auf `emissive`, worin das Raumlicht steckt. In
//! [`FigureLight`] steht deshalb fertig, was jede Farbe vom Licht ihres Raums
//! zurückwirft:
//!
//! - **eine Spalte je Bewohner**, gewählt über `uv_transform` in seinem Material;
//! - **ein Block von Zeilen je Farbe** des Outfits, darin der Verlauf von oben nach unten
//!   wie bei der Kapsel. Den Block und die Höhe nennen die UVs im Mesh.
//!
//! So teilen sich alle mit demselben Outfit ein Mesh. Wechselt jemand den Raum, wird nur
//! seine Spalte neu gemalt.

use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    math::Affine2,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use city_core::PlaceId;

use super::{BODY_ROWS, LightMap, TEXEL_BRIGHTNESS, ambient_reflection, body_row};

/// Mehr Farben hat kein Outfit; beim Lesen prüft das [`crate::figures`].
pub const MAX_COLORS: usize = 16;
/// Zeilen der Textur.
const ROWS: u32 = MAX_COLORS as u32 * BODY_ROWS;
/// Breiter wird die Textur nie, so viel kann jede Grafikkarte.
const MAX_COLUMNS: usize = 4096;

/// Verlauf für runde Körper in einem Raum, so wie er in der Textur der [`LightMap`] steht.
type BodyLight = [[u8; 4]; BODY_ROWS as usize];

/// Was die Farben eines Outfits vom Umgebungslicht zurückwerfen.
#[derive(Clone, Debug, PartialEq)]
pub struct Reflections(Vec<LinearRgba>);

impl Reflections {
    /// `colors` sind die Farben des Meshes (linear), in der Reihenfolge ihrer Blöcke.
    pub fn new(colors: &[[f32; 3]], roughness: f32) -> Self {
        let of = |&color| {
            ambient_reflection(&StandardMaterial {
                base_color: LinearRgba::from_f32_array_no_alpha(color).into(),
                perceptual_roughness: roughness,
                metallic: 0.0,
                ..default()
            })
        };
        Self(colors.iter().map(of).collect())
    }
}

/// Die Lichttextur der Figuren.
#[derive(Resource, Clone, Debug)]
pub struct FigureLight {
    image: Handle<Image>,
    /// Je Spalte, ob sie vergeben ist, und das Licht, mit dem sie bemalt ist.
    columns: Vec<Option<Option<BodyLight>>>,
}

impl FigureLight {
    /// Schwarze Textur für bis zu `count` Bewohner zugleich.
    pub fn new(images: &mut Assets<Image>, count: usize) -> Self {
        let count = count.clamp(1, MAX_COLUMNS);
        let size = Extent3d {
            width: count as u32,
            height: ROWS,
            depth_or_array_layers: 1,
        };
        // Licht mal Farbe wird nachts sehr dunkel. In 8 Bit fielen dort Stufen auf, die die
        // Kapsel nicht hat: Bei ihr rechnet erst die Grafikkarte beides zusammen.
        let format = TextureFormat::Rgba16Float;
        let mut image = Image::new_fill(
            size,
            TextureDimension::D2,
            &[0; 8],
            format,
            RenderAssetUsages::default(),
        );
        image.sampler = ImageSampler::nearest();
        Self {
            image: images.add(image),
            columns: vec![None; count],
        }
    }

    #[cfg(test)]
    pub(crate) fn image(&self) -> &Handle<Image> {
        &self.image
    }

    /// Vergibt eine freie Spalte. `None`, wenn alle vergeben sind.
    pub fn claim(&mut self) -> Option<usize> {
        let free = self.columns.iter().position(Option::is_none)?;
        self.columns[free] = Some(None);
        Some(free)
    }

    /// Ist noch eine Spalte frei?
    pub fn has_free(&self) -> bool {
        self.columns.iter().any(Option::is_none)
    }

    /// Gibt eine Spalte zurück. Wer sie als Nächster bekommt, malt sie neu.
    pub fn release(&mut self, column: usize) {
        self.columns[column] = None;
    }

    /// Alle Spalten sind wieder frei.
    pub fn release_all(&mut self) {
        self.columns.fill(None);
    }

    /// UV einer Ecke mit der Farbe Nr. `color`; `height` läuft von 0 (unten) bis 1 (oben).
    /// Die Spalte kommt erst im Material dazu.
    pub fn uv(color: usize, height: f32) -> [f32; 2] {
        let row = color as f32 * BODY_ROWS as f32 + body_row(height);
        [0.0, (row + 0.5) / ROWS as f32]
    }

    /// Material des Bewohners mit Spalte `column`. Die Farben bringt das Mesh mit
    /// (`ATTRIBUTE_COLOR`), dazu die UVs aus [`Self::uv`].
    pub fn material(&self, column: usize, roughness: f32, double_sided: bool) -> StandardMaterial {
        let u = (column as f32 + 0.5) / self.columns.len() as f32;
        let default = StandardMaterial::default();
        StandardMaterial {
            base_color: Color::WHITE,
            metallic: 0.0,
            perceptual_roughness: roughness,
            double_sided,
            cull_mode: default.cull_mode.filter(|_| !double_sided),
            emissive: LinearRgba::WHITE * TEXEL_BRIGHTNESS,
            emissive_exposure_weight: 1.0,
            emissive_texture: Some(self.image.clone()),
            uv_transform: Affine2::from_translation(Vec2::new(u, 0.0)),
            ..default
        }
    }

    /// Zeigt in `column` das Licht von `place`, wie es gerade in `map` steht. Ändert sich
    /// nichts, geht nichts an die Grafikkarte; zurück kommt, ob sich etwas änderte.
    pub fn show(
        &mut self,
        images: &mut Assets<Image>,
        (map, place): (&LightMap, Option<PlaceId>),
        column: usize,
        colors: &Reflections,
    ) -> bool {
        let light = map.body_light(images, place);
        if light.is_none() || self.columns[column] == Some(light) {
            return false;
        }
        // Erst der schreibende Zugriff meldet die Textur als geändert.
        let (Some(rows), Some(mut image)) = (light, images.get_mut(&self.image)) else {
            return false;
        };
        for (block, reflection) in (0..).zip(&colors.0) {
            for (row, light) in (block * BODY_ROWS..).zip(&rows) {
                let light = LinearRgba::from(Srgba::from_u8_array(*light));
                let texel = light.to_vec3() * reflection.to_vec3();
                let texel = LinearRgba::from_vec3(texel).into();
                // Spalte und Zeile liegen in der Textur, das Format kann Bevy schreiben.
                let written = image.set_color_at(column as u32, row, texel);
                debug_assert!(written.is_ok(), "{written:?}");
            }
        }
        self.columns[column] = Some(light);
        true
    }
}

#[cfg(test)]
pub(crate) mod tests;
