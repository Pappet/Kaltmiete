use super::*;
use crate::economy::{Bookings, Ledger};
use crate::goods::{CarrySlot, CreateReason, Items};
use crate::maintenance::{DefectReport, MaintenanceEvent, RequeueCause};
use crate::objects::ObjectsByPlace;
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
    reg.balance.businesses.walk_in_drinks.clear();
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

/// Entwurf 6.1, 2.5: Der Betrieb eines Viertels sind seine Handwerker; ohne
/// sie gibt es keinen. In `mini` ist es seit Commit 6a einer aus `a_flat_5`,
/// mit der Werkstatt `craft_shop`; ohne Inhaber der Rolle bleibt der Betrieb
/// leer.
#[test]
fn staff_and_shop_from_population() {
    let sim = craft_fixture(1);
    let catalog = sim.world().resource::<CraftCatalog>();
    assert_eq!(catalog.staff_of("ai_test").len(), 1);
    assert_eq!(catalog.shop["ai_test"], place(&sim, "craft_shop"));
    let reg = content();
    let mut mini = SimWorld::new(1, &reg);
    mini.populate_district(&reg, "mini").unwrap();
    let catalog = mini.world().resource::<CraftCatalog>();
    let staff = catalog.staff_of("mini");
    assert_eq!(staff.len(), 1);
    assert_eq!(catalog.shop["mini"], place(&mini, "craft_shop"));
    let household = mini
        .world()
        .resource::<crate::population::Households>()
        .0
        .values()
        .find(|h| h.members.contains(&staff[0]))
        .unwrap();
    assert_eq!(household.unit, "a_flat_5");
    let mut scenario = city_content::ScenarioDef::ad_hoc("mini", 1, 1);
    scenario
        .role_replacements
        .insert("craftsman".into(), "unemployed".into());
    let mut reg = content();
    scenario.apply(&mut reg).unwrap();
    let mut without = SimWorld::new(1, &reg);
    without.populate_district(&reg, "mini").unwrap();
    assert!(without.world().resource::<CraftCatalog>().staff.is_empty());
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
    // Ein Auftrag `Underway` zählt zur Hälfte (6.2): Der Beginn eines
    // dritten rückt um die halbe Arbeit plus Aufschlag des Hahns vor.
    let now = sim.now();
    let queued = quote(sim.world(), "ai_test", "stove", now).unwrap();
    let agent = craftsman(&sim);
    set_underway(&mut sim, first, agent);
    let underway = quote(sim.world(), "ai_test", "stove", now).unwrap();
    let catalog = sim.world().resource::<CraftCatalog>();
    let half = (catalog.labor_ticks["faucet"] + catalog.overhead_ticks) / 2;
    assert_eq!(queued.start.ticks() - underway.start.ticks(), half);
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
    let underway = sim.state_hash();
    assert_ne!(underway, queued);
    // Versuche und Neuversuch der Eigentümer-Regel stehen im Hash.
    sim.world_mut()
        .resource_mut::<CraftJobs>()
        .active
        .get_mut(&id)
        .unwrap()
        .attempts += 1;
    let attempted = sim.state_hash();
    assert_ne!(attempted, underway);
    let defect = sim.defects().by_object[&FAUCET];
    sim.world_mut()
        .resource_mut::<Defects>()
        .open
        .get_mut(&defect)
        .unwrap()
        .retry_at = Some(SimTime::at(1, 4, 0));
    assert_ne!(sim.state_hash(), attempted);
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
            "gig.repair_bed",
            "gig.repair_faucet",
            "gig.repair_radiator",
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

/// 13.2 (7.3, Kritik 1 I4): Zieht ein Handwerker weg, verlässt er den
/// Betrieb, und sein Auftrag geht ohne Versuch zurück in die Schlange; der
/// zweite Handwerker bleibt (den letzten prüft
/// `last_craftsman_leaving_gives_up_district_jobs`).
#[test]
fn craftsman_moving_away_requeues_job() {
    let mut sim = craft_world(&craft_registry(&["craftsman", "craftsman"]), 1);
    let staff = sim
        .world()
        .resource::<CraftCatalog>()
        .staff_of("ai_test")
        .to_vec();
    assert_eq!(staff.len(), 2);
    let agent = staff[0];
    sim.run_until(SimTime::at(0, 9, 0), true);
    sim.fail_object_for_test(FAUCET);
    let id = order(&mut sim, FAUCET).unwrap();
    let now = sim.now();
    set_assigned(&mut sim, id, agent, now, 0);
    assert!(sim.despawn_agent(agent));
    assert_eq!(
        sim.world().resource::<CraftCatalog>().staff_of("ai_test"),
        &staff[1..]
    );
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

/// Testviertel mit festen Größen, unabhängig vom ausgelieferten Content.
fn sized_craft_fixture() -> SimWorld {
    use city_content::ItemSize::{Large, Medium, Small};
    let mut reg = craft_registry(&["craftsman"]);
    for (good, size) in [
        ("tools", Large),
        ("spare_parts", Medium),
        ("bread", Medium),
        ("breakfast", Small),
    ] {
        reg.goods.get_mut(good).unwrap().size = Some(size);
    }
    craft_world(&reg, 1)
}

/// Getragene Posten als (Ware, Platz).
fn slots(sim: &SimWorld, agent: AgentId) -> BTreeMap<String, CarrySlot> {
    crate::goods::held_in_world(sim.world(), agent, &[])
        .into_iter()
        .map(|h| (h.good, h.slot.unwrap()))
        .collect()
}

/// Issue #79: Der Werkzeugkasten (`Large`) liegt in der rechten Hand, das
/// Ersatzteil in der Tasche.
#[test]
fn equipment_uses_hand_for_large() {
    let sim = sized_craft_fixture();
    assert_eq!(
        slots(&sim, craftsman(&sim)),
        BTreeMap::from([
            ("spare_parts".into(), CarrySlot::Bag),
            ("tools".into(), CarrySlot::RightHand),
        ])
    );
}

/// Issue #79: Ohne freien Platz entsteht keine Ausrüstung und nichts wird
/// verdrängt. Der Auftrag ist dann nicht ausführbar und geht zurück; mit
/// Platz füllt der nächste Auftrag auf und wird erledigt.
#[test]
fn equipment_without_space_creates_nothing() {
    let mut sim = sized_craft_fixture();
    let agent = craftsman(&sim);
    let created = |sim: &SimWorld| sim.world().resource::<Items>().counters().created.clone();
    // Fremde Ware füllt Tasche und Hände; niemand verbraucht sie.
    let other = AccountId::Household(city_core::HouseholdId(99));
    let load = |good: &str, qty, slot| ItemChange::Create {
        good: good.into(),
        qty,
        owner: Some(other.clone()),
        status: ItemStatus::Owned,
        at: ItemLocation::Carried { agent, slot },
        reason: CreateReason::Initial,
    };
    let carried = |sim: &SimWorld| -> Vec<city_core::ItemId> {
        let items = sim.world().resource::<Items>();
        items.carried_by(agent).map(|(id, _)| id).collect()
    };
    let mut changes: Vec<_> = carried(&sim)
        .into_iter()
        .map(|item| ItemChange::Consume { item, qty: 1 })
        .collect();
    changes.extend([
        load("bread", 3, CarrySlot::Bag),
        load("breakfast", 1, CarrySlot::LeftHand),
        load("breakfast", 1, CarrySlot::RightHand),
    ]);
    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&changes).unwrap();
    let (load_ids, before) = (carried(&sim), created(&sim));
    ensure_equipment(sim.world_mut(), agent);
    assert_eq!(carried(&sim), load_ids);
    assert_eq!(created(&sim), before);

    // Im Ablauf: Zuteilung ohne Ausrüstung, der Auftrag kommt zurück.
    sim.run_until(SimTime::at(0, 8, 2), true);
    sim.fail_object_for_test(FAUCET);
    order(&mut sim, FAUCET).unwrap();
    run_checked(&mut sim, SimTime::at(0, 11, 0), |s| {
        s.craft_jobs().counters.assign_expired > 0
    });
    assert_eq!(sim.craft_jobs().counters.assign_expired, 1);
    assert_eq!(carried(&sim), load_ids);
    assert_eq!(created(&sim), before);

    // Mit Platz entsteht sie beim nächsten Auftrag.
    let depart: Vec<_> = load_ids
        .into_iter()
        .map(|item| ItemChange::Depart {
            item,
            reason: crate::goods::DepartReason::MovingAway,
        })
        .collect();
    let mut items = sim.world_mut().resource_mut::<Items>();
    items.apply(&depart).unwrap();
    run_checked(&mut sim, SimTime::at(1, 16, 0), |s| {
        s.craft_jobs().counters.done == 1
    });
    assert_eq!(sim.craft_jobs().counters.done, 1);
    assert_eq!(
        slots(&sim, agent),
        BTreeMap::from([("tools".into(), CarrySlot::RightHand)])
    );
}

/// 13.2 (1.7): `MayModify` nur mit Auftrag am Objekt oder als Eigentümer, der es sich
/// vorgenommen hat (Notiz 0097); ohne Auftrag scheitert die Reparatur am Vertrag.
#[test]
fn may_modify_needs_commission() {
    let rights = crate::goods::ActorRights {
        commission: Some(FAUCET),
        ..Default::default()
    };
    assert!(rights.may_modify(FAUCET));
    assert!(!rights.may_modify(RADIATOR));
    let rights = crate::goods::ActorRights {
        own_repair: Some(RADIATOR),
        ..Default::default()
    };
    assert!(rights.may_modify(RADIATOR));
    assert!(!rights.may_modify(FAUCET));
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
    foreign_flat_world_with(seed, |_| {})
}

/// [`foreign_flat_world`] mit einer Änderung am Content vor dem Bau.
fn foreign_flat_world_with(seed: u64, mutate: impl FnOnce(&mut Registry)) -> SimWorld {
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
    let mut reg = registry_from(&district);
    // Testinteraktion am Hahn ohne Bedingung: bindet ihn auch kaputt (nur
    // für die Schätzung von `Order`).
    let mut look = reg.interactions["faucet.drink"].clone();
    look.id = "test.look".into();
    look.conditions.clear();
    reg.insert_interaction(look).unwrap();
    reg.objects
        .get_mut("faucet")
        .unwrap()
        .interactions
        .push("test.look".into());
    reg.load_tasks_str(ORDER_TASKS).unwrap();
    mutate(&mut reg);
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

// ---------------------------------------------------------------------------
// Order und CancelOrder (Commit 5c, Entwurf 7)
// ---------------------------------------------------------------------------

/// Testaufgaben (Entwurf 13.3, Kritik 2 W4): Das Objekt wird gebunden,
/// solange es heil ist (`faucet.drink`), dann wartet der Task auf den
/// Ausfall und vergibt den Auftrag.
/// - `test.order_faucet`: `Order` und `Wait` direkt (Zeitlimit 72 h);
/// - `test.order_via_subtask`: über `defect.order_repair` aus dem Content;
/// - `test.order_broken`, `test.wait_broken`: binden den schon kaputten Hahn
///   über `test.look` und warten mit bzw. ohne `Order` (Schätzung).
const ORDER_TASKS: &str = r#"
#![enable(implicit_some)]
TasksFile(
    tasks: [
        Task(
            id: "test.order_faucet",
            name: "Hahn reparieren lassen",
            bind_at_start: { "home": Home },
            advertises: { "thirst": 30 },
            steps: [
                Interact(id: "faucet.drink", at: "$home", bind: "obj"),
                Wait(until: ObjectFlag("$obj", "broken", true), timeout: Minutes(30)),
                Order(at: "$obj", compensate: CancelOrder("$obj")),
                Wait(until: ObjectFlag("$obj", "broken", false), timeout: Hours(72)),
            ],
            max_duration: Hours(96),
        ),
        Task(
            id: "test.order_via_subtask",
            name: "Hahn über Untertask reparieren lassen",
            bind_at_start: { "home": Home },
            advertises: { "thirst": 30 },
            steps: [
                Interact(id: "faucet.drink", at: "$home", bind: "obj"),
                Wait(until: ObjectFlag("$obj", "broken", true), timeout: Minutes(30)),
                SubTask(task: "defect.order_repair", pass: { "object": "$obj" }),
            ],
            max_duration: Hours(97),
        ),
        Task(
            id: "test.order_broken",
            name: "Kaputten Hahn reparieren lassen",
            bind_at_start: { "home": Home },
            advertises: { "thirst": 30 },
            steps: [
                Interact(id: "test.look", at: "$home", bind: "obj"),
                Order(at: "$obj", compensate: CancelOrder("$obj")),
                Wait(until: ObjectFlag("$obj", "broken", false), timeout: Hours(72)),
            ],
            max_duration: Hours(96),
        ),
        Task(
            id: "test.wait_broken",
            name: "Auf Reparatur warten",
            bind_at_start: { "home": Home },
            advertises: { "thirst": 30 },
            steps: [
                Interact(id: "test.look", at: "$home", bind: "obj"),
                Wait(until: ObjectFlag("$obj", "broken", false), timeout: Hours(72)),
            ],
            max_duration: Hours(96),
        ),
    ],
)
"#;

/// Die Rentnerin in `apt_1` (Auftraggeberin).
fn retiree(sim: &SimWorld) -> AgentId {
    let world = sim.world();
    *world
        .resource::<AgentIndex>()
        .0
        .iter()
        .find(|&(_, &e)| {
            world
                .get::<crate::day_plan::Role>(e)
                .is_some_and(|r| r.role_id == "retiree")
        })
        .expect("Rentnerin")
        .0
}

fn household_of(sim: &SimWorld, agent: AgentId) -> AccountId {
    crate::economy::household_account(sim.world(), entity_of(sim, agent)).unwrap()
}

/// Parkt die Rentnerin im Bad (wählt nicht selbst bis Sonntag) und beginnt
/// `task_id` mit `home` = Wohnzimmer.
fn begin_order_task(sim: &mut SimWorld, task_id: &str) -> AgentId {
    let agent = retiree(sim);
    let bath = place(sim, "apt_1_bath");
    assert!(sim.park_agent_for_test(agent, bath, SimTime::at(6, 23, 0)));
    let entity = entity_of(sim, agent);
    crate::test_support::set_needs(sim, entity, &[("thirst", 30.0)]);
    let access = crate::ai::agent_access(sim.world(), entity);
    let choice = crate::execution::TaskChoice {
        task_id: task_id.to_owned(),
        bindings: BTreeMap::from([(
            "home".to_owned(),
            crate::tasks::Binding::Place(place(sim, "apt_1_living")),
        )]),
        first_target: None,
    };
    crate::execution::begin_task(sim.world_mut(), agent, entity, choice, &access);
    crate::queues::settle_queues(sim.world_mut());
    agent
}

fn waiting(sim: &SimWorld, agent: AgentId) -> bool {
    sim.world()
        .get::<CurrentTask>(entity_of(sim, agent))
        .is_some_and(|t| matches!(t.phase, crate::execution::TaskPhase::Waiting { .. }))
}

/// Beginnt den Task, lässt die Rentnerin trinken und ins Warten gehen, dann
/// fällt der Hahn aus; läuft, bis ihr Auftrag vergeben ist.
fn ordered_by_retiree(sim: &mut SimWorld, task_id: &str) -> (AgentId, JobId) {
    let agent = begin_order_task(sim, task_id);
    let limit = sim.now() + SimTime::TICKS_PER_HOUR;
    run_checked(sim, limit, |s| waiting(s, agent));
    assert!(sim.fail_object_for_test(FAUCET));
    run_checked(sim, limit, |s| s.craft_jobs().for_object(FAUCET).is_some());
    let job = sim
        .craft_jobs()
        .for_object(FAUCET)
        .expect("Auftrag")
        .clone();
    assert_eq!(job.origin, JobOrigin::Task(agent));
    assert_eq!(job.payer, household_of(sim, agent));
    assert!(job.defect.is_some());
    assert!(waiting(sim, agent), "wartet auf die Reparatur");
    (agent, job.id)
}

fn task_events(sim: &mut SimWorld, agent: AgentId) -> Vec<crate::execution::TaskEventKind> {
    sim.drain_task_events()
        .into_iter()
        .filter(|e| e.agent == agent)
        .map(|e| e.kind)
        .collect()
}

/// Buchungen zum Auftrag `id` (Reparatur und Anfahrt).
fn job_bookings(sim: &SimWorld, id: JobId) -> Vec<(BookingPurpose, Money)> {
    sim.world()
        .resource::<Bookings>()
        .iter()
        .filter(|b| match b.purpose {
            BookingPurpose::Repair { job, .. } | BookingPurpose::CallOut { job } => job == id,
            _ => false,
        })
        .map(|b| (b.purpose.clone(), b.amount))
        .collect()
}

/// Entwurf 7.1, 2.4: `defect.order_repair` als Untertask vergibt den Auftrag
/// an das gebundene Objekt, Zahler ist die Haushaltskasse; der Task endet,
/// wenn der Handwerker repariert hat. Die Kasse zahlt den Festpreis.
#[test]
fn order_step_from_subtask_is_repaired_and_paid() {
    let mut sim = foreign_flat_world(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let (agent, id) = ordered_by_retiree(&mut sim, "test.order_via_subtask");
    let household = household_of(&sim, agent);
    let before = balance(&sim, &household);
    run_checked(&mut sim, SimTime::at(0, 14, 0), |s| {
        s.world().get::<CurrentTask>(entity_of(s, agent)).is_none()
    });
    assert_eq!(sim.craft_jobs().counters.done, 1, "{:?}", sim.craft_jobs());
    assert_eq!(balance(&sim, &household), before - Money::from_euros(67));
    assert_eq!(
        job_bookings(&sim, id),
        [(
            BookingPurpose::Repair {
                job: id,
                object: FAUCET
            },
            Money::from_euros(67)
        )]
    );
    let kinds = task_events(&mut sim, agent);
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, crate::execution::TaskEventKind::Finished)),
        "{kinds:?}"
    );
    assert!(sim.defects().open.is_empty());
}

/// 13.1 Nr. 5 (7.2): `CancelOrder` bei `Queued` ohne Kosten; der Mangel
/// bleibt offen, Meldung und Frist bleiben, und nach Fristablauf vergibt der
/// Eigentümer selbst. Variante `Underway`: Anfahrt 35 € von der
/// Haushaltskasse, der Handwerker bricht mit `OrderCancelled` ab (ohne
/// Malus) und verlässt die Wohnung.
#[test]
fn cancel_order_keeps_defect_open_and_deadline_running() {
    // Nach Schichtende: Der Auftrag bleibt in der Schlange.
    let mut sim = foreign_flat_world(1);
    sim.run_until(SimTime::at(0, 17, 30), true);
    let (agent, id) = ordered_by_retiree(&mut sim, "test.order_faucet");
    assert_eq!(status(&sim, id), Some(JobStatus::Queued));
    let deadline = SimTime::at(0, 18, 0);
    report(&mut sim, FAUCET, deadline);
    let before = balance(&sim, &household_of(&sim, agent));
    let report_before = sim.defects().open.values().next().unwrap().report.clone();
    events(&mut sim);
    let entity = entity_of(&sim, agent);
    crate::execution::abort_for_test(sim.world_mut(), entity, AbortReason::TimeLimit);
    assert!(sim.craft_jobs().active.is_empty());
    assert_eq!(sim.craft_jobs().counters.cancelled, 1);
    assert_eq!(balance(&sim, &household_of(&sim, agent)), before);
    assert!(job_bookings(&sim, id).is_empty());
    let defect = sim.defects().open.values().next().unwrap().clone();
    assert_eq!(defect.job, None);
    assert_eq!(defect.report, report_before);
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Cancelled {
        job: id,
        call_out: false,
        stale: false,
    }));
    // Frist abgelaufen: Der Eigentümer vergibt neu.
    sim.run_until(deadline + 5 * SimTime::TICKS_PER_MINUTE, true);
    let job = sim
        .craft_jobs()
        .for_object(FAUCET)
        .expect("Eigentümer-Auftrag");
    assert_eq!(job.origin, JobOrigin::OwnerPolicy);
    assert_eq!(job.payer, owner());

    // Unterwegs und schon in der Wohnung: Anfahrt gebucht.
    let mut sim = foreign_flat_world(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let (agent, id) = ordered_by_retiree(&mut sim, "test.order_faucet");
    let crafts = craftsman(&sim);
    let bath = place(&sim, "apt_1_bath");
    run_checked(&mut sim, SimTime::at(0, 12, 0), |s| {
        location_of(s, crafts) == Some(bath)
    });
    assert!(matches!(status(&sim, id), Some(JobStatus::Underway { .. })));
    let household = household_of(&sim, agent);
    let before = balance(&sim, &household);
    sim.drain_task_events();
    let entity = entity_of(&sim, agent);
    crate::execution::abort_for_test(sim.world_mut(), entity, AbortReason::TimeLimit);
    assert_eq!(balance(&sim, &household), before - Money::from_euros(35));
    assert_eq!(
        job_bookings(&sim, id),
        [(BookingPurpose::CallOut { job: id }, Money::from_euros(35))]
    );
    let counters = &sim.craft_jobs().counters;
    assert_eq!((counters.cancelled, counters.call_outs), (1, 1));
    assert_eq!(counters.requeued, 0);
    assert!(sim.craft_jobs().active.is_empty());
    assert!(sim.defects().open.values().all(|d| d.job.is_none()));
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Cancelled {
        job: id,
        call_out: true,
        stale: false,
    }));
    let kinds = task_events(&mut sim, crafts);
    assert!(
        kinds.contains(&crate::execution::TaskEventKind::Aborted(
            AbortReason::OrderCancelled
        )),
        "{kinds:?}"
    );
    let penalized = sim
        .world()
        .get::<crate::tasks::TaskPenalties>(entity_of(&sim, crafts))
        .is_some_and(|p| p.active(CRAFT_JOB_TASK, sim.now()));
    assert!(!penalized);
    let flat = [place(&sim, "apt_1_living"), bath];
    let limit = sim.now() + SimTime::TICKS_PER_HOUR;
    run_checked(&mut sim, limit, |s| {
        location_of(s, crafts).is_some_and(|p| !flat.contains(&p))
    });
    assert!(!flat.contains(&location_of(&sim, crafts).unwrap()));
}

/// 13.2 `cancel_in_repair_end_tick` (6.6, Kritik 1 M8, Entscheidung in
/// 19.x: festgehalten): Läuft das Warten der Auftraggeberin genau in dem
/// Tick ab, in dem die Reparatur endet, storniert `cancel_order` zuerst
/// (`advance_tasks` vor `advance_interactions`): genau eine Buchung, die
/// Anfahrt; die Reparatur wird verworfen, der Hahn bleibt kaputt.
#[test]
fn cancel_in_repair_end_tick() {
    let mut sim = foreign_flat_world(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let (agent, id) = ordered_by_retiree(&mut sim, "test.order_faucet");
    let crafts = craftsman(&sim);
    run_checked(&mut sim, SimTime::at(0, 12, 0), |s| {
        s.world()
            .get::<crate::objects::ActiveInteraction>(entity_of(s, crafts))
            .is_some_and(|a| a.interaction_id == "repair.faucet")
    });
    let ends = sim
        .world()
        .get::<crate::objects::ActiveInteraction>(entity_of(&sim, crafts))
        .unwrap()
        .ends_at;
    // Das Zeitlimit des Wartens fällt genau auf das Ende der Reparatur.
    let entity = entity_of(&sim, agent);
    sim.world_mut()
        .get_mut::<CurrentTask>(entity)
        .unwrap()
        .phase = crate::execution::TaskPhase::Waiting { until: ends };
    crate::execution::schedule_wake(sim.world_mut(), agent, entity, ends);
    sim.drain_task_events();
    sim.run_until(ends + 1, false);
    assert_eq!(
        job_bookings(&sim, id),
        [(BookingPurpose::CallOut { job: id }, Money::from_euros(35))]
    );
    assert_eq!(sim.craft_jobs().counters.done, 0);
    assert!(sim.craft_jobs().active.is_empty());
    let faucet = sim.world().resource::<ObjectIndex>().0[&FAUCET];
    assert!(crate::household::is_broken(
        sim.world().get::<ObjectState>(faucet).unwrap()
    ));
    let events = sim.drain_task_events();
    let at = |who: AgentId, reason: AbortReason| {
        events
            .iter()
            .find(|e| e.agent == who && e.kind == crate::execution::TaskEventKind::Aborted(reason))
            .map(|e| e.at)
    };
    assert_eq!(at(agent, AbortReason::TimeLimit), Some(ends));
    assert_eq!(at(crafts, AbortReason::OrderCancelled), Some(ends));
}

/// 13.2 `orderer_moves_away_cancels_job` (7.3, Kritik 1 I4): Zieht die
/// Auftraggeberin weg, wird ihr Auftrag storniert, vor dem Schließen der
/// Haushaltskasse: in der Schlange ohne Kosten, unterwegs mit Anfahrt.
#[test]
fn orderer_moves_away_cancels_job() {
    for (start, underway) in [
        (SimTime::at(0, 17, 30), false),
        (SimTime::at(0, 8, 0), true),
    ] {
        let mut sim = foreign_flat_world(1);
        sim.run_until(start, true);
        let (agent, id) = ordered_by_retiree(&mut sim, "test.order_faucet");
        let crafts = craftsman(&sim);
        if underway {
            run_checked(&mut sim, SimTime::at(0, 12, 0), |s| {
                matches!(status(s, id), Some(JobStatus::Underway { .. }))
            });
        }
        sim.drain_task_events();
        assert!(sim.despawn_agent(agent));
        let jobs = sim.craft_jobs();
        assert!(jobs.active.is_empty(), "{jobs:?}");
        assert_eq!(
            jobs.rebuilt_indexes(),
            (jobs.by_agent.clone(), jobs.by_object.clone())
        );
        assert_eq!(jobs.counters.cancelled, 1);
        let expected: Vec<(BookingPurpose, Money)> = if underway {
            vec![(BookingPurpose::CallOut { job: id }, Money::from_euros(35))]
        } else {
            Vec::new()
        };
        assert_eq!(job_bookings(&sim, id), expected);
        assert_eq!(jobs.counters.call_outs, u64::from(underway));
        let kinds = task_events(&mut sim, crafts);
        assert_eq!(
            kinds.contains(&crate::execution::TaskEventKind::Aborted(
                AbortReason::OrderCancelled
            )),
            underway,
            "{kinds:?}"
        );
        // Der Mangel bleibt offen, ohne Auftrag.
        assert!(sim.defects().open.values().all(|d| d.job.is_none()));
        assert_eq!(sim.defects().open.len(), 1);
    }
}

/// Zieht der Haushalt der Auftraggeberin aus (Issue #55), storniert der Abbruch
/// ihres Tasks den Auftrag: Die Anfahrt zahlt noch die Kasse, der Handwerker
/// kehrt um, und der Defekt bleibt offen.
#[test]
fn move_out_cancels_own_repair_order() {
    let mut sim = foreign_flat_world(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let (agent, id) = ordered_by_retiree(&mut sim, "test.order_faucet");
    let crafts = craftsman(&sim);
    run_checked(&mut sim, SimTime::at(0, 12, 0), |s| {
        matches!(status(s, id), Some(JobStatus::Underway { .. }))
    });
    sim.drain_task_events();
    let AccountId::Household(household) = household_of(&sim, agent) else {
        panic!("Haushaltskasse erwartet");
    };
    let members = sim.world().resource::<crate::population::Households>().0[&household]
        .members
        .clone();
    let now = sim.now();
    let cause = crate::rent::EndCause::Eviction;
    crate::rent::move_out(sim.world_mut(), household, cause, now);
    let kinds: Vec<_> = sim.drain_task_events();
    let aborted = |id, reason| {
        kinds
            .iter()
            .any(|e| e.agent == id && e.kind == crate::execution::TaskEventKind::Aborted(reason))
    };
    assert!(aborted(agent, AbortReason::MovedOut));
    assert!(aborted(crafts, AbortReason::OrderCancelled), "{kinds:?}");
    crate::test_support::assert_moved_out(&mut sim, household, &members);
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty(), "{jobs:?}");
    assert_eq!((jobs.counters.cancelled, jobs.counters.call_outs), (1, 1));
    assert_eq!(
        job_bookings(&sim, id),
        [(BookingPurpose::CallOut { job: id }, Money::from_euros(35))]
    );
    let defect = sim.defects().open_at(FAUCET).expect("Defekt bleibt");
    assert_eq!(defect.job, None);
}

/// 13.2 `order_estimate_uses_quote_not_timeout` (7.1): Die Schätzung des
/// Tasks mit `Order` wartet bis zur gemeldeten Fertigstellung, nicht das
/// Zeitlimit von 72 h; ohne `Order` (Gegenprobe) läuft das volle Limit. Der
/// Hahn ist schon kaputt (sonst gälte das Warten auf „heil“ sofort).
#[test]
fn order_estimate_uses_quote_not_timeout() {
    let mut sim = foreign_flat_world(1);
    sim.run_until(SimTime::at(0, 8, 0), true);
    assert!(sim.fail_object_for_test(FAUCET));
    let agent = retiree(&sim);
    let bath = place(&sim, "apt_1_bath");
    assert!(sim.park_agent_for_test(agent, bath, SimTime::at(6, 23, 0)));
    let entity = entity_of(&sim, agent);
    crate::test_support::set_needs(&mut sim, entity, &[("thirst", 20.0)]);
    let candidates = crate::ai::candidates_for_test(sim.world(), agent);
    let duration = |task: &str| {
        candidates
            .iter()
            .find(|c| c.task_id == task)
            .unwrap_or_else(|| panic!("{task} fehlt: {candidates:#?}"))
            .duration_ticks
    };
    let h = SimTime::TICKS_PER_HOUR;
    let ordered = duration("test.order_broken");
    let now = sim.now();
    let quote = quote(sim.world(), "ai_test", "faucet", now).unwrap();
    let labor = sim.world().resource::<CraftCatalog>().labor_ticks["faucet"];
    assert!(
        ordered >= quote.wait + labor && ordered < 12 * h,
        "{ordered} {quote:?}"
    );
    assert!(duration("test.wait_broken") >= 72 * h);
    let money = |task: &str| {
        candidates
            .iter()
            .find(|c| c.task_id == task)
            .unwrap()
            .money_cost
    };
    assert!(money("test.order_broken") > money("test.wait_broken"));
}

/// 13.1 Nr. 8b (10.2, B1): Ein Eigentümer-Auftrag wartet schon vor
/// Blockbeginn in der Schlange, und ein `Order`-Schritt vergibt außerhalb
/// des 5-Minuten-Rasters; Ereignissprung und voller Lauf teilen am Raster
/// gleich zu und enden mit demselben Hash.
#[test]
fn off_grid_order_assigned_on_grid_in_both_runs() {
    let run = |fast: bool| {
        let mut sim = foreign_flat_world(3);
        sim.run_until(SimTime::at(0, 6, 0), fast);
        sim.fail_object_for_test(RADIATOR);
        order(&mut sim, RADIATOR).unwrap();
        sim.run_until(SimTime::at(0, 7, 31) + 7, fast);
        let agent = begin_order_task(&mut sim, "test.order_faucet");
        while !waiting(&sim, agent) {
            let next = sim.now() + 1;
            sim.run_until(next, fast);
        }
        let failed_at = sim.now();
        sim.fail_object_for_test(FAUCET);
        while sim.craft_jobs().for_object(FAUCET).is_none() {
            let next = sim.now() + 1;
            sim.run_until(next, fast);
        }
        let ordered_at = sim.craft_jobs().for_object(FAUCET).unwrap().ordered_at;
        sim.run_until(SimTime::at(0, 15, 0), fast);
        let assigned: Vec<SimTime> = sim
            .drain_maintenance_events()
            .into_iter()
            .filter(|e| matches!(e.kind, MaintenanceEventKind::Assigned { .. }))
            .map(|e| e.at)
            .collect();
        (
            sim.state_hash(),
            sim.craft_jobs().counters.clone(),
            failed_at,
            ordered_at,
            assigned,
        )
    };
    let fast = run(true);
    let grid = 5 * SimTime::TICKS_PER_MINUTE;
    assert_ne!(fast.3.ticks() % grid, 0, "Vergabe außerhalb des Rasters");
    assert_eq!(fast.1.done, 2, "{:?}", fast.1);
    assert!(fast.4.iter().all(|t| t.ticks() % grid == 0), "{:?}", fast.4);
    assert_eq!(fast, run(false));
}

// ---------------------------------------------------------------------------
// Nachträge aus dem Review
// ---------------------------------------------------------------------------

/// Der Hahn fällt bei der nächsten Nutzung sicher aus: Skala 1, Zustand 0
/// und eigener Zufall von Hand (die Fixture spawnt vor dem Bevölkern, ohne
/// Eigentümerkonto und daher ohne `wear_rng`).
fn faucet_fails_on_next_use(sim: &mut SimWorld, seed: u64) {
    let e = sim.world().resource::<ObjectIndex>().0[&FAUCET];
    let mut st = sim.world_mut().get_mut::<ObjectState>(e).unwrap();
    st.wear_rng = Some(crate::determinism::object_rng(seed, FAUCET));
    st.condition_milli = 0;
}

/// Ausfall nach Nutzung und `Order`-Schritt im selben Tick (Muster
/// `test.order_faucet`): Der Ausfall setzt in `advance_interactions` erst
/// das Flag, `register_failure` läuft nach der Schleife, dazwischen vergibt
/// der Task den Auftrag. Läuft tickweise bis zum Auftrag.
fn order_in_failure_tick(seed: u64) -> (SimWorld, AgentId) {
    let mut sim = foreign_flat_world_with(seed, |reg| {
        reg.objects.get_mut("faucet").unwrap().wear.failure_scale = 1.0;
    });
    sim.run_until(SimTime::at(0, 17, 30), true);
    faucet_fails_on_next_use(&mut sim, seed);
    let agent = begin_order_task(&mut sim, "test.order_faucet");
    let limit = sim.now() + SimTime::TICKS_PER_HOUR;
    while sim.now() < limit && sim.craft_jobs().for_object(FAUCET).is_none() {
        let next = sim.now() + 1;
        sim.run_until(next, false);
    }
    (sim, agent)
}

/// Review rv1: Auftrag und Defekt aus demselben Tick verweisen aufeinander
/// (`register_failure` übernimmt den Auftrag); die Eigentümer-Regel vergibt
/// danach keinen zweiten und verschiebt nicht.
#[test]
fn failure_and_order_in_same_tick_are_linked() {
    let (mut sim, agent) = order_in_failure_tick(1);
    let job = sim
        .craft_jobs()
        .for_object(FAUCET)
        .expect("Auftrag")
        .clone();
    let defect = sim.defects().open_at(FAUCET).expect("Defekt").clone();
    assert_eq!(job.origin, JobOrigin::Task(agent));
    assert_eq!(defect.origin, crate::maintenance::FailureOrigin::Use);
    assert_eq!(job.ordered_at, defect.failed_at, "derselbe Tick");
    assert_eq!(job.defect, Some(defect.id), "Auftrag ohne Defekt");
    assert_eq!(defect.job, Some(job.id), "Defekt ohne Auftrag");
    sim.drain_maintenance_events();
    report(&mut sim, FAUCET, SimTime::at(0, 18, 0));
    sim.run_until(SimTime::at(0, 18, 0) + 1, true);
    assert_eq!(sim.craft_jobs().counters.ordered, 1);
    assert_eq!(status(&sim, job.id), Some(JobStatus::Queued));
    let open = sim.defects().open_at(FAUCET).unwrap();
    assert_eq!((open.job, open.retry_at), (Some(job.id), None));
    let kinds = events(&mut sim);
    assert!(
        !kinds
            .iter()
            .any(|k| matches!(k, MaintenanceEventKind::Deferred { .. })),
        "{kinds:?}"
    );
}

/// Review rv1 (7.3): Zieht der letzte Handwerker des Viertels weg, gibt der
/// Betrieb alle Aufträge des Viertels auf: ohne Kosten, Reservierung frei,
/// Defekt ohne Auftrag mit Neuversuch um 04:00. Danach übernimmt der
/// auswärtige Betrieb (Issue #221).
#[test]
fn last_craftsman_leaving_gives_up_district_jobs() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 9, 0), true);
    sim.fail_object_for_test(FAUCET);
    sim.fail_object_for_test(RADIATOR);
    let assigned = order(&mut sim, FAUCET).unwrap();
    let queued = order(&mut sim, RADIATOR).unwrap();
    let now = sim.now();
    set_assigned(&mut sim, assigned, agent, now, 0);
    report(&mut sim, RADIATOR, SimTime::at(1, 10, 0));
    sim.drain_maintenance_events();
    assert!(sim.despawn_agent(agent));
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty(), "{jobs:?}");
    assert_eq!(
        jobs.rebuilt_indexes(),
        (jobs.by_agent.clone(), jobs.by_object.clone())
    );
    assert_eq!(jobs.committed(&owner()), Money::ZERO);
    assert_eq!(jobs.counters.gave_up, 2);
    let retry = next_day_0400(now);
    for object in [FAUCET, RADIATOR] {
        let d = sim.defects().open_at(object).unwrap();
        assert_eq!((d.job, d.retry_at), (None, Some(retry)), "{d:?}");
    }
    let kinds = events(&mut sim);
    for id in [assigned, queued] {
        assert!(
            kinds.contains(&MaintenanceEventKind::GaveUp {
                job: id,
                attempts: 0
            }),
            "{kinds:?}"
        );
    }
    // Issue #221: An der Frist geht der Auftrag an den auswärtigen Betrieb,
    // teurer und frühestens nach zwei Tagen.
    sim.run_until(SimTime::at(1, 10, 0) + 1, true);
    let job = sim.craft_jobs().for_object(RADIATOR).unwrap().clone();
    assert_eq!(job.status, JobStatus::Queued);
    assert_eq!(job.quoted_start, SimTime::at(3, 10, 0));
    // (35 € + 45 min zu 48 €) mal 1,5, dazu 8 € Material.
    assert_eq!(job.price.total(), Money::from_cents(11_450));
    let before = balance(&sim, &owner());
    sim.drain_maintenance_events();
    // Beginn plus 45 Minuten Arbeit, ohne dass jemand kommt.
    sim.run_until(SimTime::at(3, 10, 44), true);
    assert!(sim.defects().open_at(RADIATOR).is_some());
    sim.run_until(SimTime::at(3, 10, 45) + 1, true);
    assert!(sim.defects().open_at(RADIATOR).is_none());
    assert!(sim.craft_jobs().for_object(RADIATOR).is_none());
    assert_eq!(sim.craft_jobs().counters.done, 1);
    assert_eq!(balance(&sim, &owner()), before - job.price.total());
    let entity = sim.world().resource::<ObjectIndex>().0[&RADIATOR];
    let state = sim.world().get::<ObjectState>(entity).unwrap();
    assert!(!crate::household::is_broken(state));
    assert_eq!(state.condition(), 75);
    assert!(
        events(&mut sim).contains(&MaintenanceEventKind::RepairedFromOutside {
            job: job.id,
            object: RADIATOR,
            condition: 75,
        })
    );
}

/// Issue #221: Jeder reparierbare Typ hat eine Reparatur, die der auswärtige
/// Betrieb übernehmen kann.
#[test]
fn every_priced_type_can_be_repaired_from_outside() {
    let reg = content();
    let mut sim = craft_world(&craft_registry(&["craftsman"]), 1);
    let living = place(&sim, "apt_1_living");
    for (nr, type_id) in (700..).zip(reg.balance.maintenance.repairs.keys()) {
        let object = ObjectId(nr);
        sim.spawn_object(object, type_id, living).unwrap();
        assert!(sim.fail_object_for_test(object), "{type_id}");
        let condition = crate::objects::repair_from_outside(sim.world_mut(), object);
        assert_eq!(condition, Some(75), "{type_id}");
        let entity = sim.world().resource::<ObjectIndex>().0[&object];
        let state = sim.world().get::<ObjectState>(entity).unwrap();
        assert!(!crate::household::is_broken(state), "{type_id}");
    }
}

/// Review rv2 (Kritik 2 W1, 6.3): Mit zugeteiltem Auftrag fällt die
/// Bereitschaft aus der Wahl, `craft.job` steht mit positivem Score; ohne
/// Auftrag steht die Bereitschaft zur Wahl. Bei der nächsten Aktionswahl
/// beginnt `craft.job`.
#[test]
fn assigned_job_drops_standby_from_choice() {
    for seed in 1..=4 {
        let mut sim = craft_fixture(seed);
        let agent = craftsman(&sim);
        sim.run_until(SimTime::at(0, 9, 0), true);
        let shop = place(&sim, "craft_shop");
        assert!(sim.park_agent_for_test(agent, shop, SimTime::at(0, 9, 10)));
        let standby = |sim: &SimWorld, c: &crate::ai::CandidateScore| {
            sim.world()
                .resource::<crate::objects::ObjectCatalog>()
                .interactions
                .get(&c.interaction_id)
                .is_some_and(|i| i.tags.iter().any(|t| t == STANDBY_TAG))
        };
        let before = crate::ai::candidates_for_test(sim.world(), agent);
        assert!(
            before.iter().any(|c| standby(&sim, c)),
            "Seed {seed}: ohne Auftrag steht die Bereitschaft zur Wahl"
        );
        sim.fail_object_for_test(FAUCET);
        let id = order(&mut sim, FAUCET).unwrap();
        let now = sim.now();
        set_assigned(&mut sim, id, agent, now, 0);
        let after = crate::ai::candidates_for_test(sim.world(), agent);
        assert!(
            after
                .iter()
                .any(|c| c.task_id == CRAFT_JOB_TASK && c.total > 0.0),
            "Seed {seed}: {after:?}"
        );
        assert!(
            !after.iter().any(|c| standby(&sim, c)),
            "Seed {seed}: Bereitschaft trotz Auftrag"
        );
        run_checked(&mut sim, SimTime::at(0, 10, 0), |s| {
            status(s, id) != Some(JobStatus::Assigned { agent, at: now })
        });
        assert!(
            matches!(status(&sim, id), Some(JobStatus::Underway { agent: a, .. }) if a == agent),
            "Seed {seed}: {:?}",
            status(&sim, id)
        );
    }
}

/// Review rv2: Ein Defekt an einem Typ ohne Reparatur (Toilette, kein
/// Preis) bleibt offen; die Eigentümer-Regel vergibt nicht und verschiebt
/// nicht (die Ladeprüfung lässt solche Startausfälle nicht zu).
#[test]
fn defect_without_repair_is_not_ordered() {
    const TOILET: ObjectId = ObjectId(53);
    let reg = craft_registry(&["craftsman"]);
    let mut sim = SimWorld::new(1, &reg);
    let bath = place(&sim, "apt_1_bath");
    sim.spawn_object(TOILET, "toilet", bath).unwrap();
    sim.spawn_object(BENCH, "craft_bench", place(&sim, "craft_shop"))
        .unwrap();
    sim.populate_district(&reg, "ai_test").unwrap();
    sim.run_until(SimTime::at(0, 8, 0), true);
    assert!(sim.fail_object_for_test(TOILET));
    report(&mut sim, TOILET, SimTime::at(0, 9, 0));
    sim.run_until(SimTime::at(1, 9, 0), true);
    let d = sim.defects().open_at(TOILET).expect("bleibt offen").clone();
    assert!(d.owner.is_some(), "Eigentümer-Regel zuständig");
    assert_eq!((d.job, d.retry_at), (None, None));
    assert!(sim.craft_jobs().active.is_empty());
    assert!(
        !events(&mut sim)
            .iter()
            .any(|k| matches!(k, MaintenanceEventKind::Deferred { .. }))
    );
}

/// Review rv2 (B1, Schritte 3–5): Außerhalb des Rasters vergibt
/// `maintenance_tick` nicht und lässt keine Zuteilung ablaufen; auf dem
/// Raster schon.
#[test]
fn maintenance_tick_steps_only_on_grid() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 8, 0), true);
    let shop = place(&sim, "craft_shop");
    assert!(sim.park_agent_for_test(agent, shop, SimTime::at(0, 12, 0)));
    sim.fail_object_for_test(FAUCET);
    report(&mut sim, FAUCET, SimTime::at(0, 8, 0));
    set_now(&mut sim, SimTime::at(0, 8, 0) + 1);
    crate::maintenance::maintenance_tick(sim.world_mut());
    assert!(sim.craft_jobs().active.is_empty(), "Frist außerhalb");
    let grid = SimTime::at(0, 8, 5);
    set_now(&mut sim, grid);
    crate::maintenance::maintenance_tick(sim.world_mut());
    let id = sim.craft_jobs().for_object(FAUCET).expect("vergeben").id;
    assert_eq!(
        status(&sim, id),
        Some(JobStatus::Assigned { agent, at: grid })
    );
    // Zeitgrenze abgelaufen, aber außerhalb des Rasters: bleibt zugeteilt.
    let timeout = sim.world().resource::<CraftCatalog>().assign_timeout_ticks;
    let due = grid + timeout;
    assert!(due.is_aligned(SimTime::NEEDS_PERIOD));
    set_now(&mut sim, due + 1);
    crate::maintenance::maintenance_tick(sim.world_mut());
    assert_eq!(
        status(&sim, id),
        Some(JobStatus::Assigned { agent, at: grid })
    );
    set_now(&mut sim, due + SimTime::NEEDS_PERIOD);
    crate::maintenance::maintenance_tick(sim.world_mut());
    assert_eq!(sim.craft_jobs().active[&id].attempts, 1);
}

/// 13.2 `never_startable_job_gives_up_after_timeouts` (I1, 7.3): Ohne
/// Werkbank beginnt `craft.job` nie. Die Zuteilung läuft über die
/// Zeitgrenze ab, nach `max_attempts` gibt der Betrieb auf, und die
/// Eigentümer-Regel vergibt um 04:00 am Folgetag neu. Ereignissprung und
/// voller Lauf stimmen stündlich überein (Hash, Zähler, Ereignisse,
/// Indizes).
#[test]
fn never_startable_job_gives_up_and_fast_matches_full() {
    let run = |fast: bool| {
        let reg = craft_registry(&["craftsman"]);
        let mut sim = SimWorld::new(5, &reg);
        sim.spawn_object(FAUCET, "faucet", place(&sim, "apt_1_bath"))
            .unwrap();
        sim.spawn_object(RADIATOR, "radiator", place(&sim, "apt_1_living"))
            .unwrap();
        sim.populate_district(&reg, "ai_test").unwrap();
        sim.run_until(SimTime::at(0, 6, 0), fast);
        sim.fail_object_for_test(RADIATOR);
        order(&mut sim, RADIATOR).unwrap();
        report(&mut sim, RADIATOR, SimTime::at(0, 6, 5));
        let mut snaps = Vec::new();
        let mut t = SimTime::at(0, 7, 0);
        while t <= SimTime::at(2, 6, 0) {
            sim.run_until(t, fast);
            let jobs = sim.craft_jobs();
            assert_eq!(
                jobs.rebuilt_indexes(),
                (jobs.by_agent.clone(), jobs.by_object.clone())
            );
            let counters = jobs.counters.clone();
            snaps.push((
                t,
                sim.state_hash(),
                counters,
                sim.defects().counters.clone(),
            ));
            t = t + SimTime::TICKS_PER_HOUR;
        }
        (snaps, sim.drain_maintenance_events())
    };
    let fast = run(true);
    let counters = &fast.0.last().unwrap().2;
    assert_eq!(counters.done, 0, "{counters:?}");
    assert!(counters.gave_up >= 1, "{counters:?}");
    assert!(counters.ordered >= 2, "{counters:?}");
    assert!(
        fast.1.iter().any(|e| matches!(
            e.kind,
            MaintenanceEventKind::Requeued {
                cause: RequeueCause::Timeout,
                ..
            }
        )),
        "Ablauf über die Zeitgrenze"
    );
    let full = run(false);
    for (a, b) in fast.0.iter().zip(full.0.iter()) {
        assert_eq!(a, b, "Abweichung bei {:?}", a.0);
    }
    assert_eq!(fast.1, full.1);
}

/// Vorbereiten und Abschluss (`craft.prepare`, `craft.report`) sind nur
/// Schritte von `craft.job` (Content ohne Werbung): Als eigene Kandidaten
/// bleiben sie mit und ohne Auftrag bei Score höchstens 0, `craft.job` und die
/// Bereitschaft stehen darüber. Über eine Schicht ohne Auftrag beginnt der
/// Handwerker keinen der beiden als eigenen Task.
#[test]
fn prepare_and_report_are_never_chosen_alone() {
    const STEPS: [&str; 2] = ["craft.prepare", "craft.report"];
    let alone = |c: &crate::ai::CandidateScore| STEPS.contains(&c.task_id.as_str());
    for seed in 1..=4 {
        let mut sim = craft_fixture(seed);
        let agent = craftsman(&sim);
        sim.run_until(SimTime::at(0, 9, 0), true);
        let shop = place(&sim, "craft_shop");
        assert!(sim.park_agent_for_test(agent, shop, SimTime::at(0, 9, 10)));
        let before = crate::ai::candidates_for_test(sim.world(), agent);
        assert!(
            before.iter().any(|c| c.total > 0.0),
            "Seed {seed}: Bereitschaft wählbar"
        );
        for c in before.iter().filter(|c| alone(c)) {
            assert!(c.total <= 0.0, "Seed {seed} ohne Auftrag: {c:?}");
        }
        sim.fail_object_for_test(FAUCET);
        let id = order(&mut sim, FAUCET).unwrap();
        let now = sim.now();
        set_assigned(&mut sim, id, agent, now, 0);
        let after = crate::ai::candidates_for_test(sim.world(), agent);
        assert!(
            after
                .iter()
                .any(|c| c.task_id == CRAFT_JOB_TASK && c.total > 0.0),
            "Seed {seed}: {after:?}"
        );
        for c in after.iter().filter(|c| alone(c)) {
            assert!(c.total <= 0.0, "Seed {seed} mit Auftrag: {c:?}");
        }
    }
    // Eine ganze Schicht ohne Auftrag: nur Bereitschaft, nie ein Schritt
    // allein.
    for seed in 1..=4 {
        let mut sim = craft_fixture(seed);
        let agent = craftsman(&sim);
        sim.run_until(SimTime::at(0, 17, 0), true);
        let started: std::collections::BTreeSet<String> = sim
            .drain_task_events()
            .into_iter()
            .filter(|e| {
                e.agent == agent
                    && matches!(e.kind, crate::execution::TaskEventKind::Started { .. })
            })
            .map(|e| e.task_id)
            .collect();
        assert!(
            started.contains("craft.standby"),
            "Seed {seed}: {started:?}"
        );
        for step in STEPS {
            assert!(!started.contains(step), "Seed {seed}: {started:?}");
        }
    }
}

// ---------------------------------------------------------------------------
// Tests aus der Lückenliste von 2.8a (Testplan 13.1/13.2)
// ---------------------------------------------------------------------------

/// Läuft Tick für Tick (voller Lauf) bis `end` oder bis `done` gilt; prüft
/// nach jedem Tick die Invariante in beide Richtungen: `Underway` ⇒ der
/// Handwerker hat `craft.job`; ein laufender `craft.job` vor dem Abschluss
/// (`craft.report`, Schritt 2) gehört zu einem Auftrag `Underway` bei ihm.
/// Nach der Reparatur gibt es keinen Auftrag mehr, der Task schließt in der
/// Werkstatt ab.
fn run_ticks_checked(sim: &mut SimWorld, end: SimTime, done: impl Fn(&SimWorld) -> bool) -> bool {
    const REPORT_STEP: u16 = 2;
    let mut seen_underway = false;
    while sim.now() < end && !done(sim) {
        sim.step();
        assert_underway_has_task(sim);
        let jobs = sim.craft_jobs();
        for (&agent, &entity) in &sim.world().resource::<AgentIndex>().0 {
            let Some(task) = sim
                .world()
                .get::<CurrentTask>(entity)
                .filter(|t| t.task_id == CRAFT_JOB_TASK)
            else {
                continue;
            };
            let underway = jobs
                .by_agent
                .get(&agent)
                .and_then(|id| jobs.active.get(id))
                .is_some_and(
                    |j| matches!(j.status, JobStatus::Underway { agent: a, .. } if a == agent),
                );
            assert!(
                underway || (task.step >= REPORT_STEP && !jobs.by_agent.contains_key(&agent)),
                "{:?}: `craft.job` in Schritt {} ohne Auftrag unterwegs: {jobs:?}",
                sim.now(),
                task.step
            );
            seen_underway |= underway;
        }
    }
    seen_underway
}

/// 13.2 `underway_always_has_craft_job` (B2, Invariante 6.4), Seeds 1–36:
/// Vom Ausfall bis zur Reparatur gilt nach jedem einzelnen Tick `Underway`
/// ⇔ laufender `craft.job` mit diesem Auftrag. Jeder Auftrag wird fertig.
#[test]
fn underway_always_has_craft_job() {
    for seed in 1..=36 {
        let mut sim = craft_fixture(seed);
        sim.run_until(SimTime::at(0, 8, 2), true);
        assert!(sim.fail_object_for_test(FAUCET));
        order(&mut sim, FAUCET).unwrap();
        let seen = run_ticks_checked(&mut sim, SimTime::at(0, 14, 0), |s| {
            s.craft_jobs().active.is_empty()
        });
        assert!(seen, "Seed {seed}: nie unterwegs");
        assert_eq!(sim.craft_jobs().counters.done, 1, "Seed {seed}");
    }
}

/// Welt mit einem Auftrag `Underway` beim Handwerker, der keinen Task hat
/// (geparkt in der Werkstatt): Verstoß gegen die Invariante 6.4.
fn underway_without_task(seed: u64) -> (SimWorld, JobId, AgentId) {
    let mut sim = craft_fixture(seed);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let shop = place(&sim, "craft_shop");
    assert!(sim.park_agent_for_test(agent, shop, SimTime::at(0, 23, 0)));
    assert!(sim.fail_object_for_test(FAUCET));
    let id = order(&mut sim, FAUCET).unwrap();
    set_underway(&mut sim, id, agent);
    assert!(
        sim.world()
            .get::<CurrentTask>(entity_of(&sim, agent))
            .is_none()
    );
    (sim, id, agent)
}

/// 13.2 `underway_always_has_craft_job`, Prüfpfad im Debug-Build: Ein
/// Verstoß löst in `maintenance_tick` (Schritt 3) das `debug_assert!` aus.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "unterwegs ohne `craft.job`")]
fn underway_without_craft_job_asserts_in_debug() {
    let (mut sim, ..) = underway_without_task(1);
    set_now(&mut sim, SimTime::at(0, 9, 5));
    crate::maintenance::maintenance_tick(sim.world_mut());
}

/// 13.2 `underway_always_has_craft_job`, Release-Pfad (`RequeueCause::
/// Invariant`): Der Auftrag geht ohne Versuch und ohne Zähler
/// `requeued` zurück in die Schlange; die Zuteilung im selben Schritt gibt
/// ihn dem Handwerker neu. Läuft nur mit `cargo test --release`.
#[cfg(not(debug_assertions))]
#[test]
fn underway_without_craft_job_requeues_in_release() {
    let (mut sim, id, agent) = underway_without_task(1);
    let grid = SimTime::at(0, 9, 5);
    set_now(&mut sim, grid);
    crate::maintenance::maintenance_tick(sim.world_mut());
    assert!(events(&mut sim).contains(&MaintenanceEventKind::Requeued {
        job: id,
        cause: RequeueCause::Invariant,
    }));
    let jobs = sim.craft_jobs();
    let job = &jobs.active[&id];
    assert_eq!(job.attempts, 0);
    assert_eq!(jobs.counters.requeued, 0);
    assert_eq!(job.status, JobStatus::Assigned { agent, at: grid });
    assert_eq!(
        jobs.rebuilt_indexes(),
        (jobs.by_agent.clone(), jobs.by_object.clone())
    );
}

/// 13.2 `start_failure_after_assignment_keeps_assigned` (B2, 6.4): Scheitert
/// der Start von `craft.job`, bleibt der Auftrag `Assigned`, ohne Versuch,
/// ohne Malus, ohne `Underway`.
///
/// 1. Über die Aktionswahl: Zwei Handwerker wachen im selben Tick in der
///    Werkstatt auf. Der mit der kleineren `AgentId` wählt die Bereitschaft
///    an der Werkbank, der mit dem Auftrag `craft.job`, dessen erster Schritt
///    denselben Slot braucht. Er verliert den Slot (`SlotTaken`, Zweig
///    `Claim::SlotLost` in `apply_pick`).
/// 2. Gescheitertes `begin_task` (`begun == false`): Nach der Bewertung
///    belegt ein anderer den Slot der Werkbank; danach ruft der Test den
///    Haken `on_task_started`, wie `apply_pick` ihn ohne seine Wache riefe.
#[test]
fn start_failure_after_assignment_keeps_assigned() {
    use crate::ai::{DecisionOutcome, DecisionTrigger};
    use crate::scheduler::{SimLod, WakeQueue};
    let reg = craft_registry(&["craftsman", "craftsman"]);
    for seed in 1..=4 {
        let mut sim = craft_world(&reg, seed);
        sim.set_decision_logging(true);
        let staff = sim
            .world()
            .resource::<CraftCatalog>()
            .staff_of("ai_test")
            .to_vec();
        let (standby, assigned) = (staff[0], staff[1]);
        assert!(standby < assigned);
        let shop = place(&sim, "craft_shop");
        sim.run_until(SimTime::at(0, 9, 0), true);
        for &a in &staff {
            assert!(sim.park_agent_for_test(a, shop, SimTime::at(0, 23, 0)));
        }
        assert!(sim.fail_object_for_test(FAUCET));
        let id = order(&mut sim, FAUCET).unwrap();
        let at = sim.now();
        set_assigned(&mut sim, id, assigned, at, 0);
        let t = at + 1;
        sim.run_until(t, true);
        for &a in &staff {
            let e = entity_of(&sim, a);
            crate::test_support::set_needs(&mut sim, e, &[]);
            sim.world_mut().get_mut::<SimLod>(e).unwrap().next_wake = t;
            sim.world_mut().resource_mut::<WakeQueue>().schedule(a, t);
        }
        sim.step();
        let task_of = |sim: &SimWorld, a: AgentId| {
            sim.world()
                .get::<CurrentTask>(entity_of(sim, a))
                .map(|t| t.task_id.clone())
        };
        assert_eq!(
            task_of(&sim, standby).as_deref(),
            Some("craft.standby"),
            "Seed {seed}"
        );
        let entity = entity_of(&sim, assigned);
        let log = sim.decision_log(entity).unwrap();
        let last = log.latest().unwrap();
        assert_eq!(last.at, t, "Seed {seed}");
        assert_eq!(
            last.chosen_candidate().map(|c| c.task_id.as_str()),
            Some(CRAFT_JOB_TASK),
            "Seed {seed}"
        );
        assert_eq!(last.outcome, DecisionOutcome::SlotTaken, "Seed {seed}");
        assert_eq!(log.next_trigger, DecisionTrigger::SlotTaken);
        assert_eq!(task_of(&sim, assigned), None, "Seed {seed}");
        assert_still_assigned(&mut sim, id, assigned, at);
    }

    // 2. `begin_task` scheitert vor dem ersten Schritt.
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let shop = place(&sim, "craft_shop");
    assert!(sim.park_agent_for_test(agent, shop, SimTime::at(0, 23, 0)));
    assert!(sim.fail_object_for_test(FAUCET));
    let id = order(&mut sim, FAUCET).unwrap();
    let at = sim.now();
    set_assigned(&mut sim, id, agent, at, 0);
    let c = crate::ai::candidates_for_test(sim.world(), agent)
        .into_iter()
        .find(|c| c.task_id == CRAFT_JOB_TASK)
        .expect("`craft.job` ist Kandidat");
    // Ein anderer belegt den Slot der Werkbank nach der Bewertung.
    let other = sim.spawn_agent(AgentId(9));
    let bench = sim.world().resource::<ObjectIndex>().0[&BENCH];
    sim.start_interaction(
        other,
        bench,
        "craft.standby",
        crate::objects::InteractionContext::npc(true, false),
    )
    .unwrap();
    let entity = entity_of(&sim, agent);
    let access = crate::ai::agent_access(sim.world(), entity);
    let choice = crate::execution::TaskChoice {
        task_id: c.task_id.clone(),
        bindings: c.bindings.clone(),
        first_target: None,
    };
    let outcome = crate::execution::begin_task(sim.world_mut(), agent, entity, choice, &access);
    assert!(
        matches!(
            outcome,
            crate::execution::BeginOutcome::SlotTaken | crate::execution::BeginOutcome::Aborted(_)
        ),
        "Start gescheitert"
    );
    assert!(sim.world().get::<CurrentTask>(entity).is_none());
    crate::craft::on_task_started(sim.world_mut(), agent, entity, at);
    assert_still_assigned(&mut sim, id, agent, at);
}

/// Auftrag `id` weiter `Assigned` bei `agent` seit `at`: kein Versuch, kein
/// Malus auf `craft.job`, kein `Underway`, nichts zurückgestellt.
fn assert_still_assigned(sim: &mut SimWorld, id: JobId, agent: AgentId, at: SimTime) {
    let now = sim.now();
    let jobs = sim.craft_jobs();
    assert_eq!(status(sim, id), Some(JobStatus::Assigned { agent, at }));
    assert_eq!(jobs.active[&id].attempts, 0);
    assert_eq!(jobs.by_agent.get(&agent), Some(&id));
    assert_eq!(jobs.counters.requeued + jobs.counters.assign_expired, 0);
    let penalties = sim
        .world()
        .get::<crate::tasks::TaskPenalties>(entity_of(sim, agent));
    assert!(!penalties.is_some_and(|p| p.active(CRAFT_JOB_TASK, now)));
    assert!(!events(sim).iter().any(|k| matches!(
        k,
        MaintenanceEventKind::Underway { .. } | MaintenanceEventKind::Requeued { .. }
    )));
}

/// 13.1 Nr. 7, Rest (6.3): Zwei Aufträge im selben Tick bei einem
/// Handwerker. Der zweite wird erst nach der Reparatur des ersten zugeteilt;
/// nie sind zwei Aufträge zugleich zugeteilt oder unterwegs. Beide werden
/// fertig.
#[test]
fn second_job_assigned_after_first_repaired() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 8, 2), true);
    assert!(sim.fail_object_for_test(FAUCET));
    assert!(sim.fail_object_for_test(RADIATOR));
    let first = order(&mut sim, FAUCET).unwrap();
    let second = order(&mut sim, RADIATOR).unwrap();
    let mut t = sim.now();
    while t < SimTime::at(0, 16, 0) && !sim.craft_jobs().active.is_empty() {
        t = t + SimTime::TICKS_PER_MINUTE;
        sim.run_until(t, true);
        assert_underway_has_task(&sim);
        let busy = sim
            .craft_jobs()
            .active
            .values()
            .filter(|j| j.status != JobStatus::Queued)
            .count();
        assert!(busy <= 1, "{:?}", sim.craft_jobs());
    }
    assert_eq!(sim.craft_jobs().counters.done, 2);
    let kinds = events(&mut sim);
    let pos = |pred: &dyn Fn(&MaintenanceEventKind) -> bool| kinds.iter().position(pred).unwrap();
    let assigned = |id: JobId| pos(&|k| *k == MaintenanceEventKind::Assigned { job: id, agent });
    let repaired = |id: JobId| {
        pos(&|k| matches!(k, MaintenanceEventKind::Repaired { job: Some(j), .. } if *j == id))
    };
    assert!(assigned(first) < repaired(first), "{kinds:?}");
    assert!(repaired(first) < assigned(second), "{kinds:?}");
    assert!(assigned(second) < repaired(second), "{kinds:?}");
}

/// 13.1 Nr. 2b, Rest (`repair_restores_use_and_condition_within_bounds`):
/// Je Typ mit Reparatur (Hahn, Heizkörper, Herd, Bett) nach dem Ausfall
/// gesperrt, nach der Reparatur durch den Handwerker wieder nutzbar, Zustand
/// 55–95. Nutzung: Trinken, Kochen (scheitert nur noch an der Zutat),
/// Schlafen; der Heizkörper heizt wieder.
#[test]
fn repair_restores_use_per_type() {
    use crate::objects::{InteractionContext, InteractionError};
    use city_core::rules::Condition;
    const STOVE: ObjectId = ObjectId(60);
    const BED: ObjectId = ObjectId(61);
    let blocked = || InteractionError::ConditionFailed(Condition::NotObjectFlag("broken".into()));
    for (object, use_id) in [
        (FAUCET, Some("faucet.drink")),
        (RADIATOR, None),
        (STOVE, Some("stove.cook")),
        (BED, Some("bed.sleep")),
    ] {
        let reg = craft_registry(&["craftsman"]);
        let mut sim = SimWorld::new(1, &reg);
        let bath = place(&sim, "apt_1_bath");
        let living = place(&sim, "apt_1_living");
        sim.spawn_object(FAUCET, "faucet", bath).unwrap();
        sim.spawn_object(RADIATOR, "radiator", living).unwrap();
        sim.spawn_object(STOVE, "stove", living).unwrap();
        sim.spawn_object(BED, "bed", living).unwrap();
        sim.spawn_object(BENCH, "craft_bench", place(&sim, "craft_shop"))
            .unwrap();
        sim.populate_district(&reg, "ai_test").unwrap();
        sim.run_until(SimTime::at(0, 8, 2), true);
        assert!(sim.fail_object_for_test(object));
        let object_entity = sim.world().resource::<ObjectIndex>().0[&object];
        // Nutzer ohne Ort, nur für den Vertrag; nicht im Lauf.
        let ctx = InteractionContext::npc(true, false);
        if let Some(use_id) = use_id {
            let user = sim.spawn_agent(AgentId(9));
            assert_eq!(
                sim.start_interaction(user, object_entity, use_id, ctx),
                Err(blocked()),
                "{use_id} am kaputten Objekt"
            );
            assert!(sim.despawn_agent(AgentId(9)));
        }
        let state = |sim: &SimWorld| {
            sim.world()
                .get::<ObjectState>(object_entity)
                .unwrap()
                .clone()
        };
        assert_eq!(crate::climate::heating_target(&state(&sim)), None);
        let id = order(&mut sim, object).unwrap();
        run_checked(&mut sim, SimTime::at(0, 15, 0), |s| {
            s.craft_jobs().active.is_empty()
        });
        assert_eq!(sim.craft_jobs().counters.done, 1, "{object:?}");
        assert!(
            events(&mut sim).iter().any(
                |k| matches!(k, MaintenanceEventKind::Repaired { job: Some(j), .. } if *j == id)
            ),
            "{object:?}"
        );
        let after = state(&sim);
        assert!(!after.flag("broken"), "{object:?}");
        assert!(
            (55..=95).contains(&after.condition()),
            "{object:?}: {}",
            after.condition()
        );
        assert!(sim.defects().open_at(object).is_none());
        let user = sim.spawn_agent(AgentId(10));
        match use_id {
            Some("stove.cook") => {
                let err = sim
                    .start_interaction(user, object_entity, "stove.cook", ctx)
                    .unwrap_err();
                assert_ne!(err, blocked(), "Herd: nur die Zutat fehlt");
            }
            Some(use_id) => {
                sim.start_interaction(user, object_entity, use_id, ctx)
                    .unwrap_or_else(|e| panic!("{use_id}: {e:?}"));
            }
            None => assert!(
                crate::climate::heating_target(&after).is_some(),
                "Heizkörper heizt wieder"
            ),
        }
    }
}

/// 13.2 `gave_up_after_max_attempts` (7.3, Kritik 1 I3): Dreimal bricht
/// `craft.job` unterwegs mit `Unreachable` ab; jeder Abbruch zählt als
/// Versuch, nach dem dritten gibt der Betrieb auf. Der Mangel bleibt offen,
/// die Eigentümer-Regel vergibt um 04:00 am Folgetag neu.
#[test]
fn gave_up_after_max_attempts_unreachable() {
    let mut sim = craft_fixture(1);
    let agent = craftsman(&sim);
    sim.run_until(SimTime::at(0, 8, 2), true);
    assert!(sim.fail_object_for_test(FAUCET));
    let id = order(&mut sim, FAUCET).unwrap();
    let max = sim.world().resource::<CraftCatalog>().max_attempts;
    assert_eq!(max, 3);
    for attempt in 1..=max {
        run_checked(&mut sim, SimTime::at(0, 15, 0), |s| {
            matches!(status(s, id), Some(JobStatus::Underway { .. }))
        });
        assert!(
            matches!(status(&sim, id), Some(JobStatus::Underway { agent: a, .. }) if a == agent),
            "Versuch {attempt}: {:?}",
            status(&sim, id)
        );
        let entity = entity_of(&sim, agent);
        let task = sim.world().get::<CurrentTask>(entity).cloned().unwrap();
        crate::execution::abort_task(
            sim.world_mut(),
            agent,
            entity,
            &task,
            AbortReason::Unreachable,
        );
        let jobs = sim.craft_jobs();
        assert_eq!(jobs.counters.requeued_unreachable, u64::from(attempt));
        if attempt < max {
            assert_eq!(status(&sim, id), Some(JobStatus::Queued));
            assert_eq!(jobs.active[&id].attempts, attempt);
        }
    }
    let now = sim.now();
    let jobs = sim.craft_jobs();
    assert!(jobs.active.is_empty(), "{jobs:?}");
    assert_eq!(jobs.counters.gave_up, 1);
    assert_eq!(jobs.counters.requeued, u64::from(max));
    assert!(events(&mut sim).contains(&MaintenanceEventKind::GaveUp {
        job: id,
        attempts: max,
    }));
    let d = sim.defects().open_at(FAUCET).expect("Mangel bleibt offen");
    assert_eq!(d.job, None);
    assert_eq!(d.retry_at, Some(SimTime::at(now.day() + 1, 4, 0)));
    assert!(
        sim.world()
            .get::<ObjectState>(sim.world().resource::<ObjectIndex>().0[&FAUCET])
            .unwrap()
            .flag("broken")
    );
}

/// 13.2 `item_conservation_with_equipment` (6.5): Werkzeug und Ersatzteil
/// entstehen nur als Ausrüstung. Nach zwei Reparaturen und dem Nachfüllen
/// am Folgetag gilt je Ware `Created(Equipment) = Consumed + Bestand`, die
/// Erhaltungslücke ist 0 und die Welt-Invarianten halten.
#[test]
fn item_conservation_with_equipment() {
    let mut sim = craft_fixture(1);
    let equipment = sim.world().resource::<CraftCatalog>().equipment.clone();
    assert_eq!(equipment, ["spare_parts", "tools"]);
    sim.run_until(SimTime::at(0, 8, 2), true);
    assert!(sim.fail_object_for_test(FAUCET));
    order(&mut sim, FAUCET).unwrap();
    run_checked(&mut sim, SimTime::at(0, 14, 0), |s| {
        s.craft_jobs().active.is_empty()
    });
    sim.run_until(SimTime::at(1, 8, 2), true);
    assert!(sim.fail_object_for_test(RADIATOR));
    order(&mut sim, RADIATOR).unwrap();
    run_checked(&mut sim, SimTime::at(1, 14, 0), |s| {
        s.craft_jobs().active.is_empty()
    });
    assert_eq!(sim.craft_jobs().counters.done, 2);
    let items = sim.world().resource::<Items>();
    let c = items.counters();
    for good in &equipment {
        let created =
            |reason: CreateReason| c.created.get(&(good.clone(), reason)).copied().unwrap_or(0);
        let other: u64 = c
            .created
            .iter()
            .filter(|((g, r), _)| g == good && *r != CreateReason::Equipment)
            .map(|(_, n)| n)
            .sum();
        assert_eq!(other, 0, "{good}: nur als Ausrüstung");
        let stock: u64 = items
            .iter()
            .filter(|(_, i)| &i.good == good)
            .map(|(_, i)| u64::from(i.qty))
            .sum();
        let consumed = c.consumed.get(good).copied().unwrap_or(0);
        assert_eq!(
            created(CreateReason::Equipment),
            consumed + stock,
            "{good}: erzeugt {}, verbraucht {consumed}, Bestand {stock}",
            created(CreateReason::Equipment)
        );
        assert_eq!(items.conservation_gap(good), 0, "{good}");
    }
    // Zwei Teile verbraucht und nachgefüllt; das Werkzeug bleibt.
    assert_eq!(c.consumed.get("spare_parts"), Some(&2));
    assert!(c.created[&("spare_parts".to_owned(), CreateReason::Equipment)] >= 2);
    assert_eq!(c.created[&("tools".to_owned(), CreateReason::Equipment)], 1);
    assert!(crate::goods::world_invariant_violations(sim.world()).is_empty());
}

/// Neubau von `CraftCatalog::staff` aus dem Zustand: Agenten mit der Rolle
/// der Handwerker nach dem Viertel ihres Haushalts, aufsteigend.
fn rebuilt_staff(sim: &SimWorld) -> BTreeMap<String, Vec<AgentId>> {
    let world = sim.world();
    let role = &world.resource::<CraftCatalog>().role;
    let households = &world.resource::<crate::population::Households>().0;
    let mut out: BTreeMap<String, Vec<AgentId>> = BTreeMap::new();
    for (&id, &e) in &world.resource::<AgentIndex>().0 {
        if !world
            .get::<crate::day_plan::Role>(e)
            .is_some_and(|r| &r.role_id == role)
        {
            continue;
        }
        let district = world
            .get::<crate::population::HouseholdMember>(e)
            .and_then(|m| households.get(&m.0))
            .map(|h| h.district.clone())
            .expect("Handwerker mit Haushalt");
        out.entry(district).or_default().push(id);
    }
    out
}

/// 13.2 `indexes_match_rebuild` (M7) für das Personal des Betriebs:
/// `CraftCatalog::staff` gleich dem Neubau aus Rollen und Haushalten nach dem
/// Bevölkern, nach jedem Tag mit Aufträgen und nach jedem Wegzug.
#[test]
fn craft_staff_matches_rebuild() {
    let reg = craft_registry(&["craftsman", "craftsman"]);
    let mut sim = craft_world(&reg, 2);
    let staff = |sim: &SimWorld| sim.world().resource::<CraftCatalog>().staff.clone();
    assert_eq!(staff(&sim).get("ai_test").map(Vec::len), Some(2));
    assert_eq!(staff(&sim), rebuilt_staff(&sim));
    sim.run_until(SimTime::at(0, 8, 2), true);
    assert!(sim.fail_object_for_test(FAUCET));
    order(&mut sim, FAUCET).unwrap();
    for day in 1..=2 {
        sim.run_until(SimTime::at(day, 0, 0), true);
        assert_eq!(staff(&sim), rebuilt_staff(&sim), "Tag {day}");
    }
    assert_eq!(sim.craft_jobs().counters.done, 1);
    let ids = staff(&sim)["ai_test"].clone();
    assert!(sim.despawn_agent(ids[1]));
    assert_eq!(staff(&sim), rebuilt_staff(&sim));
    assert_eq!(staff(&sim)["ai_test"], [ids[0]]);
    assert!(sim.despawn_agent(ids[0]));
    assert_eq!(staff(&sim), rebuilt_staff(&sim));
    assert!(staff(&sim).is_empty());
}

// ---------------------------------------------------------------------------
// Handwerker in `mini` (Commit 6a)
// ---------------------------------------------------------------------------

/// 13.2 `craft_job_chosen_at_next_decision_after_assignment` (W1), Seeds
/// 1–36 im echten Viertel: Der Hahn in `a_flat_1` fällt Montag 09:00 aus,
/// der Vermieter vergibt sofort. Die Zuteilung kommt über das Raster an den
/// Handwerker in der Bereitschaft. Seine nächste Aktionswahl danach wählt
/// `craft.job`, nicht `craft.standby`, und dazwischen beginnt keine weitere
/// Bereitschaft.
#[test]
fn craft_job_chosen_at_next_decision_after_assignment() {
    let reg = content();
    let faucet = crate::population::object_id("mini", "a_flat_1_faucet");
    let check = |seed: u64| {
        let mut sim = SimWorld::new(seed, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        let agent = sim.world().resource::<CraftCatalog>().staff_of("mini")[0];
        let entity = entity_of(&sim, agent);
        sim.run_until(SimTime::at(0, 9, 0), true);
        assert!(
            matches!(
                sim.world()
                    .get::<CurrentTask>(entity)
                    .map(|t| t.task_id.as_str()),
                Some("craft.standby")
            ),
            "Seed {seed}: Montag 09:00 in der Bereitschaft"
        );
        sim.set_decision_logging(true);
        assert!(sim.fail_object_for_test(faucet));
        let now = sim.now();
        let id = place_order(
            sim.world_mut(),
            OrderRequest {
                object: faucet,
                payer: AccountId::owner("mini", "landlord_a"),
                origin: JobOrigin::OwnerPolicy,
                defect: None,
            },
            now,
        )
        .unwrap();
        // Bis zur Zuteilung (auf dem Raster).
        let mut assigned_at = None;
        while assigned_at.is_none() && sim.now() < SimTime::at(0, 11, 0) {
            sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
            assigned_at = sim
                .drain_maintenance_events()
                .into_iter()
                .find_map(|e| match e.kind {
                    MaintenanceEventKind::Assigned { job, agent: a } if job == id => {
                        assert_eq!(a, agent, "Seed {seed}");
                        Some(e.at)
                    }
                    _ => None,
                });
        }
        let assigned_at = assigned_at.unwrap_or_else(|| panic!("Seed {seed}: nicht zugeteilt"));
        assert!(assigned_at.is_aligned(SimTime::NEEDS_PERIOD), "Seed {seed}");
        // Bis zur ersten Aktionswahl nach der Zuteilung. Die Aktionswahl läuft
        // im Tick vor `maintenance_tick` (`SimSet::Decide` vor `Periodic`);
        // eine Wahl im Tick der Zuteilung zählt also zu davor.
        let mut standby_started = false;
        let first = loop {
            standby_started |= sim.drain_task_events().iter().any(|e| {
                e.agent == agent
                    && e.at > assigned_at
                    && e.task_id == "craft.standby"
                    && matches!(e.kind, crate::execution::TaskEventKind::Started { .. })
            });
            let found = sim
                .decision_log(entity)
                .and_then(|log| log.entries.iter().find(|d| d.at > assigned_at).cloned());
            if found.is_some() || sim.now() >= assigned_at + 2 * SimTime::TICKS_PER_HOUR {
                break found;
            }
            sim.run_until(sim.now() + SimTime::TICKS_PER_MINUTE, true);
        };
        let first = first.unwrap_or_else(|| panic!("Seed {seed}: keine Aktionswahl"));
        assert_eq!(
            first.chosen_candidate().map(|c| c.task_id.as_str()),
            Some(CRAFT_JOB_TASK),
            "Seed {seed}: {first:?}"
        );
        assert!(
            !standby_started,
            "Seed {seed}: Bereitschaft vor dem Auftrag"
        );
    };
    std::thread::scope(|s| {
        let runs: Vec<_> = (1..=36)
            .map(|seed| {
                let check = &check;
                s.spawn(move || check(seed))
            })
            .collect();
        for run in runs {
            if let Err(panic) = run.join() {
                std::panic::resume_unwind(panic);
            }
        }
    });
}

/// Issue #191: Im Dienst in der Werkstatt trinkt der Handwerker dort und geht
/// dort zur Toilette, statt nach Hause zu fahren.
#[test]
fn craftsman_on_duty_uses_the_workshop_faucet_and_toilet() {
    for (need, interaction) in [("thirst", "faucet.drink"), ("bladder", "toilet.use")] {
        let reg = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
            .unwrap();
        let mut sim = SimWorld::new(1, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        // Dienstag vormittags, ohne Aufträge: Bereitschaft in der Werkstatt.
        sim.run_until(SimTime::at(1, 10, 0), true);
        let shop = reg.place_id("mini", "craft_shop").unwrap();
        let world = sim.world();
        let (id, entity) = world
            .resource::<AgentIndex>()
            .0
            .iter()
            .map(|(&id, &e)| (id, e))
            .find(|&(_, e)| {
                world
                    .get::<crate::day_plan::Role>(e)
                    .is_some_and(|r| r.role_id == "craftsman")
            })
            .unwrap();
        assert_eq!(
            world.get::<crate::ai::Location>(entity).unwrap().place,
            shop
        );
        crate::test_support::set_needs(&mut sim, entity, &[(need, 15.0)]);
        sim.drain_task_events();
        sim.run_until(SimTime::at(1, 11, 0), true);
        let arrived = sim
            .drain_task_events()
            .into_iter()
            .find(|e| {
                e.agent == id
                    && e.interaction_id.as_deref() == Some(interaction)
                    && matches!(e.kind, crate::execution::TaskEventKind::Arrived { .. })
            })
            .unwrap_or_else(|| panic!("{interaction} bleibt aus"));
        let object = sim.world().resource::<ObjectIndex>().0[&arrived.object_id.unwrap()];
        let place = sim.world().get::<SmartObject>(object).unwrap().place;
        assert_eq!(place, shop, "{interaction}");
    }
}

/// `mini` mit dem Handwerker und seiner Werkstatt, Uhr ab Montag 00:00.
fn mini_craftsman(reg: &Registry, seed: u64) -> (SimWorld, AgentId, Entity, PlaceId) {
    let mut sim = SimWorld::new(seed, reg);
    sim.populate_district(reg, "mini").unwrap();
    let id = sim.world().resource::<CraftCatalog>().staff_of("mini")[0];
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let shop = reg.place_id("mini", "craft_shop").unwrap();
    (sim, id, entity, shop)
}

/// Issue #220: ein langer Dienstag wie `mini_56_tage_gebraucht`, Seed 23, Tag 36.
/// Der Handwerker beginnt die Schicht mit Hunger 18, vier Aufträge warten.
/// Mit `table: false` fehlt der Personaltisch der Werkstatt.
/// Liefert die Zeiten seines Personalessens in der Schicht, die längste Zeit
/// am Stück mit Hunger unter 10 in Minuten und die erledigten Aufträge.
fn long_hungry_day(reg: &Registry, seed: u64, table: bool) -> (Vec<SimTime>, u64, u64) {
    let (mut sim, id, entity, shop) = mini_craftsman(reg, seed);
    if !table {
        let table = crate::population::object_id("mini", "craft_staff_table");
        let mut objects = sim.world_mut().resource_mut::<ObjectsByPlace>();
        let here = objects.0.get_mut(&shop).unwrap();
        let before = here.len();
        here.retain(|&(id, _)| id != table);
        assert_eq!(here.len() + 1, before);
    }
    sim.run_until(SimTime::at(1, 7, 45), true);
    assert_eq!(
        sim.world()
            .get::<crate::ai::Location>(entity)
            .unwrap()
            .place,
        shop
    );
    crate::test_support::set_needs(&mut sim, entity, &[("hunger", 18.0)]);
    for key in ["b_flat_1", "b_flat_2", "b_flat_3", "b_flat_4"] {
        let faucet = crate::population::object_id("mini", &format!("{key}_faucet"));
        assert!(sim.fail_object_for_test(faucet));
        let now = sim.now();
        let req = OrderRequest {
            object: faucet,
            payer: AccountId::owner("mini", "landlord_b"),
            origin: JobOrigin::OwnerPolicy,
            defect: None,
        };
        place_order(sim.world_mut(), req, now).unwrap();
    }
    sim.drain_task_events();
    let end = hard_work_block_end(sim.world(), entity, sim.now()).unwrap();
    let (mut meals, mut low, mut longest) = (Vec::new(), 0, 0);
    while sim.now() < end {
        let next = sim.now() + SimTime::TICKS_PER_MINUTE;
        sim.run_until(next, true);
        let ate = |e: &crate::execution::TaskEvent| {
            e.agent == id
                && e.interaction_id.as_deref() == Some("staff.meal")
                && matches!(e.kind, crate::execution::TaskEventKind::Arrived { .. })
        };
        meals.extend(
            sim.drain_task_events()
                .iter()
                .filter(|e| ate(e))
                .map(|e| e.at),
        );
        let hunger = sim.needs_now(entity).unwrap().values["hunger"];
        low = if hunger < 10.0 { low + 1 } else { 0 };
        longest = longest.max(low);
    }
    (meals, longest, sim.craft_jobs().counters.done)
}

/// Issue #220: Wer hungrig anfängt, isst in der Werkstatt vor dem ersten
/// Auftrag, auf jedem Seed. Ohne den Tisch liegt der Hunger länger als 120
/// Minuten unter 10.
#[test]
fn hungry_craftsman_eats_in_the_workshop_before_the_next_job() {
    let reg = content();
    for seed in 1..=6 {
        let (meals, longest, done) = long_hungry_day(&reg, seed, true);
        let first = *meals.first().expect("isst in der Schicht");
        assert!(first < SimTime::at(1, 9, 0), "Seed {seed}: {first:?}");
        assert_eq!(longest, 0, "Seed {seed}: Minuten unter 10");
        assert!(done >= 2, "Seed {seed}: {done} Aufträge");
    }
    let (meals, longest, _) = long_hungry_day(&reg, 1, false);
    assert_eq!(meals, []);
    assert!(longest > 120, "ohne Tisch nur {longest} min unter 10");
}

/// Notiz 0077: Unter der Schwelle bietet die Werkstatt keine Arbeit an, solange
/// er dort essen kann. Trinken bleibt in der Wahl. Mit 0 ist die Regel aus.
#[test]
fn meal_break_comes_before_work_below_the_threshold() {
    for (below, hunger, breaks) in [(30, 29.0, true), (30, 31.0, false), (0, 5.0, false)] {
        let mut reg = content();
        reg.balance.maintenance.craft.meal_break_below = below;
        let (mut sim, id, entity, _) = mini_craftsman(&reg, 1);
        sim.run_until(SimTime::at(1, 10, 0), true);
        crate::test_support::set_needs(&mut sim, entity, &[("hunger", hunger), ("thirst", 30.0)]);
        // Mitten in der Bereitschaft entscheidet er nicht: beenden.
        while sim.world().get::<CurrentTask>(entity).is_some() {
            let next = sim.now() + 1;
            sim.run_until(next, true);
        }
        crate::test_support::set_needs(&mut sim, entity, &[("hunger", hunger), ("thirst", 30.0)]);
        let offered = crate::ai::candidates_for_test(sim.world(), id);
        let has = |task: &str| offered.iter().any(|c| c.task_id == task);
        let case = format!("Schwelle {below}, Hunger {hunger}");
        assert!(has("staff.meal") && has("faucet.drink"), "{case}");
        assert_eq!(!has("craft.standby"), breaks, "{case}");
    }
}

/// Issue #220 (Notiz 0077): In der Freizeit fährt er nicht zum Essen in die
/// Werkstatt. In der Schicht und wenn er schon dort ist, steht es zur Wahl.
#[test]
fn workshop_meal_is_no_reason_to_drive_there_off_duty() {
    let reg = content();
    for (on_duty, at_home, offered) in [
        (false, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        let (mut sim, id, entity, shop) = mini_craftsman(&reg, 1);
        sim.run_until(SimTime::at(0, 11, 0), true);
        if !on_duty {
            crate::test_support::off_duty(&mut sim, entity);
        }
        let known = sim.world().get::<crate::ai::KnownPlaces>(entity).unwrap();
        let known = known.clone();
        let here = if at_home { known.home.unwrap() } else { shop };
        sim.world_mut()
            .entity_mut(entity)
            .remove::<(CurrentTask, crate::objects::ActiveInteraction)>();
        sim.place_agent(entity, here, known);
        crate::test_support::set_needs(&mut sim, entity, &[("hunger", 15.0)]);
        let found = crate::ai::candidates_for_test(sim.world(), id)
            .iter()
            .any(|c| c.task_id == "staff.meal" && c.place == shop);
        assert_eq!(found, offered, "Dienst {on_duty}, zu Hause {at_home}");
    }
}
