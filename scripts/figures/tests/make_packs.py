"""Erzeugt vier ZIPs mit einer Kunstfigur, benannt und geordnet wie die
Quaternius-Pakete. Braucht das Python-Paket bpy.

Aufruf: python make_packs.py <ordner> [fehler …]

Die Knochennamen stammen aus der Abbildung in build.py. Die Figur ist
absichtlich unsymmetrisch (langer linker Arm, Zehen nach vorn, roter linker
Schuh), damit vertauschte Seiten und Vorzeichen auffallen. Jeder `fehler` baut
genau einen Mangel ein, siehe FAULTS.
"""

import json
import math
import sys
import zipfile
from pathlib import Path

import bpy
from mathutils import Matrix, Vector

FAULTS = (
    "sohle",  # man_worker hat 2 cm dickere Sohlen
    "knochen",  # man_suit fehlt ein Daumenglied
    "textur",  # woman_punk hat ein Material mit Textur
    "ruhepose",  # woman_suit hat andere Beine
    "gewichte",  # man_farmer trägt ein Hemd ohne Knochen
    "clip",  # Sitting_Exit fehlt in der Bibliothek
    "blick",  # man_casual_2 blickt nach hinten
    "outfit",  # Formal.gltf fehlt
    "kaputt",  # man_punk ist keine glTF-Datei
    "rauheit",  # woman_worker hat ein glänzendes Material (nur ein Hinweis)
)

FPS = 30
# Quelle: Hüfte 0,9 m, Ober- und Unterschenkel je 0,42 m, Knöchel bei 0,08 m
# (leicht gebeugt, damit die Beine beim Gehen reichen).
THIGH = SHIN = 0.42
ANKLE = 0.08
HIP = ANKLE + THIGH + SHIN
# Mann und Frau haben längere Beine als die Bibliothek.
FACTORS = {"man": 1.05, "woman": 1.15}

# Clip -> (Bilder, Schrittlänge, Anteil am Boden, Höhe der Flugphase)
MOVES = {"Walk_Loop": (40, 1.30, 0.6, 0.0), "Jog_Fwd_Loop": (20, 3.0, 0.3, 0.06)}
STILL = {"Idle_Loop": 30, "Sitting_Enter": 39, "Sitting_Idle_Loop": 30, "Sitting_Exit": 31, "LayToIdle": 20}
SEAT_DROP = 0.4


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = FPS


def bones(scale):
    """Knochen der Bibliothek: Name -> (Eltern, Anfang, Ende). Blick nach −Y."""
    out = {
        "root": (None, (0, 0, 0), (0, 0, 0.1)),
        "pelvis": ("root", (0, 0, HIP), (0, 0, HIP + 0.1)),
        "spine_01": ("pelvis", (0, 0, HIP + 0.1), (0, 0, HIP + 0.2)),
        "spine_02": ("spine_01", (0, 0, HIP + 0.2), (0, 0, HIP + 0.3)),
        "spine_03": ("spine_02", (0, 0, HIP + 0.3), (0, 0, HIP + 0.45)),
        "neck_01": ("spine_03", (0, 0, HIP + 0.45), (0, 0, HIP + 0.55)),
        "Head": ("neck_01", (0, 0, HIP + 0.55), (0, 0, HIP + 0.75)),
    }
    for s, x in (("l", 1), ("r", -1)):
        z = HIP + 0.42
        out |= {
            f"clavicle_{s}": ("spine_03", (0.03 * x, 0, z), (0.15 * x, 0, z)),
            f"upperarm_{s}": (f"clavicle_{s}", (0.15 * x, 0, z), (0.40 * x, 0, z)),
            f"lowerarm_{s}": (f"upperarm_{s}", (0.40 * x, 0, z), (0.65 * x, 0, z)),
            f"hand_{s}": (f"lowerarm_{s}", (0.65 * x, 0, z), (0.73 * x, 0, z)),
            f"thigh_{s}": ("pelvis", (0.1 * x, 0, HIP), (0.1 * x, 0, HIP - THIGH)),
            f"calf_{s}": (f"thigh_{s}", (0.1 * x, 0, HIP - THIGH), (0.1 * x, 0, ANKLE)),
            f"foot_{s}": (f"calf_{s}", (0.1 * x, 0, ANKLE), (0.1 * x, -0.15, 0.02)),
        }
        for i, finger in enumerate(("index", "middle", "ring", "pinky")):
            y, parent = 0.03 - 0.02 * i, f"hand_{s}"
            for k in (1, 2, 3):
                a = 0.73 + 0.03 * (k - 1)
                out[f"{finger}_0{k}_{s}"] = (parent, (a * x, y, z), ((a + 0.03) * x, y, z))
                parent = f"{finger}_0{k}_{s}"
        parent = f"hand_{s}"
        for k in (1, 2, 3):
            a = 0.67 + 0.03 * (k - 1)
            out[f"thumb_0{k}_{s}"] = (parent, (a * x, -0.05, z), ((a + 0.03) * x, -0.05, z))
            parent = f"thumb_0{k}_{s}"
    return {n: (p, Vector(a) * scale, Vector(b) * scale) for n, (p, a, b) in out.items()}


def figure_bones(scale, longer_shin=0.0):
    """Dieselben Knochen mit den Namen der Figuren; die Füße hängen am Root."""
    lib = bones(scale)
    names = {"pelvis": "Hips", "spine_01": "Abdomen", "spine_02": "Torso", "spine_03": "Chest", "neck_01": "Neck", "Head": "Head"}
    for s, side in (("l", "L"), ("r", "R")):
        names |= {f"{a}_{s}": f"{b}.{side}" for a, b in (
            ("clavicle", "Shoulder"), ("upperarm", "UpperArm"), ("lowerarm", "LowerArm"), ("hand", "Wrist"),
            ("thigh", "UpperLeg"), ("calf", "LowerLeg"), ("foot", "Foot"))}
        for finger in ("index", "middle", "ring", "pinky"):
            names |= {f"{finger}_0{k}_{s}": f"{finger.title()}{k + 1}.{side}" for k in (1, 2, 3)}
        names |= {f"thumb_0{k}_{s}": f"Thumb{k}.{side}" for k in (1, 2, 3)}
    out = {"Root": (None, Vector((0, 0, 0)), Vector((0, 0, 0.1)))}
    out["Body"] = ("Root", *lib["pelvis"][1:])
    for old, new in names.items():
        parent, head, tail = lib[old]
        out[new] = (names.get(parent, "Root"), head, tail)
    out["Hips"] = ("Body", *out["Hips"][1:])
    for side in ("L", "R"):
        out[f"Foot.{side}"] = ("Root", *out[f"Foot.{side}"][1:])
        wrist = out[f"Wrist.{side}"]
        for finger in ("Index", "Middle", "Ring", "Pinky"):
            _, head, tail = out[f"{finger}2.{side}"]
            out[f"{finger}1.{side}"] = (f"Wrist.{side}", wrist[1] + Vector((0, head.y, 0)), head)
            out[f"{finger}2.{side}"] = (f"{finger}1.{side}", head, tail)
    if longer_shin:
        parent, head, tail = out["LowerLeg.L"]
        out["LowerLeg.L"] = (parent, head + Vector((0, 0, longer_shin)), tail)
    # Ein Knochen, den die Abbildung nicht kennt, wie in den echten Paketen.
    out["Extra"] = ("Head", out["Head"][2], out["Head"][2] + Vector((0, 0, 0.05)))
    return out


def armature(name, table):
    arm = bpy.data.objects.new(name, bpy.data.armatures.new(name))
    bpy.context.scene.collection.objects.link(arm)
    bpy.context.view_layer.objects.active = arm
    bpy.ops.object.mode_set(mode="EDIT")
    edit = arm.data.edit_bones
    for bone, (_, head, tail) in table.items():
        edit.new(bone).head, edit[bone].tail = head, tail
    for bone, (parent, _, _) in table.items():
        if parent:
            edit[bone].parent = edit[parent]
    bpy.ops.object.mode_set(mode="OBJECT")
    return arm


def material(name, color, roughness=0.8, texture=False):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Base Color"].default_value = (*color, 1)
    shader.inputs["Roughness"].default_value = roughness
    if texture:
        node = mat.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = bpy.data.images.new("bild", 4, 4)
        node.image.pack()
        mat.node_tree.links.new(node.outputs["Color"], shader.inputs["Base Color"])
    return mat


def part(arm, name, blocks, mat, detail=1):
    """Ein Mesh aus Kugeln und Quadern: (Knochen, Mitte, halbe Größe, rund)."""
    import bmesh

    bm = bmesh.new()
    mark = bm.verts.layers.int.new("owner")
    for number, (_, center, half, round_) in enumerate(blocks):
        place = Matrix.Translation(center) @ Matrix.Diagonal((*half, 1))
        if round_:
            made = bmesh.ops.create_uvsphere(bm, u_segments=12 * detail, v_segments=8 * detail, radius=1, matrix=place)
        else:
            made = bmesh.ops.create_cube(bm, size=2, matrix=place)
        for vert in made["verts"]:
            vert[mark] = number
    owner = [blocks[v[mark]][0] for v in bm.verts]
    bm.verts.layers.int.remove(mark)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    mesh.materials.append(mat)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    for i, bone in enumerate(owner):
        group = obj.vertex_groups.get(bone) or obj.vertex_groups.new(name=bone)
        group.add([i], 1.0, "REPLACE")
    obj.parent = arm
    obj.modifiers.new("arm", "ARMATURE").object = arm
    return obj


def dress(arm, table, scale, faults, name):
    """Körper, Hose und zwei verschieden gefärbte Schuhe, Sohle genau bei 0."""
    def mid(bone):
        _, head, tail = table[bone]
        return (head + tail) / 2

    def limb(bone, thick):
        _, head, tail = table[bone]
        half = (tail - head) / 2
        return bone, (head + tail) / 2, tuple(max(abs(c), thick) for c in half), True

    skin = material("Skin", (0.8, 0.5, 0.35))
    shirt = material("Shirt", (0.1, 0.3, 0.6), texture=name == "woman_punk" and "textur" in faults)
    shine = 0.2 if name == "woman_worker" and "rauheit" in faults else 0.8
    trousers = material("Trousers", (0.05, 0.05, 0.08), roughness=shine)
    red, black = material("ShoeRed", (0.7, 0.02, 0.02)), material("ShoeBlack", (0.01, 0.01, 0.01))
    detail = 2
    part(arm, "Haut", [limb("Head", 0.1), *[limb(f"{b}.{s}", 0.04) for s in "LR" for b in ("LowerArm", "Wrist")]], skin, detail)
    chest = [limb("Chest", 0.16), limb("Torso", 0.15), limb("Abdomen", 0.14), *[limb(f"UpperArm.{s}", 0.05) for s in "LR"]]
    part(arm, "Hemd", chest, shirt, detail)
    part(arm, "Hose", [limb("Hips", 0.14), *[limb(f"{b}.{s}", 0.06) for s in "LR" for b in ("UpperLeg", "LowerLeg")]], trousers, detail)
    drop = 0.02 if name == "man_worker" and "sohle" in faults else 0.0
    for side, mat in (("L", red), ("R", black)):
        ankle = table[f"Foot.{side}"][1]
        top = ankle.z
        center = Vector((ankle.x, ankle.y - 0.05 * scale, (top - drop) / 2))
        part(arm, f"Schuh{side}", [(f"Foot.{side}", center, (0.05, 0.12 * scale, (top + drop) / 2), False)], mat)


def leg_pose(hip, ankle):
    """Zweigliedriges Bein in der Ebene: Kniepunkt vor der Linie Hüfte–Knöchel."""
    line = ankle - hip
    reach = min(line.length, THIGH + SHIN - 1e-6)
    bend = math.sqrt(max(THIGH**2 - (reach / 2) ** 2, 0))
    ahead = Vector((0, line.z, -line.y)).normalized()
    return hip + line / 2 + ahead * (bend if ahead.y < 0 else -bend)


def animate(arm, name):
    """Legt einen Clip an. Die Füße stehen am Boden exakt fest (in Bezug auf
    die gehende Figur ziehen sie mit gleichem Tempo nach hinten)."""
    action = bpy.data.actions.new(name)
    action.use_fake_user = True
    arm.animation_data_create()
    arm.animation_data.action = action
    rest = {b.name: b.matrix_local.copy() for b in arm.data.bones}
    moving = MOVES.get(name)
    count = moving[0] if moving else STILL[name]
    for f in range(count + 1):
        t = f / count
        drop, back = 0.03, 0.0
        feet = {s: Vector((rest[f"foot_{s}"].translation)) for s in "lr"}
        if moving:
            _, length, ground, air = moving
            for s, offset in (("l", 0.0), ("r", 0.5)):
                p = (t + offset) % 1.0
                reach = length * ground / 2
                if p <= ground:
                    feet[s].y += -reach + 2 * reach * p / ground
                else:
                    q = (p - ground) / (1 - ground)
                    feet[s].y += reach - 2 * reach * q
                    feet[s].z += (0.1 + air) * math.sin(math.pi * q)
            drop = 0.16 if name == "Walk_Loop" else 0.2
        elif name.startswith("Sitting"):
            share = {"Sitting_Enter": t, "Sitting_Idle_Loop": 1.0, "Sitting_Exit": 1 - t}[name]
            drop, back = 0.03 + (SEAT_DROP - 0.03) * share, 0.3 * share
        move = Vector((0.02 * math.sin(2 * math.pi * t) if moving else 0, back, -drop))
        turn = Matrix.Identity(4)
        if name == "LayToIdle":
            # Liegt auf dem Rücken und dreht sich in den Stand.
            turn = Matrix.Rotation(math.radians(-90 * (1 - t)), 4, "X")
        world = {}
        for bone in arm.data.bones:
            n = bone.name
            parent = world[bone.parent.name] @ rest[bone.parent.name].inverted() if bone.parent else Matrix.Identity(4)
            world[n] = parent @ rest[n]
            if n == "pelvis":
                world[n] = turn @ Matrix.Translation(move) @ rest[n]
            elif n == "upperarm_l":
                # Nur der linke Arm hängt herunter.
                at = world[n].translation.copy()
                world[n] = Matrix.Translation(at) @ Matrix.Rotation(math.radians(80), 4, "Y") @ Matrix.Translation(-at) @ world[n]
            elif name != "LayToIdle" and n[:-2] in ("thigh", "calf", "foot"):
                s = n[-1]
                hip = rest[f"thigh_{s}"].translation + move
                knee = leg_pose(hip, feet[s])
                start, end = {"thigh": (hip, knee), "calf": (knee, feet[s]), "foot": (feet[s], None)}[n[:-2]]
                turned = rest[n].to_quaternion()
                if end:
                    turned = Vector((0, 0, -1)).rotation_difference((end - start).normalized()) @ turned
                world[n] = Matrix.LocRotScale(start, turned, None)
            pose = arm.pose.bones[n]
            local = rest[n] if not bone.parent else rest[bone.parent.name].inverted() @ rest[n]
            above = world[bone.parent.name] if bone.parent else Matrix.Identity(4)
            pose.rotation_mode = "QUATERNION"
            pose.location, pose.rotation_quaternion, _ = (local.inverted() @ above.inverted() @ world[n]).decompose()
            pose.keyframe_insert("location", frame=f)
            pose.keyframe_insert("rotation_quaternion", frame=f)


def save(path, fmt):
    path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(filepath=str(path), export_format=fmt, export_animation_mode="ACTIONS")


def drop_weights(path):
    """Löst das Hemd vom Skelett. Blender selbst schreibt so etwas nicht, es
    ergänzt einen Hilfsknochen."""
    doc = json.loads(path.read_text())
    node = next(n for n in doc["nodes"] if n.get("name") == "Hemd")
    del node["skin"]
    for primitive in doc["meshes"][node["mesh"]]["primitives"]:
        del primitive["attributes"]["JOINTS_0"], primitive["attributes"]["WEIGHTS_0"]
    path.write_text(json.dumps(doc))


def pack(target, folder):
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as out:
        for path in sorted(folder.rglob("*")):
            out.write(path, path.relative_to(folder))


def main():
    out, *faults = sys.argv[1:]
    unknown = set(faults) - set(FAULTS)
    if unknown:
        sys.exit(f"Unbekannte Fehler: {unknown}")
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    work = out / "roh"

    halves = (["Idle_Loop", "Walk_Loop", "Jog_Fwd_Loop", "Sitting_Enter"], ["Sitting_Idle_Loop", "Sitting_Exit", "LayToIdle"])
    for number, names in enumerate(halves, 1):
        reset()
        table = bones(1.0)
        arm = armature("Armature", table)
        part(arm, "Mannequin", [("pelvis", Vector((0, 0, HIP)), (0.1, 0.1, 0.1), False)], material("M", (1, 1, 1)))
        for name in names:
            if not (name == "Sitting_Exit" and "clip" in faults):
                animate(arm, name)
        folder = work / f"ual{number}"
        save(folder / "Universal Animation Library" / "Unreal-Godot" / f"UAL{number}_Standard.glb", "GLB")
        title = "Universal Animation Library" + (" 2" if number == 2 else "")
        pack(out / f"{title}[Standard].zip", folder)

    packs = {
        # „Casual_Shirt“ prüft die Suche nach dem einzigen passenden Anfang.
        "man": ("Ultimate Modular Men", ["Casual_Shirt", "Casual_2", "Suit", "Worker", "Farmer", "Punk", "King"]),
        "woman": ("Ultimate Modular Women", ["Casual", "Formal", "Suit", "Worker", "Punk", "Witch"]),
    }
    for sex, (title, outfits) in packs.items():
        folder = work / sex
        scale = FACTORS[sex]
        for outfit in outfits:
            if outfit == "Formal" and "outfit" in faults:
                continue
            name = f"{sex}_{outfit.lower()}"
            path = folder / f"{title} - 2022" / "Individual Characters" / "glTF" / f"{outfit}.gltf"
            if name == "man_punk" and "kaputt" in faults:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("{ kaputt")
                continue
            reset()
            table = figure_bones(scale, 0.05 if name == "woman_suit" and "ruhepose" in faults else 0.0)
            if name == "man_suit" and "knochen" in faults:
                table = {n: v for n, v in table.items() if n != "Thumb3.R"}
            if name == "man_casual_2" and "blick" in faults:
                back = Matrix.Rotation(math.pi, 3, "Z")
                table = {n: (p, back @ a, back @ b) for n, (p, a, b) in table.items()}
            arm = armature("CharacterArmature", table)
            dress(arm, table, scale, faults, name)
            if outfit == "Farmer":
                # Maße in Zentimetern, der Knoten verkleinert sie wieder.
                grow = Matrix.Scale(100, 4)
                for data in (arm.data, *(o.data for o in arm.children)):
                    data.transform(grow)
                arm.scale = (0.01, 0.01, 0.01)
            save(path, "GLTF_SEPARATE")
            if name == "man_farmer" and "gewichte" in faults:
                drop_weights(path)
        pack(out / f"{title} - 2022.zip", folder)


main()
