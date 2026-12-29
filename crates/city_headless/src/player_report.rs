//! Kennzahlen des Spielers (Issue #165): Nachrichten in seinem Postfach. Ohne
//! Spieler im Szenario steht davon nichts im Report.

use city_sim::SimWorld;
use city_sim::player::MessageKind;
use serde::Serialize;
use std::collections::BTreeMap;

/// Der Spieler an einem Spieltag, auch nach seiner Räumung.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PlayerMetrics {
    /// An diesem Tag gekommene Nachrichten je Art (`post_neu`). Was die Obergrenze
    /// des Postfachs noch am selben Tag verdrängt, fehlt.
    pub messages: BTreeMap<&'static str, u64>,
    /// Ungelesene Nachrichten am Tagesende (`post_ungelesen`).
    pub unread: u64,
}

impl PlayerMetrics {
    /// Misst am Tagesende. `next_id` ist die erste Nachricht, die noch kein Tag
    /// gezählt hat, am ersten Tag also 0: Was beim Einzug kaputt ist, meldet das
    /// Postfach schon beim Aufbau.
    pub(crate) fn measure(next_id: &mut u64, sim: &SimWorld) -> Self {
        let mut m = Self {
            unread: sim.player_unread() as u64,
            ..Self::default()
        };
        let from = *next_id;
        for message in sim.player_messages().filter(|m| m.id >= from) {
            *m.messages.entry(key(&message.kind)).or_default() += 1;
            *next_id = message.id + 1;
        }
        m
    }

    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert); Arten nur mit Werten.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, u64)> {
        let new = self
            .messages
            .iter()
            .map(|(kind, n)| ("post_neu", *kind, *n));
        new.chain([("post_ungelesen", "", self.unread)]).collect()
    }
}

/// Name der Art im Report.
fn key(kind: &MessageKind) -> &'static str {
    match kind {
        MessageKind::SocialBenefit { .. } => "sozialleistung",
        MessageKind::Rent { .. } => "miete",
        MessageKind::Reminder { .. } => "mahnung",
        MessageKind::SecondReminder { .. } => "zweite_mahnung",
        MessageKind::Termination { .. } => "kuendigung",
        MessageKind::Eviction { .. } => "raeumung",
        MessageKind::Defect { .. } => "defekt",
        MessageKind::Repair { .. } => "reparatur",
        MessageKind::Hired { .. } => "zusage",
        MessageKind::Wage { .. } => "lohn",
        MessageKind::Warning { .. } => "verwarnung",
        MessageKind::Dismissal { .. } => "stelle_gekuendigt",
        MessageKind::GigCrates { .. } => "kistenjob",
        MessageKind::GigRepair { .. } => "reparaturjob",
    }
}

#[cfg(test)]
mod tests {
    use crate::{RunConfig, run};
    use city_content::{ObjectOverride, PlayerStartDef, Registry, ScenarioDef};
    use std::path::Path;

    fn report(player: bool, days: u64) -> crate::Report {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let mut registry = Registry::load_dir(content).unwrap();
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, days);
        scenario.player = player.then(PlayerStartDef::default);
        let broken = ObjectOverride {
            broken: Some(true),
            ..ObjectOverride::default()
        };
        scenario.objects.insert("a_flat_2_radiator".into(), broken);
        scenario.apply(&mut registry).unwrap();
        run(&RunConfig::from_scenario(&scenario), &registry).unwrap()
    }

    /// Jede Nachricht zählt an ihrem Tag: der Defekt vom Einzug am ersten, das Geld
    /// am ersten Zahltag. Ohne Spieler steht nichts im Report.
    #[test]
    fn postfach_im_report() {
        let with = report(true, 8);
        let csv = with.to_csv();
        let rows: Vec<&str> = csv.lines().filter(|l| l.contains(",post_")).collect();
        let mut want = vec!["1,post_neu,defekt,1".to_owned()];
        want.extend((1..=7).map(|day| format!("{day},post_ungelesen,,1")));
        want.push("8,post_neu,miete,1".to_owned());
        want.push("8,post_neu,sozialleistung,1".to_owned());
        want.push("8,post_ungelesen,,3".to_owned());
        assert_eq!(rows, want);
        let json = serde_json::to_value(&with).unwrap();
        assert_eq!(json["days"][7]["player"]["messages"]["miete"], 1);
        assert_eq!(json["days"][7]["player"]["unread"], 3);

        let without = report(false, 1);
        assert!(!without.to_csv().contains("post_"));
        let json = serde_json::to_value(&without).unwrap();
        assert_eq!(json["days"][0].get("player"), None);
    }
}
