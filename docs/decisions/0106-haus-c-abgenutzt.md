# 0106 – Haus C startet abgenutzt

- **Status:** vorgeschlagen, ein Punkt festgelegt (Peter, 2027-01-02), einer vorläufig
- **Datum:** 2027-01-02
- **Phase:** 5 (M5, Abnahme MVP-Vermieter)
- **Ergänzt:** 0028 (Verschleiß und Handwerker), 0093 (Hauskauf)
- **Bezug:** 0048 (Jahreslauf, Geldband), 0097 (Reparatur und Rechnung), 0099 (Anrechnung auf die Sozialleistung), 0104 (vom Mieter zum Vermieter)

## Kontext

Das Abnahmekriterium verlangt ein „heruntergekommenes Haus mit 3 Wohnungen“. Haus C startete wie neu: In acht Wochen ging dort
kaum etwas kaputt, und der Spieler musste als Vermieter nichts tun.

## Entscheidung

**Keine neue Regel, nur Startwerte.** Jedes der 15 Geräte und Betten in Haus C, das verschleißt, beginnt in `mini.ron` mit
`condition`. Das Treppenhaus hat keine.

| | Heizung | Herd | Hahn | Betten |
| --- | ---: | ---: | ---: | --- |
| C1 | 48 | 43 | 52 | 45, 33, 58 |
| C2 | 54 | 48 | 47 | 38, 52 |
| C3 (leer) | 45 | 38 | 41 | 30 |
| fällt aus unter | 40 | 35 | 35 | 25 |

- **Abgestuft,** damit nicht alles in derselben Woche ausfällt. Die leere Wohnung ist am schlechtesten dran.
- **In der ersten Woche fällt nichts unter seine Schwelle,** dieselbe Regel wie in der Startwohnung A2. Der Test
  `mini_7_tage_has_no_failures` prüft das.
- **Die Hähne höher als zuerst gedacht:** Mit 44 und 39 fielen sie gleich nach dem Kauf aus, und in den schlechten Wochen aus
  Notiz 0099 blieb auf Seed 2 eine Rate offen.
- **Das Angebot sagt es:** „Stark abgenutzt. Kauf im Maklerbüro, Mo–Fr.“ Die Ansicht zeigt den Zustand an den Möbeln (Notiz 0069).

## Messung

### Am Kauftag

Der Verkäufer repariert nur, was ausfällt, und danach steht ein Gerät bei 55 bis 95. Das Haus bleibt deshalb heruntergekommen,
auch wenn der Spieler erst nach Wochen kauft. Test `beim_kauf_ist_haus_c_abgenutzt`, Seeds 1 bis 8, Mittel der 15 Zustände:

| | Haus C | Haus B |
| --- | ---: | ---: |
| Tag 1 | 45 | 100 |
| Tag 8 (Kauf mit Profil „MVP“) | 41 | 95 bis 96 |
| Tag 36 (Kauf mit normaler Balance) | 30 bis 43 | 82 bis 83 |

### Viertel ohne Spieler

`mini_56_tage`, Seeds 1 bis 72:

| | vorher | nachher |
| --- | --- | --- |
| Reparaturen je Lauf (kleinste / Median / größte) | 0 / 0 / 1 | 3 / 6 / 8 |
| Ausfälle je Woche, Woche 1 bis 8 | fast keine | 0 · 0,1 · 0,5 · 1,7 · 1,6 · 1,3 · 1,1 · 1,1 |
| längste Reparatur | 25,9 h | 60,0 h, keine über 72 h |
| Auslastung des Handwerkers im Mittel | 0 % | 1,9 % |
| kleinste Zufriedenheit eines Mieters | 80 | 50 |
| Kündigungen und Auszüge | keine | keine |

In `mini_56_tage_gebraucht` ändert sich nichts, dort sind diese Geräte eigens abgenutzt. Rot sind wie vorher die Seeds 6 und 43
mit 73,3 und 74,4 h. Das Geldband von `mini_56_tage` ist neu kalibriert, Ursache und Zahlen stehen in Notiz 0048.

### Der Spieler als Vermieter

Autopilot mit Stelle, 24 Seeds je Zeile, kleinster / mittlerer / größter Wert, acht Wochen nach dem Kauf:

| Kauf | | vorher | nachher |
| --- | --- | ---: | ---: |
| Tag 8, „MVP“ | Überschuss je Woche | 379 / 386 / 391 € | 287 / 313 / 335 € |
| | Reparaturen je Woche | 0 € | 47 / 67 / 86 € |
| | gemeldete Mängel je Woche | 0 | 0,8 |
| Tag 36, normal | Überschuss je Woche | 362 / 380 / 389 € | 307 / 330 / 365 € |
| | Reparaturen je Woche | 8 / 8 / 20 € | 37 / 61 / 96 € |
| | gemeldete Mängel je Woche | 0,2 | 0,8 |

- **Keine Pleite:** In keinem dieser Läufe bleibt eine Rate offen, und niemand zieht aus.
- **Mit leerer Kasse dauert es länger:** Kauft er an Tag 36 und behält nur 80 €, wartet auf 4 von 24 Seeds ein Mangel 77 bis 100
  Stunden, bis das Geld für den Handwerker da ist. Das ist die Regel des Autopilots (Notiz 0097); von Hand ginge ein Auftrag auf
  Rechnung.
- **Ohne Stelle, mit Nebenjobs** (Test `leistung`, normale Balance, Seeds 1 bis 3) bleiben 23 bis 55 € je Woche statt 102 bis 105 €.
  Er hält das Haus.
- **Ganz ohne Arbeit** verliert er es jetzt innerhalb von acht Wochen, auf allen drei Seeds. Vorher blieben dort Raten offen, das
  Haus behielt er noch.

### Spielstände

Ältere Stände laden und laufen Hash für Hash gleich weiter: Der Zustand jedes Geräts steht im Stand. Abgenutzt ist Haus C nur in
neuen Spielen.

## Alternativen

- **Stärker abgenutzt** (Werte um 35): rund neun statt sechs Ausfälle in acht Wochen, schon in der ersten Woche.
- **Milder** (Werte um 55): rund vier bis fünf Ausfälle, und keiner vor der dritten Woche.
- **Etwas startet schon kaputt:** In den bewohnten Wohnungen repariert es der Verkäufer vor dem Kauf. In C3 bemerkte es niemand, aber
  dort überrascht der Spieler sich lieber selbst.
- **Der Verkäufer repariert nie:** eine neue Regel, und seine Mieter zögen vor dem Kauf aus.

## Festgelegt (Peter, 2027-01-02)

1. Haus C startet abgenutzt: Geräte wie Heizungen und Herde gehen früher kaputt, und nach dem Kauf ist mehr zu tun.

## Vorläufig, Frage an Peter

1. **Ist es so viel Arbeit wie gewünscht?** Gebaut sind im Schnitt 0,8 Mängel je Woche für rund 65 €. Empfehlung: ja, und nach dem
   Spieltest (5.9) noch einmal ansehen.

## Folgen

- **Tests und Szenarien, die genau einen Mangel untersuchen,** setzen Haus C auf neu: `vernachlaessigtes_haus` und `gepflegtes_haus`
  (Notiz 0103), der Test ohne Mängel in `zufriedenheit` und die Unit-Tests zu Mietern und Anrechnung. Ihre Erwartungen sind unverändert.
- **Im abgenutzten Zustand vom Kauf an** laufen `mieter_zum_vermieter`, `hauskauf`, `vermietung`, `balance_mvp` und `leistung`.
- Alle Hashes von `mini` ändern sich, mit und ohne Spieler. Kein Tagesablauf-Snapshot ändert sich.
