# 0038 – Raum-Zeit-Skala

- **Status:** vorgeschlagen, **Ergebnis offen**
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.10, Issue #125)
- **Bezug:** 0034 (Brücke und Zeitfaktor), 0037 (Bewegung in LOD 0), 0039
  (Wegkosten), 0040 (LOD-Zuweisung), 0041 (First-Person-Controller);
  Projektplan, „Raum-Zeit-Skala“

## Kontext

Der Projektplan setzt 1× vorläufig auf 1:12, also 24 Ticks je Echtsekunde.
Endgültig wird der Wert erst nach einem Vergleich mit 1:10 und 1:15. Uhr und
Gehtempo hängen dabei aneinander: Ein Meter kostet 16 Ticks, in allen
LOD-Stufen. Laufen mehr Ticks je Echtsekunde, vergeht der Tag schneller, und alle
gehen sichtbar schneller.

Seit 0040 und 0041 kann man den Vergleich im Spiel machen: zu Fuß auf dem
Gehweg, neben Bewohnern in LOD 0, bis an die Theke der Bäckerei.

## Entscheidung

1. **Vorläufig, siehe Frage 1: Fest ist das Tempo in Spielzeit,** 0,125 m je
   Spielsekunde, also 62,5 mm je Tick. So rechnet die Simulation heute, und so
   verlangt es Issue #125.
2. **Der Zeitfaktor bei 1× bestimmt nur, wie viele Ticks auf eine Echtsekunde
   kommen.** Er ist kein Intent und steht nicht im Protokoll. Abläufe, Hashes und
   Aufnahmen hängen nicht an ihm.
3. **Der Wert bei 1× ist offen,** bis Peter verglichen hat. Bis dahin gilt 24
   (1:12) weiter.

### Vergleich im Spiel

`city_view --x1 20|24|30` stellt 1:10, 1:12 oder 1:15 ein. Die Taste `X` schaltet
unterwegs zur nächsten Stufe, das Overlay nennt Verhältnis und Gehtempo. Beides
ist nur für den Vergleich da. Ohne `--x1` ist alles wie bisher.

5×, 20× und 120× bleiben dabei bei 120, 480 und 2 880 Ticks je Echtsekunde. „5×“
ist dann bei 1:10 das 6-Fache von 1×, bei 1:15 das 4-Fache.

Szene, Weg und Befehle stehen in `docs/compat.md`, „Tempo vergleichen“.

### Vorläufig umgesetzt, Fragen an Peter

1. **Folgt das sichtbare Tempo der Stufe, beim Spieler und bei den Bewohnern?**
   Vorläufig ja: Bewohner gehen im Nenntempo 62,5 mm je Tick, der Spieler auch,
   und er rennt doppelt so schnell.
   - **Widerspruch in den Quellen:** Issue #125 hält das Tempo in Spielzeit fest,
     dann ändert sich das sichtbare. Der Projektplan will die drei Stufen im Spike
     bei 1,5 m je Echtsekunde vergleichen. In seiner Tabelle zur Raum-Zeit-Skala
     nennt er beides, 1,5 m je Echtsekunde und 0,125 m je Spielsekunde. Zusammen
     geht das nur bei 1:12.
   - **Bliebe nur der Spieler bei 1,5 m/s,** überholte er die Bewohner bei 1:10 und
     fiele bei 1:15 zurück.
   - **Blieben alle bei 1,5 m/s,** bräuchte jede Stufe eigene Wegkosten (13,3 oder
     20 Ticks je Meter), mit neuen Tagesabläufen, Snapshots und Hashes.
   - **Anlaufen, Bremsen und Fallen** des Spielers bleiben vorläufig in Echtzeit
     (12 m/s²). Sein Bremsweg wächst deshalb mit dem Quadrat des Tempos, siehe
     Vergleich. Bei 1:15 könnte man ihn mit kräftigerem Bremsen ausgleichen
     (18,75 m/s²).

   Empfehlung: so lassen und erst vergleichen.
2. **Welcher Wert gilt bei 1×?** Erst nach dem Vergleich. Empfehlung vorab: 24
   behalten, außer eine andere Stufe ist beim eigenen Tempo **und** beim Tempo
   der anderen klar besser. Ein zu langer oder zu kurzer Tag allein reicht nicht,
   dafür gibt es 5× bis 120×.
3. **Nur falls nicht 24: Bleiben 5×, 20× und 120× bei 1:60, 1:240 und 1:1440,**
   oder werden sie echte Vielfache des neuen 1×? Empfehlung: Vielfache, sonst
   stimmt „5×“ nicht mehr.
4. **Bleiben `--x1` und `X` nach der Entscheidung?** Empfehlung: entfernen, sonst
   müsste jede spätere Abnahme drei Tempi abdecken.

## Vergleich

Gerechnet, soweit nicht anders gesagt:

| | 1:10 (`--x1 20`) | 1:12 (`--x1 24`) | 1:15 (`--x1 30`) |
| --- | --- | --- | --- |
| Gehen / Rennen | 1,25 / 2,5 m/s | 1,5 / 3,0 m/s | 1,875 / 3,75 m/s |
| Bremsweg des Spielers gehend / rennend | 0,07 / 0,26 m | 0,09 / 0,38 m | 0,15 / 0,59 m |
| Spieltag | 2,4 h | 2,0 h | 1,6 h |
| erstes Haus (28–42 Spieltage) | 67–101 h | 56–84 h | 45–67 h |
| Startpunkt → Theke der Bäckerei (gemessen: 251 Spielsekunden) | 25 s | 21 s | 17 s |
| 250 m quer durchs Viertel | 3,3 min | 2,8 min | 2,2 min |
| Kassieren (40–90 Spielsekunden) | 4–9 s | 3,3–7,5 s | 2,7–6 s |
| Kochen (15–30 Spielminuten) | 90–180 s | 75–150 s | 60–120 s |
| ein Tick | 50 ms | 41,7 ms | 33,3 ms |
| Tempo-Klemme der Körper in LOD 0 | 0,64–2,40 m/s | 0,77–2,88 m/s | 0,96–3,60 m/s |

- **Bewohner gehen nicht genau im Nenntempo.** Die Dauer einer Kante steht fest,
  der Weg darauf nicht. Gemessen bei 24 (Notiz 0037, Median): Gehweg 1,55 m/s,
  Tür 1,75 m/s, Treppe 2,04 m/s. Bei 1:10 gilt das 0,83-Fache, bei 1:15 das
  1,25-Fache.
- **Begehbarkeit im anderen Tempo** (`mini_stufen_x1`, gleiche Grenzen wie die
  Lauf-Tests aus 0041: 7 Treppen, 60 Öffnungen gerade und 30° schräg, Rundgang
  durch alle 75 Orte):
  - **Treppen und Öffnungen:** kein Verstoß bei 1:10 und 1:15, gehend und rennend.
    Auf den Läufen bleibt das Tempo auf ± 6 mm/s genau.
  - **Rundgang bei 1:10 und gehend bei 1:15:** kein Verstoß.
  - **Rundgang rennend bei 1:15 (3,75 m/s):** Mit der üblichen Schwelle des Tests
    (ein Wegpunkt gilt ab 0,1 m als erreicht) meldete der erste Lauf 60 Hänger.
    Alle lagen höchstens 0,32 m vor einem Wegpunkt, ohne Berührung und mit 2,3 bis
    2,6 m/s in Bewegung.
    - **Ursache:** Die Teststeuerung kreist um den Punkt, weil Wendekreis und
      Bremsweg bei gleicher Beschleunigung mit dem Quadrat des Tempos wachsen.
      Zwei Gegenproben mit der üblichen Schwelle: Wächst die Beschleunigung
      genauso mit (18,75 statt 12 m/s²), bleibt kein Verstoß. Bremst die
      Steuerung stattdessen vor jedem Punkt, hängt auch niemand mehr; der Test
      meldet dann nur das Bremsen selbst als zu langsam.
    - **Schwelle im Test:** Für 1:15 gilt seitdem 0,2 m, damit bleibt kein
      Verstoß. Das Ergebnis hängt an dieser Wahl: 0,15 m ergibt 21 Verstöße,
      0,25 m keinen, 0,3 m 6 (beim Gehen kurz ohne Boden, höchstens 18 mm tief).
    - **Kosten von 1:15:** Auch der Spieler lenkt und bremst rennend träger als bei
      1:12. Das kommt vom Tempo, nicht von der schnelleren Uhr. **Ob man so noch
      gut durch Türen und über Treppen kommt, zeigt erst Peters Vergleich.**
- **Aufnahmen** mit `--x1 20` und `30` und Wechseln per `X` unterwegs ergeben beim
  Nachspielen dieselben Hashes (Test `aufnahme_mit_x1_replay`).

**Urteil von Peter:** _noch offen_

## Alternativen

- **Sichtbar feste 1,5 m/s bei anderem Zeitfaktor:** siehe Frage 1.
- **Spieler schneller als die Bewohner:** Seine Wege kosteten weniger Spielzeit
  als ihre, und nebenher gehen könnte man nicht.
- **Freie Wahl im Menü:** Rechenbudget je Frame und später die Animationen hängen
  am Wert.
- **Die Stufe ins Protokoll aufnehmen:** Beim Nachspielen zählen nur Ticks.

## Folgen

- **Bleibt es bei 24,** ändert sich im Code keine Zahl.
- **Bei 20 oder 30** ändern sich `TimeScale::X1` in `city_core::intent` und die
  Tests mit festen Tickzahlen. Dazu kommen alle Texte, die „24 Ticks“, „1,5 m/s“
  oder Echtzeiten bei 1× nennen, im Projektplan und in den Notizen 0034 bis 0041.
  Deren Messwerte gelten für 24. Bei 30 kostet LOD 0 je Echtsekunde 25 % mehr
  Ticks.
- **Grenze des Vergleichs:** Man sieht Kapseln ohne Schritte. Mit Animationen (M4)
  kann dasselbe Tempo anders wirken.
