# 0093 – Vermieter-Schnitt: Aufteilung von M5, Hauskauf

> **Ergänzt durch Notiz 0097 (2027-01-01):** Über Mängel in seinem Haus entscheidet der Spieler selbst. Die
> selbsttätige Bestellung (Abschnitt „Übergang“, Frage 8) gibt es nicht mehr.

- **Status:** vorgeschlagen, ein Punkt vorläufig (siehe Fragen an Peter)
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
| 5.7 | Szenario „Vom Mieter zum Vermieter“ im Autopilot; Kauf, Inserat und Zusage als Eingaben im Szenario (Notiz 0104) | 5.4 A, 5.6 | – | gleich |
| 5.8 | Szenarien „Vernachlässigtes Haus“ und „Gepflegtes Haus“, Geld-Erhaltung über 56 Tage mit gekauftem Haus | 5.3, 5.4 A, 5.5 | – | gleich |

Nach 5.2 laufen 5.3 und 5.4 A nebeneinander, 5.6 auch. Danach 5.5 und 5.4 B, zuletzt 5.7 und 5.8. Der
Spieltest (5.9) bekommt kein eigenes PR. Kein Teil muss einen Hash ohne Spieler ändern. Anders wäre es nur,
wenn auch die anderen Eigentümer Grundsteuer zahlen (Frage 7) oder neu vermieten sollen.

## Hauskauf (5.1 und 5.2)

### Angebot

- Der Makler bietet genau ein Haus an: Haus C. Um es zu sehen, braucht der Spieler Anzahlung und
  Nebenkosten in der Kasse. Dann kommt Post, und das Angebot hängt am Aushang im Maklerbüro. Es bleibt
  hängen, auch wenn er das Geld wieder ausgibt.
- Gekauft wird am Aushang mit `ChooseInteraction` (`estate.buy_house`, 30 min), also nur im Büro und zu
  seinen Öffnungszeiten (Mo–Fr 9–17 Uhr). Der Schritt steht im Vertrag als `Effect::Estate(BuyHouse)`.
  Bewohner und Autopilot kaufen nicht.

### Zahlen

Alle stehen in `balance.ron`, Abschnitt `estate`. Haus C hat drei Wohnungen zu je 96 m², 144 € kalt und 24 €
Nebenkosten je Woche. Zwei sind vermietet, C3 steht leer.

| Wert | Betrag | Herleitung |
| --- | ---: | --- |
| Kaufpreis | 4.000 € | das 32-Fache der Wochenmiete der Startwohnung (124,25 €); der Projektplan nennt 25 bis 35 |
| Anzahlung | 1.000 € | 25 % nach Projektplan |
| Nebenkosten | 320 € | 8 % nach Projektplan |
| **sofort fällig** | **1.320 €** | |
| Wochenrate | 100 € | 30 Wochen ohne Zinsen |
| Grundsteuer | 20 € je Woche | frei gewählt, knapp 5 % der vollen Kaltmiete |

- **Ansparen:** Der Testspieler (Stelle und Gelegenheitsjobs, Seeds 1 und 2, `testspieler.ron` auf 43 Tage
  verlängert) hat die 1.320 € erstmals an Tag 36 und 37, also in der sechsten Woche. Der Projektplan will
  vier bis sechs.
- **Ertrag je Woche:** Zwei Mieter bringen 288 € kalt. Nach Rate und Grundsteuer bleiben 168 €, abzüglich
  Reparaturen (79 € für eine Heizung). Mit der dritten Wohnung sind es 312 €, mehr als die Stelle (265 €), wie es
  der Projektplan will.

### Übergang

- Der Verkäufer `landlord_c` bekommt die Anzahlung sofort und die Raten danach. Es gibt keine Bank und keinen
  Kredit, das Geld bleibt im Viertel. Nur Nebenkosten und Grundsteuer fließen nach außen (neue Ströme
  `kaufnebenkosten` und `grundsteuer`).
- **Verträge** laufen unverändert weiter, nur `Contract::landlord` ist jetzt die Haushaltskasse des Spielers.
  Mieten, Nachzahlungen, Rückstände und der Anspruch auf die Kaution hängen daran. Die Kautionen bleiben auf
  ihren Konten, kein Cent wird dafür gebucht.
- **Stichtag ist der Zahltag:** Miete, Nebenkosten und Grundsteuer der laufenden Woche sind erledigt, ab dem nächsten
  Montag um 08:00 gilt alles für den Spieler. Anteilig gerechnet wird nichts.
- **Seine eigene Miete** zahlt er nach seinen Mietern, damit deren Geld vom selben Morgen zählt.
- **Mängel:** Offene gehen auf ihn über. Was der Verkäufer schon beauftragt hat, zahlt der Verkäufer. Bis 5.3
  bestellt der Handwerker sich wie beim Verkäufer von selbst, 24 h nach der Meldung, auf Kosten des Spielers.
  Ohne diese Zwischenlösung bliebe in 5.2 jeder Mangel liegen, und die Mieter zögen aus.
- **Gelegenheitsjobs** hängen für sein Haus nicht aus, sonst zahlte er sich selbst. Einen angenommenen gibt der
  Kauf zurück.

### Ausbleibende Rate

- Reicht das Geld nicht, wird der Rest Rückstand, und er bekommt Post mit dem Termin. Nachgebucht wird täglich um
  08:00. Wie bei der Miete bleiben ihm 150 €.
- **Offene Grundsteuer zählt genauso,** solange der Kaufpreis nicht ganz gezahlt ist: dieselbe Post, dieselbe Frist.
- **Ein abbezahltes Haus verliert er nie.** Abbezahlt heißt: keine Restschuld und keine offene Rate. Offene Grundsteuer
  wächst dann als Rückstand, ohne Zinsen und Gebühren, und wird nachgebucht, sobald Geld da ist. Die Post dazu nennt
  nur den Betrag (Nachrichtenart 41) und hält den Zeitraffer nicht an. Ältere Post, die mit dem Verlust droht, verschwindet.
- Ist bei der dritten Fälligkeit in Folge noch etwas offen, geht das Haus an den Verkäufer zurück, mit Verträgen und
  Mängeln. Vorher zählt einmal die ganze Kasse, auch die 150 €.
- **Rückabgewickelt wird nichts:** Anzahlung und gezahlte Raten behält der Verkäufer, Nebenkosten und Grundsteuer die
  Stadt. Eingenommene Mieten behält der Spieler. Die Kautionen der Mieter liegen die ganze Zeit auf ihren eigenen
  Konten und bleiben dort; nur der Anspruch darauf geht mit dem Vertrag zurück.
- Offene Raten und offene Steuer verfallen. Seine Mietwohnung ist nicht betroffen, und mit genug Geld kommt das
  Angebot wieder. Eine Sackgasse gibt es damit nicht.

### Zustand

- Neue Ressource `Estate` (Angebot, Haus mit Restschuld und Rückstand), gespeichert und erst mit dem Angebot im
  Hash. Fünf neue Nachrichtenarten, vier neue Zeilen im Rückblick. Angebot, offene Rate und Rückgabe
  halten den Zeitraffer an. Rate und Steuer stehen am Haus: Eine geänderte
  Balance gilt erst für den nächsten Kauf.
- Wer Mängel bezahlt (`OwnerDirectory`, `OwnerPolicies`), folgt beim Laden aus dem Stand. Ältere Stände laden ohne
  Angebot und bekommen den Aushang aus dem Content.
- **Ohne Spieler ändert sich kein Hash.** Der Aushang trägt wie das Schwarze Brett den Tag `gig`.
- **Sichtbar:** Report `haus_restschuld`, `haus_rueckstand`, `haus_mieter`, `haus_mietrueckstand`. Im Monitor steht
  der Spieler unter den Eigentümern, mit Restschuld und Überfälligem, und als Vermieter an Verträgen und Einheiten.
  In `city_view` gibt es die Zeile am Aushang und die Post, mehr nicht.
- Szenario `hauskauf_29_tage.ron` in CI, Vorlage `start/makler.ron` zum Ausprobieren.

## Alternativen

- **Bank als Zufluss der Außenwelt:** brächte 3.000 € neues Geld auf das Konto des Verkäufers, das dort nur läge.
- **Eigenes Konto für das Haus:** trennte Haus und Haushalt, verlangte aber Überweisungen dazwischen. Die Haushaltskasse
  reicht für ein Haus.
- **Eigener Intent statt der Interaktion:** bräuchte eigene Regeln für Ort, Öffnungszeit, Dauer und Abbruch, die der
  Vertrag schon hat.
- **Zwangsversteigerung:** braucht Bieter. Die Rückgabe ist dieselbe Folge ohne Markt.
- **Keine Folge für offene Raten:** Dann lohnte es sich, nie zu zahlen.

## Vorläufig, Fragen an Peter

Gebaut ist überall die Empfehlung.

1. **Preis und Raten?** Festgelegt (Peter, 2027-01-01): 4.000 €, davon 1.000 € Anzahlung, dazu 320 € Nebenkosten, dann
   30 × 100 € ohne Zinsen und 20 € Grundsteuer je Woche.
2. **Kaufnebenkosten von 8 %?** Festgelegt (Peter, 2027-01-01), siehe 1: wie im Projektplan. Ohne sie käme das Angebot rund eine Woche früher.
3. **Wann erscheint das Angebot?** Festgelegt (Peter, 2027-01-01): wenn die Kasse genau für den Kauf reicht, und dann bleibt es. Nach
   dem Kauf ist sie leer; die nächste Miete kommt spätestens in einer Woche.
4. **Was passiert bei ausbleibender Rate?** Bleibt wie gebaut: Nach der dritten offenen Fälligkeit geht das Haus
   ohne Restschuld zurück. Festgelegt (Peter, 2027-01-01): Ein abbezahltes Haus verliert er nie, offene Grundsteuer wächst
   dort nur als Rückstand.
5. **Behält er die ganze Miete, auch die Sozialleistung?** Festgelegt (Peter, 2027-01-01): Die Miete behält er, aber was
   nach Nebenkosten, Grundsteuer und Rate bleibt, zählt gegen die Sozialleistung. Regel und Messwerte in Notiz 0099.
6. **Mietrückstände seiner Mieter von vor dem Kauf?** Festgelegt (Peter, 2027-01-01): Sie gehören ihm, es ist eine Summe je Vertrag.
7. **Zahlen auch die anderen Eigentümer Grundsteuer?** Festgelegt (Peter, 2027-01-01): nicht im MVP. Es änderte jeden Hash und das
   Geldband aus Notiz 0048.
8. **Reparaturen bis 5.3 von selbst auf seine Kosten?** Erledigt mit Notiz 0097.
9. **Kauft der Autopilot?** Festgelegt (Peter, 2027-01-01): Der Autopilot kauft vorerst kein Haus. Das gilt auch nach 5.7;
   dort steht der Kauf als Eingabe im Szenario (Notiz 0104).

## Folgen

- **5.4:** `contract_terms` nennt den Vermieter aus dem Content. Wer im Haus des Spielers neu vermietet, muss dort den
  Eigentümer aus `Estate` einsetzen. *Nachtrag:* umgesetzt, siehe Notiz 0098.
- **5.3:** umgesetzt in Notiz 0097.
- Ein zweites Haus bräuchte eine Liste statt `Option<House>`. Das ist erst nach dem MVP ein Thema.
- Ein anderer Eigentümer von Haus C im Content macht Stände mit gekauftem Haus unladbar, wie jeder Wechsel des
  Vermieters.
