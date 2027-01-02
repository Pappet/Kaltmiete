//! Texte des Spielers (Issues #164, #165): Angebot, Sperrgrund, Fortschritt, Meldungen,
//! Kasse, Bedürfnisse und Status-Effekte. Reine Funktionen, kurz und ohne
//! IDs; was die Simulation meint, übersetzen die `match` hier vollständig, damit ein
//! neuer Grund beim Bauen auffällt.

use city_content::{NeedDef, Registry, SERVING_TAG, StatusEnd, unit_deposit};
use city_core::rules::Condition;
use city_core::{ItemAction, ItemId, Money, SimTime};
use city_sim::components::Needs;
use city_sim::goods::{CarrySlot, GoodsError, carry::container_volume};
use city_sim::player::{
    Carried, PlayerDefect, PlayerEvent, PlayerEventKind, PlayerPhase, PlayerTask, ReportError,
};
use city_sim::{AbortReason, InteractionError, SimWorld};

use crate::carry::Held;
use crate::gig_text;
use crate::post_text::{self, house, letting};

/// Es gibt keinen Spieler mehr (nur ohne Haushalt; die Räumung überlebt er, Notiz 0070).
pub const EVICTED: &str = "Du hast die Wohnung verloren";
/// Geräumt, während er zu Hause war.
pub const MOVED: &str = "Du hast die Wohnung verloren\nDu bist jetzt in der Notunterkunft";
/// Unter dem Angebot, wenn etwas davon geht.
pub const CHOOSE_KEYS: &str = "E beginnen · Q nächste";
/// Dasselbe bei einer einzigen Zeile: `Q` hätte nichts zu wählen.
pub const CHOOSE_KEY: &str = "E beginnen";
/// Dasselbe, solange nichts gewählt ist.
pub const PICK_KEY: &str = "Q wählen";
/// Dasselbe, solange die gewählte Zeile gesperrt ist, eine andere aber nicht.
pub const SKIP_KEY: &str = "Q nächste";
/// Der Preis dazu steht in derselben Zeile.
pub const NO_MONEY: &str = "Geld reicht nicht";
/// Ein Gegenstand, seine Ablagestelle oder ein Behälter ist außer Reichweite.
const TOO_FAR: &str = "zu weit weg";
/// Unter der laufenden Interaktion.
pub const ABORT_KEY: &str = "F bricht ab";

/// Hinter dem Namen eines Getränks, mit dem es zu viel werden könnte (Notiz 0108).
pub const TOO_MUCH: &str = " (eins zu viel?)";
/// Er hat das Glas geleert, mit dem es zu viel war.
const DRANK_TOO_MUCH: &str = "Das war eins zu viel\nDas gibt einen Kater";
/// Er trägt das Passende, aber noch unbezahlt.
pub const PAY_FIRST: &str = "erst bezahlen";

/// Breite der Zeilen oben links in Zeichen, bis zum Kompass eines schmalen Fensters.
pub const PURSE_CHARS: usize = 32;
/// Breiteste Zeile des Angebots im Viertel in Zeichen: solange er im Raum des Möbels steht und
/// hinein darf, und überhaupt („… – nicht in diesem Raum“).
#[cfg(test)]
pub const OFFER_CHARS: [usize; 2] = [63, 76];
/// Bedürfnisse, die ein Mieter jeden Tag stillt, in der Reihenfolge der Anzeige.
pub const NEEDS: [&str; 5] = ["hunger", "thirst", "bladder", "energy", "hygiene"];
/// Ab dieser Dringlichkeit (`NeedDef::urgency_at`) ist ein Bedürfnis knapp. Die Kurve treibt
/// auch die Bewohner. Wann es kritisch ist, sagt [`SimWorld::need_is_critical`].
const LOW_FROM: f32 = 0.5;
/// So breit ist die Füllung eines knappen Balkens mindestens (Prozent), sonst sähe man das
/// Gelb nicht mehr, bevor es rot wird. Das betrifft Hygiene, die erst bei null kritisch ist.
const LOW_FILL: u8 = 6;
/// Rest, ab dem die Schlange vor dem Verfall warnt (Echtsekunden).
const IDLE_WARNING: u64 = 10;

/// Zeile des Angebots.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// ID der Interaktion.
    pub id: String,
    pub name: String,
    pub price: Money,
    /// Kürzeste und längste Dauer in Ticks; (0, 0): keine feste.
    pub ticks: (u64, u64),
    /// Warum es gerade nicht geht.
    pub blocked: Option<String>,
    /// Ein Griff statt einer Interaktion am Möbel (Notiz 0089).
    pub does: Option<(ItemId, ItemAction)>,
}

const MINUTE: u64 = 60;
const HOUR: u64 = 3_600;

fn seconds(ticks: u64) -> u64 {
    ticks.div_ceil(SimTime::TICKS_PER_SECOND)
}

/// Spieldauer von bis: „20–60 s“, „15–30 min“, „7–8 h“. Die Einheit ist die größte, in
/// der beide Werte ganz sind; ab zehn Minuten zählen Sekunden nicht mehr.
pub fn span((min, max): (u64, u64)) -> String {
    let (min, max) = (seconds(min), seconds(max));
    let whole = |unit| min % unit == 0 && max % unit == 0;
    let (unit, name) = if whole(HOUR) {
        (HOUR, "h")
    } else if whole(MINUTE) || max >= 10 * MINUTE {
        (MINUTE, "min")
    } else {
        (1, "s")
    };
    let [min, max] = [min, max].map(|s| s.div_ceil(unit));
    if min == max {
        format!("{max} {name}")
    } else {
        format!("{min}–{max} {name}")
    }
}

/// Spielzeit bis zum Ende: „noch 40 s“, „noch 12 min“, „noch 7 h 20 min“.
pub fn rest(ticks: u64) -> String {
    format!("noch {}", length(ticks))
}

/// Dasselbe ohne „noch“.
pub fn length(ticks: u64) -> String {
    let s = seconds(ticks);
    if s < MINUTE {
        return format!("{s} s");
    }
    let min = s.div_ceil(MINUTE);
    match (min / 60, min % 60) {
        (0, min) => format!("{min} min"),
        (h, 0) => format!("{h} h"),
        (h, min) => format!("{h} h {min} min"),
    }
}

/// Eine Zeile unter dem Fadenkreuz, die gewählte mit „>“.
pub fn row_line(row: &Row, selected: bool) -> String {
    let mark = if selected { '>' } else { ' ' };
    let mut line = format!("{mark} {}", row.name);
    if row.price.is_positive() {
        line += &format!(" · {}", row.price);
    }
    if row.ticks.1 > 0 {
        line += &format!(" · {}", span(row.ticks));
    }
    if let Some(why) = &row.blocked {
        line += &format!(" – {why}");
    }
    line
}

/// Tasten unter dem Angebot; leer, wenn nichts geht.
pub fn keys_line(rows: &[Row], selected: Option<usize>) -> &'static str {
    match rows {
        rows if rows.iter().all(|r| r.blocked.is_some()) => "",
        _ if selected.is_none() => PICK_KEY,
        _ if selected.is_some_and(|i| rows[i].blocked.is_some()) => SKIP_KEY,
        [_] => CHOOSE_KEY,
        _ => CHOOSE_KEYS,
    }
}

/// Unter dem Fadenkreuz am Lichtschalter.
pub fn switch(on: bool) -> String {
    let key = if on { "E ausschalten" } else { "E einschalten" };
    format!("{}\n{key}", crate::hands::SWITCH)
}

/// Dasselbe an einer Tür.
pub fn door(open: bool) -> String {
    let key = if open { "E schließen" } else { "E öffnen" };
    format!("{}\n{key}", crate::hands::DOOR)
}

/// Hinter dem Namen eines kaputten Objekts in seiner Wohnung. `own`: Das Haus gehört ihm, dann
/// gibt es niemanden, dem er es melden könnte.
pub fn broken(reported: bool, own: bool) -> &'static str {
    match (own, reported) {
        (true, _) => " · kaputt",
        (false, true) => " · kaputt, gemeldet",
        (false, false) => " · kaputt · P melden",
    }
}

/// Unter dem Fadenkreuz an einem losen Gegenstand: Name und Pfand.
pub fn item(registry: &Registry, good: &str) -> String {
    let name = good_name(registry, good);
    match unit_deposit(&registry.goods, good) {
        deposit if deposit.is_positive() => format!("{name} · {deposit} Pfand"),
        _ => name.to_owned(),
    }
}

/// Warum ein Griff nicht geht. Hier zählt der Abstand, nicht nur der Raum.
pub fn grip_blocked(error: &InteractionError, now: SimTime) -> String {
    match error {
        InteractionError::OutOfReach => TOO_FAR.to_owned(),
        error => blocked(error, false, now),
    }
}

/// Zeile an einem Behälter: „Leere Limodose hineinlegen“.
pub fn put_into(registry: &Registry, good: &str) -> String {
    format!("{} hineinlegen", good_name(registry, good))
}

/// Die offene Tasche.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BagPage {
    pub title: String,
    /// Je Gegenstand eine Zeile und ob er gewählt ist.
    pub rows: Vec<(String, bool)>,
    pub keys: &'static str,
}

/// Was er trägt, mit Pfand und Platz. `room` ist das Volumen der Tasche. Mehr als `most` Zeilen
/// werden es nicht, die letzte zählt dann den Rest; der Gewählte ist immer dabei.
pub fn bag(
    all: &[Held],
    chosen: Option<ItemId>,
    room: u32,
    most: usize,
    registry: &Registry,
) -> BagPage {
    let size = |held: &Held| registry.goods.get(&held.good).and_then(|g| g.size);
    let in_bag = all.iter().filter(|held| held.slot == CarrySlot::Bag);
    // Was in die Tasche passt, ist dort so groß wie in einem Behälter.
    let load = in_bag.filter_map(|held| Some(container_volume(size(held)?) * held.qty));
    let load: u32 = load.sum();
    let line = |held: &Held| {
        let picked = Some(held.id) == chosen;
        let mark = if picked { '>' } else { ' ' };
        let what = match held.qty {
            1 => item(registry, &held.good),
            qty => count(registry, &held.good, qty),
        };
        let place = match held.slot {
            CarrySlot::Bag => "",
            CarrySlot::LeftHand => " · linke Hand",
            CarrySlot::RightHand => " · rechte Hand",
            CarrySlot::BothHands => " · beide Hände",
        };
        let unpaid = if held.unpaid { " · unbezahlt" } else { "" };
        (format!("{mark} {what}{place}{unpaid}"), picked)
    };
    let mut rows: Vec<_> = all.iter().map(line).collect();
    if rows.len() > most {
        let rest = rows.split_off(most - 1);
        let hidden = rest.iter().find(|(_, picked)| *picked).cloned();
        if let (Some(hidden), Some(last)) = (hidden, rows.last_mut()) {
            *last = hidden;
        }
        rows.push((format!("  und {} weitere", rest.len()), false));
    }
    BagPage {
        title: format!("Tasche · Platz {load} von {room}"),
        keys: match all.len() {
            0 => "leer · I schließt",
            1 => "V ablegen · I schließt",
            _ => "C nächster · V ablegen · I schließt",
        },
        rows,
    }
}

/// Name einer Ware ohne den Zusatz in Klammern.
fn good_name<'a>(registry: &'a Registry, good: &str) -> &'a str {
    let name = registry.goods.get(good).map_or("Ware", |g| g.name.as_str());
    name.split(" (").next().unwrap_or(name)
}

fn count(registry: &Registry, good: &str, qty: u32) -> String {
    format!("{qty} × {}", good_name(registry, good))
}

/// Posten an der Kasse: „Brot“ oder „7 × Lebensmittel“.
pub fn goods_line(registry: &Registry, good: &str, qty: u32) -> String {
    match qty {
        1 => good_name(registry, good).to_owned(),
        _ => count(registry, good, qty),
    }
}

/// Warum eine Interaktion in `now` nicht geht. `closed`: Den Raum sperrt nur die Uhrzeit.
pub fn blocked(error: &InteractionError, closed: bool, now: SimTime) -> String {
    match error {
        InteractionError::OutOfReach => "nicht in diesem Raum",
        InteractionError::NotHiring { until } => {
            // „Frühestens“: An dem Tag kann geschlossen sein.
            return format!("frühestens {} wieder", post_text::due_in(*until, now));
        }
        InteractionError::NoGig => return gig_text::not_posted(),
        InteractionError::TooExpensive { needed } => return format!("du brauchst {needed}"),
        InteractionError::NoLodging => "nichts frei",
        InteractionError::NotForSale => house::NOT_FOR_SALE,
        InteractionError::RoomInaccessible if closed => "geschlossen",
        InteractionError::RoomInaccessible => "hier nicht erlaubt",
        InteractionError::SlotOccupied { .. } | InteractionError::SlotReserved { .. } => "besetzt",
        InteractionError::ItemReserved { .. } => "nimmt gerade jemand anderes",
        InteractionError::QueueAhead { .. } => "die Schlange ist voll",
        InteractionError::AgentBusy(_) => "erst fertig werden",
        InteractionError::ConditionFailed(condition) => unmet(condition),
        InteractionError::Goods(error) => goods(error),
        InteractionError::SlotBindingMismatch { .. } | InteractionError::ModeNotAllowed { .. } => {
            "nicht für dich"
        }
        // Fehler im Programm oder im Content, nichts, woran der Spieler etwas ändert.
        InteractionError::DuplicateObjectId(_)
        | InteractionError::ReservedObjectId(_)
        | InteractionError::UnknownObjectType(_)
        | InteractionError::UnknownInteraction(_)
        | InteractionError::InteractionNotOffered { .. }
        | InteractionError::MissingSlot { .. }
        | InteractionError::NoSuchJob
        | InteractionError::AgentNotFound
        | InteractionError::ObjectNotFound => "gerade nicht möglich",
    }
    .to_owned()
}

fn unmet(condition: &Condition) -> &'static str {
    match condition {
        Condition::NotObjectFlag(flag) if flag == "broken" => "kaputt",
        Condition::NotObjectFlag(flag) if flag == "full" => "voll",
        Condition::ObjectFlag(flag) if flag == "broken" => "nicht kaputt",
        Condition::NotObjectFlag(_) | Condition::ObjectFlag(_) => "gerade nicht möglich",
        Condition::InventoryHasTag(tag) => missing(tag),
        Condition::MayModify | Condition::ItemOwner(_) => "gehört dir nicht",
        Condition::MoneyAtLeast(_) | Condition::MoneyCoversGoods => "Geld reicht nicht",
        Condition::FoodBankEligible => "nur mit wenig Geld",
        Condition::CarryFree { .. } => "Hände und Tasche voll",
        Condition::HasStatus(_) => "gerade nicht nötig",
        Condition::Housed(true) => "nur mit Wohnung",
        Condition::Housed(false) => "nur ohne Wohnung",
    }
}

fn goods(error: &GoodsError) -> &'static str {
    match error {
        GoodsError::OutOfStock { .. } => "ausverkauft",
        GoodsError::NothingToPay => "nichts zu bezahlen",
        GoodsError::NothingOwned { tag } => missing(tag),
        GoodsError::StockFull { .. } => "genug da",
        GoodsError::NotEligible => "nur mit wenig Geld",
        GoodsError::NothingNeeded => "Vorrat reicht noch",
        GoodsError::CannotAfford { .. } => "Geld reicht nicht",
        GoodsError::NoCarrySpace { .. } => "Hände und Tasche voll",
        GoodsError::Locked { .. } => "noch nicht bezahlt",
        GoodsError::NotOwned { .. } => "gehört dir nicht",
        GoodsError::NotLoose { .. } | GoodsError::ItemGone => "nicht mehr da",
        GoodsError::NotCarried { .. } => "nicht dabei",
        GoodsError::NoFloor => "hier nicht möglich",
        GoodsError::PlaceFull => "hier liegt schon zu viel",
        GoodsError::ContainerRejects { .. } => "gehört hier nicht hinein",
        GoodsError::ContainerFull | GoodsError::MachineFull => "voll",
        GoodsError::NotConsumable { .. } => "nicht zum Verzehr",
        GoodsError::NothingToCollect => "kein Pfand da",
        GoodsError::UnknownGood(_) | GoodsError::NoBusiness | GoodsError::NoHousehold => {
            "gerade nicht möglich"
        }
        // Portionsware, etwa ein Frühstück: Sie bleibt in der Tasche.
        GoodsError::NoSize { .. } => "lässt sich nicht ablegen",
    }
}

/// Eigene Ware mit diesem Tag fehlt. Ob in der Tasche oder im Vorrat, sagt die Simulation
/// nicht dazu.
fn missing(tag: &str) -> &'static str {
    match tag {
        "unpaid_goods" => "nichts zu bezahlen",
        "ingredient" => "keine Zutat dabei",
        "food" => "nichts zu essen dabei",
        "pantry" => "nichts zum Einräumen dabei",
        "deposit" => "kein Leergut dabei",
        "drink" => "kein Getränk dabei",
        "gig_crate" => "keine Kiste dabei",
        "ready_meal" => "nichts zu essen dabei",
        "toolbox" => "kein Werkzeug dabei",
        SERVING_TAG => "erst etwas bestellen",
        "spare_part" | "part_valve" => "kein Ersatzteil dabei",
        _ => "etwas fehlt",
    }
}

/// Trägt er mit `tag` nur Unbezahltes, steht das im Weg und nicht, dass etwas fehlte.
pub fn unpaid_in_the_way(
    error: &InteractionError,
    carried: &[Carried],
    registry: &Registry,
) -> bool {
    let (InteractionError::ConditionFailed(Condition::InventoryHasTag(tag))
    | InteractionError::Goods(GoodsError::NothingOwned { tag })) = error
    else {
        return false;
    };
    let fits = |c: &&Carried| {
        let good = registry.goods.get(&c.good);
        good.is_some_and(|g| g.tags.contains(tag))
    };
    carried.iter().any(|c| c.unpaid && fits(&c))
}

/// Warum etwas abbrach. `asked`: Der Spieler hat die Taste gedrückt.
pub fn aborted(reason: AbortReason, asked: bool) -> &'static str {
    match reason {
        AbortReason::PlayerAborted if asked => "",
        AbortReason::PlayerAborted => "Raum verlassen",
        AbortReason::PlayerIdle => "zu lange nichts getan",
        AbortReason::Unreachable => "kein Weg dorthin",
        AbortReason::SlotTaken | AbortReason::ReservationExpired => "besetzt",
        AbortReason::ContractFailed => "geht nicht mehr",
        AbortReason::TimeLimit | AbortReason::Impatience => "zu lange gewartet",
        AbortReason::ObjectBroken => "kaputtgegangen",
        AbortReason::Interrupted => "unterbrochen",
        AbortReason::PartnerMissing => "niemand bedient",
        AbortReason::InsufficientFunds => "Geld reicht nicht",
        AbortReason::ShopClosing => "Laden schließt",
        AbortReason::OrderCancelled | AbortReason::CallWithdrawn => "nicht mehr nötig",
        AbortReason::MovedOut => "Auszug",
        AbortReason::ItemGone => "nicht mehr da",
    }
}

/// Dieselbe Interaktion gilt am Mülleimer und am Papierkorb; welcher es ist, steht darüber.
const SEARCH: &str = "trash_bin.search";

/// Name einer Interaktion.
pub fn interaction_name<'a>(registry: &'a Registry, id: &str) -> &'a str {
    if id == SEARCH {
        return "Durchsuchen";
    }
    let found = registry.interactions.get(id);
    found.map_or("Interaktion", |i| i.name.as_str())
}

/// Antwort auf eine Mängelmeldung. `None`: Das Objekt steht nicht mehr unter `defects`.
fn reported(object: Option<&str>, deadline: Option<SimTime>) -> String {
    let what = object.map_or(String::new(), |name| format!(": {name}"));
    let when = deadline.map_or("Einen Termin gibt es nicht".to_owned(), |at| {
        let at = city_scene::clock_text(at);
        format!("Die Reparatur wird bis {at} beauftragt")
    });
    format!("Mangel gemeldet{what}\n{when}")
}

fn shift_started(ends_at: SimTime, here: bool) -> String {
    let until = format!("{:02}:{:02}", ends_at.hour(), ends_at.minute());
    if here {
        format!("Deine Schicht beginnt, bis {until}\nKassiere an der Theke")
    } else {
        format!("Deine Schicht hat begonnen, bis {until}\nDu fehlst")
    }
}

/// Warum eine Mängelmeldung nicht zählt.
pub fn not_reported(error: ReportError) -> &'static str {
    match error {
        ReportError::NoDefect => "dort ist nichts kaputt",
        ReportError::NotYourHome => "nicht deine Wohnung",
        ReportError::AlreadyReported => "schon gemeldet",
    }
}

/// Meldung zu den Antworten des letzten Ticks, in dem es welche gab; dass ein Glas zu viel war, steht
/// auch darin, wenn es früher im selben Bild kam. `Started`,
/// `AwaitingPartners` und `Queued` melden nichts, das zeigt schon die laufende
/// Interaktion. `quit` ist der Tick des letzten Abbruchs mit der Taste, `defects` sind die
/// offenen Mängel seiner Wohnung.
pub fn note(
    events: &[PlayerEvent],
    quit: Option<SimTime>,
    closed: bool,
    defects: &[PlayerDefect],
    registry: &Registry,
) -> Option<String> {
    let last = events.last()?.at;
    let asked = quit == Some(last);
    let mut lines = Vec::new();
    let mut returned: Vec<String> = Vec::new();
    let mut left: Vec<String> = Vec::new();
    let mut shut = false;
    let mut why = "";
    let mut same_tick = events.iter().filter(|e| e.at == last);
    // Zusage und Kündigung sagen mehr als „Fertig“, der Feierabend mehr als „Abgebrochen“,
    // ebenso die Schritte eines Gelegenheitsjobs.
    let told = same_tick.any(|e| {
        matches!(
            e.kind,
            PlayerEventKind::Hired { .. }
                | PlayerEventKind::Quit
                | PlayerEventKind::ShiftEnded { .. }
                | PlayerEventKind::GigTaken { .. }
                | PlayerEventKind::GigCrates { .. }
                | PlayerEventKind::GigPaid { .. }
                | PlayerEventKind::GigReturned
                | PlayerEventKind::GigGone
                | PlayerEventKind::GigExpired { .. }
                | PlayerEventKind::MovedIn
                | PlayerEventKind::HouseBought { .. }
                | PlayerEventKind::FlatAdvertised { .. }
                | PlayerEventKind::ApplicantAnswered { .. }
                | PlayerEventKind::BelongingsFetched { .. }
                | PlayerEventKind::DepositPaid { .. }
                | PlayerEventKind::DrankTooMuch
        )
    });
    let missed = |e: &PlayerEvent| e.at != last && e.kind == PlayerEventKind::DrankTooMuch;
    if events.iter().any(missed) {
        lines.push(DRANK_TOO_MUCH.to_owned());
    }
    for event in events.iter().filter(|e| e.at == last) {
        let name = interaction_name(registry, &event.interaction);
        let line = match &event.kind {
            PlayerEventKind::Started { .. }
            | PlayerEventKind::AwaitingPartners { .. }
            | PlayerEventKind::Queued { .. }
            // Das sieht man (Notiz 0081).
            | PlayerEventKind::ItemUsed { .. } => continue,
            PlayerEventKind::DefectReported { deadline } => {
                let defect = defects.iter().find(|d| d.object == event.object);
                let object = defect.and_then(|d| registry.objects.get(&d.type_id));
                reported(object.map(|o| o.name.as_str()), *deadline)
            }
            PlayerEventKind::ReportRejected(error) => refused(not_reported(*error)),
            PlayerEventKind::RepairDecided { by } => house::decided(*by).into(),
            PlayerEventKind::RepairRejected(error) => refused(&house::undecided(*error)),
            PlayerEventKind::DefectFound => house::FOUND.into(),
            PlayerEventKind::BillPaid { paid, open } => house::bill_paid(*paid, *open),
            // Bei einem Gegenstand zählt der Abstand, nicht nur der Raum (Notiz 0081).
            PlayerEventKind::ItemRejected {
                error: InteractionError::OutOfReach,
                ..
            } => refused(TOO_FAR),
            PlayerEventKind::Rejected(error) | PlayerEventKind::ItemRejected { error, .. } => refused(&blocked(error, closed, event.at)),
            PlayerEventKind::Finished
            | PlayerEventKind::Aborted(AbortReason::PlayerAborted | AbortReason::OrderCancelled)
                if told =>
            {
                continue;
            }
            PlayerEventKind::Finished if event.interaction == gig_text::PICK_UP => {
                gig_text::CARRYING.into()
            }
            PlayerEventKind::GigTaken { work, until } => gig_text::taken(work, *until, registry),
            PlayerEventKind::GigCrates { left } => gig_text::crates_left(*left),
            PlayerEventKind::GigPaid { wage } => format!("Job erledigt: {wage} bekommen"),
            PlayerEventKind::DepositPaid { amount } => format!("{amount} Pfand bekommen"),
            PlayerEventKind::GigReturned => gig_text::RETURNED.into(),
            PlayerEventKind::GigGone => gig_text::GONE.into(),
            PlayerEventKind::GigExpired { kind } => gig_text::expired(*kind).into(),
            PlayerEventKind::GigCrateBack => gig_text::CRATE_BACK.into(),
            PlayerEventKind::Evicted { .. } => MOVED.into(),
            PlayerEventKind::MovedIn => "Du hast wieder eine Wohnung".into(),
            PlayerEventKind::HouseBought { building } => house::bought(registry, building),
            PlayerEventKind::FlatAdvertised { unit, on } => {
                letting::advertised(registry, unit, *on)
            }
            PlayerEventKind::ApplicantAnswered { moves_in_at, .. } => {
                letting::answered(*moves_in_at)
            }
            PlayerEventKind::LettingRejected(error) => refused(&letting::rejected(error)),
            PlayerEventKind::BelongingsFetched { left: 0 } => "Du hast alle deine Sachen".into(),
            PlayerEventKind::BelongingsFetched { left } => {
                format!("Mehr kannst du nicht tragen\nIm Karton liegen noch {left} Stück")
            }
            PlayerEventKind::ArrearsPaid { paid, .. } if !paid.is_positive() => {
                refused("nichts zu zahlen oder kein Geld")
            }
            PlayerEventKind::ArrearsPaid { paid, arrears } if arrears.is_positive() => {
                format!("{paid} gezahlt\nOffen sind noch {arrears}")
            }
            PlayerEventKind::ArrearsPaid { paid, .. } => {
                format!("{paid} gezahlt\nDu hast keinen Rückstand mehr")
            }
            PlayerEventKind::Hired { first } => format!(
                "Du hast die Stelle\nDeine erste Schicht: {}",
                city_scene::clock_text(*first)
            ),
            PlayerEventKind::Quit => "Du hast gekündigt".to_owned(),
            PlayerEventKind::ShiftStarted { ends_at, here } => shift_started(*ends_at, *here),
            PlayerEventKind::ShiftEnded { worked: 0, .. } => {
                "Du hast deine Schicht verpasst".into()
            }
            PlayerEventKind::ShiftEnded { worked, pay, bonus } => {
                let extra = match *bonus {
                    Money::ZERO => String::new(),
                    bonus => format!("Davon {bonus} Bonus fürs Kassieren\n"),
                };
                format!(
                    "Feierabend: {}, {pay}\n{extra}Geld gibt es montags",
                    length(*worked)
                )
            }
            PlayerEventKind::ShiftSick => {
                "Du bist krankgemeldet\nHeute hast du keine Schicht".into()
            }
            PlayerEventKind::Finished => format!("Fertig: {name}"),
            PlayerEventKind::Aborted(reason) => {
                let why = aborted(*reason, asked);
                with_reason(format!("Abgebrochen: {name}"), why)
            }
            PlayerEventKind::GoodsReturned { good, qty, reason } => {
                returned.push(count(registry, good, *qty));
                why = aborted(*reason, asked);
                continue;
            }
            PlayerEventKind::DrankTooMuch => DRANK_TOO_MUCH.into(),
            PlayerEventKind::ServingLeft { good, qty, closing } => {
                left.push(count(registry, good, *qty));
                shut = *closing;
                continue;
            }
        };
        lines.push(line);
    }
    if !left.is_empty() {
        let what = if shut {
            "Geschlossen, abgeräumt"
        } else {
            "Stehen gelassen"
        };
        lines.push(format!("{what}: {}", left.join(", ")));
    }
    if !returned.is_empty() {
        // Nach einem Abbruch steht der Grund schon eine Zeile höher.
        let why = if lines.is_empty() { why } else { "" };
        lines.push(with_reason(
            format!("Zurückgelegt: {}", returned.join(", ")),
            why,
        ));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Er war im Dienst an der Kasse und ist es nicht mehr.
pub fn left_till(reason: AbortReason, asked: bool) -> String {
    with_reason(
        "Du hast die Kasse verlassen".to_owned(),
        aborted(reason, asked),
    )
}

fn with_reason(line: String, why: &str) -> String {
    if why.is_empty() {
        line
    } else {
        format!("{line} – {why}")
    }
}

/// Meldung zu einer gesperrten Wahl.
pub fn refused(why: &str) -> String {
    format!("Geht nicht: {why}")
}

/// Was die Anzeige der laufenden Interaktion über Takt und Ansicht wissen muss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub now: SimTime,
    /// Anteil des nächsten Ticks.
    pub fraction: f64,
    /// Ticks je Echtsekunde; `None` bei „Max“.
    pub ticks_per_second: Option<u32>,
    /// Umsehen hält den Platz in der Schlange: zu Fuß, bei 1× und ohne Pause.
    pub counts_looking: bool,
}

/// Laufende Interaktion: Text und, wenn sie läuft, der Fortschritt von 0 bis 1.
pub fn progress(task: &PlayerTask, pace: Pace, registry: &Registry) -> (String, Option<f32>) {
    let name = interaction_name(registry, &task.interaction);
    let left = |until: SimTime| until.ticks().saturating_sub(pace.now.ticks());
    match task.phase {
        PlayerPhase::Running {
            started_at,
            ends_at,
        } => {
            let whole = ends_at.ticks().saturating_sub(started_at.ticks()).max(1);
            let gone = pace.now.ticks().saturating_sub(started_at.ticks()) as f64 + pace.fraction;
            let part = (gone / whole as f64).clamp(0.0, 1.0) as f32;
            (format!("{name} · {}", rest(left(ends_at))), Some(part))
        }
        PlayerPhase::AwaitingPartners { .. } => (format!("{name} · wartet auf Bedienung"), None),
        PlayerPhase::Queued { ahead, idle_at } => {
            let mut text = match ahead {
                0 => "In der Schlange · du bist gleich dran".to_owned(),
                n => format!("In der Schlange · {n} vor dir"),
            };
            // Bei „Max“ gibt es keine Echtzeit, in der noch etwas zu tun wäre.
            let seconds = pace
                .ticks_per_second
                .map(|tps| left(idle_at).div_ceil(u64::from(tps)));
            if let Some(s) = seconds.filter(|&s| s < IDLE_WARNING) {
                text += &format!("\nPlatz verfällt in {s} s");
                if pace.counts_looking {
                    text += " – umsehen";
                }
            }
            (text, None)
        }
    }
}

/// Setzt `parts` mit `between` aneinander und bricht vor dem Teil um, mit dem eine Zeile
/// länger als `width` Zeichen würde.
fn wrap(parts: impl IntoIterator<Item = String>, between: &str, width: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for part in parts {
        match lines.last_mut() {
            Some(line)
                if line.chars().count() + between.chars().count() + part.chars().count()
                    <= width =>
            {
                *line += between;
                *line += &part;
            }
            _ => lines.push(part),
        }
    }
    lines.join("\n")
}

/// Kontostand und was er trägt.
pub fn purse(funds: Money, carried: &[Carried], registry: &Registry) -> String {
    let mut lines = vec![format!("Konto {funds}")];
    for (unpaid, label) in [(true, "Unbezahlt"), (false, "Dabei")] {
        // Gleiche Ware liegt oft in mehreren Posten.
        let mut sums: Vec<(&str, u32)> = Vec::new();
        for c in carried.iter().filter(|c| c.unpaid == unpaid) {
            match sums.iter_mut().find(|(good, _)| *good == c.good) {
                Some((_, qty)) => *qty += c.qty,
                None => sums.push((&c.good, c.qty)),
            }
        }
        let mut parts: Vec<_> = sums
            .into_iter()
            .map(|(good, qty)| count(registry, good, qty))
            .collect();
        if let Some(first) = parts.first_mut() {
            *first = format!("{label}: {first}");
            lines.push(wrap(parts, ", ", PURSE_CHARS));
        }
    }
    lines.join("\n")
}

/// Wie sehr ein Bedürfnis drängt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NeedLevel {
    Fine,
    Low,
    Critical,
}

/// Ein Bedürfnis der Anzeige.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeedRow {
    pub name: String,
    /// Ganze Prozent, abgerundet: 100 heißt ganz voll.
    pub percent: u8,
    pub level: NeedLevel,
}

impl NeedRow {
    /// Kritisches mit „!“ davor: vor rotem Hintergrund und für alle, die Rot schlecht sehen.
    pub fn label(&self) -> String {
        let mark = if self.level == NeedLevel::Critical {
            "!"
        } else {
            ""
        };
        format!("{mark}{}", self.name)
    }

    /// Breite der Füllung in Prozent.
    pub fn fill(&self) -> u8 {
        match self.level {
            NeedLevel::Low => self.percent.max(LOW_FILL),
            NeedLevel::Fine | NeedLevel::Critical => self.percent,
        }
    }
}

fn need_level(sim: &SimWorld, def: &NeedDef, value: f32) -> NeedLevel {
    if sim.need_is_critical(&def.id, value) {
        NeedLevel::Critical
    } else if def.urgency_at(value) >= LOW_FROM {
        NeedLevel::Low
    } else {
        NeedLevel::Fine
    }
}

/// Die Bedürfnisse aus [`NEEDS`], voll heißt gut.
pub fn need_rows(needs: &Needs, sim: &SimWorld, registry: &Registry) -> Vec<NeedRow> {
    let rows = NEEDS.into_iter().filter_map(|id| {
        let (def, value) = (registry.needs.get(id)?, *needs.values.get(id)?);
        Some(NeedRow {
            name: def.name.clone(),
            percent: value.clamp(0.0, 100.0) as u8,
            level: need_level(sim, def, value),
        })
    });
    rows.collect()
}

/// Was bis zum Ende eines Status-Effekts fehlt. Nur ungefähr: Eine Erkältung heilt in Wärme
/// und Schlaf schneller und bei der Arbeit langsamer.
fn status_rest(end: &StatusEnd, remaining: u64) -> String {
    let round = |unit: u64| (remaining + unit / 2) / unit;
    match end {
        StatusEnd::Duration { .. } if remaining >= SimTime::TICKS_PER_DAY => {
            match round(SimTime::TICKS_PER_DAY) {
                1 => "noch etwa 1 Tag".to_owned(),
                days => format!("noch etwa {days} Tage"),
            }
        }
        StatusEnd::Duration { .. } if remaining >= SimTime::TICKS_PER_HOUR => {
            format!("noch etwa {} h", round(SimTime::TICKS_PER_HOUR))
        }
        StatusEnd::Duration { .. } => "bald vorbei".to_owned(),
        // Hier zählt nur Schlaf, keine Uhrzeit.
        StatusEnd::Sleep { .. } => {
            let hours = remaining.div_ceil(SimTime::TICKS_PER_HOUR).max(1);
            format!("noch {hours} h Schlaf")
        }
    }
}

/// Je Status-Effekt (ID und Restdauer in Ticks) eine Zeile; leer ohne Effekt. Nennt der Content eine
/// Ursache, steht die Restdauer in einer zweiten, sonst wäre die erste zu breit.
pub fn status(effects: &[(String, u64)], registry: &Registry) -> String {
    let lines = effects.iter().filter_map(|(id, remaining)| {
        let def = registry.status_effects.get(id)?;
        let name = match &def.cause {
            Some(cause) => format!("{}, {cause}\n", def.name),
            None => format!("{} · ", def.name),
        };
        Some(name + &status_rest(&def.end, *remaining))
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
pub(crate) mod tests;
