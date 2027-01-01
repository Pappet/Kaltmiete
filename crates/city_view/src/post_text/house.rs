//! Texte zum Hauskauf (M5, Notiz 0093): die Zeile am Aushang des Maklers, Meldung und Post.

use super::due_in;
use city_content::Registry;
use city_core::{Money, SimTime};
use city_scene::clock_text;
use city_sim::player::MessageKind;

/// Die Zeile am Aushang. Sie wählt nur `Q`: Der Kauf kostet auf einen Schlag mehr als alles andere.
pub const BUY: &str = "estate.buy_house";
/// Solange der Makler nichts für ihn hat.
pub const NOT_FOR_SALE: &str = "noch kein Angebot für dich";

/// Name des Gebäudes `<viertel>/<gebäude>`.
pub fn building_name<'a>(registry: &'a Registry, key: &str) -> &'a str {
    key.split_once('/')
        .and_then(|(district, id)| {
            let mut buildings = registry.district(district)?.buildings.iter();
            buildings.find(|b| b.id == id)
        })
        .map_or("Das Haus", |b| b.name.as_str())
}

/// Zeile am Aushang: „Haus C kaufen“.
pub fn offer(registry: &Registry, building: &str) -> String {
    format!("{} kaufen", building_name(registry, building))
}

pub fn bought(registry: &Registry, building: &str) -> String {
    let name = building_name(registry, building);
    format!("{name} gehört jetzt dir\nDie Mieten kommen montags um 08:00")
}

/// Titel der Post zum Haus; `None` für alle andere.
pub fn title(kind: &MessageKind, registry: &Registry) -> Option<String> {
    let name = |building: &str| building_name(registry, building).to_owned();
    Some(match kind {
        MessageKind::HouseOffer { building, .. } => format!("Zu verkaufen: {}", name(building)),
        MessageKind::HouseBought { building, .. } => format!("{} gehört dir", name(building)),
        MessageKind::HouseRateOpen { .. } => "Rate oder Steuer offen".into(),
        MessageKind::HouseTaxOpen { .. } => "Grundsteuer offen".into(),
        MessageKind::HouseLost { building } => format!("{} ist verloren", name(building)),
        MessageKind::HousePaidOff { building } => format!("{} ist abbezahlt", name(building)),
        _ => return None,
    })
}

/// Einzelheiten dazu, höchstens drei Zeilen.
pub fn detail(kind: &MessageKind, now: SimTime) -> Option<String> {
    let week = |amount: &Money| format!("{amount} je Woche");
    Some(match kind {
        MessageKind::HouseOffer {
            price,
            due_now,
            weekly_rate,
            weekly_rent,
            ..
        } => format!(
            "{price}, sofort {due_now},\ndann {}. Miete {weekly_rent}.\n\
             Kaufen kannst du im Maklerbüro (Mo–Fr).",
            week(weekly_rate)
        ),
        MessageKind::HouseBought {
            debt,
            weekly_rate,
            weekly_tax,
            ..
        } => format!(
            "Noch {debt} in Raten zu {weekly_rate},\n\
             dazu {weekly_tax} Grundsteuer, montags.\nReparaturen zahlst jetzt du."
        ),
        MessageKind::HouseRateOpen { open, back_at, .. } => {
            let (at, away) = (clock_text(*back_at), due_in(*back_at, now));
            format!("Offen sind {open}.\nBleibt etwas offen, ist das Haus weg:\n{at}, {away}.")
        }
        MessageKind::HouseTaxOpen { open, .. } => format!(
            "Offen sind {open}. Abgebucht wird,\nsobald Geld da ist. Das Haus bleibt deins."
        ),
        MessageKind::HouseLost { .. } => {
            "Es war zu lange etwas offen. Es gehört\nwieder dem Verkäufer, du schuldest nichts."
                .into()
        }
        MessageKind::HousePaidOff { .. } => {
            "Ab jetzt zahlst du nur noch die Grundsteuer.\nVerlieren kannst du es nicht mehr."
                .into()
        }
        _ => return None,
    })
}
