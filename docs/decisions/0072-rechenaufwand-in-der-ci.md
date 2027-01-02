# 0072 – Die CI prüft den Rechenaufwand der Simulation

- **Status:** vorgeschlagen (Issue #262)
- **Datum:** 2026-12-31
- **Phase:** 3

## Kontext

Der Projektplan verlangte: Werden die Benchmarks um mehr als 10 % schlechter, wird die CI rot. Das
gab es nie. So fiel nicht auf, dass die Simulation mit den Bevy-Features des Spiels ein Vielfaches
der Zeit brauchte (behoben in #249).

Die Laufzeit taugt nicht als Maß: Gleiche Läufe streuen um bis zu 60 % (`docs/perf/m2.md`). Die
Prüfung darf höchstens zwei Minuten kosten und nicht flackern.

## Messung

Ein Spieltag, `last_300.ron` mit 5 Vierteln (150 Bewohner), Profil `ci`, gezählt mit cachegrind.
Rund 4 Milliarden Instruktionen.

| Was sich ändert | Änderung der Zahl |
| --- | --- |
| Gleiches Programm noch einmal | unter 0,001 % |
| Lauf auf zwei Runnern der CI | unter 0,001 % |
| glibc 2.43 (Runner) statt 2.39 | −5,1 % |
| Prozessor ohne AVX (glibc wählt andere Routinen) | −1,0 % |
| Rust 1.97.1 / 1.101.0 statt 1.100.1 | +1,5 % / −0,9 % |
| Anderer Seed (2 und 3) | −1,3 % / −1,4 % |
| Zehn Schritte zwischen elf Ständen von #222 bis #250 | neun Mal höchstens 3,5 %, einmal +15 % |

Die +15 % kamen mit #250 (Freizeit der Untätigen): 26 % mehr Schedule-Läufe, weil mehr passiert.
Das ist gewollte Mehrarbeit, kein Rückfall. Von #222 bis #248 waren es zusammen 3,6 %.

**Der größte Einfluss von außen ist die glibc.** Der Runner (Ubuntu 26.04) zählt 5 % weniger als
ein Rechner mit Ubuntu 24.04. Dasselbe Programm mit der glibc des Runners kommt lokal bis auf
0,05 % auf den Wert der CI. Der Sollwert stammt deshalb aus der CI: 3.734.923.905.

Mit nur 30 Bewohnern streuen die Seeds um rund ±2 %. 300 Bewohner dauern doppelt so lange wie 150.

**Der Rückfall aus #249**, nachgestellt ohne `SingleThreadedExecutor`, mit den Features von
`city_view`:

| | heute | mit Rückfall |
| --- | --- | --- |
| Zeit je Spieltag, 30 / 300 Bewohner | 0,13–0,22 s / 1,8–2,0 s | 0,66–0,73 s / 6,5–6,6 s |
| Instruktionen (30 Bewohner) | 783 Mio. | 1.009 Mio. (+29 %) |
| Threads | 1 | 5 |
| Freiwillige Kontextwechsel, 300 Bewohner | 1 | rund 195.000 |

Mit den Features von `city_headless` allein tritt er nicht auf, die Instruktionszahl dort sieht
ihn also nicht.

## Entscheidung

Vorläufig, zwei Prüfungen:

1. **Instruktionen gegen einen Sollwert.** `scripts/check-instructions.sh` zählt mit cachegrind
   einen Spieltag und vergleicht mit `scripts/instructions.txt`. **Mehr als 10 % darüber ist rot.**
   Das liegt über den 5 % einer anderen glibc und weit über den 1 bis 2 % aus Prozessor,
   Compiler und Seed. Der Schritt läuft im Job „Szenarien und Gates“, nimmt das dort
   ohnehin gebaute Programm und dauert mit Installation von Valgrind 34 bis 37 s.
2. **Keine Threads.** `crates/city_sim/tests/ein_thread.rs` rechnet einen Spieltag und verlangt,
   dass der Prozess danach nicht mehr Threads hat als vorher. Aussagekräftig ist das im Job
   „Workspace“, wo Cargo die Features des Spiels einschaltet. Das ersetzt die im Issue
   vorgeschlagene Zeitgrenze: Die Zahl der Threads ist exakt und kann nicht flackern.

### Pflege des Sollwerts

- **Gewollte Mehrarbeit:** Der Pull Request trägt die Zahl aus dem Log der CI in
  `scripts/instructions.txt` ein und begründet sie. Lokal gezählte Werte taugen dafür nicht
  (andere glibc), wohl aber für einen Vergleich vorher gegen nachher.
- **Unter 10 % ist nichts zu tun.** Der Sollwert bleibt stehen, auch wenn er nicht mehr genau
  stimmt. So summieren sich viele kleine Schritte, bis einer die Grenze reißt. Dieser Pull Request
  zahlt dann für die davor; das ist der Preis dafür, dass schleichendes Wachstum auffällt.
- **Mehr als 10 % darunter:** nur ein Hinweis, den Sollwert zu senken.
- Das Log nennt auch die Schedule-Läufe. Steigen sie mit, passiert mehr in der Welt. Steigen
  nur die Instruktionen je Lauf, ist der Code teurer geworden.

## Alternativen

- **`perf stat`:** zählt ohne Bremse, braucht aber die Zähler der CPU. Virtuelle Maschinen geben
  sie oft nicht frei. Auf den Runnern nicht geprüft, weil cachegrind schnell genug ist.
- **callgrind:** gleiche Zahl, gleiche Dauer. Den Aufrufgraphen braucht die Prüfung nicht.
- **Zeit messen, mit Faktor 3:** Der Rückfall lag bei 300 Bewohnern beim 3,2- bis 3,7-Fachen,
  zu nah an der Grenze.
- **Mit dem Stand von `main` vergleichen statt mit einem Sollwert:** bräuchte einen zweiten Build
  von mehreren Minuten und sähe schleichendes Wachstum nie.
- **Instruktionen auch mit den Features von `city_view`:** bräuchte einen weiteren Build.

## Folgen

- Nicht erfasst ist, was nur Zeit kostet, ohne Instruktionen oder Threads: schlechtere
  Cache-Nutzung, Warten auf Sperren oder Dateien.
- Ebenfalls nicht erfasst: teurerer Code, der nur mit den Features des Spiels mitläuft, die
  Ansicht selbst, LOD 0 mit Navigation und einzelne teure Ticks.
- Eine neue Rust-Version kann die Zahl um ein bis zwei Prozent verschieben, ein neues Image der
  Runner (`ubuntu-latest`) um rund fünf. Das Log nennt die glibc. Springt die Zahl ohne Änderung
  am Code, den Sollwert in einem eigenen Pull Request nachziehen.

## Fragen an Peter

Alles vorläufig, die Empfehlung ist jeweils gebaut:

1. **Grenze bei 10 %?** Empfehlung: ja, wie bisher im Projektplan. Von den zehn gemessenen Schritten
   hätte sie einen gemeldet.
2. **Rot statt nur Warnung?** Empfehlung: rot. Eine Warnung in einer grünen CI liest niemand.
3. **Sollwert von Hand nachziehen,** mit Begründung im Pull Request? Empfehlung: ja. Automatisch
   nachgezogen würde er nichts mehr melden.
4. **Ein Spieltag mit 150 Bewohnern?** Empfehlung: ja. 300 dauern doppelt so lange.
5. **Thread-Prüfung statt Zeitgrenze?** Empfehlung: ja.

## Nachtrag: Dreiecke der Kulisse (Issue #371, 2027-01-02)

Am 2027-01-01 wuchs die Kulisse über mehrere Pull Requests von 89.394 auf 731.368 Dreiecke. Die CI
meldete nichts, denn für `city_view` prüft sie keine Kosten.

**Vorläufig:** Der Test `crates/city_graybox/tests/kulisse_dreiecke.rs` zählt die Dreiecke der
aufgestellten Kulisse je Haus und draußen und vergleicht mit `kulisse_dreiecke.txt` daneben. **Mehr
als 10 % über dem Sollwert ist rot**, ebenso ein Haus ohne Sollwert. Die 10 % sind der Vorschlag aus
dem Issue. Die Zahl je Prop steht als Feld `triangles` in `content/decor/props.ron`, geschrieben von
`scripts/measure-props.py`. Der Test braucht deshalb weder Modelle noch Grafikkarte.

Gegenprobe mit den alten Ständen, die Summen sind die aus dem Issue:

| Stand | Sollwert von | Ergebnis |
| --- | --- | --- |
| #304 (89.394) | #304 | grün |
| #308 (214.722) | #304 | rot: draußen 125.328, dort stand vorher nichts |
| #305 (434.196 mit #308) | #308 | rot: Haus A von 6.300 auf 94.472, Haus B von 24.432 auf 122.034, Haus C neu |

- **Nachziehen** wie beim Rechenaufwand: von Hand und mit Begründung im Pull Request. Hier taugt der
  lokale Wert, die Zahl hängt nicht von der Maschine ab. Die Meldung des Tests nennt alle Werte.
- **Nicht gezählt:** Möbel, Figuren, die fahrende Tram und die groben Formen für die Schatten.
- **Nicht gesehen** wird, was ein Bildpunkt kostet, etwa das Schichtmaterial. Dafür braucht es
  weiter `--messen`.
- **Der Katalog muss stimmen.** Die CI baut keine Modelle. Wer eines ändert und
  `measure-props.py` nicht laufen lässt, ändert auch die Zahl nicht.
