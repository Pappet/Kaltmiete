# 0065 – Testspieler: Arbeitssuche im Autopilot und Erwartungen an den Spieler

- **Status:** vorgeschlagen, neun Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-29
- **Phase:** 4 (M4, Aufgabe 4.5 Teil B, Issue #167)
- **Ergänzt:** 0058 (Autopilot), 0063 (Stelle als Aushilfe), 0064 (Gelegenheitsjobs)
- **Bezug:** 0012 (Aktionswahl), 0013 (Szenario-Erwartungen), 0050 (Der Spieler als Agent),
  0051 (Speicherstand), 0060 (Szenario-Start), 0062 (Tagesrückblick)

## Kontext

Ein Testspieler soll headless zeigen, dass das Spiel allein durch Arbeit zu schaffen ist
(Kriterium 6 in #178). Der Autopilot geht seit Notiz 0063 zur Schicht, suchte sich aber keine
Stelle. Die Erwartungen der Szenarien galten nur für Bewohner.

## Entscheidung

### Arbeit suchen

- Neuer Task `job.seek` in `tasks.ron`: zur Bäckerei gehen und `job.apply` ausführen, dieselbe
  Interaktion wie von Hand. Weg, Öffnungszeit, Kundenplatz, Abbruch und Protokoll sind damit wie
  bei jedem Task.
- Kandidat ist er nur für den Spieler im Autopilot, solange er keine Stelle hat und der Betrieb ihn
  nähme (`job::seeks_work`, `job::seeks_at`). Von Hand wählt niemand für ihn, also bewirbt er sich
  auch nie von selbst. Er wiegt wie eine dringende Haushaltsaufgabe: Hunger und Schlaf gehen vor.
- **Sperrfrist:** Nach einer Kündigung durch den Betrieb bewirbt er sich, sobald sie um ist.
- **Eigene Kündigung:** Dort bewirbt sich der Autopilot nicht mehr. Nimmt der Spieler die Stelle von
  Hand wieder an, gilt danach alles wie vorher. Das braucht keinen neuen Zustand: Er
  erkennt es am Eintrag beim Betrieb ohne Stelle und ohne Sperrfrist. Der entsteht sonst nur, wenn neuer
  Content die Stelle streicht, während er sie hat. Kommt sie später wieder, sucht er dort auch nicht mehr.
- `job.apply` hat dafür zusätzlich den Modus `Npc`, `job.quit` nicht: Der Autopilot kündigt nie. Die
  Ladeprüfung verlangt beides genau so. Bewohner bekommen `job.seek` nie als Kandidaten, und eine
  Bewerbung gäbe ihnen nichts.

- **Gelegenheitsjobs** nimmt er mit und ohne Stelle an, sobald etwas aushängt (Notiz 0064).

### Erwartungen an den Spieler

Drei neue Erwartungen. Sie gelten nur für ihn; ohne Spieler im Szenario lehnt das Laden sie ab.

| Erwartung | Verletzt, wenn |
| --- | --- |
| `PlayerSurvives(needs, below, max_minutes)` | eines der Bedürfnisse länger am Stück unter der Schwelle liegt oder er an einem Tagesende keine Wohnung hat |
| `PlayerRentOnTime(min_payments)` | eine Miete nicht voll am Tag der Fälligkeit kommt, er am Tagesende einen Rückstand hat oder weniger Mieten fällig waren |
| `PlayerLivesOnWork(min_wage, max_bottle_deposit)` | er etwas anderes einnimmt als Lohn und Geld aus Gelegenheitsjobs, von der Tafel holt oder zu wenig Lohn aus der Stelle bekommt |

Pfand ist bis zu einer Grenze erlaubt: Er hat es beim Kauf seiner Getränke bezahlt und bekommt es
zurück. Gemessen sind 0 bis 1,00 € in 15 Tagen (Seeds 1–12), erlaubt sind 2 €.

`testspieler.ron` verlangt höchstens 60 Minuten am Stück unter 10, für Hunger, Durst, Energie, Blase,
Hygiene und Komfort. Gemessen auf den Seeds 1–12: Hygiene 40 Minuten (tiefster Wert 3,3), Hunger 20
Minuten (8,3), die übrigen nie; Komfort fällt nicht unter 69,6.

`ShiftAttendance` kann für einzelne Rollen weniger verlangen (`roles`). Mit einer Aushilfe haben die
Bäcker weniger zu tun: Auf den Seeds 1–12 war einer an seinem schwächsten Tag nur 21 % seiner Schicht
beschäftigt (`testspieler`), in `autopilot_8_tage` 30 %, in `aushilfe_8_tage` 29 %. Die drei Szenarien
verlangen von Bäckern 20 %, von allen anderen weiter 90 % (gemessen mindestens 98 %).

### Kennzahlen

Je Spieltag, in JSON und CSV, nur mit Spieler: Kasse (`spieler_kasse`), Einnahmen und Ausgaben nach den Arten des
Tagesrückblicks (`spieler_einnahmen`, `spieler_ausgaben`), Schichten und Minuten im Betrieb (`spieler_schichten`,
`spieler_schicht_minuten`), bezahlte Gelegenheitsjobs (`spieler_jobs`), kritische Stunden je Bedürfnis
(`spieler_kritisch_h`, dieselbe Schwelle wie die rote Anzeige) und Portionen von der Tafel (`spieler_tafel`).

### Szenario

`testspieler.ron`: 15 Tage, Beginn wie in `start/neues_spiel.ron` (Montag 07:00, 250 €, drei Portionen,
dieselben Bedürfnisse), nur mit Autopilot. Eine Stelle hat er nicht, und an den Regeln ist nichts
geschaltet.

### Zustand

Kein neuer. `JobView.worked` (Zeit in der laufenden Schicht) ist aus `Employment` abgeleitet. Läufe ohne
Spieler und mit Spieler von Hand bleiben bitgleich.

## Rechnung

Gemessen auf den Seeds 1–12, einmal allein mit der Stelle und einmal mit Gelegenheitsjobs, wie das
Szenario läuft:

| | Issue #167 | nur Stelle | mit Gelegenheitsjobs |
| --- | --- | --- | --- |
| Startgeld | 250 € | 250 € | 250 € |
| Bewerbung | Tag 1 | Tag 1, 07:29 bis 07:57 | Tag 1, 07:29 bis 08:06 |
| Lohn zum ersten Zahltag | 4 × 53 € = 212 € | 212 € | 212 € |
| Gelegenheitsjobs in 15 Tagen | – | 0 | 13, zusammen 260 € |
| Einkäufe bis zum ersten Zahltag | rund 35 € | 37,25 bis 55,48 € | 45,18 bis 58,01 € |
| Kasse vor der ersten Miete | 427 € | 407,02 bis 424,75 € | 524,32 bis 536,82 € |
| nötig für die volle Miete | 124,25 € + 150 € Grundbedarf | 274,25 € | 274,25 € |
| Kasse vor der zweiten Miete | – | 500,18 bis 524,70 € | 739,52 bis 760,77 € |

Die Hygiene liegt dabei höchstens 40 Minuten am Stück unter 10, mit und ohne Gelegenheitsjobs; erlaubt sind 60.

Er schafft es also auch allein mit der Stelle. Ganz ohne Stelle, nur mit Gelegenheitsjobs, zahlt er beide
Mieten ebenfalls voll, bekommt aber an beiden Zahltagen 150 € Sozialleistung: Der Lohn der Jobs zählt
nicht als Einkommen (Notiz 0064).

Die Sozialleistung füllt unter 150 € Wocheneinkommen auf. Vier Schichten liegen darüber, sie fällt also
auch in Woche 1 nach den Regeln nicht an. **Der Abstand hängt am ersten Tag:** Bewirbt er sich erst am
Dienstag, sind es drei Schichten (159 €), noch darüber; ab Mittwoch nur zwei (106 €), und es kämen
44 € Sozialleistung dazu.

**Krankheit kippt das ebenso.** `autopilot_8_tage` beginnt mit kaputter Heizung. Ohne Gelegenheitsjobs gemessen:
Die Wohnung kühlt am ersten Tag auf 7,5 °C ab, er erkältet sich noch am Abend und ist auf 7 von 12 Seeds (1, 5, 6,
7, 9, 10, 11) ab Dienstag 04:00 krankgemeldet. Er verpasst zwei bis drei Schichten, bekommt an Tag 8 53 oder 106 €
Lohn und dazu 97 oder 44 € Sozialleistung. Krankheit bringt keinen Lohn (Notiz 0063). Im Testspieler ist die
Heizung anfangs heil und er auf den Seeds 1–12 nie krank. Mit Gelegenheitsjobs ist er seltener zu Hause und in
`autopilot_8_tage` nur auf 3 von 12 Seeds (4, 7, 12) krankgemeldet, mit 106 € Lohn und 44 € Sozialleistung.
Der Nachweis gilt also für
einen Beginn mit heiler Heizung und ohne Krankheit in der ersten Woche.

## Alternativen

- **Bewerbung als eigene Regel neben der Aktionswahl:** verworfen. Weg, Öffnungszeit und Abbruch
  gäbe es dann zweimal.
- **Feld „selbst gekündigt“ im Zustand:** nicht nötig, solange der Eintrag dasselbe sagt.
- **Nach eigener Kündigung eine Sperre auf Zeit:** verworfen. Sie wäre eine zweite Frist, die der
  Spieler nicht sieht.
- **Sozialleistung im Szenario abschalten:** verworfen, das wäre kein Nachweis.

## Folgen

- **Jeder Autopilot ohne Stelle bewirbt sich jetzt,** auch wer `O` nur kurz drückt, um etwas abzukürzen.
  Danach hat er Schichten und bekommt Verwarnungen, wenn er fehlt.
- `autopilot_8_tage` läuft jetzt mit Aushilfe. `ShiftAttendance` verlangt dort von den Bäckern deshalb
  weniger, aus dem Grund in Notiz 0063. `aushilfe_8_tage` prüft die Regel damit wieder für alle anderen.
  Den Autopilot ohne Arbeit prüfen `tests/autopilot.rs` und `tests/stelle.rs` mit vollen 90 % für alle,
  mit einer Bäckerei ohne offene Stelle. Die Zahlen in Notiz 0058 gelten für diesen Fall.
- „Entscheidet wie ein Bewohner“ (Notiz 0058) hat damit eine gewollte Ausnahme. Der Zwillingstest
  vergleicht ohne offene Stelle.
- `gelegenheitsjobs_8_tage` läuft jetzt auch mit Stelle. Den Fall ohne prüft `tests/gelegenheitsjobs.rs`
  weiter, mit einer Bäckerei ohne offene Stelle.
- **Fehler der Aushilfe behoben:** Ging er kurz vor Schichtende zur Theke und kam danach an, bediente er im
  geschlossenen Laden weiter, einmal bis 13:20. Personalrechte gelten jetzt auch bei der Ankunft.

### Beobachtungen

- **Hygiene:** In `autopilot_8_tage` lag sie auf Seed 5 genau 60 Minuten unter 10, an der Grenze der Regel. Dort
  ist die Wohnung kalt. Im Testspieler sind es höchstens 40.
- **Spaß und Soziales** stehen lange bei 0, auf Seed 1 169 und 52 von 353 Stunden. Das ist bei den
  Bewohnern genauso (Soziales bis 333 Stunden) und liegt am Viertel, nicht am Spieler. Das Szenario
  verlangt deshalb Hunger, Durst, Energie, Blase, Hygiene und Komfort, nicht aber diese beiden. Das
  weicht vom Wortlaut des Issues ab (Frage 5).
- **Heizkörper:** Er beginnt mit 48 und verliert 0,6 am Tag, erreicht die Ausfallschwelle von 40 also um
  Tag 14. Das ist nur der Beginn der Würfe: Auf den Seeds 1–12 fiel er bis Tag 15 nie aus, wohl aber oft
  der Wasserhahn. Dass der Autopilot den Heizkörper auch neben der Arbeit meldet, prüft ein eigener Lauf
  mit abgenutztem Heizkörper.
- **Essen:** Einen guten Teil isst er als Personalessen in der Bäckerei.

### Geprüft durch Tests

- `city_sim/src/player/job/tests.rs`: Bewerbung am ersten Vormittag, geschlossen, von Hand nie, Sperrfrist
  auf den Tick, eigene Kündigung, Ankunft nach Schichtende, Umschalten unterwegs und an der Theke, Bewohner nie, voller Lauf
  gegen Ereignissprung.
- `city_sim/src/save/tests.rs`: Speichern auf dem Weg zur Bewerbung und an der Theke.
- `city_headless/src/player_report.rs`: jede Erwartung wird bei ihrem Fehler rot, jede Buchung steht im Report.
- `city_headless/tests/testspieler.rs` (Release): Szenario auf den Seeds 1–3, mit und ohne
  Gelegenheitsjobs, ohne Stelle und ohne Autopilot rot, Defekte, voller Lauf gegen Ereignissprung.

## Vorläufig, Fragen an Peter

1. **Nach eigener Kündigung** bewirbt sich der Autopilot dort nie wieder von selbst. Empfehlung: so lassen.
2. **Kündigt er in der Schicht und ist das die dritte Fehlschicht,** gilt es als Kündigung durch den Betrieb: Nach
   sieben Tagen bewirbt sich der Autopilot wieder. Empfehlung: so lassen, der Fall ist selten.
3. **Kurz einschalten kann eine Stelle bringen,** die der Spieler nicht wollte. Er bekommt die Zusage als Post und
   kann kündigen. Empfehlung: ausprobieren; sonst eine Einstellung „Arbeit suchen“ im Autopilot.
4. **Er bewirbt sich sofort,** nicht erst, wenn das Geld knapp wird. Empfehlung: so lassen, ab Mittwoch reicht der
   Lohn der ersten Woche nicht mehr ohne Sozialleistung.
5. **Überleben** heißt: Hunger, Durst, Energie, Blase, Hygiene und Komfort höchstens 60 Minuten am Stück unter 10.
   Das Issue nennt alle Bedürfnisse; Spaß und Soziales zählen hier nicht. Empfehlung: so lassen und den Mangel an
   beidem im Viertel getrennt ansehen.
6. **Eigenes Flaschenpfand** zählt nicht als fremde Einnahme, bis 2 € im Lauf. Empfehlung: so lassen.
7. **Personalessen** zählt nicht als Hilfe. Empfehlung: so lassen, es gehört zur Stelle.
8. **Beginn Montag 07:00** wie im neuen Spiel, nicht um Mitternacht. Empfehlung: so lassen.
9. **Krank ohne Lohn:** Wer in der ersten Woche krank wird, braucht Sozialleistung, um die Miete voll zu zahlen.
   Empfehlung: so lassen. Auch bei Bewohnern gleicht sie den Lohnausfall aus (Notiz 0045).
