use super::*;
use crate::shots::MenuShot;
use crate::walk_tests::registry;

fn shown(page: MenuShot) -> Text {
    text(&Menu::sample(page, &registry()))
}

fn lines(text: &Text) -> Vec<&str> {
    text.lines.iter().map(|l| l.text.as_str()).collect()
}

/// Jede Seite wörtlich.
#[test]
fn seiten() {
    let start = shown(MenuShot::Start);
    assert_eq!((start.title, start.about.as_str()), ("Kaltmiete", ""));
    assert_eq!(
        lines(&start),
        [
            "> Fortsetzen: Anna, Di 18:25, Tag 9",
            "  Neues Spiel",
            "  Spielstand laden",
            "  Beenden",
        ]
    );
    let playing = shown(MenuShot::Playing);
    assert_eq!(
        playing.about,
        "Anna, Di 19:40, Tag 9 · gespeichert Di 18:25"
    );
    assert_eq!(
        lines(&playing),
        [
            "> Weiterspielen",
            "  Speichern",
            "  Spielstand laden",
            "  Neues Spiel",
            "  Speichern und beenden",
            "  Beenden, ohne zu speichern",
        ]
    );
    assert_eq!(playing.message.text, "Gespeichert: Di 18:25, Tag 9");
    let name = shown(MenuShot::Name);
    assert_eq!(lines(&name), ["Wie heißt du?", "> Jörg_"]);
    assert_eq!(
        name.about,
        "Zuletzt gespeichert: Di 18:25. Was danach geschah, geht dabei verloren."
    );
    let load = shown(MenuShot::Refused);
    assert_eq!(
        lines(&load),
        [
            "  Anna                      Di 18:25, Tag 9   gespeichert",
            "  Anna                      Di 04:00, Tag 9   Autosave",
            "  Anna                      Mo 04:00, Tag 8   Autosave",
            "> anna-1                    nicht lesbar      Autosave",
            "  Jo                        Mi 04:00, Tag 3   Autosave",
        ]
    );
    assert_eq!(
        load.message.text,
        "Dieser Stand lässt sich nicht laden: beschädigt oder unvollständig."
    );
    assert_eq!(
        lines(&shown(MenuShot::Report)),
        [
            "Was du gerade getan hast, ist abgebrochen.",
            "Weg: Bett",
            "Neu: Sofa",
            "Verlorene Ware: 2 Stück",
            "Ein Bewohner fängt neu an.",
        ]
    );
}

/// Keine Zeile ist breiter als die Seite, auch nicht mit langem Namen und spätem Tag, und die
/// gewählte ist in jeder Liste zu sehen.
#[test]
fn passt_auf_die_seite() {
    let mut menu = Menu::sample(MenuShot::Load, &registry());
    let mut long = menu.entries[0].clone();
    if let Ok(head) = &mut long.head {
        head.name = Some("W".repeat(3 * NAME_CHARS));
        head.at = SimTime::at(1_233, 4, 0);
    }
    long.kind = Kind::File("ein-ziemlich-langer-dateiname-von-hand.kalt".into());
    menu.entries = vec![long; 40];
    for row in 0..40 {
        menu.row = row;
        let page = text(&menu);
        assert_eq!(page.lines.len(), MENU_LINES);
        let marked = page.lines.iter().filter(|l| l.text.starts_with("> "));
        assert_eq!(marked.count(), 1, "Zeile {row}");
        for line in &page.lines {
            assert!(line.text.chars().count() <= MENU_CHARS, "{}", line.text);
        }
    }
    menu.say("x ".repeat(MESSAGE_CHARS), Tone::Alarm);
    assert_eq!(text(&menu).message.text.chars().count(), MESSAGE_CHARS);
    for page in [
        MenuShot::Start,
        MenuShot::Playing,
        MenuShot::Name,
        MenuShot::Report,
    ] {
        let page = shown(page);
        let about = page.about.chars().count();
        assert!(about <= 2 * MENU_CHARS && page.keys.chars().count() <= MENU_CHARS);
        for line in &page.lines {
            assert!(line.text.chars().count() <= MENU_CHARS, "{}", line.text);
        }
    }
}

/// Der Bericht zählt Gleiches zusammen, kürzt lange Zeilen und schweigt über das, was der
/// Spieler nicht merkt.
#[test]
fn bericht() {
    let registry = registry();
    let of = |corrections| report(&LoadReport { corrections }, &registry, Some(AgentId(1)));
    assert_eq!(of(vec![]), []);
    assert_eq!(of(vec![Correction::BodiesDropped { count: 3 }]), []);
    let removed = |type_id: &str| Correction::ObjectRemoved {
        object: city_core::ObjectId(1),
        type_id: type_id.to_owned(),
        place: "mini/a_flat_2_room".to_owned(),
        goods: 0,
    };
    let texts = |lines: Vec<Line>| lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
    let two = of(vec![removed("bed"), removed("sofa"), removed("bed")]);
    assert_eq!(texts(two), ["Weg: 2 × Bett, Sofa"]);
    let unknown = of(vec![removed("gibt_es_nicht_mehr")]);
    assert_eq!(texts(unknown), ["Weg: gibt_es_nicht_mehr"]);
    let all = registry.objects.keys().map(|id| removed(id)).collect();
    let [line] = &texts(of(all))[..] else {
        panic!("eine Zeile");
    };
    assert!(line.ends_with('…') && line.chars().count() <= MENU_CHARS);
}
