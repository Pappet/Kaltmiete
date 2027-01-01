//! Das Fenster ohne eframe: Zwischenspeicher, Zeitsprünge und Messung.

use super::*;
use city_monitor::history::HomeRef;
use eframe::egui::epaint::ClippedShape;

mod measure;

fn load(name: &str) -> (Registry, ScenarioDef) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ScenarioDef::load(root.join(format!("scenarios/{name}.ron"))).unwrap();
    let mut registry = Registry::load_dir(root.join("content")).unwrap();
    scenario.apply(&mut registry).unwrap();
    (registry, scenario)
}

fn app(name: &str, start: Start) -> App {
    let (registry, scenario) = load(name);
    App::new(registry, &scenario, start)
}

/// Zeichenfläche in der Größe des Fensters.
struct Screen {
    ctx: egui::Context,
    time: f64,
}

impl Screen {
    fn new() -> Self {
        let ctx = egui::Context::default();
        apply_spectrum(&ctx);
        Self { ctx, time: 0.0 }
    }

    fn frame(&mut self, app: &mut App) -> Vec<ClippedShape> {
        self.frame_with(app, Vec::new())
    }

    fn frame_with(&mut self, app: &mut App, events: Vec<egui::Event>) -> Vec<ClippedShape> {
        // Eine Sekunde je Bild: Einblendungen sind im nächsten fertig.
        self.time += 1.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| app.window(ui));
        // Ohne Grafikkarte nimmt niemand die Texturen ab.
        output.textures_delta.clear();
        output.shapes
    }

    /// Das Bild, sobald Spaltenbreiten und Rollbalken stehen.
    fn settled(&mut self, app: &mut App) -> Vec<ClippedShape> {
        for _ in 0..3 {
            self.frame(app);
        }
        self.frame(app)
    }
}

/// Nach jeder Änderung zeichnet jede Ansicht mit gefülltem Zwischenspeicher
/// dasselbe wie mit leerem.
#[test]
fn cached_views_are_never_stale() {
    let mut app = app("vernachlaessigter_mangel", Start::default());
    app.run.advance(SimTime::at(4, 12, 0));
    let mut screen = Screen::new();

    // Bewohner und Einheit, die sich von der Vorauswahl unterscheiden.
    let sick = app.run.history().status[0].agent;
    let other = app.run.history().agents.keys().find(|&&id| id != sick);
    let other = *other.unwrap();
    let home = |app: &App, id| {
        let home: Option<HomeRef> = app.run.history().agents[&id].home.clone();
        UnitRef::Unit(home.unwrap().unit)
    };
    let (sick_home, other_home) = (home(&app, sick), home(&app, other));
    assert_ne!(sick_home, other_home);
    app.selected = Some(other);
    app.unit = Some(other_home);
    let kind = {
        let rows = app.cache.warnings(&app.run, None);
        let first = rows[0].0.kind;
        let absent = WarningKind::ALL.into_iter();
        let mut absent = absent.filter(|k| rows.iter().all(|(row, _)| row.kind != *k));
        assert!(!rows.is_empty(), "ohne Warnung prüft der Filter nichts");
        absent.next().unwrap_or(first)
    };
    let last_room = move |app: &mut App| {
        let units = app.cache.units(&app.run);
        let unit = units.iter().find(|u| Some(&u.key) == app.unit.as_ref());
        let unit = unit.unwrap();
        let coldest = buildings::coldest_room(unit).unwrap().place;
        let room = unit.rooms.iter().find(|r| r.place != coldest).unwrap();
        app.room = Some(room.place);
    };

    type Change = Box<dyn Fn(&mut App)>;
    use Tab::{Agent, Buildings, Contracts, Economy, Inventory, Warnings};
    let all = Tab::ALL.map(|(tab, _)| tab);
    // Änderung und die Ansichten, die danach anders aussehen müssen.
    let changes: Vec<(&str, Vec<Tab>, Change)> = vec![
        ("Start", vec![], Box::new(|_| {})),
        (
            "Zeit",
            vec![Agent, Inventory, Economy, Buildings],
            Box::new(|app| app.run.advance(app.run.now() + 90 * 120)),
        ),
        (
            "Tag",
            vec![Agent, Inventory, Economy, Buildings],
            Box::new(|app| app.day = Some(1)),
        ),
        (
            "Bewohner",
            vec![Agent],
            Box::new(move |app| app.selected = Some(sick)),
        ),
        (
            "Einheit",
            vec![Buildings],
            Box::new(move |app| app.show_unit(sick_home.clone())),
        ),
        ("Raum", vec![Buildings], Box::new(last_room)),
        (
            "Kette je Tag",
            vec![Buildings],
            Box::new(|app| app.chain_day = true),
        ),
        (
            "nur Mängel",
            vec![Buildings],
            Box::new(|app| app.units_with_defects_only = true),
        ),
        (
            "Art der Warnung",
            vec![Warnings],
            Box::new(move |app| app.warning_kind = Some(kind)),
        ),
        (
            "Waren gesamt",
            vec![Agent, Inventory],
            Box::new(|app| app.goods_total = true),
        ),
        (
            "Wirtschaft gesamt",
            vec![Economy],
            Box::new(|app| app.economy_total = true),
        ),
        (
            "Suche",
            vec![Agent, Inventory],
            Box::new(|app| app.filter.text = "rentner".into()),
        ),
        (
            "neuer Lauf",
            vec![Agent, Inventory, Economy, Contracts, Buildings],
            // Zur selben Uhrzeit: Nur am Lauf ist die Änderung zu erkennen.
            Box::new(|app| {
                let (registry, mut scenario) = load("vernachlaessigter_mangel");
                scenario.seed += 1;
                let mut sim = build_world(&registry, &scenario).unwrap();
                let history = History::start(&mut sim);
                let now = app.run.now();
                app.run = Run::new(registry, sim, history);
                app.run.advance(now);
                app.selected = app.cache.agents(&app.run).first().map(|r| r.id);
            }),
        ),
    ];
    let mut before = std::collections::BTreeMap::new();
    for (label, visible, change) in changes {
        change(&mut app);
        for tab in all {
            app.tab = tab;
            let cached = screen.settled(&mut app);
            // Der gefüllte Speicher muss die nächste Änderung noch erleben.
            let kept = std::mem::take(&mut app.cache);
            let fresh = screen.settled(&mut app);
            app.cache = kept;
            assert!(cached == fresh, "{label}: {tab:?} ist veraltet");
            let old = before.insert(tab as u8, cached);
            if visible.contains(&tab) {
                assert!(old != Some(fresh), "{label}: {tab:?} zeigt keine Änderung");
            }
        }
    }
}

/// Der Sprung beim Start rechnet erst im Fenster, zeigt dabei jede Ansicht und
/// wählt am Ziel wie ein Sprung am Stück.
#[test]
fn the_start_jump_runs_in_the_window() {
    let start = || Start {
        day: Some(3),
        at: Some((12, 0)),
        search: Some("erkältung".into()),
        ..Start::default()
    };
    let target = SimTime::at(2, 12, 0);
    let mut whole = app("heizungsausfall", start());
    assert_eq!(whole.run.now(), SimTime::ZERO, "vor dem ersten Bild");
    let first = whole.selected;
    whole.continue_jump(Duration::MAX);
    assert!(whole.jump.is_none());
    assert_eq!(whole.run.now(), target);
    assert_ne!(whole.selected, first, "krank ist jemand anderes");

    let mut pieces = app("heizungsausfall", start());
    let mut screen = Screen::new();
    let mut frames = 0;
    // Die Gebäude zuerst: Nur sie wählen eine Einheit vor, und im ersten Bild läuft der Sprung
    // sicher noch. In welchem Bild er ankommt, hängt vom Tempo der Maschine ab.
    let buildings = Tab::ALL.iter().position(|&(tab, _)| tab == Tab::Buildings);
    let buildings = buildings.unwrap();
    while pieces.jump.is_some() {
        pieces.tab = Tab::ALL[(buildings + frames) % Tab::ALL.len()].0;
        let before = pieces.run.now();
        screen.frame(&mut pieces);
        assert!(pieces.run.now() > before, "Bild {frames} steht still");
        if pieces.jump.is_some() {
            assert_eq!(pieces.unit, None, "gewählt wird erst am Ziel");
        }
        frames += 1;
    }
    assert!(frames > 1);
    assert_eq!(pieces.run.now(), target);
    assert_eq!(pieces.selected, whole.selected);
    pieces.tab = Tab::Buildings;
    whole.tab = Tab::Buildings;
    let mut other = Screen::new();
    other.settled(&mut whole);
    screen.settled(&mut pieces);
    assert!(pieces.unit.is_some());
    assert_eq!(pieces.unit, whole.unit);
}

/// Wer während des Sprungs jemanden wählt, behält ihn.
#[test]
fn a_choice_during_the_start_jump_stays() {
    let start = Start {
        at: Some((7, 0)),
        search: Some("rentner".into()),
        ..Start::default()
    };
    let mut app = app("heizungsausfall", start);
    app.continue_jump(Duration::ZERO);
    let chosen = app.run.history().agents.keys().next_back().copied();
    app.jump_to_agent(chosen.unwrap());
    app.continue_jump(Duration::MAX);
    assert!(app.jump.is_none());
    assert_eq!(app.selected, chosen);
}

/// Während des Sprungs ruhen Wiedergabe und Einzelschritte. Die Leertaste hält
/// an, und von dort geht es weiter wie ohne Unterbrechung.
#[test]
fn space_stops_a_jump_where_it_stands() {
    let mut app = app("heizungsausfall", Start::default());
    app.running = true;
    app.jump = Some(TimeJump {
        from: SimTime::ZERO,
        target: SimTime::at(9, 0, 0),
    });
    let mut screen = Screen::new();
    let press = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    screen.frame_with(&mut app, vec![press(egui::Key::Period)]);
    let jump = app.jump.expect("neun Tage passen nicht in ein Bild");
    assert_eq!(jump.target, SimTime::at(9, 0, 0));
    assert!((0.0..1.0).contains(&jump.progress(app.run.now())));

    app.running = false;
    let stopped = app.run.now();
    screen.frame_with(&mut app, vec![press(egui::Key::Space)]);
    assert!(app.jump.is_none() && !app.running);
    assert_eq!(app.run.now(), stopped);
    screen.frame(&mut app);
    assert_eq!(app.run.now(), stopped);

    app.step_minutes(1);
    app.continue_jump(Duration::MAX);
    assert_eq!(app.run.now(), stopped + SimTime::TICKS_PER_MINUTE);
}
