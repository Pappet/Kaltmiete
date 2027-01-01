//! Texte der Vermietung ohne Simulation: Spalten, Breiten, Zustände.

use super::*;
use crate::walk_tests::registry;
use city_content::Gender;
use city_core::ContractId;
use city_sim::Identity;
use city_sim::player::{ApplicantMemberView, ListingView};

const C3: &str = "mini/c_flat_3";
const C1: &str = "mini/c_flat_1";
const DUE: Money = Money::from_cents(45_600);

fn now() -> SimTime {
    SimTime::at(3, 12, 0)
}

fn neutral() -> Personality {
    Personality {
        sociability: 0.0,
        conscientiousness: 0.0,
        activity: 0.0,
        thrift: 0.0,
        curiosity: 0.0,
    }
}

fn member(name: (&str, &str), age: u8, role: &str) -> ApplicantMemberView {
    ApplicantMemberView {
        identity: Identity {
            first_name: name.0.into(),
            last_name: name.1.into(),
            gender: Gender::Female,
            age,
        },
        role: role.into(),
        weekly_income: Money::ZERO,
        personality: neutral(),
    }
}

fn applicant(number: u32, last: &str, savings: i64) -> ApplicantView {
    let savings = Money::from_cents(savings);
    ApplicantView {
        number,
        unit: C3.into(),
        applied: SimTime::at(3, 10, 0),
        until: SimTime::at(6, 10, 0),
        members: vec![member(("Nadine", last), 34, "commuter")],
        weekly_income: Money::from_cents(41_250),
        weekly_benefit: Money::ZERO,
        savings,
        due_at_move_in: DUE,
        can_pay: savings >= DUE,
        moves_in_at: None,
    }
}

fn flat(unit: &str, waiting: Option<usize>) -> FlatView {
    FlatView {
        unit: unit.into(),
        contract: None,
        moves_out_at: None,
        weekly_rent: Money::from_cents(16_800),
        deposit: Money::from_cents(28_800),
        beds: 1,
        listing: waiting.map(|waiting| ListingView {
            since: now(),
            waiting,
            promised: None,
        }),
    }
}

fn book(flats: Vec<FlatView>, applicants: Vec<ApplicantView>) -> Book {
    Book {
        now: now(),
        flats,
        applicants,
        pick: None,
        ask: None,
    }
}

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|l| l.text.as_str()).collect()
}

/// Passt jede Zeile in den Kasten und jeder Abschnitt in seine Zeilen?
fn fits(page: &Page) {
    assert!(page.flats.len() <= FLAT_LINES);
    assert!(page.applicants.len() <= APPLICANT_LINES);
    assert!(page.detail.len() <= DETAIL_LINES, "{:?}", page.detail);
    let all = [&page.flats, &page.applicants, &page.detail];
    for text in all.into_iter().flat_map(|l| texts(l)).chain([page.keys]) {
        assert!(text.chars().count() <= POST_CHARS, "zu breit: {text}");
    }
}

/// Zwei Bewerber stehen in denselben Spalten, und wer nicht zahlen kann, hat „!“ und einen
/// Grund.
#[test]
fn bewerber_nebeneinander() {
    let registry = registry();
    let mut poor = applicant(2, "Ott", 30_050);
    poor.members[0].role = "unemployed".into();
    poor.members[0].personality.thrift = -0.8;
    (poor.weekly_income, poor.weekly_benefit) = (Money::ZERO, Money::from_cents(25_000));
    let rich = applicant(1, "Schneider", 90_000);
    let mut book = book(vec![flat(C3, Some(2))], vec![rich, poor]);
    book.pick = Some(Pick::Applicant(2));
    let page = page(&book, &registry);
    fits(&page);
    assert_eq!(
        texts(&page.applicants),
        [
            "Bewerber für Wohnung C3",
            "  Schneider    34 Pendler    ausgewogen 1 P.",
            "  Woche 412 €      hat  900 von 456 € bis So",
            "> Ott          34 Arbeitslos spendabel  1 P.",
            "! Woche 0+250 €    hat  300 von 456 € bis So",
        ]
    );
    assert_eq!(page.applicants[3].tone, Tone::Notice);
    assert_eq!(
        texts(&page.detail),
        [
            "Nadine Ott, 34, Arbeitslos, spendabel",
            "Je Woche 0,00 €, Stadt dazu 250,00 €",
            "Erspart 300,50 €, beim Einzug 456,00 €",
            "Kann nicht einziehen, es fehlen 155,50 €",
        ]
    );
    assert!(!page.keys.contains("Eingabe"), "{}", page.keys);
}

/// Gerundet wird so, dass niemand reicher aussieht, als er ist.
#[test]
fn ein_cent_zu_wenig() {
    let mut one = applicant(1, "Ott", 45_599);
    one.due_at_move_in = Money::from_cents(45_550);
    assert_eq!(
        (euros(one.savings), euros_up(one.due_at_move_in)),
        (455, 456)
    );
    assert_eq!((euros(DUE), euros_up(DUE)), (456, 456));
}

/// Viele Bewerber, lange Namen, drei Personen und große Beträge sprengen nichts, und jede Wahl
/// ist zu sehen.
#[test]
fn volle_liste_bleibt_im_kasten() {
    let registry = registry();
    let mut all: Vec<_> = (1..=12)
        .map(|n| {
            let mut a = applicant(n, "Leutheusser-Schnarrenberger", 200_000);
            let third = member(
                ("Maximiliane", "Leutheusser-Schnarrenberger"),
                99,
                "unemployed",
            );
            a.members.extend([third.clone(), third]);
            (a.weekly_income, a.weekly_benefit) =
                (Money::from_cents(161_250), Money::from_cents(31_299));
            a
        })
        .collect();
    all[7].can_pay = false;
    let mut book = book(
        vec![
            flat("mini/c_flat_2", None),
            flat(C3, Some(12)),
            flat(C1, None),
        ],
        all,
    );
    let entries = book.entries();
    assert_eq!(entries.len(), 15);
    for entry in &entries {
        book.pick = Some(entry.clone());
        let page = page(&book, &registry);
        fits(&page);
        let lines = page.flats.iter().chain(&page.applicants);
        assert_eq!(lines.filter(|l| l.text.starts_with('>')).count(), 1);
    }
    book.pick = Some(Pick::Applicant(6));
    let heading = &page(&book, &registry).applicants[0].text;
    assert_eq!(heading, "Bewerber für Wohnung C3 · 4–7 von 12");
    for ask in [Ask::Promise(6), Ask::Refuse(6), Ask::Withdraw(C3.into())] {
        book.ask = Some(ask);
        let page = page(&book, &registry);
        fits(&page);
        assert_eq!(page.keys, "J ja · ↑↓ nein");
        assert!(page.detail[0].text.ends_with('?'));
        assert_eq!(
            page.detail.last().unwrap().text,
            "Das lässt sich nicht zurücknehmen."
        );
    }
}

/// Die Frage nennt, was die Zusage auslöst.
#[test]
fn frage_vor_der_zusage() {
    let registry = registry();
    let all = vec![applicant(1, "Ott", 90_000), applicant(2, "Kaya", 90_000)];
    let mut book = book(vec![flat(C3, Some(2))], all);
    book.pick = Some(Pick::Applicant(1));
    book.ask = Some(Ask::Promise(1));
    assert_eq!(
        texts(&page(&book, &registry).detail),
        [
            "Ott zusagen?",
            "Einzug am Montag um 18:00.",
            "Der andere Bewerber bekommt eine Absage.",
            "Das lässt sich nicht zurücknehmen.",
        ]
    );
    assert!(book.still(&Ask::Promise(1)) && !book.still(&Ask::Promise(7)));
    book.applicants[0].moves_in_at = Some(SimTime::at(7, 18, 0));
    assert!(!book.still(&Ask::Promise(1)), "schon zugesagt");
}

/// Leer, inseriert, zugesagt, gekündigt und alles vermietet.
#[test]
fn zustand_der_wohnungen() {
    let registry = registry();
    let move_in = SimTime::at(7, 18, 0);
    let mut promised = flat(C3, Some(0));
    promised.listing.as_mut().unwrap().promised = Some((1, "Ott".into(), move_in));
    let mut leaving = flat(C1, None);
    leaving.contract = Some(ContractId(1));
    leaving.moves_out_at = Some(SimTime::at(9, 12, 0));
    let mut rented = flat("mini/c_flat_2", None);
    rented.contract = Some(ContractId(2));
    let mut tenant = applicant(1, "Ott", 90_000);
    tenant.moves_in_at = Some(move_in);

    let mut book = book(vec![leaving, rented.clone(), promised], vec![tenant]);
    assert_eq!(
        book.entries().len(),
        3,
        "Vermietetes steht nicht in der Liste"
    );
    book.pick = Some(Pick::Applicant(1));
    let shown = page(&book, &registry);
    fits(&shown);
    assert_eq!(
        texts(&shown.flats),
        [
            "Wohnungen · 2 von 3 vermietet",
            "  Wohnung C1 · frei ab Mi 12:00",
            "  Wohnung C3 · zugesagt, Einzug Mo 18:00",
        ]
    );
    assert_eq!(shown.applicants[0].text, "Zusage für Wohnung C3");
    assert_eq!(shown.applicants[2].text, "  zieht Mo 18:00 ein");
    assert_eq!(
        shown.detail.last().unwrap().text,
        "Zieht Mo 18:00 ein, in 4 Tagen"
    );
    assert_eq!(shown.keys, "↑↓ wählen · M schließt");
    for unit in [C1, C3] {
        book.pick = Some(Pick::Flat(unit.into()));
        fits(&page(&book, &registry));
        assert_eq!(book.listable(), None, "{unit}");
    }

    book.flats = vec![flat(C3, None)];
    book.applicants.clear();
    book.pick = Some(Pick::Flat(C3.into()));
    let empty = page(&book, &registry);
    fits(&empty);
    assert_eq!(empty.flats[1].text, "> Wohnung C3 · leer, nicht inseriert");
    assert!(empty.keys.contains("Eingabe inseriert"));

    book.flats = vec![rented];
    book.pick = None;
    let full = page(&book, &registry);
    assert_eq!(texts(&full.detail), ["Keine Wohnung ist frei."]);
    assert_eq!(full.keys, "M schließt");
}

/// Ein Wort je Person: die stärkste Eigenschaft, sonst „ausgewogen“.
#[test]
fn persoenlichkeit_in_einem_wort() {
    assert_eq!(nature(&neutral()), "ausgewogen");
    let mut p = neutral();
    (p.sociability, p.curiosity) = (0.3, -0.7);
    assert_eq!(nature(&p), "häuslich");
    p.sociability = 0.9;
    assert_eq!(nature(&p), "gesellig");
    // Jedes Wort passt in seine Spalte.
    type Axis = fn(&mut Personality) -> &mut f32;
    let axes: [Axis; 5] = [
        |p| &mut p.sociability,
        |p| &mut p.conscientiousness,
        |p| &mut p.activity,
        |p| &mut p.thrift,
        |p| &mut p.curiosity,
    ];
    let mut words = Vec::new();
    for (axis, value) in axes.into_iter().flat_map(|a| [(a, 1.0), (a, -1.0)]) {
        let mut p = neutral();
        *axis(&mut p) = value;
        words.push(nature(&p));
    }
    assert!(words.iter().all(|w| w.chars().count() <= 10), "{words:?}");
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), 10);
}
