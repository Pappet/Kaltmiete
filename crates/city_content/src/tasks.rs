//! Zusammengesetzte Aktionen (Tasks) in `content/tasks.ron` (Umsetzungsplan
//! M2, Aufgabe 2.1; Projektplan „Zusammengesetzte Aktionen (Tasks)“;
//! Entscheidungsnotiz 0021).
//!
//! Ein Task ist eine in Daten beschriebene Folge von Schritten über mehrere
//! Orte und Smart Objects. Ziele heißen **Bindings**: Sie werden beim Start
//! gesetzt (`bind_at_start`) oder von einem Schritt erzeugt (`bind`) und von
//! späteren Schritten als `"$name"` gelesen. Ein gebundenes Ziel wird nie neu
//! gesucht.
//!
//! Jede Interaktion aus `interactions.ron` ist zugleich ein Task mit einem
//! Schritt (implizit, gleiche ID); `tasks.ron` enthält nur die
//! zusammengesetzten Tasks. Deshalb dürfen sich Task- und Interaktions-IDs
//! nicht überschneiden.
//!
//! Enum-Varianten hier nur anhängen, nie umbenennen: Content und später
//! Speicherstände referenzieren sie über ihren Namen.

use crate::goods::{binds_item, content_goods_tag, pays_for_goods, takes_unpaid_goods};
use crate::items::{is_item_interaction, puts_into_container};
use crate::objects::{GameDuration, Interaction, ObjectType, StateValue};
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::Money;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Präfix eines Binding-Verweises (`"$shop"`).
pub const BINDING_PREFIX: char = '$';

/// Woher ein Binding beim Start des Tasks kommt. Der Satz ist bewusst klein
/// (Notiz 0021); weitere Quellen kommen mit den Systemen, die sie brauchen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingSource {
    /// Die Wohnung des Agenten (erster Raum, `KnownPlaces::home`).
    Home,
    /// Der nächstgelegene bekannte, erreichbare und bei Ankunft zugängliche
    /// Ort mit diesem Raumtyp (`RoomDef::kind`, z. B. `"bakery"`).
    BestPlaceOfType(String),
    /// Objekt des eigenen Handwerker-Auftrags (Status zugeteilt oder
    /// unterwegs, Issue #54) als Objekt-Binding. Ohne Auftrag nicht
    /// auflösbar: Der Task ist dann kein Kandidat.
    AssignedJob,
    /// Die Außenzone vor dem Laden, den `BestPlaceOfType` mit diesem Raumtyp
    /// fände (Issue #79).
    FrontOf(String),
    /// Eigener, bezahlter, getragener Posten mit diesem Warentag und der
    /// kleinsten ID als Waren-Binding (Issue #79). Ohne ihn nicht auflösbar.
    CarriedGoods(String),
    /// Unter den bei Ankunft zugänglichen Orten mit einem Objekt, dessen Typ
    /// diesen Tag trägt, der am längsten nicht besuchte (Issue #79). Besucht ist
    /// ein Ort, sobald dort eine Interaktion mit diesem Binding begonnen hat. Nie
    /// besuchte zuerst, dann der nähere.
    LeastRecentlyVisitedPlace(String),
    /// Eigenes Stück mit diesem Warentag, das lose in der eigenen Wohnung liegt und das der
    /// Agent noch tragen kann, das mit der kleinsten ID, als Waren-Binding (Issue #177).
    /// Ohne ein solches nicht auflösbar.
    StoredGoods(String),
    /// Wie `LeastRecentlyVisitedPlace`, aber nur unter den Außenorten, an denen Laufkundschaft
    /// trinkt (`place_weights` über 0 in `balance.ron`, Issue #177): Anderswo bleibt kein
    /// Leergut liegen.
    DrinkingSpot(String),
}

/// Bedingung für den ganzen Task, geprüft vor der Wahl.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TaskCondition {
    /// Bedürfnis liegt unter dem Wert (0–100).
    NeedBelow(String, f32),
    /// Der Agent hat diese Rolle.
    HasRole(String),
    /// Der Laden aus `bind_at_start` (`"$name"` mit `BestPlaceOfType`) lässt
    /// Kundschaft bei der erwarteten Ankunft ein und hat bis zum erwarteten
    /// Ende des Aufenthalts offen (Issue #49; 2.5 ergänzt den letzten
    /// Einlass).
    AdmissionOpenOnArrival(String),
    /// Bei der erwarteten Ankunft und bis zum erwarteten Ende ist jemand
    /// anderes als der Agent selbst an diesem Laden im Dienst (Issue #49).
    StaffOnDuty(String),
    /// In der Haushaltskasse liegt mindestens dieser Betrag (Issue #79).
    /// Ohne Haushalt zählt die Kasse als leer.
    MoneyAtLeast(Money),
    /// Der Haushalt schuldet keine Miete (Notiz 0107). Ohne Mietvertrag gilt
    /// sie immer.
    NoRentArrears,
}

/// Bedingung, auf die ein `Wait`-Schritt wartet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitCondition {
    /// Flag des gebundenen Objekts (`"$name"`) hat den angegebenen Wert.
    ObjectFlag(String, String, bool),
}

/// Kompensation, die ein Schritt nach seinem Abschluss registriert und die
/// bei einem Abbruch läuft, sofern kein späterer Schritt sie erledigt hat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompensationDef {
    /// Test-Kompensation ohne Wirkung auf die Welt; sie wird nur als
    /// Task-Ereignis protokolliert.
    Test(String),
    /// Unbezahlte Ware des Waren-Bindings (`"$goods"`) zurück in die Auslage,
    /// aus der sie genommen wurde (Issue #49). Bezahlte Ware bleibt.
    ReturnGoods(String),
    /// Storniert den Auftrag, den dieser Task für das Objekt-Binding
    /// (`"$object"`) vergeben hat (Issue #54). Angefallene Anfahrt bleibt.
    /// Nur an einem `Order`-Schritt mit demselben Ziel.
    CancelOrder(String),
}

impl CompensationDef {
    /// Binding, auf das sich die Kompensation bezieht (`"$name"`).
    pub fn target(&self) -> &str {
        match self {
            CompensationDef::Test(target)
            | CompensationDef::ReturnGoods(target)
            | CompensationDef::CancelOrder(target) => target,
        }
    }
}

/// Ein Schritt eines Tasks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StepDef {
    /// Interaktion per ID oder Tag (genau eines von beiden) am gebundenen
    /// Objekt oder an einem passenden Objekt in der Einheit des gebundenen
    /// Orts (`at`). Bei einer Gegenstands-Interaktion (`item.*`, Issue #79)
    /// nennt `at` den Gegenstand; nur beim Einlegen in einen Behälter
    /// (`PutItemInto`) nennt `at` den Behälter oder dessen Ort und `item`
    /// den Gegenstand.
    Interact {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        tag: Option<String>,
        at: String,
        #[serde(default)]
        item: Option<String>,
        /// Bindet das benutzte Objekt nach Abschluss unter diesem Namen.
        #[serde(default)]
        bind: Option<String>,
        /// Registriert nach Abschluss diese Kompensation.
        #[serde(default)]
        compensate: Option<CompensationDef>,
        /// Erledigt nach Abschluss alle offenen Kompensationen dieser Bindings.
        #[serde(default)]
        discharges: Vec<String>,
    },
    /// Weg zum gebundenen Ort (bei einem Objekt: zu dessen Ort).
    GoTo(String),
    /// Auf eine Bedingung warten, höchstens `timeout`; danach Abbruch
    /// „Zeitlimit überschritten“.
    Wait {
        until: WaitCondition,
        timeout: GameDuration,
    },
    /// Die erste Alternative, die zur Laufzeit ausführbar ist.
    FirstOf(Vec<StepDef>),
    /// Einen anderen Task als Schritt ausführen. Seine Eingaben (`inputs`)
    /// werden ausdrücklich übergeben: Name im Untertask → `"$name"` hier.
    SubTask {
        task: String,
        #[serde(default)]
        pass: BTreeMap<String, String>,
    },
    /// In die Warteschlange vor einem Objekt einreihen und warten, bis man
    /// vorne ist und bedient werden kann (2.2, Issue #48). `at` ist ein
    /// Ort-Binding (Schlange in dessen Einheit) oder ein Objekt-Binding (die
    /// Schlange selbst); `serves` ist die Interaktion, zu der die Schlange
    /// führt. `bind` bindet das **bediente Objekt** (z. B. die Theke), nicht
    /// die Schlange.
    Queue {
        at: String,
        serves: String,
        #[serde(default)]
        bind: Option<String>,
    },
    /// Auftrag an den Handwerksbetrieb vergeben (Issue #54, 2.8): für das
    /// kaputte Objekt `at` (Objekt-Binding), Zahler ist die Haushaltskasse
    /// des Agenten. Der Schritt endet mit der Vergabe, ohne Dauer und ohne
    /// Weg; auf das Ergebnis wartet ein folgender
    /// `Wait(until: ObjectFlag(at, "broken", false), …)`. So ist
    /// `compensate` (`CancelOrder(at)`) registriert, bevor gewartet wird.
    Order {
        at: String,
        #[serde(default)]
        compensate: Option<CompensationDef>,
    },
    /// Eine der ausführbaren Alternativen, gezogen nach den Gewichten der
    /// Regel `rule` aus `balance.ron` (`choices`), je Alternative eine Zeile
    /// (Issue #79). Nur als direkter Schritt eines Tasks. Die Bewertung
    /// schätzt die erste ausführbare Alternative, die teuerste gehört also
    /// nach vorn.
    WeightedOf { rule: String, steps: Vec<StepDef> },
}

/// Der Spieler im Autopilot sucht einen Außenbereich nach Pfand ab (Notiz 0081). Ohne diesen
/// Task im Content sammelt er nicht.
pub const FORAGE_TASK: &str = "deposit.forage";

/// Regel für das Leergut nach dem Trinken. Ihre letzte Alternative ist ein
/// `GoTo`: Die Flasche ist da schon bezahlt, eine Wahl muss immer gelingen.
/// Reihenfolge der Alternativen: Mülleimer, daneben, liegen lassen, behalten.
pub const EMPTIES_CHOICE: &str = "empties";

impl StepDef {
    /// Kurzname der Schrittart (für Meldungen und Ereignisse).
    pub const fn kind_name(&self) -> &'static str {
        match self {
            StepDef::Interact { .. } => "Interact",
            StepDef::GoTo(_) => "GoTo",
            StepDef::Wait { .. } => "Wait",
            StepDef::FirstOf(_) => "FirstOf",
            StepDef::SubTask { .. } => "SubTask",
            StepDef::Queue { .. } => "Queue",
            StepDef::Order { .. } => "Order",
            StepDef::WeightedOf { .. } => "WeightedOf",
        }
    }

    /// Alternativen einer Wahl (`FirstOf`, `WeightedOf`), sonst `None`.
    pub fn alternatives(&self) -> Option<&[StepDef]> {
        match self {
            StepDef::FirstOf(steps) | StepDef::WeightedOf { steps, .. } => Some(steps),
            _ => None,
        }
    }
}

/// Zusammengesetzte Aktion aus `content/tasks.ron` (in RON `Task(...)`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Task")]
pub struct TaskDef {
    /// Stabile String-ID; darf keine Interaktions-ID sein.
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Bindings, die beim Start gesetzt werden.
    #[serde(default)]
    pub bind_at_start: BTreeMap<String, BindingSource>,
    /// Bindings, die ein Aufrufer per `SubTask(pass: …)` übergeben muss. Ein
    /// Task mit Eingaben wird nicht selbst als Kandidat angeboten.
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Bedingungen für den ganzen Task.
    #[serde(default)]
    pub conditions: Vec<TaskCondition>,
    /// Beworbene Bedürfnisgewinne des ganzen Tasks.
    #[serde(default)]
    pub advertises: BTreeMap<String, i32>,
    /// Erlaubte Planblock-Tags (wie `Interaction::tags`).
    #[serde(default)]
    pub allowed_in: Vec<String>,
    pub steps: Vec<StepDef>,
    /// Höchstdauer ab Start; danach Abbruch „Zeitlimit überschritten“.
    pub max_duration: GameDuration,
    /// Dieser Task erledigt eine Haushaltsaufgabe dieser Art (Issue #52).
    /// Kandidat nur für die zuständige Person bzw. bei offener Aufgabe.
    /// Höchstens ein Task je Art.
    #[serde(default)]
    pub household: Option<HouseholdKind>,
    /// Der Autopilot des Spielers wählt ihn nicht, etwa weil er nur Geld für Vergnügen kostet
    /// (Notiz 0107).
    #[serde(default)]
    pub residents_only: bool,
}

/// Art einer Haushaltsaufgabe (Issue #52). Varianten nur anhängen; der
/// Hash-Tag ist fest und hängt nicht an der Reihenfolge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HouseholdKind {
    /// Einkauf von Zutaten am Kiosk.
    Groceries,
    /// Gang zur Tafel.
    FoodBank,
}

impl HouseholdKind {
    /// Fester Hash-Tag (Issue #52).
    pub const fn hash_tag(self) -> u64 {
        match self {
            HouseholdKind::Groceries => 0,
            HouseholdKind::FoodBank => 1,
        }
    }
}

/// Inhalt von `content/tasks.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TasksFile {
    pub tasks: Vec<TaskDef>,
}

/// Name eines Binding-Verweises (`"$shop"` → `"shop"`), sonst `None`.
pub fn binding_name(reference: &str) -> Option<&str> {
    reference
        .strip_prefix(BINDING_PREFIX)
        .filter(|name| !name.is_empty())
}

/// Art eines Bindings in der Ladeprüfung: `bind_at_start` liefert einen Ort
/// (mit `AssignedJob` ein Objekt), `bind` ein Objekt (bei `Queue` das bediente
/// Objekt, bei einer Interaktion mit Waren-Bindung, `binds_item`, den Posten);
/// `CarriedGoods` und `StoredGoods` liefern einen Posten. Eingaben (`inputs`) und Bindings, die
/// nach einer Wahl je nach Alternative verschieden sind, bleiben offen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindingKind {
    Place,
    Object,
    Open,
    /// Das bediente Objekt einer Schlange (`Queue(bind)`); sonst wie
    /// `Object`. Nur hier kann eine Kasse „Geld reicht nicht“ melden
    /// (Issue #49).
    QueueObject,
    /// Ein Posten Ware (Issue #49). Kein Ort und kein Objekt.
    Item,
}

impl BindingKind {
    const fn is_object(self) -> bool {
        matches!(self, BindingKind::Object | BindingKind::QueueObject)
    }

    /// Art nach zwei Alternativen einer Wahl.
    fn merge(self, other: BindingKind) -> BindingKind {
        if self == other {
            self
        } else if self.is_object() && other.is_object() {
            BindingKind::Object
        } else {
            BindingKind::Open
        }
    }
}

/// Prüft alle Tasks der Registry (aus `Registry::check`) und sammelt die
/// Befunde (Notiz 0020): je Task der erste Befund, weil spätere Schritte auf
/// den Bindings der früheren aufbauen, dazu ein SubTask-Kreis. Task-Befunde
/// zählen zu Regel 7: Fast alle Prüfungen betreffen Verweise auf
/// Interaktionen, Tags, Bedürfnisse, Rollen, Bindings und Untertasks.
pub(crate) fn check_tasks(registry: &Registry, issues: &mut Issues) {
    for task in registry.tasks.values() {
        issues.check(Rule::References, TASKS, validate_task(registry, task));
    }
    issues.check(Rule::References, TASKS, check_subtask_cycles(registry));
}

/// Bereich der Task-Befunde.
const TASKS: &str = "tasks.ron";

fn invalid(task: &TaskDef, reason: String) -> ContentError {
    ContentError::Invalid {
        id: task.id.clone(),
        reason,
    }
}

fn validate_task(registry: &Registry, task: &TaskDef) -> Result<(), ContentError> {
    if task.id.trim().is_empty() {
        return Err(invalid(task, "Task-ID darf nicht leer sein".into()));
    }
    if registry.interactions.contains_key(&task.id) {
        return Err(invalid(
            task,
            "Task-ID ist schon eine Interaktion (Ein-Schritt-Task gleichen Namens)".into(),
        ));
    }
    if task.max_duration.to_ticks() == 0 {
        return Err(invalid(
            task,
            "max_duration muss größer als null sein".into(),
        ));
    }
    if task.steps.is_empty() {
        return Err(invalid(
            task,
            "Task braucht mindestens einen Schritt".into(),
        ));
    }
    for condition in &task.conditions {
        match condition {
            TaskCondition::NeedBelow(need, value) => {
                if !(0.0..=100.0).contains(value) {
                    return Err(invalid(
                        task,
                        format!("Schwelle {value} für `{need}` liegt nicht in 0–100"),
                    ));
                }
                if !registry.needs.is_empty() && !registry.needs.contains_key(need) {
                    return Err(invalid(task, format!("unbekanntes Bedürfnis `{need}`")));
                }
            }
            TaskCondition::HasRole(role) => {
                if !registry.roles.is_empty() && !registry.roles.contains_key(role) {
                    return Err(invalid(task, format!("unbekannte Rolle `{role}`")));
                }
            }
            TaskCondition::AdmissionOpenOnArrival(shop) => {
                check_shop_binding(task, "AdmissionOpenOnArrival", shop)?;
            }
            TaskCondition::StaffOnDuty(shop) => {
                check_shop_binding(task, "StaffOnDuty", shop)?;
            }
            TaskCondition::MoneyAtLeast(min) => {
                if *min < Money::ZERO {
                    return Err(invalid(
                        task,
                        format!("MoneyAtLeast({min}) darf nicht negativ sein"),
                    ));
                }
            }
            TaskCondition::NoRentArrears => {}
        }
    }
    let mut bound = BTreeMap::new();
    for (name, source) in &task.bind_at_start {
        if name.is_empty() || name.starts_with(BINDING_PREFIX) {
            return Err(invalid(
                task,
                format!("ungültiger Binding-Name `{name}` (ohne `$`)"),
            ));
        }
        let place_of = |source: &str, kind: &str| {
            if kind.trim().is_empty() {
                return Err(invalid(task, format!("{source} für `{name}` ohne Raumtyp")));
            }
            Ok(BindingKind::Place)
        };
        let kind = match source {
            BindingSource::Home => BindingKind::Place,
            BindingSource::BestPlaceOfType(kind) => place_of("BestPlaceOfType", kind)?,
            BindingSource::FrontOf(kind) => place_of("FrontOf", kind)?,
            // Das Objekt des Auftrags (Issue #54).
            BindingSource::AssignedJob => BindingKind::Object,
            BindingSource::CarriedGoods(tag) | BindingSource::StoredGoods(tag) => {
                let source = match source {
                    BindingSource::CarriedGoods(_) => "CarriedGoods",
                    _ => "StoredGoods",
                };
                if !content_goods_tag(registry, tag) {
                    return Err(invalid(
                        task,
                        format!("{source} für `{name}`: keine Ware mit Tag `{tag}`"),
                    ));
                }
                BindingKind::Item
            }
            BindingSource::LeastRecentlyVisitedPlace(tag) | BindingSource::DrinkingSpot(tag) => {
                let source = match source {
                    BindingSource::DrinkingSpot(_) => "DrinkingSpot",
                    _ => "LeastRecentlyVisitedPlace",
                };
                let tagged = |o: &ObjectType| o.tags.contains(tag);
                if !registry.objects.is_empty() && !registry.objects.values().any(tagged) {
                    return Err(invalid(
                        task,
                        format!("{source} für `{name}`: kein Objekttyp mit Tag `{tag}`"),
                    ));
                }
                BindingKind::Place
            }
        };
        bound.insert(name.clone(), kind);
    }
    for input in &task.inputs {
        if bound.insert(input.clone(), BindingKind::Open).is_some() {
            return Err(invalid(
                task,
                format!("Eingabe `{input}` ist schon in bind_at_start gesetzt"),
            ));
        }
    }
    let mut checker = StepChecker { registry, task };
    for (i, step) in task.steps.iter().enumerate() {
        checker.step(step, &format!("Schritt {}", i + 1), &mut bound)?;
    }
    Ok(())
}

/// Öffnungs- und Personalbedingungen lesen einen Laden aus `bind_at_start`
/// (`BestPlaceOfType`), dessen Besuch die Schätzung kennt.
fn check_shop_binding(task: &TaskDef, condition: &str, shop: &str) -> Result<(), ContentError> {
    let from_start = binding_name(shop)
        .and_then(|name| task.bind_at_start.get(name))
        .is_some_and(|source| matches!(source, BindingSource::BestPlaceOfType(_)));
    if from_start {
        Ok(())
    } else {
        Err(invalid(
            task,
            format!(
                "{condition}(\"{shop}\") braucht einen Laden aus bind_at_start \
                 (`$name` mit BestPlaceOfType)"
            ),
        ))
    }
}

/// Prüft Schritte der Reihe nach und führt die bis dahin gesetzten Bindings mit.
struct StepChecker<'a> {
    registry: &'a Registry,
    task: &'a TaskDef,
}

impl StepChecker<'_> {
    fn read(
        &self,
        reference: &str,
        place: &str,
        step: &StepDef,
        bound: &BTreeMap<String, BindingKind>,
    ) -> Result<BindingKind, ContentError> {
        let Some(name) = binding_name(reference) else {
            return Err(invalid(
                self.task,
                format!(
                    "{place} ({}): `{reference}` ist kein Binding-Verweis (erwartet `$name`)",
                    step.kind_name()
                ),
            ));
        };
        if let Some(&kind) = bound.get(name) {
            Ok(kind)
        } else {
            Err(invalid(
                self.task,
                format!(
                    "{place} ({}) liest `${name}`, bevor es gesetzt ist",
                    step.kind_name()
                ),
            ))
        }
    }

    /// Wie [`Self::read`] für Verweise, die einen Ort oder ein Objekt
    /// brauchen (`Interact.at`, `GoTo`, `Wait`, `Queue.at`, `SubTask.pass`).
    /// Einen Gegenstand liest nur `Interact` mit einer
    /// Gegenstands-Interaktion ([`Self::read_item`]).
    fn read_target(
        &self,
        reference: &str,
        place: &str,
        step: &StepDef,
        bound: &BTreeMap<String, BindingKind>,
    ) -> Result<BindingKind, ContentError> {
        let kind = self.read(reference, place, step, bound)?;
        if kind == BindingKind::Item {
            return Err(invalid(
                self.task,
                format!(
                    "{place} ({}): `{reference}` ist eine Ware, kein Ort und kein Objekt",
                    step.kind_name()
                ),
            ));
        }
        Ok(kind)
    }

    /// Wie [`Self::read`] für einen Verweis `field` auf einen Gegenstand.
    fn read_item(
        &self,
        reference: &str,
        field: &str,
        place: &str,
        step: &StepDef,
        bound: &BTreeMap<String, BindingKind>,
    ) -> Result<(), ContentError> {
        if self.read(reference, place, step, bound)? == BindingKind::Item {
            return Ok(());
        }
        Err(invalid(
            self.task,
            format!(
                "{place} ({}): `{field}` braucht einen Gegenstand, `{reference}` ist keiner",
                step.kind_name()
            ),
        ))
    }

    /// Interaktionen mit `tag`, die ein Schritt meint: am Gegenstand die
    /// Gegenstands-Interaktionen, mit `item` das Einlegen in einen Behälter,
    /// sonst nur die übrigen. Ein Tag wie `leisure` an `item.pick_up` ändert
    /// so keinen Schritt an einem Objekt.
    fn with_tag(&self, tag: &str, at_item: bool, has_item: bool) -> Vec<&Interaction> {
        self.registry
            .interactions
            .values()
            .filter(|i| i.tags.iter().any(|t| t == tag))
            .filter(|i| {
                if has_item {
                    puts_into_container(i)
                } else {
                    !puts_into_container(i) && is_item_interaction(i) == at_item
                }
            })
            .collect()
    }

    /// Die Regel eines `WeightedOf` ist bekannt und hat je Alternative eine
    /// Zeile.
    fn check_weights(
        &self,
        rule: &str,
        alternatives: &[StepDef],
        place: &str,
    ) -> Result<(), ContentError> {
        let fail = |reason: String| {
            Err(invalid(
                self.task,
                format!("{place} (WeightedOf): {reason}"),
            ))
        };
        let Some(rows) = self.registry.balance.choices.get(rule) else {
            return fail(format!("unbekannte Regel `{rule}` (balance.ron, choices)"));
        };
        if rows.len() != alternatives.len() {
            return fail(format!(
                "Regel `{rule}` hat {} Zeilen für {} Alternativen",
                rows.len(),
                alternatives.len()
            ));
        }
        if rule == EMPTIES_CHOICE && !matches!(alternatives.last(), Some(StepDef::GoTo(_))) {
            return fail(format!(
                "die letzte Alternative von `{rule}` muss immer gelingen (GoTo)"
            ));
        }
        Ok(())
    }

    fn step(
        &mut self,
        step: &StepDef,
        place: &str,
        bound: &mut BTreeMap<String, BindingKind>,
    ) -> Result<(), ContentError> {
        match step {
            StepDef::Interact {
                id,
                tag,
                at,
                item,
                bind,
                compensate,
                discharges,
            } => {
                let matching: Vec<&Interaction> = match (id, tag) {
                    (Some(id), None) => {
                        let Some(interaction) = self.registry.interactions.get(id) else {
                            return Err(invalid(
                                self.task,
                                format!("{place} (Interact): unbekannte Interaktion `{id}`"),
                            ));
                        };
                        vec![interaction]
                    }
                    (None, Some(tag)) => {
                        // Ein ungesetztes `at` meldet erst die Prüfung unten.
                        let at_item = self
                            .read(at, place, step, bound)
                            .is_ok_and(|kind| kind == BindingKind::Item);
                        let matching = self.with_tag(tag, at_item, item.is_some());
                        if matching.is_empty() {
                            let kind = if at_item || item.is_some() {
                                "Gegenstands-Interaktion"
                            } else {
                                "Interaktion"
                            };
                            return Err(invalid(
                                self.task,
                                format!("{place} (Interact): keine {kind} mit Tag `{tag}`"),
                            ));
                        }
                        // Sonst wäre die Art von `bind` (Ware oder Objekt)
                        // erst zur Laufzeit bestimmt.
                        let taking = matching.iter().filter(|i| binds_item(i)).count();
                        if taking > 0 && taking < matching.len() {
                            return Err(invalid(
                                self.task,
                                format!(
                                    "{place} (Interact): Tag `{tag}` gemischt mit und ohne \
                                     Waren-Bindung (TakeGoods, TakeGoodsForPantry, \
                                     TakeOwnGoods, ReceiveGoods)"
                                ),
                            ));
                        }
                        matching
                    }
                    _ => {
                        return Err(invalid(
                            self.task,
                            format!("{place} (Interact): genau eines von `id` und `tag` angeben"),
                        ));
                    }
                };
                // Die Art von `bind` (Ware oder Objekt) folgt aus
                // `binds_item`; die `ReturnGoods`-Pflicht nur aus unbezahlter
                // Ware (Issue #52, Entwurf 2.8).
                let binds = matching.iter().any(|i| binds_item(i));
                let takes = matching.iter().any(|i| takes_unpaid_goods(i));
                let puts = matching.iter().any(|i| puts_into_container(i));
                let at_kind = if !puts && matching.iter().any(|i| is_item_interaction(i)) {
                    self.read_item(at, "at", place, step, bound)?;
                    BindingKind::Item
                } else {
                    self.read_target(at, place, step, bound)?
                };
                match item {
                    Some(item) if puts => self.read_item(item, "item", place, step, bound)?,
                    Some(_) => {
                        return Err(invalid(
                            self.task,
                            format!("{place} (Interact): `item` gibt es nur mit PutItemInto"),
                        ));
                    }
                    None if puts => {
                        return Err(invalid(
                            self.task,
                            format!(
                                "{place} (Interact): PutItemInto braucht den Gegenstand in `item` \
                                 und den Behälter in `at`"
                            ),
                        ));
                    }
                    None => {}
                }
                // „Geld reicht nicht“ an Schlange und Start gibt es nur mit
                // einem Objekt aus `Queue(bind)` (Entwurf #49, 4.3).
                if matching.iter().any(|i| pays_for_goods(i)) && at_kind != BindingKind::QueueObject
                {
                    return Err(invalid(
                        self.task,
                        format!(
                            "{place} (Interact): PayForGoods braucht in `at` das bediente \
                             Objekt einer Schlange (`Queue(bind)`), nicht `{at}`"
                        ),
                    ));
                }
                for d in discharges {
                    self.read(d, place, step, bound)?;
                }
                // `bind` gilt nach Abschluss, also auch für die eigene
                // Kompensation (Projektplan: `ReturnGoods($goods)` beim
                // Nehmen der Ware).
                let mut after = bound.clone();
                if let Some(name) = bind {
                    if name.is_empty() || name.starts_with(BINDING_PREFIX) {
                        return Err(invalid(
                            self.task,
                            format!("{place} (Interact): ungültiger Binding-Name `{name}`"),
                        ));
                    }
                    let kind = if binds {
                        BindingKind::Item
                    } else {
                        BindingKind::Object
                    };
                    after.insert(name.clone(), kind);
                }
                // Genommene Ware muss bei einem Abbruch zurück (genau einmal).
                if takes {
                    let returns = match (bind, compensate) {
                        (Some(name), Some(CompensationDef::ReturnGoods(target))) => {
                            binding_name(target) == Some(name.as_str())
                        }
                        _ => false,
                    };
                    if !returns {
                        return Err(invalid(
                            self.task,
                            format!(
                                "{place} (Interact): Ware genommen ohne `bind` und \
                                 `compensate: ReturnGoods(\"$<bind>\")`"
                            ),
                        ));
                    }
                }
                if let Some(c) = compensate {
                    // Stornieren kann nur, wer vergeben hat (Issue #54).
                    if matches!(c, CompensationDef::CancelOrder(_)) {
                        return Err(invalid(
                            self.task,
                            format!("{place} (Interact): CancelOrder nur an einem Order-Schritt"),
                        ));
                    }
                    let kind = self.read(c.target(), place, step, &after)?;
                    if matches!(c, CompensationDef::ReturnGoods(_)) && kind != BindingKind::Item {
                        return Err(invalid(
                            self.task,
                            format!(
                                "{place} (Interact): ReturnGoods braucht ein Waren-Binding, \
                                 `{}` ist keins",
                                c.target()
                            ),
                        ));
                    }
                }
                *bound = after;
            }
            StepDef::GoTo(target) => {
                self.read_target(target, place, step, bound)?;
            }
            StepDef::Wait { until, timeout } => {
                let WaitCondition::ObjectFlag(target, flag, _) = until;
                // An einem Ort gilt ein Objekt-Flag nie: Der Schritt liefe
                // sicher in sein Zeitlimit.
                if self.read_target(target, place, step, bound)? == BindingKind::Place {
                    return Err(invalid(
                        self.task,
                        format!(
                            "{place} (Wait): `{target}` ist ein Ort, ObjectFlag braucht ein Objekt"
                        ),
                    ));
                }
                // Unbekannte Flags sind immer `false` (`ObjectState::flag`):
                // ein Tippfehler fiele sonst nicht auf.
                let known_flag = self
                    .registry
                    .objects
                    .values()
                    .any(|o| matches!(o.state.get(flag), Some(StateValue::Bool(_))));
                if !self.registry.objects.is_empty() && !known_flag {
                    return Err(invalid(
                        self.task,
                        format!(
                            "{place} (Wait): kein Objekttyp hat das Flag `{flag}` (Bool in `state`)"
                        ),
                    ));
                }
                if timeout.to_ticks() == 0 {
                    return Err(invalid(
                        self.task,
                        format!("{place} (Wait): timeout muss größer als null sein"),
                    ));
                }
            }
            StepDef::FirstOf(alternatives)
            | StepDef::WeightedOf {
                steps: alternatives,
                ..
            } => {
                if alternatives.is_empty() {
                    return Err(invalid(
                        self.task,
                        format!(
                            "{place} ({}): mindestens eine Alternative nötig",
                            step.kind_name()
                        ),
                    ));
                }
                if let StepDef::WeightedOf { rule, .. } = step {
                    self.check_weights(rule, alternatives, place)?;
                }
                // `FirstOf` fragt seine Alternativen mehrfach ab, eine Ziehung
                // darin wäre nicht eindeutig.
                if alternatives
                    .iter()
                    .any(|a| matches!(a, StepDef::WeightedOf { .. }))
                {
                    return Err(invalid(
                        self.task,
                        format!(
                            "{place} ({}): WeightedOf nur als direkter Schritt eines Tasks",
                            step.kind_name()
                        ),
                    ));
                }
                // Danach gilt nur, was jede Alternative setzt; ist die Art
                // je nach Alternative verschieden, bleibt sie offen.
                let mut common: Option<BTreeMap<String, BindingKind>> = None;
                for (j, alternative) in alternatives.iter().enumerate() {
                    let mut branch = bound.clone();
                    self.step(
                        alternative,
                        &format!("{place}, Alternative {}", j + 1),
                        &mut branch,
                    )?;
                    common = Some(match common {
                        None => branch,
                        Some(c) => c
                            .into_iter()
                            .filter_map(|(name, kind)| {
                                let other = *branch.get(&name)?;
                                Some((name, kind.merge(other)))
                            })
                            .collect(),
                    });
                }
                *bound = common.unwrap_or_default();
            }
            StepDef::SubTask { task, pass } => {
                let Some(sub) = self.registry.tasks.get(task) else {
                    return Err(invalid(
                        self.task,
                        format!("{place} (SubTask): unbekannter Task `{task}`"),
                    ));
                };
                for (name, reference) in pass {
                    if !sub.inputs.contains(name) {
                        return Err(invalid(
                            self.task,
                            format!(
                                "{place} (SubTask): `{task}` hat keine Eingabe `{name}` \
                                 (erwartet: {:?})",
                                sub.inputs
                            ),
                        ));
                    }
                    self.read_target(reference, place, step, bound)?;
                }
                if let Some(missing) = sub.inputs.iter().find(|i| !pass.contains_key(*i)) {
                    return Err(invalid(
                        self.task,
                        format!(
                            "{place} (SubTask): Eingabe `{missing}` von `{task}` wird nicht übergeben"
                        ),
                    ));
                }
                // Bindings des Untertasks bleiben in seinem Rahmen.
            }
            StepDef::Queue { at, serves, bind } => {
                if !self.registry.interactions.contains_key(serves) {
                    return Err(invalid(
                        self.task,
                        format!("{place} (Queue): unbekannte Interaktion `{serves}`"),
                    ));
                }
                self.read_target(at, place, step, bound)?;
                // `bind` setzt das bediente Objekt, also ein Objekt-Binding
                // (`Wait(ObjectFlag)` darf es danach lesen).
                if let Some(name) = bind {
                    if name.is_empty() || name.contains(BINDING_PREFIX) {
                        return Err(invalid(
                            self.task,
                            format!("{place} (Queue): ungültiger Binding-Name `{name}`"),
                        ));
                    }
                    bound.insert(name.clone(), BindingKind::QueueObject);
                }
            }
            StepDef::Order { at, compensate } => {
                // Ein Auftrag gilt einem Objekt (Issue #54); eine Eingabe
                // (`Open`) prüft erst die Laufzeit.
                if self.read_target(at, place, step, bound)? == BindingKind::Place {
                    return Err(invalid(
                        self.task,
                        format!("{place} (Order): `{at}` ist ein Ort, Order braucht ein Objekt"),
                    ));
                }
                match compensate {
                    None => {}
                    Some(CompensationDef::CancelOrder(target)) => {
                        if binding_name(target) != binding_name(at) {
                            return Err(invalid(
                                self.task,
                                format!(
                                    "{place} (Order): CancelOrder(\"{target}\") muss das Ziel \
                                     `{at}` dieses Schritts nennen"
                                ),
                            ));
                        }
                    }
                    Some(other) => {
                        return Err(invalid(
                            self.task,
                            format!(
                                "{place} (Order): als Kompensation ist nur CancelOrder erlaubt, \
                                 nicht `{other:?}`"
                            ),
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Untertasks dürfen keinen Kreis bilden, sonst endete ein Task nie.
fn check_subtask_cycles(registry: &Registry) -> Result<(), ContentError> {
    fn calls(steps: &[StepDef], out: &mut BTreeSet<String>) {
        for step in steps {
            if let StepDef::SubTask { task, .. } = step {
                out.insert(task.clone());
            }
            calls(step.alternatives().unwrap_or_default(), out);
        }
    }
    let graph: BTreeMap<&str, BTreeSet<String>> = registry
        .tasks
        .values()
        .map(|t| {
            let mut out = BTreeSet::new();
            calls(&t.steps, &mut out);
            (t.id.as_str(), out)
        })
        .collect();
    // Tiefensuche mit drei Farben: 1 = in Arbeit, 2 = fertig.
    fn visit<'a>(
        id: &'a str,
        graph: &'a BTreeMap<&'a str, BTreeSet<String>>,
        state: &mut BTreeMap<&'a str, u8>,
        path: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        match state.get(id) {
            Some(2) => return None,
            Some(1) => {
                let start = path.iter().position(|p| *p == id).unwrap_or(0);
                let mut cycle: Vec<String> =
                    path[start..].iter().map(|s| (*s).to_owned()).collect();
                cycle.push(id.to_owned());
                return Some(cycle);
            }
            _ => {}
        }
        state.insert(id, 1);
        path.push(id);
        for next in graph.get(id).into_iter().flatten() {
            if let Some((key, _)) = graph.get_key_value(next.as_str())
                && let Some(cycle) = visit(key, graph, state, path)
            {
                return Some(cycle);
            }
        }
        path.pop();
        state.insert(id, 2);
        None
    }
    let mut state = BTreeMap::new();
    for &id in graph.keys() {
        let mut path = Vec::new();
        if let Some(cycle) = visit(id, &graph, &mut state, &mut path) {
            return Err(ContentError::Invalid {
                id: id.to_owned(),
                reason: format!("SubTask-Kreis: {}", cycle.join(" → ")),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_core::rules::Effect;
    use std::path::Path;

    fn content() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    /// Lädt `tasks` zusätzlich zum Repository-Content und prüft alles.
    fn with_tasks(tasks: &str) -> Result<Registry, ContentError> {
        let mut reg = content();
        reg.load_tasks_str(&format!(
            "#![enable(implicit_some)]\nTasksFile(tasks: [{tasks}])"
        ))?;
        reg.validate()?;
        Ok(reg)
    }

    fn invalid_parts(err: ContentError) -> (String, String) {
        match err {
            ContentError::Invalid { id, reason } => (id, reason),
            other => panic!("unerwarteter Fehler: {other}"),
        }
    }

    /// Abnahme #47: `content/tasks.ron` wird geladen und validiert.
    #[test]
    fn loads_repository_tasks() {
        let reg = content();
        let task = &reg.tasks["hygiene.wash_hands_at"];
        assert_eq!(task.inputs, vec!["place".to_owned()]);
        assert_eq!(
            task.steps,
            vec![StepDef::Interact {
                id: Some("faucet.wash_hands".into()),
                tag: None,
                at: "$place".into(),
                item: None,
                bind: None,
                compensate: None,
                discharges: Vec::new(),
            }]
        );
        assert_eq!(task.max_duration, GameDuration::Minutes(30));
        // Task- und Interaktions-IDs teilen sich einen Namensraum.
        for id in reg.tasks.keys() {
            assert!(!reg.interactions.contains_key(id), "{id}");
        }
    }

    /// Alle Schrittarten, Binding-Quellen und Bedingungen im RON-Format.
    #[test]
    fn parses_all_step_kinds() {
        let reg = with_tasks(
            r#"
            Task(
                id: "test.alles",
                bind_at_start: { "shop": BestPlaceOfType("bakery"), "home": Home },
                conditions: [ NeedBelow("hunger", 60.0), HasRole("baker") ],
                advertises: { "hunger": 35 },
                allowed_in: ["eat"],
                steps: [
                    GoTo("$shop"),
                    Interact(tag: "eat", at: "$shop", bind: "counter",
                             compensate: Test("$counter")),
                    Wait(until: ObjectFlag("$counter", "broken", false), timeout: Minutes(10)),
                    FirstOf([
                        SubTask(task: "hygiene.wash_hands_at", pass: { "place": "$home" }),
                        Interact(id: "faucet.drink", at: "$home", discharges: ["$counter"]),
                    ]),
                ],
                max_duration: Minutes(120),
            ),
            "#,
        )
        .unwrap();
        let task = &reg.tasks["test.alles"];
        assert_eq!(
            task.bind_at_start["shop"],
            BindingSource::BestPlaceOfType("bakery".into())
        );
        assert_eq!(task.steps.len(), 4);
        assert!(matches!(&task.steps[3], StepDef::FirstOf(alts) if alts.len() == 2));
    }

    /// Das Ziel einer Runde ist ein Ort; ohne Objekttyp mit dem Tag fände sie nie
    /// einen, die Meldung nennt Task, Binding und Tag (Issue #79).
    #[test]
    fn visited_place_needs_a_tagged_object_type() {
        let task = |tag: &str| {
            with_tasks(&format!(
                r#"
                Task(
                    id: "test.runde",
                    bind_at_start: {{ "zone": LeastRecentlyVisitedPlace("{tag}") }},
                    steps: [ GoTo("$zone") ],
                    max_duration: Minutes(30),
                ),
                "#
            ))
        };
        let reg = task("public_outdoor").unwrap();
        assert_eq!(
            reg.tasks["test.runde"].bind_at_start["zone"],
            BindingSource::LeastRecentlyVisitedPlace("public_outdoor".into())
        );
        let message = task("nirgends").unwrap_err().to_string();
        for part in ["test.runde", "`zone`", "`nirgends`"] {
            assert!(message.contains(part), "{message}");
        }
    }

    /// Abnahme #47: Ein ungesetztes `$binding` wird mit lesbarer Meldung
    /// abgelehnt.
    #[test]
    fn rejects_unset_binding_with_readable_message() {
        let err = with_tasks(
            r#"
            Task(
                id: "test.ungesetzt",
                bind_at_start: { "shop": BestPlaceOfType("bakery") },
                steps: [
                    GoTo("$shop"),
                    Interact(id: "faucet.drink", at: "$goods"),
                ],
                max_duration: Minutes(30),
            ),
            "#,
        )
        .unwrap_err();
        let (id, reason) = invalid_parts(err);
        assert_eq!(id, "test.ungesetzt");
        assert_eq!(
            reason,
            "Schritt 2 (Interact) liest `$goods`, bevor es gesetzt ist"
        );

        // Gesetzt erst von einem späteren Schritt: ebenfalls abgelehnt.
        let err = with_tasks(
            r#"
            Task(
                id: "test.zu_spaet",
                bind_at_start: { "home": Home },
                steps: [
                    GoTo("$tap"),
                    Interact(id: "faucet.drink", at: "$home", bind: "tap"),
                ],
                max_duration: Minutes(30),
            ),
            "#,
        )
        .unwrap_err();
        assert_eq!(
            invalid_parts(err).1,
            "Schritt 1 (GoTo) liest `$tap`, bevor es gesetzt ist"
        );

        // Ohne `$` ist es kein Verweis.
        let err = with_tasks(
            r#"Task(id: "test.ohne", bind_at_start: { "home": Home },
                    steps: [ GoTo("home") ], max_duration: Minutes(5))"#,
        )
        .unwrap_err();
        assert!(invalid_parts(err).1.contains("kein Binding-Verweis"));
    }

    /// Ein Binding, das nur eine Alternative setzt, gilt danach nicht als
    /// gesetzt; eine eigene Kompensation darf das eigene `bind` lesen.
    #[test]
    fn first_of_sets_only_common_bindings() {
        let err = with_tasks(
            r#"
            Task(
                id: "test.zweig",
                bind_at_start: { "home": Home },
                steps: [
                    FirstOf([
                        Interact(id: "faucet.drink", at: "$home", bind: "tap"),
                        GoTo("$home"),
                    ]),
                    GoTo("$tap"),
                ],
                max_duration: Minutes(30),
            ),
            "#,
        )
        .unwrap_err();
        assert_eq!(
            invalid_parts(err).1,
            "Schritt 2 (GoTo) liest `$tap`, bevor es gesetzt ist"
        );
        with_tasks(
            r#"
            Task(
                id: "test.beide",
                bind_at_start: { "home": Home },
                steps: [
                    FirstOf([
                        Interact(id: "faucet.drink", at: "$home", bind: "tap",
                                 compensate: Test("$tap")),
                        Interact(id: "faucet.wash_hands", at: "$home", bind: "tap"),
                    ]),
                    Interact(id: "faucet.wash_hands", at: "$tap", discharges: ["$tap"]),
                ],
                max_duration: Minutes(30),
            ),
            "#,
        )
        .unwrap();
    }

    /// `Wait(until: ObjectFlag(…))` braucht ein Objekt-Binding und ein Flag,
    /// das ein Objekttyp kennt; nach `FirstOf` mit verschiedenen Arten bleibt
    /// das Binding offen und wird angenommen.
    #[test]
    fn wait_needs_object_binding_and_known_flag() {
        let wait = |bind_at_start: &str, steps: &str| {
            with_tasks(&format!(
                r#"Task(id: "test.warten", bind_at_start: {{ {bind_at_start} }},
                        steps: [ {steps} ], max_duration: Minutes(30))"#
            ))
        };
        let err = wait(
            r#""home": Home"#,
            r#"Wait(until: ObjectFlag("$home", "broken", false), timeout: Minutes(5))"#,
        )
        .unwrap_err();
        assert_eq!(
            invalid_parts(err).1,
            "Schritt 1 (Wait): `$home` ist ein Ort, ObjectFlag braucht ein Objekt"
        );
        let err = wait(
            r#""home": Home"#,
            r#"Interact(id: "faucet.drink", at: "$home", bind: "tap"),
               Wait(until: ObjectFlag("$tap", "borken", true), timeout: Minutes(5))"#,
        )
        .unwrap_err();
        assert_eq!(
            invalid_parts(err).1,
            "Schritt 2 (Wait): kein Objekttyp hat das Flag `borken` (Bool in `state`)"
        );
        wait(
            r#""home": Home"#,
            r#"Interact(id: "faucet.drink", at: "$home", bind: "tap"),
               Wait(until: ObjectFlag("$tap", "broken", true), timeout: Minutes(5))"#,
        )
        .unwrap();
        // Ort in einer Alternative, Objekt in der anderen: offen, angenommen.
        wait(
            r#""home": Home, "x": Home"#,
            r#"FirstOf([
                   Interact(id: "faucet.drink", at: "$home", bind: "x"),
                   GoTo("$home"),
               ]),
               Wait(until: ObjectFlag("$x", "broken", false), timeout: Minutes(5))"#,
        )
        .unwrap();
    }

    /// Issue #54, Entwurf 2.4, 7.1: `Order` braucht ein Objekt-Binding (oder
    /// eine Eingabe), als Kompensation nur `CancelOrder` mit demselben Ziel;
    /// `CancelOrder` gibt es nur an `Order`. `defect.order_repair` lädt.
    #[test]
    fn order_needs_object_and_cancel_order_matches() {
        let reg = content();
        let task = &reg.tasks["defect.order_repair"];
        assert_eq!(task.inputs, vec!["object".to_owned()]);
        assert_eq!(
            task.steps[0],
            StepDef::Order {
                at: "$object".into(),
                compensate: Some(CompensationDef::CancelOrder("$object".into())),
            }
        );
        assert_eq!(task.steps[0].kind_name(), "Order");
        assert_eq!(
            CompensationDef::CancelOrder("$object".into()).target(),
            "$object"
        );
        let order = |steps: &str| {
            with_tasks(&format!(
                r#"Task(id: "test.auftrag", bind_at_start: {{ "home": Home }},
                        steps: [ {steps} ], max_duration: Minutes(30))"#
            ))
        };
        let tap = r#"Interact(id: "faucet.drink", at: "$home", bind: "tap"), "#;
        order(&format!(
            r#"{tap}Order(at: "$tap", compensate: CancelOrder("$tap")),
               Wait(until: ObjectFlag("$tap", "broken", false), timeout: Minutes(5))"#
        ))
        .unwrap();
        order(&format!(r#"{tap}Order(at: "$tap")"#)).unwrap();
        let reason = |steps: &str| invalid_parts(order(steps).unwrap_err()).1;
        assert_eq!(
            reason(r#"Order(at: "$home")"#),
            "Schritt 1 (Order): `$home` ist ein Ort, Order braucht ein Objekt"
        );
        assert_eq!(
            reason(&format!(
                r#"{tap}Interact(id: "faucet.drink", at: "$home", bind: "tap2"),
                   Order(at: "$tap", compensate: CancelOrder("$tap2"))"#
            )),
            "Schritt 3 (Order): CancelOrder(\"$tap2\") muss das Ziel `$tap` dieses \
             Schritts nennen"
        );
        assert_eq!(
            reason(&format!(
                r#"{tap}Order(at: "$tap", compensate: ReturnGoods("$tap"))"#
            )),
            "Schritt 2 (Order): als Kompensation ist nur CancelOrder erlaubt, nicht \
             `ReturnGoods(\"$tap\")`"
        );
        assert_eq!(
            reason(
                r#"Interact(id: "faucet.drink", at: "$home", bind: "tap",
                            compensate: CancelOrder("$tap"))"#
            ),
            "Schritt 1 (Interact): CancelOrder nur an einem Order-Schritt"
        );
        assert!(reason(r#"Order(at: "$nix")"#).contains("bevor es gesetzt ist"));
    }

    /// Interaktions-IDs und -Tags müssen existieren, `max_duration` > 0.
    #[test]
    fn rejects_unknown_interactions_tags_and_zero_duration() {
        let task = |step: &str, max: &str| {
            format!(
                r#"Task(id: "test.x", bind_at_start: {{ "home": Home }},
                        steps: [ {step} ], max_duration: {max})"#
            )
        };
        let err = with_tasks(&task(
            r#"Interact(id: "gibt.es_nicht", at: "$home")"#,
            "Minutes(5)",
        ))
        .unwrap_err();
        assert!(
            invalid_parts(err)
                .1
                .contains("unbekannte Interaktion `gibt.es_nicht`")
        );
        let err = with_tasks(&task(
            r#"Interact(tag: "kein_tag", at: "$home")"#,
            "Minutes(5)",
        ))
        .unwrap_err();
        assert!(
            invalid_parts(err)
                .1
                .contains("keine Interaktion mit Tag `kein_tag`")
        );
        let err = with_tasks(&task(
            r#"Interact(id: "faucet.drink", tag: "drink", at: "$home")"#,
            "Minutes(5)",
        ))
        .unwrap_err();
        assert!(
            invalid_parts(err)
                .1
                .contains("genau eines von `id` und `tag`")
        );
        let err = with_tasks(&task(r#"GoTo("$home")"#, "Minutes(0)")).unwrap_err();
        assert!(
            invalid_parts(err)
                .1
                .contains("max_duration muss größer als null")
        );
        // Kollision mit dem impliziten Ein-Schritt-Task einer Interaktion.
        let err = with_tasks(
            r#"Task(id: "faucet.drink", bind_at_start: { "home": Home },
                    steps: [ GoTo("$home") ], max_duration: Minutes(5))"#,
        )
        .unwrap_err();
        assert!(invalid_parts(err).1.contains("schon eine Interaktion"));
    }

    /// Untertasks: Eingaben müssen genau übergeben werden, Kreise sind verboten.
    #[test]
    fn checks_subtask_inputs_and_cycles() {
        let err = with_tasks(
            r#"Task(id: "test.ohne_eingabe", bind_at_start: { "home": Home },
                    steps: [ SubTask(task: "hygiene.wash_hands_at") ],
                    max_duration: Minutes(5))"#,
        )
        .unwrap_err();
        assert!(invalid_parts(err).1.contains("Eingabe `place`"));
        let err = with_tasks(
            r#"Task(id: "test.fremde_eingabe", bind_at_start: { "home": Home },
                    steps: [ SubTask(task: "hygiene.wash_hands_at",
                                     pass: { "place": "$home", "food": "$home" }) ],
                    max_duration: Minutes(5))"#,
        )
        .unwrap_err();
        assert!(invalid_parts(err).1.contains("keine Eingabe `food`"));
        let err = with_tasks(
            r#"Task(id: "test.a", bind_at_start: { "home": Home },
                    steps: [ SubTask(task: "test.b") ], max_duration: Minutes(5)),
               Task(id: "test.b", bind_at_start: { "home": Home },
                    steps: [ FirstOf([ SubTask(task: "test.a") ]) ],
                    max_duration: Minutes(5))"#,
        )
        .unwrap_err();
        let (_, reason) = invalid_parts(err);
        assert!(
            reason.contains("SubTask-Kreis: test.a → test.b → test.a"),
            "{reason}"
        );
    }

    /// Schrittart `Queue` (Issue #48): Format, Kurzname und Art des
    /// gebundenen Objekts. `bind` setzt ein Objekt-Binding, das `Wait`
    /// danach lesen darf.
    #[test]
    fn parses_queue_step_and_binds_served_object() {
        let reg = with_tasks(
            r#"
            Task(
                id: "test.anstehen",
                bind_at_start: { "shop": BestPlaceOfType("bakery") },
                advertises: { "hunger": 35 },
                allowed_in: ["eat"],
                steps: [
                    Queue(at: "$shop", serves: "counter.handover", bind: "counter"),
                    Wait(until: ObjectFlag("$counter", "broken", false), timeout: Minutes(5)),
                    Interact(id: "counter.handover", at: "$counter"),
                ],
                max_duration: Minutes(45),
            ),
            "#,
        )
        .unwrap();
        let step = &reg.tasks["test.anstehen"].steps[0];
        assert_eq!(
            step,
            &StepDef::Queue {
                at: "$shop".into(),
                serves: "counter.handover".into(),
                bind: Some("counter".into()),
            }
        );
        assert_eq!(step.kind_name(), "Queue");
        // `bind` ist optional.
        with_tasks(
            r#"Task(id: "test.ohne_bind", bind_at_start: { "shop": BestPlaceOfType("bakery") },
                    steps: [ Queue(at: "$shop", serves: "counter.handover") ],
                    max_duration: Minutes(5))"#,
        )
        .unwrap();
    }

    /// Ladeprüfung von `Queue`: bekannte Interaktion, gesetztes `at`,
    /// gültiger Binding-Name; Meldungen im Muster der anderen Schrittarten.
    #[test]
    fn rejects_invalid_queue_steps_with_readable_message() {
        let task = |steps: &str| {
            with_tasks(&format!(
                r#"Task(id: "test.schlange", bind_at_start: {{ "shop": BestPlaceOfType("bakery") }},
                        steps: [ {steps} ], max_duration: Minutes(30))"#
            ))
        };
        let err = task(r#"Queue(at: "$shop", serves: "gibt.es_nicht")"#).unwrap_err();
        let (id, reason) = invalid_parts(err);
        assert_eq!(id, "test.schlange");
        assert_eq!(
            reason,
            "Schritt 1 (Queue): unbekannte Interaktion `gibt.es_nicht`"
        );
        let err = task(r#"Queue(at: "$laden", serves: "counter.handover")"#).unwrap_err();
        assert_eq!(
            invalid_parts(err).1,
            "Schritt 1 (Queue) liest `$laden`, bevor es gesetzt ist"
        );
        let err = task(r#"Queue(at: "shop", serves: "counter.handover")"#).unwrap_err();
        assert!(invalid_parts(err).1.contains("kein Binding-Verweis"));
        for name in ["$counter", "", "a$b"] {
            let err = task(&format!(
                r#"Queue(at: "$shop", serves: "counter.handover", bind: "{name}")"#
            ))
            .unwrap_err();
            assert_eq!(
                invalid_parts(err).1,
                format!("Schritt 1 (Queue): ungültiger Binding-Name `{name}`")
            );
        }
        // Ohne `bind` ist nichts gebunden: Ein späterer Verweis fällt auf.
        let err = task(
            r#"Queue(at: "$shop", serves: "counter.handover"),
               Interact(id: "counter.handover", at: "$counter")"#,
        )
        .unwrap_err();
        assert_eq!(
            invalid_parts(err).1,
            "Schritt 2 (Interact) liest `$counter`, bevor es gesetzt ist"
        );
    }

    /// Der Validator meldet einen fehlerhaften `Queue`-Schritt unter Regel 7
    /// (Verweise) im Bereich `tasks.ron`, wie die anderen Task-Befunde.
    #[test]
    fn validator_reports_queue_findings() {
        let mut reg = content();
        reg.load_tasks_str(
            r#"#![enable(implicit_some)]
            TasksFile(tasks: [
                Task(id: "test.schlange", bind_at_start: { "shop": BestPlaceOfType("bakery") },
                     steps: [ Queue(at: "$shop", serves: "gibt.es_nicht") ],
                     max_duration: Minutes(30)),
            ])"#,
        )
        .unwrap();
        let mut issues = Issues::default();
        reg.check(&mut issues);
        let issue = issues
            .0
            .iter()
            .find(|i| i.error.to_string().contains("(Queue)"))
            .expect("Befund zum Queue-Schritt");
        assert_eq!(issue.rule, Rule::References);
        assert_eq!(issue.scope, TASKS);
    }

    /// Einkauf im Testfixture mit Waren (Issue #49, Entwurf 2.4).
    const BUY: &str = r#"
        Interact(id: "goods.take_bread", at: "$shop", bind: "goods",
                 compensate: ReturnGoods("$goods")),
        Queue(at: "$shop", serves: "checkout.pay", bind: "counter"),
        Interact(id: "checkout.pay", at: "$counter", discharges: ["$goods"]),
        GoTo("$home"),
        FirstOf([
            Interact(id: "food.eat", at: "$home"),
            Interact(id: "pantry.store", at: "$home"),
        ])"#;

    /// Nimmt Brot (mit Rückgabe) als ersten Schritt.
    const TAKE: &str = r#"Interact(id: "goods.take_bread", at: "$shop", bind: "goods",
                                    compensate: ReturnGoods("$goods"))"#;

    fn with_goods_task(conditions: &str, steps: &str) -> Result<Registry, ContentError> {
        let mut reg = crate::goods::fixture();
        reg.load_tasks_str(&format!(
            "#![enable(implicit_some)]\nTasksFile(tasks: [Task(id: \"test.einkauf\", \
             bind_at_start: {{ \"shop\": BestPlaceOfType(\"bakery\"), \"home\": Home }}, \
             conditions: [{conditions}], steps: [{steps}], max_duration: Minutes(120))])"
        ))?;
        reg.validate()?;
        Ok(reg)
    }

    fn goods_reason(conditions: &str, steps: &str) -> String {
        let (id, reason) = invalid_parts(with_goods_task(conditions, steps).unwrap_err());
        assert_eq!(id, "test.einkauf");
        reason
    }

    /// Der Einkauf aus dem Entwurf lädt: Waren-Binding mit `ReturnGoods`,
    /// Kasse am Objekt aus der Schlange, Öffnungs- und Personalbedingung.
    #[test]
    fn loads_purchase_task_with_goods_binding() {
        let reg = with_goods_task(
            r#"AdmissionOpenOnArrival("$shop"), StaffOnDuty("$shop")"#,
            BUY,
        )
        .unwrap();
        let task = &reg.tasks["test.einkauf"];
        assert_eq!(
            task.conditions,
            vec![
                TaskCondition::AdmissionOpenOnArrival("$shop".into()),
                TaskCondition::StaffOnDuty("$shop".into()),
            ]
        );
        let StepDef::Interact { compensate, .. } = &task.steps[0] else {
            panic!("erster Schritt ist kein Interact");
        };
        assert_eq!(
            compensate,
            &Some(CompensationDef::ReturnGoods("$goods".into()))
        );
        assert_eq!(compensate.as_ref().unwrap().target(), "$goods");
        // Per Tag gilt dasselbe, wenn alle Interaktionen des Tags Ware nehmen.
        with_goods_task(
            "",
            r#"Interact(tag: "goods.take_bread", at: "$shop", bind: "goods",
                        compensate: ReturnGoods("$goods"))"#,
        )
        .unwrap();
    }

    /// Öffnung und Personal lesen einen Laden aus `bind_at_start`.
    #[test]
    fn shop_conditions_need_a_shop_from_bind_at_start() {
        assert_eq!(
            goods_reason(r#"AdmissionOpenOnArrival("$home")"#, BUY),
            "AdmissionOpenOnArrival(\"$home\") braucht einen Laden aus bind_at_start \
             (`$name` mit BestPlaceOfType)"
        );
        assert!(goods_reason(r#"StaffOnDuty("shop")"#, BUY).starts_with("StaffOnDuty(\"shop\")"));
        assert!(goods_reason(r#"StaffOnDuty("$laden")"#, BUY).contains("bind_at_start"));
    }

    /// Wer Ware nimmt, registriert `ReturnGoods` auf genau dieses Binding;
    /// `ReturnGoods` braucht ein Waren-Binding.
    #[test]
    fn taking_goods_requires_return_goods() {
        let expected = "Schritt 1 (Interact): Ware genommen ohne `bind` und \
                        `compensate: ReturnGoods(\"$<bind>\")`";
        for step in [
            r#"Interact(id: "goods.take_bread", at: "$shop")"#,
            r#"Interact(id: "goods.take_bread", at: "$shop", bind: "goods")"#,
            r#"Interact(id: "goods.take_bread", at: "$shop", bind: "goods",
                        compensate: Test("$goods"))"#,
            r#"Interact(id: "goods.take_bread", at: "$shop", bind: "goods",
                        compensate: ReturnGoods("$shop"))"#,
        ] {
            assert_eq!(goods_reason("", step), expected, "{step}");
        }
        assert_eq!(
            goods_reason(
                "",
                r#"Interact(id: "faucet.drink", at: "$home", bind: "tap",
                            compensate: ReturnGoods("$tap"))"#
            ),
            "Schritt 1 (Interact): ReturnGoods braucht ein Waren-Binding, `$tap` ist keins"
        );
    }

    /// Ein Waren-Binding ist kein Ort und kein Objekt (in #49).
    #[test]
    fn goods_binding_is_no_place() {
        for (step, kind) in [
            (r#"GoTo("$goods")"#, "GoTo"),
            (r#"Interact(id: "food.eat", at: "$goods")"#, "Interact"),
            (r#"Queue(at: "$goods", serves: "checkout.pay")"#, "Queue"),
            (
                r#"Wait(until: ObjectFlag("$goods", "broken", false), timeout: Minutes(5))"#,
                "Wait",
            ),
            (
                r#"SubTask(task: "hygiene.wash_hands_at", pass: { "place": "$goods" })"#,
                "SubTask",
            ),
        ] {
            assert_eq!(
                goods_reason("", &format!("{TAKE}, {step}")),
                format!("Schritt 2 ({kind}): `$goods` ist eine Ware, kein Ort und kein Objekt"),
                "{step}"
            );
        }
    }

    /// Die Kasse (`PayForGoods`) liest das bediente Objekt einer Schlange,
    /// keinen Ort und kein anderes Objekt.
    #[test]
    fn checkout_needs_object_from_queue() {
        assert_eq!(
            goods_reason(
                "",
                &format!(r#"{TAKE}, Interact(id: "checkout.pay", at: "$shop")"#)
            ),
            "Schritt 2 (Interact): PayForGoods braucht in `at` das bediente Objekt einer \
             Schlange (`Queue(bind)`), nicht `$shop`"
        );
        let reason = goods_reason(
            "",
            &format!(
                r#"{TAKE}, Interact(id: "counter.handover", at: "$shop", bind: "theke"),
                   Interact(id: "checkout.pay", at: "$theke")"#
            ),
        );
        assert!(
            reason.starts_with("Schritt 3 (Interact): PayForGoods"),
            "{reason}"
        );
        // Nach `FirstOf` aus Schlange und anderem Objekt ist es ein Objekt,
        // aber nicht mehr sicher das der Schlange.
        let reason = goods_reason(
            "",
            &format!(
                r#"{TAKE}, FirstOf([
                       Queue(at: "$shop", serves: "checkout.pay", bind: "counter"),
                       Interact(id: "counter.handover", at: "$shop", bind: "counter"),
                   ]),
                   Wait(until: ObjectFlag("$counter", "broken", false), timeout: Minutes(5)),
                   Interact(id: "checkout.pay", at: "$counter")"#
            ),
        );
        assert!(
            reason.starts_with("Schritt 4 (Interact): PayForGoods"),
            "{reason}"
        );
    }

    /// Fügt `id` als Kopie von `from` mit genau `effects` ein.
    fn add_interaction(reg: &mut Registry, from: &str, id: &str, effects: Vec<Effect>) {
        let mut interaction = reg.interactions[from].clone();
        interaction.id = id.into();
        interaction.tags = vec![id.into()];
        interaction.effects = effects;
        reg.insert_interaction(interaction).unwrap();
    }

    /// Lädt `test.haushalt` (Wohnung `$home`, Laden `$shop`) mit `steps`.
    fn household_task(reg: &mut Registry, steps: &str) -> Result<(), ContentError> {
        reg.load_tasks_str(&format!(
            "#![enable(implicit_some)]\nTasksFile(tasks: [Task(id: \"test.haushalt\", \
             bind_at_start: {{ \"shop\": BestPlaceOfType(\"kiosk\"), \"home\": Home }}, \
             steps: [{steps}], max_duration: Minutes(120))])"
        ))?;
        reg.validate()
    }

    fn household_reason(reg: &mut Registry, steps: &str) -> String {
        invalid_parts(household_task(reg, steps).unwrap_err()).1
    }

    /// Issue #52 (Entwurf 2.8): `TakeGoodsForPantry` nimmt unbezahlte Ware
    /// wie `TakeGoods`: `bind` ist eine Ware und braucht `ReturnGoods`.
    #[test]
    fn take_goods_for_pantry_needs_return_goods() {
        let reg = || {
            let mut reg = crate::goods::fixture();
            add_interaction(
                &mut reg,
                "goods.take_bread",
                "test.take_groceries",
                vec![Effect::TakeGoodsForPantry {
                    good: "groceries".into(),
                    max_per_member: 12,
                }],
            );
            reg
        };
        assert_eq!(
            household_reason(
                &mut reg(),
                r#"Interact(id: "test.take_groceries", at: "$shop", bind: "goods")"#
            ),
            "Schritt 1 (Interact): Ware genommen ohne `bind` und \
             `compensate: ReturnGoods(\"$<bind>\")`"
        );
        let take = r#"Interact(id: "test.take_groceries", at: "$shop", bind: "goods",
                               compensate: ReturnGoods("$goods"))"#;
        household_task(&mut reg(), take).unwrap();
        assert!(
            household_reason(&mut reg(), &format!(r#"{take}, GoTo("$goods")"#))
                .ends_with("`$goods` ist eine Ware, kein Ort und kein Objekt"),
        );
    }

    /// Issue #52 (Entwurf 2.8, W4): Eigene Ware aus dem Kühlschrank und
    /// erhaltene Ware binden einen Posten, ohne Kompensation.
    #[test]
    fn own_and_received_goods_bind_items_without_compensation() {
        let reg = || {
            let mut reg = crate::goods::fixture();
            crate::goods::add_unsold_good(&mut reg, "test_parcel");
            add_interaction(
                &mut reg,
                "pantry.store",
                "test.pantry_take",
                vec![Effect::TakeOwnGoods("food".into())],
            );
            add_interaction(
                &mut reg,
                "pantry.store",
                "test.receive",
                vec![Effect::ReceiveGoods {
                    good: "test_parcel".into(),
                    per_member: 12,
                }],
            );
            reg
        };
        for id in ["test.pantry_take", "test.receive"] {
            let step = format!(r#"Interact(id: "{id}", at: "$home", bind: "zutat")"#);
            household_task(&mut reg(), &step).unwrap();
            let reason = household_reason(&mut reg(), &format!(r#"{step}, GoTo("$zutat")"#));
            assert!(
                reason.ends_with("`$zutat` ist eine Ware, kein Ort und kein Objekt"),
                "{id}: {reason}"
            );
        }
        // Ohne Waren-Bindung bindet `bind` ein Objekt.
        household_task(
            &mut reg(),
            r#"Interact(id: "pantry.store", at: "$home", bind: "fach"), GoTo("$fach")"#,
        )
        .unwrap();
    }

    /// Ein Task mit `household` liest sich aus RON; ohne bleibt es `None`.
    #[test]
    fn household_kind_parses() {
        let file: TasksFile = ron::from_str(
            r#"#![enable(implicit_some)]
            TasksFile(tasks: [
                Task(id: "a", household: Groceries, steps: [GoTo("$x")], max_duration: Minutes(5)),
                Task(id: "b", household: FoodBank, steps: [GoTo("$x")], max_duration: Minutes(5)),
                Task(id: "c", steps: [GoTo("$x")], max_duration: Minutes(5)),
            ])"#,
        )
        .unwrap();
        let kinds: Vec<_> = file.tasks.iter().map(|t| t.household).collect();
        assert_eq!(
            kinds,
            [
                Some(HouseholdKind::Groceries),
                Some(HouseholdKind::FoodBank),
                None
            ]
        );
        assert_eq!(HouseholdKind::Groceries.hash_tag(), 0);
        assert_eq!(HouseholdKind::FoodBank.hash_tag(), 1);
    }

    /// Prüft `steps` nach `Interact(id: "goods.take_bread", …, bind: "goods")`
    /// im Content mit den Interaktionen `extra` (Kopien von `item.*` und
    /// anderen mit eigenem Tag).
    fn item_reason(steps: &str) -> Option<String> {
        let mut reg = crate::goods::fixture();
        for (from, id) in [
            ("item.put_down", "test.put_down"),
            ("item.put_into", "test.put_into"),
            ("faucet.drink", "test.drink"),
        ] {
            let mut copy = reg.interactions[from].clone();
            copy.id = id.into();
            copy.tags = vec!["test".into()];
            reg.insert_interaction(copy).unwrap();
        }
        reg.load_tasks_str(&format!(
            r#"#![enable(implicit_some)]
            TasksFile(tasks: [Task(id: "test.gegenstand",
                bind_at_start: {{ "shop": BestPlaceOfType("bakery"), "home": Home }},
                steps: [ {TAKE}, {steps} ],
                max_duration: Minutes(30))])"#
        ))
        .unwrap();
        reg.validate().err().map(|err| invalid_parts(err).1)
    }

    /// Abnahme #79: Gegenstands-Interaktionen lesen den Gegenstand in `at`,
    /// das Einlegen den Behälter in `at` und den Gegenstand in `item`; `bind`
    /// bindet wieder den Gegenstand.
    #[test]
    fn item_steps_read_the_item() {
        for steps in [
            r#"Interact(id: "item.stow", at: "$goods")"#,
            r#"Interact(id: "item.consume", at: "$goods", bind: "rest"),
               Interact(id: "item.discard", at: "$rest")"#,
            r#"Interact(id: "item.put_into", at: "$home", item: "$goods", bind: "x"),
               Interact(id: "item.pick_up", at: "$x")"#,
            r#"Interact(id: "faucet.drink", at: "$home", bind: "tap"),
               Interact(id: "item.put_into", at: "$tap", item: "$goods")"#,
        ] {
            assert_eq!(item_reason(steps), None, "{steps}");
        }
        for (step, expected) in [
            (
                r#"Interact(id: "item.stow", at: "$home")"#,
                "`at` braucht einen Gegenstand, `$home` ist keiner",
            ),
            (
                r#"Interact(id: "item.put_into", at: "$home")"#,
                "PutItemInto braucht den Gegenstand in `item` und den Behälter in `at`",
            ),
            (
                r#"Interact(id: "item.put_into", at: "$goods", item: "$goods")"#,
                "`$goods` ist eine Ware, kein Ort und kein Objekt",
            ),
            (
                r#"Interact(id: "item.put_into", at: "$home", item: "$shop")"#,
                "`item` braucht einen Gegenstand, `$shop` ist keiner",
            ),
            (
                r#"Interact(id: "item.stow", at: "$goods", item: "$goods")"#,
                "`item` gibt es nur mit PutItemInto",
            ),
            (
                r#"Interact(id: "faucet.drink", at: "$home", item: "$goods")"#,
                "`item` gibt es nur mit PutItemInto",
            ),
        ] {
            let reason = item_reason(step).expect(step);
            assert_eq!(
                reason,
                format!("Schritt 2 (Interact): {expected}"),
                "{step}"
            );
        }
        assert_eq!(
            item_reason(r#"Interact(id: "item.stow", at: "$nichts")"#).unwrap(),
            "Schritt 2 (Interact) liest `$nichts`, bevor es gesetzt ist"
        );
    }

    /// Ein Tag an Gegenstands- und anderen Interaktionen meint am Gegenstand
    /// nur jene, am Ort und am Objekt nur diese. Sonst änderte `leisure` an
    /// `item.pick_up` jeden Schritt `Interact(tag: "leisure", …)`.
    #[test]
    fn tag_separates_items_from_objects() {
        for step in [
            // Ohne die Trennung wäre der Tag mit und ohne Waren-Bindung
            // gemischt.
            r#"Interact(tag: "test", at: "$home", bind: "tap"),
               Interact(id: "faucet.drink", at: "$tap")"#,
            r#"Interact(tag: "test", at: "$goods", bind: "x"),
               Interact(id: "item.pick_up", at: "$x")"#,
            r#"Interact(tag: "test", at: "$home", item: "$goods", bind: "x"),
               Interact(id: "item.pick_up", at: "$x")"#,
            r#"Interact(tag: "leisure", at: "$home")"#,
        ] {
            assert_eq!(item_reason(step), None, "{step}");
        }
        assert_eq!(
            item_reason(r#"Interact(tag: "eat", at: "$goods")"#).unwrap(),
            "Schritt 2 (Interact): keine Gegenstands-Interaktion mit Tag `eat`"
        );
    }

    /// Per Tag: Alle Interaktionen nehmen Ware oder keine.
    #[test]
    fn interaction_tag_mixed_with_and_without_take_goods_is_rejected() {
        let mut reg = crate::goods::fixture();
        for id in ["goods.take_bread", "food.eat"] {
            reg.interactions
                .get_mut(id)
                .unwrap()
                .tags
                .push("einkauf".into());
        }
        reg.load_tasks_str(
            r#"#![enable(implicit_some)]
            TasksFile(tasks: [Task(id: "test.einkauf",
                bind_at_start: { "shop": BestPlaceOfType("bakery") },
                steps: [ Interact(tag: "einkauf", at: "$shop") ],
                max_duration: Minutes(10))])"#,
        )
        .unwrap();
        let (_, reason) = invalid_parts(reg.validate().unwrap_err());
        assert_eq!(
            reason,
            "Schritt 1 (Interact): Tag `einkauf` gemischt mit und ohne Waren-Bindung \
             (TakeGoods, TakeGoodsForPantry, TakeOwnGoods, ReceiveGoods)"
        );
    }

    /// Die Bausteine für das Trinken am Kiosk laden zusammen.
    #[test]
    fn weighted_choice_and_new_bindings_load() {
        with_tasks(
            r#"
            Task(
                id: "test.trinken",
                bind_at_start: { "drink": CarriedGoods("deposit"), "front": FrontOf("kiosk") },
                conditions: [ MoneyAtLeast(5000) ],
                steps: [
                    GoTo("$front"),
                    WeightedOf(rule: "empties", steps: [
                        Interact(id: "item.put_into", at: "$front", item: "$drink"),
                        Interact(id: "item.put_down", at: "$drink"),
                        Interact(id: "item.discard", at: "$drink"),
                        GoTo("$front"),
                    ]),
                ],
                max_duration: Minutes(30),
            ),
            "#,
        )
        .unwrap();
    }

    /// Fehler in den neuen Bausteinen haben je einen lesbaren Befund.
    #[test]
    fn weighted_choice_and_new_bindings_are_checked() {
        let go = r#"GoTo("$home")"#;
        let three = format!("[{go}, {go}, {go}]");
        let wash = r#"Interact(id: "faucet.wash_hands", at: "$home")"#;
        for (bind, conditions, step, expected) in [
            (
                r#""front": FrontOf(" ")"#,
                "",
                go.to_owned(),
                "FrontOf für `front` ohne Raumtyp",
            ),
            (
                r#""x": StoredGoods("nix")"#,
                "",
                go.to_owned(),
                "StoredGoods für `x`: keine Ware mit Tag `nix`",
            ),
            (
                r#""x": DrinkingSpot("nix")"#,
                "",
                go.to_owned(),
                "DrinkingSpot für `x`: kein Objekttyp mit Tag `nix`",
            ),
            (
                r#""x": CarriedGoods("nix")"#,
                "",
                go.to_owned(),
                "keine Ware mit Tag `nix`",
            ),
            (
                r#""x": CarriedGoods("deposit")"#,
                "",
                r#"GoTo("$x")"#.to_owned(),
                "`$x` ist eine Ware",
            ),
            (
                "",
                "MoneyAtLeast(-1)",
                go.to_owned(),
                "darf nicht negativ sein",
            ),
            (
                "",
                "",
                format!(r#"WeightedOf(rule: "drunk", steps: {three})"#),
                "unbekannte Regel `drunk`",
            ),
            (
                "",
                "",
                format!(r#"WeightedOf(rule: "drink", steps: [{go}, {go}])"#),
                "Regel `drink` hat 3 Zeilen für 2 Alternativen",
            ),
            (
                "",
                "",
                r#"WeightedOf(rule: "drink", steps: [])"#.to_owned(),
                "mindestens eine Alternative nötig",
            ),
            (
                "",
                "",
                format!(r#"WeightedOf(rule: "empties", steps: [{go}, {go}, {go}, {wash}])"#),
                "die letzte Alternative von `empties` muss immer gelingen (GoTo)",
            ),
            (
                "",
                "",
                format!(r#"FirstOf([WeightedOf(rule: "drink", steps: {three})])"#),
                "(FirstOf): WeightedOf nur als direkter Schritt",
            ),
            (
                "",
                "",
                format!(
                    r#"WeightedOf(rule: "drink", steps:
                        [{go}, WeightedOf(rule: "drink", steps: {three}), {go}])"#
                ),
                "(WeightedOf): WeightedOf nur als direkter Schritt",
            ),
            // Wie bei `FirstOf` gilt danach nur, was jede Alternative setzt.
            (
                "",
                "",
                format!(
                    r#"WeightedOf(rule: "drink", steps:
                        [{go}, {go}, Interact(id: "faucet.drink", at: "$home", bind: "tap")]),
                       GoTo("$tap")"#
                ),
                "Schritt 2 (GoTo) liest `$tap`, bevor es gesetzt ist",
            ),
        ] {
            let err = with_tasks(&format!(
                r#"Task(id: "test.fehler", bind_at_start: {{ "home": Home, {bind} }},
                        conditions: [{conditions}], steps: [ {step} ], max_duration: Minutes(5))"#
            ))
            .unwrap_err();
            let (id, reason) = invalid_parts(err);
            assert_eq!(id, "test.fehler");
            assert!(reason.contains(expected), "{expected}: {reason}");
        }
    }

    /// Ein SubTask-Kreis über `WeightedOf` fällt auf.
    #[test]
    fn subtask_cycle_through_weighted_choice_is_found() {
        let err = with_tasks(
            r#"
            Task(
                id: "test.kreis",
                bind_at_start: { "home": Home },
                steps: [ WeightedOf(rule: "drink", steps: [
                    SubTask(task: "test.kreis"), GoTo("$home"), GoTo("$home"),
                ]) ],
                max_duration: Minutes(5),
            ),
            "#,
        )
        .unwrap_err();
        assert!(invalid_parts(err).1.contains("SubTask-Kreis"));
    }
}
