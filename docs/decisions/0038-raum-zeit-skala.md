# 0038 – Raum-Zeit-Skala

- **Status:** angenommen, vorerst; Gehtempo mit Animationen bestätigt (Peter,
  2026-12-24, Notiz 0054)
- **Datum:** 2026-12-22
- **Phase:** 3 (M3, Aufgabe 3.10, Issue #125)
- **Bezug:** 0034 (Brücke und Zeitfaktor), 0037 (Bewegung in LOD 0), 0039
  (Wegkosten), 0040 (LOD-Zuweisung), 0041 (First-Person-Controller);
  Projektplan, „Raum-Zeit-Skala“

## Kontext

Der Projektplan setzte 1× zuerst auf 1:12, also 24 Ticks je Echtsekunde, und
verlangte einen Vergleich mit 1:10 und 1:15. Uhr und Gehtempo hängen dabei
aneinander: Ein Meter kostet 16 Ticks, in allen LOD-Stufen. Laufen mehr Ticks je
Echtsekunde, vergeht der Tag schneller, und alle gehen sichtbar schneller.

Seit 0040 und 0041 kann man den Vergleich im Spiel machen: zu Fuß auf dem
Gehweg, neben Bewohnern in LOD 0, bis an die Theke der Bäckerei.

## Entscheidung

**Festgelegt (Peter, 2026-12-23):** „1.875 würd ich erstmal nehmen.“ Bei 1× gilt
damit **1:15**: 30 Ticks je Echtsekunde, Gehen 1,875 m/s, Rennen 3,75 m/s. Ein
Spieltag dauert 1,6 Stunden. „Erstmal“ heißt: Sobald die Figuren Animationen haben,
noch einmal vergleichen.

1. **Fest ist das Tempo in Spielzeit,** 0,125 m je Spielsekunde, also 62,5 mm je
   Tick. So rechnet die Simulation, und so verlangt es Issue #125. Das sichtbare
   Tempo folgt dem Zeitfaktor.
2. **Der Zeitfaktor bei 1× bestimmt nur, wie viele Ticks auf eine Echtsekunde
   kommen.** Er ist kein Intent und steht nicht im Protokoll. Abläufe, Hashes und
   Aufnahmen hängen nicht an ihm.
3. **Vorläufig, siehe Frage 3: 5×, 20× und 120× sind Vielfache von 1×.**

| Stufe | Ticks je Echtsekunde | Verhältnis | ein Spieltag |
| --- | ---: | --- | --- |
| 1× | 30 | 1:15 | 96 min |
| 5× | 150 | 1:75 | 19 min |
| 20× | 600 | 1:300 | 4,8 min |
| 120× | 3 600 | 1:1800 | 48 s |

### Vergleich im Spiel

`city_view --x1 20|24|30` stellt 1:10, 1:12 oder 1:15 ein. Die Taste `X` schaltet
unterwegs zur nächsten Stufe, das Overlay nennt Verhältnis und Gehtempo. Beides
ist nur für den Vergleich da. Ohne `--x1` gilt 1:15.

5×, 20× und 120× ändern sich dabei nicht. „5×“ ist also mit `--x1 20` das
7,5-Fache von 1× und mit `--x1 24` das 6,25-Fache.

Szene, Weg und Befehle stehen in `docs/compat.md`, „Tempo vergleichen“.

### Vorläufig umgesetzt, Fragen an Peter

1. **Folgt das sichtbare Tempo der Stufe, beim Spieler und bei den Bewohnern?**
   Beantwortet: ja. Peter hat das Tempo so verglichen und gewählt. Bewohner gehen im
   Nenntempo 62,5 mm je Tick, der Spieler auch, und er rennt doppelt so schnell.
   - **Widerspruch in den Quellen, erledigt:** Issue #125 hielt das Tempo in Spielzeit
     fest, der Projektplan wollte alle drei Stufen bei 1,5 m je Echtsekunde
     vergleichen. Beides zusammen ging nur bei 1:12. Der Plan ist angepasst.
   - **Bliebe nur der Spieler bei 1,5 m/s,** überholte er die Bewohner bei 1:10 und
     fiele bei 1:15 zurück.
   - **Blieben alle bei 1,5 m/s,** bräuchte jede Stufe eigene Wegkosten (13,3 oder
     20 Ticks je Meter), mit neuen Tagesabläufen, Snapshots und Hashes.
   - **Anlaufen, Bremsen und Fallen** des Spielers bleiben in Echtzeit (12 m/s²).
     So hat Peter verglichen. Der Bremsweg wächst deshalb mit dem Quadrat des
     Tempos, siehe Vergleich. Stört das Rutschen beim Rennen, gleicht kräftigeres
     Bremsen es aus (18,75 m/s²).
2. **Welcher Wert gilt bei 1×?** Beantwortet: vorerst 1:15, siehe oben.
3. **Vorläufig, Frage an Peter: Werden 5×, 20× und 120× echte Vielfache des neuen
   1×,** oder bleiben sie bei 1:60, 1:240 und 1:1440? Umgesetzt sind Vielfache, sonst
   stimmte „5×“ nicht mehr. Der Zeitraffer läuft damit ein Viertel schneller als
   bisher. Empfehlung: so lassen.
4. **Vorläufig, Frage an Peter: Bleiben `--x1` und `X`?** Vorerst ja, weil die Wahl
   vorläufig ist. Empfehlung: nach dem Blick mit Animationen entfernen, sonst müsste
   jede spätere Abnahme drei Tempi abdecken.
5. **Vorläufig, Frage an Peter: Reichen neue Grenzen in zwei Lauf-Tests,** oder soll
   vorher der Controller besser werden? Umgesetzt sind die Grenzen, siehe Folgen
   („Spitze Ecke“ und „Rampe unter einer Decke“). Beides war bei 1,5 und 3,0 m/s schon
   so. Empfehlung: Grenzen annehmen, den Controller in einem eigenen Issue verbessern.
6. **Vorläufig, Frage an Peter:** Untätige gehen nach einem Abbruch spätestens nach
   48 Ticks heim. Das waren die festgelegten 2 s, jetzt sind es 1,6 s (Notiz 0042,
   Frage 1).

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
  1,25-Fache, gerechnet also 1,94, 2,19 und 2,55 m/s.
- **Begehbarkeit im anderen Tempo** (gemessen vor der Entscheidung mit
  `mini_stufen_x1`; gleiche Grenzen wie die Lauf-Tests aus 0041: 7 Treppen, 60
  Öffnungen gerade und 30° schräg, Rundgang durch alle 75 Orte). Seit 1:15 gilt,
  prüft die CI dieses Tempo und `mini_stufen_x1` 1:10 und 1:12, ohne Verstoß:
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
    - **Schwelle im Test:** Rennend gilt bei 1:15 im Rundgang seitdem 0,2 m, damit
      bleibt kein Verstoß. Das Ergebnis hängt an dieser Wahl: 0,15 m ergibt 21 Verstöße,
      0,25 m keinen, 0,3 m 6 (beim Gehen kurz ohne Boden, höchstens 18 mm tief).
    - **Kosten von 1:15:** Auch der Spieler lenkt und bremst rennend träger als bei
      1:12. Das kommt vom Tempo, nicht von der schnelleren Uhr. Peter hat mit
      diesem Bremsen verglichen.
- **Aufnahmen** mit `--x1 20` und `30` und Wechseln per `X` unterwegs ergeben beim
  Nachspielen dieselben Hashes (Test `aufnahme_mit_x1_replay`).

**Urteil von Peter (2026-12-23):** „1.875 würd ich erstmal nehmen.“

## Alternativen

- **Sichtbar feste 1,5 m/s bei anderem Zeitfaktor:** siehe Frage 1.
- **Spieler schneller als die Bewohner:** Seine Wege kosteten weniger Spielzeit
  als ihre, und nebenher gehen könnte man nicht.
- **Freie Wahl im Menü:** Rechenbudget je Frame und später die Animationen hängen
  am Wert.
- **Die Stufe ins Protokoll aufnehmen:** Beim Nachspielen zählen nur Ticks.

## Folgen

- `TimeScale` in `city_core::intent`, das Tempo in `WalkConfig` und die Texte mit
  Echtzeiten gelten jetzt für 1:15. Schwellen in Ticks und die Simulation bleiben,
  wie sie sind.
- **Alte Messwerte** in den Notizen 0037 bis 0042 sind bei 1:12 gemessen und dort so
  gekennzeichnet. Sie sind nicht umgerechnet.
- **Lauf-Tests in der leeren Testwelt:** Zwei alte Tests sahen nur einen günstigen
  Schritt an. Beim neuen Tempo fielen sie durch; mit dem alten Tempo fallen sie auch
  durch, sobald man andere Schritte prüft. Sie prüfen jetzt viele Schritte
  nacheinander. Der Controller ist unverändert.
  - **Spitze Ecke** (`ecke_v`): Wer in eine Ecke drückt und umkehrt, verliert bei 90°
    höchstens 0,5, bei 60° 2,5 und bei 40° 5,5 Schritte (0,09 s), bei jedem Tempo gleich
    viel. Erlaubt sind 1, 2,7 und 6. Umgerechnet erlaubte der alte Test 4,5 Schritte
    gehend und 2,7 rennend. Für 40° ist die neue Grenze also lockerer. Die alte riss
    dort auch bei 1,5 und 3,0 m/s, in 23 und 73 von je 160 Versuchen.
  - **Rampe unter einer Decke** (`rampe_unter_decke`): Wer dagegen drückt, dessen Fuß
    springt in einzelnen Schritten und gleich zurück, gemessen bis zu 8,5 mm, bei 1,5
    und 3,0 m/s bis zu 11,2 mm. Gerade gegen die Decke kommt das gehend mit 1,875 m/s
    öfter vor als mit 1,5 (534 statt 8 von 20 480 Schritten), bei 3,0 m/s waren es 229.
    Erlaubt sind 10 mm in höchstens jedem zwanzigsten Schritt; die Ruhelage dazwischen
    darf in 6 s nur 0,1 mm wandern. Der alte Test verlangte 1 mm, aber nur in einem
    einzigen Schritt. Rennend bei 60° fehlen quer 1,8 % des Wegs (bei 3,0 m/s 1,4 %),
    erlaubt sind dort 2 % statt 0,02 m.
- **Rechenzeit:** Jede Stufe rechnet je Echtsekunde 25 % mehr Ticks. Die Bildrate ist
  noch mit 24 Ticks gemessen, eine neue Messung steht aus.
- **Spielzeit:** Eine Woche dauert 11,2 Echtstunden, das erste Haus 45 bis 67.
- **Grenze des Vergleichs:** Man sieht Kapseln ohne Schritte. Mit Animationen (M4)
  kann dasselbe Tempo anders wirken. Darum bleibt die Wahl vorläufig.
