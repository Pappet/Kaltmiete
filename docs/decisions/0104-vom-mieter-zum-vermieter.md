# 0104 – Vom Mieter zum Vermieter: ein durchgehender Lauf

- **Status:** vorgeschlagen, ein Punkt vorläufig (siehe Frage an Peter)
- **Datum:** 2027-01-02
- **Phase:** 5 (M5, Aufgabe 5.7)
- **Ergänzt:** 0099 (Balance-Profil „MVP“)
- **Bezug:** 0065 (Testspieler), 0093 (Hauskauf), 0097 (Reparatur und Rechnung), 0098 (Neuvermietung)

## Kontext

Kauf, Reparatur und Neuvermietung sind einzeln geprüft, meist ab einem Start mit genug Geld. Zwei Abnahmekriterien des
MVP verlangen das Ganze: Ein Testdurchlauf mit dem Profil „MVP“ führt vom Mieter zum Eigentümer mit vermieteter
Wohnung, und vom Inserat bis zur wöchentlichen Miete läuft alles durch, mit einem Mieter, der ein normaler
Bewohner mit Arbeit ist.

## Entscheidung

Szenario `mieter_zum_vermieter_36_tage.ron`: ein neues Spiel am Montag um 07:00 mit 250 €, ohne Stelle und ohne Haus. Regeln und Werte
bleiben, wie sie sind.

- **Der Autopilot** sucht Arbeit, zahlt Miete, Rate und Steuer, bestellt den Handwerker und zahlt dessen Rechnung.
- **Aus `intents`** kommen nur der Kauf, das Inserat und die Zusage. Das entscheidet der Spieler, im Autopilot gibt es
  dafür keine Regel. Zum Makler geht er nicht, er wird hineingestellt (`StandAt`, Notiz 0099).
- **Die Zusage** bekommt am Samstag der erste Bewerber, der Arbeit hat und den Einzug zahlen kann. Die Regel steht
  im Test und galt, bevor die Seeds liefen. Die Datei nennt die Nummer für Seed 1.
- **Der Mangel:** Der Herd in C3 ist seit dem Start kaputt. In der leeren Wohnung bemerkt das niemand, der neue Mieter meldet es
  beim Einzug. So kommt auf jedem Seed eine Reparatur vor, ohne Testhaken.
- **36 Tage,** damit nach der ersten Woche beim Einzug drei Montagsmieten eingehen.

## Messung

Seeds 1 bis 8, vorher festgelegt. Auf allen gleich: Angebot an Tag 5, erste eigene Miete und Kauf an Tag 8, Einzug an Tag 15
um 18:00, Herd an Tag 16 repariert und bezahlt (91 €), erste Montagsmiete an Tag 22. Aus C3 kommen viermal 168 €, nie
gemindert. Vor dem Kauf hat er 332 € verdient.

| Seed | Kauf | Zusage an Nr. | Einzug | erste Montagsmiete | Kasse des Spielers, Ende Tag 36 | Kasse des Mieters |
| --- | --- | ---: | --- | --- | ---: | ---: |
| 1 | Tag 8 | 6 | Tag 15 | Tag 22 | 2.110,38 € | 2.011,85 € |
| 2 | Tag 8 | 5 | Tag 15 | Tag 22 | 2.128,06 € | 1.605,95 € |
| 3 | Tag 8 | 7 | Tag 15 | Tag 22 | 2.147,58 € | 2.075,10 € |
| 4 | Tag 8 | 7 | Tag 15 | Tag 22 | 2.145,39 € | 1.676,10 € |
| 5 | Tag 8 | 5 | Tag 15 | Tag 22 | 2.159,33 € | 2.077,78 € |
| 6 | Tag 8 | 2 | Tag 15 | Tag 22 | 2.118,13 € | 2.163,11 € |
| 7 | Tag 8 | 4 | Tag 15 | Tag 22 | 2.144,32 € | 1.681,55 € |
| 8 | Tag 8 | 4 | Tag 15 | Tag 22 | 2.100,32 € | 2.150,46 € |

- **Der Mieter ist ein normaler Bewohner:** Pendler mit demselben Arbeitsort wie die übrigen, mit Schicht im Tagesplan,
  denselben Bedürfnissen und drei Wochenlöhnen. Gesellschaft steht bei ihm am Ende auf 0, bei den alteingesessenen
  Pendlern auch.
- **Viertel:** Alle 14 Erwartungen halten auf allen Seeds, darunter Geld und Ware, Miete aller Bewohner, Schichten und Bedürfnisse.
- **In CI:** Determinismus, und Speichern und Laden über den ganzen Ablauf (`speicherstand`), auf Seed 1.

## Alternativen

- **Zwei Regeln im Autopilot, kaufen und zusagen:** Dann bräuchte das Szenario keine Eingaben. Aber beides ist die
  Entscheidung, um die es als Vermieter geht.
- **Ein Mangel im bewohnten C1 durch Verschleiß:** Der Tag hinge am Seed, und vor dem Kauf ließe der Verkäufer reparieren.
- **Länger, etwa 56 Tage:** kommt mit 5.8.

## Vorläufig, Frage an Peter

1. **Lernt der Autopilot kaufen und vermieten?** Gebaut ist es hier nicht. Notiz 0093 hält zu Frage 9 „erst mit 5.7“ fest und führt
   es in ihrer Aufteilung bei 5.7 auf; der Auftrag zu 5.7 schließt es vorerst aus. Empfehlung: bei drei Eingaben im Szenario lassen. Mit
   einer Regel verschuldete der Zeitraffer den Spieler, ohne dass er es entschieden hat. Bleibt es dabei, ist 0093 nachzuziehen.

## Folgen

- Ändert sich, was er in der ersten Woche verdient, schlagen dieser Test und `balance_mvp` an.
- Ändern sich Bewerber oder ihr Zufall, ist die Nummer im Szenario nachzuziehen; der Test nennt sie.
- **Nicht geprüft:** derselbe Weg von Hand in `city_view`, mit Gang zum Makler.
