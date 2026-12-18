# Umsetzungsentwurf #105 (umfasst #101 Vorschlag b): Hungerfalle in berufstätigen Haushalten

**Fassung 3.1** (nach Sonde, Diagnose und Review 2; Änderungen in Abschnitt 12, Review 2 in 12.2; Fassung 3 vor Review 2 in `design.v3.md`, Fassung 2 in `design.v2.md`, Fassung 1 in `design.v1.md`).

- **Basis:** main 7bdc389. Branch `claude/hungerfalle-105`, HEAD 9875a00 = 7bdc389 + Sonde `probe_hunger_trap_105` (Commit 0, erledigt).
- **Bezüge:** #105, #101 (Vorschlag b), #65/PR #104 (Befund), #52 (Notiz 0027, Entwurf `d52/design.md`), Notizen 0016 (Weckreiz), 0030 (Befund mit Zahlen).
- **Messgrundlage:**
  - Sonde: 45 Läufe auf 9875a00 (`mini_7_tage` bzw. `mini` 14 Tage Seeds 1–36, `last_300` Seeds 1–6, `ohne_geld_14_tage` Seeds 1–3), Auswertung `m105/ana_probe_base.txt`;
  - Diagnose zum Samstagsausfall: `d105/diagnose.md`, dieselben 45 Läufe mit Instrumentierung und Wegwerf-Varianten in einem Export.
- **Notiz:** 0032 (E7), siehe Abschnitt 8 (0028 ist für #54 und 0031 für #55 reserviert).
- **Kennzeichnung** jeder Aussage:
  - **[Code]**: im Code oder Content belegt, mit Datei:Zeile;
  - **[Sonde]**: gemessen mit der Sonde auf 9875a00 (Verhalten gleich 7bdc389);
  - **[Diagnose]**: gemessen in `diagnose.md`. Die Wegwerf-Varianten (E-K, E-Ra, E-S, E-D) liefen **ohne 1A**; mit 1A wird neu gemessen;
  - **[Review 2]**: Sonde und JSON-Reports mit den Wegwerf-Schaltern E-K + E-Ra (und mit Zielbestand 160) aus demselben Export, 45 Läufe, ohne 1A (12.2);
  - **[Messung]**: Zahl aus Notiz 0027, Notiz 0030, PR #104 oder den Issues, hier nicht neu gemessen;
  - **[Rechnung]**: aus Content-Werten oder Messwerten gerechnet;
  - **[Annahme]**: nicht belegt; jede Annahme wird in einer Messung (4.6) geprüft.

Pfade sind relativ zur Wurzel des Repos. Abschnitt 11 (Peters Entscheidungen zu Fassung 2) gilt weiter; wo Sonde oder Diagnose eine dieser Entscheidungen berühren, steht eine neue Entscheidung E9–E20 (Abschnitt 9).

---

## 0. Kurzfassung

- **Die Kette aus Fassung 2 stimmt in drei Gliedern nicht** (1.8, 1.9):
  - **Werktagskauf:** Haushalte, in denen alle arbeiten, kaufen heute vor allem **werktags** nach der Schicht ein, nicht samstags. Offene Werktagsaufgaben werden in `b_flat_3` zu 64 % und in `b_flat_6` zu 41 % erledigt. Sie bringen 7–10 Portionen je Haushalt und Woche, der Samstag nur 1,6–2,9 [Sonde].
  - **Verbrauch:** gekocht werden 0,8–0,9 Portionen je Mitglied und Tag, etwa 11–12 je Haushalt und Woche (P3) [Sonde]. Fassung 2 nahm „etwa 4 je Tag“ an. Diese Zahl stammte aus dem Fallen-Haushalt, der nach Tag 1 nichts mehr kaufte (1.4).
  - **Samstag:** Der Samstagseinkauf fällt nicht wegen der Hungerfalle aus (1 von 19 Fällen in `b_flat_6`), sondern wegen eines **Engpasses am Kiosk** am Samstagvormittag zusammen mit der **Ausschlussregel** nach der Frist (1.10) [Diagnose]. Das trifft alle Haushalte; als Verfall sichtbar wird es in Einpersonenhaushalten und in `b_flat_6`.
- **2F hat in den Messläufen keinen Anwendungsfall** (P7): Kein Schlafbeginn mit Vorrat 0 hatte einen Hunger-Weckreiz nach Ladenschluss. Nach Peters Regel zu E4 entfällt 2F (3.2, E14).
- **Der Samstagsfix allein beseitigt die gemessene Falle** (Review 2, 12.2) [Review 2, ohne 1A, 45 Läufe]:
  - Mit E-K + E-Ra: Hunger < 5 über 240 min 4 → 0, Energie < 10 über 120 min 2 → 0, Haushaltstage mit Vorrat 0 47 → 3 (Zielhaushalte 15 → 1, übrige 32 → 2), Entscheidungen +0,8 %.
  - **Er verschiebt die Last auf den Kioskbestand:** Ausverkauf `groceries` samstags 4 100 → 5 710 min, höchstens 55 → 75 min an einem Tag, 8 von 198 Kiosk-Samstagen über 55 min. Die Grenze aus 4.6 (≤ 55) reißt also schon vor 1A.
  - Mit Zielbestand 160 dazu: Ausverkauf 0, verpasste Samstagsfristen 100 → 15 von rund 2 300, verfallene Samstagsaufgaben 8 → 4, Folgekäufe samstags 230 → 8; Einkaufskosten des Kiosks über alle Tage +0,5 % gegen den Fix allein (E13).
  - Was übrig bleibt, sind offene Nachmittagsaufgaben, während alle Zuständigen im Tagschlaf liegen (E18).
  - **Vorbehalt Messhorizont:** Die 14-Tage-Läufe schneiden späte Episoden ab. Über 28 Tage (`mini`, Seeds 1–36) zeigt die Basis die Falle wieder (Seeds 30, 33 an Tag 21–22). Mit Fix + 160 gab es dort keine Verletzung und nur 1 Vorrat-0-Tag. Mit dem Fix ohne 160 führten auf Seed 34 zwei Vorrat-0-Tage (Tag 14–15) zu Hunger < 10 über 120 min in der Schicht an Tag 16 [Review 2, `r2_long`]. „Beseitigt“ heißt also: in 45 Läufen à 14 Tagen und 36 à 28 Tagen nicht mehr aufgetreten, nicht: unmöglich.
- **Folge für 1A:** 1A nimmt den Zielhaushalten den Kanal, der heute den größten Teil ihres Vorrats bringt. 1A trägt deshalb nur mit einem verlässlichen Samstag (E9). Nach dem Samstagsfix braucht die Abnahme 1A nur noch für eine Zeile: „verfallen ≤ 1 je Haushaltswoche“ in `b_flat_3`/`b_flat_6` (mit Fix weiter bis 5 je Woche in `b_flat_6`, werktags) (E9).
- **Empfehlung:**
  - **Samstag reparieren, vor 1A** (2.7, E10, E11):
    - Nach verpasster Frist wird die Aufgabe offen, auch für die bisherige Zuständige, wenn sonst niemand übrig ist (E-K).
    - Eine untätige Zuständige entscheidet nach höchstens 5 min neu (E-Ra).
    - Wirkung ohne 1A gemessen: verfallene Samstagsaufgaben 86 → 8, verpasste Samstagsfristen 323 → 100 von rund 2 330 [Diagnose].
  - **1A wie entschieden**, mit neu abgeleiteten Mengen (2.5, E12):
    - Deckung bis zum nächsten Fenstertag, für die Tage über die nächste Öffnung hinaus mit **1 Portion je Mitglied und Tag** statt 3.
    - `b_flat_6` samstags: Ziel **26** statt 46. Startvorrat erste Woche (s1) **18** statt 34.
    - Im eingeschwungenen Zustand kauft ein Haushalt samstags den Wochenverbrauch (etwa 12), gleich bei welchem Ziel. Das Ziel bestimmt nur den Puffer für ausgefallene Samstage: 26 deckt etwa einen, 36 etwa zwei, 46 etwa drei (E12).
  - **2A neu zu entscheiden (E19).** In der Basis trat die Falle in 2 von 45 Läufen auf, mit Energie unter 10 über 120 min [Sonde, P1]. Nach dem Samstagsfix trat sie in keinem Lauf auf [Review 2]. Empfehlung: 2A bedingt, nach der Messung mit 1A (Commit 4), mit fester Bedingung; sonst Folge-Issue für die Regel „kein Schlaf ohne Ausweg“ (Notiz 0016).
  - **2F gestrichen** (E14); Rückfall nur, wenn die Messung nach 1A den Fall zeigt.
  - **1B bedingt**, mit messbarem Abbruchkriterium: Samstags-Ausfallquote der Zielhaushalte statt „nie“ (2.3, E15). Ohne 2F wird 1B allein gemessen; P7 zeigt den Einkauf nach der Schicht bei Vorrat 0 in 7 von 17 Fällen als erstes Ergebnis (E14).
  - **Kiosk-Kapazität:** Zielbestand `groceries` 160 als eigener Content-Commit direkt nach dem Samstagsfix und vor 1A (E13, geändert in Review 2). Der Fix allein reißt schon die Ausverkaufsgrenze, und 1A bringt samstags rund 20 Portionen je Viertel dazu.
  - **P6 (Frühstück) und Tagschlaf als Folge-Issues** (E17 mit E18, eine Frage).
  - **Abnahmegrenzen** „≤ 1 verfallene je Haushaltswoche“ und „Vorrat-0-Tage“: für die Zielhaushalte `b_flat_3`/`b_flat_6` absolut, für die übrigen Haushalte relativ zum **Messpunkt nach dem Samstagsfix** (M1), nicht zu 9875a00 (E16, geändert in Review 2). „Keine Verschlechterung“ mit Toleranz (E20).
- **Für Peter:** E9–E20 in Abschnitt 9. E1–E8 gelten wie in Abschnitt 11 entschieden, soweit E9–E20 sie nicht berühren.

---

## 1. Ist-Stand: die Kette, Glied für Glied

### 1.1 Vorrat (pantry)

- **Was zählt [Code]:** `pantry_stock` (`crates/city_sim/src/household.rs:748–782`).
  - Gezählt wird eigene Ware mit Tag `ingredient` (`household.rs:41`), Eigentümer Haushaltskasse, Status `Owned`.
  - Sie liegt in Objekten der Wohnung oder in den Taschen der Mitglieder.
- **Waren [Code]:**
  - `groceries` trägt `["groceries", "ingredient", "pantry"]` (`content/goods.ron:39–41`).
  - `food_parcel` trägt `["ingredient", "pantry", "food_bank"]` (`goods.ron:53–55`).
  - Brot trägt `["food", "bread", "pantry"]` (`goods.ron:10–13`). Es zählt also **nicht** zum Vorrat, ist aber über `food.eat` am Kühlschrank essbar (`content/objects.ron:283–293`, `content/interactions.ron:427–442`).
- **Kühlschrank [Code]:** `fridge` mit Tag `food_store` und den Interaktionen `pantry.store`, `pantry.take`, `food.eat` (`objects.ron:282–293`). Eine Kapazitätsgrenze gibt es im Content nicht; `StoreGoods` prüft keine Menge (`interactions.ron:409`). [Annahme: Ein Wochenvorrat passt.]
- **Kochen [Code]:** Task `food.cook` mit `pantry.take` am Kühlschrank, dann `stove.cook` am Herd (`content/tasks.ron:137–148`). Beide Objekte haben `NotObjectFlag("broken")` in den Bedingungen ihrer Interaktionen.
- **Startvorrat [Code]:** `stock_start_pantry` (`household.rs:796–851`), 6 je Mitglied (`content/balance.ron:109`, Standard `crates/city_content/src/balance.rs:96`).
  - Der Kommentar (`balance.ron:104–108`) begründet die 6 mit dem heutigen Verhalten: Mit 4 reichte der Vorrat von `b_flat_6` nicht bis zum ersten Samstag. Das schließt die gelegentlichen Werktagskäufe ein, die mit 1A wegfallen (2.2, B4).
- **Die Bewertung sieht den Vorrat [Code]:**
  - `AgentView::pantry_stock` (`crates/city_sim/src/ai.rs:965–968`) wird in `ai.rs:2626–2627` gesetzt.
  - Ohne Vorrat und ohne getragene Zutat ist `food.cook` kein Kandidat (`household_precheck`, `ai.rs:2015–2044`, Zeile 2038).

### 1.2 Einkaufsaufgabe `household.groceries`

- **Task [Code]:** `content/tasks.ron:153–171`. Bedingungen `AdmissionOpenOnArrival("$shop")`, `StaffOnDuty("$shop")`, Werbung `household: 40`, **`allowed_in: ["shop"]`**.
- **Menge je Gang [Code]:** `goods.take_groceries` mit `TakeGoodsForPantry(good: "groceries", max_per_member: 12)` (`interactions.ron:350–360`). Gekappt wird auf `min(pantry_need, 12 · Mitglieder, Kasse, Posten)` (`crates/city_sim/src/goods.rs:1499–1527`).
- **Takt [Code]:** `household_tick` (`household.rs:1068–1084`) läuft im 5-Minuten-Raster:
  - `distribute` um 04:00 (`household.rs:1087–1178`);
  - danach `check_in_progress`, `check_deadlines`, `open_on_demand` und `wake_before_window`.
- **Verteilung um 04:00** (`distribute`):
  1. Eine noch aktive Aufgabe des Vortags verfällt mit `NoOneAvailable` (`household.rs:1098–1106`). **Das ist der erste Verfallsweg.**
  2. Die Art wird gewählt: Tafel vor Kiosk, wenn erreichbar und heute offen (`household.rs:1108–1113`, `KIND_ORDER` Zeile 53).
  3. Kandidaten: `member_availability` und dann `best_candidate` mit `min_window_minutes` 60 (`household.rs:1114–1134`). Ohne Kandidaten gilt `unreliable = true` (Zeile 1134).
  4. **Deckung** = `cover_days` + `open_extra_days`, letzteres nur bei `unreliable` (`household.rs:1143–1146`).
     - `cover_days` zählt die Tage bis zur nächsten **Öffnung des Ortes** (`household.rs:727–731`, `opens_on` Zeile 707–721).
     - Für den Kiosk ist das Mo–Fr 1 und Sa 2.
  5. Auslöser: `pantry_stock < trigger` (`household.rs:1147`). `trigger` = 3 · Mitglieder · Deckung, `target` = `trigger` + 2 · Mitglieder (`household.rs:734–745`).
  6. Mit Kandidat wird die Aufgabe `Assigned` mit Frist (`deadline_minute`, `household.rs:901–908`). Ohne Kandidat wird sie **`Open { until: letzte Startzeit }`** (`household.rs:1148–1157`), mit `since: now` = 04:00 (Zeile 1163).
- **Offene Aufgabe [Code]:**
  - `may_take` lässt jedes nicht ausgeschlossene Mitglied zu (`household.rs:441–465`, Zeile 462). Bei `Assigned` nur die Zuständige ab `from − LEAD_MINUTES` (30, Zeile 47 und 457).
  - **Dringlichkeit** (`urgency`, `household.rs:468–485`):
    - offen: linear von 0,5 bei `since` bis 1,0 an `until`;
    - zugewiesen: von 0,5 bei `from` bis 1,0 an der Frist;
    - in Arbeit: 1,0.
  - **Eine Werktagsaufgabe ist am Nachmittag schon fast bei 1,0:** `since` = 04:00, `until` = 17:35. Um 16:19 gilt 0,5 + 0,5 · 739/815 ≈ **0,95** [Rechnung].
  - Der Term „household“ ist Gewicht (1 + 0,4 c) · Dringlichkeit · 40 (`ai.rs:208`, `ai.rs:2375–2388`). Gewissenhaftigkeit c liegt in (−1, 1) (`Personality::generate`, `ai.rs:189–199`), das Gewicht also in (0,6; 1,4).
  - Die 27,6 aus dem #101-Trace sind also mit Dringlichkeit ≈ 0,95 gerechnet, abzüglich Weg und Geld (gekappt auf 10, `ai.rs:151`).
- **Verfall [Code], drei Wege mit `NoOneAvailable`:**
  - um 04:00 (oben, `household.rs:1104`);
  - `check_deadlines` für eine offene Aufgabe an `until` (`household.rs:1186–1222`, Zeile 1209–1214; `ClosedForToday` nur ohne Fenster heute);
  - `reassign` ohne Kandidat und ohne Restzeit (`household.rs:1253–1311`, Zeile 1308).
  - `expire` schreibt die Art in `tried` (`household.rs:503–518`). Sie kommt heute nicht wieder.
- **Spontaner Bedarf [Code]:** `open_on_demand` (`household.rs:1316–1371`) legt an jedem 5-Minuten-Takt eine **offene** Aufgabe an, wenn alle drei Bedingungen gelten:
  - keine aktive Aufgabe, `done < 2` und die Art nicht in `tried`;
  - die letzte Startzeit liegt noch mindestens 30 Minuten entfernt;
  - der Vorrat liegt unter dem Auslöser.

  Die Deckung rechnet dort ebenfalls mit `unreliable` (Zeile 1345–1346). Das ist zugleich der Folgekauf nach einer Teilmenge (`TaskOrigin::FollowUp`, Zeile 1355–1359). Auch der Folgekauf ist also eine offene Aufgabe, die per Wurf genommen wird.
- **Weckruf [Code]:**
  - Bei einer offenen Aufgabe werden alle nicht ausgeschlossenen Mitglieder im Folgetick geweckt (`wake_for`, `household.rs:1662–1694`), sofern sie untätig sind (`wake_member`, Zeile 1636–1652). Ein Schlafender ist nicht untätig.
  - Bei einer zugewiesenen Aufgabe wird nur die Zuständige geweckt, zum Vorlauf ihres Fensters (`lead_wake`, Zeile 1655–1658; `wake_before_window`).
- **Parameter [Code]:** `content/balance.ron:103–150`, Standardwerte `balance.rs:92–108`:
  - `daily_portions_per_member` 3;
  - `reserve_per_member` 2;
  - `open_extra_days` 1;
  - `max_chores_per_day` 2;
  - `min_window_minutes` 60;
  - `after_shift_minutes` 30;
  - `start_margin_minutes` 10;
  - `assignment_window_minutes` 120, `min_deadline_minutes` 60, `reassign_slack_minutes` 60 (`balance.ron:131–136`).

### 1.3 Verfügbarkeitsfenster

- **`availability` [Code]** (`household.rs:635–659`) ist der Schnitt aus zwei Mengen:
  - Planblöcken, deren `allowed_tags` einen Tag aus `allowed_in` des Tasks enthalten (für den Einkauf nur `shop`);
  - den Ortsfenstern.

  Nach dem Ende jedes harten Arbeitsblocks fallen `after_shift_minutes` = 30 weg.
- **`member_availability(…, from_minute)`** (`household.rs:997–1037`) schneidet zusätzlich ab `from_minute` ab. Ein Fenster am Nachmittag zählt also schon um 04:05 voll.
- **Ortsfenster [Code]:** `place_windows` (`household.rs:672–704`).
  - Für Betriebe gilt das Kundenfenster `opens .. last_entry − start_margin` (Zeile 680–685).
  - Kundenfenster gibt es nur für heute und morgen (Notiz 0027, Abweichungen; `CustomerHoursView`, `crates/city_sim/src/business.rs:100–104`).
- **Planblöcke [Code]** (`crates/city_sim/src/day_plan.rs:446–452`):
  - `shop` gibt es nur in den Freizeitblöcken (`leisure_tags`, Zeile 447). Dort ist auch `rest` erlaubt; `bed.sleep` trägt `["sleep", "rest"]` (`interactions.ron:14`). **Schlaf direkt nach der Schicht hat also keine Planstrafe.**
  - Mit Schicht liegt der Freizeitblock zwischen Arbeitsende und Abendessen (`day_plan.rs:540–550`, Abendessen ab 18:30 ± 15, Zeile 531).
  - Ohne Schicht reicht er vom Morgen bis zum Abendessen (`day_plan.rs:624–631`).
- **Tagespläne [Code]:** `DayPlans` hält nur heute und morgen (`day_plan.rs:289–302`); morgen entsteht verteilt nach 04:00 (`day_plan.rs:675–689`).
  - `generate_day_plan(world_seed, agent, day, role)` ist rein (`day_plan.rs:442–444`). Sie zieht aus einem eigenen `agent_rng(seed ^ splitmix64(day+1), agent)` und berührt den `AgentRng` des Agenten nicht.
  - Der lebende Plan kann abweichen: `for_day_mut` wird beim Halten des Personals nach Ladenschluss aufgerufen (`crates/city_sim/src/business.rs:1527`, `1597`; Notiz 0016, Nachtrag zum Feierabend). Das Ende des Arbeitsblocks rückt dann mit.

### 1.4 Ladenzeiten, Rollen und die Rechnung für `b_flat_6` / `b_flat_3`

- **Kiosk [Code]:** Mo–Sa 08:00–18:00 (`content/districts/mini.ron:958`).
  - Letzter Einlass 15 min vor Schluss (`balance.ron:85`), also 17:45.
  - Letzte Startzeit der Aufgabe: 17:45 − 10 = **17:35** [Rechnung].
- **Bäckerei [Code]:** Mo–Sa 07:00–13:00 (`mini.ron:887`).
- **Tafel [Code]:** Di/Do/Sa 10:00–14:00 (`mini.ron:1023`).
- **Rollen [Code]** (`content/roles.ron`):
  - Verkäufer Mo–Sa 08:00–18:00 ± 10, also genau die Kioskzeiten (`roles.ron:31–46`);
  - Pendler Mo–Fr 08:00–16:30 ± 15 (`roles.ron:47–62`).
- **Haushalte im Viertel [Code]:**
  - `b_flat_6` = `["shopkeeper", "commuter"]` (`mini.ron:640`);
  - `b_flat_3` = `["commuter", "commuter"]` (`mini.ron:495`).
  - Alle anderen Haushalte haben ein Mitglied ohne Schicht oder einen Bäcker (Fenster ab 13:30) (`mini.ron:59–772`).
  - Nur diese beiden Haushalte haben also an keinem Werktag ein Fenster.
- **Rechnung Pendler werktags:**
  - Arbeitsende 16:15–16:45. Verfügbar ab 16:45–17:15, bis 17:35.
  - Das ergibt **20–50 min < 60**, also nie zuständig.
- **Rechnung Verkäufer:** Er steht von 08:00 bis 18:00 im Kiosk, also 0 min.
- **Folge:** Mo–Fr gilt `unreliable` und die Aufgabe ist `Open`. Samstags ist der Pendler frei und zuständig, **die Deckung ist dann nicht verlängert**:
  - Samstag: `cover_days` = 2 (So zu), `unreliable` = false.
  - Für 2 Mitglieder heißt das Auslöser 12 und **Ziel 16** [Rechnung].
  - Mo–Fr ist die Deckung 1 + 1 = 2, Auslöser 12, Ziel 16.
- **Werktagskauf (berichtigt) [Sonde, alle 45 Läufe]:** Die offenen Werktagsaufgaben verfallen oft, aber nicht „fast immer“ (so Fassung 2):

  | Haushalt | Werktags angelegt | erledigt | verfallen | Samstags angelegt | erledigt | verfallen |
  | --- | --- | --- | --- | --- | --- | --- |
  | `b_flat_3` | 432 | 278 (64 %) | 154 | 86 | 85 | 1 |
  | `b_flat_6` | 529 | 216 (41 %) | 313 | 92 | 71 | 21 |

  - Gekaufte Portionen je Haushalt und Woche: werktags 6,8–10,4, samstags 1,6–2,9 (`mini` 14 Tage und `last_300`, Woche 1 und 2 getrennt).
  - Der Samstag ist heute also der kleinere Kanal. Er legt nur an 43–46 % der Samstage überhaupt eine Aufgabe an, weil der Vorrat nach den Werktagskäufen meist über dem Auslöser 12 liegt.
- **Verbrauch (P3) [Sonde]:** gekochte Portionen (`food.cook`, beendet) je Mitglied und Tag, `mini` 14 Tage Seeds 1–36:

  | | Mo | Di | Mi | Do | Fr | Sa | So | je Woche und Haushalt |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | `b_flat_6` | 0,54 | 0,69 | 0,60 | 0,66 | 0,65 | 0,65 | 1,77 | 11,3 (p90 14, max 16) |
  | `b_flat_3` | 0,69 | 0,65 | 0,68 | 0,68 | 0,61 | 0,72 | 2,04 | 12,4 (p90 14, max 15,5) |
  | alle Haushalte | 0,77 | 0,78 | 0,75 | 0,75 | 0,76 | 0,84 | 1,94 | – |

  - `last_300` liegt gleich (`b_flat_6` werktags 0,58–0,73, So 1,73; `b_flat_3` 0,62–0,73, So 2,08).
  - Die Spalte „je Woche“ ist das Mittel aus zwei Wochen je Haushalt und Lauf (n = 96: 36 `mini`-Läufe und 60 `last_300`-Haushalte). Einzelne Wochen streuen stärker. `MEAL` trägt nur den Wochentag, nicht den Tag, deshalb gibt es keine Einzelwochen.
  - Mo–Fr zusammen: `b_flat_6` 6,5 je Haushalt (p90 8, max 10), `b_flat_3` 6,7 (p90 7,5, max 8,5).
  - `b_flat_6` ist durch Tage mit leerem Vorrat nach unten verzerrt (15 Haushaltstage mit Vorrat 0). `b_flat_3` hat keine und ist die bessere Referenz.
  - **Messfehler der Sonde:** Die Werte für `mini_7_tage` in `ana_probe_base.txt` (g) sind genau doppelt so hoch. Die Auswertung zählt dort 14 Tage `MEAL` und teilt durch eine Woche. Hier stehen nur die 14-Tage-Werte.
  - Der Pendler isst werktags außerdem beim Bäcker oder am Kiosk, der Verkäufer im Pausenraum (`staff.meal`, 1 518 in `b_flat_6`).
- **Berichtigung „16 → 0, etwa 4 je Tag“ (Lesart von Fassung 2):** Fassung 2 hat Zahlen aus 0030 auf den heutigen Stand übertragen. 0030 beschreibt dort den Stand c3 (vor #65); für 7bdc389 gilt:
  - In `last_300` Seed 1, `mini_5/b_flat_6` wurde der Vorrat an keinem Samstag aufgefüllt. Beide Samstagsaufgaben (Tag 6 und 13) und alle Werktagsaufgaben ab Tag 4 verfielen.
  - Der letzte Kauf war am Montag, Tag 1, mit 5 Portionen. Vom Startvorrat 12 plus 5 bis zum leeren Vorrat an Tag 10 sind das 17 Portionen in 9 Tagen, also etwa 0,95 je Mitglied und Tag [Sonde]. Das liegt im gemessenen Bereich, nicht bei 2.
  - „Aufgefüllt an den Tagen 6 und 13“ gilt in 0030 für den Stand c3, nicht für 7bdc389: Dort wurde an keinem Samstag aufgefüllt [Sonde]; am Sonntag, Tag 7, lag der Vorrat bei 7. Notiz 0030 ist also nicht falsch, Fassung 2 hat sie falsch gelesen. Die Rechnung „etwa 4 je Tag“ beruhte auf dieser Lesart und entfällt.

### 1.5 Essens-Kandidaten zu Hause und unterwegs

| Kandidat | Ort | Voraussetzung | Für den Pendler abends erreichbar? |
| --- | --- | --- | --- |
| `food.cook` | Herd zu Hause | Vorrat > 0 oder getragene Zutat (`ai.rs:2038`), heiler Kühlschrank und Herd | nein, Vorrat 0 |
| `food.eat` am Kühlschrank | zu Hause | eigene Ware mit Tag `food` (Brot) (`interactions.ron:427–442`); Werbung `{}`, der Gewinn kommt aus der Ware nur bei erfüllter Prüfung (`ai.rs:1586–1600`) | nur mit Brot im Kühlschrank; Brot gibt es nur bei der Bäckerei bis 13:00 |
| `food.eat_now` / `shop.buy_bread` | Bäckerei | offen 07:00–13:00 | nein |
| `bakery.breakfast` | Bäckerei | offen, Personal da (`tasks.ron:96–111`), Ende vor dem Aufbruch (`must_leave_before(est.worst)`, `ai.rs:1961`) | morgens 07:00 bis zum Aufbruch, abends nein |
| `kiosk.snack` | Kiosk | bis letzter Einlass 17:45 (`tasks.ron:113–127`) | nur 16:45–17:45, Hunger +35 |
| `staff.meal` | Personalraum | nur Personal im Arbeitsblock (`interactions.ron:267–277`) | nein, der Pendler hat keinen Personalraum; `outside_workplace` bietet nur `work.commuter_shift` (`objects.ron:158–168`) |

- **Die Pendelschicht hält den Hunger [Code]:** `work.commuter_shift` hat `ChangeNeedOverTime("hunger", 6.0)`, Durst +10, Blase +8, Energie −3 (`interactions.ron:228–246`), Kommentar „Pausen in der Außenwelt … halten diese Bedürfnisse etwa auf ihrem Stand“.
  - Der Abbau ist Hunger 6/h, Energie 4/h (`content/needs.ron:10–15`).
  - In der Schicht steht der Hunger also, die Energie fällt um 7/h.
- **Der Verkäufer** isst im Pausenraum des Kiosks (`mini.ron:985–986`).
- **Bedarf des Pendlers je Werktag** [Rechnung]: etwa 7–8 h wach außerhalb der Schicht · 6 + 8 h Schlaf · 2 ≈ **60–65**. (Fassung 1 rechnete falsch 16 h · 6 + 8 h · 2 = 112.)
- **Mit leerem Vorrat** kommt er werktags höchstens auf zwei gekaufte Mahlzeiten:
  - Frühstück 55 vor der Schicht, wenn es vor dem Aufbruch endet;
  - Imbiss 35 nach der Schicht, wenn er ihn wählt.

  Zusammen sind das 90 > 65. Frühstück allein (55) ist knapp; ohne beide fällt der Hunger um etwa 60–65 je Tag [Rechnung]. Was gemessen fehlt, steht in 1.9 (P6, P7).
- **Hunger beim Aufbruch:** Er bleibt bis zum Ende der Schicht etwa 8,5 h stehen. Wer mit Hunger unter 5 aufbricht, verletzt „Hunger < 5 ≤ 4 h“ **in der Schicht**, nicht nachts [Rechnung].
- **Frühstück beim Bäcker vor der Schicht (P6) [Diagnose, Abschnitt 4]:**
  - Die Bäckerei öffnet um 07:00, die Pendler brechen 07:17–07:47 auf.
  - `must_leave_before(est.worst)` (`ai.rs:1961`) rechnet mit Höchstdauern und voller Geduld an der Schlange (`ai.rs:2186`, `ai.rs:2322`). Das Worst-Case-Ende liegt im Median 34,5 min nach der Entscheidung; das Startfenster ist 0–10 min breit.
  - `bakery.breakfast` ist an 23 % der Pendler-Morgen mindestens einmal Kandidat.
  - Mit dem Hunger hat das kaum zu tun (Worst-Case 34,5 min bei Hunger ≥ 50, 35,3 min bei Hunger < 5, n = 3).

### 1.6 `wake_below` an `bed.sleep`: Content und Auswertung

- **Content [Code]:** `bed.sleep` mit `wake_below: { "hunger": 15.0, "thirst": 15.0, "bladder": 15.0 }` (`interactions.ron:12–33`, Zeile 32). Dazu kommen `ends_before_work: true` (Zeile 29) und `ChangeNeedOverTime("hunger", 4.0)`. Netto verliert ein Schlafender also 2/h Hunger.
- **Feld [Code]:** `Interaction::wake_below` (`crates/city_content/src/objects.rs:190–194`). Die Ladeprüfung steht in `registry.rs:570–585`.
- **Zeitpunkt [Code]:** `need_wake_time` (`crates/city_sim/src/objects.rs:735–763`). **Liegt ein Bedürfnis schon darunter, ist das `now`** (Zeile 751–753).
- **Vier Stellen werten es aus:**
  1. **Implizite Kandidaten, `score_agent`** (`ai.rs:1535–1548`):
     - `need_wake` mit den Bedürfnissen **jetzt** (`view.now`) und den Raten im Schlaf;
     - `alarm = min(Wecker, need_wake)`;
     - mit `view.now + route_ticks >= alarm` folgt `continue`.
     - Bei Hunger ≤ 15 ist `alarm = now`, deshalb **wird `bed.sleep` nicht angeboten**.
     - Für Hunger knapp darüber greift die harte Planstrafe (`too_short`, `ai.rs:2419–2429`, `MIN_ALARM_WINDOW_TICKS` 60 min, `ai.rs:126`). Netto 2/h im Schlaf heißt: Unter etwa 17 ist Schlaf praktisch weg.
  2. **Schritte zusammengesetzter Tasks, `estimate_step`** (`ai.rs:2164–2177`): dieselbe Regel. Im Content hat kein Task einen Schritt mit `bed.sleep` [Code, geprüft im Review].
  3. **Ende beim Start, `clamp_end`** (`objects.rs:1070–1110`, Zeile 1079–1087): `ends_at = min(gezogenes Ende, Wecker, Schlafenszeit-Ende, need_wake)`, gerechnet **zum Startzeitpunkt** nach dem Weg. Bei einem Bedürfnis schon darunter wird das ein Tick.
  4. **Neue Abbauraten, `rewake_after_rate_change`** (`objects.rs:766–812`, Funktion ab 771): Der Weckreiz wird neu berechnet, nur früher.
- **Lücke zwischen 1 und 3 [Rechnung]:** Die Bewertung prüft den Wert jetzt, `clamp_end` beim Start. Auf dem Weg fällt der Hunger wach mit 6/h.
  - Beispiel: Hunger 15,2, Weg 3 min. Die Bewertung rechnet den Weckreiz nach 6 min und bietet den Schlaf mit Strafe an. Bei Ankunft liegt der Hunger bei 14,9, `clamp_end` gibt einen Tick.
  - Heute ist das harmlos (ein Tick, neue Entscheidung). Für 2A ist es wichtig (3.2).
- **Notiz 0016 [Code]** (`docs/decisions/0016-beduerfnisse-im-tagesablauf.md:42–50`): „Wer schon darunter liegt, bekommt keinen Schlaf angeboten.“ Ohne Ausweg ist das die Falle.
- **Untätigkeit [Code]:** Ohne Kandidaten bleibt der Agent untätig und wacht nach 10–60 min wieder auf (`ai.rs:3043–3054`, `IDLE_MINUTES`, `crates/city_sim/src/scheduler.rs:133`).
  - `sofa.relax` bringt Energie +4/h, das hebt den Abbau von 4/h gerade auf (`interactions.ron:132–149`).
  - Fernsehen bringt keine Energie.
  - Deshalb fällt die Energie über mehrere Tage bis 0 [Messung, 0030: Tag 13 Energie 0].

### 1.7 Tafel und Notunterkunft

- **Tafel [Code]:**
  - `household.food_bank` (`tasks.ron:174–190`), Bedingung `FoodBankEligible`: Kasse unter 50 € je Mitglied (`balance.ron`, `household.food_bank_threshold_per_member`; `EligibilityRules`, `household.rs:63–88`).
  - Geöffnet Di/Do/Sa 10–14.
  - **Für berufstätige Haushalte nicht erreichbar** (Kasse zu hoch, Zeiten in der Schicht).
- **Notunterkunft [Code]:** `HomelessOrLacking` mit `home_lacking` (`household.rs:1783–1852`).
  - Sie hilft nur bei fehlenden oder kaputten Objekten (Schlafplatz, Toilette, Dusche), nicht bei leerem Vorrat.
  - Essen gibt es dort nicht.
- **Folge:** Beide sind für #105 kein Ausweg. Sie stehen als verworfene Optionen in 3.2.

### 1.8 Die Kette zusammengesetzt (berichtigt nach der Sonde)

Fassung 2 hatte eine Kette aus Rechnung und einzelnen Traces. Die Sonde (1.9) und die Diagnose (1.10) ergeben eine andere Kette:

1. **Versorgung heute:** Die Zielhaushalte `b_flat_3`/`b_flat_6` leben vor allem von offenen Werktagsaufgaben, die der Pendler nach der Schicht erledigt (41–64 %). Der Samstag ergänzt nur (1.4) [Sonde].
2. **Ausfall:** In `b_flat_6` verfallen werktags 59 % der Aufgaben, samstags 21 von 92 [Sonde].
   - Der Samstag fällt am Kiosk-Engpass und an der Ausschlussregel aus (1.10), nicht am Pendler in der Falle. Die Falle erklärt 1 der 19 verpassten Samstagsfristen in `b_flat_6` [Diagnose].
3. **Vorrat leer:** Fallen mehrere Werktage und ein Samstag zusammen aus, ist der Vorrat leer. Haushaltstage mit Vorrat 0 in `b_flat_6`: 15 in 45 Läufen. In `b_flat_3` gab es keinen [Sonde].
   - Bei 0,8–0,9 Portionen je Mitglied und Tag reicht ein Vorrat von 16 für 2 Personen etwa 9–10 Tage, ohne jeden Kauf (1.4).
4. **Abend nach der Schicht (P7):** Mit Vorrat 0 ist das erste Ergebnis bis 17:45 in 17 Fällen: Einkauf 7, Schlaf 6, Imbiss 1, nichts 3 [Sonde].
   - Alle 6 Schlafbeginne lagen bei Hunger ≥ 39. Der Hunger-Weckreiz fiel bei keinem in den Schlaf. Glied 3–4 aus Fassung 2 (Schlaf über den Einlass, dann Weckreiz nach Ladenschluss) kam **mit Vorrat 0 nicht vor**.
   - Schlafbeginne 16:00–17:45 mit Hunger-Weckreiz nach 17:45 gab es 4 von rund 2 600, alle mit Vorrat > 0.
5. **In der Falle:** Der Hunger liegt schon unter 15, der Vorrat ist 0.
   - `bed.sleep` wird nicht angeboten (`ai.rs:1546`).
   - Der Imbiss steht oft im Pool und verliert den Wurf. In den Fallen-Abenden (`mini` Seed 7 Tag 8–11, `last_300` Seed 1 Tag 12) stand `kiosk.snack` 6-mal in der Auswahl und wurde 1-mal gewählt; 4-mal gewann `tv.watch`, 1-mal der Einkauf [Sonde, `P7DEC`].
   - Untätig mit Hunger ≤ 15, ohne Essens-Kandidat, Vorrat 0, Kiosk zu: 1 980 min (`mini` Seed 7) und 1 640 min (`last_300` Seed 1) [Sonde, P1].
   - Folge: Energie unter 10 über 120 min in genau diesen beiden Läufen.
6. **Morgen (P6):** Viermal brach derselbe Pendler (`mini` Seed 7, Tag 8–11, Vorrat 0) mit Hunger < 5 auf. `bakery.breakfast` war an diesen Morgen kein Kandidat (`must_leave` oder Reservierung, 1.5). Einmal (Tag 8) ergab das Hunger < 5 über 240 min in der Schicht [Sonde, Diagnose 4].
7. **Ausmaß:** Hunger < 5 über 240 min trat in 2 von 45 Läufen auf (`mini` Seed 7: 2-mal, `last_300` Seed 1: 2-mal), immer beim Pendler aus `b_flat_6` mit leerem Vorrat.

**Was daraus folgt:**

- Der Hebel ist der Vorrat, wie in Fassung 2. Er wird aber nicht durch eine zu kleine Samstagsmenge knapp, sondern durch **unzuverlässige Käufe**: werktags durch den Wurf nach der Schicht, samstags durch den Kiosk-Engpass mit Ausschluss.
- 1A ersetzt die unzuverlässigen Werktagskäufe durch einen Samstagskauf. Das hilft nur, wenn der Samstag hält (2.7).
- 2A bleibt das Netz für die Energie (Glied 5).
- 2F zielte auf Glied 3–4 aus Fassung 2, das nicht vorkam (3.2, E14).
- P6 ist hier ein Symptom des leeren Vorrats. Als allgemeines Problem der Morgen-Bewertung gehört es in ein Folge-Issue (E17).

### 1.9 Ergebnisse der Sonde (P1–P7)

Sonde `probe_hunger_trap_105` auf 9875a00, 45 Läufe; Hash gleich dem Report in allen Läufen, Überläufe 0 [Sonde].

| Punkt | Frage | Ergebnis |
| --- | --- | --- |
| P1 | Wann wird `bed.sleep` wegen `wake_below` verworfen, mit welchen Essens-Kandidaten? | Untätig mit Hunger ≤ 15, ohne Essens-Kandidat, Vorrat 0, Kiosk zu: nur `mini` Seed 7 (1 980 min) und `last_300` Seed 1 (1 640 min), beide `b_flat_6`. In derselben Lage sonst in keinem Lauf (andere Lagen, mit Vorrat oder mit Durst: 20 min zusammen) |
| P2 | Warum fällt der Samstag aus? | Kiosk-Engpass und Ausschlussregel, in allen Haushalten (1.10). Die Falle erklärt 1 von 19 Fällen in `b_flat_6`. **Widerlegt Glied 7 der Kette aus Fassung 2** |
| P3 | Verbrauch je Mitglied | 0,54–0,73 werktags, 1,73–2,08 sonntags; 11–12 je Haushalt und Woche (1.4). Fassung 2 nahm etwa 4 je Haushalt und Tag an |
| P4 | Schlafbeginn mit Bedürfnis schon unter der Schwelle | 0 in allen Läufen (`ONETICK`) |
| P5 | Pendler mit Vorrat 0 um 18:00 an Werktagen | `mini` 14 Tage 5 von 3 960, `last_300` S1 3 von 1 100, S2–6 2 von 5 500, `ohne_geld` 0 |
| P6 | Hunger beim Aufbruch, Frühstück | Hunger < 5 beim Aufbruch: 4 (alle derselbe Pendler, Vorrat 0, keine Mahlzeit). Ohne Mahlzeit vor dem Aufbruch: 24 % aller Pendler-Aufbrüche. `bakery.breakfast` scheitert vor allem an `bind_at_start` (vor 07:00), an reservierten Auslagen und an `must_leave` (1.5) |
| P7 | Abend nach der Schicht | Mit Vorrat 0: 17 Fälle, Schlaf zuerst in 6, alle mit Hunger ≥ 39, kein Hunger-Weckreiz im Schlaf. Mit Vorrat > 0: Schlaf zuerst in 73 % (2 156 von 2 953), Einkauf 17 %. **Widerlegt Glied 3–4 der Kette aus Fassung 2** |

Grundlinie für die Abnahme (4.6), gemessen auf 9875a00 [Sonde]:

| Kennzahl | `mini_7_tage` | `mini` 14 Tage | `last_300` S1 | `last_300` S2–6 | `ohne_geld` |
| --- | --- | --- | --- | --- | --- |
| Seeds grün | 36/36 | 29/36 (Hygiene, Seed 7 Hunger und Energie) | 1/1 | 5/5 | 3/3 |
| Haushaltstage Vorrat 0 (davon `b_flat_6`) | 9 (2) | 18 (7) | 7 (6) | 22 (2) | 0 |
| Vorrat 0 Sonntag 08:00 (Zielhaushalte) | 2 (1) | 2 (1) | 2 (1) | 4 (0) | 0 |
| verfallene Einkaufsaufgaben | 103 | 217 | 70 | 330 | 23 |
| Hunger < 5 über 240 min | 0 | 2 (Seed 7: 1 Schicht, 1 außerhalb) | 2 (außerhalb) | 0 | 0 |
| Energie < 10 über 120 min | 0 | 1 | 1 | 0 | 0 |
| Schlaf je Bewohner und Tag (h) | 14,757 | 14,765 | 14,763 | 14,765 | 14,792 |
| Hunger-Minimum kleinstes/Mittel | 7,3/18,1 | 0,0/15,7 | 0,0/0,0 | 7,0/10,9 | 13,1/14,7 |
| Ausverkauf `groceries` max je Tag (min) | 45 | 55 | 40 | 55 | 45 |

- Haushaltstage mit Vorrat 0 nach Wohnung, alle Läufe: `a_flat_4` 23, `b_flat_6` 15, `b_flat_2` 9. Die anderen beiden sind Einpersonenhaushalte; dort fällt der Samstag als Verfall aus (1.10).

### 1.10 Warum der Samstag ausfällt (Diagnose)

Zusammenfassung von `diagnose.md`, Abschnitte 2–5 [Diagnose]:

- **Ausmaß:** 323 von 2 439 zugewiesenen Samstagsfenstern verpassen die Frist (13 %), je Wohnung 12–33 % (`b_flat_6` 19 von 58).
- **Warum der Einkauf kein Kandidat ist** (Hauptursache je verpasster Frist):
  - Kunden-Slot beider Auslagen reserviert: 188. Der Kiosk hat 2 Auslagen mit je einem Kunden-Slot, geteilt mit dem Imbiss und den Käufen von Werkzeug und Ersatzteilen (`content/districts/mini.ron:968–969`, `content/objects.ron:222–230`, Interaktionen `goods.take_snack`, `goods.take_tools`, `goods.take_spare_parts`, `goods.take_groceries`). Die Reservierung gilt für den ganzen Weg plus 5 min (`reservations.rs:4–13`), also etwa 10–15 min je Einkauf;
  - ausverkauft 09:00–10:00: 40 (Zielbestand 80, stündliche Lieferung mit 60 min Vorlauf, `content/businesses.ron:35`);
  - einmal im Pool, Wurf verloren, danach blockiert: 85;
  - sonst: 10.
- **Warum es so wenige Entscheidungen gibt:**
  - `tv.watch` läuft 30–60 min und ist nur durch Ereignisse mit Priorität > 20 zu unterbrechen. Haushaltsaufgaben erzeugen keine.
  - Ohne wählbaren Kandidaten wartet der Agent 10–60 min (`IDLE_MINUTES`, `ai.rs:3046–3049`). Wird die Auslage frei oder kommt die Lieferung, weckt ihn nichts.
  - Im Schnitt 3,4 Entscheidungen je verpasstem Fenster.
- **Planstrafe in der Morgenroutine:** Die Vorlaufzeit `from − 30` liegt in der Morgenroutine, die `shop` nicht erlaubt (Planstrafe 20). Dort ist der Einkauf −13 bis +3. Das kostet nur in 33 von 323 Fenstern mehr als die Vorlaufzeit.
- **Nach der Frist** (`check_deadlines` → `exclude_and_reassign` → `reassign`, `household.rs:1186–1311`):
  - Mehrpersonenhaushalte mit einem zweiten freien Mitglied werden gerettet (Neuverteilung).
  - Einpersonenhaushalte verfallen sofort (`someone_left` falsch, `household.rs:1287`).
  - In `b_flat_6` bleibt nur der arbeitende Verkäufer (Planstrafe 60); die Aufgabe verfällt um 17:35.
- **Wegwerf-Varianten** (45 Läufe, ohne 1A; Diagnose Abschnitt 6, nur Samstagszahlen sind Signal, die Summen schwanken um ±40):

  | Variante | Sa: verpasst / Fenster | Sa verfallen | `b_flat_6` Sa verpasst/Fenster/verfallen | verfallen gesamt |
  | --- | --- | --- | --- | --- |
  | Basis | 323 / 2 439 | 86 | 19/58/21 | 640 |
  | E-K: kein Ausschluss in der offenen Restzeit | 314 / 2 446 | 5 | 17/63/2 | 554 |
  | E-Ra: Wiedervorlage 5 min, nur `Assigned` | 98 / 2 324 | 17 | 0/54/3 | 554 |
  | E-Ra + E-K | 100 / 2 325 | 8 | 1/55/3 | 545 |
  | E-S: Zielbestand `groceries` 160 | 89 / 2 325 | 27 | 11/63/13 | 578 |
  | E-D: 4 statt 2 Auslagen | 153 / 2 346 | 44 | 14/61/17 | 584 |
  | **E-Ra + E-K + E-S** (Review 2, Lauf `r2_v_keep_rewake5a_s160`) | 15 / 2 290 | 4 | 0/59/3 | 585 |

  - Review 2 (12.2) hat E-Ra + E-K auch mit der Sonde und den JSON-Reports gemessen: Hunger-, Energie- und Vorrat-Zeilen siehe 0 und 12.2. Ausverkauf samstags dort 4 100 → 5 710 min (max 75), mit E-S 0.
  - **Rest nach dem Fix:** Alle verfallenen Samstagsaufgaben in E-Ra + E-K und in E-Ra + E-K + E-S sind offene Nachmittagsaufgaben (spontan oder Folgekauf), bei denen beim Verfall mindestens ein Mitglied, meist alle verfügbaren, im Tagschlaf liegen [Review 2, `tools/r2_open.py`]. Der Mechanismus ist derselbe wie werktags (nächster Punkt, E18).

- **Werktage, anderer Mechanismus:** Die verfallenen Werktagsaufgaben in `a_flat_4`, `b_flat_2` und `c_flat_2` sind spontan mittags geöffnete Aufgaben. In 46 von 46 Fällen lagen dann alle Mitglieder in einem 7–8 h langen Tagschlaf. Weder der Weckruf noch eine Unterbrechung erreicht sie (`wake_member`, `household.rs:1640–1645`). Das ist nicht Teil von #105 (E18).

---

## 2. Teil 1: Einkauf in Haushalten, in denen alle arbeiten

### 2.1 Was erreicht werden soll

Abnahmezeilen aus #105 und #101 und welcher Teil sie bedient:

| Zeile | Wer sie bedient |
| --- | --- |
| Kein Bewohner mit Hunger unter 5 über mehr als 4 Stunden | Teil 1 (Vorrat, mit verlässlichem Samstag 2.7). Alle 4 Fälle der Basis lagen bei leerem Vorrat (1.8). **In der Schicht:** Frühstück oder Kochen am Morgen; das Frühstück selbst ist Folge-Issue (E17). **Abends und nachts:** 2A hält die Energie, nicht den Hunger (3.1 b), falls nach E19 gebaut; 2F ist gestrichen (E14). Mit dem Samstagsfix allein gab es keinen Fall mehr [Review 2] |
| Haushaltstage mit leerem Vorrat höchstens auf dem Stand vor #65 | Teil 1 (Samstag 2.7, 1A, bei Bedarf 1B). Die Basis liegt schon darüber, vor allem durch Einpersonenhaushalte (1.9); Fassung der Grenze nach E16 |
| Verfallene Einkaufsaufgaben ≤ 1 je Haushalt und Woche, auch `b_flat_6`, `b_flat_3` | Zielhaushalte: 1A (werktags keine Aufgabe) und Samstag (2.7); verfallene Notkäufe nach E8. Übrige Haushalte: Samstag (2.7); der Rest kommt vom Tagschlaf (E18). Fassung der Grenze nach E16 |
| Kein leerer Vorrat am Sonntagmorgen auf mehr als 2 Seeds (#101) | Teil 1 |
| Keine Verschlechterung bei CriticalNeeds, ShiftAttendance, Schlaf und Hunger | Teil 1 und 2 (Energie über 2A) |

- **Gate `mini_7_tage` (C3):** Es prüft schon `CriticalNeeds` mit Hunger und Energie unter 10 über 120 min (`scenarios/mini_7_tage.ron`). Das ist strenger als die Hungerzeile aus #105.
  - Tritt die Falle in `mini_7_tage` auf, ist das Gate rot, egal was Teil 2 tut.
  - Teil 2 allein kann das Gate also nicht halten. Teil 1 muss die Falle dort verhindern, nicht nur abmildern.
  - In der Basis ist `mini_7_tage` grün (36/36), `mini` über 14 Tage auf Seed 7 rot durch Hunger und Energie (1.9).

### 2.2 Optionen

**1A: #101 (b) mit Deckung bis zum nächsten Fenstertag.**

- **Vorgeschichte (C4):**
  - Notiz 0027, „Entscheidungen nach der Messung“ (Zeile 229–241), hält Peters Richtung schon fest: „werktags keine offene Aufgabe ohne Verfügbarkeitsfenster, dafür Deckung bis zum nächsten Tag mit Fenster“. Das ist 1A.
  - Der Text von #101 nennt dagegen `open_extra_days` als Deckung. Das ist 1D.
  - Der #52-Entwurf (`d52/design.md:2378`, W6 a) hatte diese Deckung verworfen: „Pläne künftiger Tage gibt es um 04:00 nicht, eine Rollen-Näherung wäre ein zweites Planmodell“. Die Vorschau aus dem reinen `generate_day_plan` (2.4) beantwortet diesen Einwand: Sie ist kein zweites Planmodell, sondern dieselbe Funktion.
- **Fenstertag** eines Haushalts für eine Art: Ein Mitglied hätte an diesem Tag mindestens `min_window_minutes` Verfügbarkeit. Das ist dieselbe Bedingung wie in `best_candidate` (`household.rs:1040–1063`).
- **Ohne Fenster heute** (weder um 04:00 noch beim spontanen Bedarf) wird **keine** Aufgabe angelegt, wenn in den nächsten 7 Tagen ein Fenstertag kommt. Beide Pfade sind gesperrt, `distribute` und `open_on_demand`:
  - Ohne Sperre in `open_on_demand` legt der nächste 5-Minuten-Takt die Aufgabe als `Spontaneous` doch an, denn `tried` bleibt leer [Code, 1316–1371].
- **An einem Fenstertag** gilt als Deckung die Zahl der Tage bis zum **nächsten Fenstertag** statt bis zur nächsten Öffnung.
  - Für Haushalte mit täglichem Fenster ist das gleich `cover_days` [Rechnung]; ihr Ziel bleibt unverändert.
- **Rückfall:** Kommt in 7 Tagen kein Fenstertag (z. B. zwei Verkäufer, Test `shift_workers_only_get_open_chore_and_expire`), gilt das heutige Verhalten: offen, `open_extra_days`.
- **Menge an einem Fenstertag mit verlängerter Deckung (E12, 2.5):** Für die Tage bis zur nächsten Öffnung gilt weiter `daily_portions_per_member` (3), für die Tage darüber hinaus `extended_daily_portions_per_member` (neu, 1). Dazu kommt die Reserve.
- **Rechnung `b_flat_6` samstags** (`b_flat_3` gleich):
  - Nächster Fenstertag ist der nächste Samstag, Deckung 7; `cover_days` (Sa) = 2.
  - Auslöser 3 · 2 · 2 + 1 · 2 · 5 = 22, Ziel 22 + 2 · 2 = **26** [Rechnung].
  - Gebraucht werden 11–12 je Woche, p90 14, höchstens 16 (Zwei-Wochen-Mittel, 1.4) [Sonde]. Nach einer Woche bleiben im Mittel etwa 14, im ungünstigsten gemessenen Fall 10.
  - Der Samstagskauf ist dann im Mittel etwa 12 Portionen, also **ein Gang** (Kappe 24). Das gilt für jedes Ziel: Im eingeschwungenen Zustand ersetzt der Kauf nur den Wochenverbrauch. Einen zweiten Gang (α, Folgekauf) braucht es, wenn mehr als 24 fehlen; das kommt ab etwa einem ausgefallenen Samstag vor, bei jedem Ziel.
  - **Ein ausgefallener Samstag leert den Vorrat nicht sofort:** Mit etwa 14 Portionen und 1,6–1,8 je Tag reicht er im Mittel noch rund 8 Tage, beim p90 der Woche (14) bis etwa Freitag der Folgewoche [Rechnung].
  - Fassung 2 rechnete mit 3 je Mitglied und Tag über alle 7 Tage: Ziel 46, fast das Vierfache des gemessenen Wochenbedarfs. Am Kiosk ändert das im eingeschwungenen Zustand wenig (der Kauf bleibt etwa 12); es bindet aber rund 20 Portionen mehr Vorrat und Geld und verlangt einen Startvorrat von 34. Mehr Gänge bringt es nicht: Auch das erste Auffüllen (s1 34 minus etwa 6,5 Verbrauch, Fehlmenge etwa 18,5) ist ein Gang. Dafür überbrückt es etwa drei ausgefallene Samstage statt einen. Abwägung in E12.
- **Erste Woche (B4):** Der Startvorrat 6 je Mitglied (12 für `b_flat_6`) ist auf das heutige Verhalten abgestimmt (1.1). Mit 1A gibt es bis zum ersten Samstag keine Werktagsaufgabe mehr.
  - Gekocht wird Mo–Fr 6,5–6,7 je Haushalt, p90 8, höchstens 10 [Sonde]. Mit 12 bleiben am Samstagmorgen im Mittel etwa 5, im ungünstigsten Fall 1–2, bevor der Samstag sicher geklappt hat.
  - Das Gate `mini_7_tage` (Woche 1, `CriticalNeeds` unter 10 über 120 min, 2.1) hängt dann am ersten Samstag.
  - Deshalb gehört zu 1A (E3 d):
    - **(s1)** `stock_start_pantry` füllt Haushalte ohne Werktagsfenster bis zum ersten Fenstertag: `max(start_pantry_per_member · n, target(n, Deckung))` mit derselben Mengenregel. Für `b_flat_6` mit Start Montag: Deckung 5, `cover_days` (Mo) = 1, also 3 · 2 · 1 + 1 · 2 · 4 + 4 = **18** (Fassung 2: 34). Am ersten Samstag bleiben damit mindestens etwa 7. Für Haushalte mit täglichem Fenster ändert sich nichts. Eine Vorgabe aus Viertel oder Szenario (`HouseholdOverride`) geht weiter vor;
    - (s2) als Alternative: 1B übernimmt die erste Woche. Das macht 1B unbedingt.
  - Gemessen wird in Commit 4 eigens die erste Woche (`b_flat_3` und `b_flat_6`, Vorrat am Ende jedes Tages bis zum ersten Samstag), einmal auch mit s0.
- **Wirkung:**
  - **Spielgefühl:** Berufstätige machen einen Wocheneinkauf am Samstag, meist ein Gang. Plausibel. Werktags gibt es keinen sinnlosen Weckruf durch offene Aufgaben mehr (`wake_for`).
  - **Determinismus:** Die Vorschau ist eine reine Funktion (2.4), ohne Zufall aus `AgentRng`, mit `BTreeMap`-Reihenfolge wie bisher.
  - **Hash:** zwei neue Felder in `HouseholdDay` (2.6), angehängt in `hash_into`; ein neues Balance-Feld (E12). Alle Hashes ändern sich ohnehin, weil sich das Verhalten ändert.
  - **Snapshots:** Die drei Bewohner sind von 1A nicht direkt betroffen. Der Pendler gehört zu `b_flat_1` mit einer Arbeitslosen, also täglichem Fenster. Mittelbar können sich Kioskbestand und Schlange ändern [Annahme: Snapshot gleich, sonst begründen]. Zum Samstagsfix siehe 2.7.
  - **Laufzeit:** Die Vorschau läuft einmal um 04:00 je Haushalt mit höchstens 7 Tagen × Mitglieder. Danach wird nur ein gespeicherter Wert gelesen (2.6).
  - **Risiko (größer als in Fassung 2 angenommen):** Die ganze Woche hängt an einem Samstag.
    - Heute bringen die offenen Werktagsaufgaben den Zielhaushalten 7–10 Portionen je Woche, der Samstag 1,6–2,9 (1.4) [Sonde]. 1A nimmt den größeren Kanal weg.
    - Heute fällt der Samstag in `b_flat_6` in 21 von 89 Fällen mit Aufgabe aus (24 %) [Diagnose, Lauf `v_base`].
    - Abhilfe: Samstagsfix vor 1A (2.7; ohne 1A gemessen: 2 von 84 Fällen); die Menge überbrückt einen Ausfall fast eine Woche (oben); 1B als Rückfall nach Abbruchkriterium (2.3).

**1B: 1A plus Notkauf.**

- **Wann:** Der Vorrat liegt unter der Notschwelle (Vorschlag: `daily_portions_per_member · Mitglieder`, nach P3 etwa 4–5 Werktage Verbrauch im Mittel, 3–4 beim p90), es gibt keine aktive Aufgabe, die Art ist heute nicht in `tried`, und ein nicht ausgeschlossenes Mitglied hat heute ab jetzt noch mindestens `emergency_min_window_minutes` (20) Verfügbarkeit im Block mit `shop`.
  - Geprüft in `open_on_demand` (5-Minuten-Takt) und in `distribute` (04:00). Die Sperre aus 1A greift für den Notkauf nicht.
- **Was dann (A1):** eine **zugewiesene** Aufgabe mit neuer Herkunft `TaskOrigin::Emergency` (angehängt, Hash-Tag 3), nicht eine offene.
  - Zuständig ist das Mitglied aus `best_candidate(…, emergency_min_window_minutes, last)` mit `member_availability(…, from_minute = now)`. Fensterbeginn `from` und Frist kommen von dort.
  - **Frist [Rechnung]:** Für den Pendler ist das Segment z. B. 16:55–17:35. `deadline_minute` gibt dann `max(min(17:35, 18:55, 16:35), min(17:55, 17:35))` = 17:35, also die letzte Startzeit.
  - **Weckruf:** `wake_for` weckt bei `Assigned` nur die Zuständige zum Vorlauf (`lead_wake`). Ein Notkauf, der um 04:05 entsteht, weckt also niemanden im Morgengrauen. `may_take` lässt ihn erst ab `from − 30` zu, kein anderes Mitglied wirft mit.
  - **An der Frist:** `check_deadlines` → `exclude_and_reassign` → `reassign`. Um 17:35 bleiben keine 30 min bis zur letzten Startzeit, also verfällt die Aufgabe mit `NoOneAvailable` [Code, `household.rs:1302–1308`]. Kein Sonderpfad nötig; der Test prüft genau diesen Weg (4.1/6).
- **Dringlichkeit:** bei `origin == Emergency` immer 1,0, ob zugewiesen oder offen.
  - Gegen die Rampe ab 0,5 bei `Assigned` sind das bis zu +24 Punkte am Fensterbeginn, gegen die heutige offene Aufgabe nur etwa +2 (≈ 0,95 → 1,0, A1).
  - Fassung 2 schloss: Gegen `bed.sleep` verliert der Notkauf meist, nur 2F entscheidet den Wurf. **P7 widerspricht dem** [Sonde]: Bei Vorrat 0 war nach der Schicht 7-mal der Einkauf das erste Ergebnis, 6-mal der Schlaf (n = 17). Heute liegt die offene Werktagsaufgabe dort schon bei Dringlichkeit ≈ 0,95.
  - Ohne 2F (E14) wird 1B allein gemessen. Verliert der Notkauf oft gegen den Schlaf (Zähler: Notkauf verfallen, Schlaf gewählt), kommt 2F in der Form aus Fassung 2 (Essensgelegenheit: Imbiss oder aktiver Notkauf) als Rückfall zurück (E14).
- **Ziel:** Deckung bis zum nächsten Fenstertag (`record.cover`, 2.6). So überbrückt ein Notkauf bis Samstag. Der Gang bleibt auf 12 je Mitglied gekappt.
- **Wirkung:**
  - **Spielgefühl:** „Der Kühlschrank ist leer, ich geh nach der Arbeit noch schnell zum Kiosk.“ Gut lesbar.
  - **Determinismus:** wie 1A. Das Fenster wird aus dem heutigen Plan gelesen, nicht aus der Vorschau.
  - **Hash:** neue Variante `TaskOrigin::Emergency` (Tag 3) und die Zähler `emergency_opened` / `emergency_expired` in `ChoreCounters` (angehängt).
  - **Snapshots:** wie 1A.
  - **Laufzeit:** `member_availability` für heute, nur bei Haushalten unter der Notschwelle ohne aktive Aufgabe. Selten.
  - **Risiko:** Ein verfallener Notkauf ist eine verfallene Einkaufsaufgabe. Höchstens einer je Tag (`tried`), also bis zu 5 je Woche. Ob er zu „≤ 1 je Haushalt und Woche“ zählt, entscheidet Peter (E8).

**1C: Nur Notkauf, ohne (b).**

- Offene Aufgaben werktags bleiben; nur das Ziel wird bei fast leerem Vorrat verlängert.
- **Verfehlt** „verfallen ≤ 1 je Woche“: Die offenen Aufgaben verfallen wie heute [Sonde: `b_flat_6` bis 6 je Woche, 313 von 529 werktags].
- Nicht empfohlen.

**1D: (b) wörtlich, Deckung nur mit `open_extra_days`.**

- Samstags gilt Deckung 2 + 1 = 3, Auslöser 18, Ziel 22.
- **Berichtigt nach P3:** Fassung 2 verwarf 1D mit „etwa 4 je Tag, Mi/Do leer“. Gemessen sind 11–12 je Woche, p90 14, höchstens 16 [Sonde]. 22 reicht damit im Mittel eine Woche, mit 6–11 Portionen Rest.
- 1D trägt aber nur, weil 3 je Mitglied und Tag den Bedarf etwa dreifach überschätzt. Ändert sich der Plan eines Haushalts (Fenstertag Mittwoch statt Samstag), stimmt die Menge nicht mehr. 1A mit E12 nennt den Bedarf ausdrücklich.
- Weiter nicht empfohlen; als Option unter E9 aufgeführt, weil der Verwerfungsgrund aus Fassung 2 nicht hält.

**Verworfen (aus #101, unverändert):**

- (c) Personal kauft im eigenen Laden. Das hilft nur `b_flat_6` und kollidiert mit E2 a aus #65 (Kunden-Slots für Personal nur zur Kundenzeit).
- (d) Den Haushaltsterm anheben. Das wirkt auf alle Haushalte.

### 2.3 E1: Einkaufsregel

Wirkung je Option:

| | 1A (b) + Fenstertage | 1B = 1A + Notkauf | 1C nur Notkauf | 1D (b) + `open_extra_days` |
| --- | --- | --- | --- | --- |
| Spielgefühl | Wocheneinkauf am Samstag, werktags Ruhe | dazu der schnelle Gang nach der Arbeit bei leerem Kühlschrank | werktags weiter offene Aufgaben, die verfallen | wie 1A; Menge nur zufällig passend (2.2) |
| Determinismus | Vorschau rein (2.4), kein `AgentRng` | wie 1A, Fenster aus dem heutigen Plan | unkritisch | unkritisch |
| Hash | `HouseholdDay`: `cover` (+ ggf. `window_today`); Balance-Feld (E12) | dazu `TaskOrigin::Emergency` (Tag 3), Zähler | `TaskOrigin::Emergency` | nur Verhalten |
| Snapshots | unverändert erwartet, mittelbar über den Kiosk möglich | wie 1A | wie 1A | wie 1A |
| Laufzeit | Vorschau einmal um 04:00 | dazu `member_availability` nur unter der Notschwelle | wie 1B | keine |

Abnahme je Option:

| Option | verfallen ≤ 1 | Vorrat-Tage | Hunger < 5 ≤ 4 h | Eingriff |
| --- | --- | --- | --- | --- |
| 1A | Zielhaushalte ja (werktags keine Aufgabe) [Rechnung], **wenn der Samstag hält** (2.7) | besser, solange der Samstag klappt; ein Ausfall wird fast eine Woche überbrückt (2.2); erste Woche mit s1 | ja, solange der Vorrat hält (alle Fälle der Basis bei Vorrat 0, 1.8) | klein |
| 1B | ja, außer verfallene Notkäufe (E8) | besser, auch bei Ausfall des Samstags, wenn der Notkauf den Wurf nach der Schicht oft genug gewinnt (P7: 7 von 17) | wie 1A, auch nach einem Ausfall | mittel |
| 1C | nein | etwas besser | teils | klein |
| 1D | ja | im Mittel wie 1A (Ziel 22 statt 26), knapper bei hohem Verbrauch | wie 1A | klein |

**Empfehlung: 1A fest (Peter, E1), mit Samstagsfix davor (E10, E11); 1B bedingt.**

- E1 war vor allem die Bestätigung von 1A gegen 1D (C4): Peters Richtung aus 0027 gegen den Wortlaut von #101. Peter hat 1A entschieden.
- **Sonde und Diagnose berühren E1 an zwei Stellen** (E9):
  - Die Werktagsaufgaben verfallen nicht „fast immer“, sondern bringen den Zielhaushalten heute den größeren Teil des Vorrats (1.4). 1A nimmt diesen Kanal weg.
  - Der Verwerfungsgrund für 1D (Vorrat Mi/Do leer) fällt mit P3 (2.2).
  - Empfehlung bleibt 1A, aber nur zusammen mit dem Samstagsfix (2.7) und erst nach ihm.
  - **Review 2:** Der Samstagsfix allein senkt Vorrat-0-Tage, Hunger- und Energie-Strähnen schon fast auf 0 (0, 12.2). 1A wird danach nur noch für die Zeile „verfallen ≤ 1 je Haushaltswoche“ in den Zielhaushalten gebraucht. Mit Fix bleiben dort werktags bis 5 verfallene je Woche (`b_flat_6`), weil die offenen Werktagsaufgaben weiter angelegt werden. Dazu kommt das Spielgefühl: werktags kein Weckruf für eine Aufgabe, die niemand nehmen kann. Unter 1A ist die Zeile für die Zielhaushalte fast von selbst erfüllt: Samstags gibt es höchstens eine verfallene Aufgabe, denn nach einem Verfall steht die Art in `tried`, und sonst kann höchstens der Folgekauf verfallen. Werktags gibt es keine Aufgabe, außer dem Notkauf (1B). Die eigentliche Prüfung des Samstags ist deshalb die Ausfallquote (E15), nicht diese Zeile.
- 1B (Commit 6) kommt nur nach der Messung von Samstagsfix + Kiosk + 1A (Messpunkt M2 nach Commit 4) bzw. + 2A (nach Commit 5, wenn 2A nach E19 gebaut wird), ohne 2F (E14).
- **Abbruchkriterium, vorher festgelegt (E15; ersetzt das Kriterium aus Fassung 2):** Der Notkauf-Commit entfällt, wenn am letzten Messpunkt vor Commit 6 in den Messläufen (4.6, 45 Läufe) alle fünf Bedingungen gelten:
  1. **Samstags-Ausfallquote der Zielhaushalte ≤ 3 %.**
     - Zähler: Samstage, an denen `b_flat_3` oder `b_flat_6` eine Einkaufsaufgabe hatte und **kein** Gang erledigt wurde. Nenner: Samstage dieser Haushalte mit Einkaufsaufgabe.
     - Gezählt je Haushalt und Samstag, nicht je Aufgabe und nicht je zugewiesenem Fenster. Ein Folgekauf am selben Samstag zählt nicht extra.
     - Basis 9875a00: 22 von 174 = 12,6 % (`b_flat_6` 21 von 89, `b_flat_3` 1 von 85) [Diagnose-Läufe `v_base`].
     - Mit E-Ra + E-K, ohne 1A: 3 von 171 = 1,8 % (`b_flat_6` 2 von 84, `b_flat_3` 1 von 87) [Diagnose-Läufe `v_keep_rewake5a`].
     - Mit E-Ra + E-K + E-S (Zielbestand 160), ohne 1A: 4 von 190 = 2,1 % (`b_flat_6` 3 von 91, `b_flat_3` 1 von 99) [Review 2, `r2_v_keep_rewake5a_s160`]. Alle 4 sind spontane Nachmittagsaufgaben im Tagschlaf. Mit 1A wird daraus eine zugewiesene Morgenaufgabe (Auslöser 22 um 04:00); diese Fälle sollten dann wegfallen [Rechnung].
     - Mit 1A hat jeder Samstag eine Aufgabe (rund 396 im Nenner), und der Kiosk wird samstags voller. Die Grenze 3 % (etwa 12 Samstage) lässt dafür Raum, liegt aber unter einem Viertel der Basis.
  2. **Kein Zielhaushalt fällt an zwei aufeinanderfolgenden Samstagen aus** (Basis: 1, `last_300` Seed 1, `mini_5/b_flat_6`; mit E-Ra + E-K: 0).
  3. **Haushaltstage mit Vorrat 0 in den Zielhaushalten: höchstens 3 über alle 45 Läufe** (Basis 15, alle `b_flat_6`; mit E-Ra + E-K ohne 1A 1, mit E-S dazu 2 [Review 2]). Die allgemeine Zeile „Stand vor #65“ (4.6) entscheidet hier nicht: Sie hängt in der Basis vor allem an Einpersonenhaushalten (1.9) und würde 1B immer auslösen.
  4. **Kein leerer Vorrat vor dem ersten Samstag** in `b_flat_3` und `b_flat_6` (erste Woche mit s1).
  5. **Kein Hunger unter 5 über 4 Stunden** in einem Zielhaushalt.

  Sonst kommt 1B. Es wird ohne 2F gemessen (E14).
- Peter kann auch „1A und 1B fest“ wählen. Dann fällt nur die Zwischenmessung als Entscheidungspunkt weg; gemessen wird trotzdem je Commit.

### 2.4 Vorschau auf künftige Fenstertage (technisch entschieden, früher E2)

`DayPlans` kennt nur heute und morgen [Code, `day_plan.rs:289–302`]. Morgen entsteht erst nach 04:00 [Code, 675–689].

| Variante | Wie | Für | Gegen |
| --- | --- | --- | --- |
| (i) statisch | `RoleDef::shift_for(weekday)` (`crates/city_content/src/roles.rs:93`), Schichtende plus Jitter im ungünstigsten Fall, plus `after_shift` gegen die statischen Öffnungszeiten | keine Pläne, billig | ein zweites Planmodell, genau der Einwand aus dem #52-Entwurf (W6 a). Kann vom echten Plan abweichen (Jitter, Spätschicht-Zweig) |
| **(ii) erzeugte Pläne** | `generate_day_plan(seed, agent, d, role)` für d = heute+1 … heute+7, dann `availability` gegen die **statischen** Ortsfenster | gleich dem **erzeugten** Plan, den `DayPlans` später bekommt (rein). Der lebende Plan weicht nur beim Halten des Personals ab (`business.rs:1527`, `1597`), und das betrifft nur das Ende des Arbeitsblocks von Personal am Ladenschluss | etwas teurer (≤ 7 Pläne je Mitglied und Tag); Abhängigkeit von `WorldSeed` |
| (iii) keine Vorschau | Deckung = `cover_days` + `open_extra_days` | trivial | ist 1D, verworfen |

- **Gewählt: (ii).** Keine Frage an Peter: Sie folgt aus seiner Richtung in 0027 und beantwortet den Einwand aus dem #52-Entwurf.
  - Die Vorschau stimmt mit dem erzeugten Plan überein, aus dem `distribute` um 04:00 liest. Das Halten des Personals verschiebt erst später am Tag.
  - Zum Rechnen dient dieselbe Funktion `availability` (`household.rs:635`).
- **Abweichung bleibt nur beim Ortsfenster:**
  - Künftige Tage kennen nur die Öffnungszeiten, nicht das Kundenfenster aus Personal.
  - Ein statisches Fenster `open .. close − last_entry − margin` ist für den Kiosk bei normalem Dienst gleich dem Kundenfenster [Rechnung].
- **Kosten [Annahme, gemessen in 4.6]:** `last_300` mit 300 Bewohnern hat höchstens rund 2 100 Plan-Erzeugungen je Spieltag. Klein gegen die Aktionswahl.

### 2.5 E3: Wochenmenge, Notschwelle, Notfenster, Startvorrat (Mengen neu nach P3)

Peter hat E3a α, E3b < 1 Tagesbedarf und E3d s1 entschieden. Die Optionen bleiben; neu abgeleitet werden nur die Mengen, auf denen sie stehen (E12).

- **Mengenregel für die verlängerte Deckung (neu, E12):**
  - Fassung 2 rechnete `trigger = daily_portions_per_member · n · Deckung` (3 je Mitglied und Tag). Die 3 sind für eine Deckung von 1–2 Tagen gedacht, an denen alle zu Hause kochen (`balance.ron`, Kommentar O16: „rund 2,2 Portionen am Tag, wenn nur gekocht wird“).
  - Über eine Woche kochen die Zielhaushalte 0,8–0,9 je Mitglied und Tag (1.4): werktags 0,54–0,73, sonntags 1,73–2,08 [Sonde].
  - **Regel:** `trigger(n, cover, full_rate_days) = daily_portions_per_member · n · full_rate_days + extended_daily_portions_per_member · n · (cover − full_rate_days)`, `target` = `trigger` + `reserve_per_member · n`.
    - Mit Vorschau ist `full_rate_days` = `cover_days`, die heutige Deckung bis zur nächsten Öffnung (`household.rs:727–731`).
    - Für `full_rate_days == cover` (alle Haushalte mit täglichem Fenster und alle Tage ohne Vorschau) ist das die heutige Formel; Test 4.1/3 sichert das.
    - **Der verminderte Satz gilt nur für Tage aus der Vorschau** (Deckung bis zum nächsten Fenstertag, 2.4). Im Rückfall `None` ist die Deckung `cover_days + open_extra_days` (heutiges Verhalten, offen); dort übergeben die Aufrufer als Vollsatz-Tage die ganze Deckung, also `cover` statt `cover_days`, und es bleibt beim vollen Satz. Sonst bekämen zwei Verkäufer (Test `shift_workers_only_get_open_chore_and_expire`, 4.1/4) Ziel 12 statt heute 16. Test 4.1/4 prüft die Menge im Rückfall mit.
  - **Neues Balance-Feld** `extended_daily_portions_per_member` in `HouseholdBalance` (`balance.rs:58–90`, `#[serde(default)]`, Standard 1 im Code, Wert in `balance.ron` mit Kommentar und Verweis auf diese Messung; Prüfung in `findings`: > 0 und ≤ `daily_portions_per_member`).
  - **Wert 1**, begründet:
    - Mittel `b_flat_3` 12,4 je Woche, also 0,89 je Mitglied und Tag; `b_flat_3` ist ohne Leertage die bessere Referenz (1.4);
    - p90 der Zwei-Wochen-Mittel 14, also 1,0 je Mitglied und Tag. Einzelwochen streuen stärker; dafür stehen die Reserve (2 je Mitglied) und die 3 je Mitglied und Tag für die ersten `cover_days` (samstags 2 Tage: 12 statt gemessen etwa 5).
  - **Ergebnis:**

    | Fall | Deckung | `cover_days` | Auslöser | Ziel | Fassung 2 |
    | --- | --- | --- | --- | --- | --- |
    | `b_flat_6`/`b_flat_3` samstags | 7 | 2 | 22 | **26** | 46 |
    | Startvorrat s1, Start Montag | 5 | 1 | 14 | **18** | 34 |
    | Notkauf (1B) am Mittwoch | 3 | 1 | 10 | 14 | 22 |
    | Haushalt mit täglichem Fenster | = `cover_days` | | wie heute | wie heute | wie heute |

  - **Wirkung auf den Kiosk:** Der Samstagskauf eines Zielhaushalts wird im Mittel etwa 12 statt heute 1,6–2,9 (plus 7–10 werktags). Das kommt von 1A selbst (der Einkauf wandert vom Werktag auf den Samstag), nicht von der Höhe des Ziels; mit Ziel 46 wäre der eingeschwungene Samstagskauf ebenso etwa 12. Für ein Viertel mit `b_flat_3` und `b_flat_6` sind das samstags rund 20 Portionen mehr, bei einem Zielbestand von 80 je Stunde (`businesses.ron:35`). Die Fehlmenge am Samstag ist der Verbrauch seit dem letzten gelungenen Kauf (am ersten Samstag dazu Ziel minus s1), gedeckelt durch das Ziel. Nach einem ausgefallenen Samstag sind das bei jedem Ziel etwa 24 (zwei Wochen Verbrauch); das Ziel begrenzt nur, wie viel nachgeholt werden kann. Gemessen wird der Ausverkauf am Samstag (4.6, E13).
- **E3a Wochenmenge: α bleibt** (Peter), mit neuer Rolle:
  - Im Regelfall reicht ein Gang (etwa 12, Kappe 24), bei jedem Ziel, auch beim ersten Auffüllen nach s1. Der Folgekauf (α) kommt ab etwa einem ausgefallenen Samstag ins Spiel (Fehlmenge etwa 24, an der Kappe), bei jedem Ziel. Das Ziel bestimmt nur, wie viel nachgeholt werden kann (höchstens das Ziel selbst) und wie viele Ausfälle vergehen, bis der Vorrat leer ist.
  - Rückfall β oder α′ unverändert, wenn der Folgekauf in der Messung auf mehr als 2 Seeds verfällt.
  - β (Kappe 24 je Mitglied) ist nicht mehr nötig.
- **E3b Notschwelle (nur 1B): < 1 Tagesbedarf bleibt** (Peter): `daily_portions_per_member · n`, für 2 Personen 6.
  - Nach P3 ist das etwa 4–5 Tage Verbrauch an Werktagen im Mittel (6,5–6,7 Mo–Fr), 3–4 beim p90 (8) [Rechnung]. Der Notkauf kommt also früh genug, um einen ausgefallenen Samstag zu überbrücken, bevor der Vorrat leer ist.
- **E3c Notfenster (technisch, keine Frage an Peter):** neues Feld `emergency_min_window_minutes` in `HouseholdBalance` (`balance.rs:58–90`, `#[serde(default)]`, Standard im Code; Wert in `balance.ron`; Prüfung in `findings`, > 0). Startwert 20 min, weil der Pendler 20–50 min hat (1.4); die Messung legt ihn fest. `min_window_minutes / 2` = 30 verfehlte den Pendler bei spätem Schichtende. Nur mit 1B.
- **E3d Startvorrat erste Woche: s1 bleibt** (Peter), mit Wert 18 statt 34 für `b_flat_6`/`b_flat_3` (Tabelle oben).
  - Mit s0 (12) bleiben am ersten Samstag im ungünstigsten gemessenen Fall 1–2 Portionen; mit s1 etwa 7 (2.2) [Rechnung aus Sonde].
  - Die Messung in Commit 4 vergleicht s0 und s1 einmal.

### 2.6 Entwurf (Code)

Alles in `crates/city_sim/src/household.rs`. Keine neue Abhängigkeit.

```rust
/// Tage bis zum nächsten Fenstertag nach `day` (1..=7) für die Art `kind`:
/// ein Tag, an dem ein Mitglied laut erzeugtem Plan mindestens
/// `min_window_minutes` im passenden Block hat, während der Ort nach seinen
/// Öffnungszeiten offen ist (Vorschau, 2.4). `None`: keiner in 7 Tagen.
pub fn days_to_window_day(world: &World, kind: &ChoreKind, hh: &HouseholdView, day: u64) -> Option<u32>;

/// Ortsfenster aus den statischen Öffnungszeiten (künftige Tage, ohne
/// Kundenfenster): Betrieb `open .. close − last_entry − margin`, sonst wie
/// `place_windows`.
fn static_place_windows(world: &World, kind: &ChoreKind, home: PlaceId, day: u64) -> Vec<Segment>;
```

- **`HouseholdDay`** bekommt zwei Felder, beide **im Hash**, angehängt nach `current` in `hash_into` (`household.rs:355–375`):
  - `window_today: bool`: Um 04:00 hatte ein Mitglied ≥ `min_window_minutes`, also `best.is_some()`. Fallen `best.is_some()` und `!unreliable` zusammen, reicht `unreliable`; dann entfällt das Feld. Vor dem Commit prüfen, ob `probe` in `distribute` (Zeile 1115–1134) dieselbe Art betrachtet.
  - `cover: u32`: die Deckung des Tages, um 04:00 berechnet, **an jedem Tag** (B5):
    - mit Fenster heute: `days_to_window_day(…).unwrap_or(cover_days)`. Es ist ≥ `cover_days`, weil ein Fenstertag ein Öffnungstag ist;
    - ohne Fenster heute und mit `Some(d)`: `d` (z. B. Montag → 5 bis Samstag). Diesen Wert liest der Notkauf;
    - ohne Fenster heute und mit `None`: `cover_days + open_extra_days` wie heute.
  - `open_on_demand` und der Notkauf lesen `record.cover`, statt die Vorschau alle 5 Minuten neu zu rechnen.
- **`distribute`** (Zeile 1143–1166):
  - Ohne Fenster heute und mit `Some(_)` wird keine Aufgabe angelegt (`record.current = None`), außer dem Notkauf (1B). Der Zähler bleibt unberührt, ebenso der Weckruf.
  - Ohne Fenster heute und mit `None` gilt das heutige Verhalten (offen).
- **`open_on_demand`** (Zeile 1316–1371):
  - Ohne Fenster heute und mit einem Fenstertag voraus wird keine spontane Aufgabe angelegt.
  - **Ausnahme 1B:** Notkauf nach 2.2, als `Assigned` an das Mitglied aus `best_candidate(…, emergency_min_window_minutes, last)` mit `member_availability(…, from_minute = now)` (Zeile 997–1037, wie in `reassign`). Herkunft `Emergency`, Ziel mit `record.cover`, Weckruf über `wake_for` (dort `lead_wake`).
- **`urgency`** (Zeile 468–485): bei `origin == Emergency` immer 1,0, für `Assigned` und `Open`.
- **Mengenregel (E12):** `trigger` und `target` (`household.rs:734–745`) bekommen die Zahl der Vollsatz-Tage (`full_rate_days`) als zusätzliches Argument (2.5). Aufrufer: `distribute` (Zeile 1143–1147), `open_on_demand` (Zeile 1345–1346), `stock_start_pantry` (s1) und der Notkauf.
  - Mit Vorschau (`Some(_)`, Deckung bis zum Fenstertag): `full_rate_days = cover_days`.
  - Ohne verlängerte Deckung und im Rückfall `None` (Deckung `cover_days + open_extra_days`): `full_rate_days = cover`. Dann ist das Ergebnis byte-gleich zu heute; Test 4.1/3 und 4.1/4 sichern das.
  - **Kein neues Feld dafür:** `distribute` kennt die Vorschau direkt. `open_on_demand` und der Notkauf leiten `full_rate_days` aus dem gespeicherten `record.cover` und dem Wochentag ab: Ist `record.cover` größer als `cover_days(Wochentag)` und `days_to_window_day` heute `Some(_)`, gilt `cover_days(Wochentag)`, sonst `record.cover`. Die Feldzahlen in `HouseholdDay` (2.2 Hash, Tabelle 2.3) bleiben deshalb gleich. Voraussetzung: Die Vorschau liefert tagsüber dasselbe wie um 04:00 (Test 4.1/5 prüft die Übereinstimmung mit dem Plan). Hält das nicht, kommt ein Merker `cover_from_preview: bool` in `HouseholdDay` dazu (ein gehashtes Feld mehr).
- **Zähler und Report:** `aufgaben_notkauf` (geöffnet, verfallen) nach `aufgaben_verfallen` im CSV (`crates/city_headless/src/lib.rs:555–565`). Gebraucht für E8.

### 2.7 Samstag: Ausschluss und Wiedervorlage (neu, E10, E11)

**Ziel:** Der Samstag muss halten, bevor 1A die Werktagskäufe wegnimmt (1.8, 2.2). Der Fix wirkt auf **alle** Haushalte, nicht nur auf die Zielhaushalte, und an allen Tagen, an denen eine Frist verpasst wird.

**E10: Was nach einer verpassten Frist gilt (E-K).**

- **Heute [Code]:** `check_deadlines` → `exclude_and_reassign` → `reassign` (`household.rs:1186–1311`).
  - Die Zuständige kommt in `excluded`, für alle Arten des Tages (`household.rs:335–337`).
  - Findet `reassign` kein anderes Mitglied mit ≥ 30 min Fenster, wird die Aufgabe offen, solange `someone_left` gilt (`household.rs:1287`, `1302`). Sonst verfällt sie sofort.
  - `may_take` (`household.rs:459`) und `wake_for` (`household.rs:1682`) lassen Ausgeschlossene bei offenen Aufgaben nicht zu.
- **Folge [Diagnose]:** Einpersonenhaushalte verfallen an der Frist (`a_flat_4` 38, `b_flat_2` 23 Samstage). In `b_flat_6` bleibt nur der arbeitende Verkäufer, Verfall um 17:35 (19). Der Pendler ist samstags den ganzen Tag frei, darf aber nicht mehr.
- **Vorgeschichte [Code]:** `check_deadlines` verzichtet schon heute auf den Ausschluss, wenn die Aufgabe nicht mehr erreichbar ist. Der Kommentar (`household.rs:1180–1185`, Notiz 0027) begründet das damit, dass ein Haushalt aus einer Person sonst am selben Tag nicht mehr auf den Kiosk zurückfallen darf. E10 setzt denselben Gedanken für die offene Restzeit fort.
- **Optionen:**
  - **(a) E-K, wie gemessen:** Ausschluss gilt nur für die Neuverteilung. Ist kein anderes Mitglied zuständig zu machen, wird die Aufgabe bis zur letzten Startzeit offen, **auch für die bisherige Zuständige**.
    - Umsetzung: `excluded` wirkt nur noch in `best_candidate` (`reassign`). `someone_left` entfällt; offen wird, wenn `last ≥ from_minute + MIN_REMAINING_MINUTES`. `may_take` und `wake_for` übergehen `excluded` bei `Open`.
    - Feld-Doku von `excluded` anpassen: „bekommen heute keine Zuweisung mehr“.
    - Wirkung ohne 1A: Samstagsaufgaben verfallen 86 → 5; verpasste Fristen bleiben (314), weil nur der Verfall verhindert wird [Diagnose].
  - (b) Ausschluss bleibt, nur Einpersonenhaushalte werden offen. Hilft `b_flat_6` nicht (dort bleibt der Verkäufer „übrig“). Nicht empfohlen.
  - (c) nichts. Samstagsverfall bleibt bei 86, 1A trägt nicht.
- **Empfehlung (a).**
- **Risiko:**
  - Wer wegen eines **Abbruchs** ausgeschlossen wurde (`exclude_and_reassign` greift auch dort), darf die offene Aufgabe wieder nehmen. Eine Abbruch-Schleife begrenzt `ABORT_PENALTY` (1000 Punkte für 2 Spielstunden auf denselben Task, `tasks.rs:41–43`) [Code].
  - Offene Aufgaben wecken über `wake_for` jetzt auch die Ausgeschlossene, wenn sie untätig ist.

**E11: Wiedervorlage untätiger Zuständiger (E-Ra).**

- **Heute [Code]:** Ohne wählbaren Kandidaten wartet ein Agent `random_minutes(IDLE_MINUTES)`, also 10–60 min (`ai.rs:3043–3054`, `scheduler.rs:133`). Früher weckt ihn nur `slot_free_at`, und das gilt nur für die Dusche der Morgenroutine (`ai.rs:1671–1676`). Wird eine Auslage frei oder kommt die Lieferung, erfährt der Zuständige nichts davon.
- **Optionen:**
  - **(a) E-Ra, wie gemessen:** Ist dem Agenten eine Haushaltsaufgabe **zugewiesen** und darf er sie jetzt nehmen (`Assigned`, `may_take`), wird die Wartezeit auf `assigned_idle_recheck_minutes` gedeckelt.
    - Neues Feld in `HouseholdBalance`, Standard 5 im Code, Wert in `balance.ron`. Prüfung in `findings` (city_content): > 0 und ≤ 60; `IDLE_MINUTES` liegt in city_sim und ist dort nicht sichtbar. Dass der ausgelieferte Wert unter `IDLE_MINUTES.0` (10) liegt, prüft ein Test in city_sim (Teil von 4.2/12).
    - Der Zufallszug bleibt: erst `random_minutes` ziehen, dann deckeln. So bleibt der Zustand des `AgentRng` gleich, nur der Zeitpunkt der nächsten Entscheidung ändert sich.
    - Wirkung ohne 1A: verpasste Samstagsfristen 323 → 98, Samstagsverfall 86 → 17 [Diagnose].
    - **Gemessen nur für `Groceries`** (Schalter `EXP_REWAKE_ASSIGNED` im Untätig-Zweig, `m105/diag/src/crates/city_sim/src/ai.rs`). Die Umsetzung gilt für jede zugewiesene Haushaltsaufgabe, also auch für die Tafel (`FoodBank`, nur in `ohne_geld`). Das prüft die Messung in `ohne_geld_14_tage` (Tafel erledigt/verfallen gegen M0) [Review 2].
  - (b) E-R: auch bei offenen Aufgaben. Samstagswirkung fast gleich (89 verpasst), aber alle Mitglieder eines Haushalts mit offener Aufgabe entscheiden alle 5 min neu. Mehr Laufzeit, kein Mehrwert am Samstag.
  - (c) gezielt: den Zeitpunkt merken, an dem die blockierende Reservierung abläuft oder die nächste Lieferung ankommt, analog zu `slot_free_at`. Genauer, aber mehr Code; nicht gemessen. Verfeinerung nach (a).
  - (d) `tv.watch` an der Frist einer zugewiesenen Aufgabe enden lassen (wie `ends_before_work`). Nicht gemessen; der Einkauf scheitert meist an der Blockade, nicht am Fernsehen (231 von 323 Fenstern nie wählbar) [Diagnose]. Folge-Issue (E18).
- **Empfehlung (a)**, zusammen mit E10: verpasste Samstagsfristen 323 → 100, Samstagsverfall 86 → 8 (ohne 1A) [Diagnose].
- **Planstrafe in der Morgenroutine** (Vorlaufzeit `from − 30` mit Planstrafe 20, 1.10): nicht Teil von #105. Sie kostet nur in 33 von 323 Fenstern mehr als die Vorlaufzeit [Diagnose]; Folge-Issue (E18).

**Wirkung von E10 und E11:**

- **Spielgefühl:** Wer den Einkauf am Vormittag nicht schafft, geht später noch. Wer am Kiosk vor einer belegten Auslage steht, versucht es nach ein paar Minuten wieder, statt eine Stunde nichts zu tun.
- **Determinismus:** Beide lesen nur gehashten Zustand (`HouseholdChores`). E11 ändert keinen Zufallszug. Der Ereignissprung plant die nächste Entscheidung wie bisher über `trigger_for(next, IdleTimeout)`; Test 4.1/14.
- **Hash:** kein neuer Zustand. Ein neues Balance-Feld (E11). Alle Hashes ändern sich, weil sich das Verhalten ändert.
- **Snapshots:** Änderung möglich. E11 wirkt auch werktags, wenn ein Bewohner der Snapshots im Fenster seiner zugewiesenen Aufgabe untätig ist; E10, wenn er eine Frist verpasst. Jede Änderung wird mit der Kandidatentabelle der ersten Abweichung begründet (wie PR #104).
- **Laufzeit:** E11 erzeugt mehr Entscheidungen, nur für untätige Zuständige. Mit E-K + E-Ra: Entscheidungen über alle 45 Läufe 957 946 → 965 740 (+0,8 %) [Review 2]. Gemessen wird die Laufzeit in `last_300` (4.6).
- **Weitere Wirkung ohne 1A [Review 2]** (Sonde und JSON-Reports, 45 Läufe, `m105/diag/r2_*`):
  - Hunger < 5 über 240 min 4 → 0; Energie < 10 über 120 min 2 → 0; untätig mit Hunger ≤ 15 bei Vorrat 0 und geschlossenem Kiosk (P1) 3 620 min → 0.
  - Haushaltstage mit Vorrat 0: 47 → 3 (Zielhaushalte 15 → 1, übrige 32 → 2); Vorrat 0 am Sonntagmorgen 8 → 1; Pendler mit Vorrat 0 um 18:00 (P5) 10 → 0.
  - `mini_7_tage` (Gate) 36/36 grün; `mini` 14 Tage 29 → 27 grün, alle roten Seeds nur Hygiene (#87; 6 → 9 Seeds).
  - **28 Tage** (`mini`, Seeds 1–36, Messszenario) [Review 2, `m105/diag/r2_long`, `tools/r2_long.py`]: Basis Vorrat-0-Tage 18 (Tag 1–14) und 17 (Tag 15–28), Hunger < 5 über 240 min 2 + 4, Energie < 10 über 120 min 2 + 6 Meldungen. Fix + 160: 1 Vorrat-0-Tag, keine Meldung, Ausverkauf 0. Fix ohne 160 nur auf Seed 34 und 7 verlängert: Seed 34 hat Vorrat 0 an Tag 14–15 und Hunger < 10 über 120 min an Tag 16.
  - **Verschiebung auf den Bestand:** Ausverkauf `groceries` samstags 4 100 → 5 710 min, höchstens 55 → 75 min an einem Tag, 8 von 198 Kiosk-Samstagen über 55 min. Werktags gab es weder vorher noch nachher Ausverkauf. Mehr Haushalte schaffen den Einkauf am Vormittag und leeren die Auslage früher. Die Haushalte trifft das kaum, weil E10 den Rest des Tages offen hält. Die Ausverkaufsgrenze aus 4.6 reißt aber schon hier, vor 1A (E13).
  - Kleine Abweichungen in „nicht schlechter“-Zeilen, im Rauschen, aber ohne Toleranz rot: Schlaf `mini_7_tage` 14,757 → 14,754 h; Hunger-Minimum Mittel 18,1 → 17,9; `ohne_geld` Hunger-Minimum 13,1/14,7 → 10,0/12,0; Verkäufer-Schichten < 95 % in `mini` 14 Tage 164 → 177, in `mini_7_tage` 77 → 71 (E20).
- **Grenzen [Diagnose]:**
  - Die Summen über alle Haushalte (verfallen gesamt 640 → 545, erledigt) schwanken zwischen Varianten um etwa ±40. Nur die Samstagszahlen sind Signal.
  - Alle Zahlen sind ohne 1A gemessen. Mit 1A kauft jeder Zielhaushalt samstags etwa 12 statt 2–3 (2.5). Das ist [Rechnung] und erst nach Commit 4 messbar; die Messung prüft, ob der Samstag dann noch hält.

**E13: Kiosk-Bestand am Samstag (geändert in Review 2).**

- **Befund [Review 2]:** Der Fix (E10 + E11) reißt die Ausverkaufsgrenze aus 4.6 schon ohne 1A (oben). 1A bringt samstags rund 20 Portionen je Viertel dazu (2.5) [Rechnung].
- **Gemessen, E-Ra + E-K + E-S (Zielbestand `groceries` 160), ohne 1A** [Review 2, `r2_v_keep_rewake5a_s160`, `r2_json_kr_s160`]:
  - Ausverkauf samstags 5 710 → 0 min;
  - verpasste Samstagsfristen 100 → 15 von 2 290 (0,7 %); verfallene Samstagsaufgaben 8 → 4, alle spontan am Nachmittag im Tagschlaf (E18);
  - Folgekäufe samstags 230 → 8: Der erste Gang bekommt fast immer die volle Menge. Damit hängt α (E3a) kaum noch an offenen Folgekäufen;
  - Vorrat-0-Tage: Zielhaushalte 2, übrige 0;
  - verfallen gesamt 545 → 585, erledigt 4 821 → 4 573 (weniger Folgekäufe). Beides liegt im Rauschen von ±40 bzw. erklärt sich;
  - Einkaufskosten des Kiosks (`purchase_cost`): samstags +2,4 %, über alle Tage +0,5 % gegen E-Ra + E-K. Den Erlös aus Haushaltskäufen zeigt der Report nicht (`walk_in_revenue` ist in allen Varianten gleich). Eine Aussage zum Gewinn ist deshalb nicht möglich; der Test `walk_in_covers_wages_and_goods` entscheidet.
- **Optionen:** (a) wie Fassung 3, bedingt nach 1A (Commit 4a); (b′) Zielbestand 160 als eigener Content-Commit 3a direkt nach E11, vor 1A, mit Messpunkt M1 danach; (c) 4 statt 2 Auslagen; (d) Reservierung erst kurz vor der Ankunft (Code, nicht gemessen).
- **Empfehlung (b′).** Unter (a) würde der Auslöser schon an M1 feuern, und 1A würde gegen einen Kiosk gemessen, der samstags ausverkauft ist. (d) trifft die Ursache genauer: Eine Auslage ist je Einkauf 10–15 min reserviert, das Nehmen dauert unter einer Minute (1.10). (d) greift aber in Reservierung und Aktionswahl aller Bewohner ein (#48, #65) und ist ein eigenes Issue.
- Der Kommentar in `content/businesses.ron:30–34` wird mit Verweis auf diese Messung angepasst. Getestet wird mit `walk_in_covers_wages_and_goods` und einer Samstagszeile in 4.6.

---

## 3. Teil 2: Ausweg aus der Falle

**Stand Review 2:** Nach dem Samstagsfix (E10, E11) trat die Falle in keinem der 45 Läufe mehr auf (2.7). 2A ist deshalb nach E19 bedingt und wird erst an M2 (nach 1A) entschieden. Der Entwurf unten gilt unverändert, falls 2A gebaut wird.

### 3.1 Rechnung: Was leisten Schlaf und Imbiss?

Abbau aus `content/needs.ron`: Hunger 6/h wach, im Schlaf netto 2/h, in der Pendelschicht 0. Energie 4/h wach, im Schlaf +8/h, in der Schicht −7/h.

Annahmen für alle Zeilen: Vorrat 0, Ankunft zu Hause 17:00 mit Energie 34, letzter Einlass Kiosk 17:45, Schlafdauer 7,5 h, Wecker 06:55, Frühstück ab 07:00.

| Fall | Ablauf | Hunger < 5 | Energie |
| --- | --- | --- | --- |
| (a) heute, Hunger 25 bei Ankunft, schläft sofort (A3) | Weckreiz bei 15 um 22:00; danach kein Schlaf und kein Essen; unter 5 ab 23:40 | **7,3 h** bis 07:00 | 74 um 22:00, 38 am Morgen; am nächsten Abend nach der Schicht etwa 0 |
| (b) 2A allein, sonst wie (a) | schläft um 22:00 hungrig weiter (15 → −2/h), unter 5 ab 03:00 | **4 h**, Grenzfall; rot, sobald das Frühstück später kommt | erholt sich |
| (c) Imbiss nach der Schicht (Ziel von 2F): 17:10 (25 + 35 = 60), Schlaf ab 17:40 | kein Weckreiz (60 − 15 = 45 reicht 22 h); wach um 01:10 mit 45, schläft wieder bis 06:55 → 34 | 0 | erholt sich |
| (d) Ankunft mit Hunger 40, schläft sofort | bis 00:30 (→ 25), dann Weckreiz um 05:30 (→ 15), um 07:00 bei 6 | 0, knapp | erholt sich |
| (e) Aufbruch ohne Frühstück mit Hunger < 5 | Schicht hält ihn 8,5 h dort | **≥ 8,5 h in der Schicht** | – |

[Rechnung; Zeiten gerundet, ohne Frühstückswurf.]

- **Was die Sonde dazu zeigt (P7) [Sonde]:**
  - Fall (a) kam mit Vorrat 0 **nicht** vor: Alle 6 Schlafbeginne nach der Schicht mit Vorrat 0 lagen bei Hunger ≥ 39, also Fall (d) oder höher (1.8).
  - Die echten Fallen-Abende begannen schon mit Hunger unter 15 (Fall b/e). Dort wurde der Schlaf nicht angeboten, und der Imbiss verlor den Wurf meist gegen `tv.watch`.
- **Folge:**
  - 2A behebt die Energie, aber nicht die Hungerzeile (Zeile b, Grenzfall).
  - Eine Mahlzeit nach der Schicht hält die Zeile (Zeile c). In den Messläufen ist dafür Vorrat nötig (Teil 1); der Hebel 2F auf den Schlaf hätte keinen Fall getroffen (3.2, E14).
  - Zeile (d) zeigt: Auch ohne Falle in der Nacht kommt der Pendler knapp an den Morgen. Fehlt dann das Frühstück, folgt Zeile (e). Dort hilft keine Regel der Nacht, nur Frühstück (P6, Folge-Issue E17) oder Kochen am Morgen (Vorrat, Teil 1).
- Teil 2 ist ein **Sicherheitsnetz** (2A).
- CriticalNeeds (unter 10 über 120 min) wäre in (a), (b) und (e) ebenfalls rot.

### 3.2 Optionen

Drei Optionen mit voller Wirkung (2A, 2B, 2C), 2F (gestrichen nach P7), danach zwei verworfene (2D, 2E). Matrix in 3.3.

**2A: Weckreiz nur, wenn es einen Ausweg gibt.**

- **„Schon darunter“ bei Ankunft (A4):** In `score_agent` gilt ein Bedürfnis als schon darunter, wenn sein Wert **bei Ankunft am Bett** ≤ Schwelle ist: `needs_at(Needs, now + route_ticks, Raten wach)`. Das ist dieselbe Funktion, die `clamp_end` beim Start nutzt (`objects.rs:1083–1086`). Kommt der Agent nach `now + route_ticks` an, stimmen beide Werte überein.
- **`score_agent`:** Liegt Hunger so schon ≤ Schwelle, wird die Interaktion zurückgestellt. Nach allen Kandidaten (auch `score_defined_tasks`) wird sie doch bewertet, wenn es **keinen** Ausweg gibt.
- **Ausweg** (E5 b: nur Hunger) heißt, eines davon gilt:
  1. ein Eintrag in `out` mit Hauptbedürfnis Hunger (`primary_terms`, `ai.rs:2484–2495`), Gewinn > 0 und `total > 0`;
  2. **oder** eine Hunger-Quelle, die nur gerade belegt oder reserviert ist und deshalb vor `out` herausfiel (`ai.rs:1611–1627`). Sie wird im ersten Durchgang als „blockiert“ vermerkt. Maßgeblich ist das Hauptbedürfnis der Werbung **oder** der Interaktions-Tag `eat` (B2: `food.eat` wirbt mit `{}`, bei `SlotOccupied` bleibt die Werbung leer, `ai.rs:1599`);
  3. **oder nutzbares Essen zu Hause** (rein, aus gehashtem Zustand; B1, B2):
     - `pantry_stock > 0` und in der Wohnung ein heiler Kühlschrank mit `pantry.take` und ein heiler Herd mit `stove.cook`;
     - oder eine getragene Zutat und ein heiler Herd;
     - oder eigene Ware mit Tag `food`, getragen oder in einem Objekt der Wohnung eingelagert, und ein heiles Objekt mit `food.eat`.
- **Grund für die drei Glieder:** Ohne sie schliefe ein Agent mit vollem Vorrat ein, nur weil Herd oder Kühlschrank gerade belegt sind. Danach weckte ihn der Hunger die ganze Nacht nicht mehr. Glied 3 deckt die Wohnung jetzt vollständig; Glied 2 bleibt für Quellen außerhalb.
- **Kaputter Herd mit vollem Vorrat:** Glied 3 gilt dann nicht, 2A lässt den Agenten hungrig schlafen. Das Füttern ist Sache von #54 (Risiko 8).
- **Grenzfall `selection_pool`** (`ai.rs:2695–2705`):
  - Ein Essens-Kandidat mit `total > 0`, aber unter `MIN_SHARE_OF_BEST` des Besten, steht in `out`, wird aber nie gewählt. Er gilt trotzdem als Ausweg, sonst hinge die Regel am Wurf.
  - Bei Hunger ≤ 15 (Dringlichkeit um 0,9) liegt Essen praktisch immer vorn [Rechnung aus `needs.ron`]. Die Sonde zählt den Fall (4.5 d).
- **Weckzeit und `too_short`** rechnen dann ohne das ausgenommene Bedürfnis.
- **`clamp_end` und `rewake_after_rate_change`:** Hunger, der beim Start bzw. bei der Ratenänderung **schon ≤ Schwelle** liegt, zählt für den Weckreiz nicht, **aber nur ohne nutzbares Essen zu Hause** (Glied 3, dieselbe reine Funktion). Sonst bleibt es beim einen Tick wie heute.
  - Das braucht keinen Zustand.
  - **Wohin eine Abweichung fällt:** Weicht die Ankunft von `now + route_ticks` ab (Warten, längerer Weg) und liegt der Hunger erst beim Start darunter, gilt:
    - mit Essen zu Hause: ein Tick wie heute, der Agent entscheidet neu und isst (sichere Seite);
    - ohne Essen zu Hause: Er schläft ohne Hunger-Weckreiz bis Wecker, Schlafenszeit-Ende oder gezogenem Ende. Das ist genau der Fall, für den 2A gedacht ist. Ein offener Imbiss, den die Entscheidung noch nicht als Ausweg sah, wird dann verschlafen. Selten; der Merker (3.4) zählt es.
  - Fassung 1 behauptete „Ein Ein-Tick-Schlaf kann nicht entstehen“ und „nur, wenn die Entscheidung den Hunger ausgenommen hat“. Beides stimmte nicht (1.6, Lücke zwischen 1 und 3).
  - **Verworfen: gehashtes Feld** an `ActiveInteraction` („Hunger-Weckreiz ausgenommen“). Es wäre genauer, braucht aber neuen Zustand und den Weg von der Entscheidung über `CurrentTask` bis zum Start. Rückfall, falls der Merker viele Abweichungen zeigt.
- **Knapp über der Schwelle bei Ankunft** (z. B. 16) gilt die heutige Regel (`too_short`, Strafe). Nach etwa 10 Minuten wach liegt der Hunger darunter, dann greift 2A.
- **`estimate_step`** (Tasks mit Schlafschritt) behält die strenge Regel. Im Content gibt es keinen solchen Task [Code].
- **Durst und Blase** bleiben bei der heutigen Regel (E5 b).
  - Grund: Die Toilette ist oft nur kurz belegt, z. B. in `b_flat_3`, zwei Bewohner, eine Toilette, `mini.ron:533`.
  - Ein „blockiert“-Vermerk deckt das zwar ab. Ein Fehler hätte dort aber eine ganze Nacht ohne Blasen-Weckreiz zur Folge. Der Nutzen kommt erst mit #54.
- **Wirkung:**
  - **Spielgefühl:** „Geht hungrig ins Bett.“ Plausibel. Wer zu Hause Essen hat, wird weiter geweckt und isst (Gegenprobe im Test).
  - **Determinismus:** `out`, die Vermerke und Glied 3 sind reine Funktionen des gehashten Zustands, die Reihenfolge ist stabil (`sort_candidates`). Kein Zufall, keine `HashMap`. Ereignissprung und voller Lauf durchlaufen dieselbe Bewertung; `ends_at` wird beim Start festgelegt wie bisher.
  - **Hash:** kein neuer Zustand. Abweichungen nur in Läufen, in denen der Fall eintritt (Merker).
  - **Snapshots:** unverändert erwartet [Annahme: Die drei Bewohner kommen nie ohne Essen unter Hunger 15].
  - **Laufzeit:** Ein zweiter Durchgang läuft nur bei zurückgestellten Interaktionen; der Vermerk „blockiert“ ist ein `BTreeSet<&str>` je Entscheidung. Glied 3 wird nur dann ausgewertet. Vernachlässigbar.

**2F: Erst essen, dann schlafen (Fassung 2; gestrichen nach P7, E14).**

- **Regel aus Fassung 2** (vollständig in `design.v2.md`, 3.2): `bed.sleep` bekommt `PLAN_PENALTY_HARD`, wenn (1) kein nutzbares Essen zu Hause ist, (2) der Hunger-Weckreiz in den Schlaf fällt und (3) jetzt eine Essensgelegenheit offen ist, beim Weckreiz aber keine mehr.
- **Peters Bedingung (E4):** „2F entfällt, wenn P7 die Kette widerlegt“.
- **P7 [Sonde]:**
  - Schlafbeginne der Pendler aus `b_flat_3`/`b_flat_6` zwischen 16:00 und 17:45: rund 2 600. Davon mit Hunger-Weckreiz nach 17:45: 4, alle mit Vorrat > 0. Bedingung (1) und (2) zusammen: **0**.
  - Feierabende mit Vorrat 0: 17. Schlaf zuerst in 6, alle mit Hunger ≥ 39; Bedingung (2) traf bei keinem zu.
  - Der Imbiss wird heute nicht „meist gewählt“ (1 von 17). Die Kette reißt aber an anderer Stelle: Schlaf über den Einlass mit späterem Hunger-Weckreiz gibt es nicht, weil der Pendler mit Vorrat 0 entweder noch satt vom Frühstück ist (Hunger ≥ 39) oder schon in der Falle (Hunger < 15).
- **Folge:** 2F entfällt nach Peters Regel. Der Code-Teil, die Tests 4.2/12 (alt), der Merker „Schlaf mit 2F-Strafe“ und Commit 4 (alt) fallen weg.
- **Was bleibt offen (E14):**
  - Mit 1A ändert sich die Lage: Ohne Werktagskäufe kommt der Pendler nach einem ausgefallenen Samstag erst nach Tagen mit leerem Vorrat nach Hause. Ob dann Fall (a) auftritt, misst Commit 5 (4.6, Zähler „Schlafbeginn mit Vorrat 0 und Hunger-Weckreiz nach dem letzten Einlass“ in der Sonde).
  - **Rückfall:** Kommt der Fall nach 1A auf mindestens 2 Seeds vor, oder verliert der Notkauf (1B) oft gegen den Schlaf, kommt 2F in der Form aus Fassung 2 zurück, gemessen mit 1B.
  - **Nicht übernommen:** eine Regel gegen `tv.watch` in der Falle. Dort stand der Imbiss im Pool und verlor den Wurf. Das ist eine Frage der Gewichtung im Wurf (#65), nicht des Weckreizes; nicht gemessen. Notiert für ein Folge-Issue (E18).

**2B: Weckreiz nur, wenn Essen erreichbar ist (reines Prädikat ohne Kandidatenliste).**

- `food_reachable(view, world)` = Vorrat > 0, getragene Ware mit `food` oder `ingredient`, oder ein Essensort mit Kundenfenster bei Ankunft.
- Das Prädikat ist an allen vier Stellen gleich auswertbar, auch in `clamp_end`.
- **Wirkung:**
  - **Spielgefühl:** wie 2A, solange das Prädikat stimmt. Es kann aber „erreichbar“ sagen, wo kein Kandidat entsteht: kein Geld, Laden ausverkauft, `StaffOnDuty` falsch, Planstrafe. Dann bleibt die Falle.
  - **Determinismus:** rein, gleich überall.
  - **Hash:** kein neuer Zustand.
  - **Snapshots:** unverändert erwartet.
  - **Laufzeit:** die Kundenfenster aller Essensorte je Prüfung, gering.
  - In `rewake_after_rate_change` kann das Prädikat später anders ausfallen (Bäckerei öffnet), aber nur bei einer Ratenänderung, also ungleichmäßig.

**2C: Schlaf mit Malus (aus dem Issue).**

- `bed.sleep` wird auch unter der Schwelle angeboten, mit einer Strafe nach dem Defizit. `clamp_end` braucht dieselbe Lockerung wie 2A.
- **Wirkung:**
  - **Spielgefühl:** „zu müde zum Kochen“. Der Wurf wählt manchmal Schlaf statt Essen, obwohl Essen da ist. Mehr Hunger-Episoden statt weniger.
  - **Determinismus:** unkritisch.
  - **Hash:** kein neuer Zustand, aber Abweichungen in allen Läufen, in denen jemand mit Hunger unter 15 und Essen in Reichweite ist.
  - **Snapshots:** wahrscheinlich geändert, Neutralität nicht prüfbar.
  - **Laufzeit:** gleich.

**Verworfen:**

- **2D Notessen als Plan** (Weckzeit zur nächsten Essensgelegenheit, Kiosk am nächsten Morgen, Tafel):
  - Der Kiosk öffnet 08:00, das ist der Schichtbeginn des Pendlers [Code].
  - Die Tafel ist nicht berechtigt und hat Di/Do/Sa 10–14 offen [Code].
  - Die Bäckerei um 07:00 ist schon heute Kandidat in der Morgenroutine (`bakery.breakfast` mit `eat`; Morgenblock mit `eat`, `day_plan.rs:446`).
  - Der Wecker vor der Schicht liegt für den Pendler ohnehin etwa bei 07:00 (Schicht − Weg − 65 min, `objects.rs:733`).
  - Kein Gewinn, dafür eine Abhängigkeit von Kundenfenstern künftiger Tage im Schlaf.
- **2E Notration oder Mitnahme** (z. B. `kiosk.snack_to_go` mit `pantry.store`, Brot als Notvorrat):
  - Sie braucht dasselbe Fenster nach der Schicht wie 1B, und dort sind Imbiss und Einkauf schon da.
  - Eine neue Ware im Kühlschrank verschiebt `verbrauch_quelle`.
  - Höchstens ein Rückfall, wenn Imbiss und Notkauf in der Messung zu selten greifen.

### 3.3 Matrix, E4 und E5

| | 2A Ausweg über Kandidaten | 2F erst essen, dann schlafen (gestrichen) | 2B Prädikat | 2C Malus |
| --- | --- | --- | --- | --- |
| Spielgefühl | hungrig ins Bett, nur ohne Essen | isst nach der Schicht, dann Schlaf | wie 2A, mit Lücken bei Geld, Ausverkauf und Personal | schläft auch mit Essen |
| Determinismus | rein, stabil sortiert | rein | rein | rein |
| Hash | kein neuer Zustand | kein neuer Zustand | kein neuer Zustand | kein neuer Zustand |
| Snapshots | unverändert erwartet | unverändert erwartet | unverändert erwartet | wahrscheinlich geändert |
| Laufzeit | zweiter Durchgang nur in der Falle | nur ohne Essen zu Hause | gering | gleich |
| Abnahme Energie | ja | mittelbar (keine Falle) | meist | ja |
| Abnahme Hunger < 5 | nein, Grenzfall (3.1 b) | abends ja (3.1 c) [Rechnung], aber in 45 Läufen kein Anwendungsfall (P7) | nein | nein, eher schlechter |

- **E4: Ausweg-Regel.**
  - **E4a: 2A**, Empfehlung: neutral außerhalb der Falle, kein neuer Zustand, und das Angebot hängt an der echten Kandidatenliste. „Schon darunter“ gilt bei Ankunft; Glied 3 prüft heile Objekte.
  - **E4b: 2F**, Fassung 2 empfahl ja, Peter entschied „2A + 2F, 2F entfällt, wenn P7 die Kette widerlegt“. **P7 widerlegt das Glied, auf das 2F zielt** (3.2). 2F entfällt; Bestätigung und Folgen für 1B unter E14.
- **E5: Geltungsbereich.**
  - **(b) nur Hunger:** Empfehlung für #105.
  - (a) alle Bedürfnisse aus `wake_below`: erst mit #54 (kaputter Hahn oder kaputte Toilette), dann mit eigenem Test für die belegte Toilette. In #54 eintragen.

### 3.4 Entwurf (Code)

- **`crates/city_sim/src/objects.rs`:**
  - `need_wake_time` (735–763) wird zu `need_wake_time_with(…, skip_already_below: bool)`.
  - `need_wake_time` behält die heutige Bedeutung (`false`) für `estimate_step`.
  - Neue reine Funktion `home_food_usable(world, agent) -> bool` (Glied 3), gemeinsam für `score_agent`, `clamp_end` und `rewake_after_rate_change`.
  - `clamp_end` (1079–1087) und `rewake_after_rate_change` (801) rufen mit `skip_already_below = !home_food_usable(…)`. Kommentar mit Verweis auf Notiz 0016 und den Nachtrag.
  - `skip_already_below` gilt nach E5 b nur für `hunger`. Die Liste der ausnehmbaren Bedürfnisse ist eine Konstante neben `need_wake_time`, kein Content-Feld. Mit #54 lässt sie sich auf Durst und Blase erweitern.
- **`crates/city_sim/src/ai.rs`, `score_agent`:**
  - An `ai.rs:1535–1548`: Werte bei Ankunft (`needs_at` mit `now + route_ticks`). Liegt Hunger dort ≤ Schwelle, wird zurückgestellt statt `continue`.
  - Im ersten Durchgang kommt ein Vermerk „blockiert“ dazu: Fällt ein Objekt an `ai.rs:1611–1627` wegen Belegung oder Reservierung heraus, merkt `score_agent` die Hauptbedürfnisse seiner Werbung vor, bei Tag `eat` immer Hunger.
  - Vertrags- und Bewertungsprüfung laufen schon im ersten Durchgang; zurückgehalten wird das Ergebnis (`CandidateScore` mit `alarm` ohne den ausgenommenen Hunger). Der zweite Durchgang entscheidet nur noch über das Aufnehmen: nach `score_defined_tasks` (1686), vor `sort_candidates`, ohne Ausweg aus 3.2. So entsteht kein Codepfad doppelt.
- **`estimate_step`** (`ai.rs:2164–2177`): unverändert, Kommentar warum.
- **Merker (verpflichtend, B3):** ein Zähler je Fall in einer Debug-Ressource neben `DecisionLog`, **nicht im Hash und nicht im Speicherstand** (CLAUDE.md, Debug-Daten):
  - „Schlaf trotz Hunger-Weckreiz aufgenommen (kein Ausweg)“ (2A, zweiter Durchgang);
  - „bei Ankunft darunter, jetzt darüber“ (2A, Ankunftswert): Heute wird der Schlaf in diesem Fall mit `too_short`-Strafe angeboten, mit 2A wird er zurückgestellt und bei Ausweg verworfen. Ohne diesen Zähler wären Seeds mit allen übrigen Zählern 0 nicht sicher byte-gleich;
  - „Hunger beim Start ausgenommen“ (`clamp_end`, `rewake_after_rate_change`).
  - Der Merker „Schlaf mit 2F-Strafe“ aus Fassung 2 entfällt mit 2F.
- **Wie die Zähler aus `clamp_end` kommen:** `clamp_end` nimmt `&World`. Es gibt zusätzlich zurück, ob es den Hunger ausgenommen hat (`(SimTime, bool)`); der Aufrufer mit `&mut World` zählt. `rewake_after_rate_change` hat `&mut World` und zählt selbst.

  Die Sonde und der Neutralitätsnachweis lesen diese Zähler (4.5, 4.6).

---

## 4. Testplan

### 4.1 Einheitstests Haushalt (`crates/city_sim/src/household/tests.rs`)

**Testrolle:**

- **Zuerst prüfen:** Wer besetzt im Testviertel den Kiosk? `KIOSK_UNIT` (`crates/city_sim/src/test_support.rs:93–118`) hat keine eigene Belegung. `staff_on_duty` (`ai.rs:1349–1371`) verlangt Personal im harten Arbeitsblock.
  - Wenn der Kiosk samstags kein Personal hat, prüfen die Haushaltstests dort nur `distribute` (Ziel, Zuständige), nicht den Kauf.
  - Den Kauf am Samstag prüft der Szenario-Test im Mini-Viertel (4.3); dort steht die Verkäuferin von `b_flat_6` selbst hinter der Theke.

- Das Testviertel hat keine Außenwelt (Kommentar `household/tests.rs:273–275`).
- Für Fenster nur am Samstag braucht es deshalb eine Rolle mit Schicht Mo–Fr über die Kioskzeit. Sie wird in die Test-Registry eingefügt (wie `household_registry`, `crates/city_sim/src/test_support.rs:479–567`):
  - `weekday_worker` mit Mo–Fr 07:30–18:30 und Arbeitsort Kiosk; oder
  - `shopkeeper` mit Schichttagen nur Mo–Fr.

**Tests:**

1. **`weekday_without_window_creates_no_chore`** (1A):
   - Haushalt aus zwei Wochentags-Arbeitern, Vorrat 0, Montag 04:00.
   - Danach `current == None`, keine Zähler, auch nach dem 5-Minuten-Takt (Sperre in `open_on_demand`).
   - `record.cover == 5` (Montag bis Samstag, B5).
   - Rot-Probe ohne die Sperre in `open_on_demand`: Es entsteht eine `Spontaneous`-Aufgabe.
2. **`window_day_covers_until_next_window_day`** (1A):
   - Derselbe Haushalt am Samstag.
   - Erwartet: Deckung 7, Auslöser 3 · 2 · 2 + 1 · 2 · 5 = 22, Ziel 26 (E12), zuständig ein Mitglied.
   - Der Kauf selbst wird in 4.3 geprüft, nicht hier (Personal, siehe oben).
3. **`daily_window_household_keeps_cover_days`** (Neutralität):
   - Arbeitslose, Montag: Deckung 1, Ziel wie bisher. Samstag: Deckung 2.
   - Gleiche `Chore` wie vor der Änderung.
   - Mengenregel: Für `full_rate_days == cover` ist `trigger`/`target` für n = 1–4 und Deckung 1–7 gleich der heutigen Formel (Schleife im Test).
4. **`no_window_day_in_a_week_falls_back_to_open_chore`:**
   - Zwei Verkäufer (Mo–Sa, Kioskzeiten).
   - Erwartet: heutiges Verhalten (offen, `unreliable`, Ziel 16). Das Ziel prüft, dass der Rückfall den vollen Satz nimmt (mit verminderten Satz wäre es 12, 2.5).
   - `shift_workers_only_get_open_chore_and_expire` (`household/tests.rs:276–321`) bleibt so grün, mit angepasstem Kommentar.
5. **`window_day_preview_matches_plan`** (2.4):
   - Für heute+1 stimmt `days_to_window_day` mit der Verfügbarkeit aus dem nach 04:00 erzeugten `DayPlans::next` überein.
   - Mehrere Seeds, Pendler und Arbeitslose.
6. **`emergency_purchase_is_assigned_to_member_with_window`** (1B):
   - Wochentags-Arbeiter mit einem Fenster von 25 min, Vorrat unter der Notschwelle, Montag 04:05.
   - Erwartet: `Assigned` an dieses Mitglied, `from` = Fensterbeginn, Frist = letzte Startzeit (`deadline_minute`), Herkunft `Emergency`, `urgency == 1.0` vor und nach `from`, Ziel mit `record.cover`.
   - Kein Weckruf vor `from − 30` (`lead_wake`); `may_take` für das andere Mitglied falsch.
   - An der Frist: verfallen mit `NoOneAvailable` über `exclude_and_reassign` → `reassign`, Zähler `emergency_expired`.
   - Gegenprobe: Vorrat über der Notschwelle ergibt keine Aufgabe.
   - Gegenprobe: Fenster 15 min ergibt keine Aufgabe.
7. **`emergency_purchase_at_most_once_per_day`** (1B): Nach dem Verfall steht die Art in `tried`, kein zweiter Notkauf.
8. **`state_hash_covers_window_fields`:** `window_today` und `cover` gehen in den Hash, wie `state_hash_covers_chore_fields_and_pantry` (`household/tests.rs:372`).
9. **`event_jump_equals_full_run_over_a_week_without_window`:** Mo–Sa mit Samstagseinkauf und Notkauf; Ereignissprung gleich vollem Lauf, wie `event_jump_equals_full_run_over_deadline_and_payday` (`household/tests.rs:1135`).
10. **`start_pantry_covers_until_first_window_day`** (E3d s1): Haushalt ohne Werktagsfenster, Start Montag, bekommt 18 (n = 2, Deckung 5, `cover_days` 1); Haushalt mit täglichem Fenster weiter 6 je Mitglied.
11. **`missed_deadline_opens_chore_for_excluded_member`** (E10):
    - Einpersonenhaushalt (Arbeitslose), Aufgabe `Assigned`, die Frist verstreicht.
    - Erwartet: `Open` bis zur letzten Startzeit, nicht verfallen; `may_take` für die bisherige Zuständige wahr; `wake_for` weckt sie, wenn sie untätig ist; Zähler `opened` + 1.
    - Rot-Probe mit der alten Regel (`someone_left`): verfallen mit `NoOneAvailable`.
12. **`missed_deadline_still_reassigns_first`** (E10, Neutralität): Zwei Mitglieder, das zweite hat ein Fenster ≥ 30 min. Erwartet wie heute: `Assigned` an das zweite; die erste darf nicht (`may_take` falsch, weil `Assigned`).
13. **`saturday_chore_stays_open_for_commuter_beside_working_shopkeeper`** (E10): Haushalt aus Wochentags-Arbeiter und einer Rolle mit Samstagsschicht (Testrolle wie oben). Nach der verpassten Frist ist die Aufgabe `Open`, und der Wochentags-Arbeiter darf sie nehmen.
14. **`event_jump_equals_full_run_over_missed_deadline`** (E10, E11): Samstag mit verpasster Frist, Wiedereröffnung und Kauf; Ereignissprung gleich vollem Lauf.

### 4.2 Einheitstests Weckreiz und Wiedervorlage (`crates/city_sim/src/ai/tests.rs`, `objects.rs` Tests)

1. **`hungry_without_food_is_offered_sleep`:**
   - Agent nachts, Hunger 10, Vorrat 0, keine Ware, Bett frei.
   - `bed.sleep` steht unter den Kandidaten.
   - Beim Start ist `ends_at` = Wecker bzw. Schlafenszeit-Ende bzw. gezogenes Ende, nicht `now + 1`.
2. **`hungry_with_food_is_not_offered_sleep`** (Gegenprobe):
   - Wie 1, aber Vorrat 1. `food.cook` ist Kandidat, `bed.sleep` nicht.
   - Rot-Probe: ohne den Abgleich gegen `out` und ohne Glied 3 wird `bed.sleep` angeboten.
3. **`thirst_and_bladder_keep_waking`:** Durst 10 bzw. Blase 10, Hahn bzw. Toilette **belegt**: kein Schlaf, die heutige Regel gilt weiter (E5 b).
4. **`hungry_with_busy_stove_does_not_sleep`:** Hunger 10, Vorrat 3, Herd belegt: kein Schlaf (Glied 3). Rot-Probe ohne Glied 3: Schlaf wird angeboten.
5. **`stored_bread_with_busy_fridge_does_not_sleep`** (B2): Hunger 10, Vorrat 0, Brot im Kühlschrank, Kühlschrank belegt: kein Schlaf. Rot-Probe ohne die Ware mit Tag `food` in Glied 3 und ohne Tag `eat` im Vermerk: Schlaf wird angeboten.
6. **`broken_stove_with_pantry_is_no_way_out`** (B1): Hunger 10, Vorrat 10, Herd kaputt, kein Brot: Schlaf wird angeboten, `ends_at` ohne Hunger-Weckreiz.
7. **`need_crossing_during_sleep_still_wakes`:** Hunger 30 beim Einschlafen, Weckreiz bei 15 wie bisher (Notiz 0016). Schützt die Regel „schon darunter“.
8. **`hunger_below_on_arrival_counts_as_below`** (A4): Hunger 15,2, Weg 3 min (bei Ankunft 14,9, nicht genau auf der Schwelle), Vorrat > 0: `bed.sleep` ist kein Kandidat (Ausweg vorhanden). Mit Vorrat 0: Kandidat, und beim Start kein Ein-Tick-Ende. Rot-Probe mit der Prüfung bei `now` statt bei Ankunft: Mit Vorrat > 0 entsteht ein Schlaf, den `clamp_end` mit 2A nicht mehr kürzen dürfte.
9. **`clamp_end_keeps_one_tick_with_food_at_home`** (A4): Schlafstart mit Hunger 14,9 und Vorrat > 0 (ohne Entscheidung, direkt gestartet): `ends_at == now + 1` wie heute.
10. **`rate_change_keeps_ignoring_need_already_below`:**
    - Schlaf mit Hunger 10 und Vorrat 0 begonnen, dann `rewake_after_rate_change`.
    - `ends_at` ändert sich nicht auf `now + 1`.
11. **`just_above_threshold_keeps_penalty`:** Hunger 16 bei Ankunft ohne Essen, `too_short`-Strafe wie bisher; Hunger 14 ohne Essen ergibt Kandidat ohne Strafe.
12. **`idle_assigned_member_rechecks_within_cap`** (E11):
    - Agent mit zugewiesener Einkaufsaufgabe nach `from − 30`, beide Auslagen reserviert, sonst kein Kandidat.
    - Erwartet: Untätig, nächste Entscheidung höchstens `assigned_idle_recheck_minutes` (5) später. Der Zustand des `AgentRng` danach ist gleich wie ohne Deckel (der Zug bleibt).
    - Gegenproben, Wartezeit ungedeckelt: Aufgabe `Open` (E11 a, nicht b); Aufgabe zugewiesen, aber vor `from − 30`; keine Aufgabe.
    - Rot-Probe ohne den Deckel: Wartezeit 10–60 min.
    - Wertprüfung: Der ausgelieferte Wert aus `balance.ron` liegt unter `IDLE_MINUTES.0` (city_sim kennt beide; `findings` in city_content prüft nur > 0 und ≤ 60).
13. **`hungry_sleeper_fast_path_matches_full_run`:** Ereignissprung gleich vollem Lauf über eine Nacht mit diesem Schlaf (wie `ai_with_fast_path_matches_full_run`, `ai/tests.rs:356`).
14. **`trap_counters_stay_out_of_state_hash`:** Die Merker-Zähler (3.4) ändern `state_hash` nicht.
15. **`reopened_chore_after_abort_respects_abort_penalty`** (E10, Risiko Abbruch-Schleife): Die Zuständige bricht den Einkauf ab, die Aufgabe wird offen. Erwartet: `household.groceries` trägt für sie 2 Spielstunden `ABORT_PENALTY` und wird nicht gewählt; danach wieder Kandidat.

### 4.3 Szenario-Tests im Mini-Viertel

Mini-Viertel mit echtem Content (`mini_world()`, `household/tests.rs:1367`), Bewohner über `resident("b_flat_6", 0/1)` (`household/tests.rs:1869`), **Seeds 1–3** (B4: Wurfergebnisse nicht auf einem Seed prüfen), alle 10 Minuten gemessen wie `assert_nobody_stays_critical` (`population/tests.rs:969–1010`). Je Test die Variante `b_flat_3` (zwei Pendler) mit denselben Erwartungen.

**(A) `working_household_week_with_saturday_shop`** (Teil 1; neu in Fassung 3):

- **Aufbau:** Startvorrat nach s1 (kein Override), Start Montag 00:00, Lauf bis Sonntag 20:00.
- **Erwartungen:**
  - A-1: Vorrat > 0 am Ende jedes Tages bis zum ersten Samstag (s1).
  - A-2: Samstag: auf jedem Seed mindestens ein erledigter Gang; der Vorrat direkt nach dem letzten Gang ist auf mindestens 2 von 3 Seeds ≥ Ziel − 6 (Zähler bzw. Haushaltsereignis, nicht der Vorrat um 18:00).
  - A-3: Höchstens 1 verfallene Einkaufsaufgabe Mo–Sa je Seed; keine werktags (1A).
  - A-4: Kein Mitglied mit Hunger unter 5 über 240 min, Energie unter 10 über 120 min.
  - A-5: Vorrat am Sonntagabend ≥ 10 (eine Woche Vorlauf, 2.5) [Rechnung; die Grenze legt die Messung in Commit 4 fest].
- **Rot-Proben:** ohne die Sperre in `open_on_demand`: A-3 rot (werktags Aufgaben); mit s0 statt s1: A-1 auf mindestens einem Seed knapp (berichten, nicht zusichern).

**(B) `hunger_trap_working_household`** (Teil 2 und 1B; nur, wenn 2A oder 1B gebaut wird, E19/E15):

- **Aufbau:** `b_flat_6` mit Vorrat 0 über `HouseholdOverride { pantry_per_member: Some(0) }` (`crates/city_content/src/scenario.rs:41–51`, `apply` Zeile 126), Start Montag 00:00, Lauf bis Samstag 20:00.
- **Mit 1A ohne 1B gibt es bis Samstag keinen Einkauf.** Der Test zeigt dann, was 2A allein leistet:
  - B-1: Der Pendler hat keine Energie unter 10 über 120 min (2A).
  - B-2: Hunger unter 5 über 240 min wird berichtet, nicht zugesichert. Ohne Vorrat und ohne 2F hält nur der Imbiss nach der Schicht den Hunger (3.1).
  - B-3: Samstag: auf jedem Seed mindestens ein erledigter Gang (Samstagsfix, 2.7).
  - B-4: Kein Schlafbeginn mit `ends_at == start + 1` ohne Essen zu Hause.
  - B-5 (nur mit 1B): Vorrat > 0 am Ende jedes Werktags ab Dienstag; Hunger unter 5 über 240 min außerhalb der Schicht dann zugesichert.
- **Rot-Proben** (je Regel ausgeschaltet, danach zurückgesetzt):
  - auf 7bdc389 erwartet rot: B-1 [Annahme, im Commit belegen];
  - ohne 2A: B-1 rot;
  - ohne 1B (wenn gebaut): B-5 rot.

**(C) `saturday_shop_survives_blocked_kiosk`** (E10, E11):

- **Aufbau:** Samstag, `b_flat_6` mit Vorrat unter dem Auslöser; die übrigen Haushalte wie im Viertel (der Andrang entsteht von selbst). Seeds 1–3.
- **Erwartungen:** Der Einkauf von `b_flat_6` wird auf jedem Seed erledigt, auch wenn die Frist des Pendlers verpasst wird.
- **Rot-Probe:** ohne E10 und E11 auf mindestens einem der Seeds verfallen. Findet sich auf Seeds 1–3 kein Ausfall in der Basis, werden Seeds aus den Diagnose-Läufen gewählt (z. B. `mini` Seed 7, Tag 6) und im Test vermerkt.

**Laufzeit im Debug:** ein Viertel, 6–7 Tage, 3 Seeds parallel wie `nobody_stays_critical_for_two_hours`. Unter etwa 30 s im Debug; sonst `#[cfg_attr(debug_assertions, ignore)]` und ein eigener Release-Schritt wie „Ohne Geld“ (O14 in 0027). Das ist eine Umsetzungsfrage, keine Frage an Peter.

### 4.4 Determinismus und Wächter

- `--check-determinism --days 3` (Release), dazu `--days 14` mit `last_300` Seed 1 und `mini` Seed 7. Das sind die Fälle aus dem Befund.
- Bestehende Tests: `ai_with_fast_path_matches_full_run`, `populated_world_fast_path_matches_full_run` (`population/tests.rs:425`) und die neuen Tests 4.1/9, 4.1/14 und 4.2/13.
- **Bestehende Wächter, die grün bleiben müssen (C2):**
  - `commuters_stay_fed` (`population/tests.rs:937`): mittlerer Hunger der Pendler ≥ 41,9 über acht Tage, Seeds 1–3;
  - `nobody_stays_critical_for_two_hours` (`population/tests.rs:969`): niemand länger als 120 min unter 10 bei Hunger, Durst, Energie, Blase, Seeds 1–12;
  - `alarm_starts_the_morning_routine` (`ai/tests.rs:965`): betroffen über 2A (Wecker als Obergrenze) und P6;
  - `staff_uses_no_customer_slot_outside_customer_hours` (#104): Rot-Probe wiederholen (Commit 3 und 5; E11 ändert die Zeitpunkte der Entscheidungen am Kiosk).
  - `walk_in_covers_wages_and_goods`: nur bei E13 (Zielbestand des Kiosks).

### 4.5 Sonde `probe_hunger_trap_105` (Commit 0, erledigt)

- **Stand:** in 9875a00, `#[ignore]`, nur Testcode, byte-gleich (Hash gleich dem Report in allen 45 Läufen). Zählungen (a)–(j) und P1–P7 wie in Fassung 2 beschrieben; Ergebnisse in 1.9.
- **Auswerter** (außerhalb des Repos, `m105/ana_probe.py`), für die Messungen ab Commit 2 zu ergänzen:
  - Samstags-Ausfallquote nach der Definition in 2.3 (je Haushalt und Samstag), dazu „zwei Samstage in Folge“;
  - verpasste Samstagsfristen und Samstagsverfall aller Haushalte (wie `diagnose.md`, `tools/summ.py`; die Sonde gibt die Stand-Wechsel mit `ausgeschlossen` schon aus);
  - Haushaltstage mit Vorrat 0 getrennt nach Zielhaushalten und übrigen;
  - verfallene Aufgaben je Haushaltswoche getrennt nach Zielhaushalten und übrigen (E16);
  - Schlafbeginne mit Vorrat 0 und Hunger-Weckreiz nach dem letzten Einlass (Rückfall 2F, E14);
  - **Fehler beheben:** (g) für `mini_7_tage` zählt 14 Tage `MEAL` und teilt durch eine Woche (1.4).
- **(k) Merker** und **(h) Notkäufe** kommen mit Commit 5 bzw. 6 dazu; dafür braucht die Sonde Zugriff auf die neuen Zähler (Testcode).

### 4.6 Abnahme-Messungen (aus #105 und #101)

Release, gemessen je Commit gegen den Vor-Commit und gegen 7bdc389.

**Messpunkte (neu in Review 2):** M0 = 9875a00 (Basis, 1.9). **M1** = nach dem Samstagsfix und dem Kiosk-Bestand (Commits 2, 3, 3a): volle Messung aller Zeilen dieser Tabelle; sie wird die Basis der relativen Grenzen für alles Weitere (E16). **M2** = nach 1A (Commit 4): Entscheidungspunkt für 2A (E19) und 1B (E15). An M1 und M2 zusätzlich `mini` 28 Tage, Seeds 1–36 (etwa 1 min). Unter 1A ist der Vorrat nach einem ausgefallenen Samstag erst nach rund 8 Tagen leer (2.2), also oft hinter dem 14-Tage-Horizont. Die Bedingungen für 2A (E19) und 1B (E15, Bedingungen 2, 3 und 5) gelten deshalb über beide Läufe. Gemessen wird mit dem gebauten Code, nicht mit den Wegwerf-Schaltern; die Zahlen aus Review 2 sind Erwartungswerte für M1.

| Lauf | Seeds | Erwartungen |
| --- | --- | --- |
| `mini_7_tage` | 1–36 | Gate: 7/7 auf allen Seeds (enthält `CriticalNeeds` unter 10 über 120 min, 2.1) |
| `mini` 14 Tage (`--days 14`) | 1–36 | Messung |
| `last_300` | 1–6 | Gate: 2/2, dazu Messung |
| `ohne_geld_14_tage` | 1–3 | Gate: 7/7, Release-Test `ohne_geld` |

**Kennzahlen und Grenzen:**

| Kennzahl | Grenze | Bezug |
| --- | --- | --- |
| Hunger < 5 über 240 min | 0 in allen Läufen (Zeile aus #105; Basis 4, alle bei Vorrat 0, 1.8); getrennt in der Schicht und außerhalb ausgewiesen. Ein Fall in der Schicht **bei Vorrat > 0** geht an das Folge-Issue P6 (E17), nicht an #105 | #105 |
| Energie < 10 über 120 min | 0 in allen Läufen | #105 (Schlaf), Gate |
| Haushaltstage Vorrat 0 | nach E16: **Zielhaushalte** höchstens 3 über alle 45 Läufe (Basis 15; erwartet an M1 1–2 [Review 2]); **übrige** ab M2 höchstens M1 + 2 (erwartet an M1 0–2; die Basis 32, `a_flat_4` 23 und `b_flat_2` 9, ist als Grenze zu locker, Review 2). Die Zeile aus #105 (`mini` 7 Tage ≤ 6, `last_300` S1 ≤ 3, S2–6 ≤ 10; `mini` 14 Tage ≤ 16, Stand c3 aus 0030) wird berichtet; die Basis liegt schon darüber (9/7/22/18, 1.9) | #105, E16 |
| Vorrat 0 am Sonntagmorgen | auf höchstens 2 Seeds (`mini_7_tage`, Basis 0/36, 0027:354) | #101 (C1) |
| Vorrat vor dem ersten Samstag | `b_flat_3`, `b_flat_6`: nie 0 (mit s1; sonst 1B) | B4 |
| verfallene Einkaufsaufgaben | nach E16: **Zielhaushalte** `b_flat_3`, `b_flat_6` ≤ 1 je Haushalt und Woche, **höchstens**, nicht im Mittel; Notkäufe zählen mit (E8). **Übrige Haushalte:** an M1 nicht über der Basis (Haushaltswochen mit > 1: 8 in 45 Läufen, `a_flat_4` 6, `c_flat_2` 1, `b_flat_2` 1; verfallene Einkaufsaufgaben 151 = 640 gesamt − 489 in den Zielhaushalten, 155 `b_flat_3` + 334 `b_flat_6`, alles aus `v_base` [Diagnose]). **Ab M2 relativ zu M1:** Haushaltswochen mit > 1 höchstens M1 + 2, verfallene höchstens M1 + 20 % (erwartet an M1: 2–3 Wochen, 85–87 verfallene [Diagnose, Review 2]). Gegen die Basis gemessen, verdeckte die Grenze 151 sonst einen Rückschritt durch 1A um bis zu 65 Aufgaben. Gezählt wird wie `tools/summ.py`: (Lauf, Tag, Haushalt) mit mindestens einem Verfall. Die Gesamtsumme taugt nicht als Grenze: 1A senkt sie über die Zielhaushalte so stark, dass sie Verschlechterungen anderswo verdeckt | #101, #105, E16 |
| Samstags-Ausfallquote der Zielhaushalte | ≤ 3 % nach der Definition in 2.3; kein Zielhaushalt an zwei Samstagen in Folge (Basis 12,6 % und 1) | 2.3, E15 |
| verpasste Samstagsfristen, alle Haushalte | an M1 ≤ 6 % der zugewiesenen Samstagsfenster (Basis 13,2 %; E-Ra + E-K ohne 1A 4,3 % [Diagnose]; mit 160 0,7 % [Review 2]); ab M2 höchstens M1 + 2 Prozentpunkte | 2.7 |
| verfallene Samstagsaufgaben, alle Haushalte | an M1 ≤ 15 über 45 Läufe (Basis 86; E-Ra + E-K ohne 1A 8 [Diagnose]; mit 160 4 [Review 2]); ab M2 höchstens M1 + 5 | 2.7 |
| Folgekauf am Samstag verfallen | **nur Zielhaushalte**: auf höchstens 2 Seeds (sonst E3a β oder α′). Die übrigen Haushalte werden berichtet. Mit E-Ra + E-K ohne 1A verfielen samstags schon 5 Folgekäufe (1 Zielhaushalt), alle im Tagschlaf (E18); die Zeile prüfte sonst den Tagschlaf statt α. Mit Zielbestand 160 gab es samstags nur noch 8 Folgekäufe, keiner verfiel [Review 2] | B4 |
| CriticalNeeds | keine zusätzlichen roten Seeds; Hygiene (#87) getrennt ausgewiesen | #105 |
| ShiftAttendance | kleinster Schichtanteil je Rolle nicht schlechter als c4; Schichten < 95 % je Rolle höchstens max(c4 · 1,1; c4 + 5) (E20; mit E-Ra + E-K Verkäufer `mini` 14 Tage 164 → 177, `mini_7_tage` 77 → 71; mit Fix + 160 `last_300` S2–6 Bäcker 1 → 3, Pendler 4 → 8) | #105, PR #104 |
| Schlafstunden je Bewohner und Tag | nicht unter c4 − 0,02 h (14,737; E20; mit E-Ra + E-K 14,754) | #105 |
| Hunger-Minimum je Rolle | nicht schlechter als c4 − 0,5 (`mini_7_tage` Mittel 18,1; E20; mit E-Ra + E-K 17,9); `ohne_geld` berichten (13,1/14,7 → 10,0/12,0 mit E-Ra + E-K, 3 Seeds) | #101 „keine Verschlechterung bei Hunger“ (C1), PR #104 |
| Hunger beim Aufbruch (P6) | berichten | A2 |
| Ausverkauf `groceries` | samstags höchstens 55 min an einem Tag (Basis: max 55 min an einem Tag). Ohne Kiosk-Commit 3a reißt das schon der Samstagsfix (75 min, 8 von 198 Kiosk-Samstagen über 55); mit 160 war es 0 [Review 2] | 0027, E13 |
| Schlafbeginn mit Vorrat 0 und Hunger-Weckreiz nach dem letzten Einlass | berichten; auf ≥ 2 Seeds → Rückfall 2F (E14) | P7, E14 |
| Laufzeit `last_300` | drei Läufe im Wechsel mit eigener Basis, gleich im Rauschen; Zahl der Entscheidungen berichten (E11 erzeugt mehr; mit E-Ra + E-K +0,8 % über 45 Läufe [Review 2]). Mehr als +5 % → E11 (c) prüfen [Annahme: Grenze] | PR #104, 2.7 |
| Neutralität 2A | Seeds, in denen alle Merker-Zähler (3.4) 0 sind: byte-gleich zum Vor-Commit | 3.2, B3 |

**Messweg für „Hunger < 5 über 4 h“** ohne Code-Änderung:

- Je eine Kopie der Szenarien in einem Arbeitsverzeichnis außerhalb des Repos.
- Dazu kommen `CriticalNeeds(needs: ["hunger"], below: 5.0, max_minutes: 240)` und `CriticalNeeds(needs: ["energy"], below: 10.0, max_minutes: 120)` (`crates/city_content/src/scenario.rs:76`). `last_300` hat heute gar keine CriticalNeeds (`scenarios/last_300.ron`).
- Zusätzlich die Sonde (4.5).

**E6:** Kommen diese beiden `CriticalNeeds` dauerhaft in `scenarios/last_300.ron` oder bleibt es bei der Messung?

- Empfehlung: aufnehmen, mit genau diesen Grenzen: **Hunger unter 5 über 240 min** (Zeile aus #105) und **Energie unter 10 über 120 min** (wie das Gate `mini_7_tage`). Fassung 1 nannte an zwei Stellen „unter 5 über 240 min“ für beide; das war widersprüchlich.
- Die Falle war nur deshalb grün, weil `last_300` nichts dazu prüft (PR #104: „Das Abbruchkriterium greift nicht“).
- Erst nach grüner Messung.

---

## 5. Hash, Snapshots, Laufzeit

- **Hash:**
  - Neue Felder `HouseholdDay::window_today` (oder gar keins, 2.6) und `HouseholdDay::cover` (an jedem Tag gesetzt, B5).
  - Die Variante `TaskOrigin::Emergency` mit Tag 3; sie wird nur angehängt, Tags bleiben fest (`household.rs:188–206`).
  - Zähler `emergency_opened` / `emergency_expired` in `ChoreCounters` (`household.rs:379–423`), angehängt in `hash_into`.
  - 2A hat keinen neuen Zustand. Glied 3 liest nur gehashten Zustand (Waren, Objektzustand `broken`, Vorrat).
  - E10 und E11 haben keinen neuen Zustand; sie ändern die Bedeutung von `excluded` bzw. den Zeitpunkt der nächsten Entscheidung (2.7). E11 zieht den Zufall wie bisher.
  - `ActiveInteraction` (gehasht, `crates/city_sim/src/world.rs:1028–1037`) bekommt **kein** Feld; das gehashte Feld für A4 ist verworfen (3.2).
  - Die Merker-Zähler (3.4) sind Debug-Daten: nicht im Hash, nicht im Speicherstand.
  - Keine neue Enum-Variante in `city_core::rules` oder `city_core::intent`.
- **Content:**
  - Neue Felder in `HouseholdBalance` (`balance.ron`, gelesen in `city_content`, Standard im Code mit `#[serde(default)]`, Prüfung und Test in `balance.rs`, Muster Zeile 112–150 und 410–440):
    - `assigned_idle_recheck_minutes` (5, E11);
    - `extended_daily_portions_per_member` (1, E12);
    - `emergency_min_window_minutes` (20, nur mit 1B).
  - Bei E3a β zusätzlich `interactions.ron:358`; bei E13 `content/businesses.ron:35` (Zielbestand `groceries`).
  - Keine neuen Tasks, Waren oder Objekte.
- **Snapshots** (`crates/city_sim/tests/tagesablauf.rs:180`):
  - 1A und 2A: [Annahme] keine direkte Änderung. Die Haushalte von Bäcker, Pendler (`b_flat_1`, mit Arbeitsloser) und Rentner haben täglich ein Fenster und Essen zu Hause.
  - **E10 und E11: Änderung möglich.** Sie wirken an jedem Tag, an dem ein Bewohner der Snapshots im Fenster einer zugewiesenen Aufgabe untätig ist oder eine Frist verpasst (2.7).
  - Jede Änderung wird mit der Kandidatentabelle der ersten Abweichung begründet, wie in PR #104.
- **Laufzeit:**
  - Vorschau um 04:00 (2.4);
  - Notkauf-Prüfung nur unter der Notschwelle;
  - zweiter Durchgang in `score_agent` nur bei zurückgestellten Interaktionen;
  - E11: mehr Entscheidungen für untätige Zuständige, +0,8 % über 45 Läufe mit E-K + E-Ra [Review 2]. Die Laufzeit selbst ist nicht gemessen.

  Erwartet: gleich im Rauschen [Annahme]. Gemessen wird `last_300` wie in PR #104, mit der Zahl der Entscheidungen.

---

## 6. Commit-Plan

Je Commit: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, Tests der betroffenen Crates. Am Ende das volle Gate wie in PR #104 (auch `--features profile,tracy`, `check-sim-deps.sh`, `--validate`, `ohne_geld` im Release).

**Snapshots (geändert in Review 2):** `tagesablaeufe_drei_bewohner` ist ein `insta`-Test im normalen Testlauf von city_sim (`crates/city_sim/tests/tagesablauf.rs:180`). Ändert ein Commit einen Snapshot, wird er **im selben Commit** aktualisiert und dort je Bewohner mit der Kandidatentabelle der ersten Abweichung begründet, wie in den früheren Commits mit `tagesablauf__tagesablauf_baker.snap`. Ein eigener Snapshot-Commit am Ende ließe die Commits davor rot.

0. **Sonde `probe_hunger_trap_105`** — **erledigt** (9875a00). Byte-gleich, P1–P7 und die Basis in 1.9. Halt für Peter ausgelöst (P2 widerlegt die Kette); daraus Diagnose und Fassung 3.
1. **Reines Refactoring** (nur, was 1A braucht):
   - `static_place_windows` und `days_to_window_day` (noch ohne Aufrufer, mit Einheitstest 4.1/5);
   - `trigger`/`target` mit `full_rate_days` als Argument, überall `full_rate_days = cover` (E12 ohne Wirkung; Test 4.1/3 Mengenteil).
   - Byte-gleich auf allen Ausgaben (`cmp`).
   - Die Vorarbeiten für 2A (`need_wake_time_with`, `home_food_usable`, Merker-Ressource) wandern in Commit 5, weil 2A nach E19 bedingt ist.
2. **E10, kein endgültiger Ausschluss in der offenen Restzeit** (2.7):
   - `reassign` ohne `someone_left`, `may_take` und `wake_for` übergehen `excluded` bei `Open`, Doku von `excluded`.
   - Tests 4.1/11–13, 4.2/15.
   - Messung 4.6 (Samstagszeilen) gegen die Diagnose-Variante E-K: Samstagsverfall etwa 5, verpasste Fristen unverändert etwa 314.
3. **E11, Wiedervorlage untätiger Zuständiger** (2.7):
   - Deckel im Untätig-Zweig von `apply_pick` (`ai.rs:3043–3054`), Balance-Feld `assigned_idle_recheck_minutes`, für jede zugewiesene Haushaltsaufgabe (gemessen nur `Groceries`, 2.7).
   - Tests 4.2/12, 4.1/14; Szenario-Test 4.3 (C).
   - Messung 4.6 gegen E-Ra + E-K: verpasste Samstagsfristen etwa 100, Samstagsverfall etwa 8; Laufzeit `last_300` mit Zahl der Entscheidungen (erwartet etwa +1 %).
   - Rot-Probe des Wächters `staff_uses_no_customer_slot_outside_customer_hours` wiederholen.
   - 3a. **Kiosk-Bestand (E13 b′):** `content/businesses.ron:35` Zielbestand `groceries` 80 → 160, Kommentar mit Verweis auf diese Messung; `walk_in_covers_wages_and_goods`.
   - **Messpunkt M1** nach 3a, **volle Tabelle 4.6**: erwartet Vorrat-0-Tage etwa 2, Hunger- und Energie-Strähnen 0, verpasste Samstagsfristen etwa 15, Ausverkauf 0 [Review 2]. M1 ist die Basis der relativen Grenzen (E16). **Halt für Peter**, wenn M1 eine Zeile aus 4.6 reißt (mit den Toleranzen nach E20) oder wenn Vorrat-0-Tage über 5 bzw. verpasste Samstagsfristen über 2 % liegen (erwartet etwa 2 bzw. 0,7 %).
4. **1A mit neuer Mengenregel und s1** (2.2, 2.5, 2.6):
   - `distribute`, `open_on_demand`, Felder in `HouseholdDay` (`cover` an jedem Tag), Hash; Balance-Feld `extended_daily_portions_per_member`; Startvorrat nach s1 in `stock_start_pantry`.
   - Tests 4.1/1–5, 8–10; Szenario-Test 4.3 (A).
   - **Messpunkt M2**, volle Tabelle 4.6, eigens die erste Woche, einmal auch mit s0 zum Vergleich; Samstags-Ausfallquote, Ausverkauf am Samstag. Entscheidet E19 (2A) und E15 (1B).
   - Das beantwortet die Frage aus #105 „Reicht (b) allein?“, jetzt mit verlässlichem Samstag.
5. **2A, Weckreiz mit Ausweg** (bedingt nach E19):
   - Vorarbeiten aus dem alten Commit 1: `need_wake_time_with(…, skip_already_below)`, `home_food_usable`, Merker-Ressource.
   - `score_agent` (Ankunftswert, zurückhalten, zweiter Durchgang, Vermerk mit Tag `eat`), `clamp_end` und `rewake_after_rate_change` mit `home_food_usable`, Merker.
   - Tests 4.2/1–11, 13, 14; Szenario-Test 4.3 (B) mit B-1 und B-4.
   - Neutralitätsnachweis über die Merker (4.6).
   - Messung 4.6 und **Abbruchkriterium für 1B** (2.3, E15).
6. **1B, Notkauf** (entfällt nach Abbruchkriterium):
   - `TaskOrigin::Emergency` als `Assigned`, `urgency`, Balance-Feld `emergency_min_window_minutes` mit Prüfung, Zähler und CSV.
   - Tests 4.1/6–7; Szenario-Test 4.3 (B) mit B-5.
   - Messung ohne 2F (E14). Rückfall 2F nach den Bedingungen in 3.2.
7. ~~Snapshots~~: entfällt als eigener Commit, siehe oben.
8. **Optional E6:** `CriticalNeeds` in `last_300.ron`.
9. **Doku:**
   - Notiz 0032 (E7);
   - Nachtrag in 0016 (Weckreiz: „Wer schon darunter liegt … außer es gibt keinen Ausweg“), nur mit 2A; ohne 2A ein Verweis auf das Folge-Issue;
   - Nachtrag in 0027 (Samstag: Ausschluss und Wiedervorlage; Kiosk-Bestand 160; Mengenregel für die verlängerte Deckung; offene Punkte #101 erledigt; Verweis auf die Vorgeschichte W6 a);
   - 0030 „Hungerfalle“ auf erledigt mit Verweis; Zusatz, dass die Auffüllung an den Tagen 6 und 13 für c3 gilt und auf 7bdc389 kein Samstag auffüllte (1.4); die Zahlen in 0030 bleiben, wie sie sind;
   - Folge-Issues nach E17/E18 (und E19, falls 2A nicht gebaut wird) anlegen;
   - README-Zeile.

**Reihenfolge:**

- **Samstag (2, 3, 3a) vor 1A (4):** 1A nimmt den Zielhaushalten die Werktagskäufe; ohne verlässlichen Samstag würde 1A die Lage verschlechtern (1.8, 2.2). E10 und E11 lassen sich ohne 1A gegen die Diagnose-Zahlen prüfen.
- **E10 vor E11:** E10 ändert nur den Haushalt, E11 die Aktionswahl. Getrennt bleibt jede Wirkung einzeln messbar.
- **3a vor 1A:** Der Fix allein reißt die Ausverkaufsgrenze (2.7, E13). 1A soll nicht gegen einen Kiosk gemessen werden, der samstags leer ist.
- **1A vor 2A:** Die Frage aus #105 („reicht (b)?“) bleibt messbar, bevor das Netz Hunger-Episoden verdeckt. M2 entscheidet, ob 2A gebraucht wird (E19).
- **2A vor 1B:** 1B kommt nur nach dem Abbruchkriterium; wird 2A gebaut, wird das Kriterium mit dem Netz gemessen.

**Umfang [Schätzung]:**

- Ohne 2A und 1B (Commits 1–4, 3a): etwa 170–230 Zeilen Produktionscode und 1 Zeile Content. Davon Haushalt etwa 130–160 mit E10 und E12, Aktionswahl etwa 15–25 für E11, Balance etwa 25. Dazu etwa 350–450 Zeilen Tests.
- Mit 2A: plus etwa 80–110 Zeilen Produktionscode und etwa 300–400 Zeilen Tests (4.2/1–11, 13, 14). Damit wieder bei etwa 250–350 bzw. 700–900 wie in Fassung 3.
- 1B: plus etwa 40–60 bzw. 100–150.

---

## 7. Risiken

1. **Der Samstag als einziger Einkaufstag (1A).**
   - Heute bringen die Werktagskäufe den Zielhaushalten den größeren Teil des Vorrats (1.4); 1A nimmt sie weg.
   - Heute fällt der Samstag am Kiosk-Engpass mit Ausschluss aus (1.10), in `b_flat_6` an 24 % der Samstage mit Aufgabe.
   - Abhilfe: E10 und E11 vor 1A (2.7; ohne 1A gemessen 2 von 84); die Menge überbrückt einen Ausfall fast eine Woche (2.2); 1B nach Abbruchkriterium. Gemessen über die Samstags-Ausfallquote (2.3).
2. **Ausverkauf und Auslagen am Samstag.**
   - Heute ist der Kiosk samstags zwischen 09:00 und 10:00 ausverkauft, und beide Auslagen sind oft reserviert (1.10) [Diagnose].
   - Mit 1A kauft jeder Zielhaushalt samstags etwa 12 statt 2–3 Portionen, je Viertel rund 20 mehr (2.5). Das folgt aus 1A, nicht aus der Höhe des Ziels; ein höheres Ziel (E12 b/d) erhöht den Samstagskauf nur am ersten Samstag (Ziel minus s1 ist dort größer) und lässt nach Ausfällen mehr nachholen.
   - E11 lässt Zuständige öfter nachsehen; das erhöht auch den Andrang an den Auslagen.
   - Gemessen: Ausverkauf am Samstag, verpasste Samstagsfristen, Ausfallquote.
   - **Review 2:** Schon E10 + E11 ohne 1A verlängern den Ausverkauf samstags (4 100 → 5 710 min, höchstens 75 min). Deshalb kommt der Zielbestand 160 vor 1A (Commit 3a, E13 b′); mit Fix und 160 war der Ausverkauf 0. Bleibt nach 1A ein Ausverkauf über 55 min, ist die nächste Stufe (d) Reservierung kurz vor Ankunft als eigenes Issue, nicht ein noch höherer Bestand.
3. **#87 Hygiene.**
   - Die 14-Tage-Läufe sind heute schon rot durch Pendler-Hygiene an Tag 9 [Messung, 0030].
   - 2A gibt erschöpften Pendlern früheren Schlaf, der Notkauf schiebt den Abend nach hinten. Beides verschiebt die Dusche.
   - Rote Seeds werden nach Bedürfnis getrennt ausgewiesen. Hygiene zählt nicht gegen #105, aber jede neue Hygiene-Rotfärbung wird berichtet.
4. **#65 (Aktionswahl).**
   - Die Kandidaten aus dem zweiten Durchgang laufen in `pick_one` durch `distinct_candidates` (`ai.rs:2680`) wie alle anderen. Die Ausweg-Prüfung liest `out` vor dem Zusammenfassen; die Menge ist gleich.
   - Die Wächter-Seeds aus #104 hängen am Ablauf: Rot-Probe wiederholen (Commit 3 und 5).
5. **ShiftAttendance.**
   - 2A lässt Pendler nach der Schicht schlafen. Der Wecker vor der Schicht (`ends_before_work`, `objects.rs:1088–1096`) bleibt Obergrenze.
   - Ein Notkauf liegt nach der Schicht. Erwartet: keine Verschlechterung [Annahme].
   - Verkäufer: Schichten unter 95 % sind mit #65 von 72 auf 77 gestiegen, ungeklärt [Messung]. Getrennt berichten.
6. **Schlaf trotz Hunger zu Unrecht.**
   - Belegte Herde und Kühlschränke, Vorrat > 0 mit heilen Objekten und eingelagertes Brot fängt Glied 3 ab (3.2).
   - Was übrig bleibt:
     - ein Essensort außerhalb, der weder Kandidat noch belegt ist (z. B. `StaffOnDuty` falsch bewertet);
     - die Abweichung zwischen Ankunft und Start ohne Essen zu Hause (3.2, „Wohin eine Abweichung fällt“).
   - Dann schläft der Agent, obwohl er essen könnte. Er wacht mit Wecker oder Schlafenszeit-Ende auf und entscheidet neu. Die Merker zählen beide Fälle; erwartet selten.
7. **Abweichung der Vorschau (2.4).**
   - Kundenfenster künftiger Tage fehlen. Ein Kiosk ohne Personal am Samstag (Krankheit kommt erst später) würde als Fenster gezählt.
   - Dann greift der heutige Ablauf (Frist, Neuverteilung, Verfall) und ab 1B der Notkauf.
8. **#54 Verschleiß.**
   - Kaputter Herd oder Kühlschrank mit vollem Vorrat: Glied 3 gilt nicht (B1). 2A lässt den Agenten hungrig schlafen. Satt wird er dadurch nicht.
   - Ein Mangel-Auslöser „Herd kaputt → Einkauf sinnlos, Essen außer Haus“ gehört zu #54.
   - Kaputter Hahn oder kaputte Toilette: Mit E5 b bleibt dort die Falle für Durst und Blase. #54 muss sie lösen, entweder mit der Notunterkunft (`HomelessOrLacking`, `water`) oder mit E5 a und einem Test für die belegte Toilette. **Abstimmen mit dem #54-Entwurf** (`d54/design.md`), Notiz 0028.
9. **Tafel-Haushalte.**
   - Die Vorschau gilt je Art. Ist ein berechtigter Haushalt ohne Werktagsfenster (in `mini` keiner [Code, 1.4]), wählt `distribute` die Tafel nur an Tagen mit Fenster.
   - Der Rückfall Tafel → Kiosk am selben Tag (0027) bleibt: `tried` ist unverändert, und `excluded` sperrt mit E10 nur noch die Zuweisung, nicht eine offene Aufgabe.
10. **`b_flat_6` mit Verkäuferin, Haushalt `b_flat_1`.**
    - In `b_flat_1` sind Verkäufer, Pendler und Arbeitslose (`mini.ron:399`).
    - Die Arbeitslose ist werktags zuständig, keine Änderung erwartet. Steht sie für den Snapshot-Pendler, prüfen wie in 5.
11. **E10 und E11 wirken auf alle Haushalte (neu).**
    - E10: Wer wegen eines Abbruchs ausgeschlossen wurde, darf eine offene Aufgabe wieder nehmen. `ABORT_PENALTY` begrenzt die Schleife (2.7, Test 4.2/15).
    - E11: mehr Entscheidungen (+0,8 % gemessen), mehr Andrang an belegten Auslagen, längerer Ausverkauf (Risiko 2); Laufzeit (4.6).
    - Rest nach dem Fix: offene Nachmittagsaufgaben im Tagschlaf (E18). Mit 1A betrifft das in den Zielhaushalten nur noch Aufgaben, die nach verpasster Frist offen werden, und Folgekäufe; mit 160 fast keine Folgekäufe mehr (2.7) [Review 2].
    - Die Summen über alle Haushalte schwankten in der Diagnose um ±40 zwischen Varianten. Dass E11 werktags in `b_flat_6` etwas verschlechtert, ist nicht nachgewiesen (im Rauschen) [Diagnose, Abschnitt 6]; mit 1A gibt es dort werktags ohnehin keine Aufgabe.
    - Snapshots können sich ändern (5).
12. **Hunger in der Schicht (A2, P6).**
    - Bricht ein Pendler ohne Frühstück mit Hunger unter 5 auf, reißt die Hungerzeile in der Schicht. Weder 2A noch 1B helfen dann am selben Tag; nur Vorrat (Kochen am Morgen) oder das Frühstück.
    - P6: 4 Fälle, alle bei Vorrat 0 (1.8). Mit Teil 1 erwartet 0.
    - Das Frühstück selbst (`must_leave` mit voller Geduld, Öffnung 07:00) geht in ein Folge-Issue (E17). Ein Fall bei Vorrat > 0 wird dort gemeldet, nicht als Abbruch von #105.
13. **Messwerte ohne 1A (neu).**
    - Alle Wirkungszahlen zu E10, E11, E13 stammen aus Wegwerf-Varianten ohne 1A [Diagnose, Review 2]. Mit 1A ändern sich Last und Nenner am Samstag; die Mehrlast aus 1A ist nur [Rechnung]. Deshalb steht in 2.3 und 4.6 eine Grenze mit Raum, nicht der gemessene Wert, und M1 wird mit dem gebauten Code neu gemessen (4.6).
14. **„Nicht schlechter“-Zeilen ohne Toleranz (neu in Review 2).**
    - Schon E10 + E11 verschieben Schlaf (14,757 → 14,754 h), Hunger-Minimum (Mittel 18,1 → 17,9) und Verkäufer-Schichten < 95 % (164 → 177 in `mini` 14 Tage) im Rauschen. Wörtlich genommen wären diese Zeilen rot.
    - Abhilfe: Toleranzen nach E20.

---

## 8. Notiz

**E7 (entschieden):** eigene Notiz **0032**.

- **Warum eigene Notiz:**
  - Sie ändert Entscheidungen aus zwei Notizen: Deckung, Anlegen und Ausschluss nach der Frist aus 0027, Weckreiz aus 0016.
  - Sie führt eine neue Regel der Aktionswahl ein (Wiedervorlage, E11) und, falls gebaut, eine neue Herkunft (Notkauf).
- **Inhalt:**
  - die Rechnung aus 1.4 und 1.5, mit der Berichtigung zum Bedarf in der Schicht und zum Verbrauch (P3);
  - die Kette aus 1.8 mit den Sonden-Zahlen (P1–P7) und der Diagnose zum Samstag (1.10);
  - die Mengenregel für die verlängerte Deckung (2.5) und warum 1D nur zufällig passt (2.2);
  - warum 2F gestrichen wurde (3.2) und, nach E19, ob und warum 2A gebaut wurde;
  - der Samstagsfix (E10, E11) und der Kiosk-Bestand (E13) mit den Messwerten aus 2.7;
  - die Messung aus 4.6.
- **Querverweise:**
  - in 0016 ein Nachtrag zum Weckreiz;
  - in 0027 „Offene Punkte: verfallene Aufgaben in Pendler-Haushalten“ auf erledigt mit Verweis, dazu der Ausschluss nach der Frist (E10);
  - in 0030 „Hungerfalle“ auf erledigt, mit dem Zusatz zum Stand (c3 gegen 7bdc389, 1.4).

---

## 9. Entscheidungen auf einen Blick (für Peter)

### 9.1 Entschieden (Abschnitt 11) und was Fassung 3 daran berührt

| # | Entscheidung Peter | Stand in Fassung 3 |
| --- | --- | --- |
| **E1** | 1A fest, 1B nur nach Abbruchkriterium (dann mit 2F gemessen) | 1A bleibt; die Prämisse „Werktagsaufgaben verfallen fast immer“ hielt nicht → **E9**. Abbruchkriterium neu → **E15**; „mit 2F gemessen“ geht nicht mehr → **E14** |
| ~~E2~~ | technisch: Vorschau aus erzeugten Plänen | unverändert |
| **E3** | α zwei Gänge, Notschwelle < 1 Tagesbedarf, s1 | α, < 1 Tagesbedarf und s1 bleiben; die Mengen darunter neu nach P3 → **E12** (Ziel 26 statt 46, s1 18 statt 34; im eingeschwungenen Zustand ein Gang bei jedem Ziel, α greift ab etwa einem ausgefallenen Samstag) |
| **E4** | 2A + 2F, 2F entfällt, wenn P7 die Kette widerlegt | P7 widerlegt das Glied, auf das 2F zielt → 2F entfällt (Peters Regel; Folge für 1B → **E14**). 2A hat nach dem Samstagsfix in 45 Läufen keinen Anwendungsfall mehr → **E19** |
| **E5** | nur Hunger | unverändert |
| **E6** | `CriticalNeeds` in `last_300` nach grüner Messung | unverändert |
| **E7** | Notiz 0032 | unverändert; Inhalt erweitert (8) |
| **E8** | verfallene Notkäufe zählen mit | unverändert; die Grenze selbst → **E16** |

### 9.2 Neu zu entscheiden

| # | Frage | Optionen | Empfehlung |
| --- | --- | --- | --- |
| **E9** | Bleibt 1A, obwohl es den Zielhaushalten den heute größeren Einkaufskanal nimmt (werktags 7–10 Portionen je Woche, samstags 1,6–2,9; 1.4)? **Review 2:** Nach dem Samstagsfix (E10, E11) sind Vorrat-0-Tage, Hunger- und Energie-Strähnen schon fast 0. 1A wird nur noch für die Zeile „verfallen ≤ 1 je Haushaltswoche“ in `b_flat_3`/`b_flat_6` gebraucht (mit Fix bis 5 je Woche in `b_flat_6`) und für das Spielgefühl (kein sinnloser Weckruf werktags) | (a) 1A wie entschieden, nach dem Samstagsfix und dem Kiosk-Bestand (Commits 2–3a), gemessen an M2, alles in einem PR; (a′) wie (a), aber Commits 2–3a als eigener PR vorab: Der Nutzen (Falle, Vorrat) kommt früher auf main, und 1A wird gegen das neue main gemessen. Kosten: zwei Reviews; (b) 1A + 1B fest; (c) 1D: Ziel 22 aus `open_extra_days`, ohne Mengenregel, trägt nur, weil 3 je Tag den Bedarf dreifach überschätzt (2.2); (d) kein 1A, nur Samstagsfix und Kiosk: Vorrat und Hunger nach Review 2 in Ordnung, aber `b_flat_6` verfällt werktags weiter bis 5-mal je Woche. Die Abnahmezeile aus #101 bliebe rot, außer Peter fasst sie anders (z. B. nur Aufgaben, die einen Kauf verhindert haben) | **(a)**. Die Zeile aus #101 ist ausdrücklich, und 1A ist Peters Richtung aus 0027. Das Risiko von 1A ist nach dem Fix klein: Samstags-Ausfallquote ohne 1A 1,8–2,1 %, und ein Ausfall wird fast eine Woche überbrückt. (d) ist die Alternative mit dem kleinsten Eingriff, wenn Peter die Abnahmezeile anders fasst |
| **E10** | Was gilt nach einer verpassten Frist, wenn sonst niemand zuständig werden kann? (2.7) | (a) E-K: Aufgabe bleibt bis zur letzten Startzeit offen, auch für die bisherige Zuständige; `excluded` sperrt nur noch die Zuweisung; (b) nur Einpersonenhaushalte offen (hilft `b_flat_6` nicht); (c) wie heute | **(a)**; ohne 1A gemessen: Samstagsverfall 86 → 5 [Diagnose] |
| **E11** | Wiedervorlage untätiger Zuständiger (2.7) | (a) E-Ra: Wartezeit höchstens 5 min, nur bei zugewiesener Aufgabe, neues Balance-Feld; (b) E-R: auch bei offenen Aufgaben; (c) gezielt bis zum Ablauf der Reservierung bzw. zur Lieferung (nicht gemessen); (d) wie heute | **(a)**, (c) als spätere Verfeinerung; mit E10 ohne 1A: verpasste Samstagsfristen 323 → 100, Samstagsverfall 86 → 8 [Diagnose] |
| **E12** | Menge für die verlängerte Deckung (2.5). Im eingeschwungenen Zustand kauft jeder Haushalt samstags den Wochenverbrauch (etwa 12), gleich bei welchem Ziel; das Ziel bestimmt nur, wie viele ausgefallene Samstage der Vorrat überbrückt | (a) neue Regel, Satz 1 je Mitglied und Tag nach der nächsten Öffnung: `b_flat_6` samstags Ziel 26, s1 18, Puffer etwa ein Ausfall; (d) Zwischenstufe, Satz 2: Ziel 36, s1 26, Puffer etwa zwei Ausfälle, könnte 1B ganz ersparen; (b) Fassung 2, Satz 3 über alle Tage: Ziel 46, s1 34, Puffer etwa drei Ausfälle; (c) heutige Menge (Ziel 16), zu knapp ohne Werktagskauf | **(a)**: Mit E10 und E11 lag die Ausfallquote ohne 1A bei 1,8 %; ein Ausfall wird fast eine Woche überbrückt, und für zwei Ausfälle in Folge steht 1B nach Abbruchkriterium bereit. Alternative (d), falls Peter 1B lieber nie bauen will: mehr gebundener Vorrat und Geld (etwa 10 Portionen je Zwei-Personen-Haushalt) und ein höherer Startvorrat, dafür kein Notkauf nötig. (b) bindet noch mehr Vorrat für einen dritten Puffer-Samstag, den die Messung nicht verlangt. Die Kiosklast im eingeschwungenen Zustand ist bei allen drei gleich |
| **E13** | Kiosk-Bestand am Samstag (geändert in Review 2) | (a) wie Fassung 3: erst nach 1A messen, Zielbestand 160 nur bei Ausfallquote > 3 % oder Ausverkauf samstags > 55 min (Commit 4a); (b′) Zielbestand `groceries` 160 als Commit 3a direkt nach dem Samstagsfix, vor 1A; (c) 4 statt 2 Auslagen; (d) Reservierung erst kurz vor der Ankunft (Code, nicht gemessen, eigenes Issue) | **(b′)**. Der Fix allein reißt schon die Ausverkaufsgrenze (75 min). Fix + 160 ohne 1A: Ausverkauf 0, verpasste Samstagsfristen 15 von 2 290, verfallene Samstagsaufgaben 4, Folgekäufe 230 → 8. Einkaufskosten des Kiosks +0,5 % über alle Tage [Review 2]. Unter (a) feuerte der Auslöser schon an M1 |
| **E14** | 1B ohne 2F messen (2F selbst entfällt nach Peters Regel zu E4; das ist nur eine Bestätigung) | (a) 1B, falls nötig, ohne 2F messen; Rückfall 2F, wenn nach 1A der Fall „Schlaf mit Vorrat 0, Hunger-Weckreiz nach dem letzten Einlass“ auf ≥ 2 Seeds auftritt oder der Notkauf oft gegen den Schlaf verliert; (b) 2F trotzdem bauen; (c) 2F nur zusammen mit 1B | **(a)**. In 45 Läufen kein Anwendungsfall; bei Vorrat 0 war der Einkauf nach der Schicht 7 von 17 Mal das erste Ergebnis (P7) |
| **E15** | Abbruchkriterium für 1B (2.3) | (a) fünf messbare Bedingungen: Samstags-Ausfallquote der Zielhaushalte ≤ 3 % (Basis 12,6 %, mit E10/E11 ohne 1A 1,8 %), kein Ausfall an zwei Samstagen in Folge, Vorrat-0-Tage in Zielhaushalten ≤ 3 (Basis 15), kein leerer Vorrat vor dem ersten Samstag, kein Hunger < 5 über 4 h in Zielhaushalten; (b) Fassung 2 „Samstag fällt in keinem Lauf aus“: in keiner Variante erreichbar; (c) 1B fest | **(a)** |
| **E16** | Abnahmegrenzen „≤ 1 verfallene je Haushaltswoche“ und „Vorrat-0-Tage ≤ Stand vor #65“ | (a) Zielhaushalte `b_flat_3`/`b_flat_6` absolut (≤ 1 je Haushaltswoche höchstens; Vorrat-0-Tage ≤ 3); übrige Haushalte an M1 nicht schlechter als die Basis, **ab M2 relativ zu M1** (Vorrat-0-Tage und Wochen > 1 je höchstens M1 + 2, verfallene höchstens M1 + 20 %); Zeile „Stand vor #65“ berichten; (a0) wie Fassung 3, übrige relativ zur Basis (Vorrat-0-Tage 32, verfallene 151): Nach Review 2 erwartet M1 dort 0–2 bzw. 85–87, die Grenze verdeckte also einen Rückschritt durch 1A; (b) wörtlich für alle Haushalte: in der Basis schon verletzt (`a_flat_4` 6 Wochen > 1), Ursache Tagschlaf außerhalb #105 (E18); (c) im Mittel wie bei #52 | **(a)** |
| **E17** (mit E18 eine Frage) | Folge-Issues statt Teil von #105: Frühstück vor der Schicht (P6) und die weiteren Befunde aus E18 | (a) Folge-Issues: P6 mit `must_leave` und erwarteter statt voller Wartezeit (`ai.rs:2322`), Content-Alternative Bäckerei 06:30; dazu die Punkte aus E18; (b) P6 in #105 als eigener Commit | **(a)**. Alle 4 P6-Fälle der Basis lagen bei Vorrat 0 (Symptom); mit dem Samstagsfix 0 [Review 2]. Die Bäckerei um 06:30 verdoppelt das Frühstück, verschiebt aber die Kette (verfallen `mini` 14 Tage 217 → 244) [Diagnose]. `must_leave` wirkt auf alle Tasks vor der Schicht und auf die Pünktlichkeit |
| **E18** (zusammen mit E17 beantwortet) | Weitere Befunde der Diagnose | Folge-Issues, nicht in #105: (1) Tagschlaf 7–8 h ab Mittag; der Weckruf erreicht Schlafende nicht. Das betrifft 46 von 46 werktäglichen Spontanverfällen in `a_flat_4`, `b_flat_2`, `c_flat_2` **und nach dem Fix alle verbliebenen Samstagsverfälle** [Review 2]; (2) Planstrafe 20 in der Vorlaufzeit der Morgenroutine; (3) `tv.watch` läuft über die Frist einer zugewiesenen Aufgabe; (4) der Imbiss verliert in der Falle den Wurf gegen `tv.watch` (#65); (5) Reservierung einer Auslage für den ganzen Weg (E13 d) | **je ein Folge-Issue**. (1) ist der Rest der Verletzungen von „≤ 1 je Haushaltswoche“ außerhalb der Zielhaushalte und der Rest am Samstag |
| **E19** (neu, Review 2) | 2A nach dem Samstagsfix | (a) 2A fest wie entschieden (E4): Netz für jeden Vorrat 0, z. B. zwei ausgefallene Samstage unter 1A; (b) 2A bedingt: Commit 5 nur, wenn an M2 (nach 1A) in einem der 45 Läufe à 14 Tage oder der 36 `mini`-Läufe à 28 Tage (4.6) der P1-Zustand (untätig mit Hunger ≤ 15, Vorrat 0, Kiosk zu) > 0 min, eine Hunger-< 5-Strähne über 240 min oder eine Energie-< 10-Strähne über 120 min auftritt; sonst Folge-Issue für die Regel „kein Schlaf ohne Ausweg“ (Notiz 0016); (c) 2A ganz als Folge-Issue | **(b)**. Ohne 1A gab es mit E10 + E11 keinen Anwendungsfall mehr (P1 3 620 → 0 min, Strähnen 6 → 0) [Review 2]. Auch über 28 Tage gab es mit Fix + 160 keinen Fall (Basis: 2 Seeds mit Falle an Tag 21–22). Das ist dieselbe Logik, mit der 2F gestrichen wurde. Gegen (b) spricht: 1A macht den Haushalt stärker vom Samstag abhängig, und ein leerer Vorrat nach einem ausgefallenen Samstag kommt erst etwa 8 Tage später, oft hinter dem 14-Tage-Horizont. Darum fällt die Entscheidung erst an M2, mit 1A und mit den 28-Tage-Läufen. Wer das Netz unabhängig von der Messung will, wählt (a). (b) spart, falls 2A entfällt, etwa 80–110 Zeilen Produktionscode und 300–400 Zeilen Tests |
| **E20** (neu, Review 2) | Toleranz der Zeilen „keine Verschlechterung“ (Schlaf, Hunger-Minimum, ShiftAttendance) | (a) Toleranz: Schlaf ≥ c4 − 0,02 h, Hunger-Minimum Mittel ≥ c4 − 0,5, Schichten < 95 % je Rolle ≤ max(c4 · 1,1; c4 + 5); kleinster Schichtanteil und rote Seeds ohne Hygiene unverändert streng; (b) wörtlich ohne Toleranz | **(a)**. Schon E10 + E11 verschieben diese Werte im Rauschen (14,757 → 14,754 h; 18,1 → 17,9; Verkäufer 164 → 177; mit 160 Bäcker 1 → 3, Pendler 4 → 8 in `last_300` S2–6) [Review 2]. Bei kleinen Zählern reißt eine reine Prozentgrenze schon durch Rauschen, deshalb der absolute Boden + 5. Ohne Toleranz wäre jede Verhaltensänderung rot |

---

## 10. Änderungen in Fassung 2 (Review 1)

| Punkt | Urteil | Beleg (geprüft) | Änderung | Abschnitt |
| --- | --- | --- | --- | --- |
| A1 1B wirkt kaum über die Dringlichkeit | **angenommen** | `urgency` `household.rs:468–485`; `since: now` um 04:00, `until` 17:35 (`household.rs:1148–1166`); 16:19 → 0,95; Gewicht `ai.rs:208`, c ∈ (−1, 1) | Rechnung „24–36 → 48“ gestrichen; Notkauf als `Assigned` an das Mitglied mit Fenster (`best_candidate` ab jetzt, Frist = letzte Startzeit nach `deadline_minute`), Dringlichkeit 1,0 auch für `Assigned`; Hebel ist 2F; 1B bedingt nach 2F; E8 neu | 0, 1.2, 2.2, 2.3, 2.6, 4.1/6, 6, 9 |
| A1 Zusatz: Notkauf öffnet um 04:05, weckt alle | **angenommen** | `member_availability(from_minute)` `household.rs:997–1037`; `wake_for` bei `Open` `household.rs:1662–1694` | durch `Assigned` mit `lead_wake` gelöst; kein eigenes „erst ab Fensterbeginn − LEAD anlegen“ nötig, weil `may_take` und der Weckruf schon an `from − 30` hängen | 2.2, 4.1/6 |
| A2 Pendelschicht hält den Hunger | **angenommen**, bis auf den Verbrauch | `interactions.ron:228–246`; `needs.ron:10` | Bedarf 60–65 statt 112; Frühstück + Imbiss reichen; Hunger beim Aufbruch bleibt 8,5 h stehen; P6 neu; 3.1 neu gerechnet mit Zeile (e) in der Schicht; Risiko 12 | 0, 1.5, 1.8, 1.9, 2.1, 3.1, 4.3 E-2, 7 |
| A2 Teil „`b_flat_6` verbraucht eher unter dem Mittel“ | **abgelehnt** (offen gelassen) | Messung 16 → 0 zwischen Tag 6 und Tag 10 (#105, 0030), also etwa 4 je Tag; Mittel 2,1 je Haushalt | Begründung „mittags nichts“ gestrichen; Vergleich je Mitglied an P3 übergeben | 1.4 |
| A3 Schlaf direkt nach der Schicht über das Kioskfenster | **angenommen als [Rechnung]**, nicht als Befund | `bed.sleep` Tags `sleep`, `rest`; Freizeitblock mit `rest` (`day_plan.rs:447`); Trace #101; `selection_pool` `ai.rs:2695–2705`. Gegenbeleg: 0027 nennt Pendler, die 16:35–17:55 kochten oder zum Imbiss gingen | P7 neu; 2F als eigene Option mit enger Bedingung (Weckreiz im Schlaf, Schließen vor dem Weckreiz, kein Essen zu Hause); `household.groceries` zählt nicht, nur der Notkauf; Abgrenzung zu 2D; E4b | 0, 1.3, 1.8, 3.2, 3.3, 3.4, 4.2/12, 9 |
| A4 Lücke „schon darunter“ jetzt gegen Start | **angenommen** | `score_agent` mit `view.now` (`ai.rs:1537`), `clamp_end` beim Start (`objects.rs:1083–1087`); `too_short` 60 (`ai.rs:2425–2428`), Bonus 20 (`ai.rs:116`) | Ankunftswert über `needs_at` in `score_agent`; `clamp_end`/`rewake` nehmen Hunger nur ohne nutzbares Essen zu Hause aus; Seite einer Abweichung benannt; gehashtes Feld als Rückfall verworfen; „Ein-Tick-Schlaf kann nicht entstehen“ und P4 „erwartet 0“ berichtigt; Tests 4.2/8–9 | 1.6, 1.9, 3.2, 3.4, 5 |
| B1 Risiko 8 widerspricht Glied 3 | **angenommen** | `stove.cook`, `pantry.take`, `food.eat` mit `NotObjectFlag("broken")` | Glied 3 nur mit heilem Kühlschrank und Herd; Risiko 8 berichtigt; Test 4.2/6 | 3.2, 7 |
| B2 Vermerk „blockiert“ übersieht `food.eat` | **angenommen** | `food.eat` wirbt mit `{}` (`interactions.ron:427–442`); `Cow::Borrowed` bei Fehler (`ai.rs:1599`) | beides: Vermerk auch nach Tag `eat`, Glied 3 mit eingelagerter oder getragener Ware mit Tag `food`; Test 4.2/5 | 3.2, 3.4 |
| B3 Neutralität über das 5-Minuten-Raster | **angenommen** | Sonde (d) ist eine Rekonstruktion | Merker verpflichtend, als Debug-Zähler (nicht im Hash, nicht im Speicherstand); Neutralität über die Merker; Test 4.2/14 | 3.4, 4.5, 4.6 |
| B4 1A und „48 ≥ 46“ hängen an Würfen; Startvorrat | **angenommen**, Abhilfe anders gewichtet | `open_on_demand` legt den Folgekauf offen an (`household.rs:1355`); `balance.ron:104–108` | Szenario-Test über Seeds 1–3 mit Toleranz (≥ 24 je Seed); α bleibt Empfehlung, weil samstags den ganzen Tag ein Fenster offen ist; α′ und β als Rückfall nach Messung; erste Woche eigens messen, E3d mit s1 | 2.2, 2.5, 4.3, 4.6, 9 |
| B5 Deckung an Tagen ohne Fenster | **angenommen** | 2.6 Fassung 1 nur Fenstertage | `cover` an jedem Tag gesetzt, ohne Fenster = `days_to_window_day`; im Hash; Test 4.1/1 | 2.6, 5 |
| C1 Fehlende Kriterien aus #101 | **angenommen** | #101 Text; 0027:354 (0 von 36) | Sonntagmorgen ≤ 2 Seeds, Hunger-Minimum je Rolle nicht schlechter | 2.1, 4.6 |
| C2 Bestehende Wächter | **angenommen** | `population/tests.rs:937`, `:969`; `ai/tests.rs:965` | Liste in 4.4 | 4.4 |
| C3 Gate und Schwellen | **angenommen** | `scenarios/mini_7_tage.ron` mit `CriticalNeeds` unter 10 über 120 min | Gate-Hinweis in 2.1; E6 einheitlich: Hunger unter 5 über 240 min, Energie unter 10 über 120 min | 2.1, 4.6, 9 |
| C4 Vorgeschichte E1/E2 | **angenommen** | 0027 Zeile 229–241; `d52/design.md:2378` (W6 a) | beide zitiert; E1 als Bestätigung 1A gegen 1D; E2 technisch | 2.2, 2.3, 2.4 |
| D unnötige Peter-Fragen (E2, E3c, E7 Teil 2) | **angenommen** | – | als technisch markiert, aus der Tabelle bzw. in die Umsetzung | 2.4, 2.5, 4.3, 8, 9 |
| D fehlende Peter-Fragen (2F, Notkauf-Verfall) | **angenommen** | – | E4b und E8 | 9 |
| A1 Energie-Gewicht „0,8–1,2“ | **bestätigt** | `need_weight` `1 − 0,2 · activity`, activity ∈ (−1, 1) (`ai.rs:189–199`) | übernommen | 2.2 |

**Weitere Berichtigungen ohne eigenen Review-Punkt:**

- 1.5: Die Voraussetzung „Ende vor dem Aufbruch“ für das Frühstück steht jetzt in der Tabelle (`ai.rs:1961`).
- 1.6: Der [Annahme]-Vermerk „kein Task mit Schlafschritt“ ist jetzt [Code] (im Review geprüft).
- 4.3: Rot-Proben neu zugeordnet. Mit 2F gerät der Pendler seltener in die Falle; die Wirkung von 2A allein prüfen die Einheitstests.
- 6: Commit-Plan mit 2F als eigenem Commit vor 1B; Umfangsschätzung ergänzt.
- Nach der Selbstprüfung von Fassung 2:
  - 2F Bedingung 3 mit dem richtigen Quantor: Strafe nur, wenn **keine** Essensgelegenheit beim Weckreiz noch Einlass hat (sonst griffe sie, weil die Bäckerei um 13:00 schließt).
  - Vierter Merker „bei Ankunft darunter, jetzt darüber“, sonst trägt der Neutralitätsnachweis nicht; Rückgabewert aus `clamp_end` für den Zähler.
  - E3d: s1 statt s0 empfohlen, weil die eigene Rechnung mit s0 ein rotes Gate `mini_7_tage` voraussagt.
  - E-3 prüft die gekaufte Menge statt des Vorrats um 18:00 (samstags wird zu Hause gekocht).
  - 2F wählt den Imbiss nicht, es nimmt nur den Schlaf aus dem Pool; „E-2 mit 2F grün“ ist [Rechnung]. E-2 sichert nur außerhalb der Schicht zu.
  - Test 4.2/8 mit 15,2 statt 15,3 (15,3 − 0,3 liegt genau auf der Schwelle).

## 11. Entscheidungen Peter (2026-12-17)

Alle Empfehlungen übernommen: E1 1A fest, 1B nur nach Abbruchkriterium aus 2.3 (dann mit 2F gemessen); E3a α (zwei Gänge samstags, Rückfall β/α′ nach Messung), E3b Notschwelle < 1 Tagesbedarf, E3d s1 (Startvorrat bis zum ersten Fenstertag); E4 2A + 2F (2F entfällt, wenn P7 die Kette widerlegt); E5 nur Hunger; E6 CriticalNeeds in last_300 nach grüner Messung; E7 Notiz 0032; E8 verfallene Notkäufe zählen mit (bei roter Zeile Vorschlag "getrennt" an Peter).

## 12. Änderungen in Fassung 3 (nach Sonde und Diagnose)

### 12.1 Fassung 3

Grundlage: Sonde `probe_hunger_trap_105` (9875a00, 45 Läufe, `m105/ana_probe_base.txt`), Halt-Bericht (P2 widerlegt die Kette) und `d105/diagnose.md`. Eigene Nachauswertungen der Sonden- und Diagnose-Läufe: Werktags- gegen Samstagskauf, Verbrauch je Woche mit p90, Samstags-Ausfallquote je Variante.

| Punkt | Befund | Änderung | Abschnitt |
| --- | --- | --- | --- |
| Kopf, Kennzeichnung | „Nichts gebaut, nichts gemessen“ galt nicht mehr | Kennzeichnungen [Sonde] und [Diagnose]; Diagnose-Varianten ausdrücklich „ohne 1A“ | Kopf |
| Prüfung E11-Feld | `IDLE_MINUTES` liegt in city_sim, `findings` in city_content | `findings` prüft > 0 und ≤ 60; Test 4.2/12 prüft den ausgelieferten Wert gegen `IDLE_MINUTES.0` | 2.7, 4.2 |
| Werktagskauf | Offene Werktagsaufgaben werden in `b_flat_3` zu 64 %, in `b_flat_6` zu 41 % erledigt und bringen 7–10 Portionen je Woche; Samstag 1,6–2,9 | „verfallen fast immer“ gestrichen; Tabelle; Risiko von 1A höher bewertet; **E9** | 0, 1.4, 1.8, 2.2, 7 |
| Verbrauch (P3) | 0,54–0,73 je Mitglied werktags, 1,73–2,08 sonntags; 11–12 je Haushalt und Woche, p90 14, max 16 | „etwa 4 je Tag“ und „16 → 0“ berichtigt (der Fallen-Haushalt kaufte ab Tag 2 nichts mehr). „Aufgefüllt an den Tagen 6 und 13“ gilt in 0030 für den Stand c3; Fassung 2 hatte das auf 7bdc389 übertragen, 0030 selbst ist nicht falsch. Notschwelle 1B als etwa 4–5 Werktage Verbrauch (p90 3–4) eingeordnet; Messfehler (g) für `mini_7_tage` vermerkt | 1.4, 1.9, 2.2, 8 |
| Kette (P1, P2, P7) | Samstag fällt am Kiosk-Engpass mit Ausschluss aus, nicht an der Falle (1 von 19); kein Schlafbeginn mit Vorrat 0 und Hunger-Weckreiz nach Ladenschluss; Falle in 2 von 45 Läufen | Kette neu geschrieben; Sondenergebnisse und Grundlinie als Tabellen; Diagnose zusammengefasst | 1.8, 1.9, 1.10 |
| Samstagsfix | E-K und E-Ra senken ohne 1A den Samstagsverfall 86 → 8 | neuer Abschnitt 2.7 mit E10 (Ausschluss) und E11 (Wiedervorlage, Balance-Feld 5 min); Tests 4.1/11–14, 4.2/12, 4.2/15, Szenario 4.3 (C); Commits 2 und 3 vor 1A | 2.7, 4, 6, **E10, E11** |
| Mengen (E3) | 3 je Mitglied und Tag über 7 Tage ergab Ziel 46, fast das Vierfache des Wochenbedarfs; Fassung 2 sah darin zwei Gänge je Samstag | Mengenregel mit `extended_daily_portions_per_member` = 1 für Tage aus der Vorschau über die nächste Öffnung hinaus: Ziel 26, s1 18. Klargestellt: Der eingeschwungene Samstagskauf ist bei jedem Ziel etwa 12, das Ziel bestimmt nur den Puffer (26 ≈ ein Ausfall, 36 ≈ zwei, 46 ≈ drei); Zwischenstufe 36 als Option (d). α bleibt, greift ab etwa einem ausgefallenen Samstag (Fehlmenge über 24), bei jedem Ziel; Signatur `trigger`/`target`; Rückfall ohne Vorschau mit vollem Satz (`full_rate_days = cover`, abgeleitet ohne neues Feld); Zielbegründung von (a) ohne Kiosk-Argument | 2.2, 2.5, 2.6, **E12** |
| 1D | Verwerfungsgrund „Mi/Do leer“ fällt mit P3 | 1D neu bewertet: numerisch tragfähig, aber nur zufällig; weiter nicht empfohlen, als Option in E9 | 2.2, 2.3 |
| Kiosk | Ausverkauf 09–10 Uhr, reservierte Auslagen; mit 1A mehr Samstagskauf | Zielbestand 160 als bedingter Commit 4a mit festen Auslösern | 2.5, 4.6, 6, 7, **E13** |
| 2F (P7) | Kein Anwendungsfall in 45 Läufen | 2F nach Peters Regel gestrichen; Code, Test 4.2/12 (alt), Merker und Commit 4 (alt) entfernt; Rückfall-Bedingung; Messzeile | 0, 3.1–3.4, 4.2, 4.6, 6, **E14** |
| 1B ohne 2F | Fassung 2: „Hebel ist 2F, nie ohne 2F“; P7: Einkauf nach der Schicht bei Vorrat 0 in 7 von 17 Fällen zuerst | 1B wird ohne 2F gemessen; Rückfall 2F an Messung gebunden | 2.2, 2.3, **E14** |
| Abbruchkriterium 1B | „Samstag fällt in keinem Lauf aus“ ist unerreichbar (Basis 12,6 %, mit Fix 1,8 %) | fünf messbare Bedingungen mit fester Definition der Ausfallquote (je Haushalt und Samstag), Basis und Grenze 3 % | 2.3, 4.6, **E15** |
| Abnahmegrenzen | „≤ 1 verfallene je Haushaltswoche“ und „Vorrat 0 ≤ Stand vor #65“ schon in der Basis verletzt, außerhalb der Zielhaushalte durch Tagschlaf und Einpersonenhaushalte | Zielhaushalte absolut, übrige relativ zur Basis (Wochen > 1: 8, Vorrat-0-Tage: 32, verfallen 151 statt der Gesamtsumme 640, die 1A über die Zielhaushalte senkt); neue Zeilen für Samstag | 2.1, 4.6, **E16** |
| P6 | 4 Fälle, alle derselbe Pendler mit Vorrat 0; `must_leave` mit voller Geduld | als Symptom eingeordnet, Folge-Issue; Zeile Hunger in der Schicht angepasst; Risiko 12 | 1.5, 1.8, 3.1, 4.6, 7, **E17** |
| Weitere Befunde | Tagschlaf, Planstrafe Morgenroutine, `tv.watch`, Imbiss gegen Fernsehen | Folge-Issues | 2.7, 3.2, **E18** |
| Szenario-Tests | Mit 1A ohne 1B gibt es bei Vorrat 0 bis Samstag keinen Einkauf; E-2 aus Fassung 2 hing an 2F | 4.3 neu: (A) Woche mit s1 und Samstagskauf, (B) Falle mit 2A, Hunger nur berichtet, mit 1B zugesichert, (C) Samstag mit blockiertem Kiosk | 4.3 |
| Hash, Snapshots | E10/E11 wirken auf alle Haushalte, auch werktags | Snapshot-Änderung möglich und zu begründen; drei neue Balance-Felder | 5 |
| Commit-Plan | Commit 0 erledigt; Samstag vor 1A; 2F weg | 0 erledigt, 1 Refactoring, 2 E10, 3 E11, 4 1A + E12 + s1 (4a E13 bedingt), 5 2A + Abbruchkriterium, 6 1B bedingt, 7 Snapshots, 8 E6, 9 Doku | 6 |
| Notiz | Inhalt | Samstag, Mengenregel, 2F-Begründung, Zusatz zu 0030 (Stand c3 gegen 7bdc389, keine Berichtigung) | 8 |
| Entscheidungen | E1–E8 entschieden | 9.1 mit Stand je Entscheidung; 9.2 neu E9–E18 | 9 |

**Nicht geändert:** 1.1–1.3, 1.6, 1.7, 2.4, 2A (3.2), E5, E6, Abschnitte 10 und 11.

### 12.2 Review 2 (adversarial, nach Fassung 3)

**Grundlage:**

- Stichproben der Diagnose am Code des Worktrees (9875a00) und an den Traces.
- Neue Wegwerf-Läufe im Export `m105/diag/src` mit denselben Schaltern wie die Diagnose. Content danach zurückgesetzt und gegen den Worktree geprüft (`diff -rq` leer).
- Messläufe:
  - Sonde mit E-K + E-Ra (`EXP_KEEP=1 EXP_REWAKE=5 EXP_REWAKE_ASSIGNED=1`, Binary `m105/bin/diag4`), Ausgabe `m105/diag/r2_probe_kr`, Auswertung `r2_ana_probe_kr.txt` gegen `r2_ana_probe_base.txt`;
  - JSON-Reports mit demselben Schalter über die neu gebaute CLI `m105/bin/r2_cli`. Ohne Schalter ist sie byte-gleich zu `m105/base` (geprüft an `mini14_1`). Ausgabe `r2_json_kr` (Messszenarien) und `r2_json_kr_orig` (Original), Auswertung `r2_json_kr.txt`;
  - E-K + E-Ra + Zielbestand 160 (`r2_content_s160`, `--content`), Ausgaben `r2_json_kr_s160` und `r2_v_keep_rewake5a_s160` (Diagnose-Test).
- Hash-Abgleich Sonde gegen Report für die Variante: gleich (`ana_probe.py diag/r2_probe_kr diag/r2_json_kr`).
- Auswerter in `m105/diag/tools/`: `r2_open.py` (Samstagsaufgaben nach Herkunft, Ausgang und Tätigkeit beim Verfall), `r2_sold.py` (Ausverkauf je Wochentag), `r2_kiosk.py` (Vorrat-0-Tage, Kiosk-Einkaufskosten), `r2_ana_json.py`, `r2_runprobe.sh`, `r2_runall.sh`, `r2_runall_content.sh`.

**Geprüft und bestätigt:**

- Code-Belege der Diagnose:
  - `LOG_TOP` 5 (`ai.rs:156`);
  - Untätig-Zweig mit `IDLE_MINUTES` 10–60 (`ai.rs:3043–3054`, `scheduler.rs:133`);
  - Planstrafen 60/20/5 (`ai.rs:110–113`, Anwendung `ai.rs:2408–2418`);
  - Reservierung bis Ankunft + 5 min, Übergang in die Belegung beim Start (`reservations.rs:1–23`);
  - `select_object` überspringt reservierte Slots (`tasks.rs:505–520`);
  - `ABORT_PENALTY` 1000 für 2 h (`tasks.rs:38–45`);
  - `may_take`, `reassign` mit `someone_left` und `MIN_REMAINING_MINUTES` 30, `wake_member`, `wake_for` (`household.rs:441–465`, `1253–1311`, `1636–1694`);
  - Morgenroutine ohne `shop`, Freizeit `Open` (`day_plan.rs:446–447`, `604–631`);
  - `tv.watch` `Priority(20)` (`interactions.ron:152–163`, `events.rs:362–367`);
  - Zielbestand 80 (`businesses.ron:35`).
- Die Schalter im Export entsprechen E10 (a) und E11 (a) im Entwurf: `someone_left` immer wahr, `may_take` und `wake_for` lassen Ausgeschlossene bei `Open` zu; Deckel nach dem Zufallszug, nur bei `Assigned` und `may_take`.
- Traces: `mini` Seed 7 Tag 6 (`b_flat_6`, 08:07 Einkauf −12,81 mit Planstrafe 20, Weg 3,9, Dringlichkeit 0,50; 09:03 reserviert) und `last_300` Seed 1 Tag 13 (07:39 `bed.sleep` 63,87, Energie 1,4, Schlaf über das Fenster) stimmen mit `v_base` bzw. `trace_last300_1.txt` überein.
- Ausfallquote nach `satfail.py`: Basis 22 von 174, E-Ra + E-K 3 von 171.

**Befunde und Änderungen:**

| Punkt | Befund | Beleg | Änderung | Abschnitt |
| --- | --- | --- | --- | --- |
| Fix allein | E-K + E-Ra beseitigen ohne 1A die gemessene Falle: Hunger < 5 über 240 min 4 → 0, Energie < 10 über 120 min 2 → 0, P1-Zustand 3 620 → 0 min, Vorrat-0-Tage 47 → 3 (Ziel 15 → 1, übrige 32 → 2), Sonntagmorgen leer 8 → 1, P5 10 → 0, Hunger < 5 beim Aufbruch 4 → 0. `mini_7_tage` 36/36 grün | `r2_ana_probe_kr.txt`, `r2_json_kr.txt` | Kurzfassung; 2.7 „Weitere Wirkung“; E9 neu gefasst: 1A trägt nur noch die Zeile „verfallen ≤ 1 je Haushaltswoche“ in den Zielhaushalten | 0, 2.3, 2.7, **E9** |
| Verschiebung auf den Bestand | Der Fix verlängert den Ausverkauf samstags um 39 % (4 100 → 5 710 min, max 55 → 75, 8 von 198 Kiosk-Samstagen über 55). Die Grenze aus 4.6 und der Auslöser von 4a reißen schon vor 1A | `r2_sold.py` auf `base` und `r2_json_kr` | E13 neu: Zielbestand 160 als Commit 3a vor 1A; Risiko 2 ergänzt | 2.7, 4.6, 6, 7, **E13** |
| Fix + 160 | Ausverkauf 0; verpasste Samstagsfristen 15 von 2 290 (0,7 %); verfallene Samstagsaufgaben 4; Folgekäufe samstags 230 → 8; Ausfallquote Zielhaushalte 4 von 190; Kiosk-Einkaufskosten +0,5 % (alle Tage), +2,4 % (samstags); verfallen gesamt 585 (Rauschen) | `r2_v_keep_rewake5a_s160` (`summ.py`, `satfail.py`, `r2_open.py`), `r2_kiosk.py` | Zahlen in 1.10, 2.3 (E15), 2.7, E13 | 1.10, 2.3, 2.7 |
| Rest nach dem Fix | Alle verfallenen Samstagsaufgaben nach dem Fix (8 bzw. 4 mit 160) sind offene Nachmittagsaufgaben, bei denen beim Verfall mindestens ein Mitglied, meist alle verfügbaren, im 7–8-h-Tagschlaf liegt. Der Fix verschiebt den Ausfall also nicht auf einen neuen Mechanismus; übrig bleibt der bekannte Tagschlaf | `r2_open.py` | E18 (1) erweitert; Risiko 11 | 1.10, 7, **E18** |
| 2A | Nach dem Fix in 45 Läufen kein Anwendungsfall (P1-Zustand 0 min, keine Strähne). Dieselbe Logik hat 2F gestrichen | `r2_ana_probe_kr.txt` (d), (c) | Neue Frage **E19**: 2A bedingt an M2 nach 1A; Vorarbeiten aus Commit 1 in Commit 5 verschoben | 0, 6, 9 |
| Messpunkt nach dem Fix | Der Plan maß nach Commit 2/3 nur die Samstagszeilen; die relativen Grenzen in E16 bezogen sich auf 9875a00. Nach dem Fix erwartet sind übrige Vorrat-0-Tage 0–2 (Grenze 32) und übrige verfallene 85–87 (Grenze 151). Diese Grenzen hätten einen Rückschritt durch 1A verdeckt | `r2_kiosk.py`, `summ_all.txt` | Messpunkte M0/M1/M2; M1 volle Tabelle mit Halt bei Abweichung; E16 relativ zu M1 | 4.6, 6, **E16** |
| Folgekauf-Zeile | „Folgekauf am Samstag verfallen ≤ 2 Seeds“ hätte schon mit dem Fix allein den Rand erreicht (5 verfallene, 1 davon in einem Zielhaushalt, alle im Tagschlaf). Sie prüfte damit den Tagschlaf statt α | `r2_open.py`, Sonde (b) | Zeile nur für die Zielhaushalte | 4.6 |
| „Nicht schlechter“ ohne Toleranz | Schlaf 14,757 → 14,754 h, Hunger-Minimum 18,1 → 17,9, Verkäufer-Schichten < 95 % 164 → 177 schon durch den Fix allein, im Rauschen | `r2_json_kr.txt` gegen `ana_base.txt` | Neue Frage **E20** mit Toleranzen; Risiko 14 | 4.6, 7, **E20** |
| Snapshots | `tagesablaeufe_drei_bewohner` ist ein `insta`-Test im normalen Testlauf; ein eigener Snapshot-Commit am Ende ließe die Commits 2–5 rot | `crates/city_sim/tests/tagesablauf.rs:177–191`, frühere Commits mit `.snap` im selben Commit | Snapshots im jeweils ändernden Commit; Commit 7 entfällt | 6 |
| E11, Reichweite | Gemessen war der Deckel nur für `Groceries`; der Entwurf nennt jede zugewiesene Haushaltsaufgabe | Diff `ai.rs` im Export | Hinweis in 2.7; Tafel über `ohne_geld` prüfen | 2.7, 6 |
| Laufzeit E11 | +0,8 % Entscheidungen über 45 Läufe (957 946 → 965 740) | Sonde | Erwartung in 2.7, 4.6, 6 | 2.7, 4.6 |
| Kiosk-Auslage | `kiosk_display` bietet auch Werkzeug und Ersatzteile an, nicht nur Imbiss und Einkauf | `objects.ron:230` | 1.10 berichtigt | 1.10 |
| Diagnose: `b_flat_5` | In `v_base` verfiel samstags in `b_flat_5` **1** Aufgabe, nicht 2. Damit stimmt die Summe je Wohnung (86) mit der Gesamtzahl überein. Die offene Abweichung 87/86 in `diagnose.md` Abschnitt 5 ist damit geklärt | Zählung nach Instanz (Lauf, Tag, Haushalt, Herkunft, seit) | nur hier vermerkt; `diagnose.md` unverändert | – |
| Messhorizont | Die 14-Tage-Läufe schneiden späte Episoden ab. Basis über 28 Tage: Falle wieder auf Seeds 30, 33 (Tag 21–22). Fix + 160 über 28 Tage: keine Verletzung, 1 Vorrat-0-Tag. Fix ohne 160, Seed 34: Vorrat 0 an Tag 14–15, Hunger < 10 über 120 min an Tag 16. Unter 1A kommt ein leerer Vorrat nach einem Ausfall erst etwa 8 Tage später | `r2_long`, `tools/r2_long.py` | „beseitigt“ relativiert; M1/M2 mit `mini` 28 Tage; E19 und E15 über beide Läufe | 0, 2.7, 4.6, **E19** |
| Toleranz bei kleinen Zählern | Mit Fix + 160 `last_300` S2–6: Bäcker-Schichten < 95 % 1 → 3, Pendler 4 → 8. Eine reine +10-%-Grenze wäre an M1 rot | `r2_ana_json.py` (Verletzungen aus dem Messverzeichnis) | E20 mit Boden: max(c4 · 1,1; c4 + 5) | 4.6, **E20** |
| Halt an M1, eigener PR | „Halt bei deutlicher Abweichung“ war unbestimmt; „Commits 2–3a als eigener PR“ stand als neue Entscheidung im Commit-Plan | – | Halt an Grenzen aus 4.6 gebunden; eigener PR als Option (a′) in E9 | 6, **E9** |
| Peter-Fragen | E14 folgt aus Peters eigener Regel zu E4. E17 und E18 sind beide „Folge-Issue ja/nein“ | – | E14 als Bestätigung markiert; E17 und E18 zu einer Frage gebündelt; neu E19, E20 | 9 |
| Umfang | Ohne 2A (E19 b) wird der PR deutlich kleiner | Schätzung | Umfang nach Varianten | 6 |

**Nicht widerlegt, aber offen:**

- Die Mehrlast aus 1A am Samstag (etwa +20 Portionen je Viertel, mehr Aufgaben im Nenner) ist nur [Rechnung]. Sie ist erst nach Commit 4 messbar (M2).
- Werte aus Wegwerf-Schaltern sind Erwartungswerte. M1 misst den gebauten Code und ersetzt sie.
- Die Kiosk-Bilanz mit 160 ist nur über die Einkaufskosten belegt. Den Erlös aus Haushaltskäufen weist der Report nicht aus; der Test `walk_in_covers_wages_and_goods` entscheidet.
- `ohne_geld` (3 Seeds): Hunger-Minimum 13,1/14,7 → 10,0/12,0 mit dem Fix. Das ist zu wenig für einen Befund und wird an M1 berichtet.

**Nicht geändert:** 1.1–1.9 (außer 1.10), 2.2, 2.4, 2.5, 2.6, 3 (bis auf den Hinweis am Anfang), 4.1–4.5, 5, 8, Abschnitte 10, 11 und 12.1. In 2.1 ist nur die Hungerzeile ergänzt. `diagnose.md` ist unverändert.

## 13. Entscheidungen Peter zu Fassung 3.1 (2026-12-17)

- Samstag: E10 (a) E-K, E11 (a) E-Ra, E13 (b′) Zielbestand `groceries` 160 als eigener Content-Commit 3a vor 1A.
- E9 (a): 1A im selben PR nach 2–3a, Mengen E12 (a) Ziel 26, Startvorrat 18. E19 (b): 2A nur, wenn M2 (14 und 28 Tage) P1-Zustand oder Hunger-/Energie-Strähne zeigt, sonst Folge-Issue. 1B nur nach E15. 2F gestrichen (E14).
- E15 (a), E16 (a), E20 (a) wie empfohlen. E17/E18: ein Folge-Issue (angelegt).

## 14. Entscheidung Peter zum Halt an M2 (E20)

Beide Grenzverletzungen an M2 gelten als Rauschen: Verkäufer-Schichten < 95 % in mini 14 Tage 183 statt höchstens 180,4 und Hunger-Minimum mini7 17,592 statt mindestens 17,594. Die Kontroll-Seeds 37–108 stützen das (344 → 324). Die Grenzen werden je Lauf gewertet und auf eine Nachkommastelle gerundet. 2A (E19) und 1B (E15) werden nicht gebaut. Weiter: Folge-Issue „kein Schlaf ohne Ausweg“, CriticalNeeds in last_300 (E6), Notiz 0032, volles Gate, Reviews, PR.
