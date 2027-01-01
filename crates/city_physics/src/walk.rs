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
//! **In der Luft** gibt es kein Hanglimit: Wer an einer zu steilen Fläche
//! aufliegt, gleitet daran ab. Zwischen Kante und Wand geht das nicht. Damit der
//! Spieler dort nicht festsitzt, behält ein Aufliegender sein waagerechtes Tempo,
//! aber nur unterhalb des letzten sicheren Punkts. Sonst liefe er so jede steile
//! Fläche hinauf.
//!
//! **Kanten:** Eine eigene Stufenlogik gibt es nicht. Die Halbkugel rollt über
//! Kanten, solange die Normale dort innerhalb des Hanglimits liegt; rechnerisch
//! sind das 88 mm. Drückt man dagegen, hebt das Auflösen des Eindringens die
//! Kapsel um einige Millimeter, und die Suche nach unten trifft die Kante statt
//! den Boden: Der Spieler gilt dann kurz als „in der Luft“. Bis 85 mm kommt er
//! immer hinauf, darüber hängt es davon ab, wie seine Schritte zur Kante liegen,
//! und über 100 mm nie.
//!
//! **Fugen:** An der Fuge zweier bündiger Wandteile meldet Avian die Kante des
//! Nachbarteils als eigene, schräge Fläche. Zusammen mit der Wand ergäbe das ein
//! V, in dem man hängen bliebe. [`walk_step`] lässt deshalb Flächen weg, die fast
//! wie die zuerst berührte stehen (`SEAM_DEGREES`). Dasselbe gilt am Kopf einer
//! Rampe: Wer dort an der Wand entlang drückt, bekommt die Kante des Podests
//! gemeldet, bis zu 14,6° steiler als die Rampe und damit knapp über dem
//! Hanglimit. Auch Flächen fast wie der Boden fallen deshalb weg.
//!
//! **Wände auf Schrägen:** Eine zu steile Fläche wirkt wie eine Wand senkrecht
//! auf dem *Boden*, nicht senkrecht in der Welt. Unter der Treppe streift der
//! Kopf die Unterkante des Laufs darüber. Stünde die Wand dort lotrecht, führte
//! der Weg auf der Rampe weiter in die Kante hinein, und man säße fest.
//!
//! **Anliegende Wände:** Avian sucht je Schritt nur um die Haut weiter, als der Weg
//! lang ist. Trifft der Weg eine Wand schräg, reicht das nicht: Wer schon anliegt,
//! wird erst ab einem gewissen Tempo gebremst, in einer Ecke von 40° ab 1,2 m/s.
//! [`walk_step`] nimmt deshalb vor dem Gleiten heraus, was in anliegende Wände geht.
//! Zwei Wände, die sich fast gegenüberstehen, sind dabei ein Gang und keine Ecke
//! (`GAP_DEGREES`), sonst hielte der Eingang eines Gangs, der genau so breit ist
//! wie der Spieler.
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
/// Anteil einer Normalen entlang des Bodens, ab dem eine zu steile Fläche als
/// Wand gilt und nicht als Decke gleich über dem Boden.
const WALL_MIN_FLAT: f32 = 0.1;
/// So weit unter dem Fuß sucht ein Fallender nach Boden (Meter).
const LANDING_REACH: f32 = 0.02;
/// Flächen, die um weniger als diesen Winkel von der zuerst berührten abweichen,
/// zählen nicht. Avian sucht Kontakte bis zur doppelten Haut; an einer Fuge
/// steht die Normale dann höchstens acos(0,30 / 0,31) = 14,6° schief.
const SEAM_DEGREES: f32 = 15.5;
/// So weit über die Haut hinaus gilt eine Wand als anliegend (Meter).
const TOUCH: f32 = 0.001;
/// Stehen sich zwei anliegende Wände bis auf diesen Winkel gegenüber, sind sie ein
/// Gang und keine Ecke. Am Eingang eines Gangs, der genau so breit ist wie der
/// Spieler, stehen die Kanten höchstens 2 · acos(0,3 / 0,301) = 9,4° schief.
const GAP_DEGREES: f32 = 10.0;
/// Kürzere Wege als dieser zählen nicht als Steckenbleiben (Meter).
const STUCK_WAY: f32 = 0.001;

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
            speed: 1.875,
            run_speed: 3.75,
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
    /// Zahl der Treffer, die den Weg gelenkt haben. Dieselbe Fläche kann mehrfach
    /// zählen: als anliegende Wand und in jedem Durchlauf des Gleitens.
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

/// Wie eine zu steile Fläche am Boden wirkt: als Wand senkrecht auf dem Boden.
/// Eine schräge Unterseite drückt so nicht hinein, eine Kante hebt nicht an. Quer
/// zur Bodennormalen, nicht quer zu Y: Auf einer Rampe steigt der Weg, und eine
/// nur senkrechte Wand ließe ihn weiter in eine schräge Kante laufen. Flächen
/// fast parallel zum Boden bleiben, wie sie sind.
fn as_wall(normal: Dir3, ground: Dir3) -> Dir3 {
    let wall = normal.reject_from_normalized(*ground);
    if wall.length() > WALL_MIN_FLAT {
        Dir3::new(wall).unwrap_or(normal)
    } else {
        normal
    }
}

/// Weichen zwei Normalen so wenig ab, dass sie an einer Fuge dieselbe Fläche sind?
fn same_face(a: Dir3, b: Dir3) -> bool {
    a.dot(*b) >= SEAM_DEGREES.to_radians().cos()
}

/// Nimmt aus dem Tempo `wanted` heraus, was in Wände geht, an denen ein Stehender
/// schon anliegt, und zählt sie.
///
/// Avian sucht nur um die Haut weiter, als der Weg lang ist. Eine Wand, an der
/// man schräg anliegt, sieht es deshalb erst ab einem gewissen Tempo; bis dahin
/// wüchse das Tempo in die Wand hinein.
fn slide_along_touching(
    mas: &MoveAndSlide,
    shape: &Collider,
    center: Vec3,
    wanted: Vec3,
    ground: Dir3,
    secs: f32,
    cfg: &WalkConfig,
) -> (Vec3, u32) {
    // Lücke bis zur Haut und Normale.
    let mut touched: Vec<(f32, Dir3)> = Vec::new();
    mas.intersections(
        shape,
        center,
        Quat::IDENTITY,
        cfg.skin + TOUCH,
        &SpatialQueryFilter::default(),
        |_, contact, normal| {
            if normal.y < cfg.max_slope_cos && !same_face(normal, ground) {
                touched.push(((-contact.penetration - cfg.skin).max(0.0), normal));
            }
            true
        },
    );
    // Fugen: Neben der nächsten Wand zählen Flächen nicht, die fast so stehen.
    let Some(&nearest) = touched.iter().min_by(|a, b| a.0.total_cmp(&b.0)) else {
        return (wanted, 0);
    };
    touched.retain(|wall| *wall == nearest || !same_face(wall.1, nearest.1));

    let walls: Vec<Dir3> = touched.iter().map(|w| as_wall(w.1, ground)).collect();
    // Gang: Die Kanten am Eingang drücken beide etwas zurück und hielten wie ein V.
    // Genau gegenüber gestellt, lassen sie den Weg hinein frei.
    let straight = |wall: Dir3| {
        let facing = |other: &&Dir3| wall.dot(***other) <= -GAP_DEGREES.to_radians().cos();
        let other = walls.iter().find(facing);
        other.map_or(wall, |o| Dir3::new(*wall - **o).unwrap_or(wall))
    };
    let mut planes = vec![ground];
    planes.extend(walls.iter().map(|wall| straight(*wall)));
    let hits = planes[1..].iter().filter(|p| p.dot(wanted) < 0.0).count();
    if hits == 0 {
        return (wanted, 0);
    }
    let along = MoveAndSlide::project_velocity(wanted, &planes);
    // Vom Rest so viel, wie die Lücken noch lassen: Ohne ihn bliebe eine Lücke
    // offen, in der der Fuß langsam wandert.
    let rest = wanted - along;
    let share = touched
        .iter()
        .map(|(gap, normal)| (*gap, -normal.dot(rest) * secs))
        .filter(|(_, closing)| *closing > 0.0)
        .map(|(gap, closing)| gap / closing)
        .fold(1.0, f32::min);
    (along + rest * share, hits as u32)
}

/// So viel zu tief steht die Kapsel im begehbaren Boden, senkrecht gemessen. Die
/// Suche nach unten trifft gedrehte Flächen nur auf 1 bis 2 mm genau. Bliebe der
/// Fuß in der Haut, schöbe ihn der nächste Schritt quer zur Schräge heraus, also
/// hangabwärts.
fn sunk_into_floor(mas: &MoveAndSlide, shape: &Collider, center: Vec3, cfg: &WalkConfig) -> f32 {
    let mut sunk = 0.0_f32;
    mas.intersections(
        shape,
        center,
        Quat::IDENTITY,
        cfg.skin,
        &SpatialQueryFilter::default(),
        |_, contact, normal| {
            if normal.y >= cfg.max_slope_cos {
                sunk = sunk.max((contact.penetration + cfg.skin) / normal.y);
            }
            true
        },
    );
    sunk
}

/// Schiebt den Spieler waagerecht um `by`, etwa vor einem Fahrzeug her. Wände halten ihn auf;
/// Tempo und Boden bleiben, wie sie sind.
pub fn shove(
    mas: &MoveAndSlide,
    shape: &Collider,
    state: &mut WalkState,
    by: Vec3,
    cfg: &WalkConfig,
) {
    let to_center = Vec3::Y * (LENGTH / 2.0 + RADIUS + cfg.skin);
    let config = MoveAndSlideConfig {
        skin_width: cfg.skin,
        ..default()
    };
    let second = Duration::from_secs(1);
    let moved = mas.move_and_slide(
        shape,
        state.foot + to_center,
        Quat::IDENTITY,
        by.with_y(0.0),
        second,
        &config,
        &SpatialQueryFilter::default(),
        |_| MoveAndSlideHitResponse::Accept,
    );
    let foot = moved.position - to_center;
    state.foot = foot.with_y(state.foot.y);
}

/// Ist dort Platz für ihn, ohne Boden und Decke?
pub fn fits(mas: &MoveAndSlide, shape: &Collider, foot: Vec3, cfg: &WalkConfig) -> bool {
    let center = foot + Vec3::Y * (LENGTH / 2.0 + RADIUS + cfg.skin);
    let mut free = true;
    mas.intersections(
        shape,
        center,
        Quat::IDENTITY,
        0.0,
        &SpatialQueryFilter::default(),
        |_, _, normal| {
            free &= normal.y.abs() >= cfg.max_slope_cos;
            free
        },
    );
    free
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
    let flat = state.velocity.with_y(0.0);
    let before = state.ground;
    // Am Boden auf der Fläche: Im Grundriss bekäme, wer unter einer Schräge oder
    // an einer Wand drückt, zu viel Tempo quer dazu.
    let on_floor = |v: Vec3| before.map_or(v, |normal| along_surface(v, normal));
    let wanted = on_floor(flat).move_towards(on_floor(target), cfg.accel * secs);
    let start_y = state.foot.y;
    if before.is_some() && target == Vec3::ZERO && wanted == Vec3::ZERO {
        state.velocity = Vec3::ZERO;
        return WalkReport {
            grounded: true,
            ..default()
        };
    }

    // Gleiten.
    let to_center = Vec3::Y * (LENGTH / 2.0 + RADIUS + cfg.skin);
    let mut hits = 0;
    let v_in = match before {
        Some(normal) => {
            let center = state.foot + to_center;
            let (v, walls) = slide_along_touching(mas, shape, center, wanted, normal, secs, cfg);
            hits = walls;
            v
        }
        None => wanted.with_y((state.velocity.y - cfg.gravity * secs).max(-cfg.max_fall)),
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
    let mut first: Option<Dir3> = None;
    let start = state.foot + to_center;
    let slid = mas.move_and_slide(
        shape,
        start,
        Quat::IDENTITY,
        v_in,
        dt,
        &config,
        &filter,
        |hit| {
            let steep = hit.normal.y < cfg.max_slope_cos;
            // Fast wie der Boden und doch zu steil: die Kante am Kopf einer
            // Rampe, über die der Boden gleich hinwegführt.
            if let Some(first) = first
                && (same_face(first, *hit.normal)
                    || steep && before.is_some_and(|ground| same_face(ground, *hit.normal)))
            {
                return MoveAndSlideHitResponse::Ignore;
            }
            first.get_or_insert(*hit.normal);
            hits += 1;
            if let Some(ground) = before
                && steep
            {
                *hit.normal = as_wall(*hit.normal, ground);
            }
            MoveAndSlideHitResponse::Accept
        },
    );
    let pv = slid.projected_velocity;
    let mut center = slid.position;
    // Steckt er tief in einem Körper, meldet Avian in jedem Durchlauf einen Treffer
    // ohne Weg und bleibt stehen, auch wenn noch Tempo übrig ist. Das geht dann in
    // keine berührte Fläche: Schritt machen und auflösen, was sich auflösen lässt.
    // Beim Gehen passiert das in Ecken unter `GAP_DEGREES`.
    let way = pv * secs;
    if before.is_some() && way.length() > STUCK_WAY && center.distance(start) < 0.1 * way.length() {
        center += way;
        center += mas.depenetrate(shape, center, Quat::IDENTITY, &(&config).into(), &filter);
    }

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
            let down = center - Vec3::Y * hit.distance;
            let sunk = sunk_into_floor(mas, shape, down, cfg);
            // Nie höher als vorher, dort war Platz.
            center.y = (down.y + sunk).min(center.y);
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
        // Fällt weniger als halb so tief wie frei: Er liegt auf. Aus einer
        // Klemme kommt er nur mit dem vollen waagerechten Tempo, denn die Kante
        // nimmt in jedem Schritt mehr weg, als ein Schritt Beschleunigen bringt.
        // Höher als der letzte sichere Punkt trägt ihn das nicht.
        (None, None)
            if state.foot.y - start_y > 0.5 * v_in.y * secs && state.foot.y < state.last_safe.y =>
        {
            wanted
        }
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

    /// Tempo des Spiels, gehend oder rennend (m/s).
    fn tempo(run: bool) -> f32 {
        let cfg = WalkConfig::default();
        if run { cfg.run_speed } else { cfg.speed }
    }

    /// Schritte vom Stand bis zum vollen Tempo.
    fn speed_up(run: bool) -> usize {
        (tempo(run) / WalkConfig::default().accel * HZ).round() as usize
    }

    /// Weg in einer Sekunde aus dem Stand (Meter).
    fn first_second(run: bool) -> f32 {
        let speed = tempo(run);
        speed - speed * speed / (2.0 * WalkConfig::default().accel)
    }

    /// Schritte für `way` Meter bei vollem Tempo.
    fn steps_for(way: f32, run: bool) -> usize {
        (way / tempo(run) * HZ).round() as usize
    }

    /// Tempo aus dem zurückgelegten Weg, nicht aus dem Zustand.
    fn covered(from: Vec3, to: Vec3) -> f32 {
        (to - from).length() * HZ
    }

    /// Treppenhaus von Haus B aus `mini`, Erdgeschoss und Boden des ersten
    /// Stocks (Snapshots `mini_boxes` und `mini_colliders`): Lauf 1 bei
    /// x = 33,3 an der Wand, Podest auf 1,5 m, Lauf 2 bei x = 32,1. Unter der
    /// Treppe ist Boden, unter Lauf 2 also ein Keil.
    ///
    /// Bewusst ohne die Wände, die seither um jede Treppe stehen: Die Tests hier
    /// brauchen die offenen Kanten.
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
                let speed = tempo(run);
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

    /// Beide Läufe hoch und runter mit gehaltener Taste, bis 60° neben der
    /// Achse und bis 0,3 m neben der Mitte: Der Kopf streift dabei die
    /// Seitenkante des anderen Laufs, und wer an der Wand entlang drückt, streift
    /// am Kopf der Rampe die Kante des Podests. Kein Halt; wer über die offene
    /// Seite hinausläuft, fällt.
    #[test]
    fn treppe_schief() {
        let mut world = stairwell();
        let mut stuck = Vec::new();
        let (mut runs, mut falls) = (0, 0);
        for (foot, head) in [
            (Vec3::new(33.3, 0.0, -7.975), Vec3::new(33.3, 1.5, -5.5)),
            (Vec3::new(32.1, 1.5, -5.225), Vec3::new(32.1, 3.0, -7.7)),
        ] {
            for (from, to) in [(foot, head), (head, foot)] {
                let ahead = (to - from).with_y(0.0).normalize();
                for offset in -6..=6 {
                    let offset = offset as f32 * 0.05;
                    let start = from + ahead * 0.1 + Vec3::X * offset + Vec3::Y * 0.1;
                    for degrees in [
                        -60.0_f32, -45.0, -30.0, -15.0, -10.0, -5.0, 0.0, 5.0, 10.0, 15.0, 30.0,
                        45.0, 60.0,
                    ] {
                        for run in [false, true] {
                            let wish = Quat::from_rotation_y(degrees.to_radians()) * ahead;
                            let mut state = world.stand(start);
                            let origin = state.foot;
                            let (mut best, mut since) = (0.0, 0);
                            runs += 1;
                            while best < 2.3 {
                                if !world.step(&mut state, wish, run).grounded {
                                    falls += 1;
                                    break;
                                }
                                let way = (state.foot - origin).dot(ahead);
                                if way > best + 0.01 {
                                    (best, since) = (way, 0);
                                } else {
                                    since += 1;
                                }
                                if since > 32 {
                                    stuck.push(format!(
                                        "{from} → {to}, Versatz {offset}, {degrees}°, \
                                         rennt {run}: {state:?}"
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        eprintln!(
            "{runs} Wege, {falls} über die offene Seite, {} hängen",
            stuck.len()
        );
        assert!(stuck.is_empty(), "{}", stuck.join("\n"));
    }

    /// Die Rampe hinauf bis unter eine flache Decke: Dort ist Schluss, mit Boden
    /// unter dem Fuß. Schräg geht es quer weiter, und zurück geht es sofort.
    ///
    /// Der Fuß steht dabei still (Notiz 0038).
    #[test]
    fn rampe_unter_decke() {
        let parts = vec![
            cube([-6.0, -0.1, -1.0], [6.0, 0.0, 6.0]),
            static_ramp(Vec3::ZERO, Vec3::new(0.0, 10.0 * RISE, -10.0), 12.0, 0.2),
            cube([-6.0, 3.0, -9.0], [6.0, 3.1, 6.0]),
        ];
        let mut world = World::new(vec![parts], Vec3::new(0.0, 0.0, 3.0));
        for run in [false, true] {
            let speed = tempo(run);
            for degrees in [0.0_f32, 30.0, 60.0] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let wish = Vec3::new(sin, 0.0, -cos);
                let mut state = world.stand(Vec3::new(-5.0, 0.0, 1.0));
                let mut walk = |state: &mut WalkState, wish: Vec3, steps: usize| {
                    let from = state.foot;
                    for i in 0..steps {
                        let report = world.step(state, wish, run);
                        assert!(report.grounded, "{degrees}° {i}: {state:?}");
                    }
                    state.foot - from
                };
                walk(&mut state, wish, steps_for(9.0, run));
                let top = state.foot;
                // Der Scheitel der Kapsel liegt 1,75 m über dem Fuß.
                assert!((1.0..=1.25 + MM).contains(&top.y), "{degrees}°: {top}");
                let mut feet = vec![top];
                // Bis kurz vor den Rand der Rampe, höchstens 6 s.
                while feet.len() < 33 || state.foot.x < 5.4 && feet.len() < 384 {
                    walk(&mut state, wish, 1);
                    feet.push(state.foot);
                }
                // Vom Wunsch auf der Rampe bleibt der Anteil quer zum Hang, in 0,5 s
                // auf 0,02 m genau.
                let want = along_surface(wish * speed, state.ground.unwrap()).x * 0.5;
                let across =
                    (feet.windows(33).map(|w| (w[32].x - w[0].x - want).abs())).fold(0.0, f32::max);
                assert!(across <= 0.02, "{degrees}°: {across} von {want}");
                // Ruhelage: Median der ersten und der letzten halben Sekunde.
                let rest = |feet: &[Vec3]| {
                    let median = |mut v: Vec<f32>| {
                        v.sort_by(f32::total_cmp);
                        v[v.len() / 2]
                    };
                    let [y, z] = [|f: &Vec3| f.y, |f: &Vec3| f.z]
                        .map(|axis| median(feet.iter().map(axis).collect()));
                    Vec3::new(0.0, y, z)
                };
                let still = rest(&feet[..32]);
                let drift = (rest(&feet[feet.len() - 32..]) - still).length();
                let off = |f: &Vec3| (f.with_x(0.0) - still).length();
                let jumps = feet.iter().filter(|f| off(f) > MM).count();
                let highest = feet.iter().map(off).fold(0.0, f32::max);
                eprintln!(
                    "Decke {degrees}°, Tempo {speed}: oben {top}, quer {across:.4} von \
                     {want:.3} m daneben, {jumps} von {} Schritten springen, höchstens \
                     {:.2} mm, Drift {:.3} mm",
                    feet.len(),
                    highest / MM,
                    drift / MM
                );
                assert!(drift <= 0.1 * MM, "{degrees}°: {drift}");
                // 1 mm wäre erlaubt. Ohne das Anheben nach dem Haften sind es 0,75 mm.
                assert!(highest <= 0.2 * MM, "{degrees}°: {highest}");
                let back = walk(&mut state, Vec3::Z, 64);
                assert!(back.z >= speed * 0.6, "{degrees}°: {back}");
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
            let speed = tempo(run);
            for (name, x, z, wish) in [
                ("hoch", 0.0, -1.5, Vec3::NEG_Z),
                ("runter", 0.0, -7.5, Vec3::Z),
                ("quer", -4.0, -4.0, Vec3::X),
                ("schräg", -3.0, -2.0, Vec3::new(1.0, 0.0, -1.0).normalize()),
            ] {
                let mut state = world.stand(Vec3::new(x, -z * RISE, z));
                for _ in 0..speed_up(run) {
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
            let speed = tempo(run);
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
                    if i >= speed_up(run) {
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
            cube([-1.0, -0.1, 0.0], [20.0, 0.0, 4.0]),
            cube([-1.0, -0.1, -0.2], [2.0, 2.9, 0.0]),
            cube([2.0, -0.1, -0.2], [5.0, 2.9, 0.0]),
            cube([5.0, -0.1, -0.2], [8.1, 2.9, 0.0]),
            cube([7.9, -0.1, -0.2], [20.1, 2.9, 0.0]),
        ];
        let mut world = World::new(vec![parts], Vec3::new(0.5, 0.0, 1.0));
        let mut stops = Vec::new();
        for run in [false, true] {
            let speed = tempo(run);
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
                    let want = tempo(run) * sin * 3.8;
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
        assert!((v - tempo(false)).abs() <= 1e-4, "{v}");
        for bad in [f32::NAN, f32::INFINITY] {
            for _ in 0..16 {
                world.step(&mut state, Vec3::new(bad, 0.0, 0.0), false);
            }
            assert_eq!(state.velocity, Vec3::ZERO, "{bad}");
            for _ in 0..16 {
                world.step(&mut state, Vec3::NEG_X, false);
            }
            assert!(
                (state.velocity.x + tempo(false)).abs() <= 1e-4,
                "{bad}: {state:?}"
            );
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
                // Nur so weit, dass der Weg unter dem Lauf endet.
                let push = steps_for(1.5, run);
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
                let want = 0.88 * first_second(run);
                assert!(stuck.z - out.z >= want, "{stuck} → {out}");
            }
        }
    }
    /// Auf der Schräge anhalten und zehn Sekunden stehen: Der Fuß bleibt
    /// bitgenau, wo er ist.
    #[test]
    fn ruhe_auf_rampe() {
        let mut world = stairwell();
        for (name, start, wish) in [
            ("hoch", Vec3::new(33.3, 0.0, -8.5), Vec3::Z),
            ("runter", Vec3::new(33.3, 1.5, -5.0), Vec3::NEG_Z),
            (
                "runter an der Wand",
                Vec3::new(33.55, 1.5, -5.0),
                Vec3::new(0.6, 0.0, -0.8),
            ),
        ] {
            for run in [false, true] {
                let mut state = world.stand(start);
                while !(-7.0..-6.0).contains(&state.foot.z) {
                    assert!(world.step(&mut state, wish, run).grounded, "{state:?}");
                }
                let braking = (0..64)
                    .find(|_| {
                        world.step(&mut state, Vec3::ZERO, run);
                        state.velocity == Vec3::ZERO
                    })
                    .expect("hält nicht an");
                let rest = state.foot;
                assert!(state.ground.unwrap().y < 0.9, "steht auf der Schräge");
                for _ in 0..640 {
                    let report = world.step(&mut state, Vec3::ZERO, run);
                    assert!(report.grounded && report.hits == 0, "{report:?} {state:?}");
                    assert_eq!(state.foot, rest, "{name}");
                }
                eprintln!("Ruhe {name}, rennen {run}: {braking} Schritte Bremsweg");
            }
        }
    }

    /// Wer tief in einem Körper steckt (im Spiel nur, wenn einer in ihn
    /// hineingesetzt wird), kommt aus jeder Lage wieder weg: in einer von acht
    /// Richtungen binnen einer Sekunde 0,2 m weit.
    #[test]
    fn heraus_aus_der_rampe() {
        let mut world = stairwell();
        let mut stuck = Vec::new();
        let mut starts = 0;
        for x in [32.8, 33.0, 33.3, 33.6] {
            for z in (0..=130).map(|i| -7.0 + i as f32 * 0.01) {
                let start = Vec3::new(x, 0.0, z);
                starts += 1;
                let free = (0..8).any(|i| {
                    let mut state = WalkState::at(start);
                    state.ground = Some(Dir3::Y);
                    let wish = Quat::from_rotation_y((i as f32 * 45.0).to_radians()) * Vec3::Z;
                    (0..64).any(|_| {
                        world.step(&mut state, wish, false);
                        state.foot.distance(start) > 0.2
                    })
                });
                if !free {
                    stuck.push(start);
                }
            }
        }
        eprintln!("In der Rampe: {} von {starts} sitzen fest", stuck.len());
        assert!(stuck.is_empty(), "{stuck:?}");
    }

    /// In einen Gang, der genau so breit ist wie der Spieler: Beide Eingangskanten
    /// liegen dort zugleich an und dürfen nicht wie eine spitze Ecke halten.
    #[test]
    fn gang_genau_breit() {
        let mut stuck = Vec::new();
        for width in [0.6_f32, 0.6002, 0.6005, 0.6008, 0.601, 0.61] {
            let half = width / 2.0;
            let parts = vec![
                cube([-9.0, -0.1, -9.0], [9.0, 0.0, 9.0]),
                cube([half, -0.1, -1.5], [5.0, 0.9, 1.5]),
                cube([-5.0, -0.1, -1.5], [-half, 0.9, 1.5]),
            ];
            let mut world = World::new(vec![parts], Vec3::new(0.0, 0.0, 3.0));
            for degrees in [0.0_f32, 2.0, 5.0, 10.0, 20.0, 30.0] {
                let wish = wish_from_yaw(degrees, 1.0, 0.0);
                for i in 0..18 {
                    let run = i % 2 == 1;
                    let x = (i / 2 - 4) as f32 * 0.01;
                    // Gezielt wird auf den Eingang, höchstens 4 cm daneben.
                    let aside = 0.9 * degrees.to_radians().tan();
                    let mut state = world.stand(Vec3::new(x + aside, 0.0, 2.4));
                    // Doppelt so lange, wie der Weg bei vollem Tempo dauert.
                    let steps = steps_for(2.0 * 4.3 / degrees.to_radians().cos(), run);
                    let through = (0..steps).any(|_| {
                        world.step(&mut state, wish, run);
                        state.foot.z < -1.9
                    });
                    if !through {
                        stuck.push(format!("{width} m, {degrees}°, x {x}, {run}: {state:?}"));
                    }
                }
            }
        }
        eprintln!("Gang: {} von 648 Wegen hängen", stuck.len());
        assert!(stuck.is_empty(), "{stuck:#?}");
    }

    /// Türöffnung 1,0 × 2,1 m in einer Wand mit Sturz. Die Bahn schneidet die
    /// Wandmitte bis 0,15 m neben der Türmitte und bis 45° schräg.
    #[test]
    fn tuer_versatz() {
        let parts = vec![
            cube([-5.0, -0.1, -4.0], [5.0, 0.0, 0.0]),
            cube([-5.0, -0.1, 0.0], [5.0, 0.0, 4.0]),
            cube([-5.0, -0.1, -0.1], [-0.5, 2.9, 0.1]),
            cube([-0.5, 2.1, -0.1], [0.5, 2.9, 0.1]),
            cube([0.5, -0.1, -0.1], [5.0, 2.9, 0.1]),
        ];
        let mut world = World::new(vec![parts], Vec3::new(0.0, 0.0, 2.0));
        let mut longest = 0;
        for run in [false, true] {
            for offset in [-0.15, 0.0, 0.15] {
                for degrees in [-45.0_f32, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0] {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    let wish = Vec3::new(sin, 0.0, cos);
                    let aim = Vec3::new(offset, 0.0, 0.0);
                    let mut state = world.stand(aim - wish * 2.0);
                    let (mut steps, mut stalled) = (0, 0);
                    while state.foot.z < 0.6 {
                        let from = state.foot;
                        let report = world.step(&mut state, wish, run);
                        steps += 1;
                        assert!(report.grounded, "{offset} {degrees}°: {state:?}");
                        assert!(state.foot.y.abs() <= 15.0 * MM, "{state:?}");
                        assert!(steps < 400, "{offset} {degrees}° bleibt hängen: {state:?}");
                        // Langsamer als ein Zehntel des Wunsches gilt als Halt.
                        let slow = state.foot.z - from.z < 0.1 * cos * tempo(run) / HZ;
                        stalled = if slow { stalled + 1 } else { 0 };
                        longest = longest.max(stalled);
                    }
                }
            }
        }
        eprintln!("Tür: höchstens {longest} Schritte in Folge ohne Fortschritt");
        assert!(longest <= 32, "{longest} Schritte Halt");
    }

    /// In eine Ecke drücken, stumpf, rechtwinklig und spitz: kein Zittern, und
    /// rückwärts geht es gleich wieder heraus.
    ///
    /// Bliebe vom Drücken Tempo nach innen, müsste er es erst abbremsen, je spitzer
    /// die Ecke, desto länger (Notiz 0038). Wie lange, hinge vom Schritt ab, in dem er
    /// umkehrt; deshalb kehrt er in 32 Schritten nacheinander um.
    #[test]
    fn ecke_v() {
        for opening in [120.0_f32, 90.0, 60.0, 40.0] {
            // Zwei Wände, deren Innenseiten sich im Ursprung treffen; die
            // Ecke öffnet sich nach +Z.
            let half = (opening / 2.0).to_radians();
            let wall = |side: f32| {
                let along = Quat::from_rotation_y(side * half);
                let center = along * Vec3::new(side * 0.1, 1.4, 2.0);
                (
                    Collider::cuboid(0.2, 3.0, 4.0),
                    Transform::from_translation(center).with_rotation(along),
                )
            };
            let floor = cube([-6.0, -0.1, -2.0], [6.0, 0.0, 6.0]);
            let mut world = World::new(
                vec![vec![floor, wall(1.0), wall(-1.0)]],
                Vec3::new(0.0, 0.0, 2.0),
            );
            for run in [false, true] {
                for x in [-0.3, 0.0, 0.3] {
                    let mut state = world.stand(Vec3::new(x, 0.0, 2.5));
                    let (mut jitter, mut lost) = (0.0_f32, 0.0_f32);
                    for i in 0..256 {
                        let from = state.foot;
                        assert!(
                            world.step(&mut state, Vec3::NEG_Z, run).grounded,
                            "{state:?}"
                        );
                        assert!(state.foot.y.abs() <= 15.0 * MM, "{state:?}");
                        if i < 192 {
                            continue;
                        }
                        jitter = jitter.max((state.foot - from).length());
                        if i >= 224 {
                            let mut back = state;
                            for _ in 0..64 {
                                world.step(&mut back, Vec3::Z, run);
                            }
                            let out = back.foot.z - state.foot.z;
                            lost = lost.max((first_second(run) - out) / tempo(run) * HZ);
                        }
                    }
                    eprintln!(
                        "Ecke {opening}°, rennen {run}, x {x}: {}, Zittern {:.3} mm, \
                         heraus höchstens {lost:.1} Schritte später",
                        state.foot,
                        jitter / MM
                    );
                    assert!(jitter <= MM, "{opening}°: {jitter}");
                    assert!(lost <= 1.0, "{opening}°: {lost} Schritte");
                }
            }
        }
    }

    /// Über die Kante eines 3 m hohen Bodens: fallen, unten geerdet landen und
    /// weitergehen.
    #[test]
    fn kante_faellt() {
        let parts = vec![
            cube([-5.0, -0.1, -3.0], [20.0, 0.0, 3.0]),
            cube([-5.0, 2.9, -3.0], [0.0, 3.0, 3.0]),
        ];
        let mut world = World::new(vec![parts], Vec3::new(5.0, 0.0, 0.0));
        for run in [false, true] {
            let speed = tempo(run);
            let mut state = world.stand(Vec3::new(-1.5, 3.0, 0.0));
            let (mut air, mut fastest) = (0, 0.0_f32);
            for _ in 0..192 {
                let from = state.foot;
                if world.step(&mut state, Vec3::X, run).grounded {
                    assert!(air == 0 || state.foot.y < 1.0, "Zwischenlandung: {state:?}");
                } else {
                    air += 1;
                    fastest = fastest.max((from.y - state.foot.y) * HZ);
                }
                // Der Fall schiebt nicht nach vorn.
                assert!((state.foot.x - from.x) * HZ <= speed * 1.01, "{state:?}");
            }
            eprintln!(
                "Fall 3 m, Tempo {speed}: {air} Schritte in der Luft, {fastest:.2} m/s, \
                 gelandet {}",
                state.foot
            );
            assert!(
                state.ground.is_some() && state.foot.y.abs() <= 15.0 * MM,
                "{state:?}"
            );
            // Freier Fall aus 3 m: 0,78 s; dazu das Abrollen an der Kante.
            assert!((45..=64).contains(&air), "{air}");
            assert!(fastest < 7.8, "{fastest}");
            assert!(
                (state.velocity.length() - speed).abs() <= 0.01 * speed,
                "{state:?}"
            );
        }
    }

    /// Kante von 50 mm hinauf und hinunter, gerade und schräg, bei jeder Lage der
    /// Schritte zur Kante. Dazu die Höhen, die vom Boden aus noch gehen (siehe
    /// Modulkommentar).
    #[test]
    fn kante_50mm() {
        /// So viele Startpunkte, verteilt über den Weg eines Schritts.
        const PHASES: usize = 8;
        // Je Höhe ein Streifen von 4 m Breite; unten liegt x < 0.
        let heights: Vec<i32> = (20..=160).step_by(5).collect();
        let mut parts = Vec::new();
        for (i, &h) in heights.iter().enumerate() {
            let z = i as f32 * 4.0;
            parts.push(cube([-4.0, -0.5, z], [0.0, 0.0, z + 4.0]));
            parts.push(cube([0.0, -0.5, z], [4.0, h as f32 * MM, z + 4.0]));
        }
        let mut world = World::new(vec![parts], Vec3::new(-1.0, 0.0, 1.0));
        for run in [false, true] {
            for degrees in [0.0_f32, 45.0, 60.0] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let wish = Vec3::new(cos, 0.0, sin);
                // Je Höhe, wie viele Startpunkte hinauf und ohne Luft hinunter kommen.
                let (mut ups, mut downs) = (Vec::new(), Vec::new());
                for (i, &h) in heights.iter().enumerate() {
                    let top = h as f32 * MM;
                    let z = i as f32 * 4.0;
                    let mut cross = |from: Vec3, wish: Vec3| {
                        let mut state = world.stand(from);
                        let mut grounded = true;
                        for _ in 0..steps_for(if run { 3.3 } else { 2.925 }, run) {
                            grounded &= world.step(&mut state, wish, run).grounded;
                        }
                        (state, grounded)
                    };
                    let (mut up_count, mut down_count) = (0, 0);
                    for phase in 0..PHASES {
                        let back = wish * (phase as f32 / PHASES as f32 * tempo(run) / HZ);
                        let (up, on) = cross(Vec3::new(-0.8, 0.0, z + 0.7) - back, wish);
                        let climbed = up.foot.x > 0.4 && (up.foot.y - top).abs() <= 15.0 * MM;
                        up_count += usize::from(climbed);
                        let (down, stays) = cross(Vec3::new(0.8, top, z + 3.3) + back, -wish);
                        assert!(
                            down.ground.is_some() && down.foot.y.abs() <= 15.0 * MM,
                            "{down:?}"
                        );
                        down_count += usize::from(stays);
                        if h <= 50 {
                            assert!(climbed && on, "{h} mm hinauf: {up:?}");
                            assert!(stays, "{h} mm hinunter: {down:?}");
                        }
                    }
                    ups.push((h, up_count));
                    downs.push((h, down_count));
                }
                let always =
                    |c: &[(i32, usize)]| c.iter().take_while(|c| c.1 == PHASES).last().unwrap().0;
                let ever = |c: &[(i32, usize)]| c.iter().rfind(|c| c.1 > 0).unwrap().0;
                eprintln!(
                    "Kanten {degrees}°, rennen {run}: hinauf immer bis {} mm, höchstens \
                     {} mm, ohne Luft hinunter immer bis {} mm, höchstens {} mm",
                    always(&ups),
                    ever(&ups),
                    always(&downs),
                    ever(&downs)
                );
                // Darüber ist die Kante vom Boden aus eine Wand.
                assert!(ever(&ups) <= 100, "{ups:?}");
            }
        }
    }

    /// Ohne Boden darunter geht es zurück auf den letzten sicheren Punkt.
    #[test]
    fn void_reset() {
        let slab = cube([-3.0, -0.1, -2.0], [0.0, 0.0, 2.0]);
        let mut world = World::new(vec![vec![slab]], Vec3::new(-1.0, 0.0, 0.0));
        let mut state = world.stand(Vec3::new(-1.0, 0.0, 0.0));
        let mut safe = state.foot;
        let mut fastest = 0.0_f32;
        let steps = (0..640)
            .find(|_| {
                let from = state.foot;
                let report = world.step(&mut state, Vec3::X, true);
                if report.grounded {
                    safe = state.foot;
                }
                fastest = fastest.max((from.y - state.foot.y) * HZ);
                report.reset
            })
            .expect("fällt endlos");
        eprintln!("Zurück nach {steps} Schritten, {fastest:.2} m/s, auf {safe}");
        assert_eq!((state.foot, state.velocity), (safe, Vec3::ZERO));
        assert_eq!(state.last_safe, safe);
        // Dort ist wieder Boden, und es geht weiter.
        for _ in 0..8 {
            world.step(&mut state, Vec3::ZERO, false);
        }
        assert!(state.ground.is_some(), "{state:?}");
        for _ in 0..64 {
            world.step(&mut state, Vec3::NEG_X, false);
        }
        assert!(state.ground.is_some() && state.foot.x < -1.0, "{state:?}");
        // Ohne je Boden gehabt zu haben: zurück an den Start.
        let start = Vec3::new(5.0, 0.0, 0.0);
        let mut state = WalkState::at(start);
        assert!((0..640).any(|_| world.step(&mut state, Vec3::ZERO, false).reset));
        assert_eq!(state.foot, start);
    }

    /// Drei Meter tiefer landen, auf Boden und auf der Schräge bergauf und
    /// bergab: danach geerdet und nie schneller als vorher.
    #[test]
    fn landen_ohne_schub() {
        let run_z = 10.0 / (1.0 + RISE * RISE).sqrt();
        let parts = vec![
            static_ramp(Vec3::ZERO, Vec3::new(0.0, run_z * RISE, -run_z), 4.0, 0.2),
            cube([10.0, -0.1, -10.0], [14.0, 0.0, 0.0]),
        ];
        let mut world = World::new(vec![parts], Vec3::new(12.0, 0.0, -5.0));
        let cfg = world.cfg.clone();
        for (name, x, floor, wish) in [
            ("Boden", 12.0, 0.0, Vec3::NEG_Z),
            ("bergauf", 0.0, 4.0 * RISE, Vec3::NEG_Z),
            ("bergab", 0.0, 4.0 * RISE, Vec3::Z),
            ("quer", -1.5, 4.0 * RISE, Vec3::X),
        ] {
            for held in [true, false] {
                let mut state = WalkState::at(Vec3::new(x, floor + 3.0, -4.0));
                state.velocity = wish * tempo(false);
                let input = if held { wish } else { Vec3::ZERO };
                // Ohne Eingabe bremst schon die Luft; der Fall bleibt.
                let mut landed = None;
                let mut fastest = 0.0_f32;
                for i in 0..96 {
                    let from = state.foot;
                    let falling = cfg.gravity / HZ - state.velocity.y;
                    let report = world.step(&mut state, input, false);
                    if landed.is_some() {
                        assert!(report.grounded, "{name} Schritt {i}: {state:?}");
                        fastest = fastest.max(covered(from, state.foot));
                    } else if report.grounded {
                        // Gelandet wird erst, wer fast aufliegt.
                        let fall = falling / HZ + 21.0 * MM;
                        let sunk = from.y - state.foot.y;
                        assert!(sunk <= fall, "{name}: {sunk} statt {fall}");
                        landed = Some(i);
                        fastest = state.velocity.length();
                    }
                }
                eprintln!(
                    "Landen {name}, Taste {held}: Schritt {landed:?}, danach höchstens \
                     {fastest:.4} m/s"
                );
                assert!(landed.is_some(), "{name}: {state:?}");
                assert!(fastest <= tempo(false) * 1.01, "{name}: {fastest}");
            }
        }
    }

    /// Eingeklemmt zwischen einer Kante steiler als das Hanglimit und einer
    /// Wand: Die Fallgeschwindigkeit wächst nicht an, und weg von der Wand
    /// kommt man frei.
    #[test]
    fn kante_und_wand() {
        for degrees in [50.0_f32, 60.0, 70.0] {
            // Lücke, in der die Kante unter diesem Winkel trägt.
            let gap = 0.3 + 0.3 * degrees.to_radians().sin();
            let parts = vec![
                cube([-4.0, 0.0, -2.0], [0.0, 1.0, 2.0]),
                cube([gap, 0.0, -2.0], [gap + 0.2, 4.0, 2.0]),
                cube([-4.0, -0.1, -2.0], [2.0, 0.0, 2.0]),
            ];
            let mut world = World::new(vec![parts], Vec3::new(-2.0, 1.0, 0.0));
            let mut state = WalkState::at(Vec3::new(gap - 0.3, 1.2, 0.0));
            for _ in 0..320 {
                world.step(&mut state, Vec3::ZERO, false);
            }
            let rest = state;
            for _ in 0..64 {
                world.step(&mut state, Vec3::NEG_X, false);
            }
            eprintln!(
                "Klemme {degrees}°: Fuß {}, {}; danach {} auf {:?}",
                rest.foot, rest.velocity, state.foot, state.ground
            );
            assert!(rest.foot.y > 0.5, "liegt nicht auf der Kante: {rest:?}");
            assert!(rest.velocity.y > -1.0, "{rest:?}");
            assert!(
                state.ground.is_some() && state.foot.x < -0.3,
                "{degrees}°: kommt nicht frei: {state:?}"
            );
            assert!((state.foot.y - 1.0).abs() <= 15.0 * MM, "{state:?}");
        }
    }
    /// Aus der Luft und vom Boden gegen eine zu steile Fläche, mit gedrückter
    /// Taste bergauf: Sie trägt nicht, und niemand kommt mehr als 0,12 m höher, als er war.
    #[test]
    fn steile_rampe_aus_der_luft() {
        for slope in [50.0_f32, 60.0] {
            let mut world = steep_ramp(slope);
            for run in [false, true] {
                for degrees in [0.0_f32, 30.0, 60.0, 80.0] {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    let wish = Vec3::new(sin, 0.0, -cos);
                    // Knapp über der Fläche, die hier 1 m hoch ist.
                    let air = Vec3::new(-6.0, 1.8, -1.0 / slope.to_radians().tan());
                    let ground = world.stand(Vec3::new(-6.0, 0.0, 1.0));
                    for (name, mut state) in [("Luft", WalkState::at(air)), ("Boden", ground)] {
                        let limit = state.foot.y + 0.12;
                        let mut top = f32::MIN;
                        for _ in 0..320 {
                            let report = world.step(&mut state, wish, run);
                            assert!(!report.grounded || state.foot.y <= MM, "{state:?}");
                            assert!(state.velocity.y <= 0.0, "{state:?}");
                            top = top.max(state.foot.y);
                        }
                        eprintln!("Steil {slope}° {degrees}° {name}, rennen {run}: bis {top:.3} m");
                        assert!(top <= limit, "{slope}° {degrees}° {name}: {top}");
                        // Loslassen: Er gleitet ab und steht wieder.
                        for _ in 0..320 {
                            world.step(&mut state, Vec3::ZERO, false);
                        }
                        assert!(
                            state.ground.is_some(),
                            "{slope}° {degrees}° {name}: {state:?}"
                        );
                    }
                }
            }
        }
    }

    /// Die Fallgeschwindigkeit endet bei [`WalkConfig::max_fall`].
    #[test]
    fn fall_hat_ein_hoechsttempo() {
        let floor = cube([-1.0, -0.1, -1.0], [1.0, 0.0, 1.0]);
        let mut world = World::new(vec![vec![floor]], Vec3::ZERO);
        world.cfg.max_fall = 5.0;
        let mut state = WalkState::at(Vec3::Y * 6.0);
        let mut fastest = 0.0_f32;
        while state.ground.is_none() {
            let from = state.foot;
            world.step(&mut state, Vec3::ZERO, false);
            fastest = fastest.max(covered(from, state.foot));
        }
        assert!((fastest - 5.0).abs() <= 0.01, "{fastest}");
    }
}
