//! Abschnitt „Freizeit“ von `balance.ron` (Issue #246, Notiz 0067): was Untätige tun.

use super::{MINUTES_PER_DAY, check_range};
use crate::registry::{ContentError, Registry};
use crate::tasks::{BINDING_PREFIX, StepDef};
use crate::validator::{Issues, Rule};
use serde::{Deserialize, Serialize};

/// Tasks, die die Simulation für Untätige beim Namen startet, wie
/// [`crate::SHOP_LEAVE_TASK`]. Jeder geht nur zu seiner Eingabe [`PASTIME_GOAL`]; mit einer
/// Eingabe ist er nie selbst Kandidat.
pub const PASTIME_HOME_TASK: &str = "pastime.home";
/// Siehe [`PASTIME_HOME_TASK`].
pub const PASTIME_SHOP_TASK: &str = "pastime.shop";
/// Siehe [`PASTIME_HOME_TASK`].
pub const PASTIME_WALK_TASK: &str = "pastime.walk";

/// Eingabe der drei Tasks: der Ort, zu dem es geht.
pub const PASTIME_GOAL: &str = "place";

/// Höchstes Gewicht einer Beschäftigung (Ladeprüfung).
const MAX_WEIGHT: u32 = 1_000;

/// Wer nichts zu tun hat, bleibt abschnittsweise zu Hause, geht spazieren oder steht im
/// Laden. Die Gewichte zählen im Verhältnis zueinander; sind alle 0, bleibt jeder stehen,
/// wo er ist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PastimeBalance {
    /// Länge eines Abschnitts in Spielminuten. Er beginnt bei jedem zu einer anderen Zeit.
    pub slot_minutes: u32,
    pub weight_home: u32,
    pub weight_walk: u32,
    pub weight_shop: u32,
    /// Raumtyp des Ladens, in dem man steht.
    pub shop_kind: String,
    /// Raumtyp, in dem bleibt, wer keine Wohnung hat.
    pub homeless_kind: String,
    /// Höchstens so viele Untätige zugleich in einem Laden.
    pub max_per_shop: u32,
    /// Höchstens so viele Untätige zugleich in einem Außenbereich.
    pub max_per_zone: u32,
    /// Länge einer Etappe beim Spaziergang: hingehen, dann dort bleiben, bis sie um ist.
    pub walk_stage_minutes: u32,
}

impl Default for PastimeBalance {
    /// Ohne Abschnitt keine Freizeit: alle Gewichte 0.
    fn default() -> Self {
        Self {
            slot_minutes: 60,
            weight_home: 0,
            weight_walk: 0,
            weight_shop: 0,
            shop_kind: "kiosk".into(),
            homeless_kind: "hall".into(),
            max_per_shop: 2,
            max_per_zone: 2,
            walk_stage_minutes: 15,
        }
    }
}

impl PastimeBalance {
    /// Alle Befunde der Wertebereiche.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        for (field, value, min, max) in [
            ("slot_minutes", self.slot_minutes, 10, MINUTES_PER_DAY),
            ("weight_home", self.weight_home, 0, MAX_WEIGHT),
            ("weight_walk", self.weight_walk, 0, MAX_WEIGHT),
            ("weight_shop", self.weight_shop, 0, MAX_WEIGHT),
            ("max_per_shop", self.max_per_shop, 0, 100),
            ("max_per_zone", self.max_per_zone, 0, 100),
            ("walk_stage_minutes", self.walk_stage_minutes, 1, 240),
        ] {
            check_range(&mut out, &format!("pastime.{field}"), value, min, max);
        }
        out
    }
}

/// Zu jeder Beschäftigung mit Gewicht gehört ihr Task, mit genau der Eingabe
/// [`PASTIME_GOAL`] und dem Schritt `GoTo` dorthin.
pub(crate) fn check_pastime(registry: &Registry, issues: &mut Issues) {
    let rules = &registry.balance.pastime;
    // Bei Krankheit, nachts und wenn sonst nichts geht, ist „zu Hause“ das Ziel.
    let any = rules.weight_home + rules.weight_walk + rules.weight_shop > 0;
    let goal = format!("{BINDING_PREFIX}{PASTIME_GOAL}");
    for (id, needed) in [
        (PASTIME_HOME_TASK, any),
        (PASTIME_SHOP_TASK, rules.weight_shop > 0),
        (PASTIME_WALK_TASK, rules.weight_walk > 0),
    ] {
        let reason = match registry.tasks.get(id) {
            None if needed => "fehlt; `balance.pastime` braucht ihn",
            Some(task)
                if task.inputs != [PASTIME_GOAL]
                    || !task.bind_at_start.is_empty()
                    || !matches!(&*task.steps, [StepDef::GoTo(to)] if *to == goal) =>
            {
                "braucht genau die Eingabe `place` und den Schritt `GoTo(\"$place\")`"
            }
            _ => continue,
        };
        issues.push(
            Rule::Schema,
            "tasks.ron",
            ContentError::Invalid {
                id: id.to_owned(),
                reason: reason.to_owned(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> Registry {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        Registry::load_dir(&path).unwrap()
    }

    fn findings(registry: &Registry) -> Vec<String> {
        let mut issues = Issues::default();
        check_pastime(registry, &mut issues);
        issues.0.iter().map(|i| i.error.to_string()).collect()
    }

    #[test]
    fn shipped_pastime_loads() {
        let reg = shipped();
        assert!(reg.balance.pastime.findings().is_empty());
        assert!(findings(&reg).is_empty());
        // Ohne Abschnitt braucht niemand die Tasks.
        assert_eq!(PastimeBalance::default().weight_home, 0);
    }

    #[test]
    fn tasks_must_exist_and_only_walk() {
        let mut reg = shipped();
        reg.tasks.remove(PASTIME_WALK_TASK).unwrap();
        assert_eq!(findings(&reg).len(), 1);
        reg.balance.pastime.weight_walk = 0;
        assert!(findings(&reg).is_empty());
        let task = reg.tasks.get_mut(PASTIME_SHOP_TASK).unwrap();
        task.inputs = vec!["other".into()];
        assert!(findings(&reg)[0].contains("GoTo"));
    }

    #[test]
    fn values_out_of_range_are_reported() {
        let wrong = PastimeBalance {
            slot_minutes: 0,
            max_per_shop: 101,
            weight_walk: MAX_WEIGHT + 1,
            ..PastimeBalance::default()
        };
        assert_eq!(wrong.findings().len(), 3);
    }
}
