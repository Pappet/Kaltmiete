use super::*;
use city_save::{SAVE_VERSION, write_save};
use serde::Serialize;

/// Eigener leerer Ordner je Test, am Ende gelöscht.
pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        let name = format!("kaltmiete-view-{}-{name}", std::process::id());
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

/// Kopf und Aufbau eines Stands, mit einem Zustand, den die Liste nicht ansieht.
fn stub(name: Option<&str>, day: u64) -> Vec<u8> {
    #[derive(Serialize)]
    struct Stub {
        setup: Setup,
        state: Vec<u32>,
    }
    let header = SaveHeader {
        game_version: "test".into(),
        seed: 1,
        sim_time: SimTime::at(day, 4, 0),
        content_checksum: 0,
        state_hash: 0,
    };
    let setup = Setup {
        scenario: serde_json::Value::Null,
        nav: "grid".into(),
        name: name.map(str::to_owned),
    };
    let mut out = Vec::new();
    let state = vec![7; 100];
    write_save(&mut out, &header, &Stub { setup, state }).unwrap();
    out
}

/// Der Ordner folgt aus der Umgebung des Systems; was kein voller Pfad ist, zählt nicht.
#[test]
fn ordner_je_system() {
    let env = |vars: &'static [(&str, &str)]| {
        move |name: &str| {
            let found = vars.iter().find(|(n, _)| *n == name);
            found.map(|(_, value)| PathBuf::from(value))
        }
    };
    let linux = |vars| default_dir(System::Unix, env(vars));
    let want = |path: &str| Some(PathBuf::from(path));
    assert_eq!(
        linux(&[("HOME", "/home/anna")]),
        want("/home/anna/.local/share/kaltmiete/spielstaende")
    );
    assert_eq!(
        linux(&[("HOME", "/home/anna"), ("XDG_DATA_HOME", "/daten")]),
        want("/daten/kaltmiete/spielstaende")
    );
    for bad in ["", "daten"] {
        let vars = Box::leak(Box::new([("HOME", "/home/anna"), ("XDG_DATA_HOME", bad)]));
        assert_eq!(
            linux(vars),
            want("/home/anna/.local/share/kaltmiete/spielstaende")
        );
    }
    assert_eq!(linux(&[]), None);
    let windows = default_dir(System::Windows, env(&[("APPDATA", "/Roaming")]));
    let folders = Path::new("/Roaming").join("Kaltmiete").join("spielstaende");
    assert_eq!(windows, Some(folders));
    assert_eq!(default_dir(System::Windows, env(&[("HOME", "/x")])), None);
    let mac = default_dir(System::Mac, env(&[("HOME", "/Users/anna")]));
    assert!(mac.unwrap().ends_with("Kaltmiete/spielstaende"));
}

/// Aus jedem Namen wird ein Ordner, den Linux und Windows erlauben, und zwei Spiele mit
/// demselben Namen bekommen zwei.
#[test]
fn ordner_je_spiel() {
    for (name, want) in [
        ("Anna", "anna"),
        ("Jörg Groß", "joerg-gross"),
        ("  ../../etc  ", "etc"),
        ("CON", "con"),
        ("a:b*c?", "a-b-c"),
        ("名前", "spiel"),
        ("", "spiel"),
        ("...", "spiel"),
        (
            "sehr langer Name mit vielen Wörtern",
            "sehr-langer-name-mit-vie",
        ),
    ] {
        assert_eq!(folder_name(name), want, "{name}");
    }
    let dir = TempDir::new("ordner");
    let saves = Saves::new(dir.0.clone());
    let first = saves.new_game("Anna");
    assert_eq!(first, dir.0.join("anna-1"));
    assert!(!first.exists(), "erst mit dem ersten Stand");
    fs::create_dir(&first).unwrap();
    assert_eq!(saves.new_game("Anna"), dir.0.join("anna-2"));
    // Ein geladenes Spiel schreibt in seinem Ordner weiter, ein fremder Stand bleibt, wie er
    // ist.
    let own = first.join("autosave_2.kalt");
    assert_eq!(saves.game_of(&own, "Anna"), first);
    for foreign in [dir.0.join("stand.kalt"), PathBuf::from("/woanders/x.kalt")] {
        assert_eq!(saves.game_of(&foreign, "Anna"), dir.0.join("anna-2"));
    }
}

/// Die Liste kennt jeden Stand, den neuesten zuerst, und sagt bei jedem unlesbaren, warum.
#[test]
fn liste() {
    let dir = TempDir::new("liste");
    let saves = Saves::new(dir.0.clone());
    assert!(Saves::new(dir.0.join("fehlt")).list().is_empty());
    let good = stub(Some("Anna"), 2);
    let mut newer = good.clone();
    newer[4..8].copy_from_slice(&(SAVE_VERSION + 1).to_le_bytes());
    let mut flipped = good.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    let files: [(&str, &[u8]); 8] = [
        ("stand.kalt", &stub(None, 0)),
        ("anna-1/autosave_1.kalt", &good),
        ("anna-1/schnell.kalt", &stub(Some("Anna"), 3)),
        ("jo-1/autosave_1.kalt", b"PNG und mehr"),
        ("jo-1/autosave_2.kalt", &newer),
        ("jo-1/autosave_3.kalt", &good[..good.len() / 2]),
        ("jo-1/schnell.kalt", &flipped),
        ("jo-1/leer.kalt", b""),
    ];
    let epoch = SystemTime::UNIX_EPOCH;
    for (i, (name, bytes)) in files.iter().enumerate() {
        let path = dir.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        let written = epoch + Duration::from_secs(1_000 + i as u64);
        file.set_modified(written).unwrap();
    }
    // Zählt nicht dazu.
    fs::write(dir.0.join("anna-1/schnell.kalt.tmp"), b"halb").unwrap();
    fs::write(dir.0.join("anna-1/autosave_1.jsonl"), b"{}").unwrap();
    fs::write(dir.0.join("anna-1/sitzung.kalt"), &good).unwrap();
    fs::create_dir(dir.0.join("ordner.kalt")).unwrap();

    let list = saves.list();
    let names: Vec<_> = list.iter().map(|e| e.path.clone()).collect();
    let want: Vec<_> = files.iter().rev().map(|(n, _)| dir.0.join(n)).collect();
    assert_eq!(names, want);
    let what: Vec<_> = list
        .iter()
        .rev()
        .map(|e| match &e.head {
            Ok(head) => format!("{:?} {:?} {}", e.kind, head.name, head.at.day()),
            Err(why) => format!("{:?}: {why}", e.kind),
        })
        .collect();
    assert_eq!(
        what,
        [
            "File(\"stand.kalt\") None 0",
            "Auto Some(\"Anna\") 2",
            "Quick Some(\"Anna\") 3",
            "Auto: kein Spielstand",
            "Auto: aus einer neueren Version des Spiels",
            "Auto: beschädigt oder unvollständig",
            "Quick: beschädigt oder unvollständig",
            "File(\"leer.kalt\"): kein Spielstand",
        ]
    );
    // Der Kopf allein genügt nicht: Der Zustand hier ist keiner.
    let error = read(&dir.0.join("anna-1/autosave_1.kalt")).unwrap_err();
    assert_eq!(
        error,
        "beschädigt oder aus einer anderen Version des Spiels"
    );
    let error = read(&dir.0.join("weg.kalt")).unwrap_err();
    assert!(error.starts_with("nicht lesbar"), "{error}");
}
