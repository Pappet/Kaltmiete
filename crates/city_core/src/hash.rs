//! Zustandslose Hash-Funktion für Seeds, Streuung und Prüfsummen.

/// SplitMix64 – verteilt benachbarte Werte auf unkorrelierte Ergebnisse.
///
/// Kein Zufallsstrom: Die Funktion hat keinen Zustand und verbraucht nichts
/// aus einem Agenten-RNG.
pub const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_reference_vector() {
        // Referenzfolge von SplitMix64 ab Zustand 0 (Vigna).
        assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
        assert_eq!(splitmix64(0x9E37_79B9_7F4A_7C15), 0x6E78_9E6A_A1B9_65F4);
    }
}
