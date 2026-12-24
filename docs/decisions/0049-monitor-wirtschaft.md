# 0049 – Monitor: Wirtschaft, Gebäude und Warnungen

- **Status:** vorgeschlagen
- **Datum:** 2026-12-24
- **Phase:** 2 (M2, Aufgabe 2.14)
- **Bezug:** Issue #60 (erster Teil), 0008 (`TaskEvents` für Monitor und
  Report), 0009 (Reservierungen), 0019 (Konten), 0023 (Raumklima), 0026
  (Betriebe), 0028 (Mängel und Aufträge)

## Kontext

Der Monitor zeigte bisher Bewohner und Inventar. Geld, Betriebe, Raumklima und
Mängel rechnet die Simulation schon, sichtbar waren sie nur als Kennzahlen im
Report. Mietverträge (#55), Zufriedenheit (#56) und Status-Effekte (#57)
entstehen parallel; sie kommen in einem zweiten Teil.

Der Monitor darf die Simulation nicht verändern. Ihre Ringpuffer (Buchungen,
Instandhaltungs-Ereignisse) halten aber nur die letzten Einträge, und alte
Kontostände gibt es gar nicht.

## Entscheidung

**Aufzeichnen und Ansehen getrennt.** `History` rückt die Simulation in
Abschnitten von höchstens 10 Spielminuten vor und sammelt danach ein:
Buchungen je Spieltag, Kontostände am Tagesbeginn, Temperaturen,
Instandhaltungs-Ereignisse, Warnungen. Nur sie leiht `SimWorld` veränderlich,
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
  noch Eigentümer ist, erscheint unter „übrige Konten“.

**Gebäude.**

- Je Einheit: Räume mit Temperatur, Objekte mit Zustand, Mängel mit Alter und
  Auftragsstatus.
- Die Ereigniskette ist eine Liste, keine Grafik. Sie verbindet die
  Instandhaltung mit den Übergängen des kältesten Raums bei 16 und 18 °C und
  zeigt zuerst den ganzen Lauf, weil zwischen Ausfall und Reparatur oft Tage
  liegen.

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
Kontoarten und Ereignisarten hat einen Rückfall-Arm: Unbekanntes erscheint
unter seinem englischen Namen und zählt in den Summen mit. Unbekannte Ströme
zur Außenwelt erscheinen unter dem Schlüssel des Reports, z. B. `versorger`.

**Bewusst doppelte Logik.** Der Monitor bildet Teile von `city_headless` nach,
statt sie zu teilen:

| Monitor | `city_headless` |
| --- | --- |
| Zeilen der Betriebe (`economy.rs`) | `business_metrics` |
| Auftragsstatus `job_cell` | `job_state` |
| „ausfallgefährdet“ | `below_threshold` in `maintenance_metrics` |
| Tags eines Tasks (`task_tags`) | `task_label` und `tags_of` |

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

## Alternativen

- **Schwellen in `balance.ron`:** verworfen, sie ändern kein Verhalten im
  Viertel.
- **Gemeinsames Modul mit dem Report:** verschoben, siehe „Bewusst doppelte
  Logik“.
- **Leere Spalten für Miete, Zufriedenheit und Status-Effekte:** verworfen. Sie
  kommen mit ihren Daten.
- **Ansichten zwischenspeichern:** nicht nötig. Mit `last_300` (Release) kostet
  der Reiter GEBÄUDE an Tag 8, 28 und 56 je Bild gut 4 ms im Median, WIRTSCHAFT
  über den ganzen Lauf bis zu 2 ms.

## Folgen

- Auskühlung, Meldung, Auftrag und Reparatur sind ohne Report nachvollziehbar.
- Übergänge und Warnungen sind auf 10 Minuten genau. Ein Task, der zwischen
  zwei Prüfungen endet, warnt nicht, auch wenn er knapp über 60 Minuten lag;
  `TaskDuration` im Report meldet ihn.
- Bestand, reserviertes Geld, offene Mängel und Zahl der Personen gibt es nur
  für jetzt. Behobene Mängel fallen nach 14 Tagen aus der Tabelle, in der Kette
  bleiben sie.
- Wo der zweite Teil andockt:
  - #55: eigene Ansicht, Mieteinnahmen je Eigentümer, Mahnstufen in der Kette;
  - #56: Zufriedenheit am Kopf der Einheit;
  - #57: Filter der Bewohnerliste, Verlauf neben den Bedürfnissen, Erkältung in
    der Kette.
- Der Spieler zählt nicht als Bewohner: `conditions` lässt ihn aus, sonst
  warnten seine Bedürfnisse, sobald er nichts tut. Sein Konto steht bei den
  Haushaltskassen.
- Das Fenster selbst prüft kein Test; das bleibt die Abnahme von Hand.
