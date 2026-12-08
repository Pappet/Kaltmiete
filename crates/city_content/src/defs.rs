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
}

fn default_start() -> f32 {
    80.0
}

/// Inhalt von `content/needs.ron`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeedsFile {
    pub needs: Vec<NeedDef>,
}
