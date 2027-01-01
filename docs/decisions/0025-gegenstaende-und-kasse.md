# 0025 – Gegenstände, Ware im Laden und Kasse

- **Status:** angenommen
- **Datum:** 2026-12-16
- **Phase:** 2 (M2, Aufgabe 2.3, Issue #49)
- **Ergänzt durch:** 0026 (Bestand aus Startbestand, Lieferung und Backen
  statt `restock_on_demand`; letzter Einlass und „heute geschlossen“;
  Ladenschluss löst `ShopClosing` aus), 0046 (lose Gegenstände, Größen,
  Handplätze und begrenzte Tasche, herrenlose Posten, Pfand), 0027 und 0032
  (`groceries`, Einkauf für den Haushalt), 0050 (Spieler kauft ein), 0052 (zweiter Platz
  am Kühlschrank), 0077 (Essen in der Werkstatt), 0094 (Vertretung zählt als Personal)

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
  *Nachtrag:* Das Nachfüllen entfiel mit Notiz 0026. Neue IDs entstehen seitdem mit
  jedem `Create` (Gründe in `CreateReason`) und beim Teilen.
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
  *Nachtrag:* Seit Notiz 0046 mit Pfand.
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
  *Nachtrag:* Seit Notiz 0050 nimmt der Spieler Ware im Modus `PlayerAuto`, und
  die Simulation gibt sie selbst zurück. `PlayerActive` bleibt verboten.

**Task-Schicht.**

- `Binding::Item(ItemId)` (Hash-Kennung 2). `Interact(bind: …)` an einer
  Interaktion mit `TakeGoods` bindet den genommenen Posten. Ein
  Waren-Binding ist kein Ort; `Interact.at`, `GoTo`, `Queue.at` und
  `SubTask.pass` dürfen es nicht lesen (Ladeprüfung).
  *Nachtrag:* Seit Notiz 0046 darf `Interact.at` es bei Interaktionen mit einem
  Gegenstand lesen.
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
  *Nachtrag:* umgesetzt in Notiz 0026 (#51) über das Kundenfenster der
  Betriebe.
- `StaffOnDuty("$shop")` (eigene, angehängte Bedingung): Jemand anderes als
  die Käuferin hat zu beiden Zeitpunkten einen Arbeitsblock an diesem Laden.
  Grundlage ist die Ressource `BusinessStaff` (nicht im Hash, aus `Role`
  neu aufbaubar), die #51 weiter nutzen kann.
- Beide Bedingungen prüft die Schätzung, auch für `SubTask`. Zur Laufzeit
  prüft sie nur der Start eines Untertasks.

**Content.**

- `content/goods.ron`: `bread`, `breakfast`, `snack` und `groceries` (nur
  als Typ, keine Auslage führt ihn, 2.6).
  *Nachtrag:* Seit Notiz 0027 (#52) liegt `groceries` im Kiosk. Weitere Waren kamen dazu.
- Objekttypen `bakery_display`, `kiosk_display`, `standing_table`, `fridge`
  und `staff_table`.
- Interaktionen `goods.take_bread`, `goods.take_breakfast`,
  `goods.take_snack` (nur NPC), `checkout.pay` (zwei Akteure, Kundin zuerst,
  40–90 s), `pantry.store`, `food.eat`, `food.eat_out` und `staff.meal`.
  `checkout.pay` steht in den `duty_tags` von Bäcker und Verkäufer.
- Tasks `shop.buy_bread` (Freizeit- und Essensblöcke, `allowed_in: ["shop",
  "eat"]`, O11 nach E1) und `food.eat_now`.
  `bakery.breakfast` und `kiosk.snack` sind jetzt Tasks unter der alten ID:
  Ware nehmen, anstehen, zahlen, am Stehtisch essen. Die gleichnamigen
  Interaktionen entfallen. Die Theke ist nur noch Kasse und Übergabe (F7).
- `mini.ron`: zwei Auslagen und zwei Stehtische in der Bäckerei, zwei
  Auslagen und zwei Stehtische im Kiosk (der zweite seit E4), je zwei
  Personaltische im Personalraum der Bäckerei und im Kiosk-Lager (einer je
  Bäcker bzw. Verkäufer, siehe Folgen), ein Kühlschrank in jeder der 15
  Wohnungen (seit E1).
- `balance.ron`, Abschnitt `goods`: `restock_on_demand: true`. Nimmt jemand
  aus einer leeren Auslage, entsteht ein Stück unbezahlt in der Tasche
  (`CreateReason::Restock`). Das ist ein Platzhalter bis 2.5; einen
  Startbestand brächte 2.5 als eigenen Grund.
  *Nachtrag:* Seit Notiz 0026 (#51) entfallen. Feld, Methode und Zweig sind
  gelöscht, der Abschnitt `goods` ist leer; `CreateReason::Restock` bleibt
  als reservierte Kennung 0. Bestand entsteht durch Startbestand
  (`Initial`), Lieferung (`Delivery`) und Backen (`Produced`).

**Entscheidungen nach der Messung (Peter, E1–E4).**

- **E1:** Kühlschränke in `mini`, O11 (`shop.buy_bread` auch in
  Essensblöcken) und Personalessen im harten Arbeitsblock kommen als Paket.
  `staff.meal` steht in den erlaubten Tags jedes Arbeitsblocks
  (`work_tags`); Notiz 0016 erlaubte dort nur Toilette und Wasser. Anderes
  Essen (Tag `eat`) bleibt im Arbeitsblock eine Planabweichung.
- **E2:** Das Personalessen am eigenen Arbeitsort zählt für die Erwartung
  „Schichtzeit“ (`ShiftAttendance`) als Anwesenheit, eine Pause im Laden.
  Gezählt wird ab der Ankunft am Personaltisch, nur wenn er in der Einheit
  des Arbeitsorts steht (Laden mit Personalraum bzw. Lager, je
  Viertel-Kopie); der Weg zum Tisch und Essen anderswo zählen nicht. Die
  Schwelle bleibt 90 %. Der Pflicht-Merker der Report-Zeile bleibt
  unverändert, Arbeitsstunden und Öffnungsprüfung sehen das Essen nicht als
  Dienst. Umfang (Review, `mini_7_tage`, Seeds 1–36, 936 Schichten von
  Bäckern und Verkäufern): 469 Personalessen im harten Arbeitsblock, alle am
  eigenen Arbeitsort, in 463 Schichten eines und in 3 zwei, je Essen
  höchstens 20 min (im Mittel 14,6). Angerechnet werden im Mittel 7 min je
  Schicht; der niedrigste Anteil mit Essen ist 92 %, entscheidend ist das
  Essen nur in den 5 Schichten mit 88,8–89,7 % Pflicht. Eine Obergrenze
  hat die Prüfung nicht. Elfmal essen beide Verkäufer gleichzeitig (0,2–11
  min). Der Ruf „Kunde wartet“ (Priorität 80) kann das Essen (40)
  unterbrechen; von 445 Essen ganz im Schichtfenster enden 3 vor der
  Mindestdauer von 10 min (Ursache nicht einzeln verfolgt).
- **E3:** Der zweite Personaltisch in der Bäckerei bleibt.
- **E4:** Ein zweiter Stehtisch im Kiosk gegen den Abbruch nach dem
  Bezahlen (O25). In #49 gemessen, aber nicht geliefert, weil er
  `every_placed_npc_interaction_starts_within_a_week` rot machte. Peter hat
  danach den Tisch und eine Anpassung dieses Tests entschieden; beides kam
  als eigener PR nach #86 (siehe Folgen, „Abbruch nach dem Bezahlen“).

**Kennzahlen und Szenario.** Report-Zeilen `einkaeufe`, `umsatz_cent`,
`rueckgaben`, `verzehr`, `vorrat_stueck` (nur mit Werten) sowie
`ware_ohne_eigentuemer` und `unbezahlt_ohne_task` (an jedem Tag). Die
Erwartung `ItemConservation` („Waren-Erhaltung“) prüft am Tagesende die
Lücke je Ware, herrenlose Posten, die Welt-Invarianten und Rückgaben aus dem
Sicherheitsnetz. `mini_7_tage` und `last_300` haben sie.
*Nachtrag:* Seit Notiz 0046 sind herrenlose Posten erlaubt, wenn sie lose oder in einem
öffentlichen Behälter liegen.

## Bewusste Abweichungen

Vom Issue-Text (Festlegung O24):

- **`MoneyCoversGoods` statt `MoneyAtLeast`** an der Kasse. Der Preis hängt
  an der getragenen Ware, ein fester Betrag wäre bei mehreren Waren falsch.
  #79 Teil B schreibt noch „`MoneyAtLeast` prüft die Summe“ und muss
  nachziehen.
- **`restock_on_demand`** ist eine zusätzliche Erzeugungsquelle bis 2.5. Die
  Erhaltung gilt weiter, weil die Zähler sie als Erzeugung führen.
  *Nachtrag:* mit Notiz 0026 (#51) entfernt.
- **Zwei Auslagentypen** (`bakery_display`, `kiosk_display`) statt einem.
  2.5 darf sie zu einer Auslage zusammenlegen.
  *Nachtrag:* Sie bleiben getrennt (Notiz 0026); das Sortiment steht in
  `businesses.ron`, die Ladeprüfung hält es mit den Auslagen zusammen.

Vom Projektplan-Beispiel „Einkaufen in der Bäckerei“, das jetzt angepasst
ist (O26): kein `GoTo($shop)` vorn, weil `Interact` selbst reist und nur der
erste Blattschritt seinen Slot während der Reise reserviert;
`allowed_in: ["shop", "eat"]` statt `free_time`/`errand` (die Tagespläne kennen
diese Tags nicht); `StaffOnDuty` neben `AdmissionOpenOnArrival`; keine
Übergabe von `$goods` an das Essen, `ConsumeTag` findet die Ware des Tasks
selbst; `MoneyCoversGoods` an der Kasse statt `MoneyAtLeast(4)` am Task.

Zum Entwurf von #49 (Auswahl, die anderen stehen in den Commit-Nachrichten):

- `staff.meal` (O3) ist gebaut. Nach der Festlegung kommt es nur, wenn die
  Sonde rot zeigt. Ohne `staff.meal` war `mini_7_tage` nach F7 rot
  (Verkäuferin Tag 1 mehr als 120 min unter Hunger 10). Statt eines Tisches
  im Personalraum der Bäckerei stehen dort und im Kiosk-Lager je zwei (erst
  je einer, der zweite seit daed059, siehe Robustheit nach F7). Seit E1 ist
  `staff.meal` auch im harten Arbeitsblock erlaubt (Abweichung von Notiz
  0016).
- **Kühlschränke in `mini`** (Entwurf, Commit 11) kamen erst nach E1, im
  selben Paket wie O11 und das Personalessen im Arbeitsblock. Allein machten
  sie drei Tests rot (siehe Folgen, „Brotkauf in `mini`“).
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
  *Nachtrag:* In Notiz 0026 (#51) trägt das Kundenfenster die Öffnung nach
  Personal; beide Bedingungen bleiben unverändert.
- **Getragene Posten zusammenfassen.** Verworfen: Bindings würden ungültig,
  die Tasche ist klein.
- **Startbestand in den Auslagen.** Verschoben auf 2.5 mit Lieferungen.
  *Nachtrag:* umgesetzt in Notiz 0026 (#51).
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
- **Messwerte** (`mini_7_tage`, Seed 1; vorher = Stand vor F7 mit allen
  Sim-Änderungen von #49, nachher = Stand mit F7 und einem Personaltisch je
  Betrieb, Tisch 2 = mit zweitem Personaltisch, ohne Kühlschränke, E1–E3 =
  geliefert (bcb6863), E4 = dazu ein zweiter Stehtisch im Kiosk, nach #86
  geliefert und dort nachgemessen, gleiche Werte). Die Sonde
  `probe_staff_breakfast` in `city_headless` (`#[ignore]`) misst sie,
  Einkäufe, Umsatz und Unterbrechungen stammen aus der CSV:

  | Messgröße | vorher | nachher | Tisch 2 | E1–E3 | E4 |
  | --- | --- | --- | --- | --- | --- |
  | Hunger-Minimum der Bäcker, Tag 1–7 | 10,4 / 12,7 / 15,8 / 14,3 / 13,0 / 13,3 / 43,1 | 12,4 / 17,2 / 25,4 / 21,4 / 16,6 / 13,6 / 37,6 | 30,0 / 12,1 / 14,6 / 25,1 / 22,1 / 21,3 / 36,8 | 27,0 / 21,5 / 29,4 / 12,7 / 21,5 / 12,4 / 31,8 | 32,9 / 24,7 / 21,0 / 14,4 / 13,2 / 16,5 / 44,5 |
  | `bakery.breakfast` beendet (7 Tage) | 60 | 73 | 73 | 66 | 57 |
  | `kiosk.snack` beendet (7 Tage) | 169 | 87 | 78 | 82 | 153 |
  | Mehrfach je Bewohner und Tag, Frühstück / Imbiss (O23) | 4 / 53 | 6 / 22 | 5 / 21 | 5 / 21 | 2 / 53 |
  | Brot gekauft (Stück) | – | – | 0 | 8 | 3 |
  | Kundinnen bedient, Bäckerei / Kiosk, Tag 1–6 | keine Schlange | 74 / 112 | 74 / 108 | 76 / 107 | 60 / 154 |
  | Ungeduld in 6 Tagen | – | 1 (Kiosk, Tag 1) | 2 (Kiosk, Tag 1 und 5) | 2 (Kiosk, Tag 1) | 1 (Kiosk, Tag 1) |
  | Unterbrechungen durch Rufe | – | 184 | 177 | 175 | 205 |
  | Abbruch nach dem Bezahlen (O25) | – | Imbiss 25 von 113, Frühstück 1 von 74 | Imbiss 30 von 110, Frühstück 1 von 74 | Imbiss 25 von 109, Frühstück 2 von 68 | Imbiss 1 von 155, Frühstück 0 von 57 |
  | Umsatz in 7 Tagen, Bäckerei / Kiosk | – | 281,20 € / 336,00 € | 281,20 € / 324,00 € | 286,40 € / 321,00 € | 227,10 € / 462,00 € |

  Zum Vergleich: Notiz 0024 maß mit einem Test-Task an Tag 1 7 von 11
  Wartenden, die aus Ungeduld gingen. Die Schwelle aus O3 (Hunger-Minimum
  eines Bäckers unter 20) war schon vor F7 erreicht; der Befund gehört zum
  Stand vor #49. `staff.meal` wird über 7 Tage 20-mal genutzt (mit zweitem
  Tisch 22-mal), nie im Arbeitsblock; mit E1 33-mal, davon 10-mal im
  Arbeitsblock (Bäcker 2, Verkäufer 8). Bäcker frühstücken nicht mehr bei
  der Bäckerei.
- **Abbruch nach dem Bezahlen (O25):** Ist kein Stehtisch frei, bricht der
  Task mit „Bedingung nicht erfüllt“ und Malus ab. Am Kiosk mit einem Tisch
  sind das 22 % der Imbisse (mit dem zweiten Personaltisch 27 %, mit E1–E3
  auf Seed 1 25 von 109, über die Seeds 1–36 881 von 3889, 22,7 %). Die
  bezahlte Ware bleibt in der Tasche und wird später gegessen: Über 7 Tage
  ist der Verzehr gleich den Einkäufen, mit dem zweiten Personaltisch bis
  auf einen Imbiss, der am Ende des Laufs noch bezahlt getragen wird.
  Peter hat einen zweiten Stehtisch im Kiosk entschieden (E4), geliefert
  nach #86 zusammen mit der Anpassung des Wochen-Tests (unten). Gemessen
  (Release, `mini_7_tage`, Seeds 1–36, main 4099b3d gegen main mit
  `kiosk_table_2`; dieselben Werte hatte die Messung auf bcb6863 in #49):
  - Abbruch nach dem Bezahlen beim Imbiss 881 von 3889 begonnenen (22,7 %)
    → 78 von 4769 (1,6 %), auf Seed 1 25 von 109 → 1 von 155; beim
    Frühstück 52 → 21 (alle Frühstücksabbrüche 54 → 21). Dazu kommt mit dem
    Tisch ein Brotkauf, der nach dem Bezahlen abbricht (ohne ihn keiner):
    Seed 28, Tag 5 07:52, zu Hause ist keine Alternative des `FirstOf`
    ausführbar („Bedingung nicht erfüllt“). Am einzigen Slot des
    Kühlschranks isst gerade ein Mitglied desselben Haushalts (`food.eat`,
    noch knapp 6 min); `food.eat` und `pantry.store` brauchen beide diesen
    Slot. Der Hunger (54) hätte das Essen erlaubt. Das Brot wird später
    gegessen. „Bedingung nicht erfüllt“ insgesamt 933 → 100. Ein Brotkauf
    kann so auch ohne den Tisch abbrechen (offen, nicht Teil von E4).
    *Nachtrag:* behoben mit dem zweiten Slot am Kühlschrank (Notiz 0052,
    #94).
  - Nebenwirkungen: 23 % mehr Imbisse (3864 → 4732 Einkäufe), Mehrfach-Imbiss
    auf Seed 1 21 → 53 (O23, so viele wie vor F7), weniger Frühstück (2341 →
    2129) und Brot (250 → 215 Stück, weiter in allen 36 Läufen). Umsatz über
    36 Läufe: Kiosk 11 592 € → 14 196 €, Bäckerei 9770,80 € → 8842,70 €.
    Ungeduld 30 → 38. Verzehr gleich Einkäufen in allen 36 Läufen.
  - `mini_7_tage`: 1 Verstoß statt 0 (Seed 27, Tag 7: ein Bäcker über
    120 min unter Hygiene 10 im Schlaf, bis 03:10). Es ist das latente
    Muster aus #87 (dort am Pendler beschrieben): Nach der Schicht schläft
    der Bäcker bis 20:41. In den vier Entscheidungen danach ist die Dusche
    Kandidat ohne Planstrafe (Score 34–39, Hygiene 23–19), gewählt werden
    Fernsehen, Kochen, Wasser und um 21:58 mit Hygiene 19 das Bett
    (Entscheidungsprotokoll, temporäre Sonde). Anders als in #87
    beschrieben verliert die Dusche hier nicht durch die Planstrafe des
    Schlafblocks, sondern im gewichteten Wurf (Freizeit- und Nachtblock);
    #87 sollte um diesen Weg ergänzt werden. Der Fall wird hier nicht
    weggeregelt, sondern gehört zu #87.
  - `pantry.store` startet auf den Seeds 1, 3, 11, 21 und 35 nie (ohne den
    Tisch: 10, 30, 35; Einlagerungen über 36 Läufe 111 → 88). Auf den
    Seeds 1–3 startet es ohne den Tisch 1 / 3 / 1-mal, mit ihm 0 / 2 / 0-mal.
  - `last_300`: Wandzeit (Release, je 3 Läufe im Wechsel, dasselbe Binary
    mit dem Content von main bzw. mit dem Tisch) 33,6 / 29,2 / 30,4 s
    gegen 30,5 / 27,9 / 30,0 s (Median 30,4 s gegen 30,0 s, innerhalb der
    Streuung). Vorrat höchstens 5 Stück (vorher 4).

  **Testanpassung.** Mit dem Tisch wurde
  `every_placed_npc_interaction_starts_within_a_week` auf Seed 1 rot, weil
  `pantry.store` dort nie startet. `pantry.store` ist in `shop.buy_bread`
  der zweite Zweig eines `FirstOf` hinter `food.eat_now` und kein
  impliziter Kandidat (`StoreGoods`); es kommt nur, wenn jemand satt mit
  Brot heimkommt. Ob das in einer Woche geschieht, hängt an wenigen Würfen,
  nicht an der Anlass-Regel, die der Test sichern soll. Seitdem gilt:
  Interaktionen, die Tasks nur als spätere Alternative eines `FirstOf`
  erreichen und kein impliziter Kandidat sind, müssen nur auf einem der
  Seeds 1–3 starten (Vereinigung); alle anderen weiter je Seed. Die Menge
  wird aus der Registry ermittelt (`fallback_only_interactions`), auf dem
  Content ist es genau `pantry.store`; das hält
  `fallback_only_interactions_of_the_content` fest. Den Zweig selbst sichert
  `satiated_buyer_stores_bread_hungry_buyer_eats` deterministisch im
  Testviertel der Kasse (satt: Ankunft an `pantry.store`, Brot als Ware des
  Haushalts im Kühlschrank; hungrig: `food.eat`, Kühlschrank leer).
  *Nachtrag:* Seit #52 ist die Menge leer, `pantry.store` startet wieder je Seed.
  Mutationsprobe: Ohne den Zweig in `shop.buy_bread` werden beide neuen
  Tests rot. Grenze: Mit dem Tisch hängt die Vereinigung auf den Seeds
  1–3 allein an Seed 2 (zwei Einlagerungen). Die Snapshots `baker`,
  `commuter` und `retiree` sind mit dem Tisch erneuert (Begründung im
  Commit): Die Rentnerin isst ihren Imbiss Tag 2 am Kiosk statt nach dem
  Abbruch in der Bäckerei (am ersten Tisch, der jetzt frei ist; die
  Commit-Nachricht nennt fälschlich den zweiten), die übrigen Abläufe
  verschieben sich über andere Kundschaft in Bäckerei und Kiosk.
- **Brotkauf in `mini`.** Ohne Kühlschrank hat `shop.buy_bread` keinen
  gültigen letzten Schritt; bis E1 gab es in `mini` keinen Brotkauf.
  Gemessen mit Kühlschränken in allen 15 Wohnungen (Release, 7 Tage,
  Erwartungen aus `mini_7_tage`, Seeds 1–36; die ersten fünf Zeilen auf dem
  Stand mit zweitem Personaltisch vor E2, die letzte geliefert):

  | Variante | Verstöße (Seeds) | Brot gekauft: Läufe / Stück | Tests Seeds 1–3 bzw. 1–12 |
  | --- | --- | --- | --- |
  | ohne Kühlschränke (Stand) | 6: Bäcker-Hunger (7, 17, 21, 29, 30, 32) | 0 / 0 | grün; 1–12 rot (Seed 7) |
  | nur Kühlschränke | 8: Bäcker-Hunger (2, 16, 17, 21, 30, 32), Pendler-Hygiene (7, zweimal) | 14 / 19 | rot: Hunger Seed 2, Duschen Seed 7, `pantry.store` startet auf Seed 1 nie |
  | mit `staff.meal` im Arbeitsblock | 3: Bäcker-Hunger (21), Schichtzeit 89 % (2, 18) | 12 / 18 | rot: auf Seed 2 kein Brotkauf |
  | mit `shop.buy_bread` auch in Essensblöcken (O11) | 5: Bäcker-Hunger (8, 12, 21, 24), Verkäufer-Hunger (33) | 36 / 256 | rot: 1–12 (Seeds 8, 12), `pantry.store` auf Seed 3 nie |
  | beides | 5: Schichtzeit 89–90 % des Verkäufers (9, 25, 28, 31, 32) | 36 / 250 | alle vier grün, auch 1–12; von `city_sim` und `city_headless` nur der Snapshot `tagesablaeufe_drei_bewohner` rot |
  | beides mit E2 (geliefert, bcb6863) | 0 | 36 / 250 | alle grün, Snapshots erneuert |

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

  Peter hat entschieden: Kühlschränke, O11 und `staff.meal` im Arbeitsblock
  kommen zusammen (E1), das Personalessen am Arbeitsort zählt als
  Schichtzeit (E2). Damit sind alle 36 Läufe ohne Verstoß. Gegenprobe mit
  demselben Stand, aber ohne E2 in der Prüfung: wieder die 5 Verstöße der
  Schichtzeit (Seeds 9, 25, 28, 31, 32).
  `every_placed_npc_interaction_starts_within_a_week` nimmt
  `goods.take_bread` nicht mehr aus; `pantry.store` startete dort auf den
  Seeds 1 und 3 aber nur genau einmal und muss seit E4 nur auf einem der
  Seeds 1–3 starten (siehe O25). Auf Seed 1 kauft `mini_7_tage` vor E4 8
  Brote in 6 Tagen, mit E4 3, `mini_purchases_with_checkout` prüft
  Brotkauf und Kühlschrank.
- **Vorrat im Kühlschrank (O28):** Ohne Kühlschrank nicht messbar
  (`vorrat_stueck` bleibt leer). Mit Kühlschränken (Seeds 1–36, Summe über
  alle Haushalte am Tagesende) höchstens 3 Stück (nur Kühlschränke), 6
  (O11) bzw. 5 (beides, so auch geliefert), über die Seeds 1–12 höchstens 2.
  Der Vorrat wächst nicht: Geliefert liegt die Summe über die 36 Läufe an
  den Tagen 1–6 bei 9 / 10 / 9 / 10 / 7 / 5 Stück, am Sonntag (Laden zu)
  bei 0; 20 von 36 Läufen haben an einem Tagesende Vorrat. Auf Seed 1 bleibt
  an keinem Tagesende etwas liegen. Selten liegt auch ein Frühstück im
  Kühlschrank (Seeds 8 und 21). In `last_300` höchstens 4 Stück. Eine
  Obergrenze ist nicht nötig. Mit E4 höchstens 3 Stück, die Summe an den
  Tagen 1–6 bei 7 / 4 / 2 / 8 / 4 / 8, 17 von 36 Läufen mit Vorrat, in
  `last_300` höchstens 5.
- **Robustheit nach F7:** Die Test-Seeds 1–12 sind grün (seit E1). Mit
  einem Personaltisch je Betrieb lag auf den Seeds 4, 8, 10 und 11 ein
  Verkäufer oder Bäcker 140–310 min unter Hunger 10, auf Seed 8 zweimal (Tag 4 und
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
  sperrte die Aufbruchsregel. Ein Test über die Seeds 1–12 zeigte das und
  lief bis zur Entscheidung nur mit `--ignored`; der Test über 1–3 sowie 4,
  8, 10 und 11 war grün. Mutationsproben vor E1: Ohne beide zweiten Tische
  wurde er auf genau diesen vier Seeds rot, ohne den im Kiosk-Lager auf 10
  und 11. Ohne den zweiten Tisch in der Bäckerei allein blieb er grün, nur
  der Snapshot `tagesablauf_baker` änderte sich. Gegenprobe über die Seeds
  1–36 mit nur dem zweiten Kiosk-Tisch (Erwartungen aus `mini_7_tage`): 4
  statt 6 Verstöße, alle Bäcker-Hunger (Seeds 15, 17, 21, 30), auf 1–12
  keiner. Ein Nutzen des zweiten Bäckerei-Tisches ist damit nicht belegt; die
  Bäcker-Fälle hängen am Wurf, nicht an der Belegung. Er bleibt (E3).
  Gemessen, aber nicht übernommen (Seeds 1–36, Episoden über 120 min):
  Wecken bei freiem Essplatz 4, zusammen mit dem zweiten Tisch 2–3 (auf
  1–12 je nach Fassung 0 oder 1, Seed 2 genau an der Grenze); Aufbruchsregel
  am Arbeitsort mit Schichtbeginn statt Aufbruch 7 (Seed 8: 550 min);
  `staff.meal` im Arbeitsblock erlaubt, zusammen mit dem zweiten Tisch: 0,
  keine Serie über 70 min, Hunger-Minimum der Bäcker im Mittel 17,4 statt
  12,6, und der Test über die Seeds 1–12 grün. Die letzte Variante berührt
  Notiz 0016 und war eine Entscheidung für Peter.
  Gegen die Erwartungen aus `mini_7_tage` nachgemessen, verletzt sie auf
  2 von 36 Seeds die Schichtzeit (Verkäufer, 89–90 % statt 90 %, Seeds 7
  und 23): Das Essen in der Schicht zählt nicht als Arbeitszeit.

  Peter hat die letzte Variante übernommen (E1) und das Personalessen am
  Arbeitsort als Schichtzeit gewertet (E2). Seitdem ist
  `nobody_stays_critical_for_two_hours` ein Test über die Seeds 1–12 ohne
  `--ignored` (10,5 s im Testprofil statt 13,7 s + 6,3 s für die beiden
  früheren Tests). Mutationsproben auf dem gelieferten Stand: Ohne
  `staff.meal` in den erlaubten Tags des Arbeitsblocks wird er rot (Seeds 8
  und 12, ein Bäcker 130 min unter Hunger 10), ebenso
  `every_placed_npc_interaction_starts_within_a_week` (`pantry.store` auf
  Seed 3). Ohne die zweiten Personaltische (beide, nur Kiosk, nur Bäckerei)
  bleibt er grün. Den zweiten Tisch in der Bäckerei sichert der Snapshot
  `tagesablauf_baker`, den im Kiosk-Lager kein Test mehr; ohne ihn sind
  auch die Seeds 1–36 (Release, Erwartungen aus `mini_7_tage`) ohne
  Verstoß, Brot 245 statt 250 Stück. Über die Seeds 1–36 (Sonde, je Seed
  das niedrigste Hunger-Minimum beider Bäcker bzw. beider Verkäufer, alle
  10 min gemessen): Bäcker im Mittel 15,4, auf einem Seed unter 10 (Seed
  33: 3,1, kürzer als 120 min); Verkäufer im Mittel 26,8, nie unter 10
  (niedrigstes 13,3).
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
  E1–E3 (bcb6863) gegen 812c38f, je 3 Läufe im Wechsel, Release:
  `mini_7_tage` 1,32 / 1,28 / 1,25 s gegen 1,28 / 1,29 / 1,26 s (Median
  1,28 s gegen 1,28 s), `last_300` 28,2 / 28,4 / 29,3 s gegen 28,6 / 27,4 /
  27,6 s (Median 28,4 s gegen 27,6 s, +3 %).
- **Grenzen bis 2.15:** Rückgabe ohne Weg zum Regal, unbegrenzte Tasche, kein
  herrenloser Posten. `AdmissionOpenOnArrival` und `StaffOnDuty` wirken in
  der Schätzung und beim Start eines Untertasks. Die Laufzeitprüfung nutzt
  dort die Zeit des Starts, die Schätzung die erwartete Ankunft; ein
  Untertask, der kurz vor der Öffnung aufbricht, kann zur Laufzeit scheitern.
  Kein Content nutzt die Bedingungen bisher an einem Untertask.
- **Validator (Notiz 0020):** Waren-Tags werden jetzt geprüft, dazu die
  Regeln für `TakeGoods`, `PayForGoods`, `ReturnGoods` und die
  Laden-Bedingungen (Tabelle im Entwurf von #49, Abschnitt 2.6).
- **Hashes nach E1–E3** (bcb6863, Release; `DayPlan` hasht `staff.meal` in
  den erlaubten Tags des Arbeitsblocks): `mini_7_tage` Seed 1, Tag 1–7
  `a0113678a944ecf9` / `e06a1a7487c2df70` / `f2bc41053ce24ef1` /
  `5fa3a38c1a4b4fbd` / `2ff45c7b91c7598a` / `c6ed8e1ef1efafaa` /
  `0c556764e369f755` (812c38f: Tag 7 `609f723e03fb0516`); `last_300` Tag
  13/14 `d6e28ab1475bd35c` / `e53f90a1ca34897d` (812c38f:
  `a15f8ad22a861e62` / `319af75bc4c2ebe1`). O11 allein (8ec62b0) ändert
  keinen Hash.
- **Hashes nach E4** (Release; nur Content und Tests geändert):
  `mini_7_tage` Seed 1, Tag 1–7 `4e662cb0a7431b9a` / `65369047d45bf151` /
  `cf86f165fec08df0` / `1e4cf38c8591e148` / `0c753611e641a87a` /
  `8131a1f5ff299a94` / `66655fd82c3a8aee`; `last_300` Tag 13/14
  `d1b1d9bc954fc7f3` / `2bf8f6b576f8e103`. Ohne den Tisch (main 4099b3d)
  gelten die Hashes nach E1–E3.
- **Stand der O-Fragen nach E1–E4:** O11 umgesetzt (E1). O25 erledigt: der
  zweite Stehtisch im Kiosk (E4), geliefert nach #86 (siehe Abbruch nach dem
  Bezahlen). O27 unverändert (`est.worst` mit voller Wartezeit), nicht
  erneut gemessen. O28 gemessen, keine Obergrenze.
- **Offene Punkte für später:**
  - `AbortReason::ShopClosing` ist angehängt, ohne Malus. Auslösen wird es
    der Ladenschluss in 2.5 (#51); bis dahin nur in Tests.
    *Nachtrag:* Seit Notiz 0026 lösen es der Ladenschluss (`close_shop`)
    und der Vorabbruch in `run_steps` aus.
  - Einkauf als Haushaltsaufgabe und Kochen mit Vorrat (2.6),
    Lieferungen und Bestände (2.5), lose Gegenstände und Pfand (2.15).
    *Nachtrag:* Lieferungen und Bestände sind mit Notiz 0026 (#51)
    umgesetzt, lose Gegenstände mit Notiz 0046 (#79, Teil A), Einkauf und
    Vorrat mit Notiz 0027 (#52).
