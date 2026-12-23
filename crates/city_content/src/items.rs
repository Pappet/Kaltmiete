//! Gegenstände in der Welt: Größe, Behälter und ihre Ladeprüfungen (Issue
//! #79, Umsetzungsplan 2.15).
//!
//! Der Warentyp selbst steht in [`GoodsDef`](crate::GoodsDef); wo ein
//! Gegenstand liegt und wem er gehört, ist Zustand der Simulation
//! (`city_sim::goods`).

use crate::goods::{GOODS, content_goods_tag};
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::rules::Effect;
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

/// Ladeprüfungen zu Resten, Behältern und Portionsware (aus
/// `Registry::check`).
pub(crate) fn check_items(registry: &Registry, issues: &mut Issues) {
    check_remains(registry, issues);
    check_containers(registry, issues);
    check_portions(registry, issues);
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

/// `remains` nennt einen bekannten Typ mit Größe, der höchstens so groß ist
/// wie das Original, und bildet keinen Kreis.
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
            reg.goods.insert(good.id.clone(), good);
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
        use ItemSize::{Large, Medium, Small};
        let sizes: Vec<_> = fixture()
            .goods
            .values()
            .map(|g| (g.id.clone(), g.size))
            .collect();
        let expected = [
            ("bread", Some(Medium)),
            ("breakfast", Some(Small)),
            ("food_parcel", None),
            ("groceries", None),
            ("snack", Some(Small)),
            ("spare_parts", Some(Medium)),
            ("tools", Some(Large)),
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
        use ItemSize::{Medium, Small};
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
        ];
        for (goods, text) in cases {
            let found = findings(&with_goods(&goods.concat()));
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(found[0].contains(text), "{found:#?}");
        }
        let fits = [good("full", Some(Medium), Some("rest")), rest(Some(Medium))];
        assert_eq!(findings(&with_goods(&fits.concat())), Vec::<String>::new());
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
