use super::super::tests::{START, registry, stand_in, with_player};
use super::super::{PlayerEventKind, place_of};
use super::*;
use crate::ai::{DecisionLog, PlaceIndex};
use crate::climate::{PlaceClimate, RoomClimate, refresh_agent};
use crate::day_plan::DayPlanTracker;
use crate::economy::Ledger;
use crate::execution::{TaskEvent, TaskEventKind};
use crate::goods::{Items, unpaid_without_task};
use crate::household::{ChoreStatus, ExpireReason, HouseholdChores};
use crate::objects::{
    ActiveInteraction, InteractionContext, InteractionError, ObjectIndex, ObjectState,
    start_interaction_in_world,
};
use crate::population::object_id;
use crate::scheduler::AgentRng;
use crate::test_support::{without_foraging, without_gigs};
use city_content::PlayerStartDef;
use city_core::{Intent, Money, PlaceId, TimeScale, Vec3};
use std::collections::BTreeMap;

const NOON: SimTime = SimTime::at(1, 12, 0);

fn send(sim: &mut SimWorld, intent: Intent) {
    sim.push_intent(sim.now(), intent).unwrap();
}

fn switch(sim: &mut SimWorld, on: bool) {
    send(sim, Intent::SetAutopilot(on));
}

fn choose(object: &str, interaction: &str) -> Intent {
    Intent::ChooseInteraction {
        object: object_id("mini", object),
        interaction: interaction.into(),
    }
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

/// Entscheidungen des Spielers im Protokoll.
fn decisions(sim: &SimWorld, player: Entity) -> Vec<crate::ai::Decision> {
    let log = sim.world().get::<DecisionLog>(player).unwrap();
    log.entries.iter().cloned().collect()
}

fn kinds(sim: &mut SimWorld) -> Vec<PlayerEventKind> {
    let events = sim.drain_player_events();
    events.into_iter().map(|e| e.kind).collect()
}

/// Dienstagmittag, von Hand, mit Protokoll der Aktionswahl.
fn at_noon() -> (SimWorld, AgentId, Entity) {
    let (mut sim, player) = with_player(&registry(), &START);
    sim.set_decision_logging(true);
    sim.run_until(NOON, true);
    let id = sim.player().unwrap();
    (sim, id, player)
}

/// Dasselbe, seit einem Tick im Autopilot.
fn engaged_at_noon() -> (SimWorld, AgentId, Entity) {
    let (mut sim, id, player) = at_noon();
    switch(&mut sim, true);
    sim.step();
    assert_eq!(sim.autopilot_since(), Some(NOON));
    (sim, id, player)
}

/// Steht der Spieler still und wählt nicht? Prüft drei Stunden lang.
fn assert_idle(sim: &mut SimWorld, player: Entity) {
    let before = decisions(sim, player).len();
    sim.drain_task_events();
    sim.run_until(sim.now() + 3 * SimTime::TICKS_PER_HOUR, true);
    assert_eq!(decisions(sim, player).len(), before);
    assert!(sim.world().get::<CurrentTask>(player).is_none());
    assert!(sim.world().get::<DayPlans>(player).is_none());
    let id = sim.player().unwrap();
    assert!(sim.drain_task_events().iter().all(|e| e.agent != id));
}

/// Ohne Autopilot wählt der Spieler vier Tage lang nichts, auch hungrig.
#[test]
fn ohne_autopilot_waehlt_er_nichts() {
    let (mut sim, player) = with_player(&registry(), &START);
    sim.set_decision_logging(true);
    let id = sim.player().unwrap();
    for hour in 1..=4 * 24 {
        sim.run_until(SimTime(hour * SimTime::TICKS_PER_HOUR), true);
        assert!(sim.drain_task_events().iter().all(|e| e.agent != id));
    }
    assert!(decisions(&sim, player).is_empty());
    assert_eq!(sim.autopilot_since(), None);
}

/// `[Pose, an]`: Die Pose gibt noch den Ort, dann gilt sie nicht mehr, und er
/// entscheidet im selben Tick nach dem Plan eines Arbeitslosen. `[an, Pose]`: aus,
/// an der neuen Stelle, und niemand wählt mehr für ihn.
#[test]
fn einschalten_und_ausschalten() {
    let (mut sim, id, player) = at_noon();
    stand_in(&mut sim, "kiosk_shop");
    switch(&mut sim, true);
    sim.step();
    assert!(sim.autopilot());
    assert_eq!(sim.autopilot_since(), Some(NOON));
    assert_eq!(sim.inputs().player_pose, None);
    let world = sim.world();
    assert_eq!(world.get::<PlayerActivity>(player).unwrap().pose, None);
    assert_eq!(place_of(world, player), Some(place(&sim, "kiosk_shop")));
    let first = decisions(&sim, player);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].at, NOON);

    // Derselbe Plan wie bei einem echten Arbeitslosen mit dieser ID, für heute und,
    // weil 04:00 vorbei ist, für morgen.
    let reg = registry();
    let mut other = SimWorld::new(1, &reg);
    other.run_until(NOON, true);
    let twin = other.spawn_agent_with_role(id, AUTOPILOT_ROLE, None);
    let twin = other.world().get::<DayPlans>(twin.unwrap());
    let plans = sim.world().get::<DayPlans>(player);
    assert_eq!(plans, twin);
    assert!(plans.unwrap().for_day(2).is_some());

    // Die Rolle selbst hat er nicht.
    assert!(sim.world().get::<Role>(player).is_none());

    sim.run_until(NOON + 5, true);
    switch(&mut sim, true);
    stand_in(&mut sim, "main_street");
    sim.step();
    assert!(!sim.autopilot());
    assert_eq!(sim.autopilot_since(), None);
    let street = place(&sim, "main_street");
    assert_eq!(place_of(sim.world(), player), Some(street));
    assert_idle(&mut sim, player);
    assert_eq!(place_of(sim.world(), player), Some(street));
}

/// Schon eine unveränderte Pose schaltet aus, ebenso Wahl, Abbruch, Abschluss und der
/// Schalter. Unterwegs bricht der Task ab, die Wahl gilt gleich.
#[test]
fn jede_steuerung_schaltet_aus() {
    let done = Intent::CompleteInteraction {
        quality: 1.0,
        elapsed: 1,
    };
    for intent in [
        Intent::SetAutopilot(false),
        Intent::AbortInteraction,
        done,
        choose("a_flat_2_bed", "bed.sleep"),
    ] {
        let (mut sim, _, player) = engaged_at_noon();
        let chose = matches!(intent, Intent::ChooseInteraction { .. });
        send(&mut sim, intent);
        sim.step();
        assert_eq!(sim.autopilot_since(), None);
        assert!(sim.world().get::<DayPlans>(player).is_none());
        if chose {
            assert!(matches!(
                kinds(&mut sim)[..],
                [PlayerEventKind::Started { .. }]
            ));
        } else {
            assert!(kinds(&mut sim).is_empty());
            assert_idle(&mut sim, player);
        }
    }
}

/// `[Wahl, an]`: Der Autopilot steuert, die Wahl bekommt trotzdem ihre Antwort;
/// Abbruch und Abschluss verfallen. Bei aus- und bei schon eingeschaltetem Autopilot.
#[test]
fn eingaben_vor_dem_einschalten() {
    for running in [false, true] {
        let (mut sim, id, _) = if running {
            engaged_at_noon()
        } else {
            at_noon()
        };
        let before = sim.autopilot_since();
        send(&mut sim, choose("a_flat_2_bed", "bed.sleep"));
        switch(&mut sim, true);
        sim.step();
        assert_eq!(
            kinds(&mut sim),
            [PlayerEventKind::Rejected(InteractionError::AgentBusy(id))]
        );
        assert!(sim.inputs().pending_choices.is_empty());
        send(&mut sim, Intent::AbortInteraction);
        send(
            &mut sim,
            Intent::CompleteInteraction {
                quality: 1.0,
                elapsed: 1,
            },
        );
        switch(&mut sim, true);
        sim.step();
        assert!(kinds(&mut sim).is_empty());
        assert!(sim.inputs().pending_choices.is_empty());
        assert_eq!(sim.autopilot_since(), before.or(Some(NOON)));
    }
}

/// Auch eine Wahl, die es gar nicht gibt, bekommt im Autopilot `AgentBusy`.
#[test]
fn unbekannte_wahl_im_autopilot() {
    let (mut sim, id, _) = engaged_at_noon();
    let unknown = Intent::ChooseInteraction {
        object: city_core::ObjectId(1),
        interaction: "bed.sleep".into(),
    };
    send(&mut sim, unknown);
    switch(&mut sim, true);
    sim.step();
    let busy = PlayerEventKind::Rejected(InteractionError::AgentBusy(id));
    assert_eq!(kinds(&mut sim), [busy]);
}

/// Die KI kündigt die Wohnung auch im Autopilot nicht: Sein Vertrag wird nie bewertet.
/// Die der Nachbarn schon.
#[test]
fn autopilot_kuendigt_nicht() {
    let (mut sim, _) = with_player(&registry(), &START);
    switch(&mut sim, true);
    sim.run_until(SimTime::at(3, 0, 0), true);
    let household = sim.player_household().unwrap();
    let own = sim.contracts().of_tenant(household).unwrap().id;
    let rated = &sim.satisfaction().0;
    assert!(!rated.is_empty() && !rated.contains_key(&own));
}

/// Umsehen im Beobachter, Tempo, Meldung und Postfach lassen ihn weitermachen; die
/// Meldung wird beantwortet.
#[test]
fn was_den_autopilot_nicht_stoert() {
    let (mut sim, _, _) = engaged_at_noon();
    let object = object_id("mini", "a_flat_2_radiator");
    for intent in [
        Intent::SetFocus {
            position: Vec3::ZERO,
        },
        Intent::SetTimeScale(TimeScale::X5),
        Intent::MarkMessagesRead { up_to: 1 },
        Intent::ReportDefect { object },
    ] {
        send(&mut sim, intent);
    }
    sim.step();
    assert_eq!(sim.autopilot_since(), Some(NOON));
    let refused = super::super::ReportError::NoDefect;
    assert_eq!(kinds(&mut sim), [PlayerEventKind::ReportRejected(refused)]);
}

/// Rechnet, bis der Spieler unterwegs ist.
fn until_travelling(sim: &mut SimWorld, player: Entity) -> CurrentTask {
    let limit = sim.now() + SimTime::TICKS_PER_DAY;
    loop {
        let task = sim.world().get::<CurrentTask>(player);
        if let Some(task) = task.filter(|t| t.is_travelling()) {
            return task.clone();
        }
        assert!(sim.now() < limit, "nie unterwegs");
        sim.step();
    }
}

/// `[Pose, an]` in jedem Tick einer Reise: Die Pose holt ihn nicht zurück, er kommt an.
#[test]
fn pose_haelt_die_reise_nicht_fest() {
    let (mut sim, id, player) = engaged_at_noon();
    let started = until_travelling(&mut sim, player).started_at;
    let from = place_of(sim.world(), player).unwrap();
    let limit = sim.now() + SimTime::TICKS_PER_HOUR;
    sim.drain_task_events();
    loop {
        // Eine Pose im Zimmer, auch wenn er längst weiter ist.
        stand_in(&mut sim, "a_flat_2_room");
        switch(&mut sim, true);
        sim.step();
        assert_eq!(sim.inputs().player_pose, None);
        assert_eq!(sim.autopilot_since(), Some(NOON));
        let task = sim.world().get::<CurrentTask>(player);
        if task.is_none_or(|t| !t.is_travelling()) {
            break;
        }
        assert!(sim.now() < limit, "hängt fest");
    }
    assert_ne!(place_of(sim.world(), player), Some(from));
    let events = sim.drain_task_events();
    let arrived = |e: &TaskEvent| e.agent == id && matches!(e.kind, TaskEventKind::Arrived { .. });
    assert!(
        events.iter().any(arrived),
        "Reise seit {started}: {events:?}"
    );
}

/// Was er von Hand begonnen hat, geht im Autopilot weiter; danach entscheidet er selbst.
/// Den Abschluss hört er nicht mehr, die Interaktion gehört jetzt dem Autopilot.
#[test]
fn einschalten_laesst_die_interaktion_laufen() {
    let (mut sim, _, player) = at_noon();
    send(&mut sim, choose("a_flat_2_fridge", "pantry.take"));
    sim.run_until(NOON + 200, true);
    send(&mut sim, choose("a_flat_2_stove", "stove.cook"));
    sim.run_until(NOON + 300, true);
    let ends_at = |sim: &SimWorld| {
        sim.world()
            .get::<ActiveInteraction>(player)
            .map(|a| a.ends_at)
    };
    let end = ends_at(&sim).unwrap();
    sim.drain_player_events();
    switch(&mut sim, true);
    sim.step();
    assert_eq!(sim.autopilot_since(), Some(NOON + 300));
    assert_eq!(ends_at(&sim), Some(end));
    assert!(kinds(&mut sim).is_empty());
    assert!(decisions(&sim, player).is_empty());
    sim.run_until(end + 2, true);
    assert!(kinds(&mut sim).is_empty());
    assert_eq!(decisions(&sim, player)[0].at, end + 1);
}

/// Getragene unbezahlte Ware geht beim Einschalten genau einmal zurück.
#[test]
fn einschalten_gibt_ware_zurueck() {
    let (mut sim, id, _) = at_noon();
    stand_in(&mut sim, "kiosk_shop");
    let mut got = Vec::new();
    for _ in 0..200 {
        send(&mut sim, choose("kiosk_display_1", "goods.take_snack"));
        sim.run_until(sim.now() + 100, true);
        got = kinds(&mut sim);
        if got.contains(&PlayerEventKind::Finished) {
            break;
        }
    }
    assert!(got.contains(&PlayerEventKind::Finished), "{got:?}");
    switch(&mut sim, true);
    sim.step();
    let reason = AbortReason::PlayerAborted;
    let back = PlayerEventKind::GoodsReturned {
        good: "snack".into(),
        qty: 1,
        reason,
    };
    assert_eq!(kinds(&mut sim), [back]);
    let items = sim.world().resource::<Items>();
    assert_eq!(items.carried_by(id).count(), 0);
    assert_eq!(items.conservation_gap("snack"), 0);
}

/// Ausschalten unterwegs: Er bleibt stehen, und der Task bricht ab. Eine Antwort bekommt
/// der Spieler darauf nicht, er hat ihn nicht gewählt.
#[test]
fn ausschalten_unterwegs_bricht_ab() {
    let (mut sim, id, player) = engaged_at_noon();
    until_travelling(&mut sim, player);
    let at = place_of(sim.world(), player);
    sim.drain_task_events();
    sim.drain_player_events();
    switch(&mut sim, false);
    sim.step();
    assert!(sim.world().get::<CurrentTask>(player).is_none());
    assert_eq!(place_of(sim.world(), player), at);
    let events = sim.drain_task_events();
    let mine: Vec<_> = events.into_iter().filter(|e| e.agent == id).collect();
    assert!(matches!(
        mine[..],
        [TaskEvent {
            kind: TaskEventKind::Aborted(AbortReason::PlayerAborted),
            ..
        }]
    ));
    assert!(kinds(&mut sim).is_empty());
    assert!(
        sim.world()
            .get::<crate::tasks::TaskPenalties>(player)
            .is_none()
    );
    assert_idle(&mut sim, player);
}

/// Alle 37 Minuten umgeschaltet: Geld und Ware bleiben erhalten, und mit
/// Ereignissprung kommt dasselbe heraus.
#[test]
fn oft_umschalten() {
    let run = |fast: bool, days: u64| {
        let (mut sim, _) = with_player(&registry(), &START);
        let mut at = SimTime::at(0, 3, 0);
        let mut on = false;
        while at < SimTime::at(days, 3, 0) {
            sim.run_until(at, fast);
            on = !on;
            switch(&mut sim, on);
            at = at + (37 * SimTime::TICKS_PER_MINUTE + 11);
        }
        sim.run_until(at, fast);
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
        assert_eq!(unpaid_without_task(sim.world()), 0);
        for good in registry().goods.keys() {
            let gap = sim.world().resource::<Items>().conservation_gap(good);
            assert_eq!(gap, 0, "{good}");
        }
        sim.state_hash()
    };
    assert_eq!(run(true, 1), run(false, 1));
    run(true, 3);
}

/// Der Ereignissprung rechnet den Tick, in dem umgeschaltet wird, auch wenn der Wunsch
/// vor dem Spieler da war, und das Planfenster um 04:00.
#[test]
fn ereignissprung_verpasst_nichts() {
    let reg = registry();
    let run = |fast: bool| {
        let mut sim = SimWorld::new(1, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        switch(&mut sim, true);
        // Der Wunsch wartet, bis es einen Spieler gibt.
        let moves_in = SimTime::at(0, 22, 3) + 7;
        sim.run_until(moves_in, fast);
        assert!(sim.inputs().autopilot && !sim.autopilot());
        sim.spawn_player(&reg, "mini", &START).unwrap();
        assert!(sim.autopilot());
        assert_eq!(sim.next_event_tick(moves_in), moves_in);
        sim.run_until(SimTime::at(1, 5, 0), fast);
        assert_eq!(sim.autopilot_since(), Some(moves_in));
        let (_, player) = living(sim.world()).unwrap();
        let plans = sim.world().get::<DayPlans>(player).unwrap();
        assert!(plans.for_day(2).is_some(), "Planfenster verpasst");
        sim.state_hash()
    };
    assert_eq!(run(true), run(false));

    // Nur der Autopilot hat einen Plan, kein Agent eine Rolle.
    let mut sim = SimWorld::new(1, &reg);
    let entity = sim.spawn_agent(AgentId(3));
    sim.world_mut().entity_mut(entity).insert(PlayerControlled);
    sim.world_mut().insert_resource(Player {
        id: AgentId(3),
        entity,
        boxes: Vec::new(),
    });
    assert_eq!(sim.world().resource::<DayPlanTracker>().role_agents, 0);
    switch(&mut sim, true);
    sim.step();
    sim.run_until(SimTime::at(0, 4, 1), true);
    let plans = sim.world().get::<DayPlans>(entity).unwrap();
    assert!(plans.for_day(1).is_some());
}

/// Der Stand steht im Hash, aber nur, wenn es ihn gibt.
#[test]
fn hash_nur_mit_autopilot() {
    let (mut sim, player) = with_player(&registry(), &START);
    let plain = sim.state_hash();
    let mut hashes = vec![plain];
    for ticks in [0, 1] {
        let since = SimTime(ticks);
        let mut entity = sim.world_mut().entity_mut(player);
        entity.insert(Autopilot { since });
        hashes.push(sim.state_hash());
    }
    sim.world_mut().entity_mut(player).remove::<Autopilot>();
    assert_eq!(sim.state_hash(), plain);
    hashes.sort_unstable();
    hashes.dedup();
    assert_eq!(hashes.len(), 3);
}

/// Nach einer Räumung bleibt der Wunsch stehen und bewirkt nichts.
#[test]
fn raeumung_im_autopilot() {
    let (mut sim, id, _) = engaged_at_noon();
    assert!(sim.despawn_agent(id));
    assert!(sim.inputs().autopilot);
    assert!(!sim.autopilot() && !switch_pending(sim.world()));
    assert_eq!(sim.autopilot_since(), None);
    sim.run_until(NOON + SimTime::TICKS_PER_HOUR, true);
    switch(&mut sim, false);
    sim.run_until(NOON + 2 * SimTime::TICKS_PER_HOUR, true);
    assert!(!sim.inputs().autopilot);
}

/// Nach dieser Rolle plant der Autopilot. Bekäme sie Schichten, Arbeitsort oder
/// Pflichten, ginge er ohne Stelle zur Arbeit.
#[test]
fn rolle_im_ausgelieferten_content() {
    let reg = registry();
    let role = reg.roles.get(AUTOPILOT_ROLE).expect("Rolle fehlt");
    assert!(role.shifts.is_empty());
    assert!(role.duty_tags.is_empty());
    assert_eq!(
        (&role.workplace_kind, &role.workplace_place),
        (&None, &None)
    );
}

/// Ort und Stand des Zufalls jedes Agenten.
fn everyone(sim: &SimWorld) -> BTreeMap<AgentId, (Option<PlaceId>, u128)> {
    let world = sim.world();
    let state = |(&id, &entity): (&AgentId, &Entity)| {
        let rng = &world.get::<AgentRng>(entity).unwrap().0;
        (id, (place_of(world, entity), rng.get_word_pos()))
    };
    world.resource::<AgentIndex>().0.iter().map(state).collect()
}

/// Macht aus dem Spieler einen Bewohner: `resident` einen echten Arbeitslosen, sonst
/// einen ohne Rolle, der nur mit [`Autopilot`] plant. Marker und Ressource sind weg.
fn become_resident(sim: &mut SimWorld, player: Entity, resident: bool) {
    let world = sim.world_mut();
    world.remove_resource::<Player>();
    let mut entity = world.entity_mut(player);
    entity.remove::<(PlayerControlled, PlayerActivity)>();
    if resident {
        entity.remove::<Autopilot>();
        entity.insert(Role {
            role_id: AUTOPILOT_ROLE.into(),
            workplace: None,
        });
        world.resource_mut::<DayPlanTracker>().role_agents += 1;
    }
}

/// Alle Konten und Außenwelt-Summen. Der Rückblick bleibt weg: Ihn schließt nur, wer der
/// Spieler ist.
fn accounts(world: &World) -> Ledger {
    let mut ledger = world.resource::<Ledger>().clone();
    assert!(ledger.recap.take().is_some());
    ledger
}

/// Der Autopilot entscheidet wie ein Bewohner mit gleichem Zustand und Zufall: dieselben
/// Entscheidungen, Task-Ereignisse, Orte und Züge, auch bei allen Nachbarn, dazu
/// dieselben Kontostände, Waren und Haushaltsaufgaben. Der Vergleich beginnt bei `start`
/// und endet bei `end`. Eine offene Stelle und Gelegenheitsjobs gibt es nicht: Arbeit
/// sucht nur der Spieler, das ist ein gewollter Unterschied (Notizen 0064, 0065). Ebenso geht nur
/// der Bewohner von selbst in die Kneipe (Notiz 0107), und nur der
/// Spieler wacht auf, wenn es ihm zu kalt wird; hier sind beide gleich.
fn zwilling(start: SimTime, end: SimTime, resident: bool) {
    let mut reg = registry();
    crate::test_support::without_openings(&mut reg);
    without_gigs(&mut reg);
    without_foraging(&mut reg);
    for task in reg.tasks.values_mut() {
        task.residents_only = false;
    }
    // Nur er wacht in der kalten Wohnung auf.
    for interaction in reg.interactions.values_mut() {
        interaction.autopilot_wakes_below.clear();
    }
    let mut twins = [false, true].map(|second| {
        let (mut sim, player) = with_player(&reg, &START);
        sim.set_decision_logging(true);
        sim.run_until(start, true);
        sim.drain_task_events();
        sim.world_mut().resource_mut::<SimInputs>().autopilot = true;
        engage(sim.world_mut());
        if second {
            become_resident(&mut sim, player, resident);
        }
        (sim, player)
    });
    let id = twins[0].0.player().unwrap();
    let household = twins[0].0.player_household().unwrap();
    let (mut chosen, mut shopped) = (0, 0);
    let mut last = None;
    while twins[0].0.now() < end {
        let [a, b] = twins.each_mut().map(|(sim, player)| {
            sim.run_until(sim.now() + 5 * SimTime::TICKS_PER_MINUTE, true);
            assert_chore_has_task(sim);
            (
                decisions(sim, *player),
                sim.drain_task_events(),
                everyone(sim),
            )
        });
        let now = twins[0].0.now();
        assert_eq!(a.0, b.0, "Entscheidungen bis {now}");
        assert_eq!(a.1, b.1, "Task-Ereignisse bis {now}");
        assert_eq!(a.2, b.2, "Orte und Zufall bis {now}");
        let [one, two] = twins.each_ref().map(|(sim, _)| sim.world());
        assert_eq!(
            one.resource::<HouseholdChores>(),
            two.resource::<HouseholdChores>(),
            "Haushaltsaufgaben bis {now}"
        );
        assert_eq!(
            one.resource::<Items>(),
            two.resource::<Items>(),
            "Waren bis {now}"
        );
        assert_eq!(accounts(one), accounts(two), "Konten bis {now}");
        let new = a.0.iter().filter(|d| Some(d.at) > last);
        chosen += new.filter(|d| d.chosen.is_some()).count();
        last = a.0.last().map(|d| d.at).or(last);
        let paid = |e: &&TaskEvent| {
            e.agent == id && e.task_id == GROCERIES && e.kind == TaskEventKind::Finished
        };
        shopped += a.1.iter().filter(paid).count();
    }
    assert!(twins[0].0.autopilot_since().is_some());
    let days = (end - start) / SimTime::TICKS_PER_DAY;
    assert!(chosen as u64 >= 10 * days, "nur {chosen} Tasks");
    assert!(shopped > 0, "nie eingekauft");
    let chores = twins[0].0.world().resource::<HouseholdChores>();
    assert_eq!(chores.days[&household].day, end.day());
    assert!(chores.counters.duplicate.is_empty());
}

const GROCERIES: &str = "household.groceries";

/// Er gleicht einem echten Arbeitslosen, auch wenn er nach der Verteilung um 04:00
/// einschaltet. Der Zahltag (Tag 7, 08:00) liegt darin: Sozialleistung bekommt der
/// Haushalt, auch ohne [`Role`].
#[test]
fn entscheidet_wie_ein_arbeitsloser() {
    let end = SimTime::at(7, 20, 0);
    zwilling(SimTime::at(0, 0, 0), end, true);
    zwilling(SimTime::at(3, 13, 7), end, true);
}

/// Für einen Bewohner ohne Rolle, der nur [`Autopilot`] trägt, gilt dasselbe: Am Marker und
/// an der Ressource [`Player`] hängt nichts, was er entscheidet.
#[test]
fn der_marker_aendert_keine_entscheidung() {
    zwilling(SimTime::at(0, 13, 7), SimTime::at(7, 20, 0), false);
}

/// Wer eine Haushaltsaufgabe in Arbeit hat, führt gerade ihren Task aus.
fn assert_chore_has_task(sim: &SimWorld) {
    let world = sim.world();
    for (household, day) in &world.resource::<HouseholdChores>().days {
        let Some(chore) = day.active() else { continue };
        let ChoreStatus::InProgress { agent, .. } = chore.status else {
            continue;
        };
        let entity = world.resource::<AgentIndex>().0[&agent];
        let task = world.get::<CurrentTask>(entity);
        let kind = task.and_then(|t| household::task_kind(world, &t.task_id));
        assert_eq!(kind, Some(chore.kind), "{household:?} um {}", sim.now());
    }
}

fn chores(sim: &SimWorld) -> &HouseholdChores {
    sim.world().resource::<HouseholdChores>()
}

/// Eingeschaltet am Mittag mit leerem Kühlschrank: Der nächste Takt legt die Aufgabe an,
/// nicht erst der nächste Morgen. Ausgeschaltet verfällt sie, und von Hand kommt auch um
/// 04:00 keine. Wieder eingeschaltet ist die Art nicht mehr gesperrt.
#[test]
fn haushaltsaufgabe_kommt_und_geht() {
    let empty = PlayerStartDef {
        pantry: Some(0),
        ..PlayerStartDef::default()
    };
    let (mut sim, _) = with_player(&registry(), &empty);
    let household = sim.player_household().unwrap();
    sim.run_until(NOON, true);
    assert!(!chores(&sim).days.contains_key(&household));
    switch(&mut sim, true);
    sim.step();
    let active = |sim: &SimWorld| chores(sim).active(household).map(|c| c.status);
    assert!(matches!(active(&sim), Some(ChoreStatus::Open { .. })));

    switch(&mut sim, false);
    sim.step();
    let day = &chores(&sim).days[&household];
    let expired = ChoreStatus::Expired {
        at: NOON + 1,
        reason: ExpireReason::NoOneAvailable,
    };
    assert_eq!(day.current.as_ref().map(|c| c.status), Some(expired));
    assert_eq!(day.tried.len(), 1);
    sim.run_until(SimTime::at(2, 11, 50), true);
    assert_eq!(chores(&sim).days[&household].day, 1, "von Hand verteilt");

    // Am selben Tag bleibt der Zähler, an einem neuen beginnt er neu.
    switch(&mut sim, true);
    sim.step();
    let day = &chores(&sim).days[&household];
    assert_eq!((day.day, day.tried.len(), day.done), (2, 0, 0));
    let world = sim.world_mut();
    let mut all = world.resource_mut::<HouseholdChores>();
    let day = all.days.get_mut(&household).unwrap();
    day.done = 2;
    day.excluded.insert(AgentId(1));
    let now = SimTime::at(2, 12, 0);
    household::suspend(world, household, false, now);
    household::resume(world, household, now);
    let day = &chores(&sim).days[&household];
    assert_eq!((day.tried.len(), day.excluded.len(), day.done), (0, 0, 2));

    // Vor 04:00 wartet er auf die Verteilung.
    let (mut sim, _) = with_player(&registry(), &empty);
    switch(&mut sim, true);
    sim.run_until(SimTime::at(0, 3, 59), true);
    assert!(!chores(&sim).days.contains_key(&household));
    sim.run_until(SimTime::at(0, 4, 1), true);
    assert!(chores(&sim).active(household).is_some());
}

mod switching;

/// Notiz 0107: In der kalten Wohnung steht er im Autopilot auf, wenn die Behaglichkeit im Schlaf
/// unter 10 fiele. Ist sie es schon beim Hinlegen, schläft er durch, und von Hand weckt ihn nichts.
#[test]
fn kaelte_weckt_nur_den_autopiloten() {
    let sleep = |autopilot: bool, comfort: f32| {
        let (mut sim, player) = with_player(&registry(), &START);
        sim.run_until(NOON, true);
        sim.world_mut().resource_mut::<SimInputs>().autopilot = autopilot;
        if autopilot {
            engage(sim.world_mut());
        }
        let id = sim.player().unwrap();
        for (need, value) in [("comfort", comfort), ("energy", 30.0)] {
            assert!(sim.set_need_for_test(id, need, value));
        }
        for need in ["hunger", "thirst", "bladder", "hygiene"] {
            assert!(sim.set_need_for_test(id, need, 100.0));
        }
        let cold = PlaceClimate {
            indoor: true,
            heat_loss_per_hour: 0.0,
            temp: 8.0,
        };
        let room = sim
            .world()
            .resource::<PlaceIndex>()
            .place_id("a_flat_2_room")
            .unwrap();
        let mut climate = sim.world_mut().resource_mut::<RoomClimate>();
        climate.set_temperature(room, cold);
        refresh_agent(sim.world_mut(), player);
        let bed = sim.world().resource::<ObjectIndex>().0[&object_id("mini", "a_flat_2_bed")];
        let mut context = InteractionContext::npc(true, false);
        if !autopilot {
            context.mode = city_content::ExecutionMode::PlayerAuto;
        }
        let world = sim.world_mut();
        let ends = start_interaction_in_world(world, player, bed, "bed.sleep", None, context, None);
        ends.unwrap() - NOON
    };
    let hour = SimTime::TICKS_PER_HOUR;
    let long = 7 * hour;
    let woken = sleep(true, 20.0);
    assert!((hour..long).contains(&woken), "{woken}");
    assert!(sleep(true, 8.0) >= long);
    assert!(sleep(false, 20.0) >= long);
}
