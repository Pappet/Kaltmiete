use super::*;
use proptest::prelude::*;

const LONGEST: u64 = 180;
const LIMIT: u64 = 270;

fn line(cents: i64) -> Line {
    Line {
        name: "Ware".into(),
        price: Money(cents),
    }
}

/// Wechselt mit den Tasten zur Sorte `to` und legt ein Stück hin; zählt die Drücke.
fn lay(sale: &mut Sale, to: usize) -> usize {
    let mut presses = 1;
    while sale.pick != to {
        let way = if sale.pick < to {
            Press::Larger
        } else {
            Press::Smaller
        };
        sale.press(way);
        presses += 1;
    }
    sale.press(Press::Put);
    presses
}

/// Kassiert richtig und liefert die Zahl der Tastendrücke.
fn serve(sale: &mut Sale) -> usize {
    let mut presses = 0;
    while sale.step != Step::Change {
        assert!(!sale.press(Press::Next));
        presses += 1;
    }
    // Vom gewählten Stück aus erst die kleinen, dann die großen.
    let mut pieces = change_pieces(sale.given - sale.total);
    pieces.sort();
    for to in pieces {
        presses += lay(sale, to);
    }
    assert!(sale.press(Press::Next));
    presses + 1
}

/// Scannen, nennen, herausgeben; andere Tasten tun vorher und nachher nichts.
#[test]
fn ablauf() {
    let mut sale = Sale::new(vec![line(300), line(175)], 1);
    assert_eq!(sale.total, Money(475));
    for step in [Step::Scan(0), Step::Scan(1), Step::Total] {
        assert_eq!(sale.step, step);
        for press in [Press::Smaller, Press::Larger, Press::Put, Press::Take] {
            assert!(!sale.press(press));
        }
        assert_eq!((sale.step, sale.laid()), (step, Money::ZERO));
        assert!(!sale.press(Press::Next));
    }
    assert_eq!(sale.step, Step::Change);
    sale.press(Press::Take);
    assert_eq!(sale.laid(), Money::ZERO, "weniger als nichts geht nicht");
    sale.press(Press::Put);
    sale.press(Press::Smaller);
    sale.press(Press::Put);
    assert_eq!(sale.laid(), Money(150));
    sale.press(Press::Take);
    assert_eq!(sale.laid(), Money(100));
    for _ in 0..30 {
        sale.press(Press::Larger);
    }
    assert_eq!(PIECES[sale.pick], 5_000);
    assert!(sale.press(Press::Next));
    let done = sale.clone();
    for press in [Press::Next, Press::Put, Press::Larger] {
        assert!(!sale.press(press));
    }
    assert_eq!(sale, done);
}

/// Die Stufen der Qualität. Wer nur wartet, bekommt die schlechteste; schlechter wird
/// keiner.
#[test]
fn bepunktung() {
    let q = |cents: i64, elapsed: u64| quality(Money(cents), elapsed, LONGEST);
    assert_eq!(q(0, 0), 1_000);
    assert_eq!(q(0, LONGEST), 1_000);
    assert_eq!(
        [q(1, 0), q(-100, 0), q(101, 0), q(-900, 0)],
        [800, 800, 600, 600]
    );
    assert_eq!(q(0, 225), 750);
    assert_eq!(q(100, 225), 550);
    assert_eq!([q(0, LIMIT), q(0, 9_999), q(500, LIMIT)], [500; 3]);
}

/// So viele Tastendrücke braucht ein Kunde (Frage 8 in Issue #169), gezählt über alle
/// Zahlungsarten und die Körbe, die in 14 Tagen am häufigsten vorkamen.
#[test]
fn tastendruecke_je_kunde() {
    let baskets = [
        ("Imbiss", 300),
        ("Frühstück", 380),
        ("Brot", 350),
        ("Limonade", 175),
        ("Wasser", 125),
        ("Bier", 188),
        ("5 Lebensmittel", 1_250),
        ("7 Lebensmittel", 1_750),
        ("13 Lebensmittel", 3_250),
        ("19 Lebensmittel", 4_750),
    ];
    let mut all = Vec::new();
    for (name, cents) in baskets {
        let counts: Vec<usize> = payments(Money(cents))
            .into_iter()
            .map(|given| {
                let mut sale = Sale::new(vec![line(cents)], 0);
                sale.given = given;
                let presses = serve(&mut sale);
                assert_eq!(sale.error(), Money::ZERO);
                presses
            })
            .collect();
        println!("{name}: {:?} {counts:?}", payments(Money(cents)));
        all.extend(counts);
    }
    let sum: usize = all.iter().sum();
    let (least, most) = (all.iter().min(), all.iter().max());
    println!(
        "{least:?} bis {most:?}, im Mittel {:.1}",
        sum as f32 / all.len() as f32
    );
    assert_eq!(least, Some(&3), "passend: scannen, nennen, fertig");
    assert_eq!(most, Some(&13), "Wasser, bezahlt mit 2 €");
    // Im Mittel dieser Liste 6,8.
    assert_eq!((sum, all.len()), (230, 34));
}

proptest! {
    /// Bezahlt wird nie zu wenig, mit wenig Wechselgeld und für denselben Kunden gleich.
    #[test]
    fn bezahlt_wird_genug(cents in 1_i64..20_000, seed: u64) {
        let sale = Sale::new(vec![line(cents)], seed);
        prop_assert!(sale.given >= sale.total);
        prop_assert!(change_pieces(sale.given - sale.total).len() <= MOST_CHANGE);
        prop_assert_eq!(&sale, &Sale::new(vec![line(cents)], seed));
    }

    /// Mit den Tasten lässt sich immer genau herausgeben.
    #[test]
    fn richtig_geht_immer(prices in prop::collection::vec(1_i64..5_000, 1..6), seed: u64) {
        let mut sale = Sale::new(prices.into_iter().map(line).collect(), seed);
        serve(&mut sale);
        prop_assert_eq!(sale.error(), Money::ZERO);
        prop_assert_eq!(quality(sale.error(), 100, LONGEST), 1_000);
    }

    /// Qualität liegt zwischen halb und ganz und fällt mit Zeit und Fehler, unabhängig
    /// davon, ob zu viel oder zu wenig herauskam.
    #[test]
    fn qualitaet(error in -10_000_i64..10_000, t in 0_u64..1_000, more in 0_u64..500, longest in 1_u64..2_000) {
        let q = quality(Money(error), t, longest);
        prop_assert!((500..=1_000).contains(&q));
        prop_assert_eq!(q, quality(Money(-error), t, longest));
        prop_assert!(quality(Money(error), t + more, longest) <= q);
        prop_assert!(q <= quality(Money::ZERO, t, longest));
        if t <= longest {
            prop_assert_eq!(quality(Money::ZERO, t, longest), 1_000);
        }
        if t >= limit_ticks(longest) && longest > 1 {
            prop_assert_eq!(q, 500);
        }
    }

    /// Beliebiges Tippen bricht nichts: nie negativ, und fertig wird man genau einmal.
    #[test]
    fn beliebige_tasten(keys in prop::collection::vec(0_u8..5, 0..200), seed: u64) {
        let mut sale = Sale::new(vec![line(300), line(250)], seed);
        let mut finished = 0;
        for key in keys {
            let press = [Press::Next, Press::Smaller, Press::Larger, Press::Put, Press::Take];
            finished += usize::from(sale.press(press[usize::from(key)]));
            prop_assert!(!sale.laid().is_negative());
        }
        prop_assert_eq!(finished, usize::from(sale.step == Step::Done));
    }
}
