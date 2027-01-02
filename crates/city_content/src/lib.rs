//! Lädt alle Content-Definitionen aus RON-Dateien.
//!
//! **Einzige Stelle im Projekt, die RON-Dateien liest.** Andere Crates
//! erhalten Inhalte ausschließlich über die [`Registry`].

mod balance;
mod business;
mod checksum;
mod decor;
mod defs;
mod district;
mod goods;
mod items;
mod maintenance;
pub mod materials;
mod names;
mod objects;
mod player_start;
mod registry;
mod roles;
mod scenario;
mod status;
mod tasks;
mod validator;

pub use balance::{
    ApplicantProfile, BalanceDef, BalanceProfile, BusinessBalance, ChoiceWeight, ClimateBalance,
    ComfortClimateDef, CraftBalance, CrateDef, DecisionBalance, EstateBalance, EstateProfile,
    GigBalance, GoodsBalance, HOURS_PER_DAY, HouseholdBalance, ItemsBalance, LettingBalance,
    MAX_CLIMATE_RATE_PER_HOUR, MAX_DEPOSIT_WEEKS, MAX_WEEKLY_RENT, MaintenanceBalance,
    MoneyBalance, PASTIME_GOAL, PASTIME_HOME_TASK, PASTIME_SHOP_TASK, PASTIME_WALK_TASK,
    PastimeBalance, PlaceWeights, PlayerBalance, PlayerProfile, PlayerStartDef, PolicyDef,
    QueueBalance, RentBalance, RentReductionBalance, RepairDef, SatisfactionBalance,
    SocialBenefitDef, StartBalances, WagesDef, WalkInDef, WalkInDrinksDef, cold_rent,
};
pub use business::{BusinessDef, BusinessesFile, OfferDef, OpeningDef, SHOP_LEAVE_TASK, Supply};
pub use checksum::content_checksum;
pub use decor::{
    Decor, DecorDef, DecorFile, DecorGroup, DecorPart, DecorSet, DistrictDecor, Gate, GroupPlace,
    MAX_ON_FLOOR_MM, Meters, Prop, PropsFile, RoomTemplate, Service, Spot, Tram, WallSide,
};
pub use defs::{NeedDef, NeedsFile};
pub use district::PoseDef;
pub use district::{
    AbstractPlaceDef, AccessContext, AccessPurpose, AccessRule, BuildingDef, CITY_OWNER,
    CustomerHours, CustomerWindow, DistrictDef, DistrictLayout, Entry, GRID_CELL_METERS, GridRect,
    HomeNeed, HouseholdStartDef, LampControl, Occupancy, OpeningHours, OutdoorZoneDef,
    OutdoorZoneKind, PlaceCategory, PlaceMeta, PlacedObject, PlacedObjectDef, PortalDef,
    PortalKind, RoomDef, UnitDef, UnitKind,
};
pub use goods::{
    BELONGINGS_TAG, DEPOSIT_TAG, ESTATE_TAG, GIG_BOARD_TAG, GIG_CRATE_TAG, GIG_PALLET_TAG,
    GIG_RACK_TAG, GIG_TAG, GoodsDef, GoodsFile, PAID_GOODS_TAG, RESERVED_GOODS_TAGS, SERVING_TAG,
    UNPAID_GOODS_TAG, collect_scope, collects_deposit, estate_steps, gig_steps, lodging_steps,
    returns_deposit, taken_good, unit_deposit,
};
pub use items::{ContainerDef, ItemSize, is_item_interaction, item_effect};
pub use maintenance::{REPAIR_TAG, TOOLBOX_TAG};
pub use names::{Gender, NameLists};
pub use objects::{
    Actor, DurationSpec, ExecutionMode, GameDuration, Interaction, InteractionsFile,
    Interruptibility, ObjectType, ObjectsFile, Slot, SlotBinding, SlotPose, StateValue,
    WearProfile,
};
pub use objects::{
    DEFAULT_FOOTPRINT_HEIGHT_METERS, Footprint, MAX_FOOTPRINT_HEIGHT_METERS,
    MAX_FOOTPRINT_SIDE_METERS, MIN_FOOTPRINT_SIDE_MM,
};
pub use player_start::{StartDunning, overdue_since};
pub use registry::{ContentError, FOOD_STORE_TAG, HEATING_TAG, PUBLIC_OUTDOOR_TAG, Registry};
pub use roles::{
    IncomeKind, MAX_AGE, MAX_EFFECTIVE_SHIFT_END_MINUTE, MAX_SHIFT_JITTER_MINUTES, MIN_AGE,
    MIN_EFFECTIVE_SHIFT_START_MINUTE, MIN_SHIFT_DURATION_MINUTES, MIN_SHIFT_GAP_MINUTES, RoleDef,
    RolesFile, ShiftDef, SickPay,
};
pub use scenario::{
    BandMetric, Expectation, HouseholdOverride, ObjectOverride, ScenarioDef, ScenarioIntent,
    resolve_intents,
};
pub use status::{IntensityDef, StatusEffectDef, StatusEffectsFile, StatusEnd, StatusTrigger};
pub use tasks::{
    BINDING_PREFIX, BindingSource, CompensationDef, EMPTIES_CHOICE, FORAGE_TASK, HouseholdKind,
    StepDef, TaskCondition, TaskDef, TasksFile, WaitCondition, binding_name,
};
pub use validator::district_scope;
pub use validator::{
    ContentValidator, Finding, RequiredTag, Rule, Severity, ValidationReport, ValidationRules,
    validate_dir, validate_registry,
};
