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

/// Ältere Clips genügen für alles außer den Tätigkeiten. Der Start sagt es je Datei einmal,
/// wenn es dazu Figuren gibt.
#[test]
fn aeltere_clips() {
    let (set, all) = notes(older);
    assert_eq!(shown(&set).len(), 11);
    assert_eq!(all.len(), 3, "{all:?}");
    for (note, file) in all.iter().zip(["man", "woman"]) {
        let start = format!("In figures/{file}_clips.glb fehlen Fixing_Kneeling, Consume, ");
        assert!(note.starts_with(&start), "{note}");
    }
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

/// Ohne `--figuren` liest der Start nichts, `--assets` nennt den Ordner.
#[test]
fn option_waehlt_die_figuren() {
    let dir = std::env::temp_dir().join(format!("figuren-{}", std::process::id()));
    std::fs::create_dir_all(dir.join(DIR)).unwrap();
    std::fs::write(dir.join(path("man_clips")), clips().bytes()).unwrap();
    std::fs::write(dir.join(path("man_worker")), figure().bytes()).unwrap();
    let found = |more: &[&str]| {
        let list = [&["--assets", dir.to_str().unwrap()], more].concat();
        let args = args::parse(list.into_iter().map(str::to_owned)).unwrap();
        crate::read_figures(&args).map(|set| shown(&set))
    };
    let (with, without) = (found(&["--figuren"]), found(&[]));
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(with, Some(vec!["man_worker"]));
    assert_eq!(without, None);
}
