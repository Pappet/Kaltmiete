//! Türen: wann sie öffnen und schließen (Issue #123, Notiz 0041).
//!
//! Nur Ansicht: Türen haben keine Kollision, stehen nicht in der Navigation und
//! ändern die Simulation nicht.
//!
//! - **Auf** geht eine Tür, sobald jemand in ihr Feld kommt: 0,9 m vor und hinter
//!   der Wandlinie, so breit wie die Öffnung (`Opening::apron`). Dort steht kein
//!   Möbel. Das gilt für jeden sichtbaren Bewohner und in First-Person für den
//!   Spieler.
//! - **Zu** geht sie [`CLOSE_AFTER`] Echtsekunden, nachdem das Feld frei ist, auch
//!   in Pause und Zeitraffer.
//! - Sie schwingt vom Gehenden **weg** ([`DoorState::step`]).
//! - Zwischen zwei Frames zählt die Strecke, denn bei 120× geht ein Bewohner etwa
//!   3 m je Frame ([`Walker`]).
//! - Eine geschlossene Tür verdeckt Namensschilder und den Strahl des Fadenkreuzes
//!   wie eine Wand (`Occluders::doors`).

use std::collections::BTreeMap;

use bevy::prelude::*;
use city_content::{AccessRule, DistrictDef, DistrictLayout, PortalKind, UnitKind};
use city_core::{AgentId, PlaceId};
use city_graybox::coords::{floor_elevation_mm, mm_to_meters};
use city_graybox::{Graybox, Opening};

use crate::bridge::{BridgeSet, Clockwork, CurrentScene};
use crate::graybox::{GrayPart, Look, Occluders, segment_hits_box};
use crate::player::{Player, ViewMode};

/// So lange bleibt eine Tür offen, nachdem ihr Feld frei ist (Echtsekunden).
pub const CLOSE_AFTER: f32 = 2.0;
/// Von zu bis ganz offen (Echtsekunden).
pub const SWING_TIME: f32 = 0.25;
/// Ab diesem Anteil ist ein Blatt aus dem Weg: Bei 60° liegt es neben der Mitte
/// der Öffnung.
const CLEAR: f32 = 2.0 / 3.0;
/// Weiter kommt niemand gehend in einem Frame (Meter): Bei 120× und 30 Bildern/s
/// sind es bis zu 7,7 m. Darüber war es ein Sprung
/// (Tram, „Max“), und nur das Ziel zählt.
const MAX_STEP: f32 = 8.0;
/// Weniger offen verdeckt eine Tür, was dahinter liegt.
const HIDES_BELOW: f32 = 0.5;

/// Fuß eines Gehenden im letzten und in diesem Frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walker {
    pub from: Vec3,
    pub to: Vec3,
}

impl Walker {
    /// Weg seit dem letzten Frame; wer neu ist, steht.
    fn since(last: Option<Vec3>, to: Vec3) -> Self {
        let from = last.filter(|l| l.distance(to) <= MAX_STEP).unwrap_or(to);
        Self { from, to }
    }
}

/// Seite einer Tür: der Ort `a` oder `b` ihrer [`Opening`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorSide {
    A,
    B,
}

/// Feld vor und hinter der Tür in Metern, um ihr Stockwerk herum.
fn field(o: &Opening) -> (Vec3, Vec3) {
    let r = o.apron();
    let y = mm_to_meters(floor_elevation_mm(o.floor));
    let [x0, z0, x1, z1] = [r.x0, r.y0, r.x1, r.y1].map(mm_to_meters);
    // Im Feld liegt keine Treppe; die Höhe trennt nur die Stockwerke.
    (Vec3::new(x0, y - 1.0, z0), Vec3::new(x1, y + 1.0, z1))
}

/// Berührt der Gehende das Feld der Tür? Dann die Seite, von der er kommt.
pub fn enters(o: &Opening, w: &Walker) -> Option<DoorSide> {
    let (min, max) = field(o);
    segment_hits_box(w.from, w.to, min, max).then(|| {
        let here = o
            .from_to(city_core::Vec3::new(w.from.x, w.from.y, w.from.z))
            .0;
        if here == o.a {
            DoorSide::A
        } else {
            DoorSide::B
        }
    })
}

/// Wer eine Tür in diesem Frame offen hält.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    /// Von dieser Seite kommt er.
    pub side: DoorSide,
    /// Der Spieler, gerade ins Feld getreten: Er bestimmt die Richtung auch dann
    /// noch, wenn die Tür schon für einen anderen aufgeht.
    pub leads: bool,
}

/// Lage einer Tür.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorState {
    /// 0 = zu, 1 = ganz zur Seite `b` offen, −1 = ganz zur Seite `a`.
    swing: f32,
    /// Wohin sie geht: −1, 0 oder 1.
    target: f32,
    /// Seit wann das Feld frei ist (Echtsekunden).
    free_for: f32,
}

impl Default for DoorState {
    fn default() -> Self {
        Self {
            swing: 0.0,
            target: 0.0,
            free_for: CLOSE_AFTER,
        }
    }
}

/// Richtung vom Gehenden weg.
const fn away(side: DoorSide) -> f32 {
    match side {
        DoorSide::A => 1.0,
        DoorSide::B => -1.0,
    }
}

impl DoorState {
    /// Anteil 0 (zu) bis 1 (ganz offen).
    pub fn open(&self) -> f32 {
        self.swing.abs()
    }

    /// Ein Frame von `dt` Echtsekunden.
    ///
    /// Die Richtung wird gewählt, wenn eine geschlossene oder schließende Tür
    /// aufgeht: vom Gehenden weg. Steht das Blatt dabei auf seiner Seite noch weit
    /// offen ([`CLEAR`]), geht es dort wieder auf, denn es ist schon aus dem Weg.
    /// Sonst schwingt es durch die Öffnung auf die andere Seite. Danach bleibt die
    /// Richtung, bis die Tür wieder schließt.
    pub fn step(&mut self, entry: Option<Entry>, dt: f32) {
        if let Some(entry) = entry {
            self.free_for = 0.0;
            if self.target == 0.0 || entry.leads {
                self.target = if self.open() < CLEAR {
                    away(entry.side)
                } else {
                    self.swing.signum()
                };
            }
        } else {
            self.free_for += dt;
            if self.free_for >= CLOSE_AFTER {
                self.target = 0.0;
            }
        }
        let reach = dt / SWING_TIME;
        let left = self.target - self.swing;
        // Der Rest einer Rundung ist kein Weg.
        self.swing = if left.abs() <= reach + 1e-4 {
            self.target
        } else {
            self.swing + reach.copysign(left)
        };
    }

    /// Ohne Bewegung, für Aufnahmen: ganz offen, solange jemand im Feld ist,
    /// sonst zu.
    pub fn settle(&mut self, entry: Option<Entry>) {
        *self = Self::default();
        if let Some(entry) = entry {
            self.target = away(entry.side);
            self.swing = self.target;
            self.free_for = 0.0;
        }
    }
}

/// Eine Tür des Viertels.
#[derive(Clone, Debug)]
pub struct Door {
    pub opening: Opening,
    pub state: DoorState,
    /// Schiebetür an einem Ladeneingang.
    pub sliding: bool,
    /// Gebäude und Stockwerk, für den Schnitt.
    pub part: GrayPart,
    /// Steht in `Occluders::doors`.
    hides: bool,
}

/// Alle Türen, in der Reihenfolge der Portale.
#[derive(Resource, Clone, Debug, Default)]
pub struct Doors {
    pub all: Vec<Door>,
    /// Fuß jedes sichtbaren Bewohners im letzten Frame.
    agents: BTreeMap<AgentId, Vec3>,
    /// Fuß des Spielers im letzten Frame, nur in First-Person.
    player: Option<Vec3>,
}

impl Doors {
    pub fn new(def: &DistrictDef, layout: &DistrictLayout, gb: &Graybox) -> Self {
        let building = |place: PlaceId| layout.place_meta(place)?.building_id.clone();
        let shop = |place: PlaceId| {
            layout.place_meta(place).is_some_and(|m| {
                m.unit_kind == Some(UnitKind::Shop) && m.access == AccessRule::Public
            })
        };
        let all = gb
            .openings
            .iter()
            .filter(|o| matches!(def.portals[o.portal].kind, PortalKind::Door { .. }))
            .map(|o| {
                let (a, b) = (building(o.a), building(o.b));
                Door {
                    sliding: shop(o.a) && b.is_none() || shop(o.b) && a.is_none(),
                    part: GrayPart {
                        building: a.or(b),
                        floor: o.floor,
                        look: Look::Door,
                    },
                    opening: o.clone(),
                    state: DoorState::default(),
                    hides: false,
                }
            })
            .collect();
        Self { all, ..default() }
    }
}

/// Türen; braucht Takt, Szene und Spieler.
pub struct DoorsPlugin;

impl Plugin for DoorsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Occluders>().add_systems(
            Update,
            update
                .run_if(resource_exists::<Doors>)
                .after(BridgeSet::Scene)
                .before(crate::hud::place_labels),
        );
    }
}

/// Führt alle Türen nach.
pub fn update(
    time: Res<Time<Real>>,
    clock: Res<Clockwork>,
    mode: Res<ViewMode>,
    player: Res<Player>,
    scene: Res<CurrentScene>,
    mut doors: ResMut<Doors>,
    mut occluders: ResMut<Occluders>,
) {
    let doors = &mut *doors;
    // In Aufnahmen liegen zwischen zwei Bildern keine Wege, sondern Stunden.
    let last = |foot: Option<Vec3>| foot.filter(|_| !clock.held);
    let me = (*mode == ViewMode::FirstPerson).then_some(player.walk.foot);
    let player = me.map(|foot| Walker::since(last(doors.player), foot));
    doors.player = me;
    let feet = |v: &city_scene::AgentVisual| Vec3::new(v.position.x, v.position.y, v.position.z);
    let agents: BTreeMap<AgentId, Vec3> =
        scene.0.agents.iter().map(|v| (v.agent, feet(v))).collect();
    let walkers: Vec<Walker> = agents
        .iter()
        .map(|(id, &foot)| Walker::since(last(doors.agents.get(id).copied()), foot))
        .collect();
    doors.agents = agents;

    let dt = time.delta_secs();
    let mut changed = false;
    for door in &mut doors.all {
        let o = &door.opening;
        // Der Spieler zuerst: Kommt ihm jemand entgegen, weicht das Blatt ihm aus.
        let entry = player
            .and_then(|w| {
                let stood = Walker {
                    from: w.from,
                    to: w.from,
                };
                Some(Entry {
                    side: enters(o, &w)?,
                    leads: enters(o, &stood).is_none(),
                })
            })
            .or_else(|| {
                let side = walkers.iter().find_map(|w| enters(o, w))?;
                Some(Entry { side, leads: false })
            })
            // Eine Schiebetür kennt nur eine Richtung.
            .map(|e| match door.sliding {
                true => Entry {
                    side: DoorSide::A,
                    leads: false,
                },
                false => e,
            });
        if clock.held {
            door.state.settle(entry);
        } else {
            door.state.step(entry, dt);
        }
        let hides = door.state.open() < HIDES_BELOW;
        changed |= hides != door.hides;
        door.hides = hides;
    }
    if changed {
        occluders.doors = doors.all.iter().filter(|d| d.hides).map(closed).collect();
    }
}

/// Die geschlossene Tür als Hindernis für Blicke.
fn closed(door: &Door) -> (GrayPart, Vec3, Vec3) {
    let b = door.opening.clearance();
    let (min, max) = (b.min(), b.max());
    (
        door.part.clone(),
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, max.y, max.z),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;
    use crate::camera::Follow;
    use crate::graybox::ViewCut;
    use crate::player::tests::{frames, tap, view_app_with};
    use crate::walk_tests::registry;
    use city_core::{SimTime, TimeScale};
    use city_graybox::WallAxis;
    use city_physics::prelude::walk::WalkState;
    use city_sim::scheduler::AgentIndex;
    use city_sim::{Body, SimWorld};

    const FRAME: f32 = 1.0 / 60.0;

    fn mini() -> Doors {
        let reg = registry();
        let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
        let (gb, _) = city_graybox::furnish_registry(&reg, "mini").unwrap();
        Doors::new(def.unwrap(), layout.unwrap(), &gb)
    }

    /// Punkt auf Bodenhöhe: `depth` vor der Wandlinie (auf der Seite mit der
    /// kleineren Koordinate, wenn negativ), `along` neben der Mitte.
    fn near(o: &Opening, depth: f32, along: f32) -> Vec3 {
        let c = o.center();
        Vec3::new(c.x, c.y, c.z)
            + match o.edge.axis {
                WallAxis::AlongX => Vec3::new(along, 0.0, depth),
                WallAxis::AlongZ => Vec3::new(depth, 0.0, along),
            }
    }

    fn entry(side: DoorSide) -> Option<Entry> {
        Some(Entry { side, leads: false })
    }

    /// Lässt eine Tür `seconds` lang laufen.
    fn run(state: &mut DoorState, entry: Option<Entry>, seconds: f32) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            state.step(entry, FRAME);
        }
    }

    /// Alle 60 Türen von `mini`, davon drei Schiebetüren; je ein Gebäude.
    #[test]
    fn mini_hat_60_tueren() {
        let doors = mini();
        assert_eq!(doors.all.len(), 60);
        let keys = |d: &Door| [d.opening.a_key.clone(), d.opening.b_key.clone()];
        let sliding: Vec<_> = doors.all.iter().filter(|d| d.sliding).collect();
        assert_eq!(sliding.len(), 3, "{sliding:?}");
        for shop in ["agency_office", "bakery_shop", "kiosk_shop"] {
            assert!(sliding.iter().any(|d| keys(d).contains(&shop.to_owned())));
        }
        assert!(doors.all.iter().all(|d| d.part.building.is_some()));
    }

    /// Sie bleibt offen, solange jemand im Feld steht, und zwei Sekunden danach.
    #[test]
    fn schliesst_zwei_sekunden_nach_dem_letzten() {
        let mut state = DoorState::default();
        run(&mut state, entry(DoorSide::A), SWING_TIME);
        assert_eq!(state.open(), 1.0);
        run(&mut state, entry(DoorSide::A), 10.0);
        run(&mut state, None, 1.9);
        assert_eq!(state.open(), 1.0);
        run(&mut state, None, 0.1 + SWING_TIME + 2.0 * FRAME);
        assert_eq!(state.open(), 0.0);
        // Zwischendurch jemand: Die Zeit beginnt neu.
        run(&mut state, entry(DoorSide::A), 1.0);
        run(&mut state, None, 1.5);
        state.step(entry(DoorSide::B), FRAME);
        run(&mut state, None, 1.9);
        assert_eq!(state.open(), 1.0);
    }

    /// Sie schwingt weg von dem, der sie öffnet. Wer von der anderen Seite
    /// dazukommt, ändert nichts, nur der Spieler dreht ein Blatt um, das ihm noch
    /// entgegenkommt.
    #[test]
    fn schwingt_vom_gehenden_weg() {
        for (side, other) in [(DoorSide::A, DoorSide::B), (DoorSide::B, DoorSide::A)] {
            let mut state = DoorState::default();
            run(&mut state, entry(side), 0.1);
            assert_eq!(state.swing.signum(), away(side));
            let mut led = state;
            run(&mut state, entry(other), 1.0);
            assert_eq!(state.swing, away(side), "bleibt");
            let player = Some(Entry {
                side: other,
                leads: true,
            });
            led.step(player, FRAME);
            run(&mut led, entry(other), 1.0);
            assert_eq!(led.swing, away(other), "weicht dem Spieler");
            // Ganz offen ist das Blatt aus dem Weg und bleibt.
            state.step(player, FRAME);
            assert_eq!(state.swing, away(side));
        }
    }

    /// Wer umkehrt, während sie schließt: Ein weit offenes Blatt geht auf seiner
    /// Seite wieder auf, sonst schwingt es ohne Sprung durch die Öffnung.
    #[test]
    fn umkehren_vor_dem_schliessenden_blatt() {
        for (closing, want) in [(0.05, 1.0), (0.15, -1.0), (0.24, -1.0)] {
            let mut state = DoorState::default();
            run(&mut state, entry(DoorSide::A), 1.0);
            run(&mut state, None, CLOSE_AFTER - FRAME);
            assert_eq!(state.swing, 1.0);
            run(&mut state, None, closing);
            assert!(state.target == 0.0 && state.swing < 1.0);
            let mut last = state.swing;
            for _ in 0..40 {
                state.step(entry(DoorSide::B), FRAME);
                assert!((state.swing - last).abs() <= FRAME / SWING_TIME + 1e-5);
                last = state.swing;
            }
            assert_eq!(state.swing, want, "{closing} s nach Beginn");
        }
    }

    /// Ein Schritt von 3 m durch die Tür (120×) öffnet sie, ein Sprung von 30 m
    /// nicht. Auf einem anderen Stockwerk oder neben dem Feld geht nichts auf.
    #[test]
    fn strecke_oeffnet_sprung_nicht() {
        let doors = mini();
        for d in &doors.all {
            let o = &d.opening;
            let way = |from: Vec3, to: Vec3| enters(o, &Walker::since(Some(from), to));
            assert!(way(near(o, -1.5, 0.0), near(o, 1.5, 0.0)).is_some());
            assert_eq!(way(near(o, -15.0, 0.0), near(o, 15.0, 0.0)), None);
            let up = Vec3::Y * 3.0;
            assert_eq!(way(near(o, -1.5, 0.0) + up, near(o, 1.5, 0.0) + up), None);
            assert_eq!(way(near(o, -1.5, 0.6), near(o, 1.5, 0.6)), None);
            assert!(enters(o, &Walker::since(None, near(o, 0.85, 0.4))).is_some());
            assert_eq!(enters(o, &Walker::since(None, near(o, 0.95, 0.0))), None);
        }
    }

    /// Das Viertel wie im Spiel ab `at`, mit Türen, ohne Fenster.
    fn town(hz: f64, at: SimTime, scale: TimeScale, x1: u32) -> App {
        view_app_with(hz, true, false, |app| {
            let (content, mut sim, _) = crate::load(&Args::default(), at).unwrap();
            let mut clock = Clockwork::new(scale);
            clock.compare(x1);
            clock.set_scale(&mut sim, scale);
            app.insert_resource(content)
                .insert_resource(Sim(sim))
                .insert_resource(clock)
                .insert_resource(mini())
                .add_plugins(DoorsPlugin);
        })
    }

    use crate::bridge::Sim;

    fn doors(app: &App) -> &Doors {
        app.world().resource()
    }

    /// Eine Durchquerung: Tür, Bewohner mit Körper, Anteil offen.
    struct Crossing {
        door: usize,
        full: bool,
        open: f32,
    }

    /// Lässt die App `n` Frames laufen und meldet, wie weit jede Tür offen war,
    /// als ein Bewohner ihre Wandlinie querte.
    fn crossings(app: &mut App, n: u32, mut each: impl FnMut(&Doors)) -> Vec<Crossing> {
        let feet = |app: &App| -> BTreeMap<AgentId, Vec3> {
            let scene = &app.world().resource::<CurrentScene>().0;
            let foot = |p: city_core::Vec3| Vec3::new(p.x, p.y, p.z);
            scene
                .agents
                .iter()
                .map(|v| (v.agent, foot(v.position)))
                .collect()
        };
        let mut out = Vec::new();
        let mut last = feet(app);
        for _ in 0..n {
            app.update();
            let now = feet(app);
            let sim: &SimWorld = &app.world().resource::<Sim>().0;
            for (agent, &to) in &now {
                let Some(&from) = last.get(agent) else {
                    continue;
                };
                for (i, d) in doors(app).all.iter().enumerate() {
                    let c = near(&d.opening, 0.0, 0.0);
                    let through = near(&d.opening, 1.0, 0.0) - c;
                    let (p, q) = ((from - c).dot(through), (to - c).dot(through));
                    if p * q > 0.0 || p == q || (from.y - c.y).abs() > 0.5 {
                        continue;
                    }
                    let at = from.lerp(to, p / (p - q)) - c;
                    if at.with_y(0.0).length() < 0.5 {
                        let entity = sim.world().resource::<AgentIndex>().0[agent];
                        out.push(Crossing {
                            door: i,
                            full: sim.world().get::<Body>(entity).is_some(),
                            open: d.state.open(),
                        });
                    }
                }
            }
            last = now;
            each(doors(app));
        }
        out
    }

    /// Bewohner öffnen in LOD 0 und in LOD 2, auch bei 1:15, und zwar früh genug:
    /// Wer die Wandlinie quert, hat das Blatt schon hinter 60°.
    #[test]
    fn bewohner_oeffnen_rechtzeitig() {
        let mut count = [0, 0];
        for (at, x1) in [
            (SimTime::at(1, 4, 50), 30),
            (SimTime::at(1, 6, 58), 24),
            (SimTime::at(1, 7, 20), 30),
        ] {
            let mut app = town(60.0, at, TimeScale::X1, x1);
            app.world_mut().resource_mut::<Follow>().agent = None;
            let seen = crossings(&mut app, 60 * 90, |_| {});
            for full in [false, true] {
                let of = seen.iter().filter(|c| c.full == full);
                let least = of.clone().map(|c| c.open).fold(1.0, f32::min);
                eprintln!(
                    "ab {}, {x1} Ticks/s, Körper {full}: {} Durchgänge, mindestens {least:.2} offen",
                    city_scene::clock_text(at),
                    of.clone().count()
                );
                assert!(least >= CLEAR, "{least}");
                count[usize::from(full)] += of.count();
            }
        }
        assert!(count.iter().all(|&n| n >= 5), "LOD 2 und LOD 0: {count:?}");
    }

    /// Zeitraffer: Jede Tür, die aufgeht, geht ganz auf, bleibt es mindestens zwei
    /// Echtsekunden und wechselt dabei nicht die Seite; kein Blatt springt. Niemand
    /// geht durch eine geschlossene.
    #[test]
    fn zeitraffer_ohne_flackern() {
        for (scale, hz) in [
            (TimeScale::X5, 60.0),
            (TimeScale::X20, 60.0),
            (TimeScale::X20, 30.0),
            (TimeScale::X120, 60.0),
            (TimeScale::X120, 30.0),
        ] {
            let mut app = town(hz, SimTime::at(1, 6, 55), scale, 24);
            app.world_mut().resource_mut::<Follow>().agent = None;
            let mut last: Vec<_> = mini().all.iter().map(|d| (d.state, 0)).collect();
            let (mut cycles, mut shortest, mut frame) = (0, u32::MAX, 0);
            let seen = crossings(&mut app, (20.0 * hz) as u32, |doors| {
                frame += 1;
                for (i, d) in doors.all.iter().enumerate() {
                    let ((before, since), now) = (last[i], d.state);
                    let turned = (now.swing - before.swing).abs() * hz as f32;
                    assert!(turned <= 1.02 / SWING_TIME, "Tür {i} springt");
                    if before.target == now.target {
                        last[i].0 = now;
                        continue;
                    }
                    if before.target != 0.0 {
                        assert_eq!(now.target, 0.0, "Tür {i} wechselt die Seite");
                        assert_eq!(before.open(), 1.0, "Tür {i} war nicht ganz offen");
                        cycles += 1;
                        shortest = shortest.min(frame - since);
                    }
                    last[i] = (now, frame);
                }
            });
            let shut = seen.iter().filter(|c| c.open == 0.0).count();
            let used: std::collections::BTreeSet<_> = seen.iter().map(|c| c.door).collect();
            eprintln!(
                "{scale:?} bei {hz} Bildern/s: {} Durchgänge an {} Türen, {shut} durch \
                 geschlossene; {cycles} mal auf und zu, kürzestens {:.2} s offen",
                seen.len(),
                used.len(),
                f64::from(shortest) / hz
            );
            assert!(seen.len() > 5 && cycles > 3);
            assert!(f64::from(shortest) / hz >= f64::from(CLOSE_AFTER));
            assert_eq!(shut, 0);
        }
    }

    /// Der Spieler öffnet nur in First-Person. Die Tür bleibt bei Pause offen,
    /// solange er davor steht, und schließt auch dann, wenn er geht.
    #[test]
    fn spieler_oeffnet_nur_in_first_person() {
        let mut app = view_app_with(60.0, true, false, |app| {
            app.insert_resource(mini()).add_plugins(DoorsPlugin);
        });
        let home = |d: &Door| {
            let o = &d.opening;
            [&o.a_key, &o.b_key].map(String::as_str) == ["a_flat_2_room", "a_stairs_0"]
        };
        let i = doors(&app).all.iter().position(home).unwrap();
        let o = doors(&app).all[i].opening.clone();
        let stand = |app: &mut App, depth: f32| {
            let foot = near(&o, depth, 0.0);
            let mut p = app.world_mut().resource_mut::<Player>();
            (p.walk, p.prev) = (WalkState::at(foot), foot);
        };
        let open = |app: &App| doors(app).all[i].state.open();
        stand(&mut app, -0.7);
        frames(&mut app, 30);
        assert_eq!(open(&app), 0.0, "Beobachter");
        tap(&mut app, KeyCode::Tab);
        frames(&mut app, 20);
        assert_eq!(open(&app), 1.0);
        // Die Bruchbude liegt im Osten, das Blatt schwingt hinein.
        let state = doors(&app).all[i].state;
        assert_eq!(state.swing, away(DoorSide::B), "von a_stairs_0 her");
        tap(&mut app, KeyCode::Space);
        frames(&mut app, 300);
        assert_eq!(open(&app), 1.0, "Pause, er steht davor");
        stand(&mut app, -1.5);
        frames(&mut app, 115);
        assert_eq!(open(&app), 1.0);
        frames(&mut app, 25);
        assert_eq!(open(&app), 0.0, "Pause, er ist weg");
        stand(&mut app, -0.7);
        frames(&mut app, 20);
        assert_eq!(open(&app), 1.0);
        tap(&mut app, KeyCode::Tab);
        frames(&mut app, 140);
        assert_eq!(open(&app), 0.0, "zurück im Beobachter");
    }

    /// In Aufnahmen ist jede Tür im ersten Bild ganz offen, wenn jemand in ihrem
    /// Feld steht, sonst zu. Der Weg seit dem vorigen Bild zählt nicht.
    #[test]
    fn aufnahmen_ohne_bewegung() {
        let mut app = town(60.0, SimTime::at(1, 7, 0), TimeScale::X1, 24);
        app.world_mut().resource_mut::<Clockwork>().held = true;
        let mut opened = 0;
        for step in 1..=80_u64 {
            let at = SimTime::at(1, 7, 0) + step * 27;
            let sim = &mut app.world_mut().resource_mut::<Sim>().0;
            sim.run_until(at, true);
            app.update();
            let scene = &app.world().resource::<CurrentScene>().0;
            for d in &doors(&app).all {
                let (min, max) = field(&d.opening);
                let used = scene.agents.iter().any(|v| {
                    let p = Vec3::new(v.position.x, v.position.y, v.position.z);
                    p.cmpge(min).all() && p.cmple(max).all()
                });
                assert_eq!(d.state.open(), f32::from(u8::from(used)), "{at:?}");
                opened += u32::from(used);
            }
        }
        assert!(opened > 5, "{opened}");
    }

    /// Eine geschlossene Tür verdeckt wie eine Wand, eine offene nicht. Über dem
    /// Schnitt verdeckt keine.
    #[test]
    fn geschlossene_tuer_verdeckt() {
        let mut app = town(60.0, SimTime::at(1, 3, 30), TimeScale::X1, 24);
        app.world_mut().resource_mut::<Clockwork>().paused = true;
        frames(&mut app, 200);
        let blocks = |app: &App, o: &Opening, floor: Option<i8>| {
            let cut = ViewCut {
                floor,
                covers: true,
                levels: vec![-1, 0, 1, 2, 3],
            };
            let head = Vec3::Y * 1.6;
            let (a, b) = (near(o, -1.2, 0.0) + head, near(o, 1.2, 0.0) + head);
            app.world().resource::<Occluders>().blocks(&cut, a, b)
        };
        let closed: Vec<_> = doors(&app)
            .all
            .iter()
            .filter(|d| d.state.open() == 0.0)
            .map(|d| d.opening.clone())
            .collect();
        assert!(closed.len() > 50, "{}", closed.len());
        tap(&mut app, KeyCode::Tab);
        for o in closed.iter().step_by(6) {
            assert!(blocks(&app, o, None), "{} | {}", o.a_key, o.b_key);
            assert!(!blocks(&app, o, Some(o.floor - 1)));
            let foot = near(o, 0.7, 0.0);
            let mut p = app.world_mut().resource_mut::<Player>();
            (p.walk, p.prev) = (WalkState::at(foot), foot);
            frames(&mut app, 20);
            assert!(!blocks(&app, o, None), "{} | {}", o.a_key, o.b_key);
        }
    }
}
