//! Texte zum eigenen Haus (M5): die Zeile am Aushang des Maklers, Meldung und Post (Notiz 0093),
//! Mängel darin und wer sie behebt (Notiz 0097).

use super::{Tone, due_in, object_name, since};
use crate::gig_text::{address, unit_name};
use city_content::Registry;
use city_core::{Money, ObjectId, RepairBy, SimTime};
use city_scene::clock_text;
use city_sim::player::{HouseDefect, MessageKind, RepairError, RepairState};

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
        MessageKind::HouseDefect { type_id, .. } => {
            format!("Haus: {} kaputt", object_name(registry, type_id))
        }
        MessageKind::HouseRepaired { type_id, .. } => {
            format!("Haus: {} repariert", object_name(registry, type_id))
        }
        MessageKind::RepairBill { amount, .. } => format!("Rechnung: {amount}"),
        MessageKind::BillOverdue { .. } => "Rechnung überfällig".into(),
        _ => return None,
    })
}

/// Einzelheiten dazu, höchstens drei Zeilen.
pub fn detail(kind: &MessageKind, now: SimTime, registry: &Registry) -> Option<String> {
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
             Stark abgenutzt. Kauf im Maklerbüro, Mo–Fr.",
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
        MessageKind::HouseDefect { place, .. } => format!(
            "{}.\nSolange es kaputt ist, steht es oben.\nDort entscheidest du, wer es repariert.",
            address(registry, *place)
        ),
        MessageKind::HouseRepaired { place, .. } => {
            format!("{}.\nEs funktioniert wieder.", address(registry, *place))
        }
        MessageKind::RepairBill { .. } | MessageKind::BillOverdue { .. } => {
            format!("{}\nSie ist bezahlt.", repaired(kind, registry)?)
        }
        _ => return None,
    })
}

/// Was repariert ist und wo, aus dem Brief zu einer Rechnung: „Heizkörper, Wohnung C1.“
fn repaired(kind: &MessageKind, registry: &Registry) -> Option<String> {
    let (MessageKind::RepairBill { type_id, place, .. }
    | MessageKind::BillOverdue { type_id, place, .. }) = kind
    else {
        return None;
    };
    let (name, unit) = (object_name(registry, type_id), unit_name(registry, *place));
    Some(format!("Repariert: {name}, {unit}."))
}

/// Einzelheiten zu einer Rechnung, auf der noch `open` offen ist.
pub fn open_bill(
    kind: &MessageKind,
    open: Money,
    now: SimTime,
    registry: &Registry,
) -> Option<String> {
    let first = repaired(kind, registry)?;
    Some(match kind {
        MessageKind::RepairBill { due, .. } if *due > now => {
            let (at, away) = (clock_text(*due), due_in(*due, now));
            let percent = registry.balance.estate.bill_late_fee_percent;
            format!(
                "{first}\nOffen {open}, Frist {at}, {away}.\n\
                 Danach Abbuchung, auf den Rest {percent} % Gebühr."
            )
        }
        MessageKind::BillOverdue { fee, .. } if fee.is_positive() => {
            format!("{first}\nOffen {open}, mit {fee} Mahngebühr.\nSolange kommt kein Handwerker.")
        }
        _ => format!("{first}\nOffen {open}, die Frist ist um.\nSolange kommt kein Handwerker."),
    })
}

/// Meldung, wenn er in seinem Haus etwas Kaputtes sieht.
pub const FOUND: &str = "Hier ist etwas kaputt\nWer es repariert, entscheidest du im Postfach";

/// Meldung nach dem Zahlen einer Rechnung.
pub fn bill_paid(paid: Money, open: Money) -> String {
    if !paid.is_positive() {
        "Geht nicht: nichts zu zahlen oder kein Geld".into()
    } else if open.is_positive() {
        format!("{paid} gezahlt\nOffen sind noch {open}")
    } else {
        format!("{paid} gezahlt\nDie Rechnung ist bezahlt")
    }
}

/// Was er bei einem Mangel in seinem Haus noch wählen kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub object: ObjectId,
    pub craftsman: bool,
    pub myself: bool,
}

/// `None`, wenn nichts mehr zu entscheiden ist.
pub fn choice(defect: &HouseDefect) -> Option<Choice> {
    let (craftsman, myself) = match defect.state {
        RepairState::Open { price } => (price.is_some(), true),
        RepairState::Myself { price } => (price.is_some(), false),
        RepairState::Ordered { fixed, .. } => (false, !fixed),
    };
    (craftsman || myself).then_some(Choice {
        object: defect.object,
        craftsman,
        myself,
    })
}

/// Die Tasten dazu, in der letzten Zeile des Postfachs.
pub fn keys(choice: Choice) -> &'static str {
    match (choice.craftsman, choice.myself) {
        (true, true) => "Eingabe: Handwerker · J: selbst · P schließt",
        (true, false) => "Eingabe: Handwerker · P schließt",
        (false, _) => "J: selbst machen · P schließt",
    }
}

/// Zeile eines Mangels: „Heizkörper, Wohnung C1 · offen“.
pub fn defect_line(defect: &HouseDefect, registry: &Registry) -> (String, Tone) {
    let (state, tone) = match defect.state {
        RepairState::Open { .. } => ("offen", Tone::Notice),
        RepairState::Myself { .. } => ("machst du", Tone::Notice),
        RepairState::Ordered { .. } => ("beauftragt", Tone::Plain),
    };
    let (name, unit) = (
        object_name(registry, &defect.type_id),
        unit_name(registry, defect.place),
    );
    (format!("{name}, {unit} · {state}"), tone)
}

/// Einzelheiten dazu, höchstens drei Zeilen.
pub fn defect_detail(defect: &HouseDefect, now: SimTime, registry: &Registry) -> String {
    let at = address(registry, defect.place);
    let rest = match defect.state {
        RepairState::Open { price } => {
            let from = since(defect.since, now);
            let price = price.map_or("Einen Handwerker gibt es nicht.".into(), |price| {
                format!("Der Handwerker kostet {price}.")
            });
            format!("Kaputt seit {from}.\n{price}")
        }
        RepairState::Myself { .. } => {
            "Werkzeug und Ersatzteile gibt es im Kiosk.\nDie Wohnung ist für dich offen.".into()
        }
        RepairState::Ordered { start, .. } if start > now => {
            format!("Der Handwerker kommt etwa {}.", clock_text(start))
        }
        RepairState::Ordered { .. } => "Der Handwerker kommt bald.".into(),
    };
    format!("{at}.\n{rest}")
}

/// Meldung, wenn er entschieden hat.
pub fn decided(by: RepairBy) -> &'static str {
    match by {
        RepairBy::Craftsman => {
            "Der Handwerker ist beauftragt\nDie Rechnung kommt nach der Reparatur"
        }
        RepairBy::Myself => "Du reparierst es selbst\nWerkzeug und Ersatzteile gibt es im Kiosk",
    }
}

/// Warum die Entscheidung nicht zählt.
pub fn undecided(error: RepairError) -> String {
    match error {
        RepairError::NoDefect => "dort ist nichts mehr kaputt".into(),
        RepairError::AlreadyOrdered => "der Handwerker ist schon unterwegs".into(),
        RepairError::TooExpensive { needed } => format!("du brauchst {needed} auf dem Konto"),
        RepairError::TooManyUnpaid => "die letzte Reparatur ist noch nicht bezahlt".into(),
        RepairError::Overdue => "erst die überfällige Rechnung zahlen".into(),
        RepairError::NoCraftsman => "das macht kein Handwerker".into(),
    }
}
