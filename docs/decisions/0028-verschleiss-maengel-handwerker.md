# 0028 – Verschleiß, Mängel und Handwerker

- **Status:** vorgeschlagen
- **Datum:** 2026-12-18
- **Phase:** 2 (M2, Aufgabe 2.8, Issue #54)
- **Ergänzt:** 0022 (Nachtrag Notdusche), 0027 (Wasser in der Notunterkunft,
  Nachtrag zum Szenario „Ohne Geld“)
- **Ergänzt durch:** 0045 (Erkältung und Krankmeldung, auch des Handwerkers), 0057
  (Meldung des Spielers, `landlord_a` „sparsam“)

## Kontext

Bis #54 hatten Objekte keinen Zustand außer Flags. `broken` gab es am Bett,
aber nichts ging kaputt, und niemand reparierte. Projektplan „Verschleiß und
Defekte“ und Zeile 2.8 im Umsetzungsplan verlangen:

- Verschleiß und Ausfall bei Heizung, Wasserhahn, Herd und Bett;
- eine Meldung des Mangels und einen Eigentümer, der darauf reagiert;
- einen Handwerker mit Aufträgen;
- Rückfallregeln, solange etwas kaputt ist;
- das Gate „Heizungsausfall bis zur Reparatur kausal korrekt“.

Fragen aus #61: Q4, Q5, Q16, Q21, Q30, Q32, Q34. Es gelten dieselben
Randbedingungen wie in den Notizen 0021 und 0024 bis 0027:

- keine `HashMap`-Iteration;
- Zufall nur aus eigenen Strömen (`AgentRng`, neu: Objekt-RNG);
- aller Zustand im Hash;
- der Ereignissprung liefert dasselbe wie der Lauf Tick für Tick;
- Enum-Varianten nur angehängt.

**Zwei PRs** (O6): 2.8a (#107) bringt die Mechanik ohne Verhaltensänderung
in `mini_7_tage`, 2.8b den Handwerker in `mini`, die Startwerte, das Wasser
in der Notunterkunft, Kennzahlen, Szenarien und diese Notiz.

## Entscheidung

### Peters Entscheidungen (Entwurf, Abschnitt 20)

- **O3:** Die Eigentümer reagieren nach 2 h, 8 h und 24 h
  (`gewissenhaft`, `normal`, `sparsam`); Haus C ist das langsame. Dazu
  `nie` für #56. *Nachtrag (2026-12-27):* Haus A ist jetzt auch `sparsam`, `mini` hat damit
  kein `gewissenhaft` mehr (Notiz 0057).
- **O4:** Festpreis bei der Vergabe: Anfahrt 35 €, 48 € je Stunde
  Arbeitszeit des Typs, Ersatzteil 8 € (Warenpreis `spare_parts`).
- **O5:** Wasser in der Notunterkunft (Punkt 12).
- **O6:** ein Issue, zwei PRs (2.8a, 2.8b).
- **O7:** Abgenutzte Startwerte nur im Szenario `maengel_14_tage`.
  `mini_7_tage` bleibt die Grundlinie. Die Spielerwohnung `a_flat_2` startet
  mit Hahn 45, Heizung 48 und Bett 35, alle über ihrer Ausfallschwelle.
- **O8:** Samstags-Halbschicht des Handwerkers 07:30–12:30.
- **O19:** Nur Objekte mit Eigentümerkonto fallen aus.
- **O20:** Die Reparatur bucht nach den Effekten (Variante b, Punkt 6).

Dazu zwei Festlegungen aus 2.8b:

- **Wartende an einer ausgefallenen Theke** brechen mit `ContractFailed` ab,
  über den bestehenden Weg aus #48 (Notiz 0024), nicht mit `ObjectBroken`
  wie im Entwurf (3.1, Test 2a). Beide Gründe zählen als Abbruch mit Malus;
  nur das Etikett in Report und Monitor unterscheidet sich. In `mini` hat
  kein verschleißender Typ eine Schlange.
- **`craft.prepare` und `craft.report`** sind nur Schritte von `craft.job`.
  Sie werben mit nichts (`advertises: {}`, Entwurf 2.2: Pflicht 10). Allein
  bleibt ihr Score höchstens 0, gewählt wird nur, was mehr als 0 bringt. Die
  Pflicht trägt der Task (Pflicht 60). Test
  `prepare_and_report_are_never_chosen_alone`.

### Umgesetzt

**1. Zustand und Ausfall** (`city_sim::maintenance`, `objects.rs`).

- Zustand als Festkomma in Tausendsteln (`condition_milli`, 0–100 000),
  Start aus Viertel oder Szenario, sonst 100.
- Verschleiß je Nutzung (`per_use`) und je Tag (`per_day`) aus dem Profil
  in `objects.ron`. Toilette, Dusche und Backofen haben das Profil 0.
- Unter der Schwelle `failure_below` würfelt ein eigener Strom je Objekt
  (`object_rng`, Strom `WEAR_STREAM`, im Hash), ganzzahlig in ppm:
  `(Schwelle − Zustand) · 1000 / failure_scale`, beide in Tausendsteln.
  Über der Schwelle wird nichts gezogen; der Strom bleibt unverändert.
- Aktive Objekte (Hahn, Herd, Bett) würfeln nach der Nutzung, passive
  (Heizung) nur im Tagestakt.

**2. Tagesverschleiß** gestaffelt 04:00–05:15 in 16 Fenstern auf dem
5-Minuten-Raster (`WearSlots`). `maintenance_tick` handelt nur auf dem Raster
(Rasterwache). Das Raster ist ein periodischer Takt, den der Ereignissprung
ohnehin besucht; einen eigenen Term in `next_event_tick` braucht es nicht.

**3. Ausfallen kann nur ein Objekt mit Eigentümerkonto** (O19). Stadtobjekte
(Notunterkunft, Straße) haben keinen Objekt-RNG.

**4. Defekt und Meldung.**

- `register_failure` ist der einzige Weg zum Defekt; der Datensatz besteht
  ab dem Ausfall (`Defects`, im Hash, mit Indizes nach Objekt und
  „ungemeldet“).
- Gemeldet wird bei der Aktionswahl (`report_on_pick`) eines
  Haushaltsmitglieds oder des Personals am Ort. Die Spielerwohnung hat ohne
  Spieler-Agenten keinen Melder; mit ihm zählt sie als Einheit mit Melder. Er
  selbst meldet nicht bei der Aktionswahl, sondern mit einer eigenen Eingabe (Notiz 0057).

**5. Eigentümer als Politik** (`OwnerPolicies`, `balance.ron`,
Abschnitt `maintenance`).

- Frist = Meldung + Reaktionszeit, auf 5 Minuten aufgerundet.
- An der Frist vergibt die Eigentümer-Regel den Auftrag, wenn das Konto den
  Festpreis deckt, reservierte Aufträge eingerechnet. Sonst `Deferred` und
  Neuversuch am Folgetag um 04:00 (auch ohne Betrieb im Viertel).
- Szenarien können die Politik je Eigentümer überschreiben (`owners`).

**6. Betrieb und Geld.**

- Ein Handwerksbetrieb je Viertel in der Außenwelt: Ort `craft_shop` mit
  `craft_bench_1`, Straßenbahn 15 Minuten wie `outside_work`.
- Der Festpreis steht bei der Vergabe fest (`quote`), gezahlt wird bei
  Abschluss an die Außenwelt (`FlowCategory::CraftServices`,
  `BookingPurpose::Repair` bzw. `CallOut`).
- **Bewusste Ausnahme von #49 (O20):** Die Reparatur bucht nach den
  Effekten. Scheitert die Buchung, gilt die Reparatur trotzdem, und
  `unpaid` zählt. Grund: Zahler ist nicht der Handelnde (Eigentümer oder
  fremder Haushalt), und ein Scheitern soll die Reparatur nicht verhindern.
  Eine Buchung vor den Effekten (Variante a) bräche `craft.job` mit
  `InsufficientFunds` ab und schickte den Auftrag in die Neueinreihung.

**7. Handwerker.**

- Rolle `craftsman` in `a_flat_5` (statt eines Arbeitslosen; die Wohnung ist
  jetzt `[baker, commuter, craftsman, unemployed]`), Wochenlohn 600 €.
- Schicht Mo–Fr 07:30–16:00, Sa 07:30–12:30 (O8). Ohne Auftrag
  Bereitschaft `craft.standby` an der Werkbank (Pflicht, Tag `work`).
- Der Auftrags-Task `craft.job` (`BindingSource::AssignedJob`) holt die
  Ausrüstung, fährt zum Objekt, führt `repair.*` aus und schließt mit
  `craft.report` ab. Die Qualität (Zustand 55–95) kommt aus dem `AgentRng`.
- Ausrüstung als Posten (`tools`, `spare_parts`, `CreateReason::Equipment`,
  #61 Q30).

**8. Auftrags-Lebenszyklus** (`CraftJobs`, im Hash).

- `Queued` → `Assigned` → `Underway`. `Underway` gibt es nur mit begonnenem
  `craft.job` (Invariante: im Debug-Build `debug_assert!`, im Release-Build
  zurück in die Schlange mit `RequeueCause::Invariant`).
- Zuteilung FIFO in `maintenance_tick`, nur in der Schicht mit Restzeit, nur
  aus der Bereitschaft, nicht während des Abbruchmalus.
- `Assigned` läuft mit dem Arbeitsblock ab. Nach drei abgebrochenen
  Versuchen gibt der Betrieb auf; die Eigentümer-Regel versucht es am
  Folgetag neu.
- Wird das Objekt anders heil, wird der Auftrag ohne Kosten storniert.
- Ein zugeteilter Auftrag nimmt die Bereitschaft aus der Wahl; `craft.job`
  wird bei der nächsten Entscheidung gewählt
  (`craft_job_chosen_at_next_decision_after_assignment`, Seeds 1–36).
- Zieht der letzte Handwerker eines Viertels weg, gibt der Betrieb alle
  Aufträge des Viertels auf.

**9. Rechte:** `MayModify` über `ActorRights` im Vertrag. Reparaturen sind
keine impliziten Kandidaten.

**10. `Order` und `CancelOrder`.** Der Schritt `Order` endet mit der
Vergabe, gewartet wird in einem eigenen `Wait`. `CancelOrder` bucht ab
`Underway` die Anfahrt; ein Wegzug des Auftraggebers storniert ebenso. Den
Task `defect.order_repair` wählt in `mini` noch niemand aktiv.

**11. Zugang.**

- Ein Auftrag gibt die Einheit für Weg und Auftrag frei, auch über eine
  abgeschlossene Tür, nicht aber für implizite Aktivitäten.
- `HouseholdOnly` erlaubt `Move` von innen innerhalb der Einheit und hinaus;
  niemand sitzt nach Ende oder Storno fest.
- `StaffOnly` erlaubt dasselbe, aber nur, wer schon in einem Personalraum
  derselben Einheit steht (#189). Der Pausenraum der Bäckerei liegt hinter der
  Backstube: Ohne die Ausnahme blieb der Handwerker nach der Reparatur des
  Hahns dort sitzen, bis er zufällig wieder einen Auftrag im Laden bekam.
  Kundschaft kommt aus dem Laden weiter nicht in die Backstube, und Neues
  beginnen (`Activity`) darf dort nur Personal. Eine Sperre (`PlaceLocks`) geht
  vor.
- Im Laden gilt der Handwerker mit Auftrag nicht als Kundschaft (#51).

**12. Rückfall bis zur Reparatur** über `home_lacking` (Notiz 0027).

- Bett, Toilette, Dusche: Notunterkunft.
- Wasserhahn (O5): `water` in `shelter_bath.stay` und `shelter_dorm.pass`.
  Bei kaputtem Hahn fehlt nur `water` (Pflicht-Tag aus `validation.ron`);
  das Notbad mit `shelter_faucet` ist für Weg und Aufenthalt offen, der
  Schlafsaal nur als Weg (`broken_faucet_lacks_only_water`). Reine
  Content-Änderung.
- Herd: der bestehende Weg über gekauftes Essen (Entwurf 8.3); siehe den
  Befund unter „Folgen“.
- Heizung: kalter Raum, nur `comfort` (#56, #57).

**13. Notdusche in der Schlafenszeit.** Mit dem Handwerker in `mini` trifft
ein bestehender Ablauf aus #64 Seed 7: `bed.sleep` weckt jetzt auch bei
Hygiene unter 10, und die Planstrafe für Hygiene entfällt dann im harten
Schlafblock (`NIGHT_HYGIENE_FLOOR`). Einzelheiten im Nachtrag zu Notiz 0022.

**14. Kennzahlen und Erwartung** (`city_headless`).

- `MaintenanceMetrics` je Tag: Ausfälle, Meldungen, Behebungen, Aufträge,
  offene und ungemeldete Defekte, Reaktionszeiten, Aufgeben, Neueinreihen,
  Zurückstellen, `unpaid`, Kosten je Zahler, Auslastung des Handwerkers.
- CSV-Zeilen (angehängt): `failures_total`, `open_defects`, `jobs_done`,
  `oldest_open_minutes`, `eigentuemer_cent`; Kontostände der Eigentümer in
  `MoneyMetrics`.
- `Expectation::RepairTime(max_hours)` (angehängt): an jedem Tagesende für
  die behobenen gemeldeten Defekte, am Laufende auch für die offenen.
  Ungemeldete zählen nicht.
- Ereignissprung gleich vollem Lauf mit Mängeln (Entwurf 10.2):
  `fast_path_matches_full_run_with_defects` vergleicht `maengel_7_tage`
  über zwei Tage alle 5 Spielminuten (Hash, Task- und
  Instandhaltungsereignisse, Buchungen), mit Meldung, Auftrag, Reparatur und
  Zahlung im Fenster. `--check-determinism` vergleicht dagegen zwei Läufe mit
  Sprung.

**15. Szenarien** (README, Abschnitt „Szenarien“):

- `maengel_7_tage`: drei Ausfälle ab Start (Hahn und Bett in Haus B, Heizung
  in Haus C), `RepairTime(72)`;
- `maengel_14_tage`: Ausfälle aus echten Würfen; Hahn in Haus C bei 34,
  Heizung in Haus C bei 39, Hahn in Haus B bei 20, `RepairTime(72)`;
- `heizung_reparatur`: Heizung ab Start kaputt, Haus C „gewissenhaft“,
  `RepairTime(24)`;
- `wasserhahn_baeckerei` (#189): Hahn im Personalraum ab Start kaputt, vier
  Tage; prüft, dass der Handwerker nach der Reparatur hinauskommt
  (`ShiftAttendance`, `CriticalNeeds`, `ClosingTime`, `RepairTime(72)`).

Die ersten drei laufen in CI im Job „Simulation“, die beiden Mängel-Szenarien mit
`--check-determinism`; dazu der Release-Test `tests/maengel.rs`
(Seeds 1–3, `wasserhahn_baeckerei` Seeds 1–12).

### Abweichungen vom Entwurf

**2.8b:**

- **`maengel_14_tage` ohne abgenutzten Herd** (Entwurf 2.7: Herd in
  `c_flat_2`). Bleibt der Herd über den Sonntag kaputt, hat der Haushalt bis
  zur Reparatur am Montag kein Essen; `CriticalNeeds` war auf den Seeds 9
  und 12 rot (siehe den Befund unter „Folgen“). Damit misst kein Szenario
  Herdausfälle aus Würfen.
- **Hahn in Haus B bei 20 statt 35.** Gezählt wird ein Hahn rund 6-mal am
  Tag genutzt (79–86 Nutzungen in 14 Tagen), nicht 17-mal (2.7). Mit 35 gab
  es auf drei Seeds keinen Auftrag. Haus B ist damit im Szenario stärker
  abgenutzt als die „Bruchbude“ Haus C.
- **`craft.prepare`/`craft.report` ohne Werbung** (siehe oben).
- **Notdusche** (Punkt 13) ist ein eigener Commit vor 6a, im Entwurf nicht
  vorgesehen.
- **„Ohne Geld unberührt“ (Entwurf 2.5)** gilt im Ergebnis, aber nur über
  die Seeds. Vor dem Merge von #109 verschob der Handwerker über die
  Zufallskopplung Seed 1 von `a_flat_4` in die Gruppe ohne Einkauf in
  Woche 2; die Abnahme aus #52 war dafür zwischenzeitlich gelockert
  (725470a). Auf dem Stand mit #109 hält die strenge Abnahme wieder und ist
  wiederhergestellt, ergänzt um die Prüfung, dass in Woche 2 kein Einkauf
  mangels Geld (`CannotAfford`) verfällt (Nachtrag zu Notiz 0027). Gemessen
  auf den Seeds 1–36: Erwartungen 36/36, `a_flat_4` ohne Einkauf in
  Woche 2 nur auf Seed 11, `c_flat_2` auf keinem, `CannotAfford` nie.
- **Über den Entwurf hinaus:** CSV-Zeile `eigentuemer_cent`, Release-Test
  `tests/maengel.rs`, vier CI-Schritte.

**2.8a** (ausführlich im PR #107):

- 5a in drei Commits geteilt; Nachtrags-Commits statt amend.
- Ladeprüfung: Regel 5 strenger (`broken` nur an Typen mit Zustandsfeld,
  `Some(true)` nur mit Eintrag in `maintenance.repairs`); Regel 6 in
  `ScenarioDef::apply`; neu: `SetFlag("broken", false)` nur mit
  `SetCondition`.
- Startausfälle nach Haushalten, Konten und Vorrat; `settle_queues` nach
  einem Tagesausfall; `DefectCounters` mit allen Feldern ab Commit 3, daher
  kein Hash-Wechsel in Commit 4.
- `UnitIndex` als Struktur mit `with_reporter`; unbekannte Politik gilt
  als „nie“.
- `Deferred` auch ohne Betrieb; `Repaired` nur bei Reparatur durch einen
  Agenten; der letzte Handwerker weg gibt die Aufträge auf; Typen ohne
  Preis überspringt die Eigentümer-Regel.
- Auftragsorte als eigenes Feld `AgentView.job_places`; `job_only` über
  `access_without_job`; `has_commission_in` mit Prädikat.
- Storno im Endtick der Reparatur: Das Storno gewinnt, die Anfahrt wird
  gebucht (6.6 und 19, nicht 13.2).
- Die Schätzung von `Order` prüft nicht, ob das Objekt kaputt ist.
- Testnamen weichen teils vom Testplan 13 ab (Zuordnung in den PRs).

## Alternativen

Verworfen:

- Zustand als `f32`;
- Ausfallwurf je Tag für alle Objekte;
- Eigentümer als Agent;
- Kiosk-Einkauf des Handwerkers für Ersatzteile;
- Feld `owner` in `PlaceMeta`;
- `Order` mit eingebautem Warten;
- Zustandsstufen im Report (Phase 3b);
- Reparaturbuchung vor den Effekten (Variante a, Entwurf 6.6);
- Auftragsfreigabe erst ab `Underway` (die Schätzung braucht die Route
  schon bei `Assigned`);
- Trennung `Move`/`Activity` in `can_enter` für Auftragsorte (statt dessen
  Ausschluss in der Kandidatensuche);
- Neueinreihung ohne Abbruchmalus (der Malus ist die Rückstellung);
- Freigabe bis zum Taskende statt `HouseholdOnly` mit `Move`;
- Zuteilung an Betriebsorten nur bei offenem Kundenfenster;
- Notdienst am Wochenende (O8 wählt die Samstags-Halbschicht);
- `ObjectBroken` für die Wartenden an einer ausgefallenen Theke (Änderung an
  #48 ohne Nutzen in `mini`);
- harter Ausschluss von `craft.prepare`/`craft.report` in Sim-Code (der
  Content reicht).

## Folgen

**Messung 15.2** (`mini_7_tage`, Seeds 1–36, Release; Basis main 8cad9ce
mit #109, nachher 2.8b):

| Größe | Grenze | main | 2.8b | Ergebnis |
| --- | --- | --- | --- | --- |
| Erwartungen | alle grün | 36/36 | 36/36 | erfüllt |
| `CriticalNeeds`-Verstöße | 0 | 0 | 0 | erfüllt |
| Arbeitszeit Handwerker | ≥ 0,9 der Schicht | – | Mo–Fr 8,49–9,01 h, Sa 5,49–5,51 h | erfüllt |
| Minuten unter 10, hunger | ≤ 10 % | 1,7 | 0,8 | erfüllt |
| Minuten unter 10, thirst | ≤ 10 % | 0,8 | 0,0 | erfüllt |
| Minuten unter 10, hygiene | ≤ 10 % | 3,1 | 1,9 | erfüllt |
| Minuten unter 10, bladder | ≤ 10 % | 0,0 | 0,6 | erfüllt nach absoluter Regel (ein Lauf, 20 min) |
| Minuten unter 10, energy | ≤ 10 % | 0,0 | 0,0 | erfüllt |
| Minuten unter 10, fun | ≤ 10 % | 90 201 | 97 104 (+7,7 %) | erfüllt |
| Minuten unter 10, social | ≤ 10 % | 222 294 | 222 539 (+0,1 %) | erfüllt |
| Haushaltsaufgaben `a_flat_5` je Lauf | ≥ vorher − 10 % | 1,97 | 2,00 | erfüllt |
| `MoneyConservation`, `ItemConservation` | grün | grün | grün | erfüllt |
| Laufzeit 7 Tage | ≤ +3 % | 834 ms | 840 ms (+0,7 %) | nur Info, verrauscht |

Minuten unter 10 sind die Summe über alle Bewohner, im Mittel über die
36 Seeds, gezählt alle 10 Minuten wie `CriticalNeeds`. Von `fun` entfallen
6 342 Minuten auf den Handwerker, von `social` 8 680. Bei kleinen Werten ist
die Grenze von 10 % nicht aussagekräftig. Dort gilt nach Peters
Entscheidung absolut höchstens 30 Minuten im Mittel und 0 `CriticalNeeds`
(siehe Ende der Notiz).

Die Laufzeit ist nur ein Hinweis: Im Wechsel gemessen +0,7 %, sequentiell
+1,3 % (794 → 804 ms), `--perf days` Seed 1 +4,9 % (102 → 107 ms je
Spieltag); ein anderer Workflow baute parallel im selben Target-Ordner.

`bladder` (0,0 → 0,6) ist ein einziger Lauf: Seed 22, der Handwerker am
Dienstagabend zu Hause. Er schläft von 17:10 bis kurz nach 22:00 (Blase
30 → 15,5), wählt danach `tv.watch` statt der Toilette und geht erst um
23:00 bei 8,2 zur Toilette; das sind 20 Minuten unter 10. Kein Auftrag und
keine Schicht sind beteiligt.

**Mängel-Szenarien** (Seeds 1–36):

| Szenario | Erwartungen | Determinismus | Aufträge | größte Reaktion |
| --- | --- | --- | --- | --- |
| `maengel_7_tage` | 36/36 | 36/36 | 108, je Seed 3 | 33,3 h |
| `maengel_14_tage` | 36/36 | 36/36 | 69, je Seed ≥ 1 | 49,8 h |
| `heizung_reparatur` | 36/36 | 36/36 | 36 | 9,3 h |

In `maengel_14_tage` fielen 66 Hähne und 8 Heizungen aus; der erste Auftrag
kam spätestens an Tag 10. Kein Aufgeben, kein `unpaid`; die Auslastung des
Handwerkers lag höchstens bei 41,4 %.

**Befund Herd über den Sonntag** (Entwurf 8.3 greift nicht). Bleibt der Herd
über den Sonntag kaputt, hat ein Haushalt bis zur Reparatur am Montag nichts
zu essen: Die Läden sind sonntags zu, der Vorrat besteht nur aus Zutaten.
Bei „sparsam“ (24 h) wird jeder Herd, der ab etwa Freitag 10:30 gemeldet
wird, erst am Montag repariert (Frist nach der letzten Zuteilung der
Samstags-Halbschicht). Ob `CriticalNeeds` rot wird, hängt vom Seed ab:

- Test `weekend_worst_case_sparsam_within_72_hours` (Seed 1, Ausfall Freitag
  10:30, behoben Montag nach 70,9 h): hunger bei beiden Bewohnern von
  `c_flat_2` am Sonntag, dazu energy der Rentnerin bis Montag 07:20. Der
  Test prüft nur `RepairTime`.
- `maengel_14_tage` in der alten Fassung mit Herd: rot Seed 9 (Ausfall
  Samstag, Meldung gegen 08:15) und Seed 12 (Meldung Sonntag 07:25); ohne
  Verstoß die Sonntagsausfälle auf Seed 10 (Meldung gegen 07:55, behoben
  Montag) und Seed 35 (Meldung gegen 23:00).

Der Rückfall ohne Herd ist offen.
*Nachtrag:* Gelöst mit Notiz 0053 (#111): Am kaputten Herd isst der Haushalt
kalt, und der abgenutzte Herd steht wieder in `maengel_14_tage`.

**Ausblick #58** (56-Tage-Lauf; gerechnet, nicht gemessen). Entwurf 15.1 und
R2 rechneten mit 17 Nutzungen je Hahn und Tag und einer Ausfallwelle ab
Tag 21. Mit den gemessenen rund 6 Nutzungen verliert ein Hahn etwa
6 · 0,15 + 0,1 ≈ 1 Punkt je Tag. Ab 100 erreicht er die Schwelle 35 erst
nach rund 65 Tagen, im 56-Tage-Lauf also in der Regel nicht. Nach einer
Reparatur (Mittel 75) dauert es rund 40 Tage bis zur Schwelle und danach
im Mittel rund 10 Tage bis zum Ausfall. Die Heizung (0,6 je Tag, Schwelle
40) braucht ab 100 rund 100 Tage. Hähne mit mehr Nutzern verschleißen
schneller. #58 misst das nach und entscheidet über gestreute Startwerte
(O15).

**#56** rechnet Zufriedenheit und Minderung aus `Defects` (`reported_at`,
`fixed_at`, 14 Tage behalten) und nutzt die Politik „nie“. *Nachtrag:*
umgesetzt, siehe Notiz 0047.

**Weiter:**

- Spieler-Meldung erst mit 5.5. *Nachtrag (2026-12-27):* umgesetzt mit 4.3, siehe
  Notiz 0057.
- Die Heizung der Spielerwohnung (Start 48, 0,6 je Tag, Schwelle 40) liegt
  ab dem 14. Tag unter der Schwelle und würfelt dann täglich, ohne Melder.
  Das betrifft die 14-Tage-Läufe (`ohne_geld_14_tage`, `maengel_14_tage`)
  und später #58; `below_threshold` im Report zählt sie mit (in
  `maengel_14_tage` neben der Heizung in `c_flat_2`).
- Die Notunterkunft fällt nicht aus, bis es eine Stadt-Politik gibt (O10).

**Bekannte Lücken:**

- Kundenfenster an Auftragsorten: Definierte Tasks, die über
  `ticks_on_arrival` laufen, prüfen es nicht. Der Handwerker hat außer
  `craft.job` keinen solchen Task.
- `UnitIndex.with_reporter` ist ein Schnappschuss vom Start und bleibt nach
  einem Auszug stehen. Das kostet nur einen Prüfschritt; `report_on_pick`
  prüft live. *Nachtrag:* erledigt mit #55 (Notiz 0031). Jeder entfernte Agent
  baut den Index neu (`maintenance::reporters_changed`).
- Die Wache in `apply_pick` (Haken nur bei laufendem Start) und die Prüfung
  `underway` in `requeue_aborted` hat kein Test rot bekommen.
- Der Release-Pfad der Invariante
  (`underway_without_craft_job_requeues_in_release`) läuft nur mit
  `cargo test --release`, in keinem Gate.
- `defect.order_repair` wählt niemand aktiv; der Wegzug des letzten
  Handwerkers bei einem Task-Auftrag ist nur durchgelesen.
- Storno und die Nebenwege der Aufträge (Anfahrt, Neueinreihen, Ablauf der
  Zuteilung, Aufgeben, veraltetes Storno, `unpaid`, Zurückstellen mangels
  Geld) kommen nur in Unit-Tests von `city_sim` vor. In den Szenarien und
  in einem Lastlauf mit 186 Aufträgen blieben diese Zähler 0; ihre
  Zuordnung in `MaintenanceMetrics` prüft kein Test.
- `notunterkunft_mit_wohnung` zählt seit dem Wasser-Rückfall auch die
  berechtigte Nutzung bei kaputter Wohnung (angekündigt in Notiz 0027). Die
  Kennzahl bleibt ungetrennt; `weekend_faucet_failure_keeps_critical_needs`
  nutzt sie als Beleg für das Notbad. Die Trennung nach erlaubt und nicht
  erlaubt ist ein Folgepunkt.

**Entschieden von Peter (nach 2.8b):**

- Rückfall ohne Herd über den Sonntag: Das Szenario bleibt ohne Herd. Der
  Rückfall kommt im Folge-Issue #111. *Nachtrag:* umgesetzt in Notiz 0053, der
  Herd ist wieder im Szenario.
- Der Hahn in Haus B startet im Szenario bei 20, angenommen.
- Notdusche (Punkt 13) freigegeben.
- Messregel 15.2: Bei kleinen Werten gilt die Grenze absolut, höchstens
  30 Minuten im Mittel je Bedürfnis und 0 `CriticalNeeds`-Verstöße. „0
  Verstöße“ gilt für die Seeds 1–36; die Seeds 37–236 sind nur Information.
  Damit ist `bladder` (0,0 → 0,6) erfüllt.

## Nachtrag: Wasser und Toilette in der Werkstatt (Issue #191, 2026-12-24)

**Befund.** `craft_shop` enthielt nur die Werkbank. Die Bereitschaft hält
Durst und Blase nur auf ihrem Stand, unterwegs und bei der Reparatur sinken
beide. An Tagen mit Aufträgen fuhr der Handwerker deshalb in der Schicht zum
Trinken oder zur Toilette nach Hause. Eine Fahrt kostet rund 30 Minuten; mit
zweien fällt die Schichtzeit unter 90 %.

**Umgesetzt** (reiner Content): `craft_faucet` und `craft_toilet` in der
Werkstatt, wie beim Kiosk (Notiz 0039). Anders als dort haben sie kein
Eigentümerkonto und fallen deshalb nicht aus (O19). Der Ort bleibt abstrakt (#61, Q5): keine
Möbel, Kollider oder Navigation.

**Vorläufig, Frage an Peter:** Dürfen Hahn und Toilette in die Werkstatt?
Empfehlung: ja, wie beim Kiosk, und die Freizeitfahrten (siehe Messung) als
eigenes Issue beheben. Die Schwelle von 90 % bleibt.

**Messung.** „Gebraucht“ sind vier temporäre Szenarien über 56 Tage mit
zufälligen Startzuständen (30–100) für Heizung, Hahn, Herd und Bett, je Seeds
1–18. `bakery_staff_faucet` startet dort bei 100, damit #189 nicht stört.
Gemessen vor #183 (Notiz 0053). Seitdem deckt der Vorrang vor der Schicht einen
Teil davon ab: In `maengel_14_tage` fährt er ohne Hahn und Toilette nur noch auf
einem der Seeds 1–72 nach Hause (Seed 55, Trinken). Die gebrauchten Läufe sind
danach nicht wiederholt.

| | vorher | nachher |
| --- | --- | --- |
| Gebraucht, 72 Läufe: Heimfahrten in der Schicht | 83 | 0 |
| Gebraucht: Schichtverstöße des Handwerkers | 3 | 0 |
| Gebraucht: kleinster Schichtanteil | 88 % | 99 % |
| `maengel_7_tage`, Seeds 1–36: Heimfahrten | 4 | 0 |
| `maengel_14_tage`, Seeds 1–36: Heimfahrten | 2 | 0 |

- **Nebenwirkung: Fahrten zur Werkstatt in der Freizeit.** Ist zu Hause Hahn
  oder Toilette gerade belegt, fährt er manchmal 27 Minuten in die Werkstatt,
  auch nachts oder sonntags: 24-mal in den 36 Läufen von `maengel_14_tage`,
  172-mal in den 72 gebrauchten (im Mittel alle 23 Tage). Vorher kam das nicht
  vor. Der Arbeitsplatz ist auch in der Freizeit Kandidatenort (`ai.rs`), und
  belegte Objekte zu Hause fallen heraus, statt dass er kurz wartet. Behoben
  mit #190, siehe Nachtrag unten.
- `maengel_7_tage`, `maengel_14_tage`, `heizung_reparatur` und `mini_7_tage`
  erfüllen auf den Seeds 1–36 alle Erwartungen, vorher und nachher.
- In den gebrauchten Läufen bleiben andere Verstöße, vor allem Hunger. Beim
  Handwerker sind es 25 (vorher 18, dazu die 3 Schichtverstöße). In 23 davon
  war der Herd seiner Wohnung in den zwei Tagen davor oder am selben Tag
  kaputt. Das ist der offene Rückfall ohne Herd (#111).

Tests: `craftsman_does_not_go_home_to_drink_on_duty` (`city_headless`) und
`craftsman_on_duty_uses_the_workshop_faucet_and_toilet` (`city_sim`).

## Nachtrag: Keine Freizeitfahrten zur Werkstatt mehr (Issue #190, 2026-12-24)

**Vorläufig, Frage an Peter.** Ist zu Hause Hahn oder Toilette belegt, wartet der
Handwerker, wenn er in der Werkstatt nicht früher am Ziel wäre. Die Regel gilt
für alle Bewohner und steht in Notiz 0022 (Nachtrag zu #190). Bei einem kaputten
oder länger belegten Hahn bleibt die Werkstatt eine Möglichkeit.

Gemessen gegen main 269799c:

| Freizeitfahrten | vorher | nachher |
| --- | ---: | ---: |
| „Gebraucht 1–4“, 72 Läufe über 56 Tage | 165 | 0 |
| `mini`, 56 Tage, Seeds 1–216 | 583 | 0 |
| `maengel_7_tage` und `maengel_14_tage`, Seeds 1–36 | 30 | 0 |

Heimfahrten in der Schicht bleiben bei 0. Empfehlung: Regel behalten.

Test: `craftsman_waits_at_home_instead_of_driving_to_the_workshop`.

## Nachtrag: Miete (Issue #55, 2026-12-24)

- Die Eigentümer nehmen seit Notiz 0031 Miete ein und führen Nebenkosten ab. In `mini`
  bleiben ihnen zusammen 1872 € je Woche; Reparaturen zahlen sie nicht mehr nur aus
  dem Startguthaben.
- Ein Auszug storniert Aufträge, die der Haushalt selbst erteilt hat. Ein Mangel in der
  leeren Wohnung bleibt offen; war er noch nicht gemeldet, meldet ihn niemand mehr.

## Nachtrag: Auswärtiger Betrieb nach dem Auszug des Handwerkers (Issue #221, 2026-12-31)

**Befund.** Zieht der einzige Handwerker aus, nahm niemand mehr einen Auftrag an. Mängel
sammelten sich, und auch Vermieter, die reparieren lassen, verloren ihre Mieter (Notiz 0048,
Folgen). Von selbst kam das in 144 Läufen über 56 Tage nicht vor.

**Umgesetzt.** Alles Weitere ist vorläufig, siehe Fragen.

- Verliert ein Viertel seinen letzten Handwerker, nimmt ein auswärtiger Betrieb die Aufträge an.
  Ein Viertel, das nie eine Werkstatt hatte, hat weiter keinen Betrieb.
- **Teurer:** Anfahrt und Arbeitszeit kosten 150 % (`outside_price_percent`), Material kostet
  gleich viel. Eine Heizung kostet 114,50 € statt 79 €.
- **Später:** Beginn frühestens zwei Tage nach der Vergabe (`outside_lead_minutes`), in der
  Arbeitszeit der Rolle. Einen Rückstand hat er nicht.
- **Kein Agent:** Niemand fährt sichtbar vor. Der Auftrag wartet in der Schlange, nach der
  Arbeitszeit ist das Objekt heil und der Preis gebucht. Der Zustand danach ist die Mitte des
  Bereichs der Reparatur (75), ohne Zufall.
- Der Spieler kann einen wartenden Auftrag weiter als Gelegenheitsjob übernehmen. Der Betrieb tritt dann
  ohne Kosten zurück. Ist er fertig, bevor der Spieler angenommen hat, ist der Job weg.
- Die alten Aufträge gibt der Betrieb wie bisher auf; die Eigentümer vergeben sie am Folgetag neu.
- Kein neuer gespeicherter Zustand, kein neues Format. Solange der Handwerker da ist, bleiben alle
  Hashes gleich.

**Messung.** `mini_56_tage_gebraucht` mit kaputter Heizung in `a_flat_5`, je 12 Seeds. Der
Handwerker zieht in jedem Lauf an Tag 19 aus.

| | bisher | auswärtiger Betrieb |
| --- | --- | --- |
| **`landlord_a` repariert nie:** Reparaturen nach dem Auszug | 0 | 5 bis 9 |
| offene Mängel am Ende | 15 bis 20 | 8 bis 13 |
| Auszüge aus Haus B | 0 bis 3 | 0 |
| Auszüge aus Haus A, seiner eingeschlossen | 2 bis 4 | 2 bis 4 |
| **Alle Eigentümer starten mit 0 €:** Reparaturen nach dem Auszug | 0 | 10 bis 16 |
| offene Mängel am Ende | 13 bis 18 | 2 bis 5 |
| Auszüge aus Haus B | 0 bis 3 | 0 |
| Auszüge aus Haus A, seiner eingeschlossen | 1 bis 4 | 1 |

„Alle Eigentümer mit 0 €“ hat dieselbe kaputte Heizung. Offen bleiben in der ersten Lage vor allem
Mängel in Haus A, dessen Eigentümer nie repariert.

**Nicht gelöst:** Die Werkstatt bleibt leer, bis es Neuvermietung gibt (M5). Von der Meldung bis zur
Reparatur vergehen bis zu 103 Stunden, `RepairTime(72)` hielte ein solcher Lauf also nicht.

**Fragen an Peter.**

1. **Vorläufig, Frage an Peter:** Soll ein auswärtiger Betrieb einspringen? Empfehlung: ja.
   Notiz 0048 (Frage 5) empfahl, die Lücke in M2 hinzunehmen und das später so zu lösen.
2. **Vorläufig, Frage an Peter:** 150 % und zwei Tage? Empfehlung: ja. Die Folge bleibt spürbar,
   aber Haus B verliert niemanden mehr.

Tests: `last_craftsman_leaving_gives_up_district_jobs`,
`every_priced_type_can_be_repaired_from_outside`,
`auswaertiger_betrieb_laesst_dem_spieler_den_vortritt`,
`auswaertiger_betrieb_ist_schneller_als_die_annahme`, `nie_beide_am_selben_mangel` (`city_sim`),
`repairs_go_on_after_the_only_craftsman_moved_out` (`city_headless`, Seeds 1–3, in CI).
