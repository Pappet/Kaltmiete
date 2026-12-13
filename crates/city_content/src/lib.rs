//! Lädt alle Content-Definitionen aus RON-Dateien.
//!
//! **Einzige Stelle im Projekt, die RON-Dateien liest.** Andere Crates
//! erhalten Inhalte ausschließlich über die [`Registry`].

mod defs;
mod district;
mod objects;
mod registry;

pub use defs::{NeedDef, NeedsFile};
pub use district::{
    AbstractPlaceDef, AccessContext, AccessRule, BuildingDef, DistrictDef, DistrictLayout,
    GRID_CELL_METERS, GridRect, OpeningHours, OutdoorZoneDef, OutdoorZoneKind, PlaceCategory,
    PlaceMeta, PortalDef, PortalKind, RoomDef, UnitDef, UnitKind,
};
pub use objects::{
    Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, InteractionsFile,
    Interruptibility, ObjectType, ObjectsFile, Slot, SlotBinding, SlotPose, StateValue,
    WearProfile,
};
pub use registry::{ContentError, Registry};
