use super::*;
use crate::ai::KnownPlaces;
use crate::economy::{BenefitStats, BookingPurpose, Party};
use crate::maintenance::UnitIndex;
use crate::population::{Household, HouseholdMember, PopulationError, household_id, object_id};
use crate::world::{Clock, SimWorld};
use city_content::Occupancy;
use city_core::FlowCategory;
use proptest::prelude::*;
use std::collections::BTreeSet;
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn mini(registry: &Registry) -> SimWorld {
    let mut sim = SimWorld::new(1, registry);
    sim.populate_district(registry, "mini").unwrap();
    sim
}

fn contract_mut<'a>(sim: &'a mut SimWorld, unit: &str) -> &'a mut Contract {
    let id = contract_id("mini", unit);
    sim.world_mut()
        .resource_mut::<Contracts>()
        .into_inner()
        .active
        .get_mut(&id)
        .unwrap()
}

/// `mini` als Registry mit der Änderung `change` am Viertel.
fn mini_with(change: impl FnOnce(&mut city_content::DistrictDef)) -> Registry {
    let mut reg = registry();
    let mut def = reg.district("mini").unwrap().clone();
    def.id = "mini_x".into();
    change(&mut def);
    reg.insert_district(def).unwrap();
    reg
}

/// Zieht den Ein-Personen-Haushalt `id` ohne Vertrag in die leere
/// Spielerwohnung `a_flat_2` ein, mit eigener Kasse, wie es später der
/// Spieler-Agent tut.
fn move_into_player_flat(sim: &mut SimWorld, reg: &Registry, id: u32) -> HouseholdId {
    let (agent, tenant) = (AgentId(id), HouseholdId(id));
    let home = reg.place_id("mini", "a_flat_2_room").unwrap();
    let entity = sim.spawn_agent(agent);
    let known = KnownPlaces {
        home: Some(home),
        recent: Vec::new(),
        permanent: Vec::new(),
    };
    sim.place_agent(entity, home, known);
    let world = sim.world_mut();
    world.entity_mut(entity).insert(HouseholdMember(tenant));
    world.resource_mut::<Households>().0.insert(
        tenant,
        Household {
            id: tenant,
            district: "mini".into(),
            unit: "a_flat_2".into(),
            home,
            members: vec![agent],
        },
    );
    world
        .resource_mut::<Ledger>()
        .open_account(AccountId::Household(tenant), Money::from_euros(500), false)
        .unwrap();
    tenant
}

/// Genau die 13 NPC-Haushalte in `mini` haben einen Vertrag mit dem
/// Eigentümer ihres Hauses, 144 € kalt, 24 € Nebenkosten und 288 € Kaution;
/// keiner gilt für die Spielerwohnung, den Leerstand oder einen Laden.
#[test]
fn contracts_for_every_npc_household_only() {
    let reg = registry();
    let sim = mini(&reg);
    let contracts = sim.contracts();
    let mut expected = BTreeSet::new();
    for building in &reg.district("mini").unwrap().buildings {
        for unit in &building.units {
            let id = contract_id("mini", &unit.id);
            if !matches!(unit.occupancy, Some(Occupancy::Household { .. })) {
                assert!(!contracts.active.contains_key(&id), "{}", unit.id);
                continue;
            }
            expected.insert(id);
            let c = &contracts.active[&id];
            assert_eq!(c.unit.0, format!("mini/{}", unit.id));
            assert_eq!(c.tenant, household_id("mini", &unit.id));
            assert_eq!(c.landlord, AccountId::owner("mini", &building.owner));
            assert_eq!(c.cold_rent, Money::from_euros(144));
            assert_eq!(c.utilities, Money::from_euros(24));
            assert_eq!(c.deposit, Money::from_euros(288));
            assert_eq!(c.start, SimTime::at(0, 0, 0));
            assert!(c.housing_benefit);
            assert_eq!(c.status, ContractStatus::Active);
            assert_eq!(c.status.moves_out_at(), None);
            assert_eq!((c.arrears, c.dunning), (Money::ZERO, DunningStage::None));
        }
    }
    assert_eq!(expected.len(), 13);
    assert_eq!(
        contracts.active.keys().copied().collect::<BTreeSet<_>>(),
        expected
    );
    assert!(contracts.ended.is_empty());
    let households = sim.world().resource::<Households>();
    assert_eq!(contracts.by_tenant.len(), households.0.len());
    assert!(contracts.of_tenant(HouseholdId(1)).is_none());
}

/// Der Schlüssel des Vertrags ist der der Instandhaltung: Jede Wohnung steht
/// im `UnitIndex`, und ein Defekt in der Wohnung gehört zum Vertrag, einer
/// beim Nachbarn nicht.
#[test]
fn open_defects_of_contract_unit() {
    let reg = registry();
    let mut sim = mini(&reg);
    let keys: BTreeSet<UnitKey> = sim
        .world()
        .resource::<UnitIndex>()
        .keys
        .iter()
        .cloned()
        .collect();
    assert!(sim.contracts().by_unit.keys().all(|u| keys.contains(u)));

    let (own, neighbour) = (
        contract_id("mini", "b_flat_5"),
        contract_id("mini", "b_flat_6"),
    );
    assert!(open_defects_of(sim.world(), own).is_empty());
    let radiator = object_id("mini", "b_flat_5_radiator");
    assert!(sim.fail_object_for_test(radiator));
    let defect = sim.defects().open_at(radiator).unwrap().id;
    assert_eq!(open_defects_of(sim.world(), own), [defect]);
    assert!(open_defects_of(sim.world(), neighbour).is_empty());
    assert!(open_defects_of(sim.world(), ContractId(1)).is_empty());
}

/// `UnitDef::rent` ersetzt die Kaltmiete aus der Fläche und bestimmt die
/// Kaution; die Nebenkosten bleiben an der Fläche. Der Schalter
/// `housing_benefit` der Wohnung landet im Vertrag. Ein Haushalt in einem
/// Gebäude der Stadt bekommt keinen Vertrag.
#[test]
fn unit_rent_overrides_area() {
    let reg = mini_with(|def| {
        for building in &mut def.buildings {
            if building.owner == "landlord_c" {
                building.owner = CITY_OWNER.into();
            }
            if let Some(unit) = building.units.iter_mut().find(|u| u.id == "a_flat_4") {
                unit.rent = Some(Money::from_euros(100));
                unit.start.housing_benefit = Some(false);
            }
        }
    });
    let mut sim = SimWorld::new(1, &reg);
    sim.populate_district(&reg, "mini_x").unwrap();
    let c = &sim.contracts().active[&contract_id("mini_x", "a_flat_4")];
    assert_eq!(c.cold_rent, Money::from_euros(100));
    assert_eq!(c.utilities, Money::from_euros(24));
    assert_eq!(c.deposit, Money::from_euros(200));
    assert!(!c.housing_benefit);
    // Zwei Haushalte in Haus C ohne Vertrag.
    assert_eq!(sim.contracts().active.len(), 11);
    assert_eq!(contract_terms(&reg, "mini_x", "c_flat_1"), None);
}

/// Bedingungen gibt es für jede Wohnung unabhängig von der Belegung, auch für
/// die Spielerwohnung (71 m²: 106,50 € kalt, 17,75 € Nebenkosten); nicht für
/// Läden, unbekannte Wohnungen und Viertel. Ohne Mietwerte ist alles 0.
#[test]
fn contract_terms_ignore_occupancy() {
    let mut reg = registry();
    let terms = contract_terms(&reg, "mini", "a_flat_2").unwrap();
    assert_eq!(terms.id, contract_id("mini", "a_flat_2"));
    assert_eq!(terms.landlord, AccountId::owner("mini", "landlord_a"));
    assert_eq!(
        (terms.cold_rent, terms.utilities, terms.deposit),
        (Money(10_650), Money(1_775), Money(21_300))
    );
    assert!(contract_terms(&reg, "mini", "c_flat_3").is_some());
    for (district, unit) in [("mini", "bakery"), ("mini", "nirgends"), ("x", "a_flat_2")] {
        assert_eq!(contract_terms(&reg, district, unit), None, "{unit}");
    }

    reg.balance.rent = RentBalance::default();
    let sim = mini(&reg);
    assert_eq!(sim.contracts().active.len(), 13);
    for c in sim.contracts().active.values() {
        assert_eq!(
            (c.cold_rent, c.utilities, c.deposit),
            (Money::ZERO, Money::ZERO, Money::ZERO)
        );
        assert_eq!(
            sim.ledger().balance(&c.deposit_account()),
            Some(Money::ZERO)
        );
    }
}

/// Vertrags-IDs hängen nur an Viertel und Wohnung, nicht am Seed; eine Kopie
/// des Viertels hat eigene Verträge mit eigenen Eigentümern.
#[test]
fn contract_ids_stable_and_distinct_in_copies() {
    let mut reg = registry();
    reg.copy_district("mini", 2).unwrap();
    let mut sim = mini(&reg);
    let mut other_seed = SimWorld::new(7, &reg);
    other_seed.populate_district(&reg, "mini").unwrap();
    assert_eq!(sim.contracts(), other_seed.contracts());

    let first = sim.contracts().clone();
    sim.populate_district(&reg, "mini_2").unwrap();
    let both = sim.contracts();
    assert_eq!(both.active.len(), 26);
    for (id, contract) in &first.active {
        assert_eq!(&both.active[id], contract);
    }
    let copy = &both.active[&contract_id("mini_2", "a_flat_1")];
    assert_eq!(copy.landlord, AccountId::owner("mini_2", "landlord_a"));
    assert_eq!(copy.unit.0, "mini_2/a_flat_1");
}

/// Die Kaution liegt von Anfang an als Startguthaben auf einem eigenen Konto
/// je Vertrag, zusammen 3744 €; die Erhaltung gilt.
#[test]
fn deposit_accounts_hold_deposit_from_start() {
    let reg = registry();
    let sim = mini(&reg);
    let ledger = sim.ledger();
    let mut sum = Money::ZERO;
    for c in sim.contracts().active.values() {
        let account = ledger.get(&c.deposit_account()).unwrap();
        assert_eq!(account.balance, c.deposit);
        assert_eq!(account.opening, c.deposit);
        assert!(!account.overdraft);
        sum += account.balance;
    }
    assert_eq!(sum, Money::from_euros(3_744));
    let deposits = ledger
        .accounts()
        .filter(|(id, _)| matches!(id, AccountId::RentDeposit(_)))
        .count();
    assert_eq!(deposits, sim.contracts().active.len());
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
}

/// Die abgeleiteten Indizes gleichen dem Neubau aus dem gehashten Zustand,
/// nach dem Bevölkern zweier Viertel und nach einem Vertrag mitten im Lauf.
#[test]
fn rent_indexes_match_rebuild() {
    let mut reg = registry();
    reg.copy_district("mini", 2).unwrap();
    let mut sim = mini(&reg);
    sim.populate_district(&reg, "mini_2").unwrap();
    let check = |sim: &SimWorld, n: usize| {
        let contracts = sim.contracts();
        let (by_tenant, by_unit) = contracts.rebuilt_indexes();
        assert_eq!((by_tenant.len(), by_unit.len()), (n, n));
        assert_eq!(contracts.by_tenant, by_tenant);
        assert_eq!(contracts.by_unit, by_unit);
    };
    check(&sim, 26);
    let tenant = move_into_player_flat(&mut sim, &reg, 1);
    let terms = contract_terms(&reg, "mini", "a_flat_2").unwrap();
    let now = sim.now();
    open_contract(sim.world_mut(), terms, tenant, false, now).unwrap();
    check(&sim, 27);
}

/// Ein Haushalt ohne Vertrag bekommt mitten im Lauf einen: Konto, Vertrag und
/// Indizes stehen, die Kasse bleibt unberührt, der Hash ändert sich, und die
/// Erhaltung hält auch danach.
#[test]
fn open_contract_for_a_single_household() {
    let reg = registry();
    let mut sim = mini(&reg);
    sim.run_until(SimTime::at(0, 10, 0), true);
    let tenant = move_into_player_flat(&mut sim, &reg, 1);
    let hash = sim.state_hash();
    let opening = sim.ledger().total_opening();
    let now = sim.now();
    let terms = contract_terms(&reg, "mini", "a_flat_2").unwrap();
    let id = open_contract(sim.world_mut(), terms.clone(), tenant, false, now).unwrap();

    assert_eq!(id, contract_id("mini", "a_flat_2"));
    let c = sim.contracts().of_tenant(tenant).unwrap();
    assert_eq!((c.id, c.tenant, c.start), (id, tenant, now));
    assert_eq!((&c.unit, &c.landlord), (&terms.unit, &terms.landlord));
    assert_eq!(c.cold_rent, terms.cold_rent);
    assert_eq!(c.utilities, terms.utilities);
    assert_eq!(c.deposit, terms.deposit);
    assert!(!c.housing_benefit);
    assert_eq!(sim.contracts().by_unit[&terms.unit], id);
    let ledger = sim.ledger();
    assert_eq!(
        ledger.balance(&AccountId::RentDeposit(id)),
        Some(terms.deposit)
    );
    assert_eq!(
        ledger.balance(&AccountId::Household(tenant)),
        Some(Money::from_euros(500))
    );
    assert_eq!(ledger.total_opening(), opening + terms.deposit);
    assert_eq!(ledger.conservation_gap(), Money::ZERO);
    assert_ne!(sim.state_hash(), hash);

    sim.run_until(SimTime::at(0, 14, 0), true);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
    assert_eq!(
        sim.ledger().balance(&AccountId::RentDeposit(id)),
        Some(terms.deposit)
    );
}

/// Jeder Ablehnungsgrund von [`open_contract`]; Hash, Kontenbuch und Verträge
/// samt Indizes bleiben dabei gleich.
#[test]
fn open_contract_rejects_without_side_effects() {
    let reg = registry();
    let mut sim = mini(&reg);
    let newcomer = move_into_player_flat(&mut sim, &reg, 1);
    let terms = contract_terms(&reg, "mini", "a_flat_2").unwrap();
    let let_unit = contract_terms(&reg, "mini", "a_flat_1").unwrap();
    let settled = household_id("mini", "a_flat_1");

    // Ein beendeter Vertrag behält ID und Konto (Haushalt `b_flat_1`).
    let ended = contract_terms(&reg, "mini", "b_flat_1").unwrap();
    let mut contracts = sim.world_mut().resource_mut::<Contracts>();
    let mut old = contracts.active.remove(&ended.id).unwrap();
    old.ended = Some((SimTime::at(0, 0, 0), EndCause::Dissolved));
    contracts.by_tenant.remove(&old.tenant);
    contracts.by_unit.remove(&old.unit);
    contracts.ended.insert(old.id, old);
    // Ein Kautionskonto ohne Vertrag.
    let blocked = ContractTerms {
        id: ContractId(1),
        ..terms.clone()
    };
    sim.world_mut()
        .resource_mut::<Ledger>()
        .open_account(AccountId::RentDeposit(blocked.id), Money::ZERO, false)
        .unwrap();

    let mut reject = |terms: ContractTerms, tenant: HouseholdId| {
        let before = (
            sim.state_hash(),
            sim.ledger().clone(),
            sim.contracts().clone(),
        );
        let now = sim.now();
        let error = open_contract(sim.world_mut(), terms, tenant, true, now).unwrap_err();
        assert_eq!(sim.state_hash(), before.0, "{error}");
        assert_eq!(*sim.ledger(), before.1, "{error}");
        assert_eq!(*sim.contracts(), before.2, "{error}");
        error
    };
    assert_eq!(
        reject(let_unit.clone(), newcomer),
        ContractError::DuplicateContract(let_unit.id)
    );
    assert_eq!(
        reject(ended.clone(), newcomer),
        ContractError::DuplicateContract(ended.id)
    );
    assert_eq!(
        reject(blocked.clone(), newcomer),
        ContractError::AccountExists(AccountId::RentDeposit(blocked.id))
    );
    let second = ContractTerms {
        id: ContractId(2),
        ..let_unit.clone()
    };
    assert_eq!(
        reject(second, newcomer),
        ContractError::UnitLet {
            unit: let_unit.unit.clone(),
            contract: let_unit.id
        }
    );
    assert_eq!(
        reject(terms.clone(), HouseholdId(99)),
        ContractError::UnknownHousehold(HouseholdId(99))
    );
    assert_eq!(
        reject(terms.clone(), settled),
        ContractError::TenantHasContract {
            tenant: settled,
            contract: let_unit.id
        }
    );
    let ghost = AccountId::owner("mini", "niemand");
    let without_landlord = ContractTerms {
        landlord: ghost.clone(),
        ..terms.clone()
    };
    assert_eq!(
        reject(without_landlord, newcomer),
        ContractError::UnknownLandlord(ghost)
    );
    // Gegenprobe: Mit richtigen Angaben gelingt es.
    let now = sim.now();
    open_contract(sim.world_mut(), terms, newcomer, true, now).unwrap();
}

/// Belegtes Kautionskonto: `populate_district` lehnt vor dem ersten Spawn ab,
/// die Welt bleibt unverändert.
#[test]
fn contract_collision_leaves_the_world_unchanged() {
    let reg = registry();
    let mut sim = SimWorld::new(1, &reg);
    let id = contract_id("mini", "b_flat_2");
    sim.world_mut()
        .resource_mut::<Ledger>()
        .open_account(AccountId::RentDeposit(id), Money::ZERO, false)
        .unwrap();
    let hash = sim.state_hash();
    assert_eq!(
        sim.populate_district(&reg, "mini"),
        Err(PopulationError::IdCollision {
            kind: "Vertrag",
            key: "mini/b_flat_2".into()
        })
    );
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(*sim.contracts(), Contracts::default());
    assert_eq!(sim.agent_count(), 0);
}

/// Hash der Welt nach der Änderung `change` an allen Verträgen.
fn hash_with(change: impl FnOnce(&mut Contracts)) -> u64 {
    let mut sim = mini(&registry());
    change(&mut sim.world_mut().resource_mut::<Contracts>());
    sim.state_hash()
}

/// Jedes Feld eines Vertrags geht in den Hash, vor allem Rückstand, Mahnstufe
/// und Status; alle Werte sind paarweise verschieden.
#[test]
fn hash_changes_with_every_contract_field() {
    type Change = fn(&mut Contract);
    let changes: [(&str, Change); 27] = [
        ("unverändert", |_| {}),
        ("unit", |c| c.unit.0.push('x')),
        ("tenant", |c| c.tenant = HouseholdId(1)),
        ("landlord", |c| c.landlord = AccountId::owner("mini", "x")),
        ("cold_rent", |c| c.cold_rent += Money(1)),
        ("utilities", |c| c.utilities += Money(1)),
        ("deposit", |c| c.deposit += Money(1)),
        ("start", |c| c.start = SimTime::at(1, 0, 0)),
        ("housing_benefit", |c| c.housing_benefit = false),
        ("status", |c| {
            c.status = ContractStatus::Terminated {
                at: SimTime::at(21, 8, 0),
                eviction_at: SimTime::at(28, 8, 0),
            }
        }),
        ("eviction_at", |c| {
            c.status = ContractStatus::Terminated {
                at: SimTime::at(21, 8, 0),
                eviction_at: SimTime::at(29, 8, 0),
            }
        }),
        ("arrears", |c| c.arrears = Money(1)),
        ("overdue_since", |c| {
            c.overdue_since = Some(SimTime::at(7, 8, 0))
        }),
        ("dunning 1", |c| c.dunning = DunningStage::Reminder),
        ("dunning 2", |c| c.dunning = DunningStage::SecondReminder),
        ("dunning 3", |c| c.dunning = DunningStage::Terminated),
        ("last_charge", |c| c.last_charge = Some(Charge::default())),
        ("reduction", |c| {
            c.last_charge = Some(Charge {
                reduction: Money(1),
                ..Charge::default()
            })
        }),
        ("stats.charges", |c| c.stats.charges = 1),
        ("stats.on_time", |c| c.stats.on_time = 1),
        ("stats.late", |c| c.stats.late = 1),
        ("stats.charged", |c| c.stats.charged = Money(1)),
        ("stats.paid", |c| c.stats.paid = Money(1)),
        ("stats.fees", |c| c.stats.fees = Money(1)),
        ("stats.utilities_paid", |c| {
            c.stats.utilities_paid = Money(1)
        }),
        ("stats.from_deposit", |c| c.stats.from_deposit = Money(1)),
        ("stats.written_off", |c| c.stats.written_off = Money(1)),
    ];
    let mut seen = BTreeMap::new();
    for (name, change) in changes {
        let hash = hash_with(|contracts| {
            change(
                contracts
                    .active
                    .get_mut(&contract_id("mini", "a_flat_4"))
                    .unwrap(),
            );
        });
        assert_eq!(seen.insert(hash, name), None, "{name}");
    }
    let mut end = |name, cause| {
        let hash = hash_with(|contracts| {
            let id = contract_id("mini", "a_flat_4");
            let mut c = contracts.active.remove(&id).unwrap();
            c.ended = Some((SimTime::at(28, 8, 0), cause));
            contracts.ended.insert(id, c);
        });
        assert_eq!(seen.insert(hash, name), None, "{name}");
    };
    end("ended Eviction", EndCause::Eviction);
    end("ended Dissolved", EndCause::Dissolved);
}

/// Die Zähler gehen in den Hash; Indizes, Regeln und Ereignisse nicht.
#[test]
fn rent_events_are_not_hashed() {
    let base = hash_with(|_| {});
    assert_ne!(hash_with(|c| c.counters.settled = 1), base);
    assert_ne!(
        hash_with(|c| c.counters.settled = 1),
        hash_with(|c| c.counters.terminations = 1)
    );
    assert_eq!(hash_with(|c| c.by_tenant.clear()), base);
    assert_eq!(hash_with(|c| c.by_unit.clear()), base);

    let mut sim = mini(&registry());
    let contract = contract_id("mini", "a_flat_4");
    let mut events = sim.world_mut().resource_mut::<RentEvents>();
    for _ in 0..=RENT_EVENTS_CAP {
        events.push(RentEvent {
            at: SimTime::at(7, 8, 0),
            contract,
            kind: RentEventKind::Settled,
        });
    }
    assert_eq!(
        (events.iter().count(), events.dropped),
        (RENT_EVENTS_CAP, 1)
    );
    sim.world_mut().resource_mut::<RentRules>().housing_cap = Money(1);
    assert_eq!(sim.state_hash(), base);
    let drained = sim.world_mut().resource_mut::<RentEvents>().drain();
    assert_eq!(drained.len(), RENT_EVENTS_CAP);
}

/// Bezieher des Wohnkostenanteils gehen in den Hash, getrennt von denen der
/// Sozialleistung.
#[test]
fn housing_recipients_are_hashed() {
    let hash = |change: fn(&mut BenefitStats)| {
        let mut sim = mini(&registry());
        change(&mut sim.world_mut().resource_mut::<BenefitStats>());
        sim.state_hash()
    };
    let base = hash(|_| {});
    let housing = hash(|s| {
        s.housing.entry(7).or_default().insert(HouseholdId(1));
    });
    let social = hash(|s| s.record(HouseholdId(1), 7));
    assert_ne!(housing, base);
    assert_ne!(housing, social);
}

/// `moves_out_at` nennt bei einer Kündigung den Tag der Räumung; die
/// Belastung rechnet die Minderung nur gegen die Kaltmiete.
#[test]
fn status_and_charge_helpers() {
    let mut sim = mini(&registry());
    let c = contract_mut(&mut sim, "a_flat_4");
    c.status = ContractStatus::Terminated {
        at: SimTime::at(21, 8, 0),
        eviction_at: SimTime::at(28, 8, 0),
    };
    assert_eq!(c.status.moves_out_at(), Some(SimTime::at(28, 8, 0)));
    let charge = Charge {
        due: SimTime::at(7, 8, 0),
        cold: Money(14_400),
        reduction: Money(2_880),
        utilities: Money(2_400),
    };
    assert_eq!(charge.total(), Money(13_920));
    assert!(DunningStage::Reminder < DunningStage::Terminated);
}

// ---------------------------------------------------------------------------
// Wohnkostenanteil
// ---------------------------------------------------------------------------

/// `mini` mit der Überschreibung `change` für eine Wohnung (Szenario).
fn mini_with_override(unit: &str, change: city_content::HouseholdOverride) -> SimWorld {
    let mut reg = registry();
    let mut scenario = city_content::ScenarioDef::ad_hoc("mini", 1, 1);
    scenario.households.insert(unit.into(), change);
    scenario.apply(&mut reg).unwrap();
    mini(&reg)
}

/// Stellt die Uhr auf `at` und ruft nur den Wochentakt.
fn pay_at(sim: &mut SimWorld, at: SimTime) {
    sim.world_mut().resource_mut::<Clock>().now = at;
    crate::economy::weekly_payments(sim.world_mut());
}

/// Wohnkostenanteil je Haushalt am ersten Zahltag nach der Änderung `change`.
fn housing_paid(sim: &mut SimWorld) -> BTreeMap<HouseholdId, Money> {
    sim.drain_bookings();
    pay_at(sim, SimTime::at(7, 8, 0));
    let bookings = sim.drain_bookings();
    let paid: BTreeMap<HouseholdId, Money> = bookings
        .iter()
        .filter_map(|b| {
            let BookingPurpose::HousingBenefit { contract } = b.purpose else {
                return None;
            };
            assert_eq!(b.from, Party::OutsideWorld(FlowCategory::HousingBenefit));
            assert!(b.result.is_ok());
            let Party::Account(AccountId::Household(hh)) = b.to else {
                panic!("{b:?}");
            };
            assert_eq!(sim.contracts().by_tenant[&hh], contract);
            Some((hh, b.amount))
        })
        .collect();
    let stats = sim.world().resource::<BenefitStats>();
    let counted = stats.housing.get(&7).cloned().unwrap_or_default();
    assert_eq!(counted, paid.keys().copied().collect());
    paid
}

proptest! {
    /// Mehr Einkommen heißt nie weniger Geld: Einkommen + Grundbedarf-Aufstockung
    /// + Wohnkostenanteil steigt monoton, und nach einer gedeckten Miete bleibt
    /// der Grundbedarf.
    #[test]
    fn housing_benefit_tops_up_without_cliff(
        income in 0i64..120_000,
        raise in 0i64..5_000,
        members in 1i64..5,
        rent in 0i64..40_000,
        cap in 0i64..40_000,
    ) {
        let need = Money(15_000 * members);
        let total = |income: Money| {
            let top_up = (need - income).max(Money::ZERO);
            let share = housing_share(Money(rent), income, need, Money(cap));
            prop_assert!(!share.is_negative() && share <= Money(rent.min(cap)));
            Ok(income + top_up + share)
        };
        let (low, high) = (total(Money(income))?, total(Money(income + raise))?);
        prop_assert!(low <= high, "{low} > {high}");
        if rent <= cap {
            prop_assert!(low >= need + Money(rent));
        }
    }
}

/// In `mini` brauchen genau zwei Haushalte den Anteil. Die Obergrenze kappt ihn,
/// und der Schalter `housing_benefit: false` nimmt ihn, aber nicht den
/// Grundbedarf.
#[test]
fn housing_benefit_respects_cap_and_flag() {
    let (jobless, pensioners) = (
        household_id("mini", "a_flat_4"),
        household_id("mini", "c_flat_2"),
    );
    let mut sim = mini(&registry());
    let euros = Money::from_euros;
    assert_eq!(
        housing_paid(&mut sim),
        BTreeMap::from([(jobless, euros(168)), (pensioners, euros(148))])
    );

    let mut sim = mini(&registry());
    sim.world_mut().resource_mut::<RentRules>().housing_cap = euros(100);
    assert_eq!(
        housing_paid(&mut sim),
        BTreeMap::from([(jobless, euros(100)), (pensioners, euros(80))])
    );

    let mut sim = mini_with_override(
        "a_flat_4",
        city_content::HouseholdOverride {
            housing_benefit: Some(false),
            ..Default::default()
        },
    );
    let account = AccountId::Household(jobless);
    let before = sim.ledger().balance(&account).unwrap();
    assert_eq!(
        housing_paid(&mut sim),
        BTreeMap::from([(pensioners, euros(148))])
    );
    assert_eq!(
        sim.ledger().balance(&account),
        Some(before + euros(150)),
        "Grundbedarf bleibt"
    );
}

/// Eine Kündigung ändert am Anteil nichts, erst am Tag des Auszugs entfällt er.
#[test]
fn no_housing_benefit_on_the_day_of_moving_out() {
    let jobless = household_id("mini", "a_flat_4");
    for (eviction_day, paid) in [(14, true), (7, false)] {
        let mut sim = mini(&registry());
        contract_mut(&mut sim, "a_flat_4").status = ContractStatus::Terminated {
            at: SimTime::at(0, 8, 0),
            eviction_at: SimTime::at(eviction_day, 8, 0),
        };
        assert_eq!(housing_paid(&mut sim).contains_key(&jobless), paid);
    }
}
