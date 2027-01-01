//! Texte zur Neuvermietung (M5, Notiz 0098): Meldung und Post. Der
//! Kasten zum Auswählen steht in `letting_text`.

use city_content::Registry;
use city_core::SimTime;
use city_scene::clock_text;
use city_sim::player::{LettingError, MessageKind};

/// Wo es weitergeht, in der Post.
const KEY: &str = "Mit M vergleichst du sie.";

/// Name der Wohnung `<viertel>/<wohnung>`, ohne einen Zusatz wie „(leer)“.
pub fn flat_name<'a>(registry: &'a Registry, key: &str) -> &'a str {
    key.split_once('/')
        .and_then(|(district, id)| {
            let buildings = registry.district(district)?.buildings.iter();
            let mut units = buildings.flat_map(|b| &b.units);
            units.find(|u| u.id == id)
        })
        .map_or("Wohnung", |u| u.name.split(" (").next().unwrap_or(&u.name))
}

pub fn advertised(registry: &Registry, unit: &str, on: bool) -> String {
    let name = flat_name(registry, unit);
    if on {
        format!("{name} ist inseriert")
    } else {
        format!("{name} ist nicht mehr inseriert")
    }
}

pub fn answered(moves_in_at: Option<SimTime>) -> String {
    moves_in_at.map_or_else(
        || "Absage verschickt".into(),
        |at| format!("Zusage verschickt\nEinzug: {}", clock_text(at)),
    )
}

pub fn rejected(error: &LettingError) -> String {
    match error {
        LettingError::NotYours => "nicht deine Wohnung".into(),
        LettingError::Let => "die Wohnung ist vermietet".into(),
        LettingError::Promised => "die Wohnung ist schon zugesagt".into(),
        LettingError::NoApplicant => "den Bewerber gibt es nicht mehr".into(),
        LettingError::CannotPay { needed } => format!("er hat keine {needed} für den Einzug"),
    }
}

/// Titel der Post zur Neuvermietung; `None` für alle andere.
pub fn title(kind: &MessageKind, registry: &Registry) -> Option<String> {
    Some(match kind {
        MessageKind::Applications { unit, .. } => {
            format!("Bewerber: {}", flat_name(registry, unit))
        }
        MessageKind::TenantMovedIn { unit, .. } => {
            format!("Vermietet: {}", flat_name(registry, unit))
        }
        MessageKind::TenantCancelled { .. } => "Der Einzug ist geplatzt".into(),
        _ => return None,
    })
}

/// Einzelheiten dazu, höchstens drei Zeilen.
pub fn detail(kind: &MessageKind) -> Option<String> {
    Some(match kind {
        MessageKind::Applications { count: 1, .. } => {
            format!("Ein Haushalt hat sich gemeldet.\n{KEY}")
        }
        MessageKind::Applications { count, .. } => {
            format!("{count} Haushalte haben sich gemeldet.\n{KEY}")
        }
        MessageKind::TenantMovedIn {
            tenant,
            deposit,
            rent,
            ..
        } => format!("Eingezogen: {tenant}.\nKaution {deposit}, erste Woche {rent}."),
        MessageKind::TenantCancelled { tenant, .. } => {
            format!("Abgesagt: {tenant}.\nDie Wohnung ist weiter inseriert.")
        }
        _ => return None,
    })
}
