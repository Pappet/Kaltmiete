# 0057 – Postfach des Spielers und Mängelmeldung

- **Status:** vorgeschlagen, 19 Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-27
- **Phase:** 4 (M4, Aufgabe 4.3, Issue #165)
- **Ergänzt:** 0028 (Meldekette und Politik der Eigentümer), 0050 (Spieler)
- **Bezug:** 0031 (Miete), 0045 (Erkältung), 0047 (Mietminderung), 0048 (Jahreslauf),
  0051 (Speicherstand)

## Kontext

Kriterium 9 des MVP verlangt: Die Heizung des Spielers fällt aus, er friert und erkältet
sich, er meldet den Mangel, und ein langsamer Vermieter repariert. Bisher meldete der
Spieler nichts, und `landlord_a`, der Vermieter der Startwohnung, reagierte nach 2 h.
Außerdem erfuhr der Spieler von Miete, Mahnung oder Ausfall nur aus Debug-Puffern, die
verdrängen und nicht gespeichert werden.

Zuerst geht es um die Simulation (Teil A von #165), die Anzeige (Teil B) steht im Nachtrag. Es gilt die
Empfehlung zu Frage 3 aus #178: melden schon mit 4.3 und `landlord_a` auf „sparsam“.

## Entscheidung

### Postfach

- `Mailbox` ist Zustand: im Hash, sobald es je eine Nachricht gab, und im Speicherstand.
  Ohne Spieler bleibt es leer und ändert keinen Hash.
- **Acht Arten:** Sozialleistung, Miete, Mahnung, zweite Mahnung, Kündigung, Räumung,
  Defekt, Reparatur. Jede entsteht genau einmal dort, wo das Ereignis passiert. Lohn und Schicht
  kommen mit #168 ans Ende des Enums, denn der Spieler hat noch keine Stelle.
- Was beim Einzug schon kaputt ist, steht sofort im Postfach.
- **Obergrenze** 50 (`balance.ron`, `player.mailbox_limit`). Darüber fällt die älteste gelesene
  Nachricht weg, ohne gelesene die älteste ungelesene. Die neue bleibt immer.
- Das Postfach hängt nicht am Agenten und ist auch nach der Räumung lesbar.
- `MarkMessagesRead { up_to }` markiert als gelesen und wirkt auch ohne Spieler.

### Mangel melden

- `ReportDefect { object }` geht für defekte Objekte der eigenen Wohnung, einmal je Mangel
  und von überall. Sonst kommt eine Antwort mit Grund: `NoDefect`, `NotYourHome`, `AlreadyReported`.
- Danach läuft die Meldekette aus Notiz 0028 wie bei jedem Bewohner: Frist des Eigentümers,
  Auftrag, Handwerker, Reparatur. Es gibt keine Sonderregel für den Spieler.
- **Die Meldung startet die Uhr der Mietminderung** (Notiz 0047): Ab dem dritten Kalendertag, der
  Meldetag zählt als erster, mindert ein Mangel an Heizung, Wasser oder Herd seine Kaltmiete.
  Wer nicht meldet, zahlt voll.
- Beide Intents stehen im Protokoll und lassen sich nachspielen. Szenarien kennen dafür
  `ReportDefect` und `Choose`. Ein unbekanntes Objekt oder eine Interaktion, die es für Spieler
  nicht gibt, ist ein Fehler beim Laden. Ob ein Mangel vorliegt, zeigt erst der Lauf.

### Schnittstelle für die Anzeige

Alles liest nur: `player_messages`, `player_unread`, `player_defects` (seit wann, gemeldet,
Frist) und `player_rent` (nächste Fälligkeit als Vorschau, Rückstand, Mahnstufe, Räumungstermin).

### `landlord_a` ist „sparsam“

24 h statt 2 h Reaktionszeit, in `balance.ron` und im Default. Das trifft auch die Nachbarn in
Haus A, darunter den einzigen Handwerker. Schnell reagiert in `mini` jetzt niemand mehr, Haus B
bleibt bei 8 h.

### Szenario `heizung_startwohnung`

Fünf Tage, Heizung ab Start kaputt. Auf den Seeds 1–3:

| Schritt | Spieltag und Uhrzeit |
| --- | --- |
| Zimmer unter 16 °C | 1, 04:50 |
| Meldung des Spielers | 1, 09:00 |
| Erkältung | 1, 12:50, also 8 h nach dem Auskühlen |
| Auftrag | 2, 09:00, genau nach der Frist |
| repariert | 2, 10:15 bis 10:38 |
| wieder über 18 °C | 2, 11:45 bis 12:05 |

Ohne Meldung gibt es weder Auftrag noch Reparatur.

## Messung: `landlord_a` von „gewissenhaft“ auf „sparsam“

Je Seed ein Lauf vorher und nachher, nur `landlord_a` geändert, gerechnet auf diesem Zweig mit
main (b621575, mit #230 „Durst zuerst“). Ohne #230 ist das Bild gleich: 2 → 5 Läufe mit Verstoß,
Erkältungen 4,3 → 8,6.

| Szenario | Seeds | Läufe mit anderem Hash | Läufe mit Verstoß, vorher → nachher |
| --- | ---: | ---: | --- |
| `mini_7_tage`, `maengel_7_tage`, `maengel_14_tage` | je 24 | 0 | 0 → 0 |
| `mini_56_tage` | 24 | 5, frühestens ab Tag 53 | 1 → 1 (Leergut, Seed 4, nicht durch die Politik) |
| `mini_56_tage_gebraucht` | 96 | 96 | 2 → 5 |

In den kurzen Szenarien wird in Haus A kein Mangel gemeldet, sonst stünde eine andere Frist im Hash.

`mini_56_tage_gebraucht`, Mittel je Lauf über 96 Seeds:

| Kennzahl | vorher | nachher |
| --- | ---: | ---: |
| Erkältungen | 4,4 | 8,5 |
| Krankmeldungstage | 1,7 | 2,1 |
| Lohnausfall | 155 € | 201 € |
| Mietminderung | 0 € | 1,16 € |
| erledigte Aufträge | 18,6 | 18,5 |
| kleinste Zufriedenheit, schlechtester Lauf | 53,8 | 40,0 |
| Läufe mit Reparatur nach mehr als 72 h | 1 | 4 |
| Läufe mit hungrigem Handwerker (über 120 min unter 10) | 1 | 2 |

Ein Lauf kann beides verletzen (Seed 5 nachher). Kein Mieter kündigt oder zieht aus.

- **Endhash bei Seed 1, den die CI rechnet:** `mini_56_tage_gebraucht` `4e696a90b4c12160` →
  `184cd7573eaac351`, ohne #230 `d763eae9137bb6c1` → `184cd7573eaac351`. Grund: Ausfälle in Haus A
  werden 22 h später vergeben, zuerst an Tag 14. Alle 15 Erwartungen bleiben erfüllt.
  `mini_56_tage` bleibt bei `03fba5fea5f7eafd`.
- **Snapshots** ändern sich keine.
- **Über 72 h:** 72,6 bis 74,5 h auf den Seeds 5, 40, 43 und 84, vorher 74,0 h auf Seed 49. Die
  Meldung kam am Freitagmorgen oder am Samstag, und der einzige Handwerker hatte andere Aufträge
  zuerst. Es trifft auch Haus C (Seed 43) und den Kiosk (Seed 49).
- **Hunger des Handwerkers:** 1 → 2 von 96 Läufen sind zu wenige, um eine Wirkung der Politik zu
  belegen.
- **Geldband** (Notiz 0048): Es hält auf allen 96 Seeds. Der kleinste Wochenwert sinkt über die
  Seeds 1–72 von 11.083 € auf 10.954 € und über alle 96 von 10.946 € auf 10.944 €; der größte bleibt
  bei 12.159 €. Auf Seed 72 fehlt in der Woche eine Pendlerschicht mehr (128 €), wegen einer
  Erkältung. Die Regel aus 0048 gäbe jetzt 10.700 € als Untergrenze, gebaut bleiben 10.800 €
  (Frage 10). In `mini_56_tage` sind auf 24 Seeds alle Wochenwerte gleich.
- **`heizung_startwohnung`** gibt mit `owners` im Szenario und mit der neuen Voreinstellung denselben
  Report, Endhash `65c015f8a5ebbcf1`.

## Alternativen

- **Nachrichten aus den Zeitleisten** (`RentEvents`, `MaintenanceEvents`) ablesen: Sie verdrängen
  und stehen nicht im Speicherstand. Nach dem Laden fehlte die Mahnung.
- **Melden nur am Objekt:** Der Spieler müsste zum Melden im Kalten stehen. Von überall ist es wie ein Anruf.
- **Eigener Eigentümer nur für die Startwohnung:** Die Nachbarn blieben unberührt, aber zwei Vermieter in
  einem Haus passen nicht zum Kauf ganzer Gebäude. Bleibt möglich (Frage 6).
- **Grenze von 72 h anheben:** Sie bleibt. Ein seltener Verstoß soll sichtbar sein.

## Vorläufig, Fragen an Peter

1. **Von wo aus melden?** Vorläufig von überall. Empfehlung: so lassen.
2. **Defekt sofort im Postfach, auch wenn er nicht zu Hause ist?** Vorläufig ja. Empfehlung: so
   lassen, sonst verpasst er ihn.
3. **Miete auch bei pünktlicher Zahlung melden?** Vorläufig ja, einmal je Woche; Nachzahlungen
   nicht, die kämen täglich. Empfehlung: so lassen.
4. **Obergrenze 50, und ohne gelesene fällt die älteste ungelesene weg?** Das Issue regelt nur
   gelesene. Vorläufig ja, sonst wüchse das Postfach unbegrenzt. Empfehlung: so lassen.
5. **Reparatur selten nach mehr als 72 h hinnehmen?** Mit main 4 statt 1 von 96 Läufen im gebrauchten
   Viertel, um höchstens 2,5 h. Vorläufig ja, die Grenze bleibt bei 72 h, und CI (Seed 1) ist grün.
   Empfehlung: so lassen. Eine andere Änderung am Tagesablauf kann Seed 1 treffen; dann hilft eher
   eine längere Samstagsschicht als eine höhere Grenze.
6. **Doppelt so viele Erkältungen im gebrauchten Viertel hinnehmen?** Rund 8,5 statt 4,4 in 56
   Tagen, bei 30 Bewohnern. Vorläufig ja. Empfehlung: so lassen. Die Alternative ist ein eigener
   Eigentümer nur für die Startwohnung.
7. **Ist Lesen ein Lebenszeichen?** Vorläufig nein: Wer in der Schlange nur Nachrichten liest,
   verliert nach der Frist den Platz. Empfehlung: so lassen. Melden
   zählt dagegen wie jede andere Eingabe. Mit der Anzeige (Nachtrag): Blättern zählt nicht, Drehen
   und Gehen schon, und die Warnung vor dem Verfall bleibt neben dem Postfach sichtbar.
8. **Nachricht „Reparatur“, auch wenn er selbst repariert?** Vorläufig ja. Heute kann er das nicht;
   es stellt sich erst mit eigenen Reparaturen. Empfehlung: dann entscheiden.
9. **Meldung nach der Räumung?** Vorläufig ohne Wirkung, er hat keine Wohnung mehr. Ob ein
   liegengebliebener Befehl beim Rückweg verfällt, regelt #171.
10. **Untergrenze des Geldbands im gebrauchten Viertel?** Die Regel aus 0048 gäbe 10.700 € statt
    10.800 €. Vorläufig 10.800 €: Alle 96 Seeds halten sie ein, und seltene Wochen mit vielen
    Kranken werden dort erklärt, nicht eingerechnet. Empfehlung: so lassen.

## Folgen

- Teil B zeigt Postfach, Meldung und nächste Fälligkeit an, ohne neue Regeln.
- Report: `post_neu,<art>` und `post_ungelesen`, nur in Szenarien mit Spieler. `post_neu` zählt, was am
  Tagesende noch im Postfach liegt.
- Eine Meldung bleibt möglich, ohne dass jemand kommt: Bei der Politik „nie“ gibt es keine Frist.
- Wer die 24 h ändert, muss `heizung_startwohnung` und den Kettentest nachziehen.
- Tests, die eine schnelle Reparatur in Haus A brauchen, setzen `owners` jetzt selbst.

## Nachtrag: Anzeige in `city_view` (Teil B, 2026-12-27)

Nur die Ansicht ändert sich: kein neuer Zustand, kein Hash, kein Speicherformat. Melden und Lesen
gehen als Intents über den Takt (Notiz 0040) und spielen sich ohne Abweichung nach.

- **Oben links:** Uhr, Tempo, Kasse und Getragenes wie bisher, darunter fünf Balken: Hunger, Durst,
  Blase, Energie, Hygiene. Knapp ist gelb, kritisch rot mit „!“ und dunkelrotem Grund; das „!“ hilft
  auch, wenn man Rot schlecht sieht. Nichts blinkt. Status-Effekte und neue Nachrichten stehen nur
  da, wenn es welche gibt.
- **Schwellen** folgen der Kurve, die auch die Bewohner treibt: knapp ab Dringlichkeit 0,5, kritisch
  ab 0,8.
- **Knappe Hygiene** wird erst bei null kritisch. Ein knapper Balken bleibt deshalb mindestens 6 %
  breit (3 px), sonst wäre zuletzt kein Gelb mehr zu sehen.
- **Abweichung vom Projektplan** („HUD und Telefon“): Status-Effekte stehen als Text mit Restdauer da,
  nicht als Symbol mit Intensität, denn Issue #165 verlangt die Restdauer. Das Telefon ist vorerst das
  Postfach (Frage 12).
- **Restdauer:** Eine Erkältung heilt je nach Wärme, Schlaf und Arbeit verschieden schnell, deshalb
  „noch etwa 3 Tage“. Bei Erschöpfung zählt der fehlende Schlaf: „noch 6 h Schlaf“.
- **Bildmitte:** Unter dem Fadenkreuz steht entweder das Angebot oder die laufende Interaktion. Hinweise zu
  Pause und Zeitraffer stehen unter dem Kompass, dort auch die Einblendung bei neuer Post.
- **Postfach (`P`):** ein Kasten rechts neben dem Blick. Pfeil hoch und runter wählen, Eingabe meldet den
  gewählten Mangel, `P` schließt. Beim Öffnen ist der erste ungemeldete Mangel gewählt; Melden heißt
  also `P`, Eingabe. Gehen, Umsehen und Handeln bleiben möglich.
- **„Die Reparatur ist beauftragt“** steht nur da, wenn es den Auftrag gibt. Ist die Frist vorbei und
  fehlt dem Eigentümer das Geld oder dem Viertel der Handwerker, heißt es „Noch ist niemand
  beauftragt“.
- **Offene Miete trotz Geld in der Kasse:** Abgebucht wird nur, was über dem Grundbedarf liegt
  (`rent.keep_per_member`). Zur offenen Miete und zur Mahnung steht deshalb „Die ersten 150,00 € bleiben
  dir zum Leben“ (Frage 19).
- **Gelesen** ist beim Schließen alles bis zur neuesten Nachricht. In der Pause nimmt die Simulation
  nichts an: „Gelesen“ geht danach hinaus, eine Meldung wird mit Hinweis abgewiesen.
- **Entwicklerzeilen** (sichtbar, LOD, Tick, Festhänger) stehen mit Spieler nur hinter `F7`, auch in
  Aufnahmen. Schilder von Bewohnern und Möbeln unter einem Kasten fehlen.
- **Aufnahmeserien** kennen `melden` und `postfach auf|zu`. Antwort und Einblendung stehen im Bild so
  lange, wie sie bei 1× stünden (60 und 90 Spielsekunden). Wird eine Meldung abgelehnt oder antwortet
  niemand (nach der Räumung), endet die Serie mit dem Grund.
- **Ohne Spieler** gibt es nichts davon; nur im Fenster steht der Hinweis zu Pause und Zeitraffer
  jetzt oben.
- **Bilder:** `crates/city_view/shots/anzeige.txt`, zehn Bilder über neun Tage.

**Grenze:** Ausgelegt ist die Anzeige für Fenster ab 1280 px Breite. Darunter kann der offene Kasten das
Angebot, den Fortschritt und die Antwort am rechten Rand überdecken, unter 1008 px auch den Rand der
Spalte unter dem Kompass. Unter 1440 px gilt das auch für die längsten Zeilen an einem Möbel im
Nebenraum („… – nicht in diesem Raum“). Das Fadenkreuz bleibt ab 800 px frei.

**Zur Mietvorschau:** Nach einer Meldung zeigt sie die Minderung, als bliebe der Mangel bis zur Fälligkeit,
deshalb „voraussichtlich“. Kommt die Reparatur vorher, steigt der Betrag wieder. In der Bildserie
stehen erst 93,82 €, abgerechnet werden 124,25 €.

### Nachtrag 2027-01-01 (#176)

**Festgelegt (Peter, 2027-01-01):**

- **Kaputtes sagt es am Fadenkreuz:** An einem kaputten Objekt seiner Wohnung steht „Heizkörper · kaputt ·
  P melden“, nach der Meldung „kaputt, gemeldet“. Gehört ihm das Haus, steht nur „kaputt“.
- **Die Tastenzeile unten links** nennt zu Fuß „WASD gehen · E nutzen · P Postfach · H Tasten“ statt
  Beobachter und Arbeitslicht. Ohne Spieler bleibt sie, wie sie war.
- **Die Weglinie** eines Bewohners gibt es nur im Beobachter.
- **Das Postfach öffnet auf der dringendsten Nachricht,** etwa der Kündigung.

Die Reihenfolge dazu ist vorläufig: der ungemeldete Mangel im Fadenkreuz, die neueste ungelesene Nachricht in
Rot, ein ungemeldeter Mangel, ein offener im eigenen Haus, die neueste ungelesene in Gelb, sonst die neueste.
Gelesenes steht nie vorn, und eine Mahnung oder Kündigung nur, solange sie noch gilt.

### Vorläufig, Fragen an Peter

11. **`P` für das Postfach, Pfeile und Eingabe darin?** Vorläufig ja, alles geht ohne Maus. Pfeil hoch und
    runter neigen solange den Blick nicht. Der Autopilot (#167) bekommt `O`. Empfehlung: so lassen.
12. **Balken statt Zahlen, und nur die fünf Bedürfnisse, die man täglich stillt?** Vorläufig ja; Komfort,
    Soziales und Spaß fehlen. Kritisches trägt „!“ und dunkelroten Grund. Status-Effekte stehen als Text
    mit Restdauer statt als Symbol mit Intensität, und das Telefon des Projektplans ist vorerst das
    Postfach. Empfehlung: so lassen.
13. **Ab wann ist ein Bedürfnis knapp oder kritisch?** Vorläufig nach der Kurve der Bewohner, etwa Hunger
    ab 40 und 22. Der erste Morgen beginnt dann mit rotem Durst. Empfehlung: so lassen.
14. **Gilt beim Schließen alles als gelesen?** Vorläufig ja, sonst müsste man jede Nachricht einzeln
    anwählen. Empfehlung: so lassen.
15. **Läuft das Spiel weiter, während das Postfach offen ist?** Vorläufig ja; anhalten geht mit der
    Leertaste. Empfehlung: so lassen.
16. **Hinweis zu Pause und Zeitraffer unter dem Kompass statt in der unteren Bildhälfte?** Vorläufig ja, die
    Mitte bleibt frei. Empfehlung: so lassen.
17. **Entwicklerzeilen nur noch hinter `F7`, auch „Festhänger“ und auch in Bildern mit Spieler?**
    Vorläufig ja. Empfehlung: so lassen.
18. **Einblendung sechs Sekunden, ohne den Zeitraffer zu beenden?** Vorläufig ja, die Einblendung selbst
    beendet nichts. Bei Mahnung, zweiter Mahnung, Kündigung, Räumung und Defekt endet er nach der Regel aus
    Notiz 0059 (dort Frage 5), bei Miete, Sozialleistung und Reparatur nicht. Empfehlung: so lassen.
19. **Soll das Postfach erklären, warum die Miete trotz Geld in der Kasse offen bleibt?** Vorläufig ja, mit
    einem Satz bei der offenen Miete und bei der Mahnung. Selbst zahlen geht erst mit dem Zahlen-Knopf
    (#171). Empfehlung: so lassen.
