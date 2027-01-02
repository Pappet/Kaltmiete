//! Das laufende Spiel und seine Stände (Issue #172, Notiz 0074): speichern, laden, neu
//! beginnen.
//!
//! **Speichern** läuft gleich nach dem Takt, also zwischen zwei Ticks. Im Bild entsteht nur
//! eine Kopie des Zustands; packen und schreiben tut [`Writer`] nebenher. An der Simulation
//! ändert das nichts.
//!
//! - **Autosave:** einmal je Spieltag, im ersten Bild ab 04:00:08, bei jedem Tempo.
//! - **Schnellspeichern** (`F8`): ein Platz je Spiel.
//! - **Beim Schließen** des Fensters: ein eigener Platz je Spiel. „Beenden, ohne zu speichern“ im
//!   Menü lässt das aus.
//!
//! **Laden** und ein neues Spiel gehen denselben Weg: Erst entsteht die neue Welt ganz, dann
//! tauscht [`crate::reload::enter`] sie gegen die alte. Scheitert etwas davor, läuft das alte
//! Spiel weiter.
//!
//! Die Ressource gibt es nur im Spiel mit Menü. Szenarien, Beobachter und Aufnahmen schreiben nie
//! einen Stand, Messungen nur in einen eigenen Ordner (`--messen spiel`).
//!
//! **Mitschreiben (#173, Notiz 0071):** An jedem Stand beginnt ein Protokoll der Eingaben, auch an
//! einem verborgenen nach dem Laden und am Anfang eines neuen Spiels. Der Takt führt die Liste
//! mit den Hashes (`intent_log`), [`save`] gibt sie in jedem Bild an [`Writer`] weiter.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::app::OnAppExitSystems;
use bevy::prelude::*;
use city_content::{ScenarioDef, content_checksum};
use city_core::SimTime;
use city_graybox::coords::meters_to_mm;
use city_nav_grid::GridBackend;
use city_save::game::{Look, SavedGame, Setup, next_autosave};
use city_sim::{LoadReport, RestoreError, SimInputs, SimWorld};

use crate::act::{self, NOTE_SECONDS, Note};
use crate::args::Args;
use crate::bridge::{BridgeSet, Clockwork, Content, Sim};
use crate::entry;
use crate::menu::{self, Menu, Playing, UNNAMED, Wish};
use crate::menu_text::{self, moment};
use crate::models::ModelSet;
use crate::player::{self, EYE_HEIGHT, Player};
use crate::post_text::Tone;
use crate::reload;
use crate::saves::{self, Job, News, Saves, Slot, Writer};

/// So lange steht die Meldung über einen gescheiterten Autosave (Echtsekunden).
const FAILED_SECONDS: f32 = 10.0;
/// So lange wartet das Programm höchstens auf den Datenträger.
const WAIT: Duration = Duration::from_secs(10);
/// So viele Gründe nennt eine Ablehnung höchstens.
const REASONS: usize = 4;

/// Das Spiel, das gerade läuft.
struct Game {
    name: String,
    /// Sein Ordner; es gibt ihn ab dem ersten Stand.
    dir: PathBuf,
    setup: Setup,
    next_autosave: SimTime,
}

/// Spielstände in der Ansicht.
#[derive(Resource)]
pub struct Session {
    /// Wie das Programm gestartet ist.
    args: Args,
    /// Prüfsumme des Contents beim Start. Danach sind Häuser und Möbel gebaut.
    content_checksum: u64,
    saves: Saves,
    writer: Writer,
    /// `None` im Startmenü.
    game: Option<Game>,
    /// `F8` oder „Speichern“: im nächsten Bild nach dem Takt.
    save_now: bool,
    /// Nach dem Schreiben beenden.
    leaving: bool,
    /// Er will ohne Speichern gehen.
    discard: bool,
    /// Das Protokoll ist abgebrochen; bis zum nächsten Stand schreibt niemand mit.
    unlogged: bool,
    /// Stände im Schreiber, deren Ergebnis noch aussteht.
    saving: usize,
    /// Tick des letzten Stands, der aus diesem Spiel geschrieben ist.
    written: Option<SimTime>,
}

impl Game {
    fn new(name: &str, dir: PathBuf, scenario: &ScenarioDef, now: SimTime) -> Result<Self, String> {
        Ok(Self {
            name: name.to_owned(),
            dir,
            setup: setup(scenario, name)?,
            next_autosave: next_autosave(now),
        })
    }
}

/// Eine fertige Welt, die nur noch ins Bild muss.
pub struct Opened {
    pub content: Content,
    pub sim: SimWorld,
    /// Fuß, Yaw und Pitch des Spielers.
    pub at: (Vec3, f32, f32),
    game: Game,
    /// Nur nach dem Laden.
    report: Option<LoadReport>,
}

/// Szenario und Name, wie sie in den Stand gehören.
fn setup(scenario: &ScenarioDef, name: &str) -> Result<Setup, String> {
    let scenario = ScenarioDef {
        intents: Vec::new(),
        ..scenario.clone()
    };
    Ok(Setup {
        scenario: serde_json::to_value(scenario).map_err(|e| e.to_string())?,
        nav: "grid".to_owned(),
        name: Some(name.to_owned()),
    })
}

/// Warum ein Stand nicht zum Spiel passt, in einer Meldung.
fn refusal(error: &RestoreError) -> String {
    match error {
        RestoreError::Content(reasons) => {
            let more = reasons.len().saturating_sub(REASONS);
            let shown = reasons.iter().take(REASONS).cloned().collect::<Vec<_>>();
            let more = match more {
                0 => String::new(),
                n => format!(" und {n} weitere Gründe"),
            };
            format!(
                "Das Viertel ist inzwischen ein anderes: {}{more}.",
                shown.join("; ")
            )
        }
        RestoreError::Corrupt(why) => format!("Der Stand widerspricht sich: {why}."),
        RestoreError::Nav(why) => format!("Die Wege passen nicht: {why}."),
    }
}

/// Wo der Spieler steht: wie im Bild beim Speichern, sonst nach seiner letzten Pose, sonst in
/// dem Raum, in dem die Simulation ihn führt. Stünde er woanders, bräche die erste Pose ab,
/// was er gerade tut.
fn stand(
    look: Option<Look>,
    (sim, content): (&SimWorld, &Content),
    scenario: &ScenarioDef,
    args: &Args,
) -> (Vec3, f32, f32) {
    let of_view = look.map(|l| (Vec3::from(l.foot), l.yaw, l.pitch));
    let pose = sim.world().resource::<SimInputs>().player_pose;
    let of_pose = pose.map(|p| {
        let eye = Vec3::new(p.position.x, p.position.y, p.position.z);
        (eye - Vec3::Y * EYE_HEIGHT, p.yaw, p.pitch)
    });
    let sound = |(foot, yaw, pitch): &(Vec3, f32, f32)| {
        foot.is_finite() && yaw.is_finite() && pitch.is_finite()
    };
    of_view.or(of_pose).filter(sound).unwrap_or_else(|| {
        let room = crate::gig_crates::place(sim);
        let key = room.and_then(|room| content.plan()?.1.place_key(room));
        let home = player::HOME_FOOT.to_array();
        let home = home.map(|m| meters_to_mm(f64::from(m)));
        let mut there = scenario.clone();
        if let Some(start) = &mut there.player
            && start.place.as_deref() != key
        {
            // Zu Hause gilt der feste Punkt, sonst die Tür des Raums.
            let at_home = room == content.layout.place_at_mm(home);
            start.place = key.filter(|_| !at_home).map(str::to_owned);
            start.till = None;
        }
        entry::start_point(args, &there, content)
    })
}

impl Session {
    /// # Errors
    /// Kein lesbarer Content oder kein Ordner für die Stände.
    pub fn new(args: &Args) -> Result<Self, String> {
        // Eine Messung darf die Stände des Spielers nicht einmal finden.
        if args.measure.is_some() && args.saves.is_none() {
            return Err("Eine Messung braucht einen eigenen Ordner für ihre Stände".into());
        }
        let dir = args.saves.clone().or_else(saves::system_dir);
        let dir = dir.ok_or("Kein Ordner für Spielstände gefunden; bitte --spielstaende DIR")?;
        // Der Ordner eines Spiels wird mit diesem verglichen, auch nach einem Wechsel des
        // Arbeitsverzeichnisses.
        let dir = std::path::absolute(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let checksum = content_checksum(crate::content_dir(args));
        Ok(Self {
            args: args.clone(),
            content_checksum: checksum.map_err(|e| format!("Content: {e}"))?,
            saves: Saves::new(dir),
            writer: Writer::default(),
            game: None,
            save_now: false,
            leaving: false,
            discard: false,
            unlogged: false,
            saving: 0,
            written: None,
        })
    }

    /// Ein neues Spiel, dieselbe Welt wie mit `city_view --fp`.
    pub fn new_game(&self, name: &str, models: &ModelSet) -> Result<Opened, String> {
        let mut scenario = crate::read_scenario(&self.args)?;
        let args = entry::start_of(&self.args, &mut scenario)?;
        let (content, sim, scenario, _) = crate::build(&args, scenario, SimTime::ZERO, |_| models)?;
        let dir = self.saves.new_game(name);
        Ok(Opened {
            at: entry::start_point(&args, &scenario, &content),
            game: Game::new(name, dir, &scenario, sim.now())?,
            content,
            sim,
            report: None,
        })
    }

    /// Baut die Welt aus einem Stand.
    ///
    /// # Errors
    /// Ein Satz für das Menü. Am laufenden Spiel ist dann nichts geändert.
    pub fn open(&self, path: &Path, district: &str, models: &ModelSet) -> Result<Opened, String> {
        let start = Instant::now();
        let (header, game) = saves::read(path)
            .map_err(|why| format!("Dieser Stand lässt sich nicht laden: {why}."))?;
        let SavedGame { setup, state, look } = game;
        let scenario: ScenarioDef = serde_json::from_value(setup.scenario.clone())
            .map_err(|e| format!("Der Aufbau dieses Stands ist unlesbar: {e}."))?;
        // Häuser und Möbel im Bild sind die vom Programmstart.
        if scenario.district != district {
            let other = &scenario.district;
            return Err(format!(
                "Dieser Stand spielt in einem anderen Viertel: {other}."
            ));
        }
        let checksum = content_checksum(crate::content_dir(&self.args));
        if checksum.map_err(|e| format!("Content: {e}"))? != self.content_checksum {
            return Err(
                "Der Content hat sich geändert, seit das Spiel läuft. Bitte neu starten.".into(),
            );
        }
        let restored = scenario.for_restore();
        let (stage, _) = crate::stage(&self.args, &restored, |_| models)?;
        let nav = Some((Arc::new(GridBackend) as _, stage.nav));
        let (mut sim, report) =
            SimWorld::restore(state, &stage.content.registry, nav).map_err(|e| refusal(&e))?;
        // Ohne Änderung und ohne Korrektur ein anderer Hash: Das Laden hat Zustand verloren.
        // Weiterspielen schriebe den Verlust fest.
        if header.content_checksum == self.content_checksum
            && report.corrections.is_empty()
            && sim.state_hash() != header.state_hash
        {
            return Err(
                "Dieser Stand ist beschädigt oder aus einer anderen Version des Spiels.".into(),
            );
        }
        for correction in &report.corrections {
            info!("Beim Laden: {correction}");
        }
        let name = setup.name.as_deref().unwrap_or(UNNAMED);
        let dir = self.saves.game_of(path, name);
        info!(
            "Stand von {} gelesen in {:?}",
            moment(sim.now()),
            start.elapsed()
        );
        Ok(Opened {
            at: stand(look, (&sim, &stage.content), &scenario, &self.args),
            game: Game::new(name, dir, &scenario, sim.now())?,
            content: stage.content,
            sim,
            report: Some(report),
        })
    }

    /// Die Stände auf dem Datenträger, auch die eben erst beauftragten.
    fn list(&mut self, menu: &mut Menu, note: &mut Note) {
        self.settle(WAIT, menu, note);
        menu.listed(self.saves.list());
    }

    /// Meldet, was geschrieben ist. `true`: Jetzt kann das Programm enden.
    fn settle(&mut self, wait: Duration, menu: &mut Menu, note: &mut Note) -> bool {
        let mut leaves = false;
        for news in self.writer.finished(wait) {
            let done = match news {
                News::Saved(done) => done,
                News::LogFailed(why) => {
                    self.log_failed(&why, note);
                    continue;
                }
            };
            self.saving -= 1;
            if done.result.is_ok() {
                // Ob das Protokoll davor abbrach, zählt jetzt nicht mehr.
                self.unlogged = false;
            }
            if let Some(why) = &done.unlogged {
                self.log_failed(why, note);
            }
            let at = moment(done.at);
            match done.result {
                Ok(()) => {
                    info!("Stand von {at} geschrieben in {:?}", done.took);
                    // Nur für das Protokoll; laden lässt er sich nicht.
                    if done.slot == Slot::Session {
                        continue;
                    }
                    self.written = Some(done.at);
                    if let Some(playing) = &mut menu.playing {
                        playing.saved = Some(done.at);
                    }
                    if done.slot == Slot::Quick {
                        let text = format!("Gespeichert: {at}");
                        menu.say(text.clone(), Tone::Bright);
                        note.show(text, NOTE_SECONDS);
                        leaves = self.leaving;
                    }
                }
                Err(why) => {
                    error!("Stand von {at} nicht geschrieben: {why}");
                    if done.slot == Slot::Session {
                        self.log_failed(&why, note);
                        continue;
                    }
                    let what = match done.slot {
                        Slot::Auto => "Autosave",
                        Slot::Quick | Slot::Closing | Slot::Session => "Speichern",
                    };
                    let text = format!("{what} fehlgeschlagen: {why}");
                    menu.say(text.clone(), Tone::Alarm);
                    note.show(menu_text::fit(&text, menu_text::MENU_CHARS), FAILED_SECONDS);
                    self.leaving &= done.slot != Slot::Quick;
                }
            }
        }
        leaves
    }

    /// Das Spiel geht ohne Protokoll weiter, der nächste Stand beginnt ein neues.
    fn log_failed(&mut self, why: &str, note: &mut Note) {
        eprintln!("Protokoll abgebrochen: {why}");
        self.unlogged = true;
        let text = format!("Mitschreiben fehlgeschlagen: {why}");
        note.show(menu_text::fit(&text, menu_text::MENU_CHARS), FAILED_SECONDS);
    }

    /// Gibt weiter, was seit dem letzten Bild ins Protokoll gehört.
    fn pass_on(&mut self, clock: &mut Clockwork) {
        // Ein Stand unterwegs beginnt ein neues Protokoll; der Abbruch betraf das alte.
        if self.unlogged && self.saving == 0 {
            clock.log.dense = None;
        }
        self.writer.log(clock.log.take());
    }

    /// Beendet das laufende Protokoll mit dem Hash dieses Ticks.
    fn end_log(&mut self, sim: &mut SimWorld, clock: &mut Clockwork) {
        if clock.log.dense.is_some() {
            let rest = clock.log.cut(sim.now(), sim.state_hash());
            self.writer.log(rest);
            clock.log.dense = None;
            clock.log.entries.clear();
        }
    }

    /// Schreibt einen Stand des laufenden Spiels und beginnt an ihm ein neues Protokoll.
    fn write(&mut self, slot: Slot, sim: &mut SimWorld, player: &Player, clock: &mut Clockwork) {
        let Some(game) = &self.game else {
            return;
        };
        let start = Instant::now();
        let (header, mut saved) =
            SavedGame::capture(sim, game.setup.clone(), self.content_checksum);
        saved.look = Some(Look {
            foot: player.walk.foot.to_array(),
            yaw: player.yaw,
            pitch: player.pitch,
        });
        self.writer
            .log(clock.log.cut(header.sim_time, header.state_hash));
        self.saving += 1;
        self.writer.save(Job {
            dir: game.dir.clone(),
            slot,
            header,
            game: saved,
        });
        info!(
            "Stand von {} im Bild: {:?}",
            moment(sim.now()),
            start.elapsed()
        );
    }
}

/// Spielstände; braucht [`Session`], [`Menu`] und die Plugins des Spielers.
pub struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, perform.after(menu::keys))
            .add_systems(
                Update, // Nach einer Räumung steht er erst dann am neuen Ort.
                save.after(BridgeSet::Tick)
                    .after(act::answers)
                    .before(BridgeSet::Scene),
            )
            .add_systems(
                Last,
                finish
                    .in_set(OnAppExitSystems)
                    .run_if(on_message::<AppExit>),
            );
    }
}

/// Erfüllt den Wunsch aus dem Menü. Baut dabei vielleicht eine Welt und rechnet Ticks,
/// deshalb wie der Takt im Hauptthread.
pub fn perform(world: &mut World) {
    let Some(wish) = world.resource_mut::<Menu>().wish.take() else {
        return;
    };
    world.resource_scope(|world, mut session: Mut<Session>| {
        let opened = match wish {
            Wish::List => {
                world.resource_scope(|world, mut menu: Mut<Menu>| {
                    session.list(&mut menu, &mut world.resource_mut::<Note>());
                });
                return;
            }
            Wish::Save => {
                session.save_now = true;
                return;
            }
            Wish::SaveAndQuit => {
                (session.save_now, session.leaving) = (true, true);
                return;
            }
            Wish::Quit => {
                session.discard = true;
                world.write_message(AppExit::Success);
                return;
            }
            Wish::New(name) => {
                let models = world.get_resource::<ModelSet>();
                session.new_game(&name, models.unwrap_or(&ModelSet::default()))
            }
            Wish::Load(path) => {
                let models = world.get_resource::<ModelSet>();
                let district = &world.resource::<Content>().district;
                session.open(&path, district, models.unwrap_or(&ModelSet::default()))
            }
        };
        match opened {
            Ok(opened) => begin(world, &mut session, opened),
            Err(why) => {
                warn!("{why}");
                world.resource_mut::<Menu>().say(why, Tone::Alarm);
            }
        }
    });
}

/// Tauscht das Spiel und stellt das Menü darauf ein.
fn begin(world: &mut World, session: &mut Session, opened: Opened) {
    let Opened {
        content,
        sim,
        at,
        game,
        report,
    } = opened;
    let now = sim.now();
    let lines = report.as_ref().map(|r| {
        let player = sim.player();
        menu_text::report(r, &content.registry, player)
    });
    world.resource_scope(|world, mut old: Mut<Sim>| {
        session.end_log(&mut old.0, &mut world.resource_mut::<Clockwork>());
    });
    // Ein Stand aus einem früheren Auftrag gehört noch dem alten Spiel.
    world.resource_scope(|world, mut menu: Mut<Menu>| {
        session.settle(WAIT, &mut menu, &mut world.resource_mut::<Note>());
    });
    reload::enter(world, content, sim, at);
    (session.save_now, session.leaving) = (false, false);
    session.written = None;
    let text = match &report {
        Some(_) => format!("Geladen: {}, {}", game.name, moment(now)),
        None => format!("Neues Spiel: {}", game.name),
    };
    let playing = Playing {
        name: game.name.clone(),
        now,
        saved: report.map(|_| now),
    };
    session.game = Some(game);
    world.resource_scope(|world, mut sim: Mut<Sim>| {
        world.resource_scope(|world, mut clock: Mut<Clockwork>| {
            let player = world.resource::<Player>();
            session.write(Slot::Session, &mut sim.0, player, &mut clock);
        });
    });
    world.resource_mut::<Note>().show(text, NOTE_SECONDS);
    world.resource_scope(|world, mut menu: Mut<Menu>| {
        world.resource_scope(|world, mut clock: Mut<Clockwork>| {
            let player = &mut world.resource_mut::<Player>();
            menu.playing = Some(playing);
            menu.entered(lines.unwrap_or_default(), &mut clock, player);
        });
    });
}

/// Autosave und Schnellspeichern, zwischen zwei Ticks.
fn save(
    mut session: ResMut<Session>,
    (mut sim, mut clock): (ResMut<Sim>, ResMut<Clockwork>),
    player: Res<Player>,
    (mut menu, mut note): (ResMut<Menu>, ResMut<Note>),
    mut exit: MessageWriter<AppExit>,
) {
    let now = sim.0.now();
    let due = session
        .game
        .as_ref()
        .is_some_and(|g| now >= g.next_autosave);
    if due {
        if let Some(game) = &mut session.game {
            game.next_autosave = next_autosave(now);
        }
        session.write(Slot::Auto, &mut sim.0, &player, &mut clock);
    }
    if std::mem::take(&mut session.save_now) {
        session.write(Slot::Quick, &mut sim.0, &player, &mut clock);
    }
    session.pass_on(&mut clock);
    if session.settle(Duration::ZERO, &mut menu, &mut note) {
        exit.write(AppExit::Success);
    }
}

/// Das Programm endet, meist mit dem Fenster: Der Stand kommt noch auf den Datenträger, auch
/// einer, der gerade geschrieben wird. Scheitert das oder dauert es zu lange, steht der Grund auf
/// stderr, und das Programm endet trotzdem.
fn finish(
    mut session: ResMut<Session>,
    (mut sim, mut clock): (ResMut<Sim>, ResMut<Clockwork>),
    player: Res<Player>,
    (mut menu, mut note): (ResMut<Menu>, ResMut<Note>),
) {
    // Eine Frist für alles zusammen.
    let until = Instant::now() + WAIT;
    let left = || until.saturating_duration_since(Instant::now());
    session.settle(left(), &mut menu, &mut note);
    if !session.discard && session.written != Some(sim.0.now()) {
        session.write(Slot::Closing, &mut sim.0, &player, &mut clock);
        menu.message = None;
        session.pass_on(&mut clock);
        session.settle(left(), &mut menu, &mut note);
        if let Some(why) = menu.message.as_ref().filter(|m| m.tone == Tone::Alarm) {
            eprintln!("Beim Schließen: {}", why.text);
        }
    }
    session.end_log(&mut sim.0, &mut clock);
    session.settle(left(), &mut menu, &mut note);
    if session.writer.waiting() > 0 {
        let seconds = WAIT.as_secs();
        eprintln!(
            "Beim Schließen: Der Datenträger antwortet seit {seconds} s nicht, der letzte Stand fehlt vielleicht"
        );
    }
}

#[cfg(test)]
pub(crate) mod tests;
