//! Texte des Tagesrückblicks (Notiz 0062): Kontostand, Geld nach Art, was geschah und was
//! kommt. Reine Funktionen; eine neue Geldart fällt am `match` hier beim Bauen auf.

use city_content::Registry;
use city_core::{Money, SimTime};
use city_scene::clock_text;
use city_sim::player::{ClosedPeriod, JobView, Message, PlayerRent, RecapKind, RecapSums};

use crate::post_text::{self, Line, Tone};

/// Breite der Seite in Zeichen.
pub const RECAP_CHARS: usize = 45;
/// So viele Zeilen haben die Abschnitte höchstens, ohne Überschrift.
pub const MONEY_LINES: usize = 9;
pub const EVENT_LINES: usize = 6;
pub const OUTLOOK_LINES: usize = 5;
/// Platz der Zeit vor einem Ereignis: „gestern 08:00“.
const WHEN_CHARS: usize = 13;
const _: () = assert!(WHEN_CHARS + 1 + post_text::TITLE_CHARS <= RECAP_CHARS);

/// Fußzeile, sobald Tasten gelten.
pub const CLOSE: &str = "Weiter mit jeder Taste";
pub const EVENTS: &str = "Was war";
pub const OUTLOOK: &str = "Was kommt";
const NO_EVENTS: &str = "Nichts Besonderes";

/// Was der Rückblick zeigt. `messages` ist das ganze Postfach, `rent`, `job` und `now` sind
/// der Stand beim Lesen.
#[derive(Clone, Debug)]
pub struct Data<'a> {
    pub closed: &'a ClosedPeriod,
    pub messages: Vec<&'a Message>,
    pub rent: Option<PlayerRent>,
    pub job: Option<JobView>,
    pub now: SimTime,
}

/// Die Seite, Abschnitt für Abschnitt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Von wann bis wann.
    pub span: String,
    pub balance: String,
    /// Wie sich der Kontostand geändert hat.
    pub change: String,
    pub money: Vec<Line>,
    pub events: Vec<Line>,
    /// Überschrift des Ausblicks. Beim Nachlesen nennt sie die Zeit, zu der er gilt.
    pub outlook_title: String,
    /// Jeder Ausblick ist eine Zeile.
    pub outlook: Vec<Line>,
}

fn line(text: String, tone: Tone) -> Line {
    Line { text, tone }
}

fn label(kind: RecapKind) -> &'static str {
    match kind {
        RecapKind::Wage => "Lohn",
        RecapKind::Pension => "Rente",
        RecapKind::SocialBenefit => "Sozialleistung",
        RecapKind::HousingBenefit => "Wohnkostenanteil",
        RecapKind::BottleDeposit => "Flaschenpfand",
        RecapKind::RentDeposit => "Kaution",
        RecapKind::Rent => "Miete",
        RecapKind::RentArrears => "Mietrückstand",
        RecapKind::Purchase => "Einkäufe",
        RecapKind::Repair => "Reparaturen",
        RecapKind::MovingAway => "Beim Auszug mitgenommen",
        RecapKind::Other => "Sonstiges",
        RecapKind::Gig => "Gelegenheitsjobs",
        RecapKind::StorageFee => "Lagergebühr",
        RecapKind::HousePurchase => "Hauskauf",
        RecapKind::HouseRate => "Hausrate",
        RecapKind::PropertyTax => "Grundsteuer",
        RecapKind::Utilities => "Nebenkosten der Mieter",
    }
}

/// „+12,00 €“ oder „−12,00 €“ mit echtem Minuszeichen.
fn signed(amount: Money) -> String {
    match amount.is_negative() {
        true => format!("−{}", Money::ZERO - amount),
        false => format!("+{amount}"),
    }
}

/// Einnahmen, dann Ausgaben. Sind es mehr Arten als Zeilen, stehen die kleinsten in einer.
fn money_lines(income: &RecapSums, expenses: &RecapSums) -> Vec<Line> {
    let expenses = expenses.iter().map(|(k, v)| (*k, Money::ZERO - *v));
    let mut rows: Vec<(&str, Money)> = income
        .iter()
        .map(|(k, v)| (*k, *v))
        .chain(expenses)
        .map(|(kind, amount)| (label(kind), amount))
        .collect();
    if rows.len() > MONEY_LINES {
        let mut by_size: Vec<usize> = (0..rows.len()).collect();
        by_size.sort_by_key(|&i| std::cmp::Reverse(rows[i].1.cents().unsigned_abs()));
        let small = &by_size[MONEY_LINES - 1..];
        let rest: Money = small.iter().map(|&i| rows[i].1).sum();
        let mut at = 0..;
        rows.retain(|_| !small.contains(&at.next().expect("endlos")));
        rows.push(("Alles Weitere", rest));
    }
    if rows.is_empty() {
        return vec![line(
            "Kein Geld bekommen, keins ausgegeben".into(),
            Tone::Plain,
        )];
    }
    let row = |(label, amount): (&str, Money)| {
        let amount = signed(amount);
        let pad = RECAP_CHARS.saturating_sub(label.chars().count());
        line(format!("{label}{amount:>pad$}"), Tone::Plain)
    };
    rows.into_iter().map(row).collect()
}

/// Nachrichten des Zeitraums, die älteste zuerst. Passen nicht alle hinein, bleiben die
/// dringenden stehen, und die letzte Zeile zählt den Rest, auch was das Postfach schon
/// verdrängt hat.
fn event_lines(data: &Data, registry: &Registry) -> Vec<Line> {
    let ids = data.closed.period.first_message..data.closed.end_message;
    let total = usize::try_from(ids.end.saturating_sub(ids.start)).unwrap_or(usize::MAX);
    let mut all: Vec<&Message> = data.messages.clone();
    all.retain(|m| ids.contains(&m.id));
    if all.len() > EVENT_LINES || all.len() < total {
        all.sort_by_key(|m| (std::cmp::Reverse(post_text::tone(&m.kind)), m.id));
        all.truncate(EVENT_LINES - 1);
        all.sort_by_key(|m| m.id);
    }
    let mut lines: Vec<Line> = all
        .iter()
        .map(|m| {
            let when = post_text::when(m.at, data.now);
            let title = post_text::title(&m.kind, registry);
            let text = format!("{when:<WHEN_CHARS$} {title}");
            line(text, post_text::tone(&m.kind).max(Tone::Plain))
        })
        .collect();
    match total - all.len() {
        0 => {}
        1 => lines.push(line("und eine weitere Nachricht".into(), Tone::Plain)),
        n => lines.push(line(format!("und {n} weitere Nachrichten"), Tone::Plain)),
    }
    if lines.is_empty() {
        lines.push(line(NO_EVENTS.into(), Tone::Plain));
    }
    lines
}

fn outlook_lines(data: &Data) -> Vec<Line> {
    let shift = data
        .job
        .map(|job| line(shift_line(&job, data.now), Tone::Plain));
    let rent = post_text::rent_lines(data.rent.as_ref(), data.now);
    shift.into_iter().chain(rent).collect()
}

/// Die nächste Schicht oder die laufende.
fn shift_line(job: &JobView, now: SimTime) -> String {
    let end = format!("{:02}:{:02}", job.end.hour(), job.end.minute());
    if job.start <= now {
        return format!("Deine Schicht läuft bis {end}");
    }
    let (at, away) = (clock_text(job.start), post_text::due_in(job.start, now));
    format!("Nächste Schicht {at}, {away}")
}

/// Die ganze Seite.
pub fn page(data: &Data, registry: &Registry) -> Page {
    let ClosedPeriod {
        period,
        until,
        closing,
        ..
    } = data.closed;
    let day = |at: SimTime| format!("Tag {}, {}", at.day() + 1, clock_text(at));
    let change = period.change();
    Page {
        span: format!("{} bis {}", day(period.since), day(*until)),
        balance: format!(
            "Kontostand um {:02}:{:02}: {closing}",
            until.hour(),
            until.minute()
        ),
        change: match change == Money::ZERO {
            true => "so viel wie beim letzten Mal".into(),
            false => format!("{} in dieser Zeit", signed(change)),
        },
        money: money_lines(&period.income, &period.expenses),
        events: event_lines(data, registry),
        outlook_title: outlook_title(*until, data.now),
        outlook: outlook_lines(data),
    }
}

/// Der Kontostand gilt beim Aufwachen, der Ausblick beim Lesen. Liegt dazwischen eine
/// Minute oder mehr, steht das dabei: Die Miete kann inzwischen abgebucht sein.
fn outlook_title(until: SimTime, now: SimTime) -> String {
    let minute = |at: SimTime| at.ticks() / SimTime::TICKS_PER_MINUTE;
    match minute(now) == minute(until) {
        true => OUTLOOK.into(),
        false => format!("{OUTLOOK}, Stand {}", clock_text(now)),
    }
}

/// Neben der Überschrift des Postfachs; leer, solange es keinen Rückblick gab.
pub fn post_keys(any: bool, auto: bool) -> &'static str {
    match (any, auto) {
        (false, _) => "",
        (true, true) => "B Rückblick · U von selbst: an",
        (true, false) => "B Rückblick · U von selbst: aus",
    }
}

#[cfg(test)]
mod tests;
