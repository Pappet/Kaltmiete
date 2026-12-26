"""Liest die fertigen GLBs zurück und prüft, was die Ansicht erwartet.

Geprüft wird die Datei, nicht der Zustand in Blender: Was der Export weglässt
oder umrechnet, fällt nur so auf.
"""

import json
import struct

import numpy as np

import plan
from plan import Problem

TYPES = {5120: "i1", 5121: "u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


class Glb:
    def __init__(self, path):
        data = path.read_bytes()
        magic, version, _ = struct.unpack_from("<4sII", data)
        if magic != b"glTF" or version != 2:
            raise Problem(f"{path.name}: keine glTF-2.0-Binärdatei")
        size = struct.unpack_from("<I", data, 12)[0]
        self.json = json.loads(data[20 : 20 + size])
        self.bin = data[20 + size + 8 :]
        self.extras = self.json["scenes"][self.json.get("scene", 0)].get("extras", {})
        self.nodes = {n.get("name"): n for n in self.json.get("nodes", [])}

    def array(self, index):
        acc = self.json["accessors"][index]
        view = self.json["bufferViews"][acc["bufferView"]]
        dtype, width = np.dtype(TYPES[acc["componentType"]]), WIDTH[acc["type"]]
        start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = view.get("byteStride", dtype.itemsize * width)
        raw = np.ndarray((acc["count"], width), dtype, self.bin, start, (stride, dtype.itemsize))
        out = raw.astype(np.float64)
        return out / np.iinfo(dtype).max if acc.get("normalized") else out

    def primitive(self, name):
        node = self.nodes.get(name)
        if node is None or "mesh" not in node:
            raise Problem(f"Mesh „{name}“ fehlt")
        primitives = self.json["meshes"][node["mesh"]]["primitives"]
        if len(primitives) != 1:
            raise Problem(f"„{name}“ hat {len(primitives)} Teile statt einem")
        return primitives[0]

    def joints(self):
        """Namen der Knochen im Skelett, bei Clip-Dateien ohne Skin aus dem Baum."""
        nodes = self.json["nodes"]
        out, todo = [], list(self.nodes[plan.SKELETON].get("children", []))
        while todo:
            node = nodes[todo.pop()]
            if "mesh" not in node:
                out.append(node["name"])
                todo.extend(node.get("children", []))
        return sorted(out)


def check_figure(path):
    """Prüft eine Figur und liefert Knochen und Maße je Mesh."""
    glb = Glb(path)
    palette = np.array([entry["color"] for entry in glb.extras["palette"]])
    if len(palette) > plan.MAX_COLORS:
        raise Problem(f"{len(palette)} Farben, erlaubt sind {plan.MAX_COLORS}")
    skins = glb.json.get("skins", [])
    if len(skins) != 1:
        raise Problem(f"{len(skins)} Skelette statt einem")
    names = sorted(glb.json["nodes"][j]["name"] for j in skins[0]["joints"])
    if names != glb.joints():
        raise Problem("Skin und Skelett haben nicht dieselben Knochen")
    if len(names) > plan.MAX_JOINTS:
        raise Problem(f"{len(names)} Knochen, erlaubt sind {plan.MAX_JOINTS}")
    joints = set(skins[0]["joints"])
    below = {c for j in joints for c in glb.json["nodes"][j].get("children", [])}
    roots = sorted(glb.json["nodes"][j]["name"] for j in joints - below)
    if len(roots) != 1:
        raise Problem(f"{len(roots)} Wurzelknochen statt einem: {', '.join(roots)}")
    sizes = {}
    for name in (*plan.LEVELS, plan.SHADOW):
        prim = glb.primitive(name)
        attrs = prim["attributes"]
        if glb.nodes[name].get("skin") != 0:
            raise Problem(f"„{name}“ hängt nicht am Skelett")
        if "JOINTS_1" in attrs:
            raise Problem(f"„{name}“ hat mehr als vier Knochen je Punkt")
        weights = glb.array(attrs["WEIGHTS_0"])
        if not np.isfinite(weights).all() or np.abs(weights.sum(axis=1) - 1).max() > 1e-3:
            raise Problem(f"„{name}“: Gewichte ergeben nicht 1")
        if glb.array(attrs["JOINTS_0"]).max() >= len(names):
            raise Problem(f"„{name}“ verweist auf unbekannte Knochen")
        colors = 0
        if name == plan.SHADOW:
            if "COLOR_0" in attrs:
                raise Problem("Die Schattenform trägt Farben")
        else:
            if "COLOR_0" not in attrs:
                raise Problem(f"„{name}“ hat keine Vertexfarben")
            rgb = glb.array(attrs["COLOR_0"])[:, :3]
            gap = np.abs(rgb[:, None, :] - palette[None, :, :]).max(axis=2)
            if gap.min(axis=1).max() > 1e-3:
                raise Problem(f"„{name}“ enthält Farben außerhalb der Palette")
            entry = gap.argmin(axis=1)
            colors = len(np.unique(entry))
            corners = entry[glb.array(prim["indices"])[:, 0].astype(int)].reshape(-1, 3)
            if (corners != corners[:, :1]).any():
                raise Problem(f"„{name}“ hat Dreiecke mit zwei Farben")
        sizes[name] = {
            "triangles": glb.json["accessors"][prim["indices"]]["count"] // 3,
            "vertices": len(weights),
            "colors": colors,
        }
    if sizes["lod0"]["colors"] != len(palette):
        raise Problem("Nicht jede Farbe der Palette kommt in der vollen Stufe vor")
    return {"joints": names, "sizes": sizes}


def check_clips(path, clips):
    """Prüft eine Datei, die genau `clips` enthalten soll, und liefert ihre Knochen."""
    glb = Glb(path)
    animations = {a["name"]: a for a in glb.json.get("animations", [])}
    if sorted(animations) != sorted(clips):
        raise Problem(f"Clips in der Datei: {', '.join(sorted(animations)) or 'keine'}")
    if sorted(glb.extras["clip_s"]) != sorted(clips):
        raise Problem("Clip-Längen in den extras passen nicht zu den Clips")
    for name, animation in animations.items():
        ends = [glb.array(s["input"])[-1, 0] for s in animation["samplers"]]
        want = glb.extras["clip_s"][name]
        if abs(max(ends) - want) > 1e-3:
            raise Problem(f"{name}: Clip endet bei {max(ends):.3f} s statt {want:.3f} s")
    if sorted(glb.extras["stride_m"]) != sorted(plan.STRIDE_CLIPS):
        raise Problem("Schrittlängen fehlen in den extras")
    return {"joints": glb.joints()}
