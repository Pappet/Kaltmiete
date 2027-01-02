//! Prüfung der Startwerte des Spielers im Szenario (Notiz 0060) und die Fälligkeit, die
//! zu Startzeit und Mahnstufe gehört.

use crate::balance::{PlayerStartDef, RentBalance};
use crate::district::{AccessContext, DistrictDef, PortalDef, PortalKind};
use crate::objects::SlotBinding;
use crate::registry::{ContentError, Registry};
use city_core::rules::Effect;
use city_core::{Money, SimTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Mahnstufe beim Einzug. Namen wie `city_sim::DunningStage`; Varianten nur anhängen,
/// nie umbenennen: Spielstände tragen das Szenario mit ihren Namen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartDunning {
    /// Erste Mahnung.
    Reminder,
    /// Zweite Mahnung, die Säumnisgebühr steckt im Rückstand.
    SecondReminder,
    /// Gekündigt; die Räumung folgt aus der Startzeit.
    Terminated,
}

/// Uhrzeit von Miete, Mahnung und Räumung.
const RENT_HOUR: u64 = 8;

/// Tage nach der Fälligkeit, in denen `stage` gilt: nach dem ersten bis einschließlich
/// dem zweiten Wert. Um 08:00 rückt der Vertrag vor, ein Einzug genau dann steht noch
/// davor.
fn days_of(stage: Option<StartDunning>, rent: &RentBalance) -> (u32, u32) {
    let end = rent.termination_after_days;
    match stage {
        None => (0, rent.reminder_after_days),
        Some(StartDunning::Reminder) => (rent.reminder_after_days, rent.second_reminder_after_days),
        Some(StartDunning::SecondReminder) => (rent.second_reminder_after_days, end),
        Some(StartDunning::Terminated) => (end, end + rent.eviction_after_days),
    }
}

/// Fälligkeit, seit der ein Rückstand mit der Stufe `stage` um `at` besteht: der letzte
/// Montag 08:00, zu dem sie passt. `None`, wenn es keinen gibt, etwa weil vor `at` noch
/// keine Miete fällig war.
pub fn overdue_since(
    registry: &Registry,
    at: SimTime,
    stage: Option<StartDunning>,
) -> Option<SimTime> {
    let balance = &registry.balance;
    let (after, until) = days_of(stage, &balance.rent);
    let first = balance.money.wages.first_payment_week;
    let ticks = |days: u32| u64::from(days) * SimTime::TICKS_PER_DAY;
    (first..=at.ticks() / SimTime::TICKS_PER_WEEK)
        .rev()
        .map(|week| SimTime::at(week * 7, RENT_HOUR, 0))
        .find(|due| {
            let since = at.ticks().saturating_sub(due.ticks());
            since > ticks(after) && since <= ticks(until)
        })
}

impl PlayerStartDef {
    /// Prüft die Startwerte für einen Einzug um `at` ins Viertel `district`. Meldet den
    /// ersten Befund.
    ///
    /// # Errors
    /// Unbekanntes oder unmögliches Bedürfnis, Status-Effekt, Ort, Haus oder Mahnstand.
    pub fn check(
        &self,
        registry: &Registry,
        district: &DistrictDef,
        at: SimTime,
    ) -> Result<(), ContentError> {
        let invalid = |id: &str, reason: String| ContentError::Invalid {
            id: id.to_owned(),
            reason: format!("Spieler: {reason}"),
        };
        if let Some(e) = registry.balance.player.with(self).findings().pop() {
            return Err(e);
        }
        for (id, &value) in &self.needs {
            if !registry.needs.contains_key(id) {
                return Err(invalid(id, "unbekanntes Bedürfnis".into()));
            }
            if !(0.0..=100.0).contains(&value) {
                return Err(invalid(id, format!("Bedürfnis {value} statt 0 bis 100")));
            }
        }
        for (id, &intensity) in &self.status {
            let Some(def) = registry.status_effects.get(id) else {
                return Err(invalid(id, "unbekannter Status-Effekt".into()));
            };
            let min = def.intensity.min;
            if !(min..=1.0).contains(&intensity) || intensity <= 0.0 {
                return Err(invalid(id, format!("Stärke {intensity} statt {min} bis 1")));
            }
        }
        if let Some(place) = &self.place {
            self.check_place(registry, district, place)
                .map_err(|reason| invalid(place, reason))?;
        }
        if let Some(till) = &self.till {
            self.check_till(registry, district, till)
                .map_err(|reason| invalid(till, reason))?;
        }
        if let Some(door) = &self.door {
            let place = self.place.as_deref().unwrap_or_default();
            let between = |p: &PortalDef| {
                let ends = [(p.a.as_str(), p.b.as_str()), (&p.b, &p.a)];
                ends.contains(&(place, door)) && matches!(p.kind, PortalKind::Door { .. })
            };
            if !district.portals.iter().any(between) {
                return Err(invalid(door, format!("keine Tür von `{place}` dorthin")));
            }
        }
        if let Some(unit) = &self.job {
            check_job(registry, district, unit).map_err(|reason| invalid(unit, reason))?;
        }
        if let Some(house) = &self.house {
            self.check_house(registry, district, house)
                .map_err(|reason| invalid(house, reason))?;
        }
        self.check_arrears(registry, at)
            .map_err(|reason| invalid(&district.id, reason))
    }

    /// Der Ort braucht ein Rechteck, sonst kann dort niemand stehen, und Zutritt, sonst
    /// begänne der Spieler in einer fremden Wohnung. Öffnungszeiten zählen nicht: Hinaus
    /// kommt er immer.
    fn check_place(
        &self,
        registry: &Registry,
        district: &DistrictDef,
        key: &str,
    ) -> Result<(), String> {
        let found = registry.district_layout(&district.id).and_then(|layout| {
            let place = layout.place_id(key)?;
            Some((layout, place, layout.place_meta(place)?))
        });
        let Some((layout, place, meta)) = found else {
            return Err(format!("unbekannter Ort im Viertel `{}`", district.id));
        };
        if meta.rect.is_none() {
            return Err("der Ort hat kein Rechteck im Grundriss".into());
        }
        let home = district.player_unit().map(|(_, unit)| unit.id.clone());
        let access = AccessContext {
            household_units: home.into_iter().collect::<BTreeSet<_>>(),
            ..AccessContext::default()
        };
        if !layout.can_enter(place, &access) {
            return Err("diesen Ort darf er nicht betreten".into());
        }
        Ok(())
    }

    /// Eine Kasse ist ein Objekt, an dem Personal eine Bezahlung bedient. `place` muss ihr
    /// Raum sein, wenn es dasteht: Sonst begänne er nicht an der Kasse.
    fn check_till(
        &self,
        registry: &Registry,
        district: &DistrictDef,
        key: &str,
    ) -> Result<(), String> {
        let layout = registry.district_layout(&district.id);
        let placed = layout.and_then(|l| l.placed_objects().iter().find(|o| o.key == key));
        let Some(placed) = placed else {
            return Err(format!("unbekanntes Objekt im Viertel `{}`", district.id));
        };
        let def = registry.objects.get(&placed.object_type);
        let is_till = def.is_some_and(|def| {
            let staff = |slot: &str| {
                (def.slot(slot)).is_some_and(|slot| slot.binding == SlotBinding::Staff)
            };
            let mut offered = def.interactions.iter();
            offered.any(|id| {
                let interaction = registry.interactions.get(id);
                interaction.is_some_and(|i| {
                    i.effects.contains(&Effect::PayForGoods)
                        && i.actors.iter().any(|a| staff(&a.slot))
                })
            })
        });
        if !is_till {
            return Err(format!("`{}` ist keine Kasse", placed.object_type));
        }
        let room = layout.and_then(|l| Some(l.place_meta(placed.place)?.key.as_str()));
        if self.place.as_deref().is_some_and(|p| Some(p) != room) {
            return Err("die Kasse steht nicht am Ort aus `place`".into());
        }
        Ok(())
    }

    /// Er kauft es beim Einzug wie am Aushang: Es muss zu haben sein, und das Geld muss reichen.
    fn check_house(
        &self,
        registry: &Registry,
        district: &DistrictDef,
        id: &str,
    ) -> Result<(), String> {
        if !district.buildings.iter().any(|b| b.id == id) {
            return Err(format!("unbekanntes Gebäude im Viertel `{}`", district.id));
        }
        let estate = &registry.balance.estate;
        if estate.building.as_deref() != Some(id) {
            return Err("dieses Haus steht nicht zum Verkauf (`balance.estate.building`)".into());
        }
        let (funds, due) = (
            registry.balance.player.with(self).balance,
            estate.due_at_purchase(),
        );
        if funds < due {
            return Err(format!("das Haus kostet beim Einzug {due}, er hat {funds}"));
        }
        Ok(())
    }

    fn check_arrears(&self, registry: &Registry, at: SimTime) -> Result<(), String> {
        let Some(arrears) = self.arrears else {
            return self.dunning.map_or(Ok(()), |stage| {
                Err(format!("Mahnstufe `{stage:?}` ohne Rückstand (`arrears`)"))
            });
        };
        if arrears <= Money::ZERO || arrears > crate::balance::MAX_START_BALANCE {
            return Err(format!("Rückstand {arrears} statt eines üblichen Betrags"));
        }
        if overdue_since(registry, at, self.dunning).is_some() {
            return Ok(());
        }
        let stage = self
            .dunning
            .map_or("ohne Mahnstufe".into(), |s| format!("mit Stufe `{s:?}`"));
        let (after, until) = days_of(self.dunning, &registry.balance.rent);
        let first = registry.balance.money.wages.first_payment_week * 7 + 1;
        Err(format!(
            "Rückstand {stage} gibt es nur {after} bis {until} Tage nach einem Montag 08:00, \
             frühestens dem an Tag {first}"
        ))
    }
}

/// In der Einheit braucht es einen Betrieb mit offener Stelle.
fn check_job(registry: &Registry, district: &DistrictDef, unit: &str) -> Result<(), String> {
    let mut units = district.buildings.iter().flat_map(|b| &b.units);
    let Some(unit) = units.find(|u| u.id == unit) else {
        return Err(format!("unbekannte Einheit im Viertel `{}`", district.id));
    };
    let business = unit.business.as_ref();
    let business = business.and_then(|id| registry.businesses.get(id));
    if business.is_none_or(|b| b.openings.is_empty()) {
        return Err("dort gibt es keine offene Stelle".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScenarioDef;

    fn content() -> Registry {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");
        Registry::load_dir(dir).unwrap()
    }

    fn parse(fields: &str) -> ScenarioDef {
        let text = format!(r#"Scenario(name: "x", district: "mini", seed: 1, days: 1, {fields})"#);
        ron::from_str(&text).unwrap()
    }

    /// Alle Startwerte, als JSON und RON hin und zurück. Ohne sie steht auch nichts da:
    /// So bleiben Spielstände und Protokolle alter Szenarien gleich.
    #[test]
    fn startwerte_werden_gelesen() {
        let full = parse(
            r#"start: Some("28 10:00"), player: Some((
                balance: Some(200_000), pantry: Some(1), autopilot: true,
                needs: {"hunger": 30.5}, status: {"cold": 0.6},
                arrears: Some(45_000), dunning: Some(Terminated), place: Some("bakery_shop"),
                till: Some("bakery_counter_1"), job: Some("bakery"),
                house: Some("house_c"),
            ))"#,
        );
        full.apply(&mut content()).unwrap();
        assert_eq!(full.start_time().unwrap(), Some(SimTime::at(27, 10, 0)));
        let json = serde_json::to_string(&full).unwrap();
        assert_eq!(serde_json::from_str::<ScenarioDef>(&json).unwrap(), full);
        let text = ron::to_string(&full).unwrap();
        assert_eq!(ron::from_str::<ScenarioDef>(&text).unwrap(), full);

        let plain = parse("player: Some(())");
        assert_eq!(plain.start_time().unwrap(), None);
        let json = serde_json::to_value(&plain).unwrap();
        assert!(json.get("start").is_none());
        assert_eq!(
            json["player"],
            serde_json::json!({"balance": null, "pantry": null})
        );
    }

    /// Unmögliche Startwerte lehnt schon das Laden ab und nennt den Grund.
    #[test]
    fn unmoegliche_startwerte() {
        let friday = r#"start: Some("5 18:00")"#;
        for (start, player, expected) in [
            (r#"start: Some("Freitag")"#, "()", "nicht lesbar"),
            (r#"start: Some("0 18:00")"#, "()", "nicht lesbar"),
            (friday, r#"(place: Some("mond"))"#, "unbekannter Ort"),
            (friday, r#"(place: Some("outside_work"))"#, "kein Rechteck"),
            (
                friday,
                r#"(place: Some("sidewalk_b"), door: Some("pub_taproom"))"#,
                "",
            ),
            (
                friday,
                r#"(place: Some("sidewalk_a"), door: Some("pub_taproom"))"#,
                "keine Tür",
            ),
            (friday, r#"(door: Some("pub_taproom"))"#, "keine Tür"),
            (friday, r#"(job: Some("mond"))"#, "unbekannte Einheit"),
            (friday, r#"(job: Some("kiosk"))"#, "keine offene Stelle"),
            (friday, r#"(job: Some("a_flat_1"))"#, "keine offene Stelle"),
            (friday, r#"(house: Some("mond"))"#, "unbekanntes Gebäude"),
            (friday, r#"(house: Some("house_a"))"#, "nicht zum Verkauf"),
            (
                friday,
                r#"(house: Some("house_c"), balance: Some(131_999))"#,
                "kostet beim Einzug 1320,00 €, er hat 1319,99 €",
            ),
            (
                friday,
                r#"(house: Some("house_c"), balance: Some(132_000))"#,
                "",
            ),
            (friday, r#"(till: Some("mond"))"#, "unbekanntes Objekt"),
            (friday, r#"(till: Some("kiosk_display_1"))"#, "keine Kasse"),
            (
                friday,
                r#"(place: Some("bakery_shop"), till: Some("kiosk_counter_1"))"#,
                "nicht am Ort",
            ),
            (
                friday,
                r#"(place: Some("a_flat_4_living"))"#,
                "nicht betreten",
            ),
            (friday, r#"(place: Some("bakehouse"))"#, "nicht betreten"),
            (friday, r#"(needs: {"ruhm": 5.0})"#, "unbekanntes Bedürfnis"),
            (friday, r#"(needs: {"hunger": 101.0})"#, "statt 0 bis 100"),
            (friday, r#"(needs: {"hunger": -1.0})"#, "statt 0 bis 100"),
            (
                friday,
                r#"(status: {"pest": 0.5})"#,
                "unbekannter Status-Effekt",
            ),
            (friday, r#"(status: {"cold": 1.5})"#, "Stärke 1.5"),
            (friday, r#"(status: {"cold": 0.0})"#, "Stärke 0"),
            (friday, "(balance: Some(-1))", "balance.player.balance"),
            (friday, "(dunning: Some(Reminder))", "ohne Rückstand"),
            (friday, "(arrears: Some(0))", "Rückstand 0,00"),
            // Vor Tag 8 war noch keine Miete fällig.
            (friday, "(arrears: Some(5_000))", "frühestens dem an Tag 8"),
            (
                r#"start: Some("10 18:00")"#,
                "(arrears: Some(5_000))",
                "ohne Mahnstufe gibt es nur 0 bis 1 Tage",
            ),
            (
                r#"start: Some("27 18:00")"#,
                "(arrears: Some(5_000), dunning: Some(Terminated))",
                "",
            ),
            (
                r#"start: Some("20 18:00")"#,
                "(arrears: Some(5_000), dunning: Some(Terminated))",
                "14 bis 21 Tage",
            ),
        ] {
            let scenario = parse(&format!("{start}, player: Some({player})"));
            let result = scenario.apply(&mut content());
            if expected.is_empty() {
                result.unwrap();
                continue;
            }
            let error = result.unwrap_err().to_string();
            assert!(
                error.contains(expected) && error.contains("Szenario `x`"),
                "{start} {player}: {error}"
            );
        }
        let error = parse(friday).apply(&mut content()).unwrap_err().to_string();
        assert!(error.contains("`start` ohne Spieler"), "{error}");
        let drink = |at: &str| {
            parse(&format!(
                r#"{friday}, player: Some(()), intents: [
                    Choose(at: "{at}", object: "a_flat_2_faucet", interaction: "faucet.drink")]"#
            ))
            .apply(&mut content())
        };
        let error = drink("5 17:59").unwrap_err().to_string();
        assert!(error.contains("liegt vor dem Einzug"), "{error}");
        drink("5 18:00").unwrap();
    }

    /// Die Fälligkeit zu jeder Stufe. Um 08:00 selbst ist der Tag noch nicht gerechnet.
    #[test]
    fn faelligkeit_zur_mahnstufe() {
        use StartDunning::*;
        let registry = content();
        let monday = |day: u64| Some(SimTime::at(day - 1, 8, 0));
        for (day, hour, stage, due) in [
            (8, 8, None, None),
            (8, 9, None, monday(8)),
            (9, 8, None, monday(8)),
            (9, 9, None, None),
            (9, 8, Some(Reminder), None),
            (9, 9, Some(Reminder), monday(8)),
            (15, 8, Some(Reminder), monday(8)),
            (15, 9, Some(Reminder), None),
            (15, 9, Some(SecondReminder), monday(8)),
            (22, 8, Some(SecondReminder), monday(8)),
            (22, 9, Some(SecondReminder), monday(15)),
            (22, 8, Some(Terminated), None),
            (22, 9, Some(Terminated), monday(8)),
            (28, 23, Some(Terminated), monday(8)),
            (30, 9, Some(Terminated), monday(15)),
            (30, 9, Some(Reminder), monday(29)),
        ] {
            let at = SimTime::at(day - 1, hour, 0);
            assert_eq!(overdue_since(&registry, at, stage), due, "{day} {stage:?}");
        }
    }
}
