#!/usr/bin/env python3
"""Erzeugt deterministische, nahtlos kachelbare Retro-Pixeltexturen für Kaltmiete.

Zielstil laut `docs/style/README.md`:
- Obenseuer-inspirierter Retro-3D-Look (Berlin 80er/90er, Spätherbst, düster & gebraucht)
- 128×128 px je 2×2 m Weltfläche (= 64 px/m) für einheitliche, grob sichtbare Texel
- 100 % periodisch kachelbar (Torus-Noise, keine sichtbaren Kanten)
- Verlustfreie PNGs für Nearest-Neighbor-Sampling (`ImageSampler::nearest()`)

Aufruf:
    python3 scripts/textures/build.py
    python3 scripts/textures/build.py --preview docs/style/textures_preview.png
"""

from __future__ import annotations

import argparse
import math
from pathlib import Path
from PIL import Image, ImageDraw

SIZE = 128  # 128×128 px für 2×2 m Weltfläche (64 px/m)


def clamp(v: float, lo: float = 0.0, hi: float = 1.0) -> float:
    return lo if v < lo else (hi if v > hi else v)


def lerp(a: float, b: float, t: float) -> float:
    return a + (b - a) * t


def smoothstep(t: float) -> float:
    return t * t * (3.0 - 2.0 * t)


def hash2d(ix: int, iy: int, seed: int) -> float:
    """Deterministischer Hash in [0, 1)."""
    n = (ix * 374761393 + iy * 668265263 + seed * 1442695041) & 0xFFFFFFFF
    n = (n ^ (n >> 13)) * 1274126177 & 0xFFFFFFFF
    n = n ^ (n >> 16)
    return (n & 0xFFFFFF) / float(0x1000000)


def periodic_value_noise(
    x: float, y: float, period_x: int, period_y: int, seed: int
) -> float:
    """Nahtlos periodisches 2D-Value-Noise in [0, 1]."""
    fx = x * period_x
    fy = y * period_y
    x0 = int(math.floor(fx))
    y0 = int(math.floor(fy))
    tx = smoothstep(fx - x0)
    ty = smoothstep(fy - y0)

    ix0 = x0 % period_x
    iy0 = y0 % period_y
    ix1 = (ix0 + 1) % period_x
    iy1 = (iy0 + 1) % period_y

    v00 = hash2d(ix0, iy0, seed)
    v10 = hash2d(ix1, iy0, seed)
    v01 = hash2d(ix0, iy1, seed)
    v11 = hash2d(ix1, iy1, seed)

    return lerp(lerp(v00, v10, tx), lerp(v01, v11, tx), ty)


def fbm(
    u: float,
    v: float,
    base_px: int,
    base_py: int,
    octaves: int,
    seed: int,
    persistence: float = 0.5,
) -> float:
    """Periodisches fraktales Rauschen (FBM) in [0, 1]."""
    total = 0.0
    amp = 1.0
    norm = 0.0
    px, py = base_px, base_py
    for i in range(octaves):
        total += periodic_value_noise(u, v, px, py, seed + i * 97) * amp
        norm += amp
        amp *= persistence
        px *= 2
        py *= 2
    return total / norm


def mix_rgb(
    c1: tuple[float, float, float], c2: tuple[float, float, float], t: float
) -> tuple[float, float, float]:
    t = clamp(t)
    return (
        lerp(c1[0], c2[0], t),
        lerp(c1[1], c2[1], t),
        lerp(c1[2], c2[2], t),
    )


def scale_rgb(
    c: tuple[float, float, float], factor: float
) -> tuple[float, float, float]:
    return (c[0] * factor, c[1] * factor, c[2] * factor)


def quantize_retro(
    c: tuple[float, float, float], x: int, y: int, levels: int = 28
) -> tuple[int, int, int]:
    """Subtile 2×2-Bayer-Dithering-Quantisierung für authentischen Retro-Look."""
    bayer = ((0.0, 0.5), (0.75, 0.25))[y & 1][x & 1] - 0.5
    step = 1.0 / levels
    out = []
    for ch in c:
        q = round((clamp(ch) + bayer * step * 0.45) * levels) / levels
        out.append(int(clamp(q) * 255.0 + 0.5))
    return (out[0], out[1], out[2])


def make_image(pixel_fn, levels: int = 28) -> Image.Image:
    img = Image.new("RGB", (SIZE, SIZE))
    px = img.load()
    for y in range(SIZE):
        v = y / SIZE
        for x in range(SIZE):
            u = x / SIZE
            px[x, y] = quantize_retro(pixel_fn(x, y, u, v), x, y, levels=levels)
    return img


# ---------------------------------------------------------------------------
# 1. Außenputz Altbau (plaster_exterior.png)
# ---------------------------------------------------------------------------
def gen_plaster_exterior() -> Image.Image:
    base_grey = (0.43, 0.41, 0.36)
    warm_ochre = (0.50, 0.45, 0.35)
    damp_soot = (0.23, 0.23, 0.20)
    moss_tint = (0.30, 0.33, 0.25)
    patch_light = (0.54, 0.51, 0.44)

    def px(x: int, y: int, u: float, v: float):
        # Grobe Putzflächen und verwitterte Farbschichten
        broad = fbm(u, v, 3, 3, 4, seed=101, persistence=0.55)
        med = fbm(u, v, 7, 7, 3, seed=105, persistence=0.55)
        grain = fbm(u, v, 20, 20, 3, seed=109, persistence=0.62)
        speck = hash2d(x, y, seed=113)

        col = mix_rgb(base_grey, warm_ochre, smoothstep(clamp((broad - 0.32) * 2.1)))

        # Leichte alte Ausbesserungs-/Farbflächen im Putz
        patch = fbm(u, v, 4, 4, 3, seed=121, persistence=0.5)
        if patch > 0.62:
            col = mix_rgb(col, patch_light, clamp((patch - 0.62) * 2.5) * 0.42)

        # Vertikale Wasser- und Rußläufe
        streaks = fbm(u, v, 14, 2, 3, seed=117, persistence=0.55)
        streak_mod = fbm(u, v, 5, 3, 2, seed=119)
        streak_mask = clamp((streaks - 0.52) * 2.4) * clamp((streak_mod - 0.32) * 2.0)
        col = mix_rgb(col, damp_soot, streak_mask * 0.72)

        # Feuchte, leicht grünliche Stellen
        moss = fbm(u, v, 6, 4, 3, seed=129, persistence=0.5)
        col = mix_rgb(col, moss_tint, clamp((moss - 0.60) * 2.8) * 0.45)

        # Körnige, leicht raue Putzstruktur
        col = scale_rgb(col, 0.84 + grain * 0.26 + (speck - 0.5) * 0.08)

        # Dezente, nur stellenweise auftretende Haarrisse (durch Maske unterbrochen)
        crack_zone = fbm(u, v, 3, 3, 2, seed=161)
        if crack_zone > 0.60:
            crack = abs(fbm(u, v, 8, 5, 3, seed=167, persistence=0.5) - 0.5)
            if crack < 0.008:
                fade = clamp((crack_zone - 0.60) * 5.0)
                col = scale_rgb(col, 1.0 - 0.38 * fade)

        # Subtile flächige Putz-Abplatzungen (heller Unterputz / dunkle Kante)
        if med < 0.28:
            col = scale_rgb(col, 0.78)
        elif med < 0.31:
            col = scale_rgb(col, 1.06)

        return col

    return make_image(px, levels=24)


# ---------------------------------------------------------------------------
# 2. Berliner Gehwegplatten (sidewalk_slabs.png)
# ---------------------------------------------------------------------------
def gen_sidewalk_slabs() -> Image.Image:
    slab_light = (0.41, 0.42, 0.40)
    slab_dark = (0.28, 0.29, 0.28)
    joint_dark = (0.12, 0.13, 0.11)
    moss_col = (0.20, 0.26, 0.14)
    wet_tint = (0.16, 0.18, 0.20)

    def px(x: int, y: int, u: float, v: float):
        # 2×2 große Platten (je 64×64 px = 1×1 m)
        tile = 64
        tx = x // tile
        ty = y // tile
        lx = x % tile
        ly = y % tile

        slab_var = hash2d(tx, ty, seed=201)
        grain = fbm(u, v, 18, 18, 3, seed=211, persistence=0.62)
        blotch = fbm(u, v, 4, 4, 3, seed=223, persistence=0.55)
        speck = hash2d(x, y, seed=229)

        col = mix_rgb(slab_dark, slab_light, 0.22 + slab_var * 0.58)
        col = scale_rgb(col, 0.80 + grain * 0.30 + (speck - 0.5) * 0.10)
        col = mix_rgb(col, wet_tint, clamp((blotch - 0.54) * 2.3) * 0.52)

        # Verwitterte Fugen + Moos
        dist_edge = min(lx, ly, tile - 1 - lx, tile - 1 - ly)
        edge_jitter = fbm(u, v, 24, 24, 2, seed=233)
        if dist_edge == 0 or (dist_edge == 1 and edge_jitter < 0.45):
            moss_n = fbm(u, v, 8, 8, 3, seed=241)
            col = mix_rgb(joint_dark, moss_col, clamp((moss_n - 0.40) * 2.4))
        elif dist_edge <= 3:
            if lx <= 2 or ly <= 2:
                col = scale_rgb(col, 0.86)
            else:
                col = scale_rgb(col, 1.07)
            moss_edge = fbm(u, v, 10, 10, 2, seed=247)
            if moss_edge > 0.65:
                col = mix_rgb(col, moss_col, 0.55)

        # Einzelne kurze Haarrisse, lokal begrenzt
        crack_zone = fbm(u, v, 3, 3, 2, seed=251)
        if crack_zone > 0.66 and dist_edge > 3:
            crack = abs(fbm(u, v, 6, 6, 3, seed=257, persistence=0.5) - 0.5)
            if crack < 0.008:
                col = scale_rgb(col, 0.62)

        return col

    return make_image(px, levels=22)


# ---------------------------------------------------------------------------
# 3. Nasser Straßen-Asphalt (asphalt_wet.png)
# ---------------------------------------------------------------------------
def gen_asphalt_wet() -> Image.Image:
    dry_dark = (0.16, 0.17, 0.19)
    dry_mid = (0.24, 0.25, 0.27)
    wet_patch = (0.08, 0.09, 0.12)
    tar_seam = (0.06, 0.06, 0.07)

    def px(x: int, y: int, u: float, v: float):
        macro = fbm(u, v, 3, 3, 4, seed=307, persistence=0.55)
        pebble = hash2d(x, y, seed=313)
        fine = fbm(u, v, 24, 24, 2, seed=317, persistence=0.6)

        col = mix_rgb(dry_dark, dry_mid, macro)
        # Kräftiger Splitt / Körnung im Asphalt
        col = scale_rgb(col, 0.76 + pebble * 0.38 + (fine - 0.5) * 0.16)

        # Feuchte, dunklere Flecken / Pfützenansätze
        wet = fbm(u, v, 3, 3, 3, seed=331, persistence=0.52)
        if wet > 0.55:
            t = smoothstep(clamp((wet - 0.55) * 3.0))
            col = mix_rgb(col, wet_patch, t * 0.78)
            # Nasse Stellen haben etwas weniger Splitt-Kontrast
            col = mix_rgb(col, wet_patch, 0.18 * t)

        # Sehr gezielter, unterbrochener Teerriss (nicht flächendeckend)
        crack_zone = fbm(u, v, 2, 2, 2, seed=341)
        if crack_zone > 0.62:
            crack = abs(fbm(u, v, 4, 6, 3, seed=347, persistence=0.5) - 0.5)
            if crack < 0.008:
                col = mix_rgb(col, tar_seam, 0.85)

        return col

    return make_image(px, levels=22)


# ---------------------------------------------------------------------------
# 4. Raufasertapete Altbau-Wohnung (wallpaper_raufaser.png)
# ---------------------------------------------------------------------------
def gen_wallpaper_raufaser() -> Image.Image:
    base_wall = (0.55, 0.52, 0.44)
    yellowed = (0.50, 0.45, 0.32)
    grime = (0.30, 0.28, 0.23)

    def px(x: int, y: int, u: float, v: float):
        # Große Vergilbungs- und Feuchtigkeitswolken
        stain = fbm(u, v, 3, 3, 4, seed=401, persistence=0.55)
        dirt = fbm(u, v, 4, 3, 3, seed=409, persistence=0.5)
        col = mix_rgb(base_wall, yellowed, smoothstep(clamp((stain - 0.36) * 2.1)))
        col = mix_rgb(col, grime, clamp((dirt - 0.56) * 2.4) * 0.56)

        # Feine Raufaser-Holzspäne (Sprenkelung)
        bump = hash2d(x, y, seed=419)
        if bump > 0.86:
            col = scale_rgb(col, 1.07)
        elif bump < 0.14:
            col = scale_rgb(col, 0.91)
        else:
            col = scale_rgb(col, 0.96 + bump * 0.08)

        # Subtile vertikale Tapetenbahn-Nähte (alle 64 px = 1 m)
        seam_x = x % 64
        if seam_x == 0:
            col = scale_rgb(col, 0.80)
        elif seam_x == 1:
            col = scale_rgb(col, 1.04)

        return col

    return make_image(px, levels=24)


# ---------------------------------------------------------------------------
# 5. Kiosk-Linoleum im Fliesenraster (linoleum_kiosk.png)
# ---------------------------------------------------------------------------
def gen_linoleum_kiosk() -> Image.Image:
    tile_a = (0.50, 0.45, 0.31)
    tile_b = (0.45, 0.40, 0.27)
    scuff = (0.27, 0.25, 0.19)
    grout = (0.19, 0.17, 0.12)

    def px(x: int, y: int, u: float, v: float):
        # 4×4 Kacheln auf 128×128 (= 50×50 cm Kacheln)
        tile = 32
        tx = x // tile
        ty = y // tile
        lx = x % tile
        ly = y % tile

        t_var = hash2d(tx, ty, seed=503)
        col = mix_rgb(tile_b, tile_a, t_var)

        # Linoleum-Sprenkelung
        speckle = hash2d(x, y, seed=509)
        col = scale_rgb(col, 0.89 + speckle * 0.20)

        # Schmutz- und Laufspuren über mehrere Fliesen hinweg
        wear = fbm(u, v, 4, 4, 4, seed=521, persistence=0.55)
        col = mix_rgb(col, scuff, clamp((wear - 0.50) * 2.2) * 0.62)

        # Fugen (1 px dunkle Naht + leichter Schmutzrand)
        if lx == 0 or ly == 0:
            col = mix_rgb(grout, scuff, 0.22)
        elif lx == 1 or ly == 1:
            col = scale_rgb(col, 0.90)
        elif lx == tile - 1 or ly == tile - 1:
            col = scale_rgb(col, 1.05)

        return col

    return make_image(px, levels=24)


# ---------------------------------------------------------------------------
# 6. Altbau-Holzdielen (floorboards_wood.png)
# ---------------------------------------------------------------------------
def gen_floorboards_wood() -> Image.Image:
    wood_dark = (0.17, 0.12, 0.08)
    wood_mid = (0.28, 0.20, 0.13)
    wood_worn = (0.39, 0.30, 0.20)
    grime_dark = (0.11, 0.09, 0.07)
    gap_col = (0.06, 0.05, 0.04)

    def px(x: int, y: int, u: float, v: float):
        # 8 Dielen über 128 px (= 16 px breit -> 25 cm breite Altbaudielen)
        plank_w = 16
        plank_id = x // plank_w
        lx = x % plank_w

        # Versetzte Stirnfugen alle 64 px (1 m)
        stagger = int(hash2d(plank_id, 0, seed=601) * 64)
        ly = (y + stagger) % 64
        seg_id = ((y + stagger) // 64) % 2

        p_var = hash2d(plank_id, seg_id, seed=607)
        col = mix_rgb(wood_dark, wood_mid, p_var)

        # Deutliche, langgezogene Holzmaserung
        grain = fbm(u + plank_id * 0.17, v, 32, 3, 3, seed=613, persistence=0.58)
        ring = math.sin(grain * math.pi * 7.0) * 0.5 + 0.5
        col = mix_rgb(col, wood_worn, ring * 0.34)

        # Feine Holzfasern
        fiber = hash2d(x, y // 2, seed=617)
        col = scale_rgb(col, 0.90 + fiber * 0.18)

        # Abgetretene helle Stellen und schmutzige dunkle Flecken
        scuff = fbm(u, v, 3, 3, 4, seed=619, persistence=0.55)
        if scuff > 0.56:
            col = mix_rgb(col, wood_worn, clamp((scuff - 0.56) * 2.2) * 0.65)
        elif scuff < 0.38:
            col = mix_rgb(col, grime_dark, clamp((0.38 - scuff) * 2.4) * 0.60)

        # Längs- und Stirnfugen
        if lx == 0 or ly == 0:
            col = gap_col
        elif lx == 1:
            col = scale_rgb(col, 0.80)
        elif lx == plank_w - 1:
            col = scale_rgb(col, 1.09)

        # Kleine dunkle Nagellöcher nahe der Stirnfuge
        if ly in (3, 4) and lx in (4, plank_w - 4):
            col = gap_col

        return col

    return make_image(px, levels=24)


GENERATORS = [
    ("plaster_exterior", "Aussenputz (Altbau)", gen_plaster_exterior),
    ("sidewalk_slabs", "Gehwegplatten", gen_sidewalk_slabs),
    ("asphalt_wet", "Asphalt (nass)", gen_asphalt_wet),
    ("wallpaper_raufaser", "Raufasertapete", gen_wallpaper_raufaser),
    ("linoleum_kiosk", "Linoleum (Kiosk)", gen_linoleum_kiosk),
    ("floorboards_wood", "Dielenboden (Altbau)", gen_floorboards_wood),
]


def build_preview(
    images: list[tuple[str, str, Image.Image]], out_path: Path
) -> None:
    """Erzeugt ein 3×2-Vorschaubild, jede Textur 2×2 gekachelt und 2× nearest-skaliert."""
    tile_px = SIZE * 2  # 2×2 gekachelt = 256 px
    cell_w = tile_px * 2  # 2× nearest-upscale = 512 px
    cell_h = tile_px * 2
    pad = 24
    label_h = 34
    cols, rows = 3, 2

    w = pad + cols * (cell_w + pad)
    h = pad + rows * (cell_h + label_h + pad)
    sheet = Image.new("RGB", (w, h), (24, 25, 28))
    draw = ImageDraw.Draw(sheet)

    for idx, (slug, title, img) in enumerate(images):
        c = idx % cols
        r = idx // cols
        ox = pad + c * (cell_w + pad)
        oy = pad + r * (cell_h + label_h + pad)

        # 2×2 kacheln zur Kontrolle nahtloser Übergänge
        tiled = Image.new("RGB", (tile_px, tile_px))
        for ty in range(2):
            for tx in range(2):
                tiled.paste(img, (tx * SIZE, ty * SIZE))
        zoomed = tiled.resize((cell_w, cell_h), Image.Resampling.NEAREST)
        sheet.paste(zoomed, (ox, oy))

        # Beschriftung unter der Kachel (ASCII für Bitmap-Default-Font)
        draw.text(
            (ox + 2, oy + cell_h + 10),
            f"{title}  ({slug}.png | 128x128 | 2x2 gekachelt)",
            fill=(220, 220, 215),
        )

    out_path.parent.mkdir(parents=True, exist_ok=True)
    sheet.save(out_path, optimize=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path("assets/textures"),
        help="Zielverzeichnis für die 128×128-PNG-Texturen",
    )
    parser.add_argument(
        "--preview",
        type=Path,
        default=None,
        help="Optionales 2×2-gekacheltes Vorschau-Übersichtsbild",
    )
    args = parser.parse_args()

    args.out_dir.mkdir(parents=True, exist_ok=True)
    built: list[tuple[str, str, Image.Image]] = []
    for slug, title, fn in GENERATORS:
        img = fn()
        target = args.out_dir / f"{slug}.png"
        img.save(target, optimize=True)
        built.append((slug, title, img))
        print(f"Erzeugt: {target} ({img.size[0]}×{img.size[1]})")

    if args.preview is not None:
        build_preview(built, args.preview)
        print(f"Vorschau: {args.preview}")


if __name__ == "__main__":
    main()
