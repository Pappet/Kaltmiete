//! Was die Figuren tragen: Mützen auf dem Kopf, Werkzeug in der Hand (Issue #279, Notiz 0079).
//!
//! Die Tabelle [`PROPS`] nennt je Gegenstand Modell, Stelle, Lage und wann er zu sehen ist.
//! Die Regel liest nur, was die Simulation und die Szene schon sagen ([`Who`]). Deshalb stimmt
//! sie nach dem Laden, im Zeitraffer und in Aufnahmen von selbst.
//!
//! **Die Stelle wird je Outfit gemessen** ([`Anchor`]), denn Köpfe und Hände sind verschieden
//! groß, und wie die Achsen eines Knochens liegen, sagt nur die Datei. Fehlt einer Figur der
//! Knochen, trägt sie nichts.
//!
//! **Gezeichnet** wird ein Mesh je Oberfläche als Kind des Knochens ([`carry`]), im Licht des
//! Raums wie die Figur selbst: im Verlauf der [`LightMap`] für runde Körper, je Raum ein
//! Mesh wie bei den Kapseln. Meshes und Materialien teilen sich alle Träger. Schatten wirft es
//! nicht, und ab [`Prop::reach`] ist es weg ([`by_distance`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use bevy::{
    app::AnimationSystems, camera::visibility::VisibilitySystems, light::NotShadowCaster,
    mesh::skinning::SkinnedMesh, prelude::*,
};
use city_content::DistrictLayout;
use city_core::{AgentId, PlaceId};
use city_scene::AgentVisual;
use city_sim::scheduler::AgentIndex;
use city_sim::{BlockHardness, BlockKind, DayPlans, Role, SimWorld};

use super::FigureSet;
use super::cost::{PoseSpent, PoseSystems};
use super::read::Figure;
use super::show::{self, FigurePart, FigureRoot, Figures};
use crate::agents::{self, CAPSULE_HEIGHT};
use crate::bridge::{Clockwork, Content, CurrentScene, Sim};
use crate::light::LightMap;
use crate::models::{Model, Paints};

/// Bei diesem Teil von [`Prop::reach`] ist er wieder zu sehen, wie bei den
/// Entfernungsstufen ([`super::levels`]).
const BACK: f32 = 0.9;
/// So groß wird ein Hut höchstens und mindestens gegenüber seinem Modell.
const HAT_SCALE: [f32; 2] = [0.8, 1.6];
/// In solchen Schritten sucht [`Anchor::head`] die Größe.
const HAT_STEP: f32 = 0.02;
/// Mitte des Griffs auf dem Weg vom Handgelenk zu den Knöcheln der Finger.
const PALM: f32 = 0.75;
/// Abstand des Griffs von der Mitte der Hand, als Teil dieses Wegs.
const PALM_DEPTH: f32 = 0.35;

/// Outfits mit eigenem Hut; sie bekommen keinen zweiten. Vorläufig: nach der Beschreibung der
/// Pakete, an den gebauten Figuren hat es noch niemand geprüft.
const HATTED: [&str; 3] = ["man_worker", "man_farmer", "woman_worker"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    #[cfg_attr(not(test), expect(dead_code, reason = "für die Gabel (Issue #279)"))]
    Left,
    Right,
}

/// Wo ein Gegenstand hängt. Jede Stelle hat ihr eigenes System aus rechtwinkligen Achsen, in dem
/// die Tabelle seine Lage nennt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    /// Auf dem Kopf: Ursprung in der Mitte der Öffnung, −Z nach vorn, Y nach oben. Der Hut wird
    /// so groß, dass der Kopf hineinpasst.
    Head {
        /// Breite und Tiefe der Öffnung im Modell (Meter).
        opening: [f32; 2],
        /// So tief unter dem Scheitel endet er im Modell (Meter).
        depth: f32,
    },
    /// In der Faust, beschrieben für einen Arm, der waagerecht nach vorn zeigt, der Daumen oben:
    /// −Z nach vorn, Y nach oben. Ursprung in der Mitte des Griffs.
    Hand(Side),
    /// Neben den Füßen auf dem Boden: Ursprung am Fußpunkt, −Z nach vorn, Y nach oben.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "für Werkzeugkasten und Wagen (Issue #279)")
    )]
    Ground,
}

/// Ein Gegenstand. Welches Modell wann erscheint, sagt [`PROPS`].
struct Prop {
    /// Unter `assets/`.
    model: &'static str,
    at: Anchor,
    /// Drehung des Modells im System der Stelle (Grad): erst um X, dann um Y, dann um Z.
    turn: [f32; 3],
    /// Verschiebung im System der Stelle (Meter).
    shift: Vec3,
    /// Größe gegenüber dem Modell; auf dem Kopf kommt dazu, was die Figur braucht.
    scale: f32,
    /// Weiter weg ist er nicht mehr zu sehen (Meter).
    reach: f32,
    when: fn(&Who) -> bool,
}

/// Alles, was Figuren tragen. Lage, Größe und Entfernungen sind vorläufig (Fragen an Peter in
/// Notiz 0079).
const PROPS: [Prop; 3] = [
    // Der Schirm zeigt im Modell nach +Z.
    Prop {
        model: "props/clothing/baker_hat.glb",
        at: Anchor::Head {
            opening: [0.20, 0.22],
            depth: 0.10,
        },
        turn: [0.0, 180.0, 0.0],
        shift: Vec3::ZERO,
        scale: 1.0,
        reach: 25.0,
        when: |who| who.works_as("baker"),
    },
    // Im Modell liegt er flach und das Maul zeigt nach −Z. In der Faust steht es über dem Daumen,
    // die flache Seite liegt in der Hand.
    Prop {
        model: "props/tools/wrench.glb",
        at: Anchor::Hand(Side::Right),
        turn: [90.0, 90.0, 0.0],
        shift: Vec3::new(0.0, 0.05, 0.0),
        scale: 1.0,
        reach: 15.0,
        when: |who| who.does("repair"),
    },
    // Der Koffer der Ausgezogenen (Issue #206, Notiz 0080). Der Griff liegt in der Faust, der Koffer
    // hängt in Richtung der Finger, die lange Seite in Laufrichtung. Ohne Figur zeichnet ihn
    // `crate::luggage`.
    Prop {
        model: "props/clutter/suitcase.glb",
        at: Anchor::Hand(Side::Right),
        turn: [90.0, 0.0, 90.0],
        shift: Vec3::new(0.0, 0.0, -0.63),
        scale: 1.0,
        reach: 40.0,
        when: |who| who.v.luggage,
    },
];

/// Ein Bewohner, wie ihn die Regeln der Tabelle sehen.
struct Who<'a> {
    v: &'a AgentVisual,
    sim: &'a SimWorld,
    /// Fehlt bei Ausgezogenen auf dem Weg zur Tram: Sie sind keine Agenten mehr.
    entity: Option<Entity>,
    plan: &'a DistrictLayout,
}

impl Who<'_> {
    /// Tut er gerade an Ort und Stelle etwas mit diesem Animations-Tag?
    fn does(&self, tag: &str) -> bool {
        self.v.action.as_ref().is_some_and(|a| a.tag == tag)
    }

    /// Hat er mit dieser Rolle gerade Schicht, und ist er in seinem Betrieb? Pausen dort zählen
    /// mit, der Weg zur Arbeit nicht.
    fn works_as(&self, role: &str) -> bool {
        let Some(entity) = self.entity else {
            return false;
        };
        let world = self.sim.world();
        let own = world.get::<Role>(entity);
        let Some(workplace) = own.filter(|r| r.role_id == role).and_then(|r| r.workplace) else {
            return false;
        };
        let plans = world.get::<DayPlans>(entity);
        let block = plans.and_then(|p| p.block_at(self.sim.now()));
        let on_shift =
            block.is_some_and(|b| b.kind == BlockKind::Work && b.hardness == BlockHardness::Hard);
        on_shift && same_unit(self.plan, self.v.place, workplace)
    }
}

/// Gehören beide Orte zur selben Einheit, also zum selben Laden oder derselben Wohnung?
fn same_unit(plan: &DistrictLayout, a: PlaceId, b: PlaceId) -> bool {
    let unit = |place| {
        let meta = plan.place_meta(place)?;
        Some((meta.building_id.as_ref()?, meta.unit_id.as_ref()?))
    };
    a == b || unit(a).is_some_and(|unit_a| unit(b) == Some(unit_a))
}

/// Die gelesenen Modelle, nach ihrem Pfad.
#[derive(Clone, Debug, Default)]
pub struct Gear(BTreeMap<&'static str, Model>);

impl Gear {
    /// Liest alle Modelle der Tabelle unter `assets`, dazu, was der Start dazu sagt.
    pub fn load(assets: &Path) -> (Self, Vec<String>) {
        Self::read(assets, |path| match std::fs::read(assets.join(path)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            other => other.map(Some).map_err(|e| e.to_string()),
        })
    }

    /// `file` liefert die Bytes zu einem Pfad, `None` ohne Datei.
    fn read(
        assets: &Path,
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
    ) -> (Self, Vec<String>) {
        let (mut gear, mut notes, mut missing) = (Self::default(), Vec::new(), Vec::new());
        let paths: BTreeSet<&str> = PROPS.iter().map(|p| p.model).collect();
        for path in paths {
            match file(path).and_then(|b| b.map(|b| Model::read(&b)).transpose()) {
                Ok(Some(model)) => {
                    gear.0.insert(path, model);
                }
                Ok(None) => missing.push(path),
                Err(e) => notes.push(format!("Modell {path}: {e}")),
            }
        }
        if !missing.is_empty() {
            notes.push(format!(
                "Figuren ohne {} (in {}). ./scripts/build-assets.sh baut sie.",
                missing.join(", "),
                assets.display()
            ));
        }
        (gear, notes)
    }
}

/// Wo ein Gegenstand an einer Figur hängt.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    /// Nummer des Knochens; `None` an der Wurzel der Figur.
    bone: Option<usize>,
    local: Transform,
}

/// Eine Figur in Ruhe, zum Messen. Alles gegenüber dem Punkt zwischen den Füßen, Blick nach −Z.
struct Rest<'a> {
    figure: &'a Figure,
    /// Lage jedes Knochens.
    bones: Vec<Mat4>,
}

impl<'a> Rest<'a> {
    fn new(figure: &'a Figure) -> Self {
        let skeleton = &figure.skeleton;
        let rest: Vec<Transform> = skeleton.bones.iter().map(|b| b.rest).collect();
        let carriers = show::carriers(skeleton, &rest).into_iter();
        let bones = carriers.zip(&skeleton.inverse_bind);
        let bones = bones.map(|(carrier, bind)| carrier * bind.inverse());
        Self {
            figure,
            bones: bones.collect(),
        }
    }

    fn bone(&self, name: &str) -> Option<usize> {
        let bones = &self.figure.skeleton.bones;
        bones.iter().position(|b| b.name == name)
    }

    fn joint(&self, name: &str) -> Option<Vec3> {
        Some(self.bones[self.bone(name)?].w_axis.truncate())
    }

    /// Alle Ecken der vollen Stufe, die vor allem an `bone` hängen.
    fn corners(&self, bone: usize) -> Vec<Vec3> {
        let (mesh, skeleton) = (&self.figure.stages[0], &self.figure.skeleton);
        let rest: Vec<Transform> = skeleton.bones.iter().map(|b| b.rest).collect();
        let all = show::posed(mesh, skeleton, &rest).into_iter();
        let near = all.zip(show::main_bones(mesh));
        near.filter(|(_, b)| *b == bone).map(|(p, _)| p).collect()
    }
}

impl Anchor {
    /// Höhe über dem Boden, nach der sich im Stehen das Licht richtet (Meter).
    fn height(self) -> f32 {
        match self {
            Self::Head { .. } => 1.65,
            Self::Hand(_) => 0.8,
            Self::Ground => 0.0,
        }
    }

    /// Knochen und Lage des eigenen Systems an der Figur, dazu die Größe, die sie verlangt.
    fn place(self, rest: &Rest) -> Option<(Option<usize>, Mat4, f32)> {
        match self {
            Self::Head { opening, depth } => {
                let bone = rest.bone("Head")?;
                let (at, scale) = Self::head(&rest.corners(bone), opening, depth)?;
                Some((Some(bone), Mat4::from_translation(at), scale))
            }
            Self::Hand(side) => {
                let (bone, at) = Self::hand(rest, side)?;
                Some((Some(bone), at, 1.0))
            }
            Self::Ground => Some((None, Mat4::IDENTITY, 1.0)),
        }
    }

    /// Mitte der Öffnung und Größe des kleinsten Huts, unter dem der Kopf Platz hat. Je größer
    /// er ist, desto tiefer sitzt er. Haare zählen mit.
    fn head(corners: &[Vec3], opening: [f32; 2], depth: f32) -> Option<(Vec3, f32)> {
        let top = corners.iter().map(|p| p.y).reduce(f32::max)?;
        let at = |scale: f32| {
            let brim = top - depth * scale;
            let inside = corners.iter().filter(move |p| p.y >= brim);
            let [min, max] = (inside.clone()).fold([Vec3::MAX, Vec3::MIN], |[min, max], &p| {
                [min.min(p), max.max(p)]
            });
            let middle = min.midpoint(max).with_y(brim);
            let half = Vec2::from(opening) * scale / 2.0;
            let fits = inside.into_iter().all(|&p| {
                let off = p - middle;
                (Vec2::new(off.x, off.z) / half).length_squared() <= 1.0
            });
            (middle, fits)
        };
        let [least, most] = HAT_SCALE;
        let steps = ((most - least) / HAT_STEP).round() as usize;
        let mut sizes = (0..=steps).map(|i| least + i as f32 * HAT_STEP);
        let scale = sizes.find(|&s| at(s).1).unwrap_or(most);
        Some((at(scale).0, scale))
    }

    /// Handgelenk und System der Faust. Die Achsen kommen aus den Ansätzen der Finger: Wie der
    /// Knochen selbst gedreht ist, ist dabei gleich.
    fn hand(rest: &Rest, side: Side) -> Option<(usize, Mat4)> {
        let (letter, palm) = match side {
            Side::Left => ("L", 1.0),
            Side::Right => ("R", -1.0),
        };
        let joint = |name: &str| rest.joint(&format!("{name}.{letter}"));
        let (wrist, thumb) = (joint("Wrist")?, joint("Thumb1")?);
        // Glied 1 beginnt am Handgelenk, Glied 2 am Knöchel.
        let (index, pinky) = (joint("Index2")?, joint("Pinky2")?);
        let knuckles = index.midpoint(pinky);
        let forward = (knuckles - wrist).try_normalize()?;
        let across = (index - pinky).reject_from_normalized(forward);
        let across = across.try_normalize()?;
        // Der Daumen ist oben.
        let up = across * (thumb - knuckles).dot(across).signum();
        let right = forward.cross(up);
        let length = wrist.distance(knuckles);
        let at = wrist + (knuckles - wrist) * PALM + right * (palm * PALM_DEPTH * length);
        let axes = [right, up, -forward].map(|axis| axis.extend(0.0));
        let system = Mat4::from_cols(axes[0], axes[1], axes[2], at.extend(1.0));
        Some((rest.bone(&format!("Wrist.{letter}"))?, system))
    }
}

impl Prop {
    /// Wo er an dieser Figur hängt. `None` ohne den Knochen und bei Hüten für [`HATTED`].
    fn fit(&self, outfit: &str, rest: &Rest) -> Option<Fit> {
        if matches!(self.at, Anchor::Head { .. }) && HATTED.contains(&outfit) {
            return None;
        }
        let (bone, system, size) = self.at.place(rest)?;
        let [x, y, z] = self.turn.map(f32::to_radians);
        let own = Transform::from_translation(self.shift)
            .with_rotation(Quat::from_euler(EulerRot::ZYX, z, y, x))
            .with_scale(Vec3::splat(self.scale * size));
        let above = bone.map_or(Mat4::IDENTITY, |bone| rest.bones[bone].inverse());
        let local = Transform::from_matrix(above * system * own.to_matrix());
        local.is_finite().then_some(Fit { bone, local })
    }
}

/// Meshes, Materialien und Stellen, die sich alle Träger teilen. Fehlt, wenn es kein Modell gibt.
#[derive(Resource, Debug)]
struct Rack {
    /// Je Gegenstand aus [`PROPS`] seine Oberflächen, das Mesh noch ohne Licht.
    parts: Vec<Vec<(Mesh, Handle<StandardMaterial>)>>,
    /// Dieselben im Licht eines Raums, angelegt beim ersten Mal.
    lit: BTreeMap<(usize, Option<PlaceId>), Vec<Handle<Mesh>>>,
    fits: BTreeMap<(&'static str, usize), Fit>,
}

impl Rack {
    fn lit(
        &mut self,
        prop: usize,
        (light, room): (&LightMap, Option<PlaceId>),
        meshes: &mut Assets<Mesh>,
    ) -> Vec<Handle<Mesh>> {
        let height = PROPS[prop].at.height();
        let body = [-height, CAPSULE_HEIGHT - height];
        let parts = &self.parts[prop];
        let new = || {
            let parts = parts.iter();
            let lit = parts.map(|(mesh, _)| light.body_mesh(mesh.clone(), body, room));
            lit.map(|mesh| meshes.add(mesh)).collect()
        };
        self.lit.entry((prop, room)).or_insert_with(new).clone()
    }
}

/// Teil eines getragenen Gegenstands.
#[derive(Component, Clone, Copy, Debug)]
struct Worn {
    root: Entity,
    reach: f32,
}

/// Ein getragener Gegenstand im Bild.
#[derive(Clone, Debug)]
struct Carried {
    root: Entity,
    room: Option<PlaceId>,
    parts: Vec<Entity>,
}

/// Wer gerade was trägt: Bewohner und Nummer in [`PROPS`].
#[derive(Resource, Default, Debug)]
struct Carrying(BTreeMap<(AgentId, usize), Carried>);

pub fn plugin(app: &mut App) {
    app.init_resource::<Carrying>()
        .add_systems(Startup, init.after(crate::setup))
        .add_systems(
            Update,
            carry
                .after(show::sync_figures)
                .run_if(resource_exists::<Rack>),
        )
        .add_systems(
            PostUpdate,
            by_distance
                .in_set(PoseSystems)
                .before(AnimationSystems)
                .before(VisibilitySystems::VisibilityPropagate)
                .run_if(resource_exists::<Rack>),
        );
}

fn init(
    mut commands: Commands,
    (set, light): (Res<FigureSet>, Res<LightMap>),
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if set.gear.0.is_empty() {
        return;
    }
    let mut paints = Paints::default();
    let parts = PROPS.iter().map(|prop| {
        // Das Licht kommt je Raum dazu, siehe `Rack::lit`.
        let model = set.gear.0.get(prop.model);
        let copies = model.map(|m| m.copies(0, &[Vec3::ZERO], |_| [0.0; 2]));
        let copies = copies.into_iter().flatten();
        copies
            .map(|(surface, mesh)| (mesh, paints.of(&surface, &mut materials, &light)))
            .collect()
    });
    let parts: Vec<Vec<_>> = parts.collect();
    let mut fits = BTreeMap::new();
    for (outfit, _, figure, _) in set.iter() {
        let rest = Rest::new(figure);
        for (i, prop) in PROPS.iter().enumerate() {
            let fit = prop.fit(outfit, &rest).filter(|_| !parts[i].is_empty());
            fits.extend(fit.map(|fit| ((outfit, i), fit)));
        }
    }
    commands.insert_resource(Rack {
        parts,
        lit: BTreeMap::new(),
        fits,
    });
}

/// Gibt jeder Figur, was sie nach [`PROPS`] gerade trägt, und nimmt ihr den Rest.
#[allow(clippy::too_many_arguments)]
fn carry(
    mut commands: Commands,
    (scene, sim, content): (Res<CurrentScene>, Res<Sim>, Res<Content>),
    (light, figures): (Res<LightMap>, Res<Figures>),
    (mut rack, mut carrying): (ResMut<Rack>, ResMut<Carrying>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut worn: Query<(&mut Mesh3d, &mut Transform), With<Worn>>,
    (bodies, skins): (Query<&Children>, Query<(&FigurePart, &SkinnedMesh)>),
    (above, seen): (Query<&ChildOf>, Query<(), With<Visibility>>),
    mut spent: ResMut<PoseSpent>,
) {
    let start = Instant::now();
    let Some((_, plan)) = content.plan() else {
        return;
    };
    let index = &sim.0.world().resource::<AgentIndex>().0;
    let mut old = std::mem::take(&mut carrying.0);
    for v in &scene.0.agents {
        let Some((root, outfit, lift)) = figures.standing(v.agent) else {
            continue;
        };
        let sim = &sim.0;
        let who = Who {
            v,
            sim,
            entity: index.get(&v.agent).copied(),
            plan,
        };
        for (i, prop) in PROPS.iter().enumerate() {
            let fit = rack.fits.get(&(outfit, i)).copied();
            let Some(fit) = fit.filter(|_| (prop.when)(&who)) else {
                continue;
            };
            // Die Figur steigt beim Knien etwas, was am Boden steht, nicht.
            let mut local = fit.local;
            if fit.bone.is_none() {
                local.translation.y -= lift;
            }
            let room = agents::room_of(v, &content.layout, &light);
            let key = (v.agent, i);
            // Eine neue Figur hat neue Knochen.
            let last = match old.remove(&key) {
                Some(last) if last.root == root => Some(last),
                gone => {
                    old.extend(gone.map(|gone| (key, gone)));
                    None
                }
            };
            if let Some(mut last) = last {
                let new = (last.room != room).then(|| rack.lit(i, (&light, room), &mut meshes));
                for (k, &part) in last.parts.iter().enumerate() {
                    if let Ok((mut mesh, mut at)) = worn.get_mut(part) {
                        at.set_if_neq(local);
                        if let Some(new) = &new {
                            mesh.0 = new[k].clone();
                        }
                    }
                }
                last.room = room;
                carrying.0.insert(key, last);
                continue;
            }
            let children = bodies.get(root).into_iter().flatten();
            let mut skins = children.filter_map(|&child| skins.get(child).ok());
            let Some((_, skin)) = skins.find(|(part, _)| **part == FigurePart::Body) else {
                continue;
            };
            let holder = fit.bone.map_or(root, |bone| skin.joints[bone]);
            // Knochen haben keine Sichtbarkeit. Ohne sie erbte er die der Figur nicht.
            let way = std::iter::once(holder).chain(above.iter_ancestors(holder));
            let way: Vec<Entity> = way.take_while(|&e| !seen.contains(e)).collect();
            for &bone in way.iter().rev() {
                commands.entity(bone).insert(Visibility::Inherited);
            }
            let lit = rack.lit(i, (&light, room), &mut meshes);
            let parts = lit.into_iter().zip(&rack.parts[i]);
            let parts = parts.map(|(mesh, (_, material))| {
                let part = commands.spawn((
                    Name::new(prop.model),
                    Worn {
                        root,
                        reach: prop.reach,
                    },
                    Mesh3d(mesh),
                    MeshMaterial3d(material.clone()),
                    local,
                    // Bis `by_distance` die Entfernung kennt.
                    Visibility::Hidden,
                    NotShadowCaster,
                    ChildOf(holder),
                ));
                part.id()
            });
            let parts = parts.collect();
            carrying.0.insert(key, Carried { root, room, parts });
        }
    }
    // Mit einer Figur gehen auch ihre Knochen und was daran hängt.
    for part in old.into_values().flat_map(|gone| gone.parts) {
        commands.entity(part).try_despawn();
    }
    spent.own += start.elapsed();
}

/// Verbirgt, was für seine Größe zu weit weg ist. Läuft, wenn die Kamera steht. Gemessen wird bis
/// zur Körpermitte wie bei den Entfernungsstufen; Aufnahmen kennen kein Bild davor.
fn by_distance(
    clock: Res<Clockwork>,
    cams: Query<&Transform, With<Camera3d>>,
    roots: Query<&Transform, With<FigureRoot>>,
    mut worn: Query<(&Worn, &mut Visibility)>,
    mut spent: ResMut<PoseSpent>,
) {
    let start = Instant::now();
    for (worn, mut visible) in &mut worn {
        let Ok(at) = roots.get(worn.root) else {
            continue;
        };
        let middle = at.translation + Vec3::Y * (CAPSULE_HEIGHT / 2.0);
        let distances = cams.iter().map(|cam| cam.translation.distance(middle));
        let Some(distance) = distances.min_by(f32::total_cmp) else {
            continue;
        };
        let already = clock.held || *visible != Visibility::Hidden;
        let reach = if already {
            worn.reach
        } else {
            worn.reach * BACK
        };
        visible.set_if_neq(match distance <= reach {
            true => Visibility::Inherited,
            false => Visibility::Hidden,
        });
    }
    spent.own += start.elapsed();
}

#[cfg(test)]
mod tests;
