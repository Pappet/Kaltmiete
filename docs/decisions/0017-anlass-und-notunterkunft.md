# 0017 – Anlass in der Aktionswahl und Notunterkunft nur für Wohnungslose

- **Status:** vorgeschlagen
- **Datum:** 2026-12-15
- **Phase:** 1 (M1, Issue #46)

## Kontext

Die Snapshot-Tests aus #15 (Seed 1, zwei Tage) zeigten zwei Auffälligkeiten.
Die Kandidatentabellen im `DecisionLog` zeigen jeweils die Ursache.

1. **Notunterkunft.** Bäcker, Pendler und Rentner schliefen trotz eigener
   Wohnung in `shelter_dorm`, auch den Hauptschlaf, und nutzten `shelter_bath`.
   - Das Gemeindezentrum gilt als Laden der Ackerstraße, weil die Tafel
     Öffnungszeiten hat (Notiz 0011). So steht die ganze Einheit `community`
     samt Notunterkunft in `KnownPlaces.permanent` aller Bewohner dieser
     Straße.
   - Die vier öffentlichen Betten unterscheiden sich vom eigenen Bett nur über
     die Wegkosten, etwa 1 Punkt bei Scores um 45. Damit füllen sie die
     Auswahl der besten drei.
   - Zwei Beispiele: Der Bäcker wählt um 13:08 `shelter_dorm` mit 47,8 gegen
     das eigene Bett mit 47,2. Der Pendler wählt um 17:26 `shelter_dorm` mit
     47,0, obwohl das eigene Bett mit 48,0 vorn lag. Er gewinnt über den
     gewichteten Zufallswurf.
2. **Mehrfaches Frühstück.** Der Bäcker frühstückte bis zu viermal
   hintereinander, der Rentner sechsmal.
   - Der Planbonus ist dabei immer 0. Er gilt nur für Schlaf (Notiz 0014).
   - Hunger und Durst stehen bei 100 und bringen keinen Gewinn. Was übrig
     bleibt, ist `social` mit 8 Punkten Gewinn und einer Dringlichkeit von
     0,02–0,17. Das ergibt 0,2–2,0 Punkte.
   - Alle anderen Kandidaten liegen wegen der Wegkosten bei 0 oder darunter.
     Damit gewinnt ein knapp positiver Rest allein, denn jeder positive Score
     wird ausgeführt.
   - Dasselbe Muster gab es mit einer Vorliebe statt `social`: Ein sparsamer
     Rentner kochte am zweiten Tag zwischen 09:38 und 11:02 viermal. Bei
     Hunger 96–100 trug nur der Vorlieben-Zuschlag von +1,5 für `cook` die
     Wahl.

## Entscheidung

- **Notunterkunft nur für Wohnungslose.** `AccessRule` bekommt die Variante
  `HomelessOnly` (angehängt). Solche Orte darf nur betreten, wer keinem
  Haushalt angehört (`AccessContext::is_homeless`), oder wer dort Personal ist.
  Öffnungszeiten gelten wie bei `Public`.
  - Im Mini-Viertel sind `shelter_dorm` und `shelter_bath` jetzt
    `HomelessOnly`.
  - Die Regel greift in der Wegsuche, also für Spieler und NPCs gleich
    (Leitprinzip 2). Bewohner mit Wohnung finden dort keine Kandidaten mehr.
  - Das entspricht Randfall-Regel 3: Die Notunterkunft bietet Mittellosen
    Schlafplatz und Dusche, und ein geräumter Spieler zieht dorthin.
- **Anlass.** Die Aktionswahl bietet eine Interaktion nur an, wenn eines
  ihrer Hauptbedürfnisse spürbar ist.
  - Hauptbedürfnisse sind die bewerteten Bedürfnisse, deren beworbener Gewinn
    mindestens halb so groß ist wie der größte (`PRIMARY_NEED_SHARE` = 0,5).
  - Spürbar heißt: Dringlichkeit laut Kurve aus `needs.ron` mindestens
    `MIN_OCCASION_URGENCY` = 0,1.
  - Nebengewinne wie `social` und `thirst` beim Frühstück oder `comfort` bei
    Schlaf, Fernsehen und Dusche ordnen die Kandidaten weiter, geben aber
    keinen Anlass. Dasselbe gilt für Vorlieben.
  - Ausgenommen sind Pflichten, Interaktionen ohne bewertetes Bedürfnis wie
    Reisen, und Schlaf mit Planbonus in der Schlafenszeit (Notiz 0014).
  - Ohne Anlass wartet der Agent wie bisher 10–60 Minuten, längstens bis zum
    nächsten Blockwechsel oder Aufbruch.

Daraus ergeben sich diese Schwellen:

| Interaktion | Hauptbedürfnis | Wird angeboten bei |
| --- | --- | --- |
| Frühstück beim Bäcker, Kochen | Hunger | Hunger unter etwa 73 |
| Imbiss am Kiosk | Hunger, Durst | Hunger unter etwa 73 oder Durst bis 75 |
| Wasser trinken | Durst | Durst bis 75 |
| Toilette | Blase | Blase unter etwa 63 |
| Duschen, Hände waschen | Hygiene | Hygiene unter 60 |
| Fernsehen | Spaß | Spaß unter etwa 63 |
| Schlafen außerhalb der Schlafenszeit | Energie | Energie unter etwa 72 |

Ein zweites Frühstück direkt nach dem ersten gibt es damit nur, wenn der
Hunger danach noch unter etwa 73 liegt, also nach einem Frühstück aus großem
Hunger heraus.

## Alternativen

- **Bonus für Objekte des eigenen Haushalts:** Das Bett der Notunterkunft
  bliebe Kandidat. Um es aus der Auswahl der besten drei zu drängen, müsste
  der Bonus über 50 % des besten Scores liegen. Das wäre keine Vorliebe mehr,
  sondern ein Filter über einen Umweg. Verworfen.
- **Notunterkunft aus `street_shops` nehmen:** Nach einem Besuch des Saals käme
  sie über `recent` zurück. Außerdem bliebe sie für den Spieler mit Wohnung
  offen. Verworfen.
- **Feste Mindestpunktzahl statt Anteil:** Einsame Bewohner (`social` 0)
  bekommen für ein Frühstück allein aus `social` rund 5 Punkte. Legitime erste
  Frühstücke liegen bei 4,5–7. Eine absolute Schwelle trennt das nicht.
  Verworfen.
- **Sättigungsschwelle als Content-Feld je Interaktion** (z. B. „nur unter
  Hunger 80“): Das wirkt gezielt, muss aber für jede Interaktion gepflegt
  werden und lässt die Vorlieben-Schleifen beim Kochen und das Pendeln
  zwischen Wasserhahn und Händewaschen bestehen. Verworfen zugunsten der
  allgemeinen Regel.
- **Anteil des beworbenen Gewinns** (Σ fehlender Gewinn gegen Σ beworben,
  mindestens 1/3 bzw. 1/2): Damit wurde das Frühstück zuerst behoben. Nebengewinne
  zählen dabei aber mit. Ein einsamer Bewohner (`social` 0) mit Hunger 84 und
  Durst 73 bekam so ein zweites Frühstück direkt nach dem ersten
  (16 + 20 + 8 = 44 von 83). Über die Seeds 1–3 gab es mit 1/2 noch über 40
  solche direkten Wiederholungen von Frühstück und Imbiss. Außerdem hängt
  die Schwelle von der Größe der Werbung ab: Kleine Werbung wird schon bei fast
  gedecktem Bedürfnis angeboten. Verworfen zugunsten der Dringlichkeit, die
  je Bedürfnis in `needs.ron` festgelegt ist.

## Folgen

Mini-Viertel, Seed 1, sieben Tage (`--report csv`, Mittel bzw. Minimum über
die Tage):

| Kennzahl | vorher | nachher |
| --- | --- | --- |
| Schlafstunden je Bewohner und Tag | 15,96 | 14,79 |
| Mahlzeiten je Bewohner und Tag | 7,24 | 2,07 |
| Wegminuten je Bewohner und Tag | 49,0 | 43,3 |
| niedrigster Hunger | 9,4 | 11,5 |
| niedrigster Durst | 16,8 | 17,5 |
| niedrigste Blase | 13,5 | 10,7 |
| niedrigste Energie | 11,9 | 13,4 |
| niedrigste Hygiene | 3,4 | 0,0 |

- Alle vier Szenario-Erwartungen bleiben erfüllt.
  - Pünktlichkeit, Erschöpfung und „Pendler bleiben satt“ bleiben grün.
  - „Niemand zwei Stunden kritisch“ gilt weiter für die Seeds 1–12.
- Neue Regressionstests in `city_sim`, je Seeds 1–3 über sieben Tage:
  - `housed_residents_never_use_the_shelter`
  - `nobody_repeats_a_meal_while_fed`: Satt heißt dort Hunger und Durst ab 80.
  - Beide schlagen ohne diese Änderung fehl.
- Bewohner sind öfter untätig. Das ist gewollt: Wer nichts braucht, wartet,
  statt Reste abzuarbeiten. Im Determinismus-Lauf sinkt `schedule_runs` um
  gut ein Drittel (Tag 1: 3173 → 2059).
- **Hygiene:** Duschen ohne Anlass fallen weg, die bisher die Hygiene
  nebenbei hoch hielten. Pendler und Verkäufer, die morgens die Dusche
  auslassen, kommen nachts auf Hygiene 0. Die Morgenroutine kennt keinen
  Vorzug für die Dusche, obwohl `shower.use` den Tag `morning` trägt. Hygiene
  ist keine Szenario-Erwartung; ein Planbonus für die Morgenroutine gehört in
  ein eigenes Issue.
- **Imbiss:** `kiosk.snack` folgt noch direkt auf sich selbst, wenn danach
  der Durst noch bei 75 oder darunter liegt (Seeds 1–3: 47-mal, Durst meist
  um 70). Durst ist dort ein Hauptbedürfnis; das ist eine Wiederholung mit
  Anlass.
- **Einsame Bewohner:** Wer `social` 0 hat, holt sich Soziales nur über
  Frühstück und Imbiss. Abhilfe schaffen soziale Interaktionen (Projektplan:
  NPCs als Smart Objects).
- **Gleichstand gleicher Objekte:** N gleiche Objekte bekommen weiter N Lose
  in der Auswahl der besten drei. Das löst diese Notiz nur für die
  Notunterkunft. Zwei Kiosk-Theken können etwa den Wasserhahn im eigenen
  Zimmer übertrumpfen.
- Die Schwellen sind Startwerte. Mit dem Balancing-Profil gehören sie nach
  `balance.ron`.
