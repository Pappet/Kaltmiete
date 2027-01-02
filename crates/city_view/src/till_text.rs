//! Texte der Kasse (Issue #169). Reine Funktionen, wenige Zeilen: Preis, Geld und Tasten.
//! Beim Wechselgeld steht dabei, wie viel zurückgeht (Notiz 0066).

use city_core::Money;
use city_sim::player::AUTO_QUALITY;

use crate::till::Desk;
use crate::till_flow::{PIECES, Sale, Step};

/// Zeile des Angebots an seiner Kasse.
pub const TAKE_OVER: &str = "Kasse übernehmen";
pub const AUTOMATED: &str = "Automatisch kassiert";
/// Der Kunde ist weg, ohne bezahlt zu haben.
pub const GONE: &str = "Kundschaft gegangen, nichts bezahlt";
const FINISHING: &str = "Die Bezahlung läuft noch";
const REST_KEYS: &str = "F bricht sie ab";
const WAITING: &str = "Gerade möchte niemand bezahlen";
const WAIT_KEYS: &str = "R warten · F Kasse verlassen";
const SALE_KEYS: &str = "K automatisch · F Kasse verlassen";
/// So viele Posten stehen höchstens da.
pub const MOST_LINES: usize = 4;

/// Inhalt des Kastens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Posten; `true`: gescannt.
    pub goods: Vec<(String, bool)>,
    /// Beträge oder worauf er wartet.
    pub sums: String,
    /// Sorten, die gewählte in Klammern. Leer, solange kein Wechselgeld zu geben ist.
    pub pieces: String,
    pub keys: String,
}

/// Ergebnis eines Kunden, den er selbst bedient hat.
pub fn result(error: Money, permille: u16) -> String {
    let change = match error.cents() {
        0 => "Wechselgeld stimmt".to_owned(),
        c if c < 0 => format!("{} zu wenig herausgegeben", Money(-c)),
        _ => format!("{error} zu viel herausgegeben"),
    };
    format!("{change} · Qualität {} %", (permille + 5) / 10)
}

/// Zeilen neben dem Warten: was die Arbeit gerade drückt und wie es in der Schicht steht.
fn standing(desk: &Desk) -> Vec<String> {
    let best = (1_000 - desk.hampered.min(1_000)).max(AUTO_QUALITY);
    let hampered = (desk.hampered > 0).then(|| {
        format!(
            "Krank, erschöpft oder verkatert: Qualität höchstens {} %",
            best / 10
        )
    });
    let shift = desk.shift.filter(|s| s.served > 0).map(|s| {
        let (whole, tenth) = (s.bonus_permille / 10, s.bonus_permille % 10);
        format!("{} bedient · Bonus bisher {whole},{tenth} %", s.served)
    });
    hampered.into_iter().chain(shift).collect()
}

fn piece(cents: i64) -> String {
    match cents {
        c if c < 100 => format!("{c} ct"),
        c => format!("{} €", c / 100),
    }
}

/// Alle Sorten; die Einheit steht je Gruppe einmal, bei der gewählten immer.
fn pieces(sale: &Sale) -> String {
    let all = PIECES.iter().enumerate().map(|(i, &cents)| {
        let number = if cents < 100 { cents } else { cents / 100 };
        match i == sale.pick {
            true => format!("[{}]", piece(cents)),
            false => number.to_string(),
        }
    });
    let all: Vec<_> = all.collect();
    let coins = PIECES.iter().filter(|&&c| c < 100).count();
    format!(
        "ct {}   € {}",
        all[..coins].join(" "),
        all[coins..].join(" ")
    )
}

/// Was der Kasten zeigt; `None`, wenn er nicht im Dienst ist.
pub fn page(desk: &Desk) -> Option<Page> {
    if !desk.on_duty {
        return None;
    }
    let last = desk.last.as_deref();
    let Some(serving) = desk.open() else {
        // Fertig ist er, aber der Kunde vielleicht noch nicht.
        let (now, keys) = match desk.serving {
            Some(_) => (FINISHING, REST_KEYS),
            None => (WAITING, WAIT_KEYS),
        };
        let standing = standing(desk);
        let standing = standing.iter().map(String::as_str);
        let sums: Vec<_> = last.into_iter().chain(standing).chain([now]).collect();
        return Some(Page {
            sums: sums.join("\n"),
            keys: keys.to_owned(),
            ..Page::default()
        });
    };
    let sale = &serving.sale;
    let scanned = match sale.step {
        Step::Scan(done) => done,
        Step::Total | Step::Change | Step::Done => sale.lines.len(),
    };
    let mut goods: Vec<_> = sale
        .lines
        .iter()
        .enumerate()
        .map(|(i, l)| (format!("{} · {}", l.name, l.price), i < scanned))
        .collect();
    if goods.len() > MOST_LINES {
        // Der nächste Posten bleibt zu sehen.
        let from = scanned.min(goods.len() - MOST_LINES);
        goods = goods[from..from + MOST_LINES].to_vec();
    }
    let page = |sums: String, what: &str| Page {
        goods: goods.clone(),
        sums,
        pieces: String::new(),
        keys: format!("{what}\n{SALE_KEYS}"),
    };
    Some(match sale.step {
        Step::Scan(_) => page(String::new(), "Eingabe scannt"),
        Step::Total => page(format!("Summe {}", sale.total), "Eingabe nennt den Betrag"),
        Step::Change | Step::Done => Page {
            goods: Vec::new(),
            pieces: pieces(sale),
            ..page(
                format!(
                    "Summe {} · Bekommen {}\nZurück {}\nHingelegt {}",
                    sale.total,
                    sale.given,
                    sale.given - sale.total,
                    sale.laid()
                ),
                "←→ wählen · ↑ dazu · ↓ zurück · Eingabe gibt heraus",
            )
        },
    })
}

#[cfg(test)]
mod tests;
