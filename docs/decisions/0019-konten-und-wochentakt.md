# 0019 – Konten, Geld und Wochentakt

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 2a (M2, Aufgabe 2.4, Issue #50)
- **Ergänzt durch:** 0025 (Kasse und Preise), 0027 (Startguthaben je Wohnung),
  0031 (#55: Miete, Wohnkostenanteil), 0045 (Lohnausfall bei Krankheit), 0063 (Lohn
  des Spielers), 0070 (Spieler ohne Wohnung)

## Kontext

Ab M2 fließt Geld: Löhne, Renten und Sozialleistung, später Einkäufe (2.3),
Lieferungen (2.5) und Mieten (2.9). Der Projektplan verlangt, dass die
Geldmenge im Viertel jederzeit prüfbar ist: Sie ändert sich nur um
protokollierte Ströme zur Außenwelt. Die offenen Fragen dazu stehen im
M2-Überblick (#61, Abschnitt 3); dort gilt jeweils die Empfehlung. Für dieses
Issue sind das die Fragen 2 (Haushalt oder Person), 3 (Geldtyp und Rundung),
4 (Eigentümer als Konten), 10 (Betriebe besitzen ihr Gebäude),
14 (Zuflüsse vor Abbuchungen), 15 (erste Fälligkeit) und 23 (`balance.ron`).

## Entscheidung

**Geld**
- `city_core::Money` ist ein Betrag in ganzen Cent (`i64`), keine
  Fließkommazahl. Anteile (Säumnisgebühr, Mietminderung) entstehen nur über
  `Money::fraction` und die Kurzformen `Money::percent` und `Money::basis_points`
  und werden **kaufmännisch** gerundet: ab einem halben Cent vom Nullpunkt weg (0,5 → 1, −0,5 → −1). Die
  Regel ist fest im Code, nicht im Profil.
- `RoleDef::weekly_wage` bleibt eine Ganzzahl in Euro (`u32`) in `roles.ron`;
  `RoleDef::weekly_income` rechnet in Cent um. Die Beträge stehen nur dort.
- In `balance.ron` stehen Beträge in Cent.

**Konten** (`city_sim::economy::Ledger`, nach `AccountId` sortiert)
- Arten: Haushaltskasse (`HouseholdId`), Betrieb (`<viertel>/<ladeneinheit>`,
  z. B. `mini/bakery`), NPC-Eigentümer (`<viertel>/<owner>` aus
  `BuildingDef::owner`), Person (`AgentId`). Personenkonten sind angelegt,
  werden in M2 aber nicht eröffnet (Frage 2).
- Die Schlüssel tragen das Viertel, damit Kopien (`copy_district`) eigene,
  unabhängige Betriebe und Eigentümer haben.
- Jede Ladeneinheit (`UnitKind::Shop`) ist ein Betrieb, auch ohne Personal
  (Maklerbüro). Alle Räume der Einheit gehören zu seinem Konto.
- Betriebe und Eigentümer sind getrennte Konten, auch wenn ein Betrieb sein
  Gebäude besitzt (`bakery_owner` neben `mini/bakery`, Frage 10).
- Gebäude mit `owner: "city"` gehören zur Außenwelt und bekommen kein Konto.
- Nur Betriebe dürfen ins Minus. Für alle anderen Konten lehnt die Buchung
  einen zu niedrigen Stand mit `BookingError::InsufficientFunds` ab.
- Startguthaben je Kontoart aus `balance.ron`; negative Werte lehnt die
  Validierung ab.

**Außenwelt und Buchung**
- Die Außenwelt hat kein Konto. Zu- und Abflüsse werden je `FlowCategory`
  summiert (Lohn Pendeljob, Rente, Sozialleistung, Großhandel, Versorger,
  Wegzug, Laufkundschaft). Kontostände, Startguthaben, diese Summen und die
  Daueraufträge gehen in den Zustands-Hash.
- `Ledger::transfer` ist die einzige Buchungsfunktion: Konto → Konto, Außenwelt
  → Konto oder Konto → Außenwelt. Sie prüft erst alles und übernimmt dann; eine
  abgelehnte Buchung ändert nichts. Damit gilt immer
  `Σ Konten − Σ Startguthaben = Σ Zuflüsse − Σ Abflüsse`.
- `economy::post` bucht und protokolliert in den Ringpuffer `Bookings`
  (4096 Einträge, auch abgelehnte). Er liegt wie `TaskEvents` außerhalb von
  Hash und Speicherstand. Kennzahlen und Erhaltungsprüfung lesen die Summen im
  Kontenbuch, nicht den Puffer.
- Zieht der letzte Bewohner eines Haushalts aus, geht das Restguthaben als
  Abfluss „Wegzug“ hinaus; das Konto bleibt mit Stand null stehen. Minimum
  und Median der Haushaltskassen im Report zählen nur bestehende Haushalte.

**Vertrag** (`city_core::rules`, angehängt)
- `Condition::MoneyAtLeast(Money)` prüft die Haushaltskasse des Akteurs (ohne
  Kasse: nur bei Betrag ≤ 0 erfüllt), bei der Aktionswahl und beim Start.
- `Effect::TransferMoney { from, to, amount }` mit `MoneyParty`
  (`ActorHousehold`, `ObjectBusiness`, `OutsideWorld(kategorie)`) bucht beim
  Abschluss der Interaktion. Reicht das Geld nicht, wird die Buchung abgelehnt;
  den Abbruch „Geld reicht nicht“ bringt 2.3.
- Geldkosten-Term der Aktionswahl: `40 · (1 + 0,5 · Sparsamkeit) ·
  min(Preis / Kasse, 1)` mit Preis = Summe der `TransferMoney` aus der
  Haushaltskasse. Ohne Preis ist er 0; heute hat keine Interaktion einen Preis.
  *Nachtrag:* Preise gibt es seit Notiz 0025.

**Wochentakt** Montag 08:00 (vorhandener Wochentakt in `PERIODIC_TICKS`)
- Alles geht in die Haushaltskasse (Frage 2).
- Erst alle Zuflüsse, dann alle Abbuchungen (Frage 14):
  1. je Haushalt nach `HouseholdId`, darin je Mitglied nach `AgentId`: Lohn
     vom Betrieb des Arbeitsorts; liegt der Arbeitsort in keinem Betrieb
     (Pendler), aus der Außenwelt. Rollen mit `income: Pension` (Rentner)
     bekommen Rente aus der Außenwelt. Ein Lohn ohne Arbeitsort ist ungültiger
     Content.
  2. danach die Sozialleistung des Haushalts. Regel: Liegt das Wocheneinkommen
     unter `income_threshold_per_member` × Mitglieder, stockt die Stadt bis
     `basic_need_per_member` × Mitglieder auf. Den Wohnkostenanteil ergänzt 2.9
     (Frage 1).
  3. alle Daueraufträge (`StandingOrders`) nach ID. Miete (2.9) baut darauf
     auf.
- Erste Zahlung an Tag 7 (`first_payment_week: 1`, Frage 15). Das
  Startguthaben deckt die erste Woche.

**`balance.ron`** (Frage 23)
- Legt Schema und Loader in `city_content` an (`BalanceDef`). Jedes spätere
  Issue ergänzt einen eigenen Abschnitt als Feld mit `#[serde(default)]`
  (Außentemperatur 2.7, Verschleiß 2.8, Miete 2.9 …). Fehlt die Datei, gelten
  die Standardwerte, wie bei `objects.ron`. Auch die Strukturen innerhalb
  eines Abschnitts tragen `#[serde(default)]` auf Containerebene, damit ein
  teilweise angegebener Abschnitt lädt.

**Szenario-Erwartung** `MoneyConservation`
- Am Ende jedes Spieltags: Die Geldmenge darf sich nur um die Außenwelt-Ströme
  des Tages ändern, auf den Cent genau. Ein Verstoß nennt Tag und Betrag ohne
  Gegenbuchung. Aktiv in `mini_7_tage`.

## Alternativen

- **Fließkomma-Geld:** Rundungsfehler würden die Erhaltung auf den Cent
  unmöglich machen. Verworfen.
- **Außenwelt als Konto:** Ein Konto mit unbegrenztem Minus verschleiert die
  Ströme; die Summen je Kategorie braucht der Report ohnehin. Verworfen.
- **Erhaltungsprüfung über den Ringpuffer:** Der Puffer ist ein Debug-Datum
  außerhalb des Zustands und verdrängt bei voller Kapazität die ältesten
  Einträge. Ob er zwischen zwei Prüfungen überläuft, hängt von Viertelgröße
  und Buchungsaufkommen ab (Einkäufe ab 2.3); eine Prüfung auf den Cent darf
  davon nicht abhängen. Verworfen; geprüft wird über die gehashten Summen.
- **Rente aus „kein Arbeitsort, aber Lohn“ ableiten:** implizit und
  fehleranfällig. Stattdessen `RoleDef::income` (`Wage` oder `Pension`).
- **Sozialleistung als Pauschale ab Schwelle:** erzeugt eine Kante, an der ein
  Euro mehr Lohn weniger Geld bedeutet. Verworfen zugunsten der Aufstockung.
- **Erste Zahlung an Tag 0:** Lohn und Miete am Starttag sind unplausibel und
  belasten arme Haushalte sofort. Verworfen (Frage 15).

## Folgen

- Der Zustands-Hash ändert sich gegenüber M1, weil das Kontenbuch eingeht;
  das Verhalten der Bewohner bleibt gleich (Snapshots unverändert, Geldkosten
  ohne Preise 0).
- `mini_7_tage` endet vor dem ersten Zahltag. Den Zahltag prüft der Test
  `money_conservation_reports_day_and_amount` (8 Tage); dauerhaft sichert ihn
  `mini_56_tage` in 2.12.
- Die Geldmenge wächst strukturell (Pendlerlöhne, Renten, Sozialleistung),
  bis Einkäufe, Mieten und Wareneinkauf Geld binden oder abfließen lassen
  (Frage 13, Kalibrierung in 2.12).
- Testhilfe: Das Feature `test-hooks` von `city_sim` bietet eine absichtlich
  unausgeglichene Buchung für die Erhaltungsprüfung; normale Builds kennen sie
  nicht.

## Nachtrag: Miete und Wohnkostenanteil (Issue #55, 2026-12-24)

- **Miete ist kein Dauerauftrag.** Anders als oben unter „Wochentakt“ angekündigt, bucht
  sie ein eigener Schritt direkt nach dem Wochentakt (`rent_tick`). Ein Dauerauftrag
  zahlt alles oder nichts; die Miete lässt einen Rest in der Kasse, zahlt in
  Teilen und führt einen Rückstand (Notiz 0031).
- **Der Wohnkostenanteil** ist umgesetzt: eigene Buchung und eigener Strom
  „wohnkostenanteil“ nach dem Grundbedarf, `sozialleistung` bleibt der Grundbedarf.
- **Neue Kontoart** `RentDeposit`, ein Kautionskonto je Mietvertrag. Die Kaution ist
  Startguthaben, auch bei einem Vertrag, der erst im Lauf entsteht.
