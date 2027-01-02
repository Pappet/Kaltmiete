# 0108 – Der Spieler als Gast in der Kneipe

- **Status:** vorgeschlagen, sieben Punkte vorläufig
- **Datum:** 2027-01-02
- **Phase:** nach dem MVP (Aufgabe K2 aus Notiz 0105)
- **Ergänzt:** 0107 (Kneipe und Kater), 0060 (Startvorlagen)
- **Bezug:** 0050 (Spieler handelt), 0057 (Anzeige), 0066 (Ware unbezahlt), 0089 (Tragen)

## Kontext

Seit Notiz 0107 gehen die Bewohner in die Kneipe. Der Spieler konnte sich dort höchstens hinsetzen, bestellen konnte er
nicht. Er soll es mit denselben Tasten tun wie in Bäckerei und Kiosk, und er soll merken, wann es zu viel war.

## Entscheidung

- **Bestellen** am Ausschank: alle fünf Posten mit Preis, `Q` wählt, `E` bestellt. Bezahlt wird am Tresen wie im Laden.
- **Warum etwas nicht geht:** „geschlossen“, „ausverkauft“, „besetzt“ (Platz), „Geld reicht nicht“ (am Tresen), „erst
  etwas bestellen“ und „erst bezahlen“. Das letzte gilt überall: Auch wer unbezahltes Brot essen will, liest es jetzt
  statt „nichts zu essen dabei“.
- **Sitzen** dauert 25 bis 45 Minuten wie bei den Bewohnern, und die Wirkung kommt am Ende. Die Kamera setzt sich auf den
  Stuhl und sieht zum Tisch, danach sieht er sich frei um. Nur die Kamera: Läufer und gemeldete Pose bleiben, wo er
  stand, und für die Simulation ändert sich nichts.
- **Glas und Teller** hält er in Ego-Sicht vor sich, auch im Sitzen. Für die Simulation stecken sie weiter in der Tasche, denn
  sie haben keine Größe und lassen sich nirgends abstellen.
- **Früher aufstehen** (`F`): Er behält das Glas und hat nichts davon getrunken, wie bei anderem Essen am Platz. Er kann sich wieder
  setzen und fängt dann von vorn an.
- **Nicht mit hinaus:** Unbezahltes geht an der Tür zurück, wie überall. Bezahltes bleibt stehen, das Geld ist weg, und er liest „Stehen
  gelassen: 1 × Bier vom Fass“. Ins Gäste-WC darf er es mitnehmen, es gehört zum Betrieb.
- **Ladenschluss:** Wer sitzt, trinkt zu Ende. Was dann noch voll ist, wird abgeräumt, auch mit Meldung.
- **Zu viel:** Beim Bestellen steht hinter dem Getränk „(eins zu viel?)“, wenn es mit allem, was er schon getrunken hat und
  trägt, für einen Kater reichen kann. Gerechnet ist mit der kürzesten Zeit am Tisch, also eher zu früh gewarnt. Mit dem Glas,
  das die Grenze überschreitet, kommt einmal „Das war eins zu viel / Das gibt einen Kater“, doppelt so lange wie
  andere Meldungen. Das beantwortet Frage 4 aus Notiz 0107.
- **Der Autopilot** geht weiter nicht hin.
- **Startvorlage** `start/kneipe`: Sonntag, 20:50, vor der Tür. Dafür gibt es im Szenario das Feld `door`: Auf einem Gehweg mit
  mehreren Türen sagt es, vor welcher er beginnt. Nur die Ansicht liest es.

Die Regeln stehen in `player/shop.rs` (stehen lassen, Warnung) und `status.rs` (Grenze). Es gibt keinen neuen gespeicherten Zustand:
Spielstände und Hashes ohne Spieler bleiben gleich.

## Alternativen

- **Bezahltes zurücknehmen und Geld erstatten:** Dann wäre die Kneipe ein Lager ohne Risiko, und ein gezapftes Bier nimmt niemand
  zurück.
- **Bezahltes in der Tasche lassen:** Dort läge es für immer. Trinken geht nur an den Stühlen.
- **Beim Aufstehen anteilig trinken:** Das gibt es bei keinem Essen und Trinken, und der Anteil müsste in den Spielstand.
- **Den Läufer selbst auf den Stuhl setzen:** Er stünde in Möbel-Kollidern, und die Pose ginge an die Simulation.

## Vorläufig, Fragen an Peter

1. **Früher aufstehen kostet nichts,** das Glas bleibt voll. Empfehlung: so lassen, wie bei anderem Essen.
2. **Wer hinausgeht, verliert, was er bezahlt hat.** Empfehlung: so lassen, die Meldung sagt es.
3. **Nach Ladenschluss darf er austrinken.** Empfehlung: so lassen.
4. **Warnung beim Bestellen** „(eins zu viel?)“. Empfehlung: so lassen; sie verbietet nichts.
5. **Wortlaut** „Das war eins zu viel / Das gibt einen Kater“. Empfehlung: so lassen.
6. **Kamera auf dem Stuhl.** Sofa und andere Sitze zu Hause haben das nicht. Empfehlung: in der Kneipe ansehen, dann über die
   anderen entscheiden.
7. **Glas in der Hand statt auf dem Tisch.** Empfehlung: so lassen, bis die Einrichtung (K3) steht.

## Folgen

- Die Anzeige unter dem Fadenkreuz hat jetzt Platz für sechs statt fünf Zeilen.
- **Limonade** hat noch kein Modell und ist in der Hand ein schlichter Quader.
- Ein zweites Lokal bekommt alles ohne neuen Code, wenn seine Ware den Tag `pub_serving` trägt.
- K4 (Schicht am Tresen) kann auf Bestellen und Bezahlen aufbauen.
