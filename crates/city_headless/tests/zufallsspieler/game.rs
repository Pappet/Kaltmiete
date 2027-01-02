//! Ein Spiel als Folge von Schritten und die Prüfung nach jedem davon.
//!
//! Der Zufallsspieler ([`crate::player`]) denkt sich die Schritte aus, [`Game::apply`] führt
//! sie aus. Dieselbe Folge läuft damit ohne Zufall noch einmal, auch gekürzt.

use crate::player::here;
use city_content::{Expectation, Registry, ScenarioDef, content_checksum};
use city_core::{Intent, Money, SimTime};
use city_headless::replay::replay;
use city_headless::save::{load, setup};
use city_headless::{
    NavMode, RunConfig, Violation, build_world, check_deposit_backed, run_with_intents,
};
use city_save::game::{SavedGame, Setup};
use city_save::replay::{REPLAY_FORMAT, ReplayHeader, ReplayWriter};
use city_sim::business::Businesses;
use city_sim::player::{PlayerEvent, PlayerEventKind, PlayerPhase, Stop};
use city_sim::{Items, ObjectIndex, ReturnCause, SimWorld, SmartObject};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn checksum() -> u64 {
    static SUM: OnceLock<u64> = OnceLock::new();
    *SUM.get_or_init(|| content_checksum(root().join("content")).unwrap())
}

pub fn content() -> Registry {
    Registry::load_dir(root().join("content")).unwrap()
}

/// Ein Schritt des Spiels.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Eingabe für den jetzigen Tick.
    Send(Intent),
    /// Rechnen bis zu dieser Zeit.
    Until(SimTime),
    /// Speichern und mit der geladenen Welt weiterspielen.
    Reload,
}

/// Absichtlich eingebaute Fehler, mit denen die Suche zeigt, dass sie etwas findet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sabotage {
    /// Jeder Abbruch schenkt ihm einen Cent.
    CentOnAbort,
    /// Laden vergisst, dass der Autopilot an ist.
    LoseAutopilot,
    /// Nichts macht ihn satt.
    NoFood,
}

/// Womit ein Spiel beginnt.
#[derive(Clone, Debug)]
pub struct Start {
    pub scenario: ScenarioDef,
    pub nav: NavMode,
    pub sabotage: Option<Sabotage>,
    /// Die Rate für das gekaufte Haus ist zu hoch für ihn.
    pub high_rate: bool,
}

impl Start {
    pub fn registry(&self) -> Registry {
        let mut registry = content();
        self.scenario.apply(&mut registry).unwrap();
        self.spoil(&mut registry);
        registry
    }

    /// Was am Content anders ist, auch beim Laden und Nachspielen.
    fn spoil(&self, registry: &mut Registry) {
        if self.high_rate {
            registry.balance.estate.weekly_rate = Money(90_000);
        }
        if self.sabotage == Some(Sabotage::NoFood) {
            let meals = [
                "stove.cook",
                "food.eat",
                "food.eat_out",
                "meal.eat",
                "staff.meal",
            ];
            for object in registry.objects.values_mut() {
                object.interactions.retain(|i| !meals.contains(&i.as_str()));
            }
        }
    }

    pub fn world(&self, registry: &Registry) -> SimWorld {
        let config = RunConfig {
            nav: self.nav,
            ..RunConfig::from_scenario(&self.scenario)
        };
        build_world(&config, registry).unwrap().0
    }

    pub fn setup(&self) -> Setup {
        setup(&self.scenario, self.nav)
    }
}

/// Die Meldung des letzten Absturzes mit Ort, sonst stünde nur da, dass es einen gab.
pub fn quiet_panics() {
    static HOOK: OnceLock<()> = OnceLock::new();
    HOOK.get_or_init(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if CATCHING.with_borrow(|c| *c) {
                PANIC.set(info.to_string().replace('\n', " "));
            } else {
                before(info);
            }
        }));
    });
}

thread_local! {
    static CATCHING: RefCell<bool> = const { RefCell::new(false) };
    static PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Macht aus einem Absturz einen Fehler.
pub fn caught<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    quiet_panics();
    let outer = CATCHING.replace(true);
    let result = catch_unwind(AssertUnwindSafe(run));
    CATCHING.set(outer);
    result.unwrap_or_else(|_| Err(format!("Absturz: {}", PANIC.take())))
}

pub struct Game {
    pub start: Start,
    pub registry: Registry,
    pub sim: SimWorld,
    watch: Watch,
    pub steps: Vec<Step>,
    /// Antworten seit dem letzten Abholen, für den Spieler.
    pub answers: Vec<PlayerEvent>,
    /// Zustands-Hashes unterwegs, höchstens alle zehn Spielminuten.
    hashes: Vec<(SimTime, u64)>,
}

impl Game {
    pub fn new(start: &Start) -> Self {
        let registry = start.registry();
        let sim = start.world(&registry);
        Self::of(start.clone(), registry, sim)
    }

    /// Eine Kopie, die mit `sim` weiterspielt.
    pub fn with(game: &Self, sim: SimWorld) -> Self {
        let registry = game.start.registry();
        Self::of(game.start.clone(), registry, sim)
    }

    fn of(start: Start, registry: Registry, mut sim: SimWorld) -> Self {
        sim.drain_player_events();
        Self {
            start,
            registry,
            watch: Watch::new(&sim),
            sim,
            steps: Vec::new(),
            answers: Vec::new(),
            hashes: Vec::new(),
        }
    }

    /// Führt einen Schritt aus und prüft danach alles. Der Schritt steht auch dann in
    /// [`Self::steps`], wenn er scheitert.
    pub fn apply(&mut self, step: Step) -> Result<(), String> {
        self.steps.push(step.clone());
        let now = self.sim.now();
        caught(|| {
            self.run(step)?;
            self.check()
        })
        .map_err(|e| format!("ab {now}: {e}"))
    }

    /// Rechnet wie die Ansicht über 1×: höchstens bis `target`, bis der Zeitraffer endet.
    /// Notiert ist nur, wie weit es ging.
    pub fn run_until_halt(&mut self, target: SimTime) -> Result<Stop, String> {
        let now = self.sim.now();
        let stop = caught(|| {
            let stop = self.sim.run_until_halt(target, true);
            Ok(stop)
        });
        let reached = if stop.is_ok() { self.sim.now() } else { target };
        self.steps.push(Step::Until(reached));
        let stop = stop.and_then(|stop| caught(|| self.check().map(|()| stop)));
        self.note_hash();
        stop.map_err(|e| format!("ab {now}: {e}"))
    }

    fn note_hash(&mut self) {
        let at = self.sim.now();
        let last = self.hashes.last().map_or(SimTime::ZERO, |(at, _)| *at);
        if at >= last + 10 * SimTime::TICKS_PER_MINUTE {
            self.hashes.push((at, self.sim.state_hash()));
        }
    }

    fn run(&mut self, step: Step) -> Result<(), String> {
        match step {
            Step::Send(intent) => {
                if matches!(intent, Intent::AbortInteraction)
                    && self.start.sabotage == Some(Sabotage::CentOnAbort)
                    && let Some(household) = self.sim.player_household()
                {
                    let account = city_sim::AccountId::Household(household);
                    self.sim
                        .inject_unbalanced_booking(&account, Money(1))
                        .unwrap();
                }
                self.watch.sent(&self.sim, &intent);
                let now = self.sim.now();
                self.sim.push_intent(now, intent).map_err(|e| e.to_string())
            }
            Step::Until(at) => {
                self.sim.run_until(at, true);
                self.note_hash();
                Ok(())
            }
            Step::Reload => {
                self.sim = self.reloaded()?;
                Ok(())
            }
        }
    }

    /// Die Welt nach Speichern und Laden, über die echten Bytes einer Datei.
    pub fn reloaded(&mut self) -> Result<SimWorld, String> {
        let (header, game) = SavedGame::capture(&mut self.sim, self.start.setup(), checksum());
        let mut file = Vec::new();
        game.write(&header, &mut file).map_err(|e| e.to_string())?;
        let (header, game) = SavedGame::read(file.as_slice()).map_err(|e| e.to_string())?;
        let mut registry = content();
        self.start.spoil(&mut registry);
        let loaded = load(header, game, &mut registry, checksum())?;
        if !loaded.report.corrections.is_empty() {
            return Err(format!("Laden korrigiert: {:?}", loaded.report.corrections));
        }
        if !loaded.same_hash {
            return Err("nach dem Laden ein anderer Hash".into());
        }
        let mut sim = loaded.sim;
        if self.start.sabotage == Some(Sabotage::LoseAutopilot) && sim.autopilot() {
            let now = sim.now();
            sim.push_intent(now, Intent::SetAutopilot(false)).unwrap();
        }
        Ok(sim)
    }

    fn check(&mut self) -> Result<(), String> {
        let events = self.sim.drain_player_events();
        self.watch.check(&self.sim, &events)?;
        self.answers.extend(events);
        Ok(())
    }

    /// Dieselben Eingaben ohne Speichern und Laden, durch das Protokollformat und das echte
    /// Nachspielen: An jedem notierten Tick muss derselbe Hash stehen.
    pub fn replays(&mut self) -> Result<(), String> {
        let begin = self.start.scenario.start_time().unwrap();
        let mut now = begin.unwrap_or(SimTime::ZERO);
        let header = ReplayHeader {
            format: REPLAY_FORMAT,
            scenario: self.start.setup().scenario,
            content_checksum: checksum(),
            load_agents: 0,
            nav: self.start.nav.name().into(),
            start_tick: now.ticks(),
            save: None,
        };
        let mut writer = ReplayWriter::new(Vec::new(), &header).unwrap();
        let mut hashes = self.hashes.iter().peekable();
        for step in &self.steps {
            match step {
                Step::Send(intent) => writer.intent(now, intent).unwrap(),
                Step::Until(at) => {
                    now = *at;
                    if let Some((tick, hash)) = hashes.next_if(|(tick, _)| *tick == now) {
                        writer.hash(*tick, *hash).unwrap();
                    }
                }
                Step::Reload => {}
            }
        }
        let file = writer.finish().unwrap();
        let report = caught(|| {
            let mut registry = content();
            self.start.spoil(&mut registry);
            replay(file.as_slice(), registry, checksum())
        })?;
        match report.divergence {
            Some(d) => Err(format!("Nachspielen weicht ab: {d:?}")),
            None if report.hashes != self.hashes.len() as u64 => {
                Err(format!("nur {} Hashes verglichen", report.hashes))
            }
            None => Ok(()),
        }
    }
}

impl Game {
    /// Alle Eingaben mit ihrem Tick.
    pub fn intents(&self) -> Vec<(SimTime, Intent)> {
        let begin = self.start.scenario.start_time().unwrap();
        let mut now = begin.unwrap_or(SimTime::ZERO);
        let mut out = Vec::new();
        for step in &self.steps {
            match step {
                Step::Send(intent) => out.push((now, intent.clone())),
                Step::Until(at) => now = *at,
                Step::Reload => {}
            }
        }
        out
    }

    /// Dasselbe Spiel im Szenario-Runner mit den Erwartungen `expectations`. Er hält alle
    /// zehn Minuten und an den Ladenschlüssen, am Ende steht derselbe Hash.
    pub fn meets(&mut self, expectations: &[Expectation]) -> Result<(), String> {
        let now = self.sim.now();
        assert_eq!(now.tick_of_day(), 0, "nur ganze Spieltage");
        let config = RunConfig {
            nav: self.start.nav,
            days: now.day(),
            expectations: expectations.to_vec(),
            ..RunConfig::from_scenario(&self.start.scenario)
        };
        let intents = self.intents();
        let registry = self.start.registry();
        let report = caught(|| run_with_intents(&config, &registry, &intents))?;
        let end = report.days.last().map(|d| d.hash.clone());
        let want = format!("{:016x}", self.sim.state_hash());
        if end.as_deref() != Some(&want) {
            return Err(format!("im Runner endet es mit {end:?} statt {want}"));
        }
        // Er selbst ist kein Kunde, der bleibt: Wer im Autopilot nach Ladenschluss die letzte
        // Kiste ins Lager trug, geht danach noch hinaus.
        let me = self.sim.player().unwrap().to_string();
        // Und wo er kassiert, fehlt dem Personal eine Theke, den ganzen Tag, wenn er will. Warum
        // das für die Bäcker schon ohne ihn gilt, steht in `aushilfe_8_tage.ron`.
        let attendance = Expectation::ShiftAttendance {
            min_share: 0.0,
            roles: BTreeMap::new(),
        };
        let taken = |v: &Violation| self.watch.served && v.rule == attendance.rule();
        let of_residents = |v: &&Violation| !v.message.ends_with(&format!(": {me}")) && !taken(v);
        match report.violations.iter().find(of_residents) {
            Some(v) => Err(format!("Erwartung „{}“: {} ({})", v.rule, v.message, v.at)),
            None => Ok(()),
        }
    }
}

/// Kürzt `steps`, solange `fails` gilt: erst große Stücke weg, dann einzelne Eingaben. Die
/// Zeiten bleiben, sonst wäre es ein anderes Spiel.
pub fn shrink(steps: &[Step], fails: impl Fn(&[Step]) -> bool) -> Vec<Step> {
    let mut steps = merged(steps.to_vec());
    let mut size = steps.len().div_ceil(2);
    loop {
        let mut from = 0;
        let mut shorter = false;
        while from < steps.len() {
            let chunk = from..(from + size).min(steps.len());
            let kept = |i: usize, s: &Step| !chunk.contains(&i) || matches!(s, Step::Until(_));
            let rest = steps.iter().enumerate().filter(|(i, s)| kept(*i, s));
            let rest = merged(rest.map(|(_, s)| s.clone()).collect());
            if rest.len() < steps.len() && fails(&rest) {
                (steps, shorter) = (rest, true);
            } else {
                from = chunk.end;
            }
        }
        if size == 1 && !shorter {
            return steps;
        }
        size = size.div_ceil(2);
    }
}

/// Zwei Wartezeiten nacheinander sind eine.
fn merged(steps: Vec<Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for step in steps {
        if let (Step::Until(_), Some(Step::Until(_))) = (&step, out.last()) {
            out.pop();
        }
        out.push(step);
    }
    out
}

/// Was sich nie ändern darf.
struct Watch {
    money: Money,
    gaps: BTreeMap<String, i64>,
    net: u64,
    /// Ungeklärte Wahlen dieses Ticks.
    chosen: usize,
    /// Inserate und Antworten an Bewerber dieses Ticks.
    letting: usize,
    /// Entscheidungen über Mängel im eigenen Haus ohne Antwort.
    repairs: usize,
    /// Etwas Begonnenes, dessen Ende er noch nicht erfahren hat.
    open: bool,
    /// Der letzte Wunsch dieses Ticks war ein Abbruch.
    aborted: bool,
    /// Er stand schon einmal im Dienst an einer Kasse.
    served: bool,
    /// Zeit der letzten Prüfung.
    last: SimTime,
}

/// Geldmenge ohne Startguthaben und Ströme von außen.
fn money_gap(sim: &SimWorld) -> Money {
    let l = sim.ledger();
    l.total_balance() - l.total_opening() - (l.total_inflow() - l.total_outflow())
}

fn gaps(sim: &SimWorld) -> BTreeMap<String, i64> {
    let items = sim.world().resource::<Items>();
    let mut goods: Vec<&str> = items.iter().map(|(_, i)| i.good.as_str()).collect();
    goods.sort_unstable();
    goods.dedup();
    goods
        .into_iter()
        .map(|g| (g.to_owned(), items.conservation_gap(g)))
        .collect()
}

/// Was nur das Sicherheitsnetz zurückgegeben hat: unbezahlte Ware nach einem Taskende.
fn net(sim: &SimWorld) -> u64 {
    let counters = sim.world().resource::<Items>().counters();
    let caught = counters.returned.iter();
    caught
        .filter(|((_, cause), _)| *cause == ReturnCause::TaskEnded)
        .map(|(_, n)| n)
        .sum()
}

impl Watch {
    fn new(sim: &SimWorld) -> Self {
        Self {
            money: money_gap(sim),
            gaps: gaps(sim),
            net: net(sim),
            chosen: 0,
            letting: 0,
            repairs: 0,
            open: false,
            aborted: false,
            served: false,
            last: sim.now(),
        }
    }

    fn sent(&mut self, sim: &SimWorld, intent: &Intent) {
        match intent {
            Intent::ChooseInteraction { .. } if sim.player().is_some() => self.chosen += 1,
            // Wer umschaltet, bekommt nicht auf alles eine Antwort.
            Intent::SetAutopilot(_) => (self.chosen, self.open) = (0, false),
            Intent::AdvertiseFlat { .. } | Intent::AnswerApplicant { .. } => self.letting += 1,
            Intent::DecideRepair { .. } | Intent::PayBill { .. } => self.repairs += 1,
            _ => {}
        }
        match intent {
            Intent::AbortInteraction => self.aborted = true,
            Intent::ChooseInteraction { .. } | Intent::UseItem { .. } | Intent::SetAutopilot(_) => {
                self.aborted = false
            }
            _ => {}
        }
    }

    fn check(&mut self, sim: &SimWorld, events: &[PlayerEvent]) -> Result<(), String> {
        let world = sim.world();
        let money = money_gap(sim);
        if money != self.money {
            return Err(format!("Geld: Lücke {}", money - self.money));
        }
        let gaps = gaps(sim);
        for (good, gap) in &gaps {
            let before = self.gaps.get(good).copied().unwrap_or(0);
            if *gap != before {
                return Err(format!("Ware `{good}`: Lücke {gap}, vorher {before}"));
            }
        }
        if let Some(v) = city_sim::goods::world_invariant_violations(world).first() {
            return Err(format!("Ware: {v}"));
        }
        if city_sim::goods::loose::ownerless_misplaced(world) > 0 {
            return Err("Ware ohne Eigentümer am falschen Ort".into());
        }
        if net(sim) != self.net {
            return Err("ein Task endete mit unbezahlter Ware".into());
        }
        let states = world.resource::<Businesses>().by_account.iter();
        let counters = states.map(|(k, s)| (k.clone(), s.counters.clone()));
        if let Some(v) = check_deposit_backed(&counters.collect()).first() {
            return Err(format!("Pfand: {v}"));
        }
        self.player(sim, events)
    }

    fn player(&mut self, sim: &SimWorld, events: &[PlayerEvent]) -> Result<(), String> {
        let now = sim.now();
        if sim.player().is_none() {
            return Err("der Spieler ist weg".into());
        }
        if let Some(funds) = sim.player_funds().filter(|f| *f < Money::ZERO) {
            return Err(format!("Kasse im Minus: {funds}"));
        }
        for (need, value) in sim.player_needs().unwrap().values {
            if !(0.0..=100.0).contains(&value) {
                return Err(format!("{need} bei {value}"));
            }
        }
        for flat in sim.player_flats() {
            if flat.contract.is_some() && flat.listing.is_some() {
                return Err(format!("vermietet und inseriert: {flat:?}"));
            }
        }
        if sim.player_house().is_none() && !sim.player_applicants().is_empty() {
            return Err("Bewerber ohne Haus".into());
        }
        let task = sim.player_task();
        let by_hand = sim.autopilot_since().is_none() && !sim.autopilot();
        if let Some(task) = &task {
            let end = match task.phase {
                PlayerPhase::Running { ends_at, .. } => ends_at,
                PlayerPhase::AwaitingPartners { until } => until,
                PlayerPhase::Queued { idle_at, .. } => idle_at,
            };
            if by_hand && end < now {
                return Err(format!("hängt, es ist {now}: {task:?}"));
            }
            let index = &sim.world().resource::<ObjectIndex>().0;
            let object = index.get(&task.object);
            let object = object.and_then(|&o| sim.world().get::<SmartObject>(o));
            if by_hand && now > self.last && object.is_some_and(|o| o.place != here(sim)) {
                return Err(format!("nicht dort, wo er etwas tut: {task:?}"));
            }
        }
        self.served |= sim.player_till().is_some();
        if sim.autopilot_since().is_some() && sim.player_till().is_some() {
            return Err("im Autopilot noch im Dienst an der Kasse".into());
        }
        let first = |k: &PlayerEventKind| {
            matches!(
                k,
                PlayerEventKind::Started { .. }
                    | PlayerEventKind::AwaitingPartners { .. }
                    | PlayerEventKind::Queued { .. }
                    | PlayerEventKind::Rejected(_)
                    // Angestellt und im selben Tick abgebrochen.
                    | PlayerEventKind::Aborted(_)
            )
        };
        for event in events {
            match event.kind {
                PlayerEventKind::Finished | PlayerEventKind::Aborted(_) => self.open = false,
                PlayerEventKind::Started { .. }
                | PlayerEventKind::AwaitingPartners { .. }
                | PlayerEventKind::Queued { .. } => self.open = true,
                _ => {}
            }
        }
        // Antworten kommen erst mit dem nächsten gerechneten Tick.
        if now > self.last {
            let answers = events.iter().filter(|e| first(&e.kind)).count();
            if answers < self.chosen {
                return Err(format!("{} Wahlen, {answers} Antworten", self.chosen));
            }
            // Die Vermietung antwortet immer genau einmal, auch im Autopilot.
            let letting = |k: &PlayerEventKind| {
                matches!(
                    k,
                    PlayerEventKind::FlatAdvertised { .. }
                        | PlayerEventKind::ApplicantAnswered { .. }
                        | PlayerEventKind::LettingRejected(_)
                )
            };
            let answers = events.iter().filter(|e| letting(&e.kind)).count();
            if answers != self.letting {
                let asked = self.letting;
                return Err(format!("Vermietung: {asked} Eingaben, {answers} Antworten"));
            }
            self.letting = 0;
            // Ebenso die Entscheidung über einen Mangel im eigenen Haus und die Rechnung dazu.
            let decided = |k: &PlayerEventKind| {
                matches!(
                    k,
                    PlayerEventKind::RepairDecided { .. }
                        | PlayerEventKind::RepairRejected(_)
                        | PlayerEventKind::BillPaid { .. }
                )
            };
            let answers = events.iter().filter(|e| decided(&e.kind)).count();
            if answers != self.repairs {
                let asked = self.repairs;
                return Err(format!(
                    "Mangel im Haus: {asked} Eingaben, {answers} Antworten"
                ));
            }
            self.repairs = 0;
            // Von selbst beginnt von Hand nichts, auch nicht Stunden später.
            if self.aborted && by_hand {
                let unpaid = sim.player_carried().into_iter().find(|c| c.unpaid);
                if task.is_some() || unpaid.is_some() {
                    return Err(format!("nach dem Abbruch noch {task:?} {unpaid:?}"));
                }
            }
            (self.chosen, self.aborted, self.last) = (0, false, now);
        }
        if by_hand && self.open && task.is_none() {
            return Err("eine Tätigkeit endete ohne Antwort".into());
        }
        Ok(())
    }
}
