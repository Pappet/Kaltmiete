# 0081 – Pfand sammeln als Spieler: Griffe, Lager zu Hause, Autopilot

- **Status:** vorgeschlagen, achtzehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 4 (M4, Aufgabe 4.15 Teil A, Issue #177)
- **Ergänzt:** 0046 (Gegenstände und Pfand), 0050 (Der Spieler als Agent), 0058 (Autopilot)
- **Bezug:** 0051 (Speicherstand), 0063 (Stelle), 0065 (Testspieler), 0066 (Kisten sofort)

## Kontext

Der Vertrag für Gegenstände (Notiz 0046) gilt für Bewohner und Spieler, aber der Spieler konnte
ihn nicht nutzen: Seine Wahl nennt immer ein Objekt. Mülleimer und Pfandautomat gingen schon.
Kriterium 7 verlangt, dass der Autopilot einen Tag lang sammelt, neben einem Flaschensammler.

**Stand:** Teil A, die Regeln. Hinweise am Fadenkreuz, Tasten, der gehaltene Gegenstand und die
Taschenliste kommen mit Teil B. Bis dahin sendet die Ansicht kein `UseItem`.

## Entscheidung

### Griffe von Hand (`city_sim::player::hands`)

- **`Intent::UseItem { item, action }`** mit `PickUp`, `PutDown`, `Discard`, `Stow`, `PutInto` und
  `Consume`. Er schaltet den Autopilot aus wie jede Wahl. Im Protokoll steht
  `"item":{"id":12,"do":{"put_down":[x,y,z,yaw]}}`.
- Geprüft wird mit demselben Plan wie bei Bewohnern (`item_actions`): Tasche 6 und zwei Hände,
  Eigentum, Obergrenzen, Reservierungen und Ansprüche, Unbezahltes nur umlagern. In einer fremden
  Wohnung oder nach Ladenschluss beginnt er auch hier nichts, umlagern geht überall.
- **Reichweite** 2 m, waagerecht vom Fuß: zum Gegenstand, zur Ablagestelle und zur Grundfläche des
  Behälters. Ohne Pose reicht er nirgends hin.
- **Sofort:** Alles außer `Consume` wirkt in dem Tick, in dem der Intent ankommt, ohne laufende Interaktion. Verbrauchen
  dauert wie bei Bewohnern.
- **Antwort:** `ItemUsed` oder `ItemRejected` mit dem Grund. Eine Absage ändert nichts.
- **Dieselbe Flasche:** Der Spieler ist nach den Bewohnern am Zug. Beginnt ein Sammler im selben Tick
  seine Suche, ist sie schon seine. War der Spieler einen Tick früher, hat er sie.
- **Auszahlung:** Nach `deposit.return` nennt `DepositPaid` den Betrag; die Ansicht schreibt ihn in
  die Bildmitte. In der Kasse und im Tagesrückblick stand er schon. Im Postfach steht er nicht.
- Werkzeug und Ersatzteile aus dem Kiosk darf er jetzt nehmen (Merkposten aus #201).

### Ablagepose (`city_sim::goods::ground`, bis Notiz 0092 unter `player`)

Aus #127 braucht Teil A nur das Versetzen ungültiger Posen, und nur für den Spieler. Alles andere aus
#127 (Props, Ablegen der Bewohner in LOD 0) bleibt dort offen.

- Gesperrt sind Möbel und Treppen mit 10 cm Abstand und Türöffnungen 30 cm vor und hinter der Wand,
  dazu 20 cm Rand am Raum.
- Der Gegenstand kommt an den **nächsten freien Punkt** im Raum des Spielers, höchstens 2 m von ihm.
  Bei Gleichstand gewinnt das kleinere x, dann das kleinere y. Ist nichts frei, gibt es eine Absage.
- Die Flächen kommen aus `city_graybox`, also aus dem Grundriss. Aus der Navigation hinge der
  Verlauf an `--nav grid`. `city_sim` hängt deshalb neu von `city_graybox` ab, die ohne Bevy ist. Gerechnet wird
  nur beim Bevölkern und beim Laden.
- Kulisse (Notiz 0075) zählt nicht: Kein Hash soll von ihr abhängen. Der Gegenstand kann also in einem
  stehenden Stück Kulisse landen.
- Auch was der Autopilot ablegt, rückt so, seit Notiz 0092 auch alles, was Bewohner und Laufkundschaft ablegen.

### Lager zu Hause

Kein neuer Ort und kein Behälter: Leergut liegt lose in der Wohnung und bleibt Eigentum des
Haushalts. Die Stadtreinigung räumt nur öffentliche Räume. Bei einer Räumung kommt es in den
Karton (Notiz 0070). Es gilt die Grenze von 100 Stück je Raum.

### Autopilot (`city_sim::ai::forage`)

| Task | tut | wann |
| --- | --- | --- |
| `deposit.forage` | sucht einen Außenbereich ab, Loses und Mülleimer | Tasche unter Volumen 6, und ein Bereich ist dran |
| `deposit.forage_return` | gibt alles ab | Kiosk offen, und Tasche voll oder kein Bereich dran |
| `deposit.store` | legt ein Stück zu Hause ab | Kiosk zu, und Tasche voll, kein Bereich dran oder er ist zu Hause |
| `deposit.fetch` | steckt ein gelagertes Stück ein | Kiosk offen, und er ist zu Hause oder kein Bereich ist dran |

- Höchstens einer davon ist Kandidat (`forage::due`). Sonst loste die Aktionswahl zwischen ihnen.
  Alle werben mit 25 Punkten „Haushalt“, weniger als Gelegenheitsjobs (45).
- **Wo:** nur Außenbereiche, an denen Laufkundschaft trinkt (`DrinkingSpot`), also nicht auf den drei
  Fahrbahnen. Zuerst der am längsten nicht besuchte.
- **Wann wieder:** Ein Bereich ist erst wieder dran, wenn seit dem Besuch zu fünf vollen Stunden
  Getränke verkauft wurden. Nachts und sonntags entsteht kein Leergut. Nach Ladenschluss reichen
  zwei Stunden: Das ist die Abendrunde, und was sie bringt, lagert er bis zum Morgen.
- **Wer:** nur der Spieler im Autopilot, und nur, wenn ihn kein Betrieb einstellt. Kann er Arbeit
  bekommen, sucht er erst die. Mit Stelle sammelt er in der Freizeit, solange weniger als 100 € in
  der Kasse sind.
- Was zu Hause liegt, bringt er auch weg, wenn er nicht mehr sammelt.

Der Testspieler (Notiz 0065) soll allein von Arbeit leben und darf höchstens 2 € Pfand einnehmen. Sammelte der
Autopilot mit Stelle in jeder freien Stunde, wäre dieser Nachweis hin. Daher die Grenze bei 100 €.

### Kennzahlen und Erwartung

- Je Tag und für den Lauf: `spieler_sammeln_minuten` (alle vier Tasks samt Wegen),
  `spieler_leergut_gefunden`, `_gelagert`, `_abgegeben`, `spieler_pfand_je_stunde_cent` und
  `spieler_leergut_anteil_prozent` (Anteil an allem, was am Automaten ankam).
- Erwartung **„Spieler sammelt Pfand“** (`PlayerForages`): Mindestanteil und Spanne je Stunde.
- Szenario `pfand_spieler.ron`: eine Woche ohne offene Stelle, neben dem Flaschensammler des Viertels.

### Der Flaschensammler wohnt in `mini`

- Die dritte Person in **`a_flat_1`** (auf Seed 1 Irina Schulz) ist `bottle_collector` statt `unemployed`.
  Die Wohnung liegt auf demselben Stockwerk wie die des Spielers. Rolle, Schichten und Runde sind die aus
  Notiz 0046.
- **Warum diese Wohnung:** `a_flat_4` und `c_flat_2` schließt das Issue aus. Von den fünf übrigen mit einer
  arbeitslosen Person halten alle beide Zielbänder. Die Mülleimer sind selten gefüllt; der ganze Weg samt
  Mülleimer an einem einzigen Tag kommt deshalb nicht in jeder Woche vor: mit `a_flat_1` und `a_flat_5`
  auf 47 von 48 Seeds, mit `c_flat_1` auf 44, mit `b_flat_1` und `b_flat_4` auf 13 und 14 von 16. Mit
  `a_flat_1` liegt der Ertrag weiter vom Rand des Bands weg als mit `a_flat_5`.
  Ohne ganzen Tag bleibt mit `a_flat_1` Seed 19. Der Ort ist vorläufig (Frage 17).
- `pfand_7_tage` und `figuren_taetigkeiten` behalten ihren Alleinstehenden in `a_flat_4`, dort setzt der
  Sammler aus `a_flat_1` aus. Beide laufen dadurch wie bisher.
- `mini_14_tage` prüft seinen Ertrag mit (`CollectorIncome`, 20 bis 75 € je Woche).

### Zustand

Kein neuer. Im Hash steht `UseItem` nur als Eingabe seines Ticks. Die Regeln für den Spieler ändern ohne
ihn nichts, der Sammler in `mini` ändert jeden Lauf.

## Messwerte

`pfand_spieler.ron`, sieben Tage, 40 Seeds (die Stellwerte stammen aus den ersten acht):

| | kleinster | Mittel | größter | verlangt |
| --- | --- | --- | --- | --- |
| Anteil des Spielers am abgegebenen Leergut | 45 % | 52 % | 56 % | mindestens 40 % |
| Anteil am neu entstandenen Leergut | 45 % | 51 % | 56 % | – |
| Pfand je Sammelstunde | 1,80 € | 2,19 € | 2,54 € | 1,76 bis 2,65 € |
| Sammelstunden in der Woche | 12 | 14 | 16 | – |
| zu Hause gelagerte Stücke | 4 | 22 | 32 | – |
| Flaschensammler: Pfand in der Woche | 24,65 € | 28,44 € | 36,46 € | – |
| Flaschensammler: Pfand je Stunde | 0,90 € | 1,04 € | 1,35 € | – |

Ohne Spieler bekommt der Flaschensammler 52,46 bis 60,76 € je Woche, im Mittel 56,18 € (`mini_14_tage`,
20 Seeds). Kein Lauf verletzt eine Erwartung.

Maßstab ist der Stundenlohn der Aushilfe: 265 € für 30 Stunden, also 8,83 €; 20 bis 30 % davon sind 1,76 bis
2,65 €. Im Viertel fallen rund 58 € Pfand je Woche an, mehr gibt es für beide zusammen nicht.

Wie die Stellwerte wirken (acht Seeds, Anteil und Pfand je Stunde, Mittel; gemessen mit einem Sammler in
`a_flat_4`):

| Ruhe je Bereich tagsüber / abends | Anteil | je Stunde |
| --- | --- | --- |
| 4 Stunden / wie tagsüber | 53 % | 2,05 € |
| 4 / 2 | 54 % | 1,96 € |
| **5 / 2** | 53 % | 2,23 € |
| 5 / wie tagsüber | 45 % | 2,33 €, aber nichts wird gelagert |
| 6 / 2 | 47 % | 1,99 € |

Ohne den Sammler in `mini` sind die Hashes ohne Spieler unverändert (Seed 1, drei Tage, mit und ohne
`--nav grid`), ebenso die aller Szenarien, die es schon gab,
auch mit Spieler, und ein Spieltag mit 150 Bewohnern rechnet 0,1 % mehr.

**Neue Hashes** mit dem Sammler (Seed 1, `--days 3`, mit und ohne `--nav grid`): `003e6283dad92801`,
`82d94ff7c7ac2e6e`, `17c35e30d4c75f07`. Bisher `8377aa9fafa35870`, `cbf8899abb5f53a9`, `cd020f59900486f4`
(Notiz 0077).

### Was der Sammler an Rechenzeit kostet

`last_300` mit 150 Bewohnern, ein Spieltag, lokal gezählt wie in der CI (Notiz 0072):

| | Instruktionen | Schedule-Läufe | je Lauf |
| --- | --- | --- | --- |
| ohne Sammler | 4,03 Mrd. | 12.093 | 333.000 |
| mit Sammler, zunächst | 4,44 Mrd. (+10 %) | 13.129 | 338.000 |
| mit Sammler, nach drei Verbesserungen | **4,16 Mrd. (+3,3 %)** | 13.129 | 317.000 |

- **Verbesserungen ohne Änderung am Verhalten** (Hashes und sieben Szenarien bitgleich): Zwei Systeme bauten
  ihre ECS-Abfrage in jedem Lauf neu auf und gingen dabei alle Archetypen durch. Die Suche nach dem am
  längsten nicht besuchten Bereich rechnete die Wege zu allen elf Bereichen und schlug für jedes Objekt im
  Viertel den Typ nach. Auch ohne Sammler spart das 5 %.
- **Was bleibt, ist Arbeit:** Die Sammlerin beginnt 75 Tasks am Tag (52 Suchen, 7 Rückgaben), die übrigen 29
  im Mittel 19. Sie wechselt 174 statt 78 Mal den Ort. Das sind 9 % mehr Tasks im Viertel, 8,6 % mehr
  Schedule-Läufe und 9 % mehr Instruktionen als jetzt ohne sie.
- Der Sollwert der CI bleibt.

## Alternativen

- **Jeder Griff als Interaktion mit Dauer:** wie bei Bewohnern 2 bis 5 Spielsekunden. Verworfen: Die
  Ablagepose müsste dann in den Zustand, und der Griff fühlte sich träge an.
- **Alles auf einmal ablegen und einstecken:** ein eigener Effekt für die ganze Tasche. Verworfen:
  Vertrag, Reservierung und Ablagepose gelten einzelnen Stücken, und es dauert ohnehin nur Sekunden.
- **Ruhezeit in Stunden der Uhr:** gemessen. Nachts und sonntags lief er leere Bereiche ab und kam auf
  1,30 bis 1,84 € je Stunde.
- **Alle elf Außenbereiche wie der Flaschensammler:** gemessen, 1,30 bis 1,64 € je Stunde.
- **Kiste für Leergut in der Wohnung:** sinnvoll, sobald jemand so viel lagert, dass es stört.

## Folgen

- Jeder Autopilot ohne Aussicht auf Arbeit sammelt jetzt. `no_foraging` im Szenario schaltet es ab.
- Nach einer Räumung wäre er mit Pfand nach 12 bis 14 statt 19 bis 21 Tagen zurück (Seeds 1 und 2, gemessen ohne
  Sammler in `mini`), dann aber im selben
  Lauf wieder im Rückstand. Kriterium 8 soll zeigen, dass Tafel und Jobs reichen; `raeumung_spieler` läuft
  deshalb mit `no_foraging` und bleibt, wie es war.
- Ohne Stelle und ohne Gelegenheitsjobs reichte die Sozialleistung nicht für die zweite Miete. Mit Pfand reicht
  sie. Die Gegenprobe des Testspielers läuft deshalb auch ohne Sammeln.
- „Entscheidet wie ein Bewohner“ (Notiz 0058) hat damit eine zweite gewollte Ausnahme neben der Arbeitssuche. Der
  Zwillingstest vergleicht ohne Sammeln.
- Werkzeug, das der Spieler bezahlt hat, wird er in der Ansicht erst mit Teil B wieder los.
- **Die Straßen sind fast leer.** In `mini_7_tage` lagen ohne Sammler 50 bis 188 Flaschen herum, jetzt sind
  es um Mitternacht 4 bis 8. Die Stadtreinigung findet kein Leergut mehr, das alt genug ist.
- **Tagesabläufe** (Snapshots, Seed 1): Bis Montag 08:00 tun alle anderen genau dasselbe. Irina sammelt dann,
  statt um 08:11 beim Bäcker zu frühstücken. Der Bäcker muss dort nicht kassieren und plant anders weiter.
  Dadurch ändern sich bei ihm beide Tage und beim Pendler und beim Rentner ein paar Zeilen am Dienstag. Regeln für sie sind
  nicht geändert.
- **Vorlagen und Serien:** `kasse_mit_schlange` beginnt am selben Samstag um 07:48:50 statt 07:51:50. In
  `kasse.txt` zahlt die Kundin um 08:34:08.
- **Ansicht:** Bei 5× steht jemand nach einem kurzen Halt jetzt mindestens 1/30 Echtsekunde. Vorher konnte
  er für zwei, drei Bilder zucken, wenn ihn beim Ankommen gleich wieder jemand wegrief.
- **Tonnen in den Höfen** (Notiz 0075) sind Kulisse. Sammler und Autopilot suchen nur in echten Mülleimern,
  das Fadenkreuz bietet an den Tonnen nichts an. Die graue sieht aus wie ein Mülleimer der Straße; ob das
  stört, zeigt Teil B.
- Der Spieler nimmt dem Flaschensammler die Hälfte weg. Das beantwortet Frage 34 in Notiz 0046.

## Vorläufig, Fragen an Peter

1. **Alle Griffe sofort,** auch Ablegen und Umlagern? Empfehlung: ja, wie bei den Kisten.
2. **Reichweite 2 m waagerecht vom Fuß?** Das Fadenkreuz reicht 2 m vom Auge, am Boden also nur gut
   einen Meter. Empfehlung: so lassen, die Ansicht bleibt die engere Grenze.
3. **Abstände beim Ablegen** (Möbel 10 cm, Tür 30 cm, Rand 20 cm), Kulisse ausgenommen? Empfehlung: so
   lassen und in Teil B ansehen.
4. **Auszahlung nur in der Bildmitte,** nicht im Postfach? Empfehlung: ja, sonst läuft es voll.
5. **In fremden Wohnungen** weder aufheben noch ablegen? Empfehlung: so lassen.
6. **Werkzeug und Ersatzteile** schon kaufbar, obwohl man sie noch nicht gebrauchen kann? Empfehlung: ja.
7. **Leergut lose auf dem Boden** der Wohnung statt in einer Kiste? Empfehlung: so lassen.
8. **Erst Arbeit suchen, dann sammeln?** Empfehlung: ja.
9. **Mit Stelle nur unter 100 € sammeln?** Empfehlung: ja, siehe Testspieler.
10. **Keine Fahrbahnen:** Er weiß, wo getrunken wird. Empfehlung: ja, ein Spieler sieht das auch.
11. **Fünf Stunden Ruhe je Bereich, abends zwei?** Empfehlung: ja, das trifft Anteil und Ertrag.
12. **Abgeben oder lagern ab Volumen 6,** also mit voller Tasche? Empfehlung: ja.
13. **Auch sonntags nicht,** weil nichts Neues liegt? Empfehlung: ja.
14. **Anteil am abgegebenen Leergut** statt am neu entstandenen? Beides liegt höchstens zwei Punkte
    auseinander. Empfehlung: so lassen.
15. **Eigenes Flaschenpfand zählt zum Ertrag** je Stunde, wie beim Flaschensammler. Empfehlung: so lassen.
16. **Der Flaschensammler behält Schichten und Runde** und verdient neben einem sammelnden Spieler
    noch rund halb so viel. Empfehlung: so lassen.
17. **Der Flaschensammler wohnt in `a_flat_1`,** nebenan? Empfehlung: ja, man begegnet ihm.
18. **Dürfen die Straßen so sauber sein?** Wer zu Fuß sammelt, findet selten mehr als ein paar Flaschen.
    Empfehlung: mit Teil B im Spiel ansehen; eine kürzere Runde ließe mehr liegen.
