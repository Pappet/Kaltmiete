# Entwurf #54 (2.8): Verschleiß und Defekte, Mängelmeldung, Handwerker mit Aufträgen

**Stand des Codes:** Worktree `src-54`, detached auf main `5fdba7e`. Darin ist #49 vollständig, mit
#86: Kühlschränke, `staff.meal` im Arbeitsblock und zweiter Kiosk-Stehtisch.

**Vorausgesetzte Entwürfe.** #51 (2.5) und #52 (2.6) kommen **vor** #54 und gelten hier als
umgesetzt:

- **#51** in zwei Quellen:
  - **[#51 B]** ist der lokale Branch `claude/betriebe-51`. Gelesen nur mit `git show`. Fassung 2
    stützt sich auf **`e02c821`** „Personal bleibt bis zur leeren Schlange“; davor
    `3d663b2` „Ladenschluss und Weg hinaus“ und `c19a137` „Ruf bei Schichtbeginn“. Die Spitze ist
    inzwischen `729a974` (nur Tests an den Fixtures, für #54 ohne Belang). Der Branch
    bewegt sich noch. Jede Stelle, die von ihm abhängt, steht in 11.1 mit Commit.
  - **[#51 E §x]** ist der Entwurf `d51/design.md`. Laut Commit-Titeln fehlen auf dem Branch noch
    `ClosingTime`, Kennzahlen und Notiz 0026. Für diese Teile gilt der Entwurf.
- **[#52 E §x]** ist der Entwurf `d52/design.md`, Fassung 2. Davon ist nichts umgesetzt.

Abschnitt 11 nennt jede Stelle aus #51 und #52, auf die sich dieser Entwurf stützt. Ändert sich eine
davon, ist die betroffene Stelle hier mit **[#51]** bzw. **[#52]** markiert.

**Grundlagen.**

- Die Code-Karte `d54/map.md`, zitiert als „Karte §x“, mit den offenen Fragen F1–F12.
- Issue #54 und die Abgrenzungen aus #51, #52, #55, #56, #57, #58, #60, #61 (Q4, Q5, Q13, Q16,
  Q21, Q30, Q32, Q34), #79, #87, #88 und #89.
- Der Projektplan:
  - „Verschleiß und Defekte“ (`projektplan.md:657-666`);
  - „Beispiel-Definition in RON“ (`:624-654`);
  - das Durchspiel „Heizungsausfall im Winter“ (`:692-697`);
  - „Beispiel: Mangel als Vermieter beheben lassen“ (`:775-801`);
  - Kosten und Kompensationen (`:803-816`);
  - die Randfälle mit „Handwerker ausgelastet“ (`:1026`);
  - die Geldflüsse (`:403-404`).
- Die Notizen 0008, 0010, 0011, 0017, 0019, 0021, 0023, 0024 und 0025.

**Fassung 2.** Das ist nur ein Entwurf, ohne Produktionscode; gebaut wurde nichts. Fassung 2
arbeitet zwei Kritiken ein (Abschnitt 19, jeder Punkt mit Entscheidung). Fassung 1 liegt als
`d54/design.v1.md` daneben. Fragen, die Peter entscheiden muss, stehen in Abschnitt 17 mit
**[Peter]** und einer Empfehlung. Die Entscheidungsnotiz ist **0028**
(`docs/decisions/0028-verschleiss-maengel-handwerker.md`): 0026 gehört zu #51, 0027 zu #52.

**Nummern der Notizen.** Die Titel im Auftrag passen nicht zu den Dateien im Repo:

| Notiz | Titel im Repo |
|---|---|
| 0008 | „Abstrakte Ausführung: Reisen und Abbruch“ (darin der Zugang beim Betreten) |
| 0009 | „Slot-Reservierungen und Konfliktauflösung“ |
| 0016 | „Bedürfnisse im Tagesablauf“ |

Die Möblierung steht in 0010 („gehört im MVP dem Eigentümer“), die Notunterkunft in 0017. Dieser
Entwurf zitiert nach dem Repo.

**Gerechnet, nicht gemessen.** Gerechnet sind alle Aussagen zu:

- Nutzungen je Tag;
- Zeitpunkten erster Ausfälle;
- Temperaturverläufen;
- Durst ohne Wasserhahn;
- Laufzeit.

Gerechnet wurde aus Content-Werten und den Formeln im Code (2.1, 3.3, 8, 15.1). Gemessen wird erst
in der Umsetzung. Die Grenzen in 15.2 sind Merge-Bedingungen, keine Vorhersagen.

## Vorbemerkungen aus dem Lesen des Code

Sie ergänzen die Karte.

- **`condition` ist `u8`, die Profile sind Bruchteile.**
  - `per_use` und `per_day` liegen bei 0,05–0,6 (`objects.ron:10-92`). Auf einem `u8` ginge jeder
    Schritt unter 1 verloren.
  - Der einzige Schreiber ist `apply_completion_effects` (`objects.rs:437`), der einzige Leser
    `ObjectState::hash_into` (`:137`).
  - Ein Wechsel auf Festkomma ist billig (1.1).
- **Ohne gesetzten Startzustand fällt in `mini_7_tage` nichts aus.** Gerechnet nach den Profilen
  (2.1):
  - Heizung: −0,6 je Tag.
  - Wasserhahn: bei angenommenen 15–20 Nutzungen je Tag in einer Wohnung mit drei Personen
    rund −3 je Tag, also unter 35 nach etwa 22–28 Tagen.
  - Herd: rund −1,2 je Tag.
  - Bett: −0,15 je Tag.
  - Kausalketten brauchen deshalb Startzustände oder einen Testhaken.
- **Im 56-Tage-Lauf (#58) kommt eine Welle.** Alle Wasserhähne starten bei 100. Die
  Mehrpersonen-Wohnungen fallen also in denselben Tagen unter die Schwelle (R2). Das ist ein Befund
  für #58, kein Ziel von #54.
- **Eine kaputte Heizung heizt schon heute nicht.**
  - `heating_target` liefert `None` bei `broken` (`climate.rs:162-170`).
  - `update_climate` kühlt den Raum dann gegen die Außenkurve.
  - Am Klima ändert #54 nichts.
- **Bewohner meiden kaputte Objekte schon heute.**
  - `NotObjectFlag("broken")` sperrt die Nutzung (Test `object_flag_broken_blocks_interactions`,
    `objects.rs:1404`).
  - `start_failure` bricht mit `ObjectBroken` ab, wenn das Ziel bei Ankunft kaputt ist
    (`execution.rs:862-879`).
  - Notiz 0021 prüft kaputte Objekte nur beim Start, nicht in jedem Tick.
- **`MayModify` ist heute ein No-op** (`objects.rs:336-337`). Es muss in #54 ausgewertet werden:
  - Nach #51 verkauft der Kiosk `tools` (Tag `toolbox`) und `spare_parts` (Tags `spare_part`,
    `part_valve`) [#51 B 5c8e1db].
  - Ein `repair.*` mit `ConsumeTag` fällt nicht unter `moves_goods` (`goods.rs:1076-1083`). Es
    wäre also impliziter Kandidat (`ai.rs:1249`) für jeden Mieter mit gekauftem Werkzeug.
  - Selbstreparatur ist 5.3, nicht #54.
  - #54 wertet `MayModify` deshalb aus (1.7). Interaktionen mit `MayModify` sind keine impliziten
    Kandidaten, wie bei `moves_goods`: Sie laufen nur als Schritt eines Tasks (6.4).
- **Zur Laufzeit kennt niemand den Eigentümer.**
  - `PlaceMeta` hat `building_id`, aber keinen Eigentümer (`district.rs:362-375`).
  - `BuildingDef::owner` wird nur in `plan_accounts` gelesen (`economy.rs:535-584`).
- **`Order` braucht einen Agenten, Eigentümer sind keine** (#61 Q4). Der Kern ist deshalb eine
  Auftragsfunktion. Die Eigentümer-Regel ruft sie direkt; der Schritt `Order` ruft sie für Agenten
  (Abschnitte 5 und 7).
- **Der Pflicht-Term hängt am ersten Ziel des Tasks.**
  - `score_defined_task` setzt `is_staff` am Ort der ersten Interaktion (`ai.rs:1686`).
  - `score_task` vergibt den Pflicht-Term nur mit `is_duty && c.is_staff` (`ai.rs:2027`).
  - Ein Handwerker-Task, dessen erstes Ziel die Wohnung des Mieters ist, bekäme keinen
    Pflicht-Term, aber die harte Planstrafe. Er würde nie gewählt.
  - Der Handwerker-Task beginnt deshalb in der Werkstatt (6.4).
- **`HouseholdOnly` kennt kein „schon drin, also hinaus“.**
  - Die Betten liegen in `*_bedroom`. Der einzige Ausgang führt durch `*_living`, z. B.
    `mini.ron:1130-1132` für `a_flat_3`.
  - #51 hat die Regel nur für Kundenfenster [#51 B 0b5429e, `CustomerHours::admits`], #52 nur für
    die Notunterkunft [#52 E §7.2].
  - Ohne neue Regel steckt ein Handwerker nach einem Abbruch im Schlafzimmer fest (1.9).
- **`unlocked_places` gilt in `can_enter_inner` vor `locked_places`** [#51 B 0b5429e, Branch
  `district.rs:1026-1031`]. Eine Freigabe aus einem Auftrag überstimmt also auch eine
  abgeschlossene Wohnungstür. Das ist gewollt: Der Mieter öffnet dem Handwerker (1.9).
  - Sie gilt aber vor **jeder** Prüfung, auch vor `purpose`. Eine Freigabe öffnet also alle Orte
    der Einheit auch für Aktivitäten. Die implizite Kandidatensuche muss diese Orte deshalb
    selbst ausnehmen (1.9, Kritik 1 I6).
  - Sie überstimmt auch `task.avoided` (`execution.rs:1650-1651` legt es in `locked_places`).
    Der Lerneffekt „gemieden“ gilt an Auftragsorten also nicht (1.9, M9).
- **Der Satz `Periodic` läuft in jedem Tick** (`world.rs:131-171`). Jedes System prüft seine
  Zeit selbst, z. B. `update_climate` mit `is_aligned(NEEDS_PERIOD)` (`climate.rs:244`). Eine
  Spielminute hat 120 Ticks. `maintenance_tick` braucht deshalb dieselbe Rasterwache (3.2);
  sonst wirkte der Tagesverschleiß im vollen Lauf 120-mal je Minute, im Ereignissprung nur
  in den besuchten Ticks.
- **Der Ladenschluss aus #51 behandelt jeden außer Personal und Spieler als Kundschaft**
  [#51 B 3d663b2, e02c821]: `closed_for_customer` (Vorabbruch in `run_steps`, `must_leave`) und
  `unit_customers` (`close_shop`, Halten des Personals). Ein Handwerker an `bakery_radiator`
  würde abgebrochen und hielte das Personal fest. #54 nimmt ihn an genau diesen zwei Prädikaten
  aus (7.3).
- **Der Weg zum Wasser ohne Wasserhahn.**
  - Jede Wohnung hat genau einen `faucet` im Wohnraum.
  - Andere Durstquellen sind nur gekaufte Ware (`breakfast` +20, `snack` +35, `goods.ron:23`, `:31`)
    und die Pendlerschicht (`ChangeNeedOverTime("thirst", 10.0)`, `interactions.ron:214`).
  - Durst verfällt mit 10 je Stunde (`needs.ron:12`).
  - Fällt ein Hahn Freitagabend aus, kommt der Handwerker frühestens Montag. Das sind rund
    60 Stunden.
  - Die Reaktionszeit allein kann `CriticalNeeds` deshalb nicht halten. Es braucht einen festen
    Rückfall: Wasser in der Notunterkunft (8.2) [#52].
- **Die Notunterkunft ist den Bewohnern bekannt.**
  - Das Gemeindezentrum ist eine Einheit (`community`, `mini.ron:986-1043`). Ihr öffentlicher Raum
    `food_bank` hat Öffnungszeiten.
  - `street_shops` nimmt die Einheit deshalb in `KnownPlaces.permanent` auf
    (`population.rs:388-405`).
  - `places_in_unit` macht damit auch Schlafsaal und Notbad zu Kandidatenorten
    (`ai.rs:1174-1177`).
- **Der Wochenlohn eines Handwerkers mit Arbeitsort in der Außenwelt** kommt als
  `FlowCategory::CommuterWage` aus der Außenwelt (`economy.rs:788-795`). Es braucht keine eigene
  Kategorie (6.1).
- **Zwölf `outside_workplace` für elf Pendler** (`mini.ron:1094-1112`; gezählt: a_flat_1 2,
  a_flat_5 1, a_flat_6 1, b_flat_1 1, b_flat_3 2, b_flat_4 1, b_flat_6 1, c_flat_1 2). Der
  Handwerker bekommt eine eigene Werkstatt `craft_shop` und teilt sich die Plätze nicht.
- **Gegenstände in der Tasche sind unbegrenzt.** `CarrySlot::Bag` ist „unbegrenzt bis 2.15“
  (`goods.rs:37-41`). Werkzeug, das der Handwerker dauerhaft trägt, stört also nichts.
- **Der Großhandel ist schon ein Ort.** Er ist `wholesale` in `outside_world` (`mini.ron:1114-1118`,
  Portal `Tram(minutes: 20)`), wird aber von keinem Agenten betreten.

---

## 0. Ziele und Nicht-Ziele

**Ziele**

- **Verschleiß nach Profil.**
  - `per_use` wirkt beim Abschluss einer Interaktion am Objekt.
  - `per_day` wirkt im Tagestakt 04:00–05:15. Die Objekte sind auf 16 Fünf-Minuten-Schritte
    verteilt.
  - Geführt wird beides als Festkomma in Tausendsteln.
  - Toilette, Dusche und Backofen bekommen per Content das Profil 0 (`per_use`, `per_day` und
    `failure_below` auf 0), wie das Issue es sagt („werden dort auf 0 gesetzt“). Sie verschleißen
    nicht und haben keinen Objekt-RNG.
- **Ausfall.**
  - Liegt der Zustand unter `failure_below`, gilt die Wahrscheinlichkeit
    `(failure_below − condition) / failure_scale`.
  - Gewürfelt wird je Nutzung, bei passiven Objekten (`per_use == 0`, im MVP die Heizung) je Tag.
  - Der Zufall kommt aus einem eigenen RNG je Objekt im Hash.
  - Ausfallen kann nur ein Objekt mit Eigentümerkonto (O19, [Peter]; Empfehlung). Objekte der
    Stadt und der Außenwelt verschleißen, würfeln aber nicht: Niemand meldet oder repariert sie.
  - Ein Ausfall setzt `broken`, weckt die Warteschlangen und legt einen Defekt an.
- **Startzustand je Objekt** im Viertel (`PlacedObjectDef`) und je Szenario (`ScenarioDef.objects`).
  Ein ab Start kaputtes Objekt nimmt denselben Weg wie ein Ausfall zur Laufzeit.
- **Mängelmeldung als Datenobjekt.**
  - Gemeldet wird bei der ersten Aktionswahl eines wachen Haushaltsmitglieds in der Wohnung des
    Objekts (#61 Q21).
  - In Betrieben meldet das Personal am Arbeitsort.
  - Die Meldung hat Objekt, Einheit, Melder, Haushalt, Eigentümer und Zeitpunkt. Sie liegt im
    Hash und bleibt nach der Behebung mit `fixed_at` 14 Tage erhalten (für #56).
- **NPC-Eigentümer als Regel.**
  - Je Eigentümer-ID gilt eine Politik aus `balance.ron` mit der Reaktionszeit in Minuten oder
    „nie“.
  - Nach Ablauf der Frist vergibt die Regel einen Auftrag, wenn das Konto ihn deckt.
  - Eigentümer sind keine Agenten (#61 Q4).
- **Handwerksbetrieb in der Außenwelt** (Ort `craft_shop`, #61 Q5).
  - Je Viertel gibt es eine Auftragsschlange (FIFO).
  - Die gemeldete Wartezeit richtet sich nach der Auslastung, gerechnet in Arbeitsminuten der
    Schicht.
  - Der Preis wird bei der Vergabe festgesetzt: Anfahrt plus Arbeitszeit plus Teil.
  - Abgerechnet wird bei Abschluss vom Auftraggeber an die Außenwelt (`FlowCategory::CraftServices`).
- **Rolle `craftsman`.**
  - In `mini.ron` wird ein Arbeitsloser aus `a_flat_5` umbesetzt.
  - Werktags hat er Bereitschaft in der Werkstatt.
  - Ein Auftrags-Task führt Werkstatt → Wohnung → `repair.*` → Werkstatt.
  - Werkzeug und Ersatzteil sind echte Posten in seiner Tasche (`CreateReason::Equipment`).
  - Zugang zur Wohnung hat er für die Dauer des Auftrags.
- **Task-Schicht:** die Schrittart `Order` (vergeben) mit der Kompensation `CancelOrder`. Darin
  bleiben Anfahrtskosten bestehen, wenn der Handwerker schon unterwegs ist. Der Abbruchgrund
  `OrderCancelled` bekommt keinen Malus.
- **`MayModify` wird ausgewertet:** erfüllt für den beauftragten Handwerker am Auftragsobjekt. Der
  Arm für Eigentümer ist vorbereitet; in M2 gibt es keinen Agenten mit Eigentum.
- **`SetCondition { by_quality: true }`** zieht die Qualität aus dem `AgentRng` des Handwerkers,
  nur bei solchen Interaktionen.
- **Rückfall bis zur Reparatur.**
  - Bett, Bad und Wasser: Notunterkunft über `HomelessOrLacking` [#52]. Wasser kommt als neues
    `HomeNeed` dazu.
  - Herd: gekauftes Essen.
  - Heizung: kalter Raum, Komfort (#56 und #57 bauen darauf auf).
- **Ereignis `UrgentDefect`:** angelegt, ohne Empfänger.
- **Kennzahlen:**
  - Defekte, Meldungen und Behebungen je Objektart;
  - Reaktionszeit Meldung → Behebung;
  - Auslastung des Handwerkers;
  - offene Mängel und Aufträge;
  - Reparaturkosten und Kontostand je Eigentümer;
  - Stornos, Anfahrten, abgelaufene Zuteilungen, Rücksprünge in die Schlange;
  - Objekte unter ihrer Ausfallschwelle (für #58). Zustandsstufen kommen nicht (Issue „Nicht
    dazu“, Kritik 2 K3).
  - Dazu die Erwartung `RepairTime(max_hours)`.
- **Hash und Ereignissprung.**
  - Im Hash stehen `condition`, `broken`, Objekt-RNG, Meldungen, Aufträge und Zähler.
  - Alle Zeitpunkte von #54 liegen auf dem 5-Minuten-Raster, und `maintenance_tick` tut nur auf
    dem Raster etwas (Rasterwache wie `update_climate`). `next_event_tick` braucht deshalb
    keinen neuen Term.
  - Ereignissprung == voller Lauf.

**Nicht-Ziele**

- Aus dem Issue, „Nicht dazu“:
  - Wartung (`maintain.*`), Hausmeister;
  - Selbstreparatur (5.3), Mängelmeldung an den Spieler (5.5);
  - Defekte an Toilette, Dusche und Bauelementen;
  - Wasserkosten;
  - Zustandsstufen in der Darstellung (Phase 3b);
  - Mietminderung und Zufriedenheit (2.10, #56).
- Ein Notdienst am Wochenende (O8, [Peter]: Empfehlung ist eine Samstags-Halbschicht des
  Handwerkers als reiner Content). Bis dahin trägt die Notunterkunft die Lücke beim Wasser.
- Ein Agenten-Task für Eigentümer. Ihn braucht erst der Spieler als Vermieter in 5.5.
  - `Order` wird in #54 nur von einem Testtask benutzt.
  - Der Referenz-Task `defect.order_repair` steht in `tasks.ron` mit der Eingabe `object`. Tasks
    mit Eingaben sind nur als Untertask nutzbar, also nie selbst Kandidat (2.4).
- Zustellung des Ereignisses „dringender Mangel“ an jemanden. Es wird nur angelegt.
- Monitor-Ansichten (#60). Hier gibt es nur Report-Kennzahlen und einen Ereignispuffer, aus dem #60
  die Zeitleiste lesen kann.
- Mehrere Handwerksbetriebe und Ausschreibung bzw. Wahl des Betriebs. Es gibt einen Betrieb je
  Viertel.
- Eine zeitliche Verteilung der Startzustände gegen die Ausfallwelle. Das gehört zum Balancing in
  #58 (R2, O15).
- Ein Speicherstand. `city_save` kennt keinen Objektzustand (Karte §1.5).

---

## 1. Datenmodell

### 1.1 Objektzustand (`crates/city_sim/src/objects.rs`)

```rust
/// Tausendstel Zustandspunkte: 100 Punkte = 100_000 (Issue #54). Festkomma
/// statt f32, damit Verschleiß aus Bruchteilen (0,05 je Tag) ohne Rundung im
/// Hash und über Tausende Nutzungen exakt bleibt.
pub const CONDITION_SCALE: u32 = 1_000;
pub const CONDITION_MAX_MILLI: u32 = 100 * CONDITION_SCALE;

#[derive(Component, Clone, Debug, Default)]
pub struct ObjectState {
    pub values: BTreeMap<String, StateValue>,
    pub occupied_slots: BTreeMap<String, AgentId>,
    /// Zustand in Tausendsteln (0..=100_000). Ersetzt `condition: u8`.
    pub condition_milli: u32,
    /// Eigener Zufall des Objekts für Ausfallwürfe (Issue #54). `Some` genau
    /// dann, wenn der Typ ausfallen kann (`WearSpec::can_fail()`) und das
    /// Objekt ein Eigentümerkonto hat (`OwnerDirectory`, O19); `None` sonst,
    /// dann wird nie gewürfelt. Seed aus [`crate::determinism::object_rng`].
    /// Im Hash über `get_word_pos`.
    pub wear_rng: Option<ChaCha8Rng>,
}

impl ObjectState {
    /// Ganzzahliger Zustand 0–100 (abgerundet) für Inhalte und Report.
    pub fn condition(&self) -> u8;
    /// Startzustand: Typ-Zustand, dann `condition`/`broken` aus dem Viertel
    /// bzw. Szenario (1.3), dann RNG.
    pub fn new(def: &ObjectType, start: ObjectStart, rng: Option<ChaCha8Rng>) -> Self;
    /// Gibt es weiter (Tests, Altaufrufer): `new(def, ObjectStart::default(), None)`.
    pub fn from_type(def: &ObjectType) -> Self;
}

/// Startzustand eines platzierten Objekts (Content, 1.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ObjectStart {
    /// 0–100; `None` = 100.
    pub condition: Option<u8>,
    /// `Some(true)` setzt das Flag `broken`; `None` = Typ-Zustand.
    pub broken: Option<bool>,
}

/// Lesehelfer aus #52 (d52 7.1) [#52]: Flag `broken`.
pub fn is_broken(state: &ObjectState) -> bool;
```

`hash_into` schreibt `condition_milli` an der Stelle von `condition`, also an erster Stelle. Ans
Ende kommt der RNG:

```rust
match &self.wear_rng {
    None => h.write_u64(0),
    Some(rng) => {
        h.write_u64(1);
        h.write(&rng.get_word_pos().to_le_bytes());
    }
}
```

- `ChaCha8Rng` ist `Clone` und `Debug`. `Option<_>` ist `Default`, die Ableitungen von
  `ObjectState` bleiben also.
- Der RNG im `ObjectState` statt in einer eigenen Komponente hat einen Vorteil: Hash,
  `set_object_flag` und alle Abfragen über `(&SmartObject, &ObjectState)` bleiben unverändert.
- `SetCondition` schreibt künftig `condition_milli` (3.6).
- Struktur-Literale von `ObjectState` gibt es nur in `objects.rs` (Karte §16).

**Seed** (`crates/city_sim/src/determinism.rs`):

```rust
/// Strom des Objekt-RNG (Issue #54). Gerade Werte (`id << 1`), die Agenten
/// nutzen ungerade (`agent_rng`); dazu ein eigener Strom, damit auch ein
/// zufällig gleiches `ObjectId`/`AgentId`-Paar nie dieselbe Folge zieht.
pub const WEAR_STREAM: u64 = 0x5745_4152_5f30_3534; // "WEAR_054"
pub fn object_rng(world_seed: u64, id: ObjectId) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(splitmix64(world_seed ^ WEAR_STREAM ^ (u64::from(id.raw()) << 1)))
}
```

`city_core::ObjectId` muss dafür in `determinism.rs` importiert werden. Die Abhängigkeitsregel ist
unberührt (`city_sim` → `city_core`).

### 1.2 Verschleiß zur Laufzeit (neues Modul `crates/city_sim/src/maintenance.rs`)

Aus dem Content abgeleitet, **nicht** im Hash (wie `GoodsCatalog`):

```rust
/// Verschleißprofil in Tausendsteln, beim Laden einmal umgerechnet
/// (`(x * 1000.0).round() as u32`). `failure_scale` ist im Content ein
/// `f32` (`city_content/src/objects.rs:28`); umgerechnet mit
/// `failure_scale.round() as u32`. Die Ladeprüfung verlangt bei
/// `failure_below > 0` einen ganzzahligen Wert ≥ 1 (2.8 Regel 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WearSpec {
    pub per_use_milli: u32,
    pub per_day_milli: u32,
    pub failure_below_milli: u32,
    pub failure_scale: u32,
}

impl WearSpec {
    pub fn from_profile(p: &WearProfile) -> Self;
    /// Verschleißt der Typ überhaupt? (`per_use > 0 || per_day > 0`)
    pub fn wears(&self) -> bool;
    /// Kann der Typ ausfallen? (`wears() && failure_below_milli > 0`)
    pub fn can_fail(&self) -> bool;
    /// Passiv: nur Tagesverschleiß, Ausfallwurf je Tag (im MVP: Heizung).
    pub fn passive(&self) -> bool { self.per_use_milli == 0 && self.per_day_milli > 0 }
}

/// Typ-ID → Profil; nur Typen mit `wears()`. Ressource, beim Erzeugen der
/// Welt aus `ObjectCatalog` gebaut.
#[derive(Resource, Clone, Debug, Default)]
pub struct WearCatalog(pub BTreeMap<String, WearSpec>);

/// Ausfallwahrscheinlichkeit in ppm (0..=1_000_000):
/// `(below − c) / scale` = `(below_milli − c_milli) · 1000 / scale` ppm.
/// 0, wenn `c_milli >= below_milli` oder das Profil keinen Ausfall kennt.
pub fn failure_ppm(spec: &WearSpec, condition_milli: u32) -> u32;

/// Würfelt nur unterhalb der Schwelle (sonst wird nichts gezogen, die
/// Folge des Objekt-RNG bleibt unverändert): `next_u64() % 1_000_000 < ppm`.
pub fn failure_roll(rng: &mut ChaCha8Rng, spec: &WearSpec, condition_milli: u32) -> bool;
```

`rand_chacha 0.10` ist die einzige Zufallsabhängigkeit (`Cargo.toml:37`); `gen_range` gibt es
nicht. Alle Züge laufen über `next_u64()` mit Modulo, wie `random_minutes`
(`scheduler.rs:134-136`).

- **Ganzzahlig von Anfang bis Ende.** Für `faucet` (35 / 400) bei `condition` 34,000 ergibt das
  `ppm = 1000 · 1000 / 400 = 2500`, also 0,25 %. Das entspricht genau der Formel.
- Der Modulo-Fehler von `2^64 mod 10^6` liegt unter 10⁻¹³ und ist vernachlässigbar.
- Kein f32 im Hash-Pfad.

**Keine Zustandsstufen.** Fassung 1 hatte `ConditionStage` (gut, abgenutzt, verfallen) für Report
und Monitor. Das Issue nennt „Zustandsstufen in der Darstellung (Phase 3b)“ unter „Nicht dazu“
(Kritik 2 K3). Fassung 2 streicht sie samt Balance-Abschnitt und Report-Spalte. Der Report zeigt
`condition()` je Objekt und die Zahl der Objekte unter ihrer Ausfallschwelle (9.1); #60 und
Phase 3b bilden daraus Stufen.

### 1.3 Content: Startzustand und Szenario (`city_content`)

```rust
// city_content/src/district.rs, nur angehängte Felder
pub struct PlacedObjectDef {
    pub id: String,
    pub object_type: String,
    /// Startzustand 0–100 (Issue #54); fehlend = 100.
    #[serde(default)]
    pub condition: Option<u8>,
    /// Ab Start kaputt (Issue #54); fehlend = Zustand des Typs.
    #[serde(default)]
    pub broken: Option<bool>,
}

pub struct PlacedObject {
    pub key: String,
    pub object_type: String,
    pub place: PlaceId,
    pub condition: Option<u8>,   // aus PlacedObjectDef übernommen
    pub broken: Option<bool>,
}
```

Rust-Literale von `PlacedObjectDef` stehen in `district.rs`, `registry.rs`,
`city_content/tests/validator.rs` und `city_sim/src/population/tests.rs`. Sie bekommen
`condition: None, broken: None` (Karte §16). RON-Literale bleiben unverändert.

**Durchreichen** (Karte §1.4):

1. `compile_with_offset` übernimmt beide Felder in `PlacedObject`.
2. `plan_population` liefert `objects: Vec<PlannedObject>` statt des Tupels (`population.rs:214-223`):

   ```rust
   pub struct PlannedObject { pub id: ObjectId, pub type_id: String, pub place: PlaceId, pub start: ObjectStart }
   ```

3. `populate_district` ruft `spawn_object_with(id, &ty, place, start)`.
4. `spawn_object(id, type_id, place)` bleibt als Kurzform mit `ObjectStart::default()` erhalten
   (Testaufrufer).
5. `spawn_object_with` setzt den RNG für Typen mit `can_fail()`, deren Ort ein Eigentümerkonto
   hat (`OwnerDirectory`, vor den Objekten gebaut, 3.5). Testaufbauten über `from_type` haben
   keinen RNG und fallen nie aus (3.3).
6. Ist `start.broken == Some(true)`, ruft `spawn_object_with` danach
   `maintenance::register_failure(world, id, FailureOrigin::Start)` auf (3.4).

**Szenario** (`city_content/src/scenario.rs`). Die Felder sind nach dem Muster von #52 §1.9 angehängt
und stehen auch in `ad_hoc`:

```rust
/// Überschreibung eines platzierten Objekts (Issue #54, #61 Q34).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectOverride {
    #[serde(default)]
    pub condition: Option<u8>,
    #[serde(default)]
    pub broken: Option<bool>,
}

// ScenarioDef: neue Felder
/// Startzustand je Objekt (ID im Viertel, z. B. "c_flat_1_radiator"),
/// angewandt vor `copy_district`, damit Kopien ihn erben.
#[serde(default)]
pub objects: BTreeMap<String, ObjectOverride>,
/// Politik je Eigentümer-ID (z. B. {"landlord_c": "nie"}), ersetzt die
/// Zuordnung aus `balance.ron` (2.6) für dieses Szenario (#56, #57).
#[serde(default)]
pub owners: BTreeMap<String, String>,
```

`ScenarioDef::apply` hält diese Reihenfolge ein:

1. Rollenersetzungen;
2. `households` [#52];
3. `objects` über `Registry::override_placed_object(district, id, &ObjectOverride)`. Der Helfer
   steht neben `replace_household_role` (`registry.rs:295`) und sucht in
   `buildings[].units[].rooms[].objects`, `outdoor[].objects` und `outside_world[].objects`. Die
   Werte setzt er nur, wenn sie gesetzt sind.
4. `owners` setzt `registry.balance.maintenance.owners[id] = policy`.
5. `copy_district`;
6. `validate`.

Die Ladeprüfung meldet Fehler als `ContentError::Invalid`:

- Das Objekt existiert im Viertel.
- `condition` liegt in 0..=100.
- `broken` ist nur bei Typen erlaubt, deren `state` ein Bool `broken` führt.
- Die Politik ist bekannt, die Eigentümer-ID kommt in einem `BuildingDef::owner` des Viertels vor.

### 1.4 Defekte und Meldungen (`maintenance.rs`, im Hash)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefectId(pub u32);

/// Einheit eines Objekts: "<viertel>/<einheit>" (wie `RoomClimate::apartments`).
/// Kopien des Viertels teilen Einheits-IDs, deshalb mit Viertel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnitKey(pub String);

/// Wie ein Defekt entstand. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureOrigin {
    /// Ab Start kaputt (Viertel oder Szenario) (0).
    Start,
    /// Ausfallwurf nach einer Nutzung (1).
    Use,
    /// Ausfallwurf im Tagestakt (2).
    Day,
    /// Testhaken `fail_object_for_test` (3).
    Test,
}

/// Die Meldung (Issue: „eigenes Datenobjekt mit Objekt, Einheit, Melder und
/// Meldezeitpunkt“). 2.9 hängt sie an den Mietvertrag, 2.10 rechnet ab
/// `reported_at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefectReport {
    pub reported_at: SimTime,
    pub reporter: AgentId,
    /// Haushalt des Melders, wenn er hier wohnt; `None` bei Personal.
    pub household: Option<HouseholdId>,
    /// Frist der Eigentümer-Regel: `reported_at + Reaktionszeit`, auf das
    /// 5-Minuten-Raster aufgerundet; `None` = Politik „nie“.
    pub deadline: Option<SimTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defect {
    pub id: DefectId,
    pub object: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    /// `None` für Objekte ohne Einheit (Außenwelt, Straße): nie gemeldet.
    pub unit: Option<UnitKey>,
    /// Eigentümerkonto des Gebäudes; `None` ohne Konto (`city`) oder ohne Gebäude.
    pub owner: Option<AccountId>,
    pub origin: FailureOrigin,
    pub failed_at: SimTime,
    pub report: Option<DefectReport>,
    /// Aktiver Auftrag (höchstens einer je Defekt).
    pub job: Option<JobId>,
    /// Geldmangel des Eigentümers: nächster Versuch nicht vor diesem Zeitpunkt (5.2).
    pub retry_at: Option<SimTime>,
    pub fixed_at: Option<SimTime>,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Defects {
    /// Offene Defekte (nicht behoben), nach ID.
    pub open: BTreeMap<DefectId, Defect>,
    /// Behobene, `retain_closed_days` (14) lang für #56 und Report; danach
    /// beim Takt um 04:00 entfernt.
    pub closed: BTreeMap<DefectId, Defect>,
    pub next_id: u32,
    pub counters: DefectCounters,
    // Abgeleitete Indizes, mit `open` gepflegt (nicht gehasht, 10.1):
    /// Offener Defekt je Objekt (höchstens einer).
    pub by_object: BTreeMap<ObjectId, DefectId>,
    /// Ungemeldete offene Defekte je Einheitennummer (`UnitIndex`), nur
    /// Einheiten mit möglichem Melder: der Haken der Aktionswahl (4.1)
    /// schlägt nur hier nach.
    pub unreported: BTreeMap<u32, BTreeSet<DefectId>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefectCounters {
    /// Je Objekttyp: Ausfälle, Meldungen, Behebungen (mit und ohne Meldung).
    pub failures: BTreeMap<String, u64>,
    pub reports: BTreeMap<String, u64>,
    pub fixes: BTreeMap<String, u64>,
    /// Je Objekttyp: Behebungen gemeldeter Defekte (Nenner des Mittels,
    /// Kritik 1 I11).
    pub reported_fixes: BTreeMap<String, u64>,
    /// Je Objekttyp: Summe und Maximum der Ticks Meldung → Behebung.
    pub reaction_ticks: BTreeMap<String, u64>,
    pub reaction_max_ticks: BTreeMap<String, u64>,
    /// Aufträge, die die Eigentümer-Regel mangels Geld verschoben hat.
    pub deferred_for_funds: u64,
}
```

**Index der ungemeldeten Defekte** (Kritik 2 K6). `unreported` ist nach einer Einheitennummer
geschlüsselt, nicht nach dem String: `UnitIndex(BTreeMap<PlaceId, u32>)`, beim Bevölkern aus
`PlaceIndex` abgeleitet (Einheiten in Reihenfolge der Viertel und `PlaceId`), nicht gehasht. In
`unreported` kommt ein Defekt nur, wenn seine Einheit einen möglichen Melder hat: die Wohnung
eines NPC-Haushalts oder eine Betriebseinheit mit Personal. Die Spielerwohnung `a_flat_2` hat
keinen; ihr Defekt bleibt offen, aber außerhalb des Index. So bleibt `unreported` meist leer, und
der frühe Ausstieg in `report_on_pick` greift. `Defect.unit` bleibt der lesbare `UnitKey` im Hash.

**Felder je Commit** (Kritik 2 W9). `Defect` entsteht in Commit 3 mit `id`, `object`, `type_id`,
`place`, `unit`, `owner`, `origin`, `failed_at` und `fixed_at`. `report` kommt mit Commit 4,
`job` und `retry_at` mit Commit 5a. Angehängte Felder ändern den Hash nur bei vorhandenen
Defekten; in `mini_7_tage` gibt es keine.

- **Ein Datensatz je Ausfall.** Der Defekt entsteht beim Ausfall. Die Meldung ist sein Feld
  `report`. Ein Objekt hat höchstens einen offenen Defekt; ein zweiter Ausfall setzt voraus, dass
  der erste behoben ist.
- **Behobene Defekte bleiben 14 Tage in `closed`.** #56 rechnet die Minderung tageweise bei der
  nächsten Fälligkeit am Montag. Dafür braucht es die Defekte der letzten Woche samt `fixed_at`
  (#61 Q17). 14 Tage decken eine Woche Verzug.
- In `mini` gibt es wenige Defekte je Woche. Ohne Kappung wüchse der Hash im 56-Tage-Lauf trotzdem
  linear.
- **Hash-Kennungen:** `FailureOrigin` 0–3 fest, mit Kommentar „nur anhängen“.

### 1.5 Aufträge (neues Modul `crates/city_sim/src/craft.rs`, im Hash)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub u32);

/// Wer den Auftrag vergeben hat. Nur anhängen; Hash-Kennung 0/1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobOrigin {
    /// Eigentümer-Regel (5.3).
    OwnerPolicy,
    /// `Order`-Schritt eines Agenten-Tasks (7); nur dieser Agent kann ihn
    /// über `CancelOrder` stornieren.
    Task(AgentId),
}

/// Zustand eines Auftrags. Nur anhängen; Hash-Kennung 0–2. Erledigte und
/// stornierte Aufträge verlassen `CraftJobs::active` (Zähler, Defekt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    /// In der Schlange, niemandem zugeteilt (0).
    Queued,
    /// Einem Handwerker zugeteilt, Task noch nicht begonnen (1). Läuft ab
    /// (zurück auf `Queued`), wenn sein Arbeitsblock endet, er nicht mehr
    /// Handwerker ist oder `at + assign_timeout` erreicht ist (6.3).
    Assigned { agent: AgentId, at: SimTime },
    /// Handwerker-Task `craft.job` läuft seit `since` (2). Ab hier ist die
    /// Anfahrt angefallen (7.2). Invariante: `agent` hat einen
    /// `CurrentTask` mit `task_id == "craft.job"` (6.4).
    Underway { agent: AgentId, since: SimTime },
}

/// Festpreis, bei der Vergabe aus `balance.ron` berechnet (6.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JobPrice { pub call_out: Money, pub labor: Money, pub material: Money }
impl JobPrice { pub fn total(&self) -> Money; }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: JobId,
    /// Viertel des Objekts; der Betrieb arbeitet nur in seinem Viertel (6.2).
    pub district: String,
    pub object: ObjectId,
    pub type_id: String,
    pub place: PlaceId,
    /// Einheit des Objekts; ihre Orte gibt der Auftrag frei (1.9).
    pub unit: Option<UnitKey>,
    pub payer: AccountId,
    pub origin: JobOrigin,
    pub defect: Option<DefectId>,
    pub ordered_at: SimTime,
    /// Gemeldeter Beginn; `quoted_start − ordered_at` ist die gemeldete
    /// Wartezeit (6.2).
    pub quoted_start: SimTime,
    pub price: JobPrice,
    pub status: JobStatus,
    /// Gescheiterte Versuche: Rücksprünge aus `Underway` (7.3) und Ablauf
    /// von `Assigned` über die Zeitgrenze (6.3); ab `max_attempts` gibt der
    /// Betrieb den Auftrag auf (7.3).
    pub attempts: u8,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftJobs {
    /// Offene Aufträge (Queued, Assigned, Underway) nach ID = FIFO.
    pub active: BTreeMap<JobId, Job>,
    pub next_id: u32,
    pub counters: CraftCounters,
    // Abgeleitet, mit `active` gepflegt (nicht gehasht): Auftrag je
    // Handwerker (Assigned/Underway, höchstens einer) und je Objekt.
    pub by_agent: BTreeMap<AgentId, JobId>,
    pub by_object: BTreeMap<ObjectId, JobId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftCounters {
    pub ordered: u64,
    pub done: u64,
    pub cancelled: u64,
    /// Stornos nach Abfahrt, mit gebuchter Anfahrt.
    pub call_outs: u64,
    /// Abgebrochene Handwerker-Tasks, Auftrag zurück in die Schlange.
    pub requeued: u64,
    /// Davon mit `Unreachable` (Kritik 1 M9: Lerneffekt `avoided` greift an
    /// Auftragsorten nicht).
    pub requeued_unreachable: u64,
    /// Zuteilungen, die abgelaufen sind (Blockende, Wegzug, Zeitgrenze).
    pub assign_expired: u64,
    /// Aufgegeben nach `max_attempts` Abbrüchen (7.3).
    pub gave_up: u64,
    /// Ohne Kosten storniert, weil das Objekt anders heil wurde (6.6) oder
    /// der Zahler nicht mehr existiert (7.3).
    pub stale_cancelled: u64,
    /// Summe der gemeldeten Wartezeiten (Ticks) über alle Vergaben.
    pub quoted_wait_ticks: u64,
    /// Gebuchte Kosten je Zahler (Reparatur und Anfahrt).
    pub cost_by_payer: BTreeMap<AccountId, Money>,
    /// Gescheiterte Buchungen der Reparatur bzw. der Anfahrt (6.6, 7.2).
    /// Bei Eigentümerkonten ein Fehler (`debug_assert`), bei Haushalten
    /// möglich (O20).
    pub unpaid: u64,
    pub call_out_unpaid: u64,
}
```

**Zustandsautomat** (Fassung 2; Einzelheiten in 6.3, 6.4, 6.6, 7.2 und 7.3). Alle Übergänge in
`maintenance_tick` laufen nur auf dem 5-Minuten-Raster (3.2).

```
              place_order               assign_jobs (Raster, 6.3)            on_task_started (6.4)
   (kein) ─────────────────▶ Queued ─────────────────────────────▶ Assigned ─────────────────────────▶ Underway
                              ▲ ▲ ▲                                   │                                   │
                              │ │ └─ Ablauf (Raster): Blockende,  ────┘                                   │
                              │ │    kein Handwerker mehr, Zeitgrenze  (assign_expired;                   │
                              │ │    Zeitgrenze: attempts += 1, ab max_attempts aufgegeben)               │
                              │ │                                                                         │
                              │ └─── on_task_dropped: Abbruch vor der Reparatur ──────────────────────────┤
                              │      (requeued, attempts += 1; ab max_attempts: aufgegeben ──▶ entfernt)  │
                              │                                                                           │
                              └───── Invariante verletzt (Underway ohne craft.job): debug_assert ─────────┤
                                                                                                          │ on_repaired
   cancel_order (JobOrigin::Task, jeder Status) ─────────────────▶ entfernt (Anfahrt nur ab Underway)     ▼
   on_agent_removed (Auftraggeber zieht weg) ────────────────────▶ entfernt (wie cancel_order)       entfernt: Done,
   Objekt anders heil (on_repaired ohne Auftrag; assign_jobs) ───▶ entfernt ohne Kosten (stale)     Buchung, Defekt zu
   on_agent_removed (Handwerker zieht weg) ──▶ Assigned/Underway ─▶ Queued
```

Aus `Assigned` gibt es damit drei Ausgänge außer Start und Storno (Kritik 1 I1): Blockende,
Wegzug und Zeitgrenze. Kein Auftrag bleibt über Nacht `Assigned`.

### 1.6 Eigentümer (abgeleitet, nicht im Hash)

```rust
// maintenance.rs
/// Ort → Eigentümerkonto (`AccountId::owner(district, building.owner)`),
/// beim Bevölkern aus `registry.district(d).buildings` gebaut. Gebäude von
/// `city` (ohne Konto, `economy.rs:521`) fehlen. Vorbild `AccountDirectory`.
#[derive(Resource, Clone, Debug, Default)]
pub struct OwnerDirectory {
    pub by_place: BTreeMap<PlaceId, AccountId>,
}

/// Politik je Eigentümerkonto, beim Bevölkern aus `balance.maintenance`
/// aufgelöst (bloße Eigentümer-ID → Politik; Konto je Kopie).
#[derive(Resource, Clone, Debug, Default)]
pub struct OwnerPolicies {
    pub by_owner: BTreeMap<AccountId, OwnerPolicy>,
    pub default: OwnerPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerPolicy {
    /// Reaktionszeit in Ticks; `None` = nie (#56 „Vernachlässigter Mangel“).
    pub reaction: Option<u64>,
}
```

Ein Feld `owner` in `PlaceMeta` wäre die Alternative. Sie ist verworfen: `PlaceMeta` ist
Geometrie und Zugang, Eigentum ist Wirtschaft (Notiz 0019). Gebaut wird der Index wie
`AccountDirectory` in `populate_district` (`world.rs:671-679`).

### 1.7 Rechte und Ausrüstung im Vertrag

`InventoryHasTag` und `ConsumeTag` bleiben, wie #49 sie gebaut hat. Die Ausrüstung sind echte
Posten des Handwerker-Haushalts (6.5); `HeldGoods::has_tag` (`goods.rs:942-961`) erfüllt die
Bedingung ohne Änderung.

Neu ist nur das Recht für `MayModify`:

```rust
// goods.rs, an ActorGoods angehängt (Akteurssicht des Vertrags, beide Bauwege;
// bestehende Felder wie in goods.rs:968-976)
pub struct ActorGoods<'a> {
    pub agent: AgentId,
    pub household: Option<&'a AccountId>,
    pub balance: Option<Money>,
    pub held: &'a [HeldGoods],
    /// Rechte am Objekt (Issue #54).
    pub rights: ActorRights,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActorRights {
    /// Objekt des eigenen Auftrags (Assigned oder Underway). `Assigned`
    /// läuft mit dem Arbeitsblock ab (6.3); außerhalb der Schicht gibt es
    /// also keine Rechte aus einem Auftrag.
    pub commission: Option<ObjectId>,
}

impl ActorRights {
    /// `MayModify` (Projektplan `:654`): beauftragter Handwerker am Objekt,
    /// oder Eigentümer des Objekts. In M2 ist kein Agent Eigentümer
    /// (#61 Q4); der Arm bleibt für 5.5 und ist im Unit-Test abgedeckt.
    /// Mieter-Kleinreparatur folgt mit 5.3.
    pub fn may_modify(&self, object: ObjectId, owner_agent: Option<AgentId>, me: AgentId) -> bool {
        self.commission == Some(object) || owner_agent == Some(me)
    }
}
```

`check_contract` (`objects.rs:336-337`) bekommt den Arm

```rust
Condition::MayModify => {
    if !actor.rights.may_modify(object.object, None, actor.agent) {
        return Err(InteractionError::ConditionFailed(cond.clone()));
    }
}
```

`owner_agent` ist in M2 immer `None`. 5.5 setzt hier den Spieler ein, wenn er Eigentümer ist.

**Beide Bauwege** füllen `rights` gleich (Karte §2.3, Bedingung aus dem Rat). Grundlage ist
`craft::commission_of(world, agent) -> Option<ObjectId>`, gelesen aus `CraftJobs::by_agent`:

- `AgentView::goods` (`ai.rs:737`) nimmt `rights: self.rights`. `AgentView` bekommt das Feld
  `rights: ActorRights` und dazu `job: Option<JobView>` (6.3), beide einmal je `evaluate` berechnet.
- `ActorInWorld::of` (`goods.rs:1407-1431`) liest dasselbe aus der Welt.

`ObjectGoods` bekommt keinen neuen Eintrag, `object.object` ist schon die `ObjectId`.

### 1.8 Tasks (`city_content/src/tasks.rs`, `city_sim/src/tasks.rs`, nur angehängt)

```rust
pub enum BindingSource {
    // … Home, BestPlaceOfType(String)
    /// Objekt des eigenen Auftrags (Status Assigned oder Underway) als
    /// Objekt-Binding (Issue #54). Ohne Auftrag nicht auflösbar: Der Task
    /// ist dann kein Kandidat.
    AssignedJob,
}

pub enum CompensationDef {
    // … Test(String), ReturnGoods(String)
    /// Storniert den Auftrag, den dieser Task für das Objekt-Binding
    /// (`"$object"`) vergeben hat (Issue #54). Angefallene Anfahrt bleibt.
    CancelOrder(String),
}

pub enum StepDef {
    // … Interact, GoTo, Wait, FirstOf, SubTask, Queue
    /// Auftrag an den Handwerksbetrieb vergeben (2.8): für das kaputte
    /// Objekt `at` (Objekt-Binding), Zahler ist die Haushaltskasse des
    /// Agenten. Der Schritt endet mit der Vergabe; auf das Ergebnis wartet
    /// ein folgender `Wait(until: ObjectFlag(at, "broken", false), …)`
    /// (Projektplan `:788-792`). So ist `compensate` registriert, bevor
    /// gewartet wird (7.1).
    Order {
        at: String,
        #[serde(default)]
        compensate: Option<CompensationDef>,
    },
}
```

`StepDef::kind_name` → `"Order"`. `CompensationDef::target` bekommt den Arm `CancelOrder(t) => t`.

Laufzeit (`city_sim`):

```rust
pub enum CompensationKind { Test, ReturnGoods, /// Issue #54
    CancelOrder }
// as_str: "CancelOrder" (geht über RegisteredCompensation::hash_into in den Hash)

pub enum AbortReason {
    // … 0–10
    /// Der Auftrag dieses Handwerker-Tasks wurde storniert (Issue #54).
    OrderCancelled, // hash_tag 11, as_str "Auftrag storniert", penalizes: false
}
```

Es kommt keine neue `Binding`-Variante. Das Ziel von `CancelOrder` ist das Objekt-Binding. Der
Auftrag ist über `(Agent, Objekt)` eindeutig (`JobOrigin::Task(agent)`, `CraftJobs::by_object`).
Das spart die sieben `match`-Stellen auf `Binding` (`tasks.rs:69`, `:182`, `:535`, `queues.rs:493`,
`execution.rs:832`, `:1398`, `ai.rs:1789`). Es kommt auch keine neue `WaitCondition`; 7.1 erklärt
die Schätzung.

### 1.9 Zugang

**Freigabe aus dem Auftrag.** `access_context` bekommt einen weiteren Eingang. Die Funktion hat
nach #51 schon Sicht und `Location`, nach #52 kommt `home_lacking` dazu [#51 B 0b5429e, #52 E §7.1]:

```rust
/// Orte der Einheit des eigenen Auftrags (Assigned/Underway), sonst leer.
job_places: &[PlaceId],
```

`job_places` geht nach `unlocked_places`. Gebaut wird es an denselben zwei Stellen wie
`home_lacking`:

- `evaluate` über `AgentView.job`;
- `agent_access(world, entity)` (`ai.rs:827`) über `craft::job_places(world, agent)` =
  `PlaceIndex::places_in_unit(job.place)`.

Alle anderen Kontexte entstehen mit `..access.clone()` und erben das Feld (Karte §7). Die Freigabe
endet mit dem Auftrag: erledigt, storniert, abgelaufen oder zurück in der Schlange. `Assigned`
läuft spätestens mit dem Arbeitsblock ab (6.3). Die fremde Wohnung ist also nie über Nacht offen.

**Freigabe nur für den Weg und den Auftrag, nicht für Aktivitäten** (Kritik 1 I6). In
`can_enter_inner` gibt `unlocked_places` vor jeder Prüfung von `purpose` `true` zurück [#51 B
`district.rs:1026-1028`]. Die implizite Kandidatensuche (`score_agent`, `ai.rs:1201-1218`) nimmt
Orte der eigenen Einheit und des Gebäudes (`ai.rs:1159-1161`) als Kandidaten. Ohne Gegenmaßnahme
würden Sofa, TV und Toilette der Nachbarn Kandidaten des Handwerkers, sobald er einen Auftrag in
seinem eigenen Haus hat. Deshalb:

```rust
// ai.rs, evaluate: einmal je Agent mit Auftrag
/// Orte, die der Agent nur über `job_places` betreten darf (Activity-Prüfung
/// ohne die Freigabe). Meist leer.
// `access_without_job`: derselbe Kontext, gebaut mit leerem `job_places`
// (also ohne deren Einträge in `unlocked_places`), `purpose: Activity`.
let job_only: BTreeSet<PlaceId> = view.job.iter().flat_map(|j| &j.places)
    .filter(|&&p| !places.can_enter(p, &access_without_job))
    .copied().collect();

// score_agent, Schleife über Kandidatenorte:
if job_only.contains(&place) {
    continue; // fremde Wohnung: nur Weg und Auftrag (craft.job), keine Aktivität
}
```

- Die Liste wird gegen den Kontext **ohne** Freigabe gebildet. Wohnt der Handwerker selbst in der
  Wohnung des Auftrags, bleibt sie leer, und er nutzt seine Wohnung wie immer.
- `craft.job` ist ein definierter Task. Er bewertet sein Ziel über `estimate_step` mit dem vollen
  Kontext und ist von der Ausnahme nicht betroffen.
- Die Alternative aus der Kritik, `Activity` in `can_enter_inner` auf den Ort des Objekts zu
  beschränken, reicht nicht: Im selben Raum wie der Wasserhahn stehen Sofa und TV.

**Lerneffekt `avoided`** (Kritik 1 M9). `task.avoided` landet in `locked_places`
(`execution.rs:1650-1651`), `unlocked_places` gewinnt aber vorher. An Auftragsorten lernt der
Handwerker also nicht. Eine Schleife mit `Unreachable` begrenzen der Abbruchmalus und die
Versuchsgrenze (7.3); der Zähler `requeued_unreachable` macht sie sichtbar.

**Weg hinaus aus einer Wohnung.** In `can_enter_inner` [#51 B 0b5429e] bekommt der Arm
`HouseholdOnly` eine Zeile:

```rust
AccessRule::HouseholdOnly => {
    household_match
        // Wer schon in der Einheit steht, darf sich in ihr bewegen und sie
        // verlassen (Issue #54; wie W7 in #51 und Fall 2 in #52 7.2).
        || (ctx.purpose == AccessPurpose::Move
            && inside.and_then(|i| self.places.get(&i)).is_some_and(|m| {
                m.unit_id.is_some() && m.unit_id == meta.unit_id && m.building_id == meta.building_id
            }))
}
```

- Der Vergleich läuft innerhalb von `self.places`, also eines Viertels. Gleiche Einheits-IDs in
  Kopien stören nicht.
- `Activity` bleibt verboten. Wer nur „drin“ ist, beginnt dort nichts Neues.
- Betroffen sind praktisch nur Handwerker nach dem Ende eines Auftrags, z. B. nach Abbruch im
  Schlafzimmer oder nach Storno. Haushaltsmitglieder durften ohnehin.
- Die Alternative ist eine Freigabe „Auftrag aktiv oder Handwerker noch in der Einheit“. Sie
  braucht einen Zustand „noch drin“ je Handwerker und deckt den Spieler nicht ab, falls er in M4
  eine fremde Wohnung betritt. Sie ist verworfen (O14).
- Auch Kritik 2 K11 („`job_places` bis zum Ende von `craft.job`“) ersetzt die Regel nicht: Nach
  einem Rücksprung in die Schlange, einem Ablauf oder einem Storno gibt es keinen Auftrag mehr,
  und der Handwerker steht trotzdem in der Wohnung. Die Regel bleibt allgemein. Getestet wird sie
  zusätzlich zusammen mit `must_leave`/`shop.leave` aus #51 (13.2).

**Abgeschlossene Türen.** `unlocked_places` gilt vor `locked_places` (Vorbemerkungen). Der
Handwerker kommt also auch durch eine verschlossene Wohnungstür; das ist so gewollt. Nach dem
Auftrag gilt die Sperre wieder. Hinaus kommt er nach Notiz 0008 trotzdem: Zugang gilt beim
Betreten, und die Wegsuche prüft je Kante nur das Ziel.

### 1.10 Geld (`city_core::money`, `city_sim::economy`, nur angehängt)

```rust
pub enum FlowCategory {
    // … CommuterWage, Pension, SocialBenefit, Wholesale, Utilities, MovingAway, WalkInCustomers
    /// Handwerksbetrieb in der Außenwelt: Reparaturen und Anfahrten (Issue #54).
    CraftServices, // as_str "handwerk"
}

pub enum BookingPurpose {
    // … Wage … Purchase, [#51] Wholesale { good, qty }, Ingredients, WalkIn
    /// Reparatur bei Abschluss (Issue #54).
    Repair { job: JobId, object: ObjectId },
    /// Anfahrt eines stornierten Auftrags (Issue #54, `CancelOrder`).
    CallOut { job: JobId },
}
```

`FlowCategory` steht in `city_core` und wird nur angehängt (`CLAUDE.md:41`). `JobId` steht in
`city_sim::craft`. `BookingPurpose` liegt in `city_sim` und darf es nutzen.

### 1.11 Ereignisse

```rust
// events.rs, nur angehängt
pub enum EventKind {
    CustomerWaiting,      // 0
    ShopClosing,          // 1 [#51 E §1.6]
    /// Dringender Mangel (Issue #54): angelegt für die Unterbrechungen aus
    /// 2.2, aber ohne Empfänger, solange Eigentümer keine Agenten sind.
    /// Zustellung kommt mit 5.5 (Spieler als Vermieter).
    UrgentDefect,         // 2
}
// deferral: Deferral::Drop; Text "Dringender Mangel"; Priorität (Konstante)
pub const URGENT_DEFECT_PRIORITY: u8 = 85;
```

**Zeitleiste (Debug, nicht im Hash)**, nach dem Muster von `TaskEvents` (`execution.rs:459`):

```rust
#[derive(Resource, Default)]
pub struct MaintenanceEvents(pub VecDeque<MaintenanceEvent>); // Kappung 4096

pub struct MaintenanceEvent { pub at: SimTime, pub kind: MaintenanceEventKind }
pub enum MaintenanceEventKind {
    Failed { object: ObjectId, defect: DefectId, origin: FailureOrigin },
    Reported { defect: DefectId, reporter: AgentId, urgent: bool },
    Deferred { defect: DefectId, retry_at: SimTime },
    Ordered { job: JobId, defect: Option<DefectId>, quoted_start: SimTime, price: Money },
    Assigned { job: JobId, agent: AgentId },
    Underway { job: JobId, agent: AgentId },
    /// Zurück in die Schlange: Abbruch, Ablauf der Zuteilung, Invariante.
    Requeued { job: JobId, cause: RequeueCause },
    GaveUp { job: JobId, attempts: u8 },
    Repaired { job: Option<JobId>, object: ObjectId, agent: AgentId, condition: u8 },
    Cancelled { job: JobId, call_out: bool, stale: bool },
    Unpaid { job: JobId, call_out: bool },
}
pub enum RequeueCause { TaskAborted, BlockEnded, NotCraftsman, Timeout, Invariant }
// SimWorld::drain_maintenance_events() -> Vec<MaintenanceEvent>
```

Der Puffer dient dem Kausalketten-Test (13.1), später dem Monitor (#60, „Kette nachvollziehen“)
und dem Report. Kennzahlen, die stimmen müssen, lesen gehashte Zähler (9), nicht den Puffer.

### 1.12 Neue Varianten und Felder auf einen Blick (nur angehängt)

| Typ | Datei | Neu |
|---|---|---|
| `FlowCategory` | `city_core/src/money.rs` | `CraftServices` („handwerk“) |
| `Condition`, `Effect` | `city_core/src/rules.rs` | **nichts**; `MayModify` und `SetCondition` gibt es |
| `PlacedObjectDef`, `PlacedObject` | `city_content/src/district.rs` | `condition: Option<u8>`, `broken: Option<bool>` |
| `AccessRule::HouseholdOnly` | `city_content/src/district.rs` | Arm: `Move` innerhalb der Einheit (1.9), keine neue Variante |
| `BindingSource` | `city_content/src/tasks.rs` | `AssignedJob` |
| `CompensationDef` | `city_content/src/tasks.rs` | `CancelOrder(String)` |
| `StepDef` | `city_content/src/tasks.rs` | `Order { at, compensate }` |
| `RoleDef` | `city_content/src/roles.rs` | **nichts** (Ausrüstung über Posten, 6.5) |
| `ScenarioDef` | `city_content/src/scenario.rs` | `objects: BTreeMap<String, ObjectOverride>`, `owners: BTreeMap<String, String>` |
| `ObjectOverride` | `city_content/src/scenario.rs` | neu |
| `Expectation` | `city_content/src/scenario.rs` | `RepairTime { max_hours: u32 }` (9.2) |
| `BalanceDef` | `city_content/src/balance.rs` | Abschnitt `maintenance` (2.6) |
| `ObjectState` | `city_sim/src/objects.rs` | `condition_milli` statt `condition`, `wear_rng` |
| `ObjectStart` | `city_sim/src/objects.rs` | neu |
| `object_rng`, `WEAR_STREAM` | `city_sim/src/determinism.rs` | neu |
| Ressourcen | `city_sim/src/maintenance.rs` | `WearCatalog`, `WearSlots`, `UnitIndex`, `Defects` (Hash), `OwnerDirectory`, `OwnerPolicies`, `MaintenanceEvents` |
| Ressourcen | `city_sim/src/craft.rs` | `CraftJobs` (Hash), `CraftCatalog` mit `ShiftCalendar` (6.1) |
| `Job` | `city_sim/src/craft.rs` | `attempts: u8` (7.3) |
| `business::closed_for_customer`, `unit_customers` | `city_sim/src/business.rs` [#51] | Ausnahme: Agent mit Auftrag in der Einheit (7.3) |
| `CompensationKind` | `city_sim/src/tasks.rs` | `CancelOrder` |
| `AbortReason` | `city_sim/src/execution.rs` | `OrderCancelled` (11) |
| `CreateReason` | `city_sim/src/goods.rs` | `Equipment` (5) [#51: 1–3, #52: 4] |
| `ActorGoods` | `city_sim/src/goods.rs` | `rights: ActorRights` |
| `AgentView` | `city_sim/src/ai.rs` | `rights`, `job: Option<JobView>` |
| `BookingPurpose` | `city_sim/src/economy.rs` | `Repair { job, object }`, `CallOut { job }` |
| `EventKind` | `city_sim/src/events.rs` | `UrgentDefect` (2) [#51: `ShopClosing` = 1] |
| `DayMetrics` | `city_headless/src/lib.rs` | `maintenance: MaintenanceMetrics`; `MoneyMetrics.owners` |


---

## 2. Content

### 2.1 `content/objects.ron`

**Verschleißprofile.** Die vier Typen des Issues bleiben wie im Repo (`objects.ron:16-136`). Die
drei anderen bekommen das Profil 0:

| Typ | per_use | per_day | failure_below | failure_scale | in #54 |
|---|---|---|---|---|---|
| `bed` | 0,1 | 0,05 | 25 | 500 | fällt aus |
| `stove` | 0,25 | 0,05 | 35 | 350 | fällt aus |
| `faucet` | 0,15 | 0,1 | 35 | 400 | fällt aus |
| `radiator` | 0 | 0,6 | 40 | 400 | fällt aus (passiv, Tageswurf) |
| `toilet` | **0** | **0** | **0** | 400 (bleibt, ungenutzt) | kein Verschleiß |
| `shower` | **0** | **0** | **0** | 450 (bleibt, ungenutzt) | kein Verschleiß |
| `bakery_oven` | **0** | **0** | **0** | 400 (bleibt, ungenutzt) | kein Verschleiß |

Begründung für die Nullen:

- Das Issue sagt wörtlich: „`toilet`, `shower` und `bakery_oven` haben in `content/objects.ron`
  schon Profile; die werden dort auf 0 gesetzt (Schnitt per Content, nicht per Code).“ Fassung 1
  setzte nur `failure_below: 0` (Kritik 2 W6). Dann hätten diese Typen einen Objekt-RNG im Hash,
  der nie zieht, und Report und #60 zeigten „abgenutzte“ Toiletten, die nie ausfallen können.
- Mit Profil 0 gilt `wears() == false`: kein Verschleiß, kein RNG, kein Eintrag in `WearSlots`.
- Der Backofen ist Betriebsausstattung. Fällt er aus, fällt die Produktion aus #51 aus. Das ist
  ein eigenes Thema (O13).

**Gerechneter Verlauf.** Gerechnet für eine Wohnung mit drei Personen. Die Nutzungen je Tag sind
geschätzt aus Durst 10/h, `faucet.drink` +55 und Händewaschen nach der Toilette; gemessen wird in
Commit 3 (15.1):

| Typ | Nutzungen/Tag | −Zustand/Tag | unter Schwelle ab | Ausfall im Mittel (Würfe ab Schwelle) |
|---|---|---|---|---|
| `faucet` (3 Pers.) | 15–20 | 2,4–3,1 | Tag 21–27 | rund 73 Nutzungen danach, also +4–5 Tage |
| `faucet` (1 Pers.) | 5–7 | 0,85–1,15 | Tag 57–76 | rund 73 Nutzungen danach, also +10–14 Tage |
| `stove` (3 Pers.) | 2–4 | 0,55–1,05 | Tag 62–118 | rund 53 Nutzungen danach |
| `bed` | 1 je Bett | 0,15 | Tag 500 | – |
| `radiator` | – | 0,6 | Tag 100 | rund 36 Tageswürfe danach |

Die Spalte „Würfe ab Schwelle“ ist der Erwartungswert, wenn die Wahrscheinlichkeit je Wurf
linear mit dem Abstand zur Schwelle wächst: `Σ p_k ≈ k² · Δ / (2 · scale) = 1`, mit `Δ` dem
Verschleiß je Wurf.

In `mini_7_tage` bleibt ohne Startzustände jedes Objekt über seiner Schwelle. Es wird nicht
gewürfelt (3.3). Der Objekt-RNG bleibt unberührt.

**Reparatur an den Typen.** `interactions` bekommt angehängt:

| Typ | neue Interaktion |
|---|---|
| `radiator` | `repair.radiator` (bisher `[]`) |
| `faucet` | `repair.faucet` |
| `stove` | `repair.stove` |
| `bed` | `repair.bed` |

Alle vier führen `state: { "broken": Bool(false) }` schon heute (für `heating_target` und die
`NotObjectFlag`-Bedingungen); die Ladeprüfung verlangt das (2.8).

**Werkbank** (neuer Typ, nach dem Vorbild `outside_workplace`, `objects.ron:156-165`):

```ron
// Werkbank des Handwerksbetriebs in der Außenwelt (Issue #54, #61 Q5).
// Kein Modell: Der Betrieb ist abstrakt wie der Arbeitsplatz der Pendler.
ObjectType(
    id: "craft_bench",
    name: "Werkbank (Handwerksbetrieb)",
    model: "",
    state: {},
    slots: [
        Slot(id: "work", offset: (0.0, 0.0, 0.0), facing: 0.0, pose: Stand, binding: Any),
    ],
    interactions: ["craft.standby", "craft.prepare", "craft.report"],
    price: 0,
),
```

Format wie `outside_workplace` (`objects.ron:155-165`): ohne `tags`, mit `price: 0`. Die
Zuordnung Objekt → Interaktion steht nur hier in `interactions`; die Interaktionen selbst kennen
ihren Objekttyp nicht (2.2).

`binding: Any` wie bei `outside_workplace`. Der Ort liegt in der Außenwelt und ist für Bewohner
ohnehin kein Kandidat. Personal am Ort ist der Handwerker trotzdem: `is_staff_at` gibt `true`, wenn
`role.workplace == place` (`ai.rs:776-786`). `workplace_of` setzt den Arbeitsort aus
`workplace_kind: "craft_shop"`; `staff_access` bleibt leer wie beim Pendler (`roles.ron:62`).

### 2.2 `content/interactions.ron`

**Reparaturen.** Sie folgen dem Projektplan `:624-654`. Die Zahlen für Arbeitszeit, Teil und
Qualität stehen bei den Interaktionen; `balance.ron` (2.6) nennt nur Preise:

```ron
// Reparatur durch den beauftragten Handwerker (Issue #54). Nur als Schritt
// von `craft.job` (MayModify: kein impliziter Kandidat, 6.4). Werkzeug und
// Ersatzteil sind Posten in seiner Tasche (6.5).
Interaction(
    id: "repair.radiator",
    name: "Heizung reparieren",
    tags: ["repair"],
    actors: [ Actor(slot: "work", animation: "repair") ],
    conditions: [
        ObjectFlag("broken"),
        InventoryHasTag("toolbox"),
        InventoryHasTag("part_valve"),
        MayModify,
    ],
    duration: Range(Minutes(35), Minutes(55)),
    modes: [Npc],
    interruptible: Priority(80),
    effects: [
        ConsumeTag("part_valve"),
        SetFlag("broken", false),
        SetCondition(min: 55, max: 95, by_quality: true),
        ChangeNeed("energy", -8),
    ],
    advertises: { "duty": 30 },
),
// repair.faucet: Actor(slot: "use"),   20–40 min, InventoryHasTag("spare_part"), ConsumeTag("spare_part")
// repair.stove:  Actor(slot: "cook"),  45–75 min, dito
// repair.bed:    Actor(slot: "sleep"), 30–50 min, dito
```

- **Format** wie `work.commuter_shift` (`interactions.ron:205-218`): `actors: [Actor(slot, animation)]`
  statt `object_type`/`slot` (Fassung 1 war falsch, Kritik 2 W5). Welcher Objekttyp die
  Interaktion anbietet, steht in `ObjectType.interactions` (2.1). `ChangeNeed` nimmt eine ganze
  Zahl (`rules.rs:50`). `interruptible` nutzt die vorhandene Form `Priority(n)` (im Repo gibt es
  nur `Always` und `Priority`); 80 liegt über der Bereitschaft (60). `"repair"` ist ein neuer Animationsname ohne
  Modell (Phase 3b).
- Die Mitte der Dauern ist gleich `labor_minutes` aus 2.6: 45, 30, 60 und 40 Minuten.
- `repair.bed` nutzt den Slot `sleep` mit der Pose `Lie`. Das Bild ist schief, die Simulation
  ist richtig. Ein eigener Slot `work` am Bett wäre Content-Arbeit für Phase 3b (O16).

**Werkstatt.**

```ron
// Bereitschaft in der Werkstatt (Issue #54). Füllt den Arbeitsblock des
// Handwerkers wie `work.commuter_shift` den der Pendler; kurz, damit ein
// neuer Auftrag spätestens nach 40 Minuten aufgenommen wird (6.3).
Interaction(
    id: "craft.standby",
    name: "Bereitschaft in der Werkstatt",
    tags: ["work", "craft.standby"],
    actors: [ Actor(slot: "work", animation: "work_abstract") ],
    conditions: [],
    duration: Range(Minutes(20), Minutes(40)),
    modes: [Npc],
    interruptible: Priority(60),
    effects: [
        ChangeNeedOverTime("hunger", 6.0),
        ChangeNeedOverTime("thirst", 10.0),
        ChangeNeedOverTime("bladder", 8.0),
        ChangeNeedOverTime("energy", -3.0),
    ],
    advertises: { "duty": 50 },
),
// craft.prepare: "Auftrag vorbereiten", 5–10 min, Tags ["craft.job"], advertises { "duty": 10 }
// craft.report:  "Auftrag abschließen", 5–10 min, Tags ["craft.job"], advertises { "duty": 10 }
```

Die Gewinne über die Zeit sind dieselben wie bei `work.commuter_shift` (`interactions.ron:205-218`).
Die Pendler bleiben so zwischen den Schichten versorgt (#86, gemessen in #49): Durst und Hunger
gelten in der Außenwelt als gedeckt, weil es dort keine Objekte gibt. Für den Handwerker in der
Werkstatt gilt dasselbe.

**Was bleibt:** `faucet.drink` und die übrigen Nutzungen behalten ihr `NotObjectFlag("broken")`.

### 2.3 `content/roles.ron`

```ron
// Handwerker im Betrieb der Außenwelt (Issue #54, #61 Q5). Lohn wie Pendler
// aus der Außenwelt (`CommuterWage`, economy.rs:788). Kein Zutritt zu
// Wohnungen über `staff_access`: Den gibt nur der Auftrag (1.9).
RoleDef(
    id: "craftsman",
    name: "Handwerker",
    workplace_kind: Some("craft_shop"),
    shifts: [
        ShiftDef(
            days: [Monday, Tuesday, Wednesday, Thursday, Friday],
            start_minute: 450, // 07:30
            end_minute: 960,   // 16:00
            jitter_minutes: 10,
        ),
        // Nur wenn Peter O8 so entscheidet (Empfehlung): Samstags-Halbschicht.
        // ShiftDef(days: [Saturday], start_minute: 450, end_minute: 750, jitter_minutes: 10),
    ],
    duty_tags: ["tram", "craft.standby", "craft.job", "repair"],
    staff_access: [],
    weekly_wage: 600,
    age_range: (22, 60),
),
```

- **Format** wie `commuter` (`roles.ron:49-65`): `RoleDef`, `workplace_kind: Some(..)`,
  `ShiftDef` mit Minuten seit Mitternacht. `income` fehlt wie beim Pendler (Standard Lohn).
- **`weekly_wage` zählt ganze Euro** (`roles.ron:4`, `RoleDef::weekly_income` =
  `Money::from_euros`, `roles.rs:97-100`). Fassung 1 hatte `60000`, also 60 000 € je Woche
  (Kritik 1 I8). `MoneyConservation` hätte das nicht bemerkt, weil die Außenwelt Quelle ist. Die
  Ladeprüfung bekommt deshalb keine Regel, aber Test `craftsman_wage_is_600_euros` (13.2).
- `duty_tags` landen im Arbeitsblock (`day_plan.rs:407-411`). `craft.job` und `repair` bekommen
  dort also keine Planstrafe.
- Wochenlohn 600 € liegt unter den Pendlern (640 €). Eine Begründung im Balancing gibt es nicht;
  der Wert ist offen für #58.

### 2.4 `content/tasks.ron`

```ron
// Auftrag ausführen (Issue #54). Nur mit zugeteiltem Auftrag auflösbar
// (`AssignedJob`). Der erste Schritt liegt in der Werkstatt: So gilt der
// Handwerker beim Bewerten als Personal am Ort (`is_staff`, ai.rs:1686),
// und der Pflicht-Term greift (6.4).
Task(
    id: "craft.job",
    name: "Auftrag ausführen",
    bind_at_start: { "shop": BestPlaceOfType("craft_shop"), "job": AssignedJob },
    conditions: [ HasRole("craftsman") ],
    advertises: { "duty": 60 },
    allowed_in: ["work", "craft.job"],
    steps: [
        Interact(id: "craft.prepare", at: "$shop"),
        Interact(tag: "repair", at: "$job"),
        Interact(id: "craft.report", at: "$shop"),
    ],
    max_duration: Hours(4),
),

// Referenz: Mangel beheben lassen (Projektplan :775-801). Mit Eingabe, also
// nur als Untertask nutzbar und nie Kandidat der Aktionswahl. Benutzt in
// den Tests zu `Order`/`CancelOrder` (13.1) und in 5.5 für den Spieler als
// Vermieter.
Task(
    id: "defect.order_repair",
    name: "Mangel beheben lassen",
    inputs: ["object"],
    advertises: {},
    allowed_in: [],
    steps: [
        Order(at: "$object", compensate: CancelOrder("$object")),
        Wait(until: ObjectFlag("$object", "broken", false), timeout: Hours(72)),
    ],
    max_duration: Hours(96),
),
```

- **`$job` ist ein Objekt-Binding.** `Interact(tag: "repair", at: "$job")` wählt die
  Interaktion mit dem Tag `repair` am gebundenen Objekt, so wie `Interact(id, at: "$counter")`
  am gebundenen Objekt läuft.
- **Kein `Days(…)`.** Das Dauerformat kennt nur `Minutes` und `Hours`. Die drei Tage aus dem
  Projektplan stehen als `Hours(72)`.
- **Die Ladeprüfung der Tasks** (`tasks.rs:196-330`) kennt die neuen Teile:
  - `AssignedJob` erzeugt eine Objekt-Bindung (`BindingKind::Object`).
  - `Order.at` muss ein Objekt-Binding sein.
  - `CancelOrder(t)` verlangt ein Objekt-Binding `t`, das im selben `Order` steht.
  - Ein `Wait(ObjectFlag(at, "broken", false))` nach `Order` ist nicht Pflicht, aber der
    Normalfall.
- **Vor Commit 6a** gibt es in `mini` weder `craft_shop` noch einen Inhaber der Rolle. `craft.job`
  ist dann nie auflösbar (`HasRole`, `AssignedJob`), und das ist kein Ladefehler:
  `BestPlaceOfType` wird zur Laufzeit aufgelöst und von der Task-Ladeprüfung nicht gegen die
  Viertel geprüft (`tasks.rs:306-314`). Commit 5a lädt also ohne `craft_shop` in `mini`.

### 2.5 `content/districts/mini.ron`

**Werkstatt in der Außenwelt** (neben `outside_work`, `mini.ron:1094-1118`):

```ron
// in outside_world: [ … ], nach "wholesale"
AbstractPlaceDef(
    id: "craft_shop",
    name: "Handwerksbetrieb",
    kind: "craft_shop",
    objects: [ PlacedObjectDef(id: "craft_bench_1", object_type: "craft_bench") ],
),
// in portals: [ … ] auf Viertelebene, nach den beiden Tram-Portalen (mini.ron:1198-1199)
PortalDef(a: "tram_stop", b: "craft_shop", kind: Tram(minutes: 15), position: None),
```

Die Schreibweise folgt `outside_work` und `wholesale` (`mini.ron:1094-1118`). `AbstractPlaceDef`
hat kein Feld `portals` (`district.rs:328-339`); Portale stehen als `PortalDef` auf Viertelebene
(Kritik 2 W5). `workplace_of` (`population.rs`) findet den Ort über `kind: "craft_shop"`.

**Umbesetzung (Rolle).** In `a_flat_5` (landlord_a) steht heute
`[baker, commuter, unemployed, unemployed]`. Danach steht dort
`[baker, commuter, craftsman, unemployed]`.

- Gewählt nach #61 Q5 („ein arbeitsloser Bewohner wird `craftsman`“).
- Es bleibt ein Arbeitsloser im Haushalt, der nach #52 die Haushaltsaufgaben übernimmt
  [#52 E §5].
- `a_flat_4` und `c_flat_2` scheiden aus: #52 nutzt beide im Szenario „Ohne Geld“
  [#52 E §2.4].
- Die Umbesetzung ist eine eigene Commit-Stufe (Commit 6a, 14) und wird auf den Seeds 1–36
  gemessen (15.2).
- #61 Q5 ist eine Festlegung („Empfehlung gilt als Festlegung“, `i61.md:4`). Die Wahl des
  Arbeitslosen ist keine Frage an Peter mehr (Kritik 2 K8).

**Startzustand** (O7, [Peter]). Empfehlung: In `mini` ist ab Start nichts kaputt, und alle
NPC-Wohnungen starten bei 100. Die „Bruchbude Haus C“ aus Issue und Projektplan entsteht im
Szenario `maengel_14_tage` (2.7), nicht in `mini.ron`. Die Startwohnung des Spielers (`a_flat_2`,
Projektplan „tropfender Hahn, schwache Heizung, durchgelegenes Bett“) bekommt Werte über der
Schwelle, in einem eigenen Commit 6b:

```ron
PlacedObjectDef(id: "a_flat_2_faucet",   object_type: "faucet",   condition: Some(45)),
PlacedObjectDef(id: "a_flat_2_radiator", object_type: "radiator", condition: Some(48)),
PlacedObjectDef(id: "a_flat_2_bed",      object_type: "bed",      condition: Some(35)),
```

Die IDs stehen so in `mini.ron:118-122`. `Option<u8>` steht in RON als `Some(..)`; erlaubt der
Loader implizite `Some` nicht, ist das die Schreibweise.

- `a_flat_2` hat keine NPC-Bewohner. Die Nutzungen kommen nur vom Spieler, in `mini_7_tage` gibt es
  also keine.
- Die Heizung erreicht 40 nach rund 14 Tagen (48 − 0,6 · 14 = 39,6) und würfelt erst dann. Das
  liegt außerhalb von `mini_7_tage`; nach 7 Tagen steht sie bei 43,8.
- Die Werte kommen mit Commit 6b in `mini.ron` (14), getrennt von der Umbesetzung (Kritik 2 W9).
- Ohne Spieler-Meldung (5.5) bleibt ein Ausfall dort ungemeldet. Das ist gewollt: Der Mangel ist
  das Thema der Startwohnung.

### 2.6 `content/balance.ron`: Abschnitt `maintenance`

```ron
// Instandhaltung (Issue #54, Notiz 0028).
maintenance: (
    // Eigentümer-Politik: Reaktionszeit ab Meldung in Minuten; `None` = nie
    // (#56 „Vernachlässigter Mangel“).
    policies: {
        "gewissenhaft": ( reaction_minutes: Some(120) ),
        "normal":       ( reaction_minutes: Some(480) ),
        "sparsam":      ( reaction_minutes: Some(1440) ),
        "nie":          ( reaction_minutes: None ),
    },
    // Eigentümer-ID (BuildingDef::owner) → Politik; fehlende → default.
    owners: {
        "landlord_a": "gewissenhaft",
        "landlord_b": "normal",
        "landlord_c": "sparsam",
    },
    default_policy: "normal",
    // Handwerksbetrieb (6.2). Beträge in Cent.
    craft: (
        role: "craftsman",
        call_out_fee: 3500,
        labor_per_hour: 4800,
        // Fester Aufschlag je Auftrag für Vorbereiten, Abschluss und Wege,
        // in der Wartezeit-Schätzung (nicht im Preis).
        overhead_minutes: 60,
        // Frühestens so viele Minuten nach der Vergabe beginnt ein Auftrag.
        lead_minutes: 30,
        // Eine Zuteilung, die so lange nicht begonnen wurde, geht zurück in
        // die Schlange (6.3, Sicherung; Blockende greift meist früher).
        assign_timeout_minutes: 60,
        // Nach so vielen abgebrochenen Versuchen gibt der Betrieb auf; die
        // Eigentümer-Regel versucht es am Folgetag neu (7.3).
        max_attempts: 3,
    ),
    // Je Objekttyp: Arbeitszeit für Preis und Schätzung, Ersatzteil (Ware
    // aus goods.ron, Materialpreis = deren `price`).
    repairs: {
        "radiator": ( labor_minutes: 45, part: "spare_parts" ),
        "faucet":   ( labor_minutes: 30, part: "spare_parts" ),
        "stove":    ( labor_minutes: 60, part: "spare_parts" ),
        "bed":      ( labor_minutes: 40, part: "spare_parts" ),
    },
    // Behobene Defekte so lange behalten (für #56).
    retain_closed_days: 14,
    // Typen, deren Meldung als dringend gilt (Report, Monitor; 4.2).
    urgent: ["radiator", "faucet"],
),
```

**Rust** (`city_content/src/balance.rs`, `serde(default)` für den ganzen Abschnitt):

```rust
pub struct MaintenanceBalance {
    pub policies: BTreeMap<String, PolicyDef>,
    pub owners: BTreeMap<String, String>,
    pub default_policy: String,
    pub craft: CraftBalance,
    pub repairs: BTreeMap<String, RepairDef>,
    pub retain_closed_days: u32,
    pub urgent: Vec<String>,
}
pub struct PolicyDef { pub reaction_minutes: Option<u32> }
pub struct CraftBalance { pub role: String, pub call_out_fee: i64, pub labor_per_hour: i64,
                          pub overhead_minutes: u32, pub lead_minutes: u32,
                          pub assign_timeout_minutes: u32, pub max_attempts: u8 }
pub struct RepairDef { pub labor_minutes: u32, pub part: String }
```

`Default` liefert genau die Werte oben. Damit laden Testinhalte ohne Abschnitt dasselbe wie das
Repo. Beträge sind `i64` in Cent, wie die übrigen Abschnitte (`money`).

**Festpreise** (gerechnet: Anfahrt + Arbeitszeit · 48 €/h + Teil zu 8 €):

| Typ | Arbeitszeit | Preis |
|---|---|---|
| `radiator` | 45 min | 35 + 36 + 8 = **79 €** |
| `faucet` | 30 min | 35 + 24 + 8 = **67 €** |
| `stove` | 60 min | 35 + 48 + 8 = **91 €** |
| `bed` | 40 min | 35 + 32 + 8 = **75 €** |

Die Eigentümerkonten starten mit 10 000 € (`balance.ron`, `money`). In M2 fließt ihnen nichts zu,
die Miete kommt erst mit 2.9. Es reicht trotzdem für über 100 Reparaturen. Zahlungsunfähigkeit
eines Eigentümers ist in M2 nur ein Testfall (5.2).

### 2.7 Szenarien

**`scenarios/maengel_7_tage.ron`** (neu): eine Woche mit drei Ausfällen ab Start, Seed 1.

```ron
Scenario(
    name: "Mängel 7 Tage",
    district: "mini",
    seed: 1,
    days: 7,
    objects: {
        "b_flat_2_faucet":   ( broken: true ),   // Rentnerin allein, landlord_b (480 min)
        "b_flat_5_bed_1":    ( broken: true ),   // Rentnerpaar, landlord_b
        "c_flat_1_radiator": ( broken: true ),   // zwei Pendler + 1, landlord_c (1440 min)
    },
    expectations: [
        // alle Erwartungen aus mini_7_tage, dazu:
        RepairTime(max_hours: 72),
    ],
)
```

- `RepairTime` misst ab Meldung (9.2).
- `landlord_c` mit „sparsam“ (24 h) plus Wartezeit liegt im Mittel unter 30 h. Das Szenario
  startet am Montag (Starttag aus `mini`); `RepairTime(72)` ist hier deshalb grün, sagt aber
  nichts über das Wochenende. Den schlimmsten Fall rechnet 9.2, geprüft wird er im
  Wochenendtest (13.1 Nr. 6) mit `RepairTime` (Kritik 2 W8).
- **Beim Wasserhahn hält der Rückfall `CriticalNeeds`.**
  - Ein Bewohner ohne Wasserhahn hat bis zur Reparatur ein `HomelessOrLacking` mit `water`.
  - Wasser bekommt er im Notbad [#52 E §2.4, §7.2 plus 8.2].
  - Gemessen wird das in Commit 8. Hält `CriticalNeeds` hier nicht, ist das ein Befund und kein
    Grund, die Grenze zu lockern (R1).

**`scenarios/maengel_14_tage.ron`** (neu, Kritik 2 W7): Ausfälle aus echten Würfen. In
`mini_7_tage` und den 14-Tage-Läufen aus #52 fällt sonst nichts aus (alle Objekte starten bei 100;
ein Hahn für drei Personen erreicht die Schwelle frühestens an Tag 21, 2.1). Die Kette
Verschleiß → Wurf → Meldung → Auftrag liefe dann nur über Überschreibungen mit `broken` und
Testhaken.

```ron
Scenario(
    name: "Mängel 14 Tage",
    district: "mini",
    seed: 1,
    days: 14,
    objects: {
        // „Bruchbude Haus C“ (Issue, Projektplan): knapp unter der Schwelle,
        // ohne `broken`. Ausfälle entstehen über `failure_roll`.
        "c_flat_1_faucet":   ( condition: Some(34) ),  // Schwelle 35
        "c_flat_2_radiator": ( condition: Some(39) ),  // Schwelle 40, Tageswurf
        "c_flat_2_stove":    ( condition: Some(34) ),  // Schwelle 35
        // Haus B zum Vergleich (normal)
        "b_flat_4_faucet":   ( condition: Some(35) ),
    },
    expectations: [
        // alle Erwartungen aus mini_7_tage, dazu:
        RepairTime(max_hours: 72),
    ],
)
```

- **Gerechnet:** Hahn `c_flat_1` (drei Personen, rund 17 Nutzungen/Tag, −2,75/Tag) würfelt ab
  dem ersten Tag; im Mittel fällt er nach rund 73 Nutzungen aus, also an Tag 4–5. Die Heizung
  `c_flat_2` würfelt täglich ab Tag 1 mit 0,25 % und steigend; in 14 Tagen fällt sie nur auf
  einem Teil der Seeds aus. Das ist gewollt: Die Seeds 1–36 decken beides ab.
- **Gemessen** wird in Commit 8 je Seed: Zahl der Ausfälle, Meldungen und Behebungen,
  `RepairTime`, `CriticalNeeds`. Alle vier IDs stehen so in `mini.ron` (Zeilen 556, 736, 782,
  783).
- `c_flat_2` ist im Szenario „Ohne Geld“ aus #52 belegt [#52 E §9.1]. Dieses Szenario ist davon
  unabhängig; es setzt keine Haushaltswerte.

**`scenarios/heizung_reparatur.ron`** (neu): Kausalkette „Heizungsausfall bis zur Reparatur“,
Seed 1, zwei Tage.

```ron
Scenario(
    name: "Heizung Reparatur",
    district: "mini",
    seed: 1,
    days: 2,
    objects: { "c_flat_1_radiator": ( broken: true ) },
    owners:  { "landlord_c": "gewissenhaft" },
    expectations: [ RepairTime(max_hours: 24) ],
)
```

- Der Lauf startet am Spieltag 0 (Montag, Frühling) um 00:00 mit der Nacht-Außenkurve aus
  `climate`.
- Haus C verliert Wärme mit `heat_loss` 0,08.
- Gerechnet fällt der Raum gegen 03:30 unter 16 °C.
- Die Meldung kommt bei der ersten Aktionswahl eines Mitglieds von `c_flat_1` (spätestens
  morgens).
- Danach laufen Frist (120 min), Auftrag, Zuteilung in der Schicht ab 07:30, Fahrt und
  Reparatur.
- Gerechnet über 18 °C rund 1,5 h nach der Reparatur, laut Kalibrierung „14 → 20 °C in etwa 2 h“.
- **Nur für `RepairTime`** (Kritik 2 K7). Bei einem Ausfall ab 00:00 fallen Ausfall und erste
  Aktionswahl in denselben Start. Die Kausalkette prüft deshalb der Test
  `heating_failure_chain_until_repair` ohne Startausfall, mit `fail_object_for_test` um 01:00
  (13.1 Nr. 3), und liest sie aus `MaintenanceEvents` und `room_climate`.

**Szenarien von #56 und #57** nutzen `objects` und `owners` („nie“). Sie entstehen dort, nicht
hier (#61 Q34).

### 2.8 Ladeprüfung

In `city_content`, als `ContentError::Invalid` mit Ort:

1. **`WearProfile`.**
   - `per_use` und `per_day` sind endlich und ≥ 0.
   - `failure_below` ist ≤ 100.
   - Ist `failure_below > 0`, ist `failure_scale` ganzzahlig und ≥ 1 (der Content führt ein
     `f32`; `WearSpec` rundet, 1.2; Kritik 1 M4).
2. **Ausfallfähiger Typ** (`failure_below > 0`).
   - Er führt `state.broken` als Bool.
   - Er hat mindestens eine Interaktion mit dem Tag `repair`.
   - `maintenance.repairs` hat einen Eintrag für ihn.
   - Dessen `part` ist eine Ware in `goods.ron`.
3. **Interaktionen mit `MayModify`** haben `modes` ohne `Player`. **Vorläufig für M2**: Das
   Projektplan-Beispiel `repair.radiator` hat `modes: [Npc, PlayerActive, PlayerAuto]`
   (`projektplan.md:640`). Die Regel fällt mit 5.3/5.5, wenn der Spieler reparieren darf
   (Kommentar im Code mit Verweis; Kritik 2 K4).
4. **`maintenance`.**
   - `owners` nennt nur bekannte Politiken, `default_policy` ist bekannt.
   - `craft.role` ist eine Rolle in `roles.ron`.
   - Ein Viertel ohne Handwerker ist **kein** Ladefehler. Zur Laufzeit gibt es dann keinen
     Betrieb (`NoCraftBusiness`, 5.2), und der Report zählt die offenen Mängel. Ein Viertel mit
     Bewohnern dieser Rolle braucht einen Ort mit ihrem `workplace_kind`; das prüft die
     bestehende Rollenprüfung.
   - Eine Eigentümer-ID in `owners`, die in keinem Viertel vorkommt, ist kein Fehler. Inhalte
     teilen `balance.ron` über Viertel hinweg.
5. **`PlacedObjectDef.condition`** liegt in 0..=100. `broken: Some(true)` ist nur bei Typen
   mit `state.broken` erlaubt.
6. **Szenario.** `objects` nennt nur vorhandene Objekte, `owners` nur bekannte Politiken (1.3).
7. **Tasks.** Es gelten die neuen Regeln aus 2.4.
8. **Ausrüstungswaren** (`maintenance.repairs[*].part` und die Ware mit Tag `toolbox`) tragen
   keinen Tag, den ein Einlagern oder Verzehren nimmt (`food`, Tags aus `pantry.*`, Verzehr über
   `ConsumeTag` außerhalb von `repair.*`). So legt kein Schritt aus #49, #51 oder #52 Werkzeug
   oder Teil ab (6.5; Kritik 1 M3, Kritik 2 K9).

**Wann welche Regel kommt** (14). Regeln 1, 5 und 6 kommen mit Commit 1. Regeln 2, 3, 4, 7 und
8 kommen mit Commit 5a, zusammen mit `repair.*`, der Rolle und den Tasks. Sonst schlüge die Prüfung
für `mini` in den Commits 1–4 fehl: Heizung, Hahn, Herd und Bett haben dann noch keine
Reparatur.

Validator-Tests: je Regel ein Negativfall in `city_content/tests/validator.rs` (13.2).

---

## 3. Verschleiß und Ausfall

### 3.1 Verschleiß je Nutzung

Der Ort ist `advance_interactions` (`objects.rs`), im Zweig für abgeschlossene Interaktionen.
Er läuft im selben Zugriff auf den `ObjectState` wie `apply_completion_effects`
(`objects.rs:521-529`), also vor `touch_object` und `finish_interaction` in derselben
Schleifenrunde:

```rust
// Issue #54: Verschleiß je Nutzung, dann Ausfallwurf (aktive Objekte).
// Nur beim zahlenden/ersten Mitglied (`applies_once`, objects.rs:490-492),
// nicht bei Reparaturen.
if let (Some(state), Some(interaction)) = (state.filter(|_| applies_once), interaction.as_ref())
    && !interaction.sets_condition()
    && let Some(spec) = wear.0.get(&object.type_id)
{
    maintenance::wear_on_use(state, spec);
    if maintenance::failure_roll_state(state, spec) {
        // Flag sofort setzen, im selben Zugriff (Kritik 1 M1, Kritik 2 K2):
        // `finish_interaction` kann im selben Tick den nächsten Schritt am
        // selben Objekt starten und muss es schon kaputt sehen.
        maintenance::set_broken_flag(state);
        failed.push((object_id, FailureOrigin::Use));
    }
}
```

- **Gilt nur bei regulärem Abschluss.** Ein abgebrochener Start oder Lauf (`InteractionEnd`
  „abgebrochen“) verschleißt nicht. Begründung: Verschleiß rechnet „je Nutzung“, und Notiz 0021
  rechnet Abbrüche als „nicht genutzt“. Ein Abschluss, der in `settle_goods_and_money` scheitert
  (`continue`, `objects.rs:498-505`), erreicht den Zweig nicht.
- **`applies_once`.** Bei Mehrpersonen-Interaktionen zählt die Nutzung einmal, über den
  bestehenden Schalter `pays_once` (`objects.rs:490-492`, Fassung 1 hatte die Prüfung im
  Schnipsel vergessen). Im MVP betrifft das keine verschleißende Interaktion.
- **`sets_condition()`.** Interaktionen mit einem `SetCondition`-Effekt (alle `repair.*`)
  verschleißen nicht. Sonst nähme die Reparatur sich sofort wieder 0,15 ab.
- **Sättigung:** `condition_milli = condition_milli.saturating_sub(per_use_milli)`.
- **Reihenfolge.** Das Flag steht sofort. Nach der Schleife verarbeitet
  `maintenance::register_failure` (3.4) die Liste `failed` in `ObjectId`-Reihenfolge: Defekt,
  Ereignis, `touch_object`. Das Flag ist dort schon gesetzt; `register_failure` erkennt das
  (kein offener Defekt → anlegen).
  - `settle_queues` ruft `advance_interactions` **nicht** selbst: Das System folgt in der Kette
    ohnehin (`world.rs:156-163`). Nur Aufrufe außerhalb des Zeitplans (Startausfall,
    Testhaken) rufen es, wegen `debug_assert!(is_settled)` (`world.rs:722-727`).
  - Die Nutzerin hat ihre Interaktion schon beendet. Wer in der Schlange steht, wird über
    `touch_object` aufgeweckt und bricht beim Start mit `ObjectBroken` ab (bestehender Weg).
- **Eine laufende Interaktion an einem anderen Slot** desselben Objekts (gibt es im MVP nicht)
  läuft zu Ende. Das folgt der Regel aus Notiz 0021: Prüfung beim Start.

### 3.2 Verschleiß je Tag

Ein System `maintenance_tick` im Satz Periodic läuft nach `household_tick` [#52] und vor
`update_climate`:

```
generate_day_plans → weekly_payments → business_tick [#51] → household_tick [#52]
  → maintenance_tick [#54] → update_climate
```

**Rasterwache** (Kritik 1 B1, Kritik 2 B2). Der Satz `Periodic` läuft im vollen Lauf in jedem
Tick (`world.rs:131-171`), eine Minute hat 120 Ticks. Erste Zeile von `maintenance_tick`:

```rust
if !now.is_aligned(SimTime::NEEDS_PERIOD) {
    return; // wie update_climate (climate.rs:244) und household_tick [#52 E §11.2]
}
```

Ohne sie zöge der volle Lauf den Tagesverschleiß 120-mal je Minute ab, der Ereignissprung nur in
den besuchten Ticks. Dasselbe gilt für Eigentümer-Regel, Ablauf und Zuteilung: Der Arbeitsblock
beginnt mit Streuung auf ganzen Minuten (`day_plan.rs:400-402`, `jitter_minutes: 10`), also oft
zwischen zwei Rastertakten. Ohne Wache teilte der volle Lauf z. B. um 07:32 zu, der Sprung um
07:35; `Assigned { at }` ist gehasht. **Auch „in der Schicht“ wird nur auf dem Raster geprüft.**
Das 5-Minuten-Raster ist immer periodisch (`scheduler.rs:157-160`, `NEEDS_PERIOD`), der Sprung
besucht also jeden Rastertick. Auf dem Raster macht der Tick in dieser Reihenfolge:

1. **Tagesverschleiß im Fenster 04:00–05:15.**
   - Liegt `tick_of_day` in `[4 h, 4 h + 16 · NEEDS_PERIOD)`, dann gilt
     `slot = (tick_of_day − 4 h) / NEEDS_PERIOD` (in Ticks, nicht über die Minute).
   - Jedes Objekt mit `wears()` und `object_id % 16 == slot` verliert `per_day_milli`.
   - Passive Objekte (`spec.passive()`) würfeln danach (3.3).
   - Die Liste je Slot ist abgeleitet: `WearSlots([Vec<ObjectId>; 16])`, beim Spawnen gefüllt,
     nicht gehasht.
   - Die Verteilung spart Spitzen (#88): mini hat rund 120 Objekte mit Verschleiß, je Slot also
     etwa 8.
2. **Aufräumen** (nur um 04:00): Behobene Defekte, die älter als `retain_closed_days` sind, fallen
   aus `Defects::closed`.
3. **Invariante und Ablauf der Zuteilungen** (6.3, 6.4): `Underway { a }` ohne `CurrentTask`
   `craft.job` bei `a` → `debug_assert!`, im Release zurück auf `Queued`. `Assigned { a, at }` →
   `Queued`, wenn der lebende Arbeitsblock von `a` nicht mehr läuft, `a` kein Handwerker mehr ist
   oder `now ≥ at + assign_timeout`.
4. **Eigentümer-Regel** (5.2).
5. **Zuteilung** an Handwerker (6.3).

**Frühes Ende.** Schritt 3 läuft nur mit einem `Assigned`/`Underway`, Schritt 4 nur mit einem
gemeldeten Defekt ohne Auftrag, Schritt 5 nur mit einem `Queued`. Jedes ist ein Blick auf eine
`BTreeMap`. In den meisten Rasterticks tut `maintenance_tick` nichts.

**Warum 04:00.** Das ist der Kommentar in `PERIODIC_TICKS` („Tagesplanung, Verschleiß,
Zufriedenheit: täglich ab 04:00“). Die Tagesplanung um 04:00 läuft vorher und sieht deshalb den
Zustand vom Vortag. Das ist egal, sie liest keinen Zustand.

**Warum es keinen neuen Term in `next_event_tick` braucht:** Siehe 10.2.

### 3.3 Ausfallwurf

```rust
// maintenance.rs
pub(crate) fn failure_roll_state(state: &mut ObjectState, spec: &WearSpec) -> bool {
    if is_broken(state) {
        return false;
    }
    let ppm = failure_ppm(spec, state.condition_milli);
    if ppm == 0 {
        return false; // kein Zug: RNG-Folge unverändert über der Schwelle
    }
    // Kein RNG: Typ kann nicht ausfallen, Objekt ohne Eigentümerkonto (O19)
    // oder Testaufbau über `from_type`. Dann nie ein Ausfall, kein Panik
    // (Kritik 1 M4: Fassung 1 hatte `expect`).
    let Some(rng) = state.wear_rng.as_mut() else {
        return false;
    };
    rng.next_u64() % 1_000_000 < u64::from(ppm)
}
```

- **Ohne Eigentümerkonto kein Wurf** (Kritik 1 I10, O19 [Peter], Empfehlung). Gebäude der Stadt
  haben kein Konto (`economy.rs:560`), also keinen Eintrag in `OwnerDirectory`. Ein Defekt dort
  bekäme nie einen Auftrag und nie eine Meldung (kein Haushalt gehört zu `community`). Ausfallen
  könnten aber `shelter_faucet`, `shelter_bed_1`–`_4` und `community_radiator`
  (`mini.ron:1002-1039`). 8.2 macht `shelter_faucet` zur Rückfallquelle bei kaputtem Hahn und
  erhöht seine Nutzung; ein Ausfall dort wäre endgültig. Diese Objekte verschleißen weiter
  (sichtbar im Report), würfeln aber nicht, weil sie keinen RNG bekommen (1.1, 1.3).

- **Aktive Objekte** (`per_use > 0`) würfeln nur nach einer Nutzung (3.1), nie im Tagestakt. Eine
  laufende Interaktion wird also nie von einem Ausfall um 04:00 getroffen (Rat aus der
  Orientierung).
- **Passive Objekte** (`per_use == 0`, im MVP nur die Heizung) würfeln im Tagestakt direkt nach
  ihrem Verschleiß. Ein Heizkörper hat keine laufende Interaktion; sein Slot `work` dient nur der
  Reparatur.
- **Ein kaputtes Objekt würfelt nicht.**
- **Über der Schwelle wird nicht gezogen.** Der RNG-Stand ändert sich nicht, und der Hash bleibt
  in `mini_7_tage` ohne Ausfall unverändert bis auf den Formatwechsel (10.1).
- **Wahrscheinlichkeit**, ganzzahlig:
  `ppm = (failure_below_milli − condition_milli) · 1000 / failure_scale`, gekappt auf 1 000 000.
  - Bei `condition_milli` 0 und `faucet` sind das 35 000 · 1000 / 400 = 87 500 ppm, also 8,75 %.
  - Ein vollständig verschlissenes Objekt fällt also nicht sofort aus. Das folgt der Formel
    des Issues.

### 3.4 Der Ausfallweg

```rust
// maintenance.rs
/// Einziger Weg zu `broken = true` außerhalb von Inhalten (Start) und
/// `set_object_flag` (Testhaken). Setzt das Flag, weckt Schlangen und
/// Wartende, legt den Defekt an.
pub fn register_failure(world: &mut World, object: ObjectId, origin: FailureOrigin);
```

Ablauf:

1. **Flag setzen**, falls noch nicht gesetzt: `state.values["broken"] = Bool(true)`. Beim
   Ausfall nach Nutzung steht es schon (3.1). Gibt es schon einen offenen Defekt, ist der Aufruf
   ein No-op. Das ist idempotent für den Startweg.
2. **Wecken.** `queues::touch_object(world, object)`; außerhalb des Zeitplans (Start, Testhaken)
   dazu `queues::settle_queues(world)`, wie `set_object_flag` (`world.rs:484-500`). Im Zeitplan
   folgt `settle_queues` ohnehin nach `advance_interactions` (3.1). Das verlangt der Vertrag aus
   #52 [#52 E §7.4]:
   - Schlafsaal und Notbad sehen über `home_lacking` beim nächsten Aufbau des Kontexts, dass
     `sleep_place`, `toilet`, `shower` oder `water` fehlt.
   - `touch_object` berührt nur Schlangen (`queues.rs:392-405`). Ein `Wait` auf
     `ObjectFlag(broken, false)` wird nicht geweckt, sondern fragt ab (`next_poll`,
     `execution.rs:1664-1674`, Kritik 1 M2). Für den Determinismus ändert das nichts.
3. **Defekt anlegen.**
   - `DefectId(next_id)`; `unit` aus `PlaceMeta.unit_id` mit Viertel; `owner` aus
     `OwnerDirectory`.
   - `failed_at = now`, bei `Start` also der Starttick.
   - `report: None`.
   - Eintrag in `by_object` und, wenn die Einheit einen möglichen Melder hat, in
     `unreported[unit_nr]` (1.4).
   - `counters.failures[type] += 1`.
4. **Ereignis.** `MaintenanceEvents` bekommt `Failed`.

Klima braucht keinen Aufruf. `heating_target` liest `broken` bei jedem Klimaschritt
(`climate.rs:162-170`).

**Testhaken.** `SimWorld::set_object_flag` bleibt, wie es ist, ohne Defekt: für bestehende Tests
und für #52. Neu ist:

```rust
impl SimWorld {
    /// Fällt ein Objekt jetzt aus, als Ausfall mit Herkunft `Test` (Issue #54).
    /// Für Tests der Kausalkette und den Wochenendfall (13.1).
    pub fn fail_object_for_test(&mut self, key: &str);
    /// Zustand setzen (Tests der Ausfallrate, 13.1).
    pub fn set_object_condition_for_test(&mut self, key: &str, condition_milli: u32);
}
```

**Abgrenzung zu `set_object_flag`.**

- `set_object_flag(key, "broken", true)` setzt nur das Flag. Ein Test von #52 bleibt so ohne
  Meldung und ohne Handwerker.
- Fällt ein Flag über `set_object_flag` auf `false`, während ein Defekt offen ist, gilt das
  Objekt als „anders heil“: `set_object_flag` ruft `maintenance::on_repaired(world, None,
  object, now)` (6.6). Der Defekt schließt, ein aktiver Auftrag wird ohne Kosten storniert
  (Kritik 1 I3). Fassung 1 hatte hier nur ein `debug_assert`; dann liefe ein wartender Auftrag
  ohne Ende gegen `ContractFailed`.

### 3.5 Startzustand

`spawn_object_with` (1.3):

1. `condition_milli = condition.unwrap_or(100) · 1000`.
2. `wear_rng = (spec.can_fail() && owners.by_place.contains_key(&place)).then(|| object_rng(seed, id))`
   (1.1, I10, O19). Verschleiß ohne RNG ist möglich (Stadtobjekte).
3. Mit `broken: Some(true)` geht es danach über `register_failure(.., FailureOrigin::Start)`.

`populate_district` spawnt Objekte **vor** den Haushalten (`world.rs`, Karte §1.3).
`register_failure` braucht aber `OwnerDirectory`. Deshalb wird das Verzeichnis vor den Objekten
gebaut, und die Startausfälle laufen nach dem Spawnen aller Objekte des Viertels.
`touch_object` ist dann ein No-op, weil es noch keine Agenten gibt.

### 3.6 Reparaturqualität

`apply_completion_effects` bekommt einen Parameter:

```rust
pub fn apply_completion_effects(
    interaction: &Interaction,
    needs: &mut Needs,
    state: Option<&mut ObjectState>,
    /// Qualität in Promille (0..=1000), gezogen nur für Interaktionen mit
    /// `SetCondition { by_quality: true }`; sonst `None`.
    quality: Option<u16>,
);
// SetCondition { min, max, by_quality }:
//   by_quality && Some(q): condition_milli = min · 1000 + (max − min) · q
//                          (in Tausendsteln; Fassung 1 rundete auf ganze Punkte)
//   sonst:                 condition_milli = max · 1000   (heutiges Verhalten)
```

- **Gezogen** wird in `advance_interactions` aus dem `AgentRng` des Handelnden, mit
  `rng.next_u64() % 1001` wie `random_minutes` (`scheduler.rs:134-136`; `gen_range` gibt es mit
  `rand_chacha 0.10` allein nicht, Kritik 1 M5), und nur, wenn `interaction.quality_drawn()`.
- **Andere Interaktionen** ziehen nicht. Die RNG-Folge aller Bewohner bleibt deshalb unverändert.
- **Die Spanne 55–95** entspricht den Grenzen des Effekts. Der Akzeptanzpunkt verlangt
  „Zustand im Rahmen der Effekt-Grenzen“.
- **Fertigkeit** (Projektplan: „Skill“) gibt es in M2 nicht. Gleichverteilung ist die Annahme
  (O9).

Danach ruft der Abschlusszweig den Reparaturweg (6.6). Der schließt den Defekt und ruft
`touch_object` für den Übergang `broken → false`; `settle_queues` folgt in der Kette.

---

## 4. Mängelmeldung

### 4.1 Wer bemerkt, wer meldet

**Regel** (#61 Q21): Ein Defekt wird bei der ersten Aktionswahl eines wachen Agenten gemeldet,
der in der Einheit des Objekts steht und dort hingehört. Hingehören heißt eines von beiden:

- **Haushaltsmitglied.** Die Wohnung (`Household.home` → Einheit) ist die Einheit des Defekts.
- **Personal.** `is_staff_at(place)` gilt für den Ort des Agenten in dieser Einheit. Das deckt
  `bakery_staff_faucet` und künftige Betriebsgeräte ab. Bäcker und Verkäufer melden an
  `bakery_owner` bzw. `kiosk_owner`.

**Wo.** Am Anfang von `apply_pick` (`ai.rs:2487`). Der Haken läuft vor dem Start der gewählten
Aktion:

```rust
// ai.rs, apply_pick
maintenance::report_on_pick(world, agent, location_place, now);
```

```rust
// maintenance.rs
pub(crate) fn report_on_pick(world: &mut World, agent: AgentId, at: PlaceId, now: SimTime) {
    let defects = world.resource::<Defects>();
    if defects.unreported.is_empty() {
        return; // häufigster Fall: ein Blick, keine Arbeit
    }
    // Einheitennummer aus `UnitIndex` (abgeleitet), kein String je Wahl (K6).
    let Some(unit) = world.resource::<UnitIndex>().0.get(&at).copied() else { return };
    let Some(ids) = defects.unreported.get(&unit) else { return };
    if !belongs_to(world, agent, unit, at) { return; }
    for id in ids.clone() { file_report(world, id, agent, now); }
}
```

- **Determinismus.** `apply_pick` läuft sequentiell in `AgentId`-Reihenfolge (`decide_actions`,
  Karte §6). Bemerken zwei Mitglieder im selben Tick, meldet das mit der kleineren ID.
- **Wach.** Wer eine Aktion wählt, ist wach. Schlaf ist eine laufende Interaktion (`bed.sleep`),
  in der niemand wählt.
- **Nachts** meldet also, wer aufwacht oder vom Bett zur Toilette geht. Ein Ausfall um 04:00
  wird spätestens beim Aufstehen gemeldet.
- **Der Spieler** wählt nicht über `apply_pick` (`pick_one` liefert `None`). Ausfälle in
  `a_flat_2` bleiben ungemeldet, bis 5.5 die Meldung durch den Spieler bringt.
- **Objekte ohne Einheit** (Außenwelt, Straße) und Objekte der Stadt fallen nicht aus (3.3,
  O19): Sie haben kein Eigentümerkonto und damit keinen Objekt-RNG. Es gibt also keinen Defekt,
  den niemand melden könnte. Eine Stadt-Politik mit Konto und Melder ist O10.
- **Einheiten ohne möglichen Melder** (Spielerwohnung `a_flat_2`) bekommen keinen Eintrag in
  `unreported` (1.4). Der frühe Ausstieg greift also auch dann, wenn dort ein Defekt offen ist.

### 4.2 Die Meldung

`file_report(world, id, reporter, now)`:

1. Bei `defect.report` setzt es `reported_at = now`, `reporter`, `household`
   (`Some(hh)`, wenn der Melder dort wohnt) und `deadline` aus der Politik des Eigentümers (5.1).
   Die Frist wird auf das 5-Minuten-Raster aufgerundet:
   `deadline = ceil5(now + reaction)`; ohne Eigentümer oder bei „nie“ ist sie `None`.
2. Der Defekt verlässt `unreported[unit]`; eine leere Menge wird entfernt.
3. `counters.reports[type] += 1`.
4. `MaintenanceEvents` bekommt `Reported`.

**An wen.** An den Eigentümer des Gebäudes (`OwnerDirectory`), das Konto `<viertel>/<owner>`.
Die Meldung ist ein Datenobjekt und keine Nachricht: Eigentümer sind Regeln (#61 Q4). 2.9 hängt
sie an den Mietvertrag, 2.10 rechnet ab `reported_at` (#56). #60 zeigt Alter und Auftragsstatus.

**Dringend.** Ist der Typ in `balance.maintenance.urgent` (`["radiator", "faucet"]`, 2.6),
trägt das Ereignis `Reported { urgent: true }`. `EventKind::UrgentDefect` wird nicht zugestellt
(1.11). Das Flag dient dem Report und dem Monitor.

### 4.3 Was die Meldung nicht tut

- Sie ändert keine Bedürfnisse und keine Zufriedenheit. Das ist #56.
- Sie ändert kein Verhalten des Melders. Den Rückfall regelt `home_lacking` ab dem Ausfall, nicht
  ab der Meldung (8).
- Sie startet keinen Task beim Mieter. Eine Mängelmeldung als Aktion mit Dauer, zum Beispiel ein
  Anruf, gibt es nicht. Die Meldung ist ein Nebeneffekt der Aktionswahl.

---

## 5. Eigentümer-Regel

### 5.1 Politik je Eigentümer

`OwnerPolicies` (1.6) entsteht in `populate_district`:

- Für jedes Gebäude mit Konto wird `owner_id` → `balance.maintenance.owners[owner_id]` oder
  `default_policy` → `reaction_minutes` aufgelöst.
- Szenario-Überschreibungen (`ScenarioDef.owners`) stehen dann schon in `balance` (1.3).
- Die Reaktionszeit wird in Ticks umgerechnet.

Zuordnung in mini (O3, [Peter]):

| Eigentümer | Häuser | Politik | Reaktion |
|---|---|---|---|
| `landlord_a` | Haus A (Ackerstraße 3) | gewissenhaft | 2 h |
| `landlord_b` | Haus B | normal | 8 h |
| `landlord_c` | Haus C (`heat_loss` 0,08) | sparsam | 24 h |
| `bakery_owner`, `kiosk_owner` | Läden | normal (Standard) | 8 h |
| `city` | Gemeindezentrum | – (kein Konto) | nie |

Haus C ist schlecht gedämmt, und sein Eigentümer reagiert langsam. Das passt zum Thema „kalte
Wohnung“ in #56 und #57, ohne dass ein Szenario es setzen muss.

### 5.2 Entscheidung bei Fristablauf

In `maintenance_tick`, Schritt 3, für jeden offenen Defekt in `DefectId`-Reihenfolge, wenn alles
zutrifft:

- `report` ist gesetzt.
- `deadline ≤ now`.
- `job` ist `None`.
- `retry_at` ist `None` oder `≤ now`.
- `owner` ist gesetzt.

Dann:

```rust
match craft::place_order(world, OrderRequest {
        object, payer: owner, origin: JobOrigin::OwnerPolicy, defect: Some(id) }, now) {
    Ok(job) => defect.job = Some(job),
    Err(OrderError::InsufficientFunds) => {
        defect.retry_at = Some(next_day_0400(now));
        counters.deferred_for_funds += 1;     // Ereignis Deferred
    }
    Err(OrderError::NoCraftBusiness) => defect.retry_at = Some(next_day_0400(now)),
    Err(e) => debug_assert!(false, "Eigentümer-Auftrag: {e:?}"),
}
```

**Deckung.** `place_order` prüft `balance(payer) − committed(payer) ≥ price.total()`. Dabei ist
`committed` die Summe der Festpreise aktiver Aufträge desselben Zahlers. Eigentümerkonten haben
keinen Dispo (`overdraft: false`, Karte §9).

**Kein Abbruch durch die Politik.** Ein Eigentümer storniert nie. `CancelOrder` gibt es nur für
`JobOrigin::Task` (7.2).

**„Nie“.** Der Defekt bleibt offen und gemeldet, ohne Frist. Das ist der Fall
„Vernachlässigter Mangel“ für #56.

### 5.3 Eigentümer-Konto

| Fluss | Von | An | Zweck | Wann |
|---|---|---|---|---|
| Reparatur | `Owner(<viertel>/<owner>)` | `OutsideWorld(CraftServices)` | `Repair { job, object }` | Abschluss der Reparatur (6.6) |
| Anfahrt bei Storno | Zahler des Auftrags (nur `JobOrigin::Task`) | `OutsideWorld(CraftServices)` | `CallOut { job }` | `cancel_order`, wenn `Underway` (7.2) |

Gebucht wird über `post(...)` (`economy.rs:443`). Die Geldmengenerhaltung (`MoneyConservation`)
zählt Außenwelt-Flüsse als Quelle bzw. Senke nach Kategorie. `CraftServices` erscheint in der
Bilanz als neue Zeile „handwerk“ (9.1).

Die Projektplan-Tabelle sagt „Auftraggeber → Handwerksbetrieb“. Der Betrieb liegt in der
Außenwelt (#61 Q5) und hat kein eigenes Konto. Die Zahlung geht deshalb an die Außenwelt, und den
Lohn des Handwerkers zahlt die Außenwelt (`CommuterWage`). Ein Betriebskonto mit Lohnzahlung aus
Einnahmen ist O18.

---

## 6. Handwerksbetrieb und Handwerker

### 6.1 Der Betrieb

**Ein Betrieb je Viertel.** Er ist kein Agent und hat kein Konto; er ist eine Regel über
`CraftJobs` plus die Agenten mit der Rolle `craft.role`. Abgeleitet beim Bevölkern, nicht
gehasht:

```rust
// craft.rs
#[derive(Resource, Clone, Debug, Default)]
pub struct CraftCatalog {
    /// Viertel → Handwerker (AgentId, aufsteigend), aus der Rolle.
    pub staff: BTreeMap<String, Vec<AgentId>>,
    /// Viertel → Ort der Werkstatt (`workplace_kind` der Rolle).
    pub shop: BTreeMap<String, PlaceId>,
    /// Objekttyp → Preisbestandteile (aus `maintenance.repairs`, Material
    /// aus `goods.ron`).
    pub prices: BTreeMap<String, JobPrice>,
    pub labor_ticks: BTreeMap<String, u64>,
    pub overhead_ticks: u64,
    pub lead_ticks: u64,
    /// Schicht der Rolle ohne Streuung (für die Wartezeit-Schätzung).
    pub shift: ShiftCalendar,
}

/// Arbeitszeiten der Rolle ohne Streuung, aus `RoleDef.shifts` beim
/// Bevölkern abgeleitet (Kritik 2 K5: Fassung 1 nannte den Typ ohne
/// Definition). Je Wochentag die Fenster `[start_minute, end_minute)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShiftCalendar(pub [Vec<(u16, u16)>; 7]);
impl ShiftCalendar {
    /// Legt `work_ticks` Arbeitsticks ab `from` auf die Fenster und liefert
    /// den Tick, an dem sie aufgebraucht sind (`None` ohne Fenster).
    pub fn advance(&self, from: SimTime, work_ticks: u64) -> Option<SimTime>;
}
```

- **`staff` ist abgeleitet, ändert sich aber zur Laufzeit** (Wegzug). Es steht deshalb in
  `indexes_match_rebuild` (13.2): Neubau aus `AgentIndex` und `Role` muss gleich sein (Kritik 1
  M7).

- Ein Handwerker, der wegzieht (#52 „Wegzug“), verlässt `staff` über den Abmeldehaken
  `on_agent_removed` (7.3).
- Ein Viertel ohne Handwerker hat keinen Betrieb. `place_order` liefert `NoCraftBusiness`, und
  die Eigentümer-Regel versucht es am nächsten Tag wieder (5.2).
- **Lohn:** wie Pendler, aus der Außenwelt (`weekly_payments`, `economy.rs:775-800`). Der
  Arbeitsort liegt in `outside_world`, also gilt `FlowCategory::CommuterWage` ohne
  Codeänderung (Vorbemerkungen).

### 6.2 Angebot: Wartezeit und Preis

```rust
pub struct Quote { pub start: SimTime, pub wait: u64, pub price: JobPrice }

/// Gemeldeter Beginn für einen neuen Auftrag dieses Typs, jetzt vergeben.
/// `None` ohne Betrieb im Viertel oder ohne Preis für den Typ.
pub fn quote(world: &World, district: &str, type_id: &str, now: SimTime) -> Option<Quote>;
```

Rechnung, ganzzahlig und ohne Zufall:

1. **Rückstand.** `backlog` ist die Summe über alle aktiven Aufträge des Viertels von
   `labor_ticks[type] + overhead_ticks`. Für `Underway` zählt nur die Hälfte (grob „halb
   fertig“).
2. **Kapazität.** `n` ist die Zahl der Handwerker im Viertel (≥ 1).
3. **Beginn.** Ab `now + lead_ticks` werden `backlog / n` Arbeitsticks auf den Schichtkalender
   (`ShiftCalendar`, Mo–Fr 07:30–16:00 ohne Streuung) gelegt. Der erste Arbeitstick danach ist
   `start`.
4. **`wait = start − now`.** Der Wert wird auf das Raster aufgerundet.

Der Akzeptanzpunkt „zwei Aufträge nacheinander, gemeldete Wartezeit steigt“ folgt direkt: Der
zweite Auftrag sieht den ersten im Rückstand.

**Preis.** `JobPrice { call_out, labor: labor_per_hour · labor_minutes / 60, material }` wird bei
der Vergabe festgesetzt und ändert sich nicht mehr. Die tatsächliche Dauer der Reparatur (Spanne
aus 2.2) ändert den Preis nicht (O4, [Peter]).

### 6.3 Vergabe, Schlange und Zuteilung

```rust
pub struct OrderRequest { pub object: ObjectId, pub payer: AccountId,
                          pub origin: JobOrigin, pub defect: Option<DefectId> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderError { UnknownObject, NotBroken, AlreadyOrdered, NoCraftBusiness, NoPrice,
                      InsufficientFunds }

/// Vergibt einen Auftrag (Eigentümer-Regel oder `Order`-Schritt).
pub fn place_order(world: &mut World, req: OrderRequest, now: SimTime) -> Result<JobId, OrderError>;
```

**Ablauf von `place_order`:**

1. Das Objekt muss existieren und `broken` sein.
2. Es darf noch keinen Auftrag haben (`CraftJobs::by_object`).
3. `quote` muss `Some` liefern.
4. Die Deckung muss stimmen (5.2).
5. Dann legt es `Job { status: Queued, quoted_start, price, … }` an.
6. Der Zähler `ordered` steigt, `quoted_wait_ticks += wait`.
7. Gibt es einen offenen Defekt zum Objekt, wird `defect.job = Some(id)` gesetzt. Das gilt auch
   bei `JobOrigin::Task`; der Defekt schließt so über denselben Weg.
8. `MaintenanceEvents` bekommt `Ordered`.

**Zuteilung** (`assign_jobs`, in `maintenance_tick` Schritt 5, nur auf dem Raster und nur mit
einem `Queued`):

```rust
pub(crate) fn assign_jobs(world: &mut World, now: SimTime);
```

- **Verwerfen** (Kritik 1 I3). Ein `Queued`-Auftrag, dessen Objekt nicht mehr `broken` ist, wird
  ohne Kosten storniert (`stale_cancelled`, Ereignis `Cancelled { stale: true }`). Das passiert
  nur, wenn das Flag außerhalb von `on_repaired` fiel; `on_repaired` selbst räumt schon (6.6).
- **FIFO nach `JobId`.** Für jeden übrigen `Queued`-Auftrag nimmt die Zuteilung den ersten
  Handwerker des Viertels in `AgentId`-Reihenfolge, für den gilt:
  - Er hat keinen Auftrag (`by_agent`).
  - Er ist in der Schicht: Sein **lebender** Tagesplan (`DayPlans`, nach #51 mit
    `DayPlan::set_work_end` veränderlich [#51 B e02c821]) hat jetzt einen harten Arbeitsblock,
    und dieser endet nicht vor `now + labor_ticks + overhead_ticks`. So beginnt keiner einen
    Auftrag, den er nicht vor Schichtende schafft. Geprüft wird nur auf dem Raster (3.2).
  - Er ist nicht mitten in einem anderen Task als `craft.standby`. Lesbar über `CurrentTask`;
    eine laufende Bereitschaft stört nicht.
  - **Für ihn gilt kein Abbruchmalus auf `craft.job`** (`TaskPenalties::active("craft.job",
    now)`, Kritik 1 I2). Nach einem bestrafenden Abbruch (`SlotTaken`, `Unreachable`,
    `ContractFailed`, `TimeLimit`, `ReservationExpired`, `execution.rs:352-365`) trägt
    `craft.job` zwei Stunden lang −1000 (`tasks.rs:39-41`, an die Task-ID gebunden). Teilte
    `assign_jobs` ihm denselben Auftrag sofort wieder zu, stünde er `Assigned`, ohne ihn je zu
    wählen. So wartet der Auftrag in der Schlange, bis der Malus abläuft oder ein anderer
    Handwerker frei ist. Der Malus ist also die Rückstellung nach einem Fehlschlag; eine eigene
    Rückstellung im Auftrag braucht es nicht. Der Malus-Zeitpunkt muss nicht auf dem Raster
    liegen: Geprüft wird er nur in Rasterticks, im vollen Lauf wie im Sprung.
- **Status.** Der Auftrag wird `Assigned { agent, at: now }`; es gilt `by_agent[agent] = job`.
  `ensure_equipment` füllt Werkzeug und Ersatzteil auf (6.5). `MaintenanceEvents` bekommt
  `Assigned`.
- **Wecken.** Ist der Handwerker untätig, also ohne laufende Interaktion, ruft die Zuteilung
  `execution::schedule_wake(world, agent, now + 1)` (`execution.rs:493`).
  - Er wählt im nächsten Entscheidungstick neu.
  - Steckt er in `craft.standby`, wählt er nach dessen Ende (höchstens 40 min, 2.2).
  - Eine Unterbrechung über `Priority` ist nicht nötig. Das Projekt kennt dafür den
    Ereignisweg aus 2.2 (`CustomerWaiting`); er ist für Kunden gebaut, nicht für Aufträge (O8).

**Ablauf der Zuteilung** (`maintenance_tick` Schritt 3, Kritik 1 I1, Kritik 2 B1). `Assigned {
agent, at }` geht zurück auf `Queued` (`assign_expired += 1`, Ereignis `Requeued`), wenn

- der lebende harte Arbeitsblock von `agent` jetzt nicht läuft (`BlockEnded`);
- `agent` nicht mehr in `CraftCatalog.staff` steht (`NotCraftsman`);
- `now ≥ at + assign_timeout` (60 min, `Timeout`). Das ist eine Sicherung; mit der Regel für
  die Wahl (unten) beginnt `craft.job` spätestens nach dem Ende der laufenden Bereitschaft.
  **Ein `Timeout` zählt als Versuch** (`attempts += 1`, ab `max_attempts` aufgegeben wie in
  7.3). Sonst liefe ein Auftrag, der nie schätzbar ist oder bei jedem Start mit
  `begun == false` scheitert (6.4, ohne Malus und ohne Versuch), ohne Ende zwischen `Queued`
  und `Assigned` hin und her und hielte als ältester Auftrag die FIFO vorn besetzt. Mit der
  Zählung ist er nach höchstens drei Stunden aufgegeben, und spätere Aufträge kommen dran.
  `BlockEnded` und `NotCraftsman` zählen nicht: Dort liegt der Grund beim Handwerker, nicht beim
  Auftrag.

Der Ablauf läuft vor der Zuteilung im selben Rastertick. Nach einem `Timeout` kann derselbe
Handwerker den Auftrag sofort wieder bekommen; das ist richtig, `at` beginnt neu, und der Zähler
macht es sichtbar. Weil `Assigned` mit dem Block abläuft, gelten `job_places` und
`rights.commission` nie außerhalb der Schicht (1.7, 1.9).

**Wahl des Tasks.** Für einen Handwerker mit `Assigned`-Auftrag:

- `craft.job` ist auflösbar (`BindingSource::AssignedJob`), sonst nicht.
- Beim Bewerten gilt:
  - **Erster Schritt** `craft.prepare` in der Werkstatt: `est.first` liegt dort, also
    `is_staff = true` (`ai.rs:1686`).
  - **`is_duty`**: `allowed_in` und `duty_tags` teilen `work` und `craft.job`.
  - **Pflicht-Term:** `need_weight · duty_urgency(in_shift) · 60` (`ai.rs:2027-2032`).
  - **Keine Planstrafe.** Die Tags liegen im Arbeitsblock (`day_plan.rs:407-411`).
  - **`must_leave_before`** greift nicht, weil `is_duty` gilt (`ai.rs:1665`).
- **Das allein reicht nicht** (Kritik 2 W1; Fassung 1 behauptete „`craft.job` schlägt die
  Bereitschaft“). Die Wahl ist gewichtet zufällig unter den besten drei mit mindestens dem
  halben Bestwert (`ai.rs:119-122`, `:2287-2311`). `craft.job` trägt die Wegkosten von Hin- und
  Rückweg (0,2 je Minute, `ai.rs:97`, `:2051-2052`; rund 40 min, also rund 8 Punkte);
  `craft.standby` hat keinen Weg. Gerechnet stehen etwa 52 gegen 50 Punkte, zu Schichtbeginn
  (`duty_urgency` 0,5, `needs.rs:215-225`) etwa 22 gegen 25. Das wäre ein Münzwurf je Zyklus.
- **Regel:** Ist `AgentView.job` `Assigned` **und** ist `craft.job` unter den Kandidaten mit
  positivem Score, nimmt `evaluate` alle Kandidaten mit dem Tag `craft.standby` heraus (eine
  Filterzeile neben der Ausnahme für `MayModify`, 6.4). Die Bedingung „`craft.job` ist
  Kandidat“ verhindert, dass ein Handwerker ohne Pflicht-Kandidat dasteht, wenn `craft.job`
  gerade nicht schätzbar ist (Weg, Vertrag, `max_ticks`, `ai.rs:1660-1662`). Dann bleibt die
  Bereitschaft, und der Ablauf (oben) holt den Auftrag zurück.
- Andere Kandidaten (Durst, Toilette) können `craft.job` weiter schlagen. Dann kommt der Auftrag
  einen Zyklus später dran; das ist gewollt. Zieht dabei nur der Handwerker einen Zufallswert,
  ändert sich die Folge keines anderen Agenten.
- **Zugang beim Bewerten.** Die Route in die Wohnung braucht `job_places` (1.9). `AgentView.job`
  ist ab `Assigned` gesetzt. Deshalb gilt die Freigabe schon bei `Assigned` und nicht erst bei
  `Underway` (Kritik 1 I1 schlug Letzteres vor): `estimate_step` prüft Route und `MayModify`
  gegen die Sicht, ohne Freigabe wäre `craft.job` nie Kandidat.

```rust
// ai.rs
pub struct JobView { pub object: ObjectId, pub place: PlaceId, pub places: Vec<PlaceId>,
                     pub assigned: bool }
// AgentView::job = craft::job_view(world, agent): Some bei Assigned/Underway
```

### 6.4 Der Auftrags-Task

**Beginn** (Kritik 1 B2, Kritik 2 B1). `apply_pick` → `start_candidate` mit `craft.job`. Danach
ruft `craft::on_task_started`, nach dem Muster von #52 [#52 E §5.7]:

```rust
pub(crate) fn on_task_started(world: &mut World, agent: AgentId, now: SimTime);
// Nur bei den Ergebnissen Started/Interacting, Travelling, Waiting, Queued,
// AwaitingPartners (DecisionOutcome, ai.rs:2564-2580) UND wenn der Agent
// danach einen CurrentTask mit task_id == "craft.job" hat:
//   Status Assigned { agent } → Underway { agent, since: now }; Ereignis Underway.
// Die Ausrüstung ist schon seit der Zuteilung da (6.5).
```

- **Warum die Bedingung.** `start_candidate` kann scheitern: `SlotTaken`, `Unreachable`, oder
  der Task bricht noch in `begin_task` ab. Dann hat `fail(begun = false)` bzw. `abort_task` den
  Task schon über `drop_task` verworfen (`execution.rs:1100-1117`, `:1547`); `on_task_dropped`
  lief also vor `on_task_started`. Fassung 1 setzte trotzdem `Underway`. Der Auftrag stand dann
  ohne Task auf `Underway`, `by_agent` blieb belegt, und der einzige Handwerker in `mini` bekam
  nie wieder einen Auftrag.
- **Nach einem gescheiterten Start** bleibt der Auftrag `Assigned`. `fail(begun = false)`
  bestraft nicht (nur `abort_task` setzt den Malus); der Handwerker wählt im Folgetick neu. Läuft
  es weiter schief, holt der Ablauf (6.3) den Auftrag zurück.
- **Invariante** (`maintenance_tick` Schritt 3, auf dem Raster): `Underway { a }` ⇒ `a` hat einen
  `CurrentTask` mit `task_id == "craft.job"`. Bei Verstoß `debug_assert!`, im Release zurück auf
  `Queued` (`Requeued { cause: Invariant }`). Test `underway_always_has_craft_job` (13.2), wie
  `in_progress_always_has_a_task` in #52 [#52 E §5.7].

**Schritte.**

1. `craft.prepare` in der Werkstatt (5–10 min).
2. Reise. Die Werkstatt liegt in der Außenwelt; die Reise führt über die Tram (15 min) zur
   Haltestelle, dann zu Fuß in die Wohnung. Das macht der bestehende Reiseweg
   (`Interact` reist selbst).
   - Die Wohnungstür ist offen, weil `job_places` vor `locked_places` gilt (1.9).
3. `Interact(tag: "repair", at: "$job")` am Objekt.
   - `check_contract` prüft `ObjectFlag("broken")`, `InventoryHasTag`, `MayModify`
     (`rights.commission == job.object`) und den Slot.
   - Den Slot eines kaputten Objekts belegt niemand: Jede Nutzung verlangt
     `NotObjectFlag("broken")` (Kritik 1 M2; Fassung 1 nannte „Bewohner kocht am Herd“, das kann
     nicht eintreten). Ein Konflikt entsteht nur, wenn eine Nutzung vor dem Ausfall noch läuft
     (an einem anderen Slot, im MVP nicht) oder ein zweiter Handwerker reserviert hat (eine
     Reservierung je Slot, Notiz 0009). Dann bricht er mit `SlotTaken` ab (7.3, `requeued`).
   - Beim Bett ist der Slot `sleep` nachts belegt, aber nur bei heilem Bett.
4. Abschluss der Reparatur (6.6), dann `craft.report` in der Werkstatt (5–10 min).

**Gerechnete Dauer** für den Heizkörper in Haus C:

| Abschnitt | Dauer |
|---|---|
| Vorbereiten | 5–10 min |
| Tram | 15 min |
| Fußweg | rund 5 min |
| Reparatur | 35–55 min |
| Rückweg | rund 20 min |
| Abschluss | 5–10 min |
| **Summe** | **85–115 min**, deutlich unter `max_duration` 4 h |

**Implizite Kandidaten.** Interaktionen mit `Condition::MayModify` überspringt die Kandidatensuche
(`ai.rs:1241-1251`, neben `moves_goods`):

```rust
// Reparaturen nur als Taskschritt (Issue #54): `MayModify` verlangt einen
// Auftrag, und `craft.job` hält Vorbereitung und Abschluss zusammen.
if interaction.conditions.iter().any(|c| matches!(c, Condition::MayModify)) {
    continue;
}
```

Ohne diese Regel könnte ein `Assigned`-Handwerker `repair.*` direkt wählen. Dann würde
`on_task_started` nie gerufen und der Status nie `Underway`. Der Population-Test zu impliziten
Kandidaten (`population/tests.rs:1221-1290`) bekommt dieselbe Ausnahme.

### 6.5 Ausrüstung: Werkzeug und Ersatzteil

Es sind echte Posten (#49) im Besitz des Handwerker-Haushalts, getragen (`ItemLocation::Carried`,
`CarrySlot::Bag`, `ItemStatus::Owned`; `goods.rs:82-89`, einen Status `Paid` gibt es nicht).
`HeldGoods::has_tag` verlangt `Owned` und den eigenen Haushalt (`goods.rs:952`); beides gilt.

- **Werkzeug.** Ein Stück `tools` (Tag `toolbox`, [#51 B 5c8e1db]) entsteht beim Bevölkern für
  jeden Handwerker. Es wird nicht verbraucht.
- **Ersatzteil.** `spare_parts` (Tags `spare_part`, `part_valve`) wird auf ein Stück aufgefüllt,
  idempotent über `craft::ensure_equipment(world, agent, now)`:
  - beim Bevölkern, zusammen mit dem Werkzeug;
  - **bei der Zuteilung** in `assign_jobs` (6.3), also **vor** der ersten Bewertung von
    `craft.job`.
  - Hält er schon ein Stück, etwa nach einem Abbruch, entsteht keins.
  - `ConsumeTag` verbraucht es bei der Reparatur (`ItemChange::Consume`).
- **Warum bei der Zuteilung und nicht bei `on_task_started`.** Die Schätzung prüft spätere
  Schritte gegen die erwartete Tasche: `estimate_step` ruft `goods::plan_effects` mit
  `est.actor(view)` und gibt `None` zurück, wenn der Plan scheitert (`ai.rs:1812-1826`). Ohne
  Ersatzteil in der Tasche wäre `craft.job` also nie Kandidat, und `on_task_started` liefe nie.
- **Kein Ablegen zu Hause.** Es gibt Schritte, die getragene, eigene Ware ablegen:
  `pantry.store` wirkt `StoreGoods("food")` (`interactions.ron:312-321`), #52 bringt
  `pantry.put_away` [#52 E §2.2, §5.7]. Beide nehmen nur Ware mit Tag `food`. Werkzeug und Teil
  tragen ihn nicht (Branch `goods.ron:47-61`), sie bleiben also in der Tasche. Fassung 1 nannte den
  Kühlschrank „ohne Warenbewegung“; das war falsch, der Schluss stimmt aber (Kritik 1 M3, Kritik 2
  K9). Ladeprüfung 8 (2.8) sichert ihn.
- **Herkunft.** Beides entsteht mit `ItemChange::Create { reason: CreateReason::Equipment }`.
  `Equipment` ist die neue Variante mit Hash-Kennung 5 (#51 belegt 1–3, #52 die 4).

Geldseite:

- Das Material ist im Festpreis enthalten (6.2), Zahler ist der Auftraggeber.
- Der Posten entsteht ohne Kauf. Die Bilanz bleibt erhalten: Das Geld geht vom Zahler an die
  Außenwelt (`CraftServices`), die Ware kommt aus dem Nichts (`Create`), wie bei `Restock`.
- `ItemConservation` zählt `Create` nach `CreateReason` und `Consume`. Die Erhaltung gilt also
  weiter: `Created(Equipment) = Consumed + Bestand`.

**Warum nicht der Kiosk oder der Großhandel** (Auftrag, #61 Q30):

- Q30 hält Werkzeug und Teile im Kiosk für 5.3 (Selbstreparatur) fest. Der Handwerker „bringt
  Teile als Rollenausstattung mit“.
- Ein Einkauf im Kiosk ließe den Handwerker in der Schicht in der Schlange stehen und den
  Kioskbestand für Mieter leeren. Er braucht außerdem Geld des Handwerker-Haushalts, das der
  Festpreis nicht zurückgibt.
- Ein Einkauf im Großhandel (`wholesale`) wäre eine zusätzliche Tramfahrt von 20 min je Auftrag.

Die Posten sind die engste Umsetzung von „Rollenausstattung“, die den Vertrag aus #49
(`InventoryHasTag`, `ConsumeTag`) unverändert lässt. Die verworfenen Alternativen stehen in O1
(durch #61 Q30 gesetzt, keine Frage an Peter mehr):

- (b) ein Feld `RoleDef.equipment` und eine Bedingung, die Rollenausstattung als Inventar zählt.
  Das ändert `HeldGoods::has_tag`.
- (c) Einkauf im Großhandel mit `BookingPurpose::Wholesale` [#51].

### 6.6 Abschluss der Reparatur

Im Abschlusszweig von `advance_interactions`, wenn `interaction.sets_condition()` und das Objekt
danach nicht mehr `broken` ist. Dazu aus `set_object_flag(.., "broken", false)` mit offenem
Defekt (3.4) und später aus 5.3 (Selbstreparatur), dann mit `agent = None`:

```rust
pub(crate) fn on_repaired(world: &mut World, agent: Option<AgentId>, object: ObjectId, now: SimTime);
```

1. **Auftrag finden** (Kritik 1 I3). Jeder aktive Auftrag zu `by_object[object]` wird hier
   beendet, in jedem Status:
   - `Underway { agent }` mit dem reparierenden Agenten: regulär, Schritte 2 und 4.
   - Sonst (`Queued`, `Assigned`, `Underway` eines anderen, oder `agent == None`): **ohne Kosten
     storniert** (`stale_cancelled += 1`, Ereignis `Cancelled { stale: true }`). Ein zugeteilter
     Handwerker wählt neu; ein laufender `craft.job` eines anderen bricht mit `OrderCancelled`
     ab, wie bei `cancel_order` (7.2). Fassung 1 fand nur `Underway { agent }`; ein wartender
     Auftrag blieb dann aktiv, und `repair.*` scheiterte beim Start immer wieder an
     `ObjectFlag("broken")` (`ContractFailed`, `execution.rs:864-879`).
2. **Buchung** (nur regulär).
   `post(ledger, log, now, Party::Account(payer), Party::OutsideWorld(CraftServices), price.total(), BookingPurpose::Repair { job, object })`.
   - **Reihenfolge** (Kritik 1 I5, O20 [Peter]; Empfehlung Variante b). #49 verlangt „Waren und
     Geld zuerst“ (`objects.rs:494-496`): Plan, Trockenprüfung, Buchung, erst dann Effekte. Die
     Reparatur bucht dagegen **nach** den Effekten. Das ist eine bewusste Ausnahme und steht in
     Notiz 0028: Zahler ist nicht der Handelnde (Eigentümer oder fremder Haushalt), und ein
     Scheitern soll die Reparatur nicht verhindern. Variante a (Buchung in
     `settle_goods_and_money` vorziehen) bräche die Reparatur mit `InsufficientFunds` ab; das
     bestraft `craft.job` und ließe den Auftrag in die Schleife aus 7.3 laufen.
   - Scheitert die Buchung, steigt `counters.unpaid`, Ereignis `Unpaid`. Bei einem
     **Eigentümerkonto** meldet `debug_assert` es: Die Deckung ist bei der Vergabe geprüft und
     über `committed` reserviert, fremde Abbuchungen gibt es dort in M2 nicht. Bei einer
     **Haushaltskasse** (`JobOrigin::Task`) ist es möglich, weil Einkäufe nach der Vergabe die
     Kasse legitim leeren; dann kein `debug_assert`. Die Reparatur gilt in beiden Fällen.
   - Eine abgelehnte Buchung bewegt nichts. Die Geldmenge bleibt erhalten.
3. **Defekt schließen.** `fixed_at = now`. Der Defekt wandert nach `closed`.
   - `counters.fixes[type] += 1`.
   - War er gemeldet: `reported_fixes[type] += 1`, `reaction_ticks[type] += now − reported_at`,
     `reaction_max_ticks[type] = max(.., now − reported_at)` (Kritik 1 I11).
   - `by_object` und `unreported` werden entfernt.
4. **Auftrag entfernen** (nur regulär). `active`, `by_agent` und `by_object` werden gelöscht. Es
   gilt `done += 1` und `cost_by_payer[payer] += total` (nur bei gelungener Buchung).
5. **Wecken.** `touch_object`; im Zeitplan folgt `settle_queues`, außerhalb ruft der Aufrufer es.
   Schlangen sehen das Objekt sofort wieder; ein `Wait` auf `ObjectFlag(broken, false)` sieht es
   bei seiner nächsten Abfrage (`next_poll`, Kritik 1 M2). #52 sieht `home_lacking` beim nächsten
   Aufbau des Kontexts leer [#52 E §7.4].
6. **Ereignis.** `MaintenanceEvents` bekommt `Repaired { condition }`.

Der Task läuft danach mit `craft.report` weiter. Die Freigabe der Wohnung endet mit Schritt 4.
Den Weg hinaus deckt die `HouseholdOnly`-Regel für `Move` (1.9).

**Abbruch und Reparaturende im selben Tick** (Kritik 1 M8). `advance_tasks` läuft vor
`advance_interactions` (`world.rs:156-163`). Läuft der `Wait` eines Auftraggebers mit Zeitlimit
genau in dem Tick ab, in dem die Reparatur endet, storniert `cancel_order` zuerst: Die Anfahrt
wird gebucht, der Handwerker bricht mit `OrderCancelled` ab, und die fertige Reparatur wird
verworfen (`cancel_interaction`). Das ist deterministisch und selten (nur `JobOrigin::Task`, also
nur Tests in M2). Es bleibt so und steht im Test `cancel_in_repair_end_tick` (13.2) fest.

### 6.7 Arbeitszeit und Grenzen

- **Zuteilung** nur in der Schicht und nur, wenn der Auftrag in die restliche Schicht passt
  (6.3). Ein Auftrag am Freitag um 15:00 wartet bis Montag 07:30.
- **Läuft ein Auftrag über das Schichtende** (Streuung, lange Reparatur), endet er regulär. Es
  gibt keinen Abbruch am Schichtende, weil `craft.job` als Pflicht-Task kein
  `must_leave_before` hat.
- **Wochenende und Nacht:** keine Zuteilung, kein Notdienst. Die Lücke beim Wasser trägt der
  Rückfall (8). Für `RepairTime` und #56 ist die Lücke aber groß: Der schlimmste Fall ohne
  Samstagsschicht liegt bei rund 90 h ab Meldung (9.2). O8 ([Peter]) empfiehlt deshalb eine
  Samstags-Halbschicht 07:30–12:30 als reinen Content (2.3); mit ihr liegt der schlimmste Fall bei
  rund 70 h.
- **Auftrag in einem Betrieb** (`bakery_radiator`, `kiosk_radiator`, `bakery_staff_faucet`): Der
  Handwerker gilt dort nicht als Kundschaft (7.3). Ladenschluss, Vorabbruch und das Halten des
  Personals aus #51 betreffen ihn also nicht; die Zuteilung braucht kein offenes Kundenfenster.
- **Ein Handwerker in mini.** Gerechnet für `maengel_7_tage`: Drei Aufträge in einer Woche
  dauern je unter 2 h, die Kapazität liegt bei 42,5 h. Auslastung ist in M2 kein Engpass. Die
  Erwartung „Wartezeit steigt“ testet 13.1 mit zwei Aufträgen zur selben Zeit.

---

## 7. `Order` und `CancelOrder`

### 7.1 Der Schritt `Order`

**Ausführung** (`execution.rs`, neuer Arm neben `Wait` bei `:1033`):

```rust
StepDef::Order { at, compensate } => {
    let Some(Binding::Object(object)) = frame.bindings.get(strip(at)) else {
        return abort(AbortReason::ContractFailed);     // bestehender Grund
    };
    // Ohne Haushaltskasse kein Zahler (Kritik 1 M10).
    let Some(payer) = household_account(world, agent) else {
        return abort(AbortReason::ContractFailed);
    };
    match craft::place_order(world, OrderRequest { object, payer,
            origin: JobOrigin::Task(agent), defect: defect_of(world, object) }, now) {
        Ok(_) => {
            register_compensation(frame, compensate);   // CancelOrder($object)
            complete_step(..);                          // im selben Tick weiter
        }
        Err(OrderError::AlreadyOrdered) => complete_step(..), // schon beauftragt: nur warten
        Err(OrderError::InsufficientFunds) => abort(AbortReason::InsufficientFunds),
        Err(_) => abort(AbortReason::ContractFailed),         // kein Betrieb, nicht kaputt
    }
}
```

- `Order` endet mit der Vergabe, ohne Dauer und ohne Reise. Der Auftraggeber muss nicht beim
  Betrieb sein, er „ruft an“.
- Die Kompensation ist danach registriert. Der folgende `Wait` bricht mit `TimeLimit` ab, und
  `abort_task` storniert.
- **Ohne Haushalt** (`household_account` liefert `None`): `ContractFailed`; in der Schätzung ist
  `Order` dann nicht anwendbar (Kritik 1 M10).
- **`AlreadyOrdered`** registriert keine Kompensation. Ein fremder Auftrag (Eigentümer) wird nie
  von einem Task storniert.
- **Abbruchgründe.** Es gibt keinen neuen außer `OrderCancelled`. Fehlendes Geld nutzt
  `InsufficientFunds` (#49), alles andere `ContractFailed` (`execution.rs:265-279`).

**Schätzung** (`ai.rs`, `estimate_step`):

```rust
StepDef::Order { at, .. } => {
    let q = craft::quote(world, district, type_of(at), est.clock)?;  // None → nicht anwendbar
    est.price += q.price.total();
    est.order_ready = Some(q.start + labor_ticks + overhead_ticks / 2);
}
// Wait-Arm (:1885): bei ObjectFlag(at, "broken", false) und gesetztem
// est.order_ready: est.clock = est.clock.max(order_ready).min(est.clock + timeout)
// statt est.clock += timeout.
```

Das ist die Vorgabe des Projektplans: „Schätzung für Order = gemeldete Wartezeit“. Ohne den
Sonderfall bewertete die KI jeden Task mit `Order` immer mit dem vollen `timeout` von 72 h.

**Anwendbarkeit** (`applicable`, Karte §6):

- `Order` ist anwendbar, wenn der Agent einen Haushalt hat, es den Betrieb gibt, das Objekt
  kaputt ist und die Haushaltskasse `est.price` deckt.
- **Wie der Test an ein Objekt-Binding kommt** (Kritik 2 W4). `BindingSource` kennt nur `Home`
  und `BestPlaceOfType` (`city_content/src/tasks.rs:32-38`); ein Objekt-Binding entsteht nur über
  `Interact(bind)`/`Queue(bind)` oder als Eingabe über `SubTask(pass)`. Jede Nutzung eines
  kaputten Objekts ist aber gesperrt (`NotObjectFlag`). Der Test-Task bindet deshalb das Objekt,
  solange es heil ist, und wartet auf den Ausfall (13.3). Die Schätzung dieses Tasks prüft der
  Test `order_estimate_uses_quote_not_timeout` über den `Wait`-Arm mit `order_ready`.
- Die Deckung prüft die bestehende Preisprüfung, die `est.price` gegen `balance` vergleicht
  (#49).

### 7.2 Die Kompensation `CancelOrder`

```rust
// abort_task (execution.rs:1509-1553), neuer Arm neben ReturnGoods:
CompensationKind::CancelOrder => {
    if let Some(Binding::Object(object)) = comp.target_binding(frame) {
        craft::cancel_order(world, agent, object, now);
    }
}
```

```rust
pub enum CancelOutcome { NotFound, Cancelled { call_out: Option<Money> } }

/// Storniert den Auftrag, den `by` für `object` vergeben hat (JobOrigin::Task(by)).
pub fn cancel_order(world: &mut World, by: AgentId, object: ObjectId, now: SimTime) -> CancelOutcome;
```

**Je nach Status:**

| Status | Geld | Handwerker | Defekt |
|---|---|---|---|
| `Queued` | keine Kosten | – | `job = None`; `report` und `deadline` bleiben |
| `Assigned` | keine Kosten (noch nicht losgefahren) | `by_agent` frei; ist `craft.job` noch nicht begonnen, wählt er neu | wie oben |
| `Underway` | Anfahrt `call_out` von Zahler → `CraftServices`, `BookingPurpose::CallOut { job }`; `call_outs += 1` | sein `craft.job` bricht ab mit `AbortReason::OrderCancelled` (nicht bestrafend) | wie oben |

- **Scheitert die Buchung der Anfahrt** (Kasse leer, Kritik 1 I5): Der Storno gilt trotzdem,
  ohne Geldbewegung; `call_out_unpaid += 1`, Ereignis `Unpaid { call_out: true }`. Kein
  `debug_assert`, denn Haushaltskassen dürfen leer werden (O20).
- **Danach** entfernt `cancel_order` den Auftrag (`cancelled += 1`), und `MaintenanceEvents`
  bekommt `Cancelled { call_out }`.
- **Abbruch des Handwerkers.** Sein Task wird über den bestehenden Weg
  `abort_task(world, id, entity, &task, AbortReason::OrderCancelled)` (`execution.rs:1509`)
  beendet. Den Auftrag entfernt `cancel_order` vorher. Seine eigene Kompensation ist keine.
  Steht er in der Wohnung, bringt ihn die Regel aus 1.9 hinaus. Das unbenutzte Ersatzteil bleibt
  in seiner Tasche für den nächsten Auftrag (6.5).
- **„Der Mangel bleibt offen, und die Reaktionsfrist läuft weiter“** (Akzeptanzpunkt):
  - Der Defekt behält `report` und `deadline`.
  - Liegt `deadline` in der Vergangenheit, vergibt die Eigentümer-Regel beim nächsten Rastertick
    selbst einen Auftrag (5.2). Das ist gewollt: Die Frist des Eigentümers läuft seit der Meldung,
    unabhängig vom Storno des Mieters.
  - Bei „nie“ bleibt der Defekt ohne Auftrag.
- **Anfahrt nur bei `Underway`.** „Losgefahren“ ist im Modell `Underway`, also nach dem Beginn
  von `craft.job` mit `craft.prepare`. Strenger wäre „nach `craft.prepare`“. Das brauchte einen
  Haken am Schrittwechsel; der Unterschied sind 5–10 min (O12).
- **Doppelter Abbruch.** Wird der Handwerker-Task abgebrochen, während `cancel_order` läuft, ist
  der Auftrag schon entfernt. `on_task_dropped` findet ihn nicht und tut nichts.

**Wieder vergeben.** Nach einem Storno kann derselbe Agent oder die Eigentümer-Regel neu
vergeben. Das ergibt einen neuen `JobId`, eine neue Wartezeit und einen neuen Preis.

### 7.3 Abbruch des Handwerker-Tasks und Abmeldung

```rust
/// Aus `drop_task` (execution.rs:1310), dem gemeinsamen Ausgang (#52-Haken
/// `on_task_dropped` [#52 E §5.7]).
pub(crate) fn on_task_dropped(world: &mut World, agent: AgentId, task: &CurrentTask, now: SimTime);
/// Aus `abort_task` (execution.rs:1509), vor `drop_task`: merkt den Grund
/// für die Zähler (drop_task kennt ihn nicht).
pub(crate) fn note_abort(world: &mut World, agent: AgentId, task: &CurrentTask, reason: AbortReason);
```

- Bei `craft.job` und einem Auftrag `Underway { agent }` geht der Auftrag zurück auf `Queued`
  (`requeued += 1`, bei `Unreachable` auch `requeued_unreachable += 1`, Ereignis `Requeued {
  cause: TaskAborted }`), `attempts += 1`, und `by_agent` wird frei.
  - Gründe sind z. B. `SlotTaken`, `Unreachable`, `TimeLimit`, `ReservationExpired` oder
    `Interrupted`. `ObjectBroken` ist nicht möglich, das Objekt ist ja schon kaputt.
    `ContractFailed` am Objekt heißt fast immer „schon heil“; das räumt `on_repaired` (6.6).
  - Der Auftrag behält seinen `JobId`, ist also wieder vorne in der FIFO.
  - **Kein sofortiger Neuversuch bei bestrafenden Gründen** (Kritik 1 I2, M9). `abort_task` setzt
    den Malus auf `craft.job` (2 h). `assign_jobs` überspringt Handwerker mit diesem Malus (6.3).
    Bei einem Handwerker wartet der Auftrag also zwei Stunden; eine `Unreachable`-Schleife läuft
    höchstens alle zwei Stunden. Nicht bestrafende Gründe (`Interrupted`, `ShopClosing`) geben ihn
    sofort wieder frei; dort liegt der Grund außerhalb des Auftrags.
  - **Aufgeben.** Erreicht `attempts` den Wert `max_attempts` (3), entfernt der Betrieb den
    Auftrag ohne Kosten (`gave_up += 1`, Ereignis `GaveUp`). Der Defekt behält Meldung und Frist,
    bekommt aber `retry_at = 04:00 am Folgetag`; dann vergibt die Eigentümer-Regel neu. Bei
    `JobOrigin::Task` findet die spätere Kompensation `CancelOrder` nichts (`NotFound`).
  - Ein `fail(begun = false)` vor `Underway` bestraft nicht und ändert den Auftrag nicht (6.4).
    Wiederholt sich das, läuft die Zuteilung über die Zeitgrenze ab, und die zählt als Versuch
    (6.3). Auch dieser Fall endet also nach `max_attempts` bei `GaveUp`.
- Ist die Reparatur schon fertig (`on_repaired` lief), gibt es keinen Auftrag mehr. Der Abbruch
  in `craft.report` tut nichts.
- Nach `OrderCancelled` hat `cancel_order` den Auftrag schon entfernt, bevor es den Task abbricht.
  Der Haken findet nichts.

**Ladenschluss und Personal halten** (Kritik 1 I7, Kritik 2 W2; [#51 B 3d663b2, e02c821]).
#51 entscheidet über zwei Prädikate, wer im Laden Kundschaft ist:

- `closed_for_customer(world, entity, here, now)` (Branch `business.rs:1633-1643`): genutzt vom
  Vorabbruch in `run_steps` (Branch `execution.rs:924-940`) und von `must_leave` (`shop.leave`,
  `unit_exits`).
- `unit_customers(world, spec)` (Branch `business.rs:1736-1748`): genutzt von `close_shop` und
  vom Halten des Personals (`hold_staff`, e02c821).

Beide nehmen heute nur Personal und Spieler aus. Ein Handwerker an `bakery_radiator`
(`mini.ron:885`), `kiosk_radiator` (`:950`) oder `bakery_staff_faucet` (`:916`) würde beim
Ladenschluss mit `ShopClosing` abgebrochen und über `shop.leave` hinausgeführt; nach Schluss liefe
jeder neue Versuch in den Vorabbruch. Solange er drin ist, hielte er außerdem das Personal über das
Schichtende (bis `hold_minutes`). #54 hängt an beide Prädikate dieselbe Ausnahme an:

```rust
// business.rs [#51], in closed_for_customer und im Filter von unit_customers:
&& !crate::craft::has_commission_in(world, agent, &unit_places)
// craft.rs: Auftrag Assigned oder Underway des Agenten, dessen Ort in dieser
// Betriebseinheit liegt.
pub(crate) fn has_commission_in(world: &World, agent: AgentId, places: &[PlaceId]) -> bool;
```

Damit gilt die Ausnahme an allen vier Stellen. `craft.job` bricht nicht ab, das Personal geht
pünktlich, und die Zuteilung braucht kein offenes Fenster. Der Handwerker kommt über
`job_places` hinein (vor Kundenfenster und `StaffOnly`, 1.9) und nach der Reparatur über den
Verkaufsraum hinaus (`CustomerHours::admits` mit `Move` von innen, #51 W7). Test
`repair_in_shop_survives_closing` (13.2).

**Abmeldung** (`on_agent_removed(world, agent, now)`, Kritik 1 I4). `despawn_agent` ruft weder
`drop_task` noch `abort_task` (`world.rs:303-363`). Der Haken läuft deshalb direkt in
`despawn_agent`, **vor** dem Austragen aus `Households` und vor `close_household_account`
(`world.rs:335-351`), damit eine Anfahrt noch abgebucht werden kann:

- **Als Handwerker:** Ein `Assigned`- oder `Underway`-Auftrag geht zurück auf `Queued` (ohne
  Malus, ohne `attempts`), und der Agent verlässt `CraftCatalog.staff`.
- **Als Auftraggeber:** Jeder Auftrag mit `JobOrigin::Task(agent)` wird nach der Tabelle in 7.2
  storniert (Anfahrt ab `Underway`). Nur dieser Agent hätte ihn stornieren können; ohne den
  Haken bliebe ein Auftrag mit totem Zahler zurück, dessen Buchung beim Abschluss scheitert.
- **Allgemein:** Ein Auftrag, dessen Zahlerkonto nicht mehr existiert, wird ohne Kosten storniert
  (`stale_cancelled`). Das prüft `on_repaired` vor der Buchung und die Zuteilung.

**Spieler.** Der Spieler ist nie Handwerker. Die Rolle wird nur an NPC vergeben.

### 7.4 Zustandsautomat des Defekts

```
            register_failure                  file_report             deadline ≤ now, retry_at ≤ now
   (ok) ─────────────────────▶ Unreported ───────────────▶ Reported ─────────────────────────────▶ Ordered (job)
                                    │                      ▲   │ (nie: bleibt)                        │   │
                                    │ (Order eines Agenten │   └── retry_at: Geld, kein Betrieb, ◀─────┘   │ cancel_order,
                                    │  vor der Meldung)    │       aufgegeben (7.3)                        │ Auftraggeber zieht weg
                                    ▼                      └───────────────────────────────────────────────┘ → Reported
                                  Ordered ──── on_repaired (Handwerker; oder „anders heil“, 6.6) ──▶ Fixed (closed, 14 Tage)
```

- Ein Defekt kann auch ohne Meldung einen Auftrag haben, über `Order` eines Agenten, etwa des
  Spielers in 5.5. Die Behebung schließt ihn dann ohne `reaction_ticks`.
- Wird das Objekt anders heil (`set_object_flag`, später 5.3), schließt `on_repaired(None, ..)`
  den Defekt und storniert einen Auftrag ohne Kosten (6.6). Erst damit gilt:
- **Unmöglich ist:** ein offener Defekt an einem heilen Objekt, ein aktiver Auftrag an einem
  heilen Objekt (nach dem nächsten Rastertick), zwei Aufträge an einem Defekt, zwei offene Defekte
  an einem Objekt, `Underway` ohne `craft.job`. `debug_assert` in `register_failure`,
  `place_order`, `on_repaired` und `maintenance_tick` prüft das.

---

## 8. Rückfallregeln bis zur Reparatur

Der Rückfall wirkt **ab dem Ausfall**, nicht ab der Meldung. Er braucht weder Meldung noch Auftrag
und liest nur das Flag `broken`.

### 8.1 Bett, Toilette, Dusche: Notunterkunft [#52]

- `home_lacking(world, hh)` [#52 E §7.1] liefert nur Tags aus `ShelterNeeds`, also der
  Vereinigung der `HomeNeed`s aus den `HomelessOrLacking`-Regeln, die die Wohnung nicht erfüllt.
  Es liefert nicht alle `apartment_required_tags` (Fassung 1 war hier falsch, Kritik 1 I9,
  Kritik 2 W3).
- „Funktionierend“ heißt `!is_broken(state)` [#52 E §7.1].
- `HomelessOrLacking` öffnet den Schlafsaal (`stay: sleep_place` je Mitglied, `pass: toilet,
  shower`) und das Notbad (`stay: toilet, shower`) [#52 E §2.4, §7.2]. Die Dusche zählt über den
  Tag `shower`, nicht `washing`: `washing` trägt auch der Wasserhahn (`objects.ron:66`).
- In #54 fallen Toilette und Dusche nie aus (2.1). Der Weg ist für sie aber gebaut und getestet
  (#52).
- **Bett.** In einer Wohnung mit zwei Betten (`b_flat_5`) bleibt `sleep_place` erfüllt, solange
  eines heil ist.
  - Die Regel aus #52 rechnet `per_member`: Zwei Bewohner brauchen zwei Schlafplätze [#52 E
    §7.1].
  - Das fehlende Bett schickt **einen** Bewohner in den Schlafsaal. Wen, entscheidet die
    Aktionswahl: Wer zuerst müde wird und das Bett besetzt findet.
- **Kein Zwang.** #52 öffnet die Notunterkunft, es schickt niemanden hin. Ein Bewohner mit
  kaputtem Bett kann auch auf dem Sofa schlafen, falls der Content das anbietet (heute nicht:
  `sofa` hat kein `sleep_place`).
  - Gerechnet sinkt `energy` ohne Schlafplatz im Lauf eines Tages unter 10. `CriticalNeeds`
    hängt also am Weg in den Schlafsaal. Den misst Commit 8 in `maengel_7_tage` (R1).

### 8.2 Wasserhahn: Wasser in der Notunterkunft (neu, Content auf #52)

**Befund** (Vorbemerkungen):

- Ohne Wasserhahn gibt es zu Hause kein Wasser.
- Durst verfällt mit 10/h. Gerechnet fällt `thirst` von 60 in 5 h unter 10.
- Der Handwerker kommt bei einem Ausfall am Freitagabend erst Montag.
- Arbeitslose und Rentner, die den Tag zu Hause verbringen, haben keine andere Quelle außer
  gekaufter Ware, also Snack, Frühstück oder Bäckerei.
- Ob sie dafür Geld und Öffnungszeit haben, ist nicht sicher. Sonntags ist der Kiosk zu
  (`opening_hours`).

**Regel.** `water` ist schon ein `apartment_required_tag` (`validation.ron`), es fehlt also
nichts im Mechanismus. `home_lacking` meldet `water`, sobald der einzige `faucet` der Wohnung
kaputt ist. Es fehlt nur der Ort, der Wasser anbietet:

```ron
// mini.ron, Notunterkunft (Regeln aus #52 E §2.4, §7.2), angehängt:
// shelter_bath: stay [toilet, shower]  → [toilet, shower, water]
// shelter_dorm: pass [toilet, shower]  → [toilet, shower, water]
shelter_bath: access: HomelessOrLacking(stay: [ HomeNeed(tag: "toilet"), HomeNeed(tag: "shower"),
                                               HomeNeed(tag: "water") ], pass: []),
shelter_dorm: access: HomelessOrLacking(stay: [ HomeNeed(tag: "sleep_place", per_member: true) ],
                                        pass: [ HomeNeed(tag: "toilet"), HomeNeed(tag: "shower"),
                                                HomeNeed(tag: "water") ]),
```

- `shelter_faucet` steht im Notbad (`shelter_bath`) und bietet `faucet.drink` an.
- Der Bewohner ohne Wasser darf hinein und trinkt dort. Die Notunterkunft ist ihm über die
  Gemeinde-Einheit bekannt (Vorbemerkungen).
- **Wegezeit.** Ackerstraße 8 ist dieselbe Straße wie Haus A, es sind wenige Minuten. Das reicht
  bei `faucet.drink` +55 für 5 h.
- **Abhängigkeit:** Die Regel braucht `HomeNeed` [#52 E §1.1]. `water` als Tag ist kein neuer
  Enum-Wert, also Content allein.
- **Abgrenzung zu #52:** #52 setzt die Regeln für `sleep_place`, `toilet` und `shower`. #54 hängt
  `water` an. Wer 8.2 aus Fassung 1 wörtlich umgesetzt hätte, hätte `shower` durch `washing`
  ersetzt; dann öffnete eine kaputte Dusche das Notbad nicht mehr, und #52 Fall 1 bräche.
- **Prüfung** mit #52 §7.1: `water` steht in `apartment_required_tags` (`validation.ron:15`),
  also gilt „kein funktionierendes Objekt mit dem Tag“. Bei kaputtem Hahn ist
  `home_lacking == {water}` (Test `broken_faucet_lacks_only_water`, 13.2): Notbad offen für
  `Move` und `Activity`, Schlafsaal nur für `Move`. Das ist ein Content-Commit (Commit 7) mit eigener Messung.

Ohne diese Regel ist `CriticalNeeds` bei einem Wasserhahn-Ausfall am Wochenende nicht zu halten,
egal wie kurz die Reaktionszeit ist (O5, [Peter]).

### 8.3 Herd: gekauftes Essen

- Mit kaputtem Herd sind `stove.cook` und alle Kochtasks nicht anwendbar (`NotObjectFlag`).
- Hunger deckt dann der bestehende Weg: Brot kaufen (`shop.buy_bread`), Frühstück in der Bäckerei,
  Snack im Kiosk, Kühlschrank (#86).
- `home_lacking` meldet `cooking` **nicht**: Es liefert nur Tags aus `ShelterNeeds`, und keine
  Regel nennt `cooking` [#52 E §7.1, §7.2]. Ein kaputter Herd gibt also keinen Zutritt zur
  Notunterkunft; die bietet auch kein Kochen an.
- **Risiko:** Die Haushaltsaufgabe „Einkaufen“ aus #52 kauft weiter Zutaten, die ohne Herd
  liegen bleiben. Das ist kein Fehler: Sie verderben nicht in M2 (2.4 Verderb fehlt). Es ist aber
  sichtbar in den Bestandskennzahlen (R5).

### 8.4 Heizung: kalter Raum

- `heating_target` liefert `None` (`climate.rs:162-170`). Der Raum kühlt gegen die Außenkurve,
  bei Haus C mit `heat_loss` 0,08 schnell.
- Wirkung in M2: nur `comfort` über die Kältestufen (`balance.ron`, `climate`: kalt unter 16 °C,
  kühl unter 18 °C).
- `comfort` steht nicht in `CriticalNeeds`. Kein Rückfall nötig.
- `home_lacking` meldet `heating` **nicht**, weil keine Regel es nennt [#52 E §7.1]. Also kein
  Zutritt zur Notunterkunft aus diesem Grund. Das ist gewollt: Für Kälte
  ist #56 und #57 zuständig (Zufriedenheit, Gesundheit im Winter).
- **Grenze zu #56:** #54 liefert `Defects` mit `reported_at`/`fixed_at` und das Klima. #56 rechnet
  daraus Zufriedenheit und Minderung ab dem dritten Tag nach der Meldung.

### 8.5 Was #54 an #52 ändert

| Teil von #52 | Änderung durch #54 |
|---|---|
| `home_lacking`, `is_broken` | keine; #54 liest sie nur |
| `HomelessOrLacking`-Regeln in `mini.ron` | `water` in `shelter_bath.stay` und `shelter_dorm.pass`, neben `toilet` und `shower` (8.2) |
| `ShelterNeeds` (abgeleitet) | bekommt dadurch `water`; kein Code |
| `on_task_started`, `on_task_dropped` in `apply_pick`/`drop_task` [#52 E §5.7] | je ein zusätzlicher Aufruf (`craft::…`), mit derselben Ergebnisbedingung wie #52 (6.4) |
| `on_agent_removed` in `despawn_agent` [#52 E §5.7] | ein zusätzlicher Aufruf, **vor** dem Austragen aus `Households` (7.3) |
| Szenario „Ohne Geld“ | keine; `a_flat_4` und `c_flat_2` bleiben unberührt (2.5) |
| Haushaltsaufgaben | keine; das zweite unbeschäftigte Mitglied von `a_flat_5` bleibt |

---

## 9. Kennzahlen und Erwartung

### 9.1 Report (`city_headless/src/lib.rs`)

```rust
#[derive(Clone, Debug, Default, Serialize)]
pub struct MaintenanceMetrics {
    /// Je Objekttyp, kumuliert bis Tagesende.
    pub failures: BTreeMap<String, u64>,
    pub reports: BTreeMap<String, u64>,
    pub fixes: BTreeMap<String, u64>,
    /// Mittlere und größte Reaktionszeit Meldung → Behebung, Minuten, je Typ.
    /// Mittel = reaction_ticks / reported_fixes (nicht / fixes: Behebungen
    /// ohne Meldung haben keine Reaktionszeit, Kritik 1 I11); Maximum aus dem
    /// gehashten Zähler reaction_max_ticks.
    pub reaction_mean_minutes: BTreeMap<String, u32>,
    pub reaction_max_minutes: BTreeMap<String, u32>,
    /// Stand am Tagesende.
    pub open_defects: u32,
    pub unreported_defects: u32,
    /// Ältester offener gemeldeter Mangel, Minuten (für #60 „älter als drei Tage“).
    pub oldest_open_minutes: Option<u32>,
    pub open_jobs: u32,
    /// Aufträge: vergeben, erledigt, storniert, mit Anfahrt, zurück in die Schlange.
    pub jobs_ordered: u64,
    pub jobs_done: u64,
    pub jobs_cancelled: u64,
    pub call_outs: u64,
    pub requeued: u64,
    pub requeued_unreachable: u64,
    pub assign_expired: u64,
    pub gave_up: u64,
    pub stale_cancelled: u64,
    pub unpaid: u64,
    pub call_out_unpaid: u64,
    pub deferred_for_funds: u64,
    /// Mittlere gemeldete Wartezeit, Minuten.
    pub quoted_wait_mean_minutes: u32,
    /// Auslastung des Handwerkers: Minuten in `craft.job` / (in `craft.job`
    /// + in `craft.standby`), aus TaskEvents des Tages, Promille.
    pub craftsman_utilization_permille: u32,
    /// Kosten je Zahler, kumuliert (Cent).
    pub cost_by_payer: BTreeMap<String, i64>,
    /// Objekte mit Objekt-RNG unter ihrer Ausfallschwelle am Tagesende, je
    /// Typ (für #58; ersetzt die Zustandsstufen aus Fassung 1, K3).
    pub below_threshold: BTreeMap<String, u32>,
    /// Verstöße gegen `RepairTime`, wenn das Szenario sie verlangt (9.2).
    pub repair_time_violations: u32,
}
```

- `DayMetrics` bekommt das Feld `maintenance`, `MoneyMetrics` die Kontostände der Eigentümer
  (`owners: BTreeMap<String, i64>`).
- Die Geldbilanz zeigt `handwerk` als Außenwelt-Kategorie.
- **Quellen:** die gehashten Zähler (`DefectCounters`, `CraftCounters`) und der Zustand
  (`Defects`, `CraftJobs`, `ObjectState`). Nur die Auslastung liest `TaskEvents`, wie die übrigen
  Task-Kennzahlen (#47).
- **CSV:** Spalten werden angehängt (`failures_total`, `open_defects`, `jobs_done`,
  `oldest_open_minutes`). Der Abgleich mit dem bestehenden Snapshot-Test bekommt die neuen
  Spalten.

### 9.2 `Expectation::RepairTime`

```rust
pub enum Expectation {
    // … bestehende, [#51] ClosingTime …
    /// Jeder gemeldete Mangel ist innerhalb von `max_hours` nach der Meldung
    /// behoben, und am Laufende ist kein gemeldeter Mangel älter (Issue #54).
    RepairTime { max_hours: u32 },
}
```

- **Prüfung** in `city_headless`, **laufend je Tag**, nicht nur am Laufende (Kritik 1 I11).
  `closed` verliert Einträge nach 14 Tagen (1.4); im 56-Tage-Lauf (#58) fielen Verstöße sonst still
  heraus. Deshalb:
  - Am Ende jedes Tages prüft der Report jeden Defekt in `closed` mit `fixed_at` an diesem Tag:
    `fixed_at − reported_at ≤ max_hours`. Er liegt sicher noch in `closed` (14 Tage > 1 Tag).
  - Am Laufende zusätzlich jeden offenen gemeldeten Defekt: `end − reported_at ≤ max_hours`.
  - Verstöße sammelt der Report (`repair_time_violations`, 9.1); sie sind Auswertung, nicht
    Simulationszustand, und brauchen keinen Hash-Term.
  - Defekte ohne Meldung zählen nicht. Das ist der Fall der Startwohnung des Spielers.
- **Meldung bei Verletzung:** Objekt, Typ, Eigentümer, Meldezeit und Status des Auftrags.
- **Zeit ab Meldung, nicht ab Ausfall.** Die Meldezeit hängt am Tagesrhythmus der Bewohner. Die
  Erwartung prüft die Kette Eigentümer → Betrieb → Handwerker.

**Schlimmster Fall über das Wochenende** (Kritik 2 W8, gerechnet). Annahmen: Schicht 07:30–16:00
ohne Streuung; Zuteilung nur, wenn Arbeitszeit plus Aufschlag noch in die Schicht passen
(Wasserhahn 30 + 60 min, späteste Zuteilung 14:30); behoben rund 1 h 45 min nach Schichtbeginn
(Ende der laufenden Bereitschaft, Vorbereiten, Tram, Reparatur), also gegen 09:15.

| Politik | ungünstigste Meldung | Frist | Zuteilung | behoben | ab Meldung |
|---|---|---|---|---|---|
| gewissenhaft (2 h) | Fr 12:31 | Fr 14:35 | Mo 07:30 | Mo ~09:15 | **~69 h** |
| normal (8 h) | Fr 06:31 | Fr 14:35 | Mo 07:30 | Mo ~09:15 | **~75 h** |
| sparsam (24 h) | Do 14:31 | Fr 14:35 | Mo 07:30 | Mo ~09:15 | **~91 h** |
| sparsam, mit Samstags-Halbschicht 07:30–12:30 (O8) | Fr 11:01 | Sa 11:05 (nach 11:00) | Mo 07:30 | Mo ~09:15 | **~70 h** |
| normal, mit Samstags-Halbschicht | Sa 03:01 | Sa 11:05 | Mo 07:30 | Mo ~09:15 | **~54 h** |

- Ohne Samstagsschicht verletzen „normal“ und „sparsam“ `RepairTime(72)` allein durch das
  Wochenende. #56 mindert ab dem dritten Tag nach der Meldung; der Abzug entstünde dann auch bei
  gewissenhaften Eigentümern fast nur durch die Lücke.
- Mit Samstags-Halbschicht liegt der schlimmste Fall unter 72 h. Das ist die Empfehlung in O8
  ([Peter]). Die Alternative ist ein Notdienst nur für die dringenden Typen (`radiator`,
  `faucet`); er braucht Code (Zuteilung außerhalb der Schicht, Wecken zu Hause) und ist größer.
- **Geprüft** wird der Fall im Wochenendtest (13.1 Nr. 6): Ausfall Freitag, `RepairTime` und
  `CriticalNeeds`, nicht nur `CriticalNeeds`.

**Szenario-Erwartungen** (gerechnet, nicht gemessen):

| Szenario | Erwartung | gerechnete Lage |
|---|---|---|
| `heizung_reparatur` | `RepairTime(24)` | Meldung früh, Frist 2 h, Zuteilung ab 07:30, Reparatur bis etwa 10:00 |
| `maengel_7_tage` | `RepairTime(72)` | Haus B 8 h Frist, Haus C 24 h Frist, Ausfälle ab Montag 00:00, Werktage |
| `maengel_14_tage` | `RepairTime(72)` | Ausfälle aus Würfen, auch vor Wochenenden; ohne Samstagsschicht auf einem Teil der Seeds rot erwartet (dann O8 entscheiden, nicht die Grenze lockern) |
| `mini_7_tage` | unverändert, keine `RepairTime` | keine Ausfälle (2.1) |

---

## 10. Hash, Ereignissprung, Determinismus, Speicherstand

### 10.1 `state_hash`

**Objekte** (Schleife `world.rs:978-987`, unverändert in der Reihenfolge). `ObjectState::hash_into`
schreibt:

1. `condition_milli` (statt `condition`, an derselben Stelle);
2. `values` (darin `broken`);
3. `occupied_slots`;
4. `wear_rng` (neu: 0, oder 1 und `word_pos`).

**Neue Ressourcen** nach den Termen aus #52 [#52 E §11.1], in dieser Reihenfolge:

```rust
// world.rs, state_hash, nach #52 (HouseholdChores, BenefitStats [#52 E §11.1])
world.resource::<Defects>().hash_into(&mut h);
world.resource::<CraftJobs>().hash_into(&mut h);
```

- **`Defects::hash_into`.**
  - `next_id`;
  - `open.len()`, dann je Defekt alle Felder in Deklarationsreihenfolge;
  - `closed.len()` und dasselbe;
  - `counters`.
  - Für jede `BTreeMap` werden Länge und Einträge in Schlüsselreihenfolge geschrieben.
  - `Option` mit 0 bzw. 1 + Wert, `String` mit Länge und Bytes, `FailureOrigin` mit seiner
    festen Kennung.
- **`CraftJobs::hash_into`.**
  - `next_id`;
  - `active` mit allen Feldern (`JobStatus` mit Kennung 0–2 plus Feldern, `JobOrigin` mit
    Kennung 0/1 plus `AgentId`, `attempts`);
  - `counters`.
- **Nicht gehasht** sind die abgeleiteten Indizes und Kataloge:
  - `Defects::by_object` und `unreported`, `CraftJobs::by_agent` und `by_object`;
  - `WearCatalog`, `WearSlots`, `UnitIndex`, `OwnerDirectory`, `OwnerPolicies`, `CraftCatalog`
    (darin `staff`, das sich beim Wegzug ändert; Kritik 1 M7).
  - Ebenso der Puffer `MaintenanceEvents`.
  - Die Indizes sind Funktionen des gehashten Zustands. Ein Test prüft, dass sie nach jedem
    Schritt neu gebaut gleich sind (13.2, `indexes_match_rebuild`).
- **Auch gehasht über bestehende Terme:**
  - Ausrüstung über `Items` (#49).
  - Buchungen über `Ledger` (Karte §9).
  - `AgentRng` des Handwerkers über `word_pos` (Qualitätszug).
  - Der Abbruchmalus auf `craft.job`, den `assign_jobs` liest (6.3), über `TaskPenalties`
    (`world.rs:894`, `:953`).
  - Der lebende Tagesplan, den Ablauf und Zuteilung lesen, über die Tagespläne [#51 B e02c821
    hasht `held` und `extension_minutes`].
  - Tasks des Handwerkers mit `CompensationKind::CancelOrder` über
    `RegisteredCompensation::hash_into` (`as_str`).

**Akzeptanzpunkt „Hash enthält Zustand, broken, Objekt-RNG, Meldungen, Aufträge“.** Je Bestandteil
gibt es einen Test, der genau diesen Teil ändert und einen anderen Hash erwartet (13.1, Nr. 8).

**Formatwechsel.** `condition` als `u8` (100) wird `condition_milli` als `u32` (100 000). Dazu
kommt der RNG-Term. Der Hash jedes Laufs ändert sich also einmal in Commit 2, ohne
Verhaltensänderung. Die CSV bleibt Byte für Byte gleich (14, Commit 2).

### 10.2 Ereignissprung

`next_event_tick` (`world.rs:776-788`) bekommt **keinen** neuen Term. Voraussetzung ist die
Rasterwache in `maintenance_tick` (3.2): Im vollen Lauf läuft `Periodic` in jedem Tick, und nur
mit der Wache tut `maintenance_tick` in genau den Ticks etwas, die auch der Sprung besucht
(`next_event_tick` faltet gegen den nächsten periodischen Tick, `world.rs:776-788`;
`NEEDS_PERIOD` steht in `PERIODIC_TICKS`, `scheduler.rs:157-160`). Begründung je Zeitpunkt:

| Zeitpunkt | liegt auf | warum der Sprung ihn trifft |
|---|---|---|
| Tagesverschleiß (04:00 + 5 min · k) | 5-Minuten-Raster | Das Raster ist immer periodisch (`NEEDS_PERIOD`), `next_periodic_tick` faltet es ein |
| Frist der Eigentümer-Regel | Raster (aufgerundet, 4.2) | wie oben |
| `retry_at` (04:00 Folgetag) | Raster | wie oben |
| Zuteilung, Ablauf von `Assigned`, Invariante | in `maintenance_tick` hinter der Rasterwache | wie oben; „in der Schicht“ und „Malus aktiv“ werden nur dort geprüft, also auch bei Blockbeginn und Malus-Ende zwischen zwei Rastertakten gleich |
| Ausfallwurf je Nutzung | Ende einer Interaktion | `interaction_end` ist schon ein Term |
| Meldung | Aktionswahl | Weckzeit oder Entscheidungstick, schon Terme |
| Reparaturende | Ende einer Interaktion | wie oben |
| `cancel_order` | Abbruch eines Tasks (`Wait`-Timeout) | Weckzeit des Wartenden, schon ein Term |
| Wecken des Handwerkers | `schedule_wake` | Weckzeit, schon ein Term |

**Folge.** Ereignissprung und voller Lauf besuchen dieselben Ticks, an denen #54 etwas tut. Die
Gleichheit prüft:

- ein Test über die Zuteilungs- und Fristenticks (13.1, Nr. 8b), nach dem Muster von
  `generation_at_04_00_is_staggered_aligned_and_fast_path_equivalent` (`day_plan.rs:877`). Er
  enthält einen Blockbeginn zwischen zwei Rastertakten (z. B. 07:32) mit einem `Queued`-Auftrag
  und einen Auftrag aus einem `Order`-Schritt, der außerhalb des Rasters vergeben wird;
  der Hash je Tag muss gleich bleiben (Kritik 1 B1, Kritik 2 B2);
- die Gleichheitstests mit einem Ausfall (`fast_path_matches_full_run_in_district_with_queues`,
  `city_headless/src/tests.rs:1006`, erweitert um `maengel_7_tage`).

**Rundung.** Alle Fristen und Zeitpunkte, die #54 selbst setzt, werden mit `ceil5` auf das Raster
aufgerundet, wie die Fristen in #52 [#52 E §11.2]. `debug_assert!(t.is_aligned_to(NEEDS_PERIOD))`
steht beim Setzen von `deadline` und `retry_at`.

### 10.3 Determinismus

- **Keine `HashMap`.** Alle neuen Sammlungen sind `BTreeMap` oder `BTreeSet`. Iteriert wird in
  Schlüsselreihenfolge:
  - Defekte nach `DefectId`;
  - Aufträge nach `JobId`;
  - Handwerker nach `AgentId`;
  - Objekte je Slot nach `ObjectId`.
- **Zufall:**
  - Objekt-RNG (`object_rng`) nur für Ausfallwürfe.
  - `AgentRng` des Handwerkers nur für die Qualität (3.6) und die bestehenden Dauerzüge.
  - Kein anderer Zufall: Wartezeit, Preis und Zuteilung sind ganzzahlig und ohne Zufall.
- **Reihenfolge im Tick:**
  - Ausfälle nach Nutzung entstehen in `advance_interactions` (Execute), Meldungen in
    `apply_pick` (Decide).
  - Fristen und Zuteilung entstehen in `maintenance_tick` (Periodic).
  - Ein Ausfall im Tick `t` wird frühestens bei einer Aktionswahl in `t + 1` gemeldet. Decide
    läuft vor Execute (`world.rs:131-166`).
- **Kopien des Viertels.** `UnitKey` und `OwnerDirectory` tragen das Viertel, `CraftCatalog` hat
  einen Betrieb je Viertel. Der Objekt-RNG hängt an der globalen `ObjectId`. Kopien würfeln also
  unabhängig.
- **Determinismusprüfung** (`city_headless … --check-determinism`): Zwei Läufe mit gleichem Seed
  ergeben gleiche Hashes. Ab Commit 8 (mit dem Szenario) kommt `maengel_7_tage` dazu.

### 10.4 Speicherstand

`city_save` kennt weder Objektzustand noch Haushalte (Karte §1.5). #54 ändert dort nichts. Mit
dem Speicherstand (M3) kommen `ObjectState` mit RNG-Stand, `Defects` und `CraftJobs` dazu. Der
RNG-Stand ist dann `seed + word_pos`, wie beim `AgentRng`.

---

## 11. Worauf sich der Entwurf stützt

### 11.1 #51 (Betriebe)

| Stelle | Quelle | wofür |
|---|---|---|
| Waren `tools` (Tag `toolbox`) und `spare_parts` (Tags `spare_part`, `part_valve`) mit Preisen 1500 und 800 | [#51 B 5c8e1db] `content/goods.ron` | Ausrüstung (6.5), Materialpreis (2.6) |
| `CreateReason::Delivery = 1`, `Produced = 2`, `Initial = 3` | [#51 B] | `Equipment = 5` (nach #52 mit 4) |
| `can_enter_inner`: `unlocked_places` vor `locked_places`; `AccessContext.inside`, `purpose` | [#51 B 0b5429e] `district.rs` | Freigabe der Wohnung (1.9), Weg hinaus (1.9) |
| `CustomerHours::admits(…, inside, purpose)` als Muster für `Move` innen | [#51 B 0b5429e] | Regel `HouseholdOnly` + `Move` (1.9) |
| `business_tick` in Periodic | [#51 E §6] | Reihenfolge `maintenance_tick` (3.2) |
| `EventKind::ShopClosing = 1` | [#51 E §1.6] | `UrgentDefect = 2` (1.11) |
| `BookingPurpose::Wholesale`, `FlowCategory::Wholesale` in Nutzung | [#51 E] | Alternative (c) in O1 |
| `Expectation::ClosingTime` | [#51 E] | Reihenfolge der Varianten (9.2) |
| `AbortReason::ShopClosing = 10` (schon auf main) | main | `OrderCancelled = 11` |
| `closed_for_customer` (Vorabbruch in `run_steps`, `must_leave`), `shop.leave`, `PlaceIndex::unit_exits` | [#51 B 3d663b2] Branch `business.rs:1633-1690`, `execution.rs:924-940` | Ausnahme für den Handwerker mit Auftrag (7.3) |
| `close_shop` über `unit_customers` | [#51 B 3d663b2] Branch `business.rs:1736-1830` | dieselbe Ausnahme (7.3) |
| Halten des Personals `hold_staff` über `unit_customers`; `DayPlan::set_work_end` (lebender Arbeitsblock veränderlich, gehasht) | [#51 B e02c821] | Ausnahme (7.3); Zuteilung und Ablauf lesen den lebenden Plan (6.3) |
| Ruf bei Schichtbeginn; Schichtbeginn mit Streuung auf ganzen Minuten | [#51 B c19a137] | Rasterwache (3.2), Test 8b (10.2) |

**Stand:** Branch-Spitze `e02c821`. Der Branch bewegt sich noch. Beim Umsetzen von #54 werden die
Zeilen oben gegen den dann gemergten Stand geprüft; ändern sich Namen der beiden Prädikate, wandert
die Ausnahme mit.

Ändert #51 eine dieser Stellen, ändern sich hier nur Zahlen (Kennungen) oder ein Aufrufort. Die
Struktur hängt an keiner davon. Ausnahme ist die Regel „`unlocked_places` vor `locked_places`“:
Fällt sie, braucht der Handwerker eine eigene Ausnahme in `locked_places` (R7).

### 11.2 #52 (Haushalt, Tafel, Notunterkunft)

| Stelle | Quelle | wofür |
|---|---|---|
| `is_broken(state)`, `home_lacking(world, hh)` | [#52 E §7.1] | Rückfall (8) |
| `AccessRule::HomelessOrLacking { stay: Vec<HomeNeed>, pass }`, `HomeNeed { tag, per_member }` | [#52 E §1.8] | `water` in den Regeln (8.2) |
| Regeln der Notunterkunft: Schlafsaal `stay [sleep_place per_member]`, `pass [toilet, shower]`; Notbad `stay [toilet, shower]`; `ShelterNeeds` als Vereinigung | [#52 E §2.4, §7.1, §7.2] | `water` anhängen (8.2); `home_lacking` meldet nur diese Tags (8.3, 8.4) |
| Vertrag: `broken` ändert sich nur mit `touch_object` + `settle_queues` | [#52 E §7.4] | Ausfallweg (3.4), Reparatur (6.6) |
| `household_tick` in Periodic, mit Rasterwache | [#52 E §5.9, §11.2] | Reihenfolge und Wache (3.2) |
| Haken `on_task_started` (in `apply_pick`, nur bei begonnenem Task), `on_task_dropped` (in `drop_task`), `on_agent_removed` (in `despawn_agent`), Invariante im Takt | [#52 E §5.7] | Auftragsstatus (6.4, 7.3) |
| `CreateReason::FoodBank = 4` | [#52 E] | `Equipment = 5` |
| Rundung der Fristen auf das Raster | [#52 E §11.2] | Fristen (10.2) |
| Hash-Terme von #52: `HouseholdChores`, `BenefitStats` | [#52 E §11.1] | Reihenfolge (10.1) |
| `pantry.put_away` legt eigene Ware mit Tag `food` ab | [#52 E §2.2, §5.7] | Ausrüstung bleibt in der Tasche (6.5, Ladeprüfung 8) |
| `ScenarioDef.households`, vor `copy_district` angewandt | [#52 E §1.9] | Reihenfolge `objects`, `owners` (1.3) |
| Szenario „Ohne Geld“ mit `a_flat_4`, `c_flat_2` | [#52 E §9.1] | Wahl des Handwerkers (2.5) |
| Haushaltsaufgaben für Arbeitslose | [#52 E §5] | ein Arbeitsloser bleibt in `a_flat_5` (2.5) |
| `AccessContext.home_lacking` und dessen Bauorte (`evaluate`, `agent_access`) | [#52 E §7.1] | `job_places` an denselben Stellen (1.9) |
| Wegzug (`on_agent_removed`) | [#52 E §5.7] | Handwerker oder Auftraggeber zieht weg (7.3) |

**Fällt #52 vor #54 weg** oder kommt später, gilt:

- `water` in der Notunterkunft fehlt. `CriticalNeeds` hält beim Wasserhahn-Ausfall nicht (R1).
- Die Haken müssen direkt in `apply_pick`, `drop_task` und `despawn_agent` gesetzt werden.

Alles andere in #54 ist unabhängig von #52.

---

## 12. Entscheidungsnotiz 0028

`docs/decisions/0028-verschleiss-maengel-handwerker.md`, im Stil der Notizen 0021 bis 0025:

- **Kontext:** Issue #54, Projektplan „Verschleiß und Defekte“, #61 Q4/Q5/Q16/Q21/Q30/Q34.
- **Entscheidungen:**
  1. Zustand als Festkomma in Tausendsteln, RNG je Objekt im Hash, Ausfallwurf nur unter der
     Schwelle, ganzzahlig in ppm. Toilette, Dusche, Backofen mit Profil 0.
  2. Tagesverschleiß gestaffelt 04:00–05:15 auf dem Raster, `maintenance_tick` mit Rasterwache.
     Täglich würfeln nur passive Objekte.
  3. Ausfallen kann nur ein Objekt mit Eigentümerkonto (O19).
  4. Defekt als Datensatz ab dem Ausfall. Die Meldung ist ein Feld, gemeldet bei der Aktionswahl
     eines Haushaltsmitglieds oder des Personals.
  5. Eigentümer als Politik mit Reaktionszeit, Auftrag bei Fristablauf, Deckungsprüfung,
     Verschiebung auf den Folgetag.
  6. Ein Betrieb je Viertel in der Außenwelt, Festpreis bei der Vergabe, Zahlung an die Außenwelt
     bei Abschluss. **Bewusste Ausnahme von #49:** Die Reparatur bucht nach den Effekten; eine
     gescheiterte Buchung lässt die Reparatur gelten und zählt `unpaid` (O20).
  7. Handwerker als Rolle mit Bereitschaft, Auftrags-Task ab der Werkstatt (Pflicht-Term),
     Ausrüstung als Posten (#61 Q30 „Rollen-Ausrüstung“).
  8. Auftrags-Lebenszyklus: `Underway` nur bei begonnenem `craft.job` (Invariante), `Assigned`
     läuft mit dem Arbeitsblock ab, kein Neuversuch während des Abbruchmalus, Aufgeben nach drei
     Versuchen, „anders heil“ storniert ohne Kosten. Bereitschaft weicht einem zugeteilten
     Auftrag.
  9. `MayModify` über `ActorRights`. Reparaturen sind keine impliziten Kandidaten.
  10. `Order` endet mit der Vergabe, Warten ist ein eigener `Wait`. `CancelOrder` mit Anfahrt
      ab `Underway`; Wegzug des Auftraggebers storniert ebenso.
  11. Zugang: Auftrag gibt die Einheit für Weg und Auftrag frei (auch über eine abgeschlossene
      Tür), nicht für implizite Aktivitäten; `HouseholdOnly` + `Move` innerhalb der Einheit.
      Im Laden gilt der Handwerker mit Auftrag nicht als Kundschaft.
  12. Rückfall über `home_lacking` [#52], Wasser in der Notunterkunft.
- **Verworfen:**
  - f32-Zustand;
  - Ausfallwurf je Tag für alle Objekte;
  - Eigentümer als Agent;
  - Kiosk-Einkauf des Handwerkers;
  - Feld `owner` in `PlaceMeta`;
  - `Order` mit eingebautem Warten;
  - Zustandsstufen im Report (Phase 3b);
  - Reparaturbuchung vor den Effekten (Variante a, 6.6);
  - Auftragsfreigabe nur ab `Underway` (die Schätzung braucht die Route schon bei `Assigned`);
  - Trennung `Move`/`Activity` in `can_enter` für Auftragsorte (statt dessen Ausschluss in der
    Kandidatensuche);
  - Neueinreihung ohne Abbruchmalus (der Malus ist die Rückstellung);
  - Freigabe bis Taskende statt `HouseholdOnly`+`Move`;
  - Zuteilung an Betriebsorten nur bei offenem Fenster;
  - Notdienst (wenn O8 die Samstagsschicht wählt).
- **Folgen:** Ausfallwelle im 56-Tage-Lauf (#58), Spieler-Meldung erst mit 5.5, Notunterkunft
  ohne Ausfälle bis zu einer Stadt-Politik (O10).

---

## 13. Testplan

### 13.0 Bestehende Tests, die sich ändern

| Test | Datei | Änderung | Commit |
|---|---|---|---|
| Literale `PlacedObjectDef` | `district.rs`, `registry.rs`, `city_content/tests/validator.rs`, `population/tests.rs` | `condition: None, broken: None` | 1 |
| `ObjectState { condition: 100, … }` und Zugriffe auf `state.condition` | `objects.rs` (Tests) | `condition_milli`, `condition()` | 2 |
| `SetCondition`-Test (falls vorhanden) | `objects.rs` | `condition_milli`, neuer Parameter `quality` | 2 |
| Hash-Snapshots, festgeschriebene Hashwerte | `world.rs`, `city_headless/src/tests.rs` | neue Werte (Formatwechsel), mit Begründung im Commit | 2 |
| `plan_population` → `objects` als `PlannedObject` | `population/tests.rs` | Feldzugriff statt Tupel | 1 |
| Implizite Kandidaten (`population/tests.rs:1221-1290`) | dito | Ausnahme `MayModify`, `job_only` | 5a, 5b |
| Rollen- und Haushaltszählungen in `mini` (`mini_district.rs`) | `city_content/tests/mini_district.rs` | +1 `craftsman`, −1 `unemployed`, +1 Ort `craft_shop` | 6a |
| `tagesablauf__*.snap` | `city_sim/tests/snapshots` | unverändert erwartet (Bäcker, Pendler, Rentner nicht in `a_flat_5`); falls doch: Begründung. **K10:** Der Handwerker fährt mit derselben Tram wie der Pendler aus `b_flat_1`; die Bahn hat keine Kapazitätsgrenze, die Fahrt ändert dessen Ablauf also nicht. Nicht am Code nachgeprüft, deshalb im Commit 6a ausdrücklich zu prüfen | 6a |
| CSV-Spalten | `city_headless/src/tests.rs` | neue Spalten angehängt (ohne Zustandsstufen) | 8 |

### 13.1 Akzeptanzpunkte → Tests

| Nr. | Akzeptanzpunkt (Issue #54) | Test(s) | Ort | Commit |
|---|---|---|---|---|
| 1a | `per_use` nach Profil | `wear_on_use_subtracts_profile_in_milli` (faucet: 100 000 → 99 850; zehnmal → 98 500) | `maintenance/tests.rs` | 3 |
| 1b | `per_day` nach Profil | `wear_per_day_subtracts_in_staggered_slot` (Heizung, ID 21: −600 genau um 04:00 + 5 · 5 min, sonst nicht) | dito | 3 |
| 1c | nie Ausfall über der Schwelle | `no_failure_above_threshold` (10 000 Nutzungen bei 35 001 milli, Faucet; RNG-`word_pos` unverändert) | dito | 3 |
| 1d | Rate ≈ (Schwelle − c) / scale | `failure_rate_matches_formula_across_seeds`: `failure_roll` direkt bei festem Zustand (ohne Verschleiß, Flag nicht gesetzt), c = 25 (faucet, p = 2,5 %), 200 Seeds (`object_rng(seed, id)`) × 200 Würfe = 40 000; erwartet 1000, Toleranz ±4σ (σ ≈ 31) → [876, 1124]; dazu c = 0 (8,75 %) | dito | 3 |
| 1e | Ausfall nur unter Schwelle auch täglich | `passive_object_rolls_daily_active_only_on_use` (Herd unter Schwelle ohne Nutzung: nie Ausfall; Heizung: Wurf um 04:xx) | dito | 3 |
| 2a | `broken` sperrt Nutzung | bestehend `object_flag_broken_blocks_interactions` (`objects.rs:1404`); neu `failure_blocks_further_use_and_wakes_queue` (Ausfall nach Nutzung, Zweiter in der Schlange bricht mit `ObjectBroken` ab) | `objects.rs`, `queues/tests.rs` | 3 |
| 2b | nach `repair.*` wieder nutzbar, Zustand in Grenzen | `repair_restores_use_and_condition_within_bounds` (je Typ: `broken` false, 55 ≤ c ≤ 95; danach `faucet.drink` startet) und `repair_quality_draws_only_by_quality` (andere Interaktion ändert `AgentRng` nicht) | `craft/tests.rs`, `objects.rs` | 5a |
| 3 | Kausalkette Heizungsausfall | `heating_failure_chain_until_repair` (der Test ruft die Fehlerhilfe direkt; das Szenario `heizung_reparatur` dient nur `RepairTime`, K7): `mini` mit Politik aus `heizung_reparatur.ron`, aber **ohne** Startausfall; `fail_object_for_test("c_flat_1_radiator")` am Montag 01:00, wenn alle schlafen (Ausfall und Meldung fallen so nicht in denselben Tick; die Meldung kommt erst bei der ersten Aktionswahl nach dem Aufwachen). Paare aus `MaintenanceEvents` und `room_climate`: Ausfall < Meldung; Ausfall < Raum < 16 °C; Meldung + Reaktion ≤ Auftrag; Auftrag < Ankunft (`Underway` + Ankunft am Objekt aus TaskEvents) < Reparatur < Raum > 18 °C. Zwischen Ausfall und Reparatur steigt die Raumtemperatur von Klimaschritt zu Klimaschritt nur, wenn sie unter der Außentemperatur liegt (Toleranz 0,01 °C). Es gibt also keine Wärme außer von außen | `city_headless/src/tests.rs` | 8 |
| 4 | Buchung Eigentümer → Betrieb, Geld erhalten | `repair_books_owner_to_craft_services` (Betrag = Festpreis, Zweck `Repair`, Konto landlord_c −79 €, Bilanz `handwerk` +79 €), `MoneyConservation` in `maengel_7_tage` | `craft/tests.rs`, Szenario | 5a, 8 |
| 5 | `CancelOrder`: Mangel offen, Frist läuft | `cancel_order_keeps_defect_open_and_deadline_running`: `test_support::order_task` (13.3: `Interact(bind)`, `Wait` auf `broken`, `SubTask` `defect.order_repair`) mit `timeout` 10 min im Warten; Abbruch → Auftrag weg, `report` und `deadline` unverändert; nach Fristablauf vergibt die Eigentümer-Regel neu. Variante `Underway`: Anfahrt 35 € gebucht, Handwerker bricht mit `OrderCancelled` ab, keine Strafe, verlässt die Wohnung | `craft/tests.rs` | 5c |
| 6 | Bett und Wasserhahn gemeldet und behoben, `CriticalNeeds` grün mit Standard-Reaktion | `maengel_7_tage` (Erwartungen grün, `RepairTime(72)` täglich geprüft, I11), `maengel_14_tage` (Zerfall im Lauf, W7), dazu `weekend_faucet_failure_keeps_critical_needs` (Ausfall Freitag 17:00 per `fail_object_for_test`, Politik normal; `CriticalNeeds` grün bis Montag, Bewohner trinken im Notbad; bei O8 = Samstagsschicht: Reparatur am Samstag) und `friday_failure_repair_time_by_policy` (Ausfall Freitag 08:01 per Testhaken, je Politik gewissenhaft/normal/sparsam: gemessene Zeit Meldung → Reparatur gegen die Tabelle in 9.2 und gegen `RepairTime(72)`; ohne Samstagsschicht für „normal“ und „sparsam“ über 72 h erwartet; die Erwartung im Test folgt der Entscheidung zu O8) | Szenario, `city_headless/src/tests.rs` | 7, 8 |
| 7 | zwei Aufträge nacheinander, Wartezeit steigt | `two_jobs_run_sequentially_and_quote_grows` (zwei Vergaben im selben Tick: `quoted_start` 2 > 1; zweiter `Assigned` erst nach `on_repaired` des ersten) | `craft/tests.rs` | 5a |
| 8a | Hash deckt Zustand, `broken`, RNG, Meldungen, Aufträge | `hash_changes_with_condition`, `…_with_broken`, `…_with_wear_rng_position`, `…_with_report`, `…_with_job_status` (je eine Änderung, anderer Hash) | `world.rs` | 2–5a |
| 8b | täglicher Verschleiß gleich mit Ereignissprung | `daily_wear_and_assignment_fast_path_matches_full_run` (3 Tage, mit einem Ausfall und einem Auftrag; Hash je Tag gleich), dazu `off_grid_order_assigned_on_grid_in_both_runs` (Arbeitsblock ab 07:32 durch Jitter, `Order` um 07:33 außerhalb des Rasters; Zuteilung in beiden Läufen um 07:35, B1) | `world.rs` | 3, 5a |
| 9 | `mini_7_tage` und Determinismus grün, Snapshots begründet | Gate (15.2), `--check-determinism` auf `mini_7_tage`, `maengel_7_tage`, `maengel_14_tage` | CI | 6a–9 |

**Zu Nr. 1d.** Die Toleranz ist ±4σ einer Binomialverteilung. Der Test ist deterministisch, weil
die Seeds fest sind. Er kann also nicht zufällig rot werden, nur durch eine Änderung an Formel oder
RNG.

### 13.2 Weitere Tests

| Test | Zweck | Commit |
|---|---|---|
| `start_broken_registers_defect_once` | Startweg = Laufzeitweg; `failed_at` = Start; `unreported` gefüllt | 3 |
| `override_condition_and_broken_from_scenario` | `ScenarioDef.objects` vor `copy_district`; Kopie erbt | 1, 3 |
| `city_objects_never_fail` | `shelter_faucet` ohne Eigentümerkonto: `wear_rng` `None`, 10 000 Nutzungen unter der Schwelle, nie `broken` (I10, O19) | 3 |
| `maintenance_tick_runs_only_on_grid` | `maintenance_tick` ändert außerhalb des 5-Minuten-Rasters nichts (B1) | 3 |
| `owner_override_from_scenario` | `owners: {"landlord_c": "nie"}` → kein Auftrag | 5a |
| `report_by_household_member_on_first_pick` | Melder = kleinste `AgentId` im Tick; Nicht-Mitglied in der Wohnung meldet nicht | 4 |
| `report_by_staff_at_workplace` | Bäckerei-Wasserhahn → `bakery_owner` | 4 |
| `player_flat_stays_unreported` | `a_flat_2` ohne Meldung | 4 |
| `deadline_rounded_to_grid` | `deadline % 5 min == 0` | 4 |
| `insufficient_funds_defers_to_next_day` | Konto leer → `retry_at` 04:00, Zähler | 5a |
| `policy_never_keeps_defect_open` | „nie“ → kein Auftrag in 7 Tagen | 5a |
| `assignment_only_within_shift` | Freitag 15:30 → Montag 07:30 (bzw. Samstag, O8) | 5a |
| `underway_always_has_craft_job` | nach jedem Tick: `Underway` ⇔ `CurrentTask` des Handwerkers ist `craft.job` mit diesem Auftrag (B2, Invariante 6.4) | 5a |
| `start_failure_after_assignment_keeps_assigned` | `craft.job` scheitert vor dem ersten Schritt (`begun == false`): Auftrag bleibt `Assigned`, keine Strafe, kein Versuch gezählt (B2) | 5a |
| `assigned_expires_at_block_end` | Handwerker wählt den Auftrag bis Blockende nicht: `Queued`, `assign_expired` +1, `job_places` frei (I1) | 5a |
| `craft_job_chosen_at_next_decision_after_assignment` | Seeds 1–36: nach der Zuteilung wählt der Handwerker bei der nächsten Aktionswahl `craft.job`, nicht `craft.standby` (W1) | 5a |
| `requeue_on_task_abort` | `SlotTaken` am Herd → `Queued`, gleicher `JobId`, `attempts` 1; neue Zuteilung erst nach Ablauf des Abbruchmalus (2 h), dann gestartet (I2, M9) | 5a |
| `gave_up_after_max_attempts` | dreimal `Unreachable` → `GaveUp`, Mangel bleibt offen, `retry_at` 04:00 (I3) | 5a |
| `never_startable_job_gives_up_after_timeouts` | `craft.job` nie schätzbar (Ziel ohne Route): dreimal `Timeout` → `GaveUp`; ein zweiter, später vergebener Auftrag wird danach zugeteilt und begonnen (I1) | 5a |
| `stale_job_cancelled_when_object_fixed_elsewhere` | Objekt anders heil → `Queued`/`Assigned` storniert, `stale_cancelled` +1, keine Buchung (I4) | 5a |
| `cancel_in_repair_end_tick` | `CancelOrder` im Tick, in dem die Reparatur endet: genau eine Buchung, kein `Cancelled` (M8) | 5c |
| `repair_unpaid_keeps_fix_and_counts` | Konto leer bei Abschluss (Haushaltsauftrag): Objekt heil, `call_out_unpaid`/`unpaid` +1, Geld erhalten (I5, O20) | 5a |
| `equipment_topped_up_idempotent` | ein Ersatzteil bleibt nach Abbruch, kein zweites | 5a |
| `craft_job_candidate_after_assignment` | nach `assign_jobs` ist `craft.job` Kandidat (Ersatzteil in der Tasche), vorher nicht | 5a |
| `may_modify_requires_commission` | Mieter mit Kiosk-Werkzeug: `repair.*` kein Kandidat, Vertrag scheitert | 5a |
| `craftsman_wage_is_600_euros` | Wochenlohn 600 € am ersten Zahltag (I8) | 6a |
| `craftsman_enters_locked_flat_only_with_job` | Zugang vor, während, nach dem Auftrag | 5b |
| `craftsman_no_activity_in_foreign_flat` | Handwerker mit Auftrag in `a_flat_4`: Sofa, Fernseher, Bett der Wohnung sind keine Kandidaten (I6) | 5b |
| `household_only_allows_move_out_from_inside` | Fremder im Schlafzimmer darf hinaus, nicht hinein, keine Aktivität | 5b |
| `household_only_move_with_shop_leave` | Handwerker im Laden zur Ladenschlusszeit: `shop.leave`/`must_leave` führt ihn hinaus, kein Festsitzen (K11) | 5b |
| `repair_in_shop_survives_closing` | Reparatur in der Bäckerei über Ladenschluss: kein Vorab-Abbruch, `hold_staff` hält den Betreiber nicht fest, Auftrag fertig (I7, W2) | 5b |
| `orderer_moves_away_cancels_job` | Haushalt zieht aus: offener Auftrag storniert, Anfahrt gebucht nur ab `Underway` (6.6/7.3) | 5c |
| `order_estimate_uses_quote_not_timeout` | Schätzung von `test_support::order_task` (13.3) im `Wait`-Arm nach `Order` ≈ gemeldete Wartezeit, nicht 72 h | 5c |
| `broken_faucet_lacks_only_water` | `home_lacking` liefert bei kaputtem Hahn nur `water` (8.2) | 7 |
| `indexes_match_rebuild` | abgeleitete Indizes (`UnitIndex`, `ShiftCalendar`, Personal) = Neubau aus Zustand nach jedem Tag (M7) | 3, 5a |
| `closed_defects_pruned_after_retention` | nach 14 Tagen weg, Zähler bleiben | 3 |
| `item_conservation_with_equipment` | `Created(Equipment) = Consumed + Bestand` | 5a |
| Validator: je Regel aus 2.8 ein Negativfall | `city_content/tests/validator.rs` | 1 (Regeln 1, 5, 6), 5a (Regeln 2, 3, 4, 7, 8) |

### 13.3 Testhelfer

- `SimWorld::fail_object_for_test(key)`, `set_object_condition_for_test(key, milli)` (3.4).
- `SimWorld::drain_maintenance_events()` (1.11).
- `SimWorld::defects() -> &Defects`, `craft_jobs() -> &CraftJobs` (nur lesend).
- `test_support::craft_fixture()`: kleines Viertel mit einer Wohnung (Bett, Hahn, Heizung), einer
  Werkstatt und einem Handwerker. Nach dem Muster der bestehenden Fixtures in `test_support.rs`.
- `test_support::order_task(home_tag, wait_timeout)`: der Test-Task aus W4 (unten). Fassung 1
  sah `order_task(object_key, timeout)` vor; das kann `$object` nicht binden, weil
  `BindingSource` nur `Home` und `BestPlaceOfType` kennt (`city_content/src/tasks.rs:32-38`) und
  jede Nutzung eines kaputten Objekts gesperrt ist. Er dient den Tests 13.1 Nr. 5,
  `order_estimate_uses_quote_not_timeout` und `cancel_in_repair_end_tick`.
- Der Test-Task (Kritik 2 W4, Bindung über einen Schritt hinweg), als RON im Test:

  ```ron
  steps: [
      Interact(id: "faucet.drink", at: "$home", bind: "obj"),
      Wait(until: ObjectFlag("$obj", "broken", true), timeout: Minutes(30)),
      SubTask(task: "defect.order_repair", pass: {"object": "$obj"}),
  ]
  ```

  Der Test ruft während des `Wait` `fail_object_for_test` auf. Prüft, dass `$obj` nach dem
  `Interact` gebunden bleibt und der Auftrag dem richtigen Objekt gilt.

---

## 14. Commit-Plan

### Gates

**Schlankes Gate** (jeder Commit):

- `cargo fmt --check`;
- `cargo clippy -p city_content -p city_sim -p city_headless --all-targets -- -D warnings`;
- `cargo test -p city_content -p city_sim -p city_headless`;
- `city_headless scenarios/mini_7_tage.ron` mit Erwartungen, Seed 1.

**Volles Gate** (Commits 6a, 6b, 7, 8, 9):

- schlankes Gate;
- `mini_7_tage` auf den Seeds 1–36;
- `--check-determinism` auf `mini_7_tage` und, ab Commit 8, `maengel_7_tage` und
  `maengel_14_tage`;
- Laufzeitprofil (`city_headless/tests/profile.rs`).

Bevor ein Commit als „ohne Verhaltensänderung“ gilt, wird die CSV von `mini_7_tage` (Seed 1) Byte
für Byte mit der des vorigen Commits verglichen. Der Hash darf sich nur dort ändern, wo die
Tabelle es sagt.

**Schnitt** (Kritik 2 W9). Fassung 1 hatte einen Commit 5 mit 900–1200 Zeilen und einen Commit 6,
der Umbesetzung und Startwerte zugleich brachte. Fassung 2 teilt beide fest, nicht nur „falls zu
groß“. Jeder Teil hat eigene Tests und ein eigenes Gate.

| # | Commit | Inhalt | Verhalten in mini | Angepasste Tests |
|---|---|---|---|---|
| 1 | `content: Startzustand, Szenario-Überschreibungen, Abschnitt maintenance (#54)` | `PlacedObjectDef/PlacedObject.condition/broken`; `ObjectOverride`, `ScenarioDef.objects/owners`, `Registry::override_placed_object`; `MaintenanceBalance` und `CraftBalance` mit `Default`; Ladeprüfung 2.8 Regeln 1, 5, 6; Profile 0 für Toilette, Dusche, Backofen (2.1, W6); `plan_population` → `PlannedObject` | keine (Felder ungenutzt); CSV und Hash gleich | Literale (13.0), Validator-Negativfälle |
| 2 | `sim: Zustand in Tausendsteln, Objekt-RNG (#54)` | `condition_milli`, `condition()`, `ObjectStart`, `wear_rng`, `object_rng`/`WEAR_STREAM`, `OwnerDirectory` (vor den Objekten), `spawn_object_with`, `WearCatalog`/`WearSpec` mit `can_fail()`; `apply_completion_effects(…, quality)` mit `None` | keine; **Hash ändert sich** (Format), CSV gleich | `ObjectState`-Literale, Hash-Snapshots (Begründung: Format), `hash_changes_with_condition`, `…_with_wear_rng_position` |
| 3 | `sim: Verschleiß, Ausfall, Defekte (#54)` | `maintenance.rs`: Rasterwache, `failure_ppm`, `failure_roll`, `wear_on_use`, `maintenance_tick` (Schritte 1–2), `WearSlots`, `UnitIndex`, `Defects` (Felder ohne `report`/`job`), `register_failure`, Startausfälle, `fail_object_for_test`, `set_object_condition_for_test`, `MaintenanceEvents`; Hash-Term `Defects` | Zustand sinkt (im Hash), **kein Ausfall** (2.1); CSV gleich | 1a–1e, 2a, 8a (`…_with_broken`), 8b (Verschleiß), 13.2: Startausfall, Überschreibung, Stadtobjekte, Raster, Indizes, Kappung |
| 4 | `sim: Mängelmeldung, Eigentümer-Politik (#54)` | `report_on_pick` in `apply_pick`, `OwnerPolicies`, `DefectReport`, Frist, `EventKind::UrgentDefect` | keine (keine Defekte in mini); CSV gleich, Hash nur leere Terme | Melde-Tests (13.2), `…_with_report` |
| 5a | `sim: Aufträge, Geld, Handwerker-Task (#54)` | `craft.rs` Kern: `CraftJobs`, Zustandsautomat (1.5), Eigentümer-Regel (Schritt 4), Zuteilung mit Strafen-Backoff (Schritt 5), Ablauf und Invariante (Schritt 3), `on_task_started` (geschützt), `on_task_dropped`/`note_abort`, `on_agent_removed` für den Handwerker (vor dem Austragen aus `Households`), Neuversuch und Aufgeben, `on_repaired` (Stornierung „anders heil“, Buchung Variante b), Ausrüstung, `ActorRights`/`MayModify`, Ausschluss `repair.*` als impliziter Kandidat, Qualitätszug, Bereitschaftsfilter (W1); Ladeprüfung 2.8 Regeln 2, 3, 4, 7, 8; Content `repair.*`, `craft_bench`, `craft.*`-Interaktionen, Task `craft.job`, Rolle `craftsman` (ohne Inhaber); `BookingPurpose::Repair/CallOut`, `FlowCategory::CraftServices`, `CreateReason::Equipment`, `AbortReason::OrderCancelled` | keine (kein Handwerker, keine Defekte); CSV gleich, Hash nur leere Terme | 2b, 4, 7, 8a (`…_with_job_status`), 8b (Zuteilung, Raster), 13.2 Kern-Tests; implizite Kandidaten; `craft_fixture` |
| 5b | `sim: Zugang für Aufträge (#54)` | `job_places` in `unlocked_places`, `job_only`-Ausschluss der impliziten Kandidaten (I6), `HouseholdOnly`+`Move`, Ausnahme `has_commission_in` in `closed_for_customer` und `unit_customers` [#51] | keine; CSV und Hash gleich | Zugangs-Tests 13.2, `repair_in_shop_survives_closing` |
| 5c | `sim: Order/CancelOrder (#54)` | `StepDef::Order`, `CompensationDef::CancelOrder`, `BindingSource::AssignedJob`, `CompensationKind::CancelOrder`, Schätzung, Task `defect.order_repair`, `on_agent_removed` für den Auftraggeber (vor `close_household_account`), Task-Ladeprüfung | keine; CSV und Hash gleich | 5, `cancel_in_repair_end_tick`, `orderer_moves_away_cancels_job`, W4-Testtask |
| 6a | `content: Handwerker in mini (#54)` | Ort `craft_shop` mit `craft_bench_1`, Portal zur Tram, Umbesetzung in `a_flat_5` (2.5), Wochenlohn 600 € | **Verhaltensänderung** (15.1) | `mini_district.rs` (Zählungen); Tagesablauf-Snapshots prüfen (K10); `craftsman_wage_is_600_euros` |
| 6b | `content: Startwerte a_flat_2 (#54)` | Zustand von Hahn, Heizung, Bett in `a_flat_2` (2.5) | nur Zustand im Hash; kein Ausfall in 7 Tagen (15.1) | Hash-Snapshot mit Begründung |
| 7 | `content: Wasser in der Notunterkunft (#54)` | `water` in `shelter_bath.stay` und `shelter_dorm.pass` [#52] | keine in `mini_7_tage` (kein Ausfall); in den Mängel-Szenarien wirksam | `broken_faucet_lacks_only_water` |
| 8 | `headless: Kennzahlen, RepairTime, Szenarien (#54)` | `MaintenanceMetrics`, CSV-Spalten, Eigentümer-Konten, `Expectation::RepairTime` (täglich geprüft), `maengel_7_tage.ron`, `maengel_14_tage.ron`, `heizung_reparatur.ron`, Kausalkette, Wochenendfall | `mini_7_tage`: nur neue Spalten (Werte 0 bis auf die Auslastung des Handwerkers) | 3, 6, CSV-Test |
| 9 | `docs: Notiz 0028, README, Messung (#54)` | Notiz `docs/decisions/0028-verschleiss-maengel-handwerker.md`, `README` Abschnitt Szenarien, Tabelle der Messung aus 15.2 im PR | – | – |

Die Commits 1–5c sind jeder für sich ohne Verhaltensänderung in `mini_7_tage`. Die geschätzte
Größe von 5a liegt bei 600–800 Zeilen mit Tests, 5b und 5c bei je 200–300.

**2.8a/2.8b** (#61 Q32, O6 [Peter]). Ein Schnitt nach Commit 5c ergibt:

- **2.8a** Mechanik ohne Verhaltensänderung (Commits 1–5c);
- **2.8b** Handwerker in mini, Startwerte, Rückfall Wasser, Szenarien und Kennzahlen (6a–9).

#61 Q32 sieht für Phase 2 je Issue einen PR vor. Der Schnitt hier hält trotzdem an einem Issue
fest und teilt nur den PR. Empfehlung: ein Issue, zwei PRs an derselben Stelle. Dann bleibt der
Verhaltens-PR klein und messbar. Will Peter bei einem PR je Issue bleiben, gilt der Commit-Schnitt
unverändert.

**Reihenfolge mit #88** (Kritik 2 K6). #88 verlangt bitgleiche Hashes von `mini_7_tage` über seine
Optimierungen. Commit 2 ändert das Hash-Format, Commit 3 den Zustand im Hash. Landet #88 zuerst,
schreiben die Commits 2 und 3 dessen Referenz-Hash mit Begründung neu (Format, Verschleiß); die
CSV bleibt Byte für Byte gleich und ist das eigentliche Gate. Landet #54 zuerst, nimmt #88 den
Hash nach Commit 9 als Referenz. In keinem Fall ändern #54 und #88 den Hash im selben Commit.

---

## 15. Verhaltensänderungen in `mini_7_tage` und Messung

### 15.1 Erwartete Verschiebungen (gerechnet, nicht gemessen)

**Commits 1–5c:** keine. Die CSV ist Byte für Byte gleich. Der Hash ändert sich in Commit 2 durch
das Format, in Commit 3 durch sinkenden Zustand, in 4 und 5a durch leere Terme. Keine Objekte
fallen aus (2.1).

**Commit 6a (Handwerker):**

- **`a_flat_5`.** Ein Arbeitsloser fährt Mo–Fr 07:20–16:20 (mit Weg) in die Werkstatt.
  - Folgen tagsüber zu Hause: weniger Nutzungen von Hahn und Toilette, weniger `fun` und
    `social` mit den anderen.
  - Die Haushaltsaufgaben aus #52 übernimmt das verbleibende arbeitslose Mitglied. Die Zahl
    der erledigten Aufgaben bleibt gleich, die Verteilung verschiebt sich.
- **Geld.**
  - Der Haushalt bekommt 600 € je Woche aus der Außenwelt (`CommuterWage`, I8). Der erste
    Zahltag ist Tag 7 um 08:00 (`economy.rs`, wie bei den Pendlern). `mini_7_tage` endet
    vorher, im Lauf fließt also **kein** Lohn (Kritik 2 K1). Sichtbar wird er erst in
    `maengel_14_tage` und im 56-Tage-Lauf.
  - Sozialleistung: Bekommt ein Arbeitsloser in `mini` eine Leistung (`income`), entfällt sie
    für ihn.
  - `MoneyConservation` bleibt erfüllt; die Bilanz zeigt die Verschiebung.
- **Tram.** Ein Fahrgast mehr um 07:15 und 16:00. Die Haltestelle hat einen Slot `wait`, der
  Einstieg ist unbegrenzt (Karte §12). Kein Stau erwartet.
- **Ohne Defekte** gibt es keinen Auftrag. Der Handwerker verbringt die Schicht mit
  `craft.standby` (20–40 min am Stück). Gerechnet sind das 13–25 Wahlen je Schicht. Jede ist
  eine Aktionswahl mehr als beim Pendler mit 2–4 h je Schicht, also mehr Entscheidungsarbeit
  (R6).
- **`ShiftAttendance(0.9)`** gilt auch für ihn. `craft.standby` ist Pflicht (Tag `craft.standby`
  in `duty_tags`). Pausen für Durst und Toilette fallen weg, weil die Gewinne über die Zeit sie
  decken, wie bei Pendlern.
- **`TaskDuration(60, ["sleep","work"])`.** `craft.standby` trägt `work`. `craft.job` wird über
  `allowed_in` mit `work` erkannt (`tags_of`, `city_headless/src/lib.rs:1184-1192`). Kein
  Verstoß.
- **`CriticalNeeds`.** Er ist versorgt wie ein Pendler; der Rest von `a_flat_5` ist unverändert.
  Kein Verstoß erwartet.
- **Snapshots** `tagesablauf__*.snap`: Bäcker, Pendler und Rentner, die die Snapshots zeigen,
  wohnen nicht in `a_flat_5` (prüfen in Commit 6a, K10: gemeinsame Tram mit dem Pendler aus `b_flat_1`, ohne Kapazitätsgrenze). Erwartet unverändert. Weicht einer ab, braucht
  das eine Begründung im Commit.

**Samstags-Halbschicht** (nur wenn O8 so entschieden wird): Der Handwerker fährt zusätzlich am
Samstag 07:30–12:30. Ohne Defekte ist das nur Bereitschaft; `a_flat_5` verliert ihn einen
weiteren halben Tag.

**Commit 6b (Startwerte):** nur der Zustand von drei Objekten in `a_flat_2` im Hash. Nach 7 Tagen
liegen Hahn (45), Heizung (43,8) und Bett (35) noch über ihren Ausfallschwellen. Kein Ausfall,
keine Meldung (die Spielerwohnung hat ohnehin keinen Melder).

**Commit 7 (Wasser):** keine Wirkung in `mini_7_tage`, weil es keinen Ausfall gibt.

**Commit 8:** In der CSV kommen Spalten dazu (Kennzahlen 9.1, ohne Zustandsstufen). Alle Werte sind
0 bis auf die Auslastung des Handwerkers (Bereitschaftszeit).

**Ausblick #58 (Kritik 2 W7).** Nach einer Reparatur liegt der Zustand bei 55–95, im Mittel 75.
Ein Mehrpersonen-Hahn verliert rund 2,75 Punkte je Tag (Nutzung plus Tagesverschleiß, 2.1). Bis
zur Schwelle 35 vergehen (75 − 35) / 2,75 ≈ 14,5 Tage, dazu im Mittel rund 4,5 Tage bis zum
Ausfall unter der Schwelle, zusammen ≈ 19 Tage. Im 56-Tage-Lauf fällt jeder Mehrpersonen-Hahn
also zwei- bis dreimal aus. Das ist gewollt (Projektplan „Verschleiß“), aber ein Befund für #58.

### 15.2 Messung auf Seeds 1–36

Nach dem Muster von #49 und #52 [#52 E §16], vor und nach Commit 6a und nach Commit 9:

| Größe | Quelle | Grenze für den Merge |
|---|---|---|
| Erwartungen `mini_7_tage` | `city_headless` | alle grün auf allen 36 Seeds |
| Verstöße `CriticalNeeds` | Report | 0 (wie vorher); jeder neue Verstoß wird erklärt und behoben, nicht toleriert |
| `ShiftAttendance` Handwerker | Report | ≥ 0,9 an jedem Werktag |
| Minuten unter 10 je Bedürfnis, Mittel über Seeds | Report | Abweichung ≤ 10 % je Bedürfnis gegenüber vorher |
| Haushaltsaufgaben `a_flat_5` | Report #52 | erledigt ≥ vorher − 10 % |
| Geld, Waren | `MoneyConservation`, `ItemConservation` | grün |
| Laufzeit 7 Tage | `profile.rs` | ≤ +3 % |
| `maengel_7_tage` | Erwartungen | grün auf Seeds 1–36, `RepairTime(72)` täglich |
| `maengel_14_tage` | Erwartungen | grün auf Seeds 1–36; Zerfall im Lauf führt zu mindestens einem Auftrag je Seed |
| `craft.job` nach Zuteilung | `craft_job_chosen_at_next_decision_after_assignment` | auf allen 36 Seeds gewählt (W1) |
| `heizung_reparatur` | Kausalkette | grün auf Seeds 1–36 |

**Bezug auf #49.** In #49 rutschten kritische Bedürfnisse ab, weil sich ein Versorgungsweg
geändert hatte (Waren statt Interaktion). In #54 ist dieselbe Gefahr der Weg zu Wasser und Schlaf
bei einem Ausfall (R1). Deshalb läuft `maengel_7_tage` auf allen 36 Seeds, nicht nur auf Seed 1.
Der Wochenendtest (13.1, Nr. 6) nimmt den schlimmsten Zeitpunkt.

---

## 16. Risiken

| Nr. | Risiko | Wahrscheinlichkeit | Wirkung | Gegenmaßnahme |
|---|---|---|---|---|
| R1 | `CriticalNeeds` bricht bei einem Ausfall von Hahn oder Bett: Der Weg in die Notunterkunft wird nicht gewählt (Bewertung, Wegezeit, Kapazität 2 im Notbad) | mittel | hoch | Wasser-Regel (8.2); Wochenendtest; Messung auf 36 Seeds; bei Bedarf `thirst`-Gewinn im Notbad prüfen, nicht die Grenze lockern |
| R2 | Ausfallwelle im 56-Tage-Lauf: alle Mehrpersonen-Hähne zwischen Tag 21 und 32, danach je Hahn alle ≈ 19 Tage erneut, also 2–3 Ausfälle je Mehrpersonen-Hahn in 56 Tagen (15.1) | hoch (gerechnet) | mittel | Befund an #58; Startzustände dort streuen (O15); ein Handwerker reicht gerechnet für 3–4 Aufträge je Tag |
| R3 | Umbesetzung verschiebt `mini_7_tage` stärker als erwartet (Haushaltsaufgaben, Geld) | mittel | mittel | eigener Commit 6a; Messung 15.2; die Umbesetzung ist durch #61 Q5 gesetzt (O2 erledigt) |
| R4 | Handwerker steckt fest oder dreht Schleifen: Slot belegt (die Warteschlange kann ihn um einen Schritt verdrängen, 6.4), Bett nachts, Zugang nach Abbruch, wiederholtes `Unreachable` | mittel | mittel | Zuteilung nur in der Schicht und auf dem Raster; Ablauf von `Assigned`; Neuversuch erst nach dem Abbruchmalus, Aufgeben nach 3 Versuchen; `HouseholdOnly`+`Move`; Tests 13.2 |
| R5 | Einkäufe ohne Herd bleiben liegen | hoch | gering | nur sichtbar; Verderb fehlt in M2 |
| R6 | Laufzeit: `maintenance_tick` alle 5 min, Meldehaken in jeder Wahl, mehr Wahlen des Handwerkers | gering | gering | frühes Ende bei leeren Indizes; Profil ≤ +3 %; `craft.standby` länger machen, falls nötig |
| R7 | #51 ändert die Reihenfolge `unlocked_places`/`locked_places` | gering | mittel | dann `job_places` auch in der Prüfung `locked_places` ausnehmen (eine Zeile) |
| R8 | Formatwechsel im Hash (Commit 2) verdeckt eine echte Änderung | gering | mittel | Commit 2 verlangt CSV-Gleichheit; ein Test vergleicht `condition()` aller Objekte nach 7 Tagen mit dem alten `u8`-Pfad, solange beide existieren |
| R9 | Eigentümer ohne Geld nach 2.9 (Miete fehlt, Reparaturen laufen) | gering in M2 | mittel | Deckungsprüfung, Verschiebung; Kennzahl `deferred_for_funds` |
| R10 | Qualitätszug verschiebt die RNG-Folge des Handwerkers | sicher | gering | nur bei `by_quality`, nur der Handwerker; deterministisch |
| R11 | Stadtobjekte (Notunterkunft) verschleißen, fallen aber nie aus (I10, O19) | sicher | gering in M2 | gewollt bis zu einer Stadt-Politik (O10); im Report sichtbar als Zustand ohne Ausfall; Test `city_objects_never_fail` |
| R12 | `HouseholdOnly`+`Move` öffnet einen ungewollten Weg (Gast, Spieler in M4) | gering | gering | nur `Move`, nur innerhalb derselben Einheit, nur wer schon drin ist; Test |
| R13 | Der Abbruchmalus als Backoff verzögert einen Neuversuch um bis zu 2 h, am Freitagnachmittag bis Montag | mittel | gering | Kennzahl `requeued_*`; der Malus ist der bestehende Mechanismus (`execution.rs:345-365`), keine neue Zeitkonstante; bei Bedarf eigener `retry_after` in #58 |
| R14 | Bereitschaftsfilter (W1) unterdrückt `craft.standby` auch dann, wenn `craft.job` nicht startbar ist | gering | gering | Filter nur, wenn `craft.job` ein positiver Kandidat ist; sonst bleibt `craft.standby` wählbar; Seeds-Test 1–36 |
| R15 | #51 ändert sich weiter (Zweig bewegt sich, Stand `e02c821`): Prädikate `closed_for_customer`/`unit_customers` werden umbenannt oder erweitert | mittel | mittel | Ausnahme in einer Hilfsfunktion `craft::has_commission_in`, an zwei Stellen eingehängt; vor Commit 5b gegen den gemergten Stand prüfen (11.1) |
| R16 | Buchung nach den Effekten (Variante b, O20) weicht von der Regel aus #49 ab und kann in anderen Systemen als Vorbild missverstanden werden | gering | mittel | in Notiz 0028 als begründete Ausnahme; `debug_assert` nur für Eigentümerkonten; Zähler `unpaid` im Report |
| R17 | Entscheidung O8 (Samstags-Halbschicht oder Notdienst) offen: ohne sie verletzen die Politiken „normal“ und „sparsam“ `RepairTime(72)` bei einer Meldung vor dem Wochenende (9.2) | sicher ohne Entscheidung | mittel | O8 vor Commit 6a entscheiden; Empfehlung Samstags-Halbschicht |

---

## 17. Offene Fragen

Jede Frage hat eine Empfehlung. **[Peter]** heißt: Das muss Peter entscheiden. Fragen ohne
Markierung entscheidet der Entwurf; sie stehen hier, damit sie sichtbar bleiben.

**Fragen an Peter** (Fassung 2):

| Nr. | Frage | Empfehlung |
|---|---|---|
| O3 **[Peter]** | Reaktionszeiten der drei Vermieter: 2 h / 8 h / 24 h? | ja; Haus C langsam passt zum Wärmeverlust; „nie“ nur per Szenario |
| O4 **[Peter]** | Festpreis bei Vergabe (Anfahrt 35 €, 48 €/h, Teil 8 €) oder Abrechnung nach tatsächlicher Dauer? | Festpreis: einfach, vor der Vergabe prüfbar, kein Zufall in der Buchung |
| O5 **[Peter]** | Wasser in der Notunterkunft für Bewohner ohne Wasserhahn? | ja; sonst ist `CriticalNeeds` am Wochenende nicht zu halten (8.2) |
| O6 **[Peter]** | #61 Q32 sieht einen PR je Issue vor. Für #54: ein Issue mit zwei PRs (2.8a Mechanik, 2.8b Verhalten), ein PR, oder zwei Issues? | ein Issue, zwei PRs (14): Der Verhaltens-PR bleibt klein und messbar. Bleibt Q32 hart, gilt derselbe Commit-Schnitt in einem PR |
| O7 **[Peter]** | „Bruchbude Haus C“: abgenutzte Startwerte in `mini.ron` (wirkt in jedem Lauf, verschiebt `mini_7_tage`) oder nur im Szenario `maengel_14_tage`? `a_flat_2` bekommt in beiden Fällen Werte über der Schwelle (2.5) | nur im Szenario: `mini_7_tage` bleibt die ruhige Grundlinie, der Zerfall ist in `maengel_14_tage` gezielt messbar (W7) |
| O8 **[Peter]** | Wochenendlücke: Mit einer ungünstigen Meldung vor dem Wochenende überschreiten die Politiken „normal“ (~75 h) und „sparsam“ (~91 h) `RepairTime(72)` allein durch das Wochenende (9.2). (a) Samstags-Halbschicht 07:30–12:30, (b) Notdienst mit Unterbrechung der Bereitschaft für `UrgentDefect`, (c) Grenze für sparsam lockern? | (a): ein zusätzlicher `ShiftDef` in `roles.ron` (2.3), keine neue Mechanik; schlimmster Fall dann ~70 h. (b) braucht einen Ereignisweg für Aufträge (später). (c) nicht: Die Grenze steht im Issue |
| O19 **[Peter]** | Fallen Objekte ohne Eigentümerkonto (Notunterkunft, Stadt) aus? | nein in #54: Ohne Eigentümer gibt es niemanden, der beauftragt; ein Ausfall bliebe ewig offen und träfe gerade den Rückfallweg (8). Mit einer Stadt-Politik (O10) kommt der Wurf dazu |
| O20 **[Peter]** | Reparaturbuchung: (b) nach den Effekten, Reparatur gilt auch ohne Geld, Zähler `unpaid`; (a) vor den Effekten, Reparatur scheitert ohne Geld (Regel aus #49) | (b): Der Handwerker hat die Arbeit getan; ein Scheitern ließe einen Mangel mit erledigter Arbeit offen. Bewusste, dokumentierte Ausnahme von #49 (Notiz 0028, R16) |

**Vom Entwurf entschieden:**

| Nr. | Frage | Entscheidung |
|---|---|---|
| O1 | Werkzeug und Ersatzteil: (a) Posten mit `CreateReason::Equipment`, (b) `RoleDef.equipment`, (c) Großhandel je Auftrag? | (a). Gesetzt durch #61 Q30 („Rollenausstattung“); keine Frage an Peter mehr (Kritik 2 K8) |
| O2 | Wer wird Handwerker? | Ein Arbeitsloser aus `a_flat_5`. Gesetzt durch #61 Q5; keine Frage an Peter mehr (K8) |
| O9 | Qualität gleichverteilt aus `AgentRng` oder fest? | gleichverteilt (`next_u64() % 1001`, 3.6); Fertigkeit folgt später |
| O10 | Wer meldet Mängel in der Notunterkunft (Stadt)? | niemand in #54 (O19); mit 2.10 oder #58 eine Stadt-Politik ergänzen |
| O11 | Behobene Defekte wie lange behalten? | 14 Tage (für #56); Zähler bleiben |
| O12 | Anfahrt ab `Underway` oder ab Ende von `craft.prepare`? | ab `Underway`; Unterschied 5–10 min |
| O13 | Backofen ausfallfähig? | nein in #54 (Profil 0, Betriebsthema #51) |
| O14 | Weg hinaus: allgemeine Regel `HouseholdOnly`+`Move` oder Sonderfall für Handwerker? | allgemein (1.9) |
| O15 | Startzustände gegen die Ausfallwelle streuen? | in #58, nicht in #54 |
| O16 | Eigener Slot `work` am Bett für die Reparatur? | Phase 3b; in M2 Slot `sleep` |
| O18 | Eigenes Konto für den Handwerksbetrieb statt Außenwelt? | nein in #54; Betrieb liegt in der Außenwelt (#61 Q5), Lohn als `CommuterWage` |

O17 (Zustandsstufen 70/40) entfällt: Die Stufen sind aus #54 gestrichen (Kritik 2 K3) und kommen,
wenn überhaupt, mit dem Monitor in Phase 3b.

---

## 18. Abgrenzung und Kritik am Entwurf

**Abgrenzung zu Nachbar-Issues.**

| Issue | bekommt von #54 | macht selbst |
|---|---|---|
| #55 (2.9 Mietvertrag) | `Defect.report` mit Einheit und Haushalt | Mietvertrag, Miete an Eigentümer |
| #56 (2.10 Zufriedenheit) | `Defects` offen und geschlossen mit `reported_at`/`fixed_at`; `ScenarioDef.owners` | Zufriedenheit, Minderung ab Tag 3, Szenarien „Vernachlässigter/Behobener Mangel“ |
| #57 (Gate Winter) | `ScenarioDef.objects`, `owners` | `heizungsausfall.ron` |
| #58 (56 Tage) | Kennzahlen, Befund Ausfallwelle | Streuung der Startzustände, Balancing |
| #60 (Monitor) | `MaintenanceEvents`, `condition()`, `oldest_open_minutes` | Ansichten, Zustandsstufen (aus #54 gestrichen, K3), Warnung nach drei Tagen |
| 5.3 (Selbstreparatur) | `MayModify` mit Rechten; Kiosk-Werkzeug [#51] | Mieter-Kleinreparatur |
| 5.5 (Spieler als Vermieter) | `Order`, `defect.order_repair`, `UrgentDefect`, Eigentümer-Arm in `ActorRights` | Meldung an und durch den Spieler |

**Kritik.**

- **Der Handwerker ist ein Pendler mit Umweg.** Vieles an ihm ist Content: Rolle, Werkstatt,
  Bereitschaft. Der eigentliche Mechanismus ist die Zuteilung. Das ist gewollt (Projektplan:
  „Rollen im Content“). Es macht aber die Bereitschaft zur häufigsten Aktion im Werktag eines
  einzigen Bewohners.
- **Der Rückfall beim Wasser ist eine Content-Krücke.** Eigentlich fehlt ein öffentlicher
  Trinkbrunnen oder Nachbarschaftshilfe. Die Notunterkunft ist der einzige Ort, der heute passt.
- **Meldungen ohne Spieler.** Der Spieler kann in M2 keine Mängel melden und keine bekommen. Die
  Kette ist nur zwischen NPC sichtbar, bis 5.5.
- **Die Wartezeit-Schätzung ist grob** (halbe Restdauer für `Underway`, keine Reisezeit je Ort).
  Bei einem Handwerker und wenigen Aufträgen reicht das. Bei mehreren Vierteln (Kopien) mit je
  einem Betrieb bleibt es richtig, weil jeder Betrieb nur sein Viertel bedient.
- **Ein Teil der Zahlen ist gerechnet.** Nutzungen je Tag, Ausfallzeitpunkte und
  Temperaturverlauf sind aus Formeln abgeleitet. Die Messung in Commit 3 (Nutzungen) und Commit 8
  (Kausalkette) kann sie verschieben. Die Grenzen in 15.2 sind davon unabhängig.

---

## 19. Kritik und Entscheidung

Beide Kritiken wurden Punkt für Punkt am Code geprüft: Worktree `src-54` (5fdba7e), #51-Branch
`claude/betriebe-51` (Spitze `e02c821`, davor `3d663b2`, `c19a137`; nur gelesen), d51 und d52.
Nichts gebaut. Fassung 1 liegt als `design.v1.md` daneben.

„Angenommen“ heißt: Befund am Code bestätigt und in den genannten Abschnitten eingearbeitet.
Doppelte Punkte der beiden Kritiken stehen in einer Zeile.

### 19.1 Blocker

| Punkt | Befund geprüft | Entscheidung | Wo |
|---|---|---|---|
| K1-B1 = K2-B2 Rasterwache | ja: `Periodic` läuft in jedem Tick (`world.rs:131-171`), 120 Ticks je Minute (`city_core/src/time.rs`), `climate.rs:244` prüft selbst | **angenommen.** Erste Zeile `is_aligned(NEEDS_PERIOD)`, Slot über Ticks, auch „in der Schicht“ nur auf dem Raster; Test 8b mit Blockbeginn 07:32 und `Order` außerhalb des Rasters | 3.2, 10.2, 13.1 Nr. 8b |
| K1-B2 = K2-B1 `on_task_started` ohne Prüfung | ja: `start_candidate` kann scheitern (`ai.rs:2555-2580`), `fail(begun = false)` verwirft über `drop_task` (`execution.rs:1100-1117`) | **angenommen.** Haken nur bei den Ergebnissen wie #52; Invariante `Underway ⇒ CurrentTask craft.job` in Schritt 3, sonst `debug_assert` und `Queued`; Tests `underway_always_has_craft_job`, `start_failure_after_assignment_keeps_assigned` | 6.4, 3.2, 7.4, 13.2 |

### 19.2 Kritik 1, wichtig und klein

| Punkt | Befund geprüft | Entscheidung | Wo |
|---|---|---|---|
| I1 `Assigned` ohne Ausgang | ja | **angenommen, mit Abweichung.** Ablauf bei Blockende, Nicht-mehr-Handwerker, 60 min (`assign_timeout_minutes`); Zähler `assign_expired`, Ereignis `Requeued`. Ein `Timeout` zählt als Versuch, damit ein nie startbarer Auftrag nach drei Stunden aufgegeben wird und die FIFO nicht blockiert (Test `never_startable_job_gives_up_after_timeouts`). **Abweichung:** `job_places` gelten schon ab `Assigned`, nicht erst ab `Underway`, weil `estimate_step` die Route in die Wohnung sonst nicht findet und `craft.job` nie Kandidat würde. Die Gefahr aus I6 löst die Kandidatensuche | 1.5, 1.9, 3.2, 6.3, 13.2 |
| I2 Abbruchmalus sperrt `craft.job` | ja: Malus 1000 für 2 h an der Task-ID, `execution.rs:345-365` | **angenommen, erste Möglichkeit.** `assign_jobs` überspringt Handwerker mit laufendem `craft.job`-Malus; der Malus wirkt als Rückstellung. Die zweite Möglichkeit (kein Malus) ist verworfen, siehe W1. Test `requeue_on_task_abort` | 6.3, 7.3, 13.2, R13 |
| I3 Aufträge bleiben bei „anders heil“ | ja | **angenommen.** `on_repaired(Option<AgentId>)` behandelt jeden Status; ohne passenden Handwerker Storno ohne Kosten (`stale_cancelled`); `assign_jobs` verwirft wartende Aufträge an heilen Objekten | 6.6, 6.3, 7.4 |
| I4 verwaister Auftrag bei Wegzug | ja: `despawn_agent` ruft weder `drop_task` noch `abort_task` (`world.rs:300-365`) | **angenommen.** `on_agent_removed` storniert auch Aufträge mit `JobOrigin::Task(agent)` nach 7.2, vor `close_household_account`; Zahler ohne Konto → Storno ohne Kosten; Test `orderer_moves_away_cancels_job` | 7.3, 11.2 |
| I5 Buchungsreihenfolge | ja: #49-Reihenfolge `objects.rs:494-496`, `:562-570` | **angenommen, Variante b** (O20 **[Peter]**). Reihenfolge bleibt; `debug_assert` nur für Eigentümerkonten; `unpaid`/`call_out_unpaid` gehasht mit Ereignis `Unpaid`; Ausnahme in Notiz 0028. Variante a verworfen: Eine Reparatur, die der Handwerker getan hat, würde verworfen und der Mangel bliebe offen | 6.6, 7.2, 12, 17, R16 |
| I6 `job_places` öffnet die Wohnung für Aktivitäten | ja: `unlocked_places` vor `purpose` (Branch `district.rs:1026-1031`), Kandidatensuche `ai.rs:1150-1255` | **angenommen, zweite Möglichkeit.** Die implizite Kandidatensuche überspringt Orte, die nur über `job_places` zugänglich sind (`job_only`). Die erste Möglichkeit (Activity nur am Objektort) ist verworfen, weil Sofa und Fernseher im selben Raum wie Heizung oder Hahn stehen können. Test `craftsman_no_activity_in_foreign_flat` | 1.9, 13.2 |
| I7 = K2-W2 Ladenschluss räumt den Handwerker | ja: `closed_for_customer`, `unit_customers`, `close_shop`, `must_leave`, `hold_staff`, Vorabbruch `execution.rs:915-945` (Branch) | **angenommen.** Ausnahme `craft::has_commission_in` in `closed_for_customer` und `unit_customers`; damit greifen `close_shop`, `must_leave`, Vorabbruch und `hold_staff` nicht. Die Alternative (Zuteilung nur bei offenem Fenster) ist verworfen: Ein Fenster schließt auch ohne Personal, die Reparatur hängt nicht an Öffnungszeiten. Test `repair_in_shop_survives_closing`; 11.1 auf `e02c821` | 7.3, 11.1, 13.2, R15 |
| I8 = K2-W5 (Lohn) | ja: `roles.rs` `from_euros`, Pendler 640 | **angenommen.** `weekly_wage: 600`, echtes `RoleDef`/`ShiftDef`-Format; Test `craftsman_wage_is_600_euros` | 2.3, 13.2 |
| I9 = K2-W3 #52 falsch zitiert | ja: d52 `toilet`, `shower`; `home_lacking` nur `ShelterNeeds` | **angenommen.** `[toilet, shower, water]`; 8.1–8.5 und 11.2 berichtigt; Test `broken_faucet_lacks_only_water` | 8, 11.2 |
| I10 Stadtobjekte fallen aus | ja: Stadt hat kein Konto (`economy.rs:560`) | **angenommen.** Ohne Eigentümerkonto kein `wear_rng`, kein Ausfall (O19 **[Peter]**, Empfehlung so); Verschleiß bleibt sichtbar; Test `city_objects_never_fail` | 1.1, 1.3, 3.3, 4.1, R11 |
| I11 `RepairTime` hängt an verfallenden Daten | ja | **angenommen.** `reported_fixes` und `reaction_max_ticks` je Typ gehasht; Mittel über `reported_fixes`; `RepairTime` täglich im Headless geprüft (auch über offene Defekte), nicht am Laufende über `closed` | 1.4, 9.1, 9.2 |
| M1 = K2-K2 Ausfall in `advance_interactions` | ja: `objects.rs:485-575` | **angenommen.** Prüfung `applies_once`; Flag sofort am `state`; kein `settle_queues` in `advance_interactions` | 3.1 |
| M2 `Wait` wird abgefragt | ja: `execution.rs:1664-1680` | **angenommen.** Text in 3.4 und 6.6 berichtigt; R4 und 6.4 ohne „Bewohner kocht am kaputten Herd“ | 3.4, 6.4, 6.6, R4 |
| M3 Warenmodell | ja: `ItemStatus::Owned`, `ActorGoods { household, held }`, `pantry.put_away` [#52] | **angenommen.** Namen berichtigt; Ladeprüfung 2.8 Regel 8: Ausrüstungswaren ohne `pantry`- oder Verzehr-Tags | 1.7, 2.8, 6.5 |
| M4 Objekt-RNG | ja: `from_type` ohne RNG; `failure_scale` ist `f32` | **angenommen.** `let Some(rng) … else return false`; Rundungsregel und Ladeprüfung „ganzzahlig, ≥ 1“ | 1.2, 2.8, 3.3 |
| M5 Qualitätszug | ja: nur `rand_chacha 0.10`, `random_minutes` | **angenommen.** `next_u64() % 1001`, Rechnung in Tausendsteln | 3.6 |
| M6 Namen und Pfade | ja | **angenommen.** `docs/decisions/0028-…`, `AbstractPlaceDef`, `PortalDef`, `a_flat_2_bed` | 2.5, 12 |
| M7 `CraftCatalog.staff` | ja | **angenommen.** In `indexes_match_rebuild` | 6.1, 13.2 |
| M8 Abbruch und Reparaturende im selben Tick | ja: `advance_tasks` vor `advance_interactions` | **angenommen als Festhalten.** Verhalten bleibt (Anfahrt gebucht, Reparatur verworfen), deterministisch; Test `cancel_in_repair_end_tick`. Ein Vorziehen der Reparatur in `cancel_order` wäre ein Sonderweg ohne Nutzen | 6.6, 13.2 |
| M9 `avoided` verliert gegen `job_places` | ja: Branch `district.rs:1026-1031` | **angenommen.** Zähler `requeued_unreachable`; Schleifen begrenzt durch Malus-Backoff (I2) und drei Versuche | 1.5, 1.9, 7.3 |
| M10 `Order` ohne Haushalt | ja | **angenommen.** `ContractFailed`, in der Schätzung nicht anwendbar | 7.1 |

### 19.3 Kritik 2, wichtig und klein

| Punkt | Befund geprüft | Entscheidung | Wo |
|---|---|---|---|
| W1 `craft.job` schlägt `craft.standby` nicht | ja: Auswahl unter den besten drei (`ai.rs:119-122`, `:2287-2311`), Wegkosten `ai.rs:97` | **angenommen, teilweise.** Filter: Ist der Auftrag `Assigned` und `craft.job` ein Kandidat mit positivem Score, fällt `craft.standby` heraus. Test über Seeds 1–36. **Verworfen:** „Requeue ohne Malus“. Ohne Malus würde ein `Unreachable`-Auftrag alle 5 min neu zugeteilt und wieder abgebrochen (M9); der Malus ist die Rückstellung (I2) | 6.3, 13.2, R14 |
| W2 | siehe I7 | **angenommen** | 7.3, 11.1 |
| W3 | siehe I9; dazu `HouseholdChores`/`BenefitStats` und Abschnittsverweise | **angenommen** | 8, 10.1, 11.2 |
| W4 `Order` nicht testbar | ja: `BindingSource` nur `Home`/`BestPlaceOfType` | **angenommen.** Test-Task mit `Interact(bind)`, `Wait(ObjectFlag)`, `SubTask` als `test_support::order_task` festgeschrieben; 13.1 Nr. 5 und `order_estimate_uses_quote_not_timeout` nutzen ihn | 7.1, 13.1, 13.2, 13.3 |
| W5 Content-Format | ja: `interactions.ron`, `rules.rs` (`ChangeNeed` i32), `district.rs` (kein `portals`), `mini.ron:1094-1199` | **angenommen.** RON-Beispiele in 2.1–2.5 auf das echte Format; `interruptible: Priority(80)` (nur `Always`/`Priority` gibt es); `craft_bench` mit `price: 0` | 2.1–2.5 |
| W6 Profile von Toilette, Dusche, Ofen | ja: Issue-Text | **angenommen.** Profile 0, wie das Issue sagt; keine Frage an Peter nötig | 0, 2.1 |
| W7 kein Ausfall in Standardläufen | ja: frühester Ausfall Tag 21 | **angenommen.** Szenario `maengel_14_tage` mit vier Objekten knapp unter der Schwelle (IDs in `mini.ron` geprüft); Rechnung für #58 in 15.1; O7 **[Peter]** (Empfehlung: Szenario, nicht `mini.ron`) | 2.7, 15.1, 17 |
| W8 Wochenendlücke | ja: nachgerechnet | **angenommen.** Tabelle schlimmster Fälle in 9.2 (gewissenhaft ~69 h, normal ~75 h, sparsam ~91 h); O8 **[Peter]** (Empfehlung: Samstags-Halbschicht, dann ≤ 72 h); deterministischer Freitagsausfall je Politik im Test `friday_failure_repair_time_by_policy`, dazu zufällige Ausfälle in `maengel_14_tage` | 2.3, 9.2, 17, R17 |
| W9 Commit-Schnitt | ja | **angenommen.** 5a/5b/5c fest; `OwnerDirectory` in Commit 2 (braucht die RNG-Regel aus I10); `Defect`-Felder je Commit angehängt; `on_agent_removed` für den Handwerker in 5a (die Invariante braucht ihn), für den Auftraggeber in 5c; Startwerte als 6b; O6 gegen #61 Q32 begründet | 1.4, 13, 14 |
| K1 Lohn im 7-Tage-Lauf | ja: erster Zahltag Tag 7 08:00 | **angenommen.** | 15.1 |
| K2 | siehe M1 | **angenommen** | 3.1 |
| K3 Zustandsstufen | ja: „Nicht dazu“ im Issue | **angenommen.** `ConditionStage`, `stages`, Report-Spalte gestrichen; O17 entfällt | 1.2, 9.1, 17, 18 |
| K4 Ladeprüfung 3 | ja: `projektplan.md:640` | **angenommen.** Als vorläufig für M2 markiert, Verweis auf 5.3 | 2.8 |
| K5 `ShiftCalendar` | ja: gibt es nicht | **angenommen.** Definiert aus `RoleDef.shifts` ohne Streuung, in 1.12 | 6.1, 1.12 |
| K6 Laufzeit | teilweise | **Index angenommen:** `unreported` über `UnitIndex` (u32), nur Einheiten mit möglichem Melder. **Reihenfolge #88 angenommen:** in 14 geregelt. **Bereitschaft per `Interrupted` beenden verworfen:** Ohne Unterbrechung wartet ein Auftrag höchstens 40 min auf das Ende der Bereitschaft; eine Unterbrechung bräuchte einen Ereignisweg (O8). Bleibt die Zahl der Wahlen ein Problem, wird `craft.standby` länger (R6) | 1.4, 4.1, 14, R6 |
| K7 Kausalkette | ja | **angenommen.** Test mit `fail_object_for_test` um 01:00; `heizung_reparatur` nur für `RepairTime` | 2.7, 13.1 Nr. 3 |
| K8 O1, O2 schon entschieden | ja: `i61.md` Q5, Q30 | **angenommen.** Keine **[Peter]**-Fragen mehr | 2.5, 6.5, 17 |
| K9 Kühlschrank | ja: `pantry.store` wirkt `StoreGoods("food")` | **angenommen.** Begründung umformuliert; abgesichert durch Ladeprüfung 2.8 Regel 8 | 6.5 |
| K10 Snapshots | Auswahl der Snapshot-Agenten nicht nachgerechnet; gemeinsame Tram ohne Kapazitätsgrenze gelesen | **angenommen.** Begründung vorbereitet, Prüfung in Commit 6a | 13.0, 15.1 |
| K11 `HouseholdOnly`+`Move` statt längerer Freigabe | ja | **verworfen.** Auch mit Freigabe bis Taskende bleibt der Fall, dass ein Auftrag storniert oder neu eingereiht wird, während der Handwerker in der Wohnung steht: Dann ist `job_places` sofort leer, und er käme ohne die Regel nicht hinaus. Die Regel bleibt eng (nur `Move`, nur innerhalb der Einheit, nur wer drin ist). Der zusätzliche Test mit `must_leave`/`shop.leave` aus #51 ist **angenommen** (`household_only_move_with_shop_leave`) | 1.9, 13.2 |

### 19.4 Was bleibt

Beide Kritiken nennen dieselben tragenden Teile als gut. Fassung 2 ändert an ihnen nichts:

- Zustand in Tausendsteln, Ausfallwurf ganzzahlig in ppm, kein Wurf über der Schwelle;
- ein RNG je Objekt mit eigenem Strom, im Hash über `word_pos`;
- Tagesverschleiß in 16 Slots ab 04:00 ohne neuen Term in `next_event_tick`, jetzt mit Wache;
- Startausfall über denselben Weg wie ein Laufzeitausfall;
- Defekt als Datensatz, Meldung als Feld, Meldung in `apply_pick` mit frühem Ausstieg;
- Eigentümer als Regel, gemeinsames `place_order`, Deckungsprüfung, Verschiebung;
- `Order` endet mit der Vergabe, `CancelOrder` nur für eigene Aufträge, Anfahrt ab `Underway`;
- `cancel_order` entfernt den Auftrag vor dem Abbruch des Handwerkers;
- `MayModify` ausgewertet, Reparaturen keine impliziten Kandidaten;
- `craft.job` beginnt in der Werkstatt (Pflicht-Term), Ausrüstung als echte Posten;
- Festpreis bei der Vergabe, `committed` als Reservierung;
- Rückfall Wasser als Content, Commit 2 als reiner Formatwechsel mit CSV-Gate;
- Messung auf Seeds 1–36 mit harten Grenzen; R1 wird nicht über eine gelockerte Grenze gelöst.

### 19.5 Fragen an Peter (Stand Fassung 2)

O3, O4, O5, O6, O7, O8, O19, O20, je mit Empfehlung in 17. Zeitpunkt: O19 vor Commit 2 (dort
entsteht der Objekt-RNG nach dieser Regel), O3, O4 und O20 vor Commit 5a, O6 vor dem ersten PR,
O5 vor Commit 7, O7 und O8 vor Commit 6a.


## 20. Entscheidungen von Peter (2026-12-16)

Peter hat alle Empfehlungen übernommen:

- O3: Die Vermieter reagieren nach 2 h, 8 h und 24 h (Haus C langsam).
- O4: Festpreis bei der Vergabe (Anfahrt 35 €, 48 €/h, Teil 8 €).
- O5: Wasser in der Notunterkunft (`[toilet, shower, water]` in `shelter_bath.stay` und `shelter_dorm.pass`).
- O6: Ein Issue, zwei PRs: 2.8a Mechanik (Commits 1–5c) und 2.8b Verhalten (Commits 6a–9).
- O7: Abgenutzte Startwerte nur im Szenario `maengel_14_tage`; mini_7_tage bleibt die Grundlinie, `a_flat_2` bekommt die Werte aus Commit 6b.
- O8: Samstags-Halbschicht 07:30–12:30 für den Handwerker (ein zusätzlicher ShiftDef).
- O19: Objekte ohne Eigentümerkonto fallen in #54 nicht aus.
- O20: Die Reparatur bucht nach den Effekten (Variante b) und zählt `unpaid`; die Ausnahme wird in Notiz 0028 dokumentiert.

**Nachtrag 2.8b (2026-12-18), technische Festlegungen:**

- Wartende an einer ausgefallenen Theke brechen mit `ContractFailed` ab (bestehender Weg aus #48),
  nicht mit `ObjectBroken` (3.1, Test 2a). Notiz 0028.
- `craft.prepare` und `craft.report` werben mit nichts (`advertises: {}` statt Pflicht 10, 2.2);
  sie sind nur Schritte von `craft.job` (c086ea5).
