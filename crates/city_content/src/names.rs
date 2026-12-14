//! Namenslisten für die Bewohner-Generierung (`content/names.ron`,
//! Umsetzungsplan 1.10).

use crate::registry::ContentError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Geschlecht einer Person. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Gender {
    Female,
    Male,
}

/// Inhalt von `content/names.ron`. Die Reihenfolge der Listen ist Teil des
/// Contents: Wer Namen umsortiert oder einfügt, ändert die Bewohner aller
/// Seeds (Anhängen ändert sie ebenfalls, weil die Auswahl über die Länge geht).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameLists {
    pub female: Vec<String>,
    pub male: Vec<String>,
    pub family: Vec<String>,
}

impl NameLists {
    /// Vornamen für `gender`.
    pub fn given(&self, gender: Gender) -> &[String] {
        match gender {
            Gender::Female => &self.female,
            Gender::Male => &self.male,
        }
    }

    pub fn validate(&self) -> Result<(), ContentError> {
        for (kind, list) in [
            ("female", &self.female),
            ("male", &self.male),
            ("family", &self.family),
        ] {
            if list.is_empty() {
                return Err(ContentError::Invalid {
                    id: format!("names.{kind}"),
                    reason: "Namensliste darf nicht leer sein".into(),
                });
            }
            let mut seen = BTreeSet::new();
            for name in list {
                if name.trim().is_empty() || name.trim() != name {
                    return Err(ContentError::Invalid {
                        id: format!("names.{kind}"),
                        reason: format!("ungültiger Name `{name}`"),
                    });
                }
                if !seen.insert(name.as_str()) {
                    return Err(ContentError::DuplicateId {
                        kind: "name",
                        id: name.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists() -> NameLists {
        NameLists {
            female: vec!["Anna".into()],
            male: vec!["Ben".into()],
            family: vec!["Kaya".into()],
        }
    }

    #[test]
    fn rejects_empty_blank_and_duplicate_names() {
        assert!(lists().validate().is_ok());

        let mut empty = lists();
        empty.male.clear();
        assert!(empty.validate().is_err());

        let mut blank = lists();
        blank.family.push(" Kaya2".into());
        assert!(blank.validate().is_err());

        let mut dup = lists();
        dup.female.push("Anna".into());
        assert!(matches!(
            dup.validate(),
            Err(ContentError::DuplicateId { kind: "name", .. })
        ));
    }
}
