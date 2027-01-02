//! Betriebstypen in `content/businesses.ron` und ihre Ladeprüfungen
//! (Issue #51, Umsetzungsplan 2.5; Entwurf Abschnitt 1.1 und 2.6).
//!
//! Ein Betriebstyp beschreibt Sortiment, Zielbestand, Versorgung und die
//! Rollen des Personals. Eine Ladeeinheit im Viertel wird zum Betrieb, indem
//! sie mit `UnitDef::business` auf einen Typ verweist; so gilt dieselbe
//! Definition für Kopien des Viertels. Einheiten ohne Verweis (Maklerbüro,
//! Tafel) bleiben Orte mit Öffnungszeiten. Preise stehen im Warenkatalog
//! (`goods.ron`), nicht im Sortiment. Bestand, Bestellungen und Fenster sind
//! Zustand der Simulation (`city_sim::business`), nicht Content.

use crate::district::{AccessRule, DistrictDef, UnitDef, UnitKind};
use crate::goods::taken_good;
use crate::objects::{Interaction, ObjectType, SlotBinding};
use crate::registry::{ContentError, Registry};
use crate::roles::{IncomeKind, SickPay};
use crate::tasks::StepDef;
use crate::validator::{Issues, Rule, district_scope};
use city_core::rules::Effect;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Ein Betriebstyp (Issue #51). Stabile ID; die Ladeneinheit verweist mit
/// `UnitDef::business` darauf.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Business")]
pub struct BusinessDef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Rollen, deren Dienst den Laden für Kundschaft öffnet („passende Rolle“).
    pub staff_roles: Vec<String>,
    /// Sortiment, nach `good` eindeutig.
    pub assortment: Vec<OfferDef>,
    /// Offene Stellen für den Spieler (Issue #168). Unbesetzt ändern sie nichts am Betrieb.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<OpeningDef>,
}

/// Eine offene Stelle. Schichten, Aufgaben und Lohn stehen in der Rolle: je Schicht der
/// Wochenlohn durch die Schichten der Woche.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "Opening", deny_unknown_fields)]
pub struct OpeningDef {
    /// Rolle aus `roles.ron`, nicht aus `staff_roles`.
    pub role: String,
    /// So viel einer Schicht muss er da sein, sonst gibt es eine Verwarnung.
    pub min_presence_percent: u8,
    /// Mit dieser Verwarnung kündigt der Betrieb.
    pub warnings: u8,
    /// So viele Tage danach nimmt er keine Bewerbung an.
    pub rehire_days: u32,
    /// Höchster Aufschlag auf den Lohn einer Schicht, wenn an der Kasse alles stimmt, in
    /// Prozent (Notiz 0076). Einen Abzug gibt es nicht.
    #[serde(default)]
    pub bonus_percent: u8,
}

impl BusinessDef {
    /// Das Angebot zu einer Ware, falls sie im Sortiment steht.
    pub fn offer(&self, good: &str) -> Option<&OfferDef> {
        self.assortment.iter().find(|o| o.good == good)
    }
}

/// Eine Ware im Sortiment. Der Verkaufspreis ist der Katalogpreis aus
/// `goods.ron` (2.3); Preise je Betrieb kämen später als angehängtes Feld.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename = "Offer")]
pub struct OfferDef {
    /// Warentyp aus `goods.ron`.
    pub good: String,
    /// Zielbestand in Stück über alle Auslagen des Betriebs; zugleich Startbestand.
    pub target: u32,
    pub supply: Supply,
}

/// Woher die Ware kommt. Varianten nur anhängen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Supply {
    /// Großhandel: Bestellung zu jeder `every_hours`-ten vollen Stunde, Ankunft
    /// `lead_minutes` später (Lieferrhythmus).
    Delivery { every_hours: u8, lead_minutes: u16 },
    /// Eigene Herstellung über eine Interaktion mit `Effect::ProduceGoods`.
    Produced,
}

/// Inhalt von `content/businesses.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusinessesFile {
    pub businesses: Vec<BusinessDef>,
}

/// Bereich der Befunde zu Betriebstypen.
const BUSINESSES: &str = "businesses.ron";

/// Hat die Interaktion `ProduceGoods` für `good`?
fn produces(interaction: &Interaction, good: &str) -> bool {
    interaction
        .effects
        .iter()
        .any(|e| matches!(e, Effect::ProduceGoods { good: g, .. } if g == good))
}

/// Nimmt die Interaktion `good` aus einer Auslage (`TakeGoods`,
/// `TakeGoodsForPantry`, [`taken_good`])?
fn takes(interaction: &Interaction, good: &str) -> bool {
    interaction
        .effects
        .iter()
        .any(|e| taken_good(e) == Some(good))
}

/// Waren aus `ProduceGoods` der Interaktion.
fn produced_goods(interaction: &Interaction) -> impl Iterator<Item = &str> {
    interaction.effects.iter().filter_map(|e| match e {
        Effect::ProduceGoods { good, .. } => Some(good.as_str()),
        _ => None,
    })
}

/// Ladeprüfungen der Betriebstypen, der Verweise an den Ladeneinheiten und
/// des Balance-Abschnitts `businesses` (Entwurf 2.6, aus `Registry::check`).
pub(crate) fn check_businesses(registry: &Registry, issues: &mut Issues) {
    for business in registry.businesses.values() {
        check_business_def(registry, business, issues);
    }
    for def in registry.districts().values() {
        for unit in def.buildings.iter().flat_map(|b| &b.units) {
            check_unit(registry, def, unit, issues);
        }
    }
    check_balance(registry, issues);
    check_shop_leave(registry, issues);
}

/// Task, den die Simulation zum Ladenschluss beim Namen startet (Issue #51,
/// Entwurf 7.3).
pub const SHOP_LEAVE_TASK: &str = "shop.leave";

/// `shop.leave` hat genau die Eingabe `exit` und als einzigen Schritt
/// `GoTo("$exit")` (Entwurf 2.6). Pflicht, sobald eine Einheit auf einen
/// Betrieb verweist; die Simulation startet den Task beim Namen.
fn check_shop_leave(registry: &Registry, issues: &mut Issues) {
    const TASKS: &str = "tasks.ron";
    let invalid = |reason: &str| ContentError::Invalid {
        id: SHOP_LEAVE_TASK.to_owned(),
        reason: reason.to_owned(),
    };
    match registry.tasks.get(SHOP_LEAVE_TASK) {
        Some(task) => {
            let exit = format!("{}exit", crate::tasks::BINDING_PREFIX);
            let shaped = task.inputs == ["exit"]
                && task.bind_at_start.is_empty()
                && matches!(task.steps.as_slice(), [StepDef::GoTo(target)] if *target == exit);
            if !shaped {
                issues.push(
                    Rule::Schema,
                    TASKS,
                    invalid("braucht genau die Eingabe `exit` und den Schritt `GoTo(\"$exit\")`"),
                );
            }
        }
        None => {
            let referenced = registry
                .districts()
                .values()
                .flat_map(|d| d.buildings.iter().flat_map(|b| &b.units))
                .any(|u| u.business.is_some());
            if referenced {
                issues.push(
                    Rule::Schema,
                    TASKS,
                    invalid("fehlt; ohne ihn verlässt niemand einen geschlossenen Betrieb"),
                );
            }
        }
    }
}

fn check_business_def(registry: &Registry, business: &BusinessDef, issues: &mut Issues) {
    let invalid = |reason: String| ContentError::Invalid {
        id: business.id.clone(),
        reason,
    };
    if business.id.trim().is_empty() {
        issues.push(
            Rule::Schema,
            BUSINESSES,
            invalid("Betriebs-ID darf nicht leer sein".into()),
        );
    }
    if !registry.roles.is_empty() {
        for role in &business.staff_roles {
            if !registry.roles.contains_key(role) {
                issues.push(
                    Rule::References,
                    BUSINESSES,
                    invalid(format!("unbekannte Rolle `{role}`")),
                );
            }
        }
    }
    for opening in &business.openings {
        if let Err(reason) = check_opening(registry, business, opening) {
            let reason = format!("offene Stelle `{}`: {reason}", opening.role);
            issues.push(Rule::Schema, BUSINESSES, invalid(reason));
        }
    }
    let mut seen = BTreeSet::new();
    for offer in &business.assortment {
        if !seen.insert(offer.good.as_str()) {
            issues.push(
                Rule::Schema,
                BUSINESSES,
                invalid(format!("Ware `{}` doppelt", offer.good)),
            );
        }
        if !registry.goods.contains_key(&offer.good) {
            issues.push(
                Rule::Schema,
                BUSINESSES,
                invalid(format!("unbekannter Warentyp `{}`", offer.good)),
            );
        }
        if offer.target == 0 {
            issues.push(
                Rule::Schema,
                BUSINESSES,
                invalid(format!(
                    "Zielbestand für `{}` muss größer als null sein",
                    offer.good
                )),
            );
        }
        if let Supply::Delivery {
            every_hours,
            lead_minutes,
        } = offer.supply
        {
            if !(1..=24).contains(&every_hours) {
                issues.push(
                    Rule::Schema,
                    BUSINESSES,
                    invalid(format!(
                        "Lieferrhythmus für `{}`: every_hours {every_hours} liegt nicht in 1–24",
                        offer.good
                    )),
                );
            }
            if lead_minutes == 0 {
                issues.push(
                    Rule::Schema,
                    BUSINESSES,
                    invalid(format!(
                        "Lieferzeit für `{}` muss größer als null sein",
                        offer.good
                    )),
                );
            }
        }
    }
}

/// Die Simulation rechnet Beginn, Ende und Lohn einer Schicht aus der Rolle, ohne den
/// Tagesplan zu fragen. Deshalb darf nichts gewürfelt sein.
fn check_opening(
    registry: &Registry,
    business: &BusinessDef,
    opening: &OpeningDef,
) -> Result<(), &'static str> {
    if business.openings.len() > 1 {
        return Err("höchstens eine je Betrieb");
    }
    let Some(role) = registry.roles.get(&opening.role) else {
        return Err("unbekannte Rolle");
    };
    if business.staff_roles.contains(&role.id) {
        return Err("steht in `staff_roles`; unbesetzt bliebe der Laden dann zu");
    }
    if role.shifts.is_empty() || role.shifts.iter().any(|s| s.jitter_minutes != 0) {
        return Err("braucht Schichten ohne Abweichung (`jitter_minutes: 0`)");
    }
    let mut days = BTreeSet::new();
    let mut all = role.shifts.iter().flat_map(|s| &s.days);
    if !all.all(|&day| days.insert(day)) {
        return Err("höchstens eine Schicht am Tag");
    }
    if role.income != IncomeKind::Wage || role.sick_pay != SickPay::Unpaid || role.weekly_wage == 0
    {
        return Err("braucht einen Lohn ohne Lohnfortzahlung");
    }
    if role.workplace_kind.is_none() {
        return Err("braucht einen Arbeitsort (`workplace_kind`)");
    }
    if !(1..=100).contains(&opening.min_presence_percent) || opening.warnings == 0 {
        return Err("Anwesenheit 1 bis 100 Prozent, mindestens eine Verwarnung");
    }
    if opening.bonus_percent > 100 {
        return Err("Lohnbonus höchstens 100 Prozent");
    }
    Ok(())
}

/// Objekttypen aller Möbel der Einheit (nur bekannte Typen).
fn unit_object_types<'a>(registry: &'a Registry, unit: &'a UnitDef) -> Vec<&'a ObjectType> {
    unit.rooms
        .iter()
        .flat_map(|r| &r.objects)
        .filter_map(|o| registry.objects.get(&o.object_type))
        .collect()
}

/// Interaktionen eines Objekttyps (nur bekannte).
fn interactions_of<'a>(
    registry: &'a Registry,
    object: &'a ObjectType,
) -> impl Iterator<Item = &'a Interaction> {
    object
        .interactions
        .iter()
        .filter_map(|id| registry.interactions.get(id))
}

/// Stehen alle Akteure der Interaktion am Objekt auf Staff-Slots?
fn on_staff_slots(object: &ObjectType, interaction: &Interaction) -> bool {
    !interaction.actors.is_empty()
        && interaction.actors.iter().all(|a| {
            object
                .slot(&a.slot)
                .is_some_and(|s| s.binding == SlotBinding::Staff)
        })
}

fn check_unit(registry: &Registry, def: &DistrictDef, unit: &UnitDef, issues: &mut Issues) {
    let Some(business_id) = &unit.business else {
        return;
    };
    let scope = district_scope(&def.id);
    let invalid = |reason: String| ContentError::Invalid {
        id: unit.id.clone(),
        reason,
    };
    if unit.kind != UnitKind::Shop {
        issues.push(
            Rule::References,
            &scope,
            invalid(format!(
                "`business` nur bei Läden, nicht bei {:?}",
                unit.kind
            )),
        );
        return;
    }
    let Some(business) = registry.businesses.get(business_id) else {
        issues.push(
            Rule::References,
            &scope,
            invalid(format!("unbekannter Betriebstyp `{business_id}`")),
        );
        return;
    };
    let label = if unit.name.is_empty() {
        format!("`{}`", unit.id)
    } else {
        format!("{} (`{}`)", unit.name, unit.id)
    };

    // Verkaufsräume: öffentlich mit Öffnungszeiten, nicht über Mitternacht.
    let sales: Vec<&str> = unit
        .rooms
        .iter()
        .filter(|r| r.access == AccessRule::Public && r.opening_hours.is_some())
        .map(|r| r.id.as_str())
        .collect();
    if sales.is_empty() {
        issues.push(
            Rule::Schema,
            &scope,
            invalid(format!(
                "{label}: Betrieb ohne Verkaufsraum (öffentlich mit Öffnungszeiten)"
            )),
        );
    }
    for room in &unit.rooms {
        if let Some(hours) = &room.opening_hours
            && hours.open_minute > hours.close_minute
        {
            issues.push(
                Rule::Schema,
                &scope,
                invalid(format!(
                    "{label}: Öffnungszeiten von `{}` über Mitternacht sind bei Betrieben \
                     nicht erlaubt",
                    room.id
                )),
            );
        }
    }

    // Auslagen und Herstellung.
    let objects = unit_object_types(registry, unit);
    if !registry.objects.is_empty() && !registry.interactions.is_empty() {
        for offer in &business.assortment {
            let displayed = objects
                .iter()
                .any(|o| interactions_of(registry, o).any(|i| takes(i, &offer.good)));
            if !displayed {
                issues.push(
                    Rule::References,
                    &scope,
                    invalid(format!("{label}: keine Auslage für `{}`", offer.good)),
                );
            }
            if offer.supply == Supply::Produced {
                let produced = objects.iter().any(|o| {
                    interactions_of(registry, o)
                        .any(|i| produces(i, &offer.good) && on_staff_slots(o, i))
                });
                if !produced {
                    issues.push(
                        Rule::References,
                        &scope,
                        invalid(format!(
                            "{label}: kein Objekt stellt `{}` her (ProduceGoods an einem \
                             Staff-Slot)",
                            offer.good
                        )),
                    );
                }
            }
        }
        let mut reported = BTreeSet::new();
        for object in &objects {
            for interaction in interactions_of(registry, object) {
                for good in produced_goods(interaction) {
                    let ok = business
                        .offer(good)
                        .is_some_and(|o| o.supply == Supply::Produced);
                    if !ok && reported.insert((interaction.id.as_str(), good)) {
                        issues.push(
                            Rule::References,
                            &scope,
                            invalid(format!(
                                "{label}: `{}` stellt `{good}` her, das Sortiment führt die \
                                 Ware nicht als `Produced`",
                                interaction.id
                            )),
                        );
                    }
                }
            }
        }
    }

    // Ausgang für Kundschaft (K8): von jedem Verkaufsraum über Räume der
    // Einheit, die nicht `StaffOnly` sind, zu einem Ort außerhalb.
    if let Some(layout) = registry.district_layout(&def.id) {
        let in_unit = |key: &str| {
            layout
                .place_id(key)
                .and_then(|id| layout.place_meta(id))
                .is_some_and(|m| m.unit_id.as_deref() == Some(unit.id.as_str()))
        };
        let customer_room = |key: &str| {
            layout
                .place_id(key)
                .and_then(|id| layout.place_meta(id))
                .is_some_and(|m| {
                    m.access != AccessRule::StaffOnly && m.access != AccessRule::Locked
                })
        };
        let mut neighbors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (a, b) in layout.connected_portals() {
            neighbors.entry(a.as_str()).or_default().push(b.as_str());
            neighbors.entry(b.as_str()).or_default().push(a.as_str());
        }
        for &start in &sales {
            let mut seen = BTreeSet::from([start]);
            let mut queue = VecDeque::from([start]);
            let mut exit = false;
            while let Some(cur) = queue.pop_front() {
                for &next in neighbors.get(cur).into_iter().flatten() {
                    if !customer_room(next) {
                        continue;
                    }
                    if !in_unit(next) {
                        exit = true;
                        break;
                    }
                    if seen.insert(next) {
                        queue.push_back(next);
                    }
                }
                if exit {
                    break;
                }
            }
            if !exit {
                issues.push(
                    Rule::References,
                    &scope,
                    invalid(format!(
                        "{label}: kein Ausgang für Kundschaft aus `{start}` (ohne Personalräume)"
                    )),
                );
            }
        }
    }
}

/// Balance-Abschnitt `businesses`: Verweise der Laufkundschaft auf Betriebstypen
/// und deren Sortiment. Die Wertebereiche prüft `BusinessBalance::findings`.
fn check_balance(registry: &Registry, issues: &mut Issues) {
    const BALANCE: &str = "balance.ron";
    for (business_id, walk_in) in &registry.balance.businesses.walk_in {
        let invalid = |reason: String| ContentError::Invalid {
            id: format!("balance.businesses.walk_in.{business_id}"),
            reason,
        };
        let Some(business) = registry.businesses.get(business_id) else {
            issues.push(
                Rule::Schema,
                BALANCE,
                invalid(format!("unbekannter Betriebstyp `{business_id}`")),
            );
            continue;
        };
        for good in walk_in.units.keys() {
            if business.offer(good).is_none() {
                issues.push(
                    Rule::Schema,
                    BALANCE,
                    invalid(format!(
                        "Ware `{good}` steht nicht im Sortiment von `{business_id}`"
                    )),
                );
            }
            // Der Zufluss ist pauschal; Pfand buchte dabei niemand.
            if crate::goods::unit_deposit(&registry.goods, good).is_positive() {
                issues.push(
                    Rule::Schema,
                    BALANCE,
                    invalid(format!("Ware `{good}` hat Pfand")),
                );
            }
        }
    }
    for (business_id, drinks) in &registry.balance.businesses.walk_in_drinks {
        let mut found = |reason: String| {
            let id = format!("balance.businesses.walk_in_drinks.{business_id}");
            issues.push(Rule::Schema, BALANCE, ContentError::Invalid { id, reason });
        };
        let Some(business) = registry.businesses.get(business_id) else {
            found(format!("unbekannter Betriebstyp `{business_id}`"));
            continue;
        };
        let own_deposit = |good: &str| {
            let def = registry.goods.get(good)?;
            Some(def.deposit.is_positive())
        };
        let container = drinks.crate_offer.as_ref().map(|c| &c.good);
        for good in drinks.per_hour.keys().chain(container) {
            if business.offer(good).is_none() {
                found(format!(
                    "Ware `{good}` steht nicht im Sortiment von `{business_id}`"
                ));
            }
        }
        for good in drinks.per_hour.keys() {
            // Übrig bleiben muss Leergut, sonst ginge das Pfand verloren.
            let rest = registry.goods.get(good).and_then(|g| g.remains.as_deref());
            if rest.and_then(own_deposit) != Some(true) {
                found(format!("Ware `{good}` hinterlässt kein Leergut mit Pfand"));
            }
        }
        if let Some(good) = container
            && own_deposit(good) != Some(true)
        {
            found(format!("Kasten `{good}` hat kein eigenes Pfand"));
        }
    }
}

/// Testfixture: der Repository-Content.
#[cfg(test)]
fn fixture() -> Registry {
    crate::goods::fixture()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goods::findings;

    /// Gekürztes Testviertel: ein Laden mit Verkaufsraum, Lager und Gehweg.
    const SHOP: &str = r#"
DistrictDef(
    id: "biz_test",
    name: "Betriebstest",
    buildings: [
        BuildingDef(
            id: "house",
            name: "Haus",
            address: "Teststraße 1",
            owner: "landlord",
            floors: 1,
            units: [
                UnitDef(
                    id: "corner_shop",
                    kind: Shop,
                    name: "Eckladen",
                    business: Some("kiosk"),
                    rooms: [
                        RoomDef(
                            id: "corner_floor",
                            kind: "kiosk",
                            rect: GridRect(x: 0, y: 0, w: 6, h: 6),
                            access: Public,
                            opening_hours: Some(OpeningHours(open_minute: 480, close_minute: 1080)),
                            capacity: 6,
                            objects: [
                                PlacedObjectDef(id: "corner_display", object_type: "kiosk_display"),
                                PlacedObjectDef(id: "corner_cooler", object_type: "drink_cooler"),
                            ],
                        ),
                        RoomDef(
                            id: "corner_store",
                            kind: "kiosk_storage",
                            rect: GridRect(x: 6, y: 0, w: 4, h: 6),
                            access: StaffOnly,
                            capacity: 2,
                        ),
                    ],
                ),
            ],
        ),
    ],
    outdoor: [
        OutdoorZoneDef(id: "biz_sidewalk", kind: Street, rect: GridRect(x: 0, y: 6, w: 10, h: 4)),
    ],
    portals: [
        PortalDef(a: "corner_floor", b: "biz_sidewalk", kind: Door(lockable: true), position: Some((3.0, 6.0))),
        PortalDef(a: "corner_floor", b: "corner_store", kind: Passage, position: Some((6.0, 3.0))),
    ],
)
"#;

    fn with_shop(edit: impl Fn(&mut String)) -> Registry {
        let mut reg = fixture();
        let mut text = SHOP.to_owned();
        edit(&mut text);
        reg.load_district_str(&text).unwrap();
        reg
    }

    fn assert_found(reg: &Registry, text: &str) {
        let found = findings(reg);
        assert!(found.iter().any(|f| f.contains(text)), "{text}: {found:#?}");
    }

    #[test]
    fn parses_businesses_file() {
        let file: BusinessesFile = ron::from_str(
            r#"BusinessesFile(businesses: [
                Business(id: "kiosk", staff_roles: ["shopkeeper"], assortment: [
                    Offer(good: "snack", target: 20, supply: Delivery(every_hours: 1, lead_minutes: 60)),
                    Offer(good: "bread", target: 3, supply: Produced),
                ]),
            ])"#,
        )
        .unwrap();
        let kiosk = &file.businesses[0];
        assert!(kiosk.name.is_empty());
        assert_eq!(
            kiosk.offer("snack").unwrap().supply,
            Supply::Delivery {
                every_hours: 1,
                lead_minutes: 60
            }
        );
        assert_eq!(kiosk.offer("bread").unwrap().supply, Supply::Produced);
        assert!(kiosk.offer("tools").is_none());
    }

    /// Der ausgelieferte Content kennt Bäckerei und Kiosk; ein Laden mit
    /// Verweis, Auslage und Ausgang ist gültig.
    #[test]
    fn shipped_businesses_and_a_valid_shop() {
        let reg = fixture();
        assert_eq!(
            reg.businesses.keys().collect::<Vec<_>>(),
            ["bakery", "kiosk", "pub"]
        );
        assert_eq!(reg.businesses["kiosk"].assortment.len(), 8);
        let reg = with_shop(|_| {});
        assert_eq!(findings(&reg), Vec::<String>::new());
    }

    /// Betriebstyp: Rolle, doppelte, unbekannte oder leere Ware, Lieferrhythmus.
    #[test]
    fn rejects_invalid_business_types() {
        let edit = |f: &dyn Fn(&mut BusinessDef)| {
            let mut reg = fixture();
            f(reg.businesses.get_mut("kiosk").unwrap());
            findings(&reg)
        };
        let one = |found: Vec<String>, text: &str| {
            assert_eq!(found.len(), 1, "{found:#?}");
            assert!(found[0].contains(text), "{found:#?}");
        };
        one(
            edit(&|b| b.staff_roles.push("verkäufer".into())),
            "References businesses.ron: ungültige Definition `kiosk`: unbekannte Rolle `verkäufer`",
        );
        one(
            edit(&|b| {
                let first = b.assortment[0].clone();
                b.assortment.push(first);
            }),
            "Ware `snack` doppelt",
        );
        one(
            edit(&|b| b.assortment[0].target = 0),
            "Zielbestand für `snack` muss größer als null sein",
        );
        one(
            edit(&|b| {
                b.assortment[0].supply = Supply::Delivery {
                    every_hours: 0,
                    lead_minutes: 60,
                }
            }),
            "every_hours 0 liegt nicht in 1–24",
        );
        one(
            edit(&|b| {
                b.assortment[0].supply = Supply::Delivery {
                    every_hours: 1,
                    lead_minutes: 0,
                }
            }),
            "Lieferzeit für `snack` muss größer als null sein",
        );
        let mut reg = fixture();
        let kiosk = reg.businesses["kiosk"].clone();
        assert!(matches!(
            reg.insert_business(kiosk),
            Err(ContentError::DuplicateId {
                kind: "businesses",
                ..
            })
        ));
    }

    /// Verweis an der Einheit: nur Läden, nur bekannte Typen.
    #[test]
    fn unit_reference_rules() {
        let reg = with_shop(|t| *t = t.replace("Some(\"kiosk\")", "Some(\"kiosque\")"));
        assert_found(
            &reg,
            "References Viertel `biz_test`: ungültige Definition `corner_shop`: unbekannter \
             Betriebstyp `kiosque`",
        );
        let reg = with_shop(|t| *t = t.replace("kind: Shop", "kind: Common"));
        assert_found(&reg, "`business` nur bei Läden, nicht bei Common");
    }

    /// Je Sortiment-Ware eine Auslage; `Produced` braucht ein Objekt mit
    /// `ProduceGoods` an einem Staff-Slot, und umgekehrt.
    #[test]
    fn displays_and_production_are_checked() {
        let reg = with_shop(|t| *t = t.replace("\"kiosk_display\"", "\"bakery_display\""));
        let found = findings(&reg);
        for good in ["snack", "tools", "spare_parts"] {
            assert!(
                found.iter().any(|f| f.contains(&format!(
                    "Eckladen (`corner_shop`): keine Auslage für `{good}`"
                ))),
                "{found:#?}"
            );
        }

        let mut reg = with_shop(|_| {});
        reg.businesses.get_mut("kiosk").unwrap().assortment[0].supply = Supply::Produced;
        assert_found(
            &reg,
            "kein Objekt stellt `snack` her (ProduceGoods an einem Staff-Slot)",
        );

        // Ein Ofen, der nur `ProduceGoods("snack")` hat (statt Brot und
        // Frühstück aus dem Content): gilt erst, wenn das Sortiment die Ware
        // als `Produced` führt.
        let mut reg = with_shop(|t| {
            *t = t.replace(
                "PlacedObjectDef(id: \"corner_display\", object_type: \"kiosk_display\"),",
                "PlacedObjectDef(id: \"corner_display\", object_type: \"kiosk_display\"),\n\
                 PlacedObjectDef(id: \"corner_oven\", object_type: \"bakery_oven\"),",
            )
        });
        let bake = reg.interactions.get_mut("oven.bake").unwrap();
        bake.effects
            .retain(|e| !matches!(e, Effect::ProduceGoods { .. }));
        bake.effects.push(Effect::ProduceGoods {
            good: "snack".into(),
            qty: 2,
        });
        assert_found(
            &reg,
            "`oven.bake` stellt `snack` her, das Sortiment führt die Ware nicht als `Produced`",
        );
        reg.businesses.get_mut("kiosk").unwrap().assortment[0].supply = Supply::Produced;
        assert_eq!(findings(&reg), Vec::<String>::new());
    }

    /// `shop.leave` (Entwurf 2.6): Form fest, Pflicht bei einem Betrieb.
    #[test]
    fn shop_leave_task_is_checked() {
        let reg = with_shop(|_| {});
        assert_eq!(findings(&reg), Vec::<String>::new());
        let mut wrong = with_shop(|_| {});
        let task = wrong.tasks.get_mut(SHOP_LEAVE_TASK).unwrap();
        task.inputs = vec!["door".into()];
        task.steps = vec![StepDef::GoTo("$door".into())];
        assert_found(
            &wrong,
            "Schema tasks.ron: ungültige Definition `shop.leave`: braucht genau die Eingabe \
             `exit` und den Schritt `GoTo(\"$exit\")`",
        );
        let mut two = with_shop(|_| {});
        two.tasks
            .get_mut(SHOP_LEAVE_TASK)
            .unwrap()
            .steps
            .push(StepDef::GoTo("$exit".into()));
        assert_found(&two, "braucht genau die Eingabe `exit`");
        let mut missing = with_shop(|_| {});
        missing.tasks.remove(SHOP_LEAVE_TASK);
        assert_found(
            &missing,
            "`shop.leave`: fehlt; ohne ihn verlässt niemand einen geschlossenen Betrieb",
        );
        // Ohne Betrieb im Content ist er nicht Pflicht.
        let mut plain = fixture();
        plain.tasks.remove(SHOP_LEAVE_TASK);
        assert_eq!(findings(&plain), Vec::<String>::new());
    }

    /// Verkaufsraum, Mitternacht, Ausgang für Kundschaft (K8).
    #[test]
    fn sales_room_and_customer_exit() {
        let reg = with_shop(|t| {
            *t = t.replace(
                "opening_hours: Some(OpeningHours(open_minute: 480, close_minute: 1080)),",
                "",
            )
        });
        assert_found(
            &reg,
            "Eckladen (`corner_shop`): Betrieb ohne Verkaufsraum (öffentlich mit Öffnungszeiten)",
        );
        let reg = with_shop(|t| {
            *t = t.replace(
                "open_minute: 480, close_minute: 1080",
                "open_minute: 1080, close_minute: 120",
            )
        });
        assert_found(
            &reg,
            "Öffnungszeiten von `corner_floor` über Mitternacht sind bei Betrieben nicht erlaubt",
        );
        // Einziger Ausgang hinter dem Lager: kein Weg hinaus für Kundschaft.
        let reg = with_shop(|t| {
            *t = t.replace(
                "PortalDef(a: \"corner_floor\", b: \"biz_sidewalk\"",
                "PortalDef(a: \"corner_store\", b: \"biz_sidewalk\"",
            )
        });
        assert_found(
            &reg,
            "Eckladen (`corner_shop`): kein Ausgang für Kundschaft aus `corner_floor` (ohne \
             Personalräume)",
        );
    }

    /// Balance-Abschnitt: Laufkundschaft nur für Betriebstypen und deren Sortiment.
    #[test]
    fn walk_in_must_reference_business_and_assortment() {
        use crate::balance::WalkInDef;
        let mut reg = fixture();
        reg.balance.businesses.walk_in.insert(
            "metzgerei".into(),
            WalkInDef {
                daily_cents: 100,
                units: BTreeMap::new(),
            },
        );
        assert_found(
            &reg,
            "Schema balance.ron: ungültige Definition `balance.businesses.walk_in.metzgerei`: \
             unbekannter Betriebstyp `metzgerei`",
        );
        let mut reg = fixture();
        reg.balance.businesses.walk_in.insert(
            "kiosk".into(),
            WalkInDef {
                daily_cents: 100,
                units: BTreeMap::from([("bread".to_owned(), 1)]),
            },
        );
        assert_found(&reg, "Ware `bread` steht nicht im Sortiment von `kiosk`");
        let mut reg = fixture();
        reg.balance.businesses.hold_minutes = 5;
        assert_found(&reg, "balance.businesses.hold_minutes");
    }

    /// Getränke der Laufkundschaft: Verweise, Leergut mit Pfand und Wertebereiche.
    #[test]
    fn walk_in_drinks_are_checked() {
        use crate::balance::{CrateDef, PlaceWeights, WalkInDrinksDef};
        let load = |business: &str, edit: &dyn Fn(&mut WalkInDrinksDef)| {
            let mut def = WalkInDrinksDef {
                per_hour: BTreeMap::from([("beer".to_owned(), 3)]),
                drunk_here_permille: 1_000,
                crate_offer: Some(CrateDef {
                    good: "beer_crate_empty".into(),
                    day_permille: 1_000,
                }),
                place_weights: PlaceWeights {
                    sidewalk: 1,
                    ..PlaceWeights::default()
                },
            };
            edit(&mut def);
            let mut reg = fixture();
            let drinks = &mut reg.balance.businesses.walk_in_drinks;
            drinks.insert(business.into(), def);
            reg
        };
        assert_eq!(findings(&load("kiosk", &|_| ())), Vec::<String>::new());
        assert_found(&load("metzgerei", &|_| ()), "unbekannter Betriebstyp");
        assert_found(&load("bakery", &|_| ()), "`beer` steht nicht im Sortiment");
        type Case<'a> = (&'a str, &'a dyn Fn(&mut WalkInDrinksDef));
        let crate_good = |def: &mut WalkInDrinksDef, good: &str| {
            def.crate_offer.as_mut().unwrap().good = good.into();
        };
        let cases: [Case; 7] = [
            ("`snack` hinterlässt kein Leergut mit Pfand", &|d| {
                d.per_hour.insert("snack".into(), 1);
            }),
            ("Kasten `beer` hat kein eigenes Pfand", &|d| {
                crate_good(d, "beer")
            }),
            ("Ware `bread` steht nicht im Sortiment", &|d| {
                crate_good(d, "bread")
            }),
            ("walk_in_drinks.kiosk.drunk_here_permille", &|d| {
                d.drunk_here_permille = 1_001;
            }),
            ("walk_in_drinks.kiosk.crate.day_permille", &|d| {
                d.crate_offer.as_mut().unwrap().day_permille = 1_001;
            }),
            ("1001 liegt über 1000", &|d| {
                d.place_weights.courtyard = 1_001;
            }),
            ("das Leergut hat keinen Ort", &|d| {
                d.place_weights = PlaceWeights::default();
            }),
        ];
        for (text, edit) in cases {
            assert_found(&load("kiosk", edit), text);
        }
    }

    /// Eine Stelle, mit der die Regeln für Schicht, Lohn und Betrieb nicht aufgehen, fällt
    /// beim Laden auf, ebenso eine Bewerbung für Bewohner.
    #[test]
    fn unpassende_stelle() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
        let load = || Registry::load_dir(dir).unwrap();
        load().validate().unwrap();
        // Weit genug weg für die Regeln der Rolle.
        fn evening(shift: &crate::ShiftDef) -> crate::ShiftDef {
            crate::ShiftDef {
                start_minute: 1_080,
                end_minute: 1_200,
                ..shift.clone()
            }
        }
        type Edit = fn(&mut BusinessDef, &mut crate::RoleDef);
        let cases: [(Edit, &str); 13] = [
            (
                |b, _| b.openings.push(b.openings[0].clone()),
                "höchstens eine je",
            ),
            (
                |b, _| b.openings[0].role = "mond".into(),
                "unbekannte Rolle",
            ),
            (
                |b, _| b.staff_roles.push("bakery_helper".into()),
                "staff_roles",
            ),
            (|_, r| r.shifts[0].jitter_minutes = 5, "ohne Abweichung"),
            (|_, r| r.shifts.clear(), "ohne Abweichung"),
            (
                |_, r| r.shifts.push(evening(&r.shifts[0])),
                "eine Schicht am Tag",
            ),
            (|_, r| r.sick_pay = SickPay::Continued, "Lohnfortzahlung"),
            (|_, r| r.weekly_wage = 0, "Lohnfortzahlung"),
            (|_, r| r.workplace_kind = None, "Arbeitsort"),
            (|b, _| b.openings[0].min_presence_percent = 0, "1 bis 100"),
            (|b, _| b.openings[0].min_presence_percent = 101, "1 bis 100"),
            (|b, _| b.openings[0].warnings = 0, "eine Verwarnung"),
            (|b, _| b.openings[0].bonus_percent = 101, "Lohnbonus"),
        ];
        for (edit, expected) in cases {
            let mut reg = load();
            let mut bakery = reg.businesses["bakery"].clone();
            let mut role = reg.roles["bakery_helper"].clone();
            edit(&mut bakery, &mut role);
            reg.businesses.insert("bakery".into(), bakery);
            reg.roles.insert("bakery_helper".into(), role);
            let error = reg.validate().unwrap_err().to_string();
            assert!(error.contains(expected), "{expected}: {error}");
        }
        use crate::ExecutionMode::{Npc, PlayerActive, PlayerAuto};
        let modes = [
            ("job.quit", vec![Npc, PlayerAuto], "QuitJob nur"),
            ("job.quit", vec![Npc], "QuitJob nur"),
            ("job.apply", vec![Npc], "ApplyForJob nur"),
            ("job.apply", vec![PlayerAuto], "ApplyForJob nur"),
            (
                "job.apply",
                vec![Npc, PlayerActive, PlayerAuto],
                "ApplyForJob nur",
            ),
        ];
        for (id, modes, expected) in modes {
            let mut reg = load();
            reg.interactions.get_mut(id).unwrap().modes = modes;
            let error = reg.validate().unwrap_err().to_string();
            assert!(error.contains(expected), "{id}: {error}");
        }
    }
}
