//! Ein Lauf des Monitors ([`Run`]) und seine zwischengespeicherten Ansichten
//! ([`Views`]).
//!
//! Das Fenster zeichnet bei jeder Mausbewegung neu, die Simulation ändert sich
//! dabei nicht. [`Views`] baut eine Ansicht deshalb nur, wenn sich der Stand des
//! Laufs oder ein Argument geändert hat. Zwei Regeln halten das richtig:
//!
//! - Der Lauf ist nur über [`Run`] veränderlich, und jede Änderung gibt ihm einen
//!   neuen [`Stand`]. Auch ein neuer Lauf hat einen eigenen.
//! - Der Schlüssel einer Ansicht enthält alles, was sie außer dem Lauf braucht.
//!   Es kommt nur als Argument herein.
//!
//! Zwischengespeichert ist nur, was messbar kostet (Issue #265).

use crate::buildings::{self, ChainRow, DefectRow, TempChart, UnitRef, UnitRow};
use crate::contracts::{ContractsView, Tenancy, contracts_view, tenancy};
use crate::economy::{EconomyView, Scope, economy_view};
use crate::history::{History, next_sample};
use crate::views::{self, AgentDetail, AgentRow, GoodsCounterSummary, InventoryOverview};
use crate::warnings::{Jump, WarningKind, WarningRow, jump_target, warning_rows_named};
use city_content::Registry;
use city_core::{AgentId, PlaceId, SimTime};
use city_sim::SimWorld;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Marke für einen Zustand eines Laufs, im ganzen Programm einmalig: Gleicher
/// Stand heißt gleiche Daten, auch über Läufe hinweg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand(u64);

impl Stand {
    fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// Simulation und Aufzeichnung mit dem Content, auf dem sie laufen. Lesen darf
/// jeder, vorrücken nur [`Run::advance`] und [`Run::advance_for`].
pub struct Run {
    registry: Registry,
    sim: SimWorld,
    history: History,
    stand: Stand,
}

impl Run {
    pub fn new(registry: Registry, sim: SimWorld, history: History) -> Self {
        Self {
            registry,
            sim,
            history,
            stand: Stand::next(),
        }
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn sim(&self) -> &SimWorld {
        &self.sim
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn now(&self) -> SimTime {
        self.sim.now()
    }

    #[cfg(test)]
    pub(crate) fn state_hash(&mut self) -> u64 {
        self.sim.state_hash()
    }

    /// Rückt bis `target` vor, in einem Stück.
    pub fn advance(&mut self, target: SimTime) {
        self.stand = Stand::next();
        self.history.advance(&mut self.sim, target);
    }

    /// Rückt höchstens bis `target` vor und hört auf, sobald `budget` verbraucht
    /// ist, frühestens nach einem Abschnitt der Aufzeichnung. Gibt zurück, ob
    /// `target` erreicht ist.
    ///
    /// Unterbrochen wird nur, wo die Aufzeichnung ohnehin einsammelt. In Stücken
    /// kommt deshalb dasselbe heraus wie mit [`Run::advance`].
    pub fn advance_for(&mut self, target: SimTime, budget: Duration) -> bool {
        let start = Instant::now();
        while self.now() < target {
            self.advance(next_sample(self.now()).min(target));
            if start.elapsed() >= budget {
                break;
            }
        }
        self.now() >= target
    }
}

/// Der letzte Wert zu einem Schlüssel.
struct Cached<K, V>(Option<(Stand, K, Rc<V>)>);

impl<K, V> Default for Cached<K, V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq, V> Cached<K, V> {
    fn get(&mut self, run: &Run, key: K, build: impl FnOnce(&K) -> V) -> Rc<V> {
        match &self.0 {
            Some((stand, known, value)) if *stand == run.stand && *known == key => value.clone(),
            _ => {
                let value = Rc::new(build(&key));
                self.0 = Some((run.stand, key, value.clone()));
                value
            }
        }
    }
}

/// Was die Gebäude-Ansicht zur gewählten Einheit zeigt.
pub struct UnitView {
    pub tenancy: Option<Tenancy>,
    /// Verlauf des gewählten Raums.
    pub chart: Option<TempChart>,
    /// Mängel dieser Einheit, offene zuerst.
    pub defects: Vec<DefectRow>,
    pub chain: Vec<ChainRow>,
}

/// Auswahl hinter einem [`UnitView`].
#[derive(Clone, Debug, PartialEq)]
pub struct UnitChoice {
    pub unit: UnitRef,
    /// Ob die Einheit eine Heizquelle hat.
    pub heated: bool,
    pub room: Option<PlaceId>,
    /// Tag der Temperaturkurve.
    pub day: u64,
    /// Tage der Ereigniskette.
    pub chain: Range<u64>,
}

/// Je Ansicht der zuletzt gebaute Stand. Leer ist immer richtig, nur langsamer.
#[derive(Default)]
pub struct Views {
    agents: Cached<(), Vec<AgentRow>>,
    agent: Cached<AgentId, Option<AgentDetail>>,
    goods: Cached<Option<u64>, GoodsCounterSummary>,
    inventory: Cached<(), InventoryOverview>,
    economy: Cached<Scope, EconomyView>,
    contracts: Cached<(), ContractsView>,
    units: Cached<(), Vec<UnitRow>>,
    unit: Cached<UnitChoice, UnitView>,
    warnings: Cached<Option<WarningKind>, Vec<(WarningRow, Option<Jump>)>>,
}

impl Views {
    pub fn agents(&mut self, run: &Run) -> Rc<Vec<AgentRow>> {
        self.agents
            .get(run, (), |()| views::agent_rows(&run.sim, &run.registry))
    }

    /// `None` für einen Weggezogenen.
    pub fn agent(&mut self, run: &Run, id: AgentId) -> Rc<Option<AgentDetail>> {
        self.agent.get(run, id, |&id| {
            views::agent_detail(&run.sim, &run.registry, id)
        })
    }

    /// Warenzähler eines Tages oder, ohne `day`, des ganzen Laufs.
    pub fn goods(&mut self, run: &Run, day: Option<u64>) -> Rc<GoodsCounterSummary> {
        self.goods.get(run, day, |day| match *day {
            Some(day) => views::goods_counters_for_day(&run.history, &run.sim, &run.registry, day),
            None => views::goods_counters_total(&run.sim, &run.registry),
        })
    }

    pub fn inventory(&mut self, run: &Run) -> Rc<InventoryOverview> {
        self.inventory.get(run, (), |()| {
            views::inventory_overview(&run.sim, &run.registry)
        })
    }

    pub fn economy(&mut self, run: &Run, scope: Scope) -> Rc<EconomyView> {
        self.economy.get(run, scope, |&scope| {
            economy_view(&run.sim, &run.registry, &run.history, scope)
        })
    }

    pub fn contracts(&mut self, run: &Run) -> Rc<ContractsView> {
        self.contracts.get(run, (), |()| {
            contracts_view(&run.sim, &run.registry, &run.history)
        })
    }

    pub fn units(&mut self, run: &Run) -> Rc<Vec<UnitRow>> {
        self.units
            .get(run, (), |()| buildings::unit_rows(&run.sim, &run.registry))
    }

    pub fn unit(&mut self, run: &Run, choice: UnitChoice) -> Rc<UnitView> {
        self.unit.get(run, choice, |choice| {
            let (sim, registry, history) = (&run.sim, &run.registry, &run.history);
            let name = |id| views::known_name(sim, history, id);
            let mut defects = buildings::defect_rows_named(sim, registry, &name);
            defects.retain(|defect| defect.unit == choice.unit);
            UnitView {
                tenancy: tenancy(sim, registry, history, &choice.unit),
                chart: choice.room.map(|room| {
                    buildings::temp_chart(sim, history, room, choice.heated, choice.day)
                }),
                defects,
                chain: buildings::chain_rows(
                    sim,
                    registry,
                    history,
                    Some(&choice.unit),
                    choice.chain.clone(),
                ),
            }
        })
    }

    /// Warnungen einer Art oder alle, jede mit ihrem Sprungziel.
    pub fn warnings(
        &mut self,
        run: &Run,
        kind: Option<WarningKind>,
    ) -> Rc<Vec<(WarningRow, Option<Jump>)>> {
        self.warnings.get(run, kind, |&kind| {
            let (sim, history) = (&run.sim, &run.history);
            let name = |id| views::known_name(sim, history, id);
            warning_rows_named(sim, &run.registry, &history.warnings, kind, &name)
                .into_iter()
                .map(|row| {
                    let target = jump_target(sim, history, &row);
                    (row, target)
                })
                .collect()
        })
    }
}
