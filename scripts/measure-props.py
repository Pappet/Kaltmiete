#!/usr/bin/env python3
"""Schreibt den Katalog der Kulisse, `content/decor/props.ron` (Notiz 0075).

Misst den Hüllquader und zählt die Dreiecke jedes gebauten Props. Validator und Navigation
rechnen mit diesen Maßen, denn die GLBs liegen nicht im Repository.

Aufruf, nachdem sich eine Quelle geändert hat oder dazugekommen ist:
  ./scripts/build-assets.sh
  python3 scripts/measure-props.py          # schreibt den Katalog neu
  python3 scripts/measure-props.py --check  # prüft nur, ob er noch stimmt
"""

import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "content/decor/props.ron"
# Ab hier geht man darunter hindurch, wie `HEADROOM_MM` in `city_graybox`.
HEADROOM = 2.0
# Um so viel muss ein Prop oben breiter sein als unten, damit es eine eigene Standfläche hat.
OVERHANG = 0.15
# Schmaler darf sie nicht sein, sonst verschwindet sie im Raster der Navigation (Notiz 0036).
MIN_FOOT = 0.12
# Türblätter hängen an Türen, Rahmen stecken in Fenstern, Mützen sitzen auf Köpfen.
FITTED = ("door_", "window_")

HEAD = """\
// Katalog der Kulisse (Notiz 0075): alle Props, die sich ohne Funktion aufstellen lassen.
// Erzeugt von `scripts/measure-props.py`, nicht von Hand ändern.
//
// `min` und `max` sind der Hüllquader des Modells in Metern (x Breite, y Höhe, z Tiefe,
// Vorderseite +z). `triangles` ist die Zahl der Dreiecke: Was viele hat, sparsam verwenden. Ein
// Test begrenzt die Summe je Haus (Notiz 0072).
// `foot` haben Props, die über Kopfhöhe ausladen (Baum, Laterne): die Grundfläche darunter als
// (x0, z0, x1, z1). Nur sie ist im Weg.
PropsFile(
    props: [
"""


def matrix(node):
    if "matrix" in node:
        m = node["matrix"]
        return [[m[c * 4 + r] for c in range(4)] for r in range(4)]
    x, y, z, w = node.get("rotation", [0, 0, 0, 1])
    s = node.get("scale", [1, 1, 1])
    t = node.get("translation", [0, 0, 0])
    r = [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ]
    return [[r[i][j] * s[j] for j in range(3)] + [t[i]] for i in range(3)] + [[0, 0, 0, 1]]


def times(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]


INDEX = {5121: "B", 5123: "H", 5125: "I"}


def measure(path):
    """Hüllquader, Zahl der Dreiecke und Standfläche (oder None)."""
    data = path.read_bytes()
    size = struct.unpack_from("<I", data, 12)[0]
    doc = json.loads(data[20 : 20 + size])
    blob = data[28 + size :]
    low, high, triangles = [float("inf")] * 3, [float("-inf")] * 3, 0
    foot = [[float("inf")] * 2, [float("-inf")] * 2]

    def under(x, z):
        for k, c in enumerate((x, z)):
            foot[0][k], foot[1][k] = min(foot[0][k], c), max(foot[1][k], c)

    def start(a):
        view = doc["bufferViews"][a["bufferView"]]
        return view.get("byteOffset", 0) + a.get("byteOffset", 0), view.get("byteStride")

    def visit(index, parent):
        nonlocal triangles
        node = doc["nodes"][index]
        m = times(parent, matrix(node))
        if "mesh" in node:
            for p in doc["meshes"][node["mesh"]]["primitives"]:
                a = doc["accessors"][p["attributes"]["POSITION"]]
                at, stride = start(a)
                points = []
                for i in range(a["count"]):
                    v = struct.unpack_from("<3f", blob, at + i * (stride or 12))
                    point = [sum(m[k][j] * v[j] for j in range(3)) + m[k][3] for k in range(3)]
                    points.append(point)
                    for k, c in enumerate(point):
                        low[k], high[k] = min(low[k], c), max(high[k], c)
                order = range(a["count"])
                if "indices" in p:
                    i = doc["accessors"][p["indices"]]
                    form = f"<{i['count']}{INDEX[i['componentType']]}"
                    order = struct.unpack_from(form, blob, start(i)[0])
                triangles += len(order) // 3
                for i in range(0, len(order) - 2, 3):
                    corners = [points[k] for k in order[i : i + 3]]
                    for p0, p1 in zip(corners, corners[1:] + corners[:1]):
                        if p0[1] <= HEADROOM:
                            under(p0[0], p0[2])
                        if (p0[1] <= HEADROOM) != (p1[1] <= HEADROOM):
                            f = (HEADROOM - p0[1]) / (p1[1] - p0[1])
                            under(p0[0] + f * (p1[0] - p0[0]), p0[2] + f * (p1[2] - p0[2]))
        for child in node.get("children", []):
            visit(child, m)

    identity = [[float(i == j) for j in range(4)] for i in range(4)]
    for root in doc["scenes"][doc.get("scene", 0)]["nodes"]:
        visit(root, identity)
    for k in range(2):
        pad = max(0.0, MIN_FOOT - (foot[1][k] - foot[0][k])) / 2
        foot[0][k], foot[1][k] = foot[0][k] - pad, foot[1][k] + pad
    wider = (high[2 * k] - low[2 * k] - foot[1][k] + foot[0][k] for k in range(2))
    return low, high, triangles, foot if max(wider) > OVERHANG else None


def main():
    sources = sorted((ROOT / "assets/sources/props").rglob("*.sculta"), key=lambda p: p.stem)
    lines = []
    for source in sources:
        fitted = source.parent.name == "building" and source.stem.startswith(FITTED)
        if fitted or source.parent.name == "clothing":
            continue
        model = source.relative_to(ROOT / "assets/sources").with_suffix(".glb")
        built = ROOT / "assets" / model
        if not built.is_file():
            sys.exit(f"{model} fehlt, erst ./scripts/build-assets.sh")
        low, high, triangles, foot = measure(built)
        # `+ 0.0` macht aus -0.0 eine 0.0.
        text = [", ".join(f"{round(c, 3) + 0.0:.3f}" for c in corner) for corner in (low, high)]
        if foot:
            corners = ", ".join(f"{round(c, 3) + 0.0:.3f}" for c in foot[0] + foot[1])
            text[1] += f"), foot: Some(({corners})"
        lines.append(
            f'        Prop(id: "{source.stem}", model: "{model.as_posix()}", '
            f"min: ({text[0]}), max: ({text[1]}), triangles: {triangles}),\n"
        )
    text = HEAD + "".join(lines) + "    ],\n)\n"
    if "--check" in sys.argv[1:]:
        if OUT.read_text() != text:
            sys.exit("Der Katalog passt nicht zu den gebauten Props: python3 scripts/measure-props.py")
        print(f"{len(lines)} Props, der Katalog stimmt")
        return
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text)
    print(f"{len(lines)} Props in {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
