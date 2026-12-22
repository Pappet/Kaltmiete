//! Prüfsumme über den Content, damit Protokolle und Speicherstände erkennen,
//! dass sie zu anderen Definitionen gehören.

use city_core::hash::splitmix64;
use std::io;
use std::path::Path;

/// Prüfsumme über alle `*.ron`-Dateien unter `dir`, auch in Unterordnern.
///
/// Es zählen der relative Pfad und die Bytes jeder Datei; die Reihenfolge im
/// Dateisystem und der Ort von `dir` nicht. Auch Kommentare ändern den Wert.
pub fn content_checksum(dir: impl AsRef<Path>) -> io::Result<u64> {
    let mut files = Vec::new();
    collect_ron_files(dir.as_ref(), "", &mut files)?;
    Ok(checksum(files))
}

/// Prüfsumme über (relativer Pfad, Bytes), unabhängig von der Reihenfolge.
/// `read_dir` liefert sie je nach Dateisystem anders.
fn checksum(mut files: Vec<(String, Vec<u8>)>) -> u64 {
    files.sort();
    files.iter().fold(0, |hash, (name, bytes)| {
        fold(fold(hash, name.as_bytes()), bytes)
    })
}

/// Sammelt (relativer Pfad mit `/`, Bytes) aller `*.ron`-Dateien unter `dir`.
fn collect_ron_files(
    dir: &Path,
    prefix: &str,
    files: &mut Vec<(String, Vec<u8>)>,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let is_dir = path.is_dir();
        if !is_dir && path.extension().is_none_or(|ext| ext != "ron") {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            let message = format!("Dateiname ist kein UTF-8: {}", path.display());
            io::Error::new(io::ErrorKind::InvalidData, message)
        })?;
        let name = format!("{prefix}{name}");
        if is_dir {
            collect_ron_files(&path, &format!("{name}/"), files)?;
        } else {
            files.push((name, std::fs::read(&path)?));
        }
    }
    Ok(())
}

/// Faltet Länge und Bytes ein. Mit der Länge sind die Grenzen eindeutig: Kein
/// Byte kann unbemerkt vom Pfad in den Inhalt wandern.
fn fold(hash: u64, bytes: &[u8]) -> u64 {
    let hash = splitmix64(hash ^ bytes.len() as u64);
    bytes.chunks(8).fold(hash, |hash, chunk| {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        splitmix64(hash ^ u64::from_le_bytes(word))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// Eigenes leeres Verzeichnis je Test, am Ende gelöscht.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("kaltmiete-checksum-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn checksum(&self) -> u64 {
            content_checksum(&self.0).unwrap()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Prüfsumme eines Ordners mit genau diesen Dateien.
    fn checksum_of(name: &str, files: &[(&str, &str)]) -> u64 {
        let dir = TempDir::new(name);
        for (file, text) in files {
            dir.write(file, text);
        }
        dir.checksum()
    }

    #[test]
    fn every_change_to_ron_files_counts() {
        let files = [("a.ron", "()"), ("districts/mini.ron", "(id: 1)")];
        let base = checksum_of("base", &files);
        // Anderer Ort: gleicher Wert.
        assert_eq!(checksum_of("copy", &files), base);
        // Hält das Verfahren fest: Protokolle tragen diesen Wert.
        assert_eq!(base, 0x9C39_BC95_F2B9_FAA8);

        for (what, changed) in [
            ("Inhalt", vec![files[0], ("districts/mini.ron", "(id: 2)")]),
            (
                "Dateiname",
                vec![files[0], ("districts/maxi.ron", "(id: 1)")],
            ),
            ("Ordner", vec![files[0], ("mini.ron", "(id: 1)")]),
            ("fehlende Datei", vec![files[0]]),
            ("neue leere Datei", vec![files[0], files[1], ("z.ron", "")]),
            (
                "vertauschte Inhalte",
                vec![("a.ron", "(id: 1)"), ("districts/mini.ron", "()")],
            ),
            (
                "Null am Ende",
                vec![("a.ron", "()\0"), ("districts/mini.ron", "(id: 1)")],
            ),
        ] {
            assert_ne!(checksum_of("changed", &changed), base, "{what}");
        }
    }

    /// Über Dateien ließe sich das nicht prüfen: Welche Reihenfolge `read_dir`
    /// liefert, bestimmt das Dateisystem.
    #[test]
    fn order_does_not_count() {
        let file = |name: &str, text: &str| (name.to_owned(), text.as_bytes().to_vec());
        let sorted = [file("a.ron", "()"), file("districts/mini.ron", "(id: 1)")];
        let reversed = [sorted[1].clone(), sorted[0].clone()];
        for files in [sorted, reversed] {
            // Derselbe Wert wie für die Dateien im Test oben.
            assert_eq!(checksum(files.to_vec()), 0x9C39_BC95_F2B9_FAA8);
        }
    }

    #[test]
    fn other_files_do_not_count() {
        let dir = TempDir::new("other");
        dir.write("a.ron", "()");
        let base = dir.checksum();
        dir.write("README.md", "Text");
        dir.write("districts/notiz.txt", "Text");
        assert_eq!(dir.checksum(), base);
    }

    #[test]
    fn missing_directory_is_an_error() {
        let dir = TempDir::new("missing");
        let error = content_checksum(dir.0.join("fehlt")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    /// Der echte Content samt Unterordner `districts`.
    #[test]
    fn real_content_includes_districts() {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        let mut files = Vec::new();
        collect_ron_files(&content, "", &mut files).unwrap();
        for name in ["needs.ron", "districts/mini.ron"] {
            assert!(files.iter().any(|(n, _)| n == name), "{name} fehlt");
        }
        assert_ne!(content_checksum(&content).unwrap(), 0);
    }
}
