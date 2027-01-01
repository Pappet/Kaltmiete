# 0074 – Spielstände im Spiel: Menü, Autosave, Laden

- **Status:** vorgeschlagen, ein Punkt festgelegt, vierzehn vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 4 (M4, Aufgabe 4.10, Issue #172, Teil B)
- **Ergänzt:** 0051 (Speichern und Laden)
- **Bezug:** 0034 (Brücke), 0050 (Spieler), 0057 (Postfach), 0059 (Zeitraffer), 0060
  (Szenario-Start), 0062 (Rückblick), 0068 (Licht und Türen), 0071 (Replay ab Speicherstand)

## Kontext

`city_headless` speichert und lädt seit Notiz 0051. Im Spiel fehlt das: `city_view` hält viel
eigenen Zustand (Blick, offene Kästen, Türblätter, Lampen, Übergänge der Figuren), der zu genau
einem Lauf gehört. Nach dem Laden muss alles davon zur neuen Simulation passen. Außerdem darf das
Speichern das Bild nicht anhalten, und Peter spielt auch am Laptop ohne Maus.

## Entscheidung

**Festgelegt (Peter, 2026-12-31):** Beim Schließen des Fensters wird automatisch gespeichert,
„Fortsetzen“ macht dort weiter.

### Wann es Spielstände gibt

Nur `city_view` ohne Angaben zum Beginn hat Menü, Autosave und Laden. Jede Option, die sagt, wann,
wo oder wie es beginnt (`--fp`, `--day`, `--at`, `--tick`, `--cam`, `--floor`, `--scale`,
`--scenario`, `--beobachter`, `--record`, `--messen`, `--screenshot`, `--shots`), beginnt wie bisher
ohne beides. So verdrängt kein Probelauf einen guten Stand, und Messungen und Aufnahmen bleiben
vergleichbar. `--fp` ist damit der direkte Weg ins neue Spiel.

### Bedienung

| Taste | Wirkung |
| --- | --- |
| `F8` | speichert sofort, ein Platz je Spiel |
| `F9` | Liste der Spielstände; Eingabe lädt, `Esc` zurück ins Spiel |
| `F10` | Menü: weiterspielen, speichern, laden, neues Spiel, beenden mit und ohne Speichern |
| Pfeile, Eingabe, `Esc` | im Menü |

Die drei waren in beiden Ansichten frei; `F5` und `F6` sind Kamerapunkte, `F7` zeigt die Werte.
Laden ist nie ein einzelner Druck, denn es verwirft, was seit dem letzten Stand geschah; die Seite
sagt das dazu.

Das Menü ist eine ganze Seite wie der Tagesrückblick und liest die Tasten auf demselben Weg
(`shutter`, aus dem Rückblick herausgelöst): Kein anderes System sieht eine Taste, und eine
gehaltene gilt danach nicht als neu gedrückt. Solange es offen ist, steht die Zeit. Die Simulation
erfährt davon nichts.

Das Startmenü bietet „Fortsetzen“ mit dem zuletzt geschriebenen lesbaren Stand, „Neues Spiel“ mit
Name, „Spielstand laden“ und „Beenden“. Der Name steht im Stand und im Menü, nicht in der
Simulation: Dort hat der Spieler weiter keinen (Notiz 0050, Frage 6).

### Wo die Stände liegen

| System | Ordner |
| --- | --- |
| Linux | `$XDG_DATA_HOME/kaltmiete/spielstaende`, sonst `~/.local/share/kaltmiete/spielstaende` |
| Windows | `%APPDATA%\Kaltmiete\spielstaende` |
| macOS (ungetestet) | `~/Library/Application Support/Kaltmiete/spielstaende` |

`--spielstaende DIR` überschreibt das. Jedes Spiel hat darin einen Ordner aus Name und Nummer
(`anna-1`) mit `autosave_1` bis `autosave_3`, `schnell` und `schliessen`, jeweils mit dem Protokoll
daneben, und `sitzung`, dem verborgenen Beginn der letzten Sitzung (Notiz 0071). Ein neues Spiel überschreibt so nie ein
altes, auch nicht mit demselben Namen. Ein Stand, der von Hand im Ordner liegt, lädt auch; das Spiel
schreibt dann in einem neuen Ordner weiter, und er bleibt, wie er ist.

### Speichern

- **Zwischen zwei Ticks**, gleich nach dem Takt. Im Bild entsteht nur die Kopie des Zustands mit
  ihrem Hash; packen, schreiben und auf den Datenträger zwingen tut ein eigener Thread.
- **Autosave** im ersten Bild ab 04:00:08, bei jedem Tempo und auch im Beobachter, bis zum Ende des
  Bilds also höchstens eines zu spät. Gelingt er, sagt niemand etwas; scheitert er, steht eine Meldung da.
- **Beim Schließen** des Fensters entsteht ein Stand auf einem eigenen Platz, `schliessen`; der zum
  Schnellspeichern bleibt. Das Programm wartet, bis er geschrieben ist, höchstens zehn Sekunden.
  Scheitert er, steht der Grund auf stderr, und das Programm endet. Keinen gibt es im Startmenü, nach
  „Beenden, ohne zu speichern“ und wenn derselbe Tick schon gespeichert ist.
- **Im Stand neu** sind zwei freiwillige Felder: der Name im Aufbau und `look`, Fuß und Blick des
  Spielers. Die Pose im Zustand genügt nicht: Über 1× und im Autopilot sendet die Ansicht keine.
  `city_headless` lädt solche Stände und behält den Namen.

### Laden

Erst entsteht die neue Welt ganz, dann tauscht `reload::enter` sie gegen die alte. Scheitert etwas
davor, läuft das alte Spiel unverändert weiter. Häuser, Möbel und Kamera bleiben, denn sie folgen aus
dem Content; alles, was sich die Ansicht über den Lauf gemerkt hat, beginnt neu. Ein neues Spiel geht
denselben Weg.

- **Nach dem Laden** gilt 1× und zu Fuß. Ein Zeitraffer im Stand endet damit; sein Ziel bleibt
  vorgeschlagen, sonst stellte „Weiterschlafen“ den Wecker um. Der Autopilot steuert weiter. Türen
  und Lampen stehen gleich richtig, nicht erst nach dem Schwung. Alte Post und der alte Rückblick
  gelten nicht als neu. Ein Kunde an der Kasse beginnt von vorn (Notiz 0061).
- **Fehlt der Blick,** etwa in einem Stand aus `city_headless`, gilt die letzte Pose, sonst der Raum,
  in dem die Simulation den Spieler führt.
- **Vergessenes fällt auf:** Ein Test liest den Quelltext und verlangt, dass jede Ressource und
  jedes `Local` von `city_view` eingeordnet ist: beginnt neu, oder bleibt, mit Grund.
- **Abgelehnt** wird mit einem Satz im Menü: keine, eine beschädigte oder abgeschnittene
  Spielstand-Datei, eine aus einer neueren Version, ein anderes Viertel, ein Content, der zum Stand
  nicht mehr passt (mit den ersten vier Gründen), ein Hash, der ohne Grund abweicht, und ein Content,
  der sich seit dem Programmstart geändert hat, denn dann stimmten die Häuser im Bild nicht. Angefasst
  wird keine dieser Dateien. In der Liste stehen sie grau mit dem Grund.
- **Ladebericht:** Hat das Laden etwas berichtigt, was der Spieler merkt, kommt davor eine Seite: was
  weg, neu oder angepasst ist, verlorene Ware und wessen Tätigkeit abbrach. Objekte zählt sie nach
  Art, die genaue Liste steht im Log. Ohne Änderung am Content gibt es sie nicht.

### Stelle für das Mitschreiben

*Nachtrag 2027-01-01:* Gebaut mit #173, siehe Nachtrag in Notiz 0071. Ein Protokoll beginnt in
`Session::write`, also an jedem Stand, und gleich nach `reload::enter` an `sitzung`. Geschrieben wird es
im selben eigenen Thread wie die Stände.

Ein Stand mit Name und Blick taugt für `--replay` und `--package` (Test
`stand_der_ansicht_nachspielen`). Ein Fehlerpaket enthält damit den eingegebenen Namen (Frage 15).

## Messung

Mini-Viertel, Tag 4 um 10:00, Profil `ci`, Cloud-Container mit vier Kernen, ohne zu zeichnen (Test
`messung_spielstand`, 200 Stände, sonst je 10 Läufe):

| Schritt | Median | längster |
| --- | ---: | ---: |
| Speichern, Anteil im Bild | 0,58 ms | 1,2 ms |
| Packen und Schreiben, nebenher | 0,93 ms | 1,9 ms |
| Laden mit dem ersten Bild danach | 49 ms | 88 ms |
| Neues Spiel, Welt bauen | 45 ms | 45 ms |
| Liste mit vier Ständen lesen | 1,4 ms | 1,7 ms |

Ein Stand hat 19 KB. Bei 60 Bildern je Sekunde hat ein Bild 16,7 ms, das Speichern nimmt davon höchstens
ein Vierzehntel. Der Datenträger des Containers ist schnell; ein langsamer verlängert nur den Teil
nebenher. Auf echter Hardware im Fenster ist das nicht gemessen; dort stehen beide Zeiten im Log.

## Alternativen

- **Programm mit dem Stand neu starten:** Die Ansicht wäre von selbst richtig. Aber das Fenster
  ginge zu und wieder auf, und der Start dauert Sekunden.
- **Zweite Bevy-App im selben Prozess:** geht nicht, `winit` erlaubt nur eine Ereignisschleife.
- **Alles im Bild abbauen und neu anlegen:** gleiche Wirkung wie jetzt, aber Häuser und Möbel
  hängen nur am Content, und ihr Neuaufbau kostete ein langes Bild.
- **Im Bild schreiben:** einfacher, aber wie lange der Datenträger braucht, weiß niemand vorher.
- **Drei Plätze für alle Spiele zusammen:** Ein zweites Spiel verdrängte nach drei Tagen das erste.
- **Eigenes Verzeichnis-Crate:** Drei Umgebungsvariablen rechtfertigen keine Abhängigkeit.

## Folgen

- Neuer Zustand in `city_view` gehört in `reload::enter`; der Test hält sonst an.
- Ein Stand aus einem Szenario mit anderem Viertel lädt im Spiel nicht. Es gibt bisher nur `mini`.
- Bricht der Strom ab oder stürzt das Programm ab, fehlt höchstens der letzte Spieltag.
- „Fortsetzen“ richtet sich nach der Änderungszeit der Dateien. Wer sie kopiert, ändert vielleicht die
  Reihenfolge; die Liste zeigt alle.

## Nachtrag 2027-01-01 (#176): `Esc`

**Festgelegt (Peter, 2027-01-01):** `Esc` öffnet das Menü, `F10` weiterhin auch. Zu Fuß schließt es erst, was
offen ist, eins je Druck: Kasten zum Warten und Schlafen, Postfach, Tasche. Dabei bleibt die Maus gefangen;
im Menü ist sie frei. Was er gerade tut, bricht `Esc` nicht ab, das macht `F`. In Läufen ohne Menü gibt es
wie bisher die Maus frei.

## Vorläufig, Fragen an Peter

Außer Frage 6 ist alles vorläufig, die Empfehlung ist jeweils gebaut:

1. **`F8` speichern, `F9` laden, `F10` Menü?** Empfehlung: am Laptop ausprobieren. Liegen dort
   Helligkeit oder Ton auf den Tasten, wären Buchstaben besser.
2. **`F9` öffnet die Liste, statt gleich zu laden?** Empfehlung: so lassen, ein Fehlgriff kostete
   sonst Spielzeit.
3. **Ein Platz zum Schnellspeichern je Spiel?** Empfehlung: so lassen, dazu kommen die drei Autosaves.
4. **Autosave ohne Hinweis, solange er gelingt?** Empfehlung: so lassen.
5. **Autosave auch im Beobachter und im Autopilot?** Empfehlung: ja, dort vergeht die Zeit am
   schnellsten.
6. **Fenster zu, ohne zu speichern?** *Entschieden*, siehe „Speichern“: Schließen speichert.
7. **Beginnt das Programm mit dem Menü statt gleich mit dem Spiel?** Empfehlung: ja, mit Ständen ist
   „Fortsetzen“ ein Druck auf die Eingabe.
8. **Der Name gilt nur für das Spiel:** Bewohner und Anzeigen nennen ihn nicht. Empfehlung: so
   lassen, bis der Spieler in der Simulation einen Namen bekommt.
9. **Der Speicherort** aus der Tabelle oben. Empfehlung: so lassen.
10. **Nach dem Laden läuft das Spiel gleich los,** nicht in der Pause. Empfehlung: ausprobieren.
11. **Zeitraffer endet mit dem Laden,** sein Ziel bleibt vorgeschlagen. Empfehlung: so lassen.
12. **Der Ladebericht nennt Arten, keine Orte:** „Weg: 2 × Bett“. Empfehlung: so lassen.
13. **Stände löschen** geht nur im Ordner, nicht im Menü. Empfehlung: so lassen, bis es viele werden.
14. **Das Menü geht nur mit Tasten,** wie die übrigen Kästen. Empfehlung: so lassen, bis alle
    Kästen die Maus bekommen.
15. **Der Name steht auch im Fehlerpaket** (Notiz 0071), weil der Stand hineinkommt. Empfehlung:
    beim Packen entfernen, sobald jemand anderes Pakete schickt; bis dahin so lassen.
