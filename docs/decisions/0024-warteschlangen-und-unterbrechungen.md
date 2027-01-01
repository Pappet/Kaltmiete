# 0024 – Warteschlangen, Mehrpersonen-Interaktionen und Unterbrechungen

- **Status:** angenommen
- **Datum:** 2026-12-16
- **Phase:** 2 (M2, Aufgabe 2.2, Issue #48)
- **Ergänzt durch:** 0026 (Ruf bei Schichtbeginn, Schlange ohne Uhr an
  Betriebsorten, Ladenschluss als Unterbrechung mit Priorität 100), 0022 (Warten
  auf belegte Objekte), 0025 (Kasse, Abbruch ohne Geld), 0028 (Defekte durch
  Verschleiß, dringender Mangel), 0050, 0058, 0061 und 0066 (Spieler in der Schlange und
  an der Kasse), 0052 (Umkehr bei leerer Schlange), 0063 (Aushilfe wird zuerst gerufen),
  0094 (Vertretung)

## Kontext

Für „Einkaufen mit Kasse“ (2.3, Durchspiel Schritte 3–4) fehlen drei Dinge:

- Interaktionen mit mehreren Akteuren (Kundin und Personal an der Theke);
- geordnete Warteschlangen vor Theke oder Kasse;
- Ereignisse von außen, die laufende Arbeit nach Priorität unterbrechen
  („Kunde wartet“ unterbricht das Backen).

Das Vertragsfeld `Interruptibility` (`Never`, `Always`, `Priority(n)`) war
bisher ungenutzt. Das Issue fragt außerdem, ob Wecker und Weckreiz
(Notizen 0012, 0016) auf Unterbrechungen umgestellt werden (F25).

Randbedingungen wie in Notiz 0021:

- Determinismus: keine `HashMap`-Iteration, Zufall nur aus `AgentRng`,
  Abarbeitung nach `AgentId`, gleichzeitiges Einreihen wie Notiz 0009
  (früheste Ankunft, dann kleinste `AgentId`).
- Aller Zustand geht in den Hash. Der Lauf mit Ereignissprung muss dasselbe
  Ergebnis liefern wie der Lauf Tick für Tick.
- Die Snapshots aus `tests/tagesablauf.rs` bleiben unverändert.

## Entscheidung

**Akteur-Slot je Seite.**

- `tasks::actor_slot(def, interaction, ActorSide)` ersetzt alle Stellen, die
  den ersten Akteur nahmen.
- Die Seiten:
  - `Customer` nimmt den ersten Nicht-Staff-Slot;
  - `Staff` nimmt den Staff-Slot;
  - `Auto { is_staff }` richtet sich nach dem Personalstatus am Ort und
    nimmt ohne Staff-Slot den ersten anderen.
- Eine Schlange führt auf die Kundenseite, ein Ruf auf die Personalseite.
- Bei Ein-Akteur-Interaktionen ist das Ergebnis dasselbe wie vorher.

**Mehrpersonen-Interaktionen (Joints).**

- `objects::start_or_join` belegt den Slot des Ziels und tritt dem Joint am
  Objekt bei (`joint::Joints`, Zustand, im Hash).
- Der Joint startet erst, wenn alle Slots besetzt sind:
  - Die Dauer zieht, wer den letzten Slot füllt, einmal aus seinem
    `AgentRng`. Die Wartenden ziehen nichts.
  - Das gemeinsame Ende ist das Minimum der Klemmen aller Mitglieder (Wecker,
    Weckreiz, Feierabend).
  - Jedes Mitglied bekommt genau ein `Arrived`.
- Bis dahin steht der Wartende in der Phase `AwaitingPartners { until }`
  (Ereignis `AwaitingPartners` statt `Arrived`). Er wartet höchstens
  `partner_wait` (10 min, `balance.ron`, Abschnitt `queues`) und bricht dann
  mit „Mitakteur fehlt“ ab.
  *Nachtrag:* Der Spieler an der Kasse wartet, solange er im Dienst ist.
  Kassiert er von Hand, endet die Übergabe erst mit ihm (Notiz 0061).
- Effekte:
  - `ChangeNeed` und `ChangeNeedOverTime` wirken bei jedem Akteur.
  - Welt- und Geldeffekte (`SetFlag`, `SetCondition`, `TransferMoney`)
    wirken genau einmal beim Mitglied im Slot des ersten Akteurs. Deshalb
    steht die Kundin in `counter.handover` zuerst.
  - Ebenso gelten die Bedingung `MoneyAtLeast` und der Preis in der
    Schätzung (Geldkosten-Term) nur für dieses zahlende Mitglied
    (`objects::pays_once`, dieselbe Regel wie für die Effekte).
    Sonst könnte ein Bäcker ohne Haushaltskasse eine bezahlte Übergabe nie
    annehmen, und die zahlungsfähige Kundin ginge aus Ungeduld.
- Bricht ein Mitglied einen laufenden Joint ab, entfernt `leave_joint` zuerst
  den ganzen Eintrag. Danach bricht jedes übrige Mitglied genau einmal mit
  „Mitakteur fehlt“ ab, ohne Rekursion und nach `AgentId`.
- Beim regulären Ende entfällt der ganze Eintrag beim ersten Mitglied. Wer
  danach dieselbe Interaktion am selben Objekt beginnt, eröffnet einen neuen
  Joint.
- Mehrpersonen-Interaktionen sind keine impliziten Kandidaten der
  Aktionswahl. Bei der Auflösung über einen Tag werden sie übersprungen.
  Erreichbar sind sie nur über `Interact(id: …)` und über Rufe.
- Der Ausführungsmodus gilt je Mitglied. Der Spieler kann über denselben Weg
  beitreten. Fehlen Mitakteure, verlässt er den Joint sofort wieder: Er hat
  keinen Task und damit keine Frist. Warten mit Frist kommt mit M4.
  *Nachtrag:* Seit Notiz 0050 hat er Tasks und wartet mit derselben Frist.
  `counter.handover` ist nur für Bewohner.
- Der Weckreiz nach einer Ratenänderung (Raumklima) überspringt
  Joint-Mitglieder, damit das gemeinsame Ende hält.

**Warteschlangen.**

- Objekttyp `queue` mit sechs Slots als Warteplätzen. Bäckerei und Kiosk in
  `mini.ron` haben je eine Schlange.
- Zustand `queues::Queues` (im Hash), Reihenfolge in `members`. Die
  Warteplätze stehen nicht in `occupied_slots`.
- Schrittart `Queue(at, serves, bind)` (`tasks.ron`):
  - reiht in der Schlange der Einheit von `at` ein, deren Raum `serves`
    anbietet;
  - endet, sobald der Agent vorne steht und der Dienst bereit ist
    (`service_ready`: Kunden-Slot frei, Personal am Staff-Slot);
  - bindet dann das bediente Objekt.
- Der Baustein `shop.queue_at_counter` (Schlange, dann
  `counter.handover`) zeigt das Format.
- **Sammelstelle `settle_queues`** als letztes Glied von `SimSet::Execute`:
  - schreibt die Ankünfte eines Ticks nach `(Ankunft, AgentId)` fest
    (Ereignis `QueueJoined` mit Platz und geschätzter Wartezeit);
  - arbeitet danach die markierten Orte ab.
- Jede Änderung am bedienten Ort markiert ihn über `touch`: Belegung,
  Freigabe, Reservierung, Joint und Personal, das die Einheit betritt.
  Änderungen außerhalb des Zeitplans (Testhaken `set_object_flag`, Despawn)
  rufen `settle_queues` selbst.
- **Vordrängeln** verhindert `InteractionError::QueueAhead`. Geprüft wird in
  `prepare_start`, `target_startable` und `select_object`: Steht jemand an,
  startet nur, wer von vorne kommt. Das Durchgangsrecht ist zustandslos
  (Parameter `admitted` im selben Aufruf).
- Hat der Vorderste kein zulässiges Objekt mehr (Theke defekt, Laden zu),
  bricht er mit „Bedingung nicht erfüllt“ ab.
  *Nachtrag:* Fehlt das Geld, heißt der Grund „Geld reicht nicht“ (Notiz 0025).
- Eine volle Schlange lehnt schon bei der Abfahrt ab.
- Jedes Taskende gibt den Platz über `drop_task` frei, mit `QueueLeft`. Der
  Despawn gibt ihn ebenfalls frei, aber ohne Ereignis.

**Ungeduld (ohne Zufall).** Die Grenze steht beim Einreihen fest
(`queues::patience_ticks`). *Nachtrag:* Nur der Spieler ändert sie: Kassiert er von Hand,
warten die anderen länger (0066), er selbst wartet von Hand ohne Ungeduld (0050).
Die Formel:

```text
u        = größte Dringlichkeit unter den beworbenen Bedürfnissen
factor   = (1 + 0.3·Gewissenhaftigkeit − 0.3·Aktivität) · (1 + 0.5·u)
patience = clamp(8 min · factor, 2 min, 20 min)   (balance.ron, queues)
```

Sie ist eine Weckung. Wer sie erreicht, bricht mit „Ungeduld“ ab, und die
Kompensationen laufen.

**Geschätzte Wartezeit.**

- Länge der Schlange mal mittlere Bediendauer `(min + max) / 2` der bedienten
  Interaktion.
- Schätzung und `QueueJoined` rechnen mit derselben Funktion.
- Liegt die Schätzung über der Geduld oder ist die Schlange voll, ist der Task
  kein Kandidat.
- Ein `Interact` hinter einer Schlange prüft nur die Zulässigkeit
  (`target_admissible`), nicht den belegten Slot.

**Ereignisse und Unterbrechung.**

- Ereignisse tragen eine Priorität. Die einzige Art ist bisher „Kunde wartet“
  (80); 2.5 und 2.8 ergänzen weitere.
  *Nachtrag:* „Laden schließt“ (100) bricht direkt ab (Notiz 0026). „Dringender
  Mangel“ (85) ist angelegt, wird aber noch niemandem zugestellt (0028).
- Die `Inbox` je Agent ist die einzige Quelle der Wahrheit (Zustand, im
  Hash).
- `deliver` unterscheidet drei Fälle:
  - Untätige werden bei `now + 1` geweckt.
  - Gilt `priority > n` für die Unterbrechbarkeit `Priority(n)` der laufenden
    Phase, folgen `InterruptedBy`, dann der Abbruch „Unterbrochen“ mit
    Kompensationen und die Marke `Interrupted`.
  - Sonst bleibt das Ereignis eingereiht. Jedes Mal, wenn `settle_queues`
    den Ort des Rufs abarbeitet, wird es neu geprüft: Ist der Empfänger
    inzwischen unterbrechbar, wird er unterbrochen (`ensure_call`). Damit
    das beim Schrittwechsel geschieht, markiert der nächste Schritt desselben
    Tasks die Orte seiner Rufe (`events::step_changing`). Beispiel: Nach
    `Priority(90)` folgt `oven.bake` mit `Priority(40)`; der Bäcker wird im
    Tick unterbrochen, in dem das Backen beginnt. Dasselbe gilt, wenn der Ort
    aus anderem Grund markiert wird, etwa durch eine weitere Kundin. Der
    Entwurf sah nur die Umleitung an einen anderen Empfänger vor; ohne diese
    Prüfung backte der Bäcker weiter, und die Kundin ging aus Ungeduld.
- Unterbrechbarkeit je Phase:
  - laufende Interaktion: deren Wert;
  - Weg zu einem `Interact`-Ziel und Warten auf Mitakteure: der Wert der
    Ziel-Interaktion;
  - `GoTo`, `Queue`, `Wait` und ohne Task: `Always`.
- Wie in Notiz 0021 (F26) gelten Effekte über die Zeit anteilig,
  Abschlusseffekte nicht.
- Content: `oven.bake` hat `Priority(40)`, `counter.serve` `Priority(60)`,
  `counter.handover` `Priority(90)`.
- **Neuwahl nach der Unterbrechung:**
  - Mit der Marke sind nur der Ereignis-Kandidat und „Weitermachen“ wählbar.
    Weitermachen heißt derselbe Task mit denselben Start-Bindings, neu
    begonnen.
  - Bleibt keiner übrig, gilt die volle Liste.
  - Der Ereignis-Kandidat zielt genau auf das gerufene Objekt (Staff-Seite).
    Er bekommt `event_bonus` = 2 Punkte je Prioritätspunkt und keinen
    Abbruch-Malus.
  - Mit 160 Punkten bei Priorität 80 liegt er über jedem Pflicht-Term
    (höchstens 63 für `oven.bake`). Die Wahl hängt also nicht am Seed, bleibt
    aber im `DecisionLog` erklärbar.
  - `apply_pick` nimmt den Ruf an oder lehnt ihn ab, auch bei verlorenem
    Claim.

**Ruf an Personal im Dienst (fehlender Akteur).**

- `settle_queues` ruft für den Vordersten einer Schlange und für Joints ohne
  Personal genau einen Empfänger (`events::Calls`, Zustand, im Hash).
- Anwärter erfüllen alle diese Bedingungen:
  - haben eine Rolle;
  - sind in der Einheit anwesend;
  - sind dort Personal (`staff_access` wie `is_staff`);
  - sind im harten Arbeitsblock, und der dauert noch Weg plus Höchstdauer;
  - sind hier nicht selbst Kundschaft;
  - stehen nicht schon am Slot und sind nicht auf dem Weg dorthin;
  - haben nicht abgelehnt;
  - finden den Staff-Slot frei oder belegen ihn selbst;
  - haben einen Weg.
- Gewählt wird das kleinste `(Klasse, Weg, AgentId)`. *Nachtrag:* Der Spieler mit einer
  Stelle geht in den Klassen 0 bis 2 vor (Notiz 0063). Die Klassen:
  - Klasse 0: belegt den Slot selbst (`counter.serve`);
  - Klasse 1: untätig;
  - Klasse 2: jetzt unterbrechbar;
  - Klasse 3: beschäftigt, das Ereignis wird nur eingereiht.
- Wird ein besserer Anwärter frei, leitet `settle_queues` den Ruf um.
- Ein Ruf entsteht nur für ein zulässiges Objekt mit freiem Kunden-Slot.
- Ist niemand im Dienst, entsteht kein Ereignis. Die Kundin geht dann aus
  Ungeduld.
- Abgelehnte (`declined`) werden erst wieder gerufen, wenn sich die Quellen
  ändern (neues Mitglied, Joint).
- Endet der Task des Empfängers, zieht `release_call` den Ruf zurück, wenn er
  im Joint am gerufenen Slot steht (der Dienst war da). Sonst lehnt er ab.

**Malus-Regel (ändert F26 aus Notiz 0021).** `AbortReason::penalizes(phase)`
entscheidet, ob ein Abbruch den Malus (`TaskPenalties`, 1000 Punkte, 2 h)
bekommt:

| Grund | Malus |
| --- | --- |
| Unterbrochen | nein: Weitermachen und die Rückkehr zum Ofen müssen wählbar bleiben |
| Mitakteur fehlt, ein Partner hat den laufenden Joint abgebrochen | nein: der Grund liegt beim Partner |
| Mitakteur fehlt, eigene Wartefrist (`AwaitingPartners`) abgelaufen | ja: sonst wartet man alle 10 min erneut am selben Slot |
| Ungeduld | ja: sonst reiht man sich im Folgetick wieder ein |
| alle bisherigen Gründe | ja, unverändert |

*Nachtrag:* Später kamen Gründe dazu. Ob ein Grund Malus gibt, steht in
`AbortReason::penalizes`.

Notiz 0021 entschied F26 als „Neuwahl mit Malus“ für jeden Abbruch. Für
„Unterbrochen“ und den Abbruch durch einen Partner gilt das nicht mehr. Ohne
Malus entsteht auch keine leere `TaskPenalties`-Komponente.

**F25: Wecker und Weckreiz bleiben** (Notizen 0012, 0016).

- Sie sind datengetriebene, vorab berechnete Enden ohne Ereignis und ohne
  Abbruch: billig, deterministisch, ohne Malus und ohne Kompensationen.
- Über Unterbrechungen liefen für jeden Schlaf Kompensationen,
  `Aborted`-Ereignisse und Abbruchkennzahlen, und `mini_7_tage` würde sich
  ändern.
- Unterbrechungen gibt es nur für Ereignisse von außen: „Kunde wartet“ jetzt,
  „Laden schließt“ mit 2.5, „dringender Mangel“ mit 2.8.

**Ereignissprung.** Alle neuen Fristen sind Weckungen:

- Ungeduld;
- `partner_wait`;
- gemeinsames Ende (`interaction_wake`);
- Wecken bei Zustellung.

`next_event_tick` bleibt unverändert. Vor jedem Tick prüft ein
`debug_assert`, dass die Sammelstelle nichts offen hat. Ob Sprung und
voller Lauf gleich bleiben, prüfen zwei Tests: in `city_sim` mit gebauten
Einzelobjekten, in `city_headless` im Viertel mini mit wählbarer Schlange
und Morgendusche über zwei Tage
(`fast_path_matches_full_run_in_district_with_queues`).
`--check-determinism` vergleicht dagegen zwei Läufe mit Sprung.

**Report.** `city_headless` zählt je Tag:

- mittlere und maximale Wartezeit je Schlange (`<viertel>/<objekt>`, von
  `QueueJoined` bis `QueueLeft`);
- Abbrüche wegen Ungeduld;
- Unterbrechungen nach Priorität.

Die CSV-Zeilen `warten_mittel_min`, `warten_max_min`, `ungeduld` und
`unterbrechungen` erscheinen nur, wenn es Werte gibt.

## Alternativen

- **Ruf an alle Mitarbeitenden.** Verworfen: Wettlauf und unnötige
  Unterbrechungen. Genau ein Empfänger ist erklärbar.
- **Zufällige Ungeduld aus dem `AgentRng`.** Verworfen: Das verschiebt den
  Zufallsstrom und macht Tests unscharf.
- **Eigener Term für den Ereignissprung.** Unnötig, weil alle Fristen
  Weckungen sind.
- **Verweisfeld Schlange → Theke im Viertel-Format.** Verworfen: Der Raum
  (Einheit plus `serves`) reicht.
- **Feste Wahl des Ereignisses ohne Score.** Verworfen: Mit Bonus bleibt die
  Wahl im `DecisionLog` sichtbar und erklärbar.
- **Durchgangsrecht als Zustand** (Feld am Task oder Liste in `Queues`).
  Verworfen: Der Parameter `admitted` lebt nur im selben Aufruf und braucht
  keinen Hash.
- **Warteplätze als Belegung in `occupied_slots`.** Verworfen: doppelte
  Buchführung. Die Reihenfolge steckt ohnehin in `members`.
- **Ereignis-Kandidat mit vollem Malus.** Verworfen: Ein Bäcker mit Malus
  wäre gültiger Empfänger, käme aber nie in den Auswahlpool. `declined`
  begrenzt Wiederholungen.
- **Rufende Arbeit abbrechen, wenn sich die Schlange leert**, während das
  Personal unterwegs ist. Verworfen: Das wäre ein weiterer Abbruchpfad auf
  fremde Initiative. Das Warten am Slot begrenzt `partner_wait`.
  *Nachtrag:* neu bewertet und umgesetzt in Notiz 0052 (#99); mit zwei
  Theken kam der Fall in 28 von 36 Läufen vor.
- **Ruf bei Schichtbeginn ohne Ortswechsel.** Verschoben auf 2.5: Das braucht
  ein zeitgesteuertes Ereignis.
  *Nachtrag:* umgesetzt in Notiz 0026 (#51) als Fahrplan-Term je
  Dienstbeginn.
- **Höchstdauer des Tasks als weitere Klemme des gemeinsamen Endes.**
  Verworfen: Bei einer Interaktion mit einem Akteur bricht die Höchstdauer ab
  statt zu kürzen (Notiz 0021), ein Joint soll sich nicht anders verhalten.

## Folgen

- **Zustands-Hashes:** Sie ändern sich, weil `Joints`, `Queues`, `Calls` und
  je Agent `Inbox` und `Interrupted` in den Hash gehen und `mini.ron` zwei
  Schlangen-Objekte hat. Das Verhalten bleibt gleich:
  - Alle anderen Zeilen des CSV-Reports von `mini_7_tage` und die Zahl der
    Systemläufe sind identisch mit dem Stand vor #48.
  - Mit ausgeblendeten neuen Hash-Beiträgen und ohne die beiden
    Schlangen-Objekte ist die CSV bitgleich.
  - Die Snapshots sind unverändert.
- **Kein wählbarer Task nutzt bis 2.3 eine Schlange.** `mini_7_tage` läuft
  deshalb nie über eine Schlange, Rufe und Unterbrechungen kommen dort nicht
  vor. Die Report-Tests nutzen einen wählbaren Test-Task.
  *Nachtrag:* Gilt seit Notiz 0025 (#49) nicht mehr. Frühstück und Imbiss
  stehen an der Kasse an, in `mini` gibt es an jedem Öffnungstag Schlangen,
  Rufe und Unterbrechungen.
- **Geteilter Kunden-Slot:** Kunden-Slot der Theke und Frühstück
  (`bakery.breakfast`) teilen sich den Slot. Ein Frühstücksgast hält die
  Schlange auf; gerufen wird erst, wenn der Slot frei ist. Mit einem
  wählbaren Schlangen-Task gehen in mini deshalb auch bei anwesendem Personal
  Kundinnen aus Ungeduld. Im Report-Test (Tag 1, Seed 1) sind es seit der
  Morgendusche (#64, Notiz 0022) 7 von 11 Wartenden, vorher 2 von 6: Am
  Morgen kommen mehr Kundinnen in dasselbe Fenster. Die Zahlen sind der
  Stand beim Merge mit #83, gemessen mit einer Sonde; kein Test hält sie
  fest, der Test prüft nur Mindestwerte. Alle 7 warten hinter
  einem Frühstücksgast, der den Slot belegt oder auf dem Weg reserviert.
  Schlangen für Frühstück und Imbiss (F7) gehören zu 2.3.
  *Nachtrag:* F7 ist mit Notiz 0025 (#49) erledigt. Die Theke ist nur noch
  Kasse und Übergabe, gegessen wird am Stehtisch. Gemessen (Seed 1, 6
  Öffnungstage): 186 Kundinnen bedient, eine ging aus Ungeduld.
- **Warten auf die belegte Dusche (Notiz 0022):** Als belegt bis zu einem
  Zeitpunkt gilt nur ein Slot mit laufender Interaktion. Ein wartendes
  Joint-Mitglied belegt seinen Slot ohne `ActiveInteraction`, ein
  zugelassener Vorderster einer Schlange hält eine Reservierung. In beiden
  Fällen fällt der Kandidat wie vor #64 heraus. Körperpflege hat einen
  Akteur und keine Schlange, ein gemeinsamer Belegt-Begriff wäre ohne Nutzen.
  *Nachtrag:* Seit #190 (Notiz 0022) zählt auch die Ankunft aus einer Reservierung.
- **Lücke bei Schichtbeginn:** Personal, das schon im Laden ist, wenn seine
  Schicht beginnt, wird erst bei der nächsten Änderung am Ort gerufen (kein
  Polling). Den Ruf bei Schichtbeginn ergänzt 2.5.
  *Nachtrag:* Die Lücke ist mit Notiz 0026 (#51) geschlossen. Schlangen an
  Betriebsorten lassen seitdem ohne Uhr zu: Wer ansteht, wird nach
  Ladenschluss noch bedient, das Personal bleibt so lange.
- **Angenommener Ruf bei leerer Schlange:** Leert sich die Schlange, nachdem
  der Ruf angenommen wurde, wartet das Personal bis zu `partner_wait` am
  Staff-Slot und bricht dann mit „Mitakteur fehlt“ ab. Der Malus wirkt nicht
  auf Rufe, weil der Ereignis-Kandidat ihn nicht trägt.
  *Nachtrag:* Seit Notiz 0052 (#99) kehrt es sofort um.
- **Neue Wege, die Objekt-Flags ändern,** brauchen `touch_object`. Heute
  ändern Flags nur Abschlusseffekte (mit Freigabe und `touch`) und der
  Testhaken. Eine künftige Abnutzung, die Objekte kaputt macht, muss den Haken
  setzen, sonst merken Wartende den Defekt erst an ihrer Ungeduldsgrenze.
  *Nachtrag:* Der Verschleiß aus Notiz 0028 setzt ihn.
- **Laufzeit:**
  - Die Empfängersuche läuft über alle Agenten, aber nur je Ruf oder
    Umleitung.
  - `settle_queues` kehrt ohne Arbeit sofort zurück.
  - Mit vielen Viertel-Kopien wächst die Suche linear; dann hilft ein Index
    Einheit → Personal (2.13).
- **Offene Punkte für später:**
  - `Actor::optional` fehlt.
  - Echte Effekte von `checkout.pay`, also Ware und Geld in der Reihenfolge
    der Akteure, kommen mit 2.3.
    *Nachtrag:* umgesetzt in Notiz 0025 (#49), zahlend ist die Kundin im
    ersten Slot (`pays_once`).
  - Fortsetzen an derselben Stelle bleibt ausgeschlossen (F26).
