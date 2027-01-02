//! Szenarien „Vernachlässigter Mangel“ und „Behobener Mangel“ (Issue #56, Notiz
//! 0047): dieselbe kaputte Heizung, einmal ohne und einmal mit Reparatur. Ohne
//! sinkt die Zufriedenheit unter 25, der Haushalt kündigt nach sieben
//! Bewertungen und zieht nach sieben Tagen aus. Mit Reparatur bleibt er. Dazu
//! das Standard-Viertel über 28 Tage.
//!
//! Die Tage stehen hier nicht fest, sondern folgen aus der Wertereihe im Report,
//! und die Abrechnung rechnet mit einem Rückstand: Wird jemand im Haushalt
//! krank, darf sich beides verschieben, ohne dass eine Regel verletzt ist.
//!
//! Mit `debug_assertions` ignoriert. CI führt die Tests im Job „Simulation“ als
//! eigenen Release-Schritt aus:
//!   cargo test --release -p city_headless --test zufriedenheit
//! Die Tabellen in Notiz 0047 liefert `messung` (Aufruf dort).

use city_content::{
    BandMetric, Expectation, ObjectOverride, Registry, ScenarioDef, content_checksum,
};
use city_core::{AgentId, HouseholdId, Money, SimTime};
use city_headless::save::{Loaded, load, setup};
use city_headless::{NavMode, Report, RunConfig, build_world, run};
use city_save::game::SavedGame;
use city_sim::goods::world_invariant_violations;
use city_sim::scheduler::AgentIndex;
use city_sim::{
    AccountId, Contract, ContractStatus, EndCause, HouseholdMember, Households, LoadReport,
    RentEvent, RentEventKind, SimWorld,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

const NEGLECTED: &str = "vernachlaessigter_mangel.ron";
const REPAIRED: &str = "behobener_mangel.ron";
/// Die Wohnung mit der kaputten Heizung.
const UNIT: &str = "mini/c_flat_1";
/// Verträge in `mini`.
const CONTRACTS: usize = 13;
/// Regeln aus Issue #56, absichtlich nicht aus `balance.ron`: Schwelle in
/// Tausendsteln, Bewertungen in Folge darunter, Frist in Tagen.
const NOTICE_BELOW: u32 = 25_000;
const NOTICE_AFTER: u32 = 7;
const NOTICE_PERIOD: u64 = 7;
/// Startwert eines Mietverhältnisses.
const START: u32 = 80_000;
/// Die Sätze aus Issue #56.
const RENT_REDUCTION: Expectation = Expectation::RentReduction {
    heating_percent: 40,
    other_percent: 20,
};

const fn at_eight(day: u64) -> SimTime {
    SimTime::at(day, 8, 0)
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scenario(file: &str, seed: u64) -> ScenarioDef {
    let path = root().join("scenarios").join(file);
    let mut scenario = ScenarioDef::load(path).unwrap();
    scenario.seed = seed;
    scenario
}

fn prepare(scenario: &ScenarioDef) -> (Registry, RunConfig) {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    (registry, RunConfig::from_scenario(scenario))
}

/// Report des Laufs, in dem alle Erwartungen gelten, darunter `required`: Fehlte
/// eine im Szenario, prüfte sie niemand.
fn clean_report(
    registry: &Registry,
    config: &RunConfig,
    required: &[Expectation],
    ctx: &str,
) -> Report {
    for expectation in required {
        assert!(
            config.expectations.contains(expectation),
            "{ctx}: {expectation:?} fehlt im Szenario"
        );
    }
    let report = run(config, registry).unwrap();
    let violations: Vec<_> = report.violations.iter().map(ToString::to_string).collect();
    assert!(violations.is_empty(), "{ctx}: {}", violations.join("\n"));
    report
}

/// Tausendstel von [`UNIT`] je Tag (0-basiert), solange der Vertrag läuft.
fn values(report: &Report) -> Vec<u32> {
    let days = report.days.iter();
    let value = |tenants: &BTreeMap<String, u32>| tenants.get(UNIT).copied();
    days.map_while(|d| value(&d.satisfaction.tenants)).collect()
}

/// Tag der Kündigung nach der Regel: die siebte Bewertung in Folge unter 25.
fn notice_day(values: &[u32]) -> Option<u64> {
    let mut low = 0;
    let day = values.iter().position(|&value| {
        low = if value < NOTICE_BELOW { low + 1 } else { 0 };
        low == NOTICE_AFTER
    })?;
    Some(day as u64)
}

fn members_of(sim: &SimWorld, household: HouseholdId) -> Vec<AgentId> {
    let world = sim.world();
    let index = &world.resource::<AgentIndex>().0;
    let member = |entity| world.get::<HouseholdMember>(entity).map(|m| m.0);
    let of_household = index.iter().filter(|(_, e)| member(**e) == Some(household));
    of_household.map(|(&id, _)| id).collect()
}

/// Ein gemeldeter Mangel in [`UNIT`].
#[derive(Clone, Debug)]
struct Flaw {
    type_id: String,
    reported: SimTime,
    fixed: Option<SimTime>,
}

/// Was der Report nicht zeigt, aus einem zweiten Lauf mit Sim-Zugriff.
struct Observed {
    /// Zustands-Hash um Mitternacht je Spieltag.
    hashes: Vec<String>,
    /// Mietereignisse von [`UNIT`].
    events: Vec<RentEvent>,
    /// Vertrag von [`UNIT`] beim Start und seine Mieter.
    contract: Contract,
    members: Vec<AgentId>,
    /// Alle gemeldeten Mängel in [`UNIT`], nach ID. Behobene verschwinden nach
    /// zwei Wochen aus dem Zustand, deshalb laufend gesammelt.
    flaws: Vec<Flaw>,
    /// Kühle Minuten je Kopf bei der Bewertung, je Tag.
    cool_minutes: BTreeMap<u64, u32>,
    /// Kasse und Rückstand vor dem Tick 08:00 am Tag des Auszugs.
    before_move: Option<(Money, Money)>,
}

/// Läuft im 5-Minuten-Raster, wie der Report. Ab `move_out` darf vom Haushalt
/// nichts mehr übrig sein.
fn observe(
    registry: &Registry,
    config: &RunConfig,
    move_out: Option<SimTime>,
    ctx: &str,
) -> Observed {
    let mut sim = build_world(config, registry).unwrap().0;
    let contracts = sim.contracts();
    assert_eq!(contracts.active.len(), CONTRACTS, "{ctx}");
    let find = |c: &&Contract| c.unit.0 == UNIT;
    let contract = contracts.active.values().find(find).unwrap().clone();
    let members = members_of(&sim, contract.tenant);
    assert_eq!(members.len(), 3, "{ctx}");

    let (mut hashes, mut events) = (Vec::new(), Vec::new());
    let (mut flaws, mut cool_minutes) = (BTreeMap::new(), BTreeMap::new());
    let mut before_move = None;
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        let next = sim.now().ticks() + 5 * SimTime::TICKS_PER_MINUTE;
        sim.run_until(SimTime::from_ticks(next), true);
        sim.drain_task_events();
        let ours = |e: &RentEvent| e.contract == contract.id;
        events.extend(sim.drain_rent_events().into_iter().filter(ours));
        if sim.now().tick_of_day() == 0 {
            hashes.push(format!("{:016x}", sim.state_hash()));
            for defect in sim.defects().of_unit(&contract.unit) {
                if let Some(report) = &defect.report {
                    let flaw = Flaw {
                        type_id: defect.type_id.clone(),
                        reported: report.reported_at,
                        fixed: defect.fixed_at,
                    };
                    flaws.insert(defect.id, flaw);
                }
            }
            if let Some(parts) = sim.satisfaction_details().0.get(&contract.id) {
                cool_minutes.insert(parts.at.day(), parts.cool_minutes_per_head);
            }
        }
        // `run_until` hält vor dem Tick des Ziels: Der Auszug steht noch aus.
        if Some(sim.now()) == move_out {
            let account = AccountId::Household(contract.tenant);
            let cash = sim.ledger().balance(&account).unwrap();
            assert_eq!(members_of(&sim, contract.tenant), members, "{ctx}");
            let arrears = sim.contracts().active[&contract.id].arrears;
            before_move = Some((cash, arrears));
        } else if move_out.is_some_and(|at| sim.now() > at) {
            assert_gone(&sim, &contract, &members, ctx);
        }
    }
    if move_out.is_none() {
        let running = &sim.contracts().active[&contract.id];
        assert_eq!(running.status, ContractStatus::Active, "{ctx}");
        assert_eq!(members_of(&sim, contract.tenant), members, "{ctx}");
    }
    Observed {
        hashes,
        events,
        contract,
        members,
        flaws: flaws.into_values().collect(),
        cool_minutes,
        before_move,
    }
}

/// Der Mangel aus dem Szenario: die am ersten Tag gemeldete Heizung. Später
/// können durch Verschleiß andere dazukommen.
fn scenario_flaw<'a>(seen: &'a Observed, ctx: &str) -> &'a Flaw {
    let ours = |f: &&Flaw| f.type_id == "radiator" && f.reported.day() == 0;
    let flaw = seen.flaws.iter().find(ours);
    flaw.unwrap_or_else(|| panic!("{ctx}: nicht gemeldet: {:?}", seen.flaws))
}

/// Vom Haushalt ist nichts übrig, Geld und Ware bleiben erhalten.
fn assert_gone(sim: &SimWorld, contract: &Contract, members: &[AgentId], ctx: &str) {
    let ctx = format!("{ctx} um {}", sim.now());
    let world = sim.world();
    let index = &world.resource::<AgentIndex>().0;
    assert_eq!(members_of(sim, contract.tenant), [], "{ctx}");
    assert!(members.iter().all(|id| !index.contains_key(id)), "{ctx}");
    let households = &world.resource::<Households>().0;
    assert!(!households.contains_key(&contract.tenant), "{ctx}");
    assert_eq!(world_invariant_violations(world), [""; 0], "{ctx}");

    let contracts = sim.contracts();
    assert_eq!(contracts.active.len(), CONTRACTS - 1, "{ctx}");
    assert!(!contracts.by_unit.contains_key(&contract.unit), "{ctx}");
    assert!(contracts.of_tenant(contract.tenant).is_none(), "{ctx}");
    assert!(!sim.satisfaction().0.contains_key(&contract.id), "{ctx}");
    assert!(
        !sim.satisfaction_details().0.contains_key(&contract.id),
        "{ctx}"
    );
    let ledger = sim.ledger();
    for account in [
        AccountId::Household(contract.tenant),
        contract.deposit_account(),
    ] {
        assert_eq!(ledger.balance(&account), Some(Money::ZERO), "{ctx}");
    }
    assert_eq!(ledger.conservation_gap(), Money::ZERO, "{ctx}");
}

/// Minderung der Belastungen von [`UNIT`] nach Zahltag. Die Tagessumme im Report
/// taugt dafür nicht, sie enthält auch andere Wohnungen.
fn reductions(events: &[RentEvent]) -> Vec<(u64, Money)> {
    let charge = |e: &RentEvent| match e.kind {
        RentEventKind::Charged { charge, .. } => Some((charge.due.day(), charge.reduction)),
        _ => None,
    };
    events.iter().filter_map(charge).collect()
}

/// Kündigungen durch den Mieter: Tag, Wert, Auszug.
fn notices(events: &[RentEvent]) -> Vec<(u64, u32, SimTime)> {
    let notice = |e: &RentEvent| match e.kind {
        RentEventKind::NoticeByTenant {
            satisfaction_milli,
            moves_out_at,
        } => Some((e.at.day(), satisfaction_milli, moves_out_at)),
        _ => None,
    };
    events.iter().filter_map(notice).collect()
}

fn check_neglected(seed: u64) {
    let ctx = format!("{NEGLECTED}, Seed {seed}");
    let (registry, mut config) = prepare(&scenario(NEGLECTED, seed));
    // Der Auszug zählt als Auszug, nicht als Räumung (Issue #58).
    for (metric, count) in [(BandMetric::Evictions, 0), (BandMetric::TenantMoveOuts, 1)] {
        let (min, max) = (Some(count), Some(count));
        let band = Expectation::Band { metric, min, max };
        config.expectations.push(band);
    }
    let report = clean_report(&registry, &config, &[RENT_REDUCTION], &ctx);

    // Kündigung und Auszug folgen aus der Wertereihe und liegen im Lauf.
    let values = values(&report);
    let notice = notice_day(&values).unwrap_or_else(|| panic!("{ctx}: {values:?}"));
    let move_day = notice + NOTICE_PERIOD;
    assert!(move_day < config.days, "{ctx}: Auszug Tag {move_day}");
    // Am Zahltag kämen vor dem Auszug noch Löhne und Hilfen in die Kasse. So
    // spät, dass der Auszug auf Tag 21 fällt, kündigt hier niemand.
    assert_ne!(move_day % 7, 0, "{ctx}: Auszug an einem Montag");
    // Der Wert verschwindet mit dem Vertrag.
    assert_eq!(values.len() as u64, move_day, "{ctx}: {values:?}");

    let seen = observe(&registry, &config, Some(at_eight(move_day)), &ctx);
    let report_hashes: Vec<&str> = report.days.iter().map(|d| d.hash.as_str()).collect();
    assert_eq!(seen.hashes, report_hashes, "{ctx}: Hash je Tag");
    let at_notice = values[notice as usize];
    assert_eq!(
        notices(&seen.events),
        [(notice, at_notice, at_eight(move_day))],
        "{ctx}"
    );

    // Gemeldet am ersten Tag, nie behoben: fünf und sieben Tage zu 40 % von 144 €.
    assert_eq!(scenario_flaw(&seen, &ctx).fixed, None, "{ctx}");
    let expected = [
        (7, Money::from_cents(41_14)),
        (14, Money::from_cents(57_60)),
    ];
    assert_eq!(reductions(&seen.events), expected, "{ctx}");

    // Abrechnung: Die Kaution deckt den Rückstand, der Rest geht mit.
    let (cash, arrears) = seen.before_move.unwrap();
    let deposit = seen.contract.deposit;
    assert_eq!(deposit, Money::from_euros(288), "{ctx}");
    let from_deposit = arrears.min(deposit);
    let refund = deposit - from_deposit;
    let last = seen.events.last().unwrap();
    let ended = RentEventKind::Ended {
        cause: EndCause::TenantNotice,
        household: seen.contract.tenant,
        members: seen.members.clone(),
        arrears,
        from_deposit,
        refund,
        written_off: arrears - from_deposit,
    };
    assert_eq!((last.at, &last.kind), (at_eight(move_day), &ended), "{ctx}");
    println!(
        "{ctx}: Kündigung Tag {notice}, Auszug Tag {move_day}, Rückstand {arrears}, \
         erstattet {refund}, Wegzug {}",
        cash + refund
    );

    let vacant = report.days[0].rent.vacant;
    for (day, metrics) in (0..).zip(&report.days) {
        let (tag, gone) = (format!("{ctx}, Tag {day}"), day >= move_day);
        let (rent, satisfaction) = (&metrics.rent, &metrics.satisfaction);
        assert_eq!(satisfaction.notices, u64::from(day == notice), "{tag}");
        assert_eq!(satisfaction.move_outs, u64::from(day == move_day), "{tag}");
        assert_eq!(
            (rent.terminations, rent.evictions, rent.dissolutions),
            (0, 0, 0),
            "{tag}"
        );
        assert_eq!(rent.vacant, vacant + u64::from(gone), "{tag}");
        let moved = metrics.money.outflows.get("wegzug").copied();
        let expected = if day == move_day {
            cash + refund
        } else {
            Money::ZERO
        };
        assert_eq!(moved.unwrap_or(Money::ZERO), expected, "{tag}");
    }
}

fn check_repaired(seed: u64) {
    let ctx = format!("{REPAIRED}, Seed {seed}");
    let (registry, config) = prepare(&scenario(REPAIRED, seed));
    // Ob spätere Mängel der Wohnung rechtzeitig behoben werden, prüft `RepairTime`.
    let required = [RENT_REDUCTION, Expectation::RepairTime { max_hours: 72 }];
    let report = clean_report(&registry, &config, &required, &ctx);
    let values = values(&report);
    assert_eq!(values.len() as u64, config.days, "{ctx}: Vertrag beendet");
    let (lowest, last) = (*values.iter().min().unwrap(), *values.last().unwrap());
    assert!(lowest < START, "{ctx}: der Mangel wirkt nicht: {values:?}");
    assert!(lowest >= NOTICE_BELOW, "{ctx}: {values:?}");
    assert!(last > lowest, "{ctx}: keine Erholung: {values:?}");
    for (day, metrics) in report.days.iter().enumerate() {
        let satisfaction = &metrics.satisfaction;
        assert_eq!(
            (satisfaction.notices, satisfaction.move_outs),
            (0, 0),
            "{ctx}, Tag {day}"
        );
    }

    // Vertrag und Haushalt am Ende prüft `observe`.
    let seen = observe(&registry, &config, None, &ctx);
    assert_eq!(notices(&seen.events), [], "{ctx}");
    let flaws = &seen.flaws;
    let radiator = scenario_flaw(&seen, &ctx);
    assert!(radiator.fixed.is_some(), "{ctx}: offen geblieben");
    // Der Meldetag ist Tag 1, ab Tag 3 wird gemindert, der Tag der Behebung
    // zählt nicht. Dauert es länger, prüft die Erwartung „Mietminderung“.
    let in_time = |f: &Flaw| {
        f.fixed
            .is_some_and(|fixed| fixed.day() <= f.reported.day() + 2)
    };
    let reductions = reductions(&seen.events);
    assert_eq!(reductions.len(), 2, "{ctx}: Zahltage");
    if flaws.iter().all(in_time) {
        assert!(
            reductions.iter().all(|&(_, r)| r == Money::ZERO),
            "{ctx}: {reductions:?}"
        );
    }
    println!("{ctx}: Minimum {lowest}, am Ende {last}, {reductions:?}, {flaws:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn neglected_flaw_drives_the_tenant_out() {
    for seed in 1..=3 {
        check_neglected(seed);
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn repaired_flaw_keeps_the_tenant() {
    for seed in 1..=3 {
        check_repaired(seed);
    }
}

/// Voller Lauf (jeder Tick) und Ereignissprung gleichen sich vom Tag vor der
/// Kündigung bis zum Tag nach dem Auszug (Tag 10 bis 19), höchstens bis zum Ende
/// des Szenarios. Beide beginnen am selben Speicherstand; der ganze Lauf ohne
/// Sprung dauerte doppelt so lang.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn event_jump_equals_full_run_from_notice_to_move_out() {
    let scenario = scenario(NEGLECTED, 1);
    let (registry, config) = prepare(&scenario);
    let report = run(&config, &registry).unwrap();
    let notice = notice_day(&values(&report)).unwrap();
    let move_day = notice + NOTICE_PERIOD;
    assert!(move_day < config.days, "Auszug Tag {move_day}");
    let days = notice - 1..(move_day + 2).min(config.days);

    let checksum = content_checksum(root().join("content")).unwrap();
    let mut sim = build_world(&config, &registry).unwrap().0;
    sim.run_until(SimTime::at(days.start, 0, 0), true);
    let mut bytes = Vec::new();
    let (header, game) = SavedGame::capture(&mut sim, setup(&scenario, NavMode::Off), checksum);
    game.write(&header, &mut bytes).unwrap();

    let trace = |fast: bool| {
        let (header, game) = SavedGame::read(bytes.as_slice()).unwrap();
        let mut content = Registry::load_dir(root().join("content")).unwrap();
        let Loaded {
            mut sim,
            report,
            same_content,
            same_hash,
            ..
        } = load(header, game, &mut content, checksum).unwrap();
        assert_eq!(report, LoadReport::default());
        assert!(same_content && same_hash);
        let mut hashes = Vec::new();
        for day in days.clone() {
            // Vor und nach den Bewertungen und dem Miettakt, dazu am Tagesende.
            for at in [
                SimTime::at(day, 4, 0),
                SimTime::at(day, 5, 20),
                at_eight(day),
                at_eight(day) + 1,
                SimTime::at(day + 1, 0, 0),
            ] {
                sim.run_until(at, fast);
                sim.drain_task_events();
                hashes.push((at, sim.state_hash()));
            }
        }
        (hashes, sim.drain_rent_events(), sim.contracts().clone())
    };
    let (full, jump) = std::thread::scope(|s| {
        let full = s.spawn(|| trace(false));
        let jump = trace(true);
        (full.join().unwrap(), jump)
    });
    let differs = full.0.iter().zip(&jump.0).find(|(a, b)| a != b);
    assert_eq!(differs, None, "erste Abweichung");
    assert_eq!(full, jump);
    // Wie im ununterbrochenen Lauf, und das Fenster enthält beides.
    let (_, last) = full.0.last().unwrap();
    let uninterrupted = &report.days[days.end as usize - 1].hash;
    assert_eq!(&format!("{last:016x}"), uninterrupted);
    let days_of_notice: Vec<u64> = notices(&full.1).iter().map(|n| n.0).collect();
    assert_eq!(days_of_notice, [notice]);
    let ended: Vec<_> = full.2.ended.values().map(|c| c.ended).collect();
    assert_eq!(ended, [Some((at_eight(move_day), EndCause::TenantNotice))]);
}

/// Ohne Mängel fällt niemand unter den Startwert, auch über drei Zahltage
/// nicht. Haus C startet abgenutzt (Notiz 0106), deshalb ist hier alles darin neu.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "nur im Release-Build (CI-Schritt im Job Simulation)"
)]
fn standard_quarter_stays_at_or_above_the_start() {
    for seed in 1..=3 {
        let mut scenario = scenario("mini_7_tage.ron", seed);
        scenario.days = 28;
        let content = Registry::load_dir(root().join("content")).unwrap();
        let placed = content.district_layout("mini").unwrap().placed_objects();
        for object in placed.iter().filter(|o| o.key.starts_with("c_flat_")) {
            let new = ObjectOverride {
                condition: object.condition.map(|_| 100),
                ..ObjectOverride::default()
            };
            scenario.objects.insert(object.key.clone(), new);
        }
        let (registry, config) = prepare(&scenario);
        let ctx = format!("Standard-Viertel, Seed {seed}");
        let report = run(&config, &registry).unwrap();
        for (day, metrics) in report.days.iter().enumerate() {
            let s = &metrics.satisfaction;
            assert_eq!(s.tenants.len(), CONTRACTS, "{ctx}, Tag {day}");
            assert!(
                s.min_milli.unwrap() >= START,
                "{ctx}, Tag {day}: {:?}",
                s.tenants
            );
            assert_eq!((s.notices, s.move_outs), (0, 0), "{ctx}, Tag {day}");
        }
    }
}

/// Zahlen für Notiz 0047, eine Zeile je Seed. Seeds 1–12 oder aus `SEEDS`, etwa
/// `SEEDS="1 2 3"`:
///   cargo test --release -p city_headless --test zufriedenheit messung -- --ignored --nocapture
#[test]
#[ignore = "Messung"]
fn messung() {
    let seeds = std::env::var("SEEDS").unwrap_or("1 2 3 4 5 6 7 8 9 10 11 12".into());
    for seed in seeds.split_whitespace().map(|s| s.parse().unwrap()) {
        for file in [NEGLECTED, REPAIRED] {
            let (registry, config) = prepare(&scenario(file, seed));
            let report = run(&config, &registry).unwrap();
            let values = values(&report);
            let notice = notice_day(&values);
            let move_out = notice.map(|day| at_eight(day + NOTICE_PERIOD));
            let move_out = move_out.filter(|at| at.day() < config.days);
            let seen = observe(&registry, &config, move_out, file);
            let first_low = values.iter().position(|&v| v < NOTICE_BELOW);
            let lowest = values.iter().min().unwrap();
            let hours = seen.flaws.iter().map(|f| {
                let ticks = f.fixed?.ticks() - f.reported.ticks();
                Some(ticks as f64 / (60 * SimTime::TICKS_PER_MINUTE) as f64)
            });
            let cool: Vec<u32> = seen.cool_minutes.values().copied().collect();
            println!(
                "{file} Seed {seed}: Verstöße {}, unter 25 ab {first_low:?}, Kündigung {notice:?}, \
                 Auszug {:?}, Minimum {lowest}, Minderung {:?}, Rückstand und Kasse {:?}, \
                 Reparatur (h) {:.1?}, kühle Minuten je Kopf ab Tag 1 {cool:?}",
                report.violations.len(),
                move_out.map(SimTime::day),
                reductions(&seen.events),
                seen.before_move.map(|(cash, arrears)| (arrears, cash)),
                hours.collect::<Vec<_>>(),
            );
        }
    }
}
