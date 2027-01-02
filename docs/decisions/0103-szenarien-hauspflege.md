# 0103 – Vernachlässigtes und gepflegtes Haus

- **Status:** vorgeschlagen, die Frage an Peter ist entschieden
- **Datum:** 2027-01-02
- **Phase:** 5 (M5, Aufgabe 5.8)
- **Bezug:** 0047 (Zufriedenheit), 0097 (Reparatur), 0099 (Anrechnung auf die Sozialleistung), 0100 (Mieter im Haus des Spielers)

## Kontext

Zwei Abnahmekriterien des MVP-Vermieters brauchen einen Beleg mit dem Spieler als Vermieter: „Ein vernachlässigter Mangel
senkt die Zufriedenheit des Mieters bis zum Auszug; ein behobener nicht“ und „Geld-Erhaltung über ein Spieljahr (56 Spieltage)“.

## Entscheidung

Zwei Szenarien, `vernachlaessigtes_haus.ron` und `gepflegtes_haus.ron`, und der Test `hauspflege`. Regeln und Werte bleiben, wie
sie sind.

- **Gleicher Start:** Montag, 10:00. Haus C gehört dem Spieler, 1.680 € sind in der Kasse, und in C1 ist die Heizung seit
  Mitternacht kaputt. C3 steht leer und bleibt es. Ein Test prüft, dass sich die Dateien nur in den Entscheidungen unterscheiden.
- **Vernachlässigt:** Er tut nichts.
- **Gepflegt:** Um 10:05 ruft er den Handwerker, am nächsten Abend zahlt er die Rechnung.
- **Ohne Autopilot, in beiden Läufen:** Der Autopilot bestellte von selbst einen Handwerker, Vernachlässigen geht mit ihm nicht.
  Der Spieler steht also acht Wochen da, ohne zu essen oder zu arbeiten. So bleibt das Haus der einzige Unterschied in der Kasse.
- **Neue Szenario-Eingabe `PayBill`:** Den Intent gab es schon (Notiz 0097), nur in Szenarien ließ er sich nicht schreiben.

## Messung

Seeds 1 bis 5, vorher festgelegt. Alle verlaufen gleich, auf den Cent. Jede Erwartung ist erfüllt, darunter Geld- und
Waren-Erhaltung über 56 Tage. Tage zählen ab 1.

| Vernachlässigt | Tag |
| --- | ---: |
| Mietminderung beginnt (dritter Tag des Mangels) | 3 |
| Warnung: Zufriedenheit unter 25 | 6 |
| erste geminderte Miete, 41,14 € weniger | 8 |
| Kündigung | 12 |
| zweite geminderte Miete, 57,60 € weniger | 15 |
| Auszug, danach 38 Tage leer | 19 |

Der Brief zur Minderung kommt erst mit der ersten Miete am Montag und deshalb hier nach der Warnung. Geht etwas in der
Wochenmitte kaputt, ist es umgekehrt (Notiz 0100).

| 56 Tage | vernachlässigt | gepflegt |
| --- | ---: | ---: |
| Mieten | 1.413,26 € | 2.352,00 € |
| Sozialleistung | 716,74 € | 150,00 € |
| Nebenkosten | −216,00 € | −336,00 € |
| Reparatur | 0,00 € | −79,00 € |
| Raten, Grundsteuer, eigene Miete | −1.709,75 € | −1.709,75 € |
| **Kasse am Ende** | **1.884,25 €** | **2.057,25 €** |
| Zufriedenheit in C1, Mittel | 17 | 97 bis 98 |
| C1 leer | 38 Tage | nie |

### Lohnt sich Pflege?

| Spieler | Pflege bringt in 56 Tagen |
| --- | ---: |
| ohne Stelle, mit Sozialleistung | 173,00 € |
| ohne Sozialleistung (`no_benefit`) | 739,74 € |

Ja, aber ohne Stelle nur wenig. Mit zwei Mietern bleiben ihm 168 € je Woche und keine Leistung, mit einem 24 € und 126 €
Leistung (Notiz 0099). Eine leere Wohnung kostet ihn also nur 18 € in der Woche statt 144 €. Wer mindestens 150 € Lohn hat,
bekommt keine Leistung und trägt den Verlust ganz; das ist die zweite Zeile.

### Rechnung über die Frist hinaus, im Autopilot

Derselbe Mangel, aber nach dem Kauf ist die Kasse leer. Er bestellt auf Pump, und der Autopilot übernimmt. Am Ende der Frist,
Tag 5 um 08:00, fehlen 3,67 bis 28,96 €. Darauf kommen 5 % Mahngebühr, 18 Cent bis 1,45 €, genau einmal. Auf vier Seeds
ist die Rechnung am selben Nachmittag bezahlt, auf Seed 4 am nächsten Morgen.

### Neu vermieten, ohne zu reparieren

Nach dem Auszug inseriert er C1 mit kaputter Heizung. An Tag 22 zieht jemand ein, und alles beginnt von vorn: Zufriedenheit 80,
Warnung an Tag 28, Kündigung an Tag 34, Auszug an Tag 41, auf allen fünf Seeds. Nur die Minderung wartet nicht noch einmal zwei
Tage: Gemeldet ist der Mangel schon, also fehlen an Tag 29 gleich 57,60 € (Notiz 0098).

## Alternativen

- **Der Gepflegte im Autopilot:** Dann gingen Lohn, Essen und Gelegenheitsjobs in den Vergleich ein, und die Pflege wäre nicht mehr
  der einzige Unterschied. Im Autopilot prüft das der Test `mieter`.
- **Ein eigenes Szenario für die überfällige Rechnung:** Ein Test reicht, es ist ein Randfall von 15 Tagen.

## Frage an Peter, entschieden

1. **Soll Vernachlässigung auch ohne Stelle mehr kosten?** Die Anrechnung aus Notiz 0099 ersetzt fast den ganzen Ausfall.
   *Festgelegt (Peter, 2027-01-02):* so lassen. Sie schützt auch den, dem ein Mieter unverschuldet ausfällt, und mit Stelle kostet
   Vernachlässigung viermal so viel.

## Folgen

- Der Test `mieter` bleibt: Er prüft Heizung und Herd zugleich, einen Ausfall in der Wochenmitte und den Autopilot.
