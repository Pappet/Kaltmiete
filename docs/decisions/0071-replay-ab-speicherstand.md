# 0071 – Replay ab Speicherstand

- **Status:** vorgeschlagen, neun Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 4 (M4, Aufgabe 4.11, Issue #173, Teil ohne Ansicht)
- **Ergänzt:** 0040 (Protokoll und `--replay`), 0051 (Speichern und Laden)
- **Bezug:** 0059 (Zeitraffer), 0060 (Szenario-Start), 0074 (Spielstände im Spiel)

## Kontext

Ein Fehler aus dem Spieltest soll sich nachrechnen lassen. Bisher rechnete `--replay` immer ab
Tick 0, verglich nur alle zehn Spielminuten und lehnte ein abgeschnittenes Protokoll ab. Nach
drei Spieltagen hilft das wenig: Der Lauf ist lang, die Stelle unklar, und nach einem Absturz
fehlt oft der letzte Zeilenumbruch.

## Entscheidung

### Der Kopf nennt den Spielstand

Beginnt ein Protokoll an einem Stand, trägt der Kopf das neue Feld `save`:

```json
"start_tick":201616,"save":{"checksum":"…","state_hash":"…"}
```

- **`checksum`** geht über die ganze Datei. Der Zustands-Hash allein genügt nicht: Anstehende
  Intents stehen nicht darin (Notiz 0051). `state_hash` und `start_tick` machen die Meldung
  lesbar.
- **Kein Dateiname:** Der Stand liegt neben dem Protokoll und heißt gleich, `x.kalt` zu
  `x.jsonl`. Autosaves wechseln den Platz, ein Name im Kopf wäre am nächsten Tag falsch, und ein
  Pfad verriete den Benutzernamen.
- **Szenario und Navigation** stehen weiter im Kopf. Sie müssen die des Stands sein.
- **Format bleibt 1.** Protokolle ohne `save` sehen aus wie bisher und beginnen bei Tick 0. Ein
  älteres Programm lehnt das neue Feld ab.

Vor dem ersten Tick meldet `--replay` mit Exit-Code 2: anderen Content, einen fehlenden,
unlesbaren oder anderen Stand, einen geänderten Kopf und einen Stand, der nach dem Laden einen
anderen Hash hat (anderer Programmstand).

### Auf den Tick genau

Ein Replay kennt vom Original nur die Hashes im Protokoll. Genauer als deren Abstand kann es
nicht sein. Deshalb setzt der neue Schreiber (`city_save::session::Recorder`) einen Hash

- **vor und nach jedem Tick mit Intents** und
- an jedem Vielfachen von zehn Spielminuten.

Ein veränderter oder fehlender Intent fällt so in dem Tick auf, in dem er wirkt.
`--replay` nennt den ersten falschen Hash mit Tick und Uhrzeit und darunter die Stelle:

```text
Replay weicht ab: Tick 86478 (…), Protokoll …, Replay …; letzter gleicher Hash: Tick 86477 (…)
Sie entsteht in Tick 86477 (…); darin 1 Intent(s), der erste in Tick 86477 (…)
```

Zwei Grenzen bleiben:

- Liegen die Hashes weiter auseinander, nennt das Programm die Spanne und die Intents darin. Das
  gilt für Strecken ohne Eingaben und für heutige Aufnahmen mit `city_view --record`. Steht dort
  „kein Intent“, rechnet das Programm anders als das Original.
- Ein Intent ohne Wirkung ist nicht zu finden, etwa die andere Theke bei gemeinsamer Schlange.

### Abgeschnittenes Protokoll

Fehlt der letzten Zeile der Umbruch, zählt sie nicht. `--replay` rechnet bis zur letzten ganzen
Zeile, endet mit 0 und weist darauf hin, auch auf Intents nach dem letzten Hash. Deren Tick
rechnet es noch: Vielleicht ist das Spiel in ihm abgestürzt. Eine kaputte Zeile mittendrin und
ein halber Kopf bleiben Fehler.

### Mitschreiben zu jedem Autosave

`SessionLog` verbindet Autosave und Protokoll:

- Der Autosave beendet das alte Protokoll und beginnt `autosave_1.jsonl` neben `autosave_1.kalt`.
- Beim Weiterrücken gehen beide gemeinsam. Fällt ein Stand weg, geht sein Protokoll mit.
- Bricht das Rücken ab, kann ein Protokoll fehlen oder neben dem falschen Stand liegen. Das
  erkennt die Prüfsumme.
- Ein Fehler am Protokoll beendet nur das Mitschreiben bis zum nächsten Autosave. Scheitert der
  Autosave, läuft das alte Protokoll weiter.
- Mit jedem Hash geht alles auf die Datei. Ein Absturz des Programms kostet höchstens, was danach
  kam.

`city_headless --autosave ORDNER` nutzt das schon. Dort stehen nur Hashes im Protokoll: Die
Intents des Szenarios sind beim Start eingereiht und stecken als anstehende im Stand.

### Fehlerpaket

`city_headless --replay DATEI --package ORDNER` rechnet nicht, sondern legt einen neuen Ordner an:

| Datei | Inhalt |
| --- | --- |
| `fehler.jsonl` | das Protokoll, unverändert, auch abgeschnitten |
| `fehler.kalt` | der Stand, an dem es beginnt; fehlt bei einem Protokoll ab Tick 0 |
| `version.txt` | Programm, Commit beim Packen, Formate, Beginn, Prüfsumme des Contents, Befehl zum Nachspielen |

Einen vorhandenen Ordner lässt es stehen. Passt der Stand nicht zum Protokoll, entsteht keiner.
Pfade und Benutzernamen kommen nicht vor.

### Ein fehlender Intent bricht den Bau

Der Schreiber zerlegt `Intent` ohne Auffangzweig, der Leser die Zeile ohne `..` und mit
`deny(unused_variables)`. Der Test für Hin- und Rückweg zählt die Varianten ebenso erschöpfend
auf und verlangt zu jeder ein Beispiel.

## Prüfung

- **`city_headless/tests/nachspielen.rs`**, in der CI im Job `gates`: ein Spiel über 16 Stunden mit
  Einkauf bei 1× und Bewohnern in LOD 0, Autopilot bei 20×, Schlaf bei 120× mit Ereignissprung
  und Autosave mitten im Schlaf. Beide Protokolle ergeben an jedem Prüfpunkt denselben Hash, als
  Funktion und im Programm. Der Lauf ohne Mitschreiben endet im selben Zustand.
- **Sechs veränderte Intents und ein fehlender**: Abweichung immer genau in ihrem Tick.
- **Abgeschnitten** an 16 Stellen; falscher Content, Stand und Kopf; Fehlerpaket an anderem Ort.
- **`speicherstand.rs`:** fünf Tage Autosave auf der Kommandozeile, jedes der drei Protokolle
  spielt nach.
- Das Protokoll der CI entsteht im Test und liegt nicht im Repository: Seine Prüfsumme passte
  nach der nächsten Content-Änderung nicht mehr.

**Gemessen** (Profil `ci`, Cloud-Container mit 4 Kernen, 7 200 Ticks bei 1× in der Bäckerei mit
Pose je Tick, je zwei Läufe): ohne Mitschreiben 16 bis 20 µs je Tick, mit 161 bis 164 µs. Bei 30
Ticks je Sekunde sind das rund 5 ms je Sekunde. Das Protokoll wächst um 94 Byte je Tick,
hochgerechnet rund 16 MB für einen ganzen Spieltag bei 1×.

## Alternativen

- **Hash in jedem Tick:** fände auch Abweichungen ohne Eingabe auf den Tick. Bei 120× wären das
  3 600 Hashes je Sekunde, nach der Messung rund eine halbe Sekunde Rechenzeit.
- **Prüfsumme über die Intents statt dichter Hashes:** fände eine geänderte Datei, aber nicht,
  dass die Simulation anders rechnet.
- **Dateiname des Stands im Kopf:** verworfen, siehe oben.
- **Protokoll in den Spielstand packen:** Ein Stand ist fertig, wenn er geschrieben ist, ein
  Protokoll wächst.

## Vorläufig, Fragen an Peter

1. **Dichte der Hashes:** vor und nach jedem Tick mit Intents, bei 1× also in jedem Tick.
   Empfehlung: so lassen, die Kosten sind klein.
2. **Größe:** Drei Protokolle können bei viel 1× zusammen rund 50 MB belegen. Empfehlung: im
   Spieltest so lassen, erst danach über Kompression entscheiden.
3. **Lücke bis zum ersten Autosave:** Nach dem Start oder dem Laden schriebe bis 04:00 niemand
   mit. Vorläufig gebaut, siehe Frage 7: ein eigener Platz statt eines Autosaves, der den ältesten
   verdrängte.
4. **Abgeschnitten heißt Exit-Code 0** mit Hinweis, wenn sonst alles gleich ist. Empfehlung: so
   lassen, ein Absturz ist der übliche Fall.
5. **Welcher Programmstand hat aufgezeichnet?** Der Stand nennt nur `0.0.1`, das Paket den Commit
   beim Packen. Empfehlung: Fehlerpaket gleich nach dem Spieltest packen; den Commit fest in das
   Programm bauen, sobald jemand anderes testet.
6. **Content im Fehlerpaket?** Es enthält nur die Prüfsumme. Mit uncommitteten Änderungen am
   Content lässt es sich woanders nicht nachspielen. Empfehlung: vorerst so lassen, `version.txt`
   nennt Änderungen.

Mit dem Nachtrag unten kamen dazu, ebenfalls vorläufig:

7. **Eigener Platz `sitzung` statt eines Autosaves zu Beginn?** Er schließt die Lücke aus Frage 3 und
   verdrängt keinen Autosave. Empfehlung: so lassen.
8. **Nur das Protokoll der letzten Sitzung bleibt ab ihrem Beginn:** Wer nach einem Absturz neu lädt,
   überschreibt `sitzung`. Empfehlung: im Spieltest Protokolle gleich sichern; wird es lästig, hebt das
   Spiel die vorletzte auf.
9. **Meldung bei einem Fehler am Protokoll:** zehn Sekunden unten im Bild und auf stderr. Empfehlung: so
   lassen, im Spieltest will man es wissen.

## Nachtrag 2027-01-01: Mitschreiben im Spiel

`city_view` schreibt im Spiel mit Spielständen (Notiz 0074) immer mit.

- **Jeder Stand beginnt ein Protokoll:** Autosave, Schnellspeichern und Schließen. Das vorige endet mit
  dem Hash desselben Ticks. Das Protokoll beim Schließen hat darum nur diesen einen Hash.
- **Laden und neues Spiel** beenden das alte Protokoll und schreiben sofort einen Stand auf den Platz
  `sitzung`, nur für das neue. Er steht nicht in der Liste, und „zuletzt gespeichert“ zählt ihn nicht.
- **Protokolle verschwinden mit ihrem Stand:** Autosaves rücken über `Autosaves` paarweise weiter, die
  anderen Plätze überschreiben beide Dateien.
- **Der Takt führt die Liste, ein eigener Thread schreibt sie.** `Clockwork::send` setzt vor einem Intent
  den fehlenden Hash, `advance` rechnet bei 1× mit Pose Tick für Tick. Wann ein Hash fällig ist, sagt
  `city_save::session::Cadence`, dieselbe Regel wie im `Recorder`. Einmal im Bild gehen die neuen Zeilen an
  den Thread, der auch die Stände schreibt; so bleibt die Reihenfolge gewahrt. `SessionLog` bleibt für
  `city_headless`, denn es schreibt selbst.
- **Nach jedem Bild** gehen die Zeilen auf die Datei. Ein Absturz des Programms kostet, was im letzten
  Bild entstand oder noch beim Thread lag.
- **Fehler:** Scheitert ein Stand, läuft das alte Protokoll weiter. Scheitert nur das Protokoll, gibt es
  den Stand trotzdem, und der nächste Stand beginnt ein neues.
- **Grenze:** Stürzt das Programm genau zwischen dem Ersetzen eines Stands und seinem Protokoll ab, liegt
  dort noch das alte. `--replay` lehnt es wegen der Prüfsumme ab.

Geprüft in `city_view/src/session/tests.rs`, alles über die Tasten und mit dem echten `--replay`:

- Gehen bei 1×, Autopilot bei 20×, die Nacht bei 120× über den Autosave hinweg, Laden im Schlaf und beim
  Gehen, Schließen: Jedes Protokoll ergibt an jedem Prüfpunkt denselben Hash.
- Fünf Tage: Neben den drei Autosaves liegen genau deren Protokolle, und alle spielen nach.
- Ein Nachbar zieht aus (Notiz 0080), während der Spieler bei 1× geht; gespeichert wird mitten darin: Beide
  Protokolle spielen nach.
- An drei Stellen abgeschnitten: spielt bis zur letzten ganzen Zeile.
- Ein Protokoll, das sich nicht anlegen lässt: Stand da, Spiel läuft, nächstes Protokoll vollständig.

**Gemessen** (Test `messung_spielstand`, Profil `ci`, Cloud-Container mit 4 Kernen, ohne zu zeichnen, je
zehnmal 288 Ticks bei 1× mit Pose auf der Straße): Ein Tick braucht im Median 0,19 ms statt 0,01 ms, im
längsten Durchgang 0,24 ms. Fast alles davon sind die Hashes. Bei 60 Bildern je Sekunde rechnet jedes
zweite Bild einen Tick, das ist rund ein Neunzigstel seiner Zeit. Das Protokoll wächst um 91 Byte je Tick,
also um rund 10 MB je Stunde vor dem Bildschirm bei 1×. Packen und Schreiben eines Stands dauert nebenher
im Median 1,2 ms.

Auf echter Hardware im Fenster ist nichts davon gemessen.

## Folgen

- Offen für `city_view`: `--record` auf die dichten Hashes umstellen, damit auch von Hand gestartete
  Aufnahmen den Tick nennen.
- Ein neuer Intent braucht ein Feld in der Protokollzeile und ein Beispiel im Test. Ohne beides
  baut es nicht.
- Replays über Content-Änderungen hinweg gibt es weiter nicht.
