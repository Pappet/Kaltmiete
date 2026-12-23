//! Texte des Debug-Overlays als reine Funktionen (Issue #124).

use crate::SceneCounters;

/// Was das Overlay zeigt. Uhr, Zeitfaktor und Schnitt sind Texte der Ansicht.
#[derive(Clone, Copy, Debug)]
pub struct OverlayData<'a> {
    pub clock: &'a str,
    pub speed: &'a str,
    pub cut: &'a str,
    pub counters: SceneCounters,
    pub tick: u64,
    /// Mittel und 1-%-Tief der letzten zehn Sekunden.
    pub fps: Option<(f32, f32)>,
    /// Fertiger Text zu Festhängern.
    pub stuck: Option<&'a str>,
}

/// Beide Zeilen des Overlays. Die zweite ist leer, wenn Bildrate und Festhänger
/// fehlen.
pub fn overlay_lines(d: &OverlayData) -> [String; 2] {
    let c = d.counters;
    let mut first = format!(
        "{} · {} · {} · sichtbar {} · unterwegs {} · Außenwelt {} · Tick {}",
        d.clock,
        d.speed,
        d.cut,
        c.visible,
        c.travelling,
        c.outside,
        group_thousands(d.tick)
    );
    if c.full > 0 {
        first.push_str(&format!(" · LOD 0: {}", c.full));
    }
    let fps = (d.fps).map(|(mean, low)| format!("FPS {mean:.0}, 1-%-Tief {low:.0} (10 s)"));
    let second: Vec<_> = fps.into_iter().chain(d.stuck.map(str::to_owned)).collect();
    [first, second.join(" · ")]
}

/// Tick mit Leerzeichen als Tausendertrenner („432 610“).
pub fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_are_grouped() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000), "1 000");
        assert_eq!(group_thousands(432_610), "432 610");
        assert_eq!(group_thousands(1_234_567), "1 234 567");
    }

    #[test]
    fn overlay_lines_wording() {
        let mut d = OverlayData {
            clock: "Di 04:52",
            speed: "5×",
            cut: "bis 2. OG",
            counters: SceneCounters {
                visible: 23,
                travelling: 3,
                outside: 7,
                full: 0,
            },
            tick: 432_610,
            fps: None,
            stuck: None,
        };
        let first = "Di 04:52 · 5× · bis 2. OG · sichtbar 23 · unterwegs 3 · Außenwelt 7 · \
                     Tick 432 610";
        assert_eq!(overlay_lines(&d), [first, ""]);
        d.counters.full = 5;
        d.fps = Some((143.4, 96.7));
        let fps = "FPS 143, 1-%-Tief 97 (10 s)";
        let first = format!("{first} · LOD 0: 5");
        assert_eq!(overlay_lines(&d), [first.as_str(), fps]);
        d.stuck = Some("Festhänger 2");
        assert_eq!(overlay_lines(&d)[1], format!("{fps} · Festhänger 2"));
        d.fps = None;
        assert_eq!(overlay_lines(&d)[1], "Festhänger 2");
    }
}
