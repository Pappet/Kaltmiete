//! Lauf in Stücken und Zwischenspeicher.

use super::scenarios::scenario;
use crate::buildings::coldest_room;
use crate::economy::Scope;
use crate::history::History;
use crate::run::{Run, UnitChoice, Views};
use crate::warnings::WarningKind;
use city_core::SimTime;
use std::rc::Rc;
use std::time::Duration;

fn run(name: &str) -> Run {
    let (registry, mut sim) = scenario(name);
    let history = History::start(&mut sim);
    Run::new(registry, sim, history)
}

/// Ein Sprung in Stücken lässt Simulation und Aufzeichnung genau so zurück wie
/// einer am Stück, auch neben dem Raster der Abtastung.
#[test]
fn a_jump_in_pieces_equals_one_in_a_single_piece() {
    let (mut whole, mut pieces) = (
        run("vernachlaessigter_mangel"),
        run("vernachlaessigter_mangel"),
    );
    for target in [SimTime::at(0, 7, 3), SimTime::at(4, 9, 14)] {
        whole.advance(target);
        let mut count = 1;
        while !pieces.advance_for(target, Duration::ZERO) {
            count += 1;
        }
        assert!(count > 40, "nur {count} Stücke");
        assert_eq!(whole.now(), target);
        assert_eq!(pieces.now(), target);
        assert_eq!(whole.state_hash(), pieces.state_hash());
        let [a, b] = [&whole, &pieces].map(|run| format!("{:?}", run.history()));
        assert!(a == b, "Aufzeichnung weicht ab bei {target}");
    }
    assert!(whole.history().warnings.counts().total > 0);
}

#[test]
fn a_jump_with_time_left_arrives_at_once() {
    let mut run = run("mini_7_tage");
    let target = SimTime::at(0, 3, 0);
    assert!(run.advance_for(target, Duration::MAX));
    assert_eq!(run.now(), target);
    assert!(run.advance_for(SimTime::ZERO, Duration::ZERO), "schon da");
    assert_eq!(run.now(), target);
}

/// Ohne Änderung kommt jede Ansicht aus dem Zwischenspeicher, nach jedem
/// Vorrücken und in jedem anderen Lauf neu.
#[test]
fn views_are_built_once_per_state() {
    fn look(views: &mut Views, run: &Run) -> Vec<*const ()> {
        fn address<T>(value: &Rc<T>) -> *const () {
            Rc::as_ptr(value).cast()
        }
        let agent = *run.history().agents.keys().next().unwrap();
        let units = views.units(run);
        let unit = units.iter().find(|u| !u.rooms.is_empty()).unwrap();
        let choice = UnitChoice {
            unit: unit.key.clone(),
            heated: unit.heated,
            room: coldest_room(unit).map(|r| r.place),
            day: 0,
            chain: 0..1,
        };
        vec![
            address(&units),
            address(&views.agents(run)),
            address(&views.agent(run, agent)),
            address(&views.goods(run, None)),
            address(&views.inventory(run)),
            address(&views.economy(run, Scope::Total)),
            address(&views.contracts(run)),
            address(&views.unit(run, choice)),
            address(&views.warnings(run, Some(WarningKind::BusinessNegative))),
        ]
    }
    let mut run_a = run("mini_7_tage");
    let run_b = run("mini_7_tage");
    let mut views = Views::default();
    let first = look(&mut views, &run_a);
    assert_eq!(look(&mut views, &run_a), first);

    // Beide Speicher leben, also ist eine gleiche Adresse derselbe Wert.
    let mut kept = std::mem::take(&mut views);
    let fresh = |now: &[*const ()], old: &[*const ()]| now.iter().zip(old).all(|(a, b)| a != b);
    run_a.advance(SimTime::at(0, 0, 1));
    let second = look(&mut views, &run_a);
    assert!(fresh(&second, &first));
    // Dieselbe Uhrzeit in einem anderen Lauf ist ein anderer Stand.
    assert_ne!(look(&mut kept, &run_b), second);
}

/// Jedes Feld der Auswahl zählt. Im Fenster ändern sich manche nur zusammen.
#[test]
fn every_part_of_a_unit_choice_counts() {
    let run = run("mini_7_tage");
    let mut views = Views::default();
    let units = views.units(&run);
    let [a, b] = [&units[0], &units[1]];
    let base = UnitChoice {
        unit: a.key.clone(),
        heated: a.heated,
        room: Some(a.rooms[0].place),
        day: 0,
        chain: 0..1,
    };
    let others = [
        UnitChoice {
            unit: b.key.clone(),
            ..base.clone()
        },
        UnitChoice {
            heated: !base.heated,
            ..base.clone()
        },
        UnitChoice {
            room: Some(b.rooms[0].place),
            ..base.clone()
        },
        UnitChoice {
            day: 1,
            ..base.clone()
        },
        UnitChoice {
            chain: 0..2,
            ..base.clone()
        },
    ];
    for other in others {
        let first = views.unit(&run, base.clone());
        let second = views.unit(&run, other.clone());
        assert!(!Rc::ptr_eq(&first, &second), "{other:?}");
    }
}
