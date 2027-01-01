//! Kulisse: Props ohne Funktion (Notiz 0075).
//!
//! `content/decor/props.ron` ist der Katalog mit den Maßen aller Props, erzeugt von
//! `scripts/measure-props.py`. Was wo steht, sagen die Dateien unter
//! `content/decor/<viertel>/`, eine je Raumgruppe; der Name ist frei, es zählen alle.
//!
//! Kulisse ist kein Objekt der Simulation. Hier werden nur Verweise und Werte geprüft; Platz
//! und Wege prüft `city_graybox`.

use crate::district::{PoseDef, meters_as_mm};
use crate::objects::MIN_FOOTPRINT_SIDE_MM;
use crate::registry::{ContentError, Registry, display_path, read_ron, sorted_ron_files};
use crate::validator::{Issues, Rule};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Ordner der Kulisse unter `content/`.
const DIR: &str = "decor";
/// Der Katalog.
const PROPS: &str = "decor/props.ron";
/// Höher ist nichts, durch das man hindurchgeht (mm). Vorläufig, Frage an Peter.
pub const MAX_ON_FLOOR_MM: i32 = 300;

/// Inhalt von `content/decor/props.ron`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropsFile {
    pub props: Vec<Prop>,
}

/// Ein Prop aus dem Katalog.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    pub id: String,
    /// Pfad des GLB unter `assets/`.
    pub model: String,
    /// Hüllquader des Modells (mm; x Breite, y Höhe, z Tiefe, Vorderseite +z). Im RON in
    /// Metern.
    #[serde(rename = "min", deserialize_with = "corner")]
    pub min_mm: [i32; 3],
    #[serde(rename = "max", deserialize_with = "corner")]
    pub max_mm: [i32; 3],
    /// Standfläche `[x0, z0, x1, z1]` (mm), wenn das Prop erst über Kopfhöhe ausladend wird,
    /// etwa ein Baum. Im Weg ist dann nur sie.
    #[serde(rename = "foot", default, deserialize_with = "foot")]
    pub foot_mm: Option<[i32; 4]>,
}

/// Ecke im RON in Metern.
fn corner<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[i32; 3], D::Error> {
    #[derive(Deserialize)]
    struct Corner(
        #[serde(with = "meters_as_mm")] i32,
        #[serde(with = "meters_as_mm")] i32,
        #[serde(with = "meters_as_mm")] i32,
    );
    let Corner(x, y, z) = Corner::deserialize(deserializer)?;
    Ok([x, y, z])
}

/// Standfläche im RON in Metern.
fn foot<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<[i32; 4]>, D::Error> {
    #[derive(Deserialize)]
    struct Foot(
        #[serde(with = "meters_as_mm")] i32,
        #[serde(with = "meters_as_mm")] i32,
        #[serde(with = "meters_as_mm")] i32,
        #[serde(with = "meters_as_mm")] i32,
    );
    let foot = Option::<Foot>::deserialize(deserializer)?;
    Ok(foot.map(|Foot(x0, z0, x1, z1)| [x0, z0, x1, z1]))
}

/// Inhalt einer Datei unter `content/decor/<viertel>/`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecorFile {
    pub decor: Vec<DecorDef>,
    /// Strecke der Tram; höchstens eine Datei je Viertel nennt sie.
    #[serde(default)]
    pub tram: Option<Tram>,
}

/// Strecke und Fahrplan der Tram (Notiz 0087). Nur Ansicht, die Simulation kennt die Tram als
/// Kante mit fester Fahrzeit. Sie fährt auf einer Geraden nach Osten, Maße im RON in Metern.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tram {
    /// Modell im Katalog, Vorderseite +z.
    pub prop: String,
    /// Ort im Viertel, an dem sie hält.
    pub stop: String,
    /// Gleismitte im Grundriss.
    #[serde(rename = "y", with = "meters_as_mm")]
    pub y_mm: i32,
    /// Wagenmitte beim Erscheinen, am Halt und beim Verschwinden.
    #[serde(rename = "from", with = "meters_as_mm")]
    pub from_mm: i32,
    #[serde(rename = "halt", with = "meters_as_mm")]
    pub halt_mm: i32,
    #[serde(rename = "to", with = "meters_as_mm")]
    pub to_mm: i32,
    /// Mitte der Türen vor der Wagenmitte, in Fahrtrichtung positiv.
    #[serde(deserialize_with = "meters_list")]
    pub doors: Vec<i32>,
    /// Hier geht man zwischen Haltestelle und Tür über den Bordstein (x, y).
    #[serde(deserialize_with = "point")]
    pub curb: [i32; 2],
    /// Woraus sie an den Straßenenden kommt und worin sie verschwindet.
    pub gate: Gate,
    /// Wann sie auch ohne Fahrgäste fährt; der erste passende Eintrag gilt.
    pub timetable: Vec<Service>,
}

/// Durchfahrt an beiden Enden der Strecke, Vorderseite zur Straße. Sie steht hinter dem Rand des
/// Viertels, gehört zu keinem Ort und ist nur Bild.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    pub prop: String,
    /// Vorderkante (x) im Westen und im Osten.
    #[serde(rename = "west", with = "meters_as_mm")]
    pub west_mm: i32,
    #[serde(rename = "east", with = "meters_as_mm")]
    pub east_mm: i32,
}

/// Fahrten alle `every` Minuten, Uhrzeiten als `(Stunde, Minute)`, `until` zählt nicht mehr dazu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub from: (u16, u16),
    pub until: (u16, u16),
    pub every: u16,
}

impl Service {
    /// Beginn und Ende in Minuten seit Mitternacht.
    pub fn span(&self) -> [u16; 2] {
        [self.from, self.until].map(|(h, m)| h * 60 + m)
    }
}

/// Maße im RON in Metern, im Speicher in mm.
fn meters_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<i32>, D::Error> {
    let all = Vec::<f64>::deserialize(deserializer)?;
    if all.iter().any(|m| !m.is_finite() || m.abs() > 1_000.0) {
        return Err(serde::de::Error::custom(
            "Maß nicht endlich oder über 1000 m",
        ));
    }
    Ok(all.iter().map(|m| (m * 1_000.0).round() as i32).collect())
}

/// Punkt im Grundriss, im RON in Metern.
fn point<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[i32; 2], D::Error> {
    #[derive(Deserialize)]
    struct Point(
        #[serde(with = "meters_as_mm")] i32,
        #[serde(with = "meters_as_mm")] i32,
    );
    let Point(x, y) = Point::deserialize(deserializer)?;
    Ok([x, y])
}

/// Wand eines Orts, nach der Himmelsrichtung, in der sie liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallSide {
    North,
    East,
    South,
    West,
}

/// Ein Stück Kulisse. Maße im RON in Metern, `rot` in Grad gegen den Uhrzeigersinn von oben
/// wie bei [`PoseDef`]. Varianten nur anhängen.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum DecorDef {
    /// Auf oder in einem Möbel: `x`, `y` (Höhe) und `z` vom Ursprung des Möbels, die
    /// Vorderseite liegt bei +z. `rot` dreht gegen das Möbel, jedes ganze Grad geht.
    OnObject {
        prop: String,
        object: String,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        #[serde(rename = "z", with = "meters_as_mm")]
        z_mm: i32,
        #[serde(default)]
        rot: u16,
    },
    /// An der Wand, Rückseite bündig. `along` ist die Mitte im Grundriss: x an Nord- und
    /// Südwand, y an Ost- und Westwand. `height`: Unterkante über dem Boden.
    OnWall {
        prop: String,
        room: String,
        wall: WallSide,
        #[serde(rename = "along", with = "meters_as_mm")]
        along_mm: i32,
        #[serde(rename = "height", with = "meters_as_mm")]
        height_mm: i32,
    },
    /// Unter der Decke, Oberkante bündig. `rot` nur in Vierteldrehungen.
    OnCeiling {
        prop: String,
        room: String,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        #[serde(default)]
        rot: u16,
    },
    /// Flach oder klein auf dem Boden, höchstens [`MAX_ON_FLOOR_MM`] hoch: Man geht
    /// hindurch. Lage im Grundriss wie [`PoseDef`], `rot` in ganzen Grad.
    OnFloor {
        prop: String,
        room: String,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        #[serde(default)]
        rot: u16,
    },
    /// Frei stehend und im Weg wie ein Möbel. `rot` nur in Vierteldrehungen.
    Standing {
        prop: String,
        room: String,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        #[serde(default)]
        rot: u16,
    },
    /// Flach wie [`Self::OnFloor`] und trotzdem im Weg: Niemand geht hinüber, die Tram fährt
    /// darüber (Notiz 0087). `rot` nur in Vierteldrehungen.
    Barred {
        prop: String,
        room: String,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        #[serde(default)]
        rot: u16,
    },
}

impl DecorDef {
    /// ID im Katalog.
    pub fn prop(&self) -> &str {
        match self {
            DecorDef::OnObject { prop, .. }
            | DecorDef::OnWall { prop, .. }
            | DecorDef::OnCeiling { prop, .. }
            | DecorDef::OnFloor { prop, .. }
            | DecorDef::Standing { prop, .. }
            | DecorDef::Barred { prop, .. } => prop,
        }
    }

    /// Schlüssel des Orts; `None` auf einem Möbel, dort zählt dessen Ort.
    fn room(&self) -> Option<&str> {
        match self {
            DecorDef::OnObject { .. } => None,
            DecorDef::OnWall { room, .. }
            | DecorDef::OnCeiling { room, .. }
            | DecorDef::OnFloor { room, .. }
            | DecorDef::Standing { room, .. }
            | DecorDef::Barred { room, .. } => Some(room),
        }
    }

    const fn rot(&self) -> u16 {
        match self {
            DecorDef::OnWall { .. } => 0,
            DecorDef::OnObject { rot, .. }
            | DecorDef::OnCeiling { rot, .. }
            | DecorDef::OnFloor { rot, .. }
            | DecorDef::Standing { rot, .. }
            | DecorDef::Barred { rot, .. } => *rot,
        }
    }
}

/// Ein Eintrag mit seiner Herkunft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decor {
    /// Datei relativ zu `content/`, Bereich der Befunde.
    pub file: String,
    /// Stelle in der Datei ab 1 und Prop, etwa `3 pizza_box`.
    pub key: String,
    pub def: DecorDef,
}

/// Katalog und Kulisse aller Viertel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecorSet {
    /// Nach ID.
    pub props: BTreeMap<String, Prop>,
    /// Je Viertel, nach Datei und Stelle darin.
    pub districts: BTreeMap<String, Vec<Decor>>,
    /// Strecke der Tram je Viertel.
    pub trams: BTreeMap<String, Tram>,
}

impl DecorSet {
    /// Kulisse eines Viertels; leer, wenn es keine hat.
    pub fn district(&self, id: &str) -> &[Decor] {
        self.districts.get(id).map_or(&[], Vec::as_slice)
    }

    /// Wie eine Datei mit den Einträgen `text`, etwa für Tests anderer Crates. Geprüft wird
    /// erst mit [`Registry::validate`].
    pub fn add_str(&mut self, district: &str, file: &str, text: &str) -> Result<(), ContentError> {
        let read = ron::from_str(&format!("DecorFile(decor: [{text}])"));
        let content: DecorFile = read.map_err(|source| ContentError::Ron {
            path: file.into(),
            source: Box::new(source),
        })?;
        self.add(district, file, content.decor);
        Ok(())
    }

    fn add(&mut self, district: &str, file: &str, decor: Vec<DecorDef>) {
        let all = self.districts.entry(district.to_owned()).or_default();
        all.extend(decor.into_iter().zip(1..).map(|(def, n)| Decor {
            file: file.to_owned(),
            key: format!("{n} {}", def.prop()),
            def,
        }));
    }

    /// Liest `content/decor/`; der Ordner ist optional.
    pub(crate) fn load(root: &Path, issues: &mut Issues) -> Self {
        let mut out = Self::default();
        let dir = root.join(DIR);
        if !dir.is_dir() {
            return out;
        }
        match read_ron::<PropsFile>(&root.join(PROPS)) {
            Ok(file) => {
                for prop in file.props {
                    if out.props.contains_key(&prop.id) {
                        let id = prop.id;
                        let kind = "decor";
                        issues.push(Rule::Schema, PROPS, ContentError::DuplicateId { kind, id });
                        continue;
                    }
                    out.props.insert(prop.id.clone(), prop);
                }
            }
            Err(error) => issues.push(Rule::Load, PROPS, error),
        }
        let districts = match sub_dirs(&dir) {
            Ok(districts) => districts,
            Err(source) => {
                let error = ContentError::Io { path: dir, source };
                issues.push(Rule::Load, DIR, error);
                return out;
            }
        };
        for district in districts {
            let files = match sorted_ron_files(&dir.join(&district)) {
                Ok(files) => files,
                Err(error) => {
                    issues.push(Rule::Load, &format!("{DIR}/{district}"), error);
                    continue;
                }
            };
            // Auch ein leerer Ordner zählt, damit ein falscher Name auffällt.
            out.districts.entry(district.clone()).or_default();
            for path in files {
                let name = display_path(root, &path);
                match read_ron::<DecorFile>(&path) {
                    Ok(file) => {
                        out.add(&district, &name, file.decor);
                        if let Some(tram) = file.tram
                            && out.trams.insert(district.clone(), tram).is_some()
                        {
                            let (kind, id) = ("tram", district.clone());
                            let error = ContentError::DuplicateId { kind, id };
                            issues.push(Rule::Schema, &name, error);
                        }
                    }
                    Err(error) => issues.push(Rule::Load, &name, error),
                }
            }
        }
        out
    }
}

/// Namen der Unterordner, sortiert.
fn sub_dirs(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.path().is_dir() {
            out.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    Ok(out)
}

/// Verweise und Werte der Kulisse.
pub(crate) fn check_decor(registry: &Registry, issues: &mut Issues) {
    let set = &registry.decor;
    let invalid = |id: &str, reason: String| ContentError::Invalid {
        id: id.to_owned(),
        reason,
    };
    for prop in set.props.values() {
        if prop.model.is_empty() {
            let error = invalid(&prop.id, "Prop ohne Modell".into());
            issues.push(Rule::Schema, PROPS, error);
        }
        if (0..3).any(|k| prop.min_mm[k] >= prop.max_mm[k]) {
            let error = invalid(&prop.id, "`min` liegt nicht unter `max`".into());
            issues.push(Rule::Schema, PROPS, error);
        }
        if let Some([x0, z0, x1, z1]) = prop.foot_mm
            && (x1 - x0).min(z1 - z0) <= MIN_FOOTPRINT_SIDE_MM
        {
            let reason = format!("`foot` ist nicht breiter als {MIN_FOOTPRINT_SIDE_MM} mm");
            issues.push(Rule::Schema, PROPS, invalid(&prop.id, reason));
        }
    }
    for (district, all) in &set.districts {
        let Some(layout) = registry.district_layout(district) else {
            let error = invalid(
                district,
                format!("Kulisse für unbekanntes Viertel `{district}`"),
            );
            issues.push(Rule::References, DIR, error);
            continue;
        };
        for decor in all {
            for (rule, reason) in findings(&decor.def, set, layout) {
                issues.push(rule, &decor.file, invalid(&decor.key, reason));
            }
        }
        if let Some(tram) = set.trams.get(district) {
            for (rule, reason) in tram_findings(tram, set, layout) {
                issues.push(rule, &format!("{DIR}/{district}"), invalid("tram", reason));
            }
        }
    }
}

fn tram_findings(
    tram: &Tram,
    set: &DecorSet,
    layout: &crate::district::DistrictLayout,
) -> Vec<(Rule, String)> {
    let mut out = Vec::new();
    for prop in [&tram.prop, &tram.gate.prop] {
        if !set.props.contains_key(prop) {
            let reason = format!("unbekanntes Prop `{prop}`, nicht im Katalog");
            out.push((Rule::References, reason));
        }
    }
    let stop = layout.place_id(&tram.stop);
    if stop.and_then(|id| layout.place_meta(id)?.rect).is_none() {
        let reason = format!("`{}` ist kein Ort mit Grundriss", tram.stop);
        out.push((Rule::References, reason));
    }
    if !(tram.from_mm < tram.halt_mm && tram.halt_mm < tram.to_mm) {
        let reason = "`from` liegt nicht vor `halt` und dieser vor `to`";
        out.push((Rule::Schema, reason.into()));
    }
    if tram.doors.is_empty() {
        out.push((Rule::Schema, "ohne Türen steigt niemand ein".into()));
    }
    for s in &tram.timetable {
        let [from, until] = s.span();
        let valid = [s.from, s.until].iter().all(|(h, m)| *h <= 24 && *m < 60);
        // Ein kürzerer Takt als 5 Minuten lässt einer Fahrt keine Zeit.
        if !valid || from >= until || until > 24 * 60 || s.every < 5 || !s.every.is_multiple_of(5) {
            let reason = format!("ungültiger Takt {s:?}, erwartet ein Vielfaches von 5 Minuten");
            out.push((Rule::Schema, reason));
        }
    }
    out
}

fn findings(
    def: &DecorDef,
    set: &DecorSet,
    layout: &crate::district::DistrictLayout,
) -> Vec<(Rule, String)> {
    let mut out = Vec::new();
    let prop = set.props.get(def.prop());
    if prop.is_none() {
        let reason = format!("unbekanntes Prop `{}`, nicht im Katalog", def.prop());
        out.push((Rule::References, reason));
    }
    if let DecorDef::OnObject { object, .. } = def
        && !layout.placed_objects().iter().any(|o| o.key == *object)
    {
        out.push((Rule::References, format!("unbekanntes Möbel `{object}`")));
    }
    if let Some(room) = def.room() {
        let place = layout.place_id(room).and_then(|id| layout.place_meta(id));
        match place {
            None => out.push((Rule::References, format!("unbekannter Ort `{room}`"))),
            Some(meta) if meta.rect.is_none() => {
                out.push((Rule::References, format!("`{room}` hat keinen Grundriss")));
            }
            Some(_) => {}
        }
    }
    let rot = def.rot();
    let quarter = matches!(
        def,
        DecorDef::OnCeiling { .. } | DecorDef::Standing { .. } | DecorDef::Barred { .. }
    );
    if rot >= 360 || (quarter && !PoseDef::ROTATIONS.contains(&rot)) {
        let want = if quarter {
            "0, 90, 180 oder 270"
        } else {
            "0 bis 359"
        };
        out.push((Rule::Schema, format!("Drehung {rot}°, erwartet {want}")));
    }
    if let Some(prop) = prop {
        let size = |k: usize| prop.max_mm[k] - prop.min_mm[k];
        match def {
            DecorDef::OnFloor { .. } | DecorDef::Barred { .. } if size(1) > MAX_ON_FLOOR_MM => out
                .push((
                    Rule::Schema,
                    format!(
                        "`{}` ist {} mm hoch, durch höchstens {MAX_ON_FLOOR_MM} mm geht man \
                     hindurch: als `Standing` aufstellen",
                        prop.id,
                        size(1)
                    ),
                )),
            // Schmaleres kann zwischen zwei Zellen der Navigation verschwinden.
            DecorDef::Standing { .. } | DecorDef::Barred { .. }
                if size(0).min(size(2)) <= MIN_FOOTPRINT_SIDE_MM =>
            {
                out.push((
                    Rule::Schema,
                    format!(
                        "`{}` ist zu schmal, frei Stehendes ist je Seite breiter als \
                         {MIN_FOOTPRINT_SIDE_MM} mm",
                        prop.id
                    ),
                ));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        Registry::load_dir(dir).unwrap()
    }

    /// Befunde einer Datei, die nur `text` enthält.
    fn reasons(text: &str) -> Vec<String> {
        let mut registry = registry();
        registry.decor.districts.clear();
        let decor = &mut registry.decor;
        decor.add_str("mini", "decor/mini/test.ron", text).unwrap();
        let mut issues = Issues::default();
        check_decor(&registry, &mut issues);
        let text = |e: &ContentError| match e {
            ContentError::Invalid { id, reason } => format!("{id}: {reason}"),
            other => other.to_string(),
        };
        issues.0.iter().map(|i| text(&i.error)).collect()
    }

    #[test]
    fn verweise_und_werte_werden_geprueft() {
        for good in [
            r#"OnObject(prop: "cooking_pot", object: "a_flat_2_stove", x: 0.1, y: 0.9, z: 0, rot: 17)"#,
            r#"OnWall(prop: "upper_cabinet", room: "a_flat_2_room", wall: South, along: 14, height: 1.5)"#,
            r#"OnCeiling(prop: "ceiling_lamp", room: "a_flat_2_room", x: 14, y: -8, rot: 90)"#,
            r#"OnFloor(prop: "pizza_box", room: "a_flat_2_room", x: 14, y: -8, rot: 359)"#,
            r#"Standing(prop: "coat_rack", room: "sidewalk_a", x: 14, y: 1)"#,
        ] {
            assert_eq!(reasons(good), [""; 0], "{good}");
        }
        for (bad, want) in [
            (
                r#"OnFloor(prop: "gibtsnicht", room: "a_flat_2_room", x: 14, y: -8)"#,
                "1 gibtsnicht: unbekanntes Prop",
            ),
            (
                r#"OnObject(prop: "cooking_pot", object: "a_flat_2_herd", x: 0, y: 1, z: 0)"#,
                "unbekanntes Möbel `a_flat_2_herd`",
            ),
            (
                r#"OnFloor(prop: "pizza_box", room: "a_flat_9", x: 14, y: -8)"#,
                "unbekannter Ort `a_flat_9`",
            ),
            (
                r#"OnFloor(prop: "pizza_box", room: "outside_work", x: 14, y: -8)"#,
                "keinen Grundriss",
            ),
            (
                r#"OnFloor(prop: "pizza_box", room: "a_flat_2_room", x: 14, y: -8, rot: 360)"#,
                "Drehung 360°",
            ),
            (
                r#"Standing(prop: "coat_rack", room: "a_flat_2_room", x: 14, y: -8, rot: 45)"#,
                "Drehung 45°",
            ),
            (
                r#"OnFloor(prop: "coat_rack", room: "a_flat_2_room", x: 14, y: -8)"#,
                "1780 mm hoch",
            ),
            (
                r#"Standing(prop: "beer_bottle", room: "a_flat_2_room", x: 14, y: -8)"#,
                "zu schmal",
            ),
        ] {
            let found = reasons(bad);
            assert!(
                found.len() == 1 && found[0].contains(want),
                "{bad}: {found:?}"
            );
        }
    }

    /// Strecke der Tram: Verweise, Reihenfolge und Takt. Zwei Strecken im selben Viertel gibt es
    /// nicht, und eine flache Sperre ist flach.
    #[test]
    fn strecke_der_tram() {
        let good = registry().decor.trams["mini"].clone();
        let check = |change: &dyn Fn(&mut Tram)| {
            let mut registry = registry();
            change(registry.decor.trams.get_mut("mini").unwrap());
            let mut issues = Issues::default();
            check_decor(&registry, &mut issues);
            issues.0.len()
        };
        assert_eq!(check(&|_| {}), 0);
        assert_eq!(check(&|t| t.prop = "bahn".into()), 1);
        assert_eq!(check(&|t| t.gate.prop = "tor".into()), 1);
        assert_eq!(check(&|t| t.stop = "outside_work".into()), 1);
        assert_eq!(check(&|t| t.halt_mm = t.to_mm), 1);
        assert_eq!(check(&|t| t.doors.clear()), 1);
        for (from, until, every) in [
            ((7, 0), (8, 0), 7),
            ((7, 0), (8, 0), 0),
            ((8, 0), (7, 0), 5),
            ((7, 0), (25, 0), 5),
            ((7, 60), (9, 0), 5),
        ] {
            let service = Service { from, until, every };
            assert_eq!(check(&|t| t.timetable = vec![service]), 1, "{service:?}");
        }
        assert_eq!(good.timetable[0].span(), [7 * 60, 8 * 60 + 45]);
        let high = r#"Barred(prop: "street_barrier", room: "main_street", x: 30, y: 6.5)"#;
        assert_eq!(reasons(high).len(), 1);
        let low = r#"Barred(prop: "track_guard", room: "main_street", x: 30, y: 6.5, rot: 90)"#;
        assert!(reasons(low).is_empty());
    }

    #[test]
    fn unbekanntes_viertel_und_kaputter_katalog() {
        let mut registry = registry();
        registry.decor.districts.insert("mimi".into(), Vec::new());
        let pot = registry.decor.props.get_mut("cooking_pot").unwrap();
        pot.max_mm[1] = pot.min_mm[1];
        let mut issues = Issues::default();
        check_decor(&registry, &mut issues);
        assert_eq!(issues.0.len(), 2);
    }

    /// Tippfehler im Feldnamen und unendliche Maße liest niemand.
    #[test]
    fn unlesbares() {
        for text in [
            r#"OnFloor(prop: "rug", room: "a", x: 1, y: 1, rott: 5)"#,
            r#"OnFloor(prop: "rug", room: "a", x: inf, y: 1)"#,
            r#"OnWall(prop: "rug", room: "a", wall: Up, along: 1, height: 1)"#,
        ] {
            assert!(
                DecorSet::default().add_str("mini", "x", text).is_err(),
                "{text}"
            );
        }
    }
}
