# 0022 – Körperpflege am Morgen

- **Status:** vorgeschlagen
- **Datum:** 2026-12-15, nach dem Merge von main (Task-Schicht, Raumklima,
  Konten) neu gemessen am 2026-12-16
- **Phase:** 1 (M1, Issue #64, Folge von #46)
- **Ergänzt durch:** 0053 (Vorrang und Wiedervorlage vor der Schicht), Nachtrag
  zu #190 (Warten auf jedes belegte Objekt), Nachtrag zu #202, #203 und #204
  (kritischer Durst geht vor)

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
  `plan_bonus_morning` = 20, wie Schlaf in der Schlafenszeit (Notiz 0014).
  - Er steht als `plan_bonus` im Entscheidungsprotokoll und gibt einen Anlass
    (Notiz 0017).
  - Die Morgenroutine beginnt bei Beschäftigten mit dem Wecker (Notiz 0015).
- **Nur einmal je Morgen.** Der Bonus gilt nur, solange ein Hauptbedürfnis
  noch mindestens `morning_min_gain_share` = 15 % seines beworbenen Gewinns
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
  *Nachtrag:* Seit Notiz 0048 stehen beide im Abschnitt `decision` als
  `plan_bonus_morning` und `morning_min_gain_share`. `PLAN_BONUS_BEDTIME`
  bleibt im Code (Schlafverhalten, #159), der Abbau in `needs.ron`.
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
- **Fällt der Wurf in der Morgenroutine auf ein belegtes Objekt** und wird ein
  anderes früher frei, gilt die frühere Zeit. Danach fällt ein neuer Wurf.
- **Kein Vorrang für Beschäftigte** vor Mitbewohnern. Wer zuerst wählt, bekommt
  das Objekt; im selben Tick, wer früher dort ist, dann die kleinere `AgentId`.
- **Warten sichert das Objekt nicht.** Nach dem Freiwerden fällt ein neuer Wurf,
  und ein anderer kann schneller sein.
- Die 5 Minuten aus Notiz 0053 bleiben als Obergrenze.
- Kein neuer Zustand: `free_at` steht nur in der Bewertung und im
  Entscheidungsprotokoll. Die Weckzeit ist vorab bekannt. Der Monitor zeigt
  „belegt, wartet bis …“, wenn der Wurf auf ein belegtes Objekt fiel.

**Verworfen.**

- **Das entfernte Objekt ersatzlos streichen** (erste Fassung): Ein Verkäufer
  mit Durst 0 sah nach Feierabend fern, weil sein heimischer Hahn wegfiel und
  der Personalhahn belegt war („gebraucht 3“, Seed 7 rot).
- **Nur im selben Haus warten:** Vom Kiosk aus fuhr der Handwerker weiter zur
  Werkstatt.
- **Feste Wartezeit oder Wegstrafe:** wäre eine neue Konstante. Der Vergleich der
  Ankunftszeiten braucht keine.

**Messung.** Vorher ist main 269799c. 648 Läufe über 56 Tage: `mini` mit den
Seeds 1–288, „gebraucht 1–4“ aus Notiz 0028 mit den Seeds 1–18 und 37–72 und die
beiden Szenarien aus dem Issue mit den Seeds 1–72.

| | vorher | nachher |
| --- | ---: | ---: |
| Rote Läufe | 9 | 6 |
| Freizeitfahrten zur Werkstatt | 1615 | 0 |
| Schlaf je Bewohner und Tag | 14,713 h | 14,716 h |
| Schichten mit Hunger unter 20 beim Beginn (von 451 008) | 232 | 143 |
| Minuten unter 10: Hunger | 4520 | 2810 |
| Minuten unter 10: Durst | 4620 | 6150 |
| Minuten unter 10: Blase | 660 | 630 |
| Minuten unter 10: Hygiene | 26 100 | 26 220 |
| Kleinster Schichtanteil Bäcker | 92,5 % | 96,1 % |
| Kleinster Schichtanteil Handwerker | 98,3 % | 98,7 % |
| Kleinster Schichtanteil Pendler | 93,8 % | 93,8 % |
| Kleinster Schichtanteil Verkäufer | 93,9 % | 94,4 % |

- **Durst: Ursache offen.** In den Läufen der ersten Messung (360) stiegen die
  Minuten unter 10 von 2390 auf 3830, in den 288 später gemessenen kaum (2230 →
  2320). Kein Lauf ist deshalb rot. In 72 Läufen mit Protokoll (vor der letzten
  Änderung) blieb es während der Arbeit bei 7 Fällen; außerhalb stieg es von 10
  auf 27. Bäcker und Verkäufer gingen dort vorher 229-mal in der Schicht zu
  einem entfernten Hahn, jetzt nie. Dafür warten sie 455-mal untätig, während
  Trinken zur Wahl steht (vorher nie).
- **Kurze Szenarien** (`mini_7_tage`, `maengel_7_tage`, `maengel_14_tage`,
  `ohne_geld_14_tage`, `heizung_reparatur`), Seeds 1–36: vorher und nachher alle
  grün. Schlechter sind dort Hunger unter 10 (60 → 240 min), Schichten mit Hunger
  unter 20 beim Beginn (4 → 10 von 19 944) und einzelne Tiefstwerte:

  | Tiefster Wert | vorher | nachher |
  | --- | ---: | ---: |
  | `mini_7_tage`, Durst | 11,9 | 0,0 |
  | `maengel_7_tage`, Durst | 5,5 | 0,8 |
  | `maengel_14_tage`, Hunger | 7,2 | 4,8 |
  | `ohne_geld_14_tage`, Hunger | 7,4 | 2,5 |
  | `ohne_geld_14_tage`, Blase | 10,6 | 6,2 |
  | `ohne_geld_14_tage`, Durst | 0,0 | 7,0 |

- **Laufzeit** `last_300`, Seed 1, fünfmal abwechselnd auf geteilter Maschine:
  kleinster Wert 19,6 → 20,9 s, also bis zu 7 % mehr. Ursache nicht gefunden.

**Offene Lücke: Die Weckzeit hilft nur Untätigen.** Das belegte Objekt fällt aus
der Wahl, bevor der Vorrang aus Notiz 0053 greift. Wer dann etwas weniger
Dringendes tun kann, beginnt es und verpasst das Freiwerden. Rot sind deshalb:

- `mini` Seed 13, Tag 38, Pendler, Hunger: Er trinkt von 06:47 bis 06:50. Um 06:49
  wird der Herd frei, und ein Mitbewohner nimmt ihn bis 07:07. Bis zum Aufbruch um
  07:31 passt Kochen dann nicht mehr; um 06:49 hätte es gepasst.
- `mini` Seed 182 und „gebraucht 1“ Seed 62, Pendler, Hygiene: Er geht eine Minute
  vor dem Freiwerden der Dusche in die Bäckerei frühstücken.

Der Abnahmepunkt aus dem Issue (`mini_56_tage`, Seeds 1–72, kein Verstoß mehr nach
belegtem Objekt mit Leerlauf) ist wegen Seed 13 nicht erfüllt. Eine Probe nahm
dringende belegte Objekte in den Vorrang auf („gebraucht 1–4“, Seeds 37–72): rote
Läufe 3 → 2, Schichten mit Hunger unter 20 33 → 14, aber Läufe mit einem Pendler
unter 95 % Schichtanteil 6 → 27 und Durst unter 10 1080 → 1750 min. Deshalb nicht
übernommen.

Die übrigen roten Läufe:

- Issue-Szenario 1 Seed 17, Handwerker, Hunger: Ein Mitbewohner ist eine Minute
  früher am Herd. Frei wird er um 06:33, Aufbruch ist um 07:00; Kochen zählt vor
  dem Aufbruch mit seiner längsten Dauer (gut 30 min).
- „Gebraucht 2“ Seed 65, Handwerker, Hunger: kein nutzbarer Hahn in der Wohnung,
  der Weg zum Trinken kostet die Zeit zum Kochen.
- „Gebraucht 4“ Seed 57: Reparatur dauert 82,6 statt 72 h (Meldung am
  Freitagabend, passt zu #132).

**Fragen an Peter.**

1. Soll das Warten für alle belegten Objekte gelten? Empfehlung: ja.
2. Sollen Beschäftigte am Herd und im Bad Vorrang bekommen? Empfehlung: nein.
3. Soll die offene Lücke ein eigenes Issue werden? Empfehlung: ja, mit den Zahlen
   der Probe; sie tauscht Hunger gegen Pünktlichkeit.
4. Sollen die Gewichte von Trinken und Arbeit ein eigenes Issue werden?
   Empfehlung: ja. In `mini_7_tage` Seed 4 fällt der Durst eines Bäckers auf 0,
   obwohl der Hahn über zwei Stunden frei zur Wahl steht.

Tests: `occupied_morning_toilet_is_awaited`, `reserved_morning_toilet_is_awaited`,
`occupied_stove_is_awaited_in_the_morning`,
`busy_slot_wakes_only_in_the_morning_and_at_home`,
`busy_sofa_does_not_replace_a_free_one_elsewhere`,
`earliest_busy_slot_wakes_even_if_the_other_was_picked`,
`two_waiters_take_turns_with_and_without_fast_path`,
`craftsman_waits_at_home_instead_of_driving_to_the_workshop` (`ai/tests.rs`),
`busy_slot_names_the_next_look` (`reservations/tests.rs`),
`step_does_not_begin_at_an_object_that_is_only_free_later` (`tasks/tests.rs`).

## Nachtrag: Kritischer Durst geht vor (Issues #202, #203, #204, 2026-12-26)

Nachgemessen auf main 83b195e, je Lauf 56 Tage, wenn nichts anderes dasteht.
„Gebraucht“ ist `mini_56_tage_gebraucht`, „gebraucht 1–4“ sind die vier
Verteilungen aus Notiz 0028. Verworfene Varianten waren Probeläufe; ihre Schalter
stehen nicht im Repository.

### Durst (#203): eine Regel mehr

**Befund.** Seed 4 von `mini_7_tage` fällt nicht mehr auf 0, sondern bis 14,8. Den
Fehler zeigen dort jetzt die Seeds 53 und 62, beide mit Durst 0. Nachverfolgt ist
Seed 53, Verkäufer, Tag 5: Der Hahn ist frei und ohne Weg erreichbar. Von 14:16 bis
17:00 führt Trinken neunmal hintereinander die Bewertung an und verliert neunmal
den gewichteten Wurf.

- Achtmal gewinnt `counter.serve` mit 43,7 gegen 44,8 bis 53,6 Punkte, einmal
  `staff.meal` mit 28,3 gegen 54,9.
- Trinken hat je Wurf rund 55 %, und ein Arbeitsschritt dauert 15 bis 30 Minuten.
- Die Bewertung stimmt also. Der Zufall übergeht sie.

**Anstieg seit #200.** Auf frischen Seeds (`mini`, 289–504) 1610 → 2150 min unter
10, in 57 Läufen mehr, in 54 weniger (Vorzeichentausch, p 0,13): als Streuung
möglich. In den 648 Läufen von oben ist p 0,013. Zusammen spricht das für eine
kleine echte Zunahme, die an einzelnen Läufen hängt.

**Entscheidung.** Vorläufig, Frage an Peter.

- Steht in der engeren Wahl eine Handlung, die einen Durst unter `critical_thirst`
  = 15 um mindestens `pre_shift_min_gain` hebt, bleiben nur solche Handlungen in
  der Wahl. Der Wurf findet weiter statt, der Verbrauch an Zufallszahlen bleibt
  gleich. Kein neuer Zustand.
- Das gilt zu jeder Zeit. Ist der nahe Hahn nur kurz belegt, wartet der Durstige
  darauf (Nachtrag zu #190).
- Wartende Kundschaft geht weiter vor: Der Ruf bringt rund 200 Punkte. Trinken
  erreicht davon nicht die Hälfte und steht nicht in der engeren Wahl.
- Hunger, Blase und Hygiene in der engeren Wahl treten dagegen zurück, auch mit
  höherem Score. Das Trinken dauert wenige Minuten, danach fällt ein neuer Wurf.
- Protokoll und Monitor zeigen die Anteile, die wirklich galten.
- `critical_thirst: 0` schaltet die Regel ab.

**Messung.** Zwei getrennte Reihen:

- **504 Läufe:** `mini` Seeds 1–288, „gebraucht“ 1–72, „gebraucht 1–4“ 37–72.
  Gemessen mit dem Probelauf; der fertige Bau ergibt in einer Stichprobe von 72
  Läufen dieselben Endhashes, darunter 60, die die Regel ändert.
- **288 frische Läufe:** `mini` und „gebraucht“ Seeds 1001–1072, „gebraucht 1–4“
  1001–1036. Fertiger Bau, Schwelle 0 gegen 15.

| | 504 Läufe: vorher | nachher | 288 frische: vorher | nachher |
| --- | ---: | ---: | ---: | ---: |
| Minuten unter 10: Durst | 5060 | 240 | 2120 | 110 |
| Minuten unter 10: Hunger | 1860 | 2110 | 1730 | 1140 |
| Minuten unter 10: Blase | 280 | 270 | 120 | 130 |
| Minuten unter 10: Hygiene | 21 670 | 21 300 | 12 220 | 11 940 |
| Schichten mit Hunger unter 20 beim Beginn | 125 | 109 | 81 | 83 |
| Rote Läufe | 10 | 7 | 4 | 2 |
| davon kritische Bedürfnisse | 8 | 4 | 3 | 0 |
| Läufe unter 95 % Schichtanteil: Pendler | 10 | 11 | 6 | 2 |
| … Bäcker | 0 | 1 | 0 | 0 |
| … Verkäufer | 2 | 3 | 1 | 2 |

- **Gesichert ist nur der Rückgang beim Durst** (Vorzeichentausch, in beiden Reihen
  p unter 0,001).
- **Hunger: Richtung nicht gesichert.** Die 504 Läufe zeigen mehr (p 0,31), die
  frischen weniger (p 0,004), alle 792 zusammen 3590 → 3250 (p 0,37). In „gebraucht
  1–4“ allein steigt er erst von 850 auf 1020 (p 0,03) und sinkt auf den frischen
  Seeds von 550 auf 430 (p 0,10).
- **Läufe unter 95 % Schichtanteil: Streuung.** Zusammen Pendler 16 → 13, Bäcker
  0 → 1, Verkäufer 3 → 5, alle p über 0,4.

In `mini_7_tage`, Seeds 1–72, sinkt Durst unter 10 von 180 auf 0 min.

**Endzustände bei Seed 1.** Die ersten drei Tage von `mini` und die Snapshots
bleiben gleich. Einen anderen Endhash haben vier Szenarien, alle bleiben grün. Die
erste Wahl, die anders ausfällt:

| Szenario | Wann | Durst | statt Trinken gewann vorher |
| --- | --- | ---: | --- |
| `ohne_geld_14_tage` | Tag 11, 12:33, Arbeit | 13,9 | `oven.bake` |
| `mini_56_tage_gebraucht` | Tag 37, 12:41, Arbeit | 12,9 | `toilet.use` |
| `zahlungsunfaehiger_mieter` | Tag 3, 12:19, Arbeit | 12,8 | `counter.serve` |
| `vernachlaessigter_mangel` | Tag 5, 12:54, Arbeit | 13,7 | `counter.serve` |

In `mini_56_tage` und `maengel_14_tage` tauschen in je einer Nacht nur Toilette und
Trinken die Reihenfolge; der Endhash ist derselbe.

**Einzelne Läufe, die schlechter ausgehen:**

- Der Bäcker unter 95 % ist „gebraucht 2“, Seed 62, Tag 11, mit 94,4 %. Er
  verpasst die Morgendusche und geht aus der Schicht von 10:26 bis etwa 10:53 nach
  Hause duschen. Bei der entscheidenden Wahl um 03:52 lag der Durst bei etwa 16, die
  Regel griff also nicht; der Lauf war schon vorher anders verlaufen. Derselbe Tag macht
  den Lauf rot (Hygiene).
- Neu rot sind außerdem `mini` Seed 113 (Leergut 38 statt 40 Stück), „gebraucht“
  Seed 49 (Reparatur 74 statt 72 h) und auf den frischen Seeds „gebraucht 1“ Seed
  1035 (Reparatur 74,7 h). Einzelne rote Läufe kippen bei jeder Änderung am
  Verhalten.

**Verworfen:**

- **Trinken stärker gewichten** (Werbung 75 statt 55): In 144 Läufen bleiben 250
  statt 100 min, Schichten mit Hunger unter 20 steigen von 28 auf 45, und jeder
  Lauf ändert sich.
- **In der Morgenroutine aussetzen:** kein Nutzen, 80 statt 50 min in „gebraucht
  1–4“.

### Morgenroutine (#202): nichts gebaut

- **`mini_56_tage`, Seeds 1–72:** Seed 13 ist grün. Rot ist nur Seed 4 (Leergut 38
  statt 40 Stück), also aus anderer Ursache.
- **Seeds 73–504:** zwei rote Läufe. Nur Seed 349 folgt dem Muster aus dem Issue:
  Der Handwerker geht um 06:13 zwölf Minuten weit zum Trinken, um 06:23 wird der
  Herd frei. Das ist ein Lauf von 504. In Seed 469 sind Herd und Dusche frei, und
  der Wurf fällt auf die Dusche.
- **Mit der Durstregel** ist auf den Seeds 1–504 kein Lauf mehr aus dieser Ursache rot.
  Seed 349 ist grün, weil er anders verläuft; die Lücke selbst besteht weiter. Rot
  sind die Seeds 4 und 113 (Leergut) und 469.
- **Freizeitfahrten zur Werkstatt:** 0 in allen Läufen.
- **Abhilfe kostet mehr, als sie bringt.** 144 Läufe (`mini` und „gebraucht“,
  Seeds 1–72):

  | Variante | Schichten mit Hunger unter 20 | Läufe mit Pendler unter 95 % |
  | --- | ---: | ---: |
  | main | 28 | 5 |
  | Belegtes in den Vorrang vor der Schicht | 50 | 27 |
  | nichts beginnen, was über das Freiwerden hinausläuft, außer Dringenderem | 45 | 6 |
  | dasselbe ohne Ausnahme | 44 | 4 |

Die Lücke aus dem Nachtrag zu #190 bleibt damit offen, ist aber selten.

### Laufzeit (#204): nichts gebaut

Eine ruhige Maschine gab es nicht: Dasselbe Programm streut in der CPU-Zeit um 10
bis 55 %. Belastbar sind die ausgeführten Instruktionen (callgrind, `last_300`,
Wiederholung auf 0,001 % gleich):

| | 3 Tage | 7 Tage |
| --- | ---: | ---: |
| vor #200 (3fe0f66) | 20,26 Mrd. | 47,41 Mrd. |
| nach #200 (f9a6d35) | 21,07 Mrd. (+4,0 %) | 49,78 Mrd. (+5,0 %) |
| main 83b195e | 19,37 Mrd. (−4,4 %) | 46,26 Mrd. (−2,4 %) |

- **CPU-Zeit** abwechselnd gemessen, Median der Paare gegen den Stand vor #200:
  nach #200 +4,8 % (3 Tage) und +10,5 % (7 Tage), main +4,1 % und +14,1 %. Bei
  gespiegelter Reihenfolge sind es für main auf 3 Tage +0,5 %. Dass main weniger
  Instruktionen braucht, zeigt sich in der Zeit also nicht.
- **Ursache:** Belegte Kandidaten werden seit #200 voll bewertet statt früh
  verworfen, vor allem mit mehr Speicheranforderungen. `slot_free_for` kostet nach
  #200 1,5 % aller Instruktionen. Mehr Weckzeiten sind es nicht (132 620 statt
  132 733 Durchläufe in 7 Tagen).
- **Warum es bleibt:** Belegtes ohne dringendes Bedürfnis früh zu verwerfen spart
  im Probelauf 0,76 % der Instruktionen und ist in der Zeit nicht messbar. Die volle
  Bewertung braucht das Warten aus #190. Das Budget ist weit unterschritten
  (`docs/perf/m2.md`).

### Fragen an Peter

1. **Schwelle 15?** Empfehlung: ja. In 144 Läufen (`mini` und „gebraucht“, Seeds
   1–72) bleiben von 1470 min bei 10 noch 760, bei 15 noch 100, bei 20 noch 10. Bei
   20 ändert sich aber jeder Lauf, bei 15 sind es 93.
   15 ist auch der Wert, bei dem Durst Schläfer weckt (`wake_below`): Wer deshalb
   aufwacht, trinkt dann sicher, wenn Trinken in der engeren Wahl steht.
2. **Dieselbe Regel für Hunger, Blase und Hygiene?** Empfehlung: erst nach weiterer
   Messung. In 288 Läufen („gebraucht 1–4“ 37–72, `mini` und „gebraucht“ 1–72)
   sinken gegenüber main gesichert nur Durst (3420 → 70 min) und Hygiene (12 860 →
   11 500 min, p 0,013). Hunger (1340 → 970, p 0,65) und rote Läufe (10 → 5, p 0,18)
   können Streuung sein. Die Regel ändert mehr Verhalten.
3. **#202 und #204 ohne Änderung schließen?** Empfehlung: ja, mit den Zahlen oben.

Tests: `critical_thirst_beats_every_roll`,
`critical_thirst_comes_from_the_balance_and_shows_in_the_log`,
`critical_thirst_awaits_the_busy_faucet` (`ai/tests.rs`),
`waiting_customer_comes_before_critical_thirst` (`events/tests.rs`).
