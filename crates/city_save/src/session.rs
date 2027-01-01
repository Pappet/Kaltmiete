//! Dauerhaftes Mitschreiben: Zu jedem Autosave beginnt ein neues Protokoll (Notiz 0071).
//!
//! Das Protokoll liegt neben dem Stand, an dem es beginnt, und verschwindet mit ihm
//! ([`Autosaves`]). Nachspielen heißt: Stand laden, Protokoll einreihen, Hashes
//! vergleichen.
//!
//! Hashes stehen vor und nach jedem Tick mit Intents und an jedem Vielfachen von
//! [`HASH_EVERY`]. Ein falscher Intent fällt so in dem Tick auf, in dem er wirkt. Dafür
//! rechnet das Spiel in Stücken:
//!
//! ```text
//! log.intent(&mut sim, &intent);            // zu jedem push_intent für den aktuellen Tick
//! while sim.now() < target {
//!     let stop = log.next_stop(sim.now(), target);
//!     sim.run_until(stop, true);            // oder run_until_halt
//!     log.checkpoint(&mut sim);
//! }
//! ```
//!
//! An der Simulation ändert das Mitschreiben nichts: Ob in einem Zug oder in Stücken
//! gerechnet, ist der Verlauf derselbe.

use crate::file::Autosaves;
use crate::game::{SavedGame, Setup};
use crate::replay::{ReplayError, ReplayHeader, ReplayWriter};
use crate::{SaveError, SaveHeader};
use city_core::{Intent, SimTime};
use city_sim::SimWorld;
use std::fs::File;
use std::io::{BufWriter, Write};

/// Größter Abstand der Hashes: 10 Spielminuten.
pub const HASH_EVERY: u64 = 10 * SimTime::TICKS_PER_MINUTE;

/// Wann ein Protokoll einen Hash braucht: vor und nach jedem Tick mit Intents und an jedem
/// Vielfachen von [`HASH_EVERY`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cadence {
    /// Tick des letzten Hashes.
    hashed: SimTime,
    /// Seit ihm kam ein Intent.
    open: bool,
}

impl Cadence {
    /// Für `now` steht schon ein Hash im Protokoll.
    pub fn at(now: SimTime) -> Self {
        Self {
            hashed: now,
            open: false,
        }
    }

    /// Fehlt für `now` noch ein Hash? Vor einem Intent und am Ende muss einer da sein.
    pub fn lacks(&self, now: SimTime) -> bool {
        self.hashed != now
    }

    /// Ein Intent für den aktuellen Tick steht im Protokoll.
    pub fn intent(&mut self) {
        self.open = true;
    }

    /// Bis wohin gerechnet werden darf, bevor [`Self::due`] gefragt werden muss.
    pub fn next_stop(&self, now: SimTime, target: SimTime) -> SimTime {
        let next = if self.open {
            now + 1
        } else {
            now.next_aligned(HASH_EVERY)
        };
        target.min(next)
    }

    /// Ist nach dem Rechnen bis `now` ein Hash fällig?
    pub fn due(&self, now: SimTime) -> bool {
        self.lacks(now) && (self.open || now.is_aligned(HASH_EVERY))
    }
}

/// Ein Protokoll, das selbst entscheidet, wann es einen Hash braucht ([`Cadence`]).
#[derive(Debug)]
pub struct Recorder<W: Write> {
    out: ReplayWriter<W>,
    cadence: Cadence,
}

impl<W: Write> Recorder<W> {
    /// Schreibt den Kopf und den ersten Hash.
    pub fn new(out: W, header: &ReplayHeader, sim: &mut SimWorld) -> Result<Self, ReplayError> {
        let mut recorder = Self {
            out: ReplayWriter::new(out, header)?,
            cadence: Cadence::at(sim.now()),
        };
        recorder.hash(sim)?;
        Ok(recorder)
    }

    /// Hält einen Intent für den aktuellen Tick fest, vor oder nach `push_intent`.
    pub fn intent(&mut self, sim: &mut SimWorld, intent: &Intent) -> Result<(), ReplayError> {
        if self.cadence.lacks(sim.now()) {
            self.hash(sim)?;
        }
        self.out.intent(sim.now(), intent)?;
        self.cadence.intent();
        Ok(())
    }

    /// Bis wohin gerechnet werden darf, bevor [`Self::checkpoint`] an der Reihe ist.
    pub fn next_stop(&self, now: SimTime, target: SimTime) -> SimTime {
        self.cadence.next_stop(now, target)
    }

    /// Schreibt den Hash, wenn einer fällig ist.
    pub fn checkpoint(&mut self, sim: &mut SimWorld) -> Result<(), ReplayError> {
        if self.cadence.due(sim.now()) {
            self.hash(sim)?;
        }
        Ok(())
    }

    /// Letzter Hash. Ein Intent für den aktuellen Tick, der nicht mehr gerechnet wird,
    /// bleibt ungeprüft.
    pub fn finish(mut self, sim: &mut SimWorld) -> Result<W, ReplayError> {
        if self.cadence.lacks(sim.now()) {
            self.hash(sim)?;
        }
        self.out.finish()
    }

    /// Leert mit jedem Hash die Puffer: Ein Absturz kostet höchstens, was danach kam.
    fn hash(&mut self, sim: &mut SimWorld) -> Result<(), ReplayError> {
        self.out.hash(sim.now(), sim.state_hash())?;
        self.cadence = Cadence::at(sim.now());
        self.out.flush()
    }
}

/// Autosaves mit Protokoll. Vor dem ersten Autosave schreibt es nichts mit.
#[derive(Debug)]
pub struct SessionLog {
    saves: Autosaves,
    recorder: Option<Recorder<BufWriter<File>>>,
    error: Option<ReplayError>,
}

impl SessionLog {
    pub fn new(saves: Autosaves) -> Self {
        Self {
            saves,
            recorder: None,
            error: None,
        }
    }

    /// Schreibt einen Autosave und beginnt das Protokoll daneben. Das bisherige endet mit
    /// dem Hash dieses Ticks.
    ///
    /// # Errors
    /// Nur, wenn der Stand scheitert; dann läuft das bisherige Protokoll weiter. Ein
    /// Fehler am Protokoll steht in [`Self::take_error`].
    pub fn autosave(
        &mut self,
        sim: &mut SimWorld,
        setup: Setup,
        content_checksum: u64,
    ) -> Result<(), SaveError> {
        let (save, game) = SavedGame::capture(sim, setup, content_checksum);
        self.store(sim, &save, &game)
    }

    /// Wie [`Self::autosave`] mit einem Stand, der für den aktuellen Tick schon festgehalten
    /// ist. Die Ansicht trägt darin noch den Blick des Spielers ein (Notiz 0074).
    ///
    /// # Errors
    /// Wie bei [`Self::autosave`].
    pub fn store(
        &mut self,
        sim: &mut SimWorld,
        save: &SaveHeader,
        game: &SavedGame,
    ) -> Result<(), SaveError> {
        debug_assert_eq!(save.sim_time, sim.now(), "Stand von einem anderen Tick");
        let mut bytes = Vec::new();
        game.write(save, &mut bytes)?;
        self.saves
            .write(|out| out.write_all(&bytes).map_err(SaveError::from))?;
        self.finish(sim);
        let header = ReplayHeader::from_save(save, &game.setup, &bytes);
        let mut begin = || {
            let file = File::create(self.saves.protocol(1))?;
            Recorder::new(BufWriter::new(file), &header, sim)
        };
        match begin() {
            Ok(recorder) => self.recorder = Some(recorder),
            Err(e) => self.error = Some(e),
        }
        Ok(())
    }

    /// Siehe [`Recorder::intent`].
    pub fn intent(&mut self, sim: &mut SimWorld, intent: &Intent) {
        self.record(|recorder| recorder.intent(sim, intent));
    }

    /// Siehe [`Recorder::next_stop`]; ohne Protokoll `target`.
    pub fn next_stop(&self, now: SimTime, target: SimTime) -> SimTime {
        let recorder = self.recorder.as_ref();
        recorder.map_or(target, |r| r.next_stop(now, target))
    }

    /// Siehe [`Recorder::checkpoint`].
    pub fn checkpoint(&mut self, sim: &mut SimWorld) {
        self.record(|recorder| recorder.checkpoint(sim));
    }

    /// Beendet das laufende Protokoll, etwa beim Verlassen des Spiels.
    pub fn finish(&mut self, sim: &mut SimWorld) {
        if let Some(recorder) = self.recorder.take()
            && let Err(e) = recorder.finish(sim)
        {
            self.error = Some(e);
        }
    }

    /// Der letzte Fehler am Protokoll. Er beendet nur das Mitschreiben, bis zum nächsten
    /// Autosave; das Spiel geht weiter.
    pub fn take_error(&mut self) -> Option<ReplayError> {
        self.error.take()
    }

    fn record(
        &mut self,
        write: impl FnOnce(&mut Recorder<BufWriter<File>>) -> Result<(), ReplayError>,
    ) {
        if let Some(recorder) = &mut self.recorder
            && let Err(e) = write(recorder)
        {
            (self.recorder, self.error) = (None, Some(e));
        }
    }
}
