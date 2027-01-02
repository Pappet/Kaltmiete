# Leitfaden: Prozedurale Basic-Assets mit Sculta (`.sculta`)

Dieser Leitfaden beschreibt, wie neue 3D-Basic-Assets für *Kaltmiete* mit
**Sculta** (ehemals **Forma**) erstellt, visuell geprüft und ins Repository
eingebunden werden. Er richtet sich an Entwickler und frische KI-Agenten, damit
alle Props in Maßstab, Ausrichtung, Stil und Qualität zusammenpassen.

Alle bestehenden Modelle sind im visuellen Katalog
[`assets/sources/README.md`](../assets/sources/README.md) gesammelt.

---

## 1. Werkzeug und Version

- **Werkzeug:** Sculta (`sculta-3d`, pure-Rust headless 3D-Engine mit
  deklarativer Pipe-Sprache).
- **Gepinnte Version:** **`0.4.7`** (definiert in `SCULTA_VERSION` in
  `scripts/build-assets.sh`). Immer genau diese Version verwenden, damit GLBs
  und Vorschau-PNGs bitgleich reproduzierbar bleiben:

```bash
# Sprachreferenz (~485 Tokens) und Spezialthemen direkt abrufen
npx -y sculta-3d@0.4.7 spec
npx -y sculta-3d@0.4.7 spec --topic scene
npx -y sculta-3d@0.4.7 spec --topic uv
npx -y sculta-3d@0.4.7 spec --topic deform
npx -y sculta-3d@0.4.7 spec --topic curves
```

- Ein lokal installiertes natives `sculta`-Binary nutzt `scripts/build-assets.sh`
  nur dann, wenn `sculta --version` exakt `sculta 0.4.7*` meldet; sonst greift
  es automatisch auf `npx -y sculta-3d@0.4.7` zurück.
- **Immer `--strict --scene` setzen:**
  - `--scene` exportiert/rendert **alle** benannten Teile (ohne `--scene` wird
    nur das zuletzt definierte Teil ausgegeben).
  - `--strict` erzwingt wasserdichte, mannigfaltige Geometrie (`WT=ok NM=0`)
    und bricht ab, falls eine Boolean-Operation nur mit Versatz gelöst werden
    konnte (`SCULTA_BOOLEAN_APPROXIMATE`).

---

## 2. Koordinatensystem, Maßstab und `Slot`-Ausrichtung

Sculta rechnet intern **Z-up** in **Metern** (1:1-Realmaße) und exportiert
glTF 2.0 **Y-up** für Bevy:

| Achse in Sculta | Achse in glTF / Bevy | Konvention in Kaltmiete |
| --- | --- | --- |
| `x` | `+X` | Breite, symmetrisch um `x = 0` |
| `z` | `+Y` | Höhe; **Boden immer exakt bei `z = 0`** (`z0 = 0` → `y_min = 0.000`) |
| `-y` | `+Z` | **Vorderseite** (Kundenseite, Bildschirm, Ofentür, offene Sitzseite) |
| `+y` | `-Z` | **Rückseite / Wandseite** (Kopfteil, Rückenlehne, Spülkasten, Personalseite einer Theke) |

### Abgleich mit `content/objects.ron`

Vor dem Modellieren eines Smart Objects die `Slot`-Definition in
`content/objects.ron` prüfen:

- `offset: (0.0, 0.0, d)` mit `d > 0` und `facing: 180.0` (`stove` 0,7,
  `faucet` 0,6, `bakery_oven` 0,8, `tv` 1,8): Akteur steht vor `+Z` im glTF
  (`y = -d` in Sculta) und blickt Richtung `-Z` (`+y` in Sculta) →
  Bedienfront/Bildschirm muss nach `-y` zeigen.
- `facing: 0.0` (`sofa` 0,3, `toilet` 0,5, `bed`, `shower` und `tram_stop` 0):
  Akteur sitzt, liegt oder steht mit Blick Richtung `+Z` (`-y` in Sculta) →
  Lehne, Kopfteil, Spülkasten oder Rückwand liegt bei `+y`.
- Theken (`bakery_counter`, `kiosk_counter`): `customer` bei `+Z` (`-y` in
  Sculta), `staff` bei `-Z` (`+y` in Sculta).

---

## 3. Stil und gemeinsame Materialpalette

*Kaltmiete* nutzt einen **stilisierten Berliner Altbau-/Kiez-Look der
1990er-Jahre** (ca. 1994–1999: etwas moderner, aber noch unrenoviert und
altbacken): klare Silhouetten, reale Proportionen, dezente Fasen (`bevel`) an
Kanten für saubere Lichtreflexe und matte bis seidenmatte PBR-Materialien.

### Epoche & Stil-Leitlinie (Berliner 90er)

- **Passend (Nachwende-Mix & Alltag):** Ost-/West-Elemente dürfen nebeneinander
  vorkommen (z. B. gelbe `FeH 78`-Telefonzelle neben `Tatra KT4D`-Straßenbahn),
  matte historische Farbtöne statt knalliger Neuzeit-Optik (z. B. BVG-Sandgelb
  statt spätem Neon-Gelb, BSR-Orange, Ochsenblutrot beim Hydranten).
  Typische 90er-Technik und Stadtausstattung passen ins Bild: Röhrenfernseher
  (`crt_tv`), Kofferradio, Festnetz-/Tastentelefon, Mikrowelle,
  Satellitenschüssel, Gelbe/Blaue Tonne, Kreuzberger Fahrradbügel,
  Teppichklopfstange, Aschenbecher, Zeitung, klobige Registrierkassen.
- **Vermeiden (zu modern / stilfremd):** Keine 2000er+-Technik oder moderne
  Trend-Ästhetik für neue Props – etwa Smartphones, Flachbildfernseher, Laptops,
  moderne Touch-Terminals, LED-Leisten oder Coffee-to-go-Ketten-Optik.
  Regional unpassende Klischees (z. B. US-typischer `barber_pole`) möglichst
  vermeiden.
- **Bestehende Ausnahmen:** Spielmechanisch verankerte Props wie der
  Pfandautomat (`deposit_machine`, real erst ab 2003) bleiben erlaubt, sollten
  optisch aber bewusst kastenförmig und altbacken (beige/grau, ohne modernes
  Touch-Design) wirken.

> **Wichtig zu Farben:** Sculta-Farben (`color=(r, g, b)`) sind **Display-sRGB
> (`0..1`)** und werden beim GLB-Export automatisch linearisiert. Denselben
> Materialnamen nicht mit unterschiedlichen Parametern doppelt definieren:
> Sculta 0.4.7 warnt dabei nicht, sondern schreibt stillschweigend zwei
> gleichnamige Materialien ins GLB.

Bewährte Referenzmaterialien aus den bestehenden Assets:

| Materialtyp | Beispielwerte (`mat(...)`) | Verwendung |
| --- | --- | --- |
| Eiche / warmes Holz | `color=(0.58, 0.41, 0.25), roughness=0.65` | Betten, Tische, Stühle, Theken |
| Walnuss / dunkles Holz | `color=(0.38, 0.26, 0.17), roughness=0.62` | Zierleisten, Beine, Schranktüren |
| Birke / helles Holz | `color=(0.76, 0.64, 0.48), roughness=0.64` | Regale, einfache Möbel |
| Keramik / Emaille | `color=(0.92, 0.91, 0.89), roughness=0.20` | WC, Waschbecken, Herd, Kühlschrank |
| Schrank-Weiß matt | `color=(0.88, 0.87, 0.84), roughness=0.58` | Unterschränke, Heizkörper |
| Chrom | `color=(0.82, 0.84, 0.86), metallic=0.92, roughness=0.18` | Armaturen, Griffe, Antennen |
| Gebürsteter Edelstahl | `color=(0.74, 0.76, 0.78), metallic=0.88, roughness=0.28` | Spüle, Backofen, Kochfeld |
| Gusseisen / Anthrazit | `color=(0.19, 0.21, 0.24), metallic=0.72, roughness=0.42` | Laternen, Bänke, Haltestelle, Füße |
| Messing (gealtert) | `color=(0.74, 0.59, 0.28), metallic=0.84, roughness=0.30` | Heizungsrohre, Lampe, Vitrine |
| Kiez-Stoffe (Polster) | Terrakotta `(0.56, 0.32, 0.25)`, Taubenblau `(0.36, 0.47, 0.55)`, Salbei `(0.42, 0.50, 0.42)`, `roughness=0.88` | Sofa, Decke, Sitzpolster |
| Klarglas / Scheiben | `color=(0.80, 0.89, 0.92), alpha=0.30, roughness=0.08, metallic=0.05` | Dusche, Vitrine, Wartehäuschen |
| Warmes Licht / Glut | `color=(1.0, 0.90, 0.65), emissive=(1.0, 0.80, 0.42), emissive_strength=1.5..2.2` | Lampen, Backofen, Fahrplan-Vitrine |
| Pappe / Karton | `color=(0.68, 0.52, 0.34), roughness=0.88` | Umzugskartons |
| Terrakotta | `color=(0.72, 0.37, 0.24), roughness=0.74` | Blumentopf |

---

## 4. Schritt-für-Schritt-Workflow

1. **Kategorie und Dateiname wählen** unter `assets/sources/props/<kategorie>/<name>.sculta`:
   - `furniture/` – Möbel & Wohnen
   - `kitchen/` – Küche & Großgeräte
   - `sanitary/` – Bad & Waschküche
   - `heating/` – Heizung & Haustechnik
   - `tools/` – Werkzeug, Handwerk & Keller
   - `shop/` – Läden & Gewerbe
   - `clutter/` – Kleinteile, Getränke, Verpackungen
   - `street/` – Straße & Hinterhof
   - `building/` – Gebäudeteile & Türen (Türblätter ohne Rahmen)
   - `clothing/` – Kleidung & Kopfbedeckungen (unten offen, innen hohl)
2. **Skript schreiben** (Kommentare auf Deutsch, Bezeichner auf Englisch,
   Dateikopf mit Ziel-GLB, Maßen und Ausrichtung; siehe vorhandene `.sculta`-Dateien
   als Vorlage). Alle Zwischen-/Hilfsteile mit `_` beginnen (`_leg`, `_cut`),
   damit sie lokal bleiben und nicht im GLB landen.
3. **Einzeln bauen und 4-Ansichten-Vorschau rendern:**

```bash
npx -y sculta-3d@0.4.7 eval --strict --scene \
  --out assets/props/<kategorie>/<name>.glb \
  --render assets/sources/previews/<name>.png --size 768 \
  assets/sources/props/<kategorie>/<name>.sculta
```

4. **Vorschau-PNG zwingend visuell prüfen!**
   Das gerenderte 4-Ansichten-PNG (`F` Front, `R` Rechts, `T` Oben, `ISO`)
   öffnen und kontrollieren:
   - Steht das Modell satt auf `z = 0` ohne schwebende Füße oder Bauteile?
   - Zeigt die Vorderseite in `F` zum Betrachter (`-y` in Sculta)?
   - Stimmen alle Kippwinkel (Rückenlehnen, Deckel, Klappen, Rohrbögen)?
   - Gibt es sichtbare Clipping-Fehler oder versehentlich gefüllte Hohlräume?
   - Ist der Konsolenbericht frei von `WARN:`-Zeilen (`WT=ok NM=0 B=0`)?
5. **Katalog ergänzen:**
   Einen Eintrag in [`assets/sources/README.md`](../assets/sources/README.md)
   mit Link auf `props/<kategorie>/<name>.sculta` und `previews/<name>.png`
   hinzufügen (und ggf. die Anzahl in der Überschrift aktualisieren).
6. **Gesamt-Build und Prüfung ausführen:**

```bash
# Alle GLBs bauen (zeigt Warnungen auf stderr, bricht bei Fehlern ab)
./scripts/build-assets.sh

# Maße in den Katalog der Kulisse schreiben (content/decor/props.ron, Notiz 0075)
python3 scripts/measure-props.py

# Obergrenze für die Dreiecke der Kulisse (Notiz 0072)
cargo test -p city_graybox --test kulisse_dreiecke

# Optional Knoten und Metadaten mit city_import prüfen
cargo run -p city_import -- assets/props/<kategorie>/<name>.glb
```

7. **Sauber committen:**
   - Eingecheckt werden **nur** `.sculta`-Quellen, die zugehörigen
     Vorschaubilder `assets/sources/previews/<name>.png` (per `.gitattributes`
     von Git LFS ausgenommen) und Doku-Änderungen.
   - Die erzeugten `.glb`-Dateien unter `assets/props/**/*.glb` werden über
     `.gitignore` automatisch ausgeschlossen.
   - Git-Autor gemäß `CLAUDE.md` mit der GitHub-noreply-Adresse setzen.

---

## 5. Typische Sculta-Fallstricke (Erfahrungswerte)

Diese Fehler treten beim Schreiben von `.sculta`-Skripten am häufigsten auf und
fallen fast immer erst in der 4-Ansichten-Vorschau auf:

1. **`rot(...)` dreht immer um den Weltursprung `(0, 0, 0)`, nicht um das Teil:**
   Ein Bauteil (insbesondere `arc_tube`, gekippte Kissen, Kartonlaschen oder
   Laternenstreben) immer zuerst um `(0, 0, 0)` erzeugen und drehen, **danach**
   an seinen Zielort verschieben:
   ```sculta
   # Richtig:
   _arm = arc_tube(center=(0, 0, 0), rx=0.12, rz=0.10, start=0, end=180, r=0.011)
     | rot(0, 0, 90)
     | move(0, 0.25, 2.02)
   ```
   Bei radialen Elementen (`street_lamp`) erst neigen, dann auf den Radius
   schieben und erst am Schluss um Z drehen (`rot(0, 8.5, 0) | move(r, 0, z) | rot(0, 0, i * 60)`).

2. **Vorzeichen von `rot(rx, ry, rz)` (Rechte-Hand-Regel):**
   Positives `rx` dreht `+Y` Richtung `+Z` und kippt die Oberkante eines
   aufrechten Bauteils nach **vorn (`-Y`)**. Um ein Rückenkissen oder eine
   Lehne nach **hinten (`+Y`)** zu lehnen, negatives `rx` verwenden (z. B.
   `rot(-10, 0, 0)`).

3. **`bevel`-Reihenfolge und Clamp-Warnungen:**
   `bevel(vertical, ...)` immer **vor** `bevel(top_rim, ...)` und vor
   `shell(...)` ausführen. Die Fasenbreite klein genug gegenüber der dünnsten
   Wand/Platte wählen, damit Sculta nicht `clamped to ...` meldet.

4. **Etiketten auf transparentem Glas/PET (`alpha < 1`):**
   Niemals massive `cyl(...)` als Etikett auf einer halbtransparenten Flasche
   benutzen – man sieht sonst die Deckelfläche des Zylinders durch das Glas.
   Stattdessen dünne Hohlzylinder mit `pipe(ro, ri, h)` verwenden (siehe
   `beer_bottle.sculta`, `water_bottle.sculta`).

5. **Hohlräume durch alle überlappenden Körper schneiden:**
   Wenn ein Becken oder Fach in einen Schrank eingelassen wird (z. B.
   `kitchen_sink.sculta`), den Ausschnitt sowohl aus der Arbeitsplatte als auch
   aus dem darunterliegenden Schrankkorpus schneiden.

6. **Saubere Booleans (`cut` und `add`/`union`):**
   - Schneider bei `cut(...)` immer deutlich überstehen lassen (z. B. `0.02–0.05 m`
     tiefer/höher als das Zielteil), um koplanare Streifschnitte zu vermeiden.
   - Zu vereinigende Teile (`add`/`union`) minimal überlappen lassen
     (`0.005–0.01 m`), statt sie mathematisch exakt an einer Fläche anzustoßen.
   - Mehrere Teile mit verschiedenen Materialien **nicht** per `union`
     zusammenführen, sondern als eigene benannte Teile belassen – `--scene`
     exportiert sie gemeinsam mit erhaltenen PBR-Materialien.
   - Teile mit verschiedenen Materialien, die an einer Kante bündig abschließen, **aufliegen**
     lassen, nicht ineinander stecken: Im Überlapp lägen sonst zwei sichtbare Flächen in derselben
     Ebene, und welche zu sehen ist, entscheidet der Zufall. So war es am Bogenring des Viadukts und
     an der Blende des Pfandautomaten. Muss ein Teil hinein, dem anderen vorher mit `cut` Platz
     schaffen.
