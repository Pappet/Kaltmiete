//! Der Protokollkopf trägt ein ganzes Szenario als JSON. Jedes vorhandene
//! Szenario muss diesen Weg unverändert überstehen.

use city_content::{ScenarioDef, content_checksum};
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayReader, ReplayWriter};
use std::path::Path;

#[test]
fn szenarien_ueberstehen_den_kopf() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let content_checksum = content_checksum(root.join("content")).unwrap();
    let mut count = 0;
    for entry in std::fs::read_dir(root.join("scenarios")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "ron") {
            continue;
        }
        let scenario = ScenarioDef::load(&path).unwrap();
        let header = ReplayHeader {
            format: REPLAY_FORMAT,
            scenario: serde_json::to_value(&scenario).unwrap(),
            content_checksum,
            load_agents: 0,
            nav: "off".into(),
            start_tick: 0,
        };
        let file = ReplayWriter::new(Vec::new(), &header)
            .unwrap()
            .finish()
            .unwrap();
        let (_, back) = ReplayReader::new(file.as_slice()).unwrap();
        assert_eq!(back, header, "{}", path.display());
        let back: ScenarioDef = serde_json::from_value(back.scenario).unwrap();
        assert_eq!(back, scenario, "{}", path.display());
        count += 1;
    }
    assert!(count > 0, "keine Szenarien gefunden");
}
