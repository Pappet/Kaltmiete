"""Baut die Figuren der Ansicht aus den vier Quaternius-Paketen (CC0).

Aufruf über scripts/build-figures.sh:
  blender -b --factory-startup -P build.py -- <ausgabe> <clips-1> <clips-2> <männer> <frauen>

Verfahren: Beide Skelette stehen in Ruhe in T-Pose. Je Bild bekommt jeder
Zielknochen die Weltdrehung seines Quellknochens relativ zu dessen Ruhepose.
Die Füße der Figuren hängen am Root (IK-Aufbau) und werden deshalb an das
Schienbein gesetzt; ohne das blieben sie am Boden stehen.

Die Clips entstehen einmal je Geschlecht am ersten Outfit. Jedes weitere Outfit
wird mit denselben Clips gemessen, denn so benutzt sie die Ansicht.
"""

import math
import re
import sys
import traceback
from pathlib import Path

import bpy  # Vor bmesh: Als Python-Paket stellt erst bpy die übrigen Module bereit.
import bmesh
import numpy as np
from mathutils import Matrix, Vector
from mathutils.kdtree import KDTree

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

import glb  # noqa: E402
import plan  # noqa: E402
from plan import FPS, Problem  # noqa: E402

# Die Pakete blicken im glTF nach +Z, die Ansicht nach −Z.
TURN = Matrix.Rotation(math.pi, 4, "Z")

# Zielknochen -> Quellknochen, Eltern vor Kindern.
BONES = {
    "Body": "pelvis",
    "Hips": "pelvis",
    "Abdomen": "spine_01",
    "Torso": "spine_02",
    "Chest": "spine_03",
    "Neck": "neck_01",
    "Head": "Head",
}
for _t, _s in (("L", "l"), ("R", "r")):
    BONES |= {
        f"Shoulder.{_t}": f"clavicle_{_s}",
        f"UpperArm.{_t}": f"upperarm_{_s}",
        f"LowerArm.{_t}": f"lowerarm_{_s}",
        f"Wrist.{_t}": f"hand_{_s}",
        f"UpperLeg.{_t}": f"thigh_{_s}",
        f"LowerLeg.{_t}": f"calf_{_s}",
        f"Foot.{_t}": f"foot_{_s}",
    }
    for _f in ("Index", "Middle", "Ring", "Pinky"):
        # Glied 1 beginnt am Handgelenk (Mittelhand) und folgt der Hand.
        BONES[f"{_f}1.{_t}"] = f"hand_{_s}"
        for _i in (2, 3, 4):
            BONES[f"{_f}{_i}.{_t}"] = f"{_f.lower()}_0{_i - 1}_{_s}"
    for _i in (1, 2, 3):
        BONES[f"Thumb{_i}.{_t}"] = f"thumb_0{_i}_{_s}"

# Hier weicht die Ruherichtung leicht ab; sie wird auf die Quelle gedreht.
ALIGN = ("UpperArm", "LowerArm", "UpperLeg", "LowerLeg")


class Report:
    """Der Bericht: geht auf die Konsole und nach masse.txt."""

    def __init__(self):
        self.lines, self.problems, self.hints = [], [], []

    def add(self, line):
        self.lines.append(line)

    def problem(self, where, text):
        self.problems.append(f"{where}: {text}")

    def hint(self, where, text):
        self.hints.append(f"{where}: {text}")

    def text(self):
        out = list(self.lines)
        if self.hints:
            out += ["", "Hinweise (kein Abbruch):", *(f"  {h}" for h in self.hints)]
        if self.problems:
            out += ["", "Fehler:", *(f"  {p}" for p in self.problems)]
        return "\n".join(out) + "\n"


# --- Einlesen ---------------------------------------------------------------


def clear():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = FPS


def load(path):
    """Importiert eine Datei: Skelett und die Meshes daran."""
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=str(path))
    bpy.context.view_layer.update()
    new = [o for o in bpy.data.objects if o not in before]
    arms = [o for o in new if o.type == "ARMATURE"]
    if len(arms) != 1:
        raise Problem(f"{len(arms)} Skelette statt einem")
    arm = arms[0]
    # Der Import legt eine Form zum Anzeigen der Knochen an, kein Teil der Figur.
    shapes = {b.custom_shape for b in arm.pose.bones}
    meshes = [o for o in new if o.type == "MESH" and o not in shapes]
    loose = [o.name for o in meshes if o.parent != arm or o.parent_type != "OBJECT"]
    if loose:
        raise Problem(f"Teile ohne Skelett: {', '.join(loose)}")
    return arm, meshes


def need_bones(arm, names):
    missing = [n for n in names if n not in arm.data.bones]
    if missing:
        raise Problem(f"Knochen fehlen: {', '.join(missing)}")


def sample_clips(paths, report):
    """Clip -> Liste je Bild: (Drehung relativ zur Ruhe je Knochen, Versatz der
    Hüftmitte in Beinlängen). Dazu die Ruherichtung je Knochen."""
    clear()
    out, dirs, known = {}, None, []
    used = sorted(set(BONES.values()))
    for path in paths:
        arm, _ = load(path)
        need_bones(arm, used)
        world = TURN @ arm.matrix_world
        rest = {n: world @ arm.data.bones[n].matrix_local for n in used}
        inv = {n: m.to_quaternion().inverted() for n, m in rest.items()}
        hip = (rest["thigh_l"].translation + rest["thigh_r"].translation) / 2
        leg = hip.z - rest["foot_l"].translation.z
        tails = {n: world @ arm.data.bones[n].tail_local for n in used}
        own = {n: (tails[n] - rest[n].translation).normalized() for n in used}
        dirs = dirs or own
        bent = [n for n in used if own[n].angle(dirs[n]) > math.radians(1)]
        if bent:
            report.hint("Clips", f"{path.name} hat eine andere Ruhepose als die erste Bibliothek: {', '.join(bent)}")
        for track in arm.animation_data.nla_tracks if arm.animation_data else []:
            track.mute = True
        known += sorted(a.name for a in bpy.data.actions if a.name not in known)
        fresh = [name for name in plan.ALL_CLIPS if name in bpy.data.actions and name not in out]
        report.add(f"{path.name}: {', '.join(fresh) or 'kein gesuchter Clip'}")
        for name in fresh:
            action = bpy.data.actions[name]
            arm.animation_data.action = action
            arm.animation_data.action_slot = action.slots[0]
            first, last = (round(f) for f in action.frame_range)
            frames = []
            for f in range(first, last + 1):
                bpy.context.scene.frame_set(f)
                pose = {n: world @ arm.pose.bones[n].matrix for n in used}
                rot = {n: pose[n].to_quaternion() @ inv[n] for n in used}
                mid = (pose["thigh_l"].translation + pose["thigh_r"].translation) / 2
                frames.append((rot, (mid - hip) / leg))
            out[name] = frames
    missing = [c for c in plan.CLIPS if c not in out]
    if missing:
        raise Problem(f"Clips fehlen: {', '.join(missing)}")
    missing = [c for c in plan.ACTIVITY_CLIPS if c not in out]
    if missing:
        report.hint(
            "Clips",
            f"für Tätigkeiten fehlen {', '.join(missing)}, dabei stehen die Figuren nur. In den Paketen: {', '.join(known)}",
        )
    return {c: out[c] for c in plan.ALL_CLIPS if c in out}, dirs, leg


def load_figure(path):
    """Importiert ein Outfit in Ruhepose, Blick nach −Z, Maße in Metern."""
    known = set(bpy.data.actions)
    arm, meshes = load(path)
    if not meshes:
        raise Problem("keine Meshes")
    arm.animation_data_clear()
    for action in [a for a in bpy.data.actions if a not in known]:
        bpy.data.actions.remove(action)
    for bone in arm.pose.bones:
        bone.matrix_basis.identity()
        bone.rotation_mode = "QUATERNION"
    worlds = [(m, m.matrix_world.copy()) for m in meshes]
    arm.data.transform(TURN @ arm.matrix_world)
    arm.matrix_world.identity()
    for mesh, world in worlds:
        mesh.data = mesh.data.copy()
        mesh.data.transform(TURN @ world)
        mesh.matrix_parent_inverse.identity()
        mesh.matrix_basis.identity()
    for block in (arm, arm.data, *arm.data.bones, *arm.pose.bones):
        for key in list(block.keys()):
            del block[key]
    bpy.context.view_layer.update()
    need_bones(arm, ["Root", *BONES])
    if arm.data.bones["UpperLeg.L"].head_local.x >= arm.data.bones["UpperLeg.R"].head_local.x:
        raise Problem("blickt nicht nach −Z")
    return arm, meshes


def rest_difference(arm, reference):
    """Größte Abweichung der Ruhepose: (Knochen, Meter, Grad), None bei Gleichheit."""
    bones = {b.name: (b.parent.name if b.parent else None, b.matrix_local.copy()) for b in arm.data.bones}
    if bones.keys() != reference.keys():
        raise Problem(f"andere Knochen als das erste Outfit: {', '.join(sorted(bones.keys() ^ reference.keys()))}")
    worst = None
    for name, (parent, matrix) in bones.items():
        parent_ref, matrix_ref = reference[name]
        if parent != parent_ref:
            raise Problem(f"{name} hängt an {parent} statt an {parent_ref}")
        shift = (matrix.translation - matrix_ref.translation).length
        turn = math.degrees(matrix.to_quaternion().rotation_difference(matrix_ref.to_quaternion()).angle)
        turn = min(turn, 360 - turn)
        if (shift > 0.001 or turn > 0.5) and (worst is None or shift > worst[1]):
            worst = (name, shift, turn)
    return worst


# --- Übertragen -------------------------------------------------------------


def direction(arm, bone):
    b = arm.data.bones[bone]
    return (b.tail_local - b.head_local).normalized()


def retarget(arm, clips, dirs):
    """Legt die Clips als Actions für dieses Skelett an, liefert die Beinlänge."""
    arm.animation_data_create()
    bones, pose = arm.data.bones, arm.pose.bones
    rest = {b.name: b.matrix_local.copy() for b in bones}
    hip = (bones["UpperLeg.L"].head_local + bones["UpperLeg.R"].head_local) / 2
    leg_length = hip.z - bones["LowerLeg.L"].tail_local.z
    base = {}
    for t, s in BONES.items():
        q = rest[t].to_quaternion()
        if t.split(".")[0] in ALIGN:
            q = direction(arm, t).rotation_difference(dirs[s]) @ q
        base[t] = q

    for clip, frames in clips.items():
        action = bpy.data.actions.new(clip)
        action.use_fake_user = True
        arm.animation_data.action = action
        last = {}
        for f, (rot, shift) in enumerate(frames):
            world = {"Root": rest["Root"]}
            goal = hip + shift * leg_length
            for t, s in BONES.items():
                parent = bones[t].parent.name
                local = rest[parent].inverted() @ rest[t]
                q = rot[s] @ base[t]
                side = t[-2:]
                if t == "Body":
                    # So legen, dass die Hüftmitte dort landet, wo sie soll.
                    turn = q @ rest[t].to_quaternion().inverted()
                    head = goal - turn @ (hip - rest[t].translation)
                elif t.startswith("Foot"):
                    leg = "LowerLeg" + side
                    knee = world[leg]
                    turn = knee.to_quaternion() @ base[leg].inverted()
                    shin = turn @ (dirs[BONES[leg]] * bones[leg].length)
                    offset = rest[t].translation - bones[leg].tail_local
                    head = knee.translation + shin + rot[s] @ offset
                else:
                    head = (world[parent] @ local).translation
                world[t] = Matrix.LocRotScale(head, q, Vector((1, 1, 1)))
                loc, r, _ = (local.inverted() @ world[parent].inverted() @ world[t]).decompose()
                if t in last and last[t].dot(r) < 0:
                    r.negate()
                last[t] = r
                pose[t].rotation_quaternion = r
                pose[t].keyframe_insert("rotation_quaternion", frame=f)
                if t == "Body" or t.startswith("Foot"):
                    pose[t].location = loc
                    pose[t].keyframe_insert("location", frame=f)
    relax(arm)
    return leg_length


# --- Teile ------------------------------------------------------------------


def split(obj):
    """Zerlegt ein Teil in zusammenhängende Stücke: je Stück seine Punkte im Mesh und die
    Angaben für plan.sort_out. Punkte am selben Ort gelten als verbunden, denn glTF trennt
    sie an Kanten und Materialien."""
    mesh = obj.data
    tree = KDTree(len(mesh.vertices))
    for v in mesh.vertices:
        tree.insert(v.co, v.index)
    tree.balance()
    above = list(range(len(mesh.vertices)))

    def top(i):
        while above[i] != i:
            above[i] = above[above[i]]
            i = above[i]
        return i

    spots = set()  # je Ort ein Punkt
    for v in mesh.vertices:
        same = [i for _, i, _ in tree.find_range(v.co, 1e-4)]
        if min(same) == v.index:
            spots.add(v.index)
        for i in same:
            above[top(i)] = top(v.index)
    for edge in mesh.edges:
        a, b = edge.vertices
        above[top(a)] = top(b)

    groups, faces = {}, {}
    for v in mesh.vertices:
        groups.setdefault(top(v.index), []).append(v.index)
    for poly in mesh.polygons:
        faces.setdefault(top(poly.vertices[0]), set()).add(poly.material_index)
    out = []
    for key, members in groups.items():
        own = [mesh.vertices[i] for i in members if i in spots]
        bones, held = {}, 1.0
        for v in own:
            total = sum(g.weight for g in v.groups)
            most = max(v.groups, key=lambda g: g.weight, default=None)
            bone = obj.vertex_groups[most.group].name if total > 0 else "ohne Knochen"
            bones[bone] = bones.get(bone, 0) + 1
            held = min(held, most.weight / total if total > 0 else 0.0)
        used = [mesh.materials[i] for i in sorted(faces.get(key, ())) if i < len(mesh.materials)]
        names = tuple(plain(m.name) for m in used if m)
        center = sum((v.co for v in own), Vector()) / len(own)
        out.append((members, plan.Piece(plain(obj.name), plain(mesh.name), names, len(own), tuple(center), bones, held)))
    return out


def plain(name):
    """Ein Name ohne die Nummer, die Blender an doppelte hängt."""
    return re.sub(r"\.\d{3}$", "", name)


def cut(obj, points):
    """Nimmt Punkte aus dem Mesh und danach die Materialien ohne Flächen, damit deren Farbe
    nicht in die Palette kommt."""
    mesh = obj.data
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.verts.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[bm.verts[i] for i in points], context="VERTS")
    bm.to_mesh(mesh)
    bm.free()
    index = np.empty(len(mesh.polygons), dtype=np.int32)
    mesh.polygons.foreach_get("material_index", index)
    used, index = np.unique(index, return_inverse=True)
    materials = [mesh.materials[i] for i in used]
    mesh.materials.clear()
    for material in materials:
        mesh.materials.append(material)
    mesh.polygons.foreach_set("material_index", index.astype(np.int32))


def tally(pieces):
    """Punkte, Knochen und Materialien einiger Stücke als Text."""
    bones = {}
    for piece in pieces:
        for bone, count in piece.bones.items():
            bones[bone] = bones.get(bone, 0) + count
    first = sorted(bones, key=lambda b: (-bones[b], b))
    names = ", ".join(first[:3]) + (f" und {len(first) - 3} weitere" if len(first) > 3 else "")
    materials = ", ".join(dict.fromkeys(m for p in pieces for m in p.materials)) or "keins"
    return f"{sum(p.points for p in pieces)} Punkte, Knochen {names}, Material {materials}"


def undress(meshes, where, report):
    """Nimmt Waffen und anderes Gerät aus der Hand und schreibt in den Bericht, was die
    Figur trägt und was wegfällt. Liefert die Teile, von denen etwas bleibt."""
    parts = [(obj, split(obj)) for obj in sorted(meshes, key=lambda o: o.name)]
    verdicts = iter(plan.sort_out([piece for _, pieces in parts for _, piece in pieces]))
    kept, taken, gone = [], [], {}
    for obj, pieces in parts:
        stay, away = [], []
        for members, piece in pieces:
            drop, doubt = next(verdicts)
            if doubt:
                report.hint(where, f"{piece.part} ({tally([piece])}): {doubt}, wird gebaut")
            if drop:
                away += members
                gone.setdefault((piece.part, piece.bone, drop), []).append(piece)
            else:
                stay.append(piece)
        if stay:
            kept.append(obj)
            taken.append(f"{stay[0].part} ({tally(stay)})")
            if away:
                cut(obj, away)
        else:
            bpy.data.objects.remove(obj, do_unlink=True)
    report.add(f"  Teile: {'; '.join(taken) or 'keine'}")
    for (part, _, reason), pieces in gone.items():
        report.add(f"  weggelassen: {part} ({tally(pieces)}): {reason}")
    if not kept:
        raise Problem("kein Teil bleibt übrig")
    return kept


# --- Farben und Stufen ------------------------------------------------------


MATH = {"MULTIPLY": lambda a, b: a * b, "SUBTRACT": lambda a, b: a - b, "LESS_THAN": lambda a, b: float(a < b)}


def value(socket, white):
    """Der feste Wert eines Eingangs, None bei einer Textur.

    Hat ein Teil Vertexfarben, hängt der Import sie vor Farbe und Deckkraft und
    rechnet den Wert des Materials mit einem eigenen Knoten hinein. Sind sie
    überall weiß (`white`), zählen sie als 1.
    """
    if not socket.is_linked:
        fixed = socket.default_value
        return fixed if isinstance(fixed, float) else np.array(fixed[:3])
    node = socket.links[0].from_node
    # Ab Blender 5.3 liest der Import die Vertexfarben über „Attribute“.
    if node.type in ("VERTEX_COLOR", "ATTRIBUTE") and white:
        return 1.0
    if node.type == "MIX" and node.data_type == "RGBA" and node.blend_type == "MULTIPLY":
        parts, combine = [s for s in node.inputs if s.enabled and s.type == "RGBA"], MATH["MULTIPLY"]
    elif node.type == "MATH" and node.operation in MATH:
        parts, combine = node.inputs[:2], MATH[node.operation]
    else:
        return None
    a, b = (value(part, white) for part in parts)
    return None if a is None or b is None else combine(a, b)


def surface(material, white):
    """Farbe, Aussehen (Rauheit, Metall, Deckkraft, Leuchten) und ob nur die
    Vorderseite zählt, für ein einfarbiges Material."""
    if material is None:
        raise Problem("Flächen ohne Material")
    shaders = [n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"] if material.node_tree else []
    if len(shaders) != 1:
        raise Problem(f"Material {material.name} ist nicht lesbar")
    inputs = shaders[0].inputs
    names = ("Base Color", "Roughness", "Metallic", "Alpha", "Emission Strength", "Emission Color")
    values = [value(inputs[k], white) for k in names]
    linked = [f"{k}: {inputs[k].links[0].from_node.type}" for k, v in zip(names, values) if v is None]
    if linked:
        raise Problem(f"Material {material.name} hat eine Textur statt einer Farbe ({', '.join(linked)})")
    color, *look, strength, glow = values
    color = tuple(round(float(c), 5) for c in np.broadcast_to(color, 3))
    look = tuple(round(float(v), 3) for v in (*look, strength * np.max(glow)))
    return color, look, material.use_backface_culling


def white_colors(obj):
    """Hat das Teil Vertexfarben, die nichts ändern? Andere wären mit der Farbe
    des Materials zu verrechnen, das kann der Bau nicht."""
    layers = obj.data.color_attributes
    if not layers:
        return False
    # Für das Material zählt nur die erste Schicht (COLOR_0).
    values = np.empty(len(layers[0].data) * 4, dtype=np.float32)
    layers[0].data.foreach_get("color", values)
    if np.abs(values - 1).max(initial=0) > 1e-3:
        raise Problem(f"{obj.name} hat eigene Vertexfarben, die nicht weiß sind")
    return True


def merge(meshes, where, report):
    """Fasst die Teile zu einem Mesh zusammen. Der Materialindex jeder Fläche
    zeigt danach in die Palette. Liefert Mesh, Palette, die Rauheit der größten
    Fläche und ob nur Vorderseiten zu sehen sind."""
    palette, looks, area, front_only = [], {}, {}, True
    for obj in sorted(meshes, key=lambda o: o.name):
        mesh = obj.data
        white = white_colors(obj)
        if white:
            report.hint(where, f"{obj.name} hat weiße Vertexfarben, es gilt die Farbe des Materials")
        for layer in list(mesh.uv_layers):
            mesh.uv_layers.remove(layer)
        for layer in list(mesh.color_attributes):
            mesh.color_attributes.remove(layer)
        slots = []
        for index in range(max(1, len(mesh.materials))):
            material = mesh.materials[index] if mesh.materials else None
            color, look, one_sided = surface(material, white)
            front_only = front_only and one_sided
            name = plain(material.name)
            looks.setdefault(look, []).append(name)
            if color not in [c for _, c in palette]:
                palette.append((name, color))
            slots.append(([c for _, c in palette].index(color), look[0]))
        for poly in mesh.polygons:
            entry, roughness = slots[poly.material_index]
            area[roughness] = area.get(roughness, 0.0) + poly.area
            poly.material_index = entry
    if len(looks) > 1 or any(metal > 0 or alpha < 1 or glow > 0 for _, metal, alpha, glow in looks):
        parts = "; ".join(
            f"Rauheit {number(r)}, Metall {number(m)}, Deckkraft {number(a)}, Leuchten {number(g)}: {', '.join(sorted(set(names)))}"
            for (r, m, a, g), names in sorted(looks.items())
        )
        report.hint(
            where,
            f"Materialien haben mehr als eine Farbe, gebaut wird deckend, ohne Metall und Leuchten und mit einer Rauheit ({parts})",
        )

    # Der Materialindex bleibt nur gültig, wenn alle Teile dieselben Fächer haben.
    fills = [bpy.data.materials.new(f"palette_{i}") for i in range(len(palette))]
    for obj in meshes:
        index = np.empty(len(obj.data.polygons), dtype=np.int32)
        obj.data.polygons.foreach_get("material_index", index)
        obj.data.materials.clear()
        for fill in fills:
            obj.data.materials.append(fill)
        obj.data.polygons.foreach_set("material_index", index)
    body = sorted(meshes, key=lambda o: o.name)[0]
    bpy.ops.object.select_all(action="DESELECT")
    for obj in meshes:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = body
    bpy.ops.object.join()
    body.name = body.data.name = "lod0"
    return body, palette, max(area, key=area.get), front_only


def triangles(mesh):
    mesh.calc_loop_triangles()
    return len(mesh.loop_triangles)


def reduced(body, name, target):
    """Kopie mit höchstens `target` Dreiecken am selben Skelett."""
    obj = body.copy()
    obj.data = body.data.copy()
    bpy.context.scene.collection.objects.link(obj)
    mesh = obj.data
    if "custom_normal" in mesh.attributes:
        mesh.attributes.remove(mesh.attributes["custom_normal"])
    # Der Import trennt Punkte an jeder Kante mit zwei Normalen. Ohne
    # Verschweißen risse das Netz dort auf.
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-4)
    bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(mesh)
    bm.free()
    count = triangles(mesh)
    if count > target:
        armature = next(m for m in obj.modifiers if m.type == "ARMATURE")
        armature.show_viewport = False
        decimate = obj.modifiers.new("reduce", "DECIMATE")
        decimate.use_collapse_triangulate = True
        decimate.ratio = target / count
        deps = bpy.context.evaluated_depsgraph_get()
        obj.data = bpy.data.meshes.new_from_object(obj.evaluated_get(deps), preserve_all_data_layers=True, depsgraph=deps)
        obj.modifiers.remove(decimate)
        armature.show_viewport = True
    obj.name = obj.data.name = name
    obj.data.polygons.foreach_set("use_smooth", [True] * len(obj.data.polygons))
    return obj


def clean_weights(obj):
    """Höchstens vier Knochen je Punkt, Summe 1."""
    if any(not any(g.weight > 0 for g in v.groups) for v in obj.data.vertices):
        raise Problem("Punkte ohne Knochen")
    with bpy.context.temp_override(object=obj, active_object=obj, selected_objects=[obj]):
        bpy.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
        bpy.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)


def paint(obj, palette, material):
    """Schreibt die Palettenfarbe jeder Fläche als Vertexfarbe."""
    mesh = obj.data
    index = np.empty(len(mesh.polygons), dtype=np.int32)
    mesh.polygons.foreach_get("material_index", index)
    loops = np.empty(len(mesh.polygons), dtype=np.int32)
    mesh.polygons.foreach_get("loop_total", loops)
    rgba = np.array([(*color, 1.0) for _, color in palette], dtype=np.float32)
    layer = mesh.color_attributes.new("Color", "FLOAT_COLOR", "CORNER")
    layer.data.foreach_set("color", rgba[np.repeat(index, loops)].ravel())
    mesh.color_attributes.active_color = layer
    mesh.polygons.foreach_set("material_index", np.zeros(len(index), dtype=np.int32))
    mesh.materials.clear()
    mesh.materials.append(material)


# --- Messen -----------------------------------------------------------------


def points(obj):
    """Alle Punkte der verformten Figur im Raum."""
    mesh = obj.evaluated_get(bpy.context.evaluated_depsgraph_get()).data
    out = np.empty(len(mesh.vertices) * 3, dtype=np.float32)
    mesh.vertices.foreach_get("co", out)
    return out.reshape(-1, 3)


def play(arm, obj, clip):
    """Punkte der Figur in jedem Bild des Clips."""
    action = bpy.data.actions[clip]
    arm.animation_data_create()
    arm.animation_data.action = action
    arm.animation_data.action_slot = action.slots[0]
    out = []
    for frame in range(round(action.frame_range[1]) + 1):
        bpy.context.scene.frame_set(frame)
        out.append(points(obj))
    return np.array(out)


def relax(arm):
    arm.animation_data_clear()
    for bone in arm.pose.bones:
        bone.matrix_basis.identity()
    bpy.context.view_layer.update()


def points_at(obj, *bones):
    """Punkte, die vor allem an einem dieser Knochen hängen."""
    groups = {obj.vertex_groups[b].index for b in bones if b in obj.vertex_groups}
    return [
        v.index
        for v in obj.data.vertices
        if v.groups and max(v.groups, key=lambda g: g.weight).group in groups
    ]


def stride(obj, track):
    """Weg je Zyklus in Metern: Der Fuß am Boden zieht so schnell nach hinten,
    wie die Figur gehen müsste, damit er nicht rutscht."""
    steps = []
    for side in ("L", "R"):
        feet = track[:, points_at(obj, f"Foot.{side}")]
        lows = feet[:, :, 2].min(axis=1)
        # Echte Füße rollen ab und sinken dabei bis 3 cm ein: Am Boden ist, wer
        # höchstens so weit über dem tiefsten Bild liegt. Gemessen wird dort,
        # wo der Fuß in diesem Bild aufliegt.
        down = lows < lows.min() + 0.03
        for f in np.flatnonzero(down[:-1] & down[1:]):
            now, then = feet[f], feet[f + 1]
            touching = (now[:, 2] < lows[f] + 0.01) & (then[:, 2] < lows[f + 1] + 0.01)
            if touching.any():
                # Blick nach +Y in Blender, −Z im glTF.
                steps.append(np.median(now[touching, 1] - then[touching, 1]))
    if not steps:
        raise Problem("kein Fuß am Boden, Schrittlänge nicht messbar")
    return float(np.median(steps)) * (len(track) - 1)


# --- Ablauf -----------------------------------------------------------------


def export(objects, path, extras, animations):
    scene = bpy.context.scene
    for key in list(scene.keys()):
        del scene[key]
    for key, value in extras.items():
        scene[key] = value
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objects:
        obj.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=str(path),
        export_format="GLB",
        use_selection=True,
        export_extras=True,
        export_texcoords=False,
        export_vertex_color="ACTIVE",
        export_all_vertex_colors=False,
        export_animations=animations,
        export_animation_mode="ACTIONS",
        export_force_sampling=True,
    )


def discard(objects):
    for obj in objects:
        bpy.data.objects.remove(obj, do_unlink=True)
    for blocks in (bpy.data.meshes, bpy.data.armatures, bpy.data.materials):
        for block in [b for b in blocks if not b.users]:
            blocks.remove(block)


def number(value, digits=3):
    # Plus null macht aus −0,0 eine 0,0.
    return f"{round(float(value), digits) + 0.0:.{digits}f}".replace(".", ",")


def build_figure(name, arm, meshes, clips, leg_factor, first, out_dir, report):
    where = name
    for mesh in meshes:
        unknown = [g.name for g in mesh.vertex_groups if g.name not in arm.data.bones]
        if unknown:
            raise Problem(f"Gewichte für unbekannte Knochen: {', '.join(unknown)}")
    meshes = undress(meshes, where, report)
    body, palette, roughness, front_only = merge(meshes, where, report)
    clean_weights(body)

    low = points(body)[:, 2].min()
    report.add(f"  Ruhepose: tiefster Punkt {number(low * 100, 1)} cm")
    strides = {}
    for clip in clips:
        track = play(arm, body, clip)
        lows, knees = track[:, :, 2].min(axis=1), []
        line = (
            f"  {clip}: {len(track)} Bilder, tiefster Punkt "
            f"{number(lows.min() * 100, 1)} bis {number(lows.max() * 100, 1)} cm"
        )
        if "knee" in plan.ALL_CLIPS[clip]:
            legs = points_at(body, *(f"{b}.{s}" for b in ("UpperLeg", "LowerLeg") for s in "LR"))
            if not legs:
                raise Problem("keine Punkte an den Beinen")
            knees = [float(v) for v in track[:, legs, 2].min(axis=1)]
            line += f", Knie {number(min(knees) * 100, 1)} bis {number(max(knees) * 100, 1)} cm"
        report.add(line)
        for text in plan.sole_problems(clip, [float(v) for v in lows], knees):
            # Ohne diese Clips gibt es keine Figuren, die übrigen sind Zugabe.
            (report.problem if clip in plan.CLIPS else report.hint)(where, text)
        if first and clip in plan.SEAMLESS:
            seam = float(np.linalg.norm(track[-1] - track[0], axis=1).max())
            if seam > plan.MAX_SEAM:
                report.hint(where, f"{clip}: Ende und Anfang liegen {number(seam * 100, 1)} cm auseinander, die Figur ruckt bei jeder Wiederholung")
        if clip in plan.STRIDE_CLIPS:
            try:
                strides[clip] = stride(body, track)
            except Problem as problem:  # Die übrigen Clips sollen trotzdem gemessen werden.
                report.problem(where, f"{clip}: {problem}")
    relax(arm)

    material = bpy.data.materials.new("figure")
    material.use_nodes = True
    shader = next(n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Base Color"].default_value = (1, 1, 1, 1)
    shader.inputs["Roughness"].default_value = roughness
    # Dünne Teile wie Haare oder Säume brauchen oft beide Seiten: Eine einzige
    # zweiseitige Fläche im Paket macht deshalb die ganze Figur zweiseitig.
    material.use_backface_culling = front_only
    levels = [body]
    for level, target in plan.LEVELS.items():
        if target is not None:
            levels.append(reduced(body, level, target))
            levels[-1].data.set_sharp_from_angle(angle=math.radians(40))
    shadow = reduced(body, plan.SHADOW, plan.SHADOW_TRIANGLES)
    shadow.data.materials.clear()
    for obj in levels[1:] + [shadow]:
        clean_weights(obj)
        gap = points(obj)[:, 2].min() - low
        if abs(gap) > 0.01:
            report.hint(where, f"Stufe {obj.name}: Sohle {number(gap * 100, 1)} cm neben der vollen Stufe")
    for obj in levels:
        paint(obj, palette, material)

    arm.name = plan.SKELETON
    extras = {
        "name": name,
        "leg_factor": round(leg_factor, 4),
        "palette": [{"name": n, "color": list(c)} for n, c in palette],
    }
    path = out_dir / f"{name}.glb"
    export([arm, *levels, shadow], path, extras, animations=False)
    checked = glb.check_figure(path)
    sizes = checked["sizes"]
    counts = " / ".join(str(sizes[k]["triangles"]) for k in plan.LEVELS)
    colors = " / ".join(str(sizes[k]["colors"]) for k in plan.LEVELS)
    report.add(f"  Dreiecke {counts}, Schatten {sizes[plan.SHADOW]['triangles']}")
    report.add(f"  Punkte {' / '.join(str(sizes[k]['vertices']) for k in plan.LEVELS)}, Schatten {sizes[plan.SHADOW]['vertices']}")
    report.add(f"  Farben {colors}: {', '.join(n for n, _ in palette)}; Rauheit {number(roughness)}, {'einseitig' if front_only else 'zweiseitig'}")
    report.add(f"  Knochen {len(checked['joints'])}")
    for key, target in [*plan.LEVELS.items(), (plan.SHADOW, plan.SHADOW_TRIANGLES)]:
        if target and sizes[key]["triangles"] > target * 1.1:
            report.hint(where, f"Stufe {key} hat {sizes[key]['triangles']} Dreiecke, gewollt {target}")
    return checked["joints"], strides, [*levels, shadow]


def build_clips(sex, arm, clips, leg_factor, strides, out_dir, report):
    lengths = {}
    for clip in clips:
        seconds = round(bpy.data.actions[clip].frame_range[1]) / FPS
        lengths[clip] = round(seconds, 4)
        line = f"  {clip}: {number(seconds)} s"
        if clip in strides:
            stride_m = strides[clip]
            line += f", Schrittlänge {number(stride_m)} m, also {number(stride_m / seconds)} m/s"
            want = plan.STRIDE_CLIPS[clip] * leg_factor
            line += f" (nach Notiz 0054 {number(want)} m)"
            if abs(stride_m - want) > 0.05 * want:
                report.hint(f"{sex}_clips", f"{clip}: Schrittlänge weicht über 5 % von Notiz 0054 ab, Messung prüfen")
        report.add(line)
    # Ohne aktive Action exportiert Blender keine einzige.
    arm.animation_data_create()
    arm.animation_data.action = bpy.data.actions[clips[0]]
    arm.animation_data.action_slot = arm.animation_data.action.slots[0]
    extras = {
        "leg_factor": round(leg_factor, 4),
        "stride_m": {clip: round(value, 4) for clip, value in strides.items()},
        "clip_s": lengths,
    }
    path = out_dir / f"{sex}_clips.glb"
    export([arm], path, extras, animations=True)
    return glb.check_clips(path, clips)["joints"]


def build_sex(sex, folder, clips, dirs, source_leg, out_dir, report):
    clear()
    outfits = plan.OUTFITS[sex]
    reference, leg_factor = None, 1.0
    for outfit, wanted in outfits.items():
        name = f"{sex}_{outfit}"
        kept = set(bpy.data.objects)
        try:
            path = plan.find_outfit(folder, wanted, outfits.values())
            report.add(f"\n{name} ({path.relative_to(folder)})")
            arm, meshes = load_figure(path)
            if reference is None:
                leg = retarget(arm, clips, dirs)
                leg_factor = leg / source_leg
                reference = {b.name: (b.parent.name if b.parent else None, b.matrix_local.copy()) for b in arm.data.bones}
                report.add(f"  Beinlänge {number(leg)} m, Faktor {number(leg_factor)}")
                first = True
            else:
                first = False
                worst = rest_difference(arm, reference)
                if worst:
                    bone, shift, turn = worst
                    report.problem(
                        name,
                        f"andere Ruhepose als das erste Outfit, am meisten bei {bone}: "
                        f"{number(shift * 100, 1)} cm, {number(turn, 1)}°",
                    )
            joints, strides, parts = build_figure(name, arm, meshes, list(clips), leg_factor, first, out_dir, report)
            if first:
                report.add(f"\n{sex}_clips, gemessen an {name}")
                discard(parts)
                arm.name = plan.SKELETON
                if build_clips(sex, arm, list(clips), leg_factor, strides, out_dir, report) != joints:
                    raise Problem("Clips und Figuren haben nicht dieselben Knochen")
        except Problem as problem:
            report.problem(name, str(problem))
        except Exception as error:  # Eine kaputte Figur soll den Bericht der anderen nicht kosten.
            traceback.print_exc()
            report.problem(name, f"{type(error).__name__}: {' '.join(str(error).split())}")
        discard([o for o in bpy.data.objects if o not in kept])


def main():
    out_dir, clips_1, clips_2, men, women = map(Path, sys.argv[sys.argv.index("--") + 1 :])
    report = Report()
    report.add(f"Blender {bpy.app.version_string}")
    try:
        paths = [plan.find_file(f, n) for f, n in zip((clips_1, clips_2), plan.LIBRARIES)]
        sampled = sample_clips(paths, report)
    except Problem as problem:
        report.problem("Clips", str(problem))
    else:
        build_sex("man", men, *sampled, out_dir, report)
        build_sex("woman", women, *sampled, out_dir, report)
    (out_dir / "masse.txt").write_text(report.text(), encoding="utf-8")
    sys.exit(1 if report.problems else 0)


main()
