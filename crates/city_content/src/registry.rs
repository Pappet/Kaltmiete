use crate::balance::BalanceDef;
use crate::defs::{NeedDef, NeedsFile};
use crate::district::{DistrictDef, DistrictLayout, Occupancy};
use crate::names::NameLists;
use crate::objects::{Interaction, InteractionsFile, ObjectType, ObjectsFile};
use crate::roles::{RoleDef, RolesFile};
use city_core::PlaceId;
use city_core::rules::{Condition, Effect, MoneyParty};
use std::collections::{BTreeMap, BTreeSet};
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
    pub objects: BTreeMap<String, ObjectType>,
    pub interactions: BTreeMap<String, Interaction>,
    /// Namenslisten (`names.ron`), optional wie Objekte und Interaktionen.
    pub names: Option<NameLists>,
    /// Balancing-Profil (`balance.ron`); fehlt die Datei, gelten die
    /// Standardwerte von [`BalanceDef`].
    pub balance: BalanceDef,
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
        let roles: RolesFile = read_ron(&root.join("roles.ron"))?;
        for role in roles.roles {
            registry.insert_role(role)?;
        }
        let interactions_path = root.join("interactions.ron");
        if interactions_path.is_file() {
            let file: InteractionsFile = read_ron(&interactions_path)?;
            for interaction in file.interactions {
                registry.insert_interaction(interaction)?;
            }
        }
        let objects_path = root.join("objects.ron");
        if objects_path.is_file() {
            let file: ObjectsFile = read_ron(&objects_path)?;
            for object in file.objects {
                registry.insert_object(object)?;
            }
        }
        let names_path = root.join("names.ron");
        if names_path.is_file() {
            registry.names = Some(read_ron(&names_path)?);
        }
        let balance_path = root.join("balance.ron");
        if balance_path.is_file() {
            registry.balance = read_ron(&balance_path)?;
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

    pub fn insert_object(&mut self, object: ObjectType) -> Result<(), ContentError> {
        if self.objects.contains_key(&object.id) {
            return Err(ContentError::DuplicateId {
                kind: "objects",
                id: object.id,
            });
        }
        self.objects.insert(object.id.clone(), object);
        Ok(())
    }

    pub fn insert_interaction(&mut self, interaction: Interaction) -> Result<(), ContentError> {
        if self.interactions.contains_key(&interaction.id) {
            return Err(ContentError::DuplicateId {
                kind: "interactions",
                id: interaction.id,
            });
        }
        self.interactions
            .insert(interaction.id.clone(), interaction);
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

    /// Ersetzt in allen Haushalten des Viertels `district_id` die Rolle `from`
    /// durch `to` (Szenarien, z. B. Bäckerei ohne Personal). Gibt die Anzahl
    /// der ersetzten Mitglieder zurück; die Orte des Viertels bleiben gleich.
    pub fn replace_household_role(
        &mut self,
        district_id: &str,
        from: &str,
        to: &str,
    ) -> Result<usize, ContentError> {
        if !self.roles.contains_key(to) {
            return Err(ContentError::Invalid {
                id: to.to_owned(),
                reason: format!("unbekannte Ersatzrolle für `{from}`"),
            });
        }
        let district =
            self.districts
                .get_mut(district_id)
                .ok_or_else(|| ContentError::Invalid {
                    id: district_id.to_owned(),
                    reason: "unbekanntes Viertel".into(),
                })?;
        let mut replaced = 0;
        for unit in district.buildings.iter_mut().flat_map(|b| &mut b.units) {
            if let Some(Occupancy::Household { members }) = &mut unit.occupancy {
                for member in members.iter_mut().filter(|m| *m == from) {
                    *member = to.to_owned();
                    replaced += 1;
                }
            }
        }
        Ok(replaced)
    }

    /// Legt das Viertel `district_id` als eigenständige Kopien
    /// `<id>_2` … `<id>_<copies>` an (Lasttests, Issue #17) und gibt die IDs
    /// aller Exemplare einschließlich des Originals zurück. Jede Kopie hat
    /// eigene Orte, Betriebe und Außenwelt; zwischen den Kopien gibt es keine
    /// Wege. `copies` zählt das Original mit, `1` ändert nichts.
    pub fn copy_district(
        &mut self,
        district_id: &str,
        copies: u32,
    ) -> Result<Vec<String>, ContentError> {
        let source =
            self.districts
                .get(district_id)
                .cloned()
                .ok_or_else(|| ContentError::Invalid {
                    id: district_id.to_owned(),
                    reason: "unbekanntes Viertel".into(),
                })?;
        if copies == 0 {
            return Err(ContentError::Invalid {
                id: district_id.to_owned(),
                reason: "mindestens ein Exemplar des Viertels nötig".into(),
            });
        }
        let mut ids = vec![district_id.to_owned()];
        for k in 2..=copies {
            let mut copy = source.clone();
            copy.id = format!("{district_id}_{k}");
            copy.name = format!("{} ({k})", source.name);
            ids.push(copy.id.clone());
            self.insert_district(copy)?;
        }
        Ok(ids)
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
            if !need.decay_per_hour.is_finite() || need.decay_per_hour < 0.0 {
                return Err(ContentError::Invalid {
                    id: need.id.clone(),
                    reason: format!(
                        "Abbau {} pro Stunde ist negativ oder nicht endlich",
                        need.decay_per_hour
                    ),
                });
            }
            validate_urgency_curve(need)?;
        }
        for role in self.roles.values() {
            role.validate()?;
        }
        self.balance.validate()?;

        for interaction in self.interactions.values() {
            let min_ticks = interaction.duration.min_ticks();
            let max_ticks = interaction.duration.max_ticks();
            if min_ticks == 0 || min_ticks > max_ticks {
                return Err(ContentError::Invalid {
                    id: interaction.id.clone(),
                    reason: format!(
                        "ungültige Dauer ({min_ticks}..={max_ticks} Ticks; erwartet > 0 und min <= max)"
                    ),
                });
            }
            if interaction.actors.is_empty() {
                return Err(ContentError::Invalid {
                    id: interaction.id.clone(),
                    reason: "Interaktion muss mindestens einen Akteur-Slot definieren".into(),
                });
            }
            if interaction.modes.is_empty() {
                return Err(ContentError::Invalid {
                    id: interaction.id.clone(),
                    reason: "Interaktion muss mindestens einen Ausführungsmodus erlauben".into(),
                });
            }
            for condition in &interaction.conditions {
                if let Condition::MoneyAtLeast(min) = condition
                    && min.is_negative()
                {
                    return Err(ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!("MoneyAtLeast mit negativem Betrag {min}"),
                    });
                }
            }
            for effect in &interaction.effects {
                if let Effect::ChangeNeedOverTime(need_id, rate) = effect
                    && !rate.is_finite()
                {
                    return Err(ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!("nicht endliche Rate {rate} für `{need_id}`"),
                    });
                }
                // Außenwelt an Außenwelt lehnt `Ledger::transfer` zur Laufzeit
                // immer ab (`OutsideToOutside`); das fällt schon hier auf.
                if let Effect::TransferMoney { from, to, amount } = effect
                    && (!amount.is_positive()
                        || from == to
                        || matches!(
                            (from, to),
                            (MoneyParty::OutsideWorld(_), MoneyParty::OutsideWorld(_))
                        ))
                {
                    return Err(ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!(
                            "ungültiger Geldtransfer {amount} von {from:?} an {to:?} \
                             (Betrag muss positiv sein, Parteien verschieden, höchstens \
                             eine davon Außenwelt)"
                        ),
                    });
                }
                if let Effect::SetCondition { min, max, .. } = effect
                    && (min > max || *max > 100)
                {
                    return Err(ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!(
                            "ungültiger SetCondition-Bereich ({min}..={max}; erwartet min <= max <= 100)"
                        ),
                    });
                }
            }
            for (need_id, threshold) in &interaction.wake_below {
                if !(0.0..=100.0).contains(threshold) {
                    return Err(ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!(
                            "Weckschwelle {threshold} für `{need_id}` liegt nicht in 0–100"
                        ),
                    });
                }
                if !self.needs.is_empty() && !self.needs.contains_key(need_id) {
                    return Err(ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!("unbekanntes Bedürfnis `{need_id}` in `wake_below`"),
                    });
                }
            }
            if !self.needs.is_empty() {
                for effect in &interaction.effects {
                    let need_id = match effect {
                        Effect::ChangeNeed(id, _) | Effect::ChangeNeedOverTime(id, _) => Some(id),
                        _ => None,
                    };
                    if let Some(need_id) = need_id
                        && !self.needs.contains_key(need_id)
                    {
                        return Err(ContentError::Invalid {
                            id: interaction.id.clone(),
                            reason: format!("unbekanntes Bedürfnis `{need_id}` in Effekt"),
                        });
                    }
                }
            }
        }

        self.validate_district_references()?;
        if let Some(names) = &self.names {
            names.validate()?;
        }

        for object in self.objects.values() {
            let mut slot_ids = BTreeSet::new();
            for slot in &object.slots {
                if !slot_ids.insert(slot.id.as_str()) {
                    return Err(ContentError::DuplicateId {
                        kind: "slot",
                        id: format!("{}.{}", object.id, slot.id),
                    });
                }
            }
            for interaction_id in &object.interactions {
                let Some(interaction) = self.interactions.get(interaction_id) else {
                    return Err(ContentError::Invalid {
                        id: object.id.clone(),
                        reason: format!("unbekannte Interaktions-ID `{interaction_id}`"),
                    });
                };
                for actor in &interaction.actors {
                    if !slot_ids.contains(actor.slot.as_str()) {
                        return Err(ContentError::Invalid {
                            id: object.id.clone(),
                            reason: format!(
                                "fehlender Slot `{}` für Interaktion `{}`",
                                actor.slot, interaction.id
                            ),
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

impl Registry {
    /// Querverweise der Viertel: Objekttypen der Möblierung und Rollen der
    /// Haushalte müssen existieren (geprüft, sobald Objekte bzw. Rollen geladen
    /// sind).
    fn validate_district_references(&self) -> Result<(), ContentError> {
        for (district_id, layout) in &self.district_layouts {
            if !self.objects.is_empty() {
                for obj in layout.placed_objects() {
                    if !self.objects.contains_key(&obj.object_type) {
                        return Err(ContentError::Invalid {
                            id: obj.key.clone(),
                            reason: format!(
                                "unbekannter Objekttyp `{}` in Viertel `{district_id}`",
                                obj.object_type
                            ),
                        });
                    }
                }
            }
            if self.roles.is_empty() {
                continue;
            }
            let Some(def) = self.districts.get(district_id) else {
                continue;
            };
            for unit in def.buildings.iter().flat_map(|b| &b.units) {
                if let Some(Occupancy::Household { members }) = &unit.occupancy
                    && let Some(unknown) = members.iter().find(|m| !self.roles.contains_key(*m))
                {
                    return Err(ContentError::Invalid {
                        id: unit.id.clone(),
                        reason: format!("unbekannte Rolle `{unknown}` im Haushalt"),
                    });
                }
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

/// Dringlichkeitskurve: mindestens zwei Stützpunkte, Werte streng aufsteigend
/// in 0–100, Dringlichkeiten in 0–1, alles endlich.
fn validate_urgency_curve(need: &NeedDef) -> Result<(), ContentError> {
    let invalid = |reason: String| ContentError::Invalid {
        id: need.id.clone(),
        reason,
    };
    if need.urgency.len() < 2 {
        return Err(invalid(
            "Dringlichkeitskurve braucht mindestens zwei Stützpunkte".into(),
        ));
    }
    for &(v, u) in &need.urgency {
        if !v.is_finite()
            || !u.is_finite()
            || !(0.0..=100.0).contains(&v)
            || !(0.0..=1.0).contains(&u)
        {
            return Err(invalid(format!(
                "Stützpunkt ({v}, {u}) außerhalb von Wert 0–100 / Dringlichkeit 0–1"
            )));
        }
    }
    if need.urgency.windows(2).any(|w| w[0].0 >= w[1].0) {
        return Err(invalid(
            "Stützpunkte der Dringlichkeitskurve müssen streng aufsteigend sein".into(),
        ));
    }
    Ok(())
}

pub(crate) fn read_ron<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, ContentError> {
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
    use crate::objects::{Actor, DurationSpec, GameDuration, Slot};
    use crate::roles::ShiftDef;
    use city_core::Weekday;

    fn content_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
    }

    /// Lasttest #17: Kopien sind eigene Viertel mit eigenen, nicht
    /// überlappenden PlaceIds und derselben Belegung.
    #[test]
    fn copied_districts_get_their_own_places() {
        let mut registry = Registry::load_dir(content_dir()).unwrap();
        let ids = registry.copy_district("mini", 3).unwrap();
        assert_eq!(ids, ["mini", "mini_2", "mini_3"]);
        registry.validate().unwrap();
        let places = |id: &str| -> BTreeSet<PlaceId> {
            let layout = registry.district_layout(id).unwrap();
            layout.place_ids().values().copied().collect()
        };
        let (a, b, c) = (places("mini"), places("mini_2"), places("mini_3"));
        assert_eq!(a.len(), b.len());
        assert!(a.is_disjoint(&b) && b.is_disjoint(&c) && a.is_disjoint(&c));
        assert_eq!(
            registry.district("mini_3").unwrap().buildings,
            registry.district("mini").unwrap().buildings
        );
        assert_eq!(registry.district("mini_2").unwrap().name, "Ackerstraße (2)");
        // Ein Exemplar ändert nichts, null ist ein Fehler.
        assert_eq!(registry.copy_district("mini", 1).unwrap(), ["mini"]);
        assert!(registry.copy_district("mini", 0).is_err());
        assert!(registry.copy_district("nirgends", 2).is_err());
    }

    /// Abnahme #7: Interpolation an den Stützpunkten, dazwischen und außerhalb.
    #[test]
    fn urgency_curve_interpolates_linearly() {
        let need = NeedDef {
            id: "x".into(),
            name: String::new(),
            decay_per_hour: 1.0,
            start: 80.0,
            urgency: vec![(10.0, 1.0), (50.0, 0.2), (100.0, 0.0)],
        };
        assert_eq!(need.urgency_at(10.0), 1.0);
        assert_eq!(need.urgency_at(50.0), 0.2);
        assert_eq!(need.urgency_at(100.0), 0.0);
        assert!((need.urgency_at(30.0) - 0.6).abs() < 1e-6);
        assert!((need.urgency_at(75.0) - 0.1).abs() < 1e-6);
        // Außerhalb: nächster Stützpunkt.
        assert_eq!(need.urgency_at(0.0), 1.0);
    }

    #[test]
    fn every_repository_need_has_a_falling_curve() {
        let registry = Registry::load_dir(content_dir()).unwrap();
        assert_eq!(registry.needs.len(), 8);
        for need in registry.needs.values() {
            assert!(
                need.urgency_at(0.0) > need.urgency_at(100.0),
                "{}: kritisch muss dringlicher sein als erfüllt",
                need.id
            );
        }
    }

    /// Review #24: Nicht endliche Raten würden die analytische Fortschreibung vergiften.
    #[test]
    fn rejects_non_finite_rates() {
        for decay in [f32::NAN, f32::INFINITY] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            reg.needs.get_mut("hunger").unwrap().decay_per_hour = decay;
            assert!(
                reg.validate().is_err(),
                "Abbau {decay} muss abgelehnt werden"
            );
        }
        for rate in [f32::NAN, f32::NEG_INFINITY] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            reg.interactions
                .get_mut("bed.sleep")
                .unwrap()
                .effects
                .push(Effect::ChangeNeedOverTime("energy".into(), rate));
            assert!(reg.validate().is_err(), "Rate {rate} muss abgelehnt werden");
        }
    }

    /// Review #40: Weckschwellen müssen auf bekannte Bedürfnisse zeigen und
    /// im Wertebereich 0–100 liegen (NaN fällt dabei mit heraus).
    #[test]
    fn rejects_invalid_wake_thresholds() {
        let ok = Registry::load_dir(content_dir()).unwrap();
        assert!(!ok.interactions["bed.sleep"].wake_below.is_empty());
        assert!(ok.validate().is_ok());
        for (need_id, threshold) in [
            ("hunger", f32::NAN),
            ("hunger", -1.0),
            ("hunger", 100.5),
            ("hunger", f32::INFINITY),
            ("appetite", 15.0),
        ] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            reg.interactions
                .get_mut("bed.sleep")
                .unwrap()
                .wake_below
                .insert(need_id.into(), threshold);
            assert!(
                reg.validate().is_err(),
                "Weckschwelle {threshold} für `{need_id}` muss abgelehnt werden"
            );
        }
    }

    #[test]
    fn rejects_invalid_urgency_curves() {
        let base = || NeedDef {
            id: "x".into(),
            name: String::new(),
            decay_per_hour: 1.0,
            start: 80.0,
            urgency: vec![(0.0, 1.0), (100.0, 0.0)],
        };
        for urgency in [
            vec![(0.0, 1.0)],
            vec![(50.0, 1.0), (50.0, 0.0)],
            vec![(60.0, 1.0), (20.0, 0.0)],
            vec![(0.0, 1.5), (100.0, 0.0)],
            vec![(-5.0, 1.0), (100.0, 0.0)],
            vec![(0.0, f32::NAN), (100.0, 0.0)],
        ] {
            let mut reg = Registry::default();
            reg.insert_need(NeedDef {
                urgency: urgency.clone(),
                ..base()
            })
            .unwrap();
            assert!(reg.validate().is_err(), "{urgency:?} muss abgelehnt werden");
        }
        let mut ok = Registry::default();
        ok.insert_need(base()).unwrap();
        assert!(ok.validate().is_ok());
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
        assert_eq!(registry.roles["retiree"].age_range, (66, 88));
        let names = registry.names.as_ref().expect("names.ron fehlt");
        assert!(names.female.len() >= 30 && names.male.len() >= 30);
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

    /// Abnahme #50: `balance.ron` wird über die Registry geladen und
    /// validiert; ein negatives Startguthaben wird abgelehnt.
    #[test]
    fn loads_and_validates_balance_profile() {
        use city_core::Money;
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let money = &reg.balance.money;
        assert_eq!(money.start_balance.household, Money::from_euros(500));
        assert_eq!(money.start_balance.business, Money::from_euros(5_000));
        assert_eq!(money.start_balance.owner, Money::from_euros(10_000));
        assert_eq!(money.social_benefit.basic_need_per_member, Money(15_000));
        assert_eq!(money.wages.first_payment_week, 1);
        // Löhne bleiben in roles.ron (ganze Euro) und werden in Cent umgerechnet.
        assert_eq!(reg.roles["baker"].weekly_income(), Money(56_000));
        assert_eq!(
            reg.roles["retiree"].income,
            crate::roles::IncomeKind::Pension
        );

        reg.balance.money.start_balance.household = Money(-1);
        let err = reg.validate().unwrap_err().to_string();
        assert!(err.contains("start_balance.household"), "{err}");
    }

    /// Ein Lohn ohne Arbeitsort hätte keinen Zahler.
    #[test]
    fn rejects_wage_without_workplace() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let mut role = reg.roles["unemployed"].clone();
        role.id = "paid_idler".into();
        role.weekly_wage = 100;
        reg.insert_role(role.clone()).unwrap();
        assert!(reg.validate().is_err());
        reg.roles.get_mut("paid_idler").unwrap().income = crate::roles::IncomeKind::Pension;
        reg.validate().unwrap();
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
            income: Default::default(),
            age_range: (18, 64),
        })
        .unwrap();
        assert!(reg.validate().is_err());

        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let mut role = reg.roles["retiree"].clone();
        role.id = "too_old".into();
        role.age_range = (90, 120);
        reg.insert_role(role).unwrap();
        assert!(reg.validate().is_err());
    }

    #[test]
    fn loads_repository_content_with_all_mvp_objects() {
        let registry = Registry::load_dir(content_dir()).expect("Content muss gültig sein");
        assert!(registry.needs.contains_key("hunger"));
        let expected_objects = [
            "bed",
            "toilet",
            "shower",
            "stove",
            "faucet",
            "sofa",
            "tv",
            "bakery_counter",
            "bakery_oven",
            "kiosk_counter",
            "outside_workplace",
            "tram_stop",
        ];
        for id in expected_objects {
            assert!(
                registry.objects.contains_key(id),
                "erwarteter Objekttyp `{id}` fehlt"
            );
        }
        let bakery_counter = &registry.objects["bakery_counter"];
        assert!(bakery_counter.slot("staff").is_some());
        assert!(bakery_counter.slot("customer").is_some());
    }

    #[test]
    fn rejects_unknown_interaction_id_on_object() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        reg.insert_object(ObjectType {
            id: "broken_ref_obj".into(),
            name: String::new(),
            model: String::new(),
            state: BTreeMap::new(),
            wear: Default::default(),
            slots: vec![Slot {
                id: "use".into(),
                offset: (0.0, 0.0, 0.0),
                facing: 0.0,
                pose: Default::default(),
                binding: Default::default(),
            }],
            interactions: vec!["does.not.exist".into()],
            price: 0,
        })
        .unwrap();
        let err = reg.validate().unwrap_err();
        assert!(matches!(
            err,
            ContentError::Invalid { ref id, ref reason }
                if id == "broken_ref_obj" && reason.contains("does.not.exist")
        ));
    }

    #[test]
    fn rejects_missing_slot_required_by_interaction() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        reg.insert_interaction(Interaction {
            id: "custom.needs_special_slot".into(),
            name: String::new(),
            tags: vec![],
            actors: vec![Actor {
                slot: "missing_slot".into(),
                animation: String::new(),
            }],
            conditions: vec![],
            duration: DurationSpec::Fixed(GameDuration::Minutes(5)),
            modes: vec![crate::objects::ExecutionMode::Npc],
            interruptible: crate::objects::Interruptibility::Always,
            effects: vec![],
            advertises: BTreeMap::new(),
            ends_before_work: false,
            wake_below: BTreeMap::new(),
        })
        .unwrap();
        reg.insert_object(ObjectType {
            id: "slotless_obj".into(),
            name: String::new(),
            model: String::new(),
            state: BTreeMap::new(),
            wear: Default::default(),
            slots: vec![],
            interactions: vec!["custom.needs_special_slot".into()],
            price: 0,
        })
        .unwrap();
        let err = reg.validate().unwrap_err();
        assert!(matches!(
            err,
            ContentError::Invalid { ref id, ref reason }
                if id == "slotless_obj" && reason.contains("missing_slot")
        ));
    }

    #[test]
    fn rejects_interaction_without_actors_and_invalid_set_condition() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        reg.insert_interaction(Interaction {
            id: "bad.no_actors".into(),
            name: String::new(),
            tags: vec![],
            actors: vec![],
            conditions: vec![],
            duration: DurationSpec::Fixed(GameDuration::Minutes(5)),
            modes: vec![crate::objects::ExecutionMode::Npc],
            interruptible: crate::objects::Interruptibility::Always,
            effects: vec![],
            advertises: BTreeMap::new(),
            ends_before_work: false,
            wake_below: BTreeMap::new(),
        })
        .unwrap();
        assert!(reg.validate().is_err());

        let mut reg2 = Registry::load_dir(content_dir()).unwrap();
        reg2.insert_interaction(Interaction {
            id: "bad.condition_range".into(),
            name: String::new(),
            tags: vec![],
            actors: vec![Actor {
                slot: "use".into(),
                animation: String::new(),
            }],
            conditions: vec![],
            duration: DurationSpec::Fixed(GameDuration::Minutes(5)),
            modes: vec![crate::objects::ExecutionMode::Npc],
            interruptible: crate::objects::Interruptibility::Always,
            effects: vec![Effect::SetCondition {
                min: 90,
                max: 50,
                by_quality: true,
            }],
            advertises: BTreeMap::new(),
            ends_before_work: false,
            wake_below: BTreeMap::new(),
        })
        .unwrap();
        assert!(reg2.validate().is_err());
    }

    /// Ein Geldtransfer im Vertrag braucht einen positiven Betrag und zwei
    /// verschiedene Parteien, von denen höchstens eine die Außenwelt ist; eine
    /// Geldbedingung darf nicht negativ sein.
    #[test]
    fn rejects_invalid_money_transfer() {
        use city_core::{FlowCategory, Money};
        let transfer = |min: i64, from: MoneyParty, to: MoneyParty, amount: i64| Interaction {
            id: "test.pay".into(),
            name: String::new(),
            tags: vec![],
            actors: vec![Actor {
                slot: "use".into(),
                animation: String::new(),
            }],
            conditions: vec![Condition::MoneyAtLeast(Money(min))],
            duration: DurationSpec::Fixed(GameDuration::Minutes(5)),
            modes: vec![crate::objects::ExecutionMode::Npc],
            interruptible: crate::objects::Interruptibility::Always,
            effects: vec![Effect::TransferMoney {
                from,
                to,
                amount: Money(amount),
            }],
            advertises: BTreeMap::new(),
            ends_before_work: false,
            wake_below: BTreeMap::new(),
        };
        let household = MoneyParty::ActorHousehold;
        let business = MoneyParty::ObjectBusiness;
        let pension = MoneyParty::OutsideWorld(FlowCategory::Pension);
        let utilities = MoneyParty::OutsideWorld(FlowCategory::Utilities);
        for (min, from, to, amount, ok) in [
            (250, household, business, 250, true),
            (0, household, business, 250, true),
            (250, household, business, 0, false),
            (250, household, business, -5, false),
            (250, household, household, 250, false),
            // Außenwelt an Außenwelt, auch zwischen verschiedenen Kategorien.
            (0, pension, utilities, 250, false),
            (0, pension, household, 250, true),
            // Negative Geldbedingung bei sonst gültigem Transfer.
            (-1, household, business, 250, false),
        ] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            reg.insert_interaction(transfer(min, from, to, amount))
                .unwrap();
            assert_eq!(
                reg.validate().is_ok(),
                ok,
                "ab {min}: {amount} von {from:?} an {to:?}"
            );
        }
    }

    /// Möblierung und Haushalte der Viertel verweisen nur auf bekannte
    /// Objekttypen und Rollen.
    #[test]
    fn rejects_unknown_object_type_and_role_in_district() {
        let reg = Registry::load_dir(content_dir()).unwrap();
        let mut def = reg.district("mini").unwrap().clone();
        def.id = "mini_copy".into();

        let mut objects = Registry::load_dir(content_dir()).unwrap();
        let mut bad = def.clone();
        bad.outdoor[0]
            .objects
            .push(crate::district::PlacedObjectDef {
                id: "ghost_obj".into(),
                object_type: "does_not_exist".into(),
            });
        objects.insert_district(bad).unwrap();
        let err = objects.validate().unwrap_err();
        assert!(matches!(
            err,
            ContentError::Invalid { ref id, ref reason }
                if id == "ghost_obj" && reason.contains("does_not_exist")
        ));

        let mut roles = Registry::load_dir(content_dir()).unwrap();
        let mut bad = def;
        let unit = bad
            .buildings
            .iter_mut()
            .flat_map(|b| &mut b.units)
            .find(|u| matches!(u.occupancy, Some(Occupancy::Household { .. })))
            .unwrap();
        let unit_id = unit.id.clone();
        unit.occupancy = Some(Occupancy::Household {
            members: vec!["astronaut".into()],
        });
        roles.insert_district(bad).unwrap();
        let err = roles.validate().unwrap_err();
        assert!(matches!(
            err,
            ContentError::Invalid { ref id, ref reason }
                if *id == unit_id && reason.contains("astronaut")
        ));
    }
}
