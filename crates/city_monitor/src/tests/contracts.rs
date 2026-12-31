use crate::buildings::ChainKind;
use crate::contracts::*;
use city_core::{AgentId, ContractId, HouseholdId, Money, SimTime};
use city_sim::maintenance::UnitKey;
use city_sim::{
    AccountId, Charge, Contract, ContractStats, ContractStatus, DunningStage, EndCause,
    RentEventKind,
};

fn cents(cents: i64) -> Money {
    Money::from_cents(cents)
}

/// Ungekündigter Vertrag ohne Rückstand über `x/<unit>`.
fn contract(unit: &str) -> Contract {
    Contract {
        id: ContractId(7),
        unit: UnitKey(format!("x/{unit}")),
        tenant: HouseholdId(1),
        landlord: AccountId::Owner("x/landlord".into()),
        cold_rent: cents(14_400),
        utilities: cents(2_400),
        deposit: cents(28_800),
        start: SimTime::ZERO,
        housing_benefit: true,
        status: ContractStatus::Active,
        arrears: Money::ZERO,
        overdue_since: None,
        dunning: DunningStage::None,
        last_charge: None,
        paid_until: None,
        stats: ContractStats::default(),
        ended: None,
    }
}

fn row(contract: &Contract) -> ContractRow {
    contract_row(contract, ContractContext::default())
}

/// Jede Mahnstufe, jede Kündigung und jedes Ende steht mit Text, Datum und
/// Betrag in der Zeile.
#[test]
fn contract_row_shows_every_stage() {
    let at = |day| SimTime::at(day, 8, 0);
    let quiet = contract("a");
    let context = ContractContext {
        building: "Haus X".into(),
        tenants: vec![(AgentId(3), "Eva Test".into(), true)],
        satisfaction_milli: Some(63_570),
    };
    let shown = contract_row(&quiet, context);
    assert_eq!(
        shown,
        ContractRow {
            id: ContractId(7),
            unit: UnitKey("x/a".into()),
            building: "Haus X".into(),
            tenants: vec![(AgentId(3), "Eva Test".into(), true)],
            landlord: "x/landlord".into(),
            cold: cents(14_400),
            utilities: cents(2_400),
            deposit: cents(28_800),
            last_charge: None,
            arrears: Money::ZERO,
            overdue_since: None,
            dunning: DunningStage::None,
            notice: None,
            end: None,
            satisfaction_milli: Some(63_570),
        }
    );
    assert_eq!(satisfaction_text(63_570), "63,5");
    assert_eq!(satisfaction_text(24_999), "24,9");

    // Mahnstufen mit Rückstand und der letzten Belastung samt Minderung.
    let charge = Charge {
        due: at(7),
        cold: cents(14_400),
        reduction: cents(5_760),
        utilities: cents(2_400),
    };
    for (stage, label) in [
        (DunningStage::None, "–"),
        (DunningStage::Reminder, "1. Mahnung"),
        (DunningStage::SecondReminder, "2. Mahnung"),
        (DunningStage::Terminated, "gekündigt"),
    ] {
        let late = row(&Contract {
            dunning: stage,
            arrears: charge.total(),
            overdue_since: Some(at(7)),
            last_charge: Some(charge),
            ..quiet.clone()
        });
        assert_eq!((late.dunning, dunning_label(stage)), (stage, label));
        assert_eq!(
            (late.arrears, late.overdue_since),
            (cents(11_040), Some(at(7)))
        );
        assert_eq!(late.last_charge, Some(charge));
    }

    // Kündigungen.
    let terminated = ContractStatus::Terminated {
        at: at(21),
        eviction_at: at(28),
    };
    let by_tenant = ContractStatus::NoticeByTenant {
        at: SimTime::at(11, 4, 35),
        moves_out_at: at(18),
    };
    for (status, by, notice, moves_out) in [
        (
            terminated,
            NoticeBy::Landlord,
            "Vermieter, Tag 22 08:00",
            "Räumung Tag 29 08:00",
        ),
        (
            by_tenant,
            NoticeBy::Tenant,
            "Mieter, Tag 12 04:35",
            "Auszug Tag 19 08:00",
        ),
    ] {
        let given = row(&Contract {
            status,
            ..quiet.clone()
        });
        let shown = given.notice.unwrap();
        assert_eq!(shown.by, by);
        assert_eq!(Some(shown.moves_out_at), status.moves_out_at());
        assert_eq!(notice_text(&shown), notice);
        assert_eq!(moves_out_text(&shown), moves_out);
    }

    // Vertragsende: Der Rückstand kommt aus der Abrechnung.
    for (cause, label) in [
        (EndCause::Eviction, "geräumt"),
        (EndCause::Dissolved, "aufgelöst"),
        (EndCause::TenantNotice, "ausgezogen"),
    ] {
        let ended = row(&Contract {
            status: terminated,
            dunning: DunningStage::Terminated,
            stats: ContractStats {
                from_deposit: cents(28_800),
                written_off: cents(2_060),
                ..ContractStats::default()
            },
            ended: Some((at(28), cause)),
            ..quiet.clone()
        });
        assert_eq!(end_label(cause), label);
        assert_eq!(ended.arrears, cents(30_860));
        assert_eq!(ended.dunning, DunningStage::Terminated);
        assert_eq!(
            ended.end,
            Some(ContractEnd {
                at: at(28),
                cause,
                from_deposit: cents(28_800),
                written_off: cents(2_060),
            })
        );
    }
}

/// Oben steht, was zuerst Aufmerksamkeit braucht; die Summen zählen nur
/// laufende Verträge.
#[test]
fn contracts_sort_by_urgency() {
    let at = |day| SimTime::at(day, 8, 0);
    let with = |unit: &str, dunning, arrears, status| {
        row(&Contract {
            dunning,
            arrears: cents(arrears),
            status,
            ..contract(unit)
        })
    };
    let evicted_on = |day| ContractStatus::Terminated {
        at: at(day - 7),
        eviction_at: at(day),
    };
    let leaves_on = |day| ContractStatus::NoticeByTenant {
        at: at(day - 7),
        moves_out_at: at(day),
    };
    let (none, first, second) = (
        DunningStage::None,
        DunningStage::Reminder,
        DunningStage::SecondReminder,
    );
    let running = ContractStatus::Active;
    let active = vec![
        with("quiet_b", none, 0, running),
        with("quiet_a", none, 0, running),
        with("late", none, 900, running),
        with("first_small", first, 100, running),
        with("first_large", first, 5_000, running),
        with("second", second, 50, running),
        with("evicted", DunningStage::Terminated, 30_000, evicted_on(28)),
        with("leaves", none, 0, leaves_on(20)),
    ];
    let ended = |unit: &str, day| {
        row(&Contract {
            ended: Some((at(day), EndCause::Eviction)),
            stats: ContractStats {
                written_off: cents(400),
                ..ContractStats::default()
            },
            ..contract(unit)
        })
    };
    let view = arrange(
        active,
        vec![ended("old", 28), ended("new_b", 35), ended("new_a", 35)],
    );
    let units = |rows: &[ContractRow]| -> Vec<String> {
        let keys = rows.iter().map(|r| r.unit.0.trim_start_matches("x/"));
        keys.map(str::to_owned).collect()
    };
    assert_eq!(
        units(&view.active),
        [
            "leaves",
            "evicted",
            "second",
            "first_large",
            "first_small",
            "late",
            "quiet_a",
            "quiet_b",
        ]
    );
    assert_eq!(units(&view.ended), ["new_a", "new_b", "old"]);
    assert_eq!(
        view.summary,
        ContractsSummary {
            active: 8,
            noticed: 2,
            in_arrears: 5,
            arrears: cents(36_050),
            ended: 3,
        }
    );
}

/// Texte der Kette. Eine voll und ungemindert gezahlte Miete steht nicht
/// darin.
#[test]
fn rent_events_as_text() {
    let at = |day| SimTime::at(day, 8, 0);
    let name = |id: AgentId| format!("Nr. {}", id.raw());
    let charged = |reduction, paid, arrears| RentEventKind::Charged {
        charge: Charge {
            due: at(7),
            cold: cents(14_400),
            reduction: cents(reduction),
            utilities: cents(2_400),
        },
        paid: cents(paid),
        arrears: cents(arrears),
    };
    assert!(!is_notable(&charged(0, 16_800, 0)));
    // Alter Rückstand allein macht die Miete nicht auffällig.
    assert!(!is_notable(&charged(0, 16_800, 500)));
    let ended = |cause, members: &[u32], from_deposit, refund, written_off| RentEventKind::Ended {
        cause,
        household: HouseholdId(1),
        members: members.iter().map(|&id| AgentId(id)).collect(),
        arrears: cents(from_deposit + written_off),
        from_deposit: cents(from_deposit),
        refund: cents(refund),
        written_off: cents(written_off),
    };
    use ChainKind::{Dunning, MoveOut, Notice, Rent};
    for (event, kind, text) in [
        (
            charged(0, 0, 16_800),
            Rent,
            "Miete: 0,00 € von 168,00 € gezahlt, Rückstand 168,00 €",
        ),
        (
            charged(5_760, 11_040, 0),
            Rent,
            "Miete um 57,60 € gemindert",
        ),
        (
            charged(5_760, 1_000, 10_040),
            Rent,
            "Miete um 57,60 € gemindert; Miete: 10,00 € von 110,40 € gezahlt, \
             Rückstand 100,40 €",
        ),
        (
            RentEventKind::PaidLate {
                amount: cents(10_200),
                arrears: cents(6_600),
            },
            Rent,
            "102,00 € nachgezahlt, Rückstand 66,00 €",
        ),
        (
            RentEventKind::UtilitiesUnpaid {
                amount: cents(2_400),
            },
            Rent,
            "Eigentümer kann die Nebenkosten nicht abführen (24,00 €)",
        ),
        (
            RentEventKind::Reminder {
                arrears: cents(16_800),
            },
            Dunning,
            "1. Mahnung, Rückstand 168,00 €",
        ),
        (
            RentEventKind::SecondReminder {
                arrears: cents(6_930),
                fee: cents(330),
            },
            Dunning,
            "2. Mahnung, Gebühr 3,30 €, Rückstand 69,30 €",
        ),
        (RentEventKind::Settled, Dunning, "Rückstand beglichen"),
        (
            RentEventKind::Reinstated,
            Dunning,
            "Rückstand beglichen, Kündigung vom Tisch",
        ),
        (
            RentEventKind::Terminated {
                arrears: cents(14_060),
                eviction_at: at(28),
            },
            Notice,
            "Kündigung durch den Vermieter, Rückstand 140,60 €, Räumung Tag 29 08:00",
        ),
        (
            RentEventKind::NoticeByTenant {
                satisfaction_milli: 12_345,
                moves_out_at: at(18),
            },
            Notice,
            "Kündigung durch den Mieter (Zufriedenheit 12,3), Auszug Tag 19 08:00",
        ),
        (
            ended(EndCause::Eviction, &[4, 5], 28_800, 0, 2_060),
            MoveOut,
            "geräumt: Nr. 4, Nr. 5; 288,00 € aus der Kaution; 20,60 € abgeschrieben",
        ),
        (
            ended(EndCause::TenantNotice, &[4], 0, 28_800, 0),
            MoveOut,
            "ausgezogen: Nr. 4; 288,00 € Kaution zurück",
        ),
        (
            ended(EndCause::Dissolved, &[], 0, 0, 0),
            MoveOut,
            "aufgelöst",
        ),
    ] {
        assert!(is_notable(&event), "{event:?}");
        assert_eq!(rent_text(&event, &name), (kind, text.into()));
    }
}
