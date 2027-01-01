# 0100 – Mieter im Haus des Spielers: Minderung, Warnung, Kündigung, Auszug

- **Status:** vorgeschlagen, vier Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 5 (M5, Aufgabe 5.5)
- **Ergänzt:** 0031 (Mietverträge), 0047 (Zufriedenheit), 0093 (Hauskauf), 0097 (Reparatur), 0098 (Neuvermietung)
- **Bezug:** 0057 (Postfach), 0059 (Zeitraffer), 0080 (Auszug), 0099 (Anrechnung auf die Sozialleistung)

## Kontext

Vernachlässigt der Spieler sein Haus, soll er es in klaren Schritten merken. Minderung, Zufriedenheit, Kündigung und
Auszug rechnet die Simulation schon für jeden Vermieter gleich, auch für ihn. Er erfuhr davon aber nichts: Weniger
Miete stand nur im Rückblick, und eines Tages war die Wohnung leer.

## Entscheidung

**Keine neue Regel, nur Post.** Alle Schwellen und Fristen stehen unverändert in `balance.ron` (Notiz 0047). Je Schritt
gibt es einen Brief:

| Schritt | Brief | wann | hält den Zeitraffer an |
| --- | --- | --- | --- |
| Meldung | `HouseDefect` (Notiz 0097) | wenn der Mieter den Mangel bemerkt | ja: Er entscheidet |
| Minderung | `RentReduced` (25): Betrag und Grund | am ersten Zahltag mit weniger Miete | nein: Von dem Mangel weiß er schon |
| drohender Auszug | `TenantUnhappy` (26): Termin der Kündigung | am ersten Tag unter 25 Punkten | ja: Jetzt hilft eine schnelle Reparatur noch |
| Kündigung | `TenantLeaves` (27): Auszugstag | vom Mieter oder wegen Rückstands | nein: Ändern kann er nichts mehr |
| Auszug | `TenantMovedOut` (28): Wohnung leer, Kaution | um 08:00 am Auszugstag | ja: Er kann neu inserieren |

- **Nicht doppelt:** Die Minderung meldet sich je Mangel einmal, auch wenn sie Wochen dauert und der Betrag nach der
  ersten, angebrochenen Woche steigt. Sind mehrere Dinge kaputt, nennt der Brief das mit dem höchsten Satz.
- **Die Warnung** kommt nur wieder, wenn der Wert sich erholt hat und neu unter 25 fällt. Der Termin gilt, falls sich
  nichts bessert.
- **Auszug und leere Wohnung** sind ein Brief. Er gilt auch für eine Räumung wegen Mietrückstands.
- **Mit dem Kauf** erfährt er, wenn ein Mieter schon gekündigt hat oder unzufrieden ist.
- **Seine eigene Wohnung** ist nicht gemeint, auch nicht, wenn sie im eigenen Haus liegt.

### Geld

- **Kaution:** deckt zuerst den Rückstand und geht an den Spieler, der Rest an den Mieter. Was sie nicht deckt, bleibt
  unbezahlt und steht im Brief. Tests prüfen alle drei Beträge auf den Cent.
- **Sozialleistung:** Notiz 0099 rechnet die gebuchten Mieten an. Eine geminderte Miete zählt dort deshalb von selbst
  nur mit dem, was ankam; die Kaution zählt nicht. Der Test `mieter` rechnet jeden Zahltag nach.

### Zustand

Nur die vier Nachrichtenarten sind neu. Ohne Spieler ändert sich kein Hash, mit Spieler nur, wenn ein solcher Brief kommt.

## Messung

`crates/city_headless/tests/mieter.rs`, Seeds 1 bis 5, vorher festgelegt. Kauf am Dienstag, am Mittwoch gehen die
Heizung in C1 und der Herd in C2 kaputt. Tage zählen ab 0 wie in Notiz 0047. Alle Seeds verlaufen gleich.

| | Ausfall | Minderung | Warnung | Kündigung | Auszug | Mieten bis dahin |
| --- | --- | --- | --- | --- | --- | --- |
| Heizung, C1 | Tag 2 | Tag 7 | Tag 8 | Tag 14 | Tag 21 | 143,31 · 110,40 € |
| Herd, C2 | Tag 2 | Tag 7 | Tag 9 | Tag 15 | Tag 22 | 155,66 · 139,20 · 139,20 € |

Voll wären es 168 € je Woche. Gepflegt, mit dem Handwerker des Autopilots, bleiben beide Mieter, zahlen sechsmal voll, und
es kommt keiner dieser Briefe.

**Noch zu retten:** Wer gleich nach der Warnung den Handwerker ruft, behält den Mieter, beim Wasserhahn und bei der Heizung.
Wartet er bei der Heizung noch drei Tage, kündigt der Mieter trotz der Reparatur: Der Wert steigt nur um 6 Punkte am Tag.
Die Warnung kann auch vor der ersten geminderten Miete kommen, weil die nur montags fällig ist.

## Alternativen

- **Jede Woche ein Brief über die Minderung:** dreimal dieselbe Nachricht. Die Beträge stehen im Rückblick.
- **Eine frühere Warnung, etwa unter 50 Punkten:** Darunter fällt der Wert auch bei Reparaturen, die nur langsam sind.
  Das wäre eine neue Schwelle neben der von Notiz 0047.
- **Die Zufriedenheit jederzeit zeigen:** gehört in die Ansicht der Vermietung (5.4 B).

## Vorläufig, Fragen an Peter

Gebaut ist überall die Empfehlung.

1. **Reicht die Warnung am ersten Tag unter 25 Punkten?** Empfehlung: ja, die Meldung des Mangels ging ihr schon voraus. Bei
   der Heizung muss er danach schnell sein.
2. **Halten nur Meldung, Warnung und Auszug den Zeitraffer an?** Empfehlung: ja, dort kann er etwas tun.
3. **Nur ein Brief je Mangel zur Minderung?** Empfehlung: ja.
4. **Erfährt er beim Kauf von gekündigten Mietern?** Empfehlung: ja, aber erst danach. Strenger wäre ein Hinweis schon im
   Angebot.

## Folgen

- **5.8:** Die Szenarien „Vernachlässigtes Haus“ und „Gepflegtes Haus“ können die Briefe im Report zählen
  (`mietminderung`, `mieter_unzufrieden`, `mieter_gekuendigt`, `mieter_ausgezogen`).
