# Assets

Render-Assets für `city_view` (glTF/GLB aus Blender oder Sculta, Texturen, Audio).

- Binärdateien laufen über **Git LFS** (siehe `.gitattributes`); vor dem ersten
  Commit von `.glb`-Dateien einmal `git lfs install` ausführen.
- Blender-Konventionen (`UNIT_`, `ROOM_`, `PORTAL_`, Bauelemente, Smart Objects,
  Slots) stehen im Projektplan, Kapitel „Blender-Konventionen“.
- `assets/cache/` (Navmesh-Caches) wird von `city_import` erzeugt und nicht
  eingecheckt.
- Lizenzen jeder Fremdquelle in `assets/LICENSES.md` festhalten (CC0 bevorzugt).

## Prozedurale Basic-Assets (Sculta / ehemals Forma)

Unter `assets/sources/props/` liegen parametrische `.sculta`-Quellen für
Grundmöbel, Sanitär, Küche, Heizung, Werkzeug, Läden, Straße und Alltags-Props (Maßstab 1:1 in
Metern, Boden bei `Y = 0`, Vorderseite `+Z` im glTF passend zu `content/objects.ron`).
Eine visuelle Übersicht aller Modelle mit Anzahl je Bereich findet sich in
[`assets/sources/README.md`](sources/README.md); der Leitfaden zum Erstellen
neuer `.sculta`-Modelle steht in [`docs/sculta-assets.md`](../docs/sculta-assets.md).

Die zugehörigen `.glb`-Dateien werden bewusst **nicht** als Binärdateien im
Git-Repository mitgeführt, solange kein Asset-Release nötig ist, sondern lokal
aus den textbasierten Quellen erzeugt; `assets/props/**/*.glb` steht deshalb
in `.gitignore`. Das Skript benutzt fest Sculta 0.4.7, nur damit sind GLBs und
Vorschauen bitgleich reproduzierbar:

```bash
# Voraussetzung: Node.js (für `npx -y sculta-3d@0.4.7`) oder ein natives
# `sculta` 0.4.7 im PATH (andere Versionen werden übergangen)
./scripts/build-assets.sh

# Optional zusätzlich die 4-Ansichten-PNG-Vorschauen neu rendern:
./scripts/build-assets.sh --render assets/sources/previews
```

`city_view` zeigt die Möbel mit diesen Modellen (Notiz 0055): Der Pfad steht je
Objekttyp als `model` in `content/objects.ron`. Wer nach einer Änderung an einer Quelle
nicht neu baut, sieht das alte Modell. Fehlt ein GLB, bleibt das Möbel ein Kasten.
Was ein Modell dafür braucht:

- Boden bei `Y = 0`, Vorderseite `+Z`. Der Ursprung ist der des Objekts im Content; liegt
  die Mitte der Grundfläche daneben, steht der Versatz in `footprint` als `offset`.
- Breite, Tiefe und Lage wie `footprint` (auf 1 cm, `city_view` meldet mehr beim Start).
  Höher darf es sein (Auslauf, Schild).
- Farbe, `metallic`, `roughness`, Alpha und Leuchten als Zahlen. Texturen kennt der
  Leser nicht.
- Wenige Dreiecke: Ein Heizkörper steht 18-mal im Mini-Viertel. An Rohren und kleinen
  Rundungen reichen meist 6 bis 8 Segmente (`segs`, `rings`).

Auch die Türblätter sind Modelle: `props/building/door_apartment.glb`,
`door_interior.glb` und `door_shop.glb`. Welche Tür welches bekommt, entscheidet
`city_view` nach den Räumen auf beiden Seiten. Für sie gilt zusätzlich:

- Blatt 0,90 × 2,05 × 0,04 m, mittig um `X = 0` und `Z = 0`, ohne Zarge.
- Klinke bei `+X`, außen ist `+Z` (dorthin zeigt der Spion). Das Band liegt bei `-X`.
- Klinken ragen höchstens bis 5 cm vor die Mitte des Blatts, sonst stecken sie bei offener
  Tür in Möbeln.
- Was Alpha unter 1 hat, wirft keinen Schatten.

Die Geometrie prüft Sculta beim Bauen (`--strict`: wasserdicht, mannigfaltig,
keine entarteten Flächen); den Bericht je Teil zeigt z. B.:

```bash
npx -y sculta-3d@0.4.7 eval --strict --scene assets/sources/props/kitchen/stove.sculta
```

`city_import` listet nur die Knoten einer GLB-Datei mit ihren `extras`
(Knotenpräfixe nach den Blender-Konventionen):

```bash
cargo run -p city_import -- assets/props/shop/bakery_counter.glb
```
