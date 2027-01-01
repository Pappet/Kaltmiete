use crate::ai::{
    DecisionLog, DecisionLogging, KnownPlaces, Location, NeedCurves, Personality, PlaceIndex,
    decide_actions, hash_ai_state,
};
use crate::body::{Body, hash_body};
use crate::climate::{ClimateRules, RoomClimate, hash_climate, update_climate};
use crate::components::{Agent, Needs, PlayerControlled};
use crate::day_plan::{
    DayPlanTracker, DayPlans, Role, RoleCatalog, RoleError, generate_day_plans_system,
    next_day_plan_window_tick,
};
use crate::departure::Departures;
use crate::determinism::{StateHasher, agent_rng, object_rng};
use crate::economy::{
    AccountDirectory, AccountId, BookingPurpose, Bookings, Ledger, MoneyRules, Party,
    StandingOrders, plan_accounts, post, weekly_payments,
};
use crate::events::{Calls, Inbox, Interrupted};
use crate::execution::{CurrentTask, PlaceLocks, TaskEvent, TaskEvents, advance_tasks};
use crate::goods::empties::{EmptiesEvent, EmptiesEvents};
use crate::goods::{CarryCapacity, GoodsCatalog, GoodsRules, ItemRules, Items};
use crate::intents::{IntentError, IntentQueue, SimInputs, apply_intents};
use crate::joint::{Joints, QueueRules};
use crate::nav::lod::{LodStats, assign_lod, lod0_active};
use crate::nav::{FullCount, Nav, NavSetupError, NavStats, advance_bodies};
use crate::needs::{NeedRates, agent_rates, needs_at};
use crate::objects::{
    ActiveInteraction, InteractionError, InteractionSchedule, ObjectCatalog, ObjectIndex,
    ObjectStart, ObjectState, ObjectsByPlace, SmartObject, active_gains, advance_interactions,
};
#[cfg(test)]
use crate::objects::{InteractionContext, start_interaction_in_world};
use crate::player::autopilot::Autopilot;
use crate::player::job::Employment;
use crate::player::till::Till;
use crate::population::{
    HouseholdMember, Households, Identity, PopulationError, PopulationSummary, plan_population,
};
use crate::queues::{Queues, settle_queues};
use crate::rent::{
    ContractTerms, Contracts, RentEvents, RentRules, check_terms_free, contract_terms,
    open_contract,
};
use crate::reservations::Reservations;
use crate::satisfaction::{Satisfaction, SatisfactionDetails};
use crate::scheduler::{
    AgentIndex, AgentRng, DueAgents, LodLevel, SimLod, WakeCounter, WakeQueue, WakeStats,
    hash_agent, initial_wake, next_periodic_tick, wake_agents,
};
use crate::tasks::{TaskCatalog, TaskPenalties};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::SingleThreadedExecutor;
use city_content::Registry;
use city_core::{AgentId, FlowCategory, HouseholdId, Intent, ObjectId, PlaceId, SimTime};
use city_nav::NavBackend;
use city_nav::geometry::NavGeometry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Aktuelle Spielzeit. Nur `SimWorld` verändert sie.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Clock {
    pub now: SimTime,
}

/// Feste Reihenfolge der Systemgruppen innerhalb eines Ticks
/// (Projektplan, „Regeln für Determinismus“, Punkt 6).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimSet {
    /// Fällige Intents anwenden – immer zuerst.
    Intents,
    /// Fällige Agenten aus der Weckwarteschlange holen.
    Wake,
    /// Geweckte Agenten entscheiden (Utility-AI, `ai::decide_actions`).
    Decide,
    /// Reservierungen verfallen lassen, laufende Tasks ausführen.
    Execute,
    /// An absolute Ticks ausgerichtete periodische Systeme.
    Periodic,
    /// Ereignisse des Ticks verteilen (Weltereignisse, Logs).
    Events,
}

/// Welt-Seed, aus dem alle RNGs abgeleitet werden.
#[derive(Resource, Clone, Copy, Debug)]
pub struct WorldSeed(pub u64);

/// Bevölkerte Viertel in der Reihenfolge des Bevölkerns. Nur für den
/// Speicherstand (Notiz 0051): Das Laden baut daraus, was vom Content abhängt.
/// Nicht im Hash.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Districts(pub Vec<String>);

/// Die Simulationswelt: ECS-Welt plus feste Systemreihenfolge.
pub struct SimWorld {
    world: World,
    schedule: Schedule,
    /// Wie oft der Schedule bisher lief. Nur Statistik, geht nicht in den Hash.
    schedule_runs: u64,
}

impl SimWorld {
    pub fn new(seed: u64, registry: &Registry) -> Self {
        let mut world = World::new();
        world.insert_resource(Clock::default());
        world.insert_resource(WorldSeed(seed));
        world.insert_resource(Districts::default());
        world.init_resource::<crate::goods::ground::Ground>();
        world.insert_resource(IntentQueue::default());
        world.insert_resource(SimInputs::default());
        world.insert_resource(WakeQueue::default());
        world.insert_resource(AgentIndex::default());
        world.insert_resource(DueAgents::default());
        // Körper in LOD 0 (Issue #119), beide abgeleitet; die Navigation
        // selbst kommt mit `set_nav`.
        world.insert_resource(FullCount::default());
        world.insert_resource(NavStats::default());
        world.insert_resource(LodStats::default());
        world.insert_resource(WakeCounter::default());
        world.insert_resource(RoleCatalog::from_registry(registry));
        world.insert_resource(DayPlanTracker::default());
        world.insert_resource(ObjectCatalog::from_registry(registry));
        world.insert_resource(TaskCatalog::from_registry(registry));
        world.insert_resource(ObjectIndex::default());
        world.insert_resource(ObjectsByPlace::default());
        world.insert_resource(InteractionSchedule::default());
        world.insert_resource(NeedCurves::from_registry(registry));
        world.insert_resource(PlaceIndex::from_registry(registry));
        world.insert_resource(DecisionLogging::default());
        world.insert_resource(PlaceLocks::default());
        // Kundenfenster der Betriebe (Issue #51), abgeleitet.
        world.insert_resource(crate::business::CustomerHoursView::default());
        world.insert_resource(crate::business::BusinessCatalog::default());
        world.insert_resource(crate::business::BusinessRules::from_registry(registry));
        world.insert_resource(crate::business::Businesses::default());
        world.insert_resource(crate::business::BusinessSchedule::default());
        world.insert_resource(TaskEvents::default());
        world.insert_resource(EmptiesEvents::default());
        world.insert_resource(crate::player::PlayerEvents::default());
        // Postfach des Spielers (Issue #165): im Hash, seine Obergrenze nicht.
        world.insert_resource(crate::player::Mailbox::default());
        world.insert_resource(crate::player::MailboxRules::from_registry(registry));
        world.insert_resource(crate::player::GigBoard::default());
        world.insert_resource(crate::player::GigRules::from_registry(registry));
        world.insert_resource(crate::player::Lodging::default());
        world.insert_resource(crate::player::LodgingRules::from_registry(registry));
        world.insert_resource(crate::player::Estate::default());
        world.insert_resource(crate::player::EstateRules::from_registry(registry));
        // Neuvermietung im Haus des Spielers (Notiz 0098): im Hash, ohne Inserat nichts.
        world.insert_resource(crate::player::Letting::default());
        world.insert_resource(crate::player::LettingRules::from_registry(registry));
        // Zeitraffer des Spielers (Issue #166): im Hash, solange einer läuft.
        world.insert_resource(crate::player::Lapse::default());
        world.insert_resource(crate::player::LastHalt::default());
        // Lampen, die der Spieler gestellt hat (Issue #247): im Hash, ohne sie nichts.
        world.insert_resource(crate::player::HandLamps::default());
        world.insert_resource(crate::player::lamp::SwitchRequests::default());
        // Ebenso Türen, die er offen gelassen hat.
        world.insert_resource(crate::player::OpenDoors::default());
        world.insert_resource(crate::player::door::DoorRequests::default());
        world.insert_resource(crate::player::LapseRules::from_registry(registry));
        world.insert_resource(crate::player::RecapRules::from_registry(registry));
        world.insert_resource(Reservations::default());
        world.insert_resource(crate::goods::ItemClaims::default());
        world.insert_resource(Queues::default());
        world.insert_resource(Joints::default());
        world.insert_resource(Calls::default());
        world.insert_resource(QueueRules::from_registry(registry));
        world.insert_resource(crate::ai::DecisionRules::from_registry(registry));
        world.insert_resource(crate::pastime::PastimeRules::from_registry(registry));
        world.insert_resource(Households::default());
        world.insert_resource(Ledger::default());
        world.insert_resource(Bookings::default());
        world.insert_resource(AccountDirectory::default());
        world.insert_resource(StandingOrders::default());
        world.insert_resource(MoneyRules::from_registry(registry));
        world.insert_resource(ClimateRules::from_registry(registry));
        // Waren (Issue #49): Zustand, Katalog und Regeln.
        world.insert_resource(Items::default());
        world.insert_resource(crate::goods::BusinessStaff::default());
        world.insert_resource(GoodsCatalog::from_registry(registry));
        world.insert_resource(GoodsRules::from_registry(registry));
        world.insert_resource(ItemRules::from_registry(registry));
        world.insert_resource(crate::choice::ChoiceRules::from_registry(registry));
        // Tafel-Schwelle (Issue #52).
        world.insert_resource(crate::household::EligibilityRules::from_registry(registry));
        // Haushaltsaufgaben (Issue #52): Zustand und Regeln.
        world.insert_resource(crate::household::HouseholdChores::default());
        world.insert_resource(crate::economy::BenefitStats::default());
        world.insert_resource(crate::household::ChoreRules::from_registry(registry));
        // Notunterkunft (Issue #52): Bedürfnisse aus den Zugangsregeln.
        world.insert_resource(crate::household::ShelterNeeds::from_registry(registry));
        world.insert_resource(RoomClimate::default());
        // Instandhaltung (Issue #54): Verschleißprofile und Eigentümer der
        // Orte, beide abgeleitet.
        world.insert_resource(crate::maintenance::WearCatalog::from_registry(registry));
        world.insert_resource(crate::maintenance::OwnerDirectory::default());
        // Verschleiß und Defekte (Issue #54): Staffeln, Einheiten und Regeln
        // abgeleitet, die Defekte im Hash, die Zeitleiste nicht.
        world.insert_resource(crate::maintenance::WearSlots::default());
        world.insert_resource(crate::maintenance::UnitIndex::default());
        world.insert_resource(crate::maintenance::OwnerPolicies::default());
        world.insert_resource(crate::maintenance::MaintenanceRules::from_registry(
            registry,
        ));
        world.insert_resource(crate::maintenance::Defects::default());
        world.insert_resource(crate::maintenance::MaintenanceEvents::default());
        // Aufträge an den Handwerksbetrieb (Issue #54): im Hash; Betrieb und
        // Preise abgeleitet.
        world.insert_resource(crate::craft::CraftJobs::default());
        world.insert_resource(crate::craft::CraftCatalog::from_registry(registry));
        // Mietverträge (Issue #55): im Hash bis auf die Indizes; Regeln
        // abgeleitet, die Zeitleiste nicht im Hash.
        world.insert_resource(Contracts::default());
        world.insert_resource(RentRules::from_registry(registry));
        world.insert_resource(RentEvents::default());
        // Ausgezogene auf dem Weg zur Tram (Issue #206): im Hash, ohne sie nichts.
        world.insert_resource(Departures::default());
        // Zufriedenheit und Pflichtobjekte (Issue #56): nur `Satisfaction`
        // steht im Hash.
        crate::satisfaction::init(&mut world, registry);
        // Status-Effekte (Issue #57): Katalog abgeleitet, Zeitleiste nicht im
        // Hash; der Zustand liegt an den Agenten.
        world.insert_resource(crate::status::StatusCatalog::from_registry(registry));
        world.insert_resource(crate::status::StatusEvents::default());
        world.insert_resource(NeedRates(
            registry
                .needs
                .values()
                .map(|n| (n.id.clone(), n.decay_per_hour))
                .collect(),
        ));

        let mut schedule = Schedule::default();
        // Ein Tick ist zu klein, um ihn zu verteilen. Mit Bevys Feature `multi_threaded`, das
        // die Ansicht einschaltet, kostete das Verteilen ein Vielfaches der Arbeit.
        schedule.set_executor(SingleThreadedExecutor::new());
        schedule.configure_sets(
            (
                SimSet::Intents,
                SimSet::Wake,
                SimSet::Decide,
                SimSet::Execute,
                SimSet::Periodic,
                SimSet::Events,
            )
                .chain(),
        );
        // Die LOD-Zuweisung liest nur Intents und den Zustand am Tickbeginn
        // (Issue #120); ein Ortswechsel in der Ausführung wirkt im nächsten
        // Tick. Davor schaltet der Autopilot um, und der Ort des Spielers folgt
        // seiner Pose (Notizen 0050, 0058).
        schedule.add_systems(
            (
                apply_intents,
                crate::player::autopilot::release,
                crate::player::follow_pose,
                crate::player::autopilot::engage,
                crate::player::lamp::switch,
                crate::player::door::operate,
                assign_lod,
            )
                .chain()
                .in_set(SimSet::Intents),
        );
        schedule.add_systems(wake_agents.in_set(SimSet::Wake));
        schedule.add_systems(decide_actions.in_set(SimSet::Decide));
        schedule.add_systems(
            // Die Sammelstelle der Warteschlangen schließt die Ausführung ab
            // (Issue #48): Ankünfte aus allen drei Pfaden (Aktionswahl,
            // Ankunft, Ende einer Interaktion) werden gemeinsam eingereiht.
            // Der Spieler kommt nach dem Abschluss (Notiz 0050): Was in diesem
            // Tick endet, ist fertig, bevor er abbricht oder neu wählt.
            // Danach rücken die Ausgezogenen und die Körper in LOD 0 auf diesen
            // Tick vor.
            (
                advance_tasks,
                advance_interactions,
                crate::player::act,
                settle_queues,
                crate::departure::advance,
                advance_bodies,
            )
                .chain()
                .in_set(SimSet::Execute),
        );
        // Tagesplanung (04:00) und Wochentakt (Montag 08:00) fallen nie auf
        // denselben Tick; die Kette legt die Reihenfolge trotzdem fest. Das
        // Raumklima läuft im 5-Minuten-Takt danach. Die Betriebe (Issue #51)
        // sehen die frischen Tagespläne und die Wochenzahlungen, die
        // Haushaltsaufgaben (Issue #52) dazu die Kundenfenster von heute.
        // Die Instandhaltung (Issue #54) läuft davor, damit das Klima eine
        // ausgefallene Heizung im selben Takt sieht. Das Schwarze Brett (Issue #170)
        // folgt ihr und sieht ihre Aufträge. Die Zufriedenheit der Mieter
        // (Issue #56) folgt der Instandhaltung und sieht deren Defekte; nach dem
        // Klima die Status-Effekte (Issue #57) mit der Temperatur desselben
        // Takts. Die Stadtreinigung (Issue #79, 04:00) kommt zuletzt.
        schedule.add_systems(
            (
                crate::player::job::job_tick,
                generate_day_plans_system,
                crate::rent::moving_day::plan_moving_days,
                weekly_payments,
                crate::rent::rent_tick,
                crate::player::estate::estate_tick,
                crate::player::letting::letting_tick,
                crate::business::business_tick,
                crate::business::substitute::substitute_tick,
                crate::household::household_tick,
                crate::maintenance::maintenance_tick,
                crate::player::gig::gig_tick,
                crate::satisfaction::satisfaction_tick,
                update_climate,
                crate::status::status_tick,
                crate::cleaning::city_cleaning,
            )
                .chain()
                .in_set(SimSet::Periodic),
        );

        // Sehen zuletzt alles, was der Tick gebracht hat (Notizen 0059, 0062, 0068).
        schedule.add_systems(
            (
                crate::player::lamp::settle,
                crate::player::door::settle,
                crate::player::recap::close_at_tick_end.run_if(crate::player::recap::is_due),
                crate::player::lapse::watch,
            )
                .chain()
                .in_set(SimSet::Events),
        );

        Self {
            world,
            schedule,
            schedule_runs: 0,
        }
    }

    /// Wie oft der Schedule seit dem Start lief (Statistik für Benchmarks und
    /// Reports; mit Ereignissprung deutlich weniger als Ticks).
    pub fn schedule_runs(&self) -> u64 {
        self.schedule_runs
    }

    pub fn now(&self) -> SimTime {
        self.world.resource::<Clock>().now
    }

    /// Welt-Seed.
    pub fn seed(&self) -> u64 {
        self.world.resource::<WorldSeed>().0
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub(crate) fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Zustand, der aus den bisher angewendeten Intents entstanden ist.
    pub fn inputs(&self) -> &SimInputs {
        self.world.resource::<SimInputs>()
    }

    /// Reiht einen Intent für `tick` ein. Erlaubt sind der aktuelle und
    /// spätere Ticks; der Intent wird zu Beginn seines Ticks angewendet.
    ///
    /// Posen und Fokus werden hier gerundet ([`Intent::quantized`]), gleich
    /// woher sie kommen. Bei einem Fehler bleibt der Zustand unverändert.
    pub fn push_intent(&mut self, tick: SimTime, intent: Intent) -> Result<(), IntentError> {
        let now = self.now();
        let intent = intent.quantized()?;
        self.world
            .resource_mut::<IntentQueue>()
            .push(now, tick, intent)
    }

    /// Erzeugt einen Agenten mit den Startwerten aller Bedürfnisse und trägt
    /// ihn in die Weckwarteschlange ein. Alles hängt nur von Seed und `id` ab,
    /// nicht von der Spawn-Reihenfolge.
    ///
    /// # Panics
    /// Wenn es bereits einen Agenten mit dieser `id` gibt.
    pub fn spawn_agent(&mut self, id: AgentId) -> Entity {
        spawn_agent_in(&mut self.world, id)
    }

    /// Erzeugt einen Agenten mit Rolle und optionalem Arbeitsort (baut auf
    /// [`Self::spawn_agent`] auf, inklusive `AgentIndex`, `AgentRng` und Weckzeit).
    ///
    /// Lehnt unbekannte Rollen-IDs mit [`RoleError::UnknownRole`] ab. Der Plan
    /// für heute wird sofort erzeugt; liegt der 04:00-Slot des Agenten schon in
    /// der Vergangenheit, zusätzlich der für morgen.
    pub fn spawn_agent_with_role(
        &mut self,
        id: AgentId,
        role_id: impl Into<String>,
        workplace: Option<PlaceId>,
    ) -> Result<Entity, RoleError> {
        spawn_agent_with_role_in(&mut self.world, id, role_id.into(), workplace)
    }

    /// Entfernt einen Agenten: gibt Reservierung und belegten Slot frei und
    /// trägt ihn aus allen Indizes und seinem Haushalt aus. `false`, wenn es
    /// ihn nicht gibt. Die Arbeit macht [`despawn_agent_in`].
    pub fn despawn_agent(&mut self, id: AgentId) -> bool {
        despawn_agent_in(&mut self.world, id)
    }

    /// Setzt Aufenthaltsort und Ortswissen eines Agenten. Ohne Ort findet die
    /// Aktionswahl keine Kandidaten. (Bewegung folgt mit #11, Bewohner-Generierung
    /// mit 1.10.)
    pub fn place_agent(&mut self, agent: Entity, location: PlaceId, known: KnownPlaces) {
        place_agent_in(&mut self.world, agent, location, known);
    }

    /// Setzt die lokale Navigation für Körper in LOD 0 (Issue #119) und baut
    /// die Netze aller Kacheln. Ohne LOD-0-Agenten ändert das weder den
    /// Verlauf noch den Zustands-Hash.
    pub fn set_nav(
        &mut self,
        backend: Arc<dyn NavBackend>,
        geometry: NavGeometry,
    ) -> Result<(), NavSetupError> {
        // Körper merken sich Kacheln und Slots der bisherigen Geometrie.
        if self.world.resource::<FullCount>().0 > 0 {
            return Err(NavSetupError::BodiesPresent);
        }
        let nav = Nav::new(backend, geometry)?;
        self.world.insert_resource(nav);
        Ok(())
    }

    /// Zähler der Körperwege seit dem Start (nur Statistik).
    pub fn nav_stats(&self) -> NavStats {
        *self.world.resource::<NavStats>()
    }

    /// Zähler der LOD-Zuweisung seit dem Start (nur Statistik).
    pub fn lod_stats(&self) -> LodStats {
        *self.world.resource::<LodStats>()
    }

    /// Detailstufe eines Agenten.
    pub fn lod_level(&self, id: AgentId) -> Option<LodLevel> {
        let &entity = self.world.resource::<AgentIndex>().0.get(&id)?;
        self.world.get::<SimLod>(entity).map(|lod| lod.level)
    }

    /// Körper eines Agenten oder eines Ausgezogenen ([`Self::departures`]) in LOD 0.
    pub fn body(&self, id: AgentId) -> Option<&Body> {
        match self.world.resource::<AgentIndex>().0.get(&id) {
            Some(&entity) => self.world.get::<Body>(entity),
            None => crate::nav::departing::body(&self.world, id),
        }
    }

    /// Wer ausgezogen und noch mit dem Koffer auf dem Weg zur Tram ist (Issue #206). Sie
    /// sind keine Agenten mehr.
    pub fn departures(&self) -> &Departures {
        self.world.resource::<Departures>()
    }

    /// Körper, den der Agent `id` beim Aufstufen am Slot bekäme, solange er in
    /// LOD 2 ruht: der laufenden Interaktion, am Warteplatz oder beim Warten auf
    /// Mitakteure. Sonst `None`, auch wenn er schon einen Körper hat, ohne Slot
    /// und ohne Navigation. Für die Darstellung.
    pub fn resting_body(&self, id: AgentId) -> Option<Body> {
        crate::nav::lod::resting_body(&self.world, id)
    }

    /// Kante `(von, nach)`, an deren Tür der Agent `id` abgewiesen wird (Issue
    /// #158): Sein Körper geht auf sie zu oder steht davor, die Simulation lässt
    /// ihn bei der Ankunft aber nicht hinein. Sonst `None`, auch ohne Körper. Für
    /// die Darstellung.
    pub fn refused_door(&self, id: AgentId) -> Option<(PlaceId, PlaceId)> {
        crate::nav::refused_door(&self.world, id)
    }

    /// Hebt den Agenten `id` in LOD 0: `LodLevel::Full` mit [`Body`] am Slot
    /// seiner laufenden Interaktion, sonst am Standpunkt. Die LOD-Zuweisung
    /// lässt ihn dort, auch ohne Fokus. Ein Körper, den er schon hat, bleibt
    /// unverändert. Unterwegs geht es nicht. Nur für Tests (Feature
    /// `test-hooks`): Im Spiel kommt die Stufe nur über Intents.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_full_for_test(&mut self, id: AgentId) -> Result<(), crate::nav::LodError> {
        crate::nav::hooks::pin(&mut self.world, id)
    }

    /// Weg `from → to` des Agenten `id` ab seinem Standpunkt, mit der Dauer
    /// `ticks` und ohne Tempo-Klemme, dazu die Zahl der Ersatzstrecken und der
    /// versetzten Enden. `None` ohne Körperweg (Tram, Ort ohne Kachel). Nur für
    /// Tests (Feature `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn leg_path_for_test(
        &self,
        id: AgentId,
        from: PlaceId,
        to: PlaceId,
        end: crate::nav::LegEnd,
        ticks: u64,
    ) -> Option<(crate::body::LegPath, u64, u64)> {
        crate::nav::hooks::measured_leg(&self.world, id, (from, to), end, ticks)
    }

    /// Alle Punkte, an denen der Agent `id` in `place` untätig warten darf, der
    /// Standpunkt zuerst. `None` ohne Kachel. Nur für Tests (Feature
    /// `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn rest_points_for_test(&self, id: AgentId, place: PlaceId) -> Option<Vec<[i32; 3]>> {
        crate::nav::hooks::rest_points(&self.world, id, place)
    }

    /// Schaltet das Protokoll der Aktionswahl ein oder aus. Ändert weder
    /// Entscheidungen noch den Zustands-Hash.
    pub fn set_decision_logging(&mut self, enabled: bool) {
        self.world.resource_mut::<DecisionLogging>().0 = enabled;
    }

    /// Protokoll der letzten Entscheidungen eines Agenten.
    pub fn decision_log(&self, agent: Entity) -> Option<&DecisionLog> {
        self.world.get::<DecisionLog>(agent)
    }

    /// Entnimmt alle seit dem letzten Aufruf gepufferten Task-Ereignisse
    /// (Monitor, Report). Ändert den Zustands-Hash nicht.
    pub fn drain_task_events(&mut self) -> Vec<TaskEvent> {
        self.world.resource_mut::<TaskEvents>().drain()
    }

    /// Entnimmt alle gepufferten Leergut-Ereignisse (Report). Ändert den
    /// Zustands-Hash nicht.
    pub fn drain_empties_events(&mut self) -> Vec<EmptiesEvent> {
        self.world.resource_mut::<EmptiesEvents>().drain()
    }

    /// Kontenbuch mit Kontoständen und Außenwelt-Summen (Zustand).
    pub fn ledger(&self) -> &Ledger {
        self.world.resource::<Ledger>()
    }

    /// Ladenschlüsse des Spieltags `day` (Issue #51): je Betrieb und
    /// Verkaufsraum das Ende jedes Kundenfensters aus dem Zustand, nach einem
    /// Neubau die geklemmten Werte; nach Konto, Ort und Zeit.
    pub fn business_closings(&self, day: u64) -> Vec<(AccountId, PlaceId, SimTime)> {
        crate::business::closings(&self.world, day)
    }

    /// Kundschaft in der Einheit des Betriebs `account` (Issue #51): mit
    /// `Location` an einem ihrer Orte, nicht Personal dort, ohne den von Hand
    /// gesteuerten Spieler; nach `AgentId`.
    pub fn customers_in(&self, account: &AccountId) -> Vec<AgentId> {
        crate::business::customers_in(&self.world, account)
    }

    /// „Heute geschlossen“ des Betriebs `account` am Spieltag `day` (Issue
    /// #51): ein Verkaufsraum wäre offen gewesen, hatte aber kein
    /// Kundenfenster. `None`, wenn der Tag nicht mehr gespeichert ist (der
    /// Vortag fällt mit dem Bau von morgen um 04:00 heraus).
    pub fn business_closed_on(&self, account: &AccountId, day: u64) -> Option<bool> {
        crate::business::closed_on(&self.world, account, day)
    }

    /// Raumklima: Temperaturen je Ort und Außentemperatur (Zustand).
    pub fn room_climate(&self) -> &RoomClimate {
        self.world.resource::<RoomClimate>()
    }

    /// Ringpuffer der letzten Buchungen (Debug-Daten, nicht im Hash).
    pub fn bookings(&self) -> &Bookings {
        self.world.resource::<Bookings>()
    }

    /// Entnimmt alle gepufferten Buchungen. Ändert den Zustands-Hash nicht.
    pub fn drain_bookings(&mut self) -> Vec<crate::economy::Booking> {
        self.world.resource_mut::<Bookings>().drain()
    }

    /// Bucht `amount` ohne Gegenbuchung auf `account` und bricht damit
    /// absichtlich die Geld-Erhaltung. Nur für Tests der Erhaltungsprüfung
    /// (Feature `test-hooks`); das Spiel kennt diesen Weg nicht.
    #[cfg(feature = "test-hooks")]
    pub fn inject_unbalanced_booking(
        &mut self,
        account: &AccountId,
        amount: city_core::Money,
    ) -> Result<(), crate::economy::BookingError> {
        self.world
            .resource_mut::<Ledger>()
            .credit_without_counter_booking(account, amount)
    }

    /// Legt `qty` Stück `good` des Eigentümers `owner` in das Objekt
    /// `object` (`None`: herrenlos), ohne sie als erzeugt zu zählen, und
    /// verletzt so absichtlich die Waren-Erhaltung. Nur für Tests der Erhaltungsprüfung (Feature
    /// `test-hooks`); das Spiel kennt diesen Weg nicht.
    #[cfg(feature = "test-hooks")]
    pub fn inject_unbalanced_item(
        &mut self,
        good: &str,
        qty: u32,
        owner: impl Into<Option<AccountId>>,
        object: ObjectId,
    ) -> city_core::ItemId {
        self.world
            .resource_mut::<crate::goods::Items>()
            .insert_unbalanced(crate::goods::Item {
                good: good.to_owned(),
                qty,
                owner: owner.into(),
                status: crate::goods::ItemStatus::Owned,
                location: crate::goods::ItemLocation::InObject { object },
            })
    }

    /// Verstellt die Pfandzähler des Betriebs `business`, ohne Ware oder Geld
    /// zu bewegen. Nur für Tests der Pfanddeckung (Feature `test-hooks`).
    ///
    /// # Panics
    /// Wenn es den Betrieb nicht gibt.
    #[cfg(feature = "test-hooks")]
    pub fn bend_deposit_for_test(
        &mut self,
        business: &AccountId,
        bend: impl FnOnce(&mut crate::business::DepositCounters),
    ) {
        let mut businesses = self.world.resource_mut::<crate::business::Businesses>();
        let state = businesses.by_account.get_mut(business);
        bend(&mut state.expect("Betrieb vorhanden").counters.deposit);
    }

    /// Legt ein Stück `good` des Eigentümers `owner` (`None`: herrenlos) lose
    /// in die Mitte des Raums `place`, abgelegt im Tick `since`. Es zählt als
    /// Startbestand, die Erhaltung stimmt also. Nur für Tests (Feature
    /// `test-hooks`).
    ///
    /// # Panics
    /// Wenn `place` keinen Grundriss hat.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn place_loose_for_test(
        &mut self,
        good: &str,
        owner: Option<AccountId>,
        place: PlaceId,
        since: SimTime,
    ) -> city_core::ItemId {
        crate::goods::loose::place_for_test(&mut self.world, good, owner, place, since)
    }

    /// Parkt den Agenten `id` untätig am Ort `place` bis `until` (Issue #51,
    /// Entwurf 8): Ein laufender Task bricht ab („Unterbrochen“), der Agent
    /// steht ohne Weg an `place`, in LOD 0 auch sein Körper, und wird erst um
    /// `until` wieder geweckt. Für Tests der Erwartung „Ladenschluss“ (Feature
    /// `test-hooks`); das Spiel kennt diesen Weg nicht. `false`, wenn es den
    /// Agenten nicht gibt.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn park_agent_for_test(&mut self, id: AgentId, place: PlaceId, until: SimTime) -> bool {
        let Some(&entity) = self.world.resource::<AgentIndex>().0.get(&id) else {
            return false;
        };
        crate::execution::abort_for_test(
            &mut self.world,
            entity,
            crate::execution::AbortReason::Interrupted,
        );
        self.world.entity_mut(entity).insert(Location { place });
        crate::nav::hooks::park_body(&mut self.world, id, entity, place);
        crate::climate::refresh_agent(&mut self.world, entity);
        crate::execution::schedule_wake(&mut self.world, id, entity, until);
        settle_queues(&mut self.world);
        true
    }

    /// Bricht den Task des Agenten `id` ab, wo er gerade ist, auch mitten auf der
    /// Kante, und lässt ihn bis `until` untätig (Issue #121). Nur für Tests
    /// (Feature `test-hooks`). `false`, wenn es den Agenten nicht gibt.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn strand_agent_for_test(&mut self, id: AgentId, until: SimTime) -> bool {
        let Some(&entity) = self.world.resource::<AgentIndex>().0.get(&id) else {
            return false;
        };
        crate::execution::abort_for_test(
            &mut self.world,
            entity,
            crate::execution::AbortReason::Interrupted,
        );
        crate::execution::schedule_wake(&mut self.world, id, entity, until);
        settle_queues(&mut self.world);
        true
    }

    /// Setzt ein Flag am Objekt `object` (z. B. die Heizung auf `broken`),
    /// wie es ab 2.8 Verschleiß und Reparatur tun. `false`, wenn es das
    /// Objekt nicht gibt. Nur für Tests (Feature `test-hooks`): Eingaben von
    /// außen laufen über Intents.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_object_flag(&mut self, object: ObjectId, flag: &str, value: bool) -> bool {
        let Some(&entity) = self.world.resource::<ObjectIndex>().0.get(&object) else {
            return false;
        };
        match self.world.get_mut::<ObjectState>(entity) {
            Some(mut state) => state.set_flag(flag, value),
            None => return false,
        }
        // Wieder heil: „anders heil“ (Issue #54, Entwurf 3.4, 6.6) schließt
        // den Defekt und storniert einen Auftrag ohne Kosten. Ein gesetztes
        // Flag legt keinen Defekt an.
        if flag == crate::household::BROKEN_FLAG && !value {
            let now = self.now();
            crate::craft::on_repaired(&mut self.world, None, object, now);
        }
        // Außerhalb des Zeitplans: Wer vor dem Objekt ansteht, wird gleich
        // neu geprüft (z. B. Theke defekt, Entwurf #48, Abschnitt 2.4).
        crate::queues::touch_object(&mut self.world, object);
        settle_queues(&mut self.world);
        true
    }

    /// Fällt das Objekt jetzt aus, als Ausfall mit Herkunft `Test`
    /// (Issue #54, Entwurf 3.4): Flag, Defekt, Wecken der Schlange. `false`,
    /// wenn es das Objekt nicht gibt oder es schon einen offenen Defekt hat.
    /// Nur für Tests (Feature `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn fail_object_for_test(&mut self, object: ObjectId) -> bool {
        let id = crate::maintenance::register_failure(
            &mut self.world,
            object,
            crate::maintenance::FailureOrigin::Test,
        );
        settle_queues(&mut self.world);
        id.is_some()
    }

    /// Kündigt den laufenden Mietvertrag `contract` und legt die Räumung auf
    /// `at`. Sie kommt mit dem Miettakt, `at` muss also ein 08:00 sein. `false`,
    /// wenn es den Vertrag nicht gibt. Nur für Tests (Feature `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn force_eviction_for_test(
        &mut self,
        contract: city_core::ContractId,
        at: SimTime,
    ) -> bool {
        let exists = self.contracts().active.contains_key(&contract);
        if exists {
            let now = self.now();
            crate::rent::terminate(&mut self.world, contract, at, now);
        }
        exists
    }

    /// Setzt den Zustand eines Objekts in Tausendsteln (Issue #54, Tests der
    /// Ausfallrate). `false`, wenn es das Objekt nicht gibt.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_object_condition_for_test(
        &mut self,
        object: ObjectId,
        condition_milli: u32,
    ) -> bool {
        let Some(&entity) = self.world.resource::<ObjectIndex>().0.get(&object) else {
            return false;
        };
        match self.world.get_mut::<ObjectState>(entity) {
            Some(mut state) => {
                state.condition_milli = condition_milli;
                true
            }
            None => false,
        }
    }

    /// Offene und behobene Defekte (Issue #54), nur lesend.
    pub fn defects(&self) -> &crate::maintenance::Defects {
        self.world.resource::<crate::maintenance::Defects>()
    }

    /// Aufträge an den Handwerksbetrieb (Issue #54), nur lesend.
    pub fn craft_jobs(&self) -> &crate::craft::CraftJobs {
        self.world.resource::<crate::craft::CraftJobs>()
    }

    /// Laufende und beendete Mietverträge (Issue #55), nur lesend.
    pub fn contracts(&self) -> &Contracts {
        self.world.resource::<Contracts>()
    }

    /// Zufriedenheit je laufendem Mietvertrag (Issue #56), nur lesend. Ein neuer
    /// Vertrag hat bis zur ersten Staffel am Morgen noch keinen Eintrag.
    pub fn satisfaction(&self) -> &Satisfaction {
        self.world.resource::<Satisfaction>()
    }

    /// Teilfaktoren der letzten Bewertung (Issue #56), Debug-Daten: leer nach
    /// dem Laden, bis neu bewertet wird.
    pub fn satisfaction_details(&self) -> &SatisfactionDetails {
        self.world.resource::<SatisfactionDetails>()
    }

    /// Nimmt die gesammelten Ereignisse der Mietverträge (Issue #55). Ändert den
    /// Zustands-Hash nicht.
    pub fn drain_rent_events(&mut self) -> Vec<crate::rent::RentEvent> {
        self.world.resource_mut::<RentEvents>().drain()
    }

    /// Nimmt die gesammelten Ereignisse der Instandhaltung (Issue #54).
    pub fn drain_maintenance_events(&mut self) -> Vec<crate::maintenance::MaintenanceEvent> {
        self.world
            .resource_mut::<crate::maintenance::MaintenanceEvents>()
            .0
            .drain(..)
            .collect()
    }

    /// Nimmt die gesammelten Ereignisse der Status-Effekte (Issue #57). Ändert
    /// den Zustands-Hash nicht.
    pub fn drain_status_events(&mut self) -> Vec<crate::status::StatusEvent> {
        self.world
            .resource_mut::<crate::status::StatusEvents>()
            .0
            .drain(..)
            .collect()
    }

    /// Setzt das Bedürfnis `need` des Agenten `id` ab jetzt auf `value`. `false`, wenn es
    /// den Agenten oder das Bedürfnis nicht gibt. Den Weckreiz einer laufenden Interaktion
    /// rechnet es nicht neu. Nur für Tests (Feature `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_need_for_test(&mut self, id: AgentId, need: &str, value: f32) -> bool {
        let Some(&entity) = self.world.resource::<AgentIndex>().0.get(&id) else {
            return false;
        };
        let Some(mut needs) = self.needs_now(entity) else {
            return false;
        };
        let Some(old) = needs.values.get_mut(need) else {
            return false;
        };
        *old = value.clamp(0.0, 100.0);
        self.world.entity_mut(entity).insert(needs);
        true
    }

    /// Nimmt alle offenen Stellen weg: Im Autopilot bewirbt sich der Spieler dann nicht
    /// (Notiz 0065). Nur für Tests (Feature `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn close_openings_for_test(&mut self) {
        let mut catalog = self
            .world
            .resource_mut::<crate::business::BusinessCatalog>();
        for spec in catalog.0.values_mut() {
            spec.def.openings.clear();
        }
    }

    /// Setzt beim Agenten `id` den Status-Effekt `status` (Issue #57). `false`,
    /// wenn es den Agenten oder den Effekt nicht gibt. Nur für Tests (Feature
    /// `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_status_for_test(&mut self, id: AgentId, status: &str, intensity: f32) -> bool {
        let Some(&entity) = self.world.resource::<AgentIndex>().0.get(&id) else {
            return false;
        };
        crate::status::set_status(
            &mut self.world,
            entity,
            status,
            intensity,
            crate::status::StatusSource::Test,
        )
    }

    /// Sperrt einen Ort oder hebt die Sperre auf. Nur für Tests (Feature
    /// `test-hooks`), bis es einen Intent zum Auf- und Abschließen gibt.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_place_locked(&mut self, place: PlaceId, locked: bool) {
        let mut locks = self.world.resource_mut::<PlaceLocks>();
        if locked {
            locks.0.insert(place);
        } else {
            locks.0.remove(&place);
        }
    }

    /// Erzeugt eine Instanz eines Smart Objects aus dem Katalog der `Registry`
    /// und trägt sie in [`ObjectIndex`] ein. Doppelte `ObjectId`s werden abgelehnt.
    /// Kurzform von [`Self::spawn_object_with`] mit vollem Startzustand.
    pub fn spawn_object(
        &mut self,
        id: ObjectId,
        type_id: &str,
        place: PlaceId,
    ) -> Result<Entity, InteractionError> {
        self.spawn_object_with(id, type_id, place, ObjectStart::default())
    }

    /// Wie [`Self::spawn_object`], mit Startzustand aus Viertel oder Szenario
    /// (Issue #54). Einen eigenen Zufall (`ObjectState::wear_rng`) bekommt das
    /// Objekt nur, wenn sein Typ ausfallen kann und sein Ort ein
    /// Eigentümerkonto hat ([`crate::maintenance::OwnerDirectory`], O19).
    pub fn spawn_object_with(
        &mut self,
        id: ObjectId,
        type_id: &str,
        place: PlaceId,
        start: ObjectStart,
    ) -> Result<Entity, InteractionError> {
        if id == ObjectId::NONE {
            return Err(InteractionError::ReservedObjectId(id));
        }
        if self.world.resource::<ObjectIndex>().0.contains_key(&id) {
            return Err(InteractionError::DuplicateObjectId(id));
        }
        let def = self
            .world
            .resource::<ObjectCatalog>()
            .objects
            .get(type_id)
            .cloned()
            .ok_or_else(|| InteractionError::UnknownObjectType(type_id.to_owned()))?;
        let rng = self
            .has_wear_rng(type_id, place)
            .then(|| object_rng(self.seed(), id));
        let state = ObjectState::new(&def, start, rng);
        let type_id = def.id;
        Ok(self.insert_object(SmartObject { id, type_id, place }, state))
    }

    /// Bekommt ein Objekt dieses Typs an diesem Ort einen eigenen Zufall
    /// (`ObjectState::wear_rng`)? Nur, wenn der Typ ausfallen kann und der Ort ein
    /// Eigentümerkonto hat.
    pub(crate) fn has_wear_rng(&self, type_id: &str, place: PlaceId) -> bool {
        let wear = &self.world.resource::<crate::maintenance::WearCatalog>().0;
        let owners = self.world.resource::<crate::maintenance::OwnerDirectory>();
        wear.get(type_id)
            .is_some_and(crate::maintenance::WearSpec::can_fail)
            && owners.owner_of(place).is_some()
    }

    /// Stellt ein Objekt mit fertigem Zustand auf und trägt es in alle Indizes
    /// ein (Spawn und Laden eines Speicherstands).
    pub(crate) fn insert_object(&mut self, object: SmartObject, state: ObjectState) -> Entity {
        let SmartObject { id, place, .. } = object;
        let heating = self
            .world
            .resource::<ObjectCatalog>()
            .objects
            .get(&object.type_id)
            .is_some_and(|def| def.tags.iter().any(|t| t == city_content::HEATING_TAG));
        let wears = self
            .world
            .resource::<crate::maintenance::WearCatalog>()
            .0
            .contains_key(&object.type_id);
        let entity = self.world.spawn((object, state)).id();
        self.world
            .resource_mut::<ObjectIndex>()
            .0
            .insert(id, entity);
        self.world
            .resource_mut::<ObjectsByPlace>()
            .insert(place, id, entity);
        if heating {
            self.world
                .resource_mut::<RoomClimate>()
                .register_heater(id, entity);
        }
        if wears {
            self.world
                .resource_mut::<crate::maintenance::WearSlots>()
                .insert(id);
        }
        entity
    }

    /// Stellt die Möbel des Viertels `district` auf und erzeugt aus der
    /// Belegung seiner Wohnungen Haushalte und Bewohner (1.10, Notiz 0011).
    ///
    /// Bewohner starten im ersten Raum ihrer Wohnung, kennen Wohnung,
    /// Arbeitsort und die Läden der eigenen Straße. Wohnungen mit `Player`
    /// oder `Vacant` bekommen Möbel, aber keine Bewohner. Jeder Haushalt in
    /// einem Gebäude mit Eigentümerkonto bekommt einen Mietvertrag (Issue
    /// #55). Bei einem Fehler bleibt die Welt unverändert.
    pub fn populate_district(
        &mut self,
        registry: &Registry,
        district: &str,
    ) -> Result<PopulationSummary, PopulationError> {
        if self
            .world
            .resource::<Households>()
            .0
            .values()
            .any(|h| h.district == district)
        {
            return Err(PopulationError::AlreadyPopulated(district.to_owned()));
        }
        let taken_objects = self
            .world
            .resource::<ObjectIndex>()
            .0
            .keys()
            .copied()
            .collect();
        let taken_agents = self
            .world
            .resource::<AgentIndex>()
            .0
            .keys()
            .copied()
            .collect();
        let taken_households = self
            .world
            .resource::<Households>()
            .0
            .keys()
            .copied()
            .collect();
        let plan = plan_population(
            registry,
            district,
            self.world.resource::<WorldSeed>().0,
            &taken_objects,
            &taken_agents,
            &taken_households,
        )?;
        // Rollen vorab prüfen, damit `spawn_agent_with_role` nicht mittendrin scheitert.
        let catalog = &self.world.resource::<RoleCatalog>().roles;
        if let Some(r) = plan
            .households
            .iter()
            .flat_map(|h| &h.residents)
            .find(|r| !catalog.contains_key(&r.role))
        {
            return Err(PopulationError::Role(RoleError::UnknownRole(
                r.role.clone(),
            )));
        }
        let object_types = &self.world.resource::<ObjectCatalog>().objects;
        if let Some(obj) = plan
            .objects
            .iter()
            .find(|o| !object_types.contains_key(&o.type_id))
        {
            return Err(PopulationError::Object(
                InteractionError::UnknownObjectType(obj.type_id.clone()),
            ));
        }

        // Konten vorab planen und prüfen, damit ein Fehler die Welt nicht
        // halb verändert.
        let accounts = plan_accounts(
            registry,
            district,
            plan.households.iter().map(|h| (h.household.id, &h.start)),
        );
        if let Some(taken) = accounts
            .iter()
            .find(|a| self.world.resource::<Ledger>().get(&a.id).is_some())
        {
            return Err(PopulationError::IdCollision {
                kind: "Konto",
                key: taken.id.to_string(),
            });
        }
        // Mietverträge ebenso: Haushalt, Wohnkostenanteil, Bedingungen.
        let contracts: Vec<(HouseholdId, bool, ContractTerms)> = plan
            .households
            .iter()
            .filter_map(|h| {
                let terms = contract_terms(registry, district, &h.household.unit)?;
                let housing_benefit = h.start.housing_benefit.unwrap_or(true);
                Some((h.household.id, housing_benefit, terms))
            })
            .collect();
        let mut contract_ids = BTreeSet::new();
        if let Some((.., terms)) = contracts.iter().find(|(.., terms)| {
            check_terms_free(&self.world, terms).is_err() || !contract_ids.insert(terms.id)
        }) {
            return Err(PopulationError::IdCollision {
                kind: "Vertrag",
                key: terms.unit.0.clone(),
            });
        }

        // Raumklima vor Möbeln und Bewohnern: Startwerte aus `balance.ron`.
        crate::climate::init_district(&mut self.world, registry, district);
        // Eigentümer der Orte vor den Möbeln (Issue #54): Davon hängt ab, ob
        // ein Objekt einen eigenen Zufall bekommt.
        let owners = crate::maintenance::OwnerDirectory::plan(registry, district);
        self.world
            .resource_mut::<crate::maintenance::OwnerDirectory>()
            .by_place
            .extend(owners);
        self.world
            .resource_mut::<crate::maintenance::UnitIndex>()
            .add_district(registry, district);
        self.world
            .resource_mut::<crate::maintenance::OwnerPolicies>()
            .add_district(registry, district);
        let mut summary = PopulationSummary {
            objects: plan.objects.len(),
            households: plan.households.len(),
            residents: 0,
        };
        // Startausfälle (Issue #54, Entwurf 3.5) nach allen Objekten,
        // Haushalten und Konten des Viertels, in `ObjectId`-Reihenfolge.
        let mut start_failures: Vec<ObjectId> = plan
            .objects
            .iter()
            .filter(|o| o.start.broken == Some(true))
            .map(|o| o.id)
            .collect();
        start_failures.sort_unstable();
        for obj in plan.objects {
            self.spawn_object_with(obj.id, &obj.type_id, obj.place, obj.start)?;
        }
        let pantry_starts: Vec<(HouseholdId, Option<u32>)> = plan
            .households
            .iter()
            .map(|h| (h.household.id, h.start.pantry_per_member))
            .collect();
        let craft_role = self
            .world
            .resource::<crate::craft::CraftCatalog>()
            .role
            .clone();
        let mut craft_staff = Vec::new();
        for hh in plan.households {
            for r in hh.residents {
                if r.role == craft_role {
                    craft_staff.push((r.id, r.workplace));
                }
                let entity = self.spawn_agent_with_role(r.id, r.role, r.workplace)?;
                let home = hh
                    .household
                    .home
                    .expect("beim Bevölkern hat jeder eine Wohnung");
                self.place_agent(entity, home, hh.known.clone());
                self.world
                    .entity_mut(entity)
                    .insert((r.identity, HouseholdMember(hh.household.id)));
                summary.residents += 1;
            }
            self.world
                .resource_mut::<Households>()
                .0
                .insert(hh.household.id, hh.household);
        }
        for account in accounts {
            let mut directory = self.world.resource_mut::<AccountDirectory>();
            for place in &account.places {
                directory
                    .business_by_place
                    .insert(*place, account.id.clone());
            }
            self.world
                .resource_mut::<Ledger>()
                .open_account(account.id, account.opening, account.overdraft)
                .expect("Konten wurden vorab geprüft");
        }
        // Mietverträge samt Kautionskonten nach Haushalten, Konten und
        // Eigentümern (Issue #55).
        let now = self.now();
        for (tenant, housing_benefit, terms) in contracts {
            debug_assert_eq!(
                (self.world.resource::<Households>().0[&tenant].home).and_then(|home| {
                    let owners = self.world.resource::<crate::maintenance::OwnerDirectory>();
                    owners.owner_of(home)
                }),
                Some(&terms.landlord)
            );
            open_contract(&mut self.world, terms, tenant, housing_benefit, now)
                .expect("Verträge wurden vorab geprüft");
        }
        // Betriebe nach den Konten: Katalog, heute und ggf. morgen (Issue #51).
        crate::business::add_district(&mut self.world, registry, district);
        // Startvorrat der Haushalte nach dem Startbestand der Betriebe
        // (Issue #52, Entwurf 8.4): Die Reihenfolge legt die Item-IDs fest.
        crate::household::stock_start_pantry(&mut self.world, &pantry_starts);
        // Handwerksbetrieb des Viertels (Issue #54, Entwurf 6.1).
        let craftsmen: Vec<AgentId> = craft_staff.iter().map(|&(id, _)| id).collect();
        self.world
            .resource_mut::<crate::craft::CraftCatalog>()
            .add_staff(district, craft_staff);
        // Werkzeug und Ersatzteil je Handwerker (Entwurf 6.5), nach den
        // Konten und dem Startvorrat.
        for agent in craftsmen {
            crate::craft::ensure_equipment(&mut self.world, agent);
        }
        // Einheiten mit möglichem Melder erst jetzt, mit Haushalten und
        // Personal; dann die Startausfälle (Issue #54).
        crate::maintenance::reporters_changed(&mut self.world);
        for object in start_failures {
            crate::maintenance::register_failure(
                &mut self.world,
                object,
                crate::maintenance::FailureOrigin::Start,
            );
        }
        crate::goods::ground::add_district(&mut self.world, registry, district);
        self.world
            .resource_mut::<Districts>()
            .0
            .push(district.to_owned());
        settle_queues(&mut self.world);
        Ok(summary)
    }

    /// Startet intern eine Ein-Schritt-Interaktion nach dem Vertragsschema.
    /// Eingaben von außen laufen ausschließlich über `Intent::ChooseInteraction`.
    #[cfg(test)]
    pub(crate) fn start_interaction(
        &mut self,
        agent: Entity,
        object: Entity,
        interaction_id: &str,
        ctx: InteractionContext,
    ) -> Result<SimTime, InteractionError> {
        self.start_interaction_with_duration(agent, object, interaction_id, ctx, None)
    }

    /// Startet intern eine Interaktion mit expliziter Dauer (für deterministische Tests).
    #[cfg(test)]
    pub(crate) fn start_interaction_with_duration(
        &mut self,
        agent: Entity,
        object: Entity,
        interaction_id: &str,
        ctx: InteractionContext,
        duration_ticks: Option<u64>,
    ) -> Result<SimTime, InteractionError> {
        start_interaction_in_world(
            &mut self.world,
            agent,
            object,
            interaction_id,
            None,
            ctx,
            duration_ticks,
        )
    }

    /// Einen Tick simulieren: Systeme laufen für `now`, danach rückt die Uhr vor.
    pub fn step(&mut self) {
        // Ankünfte und markierte Orte der Warteschlangen sind am Ende jedes
        // Ticks abgearbeitet; Eingriffe außerhalb des Zeitplans rufen
        // `settle_queues` selbst.
        debug_assert!(
            self.world.resource::<Queues>().is_settled(),
            "Warteschlangen nicht abgeschlossen vor Tick {:?}",
            self.now()
        );
        self.schedule.run(&mut self.world);
        // Waren (Issue #49, Entwurf 1.2): Träger und Objekte gibt es, und
        // niemand ohne Task trägt unbezahlte Ware.
        #[cfg(all(debug_assertions, test))]
        let check = !self
            .world
            .contains_resource::<crate::goods::CraftedGoodsForTest>();
        #[cfg(all(debug_assertions, not(test)))]
        let check = true;
        #[cfg(debug_assertions)]
        if check {
            let violations = crate::goods::world_invariant_violations(&self.world);
            debug_assert!(
                violations.is_empty(),
                "Waren-Invarianten verletzt in Tick {:?}: {violations:?}",
                self.now()
            );
        }
        self.schedule_runs += 1;
        self.world.resource_mut::<Clock>().now = self.now() + 1;
    }

    /// Bis `target` (exklusive) simulieren.
    ///
    /// Mit `fast_path` werden Ticks übersprungen, in denen nachweislich nichts
    /// passiert (Ereignissprung). Sprungziel ist der früheste der Ticks: nächster
    /// Weckzeitpunkt eines Agenten, nächster periodischer Takt, nächster Intent,
    /// nächster Interaktionsabschluss, nächster Verfall einer Reservierung,
    /// nächstes 04:00-Tagesplan-Fenster (falls
    /// Rollen-Agenten vorhanden), nächste Ankunft eines Ausgezogenen, Ende des Zeitraffers, `target`. Das Ergebnis ist identisch zum Lauf
    /// ohne Sprung. Solange es Agenten in LOD 0 gibt oder ein Fokus welche
    /// heben kann, wird nicht gesprungen: Körper bewegen sich in jedem Tick,
    /// und wer unterwegs ist, kommt dem Fokus auch ohne Ereignis näher.
    pub fn run_until(&mut self, target: SimTime, fast_path: bool) {
        while self.now() < target {
            self.advance(target, fast_path);
        }
    }

    /// Ein Schritt auf `target` zu: mit `fast_path` ein Sprung, sonst oder wenn jetzt etwas
    /// ansteht ein gerechneter Tick. `true`, wenn gerechnet wurde.
    pub(crate) fn advance(&mut self, target: SimTime, fast_path: bool) -> bool {
        let now = self.now();
        if fast_path {
            let next = self.next_event_tick(now).min(target);
            if next > now {
                self.world.resource_mut::<Clock>().now = next;
                return false;
            }
        }
        self.step();
        true
    }

    /// Frühester Tick ab `now` (einschließlich), den der Ereignissprung rechnen
    /// muss: immer `now`, solange es LOD 0 gibt oder geben kann, der Spieler
    /// ansteht oder unbezahlte Ware trägt oder der Autopilot umschaltet. An der Kasse rechnet
    /// er auch die Ticks, in denen er wieder antritt oder eine Bezahlung weitergeht.
    pub(crate) fn next_event_tick(&self, now: SimTime) -> SimTime {
        crate::trace_span!("next_event_tick");
        if self.world.resource::<FullCount>().0 > 0
            || lod0_active(&self.world)
            || crate::player::is_shopping(&self.world)
            || crate::player::autopilot::switch_pending(&self.world)
        {
            return now;
        }
        let due = self.next_due_tick(now);
        crate::player::till::next_turn(&self.world, now).map_or(due, |turn| turn.min(due))
    }

    /// Frühester Tick ab `now` (einschließlich), an dem in LOD 2 etwas passiert.
    pub(crate) fn next_due_tick(&self, now: SimTime) -> SimTime {
        let wake = self.world.resource::<WakeQueue>().next_wake();
        let expiry = self.world.resource::<Reservations>().next_expiry();
        let intent = self.world.resource::<IntentQueue>().next_tick();
        let interaction_end = self.world.resource::<InteractionSchedule>().next_end();
        let plans = self.world.resource::<DayPlanTracker>().role_agents > 0
            || crate::player::autopilot::since(&self.world).is_some();
        let plan_window = plans.then(|| next_day_plan_window_tick(now));
        // Ladenschluss und Bau von morgen (Issue #51), aus dem gepflegten
        // Fahrplan statt über alle Betriebe (Issue #100). Steht ein Fenster
        // in `Closing`, liegt der Eintrag nicht nach `now`: Dann gilt `now`.
        let business = self
            .world
            .resource::<crate::business::BusinessSchedule>()
            .next;
        debug_assert_eq!(
            business.map(|t| t.max(now)),
            self.world
                .resource::<crate::business::Businesses>()
                .next_event_tick(now),
            "Fahrplan der Betriebe veraltet"
        );
        let shift = crate::player::job::next_due(&self.world, now);
        let substitute = crate::business::substitute::next_due(&self.world, now);
        let departure = self.world.resource::<Departures>().next_due();
        let bound = [
            wake,
            intent,
            interaction_end,
            expiry,
            plan_window,
            business,
            shift,
            substitute,
            departure,
        ]
        .into_iter()
        .flatten()
        .map(|t| t.max(now))
        .fold(next_periodic_tick(now), SimTime::min);
        crate::player::lapse::next_due(&self.world, now, bound)
    }

    /// Anzahl der Agenten.
    pub fn agent_count(&mut self) -> usize {
        self.world.query::<&Agent>().iter(&self.world).count()
    }

    /// Bedürfnisse eines Agenten zum aktuellen Zeitpunkt (analytisch
    /// fortgeschrieben, inklusive laufender Interaktion).
    pub fn needs_now(&self, agent: Entity) -> Option<Needs> {
        let needs = self.world.get::<Needs>(agent)?;
        let gains = active_gains(
            self.world.resource::<ObjectCatalog>(),
            self.world.get::<ActiveInteraction>(agent),
        );
        Some(needs_at(
            needs,
            self.now(),
            &agent_rates(&self.world, agent),
            &gains,
        ))
    }

    /// Mittelwert jedes Bedürfnisses über alle Agenten zum aktuellen Zeitpunkt
    /// (für Monitor und Reports).
    pub fn need_averages(&mut self) -> BTreeMap<String, f32> {
        let mut query = self.world.query::<(Entity, &Agent)>();
        let mut agents: Vec<(AgentId, Entity)> =
            query.iter(&self.world).map(|(e, a)| (a.id, e)).collect();
        // Fließkomma-Akkumulation in fester Reihenfolge.
        agents.sort_by_key(|(id, _)| *id);
        let mut sums: BTreeMap<String, (f32, u32)> = BTreeMap::new();
        for (_, entity) in agents {
            let Some(needs) = self.needs_now(entity) else {
                continue;
            };
            for (id, value) in &needs.values {
                let entry = sums.entry(id.clone()).or_default();
                entry.0 += value;
                entry.1 += 1;
            }
        }
        sums.into_iter()
            .map(|(id, (sum, n))| (id, sum / n as f32))
            .collect()
    }

    /// Hash über den deterministischen Zustand, nach stabiler ID sortiert.
    /// Debug-Daten (`DecisionLog`, Monitor-Statistiken) gehen nicht ein.
    pub fn state_hash(&mut self) -> u64 {
        self.state_hash_with(false)
    }

    /// Wie [`state_hash`](Self::state_hash), aber ohne LOD 0: Körper fehlen,
    /// `LodLevel::Full` zählt als `Abstract`, und Abgelegtes liegt, wo es ohne Körper läge.
    /// Gleich dem Hash desselben Laufs ohne LOD-0-Agenten, solange der Körper die Simulation
    /// sonst nicht verändert.
    /// Nur für Tests (Feature `test-hooks`).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn state_hash_masked(&mut self) -> u64 {
        self.state_hash_with(true)
    }

    /// Waren mit Zählern. Ohne LOD 0 liegt, was ein Körper vor seinen Füßen ablegte, dort, wo
    /// es ohne ihn läge (`goods::ground::BodyDrops`).
    fn hash_items(&self, h: &mut StateHasher, mask_lod0: bool) {
        let items = self.world.resource::<Items>();
        #[cfg(any(test, feature = "test-hooks"))]
        if mask_lod0
            && let Some(drops) = self.world.get_resource::<crate::goods::ground::BodyDrops>()
        {
            return items.without_bodies(&drops.0).hash_into(h);
        }
        let _ = mask_lod0;
        items.hash_into(h);
    }

    fn state_hash_with(&mut self, mask_lod0: bool) -> u64 {
        crate::trace_span!("state_hash");
        let mut h = StateHasher::default();
        h.write_u64(self.now().ticks());
        h.write_u64(self.world.resource::<WorldSeed>().0);
        self.world.resource::<SimInputs>().hash_into(&mut h);

        h.write_u64(self.world.resource::<WakeCounter>().0);
        self.world.resource::<PlaceLocks>().hash_into(&mut h);
        self.world.resource::<Reservations>().hash_into(&mut h);
        // Ansprüche auf Leergut (Issue #79).
        self.world
            .resource::<crate::goods::ItemClaims>()
            .hash_into(&mut h);
        // Warteschlangen und Mehrpersonen-Interaktionen (Issue #48).
        self.world.resource::<Queues>().hash_into(&mut h);
        self.world.resource::<Joints>().hash_into(&mut h);
        // Rufe „Kunde wartet“ (Issue #48).
        self.world.resource::<Calls>().hash_into(&mut h);
        self.world.resource::<Households>().hash_into(&mut h);
        // Kontenbuch und Daueraufträge; das Buchungsprotokoll nicht.
        self.world.resource::<Ledger>().hash_into(&mut h);
        self.world.resource::<StandingOrders>().hash_into(&mut h);
        // Waren mit Zählern (Issue #49); die Indizes nicht.
        self.hash_items(&mut h, mask_lod0);
        // Betriebe: Tage, Fenster mit Phase, Dienstzeiten, Zähler (Issue #51);
        // Katalog, Kundenfenster-Sicht und Fahrplan sind abgeleitet.
        self.world
            .resource::<crate::business::Businesses>()
            .hash_into(&mut h);
        // Haushaltsaufgaben, Zuständigkeiten und Zähler (Issue #52); die
        // Regeln sind abgeleitet.
        self.world
            .resource::<crate::household::HouseholdChores>()
            .hash_into(&mut h);
        // Bezieher der Sozialleistung je Zahltag (Issue #52).
        self.world
            .resource::<crate::economy::BenefitStats>()
            .hash_into(&mut h);
        // Defekte mit Zählern (Issue #54); Indizes, Staffeln, Einheiten,
        // Eigentümer und die Zeitleiste sind abgeleitet.
        self.world
            .resource::<crate::maintenance::Defects>()
            .hash_into(&mut h);
        // Aufträge mit Zählern (Issue #54); die Indizes und der Betrieb sind
        // abgeleitet.
        self.world
            .resource::<crate::craft::CraftJobs>()
            .hash_into(&mut h);
        // Mietverträge mit Zählern (Issue #55); Indizes, Regeln und die
        // Zeitleiste nicht.
        self.world.resource::<Contracts>().hash_into(&mut h);
        // Ausgezogene auf dem Weg (Issue #206); ohne sie nichts.
        let departures = self.world.resource::<Departures>();
        departures.hash_into(&mut h, mask_lod0);
        // Zufriedenheit der Mieter (Issue #56); Teilfaktoren und Regeln nicht.
        self.world.resource::<Satisfaction>().hash_into(&mut h);
        // Schwarzes Brett (Issue #170); ohne Spieler nichts.
        self.world
            .resource::<crate::player::GigBoard>()
            .hash_into(&mut h);
        // Räumung des Spielers (Issue #171); vorher nichts.
        self.world
            .resource::<crate::player::Lodging>()
            .hash_into(&mut h);
        // Hauskauf des Spielers (Notiz 0093); ohne Angebot nichts.
        self.world
            .resource::<crate::player::Estate>()
            .hash_into(&mut h);
        // Seine Inserate und Bewerber (Notiz 0098); ohne sie nichts.
        self.world
            .resource::<crate::player::Letting>()
            .hash_into(&mut h);
        // Postfach des Spielers (Issue #165); ohne Nachricht nichts.
        self.world
            .resource::<crate::player::Mailbox>()
            .hash_into(&mut h);
        // Zeitraffer des Spielers (Issue #166); ohne ihn nichts.
        if let Some(lapse) = self.lapse() {
            lapse.hash_into(&mut h);
        }
        // Lampen, die der Spieler gestellt hat (Issue #247); ohne sie nichts.
        self.world
            .resource::<crate::player::HandLamps>()
            .hash_into(&mut h);
        // Ebenso Türen, die er offen gelassen hat.
        self.world
            .resource::<crate::player::OpenDoors>()
            .hash_into(&mut h);

        let mut query = self.world.query::<(
            &Agent,
            &Needs,
            &SimLod,
            &AgentRng,
            &WakeStats,
            Option<&Role>,
            Option<&DayPlans>,
            Option<&ActiveInteraction>,
            (
                Option<&Personality>,
                Option<&Location>,
                Option<&KnownPlaces>,
                Option<&CurrentTask>,
            ),
            (
                Option<&Identity>,
                Option<&HouseholdMember>,
                Option<&TaskPenalties>,
            ),
            (
                Option<&Inbox>,
                Option<&Interrupted>,
                Option<&Body>,
                Has<PlayerControlled>,
                Option<&crate::player::PlayerActivity>,
                Option<&crate::ai::VisitedPlaces>,
                Option<&Autopilot>,
                Option<&Till>,
                Option<&Employment>,
            ),
        )>();
        let mut rows: Vec<_> = query.iter(&self.world).collect();
        rows.sort_by_key(|(a, ..)| a.id);
        for (
            agent,
            needs,
            lod,
            rng,
            stats,
            role,
            plan,
            active,
            ai,
            (identity, member, penalties),
            (inbox, interrupted, body, is_player, activity, visited, autopilot, till, job),
        ) in rows
        {
            h.write_u64(u64::from(agent.id.raw()));
            for (id, value) in &needs.values {
                h.write_str(id);
                h.write_f32(*value);
            }
            h.write_u64(needs.updated_at.ticks());
            let lod = if mask_lod0 {
                SimLod {
                    level: LodLevel::Abstract,
                    ..*lod
                }
            } else {
                *lod
            };
            hash_agent(&mut h, &lod, rng, stats);
            match role {
                Some(r) => {
                    h.write_u64(1);
                    h.write_str(&r.role_id);
                    match r.workplace {
                        Some(p) => {
                            h.write_u64(1);
                            h.write_u64(u64::from(p.raw()));
                        }
                        None => h.write_u64(0),
                    }
                }
                None => h.write_u64(0),
            }
            match plan {
                Some(p) => {
                    h.write_u64(1);
                    p.hash_into(&mut h);
                }
                None => h.write_u64(0),
            }
            match active {
                Some(act) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(act.object_id.raw()));
                    h.write_str(&act.interaction_id);
                    h.write_str(&act.slot);
                    if let Some(item) = act.item {
                        crate::reservations::hash_item_target(item, &mut h);
                    }
                    h.write_u64(act.ends_at.ticks());
                    // Nur bei aktiver Ausführung durch den Spieler.
                    if let Some(quality) = act.quality {
                        h.write_u64(u64::from(quality));
                    }
                }
                None => h.write_u64(0),
            }
            let (personality, location, known, chosen) = ai;
            hash_ai_state(&mut h, personality, location, known, chosen);
            match identity {
                Some(i) => {
                    h.write_u64(1);
                    i.hash_into(&mut h);
                }
                None => h.write_u64(0),
            }
            match member {
                Some(m) => {
                    h.write_u64(1);
                    h.write_u64(u64::from(m.0.raw()));
                }
                None => h.write_u64(0),
            }
            // Malus nach Abbrüchen (Notiz 0021).
            match penalties {
                Some(p) => {
                    h.write_u64(1);
                    p.hash_into(&mut h);
                }
                None => h.write_u64(0),
            }
            // Eingereihte Ereignisse und Marke nach einer Unterbrechung
            // (Issue #48).
            match inbox {
                Some(i) => {
                    h.write_u64(1);
                    i.hash_into(&mut h);
                }
                None => h.write_u64(0),
            }
            match interrupted {
                Some(i) => {
                    h.write_u64(1);
                    i.hash_into(&mut h);
                }
                None => h.write_u64(0),
            }
            // Körper in LOD 0 (Issue #119): ohne ihn wird nichts geschrieben.
            hash_body(&mut h, body.filter(|_| !mask_lod0));
            crate::player::hash_marker(&mut h, is_player);
            if let Some(autopilot) = autopilot {
                autopilot.hash_into(&mut h);
            }
            if let Some(till) = till {
                till.hash_into(&mut h);
            }
            if let Some(job) = job {
                job.hash_into(&mut h);
            }
            if let Some(activity) = activity {
                activity.hash_into(&mut h);
            }
            // Nur wer Runden geht (Issue #79).
            if let Some(visited) = visited {
                visited.hash_into(&mut h);
            }
        }

        let mut obj_query = self.world.query::<(&SmartObject, &ObjectState)>();
        let mut obj_rows: Vec<(&SmartObject, &ObjectState)> = obj_query.iter(&self.world).collect();
        // Brett, Palette und Regal gibt es nur für den Spieler (Issue #170).
        if self.player().is_none() {
            let world = &self.world;
            obj_rows.retain(|(o, _)| !crate::player::gig::only_with_player(world, &o.type_id));
        }
        obj_rows.sort_by_key(|(o, _)| o.id);
        h.write_u64(obj_rows.len() as u64);
        for (obj, state) in obj_rows {
            h.write_u64(u64::from(obj.id.raw()));
            h.write_str(&obj.type_id);
            h.write_u64(u64::from(obj.place.raw()));
            state.hash_into(&mut h);
        }
        // Raumtemperaturen, Abbauraten-Modifikatoren und Kälte-Exposition.
        hash_climate(&self.world, &mut h);
        // Status-Effekte, Auslösezähler und Krankheitstage (Issue #57).
        crate::status::hash_status(&self.world, &mut h);

        h.finish()
    }
}

/// Erzeugt einen Agenten (Kern von [`SimWorld::spawn_agent`]), auch aus einem System.
pub(crate) fn spawn_agent_in(world: &mut World, id: AgentId) -> Entity {
    assert!(
        !world.resource::<AgentIndex>().0.contains_key(&id),
        "Agent {id:?} existiert bereits"
    );
    let now = world.resource::<Clock>().now;
    let seed = world.resource::<WorldSeed>().0;
    let mut rng = agent_rng(seed, id);
    let lod = SimLod {
        level: Default::default(),
        next_wake: initial_wake(now, &mut rng),
    };
    let needs = world.resource::<NeedCurves>().0.values();
    let needs = Needs {
        values: needs.map(|n| (n.id.clone(), n.start)).collect(),
        updated_at: now,
    };
    let capacity = CarryCapacity::for_role(&world.resource::<ItemRules>().0, None);
    let entity = world
        .spawn((
            Agent { id },
            needs,
            lod,
            AgentRng(rng),
            WakeStats::default(),
            Personality::generate(seed, id),
            DecisionLog::default(),
            capacity,
        ))
        .id();
    world.resource_mut::<AgentIndex>().0.insert(id, entity);
    world
        .resource_mut::<WakeQueue>()
        .schedule(id, lod.next_wake);
    entity
}

/// Kern von [`SimWorld::spawn_agent_with_role`].
pub(crate) fn spawn_agent_with_role_in(
    world: &mut World,
    id: AgentId,
    role_id: String,
    workplace: Option<PlaceId>,
) -> Result<Entity, RoleError> {
    let role_def = world
        .resource::<RoleCatalog>()
        .roles
        .get(&role_id)
        .cloned()
        .ok_or_else(|| RoleError::UnknownRole(role_id.clone()))?;
    let now = world.resource::<Clock>().now;
    let seed = world.resource::<WorldSeed>().0;
    let plans = DayPlans::from_now(seed, id, now, &role_def);

    let entity = spawn_agent_in(world, id);
    let role = Role { role_id, workplace };
    // Personal je Laden (abgeleitet, Issue #49, Entwurf 6.4).
    world.resource_scope(|world, mut staff: Mut<crate::goods::BusinessStaff>| {
        staff.insert(world.resource::<PlaceIndex>(), id, (&role, &role_def));
    });
    let capacity = CarryCapacity::for_role(&world.resource::<ItemRules>().0, Some(&role_def));
    world.entity_mut(entity).insert((role, plans, capacity));
    world.resource_mut::<DayPlanTracker>().role_agents += 1;
    // Kundenfenster der Betriebe, zu deren Personal er gehört (Issue #51).
    crate::business::staff_changed(world, id);
    Ok(entity)
}

/// Kern von [`SimWorld::place_agent`].
pub(crate) fn place_agent_in(world: &mut World, agent: Entity, place: PlaceId, known: KnownPlaces) {
    world.entity_mut(agent).insert((Location { place }, known));
    // Abbauraten des Raums gelten ab jetzt (Raumklima, Notiz 0023).
    crate::climate::refresh_agent(world, agent);
}

/// Entfernt einen Agenten (Kern von [`SimWorld::despawn_agent`], Issue #55):
/// gibt Reservierung und belegten Slot frei und trägt ihn aus allen Indizes
/// und seinem Haushalt aus. Als freie Funktion, damit auch ein System mit
/// `&mut World` einen Agenten entfernen kann. `false`, wenn es ihn nicht gibt.
pub(crate) fn despawn_agent_in(world: &mut World, id: AgentId) -> bool {
    // Solange er noch zu finden ist.
    let posts = crate::business::posts_of(world, id);
    let Some(entity) = world.resource_mut::<AgentIndex>().0.remove(&id) else {
        return false;
    };
    // Wer beim Sammeln verschwindet, nimmt nichts mit.
    world.resource_mut::<crate::goods::ItemClaims>().release(id);
    let released = world.resource_mut::<Reservations>().release(id);
    if let Some(object) = released.and_then(|r| r.key.object()) {
        crate::queues::touch_object(world, object);
    }
    if let Some(active) = world.get::<ActiveInteraction>(entity).cloned() {
        if let Some(mut state) = world.get_mut::<ObjectState>(active.object_entity)
            && state.occupied_slots.get(&active.slot) == Some(&id)
        {
            state.occupied_slots.remove(&active.slot);
        }
        crate::queues::touch_object(world, active.object_id);
    }
    world.resource_mut::<InteractionSchedule>().remove(id);
    // Platz in einer Warteschlange räumen (Issue #48).
    if let Some(left) = world.resource_mut::<Queues>().leave(id) {
        crate::events::sources_changed(world, Some(left.queue), None);
    }
    // Rufe an ihn ruhen, auch eingereihte; er fällt aus allen `declined`.
    crate::events::forget_agent(world, id);
    // Joint verlassen: Partner einer laufenden Mehrpersonen-Interaktion
    // brechen mit „Mitakteur fehlt“ ab, ein wartender Slot wird frei.
    crate::joint::leave_joint(world, id);
    // Unbezahlte Ware zurück in die Auslage (Issue #49, Entwurf 4.5);
    // der Task verschwindet mit dem Agenten, also ohne Task-Ereignis.
    crate::goods::return_all_unpaid(world, id, crate::goods::ReturnCause::AgentRemoved);
    crate::player::gig::on_agent_removed(world, id);
    // Lohn einer Vertretung, solange es seine Haushaltskasse gibt (Notiz 0094).
    crate::business::substitute::on_agent_removed(world, id, entity);
    // Handwerker verlässt den Betrieb, sein Auftrag geht zurück in die
    // Schlange (Issue #54, Entwurf 7.3); vor dem Austragen aus dem
    // Haushalt.
    let now = world.resource::<Clock>().now;
    crate::craft::on_agent_removed(world, id, now);
    let mut household_left = None;
    if let Some(&HouseholdMember(hh)) = world.get::<HouseholdMember>(entity) {
        let mut households = world.resource_mut::<Households>();
        let mut moved_away = false;
        if let Some(household) = households.0.get_mut(&hh) {
            household.members.retain(|&m| m != id);
            // Ein Haushalt besteht, solange er Mitglieder hat.
            if household.members.is_empty() {
                households.0.remove(&hh);
                moved_away = true;
            }
        }
        if moved_away {
            // Vor dem Schließen der Kasse: Der Rest der Kaution geht mit
            // (Issue #55).
            crate::rent::on_household_dissolved(world, hh, now);
            close_household_account_in(world, hh, now);
            household_left = Some(AccountId::Household(hh));
        }
        // Aufgabe der Weggezogenen neu verteilen bzw. Datensatz des
        // aufgelösten Haushalts entfernen (Issue #52).
        crate::household::on_agent_removed(world, id, hh, moved_away, now);
    }
    // Was er trägt, geht mit; zieht der Haushalt weg, auch dessen Ware in
    // Objekten (Issue #49). Vor `despawn`, damit kein Posten bei einem
    // Agenten liegt, den es nicht mehr gibt.
    crate::goods::depart_with(world, id, household_left.as_ref());
    if world.get::<Role>(entity).is_some() {
        world.resource_mut::<DayPlanTracker>().role_agents -= 1;
        world
            .resource_mut::<crate::goods::BusinessStaff>()
            .remove(id);
    }
    if world.get::<Body>(entity).is_some() {
        world.resource_mut::<FullCount>().0 -= 1;
    }
    // Verwaiste Einträge der Weckwarteschlange überspringt `wake_agents`.
    world.despawn(entity);
    // Kundenfenster der Betriebe, in deren Dienstplan er stand, und
    // gehaltenes Personal (Issue #51).
    crate::business::forget_held(world, id);
    crate::business::staff_left(world, id, posts);
    // Seine Wohnung oder sein Laden hat vielleicht keinen Melder mehr (Issue #55).
    crate::maintenance::reporters_changed(world);
    // Außerhalb des Zeitplans: Was sich an Schlangen geändert hat, gleich
    // abschließen, sonst liefen voller Lauf und Ereignissprung
    // auseinander (Entwurf #48, Abschnitt 2.4).
    settle_queues(world);
    debug_assert!(
        {
            let households = &world.resource::<Households>().0;
            let mut contracts = world.resource::<Contracts>().active.values();
            contracts.all(|c| households.contains_key(&c.tenant))
        },
        "laufender Mietvertrag ohne Mieter"
    );
    true
}

/// Der letzte Bewohner ist fort: Das Restguthaben der Haushaltskasse geht
/// als protokollierter Abfluss „Wegzug“ in die Außenwelt. Das Konto
/// bleibt mit Stand null stehen (Erhaltung, Entscheidungsnotiz 0019).
pub(crate) fn close_household_account_in(world: &mut World, hh: HouseholdId, now: SimTime) {
    let account = AccountId::Household(hh);
    world.resource_scope(|world, mut ledger: Mut<Ledger>| {
        let Some(rest) = ledger.balance(&account).filter(|b| b.is_positive()) else {
            return;
        };
        let mut log = world.resource_mut::<Bookings>();
        let _ = post(
            &mut ledger,
            &mut log,
            now,
            Party::Account(account.clone()),
            Party::OutsideWorld(FlowCategory::MovingAway),
            rest,
            BookingPurpose::MovingAway,
        );
    });
    // Mit der letzten Buchung endet auch der letzte Rückblick des Spielers.
    crate::player::recap::close(world, hh, now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use city_core::{ObjectId, TimeScale, Vec3};
    use std::path::Path;

    fn registry() -> Registry {
        Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
    }

    fn sim(seed: u64) -> SimWorld {
        let mut sim = SimWorld::new(seed, &registry());
        for i in 0..10 {
            sim.spawn_agent(AgentId(i));
        }
        sim
    }

    #[test]
    fn same_seed_same_hash() {
        let mut a = sim(7);
        let mut b = sim(7);
        a.run_until(SimTime::at(0, 6, 0), true);
        b.run_until(SimTime::at(0, 6, 0), true);
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn fast_path_matches_full_run() {
        let mut full = sim(1);
        let mut fast = sim(1);
        let target = SimTime::at(0, 2, 0);
        full.run_until(target, false);
        fast.run_until(target, true);
        assert_eq!(full.now(), fast.now());
        assert_eq!(full.state_hash(), fast.state_hash());
    }

    #[test]
    fn fast_path_stops_exactly_at_intent_tick() {
        let mut s = sim(1);
        // Absichtlich nicht an einem periodischen Takt ausgerichtet.
        let tick = SimTime::at(0, 0, 7) + 1;
        assert!(!tick.is_aligned(SimTime::NEEDS_PERIOD));
        s.push_intent(tick, Intent::SetTimeScale(TimeScale::X20))
            .unwrap();
        s.run_until(SimTime::at(0, 1, 0), true);
        assert_eq!(s.inputs().time_scale, TimeScale::X20);
        assert_eq!(s.inputs().last_intent_tick, Some(tick));
    }

    #[test]
    fn intents_with_fast_path_match_full_run() {
        let intents = [
            (
                SimTime(37),
                Intent::SetFocus {
                    position: Vec3::new(1.0, 0.0, 2.0),
                },
            ),
            (
                SimTime(601),
                Intent::PlayerPose {
                    position: Vec3::new(3.0, 1.7, -4.0),
                    yaw: 90.0,
                    pitch: -5.0,
                },
            ),
            (SimTime(601), Intent::SetTimeScale(TimeScale::X5)),
            (
                SimTime(5_000),
                Intent::ChooseInteraction {
                    object: ObjectId(3),
                    interaction: "bed.sleep".into(),
                },
            ),
        ];
        let run = |fast: bool| {
            let mut s = sim(4);
            for (tick, intent) in intents.clone() {
                s.push_intent(tick, intent).unwrap();
            }
            s.run_until(SimTime::at(0, 2, 0), fast);
            s
        };
        let mut full = run(false);
        let mut fast = run(true);
        assert_eq!(full.inputs(), fast.inputs());
        assert_eq!(full.state_hash(), fast.state_hash());
        assert_eq!(fast.inputs().pending_choices.len(), 1);
    }

    #[test]
    fn intents_change_the_hash() {
        let mut with = sim(1);
        let mut without = sim(1);
        with.push_intent(SimTime(10), Intent::SetTimeScale(TimeScale::X5))
            .unwrap();
        with.run_until(SimTime(100), true);
        without.run_until(SimTime(100), true);
        assert_ne!(with.state_hash(), without.state_hash());
    }

    /// Mini-Viertel mit einem Eingriff in den Zustand des Objekts `key`
    /// (Issue #54, Akzeptanzpunkt 8a).
    fn mini_hash_with(key: &str, change: impl FnOnce(&mut ObjectState)) -> u64 {
        let reg = registry();
        let mut sim = SimWorld::new(1, &reg);
        sim.populate_district(&reg, "mini").unwrap();
        let id = crate::population::object_id("mini", key);
        let entity = sim.world.resource::<ObjectIndex>().0[&id];
        change(&mut sim.world.get_mut::<ObjectState>(entity).unwrap());
        sim.state_hash()
    }

    /// Issue #54 (13.1 Nr. 8a): Der Zustand in Tausendsteln steht im Hash,
    /// schon ein Tausendstel ändert ihn.
    #[test]
    fn hash_changes_with_condition() {
        let base = mini_hash_with("a_flat_1_faucet", |_| {});
        assert_eq!(base, mini_hash_with("a_flat_1_faucet", |_| {}));
        assert_ne!(
            base,
            mini_hash_with("a_flat_1_faucet", |s| s.condition_milli -= 1)
        );
    }

    /// Issue #54 (13.1 Nr. 8a): Die Position des Objekt-RNG steht im Hash,
    /// ebenso, ob ein Objekt überhaupt einen hat.
    #[test]
    fn hash_changes_with_wear_rng_position() {
        use rand_chacha::rand_core::Rng;
        let base = mini_hash_with("a_flat_1_faucet", |_| {});
        let drawn = mini_hash_with("a_flat_1_faucet", |s| {
            s.wear_rng.as_mut().unwrap().next_u64();
        });
        assert_ne!(base, drawn);
        assert_ne!(
            base,
            mini_hash_with("a_flat_1_faucet", |s| s.wear_rng = None)
        );
        assert_ne!(
            base,
            mini_hash_with("shelter_faucet", |s| {
                s.wear_rng = Some(crate::determinism::object_rng(1, ObjectId(0)));
            })
        );
    }

    /// Issue #54 (13.1 Nr. 8a): Das Flag `broken` steht im Hash, ein Defekt
    /// zusätzlich über `Defects` (Testhaken setzt nur das Flag, der Ausfall
    /// legt den Defekt an).
    #[test]
    fn hash_changes_with_broken() {
        let reg = registry();
        let run = |change: &dyn Fn(&mut SimWorld, ObjectId)| {
            let mut sim = SimWorld::new(1, &reg);
            sim.populate_district(&reg, "mini").unwrap();
            change(
                &mut sim,
                crate::population::object_id("mini", "a_flat_1_faucet"),
            );
            sim.state_hash()
        };
        let base = run(&|_, _| {});
        let flag = run(&|s, id| {
            s.set_object_flag(id, "broken", true);
        });
        let failed = run(&|s, id| {
            s.fail_object_for_test(id);
        });
        assert_ne!(base, flag);
        assert_ne!(flag, failed);
        assert_ne!(base, failed);
    }

    /// Issue #54 (13.1 Nr. 8a): Die Meldung eines Defekts steht im Hash.
    #[test]
    fn hash_changes_with_report() {
        let reg = registry();
        let run = |report: bool| {
            let mut sim = SimWorld::new(1, &reg);
            sim.populate_district(&reg, "mini").unwrap();
            sim.fail_object_for_test(crate::population::object_id("mini", "a_flat_1_faucet"));
            if report {
                let hh = sim
                    .world
                    .resource::<Households>()
                    .0
                    .values()
                    .find(|h| h.unit == "a_flat_1")
                    .unwrap()
                    .clone();
                let agent = hh.members[0];
                let entity = sim.world.resource::<AgentIndex>().0[&agent];
                let now = sim.now();
                crate::maintenance::report_on_pick(&mut sim.world, agent, entity, now);
                assert!(sim.defects().unreported.is_empty());
            }
            sim.state_hash()
        };
        assert_ne!(run(false), run(true));
    }

    #[test]
    fn intent_for_past_tick_is_an_error() {
        let mut s = sim(1);
        s.run_until(SimTime(100), true);
        assert!(
            s.push_intent(SimTime(99), Intent::SetTimeScale(TimeScale::X5))
                .is_err()
        );
        assert!(
            s.push_intent(SimTime(100), Intent::SetTimeScale(TimeScale::X5))
                .is_ok()
        );
    }

    #[test]
    fn needs_decay_over_time() {
        let mut s = sim(1);
        let agent = s.world.resource::<AgentIndex>().0[&AgentId(0)];
        let before = s.needs_now(agent).unwrap();
        s.run_until(SimTime::at(0, 1, 0), true);
        let after = s.needs_now(agent).unwrap();
        // Durst baut 10 Punkte pro Stunde ab (content/needs.ron).
        assert!((before.values["thirst"] - after.values["thirst"] - 10.0).abs() < 1e-3);
        // Ohne Interaktion bleibt der gespeicherte Stand unverändert.
        assert_eq!(s.world.get::<Needs>(agent).unwrap(), &before);
    }

    fn spawn_all(seed: u64, ids: impl IntoIterator<Item = u32>) -> SimWorld {
        let mut sim = SimWorld::new(seed, &registry());
        for i in ids {
            sim.spawn_agent(AgentId(i));
        }
        sim
    }

    /// Abnahme #9: Lauf mit und ohne Ereignissprung über 3 Spieltage identisch.
    #[test]
    fn fast_path_matches_full_run_over_three_days() {
        let target = SimTime::at(3, 0, 0);
        let mut full = spawn_all(11, 0..30);
        let mut fast = spawn_all(11, 0..30);
        for day in 1..=3 {
            let t = SimTime::at(day, 0, 0);
            full.run_until(t, false);
            fast.run_until(t, true);
            assert_eq!(full.state_hash(), fast.state_hash(), "Tag {day}");
        }
        assert_eq!(full.now(), target);
        assert_eq!(full.schedule_runs(), target.ticks());
        // Der Sprung spart den Großteil der Schedule-Läufe.
        assert!(fast.schedule_runs() * 10 < full.schedule_runs());
    }

    /// Abnahme #9: Spawn-Reihenfolge (und damit Entity-IDs) ändert nichts.
    #[test]
    fn spawn_order_does_not_matter() {
        let mut forward = spawn_all(3, 0..50);
        let mut backward = spawn_all(3, (0..50).rev());
        let target = SimTime::at(0, 12, 0);
        forward.run_until(target, true);
        backward.run_until(target, true);
        assert_eq!(forward.state_hash(), backward.state_hash());
    }

    /// Abnahme #9: Agenten mit gleichem Weckzeitpunkt laufen in `AgentId`-Reihenfolge.
    #[test]
    fn same_wake_tick_runs_in_id_order() {
        let ids = [7, 2, 9, 4];
        let mut s = spawn_all(1, ids);
        let wake = SimTime(100);
        for id in ids {
            let entity = s.world.resource::<AgentIndex>().0[&AgentId(id)];
            s.world.get_mut::<SimLod>(entity).unwrap().next_wake = wake;
            s.world
                .resource_mut::<WakeQueue>()
                .schedule(AgentId(id), wake);
        }
        s.run_until(wake + 1, true);

        let mut query = s.world.query::<(&Agent, &WakeStats)>();
        let mut rows: Vec<_> = query
            .iter(&s.world)
            .map(|(a, st)| (st.last_order, a.id))
            .collect();
        rows.sort();
        let order: Vec<u32> = rows.iter().map(|(_, id)| id.raw()).collect();
        assert_eq!(order, vec![2, 4, 7, 9]);
        let stats: Vec<_> = query.iter(&s.world).map(|(_, st)| st.wakes).collect();
        assert!(
            stats.iter().all(|&w| w == 1),
            "jeder genau einmal: {stats:?}"
        );
    }

    #[test]
    fn agents_wake_repeatedly() {
        let mut s = spawn_all(5, 0..10);
        s.run_until(SimTime::at(0, 6, 0), true);
        let mut query = s.world.query::<(&WakeStats, &SimLod)>();
        for (stats, lod) in query.iter(&s.world) {
            // 6 Stunden bei 10–60 Minuten Wartezeit: mindestens 5 Weckungen.
            assert!(stats.wakes >= 5, "{stats:?}");
            assert!(lod.next_wake >= s.now(), "{lod:?}");
        }
    }

    #[test]
    #[should_panic(expected = "existiert bereits")]
    fn duplicate_agent_id_panics() {
        spawn_all(1, [1, 1]);
    }

    /// Interaktionen und Tagespläne zusammen: Interaktionsenden mitten im
    /// 04:00-Fenster und außerhalb des 5-Minuten-Takts, Rollen-Agenten neben
    /// Agenten ohne Rolle. Lauf mit und ohne Ereignissprung muss identisch sein.
    #[test]
    fn interactions_and_day_plans_with_fast_path_match_full_run() {
        let run = |fast: bool| {
            let mut s = SimWorld::new(21, &registry());
            let roles = ["baker", "shopkeeper", "commuter", "retiree", "unemployed"];
            for (i, role) in roles.iter().enumerate() {
                s.spawn_agent_with_role(AgentId(i as u32), *role, None)
                    .unwrap();
            }
            let plain = s.spawn_agent(AgentId(40));
            let sleeper = s.world.resource::<AgentIndex>().0[&AgentId(1)];
            let bed = s.spawn_object(ObjectId(1), "bed", PlaceId(0)).unwrap();
            let toilet = s.spawn_object(ObjectId(2), "toilet", PlaceId(0)).unwrap();
            // Endet bei 04:00 + 5 Ticks, also mitten im Erzeugungsfenster.
            let in_window = SimTime::at(0, 4, 0).ticks() + 5;
            s.start_interaction_with_duration(
                sleeper,
                bed,
                "bed.sleep",
                InteractionContext::npc(true, false),
                Some(in_window),
            )
            .unwrap();
            // Endet bei Tick 1337, nicht auf einem periodischen Takt.
            s.start_interaction_with_duration(
                plain,
                toilet,
                "toilet.use",
                InteractionContext::npc(true, false),
                Some(1337),
            )
            .unwrap();
            // Hash direkt nach jedem Ereignis vergleichen, nicht nur am Ende:
            // Ein verspäteter Abschluss gleicht sich sonst bis zum Ziel wieder an.
            let checkpoints = [
                SimTime(1338),
                SimTime(in_window + 1),
                SimTime::at(0, 4, 0) + 16,
                SimTime::at(1, 4, 0) + 3,
                SimTime::at(1, 6, 0),
            ];
            let hashes: Vec<u64> = checkpoints
                .iter()
                .map(|&t| {
                    s.run_until(t, fast);
                    s.state_hash()
                })
                .collect();
            (s, hashes)
        };
        let (full, full_hashes) = run(false);
        let (fast, fast_hashes) = run(true);
        assert_eq!(full.now(), fast.now());
        assert_eq!(full_hashes, fast_hashes);
        assert!(fast.schedule_runs() * 10 < full.schedule_runs());
    }

    /// Issue #49: Jedes Feld eines Postens, der ID-Zähler und jeder Zähler
    /// gehen in den Zustands-Hash; die abgeleiteten Indizes nicht.
    #[test]
    fn items_in_state_hash() {
        use crate::economy::AccountId;
        use crate::execution::AbortReason;
        use crate::goods::{
            CarrySlot, CreateReason, DepartReason, ItemChange, ItemLocation, ItemStatus, Items,
            LoosePose, ReturnCause,
        };
        use city_core::{HouseholdId, ItemId, Money};

        let shop = AccountId::Business("mini/bakery".into());
        let home = AccountId::Household(HouseholdId(1));
        let bag = |agent| ItemLocation::Carried {
            agent: AgentId(agent),
            slot: CarrySlot::Bag,
        };
        let hand = |slot| ItemLocation::Carried {
            agent: AgentId(1),
            slot,
        };
        // Lose; jede Abweichung ist genau ein Feld.
        let loose = |room, x_cm, y_cm, yaw_deg, since| ItemLocation::Loose {
            room: PlaceId(room),
            pose: LoosePose {
                x_cm,
                y_cm,
                yaw_deg,
            },
            since: SimTime(since),
        };
        /// Ein Posten mit allen Feldern; `base()` ist der Bezugsposten.
        struct Post {
            good: &'static str,
            qty: u32,
            owner: Option<AccountId>,
            status: ItemStatus,
            at: ItemLocation,
        }
        let base = || Post {
            good: "bread",
            qty: 1,
            owner: Some(shop.clone()),
            status: ItemStatus::Owned,
            at: bag(1),
        };
        let applied = |post: Post| {
            let mut items = Items::default();
            items
                .apply(&[ItemChange::Create {
                    good: post.good.into(),
                    qty: post.qty,
                    owner: post.owner,
                    status: post.status,
                    at: post.at,
                    reason: CreateReason::Initial,
                }])
                .unwrap();
            items
        };
        let hash_of = |items: Items| {
            let mut s = sim(3);
            *s.world_mut().resource_mut::<Items>() = items;
            s.state_hash()
        };
        let reference = hash_of(applied(base()));
        assert_eq!(reference, hash_of(applied(base())));
        assert_ne!(reference, hash_of(Items::default()));
        let unpaid = |display| ItemStatus::Unpaid {
            display: ObjectId(display),
        };

        let variants: Vec<(&str, Items)> = vec![
            (
                "Warentyp",
                applied(Post {
                    good: "snack",
                    ..base()
                }),
            ),
            ("Menge", applied(Post { qty: 2, ..base() })),
            (
                "Eigentümer",
                applied(Post {
                    owner: Some(home.clone()),
                    ..base()
                }),
            ),
            (
                "ohne Eigentümer",
                applied(Post {
                    owner: None,
                    ..base()
                }),
            ),
            (
                "Status unbezahlt",
                applied(Post {
                    status: unpaid(5),
                    ..base()
                }),
            ),
            (
                "Auslage",
                applied(Post {
                    status: unpaid(6),
                    ..base()
                }),
            ),
            (
                "Träger",
                applied(Post {
                    at: bag(2),
                    ..base()
                }),
            ),
            (
                "im Objekt",
                applied(Post {
                    at: ItemLocation::InObject {
                        object: ObjectId(1),
                    },
                    ..base()
                }),
            ),
            (
                "linke Hand",
                applied(Post {
                    at: hand(CarrySlot::LeftHand),
                    ..base()
                }),
            ),
            (
                "rechte Hand",
                applied(Post {
                    at: hand(CarrySlot::RightHand),
                    ..base()
                }),
            ),
            (
                "beide Hände",
                applied(Post {
                    at: hand(CarrySlot::BothHands),
                    ..base()
                }),
            ),
            (
                "lose",
                applied(Post {
                    at: loose(1, 10, 20, 30, 40),
                    ..base()
                }),
            ),
            (
                "lose: Raum",
                applied(Post {
                    at: loose(2, 10, 20, 30, 40),
                    ..base()
                }),
            ),
            (
                "lose: x",
                applied(Post {
                    at: loose(1, -10, 20, 30, 40),
                    ..base()
                }),
            ),
            (
                "lose: y",
                applied(Post {
                    at: loose(1, 10, 21, 30, 40),
                    ..base()
                }),
            ),
            (
                "lose: Drehung",
                applied(Post {
                    at: loose(1, 10, 20, 31, 40),
                    ..base()
                }),
            ),
            (
                "lose: seit",
                applied(Post {
                    at: loose(1, 10, 20, 30, 41),
                    ..base()
                }),
            ),
            (
                "lose, herrenlos",
                applied(Post {
                    owner: None,
                    at: loose(1, 10, 20, 30, 40),
                    ..base()
                }),
            ),
            ("erzeugt als Rest", {
                let mut items = applied(base());
                items
                    .raw_mut()
                    .1
                    .created
                    .insert(("bread".into(), CreateReason::Remains), 1);
                items
            }),
            ("Abgang Entsorgung", {
                let mut items = applied(base());
                items
                    .raw_mut()
                    .1
                    .departed
                    .insert(("bread".into(), DepartReason::Disposal), 1);
                items
            }),
            ("Abgang Großhandel", {
                let mut items = applied(base());
                items
                    .raw_mut()
                    .1
                    .departed
                    .insert(("bread".into(), DepartReason::Wholesale), 1);
                items
            }),
            ("ID-Zähler", {
                let mut items = applied(base());
                *items.raw_mut().0 += 1;
                items
            }),
            ("erzeugt", {
                let mut items = applied(base());
                *items
                    .raw_mut()
                    .1
                    .created
                    .get_mut(&("bread".to_owned(), CreateReason::Initial))
                    .unwrap() += 1;
                items
            }),
            ("verbraucht", {
                let mut items = applied(base());
                items.raw_mut().1.consumed.insert("bread".into(), 0);
                items
            }),
            ("abgegangen", {
                let mut items = applied(base());
                items
                    .raw_mut()
                    .1
                    .departed
                    .insert(("bread".into(), DepartReason::MovingAway), 1);
                items
            }),
            ("verkauft", {
                let mut items = applied(base());
                items
                    .raw_mut()
                    .1
                    .sold
                    .insert((shop.clone(), "bread".into()), 1);
                items
            }),
            ("Umsatz", {
                let mut items = applied(base());
                items.raw_mut().1.revenue.insert(shop.clone(), Money(350));
                items
            }),
            ("zurückgegeben", {
                let mut items = applied(base());
                items
                    .raw_mut()
                    .1
                    .returned
                    .insert(("bread".into(), ReturnCause::AgentRemoved), 1);
                items
            }),
            ("Rückgabegrund", {
                let mut items = applied(base());
                items.raw_mut().1.returned.insert(
                    (
                        "bread".into(),
                        ReturnCause::Aborted(AbortReason::Impatience),
                    ),
                    1,
                );
                let mut other = applied(base());
                other.raw_mut().1.returned.insert(
                    ("bread".into(), ReturnCause::Aborted(AbortReason::TimeLimit)),
                    1,
                );
                assert_ne!(hash_of(items.clone()), hash_of(other));
                items
            }),
        ];
        let mut seen = vec![reference];
        for (name, items) in variants {
            assert!(items.check_invariants(), "{name}");
            let h = hash_of(items);
            assert!(!seen.contains(&h), "{name}: Hash unverändert");
            seen.push(h);
        }

        // Die Indizes sind abgeleitet: Derselbe Zustand über verschiedene
        // Wege (Teilen und wieder Zusammenfassen) hat denselben Hash.
        let mut direct = Items::default();
        direct
            .apply(&[ItemChange::Create {
                good: "bread".into(),
                qty: 2,
                owner: Some(shop.clone()),
                status: ItemStatus::Owned,
                at: ItemLocation::InObject {
                    object: ObjectId(1),
                },
                reason: CreateReason::Initial,
            }])
            .unwrap();
        let mut detour = direct.clone();
        detour
            .apply(&[ItemChange::Move {
                item: ItemId(1),
                qty: 1,
                to: ItemLocation::InObject {
                    object: ObjectId(2),
                },
                owner: Some(shop.clone()),
                status: ItemStatus::Owned,
            }])
            .unwrap();
        detour
            .apply(&[ItemChange::Move {
                item: ItemId(2),
                qty: 1,
                to: ItemLocation::InObject {
                    object: ObjectId(1),
                },
                owner: Some(shop.clone()),
                status: ItemStatus::Owned,
            }])
            .unwrap();
        *detour.raw_mut().0 = direct.last_id();
        assert_eq!(detour, direct);
        assert_eq!(hash_of(detour), hash_of(direct));
    }
}
