use crate::balance::{BalanceDef, BalanceProfile, MAX_WEEKLY_RENT, cold_rent};
use crate::business::{BusinessDef, BusinessesFile, check_businesses};
use crate::decor::{DecorSet, check_decor};
use crate::defs::{NeedDef, NeedsFile};
use crate::district::{AccessRule, DistrictDef, DistrictLayout, Occupancy, UnitDef, UnitKind};
use crate::goods::{GoodsDef, GoodsFile, check_goods};
use crate::names::NameLists;
use crate::objects::{
    Footprint, Interaction, InteractionsFile, ObjectType, ObjectsFile, StateValue, WearProfile,
};
use crate::roles::{RoleDef, RolesFile};
use crate::scenario::ObjectOverride;
use crate::status::{StatusEffectDef, StatusEffectsFile, check_status_effects};
use crate::tasks::{HouseholdKind, TaskDef, TasksFile, check_tasks};
use crate::validator::{Issues, Rule, ValidationRules, district_scope};
use city_core::rules::{Condition, Effect, MoneyParty};
use city_core::{Money, PlaceId};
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
    /// Warentypen (`goods.ron`, optional; Issue #49).
    pub goods: BTreeMap<String, GoodsDef>,
    /// Betriebstypen (`businesses.ron`, optional; Issue #51). Ladeneinheiten
    /// verweisen mit `UnitDef::business` darauf.
    pub businesses: BTreeMap<String, BusinessDef>,
    /// Zusammengesetzte Tasks (`tasks.ron`, optional). Jede Interaktion ist
    /// zusätzlich ein impliziter Task mit einem Schritt (Notiz 0021).
    pub tasks: BTreeMap<String, TaskDef>,
    /// Status-Effekte (`status_effects.ron`, optional; Issue #57).
    pub status_effects: BTreeMap<String, StatusEffectDef>,
    /// Namenslisten (`names.ron`), optional wie Objekte und Interaktionen.
    pub names: Option<NameLists>,
    /// Balancing-Profil (`balance.ron`); fehlt die Datei, gelten die
    /// Standardwerte von [`BalanceDef`].
    pub balance: BalanceDef,
    /// Abweichungen davon nach Namen (`balance_<name>.ron`, Notiz 0099). Sie gelten erst, wenn
    /// ein Szenario eine wählt.
    pub balance_profiles: BTreeMap<String, BalanceProfile>,
    /// Regeln des Content-Validators (`validation.ron`, optional; Notiz 0020).
    pub validation: Option<ValidationRules>,
    /// Kulisse (`decor/`, optional; Notiz 0075): nur Ansicht, Kollider und Navigation.
    pub decor: DecorSet,
    districts: BTreeMap<String, DistrictDef>,
    district_layouts: BTreeMap<String, DistrictLayout>,
    next_place_id: u32,
}

impl Registry {
    /// Lädt alle bekannten Content-Dateien aus `root` (üblicherweise `content/`)
    /// und bricht beim ersten Befund ab (Laden oder [`Self::validate`]).
    pub fn load_dir(root: impl AsRef<Path>) -> Result<Self, ContentError> {
        let mut issues = Issues::default();
        let registry = Self::load_dir_collecting(root.as_ref(), &mut issues);
        issues.into_result()?;
        registry.validate()?;
        Ok(registry)
    }

    /// Lädt so viel wie möglich und meldet alle Ladefehler in `issues`
    /// (Validator, Notiz 0020). Fehlerhafte Viertel werden trotzdem
    /// aufgenommen, damit die übrigen Regeln sie prüfen können.
    pub(crate) fn load_dir_collecting(root: &Path, issues: &mut Issues) -> Self {
        let mut registry = Registry::default();
        if let Some(needs) = read_collecting::<NeedsFile>(root, "needs.ron", true, issues) {
            for need in needs.needs {
                issues.check(Rule::Schema, "needs.ron", registry.insert_need(need));
            }
        }
        if let Some(roles) = read_collecting::<RolesFile>(root, "roles.ron", true, issues) {
            for role in roles.roles {
                issues.check(Rule::Schema, "roles.ron", registry.insert_role(role));
            }
        }
        if let Some(file) =
            read_collecting::<InteractionsFile>(root, "interactions.ron", false, issues)
        {
            for interaction in file.interactions {
                issues.check(
                    Rule::Schema,
                    "interactions.ron",
                    registry.insert_interaction(interaction),
                );
            }
        }
        if let Some(file) = read_collecting::<ObjectsFile>(root, "objects.ron", false, issues) {
            for object in file.objects {
                issues.check(Rule::Schema, "objects.ron", registry.insert_object(object));
            }
        }
        if let Some(file) = read_collecting::<GoodsFile>(root, "goods.ron", false, issues) {
            for good in file.goods {
                issues.check(Rule::Schema, "goods.ron", registry.insert_good(good));
            }
        }
        if let Some(file) = read_collecting::<BusinessesFile>(root, "businesses.ron", false, issues)
        {
            for business in file.businesses {
                issues.check(
                    Rule::Schema,
                    "businesses.ron",
                    registry.insert_business(business),
                );
            }
        }
        if let Some(file) = read_collecting::<TasksFile>(root, "tasks.ron", false, issues) {
            for task in file.tasks {
                issues.check(Rule::Schema, "tasks.ron", registry.insert_task(task));
            }
        }
        if let Some(file) =
            read_collecting::<StatusEffectsFile>(root, "status_effects.ron", false, issues)
        {
            for effect in file.effects {
                issues.check(
                    Rule::Schema,
                    "status_effects.ron",
                    registry.insert_status_effect(effect),
                );
            }
        }
        registry.names = read_collecting(root, "names.ron", false, issues);
        registry.validation = read_collecting(root, "validation.ron", false, issues);
        if let Some(balance) = read_collecting(root, "balance.ron", false, issues) {
            registry.balance = balance;
        }
        match sorted_ron_files(root) {
            Ok(paths) => {
                for path in paths {
                    let Some(name) = (path.file_stem().and_then(|s| s.to_str()))
                        .and_then(|stem| stem.strip_prefix("balance_"))
                    else {
                        continue;
                    };
                    match read_ron(&path) {
                        Ok(profile) => {
                            registry.balance_profiles.insert(name.to_owned(), profile);
                        }
                        Err(error) => issues.push(Rule::Load, &display_path(root, &path), error),
                    }
                }
            }
            Err(error) => issues.push(Rule::Load, "balance_*.ron", error),
        }
        let districts_dir = root.join("districts");
        if districts_dir.is_dir() {
            match sorted_ron_files(&districts_dir) {
                Ok(paths) => {
                    for path in paths {
                        match read_ron::<DistrictDef>(&path) {
                            Ok(district) => registry.insert_district_collecting(district, issues),
                            Err(error) => {
                                issues.push(Rule::Load, &display_path(root, &path), error)
                            }
                        }
                    }
                }
                Err(error) => issues.push(Rule::Load, "districts", error),
            }
        }
        registry.decor = DecorSet::load(root, issues);
        registry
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

    pub fn insert_good(&mut self, good: GoodsDef) -> Result<(), ContentError> {
        if self.goods.contains_key(&good.id) {
            return Err(ContentError::DuplicateId {
                kind: "goods",
                id: good.id,
            });
        }
        self.goods.insert(good.id.clone(), good.with_deposit_tag());
        Ok(())
    }

    pub fn insert_business(&mut self, business: BusinessDef) -> Result<(), ContentError> {
        if self.businesses.contains_key(&business.id) {
            return Err(ContentError::DuplicateId {
                kind: "businesses",
                id: business.id,
            });
        }
        self.businesses.insert(business.id.clone(), business);
        Ok(())
    }

    pub fn insert_task(&mut self, task: TaskDef) -> Result<(), ContentError> {
        if self.tasks.contains_key(&task.id) {
            return Err(ContentError::DuplicateId {
                kind: "tasks",
                id: task.id,
            });
        }
        self.tasks.insert(task.id.clone(), task);
        Ok(())
    }

    pub fn insert_status_effect(&mut self, effect: StatusEffectDef) -> Result<(), ContentError> {
        if self.status_effects.contains_key(&effect.id) {
            return Err(ContentError::DuplicateId {
                kind: "status_effects",
                id: effect.id,
            });
        }
        self.status_effects.insert(effect.id.clone(), effect);
        Ok(())
    }

    /// Lädt Tasks im Format von `tasks.ron` aus einem RON-String (z. B. für
    /// Tests). Geprüft wird erst mit [`Self::validate`].
    pub fn load_tasks_str(&mut self, ron_str: &str) -> Result<(), ContentError> {
        let file: TasksFile = ron::from_str(ron_str).map_err(|source| ContentError::Ron {
            path: PathBuf::from("<inline>"),
            source: Box::new(source),
        })?;
        for task in file.tasks {
            self.insert_task(task)?;
        }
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

    /// Wie [`Self::insert_district`], meldet aber alle Befunde in `issues` und
    /// nimmt das Viertel auch mit Strukturfehlern auf (nur für den Validator).
    pub(crate) fn insert_district_collecting(
        &mut self,
        district: DistrictDef,
        issues: &mut Issues,
    ) {
        let scope = district_scope(&district.id);
        if self.districts.contains_key(&district.id) {
            issues.push(
                Rule::Schema,
                &scope,
                ContentError::DuplicateId {
                    kind: "districts",
                    id: district.id,
                },
            );
            return;
        }
        let layout = DistrictLayout::compile_checked(&district, self.next_place_id, issues);
        let count = u32::try_from(layout.place_count()).unwrap_or(u32::MAX);
        let Some(next) = self.next_place_id.checked_add(count) else {
            issues.push(
                Rule::Schema,
                &scope,
                ContentError::Invalid {
                    id: district.id.clone(),
                    reason: "PlaceId-Bereich in Registry erschöpft".into(),
                },
            );
            return;
        };
        self.next_place_id = next;
        let id = district.id.clone();
        self.districts.insert(id.clone(), district);
        self.district_layouts.insert(id, layout);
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

    /// Überschreibt den Startzustand des platzierten Objekts `object_id` im
    /// Viertel `district_id` (Szenario, Issue #54, #61 Q34): gesetzte Werte
    /// ersetzen die des Viertels, fehlende bleiben. Ändert Definition und
    /// kompiliertes Layout, damit das Viertel selbst und spätere Kopien
    /// ([`Self::copy_district`]) den Wert sehen. Wertebereiche prüft
    /// [`Self::validate`] (Ladeprüfung Regel 5).
    pub fn override_placed_object(
        &mut self,
        district_id: &str,
        object_id: &str,
        change: &ObjectOverride,
    ) -> Result<(), ContentError> {
        let unknown = |reason: &str| ContentError::Invalid {
            id: object_id.to_owned(),
            reason: format!("{reason} `{district_id}`"),
        };
        let district = self
            .districts
            .get_mut(district_id)
            .ok_or_else(|| unknown("unbekanntes Viertel"))?;
        let def = district
            .buildings
            .iter_mut()
            .flat_map(|b| &mut b.units)
            .flat_map(|u| &mut u.rooms)
            .flat_map(|r| &mut r.objects)
            .chain(district.outdoor.iter_mut().flat_map(|z| &mut z.objects))
            .chain(
                district
                    .outside_world
                    .iter_mut()
                    .flat_map(|p| &mut p.objects),
            )
            .find(|o| o.id == object_id)
            .ok_or_else(|| unknown("unbekanntes Objekt im Viertel"))?;
        if change.condition.is_some() {
            def.condition = change.condition;
        }
        if change.broken.is_some() {
            def.broken = change.broken;
        }
        if let Some(placed) = self
            .district_layouts
            .get_mut(district_id)
            .and_then(|l| l.placed_object_mut(object_id))
        {
            if change.condition.is_some() {
                placed.condition = change.condition;
            }
            if change.broken.is_some() {
                placed.broken = change.broken;
            }
        }
        Ok(())
    }

    /// Einheit `unit_id` im Viertel `district_id` zum Ändern (Szenario-
    /// Überschreibungen, Issue #52).
    pub(crate) fn unit_mut(&mut self, district_id: &str, unit_id: &str) -> Option<&mut UnitDef> {
        self.districts
            .get_mut(district_id)?
            .buildings
            .iter_mut()
            .flat_map(|b| &mut b.units)
            .find(|u| u.id == unit_id)
    }

    /// Nimmt allen Einheiten des Viertels `district_id` den Betriebsverweis
    /// (nur für Tests einzelner Content-Regeln, Issue #51).
    #[cfg(test)]
    pub(crate) fn strip_unit_businesses_for_test(&mut self, district_id: &str) {
        if let Some(district) = self.districts.get_mut(district_id) {
            for unit in district.buildings.iter_mut().flat_map(|b| &mut b.units) {
                unit.business = None;
            }
        }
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
            if let Some(decor) = self.decor.districts.get(district_id).cloned() {
                self.decor
                    .districts
                    .insert(ids[ids.len() - 1].clone(), decor);
            }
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

    /// Grundlegende Validierung: liefert den ersten Befund von
    /// [`Self::check`] als Fehler. Alle Befunde und die weiteren Regeln
    /// liefert [`crate::validate_registry`].
    pub fn validate(&self) -> Result<(), ContentError> {
        let mut issues = Issues::default();
        self.check(&mut issues);
        issues.into_result()
    }

    /// Gemeinsame Prüfungen von [`Self::validate`] und Validator; meldet alle
    /// Befunde mit ihrer Regel.
    pub(crate) fn check(&self, issues: &mut Issues) {
        for need in self.needs.values() {
            let invalid = |reason: String| ContentError::Invalid {
                id: need.id.clone(),
                reason,
            };
            if !(0.0..=100.0).contains(&need.start) {
                issues.push(
                    Rule::Schema,
                    "needs.ron",
                    invalid(format!("Startwert {} liegt nicht in 0–100", need.start)),
                );
            }
            if !need.decay_per_hour.is_finite() || need.decay_per_hour < 0.0 {
                issues.push(
                    Rule::Schema,
                    "needs.ron",
                    invalid(format!(
                        "Abbau {} pro Stunde ist negativ oder nicht endlich",
                        need.decay_per_hour
                    )),
                );
            }
            issues.check(Rule::Schema, "needs.ron", validate_urgency_curve(need));
        }
        for role in self.roles.values() {
            issues.check(Rule::Schema, "roles.ron", role.validate());
        }
        // Alle Befunde von `balance.ron` (Notiz 0020).
        let found = self.balance.findings();
        // Ein Profil prüft auch, wer es nicht nutzt. Was schon `balance.ron` falsch hat, steht
        // dort.
        for (name, profile) in self.balance_profiles.iter().filter(|_| found.is_empty()) {
            let mut balance = self.balance.clone();
            profile.apply(&mut balance);
            for error in balance.findings() {
                issues.push(Rule::Schema, &format!("balance_{name}.ron"), error);
            }
        }
        for error in found {
            issues.push(Rule::Schema, "balance.ron", error);
        }

        const INTERACTIONS: &str = "interactions.ron";
        for interaction in self.interactions.values() {
            let invalid = |reason: String| ContentError::Invalid {
                id: interaction.id.clone(),
                reason,
            };
            let min_ticks = interaction.duration.min_ticks();
            let max_ticks = interaction.duration.max_ticks();
            if min_ticks == 0 || min_ticks > max_ticks {
                issues.push(
                    Rule::Schema,
                    INTERACTIONS,
                    invalid(format!(
                        "ungültige Dauer ({min_ticks}..={max_ticks} Ticks; erwartet > 0 und min <= max)"
                    )),
                );
            }
            if interaction.actors.is_empty() {
                issues.push(
                    Rule::Slots,
                    INTERACTIONS,
                    invalid("Interaktion muss mindestens einen Akteur-Slot definieren".into()),
                );
            }
            check_or_slots(interaction, &mut |reason| {
                issues.push(Rule::Slots, INTERACTIONS, invalid(reason));
            });
            if interaction.modes.is_empty() {
                issues.push(
                    Rule::Schema,
                    INTERACTIONS,
                    invalid("Interaktion muss mindestens einen Ausführungsmodus erlauben".into()),
                );
            }
            for condition in &interaction.conditions {
                if let Condition::MoneyAtLeast(min) = condition
                    && min.is_negative()
                {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!("MoneyAtLeast mit negativem Betrag {min}")),
                    );
                }
            }
            for effect in &interaction.effects {
                if let Effect::ChangeNeedOverTime(need_id, rate) = effect
                    && !rate.is_finite()
                {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!("nicht endliche Rate {rate} für `{need_id}`")),
                    );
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
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!(
                            "ungültiger Geldtransfer {amount} von {from:?} an {to:?} \
                             (Betrag muss positiv sein, Parteien verschieden, höchstens \
                             eine davon Außenwelt)"
                        )),
                    );
                }
                if let Effect::SetCondition { min, max, .. } = effect
                    && (min > max || *max > 100)
                {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!(
                            "ungültiger SetCondition-Bereich ({min}..={max}; erwartet min <= max <= 100)"
                        )),
                    );
                }
            }
            let wakes = interaction.wake_below.iter();
            for (need_id, threshold) in wakes.chain(&interaction.autopilot_wakes_below) {
                if !(0.0..=100.0).contains(threshold) {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!(
                            "Weckschwelle {threshold} für `{need_id}` liegt nicht in 0–100"
                        )),
                    );
                }
                if !self.needs.is_empty() && !self.needs.contains_key(need_id) {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(format!("unbekanntes Bedürfnis `{need_id}` als Weckreiz")),
                    );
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
                        issues.push(
                            Rule::References,
                            INTERACTIONS,
                            invalid(format!("unbekanntes Bedürfnis `{need_id}` in Effekt")),
                        );
                    }
                }
            }
        }

        check_goods(self, issues);
        crate::items::check_items(self, issues);
        check_businesses(self, issues);
        crate::balance::check_pastime(self, issues);
        crate::balance::check_estate(self, issues);
        crate::balance::check_letting(self, issues);
        check_tasks(self, issues);
        crate::maintenance::check_maintenance(self, issues);
        check_status_effects(self, issues);
        self.check_district_references(issues);
        check_decor(self, issues);
        self.check_households(issues);
        self.check_area_rents(issues);
        if let Some(names) = &self.names {
            issues.check(Rule::Schema, "names.ron", names.validate());
        }

        const OBJECTS: &str = "objects.ron";
        for object in self.objects.values() {
            issues.check(Rule::Schema, OBJECTS, check_heating_state(object));
            if let Some(Err(reason)) = object.footprint.as_ref().map(Footprint::check) {
                issues.push(
                    Rule::Schema,
                    OBJECTS,
                    ContentError::Invalid {
                        id: object.id.clone(),
                        reason,
                    },
                );
            }
            for error in wear_findings(&object.id, &object.wear) {
                issues.push(Rule::Schema, OBJECTS, error);
            }
            let mut slot_ids = BTreeSet::new();
            for slot in &object.slots {
                if !slot_ids.insert(slot.id.as_str()) {
                    issues.push(
                        Rule::Slots,
                        OBJECTS,
                        ContentError::DuplicateId {
                            kind: "slot",
                            id: format!("{}.{}", object.id, slot.id),
                        },
                    );
                }
            }
            for interaction_id in &object.interactions {
                let Some(interaction) = self.interactions.get(interaction_id) else {
                    issues.push(
                        Rule::References,
                        OBJECTS,
                        ContentError::Invalid {
                            id: object.id.clone(),
                            reason: format!("unbekannte Interaktions-ID `{interaction_id}`"),
                        },
                    );
                    continue;
                };
                for actor in &interaction.actors {
                    let binding = object.slot(&actor.slot).map(|s| s.binding);
                    for slot in actor.slots() {
                        let reason = match object.slot(slot) {
                            None => format!(
                                "fehlender Slot `{slot}` für Interaktion `{}`",
                                interaction.id
                            ),
                            Some(s) if binding.is_some_and(|b| b != s.binding) => format!(
                                "Ausweich-Slot `{slot}` für Interaktion `{}` hat eine andere \
                                 Bindung als `{}`",
                                interaction.id, actor.slot
                            ),
                            Some(_) => continue,
                        };
                        issues.push(
                            Rule::Slots,
                            OBJECTS,
                            ContentError::Invalid {
                                id: object.id.clone(),
                                reason,
                            },
                        );
                    }
                }
            }
        }
    }
}

/// Ausweich-Slots ([`crate::Actor::or_slots`]): nur bei genau einem Akteur, ohne
/// Wiederholung.
fn check_or_slots(interaction: &Interaction, push: &mut dyn FnMut(String)) {
    let actors = &interaction.actors;
    if actors.len() != 1 && actors.iter().any(|a| !a.or_slots.is_empty()) {
        push("`or_slots` nur bei genau einem Akteur".into());
    }
    for actor in actors {
        let mut seen = BTreeSet::new();
        for slot in actor.slots() {
            if !seen.insert(slot) {
                push(format!("Slot `{slot}` steht mehrfach beim selben Akteur"));
            }
        }
    }
}

/// Objekt-Tag einer Heizquelle (Raumklima 2.7, Validator-Regel 4).
pub const HEATING_TAG: &str = "heating";

/// Objekt-Tag eines Außenbereichs (Issue #79): höchstens eines je Außenzone,
/// nur in Zonen mit Zugang `Public`; geprüft im `validator`.
pub const PUBLIC_OUTDOOR_TAG: &str = "public_outdoor";

/// Eine Heizquelle (Objekt-Tag [`HEATING_TAG`]) braucht die Zustandsfelder
/// `on` (`Bool`) und `target_temp` (`Float`, 5–30 °C); das Raumklima liest
/// sie (Notiz 0023).
fn check_heating_state(object: &ObjectType) -> Result<(), ContentError> {
    if !object.tags.iter().any(|t| t == HEATING_TAG) {
        return Ok(());
    }
    let invalid = |reason: &str| ContentError::Invalid {
        id: object.id.clone(),
        reason: reason.to_owned(),
    };
    if !matches!(object.state.get("on"), Some(StateValue::Bool(_))) {
        return Err(invalid("Heizquelle ohne Zustandsfeld `on: Bool(..)`"));
    }
    match object.state.get("target_temp") {
        Some(StateValue::Float(t)) if t.is_finite() && (5.0..=30.0).contains(t) => Ok(()),
        _ => Err(invalid(
            "Heizquelle braucht `target_temp: Float(..)` zwischen 5 und 30 °C",
        )),
    }
}

/// Verschleißprofil (Issue #54, Ladeprüfung Regel 1): `per_use` und
/// `per_day` endlich und nicht negativ, `failure_below` höchstens 100; bei
/// einer Ausfallschwelle ist `failure_scale` ganzzahlig und mindestens 1
/// (der Ausfallwurf rechnet ganzzahlig in ppm).
fn wear_findings(object_id: &str, wear: &WearProfile) -> Vec<ContentError> {
    let invalid = |reason: String| ContentError::Invalid {
        id: object_id.to_owned(),
        reason,
    };
    let mut out = Vec::new();
    for (field, value) in [("per_use", wear.per_use), ("per_day", wear.per_day)] {
        if !value.is_finite() || value < 0.0 {
            out.push(invalid(format!(
                "Verschleiß `{field}` {value} ist negativ oder nicht endlich"
            )));
        }
    }
    if wear.failure_below > 100 {
        out.push(invalid(format!(
            "Ausfallschwelle `failure_below` {} liegt über 100",
            wear.failure_below
        )));
    }
    let scale = wear.failure_scale;
    if wear.failure_below > 0 && !(scale.is_finite() && scale >= 1.0 && scale.fract() == 0.0) {
        out.push(invalid(format!(
            "`failure_scale` {scale} muss bei einer Ausfallschwelle ganzzahlig und mindestens 1 sein"
        )));
    }
    out
}

impl Registry {
    /// Querverweise der Viertel: Objekttypen der Möblierung (Regel 6) und
    /// Rollen der Haushalte (Regel 7) müssen existieren (geprüft, sobald
    /// Objekte bzw. Rollen geladen sind).
    fn check_district_references(&self, issues: &mut Issues) {
        for (district_id, layout) in &self.district_layouts {
            let scope = district_scope(district_id);
            if !self.objects.is_empty() {
                for obj in layout.placed_objects() {
                    if let Some(ty) = self.objects.get(&obj.object_type) {
                        let repairable = self.balance.maintenance.repairs.contains_key(&ty.id);
                        for error in start_state_findings(obj, ty, repairable) {
                            issues.push(Rule::Schema, &scope, error);
                        }
                    }
                    if !self.objects.contains_key(&obj.object_type) {
                        issues.push(
                            Rule::ObjectTypes,
                            &scope,
                            ContentError::Invalid {
                                id: obj.key.clone(),
                                reason: format!(
                                    "unbekannter Objekttyp `{}` in Viertel `{district_id}`",
                                    obj.object_type
                                ),
                            },
                        );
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
                let Some(Occupancy::Household { members }) = &unit.occupancy else {
                    continue;
                };
                for unknown in members.iter().filter(|m| !self.roles.contains_key(*m)) {
                    issues.push(
                        Rule::References,
                        &scope,
                        ContentError::Invalid {
                            id: unit.id.clone(),
                            reason: format!("unbekannte Rolle `{unknown}` im Haushalt"),
                        },
                    );
                }
            }
        }
    }
}

/// Startzustand eines platzierten Objekts (Issue #54, Ladeprüfung Regel 5):
/// `condition` liegt in 0–100; `broken` nur bei Typen, deren `state` ein
/// Bool `broken` führt; `broken: Some(true)` nur bei Typen, die der Betrieb
/// reparieren kann (`repairable`: Eintrag in `maintenance.repairs`), sonst
/// bliebe der Startdefekt für immer offen.
fn start_state_findings(
    obj: &crate::district::PlacedObject,
    ty: &ObjectType,
    repairable: bool,
) -> Vec<ContentError> {
    let invalid = |reason: String| ContentError::Invalid {
        id: obj.key.clone(),
        reason,
    };
    let mut out = Vec::new();
    if let Some(condition) = obj.condition
        && condition > 100
    {
        out.push(invalid(format!(
            "Startzustand `condition` {condition} liegt nicht in 0–100"
        )));
    }
    if obj.broken.is_some() && !matches!(ty.state.get("broken"), Some(StateValue::Bool(_))) {
        out.push(invalid(format!(
            "`broken` gesetzt, aber Objekttyp `{}` führt kein Zustandsfeld `broken: Bool(..)`",
            ty.id
        )));
    } else if obj.broken == Some(true) && !repairable {
        out.push(invalid(format!(
            "ab Start kaputt, aber Objekttyp `{}` hat keinen Eintrag in `maintenance.repairs`",
            ty.id
        )));
    }
    out
}

impl Registry {
    /// Kaltmiete und Nebenkosten aus der Fläche liegen je Wohnung höchstens bei
    /// [`MAX_WEEKLY_RENT`] (Issue #55). Eine eigene Kaltmiete (`UnitDef::rent`)
    /// prüft schon das Viertel.
    fn check_area_rents(&self, issues: &mut Issues) {
        let rent = &self.balance.rent;
        for (district_id, def) in &self.districts {
            let units = def.buildings.iter().flat_map(|b| &b.units);
            for unit in units.filter(|u| u.kind == UnitKind::Apartment) {
                let cells = unit.floor_cells();
                let cold = unit.rent.is_none().then_some(rent.cold_cents_per_sqm);
                let amounts = [
                    ("Kaltmiete", cold),
                    ("Nebenkosten", Some(rent.utilities_cents_per_sqm)),
                ];
                for (what, price) in amounts {
                    let amount = price.map_or(Money::ZERO, |p| cold_rent(cells, p));
                    if amount > MAX_WEEKLY_RENT {
                        issues.push(
                            Rule::Schema,
                            &district_scope(district_id),
                            ContentError::Invalid {
                                id: unit.id.clone(),
                                reason: format!(
                                    "{what} {amount} aus der Fläche liegt über {MAX_WEEKLY_RENT}"
                                ),
                            },
                        );
                    }
                }
            }
        }
    }

    /// Haushalt, Notunterkunft und Startwerte (Issue #52, Entwurf 2.8):
    /// höchstens ein Task je Haushaltsaufgabe; `HomelessOrLacking` mit nicht
    /// leerem `stay` und Bedürfnissen, deren Tags Objekttypen tragen;
    /// Startwerte nur bei NPC-Haushalten, nicht negativ; ausdrücklicher
    /// Startvorrat nur in Wohnungen mit Vorratsplatz (`food_store`).
    fn check_households(&self, issues: &mut Issues) {
        const TASKS: &str = "tasks.ron";
        let mut by_kind: BTreeMap<HouseholdKind, &str> = BTreeMap::new();
        for task in self.tasks.values() {
            let Some(kind) = task.household else {
                continue;
            };
            if let Some(first) = by_kind.insert(kind, &task.id) {
                issues.push(
                    Rule::References,
                    TASKS,
                    ContentError::Invalid {
                        id: task.id.clone(),
                        reason: format!(
                            "zweiter Task für die Haushaltsaufgabe {kind:?} (schon `{first}`)"
                        ),
                    },
                );
            }
        }

        let object_tag = |tag: &str| {
            self.objects.is_empty()
                || self
                    .objects
                    .values()
                    .any(|o| o.tags.iter().any(|t| t == tag))
        };
        for (district_id, def) in &self.districts {
            let scope = district_scope(district_id);
            let rooms = def
                .buildings
                .iter()
                .flat_map(|b| &b.units)
                .flat_map(|u| u.rooms.iter().map(|r| (r.id.as_str(), &r.access)));
            let outdoor = def.outdoor.iter().map(|z| (z.id.as_str(), &z.access));
            let abstract_places = def.outside_world.iter().map(|p| (p.id.as_str(), &p.access));
            for (place, access) in rooms.chain(outdoor).chain(abstract_places) {
                let AccessRule::HomelessOrLacking { stay, pass } = access else {
                    continue;
                };
                let invalid = |reason: String| ContentError::Invalid {
                    id: place.to_owned(),
                    reason,
                };
                if stay.is_empty() {
                    issues.push(
                        Rule::Schema,
                        &scope,
                        invalid("HomelessOrLacking ohne Bedürfnis in `stay`".into()),
                    );
                }
                for need in stay.iter().chain(pass) {
                    if !object_tag(&need.tag) {
                        issues.push(
                            Rule::References,
                            &scope,
                            invalid(format!(
                                "HomelessOrLacking: kein Objekttyp hat den Tag `{}`",
                                need.tag
                            )),
                        );
                    }
                }
            }

            for unit in def.buildings.iter().flat_map(|b| &b.units) {
                if unit.start.is_default() {
                    continue;
                }
                let invalid = |reason: String| ContentError::Invalid {
                    id: unit.id.clone(),
                    reason,
                };
                if !matches!(unit.occupancy, Some(Occupancy::Household { .. })) {
                    issues.push(
                        Rule::Schema,
                        &scope,
                        invalid("Startwerte (`start`) nur bei einem NPC-Haushalt".into()),
                    );
                    continue;
                }
                if let Some(balance) = unit.start.balance
                    && balance.is_negative()
                {
                    issues.push(
                        Rule::Schema,
                        &scope,
                        invalid(format!("Startguthaben {balance} darf nicht negativ sein")),
                    );
                }
                // Der Balance-Standard löst die Prüfung nicht aus: Testviertel
                // haben Haushalte ohne Kühlschrank (Entwurf 2.8).
                let stocked = unit.start.pantry_per_member.is_some_and(|q| q > 0);
                let has_store = unit
                    .rooms
                    .iter()
                    .flat_map(|r| &r.objects)
                    .filter_map(|o| self.objects.get(&o.object_type))
                    .any(|o| o.tags.iter().any(|t| t == FOOD_STORE_TAG));
                if stocked && !self.objects.is_empty() && !has_store {
                    issues.push(
                        Rule::References,
                        &scope,
                        invalid(format!(
                            "Startvorrat ohne Vorratsplatz (Objekt mit Tag `{FOOD_STORE_TAG}`)"
                        )),
                    );
                }
            }
        }
    }
}

/// Objekt-Tag eines Vorratsplatzes (Kühlschrank, Issue #49/#52). Dort liegt
/// der Startvorrat eines Haushalts.
pub const FOOD_STORE_TAG: &str = "food_store";

/// Liest `root/name`. Fehlt eine optionale Datei, ist das kein Befund.
fn read_collecting<T: serde::de::DeserializeOwned>(
    root: &Path,
    name: &str,
    required: bool,
    issues: &mut Issues,
) -> Option<T> {
    let path = root.join(name);
    if !required && !path.is_file() {
        return None;
    }
    match read_ron(&path) {
        Ok(value) => Some(value),
        Err(error) => {
            issues.push(Rule::Load, name, error);
            None
        }
    }
}

/// Pfad relativ zum Content-Verzeichnis für Befunde.
pub(crate) fn display_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

pub(crate) fn sorted_ron_files(dir: &Path) -> Result<Vec<PathBuf>, ContentError> {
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
/// in 0–100, Dringlichkeiten in 0–1 und nirgends steigend, alles endlich.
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
    // Der Ereignissprung sucht danach, wann ein Bedürfnis kritisch wird (Notiz 0059).
    if need.urgency.windows(2).any(|w| w[0].1 < w[1].1) {
        return Err(invalid(
            "die Dringlichkeit darf mit dem Wert nicht steigen".into(),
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

    /// Befunde der Haushaltsprüfung (Issue #52) im Repository-Content, nur
    /// die zu `needle`.
    fn household_findings(reg: &Registry, needle: &str) -> Vec<String> {
        crate::goods::findings(reg)
            .into_iter()
            .filter(|f| f.contains(needle))
            .collect()
    }

    /// Entwurf #52, 2.8: höchstens ein Task je Haushaltsaufgabe; ohne Task
    /// kein Befund. Der Content liefert seit Commit 7 genau einen Einkauf und
    /// seit Commit 8 genau einen Gang zur Tafel.
    #[test]
    fn duplicate_household_task_rejected() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let shipped: Vec<_> = reg
            .tasks
            .values()
            .filter_map(|t| Some((t.id.as_str(), t.household?)))
            .collect();
        assert_eq!(
            shipped,
            [
                ("household.food_bank", HouseholdKind::FoodBank),
                ("household.groceries", HouseholdKind::Groceries),
            ]
        );
        reg.validate().unwrap();
        reg.tasks.get_mut("kiosk.snack").unwrap().household = Some(HouseholdKind::Groceries);
        assert_eq!(
            household_findings(&reg, "Haushaltsaufgabe"),
            [
                "References tasks.ron: ungültige Definition `kiosk.snack`: zweiter Task für \
              die Haushaltsaufgabe Groceries (schon `household.groceries`)"
            ]
        );
        reg.tasks.get_mut("kiosk.snack").unwrap().household = Some(HouseholdKind::FoodBank);
        assert_eq!(
            household_findings(&reg, "Haushaltsaufgabe"),
            [
                "References tasks.ron: ungültige Definition `kiosk.snack`: zweiter Task für \
              die Haushaltsaufgabe FoodBank (schon `household.food_bank`)"
            ]
        );
        reg.tasks.get_mut("kiosk.snack").unwrap().household = None;
        reg.validate().unwrap();
        // Ohne Haushalts-Task: kein Befund.
        for t in reg.tasks.values_mut() {
            t.household = None;
        }
        reg.validate().unwrap();
    }

    /// Entwurf #52, 2.8: `HomelessOrLacking` braucht ein Bedürfnis in `stay`,
    /// und jeder Tag gehört zu einem Objekttyp.
    #[test]
    fn homeless_or_lacking_needs_known_tags_and_stay() {
        use crate::district::HomeNeed;
        let need = |tag: &str, per_member| HomeNeed {
            tag: tag.into(),
            per_member,
        };
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let unit = reg.unit_mut("mini", "community").unwrap();
        for room in &mut unit.rooms {
            match room.id.as_str() {
                "shelter_dorm" => {
                    room.access = AccessRule::HomelessOrLacking {
                        stay: vec![need("sleep_place", true)],
                        pass: vec![need("toilet", false), need("washing", false)],
                    }
                }
                "shelter_bath" => {
                    room.access = AccessRule::HomelessOrLacking {
                        stay: vec![need("toilet", false)],
                        pass: vec![],
                    }
                }
                _ => {}
            }
        }
        reg.validate().unwrap();
        let unit = reg.unit_mut("mini", "community").unwrap();
        let bath = unit
            .rooms
            .iter_mut()
            .find(|r| r.id == "shelter_bath")
            .unwrap();
        bath.access = AccessRule::HomelessOrLacking {
            stay: vec![],
            pass: vec![need("dusche", false)],
        };
        assert_eq!(
            household_findings(&reg, "HomelessOrLacking"),
            [
                "Schema Viertel `mini`: ungültige Definition `shelter_bath`: HomelessOrLacking \
                 ohne Bedürfnis in `stay`",
                "References Viertel `mini`: ungültige Definition `shelter_bath`: \
                 HomelessOrLacking: kein Objekttyp hat den Tag `dusche`",
            ]
        );
    }

    /// Entwurf #52, 2.8: Startwerte nur bei NPC-Haushalten, nicht negativ;
    /// ein ausdrücklicher Startvorrat braucht einen Vorratsplatz. Der
    /// Balance-Standard allein löst keine Prüfung aus.
    #[test]
    fn household_start_values_are_checked() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let flat = reg.unit_mut("mini", "c_flat_2").unwrap();
        flat.start.balance = Some(city_core::Money::ZERO);
        flat.start.pantry_per_member = Some(6);
        reg.validate().unwrap();

        reg.unit_mut("mini", "c_flat_2").unwrap().start.balance = Some(city_core::Money(-1));
        reg.unit_mut("mini", "estate_agency")
            .unwrap()
            .start
            .pantry_per_member = Some(1);
        let flat = reg.unit_mut("mini", "c_flat_1").unwrap();
        flat.start.pantry_per_member = Some(2);
        for room in &mut flat.rooms {
            room.objects.retain(|o| o.object_type != "fridge");
        }
        let found = household_findings(&reg, "Start");
        assert_eq!(
            found,
            [
                "Schema Viertel `mini`: ungültige Definition `estate_agency`: Startwerte \
                 (`start`) nur bei einem NPC-Haushalt",
                "References Viertel `mini`: ungültige Definition `c_flat_1`: Startvorrat ohne \
                 Vorratsplatz (Objekt mit Tag `food_store`)",
                "Schema Viertel `mini`: ungültige Definition `c_flat_2`: Startguthaben -0,01 € \
                 darf nicht negativ sein",
            ],
            "{found:#?}"
        );
        // Startvorrat 0 braucht keinen Kühlschrank.
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        let flat = reg.unit_mut("mini", "c_flat_1").unwrap();
        flat.start.pantry_per_member = Some(0);
        for room in &mut flat.rooms {
            room.objects.retain(|o| o.object_type != "fridge");
        }
        assert_eq!(household_findings(&reg, "Start"), Vec::<String>::new());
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

    /// Raumklima (2.7): Heizquellen tragen `on` und eine plausible
    /// `target_temp`; der Heizkörper aus `objects.ron` ist gültig.
    #[test]
    fn heating_objects_need_on_and_target_temp() {
        let ok = Registry::load_dir(content_dir()).unwrap();
        assert!(ok.objects["radiator"].tags.iter().any(|t| t == HEATING_TAG));
        for (key, value) in [
            ("on", None),
            ("on", Some(StateValue::Float(1.0))),
            ("target_temp", None),
            ("target_temp", Some(StateValue::Float(45.0))),
            ("target_temp", Some(StateValue::Float(f32::NAN))),
            ("target_temp", Some(StateValue::Int(21))),
        ] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            let state = &mut reg.objects.get_mut("radiator").unwrap().state;
            match &value {
                Some(v) => state.insert(key.into(), v.clone()),
                None => state.remove(key),
            };
            let err = reg.validate().unwrap_err().to_string();
            assert!(err.contains("radiator"), "{key} = {value:?}: {err}");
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
            vec![(0.0, 0.0), (100.0, 1.0)],
            vec![(0.0, 1.0), (40.0, 0.2), (60.0, 0.3), (100.0, 0.0)],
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
        // Ein flaches Stück ist erlaubt.
        ok.insert_need(NeedDef {
            id: "y".into(),
            urgency: vec![(0.0, 1.0), (20.0, 0.5), (60.0, 0.5), (100.0, 0.0)],
            ..base()
        })
        .unwrap();
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn loads_repository_content_with_all_mvp_roles() {
        let registry = Registry::load_dir(content_dir()).expect("Content muss gültig sein");
        assert!(registry.needs.contains_key("hunger"));
        for role_id in [
            "baker",
            "shopkeeper",
            "commuter",
            "retiree",
            "unemployed",
            "bottle_collector",
        ] {
            assert!(
                registry.roles.contains_key(role_id),
                "erwartete Rolle `{role_id}` fehlt"
            );
        }
        assert_eq!(registry.roles["retiree"].age_range, (66, 88));
        // Aus einem Arbeitslosen wird im Szenario dieselbe Person als Sammler.
        assert_eq!(
            registry.roles["bottle_collector"].age_range,
            registry.roles["unemployed"].age_range
        );
        let free: Vec<&str> = (registry.roles.values())
            .filter(|r| !r.fixed_hours)
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(free, ["bottle_collector"]);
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

    /// Issue #57, #61 Q20: Nur Pendler verlieren bei Krankheit Lohn, dazu der Spieler als
    /// Aushilfe (Issue #168).
    #[test]
    fn only_commuters_and_the_helper_lose_pay_when_sick() {
        let reg = Registry::load_dir(content_dir()).unwrap();
        let unpaid: Vec<&str> = reg
            .roles
            .values()
            .filter(|r| r.sick_pay == crate::roles::SickPay::Unpaid)
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(unpaid, ["bakery_helper", "commuter"]);
    }

    #[test]
    fn rejects_invalid_role_shift() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        reg.insert_role(RoleDef {
            id: "broken_role".into(),
            name: "Fehler".into(),
            workplace_kind: None,
            workplace_place: None,
            shifts: vec![ShiftDef {
                days: vec![Weekday::Monday, Weekday::Monday],
                start_minute: 480,
                end_minute: 960,
                jitter_minutes: 10,
            }],
            fixed_hours: true,
            duty_tags: vec![],
            staff_access: vec![],
            weekly_wage: 0,
            income: Default::default(),
            sick_pay: Default::default(),
            age_range: (18, 64),
            gear_bag: false,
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

    /// Notiz 0035: Jeder Typ mit Modell hat eine Grundfläche, die Typen ohne
    /// Modell (Außenwelt, Werkbank, Warteschlange, Außenbereich) haben keine.
    #[test]
    fn objects_with_model_have_footprint() {
        let registry = Registry::load_dir(content_dir()).unwrap();
        let mut with = 0;
        for object in registry.objects.values() {
            assert_eq!(
                object.footprint.is_some(),
                !object.model.is_empty(),
                "Grundfläche von `{}`",
                object.id
            );
            with += usize::from(object.footprint.is_some());
        }
        assert_eq!(with, 33);
        let bed = registry.objects["bed"].footprint.unwrap();
        assert_eq!((bed.width, bed.depth, bed.height), (1.16, 2.03, 0.92));
    }

    /// Hüllquader der mit Sculta 0.4.7 gebauten Modelle (Issue #137, m):
    /// x von/bis, z von/bis, Höhe. Ausnahmen nach Notiz 0035: Haltestelle nur
    /// das Dach (ohne das Schild darauf bis 3,00), Wasserhahn nur bis
    /// zum Hals (Auslaufbogen bis 1,1151).
    const MODEL_HULLS: [(&str, [f64; 5]); 32] = [
        ("bakery_counter", [-1.02, 1.02, -0.44, 0.44, 1.255]),
        ("bakery_display", [-0.62, 0.62, -0.25, 0.272, 1.96]),
        ("bakery_oven", [-0.76, 0.76, -0.47, 0.65, 2.17]),
        ("bed", [-0.58, 0.58, -1.0125, 1.0125, 0.92]),
        ("bed_metal", [-0.448, 0.448, -0.998, 0.998, 0.8]),
        // Griffmulden und Klebeband zählen nicht.
        ("belongings_box", [-0.27, 0.27, -0.18, 0.18, 0.38]),
        ("crt_tv", [-0.32, 0.32, -0.22, 0.237, 0.849]),
        ("delivery_pallet", [-0.6, 0.6, -0.4, 0.4, 0.144]),
        ("deposit_machine", [-0.39, 0.399, -0.37, 0.4249, 1.715]),
        ("drink_cooler", [-0.34, 0.34, -0.32, 0.386, 1.94]),
        ("estate_board", [-0.396, 0.396, -0.2, 0.2, 1.8]),
        ("faucet", [-0.32, 0.32, -0.24, 0.253, 1.05]),
        (
            "food_bank_counter",
            [-1.2035, 1.2035, -0.401, 0.401, 0.9048],
        ),
        ("fridge", [-0.3, 0.3, -0.3, 0.3527, 1.74]),
        ("kiosk_counter", [-0.92, 0.92, -0.41, 0.497, 1.3725]),
        ("kiosk_display", [-0.62, 0.62, -0.22, 0.219, 1.56]),
        ("kitchen_sink", [-0.51, 0.51, -0.31, 0.323, 1.195]),
        ("pub_chair", [-0.225, 0.225, -0.204, 0.22, 0.88]),
        ("pub_counter", [-1.2, 1.2, -0.36, 0.36, 1.1]),
        ("pub_tap", [-1.2, 1.2, -0.36, 0.36, 1.1]),
        ("radiator", [-0.474, 0.5855, -0.07, 0.07, 0.72]),
        ("shower", [-0.45, 0.45, -0.45, 0.45, 2.131]),
        ("sofa", [-0.92, 0.92, -0.42, 0.4, 0.8]),
        ("staff_table", [-0.36, 0.36, -0.36, 0.36, 1.08]),
        ("standing_table", [-0.36, 0.36, -0.36, 0.36, 1.08]),
        ("storage_rack", [-0.504, 0.504, -0.229, 0.229, 1.808]),
        ("stove", [-0.3, 0.3, -0.3, 0.3557, 0.9095]),
        ("street_trash_can", [-0.17, 0.17, -0.263, 0.155, 1.1525]),
        ("toilet", [-0.2, 0.2, -0.28, 0.3001, 0.836]),
        ("tram_stop", [-1.675, 1.675, -0.815, 0.815, 2.485]),
        ("trash_bin", [-0.305, 0.305, -0.3906, 0.361, 1.057]),
        ("tv", [-0.59, 0.59, -0.21, 0.24, 1.13]),
    ];

    /// Issue #141: Mit dem Versatz ragt kein Modell weiter als die Rundung über
    /// seine Grundfläche: halbe Seite auf cm (2,5 mm) plus Versatz auf mm
    /// (0,5 mm), Höhe auf cm (5 mm). Umgekehrt ist auch keine zu groß.
    #[test]
    fn footprints_match_the_model_hulls() {
        let registry = Registry::load_dir(content_dir()).unwrap();
        // Was an der Wand hängt, ist flacher als seine Grundfläche und beginnt über dem
        // Boden (Notiz 0066); das prüft die Ansicht.
        let on_wall = |o: &ObjectType| o.tags.iter().any(|t| t == "wall_mounted");
        let with_model = registry.objects.values().filter(|o| !o.model.is_empty());
        let hanging: Vec<_> = with_model.clone().filter(|o| on_wall(o)).collect();
        assert!(hanging.iter().all(|o| o.id == "notice_board"));
        assert_eq!(with_model.count(), MODEL_HULLS.len() + hanging.len());
        for (id, [x0, x1, z0, z1, h]) in MODEL_HULLS {
            let f = registry.objects[id].footprint.unwrap();
            let edges = |offset: f32, side: f32| {
                let (o, half) = (f64::from(offset), f64::from(side) / 2.0);
                [o - half, o + half]
            };
            let [fx0, fx1] = edges(f.offset.0, f.width);
            let [fz0, fz1] = edges(f.offset.1, f.depth);
            for (name, foot, model) in [
                ("links", fx0, x0),
                ("rechts", fx1, x1),
                ("hinten", fz0, z0),
                ("vorn", fz1, z1),
            ] {
                assert!(
                    (foot - model).abs() <= 0.003 + 1e-6,
                    "{id} {name}: Grundfläche {foot:.4}, Modell {model:.4}"
                );
            }
            assert!((f64::from(f.height) - h).abs() <= 0.005 + 1e-6, "{id} Höhe");
        }
    }

    /// Versatz (Issue #141): ohne Angabe 0; endlich und je Achse kleiner als die
    /// halbe Seite (ganze mm), sonst ein Befund der Ladeprüfung. Der Ursprung
    /// liegt damit nie auf der Kante, auch nicht bei ungerader Seite: 601 mm
    /// teilt die Geometrie in 300 und 301 mm.
    #[test]
    fn footprint_offset_is_optional_and_bounded() {
        let plain: Footprint = ron::from_str("Footprint(width: 0.6, depth: 1.0)").unwrap();
        assert_eq!(plain.offset, (0.0, 0.0));
        let with: Footprint =
            ron::from_str("Footprint(width: 0.6, depth: 1.0, offset: (0.299, -0.499))").unwrap();
        assert_eq!(with.offset, (0.299, -0.499));
        assert!(with.check().is_ok());
        for (x, ok) in [(0.299, true), (-0.299, true), (0.3, false), (0.3005, false)] {
            let odd = Footprint {
                width: 0.601,
                offset: (x, 0.0),
                ..plain
            };
            assert_eq!(odd.check().is_ok(), ok, "{x}");
        }
        for offset in [
            (0.3, 0.0),
            (-0.3, 0.0),
            (0.0, -0.5),
            (0.0, -1e30),
            (f32::NAN, 0.0),
            (0.0, f32::INFINITY),
        ] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            let mut stove = reg.objects["stove"].clone();
            stove.footprint = Some(Footprint { offset, ..plain });
            reg.objects.insert("stove".into(), stove);
            let err = reg.validate().unwrap_err();
            assert!(
                matches!(
                    err,
                    ContentError::Invalid { ref id, ref reason }
                        if id == "stove" && reason.contains("Versatz")
                ),
                "{offset:?}: {err}"
            );
        }
    }

    /// Mindestbreite (Issue #140): Breite und Tiefe größer als 0,1 m, gerechnet
    /// in ganzen mm. 0,1 m und 0,1004 m (gerundet 100 mm) sind ein Befund,
    /// 0,101 m nicht; die Höhe darf kleiner sein.
    #[test]
    fn footprint_sides_must_exceed_a_nav_cell() {
        for (width, depth, height, ok) in [
            (0.1, 0.6, 1.0, false),
            (0.6, 0.1, 1.0, false),
            (0.05, 0.6, 1.0, false),
            (0.6, 0.1004, 1.0, false),
            (0.101, 0.101, 1.0, true),
            (0.6, 0.6, 0.02, true),
        ] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            let mut stove = reg.objects["stove"].clone();
            stove.footprint = Some(Footprint {
                width,
                depth,
                height,
                offset: (0.0, 0.0),
            });
            reg.objects.insert("stove".into(), stove);
            let result = reg.validate();
            assert_eq!(result.is_ok(), ok, "{width} × {depth}: {result:?}");
            if let Err(err) = result {
                assert!(
                    matches!(
                        err,
                        ContentError::Invalid { ref id, ref reason }
                            if id == "stove" && reason.contains("> 0.1 m")
                    ),
                    "{err}"
                );
            }
        }
    }

    #[test]
    fn footprint_rejects_nonpositive_or_huge() {
        let ron_ok = "Footprint(width: 0.6, depth: 0.6)";
        let ok: Footprint = ron::from_str(ron_ok).unwrap();
        assert_eq!(ok.height, crate::objects::DEFAULT_FOOTPRINT_HEIGHT_METERS);
        assert!(ok.check().is_ok());
        for (width, depth, height) in [
            (0.0, 0.6, 1.0),
            (-0.6, 0.6, 1.0),
            (0.6, f32::NAN, 1.0),
            (0.6, 0.6, f32::INFINITY),
            (10.5, 0.6, 1.0),
            (0.6, 0.6, 2.9),
        ] {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            let mut stove = reg.objects["stove"].clone();
            stove.footprint = Some(Footprint {
                width,
                depth,
                height,
                offset: (0.0, 0.0),
            });
            reg.objects.insert("stove".into(), stove);
            let err = reg.validate().unwrap_err();
            assert!(
                matches!(
                    err,
                    ContentError::Invalid { ref id, ref reason }
                        if id == "stove" && reason.contains("Grundfläche")
                ),
                "{width} × {depth} × {height}: {err}"
            );
        }
    }

    #[test]
    fn rejects_unknown_interaction_id_on_object() {
        let mut reg = Registry::load_dir(content_dir()).unwrap();
        reg.insert_object(ObjectType {
            id: "broken_ref_obj".into(),
            name: String::new(),
            model: String::new(),
            tags: vec![],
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
            footprint: None,
            container: None,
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
                or_slots: Vec::new(),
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
            autopilot_wakes_below: BTreeMap::new(),
            per_item: None,
        })
        .unwrap();
        reg.insert_object(ObjectType {
            id: "slotless_obj".into(),
            name: String::new(),
            model: String::new(),
            tags: vec![],
            state: BTreeMap::new(),
            wear: Default::default(),
            slots: vec![],
            interactions: vec!["custom.needs_special_slot".into()],
            price: 0,
            footprint: None,
            container: None,
        })
        .unwrap();
        let err = reg.validate().unwrap_err();
        assert!(matches!(
            err,
            ContentError::Invalid { ref id, ref reason }
                if id == "slotless_obj" && reason.contains("missing_slot")
        ));
    }

    /// `or_slots` (Issue #79): je Fehler eine Meldung mit Interaktion oder Typ.
    #[test]
    fn checks_alternative_slots() {
        use crate::objects::SlotBinding;
        type Break = fn(&mut Registry);
        fn actors(reg: &mut Registry) -> &mut Vec<Actor> {
            &mut reg.interactions.get_mut("trash_bin.search").unwrap().actors
        }
        fn add_slot(reg: &mut Registry, id: &str, binding: SlotBinding) {
            for kind in ["trash_bin", "street_trash_can"] {
                let bin = reg.objects.get_mut(kind).unwrap();
                let mut slot = bin.slots[0].clone();
                slot.id = id.into();
                slot.binding = binding;
                bin.slots.push(slot);
            }
        }
        let result = |break_it: Break| {
            let mut reg = Registry::load_dir(content_dir()).unwrap();
            break_it(&mut reg);
            reg.validate().map_err(|e| e.to_string())
        };
        let good = result(|reg| {
            add_slot(reg, "left", SlotBinding::Any);
            actors(reg)[0].or_slots = vec!["left".into()];
        });
        assert_eq!(good, Ok(()));
        let cases: [(Break, &str); 4] = [
            (
                |reg| actors(reg)[0].or_slots = vec!["left".into()],
                "fehlender Slot `left` für Interaktion `trash_bin.search`",
            ),
            (
                |reg| {
                    add_slot(reg, "left", SlotBinding::Staff);
                    actors(reg)[0].or_slots = vec!["left".into()];
                },
                "Ausweich-Slot `left` für Interaktion `trash_bin.search` hat eine andere Bindung",
            ),
            (
                |reg| actors(reg)[0].or_slots = vec!["use".into()],
                "Slot `use` steht mehrfach",
            ),
            (
                |reg| {
                    let pay = reg.interactions.get_mut("checkout.pay").unwrap();
                    pay.actors[0].or_slots = vec!["staff".into()];
                },
                "`or_slots` nur bei genau einem Akteur",
            ),
        ];
        for (break_it, text) in cases {
            let message = result(break_it).unwrap_err();
            assert!(message.contains(text), "{text}: {message}");
        }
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
            autopilot_wakes_below: BTreeMap::new(),
            per_item: None,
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
                or_slots: Vec::new(),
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
            autopilot_wakes_below: BTreeMap::new(),
            per_item: None,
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
                or_slots: Vec::new(),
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
            autopilot_wakes_below: BTreeMap::new(),
            per_item: None,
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
                condition: None,
                broken: None,
                pose: None,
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
