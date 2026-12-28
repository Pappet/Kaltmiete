//! Einzug des Spielers nach dem Szenario (Notiz 0060): wann die Ansicht beginnt und wo er
//! steht.

use bevy::math::Vec3;
use city_content::{GRID_CELL_METERS, PlaceCategory, PortalKind, ScenarioDef};
use city_core::SimTime;
use city_nav::FLOOR_HEIGHT_METERS;

use crate::args::{self, Args};
use crate::bridge::Content;
use crate::player;

/// So weit steht er beim Start von der Tür weg (Meter).
const FROM_DOOR: f32 = 1.0;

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
/// aus dem Szenario. Drinnen sieht er in den Raum, draußen auf die Tür.
pub fn start_point(args: &Args, scenario: &ScenarioDef, content: &Content) -> (Vec3, f32) {
    let place = scenario.player.as_ref().and_then(|p| p.place.as_deref());
    place
        .and_then(|key| at_door(content, key))
        .unwrap_or_else(|| player::start_point(args.player))
}

/// Einen Meter vor der ersten Tür von `key`, sonst vor dem ersten Übergang.
fn at_door(content: &Content, key: &str) -> Option<(Vec3, f32)> {
    let (district, plan) = content.plan()?;
    let meta = plan.place_meta(plan.place_id(key)?)?;
    let rect = meta.rect?;
    let cell = |v: i32| v as f32 * GRID_CELL_METERS as f32;
    let (x0, z0) = (cell(rect.x), cell(rect.y));
    let (x1, z1) = (cell(rect.x + rect.w as i32), cell(rect.y + rect.h as i32));
    let here = |p: &&city_content::PortalDef| p.a == key || p.b == key;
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
