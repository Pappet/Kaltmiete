# 0063 – Feste Stelle als Aushilfe in der Bäckerei

- **Status:** vorgeschlagen, fünfzehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-29
- **Phase:** 4 (M4, Aufgabe 4.6, Issue #168)
- **Ergänzt:** 0030 (Kunden-Slots), 0050 (Der Spieler als Agent), 0058 (Autopilot),
  0059 (Zeitraffer), 0060 (Szenario-Start), 0061 (Kassieren)
- **Bezug:** 0019 (Geld), 0045 (Krankmeldung), 0051 (Speicherstand), 0057 (Postfach),
  0062 (Tagesrückblick)

> **Ergänzt durch Notiz 0076 (2026-12-31):** Gutes Kassieren bringt bis zu 10 % mehr Lohn je Schicht.

## Kontext

Der Spieler braucht regelmäßig Geld. Bisher bekommt er nur Sozialleistung, und kassieren darf er
nur an der einen Theke, die das Szenario ihm gibt. Der Betrieb darf sich durch eine offene Stelle
nicht ändern, solange sie niemand hat. Die Zahlen sind Empfehlungen aus Frage 7 in #178.

## Entscheidung

### Bewerben und kündigen

- Die Stelle steht als `openings` am Betrieb in `businesses.ron`: Rolle, nötige Anwesenheit,
  Verwarnungen, Sperrfrist. Schichten, Aufgaben und Lohn stehen in der Rolle `bakery_helper`.
  Bewohner bewerben sich nicht.
- Beides sind Interaktionen an der Theke (`job.apply`, `job.quit`, 2 min) am Kundenplatz, also nur
  zur Öffnungszeit. „Bewerben“ steht nur da, solange er keine Stelle hat, „kündigen“ nur bei
  seinem Betrieb. Beides wählt nur `Q`, damit nach dem Bezahlen nicht das nächste `E` eine Bewerbung
  beginnt. Die Bewerbung ist nur vorgewählt, wenn es beim Hinsehen dort nichts anderes gibt.
- Die Zusage kommt sofort. Die erste Schicht ist am nächsten Arbeitstag, nie am selben Tag.

### Schicht und Lohn

- Montag bis Freitag 07:00–13:00, ohne Abweichung.
- **Anwesend** ist er, solange er irgendwo in der Einheit des Betriebs ist. Gezählt wird in Ticks.
- **Lohn:** Wochenlohn (265 €) mal Anwesenheit durch die Schichtzeit der Woche, je Schicht auf den
  Cent gerundet; eine volle Schicht gibt 53 €. Er kommt montags um 08:00 mit dem Lohnlauf vom Konto
  der Bäckerei. Die Schicht vom selben Montag zählt zur nächsten Woche.
- **Fehlschicht:** weniger als die Hälfte der Schicht. Dafür gibt es eine Verwarnung, mit der
  dritten kündigt der Betrieb und nimmt sieben Tage lang keine Bewerbung an. Die Frist endet mit dem
  Beginn des siebten Tages danach; Texte nennen nur den Tag („frühestens in 3 Tagen wieder“). Bezahlt wird die
  kurze Zeit trotzdem.
- **Krankgemeldet** hat er keine Schicht: kein Lohn, keine Verwarnung, keine Personalrechte. Das
  entscheidet die Regel der Bewohner (Notiz 0045).
- **Kündigt er selbst,** wird die angebrochene Schicht bezahlt. War er bis dahin weniger als die Hälfte
  der vergangenen Schichtzeit da, zählt sie als Fehlschicht, sonst umginge kündigen und neu bewerben
  jede Verwarnung. Verwarnungen bleiben stehen.

### Eine Regel für Personalrechte

`job::staff_role` sagt, welche Rolle **jetzt** Personalrechte gibt. Türen, Theken, Aktionswahl und
die Kasse aus Notiz 0061 fragen sie.

- Bewohner: immer, wie bisher.
- Spieler: ab `shift_lead_minutes` (60) vor der Schicht bis zu ihrem Ende. Von Hand ist er mit
  unbezahlter Ware Kunde.
- Die Theke aus dem Szenario (`till`) bleibt als zweite Quelle in `till::covers` für die Vorlage
  im Kiosk.

Was er tun soll und wann er losgeht, folgt weiter aus der Rolle allein.

**Kunden-Slots** (Merkposten E2 b aus Notiz 0030): Die Regel steht jetzt im Vertrag.
`check_contract` lehnt einen Kunden-Slot für jeden ab, für den gerade keine Kundenzeit ist, auch
für Personal. Geprüft wird bei der Wahl, nicht noch einmal während der Ausführung. An der Auslage ist er
vor der Öffnung also kein Kunde und liest „geschlossen“.

### Der Betrieb rechnet nicht mit ihm

In `BusinessStaff` und beim Melden von Defekten kommt er nicht vor. Öffnungszeit, Kundenfenster
und Bestellung hängen allein an den Bäckern; fehlt er, bedienen sie wie ohne ihn.

- **An der Theke:** Von Hand löst er mit `E` einen Bäcker ab, der dort nur aufräumt (Notiz 0061).
  Im Autopilot halten die Bäcker ab dem Vorlauf die erste Theke für ihn frei. Ohne das stünden
  oft beide an den Theken, und er fände keine Arbeit und bliebe zu Hause. Kommt ein Kunde und er
  ist nicht da, bedient dort wie immer ein Bäcker.
- „Kunde wartet“ ruft zuerst die Aushilfe, wenn sie so frei ist wie ein Bäcker. So wird
  weiter gebacken.
- Mit der Schicht endet sein Dienst an der Kasse. Wen er gerade bedient, der bezahlt noch.

### Autopilot und Zeitraffer

Mit der Stelle bekommt der Spieler Rolle und Tagesplan wie ein Bewohner. Der Autopilot steht danach
auf, geht zur Schicht und arbeitet sie ab. Ohne Stelle bewirbt er sich (Notiz 0065). Der Zeitraffer hält wie in Notiz 0059 im Vorlauf; wer
dann weiter vorspult, dem hält er noch einmal zum Beginn. Verwarnung und Kündigung halten ihn an,
Zusage und Lohn nicht.

### Oberfläche

Keine neue dauernde Anzeige. An der Theke steht eine Zeile mehr, vier Arten Post kommen dazu
(Zusage, Lohn, Verwarnung, Kündigung), und zu Beginn und Ende der Schicht steht kurz eine Meldung da:
bis wann sie geht, ob er fehlt, was sie einbringt. Der Ausblick im Tagesrückblick beginnt mit einer Zeile
„Nächste Schicht“, in der Schicht mit „Deine Schicht läuft bis 13:00“.

### Zustand

| Typ | Inhalt |
| --- | --- |
| `Employment` (neu, am Spieler) | Stelle mit Betrieb, erstem Tag und laufender Schicht (Beginn, Ende, anwesend seit, Ticks davor); je Betrieb offener Lohn, Verwarnungen, Sperrfrist |
| `Role`, `DayPlans` am Spieler | gab es, hat er jetzt mit der Stelle |
| `Till` | Kasse aus dem Szenario darf fehlen; neu `at`, wo er im Dienst steht |
| `ActiveLapse.shift` | Schicht, von der er beim Beginn schon wusste |

Gespeichert wird alles davon; abgeleitet sind Rechte, freigehaltene Theke und Anzeige. Alte Stände
laden ohne die neuen Felder. Solange er nie eine Stelle hatte, steht nichts davon im Hash; danach bleibt
`Employment` darin, auch ohne Stelle.

### Balance

Die Laufkundschaft der Bäckerei steigt von 260 € auf 290 € je Öffnungstag.
`walk_in_covers_wages_and_goods` rechnet offene Stellen mit und wäre sonst rot. Das ist die einzige
Änderung, die ein Viertel ohne Spieler sieht (`--check-determinism --days 3`, mit und ohne `--nav grid`):

| Tag | 260 €, vor und nach dieser Notiz | 290 € |
| --- | --- | --- |
| 1 | `a1c5f6dc60195453` | `b03116d947376148` |
| 2 | `caae9df5260ff37f` | `5bf117e410e350be` |
| 3 | `c735f971e5604eb6` | `33fc744c5df50829` |

Mit 260 € sind auch die Reports von `mini_7_tage`, beiden 56-Tage-Szenarien und
`zahlungsunfaehiger_mieter` byteweise gleich geblieben. Mit 290 € ändern sich darin nur Hash, Geldmenge,
Konto und Laufkundschaft der Bäckerei.

## Alternativen

- **Aushilfe als gewöhnliches Personal** (`staff_roles`): verworfen. Unbesetzt bliebe der Laden dann
  zu, besetzt hinge die Öffnung am Spieler.
- **Eigene Rechteregel für den Spieler neben `till`:** verworfen, das wären zwei Wahrheiten.
- **Lohn als Wochenlohn abzüglich Fehlzeit** wie bei den Bewohnern: verworfen. Er fängt mitten in der
  Woche an, und Minuten sollen zählen.
- **Bäcker weichen im Autopilot im selben Tick:** verworfen. Der Abgelöste steht näher an der Theke
  und nähme sie sofort wieder.

## Folgen

- Vorlagen: `schichtbeginn` hat jetzt eine Stelle, neu ist `bewerbung`. Startwert `job` im Szenario.
- Szenario `aushilfe_8_tage` für CI.
- **Mit Aushilfe hat ein Bäcker weniger zu tun:** Es sind drei Leute für zwei Theken und einen Ofen.
  Sind die Auslagen voll, wartet einer in der Backstube. `ShiftAttendance` (90 % beschäftigt)
  verlangt mit ihr von den Bäckern deshalb nur 20 % (Notiz 0065); auf Seed 1 waren es an einem Tag nur 52 %, gemessen, bevor die Theke
  freigehalten wurde.
- Merkposten für Teil B von #169 (Bonus) und #170 (Vertretung): Beide setzen an `Record.owed` an.

### Messung

Acht Tage, Seeds 1 / 2 / 3 (2026-12-29):

| Lage | Kunden an den Theken | davon bei ihm | gebackene Stück | Lohn |
| --- | --- | --- | --- | --- |
| keine Stelle | 75 / 76 / 81 | 0 | 343 / 346 / 351 | – |
| Aushilfe im Autopilot | 81 / 74 / 73 | 59 / 53 / 53 | 351 / 344 / 343 | je 265 € |
| hat die Stelle, kommt nie | 85 / 76 / 75 | 0 | 355 / 346 / 345 | –, nach drei Schichten gekündigt |

Acht Wochen mit Aushilfe, Seed 1: 265 € Lohn jede Woche, das Konto der Bäckerei geht von 5000 € auf
6338,10 €. Mit 260 € Laufkundschaft wären es 4898,10 €.

### Geprüft durch Tests

- `city_sim/src/player/job/tests.rs`: Bewerbung, Rechte an den Kanten, Kunde und Personal, Lohn auf den
  Cent, halbe Schicht auf den Tick, Krankheit, drei Fehlschichten, Sperrfrist, Kündigung, Kasse bis
  Schichtende, Zeitraffer, Plan im Autopilot, Termine des Ereignissprungs, voller Lauf gegen Ereignissprung.
- `city_sim/src/save/tests.rs`: Speichern im Vorlauf, in der Schicht, nach einer Fehlschicht und in der
  Sperrfrist; alte Stände.
- `city_headless/tests/stelle.rs` (Release): keine Stelle, Aushilfe im Autopilot, Aushilfe fehlt; je
  acht Tage auf Seeds 1–3 mit Öffnungszeit, Geld- und Warenerhaltung; acht Wochen Lohn.
- `city_view`: Angebot an der Theke, bewerben und kündigen nur mit `Q`, „geschlossen“ vor der Öffnung, Meldungen, Post und Zeile im Rückblick.

## Vorläufig, Fragen an Peter

1. **Zahlen:** 53 € je Schicht, 50 % Anwesenheit, drei Verwarnungen, sieben Tage Sperre, 290 €
   Laufkundschaft. Empfehlung: so ausprobieren.
2. **Lohn und Sozialleistung:** Der Lohn zählt als Einkommen. Unter 150 € in der Woche füllt die
   Sozialleistung auf, ab 150 € fällt sie weg. Eine volle Woche bringt also nur 115 € mehr als keine
   Arbeit, drei Schichten nur 9 €. Empfehlung: für den Prototyp so lassen und beim Spielen prüfen,
   ob sich Arbeit lohnt; sonst einen Freibetrag in die Balance nehmen.
3. **Miete gegen Lohn:** Die Wochenmiete (124,25 €) sind gut zwei Schichten. Empfehlung: passt.
4. **Anwesend heißt im Betrieb,** nicht an der Theke. Wer nur in der Backstube steht, bekommt vollen
   Lohn. Empfehlung: so lassen; die Leistung wertet #169 Teil B.
5. **Verwarnungen verfallen nicht,** auch nicht nach einer eigenen Kündigung, sonst wäre die ein
   Schlupfloch. Nach einer Kündigung durch den Betrieb beginnt er wieder bei null. Empfehlung: so
   lassen, oder eine nach vier Wochen ohne Fehlschicht streichen.
6. **Kündigen in der Schicht** zählt als Fehlschicht, wenn er bis dahin weniger als die Hälfte der Zeit da
   war. Empfehlung: so lassen.
7. **Die Zusage kommt immer und sofort.** Empfehlung: so lassen.
8. **Keine Kündigungsfrist** für beide Seiten. Empfehlung: so lassen (steht so im Issue).
9. **Krankheit meldet er nicht selbst,** sie gilt wie bei den Bewohnern. Zum Schichtbeginn steht es da.
   Empfehlung: so lassen.
10. **Personalrechte eine Stunde vorher,** derselbe Wert wie der Vorlauf des Zeitraffers. Empfehlung: so
   lassen.
11. **Der Zeitraffer hält zweimal,** im Vorlauf und zum Beginn. Das ändert Frage 12 aus Notiz 0059.
    Empfehlung: so lassen.
12. **Die Bäcker halten eine Theke frei,** wenn er im Autopilot kommt, und einer hat dann Leerlauf.
    Empfehlung: so lassen.
13. **Bewerben und Kündigen belegen zwei Minuten lang einen Kundenplatz.** Empfehlung: so lassen.
14. **Offener Lohn verfällt,** wenn er seine Wohnung verliert und damit aus dem Spiel ist. Empfehlung:
    mit #171 klären.
15. **Kein Ruf beim Arbeitgeber.** Empfehlung: gehört nicht hierher.
