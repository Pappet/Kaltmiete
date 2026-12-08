use city_core::PlaceId;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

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

    /// Kürzester Weg (Dijkstra; A* mit Heuristik folgt, sobald Orte Koordinaten haben).
    ///
    /// Zugangsregeln (Öffnungszeiten, Schlüssel, Hausverbot) werden über
    /// `allowed` ausgewertet: Kanten, für die `allowed` `false` liefert, werden ignoriert.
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
                if !allowed(place, edge) {
                    continue;
                }
                let next = cost + edge.cost_ticks;
                let better = dist.get(&edge.to).is_none_or(|&d| next < d);
                if better {
                    dist.insert(edge.to, next);
                    prev.insert(edge.to, place);
                    heap.push(Reverse((next, edge.to)));
                }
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
    fn unreachable_returns_none() {
        let mut g = PlaceGraph::new();
        g.add_edge(p(1), p(2), EdgeKind::Door, 1);
        assert!(g.find_route(p(2), p(1), |_, _| true).is_none());
    }
}
