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
# Türblätter hängen an Türen, Mützen sitzen auf Köpfen.
DOOR_LEAF = "door_"

HEAD = """\
// Katalog der Kulisse (Notiz 0075): alle Props, die sich ohne Funktion aufstellen lassen.
// Erzeugt von `scripts/measure-props.py`, nicht von Hand ändern.
//
// `min` und `max` sind der Hüllquader des Modells in Metern (x Breite, y Höhe, z Tiefe,
// Vorderseite +z). Dahinter steht die Zahl der Dreiecke: Was viele hat, sparsam verwenden.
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


def measure(path):
    data = path.read_bytes()
    size = struct.unpack_from("<I", data, 12)[0]
    doc = json.loads(data[20 : 20 + size])
    blob = data[28 + size :]
    low, high, triangles = [float("inf")] * 3, [float("-inf")] * 3, 0

    def visit(index, parent):
        nonlocal triangles
        node = doc["nodes"][index]
        m = times(parent, matrix(node))
        if "mesh" in node:
            for p in doc["meshes"][node["mesh"]]["primitives"]:
                a = doc["accessors"][p["attributes"]["POSITION"]]
                count = doc["accessors"][p["indices"]]["count"] if "indices" in p else a["count"]
                triangles += count // 3
                view = doc["bufferViews"][a["bufferView"]]
                start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
                stride = view.get("byteStride", 12)
                for i in range(a["count"]):
                    v = struct.unpack_from("<3f", blob, start + i * stride)
                    for k in range(3):
                        c = sum(m[k][j] * v[j] for j in range(3)) + m[k][3]
                        low[k], high[k] = min(low[k], c), max(high[k], c)
        for child in node.get("children", []):
            visit(child, m)

    identity = [[float(i == j) for j in range(4)] for i in range(4)]
    for root in doc["scenes"][doc.get("scene", 0)]["nodes"]:
        visit(root, identity)
    return low, high, triangles


def main():
    sources = sorted((ROOT / "assets/sources/props").rglob("*.sculta"), key=lambda p: p.stem)
    lines = []
    for source in sources:
        leaf = source.parent.name == "building" and source.stem.startswith(DOOR_LEAF)
        if leaf or source.parent.name == "clothing":
            continue
        model = source.relative_to(ROOT / "assets/sources").with_suffix(".glb")
        built = ROOT / "assets" / model
        if not built.is_file():
            sys.exit(f"{model} fehlt, erst ./scripts/build-assets.sh")
        low, high, triangles = measure(built)
        # `+ 0.0` macht aus -0.0 eine 0.0.
        text = [", ".join(f"{round(c, 3) + 0.0:.3f}" for c in corner) for corner in (low, high)]
        lines.append(
            f'        Prop(id: "{source.stem}", model: "{model.as_posix()}", '
            f"min: ({text[0]}), max: ({text[1]})), // {triangles}\n"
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
