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

use crate::objects::GameDuration;
use crate::registry::{ContentError, Registry};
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
}

/// Bedingung für den ganzen Task, geprüft vor der Wahl.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TaskCondition {
    /// Bedürfnis liegt unter dem Wert (0–100).
    NeedBelow(String, f32),
    /// Der Agent hat diese Rolle.
    HasRole(String),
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
    /// Task-Ereignis protokolliert. `ReturnGoods` folgt mit 2.3,
    /// `CancelOrder` mit 2.8.
    Test(String),
}

impl CompensationDef {
    /// Binding, auf das sich die Kompensation bezieht (`"$name"`).
    pub fn target(&self) -> &str {
        match self {
            CompensationDef::Test(target) => target,
        }
    }
}

/// Ein Schritt eines Tasks. `Queue` (2.2) und `Order` (2.8) kommen als
/// weitere Varianten dazu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StepDef {
    /// Interaktion per ID oder Tag (genau eines von beiden) am gebundenen
    /// Objekt oder an einem passenden Objekt in der Einheit des gebundenen
    /// Orts (`at`).
    Interact {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        tag: Option<String>,
        at: String,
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
}

impl StepDef {
    /// Kurzname der Schrittart (für Meldungen und Ereignisse).
    pub const fn kind_name(&self) -> &'static str {
        match self {
            StepDef::Interact { .. } => "Interact",
            StepDef::GoTo(_) => "GoTo",
            StepDef::Wait { .. } => "Wait",
            StepDef::FirstOf(_) => "FirstOf",
            StepDef::SubTask { .. } => "SubTask",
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

/// Prüft alle Tasks der Registry (aus `Registry::validate`).
pub(crate) fn validate_tasks(registry: &Registry) -> Result<(), ContentError> {
    for task in registry.tasks.values() {
        validate_task(registry, task)?;
    }
    check_subtask_cycles(registry)
}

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
        }
    }
    let mut bound = BTreeSet::new();
    for (name, source) in &task.bind_at_start {
        if name.is_empty() || name.starts_with(BINDING_PREFIX) {
            return Err(invalid(
                task,
                format!("ungültiger Binding-Name `{name}` (ohne `$`)"),
            ));
        }
        if let BindingSource::BestPlaceOfType(kind) = source
            && kind.trim().is_empty()
        {
            return Err(invalid(
                task,
                format!("BestPlaceOfType für `{name}` ohne Raumtyp"),
            ));
        }
        bound.insert(name.clone());
    }
    for input in &task.inputs {
        if !bound.insert(input.clone()) {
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
        bound: &BTreeSet<String>,
    ) -> Result<(), ContentError> {
        let Some(name) = binding_name(reference) else {
            return Err(invalid(
                self.task,
                format!(
                    "{place} ({}): `{reference}` ist kein Binding-Verweis (erwartet `$name`)",
                    step.kind_name()
                ),
            ));
        };
        if bound.contains(name) {
            Ok(())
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

    fn step(
        &mut self,
        step: &StepDef,
        place: &str,
        bound: &mut BTreeSet<String>,
    ) -> Result<(), ContentError> {
        match step {
            StepDef::Interact {
                id,
                tag,
                at,
                bind,
                compensate,
                discharges,
            } => {
                match (id, tag) {
                    (Some(id), None) => {
                        if !self.registry.interactions.contains_key(id) {
                            return Err(invalid(
                                self.task,
                                format!("{place} (Interact): unbekannte Interaktion `{id}`"),
                            ));
                        }
                    }
                    (None, Some(tag)) => {
                        if !self
                            .registry
                            .interactions
                            .values()
                            .any(|i| i.tags.contains(tag))
                        {
                            return Err(invalid(
                                self.task,
                                format!("{place} (Interact): keine Interaktion mit Tag `{tag}`"),
                            ));
                        }
                    }
                    _ => {
                        return Err(invalid(
                            self.task,
                            format!("{place} (Interact): genau eines von `id` und `tag` angeben"),
                        ));
                    }
                }
                self.read(at, place, step, bound)?;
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
                    after.insert(name.clone());
                }
                if let Some(c) = compensate {
                    self.read(c.target(), place, step, &after)?;
                }
                *bound = after;
            }
            StepDef::GoTo(target) => self.read(target, place, step, bound)?,
            StepDef::Wait { until, timeout } => {
                let WaitCondition::ObjectFlag(target, _, _) = until;
                self.read(target, place, step, bound)?;
                if timeout.to_ticks() == 0 {
                    return Err(invalid(
                        self.task,
                        format!("{place} (Wait): timeout muss größer als null sein"),
                    ));
                }
            }
            StepDef::FirstOf(alternatives) => {
                if alternatives.is_empty() {
                    return Err(invalid(
                        self.task,
                        format!("{place} (FirstOf): mindestens eine Alternative nötig"),
                    ));
                }
                // Danach gilt nur, was jede Alternative setzt.
                let mut common: Option<BTreeSet<String>> = None;
                for (j, alternative) in alternatives.iter().enumerate() {
                    let mut branch = bound.clone();
                    self.step(
                        alternative,
                        &format!("{place}, Alternative {}", j + 1),
                        &mut branch,
                    )?;
                    common = Some(match common {
                        None => branch,
                        Some(c) => c.intersection(&branch).cloned().collect(),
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
                    self.read(reference, place, step, bound)?;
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
        }
        Ok(())
    }
}

/// Untertasks dürfen keinen Kreis bilden, sonst endete ein Task nie.
fn check_subtask_cycles(registry: &Registry) -> Result<(), ContentError> {
    fn calls(steps: &[StepDef], out: &mut BTreeSet<String>) {
        for step in steps {
            match step {
                StepDef::SubTask { task, .. } => {
                    out.insert(task.clone());
                }
                StepDef::FirstOf(alternatives) => calls(alternatives, out),
                _ => {}
            }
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
                    Interact(tag: "breakfast", at: "$shop", bind: "counter",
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
}
