//! Platz neben Möbeln und Kulisse für Kapseln ohne Körper (Notiz 0090).

use city_graybox::PlanRect;

/// Rechtecke weiter weg spielen für den Ausweichplatz keine Rolle (mm).
const NEAR_MM: i32 = 3_000;

/// Der nächste Punkt zu `p` in `room`, der in keinem Rechteck aus `solid` und `stairs` liegt.
/// `None`, wenn `p` schon frei ist oder es keinen gibt. Ganze mm, Gleichstand nach z, dann x.
///
/// Er liegt entweder auf einer Kante, gerade gegenüber von `p`, oder in einer Ecke, wo sich
/// zwei Kanten treffen. Mehr Punkte kommen nicht in Frage.
pub fn beside(
    p: [i32; 2],
    room: &PlanRect,
    solid: &[PlanRect],
    stairs: &[PlanRect],
) -> Option<[i32; 2]> {
    let inside = |r: &PlanRect, [x, z]: [i32; 2]| x > r.x0 && x < r.x1 && z > r.y0 && z < r.y1;
    if !solid.iter().any(|r| inside(r, p)) {
        return None;
    }
    let around = PlanRect::new(p[0], p[1], p[0], p[1]).grow(NEAR_MM);
    let near: Vec<&PlanRect> = (solid.iter().chain(stairs))
        .filter(|r| r.overlaps(&around))
        .collect();
    let lines = |own: i32, edges: fn(&PlanRect) -> [i32; 2], [low, high]: [i32; 2]| {
        let mut all: Vec<i32> = near.iter().flat_map(|r| edges(r)).collect();
        all.extend([own, low, high]);
        all.retain(|v| (low..=high).contains(v));
        all.sort_unstable();
        all.dedup();
        all
    };
    let xs = lines(p[0], |r| [r.x0, r.x1], [room.x0, room.x1]);
    let zs = lines(p[1], |r| [r.y0, r.y1], [room.y0, room.y1]);
    let points = zs.iter().flat_map(|&z| xs.iter().map(move |&x| [x, z]));
    let way = |q: [i32; 2]| i64::from(q[0] - p[0]).pow(2) + i64::from(q[1] - p[1]).pow(2);
    points
        .filter(|&q| !near.iter().any(|r| inside(r, q)))
        .min_by_key(|&q| way(q))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: PlanRect = PlanRect::new(0, 0, 4_000, 4_000);

    #[test]
    fn zur_naechsten_kante() {
        let table = PlanRect::new(1_000, 1_000, 2_000, 3_000);
        let at = |p, more: &[PlanRect]| {
            let solid: Vec<_> = [table].iter().chain(more).copied().collect();
            beside(p, &ROOM, &solid, &[])
        };
        assert_eq!(at([500, 500], &[]), None, "frei");
        assert_eq!(at([1_000, 2_000], &[]), None, "auf der Kante");
        assert_eq!(at([1_900, 2_000], &[]), Some([2_000, 2_000]));
        // Rechts daneben steht gleich das Nächste: in die Ecke zwischen beiden.
        let shelf = PlanRect::new(1_800, 500, 4_000, 2_100);
        assert_eq!(at([1_900, 2_000], &[shelf]), Some([2_000, 2_100]));
    }

    #[test]
    fn nicht_auf_die_treppe_und_nicht_hinaus() {
        let bed = PlanRect::new(-100, 1_000, 1_000, 3_000);
        let stairs = PlanRect::new(900, 1_500, 3_000, 2_500);
        let found = beside([900, 2_000], &ROOM, &[bed], &[stairs]);
        assert_eq!(found, Some([1_000, 1_500]));
        let full = PlanRect::new(-10, -10, 4_010, 4_010);
        assert_eq!(beside([900, 2_000], &ROOM, &[full], &[]), None);
    }
}
