//! Graubox des Viertels als Meshes (Aufgabe 3.1a, Notiz 0033).
//!
//! `city_graybox` liefert achsparallele Boxen. Hier entsteht daraus je
//! (Gebäude, Stockwerk, Darstellungsart) ein zusammengeführtes Mesh, damit
//! ein Stockwerk als Ganzes aus- und eingeblendet werden kann und die Zahl
//! der Draw-Calls klein bleibt.
//!
//! Fenster sind nur hier Löcher in der Wand, mit durchscheinenden Scheiben ([`glass_mesh`]);
//! ihre Rahmen zeichnet `models::windows`. Die
//! Kollider bleiben dort zu; Taste `G` zeigt deshalb eine volle Wand.
//!
//! Beobachtermodus (F2, Empfehlung a): keine Decken und Dächer
//! (Taste `C` oder `--decken` blendet sie ein), dazu der Stockwerk-Schnitt: gezeigt werden
//! alle Stockwerke bis einschließlich N (`Bild↑`/`Bild↓` bzw. `R`/`V`,
//! `--floor N`). Außenzonen bleiben immer sichtbar.

use std::collections::BTreeMap;

use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::RenderLayers,
    light::NotShadowCaster,
    math::Affine3A,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use city_content::materials::DistrictFinish;
use city_content::{DistrictDef, DistrictLayout, OutdoorZoneKind};
use city_core::PlaceId;
use city_graybox::lit::{LitFace, drawn_faces, lit_faces};
use city_graybox::windows::{panes, view_boxes};
use city_graybox::{BoxKind, GrayBox, Graybox, PlanRect, Space};
use city_materials::{SeenAt, Shared};
use city_scene::floor_name;

use crate::daylight::{LightMode, ShownLight};
use crate::light::LightMap;
use crate::skin::{Piece, Skin};
use crate::wear::{DECOR_ROW, owned, owner};

/// Darstellungsart: [`BoxKind`] plus die Art der Außenzone bei Böden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Look {
    /// Boden in Gebäuden.
    Floor,
    Ceiling,
    Wall,
    /// Senkrechte Außenseite von Wänden und Füllern, je Hausseite ein Mesh (`skin`).
    Facade,
    /// Stufen und Podeste.
    Stairs,
    Filler,
    Roof,
    /// Fensterscheibe, durchscheinend.
    Glass,
    Street,
    Sidewalk,
    Courtyard,
    /// Gelände unter dem Viertel (kein Teil der Graubox).
    Ground,
    /// Tür (`doors`, kein Teil der Graubox).
    Door,
    /// Fensterrahmen (`models::windows`, kein Teil der Graubox).
    Window,
}

impl Look {
    /// Farbe je Art; Töne so gewählt, dass sie auch im Schatten unterscheidbar
    /// bleiben.
    pub fn color(self) -> Color {
        match self {
            Look::Floor => Color::srgb(0.80, 0.74, 0.62),
            Look::Ceiling => Color::srgb(0.92, 0.92, 0.90),
            Look::Wall | Look::Facade => Color::srgb(0.90, 0.90, 0.92),
            Look::Stairs => Color::srgb(0.90, 0.52, 0.20),
            Look::Filler => Color::srgb(0.50, 0.30, 0.32),
            Look::Roof => Color::srgb(0.55, 0.36, 0.30),
            // Hell und kaum blau; wie dicht, sagt je Ecke [`glass_mesh`].
            Look::Glass => Color::srgba(0.82, 0.90, 0.93, 0.30),
            Look::Street => Color::srgb(0.24, 0.24, 0.27),
            Look::Sidewalk => Color::srgb(0.60, 0.60, 0.58),
            Look::Courtyard => Color::srgb(0.46, 0.58, 0.36),
            Look::Ground => Color::srgb(0.33, 0.38, 0.30),
            Look::Door => Color::srgb(0.74, 0.52, 0.32),
            Look::Window => Color::srgb(0.84, 0.80, 0.69),
        }
    }

    const fn is_cover(self) -> bool {
        matches!(self, Look::Ceiling | Look::Roof)
    }

    /// Wirft das Teil Schatten, auch wenn der Schnitt es verbirgt? Scheiben werfen
    /// nie einen, und Türen und Fensterrahmen stecken in den Wänden.
    const fn keeps_shadow(self) -> bool {
        !matches!(self, Look::Glass | Look::Door | Look::Window)
    }
}

/// Ein Mesh der Graubox.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct GrayPart {
    /// `None` für Außenzonen und Gelände.
    pub building: Option<String>,
    pub floor: i8,
    pub look: Look,
}

/// Lage eines Dachs, solange es verborgen ist und nur Schatten wirft: nach oben
/// viermal so dick.
///
/// Gegen Streifen verschiebt Bevy den Punkt, für den es im Schatten nachsieht, um
/// einige Texel nach oben. Bei Mauerkronen und Füllern gleich unter dem Dach reicht
/// das durch die 0,2 m des Dachs hindurch, und die Sonne scheint in Streifen darauf.
/// 0,6 m genügten aus der Nähe, 0,8 m auch in der Übersicht.
///
/// Zu sehen ist das Dach nur in seiner eigenen Lage, und nur die zählt für Atlas und Tiefe.
#[derive(Component, Clone, Copy, Debug)]
#[require(SeenAt)]
pub struct RoofShadow(Transform);

impl RoofShadow {
    const THICKER: f32 = 4.0;

    /// `bottom` ist die Unterkante des Dachs. Sie bleibt, wo sie ist.
    fn new(bottom: f32) -> Self {
        let up = bottom * (1.0 - Self::THICKER);
        let scale = Vec3::new(1.0, Self::THICKER, 1.0);
        Self(Transform::from_xyz(0.0, up, 0.0).with_scale(scale))
    }
}

/// Was gezeigt wird.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct ViewCut {
    /// Höchstes gezeigtes Stockwerk; `None` = alle.
    pub floor: Option<i8>,
    /// Decken und Dächer zeigen (im Beobachtermodus aus).
    pub covers: bool,
    /// Alle Stockwerke des Viertels, aufsteigend.
    pub levels: Vec<i8>,
}

impl ViewCut {
    /// Ist ein Teil bei diesem Schnitt sichtbar?
    pub fn shows(&self, part: &GrayPart) -> bool {
        if part.look.is_cover() && !self.covers {
            return false;
        }
        self.shows_level(part.building.is_some(), part.floor)
    }

    /// Ist ein Stockwerk zu sehen? Außenzonen und Gelände (`in_building =
    /// false`) sind immer zu sehen. Gilt auch für Kapseln (3.3).
    pub fn shows_level(&self, in_building: bool, floor: i8) -> bool {
        match self.floor {
            Some(n) if in_building => floor <= n,
            _ => true,
        }
    }

    /// Eine Stufe tiefer: alle → oberstes Stockwerk → … → unterstes.
    pub fn down(&mut self) {
        self.floor = match self.floor {
            None => self.levels.last().copied(),
            Some(n) => Some(
                self.levels
                    .iter()
                    .rev()
                    .copied()
                    .find(|&l| l < n)
                    .unwrap_or(n),
            ),
        };
    }

    /// Eine Stufe höher; über dem obersten Stockwerk wieder „alle“.
    pub fn up(&mut self) {
        if let Some(n) = self.floor {
            self.floor = self.levels.iter().copied().find(|&l| l > n);
        }
    }

    /// Text für Log und Fenstertitel.
    pub fn label(&self) -> String {
        match self.floor {
            None => "alle Stockwerke".into(),
            Some(n) => format!("bis {}", floor_name(n)),
        }
    }
}

/// Darstellungsart jeder Box; Böden von Außenzonen nach Art der Zone.
pub fn look_of(b: &GrayBox, zones: &BTreeMap<PlaceId, OutdoorZoneKind>) -> Look {
    match b.kind {
        BoxKind::Floor => match b.place.and_then(|p| zones.get(&p)) {
            Some(OutdoorZoneKind::Street) => Look::Street,
            Some(OutdoorZoneKind::Sidewalk) => Look::Sidewalk,
            Some(OutdoorZoneKind::Courtyard) => Look::Courtyard,
            None => Look::Floor,
        },
        BoxKind::Ceiling => Look::Ceiling,
        BoxKind::Wall | BoxKind::StairWall => Look::Wall,
        BoxKind::Stairs | BoxKind::Landing => Look::Stairs,
        BoxKind::Filler => Look::Filler,
        BoxKind::Roof => Look::Roof,
    }
}

/// Art jeder Außenzone, nach `PlaceId`.
pub fn zone_kinds(
    def: &DistrictDef,
    layout: &DistrictLayout,
) -> BTreeMap<PlaceId, OutdoorZoneKind> {
    def.outdoor
        .iter()
        .filter_map(|z| Some((layout.place_id(&z.id)?, z.kind)))
        .collect()
}

/// Quader als `[min, max]` in Metern.
pub type Cuboid = [[f32; 3]; 2];

/// Schlüssel eines Meshes: (Gebäude, Stockwerk, Darstellungsart).
pub type PartKey = (Option<String>, i8, Look);

/// Schlüssel der gezeichneten Meshes: wie [`PartKey`], dazu das Stück, in das `skin` große
/// Flächen teilt.
pub type DrawKey = (Option<String>, i8, Look, Piece);

/// Gruppiert die Boxen nach (Gebäude, Stockwerk, Darstellungsart), die Wände
/// mit Fensterlöchern, dazu die Scheiben. Die Reihenfolge folgt den sortierten
/// Listen, ist also stabil.
pub fn group(
    gb: &Graybox,
    zones: &BTreeMap<PlaceId, OutdoorZoneKind>,
) -> BTreeMap<PartKey, Vec<Cuboid>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (look, b) in drawn_boxes(gb, zones) {
        let (min, max) = (b.min(), b.max());
        out.entry((b.building.clone(), b.floor, look))
            .or_default()
            .push([[min.x, min.y, min.z], [max.x, max.y, max.z]]);
    }
    out
}

/// Alle Boxen der Ansicht mit ihrer Darstellungsart, erst die Boxen mit
/// Fensterlöchern, dann die Scheiben.
fn drawn_boxes(
    gb: &Graybox,
    zones: &BTreeMap<PlaceId, OutdoorZoneKind>,
) -> impl Iterator<Item = (Look, GrayBox)> {
    let boxes = view_boxes(gb).into_iter().map(|b| (look_of(&b, zones), b));
    boxes.chain(panes(gb).into_iter().map(|b| (Look::Glass, b)))
}

/// Wie [`group`], nur als Flächen, an den Raumgrenzen geteilt und sparsamer, wo sich
/// Boxen berühren.
fn group_faces(
    gb: &Graybox,
    zones: &BTreeMap<PlaceId, OutdoorZoneKind>,
    spaces: &[Space],
    skin: Option<&Skin>,
) -> BTreeMap<DrawKey, Vec<LitFace>> {
    let mut out: BTreeMap<DrawKey, Vec<LitFace>> = BTreeMap::new();
    let solid = view_boxes(gb);
    for (look, b) in drawn_boxes(gb, zones) {
        let faces = match look {
            // Eine Scheibe steht frei im Fenster, und durch sie sieht man hindurch.
            Look::Glass => lit_faces(&b, spaces),
            _ => drawn_faces(&b, spaces, &solid),
        };
        for face in faces {
            let parts = match skin {
                Some(skin) => skin.split(look, &b, face),
                None => vec![(look, Piece::Whole, face)],
            };
            for (look, piece, face) in parts {
                let key = (b.building.clone(), b.floor, look, piece);
                out.entry(key).or_default().push(face);
            }
        }
    }
    out
}

/// Ein Mesh aus achsparallelen Quadern (je 6 Flächen mit eigenen Normalen).
pub fn cuboids_mesh(boxes: &[Cuboid]) -> Mesh {
    sides_mesh(boxes.iter().map(|b| (*b, [true; 6])))
}

/// Wie [`cuboids_mesh`], je Quader nur die gewählten Seiten, in der Reihenfolge von
/// [`Facing::ALL`](city_graybox::lit::Facing::ALL).
pub fn sides_mesh(boxes: impl IntoIterator<Item = (Cuboid, [bool; 6])>) -> Mesh {
    let boxes: Vec<_> = boxes.into_iter().collect();
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(boxes.len() * 24);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(boxes.len() * 24);
    let mut indices: Vec<u32> = Vec::with_capacity(boxes.len() * 36);
    for ([[x0, y0, z0], [x1, y1, z1]], drawn) in boxes {
        // Je Fläche vier Ecken gegen den Uhrzeigersinn von außen gesehen.
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            (
                [1.0, 0.0, 0.0],
                [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
            ),
            (
                [-1.0, 0.0, 0.0],
                [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
            ),
            (
                [0.0, 1.0, 0.0],
                [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
            ),
            (
                [0.0, -1.0, 0.0],
                [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
            ),
            (
                [0.0, 0.0, 1.0],
                [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            ),
            (
                [0.0, 0.0, -1.0],
                [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
            ),
        ];
        let faces = faces.into_iter().zip(drawn).filter(|(_, drawn)| *drawn);
        for ((normal, corners), _) in faces {
            let base = positions.len() as u32;
            positions.extend(corners);
            normals.extend([normal; 4]);
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_indices(Indices::U32(indices))
}

/// Oberkante des Geländes (mm, Welt). Der Absatz zu den Außenzonen auf Höhe 0
/// ist zu sehen, und der Spieler kommt von jeder Seite wieder hinauf
/// (Notiz 0041).
pub const GROUND_TOP_MM: i32 = -50;

/// Gelände: eine Platte knapp unter den Außenzonen, etwas größer als das
/// Viertel. Flächen ohne Zone (zwischen den Häusern) zeigen sie. Über
/// Gebäuden mit Keller ist sie ausgespart, damit der Stockwerk-Schnitt den
/// Keller zeigt. Dieselben Quader sind der Kollider
/// (`colliders::spawn_all`).
pub(crate) fn ground_boxes(gb: &Graybox) -> Vec<Cuboid> {
    const MARGIN_MM: i32 = 12_000;
    const BOTTOM_MM: i32 = -420;
    let plan = |b: &GrayBox| b.plan();
    let Some(all) = gb.boxes.iter().map(plan).reduce(|a, b| a.union_bounds(&b)) else {
        return Vec::new();
    };
    let mut cellars: BTreeMap<&str, PlanRect> = BTreeMap::new();
    for b in &gb.boxes {
        if let Some(name) = b.building.as_deref() {
            cellars
                .entry(name)
                .and_modify(|r| *r = r.union_bounds(&b.plan()))
                .or_insert_with(|| b.plan());
        }
    }
    let cuts: Vec<PlanRect> = cellars
        .into_iter()
        .filter(|(name, _)| {
            gb.floors_by_building
                .get(*name)
                .is_some_and(|f| f.first().is_some_and(|&lowest| lowest < 0))
        })
        .map(|(_, r)| r)
        .collect();
    all.grow(MARGIN_MM)
        .subtract(&cuts)
        .into_iter()
        .map(|r| {
            let b = GrayBox::over(BoxKind::Floor, None, 0, None, r, BOTTOM_MM, GROUND_TOP_MM);
            let (min, max) = (b.min(), b.max());
            [[min.x, min.y, min.z], [max.x, max.y, max.z]]
        })
        .collect()
}

/// Boxen der Graubox für die Sichtprüfung der Beschriftungen (`hud`): eine
/// Beschriftung erscheint nur, wenn zwischen Kamera und Kopf keine gezeigte
/// Box liegt.
#[derive(Resource, Clone, Debug, Default)]
pub struct Occluders {
    pub boxes: Vec<(GrayPart, Vec3, Vec3)>,
    /// Blätter und Zargen der Türen, geführt von `doors`.
    pub doors: Vec<DoorPart>,
    /// Der Wagen der Tram, solange er da ist, geführt von `tram`.
    pub tram: Option<(Vec3, Vec3)>,
}

/// Blatt oder Zargenstück einer Tür als Hindernis für Blicke: ein Quader in
/// seinem eigenen Raum.
#[derive(Clone, Debug)]
pub struct DoorPart {
    /// Portal der Tür.
    pub portal: usize,
    pub part: GrayPart,
    /// Von der Welt in den Raum des Quaders.
    pub to_local: Affine3A,
    pub cuboid: Cuboid,
}

impl DoorPart {
    fn hit_by(&self, a: Vec3, b: Vec3) -> bool {
        let [a, b] = [a, b].map(|p| self.to_local.transform_point3(p));
        let [min, max] = self.cuboid.map(Vec3::from);
        segment_hits_box(a, b, min, max)
    }
}

impl Occluders {
    /// Schneidet die Strecke `a → b` eine bei `cut` gezeigte Box?
    pub fn blocks(&self, cut: &ViewCut, a: Vec3, b: Vec3) -> bool {
        let mut boxes = self.boxes.iter();
        let mut doors = self.doors.iter();
        boxes.any(|(part, min, max)| cut.shows(part) && segment_hits_box(a, b, *min, *max))
            || doors.any(|d| cut.shows(&d.part) && d.hit_by(a, b))
            || (self.tram).is_some_and(|(min, max)| segment_hits_box(a, b, min, max))
    }

    /// Geht die Strecke `a → b` durch ein Türblatt, offen oder zu, oder eine Zarge?
    /// Die Tür des Portals `but` zählt nicht.
    pub fn door_between(&self, a: Vec3, b: Vec3, but: Option<usize>) -> bool {
        let mut others = self.doors.iter().filter(|d| Some(d.portal) != but);
        others.any(|d| d.hit_by(a, b))
    }
}

/// Schnitt einer Strecke mit einer achsparallelen Box.
pub fn segment_hits_box(a: Vec3, b: Vec3, min: Vec3, max: Vec3) -> bool {
    segment_enters_box(a, b, min, max).is_some()
}

/// Wo eine Strecke in eine achsparallele Box eintritt, als Anteil ihrer Länge
/// (Slab-Verfahren).
pub fn segment_enters_box(a: Vec3, b: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let d = b - a;
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for axis in 0..3 {
        let (o, v, lo, hi) = (a[axis], d[axis], min[axis], max[axis]);
        if v.abs() < 1e-9 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let (mut ta, mut tb) = ((lo - o) / v, (hi - o) / v);
        if ta > tb {
            std::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta);
        t1 = t1.min(tb);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

/// Wie dicht eine Scheibe an ihren Ecken ist, als Anteil am Alphawert von [`Look::Glass`]: unten
/// links, unten rechts, oben rechts, oben links, von der Seite gesehen, auf die man blickt.
/// Der helle Schein in der oberen Ecke sieht nach Spiegelung aus und kostet kein Dreieck. Von
/// draußen spiegelt eine Scheibe am Tag mehr als von drinnen.
const SHEEN_OUTSIDE: [f32; 4] = [0.35, 0.20, 0.45, 1.0];
const SHEEN_INSIDE: [f32; 4] = [0.20, 0.12, 0.25, 0.50];

/// Scheiben: wie [`LightMap::faces_mesh`], mit dem Schein als Farbe der Ecken.
fn glass_mesh(light: &LightMap, faces: &[LitFace]) -> Mesh {
    let colors: Vec<[f32; 4]> = faces
        .iter()
        .flat_map(|face| match face.place {
            None => SHEEN_OUTSIDE,
            Some(_) => SHEEN_INSIDE,
        })
        .map(|share| [1.0, 1.0, 1.0, share])
        .collect();
    light
        .faces_mesh(faces)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
}

/// Erzeugt die Meshes der Graubox. `cut` gibt den Anfangsschnitt vor
/// (Stockwerk, Decken); zurück kommt er mit den Stockwerken des Viertels. Mit
/// `light` nehmen alle Flächen ihr Umgebungslicht aus der Lichttextur, wie immer im
/// Spiel; `None` ist für den Vergleich in den Tests. Mit `finish` bekommen die Flächen
/// ihr Schichtmaterial (`skin`), sonst bleiben sie einfarbig.
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    def: &DistrictDef,
    layout: &DistrictLayout,
    gb: &Graybox,
    mut cut: ViewCut,
    light: Option<&LightMap>,
    finish: Option<&DistrictFinish>,
) -> ViewCut {
    let zones = zone_kinds(def, layout);
    let skin = finish.map(|f| Skin::new(f, def, layout, gb));
    let mut parts = group(gb, &zones);
    parts.insert((None, 0, Look::Ground), ground_boxes(gb));

    let mut levels: Vec<i8> = Vec::new();
    let mut occluders = Occluders::default();
    let mut roofs: BTreeMap<&PartKey, f32> = BTreeMap::new();
    for (key, boxes) in &parts {
        let (building, floor, look) = key.clone();
        if building.is_some() && !levels.contains(&floor) {
            levels.push(floor);
        }
        if look == Look::Roof {
            let bottom = boxes.iter().map(|b| b[0][1]).fold(f32::MAX, f32::min);
            roofs.insert(key, bottom);
        }
        // Durch Fenster sind Beschriftungen zu lesen, wie die Leute zu sehen sind.
        if !matches!(look, Look::Ground | Look::Glass) {
            let part = GrayPart {
                building,
                floor,
                look,
            };
            occluders.boxes.extend(
                boxes
                    .iter()
                    .map(|[lo, hi]| (part.clone(), Vec3::from(*lo), Vec3::from(*hi))),
            );
        }
    }

    // Mit Licht eigene Flächen je Raum und Stück, sonst die Quader selbst.
    let shapes: BTreeMap<DrawKey, Mesh> = match light {
        None => {
            let whole = |((b, f, l), boxes): (&PartKey, &Vec<_>)| {
                ((b.clone(), *f, *l, Piece::Whole), cuboids_mesh(boxes))
            };
            parts.iter().map(whole).collect()
        }
        Some(light) => {
            let faces = group_faces(
                gb,
                &zones,
                &city_graybox::spaces(def, layout).0,
                skin.as_ref(),
            );
            let faces = faces.iter().map(|(k, f)| {
                let mesh = match k.2 {
                    Look::Glass => glass_mesh(light, f),
                    _ => light.faces_mesh(f),
                };
                (k.clone(), mesh)
            });
            // Das Gelände liegt ganz draußen.
            // Von unten sieht es niemand, und die Fläche kostete im Atlas ein Zehntel.
            let sides = city_graybox::Facing::ALL
                .map(|f| (f != city_graybox::Facing::Down).then_some((None, f)));
            let ground = ground_boxes(gb).into_iter().map(|b| (b, sides));
            let ground = (
                (None, 0, Look::Ground, Piece::Whole),
                light.sided_mesh(ground),
            );
            faces.chain([ground]).collect()
        }
    };

    let mut mats: BTreeMap<(Look, bool), Handle<StandardMaterial>> = BTreeMap::new();
    let mut triangles = 0usize;
    let mesh_count = shapes.len();
    for ((building, floor, look, piece), shape) in shapes {
        let layered = skin
            .as_ref()
            .and_then(|s| s.layered(building.as_deref(), look, piece));
        let material = mats
            .entry((look, layered.is_some()))
            .or_insert_with(|| {
                let material = StandardMaterial {
                    // Schichten bringen ihre Farbe selbst mit und rechnen das Raumlicht
                    // von Weiß aus um.
                    base_color: match layered {
                        Some(_) => Color::WHITE,
                        None => look.color(),
                    },
                    alpha_mode: match look {
                        Look::Glass => AlphaMode::Blend,
                        _ => AlphaMode::Opaque,
                    },
                    perceptual_roughness: 0.9,
                    reflectance: 0.2,
                    ..default()
                };
                materials.add(match light {
                    Some(light) => light.lit(material),
                    None => material,
                })
            })
            .clone();
        let name = format!(
            "graubox {} {} {:?} {:?}",
            building.as_deref().unwrap_or("aussen"),
            floor,
            look,
            piece
        );
        let part = GrayPart {
            building,
            floor,
            look,
        };
        let visibility = if cut.shows(&part) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        triangles += shape.indices().map_or(0, |i| i.len() / 3);
        let shape = match layered {
            Some(_) => shape,
            None => owned(shape, owner(DECOR_ROW, 0)),
        };
        let bottom = roofs.get(&(part.building.clone(), floor, look)).copied();
        let mut mesh = commands.spawn((
            Name::new(name),
            Mesh3d(meshes.add(shape)),
            MeshMaterial3d(material),
            part,
            visibility,
        ));
        match layered {
            Some(layered) => mesh.insert(layered),
            // Fenster und Räume, die es nur als Block gibt.
            None => mesh.insert(Shared(match look {
                Look::Glass => "glass".into(),
                _ => String::new(),
            })),
        };
        if let Some(bottom) = bottom {
            mesh.insert(RoofShadow::new(bottom));
        }
        if look == Look::Glass {
            // Sonst fiele durch das Fenster kein Licht: Durchscheinende Flächen
            // werfen einen vollen Schatten. Die Reihenfolge zu durchscheinenden
            // Möbeln folgt den Mitten der Meshes; steht sie einmal falsch, ändert
            // das nur den Farbton ein wenig, denn beide schreiben keine Tiefe.
            mesh.insert(NotShadowCaster);
        }
    }
    levels.sort_unstable();
    cut.levels = levels;
    commands.insert_resource(occluders);
    info!(
        "Graubox: {} Boxen, {} Fenster, {} Meshes, {} Dreiecke, {} Befunde",
        gb.boxes.len(),
        gb.windows.len(),
        mesh_count,
        triangles,
        gb.findings.len()
    );
    for f in &gb.findings {
        warn!("Graubox-Befund: {f}");
    }
    cut
}

/// Tasten für den Schnitt: `Bild↓`/`V` tiefer, `Bild↑`/`R` höher, `C` Decken.
pub fn cut_keys(keys: Res<ButtonInput<KeyCode>>, mut cut: ResMut<ViewCut>) {
    if keys.any_just_pressed([KeyCode::PageDown, KeyCode::KeyV]) {
        cut.down();
    }
    if keys.any_just_pressed([KeyCode::PageUp, KeyCode::KeyR]) {
        cut.up();
    }
    if keys.just_pressed(KeyCode::KeyC) {
        cut.covers = !cut.covers;
    }
}

/// Ebene der Teile, die der Schnitt aus dem Bild nimmt und die trotzdem Schatten
/// werfen. Die Sonne leuchtet auch auf sie ([`crate::daylight::Sun`]), die Kamera
/// zeigt nur Ebene 0.
pub const SHADOW_LAYER: usize = 1;

/// Setzt die Sichtbarkeit nach dem Schnitt.
///
/// Am Tag ([`LightMode::Day`]) werfen verborgene Decken und Stockwerke weiter
/// Schatten, sonst schiene die Sonne durch das fehlende Dach auf jeden Boden. Im
/// Arbeitslicht soll sie das. Ein verborgenes Dach über gezeigten Wänden ist dabei
/// dicker ([`RoofShadow`]).
pub fn apply_cut(
    mut commands: Commands,
    cut: Res<ViewCut>,
    light: Res<ShownLight>,
    mut parts: Query<(Entity, &GrayPart, &mut Visibility, Option<&RenderLayers>)>,
    mut roofs: Query<(&GrayPart, &RoofShadow, &mut Transform)>,
) {
    if !cut.is_changed() && !light.is_changed() {
        return;
    }
    if cut.is_changed() {
        info!(
            "Schnitt: {}{}",
            cut.label(),
            if cut.covers { ", mit Decken" } else { "" }
        );
    }
    for (entity, part, mut vis, layers) in &mut parts {
        let shown = cut.shows(part);
        let shadow = !shown && light.0 == LightMode::Day && part.look.keeps_shadow();
        vis.set_if_neq(match shown || shadow {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
        match (shadow, layers.is_some()) {
            (true, false) => {
                let shadow_only = RenderLayers::layer(SHADOW_LAYER);
                commands.entity(entity).insert(shadow_only);
            }
            (false, true) => {
                commands.entity(entity).remove::<RenderLayers>();
            }
            _ => {}
        }
    }
    for (part, thicker, mut transform) in &mut roofs {
        let hidden = light.0 == LightMode::Day && !cut.shows(part);
        let over_walls = cut.shows_level(part.building.is_some(), part.floor);
        transform.set_if_neq(match hidden && over_walls {
            true => thicker.0,
            false => Transform::IDENTITY,
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use city_content::materials::MaterialsDef;
    use city_materials::{LayeredMaterialPlugin, Walls};

    use super::*;

    fn part(building: Option<&str>, floor: i8, look: Look) -> GrayPart {
        GrayPart {
            building: building.map(str::to_owned),
            floor,
            look,
        }
    }

    #[test]
    fn cut_steps_through_levels() {
        let mut cut = ViewCut {
            floor: None,
            covers: false,
            levels: vec![-1, 0, 1, 2],
        };
        let mut seen = Vec::new();
        for _ in 0..5 {
            cut.down();
            seen.push(cut.floor);
        }
        assert_eq!(seen, [Some(2), Some(1), Some(0), Some(-1), Some(-1)]);
        cut.up();
        assert_eq!(cut.floor, Some(0));
        cut.floor = Some(2);
        cut.up();
        assert_eq!(cut.floor, None);
    }

    #[test]
    fn cut_hides_upper_floors_and_covers() {
        let cut = ViewCut {
            floor: Some(0),
            covers: false,
            levels: vec![-1, 0, 1],
        };
        assert!(cut.shows(&part(Some("house_a"), 0, Look::Wall)));
        assert!(!cut.shows(&part(Some("house_a"), 1, Look::Floor)));
        assert!(!cut.shows(&part(Some("house_a"), 0, Look::Ceiling)));
        assert!(cut.shows(&part(None, 0, Look::Street)));
        assert!(cut.shows(&part(None, 0, Look::Ground)));
        let keller = ViewCut {
            floor: Some(-1),
            ..cut.clone()
        };
        assert!(keller.shows(&part(None, 0, Look::Ground)));
        assert!(!keller.shows(&part(Some("house_a"), 0, Look::Floor)));
        assert!(keller.shows(&part(None, 0, Look::Sidewalk)));
    }

    /// Die Graubox von `mini`, gezeichnet ohne Decken, mit ihren Materialien.
    fn mini() -> (World, Graybox, ViewCut, Assets<StandardMaterial>) {
        let reg = crate::walk_tests::registry();
        let (def, layout) = (
            reg.district("mini").unwrap(),
            reg.district_layout("mini").unwrap(),
        );
        let gb = city_graybox::build(def, layout);
        let mut world = World::new();
        let mut materials = Assets::default();
        let cut = spawn(
            &mut world.commands(),
            &mut Assets::default(),
            &mut materials,
            def,
            layout,
            &gb,
            ViewCut {
                floor: None,
                covers: false,
                levels: Vec::new(),
            },
            None,
            None,
        );
        world.flush();
        (world, gb, cut, materials)
    }

    /// Atlas und Tiefe entstehen beim ersten Bild. Was zu sehen ist, passt immer dazu, auch
    /// wenn das Viertel zuerst am Tag ohne Decken gezeigt wird und das Dach nur Schatten wirft.
    #[test]
    fn atlas_und_tiefe_passen_zu_dem_was_man_sieht() {
        let reg = crate::walk_tests::registry();
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let (def, layout) = (def.unwrap(), layout.unwrap());
        let gb = city_graybox::build(def, layout);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let skins = MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap();
        let states = [LightMode::Day, LightMode::Fixed].map(|l| [(l, false), (l, true)]);
        for first in states.into_iter().flatten() {
            let mut app = crate::walk_tests::physics_app();
            app.init_asset::<StandardMaterial>()
                .init_asset::<Image>()
                .init_asset::<bevy::shader::Shader>()
                .add_plugins(LayeredMaterialPlugin(skins.clone()))
                .add_systems(Update, apply_cut);
            app.finish();
            app.cleanup();
            let world = app.world_mut();
            let mut meshes = world.remove_resource::<Assets<Mesh>>().unwrap();
            let mut materials = Assets::default();
            let cut = spawn(
                &mut world.commands(),
                &mut meshes,
                &mut materials,
                def,
                layout,
                &gb,
                ViewCut {
                    floor: None,
                    covers: first.1,
                    levels: Vec::new(),
                },
                None,
                Some(&skins.district),
            );
            world.insert_resource(meshes);
            world.insert_resource(materials);
            world.insert_resource(cut);
            world.flush();
            // Erst der Anfang, dann `C` an und aus, bei Tag und im Arbeitslicht.
            for (light, covers) in [first].into_iter().chain(states.into_iter().flatten()) {
                let state = format!("zuerst {first:?}, dann {:?}", (light, covers));
                app.insert_resource(ShownLight(light));
                app.world_mut().resource_mut::<ViewCut>().covers = covers;
                app.update();
                let roofs = check_atlas_and_depth(&mut app, &state);
                assert_eq!(roofs > 0, covers, "{state}");
            }
        }
    }

    /// Vergleicht jede sichtbare Baufläche mit ihrer Tiefe und ihren Stellen im Atlas. Zurück
    /// kommt die Zahl der Dächer.
    fn check_atlas_and_depth(app: &mut App, state: &str) -> usize {
        let world = app.world_mut();
        let mut parts = world.query::<(Entity, &GrayPart, &Mesh3d, &GlobalTransform)>();
        let (cut, meshes) = (
            world.resource::<ViewCut>(),
            world.resource::<Assets<Mesh>>(),
        );
        let walls = world.resource::<Walls>();
        let mut roofs = 0;
        for (entity, part, mesh, place) in parts.iter(world) {
            let (true, Some(depth)) = (cut.shows(part), walls.corners(entity)) else {
                continue;
            };
            roofs += usize::from(part.look == Look::Roof);
            let mesh = meshes.get(&mesh.0).unwrap();
            let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
            let points = points.as_float3().unwrap();
            let Some(VertexAttributeValues::Float32x2(texels)) =
                mesh.attribute(Mesh::ATTRIBUTE_UV_1)
            else {
                panic!("{part:?} steht nicht im Atlas");
            };
            let corners: Vec<usize> = mesh.indices().unwrap().iter().collect();
            let seen = |&i: &usize| place.transform_point(points[i].into());
            assert_eq!(corners.len(), depth.len());
            for (i, depth) in corners.iter().zip(depth) {
                let off = seen(i).distance(Vec3::from(*depth));
                assert!(off < 1e-3, "{state}: Tiefe von {part:?} {off} m daneben");
            }
            // Jede Kante ist im Atlas so lang wie in der Welt, mit 64 Texeln je Meter.
            for edge in corners.chunks(3).flat_map(|t| [[t[0], t[1]], [t[1], t[2]]]) {
                let [a, b] = edge.map(|i| Vec2::from(texels[i]));
                let want = 64.0 * seen(&edge[0]).distance(seen(&edge[1]));
                let is = a.distance(b);
                assert!(
                    (is - want).abs() < 0.1,
                    "{state}: Atlas von {part:?} zeigt {is} statt {want} Texel"
                );
            }
        }
        roofs
    }

    /// Scheiben: ein Mesh je Haus und Stockwerk mit Fenstern, durchscheinend und
    /// ohne Schatten. Alles andere ist undurchsichtig und wirft Schatten.
    #[test]
    fn only_glass_is_see_through() {
        let (mut world, _, cut, materials) = mini();
        let mut glass = 0;
        let mut parts = world.query::<(
            &GrayPart,
            &MeshMaterial3d<StandardMaterial>,
            Has<NotShadowCaster>,
        )>();
        for (part, material, no_shadow) in parts.iter(&world) {
            let material = materials.get(&material.0).unwrap();
            let is_glass = part.look == Look::Glass;
            glass += usize::from(is_glass);
            assert_eq!(no_shadow, is_glass, "{part:?}");
            assert_eq!(material.alpha_mode == AlphaMode::Blend, is_glass);
            assert_eq!(material.base_color.alpha() < 1.0, is_glass);
            if is_glass {
                // Die Scheiben folgen dem Schnitt wie die Wände.
                let at = |floor| ViewCut {
                    floor: Some(floor),
                    ..cut.clone()
                };
                assert!(at(part.floor).shows(part) && !at(part.floor - 1).shows(part));
            }
        }
        assert_eq!(glass, 12);
    }

    /// Keine Scheibe ist dichter als die alte mit einem Viertel Deckkraft im Mittel, und von
    /// drinnen sieht man besser hindurch als von draußen.
    #[test]
    fn panes_are_clear() {
        let base = Look::Glass.color().alpha();
        let mean = |sheen: [f32; 4]| base * sheen.iter().sum::<f32>() / 4.0;
        assert!(mean(SHEEN_INSIDE) < mean(SHEEN_OUTSIDE) && mean(SHEEN_OUTSIDE) < 0.25);
        let light = LightMap::new(&mut Assets::default(), []);
        let face = |place| LitFace {
            facing: city_graybox::Facing::South,
            quad: [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]],
            place,
        };
        let mesh = glass_mesh(&light, &[face(None), face(Some(PlaceId(1)))]);
        let Some(bevy::mesh::VertexAttributeValues::Float32x4(colors)) =
            mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("Farben fehlen");
        };
        let alpha: Vec<f32> = colors.iter().map(|c| c[3]).collect();
        assert_eq!(alpha, [SHEEN_OUTSIDE, SHEEN_INSIDE].concat());
    }

    /// Durch jedes Fenster ist eine Beschriftung zu lesen, durch Brüstung und
    /// Sturz nicht. Unter dem Schnitt verdeckt auch die Brüstung nichts.
    #[test]
    fn labels_show_through_windows_only() {
        let (world, gb, cut, _) = mini();
        let occluders = world.resource::<Occluders>();
        assert_eq!(gb.windows.len(), 119);
        for w in &gb.windows {
            let pane = w.pane();
            let (min, max) = (pane.min(), pane.max());
            let mid = Vec3::new(min.x + max.x, 0.0, min.z + max.z) / 2.0;
            let across = match w.edge.axis {
                city_graybox::WallAxis::AlongX => Vec3::Z,
                city_graybox::WallAxis::AlongZ => Vec3::X,
            } * 0.3;
            let blocked = |y: f32, cut: &ViewCut| {
                let at = mid + Vec3::Y * y;
                occluders.blocks(cut, at - across, at + across)
            };
            for y in [min.y + 0.01, max.y - 0.01] {
                assert!(!blocked(y, &cut), "{w:?}");
            }
            for y in [min.y - 0.01, max.y + 0.01] {
                assert!(blocked(y, &cut), "{w:?}");
                let below = ViewCut {
                    floor: Some(w.floor - 1),
                    ..cut.clone()
                };
                assert!(!blocked(y, &below), "{w:?}");
            }
        }
    }

    /// Jede Wand um eine Treppe wird gezeichnet wie eine Raumwand: Im Schnitt
    /// ihres Stockwerks steht sie auch ohne Decken und verdeckt Beschriftungen,
    /// ein Stockwerk tiefer nicht mehr.
    #[test]
    fn stair_walls_follow_the_cut_and_hide_labels() {
        let (world, gb, cut, _) = mini();
        let occluders = world.resource::<Occluders>();
        let walls = gb.boxes.iter().filter(|b| b.kind == BoxKind::StairWall);
        let mut count = 0;
        for w in walls {
            count += 1;
            // Eine Strecke ganz in der Wand, sie trifft keine andere Box.
            let (min, max) = (w.min(), w.max());
            let mid = Vec3::new(min.x + max.x, min.y + max.y, min.z + max.z) / 2.0;
            let (a, b) = (mid - Vec3::Y * 0.1, mid + Vec3::Y * 0.1);
            for (floor, stands) in [
                (None, true),
                (Some(w.floor), true),
                (Some(w.floor - 1), false),
            ] {
                let cut = ViewCut {
                    floor,
                    ..cut.clone()
                };
                assert_eq!(occluders.blocks(&cut, a, b), stands, "{floor:?} {w:?}");
            }
            assert_eq!(look_of(w, &BTreeMap::new()), Look::Wall);
        }
        assert_eq!(count, 34);
    }

    #[test]
    fn segments_hit_boxes() {
        let (min, max) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 3.0, 0.2));
        // Quer durch eine Wand.
        assert!(segment_hits_box(
            Vec3::new(0.5, 1.0, -2.0),
            Vec3::new(0.5, 1.0, 2.0),
            min,
            max
        ));
        // Über die Wand hinweg und davor endend.
        assert!(!segment_hits_box(
            Vec3::new(0.5, 4.0, -2.0),
            Vec3::new(0.5, 3.5, 2.0),
            min,
            max
        ));
        assert!(!segment_hits_box(
            Vec3::new(0.5, 1.0, -2.0),
            Vec3::new(0.5, 1.0, -0.1),
            min,
            max
        ));
        // Parallel zur Wand daneben.
        assert!(!segment_hits_box(
            Vec3::new(2.0, 1.0, -2.0),
            Vec3::new(2.0, 1.0, 2.0),
            min,
            max
        ));
    }

    #[test]
    fn cuboid_faces_point_outwards() {
        let mesh = cuboids_mesh(&[[[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]]]);
        let center = Vec3::new(0.5, 1.0, 1.5);
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("Positionen fehlen");
        };
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(nor)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("Normalen fehlen");
        };
        let Some(Indices::U32(idx)) = mesh.indices() else {
            panic!("Indizes fehlen");
        };
        assert_eq!(idx.len(), 36);
        for tri in idx.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| Vec3::from(pos[tri[i] as usize]));
            let n = (b - a).cross(c - a).normalize();
            // Umlaufsinn passt zur Normalen …
            assert!(n.dot(Vec3::from(nor[tri[0] as usize])) > 0.99, "{tri:?}");
            // … und die Normale zeigt von der Boxmitte weg.
            let face_center = (a + b + c) / 3.0;
            assert!((face_center - center).dot(n) > 0.0, "{tri:?}");
        }
    }
}
