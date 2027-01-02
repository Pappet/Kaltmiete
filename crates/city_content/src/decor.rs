//! Kulisse: Props ohne Funktion (Notiz 0075).
//!
//! `content/decor/props.ron` ist der Katalog mit den Maßen aller Props, erzeugt von
//! `scripts/measure-props.py`. Was wo steht, sagen die Dateien unter
//! `content/decor/<viertel>/`, eine je Raumgruppe; der Name ist frei, es zählen alle.
//!
//! Eine Datei kann dazu Vorlagen nennen ([`RoomTemplate`], Notiz 0083): Sie richten alle Räume
//! einer Art ein, die Plätze sucht `city_graybox`.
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
    /// Dreiecke des Modells. Die Simulation braucht sie nicht, ein Test in `city_graybox`
    /// begrenzt damit die Summe je Haus (Notiz 0072).
    pub triangles: u32,
}

impl Prop {
    /// Seite des Hüllquaders (mm), `k` wie in `min_mm`.
    const fn size(&self, k: usize) -> i32 {
        self.max_mm[k] - self.min_mm[k]
    }

    /// So niedrig, dass man hindurchgeht ([`DecorDef::OnFloor`]).
    pub const fn is_low(&self) -> bool {
        self.size(1) <= MAX_ON_FLOOR_MM
    }
}

/// Könnte zwischen zwei Zellen der Navigation verschwinden.
fn too_narrow(prop: &Prop) -> bool {
    prop.size(0).min(prop.size(2)) <= MIN_FOOTPRINT_SIDE_MM
}

fn narrow_reason(prop: &Prop) -> String {
    format!(
        "`{}` ist zu schmal, frei Stehendes ist je Seite breiter als {MIN_FOOTPRINT_SIDE_MM} mm",
        prop.id
    )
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
    #[serde(default)]
    pub decor: Vec<DecorDef>,
    #[serde(default)]
    pub templates: Vec<RoomTemplate>,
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

/// Vorlage: richtet alle Räume einer Art ein, in Wohnungen nur die von Haushalten. Was keinen
/// Platz findet, entfällt ohne Befund.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomTemplate {
    /// Raumart wie `RoomDef::kind`.
    pub kind: String,
    /// Nur in Wohnungen von Haushalten, nicht in Räumen derselben Art anderswo (Notbad).
    #[serde(default)]
    pub only_homes: bool,
    /// Der Reihe nach aufgestellt; das Erste hat die freie Wahl.
    pub groups: Vec<DecorGroup>,
}

/// Ein Stück mit dem, was dazugehört, etwa ein Tisch mit Stühlen und Geschirr.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecorGroup {
    /// Eindeutig in der Vorlage. Aus ihr und dem Schlüssel des Raums folgt jede Auswahl: Eine
    /// neue Gruppe ändert die Auswahl der anderen nicht.
    pub id: String,
    /// Eins davon je Raum; passt es nicht, das nächste.
    pub props: Vec<String>,
    /// In so vielen von hundert Räumen.
    #[serde(default = "always")]
    pub percent: u8,
    pub place: GroupPlace,
    /// So viel Platz bleibt ringsum zu Wänden, Möbeln und Türen, nur bei [`GroupPlace::Free`].
    #[serde(default, rename = "clear", with = "meters_as_mm")]
    pub clear_mm: i32,
    /// Höchstens so weit vom Möbel in `near`, Summe beider Achsen; sonst entfällt die Gruppe.
    #[serde(default)]
    pub within: Option<Meters>,
    #[serde(default)]
    pub parts: Vec<DecorPart>,
}

const fn always() -> u8 {
    100
}

/// Wo eine Gruppe steht. `near` nennt einen Objekttyp: Die Plätze bei ihm kommen zuerst, und
/// ohne ihn im Raum entfällt die Gruppe.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum GroupPlace {
    /// Mit dem Rücken an einer Wand, gern in einer Ecke oder neben einem Möbel.
    Wall {
        #[serde(default)]
        near: Option<String>,
    },
    /// Frei im Raum.
    Free {
        #[serde(default)]
        near: Option<String>,
    },
    /// An der Wand aufgehängt, Unterkante in `height`.
    Hang {
        #[serde(rename = "height", with = "meters_as_mm")]
        height_mm: i32,
        #[serde(default)]
        near: Option<String>,
    },
    /// Vor jedem Fenster, Unterkante in `height`.
    Window {
        #[serde(default, rename = "height", with = "meters_as_mm")]
        height_mm: i32,
    },
    /// Auf dem Boden bei jedem Möbel dieses Typs, in dessen Koordinaten; der erste freie Platz
    /// zählt.
    Beside { object: String, spots: Vec<Spot> },
    /// Auf oder in jedem Möbel dieses Typs; `y` ist die Höhe.
    OnTop {
        object: String,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        spots: Vec<Spot>,
    },
}

/// Punkt vor (`z`) und neben (`x`) dem Ursprung eines Möbels oder Props, Drehung dagegen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    #[serde(rename = "x", with = "meters_as_mm")]
    pub x_mm: i32,
    #[serde(rename = "z", with = "meters_as_mm")]
    pub z_mm: i32,
    #[serde(default)]
    pub rot: u16,
}

/// Was zu einer Gruppe gehört, in den Koordinaten ihres Props. Passt es nicht, entfällt nur
/// dieses Teil.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum DecorPart {
    /// Auf dem Prop, oder mit `y` auf einem seiner Böden.
    On {
        props: Vec<String>,
        #[serde(default = "always")]
        percent: u8,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(default, rename = "y")]
        y: Option<Meters>,
        #[serde(rename = "z", with = "meters_as_mm")]
        z_mm: i32,
        #[serde(default)]
        rot: u16,
        /// Je Raum zufällig um bis zu so viele Grad weitergedreht.
        #[serde(default)]
        turn: u16,
    },
    /// Daneben auf dem Boden. Darf unter das Prop ragen wie ein Stuhl unter den Tisch.
    Beside {
        props: Vec<String>,
        #[serde(default = "always")]
        percent: u8,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "z", with = "meters_as_mm")]
        z_mm: i32,
        #[serde(default)]
        rot: u16,
    },
}

/// Länge in ganzen mm, im RON in Metern; für `Option`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct Meters(#[serde(with = "meters_as_mm")] pub i32);

impl DecorPart {
    pub fn props(&self) -> &[String] {
        match self {
            DecorPart::On { props, .. } | DecorPart::Beside { props, .. } => props,
        }
    }

    pub const fn percent(&self) -> u8 {
        match self {
            DecorPart::On { percent, .. } | DecorPart::Beside { percent, .. } => *percent,
        }
    }
}

impl GroupPlace {
    /// Objekttyp, an dem sich die Gruppe ausrichtet.
    pub fn object(&self) -> Option<&str> {
        match self {
            GroupPlace::Wall { near }
            | GroupPlace::Free { near }
            | GroupPlace::Hang { near, .. } => near.as_deref(),
            GroupPlace::Window { .. } => None,
            GroupPlace::Beside { object, .. } | GroupPlace::OnTop { object, .. } => Some(object),
        }
    }

    fn spots(&self) -> Option<&[Spot]> {
        match self {
            GroupPlace::Beside { spots, .. } | GroupPlace::OnTop { spots, .. } => Some(spots),
            _ => None,
        }
    }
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
        /// Vorhang: darf vor einem Fenster hängen und ist nie im Weg.
        #[serde(default)]
        curtain: bool,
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
    /// Auf oder in anderer Kulisse, etwa auf einem Tisch. Lage im Grundriss wie [`PoseDef`],
    /// `height`: Unterkante über dem Boden, `rot` in ganzen Grad.
    OnDecor {
        prop: String,
        room: String,
        #[serde(rename = "x", with = "meters_as_mm")]
        x_mm: i32,
        #[serde(rename = "y", with = "meters_as_mm")]
        y_mm: i32,
        #[serde(rename = "height", with = "meters_as_mm")]
        height_mm: i32,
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
            | DecorDef::OnDecor { prop, .. }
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
            | DecorDef::OnDecor { room, .. }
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
            | DecorDef::OnDecor { rot, .. }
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
    pub districts: BTreeMap<String, DistrictDecor>,
    /// Strecke der Tram je Viertel.
    pub trams: BTreeMap<String, Tram>,
}

/// Kulisse eines Viertels, nach Datei und Stelle darin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DistrictDecor {
    pub decor: Vec<Decor>,
    /// Mit ihrer Datei. Sie kommen nach allen einzelnen Stücken dran, nach Dateiname.
    pub templates: Vec<(String, RoomTemplate)>,
}

impl DistrictDecor {
    /// Alle genannten Props, auch solche, für die am Ende kein Platz ist.
    pub fn props(&self) -> impl Iterator<Item = &str> {
        let groups = self.templates.iter().flat_map(|(_, t)| &t.groups);
        let named = groups.flat_map(|g| {
            let parts = g.parts.iter().flat_map(DecorPart::props);
            g.props.iter().chain(parts).map(String::as_str)
        });
        self.decor.iter().map(|d| d.def.prop()).chain(named)
    }
}

impl DecorSet {
    /// Kulisse eines Viertels; `None`, wenn es keine hat.
    pub fn district(&self, id: &str) -> Option<&DistrictDecor> {
        self.districts.get(id)
    }

    /// Wie eine Datei mit den Einträgen `text`, etwa für Tests anderer Crates. Geprüft wird
    /// erst mit [`Registry::validate`].
    pub fn add_str(&mut self, district: &str, file: &str, text: &str) -> Result<(), ContentError> {
        self.add_file_str(district, file, &format!("DecorFile(decor: [{text}])"))
    }

    /// Wie [`Self::add_str`], aber mit einer ganzen Datei, also auch mit Vorlagen.
    pub fn add_file_str(
        &mut self,
        district: &str,
        file: &str,
        text: &str,
    ) -> Result<(), ContentError> {
        let content: DecorFile = ron::from_str(text).map_err(|source| ContentError::Ron {
            path: file.into(),
            source: Box::new(source),
        })?;
        self.add(district, file, content);
        Ok(())
    }

    fn add(&mut self, district: &str, file: &str, content: DecorFile) {
        let all = self.districts.entry(district.to_owned()).or_default();
        let templates = content.templates.into_iter();
        all.templates
            .extend(templates.map(|t| (file.to_owned(), t)));
        all.decor
            .extend(content.decor.into_iter().zip(1..).map(|(def, n)| Decor {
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
                    Ok(mut file) => {
                        if let Some(tram) = file.tram.take()
                            && out.trams.insert(district.clone(), tram).is_some()
                        {
                            let (kind, id) = ("tram", district.clone());
                            let error = ContentError::DuplicateId { kind, id };
                            issues.push(Rule::Schema, &name, error);
                        }
                        out.add(&district, &name, file);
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
        for decor in &all.decor {
            for (rule, reason) in findings(&decor.def, set, layout) {
                issues.push(rule, &decor.file, invalid(&decor.key, reason));
            }
        }
        if let Some(tram) = set.trams.get(district) {
            for (rule, reason) in tram_findings(tram, set, layout) {
                issues.push(rule, &format!("{DIR}/{district}"), invalid("tram", reason));
            }
        }
        for (file, template) in &all.templates {
            for (rule, id, reason) in template_findings(template, registry, layout) {
                issues.push(rule, file, invalid(&id, reason));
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

/// Verweise und Werte einer Vorlage: Regel, Element und Grund.
fn template_findings(
    template: &RoomTemplate,
    registry: &Registry,
    layout: &crate::district::DistrictLayout,
) -> Vec<(Rule, String, String)> {
    let mut out = Vec::new();
    let kind = &template.kind;
    let mut places = layout.place_ids().values();
    if !places.any(|&id| layout.place_meta(id).is_some_and(|m| m.kind == *kind)) {
        let reason = format!("kein Raum hat die Art `{kind}`");
        out.push((Rule::References, kind.clone(), reason));
    }
    let mut seen = std::collections::BTreeSet::new();
    for group in &template.groups {
        let mut push =
            |rule, reason: String| out.push((rule, format!("{kind} › {}", group.id), reason));
        if !seen.insert(&group.id) {
            push(Rule::Schema, "Gruppe steht doppelt in der Vorlage".into());
        }
        if let Some(object) = group.place.object()
            && !registry.objects.contains_key(object)
        {
            push(
                Rule::References,
                format!("unbekannter Objekttyp `{object}`"),
            );
        }
        let near = match &group.place {
            GroupPlace::Wall { near } | GroupPlace::Free { near } => near.is_some(),
            GroupPlace::Hang { near, .. } => near.is_some(),
            _ => false,
        };
        if group.within.is_some_and(|w| !near || w.0 < 0) {
            push(
                Rule::Schema,
                "`within` braucht `near` und ist nicht negativ".into(),
            );
        }
        let spots = group.place.spots();
        if spots.is_some_and(<[Spot]>::is_empty) {
            push(Rule::Schema, "`spots` ist leer".into());
        }
        // Was steht, dreht sich in Vierteln; was auf etwas liegt, um jedes Grad.
        let standing = |rot: u16| PoseDef::ROTATIONS.contains(&rot);
        let lying = |rot: u16| rot < 360;
        let on_top = matches!(group.place, GroupPlace::OnTop { .. });
        let valid = |rot: u16| if on_top { lying(rot) } else { standing(rot) };
        let mut rots = vec![spots.unwrap_or(&[]).iter().all(|s| valid(s.rot))];
        rots.extend(group.parts.iter().map(|p| match p {
            DecorPart::On { rot, turn, .. } => lying(*rot) && lying(*turn),
            DecorPart::Beside { rot, .. } => standing(*rot),
        }));
        if rots.contains(&false) {
            push(
                Rule::Schema,
                "ungültige Drehung: am Boden 0, 90, 180 oder 270, sonst 0 bis 359".into(),
            );
        }
        let stands = matches!(
            group.place,
            GroupPlace::Wall { .. } | GroupPlace::Free { .. } | GroupPlace::Beside { .. }
        );
        let parts = group.parts.iter().map(|p| {
            let stands = matches!(p, DecorPart::Beside { .. });
            (p.props(), p.percent(), stands)
        });
        let own = (&group.props[..], group.percent, stands);
        for (props, percent, stands) in std::iter::once(own).chain(parts) {
            if props.is_empty() {
                push(Rule::Schema, "`props` ist leer".into());
            }
            if !(1..=100).contains(&percent) {
                let reason = format!("`percent` ist {percent}, erwartet 1 bis 100");
                push(Rule::Schema, reason);
            }
            for prop in props {
                match registry.decor.props.get(prop) {
                    None => {
                        let reason = format!("unbekanntes Prop `{prop}`, nicht im Katalog");
                        push(Rule::References, reason);
                    }
                    Some(p) if stands && too_narrow(p) && !p.is_low() => {
                        push(Rule::Schema, narrow_reason(p));
                    }
                    Some(_) => {}
                }
            }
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
        match def {
            DecorDef::OnFloor { .. } | DecorDef::Barred { .. } if !prop.is_low() => out.push((
                Rule::Schema,
                format!(
                    "`{}` ist {} mm hoch, durch höchstens {MAX_ON_FLOOR_MM} mm geht man \
                     hindurch: als `Standing` aufstellen",
                    prop.id,
                    prop.size(1)
                ),
            )),
            // Schmaleres kann zwischen zwei Zellen der Navigation verschwinden.
            DecorDef::Standing { .. } | DecorDef::Barred { .. } if too_narrow(prop) => {
                out.push((Rule::Schema, narrow_reason(prop)));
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

    /// Befunde einer Vorlage mit dieser Gruppe.
    fn group_reasons(kind: &str, groups: &str) -> Vec<String> {
        let mut registry = registry();
        registry.decor.districts.clear();
        let text =
            format!(r#"DecorFile(templates: [RoomTemplate(kind: "{kind}", groups: [{groups}])])"#);
        let decor = &mut registry.decor;
        decor.add_file_str("mini", "x.ron", &text).unwrap();
        let mut issues = Issues::default();
        check_decor(&registry, &mut issues);
        issues.0.iter().map(|i| i.error.to_string()).collect()
    }

    #[test]
    fn vorlagen_werden_geprueft() {
        let good = r#"DecorGroup(id: "a", props: ["rug"], place: Free(), parts: [
            On(props: ["coffee_mug"], x: 0, y: Some(0.1), z: 0, rot: 17, turn: 20)])"#;
        assert_eq!(group_reasons("living", good), [""; 0]);
        let twice = format!("{good}, {good}");
        for (kind, groups, want) in [
            ("livin", good, "kein Raum hat die Art `livin`"),
            ("living", &*twice, "doppelt"),
            (
                "living",
                r#"DecorGroup(id: "a", props: [], place: Free())"#,
                "`props` ist leer",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["rugg"], place: Free())"#,
                "unbekanntes Prop `rugg`",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["rug"], percent: 0, place: Free())"#,
                "`percent` ist 0",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["rug"], place: Wall(near: Some("soffa")))"#,
                "unbekannter Objekttyp `soffa`",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["rug"], place: Wall(), within: Some(1))"#,
                "`within` braucht `near`",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["rug"], place: Beside(object: "sofa", spots: []))"#,
                "`spots` ist leer",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["rug"], place: Beside(object: "sofa", spots: [(x: 0, z: 1, rot: 45)]))"#,
                "ungültige Drehung",
            ),
            (
                "living",
                r#"DecorGroup(id: "a", props: ["tote_bag"], place: Wall())"#,
                "zu schmal",
            ),
        ] {
            let found = group_reasons(kind, groups);
            assert!(found.len() == 1 && found[0].contains(want), "{found:?}");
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
        registry
            .decor
            .districts
            .insert("mimi".into(), DistrictDecor::default());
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
