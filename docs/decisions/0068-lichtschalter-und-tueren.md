# 0068 – Lichtschalter und Türen von Hand

- **Status:** vorgeschlagen, dreizehn Punkte vorläufig
- **Datum:** 2026-12-30
- **Phase:** 4 (M4, Issue #247, aus Peters erstem Spieltest)
- **Bezug:** 0034 und 0044 (Raumlicht), 0037 (Bewegung in LOD 0), 0041 (Türblätter),
  0043 (Zugangssperren), 0050 (Spieler-Agent), 0051 (Speichern), 0058 (Autopilot)

## Kontext

Bisher brennt die Lampe eines Raums, solange jemand darin ist, und Türen gehen vor
jedem auf. Beides rechnet nur die Ansicht. Für den Spieler wirkt das wie
Bewegungsmelder und Automatiktüren.

**Festgelegt (Peter, 2026-12-30):** Licht in Wohnungen und Räumen schaltet man
klassisch über Lichtschalter, nicht wie mit einem Bewegungsmelder. Türen öffnet und
schließt man per Aktion, außer vielleicht in Geschäften.

Zu klären ist, was davon in die Simulation gehört. Läufe ohne Spieler sollen
bitgleich bleiben, und je Frame darf nichts über alle Räume neu gebaut werden.

## Entscheidung

### In der Simulation steht nur, was der Spieler verstellt hat

Wo ein Bewohner Licht macht und welche Tür er benutzt, folgt schon aus dem Zustand:
Ort, Tätigkeit, Weg und Uhrzeit. Das noch einmal zu speichern, brächte nichts Neues.
Neu ist nur, was von Hand geschieht. Deshalb gilt:

| | Simulation (Hash, Spielstand) | Ansicht |
| --- | --- | --- |
| Licht | `HandLamps`: Räume, deren Lampe der Spieler gestellt hat, an oder aus | Regel für alle anderen Räume, Überblenden, Schalter im Bild |
| Türen | `OpenDoors`: Türen, die der Spieler offen gelassen hat, und von welcher Seite | Schwung der Blätter, Türen vor Bewohnern, Sperrfläche in geschlossenen Türen |

- Ohne Spieler sind beide Listen leer. Sie kosten dann nichts und schreiben nichts in
  den Hash; alle Hashes bleiben.
- Eingaben sind `Intent::SwitchLamp` und `Intent::SetDoor`. Sie nennen Orte mit ihrer
  stabilen ID und den gewünschten Zustand, nicht „umschalten“. Protokoll und Spielstand
  tragen beide.
- Die Simulation prüft, dass der Spieler am Raum oder an der Tür steht, dass der Raum
  einen Schalter hat und dass er durch die Tür darf.
- Ob Licht brennt oder eine Tür offen steht, ändert an der Simulation nichts: weder
  Wege noch Zugang, Klima oder Stimmung.

### Licht

| Raum | Wer schaltet | In `mini` |
| --- | --- | --- |
| Wohnungen, Backstube, Personalraum, Lager, Gemeindesaal, Waschraum (Notiz 0067), Schlafsaal, Notbad | ein Schalter je Raum | 51 |
| Treppenhäuser und Keller | Zeitlicht: brennt im Dunkeln, solange jemand da ist. Im Treppenhaus auf allen dunklen Stockwerken zugleich, der Keller zählt für sich (Peter, 2027-01-01) | 10 |
| Agentur, Bäckerei, Kiosk, Tafel | nach Öffnungszeit, danach wie ein Zeitlicht | 4 |

Welcher Raum wie geschaltet wird, sagt `PlaceMeta::lamp` in `city_content`, für
Simulation, Ansicht und Schalter gleich.

- **Schalter:** innen neben der Tür, auf der Seite der Klinke, 1,10 m hoch. Hat ein Raum
  mehrere Türen, sitzt er an der, durch die man von draußen kommt. Der Keller hat keine
  Tür und deshalb Zeitlicht. Die Lage folgt aus dem Grundriss
  (`city_graybox::switches`); davor steht nichts, was höher als der Schalter ist.
- **Spieler:** `E` am Schalter, bis 2 m und nur in dem Raum, in dem er steht. Wer
  hineingeht, macht kein Licht, und wer hinausgeht, macht keins aus. Das gilt auch, wenn
  er schläft oder die Zeit rafft.
- **Bewohner** machen Licht, wenn es im Raum dunkel ist (unter 150 ‰ wie bisher) und sie
  dort wach sind oder dorthin gehen. Es geht aus, wenn der letzte hinausgegangen ist,
  schläft oder es hell genug wird. **Neu:** Wer nur hindurchgeht, macht keins, lässt es
  aber an. Damit blitzt das Wohnzimmer nicht mehr auf, wenn jemand nachts ins Bad geht.
- **Beide im selben Raum:** Die Stellung des Spielers gilt, bis dort ein Bewohner kommt,
  geht, einschläft oder aufwacht. Dann schaltet der wieder selbst. Geht der letzte und
  der Spieler ist noch da, bleibt es, wie es ist.
- **Autopilot:** Der Spieler schaltet dann wie ein Bewohner. Schaltet er ihn aus, brennt
  das Licht weiter, bis er hinausgeht oder drückt.
- **Einzug im Dunkeln** (vor 08:00 und ab 16:00): In der eigenen Wohnung brennt Licht.
  Sonst begänne das Spiel um 07:00 mit der Suche nach dem Schalter.
- **Zeitraffer:** Das Nachleuchten aus Notiz 0044 bleibt. In keinem Raum wechselt das Licht
  öfter als zweimal je Sekunde (`lampen_bei_120x_ruhig`).
- **Arbeitslicht** (`T`): Schalter gehen weiter, man sieht die Wirkung nur am Text.

Das Licht wird weiter in die eine Textur gemalt; je Bild wird nichts gebaut. Die
Schalter sind je Gebäude und Stockwerk zwei feste Meshes.

### Türen

- **Spieler:** `E` öffnet und schließt, bis 2 m. Getroffen wird die geschlossene Tür, das
  offene Blatt oder die leere Öffnung, wenn dahinter nichts in Reichweite steht. Eine Tür
  bleibt, wie er sie lässt. Das Blatt schwingt von ihm weg.
- **Ladentüren** zur Straße (Agentur, Bäckerei, Kiosk) gehen weiter von selbst auf.
- **Bewohner** öffnen vor sich, und die Tür schließt 2 s nach ihnen; das war schon so und
  bleibt nur Bild. Neu: Hat der Spieler die Tür offen gelassen, schließt sie, wer
  hindurchgeht. Ihr Weg, ihre Ankunft und ihr Tag ändern sich nicht
  (`bewohner_schliessen_hinter_sich`). Der Autopilot zählt als Bewohner.
- **Aufhalten:** Eine geschlossene Tür hält den Spieler mit derselben unsichtbaren Fläche
  auf wie eine gesperrte (Notiz 0043). Sie weicht, sobald das Blatt zu zwei Dritteln offen
  ist, also auch, wenn gerade ein Bewohner hindurchgeht. Bewohner stoßen an keine Fläche.
- **Niemand wird eingeklemmt:** Die Fläche schließt nie auf dem Spieler, und das Blatt
  hat weiter keine Kollision. Steht er in der Öffnung oder auf der Seite des Blatts davor,
  wartet es, bis er weg ist. Geprüft stehend, gehend und rennend, von beiden Seiten.
- **Verschlossen** bleibt verschlossen. Kommt der Spieler aus einem Raum, in den er nicht
  zurückdürfte, fällt die Tür hinter ihm zu, ebenso, wenn sich sein Zugang ändert.
- **Laden mitten in der Bewegung:** Im Stand steht nur offen oder zu. Das Blatt schwingt
  danach in die richtige Lage.
- **Sicht:** Blatt und Zarge verdecken wie bisher dort, wo sie stehen. Licht fällt weiter
  nicht durch Türen (Grenze aus Notiz 0044).
- **Ohne Spieler im Lauf** (`--beobachter`, Messung) und in Aufnahmeserien gehen in
  First-Person alle Türen von selbst auf, und Licht macht, wer im Raum steht, wie bisher. Das
  hält Messszenen und Bilder vergleichbar.

## Prüfung

- Hashes ohne Spieler, Seed 1, drei Tage, mit und ohne `--nav grid` unverändert:
  `b03116d947376148`, `5bf117e410e350be`, `33fc744c5df50829`.
- Mit Spieler ändern sie sich, sobald eine Lampe gestellt oder eine Tür offen ist. Wegen
  des Lichts beim Einzug gilt das meist ab dem ersten Tick.
- Voller Lauf, Ereignissprung und Laden mittendrin geben dieselben Hashes, mit Griffen an
  Lampen und Türen in Räumen von Bewohnern.
- Alte Spielstände laden: Beide Listen sind dann leer, die Wohnung des Spielers ist also
  dunkel, bis er schaltet. Alte Protokolle bleiben lesbar, Fahrten mit Spieler aber nicht
  hash-gleich.

## Alternativen

- **Schalterstellung aller Räume in der Simulation.** Klingt klassischer, speichert aber,
  was schon aus Ort und Uhrzeit folgt. Es änderte alle Hashes, und die Simulation müsste
  das Tageslicht je Raum kennen, das heute aus der Graubox kommt.
- **Offene Türen als Zustand für alle.** Dasselbe Bild, dazu zwei Ereignisse je Durchgang
  und Bewohner.
- **Türblätter mit Kollision.** Schon in Notiz 0043 verworfen: Sie schieben oder klemmen
  ein.
- **Zwei Schalter in Räumen mit mehreren Türen.** Bequemer, aber mehr Kästen an der Wand.

## Grenzen

- Geht der letzte Bewohner aus einem Raum, in dem der Spieler steht, bleibt das Licht nur
  in der Ansicht an und nicht im Stand, solange der Spieler nicht selbst gedrückt hat.
- Die Wippe des Schalters bewegt sich nicht, und nichts klickt: Es gibt noch keinen Ton.
- Wer rennend auf eine Tür zuläuft, muss kurz warten, bis das Blatt weit genug offen ist.

## Offene Fragen an Peter

Alles vorläufig, die Empfehlung ist jeweils gebaut:

1. **Zeitlicht** im Treppenhaus und im Keller statt Schalter?
2. **Läden:** Licht nach Öffnungszeit, ohne Schalter für den Spieler?
3. **Ein Schalter je Raum**, an der Tür nach draußen, oder an jeder Tür einer?
4. **Einzug im Dunkeln mit Licht** in der eigenen Wohnung?
5. **Beim Schlafengehen** bleibt das Licht des Spielers an, bis er es ausmacht. Oder soll
   es mit dem Schlaf ausgehen?
6. **Wer nur durchgeht**, macht kein Licht. Stört es, dass Bewohner so im Dunkeln durch
   das Wohnzimmer gehen?
7. **Schaltet der Spieler einem Bewohner das Licht aus**, bleibt es aus, bis dort jemand
   kommt oder geht. Soll der Bewohner es gleich wieder anmachen?
8. **Haustüren** auch mit `E`? Sie zählen hier nicht als Geschäft, ebenso wenig Tafel,
   Gemeindesaal und die Tür der Backstube zur Straße.
9. **Offen gelassene Türen** bleiben offen, bis jemand hindurchgeht. Soll die
   Wohnungstür von selbst zufallen?
10. **Bewohner schließen auch hinter sich**, wenn der Spieler die Tür aufhält?
11. **Türen fallen zu**, wo er nicht zurückdarf?
12. **Rennen:** Soll eine Tür beim Dagegenlaufen aufgehen, ohne `E`?
13. **Eine offene Tür hat keine Folgen** für Wärme, Einbruch oder Nachbarn. Reicht das?

## Folgen

- Neue Räume brauchen eine Tür mit freier Wand daneben oder ein Zeitlicht. Der Test
  `jeder_raum_hat_einen_schalter` schlägt sonst an.
- Wer in Tests zu Fuß durch Türen geht, muss sie öffnen (`locks::tests::follow` tut es).
- Ton (Klick, Tür) und eine bewegte Wippe können an `Lit` und `DoorState` hängen.
