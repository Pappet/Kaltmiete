# 0049 – Monitor: Wirtschaft, Verträge, Gebäude, Status-Effekte und Warnungen

- **Status:** vorgeschlagen, zehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-24, ergänzt 2026-12-25 (zweiter Teil)
- **Phase:** 2 (M2, Aufgabe 2.14)
- **Bezug:** Issue #60, 0008 (`TaskEvents` für Monitor und Report), 0009
  (Reservierungen), 0019 (Konten), 0023 (Raumklima), 0026 (Betriebe), 0028
  (Mängel und Aufträge), 0031 (Mietverträge), 0045 (Status-Effekte), 0047
  (Zufriedenheit und Mietminderung)

## Kontext

Der Monitor zeigte bisher Bewohner und Inventar. Geld, Betriebe, Raumklima,
Mängel, Mietverträge, Zufriedenheit und Status-Effekte rechnet die Simulation
schon, sichtbar waren sie nur als Kennzahlen im Report. Gebaut ist der Monitor
in zwei Teilen: zuerst Wirtschaft, Gebäude und Warnungen, dann Verträge (#55),
Zufriedenheit (#56) und Status-Effekte (#57).

Der Monitor darf die Simulation nicht verändern. Ihre Ringpuffer (Buchungen,
Ereignisse zu Instandhaltung, Miete und Status) halten aber nur die letzten Einträge, und alte
Kontostände gibt es gar nicht.

## Entscheidung

**Aufzeichnen und Ansehen getrennt.** `History` rückt die Simulation in
Abschnitten von höchstens 10 Spielminuten vor und sammelt danach ein:
Buchungen je Spieltag, Kontostände am Tagesbeginn, Temperaturen,
Ereignisse zu Instandhaltung, Miete und Status, Warnungen. Nur sie leiht `SimWorld` veränderlich,
alle Ansichten lesen. Nichts davon steht in Hash oder Speicherstand. Gerechnet
wird in der Bibliothek, `src/draw/` formatiert und zeichnet.

**Wirtschaft.**

- Beträge zwischen Viertel und Außenwelt kommen aus den Summen des
  Kontenbuchs. Interne Flüsse kommen aus den Buchungen, weil das Kontenbuch
  sie nicht summiert.
- Die Ampel zeigt `Ledger::conservation_gap()` in Cent und kennt nur „ok“ und
  „verletzt“.
- Je Betrieb steht, wie er heute öffnet: nach Plan, außerplanmäßig zu oder
  Ruhetag. Ob er gerade offen ist, sagt die Spalte nicht.
- Jedes Konto steht in genau einer Tabelle. Was weder Haushalt noch Betrieb
  noch Eigentümer ist, erscheint unter „übrige Konten“; Kautionskonten heißen
  dort nach der Wohnung.
- Je Eigentümer stehen Mieten, einbehaltene Kaution, Nebenkosten und
  Reparaturen getrennt. Was in keinen Posten passt, steht unter „Übrige“, die
  Spalte erscheint nur dann.

**Verträge.** Eine eigene Ansicht führt laufende und beendete Mietverträge:
Miete, Minderung, Rückstand, Mahnstufe, Zufriedenheit, Kündigung mit Urheber,
Räumung oder Auszug mit Datum. Oben steht, wer zuerst auszieht, dann Mahnstufe
und Rückstand. Nach dem Ende zeigt die Zeile den Rückstand vor der Verrechnung
mit der Kaution; die Simulation setzt ihn dann auf 0.

**Gebäude.**

- Je Einheit: Räume mit Temperatur, Objekte mit Zustand, Mängel mit Alter und
  Auftragsstatus.
- Die Ereigniskette ist eine Liste, keine Grafik. Sie verbindet die
  Instandhaltung mit den Übergängen des kältesten Raums bei 16 und 18 °C und
  zeigt zuerst den ganzen Lauf, weil zwischen Ausfall und Reparatur oft Tage
  liegen.
- Dazu kommen in der Kette einer Wohnung Mahnstufen, Kündigung, Auszug und nicht
  voll gezahlte oder geminderte Mieten, außerdem die Erkältungen der Bewohner
  mit Krankmeldung, Lohnausfall und Genesung. Eine voll gezahlte Miete steht
  nicht darin.
- Die Karte „Mietverhältnis“ zeigt die Zufriedenheit mit ihren drei Teilfaktoren
  und die Tage bis zur Kündigung. Vor der ersten Bewertung fehlt der Wert, danach
  und nach dem Laden bis zum nächsten Morgen fehlen die Teilfaktoren; die Karte
  sagt beides. Werte werden abgeschnitten, nicht gerundet: 24,96 erscheint nie
  als die Grenze 25.

**Status-Effekte.** Die Bewohnerliste zeigt laufende Effekte mit Intensität und
„KRANKGEMELDET“ und filtert nach beidem. Der Verlauf steht unter den
Bedürfnissen auf derselben Zeitachse, mit der Grenze zur Krankmeldung.

**Weggezogene.** Die Simulation vergisst sie mit dem Auszug. Der Monitor behält
Namen, Wohnung und Aufzeichnung und rechnet für sie bis zum Wegzug statt bis
jetzt. Die Bewohnerliste führt nur, wer noch da ist; zu Weggezogenen führt ein
Klick auf den Mieter in VERTRÄGE oder in der Karte „Mietverhältnis“.

**Warnungen.** Zustände prüft der Monitor alle 10 Spielminuten, unabhängig von
Tempo und Schrittweite im Fenster.

| Warnung | Bedingung |
| --- | --- |
| Task zu lang | laufender Task über 60 min ohne Weg, ohne Tag `sleep` oder `work` |
| Bedürfnis dauerhaft kritisch | mindestens 120 min unter 10 |
| Reservierung verfallen | Abbruch `ReservationExpired`, sofort beendet |
| Pfad nicht gefunden | Abbruch `Unreachable`, sofort beendet |
| Mangel älter als drei Tage | offen und mehr als 72 h seit dem Ausfall |
| Betrieb im Minus | Betriebskonto unter 0 |
| Geld-Erhaltung verletzt | Abweichung nicht 0 |

- Die Schwellen sind Konstanten in `warnings.rs` mit den Werten von
  `TaskDuration` und `CriticalNeeds` aus `mini_7_tage`. Sie steuern keine
  Simulation und stehen deshalb nicht im Content. Aus dem Szenario gelesen,
  gäbe es ohne `--scenario` keine Warnungen.
- Die Tags eines zusammengesetzten Tasks kommen aus dem Task-Katalog, nicht aus
  seinem ersten Schritt. Sonst warnt jeder längere Handwerkerauftrag.
- „Festhänger ab Stufe 2“ aus dem Projektplan fehlt bewusst: Issue #60 verlangt
  die Warnung nicht, und die Bewohnerliste nennt Festhänger schon mit Ort.
- Geprüft werden nur lebende Bewohner. Wer wegzieht, hinterlässt in der
  Aufzeichnung einen Task ohne Ende.

**Neue Varianten gehen nicht verloren.** Jedes `match` über Buchungszwecke,
Kontoarten und Ereignisse der Instandhaltung hat einen Rückfall-Arm:
Unbekanntes erscheint unter seinem englischen Namen und zählt in den Summen mit.
Unbekannte Ströme zur Außenwelt erscheinen unter dem Schlüssel des Reports, z. B. `versorger`.

**Bewusst doppelte Logik.** Der Monitor bildet Teile von `city_headless` nach,
statt sie zu teilen:

| Monitor | `city_headless` |
| --- | --- |
| Zeilen der Betriebe (`economy.rs`) | `business_metrics` |
| Auftragsstatus `job_cell` | `job_state` |
| „ausfallgefährdet“ | `below_threshold` in `maintenance_metrics` |
| Tags eines Tasks (`task_tags`) | `task_label` und `tags_of` |
| Mieteinnahmen je Eigentümer (`OwnerRow::rent`) | `RentMetrics::gross_by_owner` |
| „krankgemeldet“ (`is_sick`) | `StatusMetrics::sick_shifts` zählt nur ausgefallene Schichten |

Teilen hieße, `city_sim` zu erweitern oder den Report umzubauen, während
mehrere Stränge dort arbeiten. Ändert sich eine der Regeln, muss sie an beiden
Stellen nachgezogen werden.

## Fragen an Peter

1. **Ab wann zählt das Alter eines Mangels?** *Vorläufig, Frage an Peter:* ab
   dem Ausfall. Sonst warnt der Monitor nie vor einem Defekt, den niemand
   meldet; die Meldung steht daneben. `RepairTime` und die Mietminderung zählen
   ab der Meldung. Nach einem Ausfall am Freitag kann die Warnung auch im
   Normalbetrieb kommen: In `maengel_14_tage` war ein Mangel über das
   Wochenende 41 Stunden nach der Meldung noch offen. In einer Einheit, in der
   niemand wohnt oder arbeitet, meldet niemand: Dort endet die Warnung nie, und
   der Zähler in der Kopfzeile bleibt an. In `mini` traf das in 6 von 8 Läufen
   über 56 Tage den Heizkörper der leeren Wohnung `a_flat_2`, frühestens an
   Tag 27. Der Warntext sagt dann „niemand kann melden“. Wohnt dort der
   Spieler, steht „nicht gemeldet“: Er meldet erst mit dem Overlay (4.3).
2. **Welche Tasks dürfen länger als eine Stunde dauern?** *Vorläufig, Frage an
   Peter:* Schlaf und Arbeit; der Weg zählt nicht mit.
3. **Ab wann ist ein Bedürfnis dauerhaft kritisch?** *Vorläufig, Frage an
   Peter:* nach zwei Stunden unter 10, bei Hunger, Durst, Energie, Blase und
   Hygiene. Komfort, Soziales und Spaß warnen nicht.
4. **Bleiben vergangene Warnungen stehen?** *Vorläufig, Frage an Peter:* ja,
   mit ihrem Ende, für den ganzen Lauf.
5. **Wie erscheinen Einheiten ohne Heizung (Treppenhäuser, Maklerbüro)?**
   *Vorläufig, Frage an Peter:* Temperatur gedämpft mit dem Wort „unbeheizt“,
   ohne Warnfarbe und ohne Temperatur-Einträge in der Kette. Sie folgen der
   Außentemperatur und wären sonst immer rot.
6. **Zeigt die Vertragsansicht den Stand von jetzt oder vom gewählten Tag?**
   *Vorläufig, Frage an Peter:* von jetzt. Vergangenes steht in der
   Ereigniskette der Wohnung.
7. **Welche Minderung steht im Vertrag?** *Vorläufig, Frage an Peter:* die der
   letzten Fälligkeit, wie gebucht. Eine Vorschau auf den nächsten Montag gibt
   es nicht; bis zum ersten Zahltag steht dort nichts.
8. **Was heißt „krankgemeldet“ im Filter?** *Vorläufig, Frage an Peter:* von der
   Krankmeldung bis zur Genesung, mindestens bis zum Ende des Tages, dessen
   Schicht ausfällt, auch am Wochenende. Die Meldung gilt weiter, wenn die
   Intensität unter die Schwelle fällt.
9. **Welche Status-Effekte stehen in der Ereigniskette der Wohnung?**
   *Vorläufig, Frage an Peter:* die Erkältung mit Krankmeldung, Lohnausfall und
   Genesung. Erschöpfung steht nur beim Bewohner, sie kommt nicht vom Gebäude.
   Wer sich am Arbeitsplatz erkältet, steht in der Kette seiner Wohnung, nicht
   in der des Betriebs; den Raum nennt der Text.
10. **Was zählt als Mieteinnahme eines Eigentümers?** *Vorläufig, Frage an
    Peter:* gezahlte Miete samt Nachzahlungen, ohne einbehaltene Kaution. Die
    steht in einer eigenen Spalte.

## Alternativen

- **Schwellen in `balance.ron`:** verworfen, sie ändern kein Verhalten im
  Viertel.
- **Gemeinsames Modul mit dem Report:** verschoben, siehe „Bewusst doppelte
  Logik“.
- **Leere Spalten im ersten Teil für Miete, Zufriedenheit und Status-Effekte:**
  verworfen. Sie kamen mit ihren Daten im zweiten.
- **Eine Erkältung auch in der Kette der Einheit zeigen, aus der die Kälte
  kommt:** verworfen. Jede Zeile gehört zu genau einer Einheit, sonst ist deren
  Kette kein Ausschnitt der Gesamtkette mehr.
- **Ansichten zwischenspeichern:** nicht nötig. Mit `last_300` (Release) kostet
  der Reiter GEBÄUDE an Tag 8, 28 und 56 je Bild 3,2 bis 4,3 ms im besten Fall,
  VERTRÄGE rund 0,2 ms. Der Median von GEBÄUDE lag auf dem ausgelasteten
  Messrechner zwischen 3,6 und 7,8 ms, im selben Lauf stets 10 bis 27 % unter dem
  Stand vor dem zweiten Teil. Das gilt für eine Wohnung ohne Mangel: Die Namen
  aller Objekte baut der Monitor nur auf, wenn eine Zeile sie braucht. In einer
  Wohnung mit Mangel und Erkältungen war GEBÄUDE vor dieser Vorauswahl 3 bis 5 %
  langsamer als vor dem zweiten Teil; danach ist der Fall nicht neu gemessen.
  WIRTSCHAFT über den ganzen Lauf wächst mit
  ihm, bis Tag 56 auf 3 bis 5 ms; daran ändert der zweite Teil nichts.

## Folgen

- Die Kette vom Ausfall über Auskühlung, Meldung, Erkältung und Reparatur bis
  zum Lohnausfall ist ohne Report nachvollziehbar, ebenso der Weg vom Rückstand
  zur Räumung und vom Mangel zur Kündigung durch den Mieter.
- Wer sich täglich krankmeldet, füllt die Kette: In `vernachlaessigter_mangel`
  hat die Wohnung an Tag 20 67 Einträge. Der Umschalter auf den Tag hilft.
- Übergänge und Warnungen sind auf 10 Minuten genau. Ein Task, der zwischen
  zwei Prüfungen endet, warnt nicht, auch wenn er knapp über 60 Minuten lag;
  `TaskDuration` im Report meldet ihn.
- Bestand, reserviertes Geld, offene Mängel und Zahl der Personen gibt es nur
  für jetzt. Behobene Mängel fallen nach 14 Tagen aus der Tabelle, in der Kette
  bleiben sie.
- Verträge und Zufriedenheit zeigen wie Bestand und Mängel nur den Stand von
  jetzt.
- Verschwindet ein Bewohner ohne geordneten Auszug, kennt der Monitor den Wegzug auf 10
  Minuten genau.
- Neue Varianten von `RentEventKind`, `StatusEventKind`, `DunningStage`,
  `ContractStatus` und `EndCause` brechen den Bau des Monitors: Ihre `match`
  haben keinen Rückfall-Arm. So bekommt jede einen eigenen Text.
- Der Spieler zählt nicht als Bewohner: `conditions` lässt ihn aus, sonst
  warnten seine Bedürfnisse, sobald er nichts tut. Sein Konto steht bei den
  Haushaltskassen.
- Das Fenster selbst prüft kein Test; das bleibt die Abnahme von Hand.
