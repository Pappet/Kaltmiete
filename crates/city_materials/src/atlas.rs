//! Platz für vorab gerechnete Bauflächen (Notiz 0069, Punkt 11): Jede ebene Fläche bekommt ein
//! Rechteck in einer großen Textur mit 64 Texeln je Meter und einem Byte je Texel.
//!
//! Die Rechtecke liegen in einer einzigen Spalte, die in Seiten zerschnitten ist. So genügen
//! zwei Zahlen je Ecke, um die Stelle zu finden.

use bevy::{mesh::Indices, prelude::*};
use std::collections::BTreeMap;

pub const TEXELS: f32 = 64.0;
/// Stufen für die Ferne, wie `LAST_MIP` im Shader.
pub const MIPS: u32 = 6;
/// Rechtecke beginnen im Raster der gröbsten Stufe, in der Welt und in der Textur.
const GRID: i32 = 1 << (MIPS - 1);
/// So groß dürfen Texturen auf jeder Grafikkarte sein, die Bevy unterstützt.
pub const WIDTH: i32 = 8192;
const MAX_HEIGHT: i32 = 8192;
/// Texel rund um die Fläche: Mit MSAA rechnet der Shader auch knapp neben der Kante.
const PAD: i32 = 1;

/// Rechteck in der Textur und die Texel der Welt, die es zeigt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Ecke in der Spalte über alle Seiten.
    pub at: IVec2,
    pub size: IVec2,
    /// Texel der Welt an dieser Ecke.
    pub cell: IVec2,
    /// Achse, auf der die Fläche steht, und wo.
    pub axis: i32,
    pub depth: f32,
}

/// Eine ebene Fläche aus zusammenhängenden Dreiecken.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    vertices: Vec<usize>,
    lo: IVec2,
    hi: IVec2,
    axis: i32,
    depth: f32,
}

/// Lage auf dem Raster, wie im Shader: welche Achse fehlt, bestimmt die beiden anderen.
fn on_plane(axis: i32, p: Vec3) -> Vec2 {
    TEXELS
        * match axis {
            0 => Vec2::new(p.z, -p.y),
            1 => Vec2::new(p.x, p.z),
            _ => Vec2::new(p.x, -p.y),
        }
}

/// Zerlegt ein Mesh in Flächen. `None`, wenn es schräge Flächen hat oder eine nicht passt:
/// Dann rechnet der Shader weiter in jedem Bild.
pub fn faces(mesh: &Mesh, place: &GlobalTransform) -> Option<Vec<Face>> {
    let read = |id| mesh.try_attribute(id).ok()?.as_float3();
    let positions = read(Mesh::ATTRIBUTE_POSITION)?;
    let normals = read(Mesh::ATTRIBUTE_NORMAL)?;
    let affine = place.affine();
    // Zusammen gehört, was sich Ecken teilt.
    let mut group: Vec<usize> = (0..positions.len()).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let indices: Vec<usize> = match mesh.try_indices().ok()? {
        Indices::U16(all) => all.iter().map(|&i| usize::from(i)).collect(),
        Indices::U32(all) => all.iter().map(|&i| i as usize).collect(),
    };
    for t in indices.as_chunks::<3>().0 {
        let a = root(&mut group, t[0]);
        for &i in &t[1..] {
            let b = root(&mut group, i);
            group[b] = a;
        }
    }
    let mut found: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..positions.len() {
        found.entry(root(&mut group, i)).or_default().push(i);
    }
    found
        .into_values()
        .map(|vertices| {
            let at = |&i: &usize| affine.transform_point3(positions[i].into());
            let normal = affine.transform_vector3(normals[vertices[0]].into());
            let axis = normal.abs().max_position();
            let depth = at(&vertices[0])[axis];
            let straight = normal.normalize_or_zero().abs()[axis] > 0.9999;
            if !straight || vertices.iter().any(|i| (at(i)[axis] - depth).abs() > 1e-3) {
                return None;
            }
            let points = vertices.iter().map(|i| on_plane(axis as i32, at(i)));
            let (lo, hi) =
                points.fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
            // Kanten auf dem Raster rutschen durch Rundung nicht in die nächste Kachel.
            let lo = (lo + 0.01).floor().as_ivec2() - PAD;
            let hi = (hi - 0.01).ceil().as_ivec2() + PAD;
            let face = Face {
                lo: IVec2::new(lo.x.div_euclid(GRID), lo.y.div_euclid(GRID)) * GRID,
                hi: -IVec2::new((-hi.x).div_euclid(GRID), (-hi.y).div_euclid(GRID)) * GRID,
                vertices,
                axis: axis as i32,
                depth,
            };
            let size = face.hi - face.lo;
            (size.x <= WIDTH && size.y <= MAX_HEIGHT).then_some(face)
        })
        .collect()
}

/// Größe einer Seite und ihre Zahl.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pages {
    pub height: i32,
    pub count: i32,
}

/// Verteilt Flächen auf Regalböden, die hohen zuerst, und nimmt die Seitenhöhe mit dem
/// wenigsten Verschnitt.
pub fn pack(faces: &[&Face]) -> (Pages, Vec<Rect>) {
    let mut order: Vec<usize> = (0..faces.len()).collect();
    let size = |i: usize| faces[i].hi - faces[i].lo;
    order.sort_by_key(|&i| (-size(i).y, -size(i).x));
    let tallest = order.first().map_or(GRID, |&i| size(i).y);
    let place = |height: i32| {
        let mut at = vec![IVec2::ZERO; faces.len()];
        let (mut pen, mut shelf) = (IVec2::ZERO, 0);
        for &i in &order {
            let size = size(i);
            if pen.x + size.x > WIDTH {
                pen = IVec2::new(0, pen.y + shelf);
                shelf = 0;
            }
            if shelf == 0 {
                shelf = size.y;
                if pen.y.rem_euclid(height) + shelf > height {
                    pen.y = (pen.y.div_euclid(height) + 1) * height;
                }
            }
            at[i] = pen;
            pen.x += size.x;
        }
        let count = (pen.y + shelf + height - 1).div_euclid(height).max(1);
        (Pages { height, count }, at)
    };
    let heights = (tallest..=MAX_HEIGHT).step_by(GRID as usize);
    let best = heights
        .map(|h| place(h).0)
        .min_by_key(|p| (p.height * p.count, p.count));
    let (pages, at) = place(best.map_or(MAX_HEIGHT, |p| p.height));
    let rects = faces.iter().zip(at).map(|(face, at)| Rect {
        at,
        size: face.hi - face.lo,
        cell: face.lo,
        axis: face.axis,
        depth: face.depth,
    });
    (pages, rects.collect())
}

/// Stelle in der Spalte für jede Ecke des Meshs, für `ATTRIBUTE_UV_1`.
pub fn corners(mesh: &Mesh, place: &GlobalTransform, parts: &[(Face, Rect)]) -> Vec<[f32; 2]> {
    let positions = mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok();
    let positions = positions.and_then(|p| p.as_float3()).unwrap_or_default();
    let affine = place.affine();
    let mut out = vec![[0.0; 2]; positions.len()];
    for (face, rect) in parts {
        let shift = (rect.at - rect.cell).as_vec2();
        for &i in &face.vertices {
            let p = on_plane(face.axis, affine.transform_point3(positions[i].into()));
            out[i] = (p + shift).to_array();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> Mesh {
        Mesh::from(Cuboid::new(6.0, 3.0, 0.2))
    }

    /// Kein Rechteck überlappt ein anderes oder den Rand einer Seite, und jede Stufe findet
    /// darin ihre Texel.
    #[test]
    fn rechtecke_ueberlappen_nicht() {
        let place = GlobalTransform::from_xyz(3.1, 1.5, -0.7);
        let walls: Vec<Face> = (0..40)
            .flat_map(|_| faces(&wall(), &place).unwrap())
            .collect();
        assert_eq!(walls.len(), 240);
        let (pages, rects) = pack(&walls.iter().collect::<Vec<_>>());
        for (i, a) in rects.iter().enumerate() {
            assert_eq!((a.at % GRID, a.cell % GRID, a.size % GRID), default());
            let page = a.at.y / pages.height;
            assert_eq!((a.at.y + a.size.y - 1) / pages.height, page);
            assert!(page < pages.count && a.at.x + a.size.x <= WIDTH);
            for b in &rects[i + 1..] {
                let apart = a.at.cmpge(b.at + b.size) | b.at.cmpge(a.at + a.size);
                assert!(apart.any(), "{a:?} {b:?}");
            }
        }
    }

    /// Eine Ecke zeigt in der Textur auf dasselbe Texel wie in der Welt.
    #[test]
    fn ecken_treffen_ihr_texel() {
        let place = GlobalTransform::from_xyz(3.1, 1.5, -0.7);
        let mesh = wall();
        let all = faces(&mesh, &place).unwrap();
        let (_, rects) = pack(&all.iter().collect::<Vec<_>>());
        let parts: Vec<_> = all.into_iter().zip(rects).collect();
        let uvs = corners(&mesh, &place, &parts);
        let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let positions = positions.as_float3().unwrap();
        for (face, rect) in &parts {
            for &i in &face.vertices {
                let world = on_plane(rect.axis, place.transform_point(positions[i].into()));
                let there = Vec2::from(uvs[i]) - rect.at.as_vec2() + rect.cell.as_vec2();
                assert!(there.distance(world) < 1e-2);
                let inside = Vec2::from(uvs[i]) - rect.at.as_vec2();
                assert!(inside.cmpge(Vec2::ONE - 0.02).all());
                assert!(inside.cmple(rect.size.as_vec2() - 0.98).all());
            }
        }
    }

    /// Schräges bleibt beim Rechnen in jedem Bild.
    #[test]
    fn schraeges_passt_nicht() {
        let tilted = Transform::from_rotation(Quat::from_rotation_x(0.5));
        assert!(faces(&wall(), &tilted.into()).is_none());
    }
}
