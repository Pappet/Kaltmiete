//! Fensterrahmen im Bild (Notiz 0102): je Fenster der Graubox ein Modell in der Öffnung.
//!
//! Die Scheibe bleibt die der Graubox ([`crate::graybox`]), hier kommen Rahmen, Griff,
//! Fensterbank und Sims dazu. Welche Art ein Fenster hat, folgt aus seinem Ort
//! ([`WindowKind::of`]). Derselbe Weg wie bei den Möbeln ([`super`]): beim Start gelesen, je
//! (Gebäude, Stockwerk, Oberfläche) zusammengeführt. Die äußere Hälfte liegt im Licht von
//! draußen, die innere in dem ihres Raums.
//!
//! - Rahmen altern wie die Türen: Jede Ecke trägt die Nummer ihres Fensters ([`crate::wear`]).
//! - Was in der Wand steckt oder wo sich die Hälften berühren, wird nicht gezeichnet.
//! - Steht ein Möbel oder Kulisse im Weg, endet die Bank bündig mit der Wand.
//! - Schatten werfen nicht die Modelle, sondern je Leiste ein Rechteck.
//! - Ohne GLB oder mit `--kaesten` stehen dieselben Leisten als Quader da.
//!
//! Kollider, Wege und Tageslichtanteil kennen keine Rahmen.

use city_content::{DistrictDef, DistrictLayout, UnitKind};
use city_core::PlaceId;
use city_graybox::walls::WALL_THICKNESS_MM;
use city_graybox::windows::{HOME, SHOP, WindowSize};
use city_graybox::{PlanRect, Space, WallAxis, Window};

use super::*;
use crate::graybox::{Cuboid, GrayPart, Look};
use crate::light::Sides;
use crate::wear::WINDOW_ROW;

/// So weit ragen die Bänke vor die Wand (mm), innen und außen.
const INNER_NOSE_MM: i32 = 30;
const OUTER_NOSE_MM: i32 = 40;
/// So weit stehen ihre Nasen seitlich über die Öffnung (mm).
const EAR_MM: i32 = 40;
/// Höhe der Nasen: innen ab der Unterkante der Öffnung nach oben, außen darum herum (mm).
const INNER_NOSE_Y_MM: [i32; 2] = [0, 26];
const OUTER_NOSE_Y_MM: [i32; 2] = [-20, 18];
/// Der Stoff hängt 4 cm vor der Wand, vor der Fensterbank; nur der Hüllquader reicht bis an
/// die Wand.
const CURTAINS: &str = "curtains";
/// Halbe Tiefe der Ersatzform (Meter).
const HALF_DEPTH: f32 = 0.03;
/// Halbe Wand (Meter).
const HALF_WALL: f32 = WALL_THICKNESS_MM as f32 / 2_000.0;
/// Wie die Ersatzform altert: Schlüssel in `props` der Materialdatei.
const BOX_NAME: &str = "window_paint";
/// Was näher an einer Ebene liegt, liegt darin (Meter).
const FLAT: f32 = 1e-4;

/// Art eines Fensters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WindowKind {
    /// Altbau: zwei Flügel, darüber ein Oberlicht.
    Transom,
    /// Altbau: zwei Flügel mit Sprossen.
    Bars,
    /// Billig saniert, aus Kunststoff.
    Plastic,
    /// Stahlrahmen in Treppenhäusern und Nebenräumen.
    Stairs,
    /// Schaufenster.
    Shop,
}

/// Leiste eines Rahmens in der Öffnung: links, unten, rechts, oben (Meter). x zählt von der
/// Mitte, von außen gesehen nach rechts, y von der Unterkante.
type Bar = [f32; 4];

impl WindowKind {
    pub const ALL: [Self; 5] = [
        Self::Transom,
        Self::Bars,
        Self::Plastic,
        Self::Stairs,
        Self::Shop,
    ];
    /// Was Wohnungen haben, reihum.
    const HOMES: [Self; 3] = [Self::Transom, Self::Bars, Self::Plastic];

    /// Modell unter `assets/`. Mittig um x = 0, y = 0 an der Unterkante der Öffnung, außen +Z.
    pub const fn path(self) -> &'static str {
        match self {
            Self::Transom => "props/building/window_home_transom.glb",
            Self::Bars => "props/building/window_home_bars.glb",
            Self::Plastic => "props/building/window_home_plastic.glb",
            Self::Stairs => "props/building/window_stairs.glb",
            Self::Shop => "props/building/window_shop.glb",
        }
    }

    /// Die Öffnung, in die es passt.
    pub const fn size(self) -> WindowSize {
        match self {
            Self::Shop => SHOP,
            _ => HOME,
        }
    }

    /// Breite und Höhe der Öffnung (Meter).
    fn opening(self) -> Vec2 {
        let s = self.size();
        Vec2::new(mm_to_meters(s.width_mm), mm_to_meters(s.top_mm - s.sill_mm))
    }

    /// Art eines Fensters dieser Breite. `flat` ist die laufende Nummer der Wohnung dahinter:
    /// Alle Fenster einer Wohnung sind gleich, Nachbarn haben andere.
    fn of(width_mm: i32, flat: Option<usize>) -> Self {
        match flat {
            _ if width_mm == SHOP.width_mm => Self::Shop,
            Some(n) => Self::HOMES[n % Self::HOMES.len()],
            None => Self::Stairs,
        }
    }

    /// Die Leisten des Rahmens, ohne Überlappung. Sie sind Ersatzform und Schatten.
    fn bars(self) -> Vec<Bar> {
        let (edge, uprights, rails): (f32, &[[f32; 2]], &[[f32; 2]]) = match self {
            Self::Transom => (0.07, &[[-0.055, 0.055]], &[[0.76, 0.89]]),
            Self::Bars => (0.07, &[[-0.05, 0.05]], &[[0.75, 0.78]]),
            Self::Plastic => (0.07, &[[-0.17, -0.07]], &[]),
            Self::Stairs => (0.04, &[], &[[0.41, 0.445], [0.77, 0.805]]),
            Self::Shop => (0.04, &[], &[[1.245, 1.285]]),
        };
        let size = self.opening();
        let (half, top) = (size.x / 2.0, size.y);
        let (left, right) = (-half + edge, half - edge);
        let mut out = vec![
            [-half, 0.0, left, top],
            [right, 0.0, half, top],
            [left, 0.0, right, edge],
            [left, top - edge, right, top],
        ];
        // Ein Oberlicht geht über die ganze Breite, der Pfosten endet darunter.
        let end = match self {
            Self::Transom => rails[0][0],
            _ => top - edge,
        };
        out.extend(uprights.iter().map(|&[x0, x1]| [x0, edge, x1, end]));
        for &[y0, y1] in rails {
            let mut from = left;
            for &[x0, x1] in uprights.iter().filter(|_| end > y1) {
                out.push([from, y0, x0, y1]);
                from = x1;
            }
            out.push([from, y0, right, y1]);
        }
        out
    }
}

/// Ein Rahmen an seinem Platz.
#[derive(Clone, Debug)]
pub struct WindowFrame {
    pub kind: WindowKind,
    pub place: PlaceId,
    building: String,
    floor: i8,
    /// Mitte der Öffnung an ihrer Unterkante (Welt).
    origin: Vec3,
    /// Drehung wie `PoseDef::rot`: +Z des Modells zeigt nach draußen.
    rot: u16,
    /// Ist vor der Wand Platz für die Nase der Bank, innen und außen?
    noses: [bool; 2],
}

/// Alle Rahmen, in der Reihenfolge von [`city_graybox::Graybox::windows`].
#[derive(Resource, Clone, Debug, Default)]
pub struct Frames(pub Vec<WindowFrame>);

pub fn frames(
    def: &DistrictDef,
    layout: &DistrictLayout,
    spaces: &[Space],
    windows: &[Window],
    furn: &Furnishing,
) -> Frames {
    let units = def.buildings.iter().flat_map(|b| &b.units);
    let flats = units.filter(|u| u.kind == UnitKind::Apartment).enumerate();
    let flats: BTreeMap<PlaceId, usize> = flats
        .flat_map(|(n, u)| u.rooms.iter().map(move |r| (n, r)))
        .filter_map(|(n, r)| Some((layout.place_id(&r.id)?, n)))
        .collect();
    let rooms: BTreeMap<PlaceId, PlanRect> = spaces.iter().map(|s| (s.place, s.rect)).collect();
    let frame = |w: &Window| {
        let (room, line) = (rooms[&w.place], w.edge.line);
        let rot = match w.edge.axis {
            WallAxis::AlongX if line == room.y1 => 0,
            WallAxis::AlongZ if line == room.x1 => 90,
            WallAxis::AlongX => 180,
            WallAxis::AlongZ => 270,
        };
        let mid = i32::midpoint(w.edge.from, w.edge.to);
        let (x, z) = match w.edge.axis {
            WallAxis::AlongX => (mid, line),
            WallAxis::AlongZ => (line, mid),
        };
        let y = floor_elevation_mm(w.floor) + w.sill_mm;
        WindowFrame {
            kind: WindowKind::of(w.edge.to - w.edge.from, flats.get(&w.place).copied()),
            place: w.place,
            building: w.building.clone(),
            floor: w.floor,
            origin: Vec3::from([x, y, z].map(mm_to_meters)),
            rot,
            noses: [
                is_free(furn, nose(w, rot, false)),
                is_free(furn, nose(w, rot, true)),
            ],
        }
    };
    Frames(windows.iter().map(frame).collect())
}

/// Platz der Nase vor der Wand, als kleinste und größte Ecke (mm, Welt).
fn nose(w: &Window, rot: u16, outside: bool) -> [[i32; 3]; 2] {
    let (deep, [low, high]) = match outside {
        true => (OUTER_NOSE_MM, OUTER_NOSE_Y_MM),
        false => (INNER_NOSE_MM, INNER_NOSE_Y_MM),
    };
    let wall = WALL_THICKNESS_MM / 2;
    let (line, from, to) = (w.edge.line, w.edge.from - EAR_MM, w.edge.to + EAR_MM);
    // Draußen ist bei 0° und 90° die größere Koordinate.
    let (near, far) = match (rot < 180) == outside {
        true => (line + wall, line + wall + deep),
        false => (line - wall - deep, line - wall),
    };
    let y = floor_elevation_mm(w.floor) + w.sill_mm;
    match w.edge.axis {
        WallAxis::AlongX => [[from, y + low, near], [to, y + high, far]],
        WallAxis::AlongZ => [[near, y + low, from], [far, y + high, to]],
    }
}

/// Steht dort nichts?
fn is_free(furn: &Furnishing, [min, max]: [[i32; 3]; 2]) -> bool {
    let hits = |lo: [i32; 3], hi: [i32; 3]| (0..3).all(|k| lo[k] < max[k] && min[k] < hi[k]);
    let furniture = furn.placements.iter().filter_map(|p| {
        let (r, y) = (p.footprint?, floor_elevation_mm(p.floor));
        Some(([r.x0, y, r.y0], [r.x1, y + p.height_mm, r.y1]))
    });
    let decor = furn.decor.iter().filter(|d| d.prop != CURTAINS);
    let decor = decor.map(|d| (d.min_mm, d.max_mm));
    !furniture.chain(decor).any(|(lo, hi)| hits(lo, hi))
}

impl WindowFrame {
    fn at(&self, p: Vec3) -> Vec3 {
        self.origin + turn(self.rot, p)
    }

    /// Ort, in dessen Licht etwas bei `p` liegt (gedreht, ohne [`Self::origin`]).
    fn light(&self, p: Vec3) -> Option<PlaceId> {
        (p.dot(turn(self.rot, Vec3::Z)) < 0.0).then_some(self.place)
    }

    /// Die Leisten als Quader, an der Wandlinie geteilt wie die Zargen der Türen: Jede Hälfte
    /// liegt im Licht ihrer Seite.
    pub fn boxes(&self) -> impl Iterator<Item = (Cuboid, Sides)> {
        let out = turn(self.rot, Vec3::Z);
        self.kind.bars().into_iter().flat_map(move |bar| {
            let [x0, y0, x1, y1] = bar;
            [-HALF_DEPTH, HALF_DEPTH].map(|deep| {
                let a = self.at(Vec3::new(x0, y0, 0.0));
                let b = self.at(Vec3::new(x1, y1, deep));
                let place = (deep < 0.0).then_some(self.place);
                let sides = Facing::ALL.map(|f| {
                    let normal = Vec3::from(f.normal().map(|n| n as f32));
                    // An der Wandlinie berühren sich die Hälften.
                    (normal.dot(out) * deep >= 0.0).then_some((place, f))
                });
                ([a.min(b).to_array(), a.max(b).to_array()], sides)
            })
        })
    }

    /// Schatten: je Leiste ein Rechteck auf der Wandlinie.
    fn shadow(&self, out: &mut Shadow) {
        for [x0, y0, x1, y1] in self.kind.bars() {
            let base = out.positions.len() as u32;
            let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
            let corners = corners.map(|[x, y]| self.at(Vec3::new(x, y, 0.0)));
            out.positions.extend(corners);
            out.triangles
                .extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
        }
    }
}

/// `model` für eine Öffnung dieser Größe: ohne Nasen, für die kein Platz ist, und ohne Flächen,
/// die niemand sieht.
fn fitted(model: &Model, opening: Vec2, [inner, outer]: [bool; 2]) -> Model {
    let half = opening.x / 2.0;
    let mut out = model.moved(|p| {
        let free = if p.z < 0.0 { inner } else { outer };
        if free || p.z.abs() <= HALF_WALL - FLAT {
            return p;
        }
        Vec3::new(
            p.x.clamp(-half, half),
            p.y.max(0.0),
            p.z.clamp(-HALF_WALL, HALF_WALL),
        )
    });
    for part in &mut out.parts {
        let points = &part.positions;
        part.triangles.retain(|t| {
            let corners = t.map(|i| points[i as usize]);
            let [a, b, c] = corners;
            let normal = (b - a).cross(c - a);
            normal.length() > 1e-9 && !hidden(corners, normal.normalize(), opening)
        });
    }
    out
}

/// Liegt das Dreieck an der Wand oder dort, wo sich äußere und innere Hälfte berühren?
fn hidden(corners: [Vec3; 3], normal: Vec3, opening: Vec2) -> bool {
    let all = |is: &dyn Fn(Vec3) -> bool| corners.iter().all(|&p| is(p));
    let near = |a: f32, b: f32| (a - b).abs() < FLAT;
    let half = opening.x / 2.0;
    let in_wall = all(&|p| p.z.abs() < HALF_WALL + FLAT);
    let at_sides = normal.x.abs() > 0.99 && all(&|p| near(p.x.abs(), half));
    let below = normal.y < -0.99 && all(&|p| near(p.y, 0.0));
    let above = normal.y > 0.99 && all(&|p| near(p.y, opening.y));
    let halves = normal.z.abs() > 0.99 && all(&|p| near(p.z, 0.0));
    // Die Rückseite der Nase neben der Öffnung.
    let beside = all(&|p| p.x > half - FLAT) || all(&|p| p.x < FLAT - half);
    let ears = beside
        && (all(&|p| near(p.z, -HALF_WALL)) && normal.z > 0.99
            || all(&|p| near(p.z, HALF_WALL)) && normal.z < -0.99);
    in_wall && (at_sides || below || above || halves) || ears
}

/// Wie weit ein Modell nicht in seine Öffnung passt.
fn misfit(model: &Model, kind: WindowKind) -> Option<String> {
    let [min, max] = model.hull();
    let (size, ear) = (kind.opening(), mm_to_meters(EAR_MM));
    let wide = |x: f32| x - x.clamp(size.x / 2.0, size.x / 2.0 + ear);
    let deep = |z: f32, nose: i32| (z - HALF_WALL - mm_to_meters(nose)).max(0.0);
    let off = deviations(&[
        ("links", wide(-min.x)),
        ("rechts", wide(max.x)),
        ("innen", deep(-min.z, INNER_NOSE_MM)),
        ("außen", deep(max.z, OUTER_NOSE_MM)),
        ("unten", (mm_to_meters(OUTER_NOSE_Y_MM[0]) - min.y).max(0.0)),
        ("oben", max.y - size.y),
    ]);
    (!off.is_empty()).then(|| format!("passt nicht in die Öffnung ({})", off.join(", ")))
}

/// Die gelesenen Rahmen.
#[derive(Clone, Debug, Default)]
pub(super) struct WindowModels(BTreeMap<WindowKind, Arc<Model>>);

impl WindowModels {
    /// Liest die Rahmen; `file` wie bei [`ModelSet::read`]. Dazu, was der Start meldet.
    pub(super) fn read(
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> (Self, Vec<String>) {
        let (mut out, mut notes, mut missing) = (Self::default(), Vec::new(), Vec::new());
        for kind in WindowKind::ALL {
            let path = kind.path();
            let read = || file(path)?.map(|b| Model::read(&b)).transpose();
            match read() {
                Ok(Some(model)) => {
                    notes.extend(misfit(&model, kind).map(|m| format!("Fenster {path}: {m}")));
                    out.0.insert(kind, Arc::new(model));
                }
                Ok(None) => missing.push(path),
                Err(e) => notes.push(format!("Fenster {path}: {e}")),
            }
        }
        if !missing.is_empty() {
            notes.push(format!(
                "Fenster ohne GLB, sie haben Rahmen aus Quadern: {}. ./scripts/build-assets.sh \
                 baut sie.",
                missing.join(", ")
            ));
        }
        (out, notes)
    }
}

/// Alles, woraus die Meshes eines Stockwerks entstehen.
type Level<'a> = (&'a str, i8);

/// Die Modelle aller Rahmen, zusammengefasst je (Gebäude, Stockwerk, Material).
fn merge<'a>(
    frames: impl IntoIterator<Item = (usize, &'a WindowFrame)>,
    models: &WindowModels,
    light: &LightMap,
) -> BTreeMap<(Level<'a>, SurfaceKey, Arc<str>), (Surface, Shape)> {
    let mut fits: BTreeMap<(WindowKind, [bool; 2]), Model> = BTreeMap::new();
    let mut out: BTreeMap<_, (Surface, Shape)> = BTreeMap::new();
    for (i, f) in frames {
        let Some(model) = models.0.get(&f.kind) else {
            continue;
        };
        let new = || fitted(model, f.kind.opening(), f.noses);
        let model = fits.entry((f.kind, f.noses)).or_insert_with(new);
        for part in &model.parts {
            let level = (f.building.as_str(), f.floor);
            let (_, shape) = out
                .entry((level, part.surface.key(), part.name.clone()))
                .or_insert_with(|| (part.surface, Shape::default()));
            shape.push(part, (|v| turn(f.rot, v), f.origin), |corners, facing| {
                let mid = (corners[0] + corners[1] + corners[2]) / 3.0;
                light.uv(f.light(mid), facing)
            });
            shape.own(owner(WINDOW_ROW, i));
        }
    }
    out
}

/// Der Schatten der Rahmen eines Stockwerks. Er geht mit dem Schnitt wie sie selbst, liegt aber
/// immer auf der Ebene der Sonne; `graybox::apply_cut` nähme ihn dort weg.
#[derive(Component, Clone, Debug)]
pub struct FrameShadow(GrayPart);

pub struct WindowsPlugin;

impl Plugin for WindowsPlugin {
    fn build(&self, app: &mut App) {
        let cut = cut_shadows.run_if(resource_exists_and_changed::<ViewCut>);
        app.add_systems(Update, cut.after(crate::graybox::cut_keys));
    }
}

fn shown(cut: &ViewCut, part: &GrayPart) -> Visibility {
    match cut.shows(part) {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    }
}

fn cut_shadows(cut: Res<ViewCut>, mut shadows: Query<(&FrameShadow, &mut Visibility)>) {
    for (shadow, mut vis) in &mut shadows {
        vis.set_if_neq(shown(&cut, &shadow.0));
    }
}

/// Legt die Meshes aller Rahmen an.
pub fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    (frames, models): (Frames, &ModelSet),
    cut: &ViewCut,
    light: &LightMap,
) {
    let models = &models.windows;
    let part = |(building, floor): Level| GrayPart {
        building: Some(building.to_owned()),
        floor,
        look: Look::Window,
    };
    let mut paints = Paints::default();
    let (mut count, mut triangles) = (0, 0);
    let all = || frames.0.iter().enumerate();
    for ((level, _, name), (surface, shape)) in merge(all(), models, light) {
        count += 1;
        triangles += shape.indices.len() / 3;
        let part = part(level);
        commands.spawn((
            Name::new(format!("fenster {} {}", level.0, level.1)),
            Mesh3d(meshes.add(shape.mesh())),
            MeshMaterial3d(paints.of(&surface, materials, light)),
            Shared(name.to_string()),
            NotShadowCaster,
            shown(cut, &part),
            part,
        ));
    }

    let mut shadows: BTreeMap<Level, Shadow> = BTreeMap::new();
    let mut boxes: BTreeMap<Level, (Vec<_>, Vec<_>)> = BTreeMap::new();
    for (i, f) in all() {
        let level = (f.building.as_str(), f.floor);
        if models.0.contains_key(&f.kind) {
            f.shadow(shadows.entry(level).or_default());
        } else {
            let (bars, owners) = boxes.entry(level).or_default();
            for (bar, sides) in f.boxes() {
                // Vier Ecken je gezeichneter Seite, wie in `sided_mesh`.
                let corners = 4 * sides.iter().flatten().count();
                owners.extend(std::iter::repeat_n(owner(WINDOW_ROW, i), corners));
                bars.push((bar, sides));
            }
        }
    }
    if !boxes.is_empty() {
        let material = materials.add(light.lit(StandardMaterial {
            base_color: Look::Window.color(),
            perceptual_roughness: 0.8,
            reflectance: 0.2,
            ..default()
        }));
        for (level, (bars, owners)) in boxes {
            let mesh = light.sided_mesh(bars);
            let mesh = mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, owners);
            let part = part(level);
            commands.spawn((
                Name::new(format!("fenster {} {}", level.0, level.1)),
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material.clone()),
                Shared(BOX_NAME.into()),
                shown(cut, &part),
                part,
            ));
        }
    }
    let material = materials.add(shadow_material());
    for (level, shadow) in shadows {
        let part = part(level);
        commands.spawn((
            Name::new(format!("fenster schatten {} {}", level.0, level.1)),
            Mesh3d(meshes.add(shadow.mesh())),
            MeshMaterial3d(material.clone()),
            RenderLayers::layer(SHADOW_LAYER),
            shown(cut, &part),
            FrameShadow(part),
        ));
    }
    info!(
        "Fenster: {} Rahmen, {count} Meshes, {triangles} Dreiecke",
        frames.0.len()
    );
    commands.insert_resource(frames);
}

#[cfg(test)]
mod tests;
