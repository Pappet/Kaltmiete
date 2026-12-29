//! Abschnitt „Gelegenheitsjobs“ des Balancing-Profils (Issue #170, Notiz 0064).

use super::check_range;
use crate::registry::ContentError;
use city_core::Money;
use serde::{Deserialize, Serialize};

/// Lohn, Umfang und Frist der Aushänge am Schwarzen Brett. Der Standard im Code ist der
/// ausgelieferte Wert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GigBalance {
    /// Lohn je Job in Cent.
    pub wage: Money,
    /// Kisten je Kistenjob.
    pub crates: u32,
    /// Volle Stunde des Tages, zu der die Aushänge abgehängt werden.
    pub until_hour: u32,
}

impl Default for GigBalance {
    fn default() -> Self {
        Self {
            wage: Money::from_euros(20),
            crates: 6,
            until_hour: 20,
        }
    }
}

impl GigBalance {
    /// Alle Befunde der Wertebereiche. Die Stunde liegt nach dem Aushängen um 04:00.
    pub fn findings(&self) -> Vec<ContentError> {
        let mut out = Vec::new();
        let most = Money::from_euros(1_000);
        check_range(&mut out, "gigs.wage", self.wage, Money(1), most);
        check_range(&mut out, "gigs.crates", self.crates, 1, 20);
        check_range(&mut out, "gigs.until_hour", self.until_hour, 5, 23);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BalanceDef;

    /// Der Standard im Code ist der ausgelieferte Abschnitt; unmögliche Werte lehnt das
    /// Laden mit dem Namen des Felds ab.
    #[test]
    fn standard_und_bereiche() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/balance.ron");
        let shipped: BalanceDef = crate::registry::read_ron(path.as_ref()).unwrap();
        assert_eq!(shipped.gigs, GigBalance::default());
        for (part, field) in [
            ("wage: 0", "gigs.wage"),
            ("crates: 0", "gigs.crates"),
            ("crates: 21", "gigs.crates"),
            ("until_hour: 4", "gigs.until_hour"),
            ("until_hour: 24", "gigs.until_hour"),
        ] {
            let def: BalanceDef = ron::from_str(&format!("Balance(gigs: ({part}))")).unwrap();
            let error = def.validate().unwrap_err().to_string();
            assert!(error.contains(field), "{part}: {error}");
        }
    }
}
