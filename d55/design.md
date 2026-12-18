# Entwurf #55 (2.9): Mietverträge, wöchentliche Miete, Mahnwesen bis Räumung, NPC-Eigentümer als Vermieter

**Fassung 2** (2026-12-17). Sie arbeitet die Prüfung von Fassung 1 ein; was sich geändert hat und
warum, steht in Abschnitt 20. Geänderte Stellen sind im Text mit **[F2]** markiert.

**Stand des Codes:** Worktree `src-65`, detached auf main `b2a8c00`. Darin sind #51 (Betriebe,
`85adaa5`, PR #98) und #52 (Haushalt, Vorrat, Tafel, Notunterkunft, `b2a8c00`, PR #102) gemergt.
Gelesen wurde nur. Es gab keinen Build und keinen Test, weil die Kerne für die Messungen von #88
belegt sind.

**Vorausgesetzter Entwurf.** #54 (2.8) wird **vor** #55 umgesetzt und gilt hier als umgesetzt.
Grundlage ist `d54/design.md` in Fassung 2 mit Peters Entscheidungen vom 2026-12-16 (§20).
Stellen aus #54 sind mit **[#54 E §x]** zitiert. Ändert sich #54 bei der Umsetzung, ist die
betroffene Stelle hier mit **[#54]** markiert; Abschnitt 11 listet alle.

**Grundlagen.**

- Issue #55. Es hat keine Kommentare (Stand 2026-12-17).
- Fragen aus #61: Q1 (Wohnkostenanteil), Q2 (Haushaltskasse), Q3 (Rundung), Q4 (Eigentümer als
  Regel), Q9 (Nebenkosten), Q10 (keine Gewerbemiete), Q11 (Kaution und Wegzug), Q12 (Kaltmiete je
  Wohnung), Q13 (Geldsenke), Q14 (Grundbedarf-Rest), Q15 (erste Fälligkeit) und Q34
  (Szenario-Felder).
- Der Projektplan:
  - „Geldflüsse“ (`projektplan.md:385-410`), darin Miete und Nebenkosten (`:399-400`);
  - „Mietverträge“ (`:412-419`);
  - „Mahnwesen und Zahlungsunfähigkeit von Mietern“ (`:458-463`);
  - „Zuzug, Bewerber und Auszug“ (`:465-478`);
  - die Randfälle (`:1027`);
  - die Balancing-Ziele, darin „Wochenmiete der Startwohnung ≈ zwei Arbeitstage Aushilfslohn“
    (`:158`);
  - der Speicherstand (`:1410`, `:1420`).
- Der Umsetzungsplan: M2, Zeile 2.9 (`umsetzungsplan-mvp.md:246`) und das Gate (`:254-257`).
- Die Notizen 0008, 0009, 0011, 0017, 0019, 0021, 0026 und 0027.

**Nummer der Notiz.** Die Notiz zu #55 ist **0031**
(`docs/decisions/0031-mietvertraege-mahnwesen-raeumung.md`). 0028 gehört zu #54, 0029 zu #88 und
0030 zu #65. Die letzte Notiz im Repo ist 0027.

**„Hausverwaltung“.** Das Wort steht in `d54/design.md` nicht. Gemeint ist die
**Eigentümer-Regel** aus #54, also NPC-Eigentümer als Konto mit Politik (`OwnerDirectory`,
`OwnerPolicies` [#54 E §1.6, §5]). Sie ist die Hausverwaltung des MVP: Sie vergibt Reparaturen.
#55 macht dieselben Eigentümer zu Vermietern: Sie nehmen Miete ein und mahnen. Eine **externe
Hausverwaltung** als Außenwelt-Akteur (`projektplan.md:382`, `:1514`) gibt es in M2 nicht.

**Gerechnet, nicht gemessen.** Gerechnet sind alle Aussagen zu Mieten, Kassenständen,
Wochensalden, Zeitpunkten der Mahnkette und Verhaltensänderungen (1.3, 3, 15). Grundlage sind die
Content-Werte und die Formeln im Code. Gemessen wird erst in der Umsetzung (15.2).

**Markierung.** **[Peter]** heißt: Das muss Peter entscheiden (Spielgefühl, Regel oder Notiz).
Jede solche Frage steht in Abschnitt 17 mit Optionen und Empfehlung.

---

## Vorbemerkungen aus dem Lesen des Codes (Ist-Stand)

- **`ContractId` gibt es schon, aber ungenutzt.**
  - `stable_id!(ContractId, "contract")` steht in `city_core/src/ids.rs:49-53`, mit dem Kommentar
    „Mietvertrag, Arbeitsvertrag oder Auftrag“. Exportiert in `city_core/src/lib.rs:18`.
  - Kein Crate benutzt den Typ. #54 legt für Aufträge eine eigene `JobId` an [#54 E §1.5].
- **`FlowCategory::Utilities` und `MovingAway` gibt es schon** (`city_core/src/money.rs:157`,
  `:159`; `as_str` „versorger“ und „wegzug“, `:172-173`). `Utilities` wird bisher nur in Tests
  gebucht **[F2]**: `every_booking_kind_is_accepted_and_conserved` (`economy/tests.rs:134`),
  `:167`, `inflows_are_booked_before_debits` (`:462-502`, Abfluss geprüft in `:502`), `:640-661`
  und `weekly_debit_reaches_the_queue` (`tasks/tests.rs:2616`). Der Content bucht es nie.
- **`StandingOrders` taugt nicht für die Miete.**
  - Ein Dauerauftrag hat einen festen Betrag (`economy.rs:486-491`).
  - `Ledger::transfer` bucht ganz oder gar nicht (`economy.rs:203-274`). Eine Teilabbuchung bis zum
    Grundbedarf-Rest geht damit nicht.
  - Der Content legt keinen Dauerauftrag an. Benutzt werden sie nur in Tests
    (`economy/tests.rs:455`, `tasks/tests.rs:2616`).
  - Notiz 0019 sagt: „Miete (2.9) baut darauf auf.“ #55 weicht davon ab (E5 in 17.2, Notiz 0031).
- **Der Wochentakt** `weekly_payments` (`economy.rs:830-945`):
  - Er bucht erst Löhne, Renten und Sozialleistung je Haushalt nach `HouseholdId`, dann die
    Daueraufträge (`:894-906`).
  - Er markiert belastete Kassen mit `goods::funds_changed` (`goods.rs:2051-2071`) und schließt die
    Schlangen mit `settle_queues` ab (`:944`). Ohne das schlüge die Prüfung in `SimWorld::step`
    fehl (`world.rs:807-813`). Jedes neue System, das Kassen belastet, muss dasselbe tun.
  - Die Sozialleistung ist eine Aufstockung hinter einer Schwelle: Liegt das Einkommen unter
    `income_threshold_per_member × n`, gibt es `basic_need_per_member × n − Einkommen`
    (`:881-891`).
  - Der Kommentar in `SocialBenefitDef` kündigt den Wohnkostenanteil für 2.9 an
    (`city_content/src/balance.rs:257-258`), ebenso `balance.ron` (`content/balance.ron:26-30`).
- **Zahltag** ist Montag 08:00 (`PAYDAY_OFFSET_TICKS`, `economy.rs:49`; `payday_week`,
  `:634-640`). Der erste Zahltag ist Tag 7 (`first_payment_week: 1`, `balance.rs:277-291`).
  `mini_7_tage` endet also vor der ersten Miete.
- **Konten** (`economy.rs:58-101`):
  - `AccountId` hat die Varianten `Household`, `Business`, `Owner`, `Person`. Der Kommentar sagt
    „nur anhängen“; die Hash-Kennungen sind 0–3 (`:82-101`).
  - `plan_accounts` legt je Eigentümer außer `city` ein Konto an (`:581-632`, `CITY_OWNER`
    `:566`), mit 10 000 € Startguthaben (`balance.ron:16-20`) und ohne Dispo.
  - Eigentümer in `mini`: `landlord_a` (Haus A, `mini.ron:13`), `landlord_b` (`:337`),
    `landlord_c` (`:690`), `bakery_owner` (`:868`), `kiosk_owner` (`:941`) und `city` (`:997`).
- **Wohnungen in `mini`.** Gerechnet aus den `GridRect` (`district.rs:36-41`, Raster 0,5 m,
  `:20`):

  | Einheit | Eigentümer | Fläche | Belegung |
  |---|---|---|---|
  | `a_flat_1`, `a_flat_3` … `a_flat_6` | `landlord_a` | je 96 m² | NPC-Haushalte |
  | `a_flat_2` | `landlord_a` | 71 m² | `Player` (`mini.ron:105-108`) |
  | `b_flat_1` … `b_flat_6` | `landlord_b` | je 96 m² | NPC-Haushalte |
  | `c_flat_1`, `c_flat_2` | `landlord_c` | je 96 m² | NPC-Haushalte |
  | `c_flat_3` | `landlord_c` | 96 m² | `Vacant` (`mini.ron:817-820`) |
  | `bakery`, `kiosk`, `estate_agency` | `bakery_owner`, `kiosk_owner`, `landlord_b` | 128, 70, 96 m² | Läden |

  Das sind 13 NPC-Haushalte, also 13 Verträge. Alle NPC-Wohnungen haben dieselbe Fläche. Ohne
  Feld `rent` an der Einheit sind alle Mieten gleich.
- **Startwerte je Wohnung gibt es schon** (#52): `UnitDef.start: HouseholdStartDef { balance,
  pantry_per_member }` (`district.rs:279-304`, Kommentar „gemeinsam mit 2.9/#55“) und im
  Szenario `households: { "<einheit>": HouseholdOverride }` (`scenario.rs:37-60`), angewandt vor
  `copy_district` (`:130-135`). Ein Einkommen als Betrag im Szenario hat Peter in #52 abgelehnt
  (Notiz 0027, O7).
- **`despawn_agent`** (`world.rs:324-401`):
  - Es gibt Reservierung, Slot, Warteplatz, Rufe und Joint frei und gibt unbezahlte Ware zurück.
    Der letzte Bewohner löst den Haushalt auf. `close_household_account` bucht dann das
    Restguthaben als „Wegzug“ (`:403-424`), und `depart_with` nimmt Tasche und Kühlschrank mit
    (`goods.rs:2010-2048`).
  - Laufende Tasks bricht es **nicht** ab, und es führt keine Kompensationen aus. Das stellte auch
    #54 fest [#54 E §19.2 I4].
  - Es ist eine Methode von `SimWorld` (`&mut self`). Ein System in `Periodic` hat nur
    `&mut World`.
- **`abort_task`** (`execution.rs:1553-1597`) führt die Kompensationen aus, vergibt den Malus nach
  `AbortReason::penalizes` (`:351-365`) und ruft `drop_task` (`:1352-1381`). Es ist `pub(crate)`
  und braucht `&mut World`.
- **`AbortReason`** hat feste Hash-Kennungen 0–10 (`execution.rs:269-316`). #54 hängt
  `OrderCancelled` mit 11 an [#54 E §1.12].
- **Haushaltsaufgaben beim Wegzug** (#52): `household::on_agent_removed`
  (`household.rs:1570-1598`) verteilt die Aufgabe eines Weggezogenen neu, wenn der Haushalt
  weiterbesteht. Ziehen alle Mitglieder nacheinander aus, würde also an jedes noch Bleibende neu
  verteilt (Zähler `aufgaben_neu_verteilt`, gehasht).
  - **[F2] Zweiter Weg über den Abbruch:** `abort_task` → `drop_task` (`execution.rs:1352ff`) →
    `household::on_task_dropped` (`household.rs:1514-1531`) → `release` →
    `exclude_and_reassign` (`:1556`) → `reassign` (`:1253-1310`). `reassign` setzt
    `chore.reassigned += 1` und `counters.reassigned` bzw. `counters.opened` (`:1299-1306`), beides
    gehasht. Das trifft jeden Abbruch einer Haushaltsaufgabe `InProgress`, solange der
    Tagesdatensatz des Haushalts besteht. `release` kehrt sofort zurück, wenn
    `in_progress_by` keinen Datensatz findet (`:1541`).
- **Der Satz `Periodic` läuft in jedem Tick** (`world.rs:173-188`). Jedes System prüft seine Zeit
  selbst. `household_tick` hat die Rasterwache `is_aligned(NEEDS_PERIOD)`
  (`household.rs:1073-1075`). Das 5-Minuten-Raster steht in `PERIODIC_TICKS`
  (`scheduler.rs:157-166`). `next_event_tick` faltet es ein (`world.rs:862-881`), der
  Ereignissprung besucht also jeden Rastertick.
- **Tafel-Schwelle** 50 € je Mitglied auf den Kassenstand (`balance.ron:141`,
  `household.rs:63-77`). Notiz 0027 vermerkt: „2.9 muss die Tafel-Schwelle gegen die Miete
  prüfen.“ Das geschieht in 1.3 und 3.4.
- **Der Report** (`city_headless/src/lib.rs`):
  - `residents_of` legt die Bewohner einmal beim Start fest (`:667-698`).
  - `check_attendance` prüft jede Schicht jedes dieser Bewohner über alle Tage (`:1850-1923`).
    Ein geräumter Erwerbstätiger verletzte also `ShiftAttendance` an jedem Tag danach.
  - `money_metrics` zählt für Minimum und Median nur bestehende Haushalte (`:1671-1706`).
  - `account_key` hat einen Rückfall-Arm (`:1163-1168`). Eine neue Kontoart bricht dort nichts.
- **`city_save`** ist nur der Umschlag: Kopf und MessagePack eines generischen `T`
  (`city_save/src/lib.rs:1-80`). Es gibt keinen Sim-Zustand darin.
- **Tests, die feste Geldwerte am Zahltag oder beim Wegzug prüfen** (vollständige Liste in 13.0,
  **[F2]** ergänzt):
  - `populate_opens_accounts` (`economy/tests.rs:263-322`): Zahl der Konten und
    `total_opening`;
  - `weekly_wages_reach_every_household` (`:328-436`): Kassendifferenz = Einkommen +
    Sozialleistung und „bis zum nächsten Zahltag nur Ströme der Betriebe“;
  - `inflows_are_booked_before_debits` (`:444-520`): läuft bis Tag 7 08:00 + 1, prüft
    „Abbuchungen zuletzt“, `outflow(Utilities) == income` und die Kasse von `greedy`;
  - `members_override_removes_income` (`:943-970`): Kassendifferenz == Sozialleistung, über
    `pay_on_day_seven` (`:792-795`, nur `weekly_payments`);
  - `leaving_household_books_moving_away` (`:764-785`): Abfluss „Wegzug“ == Restguthaben;
  - `money_conservation_reports_day_and_amount` (`city_headless/src/tests.rs:573-640`): Abflüsse
    am Zahltag nur „grosshandel“.
- **Die CSV des Reports** enthält je Tag die Zeilen `hash` (`city_headless/src/lib.rs:402`) und
  `geldmenge_cent` = `Ledger::total_balance()` (`:444`, `:1695-1696`). Jede Änderung am Hash und
  jedes neue Konto mit Startguthaben ändert also die CSV **[F2]**.
- **CI** ruft den Determinismus-Check als `--check-determinism --days 3` ohne Szenario auf
  (`.github/workflows/ci.yml:58`). Das erreicht keinen Zahltag **[F2]**.

---

## 0. Ziele und Nicht-Ziele

**Ziele**

- **Mietvertrag als Datenobjekt** mit `ContractId`.
  - Felder: Einheit, Mieter (Haushalt), Vermieter (Eigentümerkonto), Kaltmiete und
    Nebenkostenpauschale je Woche, Kaution, Beginn, Rückstand, Mahnstufe, Status.
  - Offene Mängel werden über die Einheit aus `Defects` [#54] gelesen, nicht im Vertrag gespeichert
    (E2).
  - Im Hash, nach `ContractId` sortiert.
- **Entstehung beim Bevölkern.** Jeder NPC-Haushalt bekommt einen Vertrag mit dem Eigentümer des
  Gebäudes. Die ID ist stabil aus Viertel und Wohnung abgeleitet (Notiz 0011, E1).
  - Kaltmiete: `UnitDef.rent` oder Fläche mal Grundpreis aus `balance.ron`.
  - Die Kaution liegt ab Start auf einem eigenen Kautionskonto je Vertrag
    (`AccountId::RentDeposit`, **[F2]** umbenannt wegen Pfand aus #79). Sie ist Startguthaben
    dieses Kontos, die Erhaltung gilt also.
- **Zahlung Montag 08:00** aus der Haushaltskasse an das Eigentümerkonto, nur bis zum
  Grundbedarf-Rest. Der Rest wird Rückstand.
- **Nebenkosten** gehen als Außenwelt-Abfluss an den Versorger. Empfehlung **[Peter] O2:** Der
  Mieter zahlt die Bruttomiete an den Eigentümer, der Eigentümer führt die Pauschale ab.
- **Nachzahlung im Tagestakt** um 08:00, sobald die Kasse über dem Grundbedarf-Rest liegt.
- **Platz für die Minderung** aus 2.10 im Betrag (`Charge.reduction`, in #55 immer 0).
- **Wohnkostenanteil der Sozialleistung** bis zu einer Obergrenze, als eigener Zufluss
  (`FlowCategory::HousingBenefit`). Regel: **[Peter] O3**.
- **Mahnwesen** mit Fristen auf dem 08:00-Takt: Mahnung (+1 Tag), zweite Mahnung mit 5 % Gebühr
  (+7), Kündigung (+14), Räumung (Kündigung +7). Wer vor der Kündigung alles zahlt, beendet den
  Vorgang.
- **Auszug in die Außenwelt** als gemeinsame Funktion für 2.9 und 2.10:
  - zuerst den Tagesdatensatz der Haushaltsaufgaben entfernen, dann Tasks abbrechen, mit
    Kompensationen **[F2]**;
  - die Kaution gegen den Rückstand verrechnen;
  - den Vertrag beenden;
  - alle Mitglieder entfernen, das Restguthaben geht als „Wegzug“ hinaus.
  - **[F2]** Löst sich ein Haushalt ohne `move_out` auf (`despawn_agent` des letzten Mitglieds),
    beendet ein Haken den Vertrag mit derselben Kautionsabrechnung (4.4).
- **Ereignisse** (Belastung, Zahlung, Mahnung, Kündigung, Räumung, Auszug) als Ringpuffer
  `RentEvents`, außerhalb des Hashes.
- **Szenario „Zahlungsunfähiger Mieter“** (`scenarios/zahlungsunfaehiger_mieter.ron`, 30 Tage) mit
  dem Schalter „kein Wohnkostenanteil“ je Wohnung.
- **Kennzahlen im Report:** gezahlte und verspätete Mieten, Rückstand und Mahnstufe je Vertrag,
  Mahnungen, Kündigungen, Räumungen, Gebühren, Forderungsausfall, Mieteinnahmen je Eigentümer,
  Leerstand, Wohnkostenanteil.
- **Hash und Ereignissprung:** Alle Zeitpunkte liegen auf 08:00, das System hat eine Rasterwache.
  `next_event_tick` bekommt keinen neuen Term (6).

**Nicht-Ziele**

- Aus dem Issue, „Nicht dazu“:
  - Mietvertrag und Mahnwesen des Spielers (4.1, 4.9). Die Spielerwohnung `a_flat_2` bekommt
    keinen Vertrag.
  - Marktmiete; Ratenzahlung und Eigenbedarf; Verschuldung als Status-Effekt; Zahlungsmoral.
  - Neuvermietung, Inserat und Bewerber (M5); Grundsteuer (5.2).
  - Mietminderung und Auszug wegen Unzufriedenheit (2.10, #56). #55 legt nur die Schnittstellen an
    (12).
- Gewerbemiete. Betriebe besitzen ihr Gebäude (#61 Q10), Läden bekommen keinen Vertrag.
- Eine externe Hausverwaltung, eine Kündigung durch den Mieter, Energiekosten nach Verbrauch
  (#61 Q9).
- Monitor-Ansichten. Die Vertragsansicht baut #60 aus `SimWorld::contracts()` und `RentEvents`.
- Ein Speicherstand (7.2).

---

## 1. Datenmodell

### 1.1 Vertrag (`crates/city_sim/src/rent.rs`, neu, im Hash)

```rust
/// Einheit eines Vertrags: "<viertel>/<einheit>", derselbe Schlüssel wie
/// `Defect.unit` [#54 E §1.4] und `RoomClimate::apartments`.
pub use crate::maintenance::UnitKey; // [#54]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractStatus {
    /// Läuft (0).
    Active,
    /// Vom Vermieter wegen Zahlungsverzugs gekündigt; Räumung zum
    /// Zeitpunkt `eviction_at` (1).
    Terminated { at: SimTime, eviction_at: SimTime },
    // #56 hängt an: NoticeByTenant { at, moves_out_at } (2)
}

/// Mahnstufe des laufenden Vorgangs. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DunningStage {
    #[default]
    None,           // 0
    Reminder,       // 1  Mahnung
    SecondReminder, // 2  zweite Mahnung mit Gebühr
    Terminated,     // 3  Kündigung
}

/// Warum ein Vertrag endet. Nur anhängen; feste Hash-Kennung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndCause {
    /// Räumung nach Kündigung wegen Zahlungsverzugs (0).
    Eviction,
    /// Haushalt hat sich ohne `move_out` aufgelöst: das letzte Mitglied
    /// wurde über `despawn_agent` entfernt (1, [F2], 4.4).
    Dissolved,
    // #56 hängt an: TenantNotice (2)
    // 4.10 hängt an: LayoutChanged (3), projektplan.md:1420
}

/// Eine wöchentliche Belastung. `total = cold - reduction + utilities`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Charge {
    pub due: SimTime,
    pub cold: Money,
    /// Mietminderung (2.10). In #55 immer 0 (12.1).
    pub reduction: Money,
    pub utilities: Money,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    pub id: ContractId,
    pub unit: UnitKey,
    /// Erster Raum der Wohnung (`Household.home`), für Indizes und Tests.
    pub home: PlaceId,
    pub tenant: HouseholdId,
    /// Eigentümerkonto `AccountId::Owner("<viertel>/<owner>")`.
    pub landlord: AccountId,
    /// Kaltmiete je Woche.
    pub cold_rent: Money,
    /// Nebenkostenpauschale je Woche.
    pub utilities: Money,
    /// Kaution (Vielfaches der Kaltmiete, O16). Sie liegt auf `AccountId::RentDeposit(id)`.
    pub deposit: Money,
    pub start: SimTime,
    /// Bekommt der Haushalt den Wohnkostenanteil (1.3)? Szenario-Schalter, O11.
    pub housing_benefit: bool,
    pub status: ContractStatus,
    /// Offener Betrag aus Belastungen und Gebühren.
    pub arrears: Money,
    /// Fälligkeit, seit der der laufende Vorgang besteht (immer 08:00);
    /// `None` ohne Rückstand.
    pub overdue_since: Option<SimTime>,
    pub dunning: DunningStage,
    /// Gebühr dieses Vorgangs schon erhoben?
    pub fee_charged: bool,
    /// Letzte Belastung, für #56 und den Report.
    pub last_charge: Option<Charge>,
    pub stats: ContractStats,
    /// Ende (nur in `Contracts::ended`).
    pub ended: Option<(SimTime, EndCause)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContractStats {
    pub charges: u32,
    /// Belastung im Fälligkeitstick voll gezahlt.
    pub on_time: u32,
    /// Belastung im Fälligkeitstick nicht voll gezahlt.
    pub late: u32,
    pub charged: Money,
    /// Gezahlt aus der Kasse (pünktlich und nachgezahlt).
    pub paid: Money,
    pub fees: Money,
    /// Mit der Kaution verrechnet.
    pub from_deposit: Money,
    /// Beim Ende abgeschrieben (Forderungsausfall).
    pub written_off: Money,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Contracts {
    /// Laufende und gekündigte Verträge.
    pub active: BTreeMap<ContractId, Contract>,
    /// Beendete Verträge, dauerhaft (E8).
    pub ended: BTreeMap<ContractId, Contract>,
    pub counters: RentCounters,
    // Abgeleitet, nicht gehasht (7.1):
    pub by_tenant: BTreeMap<HouseholdId, ContractId>,
    pub by_unit: BTreeMap<UnitKey, ContractId>,
}

/// Zähler im Hash. Je Eigentümer nach `AccountId`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RentCounters {
    /// Bruttomiete aus Kassen (pünktlich und nachgezahlt).
    pub received: BTreeMap<AccountId, Money>,
    /// An den Versorger abgeführte Nebenkosten (O2 Variante B).
    pub utilities_paid: BTreeMap<AccountId, Money>,
    /// Abgelehnte Abführungen (Eigentümer ohne Deckung, R6).
    pub utilities_unpaid: u64,
    pub reminders: u64,
    pub second_reminders: u64,
    pub terminations: u64,
    pub evictions: u64,
    /// Vorgänge, die vor der Kündigung durch volle Zahlung endeten.
    pub settled: u64,
    /// Verträge, die über `EndCause::Dissolved` endeten ([F2], 4.4).
    pub dissolved: u64,
}
```

- **[F2] Vollständig ab Commit 3.** Alle Typen und Felder dieses Abschnitts kommen samt
  `ContractStatus::Terminated`, `DunningStage`, `fee_charged`, `EndCause::Dissolved` und
  `BenefitStats.housing` (1.3) schon mit Commit 3 in den Hash, auch wenn sie erst ab Commit 4a–6b
  beschrieben werden. So ändert sich der Hash von `mini_7_tage` genau einmal (14).

- **Ein Datensatz je Vertrag.** Der Vorgang des Mahnwesens ist kein eigener Datensatz, sondern
  `overdue_since`, `dunning` und `fee_charged` im Vertrag. Ein Vertrag hat höchstens einen
  laufenden Vorgang.
- **Rückstand als eine Summe.** Teilzahlungen tilgen den ältesten Teil zuerst. Weil Belastungen
  nur am Montag 08:00 entstehen und die alten Rückstände im Takt **vor** der neuen Belastung
  bedient werden (2.2), reicht eine Summe. Eine Postenliste brauchte es erst für Raten (Nicht-Ziel).
- **Kein ECS-Bauteil `Tenancy`.** Haushalte sind keine Entitäten, sondern Einträge in
  `Households` (`population.rs:70-101`). Der Verweis Haushalt → Vertrag ist der abgeleitete Index
  `by_tenant`.
- **Hash-Kennungen:** `ContractStatus` 0–1, `DunningStage` 0–3, `EndCause` 0–1. Alle mit Kommentar
  „nur anhängen“.

### 1.2 Kautionskonto (`economy.rs`, angehängt)

```rust
pub enum AccountId {
    Household(HouseholdId), // 0
    Business(String),       // 1
    Owner(String),          // 2
    Person(AgentId),        // 3
    /// Mietkaution eines Mietvertrags (Issue #55). Das Konto entsteht mit
    /// dem Vertrag; die Kaution ist sein Startguthaben. Kein Dispo.
    RentDeposit(ContractId), // 4
}
// Display: "Kaution {id}"
```

- **[F2] Name.** `RentDeposit` statt `Deposit`: #79 belegt „Deposit“ für Pfand
  (`FlowCategory::Deposit`, „pfand“; `Expectation::DepositBacked`; Content `deposit.*`,
  `deposit_machine`, `projektplan.md:550`, `:850-922`). Der Anzeigetext bleibt „Kaution …“.

- **Ein Konto je Vertrag** (E7). Bei einem Sammelkonto je Viertel bräuchte es ein Unterbuch je
  Vertrag. Ein Konto je Vertrag hält die Kaution im Kontenbuch selbst prüfbar.
- **Wem gehört die Kaution?** Im Kontenbuch niemandem außer sich selbst. Das entspricht der
  Treuhand: Sie gehört dem Mieter und sichert den Vermieter. Sie zählt weder zum Minimum der
  Haushaltskassen noch zum Eigentümerstand.
- Nach dem Vertragsende steht das Konto mit Stand 0 im Buch, wie die Haushaltskasse nach dem
  Wegzug (Notiz 0019).

### 1.3 Geld (`city_core::money`, `economy.rs`, nur angehängt)

```rust
// city_core/src/money.rs
pub enum FlowCategory {
    // … CommuterWage, Pension, SocialBenefit, Wholesale, Utilities, MovingAway,
    // WalkInCustomers, [#54] CraftServices
    /// Wohnkostenanteil der Sozialleistung (Issue #55).
    HousingBenefit, // as_str "wohnkostenanteil"
}

// economy.rs
pub enum BookingPurpose {
    // … bis [#54] Repair, CallOut
    /// Bruttomiete aus der Haushaltskasse an den Vermieter; `late` bei
    /// Nachzahlung (Issue #55).
    Rent { contract: ContractId, late: bool },
    /// Nebenkostenpauschale vom Vermieter an den Versorger (O2 Variante B).
    Utilities { contract: ContractId },
    /// Wohnkostenanteil der Sozialleistung.
    HousingBenefit { contract: ContractId },
    /// Kaution an den Vermieter, verrechnet gegen den Rückstand.
    RentDepositSettlement { contract: ContractId },
    /// Rest der Kaution an die Haushaltskasse.
    RentDepositRefund { contract: ContractId },
}
```

**Wohnkostenanteil (Empfehlung zu [Peter] O3: stufenlose Aufstockung).** Im Wochentakt nach der
Grundbedarf-Aufstockung, je Haushalt mit laufendem Vertrag und `housing_benefit`. **[F2]**
Ausgenommen ist ein Vertrag, dessen Auszug im selben Tick fällig ist
(`contract.status.moves_out_at() ≤ now`): Die Miete dieser Woche wird nie belastet (2.2 Schritt
1), der Anteil ginge sonst sofort als „Wegzug“ hinaus. Dasselbe gilt für
`NoticeByTenant` aus #56, weil es über dieselbe Funktion läuft (12.3).

```text
B = basic_need_per_member × n            (Grundbedarf, wie bisher)
W = min(Bruttomiete dieser Woche, housing_cap_per_household)
U = max(0, Einkommen − B)                (Einkommen über dem Grundbedarf)
Wohnkostenanteil = max(0, W − U)
```

- Zusammen mit der bestehenden Aufstockung bekommt ein Haushalt unter der Schwelle
  `B + W − Einkommen`. Ein Haushalt mit Einkommen zwischen `B` und `B + W` bekommt `B + W −
  Einkommen`, darüber nichts. Es gibt keine Kante, an der ein Euro mehr Lohn weniger Geld bedeutet.
  Genau diese Kante hat Notiz 0019 für den Grundbedarf verworfen.
- Die Bruttomiete der Woche kommt aus derselben Funktion wie die Belastung
  (`rent::weekly_charge`, 2.2). Mit einer Minderung aus #56 deckt der Anteil also nur den
  geminderten Betrag.
- Gebucht wird als eigene Buchung `OutsideWorld(HousingBenefit) → Household` mit
  `BookingPurpose::HousingBenefit` (E6). Die bestehende Buchung `SocialBenefit` bleibt
  unverändert. Deshalb bleiben die 450 € Sozialleistung in „Ohne Geld“ gleich.
- `BenefitStats` bekommt das Feld `housing: BTreeMap<u64, BTreeSet<HouseholdId>>` (Bezieher je
  Zahltag, nur angenommene Buchungen), angehängt an `hash_into`. **[F2]** `hash_into` schreibt
  auch die Länge einer leeren Map (`economy.rs:537-547`). Das Feld ändert also den Hash jedes
  Laufs und kommt deshalb schon mit Commit 3 (1.1, 14).

**Rechnung für `mini`** (gerechnet). Annahmen: 1,50 €/m² Kaltmiete und 0,25 €/m² Nebenkosten je
Woche (O1), Rest 150 € je Mitglied (O4), Obergrenze 200 € je Haushalt (O3), Verbrauch etwa 55 €
je Mitglied und Woche. Den Verbrauch schätzt Notiz 0027: Die kleinste Kasse fiel in der ersten
Woche von 500 € auf 339 €. `a_flat_5` nach der Umbesetzung aus #54 [#54 E §2.5].

| Haushalt | Mitglieder | Einkommen/Woche | Grundbedarf | Wohnkostenanteil | zahlbar am Zahltag¹ | Saldo/Woche² |
|---|---|---|---|---|---|---|
| `a_flat_1` | Pendler ×2, arbeitslos | 1280 | – | 0 | K + 830 | +947 |
| `a_flat_3` | Rentner ×2 | 640 | – | 0 | K + 340 | +362 |
| `a_flat_4` | arbeitslos | 0 | 150 | 168 | K + 168 | +95 |
| `a_flat_5` | Bäcker, Pendler, Handwerker [#54], arbeitslos | 1800 | – | 0 | K + 1200 | +1412 |
| `a_flat_6` | Pendler, Rentner | 960 | – | 0 | K + 660 | +682 |
| `b_flat_1` | Verkäufer, Pendler, arbeitslos | 1160 | – | 0 | K + 710 | +827 |
| `b_flat_2` | Rentner | 320 | – | 0 | K + 170 | +97 |
| `b_flat_3` | Pendler ×2 | 1280 | – | 0 | K + 980 | +1002 |
| `b_flat_4` | Bäcker, Pendler, arbeitslos | 1200 | – | 0 | K + 750 | +867 |
| `b_flat_5` | Rentner ×2 | 640 | – | 0 | K + 340 | +362 |
| `b_flat_6` | Verkäufer, Pendler | 1160 | – | 0 | K + 860 | +882 |
| `c_flat_1` | Pendler ×2, arbeitslos | 1280 | – | 0 | K + 830 | +947 |
| `c_flat_2` | Rentner, arbeitslos | 320 | 0 (320 ≥ 300) | 148 | K + 168 | +190 |

¹ `K` ist die Kasse vor dem Zahltag (≥ 0). Zahlbar ist `Kasse + Zuflüsse − Rest`; gezahlt wird
voll, wenn das ≥ 168 € ist. ² Einkommen + Leistungen − 168 € Miete − Verbrauch.

- **Jeder Haushalt zahlt pünktlich**, auch bei `K = 0`. **[F2]** Das gilt nur unter zwei
  Bedingungen, die die Ladeprüfung als Warnung meldet (3.3, Regeln 7 und 8):
  `keep_per_member ≤ basic_need_per_member` und `housing_cap_per_household ≥` größte Bruttomiete
  einer NPC-Wohnung. Bei einem Bezieher ist zahlbar `B + W − keep × n`; nur mit `keep = B/n`
  und `W` = volle Bruttomiete reicht das genau. Knapp ist `b_flat_2`: Der Spielraum beträgt
  2 € (170 € zahlbar gegen 168 € Miete). Steigt die Miete um mehr als 2 € je Woche, braucht die
  Rentnerin den Wohnkostenanteil. Mit der stufenlosen Regel (O3 b) bekäme sie ihn automatisch.
- **Ohne die stufenlose Regel** (O3 a, Anteil nur für Bezieher des Grundbedarfs) bekäme
  `c_flat_2` nichts: zahlbar `K + 20`, Saldo +42 € je Woche. Das hält, aber knapp.
- **Tafel.** Nach der Miete bleibt mindestens der Rest von 150 € je Mitglied in der Kasse, also
  über der Tafel-Schwelle von 50 €. Bei Haushalten, deren Miete der Wohnkostenanteil ganz deckt,
  ist die Kasse **direkt nach dem Zahltag-Tick** gleich wie vor #55 (`a_flat_4`: `K + 318 − 168 =
  K + 150`). **[F2]** Danach gilt das nicht mehr: Die übrigen Haushalte zahlen Miete, ihre
  Aktionswahl verschiebt sich (15.1), und über Schlangen, Kiosk-Bestand und Tafel wirkt das auf
  die beiden Bezieher zurück. Im Szenario „Ohne Geld“ ändert sich also nicht nur der Hash (9.3).

### 1.4 Abgeleitete Ressourcen (nicht im Hash)

```rust
/// Regeln aus `balance.rent` und `balance.money.social_benefit`.
#[derive(Resource, Clone, Debug, Default)]
pub struct RentRules(pub RentBalance, pub Money /* housing_cap_per_household */);

/// Ringpuffer für Monitor, Report und Kausalketten-Test (Kappung 4096),
/// nach dem Muster von `TaskEvents` und `MaintenanceEvents` [#54 E §1.11].
#[derive(Resource, Default)]
pub struct RentEvents(pub VecDeque<RentEvent>, pub u64 /* dropped */);

pub struct RentEvent { pub at: SimTime, pub contract: ContractId, pub kind: RentEventKind }
pub enum RentEventKind {
    Charged { charge: Charge, paid: Money, arrears: Money },
    PaidLate { amount: Money, arrears: Money },
    Reminder { arrears: Money },
    SecondReminder { arrears: Money, fee: Money },
    Terminated { arrears: Money, eviction_at: SimTime },
    /// Vorgang durch volle Zahlung vor der Kündigung beendet.
    Settled,
    Evicted { arrears: Money, from_deposit: Money, refund: Money, written_off: Money },
    MovedOut { household: HouseholdId, members: Vec<AgentId>, cause: EndCause },
    UtilitiesUnpaid { amount: Money },
    /// [F2] Vertrag nach Auflösung ohne `move_out` beendet (4.4).
    Dissolved { arrears: Money, from_deposit: Money, refund: Money, written_off: Money },
}
// SimWorld::drain_rent_events() -> Vec<RentEvent>
// SimWorld::contracts() -> &Contracts
```

Kennzahlen, die stimmen müssen, lesen die gehashten Zähler (`ContractStats`, `RentCounters`)
und `Contracts::ended`, nicht den Puffer. So hält es auch Notiz 0019 für die Buchungen. **[F2]**
Das gilt auch für den Abgang im Report (8.2), der in Fassung 1 noch den Puffer las.

### 1.5 Content (`city_content`)

```rust
// district.rs, an UnitDef angehängt
pub struct UnitDef {
    // … id, kind, name, rooms, occupancy, business, start
    /// Kaltmiete je Woche in Cent (Issue #55). `None`: Fläche × Grundpreis aus
    /// `balance.rent`. Nur bei `UnitKind::Apartment` erlaubt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rent: Option<Money>,
}

impl UnitDef {
    /// Grundfläche in Rasterzellen (Summe der Raum-Rechtecke, alle Stockwerke).
    pub fn floor_cells(&self) -> u64 { … }
}

// district.rs, an HouseholdStartDef angehängt
pub struct HouseholdStartDef {
    pub balance: Option<Money>,
    pub pantry_per_member: Option<u32>,
    /// Wohnkostenanteil der Sozialleistung (Issue #55); `None` = ja.
    #[serde(default)]
    pub housing_benefit: Option<bool>,
}

// scenario.rs, an HouseholdOverride angehängt
pub struct HouseholdOverride {
    pub members: Option<Vec<String>>,
    pub balance: Option<Money>,
    pub pantry_per_member: Option<u32>,
    /// Wie `HouseholdStartDef::housing_benefit` (Issue #55, O11).
    #[serde(default)]
    pub housing_benefit: Option<bool>,
}

// scenario.rs, an Expectation angehängt (O15)
pub enum Expectation {
    // … ClosingTime, [#54] RepairTime
    /// Jede Miete wird im Fälligkeitstick voll gezahlt; kein Vertrag hat am
    /// Tagesende Rückstand (Issue #55).
    RentOnTime,
}

// balance.rs, neuer Abschnitt
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RentBalance {
    /// Kaltmiete je m² und Woche in Cent. 0 = keine Miete (Standard ohne
    /// Abschnitt).
    pub cold_cents_per_sqm: u32,
    /// Nebenkostenpauschale je m² und Woche in Cent.
    pub utilities_cents_per_sqm: u32,
    /// Kaution in Wochen-Kaltmieten.
    pub deposit_weeks: u32,
    /// Grundbedarf-Rest je Mitglied: so viel bleibt bei der Abbuchung in
    /// der Kasse (O4).
    pub keep_per_member: Money,
    /// Säumnisgebühr bei der zweiten Mahnung, Prozent des überfälligen
    /// Rückstands (O7).
    pub late_fee_percent: u32,
    /// Fristen in Spieltagen ab der Fälligkeit (O5) bzw. ab der Kündigung.
    pub reminder_after_days: u32,
    pub second_reminder_after_days: u32,
    pub termination_after_days: u32,
    pub eviction_after_days: u32,
}
// Default: Beträge 0, deposit_weeks 2, keep 0, late_fee 5, Fristen 1/7/14/7.
// [F2] Mit Beträgen 0 entstehen Verträge mit Miete 0; `rent.rs` bucht dann
// nichts (jede Buchung nur bei Betrag > 0, 2.2), Test `zero_rent_books_nothing`.

// balance.rs, an SocialBenefitDef angehängt
pub struct SocialBenefitDef {
    pub basic_need_per_member: Money,
    pub income_threshold_per_member: Money,
    /// Obergrenze des Wohnkostenanteils je Haushalt und Woche (Issue #55).
    /// 0 = kein Wohnkostenanteil.
    pub housing_cap_per_household: Money,
}
```

**Kaltmiete aus der Fläche.** Eine Rasterzelle ist 0,25 m². Gerechnet wird ganzzahlig,
gerundet über die einzige Rundungsstelle (Notiz 0019):

```rust
pub fn cold_rent(cells: u64, cents_per_sqm: u32) -> Money {
    // cells × Preis / 4, kaufmännisch gerundet
    Money(cells as i64 * i64::from(cents_per_sqm)).basis_points(2_500)
}
```

`mini`: 384 Zellen × 150 ct / 4 = 144,00 €; Nebenkosten 24,00 €; Kaution 288,00 €.
`a_flat_2` (284 Zellen): 106,50 €, wenn der Spieler in M4 einen Vertrag bekommt.

### 1.6 Neue Varianten und Felder auf einen Blick (nur angehängt)

| Typ | Datei | Neu |
|---|---|---|
| `FlowCategory` | `city_core/src/money.rs` | `HousingBenefit` („wohnkostenanteil“), nach [#54] `CraftServices`. **[F2]** #79 hängt `Deposit` („pfand“) an; die Kennung im Hash ist der Diskriminant (`economy.rs:362`), die Reihenfolge folgt also der Merge-Reihenfolge von #55 und #79 |
| `UnitDef` | `city_content/src/district.rs` | `rent: Option<Money>`, `floor_cells()` |
| `HouseholdStartDef` | dito | `housing_benefit: Option<bool>` |
| `HouseholdOverride` | `city_content/src/scenario.rs` | `housing_benefit: Option<bool>` |
| `Expectation` | dito | `RentOnTime` (O15), nach [#54] `RepairTime`; **[F2]** #79 hängt `DepositBacked` und `CollectorIncome` an, Reihenfolge nach Merge |
| `BalanceDef` | `city_content/src/balance.rs` | Abschnitt `rent: RentBalance` |
| `SocialBenefitDef` | dito | `housing_cap_per_household: Money` |
| `AccountId` | `city_sim/src/economy.rs` | `RentDeposit(ContractId)` (Kennung 4) **[F2]** |
| `BookingPurpose` | dito | `Rent`, `Utilities`, `HousingBenefit`, `RentDepositSettlement`, `RentDepositRefund` **[F2]** |
| `BenefitStats` | dito | `housing` |
| `AbortReason` | `city_sim/src/execution.rs` | `MovedOut` (Kennung 12, nach [#54] `OrderCancelled` = 11), `penalizes` = false, Text „Auszug“ |
| Ressourcen | `city_sim/src/rent.rs` | `Contracts` (Hash), `RentRules`, `RentEvents` |
| Funktionen | `city_sim/src/world.rs` | `despawn_agent_in(&mut World, AgentId)`, `close_household_account_in` (aus den Methoden gelöst, 4.1) |
| Haken | `city_sim/src/household.rs` | `on_household_leaving(world, hh)` (4.2 Schritt 0) |
| Haken | `city_sim/src/rent.rs` | **[F2]** `on_household_dissolved(world, hh, now)` im Zweig `moved_away` von `despawn_agent_in` (4.4) |
| Haken | `city_sim/src/maintenance.rs` [#54] | `on_unit_vacated(world, home)`, **[F2]** ebenfalls im Zweig `moved_away` (4.4) |
| `EndCause` | `city_sim/src/rent.rs` | **[F2]** `Dissolved` (Kennung 1) |
| `DayMetrics` | `city_headless/src/lib.rs` | `rent: RentMetrics` |

---

## 2. Systeme und Reihenfolge im Tick

### 2.1 Einordnung im Satz `Periodic`

```
generate_day_plans → weekly_payments (+ Wohnkostenanteil) → rent_tick [#55]
  → business_tick [#51] → household_tick [#52] → maintenance_tick [#54] → update_climate
```

- **Nach `weekly_payments`**: Die Miete sieht die frischen Zuflüsse des Zahltags (#61 Q14).
- **Vor `business_tick`**: Eine Räumung kann Personal entfernen (`staff_changed`, schon in
  `despawn_agent`). Der Betrieb sieht das im selben Tick.
- **Vor `household_tick`**: Die Haushaltsaufgaben sehen um 08:00 die Kasse nach der Miete
  (`CannotAfford`, Tafel-Berechtigung).
- **Vor `maintenance_tick`** [#54 E §3.2]: Eine Wohnung, die durch eine Räumung leer wird, ist
  dort schon aus dem Melder-Index ausgetragen (4.4).

### 2.2 `rent_tick`

```rust
pub fn rent_tick(world: &mut World) {
    let now = world.resource::<Clock>().now;
    if !now.is_aligned(SimTime::NEEDS_PERIOD) {
        return; // Rasterwache wie household_tick (household.rs:1073)
    }
    if now.tick_of_day() != PAYDAY_OFFSET_TICKS {
        return; // nur 08:00 (PAYDAY_OFFSET_TICKS = 8 h, economy.rs:47-49; Tag 0 ist ein Montag)
    }
    if world.resource::<Contracts>().active.is_empty() {
        return;
    }
    crate::trace_span!("rent_tick");
    let rules = world.resource::<RentRules>().clone();
    let due_week = payday_week(now)
        .filter(|&w| w >= world.resource::<MoneyRules>().0.wages.first_payment_week);
    move_out_due(world, now);              // 1. Räumungen
    collect_arrears(world, now, &rules);   // 2. Nachzahlung
    advance_dunning(world, now, &rules);   // 3. Mahnstufen
    if due_week.is_some() {
        charge_week(world, now, &rules);   // 4. Belastung und Zahlung
    }
    finish(world);                         // 5. funds_changed, settle_queues
}
```

Jeder Schritt geht die Verträge in `ContractId`-Reihenfolge durch. Ein Schritt liest die Liste
der IDs vorab, weil Schritt 1 Verträge aus `active` entfernt.

**[F2] Keine Nullbuchung.** `Ledger::transfer` lehnt Beträge ≤ 0 ab (`economy.rs:209-211`,
`NonPositiveAmount`). Jede Buchung in `rent.rs` (Schritte 2 und 4, Nebenkosten, `settle_deposit`)
geht deshalb nur bei Betrag > 0 ans Kontenbuch. Sonst stünden abgelehnte Buchungen im Protokoll,
sobald die Kasse genau auf dem Rest steht (Szenario Tag 7) oder `RentBalance` auf dem Standard mit
Beträgen 0 steht. Die Zähler und Ereignisse laufen trotzdem (etwa `Charged` mit `paid` 0).

1. **Räumungen.** Jeder Vertrag mit `Terminated { eviction_at ≤ now }` geht an
   `move_out(world, tenant, EndCause::Eviction)` (4). Danach gibt es für ihn keine Schritte 2–4.
2. **Nachzahlung** (täglich, auch am Montag). Für jeden Vertrag mit `arrears > 0`:
   - `payable = max(0, Kasse − keep_per_member × n)`, `amount = min(arrears, payable)`;
   - wenn `amount > 0`: Buchung `Household → Landlord`, `Rent { late: true }`; `arrears` sinkt;
     Ereignis `PaidLate`;
   - erreicht `arrears` 0 und ist der Vertrag nicht gekündigt: Der Vorgang ist beendet
     (`overdue_since = None`, `dunning = None`, `fee_charged = false`, Zähler `settled`, Ereignis
     `Settled`).
3. **Mahnstufen.** Für jeden Vertrag mit `overdue_since = Some(s)`, nach Tagen seit `s`:
   - `≥ reminder_after_days` und Stufe `None` → `Reminder`;
   - `≥ second_reminder_after_days` und Stufe `< SecondReminder` → `SecondReminder`, Gebühr
     `arrears.percent(late_fee_percent)` auf `arrears`, `fee_charged = true` (einmal je Vorgang);
   - `≥ termination_after_days` und Stufe `< Terminated` → `Terminated`, Status
     `Terminated { at: now, eviction_at: now + eviction_after_days }`.
   - Stufen werden nicht übersprungen: Hätte ein Vertrag zwei Stufen zugleich fällig (nur bei
     geänderten Fristen möglich), rückt er je Takt eine Stufe weiter. Bei den Plan-Fristen tritt
     das nie ein.
4. **Belastung** (nur am Zahltag, ab `first_payment_week`). Für jeden laufenden oder gekündigten
   Vertrag:
   - `charge = weekly_charge(contract, now)` mit `reduction = reduction_for(world, contract, now)`
     (in #55 immer 0, 12.1);
   - Zahlung `amount = min(total, payable)` als `Rent { late: false }`, nur wenn `amount > 0`
     **[F2]**; der Rest erhöht `arrears`;
   - ist der Vertrag danach im Rückstand und hatte keinen Vorgang: `overdue_since = now`;
   - `on_time` oder `late` zählen; Ereignis `Charged`;
   - Nebenkosten (O2 Variante B): Buchung `Landlord → OutsideWorld(Utilities)`, `Utilities`, über
     den vollen Betrag `charge.utilities`, unabhängig von der Zahlung des Mieters, nur wenn
     `charge.utilities > 0` **[F2]**. Abgelehnt (ohne Deckung) → `utilities_unpaid` und Ereignis
     `UtilitiesUnpaid`.
5. **Abschluss.** Für jede belastete Kasse `goods::funds_changed`; danach einmal
   `queues::settle_queues` wie am Ende von `weekly_payments` (`economy.rs:939-944`).

**Warum diese Reihenfolge.**

- Alte Rückstände vor der neuen Belastung (2 vor 4): Gezahltes tilgt erst das Älteste. Ist der
  alte Rückstand am Montag ganz bezahlt, endet der Vorgang. Eine neue Lücke beginnt dann einen
  neuen Vorgang mit `overdue_since = now`. Das ersetzt eine Postenliste (1.1).
- Mahnstufen vor der Belastung (3 vor 4): Die Gebühr der zweiten Mahnung bemisst sich am
  **überfälligen** Rückstand, nicht an der Miete, die im selben Tick fällig wird (O7).
- Nachzahlung vor den Mahnstufen (2 vor 3): Wer am Tag der Kündigung um 08:00 alles zahlen kann,
  wird nicht gekündigt. „Vor der Kündigung“ heißt also: spätestens im Tick der Kündigung, vor
  Schritt 3.
- Räumung zuerst (1): Ein geräumter Vertrag bekommt keine neue Belastung. Die Zuflüsse des
  Zahltags hat der Haushalt da schon bekommen, weil `weekly_payments` vorher läuft (E4). **[F2]**
  Den Wohnkostenanteil bekommt er an diesem Tag nicht mehr (1.3), nur Lohn, Rente und
  Grundbedarf.

### 2.3 Zeitlinie im Szenario „Zahlungsunfähiger Mieter“

Plan-Fristen, Anker Fälligkeit (O5), erster Zahltag Tag 7. Alle Zeiten 08:00:

| Tag (0-basiert) | Wochentag | Schritt | Ereignis |
|---|---|---|---|
| 7 | Mo | 4 | Belastung 168 €, gezahlt 0 € (Kasse 150 € = Rest), `overdue_since` = Tag 7 |
| 8 | Di | 3 | Mahnung |
| 14 | Mo | 2, 3, 4 | Nachzahlung des Übrigen über 150 €; zweite Mahnung, Gebühr 5 % des überfälligen Rückstands (höchstens 8,40 €); Belastung 168 € |
| 21 | Mo | 2, 3, 4 | Nachzahlung; **Kündigung**, `eviction_at` = Tag 28 08:00; Belastung 168 € (läuft weiter, O8) |
| 28 | Mo | 1 | **Räumung**: Kaution gegen den Rückstand (204,90–512,40 €, **[F2]**): bis 288 € an `landlord_a`, ein Rest der Kaution in die Kasse, ein Rest des Rückstands abgeschrieben; Kasse als „Wegzug“ |

Daraus folgt: Das Szenario braucht mindestens 29 Tage. Es läuft 30 Tage, damit der Report einen
vollen Tag nach der Räumung zeigt (leere Wohnung, Erhaltung). „Ereignissprung über 4 Wochen“ aus
dem Issue reicht nur bis Tag 28 00:00 und damit **nicht** bis zur Räumung. Der Hash-Test läuft
deshalb über 29 Tage (13.1 Nr. 7).

**Gerechneter Rückstand bei der Räumung.** Der Haushalt zahlt an jedem Montag nur, was über 150 €
liegt (`r₁` am Tag 14, `r₂` am Tag 21, je ≤ 150 €). Die Gebühr am Tag 14 ist 5 % von `168 € −
r₁`. Am Tag 28 sind das `3 × 168 € + 0,05 × (168 € − r₁) − r₁ − r₂`, **[F2]** also zwischen
204,90 € (`r₁ = r₂ = 150 €`, Gebühr 0,90 €) und 512,40 € (`r₁ = r₂ = 0`, Gebühr 8,40 €).
Fassung 1 nannte „etwa 212 €“; das mischte die höchste Gebühr mit den höchsten Zahlungen. Die
Kaution (288 €, O16) deckt das nur zum Teil oder ganz. Das Restguthaben (≈ 150 € +
`r₃`) geht nach O9 Variante a als „Wegzug“ hinaus.

---

## 3. Entstehung beim Bevölkern

### 3.1 Planung (rein, vor dem ersten Spawn)

`populate_district` plant Konten schon vorab und prüft sie (`world.rs:715-732`). Die Verträge
kommen in dieselbe Phase:

```rust
// rent.rs
pub(crate) struct ContractPlan { pub contract: Contract }

pub(crate) fn plan_contracts(
    registry: &Registry,
    district: &str,
    households: &[HouseholdPlan],
    now: SimTime,
) -> Result<Vec<ContractPlan>, PopulationError>
```

- Je Gebäude, je Einheit mit `Occupancy::Household` in Dateireihenfolge:
  - Eigentümer `city` (`CITY_OWNER`) → **kein Vertrag** (die Stadt hat kein Konto). Die
    Ladeprüfung warnt (3.3, Regel 5). In `mini` gibt es keinen solchen Fall.
  - `cold_rent = unit.rent.unwrap_or(cold_rent(unit.floor_cells(), rules.cold_cents_per_sqm))`,
    `utilities = cold_rent(cells, rules.utilities_cents_per_sqm)`,
    `deposit = cold_rent.times(rules.deposit_weeks)` (Basis Kaltmiete, **[F2]** offen als O16).
  - `housing_benefit = unit.start.housing_benefit.unwrap_or(true)`.
  - `landlord = AccountId::owner(district, &building.owner)`. Das ist derselbe Schlüssel wie in
    `OwnerDirectory` [#54 E §1.6]. Ein `debug_assert` prüft die Übereinstimmung am ersten Ort der
    Wohnung.
- `Player` und `Vacant` bekommen keinen Vertrag (O12).
- Die Kautionskonten gehen als `AccountPlan { id: RentDeposit(id), opening: deposit, overdraft:
  false }` in dieselbe Kollisionsprüfung wie die übrigen Konten (`world.rs:722-732`).
- Fehler: doppelte `ContractId` → `PopulationError::IdCollision { kind: "Vertrag", key }`. Die
  Welt bleibt unverändert.

### 3.2 Vertrags-ID (E1)

```rust
// population.rs, neben household_id (population.rs:149-152)
pub fn contract_id(district: &str, unit: &str) -> ContractId {
    ContractId(generated_id("contract", &format!("{district}/{unit}")))
}
```

- Namensraum „contract“, Schlüssel wie beim Haushalt. Das oberste Bit ist gesetzt
  (`GENERATED_ID_BIT`, Notiz 0011).
- **Neuvermietung (M5)** auf dieselbe Wohnung brauchte eine zweite ID. Sie kommt dann aus einem
  Zähler im Zustand **ohne** das oberste Bit, wie `ItemId` und von Hand vergebene IDs. Das kann
  nicht mit generierten IDs kollidieren. #55 legt den Zähler nicht an (YAGNI). Die Regel steht in
  Notiz 0031.
- Kopien des Viertels haben eigene IDs, Eigentümer und Kautionskonten.

### 3.3 Ladeprüfung (`city_content`, `ContentError::Invalid` bzw. Warnung des Validators)

1. `UnitDef.rent` nur bei `UnitKind::Apartment`; nicht negativ.
2. `RentBalance`: Fristen `1 ≤ reminder < second_reminder < termination`, `eviction ≥ 1`;
   `late_fee_percent ≤ 100`; `deposit_weeks ≤ 52`; `keep_per_member ≥ 0`.
3. `housing_cap_per_household ≥ 0`.
4. `HouseholdStartDef.housing_benefit` nur mit `Occupancy::Household` (wie `start` heute).
5. **Warnung:** NPC-Haushalt in einem Gebäude der Stadt (kein Vertrag).
6. **Warnung:** Kaltmiete > 0, aber `housing_cap_per_household = 0`. Dann werden alle Haushalte
   ohne Einkommen auf Dauer geräumt (#61 Q1).
7. **[F2] Warnung:** `keep_per_member > basic_need_per_member`. Dann zahlt ein Bezieher des
   Grundbedarfs nie die volle Miete, auch mit Wohnkostenanteil (1.3).
8. **[F2] Warnung:** `housing_cap_per_household <` Bruttomiete einer NPC-Wohnung (aus `UnitDef.rent`
   oder Fläche). Ein Bezieher dort bleibt jede Woche um die Differenz im Rückstand. Geprüft wird
   je Viertel nach dem Laden; die Warnung nennt Wohnung, Bruttomiete und Obergrenze.

### 3.4 Content-Änderungen

```ron
// content/balance.ron, im Abschnitt money.social_benefit
social_benefit: (
    basic_need_per_member: 15_000,
    income_threshold_per_member: 15_000,
    // Wohnkostenanteil (2.9, Issue #55): stufenlose Aufstockung bis
    // Grundbedarf + Bruttomiete, höchstens so viel je Haushalt und Woche.
    housing_cap_per_household: 20_000, // 200,00 €
),

// content/balance.ron, neuer Abschnitt nach `household`
// Abschnitt Miete (2.9, Issue #55, Notiz 0031). Beträge in Cent je m² und
// Woche; Fristen in Spieltagen, Zeitpunkt immer 08:00.
rent: (
    // 96 m² → 144,00 € Kaltmiete, 24,00 € Nebenkosten, 288,00 € Kaution (O1).
    cold_cents_per_sqm: 150,
    utilities_cents_per_sqm: 25,
    deposit_weeks: 2,
    // Grundbedarf-Rest: So viel bleibt bei der Abbuchung je Mitglied in der
    // Kasse (= Grundbedarf, O4). Über der Tafel-Schwelle (50 €).
    keep_per_member: 15_000,
    late_fee_percent: 5,
    // Ab der Fälligkeit (O5): Mahnung, zweite Mahnung, Kündigung;
    // Räumung ab der Kündigung.
    reminder_after_days: 1,
    second_reminder_after_days: 7,
    termination_after_days: 14,
    eviction_after_days: 7,
),
```

`mini.ron` bleibt unverändert, solange O1 keine Unterschiede je Haus verlangt.

---

## 4. Auszug in die Außenwelt (gemeinsam mit 2.10)

### 4.1 `despawn_agent` als freie Funktion

`SimWorld::despawn_agent` (`world.rs:324-401`) und `close_household_account` (`:403-424`) werden
zu `pub(crate) fn despawn_agent_in(world: &mut World, id: AgentId) -> bool` und
`close_household_account_in(world, hh, now)`. Die Methoden rufen sie nur noch auf. Das ist ein
reiner Umbau mit gleichem Verhalten (Commit 1).

### 4.2 `move_out`

```rust
/// Auszug eines ganzen Haushalts in die Außenwelt (Issue #55; 2.10 nutzt
/// dieselbe Funktion mit eigener `EndCause`).
pub(crate) fn move_out(world: &mut World, hh: HouseholdId, cause: EndCause, now: SimTime)
```

In dieser Reihenfolge (**[F2]** Schritt 0 neu, Haken aus Schritt 4 verschoben):

0. **Haushaltsaufgaben zuerst** **[F2]**: `household::on_household_leaving(world, hh)` entfernt den
   Tagesdatensatz des Haushalts aus `HouseholdChores::days` (die Zähler bleiben). Das muss vor dem
   ersten Abbruch geschehen: `abort_task` → `drop_task` → `on_task_dropped` → `release` →
   `exclude_and_reassign` → `reassign` würde eine Aufgabe `InProgress` sonst an ein noch
   verbliebenes Mitglied neu verteilen und `reassigned`/`opened` zählen (Vorbemerkung). Ohne
   Datensatz kehrt `release` bei `in_progress_by` sofort zurück (`household.rs:1541`), und
   `on_agent_removed` findet beim Despawn keine aktive Aufgabe mehr.
1. **Tasks abbrechen.** Für jedes Mitglied nach `AgentId`, das einen `CurrentTask` hat:
   `execution::abort_task(world, id, entity, &task, AbortReason::MovedOut)`.
   - Das führt die Kompensationen aus: `ReturnGoods` [#49], `CancelOrder` [#54 E §7.2].
   - `MovedOut` vergibt keinen Malus (`penalizes` = false).
   - Joint-Partner (etwa der Verkäufer an der Kasse) brechen mit `PartnerMissing` ab. Das regelt
     schon `drop_task` → `leave_joint` (`execution.rs:1380`). Der Partner wacht bei `now + 1`
     (`schedule_wake`); Test 1c prüft deshalb auch Ereignissprung gegen vollen Lauf **[F2]**.
   - Den Weckeintrag aus `abort_task` überspringt `wake_agents` nach dem Despawn als verwaist.
2. **Kaution verrechnen** (`settle_deposit`), Variante nach O9 (entschieden durch #61 Q11):
   - `from_deposit = min(deposit_balance, arrears)`: `RentDeposit → Landlord`,
     `RentDepositSettlement`;
   - `refund = deposit_balance − from_deposit`: `RentDeposit → Household`, `RentDepositRefund`;
   - beide Buchungen nur bei Betrag > 0 **[F2]**;
   - `written_off = arrears − from_deposit` (O9 Variante a: die Kasse wird nicht herangezogen);
   - `arrears = 0`, Statistik und Ereignis `Evicted` (bei `EndCause::Eviction`).
3. **Vertrag beenden:** `ended = Some((now, cause))`, Umzug von `active` nach `ended`, Indizes
   `by_tenant` und `by_unit` austragen, Zähler `evictions` (nur bei `EndCause::Eviction`).
4. **[F2] entfällt als eigener Schritt.** `on_household_leaving` ist Schritt 0. `on_unit_vacated`
   [#54] läuft jetzt im Zweig `moved_away` von `despawn_agent_in` (4.4), also beim letzten
   Mitglied in Schritt 5. So deckt er auch die Auflösung ohne `move_out` ab. Er läuft dort nach
   dem Austragen aus `Households`; der Neubau in `indexes_match_rebuild` [#54 E §13.2] sieht
   denselben Stand.
5. **Mitglieder entfernen** nach `AgentId` über `despawn_agent_in`. Das Bestehende übernimmt den
   Rest:
   - Reservierung, Slot, Schlange, Rufe, Joint;
   - unbezahlte Ware zurück;
   - `craft::on_agent_removed` [#54 E §7.3];
   - Austragen aus `Households`;
   - der letzte Bewohner: `rent::on_household_dissolved` (hier ohne Wirkung, der Vertrag ist schon
     beendet), `on_unit_vacated` [#54], `close_household_account` → „Wegzug“ über Kasse samt
     erstatteter Kaution; `depart_with` nimmt Tasche und Kühlschrank mit;
   - `staff_changed`, `settle_queues`.
6. **Ereignis** `MovedOut { household, members, cause }`.

**Was danach gilt** (Abnahme „ohne Reservierung, Warteplatz oder Ware im Inventar“, „Wohnung
leer“):

- Kein Mitglied ist in `AgentIndex`, `Reservations`, `Queues`, `Joints` oder `Calls`.
- Kein Posten in `Items` liegt bei einem Mitglied oder gehört der Haushaltskasse.
- Kein Agent hat `Location` in einem Ort der Einheit. Zugang hat dort nur noch, wer einen
  Auftrag hat (`job_places` [#54 E §1.9]).
- Kein Haushalt in `Households` hat die Einheit. Kein laufender Vertrag hat sie (`by_unit`).
- Kautions- und Haushaltskonto stehen auf 0. Die Erhaltung gilt.

### 4.3 Sofortiger Auszug (O10)

Die Mitglieder verschwinden um 08:00, wo immer sie sind: in der Wohnung, in der Tram oder am
Arbeitsplatz. Das ist abstrakt wie der Wegzug heute (Notiz 0019). Ein Auszugs-Task mit Weg zur
Tram oder einem Umzugswagen ist ein Thema für M3 (LOD 0) und M5.

### 4.4 Auflösung ohne `move_out` **[F2]**

`SimWorld::despawn_agent` ist `pub`. Tests (`leaving_household_books_moving_away`,
`economy/tests.rs:764-785`), Werkzeuge und spätere Intents entfernen damit einzelne Agenten. Der
Zweig `moved_away` (`world.rs:365-372`) schließt die Kasse direkt. Ohne Haken blieben ein Vertrag
in `active` ohne Mieter, ein Kautionskonto mit 288 € und ein veralteter Eintrag in `by_tenant`;
`rent_tick` belastete danach eine Kasse ohne Haushalt, mahnte und „räumte“.

```rust
/// Aufgerufen in `despawn_agent_in` im Zweig `moved_away`, nach dem
/// Austragen aus `Households` und **vor** `close_household_account`.
pub(crate) fn on_household_dissolved(world: &mut World, hh: HouseholdId, now: SimTime)
```

- Hat `hh` einen Vertrag in `by_tenant`: `settle_deposit` wie 4.2 Schritt 2 (Erstattung in die
  Kasse, die danach als „Wegzug“ hinausgeht), Vertrag beenden mit `EndCause::Dissolved`, Zähler
  `dissolved`, Ereignis `Dissolved`. `evictions` zählt nicht.
- Kein Vertrag (Spielerwohnung, schon beendet durch `move_out`): nichts.
- Danach `maintenance::on_unit_vacated(world, home)` [#54]. `home` kommt aus dem
  `Household`-Datensatz, den `despawn_agent_in` beim Austragen aus `Households` entnimmt
  (heute `households.0.remove(&hh)` ohne Rückgabewert, `world.rs:367`; künftig behalten) und an beide Haken weitergibt. Auf dem Weg über
  `move_out` ist `by_tenant` dann schon leer; der Datensatz liefert `home` trotzdem.
- `debug_assert!` am Ende von `despawn_agent_in`: kein Vertrag in `active` hat einen Mieter, der
  nicht in `Households` steht.
- Folge für den bestehenden Test `leaving_household_books_moving_away`: Abfluss „Wegzug“ ==
  Restguthaben + Kautionserstattung (288 €, Rückstand 0), Kautionskonto 0 (13.0).
- Test `dissolving_household_ends_contract`: alle Mitglieder einzeln über `despawn_agent`
  entfernen; Vertrag in `ended` mit `Dissolved`, Kautionskonto 0, `by_tenant`/`by_unit` leer,
  `conservation_gap == 0`; danach über einen Zahltag laufen, keine Belastung und keine Mahnung.

---

## 5. Was #55 an Bestehendem ändert

| Stelle | Änderung | Wirkung in `mini_7_tage` |
|---|---|---|
| `weekly_payments` (`economy.rs:830-945`) | Wohnkostenanteil je Haushalt nach der Grundbedarf-Buchung (1.3), nicht am Auszugstag **[F2]**; Index `by_tenant` | keine (Tag 7) |
| `plan_accounts` (`economy.rs:581-632`) | Kautionskonten aus `plan_contracts` | Konten +13, `total_opening` +3744 €; **[F2]** CSV-Zeile `geldmenge_cent` +374 400 an jedem Tag |
| `populate_district` (`world.rs:640-773`) | `plan_contracts` vor dem Spawn, Verträge nach den Haushalten einfügen | Hash (CSV-Zeile `hash`) |
| `SimWorld::new` (`world.rs:83-204`) | `Contracts`, `RentRules`, `RentEvents`; `rent_tick` in die Kette | – |
| `despawn_agent` (`world.rs:324-401`) | freie Funktion (4.1); **[F2]** im Zweig `moved_away` `rent::on_household_dissolved` und `on_unit_vacated` (4.4) | keine |
| `household.rs` | `on_household_leaving` | keine |
| `maintenance.rs` [#54] | `on_unit_vacated` | keine |
| `execution.rs` | `AbortReason::MovedOut` | keine |
| `state_hash` (`world.rs:929-…`) | Term `Contracts` (7.1); `BenefitStats.housing` | Hash (CSV-Zeile `hash`) |

---

## 6. Ereignissprung

`next_event_tick` (`world.rs:862-881`) bekommt **keinen** neuen Term. Voraussetzung ist die
Rasterwache in `rent_tick` (2.2): Im vollen Lauf läuft `Periodic` in jedem Tick, die Wache lässt
`rent_tick` nur dort arbeiten, wo auch der Sprung hinkommt.

| Zeitpunkt | liegt auf | warum der Sprung ihn trifft |
|---|---|---|
| Fälligkeit Montag 08:00 | Wochentakt und 5-Minuten-Raster | beides steht in `PERIODIC_TICKS` (`scheduler.rs:157-166`) |
| Nachzahlung täglich 08:00 | 5-Minuten-Raster | wie oben |
| Mahnung, zweite Mahnung, Kündigung | `overdue_since` + ganze Tage, `overdue_since` immer 08:00 | wie oben |
| Räumung | Kündigung (08:00) + ganze Tage | wie oben |
| Wohnkostenanteil | in `weekly_payments` (Wochentakt) | wie bisher |
| Kassenänderung zwischen zwei 08:00 | Einkauf, Lohn | wirkt erst beim nächsten 08:00-Takt; dort liest `rent_tick` den Stand |

- `debug_assert!(t.tick_of_day() == PAYDAY_OFFSET_TICKS)` beim Setzen von `overdue_since` und
  `eviction_at`.
- `move_out` ruft `settle_queues` (über `despawn_agent_in`) und `rent_tick` am Ende noch einmal.
  **[F2]** Den Joint-Partner, der nach dem Abbruch bei `now + 1` wacht, deckt Test 1c im Vergleich
  voller Lauf gegen Ereignissprung ab.
  Am Tickende sind die Schlangen also abgeschlossen. Das gilt in beiden Läufen gleich (Notiz
  0024).
- **Laufzeit (#88).** Die Wache kostet einen Vergleich je Tick. Gearbeitet wird einmal am Tag
  über 13 Verträge. `next_event_tick` wird nicht teurer.

---

## 7. Hash und Speicherstand

### 7.1 `state_hash`

Neuer Term nach den Termen aus #54 [#54 E §10.1]:

```rust
// world.rs, state_hash, nach BenefitStats [#52], Defects und CraftJobs [#54]
self.world.resource::<crate::rent::Contracts>().hash_into(&mut h);
```

- **`Contracts::hash_into`:**
  - `active.len()`, dann je Vertrag alle Felder in Deklarationsreihenfolge;
  - `ended.len()` und dasselbe;
  - `counters` (Maps mit Länge und Einträgen in Schlüsselreihenfolge).
  - `Option` mit 0 bzw. 1 + Wert, `String` über `write_str`, Enums mit fester Kennung, `Money`
    als Cent.
- **Über bestehende Terme gehasht:**
  - Kautionskonten, Buchungen und Abflüsse über `Ledger` (`AccountId::RentDeposit` mit Kennung 4);
  - Bezieher des Wohnkostenanteils über `BenefitStats.housing`;
  - Auszüge über `Households`, die Agentenzeilen und `Items`.
- **Nicht gehasht:** `by_tenant`, `by_unit`, `RentRules`, `RentEvents`. Die Indizes sind
  Funktionen von `active`; der Test `rent_indexes_match_rebuild` prüft das.
- **Akzeptanzpunkt „Verträge, Rückstände und Mahnstufen im Hash, Ereignisse nicht“:** je ein Test,
  der genau einen Teil ändert (13.1 Nr. 7).

**Formatwechsel** **[F2]**. Mit Commit 3 ändert sich der Hash jedes Laufs mit Haushalten genau
einmal: Kautionskonten, `Contracts` (vollständig, 1.1) und `BenefitStats.housing` kommen dazu.
Das Verhalten ändert sich nicht. In der CSV von `mini_7_tage` ändern sich damit an jedem Tag zwei
Zeilen:

- `hash` (`city_headless/src/lib.rs:402`);
- `geldmenge_cent` (`:444`, `total_balance()`): +374 400 Cent, die 13 Kautionen zu 288 €. Das ist
  kein Geldzufluss, sondern Startguthaben neuer Konten; `MoneyConservation` bleibt grün, weil
  `total_opening` mitwächst.

Alle anderen Zeilen bleiben gleich. Commits 4a bis 6b ändern in `mini_7_tage` nichts mehr, weder
Hash noch CSV (erste Miete Tag 7). Commit 7 hängt die neuen Zeilen an (8.1).

### 7.2 Speicherstand

`city_save` ist nur der Umschlag (Vorbemerkung). #55 ändert dort nichts. Mit dem Speicherstand
(4.10) kommen `Contracts` und die Kautionskonten dazu. Dafür ist vorgesorgt:

- Die IDs sind stabil (3.2), die Enums haben feste Kennungen.
- Der Fall „Einheit existiert nicht mehr“ (`projektplan.md:1420`: Vertrag zum Wochenende ohne
  Folgen auflösen, Kaution erstatten) wird `EndCause::LayoutChanged` (Kennung 3 nach **[F2]**
  `Dissolved` = 1 und #56 `TenantNotice` = 2). Verrechnet wird über
  dieselbe Kautionsabrechnung (4.2 Schritt 2), bei Rückstand 0.

---

## 8. Kennzahlen im Report

### 8.1 `RentMetrics` (`city_headless/src/lib.rs`)

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RentMetrics {
    /// Belastungen an diesem Tag (`miete_faellig`).
    pub charged: u32,
    pub on_time: u32,            // `miete_puenktlich`
    pub late: u32,               // `miete_verspaetet`
    /// Aus Kassen gezahlt, pünktlich und nachgezahlt, Cent (`miete_gezahlt`).
    pub paid: Money,
    /// Je Vertrag `<viertel>/<einheit>` am Tagesende, nur laufende (`rueckstand`).
    pub arrears: BTreeMap<String, Money>,
    /// Je Vertrag 0–3 am Tagesende (`mahnstufe`).
    pub dunning: BTreeMap<String, u8>,
    pub reminders: u64,          // `mahnungen`
    pub second_reminders: u64,   // `zweite_mahnungen`
    pub terminations: u64,       // `kuendigungen`
    pub evictions: u64,          // `raeumungen`
    pub fees: Money,             // `saeumnisgebuehren`
    pub written_off: Money,      // `forderungsausfall`
    /// Je Eigentümer: aus Kassen eingenommene Bruttomiete, also Kaltmiete
    /// samt durchgereichter Nebenkosten (`miete_brutto`, [F2] umbenannt),
    /// und an den Versorger abgeführte Nebenkosten (`nebenkosten`). Netto
    /// ist `miete_brutto − nebenkosten`; die Kaution aus Räumungen steht in
    /// `from_deposit`.
    pub received_gross: BTreeMap<String, Money>,
    pub utilities: BTreeMap<String, Money>,
    /// Wohnungen ohne laufenden Vertrag, ohne Spielerwohnung (`leerstand`).
    pub vacant: u32,
    /// Summe der Kautionskonten (`kaution`).
    pub rent_deposits: Money,
    /// [F2] Verträge, die durch Auflösung ohne `move_out` endeten (`aufloesungen`).
    pub dissolved: u64,
    /// Haushalte mit Wohnkostenanteil am Zahltag (`wohnkostenanteil_bezieher`).
    pub housing_recipients: u32,
}
```

- Ströme sind Tagesdifferenzen der gehashten Zähler (`ContractStats`, `RentCounters`), wie bei
  #51 und #52. Bestände gelten am Tagesende.
- Die Außenwelt-Ströme „wohnkostenanteil“ und „versorger“ erscheinen von selbst in
  `MoneyMetrics.inflows/outflows` (`lib.rs:1671-1706`).
- Die Kontostände der Eigentümer zeigt `MoneyMetrics.owners` aus #54 [#54 E §1.12].
- CSV: ein Block nach den Haushalten, Spaltennamen wie in den Klammern oben.
- **`leerstand` in `mini`:** 1 (`c_flat_3`). Nach der Räumung im Szenario 2.
- **[F2] Profiltest von #88.** `city_headless/tests/profile.rs` prüft im Zweig von #88 eine Liste
  `system …` mit `count == runs` (`wt-88/…/profile.rs:48-59`). Sobald #88 gemergt ist, kommt
  `"system rent_tick"` in diese Liste (Commit 4a).

### 8.2 Abgang in den Kennzahlen

Ein geräumter Bewohner fehlt ab der Räumung in `AgentIndex`. Der Report muss das an drei Stellen
wissen:

- **`ShiftAttendance`** (`lib.rs:1850-1923`) prüft sonst jede Schicht nach der Räumung und meldet
  0 %. Neu **[F2]**: `residents_of` merkt sich je Bewohner zusätzlich seinen Haushalt
  (`HouseholdMember` beim Start, kein neuer Sim-Zustand). Der Abgang eines Bewohners ist die
  Endzeit des Vertrags seines Haushalts in `SimWorld::contracts().ended` (gehasht, nicht gekappt).
  Fassung 1 las dafür `RentEvents::MovedOut`; der Puffer ist ungehasht und auf 4096 gekappt, das
  widersprach 1.4. Wer ohne Vertrag geht (einzeln über `despawn_agent`, nur in Tests und
  Werkzeugen), fällt wie heute auf. Schichten, die nach dem Abgang beginnen, werden übersprungen. Eine Schicht, in die der
  Abgang fällt, zählt bis zum Abgang. Im Szenario ist der Geräumte arbeitslos, für #56 ist es
  Pflicht.
- **Offene Tasks:** `abort_task` mit `MovedOut` erzeugt `Aborted`, `handle_event` schließt den
  Task. `TaskDuration` sieht keinen hängenden Task.
- **Mittelwerte je Bewohner** (Schlaf, Mahlzeiten; `residents_n`) teilen weiter durch die
  Startzahl. Das ist im Szenario ein Fehler von 1/30 an zwei Tagen. Hingenommen und im Code
  vermerkt.

### 8.3 Erwartung `RentOnTime` (O15)

Geprüft am Ende jedes Spieltags: Jede Belastung des Tages ist pünktlich (`late` = 0), und kein
laufender Vertrag hat Rückstand. Ein Verstoß nennt Vertrag, Betrag und Mahnstufe. Aktiv in
`scenarios/mini_14_tage.ron` (neu, 15 Tage, damit zwei Zahltage drin sind) und später in
`mini_56_tage` (#58). Nicht in `mini_7_tage` (kein Zahltag) und nicht im Räumungsszenario.

### 8.4 Monitor

#60 baut die Vertragsansicht („Miete, Minderung, Rückstand, Mahnstufe, Kündigung und Räumung mit
Datum“). #55 liefert dafür `SimWorld::contracts()`, `drain_rent_events()` und die Kennzahlen. In
`city_monitor` ändert sich nichts.

---

## 9. Szenarien

### 9.1 `scenarios/zahlungsunfaehiger_mieter.ron` (neu)

```ron
// Szenario „Zahlungsunfähiger Mieter“ (Issue #55, Gate M2, Notiz 0031):
// `a_flat_4` (arbeitslos, allein) ohne Guthaben und ohne Wohnkostenanteil.
// Grundbedarf und Tafel tragen das Essen, die Miete bleibt offen. Fristen ab
// der ersten Fälligkeit (Tag 7): Mahnung Tag 8, zweite Mahnung Tag 14,
// Kündigung Tag 21, Räumung Tag 28, alles 08:00. Läuft in CI als
// Release-Test (city_headless/tests/zahlungsunfaehig.rs, Seeds 1–3).
Scenario(
    name: "Zahlungsunfähiger Mieter",
    district: "mini",
    seed: 1,
    days: 30,
    households: {
        "a_flat_4": (balance: Some(0), pantry_per_member: Some(6), housing_benefit: Some(false)),
    },
    expectations: [
        // Wie `mini_7_tage`; `CriticalNeeds` gilt bis zur Räumung, danach
        // gibt es den Haushalt nicht mehr.
        TaskDuration(max_minutes: 60, allowed_tags: ["sleep", "work"]),
        ShiftAttendance(min_share: 0.9),
        CriticalNeeds(needs: ["hunger", "thirst", "energy", "bladder", "hygiene"], below: 10.0, max_minutes: 120),
        OpeningTime(max_delay_minutes: 5),
        MoneyConservation,
        ItemConservation,
        ClosingTime(max_minutes_after_close: 15),
        // [#54] RepairTime: offen als O17 (Empfehlung: ohne).
    ],
)
```

**Assertions** im Release-Test `city_headless/tests/zahlungsunfaehig.rs`, je Seed 1–3, nach dem
Muster von `ohne_geld.rs` (zweiter Lauf im 5-Minuten-Raster mit Sim-Zugriff, Hash je Tag gleich
dem Report-Lauf):

1. **Kette, in dieser Reihenfolge und zu diesen Zeiten** (nur Ereignisse des Vertrags von
   `a_flat_4` aus `RentEvents`):
   - `Charged` Tag 7 08:00 mit `paid < charge.total()`;
   - `Reminder` Tag 8 08:00;
   - `SecondReminder` Tag 14 08:00 mit `fee == arrears_before.percent(5)`;
   - `Terminated` Tag 21 08:00 mit `eviction_at == Tag 28 08:00`;
   - `Evicted` und `MovedOut` Tag 28 08:00;
   - kein `Settled` dazwischen.
2. **Nach der Räumung:**
   - Der Haushalt fehlt in `Households`, seine Mitglieder in `AgentIndex`.
   - Kein Mitglied in `Reservations`, `Queues`, `Joints`, `Calls`.
   - Kein Posten bei einem Mitglied, keiner im Eigentum der Haushaltskasse.
   - Kein Agent in einem Ort von `a_flat_4`; Vertrag in `ended` mit `EndCause::Eviction`;
     `by_unit` ohne `a_flat_4`.
3. **Geld:**
   - `MoneyConservation` an allen Tagen grün;
   - Kautionskonto und Haushaltskasse 0;
   - `from_deposit == min(288 €, arrears)`, `refund == 288 € − from_deposit`,
    `written_off == arrears − from_deposit` (nach 2.3 liegt `arrears` zwischen 204,90 € und
    512,40 € **[F2]**; die genaue Höhe hängt vom Verbrauch ab, darum keine feste Zahl);
   - Abfluss „wegzug“ am Tag 28 == Kasse vor der Räumung + `refund`.
4. **Alle anderen Verträge** haben nur `Charged` mit `paid == total` (Tag 7, 14, 21, 28), nie
   Rückstand.
5. **`CriticalNeeds`** grün über alle 30 Tage, ebenso alle übrigen Erwartungen.
6. **Report:** `raeumungen` = 1 am Tag 29 (1-basiert), `leerstand` = 2 ab Tag 29.

### 9.2 `scenarios/mini_14_tage.ron` (neu, O15)

`mini`, Seed 1, 15 Tage, die Erwartungen von `mini_7_tage` plus `RentOnTime`. Release-Test
`city_headless/tests/miete.rs` (Seeds 1–3, Abnahme „jede Miete pünktlich“). In CI ein eigener
Schritt im Job „Simulation“ neben „Ohne Geld“.

### 9.3 Bestehende Szenarien

- `mini_7_tage`: endet vor Tag 7. **[F2]** In der CSV ändern sich ab Commit 3 die Zeilen `hash` und
  `geldmenge_cent` (7.1), ab Commit 7 kommen die neuen Zeilen dazu. Sonst bleibt sie gleich.
- `ohne_geld_14_tage`: Ab Tag 7 zahlen beide Haushalte die Miete aus dem Wohnkostenanteil. Im
  Szenario ist `c_flat_2` mit zwei Arbeitslosen besetzt (Notiz 0027:198), Einkommen 0, Anteil 168 €;
  die Zeile `c_flat_2` in 1.3 (Rentnerin, 148 €) gilt nur für das Standardviertel. Die 450 €
  Sozialleistung bleiben, weil der Anteil eine eigene Buchung ist.
  - **[F2] Gleich ist nur der Zahltag-Tick:** Direkt nach `rent_tick` am Tag 7 08:00 steht die
    Kasse von `a_flat_4` auf `K + 150 €` und die von `c_flat_2` auf `K + 300 €`, wie vor #55.
  - **Danach verschiebt sich das Verhalten:** Die übrigen 11 Haushalte zahlen ab Tag 7 168 €
    Miete. Ihr Geldkosten-Term (`money_cost`, `economy.rs:644-655`) ändert sich, die Ziehung kann
    kippen, und über die gemeinsamen Schlangen, den Kiosk-Bestand und die Tafel wirkt das auf die
    beiden Bezieher zurück. Fassung 1 forderte „Kassen je Tag gleich“; das ist nicht haltbar.
  - `ohne_geld.rs` prüft keine Kassenstände, nur Erwartungen, Hash je Tag zwischen den beiden
    Läufen, Tafel in Woche 1, Sozialleistung am Zahltag und einen Einkauf in Woche 2
    (`ohne_geld.rs:165-220`). Er soll unverändert grün bleiben; fällt er, ist die Ursache je Seed
    zu klären wie in Notiz 0027.
- `last_300` (14 Tage): ab Tag 7 Verhalten leicht verschoben (15.1), Laufzeit neu messen.
- `baeckerei_ohne_personal` (2 Tage): Hash und `geldmenge_cent` (Kautionskonten), sonst nichts.

---

## 10. Determinismus

- **Keine `HashMap`.** Alle neuen Sammlungen sind `BTreeMap`. Iteriert wird nach `ContractId`;
  Mitglieder beim Auszug nach `AgentId`; Eigentümer in den Zählern nach `AccountId`.
- **Kein Zufall.** #55 zieht keine Zahl aus einem RNG. Fristen, Beträge und Reihenfolgen sind
  ganzzahlig. Zahlungsmoral mit RNG des Haushalts ist Nicht-Ziel.
- **Rundung** nur über `Money::basis_points`/`percent` (Notiz 0019): Kaltmiete aus der Fläche und
  Säumnisgebühr.
- **Reihenfolge im Tick:** `rent_tick` in `Periodic` nach `weekly_payments` (2.1). Eine Räumung
  im Tick `t` wirkt auf die Aktionswahl erst ab `t + 1`.
- **Kopien des Viertels:** Verträge, Eigentümer und Kautionskonten tragen das Viertel im
  Schlüssel. Kopien laufen unabhängig.
- **Determinismusprüfung** **[F2]**: CI ruft `--check-determinism --days 3` ohne Szenario auf
  (`.github/workflows/ci.yml:58`). Das erreicht keinen Zahltag und prüft #55 also nicht. Den
  Determinismus der Miete belegen in CI nur:
  - Test 7d (`miete_lang.rs`, Ereignissprung == voller Lauf über 29 Tage, Release-Schritt);
  - der Hash-Vergleich je Tag in `zahlungsunfaehig.rs` (zweiter Lauf im 5-Minuten-Raster);
  - Test 7c und `rent_tick_only_on_grid_at_eight` im schnellen Testlauf.

  Neu in Commit 8: ein Release-Schritt `--check-determinism --scenario
  scenarios/zahlungsunfaehiger_mieter.ron` im Job „Simulation“ (`main.rs:224-276` kennt
  `--scenario`). Lokal im vollen Gate zusätzlich `mini_14_tage`.

---

## 11. Worauf sich der Entwurf stützt

### 11.1 #54 (Mängel, Handwerker, Eigentümer-Regel)

| Stelle | Quelle | wofür |
|---|---|---|
| `UnitKey("<viertel>/<einheit>")` | [#54 E §1.4] | `Contract.unit`, `by_unit`, Verweis auf Mängel |
| `Defects.open`/`closed` mit `unit`, `report.reported_at`, `fixed_at` | [#54 E §1.4] | `open_defects_of` für #56 (12.2) |
| `Defects::unreported`, `UnitIndex`, „Einheit mit möglichem Melder“ | [#54 E §1.4, §4.1] | Haken `on_unit_vacated` (4.4, im Zweig `moved_away`) |
| `indexes_match_rebuild` | [#54 E §13.2] | muss nach einer Räumung gleich bleiben |
| `OwnerDirectory.by_place` → `AccountId::owner` | [#54 E §1.6] | `landlord` (3.1, `debug_assert`) |
| `craft::on_agent_removed` in `despawn_agent` | [#54 E §7.3] | läuft beim Auszug mit (4.2 Schritt 5) |
| `CompensationKind::CancelOrder` | [#54 E §7.2] | läuft beim Abbruch mit `MovedOut` (4.2 Schritt 1) |
| `AbortReason::OrderCancelled = 11` | [#54 E §1.12] | `MovedOut = 12` |
| **[F2]** `FlowCategory::Deposit`, `Expectation::DepositBacked`/`CollectorIncome` | #79 (Pfand) | Namen `RentDeposit…` statt `Deposit…`; Reihenfolge der Anhänge an `FlowCategory` und `Expectation` folgt der Merge-Reihenfolge, Kennung ist der Diskriminant (1.6) |
| `FlowCategory::CraftServices` | [#54 E §1.10] | `HousingBenefit` danach |
| `Expectation::RepairTime` | [#54 E §9.2] | `RentOnTime` danach |
| `MoneyMetrics.owners` | [#54 E §1.12] | Eigentümerstände im Report |
| `maintenance_tick` in `Periodic` nach `household_tick` | [#54 E §3.2] | Reihenfolge (2.1) |
| Hash-Terme `Defects`, `CraftJobs` | [#54 E §10.1] | `Contracts` danach |
| Umbesetzung in `a_flat_5` (Handwerker, 600 €) | [#54 E §2.5, §20 O-Entscheidungen] | Rechnung 1.3 |
| Ausfallwelle ab Tag 21 im langen Lauf | [#54 E §16 R2] | R2 |
| R9 „Eigentümer ohne Geld nach 2.9“ | [#54 E §16] | entschärft: Eigentümer nehmen jetzt Miete ein |

**Fällt #54 hinter #55 zurück**, gilt:

- `UnitKey` wird in `rent.rs` angelegt; #54 übernimmt ihn dann.
- `on_unit_vacated` entfällt, `open_defects_of` gibt eine leere Liste („ohne #54 bleibt das Feld
  leer“, Issue).
- `MovedOut` bekommt die Kennung 11, `HousingBenefit` folgt direkt auf `WalkInCustomers`.
- Alles andere in #55 ist unabhängig von #54.

### 11.2 #52 und #50

| Stelle | Quelle | wofür |
|---|---|---|
| `HouseholdStartDef`, `HouseholdOverride`, vor `copy_district` | `district.rs:279-304`, `scenario.rs:37-60`, `:130-135` | `housing_benefit` (1.5) |
| `household::on_agent_removed` | `household.rs:1570-1598` | `on_household_leaving` (4.2) |
| **[F2]** `on_task_dropped` → `release` → `reassign` | `household.rs:1514-1556`, `:1253-1310` | darum `on_household_leaving` vor dem ersten Abbruch (4.2 Schritt 0) |
| Tafel-Schwelle 50 €/Mitglied | `balance.ron:141` | Rest 150 € liegt darüber (1.3) |
| `BenefitStats` | `economy.rs:518-549` | Feld `housing` |
| Wochentakt, `funds_changed`, `settle_queues` | `economy.rs:830-945` | Wohnkostenanteil; Abschluss in `rent_tick` |
| `close_household_account`, `depart_with` | `world.rs:403-424`, `goods.rs:2010-2048` | Wegzug (4.2) |

---

## 12. Schnittstellen für #56 (2.10), nicht umgesetzt

### 12.1 Minderung im Betrag

```rust
/// Minderung der Kaltmiete für die Woche bis `now` (2.10). In #55: 0.
pub(crate) fn reduction_for(_world: &World, _contract: &Contract, _now: SimTime) -> Money {
    Money::ZERO
}
```

- `weekly_charge` und der Wohnkostenanteil rufen dieselbe Funktion (1.3, 2.2). #56 ersetzt nur
  den Körper. Die Verrechnung „tageweise bei der nächsten Fälligkeit“ (#61 Q17) liest die Defekte
  der letzten Woche aus `Defects.closed` (14 Tage aufbewahrt [#54 E §1.4]).
- `Charge.reduction` steht im Hash und in `RentEvent::Charged`. Damit kann #56
  `Expectation::RentReduction` prüfen.
- Die Minderung wirkt auf die Kaltmiete, nicht auf die Nebenkosten (`total = cold − reduction +
  utilities`). Das ist eine Regel für #56; hier ist nur der Platz vorbereitet.

### 12.2 Offene Mängel des Vertrags

```rust
/// Offene Defekte in der Einheit des Vertrags, nach `DefectId` (E2).
pub fn open_defects_of(world: &World, contract: ContractId) -> Vec<DefectId>
```

Abgeleitet über `Contract.unit` und `Defect.unit` [#54]. Nicht im Vertrag gespeichert, sonst
stünde derselbe Zustand doppelt im Hash.

### 12.3 Kündigung durch den Mieter und Auszug

- `ContractStatus::NoticeByTenant { at, moves_out_at }` hängt #56 an (Kennung 2);
  `EndCause::TenantNotice` bekommt die Kennung 2 (**[F2]** nach `Dissolved` = 1).
- **[F2]** Am Auszugstag gibt es keinen Wohnkostenanteil mehr (1.3); das gilt für
  `NoticeByTenant` ohne weitere Änderung, weil `weekly_payments` dieselbe Funktion
  `moves_out_at()` fragt.
- `rent_tick` Schritt 1 fragt `contract.status.moves_out_at()`. Das liefert in #55 `eviction_at`
  bei `Terminated`. #56 ergänzt nur einen Arm.
- `move_out(world, hh, EndCause::TenantNotice, now)` mit derselben Kautionsabrechnung: „Kaution
  erstattet, abzüglich offener Rückstände“ (Issue #56) ist 4.2 Schritt 2.
- Eine Kündigung durch den Mieter beendet einen laufenden Mahnvorgang nicht. Kommt die Räumung
  früher, gilt sie. Das ist eine Regel für #56; #55 sorgt nur dafür, dass beide Zeitpunkte über
  dieselbe Funktion laufen.
- Der Report schließt Abgänge schon aus der Schichtzeit aus (8.2). #56 braucht dafür nichts Neues.

---

## 13. Testplan

### 13.0 Bestehende Tests, die sich ändern

**[F2]** Ergebnis einer Suche nach Tests, die über einen Zahltag laufen (auch über einen Parameter
oder einen Report-Tag ≥ 7), `weekly_payments` direkt aufrufen oder einen Haushalt auflösen. Die
Suche war eine Textsuche ohne Testlauf; was sie übersehen hat, zeigt das schlanke Gate von Commit 3
bzw. 4a. Commits nach dem neuen Schnitt (14).

| Test | Datei | Änderung | Commit |
|---|---|---|---|
| `populate_opens_accounts` | `economy/tests.rs:263-322` | +13 Kautionskonten je Viertel; `total_opening` + 13 × 288 €; Zählung `2 × (n + 8 + n)` mit Kopie | 3 |
| Hash-Vergleiche gegen feste Werte (falls vorhanden) | `world.rs`, `city_headless/src/tests.rs` | neue Werte mit Begründung „Kautionskonten, Verträge, `BenefitStats.housing`“ | 3 |
| `weekly_wages_reach_every_household` | `economy/tests.rs:328-436` | Kassendifferenz = Einkommen + Sozialleistung + Wohnkostenanteil − gezahlte Miete; Filter „nur Ströme der Betriebe“ lässt am Zahltag `Rent`, `Utilities` (4a) und `HousingBenefit` (4b) zu; bis Tag 14 keine `Rent { late: true }` | 4a, 4b |
| **[F2]** `inflows_are_booked_before_debits` | `economy/tests.rs:444-520` | Der Test prüft die Reihenfolge von #50, nicht die Miete. Er setzt `reg.balance.rent = RentBalance::default()` (Beträge 0): Verträge entstehen mit Miete 0, `rent.rs` bucht nichts (2.2), der Wohnkostenanteil ist 0. Damit gelten „Abbuchungen zuletzt“, `outflow(Utilities) == income` und die Kasse von `greedy` unverändert. Ohne das scheiterten alle drei (Buchungen `Rent`/`Utilities` nach den Daueraufträgen, +312 € Nebenkosten der Eigentümer, Miete von `greedy`) | 4a |
| **[F2]** `members_override_removes_income` | `economy/tests.rs:943-970` | `pay_on_day_seven` ruft nur `weekly_payments`; darin fließt jetzt der Wohnkostenanteil. Neu: `balance − before == social + housing` und `housing == 168 €` (zwei Arbeitslose, Einkommen 0, Bruttomiete 168 € ≤ 200 €) | 4b |
| `money_conservation_reports_day_and_amount` | `city_headless/src/tests.rs:573-640` | am Zahltag zusätzlich Abfluss „versorger“ (4a) und Zufluss „wohnkostenanteil“ (4b); Summenformel mit beiden | 4a, 4b |
| **[F2]** `leaving_household_books_moving_away` | `economy/tests.rs:764-785` | Abfluss „Wegzug“ == Restguthaben + 288 € Kautionserstattung (4.4); Kautionskonto 0; Vertrag in `ended` mit `EndCause::Dissolved` | 6a |
| **[F2]** `spontaneous_chore_after_payday`, `event_jump_equals_full_run_over_deadline_and_payday` | `household/tests.rs:1248-1272`, `:1129-1175` | **unverändert erwartet** (gerechnet): `apt_1` der Testwelt hat 96 Zellen = 24 m², Bruttomiete 36 € + 6 € = 42 €. Ab 4a: Kasse 300 €, zahlbar 0, Rückstand 42 €, Kasse bleibt 300 €. Ab 4b: 300 € + 42 € Anteil, 42 € gezahlt, Kasse 300 €. Die Prüfung „Kasse == 2 × Grundbedarf“ hält also; der zweite Test vergleicht nur beide Läufe | – (in 4a und 4b laufen lassen) |
| **[F2]** `benefit_recipients_are_counted`, `benefit_not_counted_when_booking_fails` | `economy/tests.rs:820-900` | unverändert erwartet: geprüft werden nur `SocialBenefit` und `recipients`; `housing` ändert sich außerhalb des Zahltags nicht, die Gleichheit von `BenefitStats` hält | – |
| **[F2]** `wage_bookings_are_aligned_and_fast_path_equivalent`, `default_payday_is_aligned_and_fast_path_equivalent` (über `assert_payday_aligned_and_fast_path_equivalent`) | `economy/tests.rs:523-584` | unverändert erwartet: Die neuen Buchungen (`Rent`, `Utilities`, `HousingBenefit`) liegen alle auf Zahltag 08:00 und auf dem Raster, die Prüfung „jede Wochenbuchung genau um 08:00“ hält; voller Lauf und Sprung buchen gleich | – (in 4a und 4b laufen lassen) |
| **[F2]** `weekly_debit_reaches_the_queue` | `tasks/tests.rs:2595-2660` | unberührt: Die Testwelt legt den Haushalt von Hand an (`register_household`), ohne `populate_district`, also ohne Vertrag | – |
| **[F2]** Profiltest | `city_headless/tests/profile.rs` (Stand #88) | `"system rent_tick"` in die Liste mit `count == runs` (8.1) | 4a, sobald #88 gemergt ist |
| Literale `UnitDef`, `HouseholdStartDef`, `HouseholdOverride`, `SocialBenefitDef` | `city_content` (Tests, `registry.rs`, Validator-Tests), `scenario.rs` | neue Felder `None`/0 | 2 |
| `tagesablauf__*.snap` | `city_sim/tests/snapshots` | **unverändert** erwartet (zwei Tage, vor Tag 7) | – |
| CSV-Test | `city_headless/src/tests.rs` | neue Zeilen angehängt | 7 |

### 13.1 Akzeptanzpunkte → Tests

Die schnellen Tests laufen in `city_sim` auf der Haushalt-Testwelt (`test_support::household_world`,
`ai_test`, `apt_1` gehört `landlord_a`, `test_support.rs:23-31`). Sie setzen `first_payment_week:
0` und, wo genannt, `UnitDef.rent` fest. Die langen Läufe sind Release-Tests in `city_headless/tests`.
**[F2]** Wo ein Test feste Kassenstände prüft, setzt er die Uhr und ruft `weekly_payments` und
`rent_tick` direkt auf, wie `pay_on_day_seven` (`economy/tests.rs:792-795`). So gibt es keinen
Verbrauch und keine Zuflüsse dazwischen, die vom Seed abhängen.

| Nr. | Akzeptanzpunkt (Issue #55) | Test(s) | Ort | Commit |
|---|---|---|---|---|
| 1a | **Gate**, Kausalkette mit Fristen | `dunning_chain_follows_plan_deadlines`: Haushalt ohne Einkommen, `housing_benefit: false`, Kasse 0; Ereignisse aus `RentEvents` zu Tag 0 08:00 (Belastung), 1 (Mahnung), 7 (zweite, Gebühr = 5 % des überfälligen Rückstands), 14 (Kündigung, `eviction_at` Tag 21), 21 (Räumung); Ereignissprung, 22 Tage | `rent/tests.rs` | 5 (bis Kündigung), 6b |
| 1b | dito, im Viertel | Release-Test 9.1 Nr. 1–3 auf `zahlungsunfaehiger_mieter` (Seeds 1–3) | `city_headless/tests/zahlungsunfaehig.rs` | 8 |
| 1c | danach entfernt, ohne Reservierung, Warteplatz, Ware; Wohnung leer; Erhaltung | `move_out_leaves_no_trace`: Mitglied A an der Kasse des Kiosks mit unbezahlter Ware im Joint mit dem Verkäufer, Mitglied B in der Schlange, dann `rent::move_out` direkt (6a) bzw. Räumung per `force_eviction_for_test` (6b); danach 4.2 „Was danach gilt“ vollständig, Verkäufer bricht mit `PartnerMissing` ab, Ware zurück in der Auslage, `ItemConservation`, `conservation_gap == 0`. **[F2]** Dazu derselbe Ablauf im vollen Lauf und mit Ereignissprung bis zwei Stunden nach dem Auszug, Hash alle 5 Minuten gleich (der Verkäufer wacht bei `now + 1`) | `rent/tests.rs` | 6a, 6b |
| 2 | `CriticalNeeds` grün bis zur Räumung | Szenario 9.1 (Erwartungen) | Release-Test | 8 |
| 3a | Abbuchung lässt den Rest stehen | `payment_keeps_basic_need_reserve` **[F2]**: ein Arbeitsloser allein, `housing_benefit: false`, Startguthaben 50 €, Bruttomiete `R` = 168 € (fest über `UnitDef.rent` 162 € + 6 € Nebenkosten aus 24 m²); Uhr auf Montag 08:00, `weekly_payments` (Kasse danach 50 € + 150 € = 200 €), dann `rent_tick` → gezahlt 50 €, Rückstand 118 €, Kasse 150 € | `rent/tests.rs` | 4a |
| 3b | Nachzahlung, sobald Geld da ist | `arrears_paid_back_daily_when_cash_returns` **[F2]**: Ausgang wie 3a; Dienstag 10:00 `test_support::credit` 100 € (Erhaltung bleibt); Uhr auf Mittwoch 08:00, `rent_tick` direkt → `PaidLate` 100 € = Kasse 250 € − Rest 150 €, Rückstand 18 €; Donnerstag 08:00 nichts. Variante im Lauf: geprüft gegen `Kasse unmittelbar vor rent_tick − Rest` aus dem Buchungsprotokoll, nicht gegen eine feste Zahl | dito | 4a |
| 4a | Begleichen vor der Kündigung beendet den Vorgang | `settling_before_termination_ends_dunning`: Rückstand ab Tag 0, Geld am Tag 13; Nachzahlung Tag 14 08:00 im Schritt 2, `Settled`, keine Kündigung, keine Räumung, Stufe `None` | dito | 5 |
| 4b | Grenze: Zahlung im Kündigungstick | `paying_at_termination_tick_prevents_termination` (Schritt 2 vor 3) | dito | 5 |
| 4c | Zahlung nach der Kündigung hält die Räumung nicht auf (O8) | `payment_after_termination_does_not_stop_eviction` | dito | 6b |
| 5 | `mini` mit Standard-Balancing: jede Miete pünktlich über 14 Spieltage | `mini_14_tage` mit `RentOnTime` (Release-Test `miete.rs`, Seeds 1–3, 15 Tage: Zahltage 7 und 14); dazu schnell `mini_household_rents_are_affordable` (rechnet die Tabelle aus 1.3 aus dem Content nach: zahlbar bei `K = 0` ≥ Bruttomiete je Haushalt) | `city_headless/tests/miete.rs`, `economy/tests.rs` | 4b, 8 |
| 6a | Räumung: Kaution, Rückstand, Restguthaben, „Wegzug“ | `eviction_settles_deposit_arrears_and_rest`, Fall a: Rückstand 100 € < Kaution 288 € → 100 € an den Vermieter, 188 € Erstattung, Wegzug = Kasse + 188 €, `written_off` 0 | `rent/tests.rs` | 6a |
| 6b | dito, Rückstand > Kaution | Fall b: Rückstand 400 € → 288 € an den Vermieter, `written_off` 112 €, Erstattung 0, Wegzug = Kasse; Buchungen `RentDepositSettlement`, `MovingAway` in dieser Reihenfolge, keine `RentDepositRefund` (Betrag 0, **[F2]**). Bei O16 (b): Kaution 336 €, Fall a Erstattung 236 €, Fall b `written_off` 64 € | dito | 6a |
| 7a | Hash enthält Verträge, Rückstände, Mahnstufen | `hash_changes_with_contract_arrears`, `…_with_dunning_stage`, `…_with_contract_status` (je eine Änderung, anderer Hash). **[F2]** Alle drei in Commit 3, weil alle Felder samt `Terminated` dort angelegt werden (1.1) | `world.rs` | 3 |
| 7b | Ereignisse nicht im Hash | `rent_events_are_not_hashed` (Puffer leeren, Hash gleich) | dito | 5 |
| 7c | Ereignissprung == voller Lauf | `rent_fast_path_matches_full_run`: Testwelt, verkürzte Fristen (1/2/3/2 Tage) und `first_payment_week: 0`, Kette bis zur Räumung an Tag 5; Hash je Tag gleich im vollen und im Sprunglauf (debug) | dito | 6b |
| 7d | dito, über die volle Kette | `insolvent_tenant_fast_path_matches_full_run_29_days`: Testwelt, Plan-Fristen, 29 Tage; `cfg_attr(debug_assertions, ignore)`, in CI im Release-Schritt | `city_sim/tests/miete_lang.rs` | 6b |
| 8 | `mini_7_tage`, Determinismus, Snapshots | CI; **[F2]** CSV gleich bis auf `hash` und `geldmenge_cent` (ab 3) und die neuen Zeilen (ab 7); Snapshots unverändert; Determinismus-Check wie 10 | CI | 1–9 |

### 13.2 Weitere Tests

| Test | Zweck | Commit |
|---|---|---|
| `cold_rent_from_floor_area` | 384 Zellen → 144,00 €; 284 → 106,50 €; Rundung über `basis_points` (ungerade Zellenzahl, halber Cent) | 2 |
| `rent_rejected_on_non_apartment`, `rent_balance_deadlines_validated` | Ladeprüfung 3.3, Regeln 1–6 | 2 |
| **[F2]** `rent_warns_keep_above_basic_need_and_cap_below_rent` | Warnungen 3.3 Regeln 7 und 8 | 2 |
| `unit_rent_overrides_area` | `UnitDef.rent` gewinnt | 3 |
| `contracts_for_every_npc_household_only` | 13 Verträge in `mini`; keiner für `a_flat_2`, `c_flat_3`, Läden | 3 |
| `contract_ids_stable_and_distinct_in_copies` | ID aus Viertel und Wohnung; `mini_2` andere IDs, eigene Kautionskonten | 3 |
| `deposit_accounts_hold_deposit_from_start` | Stand = Kaution, `conservation_gap == 0` am Start | 3 |
| `rent_indexes_match_rebuild` | `by_tenant`, `by_unit` = Neubau aus `active` nach jedem Tag | 3, 6a |
| **[F2]** `zero_rent_books_nothing` | `RentBalance::default()`: über zwei Zahltage keine Buchung mit Zweck `Rent`, `Utilities`, `HousingBenefit` oder `RentDeposit…`, kein abgelehnter Eintrag im Protokoll; Kasse genau auf dem Rest → `Charged` mit `paid` 0, keine Buchung | 4a |
| `utilities_go_to_supplier_even_without_rent` | O2 Variante B: Mieter zahlt 0, Eigentümer führt 24 € ab | 4a |
| `rent_tick_only_on_grid_at_eight` | Tick 08:00 + 1 und 07:55 tun nichts; voller Lauf über einen Montag gleich Sprung | 4a |
| `housing_benefit_tops_up_without_cliff` | Proptest: Einkommen 0…2000 € in 1-€-Schritten; `Einkommen + Grundbedarf + Anteil` ist monoton nicht fallend und erreicht ≥ `B + W`, solange `Einkommen ≤ B + W` | 4b |
| `housing_benefit_respects_cap_and_flag` | Obergrenze; `housing_benefit: false` → 0; Grundbedarf unverändert | 4b |
| `second_reminder_fee_once_per_case` | Gebühr einmal je Vorgang; neuer Vorgang nach `Settled` darf wieder | 5 |
| `fee_rounds_commercially` | 5 % von 168,10 € = 8,405 € → 8,41 € | 5 |
| `rent_continues_after_termination` | Belastung am Montag nach der Kündigung (O8) | 5 |
| `move_out_aborts_tasks_with_compensations` | `Aborted(MovedOut)`, `ReturnGoods` lief, kein Malus | 6a |
| `move_out_does_not_reassign_chores` **[F2]** | Zwei-Personen-Haushalt; Mitglied A hat die Haushaltsaufgabe `InProgress` mit laufendem Task, Mitglied B ist frei. Nach `move_out`: `counters.reassigned` und `counters.opened` unverändert, kein `Assigned` an B zu irgendeinem Zeitpunkt, Tagesdatensatz weg. Gegenprobe ohne Schritt 0 (Test-Schalter) zählt `reassigned` + 1 | 6a |
| `move_out_cancels_own_repair_order` [#54] | Auftrag mit `JobOrigin::Task` des Mitglieds wird storniert | 6a |
| `vacated_unit_leaves_reporter_index` [#54] | ungemeldeter Defekt in der geräumten Wohnung fällt aus `unreported`, bleibt offen; `indexes_match_rebuild` grün; **[F2]** dasselbe nach Auflösung ohne `move_out` | 6a |
| **[F2]** `dissolving_household_ends_contract` | 4.4: alle Mitglieder einzeln über `despawn_agent`; Vertrag in `ended` mit `Dissolved`, Kautionskonto 0, Erstattung im „Wegzug“, Indizes leer, Erhaltung; danach ein Zahltag ohne Belastung und Mahnung | 6a |
| **[F2]** `no_housing_benefit_on_eviction_day` | Vertrag mit `Terminated { eviction_at = Montag 08:00 }` und `housing_benefit: true`: am Räumungstag Grundbedarf ja, Wohnkostenanteil nein; „Wegzug“ = Kasse ohne Anteil | 6b |
| `departed_resident_skips_attendance` | geräumter Bäcker (Testwelt) erzeugt nach dem Abgang keine `Schichtzeit`-Verstöße; **[F2]** Abgang aus `contracts().ended`, auch wenn `RentEvents` vorher geleert wurde | 7 |
| `rent_metrics_match_counters` | Report-Spalten = Tagesdifferenzen der Zähler; `leerstand` 1 in `mini` | 7 |
| `rent_on_time_reports_contract_and_amount` | absichtlich zu teure Wohnung (`UnitDef.rent`) → Verstoß mit Vertrag und Betrag | 7 |

### 13.3 Testhelfer

- `test_support::rent_world(roles, balance, rent)`: `household_world` mit fester Miete und
  Fristen.
- `SimWorld::force_eviction_for_test(contract, at)` (Feature `test-hooks`): setzt `Terminated`
  mit `eviction_at`. Den Rest macht der normale Takt.
- `test_support::credit(sim, household, amount)`: Buchung aus einem Betriebskonto mit Dispo. Die
  Erhaltung bleibt, anders als bei `credit_without_counter_booking`.

---

## 14. Commit-Plan

### Gates

**Schlankes Gate** (jeder Commit):

- `cargo fmt --check`;
- `cargo clippy -p city_core -p city_content -p city_sim -p city_headless --all-targets -- -D warnings`;
- `cargo test -p city_content -p city_sim -p city_headless`;
- `./scripts/check-sim-deps.sh`;
- `city_headless --scenario scenarios/mini_7_tage.ron` mit Erwartungen, Seed 1.

**Volles Gate** (Commits 4b, 6b, 8):

- schlankes Gate;
- `mini_7_tage` auf den Seeds 1–36;
- `--check-determinism --days 3` wie in CI; ab Commit 8 zusätzlich `--check-determinism
  --scenario` auf `zahlungsunfaehiger_mieter` (auch in CI) und `mini_14_tage` (lokal) **[F2]**;
- Release-Tests `ohne_geld`, `miete`, `zahlungsunfaehig`, `miete_lang`;
- Laufzeitprofil (`city_headless/tests/profile.rs`), `last_300`. Die Messung folgt **nach** #88,
  weil die Kerne bis dahin belegt sind.

**CSV-Vergleich** **[F2]**. Vor jedem Commit wird die CSV von `mini_7_tage` (Seed 1) Byte für Byte
mit dem Vor-Commit verglichen. Erlaubt ist nur, was die Spalte „CSV und Hash“ nennt. Fassung 1
behauptete „CSV gleich“ für Commit 3 und „Hash gleich“ für Commit 4; beides war falsch, weil die
CSV die Zeilen `hash` und `geldmenge_cent` enthält (Vorbemerkungen) und `BenefitStats.housing`
den Hash ändert. Deshalb legt Commit 3 jetzt alle gehashten Felder an (1.1).

| # | Commit | Inhalt | CSV und Hash von `mini_7_tage` | Angepasste und neue Tests |
|---|---|---|---|---|
| 1 | `sim: despawn_agent als freie Funktion (#55)` | `despawn_agent_in`, `close_household_account_in` (4.1) | CSV und Hash gleich | – |
| 2 | `content: Abschnitt rent, Miete je Wohnung, Wohnkostenanteil-Schalter (#55)` | `RentBalance` mit `Default` (Beträge 0), `UnitDef.rent`, `floor_cells`, `cold_rent`, `HouseholdStartDef.housing_benefit`, `HouseholdOverride.housing_benefit`, `SocialBenefitDef.housing_cap_per_household`, Ladeprüfung 3.3 mit Warnungen 7 und 8; **`balance.ron` noch ohne Werte** | CSV und Hash gleich (Felder ungenutzt) | Literale, Validator-Fälle, `cold_rent_from_floor_area`, Warnungen |
| 3 | `sim: Mietverträge und Kautionskonten (#55)` | `rent.rs` mit **allen** Typen aus 1.1 (`Contract` vollständig, `ContractStatus::Terminated`, `DunningStage`, `EndCause` 0–1, `RentCounters`), `plan_contracts`, `contract_id`, `AccountId::RentDeposit`, `BenefitStats.housing` (leer), Hash-Term, Accessor `contracts()`; Werte in `balance.ron` (3.4) | **Hash ändert sich** (einziges Mal); CSV: Zeilen `hash` und `geldmenge_cent` (+374 400 Cent, 13 Kautionen) an jedem Tag, sonst gleich | `populate_opens_accounts`, 7a (alle drei), 13.2 Entstehung, `rent_indexes_match_rebuild` |
| 4a | `sim: Miete im Wochentakt und Nachzahlung (#55)` | `rent_tick` Schritte 2, 4, 5 mit Rasterwache; `BookingPurpose::Rent`, `Utilities`; Nebenkosten Variante B; Nullwache; `RentEvents` (`Charged`, `PaidLate`, `UtilitiesUnpaid`); Profilliste (#88) | gleich Commit 3 | 3a, 3b, `inflows_are_booked_before_debits`, `weekly_wages_…`, `money_conservation_…`, `zero_rent_books_nothing`, `utilities_go_to_supplier_even_without_rent`, `rent_tick_only_on_grid_at_eight` |
| 4b | `sim: Wohnkostenanteil der Sozialleistung (#55)` | Anteil in `weekly_payments` (1.3); `FlowCategory::HousingBenefit`; `BookingPurpose::HousingBenefit`; Eintrag in `BenefitStats.housing` | gleich Commit 3 | `members_override_removes_income`, `weekly_wages_…`, `money_conservation_…`, `housing_benefit_*`, `mini_household_rents_are_affordable` |
| 5 | `sim: Mahnwesen und Kündigung (#55)` | Schritt 3, Gebühr, Setzen von `Terminated`, Ereignisse `Reminder`, `SecondReminder`, `Terminated`, `Settled` | gleich Commit 3 | 1a (bis Kündigung), 4a, 4b, 7b, 13.2 Mahnwesen |
| 6a | `sim: Auszug in die Außenwelt (#55)` | `move_out` (4.2, Schritt 0 bis 6), `settle_deposit`, `AbortReason::MovedOut`, Haken `on_household_leaving`, `on_household_dissolved` und `on_unit_vacated` [#54] im Zweig `moved_away` (4.4); getestet über direkten Aufruf von `rent::move_out` | gleich Commit 3 | 1c (direkt), 6a, 6b, `leaving_household_books_moving_away`, 13.2 Auszug, `dissolving_household_ends_contract` |
| 6b | `sim: Räumung im Takt (#55)` | Schritt 1 in `rent_tick`; kein Wohnkostenanteil am Auszugstag (1.3); `force_eviction_for_test`; `miete_lang.rs` | gleich Commit 3 | 1a (bis Räumung), 1c (über den Takt, voller Lauf gegen Sprung), 4c, 7c, 7d, `no_housing_benefit_on_eviction_day` |
| 7 | `headless: Mietkennzahlen, RentOnTime, Abgang (#55)` | `RentMetrics`, CSV-Block, `Expectation::RentOnTime`, Abgang in der Schichtzeit aus `contracts().ended` (8.2) | Hash gleich; CSV: neue Zeilen angehängt (Werte 0, `leerstand` 1, `kaution` 3744 €) | CSV-Test, 13.2 Report |
| 8 | `scenarios: Zahlungsunfähiger Mieter, mini 14 Tage, CI (#55)` | `zahlungsunfaehiger_mieter.ron`, `mini_14_tage.ron`, Release-Tests `zahlungsunfaehig.rs`, `miete.rs`, CI-Schritte im Job „Simulation“ (Release-Tests, `--check-determinism --scenario scenarios/zahlungsunfaehiger_mieter.ron`) | – | 1b, 2, 5 |
| 9 | `docs: Notiz 0031, Plan-Verweise, Messung (#55)` | `docs/decisions/0031-mietvertraege-mahnwesen-raeumung.md`, README-Tabelle, Notiz 0019 Verweis „Miete baut nicht auf Daueraufträgen auf“, Umsetzungsplan 2.9 „umgesetzt“, Messtabelle 15.2 im PR | – | – |

Alle Commits sind in `mini_7_tage` ohne Verhaltensänderung, weil die erste Miete an Tag 7 fällt.
Hash und CSV ändern sich nur in Commit 3 (Zeilen `hash`, `geldmenge_cent`) und Commit 7 (neue
Zeilen). Geschätzte Größe mit Tests **[F2]**: 3 etwa 500 Zeilen, 4a etwa 450, 4b etwa 250, 6a
etwa 450, 6b etwa 300, die übrigen unter 300. **Ein Issue, ein PR** (O14, entschieden durch die DoD
„ein Pull Request pro Issue“ und #61 Q32): Das Verhalten ändert sich erst ab Tag 7, und jeder
Commit ist für sich prüfbar.

---

## 15. Verhaltensänderungen und Messung

### 15.1 Erwartete Verschiebungen (gerechnet, nicht gemessen)

- **`mini_7_tage`:** keine. Kassen, Bedürfnisse und Aufgaben sind bis Tag 7 08:00 gleich. Der
  Hash ändert sich mit Commit 3 (Kautionskonten, Verträge, `BenefitStats.housing`), die CSV in den
  Zeilen `hash` und `geldmenge_cent` (7.1). Die Snapshots bleiben gleich.
- **`ohne_geld_14_tage`** **[F2]**: Dort besteht `c_flat_2` aus zwei Arbeitslosen (Umbesetzung im
  Szenario, Notiz 0027:198), beide Haushalte haben also Einkommen 0. Ihr Anteil ist je 168 € und
  deckt die Miete ganz. Gleich wie vor #55 ist nur die Kasse der beiden direkt nach `rent_tick` am
  Tag 7 08:00 (`K + 150 €` bzw. `K + 300 €`). Ab dann verschiebt sich das Verhalten, weil die
  übrigen 11 Haushalte Miete zahlen (nächster Punkt) und das über Schlangen, Kiosk-Bestand und
  Tafel auf die beiden zurückwirkt (9.3). Erwartet wird: `ohne_geld.rs` bleibt grün.
- **14 Tage `mini` und `last_300`, Tage 7–13:** Haushalte mit Einkommen haben nach dem Zahltag
  168 € weniger. Der Geldkosten-Term der Aktionswahl (`money_cost`, `economy.rs:644-655`) teilt
  den Preis durch die Kasse. Bei Kassen über 500 € und Preisen von 2,50 € ändert sich der Term um
  Hundertstel Punkte, die Ziehung unter den besten drei aber kann kippen. Kleine Verschiebungen
  ab Tag 7 sind also zu erwarten. Sie sind kein Ziel und werden nur benannt.
- **Geldmenge:** Die Eigentümer nehmen 1872 € Kaltmiete je Woche ein und führen 312 € an den
  Versorger ab. Ausgeben können sie es nur für Reparaturen [#54]. Die Geldmenge wächst weiter
  strukturell (#61 Q13, R5).
- **Wohnkostenanteil in `mini`:** 316 € je Woche (`a_flat_4` 168 €, `c_flat_2` 148 €).

### 15.2 Messung (Merge-Bedingungen)

Auf Seeds 1–36, Release, nach #88:

| Größe | Grenze |
|---|---|
| `mini_7_tage`: Seeds mit allen Erwartungen | wie main (36/36 nach #52) |
| `mini_7_tage`: CSV | gleich bis auf `hash`, `geldmenge_cent` (+374 400 Cent) und die neuen Zeilen **[F2]** |
| `mini_14_tage`: `RentOnTime` | 36/36 |
| `zahlungsunfaehiger_mieter`: Kette 9.1 Nr. 1 | 36/36 (Seeds 1–3 in CI) |
| `zahlungsunfaehiger_mieter`: alle Erwartungen | 36/36; sonst Ursache je Seed wie in Notiz 0027 |
| `ohne_geld_14_tage`: Kasse von `a_flat_4`/`c_flat_2` direkt nach `rent_tick` Tag 7 08:00 **[F2]** | `K + 150 €` bzw. `K + 300 €` (`K` = Kasse vor dem Zahltag), auf allen Seeds |
| `ohne_geld_14_tage`: ab dann **[F2]** | Verschiebung erlaubt; `ohne_geld.rs` grün auf 36/36, sonst Ursache je Seed |
| Laufzeit `mini_7_tage`, `last_300` | ≤ +3 % gegen den Stand nach #54 |

Dazu informativ: Hunger-Minimum und Tafelgänge von `a_flat_4` je Woche im Räumungsszenario,
Rückstand am Räumungstag, Forderungsausfall.

---

## 16. Risiken

| Nr. | Risiko | Wahrscheinlichkeit | Wirkung | Gegenmaßnahme |
|---|---|---|---|---|
| R1 | Der Szenario-Haushalt hungert im 30-Tage-Lauf: Er behält nach dem Zahltag 150 € statt 150 € + Rest wie in „Ohne Geld“, und 30 Tage sind ungemessen | mittel | hoch (Gate) | Messung 15.2; Startvorrat 6 wie „Ohne Geld“; als Notbremse Startvorrat im Szenario erhöhen, nicht die Grenze lockern |
| R2 | Der 30-Tage-Lauf ist der erste CI-Lauf über die Ausfallwelle von #54 (Mehrpersonen-Hähne ab Tag 21 [#54 E §16 R2]). `CriticalNeeds` kann aus diesem Grund fallen, nicht wegen #55 | mittel | mittel | Ursache je Seed trennen; Befund an #58; als letzte Möglichkeit `ScenarioDef.objects` [#54] im Szenario mit Begründung |
| R3 | `move_out` außerhalb von `Execute`: verwaiste Weckzeiten, Joints, Schlangen | gering | mittel | Bestehendes `despawn_agent` deckt Freigaben ab; Abbruch vorher mit `abort_task`; `settle_queues`; Test 1c |
| R4 | Der Report verliert Bewohner (Schichtzeit, Mittelwerte) | sicher bei #56 | mittel | Abgang aus `contracts().ended` (8.2, **[F2]**); Test `departed_resident_skips_attendance` |
| R5 | Die Geldmenge wächst strukturell (Eigentümer sammeln Miete) | sicher | gering in M2 | Kennzahl je Eigentümer; Entscheidung in #58 (#61 Q13, O13) |
| R6 | Ein Eigentümer kann die Nebenkosten nicht abführen (O2 Variante B, kein Dispo) | gering (10 000 € Start, Mieteingang) | gering | Zähler `utilities_unpaid`, Ereignis; kein Abbruch |
| R7 | `b_flat_2` hat nur 2 € Spielraum (1.3). Eine kleine Preisänderung in #58 macht die Rentnerin säumig | mittel (bei O3 a) | mittel | O3 b (stufenlos) fängt das ab; `RentOnTime` in `mini_14_tage`/`mini_56_tage` |
| R8 | #54 ändert sich (`UnitKey`, Haken, Kennungen) | mittel | gering | Markierungen [#54], 11.1; vor Commit 3 gegen den gemergten Stand prüfen |
| R9 | Der Wohnkostenanteil verdeckt Zahlungsprobleme im Jahreslauf: Niemand wird je geräumt | sicher | gering | gewollt (#61 Q1); Kennzahl `wohnkostenanteil` macht die Abhängigkeit sichtbar |
| R10 | Verträge im Hash wachsen mit jeder Räumung (`ended` dauerhaft) | gering | gering | ein Datensatz je Auszug; in M5 bei Neuvermietung neu bewerten (E8) |
| R11 | Debug-Laufzeit der langen Tests | sicher | gering | Release-Tests mit `cfg_attr(debug_assertions, ignore)` und eigenen CI-Schritten wie `ohne_geld` |
| R12 **[F2]** | #79 (Pfand) und #55 hängen beide an `FlowCategory` und `Expectation` an; wer zuerst merged, bekommt die kleinere Kennung | sicher | gering | Kennungen nur anhängen; der zweite PR rebasiert und hängt hinten an. Namen getrennt (`RentDeposit…` gegen `Deposit`, 1.2) |
| R13 **[F2]** | Haushalt löst sich ohne `move_out` auf (Werkzeug, Test, spätere Intents) | mittel | mittel | Haken `on_household_dissolved` (4.4), `debug_assert`, Test `dissolving_household_ends_contract` |

---

## 17. Offene Fragen

**[Peter]** heißt: Das muss Peter entscheiden. Fragen ohne Markierung entscheidet der Entwurf. E2 und E5
in 17.2 sind entschieden, brauchen aber Peters Bestätigung, weil sie vom Issue bzw. von Notiz 0019 abweichen.
Sie stehen hier, damit sie sichtbar bleiben und Peter sie kippen kann.

### 17.1 Fragen an Peter

**[F2]** Die Nummern bleiben wie in Fassung 1, weil der Text sie zitiert. Fragen, die Issue, Plan
oder #61 schon beantworten, stehen jetzt in 17.1b. Neu sind O16 und O17.

| Nr. | Frage | Optionen | Empfehlung |
|---|---|---|---|
| O1 **[Peter, Spielgefühl]** | Miethöhe | (a) 1,50 €/m² Kaltmiete, 0,25 €/m² Nebenkosten je Woche: 96 m² → 144 + 24 €; (b) Plan-Ziel schon jetzt über den Verkäuferlohn (520 €/6 Tage → 2 Tage ≈ 173 € für 71 m² → 2,44 €/m² → 236 € für 96 m²; die meisten Rentner brauchen dann den Wohnkostenanteil); (c) 1,00 €/m² (96 €; Miete beißt kaum) | (a). Alle 13 Haushalte zahlen ohne Hilfe außer `a_flat_4` und `c_flat_2` (1.3). Das Plan-Ziel (`projektplan.md:158`) setzt dann 4.6: Aushilfslohn ≈ 53 € je Tag (zwei Tage = 106,50 € = Kaltmiete der Startwohnung). Unterschiede je Haus (z. B. Haus C billiger, weil kalt) erst in #58 über `UnitDef.rent` |
| O2 **[Peter, Regel]** | Wer zahlt die Nebenkosten an wen? | (A) Mieter zahlt Kaltmiete an den Eigentümer und Nebenkosten direkt an den Versorger. Dann braucht eine Teilzahlung eine Aufteilung (zuerst Nebenkosten oder anteilig mit Rundung), und es gibt zwei Gläubiger und zwei Rückstände; die Kaution müsste den Versorger bedienen. (B) Mieter zahlt die Bruttomiete an den Eigentümer; der Eigentümer führt die Pauschale am Zahltag voll an den Versorger ab, auch wenn der Mieter nicht zahlt | (B): ein Gläubiger, ein Rückstand, Kaution einfach; entspricht der Vorauszahlung im echten Mietrecht. Der Geldstrom „Nebenkosten → Versorger“ aus dem Issue bleibt erhalten, nur der Absender ist der Eigentümer |
| O3 **[Peter, Regel]** | Wohnkostenanteil: Wer bekommt ihn, wie hoch ist die Obergrenze? | (a) nur Bezieher des Grundbedarfs bekommen die Bruttomiete bis zur Obergrenze („zusätzlich zum Grundbedarf“). Kante an der Schwelle: 300 € Einkommen → 168 € Anteil, 301 € → 0 €; (b) stufenlose Aufstockung bis Grundbedarf + Bruttomiete (1.3) | (b), Obergrenze 200 € je Haushalt. Notiz 0019 hat dieselbe Kante beim Grundbedarf verworfen. Bei (a) läge `c_flat_2` bei +42 € je Woche, `b_flat_2` hat 2 € Spielraum (R7) |
| O4 **[Peter, Regel]**, **[F2]** eingeengt | Grundbedarf-Rest: eigenes Feld oder `basic_need_per_member`? (Dass ein Grundbedarf-Rest bleibt, legen Issue und #61 Q14 fest.) | (a) eigenes Feld `rent.keep_per_member`, Startwert 150 € (= Grundbedarf); (b) kein Feld, `basic_need_per_member` lesen; (c) eigenes Feld mit 50 € (= Tafel-Schwelle) | (a). Eigenes Feld, damit #58 getrennt kalibrieren kann; die Ladeprüfung warnt, wenn es über dem Grundbedarf liegt (3.3 Regel 7). Bei (c) zahlt der Szenario-Haushalt 100 € je Woche aus dem Grundbedarf, wird kaum säumig und hungert schneller; die Kette hielte nur knapp |
| O6 **[Peter, Regel]** | Teilzahlung und Bagatellgrenze | (a) Der Vorgang endet nur bei Rückstand 0; eine Teilzahlung hält die Fristen nicht an; keine Bagatellgrenze; (b) Kündigung erst ab Rückstand ≥ einer Wochenmiete; (c) Teilzahlung setzt die Frist zurück | (a), wie der Plan. Säumig wird in M2 nur, wer zu wenig hat; im Standardviertel zahlt jeder (1.3). Eine Grenze wie (b) erst, wenn #58 sie braucht. **Folge der Reihenfolge 2 → 3 → 4:** Ein Haushalt, der jeden Montag den alten Rückstand ganz nachzahlt, die neue Miete aber nicht voll deckt, beginnt jede Woche einen neuen Vorgang. Er bekommt jeden Dienstag eine Mahnung und erreicht nie die zweite Mahnung oder die Kündigung. Das ist als Regel vertretbar (er zahlt ja, nur eine Woche zu spät), Peter soll es aber wissen; Alternative wäre, `overdue_since` nur bei Rückstand 0 **nach** Schritt 4 zurückzusetzen |
| O7 **[Peter, Regel]** | Basis der Säumnisgebühr | (a) 5 % des **überfälligen** Rückstands im Takt der zweiten Mahnung, vor der am selben Tag fälligen Miete, einmal je Vorgang; (b) 5 % einer Wochenmiete; (c) 5 % je Woche Rückstand | (a): Der Wortlaut „Säumnisgebühr“ zur zweiten Mahnung; eine Gebühr je Vorgang |
| O8 **[Peter, Spielgefühl]**, **[F2]** eingeengt | Läuft die Miete nach der Kündigung bis zur Räumung weiter? (Dass eine Zahlung nach der Kündigung die Räumung nicht aufhält, folgt aus dem Issue, 17.1b.) | (a) ja, Belastung an jedem Montag bis zur Räumung; der Rückstand wächst, die Kaution deckt weniger; (b) nein, ab der Kündigung keine Belastung mehr | (a): Der Vertrag läuft bis zur Räumung; so rechnen 2.3 und das Szenario (drei Belastungen). (b) wäre ein Kandidat für den Spieler in M4 zusammen mit einer Schonfrist |
| O11 **[Peter, Regel]** | Wie wird der Szenario-Haushalt zahlungsunfähig? | (a) Schalter `housing_benefit: Some(false)` je Wohnung (`HouseholdStartDef`, `HouseholdOverride`); (b) Miete der Wohnung im Szenario über die Obergrenze setzen (`UnitDef.rent`), Anteil gekappt; (c) Obergrenze für das ganze Szenario 0 (trifft auch `c_flat_2`) | (a), wie das Issue („keinen Wohnkostenanteil“). Das ist kein Einkommen als Betrag; O7 aus #52 bleibt unberührt |
| O15 **[Peter, Regel]** | Neue Erwartung `RentOnTime`? (In #52 hat Peter für die Tafel „Test statt Erwartung“ gewählt, O8.) | (a) `Expectation::RentOnTime` in `mini_14_tage` und später `mini_56_tage`; (b) nur ein Test | (a): #58 braucht im Jahreslauf die Aussage „niemand gerät in Rückstand“ als Erwartung, sonst fiele eine schleichende Räumung erst am Laufende auf |
| O16 **[Peter, Regel]**, **[F2]** neu | Basis der Kaution: „zwei Wochenmieten“ (Issue, `projektplan.md:418`) | (a) 2 × Kaltmiete: 288 € je Vertrag, 3744 € in `mini`; (b) 2 × Bruttomiete: 336 € je Vertrag, 4368 € in `mini`. Bei (b) ändern sich: `geldmenge_cent` +436 800 statt +374 400 Cent, `populate_opens_accounts`, `leaving_household_books_moving_away` (Erstattung 336 €), Test 6a (Erstattung 236 €), 6b (`written_off` 64 €), Szenario: Kaution deckt bis 336 € des Rückstands (204,90–512,40 €) | (a): Die Kaution bemisst sich wie im echten Mietrecht an der Kaltmiete, die Nebenkosten sind eine Vorauszahlung. Fassung 1 hatte (a) stillschweigend gewählt |
| O17 **[Peter, Regel]**, **[F2]** neu | `RepairTime` [#54] im Szenario „Zahlungsunfähiger Mieter“ (30 Tage) | (a) ohne: Das Szenario prüft die Mietkette; Reparaturzeiten prüfen die Szenarien von #54; (b) mit, wie in den Mängel-Szenarien, damit jeder Lauf über 14 Tage sie prüft | (a). Der Lauf geht als erster CI-Lauf über die Ausfallwelle ab Tag 21 [#54 E §16 R2]; ein Fehlschlag aus #54 hielte sonst das Gate von #55 auf. Die Reparaturzeit steht informativ in der Messung (15.2) |

### 17.1b Durch Issue, Plan oder #61 entschieden (frühere Fragen) **[F2]**

#61 sagt: „Bei den offenen Fragen in Abschnitt 3 gilt jeweils die **Empfehlung** als Festlegung“
(`i61.md:4`). Diese Fragen aus Fassung 1 sind deshalb keine Fragen an Peter mehr. Notiz 0031 nennt
sie mit Quelle.

| Nr. | Frage | Entscheidung | Quelle |
|---|---|---|---|
| O5 | Bezug der Fristen | (a) alle auf die Fälligkeit: Tag 7 → 8 → 14 → 21, Räumung Kündigung + 7 = Tag 28 | Plan „Eine Woche Rückstand“, „Zwei Wochen Rückstand“ (`projektplan.md:460-463`) und Issue „Nach einer Woche / Nach zwei Wochen“ beschreiben eine Dauer des Rückstands; „Eine Woche nach der Kündigung“ |
| O8, Teil | Hält eine volle Zahlung nach der Kündigung die Räumung auf? | Nein | Issue: „Begleicht der Haushalt den Rückstand **vor** der Kündigung, ist der Vorgang beendet“ |
| O9 | Verrechnung bei der Räumung | (a) nur die Kaution gegen den Rückstand; Rest abschreiben; die ganze Kasse geht als „Wegzug“ | #61 Q11 und Issue „Die Kaution wird gegen den Rückstand verrechnet. Das Restguthaben geht … ‚Wegzug‘“ |
| O10 | Wie verschwinden Geräumte? | (a) sofort um 08:00, wo immer sie sind (4.3); ein Auszugs-Task ist Thema für M3/M5 | Issue: „Laufende Tasks brechen mit Kompensationen ab, danach `SimWorld::despawn_agent` für alle Mitglieder“ |
| O12 | Leerstand und Spielerwohnung | (a) kein Vertrag für `Player` und `Vacant`; für Leerstand keine Nebenkosten | Issue „Nicht dazu: Mietvertrag des Spielers“; Nebenkosten zahlt die „Vertragspartei laut Mietvertrag“ (`projektplan.md:400`) |
| O13 | Geldsenke der Eigentümer | (a) nicht in #55; Kennzahl je Eigentümer; #58 kalibriert | #61 Q13: „Das Gate verlangt nur die Erhaltung … Die Bandbreite wird kalibriert“ |
| O14 | PR-Schnitt | (a) ein PR, Commits 1–9 (mit 4a/4b, 6a/6b) | DoD des Issues „ein Pull Request pro Issue“; #61 Q32 nennt 2.9 nicht als Teilungskandidaten |

### 17.2 Vom Entwurf entschieden

| Nr. | Frage | Entscheidung |
|---|---|---|
| E1 | `ContractId`-Schema | `generated_id("contract", "<viertel>/<wohnung>")`. Spätere Verträge derselben Wohnung (M5) aus einem Zähler ohne `GENERATED_ID_BIT` (3.2). Regel in Notiz 0031 |
| E2 **[Peter, Regel]** | Mängelverweis im Vertrag speichern? (Das Issue nennt „Verweis auf offene Mängel“ als Vertragsfeld.) | Nein, abgeleitet über `UnitKey` (`open_defects_of`, 12.2). Sonst stünde derselbe Zustand doppelt im Hash. Weicht vom Wortlaut des Issues ab, darum zur Bestätigung |
| E3 | Reihenfolge im Takt | Räumung → Nachzahlung → Mahnstufen → Belastung (2.2) |
| E4 | Räumung vor oder nach den Zuflüssen des Zahltags? | Nach: `rent_tick` läuft nach `weekly_payments`. Der Lohn der Vorwoche ist verdient, und ein System an einer Stelle bleibt einfacher. Folge: Lohn, Rente und Grundbedarf des Räumungstags gehen mit dem Restguthaben als „Wegzug“ hinaus (bei O9 a). **[F2]** Den Wohnkostenanteil gibt es am Auszugstag nicht (`moves_out_at() ≤ now`, 1.3), weil die Miete dieser Woche nie belastet wird; das gilt auch für #56 |
| E5 **[Peter, Notiz]** | Miete als Dauerauftrag? | Nein: Teilzahlung ist mit `Ledger::transfer` nicht möglich. `StandingOrders` bleibt für feste Abbuchungen; Notiz 0031 vermerkt die Abweichung von 0019 („Miete baut darauf auf“). Weicht von einer geschriebenen Entscheidung ab, darum zur Bestätigung |
| E6 | Wohnkostenanteil als eigene Kategorie? | Ja, `FlowCategory::HousingBenefit`. So bleiben die Zahlen der Sozialleistung (und `ohne_geld.rs`) gleich, und #58 sieht den Strom getrennt |
| E7 | Kaution: Konto je Vertrag oder Sammelkonto | je Vertrag (1.2) |
| E8 | Beendete Verträge aufbewahren | dauerhaft in `ended` (ein Datensatz je Auszug); in M5 neu bewerten |
| E9 | Fristen als Konstanten oder in `balance.ron`? | in `balance.ron` mit den Plan-Werten als Standard. Tests können sie verkürzen (13.1 Nr. 7c) |
| E10 | Gebäude der Stadt mit NPC-Haushalt | kein Vertrag, Warnung der Ladeprüfung |
| E11 | Erste Fälligkeit | dieselbe Woche wie der erste Lohn (`first_payment_week`), kein eigenes Feld (#61 Q15) |
| E12 | Nachzahlung täglich 08:00 statt 04:00 | 08:00: derselbe Takt wie die Fälligkeit, alle Fristen fallen auf ihn |
| E13 **[F2]** | Auflösung eines Haushalts ohne `move_out` | Haken `on_household_dissolved` mit Kautionsabrechnung und `EndCause::Dissolved` (4.4) |
| E14 **[F2]** | Name des Kautionskontos | `AccountId::RentDeposit`, `BookingPurpose::RentDepositSettlement`/`RentDepositRefund`; „Deposit“ gehört dem Pfand (#79) |
| E15 **[F2]** | Hash-Wechsel im Commit-Plan | ein Wechsel in Commit 3: alle gehashten Felder dort angelegt (1.1, 14) |
| E16 **[F2]** | Abgang im Report | aus `contracts().ended` und dem Haushalt des Bewohners beim Start, nicht aus `RentEvents` (8.2) |

**Zeitpunkt der Entscheidungen** **[F2]**. O1–O4, O11 und O16 vor Commit 2/3 (Content, Formel,
Kautionshöhe). O6–O8 vor Commit 5. O15 vor Commit 7. O17 vor Commit 8.

---

## 18. Entscheidungsnotiz 0031 (Gliederung)

`docs/decisions/0031-mietvertraege-mahnwesen-raeumung.md`, Status „vorgeschlagen“, Phase 2 (M2,
Aufgabe 2.9, Issue #55). Eintrag in `docs/decisions/README.md`.

- **Kontext:** #61 Q1, Q9–Q15, Q32, Q34; #79 (Namensraum „Deposit“ für Pfand); Notiz 0019 (Daueraufträge, Wochentakt, Wohnkostenanteil
  angekündigt); Notiz 0027 (Tafel-Schwelle gegen die Miete prüfen); #54 (Eigentümer als Regel).
- **Entscheidung:**
  1. Vertrag als Datenobjekt; ID-Schema (E1); kein Speichern der Mängel (E2).
  2. Kautionskonto je Vertrag (`AccountId::RentDeposit`, E14), Kaution aus der Kaltmiete (O16).
  3. Miete nicht als Dauerauftrag (E5); Teilzahlung bis zum Rest (O4); Nachzahlung täglich 08:00.
  4. Nebenkosten (O2), Wohnkostenanteil (O3, E6), Miethöhe (O1).
  5. Mahnwesen: Fristen (O5), Teilzahlung (O6), Gebühr (O7), nach der Kündigung (O8), Reihenfolge
     im Takt (E3).
  6. Auszug: `move_out` mit Haushaltsaufgaben vor dem Abbruch, Verrechnung (O9), sofort (O10),
     Haken für #52 und #54; Auflösung ohne `move_out` (E13).
  7. Szenario-Schalter (O11), Erwartung `RentOnTime` (O15).
  8. Was Issue, Plan und #61 schon festlegen (17.1b), mit Quelle.
- **Alternativen:** die verworfenen Optionen aus 17.
- **Folgen:** Messung 15.2; Hashes; offene Punkte:
  - Geldsenke (O13);
  - Auszugs-Task (O10 b);
  - Spieler-Vertrag (4.1);
  - Schonfrist für den Spieler (volle Zahlung nach der Kündigung heilt; M4, 4.9);
  - Neuvermietung (M5, E1).

---

## 19. Abgrenzung

| Issue | bekommt von #55 | macht selbst |
|---|---|---|
| #54 (2.8, vorher) | Mieteinnahmen der Eigentümer (entschärft [#54 E §16 R9]); Aufruf `on_unit_vacated` | Mängel, Handwerker, Eigentümer-Regel |
| #56 (2.10) | `reduction_for`, `Charge.reduction`, `open_defects_of`, `ContractStatus`/`EndCause` zum Anhängen, `move_out`, Kautionsabrechnung, Abgang im Report | Zufriedenheit, Minderung, Kündigung durch den Mieter |
| #57 (2.11) | – | – (Erkältung ohne Bezug zur Miete) |
| #58 (2.12) | `RentOnTime`, Kennzahlen, `mini_14_tage` als Vorlage für `mini_56_tage`; Befund Geldsenke | Balancing der Mieten, Geldsenke |
| #60 (2.14) | `contracts()`, `RentEvents`, Kennzahlen | Vertragsansicht, Warnungen |
| 4.1/4.9 (Spieler) | Vertrag, Mahnwesen, `move_out` als Muster | Vertrag der Startwohnung, Notunterkunft statt Außenwelt, Nachrichten |
| 4.10 (Speicherstand) | stabile IDs, feste Kennungen, `EndCause` erweiterbar | Serialisierung, `LayoutChanged` |
| M5 (Vermietung) | `ContractId`-Regel für Folgeverträge (E1), `ended` | Inserat, Bewerber, Neuvermietung |

**Kritik am Entwurf.**

- **Die Mahnkette ist im Standardviertel tot.** Mit Wohnkostenanteil zahlt jeder (1.3). Das
  Mahnwesen läuft nur im Szenario. Das ist gewollt (#61 Q1), macht die Kette aber zum reinen
  Gate-Mechanismus, bis Zahlungsmoral (M5) oder der Spieler (M4) kommt.
- **`b_flat_2` mit 2 € Spielraum** ist ein Zufall der Zahlen. Mit O3 b ist das kein Risiko; mit
  O3 a eine Falle für #58 (R7).
- **Sofortiges Verschwinden** (O10 a) ist im Headless unsichtbar, im begehbaren Viertel (M3)
  sichtbar falsch.
- **Gerechnet:** Rest, Saldo und Rückstand am Räumungstag sind aus Content-Werten abgeleitet.
  Die 30 Tage für den Szenario-Haushalt (R1) sind nicht gemessen.

---

## 20. Änderungen in Fassung 2

Grundlage ist die Prüfung von Fassung 1 gegen den Code (`src-65`, `b2a8c00`), Issue #55, #61, den
Entwurf #54 und #79. Jeder Befund wurde im Code nachgelesen, ohne Build und ohne Test. Alle 17
Befunde treffen zu. Kein Befund wird abgelehnt; bei drei Befunden ist der vorgeschlagene Fix
anders oder nur zum Teil übernommen (Spalte „Entscheidung“).

| Nr. | Befund | Nachgelesen | Entscheidung | Geändert in |
|---|---|---|---|---|
| 1 (HOCH) | `on_household_leaving` kommt zu spät; `abort_task` verteilt Haushaltsaufgaben neu | ja: `drop_task` → `on_task_dropped` → `release` → `exclude_and_reassign` → `reassign` (`household.rs:1514-1556`, `:1253-1310`), Zähler `:1300`/`:1306` | angenommen: Haken als Schritt 0 vor jedem Abbruch; `release` kehrt dann bei `in_progress_by` zurück (`:1541`). Test mit Aufgabe `InProgress` und zweitem Mitglied, prüft `reassigned` und `opened` | Vorbemerkungen, 0, 4.2, 11.2, 13.2 |
| 2 (HOCH) | brechende Tests fehlen in 13.0 | ja: `inflows_are_booked_before_debits` (`economy/tests.rs:444-520`), `members_override_removes_income` (`:943-970`) | angenommen, Fix teils anders: Der erste Test bekommt `RentBalance::default()` (Miete 0, keine Buchung) statt eines erweiterten Filters, weil er die Reihenfolge von #50 prüft, nicht die Miete. Der zweite prüft `social + housing` mit `housing == 168 €`. Eigene Suche ergab weitere Fälle: `leaving_household_books_moving_away` bricht (Befund 5), `spontaneous_chore_after_payday` und `event_jump_…_payday` bleiben gerechnet grün, `weekly_debit_reaches_the_queue` ist unberührt | Vorbemerkungen, 13.0 |
| 3 (HOCH) | „CSV gleich“ und „Hash gleich“ stimmen nicht | ja: Zeilen `hash` (`lib.rs:402`) und `geldmenge_cent` (`:444`); `BenefitStats::hash_into` schreibt Längen (`economy.rs:537-547`) | angenommen mit der zweiten Variante: Commit 3 legt alle gehashten Felder an (samt `Terminated`, `DunningStage`, `fee_charged`, `BenefitStats.housing`). Damit ein Hash-Wechsel. CSV-Vergleich „gleich bis auf `hash` und `geldmenge_cent` (+374 400 Cent)“. Der Vorschlag „7a nach Commit 5“ entfällt dadurch: `Terminated` gibt es ab Commit 3 | Vorbemerkungen, 1.1, 1.3, 5, 7.1, 9.3, 13.1 Nr. 7a/8, 14, 15 |
| 4 (HOCH) | „Kassen je Tag gleich“ in `ohne_geld` nicht haltbar | ja: alle 13 Haushalte laufen (`scenarios/ohne_geld_14_tage.ron`); `ohne_geld.rs` prüft keine Kassen (`:165-220`) | angenommen: Merge-Bedingung auf die Kasse direkt nach `rent_tick` Tag 7 08:00 verengt; danach Verschiebung erlaubt, `ohne_geld.rs` grün | 1.3, 9.3, 15.1, 15.2 |
| 5 (HOCH) | Auflösung ohne `move_out` lässt verwaisten Vertrag | ja: `despawn_agent` ist `pub`, Zweig `moved_away` schließt die Kasse (`world.rs:365-372`) | angenommen: `rent::on_household_dissolved` vor `close_household_account`, `EndCause::Dissolved` (Kennung 1; #56 und 4.10 rücken auf 2 und 3), Zähler `dissolved`, `debug_assert`, Test. `on_unit_vacated` [#54] zieht in denselben Zweig und deckt so beide Wege ab | 0, 1.1, 1.4, 1.6, 4.2, 4.4 (neu), 5, 7.2, 12.3, 13, 16 R13, 17.2 E13 |
| 6 (HOCH) | Wohnkostenanteil am Räumungsmontag | ja: `weekly_payments` läuft vor `rent_tick`, gekündigte Verträge stehen in `active` | angenommen: kein Anteil, wenn `moves_out_at() ≤ now`; gilt auch für #56; Test; E4 ergänzt | 1.3, 2.2, 5, 12.3, 13.2, 17.2 E4 |
| 7 (MITTEL) | Namenskonflikt „Deposit“ mit Pfand (#79) | ja: #79 legt `FlowCategory::Deposit` und `DepositBacked` an; Plan `:550`, `:850-922`; `FlowCategory` wird über den Diskriminanten gehasht (`economy.rs:362`) | angenommen: `AccountId::RentDeposit`, `RentDepositSettlement`, `RentDepositRefund`; Abhängigkeit zu #79 in 1.6, 11.1, R12 | 0, 1.1, 1.2, 1.3, 1.6, 3.1, 4.2, 7.1, 8.1, 11.1, 16, 17.2 E14, 18 |
| 8 (MITTEL) | Ladeprüfung und Nullbuchungen | ja: `Ledger::transfer` lehnt 0 ab (`economy.rs:209-211`) | angenommen: Warnungen 7 und 8 in 3.3; jede Buchung in `rent.rs` nur bei Betrag > 0; Test `zero_rent_books_nothing` | 1.3, 1.5, 2.2, 3.3, 4.2, 13.2 |
| 9 (MITTEL) | Fragen an Peter teils entschieden, teils fehlend | ja: Issue-Wortlaut, `projektplan.md:400`, `:418`, `:460-463`, #61 Q11, Q13, Q14, Q32 und `i61.md:4` | angenommen. Nummern bleiben stabil. O5, O9, O10, O12, O13, O14 und der Teil von O8 stehen jetzt in 17.1b mit Quelle; O4 und O8 sind eingeengt; neu O16 (Basis der Kaution) und O17 (`RepairTime` im Szenario) | 9.1, 17.1, 17.1b (neu), 18 |
| 10 (MITTEL) | Testspezifikation 3a, 3b, 1c, fehlende Tests | ja: `weekly_payments` läuft vor der Miete; Verbrauch der Testwelt; Wecken des Partners bei `now + 1` (`execution.rs:1596`) | angenommen: 3a/3b rufen `weekly_payments` und `rent_tick` direkt mit gesetzter Uhr wie `pay_on_day_seven`, mit festgelegten Rollen und `housing_benefit: false`; 1c mit vollem Lauf gegen Sprung; neue Tests `no_housing_benefit_on_eviction_day`, `dissolving_household_ends_contract`, `zero_rent_books_nothing` | 4.2, 6, 13.1, 13.2 |
| 11 (MITTEL) | Commits 4 und 6 zu groß | – (Einschätzung) | angenommen: 4a Miete und Nachzahlung, 4b Wohnkostenanteil; 6a `move_out` samt Haken, getestet über direkten Aufruf; 6b Räumung im Takt mit `force_eviction_for_test`, 7c/7d. Bezeichnungen 4a/4b/6a/6b statt neuer Nummern, damit die Verweise stabil bleiben | 13, 14, 17 (Zeitpunkte) |
| 12 (NIEDRIG) | falscher Code-Beleg zu `Utilities` | ja: auch `economy/tests.rs:167`, `:462-502`, `:640-661`, `tasks/tests.rs:2616` | angenommen | Vorbemerkungen |
| 13 (NIEDRIG) | Determinismus-Check in CI | ja: `ci.yml:58` `--check-determinism --days 3` ohne Szenario; `main.rs:224-243` liest `--scenario`, `:268` wertet `--check-determinism` auf derselben Konfiguration aus | angenommen: so benannt; neuer CI-Schritt `--check-determinism --scenario scenarios/zahlungsunfaehiger_mieter.ron` in Commit 8 | Vorbemerkungen, 10, 14 |
| 14 (NIEDRIG) | `departed` liest den gekappten Ringpuffer | ja: `RentEvents` ist ungehasht und gekappt (1.4) | angenommen, Fix anders: kein neues gehashtes Feld. `residents_of` (`lib.rs:667-698`) merkt sich den Haushalt beim Start; der Abgang ist die Endzeit des Vertrags in `contracts().ended` | 1.4, 8.2, 13.2, 17.2 E16 |
| 15 (NIEDRIG) | Untergrenze des Rückstands | ja: `504 + 0,05 × (168 − 150) − 300 = 204,90 €` | angenommen: 204,90–512,40 € | 2.3, 9.1 |
| 16 (NIEDRIG) | `mieteinnahmen` ist brutto | ja: `RentCounters.received` zählt die Bruttomiete | angenommen: Spalte heißt `miete_brutto` (`received_gross`); netto = `miete_brutto − nebenkosten` | 8.1 |
| 17 (NIEDRIG) | Profiltest von #88 | ja: `wt-88/crates/city_headless/tests/profile.rs:48-59` | angenommen: `"system rent_tick"` in Commit 4a, sobald #88 gemergt ist | 8.1, 13.0 |

**Selbst gefunden beim Einarbeiten.**

- `leaving_household_books_moving_away` bricht durch Befund 5 (Wegzug + 288 €) und steht jetzt in
  13.0.
- `baeckerei_ohne_personal` ändert wie `mini_7_tage` auch `geldmenge_cent` (9.3).
- Das Ereignis `Evicted` passt nicht zur Auflösung; dafür gibt es `RentEventKind::Dissolved` (1.4).
- `on_unit_vacated` braucht auf dem Weg über `move_out` die Wohnung, obwohl `by_tenant` schon leer
  ist; sie kommt aus dem entnommenen `Household`-Datensatz (4.4).
- `assert_payday_aligned_and_fast_path_equivalent` (`economy/tests.rs:523-584`) bleibt gerechnet
  grün (13.0).

## 21. Entscheidungen Peter (2026-12-17)

Alle Empfehlungen übernommen: O1 (a) 1,50 €/m² kalt + 0,25 €/m² Nebenkosten; O2 (B) Bruttomiete an Eigentümer, der abführt; O3 (b) stufenlos bis Grundbedarf + Bruttomiete, Obergrenze 200 €; O4 (a) `keep_per_member` = 150 €; O6 (a) Vorgang endet nur bei Rückstand 0; O7 (a) 5 % des überfälligen Rückstands einmal je Vorgang; O8 (a) Miete läuft bis zur Räumung; O11 (a) Schalter `housing_benefit: false`; O15 (a) `RentOnTime` in `mini_14_tage` (später `mini_56_tage`); O16 (a) Kaution 2 × Kaltmiete; O17 (a) Räumungsszenario ohne `RepairTime`; E2 Mängel über `UnitKey` abgeleitet; E5 Miete nicht als Dauerauftrag (Abweichung von 0019, festgehalten in 0031).
