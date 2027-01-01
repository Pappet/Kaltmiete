# CLAUDE.md

Leitfaden für Claude Code in diesem Repository. Der vollständige Plan steht in
`docs/projektplan.md`; bei Widersprüchen gilt der Plan.

## Befehle

- Tests: `cargo test --workspace` (schnell, nur Simulation: `cargo test -p city_sim`)
- Lint: `cargo clippy --workspace --all-targets -- -D warnings`
- Format: `cargo fmt --all`
- Abhängigkeitsregel: `./scripts/check-sim-deps.sh`
- Determinismus: `cargo run -p city_headless -- --check-determinism --days 3`
- Szenario mit Kennzahlen: `cargo run -p city_headless -- --scenario scenarios/mini_7_tage.ron --report json`
- Spielstand: `cargo run --release -p city_headless -- --days 2 --save stand.kalt`, weiter mit
  `--load stand.kalt --days 5` (alle Szenarien: `cargo test --release -p city_headless --test speicherstand`)
- Nachspielen (Notiz 0071): `cargo run --release -p city_headless -- --replay DATEI.jsonl`, ein Fehlerpaket
  packt `--replay DATEI.jsonl --package ORDNER`
- Profil (Tabelle der Spans auf stderr; `--features tracy` für den Tracy-Profiler):
  `cargo run --release -p city_headless --features profile -- --scenario scenarios/last_300.ron --days 2 --perf days`
- Rechenaufwand gegen den Sollwert (braucht Valgrind): `cargo build --profile ci -p city_headless`, dann
  `./scripts/check-instructions.sh target/ci/city_headless` (Sollwert nachziehen: Notiz 0072)
- Prozedurale Basic-Assets bauen: `./scripts/build-assets.sh` (mit Vorschauen: `./scripts/build-assets.sh --render assets/sources/previews`)

## Harte Regeln

- `city_core`, `city_content`, `city_nav`, `city_sim`, `city_run`, `city_save` hängen **nie** von
  `bevy` (Gesamt-Crate), `bevy_render`, `egui`, `winit`, `wgpu` oder Avian ab. Nur `bevy_ecs`.
- RON-Dateien liest ausschließlich `city_content`.
- Tools verändern den Simulationszustand nur über dieselben Intents wie das Spiel.
- Drittcrates, die Bevy-Typen berühren, nur über Adapter-Crates (`city_physics`, `city_nav_<backend>`).
- Bevy-Versionen sind exakt gepinnt; Upgrades nur als eigene Aufgabe zwischen Phasen.

## Determinismus

- Ein Tick = 0,5 Spielsekunden (`SimTime`). Keine Wanduhr in der Simulation.
- Zufall nur über `city_sim::determinism::agent_rng` (pro Agent/Objekt aus Seed + ID).
- Keine `HashMap`-Iteration in entscheidungsrelevanter Logik: `BTreeMap` oder nach ID sortieren.
- Query-Ergebnisse, deren Verarbeitung reihenfolgeabhängig ist, nach stabiler ID sortieren
  (zweiphasig: erst nur lesen, dann nach ID zusammenführen).
- Die Simulation rechnet auf einem Thread (Notiz 0073): kein `par_iter`, kein eigener Executor.
- Periodische Systeme richten sich an absoluten Ticks aus (`SimTime::is_aligned`).
- Debug-Daten (`DecisionLog`, Monitor-Statistiken) gehen nicht in Hash oder Speicherstand.

## Konventionen

- Code-Kommentare, Doku und Content auf Deutsch; Bezeichner auf Englisch.
- Content-Dauern immer in Spielzeit. Stabile String-IDs, nie ohne Migration umbenennen.
- Enum-Varianten in `city_core::rules` und `city_core::intent` nur anhängen, nie umbenennen.
- Eingaben an die Simulation nur als `Intent` mit Tick-Stempel (`SimWorld::push_intent`).
- Neue Komponenten und Ressourcen in `crates/city_sim/src/save/classes.rs` einordnen, neuen
  Zustand in `save.rs` speichern (Notiz 0051). Varianten von Zustands-Enums nur anhängen, nie
  umbenennen; auch Feldnamen gespeicherter Typen sind Format.
- Neue Architekturentscheidungen als Notiz in `docs/decisions/` (Vorlage `0000-vorlage.md`).
- Neue prozedurale 3D-Props nach dem Leitfaden in `docs/sculta-assets.md` erstellen.
- Tools im SPECTRUM-Look über `city_tools_common`.
- Git-Autor immer mit der GitHub-noreply-Adresse `23141484+Pappet@users.noreply.github.com`,
  nie mit einer privaten E-Mail-Adresse.

## Snapshot-Tests

- Tagesabläufe von Bäcker, Pendler und Rentner liegen als `insta`-Snapshots in
  `crates/city_sim/tests/snapshots/` (Test `crates/city_sim/tests/tagesablauf.rs`).
- Ändert sich Verhalten, schlägt der Test mit Diff fehl. Aktualisieren mit
  `cargo insta review` (Werkzeug: `cargo install cargo-insta`) oder
  `INSTA_UPDATE=always cargo test -p city_sim --test tagesablauf`.
- Jede Snapshot-Änderung im Pull Request begründen: welches Verhalten sich warum
  ändert. Unerklärte Diffs sind ein Fehler, kein neuer Sollzustand.
