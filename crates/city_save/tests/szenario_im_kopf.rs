//! Der Protokollkopf trägt ein ganzes Szenario als JSON. Jedes vorhandene
//! Szenario muss diesen Weg, ohne seine Intents, unverändert überstehen.

use city_content::{ScenarioDef, content_checksum};
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayReader, ReplayWriter};
use std::path::Path;

#[test]
fn szenarien_ueberstehen_den_kopf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let content_checksum = content_checksum(root.join("content")).unwrap();
    let mut count = 0;
    let files = |folder| std::fs::read_dir(root.join(folder)).unwrap();
    for entry in files("scenarios").chain(files("scenarios/start")) {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "ron") {
            continue;
        }
        // Intents stehen als Zeilen im Protokoll, nie im Kopf.
        let scenario = ScenarioDef {
            intents: Vec::new(),
            ..ScenarioDef::load(&path).unwrap()
        };
        let header = ReplayHeader {
            format: REPLAY_FORMAT,
            scenario: serde_json::to_value(&scenario).unwrap(),
            content_checksum,
            load_agents: 0,
            nav: "off".into(),
            start_tick: 0,
            save: None,
        };
        let file = ReplayWriter::new(Vec::new(), &header)
            .unwrap()
            .finish()
            .unwrap();
        let (_, back) = ReplayReader::new(file.as_slice()).unwrap();
        // Als JSON-Wert darf das Szenario abweichen: Eine Kommazahl steht dort
        // mit 64 Bit und verliert beim Lesen manchmal die letzte Stelle. Zählen
        // müssen die 32-Bit-Werte im `ScenarioDef`.
        let read: ScenarioDef = serde_json::from_value(back.scenario.clone()).unwrap();
        assert_eq!(read, scenario, "{}", path.display());
        let rest = ReplayHeader {
            scenario: header.scenario.clone(),
            ..back
        };
        assert_eq!(rest, header, "{}", path.display());
        count += 1;
    }
    assert!(count > 0, "keine Szenarien gefunden");
}
