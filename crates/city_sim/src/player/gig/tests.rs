//! Die Jobs am Schwarzen Brett von `mini`, meist von Hand. Mit Autopilot über mehrere Tage:
//! `city_headless/tests/gelegenheitsjobs.rs`.

use super::*;
use crate::ai::Location;
use crate::execution::CurrentTask;
use crate::maintenance::file_report;
use crate::objects::{InteractionError, ObjectState};
use crate::player::PlayerOption;
use crate::player::tests::{START, registry, stand_in};
use crate::population::object_id;
use crate::test_support::place;
use city_content::PlayerStartDef;
use city_core::Intent;

const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;
const BOARD: &str = "community_board";
const PALLET: &str = "kiosk_pallet";
const RACK: &str = "kiosk_rack";
const WAGE: Money = Money(2_000);
/// Wasserhahn einer bewohnten Wohnung, deren Eigentümer reparieren lässt.
const FAUCET: &str = "b_flat_5_faucet";
/// Ein Dienstag.
const DAY: u64 = 1;

struct Helper {
    sim: SimWorld,
    id: AgentId,
    entity: Entity,
}

fn at(day: u64, h: u64, m: u64) -> SimTime {
    SimTime::at(day, h, m)
}

fn helper(start: SimTime) -> Helper {
    helper_with(start, &START, |_| {})
}

/// Zieht um `start` ein; `before` läuft davor.
fn helper_with(start: SimTime, def: &PlayerStartDef, before: impl FnOnce(&mut SimWorld)) -> Helper {
    let registry = registry();
    let mut sim = SimWorld::new(1, &registry);
    sim.populate_district(&registry, "mini").unwrap();
    before(&mut sim);
    let id = sim
        .run_to_entry(&registry, "mini", def, start, |_| {})
        .unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    Helper { sim, id, entity }
}

/// `object` ist kaputt und gemeldet.
fn break_and_report(sim: &mut SimWorld, object: &str) -> DefectId {
    let object = object_id("mini", object);
    assert!(sim.fail_object_for_test(object));
    let now = sim.now();
    let defect = sim.world().resource::<Defects>().by_object[&object];
    file_report(sim.world_mut(), defect, AgentId(1), None, now);
    defect
}

impl Helper {
    fn until(&mut self, at: SimTime) {
        self.sim.run_until(at, true);
    }

    fn send(&mut self, intent: Intent) {
        self.sim.push_intent(self.sim.now(), intent).unwrap();
    }

    fn options(&self, object: &str) -> Vec<PlayerOption> {
        self.sim.player_options(object_id("mini", object))
    }

    /// Interaktionen des Objekts, die gerade gehen.
    fn open(&self, object: &str) -> Vec<String> {
        let options = self.options(object).into_iter();
        let open = options.filter(|o| o.blocked.is_none());
        open.map(|o| o.interaction).collect()
    }

    /// Geht in den Raum des Objekts und tut es bis zum Ende.
    fn act(&mut self, room: &str, object: &str, interaction: &str) {
        self.begin(room, object, interaction);
        while self.busy() {
            self.sim.step();
        }
    }

    /// Geht in den Raum des Objekts und fängt an.
    fn begin(&mut self, room: &str, object: &str, interaction: &str) {
        stand_in(&mut self.sim, room);
        self.sim.step();
        assert!(
            self.open(object).contains(&interaction.to_owned()),
            "{interaction}: {:?}",
            self.options(object)
        );
        self.send(Intent::ChooseInteraction {
            object: object_id("mini", object),
            interaction: interaction.into(),
        });
        self.sim.step();
        assert!(self.busy(), "{interaction} beginnt nicht");
    }

    fn busy(&self) -> bool {
        self.sim.world().get::<CurrentTask>(self.entity).is_some()
    }

    fn take_crates(&mut self) {
        self.act("community_hall", BOARD, "gig.take_crates");
        assert_eq!(self.board().taken, Some(GigKind::Crates));
    }

    fn take_repair(&mut self) {
        self.act("community_hall", BOARD, "gig.take_repair");
        assert_eq!(self.board().taken, Some(GigKind::Repair));
    }

    fn carry_one(&mut self) {
        self.act("sidewalk_d", PALLET, "gig.pick_crate");
        self.act("kiosk_storage", RACK, "gig.drop_crate");
    }

    fn board(&self) -> &GigBoard {
        self.sim.world().resource::<GigBoard>()
    }

    /// Kisten auf der Palette, in der Hand, im Regal.
    fn crates(&self) -> [u32; 3] {
        let world = self.sim.world();
        let items = world.resource::<Items>();
        let count = |held: &mut dyn Iterator<Item = (ItemId, &crate::goods::Item)>| {
            held.filter(|(_, i)| is_crate(world, &i.good))
                .map(|(_, i)| i.qty)
                .sum()
        };
        let held = [
            count(&mut items.in_object(object_id("mini", PALLET))),
            count(&mut items.carried_by(self.id)),
            count(&mut items.in_object(object_id("mini", RACK))),
        ];
        let all: u32 = count(&mut items.iter());
        assert_eq!(held.iter().sum::<u32>(), all, "eine Kiste liegt woanders");
        held
    }

    fn balance(&self) -> Money {
        let household = self.sim.player_household().unwrap();
        self.of(&AccountId::Household(household))
    }

    fn of(&self, account: &AccountId) -> Money {
        self.sim
            .world()
            .resource::<Ledger>()
            .balance(account)
            .unwrap()
    }

    fn kinds(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    /// Post zu Gelegenheitsjobs.
    fn letters(&self) -> Vec<MessageKind> {
        let kinds = self.sim.player_messages().map(|m| m.kind.clone());
        kinds
            .filter(|k| {
                matches!(
                    k,
                    MessageKind::GigCrates { .. } | MessageKind::GigRepair { .. }
                )
            })
            .collect()
    }

    fn defect(&self) -> Option<&Defect> {
        let defects = self.sim.world().resource::<Defects>();
        defects.open_at(object_id("mini", FAUCET))
    }

    fn is_ordered(&self) -> bool {
        let jobs = self.sim.world().resource::<CraftJobs>();
        jobs.for_object(object_id("mini", FAUCET)).is_some()
    }

    fn assert_conserved(&self) {
        let world = self.sim.world();
        assert_eq!(world.resource::<Ledger>().conservation_gap(), Money::ZERO);
        let items = world.resource::<Items>();
        assert_eq!(items.conservation_gap("delivery_crate"), 0);
        assert!(items.check_invariants());
        let found = crate::goods::world_invariant_violations(world);
        assert_eq!(found, Vec::<String>::new());
    }
}

/// Jeden Tag um 04:00 hängt aus, was es gibt; um 20:00 ist das Brett leer. Der Laden hat
/// sonntags zu, dann gibt es keine Kisten.
#[test]
fn aushaenge_kommen_und_gehen() {
    let mut h = helper(at(0, 3, 0));
    assert_eq!(h.board(), &GigBoard::default());
    for day in 0..7 {
        let open = day != 6;
        h.until(at(day, 4, 0));
        assert_eq!(h.board().crates, None, "Tag {day}");
        h.sim.step();
        assert_eq!(h.board().crates.is_some(), open, "Tag {day}");
        assert_eq!(h.crates(), [if open { 6 } else { 0 }, 0, 0]);
        h.until(at(day, 20, 0));
        assert_eq!(h.board().crates.is_some(), open, "Tag {day}");
        h.sim.step();
        let day = Some(day);
        assert_eq!(
            h.board(),
            &GigBoard {
                day,
                ..GigBoard::default()
            }
        );
        assert_eq!(h.crates(), [0, 0, 0]);
        h.assert_conserved();
    }
}

/// Wer tagsüber einzieht, findet die Jobs von heute; nach der Frist die von morgen.
#[test]
fn einzug_unter_tags() {
    assert_eq!(helper(at(DAY, 10, 0)).crates(), [6, 0, 0]);
    let mut late = helper(at(DAY, 20, 0));
    assert_eq!(late.crates(), [0, 0, 0]);
    late.until(at(DAY + 1, 4, 1));
    assert_eq!(late.crates(), [6, 0, 0]);
}

/// Von der Annahme bis zum Lohn: genau 20 € aus der Außenwelt, am Laden ändert sich nichts.
#[test]
fn kistenjob_von_hand() {
    let mut h = helper(at(DAY, 10, 0));
    let shop = AccountId::business("mini", "kiosk");
    assert_eq!(h.open(PALLET), Vec::<String>::new());
    h.take_crates();
    let until = at(DAY, 20, 0);
    let kinds = h.kinds();
    assert!(
        kinds.iter().any(|k| matches!(k, PlayerEventKind::GigTaken {
            work: GigWork::Crates { left: 6, total: 6, .. }, until: u } if *u == until)),
        "{kinds:?}"
    );
    let before = h.balance();
    for left in (0..6).rev() {
        assert_eq!(h.balance(), before);
        h.carry_one();
        assert_eq!(h.crates(), [left, 0, 6 - left]);
        let kinds = h.kinds();
        let answer = match left {
            0 => PlayerEventKind::GigPaid { wage: WAGE },
            left => PlayerEventKind::GigCrates { left },
        };
        assert!(kinds.contains(&answer), "{left}: {kinds:?}");
    }
    let bookings = h.sim.world().resource::<Bookings>();
    let paid: Vec<_> = (bookings.iter())
        .filter(|b| b.purpose == BookingPurpose::Gig)
        .collect();
    assert_eq!(paid.len(), 1);
    assert_eq!(paid[0].from, Party::OutsideWorld(FlowCategory::OddJobs));
    assert_eq!(paid[0].amount, WAGE);
    assert_eq!(h.balance(), before + WAGE);
    let crates_of_shop = (h.sim.world().resource::<Items>())
        .in_object(object_id("mini", RACK))
        .all(|(_, item)| item.owner.as_ref() == Some(&shop));
    assert!(crates_of_shop);
    // Heute gibt es keinen zweiten.
    assert_eq!(h.board().taken, None);
    assert!(h.open(BOARD).is_empty());
    assert!(
        !h.sim
            .player_gigs()
            .iter()
            .any(|g| matches!(g.work, GigWork::Crates { .. }))
    );
    h.assert_conserved();
    h.until(at(DAY + 1, 4, 1));
    assert_eq!(h.crates(), [6, 0, 0]);
    h.assert_conserved();
}

/// Ohne Job geht nichts davon, mit ihm nur, was dazugehört. Einer zugleich.
#[test]
fn nur_mit_dem_eigenen_job() {
    let mut h = helper(at(DAY, 10, 0));
    stand_in(&mut h.sim, "community_hall");
    h.sim.step();
    let options = |h: &Helper| -> Vec<(String, bool)> {
        let options = h.options(BOARD).into_iter();
        options
            .map(|o| (o.interaction, o.blocked.is_none()))
            .collect()
    };
    let row = |id: &str, open| (id.to_owned(), open);
    // Heute ist nichts kaputt: Die Zeile bleibt stehen, gesperrt.
    assert_eq!(
        options(&h),
        [row("gig.take_crates", true), row("gig.take_repair", false)]
    );
    let blocked = h.options(BOARD).remove(1).blocked;
    assert_eq!(blocked, Some(InteractionError::NoGig));
    h.take_crates();
    assert_eq!(options(&h), [row("gig.give_back", true)]);
    // Der Weg ins Lager ist frei, aber nur für den Job.
    let storage = place(&h.sim, "kiosk_storage");
    let access = |h: &Helper| crate::ai::agent_access(h.sim.world(), h.entity);
    assert!(access(&h).unlocked_places.contains(&storage));
    stand_in(&mut h.sim, "kiosk_storage");
    h.sim.step();
    assert!(h.open("kiosk_staff_table").is_empty());
    assert!(h.open("kiosk_staff_faucet").is_empty());
    h.act("community_hall", BOARD, "gig.give_back");
    assert_eq!(h.board().taken, None);
    assert!(!access(&h).unlocked_places.contains(&storage));
    assert!(h.kinds().contains(&PlayerEventKind::GigReturned));
    // Er hängt wieder aus.
    assert_eq!(h.open(BOARD), ["gig.take_crates"]);
}

/// Mit einem Job nimmt er keinen zweiten an, auch wenn die Wahl an der Anzeige vorbei kommt.
#[test]
fn einer_zugleich() {
    let mut h = with_defect();
    stand_in(&mut h.sim, "community_hall");
    h.sim.step();
    assert_eq!(h.open(BOARD), ["gig.take_crates", "gig.take_repair"]);
    let mut other = |first: &str, second: &str, kind| {
        h.act("community_hall", BOARD, first);
        assert_eq!(h.board().taken, Some(kind));
        h.send(Intent::ChooseInteraction {
            object: object_id("mini", BOARD),
            interaction: second.into(),
        });
        h.until(h.sim.now() + 2 * MINUTE);
        assert_eq!(h.board().taken, Some(kind));
        let rights = rights(h.sim.world(), h.id);
        assert!(!rights.allows(GigStep::TakeCrates) && !rights.allows(GigStep::TakeRepair));
        h.act("community_hall", BOARD, "gig.give_back");
    };
    other("gig.take_crates", "gig.take_repair", GigKind::Crates);
    other("gig.take_repair", "gig.take_crates", GigKind::Repair);
}

/// Bricht er irgendwo ab, geht weder eine Kiste noch der Aushang verloren, und Geld gibt es
/// keins.
#[test]
fn abbruch_in_jedem_schritt() {
    let mut h = helper(at(DAY, 9, 0));
    let before = h.balance();
    // Beim Annehmen.
    h.begin("community_hall", BOARD, "gig.take_crates");
    h.send(Intent::AbortInteraction);
    h.sim.step();
    assert_eq!((h.board().taken, h.crates()), (None, [6, 0, 0]));
    h.take_crates();
    // Unterwegs, ohne etwas zu tun: zurück auf die Palette.
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    assert_eq!(h.crates(), [5, 1, 0]);
    stand_in(&mut h.sim, "main_street_west");
    h.sim.step();
    assert_eq!(h.crates(), [5, 1, 0]);
    h.kinds();
    h.send(Intent::AbortInteraction);
    h.sim.step();
    assert_eq!(h.crates(), [6, 0, 0]);
    assert_eq!(h.kinds(), [PlayerEventKind::GigCrateBack]);
    // Zurück ans Brett, mit der Kiste in der Hand und einer im Regal.
    h.carry_one();
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    h.act("community_hall", BOARD, "gig.give_back");
    assert_eq!((h.board().taken, h.crates()), (None, [5, 0, 1]));
    assert_eq!(h.balance(), before);
    // Den Rest macht er später fertig.
    h.take_crates();
    for _ in 0..5 {
        h.carry_one();
    }
    assert_eq!(h.balance(), before + WAGE);
    h.assert_conserved();
}

/// Von Hand ist eine Kiste im nächsten Tick gegriffen und gestellt, und das Angebot nennt keine
/// Dauer (Notiz 0066). Der Autopilot braucht so lange, wie im Content steht.
#[test]
fn kisten_von_hand_sofort() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    let steps = [
        ("sidewalk_d", PALLET, "gig.pick_crate", [5, 1, 0]),
        ("kiosk_storage", RACK, "gig.drop_crate", [5, 0, 1]),
    ];
    for (room, object, step, crates) in steps {
        h.begin(room, object, step);
        h.sim.step();
        assert!(!h.busy(), "{step}");
        assert_eq!(h.crates(), crates);
    }
    stand_in(&mut h.sim, "sidewalk_d");
    h.sim.step();
    assert_eq!(h.options(PALLET)[0].ticks, (0, 0));

    h.send(Intent::SetAutopilot(true));
    let mut longest = 0;
    while h.crates() != [4, 0, 2] {
        h.sim.step();
        let active = h.sim.world().get::<ActiveInteraction>(h.entity);
        let step = active.filter(|a| a.interaction_id == "gig.pick_crate");
        longest = longest.max(step.map_or(0, |a| a.ends_at - a.started_at));
        assert!(h.sim.now() < at(DAY, 19, 0), "er trägt keine");
    }
    assert!(longest >= 2 * SimTime::TICKS_PER_MINUTE, "{longest}");
}

/// Eine Kiste geht nirgendwo anders hin, auch nicht auf den Boden oder zum Essen.
#[test]
fn kiste_geht_nur_ins_regal() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    // Eine zweite passt nicht in die Hände.
    assert!(h.open(PALLET).is_empty());
    let blocked = h.options(PALLET).remove(0).blocked;
    assert!(
        matches!(
            &blocked,
            Some(InteractionError::Goods(
                crate::goods::GoodsError::NoCarrySpace { .. }
            ))
        ),
        "{blocked:?}"
    );
    let registry = registry();
    let world = h.sim.world();
    let crate_item = carried_crate(world, h.id).unwrap();
    let mut tried = 0;
    let manual = city_content::ExecutionMode::PlayerAuto;
    for (id, interaction) in &registry.interactions {
        if city_content::item_effect(interaction).is_some() {
            let plan = crate::item_actions::plan_in_world(
                world,
                h.entity,
                interaction,
                manual,
                crate_item,
                None,
            );
            assert!(plan.is_err(), "{id}");
            tried += 1;
        }
    }
    assert!(tried > 0);
}

/// Zur Frist ist der Job weg: auch mitten in einem Schritt, mit der Kiste in der Hand.
#[test]
fn frist_mitten_im_schritt() {
    let mut h = helper(at(DAY, 18, 0));
    let before = h.balance();
    h.take_crates();
    // Nach Ladenschluss geht es noch. Kisten sind von Hand sofort abgestellt, eine Frist
    // mitten im Schritt trifft ihn nur am Brett.
    h.until(at(DAY, 19, 59));
    h.carry_one();
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    h.begin("community_hall", BOARD, "gig.give_back");
    h.kinds();
    h.until(at(DAY, 20, 0) + 1);
    assert!(!h.busy());
    assert_eq!(h.crates(), [0, 0, 0]);
    assert_eq!(h.board().taken, None);
    let kind = GigKind::Crates;
    let kinds = h.kinds();
    assert!(kinds.contains(&PlayerEventKind::Aborted(AbortReason::OrderCancelled)));
    assert!(
        kinds.contains(&PlayerEventKind::GigExpired { kind }),
        "{kinds:?}"
    );
    assert_eq!(h.balance(), before);
    h.assert_conserved();
}

/// Zieht er mit einer Kiste in der Hand weg, bleibt keine zurück.
#[test]
fn wegzug_mit_kiste() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    assert!(h.sim.despawn_agent(h.id));
    assert_eq!(h.crates(), [0, 0, 0]);
    assert_eq!(h.board().taken, None);
    h.until(at(DAY + 1, 12, 0));
    assert_eq!(h.crates(), [0, 0, 0]);
    h.assert_conserved();
}

/// Kaputt seit gestern Abend, gemeldet; der Spieler zieht am Morgen ein.
fn with_defect() -> Helper {
    let mut h = helper(at(DAY, 3, 0));
    break_and_report(&mut h.sim, FAUCET);
    h.until(at(DAY, 4, 1));
    assert!(h.board().repair.is_some());
    h
}

/// Von der Annahme bis zum Lohn: genau 20 € vom Eigentümer, das Objekt ist heil, der Mangel
/// zu. Kein Handwerker kommt.
#[test]
fn reparatur_von_hand() {
    let mut h = with_defect();
    let owner = h.defect().unwrap().owner.clone().unwrap();
    h.until(at(DAY, 7, 0));
    h.take_repair();
    assert!(!h.is_ordered());
    let (before, owners) = (h.balance(), h.of(&owner));
    // Der Eigentümer hält den Lohn zurück.
    assert_eq!(reserved(h.sim.world(), &owner), WAGE);
    h.act("b_flat_5_living", FAUCET, "gig.repair_faucet");
    assert_eq!(h.balance(), before + WAGE);
    assert_eq!(h.of(&owner), owners - WAGE);
    assert!(h.defect().is_none() && !h.is_ordered());
    assert_eq!(reserved(h.sim.world(), &owner), Money::ZERO);
    let faucet = object_id("mini", FAUCET);
    let world = h.sim.world();
    let state = world.get::<ObjectState>(world.resource::<ObjectIndex>().0[&faucet]);
    assert!(!crate::household::is_broken(state.unwrap()));
    assert!((55_000..=95_000).contains(&state.unwrap().condition_milli));
    assert_eq!((h.board().repair, h.board().taken), (None, None));
    let kinds = h.kinds();
    assert!(
        kinds.contains(&PlayerEventKind::GigPaid { wage: WAGE }),
        "{kinds:?}"
    );
    h.assert_conserved();
}

/// Er nimmt an und kommt nicht: Bis zur Frist bestellt niemand, danach kommt der Handwerker.
/// Ein schon bestellter, noch nicht zugeteilter Auftrag zieht sich dabei kostenlos zurück.
#[test]
fn angenommen_und_nicht_gekommen() {
    for give_back in [false, true] {
        // Am Abend gemeldet: Nachts läuft die Frist ab, und der Auftrag wartet auf die Werkstatt.
        let mut h = helper(at(DAY - 1, 19, 0));
        break_and_report(&mut h.sim, FAUCET);
        h.until(at(DAY, 4, 1));
        assert!(h.is_ordered());
        let owner = h.defect().unwrap().owner.clone().unwrap();
        let owners = h.of(&owner);
        h.take_repair();
        assert!(!h.is_ordered(), "zwei auf einmal");
        assert_eq!(h.of(&owner), owners, "Kosten beim Zurückziehen");
        if give_back {
            h.act("community_hall", BOARD, "gig.give_back");
            // Er hängt nicht wieder aus, und der Eigentümer bestellt neu.
            assert_eq!(h.board().repair, None);
        } else {
            h.until(at(DAY, 20, 0));
            assert!(!h.is_ordered(), "bestellt, obwohl er es macht");
        }
        h.until(h.sim.now() + 10 * MINUTE);
        assert!(h.is_ordered(), "der Mangel hängt");
        h.until(at(DAY + 3, 0, 0));
        assert!(h.defect().is_none(), "Handwerker kam nicht");
        h.assert_conserved();
    }
}

/// Wer jeden Morgen annimmt und nie kommt, hält den Handwerker nur einmal auf, ob er den Job
/// verfallen lässt oder zurückgibt. Danach hängt derselbe Mangel nicht mehr aus.
#[test]
fn niemand_haelt_den_handwerker_ewig_auf() {
    for give_back in [false, true] {
        let mut h = helper(at(DAY - 1, 19, 0));
        break_and_report(&mut h.sim, FAUCET);
        let mut taken = 0;
        for day in DAY..DAY + 4 {
            h.until(at(day, 4, 1));
            stand_in(&mut h.sim, "community_hall");
            h.sim.step();
            // Gibt er zurück, versucht er es gleich noch einmal.
            for _ in 0..2 {
                if h.open(BOARD).contains(&"gig.take_repair".to_owned()) {
                    h.take_repair();
                    taken += 1;
                    if give_back {
                        h.act("community_hall", BOARD, "gig.give_back");
                    }
                }
            }
            if h.defect().is_some() && day == DAY {
                assert_eq!(taken, 1);
            }
        }
        assert_eq!(taken, 1, "hängt wieder aus");
        assert!(h.defect().is_none(), "Handwerker kam nicht");
        assert!(h.board().passed.is_empty(), "behoben heißt vergessen");
        h.assert_conserved();
    }
}

/// Geht der Aushang weg, während er annimmt, sagt ihm das jemand: zur Frist und wenn ein
/// Handwerker schneller zugeteilt ist.
#[test]
fn annahme_kommt_zu_spaet() {
    let gone = |h: &mut Helper| {
        while h.busy() {
            h.sim.step();
        }
        let kinds = h.kinds();
        assert!(kinds.contains(&PlayerEventKind::GigGone), "{kinds:?}");
        assert_eq!(h.board().taken, None);
        assert_eq!(h.letters(), []);
    };
    let mut h = helper(at(DAY, 19, 58));
    h.until(at(DAY, 19, 59) + MINUTE / 2);
    h.begin("community_hall", BOARD, "gig.take_crates");
    gone(&mut h);
    assert!(h.sim.now() > at(DAY, 20, 0));

    // Wann die Werkstatt zuteilt, zeigt ein Lauf ohne ihn.
    let assigned = |h: &Helper| {
        let jobs = h.sim.world().resource::<CraftJobs>();
        jobs.active.values().any(|j| j.status != JobStatus::Queued)
    };
    let mut h = with_defect();
    while !assigned(&h) {
        h.sim.step();
    }
    let at = h.sim.now();
    let mut h = with_defect();
    h.until(SimTime(at.ticks() - MINUTE / 2));
    h.begin("community_hall", BOARD, "gig.take_repair");
    gone(&mut h);
}

/// Post gibt es nur zum laufenden Job, und sie zählt die Kisten mit. Wer immer wieder annimmt,
/// verdrängt damit keine Mahnungen.
#[test]
fn post_nur_zum_laufenden_job() {
    let mut h = with_defect();
    let start = h.sim.now();
    let unread = |h: &Helper| h.sim.player_unread();
    // Voll bis auf einen Platz.
    let limit = h.sim.world().resource::<mailbox::MailboxRules>().limit;
    while h.sim.player_messages().len() < limit - 1 {
        let amount = Money(1);
        mailbox::deliver(
            h.sim.world_mut(),
            start,
            MessageKind::SocialBenefit { amount },
        );
    }
    let before = unread(&h);
    for _ in 0..3 {
        h.take_crates();
        assert!(matches!(
            h.letters()[..],
            [MessageKind::GigCrates { count: 6, .. }]
        ));
        h.act("community_hall", BOARD, "gig.give_back");
        assert_eq!(h.letters(), []);
    }
    h.take_crates();
    for left in (1..6).rev() {
        h.carry_one();
        assert!(matches!(
            h.letters()[..],
            [MessageKind::GigCrates { count, .. }] if count == left
        ));
    }
    h.carry_one();
    assert_eq!(h.letters(), []);
    h.take_repair();
    assert!(matches!(h.letters()[..], [MessageKind::GigRepair { .. }]));
    h.act("b_flat_5_living", FAUCET, "gig.repair_faucet");
    assert_eq!(h.letters(), []);
    assert_eq!(unread(&h), before, "alte Post verdrängt");
    // Verfallen, und der Spieler zieht weg.
    for leaves in [false, true] {
        let mut h = helper(at(DAY, 9, 0));
        h.take_crates();
        if leaves {
            assert!(h.sim.despawn_agent(h.id));
        } else {
            h.until(at(DAY, 20, 1));
        }
        assert_eq!(h.letters(), []);
    }
}

/// Bricht er die Reparatur ab, bleibt das Objekt kaputt und der Job seiner.
#[test]
fn reparatur_abgebrochen() {
    let mut h = with_defect();
    h.take_repair();
    let before = h.balance();
    h.begin("b_flat_5_living", FAUCET, "gig.repair_faucet");
    h.until(h.sim.now() + 10 * MINUTE);
    h.send(Intent::AbortInteraction);
    h.sim.step();
    assert!(h.defect().is_some());
    assert_eq!(h.board().taken, Some(GigKind::Repair));
    assert_eq!(h.balance(), before);
    h.act("b_flat_5_living", FAUCET, "gig.repair_faucet");
    assert_eq!(h.balance(), before + WAGE);
    h.assert_conserved();
}

/// Ist ein Handwerker zugeteilt, hängt der Mangel nicht mehr aus. In der eigenen Wohnung
/// gibt es keinen bezahlten Job, ebenso nicht für Ungemeldetes, für einen Eigentümer, der nie
/// etwas machen lässt, oder einen ohne Geld.
#[test]
fn was_als_reparatur_aushaengt() {
    let posted = |edit: &dyn Fn(&mut Helper, DefectId)| {
        let mut h = helper(at(DAY, 3, 0));
        let defect = break_and_report(&mut h.sim, FAUCET);
        edit(&mut h, defect);
        h.until(at(DAY, 4, 1));
        h.sim
            .player_gigs()
            .iter()
            .any(|g| matches!(g.work, GigWork::Repair { .. }))
    };
    assert!(posted(&|_, _| {}));
    assert!(!posted(&|h, defect| {
        let mut defects = h.sim.world_mut().resource_mut::<Defects>();
        defects.open.get_mut(&defect).unwrap().report = None;
    }));
    assert!(!posted(&|h, defect| {
        let mut defects = h.sim.world_mut().resource_mut::<Defects>();
        let report = &mut defects.open.get_mut(&defect).unwrap().report;
        report.as_mut().unwrap().deadline = None;
    }));
    assert!(!posted(&|h, _| {
        let owner = h.defect().unwrap().owner.clone().unwrap();
        let all = h.of(&owner) - Money(WAGE.cents() - 1);
        crate::test_support::debit(&mut h.sim, &owner, all);
    }));
    // Die eigene Wohnung.
    let mut h = helper(at(DAY, 3, 0));
    break_and_report(&mut h.sim, "a_flat_2_faucet");
    h.until(at(DAY, 4, 1));
    assert_eq!(h.board().repair, None);
    // Zugeteilt.
    let mut h = with_defect();
    while !h
        .sim
        .world()
        .resource::<CraftJobs>()
        .active
        .values()
        .any(|j| j.status != JobStatus::Queued)
    {
        h.sim.step();
        assert!(h.sim.now() < at(DAY, 20, 0), "nie zugeteilt");
    }
    assert!(h.board().repair.is_some());
    assert_eq!(h.sim.player_gigs().len(), 1);
    stand_in(&mut h.sim, "community_hall");
    h.sim.step();
    assert!(!h.open(BOARD).contains(&"gig.take_repair".to_owned()));
}

/// Der Autopilot übernimmt: Eine Kiste in der Hand steht wieder auf der Palette, der Job
/// bleibt, und er macht ihn fertig.
#[test]
fn autopilot_uebernimmt() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    h.carry_one();
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    let before = h.balance();
    h.send(Intent::SetAutopilot(true));
    h.sim.step();
    assert_eq!(h.crates(), [5, 0, 1]);
    assert_eq!(h.board().taken, Some(GigKind::Crates));
    h.until(at(DAY, 19, 55));
    assert_eq!(h.board().crates, None, "{:?}", h.crates());
    let paid = (h.sim.world().resource::<Bookings>().iter())
        .filter(|b| b.purpose == BookingPurpose::Gig)
        .count();
    assert_eq!(paid, 1, "vorher {before}, nachher {}", h.balance());
    h.assert_conserved();
}

/// Bricht ein Weg des Autopilots mit einer Kiste ab, steht sie wieder auf der Palette:
/// Mit vollen Händen könnte er den nächsten nicht anfangen.
#[test]
fn autopilot_bricht_mit_kiste_ab() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    h.send(Intent::SetAutopilot(true));
    while h.crates()[1] == 0 {
        h.sim.step();
        assert!(h.sim.now() < at(DAY, 19, 0), "er trägt nie eine");
    }
    let [pallet, _, rack] = h.crates();
    interact::abort(h.sim.world_mut(), h.id, h.entity, AbortReason::Unreachable);
    assert_eq!(h.crates(), [pallet + 1, 0, rack]);
    // Ausgeruht, sonst legt er sich hin, bis der Laden fast zu ist.
    crate::test_support::set_needs(&mut h.sim, h.entity, &[]);
    h.until(at(DAY, 19, 55));
    assert_eq!(h.board().crates, None, "{:?}", h.crates());
}

/// Schaltet er den Autopilot aus, während der eine Kiste trägt, steht sie wieder auf der
/// Palette, und er erfährt es.
#[test]
fn autopilot_aus_mit_kiste() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    h.send(Intent::SetAutopilot(true));
    while h.crates()[1] == 0 {
        h.sim.step();
    }
    // Unterwegs, nicht mehr an der Palette.
    h.until(h.sim.now() + 5);
    assert_eq!(h.crates()[1], 1);
    h.kinds();
    h.send(Intent::SetAutopilot(false));
    h.sim.step();
    h.sim.step();
    assert_eq!(h.crates()[1], 0);
    let kinds = h.kinds();
    assert!(kinds.contains(&PlayerEventKind::GigCrateBack), "{kinds:?}");
}

/// Im Autopilot ist er im Laden mit seinem Job nur dann keine Kundschaft, wenn er gerade daran
/// arbeitet: Beim Einkaufen gilt der Ladenschluss auch für ihn.
#[test]
fn mit_job_bleibt_er_kundschaft() {
    let mut h = helper(at(DAY, 9, 0));
    h.take_crates();
    h.send(Intent::SetAutopilot(true));
    let shop = place(&h.sim, "kiosk_shop");
    let closed = |h: &Helper| {
        crate::business::closed_for_customer(h.sim.world(), h.entity, shop, at(DAY, 18, 30))
    };
    while h.crates()[1] == 0 {
        h.sim.step();
    }
    assert!(!closed(&h), "beim Tragen");
    let task = h.sim.world_mut().entity_mut(h.entity).take::<CurrentTask>();
    assert!(closed(&h), "ohne Arbeit am Job");
    let mut task = task.unwrap();
    task.task_id = "shop.buy_groceries".into();
    h.sim.world_mut().entity_mut(h.entity).insert(task);
    assert!(closed(&h), "beim Einkaufen");
}

/// Ohne Spieler bleibt das Brett leer, niemand rührt die drei Objekte an, und sie zählen
/// nicht zum Zustand: Läufe ohne Spieler behalten ihren Hash. Mit ihm zählen sie.
#[test]
fn ohne_spieler_nichts() {
    let registry = registry();
    let state = |sim: &SimWorld, key: &str| {
        let world = sim.world();
        let entity = world.resource::<ObjectIndex>().0[&object_id("mini", key)];
        format!("{:?}", world.get::<ObjectState>(entity).unwrap())
    };
    for player in [false, true] {
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        if player {
            sim.spawn_player(&registry, "mini", &START).unwrap();
        }
        let before = [BOARD, PALLET, RACK].map(|key| state(&sim, key));
        sim.run_until(at(2, 0, 0), true);
        assert_eq!([BOARD, PALLET, RACK].map(|key| state(&sim, key)), before);
        assert_eq!(
            sim.world().resource::<GigBoard>() == &GigBoard::default(),
            !player
        );
        for key in [BOARD, PALLET, RACK] {
            let hash = sim.state_hash();
            let entity = sim.world().resource::<ObjectIndex>().0[&object_id("mini", key)];
            let mut state = sim.world_mut().get_mut::<ObjectState>(entity).unwrap();
            state.condition_milli -= 1;
            assert_eq!(sim.state_hash() != hash, player, "{key}");
        }
    }
}

/// Jede Änderung am Brett ändert den Hash.
#[test]
fn hash_sieht_das_brett() {
    let hash = |board: &GigBoard| {
        let mut h = StateHasher::default();
        board.hash_into(&mut h);
        h.finish()
    };
    let gig = |a, b| {
        Some(CrateGig {
            pallet: ObjectId(a),
            rack: ObjectId(b),
        })
    };
    let base = GigBoard {
        day: Some(1),
        crates: gig(1, 2),
        repair: Some(DefectId(3)),
        taken: None,
        passed: BTreeSet::from([DefectId(8)]),
    };
    let edits: [fn(&mut GigBoard); 8] = [
        |b| b.passed = BTreeSet::new(),
        |b| b.passed = BTreeSet::from([DefectId(9)]),
        |b| b.day = Some(2),
        |b| b.crates = None,
        |b| b.repair = None,
        |b| b.repair = Some(DefectId(4)),
        |b| b.taken = Some(GigKind::Crates),
        |b| b.taken = Some(GigKind::Repair),
    ];
    let mut seen = std::collections::BTreeSet::from([hash(&base), hash(&GigBoard::default())]);
    seen.insert(hash(&GigBoard {
        crates: gig(1, 3),
        ..base.clone()
    }));
    seen.insert(hash(&GigBoard {
        crates: gig(2, 2),
        ..base.clone()
    }));
    for edit in edits {
        let mut board = base.clone();
        edit(&mut board);
        seen.insert(hash(&board));
    }
    assert_eq!(seen.len(), 12);
    assert_eq!(hash(&GigBoard::default()), StateHasher::default().finish());
}

/// Nach dem Laden geht es genau so weiter, mit einer Kiste in der Hand.
#[test]
fn speicherstand_mitten_im_job() {
    let registry = registry();
    let mut h = helper(at(DAY, 9, 0));
    break_and_report(&mut h.sim, FAUCET);
    h.take_crates();
    h.act("sidewalk_d", PALLET, "gig.pick_crate");
    let mut loaded = {
        let state = h.sim.snapshot();
        SimWorld::restore(state, &registry, None).unwrap().0
    };
    assert_eq!(loaded.state_hash(), h.sim.state_hash());
    assert_eq!(loaded.world().resource::<GigBoard>(), h.board());
    let end = at(DAY + 1, 12, 0);
    loaded.run_until(end, true);
    h.until(end);
    assert_eq!(loaded.state_hash(), h.sim.state_hash());
}

/// Ebenso mitten in der angenommenen Reparatur: Sie endet zur selben Zeit mit demselben Lohn.
#[test]
fn speicherstand_mitten_in_der_reparatur() {
    let registry = registry();
    let mut h = with_defect();
    h.take_repair();
    h.begin("b_flat_5_living", FAUCET, "gig.repair_faucet");
    h.until(h.sim.now() + 10 * MINUTE);
    let state = h.sim.snapshot();
    let mut loaded = SimWorld::restore(state, &registry, None).unwrap().0;
    assert_eq!(loaded.state_hash(), h.sim.state_hash());
    assert_eq!(loaded.world().resource::<GigBoard>(), h.board());
    assert_eq!(h.board().taken, Some(GigKind::Repair));
    let end = h.sim.now() + 60 * MINUTE;
    loaded.run_until(end, true);
    let before = h.balance();
    h.until(end);
    assert_eq!(h.balance(), before + WAGE);
    assert!(h.defect().is_none());
    assert_eq!(loaded.state_hash(), h.sim.state_hash());
}

/// Der Ereignissprung hält zum Aushängen und zur Frist.
#[test]
fn ereignissprung() {
    let run = |fast| {
        let mut h = helper(at(DAY, 9, 0));
        h.take_crates();
        h.act("sidewalk_d", PALLET, "gig.pick_crate");
        h.sim.run_until(at(DAY + 1, 5, 0), fast);
        h.sim.state_hash()
    };
    assert_eq!(run(true), run(false));
}

/// `stand_in` stellt ihn wirklich in die Räume, um die es geht.
#[test]
fn raeume_der_tests() {
    let mut h = helper(at(DAY, 9, 0));
    for room in [
        "community_hall",
        "sidewalk_d",
        "kiosk_storage",
        "b_flat_5_living",
    ] {
        stand_in(&mut h.sim, room);
        h.sim.step();
        let here = h.sim.world().get::<Location>(h.entity).unwrap().place;
        assert_eq!(here, place(&h.sim, room));
    }
}

/// Der einzige Handwerker ist weg, der auswärtige Betrieb hat den Auftrag (Issue #221) und
/// wäre am Donnerstag um 11:30 fertig. Uhr: Donnerstag, 10:00.
fn with_outside_order() -> Helper {
    let mut h = helper_with(at(DAY, 3, 0), &START, |sim| {
        let staff = sim.world().resource::<crate::craft::CraftCatalog>();
        let craftsman = staff.staff_of("mini")[0];
        assert!(sim.despawn_agent(craftsman));
    });
    break_and_report(&mut h.sim, FAUCET);
    h.until(at(DAY + 2, 10, 0));
    let jobs = h.sim.world().resource::<CraftJobs>();
    let job = jobs.for_object(object_id("mini", FAUCET)).unwrap();
    assert_eq!(job.status, JobStatus::Queued);
    assert_eq!(job.quoted_start, at(DAY + 2, 11, 0));
    assert!(h.board().repair.is_some(), "hängt nicht aus");
    h
}

/// Wie oft der Mangel behoben wurde, und wie viele Aufträge der Betrieb abgerechnet hat.
fn fixed_and_done(h: &Helper) -> (u64, u64) {
    let world = h.sim.world();
    let fixes = &world.resource::<Defects>().counters.fixes;
    let done = world.resource::<CraftJobs>().counters.done;
    (fixes.get("kitchen_sink").copied().unwrap_or(0), done)
}

/// Nimmt der Spieler die Reparatur an, zieht der Eigentümer den Auftrag beim auswärtigen
/// Betrieb zurück. Der kommt nicht, bezahlt wird nur der Spieler.
#[test]
fn auswaertiger_betrieb_laesst_dem_spieler_den_vortritt() {
    let mut h = with_outside_order();
    let owner = h.defect().unwrap().owner.clone().unwrap();
    let (before, owners) = (h.balance(), h.of(&owner));
    h.take_repair();
    assert!(!h.is_ordered());
    h.until(at(DAY + 2, 12, 0));
    assert!(h.defect().is_some() && !h.is_ordered());
    h.act("b_flat_5_living", FAUCET, "gig.repair_faucet");
    h.until(at(DAY + 2, 23, 0));
    assert_eq!(fixed_and_done(&h), (1, 0));
    assert_eq!(h.balance(), before + WAGE);
    assert_eq!(h.of(&owner), owners - WAGE);
    assert_eq!((h.board().repair, h.board().taken), (None, None));
    h.assert_conserved();
}

/// Wird der auswärtige Betrieb fertig, während der Spieler noch annimmt, bekommt nur der
/// Betrieb Geld, und der Spieler erfährt, dass der Job weg ist.
#[test]
fn auswaertiger_betrieb_ist_schneller_als_die_annahme() {
    let mut h = with_outside_order();
    let owner = h.defect().unwrap().owner.clone().unwrap();
    let (before, owners) = (h.balance(), h.of(&owner));
    let price = {
        let jobs = h.sim.world().resource::<CraftJobs>();
        jobs.for_object(object_id("mini", FAUCET)).unwrap().price
    };
    h.until(SimTime(at(DAY + 2, 11, 30).ticks() - MINUTE / 2));
    h.begin("community_hall", BOARD, "gig.take_repair");
    while h.busy() {
        h.sim.step();
    }
    assert!(h.sim.now() > at(DAY + 2, 11, 30));
    let kinds = h.kinds();
    assert!(kinds.contains(&PlayerEventKind::GigGone), "{kinds:?}");
    assert_eq!((h.board().repair, h.board().taken), (None, None));
    assert_eq!(h.letters(), []);
    assert_eq!(fixed_and_done(&h), (1, 1));
    assert_eq!(h.balance(), before);
    assert_eq!(h.of(&owner), owners - price.total());
    h.assert_conserved();
}

/// Angenommener Job und Auftrag beim Betrieb zugleich: Das verhindert die Annahme, der Test
/// stellt es künstlich her. Auch dann tritt der Betrieb zurück, ob der Spieler noch unterwegs
/// ist oder schon repariert. Einer repariert, einer wird bezahlt.
#[test]
fn nie_beide_am_selben_mangel() {
    for repairing in [false, true] {
        let mut h = with_outside_order();
        let faucet = object_id("mini", FAUCET);
        let owner = h.defect().unwrap().owner.clone().unwrap();
        let (before, owners) = (h.balance(), h.of(&owner));
        let jobs = h.sim.world().resource::<CraftJobs>();
        let job = jobs.for_object(faucet).unwrap().clone();
        h.take_repair();
        {
            let world = h.sim.world_mut();
            let mut defects = world.resource_mut::<Defects>();
            defects.open.get_mut(&job.defect.unwrap()).unwrap().job = Some(job.id);
            let mut jobs = world.resource_mut::<CraftJobs>();
            jobs.by_object.insert(faucet, job.id);
            jobs.active.insert(job.id, job);
        }
        if repairing {
            h.until(at(DAY + 2, 11, 15));
            h.begin("b_flat_5_living", FAUCET, "gig.repair_faucet");
        }
        h.until(at(DAY + 2, 11, 31));
        assert_eq!(h.busy(), repairing);
        assert!(!h.is_ordered(), "repariert er schon: {repairing}");
        if !repairing {
            h.begin("b_flat_5_living", FAUCET, "gig.repair_faucet");
        }
        while h.busy() {
            h.sim.step();
        }
        let kinds = h.kinds();
        let paid = |k: &&PlayerEventKind| matches!(k, PlayerEventKind::GigPaid { .. });
        assert_eq!(kinds.iter().filter(paid).count(), 1, "{kinds:?}");
        assert_eq!(fixed_and_done(&h), (1, 0));
        assert_eq!(h.balance(), before + WAGE);
        assert_eq!(h.of(&owner), owners - WAGE);
        assert_eq!((h.board().repair, h.board().taken), (None, None));
        h.assert_conserved();
    }
}
