//! Grundtexturen, Schichtstapel, Auflagen und Umgebungsquellen (Notiz 0069).
//!
//! Reine Ansichtsdaten aus `assets/materials/materials.ron`. Sie gehören bewusst nicht zur
//! [`crate::Registry`]: Die Prüfsumme des Contents zählt jede RON-Datei unter `content/`, und
//! ein anderer Rostton darf keinen Spielstand ungültig machen.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::ContentError;

/// Farbtöne je Rampe, von dunkel nach hell.
pub const RAMP_STEPS: usize = 6;
/// So viele Schichten fasst ein Stapel im Shader.
pub const MAX_LAYERS: usize = 6;
/// So viele Auflagen kennt der Shader.
pub const MAX_OVERLAYS: usize = 8;
/// Mehr Auflagen mit eigener Farbe passen nicht in ein Byte je Texel (`city_materials`).
pub const MAX_COLORED_OVERLAYS: usize = 4;

/// Wert bei Zustand 1 (gut) und 0 (verfallen).
pub type Aging = (f32, f32);

/// Mischt ein Wertepaar nach dem Zustand (1 = gut, 0 = verfallen).
///
/// Verfall beginnt langsam und wird schneller: Bei halbem Zustand ist erst ein Viertel des
/// Wegs zum schlechten Wert zurückgelegt.
pub fn aged((good, bad): Aging, condition: f32) -> f32 {
    let decay = (1.0 - condition.clamp(0.0, 1.0)).powi(2);
    good + (bad - good) * decay
}

/// Muster einer Grundtextur; die Formeln stehen in `city_materials::pattern`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Pattern {
    Brick,
    PlasterRough,
    PlasterSmooth,
    Paint,
    Slabs,
    Sand,
    RoofTiles,
    Battens,
    Cobbles,
    Asphalt,
    RoofingFelt,
    Boards,
    Tiles,
    WallTiles,
    Checker,
    Linoleum,
    Parquet,
    Carpet,
    Terrazzo,
    Woodchip,
    Flowers,
    Stripes,
    Panels,
    Grass,
    Leaves,
    Grain,
    Weave,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureDef {
    pub pattern: Pattern,
    pub ramp: String,
    /// Rampe der Fugen und Lücken.
    #[serde(default)]
    pub joint: Option<String>,
}

/// Verteilung einer Auflage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Noise {
    /// Flecken.
    Patch,
    /// Läufer nach unten.
    Streak,
    /// Linien von einem Texel Breite.
    Crack,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayDef {
    pub noise: Noise,
    /// 0 = große Flecken, 1 = kleinteilig.
    #[serde(default)]
    pub fineness: f32,
    /// Überdeckt mit dieser Rampe; ohne sie ändert `shade` nur die Helligkeit.
    #[serde(default)]
    pub ramp: Option<String>,
    /// Stufen heller (+) oder dunkler (−).
    #[serde(default)]
    pub shade: f32,
    /// Rauheit, wo die Auflage liegt; ohne Angabe bleibt die des Materials.
    #[serde(default)]
    pub roughness: Option<f32>,
}

/// Wie eine Schicht verschwindet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Breaks {
    /// Bröckelt an beliebigen Texeln.
    #[default]
    Crumble,
    /// Es fehlen ganze Stücke des Musters (Dachziegel, Platte).
    Piece,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerDef {
    pub texture: String,
    /// Andere Farbe für dieselbe Textur.
    #[serde(default)]
    pub ramp: Option<String>,
    /// 0 = Haut, 1 = dick; bestimmt Licht und Schatten der Bruchkante.
    #[serde(default)]
    pub thickness: f32,
    /// Anteil, der fehlt.
    #[serde(default)]
    pub wear: Aging,
    #[serde(default)]
    pub fineness: f32,
    #[serde(default)]
    pub breaks: Breaks,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceDef {
    /// Von unten nach oben.
    pub layers: Vec<LayerDef>,
    #[serde(default)]
    pub overlays: BTreeMap<String, Aging>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropDef {
    /// Grundtextur, die nur die Helligkeit ändert (Maserung, Gewebe), und ihre Stärke.
    #[serde(default)]
    pub texture: Option<(String, f32)>,
    /// Die Textur läuft an senkrechten Flächen hochkant, wie die Maserung einer Tür.
    #[serde(default)]
    pub upright: bool,
    #[serde(default)]
    pub overlays: BTreeMap<String, Aging>,
}

/// Wohin eine Quelle wirkt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum SourceShape {
    /// Ringsum.
    Around,
    /// Nach unten, etwa Wasser unter einer Fensterbank.
    Below,
    /// Nach oben, etwa Ruß über einem Heizkörper.
    Above,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDef {
    pub shape: SourceShape,
    /// Reichweite in Metern.
    pub reach: f32,
    #[serde(default)]
    pub wear: f32,
    #[serde(default)]
    pub effects: BTreeMap<String, f32>,
}

/// Baufläche und ihr Zustand (1 = gut, 0 = verfallen).
pub type Finish = (String, f32);

/// Wand eines Raums, auf Wunsch unten mit Sockel (Vertäfelung, Fliesen, Ölfarbe).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallFinish {
    pub wall: Finish,
    /// Baufläche, Zustand und Höhe des Sockels über dem Boden in Metern.
    #[serde(default)]
    pub dado: Option<(String, f32, f32)>,
}

/// Auswahl für eine Raumart. Jede Wohnung bekommt aus jeder Liste einen Eintrag.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomFinish {
    pub floors: Vec<Finish>,
    pub walls: Vec<WallFinish>,
    pub ceilings: Vec<Finish>,
}

/// Welche Baufläche wo im Viertel liegt.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistrictFinish {
    pub street: Finish,
    pub sidewalk: Finish,
    pub roof: Finish,
    /// Reihum nach der Reihenfolge der Häuser im Grundriss.
    pub facades: Vec<Finish>,
    pub courtyard: Finish,
    /// Gelände rund um das Viertel.
    pub ground: Finish,
    pub stairs: Finish,
    /// Zustand eines Möbels, das in der Simulation noch ganz in Ordnung ist. Sein eigener
    /// Zustand kommt als Faktor dazu.
    pub furniture: f32,
    /// Zustand von Kulisse im Freien, auch der Tram. Drinnen gilt für sie `furniture` mal der
    /// Faktor aus `units`.
    pub outside: f32,
    /// Zustand der Türen, Zargen und Fensterrahmen, dazu der Faktor aus `units`.
    pub doors: f32,
    /// Nach Raumart (`RoomDef::kind`); "" gilt für alle übrigen.
    pub rooms: BTreeMap<String, RoomFinish>,
    /// Faktor auf den Zustand aller Räume einer Wohnung, nach ihrer Id.
    #[serde(default)]
    pub units: BTreeMap<String, f32>,
}

impl DistrictFinish {
    pub fn room(&self, kind: &str) -> Option<&RoomFinish> {
        self.rooms.get(kind).or_else(|| self.rooms.get(""))
    }
}

/// Inhalt von `assets/materials/materials.ron`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename = "Materials", deny_unknown_fields)]
pub struct MaterialsDef {
    pub ramps: BTreeMap<String, [String; RAMP_STEPS]>,
    pub textures: BTreeMap<String, TextureDef>,
    pub overlays: BTreeMap<String, OverlayDef>,
    pub surfaces: BTreeMap<String, SurfaceDef>,
    pub props: BTreeMap<String, PropDef>,
    pub sources: BTreeMap<String, SourceDef>,
    pub district: DistrictFinish,
}

/// `rrggbb` als sRGB-Bytes.
pub fn parse_color(hex: &str) -> Option<[u8; 3]> {
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b])
}

impl MaterialsDef {
    /// Liest und prüft die Datei.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ContentError> {
        let path = path.as_ref();
        let invalid = |reason: String| ContentError::Invalid {
            id: path.display().to_string(),
            reason,
        };
        let text = std::fs::read_to_string(path).map_err(|e| invalid(e.to_string()))?;
        let def: Self = ron::from_str(&text).map_err(|e| invalid(e.to_string()))?;
        match def.problems() {
            p if p.is_empty() => Ok(def),
            p => Err(invalid(p.join("; "))),
        }
    }

    /// Eigenschaften eines Modellmaterials: der längste Schlüssel, der im Namen vorkommt.
    pub fn prop(&self, name: &str) -> Option<&PropDef> {
        self.props.get(self.prop_key(name)?)
    }

    /// Der Schlüssel hinter [`Self::prop`].
    pub fn prop_key(&self, name: &str) -> Option<&str> {
        let keys = self.props.keys().filter(|key| name.contains(*key));
        keys.max_by_key(|key| key.len()).map(String::as_str)
    }

    /// Alles, was nicht zusammenpasst.
    fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let share = |v: f32| (0.0..=1.0).contains(&v);
        for (id, ramp) in &self.ramps {
            for color in ramp.iter().filter(|c| parse_color(c).is_none()) {
                out.push(format!("ramps.{id}: „{color}“ ist keine Farbe rrggbb"));
            }
        }
        let mut ramp = |at: String, id: Option<&String>| {
            if let Some(id) = id.filter(|id| !self.ramps.contains_key(*id)) {
                out.push(format!("{at}: Rampe „{id}“ fehlt"));
            }
        };
        for (id, t) in &self.textures {
            ramp(format!("textures.{id}"), Some(&t.ramp));
            ramp(format!("textures.{id}"), t.joint.as_ref());
        }
        for (id, o) in &self.overlays {
            ramp(format!("overlays.{id}"), o.ramp.as_ref());
        }
        for (id, s) in &self.surfaces {
            for layer in &s.layers {
                ramp(format!("surfaces.{id}"), layer.ramp.as_ref());
            }
        }
        let colored = self.overlays.values().filter(|o| o.ramp.is_some());
        if colored.count() > MAX_COLORED_OVERLAYS {
            out.push(format!(
                "overlays: höchstens {MAX_COLORED_OVERLAYS} mit eigener Rampe"
            ));
        }
        if self.overlays.len() > MAX_OVERLAYS {
            out.push(format!("overlays: höchstens {MAX_OVERLAYS}"));
        }
        for (id, o) in &self.overlays {
            if !share(o.fineness) || !o.shade.is_finite() || !o.roughness.is_none_or(share) {
                out.push(format!("overlays.{id}: Wert außerhalb des Bereichs"));
            }
        }
        for (id, s) in &self.surfaces {
            if !(1..=MAX_LAYERS).contains(&s.layers.len()) {
                out.push(format!("surfaces.{id}: 1 bis {MAX_LAYERS} Schichten"));
            }
            for l in &s.layers {
                if !self.textures.contains_key(&l.texture) {
                    out.push(format!("surfaces.{id}: Textur „{}“ fehlt", l.texture));
                }
                if ![l.thickness, l.wear.0, l.wear.1, l.fineness]
                    .into_iter()
                    .all(share)
                {
                    out.push(format!("surfaces.{id}.{}: Werte nur 0 bis 1", l.texture));
                }
            }
        }
        for (id, p) in &self.props {
            if let Some((texture, strength)) = &p.texture
                && (!self.textures.contains_key(texture) || !share(*strength))
            {
                out.push(format!(
                    "props.{id}: Textur „{texture}“ fehlt oder Stärke falsch"
                ));
            }
        }
        let surfaces = self.surfaces.iter().map(|(id, s)| (id, &s.overlays));
        let props = self.props.iter().map(|(id, p)| (id, &p.overlays));
        for (id, overlays) in surfaces.chain(props) {
            for (overlay, aging) in overlays {
                if !self.overlays.contains_key(overlay) {
                    out.push(format!("„{id}“: Auflage „{overlay}“ fehlt"));
                }
                if !share(aging.0) || !share(aging.1) {
                    out.push(format!("„{id}“.{overlay}: Werte nur 0 bis 1"));
                }
            }
        }
        let d = &self.district;
        if d.facades.is_empty() {
            out.push("district.facades: mindestens eine".into());
        }
        if !d.rooms.contains_key("") {
            out.push("district.rooms: Eintrag \"\" für alle übrigen fehlt".into());
        }
        if !share(d.furniture) || !share(d.doors) {
            out.push("district: Zustand der Möbel und Türen nur 0 bis 1".into());
        }
        let mut used = vec![&d.street, &d.sidewalk, &d.roof];
        used.extend([&d.courtyard, &d.ground, &d.stairs]);
        used.extend(&d.facades);
        let mut dados = Vec::new();
        for (kind, room) in &d.rooms {
            if room.floors.is_empty() || room.walls.is_empty() || room.ceilings.is_empty() {
                out.push(format!("district.rooms.{kind}: leere Liste"));
            }
            used.extend(room.floors.iter().chain(&room.ceilings));
            used.extend(room.walls.iter().map(|w| &w.wall));
            for (id, condition, height) in room.walls.iter().filter_map(|w| w.dado.as_ref()) {
                dados.push((id.clone(), *condition));
                if !(*height > 0.0 && *height <= 3.0) {
                    out.push(format!("district.rooms.{kind}: Sockel nur bis 3 m"));
                }
            }
        }
        for (id, factor) in d.units.iter().filter(|(_, f)| !share(**f)) {
            out.push(format!("district.units.{id}: {factor} ist nicht 0 bis 1"));
        }
        for (id, condition) in used.into_iter().chain(&dados) {
            if !self.surfaces.contains_key(id) || !share(*condition) {
                out.push(format!("district: „{id}“ fehlt oder Zustand nicht 0 bis 1"));
            }
        }
        for (id, s) in &self.sources {
            if !(s.reach > 0.0 && s.reach <= 20.0) || !share(s.wear) {
                out.push(format!("sources.{id}: Reichweite oder Abtrag ungültig"));
            }
            for (overlay, &v) in &s.effects {
                if !self.overlays.contains_key(overlay) || !share(v) {
                    out.push(format!("sources.{id}: Wirkung „{overlay}“ ungültig"));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> MaterialsDef {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap()
    }

    #[test]
    fn shipped_file_is_valid() {
        let def = shipped();
        assert_eq!(def.surfaces["altbau_wall"].layers.len(), 5);
        assert_eq!(def.surfaces["tiled_roof"].layers.len(), 2);
    }

    #[test]
    fn longest_key_wins_and_empty_key_is_fallback() {
        let def = shipped();
        assert!(def.prop("cast_iron").unwrap().overlays.contains_key("rust"));
        assert!(
            def.prop("enamel_white")
                .unwrap()
                .overlays
                .contains_key("chips")
        );
        // Holz rostet nicht.
        assert!(!def.prop("oak_wood").unwrap().overlays.contains_key("rust"));
    }

    #[test]
    fn dangling_names_and_bad_numbers_are_reported() {
        let mut def = shipped();
        def.surfaces.get_mut("sidewalk").unwrap().layers[0].texture = "lava".into();
        def.sources.get_mut("stove").unwrap().reach = f32::NAN;
        def.ramps.get_mut("rust").unwrap()[0] = "äbc".into();
        def.props.get_mut("wood").unwrap().texture = Some(("samt".into(), 0.5));
        def.district.roof.0 = "stroh".into();
        def.district.rooms.get_mut("bath").unwrap().floors.clear();
        def.district.rooms.get_mut("cellar").unwrap().walls[0].dado =
            Some(("marmor".into(), 0.5, 9.0));
        let text = def.problems().join("\n");
        for part in [
            "lava",
            "sources.stove",
            "ramps.rust",
            "stroh",
            "rooms.bath",
            "marmor",
            "samt",
            "bis 3 m",
        ] {
            assert!(text.contains(part), "{part} fehlt in {text}");
        }
    }

    #[test]
    fn condition_mixes_between_good_and_bad() {
        assert!((aged((0.1, 0.5), 1.0) - 0.1).abs() < 1e-6);
        assert_eq!(aged((0.1, 0.5), 0.0), 0.5);
        assert!((aged((0.1, 0.5), 0.5) - 0.2).abs() < 1e-6);
    }
}
