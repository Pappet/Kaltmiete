use city_core::{PlaceId, SimTime};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

/// Gehgeschwindigkeit in Spielzeit: 0,125 m/s bei 2 Ticks/s = 16 Ticks pro Meter
/// (Projektplan, „Raum-Zeit-Skala“).
pub const WALK_TICKS_PER_METER: f64 = 16.0;

/// Treppen werden mit 60 % der normalen Gehgeschwindigkeit begangen.
pub const STAIRS_SPEED_FACTOR: f64 = 0.6;

/// Stockwerkshöhe in Metern: Graubox, Darstellung und Treppenhöhe (Notiz 0033).
/// Die Wegkosten der Treppen rechnen mit [`STAIR_PATH_METERS_PER_FLOOR`].
pub const FLOOR_HEIGHT_METERS: f64 = 3.0;

/// Lauflänge der zweiläufigen Podesttreppe je Stockwerk in Metern (Issue #115,
/// Notiz 0039): zwei Läufe zu je 8 Auftritten à 0,275 m (2,2 m) und 1,5 m Höhe,
/// je √(2,2² + 1,5²) ≈ 2,66 m, dazu die Querung des Podests von Laufmitte zu
/// Laufmitte (1,2 m). Zusammen 6,53 m, abgerundet. `city_graybox` prüft den
/// Wert gegen die Maße der Treppe.
pub const STAIR_PATH_METERS_PER_FLOOR: f64 = 6.5;

/// Weglänge einer Treppenkante in Metern: waagerechte Strecke Mittelpunkt →
/// Portal → Mittelpunkt plus die Lauflänge je überwundenes Stockwerk.
/// Gemeinsame Rechnung für `compute_portal_cost` (`city_content`) und
/// [`crate::motion::portal_cost_ticks`].
pub fn stairs_path_meters(horizontal_m: f64, floor_diff: u8) -> f64 {
    horizontal_m + f64::from(floor_diff) * STAIR_PATH_METERS_PER_FLOOR
}

/// Kantenkosten in Ticks für ebenerdiges Gehen über `distance_meters`.
pub fn walk_cost_ticks(distance_meters: f64) -> u64 {
    (distance_meters.max(0.0) * WALK_TICKS_PER_METER)
        .round()
        .max(1.0) as u64
}

/// Kantenkosten in Ticks für Treppen (60 % Gehgeschwindigkeit).
pub fn stairs_cost_ticks(distance_meters: f64) -> u64 {
    (distance_meters.max(0.0) * (WALK_TICKS_PER_METER / STAIRS_SPEED_FACTOR))
        .round()
        .max(1.0) as u64
}

/// Kantenkosten in Ticks für eine Tram-Verbindung mit fester Fahrzeit in Spielminuten.
pub const fn tram_cost_ticks(minutes: u32) -> u64 {
    let ticks = (minutes as u64) * SimTime::TICKS_PER_MINUTE;
    if ticks == 0 { 1 } else { ticks }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeKind {
    Door,
    Stairs,
    Passage,
    Sidewalk,
    Tram,
}

/// Gerichtete Kante im Ortsgraph. Kosten in Ticks (Spielzeit).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaceEdge {
    pub to: PlaceId,
    pub kind: EdgeKind,
    pub cost_ticks: u64,
}

/// Ergebnis einer Suche: Folge von Orten inklusive Start und Ziel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub places: Vec<PlaceId>,
    pub cost_ticks: u64,
}

/// Ortsgraph. Deterministisch: `BTreeMap` und Tie-Break über `PlaceId`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlaceGraph {
    edges: BTreeMap<PlaceId, Vec<PlaceEdge>>,
}

impl PlaceGraph {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stellt sicher, dass `place` als Knoten existiert, auch ohne ausgehende Kanten.
    pub fn add_node(&mut self, place: PlaceId) {
        self.edges.entry(place).or_default();
    }

    pub fn add_edge(&mut self, from: PlaceId, to: PlaceId, kind: EdgeKind, cost_ticks: u64) {
        self.edges.entry(from).or_default().push(PlaceEdge {
            to,
            kind,
            cost_ticks,
        });
        self.edges.entry(to).or_default();
    }

    /// Fügt eine Kante in beide Richtungen ein.
    pub fn connect(&mut self, a: PlaceId, b: PlaceId, kind: EdgeKind, cost_ticks: u64) {
        self.add_edge(a, b, kind, cost_ticks);
        self.add_edge(b, a, kind, cost_ticks);
    }

    pub fn neighbors(&self, place: PlaceId) -> &[PlaceEdge] {
        self.edges.get(&place).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Alle bekannten Knoten des Graphen, sortiert nach `PlaceId`.
    pub fn nodes(&self) -> impl Iterator<Item = PlaceId> + '_ {
        self.edges.keys().copied()
    }

    pub fn node_count(&self) -> usize {
        self.edges.len()
    }

    /// Kürzester Weg (Dijkstra; A* mit Heuristik folgt, sobald Orte Koordinaten haben).
    ///
    /// Zugangsregeln (Öffnungszeiten, Schlüssel, Hausverbot) werden über
    /// `allowed` ausgewertet: Kanten, für die `allowed` `false` liefert, werden ignoriert.
    /// `allowed` muss rein sein: Gefragt wird nur nach Kanten, die einen Weg verkürzen.
    pub fn find_route(
        &self,
        from: PlaceId,
        to: PlaceId,
        mut allowed: impl FnMut(PlaceId, &PlaceEdge) -> bool,
    ) -> Option<Route> {
        let mut dist: BTreeMap<PlaceId, u64> = BTreeMap::new();
        let mut prev: BTreeMap<PlaceId, PlaceId> = BTreeMap::new();
        let mut heap = BinaryHeap::new();
        dist.insert(from, 0);
        heap.push(Reverse((0u64, from)));

        while let Some(Reverse((cost, place))) = heap.pop() {
            if place == to {
                let mut places = vec![to];
                let mut cur = to;
                while let Some(&p) = prev.get(&cur) {
                    places.push(p);
                    cur = p;
                }
                places.reverse();
                return Some(Route {
                    places,
                    cost_ticks: cost,
                });
            }
            if dist.get(&place).is_some_and(|&d| cost > d) {
                continue;
            }
            for edge in self.neighbors(place) {
                // Sättigend: extreme Kantenkosten dürfen weder überlaufen noch
                // (im Release-Build) zu einem billigen Weg umschlagen.
                let next = cost.saturating_add(edge.cost_ticks);
                let better = dist.get(&edge.to).is_none_or(|&d| next < d);
                // Die Zugangsregel zuletzt: Sie ist teurer als der Vergleich.
                if better && allowed(place, edge) {
                    dist.insert(edge.to, next);
                    prev.insert(edge.to, place);
                    heap.push(Reverse((next, edge.to)));
                }
            }
        }
        None
    }
}

/// Schrittweise Dijkstra-Suche ab einem festen Start, nur Kosten (Issue #88).
///
/// [`Self::cost_to`] setzt die Suche fort, bis das Ziel abgeschlossen ist, und
/// merkt sich alles bisher Abgeschlossene: Mehrere Ziele vom selben Start
/// kosten zusammen höchstens eine vollständige Suche. Die Kosten sind
/// dieselben wie bei [`PlaceGraph::find_route`] (kürzeste Wege bei
/// nichtnegativen, sättigend addierten Kanten sind eindeutig), sofern jeder
/// Aufruf denselben Graphen und dasselbe reine `allowed` übergibt.
#[derive(Clone, Debug)]
pub struct CostSearch {
    /// Vorläufige Kosten; abgeschlossen, wenn das Flag gesetzt ist.
    dist: BTreeMap<PlaceId, (u64, bool)>,
    heap: BinaryHeap<Reverse<(u64, PlaceId)>>,
}

impl CostSearch {
    pub fn new(from: PlaceId) -> Self {
        let mut heap = BinaryHeap::new();
        heap.push(Reverse((0u64, from)));
        Self {
            dist: BTreeMap::from([(from, (0, false))]),
            heap,
        }
    }

    /// Kosten des günstigsten erlaubten Wegs zum Ziel `to` oder `None`, wenn
    /// es nicht erreichbar ist.
    pub fn cost_to(
        &mut self,
        graph: &PlaceGraph,
        to: PlaceId,
        mut allowed: impl FnMut(PlaceId, &PlaceEdge) -> bool,
    ) -> Option<u64> {
        if let Some(&(cost, true)) = self.dist.get(&to) {
            return Some(cost);
        }
        while let Some(Reverse((cost, place))) = self.heap.pop() {
            match self.dist.get_mut(&place) {
                Some((d, done)) if !*done && *d == cost => *done = true,
                _ => continue,
            }
            for edge in graph.neighbors(place) {
                let next = cost.saturating_add(edge.cost_ticks);
                let better = self.dist.get(&edge.to).is_none_or(|&(d, _)| next < d);
                // Wie in `find_route` die Zugangsregel zuletzt.
                if better && allowed(place, edge) {
                    self.dist.insert(edge.to, (next, false));
                    self.heap.push(Reverse((next, edge.to)));
                }
            }
            if place == to {
                return Some(cost);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: u32) -> PlaceId {
        PlaceId(n)
    }

    /// Eine Treppenkante ohne waagerechte Strecke: 6,5 m bei 60 % Tempo,
    /// 6,5 × 16 / 0,6 = 173,3 → 173 Ticks (Issue #115).
    #[test]
    fn stair_edge_pays_the_flight_length() {
        assert_eq!(stairs_path_meters(0.0, 1), STAIR_PATH_METERS_PER_FLOOR);
        assert_eq!(stairs_cost_ticks(stairs_path_meters(0.0, 1)), 173);
        assert_eq!(stairs_cost_ticks(stairs_path_meters(0.0, 2)), 347);
        assert_eq!(stairs_path_meters(1.5, 1), 8.0);
    }

    #[test]
    fn finds_cheapest_route_and_respects_access() {
        let mut g = PlaceGraph::new();
        g.connect(p(1), p(2), EdgeKind::Door, 10);
        g.connect(p(2), p(3), EdgeKind::Door, 10);
        g.connect(p(1), p(3), EdgeKind::Passage, 50);

        let r = g.find_route(p(1), p(3), |_, _| true).unwrap();
        assert_eq!(r.places, vec![p(1), p(2), p(3)]);
        assert_eq!(r.cost_ticks, 20);

        // Raum 2 ist abgeschlossen.
        let r = g.find_route(p(1), p(3), |_, e| e.to != p(2)).unwrap();
        assert_eq!(r.places, vec![p(1), p(3)]);
        assert_eq!(r.cost_ticks, 50);
    }

    #[test]
    fn huge_edge_costs_saturate_instead_of_overflowing() {
        let mut g = PlaceGraph::new();
        g.add_edge(p(1), p(2), EdgeKind::Door, u64::MAX);
        g.add_edge(p(2), p(3), EdgeKind::Door, 5);
        g.add_edge(p(1), p(4), EdgeKind::Door, u64::MAX - 1);
        g.add_edge(p(4), p(3), EdgeKind::Door, 0);
        let r = g.find_route(p(1), p(3), |_, _| true).unwrap();
        assert_eq!(r.places, vec![p(1), p(4), p(3)]);
        assert_eq!(r.cost_ticks, u64::MAX - 1);
        let r = g.find_route(p(1), p(2), |_, _| true).unwrap();
        assert_eq!(r.cost_ticks, u64::MAX);
    }

    #[test]
    fn cost_search_matches_find_route_for_every_pair() {
        let mut g = PlaceGraph::new();
        g.connect(p(1), p(2), EdgeKind::Door, 10);
        g.connect(p(2), p(3), EdgeKind::Door, 10);
        g.connect(p(1), p(3), EdgeKind::Passage, 50);
        g.add_edge(p(3), p(4), EdgeKind::Stairs, 0);
        g.add_edge(p(4), p(5), EdgeKind::Door, u64::MAX);
        g.add_edge(p(5), p(1), EdgeKind::Door, 7);
        g.add_node(p(6));
        let allowed = |_: PlaceId, e: &PlaceEdge| e.to != p(2) || e.kind == EdgeKind::Door;
        let nodes: Vec<PlaceId> = g.nodes().chain([p(9)]).collect();
        for &from in &nodes {
            let mut search = CostSearch::new(from);
            // Ziele absteigend: späte Ziele nutzen die schon abgeschlossenen.
            for &to in nodes.iter().rev().chain(&nodes) {
                assert_eq!(
                    search.cost_to(&g, to, allowed),
                    g.find_route(from, to, allowed).map(|r| r.cost_ticks),
                    "{from:?} -> {to:?}"
                );
            }
        }
    }

    #[test]
    fn unreachable_returns_none() {
        let mut g = PlaceGraph::new();
        g.add_edge(p(1), p(2), EdgeKind::Door, 1);
        assert!(g.find_route(p(2), p(1), |_, _| true).is_none());
    }
}
