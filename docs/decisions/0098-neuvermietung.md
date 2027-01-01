# 0098 – Neuvermietung im Haus des Spielers: Inserat, Bewerber, Einzug

- **Status:** vorgeschlagen, neun Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 5 (M5, Aufgabe 5.4, Teil A)
- **Ergänzt:** 0011 (Bewohner), 0031 (Mietverträge), 0047 (Zufriedenheit), 0057 (Postfach),
  0071 (Protokoll), 0093 (Hauskauf)
- **Bezug:** 0051 (Speicherstand), 0070 (Räumung), 0080 (Auszug zur Tram)

## Kontext

Seit 0093 kann dem Spieler Haus C gehören. Wohnung C3 steht dort leer, und jeder Auszug macht eine
weitere frei. Bis jetzt zog niemand nach. Hier entsteht die Simulationsseite; Auswahl im Postfach und
Ansicht kommen mit 5.4 B.

Drei Bedingungen engen das ein: Haushalte entstanden bisher nur beim Start, ohne Inserat des Spielers
darf sich kein Hash ändern, und aus keinem Rand darf eine Sackgasse werden.

## Entscheidung

### Ablauf

| Schritt | Regel |
| --- | --- |
| Inserat | `AdvertiseFlat` für jede leere Wohnung in seinem Haus, von überall, kostenlos. Es hängt, bis er es zurückzieht oder jemand einzieht |
| Bewerber | täglich um 10:00 je Inserat 0 bis 4 Haushalte, bei unzufriedenen Mietern höchstens anteilig weniger, aber immer mindestens 1 als Obergrenze. Post: eine Nachricht je Tag und Wohnung |
| Warten | drei Tage, dann springt ein Bewerber ab |
| Antwort | `AnswerApplicant`, Zusage oder Absage. Eine Zusage gilt für beide Seiten, die übrigen Bewerber sind damit abgelehnt |
| Einzug | am nächsten Montag um 18:00 |
| Kosten | Kaution (zwei Kaltmieten) und erste Woche sofort, in Haus C 288 + 168 = 456 € |
| Miethöhe | wie im Content, der Spieler stellt sie nicht ein |

**Warum Montag um 18:00:** Zahltag ist Montag 08:00. Der neue Haushalt bekommt Lohn und Hilfe erstmals eine
Woche später und zahlt zugleich die zweite Woche. Es gibt keine halben Wochen und keinen Lohn für
Tage, an denen er noch nicht da war. Geht das Haus am selben Morgen zurück, ist das vorher entschieden.

### Bewerber

- Ein Bewerber ist ein Haushalt mit Namen, Alter, Rolle und Persönlichkeit je Mitglied, Einkommen, Hilfe der Stadt
  und Erspartem. Die Liste der Haushalte steht in `balance.ron`, Abschnitt `letting`.
- **Arbeit:** Pendler, Rentner, Arbeitslose. Eine Stelle in Bäckerei oder Kiosk bringt niemand mit, denn
  dort zahlte der Betrieb einen zweiten Lohn. Der Validator lehnt das ab.
- **Haushaltsgröße:** Es meldet sich nur, wer für jeden ein Bett findet. C3 hat eins, dort bewerben sich
  Alleinstehende; in C1 auch Paare und Dreier.
- **Erspartes** ist verschieden. Manche haben weniger als 456 €; sie stehen in der Liste mit
  `can_pay: false`, und eine Zusage wird abgelehnt.
- **Zufall** zieht `letting_rng` aus Seed, Wohnung und Tick, Namen und Alter kommen wie beim Start aus dem Strom der
  Person. Kein anderer Strom rückt vor.

### Einzug

- **IDs:** Bewerber haben eine laufende Nummer, die nie neu vergeben wird, auch nicht nach einer Rückgabe des Hauses. Aus
  `bewerber/<nummer>` folgen Haushalt und Bewohner, wie beim Start aus der Wohnung. Die Persönlichkeit
  steht damit schon vor dem Einzug fest. Der Vertrag bekommt die nächste freie Nummer wie in 0070.
- **Vermieter** ist der Eigentümer aus `Estate`, nicht der aus dem Content (`letting::terms`).
- **Geld:** Das Ersparte kommt als neuer Strom `zuzug` von außen, Kaution und Miete sind gewöhnliche Buchungen.
- **Ware:** Startvorrat wie beim Bevölkern.
- **Weg:** Die Bewohner tauchen in der Außenwelt auf und kommen mit der Tram nach Hause, wie Pendler. Ohne Außenwelt
  stehen sie in der Wohnung.
- Danach gilt für sie alles wie für die übrigen: Wohnkostenanteil, Mahnwesen, Zufriedenheit, Auszug. Ein alter
  Mangel zählt für die Reaktionszeit erst ab Vertragsbeginn.

### Ränder

| Fall | Folge |
| --- | --- |
| Haus geht zurück | Inserate, Bewerber und Zusagen fallen weg, bis dahin ist kein Geld geflossen |
| niemand ausgewählt | Bewerber springen ab, täglich kommen neue |
| zwei Wohnungen frei | zwei Inserate mit eigenen Bewerbern, Einzug auch im selben Tick |
| Kaution nicht zahlbar | Zusage wird mit Betrag abgelehnt |
| beim Einzug passt etwas nicht mehr (Miete im Content gestiegen) | Post „Der Einzug ist geplatzt“, das Inserat hängt weiter |
| neuer Mieter zieht aus | Wohnung ist wieder frei |

### Zustand und Abfragen

- Neue Ressource `Letting`, gespeichert und erst ab dem ersten Inserat im Hash. Ältere Stände laden ohne
  Inserat. Nachrichtenarten 30 bis 32. Neue Bewerber und ein geplatzter Einzug halten den Zeitraffer an.
- **Für 5.4 B:** `SimWorld::player_flats()` (Wohnungen, Miete, Betten, Inserat, Zusage) und
  `SimWorld::player_applicants()` (alles zur Auswahl). Antworten kommen als `PlayerEventKind::FlatAdvertised`,
  `ApplicantAnswered` und `LettingRejected`.
- **Sichtbar:** Report `haus_leer`, `haus_inserate`, `haus_bewerber`; im Monitor der Strom „Zuzug“ und die Wohnung
  der neuen Haushalte. In `city_view` gibt es nur die Post und die Meldungen.
- Erwartungen in Szenarien gelten ab dem Einzug auch für neue Mieter.

## Messung

`vermietung_29_tage`, Seeds 1–3: Inserat am Dienstag, Zusage am Samstag an den ersten Bewerber, der zahlen kann.
Alle Erwartungen sind erfüllt, auch Bedürfnisse und Schichtzeit des neuen Mieters.

| | Seed 1 | Seed 2 | Seed 3 |
| --- | --- | --- | --- |
| Bewerber am Samstag, davon ohne genug Erspartes | 7, 0 | 6, 1 | 7, 1 |
| eingezogen | Pendler, 43 | arbeitslos, 21 | Pendler, 39 |
| mitgebracht | 600 € | 620 € | 1.090 € |
| Mieten gezahlt, pünktlich | 4 von 4 | 4 von 4 | 4 von 4 |
| Kasse des Mieters nach drei Zahltagen | 1.457,00 € | 398,45 € | 1.934,48 € |
| Kasse des Spielers am Ende | 2.174,54 € | 2.208,60 € | 2.206,87 € |
| Zufriedenheit am Ende | 100 | 100 | 100 |

Der Arbeitslose zahlt so pünktlich wie die Pendler, weil die Stadt seine Miete übernimmt. Die Bäcker arbeiten in
diesem Szenario weniger als 70 % ihrer Schicht. Das ist im Hauskauf ohne Vermietung genauso und kommt von
der Stelle des Spielers (Notiz 0065).

**Ohne Spieler** ist kein Hash anders: Seed 1, drei Tage, mit und ohne `--nav grid`.

## Alternativen

- **Einzug am nächsten Tag:** schneller, aber Lohn und Miete fielen auf halbe Wochen, oder der Haushalt bekäme
  am Montag Geld für Tage vor seinem Einzug.
- **Bewerber als Agenten:** brauchten Ort, Plan und Bedürfnisse, ohne dass jemand sie sieht.
- **Nur Bewerber, die zahlen können:** Dann wäre das Ersparte keine Angabe, die zählt.
- **Inserat als Interaktion am Schwarzen Brett:** bindet den Spieler an Ort und Öffnungszeit. Der Projektplan
  nennt auch das Telefon.
- **Marktmiete:** Ohne einstellbare Miete vergliche sie nur den Content mit sich selbst.

## Vorläufig, Fragen an Peter

Gebaut ist überall die Empfehlung. Wichtig sind 1 bis 4.

1. **Einzug erst am Montag?** Empfehlung: ja, bis zu sieben Tage Wartezeit gegen glatte Wochen.
2. **Darf der Spieler die Miete festlegen?** Empfehlung: nicht im MVP. Es braucht eine Marktmiete und
   Bewerber, die darauf reagieren.
3. **Nur so viele Mieter wie Betten?** Empfehlung: ja, bis Haushalte Möbel mitbringen. In C3 wohnt damit immer nur
   einer.
4. **Was geschieht mit einer Zusage, wenn das Haus zurückgeht?** Empfehlung: Sie verfällt. Übernähme sie der
   Verkäufer, vermietete ein anderer Eigentümer neu.
5. **Zahl der Bewerber und Geduld?** Empfehlung: 0 bis 4 am Tag, drei Tage.
6. **Der Ruf zählt nur über die Zufriedenheit und nur für die Zahl?** Empfehlung: ja. Zustand der Wohnung und Güte der
   Bewerber kommen mit der Marktmiete.
7. **Wer bewirbt sich?** Empfehlung: Pendler, Rentner, Arbeitslose wie in `balance.ron`.
8. **Eine Zusage zurücknehmen?** Empfehlung: nein, höchstens sieben Tage später ist sie ohnehin erledigt.
9. **Hält neue Bewerberpost den Zeitraffer an?** Empfehlung: ja, sonst springen Bewerber beim Schlafen ab.

## Folgen

- **5.4 B** braucht nur die beiden Abfragen und Intents. Der Name von C3 im Content lautet „Wohnung C3 (leer)“; die
  Post lässt den Zusatz weg.
- **5.5:** Dass ein Mieter kündigt oder auszieht, meldet dem Spieler noch nichts. Die leere Wohnung zeigt nur
  `player_flats()`.
- **5.7:** Der Autopilot inseriert und wählt nicht.
- **Kulisse:** Die Ansicht richtet C3 weiter als leere Wohnung ein, denn das folgt aus dem Content.
- **Mietminderung** für einen Mangel, der schon vor dem Einzug gemeldet war, gilt ab dem ersten Tag des neuen Vertrags.
- Weniger Platz im Viertel gibt es nicht: Neue Haushalte ersetzen nur ausgezogene oder füllen C3.
