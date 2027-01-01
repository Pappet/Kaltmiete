# 0088 – Ein Weltaufbau für Runner, Monitor und Ansicht

- **Status:** vorgeschlagen
- **Datum:** 2027-01-01
- **Phase:** 4 (Issue #257, aus dem technischen Review vom 30.12.2026)
- **Ergänzt:** 0060 (Einzug mitten im Lauf)
- **Bezug:** 0040 (Protokoll und `--replay`), 0050 (Spieler), 0051 und 0074 (Spielstände), 0071
  (Replay ab Speicherstand)

## Kontext

Viertel bevölkern, Spieler einziehen lassen, Navigation setzen, Eingaben einreihen und bis zum
Einzug vorrechnen stand dreimal im Code: in `city_headless`, `city_monitor` und `city_view`. Die
Reihenfolge muss überall dieselbe sein, denn `--replay` baut die Welt einer Aufnahme aus der
Ansicht mit dem Runner nach. Gesichert hat das nur ein Kommentar.

## Entscheidung

Die neue Crate `city_run` baut die Welt für alle drei Programme. Sie hängt wie `city_sim` nur von
`bevy_ecs` ab, und `check-sim-deps.sh` prüft sie mit.

- **`Plan`** beschreibt die Welt. `Plan::from_scenario` nimmt alles aus dem Szenario, die Programme
  ändern nur, worin sie abweichen.
- **`build`** baut sie bei Tick 0: Viertel, Spieler ohne Startzeit, Last-Agenten, Navigation,
  Eingaben.
- **`Arrival`** ist der Spieler mit Startzeit. `run_up` rechnet tageweise bis dahin vor und lässt ihn
  einziehen. Das Vorrücken übernimmt das Programm in einem Rückruf: Der Monitor zeichnet dabei den
  Verlauf auf, die Ansicht meldet den Stand. Report und Laufzeitmessung rechnen selbst bis zum
  Einzug, weil sie unterwegs messen, und rufen nur `move_in`.

### Gewollte Unterschiede

| | Runner | Monitor | Ansicht |
| --- | --- | --- | --- |
| Navigation | nach `--nav` | nur mit Eingaben im Szenario | immer |
| Geometrie dafür | aus dem Content | aus dem Content | die des Bilds, nur für das gezeigte Viertel |
| Eingaben des Szenarios | ja | ja | nein |
| Last-Agenten | nach `--agents`, auch im Replay | nein | nein |
| Vorlauf | Report und Messung selbst, sonst still | zeichnet auf, meldet Tage | meldet Tage |

Am Verhalten ändert diese Notiz nichts. Nur die Fehlermeldung der Ansicht für eine unbrauchbare
Geometrie lautet jetzt wie in den anderen Programmen.

## Alternativen

- **Aufbau in `city_sim`:** Dort fehlt das Raster (`city_nav_grid`). Die Simulation kennt nur den
  Trait `NavBackend`, und welches Backend gilt, wählt das Programm.
- **Ansicht und Monitor nutzen `city_headless`:** Dann hingen sie am Report und an den Erwartungen.
  Bei der Ansicht bleibt es bei der Dev-Abhängigkeit für die Replay-Tests.
- **Das Laden von Spielständen mit zusammenlegen:** `city_headless::save::load` und
  `city_view::session` setzen beide die Navigation und rufen `SimWorld::restore`. Die Ansicht braucht
  dazwischen ihre Häuser und Möbel und gibt andere Meldungen aus. Das wäre ein eigener Schritt.

## Folgen

- Wer den Aufbau ändert, ändert ihn für alle drei Programme. Neue Unterschiede werden Felder in
  `Plan`.
- Ein Test in `city_run` prüft, dass die Welt ohne Navigation, mit Raster und mit fertiger Geometrie
  denselben Hash hat.

## Offene Frage an Peter

**Soll die Ansicht die Eingaben eines Szenarios anwenden?** Heute meldet sie nur, wie viele sie
auslässt. Der Kopf einer Aufnahme enthält sie deshalb nicht, und `city_save` lehnt einen Kopf mit
Eingaben ab. Wendet die Ansicht sie an, müssen sie als Zeilen ins Protokoll.
