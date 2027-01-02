//! Texte zu den Mietern in seinem Haus (5.5, Notiz 0100): weniger Miete, drohender Auszug,
//! Kündigung und Auszug.

use super::letting::flat_name;
use super::{due_in, object_name, when};
use city_content::Registry;
use city_core::SimTime;
use city_scene::clock_text;
use city_sim::player::MessageKind;
use city_sim::rent::EndCause;

/// Titel; `None` für alle andere Post.
pub fn title(kind: &MessageKind, registry: &Registry) -> Option<String> {
    let name = |unit: &str| flat_name(registry, unit).to_owned();
    Some(match kind {
        MessageKind::RentReduced { unit, .. } => format!("Weniger Miete: {}", name(unit)),
        MessageKind::TenantUnhappy { unit, .. } => format!("Unzufrieden: {}", name(unit)),
        MessageKind::TenantLeaves { unit, .. } => format!("Gekündigt: {}", name(unit)),
        MessageKind::TenantMovedOut { unit, .. } => format!("Ausgezogen: {}", name(unit)),
        _ => return None,
    })
}

/// Einzelheiten dazu, höchstens drei Zeilen.
pub fn detail(kind: &MessageKind, now: SimTime, registry: &Registry) -> Option<String> {
    Some(match kind {
        MessageKind::RentReduced {
            type_id, amount, ..
        } => format!(
            "Diese Woche {amount} weniger.\nKaputt: {}.\nDas bleibt so, bis es repariert ist.",
            object_name(registry, type_id)
        ),
        MessageKind::TenantUnhappy { notice_at, .. } if *notice_at > now => {
            let (at, away) = (clock_text(*notice_at), due_in(*notice_at, now));
            format!("Dein Mieter denkt an Auszug.\nWird nichts besser, kündigt er\n{at}, {away}.")
        }
        MessageKind::TenantUnhappy { .. } => "Dein Mieter dachte an Auszug.".into(),
        MessageKind::TenantLeaves {
            moves_out_at,
            cause,
            ..
        } => {
            let why = match cause {
                EndCause::Eviction => "Dein Mieter ist zu lange im Rückstand.",
                EndCause::TenantNotice | EndCause::Dissolved => {
                    "Dein Mieter kündigt, weil Mängel bleiben."
                }
            };
            let leave = if *moves_out_at > now {
                let (at, away) = (clock_text(*moves_out_at), due_in(*moves_out_at, now));
                format!("Auszug {at}, {away}.\nEine Reparatur ändert das nicht mehr.")
            } else {
                format!("Auszug war {}.", when(*moves_out_at, now))
            };
            let leave = match cause {
                EndCause::Eviction => leave.lines().next().unwrap_or_default().to_owned(),
                _ => leave,
            };
            format!("{why}\n{leave}")
        }
        MessageKind::TenantMovedOut {
            from_deposit,
            refund,
            written_off,
            ..
        } => {
            let mut lines = vec!["Die Wohnung ist leer.".to_owned()];
            if from_deposit.is_positive() {
                lines.push(format!("Kaution: dir {from_deposit}, ihm {refund}."));
            } else {
                lines.push(format!("Kaution {refund} zurück an den Mieter."));
            }
            if written_off.is_positive() {
                lines.push(format!("Unbezahlt bleiben {written_off}."));
            }
            lines.join("\n")
        }
        _ => return None,
    })
}
