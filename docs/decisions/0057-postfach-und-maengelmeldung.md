# 0057 – Postfach des Spielers und Mängelmeldung

- **Status:** vorgeschlagen, neun Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-27
- **Phase:** 4 (M4, Aufgabe 4.3 Teil A, Issue #165)
- **Ergänzt:** 0028 (Meldekette und Politik der Eigentümer), 0050 (Spieler)
- **Bezug:** 0031 (Miete), 0045 (Erkältung), 0047 (Mietminderung), 0048 (Jahreslauf),
  0051 (Speicherstand)

## Kontext

Kriterium 9 des MVP verlangt: Die Heizung des Spielers fällt aus, er friert und erkältet
sich, er meldet den Mangel, und ein langsamer Vermieter repariert. Bisher meldete der
Spieler nichts, und `landlord_a`, der Vermieter der Startwohnung, reagierte nach 2 h.
Außerdem erfuhr der Spieler von Miete, Mahnung oder Ausfall nur aus Debug-Puffern, die
verdrängen und nicht gespeichert werden.

Diese Notiz regelt nur die Simulation. Die Anzeige ist Teil B von #165. Es gilt die
Empfehlung zu Frage 3 aus #178: melden schon mit 4.3 und `landlord_a` auf „sparsam“.

## Entscheidung

### Postfach

- `Mailbox` ist Zustand: im Hash, sobald es je eine Nachricht gab, und im Speicherstand.
  Ohne Spieler bleibt es leer und ändert keinen Hash.
- **Acht Arten:** Sozialleistung, Miete, Mahnung, zweite Mahnung, Kündigung, Räumung,
  Defekt, Reparatur. Jede entsteht genau einmal dort, wo das Ereignis passiert. Lohn und Schicht kommen
  mit #168 ans Ende des Enums, denn der Spieler hat noch keine Stelle.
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
  `ReportDefect` und `Choose`.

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

Je Seed ein Lauf vorher und nachher, nur `landlord_a` geändert. **Stand A** ist ohne #230 („Durst
zuerst“), **Stand B** ist dieser Zweig mit main (b621575, mit #230). Die CI rechnet B. In A
stammen die Seeds 25–96 aus der Probe zum Entwurf, älter als Postfach und Meldung; die Seeds 1–24
sind auf diesem Zweig nachgerechnet und bytegleich.

| Szenario | Seeds | Läufe mit anderem Hash, A und B | Läufe mit Verstoß, vorher → nachher |
| --- | ---: | --- | --- |
| `mini_7_tage`, `maengel_7_tage`, `maengel_14_tage` | je 24 | 0, 0 | A und B: 0 → 0 |
| `mini_56_tage` | 24 | 5, 5 (frühestens ab Tag 53) | A und B: 1 → 1 (Leergut, Seed 4, nicht durch die Politik) |
| `mini_56_tage_gebraucht` | 96 | 96, 96 | A: 2 → 5, B: 2 → 5 |

Der Report von `mini_7_tage` und beiden Mängel-Szenarien bleibt bytegleich: In Haus A wird dort kein
Mangel gemeldet, sonst stünde eine andere Frist im Hash. In `mini_56_tage` wirkt die Politik erst in der letzten Woche.

`mini_56_tage_gebraucht`, Mittel je Lauf über 96 Seeds:

| Kennzahl | A vorher → nachher | B vorher → nachher |
| --- | --- | --- |
| Erkältungen | 4,3 → 8,6 | 4,4 → 8,5 |
| Krankmeldungstage | 1,6 → 2,1 | 1,7 → 2,1 |
| Lohnausfall | 148 € → 197 € | 155 € → 201 € |
| Mietminderung | 0 € → 0,86 € | 0 € → 1,16 € |
| Ausfälle | 20,4 → 20,3 | 20,3 → 20,3 |
| erledigte Aufträge | 18,7 → 18,5 | 18,6 → 18,5 |
| kleinste Zufriedenheit, schlechtester Lauf | 60,1 → 40,6 | 53,8 → 40,0 |
| Läufe mit Reparatur nach mehr als 72 h | 0 → 2 | 1 → 4 |
| Läufe mit hungrigem Handwerker (über 120 min unter 10) | 2 → 4 | 1 → 2 |

Ein Lauf kann beides verletzen (Seed 5 nachher). Kein Mieter kündigt oder zieht aus.

- **Endhash bei Seed 1, den die CI rechnet:** `mini_56_tage_gebraucht` A `d763eae9137bb6c1` →
  `184cd7573eaac351`, B `4e696a90b4c12160` → `184cd7573eaac351`. Grund: Ausfälle in Haus A werden
  22 h später vergeben. Der erste andere Tag ist Tag 14. Alle 15 Erwartungen bleiben erfüllt. `mini_56_tage` bleibt
  bei `03fba5fea5f7eafd`.
- **Snapshots** ändern sich keine.
- **Über 72 h** (B, nachher): 74,5 h (Seed 5), 74,4 h (Seed 43), 73,9 h (Seed 84) und 72,6 h (Seed 40), vorher 74,0 h
  (Seed 49). Außer bei Seed 40 war der Mangel an einem Freitagmorgen gemeldet. Am Samstag schaffte der
  einzige Handwerker zwei andere Aufträge, dieser kam erst am Montag dran. Bei Seed 40 kam die
  Meldung am Samstag, und am Montag gingen drei Aufträge vor. Es trifft auch Haus C (Seed 43) und
  schon vorher den Kiosk (Seed 49).
- **Hunger des Handwerkers:** 1 → 2 und 2 → 4 von 96 Läufen sind zu wenige, um eine Wirkung der
  Politik zu belegen.
- **`heizung_startwohnung`** gibt mit `owners` im Szenario und mit der neuen Voreinstellung denselben
  Report; Endhash `65c015f8a5ebbcf1`, in A und B gleich.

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
   verliert nach der Frist den Platz. Empfehlung: so lassen und mit der Anzeige prüfen. Melden
   zählt dagegen wie jede andere Eingabe.
8. **Nachricht „Reparatur“, auch wenn er selbst repariert?** Vorläufig ja. Heute kann er das nicht;
   es stellt sich erst mit eigenen Reparaturen. Empfehlung: dann entscheiden.
9. **Meldung nach der Räumung?** Vorläufig ohne Wirkung, er hat keine Wohnung mehr. Ob ein
   liegengebliebener Befehl beim Rückweg verfällt, regelt #171.

## Folgen

- Teil B zeigt Postfach, Meldung und nächste Fälligkeit an, ohne neue Regeln.
- Report: `post_neu,<art>` und `post_ungelesen`, nur in Szenarien mit Spieler. `post_neu` zählt, was am
  Tagesende noch im Postfach liegt.
- Eine Meldung bleibt möglich, ohne dass jemand kommt: Bei der Politik „nie“ gibt es keine Frist.
- Wer die 24 h ändert, muss `heizung_startwohnung` und den Kettentest nachziehen.
- Tests, die eine schnelle Reparatur in Haus A brauchen, setzen `owners` jetzt selbst.
