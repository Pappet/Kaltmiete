# 0027 – Haushaltsaufgaben, Vorrat, Tafel und Notunterkunft

- **Status:** angenommen
- **Datum:** 2026-12-17
- **Phase:** 2 (M2, Aufgabe 2.6, Issue #52)
- **Ergänzt durch:** 0032 (#105: Ausschluss nach der Frist nur für die
  Neuverteilung, Wiedervorlage untätiger Zuständiger, Deckung bis zum
  nächsten Fenstertag, Startvorrat bis zum ersten Fenstertag, Kiosk
  `groceries` Ziel 160)

## Kontext

Bis #51 kochte jeder Bewohner am Herd aus dem Nichts. Der Kühlschrank aus
#49 (Notiz 0025) nahm nur Brot auf, `groceries` stand in keinem Sortiment.
Es gab keine gemeinsamen Aufgaben im Haushalt. Wer kein Geld hatte, hatte
zwar die Sozialleistung aus 2.4 (Notiz 0019), aber keine Tafel. Die
Notunterkunft stand nur Wohnungslosen offen (`HomelessOnly`, Notiz 0017),
auch wenn das eigene Bett kaputt war.

Projektplan, „Randfälle und Rückfallregeln“:

- **Regel 2 (Haushalts-Koordination):** Haushaltsaufgaben mit genau einer
  zuständigen Person, verteilt um 04:00. Spontaner Bedarf erzeugt eine
  offene Aufgabe, die das erste Mitglied in der Auflösungsphase bekommt.
  Wer die Frist verpasst, gibt die Aufgabe ab.
- **Regel 3 (Mittellose Bewohner):** Sozialleistung, Tafel und
  Notunterkunft tragen die Szenario-Erwartung zu den kritischen
  Bedürfnissen auch ohne Geld.

Fragen aus #61: Q6, Q16, Q32, Q34. Es gelten dieselben Randbedingungen wie
in den Notizen 0021, 0024, 0025 und 0026:

- keine `HashMap`-Iteration;
- Zufall nur aus `AgentRng` (die Verteilung nutzt gar keinen);
- aller Zustand im Hash;
- der Ereignissprung liefert dasselbe wie der Lauf Tick für Tick;
- Enum-Varianten nur angehängt.

## Entscheidung

**1. Vorrat ist Ware.**

- Vorrat sind Posten aus #49 mit dem Tag `pantry` im `food_store`-Objekt
  der Wohnung (Kühlschrank). Er gehört dem Haushalt.
- Gekocht wird mit Ware, die den Tag `ingredient` trägt:
  - `groceries` (Kiosk, 2,50 €, O1);
  - `food_parcel` (Tafel).
- Brot trägt jetzt `pantry`, aber nicht `ingredient`. Es zählt also nicht
  als Vorrat zum Kochen (`bread_is_not_counted_as_pantry`).
- Kochen ist ein Zwei-Schritt-Task `food.cook`: `pantry.take` (neuer Effekt
  `TakeOwnGoods`, eine eigene Portion in die Tasche, mit Binding), dann
  `stove.cook` (`ConsumeTag("ingredient")`). Grund: `ConsumeTag` sieht
  keinen Kühlschrank.
- Eine geholte Zutat, die übrig bleibt, verbraucht das nächste
  `stove.cook`.
- Kochen gilt je Person: eine Portion, eine Mahlzeit, ein Mitglied (O15).
- `stove.cook` gilt nur für NPCs. Der Spieler kocht bis 4.1 über
  `stove.cook_player` ohne Zutat und mit den alten Werten (O5).
- `pantry.put_away` bringt getragene eigene Vorratsware in den Kühlschrank
  (`pantry.store` nimmt Ware mit Tag `pantry`).

**2. Haushaltsaufgaben.** Neues Modul `city_sim::household`.

- **Arten:**
  - `HouseholdKind::Groceries`: Task `household.groceries`, Kiosk,
    `TakeGoodsForPantry` + Kasse + Heimweg + `pantry.store`;
  - `HouseholdKind::FoodBank`: Task `household.food_bank`.
- Eine Art ist nur aktiv, wenn ein Task mit `household: Some(<art>)`
  existiert. Ohne Haushalts-Task kehrt `household_tick` sofort zurück
  (`mini_without_household_tasks_stays_default`).
- **Höchstens eine aktive Aufgabe je Haushalt** und höchstens zwei
  erledigte je Tag (`max_chores_per_day`, Folgekauf nach Teilmenge).
- **Auslöser:** Der Vorrat deckt nicht bis zur nächsten Öffnung des
  Ortes. Bedarf je Mitglied: 3 Portionen am Tag (O16) plus 2 Reserve.
  `cover_days` nach Wochentag, ohne Zuständige 1 Tag mehr
  (`open_extra_days`). Ziel gekappt auf 12 je Mitglied.
  *Nachtrag:* Seit Notiz 0032 (#105, 1A) gilt: Hat heute kein Mitglied ein
  Fenster, kommt aber in den nächsten 7 Tagen ein Fenstertag, entsteht
  keine Aufgabe, weder um 04:00 noch spontan, auch nicht im Rückfall
  Tafel → Kiosk.
  - Am Fenstertag deckt die Aufgabe bis zum nächsten Fenstertag.
  - Den Satz 3 je Mitglied gibt es nur bis zur nächsten Öffnung, danach 1
    (`extended_daily_portions_per_member`).
  - Für `b_flat_6` samstags ergibt das Auslöser 22 und Ziel 26. Die Kappe
    12 je Mitglied gilt je Gang (`TakeGoodsForPantry`); über 24 kommt ein
    Folgekauf.
  - Die Tage bis zum nächsten Fenstertag kommen aus den erzeugten
    Tagesplänen und den statischen Öffnungszeiten.
  - Ohne Fenstertag in 7 Tagen bleibt es bei `open_extra_days`.
- **Verteilung um 04:00:** Gezählt wird nur, wer heute im passenden
  Planblock mindestens 60 Minuten Zeit hat, während der Ort offen ist,
  und zwar erst 30 Minuten nach dem Arbeitsblock. Rang: Verfügbarkeit,
  Rolle, Gewissenhaftigkeit, `AgentId`, ohne Zufall. Kann niemand
  zuständig werden, ist die Aufgabe offen.
- Die Tafel geht vor, wenn der Haushalt berechtigt ist und die Tafel heute
  offen hat.
- **Sichtbarkeit statt Strafe:** Den Task hat nur die Zuständige als
  Kandidaten (`may_take`), ab 30 Minuten vor ihrem Fenster. Eine offene
  Aufgabe sieht jedes nicht ausgeschlossene Mitglied.
  *Nachtrag:* Seit Notiz 0032 (#105, E10) sieht eine offene Aufgabe jedes
  Mitglied, auch ein ausgeschlossenes. Der Ausschluss sperrt nur noch die
  Neuverteilung.
- **Anspruch:** Gleichzeitige Bewerbungen auf eine offene Aufgabe löst
  `resolve_household_claims` vor den Slot-Ansprüchen nach
  `(Ankunft, AgentId)` auf. Wer verliert, fällt aus der Slot-Auflösung
  und bekommt `DecisionOutcome::ChoreTaken`.
- **Lebenszyklus:**
  - `InProgress` erst nach erfolgreichem `begin_task`;
  - `Done` bei der Buchung in `record_goods` (Kasse bezahlt bzw. Ware der
    Tafel erhalten);
  - die Freigabe am gemeinsamen Ausgang `drop_task` (`on_task_dropped`).
  - Ein Abbruch vor der Buchung verteilt neu und schließt die Abbrechende
    für den Tag aus. Danach bleibt die Aufgabe erledigt, und die Ware geht
    über `pantry.put_away` heim.
  - Der Abbruchmalus bleibt bei der Abbrechenden (O11).
- **Frist:** Beginn bis höchstens 120 Minuten nach Fensterbeginn, mindestens
  60 Minuten. Verpasst die Zuständige sie, prüft `check_deadlines` zuerst
  die Erreichbarkeit wie die Freigabe: Ist die Art nicht mehr erreichbar,
  verfällt die Aufgabe ohne Ausschluss (siehe Abweichungen). Sonst wird neu
  verteilt, wenn ein anderes Mitglied noch ein Fenster von mindestens
  30 Minuten hat (die Hälfte von `min_window_minutes`), oder die Aufgabe wird
  offen oder verfällt. Die Frist selbst endet möglichst 60 Minuten vor der
  letzten Startzeit (`reassign_slack_minutes`).
  *Nachtrag:* Seit Notiz 0032 (#105, E10) wird sie offen, solange bis zur
  letzten Startzeit noch `min_remaining_minutes` bleiben, auch wenn alle
  Mitglieder ausgeschlossen sind (`someone_left` entfällt). Vorher
  verfielen Einpersonenhaushalte und `b_flat_6` samstags an der ersten
  verpassten Frist. Der Wert steht seit Notiz 0048 in `balance.ron`,
  Abschnitt `household`.
- **Verfall:** `NoOneAvailable`, `ClosedForToday`, `CannotAfford` oder
  `NotEligible` (die beiden letzten ohne Ausschluss, bei der Freigabe wie
  an der Frist). Eine verfallene Art kommt am selben Tag nicht wieder
  (`tried`, O13); die andere Art darf folgen, auch für dieselbe Person.
- **Spontaner Bedarf:** Fällt der Vorrat im Lauf des Tages unter den
  Auslöser, entsteht eine offene Aufgabe, auch am Zahltag um 08:00.
- **Weckruf:** Untätige Zuständige werden beim Zuweisen und Öffnen und
  30 Minuten vor dem Fenster geweckt, nur früher, nie später, nie
  Spieler.
  *Nachtrag:* Seit Notiz 0032 (#105, E11) gilt außerdem: Findet eine
  Zuständige mit zugewiesener Aufgabe, die sie jetzt nehmen darf, keinen
  Kandidaten, wartet sie höchstens `assigned_idle_recheck_minutes` (5)
  statt 10–60 Minuten.
- **Bewertung:** Pseudo-Bedürfnis `household` (Gewicht 1 + 0,4 c,
  Dringlichkeit aus der Frist). Geldkosten in der Bewertung gekappt
  (`decision.household_money_cost_cap`). Vorprüfungen vor der Schätzung:
  `may_take`, `food.cook` nur mit Vorrat, `pantry.put_away` nur mit
  getragener Ware.
- **Zustand im Hash:** `HouseholdChores` (Tagesdatensatz je Haushalt mit
  Aufgabe, Status, Zuständiger, `tried`, `excluded`, `done`, `unreliable`;
  Zähler). Abgeleitet und nicht im Hash: `ChoreRules`.

**3. Tafel.**

- Ort ist der Raum `food_bank` (Di/Do/Sa 10:00–14:00) mit zwei Ausgaben
  `food_bank_counter_1/_2`. Objekttyp `food_bank_counter`, Modell
  `props/shop/food_bank_counter.glb`, ein Kundenplatz, kein Personal.
- `foodbank.take` hat die Bedingung `FoodBankEligible`: Die Kasse liegt
  unter 50 € je Mitglied (O2). Der Effekt ist
  `ReceiveGoods(food_parcel, 12 je Mitglied)`.
- Ausgegeben wird bis zum Ziel. Die Ware entsteht als protokollierter
  Zufluss von Ware (`CreateReason::FoodBank`) und gehört dem Haushalt.
  Kein Geld fließt.
- `food_parcel` hat den Nennpreis 2,50 €, `purchase_price` 0, steht in
  keinem Sortiment und trägt die Tags `ingredient`, `pantry` und
  `food_bank`.
- Nur Haushalte sind berechtigt, keine Obdachlosen (O3). *Nachtrag:* Haushalte ohne Wohnung
  bekommen essfertige Portionen (Notiz 0070).
- Gezählt wird `ChoreCounters.food_bank_portions` je Haushalt; die Summe
  ist gleich `created[(food_parcel, FoodBank)]`.

**4. Notunterkunft bei fehlender oder kaputter Wohnung** (erweitert Notiz
0017).

- Neue Zugangsregel `AccessRule::HomelessOrLacking { stay, pass }` mit
  `AccessPurpose` aus #51.
  - `Activity` (Aufenthalt) nur mit einem Mangel aus `stay`.
  - `Move` (Durchgang) auch mit einem Mangel aus `pass`.
  - Ohne Wohnung ist beides immer frei.
  - Aus einem Notunterkunftsort heraus und innerhalb ist `Move` immer
    erlaubt. Niemand wird eingeschlossen, auch nach der Reparatur nicht.
- **Mangel** (`home_lacking`):
  - Ein Bedürfnis-Tag ist in der Wohnung nur mit Objekten vorhanden, die
    `broken` tragen.
  - Bei `per_member` gibt es weniger heile Objekte als Mitglieder. Betten
    werden je Mitglied gezählt, weil sie niemandem gehören (O12).
  - Ein fehlendes Objekt zählt nur bei Pflicht-Tags aus `validation.ron`.
- `mini.ron`:
  - `shelter_dorm`: `stay` = `sleep_place` je Mitglied, `pass` =
    `toilet`/`shower`.
  - `shelter_bath`: `stay` = `toilet`/`shower`. Das Bad liegt hinter dem
    Schlafsaal (O6).
  - Die Dusche trägt zusätzlich den Tag `shower`.
- Im Rust-Code steht kein Tag. Dass #54 `water` ergänzt, ist eine reine
  Content-Änderung in `mini.ron` (Test
  `home_lacking_counts_members_required_and_present`).
- Kein Zwischenspeicher: `home_lacking` wird je Bewertung berechnet.
  Abgeleitet und nicht im Hash: `ShelterNeeds`.

**5. Startwerte und Rollen je Wohnung.**

- `UnitDef.start` (`HouseholdStartDef { balance, pantry_per_member }`)
  und im Szenario `households: { "<einheit>": (members, balance,
  pantry_per_member) }`. Angewandt vor `copy_district`, also in jeder
  Kopie.
- **Kein Szenario-Einkommen als Betrag (O7):** Einkommen 0 entsteht über
  `members` mit Rollen ohne Einkommen. Das ändert auch den Tagesplan; für
  „Ohne Geld“ ist das gewollt.
- **Startvorrat:** beim Bevölkern nach dem Startbestand der Betriebe, ein
  Batch, Haushalte in `HouseholdId`-Reihenfolge, im `food_store` mit der
  kleinsten `ObjectId`, `CreateReason::Initial`, ohne Buchung.
  *Nachtrag:* Seit Notiz 0032 (#105, s1) bekommt ein Haushalt ohne
  Fenster am Starttag mindestens das Ziel bis zum ersten Fenstertag
  (`b_flat_3`/`b_flat_6` ab Montag 18 statt 12).
- **`BenefitStats`:** Bezieher je Zahltag, nur bei angenommener Buchung,
  im Hash.

**6. Kennzahlen** (CSV von `city_headless`, Block nach den Betrieben):

- `aufgaben_verteilt`, `aufgaben_offen`, `aufgaben_erledigt`,
  `aufgaben_neu_verteilt`, `aufgaben_doppelt` (soll 0 sein; „doppelt“ gilt
  nur für Haushaltsaufgaben, O4) und `aufgaben_verfallen`, je Art
  (`groceries`, `food_bank`).
- `tafel_ausgaben` je Haushalt.
- `sozialleistung_bezieher`.
- `verbrauch_quelle` (`tafel`, `gekocht`, `gekauft`; zählt Verbrauch,
  nicht Mahlzeiten).
- `vorrat` je Haushalt am Tagesende.
- `notunterkunft_mit_wohnung` (soll 0 sein, solange nichts kaputt ist).

**7. Szenario „Ohne Geld, 14 Tage“** (`scenarios/ohne_geld_14_tage.ron`).

- Haushalte:
  - `a_flat_4`: arbeitslos, allein;
  - `c_flat_2`: zwei Arbeitslose, die Rentnerin ist umbesetzt.
- Beide ohne Guthaben, Startvorrat 6 je Mitglied. Das ist ausdrücklich
  gesetzt und seit der Messung auch der Standard.
- Die Erwartungen sind die aus `mini_7_tage`.
- Die Nutzung von Tafel und Sozialleistung prüft der Release-Test
  `city_headless/tests/ohne_geld.rs`, keine neue Erwartung (O8). Der Test
  ist im Debug-Build ignoriert; CI hat dafür einen eigenen Release-Schritt
  im Job „Simulation“ (O14).
- *Nachtrag (#54, Notiz 0028):* Der Test prüft zusätzlich, dass in Woche 2
  keine Einkaufsaufgabe mangels Geld verfällt (`CannotAfford`). Die
  Prüfung „Einkauf in Woche 2 je Haushalt auf jedem der Seeds 1–3“ bleibt;
  sie war in #54 zwischenzeitlich gelockert und ist nach dem Merge von #109
  wiederhergestellt. Auf den Seeds 1–36 (Stand #54) fehlt der Einkauf in
  Woche 2 nur auf Seed 11 für `a_flat_4`; `CannotAfford` kommt nicht vor.

**Festlegungen O1–O16** (Entwurf #52, Abschnitt 18; Peter hat allen
Empfehlungen zugestimmt):

| # | Frage | Festlegung |
| --- | --- | --- |
| O1 | Preis von `groceries` | 250 ct (Kochen billiger als Brot) |
| O2 | Tafel-Schwelle und -Menge | 50 € je Mitglied auf den Kassenstand; Menge bis zum Ziel, Kappe 12 je Mitglied |
| O3 | Tafel für Obdachlose | nein, kommt mit Eigentum je Agent. *Nachtrag:* für Haushalte ohne Wohnung ja, festgelegt (Peter, 2027-01-01, Notiz 0070) |
| O4 | „doppelt“ | nur Haushaltsaufgaben |
| O5 | Spieler kocht | `stove.cook` nur `[Npc]` mit `ConsumeTag`; `stove.cook_player` ohne Zutat bis 4.1 |
| O6 | Zugang zum Notbad | über `pass` des Schlafsaals |
| O7 | Einkommen als Betrag im Szenario | nein; Einkommen 0 über `members` |
| O8 | Erwartung für Tafel und Sozialleistung | Prüfung im Release-Test, keine neue `Expectation` |
| O9 | Startvorrat | Messung entscheidet; gemessen **6** je Mitglied (siehe Abweichungen) |
| O10 | Teilung 2.6a/2.6b | ein PR, Commit-Grenze nach Commit 7 |
| O11 | Abbruchmalus | bleibt bei der Abbrechenden |
| O12 | Bett je Mitglied | Betten je Mitglied gezählt |
| O13 | zwei Arten am selben Tag | `tried` je Art |
| O14 | „Ohne Geld“ im Debug-Build | `cfg_attr(debug_assertions, ignore)` und eigener Release-Schritt in CI |
| O15 | Kochen je Person oder Haushalt | je Person |
| O16 | Tagesbedarf | 3 Portionen je Mitglied |

**Entscheidungen nach der Messung** (Peter, vor dem Merge von #52):

- **Grenze „verfallene Aufgaben je Haushalt ≤ 1 je Woche“ (16.2)** gilt
  als Mittel über die Haushalte. Gemessen: 0,34 je Haushalt und Woche
  (0,63 je Tag bei 13 Haushalten). Die Pendler-Haushalte `b_flat_6`
  (Verkäufer und Pendler) und `b_flat_3` (zwei Pendler) liegen darüber,
  bis 6 bzw. 4 in einer Woche. Folgen hat das auf `mini` keine (siehe
  Messung). Die Abhilfe kommt als Folge-Issue #101: werktags keine offene
  Aufgabe ohne Verfügbarkeitsfenster, dafür Deckung bis zum nächsten Tag
  mit Fenster.
- **Startvorrat 6 je Mitglied und Kiosk `groceries` mit Ziel 80 und
  stündlicher Lieferung** sind bestätigt (O9, siehe Abweichungen).
  *Nachtrag:* Seit Notiz 0032 (#105, E13) ist das Ziel 160. Ein
  verlässlicherer Samstagseinkauf leerte die Auslage sonst am Vormittag.
- **Rückfall Tafel → Kiosk am selben Tag** auch für Haushalte aus einer
  Person: `check_deadlines` prüft an der Frist zuerst die Erreichbarkeit
  (siehe Abweichungen).

## Bewusste Abweichungen

Vom Entwurf (Auswahl; alle stehen in den Commit-Nachrichten und im Pull
Request):

- **Startvorrat 6 statt 4 (O9)** und **Kiosk `groceries` Ziel 80 mit
  stündlicher Lieferung statt 40 alle 2 h** (Entwurf 2.5). Die Kiosk-
  Lieferung steht nicht in der Parameterliste aus 16.2.
  - Gemessen auf `mini_7_tage`, Seeds 1–36. Fehlgeschlagene Seeds je
    Variante:

    | Variante | Seeds rot |
    | --- | --- |
    | Entwurf (40/2 h, Start 4) | 13 |
    | 80/1 h, Start 4 | 5 |
    | 120 bzw. 160, Start 4 | je 3 |
    | 40/2 h, Start 6 | 1 |
    | **80/1 h, Start 6 (gewählt)** | **0** |
    | 120/1 h, Start 6 | 0 (über 14 Tage aber 9 statt 5 rot, Hunger an Tag 13) |

  - Ursache (einzeln verfolgt, Seeds 3 und 32, `b_flat_6`): Haushalte aus
    Pendler und Verkäufer können nur samstags einkaufen. Mit 4 reichte der
    Startvorrat nicht bis zum ersten Samstag. Samstags war die Auslage mit
    40 Stück am Vormittag leer, danach hielten Reisende beide Kunden-Slots.
- **Frist prüft zuerst die Erreichbarkeit** (Entwurf 5.7 „Frist“:
  erst `excluded.insert`, dann `reassign`). `check_deadlines` prüft wie
  die Freigabe (5.7 Schritt 1) zuerst, ob die Art noch erreichbar ist.
  Wenn nicht, verfällt die Aufgabe als `NotEligible` bzw. `CannotAfford`
  ohne Ausschluss. Sonst wird die Zuständige ausgeschlossen und neu
  verteilt.
  - Grund: Der Ausschluss gilt für den ganzen Tag, auch für die andere
    Art. In einem Haushalt aus einer Person, der vor dem Tafel-Gang die
    Berechtigung verliert, durfte die einzige Person die offene
    Einkaufsaufgabe danach nicht übernehmen. Der Einkauf entfiel, gegen
    die Absicht von 5.10 und O13 (Rückfall am selben Tag).
  - Test `food_bank_expired_single_member_falls_back_same_day` (ohne die
    Änderung rot: kein Einkauf; Ereignissprung gleich vollem Lauf). In
    `food_bank_expired_falls_back_to_groceries` (zwei Personen) darf jetzt
    auch die frühere Zuständige einkaufen.
  - Auf `mini` ohne Wirkung: `mini_7_tage` Seeds 1–3 byte-gleich samt
    Hash.
- **`ChoreKind.good`:** Die Ware des Startvorrats kommt aus dem
  Einkaufs-Task, nicht fest „groceries“. Ohne Einkaufs-Task gibt es keinen
  Startvorrat.
- **`ChoreRules` und `ShelterNeeds`** sind abgeleitete Ressourcen.
  `ShelterNeeds` entsteht in `SimWorld::new` aus allen Vierteln der
  Registry und kennt die Pflicht-Tags (`required`).
- **Segmentgrenzen** liegen auf dem 5-Minuten-Raster, Fristen werden
  aufgerundet.
- **`cover_days`** nutzt die statischen Öffnungstage. Kundenfenster gibt es
  nur für heute und morgen.
- **Ein Haushalt, der erst nach 04:00 bevölkert wird,** bekommt seinen
  ersten Datensatz um 04:00 am Folgetag.
- **`notunterkunft_mit_wohnung`** zählt Orte mit `HomelessOnly` und
  `HomelessOrLacking`.
- **`verbrauch_quelle`** ordnet über Tags mit Vorrang zu: `food_bank`, dann
  `ingredient`, dann `food`.
- **`check_contract`** bekommt keinen neuen Parameter. Das Tupel aus #51
  heißt jetzt `objects::ContractRules` und trägt `EligibilityRules` mit.
- **Fehler der Ladeprüfung** sind wie bei #49/#51 `ContentError::Invalid`
  mit deutscher Meldung, keine eigenen Varianten.
- **Zusätzlicher Commit `PlaceIndex`** (Orte je Einheit und Gebäude
  vorberechnet). Grund: Laufzeitgrenze 16.2 (siehe Messung). Die Ergebnisse
  sind byte-gleich auf 36 Seeds und `last_300`.
- **Nachweise für die Tafel und die Notunterkunft** sind gegen den jeweiligen
  Vor-Commit gemessen, nicht gegen main: Seit dem Content-Commit weicht das
  Verhalten absichtlich ab.
- **Der Test „Ohne Geld“** liest den Sim-Zustand aus einem zweiten Lauf im
  5-Minuten-Raster und prüft je Tag denselben Hash wie der Report-Lauf. So
  bleibt die öffentliche API von `city_headless` unverändert.
- **Berichtigung:** Die Nachricht des Tafel-Commits (5c3526d) sagt, die
  zwei neuen Objekte verschöben die `ObjectId`s später platzierter Objekte.
  Das stimmt nicht: Die IDs sind stabil aus Viertel und Schlüssel
  abgeleitet. Der Hash ändert sich nur, weil die zwei Objekte selbst in
  den Hash eingehen.

## Alternativen

- **Kochen mit `ConsumeTag` direkt am Herd aus dem Kühlschrank.** Verworfen:
  `ConsumeTag` sieht nur die Tasche.
- **Gemeinschaftskochen** (eine Zutat, mehrere satt, O15). Verworfen für
  #52: Es braucht einen Mehrpersonen-Ablauf und abgestimmte Essenszeiten.
- **`weekly_income` als Szenario-Betrag mit eigener `FlowCategory`** (O7).
  Verworfen: Es hätte die Löhne der Betriebe ersetzt. Rollen je Wohnung
  reichen.
- **Neue Erwartung `MetricAtLeast`** für Tafel und Sozialleistung (O8).
  Verworfen für #52; vielleicht mit 2.12.
- **Eigenes Bett je Bewohner** (O12). Verworfen bis Familien (M4).
- **Zwischenspeicher für `home_lacking` mit Hash-Term.** Nicht nötig: Nach
  dem `PlaceIndex`-Commit liegt die Laufzeit unter der Grenze.
- **Zufall in der Verteilung.** Verworfen: Rang nach Plan, Rolle,
  Gewissenhaftigkeit und `AgentId` ist deterministisch und erklärbar.

## Folgen

**Messung** (Release, Diagnose wie in Notiz 0025, `mini_7_tage`,
Seeds 1–36; vorher = main 85adaa5, nachher = Content-Commit e4f9e89; die
späteren Commits ändern auf `mini` nur den Hash):

| Größe | vorher | nachher |
| --- | --- | --- |
| Seeds mit allen 7 Erwartungen | 35/36 (Seed 27: Bäcker-Schichtzeit, #100) | 36/36 |
| Hunger-Episoden unter 10 | 0 | 5 (Pendler, 16:35–17:55 nach der Schicht, zusammen 65 min, Vorrat 9–16 Portionen) |
| Hunger-Minimum Bäcker / Pendler / Rentner / Verkäufer / Arbeitslose | 10,6 / 12,1 / 32,2 / 13,9 / 29,7 | 12,5 / 7,3 / 33,9 / 15,9 / 32,5 |
| Mahlzeiten je Bewohner und Tag | 2,01 | 1,99 (1,60–2,73) |
| Verbrauch je Tag gekocht / gekauft / Tafel | – | 27,8 / 27,4 / 0 |
| Aufgaben je Tag (13 Haushalte): verteilt / offen / erledigt / neu verteilt / verfallen | – | 3,31 / 2,02 / 3,24 / 0,21 / 0,63 |
| `aufgaben_doppelt` | – | 0 auf allen Seeds |
| Verfallen je Haushalt und Woche | – | `b_flat_6` Mittel 3,03 (max. 6), `b_flat_3` 0,89 (max. 4), sonst ≤ 2 |
| Pendler-Haushalt mit Vorrat 0 am Sonntagmorgen | – | 0 von 36 |
| Ausverkauft `groceries` | – | 800 min über 252 Tage, höchstens 55 min an einem Tag |
| Kleinste Haushaltskasse | 367,20 € | 339,10 € |
| `tafel_ausgaben`, `notunterkunft_mit_wohnung` | – | 0 / 0 |

- Die fünf Hunger-Episoden sind eine Wahlfrage, kein Vorratsmangel. Drei
  Pendler kochten gerade oder gingen zum Imbiss. Einer sah mit Hunger unter
  10 fern (Seed 26, Vorrat 11). `CriticalNeeds` bleibt grün.
- Pendler-Mahlzeiten werktags: morgens 1659 → 1673, abends 45 → 56 (Summe
  über 36 Seeds). Kein systematischer Frühstücksausfall.
- 14 Tage `mini` (alle Erwartungen, nur Hinweis, kein Gate): vorher 9 von
  36 Seeds rot, meist Pendler-Hygiene an Tag 9 (#87), nachher 5. Hunger
  0 → 0.

**Laufzeit** (Release, Seed 1, Läufe abwechselnd, Median):

| Stand | `mini_7_tage` | gegen main | `last_300` | gegen main |
| --- | --- | --- | --- | --- |
| main 85adaa5 | 1,27 s | – | 28,65 s | – |
| e4f9e89 (Content) | 1,53 s | +21 % | 34,47 s | +20,3 % |
| 67b2c25 (Notunterkunft) | 1,63 s | +28 % | – | – |
| b7f7c93 (`PlaceIndex`) | 1,37 s | +8 % | 31,78 s | +10,9 % |
| Endstand (erneut gemessen) | 1,32 → 1,43 s | +8 % | 30,30 → 34,26 s | +13 % |

Die Messung streut stark: Die Basis lag für `last_300` zwischen 28,7 und
36,7 s. „Ohne Geld“ braucht in der Kommandozeile etwa 2,8 s je Seed. Der
Release-Test braucht 17 s für die Seeds 1–3, weil jeder Seed zweimal läuft.

**Szenario „Ohne Geld“** (Release, 14 Tage):

| Seed | Erwartungen | Tafel Woche 1 `a_flat_4` / `c_flat_2` | Sozialleistung Tag 7 | Einkäufe `groceries` ab Tag 8 (Viertel) | Vorrat-Minimum `a_flat_4` / `c_flat_2` | Hunger-Minimum |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 7/7 | 16 / 32 | 450 € (beide) | 21 | 3 / 8 | 13,7 |
| 2 | 7/7 | 17 / 32 | 450 € (beide) | 23 | 3 / 7 | 13,1 |
| 3 | 7/7 | 16 / 33 | 450 € (beide) | 22 | 1 / 6 | 10,3 |

- Determinismus über 14 Tage ok.
- Auf Seed 3 endet `a_flat_4` mit Vorrat 1 und fallender Tendenz.

**Hashes** (Release, Seed 1):

- `mini_7_tage` Tag 1–7:
  - vorher `b821f2961e644631` / `00b01941083ee500` /
    `92379a544b6d3ed6` / `300cbd63bc4ce715` / `acf12790e13704b3` /
    `49f751416b46450e` / `83edd84b6d2f7e2d`;
  - jetzt `83b64610f7f11f15` / `693c609b62d0673b` /
    `8ee19d913ebfa762` / `04e066905bea66ce` / `2c942a5b1f85ec9b` /
    `e83c9b0050d84920` / `ee4f83ea15b6f1b4`.
- `last_300` Tag 13/14: vorher `6c9a795752fe64bc` / `3d158bf59b3249c4`,
  jetzt `de4f4110dba711c9` / `67c974ba72c87283`. Beide erfüllen ihre
  2 Erwartungen.

**Snapshots** (`tagesablaeufe_drei_bewohner`, nur im Content-Commit):

- Kochen läuft als `food.cook`.
- Der Pendler frühstückt dienstags nicht: Der Wurf wählte Trinken und
  Duschen, danach fehlte der Anlass.
- Der Bäcker isst montags nach der Schicht am Kiosk.
- Es gibt keine Notunterkunft und keinen Einkaufsgang, weil die drei
  Haushalte Vorrat haben.

**Offene Punkte:**

- **Verfallene Aufgaben in Pendler-Haushalten** (entschieden, siehe
  „Entscheidungen nach der Messung“; Abhilfe in #101).
  *Erledigt* mit #105 (umfasst #101, Notiz 0032). Die Annahme unten hielt
  der Messung nur zum Teil stand:
  - Der Pendler erledigte offene Werktagsaufgaben zu 41–64 %. Das war vor
    #105 der größere Einkaufskanal dieser Haushalte.
  - Der Samstag fiel am Kiosk-Engpass und am Ausschluss nach der Frist
    aus.
  - Nach #105 gibt es in `b_flat_3`/`b_flat_6` keine verfallene
    Einkaufsaufgabe mehr (45 Messläufe). Die Samstags-Ausfallquote ist
    0 %.
  - Verfallene Aufgaben außerhalb dieser Haushalte, vor allem `a_flat_4`
    im Tagschlaf, gehören zu #106.
  - `b_flat_6` (Verkäufer und Pendler) und `b_flat_3` (zwei Pendler)
    bekommen werktags täglich eine offene Aufgabe, die verfällt.
  - Der Pendler ist nach der Schicht erschöpft: `bed.sleep` gewinnt gegen
    `household.groceries`. Der Verkäufer arbeitet im Kiosk.
  - Diese Haushalte kaufen praktisch nur samstags ein. Getragen wird das
    vom Startvorrat 6 und vom Kiosk mit 80 je Stunde.
- **Tafel nur über bekannte Orte:** `BestPlaceOfType("food_bank")` findet
  die Tafel nur, wenn der Bewohner die Einheit `community` kennt. In `mini`
  liegen alle Häuser an derselben Straße.
- **Ab #54** zählt `notunterkunft_mit_wohnung` auch berechtigte Nutzung
  bei kaputter Wohnung. Die Kennzahl wäre dann nach erlaubt und nicht
  erlaubt zu trennen.
- **#54** setzt nur das Flag `broken`. `water` in `shelter_bath.stay` und
  `shelter_dorm.pass` ist eine Content-Änderung in `mini.ron`.
- **`stove.cook_player`** fällt mit 4.1 weg. Erledigt mit Notiz 0050.
- **2.9** muss die Tafel-Schwelle gegen die Miete prüfen. *Nachtrag (Notiz 0031):*
  geprüft, die Schwelle bleibt. Die Miete lässt 150 € je Mitglied in der Kasse, die
  Schwelle liegt bei 50 €. Auch der zahlungsunfähige Mieter hatte nach dem
  ersten Zahltag auf den Seeds 1–12 um Mitternacht mindestens 89,90 € und
  holte danach nichts mehr bei der Tafel.
- **Monitor:** Vorrat je Haushalt, Status der Haushaltsaufgabe, Bezieher,
  Tafel-Ausgaben und `home_lacking` werden noch nicht angezeigt.
