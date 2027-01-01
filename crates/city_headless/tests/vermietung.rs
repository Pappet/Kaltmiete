//! Neuvermietung (M5, Notiz 0098): `vermietung_29_tage.ron` auf den Seeds 1–3. Der Spieler
//! inseriert Wohnung C3 in seinem Haus, sagt dem ersten Bewerber zu, der zahlen kann, und lebt im
//! Autopilot. Der neue Mieter zieht am ersten Montag ein und erlebt drei Zahltage. Alle Beträge
//! stimmen auf den Cent, auch im vollen Lauf ohne Ereignissprung.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test vermietung -- --nocapture

use city_content::{Registry, ScenarioDef, ScenarioIntent, content_checksum, resolve_intents};
use city_core::{FlowCategory, Intent, Money, SimTime};
use city_headless::replay::replay;
use city_headless::{NavMode, RunConfig, build_world, run};
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayWriter};
use city_sim::economy::AccountId;
use city_sim::player::{ApplicantView, MessageKind};
use city_sim::{Households, SimWorld};
use std::path::PathBuf;

const FLAT: &str = "mini/c_flat_3";
/// Samstag, 12:00, wie im Szenario.
const CHOICE: SimTime = SimTime::at(5, 12, 0);
const MOVE_IN: SimTime = SimTime::at(7, 18, 0);
/// Zahltage nach dem Einzug.
const PAYDAYS: u32 = 3;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn content() -> Registry {
    Registry::load_dir(root().join("content")).unwrap()
}

fn scenario(seed: u64) -> (RunConfig, Registry) {
    let mut registry = content();
    let file = root().join("scenarios/vermietung_29_tage.ron");
    let mut scenario = ScenarioDef::load(file).unwrap();
    scenario.seed = seed;
    let choice = pick(&scenario);
    for intent in &mut scenario.intents {
        if let ScenarioIntent::AnswerApplicant { applicant, .. } = intent {
            // Die Datei nennt für ihren Seed denselben.
            assert!(seed != 1 || *applicant == choice, "Seed 1: {choice}");
            *applicant = choice;
        }
    }
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(&scenario), registry)
}

/// Der Bewerber, dem er zusagt: der erste, der Kaution und erste Woche zahlen kann.
fn pick(scenario: &ScenarioDef) -> u32 {
    let (mut scenario, mut registry) = (scenario.clone(), content());
    let answers = |i: &ScenarioIntent| matches!(i, ScenarioIntent::AnswerApplicant { .. });
    scenario.intents.retain(|i| !answers(i));
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let mut sim = build_world(&config, &registry).unwrap().0;
    sim.run_until(CHOICE, true);
    let all = sim.player_applicants();
    let chosen = all.iter().find(|a| a.can_pay).expect("kann zahlen");
    describe(scenario.seed, all.len(), chosen);
    chosen.number
}

fn describe(seed: u64, of: usize, a: &ApplicantView) {
    let members = a.members.iter().map(|m| {
        let Money(income) = m.weekly_income;
        format!("{}, {} ({income})", m.role, m.identity.age)
    });
    println!(
        "Seed {seed}: Bewerber {} von {of} {:?}, Einkommen {}, Stadt {}, gespart {}",
        a.number,
        members.collect::<Vec<_>>(),
        a.weekly_income,
        a.weekly_benefit,
        a.savings
    );
}

/// Der Lauf bis zum Ende, die Kasse des Mieters gleich nach dem Einzug und der Hash.
fn observe(config: &RunConfig, registry: &Registry, fast: bool) -> (SimWorld, Money, u64) {
    let mut sim = build_world(config, registry).unwrap().0;
    sim.run_until(MOVE_IN + 1, fast);
    let contracts = sim.contracts().active.values();
    let tenant = contracts.into_iter().find(|c| c.unit.0 == FLAT).unwrap();
    let funds = sim.ledger().balance(&AccountId::Household(tenant.tenant));
    let end = SimTime::at(config.days, 0, 0);
    while sim.now() < end {
        sim.run_until((sim.now() + SimTime::TICKS_PER_DAY).min(end), fast);
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    }
    let hash = sim.state_hash();
    (sim, funds.unwrap(), hash)
}

/// Kaution und jede Miete fließen auf den Cent, und der neue Mieter ist danach noch da.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn einzug_und_drei_zahltage() {
    for seed in 1..=3 {
        let (config, registry) = scenario(seed);
        let (sim, after_move_in, _) = observe(&config, &registry, true);
        let me = AccountId::Household(sim.player_household().unwrap());
        let contracts = sim.contracts().active.values();
        let contract = contracts.into_iter().find(|c| c.unit.0 == FLAT).unwrap();
        let weekly = contract.cold_rent + contract.utilities;
        assert_eq!(contract.landlord, me, "Seed {seed}");
        assert_eq!(contract.start, MOVE_IN);
        assert_eq!(contract.deposit, Money(28_800));
        let deposit = sim.ledger().balance(&contract.deposit_account());
        assert_eq!(deposit, Some(contract.deposit));
        let stats = contract.stats;
        assert_eq!((stats.charges, stats.on_time), (PAYDAYS + 1, PAYDAYS + 1));
        assert_eq!(stats.paid, weekly.times(PAYDAYS + 1), "Seed {seed}");
        assert_eq!(stats.utilities_paid, contract.utilities.times(PAYDAYS + 1));
        let brought = sim.ledger().inflow(FlowCategory::MovingIn);
        assert_eq!(brought, after_move_in + contract.deposit + weekly);
        assert_eq!(sim.player_tenants().len(), 3);

        let mail: Vec<_> = sim.player_messages().map(|m| &m.kind).collect();
        let moved_in = |k: &&&MessageKind| matches!(k, MessageKind::TenantMovedIn { .. });
        assert_eq!(mail.iter().filter(moved_in).count(), 1);
        let value = sim.satisfaction().0[&contract.id].value_milli;
        println!(
            "Seed {seed}: brachte {brought} mit, nach {PAYDAYS} Zahltagen Mieter {}, Spieler {}, \
             Zufriedenheit {}",
            sim.ledger()
                .balance(&AccountId::Household(contract.tenant))
                .unwrap(),
            sim.player_funds().unwrap(),
            value / 1_000
        );
    }
}

/// Alle Erwartungen des Szenarios auf den Seeds 1–3; sie gelten auch für den neuen Mieter.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn erwartungen_und_kennzahlen() {
    for seed in 1..=3 {
        let (config, registry) = scenario(seed);
        let report = run(&config, &registry).unwrap();
        assert!(
            report.violations.is_empty(),
            "Seed {seed}: {:?}",
            report.violations
        );
        let house = |day: usize| report.days[day].player.as_ref().unwrap().house.unwrap();
        let counts = |day| {
            let h = house(day);
            (h.tenants, h.vacant, h.listed)
        };
        assert_eq!(counts(5), (2, 1, 1), "Seed {seed}");
        assert_eq!(counts(7), (3, 0, 0), "Seed {seed}");
        assert_eq!((house(5).applicants, house(7).applicants), (1, 0));
    }
}

/// Jeder Tick einzeln gerechnet ergibt dasselbe, über Bewerbung, Zusage und Einzug.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn voller_lauf_gleich() {
    let (mut config, registry) = scenario(1);
    config.days = 9;
    let fast = observe(&config, &registry, true).2;
    assert_eq!(fast, observe(&config, &registry, false).2);
}

/// Sieht jemand beim Einzug zu, kommt der neue Mieter mit einem Körper nach Hause, ohne
/// hängenzubleiben, und der Ablauf ist derselbe wie ohne Körper.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn einzug_in_lod0() {
    let (mut config, registry) = scenario(1);
    config.intents.push(ScenarioIntent::Focus {
        at: "8 17:59".into(),
        place: "c_flat_3_living".into(),
    });
    let mut plain = build_world(&config, &registry).unwrap().0;
    config.nav = NavMode::Grid;
    let mut sim = build_world(&config, &registry).unwrap().0;
    sim.run_until(MOVE_IN + 1, true);
    let contracts = sim.contracts().active.values();
    let tenant = contracts.into_iter().find(|c| c.unit.0 == FLAT).unwrap();
    let id = sim.world().resource::<Households>().0[&tenant.tenant].members[0];
    assert!(sim.body(id).is_none(), "er ist noch nicht in der Nähe");
    let mut with_body = 0;
    for minute in 1..=90 {
        let at = MOVE_IN + minute * SimTime::TICKS_PER_MINUTE;
        sim.run_until(at, true);
        plain.run_until(at, true);
        assert_eq!(sim.state_hash_masked(), plain.state_hash_masked(), "{at}");
        with_body += u32::from(sim.body(id).is_some());
    }
    assert!(with_body > 30, "nur {with_body} Minuten mit Körper");
    let stats = sim.nav_stats();
    assert_eq!((stats.stuck(), stats.displaced), (0, 0), "{stats:?}");
}

/// Aus dem Protokoll ergibt sich derselbe Verlauf, mit Inserat und Zusage als Zeilen.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn nachspielen() {
    let mut scenario = ScenarioDef::load(root().join("scenarios/vermietung_29_tage.ron")).unwrap();
    scenario.days = 9;
    let intents = std::mem::take(&mut scenario.intents);
    let registry = content();
    let intents = resolve_intents(&registry, "mini", &intents).unwrap();
    let header = ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(&scenario).unwrap(),
        content_checksum: content_checksum(root().join("content")).unwrap(),
        load_agents: 0,
        nav: NavMode::Off.name().into(),
        start_tick: 0,
        save: None,
    };
    let mut applied = content();
    scenario.apply(&mut applied).unwrap();
    let mut sim = build_world(&RunConfig::from_scenario(&scenario), &applied)
        .unwrap()
        .0;
    let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
    for (tick, intent) in &intents {
        sim.run_until(*tick, true);
        sim.push_intent(*tick, intent.clone()).unwrap();
        writer.intent(*tick, intent).unwrap();
    }
    for at in [MOVE_IN + 1, SimTime::at(9, 0, 0)] {
        sim.run_until(at, true);
        writer.hash(at, sim.state_hash()).unwrap();
    }
    assert!(sim.player_flats().iter().all(|f| f.contract.is_some()));
    let protocol = writer.finish().unwrap();
    let report = replay(&protocol[..], content(), header.content_checksum).unwrap();
    assert_eq!((report.intents, report.hashes), (4, 2));
    assert_eq!(report.divergence, None);
}

/// Mit dem Profil „MVP“ (Notiz 0099): Nach dem Kauf an Tag 8 inseriert er, und am Montag darauf
/// wohnt jemand in C3, auch wenn seine Kasse nach dem Kauf fast leer ist.
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn mit_mvp_profil() {
    let mut registry = content();
    let file = root().join("scenarios/balance_mvp_29_tage.ron");
    let mut scenario = ScenarioDef::load(file).unwrap();
    scenario.intents.push(ScenarioIntent::AdvertiseFlat {
        at: "8 15:00".into(),
        unit: "c_flat_3".into(),
        on: true,
    });
    scenario.apply(&mut registry).unwrap();
    let config = RunConfig::from_scenario(&scenario);
    let mut sim = build_world(&config, &registry).unwrap().0;
    sim.run_until(SimTime::at(12, 12, 0), true);
    assert!(sim.player_house().is_some());
    let all = sim.player_applicants();
    let chosen = all.iter().find(|a| a.can_pay).expect("kann zahlen");
    let accept = Intent::AnswerApplicant {
        applicant: chosen.number,
        accept: true,
    };
    sim.push_intent(sim.now(), accept).unwrap();
    sim.run_until(SimTime::at(21, 9, 0), true);
    let tenants = sim.player_tenants();
    assert_eq!(tenants.len(), 3);
    let new = tenants.iter().find(|c| c.unit.0 == FLAT).unwrap();
    assert_eq!((new.start, new.stats.on_time), (SimTime::at(14, 18, 0), 2));
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}
