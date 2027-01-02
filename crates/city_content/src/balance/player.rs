//! Abschnitt „Spieler“ des Balancing-Profils: Startausstattung (Notiz 0050), Größe des
//! Postfachs und Grenzen des Zeitraffers (Notiz 0059).

use super::{MAX_START_BALANCE, check_range};
use crate::player_start::StartDunning;
use crate::registry::ContentError;
use city_core::Money;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Womit der Spieler beginnt, was sein Postfach fasst und wann sein Zeitraffer endet. Der Standard im Code ist der
/// ausgelieferte Wert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerBalance {
    /// Startguthaben der Haushaltskasse in Cent.
    pub balance: Money,
    /// Portionen im Kühlschrank der Wohnung.
    pub pantry: u32,
    /// Höchstzahl der Nachrichten im Postfach; eine neue verdrängt eine alte.
    pub mailbox_limit: u32,
    /// Dringlichkeit in Promille, ab der ein Bedürfnis kritisch ist und den Zeitraffer
    /// beendet.
    pub critical_urgency_milli: u32,
    /// Vorgeschlagene Weckzeit ohne Schicht, in Minuten nach Mitternacht.
    pub wake_minute: u32,
    /// So viele Spielminuten vor Schichtbeginn endet der Zeitraffer, bei weitem Weg
    /// früher.
    pub shift_lead_minutes: u32,
    /// Ab so vielen Spielminuten Schlaf gibt es beim Aufwachen einen Tagesrückblick.
    pub recap_sleep_minutes: u32,
    /// Einmalige Gebühr für die nach einer Räumung eingelagerten Sachen (Notiz 0070).
    pub storage_fee: Money,
    /// Bekommt sein Haushalt den Grundbedarf? Szenarien schalten ihn mit
    /// [`PlayerStartDef::no_benefit`] ab.
    pub social_benefit: bool,
}

impl Default for PlayerBalance {
    fn default() -> Self {
        Self {
            balance: Money::from_euros(250),
            pantry: 3,
            mailbox_limit: 50,
            critical_urgency_milli: 800,
            wake_minute: 420,
            shift_lead_minutes: 60,
            recap_sleep_minutes: 240,
            storage_fee: Money::from_euros(10),
            social_benefit: true,
        }
    }
}

impl PlayerBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let balance = self.balance;
        check_range(
            &mut out,
            "player.balance",
            balance,
            Money::ZERO,
            MAX_START_BALANCE,
        );
        check_range(&mut out, "player.pantry", self.pantry, 0, 1_000);
        check_range(
            &mut out,
            "player.mailbox_limit",
            self.mailbox_limit,
            1,
            1_000,
        );
        check_range(
            &mut out,
            "player.critical_urgency_milli",
            self.critical_urgency_milli,
            1,
            1_000,
        );
        check_range(&mut out, "player.wake_minute", self.wake_minute, 0, 1_439);
        check_range(
            &mut out,
            "player.shift_lead_minutes",
            self.shift_lead_minutes,
            0,
            720,
        );
        check_range(
            &mut out,
            "player.recap_sleep_minutes",
            self.recap_sleep_minutes,
            1,
            1_440,
        );
        check_range(
            &mut out,
            "player.storage_fee",
            self.storage_fee,
            Money::ZERO,
            Money::from_euros(1_000),
        );
        out
    }

    /// Die Startausstattung mit den gesetzten Werten aus `change`.
    pub fn with(self, change: &PlayerStartDef) -> Self {
        Self {
            balance: change.balance.unwrap_or(self.balance),
            pantry: change.pantry.unwrap_or(self.pantry),
            ..self
        }
    }
}

/// Ein Spieler im Szenario (`ScenarioDef::player`). Gesetzte Werte für Kasse und Vorrat
/// ersetzen die aus `balance.ron`.
///
/// `None` und leere Felder heißen: wie bei jedem Bewohner zu Beginn, also Bedürfnisse nach
/// `needs.ron`, gesund, ohne Rückstand, zu Hause. Sie werden auch nicht geschrieben (Notiz 0060).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerStartDef {
    /// Startguthaben in Cent.
    pub balance: Option<Money>,
    /// Portionen im Kühlschrank der Wohnung.
    pub pantry: Option<u32>,
    /// Mit eingeschaltetem Autopilot beginnen (Notiz 0058). Geschrieben nur, wenn an.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub autopilot: bool,
    /// Bedürfnis → Wert 0–100. Die übrigen beginnen wie bei jedem Bewohner.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub needs: BTreeMap<String, f32>,
    /// Status-Effekt → Stärke bis 1, z. B. `{"cold": 0.6}`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub status: BTreeMap<String, f32>,
    /// Offene Miete in Cent, Gebühren eingeschlossen. Seit wann sie offen ist, folgt aus
    /// Startzeit und Mahnstufe ([`crate::overdue_since`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrears: Option<Money>,
    /// Mahnstufe zum Rückstand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dunning: Option<StartDunning>,
    /// Ort im Viertel, an dem er beginnt; sonst seine Wohnung.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// Ort hinter der Tür von `place`, vor der er beginnt; sonst die erste (Notiz 0108). Nur für die
    /// Ansicht: In der Simulation zählt `place`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub door: Option<String>,
    /// Theke im Viertel, an deren Kasse er ohne Stelle Personal ist (Notiz 0061). Ohne `place` beginnt er in ihrem Raum, in der Ansicht dahinter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub till: Option<String>,
    /// Ladeneinheit, in der er die offene Stelle schon hat (Notiz 0063). Beginnt er vor der
    /// Schicht, ist heute seine erste, sonst die nächste.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// Gebäude, das er beim Einzug kauft (M5, Notiz 0098): Anzahlung und Nebenkosten gehen von
    /// `balance` ab, der Rest läuft in Raten. Es muss das sein, das der Makler anbietet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub house: Option<String>,
    /// Ohne Sozialleistung (Issue #171), um den Weg allein über Arbeit zu prüfen. Geschrieben nur,
    /// wenn gesetzt.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_benefit: bool,
    /// Ohne offene Stellen im Viertel (Issue #171): Es bleiben Gelegenheitsjobs.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_openings: bool,
    /// Ohne Pfandsammeln im Autopilot (Issue #177), um zu prüfen, was Jobs allein bringen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_foraging: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BalanceDef, ScenarioDef};

    /// Der Standard im Code ist der ausgelieferte Abschnitt; ein Teilabschnitt
    /// nimmt für den Rest die Standards.
    #[test]
    fn standard_ist_der_ausgelieferte_abschnitt() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/balance.ron");
        let shipped: BalanceDef = crate::registry::read_ron(path.as_ref()).unwrap();
        assert_eq!(shipped.player, PlayerBalance::default());
        let part: BalanceDef = ron::from_str("Balance(player: (pantry: 9))").unwrap();
        assert_eq!(part.player.pantry, 9);
        assert_eq!(part.player.balance, PlayerBalance::default().balance);
        let negative: BalanceDef = ron::from_str("Balance(player: (balance: -1))").unwrap();
        let error = negative.validate().unwrap_err().to_string();
        assert!(error.contains("balance.player.balance"), "{error}");

        // Auch die Prüfung des ganzen Contents meldet ihn.
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
        let mut registry = crate::Registry::load_dir(dir).unwrap();
        registry.balance.player.balance = Money(-1);
        let error = registry.validate().unwrap_err().to_string();
        assert!(error.contains("balance.player.balance"), "{error}");
    }

    /// `player: Some(())` nimmt alles aus `balance.ron`, gesetzte Werte gehen
    /// vor. Ohne Feld gibt es keinen Spieler, und geschrieben wird es dann auch nicht.
    #[test]
    fn spieler_im_szenario() {
        let parse = |player: &str| -> ScenarioDef {
            let text =
                format!(r#"Scenario(name: "x", district: "mini", seed: 1, days: 1{player})"#);
            ron::from_str(&text).unwrap()
        };
        let base = PlayerBalance::default();
        let none = parse("");
        assert_eq!(none.player, None);
        assert!(!ron::to_string(&none).unwrap().contains("player"));
        assert_eq!(
            base.with(&parse(", player: Some(())").player.unwrap()),
            base
        );
        let changed = parse(", player: Some((balance: Some(0)))").player.unwrap();
        let want = PlayerBalance {
            balance: Money::ZERO,
            ..base
        };
        assert_eq!(base.with(&changed), want);

        // Der Autopilot ist aus, wenn nichts dasteht, und steht dann auch nicht da.
        let on = parse(", player: Some((autopilot: true))");
        assert!(!changed.autopilot && on.player.as_ref().unwrap().autopilot);
        let written = |def: &ScenarioDef| ron::to_string(def).unwrap();
        assert!(!written(&parse(", player: Some(())")).contains("autopilot"));
        assert_eq!(ron::from_str::<ScenarioDef>(&written(&on)).unwrap(), on);
    }
}
