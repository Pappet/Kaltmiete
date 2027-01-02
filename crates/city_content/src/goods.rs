//! Warentypen in `content/goods.ron` und die Ladeprüfungen der Waren-Regeln
//! (Issue #49, Umsetzungsplan 2.3; Entwurf Abschnitt 2.1 und 2.6).
//!
//! Ein Warentyp beschreibt, was im Laden liegt und gekauft, eingelagert und
//! gegessen wird. Wo ein Posten liegt, wem er gehört und ob er bezahlt ist,
//! ist Zustand der Simulation (`city_sim::goods`), nicht Content.

use crate::items::{ItemSize, is_item_interaction};
use crate::objects::{ExecutionMode, Interaction, SlotBinding};
use crate::registry::{ContentError, Registry};
use crate::validator::{Issues, Rule};
use city_core::Money;
use city_core::rules::{CollectScope, Condition, Effect, EstateStep, GigStep, LodgingStep};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Vom Status abgeleiteter Tag: unbezahlte Ware des Betriebs, dem das Objekt
/// gehört. Kein Warentyp darf ihn führen.
pub const UNPAID_GOODS_TAG: &str = "unpaid_goods";
/// Vom Status abgeleiteter Tag: eigene, bezahlte Ware. Kein Warentyp darf ihn
/// führen.
pub const PAID_GOODS_TAG: &str = "paid_goods";

/// Waren-Tag für alles, was es nur am Platz gibt, wie das Glas in der Kneipe: Der Spieler nimmt
/// es nicht mit hinaus (Notiz 0108).
pub const SERVING_TAG: &str = "pub_serving";
/// Die vom Status abgeleiteten Tags.
pub const RESERVED_GOODS_TAGS: [&str; 2] = [UNPAID_GOODS_TAG, PAID_GOODS_TAG];
/// Tag jedes Warentyps mit eigenem Pfand (Issue #79); beim Einfügen in die
/// Registry gesetzt ([`GoodsDef::with_deposit_tag`]), nie von Hand.
pub const DEPOSIT_TAG: &str = "deposit";

/// Tag der Objekte, die es nur für die Gelegenheitsjobs des Spielers gibt (Notiz 0064):
/// Schwarzes Brett, Palette und Lagerregal, dazu die Kiste aus Notiz 0070. Ohne Spieler zählen sie nicht zum Zustand.
pub const GIG_TAG: &str = "gig";
pub const GIG_BOARD_TAG: &str = "gig_board";
pub const GIG_PALLET_TAG: &str = "gig_pallet";
pub const GIG_RACK_TAG: &str = "gig_rack";
/// Tag der Kiste, in der nach einer Räumung die Sachen des Spielers lagern (Notiz 0070).
pub const BELONGINGS_TAG: &str = "belongings";
/// Tag des Aushangs im Maklerbüro, an dem der Spieler ein Haus kauft (Notiz 0093).
pub const ESTATE_TAG: &str = "estate";
/// Tag der Kisten, die der Spieler dafür schleppt.
pub const GIG_CRATE_TAG: &str = "gig_crate";

/// Warentyp aus `content/goods.ron` (in RON `Good(...)`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Good")]
pub struct GoodsDef {
    /// Stabile String-ID (z. B. `"bread"`).
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Tags für `InventoryHasTag`, `StoreGoods` und `ConsumeTag`. Nicht
    /// erlaubt: `unpaid_goods`, `paid_goods` (vom Status abgeleitet).
    pub tags: Vec<String>,
    /// Verkaufspreis je Stück ohne Pfand (Cent, größer als null; null nur mit
    /// eigenem Pfand, also bei Leergut).
    pub price: Money,
    /// Einkaufspreis je Stück beim Großhandel (Cent; genutzt ab 2.5).
    pub purchase_price: Money,
    /// Bedürfnisgewinn beim Verzehr eines Stücks (`ConsumeTag`).
    #[serde(default)]
    pub gains: BTreeMap<String, i32>,
    /// Größe als einzelner Gegenstand (Issue #79). Ohne sie ist die Ware
    /// Portionsware: nur in Tasche oder Objekt, ohne Volumen, nicht einzeln
    /// ablegbar.
    #[serde(default)]
    pub size: Option<ItemSize>,
    /// Warentyp, der nach dem Verbrauch eines Stücks übrig bleibt.
    #[serde(default)]
    pub remains: Option<String>,
    /// Modell für die Darstellung; ohne Wirkung in der Simulation.
    #[serde(default)]
    pub model: Option<String>,
    /// Pfandwert je Stück (Cent, Issue #79). Er steht am leeren Typ; die volle
    /// Flasche erbt ihn über `remains` ([`unit_deposit`]).
    #[serde(default)]
    pub deposit: Money,
    /// Gläser Alkohol je Stück (ein Bier ist eins, Notiz 0107). Zählt beim Verzehr für
    /// Status-Effekte mit dem Auslöser `Alcohol`.
    #[serde(default)]
    pub alcohol: u8,
}

impl GoodsDef {
    /// Mit Tag [`DEPOSIT_TAG`], wenn der Typ eigenes Pfand hat.
    pub(crate) fn with_deposit_tag(mut self) -> Self {
        if self.deposit.is_positive() && !self.tags.iter().any(|t| t == DEPOSIT_TAG) {
            self.tags.push(DEPOSIT_TAG.into());
        }
        self
    }
}

/// Pfand je Stück `good`: das eigene, sonst das des Rests (`remains`), sonst
/// null. Der Rest zählt nur eine Stufe weit; eine längere Kette mit Pfand am
/// Ende lehnt die Ladeprüfung ab.
pub fn unit_deposit(goods: &BTreeMap<String, GoodsDef>, good: &str) -> Money {
    let Some(def) = goods.get(good) else {
        return Money::ZERO;
    };
    if def.deposit.is_positive() {
        return def.deposit;
    }
    let rest = def.remains.as_ref().and_then(|r| goods.get(r));
    rest.map_or(Money::ZERO, |r| r.deposit)
}

/// Inhalt von `content/goods.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GoodsFile {
    pub goods: Vec<GoodsDef>,
}

/// Bereich der Befunde zu Warentypen.
pub(crate) const GOODS: &str = "goods.ron";
/// Bereich der Befunde zu Interaktionen.
const INTERACTIONS: &str = "interactions.ron";

/// Ware, die ein Effekt unbezahlt aus einer Auslage nimmt: `TakeGoods(g)`
/// und `TakeGoodsForPantry { good: g, .. }` (Issue #52). Ladeprüfung und
/// Simulation erkennen Auslagen daran.
pub fn taken_good(effect: &Effect) -> Option<&str> {
    match effect {
        Effect::TakeGoods(good) | Effect::TakeGoodsForPantry { good, .. } => Some(good),
        _ => None,
    }
}

/// Nimmt die Interaktion unbezahlte Ware aus einer Auslage (`TakeGoods`,
/// `TakeGoodsForPantry`)? Dann braucht der Schritt `bind` und
/// `compensate: ReturnGoods("$bind")`.
pub(crate) fn takes_unpaid_goods(interaction: &Interaction) -> bool {
    interaction.effects.iter().any(|e| taken_good(e).is_some())
}

/// Bindet `bind` an dieser Interaktion einen Warenposten statt eines Objekts?
/// Unbezahlte Ware aus der Auslage, eigene Ware aus einem Objekt
/// (`TakeOwnGoods`), erhaltene Ware (`ReceiveGoods`, Issue #52) und der
/// Gegenstand nach einer Gegenstands-Interaktion (Issue #79).
pub(crate) fn binds_item(interaction: &Interaction) -> bool {
    takes_unpaid_goods(interaction)
        || is_item_interaction(interaction)
        || interaction
            .effects
            .iter()
            .any(|e| matches!(e, Effect::TakeOwnGoods(_) | Effect::ReceiveGoods { .. }))
}

/// Hat die Interaktion den Effekt `PayForGoods`?
pub(crate) fn pays_for_goods(interaction: &Interaction) -> bool {
    interaction
        .effects
        .iter()
        .any(|e| matches!(e, Effect::PayForGoods))
}

/// Gibt die Interaktion Leergut zurück? Ein Objekttyp, der sie anbietet, ist
/// ein Pfandautomat: Sein Inhalt ist kein Bestand des Betriebs.
pub fn returns_deposit(interaction: &Interaction) -> bool {
    interaction.effects.contains(&Effect::ReturnDeposit)
}

/// Nimmt die Interaktion herrenloses Leergut (`CollectDeposit`)? Solange sie
/// läuft, hält der Akteur einen Anspruch darauf.
pub fn collects_deposit(interaction: &Interaction) -> bool {
    collect_scope(interaction).is_some()
}

/// Wo die Interaktion herrenloses Leergut sucht (`CollectDeposit`).
pub fn collect_scope(interaction: &Interaction) -> Option<CollectScope> {
    interaction.effects.iter().find_map(|e| match e {
        Effect::CollectDeposit { from } => Some(*from),
        _ => None,
    })
}

/// Schritte der Gelegenheitsjobs in der Interaktion; nach der Ladeprüfung höchstens einer.
pub fn gig_steps(interaction: &Interaction) -> impl Iterator<Item = GigStep> + '_ {
    interaction.effects.iter().filter_map(|e| match e {
        Effect::Gig(step) => Some(*step),
        _ => None,
    })
}

/// Schritte nach einer Räumung (Notiz 0070); nach der Ladeprüfung höchstens einer.
pub fn lodging_steps(interaction: &Interaction) -> impl Iterator<Item = LodgingStep> + '_ {
    interaction.effects.iter().filter_map(|e| match e {
        Effect::Lodging(step) => Some(*step),
        _ => None,
    })
}

/// Schritte beim Makler (Notiz 0093); nach der Ladeprüfung höchstens einer.
pub fn estate_steps(interaction: &Interaction) -> impl Iterator<Item = EstateStep> + '_ {
    interaction.effects.iter().filter_map(|e| match e {
        Effect::Estate(step) => Some(*step),
        _ => None,
    })
}

/// Tag der Objekte, an denen der Schritt geht; `None`: an dem, das er repariert.
fn gig_object_tag(step: GigStep) -> Option<&'static str> {
    match step {
        GigStep::TakeCrates | GigStep::TakeRepair | GigStep::TakeShift | GigStep::GiveBack => {
            Some(GIG_BOARD_TAG)
        }
        GigStep::PickUp => Some(GIG_PALLET_TAG),
        GigStep::Drop => Some(GIG_RACK_TAG),
        GigStep::Repair => None,
    }
}

/// Ist `tag` ein Tag eines Warentyps oder ein vom Status abgeleiteter Tag?
fn known_goods_tag(registry: &Registry, tag: &str) -> bool {
    RESERVED_GOODS_TAGS.contains(&tag) || content_goods_tag(registry, tag)
}

/// Führt ein Warentyp den Tag `tag`?
pub(crate) fn content_goods_tag(registry: &Registry, tag: &str) -> bool {
    registry
        .goods
        .values()
        .any(|g| g.tags.iter().any(|t| t == tag))
}

/// Ladeprüfungen der Warentypen und der Waren-Regeln in Interaktionen
/// (Entwurf 2.6, aus `Registry::check`). Notiz 0020 ließ Item-Tags ungeprüft;
/// seit #49 sind sie Verweise auf Warentypen (Regel 7).
pub(crate) fn check_goods(registry: &Registry, issues: &mut Issues) {
    for good in registry.goods.values() {
        check_goods_def(registry, good, issues);
    }
    for interaction in registry.interactions.values() {
        check_interaction(registry, interaction, issues);
    }
    check_gigs(registry, issues);
    check_lodging(registry, issues);
    check_estate_steps(registry, issues);
}

fn check_goods_def(registry: &Registry, good: &GoodsDef, issues: &mut Issues) {
    let invalid = |reason: String| ContentError::Invalid {
        id: good.id.clone(),
        reason,
    };
    if good.id.trim().is_empty() {
        issues.push(
            Rule::Schema,
            GOODS,
            invalid("Warentyp-ID darf nicht leer sein".into()),
        );
    }
    check_deposit(registry, good, issues);
    // Leergut hat nur Pfand, die Kisten des Kistenjobs verkauft niemand.
    let unsold = good.deposit.is_positive() || good.tags.iter().any(|t| t == GIG_CRATE_TAG);
    if !good.price.is_positive() && !(unsold && good.price == Money::ZERO) {
        issues.push(
            Rule::Schema,
            GOODS,
            invalid(format!(
                "Verkaufspreis {} muss größer als null sein",
                good.price
            )),
        );
    }
    if good.purchase_price.is_negative() {
        issues.push(
            Rule::Schema,
            GOODS,
            invalid(format!(
                "Einkaufspreis {} darf nicht negativ sein",
                good.purchase_price
            )),
        );
    }
    if good.tags.is_empty() {
        issues.push(
            Rule::Schema,
            GOODS,
            invalid("Warentyp braucht mindestens einen Tag".into()),
        );
    }
    for tag in &good.tags {
        if RESERVED_GOODS_TAGS.contains(&tag.as_str()) {
            issues.push(
                Rule::Schema,
                GOODS,
                invalid(format!(
                    "Tag `{tag}` ist reserviert (folgt aus dem Status der Ware)"
                )),
            );
        }
    }
    for (need, value) in &good.gains {
        if !(-100..=100).contains(value) {
            issues.push(
                Rule::Schema,
                GOODS,
                invalid(format!(
                    "Gewinn {value} für `{need}` liegt nicht in -100–100"
                )),
            );
        }
        if !registry.needs.is_empty() && !registry.needs.contains_key(need) {
            issues.push(
                Rule::References,
                GOODS,
                invalid(format!("unbekanntes Bedürfnis `{need}` in `gains`")),
            );
        }
    }
}

/// Pfand eines Warentyps (Issue #79).
fn check_deposit(registry: &Registry, good: &GoodsDef, issues: &mut Issues) {
    let mut push = |rule: Rule, reason: String| {
        let id = good.id.clone();
        issues.push(rule, GOODS, ContentError::Invalid { id, reason });
    };
    if good.deposit.is_negative() {
        push(
            Rule::Schema,
            format!("Pfand {} darf nicht negativ sein", good.deposit),
        );
    }
    if good.deposit.is_positive() {
        if good.remains.is_some() {
            push(
                Rule::Schema,
                "Pfand steht am leeren Typ, nicht an einer Ware mit `remains`".into(),
            );
        }
        if good.size.is_none() {
            push(Rule::Schema, "Pfand nur an Ware mit `size`".into());
        }
    } else if good.tags.iter().any(|t| t == DEPOSIT_TAG) {
        push(
            Rule::Schema,
            format!("Tag `{DEPOSIT_TAG}` ohne Pfand (folgt aus `deposit`)"),
        );
    }
    // Ab der zweiten Stufe erreicht `unit_deposit` das Pfand nicht. Kreise
    // meldet `items::check_items`.
    let mut seen = BTreeSet::from([good.id.as_str()]);
    let mut next = good.remains.as_deref();
    let mut depth = 0;
    while let Some(def) = next
        .filter(|id| seen.insert(id))
        .and_then(|id| registry.goods.get(id))
    {
        depth += 1;
        if depth > 1 && def.deposit.is_positive() {
            push(
                Rule::References,
                format!(
                    "Pfand von `{}` liegt mehr als eine Stufe `remains` entfernt",
                    def.id
                ),
            );
        }
        next = def.remains.as_deref();
    }
}

fn check_interaction(registry: &Registry, interaction: &Interaction, issues: &mut Issues) {
    let invalid = |reason: String| ContentError::Invalid {
        id: interaction.id.clone(),
        reason,
    };
    let mut money_effects = 0;
    let mut goods_moves = false;
    for effect in &interaction.effects {
        match effect {
            Effect::TakeGoods(good) => {
                goods_moves = true;
                if !registry.goods.contains_key(good) {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(format!("unbekannter Warentyp `{good}`")),
                    );
                }
                // Nehmen läuft automatisch; eine Spielform dafür gibt es nicht.
                // Auf die Rückgabe achtet beim Spieler die Simulation (Notiz
                // 0050), bei Bewohnern `ReturnGoods`.
                if interaction.modes.contains(&ExecutionMode::PlayerActive) {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid("TakeGoods erlaubt keinen Spieler-Modus `PlayerActive`".into()),
                    );
                }
            }
            Effect::PayForGoods => {
                goods_moves = true;
                money_effects += 1;
            }
            Effect::TransferMoney { .. } => money_effects += 1,
            Effect::StoreGoods(tag) => {
                goods_moves = true;
                check_goods_tag(registry, interaction, "StoreGoods", tag, issues);
            }
            Effect::ConsumeTag(tag) => {
                check_goods_tag(registry, interaction, "ConsumeTag", tag, issues);
            }
            // Herstellung (Issue #51): kein Warenwechsel für den Akteur.
            Effect::ProduceGoods { good, qty } => {
                // Die Rückgabe zahlte sonst mehr aus, als je einging (Issue #79).
                // `ReceiveGoods` erlaubt nur Portionsware, also nie Pfand.
                if unit_deposit(&registry.goods, good).is_positive() {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(format!(
                            "ProduceGoods: `{good}` hat Pfand, das dabei niemand bezahlt"
                        )),
                    );
                }
                if !registry.goods.contains_key(good) {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!("ProduceGoods: unbekannter Warentyp `{good}`")),
                    );
                }
                if *qty == 0 {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!(
                            "ProduceGoods: Menge für `{good}` muss größer als null sein"
                        )),
                    );
                }
            }
            // Haushalt (Issue #52).
            Effect::TakeOwnGoods(tag) => {
                goods_moves = true;
                check_goods_tag(registry, interaction, "TakeOwnGoods", tag, issues);
            }
            Effect::TakeGoodsForPantry {
                good,
                max_per_member,
            } => {
                goods_moves = true;
                if !registry.goods.contains_key(good) {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(format!("TakeGoodsForPantry: unbekannter Warentyp `{good}`")),
                    );
                }
                // Wie `TakeGoods`.
                if interaction.modes.contains(&ExecutionMode::PlayerActive) {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(
                            "TakeGoodsForPantry erlaubt keinen Spieler-Modus `PlayerActive`".into(),
                        ),
                    );
                }
                if *max_per_member == 0 {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!(
                            "TakeGoodsForPantry: max_per_member für `{good}` muss mindestens 1 \
                             sein"
                        )),
                    );
                }
            }
            Effect::ReceiveGoods { good, per_member } => {
                goods_moves = true;
                if !registry.goods.contains_key(good) {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(format!("ReceiveGoods: unbekannter Warentyp `{good}`")),
                    );
                }
                // Erhaltene Ware entsteht aus der Außenwelt; verkauft ein
                // Betrieb sie auch, vermischten sich Zufluss und Bestand.
                if let Some(business) = registry
                    .businesses
                    .values()
                    .find(|b| b.offer(good).is_some())
                {
                    issues.push(
                        Rule::References,
                        INTERACTIONS,
                        invalid(format!(
                            "ReceiveGoods: `{good}` steht im Sortiment von `{}`",
                            business.id
                        )),
                    );
                }
                if *per_member == 0 {
                    issues.push(
                        Rule::Schema,
                        INTERACTIONS,
                        invalid(format!(
                            "ReceiveGoods: per_member für `{good}` muss mindestens 1 sein"
                        )),
                    );
                }
            }
            // Gegenstände (Issue #79) prüft `items::check_items`.
            Effect::PickUpItem
            | Effect::PutDownItem { .. }
            | Effect::StowItem
            | Effect::PutItemInto
            | Effect::CollectDeposit { .. } => goods_moves = true,
            Effect::ReturnDeposit => {
                goods_moves = true;
                money_effects += 1;
            }
            Effect::ConsumeItem
            | Effect::SetFlag(..)
            | Effect::SetCondition { .. }
            | Effect::ChangeNeed(..)
            | Effect::ChangeNeedOverTime(..)
            | Effect::SetStatus { .. }
            | Effect::ApplyForJob
            | Effect::QuitJob => {}
            // Beträge und Ware bestimmt die Simulation (`player::lodging`).
            Effect::Lodging(LodgingStep::Rent) => money_effects += 1,
            Effect::Lodging(LodgingStep::FetchBelongings) => {
                goods_moves = true;
                money_effects += 1;
            }
            // Preis und Übergang bestimmt `player::estate`.
            Effect::Estate(EstateStep::BuyHouse) => money_effects += 1,
            // Der Lohn kommt aus `balance.ron` (`player::gig`).
            Effect::Gig(step) => match step {
                GigStep::PickUp => goods_moves = true,
                GigStep::Drop => {
                    goods_moves = true;
                    money_effects += 1;
                }
                GigStep::Repair => money_effects += 1,
                GigStep::TakeCrates
                | GigStep::TakeRepair
                | GigStep::TakeShift
                | GigStep::GiveBack => {}
            },
        }
    }
    // `Npc` heißt hier: der Autopilot. Er bewirbt sich, kündigt aber nie von selbst.
    let has = |effect| interaction.effects.contains(&effect);
    let auto = [ExecutionMode::Npc, ExecutionMode::PlayerAuto];
    if has(Effect::QuitJob) && interaction.modes != auto[1..] {
        let reason = "QuitJob nur mit `modes: [PlayerAuto]`";
        issues.push(Rule::References, INTERACTIONS, invalid(reason.into()));
    } else if has(Effect::ApplyForJob) && interaction.modes != auto {
        let reason = "ApplyForJob nur mit `modes: [Npc, PlayerAuto]`";
        issues.push(Rule::References, INTERACTIONS, invalid(reason.into()));
    }
    for condition in &interaction.conditions {
        if let Condition::InventoryHasTag(tag) = condition {
            check_goods_tag(registry, interaction, "InventoryHasTag", tag, issues);
        }
    }
    if interaction.per_item.is_some()
        && !returns_deposit(interaction)
        && !collects_deposit(interaction)
    {
        issues.push(
            Rule::Schema,
            INTERACTIONS,
            invalid("`per_item` nur mit `ReturnDeposit` oder `CollectDeposit`".into()),
        );
    }
    check_deposit_return(registry, interaction, issues);
    check_deposit_collection(registry, interaction, issues);
    // Eine Buchung je Interaktion: sonst wäre die Zahlung nicht atomar.
    if money_effects > 1 {
        issues.push(
            Rule::Schema,
            INTERACTIONS,
            invalid(format!(
                "{money_effects} Geldeffekte (TransferMoney, PayForGoods, ReturnDeposit); höchstens einer \
                 erlaubt"
            )),
        );
    }
    if pays_for_goods(interaction) {
        let has = |wanted: &Condition| interaction.conditions.iter().any(|c| c == wanted);
        if !has(&Condition::InventoryHasTag(UNPAID_GOODS_TAG.into())) {
            issues.push(
                Rule::References,
                INTERACTIONS,
                invalid(format!(
                    "PayForGoods ohne Bedingung InventoryHasTag(\"{UNPAID_GOODS_TAG}\")"
                )),
            );
        }
        if !has(&Condition::MoneyCoversGoods) {
            issues.push(
                Rule::References,
                INTERACTIONS,
                invalid("PayForGoods ohne Bedingung MoneyCoversGoods".into()),
            );
        }
        check_paying_actor(registry, interaction, issues);
    }
    // Waren-Wechsel werben keine Bedürfnisse: Der Gewinn kommt beim Essen
    // (`ConsumeTag`), sonst zählte er doppelt.
    if goods_moves {
        for key in interaction.advertises.keys() {
            if registry.needs.contains_key(key) {
                issues.push(
                    Rule::References,
                    INTERACTIONS,
                    invalid(format!(
                        "Waren-Interaktion wirbt das Bedürfnis `{key}` (erlaubt sind nur \
                         Schlüssel wie `duty`)"
                    )),
                );
            }
        }
    }
}

/// Schritte der Gelegenheitsjobs (Issue #170, Notiz 0064): ein Schritt je Interaktion, und
/// jeder an einem Objekt, das die Simulation an seinen Tags findet.
fn check_gigs(registry: &Registry, issues: &mut Issues) {
    let crates: Vec<&GoodsDef> = (registry.goods.values())
        .filter(|g| g.tags.iter().any(|t| t == GIG_CRATE_TAG))
        .collect();
    for good in crates.iter().skip(1) {
        let reason = format!("nur ein Warentyp darf den Tag `{GIG_CRATE_TAG}` haben");
        issues.push(Rule::References, GOODS, invalid(&good.id, reason));
    }
    if let Some(good) = crates.first()
        && (good.size != Some(ItemSize::Bulky)
            || good.price != Money::ZERO
            || good.purchase_price != Money::ZERO
            || good.deposit != Money::ZERO)
    {
        let reason = "Kiste des Kistenjobs: `size: Some(Bulky)`, ohne Preis und Pfand";
        issues.push(Rule::Schema, GOODS, invalid(&good.id, reason.into()));
    }
    for interaction in registry.interactions.values() {
        let steps: Vec<GigStep> = gig_steps(interaction).collect();
        let Some(&step) = steps.first() else {
            continue;
        };
        let mut push = |reason: String| {
            let error = invalid(&interaction.id, reason);
            issues.push(Rule::References, INTERACTIONS, error);
        };
        if steps.len() > 1
            || interaction.actors.len() != 1
            || interaction.modes.contains(&ExecutionMode::PlayerActive)
        {
            push("Gig: ein Schritt, ein Akteur, kein Modus `PlayerActive`".into());
        }
        let repairs = interaction.conditions.contains(&Condition::MayModify)
            && (interaction.effects.iter()).any(|e| matches!(e, Effect::SetCondition { .. }));
        if step == GigStep::Repair && !repairs {
            push("Gig(Repair) braucht `MayModify` und `SetCondition`".into());
        }
        if step == GigStep::PickUp && crates.is_empty() {
            push(format!(
                "Gig(PickUp) ohne Warentyp mit dem Tag `{GIG_CRATE_TAG}`"
            ));
        }
        let Some(tag) = gig_object_tag(step) else {
            continue;
        };
        for object in registry.objects.values() {
            if !object.interactions.contains(&interaction.id) {
                continue;
            }
            let tagged = [GIG_TAG, tag]
                .iter()
                .all(|t| object.tags.iter().any(|o| o == t));
            let holds = object.container.as_ref();
            let holds = holds.is_some_and(|c| c.accepts == [GIG_CRATE_TAG] && !c.public);
            if !tagged {
                push(format!(
                    "`{}` braucht die Tags `{GIG_TAG}` und `{tag}`",
                    object.id
                ));
            }
            if matches!(step, GigStep::PickUp | GigStep::Drop) && !holds {
                push(format!(
                    "`{}` braucht `container: (accepts: [\"{GIG_CRATE_TAG}\"], public: false)`",
                    object.id
                ));
            }
        }
    }
}

/// Schritte nach einer Räumung (Issue #171, Notiz 0070): ein Schritt, ein Akteur, und das
/// Objekt ist eins, das es nur für den Spieler gibt. Mieten darf auch der Autopilot, die
/// Sachen holt der Spieler von Hand.
fn check_lodging(registry: &Registry, issues: &mut Issues) {
    for interaction in registry.interactions.values() {
        let steps: Vec<LodgingStep> = lodging_steps(interaction).collect();
        let Some(&step) = steps.first() else {
            continue;
        };
        let auto = [ExecutionMode::Npc, ExecutionMode::PlayerAuto];
        let (tag, modes) = match step {
            LodgingStep::Rent => (GIG_BOARD_TAG, &auto[..]),
            LodgingStep::FetchBelongings => (BELONGINGS_TAG, &auto[1..]),
        };
        let mut push = |reason: String| {
            let error = invalid(&interaction.id, reason);
            issues.push(Rule::References, INTERACTIONS, error);
        };
        if steps.len() > 1 || interaction.actors.len() != 1 || interaction.modes != modes {
            push(format!(
                "Lodging({step:?}): ein Schritt, ein Akteur, `modes: {modes:?}`"
            ));
        }
        for object in registry.objects.values() {
            let offered = object.interactions.contains(&interaction.id);
            let tagged = [GIG_TAG, tag]
                .iter()
                .all(|t| object.tags.iter().any(|o| o == t));
            if offered && !tagged {
                push(format!(
                    "`{}` braucht die Tags `{GIG_TAG}` und `{tag}`",
                    object.id
                ));
            }
        }
    }
}

/// Ein Haus kauft der Spieler nur von Hand und nur am Aushang des Maklers (Notiz 0093).
fn check_estate_steps(registry: &Registry, issues: &mut Issues) {
    for interaction in registry.interactions.values() {
        let steps = estate_steps(interaction).count();
        if steps == 0 {
            continue;
        }
        let mut push = |reason: String| {
            let error = invalid(&interaction.id, reason);
            issues.push(Rule::References, INTERACTIONS, error);
        };
        if steps > 1
            || interaction.actors.len() != 1
            || interaction.modes != [ExecutionMode::PlayerAuto]
        {
            push("Estate: ein Schritt, ein Akteur, `modes: [PlayerAuto]`".into());
        }
        for object in registry.objects.values() {
            let offered = object.interactions.contains(&interaction.id);
            let tagged = [GIG_TAG, ESTATE_TAG]
                .iter()
                .all(|t| object.tags.iter().any(|o| o == t));
            if offered && !tagged {
                push(format!(
                    "`{}` braucht die Tags `{GIG_TAG}` und `{ESTATE_TAG}`",
                    object.id
                ));
            }
        }
    }
}

fn invalid(id: &str, reason: String) -> ContentError {
    let id = id.to_owned();
    ContentError::Invalid { id, reason }
}

/// Leergutrückgabe (Issue #79).
fn check_deposit_return(registry: &Registry, interaction: &Interaction, issues: &mut Issues) {
    let mut push = |rule: Rule, reason: String| {
        let id = interaction.id.clone();
        issues.push(rule, INTERACTIONS, ContentError::Invalid { id, reason });
    };
    if !returns_deposit(interaction) {
        return;
    }
    let holds = Condition::InventoryHasTag(DEPOSIT_TAG.into());
    if !interaction.conditions.contains(&holds) {
        push(
            Rule::References,
            format!("ReturnDeposit ohne Bedingung InventoryHasTag(\"{DEPOSIT_TAG}\")"),
        );
    }
    // Die Dauer je Gegenstand rechnet nur der Start mit einem Akteur, und ein
    // aktiver Abschluss klemmt auf `duration`.
    if interaction.actors.len() != 1 || interaction.modes.contains(&ExecutionMode::PlayerActive) {
        push(
            Rule::Schema,
            "ReturnDeposit braucht genau einen Akteur und kennt keinen Modus `PlayerActive`".into(),
        );
    }
    for object in registry.objects.values() {
        if !object.interactions.contains(&interaction.id) {
            continue;
        }
        // Öffentlich wäre der Inhalt herrenlos statt Eigentum des Betriebs.
        let fits = object
            .container
            .as_ref()
            .is_some_and(|c| c.accepts == [DEPOSIT_TAG] && !c.public);
        if !fits {
            push(
                Rule::References,
                format!(
                    "ReturnDeposit an `{}` braucht dort \
                     `container: (accepts: [\"{DEPOSIT_TAG}\"], public: false)`",
                    object.id
                ),
            );
        }
    }
}

/// Sammeln von Leergut aus einem Behälter oder einem Raum (Issue #79). Wo
/// Objekte für den Raum stehen dürfen, prüft der Validator am Viertel.
fn check_deposit_collection(registry: &Registry, interaction: &Interaction, issues: &mut Issues) {
    if !collects_deposit(interaction) {
        return;
    }
    let mut push = |rule: Rule, reason: String| {
        let id = interaction.id.clone();
        issues.push(rule, INTERACTIONS, ContentError::Invalid { id, reason });
    };
    // Ein Abbruch übernimmt den Plan anteilig; das geht nur, wenn er aus
    // nichts anderem besteht.
    let others = interaction.effects.iter().filter(|e| {
        !matches!(
            e,
            Effect::ChangeNeed(..)
                | Effect::ChangeNeedOverTime(..)
                | Effect::SetFlag(..)
                | Effect::SetCondition { .. }
        )
    });
    if others.count() != 1 {
        push(
            Rule::Schema,
            "CollectDeposit verträgt keinen weiteren Waren- oder Geldeffekt".into(),
        );
    }
    // Der Anspruch gilt je Agent und Interaktion, und ein aktiver Abschluss
    // klemmt auf `duration`.
    if interaction.actors.len() != 1 || interaction.modes.contains(&ExecutionMode::PlayerActive) {
        push(
            Rule::Schema,
            "CollectDeposit braucht genau einen Akteur und kennt keinen Modus `PlayerActive`"
                .into(),
        );
    }
    let carries = |c: &Condition| matches!(c, Condition::CarryFree { .. });
    if !interaction.conditions.iter().any(carries) {
        push(
            Rule::References,
            "CollectDeposit ohne Bedingung CarryFree(volume: 1)".into(),
        );
    }
    if collect_scope(interaction) == Some(CollectScope::Place) {
        return;
    }
    for object in registry.objects.values() {
        if !object.interactions.contains(&interaction.id) {
            continue;
        }
        // Herrenloses liegt nur in öffentlichen Behältern.
        let fits = object.container.as_ref().is_some_and(|c| {
            c.public && (c.accepts.is_empty() || c.accepts.iter().any(|t| t == DEPOSIT_TAG))
        });
        if !fits {
            push(
                Rule::References,
                format!(
                    "CollectDeposit an `{}` braucht dort einen öffentlichen Behälter, der \
                     `{DEPOSIT_TAG}` annimmt",
                    object.id
                ),
            );
        }
    }
}

/// `InventoryHasTag`, `StoreGoods`, `ConsumeTag`: Der Tag gehört zu einem
/// Warentyp oder ist ein abgeleiteter Status-Tag.
fn check_goods_tag(
    registry: &Registry,
    interaction: &Interaction,
    rule: &str,
    tag: &str,
    issues: &mut Issues,
) {
    if !known_goods_tag(registry, tag) {
        issues.push(
            Rule::References,
            INTERACTIONS,
            ContentError::Invalid {
                id: interaction.id.clone(),
                reason: format!("{rule}: kein Warentyp hat den Tag `{tag}`"),
            },
        );
    }
}

/// Bei mehreren Akteuren zahlt der erste (`pays_once`). Steht er an einem
/// anbietenden Objekttyp auf einem Staff-Slot, bezahlte das Personal.
fn check_paying_actor(registry: &Registry, interaction: &Interaction, issues: &mut Issues) {
    if interaction.actors.len() < 2 {
        return;
    }
    let payer = &interaction.actors[0].slot;
    for object in registry.objects.values() {
        if !object.interactions.contains(&interaction.id) {
            continue;
        }
        let on_staff = object
            .slots
            .iter()
            .any(|s| &s.id == payer && s.binding == SlotBinding::Staff);
        if on_staff {
            issues.push(
                Rule::Slots,
                INTERACTIONS,
                ContentError::Invalid {
                    id: interaction.id.clone(),
                    reason: format!(
                        "zahlender Akteur (Slot `{payer}`) steht an `{}` auf einem Staff-Slot",
                        object.id
                    ),
                },
            );
        }
    }
}

/// Testfixture: der Repository-Content mit den Warentypen und den
/// Waren-Interaktionen eines Einkaufs (Issue #49, Entwurf 2.1–2.4).
/// `checkout.pay` steht an `bakery_counter`, `kiosk_counter` und `pub_counter` (Kundin auf
/// dem Kunden-Slot). Die Läden in `mini` verweisen hier auf keinen Betrieb
/// (Issue #51): Die Tests prüfen je eine Regel, und die Betriebsprüfung von
/// `mini` meldete zu jeder geänderten Ware oder Interaktion einen
/// Folgebefund. Den echten Content mit Betrieben prüft `Registry::load_dir`
/// selbst; die Betriebsregeln prüfen die Tests in `business.rs` an einem
/// eigenen Testviertel.
#[cfg(test)]
pub(crate) fn fixture() -> Registry {
    let mut reg =
        Registry::load_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
            .unwrap();
    reg.strip_unit_businesses_for_test("mini");
    reg
}

/// Legt eine Ware `id` an (Kopie von `groceries`), die in keinem Sortiment
/// steht: Ziel von `ReceiveGoods` in Tests (Issue #52).
#[cfg(test)]
pub(crate) fn add_unsold_good(reg: &mut Registry, id: &str) {
    let mut good = reg.goods["groceries"].clone();
    good.id = id.into();
    reg.goods.insert(id.into(), good);
}

/// Alle Befunde von `Registry::check` als „Regel Bereich: Meldung“.
#[cfg(test)]
pub(crate) fn findings(reg: &Registry) -> Vec<String> {
    let mut issues = Issues::default();
    reg.check(&mut issues);
    issues
        .0
        .into_iter()
        .map(|i| format!("{:?} {}: {}", i.rule, i.scope, i.error))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StepDef;
    use city_core::rules::MoneyParty;

    /// Genau ein Befund, und er enthält `text`.
    fn only(reg: &Registry, text: &str) {
        let found = findings(reg);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].contains(text), "{found:#?}");
    }

    fn interaction<'a>(reg: &'a mut Registry, id: &str) -> &'a mut Interaction {
        reg.interactions.get_mut(id).unwrap()
    }

    /// F7 (Notiz 0024, Entwurf 5.2, 10.2): Kein Objekttyp mit Staff-Slot
    /// bietet eine Interaktion mit Tag `eat` an. Gegessen wird an Stehtischen,
    /// zu Hause oder im Personalraum, nie am Kunden-Slot einer Theke, an dem
    /// die Schlange hängt.
    #[test]
    fn nobody_eats_at_an_object_with_staff_slot() {
        let reg = fixture();
        let mut staffed = 0;
        for object in reg.objects.values() {
            if !object
                .slots
                .iter()
                .any(|s| s.binding == crate::SlotBinding::Staff)
            {
                continue;
            }
            staffed += 1;
            for id in &object.interactions {
                let tags = &reg.interactions[id].tags;
                assert!(
                    !tags.iter().any(|t| t == "eat"),
                    "{}: `{id}` trägt `eat`",
                    object.id
                );
            }
        }
        assert!(staffed >= 3, "Theken und Ofen geprüft");
    }

    #[test]
    fn fixture_is_valid() {
        let reg = fixture();
        assert_eq!(findings(&reg), Vec::<String>::new());
        reg.validate().unwrap();
    }

    /// Warentypen: Preise, Tags, Gewinne, doppelte ID (Entwurf 2.6, Zeile 1).
    #[test]
    fn rejects_invalid_goods_types() {
        let edit = |f: &dyn Fn(&mut GoodsDef)| {
            let mut reg = fixture();
            f(reg.goods.get_mut("bread").unwrap());
            reg
        };
        only(
            &edit(&|g| g.tags.push(PAID_GOODS_TAG.into())),
            "Schema goods.ron: ungültige Definition `bread`: Tag `paid_goods` ist reserviert",
        );
        only(
            &edit(&|g| g.tags.push(UNPAID_GOODS_TAG.into())),
            "Tag `unpaid_goods` ist reserviert",
        );
        let found = findings(&edit(&|g| g.tags.clear()));
        assert!(found[0].contains("mindestens einen Tag"), "{found:#?}");
        only(
            &edit(&|g| g.price = Money::ZERO),
            "Verkaufspreis 0,00 € muss größer als null sein",
        );
        only(
            &edit(&|g| g.purchase_price = Money(-1)),
            "Einkaufspreis -0,01 € darf nicht negativ sein",
        );
        only(
            &edit(&|g| {
                g.gains.insert("hunger".into(), 150);
            }),
            "Gewinn 150 für `hunger` liegt nicht in -100–100",
        );
        only(
            &edit(&|g| {
                g.gains.insert("appetit".into(), 5);
            }),
            "References goods.ron: ungültige Definition `bread`: unbekanntes Bedürfnis `appetit`",
        );
        let mut reg = fixture();
        let bread = reg.goods["bread"].clone();
        assert!(matches!(
            reg.insert_good(bread),
            Err(ContentError::DuplicateId { kind: "goods", .. })
        ));
    }

    /// Pfand (Issue #79): nur am leeren Einzelstück; nur damit ist ein Preis
    /// von null erlaubt.
    #[test]
    fn deposit_rules() {
        let edit = |id: &str, f: &dyn Fn(&mut GoodsDef)| {
            let mut reg = fixture();
            f(reg.goods.get_mut(id).unwrap());
            reg
        };
        only(
            &edit("bread", &|g| g.deposit = Money(-1)),
            "Schema goods.ron: ungültige Definition `bread`: Pfand -0,01 € darf nicht negativ sein",
        );
        only(
            &edit("beer", &|g| g.deposit = Money(8)),
            "`beer`: Pfand steht am leeren Typ",
        );
        only(
            &edit("groceries", &|g| g.deposit = Money(8)),
            "`groceries`: Pfand nur an Ware mit `size`",
        );
        only(
            &edit("bread", &|g| g.tags.push(DEPOSIT_TAG.into())),
            "`bread`: Tag `deposit` ohne Pfand",
        );
        only(
            &edit("beer_empty", &|g| g.price = Money(-1)),
            "Verkaufspreis -0,01 € muss größer als null sein",
        );
        // Zwei Stufen: Die Kasse sähe am Brot kein Pfand, die Rückgabe schon.
        only(
            &edit("bread", &|g| g.remains = Some("beer".into())),
            "`bread`: Pfand von `beer_empty` liegt mehr als eine Stufe",
        );
        // Ein Kreis endet, auch ohne Pfand darin.
        let found = findings(&edit("bread", &|g| g.remains = Some("bread".into())));
        assert_eq!(found.len(), 1, "{found:#?}");
    }

    /// Den Tag setzt das Laden, das volle Getränk erbt das Pfand.
    #[test]
    fn full_goods_inherit_the_deposit_of_their_empties() {
        let reg = fixture();
        let deposits: Vec<_> = reg
            .goods
            .values()
            .map(|g| (g.id.as_str(), unit_deposit(&reg.goods, &g.id).cents()))
            .filter(|(_, cents)| *cents != 0)
            .collect();
        assert_eq!(
            deposits,
            [
                ("beer", 8),
                ("beer_crate_empty", 150),
                ("beer_empty", 8),
                ("lemonade", 25),
                ("lemonade_empty", 25),
                ("water", 25),
                ("water_empty", 25),
            ]
        );
        let tagged: Vec<_> = reg
            .goods
            .values()
            .filter(|g| g.tags.iter().any(|t| t == DEPOSIT_TAG))
            .map(|g| g.id.as_str())
            .collect();
        assert_eq!(
            tagged,
            [
                "beer_crate_empty",
                "beer_empty",
                "lemonade_empty",
                "water_empty"
            ]
        );
        // Weder Stehtisch noch Kühlschrank greifen nach Flaschen.
        for (id, _) in deposits {
            let tags = &reg.goods[id].tags;
            assert!(!tags.iter().any(|t| t == "food" || t == "pantry"), "{id}");
        }
        assert_eq!(unit_deposit(&reg.goods, "gibt_es_nicht"), Money::ZERO);
    }

    /// Ware mit Pfand entsteht nie, ohne dass jemand das Pfand bezahlt.
    #[test]
    fn unpaid_deposit_is_rejected() {
        let mut reg = fixture();
        let effects = &mut interaction(&mut reg, "oven.bake").effects;
        effects.push(Effect::ProduceGoods {
            good: "water".into(),
            qty: 1,
        });
        only(&reg, "ProduceGoods: `water` hat Pfand");

        let mut reg = fixture();
        reg.goods.get_mut("snack").unwrap().remains = Some("lemonade_empty".into());
        only(&reg, "Ware `snack` hat Pfand");
    }

    /// `TakeGoods`: bekannter Warentyp, kein `PlayerActive`, keine Bedürfnis-Werbung.
    #[test]
    fn take_goods_needs_known_good_no_active_mode_and_no_need_advert() {
        let mut reg = fixture();
        interaction(&mut reg, "goods.take_bread").effects = vec![Effect::TakeGoods("brot".into())];
        only(&reg, "`goods.take_bread`: unbekannter Warentyp `brot`");

        // Der Spieler nimmt Ware automatisch, aber nie als Spielform.
        let mut reg = fixture();
        let take = interaction(&mut reg, "goods.take_bread");
        assert!(take.modes.contains(&ExecutionMode::PlayerAuto));
        take.modes.push(ExecutionMode::PlayerActive);
        only(&reg, "TakeGoods erlaubt keinen Spieler-Modus");

        let mut reg = fixture();
        interaction(&mut reg, "goods.take_bread")
            .advertises
            .insert("hunger".into(), 35);
        only(&reg, "Waren-Interaktion wirbt das Bedürfnis `hunger`");
        // `duty` ist kein Bedürfnis und erlaubt (Kasse).
        let mut reg = fixture();
        interaction(&mut reg, "pantry.store")
            .advertises
            .insert("duty".into(), 10);
        assert_eq!(findings(&reg), Vec::<String>::new());
    }

    /// Tags in `InventoryHasTag`, `StoreGoods`, `ConsumeTag` gehören zu einem
    /// Warentyp oder sind Status-Tags.
    #[test]
    fn goods_tags_must_exist() {
        let mut reg = fixture();
        interaction(&mut reg, "food.eat").effects = vec![Effect::ConsumeTag("hammer".into())];
        only(&reg, "ConsumeTag: kein Warentyp hat den Tag `hammer`");

        let mut reg = fixture();
        interaction(&mut reg, "pantry.store").effects = vec![Effect::StoreGoods("drinks".into())];
        only(&reg, "StoreGoods: kein Warentyp hat den Tag `drinks`");

        let mut reg = fixture();
        interaction(&mut reg, "food.eat").conditions =
            vec![Condition::InventoryHasTag("part_fuse".into())];
        only(
            &reg,
            "InventoryHasTag: kein Warentyp hat den Tag `part_fuse`",
        );

        // Ohne Warentypen ist jeder Content-Tag unbekannt.
        let mut reg = fixture();
        reg.goods.clear();
        let found = findings(&reg);
        assert!(
            found
                .iter()
                .any(|f| f.contains("unbekannter Warentyp `bread`"))
        );
        assert!(found.iter().any(|f| f.contains("den Tag `food`")));
    }

    /// `PayForGoods`: beide Bedingungen, ein Geldeffekt, Zahler nicht auf
    /// einem Staff-Slot.
    #[test]
    fn pay_for_goods_rules() {
        let mut reg = fixture();
        interaction(&mut reg, "checkout.pay")
            .conditions
            .retain(|c| *c != Condition::MoneyCoversGoods);
        only(&reg, "PayForGoods ohne Bedingung MoneyCoversGoods");

        let mut reg = fixture();
        interaction(&mut reg, "checkout.pay")
            .conditions
            .retain(|c| !matches!(c, Condition::InventoryHasTag(_)));
        only(
            &reg,
            "PayForGoods ohne Bedingung InventoryHasTag(\"unpaid_goods\")",
        );

        let mut reg = fixture();
        interaction(&mut reg, "checkout.pay")
            .effects
            .push(Effect::TransferMoney {
                from: MoneyParty::ActorHousehold,
                to: MoneyParty::ObjectBusiness,
                amount: Money(50),
            });
        only(
            &reg,
            "2 Geldeffekte (TransferMoney, PayForGoods, ReturnDeposit)",
        );

        // Je anbietender Theke ein Befund.
        let mut reg = fixture();
        interaction(&mut reg, "checkout.pay").actors.reverse();
        let found = findings(&reg);
        let expected: Vec<String> = ["bakery_counter", "kiosk_counter", "pub_counter"]
            .iter()
            .map(|object| {
                format!(
                    "Slots interactions.ron: ungültige Definition `checkout.pay`: zahlender \
                     Akteur (Slot `staff`) steht an `{object}` auf einem Staff-Slot"
                )
            })
            .collect();
        assert_eq!(found, expected);
    }

    /// Jede Bedingung, unter der die Simulation Brett, Palette, Regal und Kiste findet, prüft
    /// das Laden (Issue #170).
    #[test]
    fn gig_rules() {
        type Edit = fn(&mut Registry);
        fn step<'a>(r: &'a mut Registry, id: &str) -> &'a mut Interaction {
            r.interactions.get_mut(id).unwrap()
        }
        fn object<'a>(r: &'a mut Registry, id: &str) -> &'a mut crate::ObjectType {
            r.objects.get_mut(id).unwrap()
        }
        let cases: [(Edit, &str); 13] = [
            (
                |r| object(r, "notice_board").tags = vec!["gig".into()],
                "`gig_board`",
            ),
            (
                |r| object(r, "delivery_pallet").tags = vec!["gig_pallet".into()],
                "die Tags `gig`",
            ),
            (|r| object(r, "storage_rack").tags.clear(), "`gig_rack`"),
            (
                |r| object(r, "delivery_pallet").container = None,
                "`delivery_pallet` braucht `container",
            ),
            (
                |r| object(r, "storage_rack").container.as_mut().unwrap().public = true,
                "`storage_rack` braucht `container",
            ),
            (
                |r| {
                    step(r, "gig.pick_crate")
                        .modes
                        .push(ExecutionMode::PlayerActive)
                },
                "kein Modus `PlayerActive`",
            ),
            (
                |r| {
                    step(r, "gig.take_crates")
                        .effects
                        .push(Effect::Gig(GigStep::GiveBack))
                },
                "ein Schritt",
            ),
            (
                |r| step(r, "gig.repair_bed").conditions.clear(),
                "braucht `MayModify`",
            ),
            (
                |r| {
                    let zero = MoneyParty::OutsideWorld(city_core::FlowCategory::OddJobs);
                    step(r, "gig.drop_crate")
                        .effects
                        .push(Effect::TransferMoney {
                            from: zero,
                            to: MoneyParty::ActorHousehold,
                            amount: Money(1),
                        });
                },
                "2 Geldeffekte",
            ),
            (
                |r| r.goods.get_mut("delivery_crate").unwrap().price = Money(1),
                "ohne Preis",
            ),
            (
                |r| r.goods.get_mut("delivery_crate").unwrap().size = None,
                "Bulky",
            ),
            (
                |r| {
                    r.goods
                        .get_mut("bread")
                        .unwrap()
                        .tags
                        .push(GIG_CRATE_TAG.into())
                },
                "nur ein Warentyp",
            ),
            (
                |r| r.goods.get_mut("delivery_crate").unwrap().tags = vec!["x".into()],
                "ohne Warentyp",
            ),
        ];
        for (edit, expected) in cases {
            let mut reg = fixture();
            edit(&mut reg);
            let found = findings(&reg);
            assert!(
                found.iter().any(|f| f.contains(expected)),
                "{expected}: {found:?}"
            );
        }
    }

    /// Mieten nur am Schwarzen Brett, abholen nur am Karton und nie im Autopilot (Issue #171).
    #[test]
    fn lodging_rules() {
        type Edit = fn(&mut Registry);
        let cases: [(Edit, &str); 5] = [
            (
                |r| {
                    let sofa = r.objects.get_mut("sofa").unwrap();
                    sofa.interactions.push("home.rent".into());
                },
                "`sofa` braucht die Tags `gig` und `gig_board`",
            ),
            (
                |r| r.objects.get_mut("belongings_box").unwrap().tags = vec!["gig".into()],
                "`belongings_box` braucht die Tags `gig` und `belongings`",
            ),
            (
                |r| {
                    let modes = &mut interaction(r, "belongings.fetch").modes;
                    modes.push(ExecutionMode::Npc);
                },
                "Lodging(FetchBelongings)",
            ),
            (
                |r| interaction(r, "home.rent").modes = vec![ExecutionMode::PlayerAuto],
                "Lodging(Rent)",
            ),
            (
                |r| {
                    let twice = Effect::Lodging(LodgingStep::FetchBelongings);
                    interaction(r, "home.rent").effects.push(twice);
                },
                "ein Schritt",
            ),
        ];
        for (edit, expected) in cases {
            let mut reg = fixture();
            edit(&mut reg);
            let found = findings(&reg);
            assert!(
                found.iter().any(|f| f.contains(expected)),
                "{expected}: {found:?}"
            );
        }
    }

    /// Ein Haus gibt es nur am Aushang des Maklers und nie für Bewohner oder den Autopilot.
    #[test]
    fn estate_rules() {
        type Edit = fn(&mut Registry);
        let cases: [(Edit, &str); 3] = [
            (
                |r| {
                    let sofa = r.objects.get_mut("sofa").unwrap();
                    sofa.interactions.push("estate.buy_house".into());
                },
                "`sofa` braucht die Tags `gig` und `estate`",
            ),
            (
                |r| {
                    let modes = &mut interaction(r, "estate.buy_house").modes;
                    modes.push(ExecutionMode::Npc);
                },
                "Estate: ein Schritt",
            ),
            (
                |r| {
                    let twice = Effect::Estate(EstateStep::BuyHouse);
                    interaction(r, "estate.buy_house").effects.push(twice);
                },
                "Estate: ein Schritt",
            ),
        ];
        for (edit, expected) in cases {
            let mut reg = fixture();
            edit(&mut reg);
            let found = findings(&reg);
            assert!(
                found.iter().any(|f| f.contains(expected)),
                "{expected}: {found:?}"
            );
        }
    }

    /// Mülleimer durchsuchen (Issue #79): was die Interaktion und ihr Behälter
    /// brauchen; `per_item` darf sie haben.
    #[test]
    fn deposit_collection_rules() {
        const SEARCH: &str = "trash_bin.search";
        type Break = fn(&mut Registry);
        fn bin(reg: &mut Registry) -> &mut crate::ObjectType {
            reg.objects.get_mut("trash_bin").unwrap()
        }
        let cases: [(Break, &str); 8] = [
            (
                |r| interaction(r, SEARCH).conditions.clear(),
                "CollectDeposit ohne Bedingung CarryFree(volume: 1)",
            ),
            (
                |r| {
                    interaction(r, SEARCH)
                        .modes
                        .push(ExecutionMode::PlayerActive)
                },
                "kennt keinen Modus `PlayerActive`",
            ),
            (
                |r| {
                    interaction(r, SEARCH)
                        .effects
                        .push(Effect::TakeOwnGoods("food".into()));
                },
                "keinen weiteren Waren- oder Geldeffekt",
            ),
            (
                |r| {
                    let advertises = &mut interaction(r, SEARCH).advertises;
                    advertises.insert("fun".into(), 1);
                },
                "Waren-Interaktion wirbt das Bedürfnis `fun`",
            ),
            (|r| bin(r).container = None, "an `trash_bin`"),
            (
                |r| bin(r).container.as_mut().unwrap().public = false,
                "an `trash_bin`",
            ),
            (
                |r| bin(r).container.as_mut().unwrap().accepts = vec!["food".into()],
                "an `trash_bin`",
            ),
            (
                |r| {
                    let search = interaction(r, SEARCH);
                    let mut second = search.actors[0].clone();
                    second.slot = "second".into();
                    search.actors.push(second);
                    for kind in ["trash_bin", "street_trash_can"] {
                        let slots = &mut r.objects.get_mut(kind).unwrap().slots;
                        let mut slot = slots[0].clone();
                        slot.id = "second".into();
                        slots.push(slot);
                    }
                },
                "braucht genau einen Akteur",
            ),
        ];
        for (break_it, text) in cases {
            let mut reg = fixture();
            break_it(&mut reg);
            only(&reg, text);
        }
        let mut reg = fixture();
        let search = interaction(&mut reg, SEARCH);
        search.per_item = Some(crate::objects::GameDuration::Seconds(4));
        search.effects.push(Effect::ChangeNeed("fun".into(), -1));
        assert_eq!(findings(&reg), Vec::<String>::new());

        // Wer den Raum absucht, braucht keinen Behälter, sonst dasselbe.
        let from = CollectScope::Place;
        let search = interaction(&mut reg, SEARCH);
        search.effects = vec![Effect::CollectDeposit { from }];
        bin(&mut reg).container = None;
        assert_eq!(findings(&reg), Vec::<String>::new());
        interaction(&mut reg, SEARCH).conditions.clear();
        only(&reg, "CollectDeposit ohne Bedingung CarryFree(volume: 1)");
    }

    /// Notiz 0050: Was der Spieler aus dem Mülleimer nimmt, wird er am
    /// Automaten wieder los, sonst wären Hände und Tasche dauerhaft belegt.
    #[test]
    fn player_can_get_rid_of_collected_empties() {
        let reg = fixture();
        let by_player = |check: fn(&Interaction) -> bool| {
            let mut all = reg.interactions.values();
            all.any(|i| i.modes.contains(&ExecutionMode::PlayerAuto) && check(i))
        };
        assert!(by_player(collects_deposit));
        assert!(by_player(returns_deposit));
        // Der leere Automat fasst jedes Stück, auch den Kasten.
        assert!(reg.goods.values().any(|g| g.size == Some(ItemSize::Bulky)));
        let machine = reg.objects["deposit_machine"].container.as_ref().unwrap();
        assert!(machine.volume >= 6);
    }

    /// Leergutrückgabe (Issue #79): was die Interaktion und ihr Automat brauchen,
    /// und `per_item` nur mit ihr.
    #[test]
    fn deposit_return_rules() {
        const RETURN: &str = "deposit.return";
        type Break = fn(&mut Registry);
        let cases: [(Break, &str); 8] = [
            (
                |r| interaction(r, RETURN).conditions.truncate(2),
                "ReturnDeposit ohne Bedingung InventoryHasTag(\"deposit\")",
            ),
            (
                |r| {
                    interaction(r, RETURN)
                        .modes
                        .push(ExecutionMode::PlayerActive)
                },
                "kennt keinen Modus `PlayerActive`",
            ),
            (
                |r| {
                    interaction(r, RETURN).effects.push(Effect::TransferMoney {
                        from: MoneyParty::ActorHousehold,
                        to: MoneyParty::ObjectBusiness,
                        amount: Money(50),
                    });
                },
                "2 Geldeffekte",
            ),
            (
                |r| {
                    let advertises = &mut interaction(r, RETURN).advertises;
                    advertises.insert("fun".into(), 1);
                },
                "Waren-Interaktion wirbt das Bedürfnis `fun`",
            ),
            (
                |r| {
                    let each = Some(crate::objects::GameDuration::Seconds(4));
                    interaction(r, "food.eat").per_item = each;
                },
                "`per_item` nur mit `ReturnDeposit` oder `CollectDeposit`",
            ),
            (|r| machine(r).container = None, "an `deposit_machine`"),
            (
                |r| machine(r).container.as_mut().unwrap().accepts.clear(),
                "an `deposit_machine`",
            ),
            (
                |r| machine(r).container.as_mut().unwrap().public = true,
                "an `deposit_machine`",
            ),
        ];
        fn machine(reg: &mut Registry) -> &mut crate::ObjectType {
            reg.objects.get_mut("deposit_machine").unwrap()
        }
        assert_eq!(findings(&fixture()), Vec::<String>::new());
        for (break_it, text) in cases {
            let mut reg = fixture();
            break_it(&mut reg);
            only(&reg, text);
        }
    }

    /// `ProduceGoods` (Issue #51): bekannter Warentyp, Menge größer null.
    #[test]
    fn produce_goods_needs_known_good_and_quantity() {
        let mut reg = fixture();
        interaction(&mut reg, "oven.bake")
            .effects
            .push(Effect::ProduceGoods {
                good: "brot".into(),
                qty: 6,
            });
        only(
            &reg,
            "Schema interactions.ron: ungültige Definition `oven.bake`: ProduceGoods: \
             unbekannter Warentyp `brot`",
        );
        let mut reg = fixture();
        interaction(&mut reg, "oven.bake")
            .effects
            .push(Effect::ProduceGoods {
                good: "bread".into(),
                qty: 0,
            });
        only(
            &reg,
            "ProduceGoods: Menge für `bread` muss größer als null sein",
        );
    }

    /// Werkzeug und Ersatzteile (Notiz 0010, #51): Ware ohne Verzehr, mit den
    /// Tags, die 5.3 für die Selbstreparatur nutzt.
    #[test]
    fn tools_and_spare_parts_are_goods() {
        let reg = fixture();
        assert_eq!(reg.goods["tools"].tags, ["toolbox"]);
        assert_eq!(reg.goods["spare_parts"].tags, ["spare_part", "part_valve"]);
        assert!(reg.goods["tools"].gains.is_empty());
        assert!(reg.goods["spare_parts"].gains.is_empty());
        let display = &reg.objects["kiosk_display"];
        for id in ["goods.take_tools", "goods.take_spare_parts"] {
            assert!(display.interactions.iter().any(|i| i == id), "{id}");
        }
    }

    /// Notiz 0050: Was der Spieler aus der Auslage nehmen kann, muss er auch
    /// wieder loswerden, sonst sind Hände und Tasche dauerhaft belegt. Essbares
    /// verzehrt er, Ware ohne Größe belegt keinen Platz, und alles Übrige legt er ab oder
    /// wirft es weg (Notiz 0081).
    #[test]
    fn player_can_get_rid_of_what_they_take() {
        let mut reg = fixture();
        let taken: Vec<String> = reg
            .interactions
            .values()
            .filter(|i| i.modes.contains(&ExecutionMode::PlayerAuto))
            .flat_map(|i| i.effects.iter().filter_map(taken_good))
            .map(str::to_owned)
            .collect();
        for good in [
            "bread",
            "groceries",
            "beer",
            "lemonade",
            "water",
            "tools",
            "spare_parts",
        ] {
            assert!(taken.iter().any(|t| t == good), "{good}");
        }
        // Was ohne Ablegen für immer in den Händen bliebe.
        let stuck = |reg: &Registry| -> Vec<String> {
            let lays_down = |give_up| {
                let effect = Effect::PutDownItem { give_up };
                let mut all = reg.interactions.values();
                all.any(|i| {
                    i.modes.contains(&ExecutionMode::PlayerAuto) && i.effects.contains(&effect)
                })
            };
            let can_lay_down = lays_down(true) && lays_down(false);
            let stuck = taken.iter().filter(|&good| {
                let def = &reg.goods[good];
                let edible = def.tags.iter().any(|t| t == "food" || t == "drink");
                !(edible || def.size.is_none() || can_lay_down)
            });
            stuck.cloned().collect()
        };
        assert_eq!(stuck(&reg), [""; 0]);
        interaction(&mut reg, "item.discard").modes = vec![ExecutionMode::Npc];
        assert_eq!(stuck(&reg), ["spare_parts", "tools"]);
    }

    /// Notiz 0058: Schaltet der Spieler den Autopilot aus, behält er, was ein Task eben
    /// besorgt hat, etwa ein Getränk. Alles, was Bewohner in Tasks nehmen, muss er deshalb
    /// von Hand loswerden, samt Rest: verbrauchen, einlagern oder als Leergut abgeben, an
    /// einem Objekt, das es anbietet.
    #[test]
    fn player_can_get_rid_of_what_the_autopilot_takes() {
        fn gone(reg: &Registry, good: &str) -> bool {
            let def = &reg.goods[good];
            let has = |tag: &String| def.tags.contains(tag);
            let offered = (reg.objects.values())
                .flat_map(|o| &o.interactions)
                .map(|id| &reg.interactions[id])
                .filter(|i| i.modes.contains(&ExecutionMode::PlayerAuto));
            offered.flat_map(|i| &i.effects).any(|e| match e {
                Effect::ConsumeTag(tag) => {
                    has(tag) && def.remains.as_ref().is_none_or(|rest| gone(reg, rest))
                }
                Effect::StoreGoods(tag) => has(tag),
                Effect::ReturnDeposit => def.deposit > Money::ZERO,
                _ => false,
            })
        }
        fn uses(step: &StepDef, i: &Interaction) -> bool {
            match step {
                StepDef::Interact { id, tag, .. } => {
                    id.as_ref() == Some(&i.id) || tag.as_ref().is_some_and(|t| i.tags.contains(t))
                }
                StepDef::FirstOf(all) | StepDef::WeightedOf { steps: all, .. } => {
                    all.iter().any(|s| uses(s, i))
                }
                _ => false,
            }
        }
        let mut reg = fixture();
        let in_task = |i: &&Interaction| {
            reg.tasks
                .values()
                .flat_map(|t| &t.steps)
                .any(|s| uses(s, i))
        };
        let taken: BTreeSet<String> = (reg.interactions.values())
            .filter(in_task)
            .flat_map(|i| &i.effects)
            .filter_map(|e| match e {
                Effect::ReceiveGoods { good, .. } => Some(good.as_str()),
                e => taken_good(e),
            })
            .map(str::to_owned)
            .collect();
        for want in ["beer", "bread", "food_parcel", "groceries"] {
            assert!(taken.contains(want), "{want}: {taken:?}");
        }
        for good in &taken {
            assert!(gone(&reg, good), "{good}");
        }
        for id in ["drink.finish", "drink.finish_out"] {
            interaction(&mut reg, id).modes = vec![ExecutionMode::Npc];
        }
        assert!(!gone(&reg, "beer") && gone(&reg, "beer_empty"));
    }

    /// Issue #52 (Entwurf 1.3): `taken_good` erkennt beide Arten, Ware aus
    /// der Auslage zu nehmen, und sonst nichts.
    #[test]
    fn taken_good_matches_both_variants() {
        assert_eq!(
            taken_good(&Effect::TakeGoods("bread".into())),
            Some("bread")
        );
        assert_eq!(
            taken_good(&Effect::TakeGoodsForPantry {
                good: "groceries".into(),
                max_per_member: 12
            }),
            Some("groceries")
        );
        for other in [
            Effect::TakeOwnGoods("ingredient".into()),
            Effect::ReceiveGoods {
                good: "groceries".into(),
                per_member: 12,
            },
            Effect::StoreGoods("food".into()),
            Effect::PayForGoods,
        ] {
            assert_eq!(taken_good(&other), None, "{other:?}");
        }
        let reg = fixture();
        assert!(takes_unpaid_goods(&reg.interactions["goods.take_bread"]));
        assert!(binds_item(&reg.interactions["goods.take_bread"]));
        assert!(!binds_item(&reg.interactions["pantry.store"]));
    }

    /// Issue #52 (Entwurf 2.8): Ladeprüfung der neuen Waren-Effekte.
    #[test]
    fn household_goods_effects_are_checked() {
        // `groceries` steht seit Commit 7 im Kiosk-Sortiment; erhaltene Ware
        // braucht eine Ware ohne Sortiment.
        let with = |id: &str, effect: Effect| {
            let mut reg = fixture();
            add_unsold_good(&mut reg, "test_parcel");
            interaction(&mut reg, id).effects = vec![effect];
            reg
        };
        let pantry = |good: &str, max_per_member| Effect::TakeGoodsForPantry {
            good: good.into(),
            max_per_member,
        };
        let receive = |good: &str, per_member| Effect::ReceiveGoods {
            good: good.into(),
            per_member,
        };
        // Gültig: Zutaten nehmen (nur NPC), eigene Ware holen, erhalten.
        for (id, effect) in [
            ("goods.take_bread", pantry("groceries", 12)),
            ("pantry.store", Effect::TakeOwnGoods("food".into())),
            ("pantry.store", receive("test_parcel", 12)),
        ] {
            assert_eq!(findings(&with(id, effect)), Vec::<String>::new());
        }
        only(
            &with("goods.take_bread", pantry("lebensmittel", 12)),
            "TakeGoodsForPantry: unbekannter Warentyp `lebensmittel`",
        );
        only(
            &with("goods.take_bread", pantry("groceries", 0)),
            "TakeGoodsForPantry: max_per_member für `groceries` muss mindestens 1 sein",
        );
        let mut reg = with("goods.take_bread", pantry("groceries", 12));
        interaction(&mut reg, "goods.take_bread")
            .modes
            .push(ExecutionMode::PlayerActive);
        only(&reg, "TakeGoodsForPantry erlaubt keinen Spieler-Modus");
        only(
            &with("pantry.store", Effect::TakeOwnGoods("zutat".into())),
            "TakeOwnGoods: kein Warentyp hat den Tag `zutat`",
        );
        only(
            &with("pantry.store", receive("brot", 12)),
            "ReceiveGoods: unbekannter Warentyp `brot`",
        );
        only(
            &with("pantry.store", receive("test_parcel", 0)),
            "ReceiveGoods: per_member für `test_parcel` muss mindestens 1 sein",
        );
        only(
            &with("pantry.store", receive("groceries", 3)),
            "ReceiveGoods: `groceries` steht im Sortiment von `kiosk`",
        );
        // Waren-Effekte werben keine Bedürfnisse.
        let mut reg = with("pantry.store", receive("test_parcel", 12));
        interaction(&mut reg, "pantry.store")
            .advertises
            .insert("hunger".into(), 10);
        only(&reg, "Waren-Interaktion wirbt das Bedürfnis `hunger`");
    }

    #[test]
    fn parses_goods_file() {
        let file: GoodsFile = ron::from_str(
            r#"GoodsFile(goods: [
                Good(id: "bread", name: "Brot", tags: ["food", "bread"],
                     price: 350, purchase_price: 120, gains: { "hunger": 35 }),
                Good(id: "groceries", tags: ["groceries"], price: 600, purchase_price: 350),
            ])"#,
        )
        .unwrap();
        assert_eq!(file.goods.len(), 2);
        let bread = &file.goods[0];
        assert_eq!(bread.price, Money(350));
        assert_eq!(bread.purchase_price, Money(120));
        assert_eq!(bread.gains["hunger"], 35);
        assert!(file.goods[1].gains.is_empty());
        assert!(file.goods[1].name.is_empty());
    }
}
