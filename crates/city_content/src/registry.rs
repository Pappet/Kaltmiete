use crate::defs::{NeedDef, NeedsFile};
use crate::district::{DistrictDef, DistrictLayout};
use city_core::PlaceId;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ContentError {
    #[error("Datei {path} konnte nicht gelesen werden: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("RON-Fehler in {path}: {source}")]
    Ron {
        path: PathBuf,
        #[source]
        source: Box<ron::error::SpannedError>,
    },
    #[error("doppelte ID `{id}` in {kind}")]
    DuplicateId { kind: &'static str, id: String },
    #[error("ungültige Definition `{id}`: {reason}")]
    Invalid { id: String, reason: String },
}

/// Alle geladenen Definitionen, nach stabiler String-ID sortiert.
///
/// `BTreeMap` statt `HashMap`: Iterationsreihenfolge ist deterministisch.
#[derive(Debug, Default)]
pub struct Registry {
    pub needs: BTreeMap<String, NeedDef>,
    districts: BTreeMap<String, DistrictDef>,
    district_layouts: BTreeMap<String, DistrictLayout>,
    next_place_id: u32,
}

impl Registry {
    /// Lädt alle bekannten Content-Dateien aus `root` (üblicherweise `content/`).
    pub fn load_dir(root: impl AsRef<Path>) -> Result<Self, ContentError> {
        let root = root.as_ref();
        let mut registry = Registry::default();
        let needs: NeedsFile = read_ron(&root.join("needs.ron"))?;
        for need in needs.needs {
            registry.insert_need(need)?;
        }
        let districts_dir = root.join("districts");
        if districts_dir.is_dir() {
            for path in sorted_ron_files(&districts_dir)? {
                let district: DistrictDef = read_ron(&path)?;
                registry.insert_district(district)?;
            }
        }
        registry.validate()?;
        Ok(registry)
    }

    fn insert_need(&mut self, need: NeedDef) -> Result<(), ContentError> {
        if self.needs.contains_key(&need.id) {
            return Err(ContentError::DuplicateId {
                kind: "needs",
                id: need.id,
            });
        }
        self.needs.insert(need.id.clone(), need);
        Ok(())
    }

    /// Validiert ein Viertel, vergibt registry-weit eindeutige, deterministische
    /// [`PlaceId`]s und baut den Ortsgraphen.
    pub fn insert_district(&mut self, district: DistrictDef) -> Result<(), ContentError> {
        if self.districts.contains_key(&district.id) {
            return Err(ContentError::DuplicateId {
                kind: "districts",
                id: district.id,
            });
        }
        let layout = DistrictLayout::compile_with_offset(&district, self.next_place_id)?;
        let count = u32::try_from(layout.place_count()).map_err(|_| ContentError::Invalid {
            id: district.id.clone(),
            reason: "zu viele Orte im Viertel".into(),
        })?;
        self.next_place_id =
            self.next_place_id
                .checked_add(count)
                .ok_or_else(|| ContentError::Invalid {
                    id: district.id.clone(),
                    reason: "PlaceId-Bereich in Registry erschöpft".into(),
                })?;
        let id = district.id.clone();
        self.districts.insert(id.clone(), district);
        self.district_layouts.insert(id, layout);
        Ok(())
    }

    /// Lädt ein einzelnes Viertel direkt aus einem RON-String (z. B. für Fixtures in Tests).
    pub fn load_district_str(&mut self, ron_str: &str) -> Result<(), ContentError> {
        let district: DistrictDef = ron::from_str(ron_str).map_err(|source| ContentError::Ron {
            path: PathBuf::from("<inline>"),
            source: Box::new(source),
        })?;
        self.insert_district(district)
    }

    /// Alle geladenen Viertel-Definitionen, schreibgeschützt.
    pub fn districts(&self) -> &BTreeMap<String, DistrictDef> {
        &self.districts
    }

    /// Einzelne Viertel-Definition nach ID.
    pub fn district(&self, district_id: &str) -> Option<&DistrictDef> {
        self.districts.get(district_id)
    }

    /// Kompiliertes Viertel-Layout inkl. [`PlaceId`]-Zuordnung und [`city_nav::PlaceGraph`].
    pub fn district_layout(&self, district_id: &str) -> Option<&DistrictLayout> {
        self.district_layouts.get(district_id)
    }

    /// Schlägt die deterministische [`PlaceId`] zu einer stabilen Orts-String-ID nach.
    pub fn place_id(&self, district_id: &str, place_key: &str) -> Option<PlaceId> {
        self.district_layouts
            .get(district_id)
            .and_then(|layout| layout.place_id(place_key))
    }

    /// Schlägt die stabile String-ID zu einer [`PlaceId`] nach.
    pub fn place_key(&self, district_id: &str, id: PlaceId) -> Option<&str> {
        self.district_layouts
            .get(district_id)
            .and_then(|layout| layout.place_key(id))
    }

    /// Grundlegende Validierung. Der vollständige Gebäude-Validator folgt in Phase 2a.
    pub fn validate(&self) -> Result<(), ContentError> {
        for need in self.needs.values() {
            if !(0.0..=100.0).contains(&need.start) {
                return Err(ContentError::Invalid {
                    id: need.id.clone(),
                    reason: format!("Startwert {} liegt nicht in 0–100", need.start),
                });
            }
            if need.decay_per_hour < 0.0 {
                return Err(ContentError::Invalid {
                    id: need.id.clone(),
                    reason: "negativer Abbau".into(),
                });
            }
        }
        Ok(())
    }
}

fn sorted_ron_files(dir: &Path) -> Result<Vec<PathBuf>, ContentError> {
    let entries = std::fs::read_dir(dir).map_err(|source| ContentError::Io {
        path: dir.to_owned(),
        source,
    })?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ContentError::Io {
            path: dir.to_owned(),
            source,
        })?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("ron") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn read_ron<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, ContentError> {
    let text = std::fs::read_to_string(path).map_err(|source| ContentError::Io {
        path: path.to_owned(),
        source,
    })?;
    ron::from_str(&text).map_err(|source| ContentError::Ron {
        path: path.to_owned(),
        source: Box::new(source),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
    }

    #[test]
    fn loads_repository_content() {
        let registry = Registry::load_dir(content_dir()).expect("Content muss gültig sein");
        assert!(registry.needs.contains_key("hunger"));
    }
}
