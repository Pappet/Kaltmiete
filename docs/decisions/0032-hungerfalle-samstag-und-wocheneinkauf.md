# 0032 – Hungerfalle: Samstagseinkauf, Wiedervorlage und Wocheneinkauf

- **Status:** angenommen
- **Datum:** 2026-12-17
- **Phase:** 2 (M2, Issue #105, umfasst #101 Vorschlag b; Folge von #65,
  PR #104)
- **Ändert:** 0027 (Ausschluss nach der Frist, Deckung ohne Werktagsfenster,
  Startvorrat, Kiosk-Bestand); **Bezug:** 0016 (Weckreiz, unverändert),
  0030 (Hungerfalle in `last_300`)

## Kontext

Notiz 0030 meldet eine Hungerfalle in `last_300`, Seed 1:

- Betroffen ist der Pendler aus `mini_5/b_flat_6`. Die Wohnung teilen sich
  eine Verkäuferin und ein Pendler.
- Er hat an den Tagen 11–14 Hunger 0 und an Tag 13 Energie 0.
- Das Gate blieb grün, weil `last_300` keine `CriticalNeeds` prüfte.

#101 meldet dazu verfallene Einkaufsaufgaben in denselben Haushalten.

**Betroffen sind nur zwei Wohnungen** in `mini`: `b_flat_6` (Verkäuferin
und Pendler) und `b_flat_3` (zwei Pendler). Nur dort hat an keinem Werktag
ein Mitglied ein Einkaufsfenster:

- Der Kiosk hat Mo–Sa 08:00–18:00 offen. Die letzte Startzeit der
  Einkaufsaufgabe ist 17:35.
- Pendler arbeiten bis 16:15–16:45 und sind ab 16:45–17:15 verfügbar.
  Bis 17:35 bleiben ihnen 20–50 min. Ein Fenster braucht 60 min.
- Die Verkäuferin steht von 08:00 bis 18:00 im Kiosk.
- Werktags ist ihre Aufgabe deshalb nach 0027 offen (`unreliable`), samstags
  dem Pendler zugewiesen, mit Ziel 16.

**Erste Lesart der Kette** (Entwurf, Fassung 2):

1. Der Samstagseinkauf ist zu klein.
2. Der Pendler schläft nach der Schicht über den letzten Einlass.
3. Er wacht hungrig auf, die Läden sind zu, der Vorrat ist leer.
4. `bed.sleep` wird bei Hunger unter 15 nicht angeboten (`wake_below`,
   Notiz 0016).
5. Ohne Essen und ohne Schlaf fallen Hunger und Energie über Tage.

Dazu passten drei Abhilfen: ein Wocheneinkauf (1A), ein Notkauf nach der
Schicht (1B) und zwei Regeln für den Schlaf (2A Weckreiz nur mit Ausweg,
2F erst essen, dann schlafen).

**Sonde vor der Umsetzung** (Commit 0, 9875a00, `probe_hunger_trap_105`,
`#[ignore]`):

- 45 Läufe auf dem Verhalten von 7bdc389: `mini` 14 Tage Seeds 1–36,
  `last_300` Seeds 1–6, `ohne_geld_14_tage` Seeds 1–3.
- Je Lauf war der Hash gleich dem Report, und es gab keine Überläufe.

| Punkt | Frage | Ergebnis |
| --- | --- | --- |
| P1 | Untätig mit Hunger ≤ 15, ohne Essens-Kandidat, Vorrat 0, Kiosk zu | nur `mini` Seed 7 (1 980 min) und `last_300` Seed 1 (1 640 min), beide `b_flat_6` |
| P2 | Warum fällt der Samstag aus? | Engpass am Kiosk und Ausschluss nach der Frist, in allen Haushalten. Die Falle erklärt 1 von 19 Ausfällen in `b_flat_6`. **Glied 1 widerlegt** |
| P3 | Verbrauch | 0,54–0,73 Portionen je Mitglied an Werktagen, 1,73–2,08 sonntags, 11–12 je Haushalt und Woche (Fassung 2: etwa 4 je Tag) |
| P5 | Pendler mit Vorrat 0 um 18:00 an Werktagen | 10 von rund 10 600 |
| P6 | Hunger unter 5 beim Aufbruch zur Schicht | 4, alle derselbe Pendler bei Vorrat 0 |
| P7 | Abend nach der Schicht | Mit Vorrat 0 gab es 17 Fälle, in 6 davon kam der Schlaf zuerst, immer mit Hunger ≥ 39. Kein Hunger-Weckreiz fiel in den Schlaf. **Glieder 2–3 widerlegt** |

Außerdem:

- Die Zielhaushalte lebten vor allem von **offenen Werktagsaufgaben**. Der
  Pendler erledigte sie nach der Schicht trotz zu kurzem Fenster:
  `b_flat_3` 64 %, `b_flat_6` 41 %. Das brachte 7–10 Portionen je Woche,
  der Samstag nur 1,6–2,9.
- Hunger unter 5 über 240 min kam in 2 von 45 Läufen vor, Energie unter 10
  über 120 min ebenso. Betroffen war immer der Pendler aus `b_flat_6` bei
  leerem Vorrat.

**Diagnose zum Samstag:**

- 313 von 2 439 zugewiesenen Samstagsfenstern verpassten die Frist,
  12,8 %. Der Entwurf zählte nach einer älteren Zählweise 323 (13,2 %).
- Die Zielhaushalte fielen an 22 von 174 Samstagen aus (12,6 %).
- Die Ursachen, gemeinsam:
  - **Kunden-Slots:** Der Kiosk hat zwei Auslagen mit je einem
    Kunden-Slot, geteilt mit Imbiss, Werkzeug und Ersatzteilen. Die
    Reservierung gilt für den ganzen Weg plus 5 min. In 188 Fällen waren
    beide reserviert.
  - **Ausverkauf:** `groceries` war zwischen 09:00 und 10:00 ausverkauft,
    bei Zielbestand 80 (40 Fälle).
  - **Warten:** Ohne wählbaren Kandidaten wartet ein Agent 10–60 min.
    Wird die Auslage frei, weckt ihn nichts.
  - **Ausschluss nach der Frist** (0027): Er galt auch für die offene
    Restzeit. Einpersonenhaushalte verfielen sofort. In `b_flat_6` blieb
    nur die arbeitende Verkäuferin übrig, und die Aufgabe verfiel um
    17:35.
- 86 Samstagsaufgaben verfielen.

**Die Kette ist also:**

- Werktagskäufe sind unzuverlässig, und der Samstag fällt am Kiosk aus.
- Fallen mehrere Werktage und ein Samstag aus, ist der Vorrat leer.
- Erst dann kommt die Falle aus Notiz 0016: Der Hunger liegt unter 15, es
  gibt keinen Schlaf, und der Imbiss verliert den Wurf meist gegen
  `tv.watch`.

Es gelten dieselben Randbedingungen wie in den Notizen 0021–0030:

- keine `HashMap`-Iteration;
- Zufall nur aus `AgentRng`;
- aller Zustand im Hash;
- der Ereignissprung liefert dasselbe wie der volle Lauf;
- Enum-Varianten nur angehängt.

## Entscheidung

### Peters Entscheidungen

Entwurf Fassung 2 (Abschnitt 11, 2026-12-17):

| # | Frage | Entscheidung |
| --- | --- | --- |
| E1 | Einkaufsregel | 1A fest (keine Aufgabe ohne Fenster, Deckung bis zum nächsten Fenstertag); 1B (Notkauf) nur nach Abbruchkriterium |
| E2 | Vorschau auf Fenstertage | technisch: aus den erzeugten Tagesplänen |
| E3 | Menge, Notschwelle, Startvorrat | α (Folgekauf samstags), Notschwelle unter einem Tagesbedarf, Startvorrat bis zum ersten Fenstertag (s1) |
| E4 | Ausweg aus der Falle | 2A und 2F; 2F entfällt, wenn P7 die Kette widerlegt |
| E5 | Geltungsbereich 2A | nur Hunger |
| E6 | `CriticalNeeds` in `last_300` | ja, nach grüner Messung |
| E7 | Notiz | eigene Notiz 0032 |
| E8 | verfallene Notkäufe | zählen mit |

Entwurf Fassung 3.1, nach Sonde und Diagnose (Abschnitt 13):

| # | Frage | Entscheidung |
| --- | --- | --- |
| E9 | Bleibt 1A, obwohl es den Werktagskanal nimmt? | (a) ja, im selben PR nach dem Samstagsfix |
| E10 | Nach verpasster Frist | (a) E-K: Die Aufgabe bleibt bis zur letzten Startzeit offen, auch für die Ausgeschlossene |
| E11 | Untätige Zuständige | (a) E-Ra: Wartezeit höchstens 5 min, nur bei zugewiesener Aufgabe |
| E12 | Menge der verlängerten Deckung | (a) Satz 1 je Mitglied und Tag über die nächste Öffnung hinaus: Ziel 26, Startvorrat 18 |
| E13 | Kiosk-Bestand | (b′) Zielbestand `groceries` 160 als eigener Content-Commit vor 1A |
| E14 | 1B ohne 2F messen | (a), 2F gestrichen |
| E15 | Abbruchkriterium 1B | (a) fünf messbare Bedingungen |
| E16 | Grenzen „verfallen ≤ 1 je Haushaltswoche“ und Vorrat-0-Tage | (a) Zielhaushalte absolut, übrige relativ zu M1 |
| E17/E18 | Frühstück vor der Schicht (P6), Tagschlaf und weitere Befunde | ein Folge-Issue (#106) |
| E19 | 2A | (b) nur, wenn M2 (14 und 28 Tage) einen Anwendungsfall zeigt, sonst Folge-Issue |
| E20 | Toleranz für „nicht schlechter“ | (a) Schlaf ≥ c4 − 0,02 h, Hunger-Minimum ≥ c4 − 0,5, Schichten unter 95 % je Rolle ≤ max(c4 · 1,1; c4 + 5) |

Am Messpunkt M2 (siehe Folgen) rissen zwei Grenzen aus E20. Peter hat
entschieden (Entwurf Abschnitt 14, 2026-12-17):

- Beide gelten als **Rauschen**:
  - Verkäufer-Schichten unter 95 % in `mini` 14 Tage: 183 statt höchstens
    180,4;
  - Hunger-Minimum `mini_7_tage`: 17,592 statt mindestens 17,594.
- Kontroll-Seeds 37–108 stützen das (siehe Folgen).
- Grenzen werden **je Lauf** gewertet (nicht je Teilspalte `last_300` S1 /
  S2–6) und **auf eine Nachkommastelle gerundet**.
  - Gerundet ist das Hunger-Minimum erfüllt (17,6 gegen 17,6).
  - Die Verkäufer-Zeile bleibt gerissen und ist durch die Entscheidung
    freigegeben.
- 2A (E19) und 1B (E15) werden nicht gebaut.

### Umgesetzt

**1. Nach verpasster Frist bleibt die Aufgabe offen (E10, 41bc6ec).**

- Der Ausschluss (`excluded`) nach verpasster Frist oder Abbruch sperrt nur
  noch die Neuverteilung (`best_candidate` in `reassign`).
- Findet `reassign` kein anderes Mitglied mit Fenster, wird die Aufgabe
  offen. Das gilt, solange bis zur letzten Startzeit mindestens
  `min_remaining_minutes` (Notiz 0048, `household`) bleiben, auch wenn
  alle Mitglieder ausgeschlossen sind. `someone_left` entfällt.
- `may_take` und `wake_for` übergehen den Ausschluss bei offener Aufgabe.
- Das setzt den Gedanken aus 0027 fort (Frist prüft zuerst die
  Erreichbarkeit): Der Ausschluss soll einen Haushalt nicht um den Einkauf
  bringen.
- Eine Abbruch-Schleife begrenzt der bestehende Abbruchmalus (1000 Punkte
  für 2 h auf denselben Task).

**2. Wiedervorlage untätiger Zuständiger (E11, 97480f5).**

- Bedingungen:
  - Ein Agent findet keinen wählbaren Kandidaten.
  - Ihm ist die Haushaltsaufgabe seines Haushalts zugewiesen (`Assigned`).
  - Er darf sie jetzt nehmen (`may_take`).
- Dann wird die Wartezeit auf `assigned_idle_recheck_minutes` gedeckelt:
  neues Feld in `HouseholdBalance`, 5 min, Prüfung > 0 und ≤ 60.
- Erst wird `random_minutes(IDLE_MINUTES)` gezogen, dann gedeckelt. Der
  `AgentRng` bleibt gleich, nur der Zeitpunkt der nächsten Entscheidung
  ändert sich.
- Das gilt für jede Art, also auch für die Tafel, aber nicht für offene
  Aufgaben.
- Zuständige vor einer belegten Auslage versuchen es nach ein paar Minuten
  wieder, statt bis zu einer Stunde zu warten.

**3. Zielbestand `groceries` am Kiosk 160 statt 80 (E13, 44b33cc).**

- Der Fix aus 1 und 2 allein verlängerte den Ausverkauf am Samstag:
  4 100 → 5 710 min in 45 Läufen, höchstens 55 → 75 min an einem Tag.
  Gemessen wurde mit Wegwerf-Schaltern.
- Mit 160 ist der Ausverkauf 0. Die Einkaufskosten des Kiosks steigen
  gegen die Basis um 0,64 % (M1).

**4. Wocheneinkauf ohne Werktagsfenster (1A, E12, s1; Vorarbeit ba2c0ab,
Umsetzung 34352f6).**

- **Vorschau (E2):** `days_to_window_day` sucht die Tage bis zum nächsten
  Fenstertag (1..=7).
  - Grundlage sind die erzeugten Tagespläne (`generate_day_plan`, rein)
    und die statischen Ortsfenster künftiger Tage (`static_place_windows`:
    Öffnung bis Schluss − letzter Einlass − Reserve).
  - Das Prädikat ist dasselbe wie in `best_candidate`.
- **Deckung `HouseholdDay::cover`** (`DayCover`: Art, Tage, Volltage,
  `wait`). Sie wird um 04:00 berechnet, an jedem Tag, und steht im
  `state_hash`:
  - Mit Fenster heute deckt die Aufgabe bis zum nächsten Fenstertag. Den
    vollen Satz gibt es nur bis zur nächsten Öffnung.
  - Ohne Fenster heute und mit einem Fenstertag in den nächsten 7 Tagen
    entsteht **keine Aufgabe**, weder um 04:00 noch spontan (`wait`).
  - Ohne Fenstertag in 7 Tagen gilt das Verhalten aus 0027: offene Aufgabe,
    Deckung `cover_days + open_extra_days`, voller Satz.
  - Der spontane Bedarf (`open_on_demand`) liest `cover` nur für dieselbe
    Art. Für eine andere Art (Rückfall Tafel → Kiosk) rechnet er die Menge
    wie vorher, prüft die Sperre aber selbst (`waits_for_window_day`): Hat
    heute kein Mitglied ein Fenster für diese Art und kommt ein Fenstertag,
    entsteht keine Aufgabe. Diese Lücke fand das Review; Test
    `food_bank_wait_blocks_kiosk_without_window`. In den ausgelieferten
    Szenarien trat der Fall nicht auf, die Läufe sind byte-gleich.
- **Mengenregel (E12):**
  - `trigger = daily_portions_per_member · n · full_rate_days +
    extended_daily_portions_per_member · n · (cover − full_rate_days)`,
    `target = trigger + reserve_per_member · n`.
  - Neues Feld `extended_daily_portions_per_member`: 1, Prüfung > 0 und
    ≤ `daily_portions_per_member`.
  - Begründung des Werts: Gemessen kochen die Zielhaushalte 0,8–0,9
    Portionen je Mitglied und Tag (p90 der Zwei-Wochen-Mittel 1,0).
  - Mit `full_rate_days == cover` ist das die Formel aus 0027.

  | Fall | Deckung | davon voller Satz | Auslöser | Ziel |
  | --- | --- | --- | --- | --- |
  | `b_flat_6` / `b_flat_3` samstags | 7 | 2 | 22 | 26 |
  | Startvorrat s1, Start Montag | 5 | 1 | 14 | 18 |
  | Haushalt mit täglichem Fenster | wie 0027 | alle | wie 0027 | wie 0027 |

- **Startvorrat s1:** Hat am Starttag kein Mitglied ein Fenster, kommt aber
  in 7 Tagen ein Fenstertag, ist der Startvorrat mindestens das Ziel bis
  dorthin. Für `b_flat_3` und `b_flat_6` ab Montag sind das 18 statt 12.
- **Im eingeschwungenen Zustand** kauft ein Zielhaushalt samstags etwa den
  Wochenverbrauch, gemessen im Mittel 13,3. Das Ziel 26 bestimmt nur den
  Puffer: Ein ausgefallener Samstag wird fast eine Woche überbrückt.

**5. `CriticalNeeds` in `last_300` (E6, da47e09).** Zwei Erwartungen kommen
dazu, Hygiene bleibt außen vor (#87):

- Hunger unter 5 höchstens 240 min am Stück (Zeile aus #105);
- Energie unter 10 höchstens 120 min (wie das Gate `mini_7_tage`).

### Nicht gebaut

- **2F (erst essen, dann schlafen), E4/E14:** Die Regel zielte auf den
  Schlaf über den letzten Einlass mit Hunger-Weckreiz danach. P7 fand
  dafür keinen Fall. Auch an M1 und M2 trat „Schlafbeginn mit Vorrat 0 und
  Hunger-Weckreiz nach dem letzten Einlass“ auf keinem Seed auf. Die
  Rückfallbedingung (≥ 2 Seeds) griff nicht.
- **2A (Weckreiz nur mit Ausweg), E19 (b):** 2A wäre nur gebaut worden,
  wenn an M2 eines davon auftritt:
  - der P1-Zustand: untätig mit Hunger ≤ 15, Vorrat 0, Kiosk zu;
  - eine Hunger-Strähne unter 5 über 240 min;
  - eine Energie-Strähne unter 10 über 120 min.

  Gemessen wurde in 45 Läufen à 14 Tage und 36 Läufen `mini` à 28 Tage. In
  allen war jeder der drei Werte 0 (Basis: 3 620 min, 4 und 2). 2A hätte
  also keinen Anwendungsfall. Die Regel „kein Schlaf ohne Ausweg“ geht in
  ein Folge-Issue (siehe Folgen).
- **1B (Notkauf), E15:** Alle fünf Bedingungen des Abbruchkriteriums gelten
  an M2:

  | Bedingung | Grenze | M2 |
  | --- | --- | --- |
  | Samstags-Ausfallquote der Zielhaushalte | ≤ 3 % | 0/396 (14 Tage), 0/288 (28 Tage) |
  | Ausfall an zwei Samstagen in Folge | 0 | 0 |
  | Vorrat-0-Tage in Zielhaushalten | ≤ 3 | 0 (14 und 28 Tage) |
  | leerer Vorrat vor dem ersten Samstag | nie | nie; kleinster Vorrat am Tagesende in Tag 1–5: `b_flat_6` 7, `b_flat_3` 10 |
  | Hunger unter 5 über 4 h in einem Zielhaushalt | 0 | 0 |

- Damit entfallen auch der Szenario-Test 4.3 B (Falle mit 2A und 1B),
  `TaskOrigin::Emergency` und `emergency_min_window_minutes`.

Keine neue Enum-Variante, keine neue Abhängigkeit. Neuer Zustand im Hash
ist nur `HouseholdDay::cover`. Zwei neue Balance-Felder; der Zielbestand
ist eine Zeile in `businesses.ron`.

## Alternativen

- **1D:** Deckung `cover_days + open_extra_days` (Ziel 22) ohne
  Mengenregel. Die Menge passt nur zufällig, weil der Satz 3 je Tag den
  Verbrauch dreifach überschätzt. Verworfen (E9 c).
- **Nur Samstagsfix und Kiosk, ohne 1A (E9 d):**
  - Gemessen an M1 sind Vorrat, Hunger und Energie schon in Ordnung.
  - Aber `b_flat_6` verfällt werktags weiter bis 5-mal je Woche, und
    werktags weckt eine Aufgabe, die niemand nehmen kann.
  - Die Zeile aus #101 bliebe rot. Verworfen.
- **1A + 1B fest (E9 b), 1C nur Notkauf:** 1B ist an M2 nicht nötig (E15).
  1C lässt die verfallenden Werktagsaufgaben stehen.
- **Mengen:** Satz 2 (Ziel 36, Puffer etwa zwei Samstage) bzw. Satz 3 aus
  Fassung 2 (Ziel 46, Puffer etwa drei). Sie binden Vorrat und Geld für
  einen Puffer, den die Messung nicht verlangt. Verworfen (E12 b, d).
- **Ausschluss:**
  - (b) nur Einpersonenhaushalte offen. Das hilft `b_flat_6` nicht, dort
    bleibt die Verkäuferin übrig.
  - (c) wie bisher. Verworfen (E10).
- **Wiedervorlage:**
  - (b) auch bei offenen Aufgaben: am Samstag fast gleich, aber alle
    Mitglieder entscheiden alle 5 min neu.
  - (c) gezielt bis zum Ablauf der Reservierung bzw. bis zur Lieferung:
    genauer, mehr Code, nicht gemessen.
  - (d) `tv.watch` an der Frist enden lassen.
  - (c) und (d) sind Verfeinerungen für später (#106).
- **Kiosk:**
  - (c) vier statt zwei Auslagen: verpasste Samstagsfristen nur 323 → 153
    (Diagnose, ohne 1A).
  - (d) Reservierung erst kurz vor der Ankunft: trifft die Ursache
    genauer, greift aber in die Reservierung aller Bewohner ein (#48,
    #65). Eigenes Thema (#106).
- **2A, 2B, 2C:**
  - 2B: Prädikat „Essen erreichbar“; Lücken bei Geld, Ausverkauf und
    Personal.
  - 2C: Schlaf mit Malus; schläft auch mit Essen, mehr Hunger-Episoden.
  - Ohne Anwendungsfall ist keine davon nötig. 2A bleibt die Option für
    das Folge-Issue.
- **2D und 2E:**
  - 2D: Notessen als Plan. Der Kiosk öffnet zum Schichtbeginn.
  - 2E: Notration oder Mitnahme. Braucht dasselbe Fenster wie 1B.
  - Verworfen.
- **Bäckerei ab 06:30** für das Frühstück der Pendler (P6) verschiebt die
  Kette: Verfall in `mini` 14 Tage 217 → 244. Gehört zu #106.

## Folgen

**Messpunkte** (Release; jeweils mit Sonde und JSON-Reports):

- **Basis M0** = 9875a00: Verhalten gleich 7bdc389, nur die Sonde dazu.
- **M1** = 44b33cc: Samstagsfix und Kiosk-Bestand.
- **M2** = 34352f6: dazu 1A.

Die Läufe:

- „45 Läufe“ sind `mini` 14 Tage Seeds 1–36, `last_300` Seeds 1–6 und
  `ohne_geld_14_tage` Seeds 1–3.
- Das Gate `mini_7_tage` läuft getrennt, Seeds 1–36.
- An M1 und M2 kommen 36 Läufe `mini` à 28 Tage dazu.

Gemessen wurde in Messkopien der Szenarien mit den beiden `CriticalNeeds`
aus E6; die Tages-Hashes waren gleich denen der Originale. Die
Zählweisen stehen in den Auswertern der Messung (`summ.py`, `ana_sat.py`,
`satfail.py`).

**Abnahme (Entwurf 4.6):**

| Kennzahl | Grenze | Basis | M1 | M2 |
| --- | --- | --- | --- | --- |
| Gate `mini_7_tage` (Seeds grün) | 36/36 | 36/36 | 35/36 (Seed 30, nur Hygiene #87) | 36/36 |
| `mini` 14 Tage grün (Messung) | – | 29/36 (Seed 7 Hunger und Energie, sonst Hygiene) | 29/36 (nur Hygiene) | 30/36 (nur Hygiene) |
| `last_300` / `ohne_geld` grün | alle | 6/6, 3/3 | 6/6, 3/3 | 6/6, 3/3 |
| rote Seeds ohne Hygiene | keine neuen | 2 | 0 | 0 |
| Hunger < 5 über 240 min | 0 | 4 | 0 | 0 |
| Energie < 10 über 120 min | 0 | 2 | 0 | 0 |
| Haushaltstage Vorrat 0, Zielhaushalte / übrige | ≤ 3 / ≤ M1 + 2 | 15 / 32 | 2 / 0 | 0 / 0 |
| Zeile aus #105: Vorrat 0 `mini_7_tage` / S1 / S2–6 / `mini` 14 | ≤ 6 / 3 / 10 / 16 | 9 / 7 / 22 / 18 | 0 / 1 / 1 / 0 | 0 / 0 / 0 / 0 |
| Vorrat 0 am Sonntagmorgen (`mini_7_tage`, Seeds) | ≤ 2 | 2 | 0 | 0 |
| verfallene Einkaufsaufgaben Zielhaushalte, höchstens je Haushaltswoche | ≤ 1 | 6 | 5 | 0 |
| verfallene Einkaufsaufgaben Zielhaushalte, Summe | – | 489 | 496 | 0 |
| verfallene Einkaufsaufgaben übrige | ≤ M1 + 20 % (104) | 151 | 87 | 97 |
| Haushaltswochen mit > 1 verfallenen, übrige | ≤ M1 + 2 (4) | 8 | 2 | 4 |
| Ausverkauf `groceries` samstags, Summe / höchstens je Tag | ≤ 55 min je Tag | 4 100 / 55 min | 0 / 0 | 0 / 0 |
| Pendler mit Hunger < 5 beim Aufbruch (P6) | berichten | 4 | 0 | 0 |
| Schlafbeginn mit Vorrat 0 und Hunger-Weckreiz nach dem letzten Einlass | < 2 Seeds | 0 | 0 | 0 |
| Entscheidungen (45 Sondenläufe) | ≤ +5 % | 957 946 | 963 038 (+0,53 %) | 962 269 (−0,08 %) |

- Die Zeile aus #105 zählte Haushaltstage mit Vorrat 0 im Stand c3 aus
  0030. Die Basis lag schon darüber.
- Die beiden Vorrat-0-Tage an M1 lagen in `b_flat_6`, `last_300` Seeds 1
  und 4, Tag 12. Beide Pendler gingen nach Feierabend zuerst schlafen,
  ohne Strähne.

**Samstag:**

| Kennzahl | Grenze | Basis | M1 | M2 |
| --- | --- | --- | --- | --- |
| verpasste Samstagsfristen | M1 ≤ 6 %, M2 ≤ M1 + 2 Punkte | 313 / 2 439 (12,8 %) | 11 / 2 290 (0,5 %) | 22 / 2 575 (0,9 %) |
| verfallene Samstagsaufgaben | M1 ≤ 15, M2 ≤ M1 + 5 | 86 | 3 | 0 |
| Ausfallquote Zielhaushalte (je Haushalt und Samstag) | ≤ 3 % | 22 / 174 (12,6 %) | 3 / 191 (1,6 %) | 0 / 396 (0 %) |
| Zielhaushalt an zwei Samstagen in Folge ausgefallen | 0 | 1 | 0 | 0 |
| Folgekauf samstags verfallen, Zielhaushalte | ≤ 2 Seeds | 0 | 0 | 0 |

- An M2 hat jeder Samstag der Zielhaushalte eine Aufgabe (396 von 396).
- Gekauft werden im Mittel 13,3 Portionen, höchstens 21. Am ersten Samstag
  sind es im Mittel 14,8.
- Es gab 12 Folgekäufe, alle erledigt.
- Die 3 Ausfälle an M1 waren spontane Nachmittagsaufgaben. Mit 1A wird
  daraus eine zugewiesene Morgenaufgabe.

**„Nicht schlechter“ (E20, c4 = Stand nach #65, gleich der Basis):**

| Kennzahl | Grenze | Basis | M1 | M2 |
| --- | --- | --- | --- | --- |
| Schlaf je Bewohner und Tag, `mini_7_tage` (h) | ≥ 14,737 | 14,757 | 14,759 | 14,756 |
| Schlaf `mini` 14 / `last_300` S1 / S2–6 / `ohne_geld` | ≥ c4 − 0,02 | 14,765 / 14,763 / 14,765 / 14,792 | 14,771 / 14,777 / 14,768 / 14,781 | 14,772 / 14,765 / 14,769 / 14,787 |
| Hunger-Minimum, Mittel der Läufe, `mini_7_tage` | ≥ 17,6 (gerundet) | 18,094 | 17,778 | **17,592** (gerundet 17,6, erfüllt) |
| Hunger-Minimum `mini` 14 Tage | ≥ 15,2 | 15,688 | 15,8 | 15,700 |
| Hunger-Minimum `last_300`, je Lauf | ≥ 8,6 | 9,076 | 8,932 | 10,738 |
| Hunger-Minimum `ohne_geld` (berichtet) | – | 14,68 | 14,22 | 13,44 |
| kleinstes Hunger-Minimum `mini_7_tage` | – | 7,3 | 7,3 | 7,2 |
| Schichten < 95 %, Verkäufer `mini_7_tage` | ≤ 84,7 | 77 | 71 | 81 |
| Schichten < 95 %, Verkäufer `mini` 14 Tage | ≤ 180,4 | 164 | 174 | **183** (gerissen, als Rauschen freigegeben) |
| Schichten < 95 %, `last_300` je Lauf, Verkäufer / Pendler / Bäcker | ≤ 292,6 / 10 / 6 | 266 / 5 / 1 | 256 / 8 / 3 | 258 / 10 / 1 |
| Schichten < 95 %, `mini_7_tage` Bäcker / Pendler | ≤ 6 / 7 | 1 / 2 | 0 / 2 | 2 / 3 |
| Schichten < 95 %, `mini` 14 Tage Bäcker / Pendler | ≤ 6 / 12 | 1 / 7 | 0 / 3 | 3 / 3 |
| kleinster Schichtanteil je Rolle, je Lauf | nicht schlechter | Bäcker 93–94, Pendler 94, Verkäufer 90–92 % | gleich | gleich |

Das Hunger-Minimum ist gewertet als Mittel der Lauf-Minima über alle
Rollen, wie der Bezugswert 18,1 im Entwurf; eine Wertung je Rolle gibt es
nicht.

**Rauschprüfung** (Seeds 37–108, `mini` 14 Tage, M1 gegen M2):

- Verkäufer-Schichten unter 95 %: 344 → 324, also gesunken.
- Die Samstage des Verkäufers aus `b_flat_6` gingen 39 → 34. Auf den Seeds
  1–36 waren es 15 → 22.
- Den Samstagseinkauf macht immer der Pendler, nicht der Verkäufer.
- Hunger-Minimum über Tag 1–7: 17,383 → 17,316.
- Zwischen den Seed-Mengen schwankt schon der M1-Wert um 0,4 (17,78
  gegen 17,38).

**28 Tage** (`mini`, Seeds 1–36):

| Kennzahl | Basis | M1 | M2 |
| --- | --- | --- | --- |
| Haushaltstage Vorrat 0 | 35 | 1 (Zielhaushalt, Tag 15–28) | 0 |
| Hunger- und Energie-Verletzungen | 14 | 0 | 0 |
| Ausverkauf `groceries` | 3 055 min (höchstens 55 je Tag) | 0 | 0 |
| P1-Zustand, Strähnen | – | – | 0 min, 0, 0 |
| Samstags-Ausfallquote Zielhaushalte | – | – | 0 / 288 |
| verpasste Samstagsfristen | – | – | 17 / 1 878 (0,9 %) |

**Erste Woche, s1 gegen s0** (Vorrat am Tagesende, Mittel / kleinster;
`mini_7_tage` Seeds 1–36 und `last_300` Seeds 1–6):

| Haushalt | s1 Tag 1 | s1 Tag 5 | s0 Tag 1 | s0 Tag 5 | Tag 6 (beide) |
| --- | --- | --- | --- | --- | --- |
| `b_flat_6` | 16,9 / 15 | 11,5 / 7 | 10,9 / 9 | 5,5 / 1 | ≈ 25,5 |
| `b_flat_3` | 16,9 / 16 | 11,6 / 10 | 10,9 / 10 | 5,6 / 4 | ≈ 25,5 |

Auch mit s0 gab es keinen Vorrat-0-Tag. Der Vorrat im Tagesverlauf ist
nicht gemessen.

**Hygiene (#87), getrennt ausgewiesen:**

- Verletzungen über die 45 Läufe: 18 → 19 → 24 (`last_300` S2–6 10 → 15).
- `mini_7_tage` hatte an M1 einen roten Seed: Seed 30, Bäcker an Tag 7 im
  Schlaf. An M2 ist es keiner.
- Die Ursache liegt außerhalb von #105 (#87).

**Laufzeit** (`last_300` Seed 1, 14 Tage, im Wechsel; der Target-Ordner
war mit einem anderen Arbeitsstand geteilt):

- M1: Basis 21,0 / 19,9 / 20,5 s gegen 20,4 / 20,2 / 22,3 s.
- M2: M1 18,45 / 18,65 / 18,77 s gegen 18,43 / 18,14 / 18,38 s.
- Beides liegt im Rauschen.

**Merge von main (#107, Mängel 2.8a):**

- #107 ändert nur die hash-Zeilen.
- Nach dem Merge sind diese Ausgaben ohne hash-Zeilen Byte für Byte gleich
  zu M2:
  - CSV `mini_7_tage` (7 Tage) und `last_300` (14 Tage), Seeds 1–3;
  - JSON `mini` 28 Tage, Seeds 1–36.
- Die Tabellen oben gelten damit auch für den Stand nach dem Merge.

**Hashes** (Release, Seed 1):

- `mini_7_tage` Tag 1–7:
  - Basis `8711b89878fb8ccb` / `543acb3ce6557de6` / `d912daf267b902b4` /
    `2ec46b43418e2abd` / `9ff80a395b4f0f70` / `af75849d28339b9a` /
    `2ce1b062f8d0879f` (gleich c4 in 0030);
  - M2 `d6a77540d5b43a32` / `75ed7bc4cd1c5150` / `8bdd180764acf8a9` /
    `c59bedffe0025b4c` / `ed039718d407096e` / `e747cd738812eb3f` /
    `b24fc73dfb4fb85a`;
  - nach dem Merge `7a24aa565d09e818` / `a3e1fdd779f1c9bf` /
    `6d380fcead1ecdcb` / `d0e6b3bd4b66fe52` / `6d59fd836aba490d` /
    `bba299e7b5f901d8` / `629762d40a6b7965`.
- `last_300` Tag 13/14:
  - Basis `6ebe9080cbeb973e` / `9f18ac5ba921112e`;
  - M2 `cad1fe52884115af` / `ef4709c1cfd39719`;
  - nach dem Merge `44bb577f5aac3d0a` / `4a3ee87ea0c5d8a0`.
  - Alle 4 Erwartungen sind erfüllt.
- Der letzte Wechsel kommt allein aus dem neuen Hash-Format von #107.

**Snapshots** (`tagesablaeufe_drei_bewohner`): Nur 1A (34352f6) ändert sie,
bei Bäcker und Rentner.

- **Erste Abweichung, Montag 07:05:** Vorher legte `b_flat_3` dort eine
  spontane Aufgabe an (Ziel 16).
  - Sie weckte einen ruhenden Pendler.
  - Seine zusätzliche Entscheidung (nur `work.commuter_shift`, untätig)
    verbrauchte einen Zug aus dem `AgentRng`.
  - Mit 1A gibt es die Aufgabe werktags nicht, und der Zug entfällt.
- **Folge, Dienstag 06:49:** Der Pendler aus `b_flat_6` wählt `food.cook`
  (9,25) statt `bakery.breakfast` (19,20).
  - Dem Bäcker fehlt um 07:02 der Kunde.
  - Der Rentner hängt über die Bäckerei daran.
- E10, E11 und der Kiosk-Bestand ändern die Snapshots nicht.

**Tests:**

- Haushalt (`household/tests.rs`):
  - `daily_window_household_keeps_cover_days`;
  - `window_day_preview_matches_plan`;
  - `weekday_without_window_creates_no_chore` (Rot-Probe: ohne die Sperre
    in `open_on_demand` rot);
  - `window_day_covers_until_next_window_day`;
  - `no_window_day_in_a_week_falls_back_to_open_chore`;
  - `state_hash_covers_window_fields`;
  - `event_jump_equals_full_run_over_a_week_without_window`;
  - `start_pantry_covers_until_first_window_day`;
  - `working_household_week_with_saturday_shop` (4.3 A, Rot-Probe: ohne 1A
    rot);
  - Frist: `missed_deadline_opens_chore_for_excluded_member` (ersetzt
    `expired_when_no_one_available`, das die alte Regel festschrieb),
    `reopened_chore_expires_at_last_start`,
    `missed_deadline_still_reassigns_first`,
    `saturday_chore_stays_open_for_commuter_beside_working_shopkeeper`,
    `reopened_chore_after_abort_respects_abort_penalty`.
  - Rot-Probe mit der alten Regel: Vier der fünf Frist-Tests sind rot.
    `missed_deadline_still_reassigns_first` bleibt grün und sichert die
    Neutralität.
- Aktionswahl:
  - `idle_assigned_member_rechecks_within_cap`: Deckel mit Gegenproben,
    ausgelieferter Wert unter `IDLE_MINUTES.0`; Rot-Probe mit Deckel 60;
  - `event_jump_equals_full_run_over_missed_deadline`;
  - `saturday_shop_survives_blocked_kiosk` (4.3 C, Seeds 1–3, 7, 12;
    Rot-Probe ohne E10 und E11: Seed 7 verfällt um 17:35).
- Wächter `staff_uses_no_customer_slot_outside_customer_hours`: ohne die
  Sperre aus 0030 weiter rot (Seed 4, Tag 2, 07:38).
- Balance: Befunde der beiden neuen Felder in `balance.rs`.
- Startbestand `initial_stock_fills_displays_to_target`: angepasst auf
  2 × 80 (Ziel 160).
- `city_headless`:
  - `load_scenario_has_ten_districts` prüft beide `CriticalNeeds` in
    `last_300` (Rot-Probe mit 241 min: rot).
  - Der Schlangentest läuft 4 Tage mit `business_closings(3)`, weil Seed 1
    erst am Donnerstag Kunden beim Ladenschluss hinausführt.
  - `household_metrics_in_csv` prüft die Aufgabenzeilen über 4 Tage.
  - Beides ist Folge von 1A: Werktags entstehen weniger Aufgaben.
- `city_monitor`: `gantt_links_tasks_and_decisions` läuft aus demselben
  Grund bis Donnerstag statt bis Mittwoch (0f4f4aa). Er war seit 34352f6
  rot und fiel erst im vollen Gate auf.

**Abweichungen vom Entwurf:**

- `extended_daily_portions_per_member` kam schon mit Commit 1 (ba2c0ab),
  ohne Aufrufer und byte-gleich, statt mit Commit 4.
- Szenario-Test 4.3 B entfällt mit 2A und 1B.
- Der Deckel aus E11 gilt auch für die Tafel. Die Wegwerf-Schalter galten
  nur für den Einkauf. Daher weicht `ohne_geld` ab Tag 2 von den
  Schaltermessungen ab. Tafel erledigt: 18 an allen Messpunkten.
- s0 ist nur am Tagesende gemessen.
- Die Zählweise der verpassten Samstagsfristen ergibt in der Basis 313
  statt 323 wie im Entwurf. Verglichen wird mit demselben Zähler.

**Berichtigung zu 44b33cc.** Die Commit-Nachricht schreibt der Basis
„5 710 Minuten Ausverkauf, Fenster bis 75 Minuten“ zu. Richtig ist:

- In der Basis waren es 4 100 min, höchstens 55 min an einem Tag.
- 5 710 und 75 gelten für den Samstagsfix (E10 + E11) mit Zielbestand 80,
  gemessen mit den Wegwerf-Schaltern.
- Der Kommentar in `content/businesses.ron` ist richtig.

**Lehre: Sonde vor Umsetzung.**

- Fassung 2 des Entwurfs stützte die Kette auf Rechnung und einzelne
  Traces. Gebaut hätte sie 1A, 1B, 2A und 2F.
- Die Sonde (Commit 0) widerlegte zwei Glieder:
  - Der Samstag fiel am Kiosk aus, nicht an der Falle.
  - Ein Schlaf über den Einlass mit Hunger-Weckreiz danach kam nicht vor.
- Die Diagnose fand den Engpass am Kiosk und die Ausschlussregel.
- Danach reichten Samstagsfix, Kiosk-Bestand und 1A. 2F, 2A und 1B
  entfielen nach vorher festgelegten, messbaren Bedingungen. Das sind nach
  der Schätzung des Entwurfs etwa 120–170 Zeilen Produktionscode und
  400–550 Zeilen Tests weniger.
- Zwei Regeln haben sich bewährt:
  - eine Sonde mit Hash-Abgleich auf dem Stand vor der Änderung;
  - Messpunkte mit festen Grenzen und einer Halt-Regel zwischen den
    Etappen.
- Die Grenzen brauchen Toleranzen und eine Kontrollmenge an Seeds. Sonst
  macht Rauschen jede Verhaltensänderung rot (E20, Halt an M2).

**Offene Punkte:**

*Nachtrag:* #106 und #108 hat Peter am 2027-01-01 als überholt geschlossen. Nicht gebaut und
entfallen sind 2A, das Ende von `tv.watch` an der Frist und die kürzere Reservierung der
Auslage. Taucht das Problem wieder auf, kommt ein neues Issue.

- **Folge-Issue „kein Schlaf ohne Ausweg“ (2A, Notiz 0016, #108):**
  - An M2 gibt es keinen Anwendungsfall.
  - Wieder relevant wird es, wenn Vorrat da ist, aber nicht nutzbar, z. B.
    bei Ausfällen von Herd oder Kühlschrank aus #54, oder wenn ein
    Haushalt wieder auf Tage ohne Vorrat kommt.
- **#106 (E17/E18):** Frühstück vor der Schicht (P6). Weitere Punkte:
  - Tagschlaf ab Mittag, den der Weckruf nicht erreicht. Daher kommen
    die verfallenen Werktagsaufgaben in `a_flat_4`.
  - Planstrafe in der Vorlaufzeit der Morgenroutine.
  - `tv.watch` über die Frist.
  - Reservierung einer Auslage für den ganzen Weg.
- **Imbiss gegen Fernsehen (E18, Punkt 4):** In der Falle verliert der
  Imbiss den Wurf gegen `tv.watch` (Gewichtung im Wurf, #65). Als
  Nachtrag in #106 aufgenommen.
- **Werte auf der Grenze an M2:**
  - Haushaltswochen mit > 1 verfallenen in den übrigen Haushalten: 4 (Grenze
    4), vor allem `a_flat_4` (Tagschlaf);
  - Pendler-Schichten unter 95 % in `last_300`: 10 (Grenze 10).
  - Bei weiteren Änderungen beobachten.
- **Hygiene (#87):** 24 Verletzungen über die 45 Läufe, getrennt
  ausgewiesen.
- **Haushalte ohne Fenstertag in einer Woche** behalten das Verhalten aus
  0027. In `mini` hat jede Wohnung mindestens samstags ein Fenster; der
  Rückfall ist nur im Test `no_window_day_in_a_week_falls_back_to_open_chore`
  belegt.
