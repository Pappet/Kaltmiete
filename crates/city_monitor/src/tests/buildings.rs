use super::registry;
use crate::buildings::*;
use crate::history::{History, ObjectEvent, SAMPLE_MINUTES};
use crate::setup::build_world;
use crate::views::known_name;
use city_content::{ObjectOverride, Registry, ScenarioDef};
use city_core::{AgentId, HouseholdId, ObjectId, PlaceId, SimTime};
use city_sim::craft::{Job, JobId, JobOrigin, JobPrice, JobStatus};
use city_sim::maintenance::{
    Defect, DefectId, DefectReport, FailureOrigin, MaintenanceEventKind, UnitKey,
};
use city_sim::{AccountId, Households, ObjectIndex, SimWorld, object_id};
use std::collections::BTreeSet;

fn unit(key: &str) -> UnitRef {
    UnitRef::Unit(UnitKey(key.into()))
}

/// `mini` mit kaputter Heizung (Zustand 30) in `c_flat_1` ab Start, Seed 1.
/// Ohne `policy` gilt die Politik aus dem Content: `landlord_c` ist „sparsam“.
pub(super) fn broken_heating(copies: u32, policy: Option<&str>) -> (Registry, SimWorld) {
    let mut registry = registry();
    let mut scenario = ScenarioDef::ad_hoc("mini", 1, 3);
    scenario.copies = copies;
    scenario.objects.insert(
        "c_flat_1_radiator".into(),
        ObjectOverride {
            condition: Some(30),
            broken: Some(true),
        },
    );
    if let Some(policy) = policy {
        scenario.owners.insert("landlord_c".into(), policy.into());
    }
    scenario.apply(&mut registry).unwrap();
    let sim = build_world(&registry, &scenario).unwrap();
    (registry, sim)
}

fn row<'a>(rows: &'a [UnitRow], key: &str) -> &'a UnitRow {
    let key = unit(key);
    rows.iter().find(|r| r.key == key).unwrap()
}

fn ids(units: &[UnitRow]) -> Vec<ObjectId> {
    let objects = units.iter().flat_map(|u| &u.objects);
    objects.map(|o| o.object).collect()
}

/// Jedes Objekt steht genau einmal in der Liste, auch auf der Straße, in der
/// Außenwelt und in einer Kopie des Viertels.
#[test]
fn every_object_is_listed_once() {
    let (registry, sim) = broken_heating(2, None);
    let rows = unit_rows(&sim, &registry);
    let listed = ids(&rows);
    let unique: BTreeSet<ObjectId> = listed.iter().copied().collect();
    let index = &sim.world().resource::<ObjectIndex>().0;
    assert_eq!(listed.len(), index.len());
    assert_eq!(unique, index.keys().copied().collect());
    for unit in &rows {
        assert!(unit.objects.is_sorted_by_key(|o| &o.key), "{:?}", unit.key);
    }

    let keys: BTreeSet<&UnitRef> = rows.iter().map(|r| &r.key).collect();
    assert_eq!(keys.len(), rows.len(), "Einheit doppelt");
    for district in ["mini", "mini_2"] {
        let outside = UnitRef::Outside(district.into());
        let outside = rows.iter().find(|r| r.key == outside).unwrap();
        assert!(!outside.objects.is_empty() && outside.rooms.is_empty());
        // Gleiche Einheits-IDs, aber eigene Bewohner und Objekte.
        let flat = row(&rows, &format!("{district}/c_flat_1"));
        let radiator = object_id(district, "c_flat_1_radiator");
        assert!(flat.objects.iter().any(|o| o.object == radiator));
        assert_eq!(flat.open_defects, 1);
        let households = &sim.world().resource::<Households>().0;
        let home = city_sim::household_id(district, "c_flat_1");
        let residents: Vec<AgentId> = flat.residents.iter().map(|(id, _)| *id).collect();
        assert_eq!(residents, households[&home].members);
    }
}

/// Eine Einheit zeigt Temperaturen, Zustand und Mangel aus der Simulation.
#[test]
fn unit_rows_show_temperature_condition_and_defects() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(0, 6, 0));
    // Der letzte Messpunkt; drei Minuten später ist der Raum schon kälter.
    let room = sim.room_climate().apartments()["mini/c_flat_1"][0];
    let sampled = (
        sim.room_climate().temperature(room).unwrap(),
        sim.room_climate().outside(),
    );
    let now = SimTime::at(0, 6, 3);
    history.advance(&mut sim, now);
    // Ein gesetztes Flag ohne Ausfall: kaputt, aber kein Mangel.
    let stove = object_id("mini", "c_flat_1_stove");
    assert!(sim.set_object_flag(stove, "broken", true));
    // Stark abgenutzt, aber ohne Eigentümerkonto: Der Hahn der Stadt fällt
    // nie aus.
    let city_faucet = object_id("mini", "shelter_faucet");
    assert!(sim.set_object_condition_for_test(city_faucet, 10_000));

    let rows = unit_rows(&sim, &registry);
    let flat = row(&rows, "mini/c_flat_1");
    assert_eq!(flat.owner, "mini/landlord_c");
    assert!(!flat.name.is_empty() && !flat.building.is_empty());
    assert!(flat.heated && !flat.residents.is_empty());
    assert!(!flat.rooms.is_empty());
    for room in &flat.rooms {
        assert_eq!(sim.room_climate().temperature(room.place), Some(room.temp));
        assert!(room.temp < 18.0, "{room:?}");
        assert_ne!(room.level, TempLevel::Warm);
    }
    let temps = flat.rooms.iter().map(|r| r.temp);
    assert_eq!(flat.coldest, temps.reduce(f32::min));
    let warm = row(&rows, "mini/a_flat_1");
    assert!(warm.rooms.iter().all(|r| r.level == TempLevel::Warm));

    let object = |key: &str| {
        let mut all = rows.iter().flat_map(|u| &u.objects);
        all.find(|o| o.key == key).unwrap()
    };
    let radiator = object("c_flat_1_radiator");
    let defect = sim.defects().open_at(radiator.object).unwrap();
    assert_eq!(radiator.type_name, "Heizkörper");
    assert!(radiator.broken && radiator.defect == Some(defect.id));
    let stove = object("c_flat_1_stove");
    assert!(stove.broken && stove.defect.is_none());
    assert_eq!(flat.open_defects, 1);
    // Zustand mit dem Verschleiß eines Tages. Der Heizkörper liegt unter
    // seiner Ausfallschwelle (40), das alte Bett noch über seiner (25).
    assert!((29..=30).contains(&radiator.condition) && radiator.at_risk);
    let old_bed = object("a_flat_2_bed");
    assert!((34..=35).contains(&old_bed.condition) && !old_bed.at_risk);
    let faucet = object("shelter_faucet");
    assert!(faucet.condition == 10 && !faucet.at_risk);

    let defects = defect_rows(&sim, &registry);
    let [row] = defects.as_slice() else {
        panic!("{defects:?}");
    };
    assert_eq!((row.id, row.object), (defect.id, radiator.object));
    assert_eq!(row.object_label, "Heizkörper (c_flat_1_radiator)");
    assert_eq!((&row.unit, &row.owner), (&flat.key, &flat.owner));
    assert!(row.urgent && row.fixed_at.is_none());
    assert_eq!(row.failed_at, SimTime::at(0, 0, 0));
    assert_eq!(row.age_ticks, now - SimTime::at(0, 0, 0));
    let report = row.report.as_ref().unwrap();
    assert!(flat.residents.iter().any(|(_, n)| *n == report.reporter));
    assert_eq!(row.job.state, JobState::Reported);

    // Verlauf auf dem Raster, je Zeit ein Wert.
    let inside = temperature_series(&history, room, 0);
    let minutes: Vec<f32> = inside.iter().map(|p| p.0).collect();
    let grid = (0..=360).step_by(SAMPLE_MINUTES as usize);
    assert_eq!(minutes, grid.map(|m| m as f32).collect::<Vec<_>>());
    let outside = outside_series(&history, 0);
    assert_eq!(outside.len(), inside.len());
    assert_eq!((inside[36].1, outside[36].1), sampled);
    assert!(temperature_series(&history, room, 1).is_empty());
}

/// Ein offener Mangel ohne Meldung.
fn defect() -> Defect {
    Defect {
        id: DefectId(4),
        object: ObjectId(1),
        type_id: "radiator".into(),
        place: PlaceId(1),
        unit: Some(UnitKey("x/flat".into())),
        owner: Some(AccountId::Owner("x/landlord".into())),
        origin: FailureOrigin::Start,
        failed_at: SimTime::at(0, 0, 0),
        report: None,
        fixed_at: None,
        job: None,
        retry_at: None,
    }
}

/// Der Auftragsstatus vom Ausfall bis zur Behebung.
#[test]
fn defect_status_follows_the_job() {
    let mut defect = defect();
    let mut job = Job {
        id: JobId(7),
        district: "x".into(),
        object: defect.object,
        type_id: defect.type_id.clone(),
        place: defect.place,
        unit: defect.unit.clone(),
        payer: defect.owner.clone().unwrap(),
        origin: JobOrigin::OwnerPolicy,
        defect: Some(defect.id),
        ordered_at: SimTime::at(1, 6, 0),
        quoted_start: SimTime::at(1, 7, 30),
        price: JobPrice::default(),
        status: JobStatus::Queued,
        attempts: 0,
    };
    let check = |defect: &Defect, job: Option<&Job>, state: JobState, text: &str| {
        let cell = job_cell(defect, job, &|id| format!("Agent {}", id.0));
        assert_eq!((cell.state, cell.text.as_str()), (state, text));
    };
    check(&defect, None, JobState::Unreported, "nicht gemeldet");
    // Ein Bewohner kann den Auftrag vor jeder Meldung vergeben.
    let waiting = "Auftrag 7 wartet, Beginn etwa Tag 2 07:30";
    check(&defect, Some(&job), JobState::Queued, waiting);

    let report = |deadline| {
        Some(DefectReport {
            reported_at: SimTime::at(0, 6, 0),
            reporter: AgentId(1),
            household: Some(HouseholdId(1)),
            deadline,
        })
    };
    defect.report = report(None);
    let ignored = "keine Frist (Eigentümer reagiert nicht)";
    check(&defect, None, JobState::NoDeadline, ignored);
    defect.report = report(Some(SimTime::at(1, 6, 0)));
    let deadline = "gemeldet, Frist bis Tag 2 06:00";
    check(&defect, None, JobState::Reported, deadline);
    // Ein Neuversuch vor der Frist ändert nichts: Vergeben wird erst danach.
    defect.retry_at = Some(SimTime::at(1, 4, 0));
    check(&defect, None, JobState::Reported, deadline);
    defect.retry_at = Some(SimTime::at(2, 4, 0));
    check(&defect, None, JobState::Retry, "Neuversuch ab Tag 3 04:00");

    defect.job = Some(job.id);
    check(&defect, Some(&job), JobState::Queued, waiting);
    let (agent, since) = (AgentId(9), SimTime::at(2, 8, 5));
    job.status = JobStatus::Assigned { agent, at: since };
    check(
        &defect,
        Some(&job),
        JobState::Assigned,
        "zugeteilt an Agent 9",
    );
    job.status = JobStatus::Underway { agent, since };
    check(
        &defect,
        Some(&job),
        JobState::Underway,
        "Agent 9 ist dran seit Tag 3 08:05",
    );
    // Der Verweis auf den beendeten Auftrag bleibt am behobenen Mangel.
    defect.fixed_at = Some(SimTime::at(2, 9, 0));
    check(&defect, None, JobState::Fixed, "behoben Tag 3 09:00");
}

/// Offene Mängel stehen vor den behobenen: der älteste offene und der zuletzt
/// behobene zuerst. Dringend sind nur Heizung und Wasser.
#[test]
fn defects_sort_by_age_then_by_repair() {
    let registry = registry();
    let mut sim = super::mini(&registry);
    let keys = [
        "a_flat_1_stove",
        "a_flat_3_faucet",
        "b_flat_1_radiator",
        "b_flat_2_stove",
    ];
    let mut minute = 0;
    let mut step = |sim: &mut SimWorld| {
        minute += 5;
        sim.run_until(SimTime::at(0, 0, minute), true);
    };
    for key in keys {
        assert!(sim.fail_object_for_test(object_id("mini", key)), "{key}");
        step(&mut sim);
    }
    // Der spätere Ausfall wird zuerst behoben.
    for key in [keys[3], keys[1]] {
        assert!(sim.set_object_flag(object_id("mini", key), "broken", false));
        step(&mut sim);
    }
    let rows = defect_rows(&sim, &registry);
    let short: Vec<_> = rows
        .iter()
        .map(|r| (r.object, r.fixed_at.is_some(), r.urgent))
        .collect();
    let [stove, faucet, radiator, other_stove] = keys.map(|key| object_id("mini", key));
    assert_eq!(
        short,
        [
            (stove, false, false),
            (radiator, false, true),
            (faucet, true, true),
            (other_stove, true, false),
        ]
    );
}

/// Der kälteste Raum entscheidet, in der Einheit und in der Kette. In `mini`
/// sind die Räume einer Wohnung fast gleich warm, deshalb stehen die Werte von
/// Hand da.
#[test]
fn coldest_room_decides() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    let rows = unit_rows(&sim, &registry);
    let mut flat = row(&rows, "mini/a_flat_1").clone();
    let rooms = flat.rooms.len();
    assert!(rooms >= 2);
    for (i, room) in flat.rooms.iter_mut().enumerate() {
        room.temp = if i == 1 { 15.0 } else { 20.0 };
    }
    assert_eq!(coldest_room(&flat), Some(&flat.rooms[1]));

    history.climate.times.push(SimTime::at(0, 0, 10));
    for temps in history.climate.rooms.values_mut() {
        temps.push(20.0);
    }
    let cold = history.climate.rooms.get_mut(&flat.rooms[1].place).unwrap();
    *cold.last_mut().unwrap() = 15.0;
    let chain = chain_rows(&sim, &registry, &history, Some(&flat.key), 0..1);
    let texts: Vec<_> = chain.iter().map(|r| (r.at, r.text.as_str())).collect();
    let at = SimTime::at(0, 0, 10);
    assert_eq!(texts, [(at, "unter 18 °C"), (at, "unter 16 °C")]);
}

/// Einheiten ohne Heizquelle folgen der Außentemperatur und werden nicht
/// bewertet; eine mit kaputter Heizung schon.
#[test]
fn unheated_units_have_no_temperature_level() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 0, 0));
    let rows = unit_rows(&sim, &registry);
    let chain = |key: &UnitRef| chain_rows(&sim, &registry, &history, Some(key), 0..2);
    for key in ["mini/a_common", "mini/estate_agency"] {
        let unit = row(&rows, key);
        assert!(!unit.heated && !unit.rooms.is_empty(), "{key}");
        assert!(unit.coldest.unwrap() < 16.0, "{unit:?}");
        let mut levels = unit.rooms.iter().map(|r| r.level);
        assert!(levels.all(|l| l == TempLevel::Unheated), "{key}");
        assert_eq!(chain(&unit.key), [], "{key}");
    }
    let flat = row(&rows, "mini/c_flat_1");
    assert!(flat.heated);
    assert!(flat.rooms.iter().any(|r| r.level == TempLevel::Cold));
    assert!(
        chain(&flat.key)
            .iter()
            .any(|r| r.kind == ChainKind::Cooling(TempLevel::Cold))
    );
}

/// Übergänge an beiden Schwellen; ein Sprung über beide ergibt zwei.
#[test]
fn temperature_crossings_at_both_thresholds() {
    use Crossing::{AboveCold, AboveCool, BelowCold, BelowCool};
    let at = |i: usize| SimTime::at(0, i as u64, 0);
    let run = |temps: &[f32]| {
        let times: Vec<SimTime> = (0..temps.len()).map(at).collect();
        temperature_crossings(&times, temps, 16.0, 18.0)
    };
    // Genau auf der Schwelle gilt die wärmere Stufe.
    assert_eq!(run(&[20.0, 18.0, 18.5]), []);
    assert_eq!(
        run(&[18.0, 17.9, 16.0, 15.9, 15.0, 16.0, 17.9, 18.0]),
        [
            (at(1), BelowCool),
            (at(3), BelowCold),
            (at(5), AboveCold),
            (at(7), AboveCool),
        ]
    );
    assert_eq!(
        run(&[15.0, 19.0]),
        [
            (at(0), BelowCool),
            (at(0), BelowCold),
            (at(1), AboveCold),
            (at(1), AboveCool),
        ]
    );
}

/// Die Kette einer kaputten Heizung bis zur warmen Wohnung, mit der Politik
/// „sparsam“ (Frist 20 Stunden) aus dem Content.
#[test]
fn chain_from_failure_to_warm_again() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(3, 0, 0));
    let flat = unit("mini/c_flat_1");
    let chain = chain_rows(&sim, &registry, &history, Some(&flat), 0..3);
    assert!(chain.iter().all(|r| r.unit.as_ref() == Some(&flat)));
    let find = |kind: ChainKind, text: &str| {
        let hit = chain
            .iter()
            .position(|r| r.kind == kind && r.text.contains(text));
        hit.unwrap_or_else(|| panic!("`{text}` fehlt: {chain:#?}"))
    };
    let failure = find(ChainKind::Failure, "c_flat_1_radiator) ausgefallen");
    let report = find(ChainKind::Report, "gemeldet von");
    let order = find(ChainKind::Order, "vergeben");
    let assigned = find(ChainKind::Order, "zugeteilt an");
    let underway = find(ChainKind::Order, "beginnt Auftrag");
    let cold = find(ChainKind::Cooling(TempLevel::Cold), "unter 16 °C");
    let repair = find(ChainKind::Repair, "repariert von");
    let warm = find(ChainKind::Warming(TempLevel::Warm), "wieder über 18 °C");
    // Meldung und Auskühlung haben keine feste Reihenfolge zueinander.
    let work = [failure, report, order, assigned, underway, repair, warm];
    assert!(work.is_sorted_by(|a, b| a < b), "{work:?} {chain:#?}");
    assert!(failure < cold && cold < repair, "{chain:#?}");

    // Die Zeiten sind die der Simulation, und nach dem Ende ist alles heil.
    let defects = defect_rows(&sim, &registry);
    let fixed = defects.iter().find(|d| d.unit == flat).unwrap();
    assert_eq!(chain[failure].at, fixed.failed_at);
    assert_eq!(chain[report].at, fixed.report.as_ref().unwrap().at);
    assert_eq!(Some(chain[repair].at), fixed.fixed_at);
    assert_eq!(fixed.job.state, JobState::Fixed);
    assert_eq!(fixed.age_ticks, chain[repair].at - chain[failure].at);
    assert!(chain[order].at - chain[report].at >= 20 * SimTime::TICKS_PER_HOUR);

    // Jedes Ereignis kennt sein Objekt, auch nach dem Ende des Auftrags.
    assert!(history.maintenance.iter().all(|e| e.object.is_some()));

    // Tage und Einheiten sind Ausschnitte derselben Liste.
    let days: Vec<ChainRow> = (0..3)
        .flat_map(|d| chain_rows(&sim, &registry, &history, Some(&flat), d..d + 1))
        .collect();
    assert_eq!(days, chain);
    let mut all = chain_rows(&sim, &registry, &history, None, 0..3);
    assert!(all.is_sorted_by_key(|r| r.at));
    all.retain(|r| r.unit.as_ref() == Some(&flat));
    assert_eq!(all, chain);
}

/// Ein stornierter Auftrag behält sein Objekt, und wo niemand repariert hat,
/// behauptet die Kette keine Reparatur.
#[test]
fn cancelled_job_keeps_its_object() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    // Der Auftrag ist vergeben, die Schicht hat noch nicht begonnen.
    history.advance(&mut sim, SimTime::at(1, 7, 0));
    let radiator = object_id("mini", "c_flat_1_radiator");
    assert!(sim.craft_jobs().for_object(radiator).is_some());
    assert!(sim.set_object_flag(radiator, "broken", false));
    history.advance(&mut sim, SimTime::at(1, 12, 0));

    let flat = unit("mini/c_flat_1");
    let chain = chain_rows(&sim, &registry, &history, Some(&flat), 0..2);
    let last_order = chain.iter().rfind(|r| r.kind == ChainKind::Order).unwrap();
    assert_eq!(last_order.text, "Auftrag 0 storniert (ohne Kosten)");
    assert!(chain.iter().all(|r| r.kind != ChainKind::Repair));
    assert!(chain.iter().any(|r| r.text == "wieder über 18 °C"));
    let defects = defect_rows(&sim, &registry);
    assert_eq!(defects[0].job.state, JobState::Fixed);
}

/// Ein aufgegebener Auftrag hat seinen Text, und ein Ereignis ohne Objekt
/// fehlt nur in der Kette einer einzelnen Einheit.
#[test]
fn events_without_object_stay_in_the_full_chain() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    let gave_up = |object| ObjectEvent {
        at: SimTime::at(0, 0, 0),
        object,
        kind: MaintenanceEventKind::GaveUp {
            job: JobId(3),
            attempts: 3,
        },
    };
    let radiator = object_id("mini", "c_flat_1_radiator");
    history.maintenance = vec![gave_up(Some(radiator)), gave_up(None)];
    let flat = unit("mini/c_flat_1");
    let row = |unit: Option<UnitRef>, object: &str| ChainRow {
        at: SimTime::at(0, 0, 0),
        unit,
        kind: ChainKind::Order,
        text: format!("Betrieb gibt den Auftrag für {object} auf"),
    };
    let unknown = row(None, "unbekanntes Objekt");
    let known = row(Some(flat.clone()), "Heizkörper (c_flat_1_radiator)");
    let chain = |unit| chain_rows(&sim, &registry, &history, unit, 0..1);
    assert_eq!(chain(None), [unknown, known.clone()]);
    assert_eq!(chain(Some(&flat)), [known]);
}

/// Kurve eines Tages: Werte der Aufzeichnung mit ihrer Stufe, feste Achse, und
/// der nächste Messpunkt zum Ablesen.
#[test]
fn temp_chart_follows_the_record() {
    let (registry, mut sim) = broken_heating(1, None);
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 6, 0));
    let rows = unit_rows(&sim, &registry);
    let flat = row(&rows, "mini/c_flat_1");
    let coldest = coldest_room(flat).unwrap();
    assert_eq!(Some(coldest.temp), flat.coldest);
    let room = coldest.place;

    let first = temp_chart(&sim, &history, room, true, 0);
    assert_eq!(first.points.len(), 24 * 60 / SAMPLE_MINUTES as usize + 1);
    assert_eq!((first.cold, first.cool), (16.0, 18.0));
    assert_eq!(first.range, (0.0, 25.0));
    let series: Vec<(f32, f32)> = first.points.iter().map(|p| (p.minute, p.temp)).collect();
    assert_eq!(series, temperature_series(&history, room, 0));
    let outside: Vec<(f32, f32)> = first.points.iter().map(|p| (p.minute, p.outside)).collect();
    assert_eq!(outside, outside_series(&history, 0));
    assert_eq!(first.points[0].level, TempLevel::Warm);
    assert_eq!(first.points.last().unwrap().level, TempLevel::Cold);

    // Der laufende Tag endet jetzt; daneben ist nichts abzulesen.
    let second = temp_chart(&sim, &history, room, true, 1);
    assert_eq!(second.nearest(123.0).unwrap().minute, 120.0);
    assert_eq!(second.nearest(369.0).unwrap().minute, 360.0);
    assert_eq!(second.nearest(371.0), None);
    let empty = temp_chart(&sim, &history, room, true, 5);
    assert!(empty.points.is_empty() && empty.nearest(0.0).is_none());

    let unheated = temp_chart(&sim, &history, room, false, 0);
    let mut levels = unheated.points.iter().map(|p| p.level);
    assert!(levels.all(|l| l == TempLevel::Unheated));

    // Frost und Hitze erweitern die Achse.
    history.climate.outside[3] = -7.5;
    history.climate.outside[4] = 31.0;
    let wide = temp_chart(&sim, &history, room, true, 0);
    assert_eq!(wide.range, (-10.0, 35.0));
}

#[test]
fn age_as_text() {
    let minutes = |m: u64| age_text(m * SimTime::TICKS_PER_MINUTE);
    assert_eq!(minutes(0), "0 min");
    assert_eq!(minutes(59), "59 min");
    assert_eq!(minutes(65), "1 h 05 min");
    assert_eq!(minutes(24 * 60), "1 T 00 h");
    assert_eq!(minutes(4 * 24 * 60 + 12 * 60 + 59), "4 T 12 h");
}

/// Wer nach seiner Meldung wegzieht, bleibt in Mängeltabelle und Kette mit
/// Namen stehen. Name, Wohnung und Wegzug stehen in der Aufzeichnung.
#[test]
fn departed_reporter_keeps_the_name() {
    let (registry, mut sim) = broken_heating(1, Some("nie"));
    let mut history = History::start(&mut sim);
    history.advance(&mut sim, SimTime::at(1, 12, 0));
    let flat = unit("mini/c_flat_1");
    let lines = |sim: &SimWorld, history: &History| {
        let defects = defect_rows_named(sim, &registry, &|id| known_name(sim, history, id));
        let defect = defects.into_iter().find(|d| d.unit == flat).unwrap();
        let mut chain = chain_rows(sim, &registry, history, Some(&flat), 0..1);
        chain.retain(|r| r.kind == ChainKind::Report);
        (defect.report.unwrap().reporter, chain)
    };
    let before = lines(&sim, &history);
    let reporter = {
        let defects = &sim.defects().open;
        let defect = defects.values().find(|d| d.unit.is_some()).unwrap();
        defect.report.as_ref().unwrap().reporter
    };
    let home = history.agents[&reporter].home.clone().unwrap();
    assert_eq!(UnitRef::Unit(home.unit.clone()), flat);
    assert_eq!(home.household, city_sim::household_id("mini", "c_flat_1"));
    assert_eq!(history.agents[&reporter].left, None);

    assert!(sim.despawn_agent(reporter));
    history.advance(&mut sim, SimTime::at(1, 13, 0));
    assert_eq!(lines(&sim, &history), before);
    assert_eq!(before.0, history.agents[&reporter].name);
    assert_eq!(history.agents[&reporter].home, Some(home));
    // Ohne geordneten Auszug zählt der erste Abschnitt danach.
    let left = history.agents[&reporter].left;
    assert_eq!(left, Some(SimTime::at(1, 12, 10)));
    let unnamed = defect_rows(&sim, &registry);
    let unnamed = unnamed.iter().find(|d| d.unit == flat).unwrap();
    let id = &unnamed.report.as_ref().unwrap().reporter;
    assert_eq!(*id, reporter.to_string());
}
