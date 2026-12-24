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
| Rolle, Tagesplan | keine, bis er eine Stelle hat |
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
wartet auf Mitakteure oder abgelehnt mit Grund. Nach dem Warten folgt „begonnen“,
am Ende „fertig“ oder „abgebrochen“ mit Grund. Nur wer mitten in einer
Interaktion aus dem Viertel entfernt wird, bekommt keine Schlussantwort. Die Liste ist wie `TaskEvents` ein Ringpuffer außerhalb
des Hashes. `SimWorld::player_options(object)` nennt dem Fadenkreuz alle
Interaktionen eines Objekts mit dem Grund, falls eine gerade nicht geht. Beide
nutzen dieselbe Prüfung.

**Automatischer Modus für alle:** Was ein Spieler im Alltag braucht, bekommt
`PlayerAuto`. `pantry.take` und `stove.cook` kommen dazu, `stove.cook_player`
(Kochen ohne Zutat) fällt weg, wie im Content vermerkt. Reparatur und Pendelschicht
bleiben den Bewohnern vorbehalten, bis ihre Aufgaben kommen. Ware nehmen kommt mit
dem Einkauf.

**Theke:** Die Übergabe `counter.handover` ist nur für Bewohner. Sie teilt sich die
Slots mit `checkout.pay`, aber die Schlangen bedienen nur das Bezahlen. Der Spieler
käme sonst an der Schlange vorbei. Er wird über `checkout.pay` und die Schlange
bedient. Bricht er das Warten ab, kehrt gerufenes Personal ohne Malus um (Notiz 0052).

### Einkaufen (eigener PR)

Der Spieler geht selbst vom Regal zur Kasse. Zwischen beiden trägt er unbezahlte
Ware ohne laufenden Task; das verbietet heute eine Invariante, weil Ware sonst
liegen bliebe. Vorgesehen:

- Für den Spieler gilt die Invariante „unbezahlt nur in der Einheit des
  Betriebs“.
- Die Ware geht genau einmal zurück, wenn er die Einheit verlässt, sie
  zurücklegt oder der Betrieb schließt. Diebstahl gibt es im MVP nicht.
- Er stellt sich mit einer eigenen Wahl an der Schlange an und bezahlt über
  `checkout.pay`. Sein Platz verfällt nach 30 Echtsekunden Inaktivität
  (720 Ticks bei 1×). Bei 1× kommt jeden Tick eine Pose; Inaktivität heißt deshalb
  „keine Bewegung und keine Wahl“.

Zu lösen bleibt dort:

- **Menge:** Lebensmittel und Tafel geben so viel, wie der laufenden
  Haushaltsaufgabe fehlt. Der Spieler hat keine, bekäme also nie etwas. Er braucht
  eine eigene Regel für die Menge.
- **Ladenschluss:** `close_shop` lässt den Spieler aus. Die Rückgabe bei
  Ladenschluss braucht einen eigenen Schritt.
- **Festes Personal:** Der Spieler im Laden hält das Personal über den Schluss
  hinaus (offene Frage in Notiz 0026).
- Der Modus `Npc` steht fest in `queues.rs` und `tasks.rs`, und der Validator
  verbietet Spieler-Modi beim Nehmen von Ware.

### Randfälle

- **Zeitraffer:** Interaktionen zählen in Spielzeit und laufen bei jedem Faktor
  gleich. Die Simulation nimmt Eingaben bei jedem Faktor an. Dass eine Eingabe
  den Zeitraffer beendet, ist Aufgabe von 4.4.
- **Ereignissprung:** Pose, Wahl und Abbruch sind Intents, ihr Tick wird immer
  gerechnet. Der Ort ändert sich nur mit der Pose.
- **Leere Bedürfnisse:** Werte enden bei 0, sonst geschieht nichts. Alle
  Interaktionen bleiben möglich, sonst gäbe es eine Sackgasse.
- **Leere Kasse:** Sie wird nie negativ. Was Geld kostet, wird mit Grund
  abgelehnt.
- **Laden schließt:** Was läuft, endet regulär, Neues beginnt nicht. Hinausgeschickt
  wird der Spieler nicht. Das ist eine Abweichung: Bewohner brechen ab und gehen.
- **Zweiter Spieler, Viertel ohne Spielerwohnung:** Fehler beim Aufbau.

### Andockstellen

4.1 ist erst fertig, wenn Miete und Status-Effekte angedockt sind.

- **#55 Miete:** `spawn_player` legt Haushalt und Konto an. Der Vertrag entsteht
  gleich danach mit derselben Funktion wie für andere Haushalte. Die Stelle ist
  im Code markiert.
- **#57 Status-Effekte:** Der Spieler entsteht über `spawn_agent` und bekommt
  dieselben Komponenten wie alle.
- **4.5 Autopilot:** Er hebt die Ausnahmen für `PlayerControlled` auf, statt eine
  zweite Steuerung zu bauen.

### Aufteilung

1. **Agent:** Entstehung, Startausstattung, Ort aus der Pose, Ausnahmen, Hash. Bis
   Teil 2 prüft `ChooseInteraction` weder Ort noch Zugang, und Weggehen bricht
   nichts ab. Kein ausgelieferter Weg sendet bis dahin eine Wahl.
2. **Interaktionen:** starten, abbrechen, Antwort, `PlayerAuto`, Kochen mit Zutat.
3. **Einkaufen:** Ware nehmen, anstehen, bezahlen, zurückgeben.
4. **Ansicht:** Spieler anlegen, eigene Kapsel ausblenden, Sperren fest an mit dem
   Zugang des Agenten, Fadenkreuz mit Gründen. Bis dahin lässt `city_view` das
   Feld `player` weg und meldet das.

## Vorläufig, Fragen an Peter

1. **Womit fängt der Spieler an?** Vorläufig 250 € und 6 Portionen im
   Kühlschrank, genug für knapp drei Tage. Der Plan nennt „etwa eine Wochenmiete
   und Lebensmittel für einige Tage“; die Miete steht mit #55 fest. Empfehlung:
   dann nachstellen.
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
6. **Name und Persönlichkeit?** Vorläufig kein Name und neutral. Empfehlung: Name
   beim Start eines neuen Spiels, Persönlichkeit bleibt neutral.
7. **Ersetzt eine neue Wahl die laufende Interaktion?** Vorläufig nein, sie wird
   abgelehnt. Empfehlung: so lassen, sonst kostet ein Fehlklick den Schlaf.
8. **Wie lange wartet er am Tresen auf Personal?** Vorläufig so lange wie ein
   Bewohner, 10 Spielminuten (50 s bei 1×). Die 30 Sekunden aus dem Umsetzungsplan
   gelten für Untätige. Empfehlung: so lassen, abbrechen kann er jederzeit.
9. **Muss der Spieler nach Ladenschluss hinaus?** Vorläufig nein. Empfehlung: mit
   dem Einkauf entscheiden, zusammen mit dem Personal, das auf ihn wartet.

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
