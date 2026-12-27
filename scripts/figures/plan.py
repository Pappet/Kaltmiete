"""Was gebaut wird: Outfits, Clips, Stufen und Grenzwerte.

Kommt ohne Blender aus, damit sich die Suche in den Paketen auch dort testen
lässt, wo Blender fehlt.
"""

import re
from dataclasses import dataclass
from pathlib import Path

FPS = 30

# Ausgabename -> Dateiname im Paket. „Beach“ fehlt vorläufig: Im Viertel ist
# Spätherbst (Frage an Peter).
OUTFITS = {
    "man": {
        "casual": "Casual",
        "casual_2": "Casual_2",
        "suit": "Suit",
        "worker": "Worker",
        "farmer": "Farmer",
        "punk": "Punk",
    },
    "woman": {
        "casual": "Casual",
        "formal": "Formal",
        "suit": "Suit",
        "worker": "Worker",
        "punk": "Punk",
    },
}

LIBRARIES = ("UAL1_Standard.glb", "UAL2_Standard.glb")

# Clip -> erlaubter Abstand des tiefsten Punkts vom Boden in Metern:
#   every:   gilt in jedem Bild, nach oben und unten
#   ends:    gilt im ersten und letzten Bild
#   knee:    so nah ist in jedem Bild auch ein Knie oder Schienbein am Boden
# Ohne diese Clips gibt es keine Figuren (gleiche Liste: `CLIPS` im
# Leser der Ansicht, crates/city_view/src/figures/read.rs).
# Niemand läuft, deshalb fehlt `Jog_Fwd_Loop` (Peter, 2026-12-27).
# Hinsetzen und Aufstehen beginnen und enden in Ruhe, dazwischen 3 cm. Liegen hat
# keine Sohle. Beim Abrollen sinkt der Fuß ein: An den elf Outfits gemessen sind es
# beim Gehen bis 3,4 cm, und so hat Peter Gehen und Sitzen abgenommen. Die Grenzwerte selbst
# sind vorläufig (Frage an Peter).
CLIPS = {
    "Idle_Loop": {"every": 0.01},
    "Walk_Loop": {"every": 0.04},
    "Sitting_Enter": {"ends": 0.01, "every": 0.03},
    "Sitting_Idle_Loop": {"every": 0.01},
    "Sitting_Exit": {"ends": 0.01, "every": 0.03},
    "LayToIdle": {},
}

# Clips für Tätigkeiten, Grenzen wie oben, aber wer sie verfehlt, bekommt nur einen
# Hinweis. Fehlt einer in den Paketen, ist auch das nur ein Hinweis: Die Ansicht zeigt bei dieser Tätigkeit dann `Idle_Loop`.
# Beim Knien trägt ein Fuß oder ein Knie. Gesten beginnen und enden im Stehen,
# dazwischen darf ein Fuß versetzt werden (vorläufig, Frage an Peter).
ACTIVITY_CLIPS = {
    "Fixing_Kneeling": {"every": 0.03, "knee": 0.05},
    "Consume": {"ends": 0.01, "every": 0.03},
    "Idle_FoldArms_Loop": {"every": 0.01},
    "Idle_TalkingPhone_Loop": {"every": 0.01},
    "Interact": {"ends": 0.01, "every": 0.03},
    "Idle_Talking_Loop": {"every": 0.01},
    "PickUp_Table": {"ends": 0.01, "every": 0.03},
}
ALL_CLIPS = CLIPS | ACTIVITY_CLIPS

# Diese wiederholt die Ansicht ohne Pause. Liegen erstes und letztes Bild
# irgendwo weiter auseinander (Meter), ruckt die Figur bei jeder Wiederholung.
SEAMLESS = ("Fixing_Kneeling", "Idle_FoldArms_Loop", "Idle_TalkingPhone_Loop", "Idle_Talking_Loop")
MAX_SEAM = 0.02

# Clips mit Schrittlänge, dazu das bekannte Maß der Bibliothek je Zyklus
# (Notiz 0054: 0,975 m/s über 1,333 s). Es eicht die Messung.
STRIDE_CLIPS = {"Walk_Loop": 1.30}

# Höchstzahl der Dreiecke je Stufe; None lässt das Original.
LEVELS = {"lod0": None, "lod1": 2000, "lod2": 600}
SHADOW = "shadow"
SHADOW_TRIANGLES = 600

SKELETON = "skeleton"
# Mehr nimmt die Ansicht nicht an.
MAX_JOINTS = 256
MAX_COLORS = 16

# Trägt ein Teil, sein Mesh oder sein Material eins davon als ganzes Wort im Namen, ist es
# eine Waffe. Niemand trägt eine (Peter, 2026-12-27).
# „gunmetal“ ist eine Farbe und fehlt mit Absicht.
WEAPONS = frozenset(
    "pistol pistols gun guns handgun handguns shotgun shotguns rifle rifles revolver revolvers "
    "weapon weapons sword swords knife knives axe axes".split()
)
FINGERS = ("Thumb", "Index", "Middle", "Ring", "Pinky")
SIDES = {"L": "linken", "R": "rechten"}
# So fest (Anteil am Gewicht) hängt jeder Punkt eines starren Stücks an einem Knochen.
RIGID = 0.99
# So weit (Meter) darf ein Gegenstück an der anderen Hand von der gespiegelten Stelle abweichen.
MIRROR = 0.02
# So weit (Anteil am größeren) dürfen sich beide in der Zahl der Punkte unterscheiden.
TWIN_POINTS = 0.05


class Problem(Exception):
    """Ein Fehler, den der Bericht in einem Satz nennt."""


def simple(name):
    return "".join(c for c in name.casefold() if c.isalnum())


def find_file(folder, name):
    """Genau diese Datei irgendwo im entpackten Paket."""
    hits = sorted(Path(folder).rglob(name), key=lambda p: (len(p.parts), str(p)))
    if not hits:
        found = sorted(p.name for p in Path(folder).rglob("*.gl*"))
        raise Problem(f"{name} fehlt im Paket, gefunden: {', '.join(found) or 'keine glTF-Datei'}")
    return hits[0]


def find_outfit(folder, wanted, siblings):
    """Die glTF-Datei eines Outfits.

    Zuerst zählt der genaue Name (ohne Groß-/Kleinschreibung und Trennzeichen),
    sonst die einzige Datei, die so anfängt und keinem anderen Outfit gehört.
    """
    files = [p for p in Path(folder).rglob("*") if p.suffix.lower() == ".gltf" and p.is_file()]
    files.sort(key=lambda p: (len(p.parts), str(p)))
    exact = [p for p in files if simple(p.stem) == simple(wanted)]
    if exact:
        return exact[0]
    taken = {simple(s) for s in siblings}
    close = [p for p in files if simple(p.stem).startswith(simple(wanted)) and simple(p.stem) not in taken]
    if len({simple(p.stem) for p in close}) == 1:
        return close[0]
    names = ", ".join(sorted({p.stem for p in files})) or "keine glTF-Datei"
    raise Problem(f"Outfit „{wanted}“ nicht eindeutig gefunden, im Paket: {names}")


def sole_problems(clip, lows, knees=()):
    """Verstöße gegen die Grenzen aus ALL_CLIPS. `lows`: tiefster Punkt je Bild,
    `knees`: tiefster Punkt der Beine ohne Füße je Bild, nur bei Clips mit `knee`."""
    limits = ALL_CLIPS[clip]
    checks = []
    if "every" in limits:
        checks.append((lows, limits["every"], "Sohle"))
    if "ends" in limits:
        checks.append(([lows[0], lows[-1]], limits["ends"], "Sohle am Anfang oder Ende"))
    if "knee" in limits:
        checks.append((knees, limits["knee"], "Knie"))
    out = []
    for values, limit, what in checks:
        worst = max(values, key=abs)
        # Auf Millimeter, damit Bericht und Urteil dieselbe Zahl benutzen.
        if round(abs(worst), 3) > limit:
            cm = f"{worst * 100:+.1f}".replace(".", ",")
            out.append(f"{clip}: {what} {cm} cm neben dem Boden, erlaubt {limit * 100:.0f} cm")
    return out


@dataclass
class Piece:
    """Ein zusammenhängendes Stück eines Teils in Ruhepose (Meter, links und rechts auf X)."""

    part: str
    mesh: str
    materials: tuple
    points: int
    center: tuple
    # Knochen -> Punkte, für die er der stärkste ist.
    bones: dict
    # Kleinster Anteil, den der stärkste Knochen an einem Punkt hat.
    held: float

    @property
    def bone(self):
        """Der Knochen mit den meisten Punkten."""
        return max(sorted(self.bones), key=self.bones.get)

    @property
    def hand(self):
        """„L“ oder „R“, wenn jeder Punkt vor allem an dieser Hand hängt."""
        hands = {hand_of(bone) for bone in self.bones}
        return hands.pop() if len(hands) == 1 else None

    @property
    def rigid(self):
        return len(self.bones) == 1 and self.held >= RIGID


def hand_of(bone):
    """Seite, wenn der Knochen zu Hand oder Fingern gehört, sonst None."""
    name, _, side = bone.partition(".")
    return side if side in SIDES and (name == "Wrist" or name.rstrip("0123456789") in FINGERS) else None


def weapon(name):
    """Das Waffenwort in einem Namen. Wörter enden an allem, was kein Buchstabe ist, und vor
    großen Buchstaben im Wort: „SM_Pistol01“ und „HandGun“ sind Waffen, „Gundula“ nicht."""
    words = re.findall(r"[A-ZÄÖÜ]+(?![a-zäöüß])|[A-ZÄÖÜ]?[a-zäöüß]+", name)
    return next((word for word in words if word.lower() in WEAPONS), None)


def has_twin(piece, pieces):
    """Gibt es dasselbe Stück gespiegelt an der anderen Hand?"""
    x, y, z = piece.center
    return any(
        other.hand not in (None, piece.hand)
        and abs(other.points - piece.points) <= TWIN_POINTS * max(other.points, piece.points)
        and sum((a - b) ** 2 for a, b in zip(other.center, (-x, y, z))) <= MIRROR**2
        for other in pieces
    )


def sort_out(pieces):
    """Je Stück der ganzen Figur (Grund zum Weglassen, Zweifel), beide None bei einem
    gewöhnlichen Körperteil. Mit Zweifel wird gebaut, der Bericht nennt ihn."""
    out = []
    for piece in pieces:
        named = [f"{kind} heißt „{name}“" for kind, name in (("Teil", piece.part), ("Mesh", piece.mesh)) if weapon(name)]
        painted = [name for name in piece.materials if weapon(name)]
        alone = piece.hand and not has_twin(piece, pieces)
        where = f"an der {SIDES[piece.hand]} Hand, ohne Gegenstück" if alone else ""
        drop = doubt = None
        if named:
            drop = named[0]
        elif painted and (piece.hand or len(painted) == len(piece.materials)):
            drop = f"Material heißt „{painted[0]}“"
        elif alone and piece.rigid:
            drop = f"starr {where}"
        elif painted:
            # Sonst ginge der Körper mit, wenn die Waffe an ihm festgewachsen ist.
            doubt = f"Material heißt „{painted[0]}“, hängt aber mit anderem zusammen"
        elif alone:
            doubt = f"nur {where}, aber nicht starr"
        out.append((drop, doubt))
    return out
