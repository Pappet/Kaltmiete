"""Was gebaut wird: Outfits, Clips, Stufen und Grenzwerte.

Kommt ohne Blender aus, damit sich die Suche in den Paketen auch dort testen
lässt, wo Blender fehlt.
"""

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
#   deepest: gilt nur für den tiefsten Punkt des ganzen Clips
# Hinsetzen und Aufstehen beginnen und enden in Ruhe, dazwischen gilt das Maß
# fürs Gehen. Laufen hat eine Flugphase, Liegen keine Sohle (vorläufig, Frage
# an Peter).
CLIPS = {
    "Idle_Loop": {"every": 0.01},
    "Walk_Loop": {"every": 0.03},
    "Jog_Fwd_Loop": {"deepest": 0.03},
    "Sitting_Enter": {"ends": 0.01, "every": 0.03},
    "Sitting_Idle_Loop": {"every": 0.01},
    "Sitting_Exit": {"ends": 0.01, "every": 0.03},
    "LayToIdle": {},
}

# Clips mit Schrittlänge, dazu das bekannte Maß der Bibliothek je Zyklus
# (Notiz 0054: 0,975 m/s über 1,333 s). Es eicht die Messung.
STRIDE_CLIPS = {"Walk_Loop": 1.30, "Jog_Fwd_Loop": None}

# Höchstzahl der Dreiecke je Stufe; None lässt das Original.
LEVELS = {"lod0": None, "lod1": 2000, "lod2": 600}
SHADOW = "shadow"
SHADOW_TRIANGLES = 600

SKELETON = "skeleton"
# Mehr nimmt die Ansicht nicht an.
MAX_JOINTS = 256
MAX_COLORS = 16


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


def sole_problems(clip, lows):
    """Verstöße gegen die Grenzen aus CLIPS. `lows`: tiefster Punkt je Bild."""
    limits = CLIPS[clip]
    checks = []
    if "every" in limits:
        checks.append((lows, limits["every"], ""))
    if "ends" in limits:
        checks.append(([lows[0], lows[-1]], limits["ends"], " am Anfang oder Ende"))
    if "deepest" in limits:
        checks.append(([min(lows)], limits["deepest"], ""))
    out = []
    for values, limit, where in checks:
        worst = max(values, key=abs)
        # Auf Millimeter, damit Bericht und Urteil dieselbe Zahl benutzen.
        if round(abs(worst), 3) > limit:
            cm = f"{worst * 100:+.1f}".replace(".", ",")
            out.append(f"{clip}: Sohle{where} {cm} cm neben dem Boden, erlaubt {limit * 100:.0f} cm")
    return out
