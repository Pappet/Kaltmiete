# Spike: Lichtfeld

Wegwerf-Code zu Notiz 0101. Er backt das Licht aller Lampen von `mini` auf der CPU in Gitter je Raum,
misst Zeit, Speicher und die Kante im Treppenhaus und zeichnet Vergleichsbilder (links heute, rechts
Feld). Das Bild „heute“ rechnet mit den Werten aus `daylight.rs`, ist aber kein Bild aus dem Spiel.

```bash
cd spikes/lichtfeld
cargo run --release -- 0.25 96 /tmp/bilder a_stairs_0,a_stairs_1,bakehouse
```

Argumente: Gitterweite in Metern (draußen doppelt), Strahlen je Punkt, Ordner für Bilder, nur diese Räume.
Ohne die letzten beiden rechnet er das ganze Viertel, mit `0.5 16` in rund zehn Sekunden.
