//! Texte im Kasten der Vermietung (M5, Notiz 0098), als reine Funktionen. Stand und Tasten
//! stehen in `letting`, die Meldungen und die Post dazu in `post_text::letting`.
//!
//! Jeder Bewerber hat zwei Zeilen in festen Spalten, damit sich die Werte untereinander
//! vergleichen lassen; zur Wahl stehen darunter der ganze Haushalt und die genauen Beträge:
//!
//! ```text
//! > Schneider    34 Pendler    gesellig   1 P.
//!   Woche 412+52 €   hat  900 von 456 € bis Do
//! ```

use city_content::Registry;
use city_core::{Money, SimTime};
use city_scene::clock_text;
use city_scene::weekday_short;
use city_sim::ai::Personality;
use city_sim::player::{ApplicantView, FlatView};

use crate::letting::Ask;
use crate::post_text::letting::flat_name;
use crate::post_text::{Line, POST_CHARS, Tone, due_in, window};

/// Wohnungen und Bewerber, die zugleich zu sehen sind.
pub const FLATS: usize = 3;
pub const APPLICANTS: usize = 4;
pub const FLAT_LINES: usize = 1 + FLATS;
pub const APPLICANT_LINES: usize = 1 + 2 * APPLICANTS;
/// Ein Haushalt mit drei Personen, Einkommen, Erspartes und Frist.
pub const DETAIL_LINES: usize = 6;
/// Ab diesem Ausschlag (−1 bis 1) prägt eine Eigenschaft die Person.
const MARKED: f32 = 0.2;

/// Eine Zeile, die sich wählen lässt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Wohnung `<viertel>/<wohnung>`.
    Flat(String),
    Applicant(u32),
}

/// Alles, was der Kasten zeigt.
#[derive(Clone, Debug)]
pub struct Book {
    pub now: SimTime,
    /// Alle Wohnungen im Haus, auch die vermieteten.
    pub flats: Vec<FlatView>,
    pub applicants: Vec<ApplicantView>,
    pub pick: Option<Pick>,
    pub ask: Option<Ask>,
}

impl Book {
    /// Wohnungen, die leer sind oder es bald werden.
    fn vacant(&self) -> impl Iterator<Item = &FlatView> {
        let vacant = |f: &&FlatView| f.contract.is_none() || f.moves_out_at.is_some();
        self.flats.iter().filter(vacant)
    }

    fn of<'a>(&'a self, unit: &'a str) -> impl Iterator<Item = &'a ApplicantView> {
        self.applicants.iter().filter(move |a| a.unit == unit)
    }

    /// Alles Wählbare: jede Wohnung, dahinter ihre Bewerber.
    pub fn entries(&self) -> Vec<Pick> {
        let of_flat = |flat: &FlatView| {
            let people = self.of(&flat.unit).map(|a| Pick::Applicant(a.number));
            let people: Vec<_> = people.collect();
            std::iter::once(Pick::Flat(flat.unit.clone())).chain(people)
        };
        self.vacant().flat_map(of_flat).collect()
    }

    fn applicant(&self) -> Option<&ApplicantView> {
        let picked = |a: &&ApplicantView| self.pick == Some(Pick::Applicant(a.number));
        self.applicants.iter().find(picked)
    }

    /// Die gewählte Wohnung oder die, um die sich der Gewählte bewirbt.
    fn flat(&self) -> Option<&FlatView> {
        let unit = match self.pick.as_ref()? {
            Pick::Flat(unit) => unit,
            Pick::Applicant(_) => &self.applicant()?.unit,
        };
        self.flats.iter().find(|f| f.unit == *unit)
    }

    /// Der gewählte Bewerber, solange er auf Antwort wartet.
    pub fn answerable(&self) -> Option<&ApplicantView> {
        self.applicant().filter(|a| a.moves_in_at.is_none())
    }

    /// Die gewählte Wohnung, wenn Eingabe ihr Inserat ändert, und ob sie danach inseriert ist.
    pub fn listable(&self) -> Option<(&FlatView, bool)> {
        let Some(Pick::Flat(_)) = self.pick else {
            return None;
        };
        let flat = self.flat().filter(|f| f.contract.is_none())?;
        let listing = flat.listing.as_ref();
        let free = listing.is_none_or(|l| l.promised.is_none());
        free.then_some((flat, listing.is_none()))
    }

    /// Gibt es noch, wonach `ask` fragt?
    pub fn still(&self, ask: &Ask) -> bool {
        match ask {
            Ask::Promise(number) | Ask::Refuse(number) => {
                let mut all = self.applicants.iter();
                all.any(|a| a.number == *number && a.moves_in_at.is_none())
            }
            Ask::Withdraw(unit) => {
                let mut all = self.flats.iter().filter(|f| f.unit == *unit);
                all.any(|f| f.listing.as_ref().is_some_and(|l| l.promised.is_none()))
            }
        }
    }
}

/// Der Kasten, Abschnitt für Abschnitt. Ein leerer Abschnitt fehlt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub flats: Vec<Line>,
    pub applicants: Vec<Line>,
    pub detail: Vec<Line>,
    pub keys: &'static str,
}

fn line(text: impl Into<String>, tone: Tone) -> Line {
    Line {
        text: text.into(),
        tone,
    }
}

/// Höchstens `max` Zeichen, gekürzt mit „…“.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max - 1).collect();
    kept + "…"
}

/// Volle Euro, abgerundet: Erspartes sieht nie nach mehr aus, als es ist.
fn euros(money: Money) -> i64 {
    money.cents().div_euclid(Money::CENTS_PER_EURO)
}

/// Aufgerundet, für das, was er zahlen muss.
fn euros_up(money: Money) -> i64 {
    -euros(-money)
}

/// Die Eigenschaft, die am stärksten ausschlägt, in einem Wort von höchstens zehn Zeichen.
pub fn nature(p: &Personality) -> &'static str {
    let traits = [
        (p.sociability, "gesellig", "still"),
        (p.conscientiousness, "ordentlich", "nachlässig"),
        (p.activity, "rege", "gemütlich"),
        (p.thrift, "sparsam", "spendabel"),
        (p.curiosity, "neugierig", "häuslich"),
    ];
    let strongest = traits
        .iter()
        .rev()
        .max_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
    match strongest {
        Some(&(value, high, _)) if value >= MARKED => high,
        Some(&(value, _, low)) if value <= -MARKED => low,
        _ => "ausgewogen",
    }
}

fn role_name<'a>(registry: &'a Registry, role: &str) -> &'a str {
    registry.roles.get(role).map_or("", |r| r.name.as_str())
}

/// Familienname, wie der Haushalt heißt.
fn family(applicant: &ApplicantView) -> &str {
    let first = applicant.members.first();
    first.map_or("", |m| m.identity.last_name.as_str())
}

fn cursor(picked: bool) -> char {
    if picked { '>' } else { ' ' }
}

/// „ · 1–3 von 5“, wenn nicht alles zu sehen ist.
fn counter(shown: &std::ops::Range<usize>, len: usize) -> String {
    match shown.len() < len {
        true => format!(" · {}–{} von {len}", shown.start + 1, shown.end),
        false => String::new(),
    }
}

fn flat_state(flat: &FlatView) -> (String, Tone) {
    if let Some(at) = flat.moves_out_at {
        return (format!("frei ab {}", clock_text(at)), Tone::Plain);
    }
    let Some(listing) = &flat.listing else {
        return ("leer, nicht inseriert".into(), Tone::Notice);
    };
    match (&listing.promised, listing.waiting) {
        (Some((_, _, at)), _) => (format!("zugesagt, Einzug {}", clock_text(*at)), Tone::Plain),
        (None, 0) => ("inseriert, noch kein Bewerber".into(), Tone::Plain),
        (None, 1) => ("inseriert, 1 Bewerber".into(), Tone::Bright),
        (None, n) => (format!("inseriert, {n} Bewerber"), Tone::Bright),
    }
}

fn flat_lines(book: &Book, registry: &Registry) -> Vec<Line> {
    let all: Vec<_> = book.vacant().collect();
    let let_out = book.flats.iter().filter(|f| f.contract.is_some()).count();
    let total = book.flats.len();
    let current = book.flat().map(|f| f.unit.as_str());
    let at = all.iter().position(|f| current == Some(&f.unit));
    let shown = window(all.len(), at.unwrap_or(0), FLATS);
    let count = counter(&shown, all.len());
    let heading = format!("Wohnungen · {let_out} von {total} vermietet{count}");
    let mut lines = vec![line(heading, Tone::Plain)];
    lines.extend(all[shown].iter().map(|flat| {
        let picked = book.pick == Some(Pick::Flat(flat.unit.clone()));
        let (state, tone) = flat_state(flat);
        let name = flat_name(registry, &flat.unit);
        let text = format!("{} {name} · {state}", cursor(picked));
        line(clip(&text, POST_CHARS), tone)
    }));
    lines
}

/// Die zwei Zeilen eines Bewerbers. Wer nicht zahlen kann, hat ein „!“, nicht nur eine Farbe.
fn card(applicant: &ApplicantView, picked: bool, registry: &Registry) -> [Line; 2] {
    let first = applicant.members.first();
    let (age, role, nature) = first.map_or((0, "", ""), |m| {
        let role = role_name(registry, &m.role);
        (m.identity.age, role, nature(&m.personality))
    });
    let who = format!(
        "{} {:<12} {age:>2} {:<10} {nature:<10} {} P.",
        cursor(picked),
        clip(family(applicant), 12),
        clip(role, 10),
        applicant.members.len(),
    );
    let (income, benefit) = (applicant.weekly_income, applicant.weekly_benefit);
    let week = match benefit.is_positive() {
        true => format!("{}+{} €", euros(income), euros(benefit)),
        false => format!("{} €", euros(income)),
    };
    let has = format!(
        "hat {:>4} von {} €",
        euros(applicant.savings),
        euros_up(applicant.due_at_move_in)
    );
    let until = match applicant.moves_in_at {
        Some(_) => "zugesagt".to_owned(),
        None => format!("bis {}", weekday_short(applicant.until.weekday())),
    };
    let mark = if applicant.can_pay { ' ' } else { '!' };
    let money = match applicant.moves_in_at {
        Some(at) => format!("  zieht {} ein", clock_text(at)),
        None => format!("{mark} Woche {week:<10} {has:<18} {until}"),
    };
    let tone = match (applicant.can_pay, picked) {
        (false, _) => Tone::Notice,
        (true, true) => Tone::Bright,
        (true, false) => Tone::Plain,
    };
    [line(who, tone), line(money, tone)]
}

fn applicant_lines(book: &Book, registry: &Registry) -> Vec<Line> {
    let Some(flat) = book.flat() else {
        return Vec::new();
    };
    let all: Vec<_> = book.of(&flat.unit).collect();
    if all.is_empty() {
        return Vec::new();
    }
    let picked = |a: &ApplicantView| book.pick == Some(Pick::Applicant(a.number));
    let at = all.iter().position(|a| picked(a)).unwrap_or(0);
    let shown = window(all.len(), at, APPLICANTS);
    let promised = all.iter().any(|a| a.moves_in_at.is_some());
    let what = if promised { "Zusage" } else { "Bewerber" };
    let count = counter(&shown, all.len());
    let heading = format!("{what} für {}{count}", flat_name(registry, &flat.unit));
    let mut lines = vec![line(heading, Tone::Plain)];
    lines.extend(all[shown].iter().flat_map(|a| card(a, picked(a), registry)));
    lines
}

fn flat_detail(flat: &FlatView, registry: &Registry) -> Vec<Line> {
    let mut lines = vec![
        format!(
            "Miete {} je Woche, Kaution {}",
            flat.weekly_rent, flat.deposit
        ),
        match flat.beds {
            1 => "1 Bett, also Platz für eine Person".to_owned(),
            n => format!("{n} Betten, also Platz für höchstens {n}"),
        },
    ];
    let hour = registry.balance.letting.applications_hour;
    if let Some(at) = flat.moves_out_at {
        lines.push(format!("Der Mieter zieht {} aus.", clock_text(at)));
        lines.push("Danach kannst du sie inserieren.".to_owned());
    } else if flat.listing.is_none() {
        lines.push("Nach dem Inserat melden sich Bewerber,".to_owned());
        lines.push(format!("täglich um {hour}:00."));
    } else if flat.listing.as_ref().is_some_and(|l| l.promised.is_none()) {
        lines.push(format!("Neue Bewerber kommen täglich um {hour}:00."));
    }
    lines.into_iter().map(|l| line(l, Tone::Plain)).collect()
}

fn applicant_detail(applicant: &ApplicantView, now: SimTime, registry: &Registry) -> Vec<Line> {
    let people = applicant.members.iter().map(|m| {
        let (name, age) = (m.identity.full_name(), m.identity.age);
        let role = role_name(registry, &m.role);
        let rest = format!(", {age}, {role}, {}", nature(&m.personality));
        let room = POST_CHARS - rest.chars().count();
        line(clip(&name, room) + &rest, Tone::Plain)
    });
    let mut lines: Vec<_> = people.collect();
    let (income, benefit) = (applicant.weekly_income, applicant.weekly_benefit);
    let week = match benefit.is_positive() {
        true => format!("Je Woche {income}, Stadt dazu {benefit}"),
        false => format!("Je Woche {income}, keine Hilfe der Stadt"),
    };
    lines.push(line(week, Tone::Plain));
    let (savings, due) = (applicant.savings, applicant.due_at_move_in);
    lines.push(line(
        format!("Erspart {savings}, beim Einzug {due}"),
        Tone::Plain,
    ));
    lines.push(match applicant.moves_in_at {
        Some(at) => {
            let text = format!("Zieht {} ein, {}", clock_text(at), due_in(at, now));
            line(text, Tone::Bright)
        }
        None if !applicant.can_pay => {
            let text = format!("Kann nicht einziehen, es fehlen {}", due - savings);
            line(text, Tone::Notice)
        }
        None => {
            let until = applicant.until;
            let text = format!("Wartet bis {}, {}", clock_text(until), due_in(until, now));
            line(text, Tone::Plain)
        }
    });
    lines
}

fn ask_lines(ask: &Ask, book: &Book, registry: &Registry) -> Vec<Line> {
    let person = |number: &u32| book.applicants.iter().find(|a| a.number == *number);
    let name = |number| clip(person(number).map_or("", family), 20);
    let mut lines = match ask {
        Ask::Promise(number) => {
            let unit = person(number).map_or("", |a| a.unit.as_str());
            let hour = registry.balance.letting.move_in_hour;
            let others = book.of(unit).count().saturating_sub(1);
            let mut lines = vec![
                format!("{} zusagen?", name(number)),
                format!("Einzug am Montag um {hour}:00."),
            ];
            match others {
                0 => {}
                1 => lines.push("Der andere Bewerber bekommt eine Absage.".into()),
                n => lines.push(format!("Die {n} anderen bekommen eine Absage.")),
            }
            lines
        }
        Ask::Refuse(number) => vec![format!("{} absagen?", name(number))],
        Ask::Withdraw(unit) => vec![
            "Inserat zurückziehen?".to_owned(),
            match book.of(unit).count() {
                1 => "Der Bewerber bekommt eine Absage.".to_owned(),
                n => format!("Alle {n} Bewerber bekommen eine Absage."),
            },
        ],
    };
    lines.push("Das lässt sich nicht zurücknehmen.".to_owned());
    lines.into_iter().map(|l| line(l, Tone::Notice)).collect()
}

fn keys(book: &Book) -> &'static str {
    let all = all_keys(book);
    if book.entries().len() > 1 || book.ask.is_some() {
        return all;
    }
    let rest = ["↑↓ wählen · ", "↑↓ · "].into_iter();
    rest.fold(all, |keys, arrows| {
        keys.strip_prefix(arrows).unwrap_or(keys)
    })
}

fn all_keys(book: &Book) -> &'static str {
    if book.ask.is_some() {
        return "J ja · ↑↓ nein";
    }
    if let Some(applicant) = book.answerable() {
        return match applicant.can_pay {
            true => "↑↓ · Eingabe Zusage · Entf Absage · M zu",
            false => "↑↓ wählen · Entf sagt ab · M schließt",
        };
    }
    match book.listable() {
        Some((_, true)) => "↑↓ wählen · Eingabe inseriert · M schließt",
        Some((_, false)) => "↑↓ · Eingabe nimmt Inserat weg · M schließt",
        None => "↑↓ wählen · M schließt",
    }
}

/// Der ganze Kasten.
pub fn page(book: &Book, registry: &Registry) -> Page {
    let detail = match (&book.ask, book.applicant(), book.flat()) {
        (Some(ask), ..) => ask_lines(ask, book, registry),
        (None, Some(applicant), _) => applicant_detail(applicant, book.now, registry),
        (None, None, Some(flat)) => flat_detail(flat, registry),
        (None, None, None) => vec![line("Keine Wohnung ist frei.", Tone::Plain)],
    };
    Page {
        flats: flat_lines(book, registry),
        applicants: applicant_lines(book, registry),
        detail,
        keys: keys(book),
    }
}

#[cfg(test)]
mod tests;
