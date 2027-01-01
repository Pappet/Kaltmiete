# 0080 – Auszug mit Koffer zur Tram

- **Status:** vorgeschlagen, ein Punkt festgelegt (Frage 2), zehn vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 4 (M4, Folgeaufgabe aus 2.9, Issue #206)
- **Ergänzt:** 0031 (Auszug, Frage 1), 0040 (LOD-Zuweisung), 0047 (Auszug aus Unzufriedenheit),
  0051 (Speicherstand)
- **Bezug:** 0008 (Reisen Kante für Kante), 0037 (Bewegung in LOD 0), 0070 (der Spieler bleibt), 0079
  (Figuren tragen Gegenstände)

## Kontext

Wer auszog, verschwand um 08:00 auf der Stelle, auch vor den Augen des Spielers. Issue #206
verlangt einen sichtbaren Weg mit Koffer zur Tram. Dabei darf die Räumung nicht scheitern, die
Wohnung ist ab 08:00 frei, und Geld, Vertrag und Hash hängen nicht davon ab, ob jemand zusieht.

## Entscheidung

### Der Auszug bleibt, wie er war

`rent::move_out` erledigt um 08:00 weiter alles in einem Tick: Tasks abbrechen, Vertrag und Kaution
abrechnen, Agenten entfernen, Kasse als „Wegzug“ schließen (Notiz 0031). **Erst danach** entsteht je
Mitglied ein `Departure` (`city_sim::departure`), der zur Tram geht. Er ist kein Agent: ohne
Haushalt, Geld, Ware, Bedürfnisse, Slot und Entscheidung, und er steht in keinem Index. Deshalb
kann sein Weg nichts am Auszug ändern, auch wenn er scheitert.

Räumung und Kündigung durch den Mieter nehmen denselben Weg. Der geräumte Spieler bleibt im
Viertel (Notiz 0070).

### Weg und Frist

- **Kante für Kante** mit denselben Wegkosten wie Bewohner, nach jeder Ankunft neu gesucht. Das Ziel
  ist der letzte Ort vor der Außenwelt, in `mini` die Haltestelle. Mit der Ankunft dort ist er fort,
  wie jeder Fahrgast (Notiz 0037).
- **Zugang** wie ein Besucher (`visitor_access`): aus der Wohnung hinaus, aber nicht zurück.
- **Start** dort, wo er um 08:00 ist, seit dem Nachtrag unten fast immer zu Hause. Wer schon an der Haltestelle, in der Tram oder in der Außenwelt
  ist, geht sofort.
- **Versperrt:** Er wartet und sucht alle fünf Spielminuten neu.
- **Frist:** 30 Spielminuten (`rent.move_out_minutes`), bei 1× zwei Minuten. Dann ist er fort, wo
  immer er steht. Ziehen in `mini` am Dienstag alle zugleich aus, dauert der längste Weg 13,0
  Spielminuten; ein Test verlangt, dass die Frist mindestens das Doppelte lässt.

### Zustand, Hash, LOD

- Neue Ressource `Departures`, im Speicherstand und im Hash. Leer schreibt sie nichts, und alte Stände
  laden weiter. **Der Hash weicht deshalb nur ab, solange jemand unterwegs ist**, höchstens bis 08:30
  am Tag des Auszugs. Danach ist er derselbe wie ohne den Weg (Test
  `the_walk_changes_nothing_else`).
- **Der Weg wird immer gerechnet,** auch weit weg vom Spieler. Das Issue erlaubt dort den sofortigen
  Abgang; dann hinge der Zustand aber von der Kamera ab. Er kostet wenige Wegsuchen je Auszug.
- **LOD 0:** Ein Ausgezogener bekommt nach denselben Regeln wie ein Bewohner einen Körper und zählt
  ins Budget. Hatte der Bewohner schon einen, geht der über, und er steht aus dem Bett auf, statt zu
  springen.
- **Ereignissprung:** hält bei jeder Ankunft und bei der Frist.

### Ansicht

- `city_scene` zeigt Ausgezogene wie Bewohner, dieselbe Figur und Farbe, mit „zieht aus“ und
  `AgentVisual::luggage`. Das Feld zum Bewohner nennt Ziel und Frist, die Folgekamera bleibt an ihm.
- **In der Hand der Figur** hängt `props/clutter/suitcase.glb` als Eintrag der Tabelle aus Notiz 0079,
  aufrecht unter der rechten Faust, die lange Seite in Laufrichtung, zu sehen bis 40 m. Dort gilt wie für
  alles: in der rechten Hand nur ein Gegenstand. Die Regeln kommen jetzt ohne Agenten aus.
- **Nach dem Laden eines Stands** mitten im Auszug (Notiz 0074) stehen Figur und Koffer wieder da, und von
  den alten bleibt keiner.
- **Neben einer Kapsel** zeichnet `city_view::luggage` einen Quader.

## Messung

- **Gegen main, zehn Szenarien** (Seed 1, darunter `zahlungsunfaehiger_mieter`,
  `vernachlaessigter_mangel`, `raeumung_spieler` und `mini_56_tage_gebraucht`): Jeder Tages-Hash und
  jede Kennzahl ist gleich. Anders ist nur `schedule_runs` am Tag des Auszugs: 7 und 3 Schritte mehr.
- **Dauer:** `vernachlaessigter_mangel` 3,3 Spielminuten von der Wohnung bis zur Haltestelle (bei 1× rund
  13 s), `zahlungsunfaehiger_mieter` 10,7 (rund 43 s).
- **LOD 0:** Ziehen alle zugleich aus, gehen bis zu 15 Körper, ohne Sprung, Ersatzstrecke oder Abgleich.
- **Rechenaufwand** nach Notiz 0072: 0,3 % mehr als main auf derselben Maschine.

## Alternativen

- **Task „Auszug“ für den Bewohner:** Er bliebe bis zur Tram Agent mit Haushalt oder bräuchte überall
  eine Ausnahme (Aktionswahl, Bedürfnisse, Schicht, Melder, Rufe). Und ein Task kann abbrechen.
- **Agent ohne Haushalt:** Er gälte als wohnungslos, ginge in die Notunterkunft und zählte in jeder
  Kennzahl mit.
- **Nur in der Ansicht:** Nach dem Laden wäre er weg, und Türen, Wege und Zeiten müssten dort noch
  einmal entstehen.
- **Weit weg sofort gehen:** siehe oben.

## Vorläufig, Fragen an Peter

1. **Frist 30 Spielminuten.** Empfehlung: so lassen, gut das Doppelte des längsten Wegs.
2. **Wer um 08:00 unterwegs ist, geht von dort?** Das traf viele: Am Dienstag waren um 08:00 nur 7
   von 30 Bewohnern in ihrer Wohnung. **Festgelegt (Peter, 2027-01-01):** Nein. Wer auszieht, bleibt an
   dem Morgen zu Hause, arbeitet nicht und geht um 08:00 von dort mit Koffer zur Tram. Siehe Nachtrag.
3. **Bewohner eines Haushalts gehen gleichzeitig los,** jeder für sich. Empfehlung: ausprobieren.
4. **Wer bei der Frist noch vor einer versperrten Tür steht, verschwindet dort.** Empfehlung: so
   lassen; im Spiel sperrt bisher niemand Türen ab.
5. **Jeder trägt einen Koffer,** alle denselben. Empfehlung: so lassen.
6. **Er steigt mit der Ankunft an der Haltestelle ein,** ohne auf eine Tram zu warten. Empfehlung: so
   lassen, bis es sichtbare Trams gibt.
7. **Der Koffer hängt immer aufrecht unter der Faust** und schwingt mit ihr vor und zurück. An den
   echten Figuren hat es noch niemand gesehen. Empfehlung: an den Bildern entscheiden.

## Folgen

- Wer alle Personen im Bild sucht, darf nicht nur den `AgentIndex` fragen: `SimWorld::departures`,
  `SimWorld::body` kennt beide.
- **Grenze:** Geht eine Tür zu, während er schon auf sie zugeht, kehrt sein Körper in LOD 0 erst drinnen
  um. Bewohner bleiben davor stehen (Notiz 0037, Nachtrag).
- Der Monitor führt Ausgezogene nicht in der Liste der Bewohner.
- Den Zuzug mit Koffer (M5) kann dieselbe Darstellung zeigen, der Weg dorthin ist neu zu bauen.

## Nachtrag: Tram im Bild (Issue #300, 2027-01-01)

Zu Frage 6: In der Simulation ist weiter fort, wer die Haltestelle erreicht. Im Bild wartet er dort mit dem Koffer
auf die nächste Tram und steigt ein (Notiz 0087).

## Nachtrag: Am Morgen des Auszugs zu Hause (2027-01-01)

Zu Frage 2. Code: `city_sim::rent::moving_day`.

- **Wer:** alle Mitglieder des Haushalts, bei Räumung und bei eigener Kündigung. Nicht der Haushalt des
  Spielers: Geräumt bleibt er im Viertel (Notiz 0070), und niemand hält ihn fest. Zahlt er rechtzeitig,
  ist an seinem Tag nichts anders gewesen. Bei allen anderen hält eine Zahlung nach der Kündigung den
  Auszug nicht auf (Notiz 0031).
- **Keine Schicht an dem Tag.** Im Tagesplan steht dafür Freizeit. Der Betrieb plant ohne ihn wie bei
  einer Krankmeldung: Fehlt das ganze Personal, kommt eine Aushilfe (Notiz 0094), und zwar zur
  normalen Zeit, weil der Auszug schon am Vortag um 04:00 bekannt ist. Wer selbst auszieht, springt an
  dem Tag nirgends ein. Der Handwerker bekommt an dem Morgen keinen Auftrag.
- **Nichts außer Haus, von dem er nicht bis 08:00 zurück wäre,** gerechnet mit der längsten Dauer und dem
  Heimweg, ab 24 Stunden vorher und außerhalb der Schicht. Essen, Waschen und Schlafen zu Hause gehen
  weiter. Wer an dem Tag untätig draußen steht, geht heim.
- **Der Auszug bleibt, wie er war.** Wer trotzdem nicht zu Hause ist (ausgesperrt, noch unterwegs), geht
  von dort los.
- **Lohn:** nichts Neues. Der Zahltag vergütet die Woche davor; für die angebrochene gab es nach einem
  Auszug schon bisher nichts.
- **Kein neuer Zustand:** Alles folgt aus dem Vertrag. Ein alter Stand, gespeichert zwischen 04:00 am
  Vortag und dem Auszug, behält die schon geplante Schicht.
- **Report:** „Schichtzeit“ verlangt am Tag des Auszugs keine Schicht mehr.

### Messung

Wer um 08:00 zu Hause ist und von dort losgeht, Seeds 1–12, „vorher“ auf main 4353630 (mit #351):

| | vorher | nachher |
| --- | --- | --- |
| `vernachlaessigter_mangel` | 23 von 36 | 36 von 36 |
| `zahlungsunfaehiger_mieter` | 9 von 12 | 12 von 12 |
| `handwerker_auszug` (Test, zwei Haushalte) | 31 von 54 | 54 von 54 |
| alle 30 zugleich, Dienstag und Sonntag, Seeds 1–8 | Dienstag, Seed 1: 7 von 30 | 480 von 480 |

Läufe ohne Auszug sind unverändert, mit allen Hashes (zwölf Szenarien gegen main, Seed 1: Nur
`vernachlaessigter_mangel` und `vertretung_28_tage` weichen ab, in beiden zieht jemand aus). Mit Auszug weicht der Hash ab dem Morgen davor ab, weil
der Tagesplan anders ist.

### Vorläufig, Fragen an Peter

8. **Kommt die Kündigung erst am Tag des Auszugs,** arbeitet er wie immer und geht von dort los. Mit den
   Fristen von sieben Tagen kommt das nicht vor. Empfehlung: so lassen.
9. **Kurze Wege am Morgen sind erlaubt,** etwa zur Bäckerei, wenn er sicher bis 08:00 zurück ist.
   Empfehlung: so lassen.
10. **Der ganze Arbeitstag entfällt,** auch eine Schicht, die erst nach 08:00 begonnen hätte. Dann ist er
    ohnehin fort. Empfehlung: so lassen.
11. **Der Handwerker nimmt an dem Morgen nichts an.** Ein Auftrag aus der Nacht wartet bis zum Folgetag,
    dann übernimmt ein auswärtiger Betrieb, wie bisher nach einem Auszug. Empfehlung: so lassen.
