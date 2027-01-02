use super::*;
use crate::ai::KnownPlaces;
use crate::economy::{BenefitStats, Booking, BookingPurpose, Party};
use crate::maintenance::UnitIndex;
use crate::population::{Household, HouseholdMember, PopulationError, household_id, object_id};
use crate::status::SickLeave;
use crate::test_support::{self, assert_moved_out, household_members, pay_at, place, rent_at};
use crate::world::SimWorld;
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
            home: Some(home),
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
/// nach dem Bevölkern zweier Viertel, nach einem Vertrag mitten im Lauf und nach
/// einem Auszug.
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
    let leaving = household_id("mini_2", "b_flat_5");
    move_out(sim.world_mut(), leaving, EndCause::Eviction, now);
    check(&sim, 26);
    assert!(sim.despawn_agent(AgentId(1)));
    check(&sim, 25);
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
    let changes: [(&str, Change); 30] = [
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
        // Dieselben Zeiten wie bei `status`: Nur die Kennung ist anders.
        ("NoticeByTenant", |c| {
            c.status = ContractStatus::NoticeByTenant {
                at: SimTime::at(21, 8, 0),
                moves_out_at: SimTime::at(28, 8, 0),
            }
        }),
        ("NoticeByTenant.at", |c| {
            c.status = ContractStatus::NoticeByTenant {
                at: SimTime::at(21, 4, 0),
                moves_out_at: SimTime::at(28, 8, 0),
            }
        }),
        ("NoticeByTenant.moves_out_at", |c| {
            c.status = ContractStatus::NoticeByTenant {
                at: SimTime::at(21, 8, 0),
                moves_out_at: SimTime::at(29, 8, 0),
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
    end("ended TenantNotice", EndCause::TenantNotice);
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

/// `moves_out_at` nennt bei einer Kündigung den Tag des Auszugs; die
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
    let notice = ContractStatus::NoticeByTenant {
        at: SimTime::at(11, 4, 0),
        moves_out_at: SimTime::at(18, 8, 0),
    };
    assert_eq!(notice.moves_out_at(), Some(SimTime::at(18, 8, 0)));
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

/// Wohnkostenanteil je Haushalt am ersten Zahltag. Prüft nebenbei Quelle, Vertrag
/// und `BenefitStats`.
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

// ---------------------------------------------------------------------------
// Miettakt
// ---------------------------------------------------------------------------

/// Angenommene Buchungen mit dem Zweck `pick`, zusammengezählt.
fn booked(bookings: &[Booking], pick: impl Fn(&BookingPurpose) -> bool) -> (usize, Money) {
    let amounts: Vec<Money> = bookings
        .iter()
        .filter(|b| b.result.is_ok() && pick(&b.purpose))
        .map(|b| b.amount)
        .collect();
    (amounts.len(), amounts.iter().sum())
}

/// Bucht `amount` aus der Außenwelt auf die Kasse von `unit`.
fn credit(sim: &mut SimWorld, unit: &str, amount: Money) {
    let account = AccountId::Household(household_id("mini", unit));
    test_support::credit(sim, &account, amount);
}

fn cash(sim: &SimWorld, unit: &str) -> Money {
    let account = AccountId::Household(household_id("mini", unit));
    sim.ledger().balance(&account).unwrap()
}

/// `mini`, in dem `a_flat_4` ohne Guthaben und ohne Wohnkostenanteil startet:
/// Je Zahltag kommen 150 € Grundbedarf, und 150 € bleiben immer in der Kasse.
fn mini_with_broke_tenant() -> SimWorld {
    mini_with_override(
        "a_flat_4",
        city_content::HouseholdOverride {
            balance: Some(Money::ZERO),
            housing_benefit: Some(false),
            ..Default::default()
        },
    )
}

/// Zeitleiste des Vertrags von `unit`.
fn events_of(sim: &mut SimWorld, unit: &str) -> Vec<(u64, RentEventKind)> {
    let id = contract_id("mini", unit);
    sim.drain_rent_events()
        .into_iter()
        .filter(|e| e.contract == id)
        .map(|e| {
            assert_eq!(e.at.tick_of_day(), PAYDAY_OFFSET_TICKS);
            (e.at.day(), e.kind)
        })
        .collect()
}

/// Erster Zahltag in `mini`: 13 × 168 € von den Mietern an die drei
/// Eigentümer, 13 × 24 € von dort an den Versorger, alle pünktlich.
#[test]
fn first_payday_moves_rent_and_utilities() {
    let euros = Money::from_euros;
    let mut sim = mini(&registry());
    let owners = |sim: &SimWorld| -> Money {
        let accounts = sim.ledger().accounts();
        accounts
            .filter(|(id, _)| matches!(id, AccountId::Owner(_)))
            .map(|(_, a)| a.balance)
            .sum()
    };
    let before = owners(&sim);
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    let bookings = sim.drain_bookings();
    assert_eq!(
        booked(&bookings, |p| matches!(
            p,
            BookingPurpose::Rent { late: false, .. }
        )),
        (13, euros(2_184))
    );
    assert_eq!(
        booked(&bookings, |p| matches!(p, BookingPurpose::Utilities { .. })),
        (13, euros(312))
    );
    assert_eq!(owners(&sim) - before, euros(2_184 - 312));
    let expected = Charge {
        due: SimTime::at(7, 8, 0),
        cold: euros(144),
        reduction: Money::ZERO,
        utilities: euros(24),
    };
    for c in sim.contracts().active.values() {
        assert_eq!(c.last_charge, Some(expected));
        assert_eq!((c.arrears, c.overdue_since), (Money::ZERO, None));
        assert_eq!(
            c.stats,
            ContractStats {
                charges: 1,
                on_time: 1,
                charged: euros(168),
                paid: euros(168),
                utilities_paid: euros(24),
                ..ContractStats::default()
            }
        );
    }
    assert_eq!(sim.contracts().counters, RentCounters::default());
    assert_eq!(
        events_of(&mut sim, "a_flat_1"),
        [(
            7,
            RentEventKind::Charged {
                charge: expected,
                paid: euros(168),
                arrears: Money::ZERO
            }
        )]
    );
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Mieten von 0 buchen nichts, auch keine abgelehnte Nullbuchung; die Woche
/// zählt trotzdem als pünktlich.
#[test]
fn zero_rent_books_nothing() {
    let mut reg = registry();
    reg.balance.rent = RentBalance::default();
    let mut sim = mini(&reg);
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    assert!(!sim.drain_bookings().iter().any(|b| matches!(
        b.purpose,
        BookingPurpose::Rent { .. }
            | BookingPurpose::Utilities { .. }
            | BookingPurpose::HousingBenefit { .. }
    )));
    for c in sim.contracts().active.values() {
        assert_eq!((c.stats.charges, c.stats.on_time), (1, 1));
        assert_eq!((c.arrears, c.overdue_since), (Money::ZERO, None));
        assert_eq!(c.last_charge.unwrap().total(), Money::ZERO);
    }
}

/// Der Eigentümer führt die Nebenkosten auch ab, wenn der Mieter nichts zahlt.
/// Kann er nicht, zählt das nur: kein Minus, kein zweiter Versuch.
#[test]
fn utilities_go_to_supplier_even_without_rent() {
    let mut sim = mini_with_broke_tenant();
    let landlord = Party::Account(AccountId::owner("mini", "landlord_a"));
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    let contract = contract_id("mini", "a_flat_4");
    let bookings = sim.drain_bookings();
    let of_contract = |b: &&Booking| {
        matches!(b.purpose, BookingPurpose::Rent { contract: c, .. }
            | BookingPurpose::Utilities { contract: c } if c == contract)
    };
    let own: Vec<&Booking> = bookings.iter().filter(of_contract).collect();
    assert_eq!(own.len(), 1, "keine Mietbuchung über 0 €: {own:?}");
    assert_eq!(own[0].from, landlord);
    assert_eq!(own[0].to, Party::OutsideWorld(FlowCategory::Utilities));
    assert_eq!(own[0].amount, Money::from_euros(24));
    let c = &sim.contracts().active[&contract];
    assert_eq!(c.arrears, Money::from_euros(168));
    assert_eq!(c.stats.utilities_paid, Money::from_euros(24));

    // Niemand zahlt, und die Eigentümer haben nichts.
    let mut reg = registry();
    reg.balance.money.start_balance.owner = Money::ZERO;
    reg.balance.rent.keep_per_member = Money::from_euros(1_000_000);
    let mut sim = mini(&reg);
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    assert_eq!(sim.contracts().counters.utilities_unpaid, 13);
    assert_eq!(sim.ledger().outflow(FlowCategory::Utilities), Money::ZERO);
    let events = events_of(&mut sim, "b_flat_1");
    let amount = Money::from_euros(24);
    assert_eq!(events[1], (7, RentEventKind::UtilitiesUnpaid { amount }));
    rent_at(&mut sim, SimTime::at(8, 8, 0));
    assert_eq!(sim.contracts().counters.utilities_unpaid, 13);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Der Takt arbeitet nur um 08:00: nicht einen Tick daneben, nicht auf dem
/// übrigen 5-Minuten-Raster, und die Wochenmiete kommt nicht vor dem ersten
/// Zahltag der Löhne.
#[test]
fn rent_tick_only_on_grid_at_eight() {
    let mut sim = mini_with_broke_tenant();
    let untouched = sim.contracts().clone();
    rent_at(&mut sim, SimTime::at(0, 8, 0));
    assert_eq!(*sim.contracts(), untouched, "Tag 0 ist kein Zahltag");
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    credit(&mut sim, "a_flat_4", Money::from_euros(50));

    let state = |sim: &SimWorld| (sim.contracts().clone(), sim.ledger().clone());
    let before = state(&sim);
    for at in [
        SimTime::at(7, 8, 0) + 1,
        SimTime::at(7, 8, 5),
        SimTime::at(8, 7, 55),
        SimTime::at(8, 8, 0) + 1,
        SimTime::at(14, 9, 0),
    ] {
        rent_at(&mut sim, at);
        assert_eq!(state(&sim), before, "{at}");
    }
    // Dienstag 08:00: Nachzahlung, aber keine neue Miete.
    rent_at(&mut sim, SimTime::at(8, 8, 0));
    let c = &sim.contracts().active[&contract_id("mini", "a_flat_4")];
    assert_eq!(c.stats.charges, 1);
    assert_eq!(c.arrears, Money::from_euros(118));
}

/// Gezahlt wird nur, was über 150 € je Mitglied liegt. Der Rest wird Rückstand
/// und täglich nachgezahlt, bis er weg ist; in der Kasse bleibt der Rest stehen.
#[test]
fn payment_keeps_the_basic_need_and_arrears_follow_daily() {
    let euros = Money::from_euros;
    let mut sim = mini_with_broke_tenant();
    credit(&mut sim, "a_flat_4", euros(100));
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    assert_eq!(cash(&sim, "a_flat_4"), euros(150));
    let c = contract_mut(&mut sim, "a_flat_4");
    assert_eq!(c.arrears, euros(68));
    assert_eq!(c.overdue_since, Some(SimTime::at(7, 8, 0)));
    assert_eq!((c.stats.on_time, c.stats.late), (0, 1));

    // Ohne neues Geld bucht der nächste Tag nichts.
    sim.drain_bookings();
    rent_at(&mut sim, SimTime::at(8, 8, 0));
    assert!(sim.drain_bookings().is_empty());

    for (day, income, left) in [(9, 30, 38), (10, 100, 0)] {
        credit(&mut sim, "a_flat_4", euros(income));
        rent_at(&mut sim, SimTime::at(day, 8, 0));
        assert_eq!(contract_mut(&mut sim, "a_flat_4").arrears, euros(left));
    }
    assert_eq!(cash(&sim, "a_flat_4"), euros(150 + 62));
    let bookings = sim.drain_bookings();
    let late = |p: &BookingPurpose| matches!(p, BookingPurpose::Rent { late: true, .. });
    assert_eq!(booked(&bookings, late), (2, euros(68)));
    let c = contract_mut(&mut sim, "a_flat_4");
    assert_eq!(c.overdue_since, None);
    assert_eq!(c.stats.paid, euros(168));
    let paid_late: Vec<_> = events_of(&mut sim, "a_flat_4")
        .into_iter()
        .filter(|(_, kind)| matches!(kind, RentEventKind::PaidLate { .. }))
        .collect();
    let kind = |amount, arrears| RentEventKind::PaidLate {
        amount: euros(amount),
        arrears: euros(arrears),
    };
    assert_eq!(paid_late, [(9, kind(30, 38)), (10, kind(38, 0))]);
    assert_eq!(sim.ledger().conservation_gap(), Money::ZERO);
}

/// Der Rest gilt je Mitglied: Von 400 € behält ein Haushalt zu zweit 300 €.
#[test]
fn every_member_keeps_the_basic_need() {
    let euros = Money::from_euros;
    let mut sim = mini_with_override(
        "c_flat_2",
        city_content::HouseholdOverride {
            // Dazu kommen 320 € Rente.
            balance: Some(euros(80)),
            housing_benefit: Some(false),
            ..Default::default()
        },
    );
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    assert_eq!(cash(&sim, "c_flat_2"), euros(300));
    let c = contract_mut(&mut sim, "c_flat_2");
    assert_eq!((c.stats.paid, c.arrears), (euros(100), euros(68)));
}

/// Kette Krankmeldung → Lohnausfall → Miete am selben Zahltag: Fehlt zwei
/// Pendlern ohne Rücklage der ganze Wochenlohn, deckt der Wohnkostenanteil die
/// Miete. Ohne ihn bleibt nur der Grundbedarf, und die Miete wird Rückstand. Ein
/// Lohn genügt für beide.
#[test]
fn wages_lost_to_sickness_reach_the_rent() {
    let euros = Money::from_euros;
    // Kranke, Wohnkostenanteil erlaubt → Lohn, Grundbedarf, Anteil, Rückstand.
    for (sick, housing, [wages, basic, share, arrears]) in [
        (0, false, [1280, 0, 0, 0]),
        (1, false, [640, 0, 0, 0]),
        (2, true, [0, 300, 168, 0]),
        (2, false, [0, 300, 0, 168]),
    ] {
        let mut sim = mini_with_override(
            "b_flat_3",
            city_content::HouseholdOverride {
                balance: Some(Money::ZERO),
                housing_benefit: Some(housing),
                ..Default::default()
            },
        );
        let household = household_id("mini", "b_flat_3");
        for agent in members_of(&sim, household).into_iter().take(sick) {
            let entity = sim.world().resource::<AgentIndex>().0[&agent];
            let days = (0..5).collect();
            let world = sim.world_mut();
            world.entity_mut(entity).insert(SickLeave { days });
        }
        rent_at(&mut sim, SimTime::at(7, 8, 0));
        let ctx = format!("{sick} krank, Anteil {housing}");
        let mut own = sim.drain_bookings();
        own.retain(|b| b.to == Party::Account(AccountId::Household(household)));
        let paid = |pick: fn(&BookingPurpose) -> bool| booked(&own, pick).1;
        let got = [
            paid(|p| matches!(p, BookingPurpose::Wage(_))),
            paid(|p| matches!(p, BookingPurpose::SocialBenefit)),
            paid(|p| matches!(p, BookingPurpose::HousingBenefit { .. })),
        ];
        assert_eq!(got, [wages, basic, share].map(euros), "{ctx}");
        let c = &sim.contracts().active[&contract_id("mini", "b_flat_3")];
        assert_eq!(c.arrears, euros(arrears), "{ctx}");
        assert_eq!(c.stats.on_time, u32::from(arrears == 0), "{ctx}");
        assert_eq!(sim.ledger().conservation_gap(), Money::ZERO, "{ctx}");
    }
}

/// Auch ganz ohne Rücklage reicht in `mini` jedem Haushalt das Einkommen einer
/// Woche für die volle Miete.
#[test]
fn weekly_income_covers_the_rent_of_every_household() {
    let mut reg = registry();
    reg.balance.money.start_balance.household = Money::ZERO;
    let mut sim = mini(&reg);
    for contract in sim.contracts().active.values() {
        let account = AccountId::Household(contract.tenant);
        assert_eq!(sim.ledger().balance(&account), Some(Money::ZERO));
    }
    rent_at(&mut sim, SimTime::at(7, 8, 0));
    let contracts = &sim.contracts().active;
    assert_eq!(contracts.len(), 13);
    for contract in contracts.values() {
        let stats = contract.stats;
        assert_eq!((stats.on_time, stats.late), (1, 0), "{contract:?}");
    }
}

/// Voller Lauf und Lauf mit Ereignissprung gleichen sich rund um den Zahltag
/// und den Tag danach, mit einem Mieter im Rückstand.
#[test]
fn event_jump_equals_full_run_with_arrears() {
    let run = |fast: bool| {
        let mut sim = mini_with_broke_tenant();
        let mut hashes = Vec::new();
        for day in [7, 8] {
            sim.run_until(SimTime::at(day, 7, 50), true);
            for at in [
                SimTime::at(day, 8, 0),
                SimTime::at(day, 8, 0) + 1,
                SimTime::at(day, 8, 10),
            ] {
                sim.run_until(at, fast);
                hashes.push(sim.state_hash());
            }
        }
        (hashes, sim.drain_rent_events(), sim.contracts().clone())
    };
    let (full, jump) = (run(false), run(true));
    assert_eq!(full, jump);
    let arrears = |c: &Contract| c.arrears.is_positive();
    assert_eq!(full.2.active.values().filter(|c| arrears(c)).count(), 1);
    assert!(full.1.len() >= 13, "{:?}", full.1);
}

// ---------------------------------------------------------------------------
// Mahnwesen
// ---------------------------------------------------------------------------

/// Kette eines Mieters, der von 150 € Grundbedarf lebt und nichts ausgibt,
/// Tag für Tag: Mahnung +1, zweite Mahnung +7 mit einmalig 5 % auf den
/// überfälligen Rest, Kündigung +14. An jedem Zahltag tilgt er erst Altes.
#[test]
fn dunning_runs_from_reminder_to_termination() {
    let mut sim = mini_with_broke_tenant();
    for day in 7..=27 {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
    }
    let charge = |day| Charge {
        due: SimTime::at(day, 8, 0),
        cold: Money(14_400),
        reduction: Money::ZERO,
        utilities: Money(2_400),
    };
    let charged = |day, arrears| RentEventKind::Charged {
        charge: charge(day),
        paid: Money::ZERO,
        arrears: Money(arrears),
    };
    let paid_late = |arrears| RentEventKind::PaidLate {
        amount: Money(15_000),
        arrears: Money(arrears),
    };
    let eviction_at = SimTime::at(28, 8, 0);
    assert_eq!(
        events_of(&mut sim, "a_flat_4"),
        [
            (7, charged(7, 16_800)),
            (
                8,
                RentEventKind::Reminder {
                    arrears: Money(16_800)
                }
            ),
            (14, paid_late(1_800)),
            (
                14,
                RentEventKind::SecondReminder {
                    arrears: Money(1_890),
                    fee: Money(90)
                }
            ),
            (14, charged(14, 18_690)),
            (21, paid_late(3_690)),
            (
                21,
                RentEventKind::Terminated {
                    arrears: Money(3_690),
                    eviction_at
                }
            ),
            (21, charged(21, 20_490)),
        ]
    );
    let contracts = sim.contracts();
    let c = &contracts.active[&contract_id("mini", "a_flat_4")];
    assert_eq!(
        c.status,
        ContractStatus::Terminated {
            at: SimTime::at(21, 8, 0),
            eviction_at
        }
    );
    assert_eq!(c.dunning, DunningStage::Terminated);
    assert_eq!(c.overdue_since, Some(SimTime::at(7, 8, 0)));
    assert_eq!((c.stats.fees, c.stats.late), (Money(90), 3));
    assert_eq!(c.arrears, c.stats.charged + c.stats.fees - c.stats.paid);
    assert_eq!(
        contracts.counters,
        RentCounters {
            reminders: 1,
            second_reminders: 1,
            terminations: 1,
            ..RentCounters::default()
        }
    );
    // Niemand sonst ist im Verzug.
    let mut others = contracts.active.values().filter(|o| o.id != c.id);
    assert!(others.all(|o| o.overdue_since.is_none() && o.dunning == DunningStage::None));
}

/// Die Gebühr fällt je Vorgang einmal an, auch wenn der Rückstand danach noch
/// Tage offen bleibt; ein neuer Vorgang kostet wieder.
#[test]
fn second_reminder_fee_once_per_case() {
    let mut sim = mini_with_broke_tenant();
    let id = contract_id("mini", "a_flat_4");
    for day in 7..=20 {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
        let fees = sim.contracts().active[&id].stats.fees;
        assert_eq!(fees, Money(if day < 14 { 0 } else { 90 }), "Tag {day}");
    }
    // Alles beglichen, bevor die Kündigung kommt.
    credit(&mut sim, "a_flat_4", Money(18_690));
    rent_at(&mut sim, SimTime::at(20, 8, 0));
    let c = &sim.contracts().active[&id];
    assert_eq!((c.arrears, c.overdue_since), (Money::ZERO, None));
    assert_eq!(c.dunning, DunningStage::None);
    assert_eq!(sim.contracts().counters.settled, 1);
    assert_eq!(
        events_of(&mut sim, "a_flat_4").last(),
        Some(&(20, RentEventKind::Settled))
    );
    // Tag 21: 150 € in der Kasse, 150 € Grundbedarf, also 18 € Rest. Am
    // Tag 28 ist der getilgt, bevor eine zweite Mahnung kommt.
    for day in 21..=28 {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
    }
    let c = &sim.contracts().active[&id];
    assert_eq!(c.overdue_since, Some(SimTime::at(28, 8, 0)));
    assert_eq!(c.stats.fees, Money(90));
    assert_eq!(sim.contracts().counters.settled, 2);
    // Der dritte Vorgang erreicht die zweite Mahnung wieder.
    contract_mut(&mut sim, "a_flat_4").arrears = Money(100_000);
    for day in 29..=35 {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
    }
    assert_eq!(sim.contracts().counters.second_reminders, 2);
    assert!(sim.contracts().active[&id].stats.fees > Money(90));
}

/// Die Säumnisgebühr rundet kaufmännisch auf den Cent, eine Gebühr von 0
/// ändert den Rückstand nicht.
#[test]
fn fee_rounds_commercially() {
    for (arrears, fee) in [(9, 0), (10, 1), (29, 1), (30, 2), (16_810, 841)] {
        let mut sim = mini_with_broke_tenant();
        let c = contract_mut(&mut sim, "a_flat_4");
        c.arrears = Money(arrears);
        c.overdue_since = Some(SimTime::at(7, 8, 0));
        c.dunning = DunningStage::Reminder;
        rent_at(&mut sim, SimTime::at(15, 8, 0));
        let c = contract_mut(&mut sim, "a_flat_4");
        assert_eq!(c.dunning, DunningStage::SecondReminder);
        assert_eq!(c.stats.fees, Money(fee), "{arrears}");
        assert_eq!(c.arrears, Money(arrears + fee));
    }
}

/// Höchstens eine Stufe je Takt, auch wenn alle Fristen vorbei sind.
#[test]
fn dunning_advances_one_stage_per_tick() {
    let mut sim = mini_with_broke_tenant();
    let c = contract_mut(&mut sim, "a_flat_4");
    c.arrears = Money(100);
    c.overdue_since = Some(SimTime::at(7, 8, 0));
    for (day, stage) in [
        (29, DunningStage::Reminder),
        (30, DunningStage::SecondReminder),
        (31, DunningStage::Terminated),
    ] {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
        assert_eq!(contract_mut(&mut sim, "a_flat_4").dunning, stage);
    }
}

/// Wer jede Woche genau eine Woche zu spät zahlt, bekommt jeden Dienstag eine
/// Mahnung, aber keine zweite und keine Kündigung.
#[test]
fn a_week_late_every_week_is_never_terminated() {
    let mut sim = mini_with_broke_tenant();
    for day in 7..=42 {
        if day % 7 == 0 && day > 7 {
            credit(&mut sim, "a_flat_4", Money::from_euros(18));
        }
        rent_at(&mut sim, SimTime::at(day, 8, 0));
    }
    assert_eq!(
        sim.contracts().counters,
        RentCounters {
            reminders: 5,
            settled: 5,
            ..RentCounters::default()
        }
    );
    let c = &sim.contracts().active[&contract_id("mini", "a_flat_4")];
    assert_eq!((c.status, c.stats.late), (ContractStatus::Active, 6));
}

/// Zahlung am Kündigungstag wendet die Kündigung ab. Danach nicht mehr: Der
/// Rückstand sinkt auf 0, die Kündigung und ihr Datum bleiben, und die Miete
/// läuft bis zum Auszug weiter (hier mit zwei Wochen Frist).
#[test]
fn rent_continues_after_termination() {
    let id = contract_id("mini", "a_flat_4");
    let until_day_20 = || {
        let mut sim = mini_with_broke_tenant();
        for day in 7..=20 {
            rent_at(&mut sim, SimTime::at(day, 8, 0));
        }
        sim
    };
    let mut saved = until_day_20();
    credit(&mut saved, "a_flat_4", Money::from_euros(500));
    rent_at(&mut saved, SimTime::at(21, 8, 0));
    let contracts = saved.contracts();
    assert_eq!(contracts.active[&id].status, ContractStatus::Active);
    let counters = contracts.counters;
    assert_eq!((counters.settled, counters.terminations), (1, 0));

    let mut sim = until_day_20();
    let mut rules = sim.world_mut().resource_mut::<RentRules>();
    rules.rent.eviction_after_days = 14;
    rent_at(&mut sim, SimTime::at(21, 8, 0));
    let status = sim.contracts().active[&id].status;
    assert_eq!(status.moves_out_at(), Some(SimTime::at(35, 8, 0)));
    credit(&mut sim, "a_flat_4", Money::from_euros(1_000));
    sim.drain_rent_events();
    rent_at(&mut sim, SimTime::at(22, 8, 0));
    rent_at(&mut sim, SimTime::at(28, 8, 0));
    let c = &sim.contracts().active[&id];
    assert_eq!((c.arrears, c.status), (Money::ZERO, status));
    assert_eq!(c.dunning, DunningStage::Terminated);
    assert_eq!((c.stats.charges, c.stats.on_time), (4, 1));
    assert_eq!(sim.contracts().counters.settled, 0);
    assert!(
        !events_of(&mut sim, "a_flat_4")
            .iter()
            .any(|(_, kind)| *kind == RentEventKind::Settled)
    );
}

// ---------------------------------------------------------------------------
// Auszug und Vertragsende
// ---------------------------------------------------------------------------

/// Ereignis `Ended` des Vertrags von `unit`.
fn ended_event(sim: &mut SimWorld, unit: &str) -> RentEventKind {
    let id = contract_id("mini", unit);
    let mut events = sim.drain_rent_events();
    events.retain(|e| e.contract == id && matches!(e.kind, RentEventKind::Ended { .. }));
    assert_eq!(events.len(), 1, "{events:?}");
    events.remove(0).kind
}

fn members_of(sim: &SimWorld, household: HouseholdId) -> Vec<AgentId> {
    let mut members = sim.world().resource::<Households>().0[&household]
        .members
        .clone();
    members.sort_unstable();
    members
}

/// Räumung an einem Zahltag bei 100 €, 288 € und 400 € Rückstand und ohne: Die
/// Kaution deckt den Rückstand, der Rest geht in die Kasse und mit ihr als
/// „Wegzug“ hinaus, der Fehlbetrag wird abgeschrieben. Keine neue Miete, keine
/// Nullbuchung, und die Kasse zahlt nicht für den Rückstand.
#[test]
fn eviction_settles_deposit_arrears_and_rest() {
    let euros = Money::from_euros;
    let id = contract_id("mini", "a_flat_4");
    let household = household_id("mini", "a_flat_4");
    let monday = SimTime::at(7, 8, 0);
    for (arrears, from_deposit, refund, written_off) in [
        (0, 0, 288, 0),
        (100, 100, 188, 0),
        (288, 288, 0, 0),
        (400, 288, 0, 112),
    ] {
        let mut sim = mini_with_broke_tenant();
        let members = members_of(&sim, household);
        credit(&mut sim, "a_flat_4", euros(500));
        let contract = contract_mut(&mut sim, "a_flat_4");
        // Belastet und offen, damit die Summen des Vertrags aufgehen.
        contract.arrears = euros(arrears);
        contract.stats.charged = euros(arrears);
        let landlord = Party::Account(contract.landlord.clone());
        assert!(sim.force_eviction_for_test(id, monday));
        sim.drain_bookings();
        rent_at(&mut sim, monday);

        assert_moved_out(&mut sim, household, &members);
        let contract = &sim.contracts().ended[&id];
        assert_eq!(contract.ended, Some((monday, EndCause::Eviction)));
        assert_eq!(contract.stats.from_deposit, euros(from_deposit));
        assert_eq!(contract.stats.written_off, euros(written_off));
        assert_eq!(contract.stats.charges, 0);
        // Grundbedarf aus demselben Takt, dann Verrechnung vor Erstattung vor
        // Wegzug.
        let tenant = AccountId::Household(household);
        let own: Vec<_> = sim
            .drain_bookings()
            .into_iter()
            .filter(|b| {
                let party = Party::Account(tenant.clone());
                let deposit = Party::Account(AccountId::RentDeposit(id));
                b.from == party || b.to == party || b.from == deposit
            })
            .map(|b| {
                assert_eq!(b.result, Ok(()));
                (b.purpose, b.to, b.amount)
            })
            .collect();
        let mut expected = vec![(
            BookingPurpose::SocialBenefit,
            Party::Account(tenant.clone()),
            euros(150),
        )];
        if from_deposit > 0 {
            expected.push((
                BookingPurpose::RentDepositSettlement { contract: id },
                landlord,
                euros(from_deposit),
            ));
        }
        if refund > 0 {
            expected.push((
                BookingPurpose::RentDepositRefund { contract: id },
                Party::Account(tenant),
                euros(refund),
            ));
        }
        expected.push((
            BookingPurpose::MovingAway,
            Party::OutsideWorld(FlowCategory::MovingAway),
            euros(500 + 150 + refund),
        ));
        assert_eq!(own, expected, "Rückstand {arrears} €");
        assert_eq!(
            ended_event(&mut sim, "a_flat_4"),
            RentEventKind::Ended {
                cause: EndCause::Eviction,
                household,
                members,
                arrears: euros(arrears),
                from_deposit: euros(from_deposit),
                refund: euros(refund),
                written_off: euros(written_off),
            }
        );
    }
}

/// Die ganze Kette mit den Fristen des Plans, gezählt ab der ersten Fälligkeit:
/// Belastung Tag 0, Mahnung 1, zweite Mahnung 7, Kündigung 14, Räumung 21.
/// Danach ist die Wohnung ohne Vertrag, und die übrigen zahlen weiter.
#[test]
fn dunning_chain_follows_plan_deadlines() {
    let mut sim = mini_with_broke_tenant();
    let mut rules = sim.world_mut().resource_mut::<MoneyRules>();
    rules.0.wages.first_payment_week = 0;
    let household = household_id("mini", "a_flat_4");
    let members = members_of(&sim, household);
    // 150 € Grundbedarf sind der Rest, der stehen bleibt: Sonst tilgte er.
    let mut stages = Vec::new();
    for day in 0..=28 {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
        if day % 7 == 0 && day < 21 {
            let account = AccountId::Household(household);
            test_support::drain_household(&mut sim, &account);
        }
    }
    for (day, kind) in events_of(&mut sim, "a_flat_4") {
        stages.push(match kind {
            RentEventKind::Charged { .. } => (day, "Belastung"),
            RentEventKind::Reminder { .. } => (day, "Mahnung"),
            RentEventKind::SecondReminder { .. } => (day, "zweite Mahnung"),
            RentEventKind::Terminated { .. } => (day, "Kündigung"),
            RentEventKind::Ended { .. } => (day, "Räumung"),
            other => panic!("Tag {day}: {other:?}"),
        });
    }
    assert_eq!(
        stages,
        [
            (0, "Belastung"),
            (1, "Mahnung"),
            (7, "zweite Mahnung"),
            (7, "Belastung"),
            (14, "Kündigung"),
            (14, "Belastung"),
            (21, "Räumung"),
        ]
    );
    assert_moved_out(&mut sim, household, &members);
    let contracts = sim.contracts();
    assert_eq!((contracts.active.len(), contracts.ended.len()), (12, 1));
    assert!(contracts.active.values().all(|c| c.stats.on_time == 5));
    // 3 × 168 € und 5 % von 168 €, davon 288 € aus der Kaution.
    let stats = contracts.ended[&contract_id("mini", "a_flat_4")].stats;
    assert_eq!(stats.written_off, Money(50_400 + 840 - 28_800));
}

/// Nach der Kündigung hilft keine Zahlung mehr: Der Rückstand ist weg, geräumt
/// wird trotzdem, und die Kaution kommt ganz zurück.
#[test]
fn payment_after_termination_does_not_stop_eviction() {
    let mut sim = mini_with_broke_tenant();
    let household = household_id("mini", "a_flat_4");
    let members = members_of(&sim, household);
    for day in 7..=28 {
        if day == 22 {
            credit(&mut sim, "a_flat_4", Money::from_euros(1_000));
        }
        rent_at(&mut sim, SimTime::at(day, 8, 0));
    }
    assert_moved_out(&mut sim, household, &members);
    let contract = &sim.contracts().ended[&contract_id("mini", "a_flat_4")];
    assert_eq!(
        contract.ended,
        Some((SimTime::at(28, 8, 0), EndCause::Eviction))
    );
    assert_eq!(contract.stats.charges, 3);
    assert_eq!(contract.stats.from_deposit, Money::ZERO);
    let RentEventKind::Ended { refund, .. } = ended_event(&mut sim, "a_flat_4") else {
        unreachable!()
    };
    assert_eq!(refund, Money::from_euros(288));
}

/// Wird das letzte Mitglied einzeln entfernt, endet der Vertrag mit, vorher
/// nicht. Danach zahlt und schuldet der Haushalt nichts.
#[test]
fn dissolving_household_ends_contract() {
    let mut sim = mini(&registry());
    let id = contract_id("mini", "b_flat_5");
    let household = household_id("mini", "b_flat_5");
    let members = members_of(&sim, household);
    let rest = cash(&sim, "b_flat_5");
    assert!(sim.despawn_agent(members[1]));
    assert!(sim.contracts().active.contains_key(&id));
    assert!(sim.contracts().ended.is_empty());

    contract_mut(&mut sim, "b_flat_5").arrears = Money::from_euros(20);
    contract_mut(&mut sim, "b_flat_5").stats.charged = Money::from_euros(20);
    assert!(sim.despawn_agent(members[0]));
    assert_moved_out(&mut sim, household, &members);
    let contract = &sim.contracts().ended[&id];
    assert_eq!(contract.ended, Some((sim.now(), EndCause::Dissolved)));
    assert_eq!(
        sim.ledger().outflow(FlowCategory::MovingAway),
        rest + Money::from_euros(268)
    );
    assert_eq!(
        ended_event(&mut sim, "b_flat_5"),
        RentEventKind::Ended {
            cause: EndCause::Dissolved,
            household,
            members: Vec::new(),
            arrears: Money::from_euros(20),
            from_deposit: Money::from_euros(20),
            refund: Money::from_euros(268),
            written_off: Money::ZERO,
        }
    );

    for day in [7, 8, 14] {
        rent_at(&mut sim, SimTime::at(day, 8, 0));
    }
    assert_eq!(sim.contracts().ended[&id].stats.charges, 0);
    assert_eq!(contract_mut(&mut sim, "a_flat_1").stats.on_time, 2);
    assert_moved_out(&mut sim, household, &members);
}

/// Auch ein Haushalt ohne Vertrag kann ausziehen; ein unbekannter tut nichts.
#[test]
fn move_out_without_contract() {
    let reg = registry();
    let mut sim = mini(&reg);
    let tenant = move_into_player_flat(&mut sim, &reg, 1);
    sim.run_until(SimTime::at(0, 9, 0), true);
    let before = sim.contracts().clone();
    let now = sim.now();
    let rest = sim.ledger().balance(&AccountId::Household(tenant)).unwrap();
    move_out(sim.world_mut(), tenant, EndCause::Eviction, now);
    assert_moved_out(&mut sim, tenant, &[AgentId(1)]);
    assert_eq!(*sim.contracts(), before);
    assert!(sim.drain_rent_events().is_empty());
    assert_eq!(sim.ledger().outflow(FlowCategory::MovingAway), rest);

    let hash = sim.state_hash();
    move_out(sim.world_mut(), tenant, EndCause::Eviction, now);
    assert_eq!(sim.state_hash(), hash);
}

/// Eine Wohnung oder ein Laden ohne Leute hat keinen Melder mehr: Der offene
/// Defekt bleibt, steht aber nicht mehr zum Melden an. Bei Räumung, Auflösung
/// und wenn das letzte Personal eines Ladens geht.
#[test]
fn vacated_unit_leaves_reporter_index() {
    let reg = registry();
    let mut sim = mini(&reg);
    let unit_nr = |sim: &SimWorld, unit: &str| {
        let units = sim.world().resource::<UnitIndex>();
        let key = format!("mini/{unit}");
        units.keys.iter().position(|k| k.0 == key).unwrap() as u32
    };
    let check = |sim: &mut SimWorld, unit: &str, object: &str, leave: &dyn Fn(&mut SimWorld)| {
        let nr = unit_nr(sim, unit);
        let object = object_id("mini", object);
        assert!(sim.fail_object_for_test(object));
        let defect = sim.defects().open_at(object).unwrap().id;
        assert!(sim.defects().unreported[&nr].contains(&defect), "{unit}");
        leave(sim);
        let units = sim.world().resource::<UnitIndex>().clone();
        assert!(!units.with_reporter.contains(&nr), "{unit}");
        assert!(!sim.defects().unreported.contains_key(&nr), "{unit}");
        assert_eq!(sim.defects().open_at(object).unwrap().id, defect);
        let rebuilt = crate::maintenance::units_with_reporter(sim.world_mut());
        assert_eq!(units.with_reporter, rebuilt);
    };
    check(&mut sim, "b_flat_5", "b_flat_5_radiator", &|sim| {
        let now = sim.now();
        let household = household_id("mini", "b_flat_5");
        move_out(sim.world_mut(), household, EndCause::Eviction, now);
    });
    check(&mut sim, "b_flat_1", "b_flat_1_radiator", &|sim| {
        for member in members_of(sim, household_id("mini", "b_flat_1")) {
            assert!(sim.despawn_agent(member));
        }
    });
    let floor = reg.place_id("mini", "bakery_shop").unwrap();
    let staff = |sim: &SimWorld| -> Vec<AgentId> {
        let staff = sim.world().resource::<crate::goods::BusinessStaff>();
        staff.at(floor).collect()
    };
    let (last, others) = staff(&sim)
        .split_first()
        .map(|(a, b)| (*a, b.to_vec()))
        .unwrap();
    for other in others {
        assert!(sim.despawn_agent(other));
    }
    check(&mut sim, "bakery", "bakery_oven_1", &|sim| {
        assert!(sim.despawn_agent(last));
    });
}

/// Zieht ein Haushalt mitten in der Haushaltsaufgabe aus, wird sie nicht noch
/// an das andere Mitglied verteilt. Die Gegenprobe bricht denselben Einkauf
/// ohne Auszug ab: Dann geschieht genau das.
#[test]
fn move_out_does_not_reassign_chores() {
    use crate::household::{ChoreStatus, HouseholdChores};
    let reg = test_support::household_registry(&["unemployed", "unemployed"], 30);
    let shopping = || {
        let mut sim = test_support::household_world(&reg, 11);
        let (household, members) = household_members(&sim);
        loop {
            assert!(sim.now() < SimTime::at(0, 17, 0), "niemand kauft ein");
            let next = sim.now() + 1;
            sim.run_until(next, true);
            let chores = sim.world().resource::<HouseholdChores>();
            if let Some(ChoreStatus::InProgress { agent, .. }) =
                chores.active(household).map(|c| c.status)
            {
                return (sim, household, members, agent);
            }
        }
    };
    let moved = |sim: &SimWorld| {
        let counters = &sim.world().resource::<HouseholdChores>().counters;
        let sum = |map: &BTreeMap<_, u64>| map.values().sum::<u64>();
        sum(&counters.reassigned) + sum(&counters.opened)
    };

    let (mut sim, household, members, _) = shopping();
    let (before, now) = (moved(&sim), sim.now());
    move_out(sim.world_mut(), household, EndCause::Eviction, now);
    assert_eq!(moved(&sim), before);
    assert_moved_out(&mut sim, household, &members);

    let (mut sim, _, _, shopper) = shopping();
    let home = place(&sim, "apt_1_living");
    assert!(sim.park_agent_for_test(shopper, home, SimTime::at(0, 23, 0)));
    assert_eq!(moved(&sim), before + 1, "die Gegenprobe verteilt neu");
}

/// Testviertel mit einem Haushalt aus zwei Arbeitslosen und einer Miete von
/// 366 € je Woche.
fn expensive_registry() -> Registry {
    let mut reg = test_support::household_registry(&["unemployed", "unemployed"], 30);
    reg.balance.rent.cold_cents_per_sqm = 1_500;
    reg
}

/// Welt dazu, ohne Wohnkostenanteil und mit leerer Kasse zu Beginn: Der
/// Haushalt kann seine Miete nicht zahlen.
fn unaffordable_flat(reg: &Registry) -> SimWorld {
    let mut sim = test_support::household_world(reg, 11);
    let (household, _) = household_members(&sim);
    test_support::drain_household(&mut sim, &AccountId::Household(household));
    let mut contracts = sim.world_mut().resource_mut::<Contracts>();
    for contract in contracts.active.values_mut() {
        contract.housing_benefit = false;
    }
    sim
}

/// Zustand zu den Zeiten `at`, dazu Verträge und Ereignisse am Ende.
fn trace(
    mut sim: SimWorld,
    at: &[SimTime],
    fast: bool,
) -> (Vec<u64>, Contracts, Vec<(SimTime, RentEventKind)>) {
    let mut hashes = Vec::new();
    for &t in at {
        sim.run_until(t, fast);
        hashes.push(sim.state_hash());
    }
    let events = sim.drain_rent_events();
    let events = events.into_iter().map(|e| (e.at, e.kind)).collect();
    (hashes, sim.contracts().clone(), events)
}

/// Um Mitternacht, um 08:00 vor und nach dem Miettakt und um 10:00, für die
/// Tage `0..days`.
fn checkpoints(days: u64) -> Vec<SimTime> {
    (0..days)
        .flat_map(|d| {
            let eight = SimTime::at(d, 8, 0);
            [
                SimTime::at(d, 0, 0),
                eight,
                eight + 1,
                SimTime::at(d, 10, 0),
            ]
        })
        .collect()
}

/// Der einzige Vertrag endete mit der Räumung um `at`; davor gab es jede
/// Mahnstufe genau einmal.
fn assert_evicted(contracts: &Contracts, events: &[(SimTime, RentEventKind)], at: SimTime) {
    assert!(contracts.active.is_empty());
    let ended: Vec<_> = contracts.ended.values().map(|c| c.ended).collect();
    assert_eq!(ended, [Some((at, EndCause::Eviction))]);
    let counters = contracts.counters;
    assert_eq!((counters.reminders, counters.second_reminders), (1, 1));
    assert_eq!((counters.terminations, counters.settled), (1, 0));
    let (last, kind) = events.last().unwrap();
    assert_eq!(*last, at);
    assert!(
        matches!(kind, RentEventKind::Ended { members, .. } if members.len() == 2),
        "{kind:?}"
    );
}

/// Voller Lauf und Lauf mit Ereignissprung sind über die ganze Kette bis nach
/// der Räumung gleich, hier mit Fristen von 1, 2, 3 und 2 Tagen.
#[test]
fn rent_fast_path_matches_full_run() {
    let mut reg = expensive_registry();
    reg.balance.money.wages.first_payment_week = 0;
    let rent = &mut reg.balance.rent;
    rent.second_reminder_after_days = 2;
    rent.termination_after_days = 3;
    rent.eviction_after_days = 2;
    let world = || unaffordable_flat(&reg);
    let at = checkpoints(6);
    let fast = trace(world(), &at, true);
    assert_evicted(&fast.1, &fast.2, SimTime::at(5, 8, 0));
    assert_eq!(fast, trace(world(), &at, false));
}

/// Wie `rent_fast_path_matches_full_run`, mit den Fristen des Plans über 29
/// Tage: erster Zahltag Tag 7, Räumung Tag 28 um 08:00. Der volle Lauf rechnet
/// rund 5 Mio. Ticks, deshalb nur im Release (CI-Schritt „Miete, Langlauf“).
#[test]
#[cfg_attr(debug_assertions, ignore = "nur im Release-Profil")]
fn rent_long_run_fast_path_matches_full_run() {
    let reg = expensive_registry();
    let world = || unaffordable_flat(&reg);
    let at = checkpoints(29);
    let fast = trace(world(), &at, true);
    assert_evicted(&fast.1, &fast.2, SimTime::at(28, 8, 0));
    let charged =
        |(_, kind): &&(SimTime, RentEventKind)| matches!(kind, RentEventKind::Charged { .. });
    assert_eq!(fast.2.iter().filter(charged).count(), 3);
    assert_eq!(fast, trace(world(), &at, false));
}

/// Fast das ganze Viertel wird im selben Takt geräumt, mitten am Morgen und mit
/// allem Personal, das dort wohnt: Von keinem Haushalt bleibt etwas, der letzte
/// lebt weiter, und voller Lauf und Ereignissprung sind bis zum Mittag gleich.
#[test]
fn many_evictions_in_one_tick() {
    let eight = SimTime::at(1, 8, 0);
    let run = |fast: bool| {
        let mut sim = mini(&registry());
        let mut leaving: Vec<(ContractId, HouseholdId)> = Vec::new();
        for (id, contract) in &sim.contracts().active {
            leaving.push((*id, contract.tenant));
        }
        let (_, staying) = leaving.pop().unwrap();
        assert!(leaving.len() > 10);
        let households: Vec<_> = leaving
            .iter()
            .map(|&(id, tenant)| {
                assert!(sim.force_eviction_for_test(id, eight));
                (tenant, members_of(&sim, tenant))
            })
            .collect();
        sim.run_until(eight, fast);
        let busy = sim
            .world_mut()
            .query::<&CurrentTask>()
            .iter(sim.world())
            .count();
        assert!(busy > 10, "{busy} mit Task");
        sim.drain_task_events();
        let mut hashes = Vec::new();
        for at in [eight + 1, SimTime::at(1, 9, 0), SimTime::at(1, 12, 0)] {
            sim.run_until(at, fast);
            hashes.push(sim.state_hash());
            for (household, members) in &households {
                assert_moved_out(&mut sim, *household, members);
            }
        }
        let left: Vec<_> = sim.world().resource::<Households>().0.keys().collect();
        assert_eq!(left, [&staying]);
        assert_eq!(sim.contracts().ended.len(), households.len());
        (hashes, sim.drain_task_events())
    };
    assert_eq!(run(true), run(false));
}

/// Notiz 0107: Wer Miete schuldet, erfüllt `NoRentArrears` nicht, und nur die Kneipe verlangt das.
#[test]
fn who_owes_rent_skips_the_pub() {
    let reg = registry();
    let mut sim = mini(&reg);
    let id = contract_id("mini", "a_flat_1");
    let tenant = sim.contracts().active[&id].tenant;
    let member = sim.world().resource::<Households>().0[&tenant].members[0];
    let agent = sim.world().resource::<AgentIndex>().0[&member];
    assert!(!owes_rent(sim.world(), agent));
    let condition = [city_content::TaskCondition::NoRentArrears];
    let holds =
        |sim: &SimWorld| crate::ai::task_conditions_hold_in_world(sim.world(), agent, &condition);
    assert!(holds(&sim));
    let mut contracts = sim.world_mut().resource_mut::<Contracts>();
    contracts.active.get_mut(&id).unwrap().arrears = Money(1);
    assert!(owes_rent(sim.world(), agent) && !holds(&sim));

    let asks = |t: &&city_content::TaskDef| t.conditions.contains(&condition[0]);
    let tasks = reg.tasks.values().filter(asks);
    let ids: Vec<&str> = tasks.map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["pub.drink", "pub.meal"]);
}
