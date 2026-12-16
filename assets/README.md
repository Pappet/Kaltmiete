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
