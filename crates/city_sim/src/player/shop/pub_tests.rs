//! Der Spieler als Gast in der Kneipe von `mini` (Notiz 0108).

use super::super::interact::PlayerOption;
use super::super::tests::{START, registry, stand_in, with_player};
use super::*;
use crate::economy::Ledger;
use crate::population::object_id;
use crate::status::StatusEffects;
use crate::world::SimWorld;
use city_content::PlayerStartDef;
use city_core::rules::Condition;
use city_core::{Intent, SimTime};

use PlayerEventKind::{
    Aborted, DrankTooMuch, Finished, GoodsReturned, Queued, Rejected, ServingLeft, Started,
};

const PAY: &str = "checkout.pay";
const SIT: &str = "pub.sit";
const ROOM: &str = "pub_taproom";
/// Dienstag, der erste offene Abend.
const EVENING: SimTime = SimTime::at(1, 19, 0);

/// Was auf der Karte steht, mit Preis in Cent und Gläsern Alkohol.
const CARD: [(&str, i64, u32); 5] = [
    ("pub_beer", 250, 1),
    ("pub_gedeck", 400, 2),
    ("pub_lemonade", 200, 0),
    ("pub_coffee", 180, 0),
    ("pub_meal", 450, 0),
];

struct Guest {
    sim: SimWorld,
    player: Entity,
}

fn guest_at(at: SimTime) -> Guest {
    guest_from(at, &START)
}

fn guest_from(at: SimTime, start: &PlayerStartDef) -> Guest {
    let (mut sim, player) = with_player(&registry(), start);
    sim.run_until(at, true);
    stand_in(&mut sim, ROOM);
    sim.step();
    Guest { sim, player }
}

impl Guest {
    fn kinds(&mut self) -> Vec<PlayerEventKind> {
        let events = self.sim.drain_player_events();
        events.into_iter().map(|e| e.kind).collect()
    }

    fn option(&self, object: &str, interaction: &str) -> PlayerOption {
        let all = self.sim.player_options(object_id("mini", object));
        let mut all = all.into_iter();
        all.find(|o| o.interaction == interaction).unwrap()
    }

    fn choose(&mut self, object: &str, interaction: &str) -> PlayerEventKind {
        let intent = Intent::ChooseInteraction {
            object: object_id("mini", object),
            interaction: interaction.into(),
        };
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
        let kinds = self.kinds();
        let [kind] = &kinds[..] else {
            panic!("{kinds:?}");
        };
        kind.clone()
    }

    /// Läuft, bis das Begonnene zu Ende ist, und liefert alle Antworten.
    fn finish(&mut self) -> Vec<PlayerEventKind> {
        let mut seen = Vec::new();
        for _ in 0..2 * SimTime::TICKS_PER_HOUR {
            // Umsehen hält ihn in der Schlange.
            if is_queued(self.sim.world(), self.player) {
                stand_in(&mut self.sim, ROOM);
                let activity = self.sim.now();
                let world = self.sim.world_mut();
                world.get_mut::<PlayerActivity>(self.player).unwrap().last = activity;
            }
            self.sim.step();
            seen.extend(self.kinds());
            if seen.iter().any(|k| matches!(k, Finished | Aborted(_))) {
                return seen;
            }
        }
        panic!("kam nicht: {seen:?}");
    }

    /// Bestellt am freien Ausschank.
    fn order(&mut self, good: &str) {
        let interaction = format!("goods.take_{good}");
        for _ in 0..2 * SimTime::TICKS_PER_HOUR {
            let taps = ["pub_tap_1", "pub_tap_2"];
            let free = |tap: &&str| self.option(tap, &interaction).blocked.is_none();
            if let Some(tap) = taps.into_iter().find(free) {
                let started = self.choose(tap, &interaction);
                assert!(matches!(started, Started { .. }), "{started:?}");
                assert_eq!(self.finish(), [Finished]);
                return;
            }
            self.sim.step();
        }
        panic!("nie frei");
    }

    fn pay(&mut self) {
        assert!(matches!(
            self.choose("pub_counter_1", PAY),
            Queued { .. } | Started { .. }
        ));
        let seen = self.finish();
        assert_eq!(seen.last(), Some(&Finished), "{seen:?}");
    }

    /// Setzt sich an den ersten freien Tisch.
    fn sit(&mut self) {
        let chairs = (1..=10).map(|i| format!("pub_chair_{i}"));
        let free = |chair: &String| self.option(chair, SIT).blocked.is_none();
        let chair = chairs.into_iter().find(free).expect("ein freier Stuhl");
        let started = self.choose(&chair, SIT);
        assert!(matches!(started, Started { .. }), "{started:?}");
    }

    fn drink(&mut self, good: &str) -> Vec<PlayerEventKind> {
        self.order(good);
        self.pay();
        self.sit();
        self.finish()
    }

    fn balance(&self) -> Money {
        let account = AccountId::Household(self.sim.player_household().unwrap());
        let ledger = self.sim.world().resource::<Ledger>();
        ledger.balance(&account).unwrap()
    }

    fn carries(&self) -> Vec<(String, bool)> {
        let all = self.sim.player_carried().into_iter();
        all.map(|c| (c.good, c.unpaid)).collect()
    }

    /// Ticks, bis der Alkohol abgebaut ist.
    fn alcohol(&self) -> u64 {
        let effects = self.sim.world().get::<StatusEffects>(self.player);
        let progress = effects.and_then(|e| e.progress.get("hangover"));
        progress.map_or(0, |p| p.ticks)
    }

    fn no_gap(&self) {
        let items = self.sim.world().resource::<Items>();
        for (good, ..) in CARD {
            assert_eq!(items.conservation_gap(good), 0, "{good}");
        }
    }
}

/// Alle fünf Posten: bestellen, zahlen, sitzen, und danach ist das Glas leer.
#[test]
fn von_der_karte_bis_zum_letzten_schluck() {
    for (good, price, glasses) in CARD {
        let mut g = guest_at(EVENING);
        let before = g.balance();
        let shown = g.option("pub_tap_1", &format!("goods.take_{good}"));
        assert_eq!(shown.price, Money(price), "{good}");
        assert!(!shown.too_much, "{good}");
        g.order(good);
        assert_eq!(g.carries(), [(good.to_owned(), true)]);
        // Erst zahlen, dann sitzen.
        let blocked = g.option("pub_chair_1", SIT).blocked;
        assert!(blocked.is_some(), "{good}");
        g.pay();
        assert_eq!(g.balance(), before - Money(price), "{good}");
        assert_eq!(g.carries(), [(good.to_owned(), false)]);
        g.sit();
        let social = g.sim.player_needs().unwrap().values["social"];
        assert_eq!(g.finish(), [Finished], "{good}");
        assert!(g.sim.player_needs().unwrap().values["social"] > social + 20.0);
        assert_eq!(g.carries(), []);
        let hours = g.alcohol() as f64 / SimTime::TICKS_PER_HOUR as f64;
        assert!(
            (hours - 2.0 * f64::from(glasses)).abs() < 0.1,
            "{good}: {hours}"
        );
        g.no_gap();
    }
}

/// Bier und Korn, dann noch ein Bier: Die Karte warnt vorher, das letzte Glas sagt es, einmal. Am
/// nächsten Tag ist der Kater da.
#[test]
fn eins_zu_viel() {
    let mut g = guest_at(EVENING);
    assert_eq!(g.drink("pub_gedeck"), [Finished]);
    assert!(g.option("pub_tap_1", "goods.take_pub_beer").too_much);
    assert!(!g.option("pub_tap_1", "goods.take_pub_lemonade").too_much);
    assert_eq!(g.drink("pub_beer"), [DrankTooMuch, Finished]);
    assert!(g.option("pub_tap_1", "goods.take_pub_beer").too_much);
    assert_eq!(g.drink("pub_beer"), [Finished], "nur einmal");
    let hungover = |g: &Guest| {
        let effects = g.sim.world().get::<StatusEffects>(g.player);
        effects.is_some_and(|e| e.active.contains_key("hangover"))
    };
    assert!(!hungover(&g));
    g.sim.run_until(SimTime::at(2, 8, 0), true);
    assert!(hungover(&g));
}

/// Steht er früher auf, behält er das Glas wie anderes Essen und hat nichts davon getrunken. Er
/// kann sich wieder setzen. Geht er hinaus, bleibt es stehen, und das Geld ist weg.
#[test]
fn frueher_aufstehen() {
    let mut g = guest_at(EVENING);
    let before = g.balance();
    g.order("pub_beer");
    g.pay();
    g.sit();
    g.sim.run_until(g.sim.now() + 1_000, true);
    let now = g.sim.now();
    g.sim.push_intent(now, Intent::AbortInteraction).unwrap();
    assert_eq!(g.finish(), [Aborted(AbortReason::PlayerAborted)]);
    assert_eq!(g.carries(), [("pub_beer".to_owned(), false)]);
    assert_eq!(g.alcohol(), 0);
    g.sit();
    // Mitten im Sitzen hinaus.
    stand_in(&mut g.sim, "sidewalk_b");
    g.sim.step();
    let left = ServingLeft {
        good: "pub_beer".into(),
        qty: 1,
        closing: false,
    };
    assert_eq!(g.kinds(), [Aborted(AbortReason::PlayerAborted), left]);
    assert_eq!((g.carries(), g.alcohol()), (vec![], 0));
    assert_eq!(g.balance(), before - Money(250));
    assert!(!is_shopping(g.sim.world()));
    g.no_gap();
}

/// Auf die Toilette nimmt er es mit, denn die gehört dazu. Unbezahltes geht an der Tür zurück.
#[test]
fn was_mit_hinaus_geht() {
    let mut g = guest_at(EVENING);
    let before = g.balance();
    g.order("pub_coffee");
    g.pay();
    stand_in(&mut g.sim, "pub_wc");
    g.sim.step();
    assert_eq!((g.kinds(), g.carries().len()), (vec![], 1));
    stand_in(&mut g.sim, ROOM);
    g.sim.step();
    g.order("pub_meal");
    stand_in(&mut g.sim, "sidewalk_b");
    g.sim.step();
    let kinds = g.kinds();
    assert!(
        matches!(&kinds[..], [ServingLeft { good, .. }, GoodsReturned { good: back, .. }]
            if good == "pub_coffee" && back == "pub_meal"),
        "{kinds:?}"
    );
    assert_eq!((g.carries(), g.balance()), (vec![], before - Money(180)));
    g.no_gap();
}

/// Bei Ladenschluss darf er zu Ende trinken, auch ohne Ereignissprung gleich. Was dann noch voll
/// ist, wird abgeräumt, und Neues gibt es nicht.
#[test]
fn ladenschluss_beim_sitzen() {
    let mut ends = Vec::new();
    for fast in [false, true] {
        let mut g = guest_at(SimTime::at(1, 22, 30));
        g.order("pub_beer");
        g.order("pub_lemonade");
        g.pay();
        g.sim.run_until(SimTime::at(1, 22, 50), true);
        g.sit();
        g.sim.run_until(SimTime::at(2, 0, 0), fast);
        let events = g.sim.drain_player_events();
        let kinds: Vec<_> = events.iter().map(|e| e.kind.clone()).collect();
        assert!(
            matches!(&kinds[..], [Finished, ServingLeft { closing: true, .. }]),
            "{kinds:?}"
        );
        assert!(events[0].at > SimTime::at(1, 23, 0));
        assert_eq!(g.carries(), []);
        assert_eq!(
            g.choose("pub_tap_1", "goods.take_pub_beer"),
            Rejected(InteractionError::RoomInaccessible)
        );
        g.no_gap();
        ends.push((events[1].at, g.sim.state_hash()));
    }
    assert_eq!(ends[0], ends[1]);
}

/// Jeder Grund, warum etwas nicht geht, ist zu unterscheiden.
#[test]
fn warum_es_nicht_geht() {
    // Montags ist zu.
    let g = guest_at(SimTime::at(0, 19, 0));
    let closed = Some(InteractionError::RoomInaccessible);
    assert_eq!(g.option("pub_tap_1", "goods.take_pub_beer").blocked, closed);

    let mut g = guest_at(EVENING);
    // Ohne Ware und mit unbezahlter ist es derselbe Grund, die Ansicht trennt beides.
    let nothing = Condition::InventoryHasTag(SERVING_TAG.into());
    let nothing = Some(InteractionError::ConditionFailed(nothing));
    assert_eq!(g.option("pub_chair_1", SIT).blocked, nothing);
    g.order("pub_beer");
    assert_eq!(g.option("pub_chair_1", SIT).blocked, nothing);
    // Kein Geld: bestellen geht, zahlen nicht.
    let mut g = guest_from(
        EVENING,
        &PlayerStartDef {
            balance: Some(Money(249)),
            ..PlayerStartDef::default()
        },
    );
    g.order("pub_beer");
    let pay = g.option("pub_counter_1", PAY).blocked;
    let broke = InteractionError::ConditionFailed(Condition::MoneyCoversGoods);
    assert_eq!(pay, Some(broke));
}
