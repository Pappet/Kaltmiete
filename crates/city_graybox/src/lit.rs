//! Seiten der Boxen je Raum, für das Licht der Ansicht (Issue #126).
//!
//! Eine Wand steht zwischen Räumen und ist oft so lang wie mehrere. Damit jedes
//! Stück das Licht seines Raums bekommt, teilt [`lit_faces`] die Seiten einer
//! Box an den Raumgrenzen. Es zählt der Raum **1 mm vor der Fläche**. Laibungen
//! von Türen und Fenstern teilen sich so auf der Wandlinie.
//!
//! - Seiten und Oberseiten gehören zum Stockwerk der Box, Unterseiten von
//!   Bodenplatten zum Raum darunter. Die Seiten des Dachs liegen ein Stockwerk
//!   höher: Es ragt 10 cm über, bei einem angebauten höheren Haus bis in dessen
//!   Wand.
//! - Oberseiten von Wand, Treppenwand, Decke, Füller und Dach gelten als
//!   draußen. So bleibt der Grundriss im Stockwerk-Schnitt auch nachts lesbar.
//!   Eine Brüstung liegt tiefer und gehört zum Raum.
//! - Außenzonen sind draußen.
//!
//! Auch Flächen, die in einer Nachbarbox stecken, kommen zurück. [`drawn_faces`]
//! spart einen Teil davon ein. Gedacht ist das für [`crate::windows::view_boxes`] und
//! [`crate::windows::panes`], einmal beim Aufbau der Ansicht.

use crate::boxes::{BoxKind, GrayBox, PlanRect};
use crate::coords::floor_elevation_mm;
use crate::{CLEAR_HEIGHT_MM, SLAB_MM, Space};
use city_core::PlaceId;

/// Wohin eine Fläche blickt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Facing {
    /// +X.
    East,
    /// −X.
    West,
    /// +Y.
    Up,
    /// −Y.
    Down,
    /// +Z.
    South,
    /// −Z.
    North,
}

impl Facing {
    pub const ALL: [Self; 6] = [
        Self::East,
        Self::West,
        Self::Up,
        Self::Down,
        Self::South,
        Self::North,
    ];

    /// Normale in Weltkoordinaten.
    pub const fn normal(self) -> [i32; 3] {
        match self {
            Self::East => [1, 0, 0],
            Self::West => [-1, 0, 0],
            Self::Up => [0, 1, 0],
            Self::Down => [0, -1, 0],
            Self::South => [0, 0, 1],
            Self::North => [0, 0, -1],
        }
    }
}

/// Stück einer Box-Seite vor genau einem Raum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LitFace {
    pub facing: Facing,
    /// Ecken in mm, von außen gesehen gegen den Uhrzeigersinn.
    pub quad: [[i32; 3]; 4],
    /// Raum, dessen Licht die Fläche bekommt; `None` heißt draußen.
    pub place: Option<PlaceId>,
}

/// Alle sechs Seiten von `b`, an den Raumgrenzen geteilt: je Seite in der
/// Reihenfolge von [`Facing::ALL`] die Räume nach `PlaceId`, dann der Rest
/// draußen. Zusammen decken die Stücke jede Seite genau einmal.
pub fn lit_faces(b: &GrayBox, spaces: &[Space]) -> Vec<LitFace> {
    let mut rooms: Vec<&Space> = spaces.iter().filter(|s| !s.is_outdoor()).collect();
    rooms.sort_unstable_by_key(|s| s.place);
    let mut out = Vec::with_capacity(8);
    for facing in Facing::ALL {
        let mut rest = vec![front(b, facing)];
        if let Some(floor) = lit_storey(b, facing) {
            for s in rooms.iter().filter(|s| i32::from(s.floor) == floor) {
                let hits = rest.iter().filter_map(|r| r.intersect(&s.rect));
                let hits: Vec<PlanRect> = hits.collect();
                if hits.is_empty() {
                    continue;
                }
                rest = rest.iter().flat_map(|r| r.subtract(&hits)).collect();
                out.extend(hits.iter().map(|r| face(b, facing, r, Some(s.place))));
            }
        }
        out.extend(rest.iter().map(|r| face(b, facing, r, None)));
    }
    out
}

/// Wie [`lit_faces`], aber sparsamer, wo andere Boxen aus `boxes` eine Seite verdecken.
/// Ein verdecktes Stück, etwa wo eine Wand anstößt, geht im Nachbarstück auf. Steckt die
/// ganze Seite in Nachbarn, bleibt höchstens eine Fläche. Was man sieht, bleibt gleich.
///
/// Seiten, auf die die Sonne scheinen kann, bleiben auch verdeckt ganz geschlossen. Für
/// die Schatten zählen nur sie, und wo zwei Boxen bündig aneinanderstoßen, bliebe sonst
/// eine Fuge, durch die Licht in den Raum fällt. Ganz weg fallen deshalb nur Seiten
/// nach unten und nach Norden: Von dort kommt die Sonne nie.
///
/// Als Nachbar zählt nur, was die Ansicht immer mit `b` zusammen zeigt: Außenzonen und
/// Boxen desselben Hauses bis zu diesem Stockwerk, Decken und Dächer nur für
/// ihresgleichen.
pub fn drawn_faces(b: &GrayBox, spaces: &[Space], boxes: &[GrayBox]) -> Vec<LitFace> {
    let mut faces = lit_faces(b, spaces);
    // Die Ansicht streckt verborgene Dächer nach oben, über ihre Nachbarn hinaus.
    if b.kind == BoxKind::Roof {
        return faces;
    }
    let cover = |b: &GrayBox| matches!(b.kind, BoxKind::Ceiling | BoxKind::Roof);
    let touches =
        |o: &GrayBox| (0..3).all(|k| o.min_mm[k] <= b.max_mm[k] && b.min_mm[k] <= o.max_mm[k]);
    let near: Vec<&GrayBox> = boxes
        .iter()
        .filter(|o| o.building.is_none() || o.building == b.building && o.floor <= b.floor)
        .filter(|o| *o != b && touches(o) && (cover(b) || !cover(o)))
        .collect();
    let mut out = Vec::with_capacity(faces.len());
    for facing in Facing::ALL {
        let side = faces.extract_if(.., |f| f.facing == facing);
        let (mut hidden, mut seen): (Vec<_>, Vec<_>) = side.partition(|f| is_hidden(f, &near));
        if seen.is_empty() {
            if matches!(facing, Facing::Down | Facing::North) {
                continue;
            }
            // Ohne freies Stück zählt der Raum davor nicht, eine Fläche genügt.
            while let Some((i, j, quad)) = first_join(&hidden, &hidden, |_, _| true) {
                hidden[j].quad = quad;
                hidden.remove(i);
            }
        }
        while let Some((i, j, quad)) = first_join(&hidden, &seen, |_, _| true) {
            hidden.remove(i);
            seen[j].quad = quad;
        }
        while let Some((i, j, quad)) = first_join(&seen, &seen, |f, g| f.place == g.place) {
            seen[j].quad = quad;
            seen.remove(i);
        }
        out.extend(seen);
        out.extend(hidden);
    }
    out
}

/// Achse der Normalen und die beiden quer dazu.
fn axes(facing: Facing) -> [usize; 3] {
    match facing {
        Facing::East | Facing::West => [0, 1, 2],
        Facing::Up | Facing::Down => [1, 0, 2],
        Facing::South | Facing::North => [2, 0, 1],
    }
}

/// Ausdehnung eines Stücks quer zu seiner Normalen.
fn across(f: &LitFace) -> PlanRect {
    let [_, u, v] = axes(f.facing);
    let [a, _, c, _] = f.quad;
    PlanRect::new(
        a[u].min(c[u]),
        a[v].min(c[v]),
        a[u].max(c[u]),
        a[v].max(c[v]),
    )
}

/// Liegt der Streifen 1 mm vor dem Stück ganz in den Boxen `near`?
fn is_hidden(f: &LitFace, near: &[&GrayBox]) -> bool {
    let [n, u, v] = axes(f.facing);
    let at = f.quad[0][n];
    let (from, to) = (
        at.min(at + f.facing.normal()[n]),
        at.max(at + f.facing.normal()[n]),
    );
    let cuts: Vec<PlanRect> = near
        .iter()
        .filter(|o| o.min_mm[n] <= from && to <= o.max_mm[n])
        .map(|o| PlanRect::new(o.min_mm[u], o.min_mm[v], o.max_mm[u], o.max_mm[v]))
        .collect();
    across(f).subtract(&cuts).is_empty()
}

/// Das erste Paar aus `a` und `b`, das zusammen ein Rechteck ergibt, mit dessen Ecken.
fn first_join(
    a: &[LitFace],
    b: &[LitFace],
    fits: impl Fn(&LitFace, &LitFace) -> bool,
) -> Option<(usize, usize, [[i32; 3]; 4])> {
    a.iter().enumerate().find_map(|(i, f)| {
        let mut others = b.iter().enumerate();
        others.find_map(|(j, g)| {
            let ([r, q], [_, u, v]) = ([across(f), across(g)], axes(f.facing));
            let all = r.union_bounds(&q);
            let joins = !std::ptr::eq(f, g) && all.area() == r.area() + q.area() && fits(f, g);
            joins.then(|| {
                // Jede Ecke bleibt an ihrer Seite, so bleibt auch der Umlaufsinn.
                let quad = f.quad.map(|mut c| {
                    c[u] = if c[u] == r.x0 { all.x0 } else { all.x1 };
                    c[v] = if c[v] == r.y0 { all.y0 } else { all.y1 };
                    c
                });
                (i, j, quad)
            })
        })
    })
}

/// Grundriss des Streifens vor einer Seite: 1 mm tief, bei Ober- und Unterseite
/// die ganze Grundfläche.
fn front(b: &GrayBox, facing: Facing) -> PlanRect {
    let p = b.plan();
    match facing {
        Facing::East => PlanRect::new(p.x1, p.y0, p.x1 + 1, p.y1),
        Facing::West => PlanRect::new(p.x0 - 1, p.y0, p.x0, p.y1),
        Facing::South => PlanRect::new(p.x0, p.y1, p.x1, p.y1 + 1),
        Facing::North => PlanRect::new(p.x0, p.y0 - 1, p.x1, p.y0),
        Facing::Up | Facing::Down => p,
    }
}

/// Stockwerk, dessen Räume vor der Seite liegen; `None` für Oberseiten, die als
/// draußen gelten.
fn lit_storey(b: &GrayBox, facing: Facing) -> Option<i32> {
    let floor = i32::from(b.floor);
    let base = floor_elevation_mm(b.floor);
    let walked_on = matches!(b.kind, BoxKind::Floor | BoxKind::Stairs | BoxKind::Landing);
    match facing {
        Facing::Up if !walked_on && b.max_mm[1] >= base + CLEAR_HEIGHT_MM => None,
        Facing::Down if b.min_mm[1] <= base - SLAB_MM => Some(floor - 1),
        Facing::Down => Some(floor),
        _ if b.kind == BoxKind::Roof => Some(floor + 1),
        _ => Some(floor),
    }
}

/// Fläche auf der Seite `facing` über dem Stück `part` des Streifens davor.
fn face(b: &GrayBox, facing: Facing, part: &PlanRect, place: Option<PlaceId>) -> LitFace {
    let ([bx0, y0, bz0], [bx1, y1, bz1]) = (b.min_mm, b.max_mm);
    let (x0, x1) = (part.x0.max(bx0), part.x1.min(bx1));
    let (z0, z1) = (part.y0.max(bz0), part.y1.min(bz1));
    let quad = match facing {
        Facing::East => [[bx1, y0, z1], [bx1, y0, z0], [bx1, y1, z0], [bx1, y1, z1]],
        Facing::West => [[bx0, y0, z0], [bx0, y0, z1], [bx0, y1, z1], [bx0, y1, z0]],
        Facing::Up => [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        Facing::Down => [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        Facing::South => [[x0, y0, bz1], [x1, y0, bz1], [x1, y1, bz1], [x0, y1, bz1]],
        Facing::North => [[x1, y0, bz0], [x0, y0, bz0], [x0, y1, bz0], [x1, y1, bz0]],
    };
    LitFace {
        facing,
        quad,
        place,
    }
}
