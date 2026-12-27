//! Ohne GLB, ohne Szene und ohne Bevy-App.

use super::*;
use crate::bridge::X1_TICKS;

const L: Lengths = Lengths {
    walk_stride: 1.5,
    jog_stride: 3.0,
    walk: 1.25,
    jog: 0.75,
    idle: 2.0,
    sit: 4.0,
    sit_down: 4.0 / 3.0,
    stand_up: 31.0 / 30.0,
};
const STARTS: SimTime = SimTime(1_000);
/// 20 s bei 1×.
const ENDS: SimTime = SimTime(1_600);
const TIMES: Option<(SimTime, SimTime)> = Some((STARTS, ENDS));

fn at(t: f64, scale: TimeScale) -> Now {
    Now {
        t,
        seconds: 1.0 / 60.0,
        scale,
        x1: X1_TICKS,
        paused: false,
        held: false,
    }
}

fn x1(t: f64) -> Now {
    at(t, TimeScale::X1)
}

/// Mit Vorgeschichte: Er kam zur Zeit `from` an, `now` sind die Bilder danach.
fn film(from: f64, frames: impl IntoIterator<Item = Now>) -> State {
    let first = advance(None, false, &x1(from), TIMES, false, &L);
    let next = |last: State, now: Now| advance(Some(&last), false, &now, TIMES, false, &L);
    frames.into_iter().fold(first, next)
}

/// Eine Echtsekunde im Clip dauert eine Echtsekunde. Aufzustehen beginnt er so, dass er bei
/// `ends_at` fertig ist, bei jedem Vergleichstempo und jeder Bildrate.
#[test]
fn aufstehen_endet_bei_ends_at() {
    for (x1, hz) in [(24, 60.0), (30, 60.0), (30, 144.0), (30, 24.0), (60, 60.0)] {
        let ticks = f64::from(x1) / hz;
        let mut last: Option<State> = None;
        let mut stages = Vec::new();
        for frame in 0.. {
            let t = 1_000.0 + ticks * f64::from(frame);
            if t >= 1_600.0 {
                break;
            }
            let now = Now {
                x1,
                ..at(t, TimeScale::X1)
            };
            let next = advance(last.as_ref(), false, &now, TIMES, false, &L);
            let (stage, seconds) = (next.shown.stage, f64::from(next.shown.seconds));
            match stage {
                Stage::Down => assert!((seconds - (t - 1_000.0) / f64::from(x1)).abs() < 1e-5),
                Stage::Up => {
                    let left = f64::from(L.stand_up) - seconds;
                    assert!(
                        (left - (1_600.0 - t) / f64::from(x1)).abs() < 1e-5,
                        "{left}"
                    );
                }
                _ => assert_eq!(stage, Stage::Seated),
            }
            if stages.last() != Some(&stage) {
                stages.push(stage);
            }
            last = Some(next);
        }
        assert_eq!(stages, [Stage::Down, Stage::Seated, Stage::Up]);
        // Ein Bild vor dem Ende fehlt höchstens ein Bild.
        let last = last.unwrap();
        assert!(f64::from(L.stand_up - last.shown.seconds) <= 1.0 / hz + 1e-5);
        // Danach bleibt er im letzten Bild, bis er losgegangen wäre, und steht dann.
        let mut gone = last;
        for frame in 0..100 {
            let since = ticks * f64::from(frame);
            let now = Now {
                x1,
                ..at(1_600.0 + since, TimeScale::X1)
            };
            gone = advance(Some(&gone), false, &now, None, false, &L);
            let want = match since < HOLD {
                true => last.shown,
                false => Stage::Risen.into(),
            };
            assert_eq!(gone.shown, want, "{since} Ticks danach");
        }
    }
}

/// Der Körper kommt noch aus dem Möbel, die Figur steht am Platz: So lange bleibt sie, wie sie
/// war, auch über [`HOLD`] hinaus. Danach steht sie. Ab 5× steht oder sitzt sie wie sonst.
#[test]
fn koerper_noch_im_moebel() {
    for t in [1_010.0, 1_300.0, 1_580.0] {
        let last = film(1_000.0, [x1(t)]);
        let mut gone = last;
        for ticks in 1..20 {
            let now = x1(t + f64::from(ticks));
            gone = advance(Some(&gone), false, &now, None, true, &L);
            assert_eq!(gone.shown, last.shown, "{t}, {ticks}");
        }
        let gone = advance(Some(&gone), false, &x1(t + 20.0), None, false, &L);
        assert_eq!(gone.shown, Stage::Risen.into());
    }
    let up = film(1_000.0, [x1(1_580.0)]);
    let fast = at(1_585.0, TimeScale::X5);
    let gone = advance(Some(&up), false, &fast, None, true, &L);
    assert_eq!(gone.shown, Stage::Risen.into());
}

/// Wer erst ankommt, wenn die Tätigkeit schon läuft, setzt sich trotzdem ganz hin, steht
/// aber pünktlich auf. Bleibt dafür zu wenig Zeit, gibt es beides nicht.
#[test]
fn zu_spaet_am_platz() {
    assert_eq!(film(1_061.0, []).shown, Shown::from(Stage::Down));
    let half = film(1_061.0, [x1(1_081.0)]).shown;
    assert_eq!(half.stage, Stage::Down);
    assert!((half.seconds - 20.0 / 30.0).abs() < 1e-5, "{half:?}");
    let up = film(1_061.0, [x1(1_585.0)]).shown;
    assert_eq!(up.stage, Stage::Up);
    assert!((L.stand_up - up.seconds - 0.5).abs() < 1e-5, "{up:?}");
    // 40 + 30 + 31 Ticks braucht es.
    assert_eq!(film(1_498.9, []).shown.stage, Stage::Down);
    assert_eq!(film(1_499.5, []).shown.stage, Stage::Seated);
}

/// Zu kurz für beide Clips: Er sitzt nur und steht zu `ends_at` schon wieder.
#[test]
fn kurze_interaktionen() {
    for ticks in [5, 30, 71, 100] {
        let ends = STARTS + ticks;
        let mut last = None;
        for frame in 0..2 * ticks {
            let t = 1_000.0 + frame as f64 / 2.0;
            let next = advance(
                last.as_ref(),
                false,
                &x1(t),
                Some((STARTS, ends)),
                false,
                &L,
            );
            let want = match ends.ticks() as f64 - t <= 6.0 {
                true => Stage::Risen,
                false => Stage::Seated,
            };
            assert_eq!(next.shown, Shown::from(want), "{ticks} Ticks, {t}");
            last = Some(next);
        }
    }
    let ends = STARTS + 102;
    let long = advance(None, false, &x1(1_000.0), Some((STARTS, ends)), false, &L);
    assert_eq!(long.shown.stage, Stage::Down);
}

/// Mittendrin geladen ist er genau so weit wie ohne Laden, zu jeder Zeit. Eine Aufnahme zeigt
/// dasselbe, egal was vorher war und auf welcher Stufe.
#[test]
fn geladen_und_aufgenommen() {
    let mut played = film(1_000.0, []);
    for half in 1..1_200 {
        let now = x1(1_000.0 + f64::from(half) / 2.0);
        played = advance(Some(&played), false, &now, TIMES, false, &L);
        assert_eq!(
            advance(None, true, &now, TIMES, false, &L),
            played,
            "{half}"
        );
        for scale in [TimeScale::X1, TimeScale::X5, TimeScale::X120] {
            let held = Now {
                scale,
                held: true,
                x1: 60,
                paused: true,
                ..now
            };
            let other = film(1_300.0, [at(1_400.0, TimeScale::X5)]);
            for last in [None, Some(&played), Some(&other)] {
                let shot = advance(last, false, &held, TIMES, false, &L);
                assert_eq!(shot, played, "{half}, {scale:?}");
            }
        }
    }
    // Eine Aufnahme gleich nach dem Ende zeigt ihn im Stehen.
    let after = Now {
        held: true,
        ..x1(1_600.0)
    };
    assert_eq!(
        advance(None, true, &after, None, false, &L).shown.stage,
        Stage::Risen
    );
}

/// Ab 5× sitzt er sofort. Zurück auf 1× setzt er sich nicht noch einmal und steht pünktlich
/// auf. Wer beim Aufstehen auf 5× wechselt, setzt sich nicht wieder.
#[test]
fn tempowechsel() {
    for fast in [TimeScale::X5, TimeScale::X20, TimeScale::X120] {
        let down = film(1_000.0, [x1(1_010.0)]);
        assert_eq!(down.shown.stage, Stage::Down);
        let step = |last: &State, now| advance(Some(last), false, &now, TIMES, false, &L);
        let seated = step(&down, at(1_012.0, fast));
        assert_eq!(seated.shown.stage, Stage::Seated, "{fast:?}");
        let seated = step(&seated, x1(1_014.0));
        assert_eq!(seated.shown.stage, Stage::Seated, "{fast:?}");
        assert_eq!(step(&seated, at(1_590.0, fast)).shown.stage, Stage::Seated);
        let up = step(&seated, x1(1_580.0));
        assert_eq!(up.shown.stage, Stage::Up);
        let risen = step(&up, at(1_585.0, fast));
        assert_eq!(risen.shown.stage, Stage::Risen);
        assert_eq!(step(&risen, x1(1_590.0)).shown.stage, Stage::Risen);
        // In der Lücke danach bleibt jeder, wie er war.
        for (last, want) in [(seated, Stage::Seated), (risen, Stage::Risen)] {
            let gap = advance(Some(&last), false, &at(1_601.0, fast), None, false, &L);
            assert_eq!(gap.shown.stage, want);
        }
        // Mitten im Hinsetzen geladen.
        let loaded = advance(None, true, &at(1_010.0, fast), TIMES, false, &L);
        assert_eq!(loaded.shown.stage, Stage::Seated);
    }
}

/// In der Pause ändert auch ein Wechsel der Stufe nichts. Danach geht es weiter.
#[test]
fn pause() {
    let down = film(1_000.0, [x1(1_010.0)]);
    let mut last = down;
    for scale in [TimeScale::X1, TimeScale::X5, TimeScale::X20, TimeScale::X1] {
        let now = Now {
            paused: true,
            ..at(1_010.0, scale)
        };
        last = advance(Some(&last), false, &now, TIMES, false, &L);
        assert_eq!(last, down);
    }
    let next = advance(Some(&last), false, &x1(1_010.5), TIMES, false, &L).shown;
    assert!((next.seconds - down.shown.seconds - 1.0 / 60.0).abs() < 1e-5);
}

/// Bricht er ab, bleibt er für [`HOLD`] genau, wie er war, und steht dann, egal wie weit er
/// war. Setzt er sich danach wieder, fängt er von vorn an.
#[test]
fn abbruch() {
    for t in [1_010.0, 1_300.0, 1_580.0] {
        let last = film(1_000.0, [x1(t)]);
        let mut gone = last;
        for half in 0..20 {
            let since = f64::from(half) / 2.0;
            gone = advance(Some(&gone), false, &x1(t + since), None, false, &L);
            let want = match since < HOLD {
                true => last.shown,
                false => Stage::Risen.into(),
            };
            assert_eq!(gone.shown, want, "{t}, {since}");
        }
        let again = Some((SimTime(t as u64 + 12), SimTime(3_000)));
        let again = advance(Some(&gone), false, &x1(t + 12.0), again, false, &L);
        assert_eq!(again.shown, Stage::Down.into());
    }
}

/// Folgt gleich auf den Abbruch die nächste Tätigkeit am Platz, springt nichts: Hinsetzen geht
/// weiter, wo es abbrach, und wer saß, bleibt sitzen. Wer aufstand, setzt sich neu.
#[test]
fn gleich_wieder_nach_abbruch() {
    let again = |t: f64, gap: f64| {
        let last = film(1_000.0, [x1(t)]);
        let gone = advance(Some(&last), false, &x1(t + 0.5), None, false, &L);
        let times = Some((SimTime(t as u64 + 1), SimTime(3_000)));
        let next = |last: State, t| advance(Some(&last), false, &x1(t), times, false, &L);
        let first = next(gone, t + 0.5 + gap);
        (last, first, next(first, t + 1.0 + gap))
    };
    let (last, first, then) = again(1_010.0, 1.0);
    assert_eq!(first.shown.stage, Stage::Down);
    assert!((first.shown.seconds - last.shown.seconds).abs() < 1e-5);
    let step = then.shown.seconds - first.shown.seconds;
    assert!((step - 1.0 / 60.0).abs() < 1e-5, "{step}");
    let (_, first, then) = again(1_300.0, 1.0);
    assert_eq!([first, then].map(|s| s.shown), [Stage::Seated.into(); 2]);
    assert_eq!(again(1_580.0, 1.0).1.shown, Stage::Down.into());
    // Dazwischen glitt er an einen anderen Platz.
    for t in [1_010.0, 1_300.0] {
        assert_eq!(again(t, 8.0).1.shown, Stage::Down.into());
    }
}
