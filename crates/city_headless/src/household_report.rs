//! Haushalts-Kennzahlen (Issue #52): Tagesdifferenzen der Zähler in
//! `HouseholdChores` und `GoodsCounters`, die Bezieher aus `BenefitStats`
//! und der Vorrat am Tagesende (alles Zustand). Nur
//! `notunterkunft_mit_wohnung` kommt aus den Task-Ereignissen.

use crate::GoodsMetrics;
use crate::context::{RunContext, place_of_object};
use city_content::{AccessRule, HouseholdKind, Registry};
use city_core::{HouseholdId, PlaceId};
use city_sim::household::{ChoreCounters, HouseholdChores, pantry_stock};
use city_sim::scheduler::AgentIndex;
use city_sim::{BenefitStats, Households, KnownPlaces, SimWorld, TaskEvent, TaskEventKind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Haushalts-Kennzahlen eines Spieltags (Issue #52, Entwurf 10). Ströme sind
/// Tagesdifferenzen gehashter Zähler, Bestände gelten am Tagesende.
/// Schlüssel der Aufgaben ist die Art (`groceries`, `food_bank`), der
/// Haushalte `<viertel>/<einheit>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HouseholdMetrics {
    /// Verteilt: um 04:00, neu verteilt und offen übernommen
    /// (`aufgaben_verteilt`).
    pub chores_assigned: BTreeMap<String, u64>,
    /// Offen angelegt (`aufgaben_offen`).
    pub chores_opened: BTreeMap<String, u64>,
    /// Erledigt (`aufgaben_erledigt`).
    pub chores_done: BTreeMap<String, u64>,
    /// Neu verteilt (`aufgaben_neu_verteilt`).
    pub chores_reassigned: BTreeMap<String, u64>,
    /// Doppelt erledigt, soll 0 sein (`aufgaben_doppelt`).
    pub chores_duplicate: BTreeMap<String, u64>,
    /// Verfallen, über alle Gründe (`aufgaben_verfallen`).
    pub chores_expired: BTreeMap<String, u64>,
    /// Tafel: ausgegebene Portionen je Haushalt (`tafel_ausgaben`).
    pub food_bank_portions: BTreeMap<String, u64>,
    /// Haushalte mit Sozialleistung am Zahltag dieses Tages
    /// (`sozialleistung_bezieher`).
    pub benefit_recipients: u32,
    /// Verbrauchte Portionen nach Quelle (`verbrauch_quelle`): „tafel“
    /// (Tag `food_bank`), sonst „gekocht“ (Tag `ingredient`), sonst
    /// „gekauft“ (Tag `food`). Zählt Verbrauch, nicht Mahlzeiten.
    pub consumed_by_source: BTreeMap<String, u64>,
    /// Vorrat (Portionen mit Tag `ingredient`) je Haushalt am Tagesende
    /// (`vorrat`), jeder Haushalt.
    pub pantry: BTreeMap<String, u64>,
    /// Tasks von Bewohnern mit Wohnung an Objekten der Notunterkunft
    /// (`notunterkunft_mit_wohnung`, soll 0 sein, solange nichts kaputt ist).
    /// Aus Ereignissen abgeleitet, kein Sim-Zustand.
    pub shelter_with_home: u64,
}

impl HouseholdMetrics {
    /// CSV-Zeilen als (Kennzahl, Schlüssel, Wert): Ströme je Art bzw. Haushalt nur mit
    /// Werten, Bezieher, Vorrat je Haushalt und Notunterkunft immer.
    pub(crate) fn csv_rows(&self) -> Vec<(&'static str, &str, u64)> {
        let mut rows: Vec<(&'static str, &str, u64)> = Vec::new();
        for (metric, per_key) in [
            ("aufgaben_verteilt", &self.chores_assigned),
            ("aufgaben_offen", &self.chores_opened),
            ("aufgaben_erledigt", &self.chores_done),
            ("aufgaben_neu_verteilt", &self.chores_reassigned),
            ("aufgaben_doppelt", &self.chores_duplicate),
            ("aufgaben_verfallen", &self.chores_expired),
            ("tafel_ausgaben", &self.food_bank_portions),
            ("verbrauch_quelle", &self.consumed_by_source),
        ] {
            rows.extend(per_key.iter().map(|(key, &n)| (metric, &**key, n)));
        }
        let recipients = u64::from(self.benefit_recipients);
        rows.push(("sozialleistung_bezieher", "", recipients));
        let pantry = self.pantry.iter();
        rows.extend(pantry.map(|(household, &n)| ("vorrat", &**household, n)));
        rows.push(("notunterkunft_mit_wohnung", "", self.shelter_with_home));
        rows
    }
}

/// Schlüssel einer Haushaltsaufgabe in Report und CSV.
const fn chore_kind_key(kind: HouseholdKind) -> &'static str {
    match kind {
        HouseholdKind::Groceries => "groceries",
        HouseholdKind::FoodBank => "food_bank",
    }
}

/// Haushalts-Kennzahlen des Tages `day` (0-basiert) am Tagesende: Differenz
/// der Aufgabenzähler zu `before`, Bezieher aus `BenefitStats`, Verbrauch
/// nach Quelle aus dem Waren-Verbrauch des Tages (`goods.consumed`) und der
/// Vorrat je Haushalt. `shelter_with_home` setzt [`HouseholdLog`].
fn household_metrics(
    registry: &Registry,
    before: &ChoreCounters,
    sim: &SimWorld,
    goods: &GoodsMetrics,
    keys: &BTreeMap<HouseholdId, String>,
    day: u64,
) -> HouseholdMetrics {
    let world = sim.world();
    let mut m = chore_metrics(before, &world.resource::<HouseholdChores>().counters, keys);
    let stats = world.resource::<BenefitStats>();
    // Der Spieler ist kein Bewohner und zählt nicht als Bezieher (Notiz 0050).
    let paid = |hh: &HouseholdId| stats.recipients.get(&day).is_some_and(|r| r.contains(hh));
    let player = usize::from(sim.player_household().as_ref().is_some_and(paid));
    m.benefit_recipients = (stats.count_on(day) - player) as u32;
    for (good, &n) in &goods.consumed {
        let tags = registry.goods.get(good).map_or(&[][..], |g| &g.tags[..]);
        let has = |tag: &str| tags.iter().any(|t| t == tag);
        let source = if has("food_bank") {
            "tafel"
        } else if has("ingredient") {
            "gekocht"
        } else if has("food") {
            "gekauft"
        } else {
            continue;
        };
        *m.consumed_by_source.entry(source.to_owned()).or_default() += n;
    }
    for &hh in world.resource::<Households>().0.keys() {
        m.pantry
            .insert(household_key(keys, hh), u64::from(pantry_stock(world, hh)));
    }
    m
}

/// Schlüssel `<viertel>/<einheit>` der Haushalte, die jetzt da sind.
fn household_keys_of(sim: &SimWorld) -> BTreeMap<HouseholdId, String> {
    let households = sim.world().resource::<Households>().0.values();
    households
        .map(|h| (h.id, format!("{}/{}", h.district, h.unit)))
        .collect()
}

/// Schlüssel `<viertel>/<einheit>` eines Haushalts; ohne Eintrag (nicht vom
/// Start) die ID in Anzeigeform.
fn household_key(keys: &BTreeMap<HouseholdId, String>, hh: HouseholdId) -> String {
    keys.get(&hh).cloned().unwrap_or_else(|| hh.to_string())
}

/// Tagesdifferenzen der Aufgabenzähler (`after − before`): je Art, verfallen
/// über alle Gründe; Tafel-Portionen je Haushalt. Nur Einträge > 0.
pub(crate) fn chore_metrics(
    before: &ChoreCounters,
    after: &ChoreCounters,
    keys: &BTreeMap<HouseholdId, String>,
) -> HouseholdMetrics {
    fn per_kind<K: Ord>(
        now: &BTreeMap<K, u64>,
        then: &BTreeMap<K, u64>,
        kind_of: impl Fn(&K) -> HouseholdKind,
    ) -> BTreeMap<String, u64> {
        let mut out: BTreeMap<String, u64> = BTreeMap::new();
        for (k, n) in now {
            let d = n - then.get(k).copied().unwrap_or(0);
            if d > 0 {
                *out.entry(chore_kind_key(kind_of(k)).to_owned())
                    .or_default() += d;
            }
        }
        out
    }
    let mut m = HouseholdMetrics {
        chores_assigned: per_kind(&after.assigned, &before.assigned, |k| *k),
        chores_opened: per_kind(&after.opened, &before.opened, |k| *k),
        chores_done: per_kind(&after.done, &before.done, |k| *k),
        chores_reassigned: per_kind(&after.reassigned, &before.reassigned, |k| *k),
        chores_duplicate: per_kind(&after.duplicate, &before.duplicate, |k| *k),
        chores_expired: per_kind(&after.expired, &before.expired, |(k, _)| *k),
        ..Default::default()
    };
    for (&hh, n) in &after.food_bank_portions {
        let d = n - before.food_bank_portions.get(&hh).copied().unwrap_or(0);
        if d > 0 {
            *m.food_bank_portions
                .entry(household_key(keys, hh))
                .or_default() += d;
        }
    }
    m
}

/// Orte der Notunterkunft: Zugang nur für Wohnungslose (`HomelessOnly`) oder
/// zusätzlich bei fehlender Ausstattung der Wohnung (`HomelessOrLacking`).
pub(crate) fn shelter_places(registry: &Registry, districts: &[String]) -> BTreeSet<PlaceId> {
    districts
        .iter()
        .filter_map(|d| registry.district_layout(d))
        .flat_map(|layout| {
            layout.place_ids().values().filter(|&&id| {
                layout.place_meta(id).is_some_and(|m| {
                    matches!(
                        m.access,
                        AccessRule::HomelessOnly | AccessRule::HomelessOrLacking { .. }
                    )
                })
            })
        })
        .copied()
        .collect()
}

/// Beginnt ein Bewohner mit Wohnung einen Task an einem Objekt der
/// Notunterkunft? (wie `housed_residents_never_use_the_shelter`)
pub(crate) fn uses_shelter_with_home(
    sim: &SimWorld,
    shelter: &BTreeSet<PlaceId>,
    ev: &TaskEvent,
) -> bool {
    if !matches!(ev.kind, TaskEventKind::Started { .. }) {
        return false;
    }
    let Some(place) = ev.object_id.and_then(|o| place_of_object(sim, o)) else {
        return false;
    };
    if !shelter.contains(&place) {
        return false;
    }
    let world = sim.world();
    world
        .resource::<AgentIndex>()
        .0
        .get(&ev.agent)
        .and_then(|&e| world.get::<KnownPlaces>(e))
        .is_some_and(|k| k.home.is_some())
}

/// Misst die Haushalte je Tag.
pub(crate) struct HouseholdLog {
    /// Schlüssel aller Haushalte vom Start und des Spielers ab seinem Einzug, auch nach
    /// einem Wegzug.
    keys: BTreeMap<HouseholdId, String>,
    /// Aufgabenzähler am Ende des Vortags.
    before: ChoreCounters,
    shelter: BTreeSet<PlaceId>,
    /// `shelter_with_home` je Spieltag.
    shelter_with_home: BTreeMap<u64, u64>,
}

impl HouseholdLog {
    pub(crate) fn new(ctx: &RunContext, sim: &SimWorld) -> Self {
        Self {
            keys: household_keys_of(sim),
            before: sim.world().resource::<HouseholdChores>().counters.clone(),
            shelter: shelter_places(ctx.registry, &ctx.config.districts),
            shelter_with_home: BTreeMap::new(),
        }
    }

    /// Der Spieler ist eingezogen oder ein neuer Mieter.
    pub(crate) fn moved_in(&mut self, sim: &SimWorld) {
        self.keys.extend(household_keys_of(sim));
    }

    pub(crate) fn observe(&mut self, sim: &SimWorld, ev: &TaskEvent) {
        if uses_shelter_with_home(sim, &self.shelter, ev) {
            *self.shelter_with_home.entry(ev.at.day()).or_default() += 1;
        }
    }

    /// Kennzahlen des Spieltags `day` (0-basiert), der gerade endet, mit seinen Waren
    /// `goods`.
    pub(crate) fn day_end(
        &mut self,
        registry: &Registry,
        sim: &SimWorld,
        goods: &GoodsMetrics,
        day: u64,
    ) -> HouseholdMetrics {
        let mut metrics = household_metrics(registry, &self.before, sim, goods, &self.keys, day);
        metrics.shelter_with_home = self.shelter_with_home.remove(&day).unwrap_or(0);
        self.before = sim.world().resource::<HouseholdChores>().counters.clone();
        metrics
    }
}
