# 0069 – Schichtmaterial: Stapel, Auflagen und Umgebung

- **Status:** vorgeschlagen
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

**8. Im Spiel zuerst draußen** (`city_view::skin`): Straße, Gehweg, Fassaden, Dächer.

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

## Alternativen

- **Fertige Bilder je Oberfläche und Zustand:** Schäden wiederholen sich sichtbar, und jede
  Kombination aus Material und Zustand wäre ein eigenes Bild.
- **Masken beim Laden in Texturen backen:** schneller im Bild, aber jede Wand bräuchte eigenen
  Speicher, und eine verschobene Tonne eine neue Textur. Bleibt der Ausweg, falls der Shader
  auf der Zielhardware zu teuer ist.
- **Decals für Schmutz:** Sie lägen über den Schichten, kennten das Material darunter nicht
  und hätten ein eigenes Raster.

## Folgen

- Eine neue Fläche ist ein Eintrag in der Datei. Neue Muster brauchen eine Formel in Rust.
- Auflagen gelten für alles, auch für Modelle, die es noch nicht gibt.
- Offen:
  - **Möbel** (Notiz 0055): Sie sind je Stockwerk und Material zusammengeführt und verlieren
    dabei Lage, Zustand und Namen des Materials. Alle drei müssen je Ecke mit ins Mesh, damit
    ein alter Herd neben einem neuen anders aussieht.
  - **Innenwände, Böden, Höfe und Gelände** sind weiter einfarbig.
  - **Leistung:** Die Testszene läuft bei Peter flüssig. `--messen` im ganzen Viertel steht aus.
- Höchstens 24 Quellen wirken auf ein Mesh, die nächsten zuerst. Lange Fassaden müssen dafür
  geteilt werden.
