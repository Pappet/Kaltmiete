//! First-Person-Controller: ein Schritt des Fußgängers auf Avians
//! Move-and-Slide.
//!
//! Der Spieler ist **kein Körper**. [`walk_step`] bekommt Form
//! ([`player_shape`]), Zustand ([`WalkState`]) und Wunschrichtung
//! ([`WalkInput`]) und bewegt die Kapsel gegen die statischen Kollider. Avian
//! liefert nur das Gleiten; Schwerkraft, Hanglimit, Bodenhaftung und das
//! Tempo auf Schrägen legt dieses Modul fest.
//!
//! **Tempo auf Schrägen:** Am Boden ist [`WalkState::velocity`] waagerecht,
//! seine Länge ist das Tempo *entlang der Fläche*. Vor dem Gleiten legt
//! [`along_surface`] den Vektor auf die Fläche, danach nimmt ihn
//! [`surface_speed`] mit demselben Betrag wieder herunter. Wer stattdessen nur
//! den waagerechten Anteil weitertrüge, verlöre auf einer Treppenrampe in jedem
//! Schritt 14,5 %.
//!
//! **Kanten:** Eine eigene Stufenlogik gibt es nicht. Die Halbkugel rollt über
//! Kanten, solange die Normale dort innerhalb des Hanglimits liegt; rechnerisch
//! sind das 88 mm. Drückt man dagegen, hebt das Auflösen des Eindringens die
//! Kapsel um einige Millimeter, und die Suche nach unten trifft die Kante statt
//! den Boden: Der Spieler gilt dann kurz als „in der Luft“ und kommt gerade bis
//! knapp 100 mm, schräg bis 115 mm hinauf.
//!
//! **Fugen:** An der Fuge zweier bündiger Wandteile meldet Avian die Kante des
//! Nachbarteils als eigene, schräge Fläche. Zusammen mit der Wand ergäbe das ein
//! V, in dem man hängen bliebe. [`walk_step`] lässt deshalb Flächen weg, die fast
//! wie die zuerst berührte stehen (`SEAM_DEGREES`).
//!
//! Von [`MoveHitData`](avian3d::prelude::MoveHitData) zählt nur `distance`:
//! `collision_distance` enthält in Avian 0.8.0 die Suchlänge statt des Abstands.

use avian3d::prelude::{
    Collider, MoveAndSlide, MoveAndSlideConfig, MoveAndSlideHitResponse, SpatialQueryFilter,
};
use bevy::prelude::*;
use std::time::Duration;

/// Radius der Kapsel in Metern, ohne Haut.
const RADIUS: f32 = 0.29;
/// Länge des Zylinders zwischen den beiden Halbkugeln in Metern.
const LENGTH: f32 = 1.15;
/// Waagerechter Anteil einer Normalen, ab dem eine zu steile Fläche als Wand
/// gilt und nicht als flache Decke.
const WALL_MIN_FLAT: f32 = 0.1;
/// So weit unter dem Fuß sucht ein Fallender nach Boden (Meter).
const LANDING_REACH: f32 = 0.02;
/// Flächen, die um weniger als diesen Winkel von der zuerst berührten abweichen,
/// zählen nicht. Avian sucht Kontakte bis zur doppelten Haut; an einer Fuge
/// steht die Normale dann höchstens acos(0,30 / 0,31) = 14,6° schief.
const SEAM_DEGREES: f32 = 15.5;

/// Kennwerte des Gehens. `Default` sind die Werte des Spiels.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkConfig {
    /// Gehtempo entlang der Fläche (m/s).
    pub speed: f32,
    /// Renntempo entlang der Fläche (m/s).
    pub run_speed: f32,
    /// Beschleunigen und Bremsen (m/s²).
    pub accel: f32,
    /// Kleinstes `normal.y`, das noch als Boden gilt (Kosinus des
    /// Hanglimits). Steilere Flächen sind Wände.
    pub max_slope_cos: f32,
    /// Bodenhaftung: so weit wird ein Gehender nach dem Gleiten nach unten
    /// gesetzt (Meter).
    pub snap: f32,
    /// Fallbeschleunigung (m/s²).
    pub gravity: f32,
    /// Höchste Fallgeschwindigkeit (m/s).
    pub max_fall: f32,
    /// Abstand, den die Kapsel zu allen Flächen hält (Meter).
    pub skin: f32,
    /// Unter dieser Höhe des Fußes geht es zurück auf
    /// [`WalkState::last_safe`] (Meter, Welt).
    pub void_y: f32,
}

impl Default for WalkConfig {
    fn default() -> Self {
        Self {
            speed: 1.5,
            run_speed: 3.0,
            accel: 12.0,
            max_slope_cos: std::f32::consts::FRAC_1_SQRT_2,
            snap: 0.10,
            gravity: 9.81,
            max_fall: 20.0,
            skin: 0.01,
            void_y: -8.0,
        }
    }
}

/// Zustand des Fußgängers zwischen zwei Schritten.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkState {
    /// Unterkante der Kapsel **einschließlich Haut** (Meter, Welt). Auf ebenem
    /// Boden liegt sie auf der Bodenhöhe.
    pub foot: Vec3,
    /// Am Boden: waagerechter Vektor, Länge = Tempo **entlang der Fläche**. In
    /// der Luft: echte Geschwindigkeit in drei Achsen.
    pub velocity: Vec3,
    /// Normale des Bodens; `None` = in der Luft.
    pub ground: Option<Dir3>,
    /// Letzter Fußpunkt mit Boden, am Anfang der Startpunkt.
    pub last_safe: Vec3,
}

impl WalkState {
    /// Steht still bei `foot`. Ob dort Boden ist, klärt der erste Schritt.
    pub fn at(foot: Vec3) -> Self {
        Self {
            foot,
            velocity: Vec3::ZERO,
            ground: None,
            last_safe: foot,
        }
    }
}

/// Eingabe eines Schritts, ohne Tasten.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkInput {
    /// Wunschrichtung waagerecht in Weltachsen. Länger als 1 zählt wie 1, nicht
    /// endliche Werte wie null.
    pub wish: Vec3,
    /// Rennen statt gehen.
    pub run: bool,
}

/// Was ein Schritt ergeben hat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkReport {
    /// Steht am Ende des Schritts auf begehbarem Boden.
    pub grounded: bool,
    /// Zahl der Flächen, die das Gleiten gelenkt haben.
    pub hits: u32,
    /// Aus der Welt gefallen und auf [`WalkState::last_safe`] zurückgesetzt.
    pub reset: bool,
}

/// Form des Spielers: Kapsel, mit Haut 0,6 m breit und 1,75 m hoch. Einmal
/// anlegen und aufheben.
pub fn player_shape() -> Collider {
    Collider::capsule(RADIUS, LENGTH)
}

/// Wunschrichtung aus dem Blickwinkel: `yaw_deg` 0 = −Z, positiv nach links;
/// `forward` und `right` je −1 bis 1. Schräg ist nicht schneller als gerade.
pub fn wish_from_yaw(yaw_deg: f32, forward: f32, right: f32) -> Vec3 {
    let (sin, cos) = yaw_deg.to_radians().sin_cos();
    let ahead = Vec3::new(-sin, 0.0, -cos);
    let side = Vec3::new(cos, 0.0, -sin);
    (ahead * forward + side * right).clamp_length_max(1.0)
}

/// Legt einen waagerechten Vektor auf die Fläche mit der Normalen `normal`:
/// gleiche Richtung im Grundriss, gleicher Betrag.
fn along_surface(flat: Vec3, normal: Dir3) -> Vec3 {
    let rise = -(normal.x * flat.x + normal.z * flat.z) / normal.y;
    flat.with_y(rise).normalize_or_zero() * flat.length()
}

/// Umkehrung von [`along_surface`]: waagerechte Richtung, gleicher Betrag. Ohne
/// waagerechten Anteil null.
fn surface_speed(slid: Vec3) -> Vec3 {
    let flat = slid.with_y(0.0);
    if flat.length() < 1e-6 {
        return Vec3::ZERO;
    }
    flat.normalize() * slid.length()
}

/// Ein Schritt von `dt`. `shape` ist [`player_shape`].
///
/// Ohne Eingabe und Tempo bleibt ein Stehender ohne Abfrage genau, wo er ist –
/// auch auf einer Schräge. Das spart Rechenzeit. Wird unter ihm der Boden
/// entfernt oder ein Kollider in ihn hineingesetzt, merkt er es deshalb erst,
/// wenn er losgeht.
pub fn walk_step(
    mas: &MoveAndSlide,
    shape: &Collider,
    state: &mut WalkState,
    input: WalkInput,
    dt: Duration,
    cfg: &WalkConfig,
) -> WalkReport {
    let secs = dt.as_secs_f32();
    let filter = SpatialQueryFilter::default();

    // Waagerechtes Tempo zum Wunsch führen.
    let speed = if input.run { cfg.run_speed } else { cfg.speed };
    // Ein einziges NaN bliebe sonst für immer im Tempo.
    let wish = if input.wish.is_finite() {
        input.wish.with_y(0.0).clamp_length_max(1.0)
    } else {
        Vec3::ZERO
    };
    let target = wish * speed;
    let flat = state
        .velocity
        .with_y(0.0)
        .move_towards(target, cfg.accel * secs);
    let before = state.ground;
    if before.is_some() && target == Vec3::ZERO && flat == Vec3::ZERO {
        state.velocity = Vec3::ZERO;
        return WalkReport {
            grounded: true,
            ..default()
        };
    }

    // Gleiten.
    let v_in = match before {
        Some(normal) => along_surface(flat, normal),
        None => flat.with_y((state.velocity.y - cfg.gravity * secs).max(-cfg.max_fall)),
    };
    let config = MoveAndSlideConfig {
        skin_width: cfg.skin,
        // Nur Vorsorge: Den Boden findet Avian sonst als Kontakt.
        planes: before.into_iter().collect(),
        // Avian ersetzt sonst eine Fläche durch eine ähnliche, die stärker
        // bremst, ohne zu fragen. Das Weglassen unten griffe dann nicht.
        plane_similarity_dot_threshold: 1.0,
        ..default()
    };
    let to_center = Vec3::Y * (LENGTH / 2.0 + RADIUS + cfg.skin);
    let seam_cos = SEAM_DEGREES.to_radians().cos();
    let mut first: Option<Dir3> = None;
    let mut hits = 0;
    let slid = mas.move_and_slide(
        shape,
        state.foot + to_center,
        Quat::IDENTITY,
        v_in,
        dt,
        &config,
        &filter,
        |hit| {
            let touched = *first.get_or_insert(*hit.normal);
            if hits > 0 && touched.dot(**hit.normal) >= seam_cos {
                return MoveAndSlideHitResponse::Ignore;
            }
            hits += 1;
            // Am Boden wirkt eine zu steile Fläche wie eine senkrechte Wand:
            // Eine schräge Unterseite drückt nicht in den Boden, eine Kante
            // hebt nicht an. Flache Decken bleiben, wie sie sind.
            if before.is_some() && hit.normal.y < cfg.max_slope_cos {
                let wall = hit.normal.with_y(0.0);
                if wall.length() > WALL_MIN_FLAT
                    && let Ok(wall) = Dir3::new(wall)
                {
                    *hit.normal = wall;
                }
            }
            MoveAndSlideHitResponse::Accept
        },
    );
    let pv = slid.projected_velocity;
    let mut center = slid.position;

    // Boden suchen. Gehende haften, Fallende landen erst, wenn sie aufliegen.
    // Die Richtung von `pv` zählt nicht: Wer im Fallen gegen eine Schräge
    // läuft, gleitet aufwärts und liegt trotzdem auf.
    let reach = if before.is_some() {
        cfg.snap
    } else {
        LANDING_REACH
    };
    state.ground = mas
        .cast_move(
            shape,
            center,
            Quat::IDENTITY,
            Vec3::NEG_Y * reach,
            cfg.skin,
            &filter,
        )
        .filter(|hit| hit.normal1.y >= cfg.max_slope_cos)
        .and_then(|hit| {
            let normal = Dir3::new(hit.normal1).ok()?;
            center.y -= hit.distance;
            Some(normal)
        });
    state.foot = center - to_center;

    let pv_flat = pv.with_y(0.0);
    state.velocity = match (before, state.ground) {
        // Die Obergrenze ist nur Vorsorge, Gleiten macht nie schneller.
        (Some(_), Some(_)) => surface_speed(pv).clamp_length_max(v_in.length()),
        // `pv` enthält noch die Fallgeschwindigkeit; sie darf nicht in die
        // Schräge gehen.
        (None, Some(_)) => pv_flat.clamp_length_max(v_in.with_y(0.0).length()),
        // Der Fall beginnt bei null.
        (Some(_), None) => pv_flat,
        // Wer zwischen Kante und Wand aufliegt, sammelt so keine
        // Fallgeschwindigkeit an. Aufwärts geht es nie: Springen gibt es nicht.
        (None, None) => pv.with_y(pv.y.min(0.0)),
    };

    let mut reset = false;
    if state.ground.is_some() {
        state.last_safe = state.foot;
    } else if state.foot.y < cfg.void_y {
        warn!(
            "Spieler unter {} m gefallen, zurück nach {}",
            cfg.void_y, state.last_safe
        );
        state.foot = state.last_safe;
        state.velocity = Vec3::ZERO;
        reset = true;
    }
    WalkReport {
        grounded: state.ground.is_some(),
        hits,
        reset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CityPhysicsPlugin, static_compound, static_cuboid, static_ramp};
    use avian3d::prelude::{RigidBody, SpatialQuery};
    use bevy::ecs::system::SystemState;
    use bevy::time::TimeUpdateStrategy;

    const HZ: f32 = 64.0;
    const MM: f32 = 0.001;
    /// Steigung der Treppenrampen: 1,5 m auf 2,475 m.
    const RISE: f32 = 1.5 / 2.475;

    type Part = (Collider, Transform);

    fn step_time() -> Duration {
        Duration::from_secs_f32(1.0 / HZ)
    }

    fn cube(min: [f32; 3], max: [f32; 3]) -> Part {
        static_cuboid(min.into(), max.into())
    }

    /// Statische Welt ohne Fenster und der Zugriff für [`walk_step`].
    struct World {
        app: App,
        query: SystemState<MoveAndSlide<'static, 'static>>,
        shape: Collider,
        cfg: WalkConfig,
    }

    impl World {
        /// Je Eintrag ein Körper aus Teilen. Wartet, bis ein Strahl bei
        /// `probe` den Boden trifft.
        fn new(bodies: Vec<Vec<Part>>, probe: Vec3) -> Self {
            let mut app = App::new();
            app.add_plugins((
                MinimalPlugins,
                TransformPlugin,
                bevy::asset::AssetPlugin::default(),
                bevy::mesh::MeshPlugin,
                CityPhysicsPlugin,
            ))
            .insert_resource(TimeUpdateStrategy::ManualDuration(step_time()));
            app.finish();
            app.cleanup();
            for parts in bodies {
                app.world_mut().spawn((
                    RigidBody::Static,
                    static_compound(parts),
                    Transform::IDENTITY,
                ));
            }
            let mut ray = SystemState::<SpatialQuery>::new(app.world_mut());
            let ready = (1..=5).find(|_| {
                app.update();
                ray.get(app.world())
                    .unwrap()
                    .cast_ray(
                        probe + Vec3::Y,
                        Dir3::NEG_Y,
                        2.0,
                        true,
                        &SpatialQueryFilter::default(),
                    )
                    .is_some()
            });
            let frames = ready.expect("Kollider-Baum nach 5 Frames leer");
            eprintln!("Kollider nach {frames} Frames da");
            let query = SystemState::new(app.world_mut());
            Self {
                app,
                query,
                shape: player_shape(),
                cfg: WalkConfig::default(),
            }
        }

        fn step(&mut self, state: &mut WalkState, wish: Vec3, run: bool) -> WalkReport {
            let mas = self.query.get(self.app.world()).unwrap();
            let input = WalkInput { wish, run };
            walk_step(&mas, &self.shape, state, input, step_time(), &self.cfg)
        }

        /// Stellt den Spieler knapp über `foot` ab, bis er steht.
        fn stand(&mut self, foot: Vec3) -> WalkState {
            let mut state = WalkState::at(foot + Vec3::Y * 0.06);
            for _ in 0..64 {
                if self.step(&mut state, Vec3::ZERO, false).grounded {
                    return state;
                }
            }
            panic!("kein Boden unter {foot}: {state:?}");
        }
    }

    /// Tempo aus dem zurückgelegten Weg, nicht aus dem Zustand.
    fn covered(from: Vec3, to: Vec3) -> f32 {
        (to - from).length() * HZ
    }

    /// Treppenhaus von Haus B aus `mini`, Erdgeschoss und Boden des ersten
    /// Stocks (Snapshots `mini_boxes` und `mini_colliders`): Lauf 1 bei
    /// x = 33,3 an der Wand, Podest auf 1,5 m, Lauf 2 bei x = 32,1. Unter der
    /// Treppe ist Boden, unter Lauf 2 also ein Keil.
    fn stairwell() -> World {
        let ground = vec![
            cube([22.0, -0.1, -12.0], [30.0, 0.0, 0.0]),
            cube([30.0, -0.1, -12.0], [34.0, 0.0, 0.0]),
            cube([29.9, -0.1, -12.0], [30.1, 2.9, 0.0]),
            cube([33.9, -0.1, -12.0], [34.1, 2.9, 0.0]),
            cube([21.9, -0.1, -12.1], [31.5, 2.9, -11.9]),
            cube([31.5, 2.1, -12.1], [32.5, 2.9, -11.9]),
            cube([32.5, -0.1, -12.1], [42.1, 2.9, -11.9]),
            cube([26.5, -0.1, -0.1], [31.5, 2.9, 0.1]),
            cube([31.5, 2.1, -0.1], [32.5, 2.9, 0.1]),
            cube([32.5, -0.1, -0.1], [42.1, 2.9, 0.1]),
            cube([31.5, 1.3, -5.5], [33.9, 1.5, -4.3]),
            static_ramp(
                Vec3::new(33.3, 0.0, -7.975),
                Vec3::new(33.3, 1.5, -5.5),
                1.2,
                0.2,
            ),
            static_ramp(
                Vec3::new(32.1, 1.5, -5.225),
                Vec3::new(32.1, 3.0, -7.7),
                1.2,
                0.2,
            ),
        ];
        let first = vec![
            cube([30.0, 2.9, -12.0], [34.0, 3.0, -7.7]),
            cube([30.0, 2.9, -7.7], [31.5, 3.0, -4.3]),
            cube([30.0, 2.9, -4.3], [34.0, 3.0, 0.0]),
            cube([29.9, 2.9, -12.0], [30.1, 5.9, 0.0]),
            cube([33.9, 2.9, -12.0], [34.1, 5.9, 0.0]),
            cube([21.9, 2.9, -12.1], [42.1, 5.9, -11.9]),
        ];
        World::new(vec![ground, first], Vec3::new(33.3, 0.0, -9.5))
    }

    /// Boden und eine 5 m hohe Rampe, steiler als das Hanglimit. Sie steigt ab
    /// z = 0 nach −Z.
    fn steep_ramp(degrees: f32) -> World {
        let depth = 5.0 / degrees.to_radians().tan();
        let parts = vec![
            cube([-15.0, -0.1, -9.0], [15.0, 0.0, 5.0]),
            static_ramp(Vec3::ZERO, Vec3::new(0.0, 5.0, -depth), 28.0, 0.2),
        ];
        World::new(vec![parts], Vec3::new(0.0, 0.0, 3.0))
    }

    /// Hin und zurück ändert nichts, für jede begehbare Neigung und Richtung.
    #[test]
    fn flaeche_hin_und_zurueck() {
        for slope in 0..=45 {
            let (sin, cos) = (slope as f32).to_radians().sin_cos();
            for turn in (0..360).step_by(15) {
                let (s, c) = (turn as f32).to_radians().sin_cos();
                let normal = Dir3::new(Vec3::new(sin * c, cos, sin * s)).unwrap();
                let v = Vec3::new(3.0, 0.0, 0.0);
                let on = along_surface(v, normal);
                assert!((on.length() - 3.0).abs() <= 1e-5, "{slope}° {turn}° {on}");
                assert!(on.dot(*normal).abs() <= 1e-5, "{slope}° {turn}° {on}");
                assert!((surface_speed(on) - v).length() <= 1e-5, "{slope}° {turn}°");
            }
        }
        assert_eq!(along_surface(Vec3::ZERO, Dir3::Y), Vec3::ZERO);
        assert_eq!(surface_speed(Vec3::Y * 4.0), Vec3::ZERO);
    }

    #[test]
    fn wunschrichtung_aus_dem_blick() {
        let near = |a: Vec3, b: Vec3| assert!((a - b).length() < 1e-6, "{a} statt {b}");
        near(wish_from_yaw(0.0, 1.0, 0.0), Vec3::NEG_Z);
        near(wish_from_yaw(0.0, 0.0, 1.0), Vec3::X);
        near(wish_from_yaw(90.0, 1.0, 0.0), Vec3::NEG_X);
        near(wish_from_yaw(90.0, 0.0, 1.0), Vec3::NEG_Z);
        assert!((wish_from_yaw(30.0, 1.0, 1.0).length() - 1.0).abs() < 1e-6);
    }

    /// Treppe von `mini` hoch und runter, gehend und rennend: nie in der Luft,
    /// volles Tempo auf beiden Läufen, Fuß am Ende auf Bodenhöhe.
    #[test]
    fn sonde_rampe() {
        let mut world = stairwell();
        // Grundriss-Wegpunkte (x, z) von unten nach oben.
        let up = [(33.3, -9.5), (33.3, -4.9), (32.1, -4.9), (32.1, -9.5)];
        let mut down = up;
        down.reverse();
        for (path, start_y, end_y) in [(up, 0.0, 3.0), (down, 3.0, 0.0)] {
            for run in [false, true] {
                let speed = if run { 3.0 } else { 1.5 };
                let mut state = world.stand(Vec3::new(path[0].0, start_y, path[0].1));
                assert!((state.foot.y - start_y).abs() <= MM, "{}", state.foot);
                let (mut steps, mut slowest, mut fastest) = (0, f32::MAX, 0.0_f32);
                for &(x, z) in &path[1..] {
                    loop {
                        let way = Vec3::new(x - state.foot.x, 0.0, z - state.foot.z);
                        if way.length() < 0.1 {
                            break;
                        }
                        let from = state.foot;
                        let report = world.step(&mut state, way.normalize(), run);
                        steps += 1;
                        assert!(steps < 1000, "kommt nicht an: {state:?}");
                        assert!(report.grounded, "in der Luft: {state:?}");
                        // Mitten auf einem Lauf, 0,3 m von Fuß und Kopf.
                        let on_flight = |z: f32| (-7.4..-5.8).contains(&z);
                        if on_flight(from.z) && on_flight(state.foot.z) {
                            let v = covered(from, state.foot);
                            (slowest, fastest) = (slowest.min(v), fastest.max(v));
                        }
                    }
                }
                eprintln!(
                    "Treppe {start_y} → {end_y}, Tempo {speed}: {steps} Schritte, \
                     auf den Läufen {slowest:.4}..{fastest:.4} m/s, Fuß {:.5}",
                    state.foot.y
                );
                assert!((state.foot.y - end_y).abs() <= 15.0 * MM, "{}", state.foot);
                assert!(slowest >= speed * 0.99, "{slowest}");
                assert!(fastest <= speed * 1.01, "{fastest}");
            }
        }
    }

    /// Rampe mit der Neigung der Treppen, 10 m lang und 12 m breit, steigend
    /// nach −Z: hoch, runter, quer und schräg dasselbe Tempo in jedem Schritt.
    ///
    /// Der Weg eines einzelnen Schritts schwankt um einige Zehntel Millimeter,
    /// weil Avians Abstände auf der gedrehten Fläche so genau sind; das gleicht
    /// sich aus. Deshalb gilt je Schritt 1 % oder 0,5 mm, über alle 0,2 %.
    #[test]
    fn tempo_bleibt_auf_der_rampe() {
        let run_z = 10.0 / (1.0 + RISE * RISE).sqrt();
        let ramp = static_ramp(Vec3::ZERO, Vec3::new(0.0, run_z * RISE, -run_z), 12.0, 0.2);
        let mut world = World::new(vec![vec![ramp]], Vec3::new(0.0, 0.5 * RISE, -0.5));
        for run in [false, true] {
            let speed = if run { 3.0 } else { 1.5 };
            for (name, x, z, wish) in [
                ("hoch", 0.0, -1.5, Vec3::NEG_Z),
                ("runter", 0.0, -7.5, Vec3::Z),
                ("quer", -4.0, -4.0, Vec3::X),
                ("schräg", -3.0, -2.0, Vec3::new(1.0, 0.0, -1.0).normalize()),
            ] {
                let mut state = world.stand(Vec3::new(x, -z * RISE, z));
                for _ in 0..20 {
                    world.step(&mut state, wish, run);
                }
                let (mut worst, mut path, mut hits) = (0.0_f32, 0.0, 0);
                let start = state.foot;
                let stride = speed / HZ;
                for i in 0..100 {
                    let from = state.foot;
                    let report = world.step(&mut state, wish, run);
                    assert!(report.grounded, "{name} Schritt {i}: {state:?}");
                    hits += report.hits;
                    let way = (state.foot - from).length();
                    worst = worst.max((way - stride).abs());
                    path += way;
                    let kept = state.velocity.length();
                    assert!((kept - speed).abs() <= speed * 0.01, "{name} {i}: {kept}");
                }
                let gone = state.foot - start;
                let mean = path / 100.0 * HZ;
                eprintln!(
                    "{name} {speed}: im Mittel {mean:.4} m/s, je Schritt ±{:.3} mm, \
                     {hits} Treffer, {gone}",
                    worst / MM
                );
                assert!(worst <= (stride * 0.01).max(0.5 * MM), "{name}: {worst}");
                assert!((mean - speed).abs() <= speed * 0.002, "{name}: {mean}");
                // Die Richtung im Grundriss bleibt; der Fuß bleibt auf der Fläche.
                let plan = gone.with_y(0.0);
                assert!(plan.normalize().dot(wish) > 0.9999, "{name}: {gone}");
                assert!((gone.y + gone.z * RISE).abs() <= MM, "{name}: {gone}");
            }
        }
    }

    /// Bündige Platten, teils im selben Verbund, teils in zwei Körpern: gerade,
    /// schräg und genau auf der Fuge ohne Ruck und auf Bodenhöhe.
    #[test]
    fn naht_boden() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..8 {
            let x = i as f32;
            a.push(cube([x, -0.1, -4.0], [x + 1.0, 0.0, 0.0]));
            b.push(cube([x, -0.1, 0.0], [x + 1.0, 0.0, 4.0]));
        }
        let mut world = World::new(vec![a, b], Vec3::new(0.5, 0.0, 1.0));
        for run in [false, true] {
            let speed = if run { 3.0 } else { 1.5 };
            for (x, z, wish) in [
                (0.5, 1.3, Vec3::X),
                (0.5, 0.0, Vec3::X),
                (3.0, 3.5, Vec3::NEG_Z),
                (0.5, 2.5, Vec3::new(0.8, 0.0, -0.6)),
                (0.5, 0.3, Vec3::new(0.995, 0.0, -0.0998)),
            ] {
                let mut state = world.stand(Vec3::new(x, 0.0, z));
                let mut off = 0.0_f32;
                for i in 0..120 {
                    let from = state.foot;
                    let report = world.step(&mut state, wish, run);
                    assert!(report.grounded, "Schritt {i}: {state:?}");
                    off = off.max(state.foot.y.abs());
                    if i >= 16 {
                        let v = covered(from, state.foot);
                        assert!((v - speed).abs() <= speed * 0.01, "Schritt {i}: {v}");
                    }
                }
                eprintln!(
                    "Fugen ab ({x}, {z}), Tempo {speed}: Höhe ±{:.3} mm",
                    off / MM
                );
                assert!(off <= 15.0 * MM, "{off}");
            }
        }
    }

    /// Eine Wand aus bündigen und sich überlappenden Teilen, dagegen gedrückt
    /// entlanglaufen, von fast entlang bis fast senkrecht: an keiner Fuge ein
    /// Halt. Es zählt das Mittel und die schlechteste halbe Sekunde, denn wer
    /// hängt, zittert vor und zurück.
    #[test]
    fn naht_wand() {
        // Zwei Räume mit eigener Wand auf derselben Linie: Sie überlappen um
        // 0,2 m, wie in `mini`.
        let parts = vec![
            cube([0.0, -0.1, 0.0], [20.0, 0.0, 4.0]),
            cube([-0.1, -0.1, -0.2], [2.0, 2.9, 0.0]),
            cube([2.0, -0.1, -0.2], [5.0, 2.9, 0.0]),
            cube([5.0, -0.1, -0.2], [8.1, 2.9, 0.0]),
            cube([7.9, -0.1, -0.2], [20.1, 2.9, 0.0]),
        ];
        let mut world = World::new(vec![parts], Vec3::new(0.5, 0.0, 1.0));
        let mut stops = Vec::new();
        for run in [false, true] {
            let speed = if run { 3.0 } else { 1.5 };
            for degrees in [10.0_f32, 30.0, 45.0, 60.0, 75.0, 80.0, 85.0, 87.0, 89.0] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                // An der Wand bleibt vom Wunsch der Anteil entlang.
                let along = speed * cos;
                for (x, dir) in [(0.6, 1.0), (10.0, -1.0)] {
                    let mut state = world.stand(Vec3::new(x, 0.0, 0.32));
                    let wish = Vec3::new(dir * cos, 0.0, -sin);
                    for _ in 0..64 {
                        world.step(&mut state, wish, run);
                    }
                    let start = state.foot;
                    let steps = (7.0 / along * HZ) as usize;
                    let (mut track, mut off) = (vec![start.x], 0.0_f32);
                    for i in 0..steps {
                        let report = world.step(&mut state, wish, run);
                        assert!(report.grounded, "Schritt {i}: {state:?}");
                        off = off.max(state.foot.y.abs());
                        track.push(state.foot.x);
                    }
                    let slowest = track
                        .windows(33)
                        .map(|w| (w[32] - w[0]) * dir * HZ / 32.0 / along)
                        .fold(f32::MAX, f32::min);
                    let mean = (state.foot.x - start.x) * dir * HZ / steps as f32 / along;
                    let line = format!(
                        "Wand {degrees}° × {dir}, Tempo {speed}: im Mittel {:.1} %, \
                         in 0,5 s mindestens {:.1} % von {along:.3} m/s, bis x = {:.2}",
                        mean * 100.0,
                        slowest * 100.0,
                        state.foot.x
                    );
                    eprintln!("{line}, Höhe ±{:.3} mm", off / MM);
                    assert!(off <= 15.0 * MM, "{off}");
                    if mean < 0.98 || slowest < 0.25 {
                        stops.push(line);
                    }
                }
            }
        }
        assert!(stops.is_empty(), "hängt an der Fuge: {stops:#?}");
    }

    /// Eine Rampe von 60° oder 75° ist vom Boden aus eine Wand: dagegen und
    /// schräg daran entlang, der Fuß bleibt unten und geerdet.
    #[test]
    fn steile_rampe_ist_wand() {
        for slope in [60.0_f32, 75.0] {
            let mut world = steep_ramp(slope);
            for run in [false, true] {
                for degrees in [0.0_f32, 30.0, 60.0, 80.0] {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    let mut state = world.stand(Vec3::new(-6.0, 0.0, 1.0));
                    for i in 0..256 {
                        let report = world.step(&mut state, Vec3::new(sin, 0.0, -cos), run);
                        assert!(report.grounded, "{slope}° {degrees}° {i}: {state:?}");
                        assert!(state.foot.y.abs() <= MM, "{slope}° {degrees}°: {state:?}");
                    }
                    // Der Anteil entlang der Rampe bleibt.
                    let want = if run { 3.0 } else { 1.5 } * sin * 3.8;
                    assert!(
                        state.foot.x + 6.0 >= want - MM,
                        "{slope}° {degrees}°: {state:?}"
                    );
                }
            }
        }
    }

    /// Zu langer Wunsch macht nicht schneller, ein kaputter hält nur an.
    #[test]
    fn wunsch_wird_begrenzt() {
        let floor = cube([-5.0, -0.1, -5.0], [5.0, 0.0, 5.0]);
        let mut world = World::new(vec![vec![floor]], Vec3::ZERO);
        let mut state = world.stand(Vec3::ZERO);
        for _ in 0..32 {
            world.step(&mut state, Vec3::X * 2.0, false);
        }
        let v = state.velocity.length();
        assert!((v - 1.5).abs() <= 1e-4, "{v}");
        for bad in [f32::NAN, f32::INFINITY] {
            for _ in 0..16 {
                world.step(&mut state, Vec3::new(bad, 0.0, 0.0), false);
            }
            assert_eq!(state.velocity, Vec3::ZERO, "{bad}");
            for _ in 0..16 {
                world.step(&mut state, Vec3::NEG_X, false);
            }
            assert!((state.velocity.x + 1.5).abs() <= 1e-4, "{bad}: {state:?}");
        }
    }

    /// Unter Lauf 2 läuft die Decke spitz auf den Boden zu. Hinein, darin
    /// schräg drücken und rückwärts wieder heraus; der Fuß bleibt am Boden.
    #[test]
    fn keil_unter_rampe() {
        let mut world = stairwell();
        for run in [false, true] {
            for (x, z, push) in [
                (32.1, -9.0, Vec3::Z),
                (32.1, -9.0, Vec3::new(0.1, 0.0, 0.995)),
                // Von der offenen Seite unter den Lauf.
                (31.0, -6.3, Vec3::X),
                (31.0, -7.0, Vec3::new(0.8, 0.0, 0.6)),
            ] {
                let mut state = world.stand(Vec3::new(x, 0.0, z));
                let start = state.foot;
                let mut off = 0.0_f32;
                let mut go = |state: &mut WalkState, wish: Vec3, steps: usize| {
                    for i in 0..steps {
                        let report = world.step(state, wish, run);
                        assert!(report.grounded, "Schritt {i}: {state:?}");
                        off = off.max(state.foot.y.abs());
                    }
                };
                go(&mut state, push, 192);
                let deep = state.foot;
                // Rennend halb so lang: Der Weg endet unter dem Lauf.
                let push = if run { 32 } else { 64 };
                go(&mut state, Vec3::new(0.7, 0.0, 0.7), push);
                go(&mut state, Vec3::new(-0.7, 0.0, 0.7), push);
                let stuck = state.foot;
                // Heraus: weg vom Scheitel, 1 m weit.
                go(&mut state, Vec3::NEG_Z, 64);
                let out = state.foot;
                eprintln!(
                    "Keil ab {start}, Tempo {run}: hinein {deep}, gedrückt {stuck}, \
                     heraus {out}, Höhe ±{:.3} mm",
                    off / MM
                );
                assert!(off <= 15.0 * MM, "{off}");
                let want = if run { 2.3 } else { 1.2 };
                assert!(stuck.z - out.z >= want, "{stuck} → {out}");
            }
        }
    }
}
