# 0011 – Bewohner-Generierung und stabile IDs

- **Status:** angenommen
- **Datum:** 2026-12-14
- **Phase:** 1 (M1, Aufgabe 1.10, Issue #13)
- **Ergänzt durch:** 0031 (`ContractId` nach demselben Schema), 0046
  (`workplace_place` statt Raumart), 0050 (Spieler-Agent), 0098 (neue Mieter im Lauf)

## Kontext

Notiz 0010 legt fest, wo die Möblierung und die Belegung eines Viertels
stehen. Offen blieb, wie daraus Objekte, Haushalte und Bewohner mit IDs
werden. An der `AgentId` hängen der `AgentRng`, die Persönlichkeit und die
Tagespläne; an der `ObjectId` später Zustand und Verschleiß im Speicherstand.

Eine laufende Nummer in Dateireihenfolge wäre einfach. Aber ein neues Bett
oder ein neuer Mitbewohner würde alle folgenden IDs verschieben: Andere
Bewohner bekämen eine neue Persönlichkeit, und Speicherstände würden auf
falsche Objekte zeigen.

## Entscheidung

- **IDs aus Schlüsseln:** `object_id`, `household_id` und `resident_id` in
  `city_sim::population` hashen einen stabilen Schlüssel mit FNV-1a, je Art in
  einem eigenen Namensraum:
  - Objekt: `"{viertel}/{objekt-id}"`
  - Haushalt: `"{viertel}/{wohnung}"`
  - Bewohner: `"{viertel}/{wohnung}/{index in der Belegung}"`

  Das oberste Bit ist immer gesetzt (`GENERATED_ID_BIT`). Von Hand vergebene
  IDs (Tests, Last-Agenten in `city_headless`) liegen darunter und können nicht
  kollidieren. Eine Kollision zweier generierter IDs ist ein Fehler
  (`PopulationError::IdCollision`), kein stilles Umnummerieren.
- **Was stabil bleibt:**
  - **IDs:** Ein neues Objekt, ein neuer Haushalt oder ein angehängter
    Bewohner ändert keine andere ID (`adding_content_keeps_other_ids`,
    `new_household_keeps_other_ids`). Wer einen Bewohner mitten in die Liste
    einfügt, verschiebt die IDs der Bewohner dahinter in derselben Wohnung,
    sonst nichts.
  - **Identitäten:** Ein neues Objekt oder ein angehängter Bewohner ändert
    keine andere Identität. Ein neuer oder entfernter Haushalt kann aber die
    Familiennamen späterer Haushalte ändern, weil Familiennamen gegen die
    vorherigen Haushalte eindeutig gezogen werden. Für Speicherstände zählen
    die IDs; die Identität steht dort ohnehin mit drin.
  - Umbenennen einer Wohnung oder eines Objekts ändert dessen IDs. Das ist die
    bekannte Regel „IDs nie ohne Migration umbenennen“.
- **Identität aus eigenen RNG-Strömen:**
  - Je Haushalt ein Strom für den Familiennamen. Familiennamen sind im Viertel
    garantiert eindeutig, solange die Liste reicht: Ist der gezogene Name
    vergeben, nimmt der Haushalt den nächsten freien in der Liste
    (Haushalte in Dateireihenfolge).
  - Je Bewohner ein Strom für Geschlecht, Vorname (im Haushalt möglichst
    eindeutig) und Alter aus `RoleDef::age_range`.
  - Der `AgentRng` wird nicht berührt.
- **Namenslisten in `content/names.ron`:** Vornamen je Geschlecht und
  Familiennamen. Reihenfolge und Länge gehören zum Content und bestimmen die
  Namen.
- **Arbeitsort:** Der Ort im Viertel mit der Raumart `workplace_kind` und der
  kleinsten `PlaceId`. Fehlt er, ist das ein Fehler.
- **Ortswissen:**
  - `KnownPlaces.home` ist der erste Raum der Wohnung; über die Einheit kennt
    die Aktionswahl die ganze Wohnung.
  - Der Arbeitsort steht wie bisher in `Role`.
  - Neu ist `KnownPlaces.permanent` für die Läden der eigenen Straße, die nie
    aus `recent` verdrängt werden. Die Straße ist die Adresse ohne
    Hausnummer. Als Laden gilt jede Einheit der Art `Shop` und jede Einheit
    mit einem öffentlichen Raum mit Öffnungszeiten.
- **Atomar:** `SimWorld::populate_district` plant alles vorab und prüft IDs,
  Rollen und Objekttypen. Erst danach wird gespawnt; bei einem Fehler bleibt
  die Welt unverändert. Ein Viertel wird nur einmal bevölkert.
- **Spieler und leere Wohnungen** bekommen Möbel, aber keinen Agenten. Der
  Spieler-Agent kommt mit M4.

## Alternativen

- **Laufende Nummer nach Sortierung:** lesbar (`agent#7`), aber nicht stabil
  bei Content-Änderungen. Verworfen.
- **IDs ausdrücklich im Content:** stabil, aber jede Person und jedes Objekt
  bräuchte eine von Hand gepflegte Nummer. Bei 147 Objekten ist das
  fehleranfällig. Verworfen.
- **Zufällige IDs aus dem Seed:** hängen vom Seed ab, Speicherstände wären
  nicht zwischen Seeds übertragbar, und Tests könnten IDs nicht vorhersagen.
  Verworfen.

## Folgen

- IDs sind groß und unleserlich (`agent#2362577990`). Monitor und Logs zeigen
  deshalb den Namen aus `Identity`.
- Der Speicherstand (4.10) kann Objekte und Bewohner über ihre ID
  wiederfinden, solange niemand Schlüssel umbenennt.
- `city_headless` und `city_monitor` erzeugen die Welt aus `mini.ron`.
  `--agents N` fügt nur noch anonyme Last-Agenten hinzu.
- **Gelöst in #30 (Notiz 0012):** Im bevölkerten Viertel legen sich Beschäftigte
  direkt nach der Schicht für 7–8 h schlafen, wachen nachts auf und schlafen
  im Nachtblock noch einmal 7–8 h. Ab dem zweiten Tag kommen die Verkäufer
  deshalb gegen 10:10 statt 08:00, ein Bäcker gegen 07:55 statt 05:00.
  `bed.sleep` trägt den Tag `rest`, den auch Freizeit- und Abendblöcke
  erlauben, und Schlaf wird vom Arbeitsblock nicht unterbrochen. Das gehört
  zur Aktionswahl bzw. zu den Tagesplänen, nicht zur Generierung. Seit Notiz
  0012 endet Schlaf rechtzeitig vor der nächsten Schicht.
