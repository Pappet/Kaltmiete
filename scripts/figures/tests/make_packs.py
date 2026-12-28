"""Erzeugt vier ZIPs mit einer Kunstfigur, benannt und geordnet wie die
Quaternius-Pakete. Braucht das Python-Paket bpy.

Aufruf: python make_packs.py <ordner> [fehler …]

Die Knochennamen stammen aus der Abbildung in build.py. Die Figur ist
absichtlich unsymmetrisch (langer linker Arm, Zehen nach vorn, roter linker
Schuh), damit vertauschte Seiten und Vorzeichen auffallen. Ellbogen, Knie und
Fußansatz liegen etwas anders als in der Bibliothek, wie bei den echten Paketen.
Jeder `fehler` baut genau einen Mangel ein, siehe FAULTS.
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
    "einsinken",  # die Clips der Bibliothek sinken in einzelnen Bildern ein, siehe SINK
    "verdreht",  # man_suit hat einen nur verdrehten Brustknochen
    "bunt",  # woman_suit hat ein Hemd mit farbigen Vertexfarben
    "farben",  # man_farmer hat 17 Farben
    "stehknien",  # Fixing_Kneeling steht
    "naht",  # Idle_Talking_Loop endet anders, als er beginnt
    "ohne-geste",  # Consume fehlt in der Bibliothek
    "wurzel",  # alle Frauen haben einen zweiten Knochen ohne Eltern
    "geraet",  # drei Figuren halten eine Pistole, drei tragen Hut, Handschuh und mehr, siehe dress
)

# Clip -> (Bild, Meter). Kein Bild ist durch 3 teilbar, das letzte von
# Sitting_Enter ist 40 von 0 bis 40.
SINK = {
    "Idle_Loop": (7, 0.02),
    "Walk_Loop": (13, 0.04),
    "Jog_Fwd_Loop": (4, 0.05),
    "Sitting_Enter": (40, 0.02),
    "Sitting_Idle_Loop": (11, 0.02),
    "Sitting_Exit": (10, 0.04),
    "Fixing_Kneeling": (17, 0.05),
    "Consume": (22, 0.04),
    "Idle_FoldArms_Loop": (7, 0.02),
    "Idle_TalkingPhone_Loop": (8, 0.02),
    "Interact": (24, 0.02),
    "Idle_Talking_Loop": (10, 0.02),
    "PickUp_Table": (13, 0.04),
}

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
STILL = {"Idle_Loop": 30, "Sitting_Enter": 40, "Sitting_Idle_Loop": 30, "Sitting_Exit": 31, "LayToIdle": 20}
STILL |= {"Fixing_Kneeling": 36, "Consume": 45, "Idle_FoldArms_Loop": 30, "Idle_TalkingPhone_Loop": 60}
STILL |= {"Interact": 24, "Idle_Talking_Loop": 40, "PickUp_Table": 27}
# So weit (Grad) hebt sich der rechte Arm; Gesten beginnen und enden ohne.
ARMS = {"Idle_FoldArms_Loop": 20, "Idle_TalkingPhone_Loop": 60}
GESTURES = {"Consume": 70, "Interact": 40, "PickUp_Table": -50}
# Kniend liegt das linke Knie am Boden. So hoch ist dabei der Kniepunkt, denn das
# Hosenbein ist dicker; so weit rollt der linke Fuß über die Zehen, und so weit steht der
# rechte vorn.
KNEE = 0.03
KNEEL_ROLL = math.radians(70)
KNEEL_STEP = 0.35
SEAT_DROP = 0.4
# Beim Gehen rollt der Fuß am Ende des Bodenkontakts über die Zehen ab.
ROLL = math.radians(30)
ROLL_FROM = 0.75
TOE = Vector((0, -0.17, -ANKLE))

# So liegen die Gelenke der Figur gegenüber der Bibliothek (vor dem Vergrößern).
ELBOW_SHIFT = Vector((0, 0, -0.03))
KNEE_SHIFT = Vector((0, -0.02, 0))
# Vom Ende des Schienbeins zum Fußansatz. Der Test rechnet mit derselben Zahl.
# Ein Ende steht nicht im glTF: Hat ein Knochen kein Kind, gibt ihm der Import die
# Länge des Elternknochens. Das Schienbein ist deshalb so lang wie der Oberschenkel.
FOOT_GAP = Vector((0, 0.04, 0))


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
        for upper, lower, shift in (("UpperArm", "LowerArm", ELBOW_SHIFT), ("UpperLeg", "LowerLeg", KNEE_SHIFT)):
            parent, head, tail = out[f"{upper}.{side}"]
            out[f"{upper}.{side}"] = (parent, head, tail + shift * scale)
            parent, head, tail = out[f"{lower}.{side}"]
            out[f"{lower}.{side}"] = (parent, head + shift * scale, tail)
        parent, head, tail = out[f"LowerLeg.{side}"]
        out[f"LowerLeg.{side}"] = (parent, head, tail - FOOT_GAP * scale)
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


def material(name, color, roughness=0.8, texture=False, glow=0.0, one_sided=False, metal=0.0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    shader = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Base Color"].default_value = (*color, 1)
    shader.inputs["Roughness"].default_value = roughness
    shader.inputs["Metallic"].default_value = metal
    shader.inputs["Emission Color"].default_value = (*color, 1)
    shader.inputs["Emission Strength"].default_value = glow
    mat.use_backface_culling = one_sided
    if texture:
        node = mat.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = bpy.data.images.new("bild", 4, 4)
        node.image.pack()
        mat.node_tree.links.new(node.outputs["Color"], shader.inputs["Base Color"])
    return mat


def part(arm, name, blocks, mats, detail=1, vertex_color=None, last_own=False):
    """Ein Mesh aus Kugeln und Quadern: (Knochen, Mitte, halbe Größe, rund).
    Statt eines Knochens gehen auch Gewichte je Knochen. Mehrere Materialien
    wechseln sich je Fläche ab; mit `last_own` gehört das letzte nur dem letzten Körper."""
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
    shared = len(mats) - last_own
    fill = [shared if last_own and f.verts[0][mark] == len(blocks) - 1 else i % shared for i, f in enumerate(bm.faces)]
    bm.verts.layers.int.remove(mark)
    mesh = bpy.data.meshes.new(name)
    bm.to_mesh(mesh)
    bm.free()
    for mat in mats:
        mesh.materials.append(mat)
    for poly in mesh.polygons:
        poly.material_index = fill[poly.index]
    if vertex_color:
        layer = mesh.color_attributes.new("Color", "FLOAT_COLOR", "CORNER")
        layer.data.foreach_set("color", vertex_color * len(layer.data))
        mesh.color_attributes.active_color = layer
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    for i, weights in enumerate(owner):
        for bone, weight in (weights if isinstance(weights, dict) else {weights: 1.0}).items():
            group = obj.vertex_groups.get(bone) or obj.vertex_groups.new(name=bone)
            group.add([i], weight, "REPLACE")
    obj.parent = arm
    obj.modifiers.new("arm", "ARMATURE").object = arm
    return obj


def pistol(hand):
    """Lauf und Griff, starr an der rechten Hand. Der Lauf zeigt nach vorn (−Y)."""
    barrel = ("Wrist.R", hand + Vector((-0.06, -0.12, 0)), (0.015, 0.11, 0.025), False)
    grip = ("Wrist.R", hand + Vector((-0.06, -0.02, -0.07)), (0.013, 0.02, 0.05), False)
    return [barrel, grip]


def dress(arm, table, scale, faults, name):
    """Körper, Hose und zwei verschieden gefärbte Schuhe, Sohle genau bei 0."""
    def mid(bone):
        _, head, tail = table[bone]
        return (head + tail) / 2

    def limb(bone, thick):
        _, head, tail = table[bone]
        half = (tail - head) / 2
        return bone, (head + tail) / 2, tuple(max(abs(c), thick) for c in half), True

    # woman_worker: Die größte Fläche hat weder die kleinste noch die größte Rauheit.
    # woman_formal: Die Hose leuchtet. man_punk: Nur Vorderseiten, bei man_suit alles außer der Hose.
    rough = {"Skin": 0.9, "Trousers": 0.2} if name == "woman_worker" else {}

    def fabric(label, color, **more):
        one_sided = name == "man_punk" or (name == "man_suit" and label != "Trousers")
        return material(label, color, rough.get(label, 0.8), one_sided=one_sided, **more)

    skin = fabric("Skin", (0.8, 0.5, 0.35))
    shirt = [fabric("Shirt", (0.1, 0.3, 0.6), texture=name == "woman_punk" and "textur" in faults)]
    if name == "man_farmer" and "farben" in faults:
        shirt += [fabric(f"Patch{i}", (0.2 + 0.05 * i, 0.3, 0.1)) for i in range(12)]
    trousers = fabric("Trousers", (0.05, 0.05, 0.08), glow=0.5 if name == "woman_formal" else 0.0)
    red, black = fabric("ShoeRed", (0.7, 0.02, 0.02)), fabric("ShoeBlack", (0.01, 0.01, 0.01))
    detail = 2
    bare = [limb("Head", 0.1), *[limb(f"{b}.{s}", 0.04) for s in "LR" for b in ("LowerArm", "Wrist")]]
    gear = "geraet" in faults
    gun = pistol(mid("Wrist.R"))
    if gear and name == "man_suit":
        # Ein Stück im Mesh der Haut, mit eigenem Material.
        whole = [("Wrist.R", *gun[0][1:])]
        part(arm, "Haut", bare + whole, [skin, fabric("Dark", (0.02, 0.02, 0.03), metal=1.0)], detail, last_own=True)
    else:
        part(arm, "Haut", bare, [skin], detail)
    if gear and name == "man_farmer":
        # Ein eigenes Teil ohne verräterischen Namen. Mit seiner Textur bräche der Bau ab.
        part(arm, "Requisit", gun, [fabric("Dark", (0.02, 0.02, 0.03), texture=True)])
    if gear and name == "woman_casual":
        soft = {"Wrist.R": 0.5, "LowerArm.R": 0.3, "Chest": 0.2}
        part(arm, "SM_Pistol01", [(soft, *block[1:]) for block in gun], [fabric("Dark", (0.02, 0.02, 0.03))])
    # Alles Folgende muss bleiben: Hut und ein einzelner Ohrring, ein Handschuh über mehrere
    # Finger nur links, Fingerglieder als einzelne Kästen an beiden Händen.
    # Nicht in den übrigen Paketen: Grobe Stufen reißen so kleine Teile auf.
    if gear and name == "woman_punk":
        head = mid("Head")
        part(arm, "Hut", [("Head", head + Vector((0, 0, 0.13)), (0.14, 0.14, 0.03), False)], [skin])
        part(arm, "Ohrring", [("Head", head + Vector((0.12, 0, -0.03)), (0.01, 0.01, 0.02), False)], [skin])
    if gear and name == "man_worker":
        fingers = {"Wrist.L": 0.4, "Index2.L": 0.3, "Middle2.L": 0.3}
        part(arm, "Handschuh", [(fingers, mid("Middle1.L"), (0.06, 0.05, 0.045), False)], [skin])
    if gear and name == "woman_worker":
        joints = [f"{f}{k}.{s}" for s in "LR" for f in ("Index", "Middle", "Ring", "Pinky") for k in (2, 3, 4)]
        part(arm, "Finger", [(b, mid(b), (0.014, 0.008, 0.008), False) for b in joints], [skin])
    # Die Brust hängt an fünf Knochen, einem mehr als erlaubt.
    mixed = {"Chest": 0.4, "Torso": 0.25, "Abdomen": 0.15, "Neck": 0.12, "Hips": 0.08}
    chest = [(mixed, *limb("Chest", 0.16)[1:]), limb("Torso", 0.15), limb("Abdomen", 0.14)]
    chest += [limb(f"UpperArm.{s}", 0.05) for s in "LR"]
    tint = None
    if name == "woman_suit":
        tint = (1.0, 0.5, 0.5, 1.0) if "bunt" in faults else (1.0, 1.0, 1.0, 1.0)
    part(arm, "Hemd", chest, shirt, detail, tint)
    part(arm, "Hose", [limb("Hips", 0.14), *[limb(f"{b}.{s}", 0.06) for s in "LR" for b in ("UpperLeg", "LowerLeg")]], [trousers], detail)
    drop = 0.02 if name == "man_worker" and "sohle" in faults else 0.0
    for side, mat in (("L", red), ("R", black)):
        ankle = table[f"Foot.{side}"][1]
        top = ankle.z
        center = Vector((ankle.x, ankle.y - 0.05 * scale, (top - drop) / 2))
        part(arm, f"Schuh{side}", [(f"Foot.{side}", center, (0.05, 0.12 * scale, (top + drop) / 2), False)], [mat])


def leg_pose(hip, ankle):
    """Zweigliedriges Bein in der Ebene: Kniepunkt vor der Linie Hüfte–Knöchel."""
    line = ankle - hip
    reach = min(line.length, THIGH + SHIN - 1e-6)
    bend = math.sqrt(max(THIGH**2 - (reach / 2) ** 2, 0))
    ahead = Vector((0, line.z, -line.y)).normalized()
    return hip + line / 2 + ahead * (bend if ahead.y < 0 else -bend)


def rolled(angle):
    """(Drehung, Weg des Knöchels), wenn der Fuß um `angle` über die Zehen rollt."""
    turn = Matrix.Rotation(angle, 3, "X")
    return turn, TOE - turn @ TOE


def animate(arm, name, faults):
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
        roll = {s: Matrix.Identity(3) for s in "lr"}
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
                if name == "Walk_Loop":
                    share = p / ground
                    lift = (share - ROLL_FROM) / (1 - ROLL_FROM) if p <= ground else 1 - q
                    roll[s], shift = rolled(ROLL * max(lift, 0.0))
                    feet[s] += shift
            drop = 0.16 if name == "Walk_Loop" else 0.2
        elif name.startswith("Sitting"):
            share = {"Sitting_Enter": t, "Sitting_Idle_Loop": 1.0, "Sitting_Exit": 1 - t}[name]
            drop, back = 0.03 + (SEAT_DROP - 0.03) * share, 0.3 * share
        elif name == "Fixing_Kneeling" and "stehknien" not in faults:
            drop = HIP - THIGH - KNEE
            roll["l"], shift = rolled(KNEEL_ROLL)
            height = feet["l"].z + shift.z
            feet["l"].z = height
            feet["l"].y = math.sqrt(SHIN**2 - (height - KNEE) ** 2)
            feet["r"].y -= KNEEL_STEP
        move = Vector((0.02 * math.sin(2 * math.pi * t) if moving else 0, back, -drop))
        sink_at, depth = SINK.get(name, (None, 0.0)) if "einsinken" in faults else (None, 0.0)
        if f == sink_at:
            move.z -= depth
            for s in "lr":
                feet[s].z -= depth
        turn = Matrix.Identity(4)
        if name == "LayToIdle":
            # Liegt auf dem Rücken und dreht sich in den Stand.
            turn = Matrix.Rotation(math.radians(-90 * (1 - t)), 4, "X")
        raised = ARMS.get(name, 0) + GESTURES.get(name, 0) * math.sin(math.pi * t)
        if name == "Idle_Talking_Loop":
            raised = 30 * t if "naht" in faults else 15 * math.sin(2 * math.pi * t)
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
            elif n == "upperarm_r" and raised:
                at = world[n].translation.copy()
                world[n] = Matrix.Translation(at) @ Matrix.Rotation(math.radians(raised), 4, "Y") @ Matrix.Translation(-at) @ world[n]
            elif name != "LayToIdle" and n[:-2] in ("thigh", "calf", "foot"):
                s = n[-1]
                hip = rest[f"thigh_{s}"].translation + move
                knee = leg_pose(hip, feet[s])
                start, end = {"thigh": (hip, knee), "calf": (knee, feet[s]), "foot": (feet[s], None)}[n[:-2]]
                turned = rest[n].to_quaternion()
                if end:
                    turned = Vector((0, 0, -1)).rotation_difference((end - start).normalized()) @ turned
                else:
                    turned = roll[s].to_quaternion() @ turned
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
    bpy.ops.export_scene.gltf(
        filepath=str(path),
        export_format=fmt,
        export_animation_mode="ACTIONS",
        export_vertex_color="ACTIVE",
        export_all_influences=True,
    )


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

    # Welches der echten Pakete welchen Clip enthält, zählt für den Bau nicht.
    halves = (
        ["Idle_Loop", "Walk_Loop", "Jog_Fwd_Loop", "Sitting_Enter", "Fixing_Kneeling", "Interact", "Idle_Talking_Loop", "PickUp_Table"],
        ["Sitting_Idle_Loop", "Sitting_Exit", "LayToIdle", "Consume", "Idle_FoldArms_Loop", "Idle_TalkingPhone_Loop"],
    )
    left_out = {name for fault, name in (("clip", "Sitting_Exit"), ("ohne-geste", "Consume")) if fault in faults}
    for number, names in enumerate(halves, 1):
        reset()
        table = bones(1.0)
        arm = armature("Armature", table)
        part(arm, "Mannequin", [("pelvis", Vector((0, 0, HIP)), (0.1, 0.1, 0.1), False)], [material("M", (1, 1, 1))])
        for name in names:
            if name not in left_out:
                animate(arm, name, faults)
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
            if sex == "woman" and "wurzel" in faults:
                table["Zweit"] = (None, Vector((0.3, 0, 0)), Vector((0.3, 0, 0.1)))
            arm = armature("CharacterArmature", table)
            if name == "man_suit" and "verdreht" in faults:
                bpy.ops.object.mode_set(mode="EDIT")
                arm.data.edit_bones["Chest"].roll += math.radians(5)
                bpy.ops.object.mode_set(mode="OBJECT")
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
