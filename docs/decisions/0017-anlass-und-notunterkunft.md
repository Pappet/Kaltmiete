# 0017 – Anlass in der Aktionswahl und Notunterkunft nur für Wohnungslose

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 1 (M1, Issue #46)
- **Ergänzt durch:** 0022 (Anlass auch durch den Morgenbonus), 0027
  (`HomelessOrLacking`), 0030 (gleiche Objekte), 0048 (Werte in `balance.ron`), 0067
  (Untätige verbringen ihre Freizeit, Waschraum), 0070 (Spieler ohne Wohnung)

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
    mindestens halb so groß ist wie der größte (`primary_need_share` = 0,5).
  - Spürbar heißt: Dringlichkeit laut Kurve aus `needs.ron` mindestens
    `min_occasion_urgency` = 0,1. Beide Werte stehen seit Notiz 0048 in
    `balance.ron`, Abschnitt `decision`.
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
| Ausruhen auf dem Sofa | Komfort, Spaß | Spaß unter etwa 63 (Komfort unter etwa 67) |
| Schlafen außerhalb der Schlafenszeit | Energie | Energie unter etwa 72 |

Ein zweites Frühstück direkt nach dem ersten gibt es damit nur, wenn der
Hunger danach noch unter etwa 73 liegt, also nach einem Frühstück aus großem
Hunger heraus.

- **Sofa.** `sofa.relax` warb bisher mit Komfort 25 und Spaß 10. Damit war
  Komfort das einzige Hauptbedürfnis. Komfort baut in M1 nicht ab und startet
  bei 70 (Dringlichkeit 0,09). Mit der Anlass-Regel allein hatte das Sofa
  nie einen Anlass und startete in sieben Tagen kein einziges Mal
  (Seeds 1–3; ohne Anlass-Regel 129/120/119).
  - Die Werbung folgt jetzt der Wirkung: 20 Komfort je Stunde über höchstens
    45 Minuten ergeben 15. Mit `{ "comfort": 15, "fun": 10 }` ist Spaß ein
    Hauptbedürfnis und gibt den Anlass.
  - Eine flachere Kurve oder niedrigere Schwelle für Komfort hilft nicht
    dauerhaft: Ohne Abbau erreicht Komfort nach drei Tagen 100 (Seed 1), dann
    wäre das Sofa wieder tot.
  - Ein Abbau für Komfort gehört zum Raumklima (`needs.ron`). Er würde auch
    Bett, Dusche und Fernsehen anders bewerten.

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
| Schlafstunden je Bewohner und Tag | 15,96 | 14,76 |
| Mahlzeiten je Bewohner und Tag | 7,24 | 2,06 |
| Wegminuten je Bewohner und Tag | 49,0 | 44,3 |
| niedrigster Hunger | 9,4 | 11,5 |
| niedrigster Durst | 16,8 | 13,9 |
| niedrigste Blase | 13,5 | 10,9 |
| niedrigste Energie | 11,9 | 11,3 |
| niedrigste Hygiene | 3,4 | 0,0 |

- Alle vier Szenario-Erwartungen bleiben erfüllt.
  - Pünktlichkeit, Erschöpfung und „Pendler bleiben satt“ bleiben grün.
  - „Niemand zwei Stunden kritisch“ gilt weiter für die Seeds 1–12.
- Neue Regressionstests in `city_sim`, je Seeds 1–3 über sieben Tage:
  - `housed_residents_never_use_the_shelter`
  - `nobody_repeats_a_meal_while_fed`: Satt heißt dort Hunger und Durst ab 80.
  - Beide schlagen ohne diese Änderung fehl.
  - `every_placed_npc_interaction_starts_within_a_week`: Jede NPC-Interaktion
    eines platzierten Objekts startet mindestens einmal. Er meldete das tote
    Sofa. Ausgenommen ist `tram.board`; Reisen bewertet M1 nicht, die Tram
    startet auch vorher nie.
- Bewohner sind öfter untätig. Das ist gewollt: Wer nichts braucht, wartet,
  statt Reste abzuarbeiten. Im Determinismus-Lauf sinkt `schedule_runs` um
  gut ein Drittel (Tag 1: 3173 → 2091).
- **Hygiene:** Duschen ohne Anlass fallen weg, die bisher die Hygiene
  nebenbei hoch hielten. Pendler und Verkäufer, die morgens die Dusche
  auslassen, kommen nachts auf Hygiene 0.
  - Seeds 1–12, sieben Tage, Abtastung alle 10 Minuten: Je Seed fallen 2–6
    Bewohner unter Hygiene 1, einzelne bis zu 990 Minuten lang. Vorher waren
    es 0–3 Bewohner mit höchstens 740 Minuten.
  - `shower.use` startet in Seed 1 nur noch 282-mal statt 532-mal.
  - Die Morgenroutine kennt keinen Vorzug für die Dusche, obwohl `shower.use`
    den Tag `morning` trägt. Hygiene ist keine Szenario-Erwartung; ein
    Planbonus für die Morgenroutine gehört in ein eigenes Issue.
- **Sofa:** `sofa.relax` startet in sieben Tagen 94/107/99-mal (Seeds 1–3,
  vorher 129/120/119). Davon folgen 34/32/31 direkt auf ein Ausruhen, wenn der
  Spaß danach noch unter etwa 63 liegt. In Seed 1 liegt Komfort ab Tag 3 bei
  allen Bewohnern bei 100; der Anlass kommt dann nur noch vom Spaß.
- **Imbiss:** `kiosk.snack` folgt noch direkt auf sich selbst, wenn danach
  der Durst noch bei 75 oder darunter liegt (Seeds 1–3: 16 + 18 + 13 = 47-mal,
  Durst meist um 70). Durst ist dort ein Hauptbedürfnis; das ist eine Wiederholung mit
  Anlass.
  *Nachtrag:* Nachgemessen in Notiz 0030 (#65), mit Kasse, Preis, Bestand und
  Vorrat. Seeds 1–3: 64 direkte Folgen, davon 47 bei Durst über 70, also
  0,52 je Bewohner und Woche. Der Abstand beträgt im Mittel knapp drei
  Stunden. Die Wiederholung bleibt (E3 A); das Getränk kommt mit 2.15.
- **Einsame Bewohner:** Wer `social` 0 hat, holt sich Soziales nur über
  Frühstück und Imbiss. Abhilfe schaffen soziale Interaktionen (Projektplan:
  NPCs als Smart Objects).
- **Gleichstand gleicher Objekte:** N gleiche Objekte bekommen weiter N Lose
  in der Auswahl der besten drei. Das löst diese Notiz nur für die
  Notunterkunft. Zwei Kiosk-Theken können etwa den Wasserhahn im eigenen
  Zimmer übertrumpfen.
  *Nachtrag:* Gelöst durch Notiz 0030 (#65). Je Task zählt nur die beste
  Instanz. Personal sieht Kunden-Slots nur zur Kundenzeit.
- Die Schwellen sind Startwerte. Mit dem Balancing-Profil gehören sie nach
  `balance.ron`.
- *Nachtrag:* Erweitert durch Notiz 0027 (#52). Die Notunterkunft steht
  auch Bewohnern mit kaputter Wohnung offen. Die angehängte Regel
  `AccessRule::HomelessOrLacking { stay, pass }` erlaubt den Aufenthalt bei
  einem Mangel aus `stay` und den Durchgang auch bei einem aus `pass`.
  Betten zählen je Mitglied. `shelter_dorm` und `shelter_bath` in
  `mini.ron` nutzen seitdem diese Regel; `HomelessOnly` bleibt bestehen.
