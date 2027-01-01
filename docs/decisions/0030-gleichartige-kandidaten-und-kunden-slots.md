# 0030 – Gleichartige Kandidaten und Kunden-Slots für Personal

- **Status:** angenommen
- **Datum:** 2026-12-17
- **Phase:** 1 (M1, Issue #65, Folge von #46)
- **Ergänzt durch:** 0032 (Hungerfalle, #105), 0022 (belegte Objekte, kritischer Durst),
  0046 (Getränke), 0063 (Kunden-Slots im Vertrag, Spieler als Personal)

## Kontext

Notiz 0017 nennt unter „Folgen“ drei offene Punkte. Issue #65 sammelt sie:

1. **Gleichstand gleicher Objekte.** N gleiche Objekte bekommen N Lose in
   der Auswahl der besten drei (Notiz 0007).
   - Beispiel Rentner: zwei Kiosk-Theken gegen den Wasserhahn. Das ist seit
     #49 erledigt, weil `kiosk.snack` ein zusammengesetzter Task ist und
     genau einen Kandidaten liefert.
   - Beispiel Bäcker: Toilette und Wasser im Pausenraum gegen die eigene
     Wohnung. Das war auf der Basis noch da.
     - Die Scores unterscheiden sich nur um die Wegkosten.
     - Beide Instanzen stehen in der Auswahl.
     - Der Wurf trifft oft die entferntere.
2. **Personal an Kunden-Slots außerhalb der Kundenzeit.** Das beobachtete
   Frühstück in der geschlossenen eigenen Bäckerei ist seit #49 erledigt:
   Einkäufe laufen über die Kasse mit Kundensicht, Personal isst
   `staff.meal`. Eine allgemeine Regel fehlte aber.
   - Die Raumprüfung rechnet mit Personalrechten.
   - Der Vertrag sperrt nur Staff-Slots für Nicht-Personal.
   - `food.eat_out` am Stehtisch (Kunden-Slot) stand Personal mit eigener
     Ware deshalb auch vor der Öffnung offen.
3. **`kiosk.snack` folgt auf sich selbst.** In 0017 waren es 47 direkte
   Wiederholungen (Seeds 1–3), gemessen vor #49, #51 und #52.

Implizite Ein-Schritt-Tasks entstehen je Objekt und Interaktion, und
`selection_pool` fasste nichts zusammen. Die Duplikate verteilten nicht nur
Lose, sie verdrängten auch den zweiten und dritten Kandidaten aus der
Auswahl:

- Schlaf mit 2–4 Betten;
- `counter.serve` und `oven.bake` mit je zwei Theken und Öfen;
- `work.commuter_shift` mit 12 gleichen Plätzen;
- Wasser, Toilette und Sofa zu Hause und im Pausenraum.

Die Sonde `probe_selection_65` (`crates/city_headless/src/tests.rs`,
`#[ignore]`) hat das vor der Änderung gezählt. Grundlage ist `mini_7_tage`
mit den Seeds 1–36 und 173 000 Entscheidungen.

- In 26 929 Entscheidungen stand eine Task-ID doppelt in der Auswahl.
- In 11 808 Fällen wurde eine schlechtere Instanz gewählt. Am häufigsten
  betroffen sind `bed.sleep` (3752), `work.commuter_shift` (3582) und
  `counter.serve` (2032).

Peter hat den Entwurf entschieden (E1 bis E4, 2026-12-17). Es gelten
dieselben Randbedingungen wie in den Notizen 0021 bis 0027:

- keine `HashMap`-Iteration;
- Zufall nur aus `AgentRng`;
- aller Zustand im Hash;
- der Ereignissprung liefert dasselbe wie der volle Lauf;
- Enum-Varianten nur angehängt.

## Entscheidung

**E1 B: Je Task zählt nur die beste Instanz.**

- `ai::distinct_candidates` behält je Schlüssel (Task-ID, Ruf) den ersten
  Kandidaten der sortierten Liste, also die beste Instanz.
  - Bei gleichem Score gilt die Reihenfolge aus `sort_candidates`: die
    kleinste `ObjectId`, dann die Interaktions-ID.
  - Ereignis-Kandidaten (Ruf) derselben Task-ID bleiben getrennt.
  - Umsetzung: geliehene Schlüssel in einem `BTreeSet`, dann `retain`.
- Eingehängt ist die Funktion in `pick_one`, unmittelbar vor
  `selection_pool`.
  - Die Einschränkung nach einer Unterbrechung (`evaluate`) läuft vorher.
    Die Wiederaufnahme-Instanz fällt also nicht weg.
  - `candidates_for_test` sieht weiter alle Instanzen.
  - Protokoll, `selection_shares` und `chore_claim` arbeiten auf der
    zusammengefassten Liste. Dadurch bleibt der gewählte Kandidat immer in
    den protokollierten besten fünf.
- `Decision::considered` bleibt die Rohzahl vor dem Zusammenfassen (neues
  Feld `Pick::considered`). Der Monitor zeigt weiter „N bewertet“.
- Es bleibt bei genau einem Wurf, und nur bei nicht leerer Auswahl. Der
  beste Kandidat bleibt immer erhalten. Der Verbrauch an Zufallszahlen
  ändert sich also nicht, nur die Wahl selbst.
  *Nachtrag:* Löscht ein Kandidat kritischen Durst, scheiden die anderen danach aus
  (Nachtrag zu #203 in Notiz 0022).
- Damit behandelt die Aktionswahl implizite Tasks wie zusammengesetzte: je
  Task ein Kandidat mit dem besten Objekt (vgl. `select_object`, Notiz 0021).
- **Rückfallebene B′** (Pflichten nicht zusammenfassen) war nur für den Fall
  vorgesehen, dass ein vorher grüner Seed rot wird. Das ist nicht
  eingetreten (siehe Folgen). B′ ist nicht umgesetzt.

**E2 a: Kunden-Slots sind in der Kandidaten- und Zielwahl gesperrt.**

- `ai::customer_admits(places, access, place, at, inside)` ist die
  Kundensicht für eine neue Aktivität ohne Personalrechte, mit Ausgangsort.
  Die Funktion ist aus `admission_open` herausgelöst, das sie jetzt zweimal
  aufruft. Das Herauslösen war ein reines Refactoring, alle Ausgaben blieben
  byte-gleich.
- **Regel:** Ein Slot mit `SlotBinding::Customer` ist für einen Agenten,
  der an diesem Ort Personal ist, nur Kandidat, wenn bei Ankunft
  `customer_admits` gilt. Personal wird an Kunden-Slots also wie Kundschaft
  behandelt. Für Nicht-Personal ändert sich nichts.
- Die Regel greift an zwei Stellen:
  - in `score_agent` für implizite Kandidaten, mit `view.access.inside`;
  - in `select_object` für `Interact`-Schritte, mit `depart + route_ticks`
    und `inside = Some(from)` wie in `ticks_on_arrival`. Schätzung und
    Ausführung wählen damit dasselbe Ziel.
  *Nachtrag:* Seit Notiz 0063 steht die Regel im Vertrag (`check_contract`). Beide
  Stellen und die Wahl des Spielers berechnen dafür die Kundenzeit.
- **Vorabbruch:** Ist Personal im eigenen Betrieb auf Kundenbesuch, bricht
  es nach Ladenschluss wie Kundschaft mit `ShopClosing` ohne Malus ab
  (`business::staff_visit_closed`).
  - Kundenbesuch heißt: ein Rahmen des laufenden Tasks trägt
    `AdmissionOpenOnArrival($x)`, und `$x` liegt in derselben
    Betriebseinheit.
  - Ohne diese Regel endete der Fall mit `ContractFailed` und Malus.
  - Pflichten, `staff.meal` und andere Tasks ohne diese Bedingung brechen
    nach Ladenschluss weiter nicht ab.
- Der Spieler ist nicht betroffen. Sein Pfad setzt `is_staff: false`;
  Personalrechte hat er heute nie.
  *Nachtrag:* Seit Notiz 0063 kann er sie haben. Die Regel gilt auch für ihn.

**E3 A: Die Imbiss-Wiederholung bleibt.** Sie ist nachgemessen (siehe
Folgen) und liegt unter der Schwelle aus dem Entwurf: höchstens eine
direkte Wiederholung bei Durst über 70 je Bewohner und Woche, Seeds 1–3.
Eine Wiederholung aus Durst am Kiosk ist plausibel, solange der Kiosk
nichts anderes gegen Durst verkauft. Das fehlende Getränk bringt 2.15
(Pfand).
*Nachtrag:* Getränke gibt es seit Notiz 0046. Sie werben vor allem mit Spaß; gegen Durst
bleiben Wasserhahn und Imbiss.

**E4 (Personalräume nur um die Schicht) ist nicht Teil von #65.** Die
Sonde liefert nur Zahlen dazu (siehe Folgen).

Keine neuen Enum-Varianten, keine RON-Änderung, kein neuer Zustand, keine
neue Abhängigkeit.

## Alternativen

- **E1 A, Issue-Wortlaut** (Task-ID, Ruf und bitgleicher Score):
  - Das behebt das Bäcker-Beispiel nicht, weil sich die Scores um die
    Wegkosten unterscheiden.
  - Die Regel ist zerbrechlich: Eine Wegminute entscheidet, ob ein Objekt
    mitlost.
  - Verworfen.
- **E1 C, je Task und Ort:** Toilette zu Hause und im Pausenraum blieben
  zwei Kandidaten. Verworfen.
- **E1 B′, Pflichten ausgenommen:** Die Schichtdisziplin hinge weiter an der
  Zahl der Theken und Öfen. Nur als Rückfall gedacht, nicht nötig.
- **Zusammenfassen in `selection_pool` oder in `evaluate`:**
  - In `selection_pool` läge der gewählte Index hinter den protokollierten
    fünf Einträgen. Damit brächen `chosen_candidate`, der Monitor und
    `selection_shares`.
  - In `evaluate` fiele die Wiederaufnahme-Instanz nach einer
    Unterbrechung weg, und `candidates_for_test` sähe nur noch eine
    Instanz.
  - Beides verworfen.
- **E2 b, Sperre im Vertrag** (`InteractionContext.customer_admitted`, neuer
  `InteractionError`):
  - Das gälte gleich für Spieler und NPC (Leitprinzip 2).
  - Es kostet aber rund 20 Stellen, die einen `InteractionContext`
    erzeugen, und der Start müsste Kundenfenster lesen.
  - Zurückgestellt, bis der Spieler eine Personalrolle bekommen kann (siehe
    Folgen, Merkposten).
- **E3 B, C und D:**
  - B: Malus für die Wiederholung (neuer Zustand im Hash).
  - C: strengerer Anlass, der Notiz 0017 global ändert.
  - D: Getränk jetzt im Kiosk, was 2.15 vorwegnimmt.
  - Die gemessene Häufigkeit rechtfertigt keine der drei.

## Folgen

**Messung** (Release, `mini_7_tage`, Seeds 1–36):

- Basis b331f0a ist der Stand von PR #103.
- c3 ist d7aad8b (Kunden-Slots).
- c4 ist 4b9bb60 (E1 B).

| Größe | Basis | c3 | c4 |
| --- | --- | --- | --- |
| Seeds mit allen 7 Erwartungen | 36/36 | 36/36 | 36/36 |
| Schlafstunden je Bewohner und Tag | 14,786 | 14,786 | 14,757 |
| Mahlzeiten je Bewohner und Tag | 1,994 | 1,993 | 1,998 |
| Hunger-Minimum (kleinstes / Mittel über Seeds) | 7,3 / 16,3 | 7,3 / 16,3 | 7,3 / 18,1 |
| Hygiene-Minimum (kleinstes / Mittel) | 7,5 / 10,8 | 7,5 / 10,7 | 7,9 / 11,4 |
| Abbrüche „Mitakteur fehlt“ | 57 | 57 | 50 |
| Abbrüche insgesamt | 7838 | 7834 | 7906 |
| Arbeitszeit Bäcker (h, Mittel) | 7,50 | 7,50 | 7,64 |
| Arbeitszeit Pendler / Verkäufer (h) | 6,41 / 8,22 | 6,41 / 8,21 | 6,41 / 8,22 |
| Kleinster Schichtanteil Bäcker / Verkäufer / Pendler | 91 / 92 / 94 % | 91 / 92 / 94 % | 93 / 92 / 94 % |
| Schichten unter 95 % Bäcker / Verkäufer / Pendler | 40 / 69 / 3 | 41 / 72 / 3 | 1 / 77 / 2 |
| `SlotTaken` (Sonde f) | 104 | 104 | 125 |

**Hunger-Minimum je Rolle** (Review-Sonde, alle 5 Minuten; „Basis“ ist
der Endstand mit abgeschalteten Änderungen, Hash Seed 1 Tag 7 gleich dem
der Basis, nicht das Basis-Binary):

| Rolle | Minimum Basis | Minimum c4 | Seeds mit Minimum unter 20, Basis → c4 |
| --- | --- | --- | --- |
| Bäcker | 12,5 (Seed 3) | 10,6 (Seed 21) | 15 → 6 |
| Pendler | 7,3 | 7,3 | 17 → 18 |
| Verkäufer | 15,9 | 15,7 | 17 → 16 |

- Bei den Bäckern sinkt das kleinste Minimum etwas, die Zahl der Seeds mit
  knappem Hunger (unter 20, Schwelle aus O3) fällt aber deutlich. Dazu
  `staff.meal` (Sonde e) 1147 → 982.
- Kein vorher grüner Seed wird rot. Damit bleibt es bei B.
- Befürchtet war, dass die Bäcker ohne die Mehrfach-Plätze ihrer Pflichten
  die Schicht verlassen (Entwurf, Risiko 1). Das Gegenteil tritt ein:
  - Toilette und Wasser liegen jetzt im Pausenraum mit 1 min Weg statt
    8–9 min nach Hause.
  - Der kleinste Schichtanteil der Bäcker steigt von 91 % (agent#3070908836,
    Seeds 1, 12 und 30) auf 93 % (Seed 13). Schichten unter 95 % gibt es
    bei den Bäckern nur noch eine statt 40.
- Bei den Verkäufern gibt es mehr Schichten unter 95 %, das Minimum bleibt.
  Die Ursache ist nicht untersucht.
- `SlotTaken` steigt vor allem bei `work.commuter_shift` (9 → 29) und
  `counter.serve` (2 → 8). Alle, die im selben Tick denselben Task wollen,
  wählen jetzt dieselbe Instanz mit der kleinsten `ObjectId` (Entwurf,
  Risiko 7). Das ist ein Folgepunkt für #88. Für `last_300` gibt es keinen
  Wert, die Sonde läuft nur auf `mini`.

**„Ohne Geld, 14 Tage“** (Seeds 1–3, alle grün; c3 ist byte-gleich zur
Basis):

| Seed | Hunger-Minimum Basis / c4 | Hygiene-Minimum Basis / c4 | Mitakteur fehlt Basis / c4 |
| --- | --- | --- | --- |
| 1 | 13,7 / 15,1 | 11,5 / 9,4 | 2 / 4 |
| 2 | 13,1 / 13,1 | 4,4 / 12,0 | 1 / 2 |
| 3 | 10,3 / 15,8 | 11,2 / 11,4 | 3 / 1 |

**`last_300`** (Seed 1; c3 ist byte-gleich zur Basis): Beide Erwartungen
bleiben erfüllt.

| Größe | Basis | c4 |
| --- | --- | --- |
| Schlafstunden je Bewohner und Tag | 14,785 | 14,763 |
| Hunger-Minimum | 7,2 | **0,0** (Tag 11–14) |
| Hygiene-Minimum | 0,0 | 0,0 |
| Abbrüche „Mitakteur fehlt“ / insgesamt | 39 / 4308 | 32 / 4477 |

**Hungerfalle in `last_300`** (damals offen):

*Nachtrag:* Erledigt mit #105 (Notiz 0032). #65 wurde mit B abgeschlossen
(PR #104), die Falle kam als Folge-Issue #105, das #101 umfasst. Die
Zahlen hier bleiben, wie sie sind. Zwei Punkte
ergänzt die Sonde aus #105 (45 Läufe auf dem Verhalten von 7bdc389):

- „In c3 füllte er sich an den Tagen 6 und 13 wieder auf“ gilt für c3. Auf
  dem Stand c4 (7bdc389) wurde der Vorrat in `mini_5/b_flat_6` an keinem
  Samstag aufgefüllt; beide Samstagsaufgaben verfielen. Der letzte Kauf war
  am Montag, Tag 1.
- Die Kette verläuft anders als hier vermutet:
  - Der Samstag fiel am Engpass der Kiosk-Auslagen und am Ausschluss nach
    der Frist aus, nicht an der Falle.
  - Schlaf über den letzten Einlass mit Hunger-Weckreiz danach kam nicht
    vor.
  - Abhilfe in #105: Samstagsfix (E10, E11), Kiosk-Ziel 160 und Einkauf
    nur an Fenstertagen (1A). Danach trat die Falle in keinem Messlauf
    mehr auf.
  - `last_300` prüft seitdem Hunger unter 5 über 240 min und Energie unter
    10 über 120 min (E6).

- Betroffen ist immer derselbe Pendler, agent#3333436386 in `mini_5/b_flat_6`
  (Verkäuferin und Pendler). Das ist der Haushaltstyp aus #101 (Notiz 0027,
  „Verfallene Aufgaben in Pendler-Haushalten“).
- Er hat an den Tagen 11–14 Hunger 0 und an Tag 13 Energie 0.
- So entsteht die Kette:
  - Der Vorrat ist ab Tag 10 leer. In c3 füllte er sich an den Tagen 6
    und 13 wieder auf.
  - Die Einkaufsaufgabe verfällt mehrmals mit `NoOneAvailable`.
    `household.groceries` liegt beim Pendler um 16:3x mit Anteil 0,26 in
    der Auswahl, verliert aber den Wurf.
  - Abends sind die Läden zu. Zu Hause gibt es ohne Vorrat keinen
    Essens-Kandidaten.
  - `bed.sleep` wird bei Hunger unter 15 wegen `wake_below` nicht
    angeboten, obwohl das Bett frei ist. Das ist im Content belegt, im Code
    nicht weiter verfolgt.
- In dieser Kette (`last_300`, Seed 1) kommt kein Pflicht-Kandidat vor.
  B′ hilft hier also nicht. Für den Fall in `mini` über 14 Tage (unten)
  ist die Kette nicht geprüft.
- **Gegenbelege:**
  - `last_300` mit den Seeds 2–6, Hunger-Minimum c3 → c4: 6,2 → 14,8,
    10,3 → 13,0, 8,6 → 7,0, 5,3 → 12,6, 7,1 → 7,1. Alle grün, Energie
    über 18.
  - In `mini` steigt das mittlere Hunger-Minimum von 16,3 auf 18,1.
- **Aber:** Haushaltstage mit leerem Vorrat am Tagesende nehmen zu.

  | Lauf | c3 | c4 |
  | --- | --- | --- |
  | `mini` 7 Tage, 36 Seeds | 6 | 9 |
  | `last_300` Seed 1 | 3 | 7 |
  | `last_300` Seeds 2–6 | 10 | 22 |

  Haushaltsaufgaben in `mini` (36 Seeds): verfallen 159 → 103, erledigt
  817 → 823.
- **Verbrauch aus dem Vorrat** (`consumed_by_source`, Summe der Berichte):
  Mit B wird mehr zu Hause gekocht und weniger im Pausenraum gegessen.

  | Lauf | gekocht c3 → c4 | gekauft c3 → c4 |
  | --- | --- | --- |
  | `mini` 7 Tage, 36 Seeds | 7016 → 7144 | 6904 → 6978 |
  | `last_300` Seed 1 | 3892 → 3989 | 3788 → 3919 |
  | `last_300` Seeds 2–6 | 19 524 → 19 920 | 19 131 → 19 414 |

  `staff.meal` (Sonde e, `mini` 36 Seeds, c3 → c4): 1149 → 982. Das ist eine
  Messung, keine geprüfte Ursache. Mehr Kochen zu Hause leert den Vorrat
  schneller; ob das die Falle auslöst, ist nicht nachgewiesen. Die Kette
  selbst (Einkauf verfällt, Läden zu, `wake_below`) liegt außerhalb von
  #65, B kann sie aber häufiger machen.
- **`mini` über 14 Tage** (nur Hinweis, kein Gate; die Messbasis von #65
  sind 7 Tage): Basis 5 Seeds rot (6, 14, 15, 23, 27), c3 dieselben 5,
  c4 7 Seeds rot (5, 7, 12, 19, 22, 30, 31). Basis und c3 sind über 14
  Tage für 32 Seeds byte-gleich; nur 16, 26, 28 und 31 weichen ab, alle
  grün. Die Mengen sind disjunkt: Jeder rote c4-Seed war auf der Basis
  und in c3 grün.
  - Hygiene unter 10 an Tag 9–10 wie in #87: in c3 6 Fälle in 5 Seeds,
    alle bei Pendlern (Seed 6 mit zwei); in c4 6 Fälle in 6 Seeds
    (5 Pendler, 1 Verkäuferin).
  - Dazu in c4 Seed 7 Hunger und Energie unter 10. Betroffen ist ein
    Pendler (agent#3020307399, Tag 8–9).
    - Der Vorrat von `b_flat_6` steht dort an den Tagen 6–10 auf 0.
    - Dass der Pendler zu `b_flat_6` gehört, ist aus dem Vorratsverlauf
      geschlossen, nicht aus dem Protokoll.
  - Mittleres Hunger-Minimum: 13,6 → 15,7.
  - Haushaltstage mit leerem Vorrat: 16 → 18, davon `b_flat_6` 5 → 7.
- Die Optionen:
  - (a) #65 mit B abschließen und ein Folge-Issue anlegen. Dessen Inhalt:
    die Falle aus `wake_below` und leerem Vorrat sowie der Einkauf für
    Haushalte, in denen alle arbeiten. Das ergänzt #101.
  - (b) Erst die Falle beheben, dann mergen.
  - (c) Weiter messen.
- Hier ist nichts umgeschaltet.

**Laufzeit** (`last_300`, Release, voller Lauf, drei Läufe im Wechsel). Jede
Reihe hat ihre eigene Basis, weil die Basis zwischen den Reihen streut:

| Reihe | Basis | Stand |
| --- | --- | --- |
| Refactoring (349198a) | 19,10 / 19,37 / 20,26 s | 19,72 / 20,94 / 19,83 s |
| c3 | 19,39 / 20,23 / 19,83 s | 20,54 / 18,19 / 19,34 s |
| c4 | 21,30 / 20,12 / 23,38 s | 20,88 / 20,00 / 21,71 s |

Der Unterschied liegt im Rauschen. Das Zusammenfassen kostet ein
`BTreeSet` über einige Dutzend Kandidaten.

**Hashes** (Release, Seed 1):

- `mini_7_tage` Tag 1–7:
  - vorher (Basis, gleich c3) `83b64610f7f11f15` / `693c609b62d0673b` /
    `8ee19d913ebfa762` / `04e066905bea66ce` / `2c942a5b1f85ec9b` /
    `e83c9b0050d84920` / `ee4f83ea15b6f1b4`;
  - jetzt `8711b89878fb8ccb` / `543acb3ce6557de6` / `d912daf267b902b4` /
    `2ec46b43418e2abd` / `9ff80a395b4f0f70` / `af75849d28339b9a` /
    `2ce1b062f8d0879f`.
- `last_300` Tag 13/14: vorher `de4f4110dba711c9` / `67c974ba72c87283`,
  jetzt `6ebe9080cbeb973e` / `9f18ac5ba921112e`.
- **Kunden-Slots (c3) allein** ändern `mini_7_tage` nur in den Seeds 16,
  26, 28 und 31.
  - Erster abweichender Tag: 5, 6, 5 und 2.
  - Genau dort lag `food.eat_out` für eine Verkäuferin bzw. einen Verkäufer
    gegen 07:15, vor der Öffnung, in der Auswahl. Die Sonde zählt das als
    (d): 4 Entscheidungen, 4 Starts.
  - Die übrigen 32 Seeds, „Ohne Geld“ und `last_300` sind byte-gleich, die
    Snapshots unverändert.
  - Das Kriterium aus dem Entwurf gilt: Hashes bleiben nur gleich, wenn ein
    solcher Kandidat nie in der Auswahl lag.
  - Der Vorabbruch für Personal hat in keinem Lauf gegriffen; „Laden
    schließt“ kommt weder in c3 noch in c4 in einer Abbruchtabelle vor
    (`mini_7_tage` 36 Seeds und `last_300`).

**Snapshots** (`tagesablaeufe_drei_bewohner`, nur in 4b9bb60 geändert). Je
Bewohner ist die erste Abweichung mit der Kandidatentabelle aus der Sonde
belegt:

- **Bäcker, Tag 1 04:38:**
  - Vorher standen beide Toiletten in der Auswahl: Pausenraum 6,01 (Anteil
    0,59) und zu Hause 4,09 (0,41, 9 min Weg). Der Wurf 0,698 traf die
    Toilette zu Hause.
  - Jetzt steht nur der Pausenraum in der Auswahl.
  - Danach trinkt er und geht zur Toilette im Pausenraum statt zu Hause.
  - Tag 2 03:42 ist eine **mittelbare** Folge, keine direkte Wirkung von
    B (Berichtigung, Review). Die Zustände unterscheiden sich schon um
    03:40 (Wurf 0,440 vorher, 0,336 jetzt).
    - Vorher, 03:43: Wurf 0,541; `shower.use` 20,87, `staff.meal` 12,74
      zweimal (je 0,27), `food.cook` 12,50 verdrängt. Mit B ergäben sich
      dort 0,45 / 0,28 (`staff.meal`) / 0,27 (`food.cook`), der Wurf
      träfe weiter `staff.meal`.
    - Jetzt, 03:42: Wurf 0,654; `shower.use` 21,05, `food.cook` 15,50
      (0,30), `staff.meal` 14,61 (0,29). Der Wurf trifft `food.cook`.
- **Pendler, Tag 2 06:42/06:46:** `food.cook` ist jetzt Kandidat und wird
  um 06:46 gewählt. Vorher war er um 06:46 untätig.
  - Seine eigenen Werte sind in beiden Läufen gleich (`toilet.use` 15,54).
  - Vorher waren es 13 bewertete Kandidaten: die Toilette und 12
    Pendler-Plätze. `food.cook` war nicht dabei. Um 06:27 und 06:29 war es
    in beiden Läufen Kandidat.
  - Der Unterschied liegt also bei Herd, Kühlschrank oder Vorrat seiner
    Wohnung `b_flat_1` (drei Mitglieder, `HouseholdOnly`). Der Vorrat steht
    am Ende von Tag 1 in beiden Läufen bei 17 und am Ende von Tag 2 bei 16
    bzw. 14, war also vermutlich nicht leer. Ob Herd oder Kühlschrank
    belegt oder reserviert war, ist nicht geprüft.
  - Danach bleibt er die Schicht über am selben Platz. Vorher wechselte
    der Wurf um 09:59 zwischen zwei gleichen Plätzen.
- **Rentner, Tag 1 13:50:**
  - Vorher gaben zwei Betten dem Schlaf 0,66 der Auswahl (je 0,33,
    Wasserhahn 0,35). Jetzt hat das Bett 0,49 und der Wasserhahn 0,51.
  - Derselbe Wurf 0,419 trifft den Wasserhahn statt des Bettes. Danach ist
    der Ablauf verschoben.
  - Die Imbiss-Folge 10:34/13:57 am Tag 2 (Entwurf 3.1) kommt im neuen
    Ablauf nicht mehr vor. Das ist eine Folge der Verschiebung, keine
    Regel.

**Berichtigung zu 4b9bb60.** Die Commit-Nachricht sagt zum Bäcker an
Tag 2 „kocht zu Hause statt staff.meal (der zweite Personaltisch gibt kein
zweites Los mehr)“. Das ist so nicht belegt; die Entscheidung ist eine
mittelbare Folge (siehe oben, Tag 2 03:42). Sie nennt den Pendler-Fall
„mittelbar über die Mitbewohner“. Das ist plausibel, aber nur so weit
belegt, wie oben steht. Auch dass der Gang des Bäckers um 22:05 an Tag 2
zum Hahn im Pausenraum entfällt, ist eine mittelbare Folge.

- Der Entwurf (1.5) erwartete hier eine direkte Wirkung von B.
- Auf der Basis war der Hahn zu Hause um 22:05 aber gar kein Kandidat,
  vermutlich weil er belegt war. B hätte diese Entscheidung nicht
  geändert.

**Sonde** (`mini_7_tage`, Seeds 1–36):

| Zählung | Basis | c3 | c4 |
| --- | --- | --- | --- |
| (a) Auswahl mit doppelter Task-ID | 26 929 | 26 901 | 0 |
| (b) schlechtere Instanz gewählt | 11 808 | 11 804 | 0 |
| (d) Personal an Kunden-Slot vor Kundenzeit, in der Auswahl / gestartet | 4 / 4 | 0 / 0 | 0 / 0 |
| (e) Pausenraum `faucet.drink` im Block ± 60 min / außerhalb | 472 / 240 | 473 / 241 | 516 / 37 |
| (e) Pausenraum `toilet.use` | 399 / 125 | 400 / 128 | 433 / 13 |
| (e) `staff.meal` | 862 / 285 | 862 / 287 | 760 / 222 |
| (e) `oven.bake` | 2622 / 0 | 2616 / 0 | 2804 / 0 |
| (f) `SlotTaken` | 104 | 104 | 125 |

Zur Sonde:

- (d) zählt Entscheidungen. Die Sonde führt 8 Einträge, weil beide
  Stehtische je Entscheidung erscheinen.
- Die Kundensicht ist genähert, weil der Ausgangsort im Protokoll fehlt:
  Bei Weg 0 gilt „drin“, sonst „von außen“.
- Für E4 heißt das: B nimmt Wasser und Toilette außerhalb der Schicht im
  Pausenraum fast ganz weg. `staff.meal` außerhalb bleibt (222).

**Imbiss (E3):** Gezählt ist eine direkte Folge, wenn der zuletzt beendete
Task derselbe ist. Abbrüche dazwischen unterbrechen die Folge nicht.

| `kiosk.snack` | Starts | Folgen | je Bewohner und Woche | davon Durst > 70 | je Bewohner und Woche |
| --- | --- | --- | --- | --- | --- |
| Seeds 1–3, Basis | 390 | 59 | 0,66 | 39 | 0,43 |
| Seeds 1–3, c4 | 400 | 64 | 0,71 | 47 | 0,52 |
| Seeds 1–36, Basis | 4620 | 699 | 0,65 | 540 | 0,50 |
| Seeds 1–36, c3 | 4616 | 697 | 0,65 | 539 | 0,50 |
| Seeds 1–36, c4 | 4692 | 658 | 0,61 | 507 | 0,47 |

- Bei der Wahl liegen im Mittel Hunger 83,5 und Durst 72. Der Abstand
  beträgt im Mittel 162–167 min, in den Stichproben meist 2–3 Stunden.
  - Im Mittel sind das Folgen aus Durst nach einigen Stunden, keine
    unmittelbaren Wiederholungen.
  - Unter den Stichproben von c4 ist aber eine mit Abstand 0 min (Hunger
    100, Durst 67,3). Die Verteilung der Abstände ist nicht gezählt.
- `bakery.breakfast` hat keine Folge.
- Die 47 aus Notiz 0017 sind nicht vergleichbar, weil damals noch ohne
  Kasse, Preis, Bestand und Vorrat gemessen wurde.

**Tests:**

- E1:
  - `ai::tests::distinct_candidates_keeps_best_instance_per_task`;
  - Abnahme `ai::tests::duplicate_objects_do_not_raise_the_odds`: 1–3
    gleiche Wasserhähne und ein Fernseher; gleicher Anteil, gleiche Wahl,
    `considered` wächst;
  - Szenario `population::tests::selection_offers_each_task_once`.
- E2:
  - Abnahme `ai::tests::staff_takes_no_customer_slot_outside_customer_hours`;
  - `tasks::tests::select_object_skips_customer_slot_for_staff_outside_customer_hours`;
  - `business::closing_tests::staff_customer_visit_after_close_aborts_without_malus`;
  - `business::closing_tests::staff_customer_slot_uses_customer_view_at_arrival_from_origin`
    (Review): Kundensicht bei Ankunft und vom Ausgangsort aus, in
    `score_agent` und `select_object`;
  - `tasks::tests::staff_admission_uses_customer_view_without_customer_slot`
    (Review): `AdmissionOpenOnArrival` für Personal aus Kundensicht, ohne
    Kunden-Slot;
  - Wächter `population::tests::staff_uses_no_customer_slot_outside_customer_hours`
    (Seeds 4, 7, 13; bis 2e2b362 die Seeds 1, 16, 26, 28, 31).
- **Rot-Proben auf dem Endstand** (Schalter je Regel, ganze Suite von
  `city_sim`):

  | ausgeschaltet | rot |
  | --- | --- |
  | Zusammenfassen in `pick_one` | Abnahme E1, Szenario, Snapshot |
  | Sperre in `score_agent` | Abnahme E2, Kundensicht-Test, Wächter (Seeds 4, 7, 13 einzeln), `nobody_stays_critical_for_two_hours` |
  | Sperre in `select_object` | `select_object`-Test, Kundensicht-Test, `staff_buyer_sees_opening_hours…` |
  | Vorabbruch | Vorabbruch-Test (je Teilfall einzeln) |
  | `score_agent` mit jetzt statt Ankunft | Kundensicht-Test |
  | `score_agent` bzw. `select_object` mit `inside` None | Kundensicht-Test |
  | `select_object` mit Abfahrt statt Ankunft | Kundensicht-Test |
  | `admission_open` mit Personalrechten | Öffnungs-Test ohne Kunden-Slot, `nobody_stays_critical_for_two_hours` |

  Die Zeilen zum Zusammenfassen und zu den Teilfällen des Vorabbruchs
  stammen aus der Review-Probe auf 5592cf3 (gleicher Produktionscode), die
  übrigen aus der Probe auf 2e2b362. Der reine Einheitstest
  `distinct_candidates_keeps_best_instance_per_task` prüft die Funktion
  selbst und blieb ohne das Zusammenfassen grün; rot wird er mit falschem
  Schlüssel oder falscher Reihenfolge.
- **Berichtigung zu d7aad8b und 5592cf3:** „Alle vier Tests zu E2 sind
  ohne die Änderung rot“ galt nur auf d7aad8b. Ab 4b9bb60 trafen die
  Seeds 16, 26, 28 und 31 den Fall nicht mehr, und der Wächter blieb ohne
  Sperre grün (Review). Seit 2e2b362 läuft er auf den Seeds 4, 7 und 13.
  Die Seeds hängen am Ablauf; nach Änderungen an der Aktionswahl ist die
  Rot-Probe zu wiederholen.
- Angepasst sind zwei Tests:
  - `duty_wins_during_hard_work_block` prüft die Planstrafe um 07:30 statt
    05:20.
  - `staff_buyer_sees_opening_hours_and_does_not_count_as_staff` erwartet
    `test.buy_at_shop` für den Bäcker um 06:00 und sonntags nicht mehr.

**Offene Punkte:**

- **Hungerfalle** (siehe oben): Entscheidung bei Peter. Dazu gehört die
  Frage, ob die roten Seeds in `mini` über 14 Tage als „vorher grüner Seed
  wird rot“ zählen. Das Abbruchkriterium war auf 7 Tage festgelegt; dort
  stehen alle 36 Seeds auf grün.
  Peter hat entschieden, dass sie nicht zählen (PR #104).
  *Erledigt* mit #105 (Notiz 0032). In `mini` über 14 Tage sind danach nur
  noch Hygiene-Seeds rot (#87).
- **Merkposten E2 b:** Sobald der Spieler eine Rolle mit Personalrechten
  bekommen kann, zieht die Kunden-Slot-Regel in den Vertrag
  (`check_contract`). Dann fällt auch das fest gesetzte
  `room_accessible: true` des Spieler-Pfads (Leitprinzip 2).
  *Erledigt* mit #168 (Notiz 0063).
- **Lücke der Sperre:** Schritte mit `Binding::Object` (`target_at_object`)
  und die Plätze der Schlange laufen nicht über `select_object`. Für sie
  gilt die Sperre nur, wenn der Task `AdmissionOpenOnArrival` trägt. Im
  Content betrifft das heute keinen Task.
- **Zweite Lücke, Einheit mit zwei Verkaufsräumen** (Review): Kauft
  Personal im eigenen Betrieb ein und fällt der Ladenschluss zwischen
  Aufbruch und Ankunft in einem zweiten Verkaufsraum derselben Einheit,
  findet `select_object` kein Ziel mehr (Kundensicht bei Ankunft), und
  der Task bricht mit `ContractFailed` und Malus ab. Der Vorabbruch prüft
  nur den Ort `here` zum Zeitpunkt jetzt. Kundschaft bricht in derselben
  Lage mit `ShopClosing` ohne Malus ab. Im Content nicht erreichbar: Jede
  Betriebseinheit in `mini` hat genau einen öffentlichen Verkaufsraum,
  jeder Schritt eines Kundenbesuchs hat also den Weg 0. Relevant erst mit
  Einheiten aus mehreren Verkaufsräumen; dann wertet `run_steps` einen
  fehlgeschlagenen Schritt von Personal auf Kundenbesuch in derselben
  Einheit als `ShopClosing`.
- **Wächter ohne Fall:** Mit aktiver Regel prüft
  `staff_uses_no_customer_slot_outside_customer_hours` in seinen Seeds
  keinen einzigen Fall. Sein Wert liegt in der Rot-Probe; die Seeds sind
  bei Änderungen an der Aktionswahl neu zu wählen.
  *Nachtrag:* Den Schutz trägt seit #133
  `staff_with_own_goods_gets_no_customer_slot_in_closed_shop`.
- **`SlotTaken`** steigt (104 → 125); ein Folgepunkt für #88.
- **E4:** `staff.meal` außerhalb der Schicht (222 in 36 Seeds) bleibt.
  Darüber entscheidet ein eigenes Issue.
- **Notiz 0025, O23** (Imbiss mindestens zweimal je Bewohner und Tag) ist
  eine andere Kennzahl und hier nicht nachgemessen.
