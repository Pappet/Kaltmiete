"""Tests des Figurenbaus.

  python3 scripts/figures/tests/test_figures.py      # ohne Blender: Suche, Meldungen
  <python-mit-bpy> scripts/figures/tests/test_figures.py   # dazu Bau einer Kunstfigur

Alles läuft in einer Kopie der Skripte, assets/ im Repository bleibt unberührt.
"""

import hashlib
import importlib.util
import json
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.dont_write_bytecode = True
SCRIPTS = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(SCRIPTS / "figures"))

import plan  # noqa: E402
from plan import Piece, Problem  # noqa: E402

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

    def test_verlinkte_pakete_zaehlen(self):
        folder = self.home / "links"
        folder.mkdir()
        for path in self.packs(self.home / "ziel").iterdir():
            (folder / path.name).symlink_to(path)
        done = self.run_script("build-figures.sh", folder, BLENDER="gibt-es-nicht")
        self.assertEqual(done.returncode, 3)
        self.assertNotIn(".zip", done.stderr)

    def blender(self, version):
        """Ein Ersatz, der nur seine Version kennt."""
        text = f"#!/bin/sh\n[ \"$1\" = --version ] && printf 'Blender {version}\\n\\tbuild date: heute\\n'\nexit 0\n"
        return self.tool(self.home / f"blender-{version.split()[0]}", "blender", text)

    def test_version_von_blender(self):
        folder = self.packs(self.home / "version")
        for version in ("4.5.3 LTS", "5.0.1"):
            done = self.run_script("build-figures.sh", folder, BLENDER=self.blender(version))
            self.assertEqual(done.returncode, 3, version)
            self.assertIn(f"es fehlt: Blender 5.2.1 (gefunden: Blender {version.split()[0]}).", done.stderr)
        # Diese kommen bis zum Entpacken der falschen ZIPs.
        for version in ("5.1.2", "5.2.1 LTS", "10.0.0"):
            done = self.run_script("build-figures.sh", folder, BLENDER=self.blender(version))
            self.assertEqual(done.returncode, 1, version)
            self.assertIn("Nicht entpackbar", done.stderr)
        done = self.run_script("build-figures.sh", folder, BLENDER="false")
        self.assertEqual(done.returncode, 3)
        self.assertIn("lauffähiges Blender (false)", done.stderr)

    def test_abbruch_ohne_bericht_nennt_die_version(self):
        folder = self.packs(self.home / "echte-zips")
        for path in folder.iterdir():
            with zipfile.ZipFile(path, "w") as out:
                out.writestr("leer.txt", "")
        done = self.run_script("build-figures.sh", folder, BLENDER=self.blender("6.0.0"))
        self.assertEqual(done.returncode, 1)
        self.assertIn("Blender 6.0.0 brach ohne Bericht ab, gebraucht wird Blender 5.2.1", done.stderr)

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

    def test_build_assets_mit_altem_blender(self):
        self.packs(self.home / "Downloads")
        try:
            done = self.assets(BLENDER=self.blender("4.0.2"))
        finally:
            shutil.rmtree(self.home / "Downloads")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("gefunden: Blender 4.0.2", done.stderr)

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
        self.assertEqual(plan.sole_problems("Walk_Loop", [-0.04, 0.04]), [])
        self.assertEqual(len(plan.sole_problems("Walk_Loop", [-0.041])), 1)
        self.assertEqual(plan.sole_problems("Sitting_Enter", [0.01, 0.03, 0.0]), [])
        self.assertEqual(len(plan.sole_problems("Sitting_Enter", [0.0, 0.0, 0.02])), 1)
        self.assertEqual(plan.sole_problems("LayToIdle", [-0.5]), [])
        self.assertEqual(plan.sole_problems("Interact", [0.01, 0.03, 0.0]), [])
        self.assertEqual(plan.sole_problems("Interact", [0.0, 0.0, 0.02]), ["Interact: Sohle am Anfang oder Ende +2,0 cm neben dem Boden, erlaubt 1 cm"])

    def test_knien_braucht_ein_knie_am_boden(self):
        clip = "Fixing_Kneeling"
        self.assertEqual(plan.sole_problems(clip, [-0.03, 0.03], [0.05, -0.03]), [])
        # Die Sohle allein sagt nichts: Auch wer steht, hat sie am Boden.
        self.assertEqual(plan.sole_problems(clip, [0.0, 0.0], [0.0, 0.08]), [f"{clip}: Knie +8,0 cm neben dem Boden, erlaubt 5 cm"])
        self.assertEqual(plan.sole_problems(clip, [0.04, 0.0], [0.04, 0.0]), [f"{clip}: Sohle +4,0 cm neben dem Boden, erlaubt 3 cm"])

    def test_waffenwort(self):
        for name in ("Pistol", "SM_Pistol_01", "Pistol01", "HandGun", "GUN", "Punk-gun", "gun.black", "AXE", "Handgun", "handgun", "Shotgun", "Pistols", "Knives", "SM_Axes"):
            self.assertTrue(plan.weapon(name), name)
        for name in ("Gundula", "Gunnar", "Begun", "Taxed", "Körper", "Haut", "Knifeless", "Gunmetal", "gunmetal", ""):
            self.assertIsNone(plan.weapon(name), name)

    def test_haende_und_finger(self):
        bones = {"Wrist.L": "L", "Thumb1.R": "R", "Pinky4.L": "L", "LowerArm.R": None, "Head": None, "Wrist": None, "Indexer.L": None}
        self.assertEqual({bone: plan.hand_of(bone) for bone in bones}, bones)

    @staticmethod
    def piece(bones, x=0.7, points=8, held=1.0, part="Teil", mesh="Mesh", materials=("Haut",)):
        bones = {bones: points} if isinstance(bones, str) else bones
        return Piece(part, mesh, materials, points, (x, 0.1, 1.4), bones, held)

    def sorted_out(self, *pieces):
        """Je Stück „weg“, „Zweifel“ oder „bleibt“."""
        return ["weg" if drop else "Zweifel" if doubt else "bleibt" for drop, doubt in plan.sort_out(pieces)]

    def test_geraet_ist_starr_an_nur_einer_hand(self):
        piece = self.piece
        body = piece({"Chest": 90, "Wrist.L": 9, "Wrist.R": 9}, 0.0, 108)
        hands = [piece("Wrist.L"), piece("Wrist.R", -0.7)]
        gun = piece("Wrist.R", -0.75, 24)
        self.assertEqual(self.sorted_out(body, *hands, gun), ["bleibt"] * 3 + ["weg"])
        self.assertEqual(self.sorted_out(body, gun), ["bleibt", "weg"])
        self.assertEqual(self.sorted_out(piece("Index2.L", 0.8, 24)), ["weg"], "auch an einem Finger")
        # Fingerglieder haben ihr Gegenstück, eine Pistole an derselben Hand nicht.
        joints = [piece(f"Index{k}.{s}", x * (0.7 + 0.03 * k)) for k in (2, 3, 4) for s, x in (("L", 1), ("R", -1))]
        self.assertEqual(self.sorted_out(*joints, gun), ["bleibt"] * 6 + ["weg"])
        # Was am Kopf hängt, bleibt, auch auf einer Seite.
        self.assertEqual(self.sorted_out(piece("Head", 0.0), piece("Head", 0.1)), ["bleibt"] * 2)
        self.assertEqual(self.sorted_out(piece("LowerArm.L")), ["bleibt"], "eine Uhr am Arm")

    def test_gegenstueck(self):
        piece, left = self.piece, self.piece("Wrist.L")
        for twin, want in (
            (piece("Wrist.R", -0.719), "bleibt"),
            (piece("Wrist.R", -0.721), "weg"),
            (piece("Wrist.R", -0.7, 9), "weg"),
            (piece("Wrist.R", 0.7), "weg"),
            (piece("Wrist.L", -0.7), "weg"),
            (piece("Head", -0.7), "weg"),
        ):
            self.assertEqual(self.sorted_out(left, twin)[0], want, twin)
        # Von Hand gebaute Hände sind nicht auf den Punkt gleich, bis 5 % zählen sie als Paar.
        for points, want in ((100, "bleibt"), (101, "bleibt"), (105, "bleibt"), (106, "weg"), (95, "bleibt"), (94, "weg")):
            pair = piece("Wrist.L", points=100), piece("Wrist.R", -0.7, points)
            self.assertEqual(self.sorted_out(*pair), [want] * 2, points)

    def test_zweifel_wird_gebaut(self):
        piece = self.piece
        glove = {"Wrist.L": 10, "Index2.L": 6, "Middle2.L": 6}
        self.assertEqual(self.sorted_out(piece(glove, 0.7, 22)), ["Zweifel"])
        self.assertEqual(self.sorted_out(piece("Wrist.L", held=0.98)), ["Zweifel"])
        self.assertEqual(self.sorted_out(piece("Wrist.L", held=0.99)), ["weg"])
        other = {bone.replace(".L", ".R"): count for bone, count in glove.items()}
        self.assertEqual(self.sorted_out(piece(glove, 0.7, 22), piece(other, -0.7, 22)), ["bleibt"] * 2)
        # Ein Ärmel reicht über die Hand hinaus.
        self.assertEqual(self.sorted_out(piece({"Wrist.L": 10, "LowerArm.L": 6}, 0.7, 16)), ["bleibt"])

    def test_waffennamen(self):
        piece, soft = self.piece, {"Wrist.R": 10, "LowerArm.R": 6}
        self.assertEqual(self.sorted_out(piece(soft, part="SM_Pistol01")), ["weg"])
        self.assertEqual(self.sorted_out(piece(soft, mesh="Rifle")), ["weg"])
        self.assertEqual(self.sorted_out(piece(soft, materials=("Gun",))), ["weg"])
        self.assertEqual(self.sorted_out(piece(soft, part="Gundula")), ["bleibt"])
        # Auch mit Gegenstück: zwei Pistolen.
        pair = [piece("Wrist.L", part="Pistol"), piece("Wrist.R", -0.7, part="Pistol")]
        self.assertEqual(self.sorted_out(*pair), ["weg"] * 2)
        # An der Hand genügt eines der Materialien. Ist die Waffe am Körper festgewachsen,
        # bleibt sie, sonst fehlte der Körper.
        mixed = ("Metal", "Gun")
        self.assertEqual(self.sorted_out(piece({"Wrist.R": 5, "Index2.R": 3}, materials=mixed)), ["weg"])
        self.assertEqual(self.sorted_out(piece(soft, materials=mixed)), ["Zweifel"])
        self.assertEqual(plan.sort_out([piece(soft, part="SM_Pistol01")])[0][0], "Teil heißt „SM_Pistol01“")

    def test_pflicht_clips_wie_im_leser(self):
        """Fehlt ein Clip, ohne den die Ansicht die Datei ablehnt, muss schon der Bau scheitern."""
        path = SCRIPTS.parent / "crates/city_view/src/figures/read.rs"
        if not path.exists():
            self.skipTest("die Ansicht liest noch keine Figuren")
        reader = path.read_text()
        names = re.search(r"pub const CLIPS: [^=]*= \[(.*?)\];", reader, re.S).group(1)
        self.assertEqual(re.findall(r'"(\w+)"', names), list(plan.CLIPS))
        self.assertFalse(set(plan.CLIPS) & set(plan.ACTIVITY_CLIPS))
        self.assertLessEqual(set(plan.SEAMLESS), set(plan.ACTIVITY_CLIPS))


class Pose:
    """Rechnet Figur und Clip nur aus den beiden Dateien, wie es die Ansicht tut."""

    def __init__(self, figure, clips):
        import glb

        self.figure, self.clips = glb.Glb(figure), glb.Glb(clips)

    @classmethod
    def of(cls, folder, name):
        return cls(folder / f"{name}.glb", folder / f"{name.split('_')[0]}_clips.glb")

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
        """Knochenname -> Lage im Elternknochen, ohne Clip in Ruhe."""
        import numpy as np

        nodes = (self.clips if clip else self.figure).json["nodes"]
        parts = {
            n["name"]: [n.get("translation", (0, 0, 0)), n.get("rotation", (0, 0, 0, 1)), n.get("scale", (1, 1, 1))]
            for n in nodes
        }
        if clip is None:
            return {n: self.matrix(*p) for n, p in parts.items()}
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
        out, todo = {}, [(nodes[n], None) for n in self.figure.json["scenes"][0]["nodes"]]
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


def length_of(pose, clip):
    return pose.clips.extras["clip_s"][clip]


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

    def hashes(self):
        """Prüfsummen statt Bytes: Bei Megabytes sucht unittest sehr lange nach dem Unterschied."""
        return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in self.out.iterdir()}

    def test_bau(self):
        """Ein langer Ablauf, weil jeder Schritt auf dem Bau davor aufsetzt."""
        good = self.make("gut")
        first = self.build(good)
        self.assertEqual(first.returncode, 0, first.stdout + first.stderr)
        self.assertIn("Fertig: 13 GLBs", first.stdout)
        self.assertNotIn("Fehler", first.stdout)
        for hint in (
            "woman_suit: Hemd hat weiße Vertexfarben, es gilt die Farbe des Materials",
            "woman_worker: Materialien haben mehr als eine Farbe",
            "woman_formal: Materialien haben mehr als eine Farbe",
        ):
            self.assertIn("\n  " + hint, first.stdout.split("\nHinweise")[1])
        self.assertIn("Leuchten 0,040: Trousers", first.stdout)
        self.assertNotIn("fehlen", first.stdout)
        self.assertNotIn("auseinander", first.stdout)
        self.assertRegex(first.stdout, r"\nUAL2_Standard\.glb: .*Consume")
        files = self.hashes()
        self.assertEqual(sorted(files), sorted([*(f"{n}.glb" for n in FIGURES), "man_clips.glb", "woman_clips.glb", "masse.txt"]))

        with self.subTest("zweiter Lauf"):
            second = self.build(good)
            self.assertIn("Maße wie beim vorigen Bau.", second.stdout)
            self.assertEqual(files, self.hashes())

        with self.subTest("Gerät in der Hand"):
            self.assertNotIn("weggelassen", first.stdout)
            self.assertNotIn("wird gebaut", first.stdout)
            self.assertEqual(first.stdout.count("\n  Teile: Haut (1810 Punkte, Knochen Head, "), len(FIGURES))
            before = Path(self.tmp.name) / "ohne-geraet"
            shutil.copytree(self.out, before)
            self.check_gear(before)
            shutil.copytree(before, self.out, dirs_exist_ok=True)

        with self.subTest("Schrittlänge"):
            for sex, factor in (("man", 1.05), ("woman", 1.15)):
                rig = Pose.of(self.out, f"{sex}_casual").clips.extras
                self.assertEqual(set(rig), {"leg_factor", "stride_m", "clip_s"})
                self.assertAlmostEqual(rig["leg_factor"], factor, 3)
                self.assertAlmostEqual(rig["stride_m"]["Walk_Loop"], 1.30 * factor, 2)
                self.assertEqual(set(rig["stride_m"]), {"Walk_Loop"})
                self.assertAlmostEqual(rig["clip_s"]["Sitting_Exit"], 31 / 30, 3)
                self.assertAlmostEqual(rig["clip_s"]["Consume"], 45 / 30, 3)
                self.assertEqual(set(rig["clip_s"]), set(plan.ALL_CLIPS))
        with self.subTest("ohne Laufen"):
            # Die Bibliothek hat den Clip, das Ergebnis nicht.
            library = b"".join(p.read_bytes() for p in (good / "roh").rglob("UAL*.glb"))
            self.assertIn(b"Jog_Fwd_Loop", library)
            for sex in ("man", "woman"):
                self.assertNotIn(b"Jog_Fwd_Loop", (self.out / f"{sex}_clips.glb").read_bytes())

        with self.subTest("Farben, Seiten und Blick"):
            self.check_colors(good)
        with self.subTest("Posen"):
            self.check_poses()
        with self.subTest("Gelenke wie in der Bibliothek"):
            self.check_joints(good)
        with self.subTest("Stufen, Oberfläche und Gewichte"):
            self.check_meshes()
        with self.subTest("Prüfung der fertigen Datei"):
            self.check_tampered()

        with self.subTest("alle Fehler auf einmal"):
            bad = self.build(self.make("schlecht", "sohle", "knochen", "textur", "ruhepose", "gewichte", "outfit", "kaputt", "blick"))
            self.assertEqual(bad.returncode, 1)
            for text in (
                "man_suit: Knochen fehlen: Thumb3.R",
                "woman_punk: Material Shirt hat eine Textur statt einer Farbe (Base Color: TEX_IMAGE)",
                "woman_suit: andere Ruhepose als das erste Outfit, am meisten bei LowerLeg.L",
                "man_farmer: Punkte ohne Knochen",
                "woman_formal: Outfit „Formal“ nicht eindeutig gefunden, im Paket: Casual, Punk, Suit, Witch, Worker",
                "man_punk: ",
                "man_casual_2: blickt nicht nach −Z",
                "woman_worker: Materialien haben mehr als eine Farbe",
            ):
                self.assertIn("\n  " + text, bad.stdout)
            hints, errors = bad.stdout.split("\nFehler:\n")
            self.assert_soles(errors, "man_worker", {"Idle_Loop": -2.0, "Sitting_Idle_Loop": -2.0, "Sitting_Enter": -2.0, "Sitting_Exit": -2.0})
            self.assert_soles(self.soles_only(hints), "man_worker", {clip: -2.0 for clip in plan.ACTIVITY_CLIPS if clip != "Fixing_Kneeling"})
            self.assertIn("woman_worker: Materialien", hints)
            for name in ("man_casual:", "woman_casual:", "woman_worker:"):
                self.assertNotIn(name, errors)
        with self.subTest("weitere Fehler"):
            bad = self.build(self.make("schlecht-2", "einsinken", "naht", "verdreht", "bunt", "farben", "wurzel"))
            self.assertEqual(bad.returncode, 1)
            hints, errors = bad.stdout.split("\nFehler:\n")
            # Jeder Clip mit Grenze sinkt in einem einzigen Bild ein, und jeder fällt auf.
            # Tiefe wie SINK in make_packs.py, mal Beinfaktor.
            soles = {"Idle_Loop": 2, "Walk_Loop": 4, "Sitting_Enter": 2, "Sitting_Idle_Loop": 2, "Sitting_Exit": 4}
            extra = {"Fixing_Kneeling": 5, "Consume": 4, "Interact": 2, "PickUp_Table": 4}
            extra |= {"Idle_FoldArms_Loop": 2, "Idle_TalkingPhone_Loop": 2, "Idle_Talking_Loop": 2}
            for name in ("man_casual", "man_punk"):
                self.assert_soles(errors, name, {clip: -1.05 * cm for clip, cm in soles.items()})
                self.assert_soles(self.soles_only(hints), name, {clip: -1.05 * cm for clip, cm in extra.items()})
            hints = [line for line in hints.splitlines() if "auseinander" in line]
            self.assertEqual(len(hints), 2, "je Geschlecht einmal")
            self.assertRegex(hints[0], r"man_casual: Idle_Talking_Loop: Ende und Anfang liegen \d+,\d cm auseinander")
            for text in (
                "man_suit: andere Ruhepose als das erste Outfit, am meisten bei Chest: 0,0 cm, 5,0°",
                "man_farmer: 17 Farben, erlaubt sind 16",
                "woman_suit: Hemd hat eigene Vertexfarben, die nicht weiß sind",
                "woman_punk: 2 Wurzelknochen statt einem: Root, Zweit",
            ):
                self.assertIn("\n  " + text, bad.stdout)
        with self.subTest("Clip fehlt"):
            bad = self.build(self.make("ohne-clip", "clip"))
            self.assertEqual(bad.returncode, 1)
            self.assertIn("Clips: Clips fehlen: Sitting_Exit", bad.stdout)
            self.assertNotIn("für Tätigkeiten fehlen", bad.stdout)
        with self.subTest("nach Fehlern liegt noch der alte Stand"):
            self.assertEqual(files, self.hashes())

        with self.subTest("andere Maße fallen auf"):
            report = self.out / "masse.txt"
            report.write_text(report.read_text().replace("Knochen 61", "Knochen 60", 1))
            self.assertIn("Maße anders als beim vorigen Bau", self.build(good).stdout)

        with self.subTest("Knien im Stehen"):
            done = self.build(self.make("stehknien", "stehknien"))
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            lines = self.soles_only(done.stdout, "Knie").splitlines()
            self.assertEqual(len(lines), len(FIGURES), lines)
            for line in lines:
                self.assertRegex(line, r"Fixing_Kneeling: Knie \+\d+,\d cm neben dem Boden, erlaubt 5 cm")

        with self.subTest("ohne eine Geste wird trotzdem gebaut"):
            done = self.build(self.make("ohne-geste", "ohne-geste"))
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            hint = "Clips: für Tätigkeiten fehlen Consume, dabei stehen die Figuren nur. In den Paketen: "
            line = next(line for line in done.stdout.splitlines() if hint in line)
            self.assertIn("PickUp_Table", line)
            self.assertIn("Idle_FoldArms_Loop", line)
            clips = Pose.of(self.out, "man_casual").clips
            self.assertEqual({a["name"] for a in clips.json["animations"]}, set(plan.ALL_CLIPS) - {"Consume"})
            self.assertEqual(set(clips.extras["clip_s"]), set(plan.ALL_CLIPS) - {"Consume"})

    def check_gear(self, before):
        """Pistolen fallen weg, als stünden sie nicht im Paket. Was man sonst trägt, bleibt."""
        folder = self.make("geraet", "geraet")
        for path in ("man/**/Farmer.gltf", "man/**/Suit.gltf", "woman/**/Casual.gltf"):
            source = json.loads(next((folder / "roh").glob(path)).read_text())
            self.assertIn("Dark", {m["name"] for m in source["materials"]}, path)
        done = self.build(folder)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        report = (self.out / "masse.txt").read_text()
        gone, name = {}, None
        for figure, line in re.findall(r"\n(\w+) \(Ultimate|\n  weggelassen: (.*)", report):
            name = figure or name
            if line:
                gone.setdefault(name, []).append(line)
        alone = "starr an der rechten Hand, ohne Gegenstück"
        self.assertEqual(gone, {
            "man_farmer": [f"Requisit (16 Punkte, Knochen Wrist.R, Material Dark): {alone}"],
            "man_suit": [f"Haut (8 Punkte, Knochen Wrist.R, Material Dark): {alone}"],
            "woman_casual": ["SM_Pistol01 (16 Punkte, Knochen Wrist.R, Material Dark): Teil heißt „SM_Pistol01“"],
        })
        for text in (
            "Hut (8 Punkte, Knochen Head, Material Skin)",
            "Ohrring (8 Punkte, Knochen Head, Material Skin)",
            # Je Glied ein Kasten: 4 Finger, 3 Glieder, 2 Hände.
            "Finger (192 Punkte, Knochen Index2.L, Index2.R, Index3.L und 21 weitere, Material Skin)",
            "Handschuh (8 Punkte, Knochen Wrist.L, Material Skin)",
        ):
            self.assertIn(text, report)
        doubts = [line for line in report.splitlines() if line.endswith("wird gebaut")]
        self.assertEqual(doubts, [
            "  man_worker: Handschuh (8 Punkte, Knochen Wrist.L, Material Skin): "
            "nur an der linken Hand, ohne Gegenstück, aber nicht starr, wird gebaut"
        ])
        more = {"woman_punk": 2, "man_worker": 1, "woman_worker": 24}
        for name in FIGURES:
            self.assert_same_figure(before, name, 12 * more.get(name, 0))
        self.check_worn()

    def assert_same_figure(self, before, name, more):
        """Volle Stufe und Farben wie im Bau `before`, dazu `more` Dreiecke. Die Reihenfolge der
        Dreiecke würfelt schon make_packs.py, und mit ihr die gröberen Stufen."""
        shapes = []
        for folder in (before, self.out):
            figure = Pose.of(folder, name).figure
            prim = figure.primitive("lod0")
            corners = figure.array(prim["indices"])[:, 0].astype(int)
            keys = ("POSITION", "NORMAL", "COLOR_0", "JOINTS_0", "WEIGHTS_0")
            points = [tuple(map(tuple, row)) for row in zip(*(figure.array(prim["attributes"][k]).round(5) for k in keys))]
            triangles = [tuple(points[i] for i in corners[t : t + 3]) for t in range(0, len(corners), 3)]
            # Jedes Dreieck fängt bei seiner kleinsten Ecke an.
            shapes.append((figure, {min(t[i:] + t[:i] for i in range(3)) for t in triangles}, len(triangles)))
        (old, was, count), (new, now, total) = shapes
        self.assertEqual(new.extras, old.extras, name)
        self.assertEqual(new.json["materials"], old.json["materials"], name)
        self.assertEqual(total, count + more, name)
        self.assertEqual(len(was - now), 0, name)

    def check_worn(self):
        """Hut, Ohrring, Handschuh und Fingerglieder sind in der vollen Stufe."""
        import numpy as np

        def near(name, bone, offset, size):
            """Ecken im Kasten um einen Punkt neben dem Knochen, in Ruhe."""
            pose = Pose.of(self.out, name)
            at = pose.world(None, 0)[bone][:3, 3] + np.array(offset)
            return (np.abs(pose.points(None, 0) - at) < size).all(axis=1).sum()

        # Blick nach −Z: links ist −X. Kopf und Hut in Maßen aus make_packs.py, mal 1,15.
        head = 0.1 * 1.15
        self.assertGreaterEqual(near("woman_punk", "Head", (0, head + 0.13, 0), (0.15, 0.035, 0.15)), 8, "Hut")
        self.assertGreaterEqual(near("woman_punk", "Head", (-0.12, head - 0.03, 0), (0.012, 0.022, 0.012)), 8, "Ohrring")
        for side in ("L", "R"):
            for bone in ("Index2", "Middle3", "Ring4", "Pinky4"):
                self.assertGreaterEqual(near("woman_worker", f"{bone}.{side}", (0, 0, 0), (0.05, 0.01, 0.01)), 8, bone)
        weights = Pose.of(self.out, "man_worker").figure
        weights = -np.sort(-weights.array(weights.primitive("lod0")["attributes"]["WEIGHTS_0"]), axis=1)
        self.assertGreaterEqual((np.abs(weights - np.array([0.4, 0.3, 0.3, 0])).max(axis=1) < 1e-3).sum(), 8, "Handschuh")

    @staticmethod
    def soles_only(text, part="Sohle"):
        """Nur die Zeilen über Sohlen oder Knie neben dem Boden."""
        return "\n".join(line for line in text.splitlines() if re.match(rf"  \w+: \w+: {part}\b.* neben dem Boden", line))

    def assert_soles(self, errors, name, want):
        """Genau diese Clips verfehlen den Boden, auf 2 mm so weit wie eingebaut."""
        found = dict(re.findall(rf"^  {name}: (\w+): Sohle\D* ([-+][\d,]+) cm", errors, re.M))
        self.assertEqual(set(found), set(want), name)
        self.assertEqual(errors.count(f"\n  {name}: ") + errors.startswith(f"  {name}: "), len(want), errors)
        for clip, cm in found.items():
            self.assertAlmostEqual(float(cm.replace(",", ".")), want[clip], delta=0.2, msg=f"{name} {clip}")

    def check_colors(self, packs):
        import numpy as np

        source = next((packs / "roh/woman").rglob("Suit.gltf"))
        wanted = {m["name"]: m["pbrMetallicRoughness"].get("baseColorFactor", [1, 1, 1, 1])[:3] for m in json.loads(source.read_text())["materials"]}
        figure = Pose.of(self.out, "woman_suit").figure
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
            pose = Pose.of(self.out, name)
            for clip, time in (("Idle_Loop", 0.5), ("Walk_Loop", 0.4), ("Walk_Loop", 1.1), ("Sitting_Idle_Loop", 0.3), ("Sitting_Exit", 1.0), ("Fixing_Kneeling", 0.5), ("Interact", 0.4)):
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
            kneel = pose.world("Fixing_Kneeling", 0.5)
            self.assertLess(kneel["LowerLeg.L"][1, 3], 0.08, "Das linke Knie liegt am Boden")
            self.assertGreater(kneel["LowerLeg.R"][1, 3], 0.35, "das rechte ist aufgestellt")
            self.assertGreater(kneel["Foot.L"][2, 3], kneel["LowerLeg.L"][2, 3] + 0.3, "Der Unterschenkel zeigt nach hinten")
            self.assertGreater(kneel["Head"][1, 3] - kneel["Hips"][1, 3], 0.5, "Der Oberkörper bleibt aufrecht")
            # Gesten beginnen und enden im Stehen und heben dazwischen nur den rechten Arm.
            for clip, middle in (("Interact", 12), ("Consume", 22), ("PickUp_Table", 14)):
                ends = [pose.world(clip, t)["Wrist.R"] for t in (0, length_of(pose, clip))]
                np.testing.assert_allclose(ends[0], ends[1], atol=2e-3, err_msg=clip)
                self.assertGreater(abs(pose.world(clip, middle / 30)["Wrist.R"][1, 3] - ends[0][1, 3]), 0.2, clip)
            for clip in plan.ALL_CLIPS:
                self.assertTrue(np.isfinite(pose.points(clip, 0.2, "shadow")).all())

    def check_joints(self, packs):
        """Arme, Beine und Füße stehen wie in der Bibliothek, obwohl Ellbogen,
        Knie und Fußansatz der Figur in Ruhe woanders liegen."""
        import numpy as np

        # Die Bibliothek blickt nach +Z, die Figur nach −Z.
        turn = np.diag([-1.0, 1.0, -1.0])
        # FOOT_GAP aus make_packs.py, umgerechnet auf Y nach oben und Blick nach −Z.
        gap = np.array([0, 0, 0.04])
        library = {}
        for path in (packs / "roh").rglob("UAL*.glb"):
            pose = Pose(path, path)
            library |= {a["name"]: pose for a in pose.clips.json["animations"]}
        moments = [("Idle_Loop", 0), ("Sitting_Enter", 20), ("Sitting_Idle_Loop", 9), ("LayToIdle", 8)]
        moments += [("Fixing_Kneeling", 12), ("Consume", 20), ("PickUp_Table", 10), ("Idle_TalkingPhone_Loop", 5)]
        moments += [("Walk_Loop", f) for f in range(0, 41, 2)]
        unit = lambda v: v / np.linalg.norm(v)  # noqa: E731
        most_roll = 0
        for name, factor in (("man_casual", 1.05), ("man_farmer", 1.05), ("woman_punk", 1.15)):
            figure = Pose.of(self.out, name)
            rest = figure.world(None, 0)
            for clip, frame in moments:
                source, source_rest = library[clip].world(clip, frame / 30), library[clip].world(None, 0)
                now = figure.world(clip, frame / 30)

                def turned(bone):
                    return turn @ source[bone][:3, :3] @ source_rest[bone][:3, :3].T @ turn

                def aim(start, end):
                    return turn @ unit(source[end][:3, 3] - source[start][:3, 3])

                for side, s in (("L", "l"), ("R", "r")):
                    at = {b: now[f"{b}.{side}"][:3, 3] for b in ("UpperArm", "LowerArm", "Wrist", "UpperLeg", "LowerLeg", "Foot")}
                    foot = turned(f"foot_{s}")
                    most_roll = max(most_roll, np.degrees(np.arccos(np.clip((np.trace(foot) - 1) / 2, -1, 1))))
                    shin_end = at["Foot"] - foot @ (gap * factor)
                    where = f"{name} {clip} Bild {frame} {side}"
                    for got, want in (
                        (unit(at["LowerArm"] - at["UpperArm"]), aim(f"upperarm_{s}", f"lowerarm_{s}")),
                        (unit(at["Wrist"] - at["LowerArm"]), aim(f"lowerarm_{s}", f"hand_{s}")),
                        (unit(at["LowerLeg"] - at["UpperLeg"]), aim(f"thigh_{s}", f"calf_{s}")),
                        (unit(shin_end - at["LowerLeg"]), aim(f"calf_{s}", f"foot_{s}")),
                    ):
                        np.testing.assert_allclose(got, want, atol=2e-3, err_msg=where)
                    for bone, origin in ((f"Foot.{side}", f"foot_{s}"), (f"Wrist.{side}", f"hand_{s}"), ("Chest", "spine_03")):
                        got = now[bone][:3, :3] @ rest[bone][:3, :3].T
                        np.testing.assert_allclose(got, turned(origin), atol=2e-3, err_msg=f"{where} {bone}")
        self.assertGreater(most_roll, 25, "Beim Gehen rollt der Fuß ab")

    def check_meshes(self):
        import numpy as np

        for name in FIGURES:
            figure = Pose.of(self.out, name).figure
            for level, most in (("lod0", None), ("lod1", 2000), ("lod2", 600), ("shadow", 600)):
                prim = figure.primitive(level)
                corners = figure.array(prim["indices"])[:, 0].astype(int)
                if most:
                    self.assertLessEqual(len(corners) // 3, most, f"{name} {level}")
                    self.assertGreater(len(corners) // 3, most * 0.9, f"{name} {level}")
                # Kein Riss: Jede Kante hat zwei Dreiecke, Punkte am selben Ort zählen als einer.
                at = np.round(figure.array(prim["attributes"]["POSITION"]), 5)
                spot = np.unique(at, axis=0, return_inverse=True)[1].ravel()
                tri = spot[corners].reshape(-1, 3)
                edges = np.sort(np.vstack([tri[:, [0, 1]], tri[:, [1, 2]], tri[:, [2, 0]]]), axis=1)
                edges = edges[edges[:, 0] != edges[:, 1]]
                uses = np.unique(edges, axis=0, return_counts=True)[1]
                self.assertEqual((uses == 1).sum(), 0, f"{name} {level}: offene Kanten")
            look = figure.json["materials"]
            self.assertEqual(len(look), 1)
            # woman_worker hat 0,2, 0,8 und 0,9; das Hemd mit 0,8 ist am größten.
            self.assertAlmostEqual(look[0]["pbrMetallicRoughness"]["roughnessFactor"], 0.8, 3)
            # man_suit hat ein- und zweiseitige Materialien.
            self.assertEqual(look[0].get("doubleSided", False), name != "man_punk", name)
            # Die Brust hängt im Paket an fünf Knochen, die stärksten vier bleiben.
            weights = -np.sort(-figure.array(figure.primitive("lod0")["attributes"]["WEIGHTS_0"]), axis=1)
            want = np.array([0.4, 0.25, 0.15, 0.12]) / 0.92
            self.assertGreater((np.abs(weights - want).max(axis=1) < 1e-3).sum(), 100, name)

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

        def second_root(doc):
            root = node(doc, "Root")
            node(doc, plan.SKELETON)["children"].append(root["children"].pop())

        def many_colors(doc):
            palette = doc["scenes"][0]["extras"]["palette"]
            palette.extend({"name": f"X{i}", "color": [0.01 * i, 0, 1]} for i in range(17 - len(palette)))

        cases = {
            "17 Farben, erlaubt sind 16": many_colors,
            "2 Wurzelknochen statt einem": second_root,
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
