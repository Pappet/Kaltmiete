//! Miete im Content (Issue #55, Notiz 0031): Abschnitt `rent`, Kaltmiete aus
//! der Fläche, Ladefehler und die Warnungen des Validators am ausgelieferten
//! Viertel `mini`.

use city_content::{
    BalanceDef, ContentValidator, DistrictDef, Finding, MAX_WEEKLY_RENT, Occupancy, RentBalance,
    Rule, Severity, UnitDef, cold_rent,
};
use city_core::Money;
use std::path::{Path, PathBuf};

fn content_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")
}

/// Bereich der Befunde einer Variante von `mini` (siehe [`add_variant`]).
const VARIANT: &str = "Viertel `mini_x`";

/// Fügt `mini` als Viertel `mini_x` mit der Änderung `change` hinzu. Das
/// ausgelieferte `mini` bleibt unverändert; Befunde der Variante tragen den
/// Bereich [`VARIANT`].
fn add_variant(validator: &mut ContentValidator, change: impl FnOnce(&mut DistrictDef)) {
    let text = std::fs::read_to_string(content_dir().join("districts/mini.ron")).unwrap();
    let mut def: DistrictDef = ron::from_str(&text).unwrap();
    def.id = "mini_x".into();
    change(&mut def);
    validator.add_district(def);
}

fn unit<'a>(def: &'a mut DistrictDef, id: &str) -> &'a mut UnitDef {
    def.buildings
        .iter_mut()
        .flat_map(|b| &mut b.units)
        .find(|u| u.id == id)
        .unwrap()
}

/// Festgelegte Werte (Issue #55): 1,50 €/m² kalt, 0,25 €/m² Nebenkosten,
/// Kaution zwei Kaltmieten, Rest 150 € je Mitglied, 5 % Gebühr, Fristen
/// 1/7/14 Tage und 7 Tage bis zur Räumung, Wohnkostenanteil bis 200 €. Die 30
/// Minuten für den Weg zur Tram sind vorläufig (Notiz 0080).
fn planned_rent() -> RentBalance {
    RentBalance {
        cold_cents_per_sqm: 150,
        utilities_cents_per_sqm: 25,
        deposit_weeks: 2,
        keep_per_member: Money::from_euros(150),
        late_fee_percent: 5,
        reminder_after_days: 1,
        second_reminder_after_days: 7,
        termination_after_days: 14,
        eviction_after_days: 7,
        move_out_minutes: 30,
    }
}

/// Nimmt dem Profil die Miete: Standardwerte (Beträge 0), kein
/// Wohnkostenanteil.
fn without_rent(validator: &mut ContentValidator) {
    let balance = &mut validator.registry_mut().balance;
    balance.money.social_benefit.housing_cap_per_household = Money::ZERO;
    balance.rent = RentBalance::default();
}

fn warnings(validator: &ContentValidator) -> Vec<Finding> {
    validator.report().warnings().cloned().collect()
}

fn errors(validator: &ContentValidator) -> Vec<String> {
    validator
        .report()
        .errors()
        .map(ToString::to_string)
        .collect()
}

/// Wohnungen mit NPC-Haushalt im Viertel `mini`, nach ID.
fn npc_units(validator: &ContentValidator) -> Vec<(String, u64)> {
    let mut units: Vec<(String, u64)> = validator
        .registry()
        .district("mini")
        .unwrap()
        .buildings
        .iter()
        .flat_map(|b| &b.units)
        .filter(|u| matches!(u.occupancy, Some(Occupancy::Household { .. })))
        .map(|u| (u.id.clone(), u.floor_cells()))
        .collect();
    units.sort();
    units
}

/// 384 Zellen (96 m²) zu 1,50 €/m² sind 144,00 €, 284 Zellen
/// (71 m²) 106,50 €; Nebenkosten 0,25 €/m². Halbe Cent runden kaufmännisch
/// über `Money::basis_points`.
#[test]
fn cold_rent_from_floor_area() {
    assert_eq!(cold_rent(384, 150), Money::from_euros(144));
    assert_eq!(cold_rent(284, 150), Money(10_650));
    assert_eq!(cold_rent(384, 25), Money::from_euros(24));
    assert_eq!(cold_rent(96, 25), Money::from_euros(6));
    assert_eq!(cold_rent(0, 150), Money::ZERO);
    assert_eq!(cold_rent(384, 0), Money::ZERO);
    // Ungerade Zellenzahl: 1 × 150 ct / 4 = 37,5 ct → 38 ct.
    assert_eq!(cold_rent(1, 150), Money(38));
    // 2 × 1 ct / 4 = 0,5 ct → 1 ct; 3 × 1 ct / 4 = 0,75 ct → 1 ct;
    // 1 × 1 ct / 4 = 0,25 ct → 0 ct.
    assert_eq!(cold_rent(2, 1), Money(1));
    assert_eq!(cold_rent(3, 1), Money(1));
    assert_eq!(cold_rent(1, 1), Money::ZERO);
    // 283 Zellen zu 150 ct = 106,125 € → 106,13 €.
    assert_eq!(cold_rent(283, 150), Money(10_613));
}

/// Alle 13 NPC-Wohnungen in `mini` haben 96 m²
/// (384 Zellen), die Spielerwohnung `a_flat_2` 71 m² (284 Zellen).
#[test]
fn mini_floor_areas_match_plan() {
    let validator = ContentValidator::load_dir(content_dir());
    let units = npc_units(&validator);
    assert_eq!(units.len(), 13, "{units:?}");
    assert!(units.iter().all(|(_, cells)| *cells == 384), "{units:?}");
    let a_flat_2 = validator
        .registry()
        .district("mini")
        .unwrap()
        .buildings
        .iter()
        .flat_map(|b| &b.units)
        .find(|u| u.id == "a_flat_2")
        .unwrap();
    assert_eq!(a_flat_2.occupancy, Some(Occupancy::Player));
    assert_eq!(a_flat_2.floor_cells(), 284);
    assert_eq!(a_flat_2.rent, None);
}

/// Ohne Abschnitt `rent` gibt es keine Miete; Fristen und Gebühr haben
/// gültige Standards, ein Teilabschnitt lädt.
#[test]
fn rent_section_defaults_and_partial() {
    let def: BalanceDef = ron::from_str("Balance()").unwrap();
    assert_eq!(def.rent, RentBalance::default());
    assert_eq!(def.rent.cold_cents_per_sqm, 0);
    assert_eq!(def.rent.utilities_cents_per_sqm, 0);
    assert_eq!(def.rent.keep_per_member, Money::ZERO);
    assert_eq!(def.rent.deposit_weeks, 2);
    assert_eq!(def.rent.late_fee_percent, 5);
    assert_eq!(
        (
            def.rent.reminder_after_days,
            def.rent.second_reminder_after_days,
            def.rent.termination_after_days,
            def.rent.eviction_after_days,
        ),
        (1, 7, 14, 7)
    );
    assert_eq!(
        def.money.social_benefit.housing_cap_per_household,
        Money::ZERO
    );
    def.validate().unwrap();

    let def: BalanceDef = ron::from_str(
        "Balance(rent: (cold_cents_per_sqm: 150, keep_per_member: 15_000), \
         money: (social_benefit: (housing_cap_per_household: 20_000)))",
    )
    .unwrap();
    assert_eq!(def.rent.cold_cents_per_sqm, 150);
    assert_eq!(def.rent.keep_per_member, Money::from_euros(150));
    assert_eq!(def.rent.termination_after_days, 14);
    assert_eq!(
        def.money.social_benefit.housing_cap_per_household,
        Money::from_euros(200)
    );
    def.validate().unwrap();
}

/// `balance.ron` enthält genau die festgelegten Werte.
#[test]
fn shipped_rent_values_match_plan() {
    let validator = ContentValidator::load_dir(content_dir());
    let balance = &validator.registry().balance;
    assert_eq!(balance.rent, planned_rent());
    assert_eq!(
        balance.money.social_benefit.housing_cap_per_household,
        Money::from_euros(200)
    );
}

/// Änderung am Balancing-Profil in [`rent_balance_deadlines_validated`].
type Change = fn(&mut BalanceDef);

/// Fristen aufsteigend ab 1, Gebühr höchstens 100 %,
/// Kaution höchstens 52 Wochen, Rest und Obergrenze nicht negativ. Alle
/// Befunde zugleich, als Fehler unter `balance.ron`.
#[test]
fn rent_balance_deadlines_validated() {
    let cases: [(Change, &str); 9] = [
        (
            |b| b.rent.reminder_after_days = 0,
            "balance.rent.reminder_after_days",
        ),
        (
            |b| b.rent.second_reminder_after_days = 1,
            "balance.rent.second_reminder_after_days",
        ),
        (
            |b| b.rent.termination_after_days = 7,
            "balance.rent.termination_after_days",
        ),
        (
            |b| b.rent.eviction_after_days = 0,
            "balance.rent.eviction_after_days",
        ),
        (
            |b| b.rent.late_fee_percent = 101,
            "balance.rent.late_fee_percent",
        ),
        (|b| b.rent.deposit_weeks = 53, "balance.rent.deposit_weeks"),
        (
            |b| b.rent.keep_per_member = Money(-1),
            "balance.rent.keep_per_member",
        ),
        (
            |b| b.money.social_benefit.housing_cap_per_household = Money(-1),
            "balance.money.social_benefit.housing_cap_per_household",
        ),
        // Grenzen sind erlaubt: 100 %, 52 Wochen, Fristen 1/2/3/1.
        (
            |b| {
                b.rent.late_fee_percent = 100;
                b.rent.deposit_weeks = 52;
                b.rent.reminder_after_days = 1;
                b.rent.second_reminder_after_days = 2;
                b.rent.termination_after_days = 3;
                b.rent.eviction_after_days = 1;
            },
            "",
        ),
    ];
    for (change, field) in cases {
        let mut def = BalanceDef::default();
        change(&mut def);
        let mut validator = ContentValidator::load_dir(content_dir());
        change(&mut validator.registry_mut().balance);
        let found = errors(&validator);
        if field.is_empty() {
            def.validate().unwrap();
            assert!(found.is_empty(), "{found:#?}");
            continue;
        }
        let err = def.validate().unwrap_err().to_string();
        assert!(err.contains(field), "{field}: {err}");
        assert_eq!(found.len(), 1, "{field}: {found:#?}");
        assert!(found[0].contains(field), "{found:#?}");
        assert!(found[0].contains("balance.ron"), "{found:#?}");
    }

    // Mehrere Befunde auf einmal.
    let mut validator = ContentValidator::load_dir(content_dir());
    let rent = &mut validator.registry_mut().balance.rent;
    rent.reminder_after_days = 0;
    rent.eviction_after_days = 0;
    rent.late_fee_percent = 200;
    assert_eq!(errors(&validator).len(), 3, "{:#?}", errors(&validator));
}

/// Der Schalter `housing_benefit` gehört zu den Startwerten
/// und ist nur bei einem NPC-Haushalt erlaubt (Spielerwohnung, Leerstand).
#[test]
fn housing_benefit_only_for_npc_households() {
    for id in ["a_flat_2", "c_flat_3"] {
        let mut validator = ContentValidator::load_dir(content_dir());
        add_variant(&mut validator, |def| {
            unit(def, id).start.housing_benefit = Some(false);
        });
        let found = errors(&validator);
        assert_eq!(found.len(), 1, "{id}: {found:#?}");
        assert!(found[0].contains(VARIANT), "{found:#?}");
        assert!(found[0].contains(id), "{found:#?}");
        assert!(
            found[0].contains("nur bei einem NPC-Haushalt"),
            "{found:#?}"
        );
    }
    let mut validator = ContentValidator::load_dir(content_dir());
    add_variant(&mut validator, |def| {
        unit(def, "a_flat_4").start.housing_benefit = Some(false);
    });
    assert!(errors(&validator).is_empty(), "{:#?}", errors(&validator));
}

/// Miete nur bei Wohnungen, auch beim Laden eines ganzen Viertels.
#[test]
fn rent_on_shop_rejected_when_loading_district() {
    let mut validator = ContentValidator::load_dir(content_dir());
    add_variant(&mut validator, |def| {
        unit(def, "kiosk").rent = Some(Money::from_euros(100));
    });
    let found = errors(&validator);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains(VARIANT), "{found:#?}");
    assert!(found[0].contains("kiosk"), "{found:#?}");
    assert!(found[0].contains("nur bei Wohnungen"), "{found:#?}");
}

/// Der ausgelieferte Content (Obergrenze 200 € ≥ Bruttomiete 168 €, Rest
/// 150 € = Grundbedarf) und ein Profil ganz ohne Miete lösen keine Warnung
/// aus.
#[test]
fn shipped_rent_values_and_no_rent_without_warnings() {
    let mut validator = ContentValidator::load_dir(content_dir());
    without_rent(&mut validator);
    assert!(errors(&validator).is_empty(), "{:#?}", errors(&validator));
    assert!(
        warnings(&validator).is_empty(),
        "{:#?}",
        warnings(&validator)
    );
    let mut validator = ContentValidator::load_dir(content_dir());
    assert!(errors(&validator).is_empty(), "{:#?}", errors(&validator));
    assert!(
        warnings(&validator).is_empty(),
        "{:#?}",
        warnings(&validator)
    );
    // Eigene Miete genau auf der Grenze: 176 € + 24 € Nebenkosten = 200 €.
    add_variant(&mut validator, |def| {
        unit(def, "a_flat_1").rent = Some(Money::from_euros(176));
    });
    assert!(errors(&validator).is_empty(), "{:#?}", errors(&validator));
    assert!(
        warnings(&validator).is_empty(),
        "{:#?}",
        warnings(&validator)
    );
}

/// Zwei Warnungen: Rest über dem Grundbedarf;
/// Obergrenze unter der Bruttomiete einer NPC-Wohnung, mit Wohnung,
/// Bruttomiete und Obergrenze in der Meldung.
#[test]
fn rent_warns_keep_above_basic_need_and_cap_below_rent() {
    // Rest einen Cent über dem Grundbedarf.
    let mut validator = ContentValidator::load_dir(content_dir());
    validator.registry_mut().balance.rent.keep_per_member = Money(15_001);
    let found = warnings(&validator);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].rule, Rule::Schema);
    assert_eq!(found[0].severity, Severity::Warning);
    assert_eq!(found[0].scope, "balance.ron");
    assert_eq!(found[0].id, "balance.rent.keep_per_member");
    assert!(found[0].message.contains("150,01 €"), "{found:#?}");
    assert!(errors(&validator).is_empty());
    // Maßstab ist der Grundbedarf, nicht die Einkommensschwelle (im Content
    // beide 150 €): Schwelle 200 € ändert nichts an der Warnung, Schwelle
    // 100 € löst bei Rest = Grundbedarf keine aus.
    let social = &mut validator.registry_mut().balance.money.social_benefit;
    social.income_threshold_per_member = Money::from_euros(200);
    assert_eq!(warnings(&validator).len(), 1, "{:#?}", warnings(&validator));
    let balance = &mut validator.registry_mut().balance;
    balance.money.social_benefit.income_threshold_per_member = Money::from_euros(100);
    balance.rent.keep_per_member = Money::from_euros(150);
    assert!(
        warnings(&validator).is_empty(),
        "{:#?}",
        warnings(&validator)
    );

    // Obergrenze 1 Cent unter der Bruttomiete aller 13 Wohnungen.
    let mut validator = ContentValidator::load_dir(content_dir());
    validator
        .registry_mut()
        .balance
        .money
        .social_benefit
        .housing_cap_per_household = Money(16_799);
    let found = warnings(&validator);
    let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
    let expected: Vec<String> = npc_units(&validator)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, expected, "{found:#?}");
    for finding in &found {
        assert_eq!(finding.scope, "Viertel `mini`");
        assert!(finding.message.contains("168,00 €"), "{finding}");
        assert!(finding.message.contains("167,99 €"), "{finding}");
    }

    // Eigene Miete über der Obergrenze: nur diese Wohnung.
    let mut validator = ContentValidator::load_dir(content_dir());
    add_variant(&mut validator, |def| {
        unit(def, "c_flat_1").rent = Some(Money(17_601));
    });
    let found = warnings(&validator);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].scope, VARIANT);
    assert_eq!(found[0].id, "c_flat_1");
    assert!(found[0].message.contains("200,01 €"), "{found:#?}");
}

/// Kaltmiete über 0 ohne Wohnkostenanteil, einmal für das
/// Profil; dazu je NPC-Wohnung, weil die Obergrenze 0 unter der
/// Bruttomiete liegt.
#[test]
fn rent_warns_without_housing_cap() {
    let mut validator = ContentValidator::load_dir(content_dir());
    validator
        .registry_mut()
        .balance
        .money
        .social_benefit
        .housing_cap_per_household = Money::ZERO;
    let found = warnings(&validator);
    let general: Vec<&Finding> = found.iter().filter(|f| f.scope == "balance.ron").collect();
    assert_eq!(general.len(), 1, "{found:#?}");
    assert_eq!(
        general[0].id,
        "balance.money.social_benefit.housing_cap_per_household"
    );
    assert_eq!(found.len(), 1 + 13, "{found:#?}");

    // Nur eine eigene Miete, Grundpreis 0: dieselbe Warnung für das Profil.
    let mut validator = ContentValidator::load_dir(content_dir());
    without_rent(&mut validator);
    add_variant(&mut validator, |def| {
        unit(def, "b_flat_1").rent = Some(Money::from_euros(100));
    });
    let found = warnings(&validator);
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found.iter().any(|f| f.id == "b_flat_1"), "{found:#?}");
    assert!(
        found
            .iter()
            .any(|f| f.id == "balance.money.social_benefit.housing_cap_per_household"),
        "{found:#?}"
    );
}

/// Die Warnung gilt für das Profil, auch ohne Viertel mit Vertragswohnung:
/// Grundpreis über 0 bei Obergrenze 0 warnt; nur Nebenkosten warnen nicht.
#[test]
fn rent_warns_without_housing_cap_per_profile() {
    let general = |validator: &ContentValidator| -> Vec<Finding> {
        warnings(validator)
            .into_iter()
            .filter(|f| f.scope == "balance.ron")
            .collect()
    };
    // Verzeichnis ohne Content: keine Viertel, die Ladefehler zählen hier nicht.
    let empty = content_dir().join("gibt_es_nicht");
    let mut validator = ContentValidator::load_dir(&empty);
    assert!(validator.registry().districts().is_empty());
    validator.registry_mut().balance.rent.cold_cents_per_sqm = 150;
    let found = general(&validator);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        found[0].id,
        "balance.money.social_benefit.housing_cap_per_household"
    );
    let mut validator = ContentValidator::load_dir(&empty);
    validator
        .registry_mut()
        .balance
        .rent
        .utilities_cents_per_sqm = 25;
    assert!(general(&validator).is_empty(), "{:#?}", general(&validator));
}

/// Unsinnig große Räume oder Mieten führen zu Befunden, nicht zum Abbruch
/// (Überlauf in Fläche, Kaltmiete und Bruttomiete).
#[test]
fn absurd_area_and_rent_do_not_overflow() {
    assert_eq!(
        cold_rent(u64::MAX, u32::MAX),
        Money(i64::MAX).basis_points(2_500)
    );
    let mut validator = ContentValidator::load_dir(content_dir());
    add_variant(&mut validator, |def| {
        for room in &mut unit(def, "a_flat_1").rooms {
            room.rect.w = u32::MAX;
            room.rect.h = u32::MAX;
        }
        unit(def, "b_flat_1").rent = Some(Money(i64::MAX));
    });
    let flagged: Vec<String> = warnings(&validator)
        .into_iter()
        .filter(|f| f.scope == VARIANT)
        .map(|f| f.id)
        .collect();
    assert_eq!(flagged, ["a_flat_1", "b_flat_1"], "{flagged:#?}");
    // Die übergroßen Räume meldet die Ladeprüfung als Fehler.
    assert!(!errors(&validator).is_empty());
}

/// Über 1 Mio. € je Woche ist ein Ladefehler, ob die Miete am Vertrag steht oder
/// aus der Fläche folgt: Die Simulation addiert ungesättigt.
#[test]
fn weekly_rent_has_an_upper_bound() {
    let own_rent = |rent: Money| {
        let mut validator = ContentValidator::load_dir(content_dir());
        add_variant(&mut validator, |def| {
            unit(def, "a_flat_1").rent = Some(rent)
        });
        errors(&validator)
    };
    assert_eq!(own_rent(MAX_WEEKLY_RENT), [""; 0]);
    let found = own_rent(MAX_WEEKLY_RENT + Money(1));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains(VARIANT), "{found:#?}");
    assert!(found[0].contains("a_flat_1"), "{found:#?}");
    assert!(found[0].contains("liegt über"), "{found:#?}");

    // 96 m² zu 10.416,66 € sind 999.999,36 €, ein Cent je m² mehr liegt darüber.
    // Die Spielerwohnung (71 m²) bleibt darunter, eine eigene Miete ersetzt nur
    // die Kaltmiete.
    type Price = fn(&mut RentBalance) -> &mut u32;
    let prices: [(Price, &str, bool); 2] = [
        (|r| &mut r.cold_cents_per_sqm, "Kaltmiete", false),
        (|r| &mut r.utilities_cents_per_sqm, "Nebenkosten", true),
    ];
    for (price, what, own_rent_counts) in prices {
        let mut validator = ContentValidator::load_dir(content_dir());
        add_variant(&mut validator, |def| {
            unit(def, "a_flat_1").rent = Some(Money::from_euros(100));
        });
        *price(&mut validator.registry_mut().balance.rent) = 1_041_666;
        assert_eq!(errors(&validator), [""; 0], "{what}");
        validator.registry().validate().unwrap();
        *price(&mut validator.registry_mut().balance.rent) = 1_041_667;
        let found = errors(&validator);
        // Beide Viertel: 13 vermietete Wohnungen und die leere `c_flat_3`.
        let expected = 2 * 14 - usize::from(!own_rent_counts);
        assert_eq!(found.len(), expected, "{what}: {found:#?}");
        assert!(found.iter().all(|f| f.contains(what)), "{found:#?}");
        let error = validator.registry().validate().unwrap_err().to_string();
        assert!(error.contains(what), "{error}");
    }
}

/// Ein NPC-Haushalt in einem Gebäude der Stadt bekommt keinen
/// Vertrag; die Obergrenze zählt dort nicht.
#[test]
fn rent_warns_household_in_city_building() {
    let mut validator = ContentValidator::load_dir(content_dir());
    add_variant(&mut validator, |def| {
        let house = def
            .buildings
            .iter_mut()
            .find(|b| b.owner == "landlord_c")
            .unwrap();
        house.owner = city_content::CITY_OWNER.into();
    });
    assert!(errors(&validator).is_empty(), "{:#?}", errors(&validator));
    let found = warnings(&validator);
    let ids: Vec<(&str, &str)> = found
        .iter()
        .map(|f| (f.scope.as_str(), f.id.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("Viertel `mini_x`", "c_flat_1"),
            ("Viertel `mini_x`", "c_flat_2"),
        ],
        "{found:#?}"
    );
    assert!(found[0].message.contains("kein Mietvertrag"), "{found:#?}");
    // Auch ohne Obergrenze keine zweite Warnung für diese Wohnungen.
    validator
        .registry_mut()
        .balance
        .money
        .social_benefit
        .housing_cap_per_household = Money::ZERO;
    let found = warnings(&validator);
    let city_flats: Vec<&Finding> = found
        .iter()
        .filter(|f| f.scope == VARIANT && f.id.starts_with("c_flat_"))
        .collect();
    assert_eq!(city_flats.len(), 2, "{found:#?}");
    assert!(
        city_flats
            .iter()
            .all(|f| f.message.contains("kein Mietvertrag")),
        "{found:#?}"
    );
    // Die übrigen elf Wohnungen der Variante liegen über der Obergrenze.
    let variant = found.iter().filter(|f| f.scope == VARIANT).count();
    assert_eq!(variant, 2 + 11, "{found:#?}");
}
