use super::super::read::{CLIPS, Clips, tests::clips};
use super::super::seats::{Seen, Spots, tests::spot};
use super::*;
use crate::bridge::CurrentScene;
use crate::glide::Glide;
use city_core::SimTime;
use city_scene::{VisualState, agent_visuals, scene_time};
use city_sim::scheduler::AgentIndex;
use std::collections::BTreeMap;

/// Runde Zahlen statt echter Figuren.
const L: Lengths = Lengths {
    walk_stride: 1.5,
    jog_stride: 3.0,
    walk: 1.25,
    jog: 0.75,
    idle: 2.0,
    sit: 4.0,
    sit_down: 1.5,
    stand_up: 1.0,
};
const X1: u32 = 30;
const HZ: f32 = 60.0;

/// Ein Bewohner im Zeitlauf: hält Takt und Stand, jeder Schritt ist ein Bild.
struct Film<'a> {
    now: Now,
    who: Resident<'a>,
    state: Option<State>,
}

impl<'a> Film<'a> {
    fn new(scale: TimeScale) -> Self {
        Self {
            now: Now {
                t: 1_000.0,
                seconds: 1.0 / HZ,
                scale,
                x1: X1,
                paused: false,
                held: false,
            },
            who: Resident {
                agent: AgentId(7),
                position: Vec3::new(3.0, 0.0, 5.0),
                walked: None,
                glide: None,
                spot: None,
                sits: Stage::Seated.into(),
                act: None,
            },
            state: None,
        }
    }

    fn ticks(&self) -> f64 {
        let per_second = match self.now.scale {
            TimeScale::X1 => self.now.x1,
            scale => scale.ticks_per_real_second().unwrap(),
        };
        f64::from(per_second) * f64::from(self.now.seconds)
    }

    /// Ein Bild später; der Takt läuft mit, außer in der Pause.
    fn frame(&mut self) -> Pose {
        if self.state.is_some() && !self.now.paused {
            self.now.t += self.ticks();
        }
        let state = advance(self.state.as_ref(), &self.now, &self.who, &L);
        let pose = state.pose;
        let weights = pose.play.weight + pose.fading.map_or(0.0, |f| f.weight);
        assert!((weights - 1.0).abs() < 1e-6, "{pose:?}");
        assert!(pose.play.weight > 0.0 && pose.fading.is_none_or(|f| f.weight > 0.0));
        self.state = Some(state);
        pose
    }

    /// Ein Bild später, `speed` m/s bei 1× weiter nach Osten.
    fn walk(&mut self, speed: f32) -> Pose {
        let way = speed * (self.ticks() / f64::from(self.now.x1)) as f32;
        self.who.position.x += way;
        self.who.walked = Some(self.who.walked.unwrap_or(0.0) + way);
        self.frame()
    }

    fn stop(&mut self) -> Pose {
        self.who.walked = None;
        self.frame()
    }

    fn cycle(&self) -> f64 {
        self.state.as_ref().unwrap().cycle
    }
}

/// Kürzester Abstand zweier Phasen.
fn apart(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(1.0);
    d.min(1.0 - d)
}

/// Phase = Weg / Schrittlänge, auch über mehrere Wege, auf denen `walked` wieder bei 0
/// beginnt.
#[test]
fn schritte_passen_zum_weg() {
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    let start = film.who.position.x;
    for leg in 0..4 {
        film.who.walked = Some(0.0);
        for _ in 0..70 + 13 * leg {
            let pose = film.walk(1.875);
            let way = f64::from(film.who.position.x - start);
            let want = way / 1.5;
            assert!(apart(film.cycle(), want) < 1e-4, "{way} m");
            assert_eq!(pose.play.clip, Clip::Walk);
            let seconds = pose.play.seconds / 1.25;
            assert!(apart(seconds.into(), want) < 1e-4);
            assert!(!pose.fixed);
        }
    }
}

/// Dasselbe beim Laufen, mit seiner Schrittlänge und seinem Clip.
#[test]
fn laufschritte_passen_zum_weg() {
    let mut film = Film::new(TimeScale::X1);
    film.who.walked = Some(0.0);
    film.frame();
    let start = film.who.position.x;
    for leg in 0..3 {
        film.who.walked = Some(0.0);
        for _ in 0..70 + 13 * leg {
            let pose = film.walk(3.0);
            let want = f64::from(film.who.position.x - start) / 3.0;
            assert!(apart(film.cycle(), want) < 1e-4, "{want}");
            assert_eq!(pose.play.clip, Clip::Jog);
            assert!(apart((pose.play.seconds / 0.75).into(), want) < 1e-4);
        }
    }
}

/// Auf der Treppe zählt der Grundriss; wer seitlich ausweicht, macht auch Schritte.
#[test]
fn hoehe_ist_kein_schritt() {
    let mut film = Film::new(TimeScale::X1);
    film.who.walked = Some(0.0);
    film.frame();
    for _ in 0..30 {
        film.who.position += Vec3::new(0.012, 0.02, 0.016);
        film.who.walked = Some(film.who.walked.unwrap() + 0.02);
        film.frame();
    }
    assert!((film.cycle() - 0.6 / 1.5).abs() < 1e-4, "{}", film.cycle());
}

/// Erscheint jemand mitten auf seinem Weg, stimmt die Phase sofort mit der Aufnahme
/// überein.
#[test]
fn erscheint_mitten_im_schritt() {
    let mut film = Film::new(TimeScale::X1);
    film.who.walked = Some(3.75);
    let pose = film.frame();
    assert_eq!(pose.play.seconds, 0.625);
    film.now.held = true;
    assert_eq!(film.frame().play, pose.play);
}

/// Ab 2,4 m/s läuft er, erst unter 2,2 geht er wieder. Die Beine springen dabei nicht.
#[test]
fn laufen_mit_hysterese() {
    let mut film = Film::new(TimeScale::X1);
    film.walk(1.875);
    let mut last = film.cycle();
    for (speed, clip) in [
        (2.3, Clip::Walk),
        (2.5, Clip::Jog),
        (2.3, Clip::Jog),
        (2.1, Clip::Walk),
        (2.3, Clip::Walk),
    ] {
        for frame in 0..30 {
            let pose = film.walk(speed);
            assert_eq!(pose.play.clip, clip, "{speed} m/s, Bild {frame}");
            assert!(apart(film.cycle(), last) < 0.03, "{speed} m/s");
            last = film.cycle();
        }
    }
    // Bergauf zählt die Schräge: 2 m/s im Grundriss, 2,5 auf der Stufe.
    for _ in 0..3 {
        film.who.position.y += 1.5 / HZ;
        film.walk(2.0);
    }
    assert_eq!(film.state.unwrap().gait, Clip::Jog);
}

/// Das Tempo gilt bei 1×: Bei 5× läuft nicht jeder, und auch nicht mit `--x1 60`.
#[test]
fn tempo_zaehlt_bei_1x() {
    for (scale, x1) in [
        (TimeScale::X5, 30),
        (TimeScale::X1, 24),
        (TimeScale::X1, 60),
    ] {
        let mut film = Film::new(scale);
        film.now.x1 = x1;
        for _ in 0..20 {
            assert_eq!(film.walk(1.875).play.clip, Clip::Walk, "{scale:?} {x1}");
        }
        for _ in 0..20 {
            film.walk(3.0);
        }
        assert_eq!(film.walk(3.0).play.clip, Clip::Jog, "{scale:?} {x1}");
    }
}

/// Ein neuer Weg beginnt bei 0: Daraus wird kein Tempo, der Gang bleibt, auch wenn ein ganz
/// kurzer Weg dazwischenliegt.
#[test]
fn neuer_weg_aendert_den_gang_nicht() {
    let mut film = Film::new(TimeScale::X5);
    for _ in 0..30 {
        film.walk(3.0);
    }
    for walked in [0.1, 0.05] {
        film.who.walked = Some(walked);
        film.who.position.x += 0.25;
        assert_eq!(film.frame().play.clip, Clip::Jog, "{walked}");
    }
    assert_eq!(film.walk(3.0).play.clip, Clip::Jog);
}

/// Nach einer Rast weiß keiner mehr, dass er vorher lief.
#[test]
fn nach_dem_stehen_wird_gegangen() {
    for scale in [TimeScale::X1, TimeScale::X5] {
        let mut film = Film::new(scale);
        for _ in 0..30 {
            film.walk(3.0);
        }
        for _ in 0..30 {
            film.stop();
        }
        assert_eq!(film.walk(1.0).play.clip, Clip::Walk, "{scale:?}");
    }
}

/// Bei 5× hält für einen ganz kurzen Halt nur der Schritt an, auch beim Laufen. Wer länger
/// bleibt, steht, und wer einen Platz hat, nimmt ihn sofort ein.
#[test]
fn kurzer_halt_bei_5x() {
    for (hz, frames) in [(30.0, 2), (144.0, 8)] {
        for (speed, gait) in [(1.875, Clip::Walk), (3.0, Clip::Jog)] {
            let start = || {
                let mut film = Film::new(TimeScale::X5);
                film.now.seconds = 1.0 / hz;
                for _ in 0..20 {
                    film.walk(speed);
                }
                film
            };
            let mut film = start();
            for _ in 0..3 {
                let before = film.state.as_ref().unwrap().pose;
                for _ in 0..frames {
                    // Ein kleiner Ruck am Platz ist kein Schritt.
                    film.who.position.x += 0.01;
                    film.who.glide = Some(0.1);
                    assert_eq!(film.stop(), before, "{hz} Hz");
                }
                film.who.glide = None;
                assert_eq!(film.walk(speed).play.clip, gait);
            }
            for _ in 0..frames {
                assert_eq!(film.stop().play.clip, gait);
            }
            for _ in 0..30 {
                assert_eq!(film.stop().play.clip, Clip::Idle, "{hz} Hz");
            }

            for (object, clip, lift) in [("sofa", Clip::Sit, 0.0), ("shower", Clip::Idle, 0.07)] {
                let spot = spot(object, true);
                let mut film = start();
                film.who.spot = Some(&spot);
                let pose = film.stop();
                assert_eq!((pose.play.clip, pose.lift), (clip, lift), "{object}");
            }
            for (scale, clip) in [(TimeScale::X1, Clip::Idle), (TimeScale::X20, Clip::Idle)] {
                let mut film = start();
                film.now.scale = scale;
                assert_eq!(film.stop().play.clip, clip, "{scale:?}");
            }
        }
    }
}

/// Bei 5× drehen die Beine höchstens dreimal je Sekunde, bei jeder Bildrate.
#[test]
fn deckel_bei_5x() {
    for hz in [30.0, 60.0, 144.0] {
        let mut film = Film::new(TimeScale::X5);
        film.now.seconds = 1.0 / hz;
        film.walk(1.875);
        for _ in 0..50 {
            let last = film.cycle();
            let pose = film.walk(1.875);
            let step = (film.cycle() - last).rem_euclid(1.0);
            assert!((step - 3.0 / f64::from(hz)).abs() < 1e-6, "{hz} Hz: {step}");
            assert!(!pose.fixed && pose.fading.is_none());
        }
    }
    // Wer langsam genug ist, geht auch bei 5× schrittgenau.
    let mut film = Film::new(TimeScale::X5);
    film.walk(0.5);
    let last = film.cycle();
    film.walk(0.5);
    let step = (film.cycle() - last).rem_euclid(1.0);
    assert!((step - 2.5 / 60.0 / 1.5).abs() < 1e-4, "{step}");
}

/// Ab 20× hängt die Pose nur noch daran, ob jemand geht, sitzt, liegt oder steht.
#[test]
fn feste_posen_ab_20x() {
    let sofa = spot("sofa", true);
    let bed = spot("bed", true);
    for scale in [TimeScale::X20, TimeScale::X120, TimeScale::Headless] {
        for (walks, spot, clip) in [
            (true, None, Clip::Walk),
            (false, None, Clip::Idle),
            (false, Some(&sofa), Clip::Sit),
            (false, Some(&bed), Clip::Lie),
        ] {
            let mut film = Film::new(scale);
            film.who.spot = spot;
            let mut first = None;
            for i in 0..200_u16 {
                if walks {
                    film.who.walked = Some(f32::from(i % 17) * 0.31);
                    film.who.position.x += 0.7;
                }
                film.now.t += 20.0;
                let state = advance(film.state.as_ref(), &film.now, &film.who, &L);
                let pose = state.pose;
                film.state = Some(state);
                assert!(pose.fixed && pose.fading.is_none(), "{scale:?} {pose:?}");
                assert_eq!(pose.play.clip, clip);
                assert_eq!(*first.get_or_insert(pose), pose, "{scale:?}, Bild {i}");
            }
        }
    }
}

/// Wer mitten im Schritt in den Zeitraffer kommt, nimmt dieselbe feste Gehpose an wie alle.
#[test]
fn feste_gehpose_ist_immer_dieselbe() {
    for steps in [1, 7, 20] {
        let mut film = Film::new(TimeScale::X1);
        for _ in 0..steps {
            film.walk(1.875);
        }
        assert_ne!(film.cycle(), STILL_CYCLE);
        film.now.scale = TimeScale::X20;
        let pose = film.walk(1.875);
        assert_eq!(f64::from(pose.play.seconds), STILL_CYCLE * 1.25);
        assert!(pose.fixed && pose.fading.is_none());
    }
}

/// Auch wer erst im Zeitraffer erscheint, mitten auf seinem Weg.
#[test]
fn erscheint_im_zeitraffer() {
    let mut film = Film::new(TimeScale::X20);
    film.who.walked = Some(0.7);
    let first = film.frame();
    assert_eq!((first.play.clip, first.play.seconds), (Clip::Walk, 0.0));
    assert_eq!(film.walk(1.875), first);
}

/// Auch wer schnell ist oder gerade noch lief, zeigt ab 20× die Gehpose.
#[test]
fn feste_pose_kennt_kein_laufen() {
    let mut film = Film::new(TimeScale::X1);
    for _ in 0..30 {
        film.walk(3.0);
    }
    film.now.scale = TimeScale::X20;
    for _ in 0..30 {
        let pose = film.walk(3.0);
        assert_eq!((pose.play.clip, pose.play.seconds), (Clip::Walk, 0.0));
    }
}

/// In der Pause ändert sich nichts, auch nicht mitten im Überblenden. Danach geht es dort
/// weiter.
#[test]
fn pause_haelt_alles_an() {
    let sofa = spot("sofa", true);
    let mut film = Film::new(TimeScale::X1);
    let mut other = Film::new(TimeScale::X1);
    for film in [&mut film, &mut other] {
        for _ in 0..20 {
            film.walk(1.875);
        }
        film.who.spot = Some(&sofa);
        film.stop();
    }
    let before = film.stop();
    assert!(before.fading.is_some());
    film.now.paused = true;
    for scale in [TimeScale::X1, TimeScale::X20, TimeScale::X1] {
        film.now.scale = scale;
        for _ in 0..50 {
            let pose = film.frame();
            assert!(pose.fixed);
            assert_eq!((pose.play, pose.fading), (before.play, before.fading));
            assert_eq!(pose.lift, before.lift);
        }
    }
    film.now.paused = false;
    other.stop();
    for _ in 0..30 {
        assert_eq!(film.frame(), other.frame());
    }
}

/// Wer in der Pause erst erscheint, hat trotzdem eine Pose.
#[test]
fn erscheint_in_der_pause() {
    let mut film = Film::new(TimeScale::X1);
    film.now.paused = true;
    let pose = film.frame();
    assert_eq!((pose.play.clip, pose.fixed), (Clip::Idle, true));
    assert_eq!(film.frame(), pose);
}

/// Aufnahmen hängen nur an Tick, ID und Strecke, nicht an dem, was vorher war oder welche
/// Stufe eingestellt ist.
#[test]
fn aufnahmen_ohne_vorgeschichte() {
    let sofa = spot("sofa", true);
    let bed = spot("bed", true);
    let mut film = Film::new(TimeScale::X1);
    let mut pasts = vec![None];
    for i in 0..60 {
        match i % 20 {
            0..15 => film.walk(3.0),
            _ => film.stop(),
        };
        pasts.push(film.state.clone());
    }
    for (walked, spot, clip) in [
        (Some(4.0), None, Clip::Walk),
        (None, None, Clip::Idle),
        (None, Some(&sofa), Clip::Sit),
        (None, Some(&bed), Clip::Lie),
    ] {
        let mut poses = Vec::new();
        for past in &pasts {
            // Ein Rest vom Gleiten zählt auch nicht.
            for (scale, seconds, glide) in [
                (TimeScale::X1, 0.0, None),
                (TimeScale::X20, 0.1, Some(0.1)),
                (TimeScale::X5, 0.1, Some(3.0)),
            ] {
                let now = Now {
                    held: true,
                    scale,
                    seconds,
                    ..film.now
                };
                let who = Resident {
                    walked,
                    spot,
                    glide,
                    ..film.who
                };
                poses.push(advance(past.as_ref(), &now, &who, &L).pose);
            }
        }
        assert!(poses.iter().all(|p| *p == poses[0]), "{clip:?}");
        assert_eq!(poses[0].play.clip, clip);
        assert!(poses[0].fading.is_none() && poses[0].fixed);
    }
    // 4 m sind 2 2/3 Schritte zu 1,5 m.
    film.now.held = true;
    film.who.walked = Some(4.0);
    assert!((film.frame().play.seconds - 1.25 * 2.0 / 3.0).abs() < 1e-5);
    // Eine halbe Sekunde später atmet ein Stehender eine halbe Sekunde weiter.
    let mut at = |t: f64| {
        (film.now.t, film.who.walked) = (t, None);
        advance(None, &film.now, &film.who, &L).pose.play.seconds
    };
    let first = at(1_000.0);
    let step = (at(1_015.0) - first).rem_euclid(2.0);
    assert!((step - 0.5).abs() < 1e-4, "{step}");
    // Auch mit `--x1` dasselbe Bild.
    film.now.x1 = 24;
    (film.now.t, film.who.walked) = (1_000.0, None);
    let state = advance(None, &film.now, &film.who, &L);
    assert_eq!(state.pose.play.seconds, first);
}

/// Ein Sprung ist kein Weg, ein Übergang schon.
#[test]
fn spruenge_sind_kein_weg() {
    for scale in [TimeScale::X1, TimeScale::X5] {
        let mut film = Film::new(scale);
        for _ in 0..20 {
            film.walk(1.0);
        }
        let last = film.cycle();
        film.who.position += Vec3::new(40.0, 0.0, 7.0);
        film.who.walked = Some(0.0);
        film.frame();
        assert_eq!(film.cycle(), last, "{scale:?}: weit weg");
        film.who.position += Vec3::new(0.05, 3.0, 0.0);
        film.frame();
        assert_eq!(film.cycle(), last, "{scale:?}: anderes Stockwerk");
        film.walk(1.0);
        assert_ne!(film.cycle(), last);
    }
    // Rückwärts in der Zeit: ein Spielstand.
    let mut film = Film::new(TimeScale::X1);
    film.walk(1.0);
    film.now.t = 10.0;
    let state = advance(film.state.as_ref(), &film.now, &film.who, &L);
    assert!(state.pose.play.seconds.is_finite());
}

/// Wer weit gleitet, bewegt dabei die Beine (gedeckelt). Wer nur auf seinen Platz rückt,
/// steht so lange und setzt sich erst dann.
#[test]
fn gleiten() {
    let sofa = spot("sofa", true);
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    let start = film.cycle();
    film.who.glide = Some(3.0);
    for _ in 0..10 {
        film.who.position.x += 0.2;
        assert_eq!(film.frame().play.clip, Clip::Walk);
    }
    let cycles = (film.cycle() - start).rem_euclid(1.0);
    assert!((cycles - 10.0 * 3.0 / 60.0).abs() < 1e-6, "{cycles}");

    let mut film = Film::new(TimeScale::X1);
    film.frame();
    (film.who.glide, film.who.spot) = (Some(0.16), Some(&sofa));
    for _ in 0..15 {
        film.who.position.x += 0.01;
        assert_eq!(film.frame().play.clip, Clip::Idle);
    }
    film.who.glide = None;
    assert_eq!(film.frame().play.clip, Clip::Sit);

    for scale in [TimeScale::X1, TimeScale::X5] {
        for (way, clip) in [(0.35, Clip::Idle), (0.45, Clip::Walk)] {
            let mut film = Film::new(scale);
            film.frame();
            film.who.glide = Some(way);
            assert_eq!(film.frame().play.clip, clip, "{way} m, {scale:?}");
        }
    }
}

/// Aufs Bett steigt erst, wer dort angekommen ist.
#[test]
fn hoehe_wartet_auf_das_gleiten() {
    let bed = spot("bed", true);
    for scale in [TimeScale::X1, TimeScale::X5] {
        let mut film = Film::new(scale);
        film.frame();
        (film.who.glide, film.who.spot) = (Some(0.15), Some(&bed));
        for _ in 0..15 {
            let pose = film.frame();
            assert_eq!((pose.play.clip, pose.lift), (Clip::Idle, 0.0), "{scale:?}");
        }
        film.who.glide = None;
        assert!(film.frame().lift > 0.0);
    }
}

/// Und nicht, solange das Liegen noch auf das Ende der vorigen Überblendung wartet.
#[test]
fn hoehe_wartet_auf_den_dritten_clip() {
    let bed = spot("bed", true);
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    for _ in 0..4 {
        film.walk(1.0);
    }
    film.who.spot = Some(&bed);
    let mut waited = 0;
    loop {
        let pose = film.stop();
        if pose.play.clip == Clip::Lie {
            assert!(pose.lift > 0.0);
            break;
        }
        assert_eq!(pose.lift, 0.0);
        waited += 1;
    }
    assert!((5..10).contains(&waited), "{waited}");
}

/// Bei 1× wechselt kein Gewicht schneller als in [`BLEND_SECONDS`], egal wie schnell
/// Tätigkeiten aufeinander folgen. Das letzte Bild zeigt genau einen Clip.
#[test]
fn ueberblenden_ohne_sprung() {
    let sofa = spot("sofa", true);
    let weight = |pose: &Pose, clip| {
        let plays = [Some(pose.play), pose.fading];
        let of = plays.into_iter().flatten().filter(|p| p.clip == clip);
        of.map(|p| p.weight).sum::<f32>()
    };
    let most = 1.0 / HZ / BLEND_SECONDS + 1e-5;
    for hold in [1, 2, 3, 5, 8, 20] {
        let mut film = Film::new(TimeScale::X1);
        let mut last = film.frame();
        for i in 0..200 {
            film.who.spot = None;
            let pose = match i / hold % 4 {
                0 => film.walk(1.875),
                1 => film.stop(),
                2 => {
                    film.who.spot = Some(&sofa);
                    film.stop()
                }
                _ => film.walk(3.0),
            };
            for clip in [Clip::Idle, Clip::Walk, Clip::Jog, Clip::Sit] {
                let step = (weight(&pose, clip) - weight(&last, clip)).abs();
                assert!(step <= most, "{clip:?}: {step} bei {hold}");
            }
            last = pose;
        }
        for _ in 0..25 {
            last = film.stop();
        }
        assert_eq!((last.play.weight, last.fading), (1.0, None));
    }
}

/// Wer mitten im Überblenden umkehrt, blendet sofort zurück.
#[test]
fn umkehren_mitten_im_ueberblenden() {
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    for _ in 0..4 {
        film.walk(1.0);
    }
    let pose = film.stop();
    assert_eq!(pose.play.clip, Clip::Idle);
    assert_eq!(pose.fading.unwrap().clip, Clip::Walk);
    // Vier Bilder hin, eines zurück.
    assert!((pose.play.weight - 0.75).abs() < 1e-5, "{pose:?}");
}

/// 0,2 s, und nur bei 1×.
#[test]
fn ueberblenden_nur_bei_1x() {
    for (scale, frames) in [(TimeScale::X1, 11), (TimeScale::X5, 0)] {
        let mut film = Film::new(scale);
        film.frame();
        film.who.walked = Some(0.0);
        let blended = (0..60).filter(|_| film.walk(1.0).fading.is_some()).count();
        assert!(blended.abs_diff(frames) <= 1, "{scale:?}: {blended}");
    }
    // Mitten im Überblenden auf 5×: Der neue Clip gilt sofort.
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    assert!(film.walk(1.0).fading.is_some());
    film.now.scale = TimeScale::X5;
    let pose = film.walk(1.0);
    assert_eq!((pose.play.clip, pose.fading), (Clip::Walk, None));
}

/// Sitzende atmen versetzt und in Echtzeit; ein Tempowechsel oder eine Pause lässt sie
/// nicht zucken.
#[test]
fn tempowechsel_im_sitzen() {
    let sofa = spot("sofa", true);
    let start = |id| {
        let mut film = Film::new(TimeScale::X1);
        film.who.agent = AgentId(id);
        film.who.spot = Some(&sofa);
        film.frame();
        film
    };
    let mut seen: Vec<f32> = (0..30).map(|id| start(id).frame().play.seconds).collect();
    seen.sort_by(f32::total_cmp);
    assert!(seen[29] - seen[0] > 2.0, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");

    let mut film = start(7);
    let mut last = film.frame().play.seconds;
    for (scale, paused, rate) in [
        (TimeScale::X5, false, 1.0),
        (TimeScale::X20, false, 0.0),
        (TimeScale::X120, false, 0.0),
        (TimeScale::X1, false, 1.0),
        (TimeScale::X1, true, 0.0),
        (TimeScale::X1, false, 1.0),
    ] {
        (film.now.scale, film.now.paused) = (scale, paused);
        for _ in 0..40 {
            let pose = film.frame();
            assert_eq!(pose.play.clip, Clip::Sit);
            let step = (pose.play.seconds - last).rem_euclid(4.0);
            assert!((step - rate / HZ).abs() < 1e-4, "{scale:?}: {step}");
            last = pose.play.seconds;
        }
    }
}

/// Ins Bett: Die Höhe steigt mit dem Überblenden ohne Sprung, danach ist die Pose fest.
#[test]
fn liegen_ist_fest() {
    let bed = spot("bed", true);
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    film.who.spot = Some(&bed);
    let mut last = 0.0;
    // Ins Bett dauert es 0,4 s.
    for frame in 1..=30 {
        let pose = film.frame();
        assert_eq!(pose.play.clip, Clip::Lie);
        assert_eq!(pose.play.seconds, 0.0);
        assert!(
            pose.lift >= last && pose.lift - last < 0.06,
            "{}",
            pose.lift
        );
        assert_eq!(pose.fixed, pose.fading.is_none() && pose.lift == 0.58);
        assert_eq!(pose.fixed, frame >= 24, "Bild {frame}");
        last = pose.lift;
    }
    // Aufstehen: wieder auf den Boden.
    film.who.spot = None;
    for frame in 1..=30 {
        let pose = film.walk(1.0);
        assert_eq!(pose.fading.is_none(), frame >= 24, "Bild {frame}");
    }
    assert_eq!(film.walk(1.0).lift, 0.0);

    // Kaum aufgestanden, wieder hingelegt: Das Überblenden ist vor der Höhe fertig. Fest
    // ist die Pose erst mit beidem.
    let mut film = Film::new(TimeScale::X1);
    film.who.spot = Some(&bed);
    assert!(film.frame().fixed);
    film.who.spot = None;
    for _ in 0..3 {
        film.walk(1.0);
    }
    film.who.spot = Some(&bed);
    let mut rising = 0;
    for _ in 0..40 {
        let pose = film.stop();
        let blended = pose.fading.is_none();
        assert!(!pose.fixed || (blended && pose.lift == 0.58));
        rising += u32::from(blended && pose.lift != 0.58);
    }
    assert!(rising > 5 && film.stop().fixed, "{rising}");

    // Bei 5× sofort, in der Dusche auf dem Boden der Wanne.
    let shower = spot("shower", true);
    let mut film = Film::new(TimeScale::X5);
    film.frame();
    film.who.spot = Some(&shower);
    let pose = film.frame();
    assert_eq!((pose.play.clip, pose.lift), (Clip::Idle, 0.07));
}

fn act(clip: acts::Clip, seconds: f32) -> Option<acts::Play> {
    let fixed = false;
    Some(acts::Play {
        clip,
        seconds,
        fixed,
    })
}

/// Gehen und Gleiten vor der Tätigkeit, die vor dem Platz, der vor dem Stehen.
#[test]
fn reihenfolge_mit_taetigkeit() {
    let sofa = spot("sofa", true);
    let kneel = act(acts::Clip::Kneel, 0.3);
    for held in [false, true] {
        for (walked, glide, act, spot, want) in [
            (Some(1.0), None, kneel, Some(&sofa), Clip::Walk),
            (None, Some(2.0), kneel, Some(&sofa), Clip::Walk),
            (None, Some(0.1), kneel, Some(&sofa), Clip::Idle),
            (None, None, kneel, Some(&sofa), Clip::Act(acts::Clip::Kneel)),
            (None, None, None, Some(&sofa), Clip::Sit),
            (None, None, None, None, Clip::Idle),
        ] {
            if held && glide.is_some() {
                continue;
            }
            let mut film = Film::new(TimeScale::X1);
            film.now.held = held;
            film.who = Resident {
                walked,
                glide,
                act,
                spot,
                ..film.who
            };
            let play = film.frame().play;
            assert_eq!(play.clip, want);
            if let Clip::Act(_) = want {
                assert_eq!(play.seconds, 0.3);
            }
        }
    }
}

/// Eine Geste blendet ein und aus wie jeder andere Clip. Ausblendend bleibt sie stehen, wo
/// sie war, auch wenn schon die nächste Tätigkeit läuft. Bei 5× blendet nichts.
#[test]
fn taetigkeit_blendet_ueber() {
    use acts::Clip::{Interact, Talk};
    let mut film = Film::new(TimeScale::X1);
    film.frame();
    for i in 0..30 {
        film.who.act = act(Interact, i as f32 / HZ);
        let pose = film.frame();
        assert_eq!(pose.play.clip, Clip::Act(Interact));
        assert_eq!(pose.play.seconds, i as f32 / HZ);
        assert_eq!(pose.fading.is_some(), i < 12);
    }
    for i in 0..5 {
        film.who.act = act(Talk, 0.7 + i as f32 / HZ);
        let pose = film.frame();
        assert_eq!(pose.play.clip, Clip::Act(Talk));
        assert_eq!(pose.play.seconds, 0.7 + i as f32 / HZ);
        let fading = pose.fading.unwrap();
        assert_eq!(fading.clip, Clip::Act(Interact));
        assert_eq!(fading.seconds, 29.0 / HZ);
    }
    // Er geht los: Der dritte Clip wartet, bis der zweite ganz da ist.
    film.who.act = None;
    let pose = film.walk(1.0);
    assert_eq!(pose.play.clip, Clip::Act(Talk));
    assert_eq!(pose.play.seconds, 0.7 + 4.0 / HZ);

    let mut film = Film::new(TimeScale::X5);
    film.frame();
    film.who.act = act(Interact, 0.0);
    assert_eq!(film.frame().play.clip, Clip::Act(Interact));
    film.who.act = None;
    let pose = film.frame();
    assert_eq!((pose.play.clip, pose.fading), (Clip::Idle, None));
}

/// In der Pause und im Zeitraffer steht auch die Tätigkeit fest.
#[test]
fn taetigkeit_in_der_pause() {
    let mut film = Film::new(TimeScale::X1);
    film.who.act = act(acts::Clip::Talk, 0.4);
    let pose = film.frame();
    assert!(!pose.fixed);
    film.now.paused = true;
    let still = film.frame();
    assert_eq!((still.play, still.fixed), (pose.play, true));
    let mut film = Film::new(TimeScale::X20);
    film.who.act = act(acts::Clip::Talk, 0.4);
    assert!(film.frame().fixed);
}

/// Die Namen gibt es in jeder Clip-Datei, die der Leser annimmt.
#[test]
fn clips_und_kennwerte_aus_der_datei() {
    for clip in Clip::ALWAYS {
        assert!(CLIPS.contains(&clip.name()), "{clip:?}");
    }
    let clips = Clips::read(&clips().bytes()).unwrap();
    let lengths = Lengths::from(&clips.measures);
    let m = &clips.measures;
    assert_eq!(lengths.walk_stride, m.stride_m["Walk_Loop"]);
    assert_eq!(lengths.jog_stride, m.stride_m["Jog_Fwd_Loop"]);
    assert_eq!(lengths.walk, m.clip_s["Walk_Loop"]);
    assert_eq!(lengths.jog, m.clip_s["Jog_Fwd_Loop"]);
    assert_eq!(lengths.idle, m.clip_s["Idle_Loop"]);
    assert_eq!(lengths.sit, m.clip_s["Sitting_Idle_Loop"]);
    assert_eq!(lengths.sit_down, m.clip_s["Sitting_Enter"]);
    assert_eq!(lengths.stand_up, m.clip_s["Sitting_Exit"]);
}

/// Fünf Echtminuten am Morgen in `mini`, bei 1× alle auf echten Wegen, bei 5× auf den Linien
/// von LOD 2: Bei 1× bewegen sich die Beine genau so weit wie der Körper und nie zu
/// schnell. Zwischen Gehen und Laufen wechselt jemand nur, wenn ein neuer Weg beginnt.
#[test]
fn ein_morgen_in_mini() {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    let start = SimTime::at(1, 6, 30);
    for scale in [TimeScale::X1, TimeScale::X5] {
        let (content, mut sim, _) = crate::load(&args, start).unwrap();
        let rate = scale.ticks_per_real_second().unwrap();
        let residents: Vec<AgentId> = {
            let index = sim.world().resource::<AgentIndex>();
            index.0.keys().copied().collect()
        };
        let mut states: BTreeMap<AgentId, State> = BTreeMap::new();
        let (mut walked, mut jogged) = (0, 0);
        for frame in 1..=18_000_u32 {
            let ticks = f64::from(frame * rate) / f64::from(HZ);
            sim.run_until(start + ticks as u64, true);
            if scale == TimeScale::X1 && frame % 60 == 1 {
                for &id in &residents {
                    // Unterwegs geht es nicht, dann eine Sekunde später.
                    let _ = sim.set_full_for_test(id);
                }
            }
            let now = Now {
                t: scene_time(sim.now(), ticks.fract()),
                scale,
                ..Film::new(scale).now
            };
            let (registry, layout) = (&content.registry, &content.layout);
            let agents = agent_visuals(&sim, registry, "mini", layout, now.t);
            let last = std::mem::take(&mut states);
            for v in agents {
                let who = Resident {
                    agent: v.agent,
                    position: Vec3::new(v.position.x, v.position.y, v.position.z),
                    walked: v.walked,
                    glide: None,
                    spot: None,
                    sits: Stage::Seated.into(),
                    act: None,
                };
                let old = last.get(&v.agent);
                let state = advance(old, &now, &who, &L);
                if let Some(old) = old
                    && let (Some(from), Some(to)) = (old.walked, v.walked)
                {
                    match state.gait {
                        Clip::Jog => jogged += 1,
                        _ => walked += 1,
                    }
                    // Im ersten Bild kennt noch keiner sein Tempo.
                    if state.gait != old.gait && frame > 2 {
                        assert!(from < 0.5, "{}: {from} m, {scale:?}", v.label);
                    }
                    let step = who.position - old.position;
                    if scale == TimeScale::X1 && to > from && step.length() < reach(0.5) {
                        let cycles = (state.cycle - old.cycle).rem_euclid(1.0);
                        let stride = match state.gait {
                            Clip::Jog => 3.0,
                            _ => 1.5,
                        };
                        let want = f64::from(step.xz().length()) / stride;
                        assert!((cycles - want).abs() < 1e-9, "{}: {cycles}", v.label);
                    }
                }
                states.insert(v.agent, state);
            }
        }
        println!("{scale:?}: {walked} Bilder gegangen, {jogged} gelaufen");
        assert!(walked > 10_000 && jogged > 500);
    }
}

/// Szene, Plätze, Gleiten und Pose hintereinander, wie die Ansicht sie verbinden soll: Eine
/// Nacht und einen Vormittag lang bei 5× steht niemand zwischendurch neben seinem Bett auf,
/// auch nicht in den Lücken zwischen zwei Aufgaben. Bei 1× dasselbe am Morgen auf echten
/// Wegen. Und niemand steht nur für einen Wimpernschlag zwischen zwei Wegen.
#[test]
fn die_ganze_kette_in_mini() {
    let args = crate::args::parse(std::iter::empty()).unwrap();
    for (scale, start, hz) in [
        (TimeScale::X5, SimTime::at(1, 0, 0), 144_u32),
        (TimeScale::X5, SimTime::at(1, 6, 0), 144),
        (TimeScale::X1, SimTime::at(1, 6, 0), 60),
    ] {
        let (content, mut sim, _) = crate::load(&args, start).unwrap();
        let furnishing = city_graybox::furnish_registry(&content.registry, "mini").unwrap();
        let spots = Spots::new(&furnishing.1, |_| true);
        let rate = scale.ticks_per_real_second().unwrap();
        let mut seen: BTreeMap<AgentId, Seen> = BTreeMap::new();
        let mut states: BTreeMap<AgentId, State> = BTreeMap::new();
        let mut glide = Glide::default();
        let mut stood: BTreeMap<AgentId, u32> = BTreeMap::new();
        let (mut lying, mut seated, mut gaps) = (0, 0, 0);
        // Vier Echtminuten.
        for frame in 1..=240 * hz {
            let ticks = f64::from(frame * rate) / f64::from(hz);
            sim.run_until(start + ticks as u64, true);
            if scale == TimeScale::X1 && frame % 60 == 1 {
                let index = sim.world().resource::<AgentIndex>();
                for id in index.0.keys().copied().collect::<Vec<_>>() {
                    let _ = sim.set_full_for_test(id);
                }
            }
            let now = Now {
                t: scene_time(sim.now(), ticks.fract()),
                scale,
                seconds: 1.0 / hz as f32,
                ..Film::new(scale).now
            };
            let mut scene = CurrentScene::at(&sim, &content, ticks.fract()).0;
            let raw = scene.clone();
            let old_seen = std::mem::take(&mut seen);
            for v in &mut scene.agents {
                let at = spots.follow(old_seen.get(&v.agent), v, 1.0, now.t);
                at.apply(v, 1.0);
                seen.insert(v.agent, at);
            }
            glide.apply(&mut scene, now.t, now.seconds);
            let old = std::mem::take(&mut states);
            for (v, raw) in scene.agents.iter().zip(&raw.agents) {
                let who = Resident {
                    agent: v.agent,
                    position: Vec3::new(v.position.x, v.position.y, v.position.z),
                    walked: v.walked,
                    glide: glide.way(v.agent),
                    spot: seen[&v.agent].spot.as_ref(),
                    sits: Stage::Seated.into(),
                    act: None,
                };
                let last = old.get(&v.agent);
                let state = advance(last, &now, &who, &L);
                // Wie viele Bilder er steht, seit er sich zuletzt bewegt hat.
                if state.clip.moves() {
                    let frames = stood.insert(v.agent, 0).unwrap_or(0);
                    let blink = frames > 0 && frames * 30 < hz;
                    assert!(!blink, "{} zuckt, {scale:?}: {frames} Bilder", v.label);
                } else if let Some(frames) = stood.get_mut(&v.agent) {
                    *frames += 1;
                }
                let sleeps = |s: &State| s.clip == Clip::Lie;
                lying += u32::from(sleeps(&state));
                seated += u32::from(state.clip == Clip::Sit);
                if let Some(last) = last {
                    let gap = raw.state == VisualState::Idle && raw.action.is_none();
                    if sleeps(last) && gap && last.walked.is_none() {
                        gaps += 1;
                        assert_eq!(state.pose, last.pose, "{}", v.label);
                        assert_eq!(state.position, last.position, "{}", v.label);
                    }
                    // Der Schlaf endet nur mit einer anderen Tätigkeit.
                    if sleeps(last) && !sleeps(&state) {
                        assert!(!raw.asleep, "{} ist aufgestanden", v.label);
                    }
                }
                states.insert(v.agent, state);
            }
        }
        println!("{scale:?}: {lying} liegend, {seated} sitzend, {gaps} Lücken");
        assert!(lying > 1_000 && seated > 100 && gaps >= 10);
    }
}

/// Beginnt ein Clip neu, während er noch ausblendet, bleibt der alte stehen, bis er weg ist.
/// Erst dann blendet er wieder ein, an der neuen Stelle. Ohne Überblenden gilt sie sofort.
#[test]
fn neu_beginnen_beim_ausblenden() {
    let act = |seconds| {
        let clip = acts::Clip::Interact;
        let fixed = false;
        Some(acts::Play {
            clip,
            seconds,
            fixed,
        })
    };
    let clip = Clip::Act(acts::Clip::Interact);
    for scale in [TimeScale::X1, TimeScale::X5] {
        let mut film = Film::new(TimeScale::X1);
        film.who.act = act(0.7);
        film.frame();
        film.who.act = None;
        for _ in 0..4 {
            assert_eq!(film.frame().fading.unwrap().seconds, 0.7);
        }
        film.now.scale = scale;
        let (mut last, mut out) = (1.0, 0);
        for frame in 0..30 {
            film.who.act = act(frame as f32 / HZ);
            let pose = film.frame();
            if let Some(old) = pose.fading.filter(|f| f.clip == clip) {
                assert_eq!((pose.play.clip, old.seconds), (Clip::Idle, 0.7));
                assert!(old.weight < last);
                (last, out) = (old.weight, out + 1);
            } else if pose.play.clip == clip {
                assert_eq!(pose.play.seconds, frame as f32 / HZ);
            }
        }
        assert_eq!(film.state.as_ref().unwrap().pose.play.weight, 1.0);
        assert_eq!(film.state.unwrap().pose.play.clip, clip);
        match scale {
            TimeScale::X1 => assert!((6..9).contains(&out), "{out}"),
            _ => assert_eq!(out, 0),
        }
    }
}

/// Hinsetzen, Sitzen, Aufstehen und Weggehen hintereinander: Die Stelle im Clip kommt von
/// außen, kein Gewicht springt, und wer aufgestanden ist, sinkt nicht zurück. Beginnt das
/// Hinsetzen neu, während es noch ausblendet, wartet es.
#[test]
fn hinsetzen_bis_weggehen() {
    let sofa = spot("sofa", true);
    let mut film = Film::new(TimeScale::X1);
    film.walk(1.0);
    for _ in 0..15 {
        film.stop();
    }
    film.who.spot = Some(&sofa);
    let mut seen = Vec::new();
    for (stage, frames) in [
        (Stage::Down, 90),
        (Stage::Seated, 60),
        (Stage::Up, 60),
        (Stage::Risen, 20),
    ] {
        for frame in 1..=frames {
            let seconds = frame as f32 / HZ;
            film.who.sits = sitting::Shown { stage, seconds };
            let pose = film.frame();
            if matches!(stage, Stage::Down | Stage::Up) {
                assert_eq!(pose.play.seconds, seconds);
            }
            // Im zwölften Bild entscheidet die Rundung.
            let blends = pose.fading.is_some();
            assert!(frame == 12 || blends == (frame < 12), "{stage:?} {frame}");
            assert!(!pose.fixed && pose.lift == 0.0);
            if seen.last() != Some(&pose.play.clip) {
                seen.push(pose.play.clip);
            }
        }
    }
    assert_eq!(seen, [Clip::SitDown, Clip::Sit, Clip::StandUp, Clip::Idle]);

    let mut film = Film::new(TimeScale::X1);
    let down = |frame: i32| sitting::Shown {
        stage: Stage::Down,
        seconds: frame as f32 / HZ,
    };
    (film.who.spot, film.who.sits) = (Some(&sofa), down(30));
    assert_eq!(film.frame().play.seconds, 0.5);
    film.who.sits = Stage::Risen.into();
    film.frame();
    for frame in 0..30 {
        film.who.sits = down(frame);
        let pose = film.frame();
        let plays = [Some(pose.play), pose.fading].into_iter().flatten();
        for play in plays.filter(|p| p.clip == Clip::SitDown) {
            let new = play.seconds == down(frame).seconds;
            assert!(new || play.seconds == 0.5, "{frame}: {pose:?}");
            assert!(new || pose.play.clip == Clip::Idle);
        }
    }
    assert_eq!(film.state.unwrap().pose.play.clip, Clip::SitDown);
}
