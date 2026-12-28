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

## Figuren

Die Bewohner entstehen aus vier CC0-Paketen von Quaternius (Notiz 0054, Quellen in
[`LICENSES.md`](LICENSES.md)). Pakete und fertige GLBs liegen nicht im Repository.

```bash
# Voraussetzung: Blender 5.2.1, unzip und die vier ZIPs in ~/Downloads
./scripts/build-figures.sh
./scripts/build-figures.sh /anderer/ordner
```

| Paket | gesuchte Datei |
| --- | --- |
| Universal Animation Library (Standard) | `Universal Animation Library[*.zip` |
| Universal Animation Library 2 (Standard) | `Universal Animation Library 2[*.zip` |
| Ultimate Modular Men | `Ultimate Modular Men*.zip` |
| Ultimate Modular Women | `Ultimate Modular Women*.zip` |

`build-assets.sh` ruft das Skript am Ende selbst auf. Fehlt Blender oder ein Paket,
sagt es das in einer Zeile und endet trotzdem erfolgreich. Liegt Blender nicht im
`PATH`, hilft `BLENDER=/pfad/zu/blender`. Ohne das Programm geht es auch mit dem
Python-Paket (`pip install bpy==5.2.1`, Python 3.13): `BPY_PYTHON=/pfad/zu/python`.
Ein Blender vor 5.1 zählt wie ein fehlendes. An einer Kunstfigur lief der Bau mit
5.1.2, 5.2.1 und 5.3.1.

### Bericht und Abbruch

Das Skript druckt je Figur Dreiecke, Farben, Knochen und den tiefsten Punkt je Clip
und legt den Bericht als `assets/figures/masse.txt` ab. Ein weiterer Lauf vergleicht
sich damit. Es misst immer alle Figuren und bricht erst danach ab; `assets/figures/`
bleibt dann, wie es war. Gründe für einen Abbruch:

- **Sohle neben dem Boden:** im Stehen und Sitzen mehr als 1 cm, beim Gehen mehr als
  4 cm. Hinsetzen und Aufstehen: am Anfang und Ende 1 cm, dazwischen 3 cm. `LayToIdle` hat
  keine Grenze. Beim ersten Bau aller elf Outfits sanken die Schuhe beim Gehen bis 3,4 cm
  ein. So hat Peter Gehen und Sitzen abgenommen (Notiz 0056). *Die Grenzwerte selbst sind
  vorläufig, Frage an Peter.*
- **Tätigkeiten neben dem Boden** sind nur ein Hinweis, gebaut wird trotzdem (*Grenzen
  vorläufig, Frage an Peter*): Verschränkte Arme, Telefonieren und Reden haben die
  Grenze fürs Stehen (1 cm), `Consume`, `Interact` und `PickUp_Table` die fürs Hinsetzen
  (am Anfang und Ende 1 cm, dazwischen 3 cm). Bei `Fixing_Kneeling` trägt ein Fuß oder
  ein Knie: Der tiefste Punkt liegt höchstens 3 cm neben dem Boden, und in jedem Bild ist
  auch ein Knie oder Schienbein höchstens 5 cm davon weg. Sonst fiele nicht auf, wenn die
  Figur dabei steht. Beim Knien liegt die Sohle bei allen elf Outfits darüber (3,5 bis
  13,6 cm im Boden, das Knie 3,5 bis 9,3 cm). Der Hinweis ist also zu erwarten; die Ansicht hebt
  Kniende an, so weit vorderer Fuß und Knie dabei nicht schweben (Notiz 0056).
- **Knochen:** Es fehlt einer, die Ruhepose weicht vom ersten Outfit des Geschlechts ab
  (mehr als 1 mm oder 0,5°), oder ein Punkt hängt an keinem Knochen. Alle Outfits eines
  Geschlechts teilen sich die Clips und brauchen deshalb dasselbe Skelett.
  Es muss genau einen Wurzelknochen haben, sonst liest die Ansicht die Figur nicht.
- **Farben:** Ein Material hat eine Textur, ein Teil hat eigene Vertexfarben, die nicht
  weiß sind, eine Figur hat mehr als 16 Farben, oder nach dem Export stimmt eine nicht.

Verschiedene Rauheit, Metall, Leuchten oder Deckkraft unter 1 sind nur ein Hinweis. Die
Figur wird dann deckend, ohne Metall und Leuchten gebaut, mit der Rauheit der größten
Fläche.

Auch das ist nur ein Hinweis:

- **Ein Clip für Tätigkeiten fehlt** in den Paketen. Der Bericht nennt dann alle Namen, die
  es dort gibt, und die Ansicht zeigt bei dieser Tätigkeit `Idle_Loop`.
- **Ein Clip, der sich ohne Pause wiederholt,** endet mehr als 2 cm neben seinem Anfang.

„Beach“ wird nicht gebaut, weil im Viertel Spätherbst ist. *Vorläufig, Frage an Peter.*

### Teile und Gerät in der Hand

Manche Outfits der Pakete halten eine Pistole. Das Skript lässt Gerät in der Hand weg und
schreibt je Figur in den Bericht, was sie trägt und was fehlt (Beispiel):

```
  Teile: Haut (1810 Punkte, Knochen Head, LowerArm.L, LowerArm.R und 2 weitere, Material Skin); …
  weggelassen: Pistole (24 Punkte, Knochen Wrist.R, Material Metal): starr an der rechten Hand, ohne Gegenstück
```

Geprüft wird jedes zusammenhängende Stück eines Teils. Es fällt weg, wenn

- es an einem einzigen Knochen einer Hand hängt (Handgelenk oder Finger, jeder Punkt zu
  mindestens 99 %) und an der anderen Hand kein gespiegeltes Gegenstück hat (Punktzahl bis 5 %
  verschieden), oder
- Teil, Mesh oder Material eins dieser Wörter als ganzes Wort im Namen trägt: `pistol`, `gun`,
  `handgun`, `shotgun`, `rifle`, `revolver`, `weapon`, `sword`, `knife`, `axe`, auch in der
  Mehrzahl. `Gunmetal` ist eine Farbe und zählt nicht.

Hut, Haare und Ohrringe bleiben, ebenso alles, was es an beiden Händen gibt. Ein Stück nur an
einer Hand, das nicht starr hängt, wird gebaut und als Hinweis genannt. Dasselbe gilt für ein
Waffenmaterial an einem Stück, das über die Hand hinausreicht und noch andere Materialien
hat. Eine Uhr oder ein Ring starr an nur einer Hand fiele dagegen weg. Bleibt von einer Figur
nichts übrig, bricht der Bau ab.
*Vorläufig, Frage an Peter: Die Regel ist nur an Kunstfiguren geprüft (Notiz 0056).*

### Aufbau der Dateien

Meter, Boden bei `Y = 0`, **Blick nach −Z** (anders als die Möbel, aber wie die Kapseln).

| Datei | Inhalt |
| --- | --- |
| `figures/man_<outfit>.glb` | `casual`, `casual_2`, `suit`, `worker`, `farmer`, `punk` |
| `figures/woman_<outfit>.glb` | `casual`, `formal`, `suit`, `worker`, `punk` |
| `figures/man_clips.glb`, `figures/woman_clips.glb` | Skelett und Skin ohne Mesh, dazu die Clips |

In beiden Arten heißt der oberste Knoten `skeleton`; darunter hängen die Knochen.
Clips und Figuren finden über die **Knochennamen** zusammen, nicht über Nummern.

Eine Figur hat unter `skeleton` vier Mesh-Knoten am selben Skin, je mit genau einem
Primitive:

| Knoten | Dreiecke | Farben |
| --- | ---: | --- |
| `lod0` | wie im Paket | `COLOR_0` |
| `lod1` | rund 2.000 | `COLOR_0` |
| `lod2` | rund 600 | `COLOR_0` |
| `shadow` | rund 600 | keine, ohne Material |

`COLOR_0` ist linear und je Fläche genau eine Farbe der Palette. Das Material ist weiß und
in allen Stufen gleich, es trägt nur die Rauheit und `doubleSided`: Ist im Paket auch nur
ein Material der Figur zweiseitig, ist es die ganze Figur, damit dünne Teile wie Haare
keine Löcher zeigen (*vorläufig, Frage an Peter*). Der Bericht nennt es (`einseitig`,
`zweiseitig`). UVs gibt es nicht. Blender schreibt
Farben als normierte `u16` mit vier Werten, Knochennummern als `u8`, Gewichte als `f32`.

Kennwerte stehen in den `extras` der Szene. In einer Figur:

```json
{"name": "man_suit", "leg_factor": 1.042,
 "palette": [{"name": "Skin", "color": [0.8, 0.5, 0.35]}]}
```

In einer Clip-Datei (Beispielwerte, `clip_s` nennt jeden Clip):

```json
{"leg_factor": 1.042,
 "stride_m": {"Walk_Loop": 1.355},
 "clip_s": {"Idle_Loop": 2.0, "Walk_Loop": 1.3333}}
```

- `leg_factor`: Beinlänge im Verhältnis zur Bibliothek.
- `stride_m`: Weg je Zyklus in Metern, bei dem der Fuß nicht rutscht.
- `clip_s`: Länge in Sekunden.

Diese Clips müssen da sein, sonst liest die Ansicht die Datei nicht: `Idle_Loop`,
`Walk_Loop`, `Sitting_Enter`, `Sitting_Idle_Loop`, `Sitting_Exit`,
`LayToIdle`. Für Tätigkeiten kommen dazu: `Fixing_Kneeling`, `Consume`,
`Idle_FoldArms_Loop`, `Idle_TalkingPhone_Loop`, `Interact`, `Idle_Talking_Loop`,
`PickUp_Table`. Ohne sie geht eine Datei weiter, auch eine aus einem älteren Bau. Aus
welcher der beiden Bibliotheken ein Clip kommt, ist egal, der Bericht nennt es.

Weitere Clips stören nicht. Bis 2026-12-27 gebaute Dateien enthalten noch `Jog_Fwd_Loop`
und gehen weiter. Umgekehrt zeigt ein Stand der Ansicht von davor mit neu gebauten Dateien
nur Kapseln.

Alle haben 30 Bilder je Sekunde. Bleibt ein Wert im ganzen
Clip gleich, hat sein Kanal nur zwei Stützstellen, meist mit `STEP` statt `LINEAR`.
Outfits, Clips und Grenzen stehen in
`scripts/figures/plan.py`.

### Tests

```bash
python3 scripts/figures/tests/test_figures.py                # ohne Blender, wie in der CI
/pfad/zu/python-mit-bpy scripts/figures/tests/test_figures.py  # baut eine Kunstfigur, rund 3 Minuten
```

Der zweite Aufruf erzeugt vier ZIPs mit einer eigenen, unsymmetrischen Figur, baut sie
zweimal, rechnet Posen allein aus den fertigen Dateien nach und löst die Abbrüche aus.
