//! Spielstände sicher schreiben: Ein Absturz lässt nie eine halbe Datei am Platz
//! einer ganzen zurück (Notiz 0051).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// Zahl der Autosave-Plätze.
pub const AUTOSAVE_SLOTS: usize = 3;

/// Schreibt über `write` nach `path`: erst ganz in `<name>.tmp` daneben, dann auf
/// den Datenträger, dann umbenennen. Bei einem Fehler bleibt `path`, wie es war.
pub fn write_atomic<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> Result<(), E>,
) -> Result<(), E> {
    let temporary = write_temporary(path, write)?;
    fs::rename(&temporary, path).inspect_err(|_| discard(&temporary))?;
    sync_parent(path)?;
    Ok(())
}

/// Schreibt `<name>.tmp` neben `path` fertig und liefert den Pfad.
fn write_temporary<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> Result<(), E>,
) -> Result<PathBuf, E> {
    let mut name = path.file_name().map_or_else(OsString::new, OsString::from);
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    let fill = || {
        let mut out = BufWriter::new(File::create(&temporary)?);
        write(&mut out)?;
        let file = out.into_inner().map_err(io::IntoInnerError::into_error)?;
        Ok(file.sync_all()?)
    };
    match fill() {
        Ok(()) => Ok(temporary),
        Err(e) => {
            discard(&temporary);
            Err(e)
        }
    }
}

/// Räumt eine halbe Datei weg. Gelingt das nicht, zählt der Fehler davor.
fn discard(temporary: &Path) {
    let _ = fs::remove_file(temporary);
}

/// Sichert die Umbenennung selbst. Unter Windows lässt sich ein Ordner so nicht
/// öffnen; dort bleibt es beim Umbenennen.
fn sync_parent(path: &Path) -> io::Result<()> {
    if cfg!(unix) {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        File::open(parent.unwrap_or(Path::new(".")))?.sync_all()?;
    }
    Ok(())
}

/// Der Spielstand, an dem das Protokoll in `protocol` beginnt: gleicher Name daneben.
pub fn save_beside(protocol: &Path) -> PathBuf {
    protocol.with_extension("kalt")
}

/// Rotierende Autosaves in einem Ordner: `autosave_1` ist der neueste. Neben jedem kann
/// das Protokoll liegen, das an ihm beginnt; es rückt und verschwindet mit ihm.
#[derive(Clone, Debug)]
pub struct Autosaves {
    dir: PathBuf,
}

impl Autosaves {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn slot(&self, number: usize) -> PathBuf {
        self.dir.join(format!("autosave_{number}.kalt"))
    }

    /// Protokoll ab dem Stand auf diesem Platz (1 ist der neueste), ob vorhanden oder nicht.
    pub fn protocol(&self, number: usize) -> PathBuf {
        self.slot(number).with_extension("jsonl")
    }

    /// Setzt den Stand `from` auf den Platz `number`. Dessen altes Protokoll geht vorher.
    /// Lässt es sich nicht löschen, scheitert daran kein Spielstand: Ein falsches Paar
    /// erkennt das Replay an der Prüfsumme.
    fn place(&self, from: &Path, number: usize) -> io::Result<()> {
        let _ = fs::remove_file(self.protocol(number));
        fs::rename(from, self.slot(number))
    }

    /// Schreibt den neuesten Stand und rückt die anderen einen Platz weiter; der
    /// älteste fällt weg. Der neue Stand ist fertig, bevor sich ein Platz ändert.
    /// Bricht das Rücken ab, fehlt höchstens ein Platz.
    pub fn write<E: From<io::Error>>(
        &self,
        write: impl FnOnce(&mut dyn Write) -> Result<(), E>,
    ) -> Result<(), E> {
        fs::create_dir_all(&self.dir)?;
        let newest = self.slot(1);
        let temporary = write_temporary(&newest, write)?;
        self.rotate(&temporary)
            .inspect_err(|_| discard(&temporary))?;
        sync_parent(&newest)?;
        Ok(())
    }

    /// Rückt die Plätze weiter und setzt `temporary` auf den ersten.
    fn rotate(&self, temporary: &Path) -> io::Result<()> {
        // Nur bis zur ersten Lücke rücken: Dahinter muss nichts weichen.
        let used = (1..AUTOSAVE_SLOTS)
            .take_while(|&n| self.slot(n).exists())
            .count();
        for number in (1..=used).rev() {
            self.place(&self.slot(number), number + 1)?;
            // Nicht jeder Stand hat ein Protokoll.
            let _ = fs::rename(self.protocol(number), self.protocol(number + 1));
        }
        self.place(temporary, 1)
    }

    /// Vorhandene Stände, der neueste zuerst.
    pub fn existing(&self) -> Vec<PathBuf> {
        let slots = (1..=AUTOSAVE_SLOTS).map(|n| self.slot(n));
        slots.filter(|path| path.exists()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eigener leerer Ordner je Test, am Ende gelöscht.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let name = format!("kaltmiete-file-{}-{name}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn text(text: &str) -> impl FnOnce(&mut dyn Write) -> io::Result<()> {
        move |out| out.write_all(text.as_bytes())
    }

    fn contents(saves: &Autosaves) -> Vec<String> {
        let read = |path| fs::read_to_string(path).unwrap();
        saves.existing().into_iter().map(read).collect()
    }

    #[test]
    fn failed_write_keeps_the_old_file() {
        let dir = TempDir::new("atomic");
        let path = dir.0.join("stand.kalt");
        write_atomic(&path, text("alt")).unwrap();
        let error = write_atomic(&path, |out| {
            out.write_all(b"halb")?;
            Err(io::Error::other("Platte voll"))
        });
        assert!(error.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "alt");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1, "kein Rest");
        write_atomic(&path, text("neu")).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "neu");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1, "kein Rest");
    }

    /// Ein Protokoll rückt mit seinem Stand und verschwindet mit ihm. Fehlt eines, erbt
    /// der Stand kein fremdes.
    #[test]
    fn protocols_follow_their_save() {
        let dir = TempDir::new("protocols");
        let saves = Autosaves::new(&dir.0);
        let protocols = || {
            let read = |n| fs::read_to_string(saves.protocol(n)).ok();
            [1, 2, 3].map(read).map(|text| text.unwrap_or_default())
        };
        for (day, expected) in [
            ("1", ["1", "", ""]),
            ("2", ["2", "1", ""]),
            // Der dritte Tag schreibt keines.
            ("3", ["", "2", "1"]),
            ("4", ["4", "", "2"]),
            ("5", ["5", "4", ""]),
        ] {
            saves.write(text(day)).unwrap();
            if day != "3" {
                fs::write(saves.protocol(1), day).unwrap();
            }
            assert_eq!(protocols(), expected, "Tag {day}");
        }
        // Verwaiste Protokolle nach einem Absturz: kein neuer Stand bekommt sie.
        fs::remove_file(saves.slot(1)).unwrap();
        saves.write(text("6")).unwrap();
        assert_eq!(protocols(), ["", "4", ""]);
        assert_eq!(contents(&saves), ["6", "4", "3"]);
        assert_eq!(save_beside(&saves.protocol(2)), saves.slot(2));
    }

    #[test]
    fn autosaves_rotate_newest_first() {
        let dir = TempDir::new("rotate");
        let saves = Autosaves::new(dir.0.join("neu"));
        assert!(saves.existing().is_empty());
        for (day, expected) in [
            ("1", vec!["1"]),
            ("2", vec!["2", "1"]),
            ("3", vec!["3", "2", "1"]),
            ("4", vec!["4", "3", "2"]),
        ] {
            saves.write(text(day)).unwrap();
            assert_eq!(contents(&saves), expected);
        }
        // Ein Fehler beim Schreiben lässt alle Plätze stehen.
        let failed: io::Result<()> = saves.write(|_| Err(io::Error::other("voll")));
        assert!(failed.is_err());
        assert_eq!(contents(&saves), ["4", "3", "2"]);
    }

    /// Lässt sich ein Platz nicht rücken, bleibt keine `.tmp` liegen (Issue #264).
    #[test]
    fn failed_rotation_leaves_no_rest() {
        let dir = TempDir::new("blocked");
        let saves = Autosaves::new(&dir.0);
        saves.write(text("1")).unwrap();
        // Ein Ordner auf dem zweiten Platz: Eine Datei lässt sich nicht darüber schieben.
        fs::create_dir(saves.slot(2)).unwrap();
        fs::create_dir(saves.slot(3)).unwrap();
        fs::write(saves.slot(3).join("voll"), "").unwrap();
        assert!(saves.write(text("2")).is_err());
        assert_eq!(fs::read_to_string(saves.slot(1)).unwrap(), "1");
        let mut names = fs::read_dir(&dir.0).unwrap();
        assert!(names.all(|f| f.unwrap().path().extension().is_none_or(|e| e != "tmp")));
    }

    /// Absturz nach jedem Schritt des Rückens: Die Reihenfolge stimmt weiter,
    /// und der nächste Autosave wirft keinen Stand unnötig weg.
    #[test]
    fn gaps_after_a_crash_are_filled() {
        for (gap, left, after) in [
            (1, ["3", "2"], vec!["5", "3", "2"]),
            (2, ["4", "2"], vec!["5", "4", "2"]),
            (3, ["4", "3"], vec!["5", "4", "3"]),
        ] {
            let dir = TempDir::new(&format!("gap{gap}"));
            let saves = Autosaves::new(&dir.0);
            for day in ["2", "3", "4"] {
                saves.write(text(day)).unwrap();
            }
            fs::remove_file(saves.slot(gap)).unwrap();
            assert_eq!(contents(&saves), left);
            saves.write(text("5")).unwrap();
            assert_eq!(contents(&saves), after, "Lücke {gap}");
        }
    }
}
