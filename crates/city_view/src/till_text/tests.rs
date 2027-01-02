use super::*;
use crate::till_flow::{Line, Press};
use city_sim::player::ShiftRating;

fn desk(lines: usize) -> Desk {
    let line = |i: usize| Line {
        name: format!("Ware {i}"),
        price: Money(150),
    };
    Desk::serving_for_test(Sale::new((0..lines).map(line).collect(), 3))
}

fn press(desk: &mut Desk, press: Press, n: usize) {
    for _ in 0..n {
        desk.serving.as_mut().unwrap().sale.press(press);
    }
}

/// Der Kasten sagt je Schritt nur, was zu tun ist, und beim Wechselgeld, wie viel zurückgeht.
#[test]
fn seiten() {
    assert_eq!(page(&Desk::default()), None);
    let mut idle = Desk::default();
    idle.on_duty = true;
    let waiting = page(&idle).unwrap();
    assert_eq!(waiting.sums, WAITING);
    assert_eq!(waiting.keys, "R warten · F Kasse verlassen");

    let mut desk = desk(2);
    press(&mut desk, Press::Next, 1);
    let scan = page(&desk).unwrap();
    let goods = [("Ware 0 · 1,50 €", true), ("Ware 1 · 1,50 €", false)];
    assert_eq!(scan.goods, goods.map(|(t, on)| (t.to_owned(), on)));
    assert_eq!(scan.sums, "", "die Summe erst nach dem Scannen");
    press(&mut desk, Press::Next, 1);
    assert_eq!(page(&desk).unwrap().sums, "Summe 3,00 €");
    press(&mut desk, Press::Next, 1);
    desk.serving.as_mut().unwrap().sale.given = Money(500);
    press(&mut desk, Press::Put, 1);
    let change = page(&desk).unwrap();
    assert_eq!(
        change.sums,
        "Summe 3,00 € · Bekommen 5,00 €\nZurück 2,00 €\nHingelegt 1,00 €"
    );
    assert_eq!(change.pieces, "ct 1 2 5 10 20 50   € [1 €] 2 5 10 20 50");
    press(&mut desk, Press::Smaller, 1);
    assert_eq!(
        page(&desk).unwrap().pieces,
        "ct 1 2 5 10 20 [50 ct]   € 1 2 5 10 20 50"
    );
}

/// In der Schicht steht beim Warten der Bonus da, mit Erkältung auch, was höchstens geht.
#[test]
fn stand_der_schicht() {
    let mut desk = Desk::default();
    desk.on_duty = true;
    let mut sums = |hampered, served, bonus_permille| {
        desk.hampered = hampered;
        desk.shift = Some(ShiftRating {
            served,
            bonus_permille,
        });
        page(&desk).unwrap().sums
    };
    assert_eq!(sums(0, 0, 0), WAITING);
    let bonus = "3 bedient · Bonus bisher 8,5 %";
    assert_eq!(sums(0, 3, 85), format!("{bonus}\n{WAITING}"));
    let ill = "Krank, erschöpft oder verkatert: Qualität höchstens 70 %";
    assert_eq!(sums(300, 3, 85), format!("{ill}\n{bonus}\n{WAITING}"));
    // Beides zusammen drückt nicht unter das, was von selbst gilt.
    assert!(sums(580, 0, 0).contains("höchstens 50 %"));
}

/// Fertig, aber der Kunde bezahlt noch: Der Kasten sagt nicht, dass niemand da ist, und
/// was `F` jetzt noch täte.
#[test]
fn bezahlung_laeuft_noch() {
    let mut desk = desk(1);
    desk.last = Some("Automatisch kassiert".into());
    desk.serving.as_mut().unwrap().sale.step = Step::Done;
    let rest = page(&desk).unwrap();
    assert_eq!(rest.sums, "Automatisch kassiert\nDie Bezahlung läuft noch");
    assert_eq!(rest.keys, "F bricht sie ab");
}

/// Viele Posten: höchstens vier Zeilen, der nächste ist immer dabei.
#[test]
fn viele_posten() {
    for scanned in 0..9 {
        let mut desk = desk(9);
        press(&mut desk, Press::Next, scanned);
        let goods = page(&desk).unwrap().goods;
        assert_eq!(goods.len(), MOST_LINES);
        let next = goods.iter().find(|(_, scanned)| !scanned).unwrap();
        assert!(next.0.starts_with(&format!("Ware {scanned} ")), "{goods:?}");
    }
}

#[test]
fn ergebnis() {
    assert_eq!(
        result(Money::ZERO, 1_000),
        "Wechselgeld stimmt · Qualität 100 %"
    );
    assert_eq!(
        result(Money(-50), 800),
        "0,50 € zu wenig herausgegeben · Qualität 80 %"
    );
    assert_eq!(
        result(Money(200), 600),
        "2,00 € zu viel herausgegeben · Qualität 60 %"
    );
}
