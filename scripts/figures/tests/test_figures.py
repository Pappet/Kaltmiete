"""Tests des Figurenbaus.

  python3 scripts/figures/tests/test_figures.py      # ohne Blender: Suche, Meldungen
  <python-mit-bpy> scripts/figures/tests/test_figures.py   # dazu Bau einer Kunstfigur

Alles läuft in einer Kopie der Skripte, assets/ im Repository bleibt unberührt.
"""

import importlib.util
import json
import os
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
SCRIPTS = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(SCRIPTS / "figures"))

import plan  # noqa: E402
from plan import Problem  # noqa: E402

HAS_BPY = importlib.util.find_spec("bpy") is not None
FIGURES = sorted(f"{sex}_{outfit}" for sex, outfits in plan.OUTFITS.items() for outfit in outfits)


class Workdir(unittest.TestCase):
    """Eine Kopie der Skripte in einem leeren Projektordner."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        cls.root = Path(cls.tmp.name) / "projekt"
        shutil.copytree(SCRIPTS, cls.root / "scripts", ignore=shutil.ignore_patterns("tests", "__pycache__"))
        cls.home = Path(cls.tmp.name) / "home"
        cls.home.mkdir()

    def run_script(self, name, *args, **env):
        base = {k: v for k, v in os.environ.items() if k not in ("BLENDER", "BPY_PYTHON")}
        return subprocess.run(
            [str(self.root / "scripts" / name), *map(str, args)],
            env=base | {"HOME": str(self.home)} | {k: str(v) for k, v in env.items()},
            capture_output=True,
            text=True,
        )


class WithoutBlender(Workdir):
    def tool(self, folder, name, text="#!/bin/sh\nexit 0\n"):
        folder.mkdir(exist_ok=True)
        path = folder / name
        path.write_text(text)
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return path

    def packs(self, folder):
        folder.mkdir(exist_ok=True)
        for name in (
            "Universal Animation Library[Standard].zip",
            "Universal Animation Library 2[Standard].zip",
            "Ultimate Modular Men - Feb 2022.zip",
            "Ultimate Modular Women - April 2022.zip",
        ):
            (folder / name).write_bytes(b"kein zip")
        return folder

    def test_alles_fehlt(self):
        """Auch ohne ~/Downloads kommt die eigene Meldung, in einer Zeile."""
        done = self.run_script("build-figures.sh", BLENDER="gibt-es-nicht")
        self.assertEqual(done.returncode, 3, done.stderr)
        self.assertEqual(done.stderr.count("\n"), 1, done.stderr)
        for part in ("Blender (gibt-es-nicht)", "Universal Animation Library 2[*.zip in ", "Ultimate Modular Women*.zip"):
            self.assertIn(part, done.stderr)

    def test_nur_ein_paket_fehlt(self):
        folder = self.packs(self.home / "drei")
        (folder / "Ultimate Modular Men - Feb 2022.zip").unlink()
        done = self.run_script("build-figures.sh", folder, BLENDER="true")
        self.assertEqual(done.returncode, 3)
        self.assertIn("es fehlt: Ultimate Modular Men*.zip in", done.stderr)
        self.assertNotIn("Women", done.stderr)

    def test_nur_blender_fehlt(self):
        done = self.run_script("build-figures.sh", self.packs(self.home / "vier"), BLENDER="gibt-es-nicht")
        self.assertEqual(done.returncode, 3)
        self.assertNotIn(".zip", done.stderr)

    def test_kaputtes_zip_und_abbruch_von_blender(self):
        folder = self.packs(self.home / "kaputt")
        done = self.run_script("build-figures.sh", folder, BLENDER="true")
        self.assertEqual(done.returncode, 1)
        self.assertIn("Nicht entpackbar", done.stderr)

    def assets(self, **env):
        """build-assets.sh mit einer Quelle und einem Ersatz für Sculta."""
        source = self.root / "assets/sources/props/box.sculta"
        source.parent.mkdir(parents=True, exist_ok=True)
        source.write_text("")
        bin_dir = self.home / "bin"
        self.tool(bin_dir, "sculta", '#!/bin/sh\n[ "$1" = --version ] && echo "sculta 0.4.7"\nexit 0\n')
        return self.run_script("build-assets.sh", PATH=f"{bin_dir}:{os.environ['PATH']}", **env)

    def test_build_assets_ohne_blender(self):
        done = self.assets(BLENDER="gibt-es-nicht")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("Fertig: 1 GLB-Assets", done.stdout)
        self.assertEqual(done.stderr.count("\n"), 1, done.stderr)
        self.assertIn("Figuren nicht gebaut", done.stderr)

    def test_build_assets_verschluckt_keinen_gescheiterten_bau(self):
        self.packs(self.home / "Downloads")
        try:
            done = self.assets(BLENDER="true")
        finally:
            shutil.rmtree(self.home / "Downloads")
        self.assertIn("Fertig: 1 GLB-Assets", done.stdout)
        self.assertEqual(done.returncode, 1)

    def test_suche_nach_outfits(self):
        folder = self.home / "suche"
        for name in ("a/glTF/Casual_Shirt.gltf", "a/glTF/casual 2.gltf", "a/glTF/Suit.gltf", "a/OBJ/Farmer.obj"):
            (folder / name).parent.mkdir(parents=True, exist_ok=True)
            (folder / name).write_text("")
        men = plan.OUTFITS["man"].values()
        self.assertEqual(plan.find_outfit(folder, "Casual_2", men).name, "casual 2.gltf")
        self.assertEqual(plan.find_outfit(folder, "Casual", men).name, "Casual_Shirt.gltf")
        with self.assertRaisesRegex(Problem, "Farmer.*im Paket: Casual_Shirt, Suit, casual 2"):
            plan.find_outfit(folder, "Farmer", men)
        (folder / "a/glTF/Casual_Hat.gltf").write_text("")
        with self.assertRaisesRegex(Problem, "nicht eindeutig"):
            plan.find_outfit(folder, "Casual", men)

    def test_grenzen_der_sohle(self):
        self.assertEqual(plan.sole_problems("Idle_Loop", [0.0, 0.01, -0.0104]), [])
        self.assertEqual(len(plan.sole_problems("Idle_Loop", [0.0, 0.011])), 1)
        self.assertEqual(len(plan.sole_problems("Idle_Loop", [0.0, -0.011])), 1)
        self.assertEqual(plan.sole_problems("Walk_Loop", [-0.03, 0.03]), [])
        self.assertEqual(len(plan.sole_problems("Walk_Loop", [-0.031])), 1)
        self.assertEqual(plan.sole_problems("Jog_Fwd_Loop", [0.0, 0.2]), [])
        self.assertEqual(len(plan.sole_problems("Jog_Fwd_Loop", [0.05, 0.2])), 1)
        self.assertEqual(plan.sole_problems("Sitting_Enter", [0.01, 0.03, 0.0]), [])
        self.assertEqual(len(plan.sole_problems("Sitting_Enter", [0.0, 0.0, 0.02])), 1)
        self.assertEqual(plan.sole_problems("LayToIdle", [-0.5]), [])


class Pose:
    """Rechnet Figur und Clip nur aus den beiden Dateien, wie es die Ansicht tut."""

    def __init__(self, folder, name):
        import glb

        self.figure = glb.Glb(folder / f"{name}.glb")
        self.clips = glb.Glb(folder / f"{name.split('_')[0]}_clips.glb")

    @staticmethod
    def matrix(t, r, s):
        import numpy as np

        x, y, z, w = np.array(r) / np.linalg.norm(r)
        out = np.eye(4)
        out[:3, :3] = np.array([
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]) * np.array(s)
        out[:3, 3] = t
        return out

    def local(self, clip, time):
        """Knochenname -> Lage im Elternknochen."""
        import numpy as np

        nodes = self.clips.json["nodes"]
        parts = {
            n["name"]: [n.get("translation", (0, 0, 0)), n.get("rotation", (0, 0, 0, 1)), n.get("scale", (1, 1, 1))]
            for n in nodes
        }
        animation = next(a for a in self.clips.json["animations"] if a["name"] == clip)
        slot = {"translation": 0, "rotation": 1, "scale": 2}
        for channel in animation["channels"]:
            sampler = animation["samplers"][channel["sampler"]]
            times, values = self.clips.array(sampler["input"])[:, 0], self.clips.array(sampler["output"])
            value = np.array([np.interp(time, times, values[:, i]) for i in range(values.shape[1])])
            parts[nodes[channel["target"]["node"]]["name"]][slot[channel["target"]["path"]]] = value
        return {n: self.matrix(*p) for n, p in parts.items()}

    def world(self, clip, time):
        local, nodes = self.local(clip, time), self.figure.json["nodes"]
        out, todo = {}, [(self.figure.nodes[plan.SKELETON], None)]
        while todo:
            node, parent = todo.pop()
            if "mesh" in node:
                continue
            out[node["name"]] = local[node["name"]] if parent is None else out[parent] @ local[node["name"]]
            todo += [(nodes[c], node["name"]) for c in node.get("children", [])]
        return out

    def points(self, clip, time, level="lod0"):
        import numpy as np

        world, skin = self.world(clip, time), self.figure.json["skins"][0]
        inverse = self.figure.array(skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
        names = [self.figure.json["nodes"][j]["name"] for j in skin["joints"]]
        joints = np.array([world[n] for n in names]) @ inverse
        attrs = self.figure.primitive(level)["attributes"]
        at = self.figure.array(attrs["POSITION"])
        at = np.hstack([at, np.ones((len(at), 1))])
        index = self.figure.array(attrs["JOINTS_0"]).astype(int)
        weight = self.figure.array(attrs["WEIGHTS_0"])
        return np.einsum("vk,vkij,vj->vi", weight, joints[index], at)[:, :3]


@unittest.skipUnless(HAS_BPY, "ohne das Python-Paket bpy")
class WithBpy(Workdir):
    @classmethod
    def setUpClass(cls):
        super().setUpClass()
        cls.out = cls.root / "assets/figures"

    def make(self, name, *faults):
        folder = Path(self.tmp.name) / name
        script = Path(__file__).with_name("make_packs.py")
        done = subprocess.run([sys.executable, "-B", script, folder, *faults], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stdout[-3000:] + done.stderr)
        return folder

    def build(self, folder):
        return self.run_script("build-figures.sh", folder, BPY_PYTHON=sys.executable)

    def test_bau(self):
        """Ein langer Ablauf, weil jeder Schritt auf dem Bau davor aufsetzt."""
        good = self.make("gut")
        first = self.build(good)
        self.assertEqual(first.returncode, 0, first.stdout + first.stderr)
        self.assertIn("Fertig: 13 GLBs", first.stdout)
        self.assertNotIn("Fehler", first.stdout)
        files = {p.name: p.read_bytes() for p in self.out.iterdir()}
        self.assertEqual(sorted(files), sorted([*(f"{n}.glb" for n in FIGURES), "man_clips.glb", "woman_clips.glb", "masse.txt"]))

        with self.subTest("zweiter Lauf"):
            second = self.build(good)
            self.assertIn("Maße wie beim vorigen Bau.", second.stdout)
            self.assertEqual(files, {p.name: p.read_bytes() for p in self.out.iterdir()})

        with self.subTest("Schrittlänge"):
            for sex, factor in (("man", 1.05), ("woman", 1.15)):
                rig = Pose(self.out, f"{sex}_casual").clips.extras
                self.assertEqual(set(rig), {"leg_factor", "stride_m", "clip_s"})
                self.assertAlmostEqual(rig["leg_factor"], factor, 3)
                self.assertAlmostEqual(rig["stride_m"]["Walk_Loop"], 1.30 * factor, 2)
                self.assertAlmostEqual(rig["stride_m"]["Jog_Fwd_Loop"], 3.0 * factor, 2)
                self.assertAlmostEqual(rig["clip_s"]["Sitting_Exit"], 31 / 30, 3)

        with self.subTest("Farben, Seiten und Blick"):
            self.check_colors(good)
        with self.subTest("Posen"):
            self.check_poses()
        with self.subTest("Prüfung der fertigen Datei"):
            self.check_tampered()

        with self.subTest("alle Fehler auf einmal"):
            bad = self.build(self.make("schlecht", "sohle", "knochen", "textur", "ruhepose", "gewichte", "outfit", "kaputt", "rauheit", "blick"))
            self.assertEqual(bad.returncode, 1)
            for text in (
                "man_worker: Idle_Loop: Sohle -2,0 cm neben dem Boden, erlaubt 1 cm",
                "man_suit: Knochen fehlen: Thumb3.R",
                "woman_punk: Material Shirt hat eine Textur statt einer Farbe",
                "woman_suit: andere Ruhepose als das erste Outfit, am meisten bei LowerLeg.L",
                "man_farmer: Punkte ohne Knochen",
                "woman_formal: Outfit „Formal“ nicht eindeutig gefunden, im Paket: Casual, Punk, Suit, Witch, Worker",
                "man_punk: ",
                "man_casual_2: blickt nicht nach −Z",
                "woman_worker: Materialien haben mehr als eine Farbe",
            ):
                self.assertIn("\n  " + text, bad.stdout)
            hints, errors = bad.stdout.split("\nFehler:\n")
            self.assertIn("woman_worker: Materialien", hints)
            for name in ("man_casual:", "woman_casual:", "woman_worker:"):
                self.assertNotIn(name, errors)
        with self.subTest("Clip fehlt"):
            bad = self.build(self.make("ohne-clip", "clip"))
            self.assertEqual(bad.returncode, 1)
            self.assertIn("Clips: Clips fehlen: Sitting_Exit", bad.stdout)
        with self.subTest("nach Fehlern liegt noch der alte Stand"):
            self.assertEqual(files, {p.name: p.read_bytes() for p in self.out.iterdir()})

        with self.subTest("andere Maße fallen auf"):
            report = self.out / "masse.txt"
            report.write_text(report.read_text().replace("Knochen 61", "Knochen 60", 1))
            self.assertIn("Maße anders als beim vorigen Bau", self.build(good).stdout)

    def check_colors(self, packs):
        import numpy as np

        source = next((packs / "roh/woman").rglob("Suit.gltf"))
        wanted = {m["name"]: m["pbrMetallicRoughness"].get("baseColorFactor", [1, 1, 1, 1])[:3] for m in json.loads(source.read_text())["materials"]}
        figure = Pose(self.out, "woman_suit").figure
        self.assertEqual(set(figure.extras), {"name", "leg_factor", "palette"})
        palette = figure.extras["palette"]
        self.assertEqual({p["name"] for p in palette}, set(wanted))
        for entry in palette:
            np.testing.assert_allclose(entry["color"], wanted[entry["name"]], atol=1e-4)
        for level in plan.LEVELS:
            attrs = figure.primitive(level)["attributes"]
            at, rgb = figure.array(attrs["POSITION"]), figure.array(attrs["COLOR_0"])[:, :3]
            red = np.abs(rgb - wanted["ShoeRed"]).max(axis=1) < 1e-3
            self.assertTrue(red.any(), level)
            # Blick nach −Z: links ist −X, der Schuh reicht nach vorn weiter.
            self.assertLess(at[red][:, 0].max(), 0, level)
            self.assertLess(at[red][:, 2].min(), -0.1, level)
            self.assertGreater(at[red][:, 2].min() + at[red][:, 2].max(), -0.2, level)

    def check_poses(self):
        import numpy as np

        # Farmer steht in Zentimetern im Paket, Casual ist die Vorlage der Clips.
        for name in ("man_casual", "man_farmer", "woman_punk"):
            pose = Pose(self.out, name)
            for clip, time in (("Idle_Loop", 0.5), ("Walk_Loop", 0.4), ("Walk_Loop", 1.1), ("Sitting_Idle_Loop", 0.3), ("Sitting_Exit", 1.0)):
                self.assertAlmostEqual(pose.points(clip, time)[:, 1].min(), 0, 2, f"{name} {clip}")
            stand, sit, lie = pose.world("Idle_Loop", 0), pose.world("Sitting_Idle_Loop", 0), pose.world("LayToIdle", 0)
            self.assertGreater(sit["Hips"][2, 3], 0.25, "Gesäß geht beim Sitzen nach hinten (+Z)")
            self.assertLess(sit["Hips"][1, 3], stand["Hips"][1, 3] - 0.3)
            self.assertLess(sit["LowerLeg.L"][2, 3], -0.05, "Knie zeigen nach vorn")
            self.assertGreater(lie["Head"][2, 3], 0.4, "Kopf liegt hinten")
            self.assertLess(stand["Wrist.L"][1, 3], stand["Wrist.R"][1, 3] - 0.3, "nur der linke Arm hängt")
            # Der Fuß am Boden zieht nach hinten, also +Z.
            early, late = pose.world("Walk_Loop", 0.1), pose.world("Walk_Loop", 0.5)
            self.assertGreater(late["Foot.L"][2, 3], early["Foot.L"][2, 3] + 0.3)
            for clip in plan.CLIPS:
                self.assertTrue(np.isfinite(pose.points(clip, 0.2, "shadow")).all())

    def check_tampered(self):
        """Jede Prüfung der fertigen Datei schlägt an, wenn man sie verletzt."""
        import glb

        path = self.out / "man_suit.glb"
        data = path.read_bytes()
        size = struct.unpack_from("<I", data, 12)[0]
        broken = Path(self.tmp.name) / "man_suit.glb"

        def node(doc, name):
            return next(n for n in doc["nodes"] if n.get("name") == name)

        def attributes(doc, name):
            return doc["meshes"][node(doc, name)["mesh"]]["primitives"][0]["attributes"]

        def two_colors(doc):
            # Ein Punkt früher angefangen: Dreiecke reichen über die Farbgrenzen.
            accessor = doc["accessors"][doc["meshes"][node(doc, "lod0")["mesh"]]["primitives"][0]["indices"]]
            accessor["byteOffset"] = {5123: 2, 5125: 4}[accessor["componentType"]]
            accessor["count"] -= 3

        cases = {
            "Dreiecke mit zwei Farben": two_colors,
            "keine Vertexfarben": lambda d: attributes(d, "lod1").pop("COLOR_0"),
            "Schattenform trägt": lambda d: attributes(d, "shadow").update(COLOR_0=attributes(d, "lod2")["COLOR_0"]),
            "außerhalb der Palette": lambda d: d["scenes"][0]["extras"]["palette"].pop(),
            "Mesh „lod2“ fehlt": lambda d: node(d, "lod2").update(name="weg"),
            "2 Teile statt einem": lambda d: d["meshes"][node(d, "lod0")["mesh"]]["primitives"].append({}),
            "hängt nicht am Skelett": lambda d: node(d, "shadow").pop("skin"),
            "dieselben Knochen": lambda d: d["skins"][0]["joints"].pop(),
            "Gewichte ergeben": lambda d: attributes(d, "lod0").update(WEIGHTS_0=attributes(d, "lod0")["COLOR_0"]),
        }
        for message, change in cases.items():
            doc = json.loads(data[20 : 20 + size])
            change(doc)
            text = json.dumps(doc).encode()
            text += b" " * (-len(text) % 4)
            broken.write_bytes(data[:12] + struct.pack("<I", len(text)) + b"JSON" + text + data[20 + size :])
            with self.assertRaisesRegex(Problem, message):
                glb.check_figure(broken)


if __name__ == "__main__":
    unittest.main(verbosity=2)
