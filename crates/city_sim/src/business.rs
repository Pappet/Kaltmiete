//! Betriebe (Issue #51, Umsetzungsplan 2.5): Kundenfenster aus Öffnungszeiten
//! und Dienst des Personals, Bestand, Lieferungen und Ladenschluss.
//!
//! Hier steht die abgeleitete Sicht [`CustomerHoursView`], die alle
//! Zugangsprüfungen mit Uhrzeit lesen (Entwurf 1.3). Ohne Betriebe ist sie
//! leer, und es gelten überall die Öffnungszeiten der Räume.

use bevy_ecs::prelude::*;
use city_content::CustomerHours;
use std::sync::Arc;

/// Kundenfenster aller Betriebe, abgeleitet aus dem Zustand und **nicht** im
/// Hash. Wird nach jeder Änderung der Betriebstage neu gebaut; das `Arc`
/// macht das Klonen eines `AccessContext` je Kandidatenort billig.
#[derive(Resource, Clone, Debug, Default)]
pub struct CustomerHoursView(pub Arc<CustomerHours>);

impl CustomerHoursView {
    /// Für einen Zugangskontext: `None`, solange es keinen Betrieb gibt.
    pub(crate) fn for_access(&self) -> Option<Arc<CustomerHours>> {
        (!self.0.is_empty()).then(|| Arc::clone(&self.0))
    }
}
