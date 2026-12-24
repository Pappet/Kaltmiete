# 0022 – Körperpflege am Morgen

- **Status:** vorgeschlagen
- **Datum:** 2026-12-15, nach dem Merge von main (Task-Schicht, Raumklima,
  Konten) neu gemessen am 2026-12-16
- **Phase:** 1 (M1, Issue #64, Folge von #46)
- **Ergänzt durch:** 0053 (Vorrang und Wiedervorlage vor der Schicht), Nachtrag
  zu #190 (Warten auf jedes belegte Objekt)

## Kontext

Seit der Anlass-Regel (Notiz 0017) wird nur noch geduscht, wenn die Hygiene
bei 60 oder darunter liegt. Seitdem fallen Beschäftigte nachts auf Hygiene 0.

Gemessen über die Seeds 1–12, je sieben Tage, alle 5 Minuten, auf main
(0e7a544, mit Task-Schicht, Raumklima und Konten): 154 Strähnen länger als
zwei Stunden unter Hygiene 10, je Seed 2–8 Bewohner, die längste 545 Minuten.
Vor diesen Änderungen (Stand e39eef9) waren es mit derselben Messung 155
Strähnen bei 2–7 Bewohnern je Seed; von den zwölf Seeds weicht nur Seed 2 ab
(21 Strähnen bei 7 Bewohnern gegen 20 bei 8). Die Kandidatentabellen im
`DecisionLog` zeigen drei Ursachen; die Aufteilung unten ist auf dem Stand
e39eef9 ausgezählt.

1. **Eine Dusche reicht nicht über den Tag (111 von 155).**
   - Der Bewohner duscht am Morgen, meist aus Hygiene 0 heraus. `shower.use`
     bringt +75, also steht er danach bei 70–89.
   - Ein Tag kostet 72 Punkte Abbau (3 je Stunde) und 5 je Toilettengang.
     Nach etwa 20 Stunden, gegen 02:00–04:00, liegt er unter 10.
   - Eine zweite Dusche am Abend gewinnt nicht:
     - Im Arbeitsblock gilt die harte Planstrafe.
     - Im Freizeitblock nach der Arbeit trägt `hygiene` keinen erlaubten Tag
       (Planstrafe 5). Die Dusche liegt dort unter der Hälfte des Schlafs
       (Beispiel Verkäufer, Seed 1, 18:31: `bed.sleep` 42,2, `shower.use` 19,7)
       und fällt aus der Auswahl.
     - Nach dem langen Schlaf ab 17:00–18:30 wacht er im Schlafblock auf.
       Dort gilt wieder die harte Planstrafe.
2. **Am ersten Morgen gibt es keinen Anlass (15).** Hygiene startet bei 80 und
   liegt beim Aufwachen noch um 60. Die Dusche wird nicht angeboten, und in
   der Nacht zum zweiten Tag fällt die Hygiene unter 10.
3. **Dusche zur falschen Zeit oder belegt (29).**
   - Wer abends oder nachts duscht, liegt am Morgen über 60. Er duscht dann erst
     wieder, wenn der Anlass in einen passenden Block fällt.
   - Ist die Dusche der Wohnung morgens belegt, wäscht er dreimal die Hände
     (+15 je Mal) bis über 60. Danach wartet er ohne Anlass 10–60 Minuten,
     meist bis zum Aufbruch. Beispiel Seed 12, Pendler, Tag 2: 06:21 belegt,
     06:33 noch belegt, Leerlauf bis 07:22.

Die Morgenroutine kannte bisher keinen Vorzug für die Dusche, obwohl
`shower.use` den Tag `morning` trägt.

## Entscheidung

- **Duschen macht ganz sauber.** `shower.use` setzt die Hygiene um 100 statt
  um 75 hinauf und wirbt mit 100.
  - Eine Dusche am Morgen trägt dann über 24 Stunden: Am nächsten Morgen
    liegt die Hygiene bei etwa 13–25.
- **Planbonus der Morgenroutine.** In der Morgenroutine bekommt jede
  Interaktion mit dem Tag `morning` (`MORNING_TAG`) den Bonus
  `PLAN_BONUS_MORNING` = 20, wie Schlaf in der Schlafenszeit (Notiz 0014).
  - Er steht als `plan_bonus` im Entscheidungsprotokoll und gibt einen Anlass
    (Notiz 0017).
  - Die Morgenroutine beginnt bei Beschäftigten mit dem Wecker (Notiz 0015).
- **Nur einmal je Morgen.** Der Bonus gilt nur, solange ein Hauptbedürfnis
  noch mindestens `MORNING_MIN_GAIN_SHARE` = 15 % seines beworbenen Gewinns
  aufnehmen kann. Für die Dusche heißt das Hygiene bis 85.
  - Nach der Dusche (100) bleibt die Hygiene im Rest der Morgenroutine über 85,
    auch mit Toilettengang.
  - Wer am Vorabend geduscht hat, liegt am Morgen meist unter 85 und duscht
    wieder. Im knappsten gemessenen Fall liegen Nacht- und Morgendusche 230
    Minuten auseinander; die Morgendusche beginnt dann knapp unter 85.
  - Ohne Anlass und ohne Bonus gibt es keine Dusche. Das schließt Wiederholungen
    wie beim Frühstück in #46 aus.
- **Auf die belegte Dusche warten.** Ist eine Interaktion mit Morgenbonus
  belegt, merkt sich die Bewertung, wann der andere Agent fertig ist. Bleibt der
  Agent untätig, wacht er spätestens dann auf statt nach 10–60 Minuten.
  - Das gilt nur für diesen Fall. Alle anderen Leerlaufzeiten bleiben
    unverändert. (Überholt, siehe Nachtrag zu #190.)
  - Die Weckzeit ist das Ende der laufenden Interaktion, also vorab bekannt
    und deterministisch. Das passt zu #61, Frage 25: Wecker und Weckreiz
    bleiben vorab berechnet.
- **Szenario-Erwartung.** `mini_7_tage.ron` prüft Hygiene jetzt mit unter
  `CriticalNeeds`: nicht länger als 120 Minuten unter 10. main ohne diese
  Notiz verletzt die Erwartung (Seed 1: 8 Verstöße, der erste am Tag 2 bei
  einem Pendler).
- **Task-Schicht (Notiz 0021).** Kandidaten sind Tasks. Der Morgenbonus
  sitzt in `score_task` und gilt damit für Ein-Schritt-Tasks wie vorher
  (Tags und Werbung der Interaktion) und für zusammengesetzte Tasks mit dem
  Tag `morning` in `allowed_in` (Werbung des Tasks), wie der Schlafbonus.
  - (Überholt, siehe Nachtrag zu #190.) Gewartet wird nur auf
    Ein-Schritt-Tasks (`score_agent`, belegter Slot mit `SlotOccupied`). Einen
    zusammengesetzten Task mit belegtem Ziel schätzt `estimate_step` nicht; er
    fällt wie bisher heraus. Gründe: Nur der erste `Interact`-Schritt auf
    oberster Ebene konkurriert in der Aktionswahl um einen Slot, ein belegtes
    späteres Ziel kann bei der geschätzten Ankunft längst frei sein, und
    Warten innerhalb eines Tasks ist Sache von `Queue` (2.2, #48).
  - In `tasks.ron` gibt es noch keinen zusammengesetzten Task, den Bewohner
    selbst wählen. Das Verhalten hängt an dieser Entscheidung deshalb noch
    nicht.
  - Der Morgenbonus ist kein neuer Teilscore, sondern `plan_bonus`. Die
    Kandidatentabelle im Monitor zeigt ihn in der bestehenden Spalte.

Festlegungen aus #61, Abschnitt 3, die hier gelten:

- **Frage 23:** Die neuen Konstanten (`PLAN_BONUS_MORNING`,
  `MORNING_MIN_GAIN_SHARE`) und der Abbau aus `needs.ron` gehören mit dem
  Balancing-Profil nach `balance.ron`. Die Datei gibt es seit Notiz 0019 mit
  den Abschnitten `money` und `climate`. Die Konstanten der Aktionswahl, auch
  `PLAN_BONUS_BEDTIME`, stehen weiter in `ai.rs`. Diese Notiz legt keinen
  Abschnitt für die Aktionswahl an.
- **Frage 25:** Wie oben: Wecker und Weckreiz bleiben vorab berechnet.

## Alternativen

Gemessen über die Seeds 1–12, je sieben Tage. Strähnen meint Strähnen länger
als zwei Stunden unter Hygiene 10.

| Variante | Strähnen | Duschen in Seed 1 | Abstand zweier Duschen |
| --- | --- | --- | --- |
| vorher (main 0e7a544) | 154 | 282 | – |
| nur Dusche auf 100 | 43 | 273 | – |
| nur Morgenbonus | 6 | 333 | – |
| Morgenbonus und Warten, Dusche +75 | 0 | 337 | ab 8 Minuten |
| Dusche auf 100 und Morgenbonus | 3 | 314 | – |
| **Entscheidung (alle drei Teile)** | **0** | **315** | **ab 230 Minuten** |

Die erste und die letzte Zeile sind nach dem Merge von main neu gemessen
(vorher auf e39eef9: 155 Strähnen, 282 Duschen); die Bedingungen der letzten
Zeile prüft der Test `everyone_showers_daily_but_not_twice_in_a_row`. Die
mittleren Zeilen sind einmalige Messungen während der Entwicklung auf dem
Stand e39eef9: Der jeweils nicht genannte Teil war dafür vorübergehend
abgeschaltet. Ein Skript oder eine Testvariante dafür gibt es im Repository
nicht. Die übrigen Varianten (steilere Kurve, weniger Abbau, Hygiene im
Freizeitblock, Weckreiz, kürzerer Leerlauf) sind aus den Kandidatentabellen
abgeschätzt, nicht gemessen.

- **Nur Planbonus, Dusche bei +75:** Die Lücke schließt sich nur über eine
  zweite Dusche direkt nach der ersten. Wer aus 0 duscht, steht danach bei 75
  und bekommt den Bonus erneut. In jedem Seed duscht jemand zweimal im Abstand
  von 8–11 Minuten, also dieselbe Wiederholung wie beim Frühstück in #46.
  Mit einer höheren Schwelle für den Bonus bliebe der Fehlbetrag (+75 gegen
  77–87 Verlust am Tag). Verworfen.
- **Nur Dusche auf 100:** Bleiben 43 Strähnen: der erste Morgen ohne Anlass
  und alle, die abends duschen und morgens deshalb nicht. Allein zu wenig.
- **Hygiene-Kurve in `needs.ron` steiler:** Damit die Dusche abends gegen den
  Schlaf in die Auswahl kommt, bräuchte Hygiene 30 eine Dringlichkeit um 0,6
  statt 0,4, also ähnlich wie Hunger 30. Dann wäre die Abenddusche ein
  Zufallswurf unter den besten drei. Der lange Schlaf nach der Arbeit und die
  Planstrafen der Blöcke blieben. Verworfen.
- **Abbau senken oder Toilette ohne Hygieneverlust:** Wirkt auf alle Bewohner
  und Räume. Mit +75 reicht erst ein Abbau von etwa 2 je Stunde. Verworfen
  zugunsten der Dusche selbst.
- **`hygiene` im Freizeitblock nach der Arbeit erlauben:** Nimmt nur die
  Planstrafe 5. Die Dusche bleibt unter der Hälfte des Schlafs. Wirkungslos.
- **Weckreiz für Hygiene im Schlaf (`wake_below`):** Der Schläfer wacht nach
  Mitternacht im Schlafblock auf. Dort ist die Dusche nicht erlaubt, und
  Schlaf wird unter der Weckschwelle nicht angeboten. Er läge bis zum Morgen
  wach. Verworfen.
- **Kurze Leerlaufzeit in der Morgenroutine:** Würde alle Untätigen am Morgen
  öfter wecken, nicht nur die, die auf das Bad warten. Das gezielte Warten
  auf das Ende der belegten Dusche ist kleiner. Verworfen.

## Folgen

- Seeds 1–12, je sieben Tage, gemessen nach dem Merge von main: keine
  Strähne länger als zwei Stunden unter Hygiene 10 (main: 154). Die längste
  Zeit unter 10 sind 35 Minuten, die niedrigste Hygiene liegt bei 8,4.
- Szenario „Mini-Viertel, 7 Tage“ mit Hygiene erfüllt für die Seeds 1–12,
  nach dem Merge mit allen fünf Erwartungen (auch `MoneyConservation`) neu
  geprüft.
- Begonnene Duschen je Seed in sieben Tagen: 277–288 → 310–324. Zwei
  Duschen eines Bewohners liegen mindestens 230 Minuten auseinander.
- Seed 1, Mittel über die Tage bzw. Minimum (Bericht `--report csv` des
  Szenarios; „vorher“ ist main 0e7a544, die Werte gleichen denen auf e39eef9):

  | Kennzahl | vorher | nachher |
  | --- | --- | --- |
  | Schlafstunden je Bewohner und Tag | 14,76 | 14,76 |
  | Mahlzeiten je Bewohner und Tag | 2,06 | 2,03 |
  | Wegminuten je Bewohner und Tag | 44,3 | 44,4 |
  | Arbeitsstunden Bäcker / Pendler / Verkäufer | 7,69 / 6,41 / 8,33 | 7,74 / 6,40 / 8,40 |
  | niedrigste Hygiene | 0,0 | 11,7 |
  | niedrigster Hunger | 11,5 | 9,8 |
  | niedrigster Durst | 13,9 | 12,3 |
  | niedrigste Blase | 10,9 | 14,0 |
  | niedrigste Energie | 11,3 | 15,7 |

  Der Hunger fällt kurz unter 10, aber nicht länger als zwei Stunden. Die
  Szenario-Erwartung bleibt grün.
- Neue Tests:
  - `everyone_showers_daily_but_not_twice_in_a_row` (Seeds 1–12, parallel):
    Hygiene nie länger als zwei Stunden unter 10, zwei Duschen eines
    Bewohners mindestens zwei Stunden auseinander und jeder Bewohner
    mindestens sechsmal unter der Dusche (gemessen: mindestens siebenmal).
    Gezählt wird die Ankunft an der Dusche, nicht der Aufbruch dorthin.
    - Ohne diese Notiz fällt der Test an Hygiene.
    - Mit Dusche +75 fällt er an Duschen im Abstand von 9–43 Minuten.
  - `morning_routine_showers_once_without_occasion`: Bonus bei Hygiene 75,
    keine Dusche bei 95 oder außerhalb der Morgenroutine.
  - `occupied_morning_shower_is_awaited`: Der Agent wacht auf, sobald die
    belegte Dusche frei ist, und duscht.
- Die Tests aus #46 bleiben grün, ebenso Pünktlichkeit, Erschöpfung und
  „Pendler bleiben satt“.
- **Frühstück fällt öfter aus.** Die Dusche mit Morgenbonus (Score gut 20)
  liegt am Anfang der Morgenroutine vor einer Mahlzeit, für die wenig Hunger
  besteht. Öfter als vorher wird die Mahlzeit dann bis zum Aufbruch
  nicht mehr gewählt, obwohl sie unter den Kandidaten steht. Warum sie danach
  nicht mehr gewinnt, ist nicht einzeln nachverfolgt.
  - Gemessen über die Seeds 1–12, je sieben Tage, Entscheidungsprotokoll alle
    5 Minuten gelesen: 972 Arbeitstage mit Entscheidungen in der
    Morgenroutine. Ohne Mahlzeit dort (`stove.cook`, `bakery.breakfast`,
    `kiosk.snack`) bleiben vorher (main 0e7a544) 242 (24,9 %), nachher 289
    (29,7 %). In 10 Seeds sind es mehr, in einem gleich viele, in einem
    weniger. Auf dem Stand e39eef9 waren es vorher 245 (25,2 %); der
    Unterschied liegt allein in Seed 2. Die Nachher-Werte sind vor und nach
    dem Merge gleich.
  - Der Zuwachs liegt fast ganz bei Tagen, an denen eine Mahlzeit unter den
    fünf protokollierten besten Kandidaten stand und nicht gewählt wurde: 99
    → 142. Tage ganz ohne angebotene Mahlzeit: 143 → 147.
  - Gewählt in der Morgenroutine: `stove.cook` 1144 → 1056, `shower.use`
    1766 → 2506.
  - Die Hunger-Erwartung von `mini_7_tage.ron` bleibt in allen zwölf Seeds
    grün; gegessen wird dann später am Tag, beim Bäcker im Beispiel unten
    erst nach der Schicht.
  - **Offener Punkt:** Notiz 0015 sieht die Morgenstunde für Bad und
    Frühstück vor. Ob der Morgenbonus nur gelten soll, solange danach noch
    eine Mahlzeit vor den Aufbruch passt, entscheidet eine Folgearbeit.
- **Snapshots:** Die Tagesabläufe auf main sind dieselben wie auf e39eef9;
  nach dem Merge gleichen die Snapshots denen vor dem Merge. Der Unterschied
  zu main kommt also allein aus dieser Notiz. Bäcker, Pendler und Rentner
  duschen jetzt früh in der Morgenroutine und an jedem Morgen vor der
  Mahlzeit, wenn es eine gibt. Davor liegt höchstens ein Glas Wasser (Rentner
  Tag 1, Pendler Tag 2) oder der Toilettengang (Rentner Tag 2).
  - Keine Abenddusche fällt weg, zwei verschieben sich: Bäcker Tag 1 von 21:13
    auf 20:18, Rentner Tag 1 von 22:27 auf 22:01. Der Rentner duscht am Tag 2
    morgens um 07:51 statt um 11:03 und abends zusätzlich um 22:30.
  - Der Bäcker frühstückt am Tag 2 nicht mehr vor der Schicht. Das ist ein
    Tag ohne angebotene Mahlzeit, nicht die Verdrängung oben. Am Tag 1 duscht
    er morgens zuerst; daraus folgt ein anderer Nachmittag: Er wacht
    um 18:49 statt 20:56 auf und kocht (`stove.cook`) statt beim Bäcker zu
    frühstücken. Um 03:40 am Tag 2 liegt sein Hunger deshalb bei 76,8 statt
    69,3, die Dringlichkeit unter dem Anlass (Notiz 0017). Das Frühstück wird
    nicht angeboten; er duscht, trinkt und geht auf die Toilette. Ab etwa
    04:15 gäbe es einen Anlass, doch er ist von 03:59 bis 04:33 untätig, und
    um 04:33 passt das Frühstück (8 Minuten Weg) nicht mehr vor den Aufbruch
    um 04:40. Er isst erst um 15:51.
  - Der Pendler geht am Tag 2 morgens nicht mehr auf die Toilette. Nach der
    Dusche steht sie nicht mehr unter seinen Kandidaten. Um 14:24 gewinnt sie
    in der Schicht den Zufallswurf gegen die Pendelschicht (Notiz 0016 erlaubt
    das), mit 22 Minuten Weg nach Hause. Die Arbeitsstunden der Pendler bleiben
    im Mittel bei 6,4.
  - Die übrigen Verschiebungen folgen aus der geänderten Reihenfolge am
    Morgen und dem damit geänderten Zufallsstrom.
- Wohnungen mit mehreren Beschäftigten teilen sich morgens das Bad. Wer
  wartet, wacht zum Ende der fremden Dusche auf. Läuft das in den Aufbruch,
  bleibt die Dusche aus (Notiz 0013). Am nächsten Morgen duscht er wieder mit
  Bonus.
- Der lange Schlaf direkt nach der Arbeit bleibt (Notiz 0014). Er verdrängt
  weiterhin die Abenddusche. Mit der vollen Morgendusche hängt die Hygiene
  daran aber nicht mehr.

## Nachtrag: Notdusche in der Schlafenszeit (Issue #54, 2026-12-17)

**Befund.** Fällt die Morgendusche aus, und beginnt der Abend direkt im Bett,
trägt die Morgendusche des Vortags nicht bis zum nächsten Morgen. Die letzte
Aussage oben gilt dann nicht.

- Gemessen mit `mini_7_tage` auf main 0843b66, Seeds 1–236:
  - 4 Verstöße von `CriticalNeeds` bei Hygiene, auf den Seeds 88, 107, 140
    und 166;
  - dazu 2 Verstöße bei Hunger (Seeds 70, 181; das ist #105).
- Alle vier Hygiene-Fälle enden mit „`bed.sleep` im Block Schlaf“.
- Mit dem Handwerker in `mini` (Issue #54, Entwurf Commit 6a) trifft derselbe
  Ablauf andere Seeds, darunter Seed 7.
- **Beispiel:** Seed 7 mit Handwerker, Verkäufer aus `b_flat_1`:
  - Donnerstag 06:46–06:54 ist die Dusche der Wohnung belegt, nicht im
    Leerlauf. Er geht zum Personalessen; das Warten aus dieser Notiz greift
    nur im Leerlauf.
  - Zurück um 07:21 passt die Dusche nicht mehr vor den Aufbruch (Notiz
    0013).
  - Um 18:00 gewinnt `bed.sleep` (22,6) den Zufallswurf gegen `shower.use`
    (24,1), bei Hygiene 27.
  - Um 23:40 fällt die Hygiene im Schlaf unter 10.
  - Um 01:31 weckt ihn der Durst. Die Dusche bekommt die harte Planstrafe
    (60) und liegt mit 7,2 hinter dem Bett (20,0). Er schläft weiter.
  - Verstoß bis 01:40.

**Entscheidung.** Zwei Teile, beide nötig:

- **Weckreiz:** `bed.sleep` weckt zusätzlich bei Hygiene unter 10
  (`wake_below`).
- **Keine Planstrafe für Hygiene unter 10:** Im harten Schlaf- oder
  Nachtblock entfällt die Planstrafe für Kandidaten, die Hygiene bringen,
  solange die Hygiene unter `NIGHT_HYGIENE_FLOOR` = 10 liegt (`ai.rs`).
- Der Geweckte duscht dann (Hygiene-Term um 60 gegen 20 für das Bett) und
  schläft weiter.
- Beide Schwellen müssen gleich sein. Sonst legt sich der Geweckte wieder hin,
  und der Weckreiz feuert erneut. Das prüft der Test
  `hygiene_wake_matches_night_floor`.
- Nur der Weckreiz allein lässt ihn wieder einschlafen. Nur die Ausnahme von
  der Planstrafe allein weckt ihn nicht; im Beispiel käme sie erst nach
  110 Minuten unter 10 zum Zug.

**Wirkung.** Gemessen auf denselben Seeds 1–236:

- Ohne Handwerker: 0 statt 4 Hygiene-Verstöße. Der Hash nach Tag 7 ändert
  sich nur auf 5 von 236 Seeds: den vier roten und Seed 187.
- Auf den Seeds 1–36 bleibt jeder Lauf gleich, Hash eingeschlossen.
- Mit Handwerker: 0 statt 6 Hygiene-Verstöße.
- Die Hunger-Fälle bleiben; sie gehören zu #105.

**Verworfen:**

- **`hygiene` in den Tags des Schlafblocks:** Das wirkt auf jede Nacht, in
  der jemand mit Hygiene unter etwa 40 aufwacht.
- **Dusche am Abend erzwingen:** Das wäre die verworfene Variante „Hygiene im
  Freizeitblock“ von oben.
- **Warten auf die belegte Dusche auch außerhalb des Leerlaufs:** Das wäre ein
  größerer Eingriff in die Aktionswahl. Es deckt den Fall „Abend im Bett nach
  einem Morgen ohne Dusche aus anderem Grund“ nicht ab.

Test: `low_hygiene_wakes_sleeper_for_night_shower`. Seeds 1–3, Rentner mit
Hygiene 18 im Bett: Er wacht zwischen 02:00 und 04:00 auf, duscht und schläft
weiter. Höchstens 30 Minuten liegt er unter 10.

## Nachtrag: Warten auf jedes belegte Objekt (Issue #190, 2026-12-24)

**Befund.** Das Warten galt nur für belegte Objekte mit Morgenbonus, also die
Dusche. War die Toilette oder der Herd belegt oder etwas nur reserviert, döste
der Bewohner 10–60 Minuten; seit Notiz 0053 sind es vor der Schicht 5. In der
Freizeit ging er stattdessen zum nächsten freien Objekt, der Handwerker 27
Minuten zur Werkstatt (Notiz 0028).

**Entscheidung.** Vorläufig, Frage an Peter.

- **Freiwerden schätzen.** Fehlt einem Kandidaten nur der freie Slot, bleibt er
  mit `free_at` in der Bewertung: ein Tick nach dem Ende der Interaktion oder,
  bei einer Reservierung, nach der Ankunft des anderen. Dann steht das Ende
  fest, und wer noch wartet, wacht dazu ein zweites Mal auf. Das gilt auch für
  Tasks mit mehreren Schritten wie `food.cook`.
- **Morgenroutine.** Untätige wachen auf, sobald das erste Objekt im Haus frei
  wird, das einem spürbaren Bedürfnis abhilft, auch ohne Schicht. Für
  entfernte Plätze gilt das nicht: Im Versuch brachen sonst mehr
  Frühstücke in der Bäckerei ab (529 → 768).
- **Warten statt weggehen, zu jeder Zeit.** Gibt es denselben Task woanders frei,
  ist der Bewohner dort aber nicht früher am Ziel als nach dem Warten, tritt
  das belegte Objekt an die Stelle des entfernten. Es nimmt mit seinem Score am
  Wurf teil. Gewinnt es, ist der Bewohner bis zum Freiwerden untätig.
- **Kein Vorrang für Beschäftigte** vor Mitbewohnern. Wer zuerst entscheidet,
  bekommt das Objekt.
- Die 5 Minuten aus Notiz 0053 bleiben als Obergrenze.
- Kein neuer Zustand: `free_at` steht nur in der Bewertung und im
  Entscheidungsprotokoll. Die Weckzeit ist vorab bekannt.

**Verworfen.**

- **Das entfernte Objekt ersatzlos streichen** (erste Fassung): Ein Verkäufer
  mit Durst 0 sah nach Feierabend fern, weil sein heimischer Hahn wegfiel und
  der Personalhahn belegt war („gebraucht 3“, Seed 7 rot).
- **Nur im selben Haus warten:** Vom Kiosk aus fuhr der Handwerker weiter zur
  Werkstatt.
- **Feste Wartezeit oder Wegstrafe:** wäre eine neue Konstante. Der Vergleich der
  Ankunftszeiten braucht keine.

**Messung.** Vorher ist main 269799c. 360 Läufe über 56 Tage: `mini` mit den
Seeds 1–216 und sechs Szenarien mit gebrauchten Objekten (144 Läufe: „gebraucht
1–4“ aus Notiz 0028 und die beiden aus dem Issue).

| | vorher | nachher |
| --- | ---: | ---: |
| Rote Läufe | 3 | 3 |
| Freizeitfahrten zur Werkstatt | 910 | 0 |
| Schlaf je Bewohner und Tag | 14,714 h | 14,717 h |
| Schichten mit Hunger unter 20 beim Beginn | 136 | 69 |
| Minuten unter 10: Hunger | 2190 | 1670 |
| Minuten unter 10: Hygiene | 14 830 | 14 460 |
| Minuten unter 10: Blase | 370 | 280 |
| Minuten unter 10: Durst | 2390 | 3960 |
| Kleinster Schichtanteil Bäcker | 92,5 % | 96,0 % |
| Kleinster Schichtanteil Handwerker | 98,6 % | 98,7 % |
| Kleinster Schichtanteil Pendler | 93,8 % | 93,9 % |
| Kleinster Schichtanteil Verkäufer | 93,9 % | 94,4 % |

- **Die Zahl der roten Läufe sinkt nicht.** Die Fälle aus dem Issue waren schon
  seit Notiz 0053 grün. Rot sind jetzt andere Seeds:
  - `mini` Seed 13, Tag 38, Pendler, Hunger: Toilette und Dusche gewinnen den
    Wurf vor dem Kochen. Danach kochen zwei Mitbewohner nacheinander. Um 07:07
    ist der Herd frei, bis zum Aufbruch um 07:31 passt Kochen nicht mehr.
  - Gebraucht (Issue) 1, Seed 17, Tag 11, Handwerker, Hunger: dasselbe. Ein
    Mitbewohner kommt eine Minute früher an den Herd, frei wird er um 06:33,
    Aufbruch ist um 07:00.
  - `mini` Seed 182, Tag 32, Pendler, Hygiene: Die Dusche ist bis 06:58 belegt.
    Um 06:57 geht er in der Bäckerei frühstücken und kommt zu spät zurück.

  In den ersten beiden geht dem Verstoß weiter ein belegter Herd mit Leerlauf
  voraus; die Abnahme aus dem Issue („kein solcher Verstoß mehr“) ist also
  nicht ganz erfüllt. Genaueres Aufwachen hilft dort nicht: Kochen zählt vor dem
  Aufbruch mit seiner längsten Dauer (gut 30 min), frei waren 24 und 27 min.
  Es bräuchte einen Vorrang oder eine andere Mahlzeit. Vorher traf dasselbe
  Muster `mini` Seed 141.
- Rote Läufe je Menge: `mini` Seeds 1–72 0 → 1, Seeds 73–216 2 → 1, „gebraucht
  1–4“ 1 → 0, die beiden Szenarien aus dem Issue 0 → 1.
- **Durst unter 10 kommt öfter vor**, in 135 statt 106 Läufen, meist beim Bäcker.
  Kein Lauf ist deshalb rot. In 72 Läufen mit Protokoll hatte keiner der
  Betroffenen in den drei Stunden davor auf den Hahn gewartet; in den
  durchgesehenen Fällen war er frei, und der Wurf fiel auf die Arbeit. Früher
  gingen Bäcker und Verkäufer in diesen Läufen 229-mal in der Schicht zu einem
  entfernten Hahn, jetzt nie. Der Anstieg zeigt sich in allen vier Mengen und
  ist deshalb wohl eine Folge der Regel; der Weg dorthin ist nicht geklärt.
- `mini_7_tage`, `maengel_7_tage`, `maengel_14_tage`, `ohne_geld_14_tage` und
  `heizung_reparatur`, Seeds 1–36: vorher und nachher alle grün. Schichten mit
  Hunger unter 20 beim Beginn: 4 → 10 von 19 944, Minuten unter Hunger 10:
  60 → 240. Tiefster Durst in `mini_7_tage`: 11,9 → 0,0 (Seed 4, Bäcker, Hahn frei).
- Laufzeit `last_300`, Seeds 1–3: 20,7 s → 21,1 s bei 0,2 % weniger Schritten.
- Snapshot des Bäckers: gleich bis Tag 2, 10:35. Um 06:51 wartet ein Pendler auf
  den Herd und kocht um 06:55 statt 06:56; danach fallen die Würfe anders.

**Fragen an Peter.**

1. Soll das Warten für alle belegten Objekte gelten? Empfehlung: ja.
2. Sollen Beschäftigte am Herd und im Bad Vorrang bekommen? Empfehlung: nein,
   es betrifft 2 von 360 Läufen.

Tests in `ai/tests.rs`: `occupied_morning_toilet_is_awaited`,
`reserved_morning_toilet_is_awaited`, `occupied_stove_is_awaited_in_the_morning`,
`two_waiters_take_turns_with_and_without_fast_path`,
`craftsman_waits_at_home_instead_of_driving_to_the_workshop`.
