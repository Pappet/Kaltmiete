//! [`SceneLayout`]: einmal je Viertel vorberechnet aus `city_graybox` und
//! [`DistrictLayout`].
//!
//! Treppen sperren ihre Grundfläche für Standpunkte
//! ([`ScenePlace::blocked`]): im unteren Ort stehen dort die Stufen, im
//! oberen ist dort das Loch im Boden.

use city_content::{DistrictDef, DistrictLayout, Registry};
use city_core::{AgentId, PlaceId, Vec3};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::walls::WALL_THICKNESS_MM;
use city_graybox::{Finding, Furnishing, Placement, PlanRect};
use city_nav::geometry::{NavGeometry, NavSlotPose, STANDPOINT_CLEARANCE_MM};
use city_nav::motion::{
    Leg, PlaceArea, PlaceBox, PlaceRect, PortalOption, cheapest_portal, leg_between, place_at,
    standpoint,
};
use city_nav::{EdgeKind, TileId};
use city_sim::body::mm_to_world;
use std::collections::{BTreeMap, BTreeSet};

use crate::beside::beside;

/// Ein Ort mit Rechteck (Raum oder Außenzone).
#[derive(Clone, Debug, PartialEq)]
pub struct ScenePlace {
    pub place: PlaceId,
    /// Schlüssel aus dem Content (`a_flat_5_bath`).
    pub key: String,
    /// Gebäude; `None` bei Außenzonen.
    pub building: Option<String>,
    pub floor: i8,
    pub rect: PlaceRect,
    /// Grundflächen der Treppen, die diesen Ort berühren (Stufen oder Loch
    /// im Boden), sortiert und ohne Doppelte; kein Standpunkt liegt darauf.
    pub blocked: Vec<PlaceRect>,
    /// Deutscher Name für die Beschriftung („Bad“, „Backstube“).
    pub name: String,
}

impl ScenePlace {
    /// Ort für `city_nav::motion` (Standpunkt, Kantenweg).
    pub fn area(&self) -> PlaceArea<'_> {
        PlaceArea {
            place: self.place,
            rect: &self.rect,
            blocked: &self.blocked,
        }
    }
}

/// Das Portal, über das eine Kante zwischen zwei Orten mit Rechteck gelaufen
/// wird ([`cheapest_portal`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenePortal {
    /// Index in `DistrictDef::portals`.
    pub index: usize,
    pub kind: EdgeKind,
    /// Position im Grundriss in Metern.
    pub position: Option<(f32, f32)>,
    /// Kosten nach `city_nav::motion::portal_cost_ticks`.
    pub cost_ticks: u64,
}

/// Kante des Ortsgraphen: Art und Kosten der günstigsten Kante
/// (`min(e.cost_ticks)` über `graph().neighbors(from)` mit `e.to == to`),
/// derselbe Wert wie `PlaceIndex::leg_ticks` in der Ausführung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneEdge {
    pub kind: EdgeKind,
    pub cost_ticks: u64,
}

/// Haltung einer Kapsel (Peter, 2026-12-22, Notiz 0037: nur Ansicht).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Posture {
    /// Aufrecht; auch kniend (dafür gibt es keine eigene Darstellung).
    #[default]
    Standing,
    /// Sitzend.
    Sitting,
    /// Liegend, `surface` Meter über dem Fußpunkt. Der Körper liegt längs
    /// der Blickrichtung, der Kopf hinten (wie im Bett, dessen Kopfteil auf
    /// der Rückseite steht).
    Lying { surface: f32 },
}

/// Vorberechnete Geometrie eines Viertels für die Darstellung.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLayout {
    pub district: String,
    places: BTreeMap<PlaceId, ScenePlace>,
    /// Grundrisse derselben Orte in mm für [`Self::place_at_mm`].
    boxes: Vec<PlaceBox>,
    /// Abstrakte Orte (Außenwelt) mit ihrem Namen aus dem Content.
    abstract_places: BTreeMap<PlaceId, String>,
    /// Gewähltes Portal je gerichtetem Ortspaar (beide Richtungen).
    portals: BTreeMap<(PlaceId, PlaceId), ScenePortal>,
    /// Günstigste Kante je gerichtetem Ortspaar.
    edges: BTreeMap<(PlaceId, PlaceId), SceneEdge>,
    /// Befunde aus `city_graybox` (`spaces`, `walls::openings`,
    /// `stairs::stairs`), sortiert; leer für `mini`.
    pub findings: Vec<Finding>,
    /// Ort je Kachel und Haltung je Slot der Nav-Geometrie; leer ohne
    /// [`Self::with_nav`].
    tiles: BTreeMap<TileId, PlaceId>,
    postures: Vec<Posture>,
    /// Grundflächen von Möbeln und Kulisse im Weg je Ort, um den Radius eines Bewohners
    /// vergrößert, und dieser Radius (mm), ebenso.
    solid: BTreeMap<PlaceId, Vec<PlanRect>>,
    radius_mm: i32,
    /// Mitte der Tür auf der Wandlinie je gerichtetem Ortspaar, ebenso.
    doors: BTreeMap<(PlaceId, PlaceId), Vec3>,
}

fn to_mm(v: f32) -> i32 {
    (v * 1_000.0).round() as i32
}

fn place_rect(rect: &PlanRect, floor: i8) -> PlaceRect {
    PlaceRect::new(
        mm_to_meters(rect.x0),
        mm_to_meters(rect.y0),
        mm_to_meters(rect.x1),
        mm_to_meters(rect.y1),
        floor,
    )
}

impl SceneLayout {
    /// Baut die Szene eines Viertels: Rechtecke aus `city_graybox::spaces`,
    /// Portalpunkte je Ortspaar aus `DistrictDef::portals`, Kanten aus dem
    /// Ortsgraphen.
    pub fn new(def: &DistrictDef, layout: &DistrictLayout) -> Self {
        let (spaces, mut findings) = city_graybox::spaces(def, layout);
        let (openings, opening_findings) = city_graybox::walls::openings(def, &spaces);
        let (stairs, stair_findings) = city_graybox::stairs::stairs(def, &spaces, &openings);
        findings.extend(opening_findings);
        findings.extend(stair_findings);
        findings.sort();
        findings.dedup();
        let mut footprints: BTreeMap<PlaceId, BTreeSet<PlanRect>> = BTreeMap::new();
        for st in &stairs {
            for place in [st.lower, st.upper] {
                footprints.entry(place).or_default().insert(st.footprint);
            }
        }
        let mut places = BTreeMap::new();
        let mut boxes = Vec::new();
        for s in spaces {
            boxes.push(PlaceBox {
                place: s.place,
                floor_mm: floor_elevation_mm(s.floor),
                rect_mm: [s.rect.x0, s.rect.y0, s.rect.x1, s.rect.y1],
            });
            let kind = layout.place_meta(s.place).map_or("", |m| m.kind.as_str());
            let blocked = footprints
                .remove(&s.place)
                .unwrap_or_default()
                .iter()
                .map(|r| place_rect(r, s.floor))
                .collect();
            places.insert(
                s.place,
                ScenePlace {
                    place: s.place,
                    name: place_name(&s.key, kind).to_owned(),
                    rect: place_rect(&s.rect, s.floor),
                    blocked,
                    key: s.key,
                    building: s.building,
                    floor: s.floor,
                },
            );
        }
        let abstract_places = def
            .outside_world
            .iter()
            .filter_map(|p| Some((layout.place_id(&p.id)?, p.name.clone())))
            .collect();

        // Kandidaten je ungeordnetem Paar in Portal-Reihenfolge.
        let mut candidates: BTreeMap<(PlaceId, PlaceId), Vec<PortalOption>> = BTreeMap::new();
        for (index, portal) in def.portals.iter().enumerate() {
            let (Some(a), Some(b)) = (layout.place_id(&portal.a), layout.place_id(&portal.b))
            else {
                continue;
            };
            if !places.contains_key(&a) || !places.contains_key(&b) {
                continue;
            }
            candidates
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push(PortalOption {
                    index,
                    kind: portal.kind.edge_kind(),
                    position: portal.position,
                });
        }
        let mut portals = BTreeMap::new();
        for ((a, b), options) in candidates {
            let (ra, rb) = (&places[&a].rect, &places[&b].rect);
            if let Some((o, cost_ticks)) = cheapest_portal(ra, rb, options) {
                let portal = ScenePortal {
                    index: o.index,
                    kind: o.kind,
                    position: o.position,
                    cost_ticks,
                };
                portals.insert((a, b), portal);
                portals.insert((b, a), portal);
            }
        }

        let graph = layout.graph();
        let mut edges: BTreeMap<(PlaceId, PlaceId), SceneEdge> = BTreeMap::new();
        for from in graph.nodes() {
            for e in graph.neighbors(from) {
                let edge = SceneEdge {
                    kind: e.kind,
                    cost_ticks: e.cost_ticks,
                };
                edges
                    .entry((from, e.to))
                    .and_modify(|old| {
                        if edge.cost_ticks < old.cost_ticks {
                            *old = edge;
                        }
                    })
                    .or_insert(edge);
            }
        }

        Self {
            district: def.id.clone(),
            places,
            boxes,
            abstract_places,
            portals,
            edges,
            findings,
            tiles: BTreeMap::new(),
            postures: Vec::new(),
            solid: BTreeMap::new(),
            radius_mm: 0,
            doors: BTreeMap::new(),
        }
    }

    /// Ergänzt, was Körper in LOD 0 brauchen, und was im Weg steht: In LOD 2 stellt sich danach
    /// niemand mehr in Möbel und Kulisse ([`Self::standpoint`]). `geometry` muss dieselbe sein,
    /// die die Simulation über `SimWorld::set_nav` bekommt: Ein Körper nennt
    /// seinen Slot nur als Index.
    ///
    /// Die Liegehöhe ist die Oberkante der Grundfläche, auf der der Slot
    /// liegt. Möbel sind Hüllquader (Bett samt Kopfteil); darunter verschwände
    /// die Kapsel im Quader. Zeigt die Ansicht ein Modell, kennt sie die Fläche
    /// genauer ([`Self::with_nav_on`]).
    pub fn with_nav(self, geometry: &NavGeometry, furnishing: &Furnishing) -> Self {
        self.with_nav_on(geometry, furnishing, |_, _| None)
    }

    /// Wie [`Self::with_nav`]. `surface` nennt die Liegefläche eines Objekts an
    /// einem Slot-Punkt (mm, Welt) in Metern über dem Boden; bei `None` gilt die
    /// Oberkante der Grundfläche.
    pub fn with_nav_on(
        mut self,
        geometry: &NavGeometry,
        furnishing: &Furnishing,
        surface: impl Fn(&Placement, [i32; 3]) -> Option<f32>,
    ) -> Self {
        let surface = |key: &str, at: [i32; 3]| {
            let object = furnishing.placements.iter().find(|p| p.object == key);
            object.map_or(0.0, |p| {
                surface(p, at).unwrap_or_else(|| mm_to_meters(p.height_mm))
            })
        };
        self.radius_mm = to_mm(geometry.agent.radius);
        let furniture = furnishing.placements.iter();
        let furniture = furniture.filter_map(|p| Some((p.place, p.footprint?)));
        let decor = furnishing.decor.iter().filter(|d| d.blocks);
        for (place, rect) in furniture.chain(decor.map(|d| (d.place, d.way))) {
            let solid = self.solid.entry(place).or_default();
            solid.push(rect.grow(self.radius_mm));
        }
        self.tiles = geometry.places.iter().map(|p| (p.tile, p.place)).collect();
        let door = |&((from, to), _): &((PlaceId, PlaceId), usize)| {
            let portal = geometry.portal_between(from, to)?;
            let at = portal.points.first()?.point_mm;
            matches!(portal.kind, EdgeKind::Door | EdgeKind::Passage)
                .then(|| ((from, to), mm_to_world(at)))
        };
        self.doors = geometry.pair_portal.iter().filter_map(door).collect();
        self.postures = geometry
            .slots
            .iter()
            .map(|s| match s.pose {
                NavSlotPose::Stand | NavSlotPose::Kneel => Posture::Standing,
                NavSlotPose::Sit => Posture::Sitting,
                NavSlotPose::Lie => Posture::Lying {
                    surface: surface(&s.object_key, s.point_mm),
                },
            })
            .collect();
        self
    }

    /// Ort einer Kachel; `None` ohne [`Self::with_nav`].
    pub fn place_of_tile(&self, tile: TileId) -> Option<PlaceId> {
        self.tiles.get(&tile).copied()
    }

    /// Haltung am Slot mit diesem Index der Nav-Geometrie; aufrecht ohne
    /// [`Self::with_nav`].
    pub fn posture(&self, slot: u32) -> Posture {
        self.postures
            .get(slot as usize)
            .copied()
            .unwrap_or_default()
    }

    /// Wie [`Self::new`] für ein geladenes Viertel.
    pub fn from_registry(registry: &Registry, district: &str) -> Option<Self> {
        Some(Self::new(
            registry.district(district)?,
            registry.district_layout(district)?,
        ))
    }

    /// Ort mit Rechteck.
    pub fn place(&self, place: PlaceId) -> Option<&ScenePlace> {
        self.places.get(&place)
    }

    /// Raum oder Außenzone an einem Weltpunkt in mm; `None` heißt auf Gelände
    /// ohne Ort oder über den Häusern. Dieselbe Regel, nach der die Simulation
    /// den Ort eines Fokus bestimmt ([`place_at`]).
    ///
    /// Auf der Türlinie gilt die Seite mit der größeren Koordinate. Treppe und
    /// Podest gehören bis 10 cm unter dem oberen Boden zum unteren Ort;
    /// [`crate::AgentVisual::floor`] wechselt erst am Boden selbst.
    pub fn place_at_mm(&self, pos_mm: [i32; 3]) -> Option<PlaceId> {
        place_at(pos_mm, self.boxes.iter().copied())
    }

    /// Gebäude an einem Weltpunkt in mm, auf jedem Stockwerk; `None` heißt
    /// draußen ([`Self::place_at_mm`]).
    pub fn building_at(&self, pos_mm: [i32; 3]) -> Option<&str> {
        let place = self.place_at_mm(pos_mm)?;
        self.places.get(&place)?.building.as_deref()
    }

    /// Alle Orte mit Rechteck, nach `PlaceId` sortiert.
    pub fn places(&self) -> impl Iterator<Item = &ScenePlace> {
        self.places.values()
    }

    /// Abstrakter Ort des Viertels (Außenwelt, ohne Rechteck)?
    pub fn is_abstract(&self, place: PlaceId) -> bool {
        self.abstract_places.contains_key(&place)
    }

    /// Gehört `place` zu diesem Viertel (mit oder ohne Rechteck)?
    pub fn contains(&self, place: PlaceId) -> bool {
        self.places.contains_key(&place) || self.is_abstract(place)
    }

    /// Name für die Beschriftung: Raumart deutsch, bei abstrakten Orten der
    /// Name aus dem Content.
    pub fn place_name(&self, place: PlaceId) -> Option<&str> {
        self.places
            .get(&place)
            .map(|p| p.name.as_str())
            .or_else(|| self.abstract_places.get(&place).map(String::as_str))
    }

    /// Gewähltes Portal der Kante `from → to` (nur zwischen Orten mit
    /// Rechteck).
    pub fn portal(&self, from: PlaceId, to: PlaceId) -> Option<&ScenePortal> {
        self.portals.get(&(from, to))
    }

    /// Mitte der Tür zwischen `from` und `to` auf der Wandlinie; `None` ohne
    /// [`Self::with_nav`] und auf anderen Kanten.
    pub fn door(&self, from: PlaceId, to: PlaceId) -> Option<Vec3> {
        self.doors.get(&(from, to)).copied()
    }

    /// Alle gewählten Portale, nach gerichtetem Ortspaar sortiert.
    pub fn portals(&self) -> impl Iterator<Item = (&(PlaceId, PlaceId), &ScenePortal)> {
        self.portals.iter()
    }

    /// Fester Standpunkt von `agent` an `place` (mit Rechteck), frei von
    /// Treppen. Mit [`Self::with_nav`] steht er auch neben Möbeln und Kulisse statt darin.
    ///
    /// Nur Bild: Die Simulation rechnet mit dem Punkt ohne Möbel (`standpoint_mm`) und zieht
    /// ihn in LOD 0 auf ihr Netz. Beides ergibt fast dieselbe Stelle.
    pub fn standpoint(&self, agent: AgentId, place: PlaceId) -> Option<Vec3> {
        let here = self.places.get(&place)?;
        let home = standpoint(agent, here.area());
        let Some(solid) = self.solid.get(&place) else {
            return Some(home);
        };
        let plan = |r: &PlaceRect| {
            let [x0, z0, x1, z1] = [r.min_x, r.min_z, r.max_x, r.max_z].map(to_mm);
            PlanRect::new(x0, z0, x1, z1)
        };
        let stairs: Vec<PlanRect> = (here.blocked.iter())
            .map(|r| plan(r).grow(STANDPOINT_CLEARANCE_MM))
            .collect();
        let room = plan(&here.rect).grow(-(WALL_THICKNESS_MM / 2 + self.radius_mm));
        let at = beside([home.x, home.z].map(to_mm), &room, solid, &stairs);
        Some(at.map_or(home, |[x, z]| {
            Vec3::new(mm_to_meters(x), home.y, mm_to_meters(z))
        }))
    }

    /// Günstigste Kante `from → to` des Ortsgraphen.
    pub fn edge(&self, from: PlaceId, to: PlaceId) -> Option<SceneEdge> {
        self.edges.get(&(from, to)).copied()
    }

    /// Alle Kanten des Ortsgraphen, nach gerichtetem Ortspaar sortiert.
    pub fn edges(&self) -> impl Iterator<Item = (&(PlaceId, PlaceId), &SceneEdge)> {
        self.edges.iter()
    }

    /// Weg von `agent` über die Kante `from → to`, wenn beide Orte ein
    /// Rechteck haben. Art aus dem Ortsgraphen; ohne gewähltes Portal geht
    /// der Weg geradeaus.
    pub fn leg(&self, agent: AgentId, from: PlaceId, to: PlaceId) -> Option<Leg> {
        let (a, b) = (self.standpoint(agent, from)?, self.standpoint(agent, to)?);
        let portal = self.portal(from, to);
        let kind = self
            .edge(from, to)
            .map(|e| e.kind)
            .or(portal.map(|p| p.kind))
            .unwrap_or(EdgeKind::Door);
        Some(leg_between(a, b, kind, portal.and_then(|p| p.position)))
    }
}

/// Deutscher Name eines Orts nach Schlüssel (Sonderfälle) oder Art
/// (`PlaceMeta::kind`); sonst der Schlüssel. Reine Darstellung, deshalb im
/// Code und nicht im Content.
pub fn place_name<'a>(key: &'a str, kind: &str) -> &'a str {
    if key == "tram_stop" {
        return "Haltestelle";
    }
    match kind {
        "bath" => "Bad",
        "washroom" => "Waschraum",
        "bedroom" => "Schlafzimmer",
        "living" => "Wohnzimmer",
        "stairwell" => "Treppenhaus",
        "cellar" => "Keller",
        "bakehouse" => "Backstube",
        "bakery" => "Bäckerei",
        "kiosk" => "Kiosk",
        "pub" => "Kneipe",
        "storage" => "Lager",
        "staff_room" => "Personalraum",
        "hall" => "Gemeindesaal",
        "food_bank" => "Tafel",
        "shelter" => "Notunterkunft",
        "estate_agency" => "Maklerbüro",
        "sidewalk" => "Gehweg",
        "street" => "Straße",
        "courtyard" => "Hof",
        _ => key,
    }
}
