//! Was die Figuren bei sich haben: Hüte, Werkzeug, Essen, Getränke (Issue #279, Notiz 0079).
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
//!
//! Nicht alles hängt am Knochen: Der Teller steht auf dem Tisch ([`Who::table`]), der
//! Werkzeugkasten auf freiem Boden ([`Who::free_floor`]), und ein Teller in der Hand bleibt
//! waagerecht ([`keep_level`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use bevy::{
    app::AnimationSystems, camera::visibility::VisibilitySystems, light::NotShadowCaster,
    mesh::skinning::SkinnedMesh, prelude::*,
};
use city_content::{DistrictLayout, PlaceCategory};
use city_core::hash::splitmix64;
use city_core::{AgentId, PlaceId};
use city_graybox::coords::{floor_elevation_mm, meters_to_mm, mm_to_meters};
use city_graybox::{Furnishing, PlanRect};
use city_materials::Shared;
use city_scene::AgentVisual;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    ActiveInteraction, BlockHardness, BlockKind, CurrentTask, DayPlans, Items, Role, SimWorld,
    object_id,
};

use super::FigureSet;
use super::cost::{PoseSpent, PoseSystems};
use super::read::Figure;
use super::show::{self, FigurePart, FigureRoot, Figures};
use crate::agents::{self, CAPSULE_HEIGHT};
use crate::bridge::{Clockwork, Content, CurrentScene, Sim};
use crate::furniture::Furniture;
use crate::light::LightMap;
use crate::models::{Model, ModelSet, Paints};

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

/// So weit vor den Füßen steht der Teller auf dem Tisch, und so groß ist er (Meter).
const PLATE_AHEAD: f32 = 0.45;
const PLATE_RADIUS: f32 = 0.12;
/// Höhen, in denen eine Platte zum Essen taugt (Meter).
const TABLE_HEIGHTS: std::ops::RangeInclusive<f32> = 0.6..=1.2;
/// Wo der Werkzeugkasten neben der Figur stehen darf, nach rechts und nach hinten (Meter).
const BESIDE: [[f32; 2]; 6] = [
    [0.55, 0.0],
    [-0.55, 0.0],
    [0.55, 0.45],
    [-0.55, 0.45],
    [0.30, 0.70],
    [-0.30, 0.70],
];
/// Halbe Breite und Tiefe des Werkzeugkastens mit etwas Luft (Meter).
const BOX_HALF: [f32; 2] = [0.24, 0.17];
/// Seine Höhe, und was auf dem Boden so flach ist, dass er darauf stehen kann (mm).
const BOX_HEIGHT_MM: i32 = 300;
const MAT_MM: i32 = 30;
/// Jeder wievielte draußen eine Wollmütze trägt, und was seine Wahl von anderen trennt.
const BEANIE_EVERY: u64 = 3;
const BEANIE_SALT: u64 = 0x6265_616e_6965_0000;

/// Outfits, die keinen zweiten Hut bekommen, weil sie schon etwas auf dem Kopf haben (Notiz 0079,
/// dort stehen auch die aus den Paketen, die hier noch niemand trägt).
const HATTED: [&str; 5] = [
    "man_worker",
    "man_farmer",
    "man_punk",
    "woman_worker",
    "woman_punk",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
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
    /// In der Hand, aber immer waagerecht, auch wenn der Arm hängt: Ursprung in der Mitte des
    /// Griffs, −Z nach vorn, Y nach oben.
    Level(Side),
    /// Am Fußpunkt auf dem Boden, geht mit: −Z nach vorn, Y nach oben.
    Ground,
    /// Auf freiem Boden neben den Füßen.
    Beside,
    /// Auf dem Tisch, an dem die Figur steht.
    Table,
}

impl Anchor {
    /// Was an derselben Stelle hängt, hat dieselbe Nummer.
    fn spot(self) -> u8 {
        match self {
            Self::Head { .. } => 0,
            Self::Hand(Side::Left) | Self::Level(Side::Left) => 1,
            Self::Hand(Side::Right) | Self::Level(Side::Right) => 2,
            Self::Ground | Self::Beside => 3,
            Self::Table => 4,
        }
    }
}

/// Ein Gegenstand. Welches Modell wann erscheint, sagt [`PROPS`].
struct Prop {
    /// Unter `assets/`.
    model: &'static str,
    at: Anchor,
    /// Drehung des Modells im System der Stelle (Grad): erst um X, dann um Y.
    turn: [f32; 2],
    /// Verschiebung im System der Stelle (Meter).
    shift: Vec3,
    /// Größe gegenüber dem Modell; auf dem Kopf kommt dazu, was die Figur braucht.
    scale: f32,
    /// Weiter weg ist er nicht mehr zu sehen (Meter).
    reach: f32,
    when: fn(&Who) -> bool,
}

/// Alles, was Figuren tragen. Lage, Größe und Entfernungen sind vorläufig (Fragen an Peter in
/// Notiz 0079). An jeder Stelle gilt nur der erste, der passt.
const PROPS: [Prop; 14] = [
    // Der Schirm zeigt im Modell nach +Z.
    Prop {
        model: "props/clothing/baker_hat.glb",
        at: Anchor::Head {
            opening: [0.20, 0.22],
            depth: 0.10,
        },
        turn: [0.0, 180.0],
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
        turn: [90.0, 90.0],
        shift: Vec3::new(0.0, 0.05, 0.0),
        scale: 1.0,
        reach: 15.0,
        when: |who| who.does("repair"),
    },
    Prop {
        model: "props/clothing/hard_hat.glb",
        at: Anchor::Head {
            opening: [0.195, 0.215],
            depth: 0.11,
        },
        turn: [0.0, 180.0],
        shift: Vec3::ZERO,
        scale: 1.0,
        reach: 25.0,
        when: |who| who.has_job(),
    },
    Prop {
        model: "props/clothing/beanie.glb",
        at: Anchor::Head {
            opening: [0.20, 0.22],
            depth: 0.13,
        },
        turn: [0.0, 180.0],
        shift: Vec3::ZERO,
        scale: 1.0,
        reach: 25.0,
        when: |who| who.outdoors() && who.likes_beanies(),
    },
    // Die Vorderseite mit den Schnallen zeigt zur Figur.
    Prop {
        model: "props/tools/toolbox_open.glb",
        at: Anchor::Beside,
        turn: [0.0, 0.0],
        shift: Vec3::ZERO,
        scale: 1.0,
        reach: 20.0,
        when: |who| who.does("repair"),
    },
    Prop {
        model: "props/clutter/plate_meal.glb",
        at: Anchor::Table,
        turn: [0.0, 0.0],
        shift: Vec3::ZERO,
        scale: 1.0,
        reach: 15.0,
        when: |who| who.eats_warm(),
    },
    // Ohne Tisch gehalten, die Hand am Rand.
    Prop {
        model: "props/clutter/plate_meal.glb",
        at: Anchor::Level(Side::Left),
        turn: [0.0, 0.0],
        shift: Vec3::new(0.0, 0.0, -0.11),
        scale: 1.0,
        reach: 15.0,
        when: |who| who.eats_warm() && who.table().is_none(),
    },
    // Wie der Schlüssel, die Zinken beim Daumen.
    Prop {
        model: "props/clutter/fork.glb",
        at: Anchor::Hand(Side::Right),
        turn: [90.0, 90.0],
        shift: Vec3::new(0.0, 0.05, 0.0),
        scale: 1.0,
        reach: 10.0,
        when: |who| who.eats_warm(),
    },
    // Hochkant zwischen Daumen und Fingern, zu zwei Dritteln außerhalb der Hand.
    Prop {
        model: "props/clutter/bread_slice.glb",
        at: Anchor::Hand(Side::Right),
        turn: [90.0, 90.0],
        shift: Vec3::new(0.0, 0.05, -0.03),
        scale: 1.0,
        reach: 10.0,
        when: |who| who.eats_cold(),
    },
    drink("props/clutter/water_bottle.glb", 0.11, |who| {
        who.drinks("props/clutter/water_bottle.glb")
    }),
    drink("props/clutter/soda_can.glb", 0.06, |who| {
        who.drinks("props/clutter/soda_can.glb")
    }),
    drink("props/clutter/beer_bottle.glb", 0.08, |who| {
        who.drinks("props/clutter/beer_bottle.glb")
    }),
    // Der Griff ist im Modell bei −Z, also bei der Figur, die ihn hinter sich her zieht.
    Prop {
        model: "props/clutter/collector_trolley.glb",
        at: Anchor::Ground,
        turn: [0.0, 0.0],
        shift: Vec3::new(0.30, 0.0, 0.40),
        scale: 1.0,
        reach: 20.0,
        when: |who| who.collects(),
    },
    // Der Koffer der Ausgezogenen (Issue #206, Notiz 0080): Der Griff liegt in der Faust, darunter
    // hängt er aufrecht, die lange Seite in Laufrichtung. Ohne Figur zeichnet ihn `crate::luggage`.
    Prop {
        model: "props/clutter/suitcase.glb",
        at: Anchor::Level(Side::Right),
        turn: [0.0, 90.0],
        shift: Vec3::new(0.0, -0.63, 0.0),
        scale: 1.0,
        reach: 40.0,
        when: |who| who.v.luggage,
    },
];

/// Ein Getränk, aufrecht in der rechten Faust, die es in dieser Höhe (Meter) fasst.
const fn drink(model: &'static str, grip: f32, when: fn(&Who) -> bool) -> Prop {
    Prop {
        model,
        at: Anchor::Hand(Side::Right),
        turn: [0.0, 0.0],
        shift: Vec3::new(0.0, -grip, 0.0),
        scale: 1.0,
        reach: 10.0,
        when,
    }
}

/// Ein Bewohner, wie ihn die Regeln der Tabelle sehen.
struct Who<'a> {
    v: &'a AgentVisual,
    sim: &'a SimWorld,
    /// Fehlt bei Ausgezogenen auf dem Weg zur Tram: Sie sind keine Agenten mehr.
    entity: Option<Entity>,
    content: &'a Content,
    plan: &'a DistrictLayout,
    furniture: &'a Furnishing,
    models: Option<&'a ModelSet>,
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

    fn task(&self) -> Option<&str> {
        let task = self.sim.world().get::<CurrentTask>(self.entity?);
        task.map(|t| t.task_id.as_str())
    }

    /// Hat er als Handwerker einen Auftrag, auch auf dem Weg dorthin?
    fn has_job(&self) -> bool {
        self.task() == Some("craft.job")
    }

    /// Sammelt er Pfand oder bringt es weg?
    fn collects(&self) -> bool {
        matches!(
            self.task(),
            Some("deposit.collect_round" | "deposit.return_all")
        )
    }

    fn outdoors(&self) -> bool {
        let meta = self.plan.place_meta(self.v.place);
        meta.is_some_and(|m| matches!(m.category, PlaceCategory::Outdoor(_)))
    }

    /// Etwa jeder dritte, immer dieselben. Hängt nur an der ID.
    fn likes_beanies(&self) -> bool {
        splitmix64(u64::from(self.v.agent.raw()) ^ BEANIE_SALT).is_multiple_of(BEANIE_EVERY)
    }

    /// Die laufende Tätigkeit, aber nur, solange man sie sieht.
    fn active(&self) -> Option<&ActiveInteraction> {
        self.v.action.as_ref()?;
        self.sim.world().get(self.entity?)
    }

    fn eats_cold(&self) -> bool {
        self.active()
            .is_some_and(|a| a.interaction_id == "stove.eat_cold")
    }

    fn eats_warm(&self) -> bool {
        self.does("eat_stand") && !self.eats_cold()
    }

    /// Trinkt er eine Ware, der der Content dieses Modell gibt?
    fn drinks(&self, model: &str) -> bool {
        let good = || {
            let items = self.sim.world().resource::<Items>();
            let item = items.get(self.active()?.item?)?;
            self.content
                .registry
                .goods
                .get(&item.good)?
                .model
                .as_deref()
        };
        self.does("drink") && good() == Some(model)
    }

    /// Fußpunkt und Blick wie die der Figur, am Boden.
    fn foot(&self) -> Transform {
        show::place(self.v, 0.0)
    }

    /// Platz für einen Teller auf dem Tisch, an dem er steht. `None`, wenn es kein Tisch ist,
    /// etwa der Kühlschrank.
    fn table(&self) -> Option<Transform> {
        let object = self.active()?.object()?;
        let district = &self.content.district;
        let mut near = self.furniture.placements.iter();
        let table =
            near.find(|p| p.place == self.v.place && object_id(district, &p.object) == object)?;
        let area = table.footprint?;
        let foot = self.foot();
        let point = foot.transform_point(Vec3::NEG_Z * PLATE_AHEAD);
        // Ganz auf der Platte.
        let [x0, x1, z0, z1] = [area.x0, area.x1, area.y0, area.y1].map(mm_to_meters);
        let inside = |v: f32, a: f32, b: f32| {
            let (a, b) = (a + PLATE_RADIUS, b - PLATE_RADIUS);
            (a <= b).then(|| v.clamp(a, b))
        };
        let (x, z) = (inside(point.x, x0, x1)?, inside(point.z, z0, z1)?);
        let floor = mm_to_meters(floor_elevation_mm(table.floor));
        let at = [x, floor, z].map(|m| meters_to_mm(f64::from(m)));
        let top = self.models.and_then(|m| m.surface(table, at));
        let top = top.unwrap_or_else(|| mm_to_meters(table.height_mm));
        let low = TABLE_HEIGHTS.contains(&top);
        low.then(|| foot.with_translation(Vec3::new(x, floor + top, z)))
    }

    /// Freier Boden für den Werkzeugkasten: rechts, links oder schräg hinter ihm, im selben Raum
    /// und weder in einem Möbel noch in der Kulisse. `None`, wenn es zu eng ist.
    fn free_floor(&self) -> Option<Transform> {
        let foot = self.foot();
        let mut spots = BESIDE
            .into_iter()
            .map(|[x, z]| foot.with_translation(foot.transform_point(Vec3::new(x, 0.0, z))));
        spots.find(|at| {
            let [w, d] = BOX_HALF;
            let corners = [[-w, -d], [-w, d], [w, -d], [w, d]].map(|[x, z]| {
                let corner = at.transform_point(Vec3::new(x, 0.0, z));
                corner.to_array().map(|m| meters_to_mm(f64::from(m)))
            });
            let place_at = |c: &[i32; 3]| self.content.layout.place_at_mm(*c);
            let same_room = corners.iter().all(|c| place_at(c) == Some(self.v.place));
            let ends = |k: usize| {
                let all = corners.map(|c| c[k]);
                all.iter()
                    .fold((i32::MAX, i32::MIN), |(a, b), &v| (a.min(v), b.max(v)))
            };
            let ((x0, x1), (z0, z1)) = (ends(0), ends(2));
            let hits = |f: PlanRect| f.x0 < x1 && x0 < f.x1 && f.y0 < z1 && z0 < f.y1;
            let mut near = self.furniture.placements.iter();
            let furniture = near.any(|p| p.place == self.v.place && p.footprint.is_some_and(hits));
            // Auf einer Fußmatte darf er stehen, unter einem Hängeschrank auch.
            let floor = corners[0][1];
            let mut near = self
                .furniture
                .decor
                .iter()
                .filter(|d| d.place == self.v.place);
            let decor = near.any(|d| {
                let high = d.max_mm[1] - floor > MAT_MM && d.min_mm[1] - floor < BOX_HEIGHT_MM;
                high && hits(d.way)
            });
            same_room && !furniture && !decor
        })
    }

    /// Wo der Gegenstand in der Welt steht, wenn er an keinem Knochen hängt.
    fn stand(&self, at: Anchor) -> Option<Transform> {
        match at {
            Anchor::Beside => self.free_floor(),
            Anchor::Table => self.table(),
            _ => Some(self.foot()),
        }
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
            Self::Hand(_) | Self::Level(_) => 0.8,
            Self::Table => 1.0,
            Self::Ground | Self::Beside => 0.0,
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
            Self::Hand(side) | Self::Level(side) => {
                let (bone, at) = Self::hand(rest, side)?;
                Some((Some(bone), at, 1.0))
            }
            Self::Ground | Self::Beside | Self::Table => Some((None, Mat4::IDENTITY, 1.0)),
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
    /// Lage im System der Stelle, `size` mal so groß.
    fn own(&self, size: f32) -> Transform {
        let [x, y] = self.turn.map(f32::to_radians);
        Transform::from_translation(self.shift)
            .with_rotation(Quat::from_rotation_y(y) * Quat::from_rotation_x(x))
            .with_scale(Vec3::splat(self.scale * size))
    }

    /// Wo er an dieser Figur hängt. `None` ohne den Knochen und bei Hüten für [`HATTED`].
    fn fit(&self, outfit: &str, rest: &Rest) -> Option<Fit> {
        if matches!(self.at, Anchor::Head { .. }) && HATTED.contains(&outfit) {
            return None;
        }
        let (bone, system, size) = self.at.place(rest)?;
        // Was waagerecht bleibt, dreht erst `keep_level`; hier zählt nur der Griff.
        let own = match self.at {
            Anchor::Level(_) => Transform::IDENTITY,
            _ => self.own(size),
        };
        let above = bone.map_or(Mat4::IDENTITY, |bone| rest.bones[bone].inverse());
        let local = Transform::from_matrix(above * system * own.to_matrix());
        local.is_finite().then_some(Fit { bone, local })
    }
}

/// Meshes, Materialien und Stellen, die sich alle Träger teilen. Fehlt, wenn es kein Modell gibt.
#[derive(Resource, Debug)]
struct Rack {
    /// Je Gegenstand aus [`PROPS`] seine Oberflächen, das Mesh noch ohne Licht.
    parts: Vec<Vec<(Mesh, Handle<StandardMaterial>, Shared)>>,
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
            let lit = parts.map(|(mesh, ..)| light.body_mesh(mesh.clone(), body, room));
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

/// Bleibt waagerecht ([`Anchor::Level`]).
#[derive(Component, Clone, Copy, Debug)]
struct KeptLevel {
    /// Mitte des Griffs am Knochen.
    grip: Vec3,
    own: Transform,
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
        )
        .add_systems(
            PostUpdate,
            keep_level
                .after(AnimationSystems)
                .before(TransformSystems::Propagate)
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
            .map(|(surface, name, mesh)| (mesh, paints.of(&surface, &mut materials, &light), name))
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
    (furniture, models): (Res<Furniture>, Option<Res<ModelSet>>),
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
            content: &content,
            plan,
            furniture: &furniture.0,
            models: models.as_deref(),
        };
        let mut taken = [false; 5];
        for (i, prop) in PROPS.iter().enumerate() {
            let fit = rack.fits.get(&(outfit, i)).copied();
            let Some(fit) = fit.filter(|_| (prop.when)(&who)) else {
                continue;
            };
            if taken[usize::from(prop.at.spot())] {
                continue;
            }
            let mut local = fit.local;
            if fit.bone.is_none() {
                let Some(at) = who.stand(prop.at) else {
                    continue;
                };
                // Die Figur steigt beim Knien etwas, was am Boden steht, nicht.
                let above = show::place(v, lift).to_matrix().inverse();
                local = Transform::from_matrix(above * at.to_matrix() * local.to_matrix());
            }
            taken[usize::from(prop.at.spot())] = true;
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
                        if !matches!(prop.at, Anchor::Level(_)) {
                            at.set_if_neq(local);
                        }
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
            let parts = parts.map(|(mesh, (_, material, name))| {
                let mut part = commands.spawn((
                    Name::new(prop.model),
                    Worn {
                        root,
                        reach: prop.reach,
                    },
                    Mesh3d(mesh),
                    MeshMaterial3d(material.clone()),
                    name.clone(),
                    local,
                    // Bis `by_distance` die Entfernung kennt.
                    Visibility::Hidden,
                    NotShadowCaster,
                    ChildOf(holder),
                ));
                if matches!(prop.at, Anchor::Level(_)) {
                    part.insert(KeptLevel {
                        grip: local.translation,
                        own: prop.own(1.0),
                    });
                }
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

/// Richtet auf, was waagerecht bleiben soll: Die Hand bestimmt nur, wo es ist, die Figur, wohin
/// es zeigt. Läuft, wenn die Knochen stehen.
fn keep_level(
    mut held: Query<(&Worn, &KeptLevel, &ChildOf, &mut Transform)>,
    above: Query<(&Transform, &ChildOf), Without<KeptLevel>>,
) {
    for (worn, level, hand, mut local) in &mut held {
        let (mut to_figure, mut next) = (Mat4::IDENTITY, hand.parent());
        while next != worn.root {
            let Ok((at, parent)) = above.get(next) else {
                break;
            };
            to_figure = at.to_matrix() * to_figure;
            next = parent.parent();
        }
        let grip = Mat4::from_translation(to_figure.transform_point3(level.grip));
        let want = to_figure.inverse() * grip * level.own.to_matrix();
        local.set_if_neq(Transform::from_matrix(want));
    }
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
