use crate::defs::{NeedDef, NeedsFile};
use crate::roles::{RoleDef, RolesFile};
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
    pub roles: BTreeMap<String, RoleDef>,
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
        let roles_path = root.join("roles.ron");
        if roles_path.is_file() {
            let roles: RolesFile = read_ron(&roles_path)?;
            for role in roles.roles {
                registry.insert_role(role)?;
            }
        }
        registry.validate()?;
        Ok(registry)
    }

    pub fn insert_need(&mut self, need: NeedDef) -> Result<(), ContentError> {
        if self.needs.contains_key(&need.id) {
            return Err(ContentError::DuplicateId {
                kind: "needs",
                id: need.id,
            });
        }
        self.needs.insert(need.id.clone(), need);
        Ok(())
    }

    pub fn insert_role(&mut self, role: RoleDef) -> Result<(), ContentError> {
        if self.roles.contains_key(&role.id) {
            return Err(ContentError::DuplicateId {
                kind: "roles",
                id: role.id,
            });
        }
        self.roles.insert(role.id.clone(), role);
        Ok(())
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
        for role in self.roles.values() {
            role.validate()?;
        }
        Ok(())
    }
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
    use crate::roles::ShiftDef;
    use city_core::Weekday;

    fn content_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
    }

    #[test]
    fn loads_repository_content_with_all_mvp_roles() {
        let registry = Registry::load_dir(content_dir()).expect("Content muss gültig sein");
        assert!(registry.needs.contains_key("hunger"));
        for role_id in ["baker", "shopkeeper", "commuter", "retiree", "unemployed"] {
            assert!(
                registry.roles.contains_key(role_id),
                "erwartete Rolle `{role_id}` fehlt"
            );
        }
        // Sonntag: nur Bäcker hat Schicht.
        assert!(registry.roles["baker"].shift_for(Weekday::Sunday).is_some());
        assert!(
            registry.roles["shopkeeper"]
                .shift_for(Weekday::Sunday)
                .is_none()
        );
        assert!(
            registry.roles["commuter"]
                .shift_for(Weekday::Sunday)
                .is_none()
        );
    }

    #[test]
    fn rejects_invalid_role_shift() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        reg.insert_role(RoleDef {
            id: "broken_role".into(),
            name: "Fehler".into(),
            workplace_kind: None,
            shifts: vec![ShiftDef {
                days: vec![Weekday::Monday, Weekday::Monday],
                start_minute: 480,
                end_minute: 960,
                jitter_minutes: 10,
            }],
            duty_tags: vec![],
            staff_access: vec![],
            weekly_wage: 0,
        })
        .unwrap();
        assert!(reg.validate().is_err());
    }
}
