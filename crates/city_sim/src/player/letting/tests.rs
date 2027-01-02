//! Inserat, Bewerber, Zusage und Einzug in `mini`, von Hand.

use super::*;
use crate::ai::Location;
use crate::components::Needs;
use crate::day_plan::Role;
use crate::maintenance::UnitIndex;
use crate::player::estate::tests::offered_and_owned;
use crate::player::tests::registry;
use crate::player::{Mailbox, PlayerEvent};
use crate::rent::{ContractStatus, EndCause};
use city_core::{FlowCategory, Intent, RepairBy};

const C1: &str = "mini/c_flat_1";
const C3: &str = "mini/c_flat_3";
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const DAY: u64 = SimTime::TICKS_PER_DAY;
/// Kaution 288 €, erste Woche 144 € kalt und 24 € Nebenkosten.
const DEPOSIT: Money = Money(28_800);
const WEEK: Money = Money(16_800);
const UTILITIES: Money = Money(2_400);
const DUE: Money = Money(45_600);
/// Einzug nach dem Kauf am Dienstag der ersten Woche.
const MOVE_IN: SimTime = SimTime::at(7, 18, 0);

struct Landlord {
    sim: SimWorld,
}

/// Hat am Dienstag um halb elf Haus C gekauft, die Kasse ist leer.
fn landlord(registry: &Registry) -> Landlord {
    let sim = offered_and_owned(registry).1;
    Landlord { sim }
}

/// Wohnung C3 ist inseriert, und es ist Freitag um 11 Uhr.
fn with_applicants(registry: &Registry) -> Landlord {
    let mut l = landlord(registry);
    l.advertise(C3, true);
    l.until(SimTime::at(4, 11, 0));
    l
}

/// Der Stand nach jedem Schritt der Neuvermietung, für die Tests der Speicherstände: inseriert,
/// mit Bewerbern, zugesagt, eingezogen.
pub(crate) fn stages(registry: &Registry) -> Vec<(&'static str, SimWorld)> {
    let build = |step: usize| {
        let mut l = landlord(registry);
        l.advertise(C3, true);
        if step > 0 {
            l.until(SimTime::at(4, 11, 0));
        }
        if step > 1 {
            l.promise(C3);
        }
        if step > 2 {
            l.until(MOVE_IN + 20 * MINUTE);
        }
        l.sim
    };
    ["inseriert", "mit Bewerbern", "zugesagt", "eingezogen"]
        .into_iter()
        .enumerate()
        .map(|(step, name)| (name, build(step)))
        .collect()
}

impl Landlord {
    fn until(&mut self, at: SimTime) {
        self.sim.run_until(at, true);
    }

    /// Schickt `intent` und gibt die Antwort darauf zurück.
    fn send(&mut self, intent: Intent) -> PlayerEventKind {
        self.sim.drain_player_events();
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
        let events = self.sim.drain_player_events();
        let mut answers = events.into_iter().filter(|e| e.interaction.is_empty());
        let PlayerEvent { kind, .. } = answers.next().expect("eine Antwort");
        assert_eq!(answers.next(), None);
        kind
    }

    fn advertise(&mut self, unit: &str, on: bool) {
        let unit = unit.to_owned();
        let intent = Intent::AdvertiseFlat {
            unit: unit.clone(),
            on,
        };
        let done = PlayerEventKind::FlatAdvertised { unit, on };
        assert_eq!(self.send(intent), done);
    }

    fn answer(&mut self, applicant: u32, accept: bool) -> PlayerEventKind {
        self.send(Intent::AnswerApplicant { applicant, accept })
    }

    fn applicants(&self, unit: &str) -> Vec<ApplicantView> {
        let all = self.sim.player_applicants().into_iter();
        all.filter(|a| a.unit == unit).collect()
    }

    /// Sagt dem ersten zu, der zahlen kann.
    fn promise(&mut self, unit: &str) -> ApplicantView {
        let mut found = self.applicants(unit).into_iter();
        let found = found.find(|a| a.can_pay).expect("jemand kann zahlen");
        let moves_in_at = Some(next_move_in(self.sim.now(), 18));
        let expected = PlayerEventKind::ApplicantAnswered {
            applicant: found.number,
            moves_in_at,
        };
        assert_eq!(self.answer(found.number, true), expected);
        found
    }

    fn flat(&self, unit: &str) -> FlatView {
        let mut flats = self.sim.player_flats().into_iter();
        flats.find(|f| f.unit == unit).expect("in seinem Haus")
    }

    fn me(&self) -> AccountId {
        AccountId::Household(self.sim.player_household().unwrap())
    }

    fn of(&self, account: &AccountId) -> Money {
        self.sim.ledger().balance(account).unwrap()
    }

    /// Mieter von `unit`.
    fn household(&self, unit: &str) -> Household {
        let contracts = self.sim.contracts();
        let tenant = contracts.active[&contracts.by_unit[&UnitKey(unit.into())]].tenant;
        self.sim.world().resource::<Households>().0[&tenant].clone()
    }

    /// Nachrichten zur Neuvermietung, ohne die über Bewerber.
    fn mail(&self) -> Vec<MessageKind> {
        let all = self.sim.player_messages().map(|m| m.kind.clone());
        all.filter(|kind| {
            matches!(
                kind,
                MessageKind::TenantMovedIn { .. } | MessageKind::TenantCancelled { .. }
            )
        })
        .collect()
    }

    fn vacate(&mut self, unit: &str) {
        let tenant = self.household(unit).id;
        let now = self.sim.now();
        rent::move_out(self.sim.world_mut(), tenant, EndCause::TenantNotice, now);
    }

    fn conserved(&self) {
        assert_eq!(self.sim.ledger().conservation_gap(), Money::ZERO);
    }
}

fn rejected(error: LettingError) -> PlayerEventKind {
    PlayerEventKind::LettingRejected(error)
}

/// Der ganze Weg: Inserat, Bewerber, Zusage, Einzug und die ersten zwei Zahltage, auf den Cent.
#[test]
fn vom_inserat_bis_zur_miete() {
    let registry = registry();
    let mut l = landlord(&registry);
    let flats = l.sim.player_flats();
    let units: Vec<(&str, bool, usize)> = flats
        .iter()
        .map(|f| (f.unit.as_str(), f.contract.is_some(), f.beds))
        .collect();
    let expected = [(C1, true, 3), ("mini/c_flat_2", true, 2), (C3, false, 1)];
    assert_eq!(units, expected);
    assert_eq!((flats[2].weekly_rent, flats[2].deposit), (WEEK, DEPOSIT));

    l.advertise(C3, true);
    let since = l.flat(C3).listing.unwrap().since;
    assert!(l.sim.player_applicants().is_empty());
    l.until(SimTime::at(4, 11, 0));
    let all = l.applicants(C3);
    assert!(all.len() > 1, "{all:?}");
    for a in &all {
        assert_eq!(a.until - a.applied, 3 * DAY);
        assert_eq!(a.applied.tick_of_day(), 10 * HOUR);
        assert!(a.applied > since && a.until > l.sim.now());
        assert_eq!(a.members.len(), 1, "ein Bett");
        assert_eq!(a.due_at_move_in, DUE);
        assert_eq!(a.can_pay, a.savings >= DUE);
        // Auch mit Hilfe der Stadt reicht es für Grundbedarf und Miete.
        assert!(a.weekly_income + a.weekly_benefit >= WEEK + Money(15_000));
    }
    assert!(matches!(
        l.sim.player_messages().last().unwrap().kind,
        MessageKind::Applications { .. }
    ));

    let outside = l.sim.ledger().inflow(FlowCategory::MovingIn);
    assert_eq!(outside, Money::ZERO);
    let chosen = l.promise(C3);
    assert_eq!(l.sim.player_applicants().len(), 1, "die anderen sind weg");
    let (number, name, at) = l.flat(C3).listing.unwrap().promised.unwrap();
    assert_eq!((number, at), (chosen.number, MOVE_IN));
    assert_eq!(name, chosen.members[0].identity.last_name);

    let agents = l.sim.agent_count();
    l.until(MOVE_IN);
    let before = l.of(&l.me());
    assert!(l.flat(C3).contract.is_none());
    l.sim.step();
    l.conserved();
    assert_eq!(l.sim.agent_count(), agents + 1);
    assert_eq!(l.of(&l.me()) - before, WEEK - UTILITIES);
    assert!(l.sim.player_applicants().is_empty());
    let household = l.household(C3);
    let account = AccountId::Household(household.id);
    assert_eq!(l.of(&account), chosen.savings - DUE);
    let moved = l.sim.ledger().inflow(FlowCategory::MovingIn);
    assert_eq!(moved, chosen.savings);

    let flat = l.flat(C3);
    assert_eq!(flat.listing, None);
    let contract = l.sim.contracts().active[&flat.contract.unwrap()].clone();
    assert_eq!(contract.landlord, l.me());
    assert_eq!(l.of(&contract.deposit_account()), DEPOSIT);
    assert_eq!(
        (contract.start, contract.status),
        (MOVE_IN, ContractStatus::Active)
    );
    assert_eq!(contract.paid_until, Some(SimTime::at(14, 8, 0)));
    assert!(contract.housing_benefit);
    let letter = MessageKind::TenantMovedIn {
        contract: contract.id,
        unit: C3.into(),
        tenant: name,
        deposit: DEPOSIT,
        rent: WEEK,
    };
    assert_eq!(l.mail(), [letter]);

    let id = household.members[0];
    let entity = l.sim.world().resource::<AgentIndex>().0[&id];
    let person = chosen.members[0].clone();
    let world = l.sim.world();
    assert_eq!(world.get::<Identity>(entity), Some(&person.identity));
    assert_eq!(world.get::<Personality>(entity), Some(&person.personality));
    assert_eq!(world.get::<Role>(entity).unwrap().role_id, person.role);
    assert!(crate::household::pantry_stock(world, household.id) > 0);
    // Er kommt von draußen und ist bald zu Hause.
    let units = world.resource::<UnitIndex>();
    let home = units.unit_of(household.home.unwrap());
    let place = |l: &Landlord| l.sim.world().get::<Location>(entity).unwrap().place;
    assert_ne!(units.unit_of(place(&l)), home);
    l.until(MOVE_IN + 2 * HOUR);
    let at_home = l.sim.world().resource::<UnitIndex>().unit_of(place(&l));
    assert_eq!(at_home, home);

    for (week, charges) in [(2, 2), (3, 3)] {
        l.until(SimTime::at(7 * week, 8, 0));
        l.sim.step();
        let stats = l.sim.contracts().active[&contract.id].stats;
        assert_eq!((stats.charges, stats.on_time), (charges, charges));
        assert_eq!(stats.paid, WEEK.times(charges));
        l.conserved();
    }
    let needs = l.sim.world().get::<Needs>(entity).unwrap();
    assert!(needs.values["hunger"] > 20.0, "{needs:?}");
    // Nun wird er bewertet wie jeder Mieter.
    let satisfaction = l.sim.satisfaction().0.get(&contract.id);
    assert!(satisfaction.unwrap().value_milli > 80_000);
}

/// Ohne Haus, für fremde, vermietete und zugesagte Wohnungen geht es nicht, und keine Absage
/// ändert etwas. Ein Bewerber ohne genug Erspartes bekommt keine Zusage.
#[test]
fn was_nicht_geht() {
    let registry = registry();
    let mut offered = Landlord {
        sim: offered_and_owned(&registry).0,
    };
    let list = |unit: &str| Intent::AdvertiseFlat {
        unit: unit.into(),
        on: true,
    };
    assert!(offered.sim.player_flats().is_empty());
    assert_eq!(offered.send(list(C3)), rejected(LettingError::NotYours));

    let mut l = landlord(&registry);
    for unit in ["mini/b_flat_1", "mini/c_flat_9", "c_flat_3", ""] {
        assert_eq!(
            l.send(list(unit)),
            rejected(LettingError::NotYours),
            "{unit}"
        );
    }
    assert_eq!(l.send(list(C1)), rejected(LettingError::Let));
    assert_eq!(l.answer(1, true), rejected(LettingError::NoApplicant));
    assert_eq!(*l.sim.world().resource::<Letting>(), Letting::default());

    l.advertise(C3, true);
    l.until(SimTime::at(4, 11, 0));
    // Zweimal inserieren lässt Bewerber und Beginn stehen.
    let before = l.sim.world().resource::<Letting>().clone();
    l.advertise(C3, true);
    assert_eq!(*l.sim.world().resource::<Letting>(), before);

    let first = l.applicants(C3)[0].number;
    let letting = &mut l.sim.world_mut().resource_mut::<Letting>();
    let listing = letting.listings.get_mut(&UnitKey(C3.into())).unwrap();
    listing.applicants[0].savings = DUE - Money(1);
    assert!(!l.applicants(C3)[0].can_pay);
    let error = LettingError::CannotPay { needed: DUE };
    assert_eq!(l.answer(first, true), rejected(error));
    let unchanged = l.applicants(C3).len();
    assert_eq!(
        unchanged,
        before.listings[&UnitKey(C3.into())].applicants.len()
    );

    let chosen = l.promise(C3);
    let off = Intent::AdvertiseFlat {
        unit: C3.into(),
        on: false,
    };
    for intent in [list(C3), off] {
        assert_eq!(l.send(intent), rejected(LettingError::Promised));
    }
    for number in [first, chosen.number] {
        assert_eq!(l.answer(number, false), rejected(LettingError::NoApplicant));
    }
}

/// Wer keine Antwort bekommt, springt nach drei Tagen ab, und neue kommen nach. Abgelehnte und
/// ein zurückgezogenes Inserat kosten nichts, und niemand zieht ein.
#[test]
fn niemand_ausgewaehlt() {
    let registry = registry();
    let mut l = with_applicants(&registry);
    let waiting = l.applicants(C3);
    let rejected = waiting[0].number;
    let gone = PlayerEventKind::ApplicantAnswered {
        applicant: rejected,
        moves_in_at: None,
    };
    assert_eq!(l.answer(rejected, false), gone);
    assert_eq!(l.applicants(C3).len(), waiting.len() - 1);

    let last = waiting.last().unwrap();
    l.until(last.until);
    assert!(l.applicants(C3).iter().any(|a| a.number == last.number));
    l.sim.step();
    assert!(l.applicants(C3).iter().all(|a| a.number > last.number));
    l.until(SimTime::at(21, 11, 0));
    let later = l.applicants(C3);
    assert!(!later.is_empty() && later[0].number > last.number);
    assert_eq!(l.flat(C3).contract, None);

    l.advertise(C3, false);
    l.advertise(C3, false);
    assert!(l.sim.player_applicants().is_empty());
    assert_eq!(l.flat(C3).listing, None);
    l.until(SimTime::at(29, 9, 0));
    assert!(l.sim.player_applicants().is_empty());
    assert_eq!(l.sim.ledger().inflow(FlowCategory::MovingIn), Money::ZERO);
    assert_eq!(l.mail(), []);

    // Danach geht es wieder von vorn.
    l.advertise(C3, true);
    l.until(SimTime::at(32, 11, 0));
    assert!(l.applicants(C3).iter().all(|a| a.number > later[0].number));
    l.promise(C3);
    l.until(SimTime::at(35, 18, 0) + 1);
    assert!(l.flat(C3).contract.is_some());
    l.conserved();
}

/// Geht das Haus zurück, fallen Inserat und Zusage weg: Niemand zieht ein, kein Cent ist
/// geflossen. Kauft er es wieder, kann er neu inserieren.
#[test]
fn rueckgabe_des_hauses() {
    let mut registry = registry();
    registry.balance.estate.weekly_rate = Money(150_000);
    for promised in [false, true] {
        let mut l = landlord(&registry);
        l.until(SimTime::at(16, 11, 0));
        l.advertise(C3, true);
        l.until(SimTime::at(20, 11, 0));
        let last = l.applicants(C3).last().unwrap().number;
        if promised {
            l.promise(C3);
        }
        assert!(l.sim.player_house().is_some());
        l.until(SimTime::at(21, 8, 0) + 1);
        assert!(l.sim.player_house().is_none());
        assert!(l.sim.player_flats().is_empty() && l.sim.player_applicants().is_empty());
        let answer = l.answer(last, true);
        assert_eq!(answer, rejected(LettingError::NoApplicant));
        l.until(SimTime::at(23, 11, 0));
        assert_eq!(l.sim.ledger().inflow(FlowCategory::MovingIn), Money::ZERO);
        let contracts = l.sim.contracts();
        assert!(!contracts.by_unit.contains_key(&UnitKey(C3.into())));
        l.conserved();

        let me = l.me();
        let now = l.sim.now();
        fund(l.sim.world_mut(), &me, Money(1_000_000), now);
        crate::player::estate::buy(l.sim.world_mut(), now).unwrap();
        l.advertise(C3, true);
        l.until(SimTime::at(27, 11, 0));
        assert!(l.applicants(C3)[0].number > last, "Nummern gelten einmal");
    }
}

/// Zwei freie Wohnungen zugleich: Jede hat ihre Bewerber, und beide Haushalte ziehen im selben
/// Tick ein. In der großen wohnen auch Familien.
#[test]
fn zwei_wohnungen_zugleich() {
    let registry = registry();
    let mut l = landlord(&registry);
    l.vacate(C1);
    l.advertise(C1, true);
    l.advertise(C3, true);
    let mut sizes = BTreeSet::new();
    for day in 2..=12 {
        l.until(SimTime::at(day, 11, 0));
        sizes.extend(l.applicants(C1).iter().map(|a| a.members.len()));
        assert!(l.applicants(C3).iter().all(|a| a.members.len() == 1));
    }
    assert!(sizes.iter().max() > Some(&1) && sizes.iter().max() <= Some(&3));
    let (big, small) = (l.applicants(C1), l.applicants(C3));
    let numbers: BTreeSet<u32> = big.iter().chain(&small).map(|a| a.number).collect();
    assert_eq!(numbers.len(), big.len() + small.len());
    let names = big
        .iter()
        .chain(&small)
        .map(|a| &a.members[0].identity.last_name);
    assert_eq!(names.collect::<BTreeSet<_>>().len(), numbers.len());

    let chosen = [l.promise(C1), l.promise(C3)];
    l.until(SimTime::at(14, 18, 0) + 1);
    l.conserved();
    let [a, b] = [C1, C3].map(|unit| l.household(unit));
    assert_ne!(a.id, b.id);
    assert_eq!(a.members.len(), chosen[0].members.len());
    let ids = [C1, C3].map(|unit| l.flat(unit).contract.unwrap());
    assert_ne!(ids[0], ids[1]);
    let savings: Money = chosen.iter().map(|a| a.savings).sum();
    assert_eq!(l.sim.ledger().inflow(FlowCategory::MovingIn), savings);
    assert_eq!(l.sim.player_tenants().len(), 3);
    l.until(SimTime::at(21, 9, 0));
    for id in ids {
        assert_eq!(l.sim.contracts().active[&id].stats.on_time, 2);
    }
    l.conserved();
}

/// Der neue Mieter zieht wieder aus wie jeder andere, und die Wohnung ist wieder frei. Ein
/// Mangel von vor seinem Einzug zählt erst ab dem Einzug gegen den Vermieter.
#[test]
fn mieterwechsel() {
    let registry = registry();
    let mut l = with_applicants(&registry);
    l.promise(C3);
    l.until(MOVE_IN + 1);
    let first = l.flat(C3).contract.unwrap();
    let household = l.household(C3);
    l.until(SimTime::at(9, 12, 0));
    l.vacate(C3);
    l.conserved();
    assert_eq!(l.flat(C3).contract, None);
    assert_eq!(l.of(&AccountId::RentDeposit(first)), Money::ZERO);
    assert_eq!(l.of(&AccountId::Household(household.id)), Money::ZERO);

    l.advertise(C3, true);
    l.until(SimTime::at(13, 11, 0));
    l.promise(C3);
    l.until(SimTime::at(14, 18, 0) + 1);
    let second = l.flat(C3).contract.unwrap();
    assert_ne!(first, second);
    assert_ne!(l.household(C3).id, household.id);
    l.conserved();
}

/// Passt beim Einzug etwas nicht mehr, hier die Miete nach geändertem Content, platzt er: Er
/// bekommt Post, und das Inserat hängt wieder.
#[test]
fn einzug_platzt() {
    let registry = registry();
    let mut l = with_applicants(&registry);
    let chosen = l.promise(C3);
    let rules = &mut l.sim.world_mut().resource_mut::<LettingRules>();
    let flat = rules.flats.get_mut(&UnitKey(C3.into())).unwrap();
    flat.terms.cold_rent = Money(1_000_000);
    l.until(MOVE_IN + 1);
    let letter = MessageKind::TenantCancelled {
        unit: C3.into(),
        tenant: chosen.members[0].identity.last_name.clone(),
    };
    assert_eq!(l.mail(), [letter]);
    let flat = l.flat(C3);
    assert_eq!(flat.contract, None);
    assert_eq!(flat.listing.unwrap().promised, None);
    assert_eq!(l.sim.ledger().inflow(FlowCategory::MovingIn), Money::ZERO);
    l.until(SimTime::at(11, 11, 0));
    assert!(!l.applicants(C3).is_empty());
}

/// Der Ruf: Mit unzufriedenen Mietern melden sich weniger, aber nie grundsätzlich niemand.
#[test]
fn ruf_des_vermieters() {
    let registry = registry();
    let mut l = landlord(&registry);
    l.until(SimTime::at(2, 9, 0));
    let house: Vec<ContractId> = l.sim.player_tenants().iter().map(|c| c.id).collect();
    for (value, most) in [(100, 4), (75, 3), (51, 3), (50, 2), (25, 1), (0, 1)] {
        let all = &mut l.sim.world_mut().resource_mut::<Satisfaction>().0;
        for (id, tenant) in all.iter_mut() {
            // Mieter anderer Häuser zählen nicht.
            tenant.value_milli = if house.contains(id) { value * 1_000 } else { 0 };
        }
        assert_eq!(most_today(l.sim.world(), 4), most, "{value} Punkte");
    }
    l.sim.world_mut().resource_mut::<Satisfaction>().0.clear();
    assert_eq!(most_today(l.sim.world(), 4), 4, "Startwert 80");
}

/// Voller Lauf und Ereignissprung sind gleich, über Bewerbung, Zusage und Einzug, und derselbe
/// Lauf ergibt zweimal dasselbe.
#[test]
fn voller_lauf_gleich() {
    let registry = registry();
    let hashes = [true, true, false].map(|fast| {
        let mut l = landlord(&registry);
        l.advertise(C3, true);
        l.sim.run_until(SimTime::at(2, 11, 0), true);
        l.sim.run_until(SimTime::at(3, 11, 0), fast);
        let early = l.sim.state_hash();
        l.sim.run_until(SimTime::at(6, 11, 0), true);
        l.promise(C3);
        l.sim.run_until(SimTime::at(7, 17, 0), true);
        l.sim.run_until(SimTime::at(8, 9, 0), fast);
        (early, l.sim.state_hash())
    });
    assert_eq!(hashes[0], hashes[1]);
    assert_eq!(hashes[0], hashes[2]);
}

/// Der nächste Montag um 18 Uhr, auch am Montag selbst noch davor.
#[test]
fn einzug_am_montag() {
    for (now, day) in [
        (SimTime::at(0, 0, 0), 0),
        (SimTime::at(4, 11, 0), 7),
        (SimTime::at(7, 17, 59), 7),
        (SimTime::at(7, 18, 0), 14),
        (SimTime::at(13, 23, 0), 14),
    ] {
        assert_eq!(next_move_in(now, 18), SimTime::at(day, 18, 0), "{now:?}");
    }
}

/// Wer nie inseriert, hat nichts im Zustand, auch nicht als Hausbesitzer.
#[test]
fn ohne_inserat_kein_hash() {
    let registry = registry();
    let mut l = landlord(&registry);
    l.until(SimTime::at(3, 11, 0));
    let letting = l.sim.world().resource::<Letting>();
    let mut h = StateHasher::default();
    letting.hash_into(&mut h);
    assert_eq!(h.finish(), StateHasher::default().finish());
    let mailbox = l.sim.world().resource::<Mailbox>();
    let about = |m: &crate::player::Message| matches!(m.kind, MessageKind::Applications { .. });
    assert!(!mailbox.messages.iter().any(about));
}

/// Inserieren, zu- und absagen und die Miete nachzahlen geht auch im Autopilot, und er bekommt
/// dort genauso eine Antwort. Der Autopilot bleibt an.
#[test]
fn antwort_im_autopilot() {
    let registry = registry();
    let mut l = landlord(&registry);
    let now = l.sim.now();
    l.sim.push_intent(now, Intent::SetAutopilot(true)).unwrap();
    l.sim.step();
    l.advertise(C3, true);
    l.until(SimTime::at(4, 11, 0));
    l.promise(C3);
    assert_eq!(l.answer(99, false), rejected(LettingError::NoApplicant));
    let nothing = PlayerEventKind::ArrearsPaid {
        paid: Money::ZERO,
        arrears: Money::ZERO,
    };
    let amount = Money(1);
    assert_eq!(l.send(Intent::PayArrears { amount }), nothing);
    assert!(l.sim.autopilot());
}

/// In die Wohnung mit einem Mangel zieht jemand ein und meldet ihn sofort. Hat der Spieler ihn
/// übersehen, erfährt er so davon. Hat er ihn entdeckt und etwas entschieden, gilt das weiter. In
/// beiden Fällen kommt genau ein Brief.
#[test]
fn einzug_mit_mangel() {
    let registry = registry();
    let object = crate::population::object_id("mini", "c_flat_3_bed_1");
    for seen in [false, true] {
        let mut l = with_applicants(&registry);
        assert!(l.sim.fail_object_for_test(object));
        if seen {
            crate::player::tests::stand_in(&mut l.sim, "c_flat_3_bedroom");
            l.sim.step();
            let by = RepairBy::Myself;
            let decide = Intent::DecideRepair { object, by };
            assert_eq!(l.send(decide), PlayerEventKind::RepairDecided { by });
        }
        l.promise(C3);
        let known = |l: &Landlord| l.sim.player_house_defects();
        let letters = |l: &Landlord| {
            let all = l.sim.player_messages();
            all.filter(|m| matches!(m.kind, MessageKind::HouseDefect { .. }))
                .count()
        };
        l.until(MOVE_IN);
        assert_eq!((known(&l).len(), letters(&l)), (usize::from(seen), 0));
        let before = known(&l);
        for at in [MOVE_IN + 1, MOVE_IN + 20 * MINUTE, MOVE_IN + DAY] {
            l.until(at);
            assert_eq!((known(&l).len(), letters(&l)), (1, 1), "{at}");
            assert!(!seen || known(&l)[0].state == before[0].state);
        }
        assert!(l.flat(C3).contract.is_some());
        let defects = l.sim.world().resource::<Defects>();
        let report = defects.open_at(object).unwrap().report.clone().unwrap();
        assert_eq!(report.household, Some(l.household(C3).id));
        assert_eq!((report.reported_at, report.deadline), (MOVE_IN, None));
        let player = l.sim.player().unwrap();
        let own = crate::player::estate::repair::own_object(l.sim.world(), player);
        assert_eq!(own, seen.then_some(object));
    }
}
