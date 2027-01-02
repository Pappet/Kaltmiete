//! Der Spieler handelt (Issue #164, Notiz 0050): Was am Möbel im Fadenkreuz geht, was er
//! davon wählt und was er gerade tut.
//!
//! `E` beginnt, `Q` wählt die nächste Zeile, `F` bricht ab, alle nur zu Fuß. Die Ansicht
//! entscheidet nichts: Angebot und Sperrgründe kommen aus `SimWorld::player_options`, der
//! laufende Stand aus `player_task`, Antworten aus den `PlayerEvent`s. Wahl und Abbruch
//! gehen als Wunsch an den Takt ([`Clockwork::acts`]).
//!
//! **Ablauf je Bild**
//!
//! | Zeitpunkt | System |
//! | --- | --- |
//! | vor den festen Schritten, vor `player::input` | [`keys`] |
//! | `BridgeSet::Tick` | der Takt sendet Pose und Wunsch |
//! | danach, vor der Szene | [`answers`] |
//! | nach `aim` | [`offer`] |
//! | danach | Anzeige (`act_hud`) |
//!
//! [`keys`] gilt dem Angebot und dem Ort des letzten Bilds, denn das war zu sehen. Er steht
//! ab dem Tastendruck: Liefe er bis zur Antwort weiter, bräche an einer Türschwelle ab, was
//! er eben begonnen hat.
//!
//! `E` am Bett öffnet erst den Wecker (`lapse`), der dann wählt.
//! An einem losen Gegenstand und in der offenen Tasche sind die Zeilen Griffe ([`Row::does`],
//! `carry`): `E` sendet dann `UseItem`, und er bleibt dabei nicht stehen.
//! Steuert der Autopilot, ruht das alles (`autopilot`).
//!
//! Das Plugin gehört nur in Läufe mit Spieler.

use bevy::app::RunFixedMainLoop;
use bevy::input::InputSystems;
use bevy::prelude::*;
use city_content::{AccessContext, AccessPurpose, DistrictLayout, Registry};
use city_core::rules::Effect;
use city_core::{Intent, ItemAction, ItemId, ObjectId, PlaceId, SimTime, TimeScale};
use city_sim::player::{PlayerEvent, PlayerEventKind, PlayerPhase, PlayerTask};
use city_sim::{InteractionError, SimWorld};

use crate::act_text::{self, Row};
use crate::aim::{self, Aim, AimedObject};
use crate::autopilot;
use crate::bridge::{BridgeSet, Clockwork, Content, Sim};
use crate::camera::{ViewWindow, unfocused};
use crate::carry::{self, Bag, Drop};
use crate::gig_text;
use crate::lapse::Resting;
use crate::letting::Lettings;
use crate::menu::{self, Menu};
use crate::player::{self, Player, ViewMode, first_person, toggle};
use crate::post::{PAUSED, Post};
use crate::post_text::house;
use crate::recap;
use crate::till::Desk;
use crate::till_text::TAKE_OVER;

/// So lange steht eine Meldung (Echtsekunden).
pub const NOTE_SECONDS: f32 = 4.0;
const APPLY: &str = "job.apply";
const QUIT: &str = "job.quit";
/// So lange steht, dass es ein Glas zu viel war.
const TOO_MUCH_SECONDS: f32 = 8.0;
/// So lange steht die Meldung zur Räumung.
const EVICTED_SECONDS: f32 = 12.0;

/// Ticks, die bei 1× in dieser Echtzeit vergehen.
pub fn ticks_at_x1(seconds: f32) -> u64 {
    let rate = TimeScale::X1.ticks_per_real_second().unwrap_or_default();
    (seconds * rate as f32) as u64
}

/// Was der Spieler tut.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Doing {
    /// Laufende Interaktion, wie die Simulation sie nennt.
    pub task: Option<PlayerTask>,
    /// Er hat gewählt, die Antwort steht aus.
    unanswered: bool,
    /// Tick, für den er zuletzt abgebrochen hat.
    pub quit: Option<SimTime>,
    /// Er steht im Dienst an einer Kasse.
    on_duty: bool,
    /// Es gab ihn in diesem Lauf.
    lived: bool,
}

impl Doing {
    fn queued(&self) -> bool {
        let phase = self.task.as_ref().map(|t| t.phase);
        matches!(phase, Some(PlayerPhase::Queued { .. }))
    }

    /// Etwas ist im Gang, auch das Anstehen. Neues beginnt er dann nicht.
    pub fn busy(&self) -> bool {
        self.unanswered || self.task.is_some()
    }

    /// Er steht still, ab dem Tastendruck. In der Schlange darf er gehen.
    pub fn holds(&self) -> bool {
        self.unanswered || (self.task.is_some() && !self.queued())
    }
}

/// Was am Möbel im Fadenkreuz geht.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Offer {
    object: Option<ObjectId>,
    /// Der Gegenstand, wenn das Angebot einem gilt und keinem Möbel.
    item: Option<ItemId>,
    pub rows: Vec<Row>,
    /// Gewählte Interaktion. Eine ID, denn die Zeilen wechseln.
    selected: Option<String>,
    /// Mit `Q` gewählt. Sonst folgt die Auswahl dem, was geht.
    picked: bool,
    /// Den Raum des Möbels sperrt nur die Uhrzeit.
    closed: bool,
}

impl Offer {
    pub fn selected(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.rows.iter().position(|r| r.id == *id)
    }

    /// Die gewählte Zeile.
    pub fn row(&self) -> Option<&Row> {
        Some(&self.rows[self.selected()?])
    }

    /// Möbel und gewählte Zeile.
    pub fn chosen(&self) -> Option<(ObjectId, &Row)> {
        Some((self.object?, &self.rows[self.selected()?]))
    }

    /// Setzt Ziel und Zeilen. Die Auswahl steht auf der ersten Zeile, die geht, sonst auf
    /// der ersten; was mit `Q` gewählt ist, bleibt bis zum nächsten Ziel.
    ///
    /// Bewerben und Kündigen wählt nur `Q`: Rutschte die Auswahl nach dem Bezahlen dorthin,
    /// begänne es das nächste `E`. Nur wo es beim Hinsehen nichts anderes gibt, steht sie
    /// gleich auf der Bewerbung. Am Schwarzen Brett wählt immer `Q` ([`gig_text::AT_BOARD`]).
    fn set(&mut self, object: Option<ObjectId>, rows: Vec<Row>, closed: bool) {
        self.put((object, None), rows, closed);
    }

    fn put(
        &mut self,
        (object, item): (Option<ObjectId>, Option<ItemId>),
        rows: Vec<Row>,
        closed: bool,
    ) {
        let fresh = (object, item) != (self.object, self.item);
        if fresh {
            (self.selected, self.picked) = (None, false);
        }
        (self.object, self.item) = (object, item);
        (self.rows, self.closed) = (rows, closed);
        let of_board = |r: &Row| gig_text::AT_BOARD.contains(&r.id.as_str()) || r.id == house::BUY;
        let of_job = |r: &Row| [APPLY, QUIT].contains(&r.id.as_str()) || of_board(r);
        let kept = self.selected().map(|i| &self.rows[i]);
        let crowded = self.rows.len() > 1;
        if kept.is_none_or(|r| {
            !self.picked && (r.blocked.is_some() || of_job(r) && (crowded || of_board(r)))
        }) {
            let others = || self.rows.iter().filter(|r| !of_job(r));
            let only = self.rows.first().filter(|r| fresh && r.id == APPLY);
            let first = others()
                .find(|r| r.blocked.is_none())
                .or(kept.filter(|r| !of_job(r)))
                .or(others().next())
                .or(only.filter(|_| !crowded))
                .or(kept.filter(|r| !crowded && !of_board(r)));
            self.selected = first.map(|r| r.id.clone());
        }
    }

    /// Nächste Zeile, nach der letzten oder ohne Auswahl die erste.
    fn next(&mut self) {
        let i = self.selected().map_or(0, |i| i + 1);
        if let Some(row) = self.rows.get(i).or(self.rows.first()) {
            (self.selected, self.picked) = (Some(row.id.clone()), true);
        }
    }
}

/// Letzte Meldung.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// Leer, wenn keine steht.
    pub text: String,
    pub left: f32,
}

impl Note {
    /// Stand für eine Aufnahme: die Antwort auf die letzte Mängelmeldung oder dass ein Glas zu viel
    /// war, solange sie bei 1× stünde. Andere Meldungen gibt es in Aufnahmen nicht. `events` sind
    /// die Antworten seit dem letzten Bild.
    pub fn still(&mut self, sim: &SimWorld, events: &[PlayerEvent], registry: &Registry) {
        let defects = sim.player_defects();
        let last = defects.iter().filter_map(|d| Some((d.reported_at?, d)));
        let last = last.max_by_key(|(at, _)| *at);
        let last = last.filter(|(at, _)| sim.now() < *at + ticks_at_x1(NOTE_SECONDS));
        *self = Note::default();
        if let Some((at, defect)) = last {
            let answer = PlayerEvent {
                at,
                object: defect.object,
                interaction: String::new(),
                kind: PlayerEventKind::DefectReported {
                    deadline: defect.deadline,
                },
            };
            let text = act_text::note(&[answer], None, false, &defects, registry);
            self.show(text.unwrap_or_default(), NOTE_SECONDS);
        }
        let fresh = |e: &PlayerEvent| sim.now() < e.at + ticks_at_x1(TOO_MUCH_SECONDS);
        let too_much = |e: &&PlayerEvent| e.kind == PlayerEventKind::DrankTooMuch && fresh(e);
        if let Some(event) = events.iter().find(too_much) {
            let event = std::slice::from_ref(event);
            let text = act_text::note(event, None, false, &defects, registry);
            self.show(text.unwrap_or_default(), TOO_MUCH_SECONDS);
        }
    }

    pub fn show(&mut self, text: String, seconds: f32) {
        (self.text, self.left) = (text, seconds);
    }
}

pub struct ActPlugin;

impl Plugin for ActPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AimedObject>()
            .init_resource::<Doing>()
            .init_resource::<Offer>()
            .init_resource::<Note>()
            .add_systems(
                PreUpdate,
                escape
                    .after(InputSystems)
                    .before(menu::keys)
                    .before(recap::guard),
            )
            .add_systems(
                RunFixedMainLoop,
                (keys, paused_keys)
                    .chain()
                    .run_if(first_person)
                    .after(toggle)
                    .before(player::input)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
            )
            .add_systems(
                Update,
                (
                    (fade.run_if(not(recap::reading)), answers)
                        .chain()
                        .after(BridgeSet::Tick)
                        .before(BridgeSet::Scene),
                    offer.after(aim::aim),
                ),
            );
    }
}

/// Trägt er unbezahlte Ware oder eine Kiste des Kistenjobs? Die legt `F` auch ohne laufende
/// Interaktion zurück.
fn carries_foreign(sim: &SimWorld) -> bool {
    sim.player_carries_crate() || sim.player_carried().iter().any(|c| c.unpaid)
}

/// Wählt eine Interaktion und hält ihn an. `overstep` ist noch der des letzten Bilds.
pub fn choose(
    object: ObjectId,
    interaction: String,
    overstep: f32,
    clock: &mut Clockwork,
    doing: &mut Doing,
    player: &mut Player,
) {
    clock.acts.push(Intent::ChooseInteraction {
        object,
        interaction,
    });
    doing.unanswered = true;
    player.halt(overstep);
}

/// Greift nach einem Gegenstand oder tut etwas mit einem getragenen. Alles wirkt mit dem
/// nächsten Tick, nur Verzehren dauert und hält ihn an wie eine Wahl.
pub fn grip(
    (item, action): (ItemId, ItemAction),
    overstep: f32,
    clock: &mut Clockwork,
    doing: &mut Doing,
    player: &mut Player,
) {
    clock.acts.push(Intent::UseItem { item, action });
    if action == ItemAction::Consume {
        doing.unanswered = true;
        player.halt(overstep);
    }
}

/// `E`, `Q` und `F`. In der Pause geht nur die Auswahl: Gesendet würde nichts.
#[allow(clippy::too_many_arguments)]
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    fixed: Res<Time<Fixed>>,
    sim: Res<Sim>,
    mut clock: ResMut<Clockwork>,
    mut offer: ResMut<Offer>,
    mut doing: ResMut<Doing>,
    mut note: ResMut<Note>,
    mut player: ResMut<Player>,
    resting: Option<Res<Resting>>,
) {
    if unfocused(&window) {
        return;
    }
    if keys.just_pressed(KeyCode::KeyQ) && !doing.busy() {
        offer.next();
    }
    // Im Autopilot gehört `F` ihm (`autopilot::keys`), und ein Angebot gibt es nicht.
    if clock.paused || clock.held || autopilot::steers(&sim.0, &clock) {
        return;
    }
    if keys.just_pressed(KeyCode::KeyE)
        && !resting.is_some_and(|r| r.owns_e)
        && !doing.busy()
        && let Some(row) = offer.row()
    {
        let overstep = fixed.overstep_fraction();
        if let Some(why) = &row.blocked {
            note.show(act_text::refused(why), NOTE_SECONDS);
        } else if let Some(does) = row.does {
            grip(does, overstep, &mut clock, &mut doing, &mut player);
        } else if let Some(object) = offer.object {
            let id = row.id.clone();
            choose(object, id, overstep, &mut clock, &mut doing, &mut player);
        }
    }
    if keys.just_pressed(KeyCode::KeyF) && (doing.busy() || carries_foreign(&sim.0)) {
        clock.acts.push(Intent::AbortInteraction);
        doing.quit = Some(sim.0.now());
    }
}

/// `Esc` schließt zu Fuß erst, was offen ist: Kasten zum Warten, Postfach, Vermietung, Tasche, eins
/// je Druck. Eine Frage der Vermietung zählt für sich. Dann sieht kein anderes System die Taste, und
/// der Zeiger bleibt gefangen. Ist nichts offen, öffnet sie das Menü (`menu`) oder gibt, wo es keins
/// gibt, den Zeiger frei (`player`). Was er tut, bricht sie nie ab.
#[allow(clippy::type_complexity)]
fn escape(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    window: ViewWindow,
    (mode, sim, clock): (Res<ViewMode>, Res<Sim>, Res<Clockwork>),
    (menu, review): (Option<Res<Menu>>, Option<Res<recap::Review>>),
    (post, resting, bag): (
        Option<ResMut<Post>>,
        Option<ResMut<Resting>>,
        Option<ResMut<Bag>>,
    ),
    lettings: Option<ResMut<Lettings>>,
) {
    if !keys.just_pressed(KeyCode::Escape)
        || *mode != ViewMode::FirstPerson
        || clock.held
        || window.is_some_and(|w| !w.focused)
        || menu.is_some_and(|m| m.page.is_some())
        || recap::reading(review)
    {
        return;
    }
    if let Some(mut resting) = resting.filter(|r| r.panel.is_some()) {
        resting.panel = None;
    } else if let Some(mut post) = post.filter(|p| p.open) {
        post.close(&sim.0);
    } else if let Some(mut lettings) = lettings.filter(|l| l.open) {
        lettings.back();
    } else if let Some(mut bag) = bag.filter(|b| b.open) {
        bag.open = false;
    } else {
        return;
    }
    keys.clear_just_pressed(KeyCode::Escape);
}

/// Was in der Pause gedrückt wird, ginge nicht hinaus. Das sagt die Meldung, sonst sähe es aus,
/// als hinge das Spiel. Beim Melden eines Mangels sagt es `post`.
#[allow(clippy::type_complexity)]
fn paused_keys(
    keys: Res<ButtonInput<KeyCode>>,
    window: ViewWindow,
    (sim, clock): (Res<Sim>, Res<Clockwork>),
    (offer, doing, aim): (Res<Offer>, Res<Doing>, Option<Res<Aim>>),
    (post, resting, desk): (Option<Res<Post>>, Option<Res<Resting>>, Option<Res<Desk>>),
    mut note: ResMut<Note>,
) {
    if !clock.paused || clock.held || unfocused(&window) || sim.0.player().is_none() {
        return;
    }
    let by_hand = matches!(aim.as_deref(), Some(Aim::Door { .. } | Aim::Switch(_)));
    let panel = resting.is_some_and(|r| r.panel.is_some());
    let sells = desk.is_some_and(|d| d.busy());
    let mail = post.as_ref().filter(|p| p.open).map(|p| p.mail(&sim.0));
    let pays = mail
        .as_ref()
        .is_some_and(|m| m.payable().is_some() || m.bill().is_some());
    let choices = mail.and_then(|m| m.repairable());
    let (orders, myself) = choices.map_or((false, false), |c| (c.craftsman, c.myself));
    let stops = doing.busy() || autopilot::steers(&sim.0, &clock) || carries_foreign(&sim.0);
    let wanted = [
        (KeyCode::KeyE, panel || by_hand || offer.row().is_some()),
        (KeyCode::KeyF, stops),
        (KeyCode::KeyI, true),
        (KeyCode::KeyV, true),
        (KeyCode::KeyO, true),
        (KeyCode::KeyK, sells),
        (crate::post::MYSELF, myself),
        (KeyCode::Enter, panel || sells || pays || orders),
        (KeyCode::NumpadEnter, panel || sells || pays || orders),
    ];
    if wanted.iter().any(|&(key, on)| on && keys.just_pressed(key)) {
        note.show(PAUSED.to_owned(), NOTE_SECONDS);
    }
}

/// Zeit der Meldung, nicht hinter dem Tagesrückblick. In Aufnahmen ruht sie, sonst hinge das Bild an der Zahl der Frames.
fn fade(time: Res<Time<Real>>, clock: Res<Clockwork>, mut note: ResMut<Note>) {
    if clock.held || note.text.is_empty() {
        return;
    }
    note.left -= time.delta_secs();
    if note.left <= 0.0 {
        *note = Note::default();
    }
}

/// Holt die Antworten der Simulation und den Stand der laufenden Interaktion.
#[allow(clippy::too_many_arguments)]
pub fn answers(
    mode: Res<ViewMode>,
    content: Res<Content>,
    fixed: Res<Time<Fixed>>,
    offer: Res<Offer>,
    mut sim: ResMut<Sim>,
    mut clock: ResMut<Clockwork>,
    mut doing: ResMut<Doing>,
    mut note: ResMut<Note>,
    mut player: ResMut<Player>,
) {
    let events = sim.0.drain_player_events();
    if sim.0.player().is_none() {
        if doing.lived {
            note.show(act_text::EVICTED.to_owned(), EVICTED_SECONDS);
        }
        // Auch „unbeantwortet“: Es kommt keine Antwort mehr.
        doing.set_if_neq(Doing::default());
        return;
    }
    let before = doing.clone();
    // Was der Autopilot tut, hat der Spieler nicht gewählt: Es hält ihn nicht, und beim
    // Anstehen bleibt der Zeitraffer. Nach dem Ausschalten beginnt es für ihn.
    let own = !autopilot::steers(&sim.0, &clock);
    let on_duty = sim.0.player_till().is_some();
    let mut now = Doing {
        task: sim.0.player_task().filter(|_| own),
        on_duty,
        lived: true,
        ..before.clone()
    };
    // Die erste Antwort kann auch ein Abbruch sein: Wer im selben Tick ansteht und
    // abbricht, hört nur davon.
    let answered = |k: &PlayerEventKind| {
        !matches!(
            k,
            PlayerEventKind::GoodsReturned { .. }
                | PlayerEventKind::DefectReported { .. }
                | PlayerEventKind::ReportRejected(_)
                | PlayerEventKind::RepairDecided { .. }
                | PlayerEventKind::RepairRejected(_)
                | PlayerEventKind::DefectFound
                | PlayerEventKind::BillPaid { .. }
                | PlayerEventKind::ShiftStarted { .. }
                | PlayerEventKind::ShiftEnded { .. }
                | PlayerEventKind::ShiftSick
                | PlayerEventKind::GigExpired { .. }
                | PlayerEventKind::GigCrateBack
                | PlayerEventKind::Evicted { .. }
                | PlayerEventKind::ArrearsPaid { .. }
                | PlayerEventKind::DepositPaid { .. }
                | PlayerEventKind::FlatAdvertised { .. }
                | PlayerEventKind::ApplicantAnswered { .. }
                | PlayerEventKind::LettingRejected(_)
                | PlayerEventKind::ServingLeft { .. }
                | PlayerEventKind::DrankTooMuch
        )
    };
    if clock.acts_lost || events.iter().any(|e| answered(&e.kind)) {
        now.unanswered = false;
    }
    // Geräumt: Die Simulation hat ihn versetzt, der Läufer steht noch in der alten Wohnung.
    let moved = events.iter().rev().find_map(|e| match e.kind {
        PlayerEventKind::Evicted { to } => Some(to),
        _ => None,
    });
    if let Some(foot) = moved
        .zip(sim.0.player())
        .and_then(|(to, id)| content.layout.standpoint(id, to))
    {
        let (yaw, pitch) = (player.yaw, player.pitch);
        player.place(Vec3::new(foot.x, foot.y, foot.z), yaw, pitch);
    }
    if now.holds() && !before.holds() {
        // In der Schlange im Gehen drangekommen.
        player.halt(fixed.overstep_fraction());
    }
    // Über 1× geht keine Pose hinaus, und der Platz verfiele nach wenigen Sekunden.
    if now.queued()
        && !before.queued()
        && *mode == ViewMode::FirstPerson
        && clock.scale != TimeScale::X1
    {
        clock.request = Some(TimeScale::X1);
    }
    let registry = &content.registry;
    let defects = sim.0.player_defects();
    // Wie ein Kunde ausging, steht im Kasten der Kasse.
    let mut events = events;
    events.retain(|e| !(on_duty && e.kind == PlayerEventKind::Finished));
    // Er war der Kassierer: „Abgebrochen: Bezahlen“ gälte einem Kunden.
    let mut left = None;
    if before.on_duty && !on_duty {
        events.retain(|e| {
            let PlayerEventKind::Aborted(reason) = e.kind else {
                return true;
            };
            left = Some(act_text::left_till(reason, now.quit == Some(e.at)));
            false
        });
    }
    let text = act_text::note(&events, now.quit, offer.closed, &defects, registry);
    let too_much = events
        .iter()
        .any(|e| e.kind == PlayerEventKind::DrankTooMuch);
    if let Some(text) = text.or(left) {
        let seconds = if too_much {
            TOO_MUCH_SECONDS
        } else {
            NOTE_SECONDS
        };
        note.show(text, seconds);
    }
    doing.set_if_neq(now);
}

/// Sperrt den Raum nur die Uhrzeit? Gefragt ist wie beim Beginnen: Neues tun. Als Kunde
/// zählen Personalrechte nicht: Vor der Öffnung ist für ihn auch dann zu.
fn shut_by_time(sim: &SimWorld, plan: &DistrictLayout, place: PlaceId, customer: bool) -> bool {
    sim.player_access().is_some_and(|access| {
        let mut now = AccessContext {
            purpose: AccessPurpose::Activity,
            ..access
        };
        if customer {
            now.staff_places.clear();
        }
        let anytime = AccessContext {
            time: None,
            ..now.clone()
        };
        !plan.can_enter(place, &now) && plan.can_enter(place, &anytime)
    })
}

/// Name einer Zeile. Vorrat zu kaufen ist ohne Wohnung sinnlos: Zum Kochen fehlt der Herd.
fn offered(id: &str, homeless: bool, registry: &Registry) -> String {
    let name = act_text::interaction_name(registry, id);
    let effects = registry.interactions.get(id).map(|i| &i.effects);
    let pantry = |e: &Effect| matches!(e, Effect::TakeGoodsForPantry { .. });
    match homeless && effects.is_some_and(|e| e.iter().any(pantry)) {
        true => format!("{name} (ohne Wohnung kein Herd)"),
        false => name.to_owned(),
    }
}

/// Fragt die Simulation, was am Möbel im Fadenkreuz geht. Was nur Personal darf, fehlt.
#[allow(clippy::too_many_arguments)]
pub fn offer(
    (aimed, aim): (Res<AimedObject>, Option<Res<Aim>>),
    (bag, drop): (Option<Res<Bag>>, Option<Res<Drop>>),
    sim: Res<Sim>,
    clock: Res<Clockwork>,
    content: Res<Content>,
    mut offer: ResMut<Offer>,
) {
    let mut next = offer.clone();
    let free = !autopilot::steers(&sim.0, &clock);
    let hands = carry::Reach {
        sim: &sim.0,
        registry: &content.registry,
        stale: clock.scale != TimeScale::X1,
    };
    let held = bag.as_ref().and_then(|bag| bag.chosen(&sim.0));
    if let Some(held) = held
        .as_ref()
        .filter(|_| free && bag.as_ref().is_some_and(|b| b.open))
    {
        let spot = drop.as_ref().and_then(|d| d.want);
        next.put((None, Some(held.id)), hands.in_bag(held, spot), false);
        offer.set_if_neq(next);
        return;
    }
    if let (Some(Aim::Item { item, .. }), true) = (aim.as_deref(), free) {
        next.put((None, Some(*item)), vec![hands.pick_up(*item)], false);
        offer.set_if_neq(next);
        return;
    }
    let aimed = aimed.0.filter(|_| free);
    let found = aimed.zip(content.plan());
    if let Some((aimed, (_, plan))) = found {
        let closed = shut_by_time(&sim.0, plan, aimed.place, true);
        let closed_to_staff = shut_by_time(&sim.0, plan, aimed.place, false);
        let options = sim.0.player_options(aimed.object).into_iter();
        let gigs = sim.0.player_gigs();
        let for_sale = sim.0.house_offer();
        let homeless = sim.0.player_homeless();
        let carried = sim.0.player_carried();
        let rows = options.filter(|o| !o.staff_only).map(|o| {
            // Über 1× kennt die Simulation seinen Ort nicht genau: Nach dem Umschalten
            // rollt er noch aus. Mit der Wahl geht seine Pose hinaus, dann entscheidet sie.
            let stale = clock.scale != TimeScale::X1;
            let blocked = o
                .blocked
                .filter(|e| !(stale && *e == InteractionError::OutOfReach));
            let posted = gig_text::posted(&o.interaction, &gigs, &content.registry);
            // Die Minute am Brett sähe aus wie die Dauer des Jobs.
            let endless = o.serves || posted.is_some();
            let name = match (o.serves, posted) {
                (true, _) => TAKE_OVER.to_owned(),
                (_, Some(posted)) => posted,
                _ => match &for_sale {
                    Some(offer) if o.interaction == house::BUY => {
                        house::offer(&content.registry, &offer.building)
                    }
                    _ => {
                        let name = offered(&o.interaction, homeless, &content.registry);
                        let hint = if o.too_much { act_text::TOO_MUCH } else { "" };
                        name + hint
                    }
                },
            };
            let id = o.interaction;
            Row {
                name,
                price: o.price,
                // Der Dienst dauert, bis er geht.
                ticks: if endless { (0, 0) } else { o.ticks },
                blocked: blocked.map(|e| {
                    let closed = if o.serves { closed_to_staff } else { closed };
                    if e == InteractionError::NoGig && id == gig_text::PICK_UP {
                        return gig_text::ASK_BOARD.to_owned();
                    }
                    // Der Preis steht schon in der Zeile.
                    if matches!(e, InteractionError::TooExpensive { needed } if needed == o.price) {
                        return act_text::NO_MONEY.to_owned();
                    }
                    if act_text::unpaid_in_the_way(&e, &carried, &content.registry) {
                        return act_text::PAY_FIRST.to_owned();
                    }
                    act_text::blocked(&e, closed, sim.0.now())
                }),
                does: None,
                id,
            }
        });
        let mut rows: Vec<Row> = rows.collect();
        rows.extend(held.and_then(|held| hands.at_container(&held, aimed.object)));
        next.set(Some(aimed.object), rows, closed);
    } else {
        next.set(None, Vec::new(), false);
    }
    offer.set_if_neq(next);
}

#[cfg(test)]
pub(crate) mod tests;
