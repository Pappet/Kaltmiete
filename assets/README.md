# Assets

Render-Assets für `city_view` (glTF/GLB aus Blender, Texturen, Audio).

- Binärdateien laufen über **Git LFS** (siehe `.gitattributes`); vor dem ersten
  Commit von Assets einmal `git lfs install` ausführen.
- Blender-Konventionen (`UNIT_`, `ROOM_`, `PORTAL_`, Bauelemente, Smart Objects,
  Slots) stehen im Projektplan, Kapitel „Blender-Konventionen“.
- `assets/cache/` (Navmesh-Caches) wird von `city_import` erzeugt und nicht
  eingecheckt.
- Lizenzen jeder Fremdquelle in `assets/LICENSES.md` festhalten (CC0 bevorzugt).
