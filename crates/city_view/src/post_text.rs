//! Texte des Postfachs (Issue #165, Notiz 0057): Miete, Mängel, Nachrichten und was dazu im
//! Einzelnen zu sagen ist. Reine Funktionen; was die Simulation meint, übersetzen die `match`
//! hier vollständig, damit eine neue Nachrichtenart beim Bauen auffällt.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use city_content::Registry;
use city_core::{Money, ObjectId, SimTime};
use city_scene::clock_text;
use city_sim::craft::JobId;
use city_sim::player::{HouseDefect, Message, MessageKind, PlayerDefect, PlayerRent, RepairState};
use city_sim::rent::DunningStage;

pub mod house;
pub mod letting;
pub mod tenants;

/// Breite des Kastens in Zeichen.
pub const POST_CHARS: usize = 45;
/// Längster Titel: So viel bleibt in einer Zeile neben der Zeit und in der Einblendung.
pub const TITLE_CHARS: usize = 28;
/// Platz der Zeit vor dem Titel: „gestern 08:00“.
const WHEN_CHARS: usize = 13;
/// Wahl, „•“ und ein Leerzeichen kommen dazu.
const _: () = assert!(3 + WHEN_CHARS + TITLE_CHARS <= POST_CHARS);

/// So viele Zeilen haben die Abschnitte höchstens, ohne Überschrift.
pub const RENT_LINES: usize = 4;
pub const DEFECT_LINES: usize = 3;
pub const MESSAGE_LINES: usize = 6;
/// Fester Platz der Einzelheiten.
pub const DETAIL_LINES: usize = 3;

/// Wie sehr eine Zeile auffällt, nach Dringlichkeit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tone {
    /// Gelesen.
    Dim,
    #[default]
    Plain,
    Bright,
    Notice,
    Alarm,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
}

fn line(text: impl Into<String>, tone: Tone) -> Line {
    Line {
        text: text.into(),
        tone,
    }
}

/// Was im Postfach gewählt ist. IDs, denn die Zeilen rücken nach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Defect(ObjectId),
    /// Mangel in seinem Haus.
    House(ObjectId),
    Message(u64),
}

/// Inhalt des Postfachs in einem Bild.
#[derive(Clone, Debug)]
pub struct Mail<'a> {
    pub now: SimTime,
    pub rent: Option<PlayerRent>,
    /// Offene Mängel seiner Wohnung; `None` nach der Räumung.
    pub defects: Option<Vec<PlayerDefect>>,
    /// Objekte davon, für die es einen Reparaturauftrag gibt.
    pub ordered: BTreeSet<ObjectId>,
    /// Mängel in dem Haus, das ihm gehört.
    pub house: Vec<HouseDefect>,
    /// Was auf den Rechnungen des Handwerkers offen ist.
    pub bills: BTreeMap<JobId, Money>,
    /// Die neueste zuerst, dazu ob sie ungelesen ist.
    pub messages: Vec<(&'a Message, bool)>,
    pub pick: Option<Pick>,
}

impl Mail<'_> {
    pub fn open_defects(&self) -> &[PlayerDefect] {
        self.defects.as_deref().unwrap_or_default()
    }

    /// Alles, was sich wählen lässt, von oben nach unten.
    pub fn entries(&self) -> Vec<Pick> {
        let defects = self.open_defects().iter().map(|d| Pick::Defect(d.object));
        let messages = self.messages.iter().map(|(m, _)| Pick::Message(m.id));
        let house = self.house.iter().map(|d| Pick::House(d.object));
        defects.chain(house).chain(messages).collect()
    }

    /// Die Rechnung, die Eingabe zahlt, und was auf ihr offen ist: Gewählt ist ein Brief dazu.
    pub fn bill(&self) -> Option<(JobId, Money)> {
        let picked = |(m, _): &&(&Message, bool)| self.pick == Some(Pick::Message(m.id));
        let (message, _) = self.messages.iter().find(picked)?;
        let (MessageKind::RepairBill { job, .. } | MessageKind::BillOverdue { job, .. }) =
            message.kind
        else {
            return None;
        };
        self.bills.get(&job).map(|&open| (job, open))
    }

    /// Worauf das Postfach öffnet. Ungelesenes zählt nur, solange es noch gilt: Eine Mahnung ohne
    /// Rückstand drängt nicht mehr, und was er gelesen hat, steht nie wieder vorn.
    ///
    /// 1. der ungemeldete Mangel im Fadenkreuz, denn dort steht „P melden“,
    /// 2. die neueste ungelesene Nachricht in Rot, etwa die Kündigung,
    /// 3. ein ungemeldeter Mangel seiner Wohnung, dann einer in seinem Haus, um den sich niemand
    ///    kümmert,
    /// 4. die neueste ungelesene Nachricht in Gelb, etwa die Mahnung,
    /// 5. die neueste Nachricht.
    pub fn most_urgent(&self, aimed: Option<ObjectId>) -> Option<Pick> {
        let mut unreported = self
            .open_defects()
            .iter()
            .map(|d| (d.object, d.reported_at));
        let at = |object| Some(object) == aimed;
        let mut ahead = unreported.clone();
        let ahead = ahead.find(|&(object, reported)| at(object) && reported.is_none());
        let defect = |(object, _)| Pick::Defect(object);
        let unread = |wanted: Tone| {
            let mut all = self.messages.iter();
            let found = all.find(|(m, unread)| {
                *unread && tone(&m.kind) == wanted && self.still_counts(&m.kind)
            });
            found.map(|(m, _)| Pick::Message(m.id))
        };
        let house = || {
            let mut all = self.house.iter();
            let open = all.find(|d| matches!(d.state, RepairState::Open { .. }));
            open.map(|d| Pick::House(d.object))
        };
        ahead
            .map(defect)
            .or_else(|| unread(Tone::Alarm))
            .or_else(|| {
                unreported
                    .find(|(_, reported)| reported.is_none())
                    .map(defect)
            })
            .or_else(house)
            .or_else(|| unread(Tone::Notice))
            .or_else(|| self.messages.first().map(|(m, _)| Pick::Message(m.id)))
            .or_else(|| self.entries().first().copied())
    }

    /// Ist das, wovon die Nachricht spricht, noch offen? Mängel zählen nicht hier: Sie haben oben
    /// eigene Zeilen.
    fn still_counts(&self, kind: &MessageKind) -> bool {
        let rent = self.rent.as_ref();
        match kind {
            MessageKind::Termination { .. } => rent.is_some_and(|r| r.eviction_at.is_some()),
            MessageKind::Rent { .. }
            | MessageKind::Reminder { .. }
            | MessageKind::SecondReminder { .. } => rent.is_some_and(|r| r.arrears.is_positive()),
            MessageKind::Defect { .. } | MessageKind::HouseDefect { .. } => false,
            MessageKind::RepairBill { job, .. } | MessageKind::BillOverdue { job, .. } => {
                self.bills.contains_key(job)
            }
            _ => true,
        }
    }

    /// Der gewählte Mangel in seinem Haus, wenn es noch etwas zu entscheiden gibt.
    pub fn repairable(&self) -> Option<house::Choice> {
        let mut all = self.house.iter();
        all.find(|d| self.pick == Some(Pick::House(d.object)))
            .and_then(house::choice)
    }

    /// Der gewählte Mangel, wenn ihn noch niemand gemeldet hat.
    pub fn reportable(&self) -> Option<ObjectId> {
        let mut open = self.open_defects().iter();
        open.find(|d| self.pick == Some(Pick::Defect(d.object)) && d.reported_at.is_none())
            .map(|d| d.object)
    }

    /// Der Rückstand, den Eingabe zahlt: Gewählt ist eine Nachricht zur offenen Miete.
    pub fn payable(&self) -> Option<Money> {
        let arrears = self.rent.as_ref().map(|rent| rent.arrears);
        let picked = |(m, _): &&(&Message, bool)| self.pick == Some(Pick::Message(m.id));
        let (message, _) = self.messages.iter().find(picked)?;
        let about_rent = match message.kind {
            MessageKind::Rent { arrears, .. } => arrears.is_positive(),
            MessageKind::Reminder { .. }
            | MessageKind::SecondReminder { .. }
            | MessageKind::Termination { .. } => true,
            _ => false,
        };
        arrears.filter(|arrears| about_rent && arrears.is_positive())
    }
}

/// Der Kasten, Abschnitt für Abschnitt. Ein leerer Abschnitt fehlt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub rent: Vec<Line>,
    pub defects: Vec<Line>,
    pub messages: Vec<Line>,
    pub detail: String,
    pub keys: &'static str,
}

/// Name eines Objekts nach seinem Typ.
fn object_name<'a>(registry: &'a Registry, type_id: &str) -> &'a str {
    let found = registry.objects.get(type_id);
    found.map_or("Etwas", |o| o.name.as_str())
}

/// Wann etwas war: „heute 08:00“, „gestern 08:00“, „Mo 08:00“, „vor 9 Tagen“.
pub fn when(at: SimTime, now: SimTime) -> String {
    match now.day().saturating_sub(at.day()) {
        0 => format!("heute {}", clock_only(at)),
        1 => format!("gestern {}", clock_only(at)),
        // Vor sieben Tagen war derselbe Wochentag.
        2..=6 => clock_text(at),
        days => format!("vor {days} Tagen"),
    }
}

/// Seit wann etwas so ist, hinter „seit“.
fn since(at: SimTime, now: SimTime) -> String {
    let text = when(at, now);
    text.strip_prefix("vor ")
        .map_or(text.clone(), str::to_owned)
}

pub fn clock_only(at: SimTime) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

/// Wie weit ein Termin in Kalendertagen weg ist.
pub fn due_in(at: SimTime, now: SimTime) -> String {
    match at.day().saturating_sub(now.day()) {
        0 => "heute".to_owned(),
        1 => "morgen".to_owned(),
        days => format!("in {days} Tagen"),
    }
}

/// Miete, Rückstand und Auszug, höchstens [`RENT_LINES`] Zeilen.
pub fn rent_lines(rent: Option<&PlayerRent>, now: SimTime) -> Vec<Line> {
    let Some(rent) = rent else {
        return vec![line("Du hast keinen Mietvertrag", Tone::Plain)];
    };
    let mut lines = Vec::new();
    if let Some(next) = &rent.next {
        let (at, away) = (clock_text(next.due), due_in(next.due, now));
        let text = format!("Nächste Miete {} · {at}, {away}", next.total());
        lines.push(line(text, Tone::Plain));
        if next.reduction.is_positive() {
            // Ist der Mangel behoben, steigt sie wieder.
            let text = format!("nach {} Mietminderung, voraussichtlich", next.reduction);
            lines.push(line(text, Tone::Plain));
        }
    } else {
        lines.push(line("Keine Miete mehr vor dem Auszug", Tone::Plain));
    }
    if rent.arrears.is_positive() {
        let stage = match rent.dunning {
            DunningStage::None => "",
            DunningStage::Reminder => " · gemahnt",
            DunningStage::SecondReminder => " · zweimal gemahnt",
            DunningStage::Terminated => " · gekündigt",
        };
        let text = format!("Rückstand {}{stage}", rent.arrears);
        lines.push(line(text, Tone::Notice));
    }
    if let Some(at) = rent.eviction_at {
        let text = format!("Auszug {}, {}", clock_text(at), due_in(at, now));
        lines.push(line(text, Tone::Alarm));
    }
    lines
}

/// Titel einer Nachricht, höchstens [`TITLE_CHARS`] Zeichen.
pub fn title(kind: &MessageKind, registry: &Registry) -> String {
    match kind {
        MessageKind::BenefitCut { amount, .. } if !amount.is_positive() => {
            "Keine Sozialleistung".into()
        }
        MessageKind::SocialBenefit { amount } | MessageKind::BenefitCut { amount, .. } => {
            format!("Sozialleistung {amount}")
        }
        MessageKind::Rent { charged, paid, .. } if paid >= charged => {
            format!("Miete gezahlt {paid}")
        }
        MessageKind::Rent { paid, .. } if paid.is_positive() => "Miete nur teils gezahlt".into(),
        MessageKind::Rent { .. } => "Miete nicht gezahlt".into(),
        MessageKind::Reminder { .. } => "Mahnung".into(),
        MessageKind::SecondReminder { .. } => "Zweite Mahnung".into(),
        MessageKind::Termination { .. } => "Kündigung".into(),
        MessageKind::Eviction { .. } => "Du hast die Wohnung verloren".into(),
        MessageKind::Defect { type_id, .. } => {
            format!("{} ist kaputt", object_name(registry, type_id))
        }
        MessageKind::Repair { type_id, .. } => {
            format!("{} ist repariert", object_name(registry, type_id))
        }
        MessageKind::Hired { .. } => "Du hast die Stelle".into(),
        MessageKind::Wage { amount, .. } => format!("Lohn {amount}"),
        MessageKind::Warning { count, limit, .. } => format!("Verwarnung {count} von {limit}"),
        MessageKind::Dismissal { .. } => "Du hast die Stelle verloren".into(),
        MessageKind::GigCrates { .. } => "Job: Kisten tragen".into(),
        MessageKind::GigRepair { type_id, .. } => {
            format!("Job: {} reparieren", object_name(registry, type_id))
        }
        MessageKind::GigShift { .. } => "Job: Vertretung".into(),
        MessageKind::Stored { .. } => "Deine Sachen lagern".into(),
        MessageKind::MovedIn { .. } => "Du hast eine Wohnung".into(),
        MessageKind::Reinstated { .. } => "Kündigung vom Tisch".into(),
        MessageKind::HouseOffer { .. }
        | MessageKind::HouseBought { .. }
        | MessageKind::HouseRateOpen { .. }
        | MessageKind::HouseTaxOpen { .. }
        | MessageKind::HouseLost { .. }
        | MessageKind::HousePaidOff { .. }
        | MessageKind::HouseDefect { .. }
        | MessageKind::HouseRepaired { .. }
        | MessageKind::RepairBill { .. }
        | MessageKind::BillOverdue { .. } => house::title(kind, registry).unwrap_or_default(),
        MessageKind::Applications { .. }
        | MessageKind::TenantMovedIn { .. }
        | MessageKind::TenantCancelled { .. } => letting::title(kind, registry).unwrap_or_default(),
        MessageKind::RentReduced { .. }
        | MessageKind::TenantUnhappy { .. }
        | MessageKind::TenantLeaves { .. }
        | MessageKind::TenantMovedOut { .. } => tenants::title(kind, registry).unwrap_or_default(),
    }
}

/// Wie dringend eine Nachricht ist, solange sie ungelesen ist.
pub fn tone(kind: &MessageKind) -> Tone {
    match kind {
        MessageKind::Rent { arrears, .. } if arrears.is_positive() => Tone::Notice,
        MessageKind::SocialBenefit { .. }
        | MessageKind::BenefitCut { .. }
        | MessageKind::Rent { .. }
        | MessageKind::Repair { .. }
        | MessageKind::Hired { .. }
        | MessageKind::Wage { .. }
        | MessageKind::GigCrates { .. }
        | MessageKind::GigRepair { .. }
        | MessageKind::GigShift { .. }
        | MessageKind::MovedIn { .. }
        | MessageKind::Reinstated { .. }
        | MessageKind::HouseOffer { .. }
        | MessageKind::HouseBought { .. }
        | MessageKind::HousePaidOff { .. }
        | MessageKind::HouseRepaired { .. }
        | MessageKind::Applications { .. }
        | MessageKind::TenantMovedIn { .. } => Tone::Bright,
        MessageKind::Reminder { .. }
        | MessageKind::SecondReminder { .. }
        | MessageKind::Defect { .. }
        | MessageKind::Stored { .. }
        | MessageKind::Warning { .. }
        | MessageKind::HouseRateOpen { .. }
        | MessageKind::HouseTaxOpen { .. }
        | MessageKind::HouseDefect { .. }
        | MessageKind::TenantCancelled { .. }
        | MessageKind::RentReduced { .. }
        | MessageKind::RepairBill { .. }
        | MessageKind::BillOverdue { .. }
        | MessageKind::TenantUnhappy { .. }
        | MessageKind::TenantLeaves { .. }
        | MessageKind::TenantMovedOut { .. } => Tone::Notice,
        MessageKind::Termination { .. }
        | MessageKind::Eviction { .. }
        | MessageKind::Dismissal { .. }
        | MessageKind::HouseLost { .. } => Tone::Alarm,
    }
}

/// Warum die Miete offen bleibt, obwohl Geld in der Kasse ist: Was unter `keep` liegt, bucht
/// die Simulation nicht ab. Er wohnt allein, also zählt es einmal.
fn kept(keep: Money) -> String {
    if keep.is_positive() {
        format!("\nDie ersten {keep} bleiben dir zum Leben.")
    } else {
        String::new()
    }
}

/// Was als Nächstes kommt, wenn er nicht zahlt. Alte Stände kennen den Termin nicht.
fn threat(next: Option<SimTime>, what: &str) -> String {
    next.map_or(String::new(), |at| format!("\n{what}: {}.", clock_text(at)))
}

/// Einzelheiten zu einer Nachricht. `defects` wie in [`Mail`], `keep` aus der Balance
/// (`rent.keep_per_member`).
pub fn message_detail(
    message: &Message,
    now: SimTime,
    defects: Option<&[PlayerDefect]>,
    keep: Money,
    registry: &Registry,
) -> String {
    let behind = |arrears: Money| format!("Rückstand {arrears}.");
    match &message.kind {
        MessageKind::SocialBenefit { .. } => "Das Geld ist auf deinem Konto.".into(),
        MessageKind::BenefitCut { from_house, .. } => format!(
            "Letzte Woche blieben dir {from_house}\nvon den Mieten. Das zählt als Einkommen."
        ),
        MessageKind::Rent {
            charged,
            paid,
            arrears,
            ..
        } => {
            let mut text = if paid >= charged {
                "Abgebucht.".to_owned()
            } else {
                format!("Fällig {charged}, gezahlt {paid}.")
            };
            if arrears.is_positive() {
                text += &format!("\n{}", behind(*arrears));
            }
            if paid < charged {
                text += &kept(keep);
            }
            text
        }
        MessageKind::Reminder { arrears, next, .. } => {
            let next = threat(*next, "Zweite Mahnung");
            format!("Du bist mit {arrears} im Rückstand.{next}{}", kept(keep))
        }
        MessageKind::SecondReminder {
            arrears, fee, next, ..
        } => {
            let next = threat(*next, "Kündigung");
            format!("{}\nDarin {fee} Säumnisgebühr.{next}", behind(*arrears))
        }
        MessageKind::Termination {
            arrears,
            eviction_at,
            ..
        } => {
            let leave = if *eviction_at > now {
                let (at, away) = (clock_text(*eviction_at), due_in(*eviction_at, now));
                format!("Auszug {at}, {away}.\nZahlst du vorher alles, bleibst du.")
            } else {
                format!("Auszug war {}.", when(*eviction_at, now))
            };
            format!("{}\n{leave}", behind(*arrears))
        }
        MessageKind::Eviction {
            arrears, refund, ..
        } => format!(
            "{}\nKaution zurück: {refund}.\nSchlafen kannst du in der Notunterkunft.",
            behind(*arrears)
        ),
        MessageKind::Stored { count: 1, fee } => {
            format!("1 Stück aus deiner Wohnung lagert im\nGemeindezentrum. Abholen kostet {fee}.")
        }
        MessageKind::Stored { count, fee } => format!(
            "{count} Stück aus deiner Wohnung lagern im\nGemeindezentrum. Abholen kostet {fee}."
        ),
        MessageKind::MovedIn { deposit, rent, .. } => {
            format!("Kaution {deposit} und erste Woche {rent}\nsind gezahlt.")
        }
        MessageKind::Reinstated { .. } => "Alles ist bezahlt, du behältst die Wohnung.".into(),
        MessageKind::Defect { object, .. } => match defects {
            None => "Das war in deiner alten Wohnung.".into(),
            // Ein späterer Ausfall desselben Objekts hat seine eigene Nachricht.
            Some(open) => match open
                .iter()
                .find(|d| d.object == *object && d.since <= message.at)
            {
                Some(d) if d.reported_at.is_none() => "Melden kannst du es oben.".into(),
                Some(_) => "Schon gemeldet.".into(),
                None => "Inzwischen repariert.".into(),
            },
        },
        MessageKind::Repair { .. } => "Es funktioniert wieder.".into(),
        MessageKind::Hired { first, .. } => {
            let start = if *first > now {
                format!("{}, {}", clock_text(*first), due_in(*first, now))
            } else {
                when(*first, now)
            };
            format!("Erste Schicht: {start}.\nLohn gibt es montags um 08:00.")
        }
        MessageKind::Wage { .. } => "Für deine Schichten seit dem letzten Montag.".into(),
        MessageKind::Warning { limit, .. } => format!(
            "Du warst in deiner Schicht zu wenig da.\nBei {limit} Verwarnungen verlierst du die Stelle."
        ),
        MessageKind::Dismissal { rehire_at, .. } => {
            let again = if *rehire_at > now {
                // „Frühestens“: An dem Tag kann geschlossen sein.
                let day = city_scene::weekday_short(rehire_at.weekday());
                let away = due_in(*rehire_at, now);
                format!("Neu bewerben: frühestens {day}, {away}.")
            } else {
                "Du kannst dich wieder bewerben.".into()
            };
            format!("Du warst zu oft nicht da.\n{again}")
        }
        MessageKind::GigCrates { shop, count, until } => {
            crate::gig_text::crates_detail((*shop, *count), *until, now, registry)
        }
        MessageKind::GigRepair { place, until, .. } => {
            crate::gig_text::repair_detail(*place, *until, now, registry)
        }
        MessageKind::GigShift { shop, start, end } => {
            crate::gig_text::shift_detail(*shop, (*start, *end), now, registry)
        }
        kind @ (MessageKind::HouseOffer { .. }
        | MessageKind::HouseBought { .. }
        | MessageKind::HouseRateOpen { .. }
        | MessageKind::HouseTaxOpen { .. }
        | MessageKind::HouseLost { .. }
        | MessageKind::HousePaidOff { .. }
        | MessageKind::HouseDefect { .. }
        | MessageKind::HouseRepaired { .. }
        | MessageKind::RepairBill { .. }
        | MessageKind::BillOverdue { .. }) => {
            house::detail(kind, now, registry).unwrap_or_default()
        }
        kind @ (MessageKind::Applications { .. }
        | MessageKind::TenantMovedIn { .. }
        | MessageKind::TenantCancelled { .. }) => letting::detail(kind).unwrap_or_default(),
        kind @ (MessageKind::RentReduced { .. }
        | MessageKind::TenantUnhappy { .. }
        | MessageKind::TenantLeaves { .. }
        | MessageKind::TenantMovedOut { .. }) => {
            tenants::detail(kind, now, registry).unwrap_or_default()
        }
    }
}

/// Einzelheiten zu einem offenen Mangel. `ordered`: Es gibt einen Auftrag. Aus der Frist folgt
/// er nicht: Dem Eigentümer kann das Geld fehlen, dem Viertel der Handwerker.
pub fn defect_detail(defect: &PlayerDefect, ordered: bool, now: SimTime) -> String {
    let from = since(defect.since, now);
    if defect.reported_at.is_none() {
        return format!("Kaputt seit {from}, nicht gemeldet.");
    }
    let next = match defect.deadline {
        _ if ordered => "Die Reparatur ist beauftragt.".to_owned(),
        None => "Einen Termin gibt es nicht.".to_owned(),
        // Der Tick der Frist selbst ist noch nicht gerechnet.
        Some(at) if at >= now => {
            format!("Die Reparatur wird bis {} beauftragt.", clock_text(at))
        }
        Some(_) => "Noch ist niemand beauftragt.".to_owned(),
    };
    format!("Kaputt seit {from}, gemeldet.\n{next}")
}

/// Ausschnitt von höchstens `max` aus `len` Zeilen, in dem `cursor` möglichst mittig steht.
pub fn window(len: usize, cursor: usize, max: usize) -> Range<usize> {
    let start = cursor.saturating_sub(max / 2).min(len.saturating_sub(max));
    start..len.min(start + max)
}

/// Überschrift, mit Zähler, wenn nicht alles zu sehen ist.
fn heading(name: &str, shown: &Range<usize>, len: usize) -> Line {
    let mut text = name.to_owned();
    if shown.len() < len {
        text += &format!(" · {}–{} von {len}", shown.start + 1, shown.end);
    }
    line(text, Tone::Plain)
}

fn cursor(picked: bool) -> char {
    if picked { '>' } else { ' ' }
}

fn defect_lines(mail: &Mail, registry: &Registry) -> Vec<Line> {
    let open = mail.open_defects();
    if mail.defects.is_none() && mail.house.is_empty() {
        return Vec::new();
    }
    let name = match (open.is_empty(), mail.house.is_empty()) {
        (true, true) => return vec![line("In deiner Wohnung ist nichts kaputt", Tone::Plain)],
        (false, true) => "Kaputt in deiner Wohnung",
        (true, false) => "Kaputt in deinem Haus",
        (false, false) => "Kaputt bei dir und in deinem Haus",
    };
    let home = open.iter().map(|d| {
        let (state, tone) = match d.reported_at {
            None => ("nicht gemeldet", Tone::Notice),
            Some(_) => ("gemeldet", Tone::Plain),
        };
        let name = object_name(registry, &d.type_id);
        (Pick::Defect(d.object), format!("{name} · {state}"), tone)
    });
    let house = mail.house.iter().map(|d| {
        let (text, tone) = house::defect_line(d, registry);
        (Pick::House(d.object), text, tone)
    });
    let all: Vec<_> = home.chain(house).collect();
    let picked = |pick: &Pick| mail.pick == Some(*pick);
    let at = all.iter().position(|(pick, ..)| picked(pick)).unwrap_or(0);
    let shown = window(all.len(), at, DEFECT_LINES);
    let mut lines = vec![heading(name, &shown, all.len())];
    lines.extend(
        all[shown]
            .iter()
            .map(|(pick, text, tone)| line(format!("{} {text}", cursor(picked(pick))), *tone)),
    );
    lines
}

fn message_lines(mail: &Mail, registry: &Registry) -> Vec<Line> {
    let all = &mail.messages;
    if all.is_empty() {
        return vec![line("Noch keine Nachrichten", Tone::Plain)];
    }
    let picked = |m: &Message| mail.pick == Some(Pick::Message(m.id));
    let at = all.iter().position(|(m, _)| picked(m)).unwrap_or(0);
    let shown = window(all.len(), at, MESSAGE_LINES);
    let mut lines = vec![heading("Nachrichten", &shown, all.len())];
    lines.extend(all[shown].iter().map(|&(m, unread)| {
        let picked = picked(m);
        let mark = if unread { '•' } else { ' ' };
        let text = format!(
            "{}{mark} {:<WHEN_CHARS$} {}",
            cursor(picked),
            when(m.at, mail.now),
            title(&m.kind, registry)
        );
        let tone = match (unread, picked) {
            (true, _) => tone(&m.kind),
            (false, true) => Tone::Plain,
            (false, false) => Tone::Dim,
        };
        line(text, tone)
    }));
    lines
}

/// Der ganze Kasten.
pub fn page(mail: &Mail, registry: &Registry) -> Page {
    let detail = match mail.pick {
        Some(Pick::Defect(object)) => {
            let defect = mail.open_defects().iter().find(|d| d.object == object);
            defect.map(|d| defect_detail(d, mail.ordered.contains(&object), mail.now))
        }
        Some(Pick::House(object)) => {
            let defect = mail.house.iter().find(|d| d.object == object);
            defect.map(|d| house::defect_detail(d, mail.now, registry))
        }
        Some(Pick::Message(id)) => {
            let message = mail.messages.iter().find(|(m, _)| m.id == id);
            let keep = registry.balance.rent.keep_per_member;
            let open = mail.bill().map(|(_, open)| open);
            message.map(|(m, _)| {
                open.and_then(|open| house::open_bill(&m.kind, open, mail.now, registry))
                    .unwrap_or_else(|| {
                        message_detail(m, mail.now, mail.defects.as_deref(), keep, registry)
                    })
            })
        }
        None => None,
    };
    let many = mail.entries().len() > 1;
    Page {
        rent: rent_lines(mail.rent.as_ref(), mail.now),
        defects: defect_lines(mail, registry),
        messages: message_lines(mail, registry),
        detail: detail.unwrap_or_default(),
        keys: match mail.repairable().map(house::keys) {
            Some(keys) => keys,
            None if mail.bill().is_some() => "↑↓ wählen · Eingabe zahlt · P schließt",
            None => match (mail.reportable().is_some(), mail.payable().is_some(), many) {
                (true, _, true) => "↑↓ wählen · Eingabe meldet · P schließt",
                (true, _, false) => "Eingabe meldet den Mangel · P schließt",
                (false, true, true) => "↑↓ wählen · Eingabe zahlt · P schließt",
                (false, true, false) => "Eingabe zahlt den Rückstand · P schließt",
                (false, false, true) => "↑↓ wählen · P schließt",
                (false, false, false) => "P schließt",
            },
        },
    }
}

/// „2 neue Nachrichten“.
pub fn count(unread: usize) -> String {
    match unread {
        1 => "1 neue Nachricht".to_owned(),
        n => format!("{n} neue Nachrichten"),
    }
}

/// Zeile oben links; leer, wenn alles gelesen ist. `on_foot`: Nur dort öffnet `P`.
pub fn unread_line(unread: usize, on_foot: bool) -> String {
    match (unread, on_foot) {
        (0, _) => String::new(),
        (n, true) => format!("{} · P", count(n)),
        (n, false) => count(n),
    }
}

/// Einblendung zu neuen Nachrichten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastText {
    pub heading: String,
    /// Die wichtigsten Titel, höchstens [`TOAST_TITLES`].
    pub titles: Vec<Line>,
}

pub const TOAST_TITLES: usize = 2;
/// Unter der Einblendung, nur zu Fuß.
pub const TOAST_KEY: &str = "P öffnet dein Postfach";

/// Einblendung zu `messages`, die Dringenden zuerst. `None` ohne Nachricht.
pub fn toast(messages: &[&Message], registry: &Registry) -> Option<ToastText> {
    let mut titles: Vec<_> = messages
        .iter()
        .map(|m| line(title(&m.kind, registry), tone(&m.kind)))
        .collect();
    let heading = match titles.len() {
        0 => return None,
        1 => "Neue Nachricht".to_owned(),
        n => count(n),
    };
    titles.sort_by_key(|t| std::cmp::Reverse(t.tone));
    titles.truncate(TOAST_TITLES);
    Some(ToastText { heading, titles })
}

#[cfg(test)]
mod tests;
