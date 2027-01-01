//! Der Zufallsspieler: Er sieht, was die Ansicht zeigt, und drückt darin wahllos Tasten.
//!
//! Er hält sich an die Grenzen der Ansicht, sonst fände er Fehler, die niemand auslösen kann:
//! Er geht nur durch Türen, die für ihn offen sind, steht still, solange er etwas tut, und
//! sendet vor jeder Wahl seine Pose. Dafür tut er, was ein Mensch nicht täte oder nur aus
//! Versehen: alles sofort wieder abbrechen, gesperrte Zeilen wählen, mit vollen Händen
//! weitergreifen, den Autopiloten zappeln lassen.

use crate::game::{Game, Step};
use city_content::GRID_CELL_METERS;
use city_core::geom::mm_to_world;
use city_core::hash::splitmix64;
use city_core::{
    Intent, ItemAction, ItemId, LapseGoal, Money, ObjectId, PlaceId, RepairBy, SimTime, TimeScale,
};
use city_graybox::furnish_registry;
use city_sim::access::{door_blocked, visitor_access};
use city_sim::player::{PlayerEventKind, PlayerOption, PlayerPhase, Stop};
use city_sim::scheduler::AgentIndex;
use city_sim::{ItemLocation, Items, Location, SimWorld, object_id};
use std::collections::{BTreeMap, VecDeque};

const EYE: i32 = 1_650;
const FLOOR: i32 = (city_nav::FLOOR_HEIGHT_METERS * 1000.0) as i32;

/// Zufall aus einem festen Seed.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(splitmix64(seed ^ 0x5A75_F411))
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(1);
        splitmix64(splitmix64(self.0)) % n.max(1)
    }

    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        from.get(self.below(from.len() as u64) as usize)
    }

    fn between(&mut self, low: i32, high: i32) -> i32 {
        low + self.below((high - low).max(0) as u64 + 1) as i32
    }
}

/// Was im Viertel wo steht.
pub struct Map {
    /// Je Ort Rechteck in mm und Höhe des Bodens.
    rooms: BTreeMap<PlaceId, ([i32; 4], i32)>,
    objects: BTreeMap<PlaceId, Vec<ObjectId>>,
    at: BTreeMap<ObjectId, [i32; 2]>,
    district: String,
}

impl Map {
    pub fn new(game: &Game) -> Self {
        let district = game.start.scenario.districts()[0].clone();
        let layout = game.registry.district_layout(&district).unwrap();
        let cell = (GRID_CELL_METERS * 1000.0) as i32;
        let rooms = layout.place_ids().values().filter_map(|&place| {
            let meta = layout.place_meta(place)?;
            let r = meta.rect?;
            let rect = [r.x, r.y, r.x + r.w as i32, r.y + r.h as i32].map(|c| c * cell);
            Some((place, (rect, i32::from(meta.floor) * FLOOR)))
        });
        let rooms = rooms.collect();
        let mut objects: BTreeMap<PlaceId, Vec<ObjectId>> = BTreeMap::new();
        for o in layout.placed_objects() {
            let id = object_id(&district, &o.key);
            objects.entry(o.place).or_default().push(id);
        }
        let (_, furniture) = furnish_registry(&game.registry, &district).unwrap();
        let at = furniture.placements.iter().filter_map(|p| {
            let f = p.footprint?;
            let id = object_id(&district, &p.object);
            Some((id, [f.x0.midpoint(f.x1), f.y0.midpoint(f.y1)]))
        });
        Self {
            rooms,
            objects,
            at: at.collect(),
            district,
        }
    }

    /// Augen in der Mitte von `place`, in mm.
    pub fn middle(&self, place: PlaceId) -> [i32; 3] {
        let ([x0, y0, x1, y1], floor) = self.rooms[&place];
        [x0.midpoint(x1), floor + EYE, y0.midpoint(y1)]
    }

    pub fn objects(&self, place: PlaceId) -> &[ObjectId] {
        self.objects.get(&place).map_or(&[], Vec::as_slice)
    }

    /// Alle Orte mit Grundriss, zu denen er jetzt käme, je mit dem Ort davor.
    pub fn reachable(&self, game: &Game, from: PlaceId) -> BTreeMap<PlaceId, PlaceId> {
        let sim = &game.sim;
        let layout = game.registry.district_layout(&self.district).unwrap();
        let access = sim.player_access();
        let access = access.unwrap_or_else(|| visitor_access(sim.world()));
        let mut before = BTreeMap::from([(from, from)]);
        let mut open = VecDeque::from([from]);
        while let Some(here) = open.pop_front() {
            for edge in layout.graph().neighbors(here) {
                let to = edge.to;
                if self.rooms.contains_key(&to)
                    && !before.contains_key(&to)
                    && !door_blocked(layout, here, to, &access)
                {
                    before.insert(to, here);
                    open.push_back(to);
                }
            }
        }
        before
    }

    pub fn place(&self, game: &Game, key: &str) -> PlaceId {
        let layout = game.registry.district_layout(&self.district).unwrap();
        layout.place_id(key).unwrap()
    }
}

pub fn here(sim: &SimWorld) -> PlaceId {
    let world = sim.world();
    let entity = world.resource::<AgentIndex>().0[&sim.player().unwrap()];
    world.get::<Location>(entity).unwrap().place
}

/// Worauf er an einem Tag Lust hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mood {
    /// Von allem etwas.
    Any,
    /// Läden, Ware, Automat.
    Shop,
    /// Bewerben, arbeiten, kündigen, Jobs annehmen und liegen lassen.
    Work,
    /// Zu Hause: schlafen, kochen, abbrechen.
    Home,
    /// Gegenstände aufheben und herumlegen.
    Litter,
    /// Autopilot an und aus.
    Flicker,
}

const MOODS: [Mood; 6] = [
    Mood::Any,
    Mood::Shop,
    Mood::Work,
    Mood::Home,
    Mood::Litter,
    Mood::Flicker,
];

pub struct Player {
    dice: Dice,
    map: Map,
    /// Fuß in mm, `None`: Die Simulation hat ihn bewegt.
    foot: Option<[i32; 2]>,
    yaw: f32,
    /// Zuletzt gesendeter Wunsch, `None` vor dem ersten.
    autopilot: Option<bool>,
    scale: TimeScale,
    mood: Mood,
    mood_until: SimTime,
    end: SimTime,
    /// Er hatte schon einmal ein Haus und kennt seitdem dessen Wohnungen.
    flats: Vec<String>,
    /// Höchste Nummer eines Bewerbers, den er sah.
    last_applicant: u32,
    /// Ab dieser Nummer ist die Post neu.
    next_post: u64,
    /// Wie oft er etwas tat und was die Simulation antwortete.
    pub done: BTreeMap<String, u64>,
}

type Played = Result<(), String>;

impl Player {
    pub fn new(seed: u64, game: &Game) -> Self {
        Self {
            dice: Dice::new(seed),
            map: Map::new(game),
            foot: None,
            yaw: 0.0,
            autopilot: None,
            scale: game.sim.inputs().time_scale,
            mood: Mood::Any,
            mood_until: SimTime::ZERO,
            end: SimTime::ZERO,
            flats: Vec::new(),
            last_applicant: 0,
            next_post: 0,
            done: BTreeMap::new(),
        }
    }

    /// Spielt bis `end`.
    pub fn play(&mut self, game: &mut Game, end: SimTime) -> Played {
        self.end = end;
        while game.sim.now() < end {
            if game.sim.now() >= self.mood_until {
                self.mood = MOODS[self.dice.below(MOODS.len() as u64) as usize];
                let hours = 1 + self.dice.below(12);
                self.mood_until = game.sim.now() + hours * SimTime::TICKS_PER_HOUR;
            }
            self.turn(game)?;
            self.pass_time(game, end)?;
            self.read_post(game);
        }
        Ok(())
    }

    /// Zählt neue Nachrichten nach ihrer Art: Was ihm geschah, steht im Postfach.
    fn read_post(&mut self, game: &Game) {
        for message in game
            .sim
            .player_messages()
            .filter(|m| m.id >= self.next_post)
        {
            let kind = format!("{:?}", message.kind);
            let name = kind.split([' ', '(', '{']).next().unwrap_or_default();
            *self.done.entry(format!("Post: {name}")).or_default() += 1;
        }
        let last = game.sim.player_messages().last();
        self.next_post = last.map_or(self.next_post, |m| m.id + 1);
    }

    fn count(&mut self, what: impl Into<String>) {
        *self.done.entry(what.into()).or_default() += 1;
    }

    fn send(&mut self, game: &mut Game, intent: Intent) -> Played {
        if let Intent::SetTimeScale(scale) = intent {
            self.scale = scale;
        }
        match intent {
            Intent::SetAutopilot(on) => self.autopilot = Some(on),
            Intent::PlayerPose { .. }
            | Intent::ChooseInteraction { .. }
            | Intent::AbortInteraction
            | Intent::CompleteInteraction { .. }
            | Intent::AutomateInteraction
            | Intent::UseItem { .. } => self.autopilot = Some(false),
            _ => {}
        }
        game.apply(Step::Send(intent))
    }

    /// Steuert er von Hand? Sonst schickt die Ansicht keine Pose.
    fn by_hand(&self, game: &Game) -> bool {
        // Wie `Clockwork::autopilot`: Vor dem nächsten Tick gilt der zuletzt gesendete Wunsch.
        !self.autopilot.unwrap_or_else(|| game.sim.autopilot())
    }

    fn pose(&mut self, game: &mut Game) -> Played {
        if !self.by_hand(game) {
            self.foot = None;
            return Ok(());
        }
        if game.sim.inputs().player_pose.is_none() {
            // Die Ansicht stellt ihn dorthin, wo die Simulation ihn hat.
            self.foot = None;
        }
        let place = here(&game.sim);
        let Some(&(rect, floor)) = self.map.rooms.get(&place) else {
            return Ok(());
        };
        let foot = match self.foot {
            Some(foot) => foot,
            None => self.spot(rect),
        };
        self.foot = Some(foot);
        let position = mm_to_world([foot[0], floor + EYE, foot[1]]);
        let (yaw, pitch) = (self.yaw, -10.0);
        self.send(
            game,
            Intent::PlayerPose {
                position,
                yaw,
                pitch,
            },
        )
    }

    fn spot(&mut self, [x0, y0, x1, y1]: [i32; 4]) -> [i32; 2] {
        let margin = 200;
        [
            self.dice.between(x0 + margin, x1 - margin),
            self.dice.between(y0 + margin, y1 - margin),
        ]
    }

    /// Nie über das Ende hinaus: Der Runner rechnet nur ganze Spieltage.
    fn ticks(&mut self, game: &mut Game, ticks: u64) -> Played {
        let at = (game.sim.now() + ticks).min(self.end);
        game.apply(Step::Until(at))
    }

    /// Steht neben `object`.
    fn step_to(&mut self, object: ObjectId, place: PlaceId) {
        if let (Some(&[x, y]), Some(&([x0, y0, x1, y1], _))) =
            (self.map.at.get(&object), self.map.rooms.get(&place))
        {
            let near = |dice: &mut Dice, c: i32, low: i32, high: i32| {
                dice.between(c - 900, c + 900).clamp(low + 50, high - 50)
            };
            self.foot = Some([
                near(&mut self.dice, x, x0, x1),
                near(&mut self.dice, y, y0, y1),
            ]);
        }
    }

    /// Geht durch offene Türen nach `to`, Ort für Ort.
    fn walk(&mut self, game: &mut Game, to: PlaceId) -> Played {
        for _ in 0..40 {
            let from = here(&game.sim);
            // In der Schlange darf er gehen und verliert damit seinen Platz.
            let held = game.sim.player_task();
            let held = held.is_some_and(|t| !matches!(t.phase, PlayerPhase::Queued { .. }));
            if from == to || !self.by_hand(game) || held {
                break;
            }
            let before = self.map.reachable(game, from);
            if !before.contains_key(&to) {
                break;
            }
            let mut next = to;
            while before[&next] != from {
                next = before[&next];
            }
            let (rect, floor) = self.map.rooms[&next];
            let foot = self.spot(rect);
            (self.foot, self.yaw) = (Some(foot), self.dice.between(-180, 179) as f32);
            self.send(
                game,
                Intent::PlayerPose {
                    position: mm_to_world([foot[0], floor + EYE, foot[1]]),
                    yaw: self.yaw,
                    pitch: 0.0,
                },
            )?;
            let ticks = 1 + self.dice.below(30);
            self.ticks(game, ticks)?;
        }
        Ok(())
    }

    fn goal(&mut self, game: &Game) -> Option<PlaceId> {
        let from = here(&game.sim);
        let reachable = self.map.reachable(game, from);
        let layout = game.registry.district_layout(&self.map.district).unwrap();
        let wanted: &[&str] = match self.mood {
            Mood::Any | Mood::Flicker => &[],
            Mood::Shop => &["kiosk_", "bakery_", "food"],
            Mood::Work => &["bakery_", "kiosk_", "community_", "b_flat", "sidewalk"],
            Mood::Home => &["a_flat_2", "shelter"],
            Mood::Litter => &["sidewalk", "a_", "yard", "court", "tram"],
        };
        let mut places: Vec<PlaceId> = reachable.into_keys().collect();
        if !self.dice.percent(15) {
            places.retain(|&p| !self.map.objects(p).is_empty());
        }
        let liked: Vec<PlaceId> = places
            .iter()
            .copied()
            .filter(|&p| {
                let key = layout.place_key(p).unwrap_or_default();
                wanted.iter().any(|w| key.starts_with(w))
            })
            .collect();
        if self.dice.percent(35) {
            // Wo es etwas gibt, das er noch selten tat.
            let offered = |p: PlaceId| {
                let placed = layout.placed_objects().iter().filter(move |o| o.place == p);
                placed.flat_map(|o| &game.registry.objects[&o.object_type].interactions)
            };
            let seldom = |p: &PlaceId| offered(*p).map(|i| self.begun(i)).min();
            let least = places.iter().filter_map(seldom).min();
            let new: Vec<PlaceId> = (places.iter().copied())
                .filter(|p| least.is_some() && seldom(p) == least)
                .collect();
            return self.dice.pick(&new).copied();
        }
        let from = if liked.is_empty() || self.dice.percent(20) {
            &places
        } else {
            &liked
        };
        self.dice.pick(from).copied()
    }

    /// Ein Einfall.
    fn turn(&mut self, game: &mut Game) -> Played {
        // Am ehesten geht beim Laden etwas verloren, das gerade läuft.
        let running = game.sim.autopilot() || game.sim.player_task().is_some();
        if self.dice.percent(if running { 10 } else { 3 }) {
            self.count("speichern und laden");
            if game.sim.autopilot() {
                self.count("im Autopilot laden");
            } else if running {
                self.count("mitten in einer Tätigkeit laden");
            }
            game.apply(Step::Reload)?;
        }
        // Ohne Haus wird nicht gewürfelt: Die übrigen Spiele bleiben, wie sie waren.
        if !game.sim.player_flats().is_empty() {
            self.flats = (game.sim.player_flats().into_iter())
                .map(|f| f.unit)
                .collect();
        }
        if !self.flats.is_empty() && self.dice.percent(12) {
            return self.letting(game);
        }
        let busy = game.sim.player_task().is_some();
        let autopilot = !self.by_hand(game);
        let flicker = if self.mood == Mood::Flicker { 30 } else { 8 };
        if self.dice.percent(flicker) || autopilot && self.dice.percent(10) {
            return self.toggle(game);
        }
        match self.dice.below(100) {
            0..8 if busy && !autopilot => match self.goal(game) {
                Some(goal) => self.walk(game, goal),
                None => Ok(()),
            },
            0..40 if !busy && !autopilot => {
                if self.dice.percent(50)
                    && let Some(goal) = self.goal(game)
                {
                    self.walk(game, goal)?;
                }
                self.choose(game)
            }
            40..62 if !autopilot => self.item(game),
            62..74 if busy || self.dice.percent(20) => self.abort(game),
            74..78 => self.post(game),
            78..82 => self.door(game),
            82..86 if !autopilot => self.till(game),
            86..90 => {
                let scales = [
                    TimeScale::X1,
                    TimeScale::X5,
                    TimeScale::X20,
                    TimeScale::X120,
                    TimeScale::Headless,
                ];
                let scale = *self.dice.pick(&scales).unwrap();
                self.count(format!("Tempo {scale:?}"));
                self.send(game, Intent::SetTimeScale(scale))
            }
            90..92 => {
                // Beobachter: Die Kamera fliegt irgendwohin.
                let rooms: Vec<PlaceId> = self.map.rooms.keys().copied().collect();
                let (rect, floor) = self.map.rooms[self.dice.pick(&rooms).unwrap()];
                let [x, z] = self.spot(rect);
                self.count("Fokus");
                let position = mm_to_world([x, floor + EYE, z]);
                self.send(game, Intent::SetFocus { position })
            }
            _ => Ok(()),
        }
    }

    fn toggle(&mut self, game: &mut Game) -> Played {
        for _ in 0..=self.dice.below(3) {
            let on = self.by_hand(game);
            self.pose(game)?;
            self.count(if on { "Autopilot an" } else { "Autopilot aus" });
            self.send(game, Intent::SetAutopilot(on))?;
            if self.dice.percent(60) {
                let ticks = self.dice.below(3);
                self.ticks(game, ticks)?;
            }
        }
        Ok(())
    }

    fn abort(&mut self, game: &mut Game) -> Played {
        self.count("abbrechen");
        self.send(game, Intent::AbortInteraction)
    }

    fn options(&mut self, game: &Game) -> Vec<(ObjectId, PlayerOption)> {
        let objects = self.map.objects(here(&game.sim));
        let all = objects.iter().flat_map(|&object| {
            let options = game.sim.player_options(object);
            options.into_iter().map(move |o| (object, o))
        });
        all.filter(|(_, o)| !o.staff_only).collect()
    }

    fn choose(&mut self, game: &mut Game) -> Played {
        let all = self.options(game);
        let open: Vec<_> = all.iter().filter(|(_, o)| o.blocked.is_none()).collect();
        // Gesperrte Zeilen sendet die Ansicht nicht. Ein Bild später kann aber eine gesperrt
        // sein, die eben noch offen war.
        let (object, option) = if self.dice.percent(8) || open.is_empty() {
            match self.dice.pick(&all) {
                Some(any) => any.clone(),
                None => return Ok(()),
            }
        } else {
            let liked: Vec<_> = open.iter().filter(|(_, o)| self.likes(o)).collect();
            let seldom = open.iter().min_by_key(|(_, o)| self.begun(&o.interaction));
            if self.dice.percent(50) {
                (*seldom.unwrap()).clone()
            } else if liked.is_empty() || self.dice.percent(30) {
                (*self.dice.pick(&open).unwrap()).clone()
            } else {
                (**self.dice.pick(&liked).unwrap()).clone()
            }
        };
        let id = option.interaction.clone();
        self.step_to(object, here(&game.sim));
        self.pose(game)?;
        let choice = Intent::ChooseInteraction {
            object,
            interaction: id.clone(),
        };
        if self.dice.percent(3) {
            // Doppelt gedrückt.
            self.send(game, choice.clone())?;
        }
        self.send(game, choice)?;
        game.answers.clear();
        if self.dice.percent(8) {
            self.abort(game)?;
        }
        self.ticks(game, 1)?;
        let queued = |k: &PlayerEventKind| matches!(k, PlayerEventKind::Queued { .. });
        let queued = game.answers.iter().any(|e| queued(&e.kind));
        let answer = game.answers.iter().find(|e| e.interaction == id);
        let answer = match answer.map(|e| &e.kind) {
            Some(PlayerEventKind::Rejected(why)) => {
                if option.blocked.is_none() {
                    format!("! {id}: eben noch frei, dann {why}")
                } else {
                    format!("  {id}: gesperrt")
                }
            }
            Some(_) => format!("  {id}"),
            None => format!("  {id}: ohne Antwort"),
        };
        self.count(answer);
        if queued
            && self.dice.percent(25)
            && let Some(goal) = self.goal(game)
        {
            self.count("aus der Schlange gehen");
            return self.walk(game, goal);
        }
        if id == "bed.sleep" && self.dice.percent(70) {
            let until = game.sim.suggested_alarm(&id);
            let until = until.filter(|_| self.dice.percent(70));
            self.send(game, Intent::SetLapse(Some(LapseGoal { until })))?;
            self.send(game, Intent::SetTimeScale(TimeScale::X120))?;
        }
        Ok(())
    }

    /// Wie oft er `interaction` schon begann. Das Seltene reizt ihn, sonst sammelte er fast
    /// nur Flaschen.
    fn begun(&self, interaction: &str) -> u64 {
        let done = self.done.get(&format!("  {interaction}"));
        done.copied().unwrap_or_default()
    }

    fn likes(&self, option: &PlayerOption) -> bool {
        let id = option.interaction.as_str();
        let any = |starts: &[&str]| starts.iter().any(|s| id.starts_with(s));
        match self.mood {
            Mood::Any | Mood::Flicker => true,
            Mood::Shop => any(&["goods.", "checkout.", "foodbank.", "deposit."]),
            Mood::Work => any(&["job.", "gig.", "checkout.", "counter."]),
            Mood::Home => any(&["bed.", "pantry.", "stove.", "food.", "toilet.", "shower."]),
            Mood::Litter => any(&["trash_bin.", "area.", "goods.", "deposit."]),
        }
    }

    /// Greift nach etwas oder tut etwas mit dem, was er trägt.
    fn item(&mut self, game: &mut Game) -> Played {
        let place = here(&game.sim);
        let items = game.sim.world().resource::<Items>();
        let me = game.sim.player().unwrap();
        let carried: Vec<ItemId> = items.carried_by(me).map(|(id, _)| id).collect();
        let objects = self.map.objects(place).to_vec();
        let mut lying: Vec<(ItemId, Option<[i32; 2]>, Option<ObjectId>)> = Vec::new();
        for (id, item) in items.loose_in(place) {
            if let ItemLocation::Loose { pose, .. } = item.location {
                lying.push((id, Some([pose.x_cm * 10, pose.y_cm * 10]), None));
            }
        }
        for &object in &objects {
            let inside = items.in_object(object);
            lying.extend(inside.map(|(id, _)| (id, None, Some(object))));
        }
        let (item, action) = if !carried.is_empty() && self.dice.percent(65) {
            let item = *self.dice.pick(&carried).unwrap();
            let foot = self.foot.unwrap_or_default();
            let mut off = || self.dice.between(-2_200, 2_200);
            let (x, z) = (foot[0] + off(), foot[1] + off());
            let position = mm_to_world([x, 0, z]);
            let yaw = self.dice.below(360) as f32;
            let action = match self.dice.below(6) {
                0 => ItemAction::PutDown { position, yaw },
                1 => ItemAction::Discard { position, yaw },
                2 => ItemAction::Stow,
                3 => ItemAction::Consume,
                4 => ItemAction::PickUp,
                _ => match self.dice.pick(&objects) {
                    Some(&container) => {
                        self.step_to(container, place);
                        ItemAction::PutInto { container }
                    }
                    None => ItemAction::Stow,
                },
            };
            (item, action)
        } else if let Some(&(item, at, object)) = self.dice.pick(&lying) {
            if let Some(object) = object {
                self.step_to(object, place);
            }
            if at.is_some() {
                self.foot = at;
            }
            (item, ItemAction::PickUp)
        } else {
            return Ok(());
        };
        if self.by_hand(game) && game.sim.player_task().is_some() && !self.dice.percent(10) {
            return Ok(());
        }
        self.pose(game)?;
        self.send(game, Intent::UseItem { item, action })?;
        game.answers.clear();
        self.ticks(game, 1)?;
        let name = match action {
            ItemAction::PickUp => "aufheben",
            ItemAction::PutDown { .. } => "hinlegen",
            ItemAction::Discard { .. } => "wegwerfen",
            ItemAction::Stow => "umstecken",
            ItemAction::PutInto { .. } => "einwerfen",
            ItemAction::Consume => "verzehren",
        };
        let refused = |k: &PlayerEventKind| matches!(k, PlayerEventKind::ItemRejected { .. });
        let refused = game.answers.iter().any(|e| refused(&e.kind));
        let answer = if refused { ": geht nicht" } else { "" };
        self.count(format!("  {name}{answer}"));
        Ok(())
    }

    /// Postfach: lesen, melden, zahlen, über Mängel im eigenen Haus entscheiden.
    fn post(&mut self, game: &mut Game) -> Played {
        let broken = game.sim.player_house_defects();
        if !broken.is_empty() && self.dice.percent(50) {
            let object = self.dice.pick(&broken).unwrap().object;
            let (by, name) = if self.dice.percent(60) {
                (RepairBy::Myself, "Mangel im Haus: selbst")
            } else {
                (RepairBy::Craftsman, "Mangel im Haus: Handwerker")
            };
            self.count(name);
            let intent = Intent::DecideRepair { object, by };
            if self.dice.percent(15) {
                self.send(game, intent.clone())?;
            }
            return self.send(game, intent);
        }
        let bills: Vec<u32> = game.sim.player_bills().map(|(id, _)| id.0).collect();
        if !bills.is_empty() && self.dice.percent(25) {
            let bill = *self.dice.pick(&bills).unwrap();
            self.count("Rechnung zahlen");
            return self.send(game, Intent::PayBill { bill });
        }
        match self.dice.below(3) {
            0 => {
                let last = game.sim.player_messages().last().map(|m| m.id);
                let Some(up_to) = last else { return Ok(()) };
                self.count("Post lesen");
                self.send(game, Intent::MarkMessagesRead { up_to })
            }
            1 => {
                let defects = game.sim.player_defects();
                let Some(defect) = self.dice.pick(&defects) else {
                    return Ok(());
                };
                let object = defect.object;
                self.count("Mangel melden");
                self.send(game, Intent::ReportDefect { object })
            }
            _ => {
                let arrears = game.sim.player_rent().map(|r| r.arrears);
                let arrears = arrears.filter(|a| *a > Money::ZERO).unwrap_or(Money(100));
                self.count("Rückstand zahlen");
                let amount = Money(1 + self.dice.below(arrears.cents() as u64) as i64);
                self.send(game, Intent::PayArrears { amount })
            }
        }
    }

    /// Vermietet, auch was ihm nicht mehr gehört: inserieren, zurückziehen, zu- und absagen, mit
    /// alten Nummern und doppelt.
    fn letting(&mut self, game: &mut Game) -> Played {
        let waiting: Vec<u32> = (game.sim.player_applicants().iter())
            .map(|a| a.number)
            .collect();
        let seen = waiting.iter().copied().max().unwrap_or(0);
        self.last_applicant = self.last_applicant.max(seen);
        let (what, intent) = if waiting.is_empty() || self.dice.percent(40) {
            let empty = game.sim.player_flats().into_iter();
            let empty = empty.filter(|f| f.contract.is_none()).map(|f| f.unit);
            let empty: Vec<String> = empty.collect();
            let from = if empty.is_empty() || self.dice.percent(20) {
                &self.flats
            } else {
                &empty
            };
            let unit = self.dice.pick(from).cloned().unwrap_or_default();
            // Öfter inserieren als zurückziehen, sonst kommt nie jemand.
            let on = self.dice.percent(75);
            let what = if on { "inserieren" } else { "zurückziehen" };
            (what, Intent::AdvertiseFlat { unit, on })
        } else {
            let applicant = if self.dice.percent(20) {
                self.dice.below(u64::from(self.last_applicant) + 2) as u32
            } else {
                *self.dice.pick(&waiting).unwrap()
            };
            let accept = self.dice.percent(60);
            let what = if accept { "zusagen" } else { "absagen" };
            (what, Intent::AnswerApplicant { applicant, accept })
        };
        if self.dice.percent(15) {
            self.send(game, intent.clone())?;
        }
        self.send(game, intent)?;
        game.answers.clear();
        self.ticks(game, 1)?;
        let refused = (game.answers.iter()).find_map(|e| match &e.kind {
            PlayerEventKind::LettingRejected(why) => Some(format!(": {why}")),
            _ => None,
        });
        // Ohne den Betrag, sonst stünde jeder für sich.
        let refused = refused.map(|why| why.replace(char::is_numeric, ""));
        self.count(format!("  {what}{}", refused.unwrap_or_default()));
        Ok(())
    }

    fn door(&mut self, game: &mut Game) -> Played {
        let place = here(&game.sim);
        let layout = game.registry.district_layout(&self.map.district).unwrap();
        let from = layout.place_key(place).unwrap().to_owned();
        let edges = layout.graph().neighbors(place);
        let keys: Vec<String> = edges
            .iter()
            .filter_map(|e| layout.place_key(e.to).map(str::to_owned))
            .collect();
        self.pose(game)?;
        let on = self.dice.percent(50);
        if self.dice.percent(40) {
            self.count("Licht");
            return self.send(game, Intent::SwitchLamp { place: from, on });
        }
        let Some(to) = self.dice.pick(&keys).cloned() else {
            return Ok(());
        };
        self.count("Tür");
        self.send(game, Intent::SetDoor { from, to, open: on })
    }

    /// An der Kasse: fertig oder abgeben. Die Ansicht schickt das nur, solange jemand zahlt.
    fn till(&mut self, game: &mut Game) -> Played {
        let serving = game.sim.player_till().is_some_and(|t| t.customer.is_some());
        if !serving && !self.dice.percent(10) {
            return Ok(());
        }
        if self.dice.percent(50) {
            let quality = self.dice.below(1_001) as f32 / 1_000.0;
            let elapsed = self.dice.below(2_000);
            self.count("Kasse: fertig");
            self.send(game, Intent::CompleteInteraction { quality, elapsed })
        } else {
            self.count("Kasse: abgeben");
            self.send(game, Intent::AutomateInteraction)
        }
    }

    /// Zwischen zwei Einfällen: meist ein Augenblick, manchmal Stunden im Zeitraffer.
    fn pass_time(&mut self, game: &mut Game, end: SimTime) -> Played {
        let minute = SimTime::TICKS_PER_MINUTE;
        let ticks = match self.dice.below(100) {
            0..35 => self.dice.below(3),
            35..65 => self.dice.below(2 * minute),
            65..88 => self.dice.below(20 * minute),
            88..97 => self.dice.below(90 * minute),
            _ => self.dice.below(7 * 60 * minute),
        };
        if ticks > 5 * minute && game.sim.lapse().is_none() {
            // Warten geht zu Fuß nur im Zeitraffer, mit oder ohne Ziel.
            let until = self.dice.percent(50).then(|| game.sim.now() + ticks);
            if self.scale == TimeScale::X1 || self.dice.percent(30) {
                self.count("Zeitraffer");
                self.send(game, Intent::SetLapse(Some(LapseGoal { until })))?;
                let scale = game.sim.max_scale();
                self.send(game, Intent::SetTimeScale(scale))?;
            }
        }
        if self.scale == TimeScale::X1 {
            self.pose(game)?;
        }
        let target = (game.sim.now() + ticks).min(end);
        if self.scale == TimeScale::X1 {
            return game.apply(Step::Until(target));
        }
        // Wie im Takt der Ansicht: Endet der Zeitraffer, gilt im selben Tick 1×.
        if game.run_until_halt(target)? == Stop::Halt {
            self.count("Zeitraffer hält an");
            self.send(game, Intent::SetTimeScale(TimeScale::X1))?;
            if self.dice.percent(50) {
                self.pose(game)?;
            }
        }
        Ok(())
    }
}
