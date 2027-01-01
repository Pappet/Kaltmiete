//! Vorlagen je Raumart (Notiz 0083): sucht für jede Gruppe einen freien Platz.
//!
//! Zuerst stehen die Möbel und alle einzeln genannten Stücke, dann kommen die Vorlagen nach
//! Dateiname und darin die Gruppen der Reihe nach. Ein Platz zählt, wenn der Validator dort
//! nichts fände. Findet ein Stück keinen, entfällt es.
//!
//! Was ein Raum bekommt, hängt nur an seinem Schlüssel und der ID der Gruppe ([`Luck`]), nicht
//! an Uhr oder Zufall der Simulation. Alles in ganzen mm und fester Reihenfolge.

use super::*;
use city_content::{DecorGroup, DecorPart, GroupPlace, Occupancy, RoomTemplate, UnitKind};

/// Schritt der Plätze an der Wand und im Raum.
const STEP_MM: i32 = 100;
/// Fuge zwischen zwei Stücken nebeneinander.
const SEAM_MM: i32 = 10;
/// Davor bleibt frei, was mit dem Rücken an der Wand steht: Schubladen und Türen gehen auf.
const FRONT_MM: i32 = 500;
/// So nah vor einem Fenster steht nichts, was über die Fensterbank ragt.
const WINDOW_MM: i32 = 600;

/// Feste Auswahl je Raum, Gruppe und Frage.
struct Luck(u64);

impl Luck {
    /// FNV-1a über alle Teile, jedes mit Trennzeichen.
    fn new(parts: &[&str]) -> Self {
        let bytes = parts.iter().flat_map(|p| p.bytes().chain([0]));
        let hash = bytes.fold(0xcbf2_9ce4_8422_2325, |h: u64, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        Self(hash)
    }

    /// Die `n`-te Zahl (SplitMix64).
    const fn roll(&self, n: u64) -> u64 {
        let mut z = (self.0).wrapping_add((n + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn hits(&self, n: u64, percent: u8) -> bool {
        self.roll(n) % 100 < u64::from(percent)
    }

    /// Alle Props, das gewählte zuerst.
    fn order<'a>(&self, n: u64, props: &'a [String]) -> impl Iterator<Item = &'a str> + Clone {
        let first = (self.roll(n) % props.len().max(1) as u64) as usize;
        let all = props.iter().cycle().skip(first).take(props.len());
        all.map(String::as_str)
    }
}

/// Richtet alle Räume nach den Vorlagen ein.
pub(super) fn fill<'a>(
    town: &Town,
    templates: &[(String, RoomTemplate)],
    rooms: &mut BTreeMap<PlaceId, Room>,
    pieces: &mut Vec<Piece<'a>>,
) {
    let homes = (town.def.buildings.iter()).flat_map(|b| &b.units);
    // Je Einheit: bewohnt von einem Haushalt, überhaupt eine Wohnung.
    let homes: BTreeMap<&str, (bool, bool)> = homes
        .map(|u| {
            let lived_in = matches!(u.occupancy, Some(Occupancy::Household { .. }));
            (&*u.id, (lived_in, u.kind == UnitKind::Apartment))
        })
        .collect();
    let mut fronts: BTreeMap<PlaceId, Vec<PlanRect>> = BTreeMap::new();
    for (file, template) in templates {
        for space in town.spaces {
            let Some(meta) = town.layout.place_meta(space.place) else {
                continue;
            };
            let unit = meta.unit_id.as_deref().map(|u| homes[u]);
            let (lived_in, apartment) = unit.unwrap_or((false, false));
            let meant = lived_in || !(apartment || template.only_homes);
            if meta.kind != template.kind || !meant {
                continue;
            }
            let room = rooms
                .entry(space.place)
                .or_insert_with(|| Room::new(space, town.spaces, town.def, town.gb));
            let here = pieces.iter().filter(|p| p.placed.place == space.place);
            let blocking: Vec<Item> = here.filter(|p| p.placed.blocks).map(obstacle).collect();
            let furn = (town.furn, town.faulty);
            let paths = Paths::new(town.def, room, furn, space.place, &blocking);
            let mut work = Work {
                town,
                file,
                space,
                room,
                niches: niches(room, &paths.items, &blocking),
                paths,
                blocking,
                fronts: fronts.entry(space.place).or_default(),
                pieces,
            };
            for group in &template.groups {
                work.group(group);
            }
        }
    }
}

/// Möbel im Raum, nach denen sich eine Gruppe richtet.
type Target<'a> = Option<&'a Placement>;

/// Ein Raum in Arbeit.
struct Work<'w, 'a> {
    town: &'w Town<'w>,
    file: &'w str,
    space: &'w Space,
    room: &'w Room,
    paths: Paths<'w>,
    /// Nischen, die es schon vor den Vorlagen gab.
    niches: BTreeSet<[i32; 2]>,
    /// Kulisse im Weg.
    blocking: Vec<Item>,
    /// Was vor Schränken frei bleibt.
    fronts: &'w mut Vec<PlanRect>,
    pieces: &'w mut Vec<Piece<'a>>,
}

impl<'a> Work<'_, 'a> {
    /// Stellt eine Gruppe auf, an jedem Möbel oder Fenster, das ihr Platz meint.
    fn group(&mut self, group: &DecorGroup) {
        let town = self.town;
        let here = town.furn.placements.iter();
        let mut here = here.filter(|p| {
            p.place == self.space.place && Some(p.object_type.as_str()) == group.place.object()
        });
        match &group.place {
            GroupPlace::Window { height_mm } => {
                let windows = town.gb.windows.iter();
                for w in windows.filter(|w| w.place == self.space.place) {
                    let inner = self.room.inner;
                    let wall = match w.edge.axis {
                        WallAxis::AlongX if w.edge.line < inner.y0 => WallSide::North,
                        WallAxis::AlongX => WallSide::South,
                        WallAxis::AlongZ if w.edge.line < inner.x0 => WallSide::West,
                        WallAxis::AlongZ => WallSide::East,
                    };
                    let along_mm = (w.edge.from + w.edge.to).div_euclid(2);
                    let luck = Luck::new(&[&self.room.key, &group.id]);
                    self.first(group, &luck, |_, prop| {
                        vec![DecorDef::OnWall {
                            prop: prop.id.clone(),
                            room: key_of(self.room),
                            wall,
                            along_mm,
                            height_mm: *height_mm,
                            curtain: true,
                        }]
                    });
                }
            }
            GroupPlace::Beside { .. } | GroupPlace::OnTop { .. } => {
                for p in here {
                    let luck = Luck::new(&[&self.room.key, &group.id, &p.object]);
                    self.first(group, &luck, |work, prop| {
                        work.candidates(group, prop, &luck, Some(p))
                    });
                }
            }
            GroupPlace::Wall { near }
            | GroupPlace::Free { near }
            | GroupPlace::Hang { near, .. } => {
                let target = here.next();
                if near.is_some() && target.is_none() {
                    return;
                }
                let luck = Luck::new(&[&self.room.key, &group.id]);
                self.first(group, &luck, |work, prop| {
                    work.candidates(group, prop, &luck, target)
                });
            }
        }
    }

    /// Nimmt den ersten Platz, an dem die Gruppe steht, wenn möglich einen mit allem, was
    /// daneben gehört.
    fn first(
        &mut self,
        group: &DecorGroup,
        luck: &Luck,
        candidates: impl Fn(&Self, &Prop) -> Vec<DecorDef>,
    ) {
        if !luck.hits(0, group.percent) {
            return;
        }
        let around = |p: &DecorPart| matches!(p, DecorPart::Beside { .. });
        let passes: &[bool] = match group.parts.iter().any(around) {
            true => &[true, false],
            false => &[false],
        };
        for &complete in passes {
            for id in luck.order(1, &group.props) {
                let Some(prop) = self.town.set.props.get(id) else {
                    continue;
                };
                for def in candidates(self, prop) {
                    if let Some(new) = self.try_out(group, luck, prop, def, complete) {
                        self.accept(group, new);
                        return;
                    }
                }
            }
        }
    }

    fn accept(&mut self, group: &DecorGroup, new: Vec<Piece<'a>>) {
        let blocking = new.iter().filter(|p| p.placed.blocks);
        self.blocking.extend(blocking.map(obstacle));
        if matches!(group.place, GroupPlace::Wall { .. }) {
            self.fronts
                .push(ahead(&new[0].placed.way, new[0].placed.rot));
        }
        self.pieces.extend(new);
    }

    /// Mögliche Plätze für das Prop der Gruppe, der beste zuerst.
    fn candidates(
        &self,
        group: &DecorGroup,
        prop: &Prop,
        luck: &Luck,
        target: Target,
    ) -> Vec<DecorDef> {
        let inner = self.room.inner;
        let goal = target.and_then(|p| p.footprint);
        let too_far = |plan: &PlanRect| match (goal, group.within) {
            (Some(g), Some(within)) => gap(&g, plan) > i64::from(within.0),
            _ => false,
        };
        // Je kleiner der Schlüssel, desto besser; zuletzt entscheidet das Los.
        let mut out: Vec<((i64, u64), DecorDef)> = Vec::new();
        let mut add = |rank: i64, def| {
            let n = out.len() as u64;
            out.push(((rank, luck.roll(1_000 + n)), def));
        };
        match &group.place {
            GroupPlace::Wall { .. } => {
                for (i, wall) in WALLS.into_iter().enumerate() {
                    if !self.room.walls[i] {
                        continue;
                    }
                    for (along, snug) in self.along(prop, side(wall)) {
                        let (at, rot) = on_wall(prop, &inner, side(wall), along);
                        let def = self.on_ground(prop, at, rot);
                        let plan = plan_at(prop, at, rot);
                        // Gleich nah am Ziel gewinnt der Platz mit sauberer Fuge.
                        let near = goal.map_or(0, |g| gap(&g, &plan).max(SEAM_MM.into()));
                        let rank = near * 2 + i64::from(!snug);
                        if !too_far(&plan)
                            && self.is_open(prop, &plan)
                            && self.front_is_free(&plan, rot)
                        {
                            add(rank, def);
                        }
                    }
                }
            }
            GroupPlace::Hang { height_mm, .. } => {
                for (i, wall) in WALLS.into_iter().enumerate() {
                    if !self.room.walls[i] {
                        continue;
                    }
                    let along_x = matches!(wall, WallSide::North | WallSide::South);
                    let middle = goal.map(|g| match along_x {
                        true => (g.x0 + g.x1).div_euclid(2),
                        false => (g.y0 + g.y1).div_euclid(2),
                    });
                    let (from, to) = if along_x {
                        (inner.x0, inner.x1)
                    } else {
                        (inner.y0, inner.y1)
                    };
                    let grid = (from..=to).step_by(STEP_MM as usize);
                    for along_mm in grid.chain(middle) {
                        let (at, rot) = on_wall(prop, &inner, side(wall), along_mm);
                        let plan = plan_at(prop, at, rot);
                        if !inner.contains_rect(&plan) || too_far(&plan) {
                            continue;
                        }
                        let off = middle.map_or(0, |m| i64::from((m - along_mm).abs()));
                        let rank = goal.map_or(0, |g| gap(&g, &plan) * 100 + off);
                        add(
                            rank,
                            DecorDef::OnWall {
                                prop: prop.id.clone(),
                                room: key_of(self.room),
                                wall,
                                along_mm,
                                height_mm: *height_mm,
                                curtain: false,
                            },
                        );
                    }
                }
            }
            GroupPlace::Free { .. } => {
                for rot in PoseDef::ROTATIONS {
                    for y in (inner.y0..=inner.y1).step_by(STEP_MM as usize) {
                        for x in (inner.x0..=inner.x1).step_by(STEP_MM as usize) {
                            let plan = plan_at(prop, [x, y], rot);
                            let around = plan.grow(group.clear_mm);
                            if inner.contains_rect(&around)
                                && !too_far(&plan)
                                && self.is_open(prop, &plan)
                                && !self.solid().any(|f| f.overlaps(&around))
                                && !self.room.hard().any(|h| h.overlaps(&around))
                            {
                                // Auf den Meter genau nah, damit nicht alle gleich stehen.
                                let rank = goal.map_or(0, |g| gap(&g, &plan) / 1_000);
                                add(rank, self.on_ground(prop, [x, y], rot));
                            }
                        }
                    }
                }
            }
            GroupPlace::Beside { spots, .. } => {
                let Some(p) = target else {
                    return Vec::new();
                };
                for (i, s) in spots.iter().enumerate() {
                    let (dx, dy) = rotate(s.x_mm, s.z_mm, p.pose.rot);
                    let at = [p.pose.x_mm + dx, p.pose.y_mm + dy];
                    let rot = (p.pose.rot + s.rot) % 360;
                    if self.is_open(prop, &plan_at(prop, at, rot)) {
                        add(i as i64, self.on_ground(prop, at, rot));
                    }
                }
            }
            GroupPlace::OnTop { y_mm, spots, .. } => {
                let Some(p) = target else {
                    return Vec::new();
                };
                for (i, s) in spots.iter().enumerate() {
                    add(
                        i as i64,
                        DecorDef::OnObject {
                            prop: prop.id.clone(),
                            object: p.object.clone(),
                            x_mm: s.x_mm,
                            y_mm: *y_mm,
                            z_mm: s.z_mm,
                            rot: s.rot,
                        },
                    );
                }
            }
            GroupPlace::Window { .. } => {}
        }
        out.sort_by_key(|(key, _)| *key);
        out.into_iter().map(|(_, def)| def).collect()
    }

    /// Plätze an einer Wand als Mitte, dazu, ob das Prop dort an eine Ecke, ein Möbel oder
    /// eine Türvorzone anschließt.
    fn along(&self, prop: &Prop, side: Side) -> Vec<(i32, bool)> {
        let inner = self.room.inner;
        let hull = plan_at(prop, [0, 0], side.back_to_wall_rot());
        let along_x = matches!(side, Side::North | Side::South);
        let span = |r: &PlanRect| match along_x {
            true => (r.x0, r.x1),
            false => (r.y0, r.y1),
        };
        let (low, high) = span(&hull);
        let (wide, (from, to)) = (high - low, span(&inner));
        let (at, rot) = on_wall(prop, &inner, side, from);
        let strip = plan_at(prop, at, rot);
        let strip = match along_x {
            true => PlanRect::new(inner.x0, strip.y0, inner.x1, strip.y1),
            false => PlanRect::new(strip.x0, inner.y0, strip.x1, inner.y1),
        };
        let mut starts = vec![(from, true), (to - wide, true)];
        let neighbours = self.solid().chain(self.room.hard().copied());
        for (a, b) in neighbours.filter(|r| r.overlaps(&strip)).map(|r| span(&r)) {
            starts.extend([(a - SEAM_MM - wide, true), (b + SEAM_MM, true)]);
        }
        let grid = (from..=to - wide).step_by(STEP_MM as usize);
        starts.extend(grid.map(|s| (s, false)));
        starts.retain(|&(s, _)| (from..=to - wide).contains(&s));
        let middle = |(s, snug)| (s + wide.div_euclid(2), snug);
        starts.into_iter().map(middle).collect()
    }

    /// Grundflächen der Möbel und der Kulisse, die im Weg ist.
    fn solid(&self) -> impl Iterator<Item = PlanRect> {
        let here = self.town.furn.placements.iter();
        let here = here.filter(|p| p.place == self.space.place);
        here.filter_map(|p| p.footprint)
            .chain(self.blocking.iter().filter_map(|i| i.footprint))
    }

    /// Schneller Vorabtest für etwas am Boden; genau prüft [`Self::is_sound`].
    fn is_open(&self, prop: &Prop, plan: &PlanRect) -> bool {
        if !self.room.inner.contains_rect(plan) {
            return false;
        }
        let high = prop.max_mm[1] - prop.min_mm[1];
        if high <= FLAT_MM {
            return true;
        }
        let town = self.town;
        let mut windows = town
            .gb
            .windows
            .iter()
            .filter(|w| w.place == self.space.place);
        let mut here = town.furn.placements.iter();
        !windows.any(|w| high > w.sill_mm && w.edge.band(WINDOW_MM).overlaps(plan))
            && !self.room.hard().any(|h| h.overlaps(plan))
            && !self.fronts.iter().any(|f| f.overlaps(plan))
            && !here.any(|p| {
                p.place == self.space.place
                    && (p.footprint.is_some_and(|f| f.overlaps(plan))
                        || (p.slots.iter()).any(|s| s.clearance.is_some_and(|c| c.overlaps(plan))))
            })
    }

    fn front_is_free(&self, plan: &PlanRect, rot: u16) -> bool {
        let front = ahead(plan, rot);
        !self.solid().any(|f| f.overlaps(&front))
    }

    /// Steht oder liegt am Boden: Durch Niedriges geht man hindurch.
    fn on_ground(&self, prop: &Prop, [x_mm, y_mm]: [i32; 2], rot: u16) -> DecorDef {
        let (low, prop, room) = (prop.is_low(), prop.id.clone(), key_of(self.room));
        if low {
            DecorDef::OnFloor {
                prop,
                room,
                x_mm,
                y_mm,
                rot,
            }
        } else {
            DecorDef::Standing {
                prop,
                room,
                x_mm,
                y_mm,
                rot,
            }
        }
    }

    /// Stellt das Prop der Gruppe nach `def` und seine Teile auf Probe auf. `complete`: Es
    /// zählt nur, wenn alles Platz hat, was daneben gehört.
    fn try_out(
        &self,
        group: &DecorGroup,
        luck: &Luck,
        prop: &Prop,
        def: DecorDef,
        complete: bool,
    ) -> Option<Vec<Piece<'a>>> {
        let id = self.pieces.len();
        let make = |def: DecorDef, prop: &Prop, anchor: bool| {
            let decor = Decor {
                file: self.file.to_owned(),
                key: format!("{} › {} › {}", self.room.key, group.id, prop.id),
                def,
            };
            let town = self.town;
            let decor = Cow::Owned(decor);
            let mut p = piece(decor, prop, self.space, self.room, town.objects);
            p.group = Some((id, anchor));
            p
        };
        let anchor = make(def, prop, true);
        let mut new = Vec::new();
        if !self.is_sound(&anchor, &new) {
            return None;
        }
        new.push(anchor);
        for (part, n) in group.parts.iter().zip((10..).step_by(10)) {
            if !luck.hits(n, part.percent()) {
                continue;
            }
            let anchor = &new[0];
            let floor = floor_elevation_mm(anchor.placed.floor);
            let [x0, _, z0] = anchor.placed.origin_mm;
            let turn = anchor.placed.rot;
            let fitting = luck.order(n + 1, part.props()).find_map(|id| {
                let prop = self.town.set.props.get(id)?;
                let p = match part {
                    DecorPart::On {
                        x_mm,
                        y,
                        z_mm,
                        rot,
                        turn: loose,
                        ..
                    } => {
                        let (dx, dy) = rotate_any(*x_mm, *z_mm, turn);
                        let loose = luck.roll(n + 2) % (u64::from(*loose) + 1);
                        let top = anchor.placed.max_mm[1] - floor;
                        let base = anchor.placed.min_mm[1] - floor;
                        let def = DecorDef::OnDecor {
                            prop: prop.id.clone(),
                            room: key_of(self.room),
                            x_mm: x0 + dx,
                            y_mm: z0 + dy,
                            height_mm: y.map_or(top, |y| base + y.0),
                            rot: (turn + rot + loose as u16) % 360,
                        };
                        let p = make(def, prop, false);
                        p.sits_on(anchor).then_some(p)
                    }
                    DecorPart::Beside {
                        x_mm, z_mm, rot, ..
                    } => {
                        let (dx, dy) = rotate(*x_mm, *z_mm, turn);
                        let (at, rot) = ([x0 + dx, z0 + dy], (turn + rot) % 360);
                        let open = self.is_open(prop, &plan_at(prop, at, rot));
                        open.then(|| make(self.on_ground(prop, at, rot), prop, false))
                    }
                }?;
                self.is_sound(&p, &new).then_some(p)
            });
            match fitting {
                Some(p) => new.push(p),
                None if complete && matches!(part, DecorPart::Beside { .. }) => return None,
                None => {}
            }
        }
        Some(new)
    }

    /// Hätte der Validator nichts daran auszusetzen, wenn `new` schon steht?
    fn is_sound(&self, p: &Piece, new: &[Piece]) -> bool {
        if self.pieces.iter().chain(new).any(|o| p.clashes(o)) {
            return false;
        }
        let check = Check {
            def: self.town.def,
            gb: self.town.gb,
            furn: self.town.furn,
            faulty: self.town.faulty,
            room: self.room,
        };
        let mut problems = Vec::new();
        check.own_place(p, &mut problems);
        if problems.is_empty() {
            check.surroundings(p, self.town.switches, &mut problems);
        }
        if !problems.is_empty() || !p.placed.blocks {
            return problems.is_empty();
        }
        let also = new.iter().filter(|n| n.placed.blocks).chain([p]);
        let mut blocking = self.blocking.clone();
        blocking.extend(also.map(obstacle));
        self.paths.worse(&blocking).is_none()
            && niches(self.room, &self.paths.items, &blocking).is_subset(&self.niches)
    }
}

/// In der Reihenfolge von `Room::walls`.
const WALLS: [WallSide; 4] = [
    WallSide::North,
    WallSide::East,
    WallSide::South,
    WallSide::West,
];

fn key_of(room: &Room) -> String {
    room.key.clone()
}

fn plan_at(prop: &Prop, [x, y]: [i32; 2], rot: u16) -> PlanRect {
    Body::of(prop, [x, 0, y], rot).plan()
}

/// Streifen vor der Vorderseite.
fn ahead(plan: &PlanRect, rot: u16) -> PlanRect {
    let PlanRect { x0, y0, x1, y1 } = *plan;
    match Side::front_of(rot) {
        Side::North => PlanRect::new(x0, y0 - FRONT_MM, x1, y0),
        Side::East => PlanRect::new(x1, y0, x1 + FRONT_MM, y1),
        Side::South => PlanRect::new(x0, y1, x1, y1 + FRONT_MM),
        Side::West => PlanRect::new(x0 - FRONT_MM, y0, x0, y1),
    }
}

/// Abstand zweier Rechtecke (mm, Summe beider Achsen).
fn gap(a: &PlanRect, b: &PlanRect) -> i64 {
    let axis = |a0: i32, a1: i32, b0: i32, b1: i32| i64::from((b0 - a1).max(a0 - b1).max(0));
    axis(a.x0, a.x1, b.x0, b.x1) + axis(a.y0, a.y1, b.y0, b.y1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Auswahl ist fest: Andere Zahlen stellten alle Wohnungen um.
    #[test]
    fn auswahl_ist_fest_und_gestreut() {
        let luck = Luck::new(&["a_flat_1_living", "regal"]);
        assert_eq!(
            luck.roll(0),
            Luck::new(&["a_flat_1_living", "regal"]).roll(0)
        );
        assert_ne!(Luck::new(&["ab", "c"]).0, Luck::new(&["a", "bc"]).0);
        let hits = (0..1_000).filter(|&n| luck.hits(n, 30)).count();
        assert!((250..350).contains(&hits), "{hits}");
        let props = ["a", "b", "c"].map(str::to_owned);
        let all: BTreeSet<&str> = luck.order(5, &props).collect();
        assert_eq!(all.len(), 3);
    }
}
