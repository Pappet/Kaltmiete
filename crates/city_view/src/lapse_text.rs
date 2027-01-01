//! Texte zum Warten und Schlafen (Issue #166): Kasten, Zeile unter dem Kompass und der Grund
//! des Endes. Reine Funktionen; das `match` über die Gründe ist vollständig, damit ein neuer
//! beim Bauen auffällt.

use city_content::Registry;
use city_core::SimTime;
use city_sim::SimWorld;
use city_sim::player::{Halt, HaltReason, MessageKind};

use crate::act_text::length;
use crate::lapse::{Panel, What};

/// `5` zu Fuß.
pub const NO_MAX: &str = "Max nur im Beobachter";
/// `4`, ohne zu schlafen.
pub const ONLY_ASLEEP: &str = "120× nur beim Schlafen";
/// Zeile der Tastenliste statt der des Beobachters.
pub const KEY_ROW: (&str, &str) = ("R, 1–4", "warten, schlafen, Tempo");

/// Inhalt des Kastens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub title: &'static str,
    pub goal: String,
    pub keys: &'static str,
}

fn clock_only(at: SimTime) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

pub fn page(panel: &Panel, sim: &SimWorld) -> Page {
    let (title, name, keys) = match panel.what {
        What::Wait => ("Warten", "Bis", "↑↓ Zeit · Eingabe wartet · R schließt"),
        What::Sleep { .. } => ("Schlafen", "Wecker", "↑↓ Zeit · E schläft · R schließt"),
        What::SleepOn { .. } => (
            "Weiterschlafen",
            "Wecker",
            "↑↓ Zeit · E schläft weiter · R schließt",
        ),
    };
    let mut goal = match panel.until {
        Some(at) => {
            let left = at.ticks().saturating_sub(sim.now().ticks());
            format!("{name} {} · {}", clock_only(at), length(left))
        }
        None => "Bis etwas geschieht".to_owned(),
    };
    if let Some(longest) = panel.limit(sim) {
        goal += &format!(" · höchstens {}", length(longest));
    }
    Page { title, goal, keys }
}

/// Zeile, solange er läuft.
pub fn running(until: Option<SimTime>, sleeps: bool, steered: bool) -> String {
    let what = match (steered, sleeps) {
        // Was er tut, steht unter der Uhr.
        (true, _) => "Zeitraffer",
        (false, true) => "Du schläfst",
        (false, false) => "Du wartest",
    };
    let until = until.map_or(String::new(), |at| format!(" bis {}", clock_only(at)));
    // `1` ginge im Schlaf nur auf 1×, er schliefe weiter.
    let key = match (steered, sleeps) {
        (false, true) => "F steht auf",
        _ => "1 beendet",
    };
    format!("{what}{until}\n{key}")
}

/// Warum er von selbst endete. `None`, wo es schon anderswo steht: das Ende einer Tätigkeit
/// und die Räumung in der Mitte. Was in der Post steht, sagt die Einblendung darunter.
pub fn ended(halt: &Halt, slept: bool, sim: &SimWorld, registry: &Registry) -> Option<String> {
    let text = match &halt.reason {
        HaltReason::Message { id } => {
            let message = sim.player_messages().find(|m| m.id == *id);
            if message.is_some_and(|m| matches!(m.kind, MessageKind::Eviction { .. })) {
                return None;
            }
            // Von selbst bräche die Zeile vor „Post“ um.
            "Angehalten:\ndringende Post".to_owned()
        }
        HaltReason::Defect { .. } => "Angehalten:\netwas ist kaputt".to_owned(),
        HaltReason::Time if slept => format!("{} – dein Wecker", clock_only(halt.at)),
        HaltReason::Time => format!("{} – fertig gewartet", clock_only(halt.at)),
        HaltReason::Shift { start } => {
            format!("Deine Schicht beginnt um {}", clock_only(*start))
        }
        HaltReason::InteractionEnded => return None,
        HaltReason::Need { need } => critical(need, registry),
        HaltReason::Customer => "Kundschaft an der Kasse".to_owned(),
    };
    Some(text)
}

fn critical(need: &str, registry: &Registry) -> String {
    let text = match need {
        "hunger" => "Du hast großen Hunger",
        "thirst" => "Du hast großen Durst",
        "energy" => "Du bist sehr müde",
        "hygiene" => "Du musst dich dringend waschen",
        "bladder" => "Du musst dringend auf die Toilette",
        "comfort" => "Dir ist sehr unbequem",
        "social" => "Dir fehlt Gesellschaft",
        "fun" => "Dir ist sehr langweilig",
        _ => {
            let name = registry.needs.get(need).map_or(need, |n| &n.name);
            return format!("Angehalten: {name}");
        }
    };
    text.to_owned()
}

#[cfg(test)]
mod tests;
