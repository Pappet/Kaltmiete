# 0020 – Gebäude- und Content-Validator

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 2a (M2, Aufgabe 2.13, Issue #59)
- **Ergänzt durch:** 0023 (Heizquelle ist ein Fehler), 0025 (Waren-Tags), 0027
  (`household`), 0035 (Regeln 5 und 10 am Grundriss), 0046 (Tasks als Pflicht)

## Kontext

Der Projektplan nennt zwölf Regeln für den Gebäude-Validator („Gebäude-Validator:
Regeln“). Der Umsetzungsplan verlangt in M2 eine reduzierte Fassung für die
RON-Grundrisse, die in CI läuft. Positionen im Raum gibt es im MVP nicht
(Notiz 0010), Navmesh und Assets erst ab M3.

Einige Prüfungen gab es schon, aber nur fail-fast:

- `DistrictLayout::compile` prüft Erreichbarkeit von der Straße, Portale,
  doppelte IDs und Geometrie (Notiz 0006).
- `Registry::validate` prüft Wertebereiche, Bedürfnis-Verweise, Slots und die
  Querverweise der Möblierung und Haushalte (Notiz 0010).

Beide brechen beim ersten Fehler ab. Der Validator soll alle Verstöße mit
Regelnummer melden. Kommandozeile und CI nutzen ihn, später auch `city_import`,
der Editor und die Simulation.

## Entscheidung

- **Bibliothek in `city_content`** (`validator.rs`). Sie liefert einen
  `ValidationReport` aus `Finding`s mit Regel (`Rule`, Nummer wie im
  Projektplan; `Load` und `Schema` für Prüfungen ohne Nummer), Schweregrad,
  Bereich (Datei oder Viertel), ID und Meldung.
  - `validate_dir(root)` lädt nachsichtig (`ContentValidator`): Lade- und
    Strukturfehler werden Befunde. Auch fehlerhafte Viertel bleiben für die
    übrigen Regeln erhalten.
  - `validate_registry(&Registry)` prüft bereits geladenen Content.
- **Eine Prüfung, zwei Aufrufer.** Die Prüfungen aus `compile` und `validate`
  schreiben jetzt in eine Befundliste, mit der Regel am Prüfort.
  `compile_with_offset`, `validate` und `load_dir` geben wie bisher den
  **ersten** Befund als `ContentError` zurück. Der Validator nimmt alle.
- **Laden prüft keine der neuen Regeln.** Die Regeln 3, 4, 5 (Bindung), 7
  (Ergänzungen), 8, 9 und 12 sowie leere oder doppelte Objekt-Tags und
  Sonderschlüssel prüft nur der Validator. Test-Fixtures der Simulation dürfen
  unvollständige Wohnungen haben. Strenger wird `load_dir` nur um eine Datei:
  Ist `validation.ron` vorhanden, aber kein gültiges RON, bricht das Laden ab,
  wie bei `names.ron`.
- **Folgebefunde vermeiden:** Die Regeln 3, 4 und 8 sehen nur Portale, die im
  Ortsgraphen verbunden sind. Ein Portal, das Regel 2 ablehnt, zählt weder als
  Wohnungszugang noch als Straßenzugang eines Ladens. Regel 3 nimmt nur Räume,
  die im Layout zur geprüften Wohnung gehören; nach einer doppelten Raum-ID
  bleibt es beim Schema-Befund.
- **Regeln im MVP und ihre Auslegung:**
  - **Regel 1:** Jeder Ort ist von einer Straße aus über Portale erreichbar
    (Prüfung aus `compile`, ohne Zugangsregeln).
  - **Regel 2:** Ein Portal hat zwei bekannte, verschiedene Endpunkte und eine
    gültige Art. Dazu zählen Treppe zwischen Stockwerken, Tür und Durchgang im
    selben Stockwerk, Tram zur Außenwelt und eine gültige Position.
  - **Regel 3 (Festlegung 22 aus #61):** nur für Wohnungen. Ihre Räume hängen
    über Portale innerhalb der Wohnung zusammen. Genau ein Portal führt hinaus,
    und zwar in einen Raum einer Gemeinschaftseinheit (Treppenhaus) oder in
    eine Außenzone. Treppenhäuser mit Straße und Hof sind damit erlaubt.
  - **Regel 4:**
    - Die Pflichtobjekte einer Wohnung sind **Objekt-Tags**. `ObjectType`
      bekommt `tags`, die Liste steht in `content/validation.ron` mit
      Schweregrad je Tag.
    - Heutige Tags: `sleep_place` (Bett), `toilet`, `washing` (Dusche oder
      Wasserhahn), `cooking` (Herd), `water` (Wasserhahn) und `heating`.
    - `heating` ist eine **Warnung**, bis das Raumklima (2.7, #53) Heizquellen
      liefert. 2.7 stattet die Wohnungen aus und entfernt dann `severity:
      Warning`. Das passt zu Festlegung 31: eine Heizquelle je Wohnung.
      *Nachtrag:* Erledigt mit Notiz 0023, sie ist jetzt ein Fehler.
    - Für Ladenflächen gilt nach Festlegung 22 nicht Regel 3, sondern:
      mindestens ein öffentlicher Raum hat ein Portal zur Straße oder zum
      Gehweg. Alle Läden des Mini-Viertels öffnen auf den Gehweg.
  - **Regel 5 (reduziert):** Jeder Akteur-Slot einer Interaktion existiert am
    anbietenden Objekttyp (Prüfung aus `validate`). Zwei Akteure nutzen nie
    denselben Slot. Zur Bindung (`SlotBinding`): Eine Pflichtaufgabe
    (Interaktions-Tag in `duty_tags` einer Rolle) steht nicht nur auf
    Kunden-Slots, und eine Interaktion ohne Pflichtaufgabe nicht nur auf
    Personal-Slots. Personal und Kunde gemeinsam, etwa an der Kasse aus 2.2
    (#48), sind damit erlaubt.
  - **Regel 6:** Jeder Objekttyp der Möblierung existiert (aus `validate`).
  - **Regel 7:** Interaktionen nennen nur bekannte Bedürfnisse in Effekten und
    `wake_below` (aus `validate`). In `advertises` stehen Bedürfnisse oder die
    Sonderschlüssel aus `validation.ron` (`duty`, `travel`, seit Notiz 0027
      `household`). Weitere Verweise:
    - Objekttypen nennen nur bekannte Interaktionen.
    - Haushalte nennen nur bekannte Rollen.
    - Die `duty_tags` einer Rolle sind Tags einer Interaktion, seit #79 auch eines
      Tasks (`allowed_in`).
    - `staff_access` nennt einen Ort, eine Einheit oder ein Gebäude.
    - `workplace_kind` ist die Art eines Orts im kompilierten Layout, auch
      einer Außenzone (`street`, `sidewalk`, `courtyard`). Das ist dieselbe
      Quelle, aus der die Simulation den Arbeitsort wählt.
      Seit #54 gilt das nur für Rollen, die im Viertel jemand hat.
    - Gegenstands-Tags (`InventoryHasTag`, `ConsumeTag`) bleiben ungeprüft,
      bis 2.3 (#49) die Warentypen bringt. Tasks (#47) und Status-Effekte
      (#57) ergänzen ihre Verweise selbst.
      *Nachtrag:* Seit Notiz 0025 (#49) werden Waren-Tags geprüft
      (`InventoryHasTag`, `ConsumeTag`, `StoreGoods`), dazu die Regeln für
      `TakeGoods`, `PayForGoods`, `ReturnGoods` und die Laden-Bedingungen.
  - **Regel 8:** Betreiber ist im MVP die Einheit. Jeder Nachbar eines
    `StaffOnly`-Raums ist ein Raum derselben Einheit oder eine Außenzone. Ein
    eigener Personaleingang wie die Tür der Backstube zum Gehweg ist erlaubt.
    Gemeinsame Personalbereiche mehrerer Betriebe (`UnitKind::Staff`) gibt es
    noch nicht.
  - **Regel 9:** Ein Betrieb ist eine Ladeneinheit (`UnitKind::Shop`). Arbeitet
    eine Rolle dort (`workplace_kind` gleich der Art eines Raums der Einheit),
    bietet für jeden ihrer `duty_tags` ein Objekt der Einheit eine Interaktion
    mit diesem Tag an. Die Außenwelt ist kein Betrieb. Den Tag `tram` der
    Pendler bietet die Haltestelle an, nicht der Arbeitsplatz.
  - **Regel 12:** Kapazität × Mindestfläche je Person ≤ Fläche aus dem
    `GridRect`, nur für Räume. Außenzonen haben eine Pauschal-Kapazität. Der
    Faktor steht in `validation.ron` (1,0 m²; am engsten ist heute der Saal mit
    rund 1,9 m² je Person).
- **Eigene Datei `content/validation.ron`** statt eines Abschnitts in
  `balance.ron`: `balance.ron` legt 2.4 (#50) parallel an (Festlegung 23), und
  die Validator-Regeln sind kein Balancing. Spätere Issues ergänzen dort nur
  ihre eigenen Einträge, etwa Pflicht-Tags oder Sonderschlüssel. Die Liste der
  Pflicht-Tags ist nicht die Liste der Pflichtobjekte für Mietminderung
  (Festlegung 16 nimmt dort das Bett aus); #56 legt diese selbst fest. Die
  Datei ist für `load_dir` optional. Fehlt sie, warnt der Validator, dass die Regeln 4
  und 12 ungeprüft bleiben.
- **Kommandozeile und CI:** `city_headless --validate [--content DIR]` gibt alle
  Befunde auf stdout aus. Exit-Code 1 bei mindestens einem Fehler; Warnungen
  allein ergeben 0. In CI ist das der Schritt „Content-Validierung“ im Job
  „Simulation“.
- **Content-Befund behoben:** Der leeren Wohnung `c_flat_3` fehlte ein
  Schlafplatz. Sie bekommt das Bett `c_flat_3_bed_1`. Nach Festlegung 16 gehört
  die Möblierung im MVP dem Eigentümer. Sofa und Fernseher fehlen weiterhin.

## Alternativen

- **Validator neben `compile` und `validate` neu schreiben:** Das hätte jede
  Prüfung doppelt gegeben, mit dem Risiko, dass Laden und Validator
  auseinanderlaufen. Verworfen.
- **Alle Regeln schon beim Laden prüfen:** Dann laden Fixtures in den Tests von
  `city_sim` und `city_content` nicht mehr, etwa Wohnungen ohne Möbel. Auch
  Szenarien mit absichtlich kaputtem Content gingen nicht mehr. Verworfen.
- **Pflichtobjekte über Interaktions-Tags statt Objekt-Tags:** Wasser und
  Heizquelle sind Eigenschaften des Objekts, nicht einer Handlung. Verworfen.
- **Leere Wohnungen von Regel 4 ausnehmen:** Dann würde eine Wohnung ohne
  Toilette erst beim Einzug auffallen (M5). Verworfen.

## Folgen

- Die Hashes der Determinismus-Prüfung ändern sich einmalig durch das neue
  Bett in `c_flat_3`. Es steht in einem `HouseholdOnly`-Raum einer leeren
  Wohnung und wird nie benutzt.
- Die `insta`-Snapshots der Tagesabläufe ändern sich nicht.
- Neue Lader und Prüfungen gehören in `Registry::load_dir_collecting` bzw.
  `Registry::check`, nicht in die dünnen Hüllen `load_dir` und `validate`.
  Sonst sieht der Validator sie nicht.
- Was später geprüft werden muss:
  - **2.7 (#53):** Heizquelle mit Tag `heating` in jede Wohnung; `severity`
    entfernen.
  - **2.3 (#49):** Warentypen und Gegenstands-Tags als Verweise (Regel 7).
  - **#47 und #57:** Tasks und Status-Effekte als Verweise (Regel 7).
- Die Regeln 5 (Slot auf begehbarem Raster) und 10 (Platzierung) prüft der
  Validator erst mit 3.1 und 3.2 in M3. Regel 11 (Lizenzen) kommt mit den
  ersten fremden Assets.
  *Nachtrag:* Die Regeln 5 und 10 prüft seit Notiz 0035 `city_graybox::validate`,
  nicht `city_content`; `city_headless --validate` meldet beide Listen.
- `city_import` und der Editor rufen `validate_registry` bzw. `validate_dir`
  nach dem MVP auf.
