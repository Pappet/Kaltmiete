//! Die Vertretung im Viertel `mini`: Kiosk und Bäckerei haben je zwei Stammkräfte und sechs
//! Arbeitslose drumherum. Krank wird jemand hier auf Zuruf; der Weg dorthin steht in
//! `status`, der ganze Lauf mit kalter Wohnung in `city_headless/tests/vertretung.rs`.

use super::*;
use crate::business::{BusinessDay, WindowPhase};
use crate::execution::CurrentTask;
use crate::objects::ActiveInteraction;
use crate::player::tests::{START, registry, stand_in};
use crate::player::{GigView, GigWork, MessageKind};
use crate::population::object_id;
use crate::status::{StatusSource, on_sick_leave, set_status};
use city_content::PlayerStartDef;
use city_core::Intent;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const BOARD: &str = "community_board";
/// Wochenlohn 520 € durch sechs Schichten.
const KIOSK_SHIFT: Money = Money(8_667);

fn at(day: u64, h: u64, m: u64) -> SimTime {
    SimTime::at(day, h, m)
}

fn kiosk() -> AccountId {
    AccountId::business("mini", "kiosk")
}

fn bakery() -> AccountId {
    AccountId::business("mini", "bakery")
}

fn world_at(until: SimTime) -> SimWorld {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim.run_until(until, true);
    sim
}

/// Alle mit dieser Rolle, nach ID.
fn with_role(sim: &SimWorld, role: &str) -> Vec<AgentId> {
    let world = sim.world();
    let agents = world.resource::<AgentIndex>().0.iter();
    agents
        .filter(|&(_, &e)| world.get::<Role>(e).is_some_and(|r| r.role_id == role))
        .map(|(&id, _)| id)
        .collect()
}

fn entity(sim: &SimWorld, id: AgentId) -> Entity {
    sim.world().resource::<AgentIndex>().0[&id]
}

/// Macht alle mit dieser Rolle so krank, dass sie die nächste Schicht absagen.
fn fall_ill(sim: &mut SimWorld, role: &str) {
    for id in with_role(sim, role) {
        ill(sim, id);
    }
}

fn ill(sim: &mut SimWorld, id: AgentId) {
    let e = entity(sim, id);
    assert!(set_status(
        sim.world_mut(),
        e,
        "cold",
        1.0,
        StatusSource::Test
    ));
}

fn state(sim: &SimWorld) -> &Substitutes {
    substitutes(sim.world())
}

/// Wer bei `account` den Laden öffnet.
fn covering(sim: &SimWorld, account: &AccountId) -> Option<(AgentId, Stint)> {
    let mut stints = state(sim).active.iter();
    let found = stints.find(|(_, s)| s.business == *account && s.covers);
    found.map(|(&id, s)| (id, s.clone()))
}

fn day_of<'a>(sim: &'a SimWorld, account: &AccountId, day: u64) -> &'a BusinessDay {
    &sim.world().resource::<Businesses>().by_account[account].days[&day]
}

fn balance(sim: &SimWorld, account: &AccountId) -> Money {
    sim.world().resource::<Ledger>().balance(account).unwrap()
}

fn household_of(sim: &SimWorld, id: AgentId) -> AccountId {
    household_account(sim.world(), entity(sim, id)).unwrap()
}

/// Lohnbuchungen an `id`.
fn wages(sim: &SimWorld, id: AgentId) -> Vec<Money> {
    let log = sim.world().resource::<Bookings>().iter();
    log.filter(|b| b.purpose == BookingPurpose::Wage(id) && b.result.is_ok())
        .map(|b| b.amount)
        .collect()
}

fn assert_sound(sim: &SimWorld) {
    let world = sim.world();
    assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
    assert_eq!(
        *world.resource::<BusinessStaff>(),
        BusinessStaff::rebuild(world)
    );
    let found = crate::goods::world_invariant_violations(world);
    assert_eq!(found, Vec::<String>::new());
}

/// Die Abnahme: Ist das Personal krank, öffnet der Betrieb mit Vertretung, in beiden Läden.
/// Sie kommt aus den Arbeitslosen, steht zur Öffnung da und bekommt am Ende ihren Lohn.
#[test]
fn oeffnet_mit_vertretung() {
    for (role, account, shift, wage) in [
        ("shopkeeper", kiosk(), (8, 18), KIOSK_SHIFT),
        // 560 € für 53 Stunden in der Woche, acht davon.
        ("baker", bakery(), (5, 13), Money(8_453)),
    ] {
        let mut sim = world_at(at(0, 20, 0));
        fall_ill(&mut sim, role);
        // Gemeldet wird drei Stunden vor der Schicht, bei ±10 Minuten Abweichung.
        sim.run_until(at(1, shift.0 - 2, 30), true);
        let (id, stint) = covering(&sim, &account).expect("jemand springt ein");
        assert!(with_role(&sim, "unemployed").contains(&id), "{role}");
        assert_eq!(stint.role.role_id, role);
        let near = |t: SimTime, h| t.ticks().abs_diff(at(1, h, 0).ticks()) <= 10 * MINUTE;
        assert!(
            near(stint.start, shift.0) && near(stint.end, shift.1),
            "{stint:?}"
        );
        assert_eq!(sim.business_closed_on(&account, 1), Some(false));
        assert_sound(&sim);

        sim.run_until(stint.start + 15 * MINUTE, true);
        let here = sim.world().get::<Location>(entity(&sim, id)).unwrap().place;
        assert!(
            works_at(sim.world(), &stint, here),
            "{role}: pünktlich im Laden"
        );
        let (shop, home) = (balance(&sim, &account), household_of(&sim, id));
        assert!(wages(&sim, id).is_empty());

        sim.run_until(stint.end + HOUR, true);
        let paid = wages(&sim, id);
        let [paid] = paid[..] else {
            panic!("ein Lohn: {paid:?}");
        };
        // Ganz pünktlich muss er nicht sein; bezahlt wird, was er da war.
        assert!(paid <= wage && paid >= wage - Money(100), "{role}: {paid}");
        let counters = state(&sim).counters[&account];
        assert_eq!((counters.shifts, counters.wages), (1, paid));
        assert!(balance(&sim, &home).is_positive());
        assert!(balance(&sim, &account) != shop, "der Betrieb zahlt");
        // Danach ist er wieder, wer er war.
        assert!(state(&sim).active.is_empty());
        assert_eq!(
            crate::ai::agent_role(sim.world(), entity(&sim, id))
                .unwrap()
                .0
                .role_id,
            "unemployed"
        );
        assert!(day_of(&sim, &account, 1).open_minutes >= 355, "{role}");
        assert_sound(&sim);
    }
}

/// Fällt nur eine von zwei Stammkräften aus, kommt niemand: Der Laden ist ja offen. Und ohne
/// Ausfall steht im Zustand nichts.
#[test]
fn nur_wenn_alle_fehlen() {
    let mut sim = world_at(at(0, 20, 0));
    let first = with_role(&sim, "shopkeeper")[0];
    ill(&mut sim, first);
    sim.run_until(at(1, 12, 0), true);
    assert!(on_sick_leave(sim.world(), entity(&sim, first), 1));
    assert_eq!(*state(&sim), Substitutes::default());
    assert_eq!(sim.business_closed_on(&kiosk(), 1), Some(false));
}

/// Zieht das ganze Personal weg, kommt noch am selben Tag jemand, frühestens eine Stunde
/// später, und danach jeden Tag jemand anderes.
#[test]
fn nach_dem_wegzug_taeglich() {
    let mut sim = world_at(at(1, 10, 0));
    for id in with_role(&sim, "shopkeeper") {
        assert!(sim.despawn_agent(id));
    }
    let (first, stint) = covering(&sim, &kiosk()).expect("für den Rest des Tages");
    assert_eq!(stint.start, at(1, 11, 0));
    let spans = |sim: &SimWorld| -> Vec<(SimTime, SimTime)> {
        let windows = day_of(sim, &kiosk(), 1).windows.values().flatten();
        windows.map(|w| (w.window.opens, w.window.closes)).collect()
    };
    let now = at(1, 10, 0);
    assert_eq!(
        spans(&sim),
        [
            (at(1, 8, 0), now + 1),
            (at(1, 11, 0), stint.end.min(at(1, 18, 0)))
        ]
    );
    sim.run_until(at(1, 10, 30), true);
    let phases = day_of(&sim, &kiosk(), 1).windows.values().flatten();
    let phases: Vec<WindowPhase> = phases.map(|w| w.phase).collect();
    assert_eq!(phases, [WindowPhase::Done, WindowPhase::Open]);
    sim.run_until(at(1, 19, 0), true);
    assert_eq!(wages(&sim, first).len(), 1);

    let mut came = vec![first];
    for day in 2..6 {
        sim.run_until(at(day, 12, 0), true);
        assert!(day_of(&sim, &kiosk(), day).is_open(sim.now()), "Tag {day}");
        let stints = state(&sim).active.iter();
        let today = stints.filter(|(_, s)| s.start.day() == day);
        came.extend(today.map(|(&id, _)| id));
        assert_sound(&sim);
    }
    assert_eq!(came.len(), 5);
    let different: BTreeSet<AgentId> = came.iter().copied().collect();
    assert!(different.len() >= 4, "{came:?}");
}

/// Ein Betrieb, der nie Personal hatte, bekommt auch keine Aushilfe.
#[test]
fn nie_personal_keine_aushilfe() {
    let mut registry = registry();
    registry
        .replace_household_role("mini", "shopkeeper", "unemployed")
        .unwrap();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    sim.run_until(at(2, 12, 0), true);
    assert_eq!(*state(&sim), Substitutes::default());
    assert_eq!(sim.business_closed_on(&kiosk(), 2), Some(true));
}

/// Auch wer schon krank ist, wenn er wegzieht, hinterlässt eine freie Stelle.
#[test]
fn krank_weggezogen() {
    let mut sim = world_at(at(0, 20, 0));
    fall_ill(&mut sim, "shopkeeper");
    sim.run_until(at(1, 20, 0), true);
    for id in with_role(&sim, "shopkeeper") {
        sim.despawn_agent(id);
    }
    assert!(state(&sim).vacant.contains(&kiosk()));
    sim.run_until(at(2, 12, 0), true);
    assert!(day_of(&sim, &kiosk(), 2).is_open(sim.now()));
}

/// Wird die Aushilfe krank, bevor sie anfängt, kommt jemand anderes. Ist niemand übrig, bleibt
/// der Laden zu.
#[test]
fn aushilfe_wird_krank() {
    let mut sim = world_at(at(1, 10, 0));
    for id in with_role(&sim, "shopkeeper") {
        sim.despawn_agent(id);
    }
    sim.run_until(at(1, 20, 0), true);
    let (first, stint) = covering(&sim, &kiosk()).expect("für morgen");
    assert_eq!(stint.start.day(), 2);
    ill(&mut sim, first);
    sim.run_until(at(2, 6, 0), true);
    // Für übermorgen ist auch schon jemand eingeteilt.
    let today = |(_, s): &(&AgentId, &Stint)| s.business == kiosk() && s.start.day() == 2;
    let second = *state(&sim).active.iter().find(today).expect("Ersatz").0;
    assert_ne!(first, second);
    assert_sound(&sim);
    sim.run_until(at(2, 20, 0), true);
    assert!(wages(&sim, first).iter().all(|w| *w < KIOSK_SHIFT));
    // Er kann auch schon am Tag davor eingesprungen sein.
    assert!(wages(&sim, second).last().unwrap() > &Money(8_000));

    fall_ill(&mut sim, "unemployed");
    sim.run_until(at(3, 12, 0), true);
    assert_eq!(covering(&sim, &kiosk()), None);
    assert_eq!(sim.business_closed_on(&kiosk(), 3), Some(true));
}

/// Zieht die Aushilfe mitten in der Schicht weg, bekommt ihr Haushalt den Lohn bis dahin, und
/// jemand anderes macht weiter.
#[test]
fn aushilfe_zieht_weg() {
    let mut sim = world_at(at(0, 20, 0));
    fall_ill(&mut sim, "shopkeeper");
    sim.run_until(at(1, 13, 0), true);
    let (first, _) = covering(&sim, &kiosk()).unwrap();
    assert!(sim.despawn_agent(first));
    let paid = wages(&sim, first);
    assert_eq!(paid.len(), 1);
    assert!(paid[0] > Money(4_000) && paid[0] < Money(4_500), "{paid:?}");
    let (second, stint) = covering(&sim, &kiosk()).unwrap();
    assert_ne!(first, second);
    assert_eq!(stint.start, at(1, 14, 0));
    sim.run_until(at(1, 20, 0), true);
    assert_eq!(wages(&sim, second).len(), 1);
    assert_sound(&sim);
}

/// Der Ereignissprung rechnet dasselbe wie der volle Lauf, mit Krankheit, Wegzug und Ersatz.
#[test]
fn ereignissprung() {
    let run = |fast: bool| {
        let mut sim = world_at(at(0, 20, 0));
        fall_ill(&mut sim, "shopkeeper");
        sim.run_until(at(1, 13, 0), fast);
        let (id, _) = covering(&sim, &kiosk()).unwrap();
        sim.despawn_agent(id);
        for id in with_role(&sim, "shopkeeper") {
            sim.despawn_agent(id);
        }
        let mut hashes = Vec::new();
        for hour in [14, 16, 19, 29, 33] {
            sim.run_until(at(1, 0, 0) + hour * HOUR, fast);
            hashes.push(sim.state_hash());
        }
        hashes
    };
    assert_eq!(run(true), run(false));
}

/// Jedes Feld zählt für den Hash, der leere Zustand nicht.
#[test]
fn hash_sieht_alles() {
    let hash = |s: &Substitutes| {
        let mut h = StateHasher::default();
        s.hash_into(&mut h);
        h.finish()
    };
    let role = Role {
        role_id: "shopkeeper".into(),
        workplace: Some(PlaceId(3)),
    };
    let stint = Stint::new(kiosk(), role, at(1, 8, 0), at(1, 18, 0));
    let id = AgentId(7);
    let base = Substitutes {
        active: BTreeMap::from([(id, stint)]),
        vacant: BTreeSet::from([bakery()]),
        counters: BTreeMap::from([(kiosk(), SubstituteCounters::default())]),
    };
    let edits: [fn(&mut Substitutes, &mut Stint); 13] = [
        |_, s| s.business = bakery(),
        |_, s| s.role.role_id = "baker".into(),
        |_, s| s.role.workplace = None,
        |_, s| s.start = at(1, 9, 0),
        |_, s| s.end = at(1, 17, 0),
        |_, s| s.covers = false,
        |_, s| s.since = Some(at(1, 8, 0)),
        |_, s| s.worked = 5,
        |_, s| s.left = at(1, 12, 0),
        |b, _| b.vacant = BTreeSet::from([kiosk()]),
        |b, _| b.vacant.clear(),
        |b, _| b.counters.get_mut(&kiosk()).unwrap().shifts = 1,
        |b, _| b.counters.get_mut(&kiosk()).unwrap().wages = Money(1),
    ];
    let mut seen = BTreeSet::from([hash(&base), hash(&Substitutes::default())]);
    for edit in edits {
        let mut changed = base.clone();
        let mut stint = changed.active.remove(&id).unwrap();
        edit(&mut changed, &mut stint);
        changed.active.insert(id, stint);
        seen.insert(hash(&changed));
    }
    assert_eq!(seen.len(), 15);
    assert_eq!(
        hash(&Substitutes::default()),
        StateHasher::default().finish()
    );
}

// ---------------------------------------------------------------------------
// Der Spieler
// ---------------------------------------------------------------------------

struct Helper {
    sim: SimWorld,
    id: AgentId,
}

/// Der Spieler zieht am Abend ein, und das Personal mit `role` ist krank. Es ist 05:30 (Kiosk)
/// oder 03:00 (Bäckerei): Der Aushang hängt.
fn posted(role: &str, def: &PlayerStartDef) -> Helper {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    let id = sim
        .run_to_entry(&registry, "mini", def, at(0, 20, 0), |_| {})
        .unwrap();
    fall_ill(&mut sim, role);
    let posted = if role == "baker" {
        at(1, 3, 0)
    } else {
        at(1, 5, 30)
    };
    sim.run_until(posted, true);
    Helper { sim, id }
}

impl Helper {
    fn entity(&self) -> Entity {
        entity(&self.sim, self.id)
    }

    /// Der Aushang oder die angenommene Vertretung.
    fn shift(&self) -> Option<GigView> {
        let mut gigs = self.sim.player_gigs().into_iter();
        gigs.find(|g| matches!(g.work, GigWork::Shift { .. }))
    }

    fn open(&self) -> Vec<String> {
        let options = self
            .sim
            .player_options(object_id("mini", BOARD))
            .into_iter();
        let open = options.filter(|o| o.blocked.is_none());
        open.map(|o| o.interaction).collect()
    }

    /// Tut es am Brett bis zum Ende.
    fn at_board(&mut self, interaction: &str) {
        stand_in(&mut self.sim, "community_hall");
        self.sim.step();
        assert!(
            self.open().contains(&interaction.to_owned()),
            "{interaction}: {:?}",
            self.open()
        );
        let choice = Intent::ChooseInteraction {
            object: object_id("mini", BOARD),
            interaction: interaction.into(),
        };
        self.sim.push_intent(self.sim.now(), choice).unwrap();
        self.sim.step();
        while self.sim.world().get::<CurrentTask>(self.entity()).is_some() {
            self.sim.step();
        }
    }

    fn go(&mut self, room: &str, until: SimTime) {
        stand_in(&mut self.sim, room);
        self.sim.run_until(until, true);
    }

    fn kinds(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    fn letters(&self) -> usize {
        let mut kinds = self.sim.player_messages().map(|m| m.kind.clone());
        kinds
            .by_ref()
            .filter(|k| matches!(k, MessageKind::GigShift { .. }))
            .count()
    }
}

/// Der Aushang hängt, solange er ihn noch nehmen kann. Nimmt ihn niemand, kommt einfach die
/// Aushilfe, und der Spieler hat nichts davon.
#[test]
fn aushang_den_niemand_nimmt() {
    let mut h = posted("shopkeeper", &START);
    let gig = h.shift().expect("hängt aus");
    let (npc, stint) = covering(&h.sim, &kiosk()).unwrap();
    assert_eq!((gig.taken, gig.wage), (false, KIOSK_SHIFT));
    assert_eq!(gig.until, SimTime(stint.start.ticks() - HOUR));
    h.sim.run_until(SimTime(gig.until.ticks() - 1), true);
    assert!(h.shift().is_some());
    h.sim.step();
    assert_eq!(h.shift(), None);
    h.sim.run_until(at(1, 20, 0), true);
    assert_eq!(wages(&h.sim, npc).len(), 1);
    assert!(wages(&h.sim, h.id).is_empty());
    assert_eq!(h.letters(), 0);
}

/// Er übernimmt den Kiosk: Die Aushilfe hat frei, der Laden öffnet mit ihm, und am Ende gibt
/// es den Lohn auf den Cent.
#[test]
fn spieler_uebernimmt_den_kiosk() {
    let mut h = posted("shopkeeper", &START);
    let (npc, _) = covering(&h.sim, &kiosk()).unwrap();
    h.at_board("gig.take_shift");
    let (now_covering, stint) = covering(&h.sim, &kiosk()).unwrap();
    assert_eq!(now_covering, h.id);
    assert!(
        !state(&h.sim).active.contains_key(&npc),
        "die Aushilfe hat frei"
    );
    assert_eq!(h.sim.business_closed_on(&kiosk(), 1), Some(false));
    assert_eq!((h.shift().unwrap().taken, h.letters()), (true, 1));
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, PlayerEventKind::GigTaken { .. }))
    );
    // Ein Job zugleich: nur noch zurückgeben.
    assert_eq!(h.open(), ["gig.give_back"]);
    assert_sound(&h.sim);

    h.go("kiosk_shop", stint.start + 2 * HOUR);
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, PlayerEventKind::ShiftStarted { here: true, .. }))
    );
    assert!(day_of(&h.sim, &kiosk(), 1).is_open(h.sim.now()));
    let home = household_of(&h.sim, h.id);
    let before = balance(&h.sim, &home);
    h.sim.run_until(at(1, 18, 30), true);
    assert_eq!(wages(&h.sim, h.id), [KIOSK_SHIFT]);
    assert_eq!(balance(&h.sim, &home), before + KIOSK_SHIFT);
    assert!(
        h.kinds()
            .contains(&PlayerEventKind::GigPaid { wage: KIOSK_SHIFT })
    );
    assert_eq!((h.shift(), h.letters()), (None, 0));
    assert!(h.sim.world().get::<DayPlans>(h.entity()).is_none());
    assert!(wages(&h.sim, npc).is_empty());
    assert_sound(&h.sim);
}

/// Kauft er mit angenommener Vertretung ein Haus (Notiz 0093), bleiben Schicht und Brief, und
/// er bekommt den vollen Lohn.
#[test]
fn hauskauf_laesst_die_schicht() {
    let rich = PlayerStartDef {
        balance: Some(Money::from_euros(1_500)),
        ..START
    };
    let mut h = posted("shopkeeper", &rich);
    h.at_board("gig.take_shift");
    let (before, gig) = (covering(&h.sim, &kiosk()), h.shift());
    assert_eq!(before.as_ref().unwrap().0, h.id);
    let now = h.sim.now();
    let bought = crate::player::estate::buy(h.sim.world_mut(), now);
    assert_eq!(bought.as_deref(), Some("mini/house_c"));
    assert_eq!(covering(&h.sim, &kiosk()), before);
    assert_eq!((h.shift(), h.letters()), (gig, 1));
    assert!(!h.kinds().contains(&PlayerEventKind::GigReturned));
    h.go("kiosk_shop", at(1, 18, 30));
    assert_eq!(wages(&h.sim, h.id), [KIOSK_SHIFT]);
    assert!(h.sim.player_house().is_some());
    assert_sound(&h.sim);
}

/// Vor der Schicht zurückgegeben, mittendrin zurückgegeben, mittendrin weggegangen, nie
/// gekommen: Jedes Mal übernimmt eine Aushilfe, und er bekommt genau, was er da war.
#[test]
fn abbruch_in_jedem_schritt() {
    let takes_over = |h: &Helper, from: SimTime| {
        let (id, stint) = covering(&h.sim, &kiosk()).expect("Ersatz");
        assert_ne!(id, h.id);
        assert_eq!(stint.start, from);
        assert_eq!(h.letters(), 0);
        assert_sound(&h.sim);
    };
    // Vorher.
    let mut h = posted("shopkeeper", &START);
    let (_, planned) = covering(&h.sim, &kiosk()).unwrap();
    h.at_board("gig.take_shift");
    h.at_board("gig.give_back");
    let (npc, stint) = covering(&h.sim, &kiosk()).unwrap();
    assert!(npc != h.id && stint.start.ticks().abs_diff(planned.start.ticks()) <= 20 * MINUTE);
    assert!(wages(&h.sim, h.id).is_empty());
    assert_sound(&h.sim);

    // Nach zwei Stunden.
    let mut h = posted("shopkeeper", &START);
    h.at_board("gig.take_shift");
    let (_, stint) = covering(&h.sim, &kiosk()).unwrap();
    h.go("kiosk_shop", stint.start + 2 * HOUR);
    h.at_board("gig.give_back");
    assert_eq!(wages(&h.sim, h.id).len(), 1);
    // Zwei von zehn Stunden; bis er am Brett steht, vergeht ein Tick.
    let paid = wages(&h.sim, h.id)[0];
    assert!((Money(1_733)..=Money(1_735)).contains(&paid), "{paid}");
    let (_, rest) = covering(&h.sim, &kiosk()).unwrap();
    let left = rest.start.ticks() - h.sim.now().ticks();
    assert!(
        left.abs_diff(HOUR) <= MINUTE,
        "eine Stunde nach der Rückgabe"
    );
    takes_over(&h, rest.start);

    // Nach zwei Stunden geht er einfach.
    let mut h = posted("shopkeeper", &START);
    h.at_board("gig.take_shift");
    h.go("kiosk_shop", stint.start + 2 * HOUR);
    h.go("sidewalk_d", stint.start + 2 * HOUR + 29 * MINUTE);
    assert!(h.shift().is_some(), "noch wartet der Betrieb");
    h.sim.run_until(stint.start + 2 * HOUR + 31 * MINUTE, true);
    assert_eq!(h.shift(), None);
    assert_eq!(wages(&h.sim, h.id).len(), 1);
    let kind = GigKind::Shift;
    assert!(h.kinds().contains(&PlayerEventKind::GigExpired { kind }));
    takes_over(&h, stint.start + 3 * HOUR + 30 * MINUTE);

    // Er kommt nie.
    let mut h = posted("shopkeeper", &START);
    h.at_board("gig.take_shift");
    h.sim.run_until(stint.start + 31 * MINUTE, true);
    assert!(wages(&h.sim, h.id).is_empty());
    takes_over(&h, stint.start + 30 * MINUTE + HOUR);
    h.sim.run_until(at(1, 12, 0), true);
    assert!(day_of(&h.sim, &kiosk(), 1).is_open(h.sim.now()));
}

/// In der Bäckerei backt die Aushilfe weiter; er bekommt die Kasse, mit den Zeiten und dem
/// Lohn der offenen Stelle. Kommt er nicht, fehlt dort nichts.
#[test]
fn in_der_baeckerei_nur_die_kasse() {
    let mut h = posted("baker", &START);
    let gig = h.shift().unwrap();
    assert_eq!(gig.wage, Money(5_300));
    let (npc, _) = covering(&h.sim, &bakery()).unwrap();
    h.at_board("gig.take_shift");
    assert_eq!(covering(&h.sim, &bakery()).unwrap().0, npc);
    assert!(state(&h.sim).active.contains_key(&h.id));
    h.go("bakery_shop", at(1, 13, 30));
    assert_eq!(wages(&h.sim, h.id), [Money(5_300)]);
    assert_eq!(wages(&h.sim, npc).len(), 1);
    assert_sound(&h.sim);

    let mut h = posted("baker", &START);
    let (npc, _) = covering(&h.sim, &bakery()).unwrap();
    h.at_board("gig.take_shift");
    h.sim.run_until(at(1, 9, 0), true);
    assert_eq!(h.shift(), None);
    assert_eq!(covering(&h.sim, &bakery()).unwrap().0, npc);
    assert!(day_of(&h.sim, &bakery(), 1).is_open(h.sim.now()));
}

/// Personalrechte hat er erst eine Stunde vor der Schicht, und nach ihr keine mehr.
#[test]
fn rechte_nur_um_die_schicht() {
    let mut h = posted("shopkeeper", &START);
    h.at_board("gig.take_shift");
    let (_, stint) = covering(&h.sim, &kiosk()).unwrap();
    let staff = |h: &Helper| job::staff_role(h.sim.world(), h.entity()).is_some();
    assert!(!staff(&h));
    h.sim.run_until(SimTime(stint.start.ticks() - HOUR), true);
    assert!(staff(&h));
    h.go("kiosk_shop", at(1, 19, 0));
    assert!(!staff(&h));
}

/// Wird er vor der Schicht krank, ist er sie los. Mit fester Stelle hängt für ihn keine aus.
#[test]
fn krank_oder_schon_angestellt() {
    let mut sim = posted("shopkeeper", &START).sim;
    for id in with_role(&sim, "shopkeeper") {
        sim.despawn_agent(id);
    }
    let mut h = Helper {
        id: sim.player().unwrap(),
        sim,
    };
    h.sim.run_until(at(1, 19, 0), true);
    assert_eq!(h.shift().map(|g| g.taken), Some(false), "für morgen");
    h.at_board("gig.take_shift");
    ill(&mut h.sim, h.id);
    h.sim.run_until(at(2, 6, 0), true);
    assert!(h.kinds().contains(&PlayerEventKind::ShiftSick));
    assert!(h.shift().is_none_or(|g| !g.taken));
    assert_ne!(covering(&h.sim, &kiosk()).unwrap().0, h.id);
    assert_sound(&h.sim);

    let employed = PlayerStartDef {
        job: Some("bakery".into()),
        ..START
    };
    let h = posted("shopkeeper", &employed);
    assert!(covering(&h.sim, &kiosk()).is_some());
    assert_eq!(h.shift(), None);
}

/// Schaltet er den Autopilot ein, geht der zur Schicht und arbeitet sie ab; aus und wieder an
/// verliert sie nicht.
#[test]
fn autopilot_geht_hin() {
    // Nachts schläft er schon im Autopilot, sonst ginge er müde aus der Schicht nach Hause.
    let rested = PlayerStartDef {
        autopilot: true,
        ..START
    };
    let mut h = posted("shopkeeper", &rested);
    let off = Intent::SetAutopilot(false);
    h.sim.push_intent(h.sim.now(), off).unwrap();
    h.sim.step();
    while h.sim.world().get::<CurrentTask>(h.entity()).is_some() {
        let stop = Intent::AbortInteraction;
        h.sim.push_intent(h.sim.now(), stop).unwrap();
        h.sim.step();
    }
    h.at_board("gig.take_shift");
    let (_, stint) = covering(&h.sim, &kiosk()).unwrap();
    for on in [true, false, true] {
        h.sim
            .push_intent(h.sim.now(), Intent::SetAutopilot(on))
            .unwrap();
        h.sim.step();
        let plans = h.sim.world().get::<DayPlans>(h.entity()).unwrap();
        assert_eq!(plans.next_shift_start(h.sim.now()), Some(stint.start));
    }
    h.sim.run_until(stint.start + HOUR, true);
    assert!(h.sim.world().get::<ActiveInteraction>(h.entity()).is_some());
    h.sim.run_until(at(1, 19, 0), true);
    let paid = wages(&h.sim, h.id);
    assert!(
        paid.len() == 1 && paid[0] > KIOSK_SHIFT - Money(200),
        "{paid:?}"
    );
    assert_sound(&h.sim);
}

/// Mit dem Spieler in der Schicht gleicht der volle Lauf dem Ereignissprung, auch wenn er
/// zwischendurch fehlt.
#[test]
fn ereignissprung_mit_spieler() {
    let run = |fast: bool| {
        let mut h = posted("shopkeeper", &START);
        h.at_board("gig.take_shift");
        h.sim.run_until(at(1, 8, 12), fast);
        stand_in(&mut h.sim, "kiosk_shop");
        h.sim.run_until(at(1, 10, 0), fast);
        stand_in(&mut h.sim, "sidewalk_d");
        h.sim.run_until(at(1, 10, 20), fast);
        let early = h.sim.state_hash();
        h.sim.run_until(at(1, 12, 30), fast);
        (early, h.sim.state_hash())
    };
    assert_eq!(run(true), run(false));
}

/// In der Kneipe arbeitet je Abend einer. Zieht er weg, ist der andere noch da, aber an seinen
/// Abenden käme niemand: Auch dafür kommt eine Vertretung, mit der Rolle dieses Tages.
#[test]
fn kneipe_oeffnet_auch_wenn_nur_einer_wegzieht() {
    let pub_ = AccountId::business("mini", "pub");
    for (gone, days) in [("publican", [1, 2, 3]), ("bar_staff", [4, 5, 6])] {
        let mut sim = world_at(at(0, 10, 0));
        for id in with_role(&sim, gone) {
            sim.despawn_agent(id);
        }
        for day in 1..7 {
            sim.run_until(at(day, 20, 0), true);
            assert!(
                day_of(&sim, &pub_, day).is_open(sim.now()),
                "{gone}, Tag {day}"
            );
            let mut stints = state(&sim).active.values();
            let here = stints.find(|s| s.business == pub_ && s.start.day() == day);
            let want = days.contains(&day).then_some(gone);
            let role = here.map(|s| s.role.role_id.as_str());
            assert_eq!(role, want, "Tag {day}");
        }
        assert!(!state(&sim).vacant.contains(&pub_), "{gone}");
    }
}
