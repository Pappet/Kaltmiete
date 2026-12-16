# 0025 – Gegenstände, Ware im Laden und Kasse

- **Status:** vorgeschlagen
- **Datum:** 2026-12-16
- **Phase:** 2 (M2, Aufgabe 2.3, Issue #49)

## Kontext

Das Gate von M2 verlangt „Einkaufen mit Kasse mit Abbruch in jedem Schritt“.
Bisher gab es Ware nur als Werbung von Ein-Schritt-Interaktionen:
`bakery.breakfast` und `kiosk.snack` waren kostenlos und belegten den
Kunden-Slot der Theke, an dem seit Notiz 0024 die Schlange hängt (F7).
Gebraucht werden:

- Gegenstände mit Eigentümer, Status (bezahlt, unbezahlt) und Ort;
- Bezahlen an der Kasse über die Konten aus Notiz 0019;
- `ReturnGoods` als echte Kompensation der Task-Schicht (Notiz 0021);
- Warenbedingungen und Wareneffekte im Interaktionsvertrag
  (`InventoryHasTag` und `ConsumeTag` wurden bisher übergangen).

Die Vorgabe „Ort eines Gegenstands“ aus #79 (2.15) legt das Datenmodell
fest, damit lose Gegenstände, Handplätze und Pfand später ohne Umbau
dazukommen. Randbedingungen wie in den Notizen 0021 und 0024: keine
`HashMap`-Iteration, Zufall nur aus `AgentRng`, aller Zustand im Hash, der
Ereignissprung liefert dasselbe wie der Lauf Tick für Tick, Enum-Varianten
werden nur angehängt.

## Entscheidung

**Ort-Modell (`city_sim::goods`).**

- Alle Posten liegen zentral in der Ressource `Items`, nach `ItemId`
  sortiert. Ein Posten hat Warentyp, Menge, Eigentümer, Status und genau
  einen Ort.
- `ItemLocation` hat die Varianten `Carried { agent, slot }` und
  `InObject { object }`. `CarrySlot` kennt nur die Tasche (`Bag`,
  unbegrenzt bis 2.15). `ItemStatus` ist `Owned` oder
  `Unpaid { display }`; unbezahlte Ware kennt ihre Auslage für die
  Rückgabe.
- Das Inventar einer Person oder eines Objekts ist ein abgeleiteter Index
  (`by_agent`, `by_object`). Die Indizes gehen nicht in den Hash, die Posten
  mit ihrem Ort schon. Jedes Enum hat eine feste Hash-Kennung (`hash_tag`).
- Orts- und Eigentumswechsel laufen nur über `Items::apply`
  (`Create`, `Move`, `Consume`, `Depart`). `apply` prüft erst alle
  Änderungen auf einer Kopie (`Items::check`) und übernimmt sie dann; ein
  abgelehnter Wechsel ändert nichts. Änderungen verweisen nur auf vorher
  bestehende Posten, `Create` erzeugt direkt am Ziel mit Status.
- Zusammengefasst wird nur in Objekten, die kleinere ID bleibt. Getragene
  Posten werden nie zusammengefasst, damit Bindings gültig bleiben. Beim
  Teilen behält der Rest die alte ID, der abgeteilte Teil bekommt eine neue.
- IDs zählt `last_id` im Zustand hoch (erste ID 1, `checked_add`, nie
  wiederverwendet). `ItemId::ESTIMATED` (`u32::MAX`) ist der Platzhalter
  der Schätzung und wird nie vergeben. Neue IDs entstehen beim Nachfüllen
  im Abschluss (`advance_interactions`, nach `AgentId` sortiert) und beim
  Teilen. Rückgaben und Abgänge bewegen ganze Posten; ihre Reihenfolge ändert
  das Ergebnis nicht (proptest mit Permutation).
- Der Eigentümer ist ein `Option<AccountId>`. In #49 entsteht kein
  herrenloser Posten. „Eigene Ware“ heißt: Eigentümer ist der Haushalt der
  Person; ohne Haushalt gibt es keine eigene Ware.
- Zähler im Zustand (`GoodsCounters`, im Hash): erzeugt nach Grund, verbraucht,
  abgegangen nach Grund, verkauft je Betrieb und Ware, Umsatz je Betrieb,
  zurückgegeben nach Grund. Daraus folgt die Erhaltung je Warentyp
  (`conservation_gap`) über alle Orte, ohne den Ereignispuffer zu lesen.

**Vertrag.**

- `check_contract` bekommt eine Warensicht des Akteurs (Tasche, Haushalt,
  aus dem Task gebundene Posten) und des Objekts (Betrieb, Auslage). Die
  Sicht des Objekts wird nur gebaut, wenn die Interaktion Waren berührt.
- Waren-Bedingungen und Waren-Effekte gelten wie Geld nur für den zahlenden
  Akteur (`pays_once`, Notiz 0024). Im Partner-Slot gelten sie als erfüllt.
- **`MoneyCoversGoods`** statt `MoneyAtLeast` an `checkout.pay`: Die
  Haushaltskasse deckt den Preis aller unbezahlten Posten dieses Betriebs
  in der Tasche.
- Neue Effekte `TakeGoods`, `PayForGoods` und `StoreGoods` (angehängt in
  `city_core::rules`); `InventoryHasTag` und `ConsumeTag` werden jetzt
  ausgewertet. Eine Plan-Funktion (`plan_effects`)
  liefert für Vertrag, Ausführung und Schätzung dasselbe: Preis,
  Bedürfnisgewinne, Tasche danach, Änderungen.
- `ConsumeTag` isst zuerst die Ware aus dem laufenden Task, dann andere
  getragene Ware, dann Ware im Objekt.
- Abschluss in `advance_interactions`: erst der Plan und `Items::check`, dann
  die Buchung (`BookingPurpose::Purchase`, nur bei Preis > 0, danach
  `TransferMoney`), dann `Items::apply`, dann die Bedürfnisse. Preis 0
  wechselt den Eigentümer ohne Buchung.
- Scheitert der Abschluss, bricht `fail_interaction` ab. Nur ein fehlender
  Betrag heißt „Geld reicht nicht“ (`AbortReason::InsufficientFunds`,
  angehängt, mit Malus). Andere Fehler heißen „Bedingung nicht erfüllt“.
  Weder Geld noch Ware ändern sich.
- `TakeGoods` erlauben nur Interaktionen mit `modes: [Npc]`. Der Spieler-Pfad
  läuft ohne Task, also ohne `ReturnGoods`; bis M4 kann er keine Ware
  nehmen.

**Task-Schicht.**

- `Binding::Item(ItemId)` (Hash-Kennung 2). `Interact(bind: …)` an einer
  Interaktion mit `TakeGoods` bindet den genommenen Posten. Ein
  Waren-Binding ist kein Ort; `Interact.at`, `GoTo`, `Queue.at` und
  `SubTask.pass` dürfen es nicht lesen (Ladeprüfung).
- `StepOutcome { taken, paid }`: Bezahlte Posten entlasten ihre
  `ReturnGoods`-Kompensation.
- `ReturnGoods("$goods")` legt unbezahlte Ware sofort in ihre Auslage zurück,
  in jedem LOD. Sie läuft genau einmal: in `abort_task` vor
  `CompensationRan`, sonst als Sicherheitsnetz in `drop_task`. Das Netz liest
  `Items` statt der Kompensationsliste und zählt als Grund `TaskEnded`; jede
  solche Rückgabe ist ein Verstoß gegen `ItemConservation`.
- „Geld reicht nicht“ an drei Stellen: beim Start der Kasse, vorn in der
  Schlange und beim Abschluss. Das gilt nur für ein Objekt-Binding aus
  `Queue(bind)`; der Validator verlangt das für `PayForGoods`.
- `funds_changed` markiert nach jeder Belastung (Kauf, Überweisung,
  Wochentakt) die Schlangen, in denen Mitglieder des Haushalts stehen.
  `weekly_payments` ruft danach `settle_queues`.
- Wegzug (`despawn_agent`): unbezahlte Ware geht zurück (`AgentRemoved`),
  eigene Ware geht ab (`Depart(MovingAway)`). Ein Nachmieter erbt nichts.
- `resume_bindings` übernimmt beim Weitermachen nach einer Unterbrechung nur
  Start-Bindings (`bind_at_start`), nie `Binding::Item`.
- Implizite Kandidaten planen ihre Wareneffekte gegen die Tasche; `food.eat`
  am Kühlschrank wirbt mit dem Gewinn der Ware, auch in `has_occasion`.
  `TakeGoods`, `PayForGoods` und `StoreGoods` sind keine impliziten
  Kandidaten.

**Schätzung.**

- Die Schätzung führt eine virtuelle Tasche (`TaskEstimate.held`) und den
  Warenpreis (`est.price`). Nach jedem Schritt rechnet sie `plan_effects` wie
  der Abschluss. Der Plan geht nie an `Items::check` oder `Items::apply`.
- `AdmissionOpenOnArrival("$shop")` prüft die Öffnung aus Sicht der
  Kundschaft bei Ankunft und am Ende des Besuchs. Den letzten Einlass bringt
  2.5.
- `StaffOnDuty("$shop")` (eigene, angehängte Bedingung): Jemand anderes als
  die Käuferin hat zu beiden Zeitpunkten einen Arbeitsblock an diesem Laden.
  Grundlage ist die Ressource `BusinessStaff` (nicht im Hash, aus `Role`
  neu aufbaubar), die #51 weiter nutzen kann.
- Beide Bedingungen prüft die Schätzung, auch für `SubTask`. Zur Laufzeit
  prüft sie nur der Start eines Untertasks.

**Content.**

- `content/goods.ron`: `bread`, `breakfast`, `snack` und `groceries` (nur
  als Typ, keine Auslage führt ihn, 2.6).
- Objekttypen `bakery_display`, `kiosk_display`, `standing_table`, `fridge`
  und `staff_table`.
- Interaktionen `goods.take_bread`, `goods.take_breakfast`,
  `goods.take_snack` (nur NPC), `checkout.pay` (zwei Akteure, Kundin zuerst,
  40–90 s), `pantry.store`, `food.eat`, `food.eat_out` und `staff.meal`.
  `checkout.pay` steht in den `duty_tags` von Bäcker und Verkäufer.
- Tasks `shop.buy_bread` (Freizeitblock `shop`) und `food.eat_now`.
  `bakery.breakfast` und `kiosk.snack` sind jetzt Tasks unter der alten ID:
  Ware nehmen, anstehen, zahlen, am Stehtisch essen. Die gleichnamigen
  Interaktionen entfallen. Die Theke ist nur noch Kasse und Übergabe (F7).
- `mini.ron`: zwei Auslagen und zwei Stehtische in der Bäckerei, zwei
  Auslagen und ein Stehtisch im Kiosk, je zwei Personaltische im
  Personalraum der Bäckerei und im Kiosk-Lager (einer je Bäcker bzw.
  Verkäufer, siehe Folgen).
- `balance.ron`, Abschnitt `goods`: `restock_on_demand: true`. Nimmt jemand
  aus einer leeren Auslage, entsteht ein Stück unbezahlt in der Tasche
  (`CreateReason::Restock`). Das ist ein Platzhalter bis 2.5; einen
  Startbestand brächte 2.5 als eigenen Grund.

**Kennzahlen und Szenario.** Report-Zeilen `einkaeufe`, `umsatz_cent`,
`rueckgaben`, `verzehr`, `vorrat_stueck` (nur mit Werten) sowie
`ware_ohne_eigentuemer` und `unbezahlt_ohne_task` (an jedem Tag). Die
Erwartung `ItemConservation` („Waren-Erhaltung“) prüft am Tagesende die
Lücke je Ware, herrenlose Posten, die Welt-Invarianten und Rückgaben aus dem
Sicherheitsnetz. `mini_7_tage` und `last_300` haben sie.

## Bewusste Abweichungen

Vom Issue-Text (Festlegung O24):

- **`MoneyCoversGoods` statt `MoneyAtLeast`** an der Kasse. Der Preis hängt
  an der getragenen Ware, ein fester Betrag wäre bei mehreren Waren falsch.
  #79 Teil B schreibt noch „`MoneyAtLeast` prüft die Summe“ und muss
  nachziehen.
- **`restock_on_demand`** ist eine zusätzliche Erzeugungsquelle bis 2.5. Die
  Erhaltung gilt weiter, weil die Zähler sie als Erzeugung führen.
- **Zwei Auslagentypen** (`bakery_display`, `kiosk_display`) statt einem.
  2.5 darf sie zu einer Auslage zusammenlegen.

Vom Projektplan-Beispiel „Einkaufen in der Bäckerei“, das jetzt angepasst
ist (O26): kein `GoTo($shop)` vorn, weil `Interact` selbst reist und nur der
erste Blattschritt seinen Slot während der Reise reserviert;
`allowed_in: ["shop"]` statt `free_time`/`errand` (die Tagespläne kennen
diese Tags nicht); `StaffOnDuty` neben `AdmissionOpenOnArrival`; keine
Übergabe von `$goods` an das Essen, `ConsumeTag` findet die Ware des Tasks
selbst; `MoneyCoversGoods` an der Kasse statt `MoneyAtLeast(4)` am Task.

Zum Entwurf von #49 (Auswahl, die anderen stehen in den Commit-Nachrichten):

- `staff.meal` (O3) ist gebaut. Nach der Festlegung kommt es nur, wenn die
  Sonde rot zeigt. Ohne `staff.meal` war `mini_7_tage` nach F7 rot
  (Verkäuferin Tag 1 mehr als 120 min unter Hunger 10). Statt eines Tisches
  im Personalraum der Bäckerei stehen dort und im Kiosk-Lager je zwei (erst
  je einer, der zweite seit daed059, siehe Robustheit nach F7).
- **Kühlschränke in `mini` fehlen** (Entwurf, Commit 11). Mit ihnen allein
  werden drei Tests auf den Seeds 1–3 bzw. 1–12 rot, grün nur zusammen mit
  zwei offenen Entscheidungen (siehe Folgen). Der Typ `fridge` und der Task
  `shop.buy_bread` sind da, in `mini` ist der Brotkauf aber nie Kandidat.
- Ein vorgezogener Leistungs-Commit: Die Kandidatenorte bestimmt die
  Bewertung einmal je Agent, `select_object` sucht keinen Weg zu Orten ohne
  passende Interaktion. Ohne ihn kostete der Content allein +24 %
  Instruktionen.
- Die Welt-Invarianten der Waren prüft `SimWorld::step` am Tickende per
  `debug_assert`.

## Alternativen

- **Inventar als Komponente an Person und Objekt** (Issue-Umfang).
  Verworfen: Ein loser Gegenstand (2.15) hat keinen Träger. Zentral in
  `Items` mit abgeleitetem Index braucht 2.15 nur neue Varianten.
- **Bestand als eigene Bedingung (`StockHasTag`).** Verworfen: Der Plan im
  Vertrag prüft den Bestand ohnehin; zwei Quellen könnten auseinanderlaufen.
- **Feld `item` an `Interact`.** Verworfen: `bind` reicht, die Binding-Art
  folgt aus der Interaktion.
- **Personalprüfung in `AdmissionOpenOnArrival`** (O4). Verworfen: Die
  Bedingung behält die Bedeutung aus Issue und Projektplan. „Heute
  geschlossen ohne Personal“ gehört zu 2.5.
- **Getragene Posten zusammenfassen.** Verworfen: Bindings würden ungültig,
  die Tasche ist klein.
- **Startbestand in den Auslagen.** Verschoben auf 2.5 mit Lieferungen.
- **Effekt `CreateGoods`.** Gestrichen: Das greift 2.5 vor. Tests legen
  Ware über `Items::apply` an.
- **Gescheiterte `TransferMoney`-Buchungen als Fehlerpfad.** Nicht in #49:
  Sie bleiben ohne Wirkung, weil `MoneyAtLeast` sie abdeckt. Ein
  einheitlicher Fehlerpfad für alle Geldeffekte ist ein eigenes Thema.
- **`est.worst` mit erwarteter statt voller Wartezeit** (O27). Vorerst
  unverändert (sichere Seite für Pflichten).

## Folgen

- **Zustands-Hashes** ändern sich: `Items` und die Zähler gehen in den Hash,
  und `DayPlan` hasht die erlaubten Tags der Blöcke, die jetzt
  `checkout.pay` enthalten. Bis einschließlich des Kennzahlen-Commits war
  die übrige CSV von `mini_7_tage` gleich dem Stand vor #49. Mit F7 ändert
  sich das Verhalten in `mini`; die Snapshots baker, commuter und retiree
  sind mit Begründung angepasst.
- **F7 ist erledigt.** Frühstück und Imbiss belegen den Kunden-Slot der Theke
  nur noch 40–90 s. Die Feststellung in Notiz 0024 („`mini_7_tage` läuft nie
  über eine Schlange“) gilt nicht mehr: Jeden Öffnungstag stehen in `mini`
  Kundinnen an, und „Kunde wartet“ ruft das Personal. Ein Strukturtest
  sichert F7: Kein Objekttyp mit Staff-Slot bietet eine Interaktion mit Tag
  `eat` an.
- **Messwerte** (`mini_7_tage`, Seed 1, Release; vorher = Stand vor F7 mit
  allen Sim-Änderungen von #49, nachher = Stand mit F7 und einem
  Personaltisch je Betrieb, zuletzt = mit zweitem Personaltisch, ohne
  Kühlschränke). Die Sonde `probe_staff_breakfast` in `city_headless`
  (`#[ignore]`) misst sie:

  | Messgröße | vorher | nachher | zuletzt |
  | --- | --- | --- | --- |
  | Hunger-Minimum der Bäcker, Tag 1–7 | 10,4 / 12,7 / 15,8 / 14,3 / 13,0 / 13,3 / 43,1 | 12,4 / 17,2 / 25,4 / 21,4 / 16,6 / 13,6 / 37,6 | 30,0 / 12,1 / 14,6 / 25,1 / 22,1 / 21,3 / 36,8 |
  | `bakery.breakfast` beendet (7 Tage) | 60 | 73 | 73 |
  | `kiosk.snack` beendet (7 Tage) | 169 | 87 | 78 |
  | Mehrfach je Bewohner und Tag, Frühstück / Imbiss (O23) | 4 / 53 | 6 / 22 | 5 / 21 |
  | Kundinnen bedient, Bäckerei / Kiosk, Tag 1–6 | keine Schlange | 74 / 112 | 74 / 108 |
  | Ungeduld in 6 Tagen | – | 1 (Kiosk, Tag 1) | 2 (Kiosk, Tag 1 und 5) |
  | Unterbrechungen durch Rufe | – | 184 | 177 |
  | Abbruch nach dem Bezahlen (O25) | – | Imbiss 25 von 113, Frühstück 1 von 74 | Imbiss 30 von 110, Frühstück 1 von 74 |
  | Umsatz in 7 Tagen, Bäckerei / Kiosk | – | 281,20 € / 336,00 € | 281,20 € / 324,00 € |

  Zum Vergleich: Notiz 0024 maß mit einem Test-Task an Tag 1 7 von 11
  Wartenden, die aus Ungeduld gingen. Die Schwelle aus O3 (Hunger-Minimum
  eines Bäckers unter 20) war schon vor F7 erreicht; der Befund gehört zum
  Stand vor #49. `staff.meal` wird über 7 Tage 20-mal genutzt (mit zweitem
  Tisch 22-mal), nie im Arbeitsblock. Bäcker frühstücken nicht mehr bei der Bäckerei.
- **Abbruch nach dem Bezahlen (O25):** Ist kein Stehtisch frei, bricht der
  Task mit „Bedingung nicht erfüllt“ und Malus ab. Am Kiosk mit einem Tisch
  sind das 22 % der Imbisse (mit dem zweiten Personaltisch 27 %). Die
  bezahlte Ware bleibt in der Tasche und wird später gegessen: Über 7 Tage
  ist der Verzehr gleich den Einkäufen, mit dem zweiten Personaltisch bis
  auf einen Imbiss, der am Ende des Laufs noch bezahlt getragen wird. Eine Sonderregel ohne Malus folgt erst, wenn das stört.
- **Brotkauf in `mini` fehlt.** Ohne Kühlschrank hat `shop.buy_bread` keinen
  gültigen letzten Schritt. Gemessen mit Kühlschränken in allen 15
  Wohnungen (Stand mit zweitem Personaltisch, Release, 7 Tage, Erwartungen
  aus `mini_7_tage`, Seeds 1–36):

  | Variante | Verstöße (Seeds) | Brot gekauft: Läufe / Stück | Tests Seeds 1–3 bzw. 1–12 |
  | --- | --- | --- | --- |
  | ohne Kühlschränke (Stand) | 6: Bäcker-Hunger (7, 17, 21, 29, 30, 32) | 0 / 0 | grün; 1–12 rot (Seed 7) |
  | nur Kühlschränke | 8: Bäcker-Hunger (2, 16, 17, 21, 30, 32), Pendler-Hygiene (7, zweimal) | 14 / 19 | rot: Hunger Seed 2, Duschen Seed 7, `pantry.store` startet auf Seed 1 nie |
  | mit `staff.meal` im Arbeitsblock | 3: Bäcker-Hunger (21), Schichtzeit 89 % (2, 18) | 12 / 18 | rot: auf Seed 2 kein Brotkauf |
  | mit `shop.buy_bread` auch in Essensblöcken (O11) | 5: Bäcker-Hunger (8, 12, 21, 24), Verkäufer-Hunger (33) | 36 / 256 | rot: 1–12 (Seeds 8, 12), `pantry.store` auf Seed 3 nie |
  | beides | 5: Schichtzeit 89–90 % des Verkäufers (9, 25, 28, 31, 32) | 36 / 250 | alle vier grün, auch 1–12; von `city_sim` und `city_headless` nur der Snapshot `tagesablaeufe_drei_bewohner` rot |

  Die Spur (Entscheidungsprotokoll, wie unter „Robustheit nach F7“, je
  Entscheidung die fünf besten Kandidaten) zeigt im Fenster vor den neuen
  Fällen weder `food.eat` noch `pantry.store`, `shop.buy_bread` nur einmal
  (Seed 2, nach der Episode). Vermutlich verschiebt schon der zusätzliche
  Kandidat die Würfe: 34 von 36 Läufen weichen ab Tag 1–4 ab, auch ohne
  Brotkauf.
  Möglich ist auch ein zweiter Weg: Bezahlte Ware aus einem Abbruch kann
  jetzt zu Hause gegessen oder eingelagert werden (ein Frühstück im Vorrat
  auf den Seeds 8 und 21). Seed 2 folgt dem Bäcker-Muster (Nickerchen 14:30–22:08
  ohne Abendessen, morgens verliert das Essen den Wurf). Auf Seed 7
  verpassen zwei Pendler die Morgendusche: Die Dusche ist vom Mitbewohner
  belegt oder vor dem Aufbruch kein Kandidat mehr. Nach der Schicht legen
  sie sich mit Hygiene 48 bzw. 33 schlafen, weil Energie die Dusche schlägt, und
  liegen im Schlaf 210 bzw. 430 min unter Hygiene 10; im Schlafblock
  verliert die Dusche mit der Planstrafe 60. Ohne Kühlschränke ist das auf
  den Seeds 1–36 nicht aufgetreten. Mit beiden Änderungen bleibt die
  Schichtzeit: Wer in der Schicht isst, arbeitet 89–90 % statt der
  verlangten 90 %.

  Offen sind drei Entscheidungen: O11 neu (`allowed_in` mit `eat`),
  `staff.meal` im Arbeitsblock (Notiz 0016) und, damit, ob das Essen in der
  Schicht für `ShiftAttendance` als Arbeitszeit zählt. Ob `pantry.store`
  im Wochen-Test erwartbar ist, hängt davon ab: Wer Brot bei Hunger kauft,
  isst es sofort. Bis dahin nimmt
  `every_placed_npc_interaction_starts_within_a_week` `goods.take_bread`
  aus.
- **Vorrat im Kühlschrank (O28):** In `mini` ohne Kühlschrank nicht messbar
  (`vorrat_stueck` bleibt leer). Mit Kühlschränken (Seeds 1–36, Summe über
  alle Haushalte am Tagesende) höchstens 3 Stück (nur Kühlschränke), 6
  (O11) bzw. 5 (beides), über die Seeds 1–12 höchstens 2. Der Vorrat wächst
  nicht: Mit beiden Änderungen liegt die Summe über die 36 Läufe an den
  Tagen 1–6 bei 9 / 10 / 9 / 10 / 7 / 5 Stück, am Sonntag (Laden zu) bei 0.
  Auf Seed 1 bleibt an keinem Tagesende etwas liegen. Selten liegt auch ein
  Frühstück im Kühlschrank (Seeds 8 und 21). Ohne O11 (0–3 Brote je Lauf,
  22 von 36 Läufen ohne Brotkauf) ist das kein belastbarer Befund; eine
  Obergrenze ist nach den Messungen mit O11 nicht nötig.
- **Robustheit nach F7:** Die Test-Seeds 1–3 sowie 4, 8, 10 und 11 sind
  grün. Mit einem Personaltisch je Betrieb lag auf den Seeds 4, 8, 10 und
  11 ein Verkäufer
  oder Bäcker 140–310 min unter Hunger 10, auf Seed 8 zweimal (Tag 4 und
  Tag 6); vor #49 hatte keiner der Seeds 1–36 einen solchen Fall (vor #49
  mit der Testfixture gemessen, nicht mit dem echten Content). In
  `mini_7_tage` (Seed 1) fiel das Hunger-Minimum an Tag 4 auf 8,5.
  Die Spur (Ablehnungsgrund je Essens-Kandidat, Entscheidungsprotokoll)
  zeigt:
  - Die kritische Zeit liegt immer im harten Arbeitsblock (8 h Bäcker,
    10 h Verkäufer). Dort ist niemand untätig; Essen ist Kandidat, verliert
    aber mit der harten Strafe (im Arbeitsblock kein `eat`, Notiz 0016).
    Entschieden wird der Fall vorher: Die Schicht beginnt mit Hunger 41–57
    statt 70–98.
  - Bei den Verkäufern (Seeds 4, 10, 11) war der einzige Personaltisch vom
    Kollegen reserviert oder belegt und der Herd zu Hause von einem
    Mitbewohner. Der Agent wartete untätig 28–42 min; beim Aufwachen
    sperrte die Aufbruchsregel (Notiz 0013, Maximaldauer gegen Aufbruch)
    jedes Essen.
  - Bei den Bäckern (Seed 8) verlor das Essen in der 45 Minuten kurzen
    Morgenroutine den gewichteten Wurf gegen Dusche, Toilette und Wasser,
    danach sperrte die Aufbruchsregel. Belegung spielte an Tag 4 keine
    Rolle; früheres Wecken ändert hier nichts.

  Deshalb gibt es je Betrieb einen zweiten Personaltisch. Über die Seeds
  1–36 (sieben Tage) sinken die Episoden über 120 min von 12 auf 6, die der
  Verkäufer von 7 auf 0; in `mini_7_tage` liegt das Hunger-Minimum bei
  12,1. Die übrigen Fälle sind Bäcker, auf den Seeds 1–12 einer (Seed 7,
  Tag 6, 130–150 min). Alle sechs (Seeds 7, 17, 21, 29, 30, 32) folgen dem
  Bäcker-Muster: Essen war Kandidat, nie belegt, verlor den Wurf, danach
  sperrte die Aufbruchsregel. `nobody_stays_critical_for_two_hours_seeds_1_to_12`
  zeigt das und läuft bis zu einer Entscheidung nur mit `--ignored`.
  `nobody_stays_critical_for_two_hours` prüft neben den Seeds 1–3 auch 4,
  8, 10 und 11. Mutationsproben: Ohne beide zweiten Tische wird er auf genau
  diesen vier Seeds rot, ohne den im Kiosk-Lager auf 10 und 11. Ohne den
  zweiten Tisch in der Bäckerei allein bleibt er grün, nur der Snapshot
  `tagesablauf_baker` ändert sich. Gegenprobe über die Seeds 1–36 mit nur
  dem zweiten Kiosk-Tisch (Erwartungen aus `mini_7_tage`): 4 statt 6
  Verstöße, alle Bäcker-Hunger (Seeds 15, 17, 21, 30), auf 1–12 keiner;
  `nobody_stays_critical_for_two_hours_seeds_1_to_12` ist dann grün. Ein
  Nutzen des zweiten Bäckerei-Tisches ist damit nicht belegt; die Bäcker-Fälle
  hängen am Wurf, nicht an der Belegung. Ob er bleibt, ist offen.
  Gemessen, aber nicht übernommen (Seeds 1–36, Episoden über 120 min):
  Wecken bei freiem Essplatz 4, zusammen mit dem zweiten Tisch 2–3 (auf
  1–12 je nach Fassung 0 oder 1, Seed 2 genau an der Grenze); Aufbruchsregel
  am Arbeitsort mit Schichtbeginn statt Aufbruch 7 (Seed 8: 550 min);
  `staff.meal` im Arbeitsblock erlaubt, zusammen mit dem zweiten Tisch: 0,
  keine Serie über 70 min, Hunger-Minimum der Bäcker im Mittel 17,4 statt
  12,6, und `nobody_stays_critical_for_two_hours_seeds_1_to_12` grün. Die
  letzte Variante berührt Notiz 0016 und ist eine Entscheidung für Peter.
  Gegen die Erwartungen aus `mini_7_tage` nachgemessen, verletzt sie auf
  2 von 36 Seeds die Schichtzeit (Verkäufer, 89–90 % statt 90 %, Seeds 7
  und 23): Das Essen in der Schicht zählt nicht als Arbeitszeit.
- **Laufzeit:** `mini_7_tage` braucht 37 % mehr Instruktionen (callgrind)
  und rund 70 % mehr Wandzeit (Release, 3 Läufe im Wechsel: vor #49 0,86 /
  0,77 / 0,81 s, jetzt 1,53 / 1,26 / 1,28 s; Läufe um eine Sekunde, also
  grob). `last_300` (Release, je 3 Läufe im Wechsel auf derselben Maschine,
  zwei Messreihen) braucht 60–75 % mehr Wandzeit: vor #49 19,5 / 20,6 /
  22,8 s und 17,0 / 17,1 / 19,1 s, jetzt 34,5 / 34,1 / 31,8 s und 27,6 /
  30,4 / 33,4 s. Mit `--perf ticks` jetzt im Mittel 2046 ms je Spieltag
  (vorher 1298 ms), p99 der Ticks im Mittel 0,60 ms (vorher 0,48 ms). Die Budgets aus
  `docs/perf/m1.md` (≤ 20 s je Spieltag, Tick-Spitze ≤ 8 ms) halten; Ticks
  über 8 ms kommen in einzelnen Läufen vor, vorher wie nachher (ein Review
  sah 1 gegen 3, die Nachmessung 0 gegen 0). Der Entwurf (6.5) nannte die
  Kosten vernachlässigbar; das trifft nicht zu. Die größten Posten sind
  `estimate_step`, `select_object` und `best_place_of_type`. Gemeldet, nicht
  optimiert. Der zweite Personaltisch kostet nichts Messbares: `last_300`
  mit einem gegen zwei Tische je Betrieb (je 3 Läufe im Wechsel) 35,7 /
  38,7 / 37,8 s gegen 34,7 / 44,3 / 38,9 s, innerhalb der Streuung.
- **Grenzen bis 2.15:** Rückgabe ohne Weg zum Regal, unbegrenzte Tasche, kein
  herrenloser Posten. `AdmissionOpenOnArrival` und `StaffOnDuty` wirken in
  der Schätzung und beim Start eines Untertasks. Die Laufzeitprüfung nutzt
  dort die Zeit des Starts, die Schätzung die erwartete Ankunft; ein
  Untertask, der kurz vor der Öffnung aufbricht, kann zur Laufzeit scheitern.
  Kein Content nutzt die Bedingungen bisher an einem Untertask.
- **Validator (Notiz 0020):** Waren-Tags werden jetzt geprüft, dazu die
  Regeln für `TakeGoods`, `PayForGoods`, `ReturnGoods` und die
  Laden-Bedingungen (Tabelle im Entwurf von #49, Abschnitt 2.6).
- **Offene Punkte für später:**
  - `AbortReason::ShopClosing` ist angehängt, ohne Malus. Auslösen wird es
    der Ladenschluss in 2.5 (#51); bis dahin nur in Tests.
  - Einkauf als Haushaltsaufgabe und Kochen mit Vorrat (2.6),
    Lieferungen und Bestände (2.5), lose Gegenstände und Pfand (2.15).
