use super::*;
use city_content::LampControl;
use city_core::TimeScale;

use crate::graybox::{GrayPart, Look, ViewCut, apply_cut};
use crate::light::tests::{painted, town, town_with};
use crate::models::ModelSet;
use crate::player::ViewMode;
use crate::player::tests::{key, tap};

fn times() -> impl Iterator<Item = SimTime> {
    (0..=24 * 60).map(|minute| SimTime::at(1, 0, minute))
}

/// Höhe der Sonne in Grad.
fn altitude(at: SimTime) -> f32 {
    sky(at).altitude_cdeg as f32 / 100.0
}

/// Unter dem Horizont ist die Sonne aus. Mittags kommt ihr Licht aus Süden (+Z),
/// morgens aus Osten (+X), abends aus Westen, immer von oben und nie aus Norden. Darauf
/// verlässt sich `drawn_faces`, auch beim Arbeitslicht.
#[test]
fn sonne_nie_von_unten() {
    let fixed = -*Lighting::at(LightMode::Fixed, SimTime::ZERO).sun.forward();
    assert!(fixed.y > 0.0 && fixed.z > 0.0, "{fixed}");
    for at in times() {
        let l = Lighting::at(LightMode::Day, at);
        assert_eq!(l.sun_lux == 0.0, altitude(at) <= 0.0, "{at:?}: {l:?}");
        assert!(l.sun_lux >= 0.0 && l.sun_lux <= SUN_LUX);
        // Das Licht fällt nach vorn.
        let from = -*l.sun.forward();
        assert!(
            l.sun_lux == 0.0 || from.y > 0.0 && from.z > 0.0,
            "{at:?}: {from}"
        );
        assert_eq!((l.ambient, l.fill_lux), (0.0, 0.0));
    }
    let from = |h, m| {
        -*Lighting::at(LightMode::Day, SimTime::at(1, h, m))
            .sun
            .forward()
    };
    let noon = from(12, 0);
    assert!(noon.z > 0.9 && noon.x.abs() < 1e-3, "{noon}");
    assert!(
        (noon.y - 19.1_f32.to_radians().sin()).abs() < 1e-3,
        "{noon}"
    );
    let (morning, evening) = (from(8, 0), from(16, 0));
    assert!(morning.x > 0.8 && evening.x < -0.8, "{morning} {evening}");
}

/// Auch im Zeitraffer läuft das Licht glatt: Zwischen zwei Minuten der Spielzeit
/// ändern sich Richtung, Stärke, Farbe und Himmel nur wenig. Bei 120× ist das 1/30 s,
/// ein Bild bei 30 Bildern/s. Je Sekunde ändert sich also viel; dass nichts blitzt,
/// liegt am Verlauf: Bis zum Mittag wird es nur heller, danach nur dunkler.
#[test]
fn sonne_und_himmel_laufen_glatt() {
    let day = |at| Lighting::at(LightMode::Day, at);
    let far = |a: Color, b: Color| {
        let (a, b) = (a.to_srgba().to_vec3(), b.to_srgba().to_vec3());
        (a - b).abs().max_element()
    };
    let noon = SimTime::at(1, 12, 0);
    let mut last = day(SimTime::at(1, 0, 0));
    for at in times() {
        let l = day(at);
        assert!((l.sun_lux - last.sun_lux).abs() < 0.03 * SUN_LUX, "{at:?}");
        // Nachts ist sie aus, da zählt ihre Richtung nicht.
        let turn = l.sun.forward().angle_between(*last.sun.forward());
        assert!(turn.to_degrees() < 0.3, "{at:?}: {turn}");
        assert!(far(l.sky, last.sky) < 0.03, "{at:?}: {:?}", l.sky);
        assert!(far(l.sun_color, last.sun_color) < 0.02, "{at:?}");
        let brighter = [
            l.sun_lux - last.sun_lux,
            l.sky.luminance() - last.sky.luminance(),
        ];
        let sign = if at <= noon { 1.0 } else { -1.0 };
        assert!(
            brighter.iter().all(|d| d * sign >= 0.0),
            "{at:?}: {brighter:?}"
        );
        last = l;
    }
    // Innerhalb der Minute auch: je Tick höchstens 0,02°.
    for tick in 0..2 * SimTime::TICKS_PER_MINUTE {
        let l = day(SimTime::at(1, 8, 10) + tick);
        let next = day(SimTime::at(1, 8, 10) + tick + 1);
        let turn = l.sun.forward().angle_between(*next.sun.forward());
        assert!(turn.to_degrees() < 0.05, "{turn}");
        assert!((l.sun_lux - next.sun_lux).abs() < 0.0025 * SUN_LUX);
    }
}

/// Räume bekommen mittags deutlich weniger Himmelslicht als draußen, und nachts ist ein Raum mit Lampe viel heller als einer ohne. Das Restlicht
/// ist rund ein Achtel von einem Boden mittags in der Sonne; im Bild wird daraus ein
/// Zehntel, denn Bevys Farbkurve dunkelt Dunkles weiter ab.
#[test]
fn helligkeit_je_raum() {
    let (bright, dark, lamp) = ((1_000, 0.0), (0, 0.0), (0, 1.0));
    for facing in Facing::ALL {
        let light = |outside, room| texel(outside, room, facing).luminance();
        let (day, night) = (light(1_000, None), light(0, None));
        assert!(night > 0.2 * day && night < 0.3 * day);
        assert!(light(1_000, Some(bright)) < 0.7 * day);
        // Ohne Fenster ist es am Tag so dunkel wie nachts.
        assert_eq!(light(1_000, Some(dark)), night);
        // Eine Lampe ist heller als der volle Himmel und passt noch in die
        // Textur: Abgeschnitten wäre sie weniger warm.
        assert!(light(0, Some(lamp)) > day, "{facing:?}");
        // Nur das Licht der Lampe ist warm.
        let [cold, warm] = [dark, lamp].map(|r| texel(0, Some(r), facing));
        assert!(cold.blue > cold.red && warm.red > 1.4 * warm.blue);
        assert!(warm.red < 1.0);
    }
    // Bevy teilt die Lux einer Sonne durch π, wenn sie auf eine matte Fläche fällt.
    let noon = Lighting::at(LightMode::Day, SimTime::at(1, 12, 0));
    let sun = noon.sun_lux * -noon.sun.forward().y / std::f32::consts::PI;
    let up = |outside| texel(outside, None, Facing::Up).luminance() * TEXEL_BRIGHTNESS;
    let share = up(0) / (up(1_000) + sun);
    assert!((0.11..0.14).contains(&share), "{share}");
}

/// Bei Sonnenaufgang ist der Boden schon deutlich heller als nachts, und das Licht
/// kommt und geht ohne Sprung: je Minute um höchstens 2 % des vollen Himmels.
#[test]
fn morgens_wird_es_zuegig_hell() {
    let ground = |at| texel(city_scene::light::sky(at).outside, None, Facing::Up).luminance();
    let (night, noon) = (ground(SimTime::at(1, 0, 0)), ground(SimTime::at(1, 12, 0)));
    let share = |at| (ground(at) - night) / (noon - night);
    let sunrise = share(SimTime::at(1, 7, 45));
    assert!((0.55..0.65).contains(&sunrise), "{sunrise}");
    assert_eq!(share(SimTime::at(1, 6, 59)), 0.0);
    assert_eq!(share(SimTime::at(1, 17, 1)), 0.0);
    let mut last = share(SimTime::at(1, 0, 0));
    for at in times() {
        let now = share(at);
        assert!((now - last).abs() < 0.02, "{at:?}: {last} {now}");
        last = now;
    }
}

/// Im Zeitraffer blinkt keine Lampe: Schaltet sie fünf- oder sechsmal je Sekunde an und
/// aus, schwankt sie nur wenig um die Mitte. Ein einzelner Druck auf den Schalter wirkt
/// trotzdem gleich, in Aufnahmen sofort.
#[test]
fn lampen_blinken_nicht() {
    let light = |on| {
        [RoomLight {
            on,
            ..RoomLight::off(PlaceId(1), 0)
        }]
    };
    let frame = Some(1.0 / 60.0);
    let mut lamps = Lamps::default();
    // Beim Start gleich richtig.
    lamps.step(&light(true), frame, false);
    assert_eq!(lamps.of(PlaceId(1)), 1.0);
    for frames in [6, 5] {
        let mut seen = Vec::new();
        for i in 0..240 {
            lamps.step(&light(i / frames % 2 == 0), frame, false);
            seen.push(lamps.of(PlaceId(1)));
        }
        let late = &seen[120..];
        let max = late.iter().copied().fold(0.0, f32::max);
        let min = late.iter().copied().fold(1.0, f32::min);
        assert!(max - min < 0.25, "{min} bis {max}");
    }

    lamps.step(&light(false), None, false);
    assert_eq!(lamps.of(PlaceId(1)), 0.0);
    for _ in 0..30 {
        lamps.step(&light(true), frame, false);
    }
    assert!(lamps.of(PlaceId(1)) > 0.85);
    for _ in 0..120 {
        lamps.step(&light(true), frame, false);
    }
    assert_eq!(lamps.of(PlaceId(1)), 1.0);
}

/// Wer hindurch- oder hinausgeht, macht kein Licht, lässt es aber an, bis er draußen ist.
/// Der Spieler ändert nichts, solange er nur da ist. Eine Aufnahme kennt kein Vorher.
#[test]
fn was_an_ist_bleibt_an() {
    let off = RoomLight::off(PlaceId(1), 0);
    let on = RoomLight { on: true, ..off };
    let passing = RoomLight {
        passing: true,
        ..off
    };
    let attended = RoomLight {
        attended: true,
        ..off
    };
    for (steps, want) in [
        (vec![off, passing], false),
        (vec![on, passing, passing], true),
        (vec![on, passing, off], false),
        (vec![passing], true),
        (vec![off, attended], false),
        (vec![attended], false),
        (vec![on, attended, attended], true),
        (vec![on, attended, off, attended], false),
    ] {
        for fixed in [false, true] {
            let mut lamps = Lamps::default();
            for l in &steps {
                match fixed {
                    true => lamps.settle(&[*l]),
                    false => lamps.step(&[*l], Some(0.1), false),
                }
            }
            assert_eq!(lamps.lit().contains(&PlaceId(1)), want, "{steps:?} {fixed}");
        }
    }
    let mut lamps = Lamps::default();
    for (l, want) in [(passing, 1.0), (off, 0.0), (passing, 1.0), (attended, 0.0)] {
        lamps.step(&[l], None, false);
        assert_eq!(lamps.of(PlaceId(1)), want, "{l:?}");
    }
}

/// Zählt an einer Folge von Helligkeiten die Wechsel um mehr als 20 %: jedes Mal, wenn
/// es seit dem letzten Umkehrpunkt so viel heller **oder** dunkler wird. Einmal
/// aufblitzen sind also zwei Wechsel.
#[derive(Default)]
struct Swings {
    /// Dunkelster und hellster Wert seit dem letzten Wechsel.
    range: Option<(f32, f32)>,
    /// Ging der letzte Wechsel nach oben?
    up: Option<bool>,
    /// Bilder, in denen ein Wechsel voll war.
    at: Vec<usize>,
}

impl Swings {
    fn see(&mut self, frame: usize, light: f32) {
        let (lo, hi) = self.range.unwrap_or((light, light));
        let (lo, hi) = (lo.min(light), hi.max(light));
        self.range = Some((lo, hi));
        let up = light > 1.2 * lo;
        if !up && 1.2 * light >= hi {
            return;
        }
        // Weiter in dieselbe Richtung gehört noch zum selben Wechsel.
        if self.up != Some(up) {
            self.at.push(frame);
        }
        (self.up, self.range) = (Some(up), Some((light, light)));
    }

    /// Meiste Wechsel in einer Echtsekunde, egal wann sie beginnt.
    fn worst(&self, fps: usize) -> usize {
        let from = |&start: &usize| {
            let window = start..start + fps;
            self.at.iter().filter(|f| window.contains(f)).count()
        };
        self.at.iter().map(from).max().unwrap_or(0)
    }
}

/// Egal, wie Bewohner kommen und gehen: Mit Nachleuchten gibt es in keiner Sekunde mehr
/// als zwei Wechsel, bei jeder Bildrate. Ohne sind es mehr.
#[test]
fn nachleuchten_begrenzt_die_wechsel() {
    let worst = |fps: usize, on: usize, off: usize, holds: bool| {
        let mut lamps = Lamps::default();
        let mut seen = Swings::default();
        for frame in 0..20 * fps {
            let light = [RoomLight {
                on: frame % (on + off) < on,
                ..RoomLight::off(PlaceId(1), 0)
            }];
            lamps.step(&light, Some(1.0 / fps as f32), holds);
            let room = Some((0, lamps.of(PlaceId(1))));
            seen.see(frame, texel(0, room, Facing::Up).luminance());
        }
        seen.worst(fps)
    };
    for fps in [10, 30, 60, 144] {
        let mut before = 0;
        // Von einem Bild bis zu zwei Sekunden, in Schritten von rund 10 %.
        let steps = || std::iter::successors(Some(1), |n| Some(n + 1 + n / 10));
        for off in steps().take_while(|&n| n <= 2 * fps) {
            for on in [1, fps / 10, fps / 2] {
                let now = worst(fps, on, off, true);
                assert!(now <= 2, "{now} bei {fps} Bildern/s, {on} an, {off} aus");
                before = before.max(worst(fps, on, off, false));
            }
        }
        assert!(before > 4, "{before} bei {fps} Bildern/s");
    }
}

/// Ein Frame der Lampe, wie er bei 1× und 5× immer schon war.
fn plain_step(level: f32, on: bool, dt: f32) -> f32 {
    let want = f32::from(on);
    let level = want + (level - want) * (-dt / 0.25).exp();
    match (level - want).abs() < 0.002 {
        true => want,
        false => level,
    }
}

/// Bei 1× und 5× leuchtet nichts nach, auch nicht gleich nach dem Zeitraffer.
#[test]
fn ohne_zeitraffer_kein_nachleuchten() {
    let scales = [
        (TimeScale::X1, false),
        (TimeScale::X5, false),
        (TimeScale::X20, true),
        (TimeScale::X120, true),
        (TimeScale::Headless, false),
    ];
    for (scale, want) in scales {
        assert_eq!(holds(scale), want, "{scale:?}");
    }
    let light = |on| {
        [RoomLight {
            on,
            ..RoomLight::off(PlaceId(1), 0)
        }]
    };
    let dt = 1.0 / 60.0;
    let mut lamps = Lamps::default();
    lamps.step(&light(true), Some(dt), true);
    for _ in 0..30 {
        lamps.step(&light(false), Some(dt), true);
    }
    let mut level = lamps.of(PlaceId(1));
    assert_eq!(level, 1.0);
    for frame in 0..600 {
        let on = frame / 7 % 5 == 2;
        lamps.step(&light(on), Some(dt), false);
        level = plain_step(level, on, dt);
        assert_eq!(lamps.of(PlaceId(1)), level, "Bild {frame}");
    }
    // Wer im Dunkeln in den Zeitraffer schaltet, bekommt kein Licht.
    lamps.step(&light(true), Some(dt), false);
    lamps.step(&light(false), None, false);
    lamps.step(&light(false), Some(dt), true);
    assert_eq!(lamps.of(PlaceId(1)), 0.0);
}

/// Helligkeit eines Texels, wie sie nach dem Runden in der Textur steht.
fn rounded([r, g, b, _]: [u8; 4]) -> f32 {
    Color::srgb_u8(r, g, b).to_linear().luminance()
}

/// Helligkeit aller Räume, wie sie in der Textur steht.
fn brightness(app: &App) -> Vec<f32> {
    let map = app.world().resource::<LightMap>();
    let handle = map.lit(StandardMaterial::default()).emissive_texture;
    let images = app.world().resource::<Assets<Image>>();
    let image = images.get(&handle.unwrap()).unwrap();
    let size = image.size().as_vec2();
    let read = |place| {
        let at = (Vec2::from(map.uv(Some(place), Facing::Up)) * size).as_uvec2();
        rounded(image.pixel_bytes(at.extend(0)).unwrap().try_into().unwrap())
    };
    map.places().flatten().map(read).collect()
}

/// Licht der gezeigten Szene, in der Reihenfolge von [`brightness`].
fn scene_lights(app: &App) -> Vec<RoomLight> {
    let world = app.world();
    let content = world.resource::<Content>();
    let lights = room_lights(
        &world.resource::<CurrentScene>().0,
        &content.layout,
        &content.registry,
        &world.resource::<Rooms>().0,
        world.resource::<Sim>().0.now(),
        None,
        |_| None,
    );
    let places: Vec<_> = lights.iter().map(|l| l.place).collect();
    let map = world.resource::<LightMap>();
    assert_eq!(places, map.places().flatten().collect::<Vec<_>>());
    lights
}

/// So stünden diese Lampen in der Textur.
fn expected(app: &App, lights: &[RoomLight], levels: &[f32]) -> Vec<f32> {
    let outside = sky(app.world().resource::<Sim>().0.now()).outside;
    let lights = lights.iter().zip(levels);
    let lights = lights.map(|(l, &level)| texel(outside, Some((l.share, level)), Facing::Up));
    lights
        .map(|color| rounded(Srgba::from(color.with_alpha(1.0)).to_u8_array()))
        .collect()
}

/// Jede Lampe ganz an oder ganz aus. Wer nur durch ein Zimmer geht, lässt sie, wie sie ist;
/// in einer Aufnahme ist sie dann an.
fn settled(app: &App) -> Vec<f32> {
    let lights = scene_lights(app);
    let held = app.world().resource::<Clockwork>().held;
    let lit = &app.world().resource::<Lit>().0;
    let on = |l: &RoomLight| l.on || l.passing && (held || lit.contains(&l.place));
    let levels: Vec<_> = lights.iter().map(|l| f32::from(on(l))).collect();
    expected(app, &lights, &levels)
}

/// Bei 120× wechselt in `mini` kein Raum öfter als zweimal je Echtsekunde um mehr als
/// 20 %, gemessen an der Textur über zwei Spieltage (Issue #196). Ohne Nachleuchten
/// wären es mehr.
#[test]
fn lampen_bei_120x_ruhig() {
    const FPS: usize = 60;
    let mut app = town(SimTime::at(1, 0, 0), TimeScale::X120);
    let start = app.world().resource::<Sim>().0.now();
    let count = scene_lights(&app).len();
    let swings = || Vec::from_iter((0..count).map(|_| Swings::default()));
    let (mut shown, mut before) = (swings(), swings());
    let mut levels = vec![0.0; count];
    // Ein Spieltag dauert 48 s.
    for frame in 0..2 * 48 * FPS {
        app.update();
        for (room, light) in shown.iter_mut().zip(brightness(&app)) {
            room.see(frame, light);
        }
        let lights = scene_lights(&app);
        for (level, l) in levels.iter_mut().zip(&lights) {
            *level = plain_step(*level, l.on || l.passing, 1.0 / FPS as f32);
        }
        for (room, light) in before.iter_mut().zip(expected(&app, &lights, &levels)) {
            room.see(frame, light);
        }
    }
    let days = (app.world().resource::<Sim>().0.now() - start) as f64;
    assert!(days / SimTime::TICKS_PER_DAY as f64 > 1.99);
    let worst = |rooms: &[Swings]| rooms.iter().map(|r| r.worst(FPS)).max().unwrap();
    let (shown, before) = (worst(&shown), worst(&before));
    assert!(shown <= 2 && before > 4, "{shown} statt {before}");
}

/// Bei 1× und 5× steht in der Textur in jedem Bild dasselbe wie ohne Nachleuchten, auch
/// wenn jemand einen Raum verlässt.
#[test]
fn lampen_bei_1x_und_5x_wie_frueher() {
    for (scale, seconds) in [(TimeScale::X1, 60), (TimeScale::X5, 30)] {
        let mut app = town(SimTime::at(1, 6, 20), scale);
        // Im ersten Bild steht jede Lampe gleich richtig, `town` rechnet es schon.
        let first = scene_lights(&app);
        let mut lit: Vec<_> = first.iter().map(|l| l.on || l.passing).collect();
        let mut levels: Vec<_> = lit.iter().map(|&on| f32::from(on)).collect();
        let mut off = 0;
        for frame in 0..seconds * 60 {
            app.update();
            let lights = scene_lights(&app);
            for ((level, l), lit) in levels.iter_mut().zip(&lights).zip(&mut lit) {
                let on = l.on || l.passing && *lit;
                *level = plain_step(*level, on, 1.0 / 60.0);
                off += usize::from(*lit && !on);
                *lit = on;
            }
            let want = expected(&app, &lights, &levels);
            assert_eq!(brightness(&app), want, "{scale:?}, Bild {frame}");
        }
        assert!(off > 0, "{scale:?}: niemand hat einen Raum verlassen");
    }
}

/// Läuft bei 120× ab Di 06:00, bis ein Raum deutlich heller ist, als die Szene verlangt.
fn glowing_town() -> App {
    let mut app = town(SimTime::at(1, 6, 0), TimeScale::X120);
    let glows = |app: &App| {
        let mut rooms = brightness(app).into_iter().zip(settled(app));
        rooms.any(|(is, want)| is > 2.0 * want)
    };
    let mut frames = 0;
    while !glows(&app) {
        app.update();
        frames += 1;
        assert!(frames < 600, "nichts leuchtet nach");
    }
    app
}

/// Aufnahmen und Pause hängen nur vom Tick ab. Eine Aufnahme zeigt mitten im
/// Nachleuchten sofort den Zustand der Szene, die Pause nach dem Ablauf der Restzeit.
#[test]
fn nachleuchten_verfaelscht_weder_aufnahme_noch_pause() {
    for held in [true, false] {
        let mut app = glowing_town();
        let mut clock = app.world_mut().resource_mut::<Clockwork>();
        (clock.held, clock.paused) = (held, !held);
        app.update();
        assert_eq!(brightness(&app) == settled(&app), held);
        if !held {
            crate::player::tests::frames(&mut app, 200);
            assert_eq!(brightness(&app), settled(&app));
        }
    }
}

/// Wer mitten im Nachleuchten ins Arbeitslicht schaltet, findet danach keine Lampe mehr,
/// die in einem leeren Raum weiterbrennt, auch nicht in der Pause.
#[test]
fn arbeitslicht_beendet_das_nachleuchten() {
    for paused in [true, false] {
        let mut app = glowing_town();
        app.world_mut().resource_mut::<Clockwork>().paused = paused;
        switch(&mut app, LightMode::Fixed);
        switch(&mut app, LightMode::Day);
        assert_eq!(brightness(&app), settled(&app), "Pause: {paused}");
    }
}

/// Steht in der Textur, was herauskäme, wenn jeder Ort neu gerechnet würde?
fn all_fresh(app: &mut App) -> bool {
    let lights = scene_lights(app);
    let world = app.world_mut();
    let outside = sky(world.resource::<Sim>().0.now()).outside;
    let map = world.resource::<LightMap>().clone();
    world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
        let lamps = world.resource::<Lamps>();
        let room = |place: PlaceId| {
            let light = lights.iter().find(|l| l.place == place).unwrap();
            (light.share, lamps.of(place))
        };
        let light = |place: Option<PlaceId>, facing| texel(outside, place.map(room), facing);
        !map.paint(&mut images, light)
    })
}

/// Gerechnet wird nur, was sich ändert. Zu sehen ist davon nichts: am Morgen mit
/// überblendenden Lampen, im Zeitraffer, in der Pause, nach `T` und mit der neuen, noch
/// schwarzen Textur nach dem Laden.
#[test]
fn kein_raum_bleibt_im_alten_licht() {
    for scale in [TimeScale::X1, TimeScale::X120] {
        // Kurz vor Sonnenaufgang stehen Bewohner auf, und draußen wird es hell.
        let mut app = town(SimTime::at(1, 6, 55), scale);
        let mut seen = BTreeSet::new();
        for frame in 0..300 {
            app.update();
            assert!(all_fresh(&mut app), "{scale:?}, Bild {frame}");
            let levels = brightness(&app).into_iter().map(f32::to_bits);
            seen.insert(levels.collect::<Vec<_>>());
        }
        assert!(seen.len() > 1, "{scale:?}: das Licht stand still");

        app.world_mut().resource_mut::<Clockwork>().paused = true;
        crate::player::tests::frames(&mut app, 200);
        assert!(all_fresh(&mut app), "{scale:?}: Pause");

        switch(&mut app, LightMode::Fixed);
        assert!(brightness(&app).iter().all(|&b| b == 0.0), "{scale:?}");
        switch(&mut app, LightMode::Day);
        assert!(all_fresh(&mut app), "{scale:?}: nach `T`");

        let world = app.world_mut();
        let rooms: Vec<_> = world.resource::<LightMap>().places().flatten().collect();
        let map = LightMap::new(&mut world.resource_mut::<Assets<Image>>(), rooms);
        world.insert_resource(map);
        app.update();
        assert!(all_fresh(&mut app), "{scale:?}: neue Textur");
    }
}

/// Setzt den Modus und lässt einen Frame laufen.
fn switch(app: &mut App, mode: LightMode) {
    app.insert_resource(mode);
    app.update();
}

/// `town` mit dem Schnitt der Ansicht.
fn town_with_cut(at: SimTime) -> App {
    let mut app = town(at, TimeScale::X1);
    app.add_systems(Update, apply_cut);
    app.insert_resource(ViewCut {
        floor: Some(1),
        covers: false,
        levels: vec![-1, 0, 1, 2, 3],
    });
    app
}

/// Am Tag werfen verborgene Decken, Dächer und Stockwerke Schatten: Sie stehen auf
/// der Ebene, auf der die Sonne leuchtet und die die Kamera nicht zeigt. Im
/// Arbeitslicht sind sie ganz weg.
#[test]
fn schnitt_wirft_schatten() {
    let mut app = town_with_cut(SimTime::at(1, 12, 0));
    let default = RenderLayers::default();
    for mode in [LightMode::Day, LightMode::Fixed, LightMode::Day] {
        switch(&mut app, mode);
        let world = app.world_mut();
        let mut suns = world.query_filtered::<&RenderLayers, With<Sun>>();
        let sun = suns.single(world).unwrap().clone();
        let mut cams = world.query_filtered::<Option<&RenderLayers>, With<Camera3d>>();
        let cam = cams.single(world).unwrap().unwrap_or(&default).clone();
        assert!(sun.intersects(&cam), "die Kamera sieht ihr Licht");
        let cut = world.resource::<ViewCut>().clone();
        let mut parts = world.query::<(&GrayPart, &Visibility, Option<&RenderLayers>)>();
        let (mut shown, mut shadows) = (0, 0);
        for (part, vis, layers) in parts.iter(world) {
            let layers = layers.unwrap_or(&default);
            let on = *vis == Visibility::Inherited;
            let in_view = on && layers.intersects(&cam);
            assert_eq!(in_view, cut.shows(part), "{mode:?} {part:?}");
            shown += usize::from(in_view);
            let hidden_caster = !in_view && on && layers.intersects(&sun);
            let solid = !matches!(part.look, Look::Glass | Look::Door | Look::Window);
            let want = mode == LightMode::Day && !in_view && solid;
            assert_eq!(hidden_caster, want, "{mode:?} {part:?}");
            shadows += usize::from(hidden_caster);
        }
        assert!(shown > 20, "{shown}");
        assert_eq!(shadows > 20, mode == LightMode::Day, "{shadows}");
    }
}

/// Ein verborgenes Dach über gezeigten Wänden ist am Tag 0,8 m dick, bei gleicher
/// Unterkante. Zu sehen ist es nie so, und über verborgenen Stockwerken, im
/// Arbeitslicht und mit Decken behält es seine 0,2 m.
#[test]
fn verborgenes_dach_ist_dicker() {
    let mut app = town_with_cut(SimTime::at(1, 12, 0));
    let mut roofs = |mode, floor, covers| {
        app.insert_resource(mode);
        let mut cut = app.world_mut().resource_mut::<ViewCut>();
        (cut.floor, cut.covers) = (floor, covers);
        app.update();
        let world = app.world_mut();
        let mut parts = world.query::<(&GrayPart, &Mesh3d, &Transform)>();
        let meshes = world.resource::<Assets<Mesh>>();
        let mut out = Vec::new();
        for (part, mesh, at) in parts.iter(world) {
            let mesh = meshes.get(&mesh.0).unwrap();
            let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
            let y = points.as_float3().unwrap().iter();
            let y = y.map(|&p| at.transform_point(Vec3::from(p)).y);
            let (min, max) = y.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
            if part.look == Look::Roof {
                out.push((part.floor, min, max - min));
            } else {
                assert_eq!(*at, Transform::IDENTITY, "{part:?}");
            }
        }
        out.sort_by(|a, b| a.partial_cmp(b).unwrap());
        out
    };
    let plain = roofs(LightMode::Fixed, None, false);
    assert!(plain.len() > 4 && plain[0].0 == 0 && plain.last().unwrap().0 > 1);
    let (day, fixed) = (LightMode::Day, LightMode::Fixed);
    for (mode, floor, covers) in [
        (day, None, false),
        (day, Some(0), false),
        (day, None, true),
        (fixed, Some(0), false),
        (day, Some(0), true),
    ] {
        let now = roofs(mode, floor, covers);
        assert_eq!(now.len(), plain.len());
        for (now, plain) in now.iter().zip(&plain) {
            let over_walls = floor.is_none_or(|n| now.0 <= n);
            let want = match mode == day && !covers && over_walls {
                true => 0.8,
                false => 0.2,
            };
            assert!((now.1 - plain.1).abs() < 1e-3, "{now:?} {plain:?}");
            assert!((now.2 - want).abs() < 1e-3, "{now:?} statt {want}");
        }
    }
}

/// Arbeitslicht ist das Bild von vor dem Tageslicht: dieselben Zahlen, zu jeder
/// Uhrzeit, auch nach einem Umweg über den Tag mit zweimal `T`.
#[test]
fn licht_fest_wie_frueher() {
    for (hour, detour) in [(12, false), (23, true)] {
        let mut app = town_with_cut(SimTime::at(1, hour, 0));
        switch(&mut app, LightMode::Fixed);
        if detour {
            tap(&mut app, KeyCode::KeyT);
            assert_eq!(app.world().resource::<GlobalAmbientLight>().brightness, 0.0);
            tap(&mut app, KeyCode::KeyT);
        }
        let world = app.world_mut();
        let clear = world.resource::<ClearColor>().0;
        assert_eq!(clear, Color::srgb(0.70, 0.80, 0.90));
        let ambient = world.resource::<GlobalAmbientLight>();
        assert_eq!(ambient.color, Color::srgb(0.85, 0.90, 1.0));
        assert_eq!(ambient.brightness, 500.0);
        let mut lights = world.query::<(&DirectionalLight, &Transform, &Visibility)>();
        let mut lights: Vec<_> = lights.iter(world).collect();
        lights.sort_by(|a, b| b.0.illuminance.total_cmp(&a.0.illuminance));
        let want = [
            (4_000.0, true, Vec3::new(-28.0, 80.0, 18.0)),
            (1_200.0, false, Vec3::new(20.0, 30.0, -40.0)),
        ];
        assert_eq!(lights.len(), want.len());
        for ((light, transform, vis), (lux, shadows, from)) in lights.into_iter().zip(want) {
            assert_eq!(light.illuminance, lux);
            assert_eq!(light.color, Color::WHITE);
            assert_eq!(light.shadow_maps_enabled, shadows);
            assert_eq!(
                *transform,
                Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y)
            );
            assert_eq!(*vis, Visibility::Inherited);
        }
        let map = world.resource::<LightMap>().clone();
        let mut images = world.resource_mut::<Assets<Image>>();
        let changed = map.paint(&mut images, |_, _| LinearRgba::BLACK);
        assert!(!changed, "die Textur war nicht schwarz");
    }
}

/// Ein Frame genügt: Nach einem Sprung der Uhr zeigen Sonne, Himmel und Textur
/// schon den neuen Zeitpunkt.
#[test]
fn licht_folgt_der_uhr() {
    let mut app = town(SimTime::at(1, 3, 30), TimeScale::X1);
    switch(&mut app, LightMode::Day);
    let night = app.world().resource::<ClearColor>().0;
    let noon = SimTime::at(1, 12, 0);
    app.world_mut()
        .resource_mut::<Sim>()
        .0
        .run_until(noon, true);
    app.update();
    let world = app.world_mut();
    let clear = world.resource::<ClearColor>().0;
    assert_ne!(clear, night);
    assert_eq!(clear, Lighting::at(LightMode::Day, noon).sky);
    let mut suns = world.query_filtered::<(&DirectionalLight, &Visibility), With<Sun>>();
    let (sun, vis) = suns.single(world).unwrap();
    assert_eq!((sun.illuminance, *vis), (SUN_LUX, Visibility::Inherited));
}

/// Nachts ist die Sonne aus und kostet keine Schatten. Nur in den ersten Bildern ist sie
/// an, ohne Licht: Dann baut Bevy die Pipeline der Schatten beim Start. In Aufnahmen gilt
/// das nicht.
#[test]
fn schatten_sind_vor_der_ersten_sonne_bereit() {
    for held in [false, true] {
        let mut app = town(SimTime::at(1, 3, 30), TimeScale::X1);
        app.world_mut().resource_mut::<Clockwork>().held = held;
        let mut on = Vec::new();
        for _ in 0..WARM_UP_FRAMES + 5 {
            app.update();
            let world = app.world_mut();
            let mut suns = world.query_filtered::<(&DirectionalLight, &Visibility), With<Sun>>();
            let (sun, vis) = suns.single(world).unwrap();
            assert_eq!(sun.illuminance, 0.0);
            on.push(*vis == Visibility::Inherited);
        }
        let count = on.iter().filter(|&&on| on).count();
        assert!(on.is_sorted_by(|a, b| a >= b), "{on:?}");
        // `town` hat schon einzelne Frames hinter sich.
        let want = if held { 0 } else { WARM_UP_FRAMES as usize };
        assert!(count <= want && count + 5 >= want, "{count} statt {want}");
    }
}

/// `T` schaltet in beiden Ansichten zwischen Tag und Arbeitslicht, und zwar noch im
/// selben Frame und nur einmal je Druck. Sonst ändert die Taste nichts.
#[test]
fn taste_t_in_beiden_ansichten() {
    let mut app = town_with_cut(SimTime::at(1, 23, 30));
    let ambient = |app: &App| app.world().resource::<GlobalAmbientLight>().brightness;
    for view in [ViewMode::Observer, ViewMode::FirstPerson] {
        app.insert_resource(view);
        app.update();
        let cut = app.world().resource::<ViewCut>().clone();
        for (mode, want) in [(LightMode::Fixed, 500.0), (LightMode::Day, 0.0)] {
            key(&mut app, KeyCode::KeyT, true);
            app.update();
            assert_eq!(*app.world().resource::<LightMode>(), mode, "{view:?}");
            assert_eq!(ambient(&app), want);
            // Gehalten zählt sie nicht noch einmal.
            app.update();
            key(&mut app, KeyCode::KeyT, false);
            app.update();
            assert_eq!(*app.world().resource::<LightMode>(), mode);
        }
        assert_eq!(*app.world().resource::<ViewMode>(), view);
        assert_eq!(*app.world().resource::<ViewCut>(), cut);
    }
}

/// Option vor Serie, sonst Tageslicht.
#[test]
fn licht_beim_start() {
    let (day, fixed) = (Some(LightMode::Day), Some(LightMode::Fixed));
    for (option, series, want) in [
        (None, None, day),
        (None, day, day),
        (None, fixed, fixed),
        (fixed, None, fixed),
        (fixed, day, fixed),
        (day, fixed, day),
    ] {
        let mode = LightMode::at_start(option, series);
        assert_eq!(Some(mode), want, "{option:?} {series:?}");
    }
}

/// Bei „Max“ vergehen Tage in Sekunden. Dann steht das Arbeitslicht, sonst blitzte
/// das Bild. In jedem Bild passen Himmel, Umgebungslicht, Textur und die Schatten des
/// Verborgenen zusammen, auch beim Wechsel. In Pause und Aufnahmen gilt wieder das
/// gewählte Licht.
#[test]
fn max_zeigt_das_arbeitslicht() {
    let mut app = town_with_cut(SimTime::at(1, 9, 0));
    app.world_mut().resource_mut::<Clockwork>().frame_budget = std::time::Duration::ZERO;
    let check = |app: &mut App, want: LightMode| {
        app.update();
        let world = app.world_mut();
        assert_eq!(world.resource::<ShownLight>().0, want);
        let light = Lighting::at(want, world.resource::<Sim>().0.now());
        assert_eq!(world.resource::<ClearColor>().0, light.sky);
        let ambient = world.resource::<GlobalAmbientLight>().brightness;
        assert_eq!(ambient, light.ambient);
        let mut suns = world.query_filtered::<&DirectionalLight, With<Sun>>();
        assert_eq!(suns.single(world).unwrap().illuminance, light.sun_lux);
        let mut parts = world.query::<(&GrayPart, &Visibility)>();
        let mut roofs = parts.iter(world).filter(|(p, _)| p.look == Look::Roof);
        let casts = *roofs.next().unwrap().1 == Visibility::Inherited;
        assert_eq!(casts, want == LightMode::Day);
        let black = painted(app, None) == [0; 3];
        assert_eq!(black, want == LightMode::Fixed);
    };
    let (day, fixed) = (LightMode::Day, LightMode::Fixed);
    let press = |app: &mut App, code, want| {
        key(app, code, true);
        check(app, want);
        key(app, code, false);
        check(app, want);
    };
    check(&mut app, day);
    press(&mut app, KeyCode::Digit5, fixed);
    let start = app.world().resource::<Sim>().0.now();
    for _ in 0..200 {
        check(&mut app, fixed);
    }
    let hours = (app.world().resource::<Sim>().0.now() - start) / SimTime::TICKS_PER_HOUR;
    assert!(hours >= 16, "nur {hours} Stunden");
    press(&mut app, KeyCode::Space, day);
    press(&mut app, KeyCode::Space, fixed);
    app.world_mut().resource_mut::<Clockwork>().held = true;
    check(&mut app, day);
    app.world_mut().resource_mut::<Clockwork>().held = false;
    check(&mut app, fixed);
    // `T` ändert dabei nur die Wahl.
    press(&mut app, KeyCode::KeyT, fixed);
    assert_eq!(*app.world().resource::<LightMode>(), fixed);
    press(&mut app, KeyCode::KeyT, fixed);
    assert_eq!(*app.world().resource::<LightMode>(), day);
    press(&mut app, KeyCode::Digit1, day);
    press(&mut app, KeyCode::Digit4, day);
}

/// So stark brennt die Lampe eines Raums: einmal aus dem Licht auf seinem Boden gelesen,
/// einmal aus dem Leuchten einer Lampe darin.
fn lamp_levels(app: &App, l: &RoomLight) -> [f32; 2] {
    let map = app.world().resource::<LightMap>();
    let images = app.world().resource::<Assets<Image>>();
    let (own, room) = map.seen(images, 0, Some(l.place));
    let outside = sky(app.world().resource::<Sim>().0.now()).outside;
    // Blau, denn Rot läuft mit Lampe und Tageslicht zusammen in die Sättigung.
    let [off, on] = [0.0, 1.0].map(|lamp| texel(outside, Some((l.share, lamp)), Facing::Up).blue);
    [(room.blue - off) / (on - off), own]
}

/// Lampe und Raum haben in jedem Bild dieselbe Stärke, auch mitten im Überblenden: in Räumen
/// mit Schalter, im Treppenhaus mit Zeitlicht und im Laden mit Öffnungszeit. Damit blinkt im
/// Zeitraffer auch keine Lampe (`lampen_bei_120x_ruhig`).
#[test]
fn lampe_und_raum_sind_gleich_hell() {
    let start = SimTime::at(1, 15, 0);
    let mut app = town_with(start, TimeScale::X120, ModelSet::with_lamps);
    let count = scene_lights(&app).len();
    let mut range = vec![(1.0_f32, 0.0_f32); count];
    let (mut fading, mut street) = (0, vec![]);
    // Bis 20:30 dauert es 11 s.
    for _ in 0..11 * 60 {
        app.update();
        for (l, (low, high)) in scene_lights(&app).iter().zip(&mut range) {
            let [room, lamp] = lamp_levels(&app, l);
            assert!((room - lamp).abs() < 0.03, "{:?}: {room} {lamp}", l.place);
            (*low, *high) = (low.min(lamp), high.max(lamp));
            fading += usize::from((0.2..0.8).contains(&lamp));
        }
        let map = app.world().resource::<LightMap>();
        street.push(map.seen(app.world().resource(), 0, None).0);
    }
    assert!(fading > 100, "{fading}");
    let content = app.world().resource::<Content>();
    let layout = content.registry.district_layout("mini").unwrap();
    for control in [LampControl::Switch, LampControl::Timer, LampControl::Hours] {
        let lights = scene_lights(&app);
        let switched = lights.iter().zip(&range).filter(|(l, (low, high))| {
            let meta = layout.place_meta(l.place).unwrap();
            meta.lamp() == Some(control) && *low < 0.01 && *high > 0.98
        });
        assert!(switched.count() > 0, "{control:?}");
    }
    // Straßenlaternen gehen einmal an und bleiben es.
    assert!(street[0].abs() < 0.01 && street.last().unwrap() > &0.99);
    assert!(street.windows(2).all(|w| w[1] > w[0] - 0.01));
}

/// Im Arbeitslicht, und damit auch bei „Max“, leuchtet keine Lampe.
/// Um 06:00 ist es dunkel, und die Ersten sind wach.
#[test]
fn im_arbeitslicht_sind_lampen_aus() {
    let mut app = town_with(SimTime::at(1, 6, 0), TimeScale::X1, ModelSet::with_lamps);
    let glowing = |app: &App| {
        let map = app.world().resource::<LightMap>();
        let images = app.world().resource::<Assets<Image>>();
        let lamps = map.places().map(|p| map.seen(images, 0, p).0);
        lamps.filter(|&level| level > 0.5).count()
    };
    app.update();
    let lit = app.world().resource::<Lit>().0.len();
    assert!(
        lit > 1 && glowing(&app) >= lit,
        "{} von {lit}",
        glowing(&app)
    );
    switch(&mut app, LightMode::Fixed);
    assert_eq!(glowing(&app), 0);
}
