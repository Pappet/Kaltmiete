//! Keine Sackgasse: Von jedem Stand aus kommt er wieder auf die Beine, von Hand und im
//! Autopilot.
//!
//! Beides läuft in einer geladenen Kopie, das Spiel selbst merkt davon nichts.

use crate::game::{Game, Step};
use crate::player::{Map, here};
use city_core::geom::mm_to_world;
use city_core::{Intent, ObjectId, PlaceId, SimTime, TimeScale};
use city_sim::economy::{Booking, Party};
use city_sim::player::PlayerEventKind;
use city_sim::{AccountId, object_id};
use std::collections::BTreeMap;

const HOUR: u64 = SimTime::TICKS_PER_HOUR;
const MINUTE: u64 = SimTime::TICKS_PER_MINUTE;

/// Was sein Körper braucht, und womit er es von Hand stillt: das Erste, was geht.
const CARE: [(&str, &[&str]); 5] = [
    ("bladder", &["toilet.use"]),
    ("thirst", &["faucet.drink"]),
    (
        "hunger",
        &[
            "food.eat",
            "meal.eat",
            "food.eat_out",
            "stove.cook",
            "pantry.take",
            "pantry.store",
            "checkout.pay",
            "foodbank.take_meals",
            "foodbank.take",
            "goods.take_groceries",
            "goods.take_snack",
            "goods.take_bread",
        ],
    ),
    ("energy", &["bed.sleep"]),
    ("hygiene", &["shower.use", "faucet.wash_hands"]),
];

/// So gut muss es ihm bei jedem Bedürfnis einmal in zwei Tagen gehen. Nicht an jedem Tag: Am
/// Sonntag haben die Läden zu.
const WELL: f32 = 40.0;
/// Über den nächsten Zahltag hinaus.
const DAYS: u64 = 8;

/// Hat er einen Weg zurück? Liefert, wie gut es ihm am Ende geht.
pub fn check(game: &mut Game) -> Result<(), String> {
    let at = game.sim.now();
    let mut hand = copy(game)?;
    by_hand(&mut hand).map_err(|e| format!("Sackgasse von Hand ab {at}: {e}"))?;
    let mut auto = copy(game)?;
    autopilot(&mut auto).map_err(|e| format!("Sackgasse im Autopilot ab {at}: {e}"))
}

fn copy(game: &mut Game) -> Result<Game, String> {
    let sim = game.reloaded()?;
    Ok(Game::with(game, sim))
}

/// Bestwerte je Bedürfnis an einem Tag.
#[derive(Default)]
struct Best(BTreeMap<String, f32>);

impl Best {
    fn note(&mut self, game: &Game) {
        for (need, value) in game.sim.player_needs().unwrap().values {
            let best = self.0.entry(need).or_insert(value);
            *best = best.max(value);
        }
    }

    fn judge(&mut self, day: u64) -> Result<(), String> {
        for (need, _) in CARE {
            let best = self.0[need];
            if best < WELL {
                return Err(format!("{need} am Tag {day} danach höchstens {best:.0}"));
            }
        }
        self.0.clear();
        Ok(())
    }
}

fn autopilot(game: &mut Game) -> Result<(), String> {
    game.apply(Step::Send(Intent::SetTimeScale(TimeScale::Headless)))?;
    game.apply(Step::Send(Intent::SetAutopilot(true)))?;
    let mut paid = false;
    let mut best = Best::default();
    for day in 1..=DAYS {
        for _ in 0..24 * 6 {
            let at = game.sim.now() + 10 * MINUTE;
            game.apply(Step::Until(at))?;
            best.note(game);
            paid |= earned(game);
        }
        if day % 2 == 0 {
            best.judge(day)?;
        }
    }
    if !paid {
        return Err("kein Geld verdient".into());
    }
    Ok(())
}

/// Kam seit dem letzten Aufruf Geld in seine Kasse?
fn earned(game: &mut Game) -> bool {
    let account = game.sim.player_household().map(AccountId::Household);
    let bookings = game.sim.drain_bookings();
    let to = |b: &Booking| match &b.to {
        Party::Account(to) => Some(to) == account.as_ref(),
        Party::OutsideWorld(_) => false,
    };
    bookings.iter().any(|b| b.result.is_ok() && to(b))
}

fn by_hand(game: &mut Game) -> Result<(), String> {
    game.apply(Step::Send(Intent::SetLapse(None)))?;
    game.apply(Step::Send(Intent::SetTimeScale(TimeScale::X20)))?;
    game.apply(Step::Send(Intent::SetAutopilot(false)))?;
    for _ in 0..3 {
        game.apply(Step::Send(Intent::AbortInteraction))?;
        let at = game.sim.now() + 1;
        game.apply(Step::Until(at))?;
    }
    if let Some(task) = game.sim.player_task() {
        return Err(format!("lässt sich nicht abbrechen: {task:?}"));
    }
    if let Some(c) = game.sim.player_carried().iter().find(|c| c.unpaid) {
        return Err(format!("hält nach dem Abbruch unbezahlt {c:?}"));
    }
    let map = Map::new(game);
    let street = map.place(game, "sidewalk_a");
    if !map.reachable(game, here(&game.sim)).contains_key(&street) {
        return Err(format!("kommt nicht auf die Straße von {:?}", key(game)));
    }
    let mut bot = Sensible { map };
    let mut best = Best::default();
    let mut paid = false;
    for day in 1..=DAYS {
        let end = game.sim.now() + 24 * HOUR;
        while game.sim.now() < end {
            bot.care(game, &mut best)?;
            best.note(game);
            let at = game.sim.now() + 10 * MINUTE;
            game.apply(Step::Until(at))?;
            best.note(game);
            paid |= earned(game);
        }
        if day % 2 == 0 {
            best.judge(day)?;
        }
    }
    if !paid {
        return Err("kein Geld bekommen".into());
    }
    Ok(())
}

fn key(game: &Game) -> String {
    let layout = game.registry.district_layout("mini").unwrap();
    layout.place_key(here(&game.sim)).unwrap_or("?").to_owned()
}

/// Ein Mensch, der nichts Besonderes kann: Er tut, was das nötigste Bedürfnis stillt.
struct Sensible {
    map: Map,
}

impl Sensible {
    fn care(&mut self, game: &mut Game, best: &mut Best) -> Result<(), String> {
        // Mit Ware in der Hand geht er erst zur Kasse: Vor der Tür ginge sie zurück.
        let bag: u32 = (game.sim.player_carried().iter())
            .map(|c| if c.unpaid { c.qty } else { 0 })
            .sum();
        if bag > 0 {
            // Für ein paar Tage, am Sonntag ist zu.
            let more = bag < 6
                && !game.sim.player_homeless()
                && self.try_here(game, "goods.take_groceries")?;
            if more || self.try_here(game, "checkout.pay")? {
                return Ok(());
            }
        }
        let needs = game.sim.player_needs().unwrap().values;
        let mut urgent: Vec<_> = CARE
            .iter()
            .map(|(need, ways)| (needs[*need], *ways))
            .collect();
        urgent.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (value, ways) in urgent {
            if value > 60.0 {
                break;
            }
            // Ohne Wohnung fehlt der Herd, rohe Zutaten nützen ihm dann nichts.
            let raw = ["goods.take_groceries", "foodbank.take"];
            let homeless = game.sim.player_homeless();
            for way in ways.iter().filter(|w| !(homeless && raw.contains(w))) {
                if self.try_it(game, way)? {
                    best.note(game);
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Geht hin und tut es, wenn es irgendwo geht.
    fn try_it(&mut self, game: &mut Game, way: &str) -> Result<bool, String> {
        let places = self.map.reachable(game, here(&game.sim));
        self.try_at(game, way, |place| places.contains_key(&place))
    }

    /// Tut es, wenn es in diesem Raum geht.
    fn try_here(&mut self, game: &mut Game, way: &str) -> Result<bool, String> {
        let here = here(&game.sim);
        self.try_at(game, way, |place| place == here)
    }

    fn try_at(
        &mut self,
        game: &mut Game,
        way: &str,
        near: impl Fn(PlaceId) -> bool,
    ) -> Result<bool, String> {
        let layout = game.registry.district_layout("mini").unwrap();
        let offers = |o: &str| {
            game.registry.objects[o]
                .interactions
                .iter()
                .any(|i| i == way)
        };
        let found: Vec<(ObjectId, PlaceId)> = layout
            .placed_objects()
            .iter()
            .filter(|o| offers(&o.object_type) && near(o.place))
            .map(|o| (object_id("mini", &o.key), o.place))
            .collect();
        for (object, place) in found {
            if here(&game.sim) != place {
                self.stand(game, place)?;
            }
            let options = game.sim.player_options(object);
            let fits = |o: &&city_sim::player::PlayerOption| {
                o.interaction == way && o.blocked.is_none() && !o.staff_only && !o.serves
            };
            if !options.iter().any(|o| fits(&o)) {
                continue;
            }
            game.answers.clear();
            game.apply(Step::Send(Intent::ChooseInteraction {
                object,
                interaction: way.to_owned(),
            }))?;
            for _ in 0..60 * 12 {
                let at = game.sim.now() + MINUTE;
                game.apply(Step::Until(at))?;
                if game.sim.player_task().is_none() {
                    break;
                }
            }
            return Ok(game
                .answers
                .iter()
                .any(|e| e.kind == PlayerEventKind::Finished));
        }
        Ok(false)
    }

    fn stand(&self, game: &mut Game, place: PlaceId) -> Result<(), String> {
        let position = mm_to_world(self.map.middle(place));
        let (yaw, pitch) = (0.0, 0.0);
        game.apply(Step::Send(Intent::PlayerPose {
            position,
            yaw,
            pitch,
        }))?;
        let at = game.sim.now() + MINUTE;
        game.apply(Step::Until(at))
    }
}
