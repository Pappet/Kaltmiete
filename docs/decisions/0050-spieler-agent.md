# 0050 – Der Spieler als Agent

- **Status:** vorgeschlagen
- **Datum:** 2026-12-23
- **Phase:** 4 (M4, Aufgaben 4.1 und 4.2)
- **Bezug:** 0009 (Reservierungen), 0011 (stabile IDs), 0019 (Konten), 0021
  (Tasks), 0025 (Kasse), 0027 (Haushalt), 0040 (LOD und Fokus), 0041
  (First-Person), 0043 (Zugangssperren); Projektplan, „Spieler-Erlebnis“ und
  „Vertrag gleich, Ausführung asymmetrisch“

## Kontext

Bisher ist der Spieler nur eine Pose. Für den Alltag als Mieter braucht er
Bedürfnisse, Kasse, Vorrat und eine Wohnung, und er muss dieselben
Interaktionen nutzen wie die Bewohner. Drei Bedingungen gelten:

- Szenarien ohne Spieler bleiben bitgleich.
- Es gibt keine Spieler-Sonderregeln im Vertrag. Anders ist nur, wer entscheidet
  und wer den Körper bewegt.
- Miete (#55) und Status-Effekte (#57) entstehen gleichzeitig und müssen
  andocken können.

Einiges ist schon da: der Marker `PlayerControlled`, die Aktionswahl, die ihn
auslässt, und `Intent::ChooseInteraction`. Dieser Weg startet eine Interaktion
aber ohne Task. Damit fehlen Warten, Rückgabe von Ware, Abbruch und eine Antwort,
warum etwas nicht ging.

## Entscheidung

### Wer der Spieler ist

Ein gewöhnlicher Agent mit dem Marker `PlayerControlled` und einem eigenen
Haushalt mit einem Mitglied (so vorgesehen in #61).

| Teil | Wert |
| --- | --- |
| `AgentId`, `HouseholdId` | aus der Wohnung mit `occupancy: Player`, Schema aus Notiz 0011 |
| Geld | Haushaltskasse wie bei allen; ein Personenkonto braucht er nicht |
| Inventar | `Items` wie bei allen; Startvorrat im Kühlschrank der Wohnung |
| Bedürfnisse | Startwerte und Abbau wie bei allen |
| Ortswissen | Wohnung und Läden der Straße, wie bei Nachbarn |
| Persönlichkeit | neutral, alle Achsen 0 |
| Rolle, Tagesplan | keine, bis er eine Stelle hat (Notiz 0063) |
| Name | keiner, Anzeigen schreiben die ID |

- **Entstehung:** `SimWorld::spawn_player` nach `populate_district`. Ausgelöst wird
  sie durch das Feld `player` im Szenario, zum Beispiel `player: Some(())`. Fehlt
  es, entsteht nichts, und alle Hashes bleiben gleich.
- **Startausstattung:** Abschnitt `player` in `balance.ron` (Guthaben, Portionen
  im Kühlschrank). Das Szenario kann beides überschreiben.
- **Kopien des Viertels:** Nur das erste Exemplar bekommt einen Spieler.
- **Hash:** Agent, Haushalt, Konto und Ware stehen schon darin. Neu ist nur der
  Marker, geschrieben nur, wenn er da ist.

### Wo der Spieler ist

- Die Pose bestimmt den Ort. Gleich nach den Intents sucht `city_sim::player` den
  Raum zum Auge des Spielers, mit derselben Regel wie der LOD-Fokus (`place_at`),
  und setzt `Location`. Daran hängen Raumklima, Zugang und Reichweite.
- Die Grundrisse dafür kommen aus dem Viertel, nicht aus der Navigation. Sonst
  hinge der Verlauf an `--nav grid`.
- **Ohne Treffer** (Gelände, Lücken der Gebäudehüllen) bleibt der letzte Ort.
- Ohne Pose steht er im ersten Raum seiner Wohnung.
- **Kein Körper:** Der Spieler kommt nie in LOD 0. Sein Körper ist der
  First-Person-Controller, und ein zweiter stünde ihm im Weg. Die Pose bleibt
  Fokuspunkt, wie in Notiz 0040.
- **Bewegt die Simulation den Spieler** (Autopilot, Räumung), muss sie die Pose
  löschen, sonst zieht die alte Pose ihn im nächsten Tick zurück. Das betrifft
  erst 4.5 und 4.9.

### Was die KI für ihn nicht entscheidet

| Regel der Bewohner | Spieler |
| --- | --- |
| Aktionswahl, Leerlauf, Protokoll | nein (schon so) |
| Wecker vor der Schicht, Weckreiz, Feierabend | nein (schon so); das Ende des Schlafs regelt 4.4 |
| Ruf „Kunde wartet“, Laden verlassen nach Schluss | nein (schon so) |
| Haushaltsaufgaben (Einkauf, Tafel) | nein, sein Haushalt fällt aus der Verteilung |
| Defekte melden | nein, siehe Frage 5 |
| Lohn, Sozialleistung, Miete | ja, wie alle Haushalte |
| Raumklima, Kälte, Status-Effekte | ja |

### Interaktionen

**Ein Klick ist ein Task mit einem Schritt.** `ChooseInteraction` läuft durch
`begin_task` wie jede Interaktion eines Bewohners, nur mit dem Modus
`PlayerAuto`. So gelten Belegung, Warten auf Mitakteure mit Frist, Ereignisse und
Kompensationen ohne zweiten Weg.

Vor dem Start wird geprüft, in dieser Reihenfolge:

1. Gibt es das Objekt?
2. Steht es im selben Ort wie er? Die Simulation schickt ihn nirgends hin.
3. Darf er in diesem Raum jetzt etwas Neues beginnen? Dieselbe Regel wie für
   Bewohner: `PlaceIndex::can_enter` mit der Uhrzeit und `Activity`. Wer sich in
   eine fremde Wohnung oder die Backstube verirrt hat, kann dort nichts benutzen,
   und nach Ladenschluss beginnt auch im Laden nichts mehr.
4. Ist er frei, und gelten Vertrag, Belegung und Reservierung? Das prüft
   `prepare_start` wie bei allen und ohne Nebenwirkung. Von dort kommt der Grund;
   `begin_task` allein kennt nur „Slot belegt“.

Wer etwas anderes will, während eine Interaktion läuft, bricht zuerst ab.

**Abbruch:** neuer Intent `AbortInteraction`. Er geht immer, auch beim Warten. Der
Abbruch folgt den Regeln aus Notiz 0021: Wirkung über die Zeit anteilig, keine
Abschlusswirkung, Slot frei, Kompensationen genau einmal. Neu ist der Grund
`PlayerAborted`, ohne Malus.

- **Raum verlassen bricht ab**, mit demselben Grund. Die Ansicht sperrt die
  Bewegung während einer Interaktion; die Simulation verlässt sich darauf nicht.
- **Im selben Tick** gilt die Reihenfolge des Eingangs: erst abbrechen, dann neu
  wählen geht. Wahl und Abbruch stehen dafür in einer Liste; reine Wahlen ergeben
  denselben Hash wie bisher.
- **Reihenfolge im Tick:** Wahl, Abbruch und Weggehen werden erst nach
  `advance_interactions` verarbeitet. Was genau in diesem Tick endet, ist damit
  fertig, der Abbruch findet nichts mehr, und eine neue Wahl geht sofort.
- **Pose und Wahl im selben Tick:** Es zählt die letzte Pose.

**Ergebnis:** Jede Wahl bekommt genau eine Antwort (`PlayerEvent`): begonnen,
wartet auf Mitakteure, steht an oder abgelehnt mit Grund. Wer im selben Tick
ansteht und abbricht, bekommt nur „abgebrochen“. Nach dem Warten folgt „begonnen“,
am Ende „fertig“ oder „abgebrochen“ mit Grund. Nur wer mitten in einer
Interaktion aus dem Viertel entfernt wird, bekommt keine Schlussantwort. Die Liste ist wie `TaskEvents` ein Ringpuffer außerhalb
des Hashes. `SimWorld::player_options(object)` nennt dem Fadenkreuz alle
Interaktionen eines Objekts mit dem Grund, falls eine gerade nicht geht. Beide
nutzen dieselbe Prüfung.

**Automatischer Modus für alle:** Was ein Spieler im Alltag braucht, bekommt
`PlayerAuto`. `pantry.take` und `stove.cook` kommen dazu, `stove.cook_player`
(Kochen ohne Zutat) fällt weg, wie im Content vermerkt. Reparatur und Pendelschicht
bleiben den Bewohnern vorbehalten, bis ihre Aufgaben kommen.

**Theke:** Die Übergabe `counter.handover` ist nur für Bewohner. Sie teilt sich die
Slots mit `checkout.pay`, aber die Schlangen bedienen nur das Bezahlen. Der Spieler
käme sonst an der Schlange vorbei. Er wird über `checkout.pay` und die Schlange
bedient. Bricht er das Warten ab, kehrt gerufenes Personal ohne Malus um (Notiz 0052).

### Einkaufen

Der Spieler geht selbst vom Regal zur Kasse. Dazwischen trägt er unbezahlte Ware
ohne laufenden Task (`city_sim::player::shop`).

- **Nehmen:** `goods.take_*` von Essen und Lebensmitteln mit `PlayerAuto`, **ein Stück je Wahl**. Bei Bewohnern
  bestimmt die Haushaltsaufgabe die Menge an Lebensmitteln, der Spieler hat keine.
- **Tragen:** Zwei Hände und die Tasche (Notiz 0046) gelten auch für ihn. Sind sie
  voll, ist das Nehmen gesperrt.
- **Werkzeug und Ersatzteile** nimmt er noch nicht: Er könnte sie weder gebrauchen
  noch ablegen, und sie belegten Hände und Tasche für immer. Frei werden sie mit dem
  Ablegen (4.15) oder der Selbstreparatur (5.3), je nachdem, was zuerst kommt.
  *Nachtrag:* Frei seit Notiz 0081.
- **Bezahlen:** Wer an der Kasse `checkout.pay` wählt, startet den Baustein
  `shop.checkout`: anstehen, dann bezahlen. So gelten Reihenfolge, Ruf nach dem
  Personal und Preis wie bei Bewohnern. Bezahlt wird alles, was er vom Betrieb
  trägt, in einer Buchung.
- **Keine Ungeduld:** In der Schlange bleibt er, bis er geht, untätig wird oder
  die Höchstdauer des Tasks (45 Minuten) endet.
- **Untätig:** Wer in der Schlange 30 Echtsekunden bei 1× nichts wählt, sich nicht
  bewegt und sich nicht umsieht, verliert den Platz. Gerechnet wird in Ticks, der
  Wert folgt `TimeScale::X1` (900 Ticks). Das Warten auf Mitakteure endet wie bisher mit
  dessen Frist.

Unbezahlte Ware geht **genau einmal** zurück, sobald eines davon eintritt:

| Auslöser | Grund |
| --- | --- |
| Abbruch, mit oder ohne laufende Interaktion | `PlayerAborted` |
| er verlässt die Einheit des Betriebs | `PlayerAborted` |
| ein laufender Task bricht aus anderem Grund ab | dessen Grund |
| der Laden schließt, und er steht nicht an (auch im Lager) | `ShopClosing` |
| er steht nach Ladenschluss an, aber niemand ist im Dienst | `ShopClosing` |
| er steht untätig an | `PlayerIdle` |

- **Ladenschluss:** Wer ansteht, wird noch bedient und hält so lange das Personal,
  wie jede Kundschaft (beantwortet die offene Frage in Notiz 0026). Wer nur im
  Laden steht, hält niemanden und darf bleiben.
- **Ereignissprung:** Solange er ansteht oder unbezahlte Ware trägt, rechnet die
  Simulation jeden Tick. Ladenschluss, Dienstende und Untätigkeit hängen dann an
  der Uhr, ohne eigene Weckzeiten.
- **Zustand:** neu ist nur die Komponente `PlayerActivity` mit dem Tick der letzten
  Handlung, dazu die Qualität an der laufenden Interaktion. Die Ware selbst steht
  in `Items`.
- **Auswahl:** `player_options` nennt zu jeder Interaktion Preis und Dauer.

### Aktive Ausführung

`CompleteInteraction { quality, elapsed }` beendet eine laufende Interaktion, die
`PlayerActive` erlaubt. Die Qualität wird auf 0 bis 1 geklemmt, die Dauer auf die
Grenzen des Vertrags. Mit Mitakteuren endet sie höchstens früher als vorgesehen.
Einen eigenen Start im aktiven Modus gibt es nicht: Jede Interaktion beginnt
automatisch, und der Intent macht sie zur aktiven. Die Spielform und das Ende bei
Überschreiten der Höchstdauer kommen mit #169.

### Randfälle

- **Zeitraffer:** Interaktionen zählen in Spielzeit und laufen bei jedem Faktor
  gleich. Die Simulation nimmt Eingaben bei jedem Faktor an. Wann der Zeitraffer des
  Spielers endet und welche Tempi er zu Fuß hat, regelt Notiz 0059.
- **Ereignissprung:** Pose, Wahl und Abbruch sind Intents, ihr Tick wird immer
  gerechnet. Der Ort ändert sich nur mit der Pose.
- **Leere Bedürfnisse:** Werte enden bei 0, sonst geschieht nichts. Alle
  Interaktionen bleiben möglich, sonst gäbe es eine Sackgasse.
- **Leere Kasse:** Sie wird nie negativ. Was Geld kostet, wird mit Grund
  abgelehnt.
- **Laden schließt:** Was läuft, endet regulär, Neues beginnt nicht, unbezahlte Ware
  geht zurück. Hinausgeschickt wird der Spieler nicht. Das ist eine Abweichung:
  Bewohner brechen ab und gehen.
- **Zweiter Spieler, Viertel ohne Spielerwohnung:** Fehler beim Aufbau.

### Andockstellen

4.1 ist erst fertig, wenn Miete und Status-Effekte angedockt sind (beides erledigt, siehe
Nachtrag).

- **#55 Miete:** `spawn_player` legt Haushalt und Konto an. Der Vertrag entsteht
  gleich danach mit derselben Funktion wie für andere Haushalte.
- **#57 Status-Effekte:** Der Spieler entsteht über `spawn_agent` und bekommt
  dieselben Komponenten wie alle.
- **4.5 Autopilot:** Er hebt die Ausnahmen für `PlayerControlled` auf, statt eine
  zweite Steuerung zu bauen. *Nachtrag (2026-12-27):* In der Simulation umgesetzt (Notiz 0058).
  Die Ausnahmen fragen jetzt `player::by_hand`: Spieler ohne Autopilot. Der Marker allein gilt nur
  noch, wo es um den Mieter geht.

### Aufteilung

1. **Agent:** Entstehung, Startausstattung, Ort aus der Pose, Ausnahmen, Hash. Bis
   Teil 2 prüft `ChooseInteraction` weder Ort noch Zugang, und Weggehen bricht
   nichts ab. Kein ausgelieferter Weg sendet bis dahin eine Wahl.
2. **Interaktionen:** starten, abbrechen, Antwort, `PlayerAuto`, Kochen mit Zutat.
3. **Einkaufen:** Ware nehmen, anstehen, bezahlen, zurückgeben.
4. **Ansicht:** Spieler anlegen, eigene Kapsel ausblenden, Sperren fest an mit dem
   Zugang des Agenten, Fadenkreuz mit Gründen (siehe die Nachträge unten).

## Vorläufig, Fragen an Peter

1. **Womit fängt der Spieler an?** Vorläufig 250 €, zwei Wochenmieten. Der Plan nennt
   „etwa eine Wochenmiete und Lebensmittel für einige Tage“. Empfehlung: so lassen. Zum
   Vorrat siehe Frage 12.
2. **Bekommt er Sozialleistung?** Vorläufig den Grundbedarf wie jeder Haushalt
   ohne Einkommen (150 € je Woche, ab Tag 7). Empfehlung: so lassen, aber **ohne
   den Wohnkostenanteil aus #55**. Sonst zahlt die Stadt seine Miete, und
   Mahnung und Räumung treffen ihn nie.
3. **Was passiert bei leeren Bedürfnissen?** Vorläufig nichts. Empfehlung: Folgen
   nur über Erschöpfung und Erkältung (#57), kein Umfallen.
4. **Bricht Weggehen eine Interaktion ab?** Vorläufig ja, sobald er den Raum
   verlässt. Empfehlung: so lassen.
5. **Wie meldet er einen Defekt?** Bewohner melden, sobald sie ihn bemerken.
   Vorläufig meldet der Spieler nichts, seine Heizung bliebe also kaputt.
   Empfehlung: eine eigene Handlung im Overlay (4.3), im Autopilot automatisch.
   *Nachtrag (2026-12-27):* Umgesetzt (Notiz 0057): Intent `ReportDefect` und Postfach auf `P`. Im
   Autopilot meldet er offene Mängel seiner Wohnung von selbst, bei der ersten Wahl zu Hause
   (Notiz 0058).
6. **Name und Persönlichkeit?** Vorläufig kein Name und neutral. Empfehlung: Name
   beim Start eines neuen Spiels, Persönlichkeit bleibt neutral.
7. **Ersetzt eine neue Wahl die laufende Interaktion?** Vorläufig nein, sie wird
   abgelehnt. Empfehlung: so lassen, sonst kostet ein Fehlklick den Schlaf.
8. **Wie lange wartet er am Tresen auf Personal?** Vorläufig so lange wie ein
   Bewohner, 10 Spielminuten. Die 30 Sekunden aus dem Umsetzungsplan gelten für
   Untätige in der Schlange. Empfehlung: so lassen, abbrechen kann er jederzeit.
9. **Muss der Spieler nach Ladenschluss hinaus?** Vorläufig nein, nur die Ware geht
   zurück. Empfehlung: so lassen.
10. **Wie viele Lebensmittel nimmt er auf einmal?** Vorläufig ein Stück je Wahl.
    Empfehlung: so lassen und mit dem HUD (4.3) prüfen, ob das zu viele Klicks sind.
11. **Verliert er mit dem Platz in der Schlange auch die Ware?** Vorläufig ja, wie
    ein Bewohner bei jedem Abbruch. Empfehlung: so lassen, solange Umsehen als Tun
    zählt.

## Nachtrag: Mietvertrag und Schnittstelle für die Ansicht (2026-12-27)

Die Andockstellen für #55 und #57 sind erledigt, und die Simulation nennt der Ansicht
alles, was sie vom Spieler anzeigt. Die Ansicht selbst steht in den nächsten Nachträgen.

### Mietvertrag

- `spawn_player` schließt den Vertrag über die Bruchbude mit derselben Funktion wie für
  alle: 106,50 € kalt und 17,75 € Nebenkosten je Woche, die Kaution liegt von Anfang an
  auf dem Kautionskonto.
  Alle Prüfungen laufen vor der ersten Änderung. Fehlt der Vermieter, oder ist die Wohnung
  vermietet, entsteht kein Spieler.
- **Sozialleistung ohne Wohnkostenanteil** (Frage 2): 150 € kommen montags, 124,25 €
  gehen, es bleiben 25,75 €.
- **Abgebucht wird nur, was über dem Grundbedarf von 150 € liegt**, wie bei den Bewohnern.
  Von den 250 € zum Start darf er bis zum ersten Zahltag (Tag 7, 08:00) also höchstens
  125,75 € ausgeben, sonst gerät er in Rückstand.
- Rückstand, Mahnung, Kündigung und Räumung gelten für ihn wie für alle. Nach der Räumung
  gibt es ihn nicht mehr, das Viertel läuft weiter (*Nachtrag:* überholt durch Notiz 0070). Untätig kommt es nicht dazu: Selbst ohne
  Startgeld ist jede Miete spätestens am nächsten Zahltag bezahlt, und der Rückstand sinkt
  von 124,25 € je Woche um 25,75 € (am sechsten Zahltag ist er weg).
- **Die KI kündigt nicht für ihn.** Sein Vertrag wird nicht bewertet und hat keinen Wert
  für Zufriedenheit; der Monitor sagt das. Ohne diese Ausnahme zöge er bei kaputter Heizung
  an Tag 11 die Kündigung.
- Die Erwartung `RentOnTime` lässt seinen Vertrag aus. Geldströme und Buchungen im Report
  enthalten ihn, sonst ginge die Erhaltung nicht auf.

### Content

- Startvorrat **3 statt 6** Portionen.
- `tram.board` ist nur für Bewohner: Beim Spieler hätte das Einsteigen keine Wirkung.

### Schnittstelle

Alles liest nur und ist ohne Spieler leer (`city_sim::player`):

| Aufruf | Inhalt |
| --- | --- |
| `player_access` | Zugang des Agenten mit Uhrzeit, für die Sperren |
| `player_task` | Objekt, Interaktion und Phase: läuft (Beginn, Ende), wartet auf Mitakteure (bis), steht an (wie viele vor ihm, wann der Platz verfällt) |
| `player_funds`, `player_needs` | Kasse; Bedürfnisse zur aktuellen Zeit |
| `player_carried` | Ware, Menge, bezahlt oder nicht |
| `PlayerOption::staff_only` | nur Personal darf das (Theke bedienen), gleich welcher Grund gerade sperrt |

`access::visitor_access` ist der Zugang ohne Wohnung, für die Zeit nach einer Räumung.
Der Bruchbude fehlt nach der Regel der Notunterkunft nichts, solange ihre Möbel heil sind:
Seine Türen sind dieselben wie vorher in Notiz 0043.

### Vorläufig, Fragen an Peter

12. **Drei Portionen zum Start?** Vorher waren es 6, knapp drei Tage. Drei reichen gut
    einen Tag, das ist weniger als die „Lebensmittel für einige Tage“ im Projektplan.
    Empfehlung: bei 3 bleiben und den Plan anpassen, dann muss er am zweiten Tag einkaufen.
13. **Kündigt die KI nie für den Spieler?** Vorläufig nie, er hat keinen
    Zufriedenheitswert. Empfehlung: so lassen.
14. **Darf er in die Tram steigen?** Vorläufig nein, sie brächte ihn nirgends hin.
    Empfehlung: erst mit einem Ziel.

## Nachtrag: Der Spieler in der Ansicht (2026-12-27)

- **Start:** `city_view` ohne Optionen ist das Spiel: Montag 07:00, 1×, zu Fuß in der
  Bruchbude. `--beobachter` zeigt das Viertel wie bisher, ohne Spieler. Ein Szenario
  entscheidet mit seinem Feld `player`. Die Tabelle steht in `docs/compat.md`.
- **Vorlauf:** Der Spieler entsteht bei Tick 0 gleich nach den Bewohnern, wie in
  `city_headless`, und die Zeit bis zum Start läuft ohne Eingabe. Nur so ergibt der Kopf
  einer Aufnahme beim Nachspielen denselben Lauf. Seit Notiz 0060 gilt das nur noch für
  Szenarien ohne `start`; das neue Spiel lässt ihn um 07:00 einziehen.
- **Messungen und Aufnahmen laufen ohne Spieler**, außer Serien mit der Zeile `spieler`
  (letzter Nachtrag). Er ändert Geld, Ware und Item-IDs und
  damit womöglich, wer wann wo ist. Bildraten und Bilder wären nicht mehr mit den alten
  vergleichbar.
- **Kein eigener Körper:** `CurrentScene` lässt ihn weg, auch im Beobachter. `city_scene`
  zeigte ihn am Platz seines Raums statt dort, wo er steht.
- **Türen:** mit Spieler immer nach seinem Zugang (Notiz 0043).
- **Beobachter:** `Tab` lässt ihn stehen, seine letzte Pose gilt weiter.

### Vorläufig, Fragen an Peter

15. **Beginnt das Programm ohne Optionen mit dem Spiel?** Vorläufig ja, das alte Verhalten
    hat `--beobachter`. Empfehlung: so lassen.
16. **Wie ist der erste Morgen?** Vorläufig laufen die Bedürfnisse seit 0 Uhr, er beginnt
    also durstig. Empfehlung: so lassen, dann gibt es gleich etwas zu tun. Für einen
    ausgeruhten Start brauchte das Szenario eigene Startwerte. Die gibt es seit Notiz 0060,
    die Werte dieses Morgens stehen in `scenarios/start/neues_spiel.ron`.
17. **Bleibt der eigene Körper im Beobachter unsichtbar?** Vorläufig ja. Empfehlung: so
    lassen, bis es eine Figur für ihn gibt.
18. **Laufen Messung und bestehende Aufnahmeserien ohne Spieler?** Vorläufig ja.
    Empfehlung: so lassen.

## Nachtrag: Handeln in der Ansicht (2026-12-27)

- **Die Ansicht entscheidet nichts.** Angebot und Grund kommen aus `player_options`, der
  laufende Stand aus `player_task`, Meldungen aus `drain_player_events`. Wahl und Abbruch
  gehen als Intents über die eine Sendestelle des Takts und stehen in jeder Aufnahme.
- **Vor jeder Wahl geht seine Pose für denselben Tick hinaus**, bei jedem Tempo. Im
  Zeitraffer sendet der Takt sonst keine, und wer beim Umschalten noch in den nächsten Raum
  rollt, bekäme dort „nicht in diesem Raum“. Das Angebot zeigt diesen Grund deshalb nur
  bei 1×.
- **Ein Bild mit Wahl oder Abbruch rechnet im Zeitraffer genau einen Tick.** Bei „Max“
  verfiele der Platz in der Schlange sonst im selben Bild.
- **Er steht ab dem Tastendruck**, genau dort, wo das letzte Bild ihn zeigte, nicht erst
  nach der Antwort. Sonst rutschte er rennend bis 0,6 m weiter und bräche an einer
  Türschwelle ab, was er eben begonnen hat. Dasselbe gilt, wenn er in der Schlange im Gehen
  drankommt.
- **Eine Wahl zur Zeit:** Bis zur ersten Antwort und während etwas läuft, sendet `E` nichts.
  In der Pause verfallen Wünsche, statt später überraschend zu wirken.
- **Räumung:** Die Ansicht meldet sie einmal und läuft weiter; mehr bringt Issue #171.
  *Nachtrag:* Er lebt weiter, in der Notunterkunft oder wo er gerade ist (Notiz 0070).
- **Ohne Spieler** gibt es weder diese Tasten noch die Anzeige. Bilder und Messungen bleiben
  dadurch vergleichbar.

### Vorläufig, Fragen an Peter

19. **Passen die Tasten `E` beginnen, `Q` nächste Zeile, `F` abbrechen?** Alle drei liegen
    neben WASD und waren zu Fuß frei. Empfehlung: so lassen.
20. **Geht der Takt beim Anstehen von selbst auf 1×?** Vorläufig ja, einmal je Anstehen und
    nur zu Fuß; ein danach gewähltes Tempo gilt. Empfehlung: so lassen, sonst verfiele der
    Platz bei 5× nach 6 Sekunden.
21. **Darf er in der Schlange herumgehen?** Vorläufig ja, im ganzen Laden, sein Platz
    bleibt. Empfehlung: so lassen.
22. **Bleiben Zeilen verborgen, die nur Personal darf?** Vorläufig ja. Empfehlung: so
    lassen, bis er selbst irgendwo arbeitet.

## Nachtrag: Aufnahmeserien mit Spieler (2026-12-27)

- **Eine Serie bekommt den Spieler nur mit der Zeile `spieler`.** Dann kann er mit `wahl`
  und `abbruch` handeln, und `fp:`-Bilder zeigen Fadenkreuz, Angebot und Fortschritt. Alle
  anderen Serien bleiben ohne ihn. Die Zeile gilt auch neben `--beobachter`. Das Format
  steht in `docs/compat.md`.
- **Derselbe Weg wie im Spiel:** Pose und Handlung gehen als Intents über die Sendestelle
  des Takts. Lehnt die Simulation eine Wahl ab, endet die Serie mit Zeile und Grund. Ein
  Bild, das etwas anderes zeigt als gemeint, entsteht so nicht.
- **Beim Bild steht er dort, wo die Kamera steht.** Für jedes `fp:`-Bild wechselt die
  Ansicht zu ihm und für andere zurück in den Beobachter. Angebot und Türen folgen damit
  denselben Regeln wie im Spiel.
- **Meldungen wie „Fertig: …“ fehlen in den Bildern.** Sie verschwinden nach Echtzeit, und die
  steht während einer Serie nicht fest. Ausnahmen seit #165 sind die Antwort auf eine
  Mängelmeldung und die Einblendung bei neuer Post, gemessen in Spielzeit (Notiz 0057).
- **`--dichte 2`** zeichnet ohne Fenster alles doppelt so fein, auch Schrift und Anzeige.
  Die Aufteilung bleibt die der angegebenen Größe.
- `shots/spieler.txt` zeigt in neun Bildern seinen ersten Morgen: Aufstehen, Kochen,
  Einkauf in der Bäckerei bis zum Bezahlen.

## Alternativen

- **Spieler ohne Haushalt, mit Personenkonto:** Jede Regel für Geld, Vorrat, Tafel
  und Miete fragt den Haushalt. Es gäbe überall einen zweiten Fall.
- **Interaktion ohne Task** (bisheriger Weg): Warten, Rückgabe und Abbruch
  müssten ein zweites Mal gebaut werden.
- **Der ganze Einkauf als ein Task:** Der Task schickte den Spieler selbst zur
  Kasse und nach Hause.
- **Ort aus der Navigation:** Mit und ohne `--nav grid` gäbe es verschiedene
  Verläufe.
- **Abstand zum Objekt prüfen:** Ohne Navigation kennt die Simulation keine
  Objektposition. Die 2 m prüft das Fadenkreuz, die Simulation den Raum.

## Folgen

- Erwartungen und Kennzahlen je Bewohner lassen den Spieler aus: Er entscheidet
  nicht selbst. Das gilt auch für Minimum und Median der Haushaltskassen und die
  Zahl der Bezieher von Sozialleistung. Geldmenge und Geldströme enthalten ihn,
  sonst ginge die Erhaltung nicht auf; sein Vorrat steht in der Liste je Haushalt
  unter seiner Wohnung.
- Ein Szenario mit Spieler ohne Eingaben ist gültig: Er steht in der Wohnung, und
  seine Bedürfnisse sinken auf 0.
- Entfernte oder umbenannte Interaktionen machen alte Aufnahmen ungültig, wie jede
  Änderung am Content.
