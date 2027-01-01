use super::*;
use crate::locks::tests::game;
use crate::walk_tests::registry;
use city_core::ObjectId;
use city_sim::player::PlayerPhase;

fn sim(start: SimTime) -> SimWorld {
    crate::load(&game(), start).unwrap().1
}

fn at(day: u64, hour: u64, minute: u64) -> SimTime {
    SimTime::at(day, hour, minute)
}

fn bed() -> What {
    What::Sleep {
        object: ObjectId(1),
        interaction: "bed.sleep".into(),
    }
}

/// So bricht die Zeile unter dem Kompass um: an Wortgrenzen, 23 Zeichen in 224 Pixeln.
fn wrapped(text: &str) -> Vec<String> {
    let room = ((crate::hud::TOP_COLUMN_WIDTH - 16.0) / (crate::hud::CHAR_WIDTH * 16.0)) as usize;
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut now = String::new();
        for word in line.split(' ') {
            assert!(word.chars().count() <= room, "{word}");
            if !now.is_empty() && now.chars().count() + 1 + word.chars().count() > room {
                lines.push(std::mem::take(&mut now));
            }
            if !now.is_empty() {
                now.push(' ');
            }
            now += word;
        }
        lines.push(now);
    }
    lines
}

/// Titel, Ziel und Tasten je Kasten.
#[test]
fn seiten_des_kastens() {
    let sim = sim(at(0, 7, 0));
    let page = |what: What, until| {
        page(
            &Panel {
                what,
                until,
                set: None,
            },
            &sim,
        )
    };
    let wait = page(What::Wait, Some(at(0, 9, 30)));
    assert_eq!(
        (wait.title, wait.goal.as_str()),
        ("Warten", "Bis 09:30 · 2 h 30 min")
    );
    assert_eq!(wait.keys, "↑↓ Zeit · Eingabe wartet · R schließt");
    assert_eq!(page(What::Wait, None).goal, "Bis etwas geschieht");
    let sleep = page(bed(), Some(at(0, 14, 0)));
    assert_eq!(
        (sleep.title, sleep.goal.as_str()),
        ("Schlafen", "Wecker 14:00 · 7 h")
    );
    assert_eq!(sleep.keys, "↑↓ Zeit · E schläft · R schließt");
    let longest = page(bed(), Some(at(0, 15, 0))).goal;
    assert_eq!(longest, "Wecker 15:00 · 8 h · höchstens 8 h");
    let on = What::SleepOn {
        interaction: "bed.sleep".into(),
    };
    assert_eq!(page(on, Some(at(0, 14, 0))).title, "Weiterschlafen");
}

/// Jeder Grund hat seinen Satz, und alle passen in zwei Zeilen unter den Kompass.
#[test]
fn gruende_des_endes() {
    let registry = registry();
    let mut sim = sim(at(0, 7, 0));
    let say = |reason: HaltReason, slept: bool, want: Option<&str>| {
        let halt = Halt {
            at: at(0, 7, 0),
            reason,
        };
        let text = ended(&halt, slept, &sim, &registry);
        assert_eq!(text.as_deref(), want);
        assert!(text.is_none_or(|t| wrapped(&t).len() <= 2), "{want:?}");
    };
    say(HaltReason::Time, true, Some("07:00 – dein Wecker"));
    say(HaltReason::Time, false, Some("07:00 – fertig gewartet"));
    let start = at(0, 8, 0);
    let shift = "Deine Schicht beginnt um 08:00";
    say(HaltReason::Shift { start }, false, Some(shift));
    say(HaltReason::InteractionEnded, true, None);
    for id in registry.needs.keys() {
        let text = critical(id, &registry);
        assert!(!text.starts_with("Angehalten"), "{id} hat keinen Satz");
        say(HaltReason::Need { need: id.clone() }, true, Some(&text));
    }
    let new = "Angehalten: warmth".to_owned();
    assert_eq!(critical("warmth", &registry), new);

    // Aus dem Spiel: Ein Defekt sagt, dass etwas kaputt ist, seine Nachricht, was.
    let radiator = city_sim::object_id("mini", "a_flat_2_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let id = sim.player_messages().next_back().unwrap().id;
    let say = |reason| {
        let halt = Halt {
            at: sim.now(),
            reason,
        };
        ended(&halt, false, &sim, &registry).unwrap()
    };
    let post = say(HaltReason::Message { id });
    let defect = say(HaltReason::Defect { id });
    assert_eq!(post, "Angehalten:\ndringende Post");
    assert_eq!(defect, "Angehalten:\netwas ist kaputt");
    for text in [post, defect] {
        assert!(wrapped(&text).len() <= 2, "{text}");
    }
}

/// Die Zeile, solange er läuft, steht mit und ohne Ziel in zwei Zeilen.
#[test]
fn zeile_im_zeitraffer() {
    let until = Some(at(0, 7, 0));
    for (until, sleeps, want) in [
        (until, true, "Du schläfst bis 07:00"),
        (None, true, "Du schläfst"),
        (until, false, "Du wartest bis 07:00"),
        (None, false, "Du wartest"),
    ] {
        let text = running(until, sleeps, false);
        // `1` beendete nur den Zeitraffer, er schliefe weiter.
        let key = if sleeps { "F steht auf" } else { "1 beendet" };
        assert_eq!(wrapped(&text), [want, key]);
        let steered = running(until, sleeps, true);
        let want = until.map_or("Zeitraffer", |_| "Zeitraffer bis 07:00");
        assert_eq!(wrapped(&steered), [want, "1 beendet"]);
    }
}

/// Der Wecker nennt nach dem Einschlafen die ganze Schlafdauer.
#[test]
fn hoechstdauer_ab_dem_einschlafen() {
    let sim = sim(at(0, 7, 0));
    assert!(!matches!(
        sim.player_task().map(|t| t.phase),
        Some(PlayerPhase::Running { .. })
    ));
    let panel = |until| Panel {
        what: bed(),
        until,
        set: None,
    };
    assert_eq!(panel(Some(at(0, 14, 30))).limit(&sim), None);
    let longest = panel(Some(at(0, 15, 0))).limit(&sim);
    assert_eq!(longest, Some(8 * SimTime::TICKS_PER_HOUR));
}
