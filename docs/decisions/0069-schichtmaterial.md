# 0069 – Schichtmaterial: Stapel, Auflagen und Umgebung

- **Status:** angenommen
- **Datum:** 2026-12-31
- **Phase:** 3
- **Berührt:** 0005 (Graubox), 0044 (Tageslicht), 0055 (Möbelmodelle)

## Kontext

Kaltmiete soll nach einem abgenutzten Berliner Kiez aussehen, mit sichtbar groben Texeln.
Ein erster Versuch (Branch `feat/pixel-textures-prototype`) legt sechs Kacheltexturen auf die
Graubox. Schäden sind dort fest eingemalt und wiederholen sich alle 2 m, und jede neue
Oberfläche braucht ein eigenes Bild.

Gewünscht ist etwas anderes: Jede Art von Fläche hat ihren eigenen Aufbau aus Schichten. Rost
oder Schmutz gibt es nur einmal und sie passen auf alles, auch auf Möbel. Und die Umgebung
bestimmt mit, wo etwas schmutzig, nass oder kaputt ist.

## Entscheidung

**1. Vier Bausteine, alle in `assets/materials/materials.ron`.**

| Baustein | Inhalt |
| --- | --- |
| `textures` | Grundtexturen: sauber, kachelbar, 64 px/m, als Formel in `city_materials::pattern` |
| `surfaces` | Bauflächen: 1 bis 6 Schichten von unten nach oben, je mit Abtrag und Dicke |
| `overlays` | Auflagen: Rost, Abplatzer, Risse, Schmutz, Ruß, Moos, Nässe; höchstens 8 |
| `sources` | Quellen in der Umgebung: Form, Reichweite, Wirkung auf Auflagen und Abtrag |

Dazu `ramps` (Farben, je sechs Töne) und `props` (was auf welchem GLB-Material haftet).

**2. Texturen speichern Helligkeitsstufen, keine Farben.** Die Farbe holt der Shader aus der
Rampe. Ein Anstrich ist so in jeder Farbe zu haben, und vor dem Licht liegt jeder Texel einer
Baufläche auf der Palette.

**3. Masken rechnet der Shader je Texel.** Ein Effekt greift, wo
`Zustand + Umgebung ≥ Zufallsmuster` gilt. Das Muster franst jeden Rand aus, auch den um eine
Mülltonne. Alle Muster sind gleichverteilt, ein Anteil von 0,3 trifft also etwa 30 % der
Fläche. Verfall läuft quadratisch: erst langsam, dann schneller. Ändert sich der Zustand oder steht die Tonne woanders, ändern sich nur Zahlen im
Material.

**4. Kein UV nötig.** Das Raster ergibt sich aus der Lage: bei Bauflächen in der Welt, bei
Modellen und Schrägen am Objekt. Die GLBs aus Sculta bleiben, wie sie sind, und behalten ihre
Farben. Welche Auflage haftet, sagt der Name ihres Materials (`cast_iron` rostet, Holz nicht).

**5. In der Ferne gröbere Texel.** Statt zu filtern, rechnet der Shader dort mit 2, 4 … 32
Texeln breiten Kacheln und den passenden Mipstufen.

**6. Nicht unter `content/`.** Die Prüfsumme zählt jede RON-Datei dort. Ein anderer Rostton
würde Spielstände und Aufnahmen ungültig machen. Gelesen wird die Datei trotzdem nur von
`city_content`.

**7. Eigene Crate `city_materials`**, mit einer Testszene
(`cargo run --release -p city_materials --example schichten`).

**8. Im Spiel auf allen Flächen der Graubox** (`city_view::skin`), draußen und drinnen.

- Was wo liegt und in welchem Zustand, steht unter `district` in derselben Datei. Fassaden
  gelten reihum je Haus.
- Fassade ist jede senkrechte Wandfläche, vor der kein Raum liegt. Sie hat ein eigenes Mesh je
  Hausseite und Stockwerk, Straße und Gehweg je Außenzone. So bleiben es wenige Quellen je Mesh.
- Quellen kommen aus dem Grundriss: Fenster, Haustüren, Dachkanten, Hausecken, Wandfuß,
  Rinnstein und Mülltonnen.
- Das Raumlicht (Notiz 0044) steckt mit der Grundfarbe verrechnet in `emissive`. Die Grundfarbe
  ist deshalb Weiß, und der Shader nimmt beides mit der Schichtfarbe mal.
- Die Häuser haben Flachdächer, also Dachpappe statt Ziegel.
- `--graubox` zeigt die einfarbigen Flächen von vorher, ebenso eine fehlende oder kaputte Datei.

**9. Räume wählen aus Listen.** Je Raumart (`RoomDef::kind`) stehen unter `district.rooms`
Böden, Wände und Decken zur Auswahl.

- Die laufende Nummer der Wohnung wählt aus. Jede Kombination aus Boden und Wand kommt einmal
  dran, bevor sich eine wiederholt. Es ist kein Zufall im Spiel und steht nicht im Spielstand.
- Eine Wand kann einen Sockel haben (Vertäfelung, Fliesen, Ölfarbe). An seiner Oberkante wird
  die Fläche geteilt, der Kollider bleibt.
- `district.units` verschlechtert den Zustand einzelner Wohnungen, etwa der Bruchbude A2.
- Jeder Raum hat eigene Meshes für Boden, Wand, Sockel und Decke und eine eigene **Zone**.
  Quellen wirken nur in ihrer Zone: Der Heizkörper rußt nicht durch die Wand.
- Einrichtung ist eine Quelle, sobald ihr Objekttyp unter `sources` steht.

**10. Möbel und Türen: Zustand je Ecke statt je Material** (`city_view::wear`).

- Möbel bleiben je Stockwerk und Material zusammengefasst (Notiz 0055). Jede Ecke trägt in
  `UV_1` die Nummer ihres Möbels oder ihrer Tür, und eine kleine Textur nennt je Nummer den
  Zustand. Die Nummer ist auch der Seed, zwei gleiche Herde altern also verschieden.
- Der Zustand eines Möbels ist `ObjectState::condition` mal `district.furniture`. Ändert er sich,
  ändert sich ein Texel, kein Mesh und kein Material.
- Türen kennt die Simulation nicht als Objekte mit Zustand. Für sie gilt `district.doors` mal der
  Faktor der Wohnung aus `units`. Fensterrahmen zählen wie Türen (Notiz 0102).
- Das Raster hängt am Mesh: Bei Möbeln ist das die Welt, bei Türen das Blatt. Die Flecken
  schwingen also mit.
- `props` kennt Holz, Stoff, Email, Metall, Keramik und Kunststoff. `texture` legt Maserung oder
  Gewebe darüber und ändert nur die Helligkeit. Waren, Papier und Leuchtendes sind
  pixelig, aber ohne Flecken.
- Kulisse, Waren, Kisten, Tram, Schalter, Fenster und Kästen ohne GLB nutzen dasselbe Material.
  Peter: „alles soll diesen Look erhalten. Keine Ausnahmen“ (2027-01-01). Die Simulation kennt für
  sie keinen Zustand: Kulisse ist so gepflegt wie ihre Wohnung (`district.furniture` mal Faktor aus
  `units`), draußen gilt `district.outside`. Waren haben keinen, sie sind pixelig und fast sauber.
- Quellen wirken nicht auf Möbel und Türen.
- Möbel und Türen haben ein eigenes, kleines Material (`props.rs`). Ab welchem Zustand ein Texel
  Rost oder Schmutz zeigt, steht fertig in einer gemeinsamen Textur (11 MB), die alle 16 m von vorn
  beginnt. Die Daten aller Materialien liegen in gemeinsamen Feldern, damit Bevy sie gebündelt
  zeichnet. Mit dem Shader der Flächen fiel das Treppenhaus auf 48,1 FPS im 1-%-Tief.

**11. Bauflächen einmal vorab rechnen statt in jedem Bild** (`atlas.rs`, `bake.rs`).

Auf der Radeon 890M kosteten die Masken im Treppenhaus 15,5 ms je Bild (Issue #284).

- Jede ebene Fläche bekommt beim Start ein Rechteck in einer großen Textur, dem Atlas: 64 Texel je
  Meter, dazu fünf gröbere Stufen für die Ferne. Wo eine Ecke liegt, steht in `UV_1`.
- Ein Byte je Texel nennt Farbton, Farbe aus der Liste der Fläche und ob es nass ist. Deshalb gibt
  es höchstens vier Auflagen mit eigener Rampe, und als Rauheit nur nass oder trocken.
- Die Grafikkarte füllt den Atlas selbst, mit denselben Formeln (`layers.wesl`). Ändern sich Zustand
  oder Quellen, rechnet sie nur die betroffenen Meshes neu.
- Meshes mit gleicher Baufläche teilen sich ein Material, denn Zustand und Quellen stecken in den
  Texeln.
- **Speicher:** 251 MB im Viertel `mini`. Darin sind 26 MB Wiese ohne die gröberen Stufen. Wächst
  das Viertel, wächst er mit; dann laden wir nur, was in der Nähe ist, oder nehmen für ferne
  Flächen gröbere Texel.
- Was erst später dazukommt, schräg liegt oder über 128 m lang ist, und alle Modelle rechnen
  weiter in jedem Bild.

**12. Tiefe der Bauflächen vorab zeichnen** (`depth.rs`).

- Bevy zeichnet Undurchsichtiges nach Shader sortiert, nicht von vorn nach hinten. Im Treppenhaus
  rechnete die Grafikkarte deshalb jeden Bildpunkt 2,7-mal: erst Räume und Möbel hinter der Wand,
  dann die Wand.
- Jetzt kommt zuerst nur die Tiefe der sichtbaren Bauflächen, rund 15.000 Dreiecke aus einem
  eigenen Puffer. Was dahinter liegt, verwirft die Grafikkarte ungerechnet: 59 % weniger
  Bildpunkte im Treppenhaus, 31 % weniger in der Übersicht, bei gleichem Bild.
- Die Dreiecke entstehen einmal beim Start. Bauflächen dürfen sich danach nicht bewegen, nur
  ein- und ausblenden. Steht eine unsichtbar anders da, wie das Dach für seinen Schatten, nennt
  `SeenAt` die Lage, in der man sie sieht.

## Alternativen

- **Ein Material je Möbel:** einfacher, aber ohne Zusammenfassung viele hundert Meshes mehr.
- **Fertige Bilder je Oberfläche und Zustand:** Schäden wiederholen sich sichtbar, und jede
  Kombination aus Material und Zustand wäre ein eigenes Bild.
- **Auf dem Prozessor vorab rechnen:** bräuchte alle Formeln ein zweites Mal in Rust.
- **Nur sparsamer rechnen**, etwa mit weniger Quellen: Flächen im Haus haben im Schnitt nur drei
  bis fünf. Teuer sind auch die vielen Zufallsmuster, und nötig war ein Siebtel der Kosten.
- **Decals für Schmutz:** Sie lägen über den Schichten, kennten das Material darunter nicht
  und hätten ein eigenes Raster.
- **Depth Prepass von Bevy:** gemessen und verworfen, im Treppenhaus 51,9 statt 62,1 FPS im
  1-%-Tief. Er zeichnet auch alle Möbel und kopiert die Tiefentextur.
- **Wände nur zuerst einsortieren:** spart 2 %, denn verdeckt sind vor allem andere Wände.

## Folgen

- Eine neue Fläche ist ein Eintrag in der Datei. Neue Muster brauchen eine Formel in Rust.
- Auflagen gelten für alles, auch für Modelle, die es noch nicht gibt.
- Offen:
  - Figuren sind weiter einfarbig. Ihre Modelle sind Platzhalter, Peter entscheidet später
    (2027-01-01). Ihr Mesh verformt sich, das Raster bräuchte dort einen anderen Halt.
  - **Leistung:** Das Ziel ist erfüllt, im Treppenhaus mit 62,1 FPS im 1-%-Tief (`docs/perf/m3.md`).
    Der Abstand ist klein.
    Die Graubox hat jetzt 404 statt 132 Meshes, weil jeder Raum eigene hat.
- Höchstens 32 Quellen wirken auf ein Mesh, die nächsten zuerst. Lange Fassaden müssen dafür
  geteilt werden.
