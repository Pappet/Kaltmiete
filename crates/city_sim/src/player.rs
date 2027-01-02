//! Der Spieler als Agent (Notiz 0050).
//!
//! Er ist ein gewöhnlicher Agent mit dem Marker [`PlayerControlled`] und einem
//! eigenen Haushalt: Bedürfnisse, Kasse, Vorrat, Raumklima und Vertrag gelten
//! wie für jeden Bewohner. Anders ist nur, wer entscheidet (Intents statt
//! Aktionswahl) und wo er ist ([`follow_pose`]).
//!
//! Ohne [`SimWorld::spawn_player`] gibt es keinen Spieler, und kein
//! Zustands-Hash ändert sich.

use crate::ai::{KnownPlaces, Location, PlaceIndex};
use crate::components::PlayerControlled;
use crate::determinism::StateHasher;
use crate::economy::{AccountId, Ledger};
use crate::household::stock_start_pantry;
use crate::intents::{PlayerPose, SimInputs};
use crate::maintenance::{DefectId, Defects, UnitIndex, home_unit, reporters_changed};
use crate::population::{
    Household, HouseholdMember, Households, household_id, resident_id, street_of, street_shops,
};
use crate::rent::{self, ContractError};
use crate::scheduler::AgentIndex;
use crate::world::{Clock, SimWorld};
use crate::{Personality, access::player_home};
use bevy_ecs::prelude::*;
use city_content::{GRID_CELL_METERS, PlayerStartDef, Registry};
use city_core::geom::world_to_mm;
use city_core::{AgentId, HouseholdId, PlaceId, SimTime};
use city_nav::FLOOR_HEIGHT_METERS;
use city_nav::motion::{PlaceBox, place_at};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub(crate) mod autopilot;
pub(crate) mod door;
pub(crate) mod estate;
pub(crate) mod gig;
pub(crate) mod hands;
pub(crate) mod house_income;
mod interact;
pub(crate) mod job;
pub(crate) mod lamp;
pub(crate) mod lapse;
pub(crate) mod letting;
pub(crate) mod lodging;
pub(crate) mod mailbox;
pub(crate) mod recap;
mod shop;
mod start;
pub(crate) mod tenants;
pub(crate) mod till;
mod view;
pub(crate) use autopilot::{by_hand, is_on_autopilot};
pub use door::OpenDoors;
pub use estate::bills::Bill;
pub use estate::repair::{HouseDefect, RepairError, RepairState};
pub use estate::{Estate, EstateRules, House, HouseOffer};
pub use gig::{
    GigBoard, GigKind, GigRights, GigRules, GigView, GigWork, POSTED_HOUR as GIG_POSTED_HOUR,
};
pub use hands::REACH_MM;
pub(crate) use hands::note_deposit;
pub use interact::{PlayerEvent, PlayerEventKind, PlayerEvents, PlayerOption, ReportError};
pub(crate) use interact::{
    act, auto_mode, auto_mode_of, drank_too_much, is_player, note_task_event,
};
pub use job::{AUTO_QUALITY, JobView, NO_OBJECT, ShiftRating, rated};
pub use lamp::HandLamps;
pub use lapse::{ActiveLapse, Halt, HaltReason, Lapse, LapseRules, LastHalt, SHORTEST_LAPSE, Stop};
pub use letting::{
    Applicant, ApplicantMember, ApplicantMemberView, ApplicantView, FlatView, Letting,
    LettingError, LettingRules, Listing, ListingView, Promise,
};
pub use lodging::{Lodging, LodgingRights, LodgingRules};
pub use mailbox::{Mailbox, MailboxRules, Message, MessageKind};
pub use recap::{ClosedPeriod, Recap, RecapKind, RecapPeriod, RecapRules, RecapSums};
pub(crate) use shop::{is_shopping, may_carry};
pub use start::run_up_line;
pub use till::{Customer, TillView};
pub use view::{Carried, PlayerDefect, PlayerPhase, PlayerRent, PlayerTask};

/// Höhe der Augen über dem Fuß in mm. Eine Pose nennt die Augen, der Körper den Fuß.
/// Die Ansicht rechnet mit demselben Wert (`city_view::player::EYE_HEIGHT`).
pub const EYE_HEIGHT_MM: i32 = 1_650;

/// Warum kein Spieler entstand. Die Welt ist dann unverändert.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum PlayerError {
    #[error("unbekanntes Viertel `{0}`")]
    UnknownDistrict(String),
    #[error("Viertel `{0}` ist noch nicht bevölkert")]
    NotPopulated(String),
    #[error("Viertel `{0}` hat keine Wohnung für den Spieler (`occupancy: Player`)")]
    NoHome(String),
    #[error("es gibt schon einen Spieler: {0}")]
    AlreadyExists(AgentId),
    /// Auch, wenn der Spieler schon einmal entfernt wurde: Sein Konto bleibt mit
    /// Stand null stehen (Notiz 0019), ein zweiter kommt nicht.
    #[error("Agent, Haushalt oder Konto zu `{0}` gibt es schon")]
    IdCollision(String),
    /// Der Mietvertrag seiner Wohnung lässt sich nicht anlegen.
    #[error("Mietvertrag: {0}")]
    Contract(String),
    /// Ein Startwert ist unmöglich, etwa eine Mahnstufe ohne Rückstand.
    #[error("Startwerte: {0}")]
    Start(String),
    #[error("Einzug um {at} ist vorbei, es ist schon {now}")]
    Late { at: SimTime, now: SimTime },
}

/// Der Spieler-Agent und die Grundrisse, in denen seine Pose einen Ort findet.
/// Beides ist abgeleitet ([`relink_player`]) und steht nicht im Hash.
#[derive(Resource, Clone, Debug)]
pub(crate) struct Player {
    id: AgentId,
    entity: Entity,
    boxes: Vec<PlaceBox>,
}

/// Wann der Spieler zuletzt etwas getan hat: gewählt, abgebrochen oder sich
/// bewegt oder umgesehen. Gehört zum Zustand.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerActivity {
    pub last: SimTime,
    /// Zuletzt gesehene Pose. Am Tickende gleich `SimInputs::player_pose`, daher
    /// nicht im Hash.
    pub(crate) pose: Option<PlayerPose>,
}

impl PlayerActivity {
    pub(crate) fn hash_into(&self, h: &mut StateHasher) {
        h.write_u64(self.last.ticks());
    }
}

impl SimWorld {
    /// Erzeugt den Spieler in seiner Wohnung im bevölkerten Viertel `district`.
    /// `start` ersetzt Werte der Startausstattung aus `balance.ron` und setzt seine Lage
    /// (Notiz 0060). Geht auch mitten im Lauf, siehe [`SimWorld::run_to_entry`].
    ///
    /// # Errors
    /// Siehe [`PlayerError`]. Alle Prüfungen laufen vor der ersten Änderung.
    pub fn spawn_player(
        &mut self,
        registry: &Registry,
        district: &str,
        start: &PlayerStartDef,
    ) -> Result<AgentId, PlayerError> {
        let unknown = || PlayerError::UnknownDistrict(district.to_owned());
        let def = registry.district(district).ok_or_else(unknown)?;
        let layout = registry.district_layout(district).ok_or_else(unknown)?;
        let no_home = || PlayerError::NoHome(district.to_owned());
        let (building, unit) = def.player_unit().ok_or_else(no_home)?;
        let home = player_home(def, layout).ok_or_else(no_home)?;
        if let Some(id) = self.player() {
            return Err(PlayerError::AlreadyExists(id));
        }
        let households = &self.world().resource::<Households>().0;
        if !households.values().any(|h| h.district == district) {
            return Err(PlayerError::NotPopulated(district.to_owned()));
        }
        let id = resident_id(district, &unit.id, 0);
        let household = household_id(district, &unit.id);
        let account = AccountId::Household(household);
        if self.world().resource::<AgentIndex>().0.contains_key(&id)
            || households.contains_key(&household)
            || self.world().resource::<Ledger>().get(&account).is_some()
        {
            return Err(PlayerError::IdCollision(format!("{district}/{}", unit.id)));
        }
        let equipment = registry.balance.player.with(start);
        let refused = |e: ContractError| PlayerError::Contract(e.to_string());
        let terms = rent::contract_terms(registry, district, &unit.id);
        if let Some(terms) = &terms {
            rent::check_terms_free(self.world(), terms).map_err(refused)?;
            rent::check_landlord(self.world(), terms).map_err(refused)?;
        }
        let now = self.now();
        let resolved = start::resolve(registry, district, start, now, terms.is_some())?;
        let known = KnownPlaces {
            home: Some(home),
            recent: Vec::new(),
            permanent: street_shops(def, layout, street_of(&building.address)),
        };

        let pose = self.inputs().player_pose;
        let entity = self.spawn_agent(id);
        self.place_agent(entity, home, known);
        let boxes = place_boxes(self.world().resource::<PlaceIndex>(), district);
        let world = self.world_mut();
        world.entity_mut(entity).insert((
            PlayerControlled,
            PlayerActivity { last: now, pose },
            HouseholdMember(household),
            // Neutral. Vorläufig, Frage an Peter (Notiz 0050).
            Personality::default(),
        ));
        world.resource_mut::<Households>().0.insert(
            household,
            Household {
                id: household,
                district: district.to_owned(),
                unit: unit.id.clone(),
                home: Some(home),
                members: vec![id],
            },
        );
        world
            .resource_mut::<Ledger>()
            .open_account(account, equipment.balance, false)
            .expect("Konto wurde vorab geprüft");
        let contract = terms.map(|terms| {
            // Ohne Wohnkostenanteil: Sonst zahlte die Stadt seine Miete. Vorläufig,
            // Frage an Peter (Notiz 0050).
            rent::open_contract(world, terms, household, false, now)
                .expect("Vertrag wurde vorab geprüft")
        });
        stock_start_pantry(world, &[(household, Some(equipment.pantry))]);
        // Seine Wohnung hat jetzt jemanden, der Defekte melden kann; auch die,
        // die schon ab Start kaputt sind.
        reporters_changed(world);
        world.insert_resource(Player { id, entity, boxes });
        recap::begin(world, now);
        if start.autopilot {
            // Der nächste Tick schaltet ein. Ohne den Schalter bleibt ein Wunsch, der
            // schon vor dem Einzug kam.
            world.resource_mut::<SimInputs>().autopilot = true;
        }
        start::apply(world, start, resolved, contract, now);
        lamp::light_home(world, home, now);
        // Was beim Einzug schon kaputt ist, entstand vor ihm.
        let open: Vec<DefectId> = world.resource::<Defects>().open.keys().copied().collect();
        for defect in open {
            mailbox::note_failure(world, defect, now);
        }
        // Zuletzt: Was er schon meldete oder beauftragte, zählt für den Aushang von heute.
        gig::post_day(world, now);
        if start.house.is_some() {
            // Derselbe Kauf wie am Aushang, nur ohne Weg dorthin.
            estate::buy(world, now).expect("Haus wurde vorab geprüft");
        }
        // Gibt es schon eine Pose, gilt sie ab jetzt und nicht erst im nächsten
        // gerechneten Tick: Den dürfte der Ereignissprung verschieben.
        follow_pose(world);
        Ok(id)
    }

    /// Der Spieler-Agent, falls es einen gibt.
    pub fn player(&self) -> Option<AgentId> {
        let id = self.world().get_resource::<Player>()?.id;
        let agents = &self.world().resource::<AgentIndex>().0;
        agents.contains_key(&id).then_some(id)
    }

    /// Haushalt des Spielers, falls es einen gibt.
    pub fn player_household(&self) -> Option<HouseholdId> {
        household_of_player(self.world())
    }
}

/// [`SimWorld::player_household`] aus der Welt.
pub(crate) fn household_of_player(world: &World) -> Option<HouseholdId> {
    let id = world.get_resource::<Player>()?.id;
    let entity = world.resource::<AgentIndex>().0.get(&id)?;
    world.get::<HouseholdMember>(*entity).map(|m| m.0)
}

/// Liegt `place` in der Wohnung des Spielers? Ohne Spieler nie.
pub(crate) fn lives_at(world: &World, place: PlaceId) -> bool {
    let Some(player) = world.get_resource::<Player>() else {
        return false;
    };
    // Die Entity kann nach einer Räumung fort sein, der Index nennt nur lebende.
    let entity = world.resource::<AgentIndex>().0.get(&player.id);
    let home = entity.and_then(|&entity| home_unit(world, entity));
    home.is_some_and(|(_, unit)| world.resource::<UnitIndex>().unit_of(place) == Some(unit))
}

/// Baut [`Player`] nach dem Laden eines Speicherstands (Notiz 0051): der Agent mit
/// dem Marker und die Grundrisse im Viertel seines Haushalts. Den Ort setzt der
/// nächste Tick, wie ohne Laden.
pub(crate) fn relink_player(world: &mut World) {
    let agents = &world.resource::<AgentIndex>().0;
    let found = agents.iter().find_map(|(&id, &entity)| {
        world.get::<PlayerControlled>(entity)?;
        let member = world.get::<HouseholdMember>(entity)?;
        let household = world.resource::<Households>().0.get(&member.0)?;
        Some((id, entity, household.district.clone()))
    });
    let Some((id, entity, district)) = found else {
        return;
    };
    let boxes = place_boxes(world.resource::<PlaceIndex>(), &district);
    world.insert_resource(Player { id, entity, boxes });
}

/// Grundrisse aller Orte des Viertels mit Rechteck. Sie kommen aus dem Viertel
/// und nicht aus der Navigation, damit der Ort des Spielers nicht davon abhängt,
/// ob eine gesetzt ist.
fn place_boxes(places: &PlaceIndex, district: &str) -> Vec<PlaceBox> {
    let cell_mm = (GRID_CELL_METERS * 1000.0) as i32;
    let floor_mm = (FLOOR_HEIGHT_METERS * 1000.0) as i32;
    places
        .places()
        .filter(|&p| places.district_id(p) == Some(district))
        .filter_map(|place| {
            let meta = places.meta(place)?;
            let r = meta.rect?;
            Some(PlaceBox {
                place,
                floor_mm: i32::from(meta.floor) * floor_mm,
                rect_mm: [r.x, r.y, r.x + r.w as i32, r.y + r.h as i32].map(|c| c * cell_mm),
            })
        })
        .collect()
}

/// Setzt den Ort des Spielers nach seiner Pose, gleich nach den Intents.
///
/// Der Ort hängt nur an der Pose, der Ereignissprung darf Ticks ohne neue Pose
/// also auslassen. Trifft sie keinen Ort (Gelände, Lücken der Gebäudehüllen),
/// bleibt der letzte. Bewegt die Simulation den Spieler selbst, muss sie die Pose
/// löschen, sonst holt sie ihn hier zurück.
pub(crate) fn follow_pose(world: &mut World) {
    let Some(pose) = world.resource::<SimInputs>().player_pose else {
        return;
    };
    let Some(player) = world.get_resource::<Player>() else {
        return;
    };
    let entity = player.entity;
    let now = world.resource::<Clock>().now;
    if let Some(mut activity) = world.get_mut::<PlayerActivity>(entity)
        && activity.pose != Some(pose)
    {
        *activity = PlayerActivity {
            last: now,
            pose: Some(pose),
        };
    }
    let player = world.resource::<Player>();
    let found = place_at(world_to_mm(pose.position), player.boxes.iter().copied());
    let (Some(place), Some(here)) = (found, place_of(world, entity)) else {
        return;
    };
    if place == here || lodging::is_locked_out(world, place) {
        return;
    }
    world.entity_mut(entity).insert(Location { place });
    crate::climate::refresh_agent(world, entity);
    estate::repair::discover(world);
}

/// Ort des Agenten; `None` auch, wenn es ihn nicht mehr gibt.
fn place_of(world: &World, entity: Entity) -> Option<PlaceId> {
    world.get::<Location>(entity).map(|l| l.place)
}

/// Ist das der Haushalt des Spielers, und läuft kein Autopilot?
pub(crate) fn household_by_hand(world: &World, household: &Household) -> bool {
    world.get_resource::<Player>().is_some_and(|p| {
        household.members.contains(&p.id) && world.get::<autopilot::Autopilot>(p.entity).is_none()
    })
}

/// Schreibt den Marker in den Hash eines Agenten. Ohne Marker wird nichts
/// geschrieben, damit Läufe ohne Spieler gleich bleiben.
pub(crate) fn hash_marker(h: &mut StateHasher, is_player: bool) {
    if is_player {
        h.write_str("player");
    }
}

#[cfg(test)]
mod forage_tests;
#[cfg(test)]
pub(crate) mod tests;
