//! Gate von M2 (Issue #57): „Heizungsausfall bis zur Reparatur kausal korrekt,
//! inklusive Erkältung“. Das Szenario `heizungsausfall.ron` auf den Seeds 1–3,
//! gegen einen Kontrolllauf ohne Ausfall. Geprüft werden Paare aus Ursache und
//! Wirkung mit Zeitstempel, keine Gesamtreihenfolge: Die Meldung kann vor oder nach
//! der Auskühlung liegen. Wie viele Tage jemand fehlt und wie viel Geld am Ende
//! da ist, hängt am Seed und wird nur ausgegeben. Die Kennzahlen des Reports müssen
//! zu den beobachteten Fällen passen.
//!
//! Zwei weitere Tests lassen die Heizung mitten im Lauf ausfallen: am Samstag beim
//! einzigen Handwerker und unter der Woche bei zwei Pendlern.
//!
//! `SimWorld::run_until` rechnet bis vor sein Ziel. Der Test hält deshalb einen
//! Tick nach jedem 5-Minuten-Takt und notiert den Takt; auf dem Takt selbst sähe er
//! jeden Klimaschritt 5 Minuten zu spät.
//!
//! Mit `debug_assertions` ist der Test ignoriert (wie `maengel`). CI führt ihn im
//! Job „Simulation“ als eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test heizungsausfall -- --nocapture

use city_content::{Registry, ScenarioDef};
use city_core::{AgentId, Money, ObjectId, PlaceId, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::maintenance::{FailureOrigin, MaintenanceEvent, MaintenanceEventKind as Repair};
use city_sim::scheduler::AgentIndex;
use city_sim::{
    BlockKind, BookingPurpose, DayPlans, Households, Location, RentEvent, RentEventKind, Role,
    SimWorld, StatusEvent, StatusEventKind as Status,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

const FLAT: &str = "c_flat_1";
const RADIATOR: &str = "c_flat_1_radiator";
/// Auskühlung und Wärme wie in der Abnahme des Issues, nicht aus dem Content.
const COLD: f32 = 16.0;
const WARM: f32 = 18.0;
const ONSET: u64 = 8 * SimTime::TICKS_PER_HOUR;
/// Längste Erkältung: 96 h gezogen. Bei der Arbeit läuft die Zeit halb so schnell;
/// mit höchstens 8,5 h Schicht am Tag (Pendler, Handwerker) sind es unter 5 Tage.
const LONGEST: u64 = 5 * SimTime::TICKS_PER_DAY;
/// So viele Spieltage nach dem Start sind im Haushalt des Handwerkers wieder alle
/// gesund (Seeds 1–40: spätestens Tag 10, 12:00, Seeds 1–3: 11:00). Das ist knapp: Reißt
/// die Grenze nach neuen Werten für die Erkältung, muss die Regel nicht kaputt sein.
const HEALTHY_AGAIN: u64 = 10;
/// Bis dahin hätte ein Haushalt gekündigt, dessen Heizung seit Tag 6 kaputt ist
/// (Notiz 0047: 12 bis 13 Tage nach dem Ausfall).
const NOTICE_WOULD_SHOW: u64 = 20;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Zahltag der ersten Woche.
fn payday() -> SimTime {
    SimTime::at(7, 8, 0)
}

/// Das Szenario auf `seed`, für den Kontrolllauf ohne den Ausfall.
fn scenario(seed: u64, failure: bool) -> (RunConfig, Registry) {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root().join("scenarios/heizungsausfall.ron")).unwrap();
    scenario.seed = seed;
    if !failure {
        scenario.objects.clear();
    }
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Bewohner von [`FLAT`].
struct Resident {
    role: Option<String>,
    /// 5-Minuten-Stichproben im Krank-Block: in der eigenen Wohnung, gesamt.
    sick_block: (u32, u32),
    min_energy: f32,
}

/// Was der Test in einem Lauf beobachtet.
struct Timeline {
    residents: BTreeMap<AgentId, Resident>,
    repairs: Vec<MaintenanceEvent>,
    status: Vec<StatusEvent>,
    /// Löhne am Zahltag.
    wages: BTreeMap<AgentId, Money>,
    /// Temperatur des kältesten Raums der Wohnung je Takt.
    coldest: Vec<(SimTime, f32)>,
    hash: String,
}

fn observe(config: &RunConfig, registry: &Registry) -> Timeline {
    let (mut sim, _) = build_world(config, registry).unwrap();
    let rooms = sim.room_climate().apartments()[&format!("mini/{FLAT}")].clone();
    let mut t = Timeline {
        residents: residents(&sim),
        repairs: Vec::new(),
        status: Vec::new(),
        wages: BTreeMap::new(),
        coldest: Vec::new(),
        hash: String::new(),
    };
    let end = SimTime::at(config.days, 0, 0);
    let mut tick = SimTime::ZERO;
    while tick < end {
        sim.run_until(tick + 1, true);
        t.repairs.extend(sim.drain_maintenance_events());
        t.status.extend(sim.drain_status_events());
        for booking in sim.drain_bookings() {
            if let BookingPurpose::Wage(agent) = booking.purpose
                && booking.at == payday()
                && booking.result.is_ok()
            {
                t.wages.insert(agent, booking.amount);
            }
        }
        let climate = sim.room_climate();
        let temps = rooms.iter().map(|&r| climate.temperature(r).unwrap());
        t.coldest
            .push((tick, temps.reduce(f32::min).expect("Wohnung mit Räumen")));
        for (&agent, resident) in &mut t.residents {
            sample(&sim, agent, resident, &rooms, tick);
        }
        tick = tick + SimTime::NEEDS_PERIOD;
    }
    sim.run_until(end, true);
    t.hash = format!("{:016x}", sim.state_hash());
    t
}

fn residents(sim: &SimWorld) -> BTreeMap<AgentId, Resident> {
    let world = sim.world();
    let households = &world.resource::<Households>().0;
    let household = households.values().find(|h| h.unit == FLAT).unwrap();
    let index = &world.resource::<AgentIndex>().0;
    let resident = |id: &AgentId| {
        let resident = Resident {
            role: world.get::<Role>(index[id]).map(|r| r.role_id.clone()),
            sick_block: (0, 0),
            min_energy: f32::INFINITY,
        };
        (*id, resident)
    };
    household.members.iter().map(resident).collect()
}

fn sample(
    sim: &SimWorld,
    agent: AgentId,
    resident: &mut Resident,
    rooms: &[PlaceId],
    tick: SimTime,
) {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0[&agent];
    let energy = sim.needs_now(entity).unwrap().values["energy"];
    resident.min_energy = resident.min_energy.min(energy);
    let block = world
        .get::<DayPlans>(entity)
        .and_then(|plans| plans.block_at(tick));
    if block.is_some_and(|b| b.kind == BlockKind::Sick) {
        let place = world.get::<Location>(entity).unwrap().place;
        resident.sick_block.0 += u32::from(rooms.contains(&place));
        resident.sick_block.1 += 1;
    }
}

/// Eine Erkältung mit den Krankmeldungen, die in sie fallen.
#[derive(Debug)]
struct Illness {
    agent: AgentId,
    from: SimTime,
    to: Option<SimTime>,
    /// Zeitpunkt, Spieltag und Intensität.
    notes: Vec<(SimTime, u64, f32)>,
}

/// Erkältungen aller Bewohner des Viertels, nach Beginn.
fn illnesses(events: &[StatusEvent]) -> Vec<Illness> {
    let mut out: Vec<Illness> = Vec::new();
    for e in events {
        let open = out
            .iter()
            .position(|i| i.agent == e.agent && i.to.is_none());
        match &e.kind {
            Status::Started { status, .. } if status == "cold" => {
                assert_eq!(open, None, "{e:?}: läuft schon");
                out.push(Illness {
                    agent: e.agent,
                    from: e.at,
                    to: None,
                    notes: Vec::new(),
                });
            }
            Status::Ended { status, since } if status == "cold" => {
                let illness = &mut out[open.expect("Ende ohne Beginn")];
                assert_eq!(*since, illness.from, "{e:?}");
                illness.to = Some(e.at);
            }
            Status::SickNote { day, intensity } => {
                let illness = &mut out[open.expect("Krankmeldung ohne Erkältung")];
                illness.notes.push((e.at, *day, *intensity));
            }
            _ => {}
        }
    }
    out
}

/// Zeitpunkte der Reparaturkette am Heizkörper, verknüpft über Defekt und Auftrag.
#[derive(Debug)]
struct RepairChain {
    failed: SimTime,
    reported: SimTime,
    ordered: SimTime,
    repaired: SimTime,
}

fn repair_chain(events: &[MaintenanceEvent], radiator: ObjectId) -> RepairChain {
    let (failed, defect) = events
        .iter()
        .find_map(|e| match e.kind {
            Repair::Failed {
                object,
                defect,
                origin: FailureOrigin::Start,
            } if object == radiator => Some((e.at, defect)),
            _ => None,
        })
        .expect("Ausfall ab Start");
    let reported = events
        .iter()
        .find(|e| matches!(e.kind, Repair::Reported { defect: d, .. } if d == defect))
        .expect("Meldung")
        .at;
    let (ordered, job) = events
        .iter()
        .find_map(|e| match e.kind {
            Repair::Ordered {
                job,
                defect: Some(d),
                ..
            } if d == defect => Some((e.at, job)),
            _ => None,
        })
        .expect("Auftrag");
    let repaired = events
        .iter()
        .find(|e| {
            matches!(e.kind, Repair::Repaired { job: Some(j), object, .. }
                if j == job && object == radiator)
        })
        .expect("Reparatur")
        .at;
    RepairChain {
        failed,
        reported,
        ordered,
        repaired,
    }
}

/// Kurzform einer Zeit für die Ausgabe, Tage wie im Report ab 1.
fn at(t: SimTime) -> String {
    format!("T{} {:02}:{:02}", t.day() + 1, t.hour(), t.minute())
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn heating_failure_leads_to_colds_sick_notes_and_lost_wages() {
    let radiator = city_sim::object_id("mini", RADIATOR);
    for seed in 1..=3 {
        let (config, registry) = scenario(seed, true);
        let broken = observe(&config, &registry);
        let ctx = format!("Seed {seed}");

        // Ausfall → Meldung → Auftrag → Reparatur → wieder warm.
        let chain = repair_chain(&broken.repairs, radiator);
        let warm = broken
            .coldest
            .iter()
            .find(|&&(t, temp)| t > chain.repaired && temp >= WARM)
            .expect("wieder warm")
            .0;
        println!(
            "{ctx}: Ausfall {}, Meldung {}, Auftrag {}, Reparatur {}, warm {}",
            at(chain.failed),
            at(chain.reported),
            at(chain.ordered),
            at(chain.repaired),
            at(warm)
        );
        assert!(chain.failed < chain.reported, "{ctx}: {chain:?}");
        assert!(chain.reported < chain.ordered, "{ctx}: {chain:?}");
        assert!(chain.ordered < chain.repaired, "{ctx}: {chain:?}");

        // Ausfall → Auskühlung: der erste Raum der Wohnung unter 16 °C.
        let cold = broken
            .coldest
            .iter()
            .find(|c| c.1 < COLD)
            .expect("Raum unter 16 °C")
            .0;
        println!("{ctx}: kalt {}", at(cold));
        assert!(chain.failed < cold && cold < chain.repaired, "{ctx}");

        // Auskühlung → Erkältung, frühestens nach 8 h und nur in dieser Wohnung.
        let colds = illnesses(&broken.status);
        for i in &colds {
            println!(
                "{ctx}: {} ({}) krank {} bis {}, Krankmeldungen {:?}",
                i.agent,
                broken
                    .residents
                    .get(&i.agent)
                    .and_then(|r| r.role.as_deref())
                    .unwrap_or("ohne Rolle"),
                at(i.from),
                i.to.map_or_else(|| "?".into(), at),
                i.notes
                    .iter()
                    .map(|n| format!("{} für T{} mit {:.2}", at(n.0), n.1 + 1, n.2))
                    .collect::<Vec<_>>()
            );
            assert!(broken.residents.contains_key(&i.agent), "{ctx}: {i:?}");
            assert!(i.from >= cold + ONSET, "{ctx}: {i:?}, kalt ab {cold:?}");
            // Wiederaufheizen → Ende spätestens nach der Höchstdauer.
            let to = i.to.expect("Erkältung endet im Lauf");
            assert!(i.from < to && to <= warm + LONGEST, "{ctx}: {i:?}");
        }

        // Erkältung ab 0,7 → Krankmeldung → weniger Lohn als ohne Ausfall.
        let (control_config, control_registry) = scenario(seed, false);
        let control = observe(&control_config, &control_registry);
        let mut absent = 0;
        for (&agent, resident) in &broken.residents {
            let notes: Vec<_> = colds
                .iter()
                .filter(|i| i.agent == agent)
                .inspect(|i| {
                    // Nur die erste Meldung braucht die Schwelle, sie gilt bis zur
                    // Genesung.
                    if let Some(&(first, _, intensity)) = i.notes.first() {
                        assert!(i.from < first && intensity >= 0.7, "{ctx}: {i:?}");
                    }
                })
                .flat_map(|i| &i.notes)
                .filter(|&&(_, day, _)| day < payday().day())
                .collect();
            println!(
                "{ctx}: {agent}: Krank-Block zu Hause {}/{}, niedrigste Energie {:.1} \
                 (ohne Ausfall {:.1})",
                resident.sick_block.0,
                resident.sick_block.1,
                resident.min_energy,
                control.residents[&agent].min_energy
            );
            if notes.is_empty() {
                continue;
            }
            assert_eq!(resident.role.as_deref(), Some("commuter"), "{ctx}");
            assert!(notes.iter().all(|n| n.0 < payday()), "{ctx}: {notes:?}");
            let lost: Vec<_> = broken
                .status
                .iter()
                .filter(|e| e.agent == agent)
                .filter_map(|e| match e.kind {
                    Status::WageLost { days, amount, .. } => Some((e.at, days as usize, amount)),
                    _ => None,
                })
                .collect();
            let [(paid_at, days, amount)] = lost[..] else {
                panic!("{ctx}: {agent}: genau ein Lohnausfall erwartet, {lost:?}");
            };
            assert_eq!((paid_at, days), (payday(), notes.len()), "{ctx}");
            // Ohne eine einzige Schicht gibt es keine Buchung.
            let paid = broken.wages.get(&agent).copied().unwrap_or(Money::ZERO);
            let full = control.wages[&agent];
            println!("{ctx}: {agent}: Lohn {paid} statt {full}, {days} Fehltage");
            assert!(paid < full, "{ctx}: {agent}");
            assert_eq!(paid + amount, full, "{ctx}: {agent}");
            absent += 1;
        }
        assert!(absent >= 1, "{ctx}: kein Pendler krankgemeldet");
        // Kein anderer verliert Lohn.
        let lost = |t: &Timeline| {
            t.status
                .iter()
                .filter(|e| matches!(e.kind, Status::WageLost { .. }))
                .count()
        };
        assert_eq!(lost(&broken), absent, "{ctx}");

        // Ohne Ausfall wird im ganzen Viertel niemand krank.
        assert!(
            !control.coldest.iter().any(|c| c.1 < COLD),
            "{ctx}: Wohnung kalt ohne Ausfall"
        );
        let unexpected = illnesses(&control.status);
        assert!(unexpected.is_empty(), "{ctx}: Kontrolllauf: {unexpected:?}");

        // Alle Erwartungen halten, die Geld-Erhaltung eingeschlossen. Gleicher Hash
        // heißt: Der Report misst denselben Lauf.
        let report = run(&config, &registry).unwrap();
        assert!(
            report.violations.is_empty(),
            "{ctx}: {}",
            report.violations[0]
        );
        assert_eq!(report.days.last().unwrap().hash, broken.hash, "{ctx}");

        // Die Kennzahlen des Reports zählen dieselben Fälle.
        let days = || report.days.iter().map(|d| &d.status);
        let started: u32 = days().filter_map(|m| m.started.get("cold")).sum();
        assert_eq!(started as usize, colds.len(), "{ctx}");
        let shifts: u32 = days().flat_map(|m| m.sick_shifts.values()).sum();
        let notes: usize = colds.iter().map(|i| i.notes.len()).sum();
        assert_eq!(shifts as usize, notes, "{ctx}");
        let wages = |t: &Timeline| t.wages.values().sum::<Money>();
        let lost: Money = days().map(|m| m.lost_wages).sum();
        assert_eq!(lost, wages(&control) - wages(&broken), "{ctx}");
        assert_eq!(lost, report.days[payday().day() as usize].status.lost_wages);
        let longest = colds.iter().map(|i| i.to.unwrap() - i.from).max().unwrap();
        let end = &report.days.last().unwrap().status;
        assert!(!end.active.contains_key("cold"), "{ctx}: {end:?}");
        assert_eq!(
            end.max_hours["cold"],
            longest as f64 / SimTime::TICKS_PER_HOUR as f64,
            "{ctx}"
        );
    }
}

/// `mini_7_tage` auf `seed`, in dem der Heizkörper `radiator` zu `failure`
/// ausfällt, bis nach der Reparatur alle gesund sind, höchstens `days` Tage. Dazu
/// der Zeitpunkt der Reparatur und die Zeitleisten.
struct LateFailure {
    sim: SimWorld,
    repaired: SimTime,
    status: Vec<StatusEvent>,
    lost_wages: usize,
    /// Mietereignisse des ganzen Viertels.
    rent: Vec<RentEvent>,
}

fn late_failure(seed: u64, radiator: &str, failure: SimTime, days: u64) -> LateFailure {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    let mut scenario = ScenarioDef::load(root().join("scenarios/mini_7_tage.ron")).unwrap();
    scenario.seed = seed;
    scenario.apply(&mut registry).unwrap();
    let (mut sim, _) = build_world(&RunConfig::from_scenario(&scenario), &registry).unwrap();
    let radiator = city_sim::object_id("mini", radiator);
    sim.run_until(failure, true);
    assert!(sim.fail_object_for_test(radiator));
    let mut status = Vec::new();
    let mut rent = Vec::new();
    let mut repaired = None;
    loop {
        let next = sim.now() + SimTime::TICKS_PER_HOUR;
        assert!(
            next <= SimTime::at(days, 0, 0),
            "Seed {seed}: Reparatur {repaired:?}, {status:#?}"
        );
        sim.run_until(next, true);
        status.extend(sim.drain_status_events());
        rent.extend(sim.drain_rent_events());
        for e in sim.drain_maintenance_events() {
            if matches!(e.kind, Repair::Repaired { object, .. } if object == radiator) {
                repaired = Some(e.at);
            }
        }
        if let Some(repaired) = repaired
            && illnesses(&status).iter().all(|i| i.to.is_some())
        {
            assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
            let lost = |e: &&StatusEvent| matches!(e.kind, Status::WageLost { .. });
            return LateFailure {
                lost_wages: status.iter().filter(lost).count(),
                sim,
                repaired,
                status,
                rent,
            };
        }
    }
}

fn role_of(sim: &SimWorld, agent: AgentId) -> Option<String> {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0[&agent];
    world.get::<Role>(entity).map(|r| r.role_id.clone())
}

/// Fällt am Samstag die Heizung des einzigen Handwerkers aus, ist er bis Montag so
/// krank, dass er sich sonst krankmelden würde. Mit dem Auftrag in der eigenen
/// Wohnung geht er trotzdem zur Schicht und repariert sie am ersten Arbeitstag.
/// Bliebe er zu Hause, würde er in der Kälte immer neu krank, sein Haushalt
/// kündigte, und danach reparierte im Viertel niemand mehr (Notiz 0045, Frage 3).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn sick_craftsman_repairs_his_own_heating_on_the_first_working_day() {
    for seed in 1..=3 {
        let mut run = late_failure(
            seed,
            "a_flat_5_radiator",
            SimTime::at(5, 13, 0),
            HEALTHY_AGAIN,
        );
        let colds = illnesses(&run.status);
        println!(
            "Seed {seed}: Reparatur {}, {} Erkältungen, alle gesund {}",
            at(run.repaired),
            colds.len(),
            at(run.sim.now())
        );
        // Montag, Spieltag 8.
        assert_eq!(run.repaired.day(), 7, "Seed {seed}");
        let craftsman: Vec<_> = colds
            .iter()
            .filter(|i| role_of(&run.sim, i.agent).as_deref() == Some("craftsman"))
            .collect();
        let first = craftsman.first().expect("kranker Handwerker");
        assert!(first.from < SimTime::at(7, 0, 0), "Seed {seed}: {first:?}");
        assert!(first.to.unwrap() > run.repaired, "Seed {seed}: {first:?}");
        for (noted, ..) in craftsman.iter().flat_map(|i| &i.notes) {
            assert!(*noted > run.repaired, "Seed {seed}: {craftsman:?}");
        }
        for i in &colds {
            assert!(i.to.unwrap() <= i.from + LONGEST, "Seed {seed}: {i:?}");
        }
        // Im ganzen Viertel kündigt niemand und zieht niemand aus.
        run.sim
            .run_until(SimTime::at(NOTICE_WOULD_SHOW, 0, 0), true);
        run.rent.extend(run.sim.drain_rent_events());
        let left = |e: &&RentEvent| {
            matches!(
                e.kind,
                RentEventKind::NoticeByTenant { .. }
                    | RentEventKind::Terminated { .. }
                    | RentEventKind::Ended { .. }
            )
        };
        let left: Vec<_> = run.rent.iter().filter(left).collect();
        assert!(left.is_empty(), "Seed {seed}: {left:?}");
    }
}

/// Fällt die Heizung am Dienstagmorgen aus und ist mittwochs repariert, bleibt die
/// Erkältung der Pendler unter der Schwelle der Krankmeldung: Sie arbeiten weiter
/// und verlieren keinen Lohn. Erschöpft wird dabei niemand (mit einem
/// Energie-Abbau ×1,5 war es in fast jedem Lauf jemand).
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn mild_cold_on_a_weekday_does_not_stop_work() {
    for seed in 1..=3 {
        let run = late_failure(seed, "b_flat_3_radiator", SimTime::at(1, 6, 0), 14);
        let colds = illnesses(&run.status);
        let exhausted = run
            .status
            .iter()
            .filter(|e| matches!(&e.kind, Status::Started { status, .. } if status == "exhaustion"))
            .count();
        println!(
            "Seed {seed}: Reparatur {}, {} Erkältungen, {exhausted}-mal Erschöpfung",
            at(run.repaired),
            colds.len()
        );
        assert_eq!(run.repaired.day(), 2, "Seed {seed}");
        assert!(!colds.is_empty(), "Seed {seed}");
        for i in &colds {
            assert_eq!(role_of(&run.sim, i.agent).as_deref(), Some("commuter"));
            assert!(i.notes.is_empty(), "Seed {seed}: {i:?}");
        }
        assert_eq!(run.lost_wages, 0, "Seed {seed}");
        assert_eq!(exhausted, 0, "Seed {seed}");
    }
}
