use serde::{Deserialize, Serialize};

/// Definition eines Bedürfnisses (z. B. Hunger, Energie, Hygiene).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeedDef {
    /// Stabile String-ID; wird in Speicherständen referenziert.
    pub id: String,
    /// Anzeigename.
    pub name: String,
    /// Abbau in Punkten pro Spielstunde (Wertebereich 0–100).
    pub decay_per_hour: f32,
    /// Startwert für neu generierte Bewohner.
    #[serde(default = "default_start")]
    pub start: f32,
    /// Dringlichkeitskurve als Stützpunkte `(wert, dringlichkeit)`, aufsteigend
    /// nach Wert; Dringlichkeit 0 bis 1. Dazwischen wird linear interpoliert,
    /// außerhalb gilt der nächste Stützpunkt.
    pub urgency: Vec<(f32, f32)>,
}

impl NeedDef {
    /// Dringlichkeit (0 bis 1) beim Bedürfniswert `value` (0 bis 100).
    pub fn urgency_at(&self, value: f32) -> f32 {
        let points = &self.urgency;
        let Some(&(first_v, first_u)) = points.first() else {
            return 0.0;
        };
        if value <= first_v {
            return first_u;
        }
        for pair in points.windows(2) {
            let ((v0, u0), (v1, u1)) = (pair[0], pair[1]);
            // Echt kleiner: Stützpunkte selbst liefern exakt ihren Wert.
            if value < v1 {
                let t = (value - v0) / (v1 - v0);
                return u0 + t * (u1 - u0);
            }
        }
        points.last().map_or(0.0, |&(_, u)| u)
    }
}

fn default_start() -> f32 {
    80.0
}

/// Inhalt von `content/needs.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeedsFile {
    pub needs: Vec<NeedDef>,
}
