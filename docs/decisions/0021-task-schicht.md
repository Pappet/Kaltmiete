# 0021 – Task-Schicht: Schritte, Bindings, Kompensationen

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 2 (M2, Aufgabe 2.1, Issue #47)
- **Ergänzt durch:** 0022 (belegte Objekte in der Objektwahl), 0024 (`Queue`,
  Unterbrechungen, Malus je Grund), 0025 (Waren, `ReturnGoods`), 0027
  (Haushaltsaufgaben), 0028 (`Order`, `CancelOrder`), 0030 (beste Instanz je Task,
  Kunden-Slots), 0046 (Gegenstände, neue Quellen), 0048 (Werte in `balance.ron`), 0050
  und 0058 (Spieler), 0052 (Ruf erledigt), 0081 (`DrinkingSpot`)

## Kontext

Bis M1 ist jede Aktion genau eine Interaktion an einem Objekt
(`execution::CurrentTask`, Notiz 0008). Für Einkaufen, Bestellen und
Arbeitsabläufe (2.3, 2.8) braucht die Simulation Aktionen aus mehreren
Schritten über mehrere Orte. Ein Schritt muss Ziele an spätere Schritte
weitergeben. Ein Abbruch darf keine halben Zustände hinterlassen, etwa
bezahlte, aber nicht mitgenommene Ware.

Randbedingungen:

- Determinismus wie bisher: keine `HashMap`-Iteration in Entscheidungen,
  Zufall nur aus `AgentRng`, Abarbeitung nach `AgentId`.
- Der Zustand geht vollständig in den Hash, der Ereignissprung muss weiter
  dasselbe Ergebnis liefern wie der Lauf Tick für Tick.
- Ein-Schritt-Interaktionen sollen sich genau so verhalten wie vorher. Die
  Snapshots aus `tests/tagesablauf.rs` sollen unverändert bleiben.
- Aus #61, Abschnitt 3, gelten diese Empfehlungen als entschieden:
  - **F25:** Wecker und Weckreiz bleiben. Interrupts gibt es nur für äußere
    Ereignisse.
  - **F26:** Kein Fortsetzen. Effekte über die Zeit gelten anteilig,
    Abschlusseffekte nicht. Danach folgt eine Neuwahl mit Malus. Notiz 0024
    nimmt den Malus für „Unterbrochen“ und für den Abbruch durch einen
    Partner wieder heraus.
  - **F28:** Kein Bewegungsfaktor je Agent in M2 (Erschöpfung „Bewegung
    10 % langsamer“ kommt später). Grund: Bewertung und Ausführung nutzen
    dieselbe Routenfunktion (Notiz 0008), ein Faktor je Agent träfe beide.
  - **F23:** `balance.ron` legt 2.4 an. Hier angeglichen sind nur die
    Zeilen von `content/README.md`, die F23 nennt: `objects.ron`,
    `interactions.ron`, `tasks.ron` als Einzeldateien und `balance.ron`
    statt `balancing.ron`.

## Entscheidung

**Format.**

- `content/tasks.ron` wird über `city_content` gelesen (`TaskDef`, `StepDef`).
- Kopf eines Tasks:
  - `id`, `name`;
  - `bind_at_start` (Quellen `Home` und `BestPlaceOfType(Raumtyp)`);
  - `inputs` (nur für Untertasks);
  - `conditions` (`NeedBelow`, `HasRole`);
  - `advertises`, `allowed_in`, `max_duration`.
- Schritte:
  - `Interact(id | tag, at, bind, compensate, discharges)`;
  - `GoTo`;
  - `Wait(until, timeout)`;
  - `FirstOf([…])`;
  - `SubTask(task, pass)`.
- Seit Notiz 0046 kommen dazu: die Quellen `FrontOf`, `CarriedGoods` und
  `LeastRecentlyVisitedPlace`, die Bedingung `MoneyAtLeast` und der Schritt
  `WeightedOf`.
  Aus anderen Notizen: die Quelle `AssignedJob` (0028), die Bedingungen
  `AdmissionOpenOnArrival` und `StaffOnDuty` (0025), das Feld `household` (0027).
- Bindings werden als Zeichenkette `"$name"` gelesen.
- Ladeprüfungen:
  - Jedes Binding ist gesetzt, bevor es gelesen wird. Nach `FirstOf` zählen
    nur die Bindings, die alle Alternativen setzen.
  - Interaktions-IDs und Tags existieren.
  - `max_duration` ist größer als null.
  - `Wait(until: ObjectFlag(…))` liest kein Ort-Binding und nur ein Flag,
    das ein Objekttyp als `Bool` in `state` führt. Dafür kennt die Prüfung
    die Art jedes Bindings: `bind_at_start` ergibt einen Ort, `bind` ein
    Objekt, `inputs` bleiben offen, nach `FirstOf` mit verschiedenen Arten
    ebenso.
    *Nachtrag:* `AssignedJob` ergibt ein Objekt (0028). Waren-Quellen und `bind` beim
    Nehmen ergeben einen Posten (0025, 0046).
  - Untertasks bekommen genau ihre `inputs` übergeben und bilden keine Kreise.
- Die Meldungen nennen Task, Schritt und Binding, z. B. „Schritt 2
  (Interact) liest `$tap`, bevor es gesetzt ist“.
- Die Prüfungen laufen im Sammel-Schema des Validators (Notiz 0020): je Task
  ein Befund (der erste, weil spätere Schritte auf den Bindings der früheren
  aufbauen), dazu ein SubTask-Kreis, alle als Regel 7 (Verweise) im Bereich
  `tasks.ron`. `city_headless --validate` meldet sie; `Registry::load_dir`
  liefert wie bisher den ersten als Fehler.
- `Queue` (2.2) und `Order` (2.8) kommen als weitere Varianten von `StepDef`
  hinzu; die Ausführung verzweigt je Schrittart.

**Ein-Schritt-Tasks.**

- Jede Interaktion ist ein impliziter Task mit derselben ID und einem Schritt
  `Interact(id: …, at: "$object")`.
- Das Objekt bindet die Aktionswahl beim Start.
- Die Ausführung kennt keinen Sonderweg. Für diese Tasks gelten:
  - keine Höchstdauer (die Grenzen setzt der Interaktionsvertrag);
  - dieselben Weckungen;
  - keine zusätzlichen Zufallswürfe.

**Zustand.**

- `CurrentTask` wird mehrschrittig:
  - `step` zählt die ausgeführten Schritte (`Interact`, `GoTo`, `Wait`, auch
    in Untertasks). `FirstOf` und `SubTask` zählen nicht.
  - `frames` hält je Task bzw. Untertask Schrittindex, gewählte Alternativen
    und Bindings.
  - `compensations` hält die registrierten Kompensationen mit Ziel,
    registrierendem Schritt und Erledigt-Markierung.
  - `deadline` ist das Ende der Höchstdauer.
  - Alles geht in den Hash.
- Ein gebundenes Ziel wird nie neu gesucht. `Interact` an einem gebundenen Ort
  wählt das Objekt in der Einheit dieses Orts (`tasks::select_object`).
  Kriterien sind der kürzeste Weg, dann `ObjectId`, dann Interaktions-ID.
  Vertrag und Zugang werden bei Ankunft geprüft.
  *Nachtrag:* Freie Objekte gehen vor belegten (Nachtrag zu #190 in Notiz 0022).

**Reservierung je Schritt.**

- Vor dem Aufbruch zu einem `Interact`-Schritt reserviert der Agent dessen
  Slot. Höchstens eine Reservierung je Agent (Notiz 0009).
- `GoTo` reserviert nichts.
- Bei Ankunft geht die Reservierung in die Belegung über.

**Aktionswahl.**

- Kandidaten sind Tasks: die impliziten wie bisher, dazu alle Tasks aus
  `tasks.ron` ohne `inputs`.
- Ein zusammengesetzter Task wird über seine Schritte geschätzt, mit denselben
  Funktionen wie in der Ausführung (`PlaceIndex::route`, `select_object`):
  - **Wegkosten:** Summe der Wege über alle Schrittorte.
  - **Dauer:** Wege plus erwartete Schrittdauern plus Wartezeit in
    Warteschlangen. Erwartet heißt bei Interaktionen die Mitte des Bereichs
    `(min + max) / 2`, bei `Wait` 0, wenn die Bedingung schon gilt, sonst das
    Zeitlimit. Die Wartezeit ist 0 bis 2.2.
  - **Geldkosten** (Notiz 0019): `economy::money_cost` der Preissumme aller
    `Interact`-Schritte (`interaction_price`), gegen den Kassenstand bei der
    Wahl. `MoneyAtLeast` prüfen Schätzung und Ausführung mit derselben
    Funktion (`check_interaction_conditions` über `select_object` und
    `target_startable`); die Schätzung nimmt dafür den Kassenstand abzüglich
    der Preise früherer Schritte, weil erst deren Abschluss bucht.
    `TransferMoney` bucht der Abschluss jedes Schritts, ein Abbruch mitten in
    einer Interaktion nicht (Abschlusseffekt).
  - Die Dauer ist **kein Score-Term**. Auch der Projektplan („Kosten- und
    Dauerschätzung“) nennt nur Wegkosten und Geld als Malus. Die Dauer
    begrenzt, was angeboten wird (Höchstdauer, Aufbruch zur Schicht), und
    steht im `DecisionLog` (`CandidateScore::duration_ticks`).
- Ein zusammengesetzter Task ist nur dann Kandidat, wenn
  - die Schätzung mindestens einen `Interact`-Schritt erreicht (Objekt, Slot
    und Ort des Kandidaten kommen aus dem ersten; ein Task nur aus `GoTo`,
    `Wait` und Untertasks ohne `Interact` wird nie gewählt; die Ladeprüfung
    lehnt ihn nicht ab, weil `FirstOf` und `SubTask` das nicht genau
    entscheiden lassen, als Untertask bleibt er nutzbar),
  - alle Ziele erreichbar und bei der geschätzten Ankunft zugänglich sind,
  - die Verträge gelten,
  - die erwartete Dauer die Höchstdauer nicht überschreitet und
  - die ungünstigste Dauer nicht über den Aufbruch zur Schicht hinausreicht
    (außer Pflichten).
- Werbung, Planblock-Tags, Anlass (Notiz 0017) und Vorlieben kommen aus dem
  Task-Kopf.
- Teilscores, Planabweichung, Wecker und Weckreiz bleiben für
  Ein-Schritt-Tasks unverändert.
- `FirstOf` nimmt in Schätzung und Ausführung die erste Alternative, die
  geht. Erreichbarkeit und Zugang bei Ankunft prüfen beide mit derselben
  Funktion (`PlaceIndex::route_ticks_on_arrival`, auch in `select_object`
  und bei den Binding-Quellen); ein Untertask als Alternative geht in der
  Ausführung nur, wenn sein erster Schritt geht. Bei gleichem Zeitpunkt und
  gleichem Weltzustand wählen beide dieselbe Alternative, mit diesen
  Ausnahmen, in denen nur die Schätzung strenger ist: Sie schließt ein
  `Interact` auch wegen Wecker oder Weckreiz aus und schätzt alle Schritte
  eines Untertasks. Zeitpunkt und Weltzustand können sich bis zum Schritt
  ändern: Bereiche statt fester Dauern verschieben die Ankunft, und Slots,
  Objekt-Flags oder Öffnungszeiten können inzwischen anders sein.
- Um einen Slot konkurriert ein Task nur, wenn sein erster Schritt ein
  `Interact` auf oberster Ebene ist. Das ist der Slot aus der Bewertung; die
  Ausführung sucht ihn nicht neu. Sonst bestimmt die Ausführung das erste Ziel.

**Ausführung.**

- Nach jedem Schritt:
  - Bindings setzen;
  - `compensate` registrieren;
  - Kompensationen mit `discharges` als erledigt markieren (Vergleich über
    den Wert des Bindings);
  - im selben Tick den nächsten Schritt beginnen.
- Nach dem letzten Schritt endet der Task, die Neuwahl folgt im Folgetick.
- `Wait` prüft an absoluten Minuten-Ticks (`WAIT_POLL_TICKS`). Alle Weckungen
  sind auf die Höchstdauer gedeckelt. So bleiben Lauf und Ereignissprung
  gleich.

**Abbruch.**

- Neue Gründe (nur angehängt): „Zeitlimit überschritten“ (Höchstdauer oder
  `Wait`-Zeitlimit) und „Objekt defekt geworden“ (am Prüfpunkt: Start der
  Interaktion bei Ankunft).
- Beim Abbruch
  - endet eine laufende Interaktion ohne Abschlusseffekte, die Effekte über
    die Zeit gelten anteilig (`objects::cancel_interaction`);
  - laufen alle offenen Kompensationen genau einmal in umgekehrter
    Reihenfolge, erledigte nie;
  - wird die Reservierung immer über `drop_task` frei.
- Der Task bekommt für zwei Spielstunden einen Malus von 1000 Punkten
  (`TaskPenalties`, Zustand, im Hash). Er bleibt im Protokoll sichtbar, wird
  aber nicht gewählt. Das gilt, solange der Score unter 1000 bleibt:
  Bedürfnisgewinne sind je Bedürfnis auf 100 begrenzt, der Pflicht-Term
  wächst aber mit `advertises` ohne Obergrenze. Abgelaufene Einträge fallen beim nächsten Abbruch
  desselben Agenten heraus, nie in einem eigenen System.
  *Nachtrag:* Der Malus hängt am Grund (`AbortReason::penalizes`). Keinen gibt es, wenn
  der Grund nicht beim Agenten liegt oder der Spieler abbricht, etwa bei Unterbrechung
  (0024), Ladenschluss (0025), erledigtem Ruf (0052) oder verschwundenem Gegenstand (0046).
  Die Dauer steht in `balance.ron` (0048).
- Scheitert schon der erste Schritt, bevor der Task begonnen hat, gilt das
  wie bisher als „Slot belegt“: kein Ereignis, kein Malus.
- In diesem Issue gibt es nur die Kompensation `Test`. Sie ändert die Welt
  nicht und erzeugt nur ein Ereignis. `ReturnGoods` und `CancelOrder` folgen
  mit 2.3 und 2.8.
  *Nachtrag:* `ReturnGoods` ist seit Notiz 0025 (#49) umgesetzt, mit
  Waren-Binding, Entlastung beim Bezahlen und einem Sicherheitsnetz in
  `drop_task`.
  `CancelOrder` storniert seit Notiz 0028 (#54) den eigenen Auftrag.

**Ereignisse.** Neu sind `StepStarted`, `StepFinished` und `CompensationRan`.
`TaskEvent` trägt Task-ID und Schritt, Objekt und Interaktion sind optional.
Die Ereignisse sind Debug-Daten und gehen nicht in den Hash.

## Alternativen

- **Ein-Schritt-Interaktionen getrennt von Tasks ausführen.** Verworfen: Es
  gäbe zwei Wege mit eigenen Fehlerquellen bei Reservierung, Abbruch und Hash.
- **Bindings als eigener RON-Typ statt `"$name"`.** Verworfen: Das wäre im
  Content schwerer zu lesen. Die Ladeprüfung findet Tippfehler ebenso.
- **Alle Slots eines Tasks beim Start reservieren.** Verworfen: Das
  widerspricht „höchstens eine Reservierung je Agent“ (Notiz 0009) und
  blockiert Slots für Stunden.
- **Fortsetzen nach einem Abbruch** (F26). Verworfen: Das braucht gespeicherte
  Teilzustände, die Neuwahl mit Malus ist einfacher und deterministisch.
- **Malus als Ausschluss statt als Score-Abzug.** Verworfen: Mit Abzug bleibt
  der Kandidat im `DecisionLog` sichtbar und erklärbar.
- **Kaputte Objekte jeden Tick prüfen.** Verworfen: Das kostet Weckungen. Die
  Prüfung beim Start der Interaktion reicht.

## Folgen

- Die Zustands-Hashes ändern sich, weil `CurrentTask` und `TaskPenalties`
  mehr Felder in den Hash schreiben. Das Verhalten ist gleich: Alle anderen
  Zeilen des CSV-Reports von `mini_7_tage` und die Zahl der Systemläufe sind
  identisch. Mit ausgeblendeten neuen Hash-Feldern war der Hash bitgleich
  zum Stand vor dieser Notiz.
- Die Aktionswahl schätzt zusammengesetzte Tasks bei jeder Entscheidung. Bei
  vielen Tasks in `tasks.ron` muss die Laufzeit gemessen werden (2.13).
- Die Schätzung übernimmt Wecker, Weckreiz und Feierabend nur grob. Wecker
  und Weckreiz schließen ein `Interact` nur aus, wenn die Ankunft nach der
  Weckzeit läge. Abweichungen zur echten Ankunft gibt es nur bei Bereichen
  statt fester Dauern.
- Der Report zählt einen mehrschrittigen Task als eine Zeile von Beginn bis
  Ende, mit Objekt und Ankunft des ersten `Interact`-Schritts.
- Auch Ein-Schritt-Tasks ändern sich auf Abbruchpfaden. `mini_7_tage` hat
  keine Abbrüche, deshalb bleibt dort alles gleich.
  - Der Malus hängt an der Task-ID, bei Ein-Schritt-Tasks also an der
    Interaktions-ID. Ein abgebrochenes `bed.sleep` oder eine abgebrochene
    Pflicht sperrt diese Interaktion zwei Stunden lang an allen Objekten.
    Für Pflichten kann das zu hart sein; das prüfen 2.6 und 2.13 mit echten
    Abbrüchen.
  - Ein bei Ankunft defektes Objekt meldet jetzt „Objekt defekt geworden“
    statt „Bedingung nicht erfüllt“.
- Ein Task, dessen letzter Schritt genau zur Höchstdauer endet, ist fertig
  und nicht abgebrochen. Die Höchstdauer bricht nur ab, wenn noch ein Schritt
  offen ist.
- Offene Punkte für später:
  - Interrupts durch äußere Ereignisse (F25) kommen mit den Systemen, die sie
    auslösen.
  - Kompensationen mit Wirkung auf die Welt kommen mit 2.3 und 2.8.
  - Warteschlangen kommen mit 2.2.
  *Nachtrag:* Alle drei sind gebaut (Notizen 0024, 0025 und 0028).
