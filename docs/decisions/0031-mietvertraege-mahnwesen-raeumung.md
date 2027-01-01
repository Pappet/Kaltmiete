# 0031 – Mietverträge, Mahnwesen und Räumung

- **Status:** vorgeschlagen, zwei Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-24
- **Phase:** 2 (M2, Aufgabe 2.9, Issue #55)
- **Ergänzt:** 0019 (Miete ist kein Dauerauftrag, Wohnkostenanteil), 0027
  (Tafel-Schwelle), 0028 (Einnahmen der Eigentümer, Melder nach einem Auszug),
  0051 (Verträge im Speicherstand)

## Kontext

Der Projektplan („Mietverträge“, „Mahnwesen und Zahlungsunfähigkeit von
Mietern“) verlangt für jede bewohnte Wohnung einen Vertrag, die Miete am Montag
und eine Kette von der Mahnung bis zur Räumung. Das Gate von M2 prüft sie an
einem zahlungsunfähigen NPC-Mieter. Drei Bedingungen engen das ein:

- Wer nicht zahlen kann, darf nicht hungern (`CriticalNeeds` bleibt grün).
- Neuvermietung gibt es erst in M5. Ohne Hilfe zur Miete würden alle Haushalte
  ohne Einkommen geräumt, und das Viertel liefe leer.
- Geld verschwindet nicht: Auch Kaution, Rückstand und Restguthaben müssen auf den
  Cent aufgehen.

Die Regeln hat Peter am 2026-12-17 im Issue festgelegt. Das übrige folgt den
Empfehlungen aus #61 (Fragen 1, 2, 4, 9, 11, 12, 14 und 15).

„Tag n“ zählt hier ab 0 (Tag 0 ist ein Montag); im Report ist das Tag n + 1.

## Entscheidung

### Regeln

| Thema | Regel |
| --- | --- |
| Miethöhe | 1,50 €/m² kalt + 0,25 €/m² Nebenkosten je Woche; in `mini` 96 m² → 144 + 24 = 168 €. `UnitDef.rent` überschreibt die Kaltmiete. Über 1 Mio. € je Woche lehnt das Laden ab |
| Empfänger | Eigentümer des Gebäudes, brutto. Er führt die Nebenkosten am Zahltag voll an den Versorger ab, auch wenn der Mieter nicht zahlt |
| Kaution | zwei Kaltmieten (288 €) auf einem eigenen Konto je Vertrag, beim Start schon eingezahlt |
| Zahlung | Montag 08:00, zum ersten Mal an Tag 7. Mindestens 150 € je Mitglied bleiben in der Kasse, was fehlt, wird Rückstand. Nachzahlung täglich um 08:00 nach derselben Regel |
| Wohnkostenanteil | übernimmt die Bruttomiete bis 200 € je Woche, gemindert um das Einkommen über dem Grundbedarf. Die Obergrenze kappt die anerkannte Miete, nicht die Auszahlung: 250 € Miete und 50 € Einkommen über dem Grundbedarf ergeben 150 € |
| Mahnwesen | ab der Fälligkeit: nach 1 Tag Mahnung, nach 7 Tagen zweite Mahnung mit einmalig 5 % Gebühr auf den überfälligen Rückstand, nach 14 Tagen Kündigung; Räumung 7 Tage danach |
| Ende des Vorgangs | nur bei Rückstand 0 und nur vor der Kündigung |
| Nach der Kündigung | die Miete läuft bis zur Räumung weiter; eine Zahlung hält die Räumung nicht mehr auf. *Nachtrag:* beim Spieler schon, wenn sie alles deckt (Notiz 0070) |
| Räumung | Die Kaution deckt den Rückstand. Was fehlt, schreibt der Eigentümer ab, was übrig ist, geht an den Mieter. Seine Kasse verlässt das Viertel als „Wegzug“ |
| Kein Vertrag | Spielerwohnung ohne Spieler (mit ihm: Nachtrag in Notiz 0050), leere Wohnungen, Läden, Gebäude der Stadt |

Alle Beträge und Fristen stehen in `balance.ron` (Abschnitt `rent`, dazu
`housing_cap_per_household`).

### Vertrag (`city_sim::rent`)

- **`Contracts`** hält laufende und beendete Verträge nach `ContractId`, dazu Zähler.
  Alles steht im Hash und im Speicherstand; die Indizes nach Mieter und Wohnung
  sind abgeleitet.
- **ID:** stabil aus `<viertel>/<wohnung>` (Notiz 0011). Das reicht, solange jede
  Wohnung nur einmal vermietet wird. Folgeverträge (M5) brauchen einen Zähler ohne
  `GENERATED_ID_BIT`; `open_contract` lehnt eine vergebene ID ab.
- **Anlegen** ist eine eigene Funktion (`contract_terms`, `open_contract`), nicht Teil
  von `populate_district`: Der Spieler soll seinen Vertrag auf demselben Weg bekommen.
- **Ein Rückstand, eine Summe.** Altes wird vor Neuem getilgt, einzelne offene Wochen
  braucht niemand.
- **Mängel** stehen nicht im Vertrag. `open_defects_of` leitet sie über die Wohnung ab.

### Reihenfolge am Montag um 08:00

Löhne, Grundbedarf und Wohnkostenanteil (`weekly_payments`), danach `rent_tick`:

1. fällige Räumungen: Wer geht, bekommt keine neue Miete;
2. Nachzahlung;
3. Mahnstufen, höchstens eine je Tag: Wer an der Frist alles zahlt, entgeht der Stufe;
4. neue Wochenmiete und Nebenkosten. Die Gebühr trifft deshalb nur Überfälliges.

An den anderen Tagen laufen nur die Schritte 1 bis 3. Alle Fristen fallen auf 08:00 und
damit auf das 5-Minuten-Raster; der Ereignissprung braucht keinen neuen Halt.

Wer jede Woche genau eine Woche zu spät zahlt, bekommt jeden Dienstag eine Mahnung, aber
nie eine Kündigung. Peter hat das so angenommen.

### Auszug

`rent::move_out` ist für Räumung und Auszug wegen Unzufriedenheit (#56) dieselbe Funktion:

1. Haushaltsaufgaben streichen, damit sie nicht an Mitglieder fallen, die gerade gehen;
2. Tasks mit Kompensationen abbrechen: Unbezahlte Ware geht zurück, Aufträge werden
   storniert, Mitakteure sind wieder frei;
3. Vertrag beenden und Kaution verrechnen;
4. Mitglieder entfernen; mit dem letzten schließt die Kasse.

Alle verschwinden sofort, wo immer sie sind. *Nachtrag:* Zu sehen sind sie danach noch auf dem Weg
zur Tram (Notiz 0080). Seit 2027-01-01 bleiben sie an dem Morgen zu Hause und gehen von dort los
(Nachtrag dort). `end_contract` ist die einzige Stelle, an der ein
Vertrag endet. Wird das letzte Mitglied auf anderem Weg entfernt, endet er dort
mit dem Grund „aufgelöst“.

### Report und Erwartung

- Je Tag: fällige, pünktliche und verspätete Mieten, Rückstand und Mahnstufe je Vertrag, Mahnungen,
  Kündigungen, Räumungen, Einnahmen je Eigentümer, Leerstand, Kautionen, Bezieher.
  Die Zahlen kommen aus dem gehashten Zustand, nicht aus dem Ereignispuffer.
- **`RentOnTime`** meldet jede Miete, die nicht voll am Fälligkeitstag gezahlt ist.
- **Schichtzeit:** Schichten nach dem Auszug zählen nicht als versäumt.

### Szenarien

- **`zahlungsunfaehiger_mieter`** (30 Tage): `a_flat_4` ohne Guthaben und ohne
  Wohnkostenanteil. Der Release-Test `zahlungsunfaehig` prüft auf den Seeds 1–3 die
  Kette, die Abrechnung und dass nichts vom Haushalt übrig bleibt, auf Seed 1 auch,
  dass voller Lauf und Ereignissprung über alle 30 Tage gleich sind.
- **`mini_14_tage`** (15 Tage, zwei Zahltage) mit `RentOnTime`; Release-Test `miete`,
  Seeds 1–3.

## Messung

Release, Stand dieser Notiz.

**`zahlungsunfaehiger_mieter`, Seeds 1–12:** alle Erwartungen auf allen Seeds erfüllt. Die
Kette fällt überall auf dieselben Tage: Miete Tag 7, Mahnung 8, zweite Mahnung 14,
Kündigung 21, Räumung 28. Alle anderen Mieten kommen voll und pünktlich.

| | Seeds 1–12, Spanne | Seed 8 |
| --- | --- | --- |
| Gebühr | 2,66–3,69 € | 2,66 € |
| Rückstand bei der Räumung | 279,36–323,49 € | 279,36 € |
| erstattet | 0 €, nur Seed 8 mehr | 8,64 € |
| abgeschrieben | 0–35,49 € | 0,00 € |
| „Wegzug“ | 239,80–267,34 € | 267,34 € |

- **Er spart ungewollt.** Vom Grundbedarf bleiben ihm je Woche 87,80 bis 114,90 €, die
  am nächsten Montag als Nachzahlung abgehen. Der Rückstand wächst deshalb langsamer als die
  Miete und liegt am Ende nahe an der Kaution, je nach Seed darüber oder darunter.
  Der Release-Test trifft auf den Seeds 1–3 nur den Fall darüber; die Erstattung prüft
  `eviction_settles_deposit_arrears_and_rest` in `city_sim`.
- **Er hungert nicht.** Nach dem ersten Zahltag hat er um Mitternacht nie weniger als
  89,90 €. Die Tafel nutzt er nur in der ersten Woche.
- **Seeds 13–36** erfüllen ebenfalls alle Erwartungen, mit derselben Kette.
- **Pendler mit voller Blase:** In einer Probe vor dem Bau, mit vereinfachter Miete, verletzte
  auf Seed 2 ein unbeteiligter Pendler `CriticalNeeds` (Tag 22, 1 von 36 Läufen). Mit dem
  fertigen Code trat das auf den Seeds 1–36 nicht auf, die Ursache ist nicht untersucht.

**`mini_14_tage`, Seeds 1–36:** alle Erwartungen erfüllt, je Seed 26 von 26 Mieten voll und
pünktlich. Den Wohnkostenanteil beziehen `a_flat_4` (168 €) und `c_flat_2` (148 €).

**Bestehende Läufe**

| Lauf | Ergebnis |
| --- | --- |
| `mini_7_tage` | Endet vor dem ersten Zahltag. Gegen den Stand ohne Miete anders: nur `hash` und `geldmenge_cent` (+3744 € Kautionen), dazu die neuen Zeilen |
| `ohne_geld`, `maengel` (Seeds 1–3) | grün |
| `last_300`, 14 Tage | 4 von 4 Erwartungen, alle 130 Mieten voll gezahlt |

Laufzeit von `last_300`, gemessen beim Einbau der Miete im Wechsel: vorher 18,2 / 18,3 / 18,6 s,
nachher 18,3 / 18,5 / 18,5 s (CPU-Zeit). Die Miete kostet nichts Messbares.

## Alternativen

- **Miete als Dauerauftrag** (Notiz 0019 sah das vor): Ein Dauerauftrag zahlt alles oder
  nichts. Rest in der Kasse, Teilzahlung und Rückstand passen nicht hinein.
- **Mieter zahlt die Nebenkosten selbst an den Versorger:** Dann trüge der Versorger das
  Ausfallrisiko, nicht der Vermieter.
- **Wohnkostenanteil als Pauschale unter einer Einkommensgrenze:** Ein Euro mehr Lohn kostete
  dann die ganze Hilfe. Aus demselben Grund stockt schon der Grundbedarf auf.
- **Rückstand je Woche einzeln führen:** Die Fristen zählen ab der ältesten offenen Fälligkeit, und
  getilgt wird in dieser Reihenfolge. Die Liste enthielte nichts, was jemand liest.
- **Auszug als Task mit Weg zur Tram:** schöner anzusehen, aber ein Task kann abbrechen, und die
  Räumung darf nicht scheitern. Siehe Frage 1.
- **Räumungen aus dem Ereignispuffer zählen:** Er verdrängt alte Einträge und steht nicht im
  Speicherstand.

## Vorläufig, Fragen an Peter

1. **Geräumte verschwinden sichtbar um 08:00**, auch vor den Augen des Spielers. Empfehlung: für M2
   so lassen; der Auszug mit Koffer und Weg zur Tram wird ein eigenes Issue. *Nachtrag:* umgesetzt,
   siehe Notiz 0080.
2. **`CriticalNeeds` gilt im Räumungsszenario für alle Bewohner über 30 Tage**, nicht nur für den
   Mieter. Verletzt es auf den Seeds 1–3 einmal ein Unbeteiligter, wird das Gate rot, obwohl die Miete
   stimmt. Empfehlung: so lassen, weil es echte Fehler im Alltag findet; dann wird die Ursache
   geklärt und keine Grenze gelockert. Bisher ist das nicht vorgekommen.

## Folgen

- **#56** ergänzt `ContractStatus` und `EndCause`, füllt `reduction_for` und ruft `move_out`. Der
  Compiler verlangt dann je einen Arm in `rent_metrics` und `save/relink.rs`. *Nachtrag:* umgesetzt,
  siehe Notiz 0047. Kündigen kann jetzt auch der Mieter; wer zuerst kündigt, gilt.
- **Umzug im Viertel:** `check_attendance` liest den Abgang am Haushalt ab. Zöge jemand innerhalb des
  Viertels um, gälte er als fort. Das gibt es heute nicht.
- **Spieler:** Seine Wohnung hat noch keinen Vertrag. Wer ihn anlegt, muss entscheiden, was
  Kündigung und Räumung für ihn heißen; `move_out` entfernte ihn wie jeden anderen. *Nachtrag:*
  umgesetzt, siehe Nachtrag in Notiz 0050. Die Räumung entfernt ihn wie jeden. *Nachtrag:* Seit
  Notiz 0070 bleibt er ohne Wohnung im Viertel und kann dieselbe Wohnung wieder mieten.
- **Neuer Leerstand bleibt.** Bis M5 zieht niemand nach. *Nachtrag:* Im Haus des Spielers schon, siehe
  Notiz 0098.
- **Geldmenge:** Je Woche nehmen die Eigentümer in `mini` 2184 € ein und führen 312 € ab; 316 €
  kommen als Wohnkostenanteil hinzu. Eine Geldsenke fehlt, Kalibrierung in #58.
- **Laden mit geändertem Content:** Hat eine vermietete Wohnung einen anderen Eigentümer, scheitert das
  Laden und nennt sie. Miethöhe und Fristen dürfen sich ändern: Laufende Verträge behalten ihre Beträge,
  die Fristen gelten sofort. Beendete Verträge prüft niemand, sie zählen nur noch im Report.
- **Monitor:** Miete, Nebenkosten und Wohnkostenanteil erscheinen unter ihrem Schlüssel, Kautionskonten
  unter „übrige Konten“. Eigene Ansicht im zweiten Teil von #60.
