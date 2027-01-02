//! Abschnitt „Aktionswahl“ von `balance.ron` (Issue #58, Notiz 0048):
//! Gewichte und Schwellen der Bewertung, mit der ein Bewohner seine nächste
//! Handlung wählt.
//!
//! Punkte sind die Einheit des Scores: Dringlichkeit (0 bis 1) mal Gewinn auf der
//! Bedürfnisskala (0 bis 100) mal Persönlichkeit.

use super::check_range;
use crate::registry::ContentError;
use serde::{Deserialize, Serialize};

/// Höchstes Gewicht in Punkten (Ladeprüfung).
const MAX_POINTS: f32 = 1_000.0;

/// Der Standard im Code ist der ausgelieferte Wert.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DecisionBalance {
    /// Abzug je Spielminute Weg, in Punkten.
    pub route_cost_per_minute: f32,
    /// Abzug in Punkten, wenn der Preis die ganze Haushaltskasse kostet, sonst
    /// anteilig.
    pub money_cost_points: f32,
    /// Um diesen Anteil ändert volle Sparsamkeit (±1) den Geldabzug.
    pub money_cost_thrift: f32,
    /// Höchster Geldabzug einer Haushaltsaufgabe in Punkten: Der Einkauf für den
    /// Haushalt soll nicht an der Sparsamkeit scheitern.
    pub household_money_cost_cap: f32,
    /// Abzug in Punkten, wenn die Handlung nicht zum Planblock passt: harter …
    pub plan_penalty_hard: f32,
    /// … weicher …
    pub plan_penalty_soft: f32,
    /// … und offener Block.
    pub plan_penalty_open: f32,
    /// Zuschlag in Punkten für Körperpflege in der Morgenroutine (Notiz 0022).
    pub plan_bonus_morning: f32,
    /// Der Zuschlag gilt nur, solange ein Hauptbedürfnis noch diesen Anteil des
    /// beworbenen Gewinns aufnehmen kann: Niemand duscht zweimal am Morgen.
    pub morning_min_gain_share: f32,
    /// In der Stunde vor dem Aufbruch zur Schicht hat ein Bedürfnis unter diesem
    /// Wert Vorrang (Notiz 0053), in Bedürfnispunkten.
    pub pre_shift_floor: f32,
    /// So viele Bedürfnispunkte muss eine Handlung dafür bringen, ebenso bei
    /// `critical_thirst`.
    pub pre_shift_min_gain: f32,
    /// Durst unter diesem Wert geht zu jeder Zeit vor, sobald Trinken in der
    /// engeren Wahl steht (Notiz 0022), in Bedürfnispunkten; 0 schaltet die
    /// Regel ab.
    pub critical_thirst: f32,
    /// Zur Auswahl steht nur, was mindestens diesen Anteil des besten Scores
    /// erreicht.
    pub min_share_of_best: f32,
    /// Vorlieben-Zuschlag in Punkten bei voller Ausprägung einer
    /// Persönlichkeitsachse.
    pub preference_points: f32,
    /// Abzug in Punkten für Handlungen mit dem Tag `own_bath` außerhalb des
    /// eigenen Hauses, solange der Haushalt eine Wohnung hat (Notiz 0107).
    pub away_bath_points: f32,
    /// Hauptbedürfnis ist, was mindestens diesen Anteil des größten beworbenen
    /// Gewinns bringt (Notiz 0017).
    pub primary_need_share: f32,
    /// Anlass: Mindestens ein Hauptbedürfnis muss diese Dringlichkeit haben
    /// (Notiz 0017).
    pub min_occasion_urgency: f32,
    /// Dringlichkeit des Pflichtdrucks beim Aufbruch und zu Beginn der Schicht …
    pub duty_ramp_start: f32,
    /// … und so viele Spielminuten nach Schichtbeginn ist er voll (1).
    pub duty_ramp_minutes: u16,
    /// Nach einem Abbruch wählt der Bewohner denselben Task so viele Minuten
    /// nicht wieder.
    pub abort_cooldown_minutes: u16,
    /// Priorität von „Kunde wartet“: Der Ruf unterbricht Handlungen mit
    /// `interruptible: Priority(n)`, wenn n kleiner ist.
    pub customer_waiting_priority: u8,
    /// Zuschlag je Prioritätspunkt für die Handlung, zu der ein Ereignis ruft.
    pub event_points_per_priority: f32,
}

impl Default for DecisionBalance {
    fn default() -> Self {
        Self {
            route_cost_per_minute: 0.2,
            money_cost_points: 40.0,
            money_cost_thrift: 0.5,
            household_money_cost_cap: 10.0,
            plan_penalty_hard: 60.0,
            plan_penalty_soft: 20.0,
            plan_penalty_open: 5.0,
            plan_bonus_morning: 20.0,
            morning_min_gain_share: 0.15,
            pre_shift_floor: 30.0,
            pre_shift_min_gain: 30.0,
            critical_thirst: 15.0,
            min_share_of_best: 0.5,
            preference_points: 5.0,
            away_bath_points: 5.0,
            primary_need_share: 0.5,
            min_occasion_urgency: 0.1,
            duty_ramp_start: 0.5,
            duty_ramp_minutes: 30,
            abort_cooldown_minutes: 120,
            customer_waiting_priority: 80,
            event_points_per_priority: 2.0,
        }
    }
}

impl DecisionBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        for (field, value, max) in [
            ("route_cost_per_minute", self.route_cost_per_minute, 10.0),
            ("money_cost_points", self.money_cost_points, MAX_POINTS),
            ("money_cost_thrift", self.money_cost_thrift, 1.0),
            (
                "household_money_cost_cap",
                self.household_money_cost_cap,
                MAX_POINTS,
            ),
            ("plan_penalty_hard", self.plan_penalty_hard, MAX_POINTS),
            ("plan_penalty_soft", self.plan_penalty_soft, MAX_POINTS),
            ("plan_penalty_open", self.plan_penalty_open, MAX_POINTS),
            ("plan_bonus_morning", self.plan_bonus_morning, MAX_POINTS),
            ("morning_min_gain_share", self.morning_min_gain_share, 1.0),
            ("pre_shift_floor", self.pre_shift_floor, 100.0),
            ("pre_shift_min_gain", self.pre_shift_min_gain, 100.0),
            ("critical_thirst", self.critical_thirst, 100.0),
            ("min_share_of_best", self.min_share_of_best, 1.0),
            ("preference_points", self.preference_points, MAX_POINTS),
            ("away_bath_points", self.away_bath_points, MAX_POINTS),
            ("primary_need_share", self.primary_need_share, 1.0),
            ("min_occasion_urgency", self.min_occasion_urgency, 1.0),
            ("duty_ramp_start", self.duty_ramp_start, 1.0),
            (
                "event_points_per_priority",
                self.event_points_per_priority,
                100.0,
            ),
        ] {
            check_range(&mut out, &format!("decision.{field}"), value, 0.0, max);
        }
        for (field, value, max) in [
            ("duty_ramp_minutes", self.duty_ramp_minutes, 240),
            ("abort_cooldown_minutes", self.abort_cooldown_minutes, 1440),
            (
                "customer_waiting_priority",
                u16::from(self.customer_waiting_priority),
                100,
            ),
        ] {
            check_range(&mut out, &format!("decision.{field}"), value, 1, max);
        }
        for (field, value, lower_field, lower) in [
            (
                "plan_penalty_hard",
                self.plan_penalty_hard,
                "plan_penalty_soft",
                self.plan_penalty_soft,
            ),
            (
                "plan_penalty_soft",
                self.plan_penalty_soft,
                "plan_penalty_open",
                self.plan_penalty_open,
            ),
        ] {
            if value < lower {
                out.push(ContentError::Invalid {
                    id: format!("balance.decision.{field}"),
                    reason: format!("{value} liegt unter {lower_field} ({lower})"),
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BalanceDef;

    /// Der Standard im Code ist der ausgelieferte Abschnitt, und jedes Feld
    /// steht wirklich in der Datei; ein Teilabschnitt nimmt für den Rest die
    /// Standards.
    #[test]
    fn balance_decision_defaults_match_shipped() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/balance.ron");
        let shipped: BalanceDef = crate::registry::read_ron(path.as_ref()).unwrap();
        assert_eq!(shipped.decision, DecisionBalance::default());
        let text = std::fs::read_to_string(path).unwrap();
        for field in fields() {
            assert!(text.contains(&format!(" {field}: ")), "{field}");
        }
        let part: BalanceDef =
            ron::from_str("Balance(decision: (plan_penalty_soft: 30.0))").unwrap();
        let expected = DecisionBalance {
            plan_penalty_soft: 30.0,
            ..DecisionBalance::default()
        };
        assert_eq!(part.decision, expected);
        part.validate().unwrap();
    }

    /// Alle Feldnamen, aus der Serialisierung.
    fn fields() -> Vec<String> {
        let text = ron::to_string(&DecisionBalance::default()).unwrap();
        text.trim_matches(['(', ')'])
            .split(',')
            .map(|pair| pair.split(':').next().unwrap().to_owned())
            .collect()
    }

    /// Jedes Feld hat einen Bereich: Zu klein, zu groß und nicht endlich werden
    /// mit Pfad, Wert und Bereich abgelehnt.
    #[test]
    fn every_field_has_a_range() {
        let whole = [
            ("duty_ramp_minutes", ["0", "241"]),
            ("abort_cooldown_minutes", ["0", "1441"]),
            ("customer_waiting_priority", ["0", "101"]),
        ];
        let fields = fields();
        assert_eq!(fields.len(), 22);
        for field in &fields {
            let whole = whole.iter().find(|(f, _)| f == field);
            let values = whole.map_or(&["-1", "1001", "NaN", "inf"][..], |(_, v)| v);
            for value in values {
                let text = format!("Balance(decision: ({field}: {value}))");
                let def: BalanceDef = ron::from_str(&text).unwrap();
                let error = def.validate().expect_err(&text).to_string();
                let expected = format!("balance.decision.{field}`: {value}, erlaubt ");
                assert!(error.contains(&expected), "{error}");
            }
        }
    }

    #[test]
    fn decision_findings_name_value_and_range() {
        let def = DecisionBalance {
            plan_penalty_hard: 10.0,
            plan_penalty_open: 25.0,
            min_share_of_best: 1.5,
            ..DecisionBalance::default()
        };
        let found: Vec<String> = def.findings().iter().map(ToString::to_string).collect();
        assert_eq!(found.len(), 3, "{found:#?}");
        for (text, part) in found.iter().zip([
            "balance.decision.min_share_of_best`: 1.5, erlaubt 0 bis 1",
            "plan_penalty_hard`: 10 liegt unter plan_penalty_soft (20)",
            "plan_penalty_soft`: 20 liegt unter plan_penalty_open (25)",
        ]) {
            assert!(text.contains(part), "{text}");
        }
    }
}
