//! Messprobe für das Lichtfeld (Notiz 0101, Schritt 1, `--lichtfeld`).
//!
//! Sie soll zeigen, was die Zugriffe im Shader kosten, nicht wie das Licht am Ende aussieht.
//! Gitter, Format und Größe der Textur sind deshalb die geplanten. Der Inhalt ist grob: Jede
//! Lampe hellt nur ihren eigenen Raum auf, Wände und Möbel darin werfen keinen Schatten. Das
//! Feld verteilt nur, was die Lichttextur dem Raum gibt; im Mittel bleibt er so hell wie ohne.

use std::collections::BTreeMap;

use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use city_core::PlaceId;
use city_graybox::{
    Furnishing, Space,
    coords::{FLOOR_HEIGHT_MM, floor_elevation_mm, mm_to_meters},
};
use city_materials::LightField;

use super::LightMap;

/// Abstand der Messpunkte in Metern, drinnen und draußen.
const STEP: [f32; 2] = [0.25, 0.5];
/// So hoch reicht das Gitter draußen; darüber gilt sein oberster Punkt.
const OUTDOOR_HEIGHT: f32 = 12.0;
/// Hellster Wert, wie `FIELD_MAX` in `field.wesl`.
const MAX: f32 = 4.0;
/// Anteil des Raumlichts, der überall gleich ist.
const EVEN: f32 = 0.5;
/// Breite und Tiefe einer Lage der Textur mindestens, in Texeln.
const PAGE: u32 = 256;

const SIDES: [Vec3; 6] = [
    Vec3::NEG_X,
    Vec3::X,
    Vec3::NEG_Y,
    Vec3::Y,
    Vec3::NEG_Z,
    Vec3::Z,
];

/// Kulisse, von der Licht ausgeht, mit dem Abstand der Lichtquelle zur Oberkante in Metern.
const LAMPS: [(&str, f32); 8] = [
    ("wall_lamp_stairwell", 0.1),
    ("cellar_lamp", 0.1),
    ("bulkhead_lamp", 0.1),
    ("bare_bulb_pendant", 0.3),
    ("ceiling_lamp", 0.2),
    ("fluorescent_tube_ceiling", 0.15),
    ("floor_lamp", 0.15),
    ("street_lamp", 0.45),
];

/// Orte der Lampen mit ihrem Raum.
pub fn lamps(furnishing: &Furnishing) -> Vec<(PlaceId, Vec3)> {
    let all = furnishing.decor.iter().filter_map(|d| {
        let (_, below) = LAMPS.iter().find(|(prop, _)| *prop == d.prop)?;
        let [lo, hi] = [d.min_mm, d.max_mm].map(|p| Vec3::from(p.map(mm_to_meters)));
        let mid = (lo + hi) / 2.0;
        Some((d.place, Vec3::new(mid.x, hi.y - below, mid.z)))
    });
    all.collect()
}

/// Messpunkte eines Raums und ihr Platz in der Textur.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    origin: Vec3,
    step: f32,
    size: UVec3,
    first: UVec3,
}

impl Grid {
    /// Der Anfang liegt auf einem Vielfachen von `step`: So passt er genau in 16 Bit.
    fn new(lo: Vec3, hi: Vec3, step: f32) -> Self {
        let origin = (lo / step).floor() * step;
        let size = ((hi - origin) / step).ceil().as_uvec3() + 1;
        Self {
            origin,
            step,
            size,
            first: UVec3::ZERO,
        }
    }

    /// Ausdehnung in der Textur: Breite, Tiefe, und die Höhe für sechs Richtungen.
    fn extent(&self) -> UVec3 {
        UVec3::new(self.size.x, self.size.z, 6 * self.size.y)
    }

    /// Alle Messpunkte mit ihrem Texel für die Richtung 0.
    fn points(self) -> impl Iterator<Item = (UVec3, Vec3)> {
        let n = self.size;
        (0..n.x * n.y * n.z).map(move |i| {
            let at = UVec3::new(i % n.x, i / n.x / n.z, i / n.x % n.z);
            let texel = self.first + UVec3::new(at.x, at.z, at.y);
            (texel, self.origin + at.as_vec3() * self.step)
        })
    }
}

/// Stellt die Gitter in Reihen nebeneinander, hohe zuerst, und gibt die Größe der Textur zurück.
fn pack(grids: &mut [Grid]) -> UVec3 {
    let widest = grids
        .iter()
        .fold(UVec3::splat(PAGE), |m, g| m.max(g.extent()));
    let mut order: Vec<usize> = (0..grids.len()).collect();
    order.sort_by_key(|&i| {
        let e = grids[i].extent();
        std::cmp::Reverse((e.z, e.y, e.x))
    });
    // `at`: nächste freie Stelle; `row` und `page`: wo Reihe und Lage enden.
    let (mut at, mut row, mut page) = (UVec3::ZERO, 0, 0);
    for i in order {
        let extent = grids[i].extent();
        if at.x + extent.x > widest.x {
            at = UVec3::new(0, row, at.z);
        }
        if at.y + extent.y > widest.y {
            at = UVec3::new(0, 0, page);
            row = 0;
        }
        grids[i].first = at;
        at.x += extent.x;
        row = row.max(at.y + extent.y);
        page = page.max(at.z + extent.z);
    }
    UVec3::new(widest.x, widest.y, page)
}

/// Fertiges Feld, noch ohne Texturen.
#[derive(Debug)]
pub struct Field {
    grids: Vec<Grid>,
    size: UVec3,
    texels: Vec<[u8; 4]>,
}

/// Wurzel in acht Bit, damit dunkle Stellen nicht stufig werden.
fn encode(light: f32) -> [u8; 4] {
    let byte = ((light / MAX).clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
    [byte, byte, byte, 255]
}

/// Gitter je Spalte von `map`: die Räume und, als Spalte 0, alles draußen.
fn grids(spaces: &[Space], map: &LightMap) -> Vec<Grid> {
    let mut bounds: BTreeMap<u32, (Vec3, Vec3)> = BTreeMap::new();
    for s in spaces {
        let (x, z) = ([s.rect.x0, s.rect.x1], [s.rect.y0, s.rect.y1]);
        let column = map.column(Some(s.place));
        let y = floor_elevation_mm(s.floor);
        let top = match column {
            0 => OUTDOOR_HEIGHT,
            _ => mm_to_meters(y + FLOOR_HEIGHT_MM),
        };
        let lo = Vec3::new(mm_to_meters(x[0]), mm_to_meters(y), mm_to_meters(z[0]));
        let hi = Vec3::new(mm_to_meters(x[1]), top, mm_to_meters(z[1]));
        let all = bounds.entry(column).or_insert((lo, hi));
        *all = (all.0.min(lo), all.1.max(hi));
    }
    let grid = |column: u32| {
        let (lo, hi) = bounds.get(&column).copied().unwrap_or_default();
        Grid::new(lo, hi, STEP[usize::from(column == 0)])
    };
    (0..map.width() as u32).map(grid).collect()
}

/// Rechnet das Feld für alle Spalten von `map`.
pub fn build(spaces: &[Space], lamps: &[(PlaceId, Vec3)], map: &LightMap) -> Field {
    let mut grids = grids(spaces, map);
    let size = pack(&mut grids);
    let mut texels = vec![encode(0.0); (size.x * size.y * size.z) as usize];
    for (column, grid) in grids.iter().enumerate() {
        let here = lamps
            .iter()
            .filter(|(p, _)| map.column(Some(*p)) as usize == column);
        let here: Vec<Vec3> = here.map(|&(_, at)| at).collect();
        let light: Vec<[f32; 6]> = grid
            .points()
            .map(|(_, p)| SIDES.map(|side| here.iter().map(|&at| reach(p, side, at)).sum()))
            .collect();
        let total: f32 = light.iter().flatten().sum();
        let mean = total / (light.len() * SIDES.len()) as f32;
        for ((first, _), light) in grid.points().zip(light) {
            for (i, light) in (0..).zip(light) {
                // Draußen bleibt es so hell wie heute, Laternen kommen dazu.
                let value = match (mean > 0.0, column) {
                    (false, _) => 1.0,
                    (true, 0) => 1.0 + light,
                    (true, _) => EVEN + (1.0 - EVEN) * light / mean,
                };
                let at = first + UVec3::Z * (i * grid.size.y);
                let index = at.x + size.x * (at.y + size.y * at.z);
                texels[index as usize] = encode(value);
            }
        }
    }
    Field {
        grids,
        size,
        texels,
    }
}

/// Licht einer Lampe bei `at` an `p` auf einer Fläche, die nach `side` blickt.
fn reach(p: Vec3, side: Vec3, at: Vec3) -> f32 {
    let way = at - p;
    let square = way.length_squared().max(0.25);
    side.dot(way / square.sqrt()).max(0.0) * 4.0 / square
}

impl Field {
    /// Legt beide Texturen an.
    pub fn upload(self, images: &mut Assets<Image>) -> LightField {
        let image = |size: UVec3, dimension, data: Vec<u8>, format| {
            let size = Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: size.z,
            };
            Image::new(
                size,
                dimension,
                data,
                format,
                RenderAssetUsages::RENDER_WORLD,
            )
        };
        info!(
            "Lichtfeld: {} Gitter, Textur {}×{}×{}, {} MB Grafikspeicher",
            self.grids.len(),
            self.size.x,
            self.size.y,
            self.size.z,
            self.texels.len() * 4 / 1_000_000
        );
        let rows: [fn(&Grid) -> Vec4; 3] = [
            |g| g.origin.extend(g.step),
            |g| g.first.as_vec3().extend(0.0),
            |g| g.size.as_vec3().extend(0.0),
        ];
        let table = rows.iter().flat_map(|row| self.grids.iter().map(row));
        let table = table
            .flat_map(|v| v.to_array())
            .flat_map(|x| half(x).to_le_bytes())
            .collect();
        let size = UVec3::new(self.grids.len() as u32, rows.len() as u32, 1);
        let grids = image(
            size,
            TextureDimension::D2,
            table,
            TextureFormat::Rgba16Float,
        );
        let texels = self.texels.into_flattened();
        let format = TextureFormat::Rgba8Unorm;
        let mut light = image(self.size, TextureDimension::D3, texels, format);
        light.sampler = ImageSampler::linear();
        LightField {
            light: images.add(light),
            grids: images.add(grids),
        }
    }
}

/// `x` als Kommazahl mit 16 Bit, ohne zu runden: Gebraucht werden nur ganze Texel und
/// Vielfache von 0,25 m bis 512.
fn half(x: f32) -> u16 {
    if x == 0.0 {
        return 0;
    }
    let bits = x.to_bits();
    let exponent = (bits >> 23 & 0xff) as i32 - 112;
    debug_assert!((1..31).contains(&exponent) && bits & 0x1fff == 0, "{x}");
    (bits >> 16 & 0x8000) as u16 | (exponent as u16) << 10 | (bits >> 13 & 0x3ff) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_content::Registry;
    use std::path::Path;

    fn mini() -> (Vec<Space>, Vec<(PlaceId, Vec3)>, LightMap) {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let reg = Registry::load_dir(content).unwrap();
        let (_, furnishing) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let (spaces, _) = city_graybox::spaces(def.unwrap(), layout.unwrap());
        let rooms = spaces.iter().filter(|s| !s.is_outdoor()).map(|s| s.place);
        let map = LightMap::new(&mut Assets::default(), rooms);
        (spaces, lamps(&furnishing), map)
    }

    /// Kein Texel gehört zwei Räumen, sonst schiene Licht durch Wände.
    #[test]
    fn grids_never_overlap() {
        let (spaces, _, map) = mini();
        let mut grids = grids(&spaces, &map);
        let size = pack(&mut grids);
        assert_eq!(grids.len(), map.width());
        for (i, a) in grids.iter().enumerate() {
            let end = a.first + a.extent();
            assert!(end.cmple(size).all(), "{a:?} ragt aus {size}");
            for b in &grids[..i] {
                let apart = end.cmple(b.first) | (b.first + b.extent()).cmple(a.first);
                assert!(apart.any(), "{a:?} und {b:?}");
            }
        }
        // Die Messung gilt für eine Textur in der geplanten Größe.
        let used: u32 = grids.iter().map(|g| g.extent().element_product()).sum();
        let all = size.element_product();
        println!(
            "{size}: {} MB, belegt {} MB",
            all * 4 / 1_000_000,
            used * 4 / 1_000_000
        );
        assert!(size.max_element() <= 2_048);
    }

    /// Unter der Lampe ist es heller als in der Ecke, im Mittel so hell wie ohne Feld.
    #[test]
    fn rooms_keep_their_mean() {
        let (spaces, lamps, map) = mini();
        let field = build(&spaces, &lamps, &map);
        let mut lit = 0;
        for (column, grid) in field.grids.iter().enumerate().skip(1) {
            if !lamps
                .iter()
                .any(|(p, _)| map.column(Some(*p)) as usize == column)
            {
                continue;
            }
            lit += 1;
            let mut values = Vec::new();
            for (first, _) in grid.points() {
                for i in 0..6 {
                    let at = first + UVec3::Z * (i * grid.size.y);
                    let index = at.x + field.size.x * (at.y + field.size.y * at.z);
                    let stored = f32::from(field.texels[index as usize][0]) / 255.0;
                    values.push(stored * stored * MAX);
                }
            }
            let mean = values.iter().sum::<f32>() / values.len() as f32;
            // Was heller als `MAX` wäre, ist gekappt.
            assert!((0.75..1.02).contains(&mean), "Spalte {column}: {mean}");
            let brightest = values.iter().copied().fold(0.0, f32::max);
            assert!(brightest > 1.5, "Spalte {column}: {brightest}");
        }
        assert!(lit > 20, "{lit} Räume mit Lampe");
    }

    #[test]
    fn halves() {
        let pairs = [
            (1.0, 0x3c00),
            (-2.0, 0xc000),
            (0.25, 0x3400),
            (0.0, 0),
            (-12.25, 0xca20),
        ];
        for (x, bits) in pairs {
            assert_eq!(half(x), bits, "{x}");
        }
        assert_eq!(half(2_047.0), 0x67ff);
    }
}
