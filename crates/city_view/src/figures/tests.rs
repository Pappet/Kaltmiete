//! Alle GLBs entstehen hier im Speicher; keine Datei aus `assets/` ist nötig.

use super::*;
use crate::args;
use read::tests::{acting_clips, clips, figure, figure_without, resting_clips};

type File = Result<Option<Vec<u8>>, String>;

fn good(path: &str) -> File {
    Ok(Some(match path.ends_with("_clips.glb") {
        true => acting_clips().bytes(),
        false => figure().bytes(),
    }))
}

/// Alle elf Outfits als dieselbe Mini-Figur.
pub(crate) fn mini_set() -> FigureSet {
    FigureSet::read(good).0
}

/// Wie [`mini_set`] von einem Bauskript, das die Clips für Tätigkeiten noch nicht kannte.
fn older(path: &str) -> File {
    match path.ends_with("_clips.glb") {
        true => Ok(Some(clips().bytes())),
        false => good(path),
    }
}

pub(crate) fn older_set() -> FigureSet {
    FigureSet::read(older).0
}

/// Wie [`mini_set`], aber wer sitzt oder liegt, hat eine andere Haltung als im Stehen.
pub(crate) fn resting_set() -> FigureSet {
    let file = |path: &str| match path.ends_with("_clips.glb") {
        true => Ok(Some(resting_clips().bytes())),
        false => good(path),
    };
    FigureSet::read(file).0
}

/// Wie [`mini_set`], aber jeder Figur fehlen die Teile `gone`.
pub(crate) fn set_without_parts(gone: &[&str]) -> FigureSet {
    let file = |path: &str| match path.ends_with("_clips.glb") {
        true => good(path),
        false => Ok(Some(figure_without(gone).bytes())),
    };
    FigureSet::read(file).0
}

/// Wie [`mini_set`] ohne die Datei zu `outfit`.
pub(crate) fn set_without(outfit: &str) -> FigureSet {
    let gone = path(outfit);
    FigureSet::read(|path| if path == gone { Ok(None) } else { good(path) }).0
}

fn notes(file: impl Fn(&str) -> File) -> (FigureSet, Vec<String>) {
    let (set, report) = FigureSet::read(file);
    let notes = set.notes(&report, Path::new("assets"));
    (set, notes)
}

/// Welche Outfits eine Figur haben.
fn shown(set: &FigureSet) -> Vec<&'static str> {
    let all = OUTFITS.iter().flat_map(|(_, names)| *names).copied();
    all.filter(|name| set.iter().any(|(o, ..)| o == *name))
        .collect()
}

#[test]
fn alle_figuren() {
    let (set, notes) = notes(good);
    assert_eq!(shown(&set).len(), 11);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("Figuren: 11 von 11 gelesen."));
}

/// Wie viele Zeilen den Bauaufruf nennen.
fn calls(notes: &[String]) -> usize {
    let found = |n: &String| n.matches("./scripts/build-figures.sh").count();
    notes.iter().map(found).sum()
}

/// Ältere Clips genügen für alles außer den Tätigkeiten. Der Start sagt es je Datei einmal,
/// wenn es dazu Figuren gibt, und nennt einmal den Bauaufruf.
#[test]
fn aeltere_clips() {
    let (set, all) = notes(older);
    assert_eq!(shown(&set).len(), 11);
    assert_eq!(all.len(), 3, "{all:?}");
    for (note, file) in all.iter().zip(["man", "woman"]) {
        let start = format!("In figures/{file}_clips.glb fehlen Fixing_Kneeling, Consume, ");
        assert!(note.starts_with(&start), "{note}");
    }
    assert_eq!(calls(&all), 1, "{all:?}");
    let women = |path: &str| path.contains("/woman_") && !path.contains("clips");
    let (_, few) = notes(|path| if women(path) { Ok(None) } else { older(path) });
    let told = few.iter().filter(|n| n.contains("Fixing_Kneeling"));
    assert_eq!(told.collect::<Vec<_>>(), [&all[0]], "{few:?}");
}

/// Ohne Dateien bleibt alles wie vorher, und der Start sagt es in einer Zeile. Der Ordner
/// muss nicht einmal da sein.
#[test]
fn ohne_dateien_nur_kapseln() {
    let (set, notes) = notes(|_| Ok(None));
    assert!(shown(&set).is_empty());
    assert_eq!(
        notes,
        [
            "Keine Figuren in assets/figures, alle Bewohner bleiben Kapseln. \
          ./scripts/build-figures.sh baut sie."
        ]
    );
    let assets = Path::new("/gibt/es/nicht");
    let (set, report) = FigureSet::read_dir(assets);
    assert!(shown(&set).is_empty());
    let notes = set.notes(&report, assets);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("Keine Figuren in "), "{notes:?}");
}

/// Fehlt eine Figur oder ist sie defekt, betrifft das nur dieses Outfit.
#[test]
fn gemischter_rueckfall() {
    let (set, notes) = notes(|path| match path {
        "figures/man_suit.glb" => Ok(None),
        "figures/man_punk.glb" => Ok(Some(b"glTF".to_vec())),
        "figures/woman_suit.glb" => Err("Zugriff verweigert".into()),
        path => good(path),
    });
    let want = [
        "man_casual",
        "man_casual_2",
        "man_worker",
        "man_farmer",
        "woman_casual",
        "woman_formal",
        "woman_worker",
        "woman_punk",
    ];
    assert_eq!(shown(&set), want);
    assert_eq!(notes.len(), 4, "{notes:?}");
    assert!(notes[0].starts_with("Figur figures/man_punk.glb: kein lesbares GLB"));
    assert_eq!(notes[1], "Figur figures/woman_suit.glb: Zugriff verweigert");
    assert_eq!(
        notes[2],
        "In assets fehlen: figures/man_suit.glb. ./scripts/build-figures.sh baut sie."
    );
    assert!(notes[3].starts_with("Figuren: 8 von 11 gelesen."));
}

/// Fehlt einer Datei eine Entfernungsstufe, sagt es der Start. Die Figur gibt es trotzdem.
#[test]
fn fehlende_stufe_steht_in_der_meldung() {
    let (set, notes) = notes(|path| match path {
        "figures/man_suit.glb" => Ok(Some(figure_without(&["lod2"]).bytes())),
        path => good(path),
    });
    assert_eq!(shown(&set).len(), 11);
    assert_eq!(
        notes[0],
        "Figur figures/man_suit.glb ohne `lod2`, stattdessen gilt die nächstfeinere Stufe"
    );
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert_eq!(calls(&notes), 1, "{notes:?}");
}

/// Ohne die Clips könnte sich eine Figur nicht bewegen: Dann bleiben alle dieses
/// Geschlechts Kapseln, die anderen nicht.
#[test]
fn ohne_clips_keine_figur() {
    for (file, first) in [
        (Ok(None), "Ohne die Clips aus"),
        (Ok(Some(vec![0; 99])), "Figur figures/woman_clips.glb: "),
    ] {
        let (set, notes) = notes(|path| match path {
            "figures/woman_clips.glb" => file.clone(),
            path => good(path),
        });
        assert_eq!(shown(&set), OUTFITS[0].1);
        assert!(notes[0].starts_with(first), "{notes:?}");
        let why = "Ohne die Clips aus figures/woman_clips.glb bleiben alle Frauen Kapseln";
        assert_eq!(notes.iter().filter(|n| *n == why).count(), 1, "{notes:?}");
        assert!(notes[2].starts_with("Figuren: 6 von 11"), "{notes:?}");
    }
}

/// Eine Figur mit anderem Skelett als die Clips stünde falsch da.
#[test]
fn fremdes_skelett_bleibt_kapsel() {
    let (set, notes) = notes(|path| {
        let mut draft = figure();
        draft.json["nodes"][2]["name"] = serde_json::json!("Arm_L");
        match path {
            "figures/man_casual.glb" => Ok(Some(draft.bytes())),
            path => good(path),
        }
    });
    assert_eq!(shown(&set).len(), 10);
    assert_eq!(
        notes[0],
        "Figur figures/man_casual.glb: Knochen `Arm_L` fehlt bei den Clips"
    );
}

/// Der Bauaufruf steht genau einmal da, egal was defekt ist und was fehlt; ist alles gut,
/// gar nicht.
#[test]
fn defekt_nennt_den_bau() {
    let one = |path: &str| path == "figures/man_punk.glb";
    let clips = |path: &str| path == "figures/man_clips.glb";
    let all = |_: &str| true;
    let none = |_: &str| false;
    let suit = |path: &str| path == "figures/woman_suit.glb";
    type Which<'a> = &'a dyn Fn(&str) -> bool;
    for (broken, missing, read, want) in [
        (&none as Which, &none as Which, 11, 0),
        (&one, &none, 10, 1),
        (&clips, &none, 5, 1),
        (&all, &none, 0, 1),
        (&none, &suit, 10, 1),
        (&one, &suit, 9, 1),
        (&all, &suit, 0, 1),
    ] {
        let (set, notes) = notes(|path| match (missing(path), broken(path)) {
            (true, _) => Ok(None),
            (_, true) => Ok(Some(b"glTF".to_vec())),
            _ => good(path),
        });
        assert_eq!(set.count(), (read, 11), "{notes:?}");
        assert_eq!(calls(&notes), want, "{notes:?}");
        let end = format!("Figuren: {read} von 11 gelesen.");
        assert!(notes.last().unwrap().starts_with(&end), "{notes:?}");
    }
}

/// Eine abgeschnittene Datei, etwa nach einem abgebrochenen Bau, kostet nur ihr Outfit.
#[test]
fn abgeschnitten_bleibt_kapsel() {
    let whole = figure().bytes();
    for len in (0..whole.len()).step_by(97) {
        let (set, notes) = notes(|path| match path {
            "figures/man_suit.glb" => Ok(Some(whole[..len].to_vec())),
            path => good(path),
        });
        assert_eq!(set.count(), (10, 11), "{len}: {notes:?}");
        assert!(!shown(&set).contains(&"man_suit"), "{len}");
        assert!(notes[0].starts_with("Figur figures/man_suit.glb: "));
    }
}

/// Ordner für `--assets` mit diesen Dateien unter `figures/`; `None` ohne diesen Ordner.
/// Verschwindet am Ende des Tests.
struct Assets(std::path::PathBuf);

impl Assets {
    fn new(test: &str, files: Option<&[(&str, Vec<u8>)]>) -> Self {
        let name = format!("figuren-{test}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(files) = files {
            std::fs::create_dir_all(dir.join(DIR)).unwrap();
            for (name, bytes) in files {
                std::fs::write(dir.join(path(name)), bytes).unwrap();
            }
        }
        Self(dir)
    }

    /// Was der Start mit diesem Ordner und den Optionen `more` zeigt.
    fn start(&self, more: &[&str]) -> Option<Vec<&'static str>> {
        self.start_with_notes(more).0
    }

    /// Dazu, was er meldet.
    fn start_with_notes(&self, more: &[&str]) -> (Option<Vec<&'static str>>, Vec<String>) {
        let list = [&["--assets", self.0.to_str().unwrap()], more].concat();
        let args = args::parse(list.into_iter().map(str::to_owned)).unwrap();
        let (set, notes) = crate::figures_and_notes(&args);
        (set.map(|set| shown(&set)), notes)
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Der Start liest die Figuren ohne Option aus dem Ordner von `--assets`, mit `--kapseln`
/// nicht. `--figuren` ändert nichts.
#[test]
fn option_waehlt_die_figuren() {
    let files = [
        ("man_clips", clips().bytes()),
        ("man_worker", figure().bytes()),
    ];
    let dir = Assets::new("option", Some(&files));
    let worker = Some(vec!["man_worker"]);
    assert_eq!(dir.start(&[]), worker);
    assert_eq!(dir.start(&["--figuren"]), worker);
    assert_eq!(dir.start(&["--kapseln"]), None);
    assert_eq!(dir.start(&["--figuren", "--kapseln"]), None);
    // Auch jede Szene einer Messung liest selbst.
    let scene = [
        "--messen",
        "5",
        "--messszene",
        crate::measure::SCENES[0].key,
    ];
    let scene = [&scene[..], &["--messdatei", "x"]].concat();
    assert_eq!(dir.start(&scene), worker);
    assert_eq!(dir.start(&[&scene[..], &["--kapseln"]].concat()), None);
}

/// Fehlt etwas, nennt der Start genau einmal den Befehl zum Bauen. Bei `--messen` tut das der
/// Elternprozess vor der ersten Szene, die Szenen schweigen.
#[test]
fn hinweis_einmal_auch_beim_messen() {
    let key = crate::measure::SCENES[0].key;
    let whole = ["--messen", "5"];
    let scene = ["--messen", "5", "--messszene", key, "--messdatei", "x"];
    let half = [
        ("man_clips", clips().bytes()),
        ("man_worker", figure().bytes()),
    ];
    for (test, files) in [("stumm-ohne", None), ("stumm-halb", Some(&half[..]))] {
        let dir = Assets::new(test, files);
        for (options, want) in [(&[][..], 1), (&whole, 1), (&scene, 0)] {
            let (_, notes) = dir.start_with_notes(options);
            let builds = notes
                .join("\n")
                .matches("./scripts/build-figures.sh")
                .count();
            assert_eq!(builds, want, "{test} {options:?}: {notes:?}");
            assert_eq!(notes.is_empty(), want == 0, "{test} {options:?}");
            let capsules = [options, &["--kapseln"]].concat();
            assert_eq!(dir.start_with_notes(&capsules), (None, Vec::new()));
        }
    }
}

/// Ohne eine einzige Figur bekommt die App keinen leeren Satz: Schon eine Ressource mehr
/// ändert in Aufnahmen einzelne Pixel.
#[test]
fn ohne_glb_keine_ressource() {
    let clips = || clips().bytes();
    let broken = OUTFITS.iter().flat_map(|(_, outfits)| *outfits);
    let broken = broken.map(|&outfit| (outfit, b"glTF".to_vec()));
    let broken: Vec<_> = broken
        .chain([("man_clips", clips()), ("woman_clips", clips())])
        .collect();
    let only_clips = [("man_clips", clips()), ("woman_clips", clips())];
    let no_clips = [("man_worker", figure().bytes())];
    for (test, files) in [
        ("fehlt", None),
        ("leer", Some(&[][..])),
        ("clips", Some(&only_clips)),
        ("defekt", Some(&broken)),
        ("ohne-clips", Some(&no_clips)),
    ] {
        assert_eq!(Assets::new(test, files).start(&[]), None, "{test}");
    }
}
