//! Einzug des Spielers nach dem Szenario (Notiz 0060): wann die Ansicht beginnt und wo er
//! steht.

use bevy::math::{Quat, Vec3};
use city_content::{GRID_CELL_METERS, PlaceCategory, PortalKind, ScenarioDef, SlotBinding};
use city_core::SimTime;
use city_nav::FLOOR_HEIGHT_METERS;

use crate::args::{self, Args};
use crate::bridge::Content;
use crate::player;

/// So weit steht er beim Start von der Tür weg (Meter).
const FROM_DOOR: f32 = 1.0;
/// So weit steht er hinter dem Personalplatz einer Theke (Meter).
const FROM_COUNTER: f32 = 0.15;
/// So weit hinter ihre Mitte sieht er: flacher als auf die Mitte, damit auch die Gesichter
/// davor im Bild sind.
const PAST_MIDDLE: f32 = 0.2;

/// Startregeln ([`args::start_of`]) mit der Startzeit des Szenarios.
///
/// Die Kommandozeile geht vor und verschiebt dann den Einzug: Sonst begänne die Ansicht
/// vor ihm, ohne Spieler, oder ließe ihn bis dahin untätig stehen. Was gilt, steht danach
/// im Szenario und so auch im Kopf einer Aufnahme. Fehlt Tag oder Uhrzeit, zählt der Teil
/// aus dem Szenario.
///
/// # Errors
/// Unlesbare Startzeit.
pub fn start_of(args: &Args, scenario: &mut ScenarioDef) -> Result<Args, String> {
    let plays = scenario.player.is_some();
    let entry = scenario.start_time();
    let entry = entry.map_err(|e| format!("Szenario-Fehler: {e}"))?;
    let Some(at) = entry.filter(|_| plays && !args.captures()) else {
        return Ok(args::start_of(args, plays));
    };
    let mut args = args.clone();
    if args.tick.is_none() {
        let seconds = at.ticks() % SimTime::TICKS_PER_MINUTE / SimTime::TICKS_PER_SECOND;
        args.day.get_or_insert(at.day() + 1);
        args.at.get_or_insert((at.hour(), at.minute(), seconds));
    }
    let args = args::start_of(&args, plays);
    let begin = args.start_time();
    if begin != at {
        // Auf die Sekunde, wie `--tick` in der Anzeige.
        let begin = SimTime::from_ticks(begin.ticks().next_multiple_of(SimTime::TICKS_PER_SECOND));
        let seconds = begin.ticks() % SimTime::TICKS_PER_MINUTE / SimTime::TICKS_PER_SECOND;
        scenario.start = Some(format!(
            "{} {:02}:{:02}:{seconds:02}",
            begin.day() + 1,
            begin.hour(),
            begin.minute()
        ));
    }
    Ok(args)
}

/// Fuß und Blick beim Start: zu Hause am festen Punkt, sonst an der ersten Tür des Orts
/// aus dem Szenario. Drinnen sieht er in den Raum, draußen auf die Tür. Hat er eine Kasse,
/// steht er dahinter. Der letzte Wert ist die Neigung des Blicks.
pub fn start_point(args: &Args, scenario: &ScenarioDef, content: &Content) -> (Vec3, f32, f32) {
    let start = scenario.player.as_ref();
    let till = start.and_then(|p| behind_till(content, p.till.as_deref()?));
    let place = start.and_then(|p| p.place.as_deref());
    till.unwrap_or_else(|| {
        let door = place.and_then(|key| at_door(content, key, start?.door.as_deref()));
        let (foot, yaw) = door.unwrap_or_else(|| player::start_point(args.player));
        (foot, yaw, 0.0)
    })
}

/// Am Personalplatz der Theke `key`, mit Blick über sie zur Kundschaft und so weit
/// hinunter, dass sie im Fadenkreuz liegt.
fn behind_till(content: &Content, key: &str) -> Option<(Vec3, f32, f32)> {
    let (_, furniture) = &*content.built;
    let placement = furniture.placements.iter().find(|p| p.object == key)?;
    let counter = furniture.boxes.iter().find(|b| b.object == key)?;
    let staff = |s: &&city_graybox::SlotPlacement| s.binding == SlotBinding::Staff;
    let slot = placement.slots.iter().find(staff)?;
    let [x, y, z] = slot.point_mm.map(|mm| mm as f32 / 1_000.0);
    let yaw = slot.yaw_cdeg as f32 / 100.0;
    let ahead = Quat::from_rotation_y(yaw.to_radians()) * Vec3::NEG_Z;
    // Der Platz der Bewohner liegt näher an der Theke, als sein Körper stehen kann.
    let foot = Vec3::new(x, y, z) - ahead * FROM_COUNTER;
    let (min, max) = (counter.min(), counter.max());
    let top = Vec3::new((min.x + max.x) / 2.0, max.y, (min.z + max.z) / 2.0);
    let away = (top - foot).dot(ahead);
    let down = foot.y + player::EYE_HEIGHT - top.y;
    let yaw = if yaw > 180.0 { yaw - 360.0 } else { yaw };
    Some((foot, yaw, -down.atan2(away + PAST_MIDDLE).to_degrees()))
}

/// Einen Meter vor der Tür von `key` nach `to`, ohne `to` vor der ersten, sonst vor dem ersten
/// Übergang.
fn at_door(content: &Content, key: &str, to: Option<&str>) -> Option<(Vec3, f32)> {
    let (district, plan) = content.plan()?;
    let meta = plan.place_meta(plan.place_id(key)?)?;
    let rect = meta.rect?;
    let cell = |v: i32| v as f32 * GRID_CELL_METERS as f32;
    let (x0, z0) = (cell(rect.x), cell(rect.y));
    let (x1, z1) = (cell(rect.x + rect.w as i32), cell(rect.y + rect.h as i32));
    let here = |p: &&city_content::PortalDef| {
        let other = match key {
            key if p.a == key => &p.b,
            key if p.b == key => &p.a,
            _ => return false,
        };
        to.is_none_or(|to| to == other)
    };
    let mut ways: Vec<_> = district
        .portals
        .iter()
        .filter(here)
        .filter_map(|p| Some((matches!(p.kind, PortalKind::Door { .. }), p.position?)))
        .collect();
    ways.sort_by_key(|&(door, _)| !door);
    let &(_, (x, z)) = ways.first()?;
    // Die Tür liegt auf einer Kante des Rechtecks; von ihr geht es nach innen.
    let edges = [
        ((x - x0).abs(), Vec3::X),
        ((x - x1).abs(), Vec3::NEG_X),
        ((z - z0).abs(), Vec3::Z),
        ((z - z1).abs(), Vec3::NEG_Z),
    ];
    let (_, inward) = edges.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let floor = f32::from(meta.floor) * FLOOR_HEIGHT_METERS as f32;
    let foot = Vec3::new(x.clamp(x0, x1), floor, z.clamp(z0, z1)) + inward * FROM_DOOR;
    let view = match meta.category {
        PlaceCategory::Room => inward,
        PlaceCategory::Outdoor(_) | PlaceCategory::OutsideWorld => -inward,
    };
    Some((foot, (-view.x).atan2(-view.z).to_degrees()))
}

#[cfg(test)]
mod tests;
