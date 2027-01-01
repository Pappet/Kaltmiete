# 0097 – Reparatur im eigenen Haus

- **Status:** vorgeschlagen, sechs Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 5 (M5, Aufgabe 5.3)
- **Ergänzt:** 0028 (Eigentümer und Handwerker), 0064 (Gelegenheitsjobs), 0093 (Hauskauf)
- **Bezug:** 0010 (Waren), 0047 (Zufriedenheit), 0057 (Postfach), 0058 (Autopilot), 0081 (Tragen)

## Kontext

Nach dem Kauf bestellte bis hierher der Handwerker sich von selbst, 24 Stunden nach jeder Meldung und auf
Kosten des Spielers (Notiz 0093). Das war eine Zwischenlösung. Jetzt entscheidet der Spieler.

## Entscheidung

### Erfahren

- Die Mieter melden wie immer, sobald sie einen Mangel bemerken. Die Meldung kommt beim Spieler als Post an und
  hält den Zeitraffer an.
- In einer leeren Wohnung und im Treppenhaus meldet niemand. Dort erfährt er es sofort, sonst bliebe der Mangel
  für immer verborgen.
- Alle Mängel, von denen er weiß, stehen im Postfach unter denen seiner Wohnung, auch die von vor dem Kauf.
  Mehr gibt es nicht; die volle Kette der Mietermeldungen ist 5.5.

### Entscheiden

Im Postfach, von überall (`Intent::DecideRepair`). Nur für bekannte Mängel in seinem Haus.

| | Handwerker (Eingabe) | selbst (`J`) |
| --- | --- | --- |
| kostet | den Festpreis, Heizung 79 € | Ersatzteil 8 €, einmal Werkzeug 15 € |
| bezahlt wird | nach der Reparatur | im Kiosk |
| braucht | so viel freies Geld auf dem Konto | Weg, 20 bis 75 min Arbeit |

- **Der Handwerker** ist ein gewöhnlicher Auftrag mit dem Spieler als Auftraggeber (`craft::place_order`). Was er
  schon beauftragt hat, zählt beim nächsten Auftrag als ausgegeben.
- **Selbst** nimmt er sich höchstens einen Mangel vor. Ein neues Vorhaben ersetzt das alte.
- **Umentscheiden** geht, bis der Handwerker zugeteilt ist, und kostet nichts.
- **Tut er nichts,** bleibt der Mangel. Minderung, Zufriedenheit und Auszug wirken wie bei jedem Vermieter. Ohne Geld
  lehnt der Auftrag ab, und alles bleibt offen. Mit einem Gelegenheitsjob hat er 20 € und damit Ersatzteile für zwei
  Reparaturen. Eine Sackgasse gibt es nicht.

### Selbst reparieren

- Er nutzt dieselben Interaktionen wie der Handwerker (`repair.*`): Werkzeug dabei, ein Ersatzteil wird verbraucht,
  Ergebnis 55 bis 95 von 100. Der Herd geht damit auch, für ihn gibt es keinen Gelegenheitsjob. Bricht er ab, behält er
  das Ersatzteil.
- **Zutritt** nach der Regel der Gelegenheitsjobs (Notiz 0064): Das Vorhaben öffnet ihm diese eine Wohnung, und dort
  darf er nur reparieren. Mit dem letzten Handgriff ist die Tür wieder zu. Auch in seine leere Wohnung kommt er nur so.
- **Vom Gelegenheitsjob getrennt:** Beides geht nebeneinander, und der Job bekommt weiter gestelltes Werkzeug und Lohn.
  Ein Vorhaben hat keine Frist, hängt nicht am Brett und bringt keinen Lohn.
- Die Ladeprüfung erlaubt dem Spieler `MayModify` jetzt auch ohne Gelegenheitsjob, aber nur mit Werkzeug und Ersatzteil.

### Autopilot

Alle 5 Minuten bestellt er für jeden bekannten Mangel den Handwerker, den ältesten zuerst, sobald das Geld für den
Auftrag reicht. Eine Reserve hält er nicht: Mit 150 € Vorbehalt warteten Mieter in den schlechten Wochen aus Notiz 0099
(Seed 2) 181 Stunden auf ihren Herd. Das gilt auch für das, was der Spieler sich vorgenommen hat, außer er ist gerade
dabei. Selbst reparieren kann der Autopilot nicht.

### Rückgabe des Hauses

Repariert er gerade, bricht das ab. Seine Aufträge ohne zugeteilten Handwerker sind zurückgezogen. Einen zugeteilten
zahlt er noch, wie der Verkäufer beim Kauf. Aufträge für seine Mietwohnung bleiben. Um gemeldete Mängel kümmert sich
wieder der Verkäufer, mit seiner vollen Frist ab der Rückgabe; was schon vor dem Kauf gemeldet war, behält seine alte.

### Zustand

- Neu sind `House::own_repair` und die Nachrichten `HouseDefect` (23) und `HouseRepaired` (24). Ein Auftrag ist ein `Job` wie
  bisher. Das Vorhaben steht nur im Hash, wenn es eins gibt: Ohne Spieler und mit Haus ohne Vorhaben ändert sich nichts.
- Spielstände aus 0093 laden. Ein Auftrag, der dort schon vergeben ist, läuft weiter. Eine laufende Frist bestellt nicht
  mehr, der Mangel steht dann zur Entscheidung im Postfach.
- `DecideRepair` gibt es auch im Nachspielprotokoll und in Szenarien.

## Alternativen

- **Entscheidung am kaputten Objekt:** Er käme ohne Zutritt nicht hin, und der Zutritt soll erst aus der Entscheidung folgen.
- **Hausschlüssel für den Eigentümer:** einfacher, aber dann stünde er jederzeit in fremden Wohnungen. Das wäre eine
  neue Regel neben der von Notiz 0064.
- **Als Gelegenheitsjob am Brett:** Dann gälte die Frist bis 20:00, und es bliebe bei einem Mangel am Tag.

## Vorläufig, Fragen an Peter

Gebaut ist überall die Empfehlung.

1. **Was macht der Autopilot?** Empfehlung: Handwerker, sobald das Geld reicht, auch wenn das Konto danach leer ist.
   Alternativen: eine Reserve behalten, dann warten Mieter länger, oder nichts bestellen, dann ziehen im Zeitraffer
   Mieter aus.
2. **Zahlt er, was er bestellt hat?** Das Geld ist nur für weitere Aufträge vorgemerkt. Gibt er es vorher anders aus,
   ist die Reparatur umsonst, wie heute schon bei jedem Haushalt. Empfehlung: vorerst so lassen; strenger wäre, beim
   Bestellen zu zahlen.
3. **Hält jede Meldung den Zeitraffer an?** Empfehlung: ja, wie ein Mangel in der eigenen Wohnung.
4. **Nur ein eigenes Vorhaben zugleich?** Empfehlung: ja, wie beim Gelegenheitsjob.
5. **Erfährt er von Mängeln in leeren Wohnungen sofort?** Empfehlung: ja, bis es einen Rundgang oder Neuvermietung gibt.
6. **Tasten Eingabe und `J`?** Empfehlung: ja. `R` ist schon das Ausruhen.

## Folgen

- **5.4:** Zieht jemand in eine Wohnung mit offenem Mangel, meldet er ihn beim Einzug (Notiz 0098). Es bleibt bei der
  einen Post, und was der Spieler entschieden hat, gilt weiter.
- **5.5:** baut auf `HouseDefect` auf und prüft Minderung und Auszug im Ganzen.
- **5.7:** Der Autopilot kann ein Haus schon halten, kaufen noch nicht.
