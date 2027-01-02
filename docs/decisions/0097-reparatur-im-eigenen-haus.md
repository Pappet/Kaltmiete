# 0097 – Reparatur im eigenen Haus

- **Status:** vorgeschlagen, neun Punkte festgelegt (Peter, 2027-01-01), zwei vorläufig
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
- **Leere Wohnungen** und das Treppenhaus meldet niemand. Dort kommt keine Post: Er entdeckt den Mangel, wenn er im
  selben Raum ist wie das kaputte Objekt, ohne Zufall. Ab dann weiß er davon und bekommt gleich eine Meldung auf dem
  Bildschirm. Übersieht er ihn, meldet ihn der nächste Mieter beim Einzug.
- **Seine leeren Wohnungen** darf er jederzeit betreten, aber dort nichts benutzen. Mit dem Einzug ist die Tür zu; steht er
  noch drin, kommt er hinaus. Für vermietete Wohnungen gilt weiter nur das Vorhaben.
- Alle Mängel, von denen er weiß, stehen im Postfach unter denen seiner Wohnung, auch die von vor dem Kauf.
  Mehr gibt es nicht; die volle Kette der Mietermeldungen ist 5.5.

### Entscheiden

Im Postfach, von überall (`Intent::DecideRepair`). Nur für bekannte Mängel in seinem Haus.

| | Handwerker (Eingabe) | selbst (`J`) |
| --- | --- | --- |
| kostet | den Festpreis, Heizung 79 € | Ersatzteil 8 €, einmal Werkzeug 15 € |
| bezahlt wird | auf Rechnung, Frist 3 Tage | im Kiosk |
| braucht | nichts, solange keine andere Reparatur unbezahlt ist | Weg, 20 bis 75 min Arbeit |

- **Der Handwerker** ist ein gewöhnlicher Auftrag mit dem Spieler als Auftraggeber (`craft::place_order_with`). Das Geld
  muss er noch nicht haben, siehe „Rechnung“.
- **Selbst** nimmt er sich höchstens einen Mangel vor. Ein neues Vorhaben ersetzt das alte.
- **Umentscheiden** geht, bis der Handwerker zugeteilt ist, und kostet nichts.
- **Tut er nichts,** bleibt der Mangel. Minderung, Zufriedenheit und Auszug wirken wie bei jedem Vermieter (Notiz 0100).

### Rechnung

- Eine Reparatur ist nie umsonst: Ist der Handwerker fertig, kommt die Rechnung als Post. Sie sagt auch, dass es repariert
  ist. Das gilt für jeden Auftrag des Spielers, auch für seine Mietwohnung.
- **Frist:** bis 08:00 nach drei vollen Tagen (`estate.bill_days`). So lange bucht niemand etwas ab. Er zahlt, wann er will, im
  Postfach mit Eingabe (`Intent::PayBill`), so viel, wie da ist, und darf dafür auch die letzten 150 € nehmen.
- **Nach der Frist** wird jeden Morgen um 08:00 abgebucht, nach Miete, Steuer und Rate. 150 € bleiben ihm.
- **Mahngebühr:** Was nach der ersten Abbuchung noch offen ist, kostet einmal 5 %, wie bei der Miete
  (`estate.bill_late_fee_percent`). Wer vorher einen Teil zahlt, zahlt weniger Gebühr, und wer am Ende der Frist genug über den
  150 € hat, gar keine. Wie die Mahngebühr der Miete kommt sie auf den Rückstand und geht an den Gläubiger, hier also mit der
  Rechnung an den Handwerksbetrieb in der Außenwelt (`handwerk`). Mehr wird es nicht, egal, wie lange es dauert. Die Rechnung
  kündigt die Gebühr an, der Brief am Ende der Frist nennt sie.
- **Auf Pump:** Solange eine Rechnung überfällig ist, kommt kein Handwerker. Sonst nimmt er ohne das Geld nur einen Auftrag an,
  wenn keine andere Reparatur unbezahlt ist, weder bestellt noch berechnet (`estate.max_unpaid_repairs`). Wer das Geld für alle
  hat, hat keine Grenze.
- **Keine Sackgasse:** Ist gleich nach dem Kauf mehreres kaputt und das Konto leer, geht ein Auftrag auf Rechnung, das Übrige
  repariert er selbst. Das geht immer, auch mit überfälliger Rechnung: Ein Gelegenheitsjob bringt 20 € und damit Ersatzteile für
  zwei Reparaturen, das Werkzeug kostet einmal 15 €. Rechnungen darf er in Teilen zahlen.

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
Auftrag reicht, auch wenn das Konto danach leer ist. Offene Rechnungen zählen dabei als ausgegeben, auf Pump bestellt er
nie. Eine Reserve hält er nicht: Mit 150 € Vorbehalt warteten Mieter in den schlechten Wochen aus Notiz 0099 (Seed 2)
181 Stunden auf ihren Herd. Das gilt auch für das, was der Spieler sich vorgenommen hat, außer er ist gerade dabei. Selbst
reparieren kann der Autopilot nicht.

Rechnungen zahlt er, sobald das Geld für die ganze Rechnung da ist, nach der Frist mit allem, was er hat. Weil er nur mit
Deckung bestellt, ist das meist gleich nach der Reparatur. Die Frist auszunutzen wäre nicht besser: In den schlechten Wochen
aus Notiz 0099 (Seed 5) fehlten ihm dann am Zahltag 8,63 € für die Rate.

### Rückgabe des Hauses

Repariert er gerade, bricht das ab. Seine Aufträge ohne zugeteilten Handwerker sind zurückgezogen. Einen zugeteilten
zahlt er noch, wie der Verkäufer beim Kauf, und offene Rechnungen bleiben seine. Aufträge für seine Mietwohnung bleiben. Um gemeldete Mängel kümmert sich
wieder der Verkäufer, mit seiner vollen Frist ab der Rückgabe; was schon vor dem Kauf gemeldet war, behält seine alte.

### Zustand

- Neu sind `House::own_repair`, `House::seen` (selbst entdeckte Mängel), `Estate::bills` und die Nachrichten `HouseDefect` (23),
  `HouseRepaired` (24), `RepairBill` (29) und `BillOverdue` (42). Ein Auftrag ist ein `Job` wie bisher. Alles davon steht nur im
  Hash, wenn es etwas davon gibt: Ohne Spieler ändert sich nichts.
- Spielstände aus 0093 laden. Ein Auftrag, der dort schon vergeben ist, läuft weiter. Eine laufende Frist bestellt nicht
  mehr, der Mangel steht dann zur Entscheidung im Postfach.
- Stände von vor der Rechnung laden ohne Rechnungen; ein Auftrag, der dort läuft, bekommt am Ende eine. Mängel in leeren
  Wohnungen, zu denen es dort schon Post gab, bleiben bekannt.
- `DecideRepair` gibt es auch im Nachspielprotokoll und in Szenarien.

## Alternativen

- **Entscheidung am kaputten Objekt:** Er käme ohne Zutritt nicht hin, und der Zutritt soll erst aus der Entscheidung folgen.
- **Hausschlüssel für alle Wohnungen:** einfacher, aber dann stünde er jederzeit in fremden Wohnungen.
- **Beim Bestellen zahlen:** Dann fehlte das Geld genau dann, wenn er es braucht, und die Frist, die Peter wollte, gäbe es nicht.
- **Als Gelegenheitsjob am Brett:** Dann gälte die Frist bis 20:00, und es bliebe bei einem Mangel am Tag.

## Festgelegt (Peter, 2027-01-01)

1. Der Autopilot bestellt den Handwerker, sobald das Geld reicht, auch wenn das Konto danach leer ist.
2. Eine Reparatur ist nie umsonst. Der Handwerker schreibt eine Rechnung mit Frist, und der Spieler entscheidet innerhalb
   der Frist selbst, wann er zahlt: „lieber mit einer Frist bei der ich dann selber entscheiden kann wann ich zahle? Noch mal
   ein zwei Tage rauszögern können, bis ein Job fertig ist“.
3. Jede Meldung eines Mieters hält den Zeitraffer an.
4. Er nimmt sich höchstens einen Mangel zugleich vor.
5. Mängel in leeren Wohnungen meldet keine Post. Er darf diese Wohnungen jederzeit betreten und entdeckt den Mangel, wenn er
   das kaputte Objekt sieht. Übersieht er ihn, meldet ihn der nächste Mieter beim Einzug.
6. Im Postfach gilt Eingabe für den Handwerker und `J` für selbst.
7. Die Frist ist drei Tage.
8. Nach der Frist wird täglich abgebucht, bis zur Zahlung kommt kein Handwerker, und auf den Rest kommt einmal eine
   Mahngebühr: „5 % wie bei der Miete“.
9. Ohne das Geld ist nur eine Reparatur zugleich unbezahlt.

## Vorläufig, Fragen an Peter

Gebaut ist überall die Empfehlung.

1. **Der Autopilot zahlt, sobald das Geld für die ganze Rechnung da ist?** Empfehlung: ja.
2. **„Sehen“ heißt im selben Raum sein?** Empfehlung: ja, ohne Blickrichtung und ohne Zufall.

## Folgen

- **5.4:** Zieht jemand in eine Wohnung mit offenem Mangel, meldet er ihn beim Einzug (Notiz 0098). Es bleibt bei der
  einen Post, und was der Spieler entschieden hat, gilt weiter.
- **5.5:** baut auf `HouseDefect` auf und prüft Minderung und Auszug im Ganzen.
- **5.7:** Der Autopilot kann ein Haus schon halten, kaufen noch nicht.
