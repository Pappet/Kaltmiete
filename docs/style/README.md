# Stil- & Textur-Richtlinien: *Kaltmiete*

Dieses Dokument hält den gewählten visuellen Stil für *Kaltmiete* sowie die
daraus abgeleiteten Richtlinien für Texturen, Materialien, Beleuchtung und
künftige Assets fest.

---

## 1. Leitbild & Referenz

- **Atmosphäre:** Düster, abgenutzt, feucht, alltäglich – ein **Berliner Kiez
  der 1980er/90er Jahre im Spätherbst**.
- **Visuelles Vorbild:** *Obenseuer* – klare, einfache Low-Poly-Geometrie
  kombiniert mit **niedrig aufgelösten, sichtbar pixeligen Retro-Texturen**
  (PS1- / frühe-2000er-Anmutung).
- **Wichtigste Abgrenzung:** **Kein Fotorealismus.** Auch wenn Verwitterung,
  Putzschäden und Schmutz glaubwürdig wirken, bleiben einzelne Texel aus der
  Nähe klar als scharfkantige Pixel erkennbar.

---

## 2. Abgenommene Stilbilder

Alle vier Stilbilder basieren exakt auf Perspektive und Layout des aktuellen
Graubox-Prototyps (ohne HUD/UI-Elemente).

### Straße & Geschäftspassage (Morgendämmerung)

![Straße und Geschäftspassage im Retro-Pixel-Look](strasse_geschaeftspassage.jpg)

Referenz für: nassen, rissigen Asphalt mit dunklen Pfützen, bemooste
Gehwegplatten, abblätternden Außenputz, beklebte Mülltonnen, warmes
Schaufensterlicht auf feuchtem Stein und trüben blaugrauen Himmel.

### Altbau-Fassade (außen, V2 – pixeligere Fassung)

![Altbau-Fassade mit deutlich sichtbaren Pixeltexturen](altbau_fassade.jpg)

Referenz für: **verbindliche Pixel-Stärke an großen Hausfassaden**. Abgeplatzter
grau-ockerfarbener Putz mit groben Ziegel-Stellen, Wasserläufe unter
Fensterbänken, dezente Graffiti-Tags, feuchte Gehwegplatten und kalte
Morgenschatten im Erdgeschoss. *(Eine realistischere Erstfassung wurde bewusst
verworfen.)*

### Kiosk / Späti (innen)

![Kiosk-Innenraum mit vergilbtem Linoleum, Neonlicht und Pfandautomat](kiosk_innen.jpg)

Referenz für: Innenräume von Läden – vergilbtes, fleckiges Linoleum mit
Schuhspuren, kaltes grelles Neonlicht an der Decke, beleuchteter
Getränkekühlschrank, abgenutzter `PFAND`-Automat und zerkratzte Theke.

### Altbau-Wohnung (innen)

![Altbau-Wohnung mit Raufasertapete, Gussheizkörper und Dielenboden](wohnung_innen.jpg)

Referenz für: Wohnräume – vergilbte, sich lösende Raufasertapete, Rußspuren
über dem Gussheizkörper, dunkle abgenutzte Dielen, zerkratzte braune
Wohnungstür und schwaches graublaues Tageslicht am Fenster.

---

## 3. Textur-Richtlinien

### Auflösung & Texeldichte (verbindlich)

Ziel ist eine **gleichmäßige, bewusst niedrige Texeldichte** über alle
Architektur- und Prop-Flächen hinweg, damit keine Oberfläche plötzlich „zu
scharf“ oder fotorealistisch wirkt:

| Asset-Kategorie | Typische Texturgröße | Ziel-Texeldichte | Beispiel |
| --- | --- | --- | --- |
| Große Architekturflächen (Fassade, Innenwand, Boden, Straße) | `64×64` bis `128×128` (kachelbar) | ca. **32–64 px / m** | Putz, Raufaser, Linoleum, Dielen, Gehweg, Asphalt |
| Gebäudeteile (Türen, Fensterrahmen, Zargen, Sockel) | `64×64` bis `128×128` | ca. **48–64 px / m** | Wohnungstür, Ladentür, Holzfenster |
| Möbel & mittlere Props | `32×32` bis `128×128` (Atlas oder Einzeltextur) | ca. **48–96 px / m** | Heizkörper, Theke, Kühlschrank, Mülltonne |
| Kleinteile & Schilder / Etiketten | `32×32` bis `64×64` | lesbar, aber pixelig | `PFAND`-Schild, Getränke-Etiketten, Karton |

### Sampling & Filterung

- **Immer Nearest-Neighbor-Sampling** (`ImageSampler::nearest()` in Bevy) für
  Albedo-/Farbtexturen – **keine** weiche bilineare oder trilineare Glättung.
- **Mipmaps:** Entweder deaktiviert oder ebenfalls mit `nearest`-Filterung, um
  die scharfen Pixelkanten auch auf mittlere Distanz zu erhalten.
- **Kompression:** Keine stark blockende Verlustkompression (z. B. JPEG) für
  Ingame-Texturen; Quellen und fertige Albedos als verlustfreie PNGs (oder
  saubere KTX2) ablegen.

### Farbpalette & Sättigung

Die Grundpalette ist **stark entsättigt, leicht schmutzig und kontrastarm** –
starke Farben kommen fast nur aus Lichtquellen, Schildern oder Verpackungen:

| Material / Rolle | Orientierung (sRGB-Bereich) | Wirkung |
| --- | --- | --- |
| Außenputz (Altbau) | Grau-Taupe `(0.38–0.50, 0.36–0.45, 0.32–0.38)` / Ocker vergilbt `(0.52, 0.44, 0.31)` | rußig, fleckig, feucht |
| Asphalt (nass) | Dunkelgrau `(0.12–0.18, 0.13–0.19, 0.15–0.21)` | mit dunkleren, glatteren Pfützen |
| Gehwegplatten | Betongrau `(0.30–0.42, 0.31–0.42, 0.30–0.40)` | mit Moos-/Schmutzfugen |
| Raufaser / Innenwand | Schmutzig-Beige `(0.52–0.62, 0.50–0.56, 0.43–0.49)` | vergilbt in Ecken & an Heizkörpern |
| Linoleum (Kiosk) | Vergilbt-Ocker `(0.48–0.56, 0.45–0.34, 0.30–0.24)` | Laufspuren, abgerieben |
| Dielenboden (Wohnung) | Dunkelbraun `(0.20–0.30, 0.15–0.22, 0.11–0.16)` | fleckig, abgetreten |
| Wohnungstür / Holz | Dunkelbraun `(0.22–0.28, 0.13–0.17, 0.09–0.12)` | abgeplatzte Kanten, Messingbeschlag |
| Gusseisen / Metall | Anthrazit `(0.15–0.22, 0.17–0.20, 0.21–0.24)` | Kratzer, leichter Rost |
| Akzente (Emissive / Zeichen) | Neon-Grün (`PFAND`), warmes Bernstein-Orange (Schaufenster), kaltes Weiß-Cyan (Kühlschrank, Neonröhre) | bewusste Blickfänge im Dunkeln |

### Schmutz, Verschleiß & Zustandsstufen (`condition`)

Laut [projektplan.md](../projektplan.md) werden Zustandsstufen (*gut,
abgenutzt, verfallen*) über **Material-Parameter / Overlays** dargestellt, nicht
über getrennte 3D-Modelle:

- **Basis-Albedo** bereits leicht gebraucht und matt halten (keine sterilen
  „Neubau“-Flächen).
- **Verfall (`condition` sinkend)** steuert:
  - Schmutz-/Ruß-/Feuchtigkeits-Intensität (z. B. über Noise-/Grime-Maske im
    Shader oder Vertex-Farben / AO in Raumecken),
  - Risse, Abplatzungen, Rostflecken und Vergilbung,
  - leicht erhöhte Rauheit auf stumpfen Stellen oder niedrigere Rauheit bei
    Nässe/Pfützen.
- **Kleine Detail-Akzente** (Decals / Overlays) gezielt dort einsetzen, wo sie
  Geschichten erzählen:
  - Rußfahne über alten Heizkörpern,
  - Wasserstreifen unter Fensterbänken,
  - Schuhspuren vor Laden- und Haustüren,
  - verblasste Aufkleber und kleine Graffiti-Tags auf Mülltonnen und Sockeln.

---

## 4. Geometrie & Beleuchtung

- **Geometrie:** Saubere, klare Low-Poly-Silhouetten ohne überflüssige Rundungen
  oder High-Poly-Normalmaps. Die bestehenden **Sculta-0.4.7-Props**
  ([docs/sculta-assets.md](../sculta-assets.md)) passen in ihrer Formensprache
  bereits sehr gut zu diesem Stil.
- **Tageslicht / Außenbereich:** Diffuses, kühles graublaues Spätherbst-Licht;
  starke Kontraste nur durch tiefstehende Sonne an oberen Fassaden oder künstliches
  Licht (Straßenlaternen, Haltestelle, Schaufenster).
- **Innenräume:** Deutlich dunklere Grundhelligkeit mit klaren Lichtinseln –
  kaltes Neonlicht in Läden und Treppenhäusern, warmes gedämpftes Glühlampenlicht
  in Wohnungen und Bäckerei. Die **Lesbarkeit für das Gameplay** bleibt immer
  oberstes Ziel (Türen, Griffe, Interaktionsobjekte erkennbar).
- **Material-Eigenschaften:** Überwiegend matt (`roughness` `0.70–0.95` für
  Putz, Tapete, Pappe, Stoff, Asphalt). Glanz (`roughness` `0.08–0.30`) nur
  gezielt für Pfützen, Glas, Emaille, Chrom und feuchte Kanten.

---

## 5. Erstes Basis-Texturset (`assets/textures/`)

Als Startpunkt existiert ein deterministischer Python-Generator
([`scripts/textures/build.py`](../../scripts/textures/build.py)), der sechs
nahtlos kachelbare `128×128`-PNG-Texturen (entsprechend 2×2 m Weltfläche bei
64 px/m) erzeugt:

- `assets/textures/plaster_exterior.png` – verwitterter Altbau-Außenputz
- `assets/textures/sidewalk_slabs.png` – Berliner Gehwegplatten mit Moosfugen
- `assets/textures/asphalt_wet.png` – nasser, körniger Straßen-Asphalt
- `assets/textures/wallpaper_raufaser.png` – vergilbte Raufasertapete
- `assets/textures/linoleum_kiosk.png` – vergilbtes Kiosk-Linoleum (Fliesenraster)
- `assets/textures/floorboards_wood.png` – abgetretene Altbau-Holzdielen

```bash
python3 scripts/textures/build.py --preview docs/style/textures_preview.png
```

![Übersicht der sechs kachelbaren Basistexturen (2×2 gekachelt)](textures_preview.png)

---

## 6. Abgleich mit dem aktuellen Stand im Repository

Aktuell befindet sich *Kaltmiete* technisch noch auf Graubox-Stand
([ADR 0005](../decisions/0005-grafikstil-im-mvp.md)):

- `crates/city_view/src/graybox.rs` rendert Wände, Böden, Decken und Straßen
  einfarbig über `Look::color()`.
- `crates/city_view/src/glb.rs` / [ADR 0055](../decisions/0055-moebelmodelle.md)
  lehnt GLBs mit Texturen aktuell bewusst ab.

Nächste sinnvolle Ausbauschritte, sobald Texturen integriert werden:

1. **UV-Koordinaten** (in Weltmetern skaliert für einheitliche Texeldichte) für
   die Graubox-Flächen (`Wall`, `Floor`, `Ceiling`, `Sidewalk`, `Street`, `Roof`).
2. **Einbindung des Basis-Sets** in `city_view` mit `ImageSampler::nearest()`
   und Sichtprüfung gegen die vier Stilbilder.
3. **Shader-/Material-Parameter** für `condition` (Schmutz/Abnutzung) und
   `snow_depth` (Schneeschicht im Winter).
4. **Prop-Pipeline entscheiden:** Ob Sculta-Props weiterhin ohne Textur bleiben
   (mit entsättigter, abgedunkelter Materialpalette + optionalem Noise-Shader)
   oder ob `city_view::glb` Texturen und `ImageSampler::nearest()` unterstützt.
5. **Neue Architekturentscheidung** in `docs/decisions/` anlegen, sobald der
   Stil als verbindlicher Nachfolger von ADR 0005 aktiviert wird.
