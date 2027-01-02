# Kaltmiete

Lebenssimulation eines dichten, vollständig begehbaren Stadtviertels mit 150
bis 300 Bewohnern in Rust und Bevy. Der Spieler arbeitet sich vom mittellosen
Mieter zum Vermieter mehrerer Häuser hoch. **Die Simulation ist das Produkt;
die First-Person-Darstellung ist ihr Fenster.**

> Projekt und Repository heißen „Kaltmiete“; das Crate-Präfix bleibt `city_`
> (siehe `docs/decisions/0001`).

Der vollständige Plan liegt in [`docs/projektplan.md`](docs/projektplan.md).

## Stand

**M4 – Spieler als Mieter** in Arbeit. Das Headless-Viertel (M1) läuft mit 30 Bewohnern,
Wirtschaft und Verfall (M2) und das begehbare 3D-Viertel (M3) sind umgesetzt; offen sind
dort Abnahmen am Rechner (#16, #42, #60) und einzelne Folge-Issues. In M4 gibt es den
Spieler mit Wohnung, Postfach, Zeitraffer, Autopilot, fester Stelle, Gelegenheitsjobs,
Tagesrückblick und Spielständen, zu denen ein Protokoll zum Nachspielen mitläuft; nach einer
Räumung führt ein Weg zurück in die Wohnung (#171), und Pfand sammelt er auch (#177). Offen sind Peters
Spieltest und Abnahmen ([`docs/playtests/README.md`](docs/playtests/README.md)). `city_view` zeigt das
Mini-Viertel als Graubox mit Möbeln, in der die Bewohner als beschriftete Figuren ihren
Tag leben, ohne gebaute Figuren als Kapseln. Ohne Optionen spielt man darin als Mieter
der Bruchbude: kochen, einkaufen, warten und schlafen im Zeitraffer, bis dich etwas
betrifft. `--beobachter` zeigt das Viertel ohne Spieler, mit freier Kamera und Folgekamera
(Start und Tasten in [`docs/compat.md`](docs/compat.md)). Meilensteine und
Fortschritt: [`docs/umsetzungsplan-mvp.md`](docs/umsetzungsplan-mvp.md).

## Aufbau

```
crates/
  city_core          IDs, SimTime, Kalender, Bedingungen, Effekte
  city_content       RON-Definitionen laden, Registry, Validierung
  city_nav           Ortsgraph, Wegesuche, Trait NavBackend
  city_nav_grid      Raster-Navigation je Ort hinter NavBackend (Notiz 0036)
  city_sim           Simulation mit bevy_ecs – headless, deterministisch
  city_graybox       Graubox-Geometrie des Viertels (Boxen, Treppen)
  city_run           Weltaufbau für Runner, Monitor und Ansicht
  city_scene         Darstellungsmodell: Kapsel-Posen, Beschriftung (LOD 2)
  city_save          Speicherstände (MessagePack + zstd), Replays
  city_materials     Schichtmaterial: Texturen, Auflagen, Umgebung
  city_physics       Adapter für Avian 3D
  city_tools_common  SPECTRUM-Look für die egui-Tools
  city_import        Blender-glTF-Import            (Programm)
  city_view          Bevy-Frontend, First-Person    (Programm)
  city_headless      Szenario-Runner, Determinismus (Programm)
  city_monitor       Viertel-Monitor                (Programm)
  city_editor        Content-Editor                 (Programm)
  city_planner       Viertelplaner                  (Programm)
content/             RON-Inhalte (nur über city_content gelesen)
assets/              glTF, Texturen, Audio (Git LFS)
docs/                Projektplan, Kompatibilitätsmatrix, Entscheidungen
spikes/              Phase-0-Prototypen
```

**Abhängigkeitsregel:** `city_sim` und alles darunter hängen nie von `bevy`
(Gesamt-Crate), `bevy_render`, `egui` oder einer Fenster-Bibliothek ab.
`scripts/check-sim-deps.sh` prüft das in CI.

## Loslegen

Voraussetzungen: Rust ab 1.97.1; rustup nimmt die Version aus `rust-toolchain.toml`. Unter Linux zusätzlich die
Entwicklerpakete für Audio, udev, Wayland und xkbcommon:

- Debian/Ubuntu: `pkg-config libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev`
- Fedora: `pkgconf-pkg-config alsa-lib-devel systemd-devel wayland-devel libxkbcommon-devel`

Geprüfte Plattformen stehen in [`docs/compat.md`](docs/compat.md).

```bash
cargo test --workspace                       # alle Tests
cargo run -p city_headless -- --days 7       # Mini-Viertel 7 Spieltage headless, Hash pro Tag
cargo run -p city_headless -- --check-determinism --days 3
cargo run -p city_headless -- --days 3 --nav grid  # mit Raster-Navigation, gleiche Hashes
cargo run --release -p city_headless -- --replay fahrt.jsonl  # Intent-Protokoll nachrechnen, Hashes vergleichen
cargo run -p city_monitor                    # Viertel-Monitor mit eingebetteter Simulation
cargo run -p city_monitor -- --day 8 --at 12:00 --tab wirtschaft  # Konten nach dem ersten Zahltag; --help zeigt alle Ansichten
cargo run -p city_monitor -- --scenario scenarios/zahlungsunfaehiger_mieter.ron --day 16 --at 12:00 --tab vertraege  # Mietverträge mit Mahnstufe
cargo run -p city_monitor -- --scenario scenarios/heizungsausfall.ron --day 3 --at 12:00 --unit mini/c_flat_1  # vom Ausfall über die Erkältung zur Reparatur
./scripts/build-figures.sh                   # Figuren der Bewohner, einmal, braucht Blender und vier Pakete: assets/README.md
cargo run --release -p city_view             # spielen: Mo 07:00 in der eigenen Wohnung, Tasten: docs/compat.md
cargo run --release -p city_view -- --scenario scenarios/start/zahltag.ron  # mitten hinein, sieben Vorlagen: docs/compat.md
cargo run --release -p city_view -- --beobachter  # Mini-Viertel ohne Spieler ab Di 03:30
cargo run --release -p city_view -- --graubox  # Flächen einfarbig statt mit Schichtmaterial
cargo run --release -p city_view -- --kapseln  # Bewohner als Kapseln statt Figuren
cargo run --release -p city_view -- --record fahrt.jsonl  # Fahrt für --replay aufzeichnen
cargo run --release -p city_view --features lod0-hook -- --messen  # Bildrate in fünf Szenen, 6 Minuten
cargo bench -p city_sim                      # Schedule-Overhead und Ereignissprung
./scripts/check-sim-deps.sh                  # Abhängigkeitsregel prüfen
```

Programme aus dem Repository-Wurzelverzeichnis starten, damit `content/`
gefunden wird.

`--replay` nimmt Szenario, Seed und Navigation aus dem Protokoll; daneben ist nur
`--content` erlaubt. Exit-Code 0: alle Hashes gleich, 1: erste Abweichung, 2:
falscher Aufruf, unlesbares Protokoll, anderer Content oder kein Hash (Notiz
0040). Protokolle schreibt `city_view --record` (Notiz 0041) und im Spiel von selbst neben
jeden Spielstand (Notiz 0071).

## Szenarien

Szenarien liegen in [`scenarios/`](scenarios/) (Format `ScenarioDef` in
`city_content`, siehe [`content/README.md`](content/README.md)). Sie wählen
Viertel, Seed und Dauer, können Wohnungen, Objekte und Eigentümer-Politik
überschreiben und legen Erwartungen fest, die `city_headless` prüft
(Exit-Code 1 bei einem Verstoß).

```bash
cargo run --release -p city_headless -- --scenario scenarios/mini_7_tage.ron --report csv
cargo run --release -p city_headless -- --scenario scenarios/maengel_7_tage.ron --seed 7 --check-determinism
```

**Balance-Profil:** `balance: Some("mvp")` im Szenario oder `--balance mvp` auf der Kommandozeile setzt die
Abweichungen aus `content/balance_mvp.ron` (erstes Haus nach rund sieben Spieltagen, Notiz 0099). Im Spiel:

```bash
cargo run --release -p city_view -- --balance mvp
```

Ein Spielstand behält sein Profil.

Ein Szenario kann auch Eingaben zu festen Zeiten enthalten: einen Fokus, um den
die Bewohner bei 1× echte Wege gehen (LOD 0, Notiz 0040), Wechsel des
Zeitfaktors und mit `player: Some(())` auch Eingaben des Spielers: eine Interaktion
beginnen (`Choose`), einen Mangel melden (`ReportDefect`) und in einem Raum stehen (`StandAt`). Mit
`player: Some((autopilot: true))` steuert ihn von Anfang an der Autopilot. `at` ist
Spieltag ab 1 und Uhrzeit, `place` der Schlüssel eines Orts, `object` der eines Objekts. Der Fokus
braucht `--nav grid`. Auch `city_monitor` wendet die Liste `intents` an, `city_view` nicht; den
Schalter `autopilot` kennen alle drei.
Mit `start: Some("5 18:00")` rechnet das Viertel bis dahin ohne den Spieler, dann zieht er
ein. Kasse, Vorrat, Bedürfnisse, Effekte, Rückstand und Ort stehen in `player` (Notiz 0060).
Von den Szenarien unten haben nur `lod0_3_tage` und `heizung_startwohnung` welche.

```ron
Scenario(name: "Fokus", district: "mini", seed: 1, days: 2, intents: [
    Focus(at: "2 04:00", place: "a_flat_5_living"),
    TimeScale(at: "2 05:30", scale: X5),
    TimeScale(at: "2 06:00", scale: X1),
])
```

| Szenario | Tage | Zweck | In CI |
| --- | --- | --- | --- |
| `mini_7_tage` | 7 | Grundlinie des Mini-Viertels: feste Erwartungen der Phase-1- und M2-Systeme | ja |
| `last_300` | 14 | Lasttest: zehn Kopien des Mini-Viertels, 300 Bewohner, `--perf days` (Notiz 0032) | nur geladen (Unit-Test) |
| `ohne_geld_14_tage` | 14 | Zwei Haushalte ohne Geld: Tafel, Sozialleistung, Einkauf (#52, Notiz 0027) | Release-Test `ohne_geld`, Seeds 1–3 |
| `mini_14_tage` | 15 | Zwei Zahltage mit normalem Balancing: Jede Miete kommt voll und pünktlich, `RentOnTime` (#55, Notiz 0031). Der Flaschensammler des Viertels verdient 20 bis 75 € je Woche (Notiz 0081) | Release-Test `miete`, Seeds 1–3 |
| `mini_56_tage` | 56 | Wirtschafts-Jahreslauf des Viertels, wie es ausgeliefert wird: alle festen Erwartungen, dazu Bänder für Geldwachstum je Woche, Räumungen, Auszüge und Betriebe im Minus (#58, Notiz 0048) | ja, mit Determinismus-Prüfung |
| `mini_56_tage_gebraucht` | 56 | Derselbe Jahreslauf mit verschieden stark abgenutzter Einrichtung: Ausfälle, Reparaturen und Erkältungen laufen mit (#58) | ja, mit Determinismus-Prüfung; Release-Test `jahreslauf` |
| `zahlungsunfaehiger_mieter` | 30 | Ein Mieter ohne Einkommen und Wohnkostenanteil: Mahnung, zweite Mahnung, Kündigung, Räumung (#55, Notiz 0031) | Release-Test `zahlungsunfaehig`, Seeds 1–3; Determinismus-Prüfung |
| `maengel_7_tage` | 7 | Drei Ausfälle ab Start (Hahn, Bett, Heizung), Meldung, Auftrag, Reparatur, `RepairTime(72)` (#54, Notiz 0028) | ja, mit Determinismus-Prüfung |
| `maengel_14_tage` | 14 | Ausfälle aus Verschleiß und Würfen bei abgenutzten Startwerten, mindestens ein Auftrag je Seed (#54) | ja, mit Determinismus-Prüfung |
| `heizung_reparatur` | 2 | Heizung ab Start kaputt, Eigentümer „gewissenhaft“, `RepairTime(24)` (#54) | ja |
| `vernachlaessigter_mangel` | 21 | Heizung einer Wohnung ab Start kaputt, der Eigentümer repariert nie: Mietminderung (`RentReduction`), Zufriedenheit unter 25, Kündigung durch den Mieter, Auszug (#56, Notiz 0047) | ja, mit Determinismus-Prüfung; Release-Test `zufriedenheit`, Seeds 1–3 |
| `behobener_mangel` | 21 | Dieselbe Ausgangslage mit normaler Politik: Reparatur am nächsten Tag, niemand zieht aus (#56) | ja, mit Determinismus-Prüfung; Release-Test `zufriedenheit`, Seeds 1–3 |
| `wasserhahn_baeckerei` | 4 | Hahn im Personalraum der Bäckerei ab Start kaputt: Der Handwerker kommt nach der Reparatur wieder hinaus (#189) | Release-Test `maengel`, Seeds 1–12 |
| `figuren_taetigkeiten` | 3 | Bett und Herd ab Start kaputt, dazu eine Flaschensammlerin: für die Aufnahmeserie `figuren_taetigkeiten.txt` in `city_view` (#210) | Release-Test `speicherstand` |
| `pfand_7_tage` | 7 | Ein Alleinstehender ist Flaschensammler statt arbeitslos: Runden durch alle Außenbereiche, Pfand am Automaten, Wochenertrag 20 bis 75 € (`CollectorIncome`; #79, Notiz 0046) | ja, mit Determinismus-Prüfung; Release-Test `pfand`, Seeds 1–3 |
| `pfand_spieler` | 7 | Der Spieler im Autopilot sammelt Pfand neben dem Flaschensammler des Viertels: mindestens 40 % des Leerguts, je Stunde 20 bis 30 % vom Lohn der Aushilfe (`PlayerForages`; #177, Notiz 0081) | ja, mit Determinismus-Prüfung; Release-Test `pfand_spieler`, Seeds 1–3 |
| `heizungsausfall` | 9 | Heizung einer Wohnung mit zwei Pendlern ab Start kaputt: Auskühlung, Erkältung, Krankmeldung, Lohnausfall am Zahltag, Reparatur und Genesung (#57) | ja, mit Determinismus-Prüfung; Release-Test `heizungsausfall`, Seeds 1–3 mit Kontrolllauf |
| `heizung_startwohnung` | 5 | Heizung des Spielers ab Start kaputt: Er schläft im Kalten, meldet den Mangel und erkältet sich; nach der Frist von 24 h kommt der Handwerker (#165) | ja, mit Determinismus-Prüfung; Release-Test `heizung_startwohnung`, Seeds 1–3 mit Lauf ohne Meldung |
| `autopilot_8_tage` | 8 | Der Spieler im Autopilot: Er meldet die kaputte Heizung, bewirbt sich in der Bäckerei, kauft ein und zahlt die Miete (#167, Notiz 0058) | ja, mit Determinismus-Prüfung; Release-Test `autopilot`, Seeds 1–3 |
| `spieler_8_tage` | 8 | Der Spieler wohnt in der Bruchbude und tut nichts: Seine Bedürfnisse fallen auf 0, am Montag kommen Sozialleistung und erste Miete, das Viertel lebt weiter (#163, Notiz 0050) | Release-Test `spieler` |
| `aushilfe_8_tage` | 8 | Der Spieler hat im Autopilot die Stelle in der Bäckerei: fünf Schichten, dann Lohn (#168, Notiz 0063) | ja, mit Determinismus-Prüfung; Release-Test `stelle`, Seeds 1–3 |
| `gelegenheitsjobs_8_tage` | 8 | Der Spieler nimmt im Autopilot jeden Tag die Jobs vom Schwarzen Brett und bewirbt sich in der Bäckerei (#170, Notiz 0064) | ja, mit Determinismus-Prüfung; Release-Test `gelegenheitsjobs`, Seeds 1–3 |
| `vertretung_28_tage` | 28 | Die Wohnungen beider Verkäufer bleiben kalt: Erst sind sie krank, dann ziehen sie weg, und jeden Tag springt ein Arbeitsloser im Kiosk ein (#170, Notiz 0094) | ja, mit Determinismus-Prüfung; Release-Test `vertretung`, Seeds 1–3 |
| `testspieler` | 15 | Der Testspieler: ein neues Spiel im Autopilot, ohne Stelle und mit 250 €. Er sucht Arbeit, lebt von Lohn und Gelegenheitsjobs und zahlt beide Mieten (`PlayerSurvives`, `PlayerRentOnTime`, `PlayerLivesOnWork`; #167, Notiz 0065) | ja, mit Determinismus-Prüfung; Release-Test `testspieler`, Seeds 1–3 |
| `balance_mvp_29_tage` | 29 | Der Testspieler mit dem Balance-Profil `mvp`: Er kauft an Tag 8 Haus C und ist drei Zahltage lang Vermieter, im Viertel rutscht niemand ab (Notiz 0099) | ja, mit Determinismus-Prüfung; Release-Test `balance_mvp`, Seeds 1–8 |
| `raeumung_spieler` | 57 | Der Spieler ohne Geld, Sozialleistung und Stelle: Mahnung bis Räumung, dann im Autopilot über Notunterkunft, Tafel und Gelegenheitsjobs zurück in die Wohnung (#171, Notiz 0070) | ja, mit Determinismus-Prüfung; Release-Test `raeumung`, Seeds 1–3 |
| `start/*` | 2–29 | Dreizehn Vorlagen, in denen der Spieler mitten im Geschehen beginnt: neues Spiel, Tag 5 um 18:00, Bewerbung, Schichtbeginn, Kasse mit Schlange, Kasse übernehmen, Kistenjob, Makler, eigenes Haus, Kneipe, Zahltag, kalte Wohnung, Tag vor der Räumung (#175, Notiz 0060) | Release-Tests `szenario_start` und `speicherstand`; `tag_5_18_uhr` mit Determinismus-Prüfung |
| `lod0_3_tage` | 3 | Der Fokus zieht jede halbe Stunde weiter, durch alle Häuser und Außenorte: Kein Körper geht durch Wände, springt oder kommt viel zu spät, und an jedem Tag gehen genug (`NoStuckBodies`); kein Ziel ist unerreichbar (`NoUnreachable`). Nur mit `--nav grid`. Versetzte Ziele (`lod0_versetzt`) nennt der Report nur, rot macht sie der Release-Test (#121, Notiz 0042) | ja, mit Determinismus-Prüfung; Release-Test `lod0_3_tage`, Seeds 1–3 |
| `baeckerei_ohne_personal` | 2 | Absichtlich kaputt: Die Bäckerei öffnet nicht, der Runner meldet den Verstoß lesbar und endet mit Exit-Code 1 (#14) | Unit-Test |

Die drei Mängel-Szenarien aus #54 prüft zusätzlich der Release-Test `maengel` auf
den Seeds 1–3 (`cargo test --release -p city_headless --test maengel`).
Abgenutzte Startwerte setzen nur die Szenarien `maengel_14_tage` und `mini_56_tage_gebraucht`; im Viertel selbst ist nur die leere Startwohnung `a_flat_2` abgenutzt. `mini_7_tage` bleibt
die Grundlinie für Messungen über die Seeds 1–36.

## Arbeitsweise

1. Zu Beginn jeder Phase: Aufgabenliste mit kleinen, einzeln testbaren Aufgaben.
2. Jede Aufgabe endet mit grünen Tests in CI.
3. Architekturentscheidungen als kurze Notiz in `docs/decisions/`.
4. Am Ende jeder Phase: Gate-Prüfung, Profiling, `docs/compat.md` und Plan aktualisieren.
