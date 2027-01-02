# 0048 – Balancing-Profil und Jahreslauf über 56 Tage

- **Status:** vorgeschlagen, elf Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-25
- **Phase:** 2 (M2, Aufgabe 2.12)
- **Bezug:** Issue #58, 0007 (Aktionswahl), 0019 (Geld), 0024 (Warteschlangen),
  0027 (Haushaltsaufgaben), 0028 (Mängel und Handwerker), 0031 (Miete), 0045
  (Status-Effekte), 0046 (Pfand), 0047 (Zufriedenheit), 0053 (Dringendes vor der
  Schicht); Projektplan, „Balancing-Ziele (Startwerte)“

## Kontext

Viele Gewichte der Aktionswahl standen als Konstanten im Code. Wer am Balancing
drehen wollte, musste neu bauen, und einen falschen Wert bemerkte niemand. Außerdem
lief kein Szenario länger als 14 Tage: Ob die Wirtschaft über Wochen stabil bleibt,
war nicht geprüft. Der Projektplan verlangt Jahresläufe in CI „mit Bändern für
Geldmenge und Preisniveau“ und nennt als Warnzeichen eine Drift der Geldmenge über
10 %. Ein Spieljahr sind 56 Tage.

## Entscheidung

### Was in `balance.ron` steht

In RON steht ein Wert, wenn er das Verhalten **graduell** ändert und jemand ihn beim
Balancing drehen würde. Neu dort: der Abschnitt `decision` (Aktionswahl), Vorlauf und
Grunddringlichkeit in `household`, drei Anteile der Geduld in `queues`. Alle Werte sind
unverändert umgezogen, die Tages-Hashes blieben gleich.

- Die Einheit steht am Feldnamen oder im Kommentar.
- Jede Zahl hat einen Bereich, ein Test setzt jede einmal auf plus und minus eine Milliarde.
  Beim Laden und mit `--validate` nennt die Meldung Pfad, Wert und erlaubten Bereich. Die
  Obergrenzen liegen weit über den Startwerten, sie fangen Tippfehler. Ein unbekannter
  Feldname ist ein Fehler, sonst wirkte ein Tippfehler still nicht.
- Die Regeln stehen nicht im Zustands-Hash. Die Prüfsumme des Contents ändert sich mit
  jedem Byte, auch in Kommentaren.

### Was im Code bleibt

| Konstante | Grund |
| --- | --- |
| `DUTY_LEAD_TICKS` | steckt in `WAKE_BUFFER_TICKS` (65 = 5 + 60 Minuten). Allein gedreht, verschöbe es die Stunde vor dem Aufbruch und liefe ab 66 Minuten unter null |
| `PLAN_BONUS_BEDTIME`, `MIN_ALARM_WINDOW_TICKS`, `WAKE_BUFFER_TICKS` | Schlafverhalten, zurückgestellt (#159) |
| Streuungen und Blockzeiten in `day_plan.rs` | reine Funktion aus Seed, Person, Tag und Rolle mit vielen Aufrufern, nah am Schlaf. Die Schichten stehen schon in `roles.ron` |
| `NIGHT_HYGIENE_FLOOR` | muss gleich `wake_below` von `bed.sleep` sein (Test) |
| `TOP_CANDIDATES` | an die Länge des Entscheidungsprotokolls gebunden, der Monitor zeigt genau diese Liste |
| `PRE_SHIFT_NEEDS`, `SICK_TAGS` | Listen, keine Zahlen |
| `PRE_SHIFT_RECHECK_TICKS`, `WAIT_POLL_TICKS`, `IDLE_MINUTES`, `GRID_MINUTES` | Takt des Ereignissprungs |
| `ABORT_PENALTY` | Sperre, kein Gewicht. Ihre Dauer steht in RON (`abort_cooldown_minutes`) |
| `SHOP_CLOSING_PRIORITY`, `URGENT_DEFECT_PRIORITY` | nur Anzeige bzw. ohne Empfänger. Ein Regler ohne Wirkung täuscht |
| Faktoren in `Personality::need_weight` | Formel, gehört zur Bewohner-Generierung |
| `PAYDAY_OFFSET_TICKS`, Stadtreinigung, Takte um 04:00 und 23:00 | Kalender und Haltepunkte |
| `SICK_NOTE_LEAD_TICKS` | im Code an die Rollen gebunden |
| `KEEP_DAYS`, `WINDOW_DAYS`, `ADVANCE_HORIZON_DAYS`, `IDLE_SECONDS`, `MAX_WORK_END_MINUTE` | Aufbewahrung, Kalender, Technik |
| Halbierungen in `craft.rs` und `household.rs` | Schätzregel, kein eigener Wert |
| `RESERVATION_TOLERANCE`, Kapazitäten der Protokolle, LOD-Radien, Gehtempo | Technik und Darstellung (Notiz 0038) |

### Zwei Jahresläufe in CI

- **`mini_56_tage`:** das Viertel, wie es ausgeliefert wird.
- **`mini_56_tage_gebraucht`:** Heizungen, Hähne, Herde und Betten sind verschieden stark
  abgenutzt, einmal gewürfelt und seitdem fest. Mit neuer Einrichtung fällt in 56 Tagen
  kaum etwas aus, der Lauf wäre für Reparatur und Erkältung blind.

Beide laufen in CI auf Seed 1, mit Determinismus-Prüfung.

### Band auf das Wachstum je Woche

Die neue Erwartung `Band` hält eine Kennzahl zwischen `min` und `max`. Für das Geld ist
das **der Zuwachs der Geldmenge von Zahltag zu Zahltag**, nicht die Drift in Prozent:

- Die Geldmenge wächst in 56 Tagen um rund 116 %. ±10 % sind ohne eine Geldsenke nicht
  zu erreichen, und die Senke kommt mit M5.
- Ein Prozentwert hängt am Startbestand. Dieselbe Reihe ergibt 116 % mit und 119 % ohne
  die Kautionskonten (13 × 288 €) im Startbestand. Der Wochenwert hängt daran nicht.
- Er ist sehr gleichmäßig und reagiert schnell. Zieht ein Haushalt aus, wächst die
  Geldmenge in dieser Woche nur um 7.700 bis 8.300 €, danach um rund 11.000 €.

**Regel für die Grenzen:** kleinster und größter Wochenwert über 72 Seeds, dazu je 2 % des
Medians, nach außen auf 50 € gerundet, je Szenario ein eigenes Band.

| Szenario | gemessen (kleinster / mittlerer / größter) | Band |
| --- | --- | --- |
| `mini_56_tage` | 12.107 / 12.140 / 12.170 € | 11.850 bis 12.450 € |
| `mini_56_tage_gebraucht` | 11.071 / 11.932 / 12.159 € | 10.800 bis 12.400 € |

Dazu in beiden: keine Räumung, kein Auszug eines Mieters, kein Betrieb länger als sieben
Tage in Folge im Minus.

**Neu kalibrieren**, wenn sich ein Geldstrom mit Absicht ändert (Löhne, Miete, Preise,
Laufkundschaft, Reparaturen) oder wenn neuer Content die Zufallsfolge verschiebt:

1. Beide Szenarien auf den Seeds 1 bis 72 laufen lassen, je Seed eine Datei:
   `city_headless --scenario scenarios/mini_56_tage.ron --seed N --report json > N.json`
2. Wochenwerte in Cent lesen: `jq '.days[].money.week_growth // empty' N.json`
3. Die Änderung aus den Geldströmen erklären (`money.inflows` und `money.outflows`). Ist
   sie nicht gewollt, ist sie ein Fehler, und das Band bleibt.
4. Grenzen nach der Regel ausrechnen, in beide Szenarien und in die Tabelle oben eintragen.

Ein rotes Band ist kein Grund, es zu weiten, solange Schritt 3 offen ist.

## Messung

72 Seeds je Szenario, 56 Tage:

| | neu | gebraucht |
| --- | --- | --- |
| rote Seeds | 1 (4, „Neues Leergut“) | 2 (23 und 28, Hunger) |
| Räumungen, Kündigungen, Auszüge | 0 | 0 |
| verspätete Mieten, Mietminderungen | 0 | 0 |
| Betriebstage im Minus | 0 | 0 |
| behobene Mängel je Lauf | 0 bis 1 | 15 bis 23, Median 18,5 |
| längste Reaktion je Lauf | bis 3 h | 26 bis 53 h |
| kleinster Kassenstand eines Haushalts | 348 bis 393 € | 348 bis 393 € |
| Erkältungen / ausgefallene Schichten, zusammen | 0 / 0 | 315 / 110 |
| neues Leergut je Werktag | 38 bis 72 | 39 bis 75 |

**Woher das Wachstum kommt** (neu, Seed 1, Tag 9 bis 50, Euro je Woche):

| Zufluss | | Abfluss | |
| --- | ---: | --- | ---: |
| Löhne von außen (Pendler, Handwerker) | 7.640 | Großhandel | 1.229 |
| Laufkundschaft | 3.336 | Nebenkosten | 312 |
| Renten | 2.240 | Pfand | 63 |
| Wohnkostenanteil | 316 | | |
| Sozialleistung | 150 | | |
| Pfand | 60 | | |

Zusammen 12.139 €. Davon bleiben 9.172 € bei den Haushalten, 1.872 € bei den Eigentümern und
1.094 € in den Betrieben. Die Vorstudie kam auf 11.887 €. Der Unterschied: Laufkundschaft
+456 € (Getränke am Kiosk, #79), Großhandel −205 €, Wohnkostenanteil minus Nebenkosten
+4 €, Pfand −3 €. Löhne und Renten sind gleich. Mit gebrauchter Einrichtung gehen
Reparaturen ab, auf Seed 1 rund 163 € je Woche.

### Balancing-Ziele

| Ziel | Stand |
| --- | --- |
| Wochenmiete der Startwohnung ≈ zwei Arbeitstage Aushilfslohn | **nicht prüfbar**, in M2 gibt es keine Aushilfe (siehe unten) |
| Miete aus eigenem Einkommen | 11 von 13 Haushalten, zwei bekommen Wohnkostenanteil |
| Niemand rutscht ab | je Szenario alle 6.552 Mieten pünktlich |
| Betriebe tragen sich | nie unter dem Startguthaben von 5.000 € |
| Aufstieg, Hauskauf, Kredit | in M2 noch nicht vorhanden, nicht gemessen |

- **Startwohnung** `a_flat_2`, 71 m²: 106,50 € kalt, 124,25 € mit Nebenkosten. Dazu passt
  ein Tageslohn von rund 62 €. Zum Vergleich: Pendler 128 €, Verkäufer 87 € je Arbeitstag.
- **Wohnkostenanteil:** `a_flat_4` (arbeitslos) bekommt die vollen 168 €, der Haushalt aus
  Rentner und Arbeitslosem 148 €.
- **Kleinster Kassenstand:** in allen Läufen an Tag 6, kurz vor dem ersten Zahltag.
- **Betriebe am Ende**, Median: Bäckerei 8.117 €, Kiosk 12.787 €.

Haushalte sparen ungebremst: Der mittlere Kassenstand liegt am Ende bei 6.684 €, der
kleinste bei 1.122 € (Mediane über 72 Seeds).

### Rote Seeds

Seed 23 (Tag 36) und Seed 28 (Tag 54) verletzen „kritische Bedürfnisse“: Der Hunger des
Handwerkers liegt länger als 120 Minuten unter 10. Beide haben **eine Ursache: In der
Werkstatt gibt es nichts zu essen.** `craft_shop` hat keinen Personaltisch. Die Bereitschaft
hält den Hunger nur, Wege und Reparaturen senken ihn, und auswärts essen kostet im harten
Arbeitsblock 60 Punkte. Seed 23 hat vier Aufträge hintereinander, Seed 28 zwei Morgen ohne
Frühstück, weil ein Mitbewohner kochte. Der an Tag 36 ausgefallene Herd steht in `a_flat_1`;
das Muster aus #111 ist es also nicht.

In 4.032 Tagen des Handwerkers sind das die einzigen unter 10. Die Erwartung bleibt, wie sie
ist, behoben wird der Fehler in einem eigenen Issue. CI läuft auf Seed 1 und ist grün.

*Nachtrag (2026-12-26):* Mit dem Vorrang für kritischen Durst (Notiz 0022, #203) ist Seed 23
grün, weil der Lauf anders verläuft. Seed 28 bleibt rot, neu ist Seed 49 (Reparatur nach 74 statt
höchstens 72 h). Die Ursache in der Werkstatt besteht weiter.

### Leergut (Notiz 0046, Frage 23)

`mini_56_tage`, je 24 Seeds:

| `return_empties_from` | Seeds mit eigenem Gang | Gänge | behaltene Stücke | Zeit in der Tasche, Median | mindestens ein Tag |
| --- | --- | ---: | ---: | --- | --- |
| 1 | 24 | 1.263 | 1.274 | 2 min | 0 von 1.274 |
| 2 | 24 | 351 | 1.237 | 19 min | 357 von 1.153 |
| **3** (heute) | 2 | 4 | 1.289 | 3,5 h | 461 von 1.170 |

Median und letzte Spalte zählen nur zurückgegebene Stücke. Gesucht war ein Wert mit eigenem
Gang in den meisten Seeds **und** mindestens einem Tag in der Tasche. Keiner liefert beides, also
bleibt die 3.

## Alternativen

- **±10 % Drift der Geldmenge** (Projektplan): ohne Senke unerreichbar, und der
  Prozentwert hängt am Startbestand.
- **Eine Geldsenke jetzt einbauen**, etwa eine Lebenshaltungspauschale: Sie wäre nach M5
  wieder zu entfernen und änderte jede andere Messung.
- **Ein gemeinsames Band für beide Szenarien:** müsste so weit sein wie das zweite und
  übersähe Fehler im ersten.
- **Alle Konstanten nach RON:** böte Regler an, die nichts tun oder den Ereignissprung
  brechen.
- **Grenzwert für Hunger anheben, bis die Seeds 23 und 28 grün sind:** versteckt den Fehler.

## Folgen

- Werte der Aktionswahl lassen sich ohne neuen Bau drehen. Jede Änderung daran verschiebt
  Hashes und Snapshots und verlangt, die Bänder zu prüfen.
- **Das Band mit gebrauchter Einrichtung kann durch Zufall reißen.** In einer Probe mit einem
  zusätzlichen Möbelstück, also anderen Würfen, lag einer von 72 Seeds bei 10.694 €: Neun
  Schichten erkälteter Pendler fielen aus (−1.152 €). Auf Seed 1 passiert das nur, wenn sich
  die Zufallsfolge ändert. Dann hilft Schritt 3 oben.
- **Ausfall des einzigen Handwerkers (Restrisiko aus 0045 und 0047).** Zieht er aus,
  repariert im Viertel niemand mehr. Von selbst kam das in den 144 Läufen nicht vor. Künstlich
  herbeigeführt, mit kaputter Heizung in seiner Wohnung und gebrauchter Einrichtung, je 12 Seeds:

  | Lage | er zieht aus | danach repariert | weitere Auszüge |
  | --- | --- | --- | --- |
  | sein Vermieter repariert nie | 12 von 12, Tag 19 | nichts | 3 bis 6 |
  | alle Eigentümer starten mit 0 € | 12 von 12, Tag 19 | nichts | 2 bis 6 |

  In jedem dieser Läufe verliert auch der Vermieter von Haus B Mieter, obwohl er reparieren
  lässt, sobald er Geld hat. Ohne die kaputte Heizung verliert er keinen. Kein Umbau in M2,
  eigenes Issue.
  *Nachtrag (2026-12-31):* Seit #221 springt ein auswärtiger Betrieb ein (Notiz 0028,
  Nachtrag). Haus B verliert in denselben Lagen keinen Mieter mehr.
- **Reaktion über 72 Stunden bleibt denkbar:** freitags gemeldet, 24 Stunden Frist, sonntags
  keine Arbeit. Gemessen sind höchstens 53 Stunden, in der Vorstudie einmal 73,4. Das wäre
  kein Fehler der Mechanik; die Grenze von `RepairTime` bleibt trotzdem.
- **„Neues Leergut“ (`NewEmpties`) steht nur in `mini_56_tage`,** mit den Grenzen aus
  `mini_7_tage` (40 bis 80 Stück je Öffnungstag). Der Umsetzungsplan verlangt unter dem Gate
  von M2, dass dieses Szenario auch mit den Erwartungen aus 2.15 grün ist. Seed 1 ist es,
  von 72 Seeds ist Seed 4 rot (38 Stück an Tag 52). Mit gebrauchter Einrichtung wäre es der
  CI-Seed 1 (39 Stück an Tag 26); dort fehlt die Regel (Frage 9). **Beide Brüche sind
  Zufall, kein Fehler:** An beiden Tagen kaufte die Laufkundschaft wie vorgesehen 50
  Getränke, aber kein Bewohner eines. Jedes Getränk bleibt mit 93 % als Leergut im Viertel,
  im Mittel also 46 bis 47. Kauft kein Bewohner etwas, sind weniger als 40 an rund einem von
  1.700 Tagen zu erwarten; gemessen ist es je Szenario ein Tag von 3.456. „Pfanddeckung“
  steht in beiden Jahresläufen, „Ertrag des Sammlers“ braucht einen Sammler, den das Viertel
  nicht hat.
- **Das Geldband fängt nur grobe Änderungen.** Proben auf Seed 1: 15 % mehr Laufkundschaft am
  Kiosk oder Nebenkosten von 0 bleiben in beiden Szenarien grün. Halbierte Laufkundschaft der
  Bäckerei macht `mini_56_tage` rot (11.350 €), das gebrauchte Szenario nicht. Wer einen
  einzelnen Wert ändert, vergleicht deshalb die Geldströme und verlässt sich nicht auf das Band.
- **Laufzeit:** `docs/perf/m2.md`.
- **Nicht geprüft:** das Preisniveau aus dem Projektplan. Preise sind in M2 fest.

## Nachtrag (2026-12-27): `landlord_a` reagiert nach 24 h

Die Messungen oben sind der Stand vom 25.12. Seitdem haben „Durst zuerst“ (#230) und die neue Politik
von `landlord_a` (Notiz 0057) `mini_56_tage_gebraucht` geändert, gemessen über 96 Seeds:

- **Rote Seeds:** 5, 31, 40, 43 und 84. Hunger des Handwerkers auf 5 und 31, eine Reparatur nach mehr
  als 72 h (höchstens 74,5 h) auf 5, 40, 43 und 84. Die Seeds 23 und 28 sind grün.
- **Erkältungen** 8,5 je Lauf statt rund 4,4, dazu 25 Mietminderungen in allen Läufen zusammen.
- **Geldband:** 10.944 bis 12.159 € je Woche, die Grenzen bleiben. Begründung und Frage in Notiz 0057.

## Nachtrag (2027-01-02): Haus C startet abgenutzt

Haus C beginnt seit Notiz 0106 mit abgenutzten Geräten. In `mini_56_tage` gibt es damit Reparaturen, 3 bis 8 je Lauf statt
fast keiner. Nach der Regel oben neu gemessen, Seeds 1 bis 72 mit den endgültigen Werten:

| `mini_56_tage` | vorher | nachher |
| --- | --- | --- |
| gemessen (kleinster / mittlerer / größter) | 12.341 / 12.370 / 12.400 € | 11.628 / 12.309 / 12.393 € |
| Band | 11.850 bis 12.450 € | **11.350 bis 12.650 €** |

- **Ursache:** Fällt die Heizung in C1 am Wochenende aus, kommt der Handwerker erst am Montag. Die Bewohner erkälten sich,
  die zwei Pendler verpassen zusammen zwei bis fünf Schichten und verlieren 256 bis 640 € Lohn in einer Woche. Das trifft 14 der
  72 Seeds, je einmal. Mit den alten Grenzen waren 6 Seeds rot, alle nur wegen dieses Bands.
- **Folge:** Das Band ist gut doppelt so breit und fängt weniger. Halbierte Laufkundschaft in der Bäckerei, das Beispiel
  oben mit 11.350 €, läge jetzt genau an der Grenze. Für einzelne Werte gilt weiter: Geldströme vergleichen.
- **`mini_56_tage_gebraucht`** ändert sich nicht, dort sind diese Geräte schon eigens abgenutzt: 11.295 bis 12.391 €, das Band
  von 10.800 bis 12.400 € hält. Rot sind wie vorher die Seeds 6 und 43 (Reparatur nach 73,3 und 74,4 h).

## Nachtrag (2027-01-02): Mit der Kneipe fließt mehr Geld ins Viertel

Die Kneipe (Notiz 0107) hat Laufkundschaft und kauft beim Großhandel. Nach der Regel oben neu gemessen, nachdem Haus C abgenutzt
war, Seeds 1 bis 72. Vorher heißt: derselbe Stand ohne Kneipe.

| | | vorher | nachher |
| --- | --- | --- | --- |
| `mini_56_tage` | gemessen (kleinster / mittlerer / größter) | 11.628 / 12.309 / 12.393 € | 12.017 / 12.786 / 12.882 € |
| | Band | 11.350 bis 12.650 € | **11.750 bis 13.150 €** |
| `mini_56_tage_gebraucht` | gemessen | 11.295 / 12.164 / 12.391 € | 11.578 / 12.668 / 12.878 € |
| | Band | 10.800 bis 12.400 € | **11.300 bis 13.150 €** |

Geldströme je Woche in `mini_56_tage`, Mittel über alle Läufe:

| | vorher | nachher |
| --- | ---: | ---: |
| Laufkundschaft | 3.516 € | 4.116 € |
| Großhandel | −1.234 € | −1.356 € |
| Lohn der Pendler | 6.674 € | 6.675 € |
| Handwerk | −54 € | −52 € |

Rente, Sozialleistung, Wohnkostenanteil, Pfand und Nebenkosten sind auf den Euro gleich.

- **Ursache der Verschiebung:** 600 € neue Laufkundschaft (100 € an sechs Abenden) minus rund 120 € Einkauf.
- **Ursache der Breite:** Die Bänder sind 100 und 250 € breiter. Der Rand nach unten ist in beiden Szenarien eine einzige Woche
  nach einer kalten Wohnung: auf Seed 13 kommt jetzt in derselben Woche eine Reparatur dazu, auf Seed 72 fallen acht statt
  sechs Schichten aus. Dazu schwankt der Einkauf der Kneipe um rund 40 €. Der Kater spielt keine Rolle, er kostet keinen Lohn.
- **Rote Seeds** bei `mini_56_tage`: keiner. Bei `mini_56_tage_gebraucht`: 43 wie vorher (Reparatur über 72 h) und 30, dort
  trinkt der Wirt an einem von 48 Abenden noch etwas und öffnet fünf Minuten zu spät (Regel aus Notiz 0053). Seed 6 ist jetzt grün.

## Fragen an Peter

1. **Vorläufig, Frage an Peter: Band auf das Wachstum je Woche statt ±10 % Drift?**
   Empfehlung: ja. Ohne Senke sind ±10 % nicht erreichbar.
2. **Vorläufig, Frage an Peter: Geldsenke für Haushalte erst mit M5?** Empfehlung: ja,
   zusammen mit Neuvermietung und Grundsteuer. Bis dahin auch keine Pauschale für
   Eigentümer.
3. **Vorläufig, Frage an Peter: Wie weit darf das Band sein?** Empfehlung: Messwerte über 72
   Seeds plus 2 %, je Szenario eigenes Band. Ein seltener Ausreißer durch viele Kranke wird
   erklärt, nicht eingerechnet.
4. **Vorläufig, Frage an Peter: Schwellen für Leergut lassen (Notiz 0046, Frage 23)?**
   Empfehlung: ja, bis Bewohner öfter trinken oder eine Kiste zu Hause haben.
5. **Vorläufig, Frage an Peter: Nehmen wir hin, dass nach dem Auszug des einzigen
   Handwerkers niemand mehr repariert?** Empfehlung: für M2 ja. Später ein Betrieb von
   außen, teurer und langsamer, oder die Neuvermietung in M5.
6. **Vorläufig, Frage an Peter: Bleiben schlafnahe Werte und Blockzeiten im Code?**
   Empfehlung: ja, bis zur Entscheidung über das Schlafverhalten (#159).
7. **Vorläufig, Frage an Peter: Darf ein Betrieb höchstens sieben Tage in Folge im Minus
   sein?** Empfehlung: ja, eine Woche überbrückt einen Zahltag. Gemessen kam kein einziger
   Tag vor.
8. **Vorläufig, Frage an Peter: Bekommt die Werkstatt einen Personaltisch?** Empfehlung: ja,
   als eigenes Issue und nur rund um die Schicht. In einer Probe aß der Handwerker in der
   Schicht rechtzeitig, fuhr aber auch am Wochenende zum Essen in die Werkstatt.
   *Nachtrag (2026-12-31):* umgesetzt mit #220, festgelegt von Peter (Notiz 0077).
9. **Vorläufig, Frage an Peter: Soll „Neues Leergut“ auch in den Jahreslauf mit gebrauchter
   Einrichtung?** Empfehlung: nein. `mini_7_tage` und `mini_56_tage` prüfen die Regel. Für
   56 Tage auf vielen Seeds bräuchte sie eine Untergrenze, die den Zufall einrechnet; das
   wäre eine eigene Messung. Die 40 einfach zu senken, damit alles grün ist, ist kein Weg.
10. **Vorläufig, Frage an Peter: Das breitere Band für `mini_56_tage`, seit Haus C abgenutzt startet?** Empfehlung: ja, 11.350 bis
    12.650 € nach der Regel aus Frage 3. Der Lohnausfall nach einer kalten Wohnung ist gewollt und kein seltener Ausreißer.
11. **Vorläufig, Frage an Peter: Die höheren Bänder für beide Jahresläufe, seit es die Kneipe gibt?** Empfehlung: ja, 11.750 bis
    13.150 € und 11.300 bis 13.150 € nach der Regel aus Frage 3. Alle anderen Grenzen bleiben.
