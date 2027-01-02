//! Der Spieler als Gast in der Kneipe (Notiz 0108): speichern mit dem Glas in der Hand, beim
//! Trinken, zwischen zwei Gläsern und im Kater.

use super::*;
use crate::status::StatusEffects;

struct Evening {
    registry: Registry,
    sim: SimWorld,
    id: AgentId,
}

impl Evening {
    fn entity(&self) -> Entity {
        self.sim.world().resource::<AgentIndex>().0[&self.id]
    }

    fn send(&mut self, intent: Intent) {
        self.sim.push_intent(self.sim.now(), intent).unwrap();
        self.sim.step();
    }

    fn choose(&mut self, key: &str, interaction: &str) {
        self.send(Intent::ChooseInteraction {
            object: object_id("mini", key),
            interaction: interaction.into(),
        });
    }

    fn busy(&self) -> bool {
        self.sim.world().get::<CurrentTask>(self.entity()).is_some()
    }

    fn wait(&mut self) {
        let end = self.sim.now() + SimTime::TICKS_PER_HOUR;
        while self.busy() {
            assert!(self.sim.now() < end, "wird nicht fertig");
            self.sim.step();
        }
    }

    fn carries(&self) -> usize {
        self.sim.player_carried().len()
    }

    /// Bestellt und zahlt.
    fn order(&mut self, good: &str) {
        let end = self.sim.now() + SimTime::TICKS_PER_HOUR;
        while self.carries() == 0 {
            assert!(self.sim.now() < end, "er bekommt nichts");
            self.choose("pub_tap_1", &format!("goods.take_{good}"));
            self.wait();
        }
        while self.sim.player_carried()[0].unpaid {
            assert!(self.sim.now() < end, "er wird nicht bedient");
            self.choose("pub_counter_1", "checkout.pay");
            self.wait();
        }
    }

    fn sit(&mut self) {
        let mut chairs = (1..=10).map(|i| format!("pub_chair_{i}"));
        let free = |chair: &String| {
            let options = self.sim.player_options(object_id("mini", chair));
            options.iter().any(|o| o.blocked.is_none())
        };
        let chair = chairs.find(free).expect("ein freier Stuhl");
        self.choose(&chair, "pub.sit");
        assert!(self.busy());
    }

    fn hungover(&self) -> bool {
        let effects = self.sim.world().get::<StatusEffects>(self.entity());
        effects.is_some_and(|e| e.active.contains_key("hangover"))
    }

    /// Die geladene Welt läuft bis `to` wie die ohne Laden und gibt dieselben Antworten.
    fn check(&mut self, name: &str, to: SimTime) -> Vec<PlayerEventKind> {
        let [mut straight, mut loaded] = [(); 2].map(|()| reload(&self.sim, &self.registry));
        assert_eq!(loaded.state_hash(), self.sim.state_hash(), "{name}");
        straight.run_until(to, false);
        let middle = self.sim.now() + (to.ticks() - self.sim.now().ticks()) / 2;
        loaded.run_until(middle, true);
        let mut answers = loaded.drain_player_events();
        let mut loaded = reload(&loaded, &self.registry);
        loaded.run_until(to, true);
        assert!(bytes(&loaded) == bytes(&straight), "{name}");
        answers.extend(loaded.drain_player_events());
        assert_eq!(answers, straight.drain_player_events(), "{name}");
        answers.into_iter().map(|e| e.kind).collect()
    }
}

#[test]
fn evening_in_the_pub_survives() {
    let (registry, mut sim) = mini();
    let id = spawn_player(&registry, &mut sim);
    sim.run_until(SimTime::at(1, 19, 0), true);
    let inside = stand_in(&sim, "pub_taproom");
    let mut e = Evening { registry, sim, id };
    e.send(inside);

    e.order("pub_gedeck");
    e.sim.drain_player_events();
    // Mit dem bezahlten Glas in der Hand, bis die Kneipe schließt.
    let left = PlayerEventKind::ServingLeft {
        good: "pub_gedeck".into(),
        qty: 1,
        closing: true,
    };
    assert_eq!(e.check("Glas in der Hand", SimTime::at(2, 0, 0)), [left]);

    e.sit();
    e.sim.run_until(e.sim.now() + 900, true);
    e.sim.drain_player_events();
    let soon = e.sim.now() + SimTime::TICKS_PER_HOUR;
    let drunk = e.check("beim Trinken", soon);
    assert_eq!(drunk, [PlayerEventKind::Finished]);
    e.wait();
    assert_eq!(e.carries(), 0);

    // Was er schon getrunken hat, zählt nach dem Laden mit.
    e.sim = reload(&e.sim, &e.registry);
    e.order("pub_beer");
    e.sit();
    e.sim.drain_player_events();
    let soon = e.sim.now() + SimTime::TICKS_PER_HOUR;
    let drunk = e.check("das Glas zu viel", soon);
    assert_eq!(
        drunk,
        [PlayerEventKind::DrankTooMuch, PlayerEventKind::Finished]
    );
    e.wait();
    e.sim.drain_player_events();
    e.check("auf dem Weg zum Kater", SimTime::at(2, 6, 0));
    e.sim.run_until(SimTime::at(2, 6, 0), true);
    assert!(e.hungover());
    e.check("im Kater", SimTime::at(3, 0, 0));
    e.sim.run_until(SimTime::at(3, 0, 0), true);
    assert!(!e.hungover());
}
