//! Wann eine Tür, die nur die Uhrzeit sperrt, wieder aufgeht (Notiz 0043, Nachtrag).
//!
//! Für heute und morgen stehen die Kundenfenster der Betriebe fest, mit Krankmeldungen und
//! Aushilfen. Danach gelten die Öffnungszeiten, außer der Betrieb hat jetzt schon niemanden: Dann
//! weiß keiner, wann er wieder öffnet, und hier steht nichts.

use city_content::{AccessContext, DistrictLayout};
use city_core::{PlaceId, SimTime};
use city_sim::access::door_blocked;

use crate::post_text::clock_only;

/// Nächste Öffnung des Orts `to` für jemanden, der vor der Tür steht. `None`, wenn nicht die
/// Uhrzeit sperrt oder sich keine Öffnung versprechen lässt.
pub fn next_opening(
    plan: &DistrictLayout,
    (from, to): (PlaceId, PlaceId),
    access: &AccessContext,
    now: SimTime,
) -> Option<SimTime> {
    let anytime = AccessContext {
        time: None,
        ..access.clone()
    };
    if !door_blocked(plan, from, to, access) || !plan.can_enter_from(from, to, &anytime) {
        return None;
    }
    let hours = plan.place_meta(to)?.opening_hours.as_ref()?;
    let business = access.customer_hours.as_ref();
    let known = business.and_then(|b| b.windows.get(&to));
    let mut staffless = false;
    for day in now.day()..now.day() + 8 {
        let at =
            |minute: u16| SimTime::at(day, 0, 0) + u64::from(minute) * SimTime::TICKS_PER_MINUTE;
        let weekday = SimTime::at(day, 0, 0).weekday();
        let regular = hours.days.is_empty() || hours.days.contains(&weekday);
        if let Some(windows) = known.and_then(|days| days.get(&day)) {
            let next = windows.iter().map(|w| w.opens).filter(|&at| at > now).min();
            if next.is_some() {
                return next;
            }
            staffless |= regular && windows.is_empty();
        } else if regular && at(hours.open_minute) > now {
            return (!staffless).then(|| at(hours.open_minute));
        }
    }
    None
}

/// „Öffnet 08:00“, „Öffnet morgen 08:00“, „Öffnet Mo 08:00“.
pub fn opens(at: SimTime, now: SimTime) -> String {
    match at.day().saturating_sub(now.day()) {
        0 => format!("Öffnet {}", clock_only(at)),
        1 => format!("Öffnet morgen {}", clock_only(at)),
        _ => format!("Öffnet {}", city_scene::clock_text(at)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locks::tests::game;
    use city_content::CustomerWindow;
    use std::sync::Arc;

    /// Was an der Tür von der Straße in `shop` steht.
    fn sign(at: SimTime, doors: [&str; 2], staffed: Option<&[u64]>) -> Option<String> {
        let (content, sim, _) = crate::load(&game(), at).unwrap();
        let (_, plan) = content.plan().unwrap();
        let [from, to] = doors.map(|key| plan.place_id(key).unwrap());
        let mut access = sim.player_access().unwrap();
        if let Some(staffed) = staffed {
            // Heute und morgen hat er nur an diesen Tagen Personal.
            let hours = Arc::make_mut(access.customer_hours.as_mut().unwrap());
            let days = hours.windows.get_mut(&to).unwrap();
            days.clear();
            for day in [at.day(), at.day() + 1] {
                let window = CustomerWindow {
                    opens: SimTime::at(day, 8, 3),
                    last_entry: SimTime::at(day, 17, 50),
                    closes: SimTime::at(day, 18, 0),
                };
                let open = staffed.contains(&day).then_some(window);
                days.insert(day, open.into_iter().collect());
            }
        }
        next_opening(plan, (from, to), &access, sim.now()).map(|next| opens(next, sim.now()))
    }

    const KIOSK: [&str; 2] = ["sidewalk_d", "kiosk_shop"];

    /// Heute, morgen, über den Sonntag und an der Tafel, die nur dreimal in der Woche öffnet.
    #[test]
    fn naechste_oeffnung() {
        let kiosk = |day, hour| sign(SimTime::at(day, hour, 0), KIOSK, None);
        assert_eq!(kiosk(0, 7).as_deref(), Some("Öffnet 08:00"));
        assert_eq!(kiosk(0, 10), None, "offen");
        assert_eq!(kiosk(0, 19).as_deref(), Some("Öffnet morgen 08:00"));
        assert_eq!(kiosk(5, 19).as_deref(), Some("Öffnet Mo 08:00"));
        assert_eq!(kiosk(6, 12).as_deref(), Some("Öffnet morgen 08:00"));
        let food = |day, hour| {
            let doors = ["community_hall", "food_bank"];
            sign(SimTime::at(day, hour, 0), doors, None)
        };
        assert_eq!(food(0, 9).as_deref(), Some("Öffnet morgen 10:00"));
        assert_eq!(food(1, 15).as_deref(), Some("Öffnet Do 10:00"));
        // Fremde Wohnungen und Personalräume öffnen nie.
        for doors in [
            ["a_stairs_0", "a_flat_1_living"],
            ["kiosk_shop", "kiosk_storage"],
        ] {
            assert_eq!(sign(SimTime::at(0, 7, 0), doors, None), None, "{doors:?}");
        }
    }

    /// Ohne Personal verspricht die Tür nichts, mit einer Aushilfe deren Beginn.
    #[test]
    fn ausfall_verspricht_nichts() {
        let kiosk =
            |day, hour, staffed: &[u64]| sign(SimTime::at(day, hour, 0), KIOSK, Some(staffed));
        assert_eq!(kiosk(1, 7, &[1, 2]).as_deref(), Some("Öffnet 08:03"));
        assert_eq!(kiosk(1, 10, &[2]).as_deref(), Some("Öffnet morgen 08:03"));
        assert_eq!(kiosk(1, 10, &[]), None);
        // Morgen ist Sonntag, am Montag weiß noch niemand.
        assert_eq!(kiosk(5, 10, &[]), None);
        assert_eq!(kiosk(5, 19, &[5]).as_deref(), Some("Öffnet Mo 08:00"));
    }
}
