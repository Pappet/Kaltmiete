use super::*;
use crate::ai::KnownPlaces;
use crate::components::Needs;
use crate::needs::NeedModifiers;
use crate::objects::InteractionContext;
use crate::population::object_id;
use crate::test_support::{place, registry, set_needs};
use crate::world::SimWorld;
use city_core::AgentId;

/// Mini-Viertel bevölkert (Seed `seed`).
fn populated(seed: u64) -> (Registry, SimWorld) {
    let reg = registry();
    let mut sim = SimWorld::new(seed, &reg);
    sim.populate_district(&reg, "mini").unwrap();
    (reg, sim)
}

/// Test-Hilfe: setzt ein Flag am Objekt `key` des Mini-Viertels (z. B. die
/// Heizung auf `broken`), wie es später Verschleiß (2.8) tut.
fn set_object_flag(sim: &mut SimWorld, key: &str, flag: &str, value: bool) {
    assert!(
        sim.set_object_flag(object_id("mini", key), flag, value),
        "{key}"
    );
}

/// Mittlere Temperatur einer Wohnung des Mini-Viertels.
fn flat_temp(sim: &SimWorld, unit: &str) -> f32 {
    sim.room_climate()
        .apartment_temperature(&format!("mini/{unit}"))
        .unwrap_or_else(|| panic!("Wohnung {unit} fehlt"))
}

fn curve() -> Vec<f32> {
    registry().balance.climate.outside_curve
}

// ---------------------------------------------------------------------------
// Außentemperatur
// ---------------------------------------------------------------------------

/// Abnahme: Die Außentemperatur zu jeder Uhrzeit entspricht der Kurve aus
/// `balance.ron`, unabhängig vom Spieltag (Jahreszeit wird nicht gelesen).
#[test]
fn outside_temperature_follows_the_curve_on_every_day() {
    let curve = curve();
    assert_eq!(curve.len(), city_content::HOURS_PER_DAY);
    for day in [0, 1, 6, 13, 14, 27, 55, 400] {
        for hour in 0..24 {
            // Volle Stunde: genau der Stützpunkt.
            assert_eq!(
                outside_temperature(&curve, SimTime::at(day, hour, 0)),
                curve[hour as usize],
                "Tag {day}, {hour:02}:00"
            );
            // Halbe Stunde: Mitte zum nächsten Stützpunkt (nach 23 Uhr 0 Uhr).
            let next = curve[(hour as usize + 1) % 24];
            let half = outside_temperature(&curve, SimTime::at(day, hour, 30));
            assert!(
                (half - (curve[hour as usize] + next) / 2.0).abs() < 1e-5,
                "Tag {day}, {hour:02}:30: {half}"
            );
        }
        // Jeder Tick des Tages gleicht dem von Tag 0.
        for tick in (0..SimTime::TICKS_PER_DAY).step_by(37) {
            assert_eq!(
                outside_temperature(&curve, SimTime(day * SimTime::TICKS_PER_DAY + tick)),
                outside_temperature(&curve, SimTime(tick)),
            );
        }
    }
}

/// Die Simulation übernimmt die Kurve: Außentemperatur und Außenzonen.
#[test]
fn world_uses_the_curve_outdoors() {
    let (_, mut sim) = populated(1);
    let curve = curve();
    sim.run_until(SimTime::at(2, 13, 0) + 1, true);
    assert_eq!(sim.room_climate().outside(), curve[13]);
    let sidewalk = place(&sim, "sidewalk_a");
    let work = place(&sim, "outside_work");
    assert_eq!(sim.room_climate().temperature(sidewalk), Some(curve[13]));
    assert_eq!(sim.room_climate().temperature(work), Some(curve[13]));
    assert!(!sim.room_climate().place(sidewalk).unwrap().indoor);
}

// ---------------------------------------------------------------------------
// Raumklima: Heizung, Auskühlung, Wärmeverlust
// ---------------------------------------------------------------------------

#[test]
fn heater_runs_only_when_on_and_not_broken() {
    let reg = registry();
    let mut state = ObjectState::from_type(&reg.objects["radiator"]);
    assert_eq!(heating_target(&state), Some(21.0));
    state.set_flag("broken", true);
    assert_eq!(heating_target(&state), None);
    state.set_flag("broken", false);
    state.set_flag("on", false);
    assert_eq!(heating_target(&state), None);
}

/// Abnahme: Mit laufender Heizung nähert sich der Raum der Solltemperatur.
#[test]
fn heated_room_approaches_the_target() {
    // Rechenregel: monoton, ohne Überschwingen.
    let mut t = 12.0;
    for _ in 0..48 {
        let next = approach(t, 21.0, 1.0);
        assert!(next > t && next < 21.0, "{t} → {next}");
        t = next;
    }
    assert!(t > 20.0, "{t}");

    // In der Welt: eine ausgekühlte Wohnung heizt in gut zwei Stunden auf.
    let (_, mut sim) = populated(1);
    let rooms = sim.room_climate().apartments()["mini/b_flat_1"].clone();
    for &room in &rooms {
        let mut c = *sim.room_climate().place(room).unwrap();
        c.temp = 12.0;
        sim.world_mut()
            .resource_mut::<RoomClimate>()
            .set_temperature(room, c);
    }
    sim.run_until(SimTime::at(0, 3, 0), true);
    let t = flat_temp(&sim, "b_flat_1");
    assert!((19.5..21.0).contains(&t), "nach 3 h: {t}");
}

/// Abnahme: Mit `broken` oder ausgeschalteter Heizung nähert sich der Raum
/// der Außentemperatur; die beheizte Nachbarwohnung bleibt warm.
#[test]
fn broken_or_switched_off_heater_lets_the_room_approach_outside() {
    let (_, mut sim) = populated(1);
    sim.run_until(SimTime::at(0, 12, 0), true);
    set_object_flag(&mut sim, "b_flat_1_radiator", "broken", true);
    set_object_flag(&mut sim, "b_flat_3_radiator", "on", false);
    let start = flat_temp(&sim, "b_flat_1");
    let mut last = (start, flat_temp(&sim, "b_flat_3"));
    for hour in 13..=36 {
        sim.run_until(SimTime::at(0, hour, 0), true);
        let now = (flat_temp(&sim, "b_flat_1"), flat_temp(&sim, "b_flat_3"));
        let outside = sim.room_climate().outside();
        assert!(
            now.0 < last.0 && now.1 < last.1,
            "{hour} Uhr: {last:?} → {now:?}"
        );
        assert!(now.0 > outside && now.1 > outside, "{now:?} über {outside}");
        // Kaputt und ausgeschaltet verhalten sich gleich.
        assert!((now.0 - now.1).abs() < 1e-4, "{now:?}");
        last = now;
    }
    assert!(last.0 < 13.0, "nach 24 h ohne Heizung: {}", last.0);
    let heated = flat_temp(&sim, "b_flat_2");
    assert!((heated - 21.0).abs() < 0.01, "beheizt: {heated}");
}

/// Abnahme: Ein Raum mit höherem Wärmeverlust kühlt schneller aus (Haus C
/// dämmt schlechter als Haus B).
#[test]
fn higher_heat_loss_cools_faster() {
    let (mut fast, mut slow) = (20.0, 20.0);
    for _ in 0..108 {
        fast = approach(fast, 3.0, 0.08);
        slow = approach(slow, 3.0, 0.055);
        assert!(fast < slow);
    }

    let (_, mut sim) = populated(1);
    let c = sim.room_climate();
    let loss = |key: &str| c.place(place(&sim, key)).unwrap().heat_loss_per_hour;
    assert_eq!(loss("c_flat_1_living"), 0.08);
    assert_eq!(loss("b_flat_1_living"), 0.055);
    sim.run_until(SimTime::at(0, 20, 0), true);
    set_object_flag(&mut sim, "b_flat_1_radiator", "broken", true);
    set_object_flag(&mut sim, "c_flat_1_radiator", "broken", true);
    assert!((flat_temp(&sim, "b_flat_1") - flat_temp(&sim, "c_flat_1")).abs() < 1e-4);
    sim.run_until(SimTime::at(1, 6, 0), true);
    let (b, c) = (flat_temp(&sim, "b_flat_1"), flat_temp(&sim, "c_flat_1"));
    assert!(
        c + 1.5 < b,
        "Haus C {c} muss deutlich kälter sein als Haus B {b}"
    );
}

/// Wärmeverlust: Der Wert des Raums gilt vor dem des Gebäudes, der des
/// Gebäudes vor dem Standardwert aus `balance.ron`.
#[test]
fn room_heat_loss_overrides_the_building_value() {
    let district = crate::test_support::DISTRICT
        .replacen(
            "floors: 1,",
            "floors: 1,\n            heat_loss_per_hour: Some(0.08),",
            1,
        )
        .replacen(
            "capacity: 1,",
            "capacity: 1,\n                            heat_loss_per_hour: Some(0.02),",
            1,
        );
    assert_ne!(district, crate::test_support::DISTRICT);
    let mut reg = city_content::Registry::load_dir(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"),
    )
    .unwrap();
    reg.load_district_str(&district).unwrap();
    let mut sim = SimWorld::new(1, &reg);
    init_district(sim.world_mut(), &reg, "ai_test");
    let loss = |key: &str| {
        sim.room_climate()
            .place(place(&sim, key))
            .unwrap()
            .heat_loss_per_hour
    };
    assert_eq!(loss("apt_1_bath"), 0.02, "Raumwert");
    assert_eq!(loss("apt_1_living"), 0.08, "Gebäudewert");
    assert_eq!(loss("bakery_floor"), 0.08, "Gebäudewert");

    // Ohne Angaben: Standardwert.
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    init_district(sim.world_mut(), &reg, "ai_test");
    assert_eq!(
        sim.room_climate()
            .place(place(&sim, "apt_1_bath"))
            .unwrap()
            .heat_loss_per_hour,
        reg.balance.climate.heat_loss_per_hour
    );
}

/// Mehrere laufende Heizquellen in einer Einheit: Es gilt die mit der
/// kleinsten `ObjectId`, unabhängig von Erzeugungsreihenfolge und Raum.
#[test]
fn smallest_object_id_wins_among_heaters_of_a_unit() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    init_district(sim.world_mut(), &reg, "ai_test");
    let living = place(&sim, "apt_1_living");
    let bath = place(&sim, "apt_1_bath");
    let set_target = |sim: &mut SimWorld, entity: Entity, target: f32| {
        sim.world_mut()
            .get_mut::<ObjectState>(entity)
            .unwrap()
            .values
            .insert("target_temp".into(), StateValue::Float(target));
    };
    // Die größere ID zuerst erzeugen, damit die Reihenfolge nicht zählt.
    let warm = sim.spawn_object(ObjectId(7), "radiator", living).unwrap();
    let cool = sim.spawn_object(ObjectId(3), "radiator", bath).unwrap();
    set_target(&mut sim, warm, 26.0);
    set_target(&mut sim, cool, 12.0);
    sim.run_until(SimTime::at(0, 12, 0), true);
    for room in [living, bath] {
        let t = sim.room_climate().temperature(room).unwrap();
        assert!((12.0..13.0).contains(&t), "Ziel von ObjectId 3: {t}");
    }

    // Fällt die kleinere aus, übernimmt die nächste.
    assert!(sim.set_object_flag(ObjectId(3), "broken", true));
    sim.run_until(SimTime::at(1, 0, 0), true);
    for room in [living, bath] {
        let t = sim.room_climate().temperature(room).unwrap();
        assert!((25.0..=26.0).contains(&t), "Ziel von ObjectId 7: {t}");
    }
}

/// Abnahme „Auskühlung über Nacht“: Heizung um 22:00 kaputt, am Morgen unter
/// 16 °C, mit den Startwerten aus `balance.ron` etwa 20 → 14 °C (Projektplan,
/// Durchspiel „Heizungsausfall“).
#[test]
fn flat_cools_below_16_overnight() {
    let (_, mut sim) = populated(1);
    sim.run_until(SimTime::at(0, 22, 0), true);
    let evening = flat_temp(&sim, "b_flat_1");
    assert!((20.0..=21.0).contains(&evening), "um 22:00: {evening}");
    set_object_flag(&mut sim, "b_flat_1_radiator", "broken", true);
    sim.run_until(SimTime::at(1, 7, 0), true);
    let morning = flat_temp(&sim, "b_flat_1");
    assert!(morning < 16.0, "um 07:00: {morning}");
    assert!(
        (13.0..15.0).contains(&morning),
        "um 07:00 etwa 14 °C: {morning}"
    );
    for &room in &sim.room_climate().apartments()["mini/b_flat_1"] {
        assert!(sim.room_climate().temperature(room).unwrap() < 16.0);
    }
    // Die Nachbarn heizen weiter.
    assert!(flat_temp(&sim, "b_flat_2") > 20.9);
}

// ---------------------------------------------------------------------------
// Wirkung auf Agenten
// ---------------------------------------------------------------------------

/// Agent ohne Rolle an `at`; Bedürfnisse auf 90, Komfort auf 70.
fn idle_agent(sim: &mut SimWorld, id: u32, at: PlaceId) -> Entity {
    let agent = sim.spawn_agent(AgentId(id));
    set_needs(sim, agent, &[("comfort", 70.0)]);
    sim.place_agent(agent, at, KnownPlaces::default());
    agent
}

/// Raum mit fester Temperatur (Wärmeverlust 0, keine Heizung).
fn fixed_room(sim: &mut SimWorld, key: &str, temp: f32) -> PlaceId {
    let p = place(sim, key);
    sim.world_mut()
        .resource_mut::<RoomClimate>()
        .set_temperature(
            p,
            PlaceClimate {
                indoor: true,
                heat_loss_per_hour: 0.0,
                temp,
            },
        );
    p
}

fn comfort_now(sim: &SimWorld, agent: Entity) -> f32 {
    sim.needs_now(agent).unwrap().values["comfort"]
}

/// Abnahme: Im kalten Raum sinkt der Komfort eines Agenten. Wechselt er in
/// einen warmen Raum, ändert sich die Rate ab diesem Tick, und `needs_at`
/// bleibt exakt.
#[test]
fn cold_room_lowers_comfort_and_a_warm_room_stops_it_from_that_tick() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    let cold = fixed_room(&mut sim, "apt_1_living", 10.0);
    let warm = fixed_room(&mut sim, "apt_1_bath", 21.0);
    let cool = fixed_room(&mut sim, "bakery_floor", 17.0);
    let agent = idle_agent(&mut sim, 1, cold);
    let decay = reg.balance.climate.comfort.cold_decay_per_hour;
    assert!(decay > 0.0);

    // Zwei Stunden im kalten Raum: Komfort sinkt mit der Kälte-Rate.
    sim.run_until(SimTime::at(0, 2, 0), true);
    let c = comfort_now(&sim, agent);
    assert!((c - (70.0 - 2.0 * decay)).abs() < 1e-3, "{c}");

    // Wechsel mitten zwischen zwei Takten: ab diesem Tick gilt die neue Rate.
    let switch = SimTime::at(0, 2, 0) + 7;
    sim.run_until(switch, true);
    sim.place_agent(agent, warm, KnownPlaces::default());
    let needs = sim.world().get::<Needs>(agent).unwrap().clone();
    assert_eq!(needs.updated_at, switch, "bis zum Wechsel fortgeschrieben");
    let hours = switch.ticks() as f64 / SimTime::TICKS_PER_HOUR as f64;
    let expected = (70.0 - hours * f64::from(decay)) as f32;
    assert!((needs.values["comfort"] - expected).abs() < 1e-3);
    assert!(
        sim.world()
            .get::<NeedModifiers>(agent)
            .unwrap()
            .0
            .is_empty()
    );

    // Im warmen Raum bleibt der Komfort exakt stehen, die übrigen Bedürfnisse
    // sinken weiter mit ihrer Grundrate.
    sim.run_until(SimTime::at(0, 5, 0) + 3, false);
    let later = sim.needs_now(agent).unwrap();
    assert_eq!(later.values["comfort"], needs.values["comfort"]);
    let thirst_drop = needs.values["thirst"] - later.values["thirst"];
    let elapsed = (sim.now() - switch) as f32 / SimTime::TICKS_PER_HOUR as f32;
    assert!((thirst_drop - 10.0 * elapsed).abs() < 1e-3, "{thirst_drop}");

    // Kühl (unter 18 °C): leichter Abbau.
    sim.place_agent(agent, cool, KnownPlaces::default());
    let at = sim.now();
    let base = comfort_now(&sim, agent);
    sim.run_until(at + SimTime::TICKS_PER_HOUR, true);
    let light = reg.balance.climate.comfort.cool_decay_per_hour;
    assert!(light > 0.0 && light < decay);
    assert!((base - comfort_now(&sim, agent) - light).abs() < 1e-3);
}

/// Kälte-Exposition: je 5-Minuten-Takt in Innenräumen; Wachzeit nur wach.
#[test]
fn exposure_counts_cold_and_awake_cool_time() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    let cold = fixed_room(&mut sim, "apt_1_living", 10.0);
    let cool = fixed_room(&mut sim, "apt_1_bath", 17.0);
    let awake_cold = idle_agent(&mut sim, 1, cold);
    let awake_cool = idle_agent(&mut sim, 2, cool);
    sim.run_until(SimTime::at(0, 2, 0), true);
    let two_hours = 2 * SimTime::TICKS_PER_HOUR;
    let exposure = |e| *sim.world().get::<ClimateExposure>(e).unwrap();
    assert_eq!(
        exposure(awake_cold),
        ClimateExposure {
            cold_ticks: two_hours,
            cool_awake_ticks: two_hours
        }
    );
    assert_eq!(
        exposure(awake_cool),
        ClimateExposure {
            cold_ticks: 0,
            cool_awake_ticks: two_hours
        }
    );
}

/// Im Freien zählt keine Exposition, auch wenn es draußen unter 16 °C ist
/// (Kälte draußen ist ein eigener Auslöser in 2.11).
#[test]
fn exposure_ignores_the_outdoors() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    init_district(sim.world_mut(), &reg, "ai_test");
    let street = place(&sim, "street_main");
    let agent = idle_agent(&mut sim, 1, street);
    let cold_below = reg.balance.climate.comfort.cold_below;
    let mut t = SimTime::at(0, 0, 0);
    while t < SimTime::at(0, 2, 0) {
        t = t + SimTime::NEEDS_PERIOD + 1;
        sim.run_until(t, true);
        assert_eq!(sim.world().get::<Location>(agent).unwrap().place, street);
        let c = *sim.room_climate().place(street).unwrap();
        assert!(!c.indoor && c.temp < cold_below, "{c:?}");
    }
    assert_eq!(
        sim.world()
            .get::<ClimateExposure>(agent)
            .copied()
            .unwrap_or_default(),
        ClimateExposure::default()
    );
}

/// Weckreiz nach einer Ratenänderung: Schläft ein Agent mit einer
/// Weckschwelle für Komfort und wird sein Raum kalt, endet der Schlaf, bevor
/// der Komfort darunter fiele. Im Schlaf zählt nur die Kälte, nicht die
/// Wachzeit.
#[test]
fn rate_change_recomputes_the_wake_time_of_a_running_interaction() {
    let mut reg = registry();
    reg.interactions
        .get_mut("bed.sleep")
        .unwrap()
        .wake_below
        .insert("comfort".into(), 50.0);
    let mut sim = SimWorld::new(1, &reg);
    let room = fixed_room(&mut sim, "apt_1_living", 21.0);
    let bed = sim
        .spawn_object(city_core::ObjectId(1), "bed", room)
        .unwrap();
    let agent = idle_agent(&mut sim, 1, room);
    set_needs(&mut sim, agent, &[("comfort", 60.0)]);
    let planned = sim
        .start_interaction_with_duration(
            agent,
            bed,
            "bed.sleep",
            InteractionContext::npc(true, false),
            Some(8 * SimTime::TICKS_PER_HOUR),
        )
        .unwrap();
    assert_eq!(planned, SimTime::at(0, 8, 0), "warm: kein Weckreiz");

    // Ab 01:00 ist der Raum kalt.
    sim.run_until(SimTime::at(0, 1, 0), true);
    fixed_room(&mut sim, "apt_1_living", 10.0);
    sim.run_until(SimTime::at(0, 1, 0) + 1, true);
    let decay = reg.balance.climate.comfort.cold_decay_per_hour;
    let expected = SimTime::at(0, 1, 0).ticks()
        + (10.0 / f64::from(decay) * SimTime::TICKS_PER_HOUR as f64) as u64;
    let ends_at = sim.world().get::<ActiveInteraction>(agent).unwrap().ends_at;
    assert!(
        ends_at.ticks().abs_diff(expected) <= 1,
        "{ends_at:?} statt etwa {expected}"
    );
    // Bis dahin schläft er: Kälte zählt, Wachzeit nicht.
    sim.run_until(ends_at, true);
    assert!(sim.world().get::<ActiveInteraction>(agent).is_some());
    let exposure = *sim.world().get::<ClimateExposure>(agent).unwrap();
    assert!(exposure.cold_ticks > 0);
    assert_eq!(exposure.cool_awake_ticks, 0, "im Schlaf keine Wachzeit");
    // Dann endet der Schlaf tatsächlich.
    sim.run_until(ends_at + 2, true);
    assert!(sim.world().get::<ActiveInteraction>(agent).is_none());
}

/// Im bevölkerten Viertel passt der Komfort-Modifikator jedes Bewohners zu
/// jedem Zeitpunkt zur Temperatur seines Orts, auch mitten zwischen zwei
/// Takten (Ortswechsel unterwegs). Bewohner der kalten Wohnung verlieren
/// Komfort, draußen gilt kein Modifikator.
#[test]
fn residents_modifiers_follow_their_room() {
    let (reg, mut sim) = populated(2);
    sim.run_until(SimTime::at(0, 21, 0), true);
    set_object_flag(&mut sim, "b_flat_1_radiator", "broken", true);
    let rules = reg.balance.climate.clone();
    let mut cold_seen = 0;
    let mut checkpoint = SimTime::at(0, 21, 0);
    while checkpoint < SimTime::at(1, 12, 0) {
        checkpoint = checkpoint + 7 * SimTime::TICKS_PER_MINUTE + 13;
        sim.run_until(checkpoint, true);
        let world = sim.world();
        for &entity in world.resource::<AgentIndex>().0.values() {
            let Some(loc) = world.get::<Location>(entity) else {
                continue;
            };
            let place = sim.room_climate().place(loc.place).unwrap();
            let expected = if place.indoor {
                comfort_extra_decay(&rules, place.temp)
            } else {
                0.0
            };
            let actual = world
                .get::<NeedModifiers>(entity)
                .and_then(|m| m.0.get(&ModifierSource::RoomClimate))
                .and_then(|m| m.get(COMFORT_NEED))
                .map_or(0.0, |m| m.extra_per_hour);
            assert_eq!(actual, expected, "{checkpoint}: Ort {:?}", loc.place);
            if place.indoor && place.temp < rules.comfort.cold_below {
                cold_seen += 1;
            }
        }
    }
    assert!(cold_seen > 0, "niemand war in einem kalten Raum");
}

// ---------------------------------------------------------------------------
// Determinismus
// ---------------------------------------------------------------------------

/// Abnahme Hash-Test: Raumtemperaturen, Modifikatoren und Expositionszähler
/// gehen in den Hash.
#[test]
fn climate_state_is_hashed() {
    let (_, mut sim) = populated(1);
    sim.run_until(SimTime::at(0, 1, 0) + 5, true);
    let base = sim.state_hash();
    let room = place(&sim, "b_flat_1_living");
    let agent = *sim
        .world()
        .resource::<AgentIndex>()
        .0
        .values()
        .next()
        .unwrap();

    let original = *sim.room_climate().place(room).unwrap();
    let mut warmer = original;
    warmer.temp += 0.5;
    sim.world_mut()
        .resource_mut::<RoomClimate>()
        .set_temperature(room, warmer);
    assert_ne!(sim.state_hash(), base, "Raumtemperatur");
    sim.world_mut()
        .resource_mut::<RoomClimate>()
        .set_temperature(room, original);
    assert_eq!(sim.state_hash(), base);

    let mods = sim.world().get::<NeedModifiers>(agent).cloned();
    let mut changed = mods.clone().unwrap_or_default();
    changed.0.insert(
        ModifierSource::RoomClimate,
        BTreeMap::from([(COMFORT_NEED.to_owned(), RateModifier::extra(1.0))]),
    );
    sim.world_mut().entity_mut(agent).insert(changed);
    assert_ne!(sim.state_hash(), base, "Modifikator");
    sim.world_mut()
        .entity_mut(agent)
        .insert(mods.unwrap_or_default());
    assert_eq!(sim.state_hash(), base);

    let exposure = sim
        .world()
        .get::<ClimateExposure>(agent)
        .copied()
        .unwrap_or_default();
    sim.world_mut().entity_mut(agent).insert(ClimateExposure {
        cold_ticks: exposure.cold_ticks + SimTime::NEEDS_PERIOD,
        ..exposure
    });
    assert_ne!(sim.state_hash(), base, "Exposition");
}

/// Abnahme: Ein Lauf mit Ereignissprung über 3 Tage entspricht dem Lauf
/// ohne, mit einer Heizung, die zwischen zwei Takten ausfällt.
#[test]
fn fast_path_matches_full_run_with_a_broken_heater_over_three_days() {
    let breakdown = SimTime::at(0, 21, 3) + 7;
    assert!(!breakdown.is_aligned(SimTime::NEEDS_PERIOD));
    let run = |fast: bool| {
        let (_, mut sim) = populated(3);
        sim.run_until(breakdown, fast);
        set_object_flag(&mut sim, "a_flat_1_radiator", "broken", true);
        let mut hashes = Vec::new();
        for target in [
            SimTime::at(0, 23, 17) + 3,
            SimTime::at(1, 0, 0),
            SimTime::at(1, 7, 2) + 1,
            SimTime::at(2, 0, 0),
            SimTime::at(3, 0, 0),
        ] {
            sim.run_until(target, fast);
            hashes.push(sim.state_hash());
        }
        (sim, hashes)
    };
    let (fast, fast_hashes) = run(true);
    let (full, full_hashes) = run(false);
    assert_eq!(fast_hashes, full_hashes);
    assert!(fast.schedule_runs() * 10 < full.schedule_runs());
    // Nicht leer: Die kalte Wohnung hat Bewohner Kälte ausgesetzt.
    let world = fast.world();
    let exposed = world
        .resource::<AgentIndex>()
        .0
        .values()
        .filter(|&&e| {
            world
                .get::<ClimateExposure>(e)
                .is_some_and(|x| x.cold_ticks > 0)
        })
        .count();
    assert!(exposed > 0);
}
