# Abgleich Entwurf #55 (Fassung 2) gegen den Code

**Stand (2026-12-17):**

- `origin/main` = `8cad9ce` (#109, #105 Hungerfalle, gemergt während des Abgleichs). Darunter `0843b66` mit 2.8a (#107), #103 (Laufzeit #88) und #104 (#65, Notiz 0030).
  - Inhaltlich ist `8cad9ce` gleich dem Branch `claude/hungerfalle-105` (`git diff` leer).
  - Worktree: `/tmp/claude-0/s/506113077142/scratchpad/wt-55`, Branch `claude/miete-55`, angelegt auf `0843b66`. Er muss vor Commit 1 auf `8cad9ce` gebracht werden (neu anlegen oder main mergen, kein rebase).
- 2.8b liegt auf `claude/maengel-54b` (`2f5b677`), gelesen in `wt-54b`, 6 Commits über main.
  - Uncommittet sind `mini.ron` (Wasser in der Notunterkunft) und `household/tests.rs`.
  - Noch nicht im Branch: Kennzahlen, `RepairTime`, die Szenarien und Notiz 0028.
  - Nachgesehen zum Schluss: `mini.ron` ist inzwischen als `b5de978` committet (7 Commits über main), und in `wt-54b` läuft gerade ein Merge von `8cad9ce` (MERGE_HEAD gesetzt, Dateien von #109 gestaged). `RepairTime` und Notiz 0028 fehlen weiter. An den Befunden ändert das nichts.
- #105 war beim Lesen `origin/claude/hungerfalle-105` (`d26e04b`, PR #109). Gelesen wurde nur der Diff gegen `0843b66`. Inzwischen ist er als `8cad9ce` auf main.

**Methode:** Gelesen wurde nur, ohne Build und ohne Test. Zeilen ohne Zusatz beziehen sich auf `0843b66`. „(#109: …)“ nennt die Zeile nach dem Merge von #105 und gilt damit **für den heutigen main `8cad9ce`**. Stichprobe auf `8cad9ce` bestätigt: `household.rs` `reassign :1514`, `on_task_dropped :1796`, `release :1816`, `on_agent_removed :1852`, Rasterwache `:1261`; Tafel-Schwelle `balance.ron:156`. Wo „nach #109“ steht, heißt das jetzt „auf main“. Für Zeilen in der Haupttabelle ohne #109-Zusatz in Dateien, die #109 geändert hat (`balance.rs`, `balance.ron`, `city_headless/src/tests.rs`, `household/tests.rs`, `test_support.rs`), gilt Abschnitt 2, Spalte 3; `test_support.rs` hat sich nur ab `:479` um eine Zeile verschoben.

**Markierung:** **[Peter]** heißt, der Punkt berührt Spielgefühl, Regeln oder eine Notiz. Er ist hier nicht entschieden, sondern nur aufgelistet (Abschnitt 5).

---

## 0. Kurzfazit

- **Commits 1 und 2 sind nicht blockiert.**
  - `world.rs` fassen weder 2.8b noch #105 an.
  - Commit 2 berührt `balance.rs` und `balance.ron`. Dort hat #105 (`8cad9ce`) `HouseholdBalance` und dessen Tests geändert. Ohne Konflikt nur, wenn `claude/miete-55` vorher auf `8cad9ce` gebracht wird (A0).
  - 2.8b ändert `city_content/tests/validator.rs`. Neue Validator-Tests aus Commit 2 gehören deshalb besser in eine eigene Datei oder in die Testmodule von `district.rs`/`balance.rs`.
- **`on_unit_vacated` gibt es nicht**, weder in 2.8a noch in 2.8b. #55 muss den Haken selbst anlegen (6a).
  - Ein Haken nur über `home` reicht nicht: `UnitIndex.with_reporter` enthält auch Einheiten, in denen jemand Personal ist.
  - Empfehlung: bei jedem Entfernen eines Agenten neu bauen (A1).
- **Die Report-Teile von #54 fehlen noch:** `Expectation::RepairTime`, `MoneyMetrics.owners`, `DayMetrics.maintenance` und die Mängel-Szenarien.
  - `city_headless/src/lib.rs` ist seit `b2a8c00` unverändert.
  - Commits 7 und 8 setzen also 2.8b auf main voraus.
- **#88 ist gemergt.** Der Profiltest steht in `crates/city_headless/tests/profile.rs:47-59`. `"system rent_tick"` kommt in 4a ohne Vorbehalt dazu.
- **#105 macht `last_300` zur Erwartungs-Prüfung.** Seit #105 prüft `last_300` `CriticalNeeds` für Hunger (unter 5, 240 min) und Energie (unter 10, 120 min) über 14 Tage. Die Verschiebung ab Tag 7, die #55 auslöst, trifft damit eine Erwartung. `last_300` mit Erwartungen gehört ins volle Gate.
- **Testplan 13.0 ist unvollständig:**
  - `money_metrics_skip_households_that_moved_away` bricht in 6a.
  - `commuters_stay_fed` läuft über den Zahltag.
  - Feste Hash-Werte gibt es in keinem Test.
- **#109 ist gemergt** (`8cad9ce`). Die Spalten „main“ und „nach #109“ fallen zusammen; maßgeblich ist jeweils die #109-Zeile.
- **Kein Befund kippt eine Entscheidung aus Abschnitt 21.**
  - Zwei Code-Kommentare widersprechen E2 und E5 und müssen angepasst werden (A12).
  - Offene Punkte für Peter: #106 (Szenario-Haushalt `a_flat_4`), `last_300` und `maengel_14_tage` unter der Miete, ein Nachtrag zu Notiz 0028 (Abschnitt 5).

---

## 1. Inhaltlicher Abgleich

| Entwurfsstelle | Annahme | Ist (Datei:Zeile) | Folge für die Umsetzung |
|---|---|---|---|
| Kopf „Stand des Codes“ | Worktree `src-65` auf `b2a8c00` | main ist `0843b66`. Gemergt sind 2.8a (`0843b66`), #103/#88 (`525b745`) und #104/#65 (`7bdc389`) | Kopf berichtigen. Die Basis für den CSV-Vergleich (14) ist main nach 2.8b und #109, nicht `b2a8c00`. |
| Kopf „Nummer der Notiz“ | 0031 ist frei, die letzte Notiz im Repo ist 0027 | Auf main liegen 0027 und **0030** (`docs/decisions/0030-gleichartige-kandidaten-und-kunden-slots.md`). #105 bringt **0032** (`0032-hungerfalle-samstag-und-wocheneinkauf.md`). 0028 ist in Code-Kommentaren angekündigt (`balance.rs:53`, `:58`, `balance.ron:143`), die Datei fehlt noch (2.8b). 0029 kommt nirgends vor, #88 ist ohne Notiz gemergt | 0031 bleibt frei. Satz berichtigen: „letzte Notiz auf main 0030, mit #105 0032“. Den README-Eintrag in Commit 9 nach 0030/0032 einsortieren. |
| Vorbem. `ContractId` | ungenutzt, `ids.rs:49-53`, Export `lib.rs:18` | stimmt: `ids.rs:49-53`, `lib.rs:18`. Kein Crate benutzt den Typ. `JobId` liegt in `craft.rs:35`, nicht in `maintenance.rs` | keine |
| Vorbem. `FlowCategory` | `Utilities`/`MovingAway` vorhanden, `Utilities` nur in Tests | stimmt: `money.rs:157`, `:159`, `as_str` `:175-176`. `CraftServices` ist `:164` (#54). Zusätzlich bucht `test_support::debit` `Utilities` (`test_support.rs:418-436`) | `HousingBenefit` kommt nach `CraftServices`. `debug`-Helfer nicht anfassen. |
| 1.6, R12 (#79 Pfand) | #79 hängt `FlowCategory::Deposit` und `Expectation::DepositBacked` an | #79 ist **nicht** umgesetzt. Es gibt nur den Branch `claude/pfand-plan`, `Deposit` existiert nicht | Der Name `RentDeposit` bleibt sinnvoll (E14). Kennungskonflikt mit #79 entsteht nur, wenn #79 vor #55 gemergt wird. R12 heißt jetzt „#79 hängt nach #55 an“. |
| Vorbem. `StandingOrders` | fester Betrag; `transfer` ganz oder gar nicht; Content legt keinen an | stimmt: `economy.rs:495-499`; `transfer` `:203`, `NonPositiveAmount` `:209-211`. Daueraufträge legen nur `economy/tests.rs:455`, `:655` und `tasks/tests.rs:2620` an | keine. Der Kommentar `economy.rs:492-493` („Miete (2.9) und Nebenkosten bauen darauf auf“) widerspricht E5 → A12. |
| Vorbem. Wochentakt | Löhne, Renten, Sozialleistung, dann Daueraufträge; danach `funds_changed` und `settle_queues` | stimmt, Ablauf unverändert: `weekly_payments` `economy.rs:838-953`. Zuflüsse werden erst gesammelt (`:848-900`), Daueraufträge `:902-914`, dann zusammen gebucht (`:915-940`). Sozialleistung `:888-899`, `funds_changed` und `settle_queues` `:949-952` | Der Wohnkostenanteil gehört in die Sammelschleife je Haushalt nach `top_up` (`:899`). Er braucht `Contracts.by_tenant` und `RentRules` im Lesezugriff neben `Households`/`AgentIndex`. |
| Vorbem. `SocialBenefitDef` kündigt Wohnkostenanteil an | `balance.rs:257-258`, `balance.ron:26-30` | `balance.rs:387-388` (Struktur `:396-401`), `balance.ron:24-25` (Abschnitt `:26-29`) | nur Zeilen |
| Vorbem. Zahltag | `PAYDAY_OFFSET_TICKS` `:49`, `payday_week` `:634-640`, `first_payment_week` `balance.rs:277-291` | `economy.rs:49`, `:642-647`; `WagesDef` `balance.rs:403-419` | nur Zeilen |
| Vorbem. Konten | `AccountId` 0–3, `plan_accounts` `:581-632`, `CITY_OWNER` `:566`, Eigentümer mit 10 000 € | `AccountId` `economy.rs:58-70`, `hash_into` `:82-101`, „nur anhängen“ im Kommentar `:55-56`. `CITY_OWNER` `:573`, `AccountPlan` `:576-582`, `plan_accounts` `:589-639`. `owner: 1_000_000` steht in `balance.ron:21` | `AccountPlan` hat zusätzlich das Feld `places: Vec<PlaceId>`. Der Plan des Kautionskontos braucht `places: Vec::new()`. `AccountId` sortiert nach Variante: Kautionskonten stehen im Buch hinter `Person`. |
| Vorbem. Eigentümer und Wohnungen in `mini` | `mini.ron:13/337/690/868/941/997`; `a_flat_2` Spieler, `c_flat_3` leer; je 96 m², `a_flat_2` 71 m² | stimmt Zeile für Zeile. Nachgerechnet aus den `GridRect`: jede NPC-Wohnung 384 Zellen, `a_flat_2` 284. Laden: `bakery` 512, `kiosk` 280, `estate_agency` 384 | keine |
| Vorbem. `HouseholdStartDef`, `HouseholdOverride` | `district.rs:279-304`, `scenario.rs:37-60`, vor `copy_district` `:130-135` | `UnitDef.start` `district.rs:279-283`, `HouseholdStartDef` `:286-304`. Feld `households` `scenario.rs:37-41`, `HouseholdOverride` `:67-82`, `apply` `:148-171` (Wohnungen `:156-158`, Kopie `:168`), `apply_household` `:215-249` | `apply_household` muss `housing_benefit` übernehmen, wie `balance` und `pantry_per_member` in `:243-248`. |
| Vorbem. `despawn_agent` | `world.rs:324-401`, Zweig `moved_away` `:365-372`, `remove` `:367`; `close_household_account` `:403-424` | `despawn_agent` `world.rs:348-426`. `craft::on_agent_removed` `:382-383`, Zweig `moved_away` `:384-401`, `households.0.remove(&hh)` `:392`. **Reihenfolge im Code:** Austragen → `close_household_account` → `household::on_agent_removed` (`:400`). `close_household_account` steht in `:431-451` und nutzt `self.now()` | 4.4: Die Haken müssen zwischen `:392` und `:396` sitzen, vor `close_household_account`. Dafür muss `remove` den Datensatz zurückgeben (wie im Entwurf). In der freien Funktion `now` aus `Clock` lesen. |
| Vorbem. `abort_task` und `AbortReason` | `execution.rs:1553-1597`, `penalizes` `:351-365`, Kennungen 0–10, #54 hängt `OrderCancelled = 11` an | `AbortReason` `execution.rs:269-300`, `hash_tag` `:304-319` (`OrderCancelled => 11`, `:317`), `as_str` `:321-336`. `penalizes` ist ein **erschöpfender Match** (`:357-370`). `drop_task` `:1449-1480`, `abort_task` `:1653-1705`. `abort_task` ruft zuerst `craft::note_abort` (`:1665`), Wecken bei `now + 1` in `:1704` | `MovedOut = 12` stimmt. Dazu kommen Arme in `hash_tag`, `as_str` **und** `penalizes` (false). Wird ein Handwerker mit laufendem `craft.job` geräumt, zählt `note_abort` über `requeue_aborted` einen `requeued` mit Versuch (`craft.rs:1351-1379`). Danach findet `craft::on_agent_removed` nichts mehr. Als Folge in 4.2 nennen, kein Fehler. |
| Vorbem. Haushaltsaufgaben beim Abbruch, 4.2 Schritt 0 | `on_task_dropped` → `release` → `exclude_and_reassign` → `reassign`; `release` kehrt ohne Datensatz zurück | Kette auf main unverändert: `household.rs:1514-1531` → `:1534-1554` (Prüfung `:1541`) → `:1556-1566` → `reassign` `:1253-1310`, Zähler `:1299-1306`. `on_agent_removed` `:1570-1598`. **#109:** `:1796`, `:1816` (Prüfung `:1823`), `:1838`, `reassign` `:1514`, `on_agent_removed` `:1852`. Die Logik von `release`, `on_task_dropped` und `on_agent_removed` ist byte-gleich. #105 ändert in `reassign` nur einen Fall: Bleibt niemand übrig, wird die Aufgabe offen (`opened`) statt zu verfallen (`someone_left` entfällt) | Schritt 0 bleibt richtig. `HouseholdDay` bekommt mit #105 das Feld `cover`; es fällt mit dem Datensatz weg, was gewollt ist. Die Gegenprobe in `move_out_does_not_reassign_chores` nach #109 auf „`reassigned` **oder** `opened` + 1“ prüfen (A9). |
| Vorbem. `Periodic` | `world.rs:173-188`; `household_tick` mit Rasterwache | Kette `world.rs:196-208`, `maintenance_tick` hinter `household_tick` (`:203-204`). Rasterwache `household.rs:1073` (#109: `:1261`). `PERIODIC_TICKS` `scheduler.rs:157-166`, `next_event_tick` `world.rs:1040-1059` | `rent_tick` gehört zwischen `weekly_payments` und `business::business_tick` (`:200-201`). |
| Vorbem. Tafel-Schwelle | 50 € je Mitglied, `balance.ron:141`, `household.rs:63-77` | `balance.ron:141` (#109: `:156`), `EligibilityRules` `household.rs:63` (#109: `:64`) | keine |
| Vorbem. Report | `residents_of` `:667-698`, `check_attendance` `:1850-1923`, `money_metrics` `:1671-1706`, `account_key` `:1163-1168`, CSV `hash` `:402`, `geldmenge_cent` `:444` | alles unverändert an diesen Zeilen (`lib.rs` seit #52 unberührt) | keine. Aber: `MoneyMetrics` hat **kein** Feld `owners` (`lib.rs:341-355`), siehe [#54]-Zeile unten. |
| Vorbem. `city_save` | nur Umschlag, `lib.rs:1-80` | Datei hat 158 Zeilen, ist aber weiter nur ein generischer Umschlag (`write_save`/`read_save<T>` `:48-73`) | keine |
| Vorbem. CI | `ci.yml:58` `--check-determinism --days 3` | stimmt (`ci.yml:57-58`). `main.rs`: `--scenario` `:108`, `--check-determinism` `:135`, Auswertung `:268-279`. Dazu der CI-Schritt „Profiling-Features“ `ci.yml:53-56` mit `cargo test -p city_headless --features profile` | Der Schritt in Commit 8 funktioniert so. Der Profiltest läuft nur mit `--features profile`, im schlanken Gate fehlt er (A6). |
| 1.1 `pub use crate::maintenance::UnitKey` [#54] | `UnitKey("<viertel>/<einheit>")` = `Defect.unit` | `UnitKey` `maintenance.rs:243` ✓. Aber `Defect.unit` ist **`Option<UnitKey>`** (`:379`) | `open_defects_of` (12.2) vergleicht `d.unit.as_ref() == Some(&c.unit)`. Kleinigkeit. |
| 1.2 `AccountId::RentDeposit` (Kennung 4) | Variante anhängen | Kennungen 0–3 in `economy.rs:82-101`. Display `:104-111`. `money_metrics` und `account_key` haben Rückfall-Arme, ebenso der Monitor (`views.rs:1319-1326`, `:1474`, `history.rs:358`) | baut ohne Änderungen am Monitor |
| 1.3 `BenefitStats.housing` | `hash_into` schreibt die Länge (`:537-547`) | `BenefitStats` `economy.rs:530-534`, `hash_into` `:549-559` | stimmt; nur Zeilen |
| 1.3 Rechnung `a_flat_5` | Handwerker, 1800 € [#54 E §2.5] | main: `baker, commuter, unemployed, unemployed` (`mini.ron:237`) = 1200 €. 2.8b (`1493868`): `baker, commuter, craftsman, unemployed` = 560 + 640 + 600 = 1800 € (`roles.ron:112`) | Mit 1800 € gilt die Zeile ab 2.8b. Auf main zahlt der Haushalt `K + 600` ≥ 168 €. Die Aussage „jeder zahlt pünktlich“ hält in beiden Fällen. |
| 1.3 Verbrauch „etwa 55 € je Mitglied und Woche“ (Notiz 0027) | Saldo-Spalte | #105 ändert das Einkaufsverhalten: Kiosk-Ziel 160 (`businesses.ron`), Deckung bis zum nächsten Fenstertag, `extended_daily_portions_per_member: 1` und Startvorrat bis zum ersten Fenstertag (Notiz 0032) | Die Spalte „zahlbar am Zahltag“ bleibt gültig, sie hängt nicht vom Verbrauch ab. Die Spalte „Saldo“ ist nach #109 nur noch Schätzung; in 15.2 messen statt rechnen. |
| 1.5 `UnitDef.rent`, `floor_cells` | neues Feld und neue Methode | `UnitDef` `district.rs:262-284`, ohne Flächen-Helfer. Raster `GRID_CELL_METERS = 0.5` `:20`, `GridRect` `:36` | `floor_cells` ist neu. Nur zwei Literale `UnitDef { … }` gibt es (`district.rs:2110`, `:2127`, Tests). `HouseholdStartDef { … }`: `economy/tests.rs:909`. `HouseholdOverride { … }`: `scenario.rs:310`, `economy/tests.rs:859/889/944` (alle mit `..Default`). `SocialBenefitDef { … }`: kein Literal. |
| 1.5 `RentBalance` mit `Default` „Beträge 0“ | Ohne Abschnitt gibt es keine Miete | Zwei Konventionen im Code: `MoneyBalance`/`SocialBenefitDef` haben 0 als Standard. `HouseholdBalance` und `MaintenanceBalance` haben „Standard im Code = ausgelieferter Wert“, mit den Tests `balance_household_defaults_match_shipped` und `balance_maintenance_defaults_match_shipped` (`balance.rs:538`, `:558`). Notiz 0019 (`:92-98`) verlangt nur `#[serde(default)]` | Der Entwurf folgt der Geld-Konvention. Das ist nötig für `inflows_are_booked_before_debits` und `zero_rent_books_nothing`. In Notiz 0031 einen Satz dazu, keinen `…_match_shipped`-Test. Kein Peter-Punkt, weil keine Notiz die Konvention festschreibt. |
| 1.5/3.4 Lage des Abschnitts `rent` | „neuer Abschnitt nach `household`“ | In `BalanceDef` (`balance.rs:31-56`) und in `balance.ron` (`:143ff`) folgt auf `household` jetzt `maintenance` | `rent` **nach `maintenance`** anhängen (Feld und RON-Abschnitt). |
| 1.5 `Expectation::RentOnTime` nach [#54] `RepairTime` | `RepairTime` existiert | `Expectation` `scenario.rs:85-126`, letzte Variante `ClosingTime`. **`RepairTime` fehlt** (main und 2.8b). `rule()` ist ein erschöpfender Match (`:129-139`) | `RentOnTime` nach `RepairTime`, also Commit 7 erst nach 2.8b. Sonst bekäme #55 die kleinere Stelle. Arm in `rule()` ergänzen. |
| 2.2 Hilfen | `tick_of_day`, `is_aligned`, `NEEDS_PERIOD`, `trace_span!` | vorhanden: `time.rs:24`, `:53`, `:83`; `city_sim/src/lib.rs:12-19` | keine |
| 3.1 Planung | Konten vorab planen und prüfen `world.rs:715-732` | `plan_population` `population.rs:210`. Konten: Plan `world.rs:829-833`, Kollisionsprüfung `:834-845`. `OwnerDirectory` wird **erst danach** gefüllt (`:852-856`), Konten eröffnet in `:897-907` | Der `debug_assert` gegen `OwnerDirectory` (3.1) kann nicht in `plan_contracts` stehen, sondern erst beim Einfügen der Verträge nach `:856`. |
| 3.2 `contract_id` | neben `household_id` `population.rs:149-152`, `GENERATED_ID_BIT` | `household_id` `population.rs:149`, `generated_id` `:135-141`, `GENERATED_ID_BIT` `:32`. `Household.home` `:78`, `Households` `:85` | keine |
| 3.3 Ladeprüfung, Warnungen 5–8 | „Warnung des Validators“ | Der Validator kennt `Severity::Warning` (`validator.rs:86-90`). `check_rules(registry, …)` sieht die ganze Registry samt `balance` (`:261-268`, `:318ff`). `balance.rs::findings()` liefert nur Fehler (`ContentError`). `shipped_content_has_no_errors` verlangt **0 Warnungen** für `content/` (`tests/validator.rs:709-715`) | Die Regeln 5–8 gehören in `validator.rs::check_rules`, die Regeln 1–4 in die Ladeprüfung (`ContentError`). Mit den Werten aus 3.4 (Obergrenze 200 € ≥ 168 €, Rest 150 € ≤ 150 €) bleibt der ausgelieferte Content ohne Warnung. Das prüft dieser Test mit. Die Enum `Rule` (`validator.rs:24-50`) hat Projektplan-Nummern; die Mietprüfungen laufen unter `Rule::Schema` oder einer neuen, angehängten Variante. |
| 4.1 `despawn_agent_in` | reiner Umbau | `despawn_agent` nutzt `self.now()` (`:381`) und `settle_queues(&mut self.world)` (`:424`). Es gibt nur diese eine Methode, `pub` | Commit 1 so machbar. Alle Aufrufer bleiben über die Methode (`grep despawn_agent(`: 28 Testaufrufe). |
| 4.2 Schritt 1 | `abort_task(world, id, entity, &task, MovedOut)`, `pub(crate)` | Signatur stimmt (`execution.rs:1653-1659`) | keine |
| 4.2 Schritt 4 / 4.4 `on_unit_vacated` [#54] | Haken aus #54, „Melder-Index austragen“ | **Gibt es nicht.** `UnitIndex.with_reporter` wird nur einmal gesetzt, in `populate_district` (`world.rs:935-938`). `units_with_reporter` (`maintenance.rs:292-313`) zählt Wohnungen mit Mitgliedern **und Einheiten mit Personal**. `Defects.unreported` (`:504`) ist nach `UnitNr` geschlüssel, nicht nach `UnitKey`. Die Prüfung „Indizes = Neubau“ ist keine Funktion `indexes_match_rebuild`, sondern steht in `daily_wear_and_failures_fast_path_matches_full_run` (`maintenance/tests.rs:642-701`, Vergleich `:666-672`) über `Defects::rebuilt_indexes` (`maintenance.rs:525-543`) und `units_with_reporter`. Dasselbe Muster hat `CraftJobs::rebuilt_indexes` (`craft.rs:262`) | #55 legt den Haken in `maintenance.rs` selbst an (Commit 6a) → A1. Wird eine Bäckerin, Verkäuferin oder ein Handwerker geräumt, fällt auch ihre Arbeitseinheit aus `with_reporter`, solange niemand sonst dort Personal ist. Ein Haken nur über `home` ließe den Neubau-Vergleich scheitern. Schon heute veraltet `with_reporter` bei jedem `despawn_agent` (bestehende Lücke aus #54). |
| 4.2 Schritt 5 | `craft::on_agent_removed` [#54 E §7.3] läuft mit | `world.rs:380-383`, vor dem Austragen aus dem Haushalt | keine |
| 5 / 7.1 Hash-Term | nach `BenefitStats`, `Defects`, `CraftJobs` (`world.rs:929-…`) | `state_hash` `world.rs:1107-1281`: `BenefitStats` `:1139-1141`, `Defects` `:1144-1146`, `CraftJobs` `:1149-1151` | `Contracts` nach `:1151` einfügen |
| 5 `populate_district`, `SimWorld::new` | `world.rs:640-773`, `:83-204` | `populate_district` `world.rs:763-951`, `SimWorld::new` `:83-224` (Ressourcen bis `:157`, Ketten `:159-208`) | nur Zeilen |
| 6 Ereignissprung | kein neuer Term in `next_event_tick` | `world.rs:1040-1059`. Verwaiste Weckeinträge überspringt `wake_agents` (Kommentar `:413-414`) | keine. `next_wake` liefert für verwaiste Einträge trotzdem `now + 1`. Der Sprunglauf hält dort an; der Hash bleibt gleich, nur `schedule_runs` unterscheidet sich. |
| 8.1 Profiltest | in `wt-88/…/profile.rs:48-59`, „sobald #88 gemergt“ | gemergt: `crates/city_headless/tests/profile.rs:47-59`. Die Liste enthält `weekly_payments`, `business_tick`, `household_tick`, **nicht** `maintenance_tick` | `"system rent_tick"` in Commit 4a direkt aufnehmen. `maintenance_tick` fehlt dort aus #54; nicht Sache von #55. |
| 8.1 `MoneyMetrics.owners` [#54 E §1.12] | Eigentümerstände im Report | **fehlt** (`lib.rs:341-355`). Im d54-Entwurf geplant als `owners: BTreeMap<String, i64>` und `DayMetrics.maintenance`, noch nicht in 2.8b | Commit 7 nach 2.8b. Die Kautionskonten dürfen in `owners` nicht mitzählen; der Filter muss auf `AccountId::Owner` stehen. |
| 9.1 `ScenarioDef.objects` [#54] (R2) | vorhanden | vorhanden: `scenario.rs:42-46`, dazu `owners` `:47-52` | keine |
| 9.3 `ohne_geld.rs` | prüft „Einkauf in Woche 2“ (`:165-220`) | main: Woche-2-Prüfung `ohne_geld.rs:207-215`. **2.8b baut sie um:** In Woche 2 darf keine Einkaufsaufgabe wegen `CannotAfford` verfallen; eingekauft wird je Haushalt in mindestens einem der Seeds 1–3 | Text in 9.3 und 15.1 angleichen. Für #55 ist die `CannotAfford`-Prüfung relevant: Die Kasse der beiden Bezieher steht nach `rent_tick` gleich hoch wie vorher (`K + 150 €` / `K + 300 €`), die Prüfung sollte also halten. |
| 9.3 `last_300` | „Verhalten leicht verschoben, Laufzeit neu messen“ | **#105:** `scenarios/last_300.ron` bekommt `CriticalNeeds(["hunger"], below: 5.0, max_minutes: 240)` und `CriticalNeeds(["energy"], below: 10.0, max_minutes: 120)` über 14 Tage und 10 Kopien | `last_300` ist ab #109 eine Erwartungs-Prüfung über Tag 7 hinaus. Sie gehört ins volle Gate und in 15.2 (A5). Wird sie rot → Peter (P2). |
| 9.3 neue Szenarien aus 2.8b | – | d54 plant `maengel_7_tage` (7 Tage), `maengel_14_tage` (14 Tage, `RepairTime(72)`, `CriticalNeeds`) und `heizung_reparatur` (2 Tage). Noch nicht im Branch | `maengel_14_tage` läuft über Tag 7 und bekommt ab #55 Miete. Die Eigentümer nehmen dann Miete ein; das ändert Kontostände und damit möglicherweise `deferred_for_funds`. Ins volle Gate und in 15.2 (A5). Fällt es → Peter (P3). |
| 10 / 14 Gates | schlankes Gate mit 4 Crates | DoD des Issues #55: `cargo clippy --workspace --all-targets -- -D warnings` und `cargo test --workspace`. CI-Job „Workspace“ (`ci.yml:64ff`) | Ins volle Gate (4b, 6b, 8) `--workspace` für Clippy und Tests aufnehmen. Der Monitor gleicht `AccountId`/`AbortReason` mit Rückfall-Armen ab und sollte bauen, wird aber sonst nie geprüft. |
| 13.0 „Hash-Vergleiche gegen feste Werte (falls vorhanden)“ | evtl. vorhanden | Es gibt keine (Suche nach festen u64-/Hex-Werten in Tests ergab nichts) | Zeile streichen |
| 13.3 `force_eviction_for_test` (Feature `test-hooks`) | Feature vorhanden | `city_sim/Cargo.toml:28` `test-hooks = []`. Muster `#[cfg(any(test, feature = "test-hooks"))]` z. B. `world.rs:563`, `:584`, `:611` | keine |
| 13.3 `test_support::credit` | neu; Gegenbuchung aus Betriebskonto | `credit_without_counter_booking` `economy.rs:339`. `test_support::debit` bucht Kasse → `Utilities` mit Zweck `SocialBenefit` (`test_support.rs:418-436`) | Den neuen Helfer `credit` neben `debit` stellen; Muster vorhanden |
| 13.1 Testwelt | `apt_1` gehört `landlord_a`, 96 Zellen = 24 m² (`test_support.rs:23-31`) | stimmt: Eigentümer `:27`, `apt_1` 8×8 + 4×8 = 96 Zellen (`:30-50`). `household_registry` lädt den **ganzen** `content/` (`test_support.rs:484-487`) | Ab Commit 3 bekommt **jede** Testwelt mit NPC-Haushalt einen Vertrag mit den Werten aus `balance.ron`. Ab 4a bucht `rent_tick` in allen Tests, die über Montag 08:00 der Woche ≥ `first_payment_week` laufen (A8). |
| 15.2 / 14 „Messung nach #88“ | Kerne bis #88 belegt | #88 ist gemergt | Den Satz streichen. Gemessen wird gegen main nach 2.8b und #109. |
| 17.2 E2 und E5 (entschieden) | Mängel nicht im Vertrag; Miete kein Dauerauftrag | Code-Kommentare widersprechen: `maintenance.rs:340-342` („2.9 hängt sie [die Meldung] an den Mietvertrag“), `economy.rs:492-493` („Miete (2.9) und Nebenkosten bauen darauf auf“). Dazu `economy.rs:20` und `balance.ron:25` mit Ankündigungen | A12: Kommentare in Commit 3 (`maintenance.rs`) und 4a/4b (`economy.rs`, `balance.ron`) berichtigen. Die Notiz-Stelle 0019 `:87` gehört weiter in Commit 9. |

### 1.1 Stellen mit [#54] im Einzelnen (Abschnitt 11.1)

| [#54]-Stelle | Ist auf main | Ist in 2.8b | Folge |
|---|---|---|---|
| `UnitKey` [#54 E §1.4] | ✓ `maintenance.rs:243` | – | `pub use` geht |
| `Defects.open`/`closed`, `report.reported_at`, `fixed_at` | ✓ `maintenance.rs:491-505`, `DefectReport` `:345-354`, `Defect` `:373-394`. `retain_closed_days: 14` (`balance.ron:189`) | – | `open_defects_of` geht |
| `Defects::unreported`, `UnitIndex` | ✓ `maintenance.rs:504`, `:250-288`, nach `UnitNr` | – | siehe A1 |
| `indexes_match_rebuild` [#54 E §13.2] | als Prüfung in `maintenance/tests.rs:666-672` (keine Funktion) | – | Den Test „nach Räumung gleich“ (13.2 `vacated_unit_leaves_reporter_index`) mit derselben Prüfung schreiben |
| `OwnerDirectory.by_place` → `AccountId::owner` | ✓ `maintenance.rs:113-147` | – | geht. `debug_assert` siehe 3.1-Zeile |
| `craft::on_agent_removed` in `despawn_agent` | ✓ `world.rs:383`, `craft.rs:1394-1446` | – | geht |
| `CompensationKind::CancelOrder` | ✓ `tasks.rs:213`, ausgeführt in `abort_task` `execution.rs:1680-1684` | – | geht |
| `AbortReason::OrderCancelled = 11` | ✓ `execution.rs:317` | – | `MovedOut = 12` |
| `FlowCategory::CraftServices` | ✓ `money.rs:164` | – | `HousingBenefit` danach |
| `Expectation::RepairTime` | ✗ | ✗ (noch offen) | Commit 7 nach 2.8b |
| `MoneyMetrics.owners`, `DayMetrics.maintenance` | ✗ | ✗ (noch offen) | Commit 7 nach 2.8b |
| `maintenance_tick` nach `household_tick` | ✓ `world.rs:203-204` | – | Reihenfolge 2.1 passt |
| Hash-Terme `Defects`, `CraftJobs` | ✓ `world.rs:1144-1151` | – | passt |
| Umbesetzung `a_flat_5` (Handwerker, 600 €) | ✗ | ✓ `1493868` (`mini.ron:240`) | Rechnung 1.3 gilt ab 2.8b |
| `on_unit_vacated` | ✗ | ✗ | #55 legt ihn an (A1) |
| `job_places` [#54 E §1.9] | ✓ `craft.rs:1020` | – | geht |
| `JobOrigin::Task` (Test `move_out_cancels_own_repair_order`) | ✓ `craft.rs:39-45`, Storno `:693` | – | geht |
| `ScenarioDef.objects`/`owners` (R2) | ✓ `scenario.rs:42-52` | – | geht |
| `MaintenanceEvents` (Kappung 4096) | ✓ `maintenance.rs:648-653` | – | Vorbild für `RentEvents` |
| R9 „Eigentümer ohne Geld nach 2.9“, d54 `:1481` „In M2 fließt ihnen nichts zu“ | – | Notiz 0028 fehlt noch | Kommt der Satz so in 0028, braucht es einen Nachtrag → P4 |
| Fall „#54 fällt hinter #55 zurück“ (11.1) | – | – | erledigt; 2.8a ist gemergt. Den Absatz kürzen. |

### 1.2 #105 (PR #109) im Einzelnen

| Berührt #55 | Was #105 ändert | Folge |
|---|---|---|
| Haushalts-Konten, `weekly_payments`, Sozialleistung | nichts (`economy.rs` und `economy/tests.rs` unberührt) | keine |
| Startvorrat | Ohne Vorgabe mindestens das Ziel bis zum ersten Fenstertag (s1). Explizite Werte bleiben | Das Räumungsszenario setzt `pantry_per_member: Some(6)` wie „Ohne Geld“, also ohne s1. Kein Unterschied. |
| Kiosk, Einkauf | `groceries`-Ziel 160; Deckung bis zum nächsten Fenstertag; `assigned_idle_recheck_minutes` | Verbrauchsschätzung in 1.3 ist veraltet (siehe oben) |
| `household.rs` | +393 Zeilen; Zeilen verschoben (siehe Tabelle 2); `reassign` öffnet statt zu verfallen | Schritt 0 gilt weiter; Gegenprobe A9 |
| `test_support.rs` | Testrolle `WEEKDAY_WORKER` (`household_registry_in`) | keine |
| Szenarien | `last_300` mit `CriticalNeeds` (Hunger, Energie) | A5, P2 |
| `city_headless/src/tests.rs` | +885 Zeilen, vor allem die Sonde `probe_hunger_trap_105` (`#[ignore]`); `money_conservation_…` rückt auf `:1071` | Zeilen in 13.0 |
| Notizen | 0032 neu; Nachträge in 0016, 0027, 0030; README-Zeile 0032 | Nummer 0031 bleibt frei |
| a_flat_4 | Notiz 0032 und Nachtrag in 0027: „Verfallene Aufgaben … vor allem `a_flat_4` im Tagschlaf, gehören zu #106“. #106 ist **offen** | R1 im Räumungsszenario (30 Tage, `a_flat_4`) bekommt eine benannte Ursache → P1 |

### 1.3 2.8b (`claude/maengel-54b`) im Einzelnen

| Berührt #55 | Was 2.8b ändert | Folge |
|---|---|---|
| `economy/tests.rs` | `weekly_wages_reach_every_household` lässt den `craftsman`-Lohn zu (`:409-425`); neuer Test `craftsman_wage_is_600_euros` | Dieselbe Testfunktion ändern 4a/4b → Konfliktzone. 4a/4b erst auf 2.8b aufsetzen. Der neue Test ruft nur `weekly_payments`; `a_flat_5` bekommt keinen Wohnkostenanteil, er bleibt grün. |
| `ohne_geld.rs` | Woche-2-Prüfung umgebaut (siehe oben) | Text 9.3/15 |
| `population/tests.rs` | Bewohnerliste mit Handwerker | keine |
| Verhalten | Notdusche in der Nacht (`357b91d`), Startwerte `a_flat_2` (Spieler), Wasser in der Notunterkunft (uncommittet) | Basis für CSV-Vergleich und Messung ändert sich; gegen main nach 2.8b vergleichen |
| offen | `RepairTime`, Kennzahlen (`MoneyMetrics.owners`, `DayMetrics.maintenance`), Szenarien, Notiz 0028 | Commits 7–9 von #55 hängen daran |

---

## 2. Nur verschobene Zeilen (Berichtigung, ohne Folge)

| Entwurf | `0843b66` | main `8cad9ce` (#109) |
|---|---|---|
| `economy.rs:830-945` `weekly_payments` | `:838-953` | – |
| `economy.rs:881-891` Aufstockung | `:888-899` | – |
| `economy.rs:894-906` Daueraufträge | `:902-914` | – |
| `economy.rs:939-944` Abschluss | `:949-952` | – |
| `economy.rs:486-491` `StandingOrder` | `:495-499` | – |
| `economy.rs:518-549` / `:537-547` `BenefitStats` | `:530-560` / `:549-559` | – |
| `economy.rs:581-632` `plan_accounts`, `:566` `CITY_OWNER` | `:589-639`, `:573` | – |
| `economy.rs:634-640` `payday_week` | `:642-647` | – |
| `economy.rs:644-655` `money_cost` | `:652-662` | – |
| `goods.rs:2051-2071` `funds_changed` | `:2087` | – |
| `goods.rs:2010-2048` `depart_with` | `:2051-2085` | – |
| `world.rs:807-813` Prüfung in `step` | `:988-992` | – |
| `world.rs:324-401` `despawn_agent` | `:348-426` | – |
| `world.rs:365-372` / `:367` Zweig `moved_away` | `:384-401` / `:392` | – |
| `world.rs:403-424` `close_household_account` | `:431-451` | – |
| `world.rs:173-188` `Periodic` | `:196-208` | – |
| `world.rs:862-881` `next_event_tick` | `:1040-1059` | – |
| `world.rs:929-…` `state_hash` | `:1107-1281` | – |
| `world.rs:640-773` `populate_district` | `:763-951` | – |
| `world.rs:715-732` Kontenprüfung | `:829-845` | – |
| `world.rs:83-204` `SimWorld::new` | `:83-224` | – |
| `execution.rs:1553-1597` `abort_task` | `:1653-1705` | – |
| `execution.rs:351-365` `penalizes` | `:357-370` | – |
| `execution.rs:1352-1381` `drop_task`, `:1380` `leave_joint` | `:1449-1480`, `:1479` | – |
| `execution.rs:1596` Wecken `now + 1` | `:1704` | – |
| `household.rs:1514-1531` `on_task_dropped` | unverändert | `:1796` |
| `household.rs:1541` Prüfung in `release` | unverändert | `:1823` |
| `household.rs:1556` `exclude_and_reassign` | unverändert | `:1838` |
| `household.rs:1253-1310` `reassign`, Zähler `:1299-1306` | unverändert | `:1514`, `:1559-1566` |
| `household.rs:1570-1598` `on_agent_removed` | unverändert | `:1852` |
| `household.rs:1073-1075` Rasterwache | unverändert | `:1261` |
| `balance.rs:257-258` Ankündigung | `:387-388` | `:427-428` (Struktur `SocialBenefitDef :436`) |
| `balance.rs:277-291` `WagesDef` | `:403-419` | `:447` |
| `balance.ron:16-20` Startguthaben | `:18-22` | – |
| `balance.ron:26-30` Ankündigung | `:24-25` | – |
| `balance.ron:141` Tafel-Schwelle | `:141` | `:156`; Abschnitt `maintenance` `:161ff` |
| `scenario.rs:37-60` `households`/`HouseholdOverride` | `:37-41`, `:67-82` | – |
| `scenario.rs:130-135` Kopie | `:168` | – |
| `main.rs:224-276` | `:108`, `:135`, `:268-279` | – |
| `city_headless/src/tests.rs:573-640` `money_conservation_reports_day_and_amount` | `:1078-1150` | `:1071` |
| `money_metrics_skip_households_that_moved_away` (nur im Abgleich) | `:1353-1383`, Prüfung `:1382` | `:1346`, Prüfung `:1375` |
| `benefit_recipients_on_payday` (nur im Abgleich) | `:2382` | `:2396` |
| `balance_household_defaults_match_shipped` / `…maintenance…` (nur im Abgleich) | `balance.rs:538` / `:558` | `:578` / `:598` |
| `household/tests.rs:1129-1175` `event_jump_equals_full_run_over_deadline_and_payday` | `:1135` | `:1275` |
| `household/tests.rs:1248-1272` `spontaneous_chore_after_payday` | `:1248` | `:1388` |
| `tasks/tests.rs:2595-2660` `weekly_debit_reaches_the_queue` | `:2600` | – |
| `wt-88/…/profile.rs:48-59` | `crates/city_headless/tests/profile.rs:47-59` | – |
| `money.rs:172-173` `as_str` | `:175-176` | – |

Unverändert und richtig sind unter anderem: `ids.rs:49-53`, `lib.rs:18`, `money.rs:157/159`, `economy.rs:49`, `:58-101`, `:203-211`, `:362`, `scheduler.rs:157-166`, `household.rs:63` (main `8cad9ce`: `:64`), `population.rs:149`, `district.rs:20/36/279-304`, die Zeilen in `mini.ron`, die Zeilen im Report (`lib.rs`), `ci.yml:58`, `economy/tests.rs:263/328/444/523-584/764/792/825/858/943`, `ohne_geld.rs:165-220` (main) und `test_support.rs:23-31`.

---

## 3. Testplan 13.0: Ergänzungen

| Test | Datei (main) | Warum | Commit |
|---|---|---|---|
| `money_metrics_skip_households_that_moved_away` | `city_headless/src/tests.rs:1353-1383` | Bevölkert `mini` und entfernt alle Mitglieder des ersten Haushalts über `despawn_agent`. Prüft `outflows["wegzug"] == start` (`:1382`). Ab 6a kommt über `on_household_dissolved` die Kautionserstattung von 288 € dazu, der Test bricht | 6a |
| `commuters_stay_fed` | `population/tests.rs:938-958` | `mini`, Seeds 1–3, bis Tag 8 00:00, also über den Zahltag. Prüft den mittleren Hunger der Pendler ≥ 41,9. Die Verschiebung der Aktionswahl ab Tag 7 08:00 (15.1) kann die Schwelle berühren | 4a, 4b laufen lassen |
| `benefit_recipients_on_payday` | `city_headless/src/tests.rs:2382-2404` | 8 Tage; zählt nur Bezieher der Sozialleistung. Erwartet unverändert, weil `housing` getrennt geführt wird | 4b laufen lassen |
| `money_conservation_reports_day_and_amount` (schon in 13.0) | `:1078-1150` | Zusätzlich zu 13.0: `assert!(payday.household_median > before.household_median)` (`:1149`). Der Median wächst um Einkommen − 168 €; bei Einkommen ≥ 320 € bleibt er positiv. Die Summenformel `payday.total - before.total == net_in - purchases` (`:1131`) braucht ab 4a `- versorger` | 4a, 4b |
| `populate_opens_accounts` (schon in 13.0) | `economy/tests.rs:263-322` | Die Zählung im Code ist `n + 3 + 5` (`:294`) bzw. `2 * (n + 8)` (`:320`). Neu: `n + 8 + n_verträge` mit `n_verträge = 13 = n`. Die Formel `2 × (n + 8 + n)` im Entwurf stimmt | 3 |
| `plan_accounts_uses_household_start` | `economy/tests.rs:888-938` | Ruft `plan_accounts` direkt auf. Kommen die Kautionskonten über `plan_contracts` dazu und nicht über `plan_accounts`, bleibt er unverändert. Wird die Signatur geändert, muss er mit | 3 (prüfen) |
| `weekly_wages_reach_every_household` (schon in 13.0) | `economy/tests.rs:328-436`, in 2.8b `:409-425` | Konflikt mit 2.8b (Handwerker-Lohn). Auf 2.8b aufsetzen | 4a, 4b |
| Zeile „Hash-Vergleiche gegen feste Werte“ | – | Gibt es nicht; streichen | – |
| `daily_wear_and_failures_fast_path_matches_full_run` | `maintenance/tests.rs:642-701` | Bleibt unverändert, weil darin niemand auszieht. Vorbild für `vacated_unit_leaves_reporter_index` (Vergleich `with_reporter` mit `units_with_reporter` und `unreported` mit `rebuilt_indexes`) | 6a |
| `closed_defects_pruned_after_retention` | `maintenance/tests.rs:526-557` | Läuft 14 Tage, aber auf `bare` ohne Haushalte, also ohne Vertrag. Unberührt | – |
| Tests aus 2.8b mit `mini` über Tag 7 | 2.8b, Szenario-Tests von `maengel_14_tage` | Kommen mit 2.8b; ab 4a mit Miete | 4a, 4b, 8 |

---

## 4. Nötige Anpassungen am Commit-Plan (Abschnitt 14)

- **A0 Reihenfolge.**
  - Commits 1 und 2 können sofort auf main.
  - Commits 3 bis 9 erst nach dem Merge von 2.8b. Grund: `RepairTime`, `MoneyMetrics.owners`, Umbesetzung `a_flat_5`, Konflikt in `weekly_wages_…`, Szenarien und Notiz 0028.
  - #109 ist bereits gemergt (`8cad9ce`). `claude/miete-55` steht noch auf `0843b66` und muss vor Commit 1 auf `8cad9ce` (Worktree neu anlegen, solange er leer ist, sonst main mergen; kein rebase). Dann gelten die #109-Zeilen in `household.rs` und `balance.ron`, und der CSV-Vergleich (Hash und `geldmenge_cent`) misst gegen die richtige Basis.
  - Kommt 2.8b nach Commit 1–2 auf main, main in `claude/miete-55` mergen (wie bei #105 `f2c70b1`), nicht rebasen.
- **A1 `on_unit_vacated` legt #55 an (Commit 6a), als Neubau statt Austragen.**
  - Der Haken heißt besser `maintenance::reporters_changed(world)`.
  - Er setzt `UnitIndex.with_reporter = units_with_reporter(world)` und `Defects.unreported` aus `rebuilt_indexes`.
  - Aufruf am Ende von `despawn_agent_in` bei **jedem** entfernten Agenten, nicht nur im Zweig `moved_away`. Grund: Auch das Personal einer Einheit kann wegfallen.
  - Kosten: Er läuft nur bei Auszügen, `units_with_reporter` geht einmal über die Rollen-Agenten.
  - Das schließt zugleich die bestehende Lücke aus #54 beim einzelnen `despawn_agent`.
  - Tabellen 1.6, 4.2 Schritt 4, 4.4 und 11.1 von „[#54]“ auf „neu in #55“ umstellen.
  - Test `vacated_unit_leaves_reporter_index` um den Fall „geräumte Bäckerin war einzige Kraft“ ergänzen. Im Mini-Viertel gibt es zwei Bäcker, also über die Testwelt.
- **A2 Commit 7 nach `RepairTime`.**
  - `Expectation::RentOnTime` hinter `RepairTime` anhängen, mit Arm in `rule()`.
  - Den `RentMetrics`-Block in `DayMetrics` und der CSV hinter den Mängel-Block aus 2.8b stellen.
  - Kautionskonten nicht in `MoneyMetrics.owners` zählen.
- **A3 Commit 2.**
  - Den Abschnitt `rent` in `BalanceDef` und `balance.ron` nach `maintenance` anhängen.
  - Fehlerregeln 1–4 in die Ladeprüfung (`ContentError`).
  - Warnungen 5–8 in `validator.rs::check_rules`, unter `Rule::Schema` oder einer angehängten Variante.
  - `shipped_content_has_no_errors` (0 Warnungen) bleibt grün und prüft Commit 3 mit.
  - Validator-Tests nicht in `city_content/tests/validator.rs`, das 2.8b ändert. Stattdessen eine neue Datei oder die Testmodule in `district.rs`/`balance.rs`.
  - `apply_household` übernimmt `housing_benefit`.
- **A4 Commit 3.**
  - `AccountPlan` braucht `places: Vec::new()`.
  - Den `debug_assert` gegen `OwnerDirectory` beim Einfügen der Verträge setzen (nach `world.rs:856`), nicht in `plan_contracts`.
  - Den Kommentar `maintenance.rs:340-342` an E2 angleichen (A12).
- **A5 Volles Gate (4b, 6b, 8) erweitern.**
  - `last_300` **mit Erwartungen** (#105, Hunger und Energie über 14 Tage), nicht nur Laufzeit.
  - `maengel_14_tage` (2.8b) mit allen Erwartungen.
  - `cargo clippy --workspace --all-targets -- -D warnings` und `cargo test --workspace` (DoD).
  - In 15.2 Zeilen für `last_300` (Erwartungen grün auf 36/36 oder gemessene Ausnahme) und `maengel_14_tage` ergänzen.
- **A6 Profiltest.**
  - In 4a `"system rent_tick"` in `profile.rs:47-59` aufnehmen.
  - Dazu im Gate von 4a einmal `cargo test -p city_headless --features profile` (CI-Schritt `ci.yml:53-56`).
  - „Sobald #88 gemergt“ und „Messung nach #88“ streichen.
- **A7 Testplan 13.0** um die Zeilen aus Abschnitt 3 ergänzen. Für `money_metrics_skip_households_that_moved_away` gilt 6a, für `commuters_stay_fed` 4a und 4b laufen lassen. Die Zeile „feste Hash-Werte“ streichen.
- **A8 Testwelten ab Commit 3.** Jede Testwelt mit NPC-Haushalt (`household_world*`, `populated`, `mini(…)`) bekommt Verträge mit den Werten aus `balance.ron`.
  - Das schlanke Gate von 4a zeigt, was sonst noch über einen Zahltag läuft.
  - Die Textsuche ergab außerhalb von 13.0 nur die Tests aus Abschnitt 3.
  - In `RentEvents` und `rent_tick` nichts voraussetzen, was Testwelten ohne Eigentümerkonto brechen würde. Beispiel: Gebäude der Stadt bekommen keinen Vertrag (3.1).
- **A9 Gegenprobe in `move_out_does_not_reassign_chores`** (6a) auf den Stand von main `8cad9ce` formulieren: Bleibt beim Abbruch niemand übrig, zählt `reassign` jetzt `opened` (nicht mehr verfallen); mit zweitem freiem Mitglied `reassigned`. Die Gegenprobe prüft also „`reassigned` + `opened` steigt“.
- **A10 `AbortReason::MovedOut`** in 6a: Arme in `hash_tag`, `as_str` und im erschöpfenden `penalizes` (false). In 4.2 vermerken: Ein geräumter Handwerker mit laufendem `craft.job` zählt über `note_abort` einen `requeued` (Neuversuch). Gewollt; im Test `move_out_aborts_tasks_with_compensations` nicht als Fehler werten.
- **A11 Kopf und Abschnitt 11.1 berichtigen.**
  - Stand des Codes auf main `8cad9ce` (mit #109) + 2.8b.
  - Notizen: letzte auf main 0030, #105 bringt 0032, 0031 bleibt frei.
  - Den Absatz „Fällt #54 hinter #55 zurück“ streichen, weil 2.8a gemergt ist.
  - R12 (#79) auf „#79 ist noch nicht umgesetzt“ setzen.
- **A12 Kommentare an E2 und E5 angleichen.**
  - `maintenance.rs:340-342` in Commit 3: „#55 leitet offene Mängel über die Einheit ab“.
  - `economy.rs:492-493` in Commit 4a: „Miete ist kein Dauerauftrag, Notiz 0031“.
  - `economy.rs:20`, `balance.ron:24-25` und `balance.rs:427-428` (main `8cad9ce`) in 4b (Wohnkostenanteil umgesetzt).
  - Notiz 0019 `:87` bleibt in Commit 9.
- **A13 Abschnitt 9.3 und 15.1** an das umgebaute `ohne_geld.rs` aus 2.8b angleichen. Für #55 maßgeblich: kein `CannotAfford`-Verfall in Woche 2.
- **A14 Commit 9 (Doku).**
  - README-Zeile 0031 zwischen 0030 und 0032.
  - Nachtrag in Notiz 0028, falls deren Satz zu „Eigentümern fließt in M2 nichts zu“ so gemergt wird (P4).
  - Nachtrag in 0027 zur Tafel-Schwelle gegen die Miete (Notiz 0027 verlangt das ausdrücklich, „2.9 muss die Tafel-Schwelle gegen die Miete prüfen“).

---

## 5. Punkte, die Peter berühren (nicht entschieden)

- **P1 [Peter, Regel/Szenario]: Räumungsszenario auf `a_flat_4` und das offene #106.**
  - Laut Notiz 0032 und dem Nachtrag in 0027 verfallen Aufgaben vor allem bei `a_flat_4` im Tagschlaf. Das gehört zu #106, und #106 ist offen.
  - Das Szenario verlangt `CriticalNeeds` über 28 Tage für genau diesen Haushalt (R1).
  - Fällt es rot aus, sind laut R1 möglich: Startvorrat erhöhen; einen anderen Einpersonenhaushalt nehmen, wobei `a_flat_4` laut Issue nur als Beispiel genannt ist; oder #106 vorher lösen.
  - Die Wahl ändert das Gate-Szenario und gehört Peter. Empfehlung des Abgleichs: erst messen (15.2), dann vorlegen.
- **P2 [Peter, Spielgefühl/Gate]: `last_300` unter der Miete.** Seit #105 prüft `last_300` Hunger und Energie über 14 Tage. Wird es ab Tag 7 durch die Miete rot, sind das Lockern der Grenze oder eine Gegenmaßnahme Peters Entscheidung. Der Entwurf sagt für R1 nur: „nicht die Grenze lockern“.
- **P3 [Peter, Gate]: `maengel_14_tage` (2.8b) unter der Miete.** Ab Tag 7 nehmen die Eigentümer Miete ein, die Haushalte zahlen. Verschiebt das `RepairTime` oder `CriticalNeeds` dort, entscheidet Peter. Gleiches Muster wie O17.
- **P4 [Peter, Notiz]: Nachtrag zu Notiz 0028.** Laut d54 `:1481` und R9 fließt Eigentümern in M2 nichts zu. #55 ändert das. Steht der Satz so in 0028, braucht es einen Nachtrag dort, nicht nur einen Verweis in 0031. Notiz 0028 ist noch nicht geschrieben (2.8b).
- **P5 [Peter, Notiz, Hinweis]: Kommentare zu E2/E5 im Code.** Sie widersprechen den Entscheidungen aus Abschnitt 21 und werden nach A12 berichtigt. Das setzt Peters Entscheidungen nur um und braucht keine neue Entscheidung; aufgeführt, weil Notiz 0019 (`:87`) eine geschriebene Festlegung ändert. Das ist schon E5 und in 0031 vorgesehen.

Keine Abweichung im Code kippt O1–O17 oder E2/E5. Die Rechnungen aus 1.3 gelten mit dem Content von main bzw. 2.8b: 384 Zellen, 144 € + 24 €, Kaution 288 €, `a_flat_4` 168 €, `c_flat_2` 148 €, `b_flat_2` mit 2 € Spielraum.
