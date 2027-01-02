//! Sonnenbahn und Raumlicht (Issue #126): Zahlen für das Licht der Ansicht.
//!
//! Alles rein und in ganzen Zahlen. Das Ergebnis hängt nur vom Zeitpunkt und
//! von den Positionen ab, nie vom Weg dorthin; die Regel kennt keinen Nachlauf.
//! Die Simulation liest nichts davon, deshalb stehen Tabelle und Schwelle hier
//! und nicht in `balance.ron`.
//!
//! In `city_view` gleiten die Kapseln der `CurrentScene` nach einem Sprung in
//! 0,25 s zur neuen Stelle. Mit dieser Szene brennt das Licht also dort, wo man
//! die Kapsel sieht.
//!
//! [`sky`] und [`room_lights`] sind für jedes Bild gedacht. Der Tageslichtanteil
//! aus `city_graybox::room_daylight` ändert sich nie und wird einmal gerechnet.

use crate::{Scene, SceneLayout};
use city_content::{LampControl, PlaceMeta, Registry};
use city_core::{PlaceId, SimTime};
use city_graybox::RoomDaylight;
use city_graybox::coords::meters_to_mm;
use std::collections::BTreeSet;

/// Himmel zu einer Uhrzeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sky {
    /// Außenhelligkeit in ‰, 0 bis 1000.
    pub outside: u16,
    /// Höhe der Sonne über dem Horizont in Hundertstelgrad, nachts negativ.
    pub altitude_cdeg: i32,
    /// Richtung zur Sonne in Hundertstelgrad, `[0, 36 000)`: 0 = Norden (−Z),
    /// 9 000 = Osten (+X), 18 000 = Süden (+Z). Anders als
    /// [`crate::AgentVisual::yaw`] im Uhrzeigersinn.
    pub azimuth_cdeg: i32,
}

/// Abstand der Stützpunkte von [`MORNING`].
const STEP: u64 = SimTime::TICKS_PER_HOUR / 2;
const NOON: u64 = SimTime::TICKS_PER_DAY / 2;
/// Voller Kreis in Hundertstelgrad.
const CIRCLE_CDEG: i32 = 36_000;

/// Stützpunkte je halbe Stunde von 00:00 bis 12:00: (Außenhelligkeit ‰, Höhe,
/// Azimut in Hundertstelgrad). Der Nachmittag spiegelt.
///
/// Gerechnet für 52,5° Nord und die Deklination −18,4° (Mitte November), in
/// wahrer Sonnenzeit und ohne Brechung der Luft. Die Helligkeit steigt weich
/// von 0 bei 6° unter dem Horizont auf 1000 bei 15° darüber.
///
/// Vorläufig, Frage an Peter: Datum, Breite und Mittag genau um 12:00.
const MORNING: [(i32, i32, i32); 25] = [
    (0, -5_590, 0),
    (0, -5_540, 1_260),
    (0, -5_394, 2_466),
    (0, -5_164, 3_581),
    (0, -4_865, 4_590),
    (0, -4_513, 5_496),
    (0, -4_121, 6_312),
    (0, -3_702, 7_053),
    (0, -3_263, 7_736),
    (0, -2_813, 8_376),
    (0, -2_357, 8_983),
    (0, -1_902, 9_570),
    (0, -1_450, 10_145),
    (0, -1_008, 10_716),
    (0, -579, 11_289), // 07:00
    (110, -168, 11_871),
    (340, 220, 12_468),
    (590, 581, 13_083),
    (810, 909, 13_720),
    (940, 1_200, 14_380),
    (1_000, 1_447, 15_066), // 10:00
    (1_000, 1_645, 15_775),
    (1_000, 1_791, 16_504),
    (1_000, 1_880, 17_248),
    (1_000, 1_910, 18_000), // 12:00
];

/// Himmel zur Uhrzeit von `at`, jeden Tag gleich (feste Jahreszeit
/// Spätherbst). Zwischen den Stützpunkten linear, abgerundet.
pub fn sky(at: SimTime) -> Sky {
    let tick = at.tick_of_day();
    let mirrored = tick.min(SimTime::TICKS_PER_DAY - tick);
    let i = (mirrored / STEP) as usize;
    let (from, to) = (MORNING[i], MORNING[(i + 1).min(MORNING.len() - 1)]);
    let (rest, step) = ((mirrored % STEP) as i32, STEP as i32);
    let mix = |a: i32, b: i32| a + (b - a) * rest / step;
    let azimuth = mix(from.2, to.2);
    Sky {
        outside: mix(from.0, to.0) as u16,
        altitude_cdeg: mix(from.1, to.1),
        azimuth_cdeg: if tick > NOON {
            // Kurz vor Mitternacht ist der Azimut abgerundet 0.
            (CIRCLE_CDEG - azimuth) % CIRCLE_CDEG
        } else {
            azimuth
        },
    }
}

/// Unter diesem Tageslicht im Raum (‰) brennt bei Belegung Licht
/// (Peter, 2026-12-22).
pub const LIGHT_BELOW: u16 = 150;

/// Brennt in einem Raum Licht? `open`: Laden während der Öffnungszeit, auch
/// leer. Sonst nur bei Belegung und wenn Außenhelligkeit mal Tageslichtanteil
/// (beide ‰) unter [`LIGHT_BELOW`] liegt.
pub fn room_light_on(occupied: bool, open: bool, outside: u16, share: u16) -> bool {
    open || (occupied && is_dark(outside, share))
}

fn is_dark(outside: u16, share: u16) -> bool {
    u32::from(outside) * u32::from(share) / 1_000 < u32::from(LIGHT_BELOW)
}

/// Licht eines Raums. Eine Lampe mit Schalter bleibt manchmal nur an, wenn sie es schon ist;
/// was vorher war, weiß die Ansicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoomLight {
    pub place: PlaceId,
    /// Tageslichtanteil in ‰.
    pub share: u16,
    pub on: bool,
    /// Ein Bewohner geht hindurch oder hinaus: Er macht kein Licht, lässt es aber an, bis er
    /// draußen ist.
    pub passing: bool,
    /// Der Spieler ist hier und hat nichts verstellt: Es bleibt, wie es war.
    pub attended: bool,
}

impl RoomLight {
    /// Raum, dessen Lampe aus ist.
    pub const fn off(place: PlaceId, share: u16) -> Self {
        Self {
            place,
            share,
            on: false,
            passing: false,
            attended: false,
        }
    }
}

/// Wer in First-Person durch das Viertel geht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewer {
    /// Sein Fußpunkt.
    pub foot_mm: [i32; 3],
    /// Er bedient Schalter selbst. Sonst zählt er wie ein Bewohner: im Autopilot und in
    /// Läufen ohne Spieler.
    pub by_hand: bool,
}

/// Licht aller Räume aus `daylight`, in derselben Reihenfolge (nach
/// `PlaceId`). Wie ein Raum geschaltet wird, sagt [`PlaceMeta::lamp`] (Notiz 0068):
///
/// - **Schalter:** Die Stellung des Spielers gilt vor allem anderen (`hand`). Sonst macht
///   Licht, wer im Dunkeln wach in seinem Raum ist oder dorthin geht. Wer nur hindurchgeht,
///   macht keins.
/// - **Zeitlicht** im Treppenhaus: brennt auf allen dunklen Stockwerken, solange auf einem
///   davon jemand ist (Peter, 2027-01-01). Der Keller zählt für sich.
/// - **Laden:** ein öffentlicher Raum mit Öffnungszeiten. Ob er offen ist, sagt
///   `OpeningHours::is_open`, auch wenn die Simulation einmal früher für Kunden schließt.
///   Danach wie ein Zeitlicht. Vorläufig, Frage an Peter: diese Zeiten sowie Tafel und
///   Maklerbüro als Läden.
///
/// Es zählt die Position, nicht [`crate::AgentVisual::place`]: Unterwegs ist das noch der
/// Ort, von dem jemand kommt. Schlafende zählen nicht (Peter, 2026-12-22), wer in der
/// Außenwelt ist, auch nicht.
///
/// [`PlaceMeta::lamp`]: city_content::PlaceMeta::lamp
#[allow(clippy::too_many_arguments)]
pub fn room_lights(
    scene: &Scene,
    layout: &SceneLayout,
    registry: &Registry,
    daylight: &[RoomDaylight],
    at: SimTime,
    viewer: Option<Viewer>,
    hand: impl Fn(PlaceId) -> Option<bool>,
) -> Vec<RoomLight> {
    let outside = sky(at).outside;
    // Wer in einem Raum ist, und wer davon bleibt.
    let (mut inside, mut using) = (BTreeSet::new(), BTreeSet::new());
    for a in scene.agents.iter().filter(|a| !a.asleep) {
        let foot = [a.position.x, a.position.y, a.position.z].map(|m| meters_to_mm(f64::from(m)));
        if let Some(place) = layout.place_at_mm(foot) {
            inside.insert(place);
            if place == a.bound_for.unwrap_or(a.place) {
                using.insert(place);
            }
        }
    }
    let mut attended = None;
    if let Some(viewer) = viewer
        && let Some(place) = layout.place_at_mm(viewer.foot_mm)
    {
        inside.insert(place);
        match viewer.by_hand {
            true => attended = Some(place),
            false => _ = using.insert(place),
        }
    }
    let places = registry.district_layout(&layout.district);
    // Ein Zeitlicht schaltet alle Räume einer Art im Haus zugleich.
    let circuit = |meta: &PlaceMeta| {
        let timed = meta.lamp() == Some(LampControl::Timer);
        let building = meta.building_id.clone().filter(|_| timed)?;
        Some((building, meta.kind.clone()))
    };
    let meta_of = |place| places.and_then(|d| d.place_meta(place));
    let timed: BTreeSet<(String, String)> = (inside.iter())
        .filter_map(|&place| circuit(meta_of(place)?))
        .collect();
    let light = |r: &RoomDaylight| {
        let meta = meta_of(r.place);
        let on = |occupied, open| room_light_on(occupied, open, outside, r.permille);
        let base = RoomLight::off(r.place, r.permille);
        let present = inside.contains(&r.place);
        match meta.and_then(PlaceMeta::lamp) {
            Some(LampControl::Switch) => match hand(r.place) {
                Some(on) => RoomLight { on, ..base },
                None => RoomLight {
                    on: on(using.contains(&r.place), false),
                    passing: on(present && attended != Some(r.place), false),
                    attended: attended == Some(r.place),
                    ..base
                },
            },
            Some(LampControl::Hours) => {
                let hours = meta.and_then(|m| m.opening_hours.as_ref());
                RoomLight {
                    on: on(present, hours.is_some_and(|h| h.is_open(at))),
                    ..base
                }
            }
            Some(LampControl::Timer) | None => {
                let used = (meta.and_then(circuit)).is_some_and(|c| timed.contains(&c));
                RoomLight {
                    on: on(present || used, false),
                    ..base
                }
            }
        }
    };
    daylight.iter().map(light).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alle Ticks eines Tages, dazu der erste des nächsten.
    fn day() -> impl Iterator<Item = SimTime> {
        (0..=SimTime::TICKS_PER_DAY).map(SimTime::from_ticks)
    }

    #[test]
    fn sonne_im_spaetherbst() {
        let noon = sky(SimTime::at(0, 12, 0));
        assert_eq!(noon.outside, 1_000);
        // 90° − 52,5° − 18,4°, genau im Süden.
        assert_eq!((noon.altitude_cdeg, noon.azimuth_cdeg), (1_910, 18_000));

        let mut last = sky(SimTime::ZERO);
        for at in day() {
            let s = sky(at);
            // Stetig: je Tick höchstens eine Einheit, auch um Mitternacht.
            let turn = (s.azimuth_cdeg - last.azimuth_cdeg).rem_euclid(CIRCLE_CDEG);
            assert!(s.outside.abs_diff(last.outside) <= 1, "{at:?}");
            assert!(
                s.altitude_cdeg.abs_diff(last.altitude_cdeg) <= 1,
                "{at:?}: {s:?}"
            );
            assert!(turn <= 1, "{at:?}: {s:?}");
            assert!((0..CIRCLE_CDEG).contains(&s.azimuth_cdeg), "{at:?}: {s:?}");
            // Bis mittags steigend, danach gespiegelt.
            let tick = at.ticks();
            if tick <= NOON {
                assert!(s.outside >= last.outside && s.altitude_cdeg >= last.altitude_cdeg);
            }
            assert!(tick == NOON || s.altitude_cdeg < noon.altitude_cdeg);
            let other = sky(SimTime::from_ticks(SimTime::TICKS_PER_DAY - tick));
            assert_eq!(
                (s.outside, s.altitude_cdeg),
                (other.outside, other.altitude_cdeg)
            );
            assert_eq!((s.azimuth_cdeg + other.azimuth_cdeg) % CIRCLE_CDEG, 0);
            // Nachts dunkel, tagsüber hell; vormittags steht die Sonne im Osten.
            let dark = !(SimTime::at(0, 7, 0)..SimTime::at(0, 17, 0)).contains(&at);
            assert!(!dark || s.outside == 0, "{at:?}: {s:?}");
            assert!(dark || (s.azimuth_cdeg <= 18_000) == (tick <= NOON));
            // Jeder Tag gleich.
            for later in [1, 6, 200] {
                assert_eq!(sky(at + later * SimTime::TICKS_PER_DAY), s);
            }
            last = s;
        }
        for (h, m, outside) in [(7, 30, 110), (8, 15, 465), (15, 45, 465), (16, 30, 110)] {
            assert_eq!(sky(SimTime::at(1, h, m)).outside, outside, "{h}:{m}");
        }
    }

    /// Jede halbe Stunde des Tages gegen die Formeln für Höhe und Azimut, auf
    /// 0,01°. Die Helligkeit folgt der Höhe über `smoothstep`, auf 10 ‰ gerundet.
    #[test]
    fn stuetzpunkte_nach_formel() {
        let (lat, decl) = (52.5_f64.to_radians(), (-18.4_f64).to_radians());
        for i in 0..48_u64 {
            let hour_angle = (i as f64 * 7.5 - 180.0).to_radians();
            // Richtung zur Sonne nach Osten, Norden und oben.
            let east = -decl.cos() * hour_angle.sin();
            let north = lat.cos() * decl.sin() - lat.sin() * decl.cos() * hour_angle.cos();
            let up = lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos();
            let altitude = up.asin().to_degrees();
            let azimuth = east.atan2(north).to_degrees();
            let x = ((altitude + 6.0) / 21.0).clamp(0.0, 1.0);
            let outside = 1_000.0 * x * x * (3.0 - 2.0 * x);

            let s = sky(SimTime::from_ticks(i * STEP));
            let clock = format!("{}:{:02}", i / 2, i % 2 * 30);
            let high = f64::from(s.altitude_cdeg) - 100.0 * altitude;
            assert!(high.abs() <= 1.0, "{clock}: {s:?}, Höhe {altitude}");
            // Auch über Norden hinweg der kurze Weg.
            let turn = (f64::from(s.azimuth_cdeg) - 100.0 * azimuth + 18_000.0)
                .rem_euclid(f64::from(CIRCLE_CDEG))
                - 18_000.0;
            assert!(turn.abs() <= 1.0, "{clock}: {s:?}, Azimut {azimuth}");
            let bright = f64::from(s.outside) - outside;
            assert!(bright.abs() <= 5.0, "{clock}: {s:?}, außen {outside}");
        }
    }

    /// Aufgang und Untergang, unabhängig nachgerechnet: `cos t = −tan φ · tan δ`
    /// gibt 07:42:48 und 16:17:12, `cos A = sin δ / cos φ` die Richtung 121,2°.
    /// Zwischen den Stützpunkten ist die Tabelle auf eine halbe Minute genau.
    #[test]
    fn sonnenaufgang_nach_formel() {
        let up = day().find(|&t| sky(t).altitude_cdeg >= 0).unwrap();
        let exact = SimTime::at(0, 7, 42) + 48 * SimTime::TICKS_PER_SECOND;
        let half_minute = SimTime::TICKS_PER_MINUTE / 2;
        assert!(
            up.ticks().abs_diff(exact.ticks()) <= half_minute,
            "{} Ticks nach 07:42:48",
            up.ticks() as i64 - exact.ticks() as i64
        );
        assert!((sky(up).azimuth_cdeg - 12_123).abs() <= 10, "{:?}", sky(up));
    }

    #[test]
    fn raumlicht_regel() {
        const DARK: u16 = 0;
        const BRIGHT: u16 = 1_000;
        for (occupied, open, outside, share, on, why) in [
            (true, false, DARK, 1_000, true, "belegt und dunkel"),
            (true, false, BRIGHT, 1_000, false, "belegt und hell"),
            (false, false, DARK, 1_000, false, "leer und dunkel"),
            (false, false, BRIGHT, 1_000, false, "leer und hell"),
            (false, true, DARK, 1_000, true, "Laden offen, leer, dunkel"),
            (false, true, BRIGHT, 1_000, true, "Laden offen, leer, hell"),
            (true, true, BRIGHT, 1_000, true, "Laden offen, belegt, hell"),
            (true, false, BRIGHT, 0, true, "Keller mittags belegt"),
            (false, false, BRIGHT, 0, false, "Keller leer"),
            (true, false, BRIGHT, 150, false, "genau an der Schwelle"),
            (true, false, BRIGHT, 149, true, "knapp darunter"),
            (true, false, 150, 1_000, false, "Schwelle von außen"),
            (true, false, 299, 500, true, "149,5 ‰"),
        ] {
            assert_eq!(room_light_on(occupied, open, outside, share), on, "{why}");
        }
    }

    /// Wann in einem belegten Raum das Licht morgens aus- und nachmittags
    /// wieder angeht, auf die Minute, je Tageslichtanteil in `mini`.
    #[test]
    fn schaltzeiten() {
        for (share, off, on) in [
            (1_000, "07:36", "16:25"),
            (833, "07:40", "16:21"), // Schlafzimmer an der Ecke
            (723, "07:43", "16:18"), // Wohnzimmer an der Ecke
            (361, "08:10", "15:51"), // Wohnzimmer in der Mitte
            (288, "08:22", "15:39"), // Gemeindesaal
        ] {
            let lit = |t: &SimTime| room_light_on(true, false, sky(*t).outside, share);
            let minutes = (0..24 * 60).map(|m| SimTime::at(0, 0, m));
            let bright: Vec<SimTime> = minutes.filter(|t| !lit(t)).collect();
            let clock = |t: SimTime| format!("{:02}:{:02}", t.hour(), t.minute());
            let (first, last) = (bright[0], *bright.last().unwrap());
            assert_eq!(bright.len() as u64, (last - first) / 120 + 1, "{share}");
            assert_eq!((clock(first), clock(last + 120)), (off.into(), on.into()));
        }
    }
}
