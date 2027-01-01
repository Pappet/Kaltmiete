//! Menü des Spiels (Issue #172, Notiz 0074): Startmenü, Name, Spielstände, Ladebericht.
//!
//! Eine ganze Seite wie der Tagesrückblick. `city_view` ohne Optionen beginnt damit; im Spiel
//! öffnet sie `F10` oder `Esc`, `F9` geht gleich zu den Ständen, `F8` speichert ohne Seite. Alles geht mit
//! Pfeilen, Eingabe und `Esc`. Solange sie offen ist, pausiert der Takt, und kein anderes
//! System sieht eine Taste (`shutter`).
//!
//! Hier steht nur, was die Seite zeigt und was gewählt ist. Der [`Wish`] daraus geht an
//! `session`; Texte macht `menu_text`, das Bild `menu_hud`. Die Simulation erfährt vom Menü
//! nichts.

use std::path::PathBuf;
use std::time::SystemTime;

use bevy::input::InputSystems;
use bevy::input::keyboard::{KeyboardFocusLost, KeyboardInput};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use city_content::Registry;
use city_core::{AgentId, SimTime};
use city_sim::{Correction, LoadReport, object_id};

use crate::bridge::{Clockwork, Sim};
use crate::camera::{ViewWindow, unfocused};
use crate::menu_text;
use crate::player::Player;
use crate::post_text::{Line, Tone};
use crate::recap::Review;
use crate::saves::{Entry, Head, Kind};
use crate::shots::MenuShot;
use crate::shutter::{self, Press, Shutter};

/// Speichert, ohne das Menü zu öffnen.
pub const QUICK_SAVE: KeyCode = KeyCode::F8;
/// Öffnet die Liste der Spielstände.
pub const LOAD: KeyCode = KeyCode::F9;
/// Öffnet das Menü.
pub const MENU: KeyCode = KeyCode::F10;
/// Längster Name eines Spiels.
pub const NAME_CHARS: usize = 24;
/// Wer keinen Namen eingibt, spielt unter diesem.
pub const UNNAMED: &str = "Ohne Namen";

/// Zeile der Tastenliste (`H`), mit der Taste der Werte davor.
pub const KEY_ROW: (&str, &str) = ("F7–F10", "Werte, speichern, laden, Menü");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    /// Name für ein neues Spiel.
    Name,
    /// Liste der Spielstände.
    Load,
    /// Was sich beim Laden geändert hat.
    Report,
}

/// Zeile der ersten Seite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Resume,
    Continue,
    Save,
    New,
    Load,
    SaveAndQuit,
    Quit,
}

/// Was `session` tun soll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Stände neu lesen.
    List,
    Load(PathBuf),
    New(String),
    Save,
    SaveAndQuit,
    Quit,
}

/// Das laufende Spiel, wie es im Menü steht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playing {
    pub name: String,
    pub now: SimTime,
    /// Letzter Stand aus diesem Lauf oder der, aus dem es geladen ist.
    pub saved: Option<SimTime>,
}

/// Stand des Menüs, nie gespeichert.
#[derive(Resource, Clone, Debug, Default)]
pub struct Menu {
    pub page: Option<Page>,
    /// Gewählte Zeile.
    pub row: usize,
    pub typed: String,
    pub entries: Vec<Entry>,
    /// `None` im Startmenü.
    pub playing: Option<Playing>,
    /// Antwort auf die letzte Wahl.
    pub message: Option<Line>,
    /// Zeilen des Ladeberichts.
    pub report: Vec<Line>,
    pub wish: Option<Wish>,
    /// Aus dem Spiel direkt zur Liste: `Esc` führt dorthin zurück.
    direct: bool,
    shutter: Shutter,
    /// Pausierte das Spiel schon vorher?
    was_paused: bool,
    /// War der Zeiger gefangen? Dann fängt ihn das Schließen wieder.
    captured: bool,
}

impl Menu {
    /// Das Startmenü. Braucht noch eine Pause des Takts.
    pub fn start() -> Self {
        Self {
            page: Some(Page::Home),
            wish: Some(Wish::List),
            ..default()
        }
    }

    pub fn items(&self) -> Vec<Item> {
        let readable = self.newest().is_some();
        let any = !self.entries.is_empty();
        if self.playing.is_some() {
            let load = any.then_some(Item::Load);
            [Item::Resume, Item::Save]
                .into_iter()
                .chain(load)
                .chain([Item::New, Item::SaveAndQuit, Item::Quit])
                .collect()
        } else {
            let resume = readable.then_some(Item::Continue);
            let load = any.then_some(Item::Load);
            let first = resume.into_iter().chain([Item::New]);
            first.chain(load).chain([Item::Quit]).collect()
        }
    }

    /// Der zuletzt geschriebene Stand, der sich lesen lässt.
    pub fn newest(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| e.head.is_ok())
    }

    fn turn_to(&mut self, page: Page) {
        (self.page, self.row, self.message) = (Some(page), 0, None);
        self.typed.clear();
    }

    /// Zurück auf die erste Seite, auf die Zeile, von der er kam.
    fn go_home(&mut self, from: Item) {
        self.turn_to(Page::Home);
        self.direct = false;
        let row = self.items().iter().position(|&i| i == from);
        self.row = row.unwrap_or(0);
    }

    /// Neue Liste der Stände.
    pub fn listed(&mut self, entries: Vec<Entry>) {
        self.entries = entries;
        self.row = self.row.min(self.rows().saturating_sub(1));
    }

    fn rows(&self) -> usize {
        match self.page {
            Some(Page::Home) => self.items().len(),
            Some(Page::Load) => self.entries.len(),
            Some(Page::Name | Page::Report) | None => 0,
        }
    }

    pub fn say(&mut self, text: impl Into<String>, tone: Tone) {
        self.message = Some(Line {
            text: text.into(),
            tone,
        });
    }

    /// Eine Taste. `true`: Die Seite schließt.
    fn press(&mut self, press: &Press) -> bool {
        let Some(page) = self.page else {
            return false;
        };
        let enter = !press.repeat && matches!(press.key, KeyCode::Enter | KeyCode::NumpadEnter);
        let back = !press.repeat && press.key == KeyCode::Escape;
        let step = match press.key {
            KeyCode::ArrowUp => -1,
            KeyCode::ArrowDown => 1,
            _ => 0,
        };
        if step != 0 {
            let last = self.rows().saturating_sub(1);
            self.row = self.row.saturating_add_signed(step).min(last);
            return false;
        }
        match page {
            Page::Home if enter => return self.choose(),
            Page::Home => return back && self.playing.is_some(),
            Page::Report => return enter || back,
            Page::Load if back && self.direct => return true,
            Page::Load if back => self.go_home(Item::Load),
            Page::Load if enter => {
                let Some(entry) = self.entries.get(self.row) else {
                    return false;
                };
                match &entry.head {
                    Ok(_) => self.wish = Some(Wish::Load(entry.path.clone())),
                    Err(why) => {
                        let text = format!("Dieser Stand lässt sich nicht laden: {why}.");
                        self.say(text, Tone::Alarm);
                    }
                }
            }
            Page::Name if back => self.go_home(Item::New),
            Page::Name if enter => {
                let name = self.typed.trim();
                let name = if name.is_empty() { UNNAMED } else { name };
                self.wish = Some(Wish::New(name.to_owned()));
            }
            Page::Name if press.key == KeyCode::Backspace => _ = self.typed.pop(),
            Page::Name => {
                let written = press.text.iter().flat_map(|t| t.chars());
                for c in written.filter(|c| !c.is_control()) {
                    if self.typed.chars().count() < NAME_CHARS {
                        self.typed.push(c);
                    }
                }
            }
            Page::Load => {}
        }
        false
    }

    /// Eingabe auf der ersten Seite.
    fn choose(&mut self) -> bool {
        let Some(&item) = self.items().get(self.row) else {
            return false;
        };
        self.message = None;
        match item {
            Item::Resume => return true,
            Item::Continue => {
                let path = self.newest().map(|e| e.path.clone());
                self.wish = path.map(Wish::Load);
            }
            Item::Save => self.wish = Some(Wish::Save),
            Item::New => self.turn_to(Page::Name),
            Item::Load => self.turn_to(Page::Load),
            Item::SaveAndQuit => self.wish = Some(Wish::SaveAndQuit),
            Item::Quit => self.wish = Some(Wish::Quit),
        }
        false
    }

    /// Ein anderes Spiel ist da: Mit einem Bericht zeigt es erst ihn, sonst geht es los.
    pub fn entered(&mut self, report: Vec<Line>, clock: &mut Clockwork, player: &mut Player) {
        self.was_paused = false;
        if report.is_empty() {
            self.close(clock, player);
        } else {
            self.turn_to(Page::Report);
            self.report = report;
            clock.paused = true;
        }
    }

    /// Schließt die Seite.
    fn close(&mut self, clock: &mut Clockwork, player: &mut Player) {
        self.page = None;
        (self.message, self.direct) = (None, false);
        self.report.clear();
        self.shutter.close();
        clock.paused = self.was_paused;
        player.capture_pointer(std::mem::take(&mut self.captured));
    }
}

impl Menu {
    /// Eine Seite mit Beispielen, für Aufnahmen. Die Texte macht dasselbe `menu_text` wie im
    /// Spiel.
    pub fn sample(page: MenuShot, registry: &Registry) -> Self {
        let at = |day: u64, hour: u64, minute: u64| SimTime::at(day - 1, hour, minute);
        let entry =
            |folder: &str, file: &str, kind: Kind, head: Result<(&str, SimTime), &str>| Entry {
                path: [folder, file].iter().collect(),
                kind,
                head: match head {
                    Ok((name, at)) => Ok(Head {
                        name: Some(name.to_owned()),
                        at,
                    }),
                    Err(why) => Err(why.to_owned()),
                },
                written: SystemTime::UNIX_EPOCH,
            };
        let entries = vec![
            entry(
                "anna-1",
                "schnell.kalt",
                Kind::Quick,
                Ok(("Anna", at(9, 18, 25))),
            ),
            entry(
                "anna-1",
                "autosave_1.kalt",
                Kind::Auto,
                Ok(("Anna", at(9, 4, 0))),
            ),
            entry(
                "anna-1",
                "autosave_2.kalt",
                Kind::Auto,
                Ok(("Anna", at(8, 4, 0))),
            ),
            entry(
                "anna-1",
                "autosave_3.kalt",
                Kind::Auto,
                Err("beschädigt oder unvollständig"),
            ),
            entry(
                "jo-1",
                "autosave_1.kalt",
                Kind::Auto,
                Ok(("Jo", at(3, 4, 0))),
            ),
        ];
        let playing = Playing {
            name: "Anna".to_owned(),
            now: at(9, 19, 40),
            saved: Some(at(9, 18, 25)),
        };
        let mut menu = Self {
            entries,
            playing: (page != MenuShot::Start).then_some(playing),
            ..Self::default()
        };
        menu.turn_to(match page {
            MenuShot::Start | MenuShot::Playing => Page::Home,
            MenuShot::Name => Page::Name,
            MenuShot::Load | MenuShot::Refused => Page::Load,
            MenuShot::Report => Page::Report,
        });
        let enter = Press {
            key: KeyCode::Enter,
            repeat: false,
            text: None,
        };
        match page {
            MenuShot::Start | MenuShot::Load => {}
            MenuShot::Playing => menu.say("Gespeichert: Di 18:25, Tag 9", Tone::Bright),
            MenuShot::Name => menu.typed = "Jörg".to_owned(),
            MenuShot::Refused => {
                menu.row = 3;
                menu.press(&enter);
            }
            MenuShot::Report => {
                let (bed, sofa) = (object_id("mini", "a_flat_2_bed"), object_id("mini", "sofa"));
                let you = AgentId(1);
                let place = "mini/a_flat_2_room".to_owned();
                let changes = LoadReport {
                    corrections: vec![
                        Correction::ObjectRemoved {
                            object: bed,
                            type_id: "bed".to_owned(),
                            place: place.clone(),
                            goods: 2,
                        },
                        Correction::ObjectAdded {
                            object: sofa,
                            type_id: "sofa".to_owned(),
                            place,
                        },
                        Correction::TaskAborted {
                            agent: you,
                            task: "bed.sleep".to_owned(),
                        },
                        Correction::TaskAborted {
                            agent: AgentId(2),
                            task: "bed.sleep".to_owned(),
                        },
                    ],
                };
                menu.report = menu_text::report(&changes, registry, Some(you));
            }
        }
        menu
    }
}

/// Tasten des Menüs. Läuft vor allen, die Tasten lesen.
pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            keys.after(InputSystems).before(crate::recap::guard),
        );
    }
}

/// Öffnet das Menü und führt es, solange es offen ist.
#[allow(clippy::too_many_arguments)]
pub fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut focus_lost: MessageReader<KeyboardFocusLost>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut motion: ResMut<AccumulatedMouseMotion>,
    mut scroll: ResMut<AccumulatedMouseScroll>,
    window: ViewWindow,
    (review, sim): (Option<Res<Review>>, Res<Sim>),
    mut clock: ResMut<Clockwork>,
    mut menu: ResMut<Menu>,
    mut player: ResMut<Player>,
) {
    let lost = focus_lost.read().count() > 0;
    let focused = !unfocused(&window);
    if menu.page.is_none() {
        // Eben geschlossen: Was noch gehalten ist, geht zurück. Ein neuer Druck zählt schon.
        if menu.shutter.closing() {
            let presses = menu.shutter.read(events.read(), lost);
            menu.shutter.hand_back(&presses, &mut keys);
        }
        events.clear();
        // Den Rückblick schließt jede Taste, auch diese.
        if !focused || menu.playing.is_none() || review.is_some_and(|r| r.open) {
            return;
        }
        if keys.just_pressed(QUICK_SAVE) {
            menu.wish = Some(Wish::Save);
        }
        let direct = keys.just_pressed(LOAD);
        // Ist ein Kasten offen, hat `Esc` ihn schon geschlossen (`act::escape`).
        if !direct && !keys.any_just_pressed([MENU, KeyCode::Escape]) {
            return;
        }
        menu.turn_to(if direct { Page::Load } else { Page::Home });
        menu.direct = direct;
        menu.wish = Some(Wish::List);
        if let Some(playing) = &mut menu.playing {
            playing.now = sim.0.now();
        }
        menu.shutter.open(&keys);
        menu.was_paused = clock.paused;
        clock.paused = true;
    } else {
        let presses = menu.shutter.read(events.read(), lost);
        if focused && !presses.windowing {
            for press in &presses.all {
                if menu.press(press) {
                    menu.close(&mut clock, &mut player);
                    break;
                }
                // Der Rest gälte schon der nächsten Seite.
                if menu.wish.is_some() {
                    break;
                }
            }
        }
    }
    shutter::swallow(&mut keys, &mut buttons, &mut motion, &mut scroll);
    // Auf der Seite ist die Maus frei, auch wenn das Spiel sie eben erst fangen wollte.
    if menu.page.is_some() && player.capture_pointer(false) {
        menu.captured = true;
    }
}

#[cfg(test)]
pub(crate) mod tests;
