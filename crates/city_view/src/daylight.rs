//! Licht nach der Uhr: Sonne, Himmel und die Helligkeit jedes Raums (Issue #126,
//! Notiz 0044).
//!
//! [`city_scene::light`] sagt, wie hoch die Sonne steht, wie hell es draußen ist und
//! wo eine Lampe brennt. Hier werden daraus Farben und Stärken, je Frame aus der
//! Szene, die auch die Kapseln zeigen:
//!
//! - die Sonne mit Schatten ([`Lighting::sun`]) und die Himmelsfarbe;
//! - je Raum und Blickrichtung ein Texel der Lichttextur ([`texel`]). Sie ersetzt das
//!   Umgebungslicht; Lampen sind keine eigenen Lichtquellen. Ihre Schirme leuchten mit
//!   derselben Stärke, mit der sie den Raum erhellen (Notiz 0085).
//!
//! [`LightMode::Fixed`] ist das Arbeitslicht (Taste `T`, `--licht fest`): überall
//! gleich hell, zu jeder Uhrzeit. Mit ihm sind Messungen und ältere Aufnahmen
//! vergleichbar. Bei „Max“ gilt es immer ([`ShownLight`]).
//!
//! Nur Ansicht: Die Simulation liest nichts davon. Alle Farben und Stärken sind
//! vorläufig.

use std::collections::{BTreeMap, BTreeSet};

use bevy::{
    camera::visibility::RenderLayers,
    light::{CascadeShadowConfig, CascadeShadowConfigBuilder},
    prelude::*,
};
use city_core::{PlaceId, SimTime, TimeScale};
use city_graybox::RoomDaylight;
use city_graybox::coords::meters_to_mm;
use city_graybox::lit::Facing;
use city_scene::light::{LIGHT_BELOW, RoomLight, Sky, Viewer, room_lights, sky};

use crate::autopilot;
use crate::bridge::{BridgeSet, Clockwork, Content, CurrentScene, Sim};
use crate::doors::Doors;
use crate::graybox::{self, SHADOW_LAYER};
use crate::inspect::WARM_UP_FRAMES;
use crate::keys::KeySet;
use crate::light::{AMBIENT_BRIGHTNESS, AMBIENT_COLOR, LightMap, TEXEL_BRIGHTNESS};
use crate::locks::Locks;

/// Gewähltes Licht. Was das Bild zeigt, sagt [`ShownLight`].
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightMode {
    /// Nach der Uhr.
    #[default]
    Day,
    /// Arbeitslicht: immer gleich hell.
    Fixed,
}

impl LightMode {
    /// Name in `--licht`, in der Zeile `licht` einer Serie und im Log.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "tag" => Ok(Self::Day),
            "fest" => Ok(Self::Fixed),
            _ => Err(format!("Licht `tag` oder `fest` erwartet, nicht `{text}`")),
        }
    }

    /// Licht beim Start: `--licht` geht vor der Zeile `licht` der Serie, ohne beide
    /// gilt die Uhr.
    pub fn at_start(option: Option<Self>, series: Option<Self>) -> Self {
        option.or(series).unwrap_or_default()
    }

    fn label(self) -> &'static str {
        match self {
            Self::Day => "nach der Uhr",
            Self::Fixed => "Arbeitslicht",
        }
    }
}

/// Licht, das dieses Bild zeigt: das gewählte, bei laufendem „Max“ das Arbeitslicht.
///
/// „Max“ rechnet rund einen Spieltag je Sekunde, auf schnellen Rechnern mehr. Mit
/// Licht nach der Uhr blitzte dann das ganze Bild im Takt der Tage.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShownLight(pub LightMode);

/// Läuft die Uhr mit „Max“? In der Pause und in Aufnahmen steht sie.
fn races(clock: &Clockwork) -> bool {
    clock.scale == TimeScale::Headless && !clock.paused && !clock.held
}

/// Bestimmt [`ShownLight`], nach dem Takt und vor allem, was es liest. Sonst stünde
/// ein Bild lang die Sonne des Tages ohne die Schatten der verborgenen Dächer.
fn show(mode: Res<LightMode>, clock: Res<Clockwork>, mut shown: ResMut<ShownLight>) {
    let now = match races(&clock) {
        true => LightMode::Fixed,
        false => *mode,
    };
    shown.set_if_neq(ShownLight(now));
}

/// Taste `T`: Tageslicht oder Arbeitslicht, in beiden Ansichten.
pub fn keys(keys: Res<ButtonInput<KeyCode>>, clock: Res<Clockwork>, mut mode: ResMut<LightMode>) {
    if keys.just_pressed(KeyCode::KeyT) {
        *mode = match *mode {
            LightMode::Day => LightMode::Fixed,
            LightMode::Fixed => LightMode::Day,
        };
        let note = if races(&clock) {
            ", bei „Max“ immer Arbeitslicht"
        } else {
            ""
        };
        info!("Licht: {}{note}", mode.label());
    }
}

/// Himmel im Arbeitslicht und am hellen Tag, damit Kanten der Häuser vor ihm gut zu
/// sehen sind.
pub const SKY_DAY: Color = Color::srgb(0.70, 0.80, 0.90);
/// Himmel in der Nacht: dunkel, aber heller als unbeleuchtetes Gelände.
const SKY_NIGHT: Color = Color::srgb(0.07, 0.09, 0.16);
/// Himmel, wenn die Sonne auf dem Horizont steht. So stark mischt er sich dann ein.
const SKY_DUSK: Color = Color::srgb(0.90, 0.66, 0.48);
const DUSK_SHARE: f32 = 0.35;
/// So weit über und unter dem Horizont färbt die Dämmerung den Himmel (Grad).
const DUSK_RANGE: f32 = 7.0;

/// Stärke der Sonne (Lux) bei voller Außenhelligkeit.
const SUN_LUX: f32 = 4_000.0;
/// Unter dieser Höhe (Grad) wird sie gleichmäßig schwächer, am Horizont ist sie weg.
const SUN_FADE: f32 = 6.0;
/// Farbe am Horizont und ab [`SUN_WHITE_FROM`] Grad.
const SUN_LOW: Color = Color::srgb(1.0, 0.66, 0.40);
const SUN_HIGH: Color = Color::srgb(1.0, 0.97, 0.92);
const SUN_WHITE_FROM: f32 = 15.0;

/// Farbe des Himmelslichts. Volle Stärke ist so hell wie Umgebungslicht der Stärke
/// [`AMBIENT_BRIGHTNESS`]; in dieser Einheit stehen auch Restlicht und Lampe.
const SKY_LIGHT: Color = Color::srgb(0.93, 0.96, 1.0);
/// Restlicht überall und immer, als Teil des vollen Himmelslichts. Damit ist ein Boden
/// draußen nachts im Bild rund ein Zehntel so hell wie mittags in der Sonne: So
/// sieht man den Weg noch (Peter, 2026-12-22).
const NIGHT_SHARE: f32 = 0.28;
/// Anteil des Himmels am hellen Tag, mit dem Restlicht zusammen 1.
const SKY_SHARE: f32 = 1.0 - NIGHT_SHARE;
/// Je kleiner, desto schneller wird es nach dem ersten Licht hell ([`skylight`]).
/// Um 07:45 ist der Himmel schon hell, der Boden soll dann nicht wie nachts
/// aussehen (Peter, 2026-12-23).
const DAWN_LAG: f32 = 0.25;
/// So viel vom Himmel kommt in einem Raum mit vollem Tageslichtanteil an.
const INDOOR_SHARE: f32 = 0.5;
/// Lampen: warmes Licht, linear und heller als der volle Himmel (Peter, 2026-12-23).
const LAMP: LinearRgba = LinearRgba::rgb(1.56, 1.26, 0.85);

/// So viel dunkler (‰ draußen) als [`LIGHT_BELOW`] brennen Straßenlaternen voll. Bei 120×
/// dauert der Übergang rund 0,7 s.
const STREET_FADE: f32 = 100.0;

/// Nach dieser Zeit (Echtsekunden) hat eine Lampe beim Ein- und Ausschalten zwei
/// Drittel des Wegs hinter sich.
const LAMP_SECONDS: f32 = 0.25;
/// So lange (Echtsekunden) brennt eine Lampe im Zeitraffer nach dem letzten Bewohner
/// weiter. Damit liegen zwischen zweimal Ausgehen immer mehr als eine Sekunde und
/// höchstens zwei Wechsel, hell und dunkel, in jeder Sekunde. Ab etwa drei Blitzen je
/// Sekunde kann Licht empfindlichen Menschen schaden (Issue #196). Vorläufig, Frage an
/// Peter.
const LAMP_HOLD: f32 = 1.0;

/// Sonne und Gegenlicht im Arbeitslicht (Lux).
const FIXED_SUN_LUX: f32 = 4_000.0;
const FIXED_FILL_LUX: f32 = 1_200.0;

/// Licht des ganzen Bildes zu einem Zeitpunkt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// Hintergrund.
    pub sky: Color,
    /// Stärke des Umgebungslichts von Bevy; 0, wenn die Lichttextur gilt.
    pub ambient: f32,
    pub sun_lux: f32,
    pub sun_color: Color,
    pub sun: Transform,
    /// Gegenlicht ohne Schatten.
    pub fill_lux: f32,
}

impl Lighting {
    pub fn at(mode: LightMode, now: SimTime) -> Self {
        match mode {
            LightMode::Day => Self::day(sky(now)),
            LightMode::Fixed => Self {
                sky: SKY_DAY,
                ambient: AMBIENT_BRIGHTNESS,
                sun_lux: FIXED_SUN_LUX,
                sun_color: Color::WHITE,
                // Steil aus Westsüdwest, nicht achsparallel, damit Wände beider
                // Richtungen verschieden hell sind und Schatten in die Räume fallen.
                sun: Transform::from_xyz(-28.0, 80.0, 18.0).looking_at(Vec3::ZERO, Vec3::Y),
                fill_lux: FIXED_FILL_LUX,
            },
        }
    }

    fn day(s: Sky) -> Self {
        let altitude = s.altitude_cdeg as f32 / 100.0;
        let outside = f32::from(s.outside) / 1_000.0;
        let mix = |a: Color, b: Color, t: f32| {
            Color::from(a.to_linear().mix(&b.to_linear(), t.clamp(0.0, 1.0)))
        };
        let dusk = DUSK_SHARE * (1.0 - altitude.abs() / DUSK_RANGE).max(0.0);
        // Mit dem ersten Licht setzt sie weich ein.
        let dusk = dusk * (4.0 * outside).min(1.0);
        Self {
            sky: mix(mix(SKY_NIGHT, SKY_DAY, outside), SKY_DUSK, dusk),
            ambient: 0.0,
            sun_lux: SUN_LUX * outside * (altitude / SUN_FADE).clamp(0.0, 1.0),
            sun_color: mix(SUN_LOW, SUN_HIGH, altitude / SUN_WHITE_FROM),
            sun: Transform::default().looking_to(-to_sun(s), Vec3::Y),
            fill_lux: 0.0,
        }
    }
}

/// Richtung zur Sonne: Azimut 0 ist Norden (−Z), 90° Osten (+X).
fn to_sun(s: Sky) -> Vec3 {
    let [altitude, azimuth] =
        [s.altitude_cdeg, s.azimuth_cdeg].map(|c| (c as f32 / 100.0).to_radians());
    let flat = altitude.cos();
    Vec3::new(flat * azimuth.sin(), altitude.sin(), -flat * azimuth.cos())
}

/// Faktor je Blickrichtung: Ohne ihn wären im Schatten Wand, Boden und Decke gleich
/// hell und keine Kante zu sehen.
const fn shade(facing: Facing) -> f32 {
    match facing {
        Facing::Up => 1.0,
        Facing::South => 0.95,
        Facing::East => 0.88,
        Facing::West => 0.84,
        Facing::North => 0.78,
        Facing::Down => 0.6,
    }
}

/// Himmelslicht von 0 bis 1 zur Helligkeit draußen in ‰. Es steigt am Morgen erst
/// steil und dann flach, am Abend umgekehrt, ohne Sprung.
fn skylight(outside: u16) -> f32 {
    let x = f32::from(outside) / 1_000.0;
    x * (1.0 + DAWN_LAG) / (x + DAWN_LAG)
}

/// Licht einer Fläche: Restlicht, Himmel und Lampe. `room` ist der Tageslichtanteil
/// in ‰ und die Stärke der Lampe von 0 bis 1, `None` für draußen.
pub fn texel(outside: u16, room: Option<(u16, f32)>, facing: Facing) -> LinearRgba {
    let through = room.map_or(1.0, |(share, _)| INDOOR_SHARE * f32::from(share) / 1_000.0);
    let day = SKY_SHARE * skylight(outside) * through;
    let lamp = LAMP * room.map_or(0.0, |(_, lamp)| lamp);
    let night = AMBIENT_COLOR.to_linear() * NIGHT_SHARE;
    let sum = night + SKY_LIGHT.to_linear() * day + lamp;
    let [r, g, b] = [sum.red, sum.green, sum.blue].map(|c| {
        let part = AMBIENT_BRIGHTNESS / TEXEL_BRIGHTNESS;
        (c * part * shade(facing)).min(1.0)
    });
    LinearRgba::rgb(r, g, b)
}

/// Stärke der Straßenlaternen von 0 bis 1: an, sobald draußen Räume Licht bräuchten. Sie
/// hängt nur von der Helligkeit draußen ab und kann deshalb bei keinem Tempo blinken.
fn street_lamps(outside: u16) -> f32 {
    let dark = (f32::from(LIGHT_BELOW) - f32::from(outside)) / STREET_FADE;
    dark.clamp(0.0, 1.0)
}

/// Lässt dieser Zeitfaktor Lampen nachleuchten? Bei 1× und 5× blenden sie nur über, bei
/// „Max“ steht das Arbeitslicht. 20× ist vorläufig, Frage an Peter.
fn holds(scale: TimeScale) -> bool {
    matches!(scale, TimeScale::X20 | TimeScale::X120)
}

/// Stärke der Lampen im Bild.
///
/// Im Zeitraffer laufen Bewohner in Sekundenbruchteilen durch ein Treppenhaus: Bei
/// 120× ginge das Licht dort bis zu sechsmal je Sekunde an und aus. Deshalb folgt die
/// Lampe weich und bleibt wie an einem Zeitschalter noch [`LAMP_HOLD`] an.
///
/// Die Restzeit läuft auch in der Pause ab, das Arbeitslicht löscht sie. Danach zeigt das Bild wie eine Aufnahme nur
/// den Zustand des Ticks, egal was davor war.
#[derive(Resource, Default, Debug)]
pub struct Lamps(BTreeMap<PlaceId, Lamp>);

#[derive(Clone, Copy, Debug)]
struct Lamp {
    /// Ist sie an? Ein Teil der Regel hängt davon ab ([`RoomLight::passing`]).
    lit: bool,
    /// Von 0 bis 1.
    level: f32,
    /// So lange (Echtsekunden) brennt sie noch ohne Bewohner.
    hold: f32,
}

impl Lamps {
    /// Ein Frame von `dt` Echtsekunden; `None` schaltet sofort, für Aufnahmen. `holds`:
    /// Die Lampen leuchten nach ([`holds`]).
    fn step(&mut self, lights: &[RoomLight], dt: Option<f32>, holds: bool) {
        let left = dt.map_or(0.0, |dt| (-dt / LAMP_SECONDS).exp());
        for l in lights {
            let lamp = self.0.get(&l.place).copied();
            // Ohne Vorgeschichte gilt, was am ehesten stimmt: Wer hinausgeht, hatte Licht.
            let fresh = lamp.is_none() || dt.is_none();
            let was = lamp.is_some_and(|l| l.lit);
            let on = l.on || (l.passing && (fresh || was)) || (l.attended && !fresh && was);
            let Lamp { lit, level, hold } = self.0.entry(l.place).or_insert(Lamp {
                lit: on,
                level: f32::from(on),
                hold: 0.0,
            });
            *lit = on;
            *hold = match dt.filter(|_| holds) {
                Some(_) if on => LAMP_HOLD,
                Some(dt) => (*hold - dt).max(0.0),
                None => 0.0,
            };
            let want = f32::from(on || *hold > 0.0);
            *level = want + (*level - want) * left;
            // Den Rest sieht man nicht; so kommt die Textur zur Ruhe.
            if (*level - want).abs() < 0.002 {
                *level = want;
            }
        }
    }

    /// Führt nur nach, welche Lampen an sind, für das Arbeitslicht: Dort leuchtet nichts nach
    /// und blendet nichts über. Zurück im Tageslicht stehen alle gleich richtig.
    fn settle(&mut self, lights: &[RoomLight]) {
        self.step(lights, Some(0.0), false);
        for lamp in self.0.values_mut() {
            lamp.level = f32::from(lamp.lit);
        }
    }

    fn lit(&self) -> BTreeSet<PlaceId> {
        let lit = self.0.iter().filter(|(_, lamp)| lamp.lit);
        lit.map(|(&place, _)| place).collect()
    }

    fn of(&self, place: PlaceId) -> f32 {
        self.0.get(&place).map_or(0.0, |lamp| lamp.level)
    }
}

/// Räume, in denen die Lampe an ist, auch wenn sie noch überblendet: Danach richtet sich der
/// Schalter (`hands`).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Lit(pub BTreeSet<PlaceId>);

/// Tageslichtanteil je Raum.
#[derive(Resource, Clone, Debug)]
pub struct Rooms(pub Vec<RoomDaylight>);

#[derive(Component)]
#[require(DirectionalLight)]
pub struct Sun;

/// Gegenlicht aus Nordost, nur im Arbeitslicht: Sonst lebten Nordwände allein vom
/// Umgebungslicht.
#[derive(Component)]
#[require(DirectionalLight)]
pub struct Fill;

/// So weit vor dem Auge beginnt der Schatten der Sonne (Meter): **hinter** ihm.
///
/// Was nicht in der Schattenkarte liegt, gilt als besonnt, auch mitten im Haus. Der
/// Spieler kommt bis auf 0,3 m an die Wände, und Bevy sieht im Schatten nicht auf der
/// Fläche nach, sondern bis zu 0,2 m davor. Steht die Sonne im Rücken, liegt dieser
/// Punkt hinter dem Auge. Der Bauer lässt nur Werte ab null zu, gerechnet wird mit
/// negativen richtig.
const SHADOW_START: f32 = -0.5;

/// Sonne und Gegenlicht; Stärke und Richtung setzt [`apply`].
pub fn spawn(commands: &mut Commands, shadows: bool) {
    commands.spawn((
        Sun,
        // Auch auf die Teile, die der Schnitt verbirgt: Sie werfen weiter Schatten.
        RenderLayers::from_layers(&[0, SHADOW_LAYER]),
        DirectionalLight {
            shadow_maps_enabled: shadows,
            ..default()
        },
        // Das ganze Viertel (etwa 66 × 46 m) liegt aus jedem benannten Kamerapunkt
        // innerhalb von 180 m; zwei Stufen reichen. Wer weiter weg fliegt, sieht
        // keine Schatten.
        CascadeShadowConfig {
            minimum_distance: SHADOW_START,
            ..CascadeShadowConfigBuilder {
                num_cascades: 2,
                first_cascade_far_bound: 60.0,
                maximum_distance: 180.0,
                ..default()
            }
            .build()
        },
    ));
    commands.spawn((
        Fill,
        DirectionalLight::default(),
        Transform::from_xyz(20.0, 30.0, -40.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

pub struct DaylightPlugin;

impl Plugin for DaylightPlugin {
    fn build(&self, app: &mut App) {
        let now = Lighting::at(LightMode::Fixed, SimTime::ZERO);
        app.init_resource::<LightMode>()
            .init_resource::<ShownLight>()
            .init_resource::<Lit>()
            .init_resource::<Lamps>()
            .insert_resource(ClearColor(now.sky))
            .insert_resource(GlobalAmbientLight {
                color: AMBIENT_COLOR,
                brightness: now.ambient,
                ..default()
            })
            .add_systems(Update, keys.in_set(KeySet))
            .add_systems(
                Update,
                show.after(BridgeSet::Tick)
                    .after(KeySet)
                    .before(graybox::apply_cut)
                    .before(apply),
            )
            .add_systems(
                Update,
                apply
                    .after(BridgeSet::Scene)
                    .after(KeySet)
                    // Von dort kommt der Fuß des Spielers.
                    .after(crate::doors::update)
                    .run_if(resource_exists::<LightMap>),
            );
    }
}

/// Wovon das Licht eines Orts abhängt: Helligkeit draußen, im Raum dazu sein
/// Tageslichtanteil und die Stärke der Lampe, wie in [`texel`].
type Seen = (u16, Option<(u16, f32)>);

/// Woraus die Lichttextur zuletzt entstand, je Ort in der Reihenfolge von
/// [`LightMap::places`]. Alle Texel zu rechnen, kostet mehr als der ganze Rest von
/// [`apply`], und meist ändert sich keiner: Draußen dauert ein Schritt bei 1× Sekunden,
/// und Lampen blenden nur in wenigen Räumen über.
#[derive(Default)]
pub struct Painted {
    map: Option<AssetId<Image>>,
    seen: Vec<Seen>,
}

/// Setzt alles Licht auf den Moment, den das Bild zeigt.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn apply(
    shown: Res<ShownLight>,
    (time, clock): (Res<Time<Real>>, Res<Clockwork>),
    (mut lamps, mut frame, mut shown_lit): (ResMut<Lamps>, Local<u32>, ResMut<Lit>),
    mut painted: Local<Painted>,
    sim: Res<Sim>,
    scene: Res<CurrentScene>,
    content: Res<Content>,
    (doors, locks): (Res<Doors>, Option<Res<Locks>>),
    rooms: Res<Rooms>,
    map: Res<LightMap>,
    mut images: ResMut<Assets<Image>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    mut sun: Single<(&mut DirectionalLight, &mut Transform, &mut Visibility), With<Sun>>,
    mut fill: Single<(&mut DirectionalLight, &mut Visibility), (With<Fill>, Without<Sun>)>,
) {
    // Arbeitslicht hängt von nichts ab. Nur wer Schalter bedient, will wissen, was an ist.
    let mode = shown.0;
    let plays = locks.is_some_and(|l| l.active());
    let now = sim.0.now();
    let (layout, registry) = (&content.layout, &content.registry);
    let lights = (mode == LightMode::Day || plays).then(|| {
        let steers = autopilot::steers(&sim.0, &clock);
        let foot = (doors.player()).filter(|_| !(steers && sim.0.player_sleeps()));
        let viewer = foot.map(|foot| Viewer {
            foot_mm: foot.to_array().map(|m| meters_to_mm(f64::from(m))),
            // In Aufnahmen drückt niemand den Schalter.
            by_hand: plays && !steers && !clock.held,
        });
        let hand = |place| sim.0.lamp_by_hand(place);
        room_lights(&scene.0, layout, registry, &rooms.0, now, viewer, hand)
    });
    if let (LightMode::Fixed, Some(lights)) = (mode, &lights) {
        lamps.settle(lights);
        shown_lit.set_if_neq(Lit(lamps.lit()));
    }
    if mode == LightMode::Fixed && !shown.is_changed() {
        return;
    }
    let light = Lighting::at(mode, now);
    clear.0 = light.sky;
    ambient.brightness = light.ambient;
    // Ein Licht ohne Stärke ist aus: Es kostet dann keine Schatten. Nur in den ersten
    // Bildern bleibt die Sonne an, auch nachts. So entsteht die Pipeline der Schatten beim
    // Start und nicht mitten im Spiel, bei Sonnenaufgang oder mit `T`.
    let warm_up = *frame < WARM_UP_FRAMES && !clock.held;
    *frame += u32::from(warm_up);
    let lit = |on: bool| match on {
        true => Visibility::Inherited,
        false => Visibility::Hidden,
    };
    let (lamp, transform, visibility) = &mut *sun;
    (lamp.illuminance, lamp.color) = (light.sun_lux, light.sun_color);
    transform.set_if_neq(light.sun);
    visibility.set_if_neq(lit(warm_up || light.sun_lux > 0.0));
    let (lamp, visibility) = &mut *fill;
    lamp.illuminance = light.fill_lux;
    visibility.set_if_neq(lit(light.fill_lux > 0.0));

    if mode == LightMode::Fixed {
        map.paint(&mut images, |_, _| LinearRgba::BLACK);
        *painted = Painted::default();
        // Hier läuft keine Restzeit ab. Zurück im Tageslicht stehen alle Lampen gleich
        // richtig, wie beim Start.
        if !plays {
            *lamps = Lamps::default();
        }
        return;
    }
    let lights = lights.unwrap_or_default();
    let outside = sky(now).outside;
    let dt = (!clock.held).then(|| time.delta_secs());
    lamps.step(&lights, dt, holds(clock.scale));
    shown_lit.set_if_neq(Lit(lamps.lit()));
    let room = |place: PlaceId| {
        let i = lights.binary_search_by_key(&place, |l| l.place).ok()?;
        Some((lights[i].share, lamps.of(place)))
    };
    let seen: Vec<Seen> = (map.places())
        .map(|place| (outside, place.and_then(room)))
        .collect();
    // Nach dem Laden ist die Textur eine andere und noch schwarz.
    let known = painted.map == Some(map.id());
    map.paint_lamps(
        &mut images,
        |i| !known || painted.seen.get(i) != Some(&seen[i]),
        |place, facing| texel(outside, place.and_then(room), facing),
        |place| match place {
            Some(place) => room(place).map_or(0.0, |(_, lamp)| lamp),
            None => street_lamps(outside),
        },
    );
    *painted = Painted {
        map: Some(map.id()),
        seen,
    };
}

#[cfg(test)]
mod tests;
