# 0104 – Vom Mieter zum Vermieter: ein durchgehender Lauf

- **Status:** vorgeschlagen, ein Punkt festgelegt, einer vorläufig (siehe Frage an Peter)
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

Die Kassen sind nachgemessen, seit Haus C abgenutzt startet (Notiz 0106); der Spieler hat am Ende rund 180 bis 390 € weniger.

| Seed | Kauf | Zusage an Nr. | Einzug | erste Montagsmiete | Kasse des Spielers, Ende Tag 36 | Kasse des Mieters |
| --- | --- | ---: | --- | --- | ---: | ---: |
| 1 | Tag 8 | 6 | Tag 15 | Tag 22 | 1.928,68 € | 2.002,12 € |
| 2 | Tag 8 | 5 | Tag 15 | Tag 22 | 1.927,10 € | 1.616,10 € |
| 3 | Tag 8 | 7 | Tag 15 | Tag 22 | 1.944,83 € | 2.073,78 € |
| 4 | Tag 8 | 7 | Tag 15 | Tag 22 | 1.859,46 € | 1.676,01 € |
| 5 | Tag 8 | 5 | Tag 15 | Tag 22 | 1.861,88 € | 2.076,78 € |
| 6 | Tag 8 | 2 | Tag 15 | Tag 22 | 1.819,83 € | 2.157,59 € |
| 7 | Tag 8 | 4 | Tag 15 | Tag 22 | 1.758,42 € | 1.671,52 € |
| 8 | Tag 8 | 4 | Tag 15 | Tag 22 | 1.712,49 € | 2.152,45 € |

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

## Festgelegt (Peter, 2027-01-01)

- **Der Autopilot kauft vorerst kein Haus** (Notiz 0093, Frage 9). Das gilt auch nach 5.7.

## Vorläufig, Frage an Peter

1. **Inseriert der Autopilot, und sagt er Bewerbern zu?** Gebaut ist es nicht. Empfehlung: nein. Wer bei ihm wohnt, ist die
   Entscheidung, um die es als Vermieter geht, und eine Zusage lässt sich nicht zurücknehmen.

## Folgen

- Ändert sich, was er in der ersten Woche verdient, schlagen dieser Test und `balance_mvp` an.
- Ändern sich Bewerber oder ihr Zufall, ist die Nummer im Szenario nachzuziehen; der Test nennt sie.
- **Nicht geprüft:** derselbe Weg von Hand in `city_view`, mit Gang zum Makler.
