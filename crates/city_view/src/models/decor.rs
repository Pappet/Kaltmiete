//! Kulisse im Bild (Notiz 0075): Props ohne Funktion aus `Furnishing::decor`.
//!
//! Derselbe Weg wie bei den Möbeln ([`super`]): beim Start gelesen, je (Gebäude, Stockwerk,
//! Oberfläche) zusammengeführt, im Licht des Raums, Schatten aus groben Formen. Schnitt und
//! Taste `M` wirken über [`FurnitureItem`]. Anders als Möbel ist jeder Raum für sich, draußen
//! jedes Feld von [`CELL_MM`]: So lässt [`crate::sight`] weg, was hinter Wänden liegt.
//!
//! Was an einer Lampe leuchtet ([`LAMPS`]), leuchtet so stark wie das Licht ihres Raums
//! (Notiz 0085).
//!
//! Ohne GLB oder mit `--kaesten` fehlt ein Prop. Nur was im Weg ist, bleibt ein Kasten, sonst
//! stieße man an Unsichtbares.

use city_graybox::DecorPlacement;

use super::*;
use crate::sight::{InRoom, Node};

/// Props, die mit dem Raumlicht an- und ausgehen, draußen mit der Dunkelheit. Alles andere
/// Leuchtende (Anzeigen, Lämpchen, Glut) leuchtet immer.
const LAMPS: [&str; 12] = [
    "bare_bulb_pendant",
    "bulkhead_lamp",
    "ceiling_lamp",
    "cellar_lamp",
    "floor_lamp",
    "fluorescent_tube_ceiling",
    // Mit Lampe über dem Spiegel und unter dem Schrank.
    "mirror_cabinet",
    "pub_pendant_lamp",
    "street_lamp",
    "table_lamp",
    "upper_cabinet",
    "wall_lamp_stairwell",
];

/// Kante der Felder, in die die Kulisse draußen zerfällt.
const CELL_MM: i32 = 8_000;

/// Farbe der Kästen.
const BOX_COLOR: Color = Color::srgb(0.62, 0.56, 0.48);

/// Modelle der Props, die im Content stehen.
#[derive(Clone, Debug, Default)]
pub(super) struct DecorModels {
    by_prop: BTreeMap<String, Arc<Model>>,
    /// Verschiedene Props in der Kulisse; `None` ohne Leseversuch.
    wanted: Option<u32>,
    /// Was an Lampen leuchtet, je Oberfläche einmal. Die Stelle hier ist ihre Nummer in der
    /// [`LightMap`].
    lamps: Vec<Surface>,
}

/// Was von der Kulisse zu sehen ist, für `--messen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecorCount {
    /// Gelesene Props.
    pub loaded: u32,
    /// Props, die der Content aufstellt.
    pub wanted: u32,
    /// Aufgestellte Stücke mit Modell und ihre Dreiecke, ohne die Schatten.
    pub pieces: u32,
    pub triangles: u32,
}

impl DecorModels {
    /// Liest die Props aller Viertel; `file` wie bei [`ModelSet::read`]. Dazu, was der Start
    /// meldet.
    pub(super) fn read(
        registry: &Registry,
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> (Self, Vec<String>) {
        let decor = &registry.decor;
        let used: BTreeSet<&str> = decor.districts.values().flat_map(|d| d.props()).collect();
        let (mut out, mut notes, mut missing) = (Self::default(), Vec::new(), Vec::new());
        for prop in used.iter().filter_map(|&id| decor.props.get(id)) {
            let read = || file(&prop.model)?.map(|b| Model::read(&b)).transpose();
            match read() {
                Ok(Some(model)) => {
                    if let Some(misfit) = misfit(&model, prop) {
                        notes.push(format!("Kulisse {}: {misfit}", prop.id));
                    }
                    out.by_prop.insert(prop.id.clone(), Arc::new(model));
                }
                Ok(None) => missing.push(prop.id.as_str()),
                Err(e) => notes.push(format!("Kulisse {}: {e}", prop.model)),
            }
        }
        if !missing.is_empty() {
            notes.push(format!(
                "Kulisse ohne GLB, sie fehlt im Bild: {}. ./scripts/build-assets.sh baut sie.",
                missing.join(", ")
            ));
        }
        out.wanted = Some(used.len() as u32);
        let lamps = LAMPS.iter().filter_map(|&id| out.by_prop.get(id));
        let glowing = lamps.flat_map(|m| &m.parts).map(|p| p.surface);
        let glowing = glowing.filter(Surface::glows).map(|s| (s.key(), s));
        out.lamps = BTreeMap::from_iter(glowing).into_values().collect();
        (out, notes)
    }

    fn of(&self, d: &DecorPlacement) -> Option<&Model> {
        self.by_prop.get(&d.prop).map(Arc::as_ref)
    }

    pub(super) fn lamps(&self) -> &[Surface] {
        &self.lamps
    }

    /// Nummer der Oberfläche, wenn sie an dieser Lampe leuchtet.
    fn lamp(&self, d: &DecorPlacement, surface: &Surface) -> Option<usize> {
        if !LAMPS.contains(&d.prop.as_str()) {
            return None;
        }
        self.lamps.iter().position(|s| s == surface)
    }
}

impl ModelSet {
    /// Kulisse mit Modell; `None` mit `--kaesten`.
    pub fn decor_count(&self, furn: &Furnishing) -> Option<DecorCount> {
        let models: Vec<&Model> = furn.decor.iter().filter_map(|d| self.decor.of(d)).collect();
        Some(DecorCount {
            loaded: self.decor.by_prop.len() as u32,
            wanted: self.decor.wanted?,
            pieces: models.len() as u32,
            triangles: models.iter().map(|m| m.triangles()).sum(),
        })
    }
}

/// Passt das Modell nicht zu den Maßen im Katalog, rechnet der Validator mit falschen.
fn misfit(model: &Model, prop: &city_content::Prop) -> Option<String> {
    let [min, max] = model.hull();
    let [low, high] = [prop.min_mm, prop.max_mm].map(|c| Vec3::from(c.map(mm_to_meters)));
    let off = (min - low).abs().max((max - high).abs());
    (off.max_element() > FIT_TOLERANCE)
        .then(|| "passt nicht zum Katalog, scripts/measure-props.py misst neu".into())
}

/// Dreht wie [`turn`], aber um jedes ganze Grad.
fn turn_any(rot: u16, v: Vec3) -> Vec3 {
    match rot {
        0 | 90 | 180 | 270 => turn(rot, v),
        _ => Quat::from_rotation_y(f32::from(rot).to_radians()) * v,
    }
}

/// Hüllquader (kleinste und größte Ecke).
fn hull(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points.fold((Vec3::MAX, Vec3::MIN), |(min, max), p| {
        (min.min(p), max.max(p))
    })
}

fn origin(d: &DecorPlacement) -> Vec3 {
    d.origin_mm.map(mm_to_meters).into()
}

type Level<'a> = (Option<&'a str>, i8);

fn level(d: &DecorPlacement) -> Level<'_> {
    (d.building.as_deref(), d.floor)
}

/// Raum eines Stücks; draußen `None` und sein Feld.
type Spot = (Node, [i32; 2]);

fn spot(d: &DecorPlacement) -> Spot {
    match d.building {
        Some(_) => (Some(d.place), [0; 2]),
        None => {
            let [x, _, z] = d.origin_mm.map(|mm| mm.div_euclid(CELL_MM));
            (None, [x, z])
        }
    }
}

/// Woraus ein Mesh entsteht: Stockwerk, Raum, Oberfläche, Name des Materials und, wenn es an
/// Lampen leuchtet, deren Nummer.
type Batch<'a> = (Level<'a>, Spot, SurfaceKey, Arc<str>, Option<usize>);

/// Alle Stücke mit Modell, je [`Batch`].
fn merge<'a>(
    furn: &'a Furnishing,
    models: &DecorModels,
    light: &LightMap,
) -> BTreeMap<Batch<'a>, (Surface, Shape)> {
    let mut out: BTreeMap<_, (Surface, Shape)> = BTreeMap::new();
    for (i, d) in furn.decor.iter().enumerate() {
        for part in models.of(d).iter().flat_map(|m| &m.parts) {
            let lamp = models.lamp(d, &part.surface);
            let (_, shape) = out
                .entry((
                    level(d),
                    spot(d),
                    part.surface.key(),
                    part.name.clone(),
                    lamp,
                ))
                .or_insert_with(|| (part.surface, Shape::default()));
            let at = (|v| turn_any(d.rot, v), origin(d));
            shape.push(part, at, |_, facing| match lamp {
                Some(lamp) => light.lamp_uv(lamp, Some(d.place), facing),
                None => light.uv(Some(d.place), facing),
            });
            shape.own(owner(DECOR_ROW, i + 1));
        }
    }
    out
}

/// Schattenformen aller Stücke mit Modell, je Stockwerk und Raum.
fn merge_shadows<'a>(
    furn: &'a Furnishing,
    models: &DecorModels,
) -> BTreeMap<(Level<'a>, Spot), Shadow> {
    let mut out: BTreeMap<_, Shadow> = BTreeMap::new();
    for d in &furn.decor {
        let Some(model) = models.of(d).filter(|m| !m.shadow.triangles.is_empty()) else {
            continue;
        };
        let all = out.entry((level(d), spot(d))).or_default();
        let (base, origin) = (all.positions.len() as u32, origin(d));
        let points = model.shadow.positions.iter();
        all.positions
            .extend(points.map(|&v| origin + turn_any(d.rot, v)));
        let triangles = model.shadow.triangles.iter();
        all.triangles.extend(triangles.map(|t| t.map(|i| base + i)));
    }
    out
}

/// Kästen für das, was im Weg ist und kein Modell hat, je (Gebäude, Stockwerk).
fn boxes<'a>(
    furn: &'a Furnishing,
    models: &DecorModels,
) -> BTreeMap<Level<'a>, Vec<(crate::graybox::Cuboid, Option<city_core::PlaceId>)>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    let bare = furn.decor.iter().filter(|d| models.of(d).is_none());
    for d in bare.filter(|d| d.blocks) {
        let cuboid = [
            [d.way.x0, d.min_mm[1], d.way.y0],
            [d.way.x1, d.max_mm[1], d.way.y1],
        ]
        .map(|c| c.map(mm_to_meters));
        out.entry(level(d))
            .or_default()
            .push((cuboid, Some(d.place)));
    }
    out
}

/// Legt die Meshes der Kulisse an.
pub(super) fn spawn(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    paints: &mut Paints,
    (furn, models): (&Furnishing, &ModelSet),
    light: &LightMap,
    (view, cut): (&FurnitureView, &ViewCut),
) {
    let models = &models.decor;
    let mut put = |what: &str, (building, floor): Level, mesh: Mesh, material| {
        let item = FurnitureItem {
            building: building.map(str::to_owned),
            floor,
            marker: false,
        };
        commands
            .spawn((
                Name::new(format!("{what} {} {floor}", building.unwrap_or("aussen"))),
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
                view.visibility(cut, &item),
                item,
            ))
            .id()
    };
    let (mut drawn, mut casters, mut plain) = (Vec::new(), Vec::new(), Vec::new());
    let (mut triangles, mut shadow_triangles) = (0, 0);
    let mut lamps: BTreeMap<usize, Handle<StandardMaterial>> = BTreeMap::new();
    for ((level, (node, _), _, name, lamp), (surface, shape)) in merge(furn, models, light) {
        triangles += shape.indices.len() / 3;
        let points = shape.positions.iter().map(|&p| Vec3::from(p));
        let room = InRoom::new(node, hull(points), false);
        let material = match lamp {
            Some(lamp) => {
                let new = || materials.add(light.lamp_material(lamp));
                lamps.entry(lamp).or_insert_with(new).clone()
            }
            None => paints.of(&surface, materials, light),
        };
        let mesh = put("kulisse", level, shape.mesh(), material);
        drawn.push((mesh, name, room));
    }
    let shadows = merge_shadows(furn, models);
    if !shadows.is_empty() {
        let material = materials.add(shadow_material());
        for ((level, (node, _)), shadow) in shadows {
            shadow_triangles += shadow.triangles.len();
            let room = InRoom::new(node, hull(shadow.positions.iter().copied()), true);
            let mesh = put("kulisse schatten", level, shadow.mesh(), material.clone());
            casters.push((mesh, room));
        }
    }
    let boxes = boxes(furn, models);
    if !boxes.is_empty() {
        let material = materials.add(light.lit(StandardMaterial {
            base_color: BOX_COLOR,
            perceptual_roughness: 0.8,
            reflectance: 0.2,
            ..default()
        }));
        for (level, boxes) in boxes {
            let mesh = light.cuboids_mesh(boxes);
            let mesh = put("kulisse kasten", level, mesh, material.clone());
            plain.push(mesh);
        }
    }
    let count = drawn.len();
    for (mesh, name, room) in drawn {
        let look = (Shared(name.to_string()), NotShadowCaster, room);
        commands.entity(mesh).insert(look);
    }
    for mesh in plain {
        commands.entity(mesh).insert(Shared::default());
    }
    for (mesh, room) in casters {
        let layer = RenderLayers::layer(SHADOW_LAYER);
        commands.entity(mesh).insert((layer, room));
    }
    if !furn.decor.is_empty() {
        info!(
            "Kulisse: {} Stücke, {count} Meshes, {triangles} Dreiecke, {shadow_triangles} für \
             die Schatten",
            furn.decor.len()
        );
    }
    for f in &furn.decor_findings {
        warn!("Kulisse-Befund: {} › {}: {}", f.file, f.key, f.problem);
    }
}

#[cfg(test)]
mod tests;
