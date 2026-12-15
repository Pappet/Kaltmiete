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
- **Anlass.** Die Aktionswahl bietet eine Interaktion nur an, wenn mindestens
  die Hälfte ihres beworbenen Bedürfnisgewinns tatsächlich fehlt
  (`MIN_USABLE_GAIN_SHARE` = 0,5). Gezählt wird Σ Δ_b gegen Σ beworben, nur
  über die bewerteten Bedürfnisse.
  - Ausgenommen sind Pflichten, Interaktionen ohne bewertetes Bedürfnis wie
    Reisen, und Schlaf mit Planbonus in der Schlafenszeit (Notiz 0014).
  - Ohne Anlass wartet der Agent wie bisher 10–60 Minuten bzw. bis zum
    nächsten Blockwechsel oder Aufbruch.
  - Vorlieben und Nebengewinne wie `social` beim Frühstück ordnen nur noch
    Kandidaten, die einen Anlass haben. Allein reichen sie nicht mehr, eine
    Interaktion zu wählen.

Beispiele für die Schwelle bei vollen Nebenbedürfnissen:

| Interaktion | Wird angeboten, wenn |
| --- | --- |
| Frühstück beim Bäcker | Gewinn aus Hunger und Durst zusammen mindestens 33,5 (`social` bringt 8) |
| Kochen | Hunger unter 67,5 |
| Wasser trinken | Durst unter 72,5 |
| Toilette | Blase unter 60 |
| Schlafen außerhalb der Schlafenszeit | Energie unter etwa 52 (Komfort voll) |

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
- **Anteil 1/3 statt 1/2:** Das behebt die beobachteten Fälle ebenfalls.
  Bei Hunger 90 und Durst 90 erlaubt es aber noch ein zweites Frühstück direkt
  nach dem ersten (28 von 83). Mit 1/2 ist das ausgeschlossen, solange Hunger
  und Durst über 85 liegen. Verworfen.

## Folgen

Mini-Viertel, Seed 1, sieben Tage (`--report csv`, Mittel über die Tage):

| Kennzahl | vorher | nachher |
| --- | --- | --- |
| Schlafstunden je Bewohner und Tag | 15,96 | 12,42 |
| Mahlzeiten je Bewohner und Tag | 7,24 | 2,90 |
| Wegminuten je Bewohner und Tag | 49,0 | 52,0 |
| niedrigster Durst | 16,8 | 6,7 |
| niedrigste Hygiene | 3,4 | 9,9 |

- Alle vier Szenario-Erwartungen bleiben erfüllt. Pünktlichkeit, Erschöpfung,
  „Pendler bleiben satt“ und „niemand zwei Stunden kritisch“ bleiben grün.
- Weniger Schlaf: Nickerchen bei fast voller Energie fallen weg. Das trifft
  vor allem Rentner und Arbeitslose (offener Punkt aus Notiz 0014).
- Neue Regressionstests in `city_sim`, je Seeds 1–3 über sieben Tage:
  `housed_residents_never_use_the_shelter` und
  `nobody_repeats_a_meal_while_fed`. Satt heißt dort: Hunger und Durst ab 85.
- Bewohner sind öfter untätig. Das ist gewollt: Wer nichts braucht, wartet,
  statt Reste abzuarbeiten.
- Kleine Interaktionen wie `faucet.wash_hands` (+15 Hygiene) können noch
  zwei- bis dreimal hintereinander laufen, solange jede genug Gewinn bringt.
  Das ist keine Schleife ohne Anlass mehr, wirkt aber kleinteilig.
- Einsame Rentner (`social` 0) holen sich ihr Soziales über Frühstück und
  Imbiss und gehen dafür auch zum Kiosk, wenn sie nur Durst haben. Abhilfe
  schaffen soziale Interaktionen (Projektplan: NPCs als Smart Objects).
- Wohnungslose Agenten (Last-Agenten in `city_headless` ohne Wohnung) dürfen
  weiter in die Notunterkunft.
- Der Anteil ist ein Startwert. Mit dem Balancing-Profil gehört er nach
  `balance.ron`.
