use super::*;
use city_core::TimeScale;

use crate::graybox::{GrayPart, Look, ViewCut, apply_cut};
use crate::light::tests::{painted, town};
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
            place: PlaceId(1),
            share: 0,
            on,
        }]
    };
    let frame = Some(1.0 / 60.0);
    let mut lamps = Lamps::default();
    // Beim Start gleich richtig.
    lamps.step(&light(true), frame);
    assert_eq!(lamps.of(PlaceId(1)), 1.0);
    for frames in [6, 5] {
        let mut seen = Vec::new();
        for i in 0..240 {
            lamps.step(&light(i / frames % 2 == 0), frame);
            seen.push(lamps.of(PlaceId(1)));
        }
        let late = &seen[120..];
        let max = late.iter().copied().fold(0.0, f32::max);
        let min = late.iter().copied().fold(1.0, f32::min);
        assert!(max - min < 0.25, "{min} bis {max}");
    }

    lamps.step(&light(false), None);
    assert_eq!(lamps.of(PlaceId(1)), 0.0);
    for _ in 0..30 {
        lamps.step(&light(true), frame);
    }
    assert!(lamps.of(PlaceId(1)) > 0.85);
    for _ in 0..120 {
        lamps.step(&light(true), frame);
    }
    assert_eq!(lamps.of(PlaceId(1)), 1.0);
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
            let solid = !matches!(part.look, Look::Glass | Look::Door);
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
