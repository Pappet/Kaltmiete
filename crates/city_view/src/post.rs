//! Postfach des Spielers in der Ansicht (Issue #165, Notiz 0057): offen oder zu, was gewählt
//! ist, was als gelesen gilt, und die Einblendung bei neuer Post.
//!
//! `P` öffnet und schließt, Pfeil hoch und runter wählen, Eingabe meldet den gewählten
//! Mangel oder zahlt bei einer Nachricht zur offenen Miete den Rückstand, alles nur zu Fuß.
//! Bei einem Mangel in seinem Haus beauftragt sie den Handwerker, und `J` heißt: selbst machen
//! (Notiz 0097). Auf der Rechnung des Handwerkers zahlt sie.
//! Das Spiel läuft dabei weiter, gehen und umsehen gehen auch.
//! Die Nachrichten und Mängel gehören der Simulation; beide Änderungen, melden und als
//! gelesen markieren, gehen als Wunsch an den Takt ([`Clockwork::acts`]).
//!
//! **Gelesen** ist beim Schließen alles bis zur neuesten Nachricht. In der Pause nimmt der
//! Takt nichts an; dann merkt sich [`Post`] die Grenze und sendet danach. Ob eine Nachricht
//! ungelesen ist, sagt überall [`Post::unread`].
//!
//! | Zeitpunkt | System |
//! | --- | --- |
//! | vor den festen Schritten, vor `player::look` | [`keys`], [`sync`] |
//! | `BridgeSet::Tick` | der Takt sendet die Wünsche |
//! | danach, vor der Szene | [`settle`], [`arrivals`] |
//! | danach | Anzeige (`post_hud`) |
//!
//! Das Plugin gehört nur in Läufe mit Spieler. In Aufnahmen ruhen Tasten, [`sync`] und
//! [`arrivals`]; die Serie öffnet und schließt selbst, und was neu ist, sagt [`Toast::still`].

use bevy::app::RunFixedMainLoop;
use bevy::prelude::*;
use city_content::Registry;
use city_core::{Intent, ObjectId, RepairBy};
use city_sim::SimWorld;
use city_sim::craft::{CraftJobs, JobId};
use city_sim::player::{HouseDefect, Message, RepairState};

use crate::act::{self, NOTE_SECONDS, Note, ticks_at_x1};
use crate::bridge::{BridgeSet, Clockwork, Content, Sim};
use crate::camera::{ViewWindow, unfocused};
use crate::player::{self, ViewMode, first_person, toggle};
use crate::post_text::{self, Mail, Pick, ToastText};
use crate::recap::{self, Review};

/// So lange steht die Einblendung (Echtsekunden).
const TOAST_SECONDS: f32 = 6.0;
/// Eine gehaltene Pfeiltaste blättert nach dieser Zeit weiter, dann in diesem Takt.
const REPEAT_AFTER: f32 = 0.4;
const REPEAT_EVERY: f32 = 0.1;
/// „Mache ich selbst“, bei einem Mangel in seinem Haus.
pub const MYSELF: KeyCode = KeyCode::KeyJ;
/// Antwort auf eine Meldung in der Pause: Gesendet würde nichts.
pub const PAUSED: &str = "Pause – erst mit der Leertaste weiter";

/// Pfeil hoch und runter mit Wiederholung, solange sie gehalten sind.
#[derive(Clone, Copy, Debug, Default)]
pub struct Repeat {
    /// So lange ist eine gehalten (Sekunden).
    held: f32,
}

impl Repeat {
    /// Schritte in diesem Bild: −1 für hoch, 1 für runter, sonst 0.
    pub fn steps(&mut self, keys: &ButtonInput<KeyCode>, seconds: f32) -> isize {
        let (up, down) = (KeyCode::ArrowUp, KeyCode::ArrowDown);
        let way = isize::from(keys.pressed(down)) - isize::from(keys.pressed(up));
        if way == 0 || keys.any_just_pressed([up, down]) {
            self.held = 0.0;
            return way;
        }
        self.held += seconds;
        if self.held < REPEAT_AFTER {
            return 0;
        }
        self.held -= REPEAT_EVERY;
        way
    }
}

/// Stand des Postfachs in der Ansicht, nie gespeichert.
#[derive(Resource, Clone, Debug, Default)]
pub struct Post {
    pub open: bool,
    pick: Option<Pick>,
    /// Zeile der Wahl. Verschwindet sie, gilt, was dorthin nachrückt.
    row: usize,
    /// Bis zu dieser Nachricht gilt alles als gelesen, auch wenn die Simulation es noch
    /// nicht weiß.
    read_to: Option<u64>,
    /// `MarkMessagesRead` bis hierher ist unterwegs.
    sent: Option<u64>,
    /// Meldungen, deren Tick noch aussteht.
    reporting: Vec<ObjectId>,
    repeat: Repeat,
}

impl Post {
    /// Ist die Nachricht noch ungelesen?
    pub fn unread(&self, message: &Message) -> bool {
        !message.read && self.read_to.is_none_or(|to| message.id > to)
    }

    pub fn unread_count(&self, sim: &SimWorld) -> usize {
        sim.player_messages().filter(|m| self.unread(m)).count()
    }

    /// Was im Kasten steht.
    pub fn mail<'a>(&self, sim: &'a SimWorld) -> Mail<'a> {
        let messages = sim.player_messages().rev();
        // Dafür hat die Simulation noch keine eigene Abfrage.
        let jobs = &sim.world().resource::<CraftJobs>().by_object;
        let housed = sim.player().is_some() && !sim.player_homeless();
        let defects = housed.then(|| sim.player_defects());
        let broken = defects.iter().flatten().map(|d| d.object);
        Mail {
            now: sim.now(),
            rent: sim.player_rent(),
            ordered: broken.filter(|id| jobs.contains_key(id)).collect(),
            defects,
            house: sim.player_house_defects(),
            bills: sim
                .player_bills()
                .map(|(id, bill)| (id, bill.open))
                .collect(),
            messages: messages.map(|m| (m, self.unread(m))).collect(),
            pick: self.pick,
        }
    }

    fn choose(&mut self, entries: &[Pick], row: usize) {
        (self.pick, self.row) = (entries.get(row).copied(), row);
    }

    /// Öffnet auf dem ersten ungemeldeten Mangel, dann auf dem ersten in seinem Haus, um den
    /// sich niemand kümmert, sonst auf der neuesten Nachricht.
    pub fn show(&mut self, sim: &SimWorld) {
        let mail = self.mail(sim);
        let defects = mail.open_defects();
        let row = defects.iter().position(|d| d.reported_at.is_none());
        let open = |d: &HouseDefect| matches!(d.state, RepairState::Open { .. });
        let row = row.or_else(|| Some(defects.len() + mail.house.iter().position(open)?));
        let row = row.unwrap_or(match mail.messages.is_empty() {
            true => 0,
            false => defects.len() + mail.house.len(),
        });
        self.choose(&mail.entries(), row);
        (self.open, self.repeat) = (true, Repeat::default());
    }

    /// Schließt; alles darin gilt als gelesen.
    pub fn close(&mut self, sim: &SimWorld) {
        self.open = false;
        let newest = sim.player_messages().next_back().map(|m| m.id);
        self.read_to = self.read_to.max(newest);
    }

    /// Bis wohin die Simulation noch als gelesen markieren muss.
    pub fn to_send(&self, sim: &SimWorld) -> Option<u64> {
        self.read_to.filter(|&to| news_to(sim, to))
    }

    /// Hält die Wahl fest, während sich die Zeilen verschieben.
    fn follow(&mut self, sim: &SimWorld) {
        let entries = self.mail(sim).entries();
        let kept = entries.iter().position(|e| Some(*e) == self.pick);
        let last = entries.len().saturating_sub(1);
        self.choose(&entries, kept.unwrap_or(self.row.min(last)));
    }
}

/// Einblendung bei neuer Post.
#[derive(Resource, Clone, Debug, Default)]
pub struct Toast {
    pub text: Option<ToastText>,
    pub left: f32,
    /// Erste Nachricht der laufenden Einblendung.
    from: u64,
    /// Erste Nachricht, die noch keine Einblendung hatte.
    seen: u64,
}

impl Toast {
    /// Nach dem Laden: Was schon im Postfach liegt, ist nicht neu.
    pub fn known(sim: &SimWorld) -> Self {
        Self {
            seen: next_message(sim),
            ..Self::default()
        }
    }

    /// Stand für eine Aufnahme aus seinen Augen: was in der Einblendung stünde, wenn das Spiel
    /// bis hierher bei 1× gelaufen wäre.
    pub fn still(&mut self, sim: &SimWorld, post: &Post, registry: &Registry) {
        let from = sim.player_messages().filter(|m| {
            !post.open && announced(m, post) && sim.now() < m.at + ticks_at_x1(TOAST_SECONDS)
        });
        self.text = post_text::toast(&from.collect::<Vec<_>>(), registry);
    }
}

/// Nummer, die auf die neueste Nachricht folgt.
fn next_message(sim: &SimWorld) -> u64 {
    sim.player_messages().next_back().map_or(0, |m| m.id + 1)
}

/// Gehört die Nachricht in eine Einblendung?
fn announced(message: &Message, post: &Post) -> bool {
    post.unread(message)
}

pub struct PostPlugin;

impl Plugin for PostPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Post>()
            .init_resource::<Toast>()
            .add_systems(
                RunFixedMainLoop,
                (keys.run_if(first_person), sync)
                    .chain()
                    .after(toggle)
                    .after(act::keys)
                    .before(player::look)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                (settle, arrivals)
                    .chain()
                    .after(BridgeSet::Tick)
                    .before(BridgeSet::Scene),
            );
    }
}

/// `P`, Pfeil hoch und runter, Eingabe, `J`.
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    time: Res<Time<Real>>,
    sim: Res<Sim>,
    mut clock: ResMut<Clockwork>,
    mut post: ResMut<Post>,
) {
    if clock.held || unfocused(&window) {
        return;
    }
    if keys.just_pressed(KeyCode::KeyP) {
        if post.open {
            post.close(&sim.0);
        } else {
            post.show(&sim.0);
        }
    }
    if !post.open {
        return;
    }
    let step = post.repeat.steps(&keys, time.delta_secs());
    let mail = post.mail(&sim.0);
    if step != 0 {
        let entries = mail.entries();
        let last = entries.len().saturating_sub(1);
        let row = post.row.saturating_add_signed(step).min(last);
        post.choose(&entries, row);
    } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && let Some(object) = mail.reportable()
        && !post.reporting.contains(&object)
    {
        // In der Pause verwirft der Takt den Wunsch, und `settle` sagt es.
        clock.acts.push(Intent::ReportDefect { object });
        post.reporting.push(object);
    } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && let Some(amount) = mail.payable()
    {
        clock.acts.push(Intent::PayArrears { amount });
    } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && let Some((JobId(bill), _)) = mail.bill()
    {
        clock.acts.push(Intent::PayBill { bill });
    } else if let Some(choice) = mail.repairable() {
        // Der Handwerker kostet Geld, hat aber die Taste, mit der er auch sonst etwas abgibt.
        let order = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
        let by = if order && choice.craftsman {
            RepairBy::Craftsman
        } else if keys.just_pressed(MYSELF) && choice.myself {
            RepairBy::Myself
        } else {
            return;
        };
        let object = choice.object;
        clock.acts.push(Intent::DecideRepair { object, by });
    }
}

/// Schließt im Beobachter und meldet der Simulation, was gelesen ist: je Schließen höchstens
/// einmal und nur, wenn es etwas ändert, denn jeder Wunsch erzwingt einen Tick.
///
/// In Aufnahmen ruht es: Ein Bild des Beobachters zwischen zwei Bildern des Spielers ließe das
/// Postfach sonst zuklappen.
fn sync(mode: Res<ViewMode>, sim: Res<Sim>, mut clock: ResMut<Clockwork>, mut post: ResMut<Post>) {
    if clock.held {
        return;
    }
    if post.open && *mode == ViewMode::Observer {
        post.close(&sim.0);
    }
    if !clock.paused
        && post.sent.is_none()
        && let Some(up_to) = post.to_send(&sim.0)
    {
        clock.acts.push(Intent::MarkMessagesRead { up_to });
        post.sent = Some(up_to);
    }
}

/// Kennt die Simulation bis `up_to` noch Ungelesenes?
fn news_to(sim: &SimWorld, up_to: u64) -> bool {
    sim.player_messages().any(|m| !m.read && m.id <= up_to)
}

/// Räumt nach dem Takt auf: Was angekommen oder verfallen ist, ist nicht mehr unterwegs, und
/// die Wahl folgt den verschobenen Zeilen.
fn settle(sim: Res<Sim>, clock: Res<Clockwork>, mut post: ResMut<Post>, mut note: ResMut<Note>) {
    let sim = &sim.0;
    if clock.acts_lost {
        post.sent = None;
        // In der Pause gemeldet oder im selben Bild angehalten.
        if clock.paused && !post.reporting.is_empty() {
            note.show(PAUSED.to_owned(), NOTE_SECONDS);
        }
        post.reporting.clear();
    }
    post.sent = post.sent.filter(|&to| news_to(sim, to));
    post.read_to = post.to_send(sim);
    if !post.reporting.is_empty() {
        let open = sim.player_defects();
        let waits = |id: &ObjectId| {
            let mut open = open.iter();
            open.any(|d| d.object == *id && d.reported_at.is_none())
        };
        post.reporting.retain(waits);
    }
    if post.open {
        post.follow(sim);
    }
}

/// Neue Nachrichten in die Einblendung. Kommt etwas dazu, solange sie steht, beginnt sie mit
/// allen neu. Bei offenem Postfach sieht man sie dort.
pub fn arrivals(
    time: Res<Time<Real>>,
    clock: Res<Clockwork>,
    sim: Res<Sim>,
    content: Res<Content>,
    (post, review): (Res<Post>, Option<Res<Review>>),
    mut toast: ResMut<Toast>,
) {
    if clock.held {
        return;
    }
    let next = next_message(&sim.0);
    // Hinter dem Tagesrückblick bleibt sie stehen.
    if toast.text.is_some() && !recap::reading(review) {
        toast.left -= time.delta_secs();
        if toast.left <= 0.0 || post.open {
            toast.text = None;
        }
    }
    if next == toast.seen {
        return;
    }
    if toast.text.is_none() {
        toast.from = toast.seen;
    }
    toast.seen = next;
    if post.open {
        return;
    }
    let new: Vec<_> = sim
        .0
        .player_messages()
        .filter(|m| m.id >= toast.from && announced(m, &post))
        .collect();
    if let Some(text) = post_text::toast(&new, &content.registry) {
        (toast.text, toast.left) = (Some(text), TOAST_SECONDS);
    }
}

#[cfg(test)]
mod tests;
