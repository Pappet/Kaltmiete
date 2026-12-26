//! Welche Figur ein Bewohner bekommt (Issue #210, Notiz 0034).
//!
//! Reine Darstellung wie die Rollenfarbe, deshalb im Code und nicht im
//! Content. Die Wahl hängt nur an `AgentId` und Geschlecht: nicht an der Rolle,
//! sonst wechselte mit dem Job das Aussehen, und nicht daran, welche Modelle
//! auf dem Rechner liegen. Gespeichert wird sie nicht, nach dem Laden kommt
//! dasselbe heraus.

use city_content::Gender;
use city_core::AgentId;
use city_nav::motion::splitmix64;

/// Figuren der Männer, zugleich die Dateinamen der Modelle ohne Endung. Nur
/// anhängen; auch das ändert einmalig die Zuordnung.
pub const FIGURES_MALE: [&str; 6] = [
    "man_casual",
    "man_casual_2",
    "man_suit",
    "man_worker",
    "man_farmer",
    "man_punk",
];

/// Wie [`FIGURES_MALE`], für die Frauen.
pub const FIGURES_FEMALE: [&str; 5] = [
    "woman_casual",
    "woman_formal",
    "woman_suit",
    "woman_worker",
    "woman_punk",
];

/// Trennt die Wahl von den Standpunkten, die denselben Mischer nutzen. Eine
/// beliebige Zahl, aber fest: Eine andere gäbe allen Bewohnern neue Figuren.
const SALT: u64 = 0x6967_7572_0000_0000;

/// Figur des Bewohners. Kein Zufallsstrom der Simulation: Der Mischer hat keinen
/// Zustand.
pub fn figure(agent: AgentId, gender: Gender) -> &'static str {
    let figures: &[&str] = match gender {
        Gender::Female => &FIGURES_FEMALE,
        Gender::Male => &FIGURES_MALE,
    };
    let hash = splitmix64(u64::from(agent.raw()) ^ SALT);
    figures[(hash % figures.len() as u64) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Über viele IDs kommt jede Figur etwa gleich oft vor.
    #[test]
    fn figures_are_evenly_used() {
        for (gender, count) in [(Gender::Male, 6), (Gender::Female, 5)] {
            let mut used: BTreeMap<&str, u32> = BTreeMap::new();
            for id in 0..count * 1_000 {
                *used.entry(figure(AgentId(id), gender)).or_default() += 1;
            }
            assert_eq!(used.len(), count as usize);
            assert!(used.values().all(|n| (900..=1_100).contains(n)), "{used:?}");
        }
    }
}
