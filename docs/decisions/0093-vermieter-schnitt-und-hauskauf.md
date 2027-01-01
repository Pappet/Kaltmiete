# 0093 – Vermieter-Schnitt: Aufteilung von M5, Hauskauf

- **Status:** vorgeschlagen, alles vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 5 (M5, Aufgaben 5.1 und 5.2)
- **Ergänzt:** 0019 (Konten), 0028 (Eigentümer und Handwerker), 0031 (Mietverträge), 0057 (Postfach)
- **Bezug:** 0003 (MVP-Schnitt), 0047 (Zufriedenheit), 0051 (Speicherstand), 0064 (Gelegenheitsjobs),
  0070 (Räumung)

## Aufteilung von M5

Mietverträge, Kaution, Mahnwesen, Mietminderung, Zufriedenheit und Auszug gibt es schon (Notizen 0031 und
0047). Neu sind der Wechsel des Eigentümers, die Grundsteuer, eigene Reparaturen und die Neuvermietung.

| PR | Inhalt | braucht | Spielstand | Hashes ohne Spieler |
| --- | --- | --- | --- | --- |
| 5.1 + 5.2 | Angebot für Haus C, Kauf im Maklerbüro, Übergang von Verträgen, Kautionen und Grundsteuer, feste Wochenrate | – | neu: Angebot und Haus, Nachrichtenarten | gleich |
| 5.3 | Reparatur im eigenen Haus: selbst mit Werkzeug und Ersatzteil aus dem Kiosk, oder Handwerker beauftragen | 5.2 | neu: Auftrag des Spielers | gleich |
| 5.4 A | Inserat, Bewerber aus der Außenwelt, Auswahl per Intent, Vertrag, Einzug | 5.2 | neu: Inserat, Bewerber, Haushalte mitten im Lauf | gleich, solange nur der Spieler neu vermietet |
| 5.4 B | Auswahl im Postfach, Ansicht | 5.4 A | – | gleich |
| 5.5 | Meldungen seiner Mieter im Postfach; Minderung und Auszug wirken schon, zu prüfen ist die Kette | 5.2, 5.3 | neu: Nachrichtenarten | gleich |
| 5.6 | Profil `balance_mvp.ron`, erstes Haus in rund 7 Spieltagen | 5.1 | – | gleich, eigenes Profil |
| 5.7 | Szenario „Vom Mieter zum Vermieter“ im Autopilot; der Autopilot lernt kaufen und vermieten | 5.4 A, 5.6 | – | gleich |
| 5.8 | Szenarien „Vernachlässigtes Haus“ und „Gepflegtes Haus“, Geld-Erhaltung über 56 Tage mit gekauftem Haus | 5.3, 5.4 A, 5.5 | – | gleich |

Nach 5.2 laufen 5.3 und 5.4 A nebeneinander, 5.6 auch. Danach 5.5 und 5.4 B, zuletzt 5.7 und 5.8. Der
Spieltest (5.9) bekommt kein eigenes PR. Kein Teil muss einen Hash ohne Spieler ändern. Anders wäre es nur,
wenn auch die anderen Eigentümer Grundsteuer zahlen (Frage 7) oder neu vermieten sollen.
