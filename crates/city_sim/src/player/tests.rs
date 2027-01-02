use super::*;
use crate::ai::{DecisionLog, PlaceIndex};
use crate::climate::{ClimateExposure, PlaceClimate};
use crate::components::Needs;
use crate::day_plan::Role;
use crate::economy::{BookingPurpose, Bookings, CITY_OWNER, Party};
use crate::execution::CurrentTask;
use crate::goods::{ItemLocation, Items};
use crate::household::HouseholdChores;
use crate::maintenance::{Defects, UnitIndex, units_with_reporter};
use crate::needs::NeedModifiers;
use crate::population::{contract_id, object_id};
use crate::rent::{ContractStatus, EndCause};
use crate::scheduler::WakeStats;
use crate::status::StatusEffects;
use city_content::{ObjectOverride, StartDunning};
use city_core::{FlowCategory, Intent, Money, SimTime, Vec3};
use std::collections::BTreeMap;

pub(crate) const START: PlayerStartDef = PlayerStartDef {
    balance: None,
    pantry: None,
    autopilot: false,
    needs: BTreeMap::new(),
    status: BTreeMap::new(),
    arrears: None,
    dunning: None,
    place: None,
    till: None,
    job: None,
    house: None,
    no_benefit: false,
    door: None,
    no_openings: false,
    no_foraging: false,
};

pub(crate) fn registry() -> Registry {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    Registry::load_dir(dir).unwrap()
}

/// Mit neuer Einrichtung in Haus C, das sonst abgenutzt startet (Notiz 0106): für Tests, in denen
/// nur der eine Mangel zählt, den sie selbst setzen.
pub(crate) fn registry_with_new_house() -> Registry {
    let mut registry = registry();
    let mut scenario = city_content::ScenarioDef::ad_hoc("mini", 1, 1);
    let placed = registry.district_layout("mini").unwrap().placed_objects();
    for object in placed.iter().filter(|o| o.key.starts_with("c_flat_")) {
        let new = city_content::ObjectOverride {
            condition: object.condition.map(|_| 100),
            ..Default::default()
        };
        scenario.objects.insert(object.key.clone(), new);
    }
    scenario.apply(&mut registry).unwrap();
    registry
}

fn mini(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

pub(super) fn with_player(registry: &Registry, start: &PlayerStartDef) -> (SimWorld, Entity) {
    let mut sim = mini(registry);
    let id = sim.spawn_player(registry, "mini", start).unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    (sim, entity)
}

fn place(sim: &SimWorld, key: &str) -> PlaceId {
    sim.world().resource::<PlaceIndex>().place_id(key).unwrap()
}

/// Pose in Augenhöhe in der Mitte des Orts `key`, jetzt.
pub(crate) fn stand_in(sim: &mut SimWorld, key: &str) {
    let at = place(sim, key);
    let meta = sim.world().resource::<PlaceIndex>().meta(at).unwrap();
    let (x, z) = meta.rect.unwrap().center_meters();
    let y = f32::from(meta.floor) * FLOOR_HEIGHT_METERS as f32 + 1.65;
    pose(sim, Vec3::new(x as f32, y, z as f32));
}

pub(super) fn pose(sim: &mut SimWorld, position: Vec3) {
    let intent = Intent::PlayerPose {
        position,
        yaw: 0.0,
        pitch: 0.0,
    };
    sim.push_intent(sim.now(), intent).unwrap();
}

fn pantry(sim: &SimWorld) -> u32 {
    let fridge = object_id("mini", "a_flat_2_fridge");
    let items = sim.world().resource::<Items>();
    let account = household(sim).map(AccountId::Household);
    let own = |(_, i): &(_, &crate::goods::Item)| {
        i.owner == account && i.location == ItemLocation::InObject { object: fridge }
    };
    items
        .in_object(fridge)
        .filter(own)
        .map(|(_, i)| i.qty)
        .sum()
}

fn household(sim: &SimWorld) -> Option<HouseholdId> {
    sim.player_household()
}

/// Startausstattung aus `balance.ron`, sonst alles wie bei jedem Bewohner.
#[test]
fn spieler_beginnt_in_der_bruchbude() {
    let reg = registry();
    let (sim, entity) = with_player(&reg, &START);
    let world = sim.world();
    assert_eq!(
        world.get::<Location>(entity).unwrap().place,
        place(&sim, "a_flat_2_room")
    );
    assert!(world.get::<PlayerControlled>(entity).is_some());
    assert!(world.get::<Role>(entity).is_none());
    let needs = &world.get::<Needs>(entity).unwrap().values;
    let start: Vec<_> = reg
        .needs
        .values()
        .map(|n| (n.id.clone(), n.start))
        .collect();
    assert_eq!(needs.clone().into_iter().collect::<Vec<_>>(), start);

    let hh = &world.resource::<Households>().0[&household(&sim).unwrap()];
    assert_eq!((hh.unit.as_str(), hh.members.len()), ("a_flat_2", 1));
    let account = AccountId::Household(hh.id);
    let ledger = world.resource::<Ledger>();
    assert_eq!(ledger.balance(&account), Some(Money::from_euros(250)));
    assert!(!ledger.get(&account).unwrap().overdraft);
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
    assert_eq!(
        world.get::<Personality>(entity),
        Some(&Personality::default())
    );
    // Ortswissen wie bei den Nachbarn im Haus.
    let known = world.get::<KnownPlaces>(entity).unwrap();
    assert_eq!(known.home, hh.home);
    // Der Vertrag: aus dem Content gerechnet und die Zahlen aus Issue #163.
    let contract = sim.contracts().of_tenant(hh.id).unwrap();
    let terms = rent::contract_terms(&reg, "mini", "a_flat_2").unwrap();
    assert_eq!(contract.id, contract_id("mini", "a_flat_2"));
    assert_eq!(contract.landlord, terms.landlord);
    let sums = [contract.cold_rent, contract.utilities, contract.deposit];
    assert_eq!(sums, [terms.cold_rent, terms.utilities, terms.deposit]);
    // 284 Zellen sind 71 m² zu 1,50 € und 0,25 €, Kaution zwei Kaltmieten.
    assert_eq!(sums, [10_650, 1_775, 21_300].map(Money));
    assert!(!contract.housing_benefit);
    assert_eq!(contract.status, ContractStatus::Active);
    assert_eq!(
        ledger.balance(&contract.deposit_account()),
        Some(contract.deposit)
    );
    let mut all = world.resource::<Households>().0.values();
    let neighbour = all.find(|h| h.unit == "a_flat_1").unwrap().members[0];
    let neighbour = world.resource::<AgentIndex>().0[&neighbour];
    let theirs = &world.get::<KnownPlaces>(neighbour).unwrap().permanent;
    assert!(!theirs.is_empty());
    assert_eq!(&known.permanent, theirs);
    assert_eq!(pantry(&sim), 3);

    let poor = PlayerStartDef {
        balance: Some(Money::ZERO),
        pantry: Some(0),
        ..PlayerStartDef::default()
    };
    let (sim, _) = with_player(&reg, &poor);
    let account = AccountId::Household(household(&sim).unwrap());
    assert_eq!(sim.ledger().balance(&account), Some(Money::ZERO));
    assert_eq!(pantry(&sim), 0);
}

/// Content mit dem zweiten Viertel `mini_x`, einer Kopie von `mini`. Das Haus der
/// Bruchbude gehört dort `owner`.
fn mini_x(owner: &str) -> Registry {
    let mut reg = registry();
    let mut def = reg.district("mini").unwrap().clone();
    def.id = "mini_x".into();
    let mut buildings = def.buildings.iter_mut();
    let house = buildings.find(|b| b.units.iter().any(|u| u.id == "a_flat_2"));
    house.unwrap().owner = owner.into();
    reg.insert_district(def).unwrap();
    reg
}

/// In einem Haus der Stadt wohnt er ohne Vertrag, wie jeder Bewohner.
#[test]
fn haus_der_stadt_ohne_vertrag() {
    let reg = mini_x(CITY_OWNER);
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini_x").unwrap();
    sim.spawn_player(&reg, "mini_x", &START).unwrap();
    let hh = household(&sim).unwrap();
    assert!(sim.contracts().of_tenant(hh).is_none());
}

/// Bei jedem Fehler bleibt die Welt, wie sie war.
#[test]
fn fehler_aendern_nichts() {
    let reg = registry();
    let mut empty = SimWorld::new(1, &reg);
    let before = empty.state_hash();
    for (district, error) in [
        ("mond", PlayerError::UnknownDistrict("mond".into())),
        ("mini", PlayerError::NotPopulated("mini".into())),
    ] {
        assert_eq!(empty.spawn_player(&reg, district, &START), Err(error));
    }
    assert_eq!(empty.state_hash(), before);
    assert_eq!(empty.player(), None);

    // Seine Wohnung ist schon vermietet.
    let terms = rent::contract_terms(&reg, "mini", "a_flat_2").unwrap();
    let mut taken = mini(&reg);
    let mut contracts = taken.world_mut().resource_mut::<rent::Contracts>();
    let other = *contracts.active.keys().next().unwrap();
    contracts.by_unit.insert(terms.unit.clone(), other);
    // Der Vermieter hat kein Konto: Beim Bevölkern gehörte das Haus der Stadt.
    let mut ownerless = SimWorld::new(1, &mini_x(CITY_OWNER));
    ownerless
        .populate_district(&mini_x(CITY_OWNER), "mini_x")
        .unwrap();
    let private = mini_x("privat");
    for (mut sim, reg, district, text) in [
        (taken, &reg, "mini", "ist schon vermietet"),
        (ownerless, &private, "mini_x", "Vermieterkonto"),
    ] {
        let before = (sim.state_hash(), sim.ledger().clone());
        let agents = sim.world().entities().len();
        let Err(PlayerError::Contract(reason)) = sim.spawn_player(reg, district, &START) else {
            panic!("Vertrag trotz „{text}“");
        };
        assert!(reason.contains(text), "{reason}");
        assert_eq!((sim.state_hash(), sim.ledger().clone()), before);
        assert_eq!(sim.world().entities().len(), agents);
        assert_eq!(sim.player(), None);
    }

    let (mut sim, _) = with_player(&reg, &START);
    let before = sim.state_hash();
    let id = sim.player().unwrap();
    assert_eq!(
        sim.spawn_player(&reg, "mini", &START),
        Err(PlayerError::AlreadyExists(id))
    );
    assert_eq!(sim.state_hash(), before);
}

/// Die Mitte jedes Orts in Augenhöhe gehört zu diesem Ort. Ohne Navigation.
#[test]
fn pose_bestimmt_den_ort() {
    let reg = registry();
    let (mut sim, entity) = with_player(&reg, &START);
    let layout = reg.district_layout("mini").unwrap();
    let mut seen = 0;
    for (key, &want) in layout.place_ids() {
        if layout.place_meta(want).unwrap().rect.is_none() {
            continue;
        }
        stand_in(&mut sim, key);
        sim.step();
        let got = sim.world().get::<Location>(entity).unwrap().place;
        assert_eq!(layout.place_key(got), Some(key.as_str()));
        seen += 1;
    }
    assert_eq!(seen, 79);

    // Weit draußen liegt kein Ort: Der letzte bleibt.
    stand_in(&mut sim, "backyard");
    sim.step();
    pose(&mut sim, Vec3::new(500.0, 1.65, 500.0));
    sim.step();
    let got = sim.world().get::<Location>(entity).unwrap().place;
    assert_eq!(layout.place_key(got), Some("backyard"));
}

/// Im Tick des Ortswechsels gelten die Abbauraten des neuen Raums.
#[test]
fn raumklima_gilt_sofort() {
    let reg = registry();
    let (mut sim, entity) = with_player(&reg, &START);
    let bakery = place(&sim, "kiosk_shop");
    let climate = *sim.room_climate().place(bakery).unwrap();
    let cold = PlaceClimate {
        temp: 5.0,
        ..climate
    };
    sim.world_mut()
        .resource_mut::<crate::RoomClimate>()
        .set_temperature(bakery, cold);
    sim.run_until(SimTime(1), true);
    let modified = |sim: &SimWorld| {
        let mods = sim.world().get::<NeedModifiers>(entity);
        mods.is_some_and(|m| !m.0.is_empty())
    };
    assert!(!modified(&sim), "Wohnung ist warm");
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    assert!(modified(&sim), "Laden ist kalt");
}

/// Acht Tage ohne Eingabe: keine Wahl, kein Task, keine Haushaltsaufgabe. Die
/// Bedürfnisse enden bei 0, am ersten Zahltag kommt die Sozialleistung und geht
/// die Miete ab (106,50 € kalt, 17,75 € Nebenkosten).
#[test]
fn niemand_entscheidet_fuer_den_spieler() {
    let reg = registry();
    let (mut sim, entity) = with_player(&reg, &START);
    sim.set_decision_logging(true);
    let hh = household(&sim).unwrap();
    for day in 1..=7 {
        sim.run_until(SimTime::at(day, 12, 0), true);
        let world = sim.world();
        assert!(world.get::<CurrentTask>(entity).is_none());
        let days = &world.resource::<HouseholdChores>().days;
        assert!(!days.contains_key(&hh), "Tag {day}: Haushaltsaufgabe");
        assert!(days.len() > 1, "Tag {day}: die Nachbarn haben welche");
    }
    let world = sim.world();
    assert!(world.get::<DecisionLog>(entity).unwrap().entries.is_empty());
    assert_eq!(world.get::<WakeStats>(entity).unwrap().wakes, 1);
    let needs = sim.needs_now(entity).unwrap().values;
    assert_eq!([needs["hunger"], needs["energy"]], [0.0, 0.0]);
    let account = AccountId::Household(hh);
    let benefit = reg.balance.money.social_benefit.basic_need_per_member;
    assert_eq!(
        sim.ledger().balance(&account),
        Some(Money::from_euros(250) + benefit - Money(12_425))
    );
}

/// Buchungen des Vertrags `id` seit dem letzten Abruf: `(Zeit, Betrag)` der Miete an
/// `landlord` und der Nebenkosten an den Versorger.
fn rent_bookings(sim: &mut SimWorld, contract: &rent::Contract) -> [Vec<(SimTime, Money)>; 2] {
    let mut found = [Vec::new(), Vec::new()];
    let landlord = Party::Account(contract.landlord.clone());
    for b in sim.world_mut().resource_mut::<Bookings>().drain() {
        let kind = match b.purpose {
            BookingPurpose::Rent { contract: id, late } if id == contract.id => {
                assert!(!late);
                assert_eq!(
                    b.from,
                    Party::Account(AccountId::Household(contract.tenant))
                );
                assert_eq!(b.to, landlord);
                0
            }
            BookingPurpose::Utilities { contract: id } if id == contract.id => {
                assert_eq!(b.from, landlord);
                assert_eq!(b.to, Party::OutsideWorld(FlowCategory::Utilities));
                1
            }
            _ => continue,
        };
        assert_eq!(b.result, Ok(()));
        found[kind].push((b.at, b.amount));
    }
    found
}

/// Die erste Miete geht am Montag, Tag 7, um 08:00 ab und nicht vorher: 124,25 € an
/// den Vermieter, davon 17,75 € weiter an den Versorger. Nach acht Tagen ist der
/// volle Lauf gleich dem Lauf mit Ereignissprung.
#[test]
fn miete_des_spielers() {
    let reg = registry();
    let mut hashes = Vec::new();
    for fast in [false, true] {
        let (mut sim, _) = with_player(&reg, &START);
        let hh = household(&sim).unwrap();
        let contract = |sim: &SimWorld| sim.contracts().of_tenant(hh).unwrap().clone();
        let due = SimTime::at(7, 8, 0);
        // `run_until` hält vor dem Tick des Ziels.
        sim.run_until(due, fast);
        let before = contract(&sim);
        assert_eq!(rent_bookings(&mut sim, &before), [vec![], vec![]]);
        assert_eq!(before.stats, rent::ContractStats::default());
        sim.step();
        let paid = contract(&sim);
        assert_eq!(
            rent_bookings(&mut sim, &paid),
            [vec![(due, Money(12_425))], vec![(due, Money(1_775))]]
        );
        let stats = (paid.stats.charges, paid.stats.on_time, paid.stats.late);
        assert_eq!((stats, paid.arrears), ((1, 1, 0), Money::ZERO));
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
        sim.run_until(SimTime::at(8, 0, 0), fast);
        assert_eq!(rent_bookings(&mut sim, &paid), [vec![], vec![]]);
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
        hashes.push(sim.state_hash());
    }
    assert_eq!(hashes[0], hashes[1]);
}

/// Sein Vertrag wird nicht bewertet, die seiner Nachbarn schon: So kann die KI nicht für
/// ihn kündigen. Vier Wochen in kalter Wohnung prüft `city_headless`.
#[test]
fn vertrag_des_spielers_wird_nicht_bewertet() {
    let (mut sim, _) = with_player(&registry(), &START);
    let household = sim.player_household().unwrap();
    // Am ersten Morgen entstehen die Einträge, am zweiten wird bewertet.
    for day in 0..=1 {
        sim.run_until(SimTime::at(day, 12, 0), true);
        let mine = sim.contracts().of_tenant(household).unwrap().id;
        let others = sim.contracts().active.keys().filter(|&&id| id != mine);
        let rated = sim.satisfaction().0.keys();
        assert!(rated.eq(others), "Tag {day}");
    }
    assert!(!sim.satisfaction().0.is_empty());
}

/// Dieselben Formeln wie für einen gleichgestellten Bewohner: dieselbe Person ohne
/// Marke, die von Hand untätig bleibt, in derselben kalten Wohnung. Bedürfnisse,
/// Raumklima und Status-Effekte sind nach jeder Stunde gleich, und bei leerer Kasse
/// auch Miete, Rückstand und Mahnstufen über zwei Zahltage.
#[test]
fn wie_ein_bewohner() {
    let reg = registry();
    let broke = PlayerStartDef {
        balance: Some(Money::ZERO),
        ..PlayerStartDef::default()
    };
    let radiator = object_id("mini", "a_flat_2_radiator");
    let world = |resident: bool| {
        let (mut sim, entity) = with_player(&reg, &broke);
        let (id, home) = (sim.player().unwrap(), place(&sim, "a_flat_2_room"));
        // Nur das Flag: Einen Defekt meldete der Bewohner.
        assert!(sim.set_object_flag(radiator, "broken", true));
        if resident {
            sim.world_mut()
                .entity_mut(entity)
                .remove::<PlayerControlled>();
            assert!(sim.park_agent_for_test(id, home, SimTime::at(30, 0, 0)));
        }
        (sim, entity)
    };
    let (mut player, p) = world(false);
    let (mut resident, r) = world(true);
    let body = |sim: &SimWorld, e: Entity| {
        let world = sim.world();
        assert!(world.get::<CurrentTask>(e).is_none(), "{}", sim.now());
        (
            sim.needs_now(e).unwrap().values,
            world.get::<NeedModifiers>(e).cloned().unwrap_or_default().0,
            world.get::<ClimateExposure>(e).copied().unwrap_or_default(),
            world.get::<StatusEffects>(e).cloned().unwrap_or_default(),
        )
    };
    let mut effects = std::collections::BTreeSet::new();
    let (mut modified, mut cooled) = (false, 0);
    for hour in 1..=48 {
        for sim in [&mut player, &mut resident] {
            sim.run_until(SimTime(hour * SimTime::TICKS_PER_HOUR), true);
        }
        let (a, b) = (body(&player, p), body(&resident, r));
        for (need, value) in &a.0 {
            assert!((value - b.0[need]).abs() < 0.01, "Stunde {hour}: {need}");
        }
        assert_eq!((&a.1, &a.2, &a.3), (&b.1, &b.2, &b.3), "Stunde {hour}");
        effects.extend(a.3.active.into_keys());
        cooled = a.2.cool_awake_ticks;
        modified |= !a.1.is_empty();
    }
    assert!(modified && cooled > 0, "die Wohnung ist kalt");
    assert!(effects.iter().eq(["cold", "exhaustion"]), "{effects:?}");

    let contract = |sim: &SimWorld| {
        let contracts = &sim.contracts().active;
        contracts[&contract_id("mini", "a_flat_2")].clone()
    };
    let mut stages = Vec::new();
    for day in 7..=15 {
        for sim in [&mut player, &mut resident] {
            sim.run_until(SimTime::at(day, 8, 0) + 1, true);
        }
        let mine = contract(&player);
        assert_eq!(mine, contract(&resident), "Tag {day}");
        stages.push((mine.dunning.level(), mine.arrears));
    }
    // Die Sozialleistung lässt nur den Grundbedarf: Rückstand, Mahnung, am zweiten
    // Zahltag getilgt, aber die neue Miete fehlt wieder bis auf 25,75 €.
    assert_eq!(stages[0], (0, Money(12_425)));
    assert_eq!(stages[1], (1, Money(12_425)));
    assert_eq!(stages[7], (0, Money(9_850)));
    assert_eq!(stages[8], (1, Money(9_850)));
}

/// Der Marker steht im Hash.
#[test]
fn marker_im_hash() {
    let reg = registry();
    let (mut sim, entity) = with_player(&reg, &START);
    let before = sim.state_hash();
    sim.world_mut()
        .entity_mut(entity)
        .remove::<PlayerControlled>();
    assert_ne!(sim.state_hash(), before);

    // Ohne Marker schreibt er nichts: Läufe ohne Spieler behalten ihren Hash.
    let hash = |write: &dyn Fn(&mut StateHasher)| {
        let mut h = StateHasher::default();
        h.write_u64(1);
        write(&mut h);
        h.finish()
    };
    assert_eq!(hash(&|h| hash_marker(h, false)), hash(&|_| {}));
}

/// Ein Mangel ab Start wartet auf eine Meldung, sobald jemand dort wohnt.
#[test]
fn startmangel_ist_meldbar() {
    let mut reg = registry();
    let broken = ObjectOverride {
        broken: Some(true),
        ..ObjectOverride::default()
    };
    reg.override_placed_object("mini", "a_flat_2_radiator", &broken)
        .unwrap();
    let mut sim = mini(&reg);
    let unreported = |sim: &SimWorld| sim.world().resource::<Defects>().unreported.len();
    assert_eq!(unreported(&sim), 0);
    sim.spawn_player(&reg, "mini", &START).unwrap();
    assert_eq!(unreported(&sim), 1);
    let expected = units_with_reporter(sim.world_mut());
    let world = sim.world();
    let units = world.resource::<UnitIndex>();
    assert_eq!(units.with_reporter, expected);
    let defects = world.resource::<Defects>();
    let rebuilt = defects.rebuilt_indexes(units);
    assert_eq!(
        (&defects.by_object, &defects.unreported),
        (&rebuilt.0, &rebuilt.1)
    );
}

/// Wird der Spieler entfernt, ist sein Haushalt fort, und die Pose stört nicht.
#[test]
fn entfernter_spieler() {
    let reg = registry();
    let (mut sim, _) = with_player(&reg, &START);
    let (id, hh) = (sim.player().unwrap(), household(&sim).unwrap());
    let contract = sim.contracts().of_tenant(hh).unwrap().clone();
    assert!(sim.despawn_agent(id));
    assert_eq!(sim.player(), None);
    assert!(!sim.world().resource::<Households>().0.contains_key(&hh));
    // Der Vertrag endet mit ihm, die Kaution verlässt mit der Kasse das Viertel.
    assert!(sim.contracts().of_tenant(hh).is_none());
    let ended = &sim.contracts().ended[&contract.id];
    assert_eq!(ended.ended, Some((sim.now(), EndCause::Dissolved)));
    for account in [contract.deposit_account(), AccountId::Household(hh)] {
        assert_eq!(sim.ledger().balance(&account), Some(Money::ZERO));
    }
    assert_eq!(
        sim.ledger().outflow(FlowCategory::MovingAway),
        Money::from_euros(250) + contract.deposit
    );
    stand_in(&mut sim, "backyard");
    sim.step();
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);

    // Sein Konto steht noch, ein zweiter Spieler entsteht nicht.
    let before = sim.state_hash();
    assert_eq!(
        sim.spawn_player(&reg, "mini", &START),
        Err(PlayerError::IdCollision("mini/a_flat_2".into()))
    );
    assert_eq!(sim.state_hash(), before);
}

/// Eine Pose von vorher gilt sofort: Sonst käme der Spieler mit Ereignissprung
/// später an als ohne.
#[test]
fn pose_vor_dem_spieler() {
    let reg = registry();
    let mut worlds = [false, true].map(|fast| {
        let mut sim = mini(&reg);
        stand_in(&mut sim, "kiosk_shop");
        sim.run_until(SimTime(7_201), true);
        let id = sim.spawn_player(&reg, "mini", &START).unwrap();
        let entity = sim.world().resource::<AgentIndex>().0[&id];
        let at = sim.world().get::<Location>(entity).unwrap().place;
        assert_eq!(at, place(&sim, "kiosk_shop"));
        (sim, fast)
    });
    for tick in 7_201..7_260 {
        for (sim, fast) in &mut worlds {
            sim.run_until(SimTime(tick), *fast);
        }
        let [(full, _), (fast, _)] = &mut worlds;
        assert_eq!(full.state_hash(), fast.state_hash(), "Tick {tick}");
    }
}

/// In einer Kopie des Viertels liegen die Räume an denselben Stellen. Der Ort
/// kommt trotzdem aus dem Viertel des Spielers.
#[test]
fn ort_im_eigenen_viertel() {
    let mut reg = registry();
    reg.copy_district("mini", 2).unwrap();
    let mut sim = mini(&reg);
    sim.populate_district(&reg, "mini_2").unwrap();
    let id = sim.spawn_player(&reg, "mini_2", &START).unwrap();
    let entity = sim.world().resource::<AgentIndex>().0[&id];
    stand_in(&mut sim, "kiosk_shop");
    sim.step();
    let at = sim.world().get::<Location>(entity).unwrap().place;
    assert_eq!(reg.place_key("mini_2", at), Some("kiosk_shop"));
}

/// Einzug an Tag 5 um 18:00: Das Viertel rechnete bis dahin wie ohne Spieler, egal ob mit
/// oder ohne Ereignissprung, und jeder Tag wird einmal gemeldet. Nichts von ihm lief
/// vorher.
#[test]
fn einzug_mitten_im_lauf() {
    let reg = registry();
    let at = SimTime::at(4, 18, 0);
    let mut plain = mini(&reg);
    plain.run_until(at, false);
    let mut sim = mini(&reg);
    let mut seen = Vec::new();
    let id = sim
        .run_to_entry(&reg, "mini", &START, at, |now| seen.push(now))
        .unwrap();
    let days = (1..=4).map(|day| SimTime::at(day, 0, 0));
    assert_eq!(seen, days.chain([at]).collect::<Vec<_>>());
    assert_ne!(sim.state_hash(), plain.state_hash());
    // Zieht er in den anderen Lauf ein, ist es dieselbe Welt.
    assert_eq!(plain.spawn_player(&reg, "mini", &START), Ok(id));
    assert_eq!(sim.state_hash(), plain.state_hash());

    let entity = sim.world().resource::<AgentIndex>().0[&id];
    let needs = sim.world().get::<Needs>(entity).unwrap();
    assert_eq!((needs.updated_at, needs.values["thirst"]), (at, 80.0));
    assert_eq!(sim.player_funds(), Some(Money::from_euros(250)));
    let contract = sim.contracts().of_tenant(household(&sim).unwrap()).unwrap();
    assert_eq!((contract.start, contract.arrears), (at, Money::ZERO));

    let late = sim.run_to_entry(&reg, "mini", &START, SimTime::at(4, 17, 0), |_| ());
    assert!(matches!(late, Err(PlayerError::Late { .. })), "{late:?}");
}

/// Bedürfnisse, Effekt und Ort gelten ab dem Einzug; was nicht genannt ist, beginnt wie
/// sonst.
#[test]
fn startwerte_gelten() {
    let start = PlayerStartDef {
        needs: BTreeMap::from([("hunger".into(), 30.5)]),
        status: BTreeMap::from([("cold".into(), 0.6)]),
        place: Some("bakery_shop".into()),
        ..START
    };
    let (mut sim, entity) = with_player(&registry(), &start);
    let needs = &sim.world().get::<Needs>(entity).unwrap().values;
    assert_eq!((needs["hunger"], needs["thirst"]), (30.5, 80.0));
    let effects = sim.world().get::<StatusEffects>(entity).unwrap();
    let cold = &effects.active["cold"];
    assert_eq!(cold.intensity, 0.6);
    assert_eq!(cold.source, crate::status::StatusSource::Start);
    let shop = place(&sim, "bakery_shop");
    assert_eq!(place_of(sim.world(), entity), Some(shop));
    sim.run_until(SimTime::at(0, 1, 0), true);
    assert_eq!(place_of(sim.world(), entity), Some(shop));
}

/// Ein unmöglicher Startwert lässt die Welt, wie sie war.
#[test]
fn unmoegliche_startwerte_aendern_nichts() {
    let reg = registry();
    let mut sim = mini(&reg);
    let before = sim.state_hash();
    for start in [
        PlayerStartDef {
            place: Some("mond".into()),
            ..START
        },
        PlayerStartDef {
            dunning: Some(StartDunning::Reminder),
            ..START
        },
        PlayerStartDef {
            arrears: Some(Money(100)),
            ..START
        },
    ] {
        let error = sim.spawn_player(&reg, "mini", &start);
        assert!(matches!(error, Err(PlayerError::Start(_))), "{error:?}");
        assert_eq!(sim.state_hash(), before);
    }
}

/// Rückstand mit Mahnstufe: Die Fristen laufen ab dem Einzug weiter wie bei jedem
/// Vertrag, die nächste Stufe kommt am richtigen Tag.
#[test]
fn rueckstand_beim_einzug() {
    let reg = registry();
    let day = |day: u64, hour| SimTime::at(day - 1, hour, 0);
    let contract = |sim: &SimWorld| {
        let contracts = sim.contracts();
        let all = contracts.active.values().chain(contracts.ended.values());
        let mut own = all.filter(|c| c.unit.0 == "mini/a_flat_2");
        own.next().cloned().unwrap()
    };
    use StartDunning as Stage;
    for (at, stage, weeks, next, level) in [
        (day(8, 18), None, 1, day(9, 8), 1),
        (day(12, 18), Some(Stage::Reminder), 1, day(15, 8), 2),
        (day(18, 18), Some(Stage::SecondReminder), 2, day(22, 8), 3),
    ] {
        let start = PlayerStartDef {
            balance: Some(Money::ZERO),
            arrears: Some(Money(13_000)),
            dunning: stage,
            ..START
        };
        let mut sim = mini(&reg);
        sim.run_to_entry(&reg, "mini", &start, at, |_| ()).unwrap();
        let c = contract(&sim);
        assert_eq!(c.overdue_since, Some(day(8, 8)));
        assert_eq!((c.stats.charges, c.stats.late), (weeks, weeks));
        assert_eq!(c.arrears, c.stats.charged + c.stats.fees - c.stats.paid);
        assert_eq!(c.dunning.level(), stage.map_or(0, |s| s as u64 + 1));
        let mail = sim.world().resource::<Mailbox>().messages.len();
        assert_eq!(mail, usize::from(stage.is_some()));
        sim.run_until(next, true);
        assert_eq!(contract(&sim).dunning, c.dunning);
        sim.run_until(next + 1, true);
        assert_eq!(contract(&sim).dunning.level(), level, "{stage:?}");
    }

    // Gekündigt, einen Tag vor der Räumung: Sie kommt am Montag um 08:00.
    let start = PlayerStartDef {
        balance: Some(Money::from_euros(40)),
        arrears: Some(Money(37_896)),
        dunning: Some(Stage::Terminated),
        ..START
    };
    let mut sim = mini(&reg);
    sim.run_to_entry(&reg, "mini", &start, day(28, 10), |_| ())
        .unwrap();
    let c = contract(&sim);
    assert_eq!(c.status.moves_out_at(), Some(day(29, 8)));
    assert_eq!((c.stats.charges, c.stats.fees), (3, Money(621)));
    sim.run_until(day(29, 8), true);
    assert!(sim.player().is_some());
    sim.run_until(day(29, 8) + 1, true);
    assert!(sim.player_homeless());
    let ended = contract(&sim).ended;
    assert_eq!(ended, Some((day(29, 8), EndCause::Eviction)));
}
