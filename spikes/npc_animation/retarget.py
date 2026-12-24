"""Überträgt Clips der Universal Animation Library auf Figuren der Pakete
Ultimate Modular Men/Women (Quaternius, CC0) und exportiert je Figur ein GLB.

Aufruf über build.sh:
  blender -b --factory-startup -P retarget.py -- <ausgabe> <clips.glb,…> <name=figur.gltf> …

Verfahren: Beide Skelette stehen in Ruhe in T-Pose. Je Bild bekommt jeder
Zielknochen die Weltdrehung seines Quellknochens relativ zu dessen Ruhepose.
Die Füße der Figuren hängen am Root (IK-Aufbau) und werden deshalb an das
Schienbein gesetzt; ohne das blieben sie am Boden stehen.
"""

import sys

import bpy
from mathutils import Matrix, Vector

FPS = 30
CLIPS = [
    "Idle_Loop",
    "Walk_Loop",
    "Jog_Fwd_Loop",
    "Sitting_Enter",
    "Sitting_Idle_Loop",
    "Sitting_Exit",
    "LayToIdle",
]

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


def load(path):
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=path)
    new = [o for o in bpy.data.objects if o not in before]
    arm = next(o for o in new if o.type == "ARMATURE")
    return arm, [o for o in new if o.type == "MESH" and o.parent == arm]


def direction(arm, bone):
    b = arm.data.bones[bone]
    return (b.tail_local - b.head_local).normalized()


def sample(paths):
    """Clip -> Liste je Bild: (Drehung relativ zur Ruhe je Knochen, Hüftmitte)."""
    out, rest = {}, None
    used = sorted(set(BONES.values()))
    for path in paths:
        arm, _ = load(path)
        bones = arm.data.bones
        inv = {n: bones[n].matrix_local.to_quaternion().inverted() for n in used}
        hip = (bones["thigh_l"].head_local + bones["thigh_r"].head_local) / 2
        rest = {
            "hip": hip,
            "leg": hip.z - bones["foot_l"].head_local.z,
            "dir": {n: direction(arm, n) for n in used},
        }
        for track in arm.animation_data.nla_tracks:
            track.mute = True
        for name in CLIPS:
            action = bpy.data.actions.get(name)
            if action is None or name in out:
                continue
            arm.animation_data.action = action
            arm.animation_data.action_slot = action.slots[0]
            first, last = (round(f) for f in action.frame_range)
            frames = []
            for f in range(first, last + 1):
                bpy.context.scene.frame_set(f)
                pose = arm.pose.bones
                rot = {n: pose[n].matrix.to_quaternion() @ inv[n] for n in used}
                frames.append((rot, (pose["thigh_l"].head + pose["thigh_r"].head) / 2))
            out[name] = frames
    missing = [c for c in CLIPS if c not in out]
    if missing:
        sys.exit(f"Clips fehlen: {missing}")
    return out, rest


def clear():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.scene.render.fps = FPS


def retarget(name, path, clips, src, out_dir):
    clear()
    arm, meshes = load(path)
    arm.animation_data_clear()
    for a in list(bpy.data.actions):
        bpy.data.actions.remove(a)
    arm.animation_data_create()
    bones, pose = arm.data.bones, arm.pose.bones

    rest = {b.name: b.matrix_local.copy() for b in bones}
    hip = (bones["UpperLeg.L"].head_local + bones["UpperLeg.R"].head_local) / 2
    ankle = bones["LowerLeg.L"].tail_local
    scale = (hip.z - ankle.z) / src["leg"]
    base = {}
    for t, s in BONES.items():
        q = rest[t].to_quaternion()
        if t.split(".")[0] in ALIGN:
            q = direction(arm, t).rotation_difference(src["dir"][s]) @ q
        base[t] = q
    print(f"{name}: Beinlänge {hip.z - ankle.z:.3f} m, Faktor {scale:.3f}")

    for b in pose:
        b.rotation_mode = "QUATERNION"
    for clip, frames in clips.items():
        action = bpy.data.actions.new(clip)
        action.use_fake_user = True
        arm.animation_data.action = action
        last = {}
        for f, (rot, src_hip) in enumerate(frames):
            world = {"Root": rest["Root"]}
            goal = hip + (src_hip - src["hip"]) * scale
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
                    shin = turn @ (src["dir"][BONES[leg]] * bones[leg].length)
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

    # Prüfwert: tiefster Punkt je Clip, damit niemand schwebt oder versinkt.
    scene = bpy.context.scene
    for clip, frames in clips.items():
        action = bpy.data.actions[clip]
        arm.animation_data.action = action
        arm.animation_data.action_slot = action.slots[0]
        lows = []
        for f in range(0, len(frames), 3):
            scene.frame_set(f)
            deps = bpy.context.evaluated_depsgraph_get()
            low = 9.0
            for m in meshes:
                e = m.evaluated_get(deps)
                low = min(low, min((e.matrix_world @ v.co).z for v in e.data.vertices))
            lows.append(low)
        print(f"  {clip}: {len(frames)} Bilder, tiefster Punkt {min(lows):+.3f} bis {max(lows):+.3f} m")

    bpy.ops.object.select_all(action="DESELECT")
    for o in [arm, *meshes]:
        o.select_set(True)
    bpy.ops.export_scene.gltf(
        filepath=f"{out_dir}/{name}.glb",
        export_format="GLB",
        use_selection=True,
        export_animation_mode="ACTIONS",
        export_force_sampling=True,
    )


def main():
    out_dir, clip_files, *figures = sys.argv[sys.argv.index("--") + 1 :]
    clear()
    clips, src = sample(clip_files.split(","))
    for figure in figures:
        name, path = figure.split("=", 1)
        retarget(name, path, clips, src, out_dir)


main()
