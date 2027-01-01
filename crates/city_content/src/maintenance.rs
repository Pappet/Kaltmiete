//! Ladeprüfung der Instandhaltung (Issue #54, Entwurf 2.8 Regeln 2, 3, 4
//! und 8). Die Regeln 1, 5 und 6 stehen bei Objekttypen, Vierteln und
//! Szenarien; die Task-Regel (7) in `tasks.rs`.
//!
//! - **Regel 2:** Ein ausfallfähiger Typ (Verschleiß und `failure_below > 0`)
//!   führt `state.broken` als Bool, hat eine Interaktion mit dem Tag
//!   `repair` und einen Eintrag in `maintenance.repairs`, dessen Ersatzteil
//!   eine Ware ist.
//! - **Regel 3:** Interaktionen mit `MayModify` erlauben den Spielermodus nur
//!   mit `Gig(Repair)` oder mit eigenem Werkzeug und Ersatzteil.
//! - **Regel 4:** `maintenance` nennt nur bekannte Politiken, die Rolle des
//!   Handwerksbetriebs steht in `roles.ron`.
//! - **Regel 8:** Ausrüstung (Ersatzteile und Werkzeug) trägt keinen Tag,
//!   den ein Einlagern, Entnehmen oder Verzehren außerhalb einer Reparatur
//!   nimmt.
//! - **Reparaturweg (6.6):** Eine Interaktion, die `broken` auf `false`
//!   setzt, setzt auch den Zustand (`SetCondition`). Nur dieser Übergang
//!   führt in der Ausführung über `on_repaired`, der Auftrag und Defekt
//!   schließt.

use crate::goods::gig_steps;
use crate::objects::{ExecutionMode, StateValue};
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::rules::{Condition, Effect, GigStep};
use std::collections::BTreeSet;

/// Tag der Reparatur-Interaktionen (`repair.*`).
pub const REPAIR_TAG: &str = "repair";
/// Tag des Werkzeugs (Ware `tools`, Projektplan `InventoryHasTag("toolbox")`).
pub const TOOLBOX_TAG: &str = "toolbox";

const BALANCE: &str = "balance.ron";
const OBJECTS: &str = "objects.ron";
const INTERACTIONS: &str = "interactions.ron";
const GOODS: &str = "goods.ron";

/// Alle Befunde der Regeln 2, 3, 4 und 8 (aus `Registry::check`). Teile,
/// deren Datei in einer Test-Registry fehlt, bleiben ungeprüft.
pub(crate) fn check_maintenance(registry: &Registry, issues: &mut Issues) {
    check_failing_types(registry, issues);
    check_may_modify(registry, issues);
    check_policies(registry, issues);
    check_equipment(registry, issues);
    check_unbreaking(registry, issues);
}

fn invalid(id: &str, reason: String) -> ContentError {
    ContentError::Invalid {
        id: id.to_owned(),
        reason,
    }
}

/// Regel 2.
fn check_failing_types(registry: &Registry, issues: &mut Issues) {
    let repairs = &registry.balance.maintenance.repairs;
    for ty in registry.objects.values() {
        let wear = &ty.wear;
        let wears = wear.per_use > 0.0 || wear.per_day > 0.0;
        if !wears || wear.failure_below == 0 {
            continue;
        }
        if !matches!(ty.state.get("broken"), Some(StateValue::Bool(_))) {
            issues.push(
                Rule::Schema,
                OBJECTS,
                invalid(
                    &ty.id,
                    "kann ausfallen, führt aber kein Zustandsfeld `broken: Bool(..)`".into(),
                ),
            );
        }
        if !registry.interactions.is_empty() {
            let repairable = ty.interactions.iter().any(|id| {
                registry
                    .interactions
                    .get(id)
                    .is_some_and(|i| i.tags.iter().any(|t| t == REPAIR_TAG))
            });
            if !repairable {
                issues.push(
                    Rule::References,
                    OBJECTS,
                    invalid(
                        &ty.id,
                        format!(
                            "kann ausfallen, hat aber keine Interaktion mit Tag `{REPAIR_TAG}`"
                        ),
                    ),
                );
            }
        }
        if !repairs.contains_key(&ty.id) {
            issues.push(
                Rule::References,
                BALANCE,
                invalid(
                    &ty.id,
                    "kann ausfallen, hat aber keinen Eintrag in `maintenance.repairs`".into(),
                ),
            );
        }
    }
    if registry.goods.is_empty() {
        return;
    }
    for (type_id, repair) in repairs {
        if !registry.goods.contains_key(&repair.part) {
            issues.push(
                Rule::References,
                BALANCE,
                invalid(
                    type_id,
                    format!(
                        "`maintenance.repairs`: Ersatzteil `{}` ist keine Ware",
                        repair.part
                    ),
                ),
            );
        }
    }
}

/// Regel 3: Mit `MayModify` repariert der Spieler als Gelegenheitsjob (`Gig(Repair)`, Notiz
/// 0064) oder im eigenen Haus mit eigenen Mitteln (Notiz 0097). Ohne Job braucht es deshalb
/// Werkzeug und ein Ersatzteil, das dabei verbraucht wird.
fn check_may_modify(registry: &Registry, issues: &mut Issues) {
    for interaction in registry.interactions.values() {
        let modifies = interaction.conditions.contains(&Condition::MayModify);
        let player = interaction
            .modes
            .iter()
            .any(|m| matches!(m, ExecutionMode::PlayerActive | ExecutionMode::PlayerAuto));
        let gig = gig_steps(interaction).any(|step| step == GigStep::Repair);
        let toolbox = Condition::InventoryHasTag(TOOLBOX_TAG.into());
        let own_means = interaction.conditions.contains(&toolbox)
            && (interaction.effects.iter()).any(|e| matches!(e, Effect::ConsumeTag(_)));
        if modifies && player && !gig && !own_means {
            issues.push(
                Rule::Schema,
                INTERACTIONS,
                invalid(
                    &interaction.id,
                    "MayModify mit Spielermodus nur mit Gig(Repair) oder mit Werkzeug und \
                     Ersatzteil: sonst repariert er im eigenen Haus umsonst"
                        .into(),
                ),
            );
        }
    }
}

/// Regel 4. Ein Viertel ohne Handwerker ist kein Fehler, ebenso ein
/// Eigentümer, den kein Viertel kennt.
fn check_policies(registry: &Registry, issues: &mut Issues) {
    let maintenance = &registry.balance.maintenance;
    let known = |name: &str| maintenance.policies.contains_key(name);
    if !known(&maintenance.default_policy) {
        issues.push(
            Rule::References,
            BALANCE,
            invalid(
                "maintenance",
                format!(
                    "`default_policy` nennt die unbekannte Politik `{}`",
                    maintenance.default_policy
                ),
            ),
        );
    }
    for (owner, policy) in &maintenance.owners {
        if !known(policy) {
            issues.push(
                Rule::References,
                BALANCE,
                invalid(
                    owner,
                    format!("`maintenance.owners`: unbekannte Politik `{policy}`"),
                ),
            );
        }
    }
    let role = &maintenance.craft.role;
    if !registry.roles.is_empty() && !registry.roles.contains_key(role) {
        issues.push(
            Rule::References,
            BALANCE,
            invalid(
                "maintenance",
                format!("`maintenance.craft.role` nennt die unbekannte Rolle `{role}`"),
            ),
        );
    }
}

/// Regel 8: Kein Schritt aus #49, #51 oder #52 legt Werkzeug oder Teil ab
/// oder verzehrt es (Entwurf 6.5). Ausrüstung sind die Ersatzteile aus
/// `maintenance.repairs` und jede Ware mit Tag `toolbox`.
fn check_equipment(registry: &Registry, issues: &mut Issues) {
    if registry.goods.is_empty() {
        return;
    }
    let mut taken_tags: BTreeSet<&str> = BTreeSet::from(["food"]);
    let mut taken_goods: BTreeSet<&str> = BTreeSet::new();
    for interaction in registry.interactions.values() {
        let repair = interaction.tags.iter().any(|t| t == REPAIR_TAG);
        for effect in &interaction.effects {
            match effect {
                Effect::StoreGoods(tag) | Effect::TakeOwnGoods(tag) => {
                    taken_tags.insert(tag);
                }
                Effect::ConsumeTag(tag) if !repair => {
                    taken_tags.insert(tag);
                }
                Effect::TakeGoodsForPantry { good, .. } | Effect::ReceiveGoods { good, .. } => {
                    taken_goods.insert(good);
                }
                _ => {}
            }
        }
    }
    let parts = registry
        .balance
        .maintenance
        .repairs
        .values()
        .map(|r| r.part.as_str());
    let tools = registry
        .goods
        .values()
        .filter(|g| g.tags.iter().any(|t| t == TOOLBOX_TAG))
        .map(|g| g.id.as_str());
    let equipment: BTreeSet<&str> = parts.chain(tools).collect();
    for id in equipment {
        let Some(good) = registry.goods.get(id) else {
            continue; // Regel 2 meldet das fehlende Ersatzteil.
        };
        let clash: Vec<&str> = good
            .tags
            .iter()
            .map(String::as_str)
            .filter(|t| taken_tags.contains(t))
            .collect();
        if !clash.is_empty() || taken_goods.contains(id) {
            issues.push(
                Rule::Schema,
                GOODS,
                invalid(
                    id,
                    format!(
                        "Ausrüstung des Handwerkers mit Tags {clash:?}, die ein Einlagern, \
                         Entnehmen oder Verzehren außerhalb einer Reparatur nimmt"
                    ),
                ),
            );
        }
    }
}

/// Reparaturweg (Entwurf 6.6): `SetFlag("broken", false)` nur zusammen mit
/// `SetCondition`. Die Ausführung erkennt eine Reparatur an `SetCondition`;
/// ohne sie bliebe der Defekt am heilen Objekt offen.
fn check_unbreaking(registry: &Registry, issues: &mut Issues) {
    for interaction in registry.interactions.values() {
        let unbreaks = interaction
            .effects
            .iter()
            .any(|e| matches!(e, Effect::SetFlag(flag, false) if flag == "broken"));
        let sets_condition = interaction
            .effects
            .iter()
            .any(|e| matches!(e, Effect::SetCondition { .. }));
        if unbreaks && !sets_condition {
            issues.push(
                Rule::Schema,
                INTERACTIONS,
                invalid(
                    &interaction.id,
                    "setzt `broken` auf `false` ohne `SetCondition`: der Defekt bliebe offen"
                        .into(),
                ),
            );
        }
    }
}
