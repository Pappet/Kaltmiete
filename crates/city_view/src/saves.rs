//! Spielstände auf dem Datenträger (Issue #172, Notiz 0074): wo sie liegen, was da ist und
//! wer sie schreibt.
//!
//! ```text
//! spielstaende/
//!   anna-1/          ein Spiel: Name und laufende Nummer
//!     autosave_1.kalt … autosave_3.kalt
//!     schnell.kalt
//!     schliessen.kalt
//!     sitzung.kalt     Beginn der letzten Sitzung, nur für ihr Protokoll
//! ```
//!
//! Neben jedem Stand liegt das Protokoll, das an ihm beginnt (`autosave_1.jsonl`, Notiz 0071).
//! `city_headless --replay` spielt es nach.
//!
//! Der Ordner heißt nach dem Spiel, aber nur in Zeichen, die jedes System erlaubt; der
//! richtige Name steht im Stand. Die Nummer hält zwei Spiele mit demselben Namen
//! auseinander: Ein neues Spiel überschreibt nie ein altes.
//!
//! [`Writer`] schreibt beides in einem eigenen Thread. Packen und auf den Datenträger zwingen
//! hielte sonst das Bild an.

use std::fs;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use city_core::SimTime;
use city_save::file::{Autosaves, write_atomic};
use city_save::game::{SavedGame, Setup};
use city_save::replay::{ReplayError, ReplayHeader, ReplayWriter};
use city_save::{SaveError, SaveHeader, read_save};
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::intent_log::LogEntry;

/// Endung eines Spielstands.
const EXTENSION: &str = "kalt";
/// Endung eines Protokolls.
const PROTOCOL: &str = "jsonl";
/// Datei zum Schnellspeichern.
const QUICK: &str = "schnell.kalt";
/// Datei für den Stand beim Schließen des Fensters.
const CLOSING: &str = "schliessen.kalt";
/// Datei für den Beginn einer Sitzung: nach dem Laden und am Anfang eines neuen Spiels. In der
/// Liste steht sie nicht, sie ist nur für das Protokoll da.
const SESSION: &str = "sitzung.kalt";
/// Anfang der Dateinamen beim Autosave, siehe [`Autosaves`].
const AUTO: &str = "autosave_";
/// Längster Name eines Ordners ohne seine Nummer.
const FOLDER_CHARS: usize = 24;

/// Umgebungsvariablen, aus denen der Speicherort folgt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Windows,
    Mac,
    /// Linux und andere, nach der XDG-Regel.
    Unix,
}

impl System {
    pub const fn here() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Unix
        }
    }
}

/// Ordner der Spielstände auf diesem System; `env` liest eine Umgebungsvariable. `None`,
/// wenn das System keinen nennt.
pub fn default_dir(system: System, env: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    // XDG verlangt einen vollen Pfad, alles andere gilt als nicht gesetzt.
    let full = |name: &str| env(name).filter(|p| p.has_root());
    Some(match system {
        System::Windows => full("APPDATA")?.join("Kaltmiete").join("spielstaende"),
        System::Mac => full("HOME")?.join("Library/Application Support/Kaltmiete/spielstaende"),
        System::Unix => full("XDG_DATA_HOME")
            .or_else(|| Some(full("HOME")?.join(".local/share")))?
            .join("kaltmiete/spielstaende"),
    })
}

/// [`default_dir`] mit der Umgebung dieses Programms.
pub fn system_dir() -> Option<PathBuf> {
    default_dir(System::here(), |name| {
        std::env::var_os(name).map(PathBuf::from)
    })
}

/// Welcher Art ein Stand ist, nach seinem Dateinamen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Auto,
    Quick,
    /// Beim Schließen des Fensters.
    Closing,
    /// Von Hand hineingelegt, etwa aus `city_headless`.
    File(String),
}

impl Kind {
    fn of(path: &Path) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name == QUICK {
            Self::Quick
        } else if name == CLOSING {
            Self::Closing
        } else if name.starts_with(AUTO) {
            Self::Auto
        } else {
            Self::File(name.into_owned())
        }
    }
}

/// Was der Kopf eines lesbaren Stands sagt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// Name des Spiels.
    pub name: Option<String>,
    pub at: SimTime,
}

/// Ein Stand in der Liste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: Kind,
    /// `Err`: warum er sich nicht lesen lässt.
    pub head: Result<Head, String>,
    pub written: SystemTime,
}

/// Der Stand ohne seinen Zustand: Für die Liste muss der nicht in den Speicher.
#[derive(Deserialize)]
struct Outline {
    setup: Setup,
    #[serde(rename = "state")]
    _state: IgnoredAny,
}

/// Ein Fehler beim Lesen, wie er im Menü steht.
pub fn read_error(error: &SaveError) -> String {
    match error {
        SaveError::BadMagic => "kein Spielstand".to_owned(),
        SaveError::TooNew(_) => "aus einer neueren Version des Spiels".to_owned(),
        SaveError::UnknownVersion(_) => "aus einer unbekannten Version des Spiels".to_owned(),
        // Eine abgeschnittene Datei meldet sich als E/A-Fehler, ebenso die Prüfsumme.
        SaveError::Io(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::PermissionDenied
                    | io::ErrorKind::IsADirectory
            ) =>
        {
            format!("nicht lesbar ({e})")
        }
        SaveError::TooLarge | SaveError::Io(_) => "beschädigt oder unvollständig".to_owned(),
        SaveError::Encode(_) | SaveError::Decode(_) => {
            "beschädigt oder aus einer anderen Version des Spiels".to_owned()
        }
    }
}

/// Liest einen Stand ganz.
pub fn read(path: &Path) -> Result<(SaveHeader, SavedGame), String> {
    let file = fs::File::open(path).map_err(SaveError::from);
    file.and_then(|file| SavedGame::read(io::BufReader::new(file)))
        .map_err(|e| read_error(&e))
}

fn read_head(path: &Path) -> Result<Head, String> {
    let file = fs::File::open(path).map_err(SaveError::from);
    let (header, outline) = file
        .and_then(|file| read_save::<Outline>(io::BufReader::new(file)))
        .map_err(|e| read_error(&e))?;
    Ok(Head {
        name: outline.setup.name,
        at: header.sim_time,
    })
}

/// Alle Spielstände unter einem Ordner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saves {
    root: PathBuf,
}

impl Saves {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Alle Stände, der zuletzt geschriebene zuerst, auch unlesbare. Ein Ordner, den es noch
    /// nicht gibt, ist leer.
    pub fn list(&self) -> Vec<Entry> {
        let children = |dir: &Path| -> Vec<PathBuf> {
            let entries = fs::read_dir(dir).into_iter().flatten().flatten();
            entries.map(|e| e.path()).collect()
        };
        let mut files = children(&self.root);
        let games: Vec<_> = files.iter().filter(|p| p.is_dir()).cloned().collect();
        files.extend(games.iter().flat_map(|dir| children(dir)));
        files.retain(|p| {
            p.extension().is_some_and(|e| e == EXTENSION)
                && p.file_name().is_some_and(|n| n != SESSION)
                && p.is_file()
        });
        let entry = |path: PathBuf| Entry {
            kind: Kind::of(&path),
            head: read_head(&path),
            written: (fs::metadata(&path).and_then(|m| m.modified()))
                .unwrap_or(SystemTime::UNIX_EPOCH),
            path,
        };
        let mut all: Vec<_> = files.into_iter().map(entry).collect();
        all.sort_by(|a, b| b.written.cmp(&a.written).then(a.path.cmp(&b.path)));
        all
    }

    /// Ordner für ein neues Spiel. Es gibt ihn noch nicht; angelegt wird er mit dem ersten
    /// Stand.
    pub fn new_game(&self, name: &str) -> PathBuf {
        let folder = folder_name(name);
        let mut numbered = (1..).map(|n: u32| self.root.join(format!("{folder}-{n}")));
        numbered
            .find(|dir| !dir.exists())
            .expect("eine Nummer ist frei")
    }

    /// Ordner, in dem ein geladenes Spiel weiterschreibt: seiner. Ein Stand, der außerhalb
    /// eines Spiels liegt, bekommt einen neuen, damit er bleibt, wie er ist.
    pub fn game_of(&self, save: &Path, name: &str) -> PathBuf {
        let dir = save.parent().filter(|d| d.parent() == Some(&self.root));
        dir.map_or_else(|| self.new_game(name), Path::to_owned)
    }
}

/// Name als Ordner: Kleinbuchstaben, Ziffern und Bindestriche. Mit der Nummer dahinter ist
/// er auch unter Windows nie ein Gerätename wie `con`.
fn folder_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    // Hier ist alles ASCII.
    out.truncate(FOLDER_CHARS);
    let out = out.trim_end_matches('-');
    match out.is_empty() {
        true => "spiel".to_owned(),
        false => out.to_owned(),
    }
}

/// Wohin im Ordner des Spiels ein Stand kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Auf den ersten der drei Plätze, die anderen rücken.
    Auto,
    Quick,
    Closing,
    /// Beginn einer Sitzung, siehe [`SESSION`].
    Session,
}

/// Ein Stand, der noch auf den Datenträger muss.
pub struct Job {
    /// Ordner des Spiels.
    pub dir: PathBuf,
    pub slot: Slot,
    pub header: SaveHeader,
    pub game: SavedGame,
}

/// Was aus einem [`Job`] wurde.
#[derive(Debug)]
pub struct Done {
    pub slot: Slot,
    pub at: SimTime,
    pub result: Result<(), String>,
    /// Warum zu diesem Stand kein Protokoll beginnt.
    pub unlogged: Option<String>,
    /// So lange dauerten Packen und Schreiben.
    pub took: Duration,
}

impl Job {
    /// Schreibt den Stand und gibt den Pfad des Protokolls dazu zurück.
    fn store(&self, file: &[u8]) -> Result<PathBuf, SaveError> {
        let single = |name: &str| -> Result<PathBuf, SaveError> {
            fs::create_dir_all(&self.dir)?;
            let path = self.dir.join(name);
            write_atomic(&path, |out| out.write_all(file))?;
            Ok(path.with_extension(PROTOCOL))
        };
        match self.slot {
            Slot::Auto => {
                let saves = Autosaves::new(&self.dir);
                saves.write(|out| out.write_all(file))?;
                Ok(saves.protocol(1))
            }
            Slot::Quick => single(QUICK),
            Slot::Closing => single(CLOSING),
            Slot::Session => single(SESSION),
        }
    }

    fn packed(&self) -> Result<Vec<u8>, SaveError> {
        let mut file = Vec::new();
        self.game.write(&self.header, &mut file)?;
        Ok(file)
    }
}

/// Das laufende Protokoll; `None`, bis ein Stand geschrieben ist und nach einem Fehler.
#[derive(Default)]
struct Log(Option<ReplayWriter<BufWriter<fs::File>>>);

impl Log {
    /// Schreibt den Stand und beginnt sein Protokoll. Scheitert der Stand, läuft das bisherige
    /// weiter: Es endet mit demselben Hash, mit dem das neue begänne.
    fn save(&mut self, job: &Job) -> Result<Option<String>, String> {
        // Ein anderes Spiel gehört nie ins bisherige Protokoll.
        if job.slot == Slot::Session {
            self.0 = None;
        }
        let file = job.packed().map_err(|e| e.to_string())?;
        let path = job.store(&file).map_err(|e| e.to_string())?;
        // Erst zu, dann neu: Es kann dieselbe Datei sein.
        self.0 = None;
        let header = ReplayHeader::from_save(&job.header, &job.game.setup, &file);
        let begin = || -> Result<_, ReplayError> {
            let out = BufWriter::new(fs::File::create(&path)?);
            let mut log = ReplayWriter::new(out, &header)?;
            log.flush()?;
            Ok(log)
        };
        Ok(match begin() {
            Ok(log) => {
                self.0 = Some(log);
                None
            }
            Err(e) => Some(e.to_string()),
        })
    }

    /// Hängt Zeilen an. Nach einem Fehler endet das Protokoll; was davor ganz auf der Datei
    /// steht, lässt sich nachspielen.
    fn append(&mut self, entries: &[LogEntry]) -> Result<(), String> {
        let Some(log) = &mut self.0 else {
            return Ok(());
        };
        let mut write = || -> Result<(), ReplayError> {
            for entry in entries {
                match entry {
                    LogEntry::Intent(tick, intent) => log.intent(*tick, intent)?,
                    LogEntry::Hash(tick, hash) => log.hash(*tick, *hash)?,
                }
            }
            log.flush()
        };
        write().map_err(|e| {
            self.0 = None;
            e.to_string()
        })
    }
}

/// Was der Schreiber tun soll.
enum Order {
    Save(Box<Job>),
    Log(Vec<LogEntry>),
}

/// Was daraus wurde.
#[derive(Debug)]
pub enum News {
    Saved(Done),
    /// Das Protokoll endet vorzeitig.
    LogFailed(String),
}

/// Schreibt Stände und Protokoll nacheinander, in der Reihenfolge der Aufträge.
pub struct Writer {
    /// `None`, sobald das Programm endet.
    orders: Option<Sender<Order>>,
    /// Je Auftrag eine Antwort; `None`, wenn es nichts zu melden gibt.
    done: Mutex<Receiver<Option<News>>>,
    thread: Option<JoinHandle<()>>,
    /// Aufträge ohne Ergebnis.
    waiting: usize,
}

impl Default for Writer {
    fn default() -> Self {
        let (orders, inbox) = channel::<Order>();
        let (outbox, done) = channel();
        let thread = std::thread::spawn(move || {
            let mut log = Log::default();
            for order in inbox {
                let news = match order {
                    Order::Save(job) => {
                        let start = Instant::now();
                        let result = log.save(&job);
                        Some(News::Saved(Done {
                            slot: job.slot,
                            at: job.header.sim_time,
                            unlogged: result.as_ref().ok().cloned().flatten(),
                            result: result.map(|_| ()),
                            took: start.elapsed(),
                        }))
                    }
                    Order::Log(entries) => log.append(&entries).err().map(News::LogFailed),
                };
                // Hört niemand mehr zu, ist trotzdem geschrieben.
                let _ = outbox.send(news);
            }
        });
        Self {
            orders: Some(orders),
            done: Mutex::new(done),
            thread: Some(thread),
            waiting: 0,
        }
    }
}

impl Writer {
    fn order(&mut self, order: Order) {
        if let Some(orders) = &self.orders
            && orders.send(order).is_ok()
        {
            self.waiting += 1;
        }
    }

    /// Schreibt den Stand und beginnt daneben ein Protokoll.
    pub fn save(&mut self, job: Job) {
        self.order(Order::Save(Box::new(job)));
    }

    /// Hängt an das laufende Protokoll an.
    pub fn log(&mut self, entries: Vec<LogEntry>) {
        if !entries.is_empty() {
            self.order(Order::Log(entries));
        }
    }

    /// Aufträge, von denen noch nichts zu hören ist.
    pub fn waiting(&self) -> usize {
        self.waiting
    }

    /// Fertige Aufträge. Wartet höchstens `wait` auf alle: Vor dem Lesen der Liste muss auch
    /// der letzte Stand da sein, aber ein hängender Datenträger hält das Programm nicht fest.
    pub fn finished(&mut self, wait: Duration) -> Vec<News> {
        let until = Instant::now() + wait;
        let done = self.done.get_mut().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::new();
        while self.waiting > 0 {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(next) = done.recv_timeout(left) else {
                break;
            };
            self.waiting -= 1;
            out.extend(next);
        }
        out
    }
}

/// Beim Beenden kommt noch alles auf den Datenträger. Wer darauf schon vergeblich gewartet hat
/// ([`Writer::finished`]), wartet nicht noch einmal.
impl Drop for Writer {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take()
            && self.waiting == 0
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
