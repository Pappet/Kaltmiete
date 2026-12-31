# 0062 – Tagesrückblick nach dem Schlafen

- **Status:** vorgeschlagen, elf Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-28
- **Phase:** 4 (M4, Aufgabe 4.12, Issue #174)
- **Bezug:** 0019 (Geld), 0031 (Miete), 0050 (Spieler), 0051 (Speicherstand), 0057 (Postfach),
  0059 (Zeitraffer), 0060 (Szenario-Start)

> **Ergänzt durch Notiz 0066 (2026-12-30):** Der Rückblick kommt höchstens einmal je Tag, beim Aufwachen
> zwischen 04:00 und 20:00; Schlaf in Stücken zählt zusammen. Wer nachts wach bleibt, bekommt ihn um 04:00.

## Kontext

Wer aufwacht, soll sehen, was seit dem letzten Mal mit dem Geld war und was als Nächstes kommt.
Die Buchungen dafür stehen bisher nur in einem Ringpuffer (`Bookings`), der verdrängt und nicht
gespeichert wird. Der Rückblick braucht eigene Summen, und jede Änderung der Kasse muss in genau
einem stehen.

## Entscheidung

### Zeitraum

Ein Zeitraum beginnt mit dem Einzug und endet, wenn der Spieler nach mindestens vier Spielstunden
Schlaf aufwacht. Im selben Tick beginnt der nächste.

- **Schlaf** ist jede Interaktion mit `ends_before_work`, dieselbe Frage wie beim Wecker (Notiz
  0059). Der Tag `sleep` taugt nicht: Er dient der Planung und dem Raumklima und könnte auch an
  einem Nickerchen hängen.
- **Aufwachen** ist das Ende der Interaktion, regulär, durch den Wecker, mit `F` oder durch jeden
  anderen Abbruch. Hält nur der Zeitraffer, etwa bei einem roten Bedürfnis, schläft der Spieler
  weiter, und es gibt keinen Rückblick. Im Autopilot gilt dasselbe.
- **Kürzerer Schlaf** schließt nichts ab, die Summen laufen weiter. Die Grenze steht in
  `balance.ron` (`player.recap_sleep_minutes`).
- **Gleicher Tick:** Der Zeitraum schließt erst am Ende des Ticks, nach Zahltag und Miete
  (`recap::close_due`). Wer am Zahltag genau um 08:00 aufwacht, sieht beide schon darin. Kommt im selben
  Tick die Räumung, entsteht ein Zeitraum, nicht zwei. Die Markierung dafür gilt nur innerhalb des Ticks
  und steht weder im Hash noch im Speicherstand.
- **Auszug:** Der Abbruch des Schlafs durch die Räumung schließt nicht. Der letzte Zeitraum endet erst
  nach Kaution und „Wegzug“, sonst fehlten beide.

### Zustand

`Ledger` trägt `recap: Option<Recap>`: den laufenden Zeitraum mit Beginn, Anfangsstand, Einnahmen und
Ausgaben je Art und der ersten Nachrichten-ID, dazu den vorigen mit Ende, Endstand und End-ID. Er steht im
Kontenbuch, weil `economy::post` die einzige Stelle ist, an der sich ein Kontostand ändert, und
alle Aufrufer dort nur Kontenbuch und Protokoll in der Hand haben. `Ledger::transfer` ist jetzt
privat: An `post` vorbei bucht niemand.

- `RecapKind::of` ordnet jede Buchungsart (`BookingPurpose`) einer Zeile zu, als `match` ohne `_`.
  Eine neue Buchungsart übersetzt erst, wenn sie dort steht.
- Beim Abschluss prüft eine `debug_assert`: Anfangsstand + Einnahmen − Ausgaben = Kontostand.
- Nachrichten stehen nicht noch einmal darin, nur ihr ID-Bereich. Hat das Postfach eine schon
  verdrängt (Obergrenze 50), zählt der Rückblick sie als weitere.
- **Hash:** Der Zustand lässt sich aus dem übrigen nicht ableiten, denn das Protokoll ist nicht gespeichert.
  Er steht deshalb im Hash. Ohne Spieler gibt es ihn nicht, alle Hashes ohne Spieler bleiben
  bitgleich; die mit Spieler ändern sich, auch der in Notiz 0057 genannte.
- **Speicherstand:** ein neues Feld im Kontenbuch, das ohne Spieler fehlt. Ein Stand von vorher
  beginnt den Zeitraum beim Laden, mit Kontostand und Postfach von da. Der neue Wert in `balance.ron`
  ändert die Prüfsumme des Contents, deshalb laden solche Stände mit dem üblichen Hinweis (Notiz 0051).

### Seite

Beim Aufwachen kommt eine ganze Seite: Kontostand und Änderung, Geld nach Art, was war, was kommt
(nächste Miete, Rückstand, Auszug). Beim Kontostand steht die Uhrzeit des Aufwachens. Der Ausblick gilt
beim Lesen; wer später nachliest, sieht dort „Was kommt, Stand Mo 08:05“. Sie deckt das Bild, damit nichts daneben ablenkt. Die Zeit steht,
jede Taste oder ein Klick schließt.

- Die Tasten leert ein System direkt nach Bevys Eingabe (`recap::guard`), solange sie offen ist. Kein anderes
  System sieht die Taste, die schließt. Danach gilt eine gehaltene Taste weiter als gehalten,
  aber nicht als neu gedrückt, auch wenn bei Rucklern Wiederholung und Loslassen zusammen ankommen.
- Was beim Öffnen schon gehalten ist, schließt nicht, auch nicht über die Tastenwiederholung.
  Dazu zählt die ersten 0,6 Echtsekunden keine Taste; erst dann steht „Weiter mit jeder Taste“ da.
  Umschalt, Alt, Super und Druck schließen nie, und solange Alt oder Super gehalten ist, auch keine
  andere Taste: Damit wechselt man das Fenster oder macht ein Bild.
- Einblendungen und Hinweise laufen dahinter nicht ab.
- Bei offenem Postfach (`P`) öffnet `B` den letzten Rückblick wieder, `U` schaltet das Öffnen von selbst aus und
  an. `--ohne-rueckblick` beginnt mit ausgeschaltetem. Beide Tasten stehen im Postfach, sobald es einen
  Rückblick gibt; die übrige Anzeige bleibt, wie sie ist.
- Im Autopilot und im Beobachter kommt die Seite nicht von selbst. **Gewollte Ausnahme:** Nach einer
  Räumung kommt sie zu Fuß auch aus dem Autopilot, denn damit ist das Spiel für den Spieler zu Ende. In Aufnahmen nur über die Zeile
  `rueckblick … auf`; auch die Tasten im Postfach fehlen dort. Läufe ohne Spieler haben das Plugin nicht.
- Öffnen und Schließen sind reine Ansicht ohne Intent. Eine Aufzeichnung spielt bitgleich nach.

„Nächste Schicht“ steht mit einer Stelle zuerst da (Notiz 0063). Der Ausblick ist eine
Liste von Zeilen.

## Alternativen

- **Aus `Bookings` summieren:** verworfen, der Puffer verdrängt und fehlt nach dem Laden.
- **Eigene Ressource statt Feld im Kontenbuch:** verworfen, jede der Buchungsstellen müsste sie zusätzlich
  ausleihen, und eine neue könnte es vergessen.
- **Rückblick jeden Morgen um dieselbe Zeit:** verworfen, das Issue knüpft ihn an den Schlaf.
- **Kasten neben dem Spiel wie das Postfach:** verworfen, dort ist der Platz knapp und die Anzeige
  schon voll.

## Folgen

- Eine neue Buchungsart braucht eine Zuordnung und, wenn sie eine neue Zeile will, eine Variante am
  Ende von `RecapKind` mit Namen in `recap_text`.
- Nur der letzte Rückblick bleibt erhalten. Eine Übersicht über Wochen (nicht Teil des Issues)
  bräuchte mehr Zustand.
- Wer den Schlaf in Stücken unter vier Stunden nimmt, bekommt keinen Rückblick, bis er einmal
  länger schläft.

### Geprüft durch Tests

- `city_sim/src/player/recap/tests.rs`: Grenze auf den Tick, Halt ohne Aufwachen, Aufwachen am Zahltag, Räumung im Schlaf
  und im Tick des Weckers, Abbruch beim Laden,
  abgelehnte Buchungen, jedes Feld im Hash.
- `city_headless/tests/rueckblick.rs` (Release): Autopilot über neun Tage mit Seeds 1–3, Zahltag und
  Räumung. Alle Zeiträume schließen aneinander an und stimmen auf den Cent mit dem Protokoll überein, mit und
  ohne Ereignissprung und bei stündlichem Speichern und Laden.
- `city_sim/src/save/tests.rs`: alter Stand ohne Rückblick; `city_headless/tests/szenario_start.rs`:
  Nur mit Spieler steht er im Zustand.
- `city_view`: Texte wörtlich, Tasten bei 30, 60 und 144 Hz mit gehaltener und wiederholter Taste,
  Nachspielen, Serie `shots/rueckblick.txt`.

## Vorläufig, Fragen an Peter

1. **Vier Spielstunden als Grenze.** Empfehlung: so lassen, ein Nickerchen soll nicht unterbrechen.
2. **Eine ganze Seite statt eines Kastens.** Empfehlung: so lassen, die übrige Anzeige war dir schon zu voll.
3. **0,6 Sekunden Sperre nach dem Öffnen, danach schließt jede Taste und auch ein Klick.** Empfehlung: am
   Laptop ausprobieren.
4. **`B` und `U` im Postfach.** Empfehlung: so lassen, beide Tasten waren frei.
5. **Abschalten gilt bis zum Beenden,** dauerhaft nur mit `--ohne-rueckblick`, weil die Ansicht noch keine
   Einstellungen speichert. Empfehlung: so lassen, bis es Einstellungen gibt.
6. **Im Autopilot kommt die Seite nicht von selbst.** Sie hielte sonst ein Spiel an, dem niemand
   zusieht. Empfehlung: so lassen.
7. **Nach einer Räumung kommt sie sofort,** als letzter Rückblick mit Kaution und mitgenommenem
   Rest. Empfehlung: so lassen, bis #171 regelt, was danach geschieht. Zum Autopilot siehe 11.
8. **Miete und Sozialleistung stehen zweimal da,** als Betrag und als Nachricht unter „Was war“. Empfehlung:
   ansehen; die Nachrichten zum Geld lassen sich leicht weglassen.
9. **Nur der letzte Rückblick lässt sich nachlesen.** Empfehlung: so lassen.
10. **Aufstehen mit `F` nach vier Stunden zählt als Aufwachen.** Empfehlung: so lassen.
11. **Die Räumung zeigt die Seite auch im Autopilot und hält das Spiel an,** anders als sonst (Frage 6).
    Empfehlung: so lassen, für den Spieler ist es dann zu Ende. *Nachtrag:* Hinfällig, das Spiel geht
    weiter (Notiz 0070); im Autopilot öffnet die Seite nach der Räumung nicht mehr.
