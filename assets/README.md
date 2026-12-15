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
Grundmöbel, Sanitär, Küche, Läden, Straße und Alltags-Props (Maßstab 1:1 in
Metern, Boden bei `Y = 0`, Vorderseite `+Z` im glTF passend zu `content/objects.ron`).
Eine visuelle Übersicht aller 34 Modelle findet sich in
[`assets/sources/README.md`](sources/README.md).

Die zugehörigen `.glb`-Dateien werden bewusst **nicht** als Binärdateien im
Git-Repository mitgeführt, solange kein Asset-Release nötig ist, sondern lokal
aus den textbasierten Quellen erzeugt:

```bash
# Voraussetzung: Node.js (für `npx -y sculta-3d`) oder natives `sculta`-Binary im PATH
./scripts/build-assets.sh

# Optional zusätzlich die 4-Ansichten-PNG-Vorschauen neu rendern:
./scripts/build-assets.sh --render assets/sources/previews
```

Ein einzelnes erzeugtes Modell lässt sich anschließend z. B. mit `city_import` prüfen:

```bash
cargo run -p city_import -- assets/props/shop/bakery_counter.glb
```
