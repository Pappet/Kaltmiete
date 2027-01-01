//! Geld als ganze Cent (Umsetzungsplan M2, Aufgabe 2.4; Entscheidungsnotiz 0019).
//!
//! Die Simulation rechnet Geld nie mit Fließkommazahlen. Ein Betrag ist eine
//! Ganzzahl in Cent ([`Money`]). Prozentbeträge (Säumnisgebühr,
//! Mietminderung) und Anteile (Lohnausfall) entstehen nur über
//! [`Money::percent`], [`Money::basis_points`] bzw. [`Money::fraction`] und
//! werden **kaufmännisch** auf den Cent gerundet: ab einem halben Cent vom
//! Nullpunkt weg (2,5 → 3, −2,5 → −3).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// Geldbetrag in ganzen Cent. Negative Beträge sind erlaubt (Kontostand eines
/// Betriebs im Minus, Differenzen in Prüfungen).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Self = Self(0);
    pub const CENTS_PER_EURO: i64 = 100;

    pub const fn from_cents(cents: i64) -> Self {
        Self(cents)
    }

    /// Ganze Euro (z. B. `RoleDef::weekly_wage`) in Cent.
    pub const fn from_euros(euros: i64) -> Self {
        Self(euros * Self::CENTS_PER_EURO)
    }

    pub const fn cents(self) -> i64 {
        self.0
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }

    /// Das `n`-Fache des Betrags, an den Grenzen von `i64` gesättigt
    /// (Schwelle je Mitglied mal Mitglieder, Issue #52).
    pub const fn times(self, n: u32) -> Self {
        Self(self.0.saturating_mul(n as i64))
    }

    /// `percent` Prozent des Betrags, kaufmännisch auf den Cent gerundet.
    pub fn percent(self, percent: i64) -> Self {
        self.basis_points(percent * 100)
    }

    /// `bp` Basispunkte (Hundertstel Prozent) des Betrags, kaufmännisch auf den
    /// Cent gerundet.
    pub fn basis_points(self, bp: i64) -> Self {
        self.fraction(bp, 10_000)
    }

    /// `numerator / denominator` des Betrags (z. B. 2 von 5 Schichten),
    /// kaufmännisch auf den Cent gerundet. Die einzige Rundungsstelle für Geld
    /// in der Simulation.
    ///
    /// # Panics
    /// Wenn `denominator` nicht positiv ist oder das Ergebnis nicht in `i64`
    /// passt.
    pub fn fraction(self, numerator: i64, denominator: i64) -> Self {
        assert!(denominator > 0, "Nenner {denominator} ist nicht positiv");
        let product = i128::from(self.0) * i128::from(numerator);
        let rounded = round_half_away_from_zero(product, i128::from(denominator));
        Self(i64::try_from(rounded).expect("Geldbetrag außerhalb von i64"))
    }
}

/// Ganzzahlige Division mit kaufmännischer Rundung (`denominator > 0`).
fn round_half_away_from_zero(numerator: i128, denominator: i128) -> i128 {
    debug_assert!(denominator > 0);
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder.abs() * 2 >= denominator {
        quotient + numerator.signum()
    } else {
        quotient
    }
}

impl Add for Money {
    type Output = Money;
    fn add(self, other: Money) -> Money {
        Money(self.0 + other.0)
    }
}

impl Sub for Money {
    type Output = Money;
    fn sub(self, other: Money) -> Money {
        Money(self.0 - other.0)
    }
}

impl Neg for Money {
    type Output = Money;
    fn neg(self) -> Money {
        Money(-self.0)
    }
}

impl AddAssign for Money {
    fn add_assign(&mut self, other: Money) {
        self.0 += other.0;
    }
}

impl SubAssign for Money {
    fn sub_assign(&mut self, other: Money) {
        self.0 -= other.0;
    }
}

impl Sum for Money {
    fn sum<I: Iterator<Item = Money>>(iter: I) -> Money {
        iter.fold(Money::ZERO, Add::add)
    }
}

impl<'a> Sum<&'a Money> for Money {
    fn sum<I: Iterator<Item = &'a Money>>(iter: I) -> Money {
        iter.copied().sum()
    }
}

/// Deutsche Schreibweise: `1234,56 €`, `-0,05 €`.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        let cents = Self::CENTS_PER_EURO.unsigned_abs();
        write!(f, "{sign}{},{:02} €", abs / cents, abs % cents)
    }
}

/// Kategorie eines protokollierten Geldstroms zwischen Viertel und Außenwelt
/// (Projektplan, „Geldflüsse“). Die Außenwelt hat kein Konto; Zu- und
/// Abflüsse werden je Kategorie summiert. Varianten nur anhängen, nie
/// umbenennen – Content und Speicherstände referenzieren sie über ihren Namen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FlowCategory {
    /// Lohn eines Pendeljobs (Arbeitgeber in der Außenwelt).
    CommuterWage,
    /// Rente (Stadt bzw. Rentenkasse).
    Pension,
    /// Sozialleistung der Stadt.
    SocialBenefit,
    /// Wareneinkauf beim Großhandel (ab 2.5).
    Wholesale,
    /// Energie und Nebenkosten an den Versorger (ab 2.9).
    Utilities,
    /// Restguthaben eines wegziehenden Haushalts.
    MovingAway,
    /// Laufkundschaft von außerhalb (ab 2.5).
    WalkInCustomers,
    /// Handwerksbetrieb in der Außenwelt: Reparaturen und Anfahrten
    /// (Issue #54).
    CraftServices,
    /// Wohnkostenanteil der Stadt an Haushalte mit Mietvertrag (Issue #55).
    HousingBenefit,
    /// Pfand: Betriebe an den Großhandel bei der Lieferung, zurück bei der
    /// Abholung von Leergut, dazu Laufkundschaft (Issue #79).
    Deposit,
    /// Lohn für Gelegenheitsjobs, die ein Auftraggeber von außerhalb zahlt (Issue #170).
    OddJobs,
    /// Lagergebühr der Stadt nach einer Räumung (Issue #171).
    StorageFee,
    /// Kaufnebenkosten eines Hauses: Notar und Stadt (Notiz 0093).
    ClosingCosts,
    /// Grundsteuer des Spielers für sein Haus, an die Stadt (Notiz 0093).
    PropertyTax,
    /// Erspartes eines Haushalts, der ins Viertel zieht (Notiz 0098).
    MovingIn,
}

impl FlowCategory {
    /// Stabiler Schlüssel für Reports (CSV, JSON).
    pub const fn as_str(self) -> &'static str {
        match self {
            FlowCategory::CommuterWage => "lohn_pendeljob",
            FlowCategory::Pension => "rente",
            FlowCategory::SocialBenefit => "sozialleistung",
            FlowCategory::Wholesale => "grosshandel",
            FlowCategory::Utilities => "versorger",
            FlowCategory::MovingAway => "wegzug",
            FlowCategory::WalkInCustomers => "laufkundschaft",
            FlowCategory::CraftServices => "handwerk",
            FlowCategory::HousingBenefit => "wohnkostenanteil",
            FlowCategory::Deposit => "pfand",
            FlowCategory::OddJobs => "gelegenheitsjobs",
            FlowCategory::StorageFee => "lagergebuehr",
            FlowCategory::ClosingCosts => "kaufnebenkosten",
            FlowCategory::PropertyTax => "grundsteuer",
            FlowCategory::MovingIn => "zuzug",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn display_keeps_the_sign_below_one_euro() {
        assert_eq!(Money(-5).to_string(), "-0,05 €");
        assert_eq!(Money(123_456).to_string(), "1234,56 €");
        assert_eq!(Money(-100).to_string(), "-1,00 €");
        assert_eq!(Money::ZERO.to_string(), "0,00 €");
        assert_eq!(Money(i64::MIN).cents(), i64::MIN);
        assert!(Money(i64::MIN).to_string().starts_with('-'));
    }

    #[test]
    fn euros_become_cents() {
        assert_eq!(Money::from_euros(560), Money(56_000));
    }

    #[test]
    fn times_multiplies_and_saturates() {
        assert_eq!(Money::from_euros(50).times(3), Money::from_euros(150));
        assert_eq!(Money(-7).times(2), Money(-14));
        assert_eq!(Money(123).times(0), Money::ZERO);
        assert_eq!(Money(i64::MAX / 2).times(3), Money(i64::MAX));
        assert_eq!(Money(i64::MIN / 2).times(3), Money(i64::MIN));
    }

    /// Kaufmännische Rundung: ab einem halben Cent vom Nullpunkt weg.
    #[test]
    fn percent_rounds_commercially() {
        // 5 % von 0,10 € = 0,5 Cent → 1 Cent.
        assert_eq!(Money(10).percent(5), Money(1));
        // 5 % von 0,09 € = 0,45 Cent → 0 Cent.
        assert_eq!(Money(9).percent(5), Money(0));
        // Negativ symmetrisch: −0,5 Cent → −1 Cent.
        assert_eq!(Money(-10).percent(5), Money(-1));
        // 20 % und 40 % Mietminderung auf 190,01 €.
        assert_eq!(Money(19_001).percent(20), Money(3_800));
        assert_eq!(Money(19_001).percent(40), Money(7_600));
        assert_eq!(Money(19_003).percent(40), Money(7_601));
        assert_eq!(Money(12_345).basis_points(250), Money(309));
    }

    #[test]
    fn fraction_rounds_commercially() {
        assert_eq!(Money(64_000).fraction(2, 5), Money(25_600));
        assert_eq!(Money(64_000).fraction(5, 5), Money(64_000));
        assert_eq!(Money(64_000).fraction(0, 5), Money::ZERO);
        // 1,00 € in Dritteln: 33,33… → 33, 66,66… → 67 Cent.
        assert_eq!(Money(100).fraction(1, 3), Money(33));
        assert_eq!(Money(100).fraction(2, 3), Money(67));
        // Genau ein halber Cent geht vom Nullpunkt weg.
        assert_eq!(Money(1).fraction(1, 2), Money(1));
        assert_eq!(Money(-1).fraction(1, 2), Money(-1));
        // Kein Überlauf im Zwischenschritt.
        assert_eq!(Money(i64::MAX).fraction(7, 7), Money(i64::MAX));
        assert_eq!(
            Money(12_345).basis_points(250),
            Money(12_345).fraction(250, 10_000)
        );
    }

    #[test]
    fn fraction_rounds_half_away() {
        assert_eq!(Money(1).fraction(1, 2), Money(1));
        assert_eq!(Money(-1).fraction(1, 2), Money(-1));
        assert_eq!(Money(1).fraction(-1, 2), Money(-1));
        assert_eq!(Money(5).fraction(1, 2), Money(3));
        assert_eq!(Money(-5).fraction(1, 2), Money(-3));
        // Ungerader Nenner: 1/3 ab, 2/3 auf.
        assert_eq!(Money(1).fraction(1, 3), Money(0));
        assert_eq!(Money(2).fraction(1, 3), Money(1));
        // Fünf von sieben Tagen zu 40 % auf 144,00 €: 41,142… €.
        assert_eq!(Money(14_400).fraction(200, 700), Money(4_114));
        assert_eq!(Money(14_400).fraction(280, 700), Money(5_760));
        assert_eq!(
            Money(i64::MAX).fraction(i64::MAX, i64::MAX),
            Money(i64::MAX)
        );
        assert_eq!(Money(i64::MIN).fraction(7, 7), Money(i64::MIN));
    }

    #[test]
    #[should_panic(expected = "ist nicht positiv")]
    fn fraction_rejects_a_denominator_of_zero() {
        let _ = Money(1).fraction(1, 0);
    }

    proptest! {
        /// Der gerundete Betrag liegt höchstens einen halben Cent neben dem
        /// exakten Wert, und die Rundung ist symmetrisch um null.
        #[test]
        fn percent_is_within_half_a_cent(cents in -1_000_000_000i64..1_000_000_000, p in 0i64..=100) {
            let r = Money(cents).percent(p);
            let exact = i128::from(cents) * i128::from(p);
            let diff = (i128::from(r.cents()) * 100 - exact).abs();
            prop_assert!(diff * 2 <= 100);
            prop_assert_eq!(Money(-cents).percent(p), -r);
        }

        /// Dasselbe für beliebige Nenner.
        #[test]
        fn fraction_is_within_half_a_cent(
            cents in -1_000_000_000i64..1_000_000_000,
            n in -10_000i64..=10_000,
            d in 1i64..=10_000,
        ) {
            let r = Money(cents).fraction(n, d);
            let exact = i128::from(cents) * i128::from(n);
            let diff = (i128::from(r.cents()) * i128::from(d) - exact).abs();
            prop_assert!(diff * 2 <= i128::from(d));
            prop_assert_eq!(Money(-cents).fraction(n, d), -r);
        }
    }
}
