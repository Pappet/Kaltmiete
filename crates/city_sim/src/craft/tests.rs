use super::*;
use crate::economy::{Bookings, Ledger};
use crate::goods::{CreateReason, Items};
use crate::maintenance::{DefectReport, MaintenanceEvent, RequeueCause};
use crate::test_support::{DISTRICT, place};
use crate::world::{Clock, SimWorld};
use city_core::Weekday;
use std::path::Path;

/// Wasserhahn im Bad und Heizkörper im Wohnzimmer der Wohnung `apt_1`
/// (Haus A, Eigentümer `landlord_a`).
pub(crate) const FAUCET: ObjectId = ObjectId(50);
pub(crate) const RADIATOR: ObjectId = ObjectId(51);
/// Werkbank in der Werkstatt (Bereitschaft, Vorbereiten, Abschluss).
pub(crate) const BENCH: ObjectId = ObjectId(52);

fn content() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

/// Testviertel mit den Bewohnern `members` in `apt_1` und der Werkstatt
/// `craft_shop` in der Außenwelt (Tram 15 min ab der Straße).
pub(crate) fn craft_registry(members: &[&str]) -> Registry {
    registry_from(&craft_district(members))
}

fn registry_from(district: &str) -> Registry {
    let mut reg = content();
    reg.load_district_str(district).unwrap();
    reg.balance.businesses.walk_in.clear();
    reg
}

/// RON des Testviertels zu [`craft_registry`].
fn craft_district(members: &[&str]) -> String {
    let members = members
        .iter()
        .map(|r| format!("\"{r}\""))
        .collect::<Vec<_>>()
        .join(", ");
    DISTRICT
        .replacen(
            "name: \"Wohnung 1\",",
            &format!(
                "name: \"Wohnung 1\",\n                    occupancy: Some(Household(members: [{members}])),"
            ),
            1,
        )
        .replacen(
            "    portals: [",
            "    outside_world: [\n        AbstractPlaceDef(id: \"craft_shop\", name: \"Werkstatt\", kind: \"craft_shop\"),\n    ],\n    portals: [\n        PortalDef(a: \"street_main\", b: \"craft_shop\", kind: Tram(minutes: 15), position: None),",
            1,
        )
}

/// Testwelt (Entwurf 13.3 `craft_fixture`): ein Handwerker wohnt selbst in
/// `apt_1`, Hahn und Heizkörper stehen dort, die Werkbank in der Werkstatt.
/// Uhr ab Montag 00:00.
pub(crate) fn craft_fixture(seed: u64) -> SimWorld {
    craft_world(&craft_registry(&["craftsman"]), seed)
}

pub(crate) fn craft_world(reg: &Registry, seed: u64) -> SimWorld {
    let mut sim = SimWorld::new(seed, reg);
    let bath = place(&sim, "apt_1_bath");
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(FAUCET, "faucet", bath).unwrap();
    sim.spawn_object(RADIATOR, "radiator", living).unwrap();
    let shop = place(&sim, "craft_shop");
    sim.spawn_object(BENCH, "craft_bench", shop).unwrap();
    sim.populate_district(reg, "ai_test").unwrap();
    sim
}

fn owner() -> AccountId {
    AccountId::owner("ai_test", "landlord_a")
}

fn craftsman(sim: &SimWorld) -> AgentId {
    sim.world().resource::<CraftCatalog>().staff_of("ai_test")[0]
}

fn set_now(sim: &mut SimWorld, now: SimTime) {
    sim.world_mut().resource_mut::<Clock>().now = now;
}

fn order(sim: &mut SimWorld, object: ObjectId) -> Result<JobId, OrderError> {
    let now = sim.now();
    place_order(
        sim.world_mut(),
        OrderRequest {
            object,
            payer: owner(),
            origin: JobOrigin::OwnerPolicy,
            defect: None,
        },
        now,
    )
}

fn balance(sim: &SimWorld, account: &AccountId) -> Money {
    sim.world().resource::<Ledger>().balance(account).unwrap()
}

fn events(sim: &mut SimWorld) -> Vec<MaintenanceEventKind> {
    sim.drain_maintenance_events()
        .into_iter()
        .map(|e: MaintenanceEvent| e.kind)
        .collect()
}

/// Entwurf 6.1, O8: Mo–Fr 07:30–16:00, Sa 07:30–12:30, ohne Streuung.
#[test]
fn shift_calendar_from_role_and_advance() {
    let reg = content();
    let cal = ShiftCalendar::from_role(&reg.roles["craftsman"]);
    assert_eq!(cal.0[Weekday::Monday as usize], [(450, 960)]);
    assert_eq!(cal.0[Weekday::Saturday as usize], [(450, 750)]);
    assert!(cal.0[Weekday::Sunday as usize].is_empty());
    let h = SimTime::TICKS_PER_HOUR;
    // Ohne Arbeit: erster Arbeitstick ab `from`.
    assert_eq!(
        cal.advance(SimTime::at(0, 6, 0), 0),
        Some(SimTime::at(0, 7, 30))
    );
    assert_eq!(
        cal.advance(SimTime::at(0, 9, 0), 0),
        Some(SimTime::at(0, 9, 0))
    );
    // Eine volle Schicht (8,5 h) ab Montag 07:30: Dienstag 07:30.
    assert_eq!(
        cal.advance(SimTime::at(0, 7, 30), 17 * h / 2),
        Some(SimTime::at(1, 7, 30))
    );
    assert_eq!(
        cal.advance(SimTime::at(0, 15, 0), h),
        Some(SimTime::at(1, 7, 30))
    );
    assert_eq!(
        cal.advance(SimTime::at(0, 15, 0), h / 2),
        Some(SimTime::at(0, 15, 30))
    );
    // Freitag 15:00 plus 2 h: Samstag 08:30; Samstag nach 12:30: Montag.
    assert_eq!(
        cal.advance(SimTime::at(4, 15, 0), 2 * h),
        Some(SimTime::at(5, 8, 30))
    );
    assert_eq!(
        cal.advance(SimTime::at(5, 13, 0), 0),
        Some(SimTime::at(7, 7, 30))
    );
    assert_eq!(ShiftCalendar::default().advance(SimTime::ZERO, 0), None);
}

/// Entwurf 6.2, O4: Festpreis aus Anfahrt, Arbeitszeit · Stundensatz und
/// Ersatzteil.
#[test]
fn catalog_prices_from_balance() {
    let catalog = CraftCatalog::from_registry(&content());
    assert_eq!(
        catalog.prices["radiator"],
        JobPrice {
            call_out: Money::from_euros(35),
            labor: Money::from_euros(36),
            material: Money::from_euros(8),
        }
    );
    assert_eq!(catalog.prices["faucet"].labor, Money::from_euros(24));
    assert_eq!(catalog.prices["faucet"].total(), Money::from_euros(67));
    assert_eq!(catalog.labor_ticks["stove"], 60 * SimTime::TICKS_PER_MINUTE);
    assert_eq!(catalog.overhead_ticks, SimTime::TICKS_PER_HOUR);
    assert_eq!(catalog.max_attempts, 3);
    assert_eq!(catalog.role, "craftsman");
}

/// Entwurf 6.1: Der Betrieb eines Viertels sind seine Handwerker; ohne sie
/// gibt es keinen (mini in 2.8a).
#[test]
fn staff_and_shop_from_population() {
    let sim = craft_fixture(1);
    let catalog = sim.world().resource::<CraftCatalog>();
    assert_eq!(catalog.staff_of("ai_test").len(), 1);
    assert_eq!(catalog.shop["ai_test"], place(&sim, "craft_shop"));
    let reg = content();
    let mut mini = SimWorld::new(1, &reg);
    mini.populate_district(&reg, "mini").unwrap();
    assert!(mini.world().resource::<CraftCatalog>().staff.is_empty());
}

/// 13.1 Nr. 4 (Teil Wartezeit): Zwei Aufträge nacheinander, die gemeldete
/// Wartezeit des zweiten ist länger; sie liegt auf dem Raster und in der
/// Schicht.
#[test]
fn second_order_waits_longer() {
    let mut sim = craft_fixture(1);
    set_now(&mut sim, SimTime::at(0, 9, 2));
    assert!(sim.fail_object_for_test(FAUCET));
    assert!(sim.fail_object_for_test(RADIATOR));
    let first = order(&mut sim, FAUCET).unwrap();
    let second = order(&mut sim, RADIATOR).unwrap();
    let jobs = sim.craft_jobs();
    let wait = |id: JobId| {
        let j = &jobs.active[&id];
        j.quoted_start.ticks() - j.ordered_at.ticks()
    };
    assert!(wait(second) > wait(first), "{jobs:?}");
    // Erster: 09:02 + 30 min Vorlauf (die Wartezeit liegt schon auf dem
    // Raster).
    assert_eq!(jobs.active[&first].quoted_start, SimTime::at(0, 9, 32));
    // Zweiter: dazu Hahn (30 min) und Aufschlag (60 min).
    assert_eq!(jobs.active[&second].quoted_start, SimTime::at(0, 11, 2));
    assert!(wait(first).is_multiple_of(SimTime::NEEDS_PERIOD));
    assert_eq!(jobs.counters.ordered, 2);
    assert_eq!(jobs.counters.quoted_wait_ticks, wait(first) + wait(second));
    assert_eq!(jobs.active[&first].defect, Some(DefectId(0)));
    assert_eq!(sim.defects().open_at(FAUCET).unwrap().job, Some(first));
    assert_eq!(jobs.committed(&owner()), Money::from_euros(67 + 79));
    let ordered: Vec<_> = events(&mut sim)
        .into_iter()
        .filter(|k| matches!(k, MaintenanceEventKind::Ordered { .. }))
        .collect();
    assert_eq!(ordered.len(), 2);
}

/// Entwurf 6.3: Vergabe nur für kaputte Objekte ohne Auftrag, mit Betrieb
/// und Deckung (reserviert über die aktiven Aufträge).
#[test]
fn place_order_checks() {
    let mut sim = craft_fixture(1);
    set_now(&mut sim, SimTime::at(0, 10, 0));
    assert_eq!(
        order(&mut sim, ObjectId(999)),
        Err(OrderError::UnknownObject)
    );
    assert_eq!(order(&mut sim, FAUCET), Err(OrderError::NotBroken));
    sim.fail_object_for_test(FAUCET);
    sim.fail_object_for_test(RADIATOR);
    // Deckung: Kontostand minus reservierte Aufträge.
    let total = balance(&sim, &owner());
    let keep = Money::from_euros(67 + 78);
    crate::test_support::debit(&mut sim, &owner(), total - keep);
    order(&mut sim, FAUCET).unwrap();
    assert_eq!(order(&mut sim, FAUCET), Err(OrderError::AlreadyOrdered));
    assert_eq!(
        order(&mut sim, RADIATOR),
        Err(OrderError::InsufficientFunds)
    );
    // Ohne Handwerker im Viertel kein Betrieb.
    let reg = craft_registry(&["retiree"]);
    let mut empty = craft_world(&reg, 1);
    empty.fail_object_for_test(FAUCET);
    assert_eq!(order(&mut empty, FAUCET), Err(OrderError::NoCraftBusiness));
}

/// Meldung von Hand: gemeldet jetzt, Frist `deadline`.
fn report(sim: &mut SimWorld, object: ObjectId, deadline: SimTime) {
    let now = sim.now();
    let reporter = crate::test_support::household_members(sim).1[0];
    let mut defects = sim.world_mut().resource_mut::<Defects>();
    let id = defects.by_object[&object];
    defects.open.get_mut(&id).unwrap().report = Some(DefectReport {
        reported_at: now,
        reporter,
        household: None,
        deadline: Some(deadline),
    });
}

/// 13.2 (5.2): Nach Fristablauf vergibt die Eigentümer-Regel auf dem Raster
/// genau einen Auftrag; vorher nicht.
#[test]
fn owner_rule_orders_at_deadline() {
    let mut sim = craft_fixture(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    sim.fail_object_for_test(FAUCET);
    report(&mut sim, FAUCET, SimTime::at(0, 10, 0));
    sim.run_until(SimTime::at(0, 9, 59), true);
    assert!(sim.craft_jobs().active.is_empty());
    sim.run_until(SimTime::at(0, 10, 0) + 1, true);
    let jobs = sim.craft_jobs();
    let job = jobs.active.values().next().expect("vergeben");
    assert_eq!(job.ordered_at, SimTime::at(0, 10, 0));
    assert_eq!(job.origin, JobOrigin::OwnerPolicy);
    assert_eq!(job.payer, owner());
    assert_eq!(job.object, FAUCET);
    assert_eq!(job.district, "ai_test");
    assert_eq!(sim.defects().open_at(FAUCET).unwrap().job, Some(job.id));
    sim.run_until(SimTime::at(0, 11, 0), true);
    assert_eq!(sim.craft_jobs().counters.ordered, 1);
}

/// 13.2 (5.2): Ohne Geld bzw. ohne Betrieb versucht es der Eigentümer um
/// 04:00 am Folgetag wieder; nur der Geldmangel zählt.
#[test]
fn owner_rule_defers_to_next_day() {
    for (members, broke) in [(["craftsman"], true), (["retiree"], false)] {
        let mut sim = craft_world(&craft_registry(&members), 1);
        sim.run_until(SimTime::at(0, 8, 0), true);
        if broke {
            let all = balance(&sim, &owner());
            crate::test_support::debit(&mut sim, &owner(), all);
        }
        sim.fail_object_for_test(FAUCET);
        report(&mut sim, FAUCET, SimTime::at(0, 9, 0));
        sim.run_until(SimTime::at(0, 9, 0) + 1, true);
        let retry = SimTime::at(1, 4, 0);
        let defects = sim.defects();
        assert_eq!(defects.open_at(FAUCET).unwrap().retry_at, Some(retry));
        assert_eq!(defects.counters.deferred_for_funds, u64::from(broke));
        assert!(sim.craft_jobs().active.is_empty());
        let deferred: Vec<_> = events(&mut sim)
            .into_iter()
            .filter(|k| matches!(k, MaintenanceEventKind::Deferred { .. }))
            .collect();
        assert_eq!(
            deferred,
            [MaintenanceEventKind::Deferred {
                defect: DefectId(0),
                retry_at: retry
            }]
        );
        // Bis zum Neuversuch kein weiterer Versuch, dann wieder.
        sim.run_until(SimTime::at(1, 3, 59), true);
        assert!(events(&mut sim).is_empty());
        sim.run_until(retry + 1, true);
        assert_eq!(
            sim.defects().open_at(FAUCET).unwrap().retry_at,
            Some(SimTime::at(2, 4, 0))
        );
    }
}

/// Auftrag `id` auf `Underway` beim Agenten (Zuteilung und Start kommen mit
/// der Zuteilung; hier von Hand).
fn set_underway(sim: &mut SimWorld, id: JobId, agent: AgentId) {
    let now = sim.now();
    let mut jobs = sim.world_mut().resource_mut::<CraftJobs>();
    jobs.active.get_mut(&id).unwrap().status = JobStatus::Underway { agent, since: now };
    jobs.by_agent.insert(agent, id);
}

/// 13.1 Nr. 7, 13.2 (6.6, O20): Regulärer Abschluss: Buchung vom
/// Eigentümer an `handwerk` nach den Effekten, Auftrag weg, Defekt zu mit
/// Verweis auf den Auftrag.
#[test]
fn repair_books_fixed_price_and_closes_defect() {
    let mut sim = craft_fixture(1);
    set_now(&mut sim, SimTime::at(0, 10, 0));
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let agent = craftsman(&sim);
    set_underway(&mut sim, id, agent);
    let before = balance(&sim, &owner());
    set_now(&mut sim, SimTime::at(0, 11, 0));
    let entity = sim.world().resource::<ObjectIndex>().0[&FAUCET];
    sim.world_mut()
        .get_mut::<ObjectState>(entity)
        .unwrap()
        .set_flag(crate::household::BROKEN_FLAG, false);
    on_repaired(sim.world_mut(), Some(agent), FAUCET, SimTime::at(0, 11, 0));
    let total = Money::from_euros(67);
    assert_eq!(balance(&sim, &owner()), before - total);
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty() && jobs.by_agent.is_empty() && jobs.by_object.is_empty());
    assert_eq!(jobs.counters.done, 1);
    assert_eq!(jobs.counters.cost_by_payer[&owner()], total);
    assert_eq!(jobs.counters.unpaid, 0);
    let booking = sim
        .world()
        .resource::<Bookings>()
        .iter()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        booking.purpose,
        BookingPurpose::Repair {
            job: id,
            object: FAUCET
        }
    );
    assert_eq!(booking.to, Party::OutsideWorld(FlowCategory::CraftServices));
    assert_eq!(booking.amount, total);
    let defects = sim.defects();
    assert!(defects.open.is_empty());
    let closed = defects.closed.values().next().unwrap();
    assert_eq!(closed.job, Some(id));
    assert_eq!(closed.fixed_at, Some(SimTime::at(0, 11, 0)));
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Repaired {
        job: Some(id),
        object: FAUCET,
        agent,
        condition: 100,
    }));
}

/// 13.2 (6.6, Kritik 1 I3): Wird das Objekt anders heil, endet ein
/// wartender Auftrag ohne Kosten; der Defekt schließt.
#[test]
fn otherwise_fixed_cancels_job_without_cost() {
    let mut sim = craft_fixture(1);
    set_now(&mut sim, SimTime::at(0, 10, 0));
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let before = balance(&sim, &owner());
    sim.set_object_flag(FAUCET, "broken", false);
    assert_eq!(balance(&sim, &owner()), before);
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty() && jobs.by_object.is_empty());
    assert_eq!(jobs.counters.stale_cancelled, 1);
    assert_eq!(jobs.counters.done, 0);
    assert!(sim.defects().open.is_empty());
    let kinds = events(&mut sim);
    assert!(kinds.contains(&MaintenanceEventKind::Cancelled {
        job: id,
        call_out: false,
        stale: true,
    }));
    assert!(
        !kinds
            .iter()
            .any(|k| matches!(k, MaintenanceEventKind::Repaired { .. }))
    );
    // Ein anderer Agent als der zugeteilte repariert: ebenfalls ohne Kosten.
    sim.fail_object_for_test(RADIATOR);
    let id = order(&mut sim, RADIATOR).unwrap();
    set_underway(&mut sim, id, AgentId(999));
    let me = craftsman(&sim);
    on_repaired(sim.world_mut(), Some(me), RADIATOR, SimTime::at(0, 10, 0));
    assert_eq!(sim.craft_jobs().counters.stale_cancelled, 2);
    assert_eq!(balance(&sim, &owner()), before);
}

/// 13.2 (O20): Scheitert die Buchung einer Haushaltskasse, gilt die
/// Reparatur trotzdem und `unpaid` zählt.
#[test]
fn unpaid_household_repair_still_counts() {
    let mut sim = craft_fixture(1);
    set_now(&mut sim, SimTime::at(0, 10, 0));
    sim.fail_object_for_test(FAUCET);
    let agent = craftsman(&sim);
    let (hh, _) = crate::test_support::household_members(&sim);
    let payer = AccountId::Household(hh);
    let id = place_order(
        sim.world_mut(),
        OrderRequest {
            object: FAUCET,
            payer: payer.clone(),
            origin: JobOrigin::Task(agent),
            defect: None,
        },
        SimTime::at(0, 10, 0),
    )
    .unwrap();
    crate::test_support::drain_household(&mut sim, &payer);
    set_underway(&mut sim, id, agent);
    on_repaired(sim.world_mut(), Some(agent), FAUCET, SimTime::at(0, 11, 0));
    let jobs = sim.craft_jobs();
    assert_eq!(jobs.counters.unpaid, 1);
    assert_eq!(jobs.counters.done, 1);
    assert!(!jobs.counters.cost_by_payer.contains_key(&payer));
    assert!(sim.defects().open.is_empty());
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Unpaid {
        job: id,
        call_out: false,
    }));
}

/// 13.1 Nr. 8a (`…_with_job_status`): Aufträge und ihr Status stehen im
/// Hash; die Indizes sind Funktionen des gehashten Zustands.
#[test]
fn hash_changes_with_job_status_and_indexes_rebuild() {
    let mut sim = craft_fixture(1);
    set_now(&mut sim, SimTime::at(0, 10, 0));
    sim.fail_object_for_test(FAUCET);
    let before = sim.state_hash();
    let id = order(&mut sim, FAUCET).unwrap();
    let queued = sim.state_hash();
    assert_ne!(before, queued);
    let agent = craftsman(&sim);
    set_underway(&mut sim, id, agent);
    assert_ne!(sim.state_hash(), queued);
    let jobs = sim.craft_jobs();
    assert_eq!(
        jobs.rebuilt_indexes(),
        (jobs.by_agent.clone(), jobs.by_object.clone())
    );
}

/// Entwurf 3.6: Nur die Reparaturen ziehen eine Qualität.
#[test]
fn only_repairs_draw_quality() {
    let reg = content();
    let drawn: Vec<&str> = reg
        .interactions
        .values()
        .filter(|i| quality_drawn(i))
        .map(|i| i.id.as_str())
        .collect();
    assert_eq!(
        drawn,
        [
            "repair.bed",
            "repair.faucet",
            "repair.radiator",
            "repair.stove"
        ]
    );
}

// ---------------------------------------------------------------------------
// Zuteilung, Handwerker-Task, Ausrüstung (Commit 5a3)
// ---------------------------------------------------------------------------

fn entity_of(sim: &SimWorld, agent: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&agent]
}

/// Getragene Ausrüstung des Agenten: Ware → Stück.
fn held(sim: &SimWorld, agent: AgentId) -> BTreeMap<String, u32> {
    let mut out = BTreeMap::new();
    for h in crate::goods::held_in_world(sim.world(), agent, &[]) {
        *out.entry(h.good).or_default() += h.qty;
    }
    out
}

/// 13.2 `underway_always_has_craft_job` (6.4): `Underway` ⇒ laufender
/// `craft.job` beim Handwerker.
fn assert_underway_has_task(sim: &SimWorld) {
    for job in sim.craft_jobs().active.values() {
        if let JobStatus::Underway { agent, .. } = job.status {
            let task = sim.world().get::<CurrentTask>(entity_of(sim, agent));
            assert_eq!(
                task.map(|t| t.task_id.as_str()),
                Some(CRAFT_JOB_TASK),
                "{job:?}"
            );
        }
    }
}

/// Läuft minutenweise bis `end` oder bis `done` gilt; prüft dabei die
/// Invariante.
fn run_checked(sim: &mut SimWorld, end: SimTime, done: impl Fn(&SimWorld) -> bool) {
    while sim.now() < end && !done(sim) {
        let next = sim.now() + SimTime::TICKS_PER_MINUTE;
        sim.run_until(next, true);
        assert_underway_has_task(sim);
    }
}

fn status(sim: &SimWorld, id: JobId) -> Option<JobStatus> {
    sim.craft_jobs().active.get(&id).map(|j| j.status)
}

/// 13.1 Nr. 7, 13.2 (6.3–6.6): Ein Auftrag am Morgen wird zugeteilt, der
/// Handwerker fährt hin, repariert mit gezogener Qualität und bucht den
/// Festpreis; Ersatzteil verbraucht, Werkzeug bleibt.
#[test]
fn owner_order_is_repaired_by_craftsman() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    assert_eq!(
        held(&sim, agent),
        BTreeMap::from([("spare_parts".into(), 1), ("tools".into(), 1)])
    );
    sim.run_until(SimTime::at(0, 8, 2), true);
    sim.fail_object_for_test(FAUCET);
    let before = balance(&sim, &owner());
    let id = order(&mut sim, FAUCET).unwrap();
    run_checked(&mut sim, SimTime::at(0, 14, 0), |s| {
        s.craft_jobs().active.is_empty()
    });
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty(), "{jobs:?}");
    assert_eq!(jobs.counters.done, 1);
    assert_eq!(jobs.counters.requeued + jobs.counters.assign_expired, 0);
    assert_eq!(balance(&sim, &owner()), before - Money::from_euros(67));
    assert!(sim.defects().open.is_empty());
    let kinds = events(&mut sim);
    let pos = |pred: &dyn Fn(&MaintenanceEventKind) -> bool| kinds.iter().position(pred);
    let assigned = pos(&|k| *k == MaintenanceEventKind::Assigned { job: id, agent }).unwrap();
    let underway = pos(&|k| *k == MaintenanceEventKind::Underway { job: id, agent }).unwrap();
    let repaired =
        pos(&|k| matches!(k, MaintenanceEventKind::Repaired { job: Some(j), .. } if *j == id))
            .unwrap();
    assert!(assigned < underway && underway < repaired, "{kinds:?}");
    let MaintenanceEventKind::Repaired { condition, .. } = kinds[repaired] else {
        unreachable!()
    };
    assert!((55..=95).contains(&condition), "{condition}");
    assert_eq!(held(&sim, agent), BTreeMap::from([("tools".into(), 1)]));
    let created = &sim.world().resource::<Items>().counters().created;
    assert_eq!(
        created[&("spare_parts".to_owned(), CreateReason::Equipment)],
        1
    );
}

/// 13.2 (6.3, 6.7): Zuteilung nur in der Schicht und nur, wenn der Auftrag
/// in den Rest passt; ein Auftrag am späten Nachmittag wartet bis morgen.
#[test]
fn assign_only_in_shift_with_time_left() {
    let mut sim = craft_fixture(1);
    sim.run_until(SimTime::at(0, 15, 0), true);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    sim.run_until(SimTime::at(1, 7, 0), true);
    assert_eq!(status(&sim, id), Some(JobStatus::Queued));
    run_checked(&mut sim, SimTime::at(1, 9, 0), |s| {
        status(s, id) != Some(JobStatus::Queued)
    });
    let at = match status(&sim, id) {
        Some(JobStatus::Assigned { at, .. } | JobStatus::Underway { since: at, .. }) => at,
        other => panic!("{other:?}"),
    };
    assert!(at >= SimTime::at(1, 7, 20), "{at:?}");
}

/// 13.2 (7.3, Kritik 1 I2): Ein bestrafender Abbruch von `craft.job` bringt
/// den Auftrag mit einem Versuch zurück in die Schlange; der Malus hält ihn
/// dort zwei Stunden.
#[test]
fn aborted_craft_job_requeues_and_penalty_holds_it() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 8, 2), true);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    run_checked(&mut sim, SimTime::at(0, 12, 0), |s| {
        matches!(status(s, id), Some(JobStatus::Underway { .. }))
    });
    let entity = entity_of(&sim, agent);
    let task = sim.world().get::<CurrentTask>(entity).cloned().unwrap();
    let aborted_at = sim.now();
    crate::execution::abort_task(
        sim.world_mut(),
        agent,
        entity,
        &task,
        AbortReason::SlotTaken,
    );
    let jobs = sim.craft_jobs();
    assert_eq!(status(&sim, id), Some(JobStatus::Queued));
    assert_eq!(jobs.active[&id].attempts, 1);
    assert_eq!(jobs.counters.requeued, 1);
    assert!(jobs.by_agent.is_empty());
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Requeued {
        job: id,
        cause: RequeueCause::TaskAborted,
    }));
    sim.run_until(aborted_at + (2 * SimTime::TICKS_PER_HOUR - 1), true);
    assert_eq!(status(&sim, id), Some(JobStatus::Queued));
    run_checked(&mut sim, SimTime::at(0, 15, 0), |s| {
        status(s, id) != Some(JobStatus::Queued)
    });
    assert!(
        status(&sim, id).is_some_and(|s| s.agent() == Some(agent))
            || sim.craft_jobs().counters.done == 1
    );
}

/// Setzt den Auftrag auf `Assigned` beim Agenten seit `at`, mit `attempts`.
fn set_assigned(sim: &mut SimWorld, id: JobId, agent: AgentId, at: SimTime, attempts: u8) {
    let mut jobs = sim.world_mut().resource_mut::<CraftJobs>();
    let job = jobs.active.get_mut(&id).unwrap();
    job.status = JobStatus::Assigned { agent, at };
    job.attempts = attempts;
    jobs.by_agent.insert(agent, id);
}

/// 13.2 (6.3, 7.3, Kritik 1 I1): Zuteilungen laufen ab; nur die Zeitgrenze
/// zählt als Versuch, nach `max_attempts` gibt der Betrieb auf und der
/// Defekt wartet auf 04:00 am Folgetag.
#[test]
fn assignment_expires_and_gives_up() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 9, 0), true);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let now = sim.now();
    let hour = SimTime::TICKS_PER_HOUR;
    // In der Schicht, vor der Zeitgrenze: bleibt.
    set_assigned(
        &mut sim,
        id,
        agent,
        SimTime::from_ticks(now.ticks() - hour + 1),
        0,
    );
    expire_assignments(sim.world_mut(), now);
    assert!(matches!(status(&sim, id), Some(JobStatus::Assigned { .. })));
    // Zeitgrenze: ein Versuch.
    set_assigned(
        &mut sim,
        id,
        agent,
        SimTime::from_ticks(now.ticks() - hour),
        0,
    );
    expire_assignments(sim.world_mut(), now);
    assert_eq!(status(&sim, id), Some(JobStatus::Queued));
    assert_eq!(sim.craft_jobs().active[&id].attempts, 1);
    assert!(sim.craft_jobs().by_agent.is_empty());
    // Blockende: kein Versuch.
    let evening = SimTime::at(0, 20, 0);
    set_now(&mut sim, evening);
    set_assigned(&mut sim, id, agent, evening, 1);
    expire_assignments(sim.world_mut(), evening);
    assert_eq!(sim.craft_jobs().active[&id].attempts, 1);
    // Zeitgrenze beim dritten Versuch: aufgegeben.
    set_now(&mut sim, now);
    set_assigned(
        &mut sim,
        id,
        agent,
        SimTime::from_ticks(now.ticks() - hour),
        2,
    );
    expire_assignments(sim.world_mut(), now);
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty() && jobs.by_object.is_empty());
    assert_eq!(jobs.counters.gave_up, 1);
    assert_eq!(jobs.counters.assign_expired, 3);
    let defect = sim.defects().open_at(FAUCET).unwrap();
    assert_eq!(defect.job, None);
    assert_eq!(defect.retry_at, Some(SimTime::at(1, 4, 0)));
    let causes: Vec<_> = events(&mut sim)
        .into_iter()
        .filter_map(|k| match k {
            MaintenanceEventKind::Requeued { cause, .. } => Some(cause),
            MaintenanceEventKind::GaveUp { attempts, .. } => {
                assert_eq!(attempts, 3);
                None
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        causes,
        [
            RequeueCause::Timeout,
            RequeueCause::BlockEnded,
            RequeueCause::Timeout
        ]
    );
}

/// 13.2 (7.3, Kritik 1 I4): Zieht der Handwerker weg, verlässt er den
/// Betrieb, und sein Auftrag geht ohne Versuch zurück in die Schlange.
#[test]
fn craftsman_moving_away_requeues_job() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 9, 0), true);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let now = sim.now();
    set_assigned(&mut sim, id, agent, now, 0);
    assert!(sim.despawn_agent(agent));
    assert!(sim.world().resource::<CraftCatalog>().staff.is_empty());
    let jobs = sim.craft_jobs();
    assert_eq!(status(&sim, id), Some(JobStatus::Queued));
    assert_eq!(jobs.active[&id].attempts, 0);
    assert!(jobs.by_agent.is_empty());
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Requeued {
        job: id,
        cause: RequeueCause::NotCraftsman,
    }));
}

/// 13.2 (6.5): Ausrüstung je ein Stück, idempotent, als eigene getragene
/// Posten des Haushalts.
#[test]
fn equipment_is_topped_up_once() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    ensure_equipment(sim.world_mut(), agent);
    assert_eq!(
        held(&sim, agent),
        BTreeMap::from([("spare_parts".into(), 1), ("tools".into(), 1)])
    );
    let created = &sim.world().resource::<Items>().counters().created;
    assert_eq!(created[&("tools".to_owned(), CreateReason::Equipment)], 1);
    assert_eq!(CreateReason::Equipment.hash_tag(), 5);
    let catalog = sim.world().resource::<CraftCatalog>();
    assert_eq!(catalog.equipment, ["spare_parts", "tools"]);
}

/// 13.2 (1.7): `MayModify` nur mit Auftrag am Objekt (oder als Eigentümer);
/// ohne Auftrag scheitert die Reparatur am Vertrag.
#[test]
fn may_modify_needs_commission() {
    let rights = crate::goods::ActorRights {
        commission: Some(FAUCET),
    };
    assert!(rights.may_modify(FAUCET, None, AgentId(1)));
    assert!(!rights.may_modify(RADIATOR, None, AgentId(1)));
    assert!(crate::goods::ActorRights::default().may_modify(
        RADIATOR,
        Some(AgentId(1)),
        AgentId(1)
    ));
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let entity = entity_of(&sim, agent);
    let faucet = sim.world().resource::<ObjectIndex>().0[&FAUCET];
    let ctx = crate::objects::InteractionContext::npc(true, false);
    let err = sim.start_interaction(entity, faucet, "repair.faucet", ctx);
    assert_eq!(
        err,
        Err(crate::objects::InteractionError::ConditionFailed(
            city_core::rules::Condition::MayModify
        ))
    );
    let now = sim.now();
    set_assigned(&mut sim, id, agent, now, 0);
    assert!(
        sim.start_interaction(entity, faucet, "repair.faucet", ctx)
            .is_ok()
    );
}

/// 13.1 Nr. 8b, 10.2: Ereignissprung und voller Lauf besuchen dieselben
/// Ticks; Vergabe außerhalb des Rasters, Zuteilung und Reparatur ergeben
/// denselben Hash.
#[test]
fn craft_chain_fast_path_matches_full_run() {
    let run = |fast: bool| {
        let mut sim = craft_fixture(3);
        sim.run_until(SimTime::at(0, 7, 32) + 7, fast);
        sim.fail_object_for_test(FAUCET);
        sim.fail_object_for_test(RADIATOR);
        order(&mut sim, FAUCET).unwrap();
        order(&mut sim, RADIATOR).unwrap();
        sim.run_until(SimTime::at(0, 15, 0), fast);
        (sim.state_hash(), sim.craft_jobs().counters.clone())
    };
    let fast = run(true);
    assert_eq!(fast.1.done, 2, "{:?}", fast.1);
    assert_eq!(fast, run(false));
}

// ---------------------------------------------------------------------------
// Zugang für Aufträge (Commit 5b, Entwurf 1.9)
// ---------------------------------------------------------------------------

/// Sofa in der fremden Wohnung `apt_1` und in der eigenen `apt_2`.
const FOREIGN_SOFA: ObjectId = ObjectId(53);
const OWN_SOFA: ObjectId = ObjectId(54);

/// Testviertel mit fremder Wohnung: eine Rentnerin wohnt in `apt_1` (Hahn,
/// Heizkörper, Sofa), der Handwerker in `apt_2` im selben Haus (eigene Tür
/// zur Straße).
fn foreign_flat_world(seed: u64) -> SimWorld {
    let apt_2 = r#"UnitDef(
                    id: "apt_2",
                    kind: Apartment,
                    name: "Wohnung 2",
                    occupancy: Some(Household(members: ["craftsman"])),
                    rooms: [
                        RoomDef(
                            id: "apt_2_living",
                            kind: "living",
                            floor: 0,
                            rect: GridRect(x: 20, y: 0, w: 8, h: 8),
                            access: HouseholdOnly,
                            capacity: 4,
                        ),
                    ],
                ),
                UnitDef(
                    id: "shop_bakery","#;
    let district = craft_district(&["retiree"])
        .replacen(
            "UnitDef(\n                    id: \"shop_bakery\",",
            apt_2,
            1,
        )
        .replacen(
            "    portals: [",
            "    portals: [\n        PortalDef(a: \"apt_2_living\", b: \"street_main\", kind: Door(lockable: true), position: Some((22.0, 8.0))),",
            1,
        );
    let reg = registry_from(&district);
    let mut sim = SimWorld::new(seed, &reg);
    let bath = place(&sim, "apt_1_bath");
    let living = place(&sim, "apt_1_living");
    sim.spawn_object(FAUCET, "faucet", bath).unwrap();
    sim.spawn_object(RADIATOR, "radiator", living).unwrap();
    sim.spawn_object(FOREIGN_SOFA, "sofa", living).unwrap();
    sim.spawn_object(OWN_SOFA, "sofa", place(&sim, "apt_2_living"))
        .unwrap();
    let shop = place(&sim, "craft_shop");
    sim.spawn_object(BENCH, "craft_bench", shop).unwrap();
    sim.populate_district(&reg, "ai_test").unwrap();
    sim
}

/// Darf der Agent von der Straße aus zu `to` (Weg unter seinem Zugang)?
fn reaches_from_street(sim: &SimWorld, agent: AgentId, to: PlaceId) -> bool {
    let street = place(sim, "street_main");
    let ctx = city_content::AccessContext {
        inside: Some(street),
        ..crate::ai::agent_access(sim.world(), entity_of(sim, agent))
    };
    sim.world()
        .resource::<crate::ai::PlaceIndex>()
        .route_ticks(street, to, &ctx)
        .is_some()
}

fn location_of(sim: &SimWorld, agent: AgentId) -> Option<PlaceId> {
    sim.world()
        .get::<crate::ai::Location>(entity_of(sim, agent))
        .map(|l| l.place)
}

/// 13.2 `craftsman_enters_locked_flat_only_with_job` (1.9): In die fremde
/// Wohnung kommt der Handwerker nur mit Auftrag, dann auch durch die
/// abgeschlossene Tür (Heizkörper im Wohnzimmer, Wohnzimmer gesperrt). Nach
/// der Reparatur gilt die Sperre wieder, und er kommt trotzdem hinaus: aus
/// dem Wohnzimmer direkt, aus dem Bad (Hahn) über die Regel
/// `HouseholdOnly` + `Move` von innen.
#[test]
fn craftsman_enters_locked_flat_only_with_job() {
    for (object, lock) in [(RADIATOR, "apt_1_living"), (FAUCET, "")] {
        let mut sim = foreign_flat_world(1);
        let agent = craftsman(&sim);
        let flat = [place(&sim, "apt_1_living"), place(&sim, "apt_1_bath")];
        let target = flat[usize::from(object == FAUCET)];
        if !lock.is_empty() {
            let locked = place(&sim, lock);
            sim.set_place_locked(locked, true);
        }
        assert!(!reaches_from_street(&sim, agent, target));
        sim.run_until(SimTime::at(0, 8, 2), true);
        assert!(!reaches_from_street(&sim, agent, target));
        sim.fail_object_for_test(object);
        let id = order(&mut sim, object).unwrap();
        run_checked(&mut sim, SimTime::at(0, 9, 0), |s| {
            status(s, id) != Some(JobStatus::Queued)
        });
        assert!(
            matches!(status(&sim, id), Some(JobStatus::Assigned { .. })),
            "{:?}",
            sim.craft_jobs()
        );
        assert!(reaches_from_street(&sim, agent, target));
        // Weg in die Wohnung: der Auftrag; Ort des Auftrags erreicht.
        run_checked(&mut sim, SimTime::at(0, 14, 0), |s| {
            location_of(s, agent) == Some(target)
        });
        run_checked(&mut sim, SimTime::at(0, 14, 0), |s| {
            s.craft_jobs().active.is_empty()
        });
        assert_eq!(sim.craft_jobs().counters.done, 1, "{:?}", sim.craft_jobs());
        assert!(!reaches_from_street(&sim, agent, target));
        // Hinaus und zurück in die Werkstatt.
        let shop = place(&sim, "craft_shop");
        run_checked(&mut sim, SimTime::at(0, 15, 0), |s| {
            location_of(s, agent) == Some(shop)
        });
        assert_eq!(location_of(&sim, agent), Some(shop), "{object:?}");
        let events = sim.drain_task_events();
        assert!(
            !events.iter().any(|e| e.agent == agent
                && matches!(e.kind, crate::execution::TaskEventKind::Aborted(_))),
            "{events:#?}"
        );
    }
}

/// 13.2 `craftsman_no_activity_in_foreign_flat` (1.9, Kritik 1 I6): Mit
/// Auftrag in der fremden Wohnung sind deren Sofa, Hahn und Heizkörper keine
/// impliziten Kandidaten; das Sofa der eigenen Wohnung bleibt einer. Ohne
/// die Ausnahme wäre die Wohnung über `unlocked_places` Aktivitätsort.
#[test]
fn craftsman_no_activity_in_foreign_flat() {
    let mut sim = foreign_flat_world(1);
    let agent = craftsman(&sim);
    set_now(&mut sim, SimTime::at(0, 18, 0));
    let entity = entity_of(&sim, agent);
    crate::test_support::set_needs(&mut sim, entity, &[("comfort", 5.0), ("fun", 5.0)]);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let now = sim.now();
    set_assigned(&mut sim, id, agent, now, 0);
    let living = place(&sim, "apt_1_living");
    let access = crate::ai::agent_access(sim.world(), entity);
    assert!(access.unlocked_places.contains(&living));
    let candidates = crate::ai::candidates_for_test(sim.world(), agent);
    assert!(
        candidates.iter().any(|c| c.object_id == OWN_SOFA),
        "{candidates:#?}"
    );
    let flat = [living, place(&sim, "apt_1_bath")];
    let foreign: Vec<_> = candidates
        .iter()
        .filter(|c| c.task_id != CRAFT_JOB_TASK && flat.contains(&c.place))
        .map(|c| (&c.task_id, c.object_id))
        .collect();
    assert!(foreign.is_empty(), "{foreign:?}");
}
