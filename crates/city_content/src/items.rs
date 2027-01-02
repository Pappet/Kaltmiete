//! Gegenstände in der Welt: Größe, Behälter und ihre Ladeprüfungen (Issue
//! #79, Notiz 0046).
//!
//! Der Warentyp selbst steht in [`GoodsDef`](crate::GoodsDef); wo ein
//! Gegenstand liegt und wem er gehört, ist Zustand der Simulation
//! (`city_sim::goods`).

use crate::goods::{GOODS, content_goods_tag};
use crate::objects::Interaction;
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::rules::{Condition, Effect, ItemOwnership};
use serde::{Deserialize, Serialize};

/// Größenklasse eines Gegenstands; sie bestimmt, wo er getragen wird. Die
/// Ordnung ist die Größe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ItemSize {
    /// Tasche oder eine Hand.
    Small,
    /// Tasche oder eine Hand, doppeltes Volumen.
    Medium,
    /// Nur eine Hand.
    Large,
    /// Nur beide Hände.
    Bulky,
}

/// Behälter für einzelne Gegenstände an einem Objekttyp (in RON
/// `container: Some((volume: 40, public: true))`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerDef {
    /// Fassungsvermögen (Volumen der Gegenstände darin), größer als null.
    pub volume: u32,
    /// Waren-Tags, die der Behälter annimmt; leer: jeder Typ mit `size`.
    #[serde(default)]
    pub accepts: Vec<String>,
    /// Öffentlich: Der Inhalt ist herrenlos und für jeden nehmbar.
    #[serde(default)]
    pub public: bool,
}

/// Effekt auf den Gegenstand, der das Ziel der Interaktion ist
/// (`PickUpItem`, `PutDownItem`, `StowItem`, `PutItemInto`, `ConsumeItem`).
pub fn item_effect(interaction: &Interaction) -> Option<&Effect> {
    interaction.effects.iter().find(|e| is_item_effect(e))
}

const fn is_item_effect(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::PickUpItem
            | Effect::PutDownItem { .. }
            | Effect::StowItem
            | Effect::PutItemInto
            | Effect::ConsumeItem
    )
}

/// Wirkt die Interaktion auf einen Gegenstand statt an einem Slot
/// (`item.*`)? Sie hat dann genau einen [`item_effect`].
pub fn is_item_interaction(interaction: &Interaction) -> bool {
    item_effect(interaction).is_some()
}

/// Legt die Interaktion einen Gegenstand in einen Behälter? Dann nennt der
/// Taskschritt in `at` den Behälter und in `item` den Gegenstand.
pub(crate) fn puts_into_container(interaction: &Interaction) -> bool {
    matches!(item_effect(interaction), Some(Effect::PutItemInto))
}

/// Ladeprüfungen zu Resten, Behältern, Portionsware und
/// Gegenstands-Interaktionen (aus `Registry::check`).
pub(crate) fn check_items(registry: &Registry, issues: &mut Issues) {
    check_remains(registry, issues);
    check_containers(registry, issues);
    check_portions(registry, issues);
    for interaction in registry.interactions.values() {
        check_item_interaction(registry, interaction, issues);
    }
}

/// Eine Gegenstands-Interaktion hat genau eine Wirkung auf den Gegenstand,
/// dazu höchstens Bedürfnisse, und keinen Slot; kein Objekttyp bietet sie an.
/// Umgekehrt gelten Bedingungen an den Gegenstand nur in ihr.
fn check_item_interaction(registry: &Registry, interaction: &Interaction, issues: &mut Issues) {
    let mut push = |rule, reason: String| {
        let id = interaction.id.clone();
        issues.push(
            rule,
            "interactions.ron",
            ContentError::Invalid { id, reason },
        );
    };
    if !is_item_interaction(interaction) {
        for condition in &interaction.conditions {
            let name = match condition {
                Condition::ItemOwner(_) => "ItemOwner",
                Condition::CarryFree { volume: 0 } => "CarryFree ohne `volume`",
                _ => continue,
            };
            push(
                Rule::Schema,
                format!("{name} gilt nur in einer Gegenstands-Interaktion"),
            );
        }
        return;
    }
    let count = interaction
        .effects
        .iter()
        .filter(|e| is_item_effect(e))
        .count();
    if count > 1 {
        push(
            Rule::Schema,
            format!("{count} Wirkungen auf den Gegenstand; genau eine erlaubt"),
        );
    }
    if interaction.effects.iter().any(|e| {
        !is_item_effect(e) && !matches!(e, Effect::ChangeNeed(..) | Effect::ChangeNeedOverTime(..))
    }) {
        push(
            Rule::Schema,
            "Gegenstands-Interaktion mit einem Waren-, Geld- oder Objekteffekt (erlaubt sind \
             nur Bedürfnisse)"
                .into(),
        );
    }
    if !matches!(&*interaction.actors, [a] if a.slot.is_empty() && a.or_slots.is_empty()) {
        push(
            Rule::Slots,
            "Gegenstands-Interaktion braucht genau einen Akteur mit leerem Slot".into(),
        );
    }
    for condition in &interaction.conditions {
        match condition {
            Condition::ItemOwner(allowed) => {
                if allowed.is_empty() || allowed.contains(&ItemOwnership::Foreign) {
                    push(
                        Rule::Schema,
                        "ItemOwner erlaubt nur Ownerless und OwnHousehold: Fremdes ist im MVP \
                         nicht nehmbar"
                            .into(),
                    );
                }
            }
            Condition::CarryFree { .. } => {}
            _ => push(
                Rule::Schema,
                "Gegenstands-Interaktion kennt nur die Bedingungen ItemOwner und CarryFree".into(),
            ),
        }
    }
    for object in registry.objects.values() {
        if object.interactions.contains(&interaction.id) {
            push(
                Rule::References,
                format!(
                    "Objekttyp `{}` bietet eine Gegenstands-Interaktion an; ihr Ziel ist der \
                     Gegenstand",
                    object.id
                ),
            );
        }
    }
}

/// Mehrere Stück auf einmal in die Tasche gibt es nur als Portionsware: Ware
/// mit `size` belegt Volumen und braucht je Stück einen Platz.
fn check_portions(registry: &Registry, issues: &mut Issues) {
    for interaction in registry.interactions.values() {
        for effect in &interaction.effects {
            let (name, good) = match effect {
                Effect::TakeGoodsForPantry { good, .. } => ("TakeGoodsForPantry", good),
                Effect::ReceiveGoods { good, .. } => ("ReceiveGoods", good),
                _ => continue,
            };
            if registry.goods.get(good).is_some_and(|g| g.size.is_some()) {
                issues.push(
                    Rule::References,
                    "interactions.ron",
                    ContentError::Invalid {
                        id: interaction.id.clone(),
                        reason: format!(
                            "{name}: `{good}` hat eine `size`, erlaubt ist nur Portionsware"
                        ),
                    },
                );
            }
        }
    }
}

/// `remains` nennt einen bekannten Typ mit Größe, der auf den Platz des
/// Originals passt, und bildet keinen Kreis. Dafür ist er höchstens so groß;
/// beide Hände trägt nur `Bulky`, dort muss es auch der Rest sein.
fn check_remains(registry: &Registry, issues: &mut Issues) {
    for good in registry.goods.values() {
        let Some(rest) = &good.remains else {
            continue;
        };
        let mut push = |rule, reason: String| {
            let id = good.id.clone();
            issues.push(rule, GOODS, ContentError::Invalid { id, reason });
        };
        if let Some(cycle) = remains_cycle(registry, &good.id) {
            push(
                Rule::References,
                format!(
                    "Warentyp `{}`: `remains` bildet einen Kreis: {}",
                    good.id,
                    cycle.join(" → ")
                ),
            );
        }
        let Some(rest_def) = registry.goods.get(rest) else {
            push(
                Rule::References,
                format!("unbekannter Warentyp `{rest}` in `remains`"),
            );
            continue;
        };
        match (good.size, rest_def.size) {
            (None, _) => push(
                Rule::Schema,
                "`remains` braucht eine `size` am verbrauchten Warentyp".into(),
            ),
            (_, None) => push(
                Rule::Schema,
                format!("der Rest `{rest}` braucht eine `size`"),
            ),
            (Some(size), Some(rest_size)) if rest_size > size => push(
                Rule::Schema,
                format!("der Rest `{rest}` ({rest_size:?}) ist größer als das Original ({size:?})"),
            ),
            (Some(ItemSize::Bulky), Some(rest_size)) if rest_size != ItemSize::Bulky => push(
                Rule::Schema,
                format!(
                    "der Rest `{rest}` ({rest_size:?}) kann nicht in beiden Händen bleiben; \
                     nach Bulky muss auch er Bulky sein"
                ),
            ),
            _ => {}
        }
    }
}

/// Kreis der `remains`-Kette ab `start`, mit `start` am Anfang und am Ende.
/// Nur wenn `start` selbst im Kreis liegt und dort der kleinste Name ist: So
/// meldet jeder Kreis sich einmal.
fn remains_cycle<'a>(registry: &'a Registry, start: &'a str) -> Option<Vec<&'a str>> {
    let mut chain = vec![start];
    let mut current = start;
    // Ein Kreis hat höchstens so viele Glieder wie es Warentypen gibt.
    for _ in 0..registry.goods.len() {
        current = registry.goods.get(current)?.remains.as_deref()?;
        chain.push(current);
        if current == start {
            return Some(chain);
        }
        if current < start {
            return None;
        }
    }
    None
}

fn check_containers(registry: &Registry, issues: &mut Issues) {
    const OBJECTS: &str = "objects.ron";
    for object in registry.objects.values() {
        let Some(container) = &object.container else {
            continue;
        };
        let invalid = |reason: String| ContentError::Invalid {
            id: object.id.clone(),
            reason,
        };
        if container.volume == 0 {
            issues.push(
                Rule::Schema,
                OBJECTS,
                invalid("`container.volume` muss größer als null sein".into()),
            );
        }
        for tag in &container.accepts {
            if !content_goods_tag(registry, tag) {
                issues.push(
                    Rule::References,
                    OBJECTS,
                    invalid(format!(
                        "`container.accepts`: kein Warentyp hat den Tag `{tag}`"
                    )),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goods::{GoodsFile, findings, fixture};

    /// Content des Repos plus Warentypen aus `text` (Einträge von
    /// `GoodsFile`).
    fn with_goods(text: &str) -> Registry {
        let mut reg = fixture();
        let file: GoodsFile = ron::from_str(&format!("GoodsFile(goods: [{text}])")).unwrap();
        for good in file.goods {
            reg.goods.insert(good.id.clone(), good.with_deposit_tag());
        }
        reg
    }

    fn good(id: &str, size: Option<ItemSize>, remains: Option<&str>) -> String {
        format!(
            "Good(id: {id:?}, tags: [\"test\"], price: 100, purchase_price: 50, \
             size: {size:?}, remains: {remains:?}),"
        )
    }

    /// Abnahme #79: `goods.ron` mit den neuen Feldern lädt; ohne sie gelten
    /// die Standardwerte.
    #[test]
    fn goods_with_item_fields_load() {
        let reg = with_goods(
            r#"
            Good(id: "test_full", tags: ["test"], price: 100, purchase_price: 50,
                 size: Some(Medium), remains: Some("test_empty"),
                 model: Some("props/clutter/water_bottle")),
            Good(id: "test_empty", tags: ["test"], price: 25, purchase_price: 0,
                 size: Some(Small)),
            Good(id: "test_plain", tags: ["test"], price: 25, purchase_price: 0),
            "#,
        );
        assert_eq!(findings(&reg), Vec::<String>::new());
        let full = &reg.goods["test_full"];
        assert_eq!(full.size, Some(ItemSize::Medium));
        assert_eq!(full.remains.as_deref(), Some("test_empty"));
        assert_eq!(full.model.as_deref(), Some("props/clutter/water_bottle"));
        assert_eq!(reg.goods["test_empty"].size, Some(ItemSize::Small));
        let plain = &reg.goods["test_plain"];
        assert_eq!((plain.size, &plain.remains), (None, &None));
        assert!(plain.model.is_none());
    }

    /// Größen des ausgelieferten Contents (Größentabelle im Projektplan).
    #[test]
    fn shipped_goods_have_their_sizes() {
        use ItemSize::{Bulky, Large, Medium, Small};
        let sizes: Vec<_> = fixture()
            .goods
            .values()
            .map(|g| (g.id.clone(), g.size))
            .collect();
        let expected = [
            ("beer", Some(Small)),
            ("beer_crate_empty", Some(Bulky)),
            ("beer_empty", Some(Small)),
            ("bread", Some(Medium)),
            ("breakfast", Some(Small)),
            ("delivery_crate", Some(Bulky)),
            ("food_parcel", None),
            ("groceries", None),
            ("lemonade", Some(Small)),
            ("lemonade_empty", Some(Small)),
            ("pub_beer", None),
            ("pub_coffee", None),
            ("pub_gedeck", None),
            ("pub_lemonade", None),
            ("pub_meal", None),
            ("ready_meal", None),
            ("snack", Some(Small)),
            ("spare_parts", Some(Medium)),
            ("tools", Some(Large)),
            ("water", Some(Medium)),
            ("water_empty", Some(Medium)),
        ];
        assert_eq!(sizes, expected.map(|(id, size)| (id.to_owned(), size)));
    }

    /// Abnahme #79: Ein Kreis wird einmal gemeldet, mit der ganzen Kette ab
    /// dem kleinsten Namen; eine Kette, die in ihn hineinführt, meldet
    /// nichts.
    #[test]
    fn remains_cycle_is_rejected() {
        let small = Some(ItemSize::Small);
        let cases: [(Vec<String>, &str, &str); 3] = [
            (
                vec![good("a", small, Some("b")), good("b", small, Some("a"))],
                "a",
                "a → b → a",
            ),
            (vec![good("a", small, Some("a"))], "a", "a → a"),
            // Die Namen liegen im Kreis nicht in Reihenfolge; `a` führt nur
            // hinein.
            (
                vec![
                    good("a", small, Some("d")),
                    good("b", small, Some("d")),
                    good("c", small, Some("b")),
                    good("d", small, Some("c")),
                ],
                "b",
                "b → d → c → b",
            ),
        ];
        for (goods, id, chain) in cases {
            let reg = with_goods(&goods.concat());
            let found = findings(&reg);
            assert_eq!(found.len(), 1, "{found:#?}");
            let text = format!("Warentyp `{id}`: `remains` bildet einen Kreis: {chain}");
            assert!(found[0].ends_with(&text), "{found:#?}");
            assert!(reg.validate().unwrap_err().to_string().ends_with(&text));
        }
        // Eine Kette ohne Kreis ist erlaubt.
        let chain = [
            good("a", small, Some("b")),
            good("b", small, Some("c")),
            good("c", small, None),
        ];
        assert_eq!(findings(&with_goods(&chain.concat())), Vec::<String>::new());
    }

    /// Der Rest existiert, hat eine Größe und passt an den Platz des
    /// Originals.
    #[test]
    fn remains_must_exist_and_fit() {
        use ItemSize::{Bulky, Large, Medium, Small};
        let rest = |size| good("rest", size, None);
        let cases = [
            (
                vec![good("full", Some(Small), Some("missing"))],
                "unbekannter Warentyp `missing` in `remains`",
            ),
            (
                vec![good("full", None, Some("rest")), rest(Some(Small))],
                "braucht eine `size` am verbrauchten Warentyp",
            ),
            (
                vec![good("full", Some(Small), Some("rest")), rest(None)],
                "der Rest `rest` braucht eine `size`",
            ),
            (
                vec![good("full", Some(Small), Some("rest")), rest(Some(Medium))],
                "der Rest `rest` (Medium) ist größer als das Original (Small)",
            ),
            (
                vec![good("full", Some(Bulky), Some("rest")), rest(Some(Small))],
                "der Rest `rest` (Small) kann nicht in beiden Händen bleiben",
            ),
            (
                vec![good("full", Some(Bulky), Some("rest")), rest(Some(Large))],
                "der Rest `rest` (Large) kann nicht in beiden Händen bleiben",
            ),
        ];
        for (goods, text) in cases {
            let found = findings(&with_goods(&goods.concat()));
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(found[0].contains(text), "{found:#?}");
        }
        for (full, size) in [(Medium, Medium), (Large, Small), (Bulky, Bulky)] {
            let fits = [good("full", Some(full), Some("rest")), rest(Some(size))];
            assert_eq!(findings(&with_goods(&fits.concat())), Vec::<String>::new());
        }
    }

    /// Vorratskauf und Tafel tragen viele Stück in einem Posten; mit einer
    /// Größe passten sie nicht in die Tasche.
    #[test]
    fn pantry_goods_have_no_size() {
        for (good, name) in [
            ("groceries", "TakeGoodsForPantry"),
            ("food_parcel", "ReceiveGoods"),
        ] {
            let mut reg = fixture();
            assert_eq!(reg.goods[good].size, None);
            reg.goods.get_mut(good).unwrap().size = Some(ItemSize::Small);
            let found = findings(&reg);
            assert_eq!(found.len(), 1, "{found:#?}");
            let text = format!("{name}: `{good}` hat eine `size`");
            assert!(found[0].contains(&text), "{found:#?}");
        }
    }

    /// Die sechs Interaktionen des Contents (Notiz 0046). `item.pick_up` ist
    /// keine Mahlzeit (Tag `eat`: Der Report zählte jede Ankunft) und gehört
    /// nicht zur Morgenroutine (Tag `morning`: +20 im Block, Aufheben schlüge
    /// die Dusche); `shop` gäbe ihm eine Vorliebe.
    #[test]
    fn pick_up_is_no_meal_and_no_morning_bonus() {
        use ItemOwnership::{OwnHousehold, Ownerless};
        let reg = fixture();
        let own = || vec![Condition::ItemOwner(vec![OwnHousehold])];
        let expected = [
            (
                "item.pick_up",
                Effect::PickUpItem,
                vec![
                    Condition::ItemOwner(vec![Ownerless, OwnHousehold]),
                    Condition::CarryFree { volume: 0 },
                ],
            ),
            (
                "item.put_down",
                Effect::PutDownItem { give_up: false },
                vec![],
            ),
            ("item.discard", Effect::PutDownItem { give_up: true }, own()),
            ("item.put_into", Effect::PutItemInto, own()),
            ("item.stow", Effect::StowItem, vec![]),
            ("item.consume", Effect::ConsumeItem, own()),
        ];
        let found = reg.interactions.values().filter(|i| is_item_interaction(i));
        assert_eq!(found.count(), expected.len());
        for (id, effect, conditions) in expected {
            let interaction = &reg.interactions[id];
            assert_eq!(interaction.effects, [effect], "{id}");
            assert_eq!(interaction.conditions, conditions, "{id}");
            let pick_up = id == "item.pick_up";
            let tags: &[&str] = if pick_up { &["leisure", "rest"] } else { &[] };
            assert_eq!(interaction.tags, tags, "{id}");
            let household = interaction.advertises.get("household").copied();
            assert_eq!(household, pick_up.then_some(15), "{id}");
            assert_eq!(interaction.advertises.len(), usize::from(pick_up), "{id}");
        }
    }

    /// Eine Gegenstands-Interaktion hat genau eine Wirkung auf den
    /// Gegenstand, keinen Slot und keinen Anbieter; `ItemOwner` und
    /// `CarryFree` ohne Volumen gelten nur dort.
    #[test]
    fn item_interactions_are_checked() {
        let edit = |id: &str, f: &dyn Fn(&mut Interaction)| {
            let mut reg = fixture();
            f(reg.interactions.get_mut(id).unwrap());
            findings(&reg)
        };
        let fine = edit("item.consume", &|i| {
            i.effects.push(Effect::ChangeNeed("fun".into(), 2));
            i.conditions.push(Condition::CarryFree { volume: 2 });
        });
        assert_eq!(fine, Vec::<String>::new());
        // An Objekten zählt nur ein Volumen.
        let fine = edit("food.eat", &|i| {
            i.conditions.push(Condition::CarryFree { volume: 2 });
        });
        assert_eq!(fine, Vec::<String>::new());
        type Edit<'a> = (&'a str, &'a dyn Fn(&mut Interaction), &'a str);
        let cases: [Edit; 10] = [
            (
                "item.stow",
                &|i| i.effects.push(Effect::PickUpItem),
                "2 Wirkungen auf den Gegenstand",
            ),
            (
                "item.stow",
                &|i| i.effects.push(Effect::SetFlag("on".into(), true)),
                "mit einem Waren-, Geld- oder Objekteffekt",
            ),
            (
                "item.stow",
                &|i| i.effects.push(Effect::ConsumeTag("food".into())),
                "mit einem Waren-, Geld- oder Objekteffekt",
            ),
            (
                "item.stow",
                &|i| i.actors[0].slot = "use".into(),
                "genau einen Akteur mit leerem Slot",
            ),
            (
                "item.pick_up",
                &|i| i.conditions = vec![Condition::ItemOwner(vec![ItemOwnership::Foreign])],
                "Fremdes ist im MVP nicht nehmbar",
            ),
            (
                "item.pick_up",
                &|i| i.conditions = vec![Condition::ItemOwner(vec![])],
                "ItemOwner erlaubt nur",
            ),
            (
                "item.pick_up",
                &|i| i.conditions.push(Condition::NotObjectFlag("broken".into())),
                "kennt nur die Bedingungen",
            ),
            (
                "food.eat",
                &|i| {
                    let own = vec![ItemOwnership::OwnHousehold];
                    i.conditions.push(Condition::ItemOwner(own));
                },
                "ItemOwner gilt nur in einer Gegenstands-Interaktion",
            ),
            (
                "food.eat",
                &|i| i.conditions.push(Condition::CarryFree { volume: 0 }),
                "CarryFree ohne `volume` gilt nur",
            ),
            (
                "item.pick_up",
                &|i| {
                    i.advertises.insert("fun".into(), 5);
                },
                "wirbt das Bedürfnis `fun`",
            ),
        ];
        for (id, f, text) in cases {
            let found = edit(id, f);
            assert_eq!(found.len(), 1, "{id}, {text}: {found:#?}");
            assert!(found[0].contains(text), "{found:#?}");
        }
        let mut reg = fixture();
        let fridge = reg.objects.get_mut("fridge").unwrap();
        fridge.interactions.push("item.stow".into());
        let text = "Objekttyp `fridge` bietet eine Gegenstands-Interaktion an";
        let found = findings(&reg);
        assert!(found.iter().any(|f| f.contains(text)), "{found:#?}");
    }

    #[test]
    fn container_volume_and_tags_are_checked() {
        let with = |text: &str| {
            let mut reg = fixture();
            let container: Option<ContainerDef> = ron::from_str(text).unwrap();
            reg.objects.get_mut("fridge").unwrap().container = container;
            reg
        };
        let reg = with("Some((volume: 40))");
        assert_eq!(findings(&reg), Vec::<String>::new());
        let container = reg.objects["fridge"].container.as_ref().unwrap();
        assert!(container.accepts.is_empty() && !container.public);
        let reg = with(r#"Some((volume: 40, accepts: ["food"], public: true))"#);
        assert_eq!(findings(&reg), Vec::<String>::new());
        for (text, expected) in [
            ("Some((volume: 0))", "`container.volume` muss größer"),
            (
                r#"Some((volume: 1, accepts: ["glas"]))"#,
                "kein Warentyp hat den Tag `glas`",
            ),
            // Vom Status abgeleitete Tags beschreiben keinen Warentyp.
            (
                r#"Some((volume: 1, accepts: ["paid_goods"]))"#,
                "kein Warentyp hat den Tag `paid_goods`",
            ),
        ] {
            let found = findings(&with(text));
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(found[0].contains(expected), "{found:#?}");
        }
    }
}
