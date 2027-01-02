//! Vom Mieter zum Vermieter (M5, Aufgabe 5.7, Notiz 0104) auf den Seeds 1–8: ein Lauf ab Spielstart mit dem
//! Profil „MVP“. Der Spieler arbeitet, zahlt Miete, kauft Haus C, inseriert C3, sagt zu und nimmt
//! nach dem Einzug dreimal Montagsmiete ein. Dazwischen zahlt er eine Reparatur beim neuen Mieter.
//!
//! Mit `debug_assertions` ignoriert; CI führt den Test im Release aus:
//!   cargo test --release -p city_headless --test mieter_zum_vermieter -- --nocapture

use city_content::{Registry, ScenarioDef, ScenarioIntent};
use city_core::{AgentId, Intent, Money, SimTime};
use city_headless::{RunConfig, build_world, run};
use city_sim::components::Needs;
use city_sim::economy::{AccountId, Booking, BookingPurpose, Party};
use city_sim::player::MessageKind;
use city_sim::scheduler::AgentIndex;
use city_sim::{BlockKind, DayPlans, Households, Role, SimWorld, object_id};
use std::ops::RangeInclusive;
use std::path::PathBuf;

const FLAT: &str = "mini/c_flat_3";
/// Der Herd darin ist seit dem Start kaputt.
const STOVE: &str = "c_flat_3_stove";
/// Montag, Tag 8, nach dem ersten Zahltag.
const BOUGHT: SimTime = SimTime::at(7, 14, 1);
/// Samstag, 12:00, wie im Szenario.
const CHOICE: SimTime = SimTime::at(12, 12, 0);
const MOVE_IN: SimTime = SimTime::at(14, 18, 0);
const END: SimTime = SimTime::at(36, 0, 0);
/// Kaltmiete und Nebenkosten von C3 je Woche.
const RENT: Money = Money(16_800);
/// Die Rolle, mit der ein Bewerber Arbeit hat.
const WORKS: &str = "commuter";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scenario(seed: u64) -> ScenarioDef {
    let file = root().join("scenarios/mieter_zum_vermieter_36_tage.ron");
    let mut scenario = ScenarioDef::load(file).unwrap();
    scenario.seed = seed;
    scenario
}

fn applied(scenario: &ScenarioDef) -> (RunConfig, Registry) {
    let mut registry = Registry::load_dir(root().join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    (RunConfig::from_scenario(scenario), registry)
}

fn is_answer(intent: &ScenarioIntent) -> bool {
    matches!(intent, ScenarioIntent::AnswerApplicant { .. })
}

/// Ein Lauf mit allen Buchungen.
struct Story {
    sim: SimWorld,
    bookings: Vec<Booking>,
}

impl Story {
    fn run_until(&mut self, to: SimTime) {
        while self.sim.now() < to {
            let next = self.sim.now() + SimTime::TICKS_PER_DAY / 2;
            self.sim.run_until(next.min(to), true);
            self.bookings.extend(self.sim.drain_bookings());
            assert_eq!(self.sim.ledger().conservation_gap(), Money::ZERO);
        }
    }

    fn done(&self) -> impl Iterator<Item = &Booking> {
        self.bookings.iter().filter(|b| b.result.is_ok())
    }

    /// Zeitpunkt der ersten Nachricht, auf die `found` passt.
    fn mail(&self, found: impl Fn(&MessageKind) -> bool) -> Option<SimTime> {
        let mut all = self.sim.player_messages();
        all.find(|m| found(&m.kind)).map(|m| m.at)
    }
}

/// Der Lauf bis zum Ende und der Bewerber, dem er zusagt: am Samstag der erste, der Arbeit hat und
/// den Einzug zahlen kann.
fn story(seed: u64) -> (Story, u32) {
    let mut scenario = scenario(seed);
    scenario.intents.retain(|i| !is_answer(i));
    let (config, registry) = applied(&scenario);
    let sim = build_world(&config, &registry).unwrap().0;
    let mut story = Story {
        sim,
        bookings: Vec::new(),
    };
    story.run_until(BOUGHT);
    assert!(
        story.sim.player_house().is_none(),
        "Seed {seed}: noch Mieter"
    );
    story.run_until(CHOICE);
    let all = story.sim.player_applicants();
    let mut fit = all.iter().filter(|a| a.can_pay);
    let chosen = fit.find(|a| a.members[0].role == WORKS);
    let applicant = chosen.expect("einer mit Arbeit").number;
    let accept = Intent::AnswerApplicant {
        applicant,
        accept: true,
    };
    story.sim.push_intent(CHOICE, accept).unwrap();
    story.run_until(END);
    (story, applicant)
}

/// Der neue Mieter lebt wie jeder Pendler: mit Rolle, Arbeitsort, Schicht im Tagesplan, Bedürfnissen und Lohn.
fn check_tenant(story: &Story, id: AgentId, account: &AccountId) {
    let world = story.sim.world();
    let agents = &world.resource::<AgentIndex>().0;
    let role = world.get::<Role>(agents[&id]).unwrap();
    assert_eq!(role.role_id, WORKS);
    let older = agents.iter().find_map(|(other, &entity)| {
        let same = world.get::<Role>(entity)?;
        (*other != id && same == role).then_some(entity)
    });
    let older = older.expect("ein Pendler, der schon immer da wohnt");
    let works = |entity| {
        let plans = world.get::<DayPlans>(entity).unwrap();
        let blocks = plans.current.blocks.iter().chain(&plans.next.blocks);
        blocks.filter(|b| b.kind == BlockKind::Work).count()
    };
    assert!(works(agents[&id]) > 0 && works(older) > 0);
    let needs = |entity| world.get::<Needs>(entity).unwrap();
    let (new, old) = (needs(agents[&id]), needs(older));
    assert!(new.values.keys().eq(old.values.keys()));
    let paid: Vec<Money> = story
        .done()
        .filter(|b| b.purpose == BookingPurpose::Wage(id))
        .inspect(|b| assert_eq!(b.to, Party::Account(account.clone())))
        .map(|b| b.amount)
        .collect();
    assert_eq!(paid.len(), 3, "{paid:?}");
    assert!(paid.iter().all(|m| m.is_positive()));
}

fn check(seeds: RangeInclusive<u64>) {
    for seed in seeds {
        let (story, applicant) = story(seed);
        let sim = &story.sim;
        let mine = AccountId::Household(sim.player_household().unwrap());
        let me = Party::Account(mine.clone());

        // Mieter: Er verdient sich den Kauf, Startgeld sind nur 250 €.
        let offer = story.mail(|k| matches!(k, MessageKind::HouseOffer { .. }));
        let bought = story.mail(|k| matches!(k, MessageKind::HouseBought { .. }));
        let (offer, bought) = (offer.unwrap(), bought.unwrap());
        assert!(
            offer < bought && bought.day() == BOUGHT.day(),
            "Seed {seed}"
        );
        let earned: Money = story
            .done()
            .filter(|b| b.to == me && b.at < bought)
            .filter(|b| matches!(b.purpose, BookingPurpose::Wage(_) | BookingPurpose::Gig))
            .map(|b| b.amount)
            .sum();
        assert!(earned.is_positive());

        // Vermieter: C3 ist vermietet, und die Miete kommt jede Woche ganz.
        let contracts = sim.contracts().active.values();
        let contract = contracts.into_iter().find(|c| c.unit.0 == FLAT).unwrap();
        assert_eq!((contract.start, &contract.landlord), (MOVE_IN, &mine));
        let rents: Vec<(SimTime, Money)> = story
            .done()
            .filter(|b| b.to == me)
            .filter(|b| {
                matches!(&b.purpose, BookingPurpose::Rent { contract: c, .. } if *c == contract.id)
            })
            .map(|b| (b.at, b.amount))
            .collect();
        let mondays = (3..=5).map(|week| SimTime::at(week * 7, 8, 0));
        let due = [MOVE_IN].into_iter().chain(mondays).map(|at| (at, RENT));
        assert_eq!(rents, due.collect::<Vec<_>>(), "Seed {seed}");

        // Der Herd: gemeldet beim Einzug, repariert und bezahlt, keine Rechnung offen.
        let stove = object_id("mini", STOVE);
        let reported = story
            .mail(|k| matches!(k, MessageKind::HouseDefect { object, .. } if *object == stove));
        assert_eq!(reported, Some(MOVE_IN), "Seed {seed}");
        let repair = story.done().find(|b| {
            let of_stove =
                matches!(b.purpose, BookingPurpose::Repair { object, .. } if object == stove);
            of_stove && b.from == me
        });
        let repair = repair.expect("bezahlt");
        assert!(
            repair.at < MOVE_IN + 2 * SimTime::TICKS_PER_DAY,
            "Seed {seed}"
        );
        assert_eq!(sim.player_bills().count(), 0);
        assert_eq!(sim.player_house_defects(), []);

        let house = sim.player_house().unwrap();
        assert_eq!(house.open(), Money::ZERO, "Seed {seed}");
        let tenant = AccountId::Household(contract.tenant);
        let members = &sim.world().resource::<Households>().0[&contract.tenant].members;
        check_tenant(&story, members[0], &tenant);
        println!(
            "Seed {seed}: Angebot Tag {}, Kauf Tag {}, vorher verdient {earned}, Bewerber {applicant}, \
             Einzug Tag {}, Herd bezahlt Tag {} ({}), erste Montagsmiete Tag {}, Kasse {}, Mieter {}",
            offer.day() + 1,
            bought.day() + 1,
            contract.start.day() + 1,
            repair.at.day() + 1,
            repair.amount,
            rents[1].0.day() + 1,
            story.sim.player_funds().unwrap(),
            sim.ledger().balance(&tenant).unwrap(),
        );

        // Derselbe Ablauf ganz aus der Datei, mit allen Erwartungen auch für die übrigen Bewohner.
        let mut scenario = scenario(seed);
        for intent in &mut scenario.intents {
            if let ScenarioIntent::AnswerApplicant { applicant: of, .. } = intent {
                // Die Datei nennt für ihren Seed denselben.
                assert!(seed != 1 || *of == applicant, "Seed 1: {applicant}");
                *of = applicant;
            }
        }
        let (config, registry) = applied(&scenario);
        let report = run(&config, &registry).unwrap();
        let violations = &report.violations;
        assert!(violations.is_empty(), "Seed {seed}: {violations:?}");
        let last = report.days.last().unwrap();
        assert_eq!(last.player.as_ref().unwrap().house.unwrap().tenants, 3);
    }
}

// Die Seeds sind vorher festgelegt, nicht ausgesucht. Zwei Tests, damit sie nebeneinander laufen.

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn seeds_1_bis_4() {
    check(1..=4);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release (CI-Job „Simulation“)")]
fn seeds_5_bis_8() {
    check(5..=8);
}
