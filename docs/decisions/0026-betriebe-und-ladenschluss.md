# 0026 – Betriebe, Lieferungen und Ladenschluss

- **Status:** angenommen
- **Datum:** 2026-12-16
- **Phase:** 2 (M2, Aufgabe 2.5, Issue #51)
- **Ergänzt durch:** 0045 (Betrieb plant ohne krankgemeldetes Personal), 0094 (Vertretung),
  0028 (Handwerker im Laden), 0030 (Personal auf Kundenbesuch), 0046 (Pfand, Leergut,
  Getränke der Laufkundschaft), 0050, 0058, 0061 und 0066 (Spieler im Laden), 0052
  (Freigabe, Kennzahlen), 0063 (Aushilfe), 0067 (Freizeit im Kiosk)

## Kontext

Bis #49 waren Bäckerei und Kiosk Läden mit Öffnungszeiten am Raum, Ware in
den Auslagen und einer Kasse (Notiz 0025). Es fehlten:

- Bestand, der irgendwoher kommt. Leere Auslagen füllte der Platzhalter
  `restock_on_demand` beim Nehmen.
- Öffnung nach Personal. `StaffOnDuty` wirkte nur auf Kandidaten, nicht auf
  das Betreten.
- Randfall-Regel 1 (Projektplan, „Randfälle und Rückfallregeln“): letzter
  Einlass, Ladenschluss mit „Laden schließt“ und `ReturnGoods`, Personal
  bleibt bis zur leeren Schlange, niemand wird eingeschlossen.
- Lieferungen und Wareneinkauf als Außenwelt-Abfluss, Laufkundschaft als
  Außenwelt-Zufluss (Projektplan, „Geldflüsse“).
- Der Ruf bei Schichtbeginn (Notiz 0024, „Lücke bei Schichtbeginn“).

Es gelten dieselben Randbedingungen wie in den Notizen 0021, 0024 und 0025:
keine `HashMap`-Iteration, Zufall nur aus `AgentRng`, aller Zustand im
Hash, der Ereignissprung liefert dasselbe wie der Lauf Tick für Tick,
Enum-Varianten nur angehängt.

Zwei Befunde aus dem Code bestimmen den Schnitt:

- Das Maklerbüro ist eine Ladeneinheit ohne Personal. Eine Regel „ohne
  Personal geschlossen“ für alle `Shop`-Einheiten würde es schließen.
- Kopien des Viertels (`last_300`) teilen Einheits-IDs. Wer zum Dienst
  eines Betriebs zählt, muss deshalb auch über den Arbeitsort
  (`Role.workplace`) bestimmt werden.

## Entscheidung

**1. Betriebsdefinition.**

- Betriebstypen stehen in `content/businesses.ron` (`BusinessDef`):
  Sortiment mit Zielbestand und Versorgung (`Delivery(every_hours,
  lead_minutes)` oder `Produced`) und die Rollen des Personals.
- Eine Ladeneinheit verweist mit `business: Some("<id>")` darauf. Nur
  Einheiten mit Verweis sind Betriebe; das Maklerbüro und die Tafel bleiben
  bei ihren Öffnungszeiten.
- Preise kommen aus dem Warenkatalog (`goods.ron`), es gibt kein Preisfeld
  je Betrieb (O11).
- Der Kiosk führt neu Werkzeug (`tools`) und Ersatzteile (`spare_parts`)
  als Ware (Notiz 0010); die Selbstreparatur damit kommt mit 5.3.
- Ladeprüfung in `Registry::check` (Waren, Auslagen mit passendem
  `goods.take_*`, Herstellung über `ProduceGoods`, `shop.leave`).
  „Betrieb ohne Personal“ ist eine Validator-Warnung.

**2. Kundenfenster.**

- Je Betrieb und Tag gilt: Öffnungszeiten des Verkaufsraums geschnitten mit
  der Vereinigung der Dienste des passenden Personals (Rolle aus
  `staff_roles` und Arbeitsort in der Einheit).
- Gebaut wird einmal je Tag aus dem erzeugten, unverlängerten Tagesplan
  (`plan_business_day`, reine Funktion `customer_windows`), am letzten Tick
  des 04:00-Planfensters für morgen und beim Bevölkern für heute.
- Toleranz beim Öffnen 15 Minuten (`open_tolerance_minutes`, O19).
- Folge: Die Bäckerei schließt mit der Bäckerschicht. Ihre Öffnungszeit in
  `mini.ron` ist jetzt Mo–Sa 07:00–13:00, ohne Spätschicht (O1).
- Fenster tragen ihre Phase (`Open`, `Closing`, `Done`). Ein Neubau
  (Spawn oder Wegzug von Personal) behält beendete Fenster. Ein laufendes
  Fenster, dem das Personal fehlt, schließt im Folgetick.
- Zustand im Hash: `Businesses` (Tage, Fenster, Dienste, offene
  Bestellungen, ausgesetzte Lieferungen, gehaltenes Personal, Zähler).
- Abgeleitet und nicht im Hash: `BusinessCatalog`, `BusinessRules`,
  `CustomerHoursView`, `BusinessSchedule`.

**3. Zugang.** Ein Prädikat (`CustomerHours::admits`) mit drei Fällen:

- von außen betreten: bis zum letzten Einlass (15 Minuten vor Schluss,
  `last_entry_minutes`);
- innerhalb der Einheit bewegen: immer, ohne Uhr;
- Neues beginnen: bis zum Ladenschluss.

Dazu gilt:

- Die Wegsuche prüft jede Kante von ihrem Startort aus (`can_enter_from`).
- `AdmissionOpenOnArrival` prüft die Ankunft vom Ort des Kontexts aus und
  das Ende des Besuchs im Laden.
- Schlangen an Betriebsorten lassen ohne Uhr zu (`queue_access`). Wer
  ansteht, wird noch bedient. An Orten ohne Betrieb behalten Schlangen die
  Uhr.

Ergänzt Notiz 0008, „Zugang beim Betreten“.

**4. „Heute geschlossen“.**

- Nur, wenn kein Dienst im Plan steht oder das Personal wegzieht.
- Die 30-Minuten-Regel „Personal nicht erschienen“ des Projektplans kommt
  mit Aushilfe und Krankmeldung (4.8, 2.11) als Merker beim Betreten.
  *Nachtrag:* Krankmeldungen brauchen sie nicht (Notiz 0045, #57). Sie kommen
  3 Stunden vor der Schicht, und der Betrieb plant neu.
  Seit Notiz 0094 kommt dann meist eine Vertretung. Die allgemeine Regel gibt es nicht.
- `StaffOnDuty` bleibt unverändert. Es deckt „jemand anderes als die
  Käuferin“ ab; die Öffnung nach Personal trägt jetzt das Kundenfenster.

**5. Bestand und Lieferung.**

- Startbestand bis zum Ziel beim Bevölkern (`CreateReason::Initial`), ohne
  Buchung.
- Bestellung zur vollen Stunde je Ware, wenn der Rhythmus passt, rund um
  die Uhr (O12). Bestellt wird das Ziel minus dem Besitz des Betriebs (in
  Auslagen und unbezahlt getragen) minus offenen Bestellungen
  (`business_shortfall`).
- Lieferung als Fahrplan-Ereignis `lead_minutes` später, in dieser
  Reihenfolge: `Items::check`, Buchung `Wholesale` (nur positive Beträge),
  `Items::apply` (`CreateReason::Delivery`).
- Verteilt wird Stück für Stück auf die Auslage mit dem kleinsten Bestand
  (O13). Auslagen werden bei Bedarf aus `ObjectsByPlace` gelesen. Ohne
  Auslage wird nicht bestellt.
- Eine leere Auslage ist ausverkauft (`OutOfStock`): Tasks, die die Ware
  nehmen, sind keine Kandidaten.

**6. Backen.**

- `oven.bake` erzeugt Brot und Frühstück (`ProduceGoods`, O4), höchstens
  bis zum Fehlbestand, verteilt wie die Lieferung
  (`CreateReason::Produced`).
- Die Zutaten kosten den Einkaufspreis an den Großhandel
  (`BookingPurpose::Ingredients`).
- `ProduceGoods` zählt als Waren-Effekt, aber nicht als Warenwechsel. Backen
  bleibt damit impliziter Kandidat, aber nur bei Fehlbestand.
- `StockFull` gibt es nur beim Start (`production_blocked` in
  `check_contract`), nie im Abschluss. Ein zweiter Bäcker schließt bei
  vollem Bestand ohne Ware, Buchung und Malus ab.
- Damit beide Bäcker auch ohne Backen Pflichtarbeit haben, gibt es eine
  zweite Theke `bakery_counter_2` (O8).

**7. Laufkundschaft.**

- Um 23:00 (absoluter Takt), nur an Tagen mit Öffnungsminuten, einmal je
  Tag (`walk_in_done`).
- Fester Zufluss (`BookingPurpose::WalkIn`) aus `balance.ron`: 260 € für
  die Bäckerei, 220 € für den Kiosk (O2). *Nachtrag:* Die Bäckerei bekommt seit
  Notiz 0063 290 €, damit sie sich eine Aushilfe leisten kann.
- Pauschaler Abgang, je Ware höchstens der Bestand, als `Depart` oder
  `DepartPart` mit `DepartReason::WalkIn`: Bäckerei 30 Brot und
  15 Frühstück, Kiosk 15 Imbisse, 1 Werkzeug, 1 Ersatzteil.
- Die Laufkundschaft ist nur Kulisse, es gibt keine sichtbaren Agenten von
  außen (O17).
- *Nachtrag:* Seit Notiz 0046 kauft sie außerdem stündlich Getränke mit Pfand.

**8. Ladenschluss.**

- Zum Schluss geht das Fenster von `Open` auf `Closing`. `close_shop` kehrt
  die Einheit einmal je Betrieb aus:
  - `InterruptedBy` mit `EventKind::ShopClosing` (Priorität 100) und
    Abbruch `Aborted(ShopClosing)` ohne Malus, direkt und nicht über
    `deliver` (O15);
  - unbezahlte Ware geht genau einmal über `ReturnGoods` zurück;
  - Untätige werden im Folgetick geweckt.
- Ausgenommen sind `shop.leave`, Reisende ohne offene Rückgabe und der
  Spieler. Solange Personal im Dienst ist, gilt das auch für Kundschaft in
  der Schlange oder an der Kasse der Einheit.
  *Nachtrag:* Der Spieler ist nur ausgenommen, solange er von Hand gesteuert wird (Notiz
  0058), dazu Handwerker mit Auftrag (0028) und wen der Spieler gerade bedient (0061).
- **Weg hinaus:** Wer nach Schluss ohne Task im Laden steht, bekommt den
  Task `shop.leave` (`GoTo` zum nächsten Ausgang der Einheit) erzwungen,
  ohne Bewertung (`must_leave`).
- **Vorabbruch nach der Uhr:** Liegt der nächste Schritt eines Tasks im
  geschlossenen Laden, bricht `run_steps` ihn vorab mit „Laden schließt“
  ab, unabhängig von Phase und Binding.
- `Closing` wird `Done`, sobald niemand mehr zu bedienen ist.
- Ein Ladenschluss-Abbruch zählt im Report dreifach, und das ist gewollt
  (M10):
  - `unterbrechungen` unter Priorität 100;
  - `abbrueche` unter „Laden schließt“;
  - je Betrieb `ladenschluss_gekehrt` (bis Notiz 0052
    `ladenschluss_abbrueche`). Diese Zahl zählt alle Gekehrten,
    auch Untätige ohne Task.

**9. Schichtverlängerung** (ändert Notiz 0016, „Feierabend“).

- Ab dem letzten Einlass wird Personal gehalten, solange Kundschaft in der
  Einheit ist oder in ihrer Schlange oder an ihrer Kasse steht.
- Das Halten hat keine Ortsbedingung und wird im 5-Minuten-Takt um
  `hold_minutes` (10) erneuert.
- Das Halten verschiebt das Ende des Arbeitsblocks im lebenden Tagesplan
  (`DayPlan::set_work_end`). Die Aktionswahl sieht den Dienst also wie
  jeden anderen (O5).
- Freigabe beim Übergang zu `Done`:
  - das Ende auf das ursprüngliche Planende oder die angebrochene Minute, je nachdem, was
    später ist;
  - die Folgeblöcke wie im erzeugten Plan;
  - ein Weckruf im Folgetick;
  - `extension_minutes` misst die Verlängerung.
- Das Kundenfenster liest den unverlängerten Plan. `ShiftAttendance` misst
  die Verlängerung nicht mit.

**10. Ruf bei Schichtbeginn.**

- Jeder Dienstbeginn ist ein Fahrplan-Term. Personal, das dann schon in der
  Einheit steht, wird über `touch_unit` gerufen.
- Damit ist die Lücke aus Notiz 0024 geschlossen.

**11. Ende von `restock_on_demand`.**

- Feld, Methode, Zweig in `plan_effects` und dessen Parameter `rules` sind
  gelöscht. Der Abschnitt `goods` in `balance.ron` bleibt leer stehen
  (für 2.15).
- `CreateReason::Restock` bleibt als reservierte Kennung 0.
- Bestand entsteht nur durch Startbestand, Lieferung und Backen. Er
  verschwindet nur durch Kauf und Verzehr, Laufkundschaft und Wegzug.
  *Nachtrag:* Seit Notiz 0046 kommt Leergut dazu; es geht an den Großhandel zurück.
- Ersetzt den Platzhalter aus Notiz 0025.

**12. Erwartung und Kennzahlen.**

- **`Expectation::ClosingTime { max_minutes_after_close }`** (Regel
  „Ladenschluss“):
  - meldet je Betrieb und Schluss, wer nach Schluss plus Frist noch ohne
    Dienst im Laden ist;
  - prüft um 03:00, dass niemand eingeschlossen ist;
  - streng, ohne Ausnahme für Wartende (O3).
  - `mini_7_tage` prüft sie mit 15 Minuten, `last_300` ebenfalls (O18).
- **Kennzahlen je Betrieb und Tag:** `laufkundschaft_cent`,
  `wareneinkauf_cent`, `geoeffnet_min`, `heute_geschlossen`,
  `schichtverlaengerung_min`, `ladenschluss_gekehrt`,
  `restkunden_max_min`.
- **Kennzahlen je Ware:** `bestand_stueck`, `geliefert_stueck`,
  `gebacken_stueck`, `laufkundschaft_stueck`, `ausverkauft_min`.
- **Wareneinsatz:** `wareneinkauf_cent` ist der Einkauf (Lieferungen und
  Zutaten), nicht der Einstandswert der verkauften Ware (O6, Abweichung vom
  Wort „Wareneinsatz“ im Issue).

**Festlegungen O1–O19** (Entwurf #51, Abschnitt 16; Peter hat den
Empfehlungen nicht widersprochen):

| # | Frage | Festlegung |
| --- | --- | --- |
| O1 | Bäckerei schließt mit der Bäckerschicht | Mechanismus so; `mini.ron` Mo–Sa 07:00–13:00, keine Spätschicht |
| O2 | Laufkundschaft | fester Tagesbetrag und pauschaler Abgang um 23:00, nur an Öffnungstagen; 260 € (Bäckerei), 220 € (Kiosk) |
| O3 | `ClosingTime` streng oder mit Ausnahme | streng; `restkunden_max_min` zeigt, ob es eng wird |
| O4 | Frühstück gebacken oder geliefert | gebacken: `oven.bake` erzeugt Brot und Frühstück |
| O5 | Schichtverlängerung | über den Tagesplan (`set_work_end`) |
| O6 | Wareneinsatz | als Einkauf, `wareneinkauf_cent` |
| O7 | Abbruchgrund „ausverkauft“ | nein, `ContractFailed` mit Malus wie bisher |
| O8 | Pflichtarbeit der Bäcker ohne Backen | zweite Theke `bakery_counter_2` |
| O9 | `groceries` im Kiosk | nein, mit #52 |
| O10 | Lieferausfall als Szenario-Feld | nein, Testhaken `suspend_deliveries_for_test` |
| O11 | Preise je Betrieb | nein, Katalogpreise |
| O12 | Bestellung nur zu Öffnungszeiten | nein, rund um die Uhr |
| O13 | Ziel von Lieferung, Backen und Startbestand | Auslage mit dem kleinsten Bestand, Gleichstand kleinste `ObjectId` |
| O14 | Präsenzfrist für „heute geschlossen“ | entfällt, kommt mit 4.8/2.11 |
| O15 | `ShopClosing` über `deliver` | nein, direkter Abbruch |
| O16 | Fenster für jede Ladeneinheit | nur mit Betriebsverweis |
| O17 | Laufkundschaft sichtbar | nein, nur Kulisse |
| O18 | `ClosingTime` auch in `last_300` | ja, eigener Commit nach dem Löschen von `restock_on_demand` |
| O19 | Fensterbeginn kurz nach Öffnungszeit | Toleranz 15 Minuten |

## Bewusste Abweichungen

Vom Issue-Text:

- **„Wareneinsatz“** ist der Einkauf (O6), siehe oben.
- **„Personal nicht erschienen“** (30 Minuten) fehlt (O14). „Heute
  geschlossen“ folgt nur aus dem Plan und dem Wegzug.
- **Die Bäckerei öffnet nur bis 13:00** (O1). Das ist eine Folge von
  „geöffnet nur mit Personal im Dienst“, keine eigene Regel.

Vom Entwurf (Auswahl; alle stehen in den Commit-Nachrichten und im Pull
Request):

- **Neubau mitten im Tag:** Beendete Fenster bleiben. Ein laufendes Fenster
  ohne Personal endet im Folgetick (`closes = now + 1`). Frische Fenster
  beginnen frühestens am Ende behaltener Fenster. Der Entwurf klemmte jedes
  frische Fenster auf `now + 1`; damit wäre ein längst beendetes Fenster
  wieder geöffnet worden.
- **Bau-Tick:** Er ist ein eigener Fahrplan-Term. `next_day_plan_window_tick`
  gilt nur, solange es Rollenagenten gibt.
- **Phase `Closing` im Fahrplan:** Solange ein Fenster in `Closing` steht,
  nennt `Businesses::next_event_tick` den Tick `now`; der Ereignissprung geht
  dann Tick für Tick wie der volle Lauf. Sonst konnte ein Eingriff außerhalb
  des Zeitplans (Wegzug der letzten Wartenden) die Freigabe im
  Ereignissprung verzögern (Review; Test
  `despawn_during_closing_matches_fast_path`). Die Phase dauert nur, solange
  jemand zu bedienen ist.
- **`closed_days`** zählt beim Bau des Tages. `heute_geschlossen` kommt
  deshalb aus dem Öffnungsplan des Tages (`business_closed_on`), nicht aus
  einer Differenz.
- **`suspended` liegt im Hash.** Ausgesetzte Lieferungen sind Zustand; nur
  der Setter ist Testhaken. Ein Feld hinter `cfg` hätte den Hash je nach
  Build verändert.
- **Ohne Auslage kein `debug_assert`:** Es entsteht still nichts, weil
  Fixtures ohne Auslagen das so brauchen.
- **Reihenfolge in `business_tick`:** Jeder Schritt läuft über alle
  Betriebe nach `AccountId`, nicht je Betrieb alle Schritte. Beides ist
  deterministisch.
- **Auslagen werden markiert:** auch nach Backen und Laufkundschaft
  (`touch_object`), nicht nur nach der Lieferung.
- **`close_shop`** läuft einmal je Betrieb über die ganze Einheit.
  `unit_exits` wird bei Bedarf berechnet.
- **Kein Kandidatentext im `DecisionLog`:** `shop.leave` wird ohne
  Kandidatenzeile gewählt. Der Monitor zeigt „Laden schließt: verlassen“
  über `outcome_text`.
- **Freigabe je Betrieb:** Halten und Freigabe laufen je Betrieb, nicht je
  Fenster. Der Weckruf geht nur an gehaltenes Personal ohne laufende
  Interaktion.
- **Spieler halten das Personal:** Die Halte-Bedingung zählt auch Spieler
  in der Schlange oder an der Kasse der Einheit; der Entwurf nahm Spieler
  aus (mit Notiz 0050 entschieden, siehe Folgen).
- **`restkunden_max_min`** wird an Haltepunkten gemessen: bei `closes + 1`
  Tick, an den Prüfticks der Erwartung und im 10-Minuten-Raster. Die
  Verfeinerung über Ereignisse fehlt.
  *Nachtrag:* Seit Notiz 0052 jede Minute nach Schluss.
- **ClosingTime-Meldungen** nennen Agenten wie die übrigen Regeln
  (`agent#N (Rolle)`).
- **Monitor-Arm erst in 8a:** Das erzwungene `shop.leave` wird erst seit dem
  Content-Commit mit seiner Entscheidung verknüpft (`is_forced_leave`).

Zu Notiz 0025 und #49-Final:

- **Neu bewertet:** Personalessen im harten Arbeitsblock zählt als
  Schichtzeit (E2). Das senkt das Risiko „Bäcker ohne Arbeit“, hebt es aber
  nicht auf: Das Essen deckt nur einen Teil der Schicht. O8 bleibt deshalb.
  Die Gegenprobe ohne `bakery_counter_2` (Sonde, Seed 1) ergab nur 26 %
  Schichtzeit.
- **Unberührt:** Die zweiten Personaltische und die Kühlschränke berühren
  #51 nicht. Vorrat im Kühlschrank geht ab, wenn der ganze
  Haushalt wegzieht (`depart_with`), und zählt nie zum Betrieb; Personaltische sind keine Auslagen.
- **Zwei Auslagentypen bleiben** (`bakery_display`, `kiosk_display`). Das
  Sortiment steht in `businesses.ron`, die Ladeprüfung hält beides
  zusammen.

## Alternativen

- **Fenster und Ladenschluss für jede Ladeneinheit.** Verworfen: Das
  Maklerbüro hätte kein Personal und wäre immer zu (O16).
- **Präsenzprüfung „Personal nicht erschienen“ als Stichprobe.**
  Verworfen: Der Projektplan bindet die Frist an die Aushilfe.
- **Schichtverlängerung als eigene Lesart an mehreren Stellen.** Verworfen
  (O5): Der Tagesplan ist die eine Quelle für Dienst und Aktionswahl.
- **Spätschicht in der Bäckerei** (O1). Verworfen: Sie ändert Lohnkosten
  und Snapshots ohne Not.
- **Staff-Slot „Auslage einräumen“ oder Backen über das Ziel** (O8).
  Verworfen zugunsten der zweiten Theke: Das ist reiner Content, und die
  Kasse bedient zwei Kundinnen gleichzeitig.
- **`EventKind::ShopClosing` über `deliver`** (O15). Verworfen: Ein
  Ereignis kann abgelehnt werden, der Ladenschluss nicht.
- **Eigener Abbruchgrund „ausverkauft“** (O7). Vorerst nicht: Bestellung
  stündlich und Backen laufend machen einen Ausverkauf auf dem Weg selten.
  Auf Seed 1 ist `ausverkauft_min` an allen Tagen 0.
- **Schlange ohne Uhr überall.** Verworfen: Tafel und Maklerbüro behalten
  die Uhr. Ohne Halten des Personals stünden Kundinnen im geschlossenen
  Laden.

## Folgen

- **Verhalten in `mini`** (Release, `mini_7_tage`, Seed 1, gegen main
  4099b3d):
  - Alle 7 Erwartungen erfüllt, vorher alle 6.
  - Die Bäckerei ist Mo–Sa je 355–360 min offen, der Kiosk 600 min.
  - Schichtverlängerung der Bäckerei 0–6 min je Tag.
  - `restkunden_max_min` höchstens 10 (Auflösung des Rasters).
  - `ladenschluss_abbrueche` 2 je Tag, samstags 5. Das sind gekehrte
    Untätige; ein echter Abbruch mit `ShopClosing` kommt auf Seed 1 nicht
    vor, über die Seeds 1–36 genau einmal. Belegt ist er durch Tests im
    Testviertel (`closing_returns_goods_once_and_customer_leaves` mit
    `close_at`, `shop_closing_abort_matches_fast_path` über den Fahrplan
    nach Wegzug des Bäckers).
  - **„Mitakteur fehlt“ durch die zweite Theke (O8):** Über die Seeds 1–36
    gibt es 57 Abbrüche „Mitakteur fehlt“ in 32 Läufen, in der Basis 0, ohne
    `bakery_counter_2` ebenfalls 0 (dann verletzen alle Läufe aber
    `ShiftAttendance`). Ursache: Der Ruf gilt je Theke (`CallKey` mit
    Objekt). Kommt eine zweite Kundin, ruft die Schlange den anderen Bäcker
    an `bakery_counter_2`; er bricht dafür `oven.bake` ab. Nimmt der erste
    Bäcker die Kundin an `bakery_counter_1`, wird der Ruf zurückgezogen, ein
    schon angenommener Ruf wird aber trotzdem angetreten (Notiz zu #48,
    verworfene Alternative 1). Der gerufene Bäcker wartet dann
    `partner_wait_minutes` (10 min) an der leeren Theke und bricht mit
    „Mitakteur fehlt“ ab. Kosten je Fall: ein abgebrochenes Backen und rund
    10 Minuten Leerlauf. Das Warten ist `checkout.pay` mit Pflicht-Tag und
    zählt in `ShiftAttendance` als Arbeit; die Kennzahl sieht es nicht.
  - Laufkundschaft 260 € bzw. 220 € je Öffnungstag.
  - `ausverkauft_min` ist über die Seeds 1–36 an allen Tagen für alle
    Waren 0, auch für Frühstück zwischen 07 und 09 Uhr.
- **Schichtzeit** (Anteil Pflicht, Mo–So):
  - Bäcker 98/98/98/98/97/99/99 bzw. 94/99/97/96/99/94/100 (vorher
    94–100);
  - Verkäufer 95 bzw. 95–96.
  - Über die Seeds 1–36 sind alle 36 Läufe grün. Das Minimum der Bäcker
    liegt bei 92 % (vorher 94 %), das der Verkäufer bei 92 % (vorher
    92 %).
  - Das Hunger-Minimum stieg von 3,1 auf 12,1.
- **Frühstücke je Tag Mo–Sa:** vorher 9/11/10/8/13/17, jetzt 7/10/9/13/11/13.
- **Kontostände** (14 Tage, Seed 1): Die Bäckerei steht nach dem Zahltag
  bei 5556,10 € (Tag 14: 6662,20 €), der Kiosk bei 5574,60 € (Tag 14:
  6703,60 €). Beide liegen über dem Start von 5000 €; vorher waren es
  4207,90 € bzw. 4347,00 € nach dem Zahltag (Tag 14: 4438,50 € bzw.
  4656,00 €).
- **Wochensaldo:** Ohne die Marge der Bewohner bleibt er positiv
  (Bäckerei +98 €, Kiosk +100 €, Test `walk_in_covers_wages_and_goods`).
- **Snapshots:**
  - `tagesablauf_baker`: Der Bäcker bedient an zwei Theken, backt nur bei
    Fehlbestand und isst nach der Schicht am Kiosk.
  - `tagesablauf_retiree`: Der Imbiss gelingt mit Bestand, ein Essen in der
    Bäckerei um 13:28 entfällt, weil sie um 13:00 schließt.
  - `tagesablauf_commuter` ist unverändert.
- **Hashes:**
  - `mini_7_tage` Tag 1–7: vorher `a0113678a944ecf9` /
    `e06a1a7487c2df70` / `f2bc41053ce24ef1` / `5fa3a38c1a4b4fbd` /
    `2ff45c7b91c7598a` / `c6ed8e1ef1efafaa` / `0c556764e369f755`, jetzt
    `784be57bab7380ed` / `75c00f5b9c4a9d73` / `a68abc8ac658daec` /
    `89738a9dbb0a37d4` / `cd48849121720213` / `1ce9660eeee78837` /
    `dc41f0335484778b`.
  - `last_300` Tag 13/14: vorher `d6e28ab1475bd35c` /
    `e53f90a1ca34897d`, jetzt `3b42e0607d2df2a6` / `8c7060b0c81c349f`,
    mit und ohne `ClosingTime` gleich.
- **Laufzeit** (`last_300`, Release, 3 Läufe im Wechsel, Median):
  - `--perf days` 25,49 s → 27,02 s (+6 %);
  - `--perf ticks` 26,39 s → 30,63 s (+16 %), vermutlich durch
    `Businesses::next_event_tick` je Aufruf; nicht profiliert.
  - Ein Lauf ohne Ereignissprung (Entwurf M11) ist über die Kommandozeile
    nicht möglich und wurde nicht gemessen.
- **`last_300` mit `ClosingTime(15)`** ist grün. Die Hashes sind gleich,
  `restkunden_max_min` höchstens 11 min; nur diese Kennzahl wird mit den
  zusätzlichen Haltepunkten feiner.
- **Offene Punkte für später:**
  - **Laufende Pflicht-Interaktion bei der Freigabe.** Sie endet erst am
    gehaltenen Blockende, bis zu `hold_minutes` nach dem neuen Planende, und
    zählt nicht in `extension_minutes`. Ob sie gekürzt wird, ist offen.
    *Nachtrag:* erledigt mit Notiz 0052.
  - **Halten Spieler das Personal?** Ein Spieler in der Schlange oder an
    der Kasse hält heute das Personal, der Entwurf nahm Spieler aus.
    Entschieden in Notiz 0050: Es bleibt so, und wer ansteht, wird bedient.
  - **`ladenschluss_abbrueche`** zählt Gekehrte, auch Untätige. Der Name
    passt nicht ganz.
    *Nachtrag:* erledigt mit Notiz 0052.
  - **`restkunden_max_min`** hat die Auflösung der Haltepunkte (meist
    10 min).
    *Nachtrag:* erledigt mit Notiz 0052.
  - **Monitor:** `is_forced_leave` erkennt jede Entscheidung ohne Wahl, die
    einen Task beginnt, als Ladenschluss. Ein zweiter erzwungener Task
    bräuchte ein eigenes Merkmal.
    *Nachtrag:* erledigt mit Notiz 0067, `Decision.forced` nennt den Task.
  - **`GoodsRules`** ist nach dem Ende von `restock_on_demand` eine leere
    Hülle; 2.15 (Tragkapazität) füllt oder entfernt sie.
    *Nachtrag:* Sie ist weiter leer, die Tragkapazität steht in `ItemRules`.
  - **Zurückgezogener Ruf an der zweiten Theke:** Der gerufene Bäcker
    sollte umkehren, wenn die Kundin anderswo bedient wird, statt
    10 Minuten am Slot zu warten (oder der Ruf geht je Schlange statt je
    Theke). Das berührt die Entscheidung aus #48 und ändert Hashes und
    Snapshots; als Folge-Issue vorgesehen.
    *Nachtrag:* erledigt mit Notiz 0052.
  - **Echte Ladenschluss-Abbrüche im Viertel** sind selten (siehe oben).
    Den Weg mit Rückgabe im Viertel prüfen nur Fixtures und erzwungene
    Proben.
  - **Lieferausfall:** Getestet sind Ausverkauft-Minuten, keine Bestellung
    und die Wiederaufnahme. „`kiosk.snack` ist dann kein Kandidat“ hat
    keinen eigenen Test.
    *Nachtrag:* erledigt mit Notiz 0052.
  - **Später:** Aushilfe und „nicht erschienen“ (4.8, 2.11), Betrieb im
    Minus (2.14), Laufkundschaft je Stück und Pfand (2.15, #79), Vorräte
    `groceries` im Kiosk (#52).
    *Nachtrag:* Aushilfe (0094), Pfand (0046) und `groceries` (0027) sind umgesetzt.
