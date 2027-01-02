//! Zugangssperren für den Spieler (Issue #123, Notiz 0043).
//!
//! In jeder Tür, die der Spieler nicht nehmen darf, steht eine unsichtbare Fläche. Ob
//! er darf, sagt sein Agent (`SimWorld::player_access`), also dieselbe Regel wie für
//! Bewohner. Gibt es ihn nach einer Räumung nicht mehr, gilt der Zugang ohne Wohnung.
//! Läufe ohne Spieler haben keine Sperren. Bewohner stoßen an keine Fläche, sie prüft
//! die Simulation.
//!
//! - **Je Seite:** Eine Fläche kann nicht nur eine Richtung sperren. Es zählt,
//!   auf welcher Seite der Tür der Spieler steht. Hinaus geht es so immer.
//! - **Nie auf dem Spieler:** Eine Fläche schließt erst, wenn er [`CLOSE_DISTANCE`]
//!   entfernt ist. Wer in der Tür steht, kommt vor und zurück, auch bei Ladenschluss.
//!   Öffnen geht immer.
//! - **Geschlossene Türen**, die der Spieler mit `E` bedient, halten ihn mit derselben
//!   Fläche auf, bis ihr Blatt aus dem Weg ist (Notiz 0068). Geht er im Autopilot, nicht.
//! - **Eine Quelle:** [`Locks::blocks`] sagt, ob die Fläche wirklich steht. Danach
//!   richten sich Türblatt, Fadenkreuz und Kollider-Ansicht. Ob er hindurchdürfte, sagt
//!   [`Locks::locked`].
//!
//! Sperren sind kein Intent und stehen in keiner Aufnahme. Die enthält nur, wo der
//! Spieler war.

use std::collections::BTreeSet;

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use city_graybox::coords::mm_to_meters;
use city_graybox::{Graybox, Opening};
use city_physics::prelude::*;
use city_sim::access::{door_blocked, visitor_access};

use crate::autopilot;
use crate::bridge::{Clockwork, Content, Sim};
use crate::doors::Doors;
use crate::graybox::ViewCut;
use crate::keys::KeySet;
use crate::player::{Player, first_person, toggle};

/// So weit muss der Fuß waagerecht vom Lichtraum der Tür weg sein, damit ihre Fläche
/// schließt (Meter): die halbe Kapsel mit Haut und 2 cm. Wer schon gegen eine
/// geschlossene Fläche drückt, steht näher und öffnet sie damit nicht.
pub const CLOSE_DISTANCE: f32 = 0.32;

/// Zustand der Sperren.
#[derive(Resource, Clone, Debug, Default)]
pub struct Locks {
    /// Der Lauf begann mit einem Spieler. Bleibt so, auch wenn es ihn nicht mehr gibt.
    active: bool,
    /// Portale, deren Fläche gerade steht.
    closed: BTreeSet<usize>,
    /// Portale, durch die er von seiner Seite aus nicht darf.
    locked: BTreeSet<usize>,
}

impl Locks {
    pub fn new(active: bool) -> Self {
        Self {
            active,
            ..default()
        }
    }

    /// Begann der Lauf mit einem Spieler?
    pub fn active(&self) -> bool {
        self.active
    }

    /// Steht der Spieler an der Tür dieses Portals vor einer Fläche?
    pub fn blocks(&self, portal: usize) -> bool {
        self.closed.contains(&portal)
    }

    /// Ist die Tür dieses Portals für ihn verschlossen?
    pub fn locked(&self, portal: usize) -> bool {
        self.locked.contains(&portal)
    }
}

/// Fläche in der Tür dieses Portals.
#[derive(Component, Clone, Copy, Debug)]
pub struct LockFace {
    pub portal: usize,
    floor: i8,
}

/// Je Öffnung eine Fläche mit genau ihrem Lichtraum. Anfangs ist keine da.
pub fn spawn(commands: &mut Commands, gb: &Graybox) {
    for o in &gb.openings {
        let space = o.clearance();
        let [min, max] = [space.min(), space.max()].map(|p| Vec3::new(p.x, p.y, p.z));
        commands.spawn((
            Name::new(format!("sperre {} {}", o.a_key, o.b_key)),
            LockFace {
                portal: o.portal,
                floor: o.floor,
            },
            ColliderGizmo { shown: false },
            switchable_cuboid(min, max),
        ));
    }
}

/// Sperren; braucht Spieler, Simulation und Türen.
pub struct LocksPlugin;

impl Plugin for LocksPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Locks>()
            .add_systems(
                RunFixedMainLoop,
                // Nach dem Wechsel der Ansicht und vor dem nächsten Schritt.
                update
                    .run_if(resource_exists::<Doors>)
                    .run_if(first_person)
                    .after(toggle)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(Update, show.after(KeySet).before(ColliderGizmoSet));
    }
}

/// Öffnet alle Flächen, für einen anderen Spielstand: Eine, die im alten zu war, stünde
/// sonst auf dem Spieler. Vor dem nächsten Schritt stellt [`update`] sie neu.
pub fn release(world: &mut World) {
    let Some(mut locks) = world.get_resource_mut::<Locks>() else {
        return;
    };
    let closed = std::mem::take(&mut locks.closed);
    locks.locked.clear();
    let mut faces = world.query::<(Entity, &LockFace)>();
    let shut = faces
        .iter(world)
        .filter(|(_, f)| closed.contains(&f.portal));
    let shut: Vec<_> = shut.map(|(body, _)| body).collect();
    for body in shut {
        set_blocking(&mut world.commands().entity(body), false);
    }
    world.flush();
}

/// Waagerechter Abstand eines Fußes vom Lichtraum einer Tür (Meter).
pub fn distance(o: &Opening, foot: Vec3) -> f32 {
    let r = o.clearance().plan();
    let [x0, z0, x1, z1] = [r.x0, r.y0, r.x1, r.y1].map(mm_to_meters);
    let beside = |v: f32, min: f32, max: f32| (min - v).max(v - max).max(0.0);
    beside(foot.x, x0, x1).hypot(beside(foot.z, z0, z1))
}

/// Stellt und öffnet die Flächen, je Frame vor den festen Schritten und auch in Pause
/// und Zeitraffer. Im Beobachter ruht das; nach der Rückkehr gilt es vor dem ersten
/// Schritt.
///
/// Geprüft werden alle Türen, nicht nur die auf dem Stockwerk des Spielers. So ist
/// auf der Treppe keine Fläche veraltet.
fn update(
    mut commands: Commands,
    mut locks: ResMut<Locks>,
    player: Res<Player>,
    doors: Res<Doors>,
    (sim, clock): (Res<Sim>, Res<Clockwork>),
    content: Res<Content>,
    faces: Query<(Entity, &LockFace)>,
) {
    let foot = player.walk.foot;
    let (mut closed, mut locked) = (BTreeSet::new(), BTreeSet::new());
    if let (true, Some((_, plan))) = (locks.active, content.plan()) {
        let access = sim.0.player_access();
        let ctx = access.unwrap_or_else(|| visitor_access(sim.0.world()));
        let by_hand = !autopilot::steers(&sim.0, &clock);
        for door in &doors.all {
            let o = &door.opening;
            let (here, there) = o.from_to(city_core::Vec3::new(foot.x, foot.y, foot.z));
            let refused = door_blocked(plan, here, there, &ctx);
            if refused {
                locked.insert(o.portal);
            }
            let shut = by_hand && door.by_handle() && !door.passable();
            if (refused || shut) && (locks.blocks(o.portal) || distance(o, foot) >= CLOSE_DISTANCE)
            {
                closed.insert(o.portal);
            }
        }
    }
    locks.locked = locked;
    if closed == locks.closed {
        return;
    }
    for (body, face) in &faces {
        let shut = closed.contains(&face.portal);
        if shut != locks.blocks(face.portal) {
            set_blocking(&mut commands.entity(body), shut);
        }
    }
    locks.closed = closed;
}

/// Die Kollider-Ansicht (Taste `G`) zeigt nur Flächen, die gerade stehen.
fn show(locks: Res<Locks>, cut: Res<ViewCut>, mut faces: Query<(&LockFace, &mut ColliderGizmo)>) {
    for (face, mut gizmo) in &mut faces {
        let shown = locks.blocks(face.portal) && cut.shows_level(true, face.floor);
        gizmo.set_if_neq(ColliderGizmo { shown });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::aim::{Aim, AimPlugin};
    use crate::args::{Args, PlayerChoice};
    use crate::bridge::Clockwork;
    use crate::doors::DoorsPlugin;
    use crate::doors::tests::{mini, player_app};
    use crate::furniture::Furniture;
    use crate::graybox::Occluders;
    use crate::player::EYE_HEIGHT;
    use crate::player::tests::{frames, key, tap, view_app_with};
    use crate::recorder::{self, Recorder, RecorderPlugin};
    use crate::walk_tests::{registry, route};
    use bevy::ecs::system::RunSystemOnce;
    use city_core::{Intent, PlaceId, SimTime, TimeScale};
    use city_graybox::WallAxis;
    use city_physics::prelude::walk::{WalkConfig, WalkState};

    const MM: f32 = 0.001;
    /// So nah kommt der Fuß an eine Fläche: halbe Kapsel mit Haut.
    const BODY: f32 = 0.3;

    /// Tür zwischen zwei Orten.
    pub(crate) fn door(app: &App, a: &str, b: &str) -> Opening {
        let all = app.world().resource::<Doors>().all.iter();
        let mut openings = all.map(|d| &d.opening);
        let found = openings.find(|o| {
            let keys = [o.a_key.as_str(), o.b_key.as_str()];
            keys == [a, b] || keys == [b, a]
        });
        found
            .unwrap_or_else(|| panic!("keine Tür {a} | {b}"))
            .clone()
    }

    /// Fußpunkt auf der Seite von `place`: `depth` vor der Wandlinie, `along` neben
    /// der Mitte.
    pub(crate) fn beside(o: &Opening, place: PlaceId, depth: f32, along: f32) -> Vec3 {
        let c = o.center();
        let depth = if (place == o.a) == o.a_first {
            -depth
        } else {
            depth
        };
        Vec3::new(c.x, c.y, c.z)
            + match o.edge.axis {
                WallAxis::AlongX => Vec3::new(along, 0.0, depth),
                WallAxis::AlongZ => Vec3::new(depth, 0.0, along),
            }
    }

    /// Aufruf ohne Optionen: das Spiel mit Spieler.
    pub(crate) fn game() -> Args {
        Args {
            player: PlayerChoice::Game,
            ..Args::default()
        }
    }

    /// Schaltet die Sperren um, was es im Spiel nicht gibt: So ändert sich eine Tür
    /// genau in dem Bild, das ein Test meint. Wirkt mit dem nächsten.
    pub(crate) fn set_active(app: &mut App, active: bool) {
        app.world_mut().resource_mut::<Locks>().active = active;
    }

    /// Das Viertel mit Spieler in First-Person ab `at`, Sperren an oder aus.
    pub(crate) fn town(hz: f64, at: SimTime, on: bool) -> App {
        view_app_with(hz, true, true, |app| {
            let (content, sim, _) = crate::load(&game(), at).unwrap();
            let (_, furn) = city_graybox::furnish_registry(&content.registry, "mini").unwrap();
            app.insert_resource(Locks::new(on))
                .insert_resource(content)
                .insert_resource(Sim(sim))
                .insert_resource(mini())
                .insert_resource(Furniture(furn))
                .add_plugins((DoorsPlugin, AimPlugin, LocksPlugin));
        })
    }

    pub(crate) fn foot(app: &App) -> Vec3 {
        app.world().resource::<Player>().walk.foot
    }

    pub(crate) fn now(app: &App) -> SimTime {
        app.world().resource::<Sim>().0.now()
    }

    /// Stellt den Spieler hin, mit Blick zu `goal`.
    pub(crate) fn put(app: &mut App, at: Vec3, goal: Vec3) {
        let mut p = app.world_mut().resource_mut::<Player>();
        (p.walk, p.prev) = (WalkState::at(at), at);
        turn(app, goal);
    }

    /// Versetzt den Fuß, mitten im Lauf.
    fn place(app: &mut App, at: Vec3) {
        let mut p = app.world_mut().resource_mut::<Player>();
        (p.walk.foot, p.prev) = (at, at);
    }

    pub(crate) fn turn(app: &mut App, goal: Vec3) {
        let dir = goal - foot(app);
        app.world_mut().resource_mut::<Player>().yaw = (-dir.x).atan2(-dir.z).to_degrees();
    }

    /// Steht die Fläche dieser Tür in der Physik? Ein Strahl beginnt in ihr. Die
    /// Ansicht muss dasselbe sagen.
    fn stands(app: &mut App, o: &Opening) -> bool {
        let c = o.center();
        let from = Vec3::new(c.x, c.y + 1.0, c.z);
        let ray = move |q: SpatialQuery| first_hit(&q, from, Dir3::NEG_Y, 0.5).is_some();
        let stands = app.world_mut().run_system_once(ray).unwrap();
        assert_eq!(app.world().resource::<Locks>().blocks(o.portal), stands);
        stands
    }

    /// Hält `W` für `n` Frames.
    pub(crate) fn walk(app: &mut App, n: u32) {
        key(app, KeyCode::KeyW, true);
        frames(app, n);
        key(app, KeyCode::KeyW, false);
        frames(app, 15);
    }

    /// Öffnet oder schließt die Tür von der Seite `here` aus, wie mit `E`.
    pub(crate) fn handle(app: &mut App, o: &Opening, here: PlaceId, open: bool) {
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        let there = if here == o.a { o.b } else { o.a };
        let [from, to] = [here, there].map(|p| plan.place_key(p).unwrap().to_owned());
        let mut clock = app.world_mut().resource_mut::<Clockwork>();
        clock.acts.push(Intent::SetDoor { from, to, open });
    }

    /// Öffnet die Tür, auf die er zugeht, wenn sie nur zu ist.
    fn open_ahead(app: &mut App, goal: Vec3) {
        let foot = foot(app);
        let locks = app.world().resource::<Locks>();
        let ahead = |o: &Opening| {
            let c = o.center();
            let way = Vec3::new(c.x, c.y, c.z) - foot;
            distance(o, foot) < 1.0 && way.dot(goal - foot) > 0.0
        };
        let doors = app.world().resource::<Doors>().all.iter();
        let mut shut = doors.filter(|d| d.by_handle() && d.held_from.is_none());
        let next = shut.find(|d| {
            let (o, portal) = (&d.opening, d.opening.portal);
            locks.blocks(portal) && !locks.locked(portal) && ahead(o)
        });
        if let Some(o) = next.map(|d| d.opening.clone()) {
            handle(app, &o, side(&o, foot), true);
        }
    }

    /// Geht die Wegpunkte ab und öffnet dabei Türen. `false`, wenn es eine Sekunde nicht
    /// weitergeht.
    pub(crate) fn follow(app: &mut App, path: &[Vec3]) -> bool {
        key(app, KeyCode::KeyW, true);
        let mut arrived = true;
        for &goal in path {
            let away = |app: &App| (goal - foot(app)).with_y(0.0).length();
            let (mut best, mut since) = (f32::MAX, 0);
            while away(app) > 0.1 {
                turn(app, goal);
                open_ahead(app, goal);
                app.update();
                if away(app) < best - 0.01 {
                    (best, since) = (away(app), 0);
                }
                since += 1;
                if since > 60 {
                    arrived = false;
                    break;
                }
            }
            if !arrived {
                break;
            }
        }
        key(app, KeyCode::KeyW, false);
        frames(app, 15);
        arrived
    }

    /// Ohne Sperren steht nirgends eine Fläche. Umschalten wirkt vor dem nächsten Schritt,
    /// in beide Richtungen, auch rennend und bei wenigen Bildern je Sekunde.
    #[test]
    fn sperre_gilt_vor_dem_naechsten_schritt() {
        for hz in [30.0, 144.0] {
            let mut app = town(hz, SimTime::at(1, 3, 30), false);
            frames(&mut app, 5);
            for o in mini().all.iter().map(|d| &d.opening) {
                assert!(!stands(&mut app, o), "{} | {}", o.a_key, o.b_key);
            }
            let o = door(&app, "a_stairs_0", "a_flat_1_living");
            // Rennend, 1 cm vor der Grenze: Ein einziger Frame ginge weiter.
            let line = beside(&o, o.a, 0.0, 0.0);
            put(&mut app, beside(&o, o.b, 3.0, 0.0), line);
            key(&mut app, KeyCode::ShiftLeft, true);
            key(&mut app, KeyCode::KeyW, true);
            frames(&mut app, hz as u32 / 2);
            let near = beside(&o, o.b, 0.1 + CLOSE_DISTANCE + 0.01, 0.0);
            place(&mut app, near);
            set_active(&mut app, true);
            app.update();
            assert!(distance(&o, foot(&app)) > BODY - 2.0 * MM, "{hz} Hz");
            assert!(stands(&mut app, &o), "{hz} Hz");
            // Zwei Sekunden dagegen drücken: Sie bleibt zu.
            for _ in 0..(2.0 * hz) as u32 {
                app.update();
                assert!(app.world().resource::<Locks>().blocks(o.portal));
                assert!(distance(&o, foot(&app)) > BODY - 2.0 * MM);
            }
            assert!(distance(&o, foot(&app)) < BODY + 5.0 * MM);
            assert!(stands(&mut app, &o));
            set_active(&mut app, false);
            app.update();
            assert!(!stands(&mut app, &o));
            if hz < 64.0 {
                let went = BODY - distance(&o, foot(&app));
                assert!(went > 0.005, "{hz} Hz: {went} m im selben Frame");
            }
            frames(&mut app, hz as u32 / 2);
            assert_eq!(side(&o, foot(&app)), o.a, "drinnen");
        }
    }

    fn side(o: &Opening, foot: Vec3) -> PlaceId {
        o.from_to(city_core::Vec3::new(foot.x, foot.y, foot.z)).0
    }

    /// Jede Tür in beide Richtungen, angelaufen aus 0,6 m: Sie lässt sich genau dann nicht
    /// öffnen, wenn `door_blocked` es sagt, und hält ihn dann auf. Ladentüren gehen von
    /// selbst auf. Ob diese Regel stimmt, prüft die Tabelle in
    /// `city_sim` (`zugang_spieler`). Dann steht auch „Abgeschlossen“ im Fadenkreuz.
    #[test]
    fn jede_tuer_sperrt_nach_der_regel() {
        let mut app = town(60.0, SimTime::at(1, 7, 10), true);
        let mut locked = 0;
        for door in mini().all {
            let o = &door.opening;
            for (here, there) in [(o.a, o.b), (o.b, o.a)] {
                put(
                    &mut app,
                    beside(o, here, 0.6, 0.0),
                    beside(o, there, 0.6, 0.0),
                );
                frames(&mut app, 3);
                let ctx = app.world().resource::<Sim>().0.player_access().unwrap();
                let (_, plan) = app.world().resource::<Content>().plan().unwrap();
                let blocked = door_blocked(plan, here, there, &ctx);
                let name = format!(
                    "{} → {}",
                    plan.place_key(here).unwrap(),
                    plan.place_key(there).unwrap()
                );
                // Um diese Zeit gehen auch Bewohner hindurch: Er wartet, bis das Blatt ruht.
                let open = |app: &App| {
                    let mut doors = app.world().resource::<Doors>().all.iter();
                    doors.find(|d| d.opening == *o).unwrap().state.open()
                };
                let mut last = f32::NAN;
                while door.by_handle() && last != open(&app) {
                    last = open(&app);
                    app.update();
                }
                let shut = blocked || door.by_handle() && last == 0.0;
                assert_eq!(stands(&mut app, o), shut, "{name}");
                let portal = o.portal;
                let want = match blocked {
                    true => Aim::Locked(portal),
                    false if door.by_handle() => Aim::Door {
                        portal,
                        open: false,
                    },
                    false => Aim::Nothing,
                };
                assert_eq!(*app.world().resource::<Aim>(), want, "{name}");
                handle(&mut app, o, here, true);
                frames(&mut app, 20);
                assert_eq!(stands(&mut app, o), blocked, "{name}");
                walk(&mut app, 50);
                let at = side(o, foot(&app));
                assert_eq!(at == here, blocked, "{name}: {}", foot(&app));
                // Aus dem Weg des Blatts.
                put(&mut app, beside(o, at, 1.3, 0.0), Vec3::ZERO);
                handle(&mut app, o, at, false);
                frames(&mut app, 20);
                locked += u32::from(blocked);
            }
        }
        // 14 fremde Wohnungen, 4 Räume für Personal und Gäste der Notunterkunft, dazu
        // Agentur, Kiosk, Tafel, Kneipe und ihr Lager, die um diese Zeit zu haben. Mit der
        // Bäckerei wären es die 24 der Tabelle; sie hat schon offen.
        assert_eq!(locked, 23, "bis {:?}", now(&app));
    }

    /// Eine Sperre kommt, während er in der Tür oder dicht davor steht: Niemand rückt von
    /// selbst, auf beiden Seiten geht es hinaus, und die Fläche schließt erst hinter ihm.
    #[test]
    fn sperre_schiebt_niemanden() {
        let mut app = town(60.0, SimTime::at(1, 3, 30), false);
        for keys in [
            ["a_stairs_0", "a_flat_1_living"],
            ["sidewalk_d", "bakery_shop"],
            ["sidewalk_b", "agency_office"],
        ] {
            let o = door(&app, keys[0], keys[1]);
            let (_, plan) = app.world().resource::<Content>().plan().unwrap();
            let [out, inn] = keys.map(|k| plan.place_id(k).unwrap());
            for step in -5..=5_i8 {
                for along in [-0.19, 0.0, 0.19] {
                    let start = beside(&o, inn, f32::from(step) * 0.08, along);
                    for goal in [out, inn] {
                        let name = format!("{keys:?}, {step}, {along}, nach {goal:?}");
                        let far = |place| beside(&o, place, 3.0, along);
                        put(&mut app, start, far(goal));
                        frames(&mut app, 3);
                        assert!(!stands(&mut app, &o));
                        let rest = foot(&app);
                        assert!(rest.distance(start) < MM, "{name}: {rest}");
                        set_active(&mut app, true);
                        frames(&mut app, 7);
                        assert_eq!(foot(&app), rest, "{name}: gerückt");
                        let near = distance(&o, start) < CLOSE_DISTANCE;
                        let inside = side(&o, start) == inn;
                        assert_eq!(stands(&mut app, &o), !near && !inside, "{name}");

                        key(&mut app, KeyCode::KeyW, true);
                        for _ in 0..50 {
                            let from = foot(&app);
                            app.update();
                            // Bei 60 Hz höchstens zwei Schritte je Frame.
                            let way = foot(&app).distance(from);
                            assert!(
                                way <= 2.0 * WalkConfig::default().speed / 64.0 + MM,
                                "{name}: {way} m"
                            );
                        }
                        key(&mut app, KeyCode::KeyW, false);
                        frames(&mut app, 15);
                        let through = near || inside || goal == out;
                        let at = side(&o, foot(&app));
                        assert_eq!(at == goal, through, "{name}: {}", foot(&app));
                        assert_eq!(stands(&mut app, &o), at == out, "{name}: danach");
                        set_active(&mut app, false);
                        frames(&mut app, 2);
                    }
                }
            }
        }
    }

    /// Die Bäckerei schließt, während der Spieler drinnen, davor oder in der Tür steht,
    /// im Zeitraffer und im Beobachter. Er rückt nicht, kommt hinaus und nicht wieder
    /// hinein.
    #[test]
    fn ladenschluss_sperrt_niemanden_ein() {
        for observer in [false, true] {
            for depth in [1.0, 0.3, 0.0, -0.3, -1.0] {
                let name = format!("Beobachter {observer}, {depth} m drinnen");
                let mut app = town(60.0, SimTime::at(1, 12, 40), true);
                let o = door(&app, "sidewalk_d", "bakery_shop");
                let (_, plan) = app.world().resource::<Content>().plan().unwrap();
                let [out, shop] = ["sidewalk_d", "bakery_shop"].map(|k| plan.place_id(k).unwrap());
                let street = beside(&o, out, 1.5, 0.0);
                put(&mut app, beside(&o, shop, depth, 0.0), street);
                frames(&mut app, 5);
                assert!(!stands(&mut app, &o), "{name}: offen");
                let rest = foot(&app);
                if observer {
                    tap(&mut app, KeyCode::Tab);
                }
                tap(&mut app, KeyCode::Digit4);
                assert_eq!(app.world().resource::<Clockwork>().scale, TimeScale::X120);
                while now(&app) < SimTime::at(1, 13, 5) {
                    app.update();
                    assert_eq!(foot(&app), rest, "{name}: gerückt");
                }
                if observer {
                    tap(&mut app, KeyCode::Tab);
                }
                assert_eq!(foot(&app), rest, "{name}: gerückt");
                assert_eq!(stands(&mut app, &o), depth == -1.0, "{name}");
                // Ein neuer Druck auf W geht auf 1× zurück.
                turn(&mut app, street);
                walk(&mut app, 120);
                assert_eq!(side(&o, foot(&app)), out, "{name}: hinaus");
                assert!(distance(&o, foot(&app)) > CLOSE_DISTANCE);
                assert!(stands(&mut app, &o), "{name}: hinter ihm zu");
                put(&mut app, street, beside(&o, shop, 1.5, 0.0));
                walk(&mut app, 120);
                assert_eq!(side(&o, foot(&app)), out, "{name}: wieder drinnen");
            }
        }
    }

    /// Wie [`sperre_gilt_vor_dem_naechsten_schritt`] mit dem echten Auslöser: Rennend
    /// 1 cm vor der Grenze, während die Bäckerei den letzten Einlass hatte.
    #[test]
    fn ladenschluss_gilt_vor_dem_naechsten_schritt() {
        for hz in [30.0, 144.0] {
            let start = || {
                let mut app = town(hz, SimTime::at(1, 12, 44), true);
                let o = door(&app, "sidewalk_d", "bakery_shop");
                let (_, plan) = app.world().resource::<Content>().plan().unwrap();
                let [out, shop] = ["sidewalk_d", "bakery_shop"].map(|k| plan.place_id(k).unwrap());
                let inside = beside(&o, shop, 1.0, 0.0);
                put(&mut app, beside(&o, out, 3.0, 0.0), inside);
                (app, o, out, inside)
            };
            // In welchem Bild schließt sie?
            let (mut app, o, ..) = start();
            let mut closing = 0;
            while !app.world().resource::<Locks>().blocks(o.portal) {
                app.update();
                closing += 1;
                assert!(now(&app) < SimTime::at(1, 12, 51), "schließt nicht");
            }
            assert!(closing > 10, "war schon zu");
            eprintln!(
                "zu ab {}, Bild {closing}",
                city_scene::clock_text(now(&app))
            );
            // Ein Bild davor ist sie noch offen, danach steht sie vor ihm.
            for (frame, open) in [(closing - 1, true), (closing, false)] {
                let (mut app, o, out, inside) = start();
                frames(&mut app, frame - 1);
                assert!(!stands(&mut app, &o));
                let near = beside(&o, out, 0.1 + CLOSE_DISTANCE + 0.01, 0.0);
                place(&mut app, near);
                app.world_mut().resource_mut::<Player>().walk.velocity =
                    (inside - near).normalize() * WalkConfig::default().run_speed;
                key(&mut app, KeyCode::ShiftLeft, true);
                key(&mut app, KeyCode::KeyW, true);
                app.update();
                assert_eq!(stands(&mut app, &o), !open, "{hz} Hz, Bild {frame}");
                frames(&mut app, hz as u32 / 2);
                let at = side(&o, foot(&app));
                assert_eq!(at != out, open, "{hz} Hz, Bild {frame}: {}", foot(&app));
                if !open {
                    assert!(distance(&o, foot(&app)) > BODY - 2.0 * MM);
                }
            }
        }
    }

    /// Verliert der Spieler die Wohnung, kommt er noch hinaus, aber nicht wieder hinein.
    /// Andere Türen bleiben, wie sie waren.
    #[test]
    fn ohne_wohnung_kommt_er_nur_noch_hinaus() {
        let mut app = town(60.0, SimTime::at(1, 10, 30), true);
        let o = door(&app, "a_stairs_0", "a_flat_2_room");
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        let [hall, home] = ["a_stairs_0", "a_flat_2_room"].map(|k| plan.place_id(k).unwrap());
        let [out, inn] = [hall, home].map(|place| beside(&o, place, 1.0, 0.0));
        for goal in [inn, out] {
            put(&mut app, out + inn - goal, goal);
            assert!(follow(&mut app, &[goal]), "solange er dort wohnt");
        }
        put(&mut app, inn, out);
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        let player = sim.player().unwrap();
        assert!(sim.despawn_agent(player));
        frames(&mut app, 2);
        let locked = |app: &App| app.world().resource::<Locks>().locked(o.portal);
        assert!(!locked(&app));
        assert!(follow(&mut app, &[out]), "hinaus: {}", foot(&app));
        assert!(stands(&mut app, &o) && locked(&app));
        assert!(!follow(&mut app, &[inn]), "wieder drin");
        assert_eq!(side(&o, foot(&app)), hall);
        let other = door(&app, "a_stairs_0", "a_flat_1_living");
        assert!(stands(&mut app, &other), "fremde Wohnung");
    }

    /// Schließt der Laden, während man im Beobachter ist, gilt das nach der Rückkehr
    /// schon für den ersten Schritt.
    #[test]
    fn rueckkehr_gilt_vor_dem_ersten_schritt() {
        let mut app = town(30.0, SimTime::at(1, 12, 40), true);
        let o = door(&app, "sidewalk_d", "bakery_shop");
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        let [out, shop] = ["sidewalk_d", "bakery_shop"].map(|k| plan.place_id(k).unwrap());
        put(
            &mut app,
            beside(&o, out, 3.0, 0.0),
            beside(&o, shop, 1.0, 0.0),
        );
        frames(&mut app, 5);
        assert!(!stands(&mut app, &o), "offen");
        tap(&mut app, KeyCode::Tab);
        tap(&mut app, KeyCode::Digit4);
        while now(&app) < SimTime::at(1, 13, 5) {
            app.update();
        }
        let near = beside(&o, out, 0.1 + CLOSE_DISTANCE + 0.01, 0.0);
        let dir = (beside(&o, shop, 1.0, 0.0) - near).normalize();
        place(&mut app, near);
        // Mit vollem Tempo, damit schon der erste Schritt zählt.
        app.world_mut().resource_mut::<Player>().walk.velocity =
            dir * WalkConfig::default().run_speed;
        key(&mut app, KeyCode::ShiftLeft, true);
        key(&mut app, KeyCode::KeyW, true);
        key(&mut app, KeyCode::Tab, true);
        for _ in 0..30 {
            app.update();
            key(&mut app, KeyCode::Tab, false);
            assert!(distance(&o, foot(&app)) > BODY - 2.0 * MM);
        }
        assert!(stands(&mut app, &o));
        assert!(
            distance(&o, foot(&app)) < BODY + 5.0 * MM,
            "er drückt dagegen"
        );
    }

    /// Mit Sperren geht der Weg von der Bruchbude zur Theke der Bäckerei. In die
    /// Backstube geht es von dort nicht.
    #[test]
    fn weg_zur_baeckerei() {
        let mut app = town(60.0, SimTime::at(1, 7, 30), true);
        let furn = app.world().resource::<Furniture>().0.clone();
        let counter = furn
            .boxes
            .iter()
            .find(|b| b.object_type == "bakery_counter");
        let counter = counter.unwrap();
        let goal = Vec3::new(counter.min().x, 0.0, counter.min().z);
        let keys = [
            "a_flat_2_room",
            "a_stairs_0",
            "sidewalk_a",
            "main_street_west",
            "sidewalk_d",
            "bakery_shop",
        ];
        let path = route(&keys, goal);
        put(&mut app, path[0], path[1]);
        assert!(follow(&mut app, &path), "hängt bei {}", foot(&app));
        eprintln!("an der Theke um {}", city_scene::clock_text(now(&app)));
        let bakehouse = door(&app, "bakery_shop", "bakehouse");
        assert!(app.world().resource::<Locks>().locked(bakehouse.portal));
        let mut home = path;
        home.reverse();
        assert!(follow(&mut app, &home), "zurück: {}", foot(&app));
    }

    /// Wer im Personalraum der Bäckerei steht, wenn die Sperren kommen, kommt hinaus und
    /// nicht wieder hinein.
    #[test]
    fn personalraum_ist_keine_falle() {
        let mut app = town(60.0, SimTime::at(1, 3, 30), false);
        let keys = ["bakery_staff_room", "bakehouse", "sidewalk_d"];
        let o = door(&app, "bakehouse", "sidewalk_d");
        let (_, plan) = app.world().resource::<Content>().plan().unwrap();
        let out = plan.place_id("sidewalk_d").unwrap();
        let path = route(&keys, beside(&o, out, 1.5, 0.0));
        put(&mut app, path[0], path[1]);
        frames(&mut app, 5);
        set_active(&mut app, true);
        frames(&mut app, 2);
        assert!(follow(&mut app, &path), "hängt bei {}", foot(&app));
        assert!(stands(&mut app, &o));
        let mut back = path;
        back.reverse();
        assert!(!follow(&mut app, &back));
        assert_eq!(side(&o, foot(&app)), out);
    }

    /// Das Blatt einer gesperrten Tür öffnet nicht für den Spieler davor. Ein Bewohner
    /// öffnet es, die Fläche bleibt dabei stehen, und durch die offene Tür steht noch
    /// „Abgeschlossen“ da.
    #[test]
    fn blatt_oeffnet_nur_fuer_bewohner() {
        let mut app = town(60.0, SimTime::at(1, 4, 0), true);
        let o = door(&app, "a_stairs_2", "a_flat_5_living");
        let i = mini().all.iter().position(|d| d.opening == o).unwrap();
        let hall = side(&o, beside(&o, o.b, 1.0, 0.0));
        put(
            &mut app,
            beside(&o, hall, 0.6, 0.0),
            beside(&o, o.a, 1.0, 0.0),
        );
        tap(&mut app, KeyCode::Digit3);
        let open = |app: &App| app.world().resource::<Doors>().all[i].state.open();
        let mut closed = 0;
        while open(&app) == 0.0 {
            app.update();
            closed += 1;
            assert!(now(&app) < SimTime::at(1, 6, 0), "niemand ging hinaus");
        }
        eprintln!(
            "{closed} Frames zu, offen um {}",
            city_scene::clock_text(now(&app))
        );
        assert!(closed > 60, "{closed}");
        let mut seen = 0;
        for _ in 0..30 {
            app.update();
            assert!(app.world().resource::<Locks>().blocks(o.portal));
            seen += u32::from(*app.world().resource::<Aim>() == Aim::Locked(o.portal));
        }
        assert_eq!(open(&app), 1.0);
        assert!(stands(&mut app, &o));
        assert_eq!(seen, 30, "Hinweis");
        frames(&mut app, 200);
        // Ohne Sperre öffnet er sie selbst.
        set_active(&mut app, false);
        frames(&mut app, 22);
        assert_eq!(open(&app), 1.0);
    }

    /// Anteil, um den diese Tür offen steht, und ob ihr Blatt dem Auge des Spielers
    /// näher als 5 cm ist.
    fn leaf(app: &App, o: &Opening) -> (f32, bool) {
        let mut all = app.world().resource::<Doors>().all.iter();
        let door = all.find(|d| d.opening == *o).unwrap();
        let eye = foot(app) + Vec3::Y * EYE_HEIGHT;
        let occluders = app.world().resource::<Occluders>();
        let hit = [Vec3::X, Vec3::Z]
            .map(|d| d * 0.05)
            .iter()
            .any(|&d| occluders.door_between(eye - d, eye + d, None));
        (door.state.open(), hit)
    }

    /// Wer aus einer fremden Wohnung kommt und dicht davor stehen bleibt, hat das
    /// Blatt auf seiner Seite: Es wartet, bis er weggeht, statt durch ihn zu schwingen.
    /// Die Fläche steht da schon. Kommt die Sperre vor der offenen Tür, steht das Blatt
    /// drinnen und schließt vor ihm.
    #[test]
    fn blatt_schwingt_nicht_durch_den_spieler() {
        let mut app = town(60.0, SimTime::at(1, 3, 30), true);
        let o = door(&app, "a_stairs_0", "a_flat_1_living");
        let (flat, hall) = (o.a, o.b);
        // Hier kommt er zum Stehen (Meter vor der Wandlinie); das Feld reicht bis 0,9 m.
        for stop in [0.55, 0.7, 0.86] {
            let away = beside(&o, hall, 3.0, 0.0);
            put(&mut app, beside(&o, flat, 1.5, 0.0), away);
            frames(&mut app, 200);
            handle(&mut app, &o, flat, true);
            frames(&mut app, 20);
            // Losgelassen wird einen Bremsweg vorher. Die halbe Wand ist 0,1 m dick.
            let cfg = WalkConfig::default();
            let release = stop - 0.1 - cfg.speed * cfg.speed / (2.0 * cfg.accel);
            let past = |app: &App| side(&o, foot(app)) == hall && distance(&o, foot(app)) > release;
            key(&mut app, KeyCode::KeyW, true);
            while !past(&app) {
                app.update();
            }
            key(&mut app, KeyCode::KeyW, false);
            for i in 0..240 {
                app.update();
                assert_eq!(leaf(&app, &o), (1.0, false), "{stop} m, Frame {i}");
            }
            assert!(stands(&mut app, &o));
            key(&mut app, KeyCode::KeyW, true);
            for i in 0..200 {
                app.update();
                assert!(!leaf(&app, &o).1, "{stop} m, beim Weggehen, Frame {i}");
            }
            key(&mut app, KeyCode::KeyW, false);
            assert_eq!(leaf(&app, &o).0, 0.0, "{stop} m: schließt hinter ihm");
        }

        set_active(&mut app, false);
        frames(&mut app, 2);
        put(
            &mut app,
            beside(&o, hall, 0.6, 0.0),
            beside(&o, flat, 1.0, 0.0),
        );
        frames(&mut app, 30);
        assert_eq!(leaf(&app, &o).0, 1.0);
        set_active(&mut app, true);
        frames(&mut app, 2);
        for i in 0..150 {
            app.update();
            assert!(!leaf(&app, &o).1, "nach der Sperre, Frame {i}");
        }
        assert_eq!(
            leaf(&app, &o).0,
            0.0,
            "nach der Sperre schließt sie vor ihm"
        );
    }

    /// Geht ein Bewohner durch eine gesperrte Tür hinaus, während der Spieler davor
    /// steht, schwingt das Blatt vom Spieler weg und nicht zu ihm.
    #[test]
    fn blatt_oeffnet_vom_spieler_weg() {
        let mut app = town(60.0, SimTime::at(1, 4, 0), true);
        let o = door(&app, "a_stairs_2", "a_flat_5_living");
        put(
            &mut app,
            beside(&o, o.b, 0.55, 0.0),
            beside(&o, o.a, 1.0, 0.0),
        );
        tap(&mut app, KeyCode::Digit3);
        let mut opened = 0;
        while now(&app) < SimTime::at(1, 6, 0) {
            app.update();
            let (open, hit) = leaf(&app, &o);
            assert!(!hit, "um {}", city_scene::clock_text(now(&app)));
            opened += u32::from(open == 1.0);
        }
        assert!(opened > 100, "{opened}");
    }

    /// Die Kollider-Ansicht zeigt genau die Flächen, die stehen, im Beobachter nur bis
    /// zum Schnitt. Der Schnitt der übrigen Kollider rührt sie nicht an.
    #[test]
    fn kollider_ansicht_zeigt_nur_geschlossene() {
        let mut app = player_app();
        let shown = |app: &mut App| -> BTreeSet<(usize, i8)> {
            let system = crate::colliders::apply_cut;
            app.world_mut().run_system_once(system).unwrap();
            let mut faces = app.world_mut().query::<(&LockFace, &ColliderGizmo)>();
            let shown = faces.iter(app.world()).filter(|(_, g)| g.shown);
            shown.map(|(f, _)| (f.portal, f.floor)).collect()
        };
        frames(&mut app, 3);
        assert!(shown(&mut app).is_empty(), "im Beobachter noch nie geprüft");
        tap(&mut app, KeyCode::Tab);
        let all = shown(&mut app);
        let portals: BTreeSet<usize> = all.iter().map(|f| f.0).collect();
        assert_eq!(portals, app.world().resource::<Locks>().closed);
        assert!(all.len() > 5 && all.iter().any(|f| f.1 > 0), "{all:?}");
        tap(&mut app, KeyCode::Tab);
        app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
        app.update();
        let cut = all.into_iter().filter(|f| f.1 <= 0).collect();
        assert_eq!(shown(&mut app), cut);
        // Im Beobachter ruht alles.
        set_active(&mut app, false);
        frames(&mut app, 2);
        assert_eq!(shown(&mut app), cut);
        tap(&mut app, KeyCode::Tab);
        assert!(shown(&mut app).is_empty());
    }

    /// Eine Fahrt mit und ohne Sperren lässt sich aufnehmen und spielt sich gleich nach.
    /// Die Sperren selbst prüft das Nachspielen nicht: In der Aufnahme steht nur, wo
    /// der Spieler war.
    #[test]
    fn aufnahme_mit_sperren_replay() {
        let start = SimTime::at(1, 7, 38) + 20 * SimTime::TICKS_PER_SECOND;
        let args = game();
        let checksum = city_content::content_checksum(crate::content_dir(&args)).unwrap();
        let name = format!("fahrt-sperren-{}.jsonl", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let mut app = view_app_with(60.0, true, true, |app| {
            let (content, mut sim, scenario) = crate::load(&args, start).unwrap();
            let mut clock = Clockwork::new(TimeScale::X1);
            let header = recorder::header(&scenario, checksum, start).unwrap();
            let out = Box::new(recorder::create(&path).unwrap());
            let command = recorder::replay_command(&path, None);
            let recorder =
                Recorder::begin(&path, command, out, &header, &mut clock, &mut sim).unwrap();
            let eye = crate::player::START_FOOT;
            clock.focus = crate::focus::FocusWish::at(eye, &content.layout);
            clock.set_scale(&mut sim, TimeScale::X1);
            app.insert_resource(recorder)
                .insert_resource(clock)
                .insert_resource(Locks::new(true))
                .insert_resource(content)
                .insert_resource(Sim(sim))
                .insert_resource(mini())
                .add_plugins((RecorderPlugin, DoorsPlugin, LocksPlugin));
        });
        let o = door(&app, "a_stairs_0", "a_flat_1_living");
        put(
            &mut app,
            beside(&o, o.b, 1.0, 0.0),
            beside(&o, o.a, 1.0, 0.0),
        );
        walk(&mut app, 240);
        assert_eq!(side(&o, foot(&app)), o.b, "steht davor");
        set_active(&mut app, false);
        frames(&mut app, 2);
        walk(&mut app, 120);
        assert_eq!(side(&o, foot(&app)), o.a, "ist drin");
        set_active(&mut app, true);
        frames(&mut app, 122);
        app.world_mut().write_message(AppExit::Success);
        app.update();

        let text = std::fs::read_to_string(&path).unwrap();
        let report = city_headless::replay::replay(text.as_bytes(), registry(), checksum).unwrap();
        assert_eq!(report.divergence, None);
        assert!(report.hashes >= 2, "{}", report.hashes);
        assert_eq!(report.last_equal, Some(now(&app)));
        std::fs::remove_file(&path).unwrap();
    }
}
