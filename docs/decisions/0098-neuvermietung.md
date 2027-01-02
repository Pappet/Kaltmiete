# 0098 – Neuvermietung im Haus des Spielers: Inserat, Bewerber, Einzug

- **Status:** vorgeschlagen, alle zwölf Fragen festgelegt
- **Datum:** 2027-01-01
- **Phase:** 5 (M5, Aufgabe 5.4)
- **Ergänzt:** 0011 (Bewohner), 0031 (Mietverträge), 0047 (Zufriedenheit), 0057 (Postfach),
  0071 (Protokoll), 0093 (Hauskauf)
- **Bezug:** 0051 (Speicherstand), 0070 (Räumung), 0080 (Auszug zur Tram)

## Kontext

Seit 0093 kann dem Spieler Haus C gehören. Wohnung C3 steht dort leer, und jeder Auszug macht eine
weitere frei. Bis jetzt zog niemand nach. Hier entsteht die Simulationsseite; die Auswahl im Spiel
(5.4 B) steht im Nachtrag.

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
  der neuen Haushalte. Den Kasten in `city_view` beschreibt der Nachtrag.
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

## Fragen an Peter, alle entschieden

Gebaut ist überall die Empfehlung, und so bleibt es.

1. **Einzug erst am Montag?** *Festgelegt (Peter, 2027-01-01):* ja, immer montags. Bis zu sieben Tage
   Wartezeit gegen glatte Wochen.
2. **Darf der Spieler die Miete festlegen?** *Festgelegt (Peter, 2027-01-01):* nicht im MVP. Es braucht eine Marktmiete und
   Bewerber, die darauf reagieren.
3. **Nur so viele Mieter wie Betten?** *Festgelegt (Peter, 2027-01-01):* ja, bis Haushalte Möbel mitbringen. In C3 wohnt damit immer nur
   einer.
4. **Was geschieht mit einer Zusage, wenn das Haus zurückgeht?** *Festgelegt (Peter, 2027-01-01):* Sie verfällt. Übernähme sie der
   Verkäufer, vermietete ein anderer Eigentümer neu.
5. **Zahl der Bewerber und Geduld?** *Festgelegt (Peter, 2027-01-02):* 0 bis 4 am Tag, drei Tage.
6. **Der Ruf zählt nur über die Zufriedenheit und nur für die Zahl?** *Festgelegt (Peter, 2027-01-02):* ja. Zustand der Wohnung und Güte der
   Bewerber kommen mit der Marktmiete.
7. **Wer bewirbt sich?** *Festgelegt (Peter, 2027-01-02):* Pendler, Rentner, Arbeitslose wie in `balance.ron`.
8. **Eine Zusage zurücknehmen?** *Festgelegt (Peter, 2027-01-02):* nein, höchstens sieben Tage später ist sie ohnehin erledigt.
9. **Hält neue Bewerberpost den Zeitraffer an?** *Festgelegt (Peter, 2027-01-02):* ja, sonst springen Bewerber beim Schlafen ab.

## Folgen

- **Name:** Der Name von C3 im Content lautet „Wohnung C3 (leer)“; die
  Post lässt den Zusatz weg.
- **5.5:** Kündigung und Auszug eines Mieters kommen als Post (Notiz 0100).
- **5.7:** Der Autopilot inseriert und wählt nicht.
- **Kulisse:** Die Ansicht richtet C3 weiter als leere Wohnung ein, denn das folgt aus dem Content.
- **Mietminderung** für einen Mangel, der schon vor dem Einzug gemeldet war, gilt ab dem ersten Tag des neuen Vertrags.
- Weniger Platz im Viertel gibt es nicht: Neue Haushalte ersetzen nur ausgezogene oder füllen C3.

## Nachtrag: Auswahl im Spiel (5.4 B, 2027-01-01)

Nur die Ansicht ändert sich: kein neuer Zustand, kein Hash, kein Speicherformat.

- **Eigener Kasten auf `M`** statt eines Abschnitts im Postfach. Das Postfach hat drei Zeilen für Einzelheiten; dort stünde
  immer nur ein Bewerber, und Vergleichen hieße Blättern. Er liegt am Platz des Postfachs und ist so breit
  wie dieses. Offen ist höchstens einer: Postfach, Vermietung oder Wecker. Wer kassiert, hat keinen.
- **Oben** die Wohnungen, die leer sind oder es bald werden, mit Stand: nicht inseriert, Zahl der Bewerber, zugesagt
  mit Einzug. Vermietete stehen nur als Zahl da.
- **Je Bewerber zwei Zeilen** in festen Spalten: Name, Alter, Rolle, Wesen, Personen; darunter Einkommen und Hilfe je Woche,
  Erspartes gegen fälligen Betrag, Frist. Vier sind zugleich zu sehen, der Rest blättert. Gerundet wird auf volle Euro,
  Erspartes ab und Fälliges auf.
- **Zur Wahl** stehen alle Personen des Haushalts, die genauen Beträge und die Frist.
- **Wer nicht zahlen kann**, ist gelb und trägt „!“. Darunter steht, wie viel fehlt; Eingabe sagt es auch.
- **Persönlichkeit in einem Wort:** die Achse mit dem größten Ausschlag, unter 0,2 „ausgewogen“. Bei Paaren zeigt die Liste
  die erste Person, die Einzelheiten zeigen alle.

### Tasten

| Taste | Wirkung |
| --- | --- |
| `M` | öffnet und schließt |
| Pfeil hoch, runter | Wohnung oder Bewerber wählen |
| Eingabe | inserieren, Inserat zurückziehen, zusagen |
| `Entf`, Rücktaste | absagen |
| `J` | bestätigt die Frage, sonst ohne Wirkung |
| `Esc` | nimmt erst die Frage zurück, dann schließt es den Kasten (Notiz 0074) |

**Endgültiges fragt nach:** Zusage, Absage und ein Inserat, auf das schon jemand wartet. Die Frage nennt die Folgen, und nur
`J` bestätigt sie. Eingabe prallt ab, ein Doppeldruck sagt also niemandem zu. Ein Pfeil nimmt die Frage zurück.

### Ränder

| Fall | Folge |
| --- | --- |
| Pause | lesen, blättern und fragen geht; `J` und Inserieren melden die Pause, die Frage bleibt stehen |
| Autopilot, Zeitraffer | laufen weiter; neue Bewerberpost hält den Zeitraffer wie bisher an |
| Bewerber springt ab, während die Frage steht | die Frage verfällt, die Wahl rückt weiter |
| Haus geht zurück | der Kasten schließt, `M` sagt „Du hast kein Haus zum Vermieten“ |
| Laden | der Kasten ist zu, Inserate und Bewerber kommen aus dem Stand |
| Beobachter | der Kasten schließt; `M` schaltet dort wie bisher die Möbel |

**Bilder:** `crates/city_view/shots/vermietung.txt`. Die Zeile `vermietung` drückt dort dieselben Tasten wie der Spieler.

### Zum Ausprobieren

Die Vorlage `scenarios/start/eigenes_haus.ron` beginnt am Dienstag um 09:45 mit Haus C und leerem C3. Dafür gibt es
den Startwert `house` (Notiz 0060): Beim Einzug läuft derselbe Kauf wie am Aushang (`estate::buy`), mit
Anzahlung, Nebenkosten, Raten und Post, bezahlt aus dem Startgeld. Ein Inserat bringt sie nicht mit: Bewerber
kommen um 10:00 von selbst, eine Viertelstunde nach dem Beginn. Ein fertiger Stand mit Bewerbern bräuchte
einen zweiten Schalter.

### Fragen an Peter, alle entschieden

10. **Eigener Kasten auf `M` statt im Postfach?** *Festgelegt (Peter, 2027-01-02):* ja, sonst sieht man nie zwei Bewerber zugleich. Die Post über neue
    Bewerber nennt die Taste.
11. **Eingabe fragt, `J` bestätigt?** *Festgelegt (Peter, 2027-01-02):* ja, auch für Absagen.
12. **Wörter für das Wesen?** *Festgelegt (Peter, 2027-01-02):* gesellig/still, ordentlich/nachlässig, rege/gemütlich, sparsam/spendabel,
    neugierig/häuslich. Sie sagen nichts darüber, ob jemand zahlt.

**Grenze:** C3 ist in der Ansicht schon möbliert, bevor jemand einzieht.
