//! Texte des Menüs (Notiz 0074): Zeilen je Seite und der Ladebericht. Reine Funktionen; eine
//! neue Art von Korrektur fällt am `match` hier beim Bauen auf.

use std::collections::BTreeMap;

use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_scene::clock_text;
use city_sim::{Correction, LoadReport};

use crate::menu::{Item, Menu, NAME_CHARS, Page, UNNAMED};
use crate::post_text::{Line, Tone};
use crate::saves::{Entry, Kind};

/// Breite der Seite in Zeichen.
pub const MENU_CHARS: usize = 62;
/// So viele Zeilen hat die Mitte höchstens.
pub const MENU_LINES: usize = 12;
/// So viele Zeichen hat eine Meldung höchstens; sie bricht um.
pub const MESSAGE_CHARS: usize = 4 * MENU_CHARS;
/// Platz des Zeitpunkts in der Liste.
const WHEN_CHARS: usize = 18;

/// Eine Seite des Menüs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    pub title: &'static str,
    /// Zeile unter der Überschrift.
    pub about: String,
    pub lines: Vec<Line>,
    pub message: Line,
    pub keys: &'static str,
}

fn line(text: impl Into<String>, tone: Tone) -> Line {
    Line {
        text: text.into(),
        tone,
    }
}

/// „Mi 04:00, Tag 3“
pub fn moment(at: SimTime) -> String {
    format!("{}, Tag {}", clock_text(at), at.day() + 1)
}

/// Kürzt auf `chars` Zeichen.
pub fn fit(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(chars - 1).collect();
    format!("{}…", kept.trim_end())
}

fn kind(kind: &Kind) -> &str {
    match kind {
        Kind::Auto => "Autosave",
        Kind::Quick => "gespeichert",
        Kind::Closing => "beim Schließen",
        Kind::File(name) => name,
    }
}

fn entry(entry: &Entry) -> String {
    let (name, when) = match &entry.head {
        Ok(head) => (head.name.as_deref().unwrap_or(UNNAMED), moment(head.at)),
        // Ohne lesbaren Kopf bleibt nur der Ordner.
        Err(_) => {
            let folder = entry.path.parent().and_then(|p| p.file_name());
            let folder = folder.and_then(|f| f.to_str()).unwrap_or("?");
            (folder, "nicht lesbar".to_owned())
        }
    };
    let name = fit(name, NAME_CHARS);
    let text = format!(
        "{name:<NAME_CHARS$}  {when:<WHEN_CHARS$}{}",
        kind(&entry.kind)
    );
    fit(&text, MENU_CHARS - 2)
}

fn item(item: Item, menu: &Menu) -> String {
    match item {
        Item::Resume => "Weiterspielen".to_owned(),
        Item::Continue => {
            let head = menu.newest().and_then(|e| e.head.as_ref().ok());
            head.map_or("Fortsetzen".to_owned(), |head| {
                let name = head.name.as_deref().unwrap_or(UNNAMED);
                format!("Fortsetzen: {name}, {}", moment(head.at))
            })
        }
        Item::Save => "Speichern".to_owned(),
        Item::New => "Neues Spiel".to_owned(),
        Item::Load => "Spielstand laden".to_owned(),
        Item::SaveAndQuit => "Speichern und beenden".to_owned(),
        Item::Quit if menu.playing.is_some() => "Beenden, ohne zu speichern".to_owned(),
        Item::Quit => "Beenden".to_owned(),
    }
}

/// Zeilen mit der gewählten darin, höchstens [`MENU_LINES`].
fn list(rows: Vec<Line>, chosen: usize) -> Vec<Line> {
    let first = (chosen + 1).saturating_sub(MENU_LINES);
    let marked = rows.into_iter().enumerate().map(|(i, row)| match i {
        i if i == chosen && row.tone != Tone::Dim => line(format!("> {}", row.text), Tone::Bright),
        i if i == chosen => line(format!("> {}", row.text), row.tone),
        _ => line(format!("  {}", row.text), row.tone),
    });
    marked.skip(first).take(MENU_LINES).collect()
}

/// Wann zuletzt gespeichert wurde und was ein anderes Spiel kostet.
fn unsaved(menu: &Menu) -> String {
    match &menu.playing {
        None => String::new(),
        Some(playing) => match playing.saved {
            Some(at) if at == playing.now => "Alles ist gespeichert.".to_owned(),
            Some(at) => format!(
                "Gespeichert bis {}. Alles danach geht verloren.",
                clock_text(at)
            ),
            None => "Dieses Spiel ist nicht gespeichert und geht verloren.".to_owned(),
        },
    }
}

/// Was auf der offenen Seite steht.
pub fn text(menu: &Menu) -> Text {
    let message = menu.message.clone().unwrap_or_default();
    let message = line(fit(&message.text, MESSAGE_CHARS), message.tone);
    let base = Text {
        message,
        ..Text::default()
    };
    match menu.page {
        None => Text::default(),
        Some(Page::Home) => {
            let items = menu.items().into_iter();
            let rows = items.map(|i| line(item(i, menu), Tone::Plain)).collect();
            Text {
                title: "Kaltmiete",
                about: menu.playing.as_ref().map_or(String::new(), |p| {
                    let saved = p
                        .saved
                        .map(|at| format!(" · gespeichert {}", clock_text(at)));
                    format!("{}, {}{}", p.name, moment(p.now), saved.unwrap_or_default())
                }),
                lines: list(rows, menu.row),
                keys: match menu.playing {
                    Some(_) => "Pfeile wählen · Eingabe · Esc zurück ins Spiel",
                    None => "Pfeile wählen · Eingabe",
                },
                ..base
            }
        }
        Some(Page::Name) => Text {
            title: "Neues Spiel",
            about: unsaved(menu),
            lines: vec![
                line("Wie heißt du?", Tone::Plain),
                line(format!("> {}_", menu.typed), Tone::Bright),
            ],
            keys: "Eingabe beginnt · Esc zurück",
            ..base
        },
        Some(Page::Load) => {
            let rows = menu.entries.iter().map(|e| {
                let tone = if e.head.is_ok() {
                    Tone::Plain
                } else {
                    Tone::Dim
                };
                line(entry(e), tone)
            });
            let rows: Vec<_> = rows.collect();
            Text {
                title: "Spielstand laden",
                about: unsaved(menu),
                lines: match rows.is_empty() {
                    true => vec![line("Es gibt noch keinen Spielstand.", Tone::Dim)],
                    false => list(rows, menu.row),
                },
                keys: "Pfeile wählen · Eingabe lädt · Esc zurück",
                ..base
            }
        }
        Some(Page::Report) => Text {
            title: "Ladebericht",
            about: "Seit dem Speichern hat sich das Viertel geändert.".to_owned(),
            lines: menu.report.clone(),
            keys: "Eingabe: weiterspielen",
            ..base
        },
    }
}

/// „2 × Bett“ je Art, nach Namen.
fn counted(names: impl Iterator<Item = String>) -> String {
    let mut counts = BTreeMap::<String, usize>::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    let each = counts.into_iter().map(|(name, n)| match n {
        1 => name,
        n => format!("{n} × {name}"),
    });
    each.collect::<Vec<_>>().join(", ")
}

/// Zeilen des Ladeberichts; leer, wenn der Spieler nichts davon merkt. `player` ist sein
/// Agent. Die genaue Liste steht im Log.
pub fn report(report: &LoadReport, registry: &Registry, player: Option<AgentId>) -> Vec<Line> {
    let name = |type_id: &str| {
        let found = registry.objects.get(type_id);
        found.map_or_else(|| type_id.to_owned(), |o| o.name.clone())
    };
    let (mut gone, mut new, mut updated) = (Vec::new(), Vec::new(), Vec::new());
    let (mut lost, mut others, mut own) = (0, 0, false);
    for correction in &report.corrections {
        match correction {
            Correction::ObjectRemoved { type_id, goods, .. } => {
                gone.push(name(type_id));
                lost += goods;
            }
            Correction::ObjectAdded { type_id, .. } => new.push(name(type_id)),
            Correction::ObjectUpdated { type_id, .. } => updated.push(name(type_id)),
            Correction::TaskAborted { agent, .. } if Some(*agent) == player => own = true,
            Correction::TaskAborted { .. } => others += 1,
            // Am Ablauf ändert das nichts, und zu sehen ist es höchstens einen Augenblick.
            Correction::BodiesDropped { .. } => {}
        }
    }
    let mut out = Vec::new();
    let mut add = |text: String, tone| out.push(line(fit(&text, MENU_CHARS), tone));
    if own {
        let text = "Was du gerade getan hast, ist abgebrochen.";
        add(text.to_owned(), Tone::Notice);
    }
    for (what, names) in [("Weg", gone), ("Neu", new), ("Angepasst", updated)] {
        if !names.is_empty() {
            add(
                format!("{what}: {}", counted(names.into_iter())),
                Tone::Plain,
            );
        }
    }
    if lost > 0 {
        add(format!("Verlorene Ware: {lost} Stück"), Tone::Notice);
    }
    match others {
        0 => {}
        1 => add(
            "Ein Bewohner bricht seine Tätigkeit ab.".to_owned(),
            Tone::Plain,
        ),
        n => add(
            format!("{n} Bewohner brechen ihre Tätigkeit ab."),
            Tone::Plain,
        ),
    }
    out
}

#[cfg(test)]
mod tests;
