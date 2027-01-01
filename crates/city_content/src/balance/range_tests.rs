//! Wertebereiche und Feldnamen des ganzen Balancing-Profils (Issue #58).

use crate::validator::ContentValidator;
use crate::{BalanceDef, Registry};

const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

fn parse(text: &str) -> BalanceDef {
    ron::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// Pfad unter `balance`, RON mit `?` an der Stelle des Werts, kleinster und
/// größter erlaubter Wert, dieselben beiden, wie die Meldung sie nennt.
type Range = (&'static str, &'static str, i64, i64, [&'static str; 2]);

const EUR_10_000: [&str; 2] = ["0,00 €", "10000,00 €"];
const EUR_MILLION: [&str; 2] = ["0,00 €", "1000000,00 €"];

#[rustfmt::skip]
const RANGES: &[Range] = &[
    ("money.start_balance.household", "money: (start_balance: (household: ?))", 0, 100_000_000, EUR_MILLION),
    ("money.start_balance.business", "money: (start_balance: (business: ?))", 0, 100_000_000, EUR_MILLION),
    ("money.start_balance.owner", "money: (start_balance: (owner: ?))", 0, 100_000_000, EUR_MILLION),
    ("money.social_benefit.basic_need_per_member", "money: (social_benefit: (basic_need_per_member: ?))", 0, 1_000_000, EUR_10_000),
    ("money.social_benefit.income_threshold_per_member", "money: (social_benefit: (income_threshold_per_member: ?))", 0, 1_000_000, EUR_10_000),
    ("money.social_benefit.housing_cap_per_household", "money: (social_benefit: (housing_cap_per_household: ?))", 0, 1_000_000, EUR_10_000),
    ("money.wages.first_payment_week", "money: (wages: (first_payment_week: ?))", 0, 8, ["0", "8"]),
    ("queues.patience_base_minutes", "queues: (patience_max_minutes: 240, patience_min_minutes: 1, patience_base_minutes: ?)", 1, 240, ["1", "240"]),
    ("queues.patience_min_minutes", "queues: (patience_max_minutes: 240, patience_base_minutes: 240, patience_min_minutes: ?)", 1, 240, ["1", "240"]),
    ("queues.patience_max_minutes", "queues: (patience_min_minutes: 1, patience_base_minutes: 1, patience_max_minutes: ?)", 1, 240, ["1", "240"]),
    ("queues.partner_wait_minutes", "queues: (partner_wait_minutes: ?)", 1, 240, ["1", "240"]),
    ("businesses.hold_minutes", "businesses: (hold_minutes: ?)", 6, 240, ["6", "240"]),
    ("businesses.substitute_lead_minutes", "businesses: (substitute_lead_minutes: ?)", 1, 180, ["1", "180"]),
    ("businesses.substitute_wait_minutes", "businesses: (substitute_wait_minutes: ?)", 1, 240, ["1", "240"]),
    ("businesses.last_entry_minutes", "businesses: (last_entry_minutes: ?)", 0, 59, ["0", "59"]),
    ("businesses.open_tolerance_minutes", "businesses: (open_tolerance_minutes: ?)", 0, 59, ["0", "59"]),
    ("businesses.walk_in.kiosk.daily_cents", r#"businesses: (walk_in: { "kiosk": (daily_cents: ?) })"#, 0, 10_000_000, ["0", "10000000"]),
    ("businesses.walk_in.kiosk.units.snack", r#"businesses: (walk_in: { "kiosk": (units: { "snack": ? }) })"#, 1, 10_000, ["1", "10000"]),
    ("businesses.walk_in_drinks.kiosk.per_hour.beer", r#"businesses: (walk_in_drinks: { "kiosk": (per_hour: { "beer": ? }) })"#, 0, 1_000, ["0", "1000"]),
    ("household.start_pantry_per_member", "household: (start_pantry_per_member: ?)", 0, 100, ["0", "100"]),
    ("household.daily_portions_per_member", "household: (daily_portions_per_member: ?)", 1, 100, ["1", "100"]),
    ("household.extended_daily_portions_per_member", "household: (daily_portions_per_member: 100, extended_daily_portions_per_member: ?)", 1, 100, ["1", "100"]),
    ("household.reserve_per_member", "household: (reserve_per_member: ?)", 0, 100, ["0", "100"]),
    ("household.open_extra_days", "household: (open_extra_days: ?)", 0, 14, ["0", "14"]),
    ("household.max_chores_per_day", "household: (max_chores_per_day: ?)", 1, 24, ["1", "24"]),
    ("household.min_window_minutes", "household: (min_window_minutes: ?)", 1, 1_440, ["1", "1440"]),
    ("household.after_shift_minutes", "household: (after_shift_minutes: ?)", 0, 1_440, ["0", "1440"]),
    ("household.assignment_window_minutes", "household: (min_deadline_minutes: 1, assignment_window_minutes: ?)", 1, 1_440, ["1", "1440"]),
    ("household.min_deadline_minutes", "household: (assignment_window_minutes: 1440, min_deadline_minutes: ?)", 1, 1_440, ["1", "1440"]),
    ("household.reassign_slack_minutes", "household: (reassign_slack_minutes: ?)", 0, 1_440, ["0", "1440"]),
    ("household.start_margin_minutes", "household: (start_margin_minutes: ?)", 0, 1_440, ["0", "1440"]),
    ("household.assigned_idle_recheck_minutes", "household: (assigned_idle_recheck_minutes: ?)", 1, 60, ["1", "60"]),
    ("household.food_bank_threshold_per_member", "household: (food_bank_threshold_per_member: ?)", 0, 1_000_000, EUR_10_000),
    ("maintenance.policies.normal.reaction_minutes", r#"maintenance: (policies: { "normal": (reaction_minutes: Some(?)) })"#, 0, 20_160, ["0", "20160"]),
    ("maintenance.craft.call_out_fee", "maintenance: (craft: (call_out_fee: ?))", 0, 1_000_000, EUR_10_000),
    ("maintenance.craft.labor_per_hour", "maintenance: (craft: (labor_per_hour: ?))", 0, 1_000_000, EUR_10_000),
    ("maintenance.craft.overhead_minutes", "maintenance: (craft: (overhead_minutes: ?))", 0, 1_440, ["0", "1440"]),
    ("maintenance.craft.lead_minutes", "maintenance: (craft: (lead_minutes: ?))", 0, 1_440, ["0", "1440"]),
    ("maintenance.craft.assign_timeout_minutes", "maintenance: (craft: (assign_timeout_minutes: ?))", 1, 1_440, ["1", "1440"]),
    ("maintenance.craft.max_attempts", "maintenance: (craft: (max_attempts: ?))", 1, 100, ["1", "100"]),
    ("maintenance.craft.meal_break_below", "maintenance: (craft: (meal_break_below: ?))", 0, 100, ["0", "100"]),
    ("maintenance.craft.outside_price_percent", "maintenance: (craft: (outside_price_percent: ?))", 100, 1_000, ["100", "1000"]),
    ("maintenance.craft.outside_lead_minutes", "maintenance: (craft: (outside_lead_minutes: ?))", 0, 20_160, ["0", "20160"]),
    ("maintenance.repairs.stove.labor_minutes", r#"maintenance: (repairs: { "stove": (labor_minutes: ?, part: "spare_parts") })"#, 1, 1_440, ["1", "1440"]),
    ("items.bag_volume", "items: (bag_volume_gear: 1000, return_empties_from: 1, forage_return_from: 1, bag_volume: ?)", 1, 1_000, ["1", "1000"]),
    ("items.bag_volume_gear", "items: (bag_volume: 1, return_empties_from: 1, forage_return_from: 1, collector_return_from: 1, bag_volume_gear: ?)", 1, 1_000, ["1", "1000"]),
    ("items.clear_after_days", "items: (clear_after_days: ?)", 1, 365, ["1", "365"]),
    ("items.max_loose_public_room", "items: (max_loose_public_total: 100000, max_loose_public_room: ?)", 1, 10_000, ["1", "10000"]),
    ("items.max_loose_private_room", "items: (max_loose_private_room: ?)", 1, 10_000, ["1", "10000"]),
    ("items.max_loose_public_total", "items: (max_loose_public_room: 1, max_loose_public_total: ?)", 1, 100_000, ["1", "100000"]),
    ("items.drop_margin_cm", "items: (drop_margin_cm: ?)", 1, 100, ["1", "100"]),
    ("items.return_empties_from", "items: (bag_volume: 1000, bag_volume_gear: 1000, return_empties_from: ?)", 1, 1_000, ["1", "1000"]),
    ("items.collector_return_from", "items: (bag_volume_gear: 1000, collector_return_from: ?)", 1, 1_000, ["1", "1000"]),
    ("items.collector_last_call_minutes", "items: (collector_last_call_minutes: ?)", 1, 1_440, ["1", "1440"]),
    ("items.collector_idle_recheck_minutes", "items: (collector_idle_recheck_minutes: ?)", 1, 1_440, ["1", "1440"]),
    ("items.forage_return_from", "items: (bag_volume: 1000, bag_volume_gear: 1000, forage_return_from: ?)", 1, 1_000, ["1", "1000"]),
    ("items.forage_rest_hours", "items: (forage_rest_hours: ?)", 1, 168, ["1", "168"]),
    ("items.forage_evening_hours", "items: (forage_evening_hours: ?)", 1, 168, ["1", "168"]),
    ("items.forage_money_below", "items: (forage_money_below: ?)", 0, 1_000_000, EUR_10_000),
    ("rent.cold_cents_per_sqm", "rent: (cold_cents_per_sqm: ?)", 0, 2_000_000, ["0", "2000000"]),
    ("rent.utilities_cents_per_sqm", "rent: (utilities_cents_per_sqm: ?)", 0, 2_000_000, ["0", "2000000"]),
    ("rent.deposit_weeks", "rent: (deposit_weeks: ?)", 0, 52, ["0", "52"]),
    ("rent.keep_per_member", "rent: (keep_per_member: ?)", 0, 1_000_000, EUR_10_000),
    ("rent.late_fee_percent", "rent: (late_fee_percent: ?)", 0, 100, ["0", "100"]),
    ("rent.reminder_after_days", "rent: (second_reminder_after_days: 364, termination_after_days: 365, reminder_after_days: ?)", 1, 363, ["1", "365"]),
    ("rent.eviction_after_days", "rent: (eviction_after_days: ?)", 1, 365, ["1", "365"]),
    ("rent.move_out_minutes", "rent: (move_out_minutes: ?)", 1, 720, ["1", "720"]),
    ("rent_reduction.required.water", r#"rent_reduction: (required: { "water": ? })"#, 1, 100, ["1", "100"]),
    ("rent_reduction.from_day", "rent_reduction: (from_day: ?)", 1, 365, ["1", "365"]),
    ("satisfaction.start", "satisfaction: (start: ?)", 0, 100, ["0", "100"]),
    ("satisfaction.weight_objects", "satisfaction: (weight_objects: ?)", 0, 1_000, ["0", "1000"]),
    ("satisfaction.weight_temperature", "satisfaction: (weight_temperature: ?)", 0, 1_000, ["0", "1000"]),
    ("satisfaction.weight_reaction", "satisfaction: (weight_reaction: ?)", 0, 1_000, ["0", "1000"]),
    ("satisfaction.max_drop_per_day", "satisfaction: (max_drop_per_day: ?)", 1, 100, ["1", "100"]),
    ("satisfaction.max_rise_per_day", "satisfaction: (max_rise_per_day: ?)", 1, 100, ["1", "100"]),
    ("satisfaction.cool_full_minutes", "satisfaction: (cool_free_minutes: 0, cool_full_minutes: ?)", 1, 1_440, ["1", "1440"]),
    ("satisfaction.reaction_zero_days", "satisfaction: (reaction_free_days: 0, reaction_zero_days: ?)", 1, 365, ["1", "365"]),
    ("satisfaction.reaction_memory_days", "maintenance: (retain_closed_days: 365), satisfaction: (reaction_memory_days: ?)", 0, 364, ["0", "364"]),
    ("satisfaction.notice_below", "satisfaction: (notice_below: ?)", 0, 100, ["0", "100"]),
    ("satisfaction.notice_after_days", "satisfaction: (notice_after_days: ?)", 1, 365, ["1", "365"]),
    ("satisfaction.notice_period_days", "satisfaction: (notice_period_days: ?)", 1, 365, ["1", "365"]),
    ("player.balance", "player: (balance: ?)", 0, 100_000_000, EUR_MILLION),
    ("player.pantry", "player: (pantry: ?)", 0, 1_000, ["0", "1000"]),
    ("player.mailbox_limit", "player: (mailbox_limit: ?)", 1, 1_000, ["1", "1000"]),
    ("player.critical_urgency_milli", "player: (critical_urgency_milli: ?)", 1, 1_000, ["1", "1000"]),
    ("player.wake_minute", "player: (wake_minute: ?)", 0, 1_439, ["0", "1439"]),
    ("player.shift_lead_minutes", "player: (shift_lead_minutes: ?)", 0, 720, ["0", "720"]),
    ("gigs.wage", "gigs: (wage: ?)", 1, 100_000, ["0,01 €", "1000,00 €"]),
    ("gigs.crates", "gigs: (crates: ?)", 1, 20, ["1", "20"]),
    ("gigs.until_hour", "gigs: (until_hour: ?)", 5, 23, ["5", "23"]),
    ("estate.price", "estate: (down_payment: 0, price: ?)", 1, 100_000_000, ["0,01 €", "1000000,00 €"]),
    ("estate.down_payment", "estate: (price: 400000, down_payment: ?)", 0, 400_000, ["0,00 €", "4000,00 €"]),
    ("estate.closing_cost_percent", "estate: (closing_cost_percent: ?)", 0, 100, ["0", "100"]),
    ("estate.weekly_rate", "estate: (weekly_rate: ?)", 1, 100_000_000, ["0,01 €", "1000000,00 €"]),
    ("estate.weekly_tax", "estate: (weekly_tax: ?)", 0, 100_000_000, EUR_MILLION),
    ("estate.max_open_rates", "estate: (max_open_rates: ?)", 1, 52, ["1", "52"]),
    ("letting.applications_hour", "letting: (applications_hour: ?)", 5, 21, ["5", "21"]),
    ("letting.max_per_day", "letting: (max_per_day: ?)", 1, 20, ["1", "20"]),
    ("letting.patience_days", "letting: (patience_days: ?)", 1, 28, ["1", "28"]),
    ("letting.move_in_hour", "letting: (move_in_hour: ?)", 9, 21, ["9", "21"]),
    ("climate.comfort.cold_decay_per_hour", "climate: (comfort: (cold_decay_per_hour: ?))", 0, 100, ["0", "100"]),
    ("climate.comfort.cool_decay_per_hour", "climate: (comfort: (cool_decay_per_hour: ?))", 0, 100, ["0", "100"]),
    ("decision.primary_need_share", "decision: (primary_need_share: ?)", 0, 1, ["0", "1"]),
    ("choices.c[0].max_empties_volume", r#"choices: { "c": [(max_empties_volume: Some(?))] }"#, 0, 1_000, ["0", "1000"]),
];

/// Die Grenzen selbst sind erlaubt; eins darunter und eins darüber lehnen das
/// Profil und der Validator mit Pfad und Bereich ab.
#[test]
fn values_outside_the_range_are_rejected() {
    let mut validator = ContentValidator::load_dir(CONTENT);
    for &(path, section, min, max, [shown_min, shown_max]) in RANGES {
        let with = |value: i64| section.replace('?', &value.to_string());
        for value in [min, max] {
            let def = parse(&format!("Balance({})", with(value)));
            assert_eq!(
                def.findings().len(),
                0,
                "{path} {value}: {:?}",
                def.findings()
            );
        }
        let mut outside = vec![if path == "rent.reminder_after_days" {
            366
        } else {
            max + 1
        }];
        // Eine negative Zahl lehnt bei Feldern ohne Vorzeichen schon RON ab.
        let signed = shown_min.contains('€');
        if min > 0 || signed {
            outside.push(min - 1);
        }
        for value in outside {
            let def = parse(&format!("Balance({})", with(value)));
            let error = def.findings().iter().map(ToString::to_string).find(|e| {
                e.contains(&format!("`balance.{path}`: "))
                    && e.ends_with(&format!(", erlaubt {shown_min} bis {shown_max}"))
            });
            let error = error.unwrap_or_else(|| panic!("{path} {value}: {:?}", def.findings()));
            if !signed {
                assert!(error.contains(&format!("`: {value}, ")), "{error}");
            }
            validator.registry_mut().balance = def;
            let report = validator.report();
            let message = error.split("`: ").last().unwrap();
            assert!(
                report
                    .errors()
                    .any(|f| f.id == format!("balance.{path}") && f.message.contains(message)),
                "{path} {value} fehlt im Validator"
            );
        }
    }
}

/// Der Grundwert der Geduld liegt zwischen den beiden Grenzen.
#[test]
fn patience_base_lies_between_the_limits() {
    for (section, field) in [
        ("patience_min_minutes: 9", "patience_base_minutes`: 8 "),
        ("patience_max_minutes: 7", "patience_base_minutes`: 8 "),
        ("patience_min_minutes: 21", "patience_max_minutes`: 20 "),
    ] {
        let def = parse(&format!("Balance(queues: ({section}))"));
        let found = def.queues.findings();
        assert_eq!(found.len(), 1, "{section}: {found:?}");
        let text = found[0].to_string();
        assert!(text.contains(&format!("balance.queues.{field}")), "{text}");
    }
}

/// Die Mahnfristen steigen und enden spätestens nach einem Jahr.
#[test]
fn rent_deadlines_end_within_a_year() {
    for field in ["second_reminder_after_days", "termination_after_days"] {
        let def = parse(&format!("Balance(rent: ({field}: 366))"));
        let text = def.rent.findings()[0].to_string();
        let expected = format!("balance.rent.{field}`: 366, erlaubt 0 bis 365");
        assert!(text.contains(&expected), "{text}");
    }
}

/// Grenzen, die sich nicht einzeln anfahren lassen: Die freie Zeit liegt unter der
/// vollen, und behobene Defekte bleiben mindestens acht Tage stehen.
#[test]
fn paired_limits_have_an_upper_end() {
    for (section, expected) in [
        (
            "satisfaction: (cool_free_minutes: 1441)",
            "satisfaction.cool_free_minutes`: 1441, erlaubt 0 bis 1440",
        ),
        (
            "satisfaction: (reaction_free_days: 366)",
            "satisfaction.reaction_free_days`: 366, erlaubt 0 bis 365",
        ),
        (
            "maintenance: (retain_closed_days: 366)",
            "maintenance.retain_closed_days`: 366, erlaubt 0 bis 365",
        ),
    ] {
        let def = parse(&format!("Balance({section})"));
        let found: Vec<String> = def.findings().iter().map(ToString::to_string).collect();
        assert!(
            found.iter().any(|text| text.contains(expected)),
            "{section}: {found:?}"
        );
    }
    assert!(
        parse("Balance(maintenance: (retain_closed_days: 365))")
            .findings()
            .is_empty()
    );
}

/// Jede Zahl in `balance.ron` hat einen Bereich: Plus und minus eine Milliarde lehnt
/// das Laden an jeder Stelle ab. Fehlt einem neuen Feld die Prüfung, fällt es hier auf.
#[test]
fn every_shipped_number_has_a_range() {
    let text = std::fs::read_to_string(format!("{CONTENT}/balance.ron")).unwrap();
    let mut checked = 0;
    let mut accepted = Vec::new();
    let mut start = 0;
    for (number, line) in (1..).zip(text.split_inclusive('\n')) {
        let code = &line[..line.find("//").unwrap_or(line.len())];
        for (from, to) in numbers(code) {
            for value in ["1000000000", "-1000000000"] {
                let (before, after) = (&text[..start + from], &text[start + to..]);
                let changed = format!("{before}{value}{after}");
                let loads = ron::from_str::<BalanceDef>(&changed);
                if loads.is_ok_and(|def| def.findings().is_empty()) {
                    accepted.push(format!("Zeile {number}: {} mit {value}", code.trim()));
                }
            }
            checked += 1;
        }
        start += line.len();
    }
    assert!(checked > 150, "nur {checked} Zahlen gefunden");
    assert!(accepted.is_empty(), "{accepted:#?}");
}

/// Anfang und Ende jeder Zahl in `code`, ohne Ziffern in Namen und Texten.
fn numbers(code: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut word: Option<usize> = None;
    for (i, c) in code.char_indices().chain([(code.len(), ' ')]) {
        if !quoted && (c.is_alphanumeric() || "_.-".contains(c)) {
            word.get_or_insert(i);
            continue;
        }
        if let Some(from) = word.take()
            && code[from..i].starts_with(|c: char| c == '-' || c.is_ascii_digit())
        {
            out.push((from, i));
        }
        quoted ^= c == '"';
    }
    out
}

/// Ein Tippfehler im Feldnamen gilt nirgends still als Standardwert.
#[test]
fn unknown_fields_are_rejected() {
    parse(
        r#"Balance(businesses: (walk_in_drinks: { "k": (crate: Some((good: "g", day_permille: 1))) }))"#,
    );
    for section in [
        "?",
        "money: (?)",
        "money: (start_balance: (?))",
        "money: (social_benefit: (?))",
        "money: (wages: (?))",
        "climate: (?)",
        "climate: (comfort: (?))",
        "queues: (?)",
        "goods: (?)",
        "businesses: (?)",
        r#"businesses: (walk_in: { "k": (?) })"#,
        r#"businesses: (walk_in_drinks: { "k": (?) })"#,
        r#"businesses: (walk_in_drinks: { "k": (crate: Some((good: "g", day_permille: 1, ?))) })"#,
        r#"businesses: (walk_in_drinks: { "k": (place_weights: (?)) })"#,
        "household: (?)",
        "maintenance: (?)",
        r#"maintenance: (policies: { "p": (?) })"#,
        "maintenance: (craft: (?))",
        r#"maintenance: (repairs: { "r": (?) })"#,
        "items: (?)",
        "rent: (?)",
        "rent_reduction: (?)",
        "satisfaction: (?)",
        "player: (?)",
        "gigs: (?)",
        "estate: (?)",
        "letting: (?)",
        "decision: (?)",
        r#"choices: { "c": [(?)] }"#,
    ] {
        let text = format!("Balance({})", section.replace('?', "tippfehler: 99"));
        let error = ron::from_str::<BalanceDef>(&text).expect_err(section);
        assert!(
            error.to_string().contains("tippfehler"),
            "{section}: {error}"
        );
    }
}

/// Der ausgelieferte Content hat keinen Befund.
#[test]
fn shipped_balance_has_no_findings() {
    let registry = Registry::load_dir(CONTENT).unwrap();
    assert!(registry.balance.findings().is_empty());
}
