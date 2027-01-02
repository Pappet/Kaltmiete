# Viertel-Lebenssimulation in Rust/Bevy – Projektplan 2.0

Dec 7, 2026 · @Peter

## Vision und Leitprinzipien

Ziel ist ein dichtes, vollständig begehbares Stadtviertel mit 150 bis 300 Bewohnern, in dem jeder Bewohner einen eigenen Alltag lebt und der Spieler sich vom mittellosen Mieter zum Vermieter mehrerer Häuser hocharbeitet. Die Simulation ist das Produkt; die First-Person-Darstellung ist ihr Fenster.

### Zielbild für Version 1.0

- **Ein Viertel mit Charakter statt einer anonymen Stadt:** 25 bis 40 Gebäude auf rund 250 m × 200 m, alle begehbar: 15 bis 25 Mietshäuser mit 3 bis 8 Wohnungen und teils Ladenflächen im Erdgeschoss, 8 bis 12 Betriebe (Bäckerei, Kiosk, kleiner Supermarkt, Eckkneipe, Café, Waschsalon, Trödelladen, Handwerksbetrieb, Maklerbüro), dazu Gemeinschaftsorte (Tafel im Gemeindezentrum, Notunterkunft, Hinterhöfe, Tram-Haltestelle).
- **Wiedererkennbarkeit:** Jedes Gebäude hat Namen, Eigentümer, Geschichte und Zustand. Der Spieler kennt nach einigen Spieltagen die Nachbarn, die Wirtin und den Hausmeister.
- **Bewohner mit Alltag:** Wohnung, Haushalt, Rolle (Arbeit im Viertel, Pendeljob in der Außenwelt, Ruhestand, arbeitslos), Bedürfnisse, Status-Effekte, Beziehungen und ein Tagesplan nach Wochentag, Wetter und Ereignissen.
- **Außenwelt als Abstraktion:** Arbeitsplätze, Schulen, Behörden und Großhandel außerhalb des Viertels sind abstrakte Orte. Bewohner erreichen sie mit der Tram; dort laufen sie rein abstrakt weiter.
- **Lebendige Wirtschaft:** Löhne, Mieten, Einkäufe, Reparaturen und Immobilienkäufe sind echte Geldflüsse zwischen simulierten Akteuren.
- **Spieler-Loop:** Überleben als Mieter, Geld verdienen, sparen, ein heruntergekommenes Haus kaufen, renovieren, einrichten, vermieten, weitere Häuser erwerben (siehe Spieler-Erlebnis).
- **Die Welt läuft weiter:** Wer abends in die Bäckerei kommt, findet leere Regale; wer die Heizung seiner Mieter nicht repariert, verliert sie.

### Leitprinzipien

1. **Simulation zuerst, Darstellung danach.** Die Simulations-Crates kennen weder Fenster noch Meshes noch Kamera. Sie laufen headless, schneller als Echtzeit und sind ohne Grafik testbar.
2. **Vertrag gleich, Ausführung asymmetrisch.** Bedingungen, Slot-Reservierungen, benötigte Gegenstände und Tags, Dauergrenzen und Effekte einer Interaktion sind in `city_sim` für Spieler und NPCs zu 100 % identisch. Die Ausführung darf sich unterscheiden: NPCs lösen Interaktionen über Dauer und Animation auf; der Spieler erledigt Routine- und Handwerksaktionen aktiv über direkte Eingaben oder lässt sie automatisch ablaufen. Das Ergebnis des Spielers ist immer ein Punkt innerhalb der vom Vertrag erlaubten Grenzen (siehe Smart Objects).
3. **Datengetrieben statt fest verdrahtet.** Rollen, Objekte, Interaktionen, Tasks, Status-Effekte, Verschleißprofile, Zeitpläne und Bedürfnisse liegen als RON-Dateien vor. Neue Inhalte erfordern keinen neuen Rust-Code.
4. **Erweiterbar ohne Breaking Changes.** Jede API wird so entworfen, dass spätere Systeme andocken können, ohne bestehende Schnittstellen zu brechen.
5. **Deterministisch.** Gleicher Seed und gleiche Eingaben ergeben denselben Verlauf. Das ermöglicht Replays, Regressionstests und reproduzierbare Fehlerberichte.
6. **Jede Entscheidung ist erklärbar.** Für jede Aktion eines NPC lässt sich nachvollziehen, welche Alternativen es gab und warum diese gewann.
7. **Klein, aber tief.** Lieber 30 Gebäude, die man bis zur Heizung im Keller kennt, als 300 austauschbare Fassaden.
8. **Tools sind Teil des Produkts.** Monitor, Editoren und Validatoren entstehen parallel zur Simulation, nicht nachträglich.
9. **Jede Phase endet sichtbar.** Kein Meilenstein besteht nur aus unsichtbarer Infrastruktur.

### Nicht-Ziele für Version 1.0

- **Kein demografischer Lebenszyklus:** kein Altern, keine Geburten, keine Todesfälle. Dynamisches Ein- und Ausziehen von Mietern gibt es dagegen ausdrücklich: Haushalte ziehen aus der Außenwelt zu und verlassen das Viertel wieder.
- Kein Multiplayer.
- Kein simulierter Fahrzeugverkehr. Autos sind Kulisse auf festen Bahnen; die Tram ist ein Smart Object mit fester Fahrzeit zur Außenwelt.
- Keine prozedural generierte Stadt. Das Viertel wird im Viertelplaner von Hand angelegt; Bewohner, Wohnungsausstattung und Startzustände werden generiert.
- Kein Neubau und kein Abriss. Gebäude werden gekauft, renoviert und eingerichtet, aber nicht in ihrer Grundstruktur verändert.
- Keine Polizei- oder Justizsimulation. Regelverstöße haben lokale, regelbasierte Folgen (Mahnung, Kündigung, Hausverbot, Geldstrafe per Brief).
- Keine Gewalt, keine steuerbaren Fahrzeuge, keine Börse oder Finanzspekulation.
- Keine Modding-Schnittstelle für Rust-Code. Die RON-Daten sind aber so aufgebaut, dass Inhalts-Mods später möglich sind.
- Keine frei formulierten KI-Dialoge. Gespräche sind Interaktionen mit Effekten; LLM-gestützte Gespräche bleiben eine Option für Phase 6.

## Spieler-Erlebnis, Überlebens- und Immobilien-Loop

Der Spieler beginnt als mittelloser Mieter in einer heruntergekommenen Wohnung, bestreitet seinen Alltag in First-Person und arbeitet sich über Jobs, Gelegenheitsarbeit, Pfandsammeln und Handel zum Eigentümer und Vermieter mehrerer Häuser hoch. Das Spielgefühl orientiert sich an Obenseuer: Alltag mit Reibung, Verfall, der Arbeit macht, und Mieter, die echte Bewohner der Simulation sind.

### Perspektive

- **First-Person** ist die primäre Perspektive. Sie passt zu engen Wohnungen, Kellern und Treppenhäusern, macht Interaktionen unmittelbar und spart den Aufwand für Third-Person-Kamerakollision und eine voll animierte Spielerfigur.
- Sichtbar sind die Hände und der gehaltene Gegenstand. Interaktionen laufen über ein Fadenkreuz mit Kontexthinweis; bei mehreren Möglichkeiten öffnet sich ein Radialmenü.
- Die **freie Beobachterkamera** bleibt als zweiter Modus. In diesem Modus steuert die NPC-AI den Spieler-Agenten im Autopiloten.

### Kern-Loop eines Tages

1. **Aufwachen:** Bedürfnisse, Status-Effekte, Termine, offene Rechnungen und Nachrichten (Mahnungen, Mängelmeldungen, Bewerbungen) erscheinen im HUD und auf dem Telefon.
2. **Grundversorgung:** essen, trinken, Toilette, waschen; jede dieser Handlungen braucht funktionierende Objekte und Vorräte.
3. **Geld verdienen:** feste Stelle, Pendeljob, Gelegenheitsarbeit, Pfand sammeln oder Handel.
4. **Investieren und instand halten:** einkaufen, reparieren, renovieren, einrichten; als Vermieter Mängel beheben und Mieter auswählen.
5. **Abend:** Freizeit, Kneipe, Nachbarn treffen.
6. **Schlafen:** Zeitraffer bis zum Morgen; der Tagesrückblick zeigt Einnahmen, Ausgaben, Begegnungen und Ereignisse im Viertel.

### Progression

| Stufe | Situation | Ziel der Stufe |
| --- | --- | --- |
| 1 – Überleben | Mieter einer Bruchbude, kaum Geld, keine feste Stelle | Miete pünktlich zahlen, Grundbedürfnisse sichern, erste Gelegenheitsjobs |
| 2 – Fuß fassen | Feste Stelle oder Pendeljob, Ersparnisse, eigene Wohnung repariert und eingerichtet | Eigenkapital für den ersten Hauskauf ansparen (etwa 25 % des Kaufpreises), Ruf im Viertel aufbauen |
| 3 – Erstes Haus | Kauf eines heruntergekommenen kleinen Mietshauses mit 3 bis 4 Wohnungen per Bankkredit | Haus renovieren, Heizung und Sanitär instand setzen, erste Wohnungen vermieten |
| 4 – Vermieter | Laufende Mieteinnahmen, zufriedene Mieter, vermietete Ladenfläche | Mängel zügig beheben, Leerstand vermeiden, Rücklagen für Instandhaltung |
| 5 – Viertel-Größe | Mehrere Häuser, Einfluss auf das Viertel | Weitere Gebäude kaufen und aufwerten, Betriebe ansiedeln |

### Start als Mieter

- Startausstattung: wenig Bargeld (reicht für etwa eine Wochenmiete und Lebensmittel für einige Tage), einfache Kleidung, ein Telefon.
- Startwohnung: eine heruntergekommene 1-Zimmer-Wohnung mit tropfendem Wasserhahn, schwacher Heizung und durchgelegenem Bett. Vermieter ist ein NPC-Eigentümer, der Mängel nur langsam behebt.
- Grundbedürfnisse: Hunger, Durst, Energie, Hygiene, Blase, Komfort (inklusive Wärme), Soziales, Spaß. Miete ist wöchentlich fällig.

### Wege zum Geld

| Weg | Beispiele | Eigenschaften |
| --- | --- | --- |
| Feste Stelle im Viertel | Kassierer im Supermarkt, Aushilfe in der Bäckerei, Kellner in der Kneipe, Helfer im Handwerksbetrieb | Bewerbung beim Betrieb, Schichtplan, wöchentlicher Lohn, Verwarnungen bei Fehlzeiten |
| Pendeljob in der Außenwelt | Lager, Büro, Fabrik | Tram zur Außenwelt; die Schicht läuft im Zeitraffer ohne Spielerkontrolle, Ergebnis wie ein durchschnittlicher NPC |
| Gelegenheitsarbeit | Schnee schippen, Umzugshilfe, Kisten schleppen, kleine Reparaturen für Nachbarn | Aufträge am Schwarzen Brett und per Telefon, Bezahlung sofort, keine Verpflichtung |
| Pfand sammeln | Flaschen und Dosen auf Gehwegen, im Hof, an der Haltestelle und in öffentlichen Mülleimern auflesen und am Pfandautomaten abgeben | Ohne Vorbedingung, Geld sofort, kleine Beträge; Rückgabe nur zu Ladenöffnungszeiten; begrenzt durch Tragkapazität und NPC-Sammler (siehe Gegenstände, Tragen und Pfand) |
| Handel | Sperrmüll sammeln, gebrauchte Möbel und Geräte im Trödelladen kaufen, reparieren, weiterverkaufen | Gewinn hängt von Reparaturqualität und Marktpreis ab |
| Vermietung (ab Stufe 3) | Wohnungen, Ladenflächen | Wöchentliche Einnahmen, Pflichten als Vermieter |

### Immobilien-Progression

1. **Angebot:** Heruntergekommene Gebäude kommen über Ereignisse auf den Markt (Erbengemeinschaft verkauft, Zwangsversteigerung nach Zahlungsunfähigkeit, NPC-Eigentümer gibt auf). Angebote hängen im Maklerbüro und erscheinen auf dem Telefon.
2. **Besichtigung:** Der Spieler begeht das Gebäude und sieht Zustand, Defekte, bestehende Mietverhältnisse und Mieteinnahmen.
3. **Kauf:** Kaufpreis plus Kaufnebenkosten über das Maklerbüro; finanziert mit einfachem Bankkredit bei etwa 25 % Eigenkapital. Bestehende Mietverträge gehen auf den Spieler über.
4. **Renovieren:** Bauelemente (Wände, Böden, Fenster, Türen, Leitungen) und fest eingebaute Smart Objects (Heizung, Sanitär, Küche) haben einen Zustand. Der Spieler renoviert selbst mit Material und Werkzeug aus dem Handwerksbetrieb oder beauftragt Handwerker.
5. **Einrichten:** Möbel und Geräte werden gekauft, gefunden oder repariert und im Platzierungsmodus aufgestellt. Ausstattung erhöht Komfort, Marktmiete und Mieterzufriedenheit.
6. **Vermieten:** Wohnung oder Ladenfläche inserieren, Bewerber prüfen (Einkommen, Haushalt, Persönlichkeit), Mietvertrag abschließen, danach Mängelmeldungen und Zahlungen verwalten.
7. **Wachsen:** Mieteinnahmen und Rücklagen finanzieren das nächste Haus.

### Mieter sind echte Bewohner

Miete ist keine abstrakte Geldsenke: Mieter haben Jobs, verdienen simuliertes Geld und zahlen davon Miete. Komfort, Sauberkeit, funktionierende Heizung und Sanitäranlagen und geräumte Gehwege beeinflussen ihre Zufriedenheit, die erzielbare Miete, die Zahlungsmoral, ihre Arbeitsfähigkeit und ob sie ausziehen. Eine kaputte Heizung kann so über Kälte, Erkältung und Krankmeldung bis zum Lohnausfall und zur verspäteten Miete führen. Details regelt das Kapitel Wirtschaft, Mieten und Immobilien.

### Reibung: Status-Effekte und Verschleiß

- **Status-Effekte** (Erkältung, Unterkühlung, Kater, Erschöpfung, Sucht und Entzug, Verschuldung sowie positive Effekte) verändern Bedürfnis-Abbauraten, Utility-Bewertungen, Arbeitsqualität und verfügbare Interaktionen, für Spieler und NPCs gleich (siehe NPC-Modell).
- **Verschleiß und Defekte** betreffen jedes Smart Object und jedes Bauelement: Heizungen fallen aus, Toiletten verstopfen, Geräte gehen kaputt. Wartung, Reparatur oder ein Handwerker sind nötig (siehe Smart Objects).

### Aktive Ausführung von Interaktionen

| Interaktion | Aktiver Modus des Spielers | Was das Ergebnis bestimmt |
| --- | --- | --- |
| Kochen | Zutaten wählen, Herd-Timing treffen | Sättigung, Genuss, Verbrauch |
| Kassieren | Artikel scannen, Wechselgeld korrekt herausgeben | Tempo, Kundenzufriedenheit, Lohnbonus |
| Reparieren | Gerät öffnen, defektes Teil finden, passendes Ersatzteil einsetzen, testen | Neuer Zustandswert des Objekts |
| Renovieren | Fläche streichen oder Boden verlegen | Qualität und damit Zustandswert des Bauelements |
| Einrichten | Platzierungsmodus mit Raster und Drehung | Komfortwert des Raums |
| Schnee schippen | Bahnen ziehen, bis der Abschnitt frei ist | Geräumte Fläche pro Zeit |

- Jede Interaktion hat zusätzlich einen **automatischen Modus**, der wie bei einem NPC abläuft und ein durchschnittliches Ergebnis liefert.
- Jede eigene Interaktion ist per Taste abbrechbar; der Abbruch löst dieselben Aufräumregeln aus wie bei NPCs (siehe Zusammengesetzte Aktionen).

### Zeitraffer im Spielermodus

| Situation | Erlaubter Zeitfaktor | Was mit dem Spieler-Agenten passiert |
| --- | --- | --- |
| Normales Spielen | nur 1× (Spielzeit 1:15) | Spieler steuert selbst in First-Person; Gehgeschwindigkeit sichtbar wie in Spielzeit stimmig |
| Warten (Interaktion „Warten bis …") | bis 20× | Spieler-Agent steht oder sitzt, Steuerung gesperrt, Umgebung abgestuft (siehe Simulations-LOD) |
| Restdauer nach aktiver Interaktion | 20× | Nach dem Minispiel läuft die verbleibende Mindestdauer des Vertrags im Zeitraffer weiter |
| Automatische Ausführung einer langen Interaktion | bis 20× | Interaktion läuft im automatischen Modus |
| Autopilot (ausdrücklich eingeschaltet) | bis 20× | NPC-AI steuert den Spieler-Agenten nach seinem Tagesplan |
| Beobachtermodus | bis 20× | NPC-AI steuert den Spieler-Agenten |
| Pendelschicht in der Außenwelt | bis 120× | Spieler ist abwesend, Schicht läuft abstrakt |
| Schlafen | bis 120× | Schlaf bis zur Weckzeit oder zum Ereignis |

Manuelle First-Person-Steuerung gibt es ausschließlich bei 1×. Ein schnelleres Tempo mit Steuerung würde entweder den Spieler sichtbar zu langsam gegenüber der Welt machen oder seine Bewegung auf ein unnatürliches Tempo beschleunigen.

Zeitraffer endet automatisch bei jeder Spielereingabe und bei jedem Ereignis, das den Spieler betrifft: Jemand klingelt oder spricht ihn an, ein Termin oder eine Schicht beginnt, ein Bedürfnis wird kritisch, ein Mieter meldet einen dringenden Mangel.

### Konsequenzen und Grenzen

| Verhalten | Folge in Version 1.0 |
| --- | --- |
| Miete nicht gezahlt | Mahnwesen wie bei allen Mietern: Mahnung nach einem Spieltag, zweite Mahnung mit 5 % Säumnisgebühr nach einer Woche, Kündigung nach zwei Wochen, Räumung eine Woche danach. Der Besitz geht gegen Gebühr ins Lager, der Spieler zieht in die Notunterkunft |
| Arbeit geschwänzt | Verwarnung und Lohnabzug; nach drei unentschuldigten Fehlschichten Kündigung; Ruf beim Arbeitgeber sinkt |
| Einbruch | Schlösser lassen sich mit Werkzeug aktiv knacken. Bemerken Bewohner den Einbruch (Sichtlinie oder Geräusch im selben Gebäude), folgen Anzeige mit Geldstrafe per Brief, Hausverbot im Gebäude und starker Beziehungsverlust zu allen Bewohnern |
| Unbezahlte Ware mitgenommen | Ladenalarm, Hausverbot für 7 Spieltage, Geldstrafe per Brief, Beziehung zum Personal sinkt stark |
| Fremde Gegenstände mitgenommen | Wie Diebstahl; der Eigentümer beschafft nach einem Spieltag Ersatz |
| Mängel als Vermieter ignoriert | Mietminderung, sinkende Zufriedenheit, Auszug, schlechterer Ruf und weniger Bewerber |
| Kreditraten nicht gezahlt | Nach drei verpassten Raten Zwangsversteigerung des belasteten Gebäudes |
| NPCs belästigen | Beziehungswerte sinken, NPCs meiden den Spieler und lehnen soziale Interaktionen ab |

### Keine Sackgassen

Der Spieler kann immer wieder aufstehen: Notunterkunft mit Schlafplatz und Dusche, Tafel mit kostenlosem Essen, Gelegenheitsjobs und Pfandsammeln ohne Vorbedingung (Pfandrückgabe zu Ladenöffnungszeiten) und Sozialleistung aus der Stadt sichern den Wiedereinstieg auf Stufe 1.

### Balancing-Ziele (Startwerte)

- Eine Wochenmiete der Startwohnung entspricht etwa zwei Arbeitstagen Aushilfslohn.
- Ein Spieltag dauert rund 1,6 Echtstunden, eine Spielwoche gut 11. Das erste Haus ist bei konsequentem Spiel nach **4 bis 6 Spielwochen** erreichbar (28 bis 42 Spieltage, 45 bis 67 Echtstunden). Der Spieler zahlt bis dahin also vier- bis sechsmal Miete und erlebt mindestens zwei Jahreszeiten.
- Finanziert wird der erste Kauf mit einem **Bankkredit**: Eigenkapital etwa 25 % des Kaufpreises, angespart aus Lohn, Gelegenheitsarbeit und Handel. Die erste Bruchbude kostet etwa das 25- bis 35-Fache einer Wochenmiete der Startwohnung.
- Ein renoviertes Haus mit 3 bis 4 vermieteten Wohnungen erwirtschaftet nach Kreditrate und Instandhaltung mehr als eine feste Stelle.
- Ein vernachlässigtes Haus verliert innerhalb von zwei Spielwochen spürbar Mieter und Einnahmen.
- Pfandsammeln bringt je Spielstunde aktiven Sammelns 20 bis 30 % des Stundenlohns einer Aushilfe: genug für Essen, nicht für die Miete. Ein NPC-Flaschensammler verdient in der Woche höchstens die Hälfte der Sozialleistung; ein Spieler, der daneben sammelt, bekommt etwa die Hälfte des Leerguts, mindestens 40 % (Umsetzungsplan 4.15, Notiz 0081).
- Alle Werte stehen in einem Balancing-Profil (`balance.ron`) und werden mit dem Szenario-Runner über ganze Spieljahre geprüft.

## Technologie-Stack und Versionierung

Das Projekt setzt auf Rust (Edition 2024) mit Bevy 0.20 (veröffentlicht am 8. Oktober 2026), gepinnt auf eine exakte Version. Alle Drittanbieter-Crates mit eigenem Release-Rhythmus liegen hinter eigenen Traits oder Adapter-Crates, damit ein Wechsel oder ein Bevy-Upgrade nur eine Adapterschicht betrifft.

| Bereich | Wahl | Begründung | Rückfallebene |
| --- | --- | --- | --- |
| Sprache | Rust stable, Edition 2024 | Bekannt aus Tile-Engine, Puls, Inventar, harux | – |
| Simulation | `bevy_ecs` als eigenständige Crate | Datenorientiert, paralleler Scheduler, headless lauffähig, weniger API-Wechsel als ganz Bevy | Eigener Agenten-Speicher (SoA) |
| Darstellung | Bevy 0.20, Version exakt gepinnt | Renderer, Animation, Assets, Input, UI aus einer Hand | Upgrade erst zwischen Phasen |
| Physik, Raycasts, First-Person-Controller | Avian 3D über Adapter `city_physics` | ECS-nativ; kinematischer Charakter-Controller für den Spieler, Kollider für Navmesh-Erzeugung, Raycasts für Interaktionen | Rapier 3D |
| Navigation | Eigener Trait `NavBackend`, Backend per Spike in Phase 0 | Ökosystem-Crates hinken Bevy-Versionen hinterher; Laufzeit-Neuaufbau einzelner Raum-Kacheln muss deterministisch sein | Eigenes Binding an recastnavigation |
| Content-Format | RON + serde | Menschenlesbar, diff-bar, Hot Reload | TOML für flache Konfiguration |
| Speicherstände | MessagePack (`rmp-serde`) mit Feldnamen + zstd, versioniert | Selbstbeschreibend, dadurch einfache Migration; bincode nur für Navmesh-Caches | CBOR (`ciborium`) + zstd |
| Debug-UI im Spiel | `bevy_egui` + `bevy-inspector-egui` | Live-Inspektion von Entities und Ressourcen | – |
| Eigenständige Tools | `eframe`/`egui` im SPECTRUM-Look | Bekannt aus Puls und Inventar | – |
| 3D-Inhalte | Blender, Export als glTF 2.0 mit Custom Properties | glTF trägt Zusatzdaten im Feld `extras` bis in Bevy | – |
| Profiling | `tracing` + Tracy | Frame-genaue Analyse von Simulation und Rendering | Bevy-Diagnostik-Plugins |
| Tests | `cargo test`, `proptest`, `insta`, `criterion` | Unit-, Eigenschafts-, Snapshot- und Performance-Tests | – |
| CI | GitHub Actions | Build, Tests, Content-Validierung, Benchmarks pro Commit | – |

### Versionierungsstrategie

1. Bevy wird im Workspace-`Cargo.toml` mit exakter Version eingetragen (`=0.20.x`); `Cargo.lock` wird eingecheckt.
2. Die Simulations-Crates hängen nur von `bevy_ecs` (und optional `bevy_tasks`) ab, nicht von ganz Bevy. API-Änderungen in Rendering, UI oder Assets treffen die Simulation nicht.
3. Ein Bevy-Upgrade ist eine eigene Aufgabe zwischen zwei Phasen, nie mitten in einer Phase. Ablauf: Release-Notes und Migrationsleitfaden lesen, Kompatibilität aller Drittcrates prüfen, Branch, Tests und Benchmarks grün, erst dann mergen.
4. Im Repository liegt eine Kompatibilitätsmatrix (`docs/compat.md`): Bevy-Version, Avian-Version, Navigations-Backend, egui-Version, Datum der letzten Prüfung.
5. Jede Drittcrate, die Bevy-Typen berührt, wird nur über eine eigene Adapter-Crate eingebunden (`city_nav_<backend>`, `city_physics`). Fällt eine Crate aus, wird nur der Adapter ersetzt.

### Entwicklungs- und Zielhardware

- Entwicklung und Zielplattform: Windows-PC mit RTX 3060; der geplante Ubuntu-Dual-Boot und der Fedora-Laptop dienen als Linux-Testplattformen.
- Die Performance-Budgets (Kapitel Teststrategie) beziehen sich auf den Windows-PC mit RTX 3060.

## Gesamtarchitektur

Das Projekt ist ein Cargo-Workspace mit der Simulation (`city_sim`) im Zentrum: Inhalte aus Blender und RON-Dateien fließen über Import und Registry hinein, Frontend, Monitor, Headless-Runner und Speichersystem lesen ihre Events und Snapshots. Zurück fließen nur Intents: Spielereingaben, Spielerposition, Kamerafokus und Zeitfaktor.

&#91;embedded content: Crate-Architektur · Datenfluss zwischen Inhalten, Simulation, Frontend und Tools\]

Die Simulation hängt von keiner Crate rechts oder links von ihr ab; sie kennt nur `city_core`, `city_nav` und die geladenen Definitionen.

### Crates im Workspace

| Crate | Art | Verantwortung | Hängt ab von |
| --- | --- | --- | --- |
| `city_core` | Bibliothek | IDs (`AgentId`, `PlaceId`, `ObjectId`, `ContractId`), `SimTime`, Kalender, `Condition`- und `Effect`-Enums, gemeinsame Fehlertypen | serde |
| `city_content` | Bibliothek | RON-Definitionen laden, Schemas, Registry für Rollen, Objekttypen, Bauelemente, Interaktionen, Tasks, Status-Effekte, Verschleißprofile, Bedürfnisse, Kalender, Balancing-Profil; Validierungsregeln | `city_core`, `city_nav` |
| `city_nav` | Bibliothek | Ortsgraph, A\*, Trait `NavBackend`, Navmesh-Datenformat, Laufzeit-Kachelaktualisierung | `city_core` |
| `city_nav_<backend>` | Bibliothek | Adapter für das gewählte Navmesh-Backend | `city_nav`, Backend-Crate |
| `city_sim` | Bibliothek | ECS-Welt mit `bevy_ecs`. Module: Zeit und Kalender, Raumtemperatur und Wetter, Bedürfnisse, Status-Effekte, Tagespläne, Utility-AI, Tasks, Ausführung, Reservierungen, Verschleiß und Defekte, Wirtschaft, Mietverträge und Immobilien, Haushalte, LOD-Scheduler, Events | `city_core`, `city_content`, `city_nav`, `bevy_ecs` |
| `city_run` | Bibliothek | Weltaufbau für Runner, Monitor und Ansicht: Viertel, Spieler, Navigation, Eingaben, Vorlauf (Notiz 0088) | `city_sim`, `city_content`, `city_graybox`, `city_nav_grid` |
| `city_save` | Bibliothek | Speicherstände, Versionierung, Migration, Ladebericht, Replays, Zustands-Hash | `city_sim` |
| `city_physics` | Bibliothek | Adapter für Avian 3D: First-Person-Controller, Kollider, Raycasts | Avian, Bevy |
| `city_import` | Programm | Blender-glTF einlesen; Gebäude-Definitionen, Navmesh-Caches und Render-Szenen erzeugen; Validator aufrufen | `city_content`, `city_nav`, gltf |
| `city_view` | Programm | Bevy-App: Brücke, Rendering, Animation, First-Person- und Beobachterkamera, HUD und Telefon, aktive Interaktions-UIs, Platzierungsmodus | `city_sim`, `city_run`, `city_save`, `city_physics`, Bevy |
| `city_headless` | Programm | Szenario-Runner, Wirtschafts-Jahresläufe, Benchmarks, Determinismus-Prüfung | `city_sim`, `city_run`, `city_save` |
| `city_monitor` | Programm | Viertel-Monitor, Replay-Viewer | `city_sim`, `city_run`, `city_save`, `city_tools_common` |
| `city_editor` | Programm | Content-Editor | `city_content`, `city_tools_common` |
| `city_planner` | Programm | Viertelplaner, Bewohner- und Startzustands-Generator | `city_content`, `city_nav`, `city_tools_common` |
| `city_tools_common` | Bibliothek | SPECTRUM-Look, gemeinsame egui-Widgets | egui |

### Datenfluss pro Tick

1. `city_view` sammelt Spielereingaben und übergibt sie als Intents mit Tick-Stempel: Spielerposition und Blickrichtung aus dem First-Person-Controller, Interaktionswahl, Ergebnisse aktiver Interaktionen, Aufheben und Ablegen von Gegenständen, Platzierungen, Kamerafokus, Zeitfaktor.
2. `city_sim` verarbeitet die Intents, weckt fällige Agenten, führt die Systeme in fester Reihenfolge aus und schreibt Events (Task begonnen, beendet, abgebrochen; Objektzustand geändert; Defekt; Zahlung; Vertrag; LOD gewechselt).
3. Die Brücke in `city_view` liest Events und LOD-0-Zustände und aktualisiert die Render-Entities.
4. `city_monitor` liest dieselben Events und Snapshots; in Phase 1 bis 3 eingebettet, ab Phase 4 auch live über ein eigenes Protokoll.
5. `city_save` protokolliert Intents für Replays und erzeugt auf Anforderung Speicherstände.

### Abhängigkeitsregeln

- `city_sim`, `city_run` und alles darunter dürfen nie von `bevy` (der Gesamt-Crate), `bevy_render`, `egui` oder einer Fenster-Bibliothek abhängen. Ein CI-Check prüft das mit `cargo tree`.
- Tools greifen nie in den Simulationszustand ein, außer über dieselben Intents wie das Spiel.
- Content wird ausschließlich über `city_content` geladen; kein anderes Crate liest RON-Dateien direkt.

## Simulationskern: Zeit, Raum und Welt

Die Simulation läuft in festen Schritten von 0,5 Spielsekunden; ein Spieltag dauert bei normalem Tempo rund 1,6 Echtstunden (Zeitfaktor 1:15). Das Viertel ist eine Hierarchie von Orten bis hinunter zum einzelnen Slot an einem Objekt; jeder Raum hat ein eigenes Raumklima.

### Zeitmodell

- **Spielzeit:** `SimTime(u64)` zählt halbe Spielsekunden (Ticks) seit Spielbeginn. Daraus abgeleitet: Uhrzeit, Tag, Wochentag, Jahreszeit.
- **Tick in Spielzeit:** Ein Tick dauert immer genau 0,5 Spielsekunden. Der Zeitfaktor bestimmt nur, wie viele Ticks pro Echtsekunde gerechnet werden; die Tick-Länge ändert sich nie. Dadurch hängt der Verlauf nicht vom Tempo ab, und der Determinismus bleibt bei jedem Zeitfaktor erhalten.
- **Zeitfaktor-Stufen:**

| Stufe | Verhältnis Echtzeit zu Spielzeit | Ticks pro Echtsekunde | Einsatz |
| --- | --- | --- | --- |
| 1× | 1:15 | 30 | Normales Spielen; einziger Faktor mit manueller First-Person-Steuerung und LOD 0 |
| 5× | 1:75 | 150 | Beobachtermodus, Warten |
| 20× | 1:300 | 600 | Warten, Autopilot, automatische lange Interaktionen, Restdauer nach aktiven Interaktionen |
| 120× | 1:1.800 | 3.600 (meist per Ereignissprung) | Schlafen, Pendelschicht |
| headless | unbegrenzt | so viele wie möglich (Ereignissprung) | Szenario-Runner, Einschwingen |

  Die Stufen über 1× sind Vielfache von 1× (vorläufig, Notiz 0038).
- **Darstellung:** Das Frontend interpoliert zwischen zwei Ticks; bei 1× liegen etwa 33 Echtmillisekunden zwischen zwei Ticks.
- **Systeme mit eigener Taktung:**
  - jeder Tick: Bewegung in LOD 0, laufende Interaktionen, Reservierungen, Spieler-Intents
  - alle 600 Ticks (5 Spielminuten): Bedürfnisse abbauen, Status-Effekte fortschreiben, Raumtemperatur aktualisieren
  - bei Ereignis: Aktionswahl (Task beendet, Unterbrechung, Planblock wechselt)
  - täglich ab 04:00, verteilt über mehrere Ticks: Tagespläne, Haushaltsaufgaben, Verschleiß pro Tag, Mieterzufriedenheit
  - stündlich: Wetter, Außentemperatur, Ladenbestände, Lieferungen
  - wöchentlich am Montag 08:00: Mieten, Löhne fester Stellen, Grundsteuer, Kreditraten

### Ereignissprung (Fast Path)

Ein Spieltag hat 172.800 Ticks, ein Spieljahr rund 9,7 Millionen. Würde für jeden Tick die vollständige `bevy_ecs`-Schedule laufen, fräße der Dispatch-Overhead bei 120× (120 Ticks pro Frame bei 30 FPS) und in Jahresläufen den Großteil des Budgets. Deshalb überspringt die Simulation Ticks, in denen nachweislich nichts passiert:

- **Bedingung:** Kein Agent ist in LOD 0, und es liegt kein Intent für den aktuellen Tick vor (Schlafen, Pendelschicht, Abwesenheit, headless).
- **Sprungziel:** der kleinste der folgenden Tick-Werte: nächstes `next_wake` im LOD-2-Heap, nächster LOD-1-Takt (alle 40 Ticks), nächster periodischer Systemtakt (5-Minuten-, Stunden-, Tages-, Wochentakt), nächstes geplantes Ereignis (Lieferung, Termin, Wetterwechsel, Weckzeit des Spielers).
- **Determinismus:** Alle periodischen Takte sind an absolute Tick-Nummern ausgerichtet (zum Beispiel jede durch 600 teilbare Tick-Nummer), nicht an „seit dem letzten Lauf". Ein Lauf mit Ereignissprung erzeugt daher exakt denselben Zustand wie ein Lauf ohne; der Determinismus-Test prüft beide Varianten gegeneinander.
- **Wirkung:** In Schlafphasen und Jahresläufen sinkt die Zahl der tatsächlich ausgeführten Schedule-Läufe um mehr als eine Größenordnung; der Spike in Phase 0 misst den Schedule-Overhead pro Tick als Grundlage.

### Raum-Zeit-Skala

Realistische Gehgeschwindigkeit und ein schneller Spieltag schließen sich aus: Läuft die Uhr 15-mal schneller als die Echtzeit, braucht ein sichtbar normal gehender NPC für jeden Meter 15-mal so viel Spielzeit. Die Lösung ist ein kompaktes Viertel, ein moderater Zeitfaktor und eine einheitliche Gehgeschwindigkeit in Spielzeit, die in allen LOD-Stufen gilt.

| Größe | Wert | Folge |
| --- | --- | --- |
| Zeitfaktor bei 1× | 1:15 | Spieltag = 1,6 Echtstunden (1 h 36 min) |
| Sichtbare Gehgeschwindigkeit | 1,875 m pro Echtsekunde | Zügiges Gehen in First-Person und bei NPCs |
| Gehgeschwindigkeit in Spielzeit | 0,125 m pro Spielsekunde (7,5 m pro Spielminute) | Gilt identisch in LOD 0, 1 und 2 |
| Eiliges Gehen | 3,75 m pro Echtsekunde (15 m pro Spielminute) | Wenn ein NPC zu spät ist oder der Spieler rennt |
| Bewegung pro Tick | 6,25 cm (eilig 12,5 cm) | Unkritisch für Navmesh, Ausweichen und Türen |
| Wohnung → Laden im selben Block | 30 bis 60 m | 4 bis 8 Spielminuten, 16 bis 32 Echtsekunden |
| Quer durch das Viertel | 150 bis 250 m | 20 bis 33 Spielminuten, 1,3 bis 2,2 Echtminuten |
| Tram in die Außenwelt | feste Fahrzeit | 20 Spielminuten plus Wartezeit |
| Kassieren (`checkout.pay`) | 40 bis 90 Spielsekunden | 2,7 bis 6 Echtsekunden |
| Kochen einer einfachen Mahlzeit | 15 bis 30 Spielminuten | 60 bis 120 Echtsekunden, im aktiven Modus nach Spielertempo |
| Schlafen | 7 bis 8 Spielstunden | Bei 120× etwa 15 Echtsekunden |

Konsequenzen:

- Das Viertel wird kompakt gebaut: Alltagswege liegen unter 250 m. Die Außenwelt ist nur per Tram erreichbar.
- Alle Dauern in den Content-Dateien sind in Spielzeit angegeben; Animationsclips kurzer Interaktionen sind auf wenige Echtsekunden ausgelegt.
- Der Zeitfaktor ist Konfiguration. 1:15 hat Peter am 2026-12-23 nach dem Vergleich von 1:10, 1:12 und 1:15 im Spiel vorerst gewählt; mit Animationen wird noch einmal verglichen (Notiz 0038).

### Kalender

- Verkürzter Spielkalender, damit Jahreszeiten im Spiel erlebbar sind: Woche = 7 Spieltage (gut 11 Echtstunden), Jahreszeit = 14 Spieltage (gut 22 Echtstunden), Jahr = 56 Spieltage.
- Wochentage, Feiertage und Jahreszeiten liegen als Daten in `calendar.ron`. Jahreszeit und Wetter steuern Außentemperatur, Schneefall und Heizbedarf.
- Miete, Löhne fester Stellen, Grundsteuer und Kreditraten sind wöchentlich fällig.

### Orts-Hierarchie

1. **Viertel** – globale Zustände: Wetter, Außentemperatur, Kalender, Preisniveau
2. **Block** – Häuserblock mit Hinterhof, Straßenfronten und gemeinsamen Außenflächen
3. **Parzelle** – Grundstück mit Eigentümer, Adresse und Außenflächen (Hinterhof-Anteil, Gehweg-Abschnitt)
4. **Gebäude** – Typ, Eigentümer, Baujahr, Zustand, Stockwerke, Wohnungen und Ladenflächen
5. **Einheit** – Wohnung, Ladenfläche oder Gemeinschaftsfläche (Treppenhaus, Keller, Waschküche); Gegenstand von Mietverträgen
6. **Raum** – Küche, Bad, Zimmer, Verkaufsraum, Lager, Keller; auch Außenzonen (Gehweg, Hof, Straße) sind Räume
7. **Smart Object oder Bauelement** – Kasse, Bett, Heizkessel, Toilette, Wand, Fenster
8. **Slot** – konkrete Position mit Ausrichtung an einem Smart Object

Die **Außenwelt** ist ein einzelner abstrakter Ort mit Unterorten (Arbeitsplätze, Schulen, Großhandel, Behörden). Agenten dort laufen immer in LOD 2.

Jeder Ort hat eine stabile ID (`PlaceId`), die in Speicherständen, Content-Dateien und Tools gleich bleibt.

### Raum-Eigenschaften

| Eigenschaft | Beispiel | Wirkung |
| --- | --- | --- |
| Raumtyp | `kitchen`, `bathroom`, `shop_floor`, `cellar` | Bestimmt, welche Smart Objects und Rollen passen |
| Einheit und Eigentümer | Wohnung 2 links, Haus Ackerstraße 7 | Wer darf was, wer zahlt und verdient woran |
| Zugangsregel | öffentlich, nur Personal, nur Haushalt, verschlossen | Wird im Ortsgraph bei jeder Wegsuche geprüft |
| Öffnungszeiten | Mo–Sa 07:00–19:00 | Öffentlicher Zugang nur in diesen Zeiten |
| Kapazität | 12 Personen | Obergrenze für gleichzeitige Anwesenheit |
| Tageslichtanteil | 0 bis 1 | Aus Fensterfläche beim Import berechnet; steuert Innenlicht |
| Raumtemperatur | °C | Aus dem Raumklima-Modell; fließt in Komfort und Status-Effekte |
| Sauberkeit | 0 bis 100 | Sinkt durch Nutzung, steigt durch Putzen; fließt in Komfort und Mieterzufriedenheit |
| Komfortwert | 0 bis 100 | Aus Ausstattung, Zustand, Temperatur und Sauberkeit |
| Außenzone | ja oder nein | Wetter wirkt direkt (Schnee, Regen, Kälte) |

### Raumklima

- Jede Wohnung und jeder beheizte Raum hat eine Heizquelle (Heizkörper an Zentralheizung, Ofen oder Etagenheizung) als Smart Object.
- Die Raumtemperatur nähert sich alle 5 Spielminuten an: bei laufender Heizung an die Solltemperatur, sonst an die Außentemperatur. Die Geschwindigkeit des Wärmeverlusts hängt vom Zustand der Fenster und Außenwände ab.
- Fällt die Heizung aus oder ist sie zu schwach, kühlt der Raum aus. Unter 16 °C sinkt der Komfort stark und das Risiko für Erkältung steigt (siehe Status-Effekte).
- Heizen kostet Energie; die Energiekosten trägt je nach Mietvertrag der Mieter oder der Eigentümer.

### Ortsgraph

- Knoten sind Räume (inklusive Außenzonen und Außenwelt), Kanten sind Türen, Durchgänge, Treppen, Hinterhof-Durchgänge, Gehweg-Übergänge und die Tram-Verbindung.
- Jede Kante hat Länge, Kosten, Zustand (offen, geschlossen, abgeschlossen) und Zugangsbedingung.
- Der Graph ist die Grundlage für Wegsuche in allen LOD-Stufen und für das Sichtbarkeitsschalten im Renderer.
- Für Außenbereiche gibt es zusätzlich ein Chunk-Raster von 16 m × 16 m als räumlichen Index für Nachbarschaftsabfragen.

### Zentrale ECS-Komponenten

| Komponente | Träger | Inhalt |
| --- | --- | --- |
| `Agent` | Person | Stabile `AgentId`, Name, Alter, Haushalt |
| `PlayerControlled` | Spieler-Agent | Markierung; Bewegung und aktive Interaktionen kommen als Intents |
| `Location` | Person | Aktueller Raum (`PlaceId`), genaue Position nur in LOD 0 und 1 |
| `Needs` | Person | Werte und Abbauraten aller Bedürfnisse |
| `StatusEffects` | Person | Aktive Status-Effekte mit Intensität, Restdauer und Quelle |
| `Personality` | Person | Persönlichkeitsachsen, die Bewertungen gewichten |
| `Role` | Person | Rolle, Arbeitsplatz, Schichten |
| `DayPlan` | Person | Planblöcke des aktuellen Tages |
| `CurrentTask` | Person | Laufender Task mit Schritt, Phase, Start, erwartetem Ende |
| `Items` | Viertel (Ressource) | Alle Gegenstände mit `ItemId`, Warentyp, Menge, Eigentümer (oder herrenlos) und Ort: Person, Objekt oder lose im Raum |
| `Inventory` | Person, Objekt | Sicht auf die Gegenstände in `Items`, deren Ort diese Person oder dieses Objekt ist |
| `CarryCapacity` | Person | Volumen der Tasche; zwei Handplätze für alle |
| `Wallet` | Person, Haushalt, Betrieb | Kontostand |
| `Relationships` | Person | Beziehungswerte zu anderen Agenten |
| `Tenancy` | Haushalt, Betrieb | Verweis auf Mietverträge als Mieter |
| `Ownership` | Person, Betrieb, extern | Eigentum an Gebäuden und Gegenständen |
| `ObjectState` | Smart Object | Zustandsfelder (`open`, `stock`, `snow_depth` …) |
| `Wear` | Smart Object, Bauelement | `condition` 0 bis 100, `broken`, Verschleißprofil |
| `RoomClimate` | Raum | Temperatur, Tageslichtanteil, Sauberkeit |
| `SimLod` | Person | Aktuelle LOD-Stufe und nächster Weckzeitpunkt |
| `DecisionLog` | Person | Ringpuffer der letzten Entscheidungen; reine Debug-Daten außerhalb des deterministischen Zustands |

## Wirtschaft, Mieten und Immobilien

Geld fließt nur zwischen simulierten Konten oder über protokollierte Ströme zur Außenwelt; Mieten, Löhne, Einkäufe, Reparaturen und Hauskäufe sind echte Transaktionen. Dadurch ist die Summe allen Geldes im Viertel jederzeit prüfbar, und Mieter zahlen ihre Miete aus Löhnen, die sie tatsächlich verdient haben.

### Akteure und Konten

- **Im Viertel (mit Konto):** Bewohner, Haushaltskassen, Betriebe, NPC-Eigentümer, der Spieler.
- **Außenwelt (protokollierte Ströme, kein Konto im Viertel):** Arbeitgeber der Pendler, Stadtverwaltung (Steuern, Grundsteuer, Sozialleistung), Energieversorger, Großhandel, externe Hausverwaltungen, Bank, Käufer und Verkäufer von außerhalb.

### Geldflüsse

| Fluss | Von | An | Takt |
| --- | --- | --- | --- |
| Lohn fester Stellen | Betrieb im Viertel | Bewohner | wöchentlich |
| Lohn Pendeljob | Außenwelt | Bewohner | wöchentlich |
| Lohn Gelegenheitsarbeit | Auftraggeber (Bewohner, Betrieb, Eigentümer) | Ausführender | sofort |
| Einkäufe | Bewohner | Betrieb | sofort |
| Wareneinkauf | Betrieb | Außenwelt (Großhandel) | bei Lieferung |
| Pfand auf gelieferte Getränke | Betrieb | Außenwelt (Großhandel) | bei Lieferung |
| Pfand beim Getränkekauf | Käufer | Betrieb | sofort, mit dem Preis |
| Pfand der Laufkundschaft | Außenwelt | Betrieb | mit jedem Getränkekauf der Laufkundschaft |
| Pfandrückgabe am Automaten | Betrieb | Rückgeber | sofort |
| Pfanderstattung für abgeholtes Leergut | Außenwelt (Großhandel) | Betrieb | bei Lieferung |
| Miete | Mieter (Haushalt oder Betrieb) | Eigentümer (NPC, Spieler oder externe Hausverwaltung) | wöchentlich |
| Energie und Nebenkosten | Vertragspartei laut Mietvertrag | Außenwelt (Versorger) | wöchentlich |
| Grundsteuer | Eigentümer | Außenwelt (Stadt) | wöchentlich |
| Sozialleistung und Rente | Außenwelt (Stadt) | Bewohner ohne ausreichendes Einkommen, Rentner | wöchentlich |
| Handwerkerleistung | Auftraggeber | Handwerksbetrieb | bei Abschluss |
| Material und Ersatzteile | Käufer | Handwerksbetrieb oder Trödelladen | sofort |
| Hauskauf | Käufer | Verkäufer (im Viertel oder Außenwelt) | bei Abschluss |
| Kaufnebenkosten (8 %) | Käufer | Außenwelt | bei Abschluss |
| Kredit und Raten | Bank (Außenwelt) und Kreditnehmer | wechselseitig | wöchentlich |
| Laufkundschaft von außerhalb | Außenwelt | Betriebe | täglich, als Kulisse |

Die Geld-Erhaltung ist testbar: Die Summe aller Konten im Viertel ändert sich nur um die protokollierten Ströme zur und von der Außenwelt.

### Mietverträge

Ein Mietvertrag ist ein eigenes Datenobjekt (`ContractId`) mit folgenden Feldern:

- Einheit (Wohnung oder Ladenfläche), Mieter (Haushalt oder Betrieb), Vermieter (Eigentümer)
- Kaltmiete pro Woche, Nebenkostenpauschale, Regelung der Energiekosten (Mieter oder Eigentümer)
- Kaution (zwei Wochenmieten), Fälligkeit (Montag 08:00), Beginn
- Kündigungsfrist: Mieter eine Woche; Vermieter nur bei Zahlungsverzug (siehe Mahnwesen) oder Eigenbedarf
- Offene Mängel mit Meldedatum und daraus folgender Mietminderung

### Marktmiete

Jede Einheit hat eine Marktmiete, die als Richtwert für Bewerber, Zufriedenheit und Immobilienwert dient:

```latex
\text{Marktmiete} = \text{Fläche} \cdot \text{Grundpreis} \cdot f_{\text{Lage}} \cdot f_{\text{Zustand}} \cdot f_{\text{Ausstattung}}
```

- f Lage: Stockwerk, Straßenseite oder Hof, Nähe zur Tram (0,85 bis 1,15).
- f Zustand: aus dem Zustandswert der Einheit (0,5 bis 1,2). Der Zustandswert ist der gewichtete Mittelwert der `condition` aller Bauelemente und fest eingebauten Smart Objects; ein defektes Pflichtobjekt (Heizung, Toilette, Wasser, Herd) begrenzt ihn auf höchstens 40.
- f Ausstattung: aus dem Komfortwert der Räume (0,8 bis 1,3).

### Mieterzufriedenheit

Jedes Mietverhältnis hat eine Zufriedenheit von 0 bis 100, die täglich um 04:00 neu bewertet wird.

| Einfluss | Gewicht (Startwert) | Messung |
| --- | --- | --- |
| Raumtemperatur | hoch | Anteil der Wachzeit unter 18 °C |
| Funktionierende Pflichtobjekte | sehr hoch | Heizung, Toilette, Wasser, Herd, Strom |
| Zustand der Einheit | mittel | Zustandswert |
| Sauberkeit Treppenhaus und Hof | mittel | Sauberkeit der Gemeinschaftsräume |
| Geräumte Gehwege im Winter | niedrig | Schneehöhe vor dem Haus |
| Miete im Verhältnis zur Marktmiete | hoch | Quotient |
| Reaktionszeit auf Mängel | hoch | Spieltage zwischen Meldung und Behebung |
| Beziehung zum Vermieter | mittel | Beziehungswert |
| Lärm und Nachbarn | niedrig | Ereignisse im Gebäude |

**Wirkungen der Zufriedenheit und der Wohnbedingungen:**

- **Zahlungsmoral:** Unter 40 steigt die Wahrscheinlichkeit verspäteter Zahlung (seeded RNG des Haushalts).
- **Mietminderung:** Ein gemeldeter, nicht behobener Defekt eines Pflichtobjekts mindert die Miete ab dem dritten Spieltag um 20 %, bei Heizungsausfall im Winter um 40 %.
- **Gesundheit und Arbeitsfähigkeit:** Eine kalte Wohnung erzeugt Erkältungsrisiko; Erkältung senkt die Arbeitsqualität und führt ab hoher Intensität zur Krankmeldung, die bei Pendlern und Aushilfen Lohnausfall bedeutet.
- **Auszug:** Liegt die Zufriedenheit 7 Spieltage unter 25, kündigt der Haushalt und zieht nach Ablauf der Frist in die Außenwelt.
- **Ruf des Vermieters:** Der Durchschnitt aller Mietverhältnisse eines Eigentümers bestimmt, wie viele und welche Bewerber sich auf neue Inserate melden.

### Mahnwesen und Zahlungsunfähigkeit von Mietern

1. Zahlung bleibt aus: Mahnung nach einem Spieltag.
2. Eine Woche Rückstand: zweite Mahnung mit 5 % Säumnisgebühr; der Haushalt bekommt den Status-Effekt Verschuldung.
3. Zwei Wochen Rückstand: Kündigung möglich. Der Vermieter (Spieler oder NPC) kann stattdessen Ratenzahlung vereinbaren.
4. Eine Woche nach Kündigung: Räumung. NPC-Haushalte ziehen in die Außenwelt; der Spieler zieht in die Notunterkunft.

### Zuzug, Bewerber und Auszug

- Wird eine Einheit inseriert (Interaktion am Schwarzen Brett, beim Makler oder per Telefon), erzeugt der Bewohner-Generator täglich 0 bis 4 Bewerber-Haushalte aus der Außenwelt. Anzahl und Qualität hängen von Miete im Verhältnis zur Marktmiete, Zustand und Ruf des Vermieters ab.
- Bewerber haben Einkommen (Job im Viertel, Pendeljob oder Sozialleistung), Haushaltsgröße, Persönlichkeit und Ansprüche.
- Der Spieler wählt selbst; NPC-Eigentümer wählen per Regel (höchstes Einkommen im Verhältnis zur Miete).
- Für **Ladenflächen** bewerben sich Betriebe aus einem Katalog (Bäckerei, Kiosk, Café, Waschsalon, Werkstatt, Friseur). Mit dem Mietvertrag entsteht der Betrieb samt Inventar; Personal wird aus Arbeitslosen des Viertels und aus Zuzug rekrutiert.
- Ausziehende Haushalte verlassen das Viertel; ihre Agenten werden aus der Simulation entfernt. Es gibt keine Geburten, Todesfälle oder Alterung.

### Immobilienmarkt

- Jedes Gebäude hat einen Eigentümer: Bewohner des Viertels (NPC-Eigentümer), externe Hausverwaltung, Betrieb oder der Spieler.
- **Marktwert:** gewichtete Mischung aus Ertragswert (Jahresnettomiete mal Vervielfältiger) und Substanzwert (Fläche mal Bodenpreis mal Zustandsfaktor).
- **Verkaufsangebote** entstehen durch Ereignisse: Erbengemeinschaft verkauft, NPC-Eigentümer gibt aus Alters- oder Geldgründen auf, Zwangsversteigerung nach Zahlungsunfähigkeit. Heruntergekommene Gebäude werden mit Abschlag angeboten.
- **Kaufablauf:** Angebot im Maklerbüro, Besichtigung, Kauf mit Kaufnebenkosten von 8 %; bestehende Mietverträge gehen auf den Käufer über.
- **Laufende Kosten des Eigentümers:** Grundsteuer, Energie für Gemeinschaftsflächen, Instandhaltung, gegebenenfalls Kreditraten.
- **NPC-Eigentümer** handeln regelbasiert: Sparsame Eigentümer beheben Mängel spät, gewissenhafte früh; externe Hausverwaltungen reagieren langsam und erhöhen Mieten bei Neuvermietung.
- **Kredite** (ab Phase 5, Teil der Progression): einfacher Bankkredit bis 75 % des Kaufpreises, feste wöchentliche Rate, Zwangsversteigerung nach drei verpassten Raten.

### Betriebe

- Betriebe führen Konto, Bestand, Preise, Öffnungszeiten und Personal.
- Eine Betriebsdefinition (`content/businesses.ron`) legt Sortiment, Zielbestand, Versorgung (Lieferung im Stundentakt oder eigene Herstellung) und die Rollen des Personals fest; die Ladeneinheit verweist darauf. Preise stehen im Warenkatalog. Nur Einheiten mit Verweis sind Betriebe (Notiz 0026).
- Für Kundschaft ist ein Betrieb nur offen, solange Personal mit passender Rolle und Arbeitsort im Dienst ist; ohne Dienst im Plan ist er „heute geschlossen“. Laufkundschaft von außerhalb bringt je Öffnungstag einen festen Betrag und nimmt pauschal Ware ab.
- Sie zahlen Löhne, Miete, Energie und Wareneinkauf aus ihren Einnahmen.
- Wirtschaftliche Ausfälle (Minus, Schließung, Personalausfall) regelt das Kapitel Randfälle.

## NPC-Modell: Bedürfnisse, Status-Effekte, Rollen, Tagesabläufe

Jeder Agent, ob NPC oder Spieler, hat dieselben Bedürfnisse und Status-Effekte; NPCs entscheiden zusätzlich auf drei Ebenen: Ein Tagesplan setzt den Rahmen, eine Utility-AI wählt den nächsten Task, und die Ausführung arbeitet ihn Schritt für Schritt ab. Diese Trennung macht Verhalten zugleich verlässlich (Arbeit findet statt) und lebendig (wann genau Kaffee getrunken wird, variiert).

### Identität und Persönlichkeit

- Name, Alter, Geschlecht, Haushalt, Wohnung, Arbeits- oder Schulplatz (im Viertel oder in der Außenwelt).
- Fünf Persönlichkeitsachsen von −1 bis +1: Geselligkeit, Gewissenhaftigkeit, Aktivität, Sparsamkeit, Neugier. Sie gewichten Bewertungen und steuern bei NPC-Eigentümern das Verhalten als Vermieter.
- Vorlieben als Tags: Lieblingsessen, Lieblingsorte, Hobbys, bevorzugte Genussmittel.

### Bedürfnisse

| Bedürfnis | Abbau pro Spielstunde (Startwert) | Typische Befriedigung |
| --- | --- | --- |
| Hunger | 6 | Kochen und essen, Bäckerei, Kneipe, Tafel |
| Durst | 10 | Wasser, Kaffee, Getränke |
| Energie | 4 wach, +12 im Schlaf | Schlafen, Sitzen, Kaffee |
| Hygiene | 3 | Duschen, Händewaschen, Waschsalon für Kleidung |
| Blase | 8 | Toilette |
| Komfort | situativ | Warme, saubere, gut eingerichtete Räume; Sitzen |
| Soziales | 3 | Gespräche, Kneipe, gemeinsame Aktivitäten |
| Spaß | 4 | Hobbys, Fernsehen, Spaziergang, Café |

- Werte laufen von 0 (kritisch) bis 100 (erfüllt). Jedes Bedürfnis hat eine Dringlichkeitskurve (in RON als Stützpunkte definiert).
- **Pflichtdruck** ist ein Pseudo-Bedürfnis: Er steigt, wenn ein Pflichtblock (Arbeit, Termin, Mietzahlung offen) läuft und der Agent ihn nicht erfüllt.

### Status-Effekte

Die Komponente `StatusEffects` hält eine nach Effektart sortierte Liste aktiver Effekte. Jeder Effekt hat Art, Intensität (0 bis 1), Restdauer in Spielzeit und Quelle. Definiert werden Effekte in `status_effects.ron` mit Auslösern, Modifikatoren und Endbedingungen; sie gelten identisch für Spieler und NPCs.

| Effekt | Auslöser | Modifikatoren | Ende |
| --- | --- | --- | --- |
| Erkältung | Raumtemperatur unter 16 °C über 8 Spielstunden, oder Aufenthalt draußen unter 0 °C ohne Winterkleidung länger als 1 Spielstunde | Energie-Abbau ×1,25, Arbeitsqualität −30 %; ab Intensität 0,7 Krankmeldung | 2 bis 4 Spieltage; Ruhe, Wärme und Tee verkürzen. Wer krank arbeitet, wird langsamer gesund |
| Unterkühlung | Akut sehr kalte Umgebung | Komfort stark negativ, Bewegung 20 % langsamer, Utility für Wärmequellen ×3 | Nach 1 Spielstunde Wärme |
| Kater | Alkoholkonsum über Schwelle am Vorabend | Energie- und Spaß-Abbau ×1,3, Arbeitsqualität −20 % | Bis 14:00 des Folgetags |
| Erschöpfung | Energie unter 15 über 4 Spielstunden | Utility für Schlaf ×2, Arbeitsqualität −40 %, Bewegung 10 % langsamer | Nach mindestens 6 Spielstunden Schlaf |
| Sucht (Alkohol, Nikotin, Koffein) | Wiederholter Konsum erhöht die Abhängigkeit langsam (0 bis 1) | Ab Abhängigkeit 0,3 entsteht Verlangen als zusätzliches Bedürfnis; Konsum befriedigt es | Abhängigkeit sinkt bei Abstinenz langsam |
| Entzug | Verlangen bleibt unbefriedigt | Spaß- und Komfort-Abbau ×2, Beziehungsmalus durch Reizbarkeit | Konsum oder Abklingen der Abhängigkeit |
| Verschuldung | Konto unter null oder Mietrückstand | Schlafqualität −25 %, Spaß-Abbau ×1,3, Utility für Arbeit und Gelegenheitsjobs ×1,5 | Schulden beglichen |
| Wohlgefühl (positiv) | Frisch geduscht, gut gegessen, gemütliche warme Wohnung | Komfort- und Spaß-Abbau ×0,8 | Nach einigen Spielstunden |

Status-Effekte wirken über vier Hebel: Multiplikatoren auf Bedürfnis-Abbauraten, Zuschläge auf Utility-Scores nach Tags, Faktoren auf die Qualität von Interaktionen und Bedingungen (`Condition::HasStatus`), die Interaktionen sperren oder freischalten.

### Rollen

Eine Rolle ist eine Datendefinition und legt fest: Arbeitsort-Typ und Schichtmuster, Pflichtaufgaben als Interaktions-Tags, Rechte (Personalräume, Schlüssel), Ausrüstung und Lohn.

| Rolle | Arbeitsort | Beispiele für Pflichtaufgaben |
| --- | --- | --- |
| Kassierer | Supermarkt | `checkout.serve`, `shelf.restock` |
| Bäcker | Bäckerei | `oven.bake`, `counter.serve` |
| Verkäufer | Kiosk, Trödelladen | `counter.serve`, `goods.price` |
| Wirt, Kellner | Eckkneipe, Café | `bar.serve`, `table.clear` |
| Hausmeister | Hausverwaltung, angestellt bei Eigentümern | `snow.shovel`, `stairwell.clean`, `trash.empty`, `maintain.*` |
| Handwerker | Handwerksbetrieb | `repair.*`, `renovate.*`, Aufträge |
| Makler | Maklerbüro | Inserate, Besichtigungen, Kaufabwicklung |
| Sozialarbeiter | Gemeindezentrum, Tafel, Notunterkunft | `food.hand_out`, Beratung |
| Pendler | Außenwelt | Schicht in der Außenwelt (abstrakt) |
| Rentner, Arbeitslose | – | Haushalt, Gelegenheitsarbeit, Freizeit |
| Flaschensammler | Öffentliche Außenzonen | `deposit.collect_round`, `deposit.return_all` (ohne Lohn) |

Rollen für Phase 1: Kassierer, Bäcker, Hausmeister, Pendler. Ab Phase 5 mindestens 12 Rollen.

### Ebene 1: Tagesplan

- Wird täglich um 04:00 für den folgenden Tag erzeugt aus Rolle, Wochentag, Haushaltsaufgaben, Terminen, Wetter und Status-Effekten (Krankmeldung ersetzt den Arbeitsblock).
- Besteht aus Blöcken: Schlaf, Morgenroutine, Arbeit, Freizeit, Abendessen, Nacht. Jeder Block hat eine Härte (hart, weich, offen) und erlaubte Task-Tags.
- Zufällige Variation mit seeded RNG: Startzeiten schwanken um einige Minuten, an manchen Tagen wird statt Freizeit eingekauft.

### Ebene 2: Aktionswahl (Utility-AI)

Wenn ein Task endet, ein Planblock wechselt oder eine Unterbrechung eintrifft, sammelt der NPC Kandidaten-Tasks und bewertet sie.

1. **Kandidaten sammeln**, stufenweise: Tasks an Smart Objects im aktuellen Raum, im aktuellen Gebäude, an bekannten Orten (Wohnung, Arbeitsplatz, Lieblingsorte, zuletzt besuchte Läden).
2. **Filtern** nach Bedingungen, Planblock-Tags, Zugangsregeln, Öffnungszeiten bei Ankunft und defekten Objekten (`broken`).
3. **Bewerten** mit dieser Formel:

```latex
\text{Score}(t) = \sum_{b} w_b \cdot s_b \cdot u_b(\text{Wert}_b) \cdot \Delta_b(t) \;-\; c_{\text{Weg}} \cdot d(t) \;-\; c_{\text{Plan}} \cdot \text{Abweichung}(t) \;+\; \text{Vorlieben}(t) \;+\; \text{Status}(t)
```

Dabei ist w die Persönlichkeitsgewichtung pro Bedürfnis b, s der Multiplikator aus Status-Effekten, u die Dringlichkeitskurve, Δ der beworbene Bedürfnisgewinn des Tasks t, d die geschätzte Gesamtdauer aus Wegen und Wartezeiten, Status die Zuschläge aus Status-Effekten.

4. **Auswählen** per gewichteter Zufallswahl unter den besten drei Kandidaten (mit seeded RNG).
5. **Protokollieren**: Die fünf besten Kandidaten mit Teilscores landen im `DecisionLog`.

Lohnt sich nichts, folgt Freizeit (Notiz 0067): nach Hause, spazieren oder in den Kiosk, abschnittsweise wechselnd und mit Obergrenze je Ort. Es sind nur Wege, jede Etappe endet mit einer neuen Wahl.

### Ebene 3: Ausführung

Der gewählte Task wird Schritt für Schritt abgearbeitet (siehe Zusammengesetzte Aktionen). Jeder Interaktionsschritt durchläuft: Slot reservieren, Weg berechnen, hingehen, am Slot ausrichten, Interaktion ausführen, Abschlusseffekte anwenden, Reservierung freigeben. Jeder Schritt hat Abbruchbedingungen und eine definierte Aufräumregel.

### Unterbrechungen

- Ereignisse mit Priorität: Feueralarm (höchste), Kunde wartet an der Kasse, Mieter meldet dringenden Mangel (für Hausmeister und Eigentümer), Spieler spricht NPC an, Bekannter grüßt (niedrig).
- Ein Ereignis unterbricht nur, wenn seine Priorität über der Unterbrechbarkeit der laufenden Interaktion liegt; sonst wird es eingereiht oder verworfen.
- Unterbrochene Interaktionen speichern ihren Fortschritt.

### Wissen, Gedächtnis, Beziehungen

- **Ortswissen:** Jeder NPC kennt Wohnung, Arbeitsplatz und eine wachsende Menge besuchter Orte. Unbekannte Läden werden nicht gefunden; das erzeugt Gewohnheiten.
- **Kurzzeitgedächtnis:** letzte Begegnungen und Ereignisse als Ringpuffer (zum Beispiel „Bäckerei war um 17 Uhr leer").
- **Beziehungen:** Wert von −100 bis +100 pro Paar plus Typ (Familie, Nachbar, Kollege, Freund, Mieter–Vermieter). Ab Schwellen entstehen neue Interaktionen (Einladung ab +40).
- **Haushalt:** Haushaltskasse, Vorräte und Haushaltsaufgaben werden geteilt (siehe Randfälle).

### Erklärbarkeit

Jede Entscheidung ist über den `DecisionLog` nachvollziehbar: gewählter Task, Alternativen, Teilscores je Bedürfnis, Status-Einflüsse, Wegkosten, Planabweichung, Zufallswurf. Der Viertel-Monitor zeigt das als Tabelle pro Entscheidung.

## Smart Objects und Interaktionsvertrag

Das Wissen, wie eine Tätigkeit funktioniert, steckt im Objekt, nicht im Agenten: Die Kasse bietet „Bezahlen" an, die Heizung „Reparieren", der Gehweg „Schnee schippen". Jede Interaktion ist ein Vertrag, der für Spieler und NPCs identisch gilt; nur die Ausführung unterscheidet sich. Jedes Objekt verschleißt und kann ausfallen.

### Bausteine

| Baustein | Beschreibung |
| --- | --- |
| Objekttyp | Modell-Referenz, Zustandsfelder, Slots, angebotene Interaktionen, Verschleißprofil, Preis |
| Warentyp | Tags, Preise, Bedürfnisgewinn beim Verbrauch, Größenklasse, Pfandwert, Rest nach Verbrauch, Modell (`goods.ron`) |
| Bauelement | Wand, Boden, Decke, Fenster, Tür, Leitung eines Raums; hat Zustand und Renovierungs-Interaktionen, aber meist keine Nutzungs-Slots |
| Slot | Position und Blickrichtung relativ zum Objekt, Haltung (stehen, sitzen, liegen, knien), Rollen-Bindung (Personal, Kunde, beliebig) |
| Interaktion (Vertrag) | Bedingungen, benötigte Gegenstände und Tags, Slots, Dauergrenzen, Effekte mit Qualitätsskalierung, erlaubte Ausführungsmodi, Unterbrechbarkeit, beworbene Bedürfnisgewinne |
| Bedingung (`Condition`) | Enum: Rolle, Tageszeit, Wochentag, Objektzustand, `broken`, Inventar enthält Tag, freier Tragplatz, Raumzugang, Wetter, Beziehung, Bedürfnis unter Schwelle, Status-Effekt, Eigentum, Mietverhältnis |
| Effekt (`Effect`) | Enum: Bedürfnis ändern, Objektzustand ändern, `condition` ändern, Gegenstand erzeugen, verbrauchen, übergeben, aufheben, ablegen, umlagern oder in einen Behälter legen, Geld transferieren, Pfand auszahlen, Beziehung ändern, Status-Effekt setzen, Ereignis auslösen, Erinnerung anlegen |
| Werbung (`Advertisement`) | Was die Interaktion verspricht (+40 Hunger, +5 Soziales); Grundlage der Utility-Bewertung |
| Warteschlange | Eigener Objekttyp mit geordneten Warteplätzen vor Kassen, Theken, Tafel-Ausgabe |

### Vertrag gleich, Ausführung asymmetrisch

- **Der Vertrag** (Bedingungen, Slot-Reservierung, benötigte Tags, Dauergrenzen, Effekte) liegt ausschließlich in `city_sim` und ist für alle Agenten identisch. Es gibt keine Spieler-Sonderregeln in der Simulation.
- **Die Ausführung** wählt einen von drei Modi:
  - `Npc`: Die Simulation zieht Dauer und Qualität aus Vertragsgrenzen, Persönlichkeit, Status-Effekten und dem RNG des Agenten; das Frontend spielt die Animation.
  - `PlayerActive`: Das Frontend zeigt die aktive Interaktions-UI. Bei Abschluss sendet es den Intent `CompleteInteraction { quality, elapsed }`.
  - `PlayerAuto`: Wie `Npc`, mit den Werten des Spieler-Agenten.
- **Grenzen für den aktiven Modus:** Die Simulation klemmt `quality` auf 0 bis 1. Die verbrauchte Spielzeit ist die tatsächlich vergangene Zeit, mindestens aber die Mindestdauer des Vertrags; ist der Spieler schneller fertig, läuft die verbleibende Mindestdauer automatisch im 20×-Zeitraffer weiter, mit regulärer Unterbrechung durch Ereignisse (Klingeln, Ansprechen, kritisches Bedürfnis). Einen lokalen Zeitsprung nur für den Spieler gibt es nicht; die ganze Welt läuft im selben Takt. Überschreitet der Spieler die Höchstdauer um mehr als 50 %, endet die Interaktion automatisch mit Qualität 0,5.
- **Qualität wirkt nur über den Vertrag:** Jeder Effekt definiert, wie Qualität ihn skaliert (Effekt = Basiswert × Faktor zwischen Mindestfaktor und 1). Ein perfekter Spieler kann nie mehr erreichen, als der Vertrag erlaubt.

### Beispiel-Definition in RON

```ron
ObjectType(
    id: "radiator_old",
    model: "props/heating/radiator_old.glb",
    state: { "on": Bool(true), "target_temp": Float(21.0) },
    wear: WearProfile(per_use: 0.0, per_day: 0.6, failure_below: 40, failure_scale: 400),
    slots: [ Slot(id: "work", offset: (0.0, 0.0, 0.6), facing: 180.0, pose: Kneel, binding: Any) ],
    interactions: ["heating.adjust", "heating.bleed", "repair.radiator"],
    price: 180,
)

Interaction(
    id: "repair.radiator",
    actors: [ Actor(slot: "work", animation: "repair_kneel") ],
    conditions: [ ObjectFlag("broken"), InventoryHasTag("toolbox"), InventoryHasTag("part_valve"), MayModify ],
    duration: Range(Minutes(20), Minutes(60)),
    modes: [Npc, PlayerActive, PlayerAuto],
    interruptible: Priority(50),
    effects: [
        ConsumeTag("part_valve"),
        SetFlag("broken", false),
        SetCondition(min: 55, max: 95, by_quality: true),
        ChangeNeed("energy", -8),
    ],
    advertises: { "duty": 30 },
)
```

`MayModify` ist erfüllt, wenn der Agent Eigentümer ist, als Handwerker beauftragt wurde oder als Mieter Kleinreparaturen in der eigenen Wohnung ausführt.

### Verschleiß und Defekte

- Jedes Smart Object und jedes Bauelement hat `condition` (0 bis 100) und `broken` (ja oder nein).
- **Verschleiß:** pro Nutzung (`per_use`) und pro Spieltag (`per_day`) laut Verschleißprofil; Wetter beschleunigt Außenelemente.
- **Ausfall:** Unter `failure_below` hat jede Nutzung (oder jeder Spieltag bei passiven Objekten wie Heizungen) eine Ausfallwahrscheinlichkeit von (Schwelle − condition) / `failure_scale`, gezogen aus dem RNG des Objekts.
- **Folgen eines Defekts:** Interaktionen mit Bedingung „nicht defekt" sind gesperrt; zusätzliche Defekt-Effekte laufen weiter (verstopfte Toilette senkt die Sauberkeit des Bads, defekte Heizung lässt den Raum auskühlen, tropfender Hahn erhöht die Wasserkosten).
- **Wartung** (`maintain.*`): erhöht `condition` um 15 bis 25, braucht Werkzeug, verhindert Ausfälle.
- **Reparatur** (`repair.*`): behebt `broken`, braucht Werkzeug und passendes Ersatzteil, setzt `condition` abhängig von der Qualität.
- **Handwerker:** Wer nicht selbst reparieren will oder darf, beauftragt den Handwerksbetrieb per Telefon. Der Auftrag ist ein Task für einen Handwerker-NPC mit Wartezeit nach Auslastung und Kosten aus Material plus Arbeitszeit.
- **Mängelmeldung:** Mieter melden Defekte an Pflichtobjekten ihrem Vermieter (Ereignis, Nachricht auf dem Telefon des Spielers oder Aufgabe für NPC-Eigentümer). Ab Meldung läuft die Reaktionszeit für Zufriedenheit und Mietminderung.
- **Sichtbarkeit:** Zustandsstufen (gut, abgenutzt, verfallen) zeigen sich im Frontend über Material-Parameter (Schmutz, Abplatzungen, Rost), nicht über getrennte Modelle.

### Renovieren und Einrichten

- **Renovieren** ist eine Interaktion an einem Bauelement: streichen, tapezieren, Boden verlegen, Fenster abdichten oder tauschen, Leitungen erneuern (nur durch Handwerker). Benötigt werden Material-Gegenstände aus dem Handwerksbetrieb; die Qualität bestimmt den neuen Zustand.
- **Einrichten** platziert Möbel und Geräte im Platzierungsmodus. Die Simulation prüft jede Platzierung als Intent `PlaceObject` deterministisch: keine Kollision, Türen und Durchgänge mindestens 0,8 m frei, alle Slots erreichbar. Danach wird die Navmesh-Kachel des Raums neu aufgebaut (siehe Navigation).

### Reservierung und Warteschlangen

- Bevor ein Agent losgeht, reserviert er den Slot. Reservierungen haben ein Zeitlimit (Ankunft plus Toleranz) und verfallen automatisch.
- Konflikte im selben Tick löst eine deterministische Auflösungsphase: niedrigste geschätzte Ankunftszeit gewinnt, bei Gleichstand niedrigste `AgentId`.
- Warteschlangen sind geordnete Listen von Warteplätzen; Ungeduld (abhängig von Persönlichkeit und Bedürfnissen) kann zum Verlassen der Schlange führen.

### Mehrpersonen-Interaktionen

Eine Interaktion kann mehrere Akteur-Slots haben und startet erst, wenn alle Pflicht-Slots besetzt sind. Fehlt ein Akteur, erzeugt das System ein Ereignis an den zuständigen Rolleninhaber. Ist der Spieler einer der Akteure, gilt sein Ausführungsmodus nur für seinen Anteil.

**Durchspiel „Einkaufen mit Kasse":**

1. Eine Kundin wählt den Task `shop.buy_bread` (Hunger niedrig, Bäckerei bekannt und bei Ankunft geöffnet).
2. Sie nimmt Brot aus der Auslage → Tag `unpaid_goods` im Inventar.
3. Sie reiht sich in die Warteschlange ein und rückt nach.
4. Die Kasse meldet „Kunde wartet" an den Bäcker im Dienst; er unterbricht das Auffüllen (Priorität 80 schlägt 40).
5. `checkout.pay` läuft 40 bis 90 Spielsekunden. Kassiert der Spieler, scannt er aktiv und gibt Wechselgeld; die Qualität bestimmt Tempo und Kundenzufriedenheit.
6. Effekte: Geld wandert zum Betrieb, `unpaid_goods` wird zu `paid_goods`, Beziehung +1.

**Durchspiel „Heizungsausfall im Winter":**

1. Der alte Heizkörper einer Mietwohnung hat `condition` 28; der tägliche Ausfallwurf schlägt an → `broken`.
2. Die Wohnung kühlt über Nacht von 20 °C auf 14 °C aus; Komfort sinkt, der Mieter meldet den Mangel morgens per Ereignis.
3. Vermieter ist der Spieler: Nachricht auf dem Telefon. Er repariert selbst (Werkzeugkasten, Ventil aus dem Handwerksbetrieb, aktive Reparatur) oder beauftragt einen Handwerker.
4. Bleibt der Mangel liegen: ab dem dritten Spieltag 40 % Mietminderung; nach 8 Stunden unter 16 °C bekommt der Mieter Erkältung, ab Intensität 0,7 Krankmeldung, als Pendler Lohnausfall, danach Zahlungsverzug und sinkende Zufriedenheit bis zur Kündigung.

**Durchspiel „Schnee schippen":** Jeder Gehweg-Abschnitt ist ein Smart Object mit `snow_depth`. Ab 2 cm ist `snow.shovel` verfügbar (Bedingung: Akteur hat Tag `shovel`). Hausmeister haben es als Pflichtaufgabe vor 08:00; Eigentümer ohne Hausmeister tragen die Pflicht selbst und bezahlen dafür gegebenenfalls einen Gelegenheitsjob. Ungeräumte Gehwege erhöhen Wegkosten und senken die Mieterzufriedenheit.

### Spieler und Interaktionen

- Der Spieler zielt mit dem Fadenkreuz auf ein Objekt oder eine Person; das Frontend fragt die Simulation nach verfügbaren Interaktionen für den Spieler-Agenten.
- Verfügbare Interaktionen erscheinen im Kontexthinweis oder Radialmenü, nicht verfügbare ausgegraut mit Begründung („Du brauchst ein Ersatzventil").
- Gewählte Interaktionen laufen durch dieselbe Reservierung und dieselben Abbruchregeln wie bei NPCs.

### NPCs als Interaktionsziel

Jeder NPC ist ebenfalls ein Smart Object und bietet soziale Interaktionen an (grüßen, plaudern, nach dem Weg fragen, einladen), als Mieter zusätzlich „Mangel ansprechen", „Miete anmahnen", „Ratenzahlung anbieten". Die Verfügbarkeit hängt von Beziehung, Tätigkeit und Persönlichkeit ab.

## Zusammengesetzte Aktionen (Tasks)

Zwischen Utility-AI und Ausführung liegt eine Task-Schicht: Ein Task ist eine in Daten beschriebene Folge von Schritten über mehrere Orte und Smart Objects, mit gebundenen Zielen, eigener Kosten- und Dauerschätzung und Kompensationsregeln für den Abbruch. Die Utility-AI bewertet und wählt Tasks; einzelne Interaktionen sind deren Bausteine.

### Aufbau eines Tasks

- **Kopf:** ID, Bedingungen für den ganzen Task, beworbene Bedürfnisgewinne des gesamten Tasks, erlaubte Planblock-Tags, Höchstdauer.
- **Bindings:** Jeder laufende Task (`CurrentTask`) trägt ein Binding-Objekt mit benannten Zielen, zum Beispiel `shop`, `goods`, `queue`, `building`, `defect`, `object`, `tenant`. Bindings werden beim Start des Tasks gesetzt (aus der Bewertung, etwa die gewählte Bäckerei) oder von einem Schritt erzeugt (`bind: "goods"`). Folgeschritte referenzieren sie mit `$name`; ein Schritt sucht nie erneut „irgendein" passendes Ziel, wenn das Ziel bereits gebunden ist.
- **Schritte** in fester Reihenfolge.
- **Schrittarten:**
  - `Interact` – eine Interaktion per ID oder Tag an einem gebundenen Objekt oder an einem passenden Objekt im gebundenen Ort
  - `GoTo` – Weg zu einem gebundenen Ort
  - `Queue` – in die Warteschlange eines gebundenen Ortes einreihen und warten, bis man vorne ist
  - `Wait` – auf eine Bedingung warten, mit Zeitlimit
  - `SubTask` – einen anderen Task als Schritt ausführen; Bindings werden ausdrücklich übergeben
  - `FirstOf` – die erste Alternative wählen, deren Bedingungen erfüllt sind
  - `Order` – einen Auftrag an einen anderen Agenten oder Betrieb vergeben (Handwerker, Lieferung) und auf das Ergebnis warten
- Jede einfache Interaktion ist automatisch ein Task mit einem Schritt; es gibt keinen Sonderweg.
- Bewusst keine vollständige HTN-Planung: Die Schrittfolge steht in den Daten; zur Laufzeit werden nur Objektwahl und Alternativen aufgelöst.

### Kompensationsprinzip für Abbrüche

Rollback-Regeln hängen nicht an beliebigen Schritten, sondern an den Ressourcen, die ein Schritt erzeugt (RAII-Prinzip):

1. Ein Schritt, der eine Ressource oder einen Zwischenzustand erzeugt, registriert eine **Kompensation** (`compensate`), zum Beispiel `ReturnGoods($goods)` beim Nehmen der Ware.
2. Ein späterer Schritt, der diese Ressource ordnungsgemäß abschließt, markiert die Kompensation als **erledigt** (`discharges`), zum Beispiel `checkout.pay` für `$goods`.
3. Bei Abbruch laufen alle registrierten, noch nicht erledigten Kompensationen genau einmal, in umgekehrter Reihenfolge ihrer Registrierung.

Damit gibt es weder doppelte noch fehlende Rückgaben, egal zwischen welchen Schritten abgebrochen wird.

### Beispiel: Einkaufen in der Bäckerei

```ron
Task(
    id: "shop.buy_bread",
    bind_at_start: { "shop": BestPlaceOfType("bakery"), "home": Home },
    conditions: [ AdmissionOpenOnArrival($shop), StaffOnDuty($shop) ],
    advertises: { "hunger": 35, "fun": 3 },
    allowed_in: ["shop"],
    steps: [
        Interact(id: "goods.take_bread", at: $shop, bind: "goods",
                 compensate: ReturnGoods($goods)),
        Queue(at: $shop, serves: "checkout.pay", bind: "counter"),
        Interact(id: "checkout.pay", at: $counter, discharges: [$goods]),
        GoTo($home),
        FirstOf([
            SubTask(task: "food.eat_now", pass: { "place": $home }),
            Interact(id: "pantry.store", at: $home),
        ]),
    ],
    max_duration: Minutes(120),
)
```

`AdmissionOpenOnArrival` ist erfüllt, wenn die geschätzte Ankunft vor dem letzten Einlass liegt (Ladenschluss minus 15 Spielminuten, siehe Randfälle) und die geschätzte Gesamtdauer im Laden vor Ladenschluss endet. Seit 2.5 (Notiz 0026) gilt das bei Betrieben gegen das Kundenfenster (Öffnungszeit geschnitten mit dem Dienst des Personals): Ankunft von außen vor dem letzten Einlass, Ende des Besuchs vor dem Ladenschluss. An Orten ohne Betrieb (Maklerbüro, Tafel) gilt die Öffnungszeit bei Ankunft und am Ende des Besuchs. `StaffOnDuty` verlangt, dass zu beiden Zeitpunkten jemand anderes im Dienst an diesem Laden ist.

Stand 2.3 (Notiz 0025, `content/tasks.ron`):

- Kein `GoTo($shop)` vorn: `Interact` reist selbst, und nur der erste Schritt reserviert seinen Slot schon während der Reise.
- Das Geld prüft die Kasse, nicht der Task: `checkout.pay` hat die Bedingung `MoneyCoversGoods` (die Haushaltskasse deckt den Preis aller unbezahlten Ware dieses Betriebs in der Tasche) statt eines festen `MoneyAtLeast`. Fehlt Geld beim Start der Kasse, vorn in der Schlange oder beim Abschluss, bricht der Task mit „Geld reicht nicht“ ab, und `ReturnGoods` legt die Ware zurück.
- `Queue` bindet die Kasse, an der bedient wird (`$counter`); `checkout.pay` bezahlt dort.
- Die Ware wird nicht übergeben: `food.eat` isst zuerst die Ware des laufenden Tasks (`ConsumeTag`), `pantry.store` legt eigene Ware mit Tag `food` aus der Tasche in den Vorrat. `food.eat_now` isst nur, wenn der Hunger es rechtfertigt, sonst wird eingelagert.
- `allowed_in: ["shop"]`: Eingekauft wird im Freizeitblock des Tagesplans, nicht in den Essensblöcken.

### Beispiel: Mangel als Vermieter beheben lassen

```ron
Task(
    id: "landlord.fix_reported_defect",
    bind_at_start: {
        "defect":   OldestOpenDefectOfOwnedUnit,
        "object":   DefectObject($defect),
        "tenant":   DefectReporter($defect),
        "building": BuildingOf($object),
    },
    advertises: { "duty": 40 },
    allowed_in: ["work", "free_time"],
    steps: [
        FirstOf([
            SubTask("repair.self", pass: { "object": $object }),   // nur mit Werkzeug, Ersatzteil und Recht
            Order(business_type: "craftsman", job: DefectRepair($object),
                  compensate: CancelOrder),
        ]),
        Wait(ObjectFlag($object, "broken", false), timeout: Days(3)),
        Interact(tag: "tenant.notify_fixed", target: $tenant, discharges: [$defect]),
    ],
    max_duration: Days(3),
)
```

Bricht dieser Task ab, bleibt der Mangel gemeldet (`$defect` wird nicht erledigt), ein vergebener Auftrag wird storniert, und die Reaktionszeit läuft weiter.

### Kosten- und Dauerschätzung

- **Wegkosten:** Summe der Ortsgraph-Routen vom aktuellen Ort über alle gebundenen Schritt-Orte, aus dem Routen-Cache.
- **Dauer:** Summe der erwarteten Schrittdauern plus geschätzter Wartezeit. Die Wartezeit ist aktuelle Schlangenlänge mal mittlere Bediendauer, bei `Order` die gemeldete Wartezeit des Betriebs; beides ist auch im abstrakten LOD bekannt.
- **Kosten in Geld:** Preise, Handwerkerkosten und Material gehen als Malus in die Bewertung ein, gewichtet mit Sparsamkeit und aktuellem Kontostand.
- **Erreichbarkeit:** Ein Task ist nur Kandidat, wenn alle gebundenen Ziele bei geschätzter Ankunft zugänglich sind; für Läden gilt dabei der letzte Einlass, nicht der Ladenschluss.

### Abbruch und Kompensationen

- **Abbruchgründe:** Laden schließt, Zeitlimit überschritten, Unterbrechung mit höherer Priorität, Ziel unerreichbar, Objekt defekt geworden, Ungeduld in der Warteschlange, Geld reicht nicht, Spieler bricht eigene Aktion ab.
- **Standard-Kompensationen:**
  - `ReturnGoods`: Ware mit `unpaid_goods` geht an den Ladenbestand zurück, in LOD 0 als kurze Rücklege-Aktion am nächsten Regal, in LOD 1 und 2 sofort. Kein Agent begeht unfreiwillig Ladendiebstahl.
  - `CancelOrder`: Vergebene Aufträge werden storniert; bereits angefallene Anfahrtskosten des Handwerkers bleiben bestehen.
  - Reservierungen und Warteschlangenplätze werden immer freigegeben, unabhängig von Kompensationen.
- **Halb erledigte Arbeit** bleibt als Objektzustand erhalten: halb geschippter Gehweg, halb gestrichene Wand. Verbrauchtes Material wird anteilig abgebucht.
- Nach dem Abbruch folgt eine neue Aktionswahl. Der abgebrochene Task erhält für 2 Spielstunden einen Malus, damit der Agent nicht sofort dasselbe versucht.

## Gegenstände, Tragen und Pfand

Jeder Gegenstand hat genau einen Ort: im Inventar einer Person, in einem Objekt oder lose in einem Raum mit Position. Aufheben, Ablegen und Wegwerfen sind Interaktionen mit demselben Vertrag für Spieler und NPCs; was jemand tragen kann, entscheidet die Simulation. Darauf baut das Pfand auf: Getränke kosten Pfand, leere Flaschen landen in der Welt, und wer sie zum Pfandautomaten bringt, bekommt das Pfand zurück. Das Geld dafür stammt aus einem geschlossenen Kreislauf, nie aus dem Nichts.

### Gegenstand und Ort

- Ein **Gegenstand** ist ein Posten mit stabiler ID (`ItemId`), Warentyp, Menge, Eigentümer und Ort. IDs vergibt ein Zähler im Zustand; sie werden nie wiederverwendet.
- Gleiche Posten am selben Ort dürfen zusammengefasst werden (Ladenbestand, Vorrat); die kleinere ID bleibt. Beim Teilen bekommt der abgeteilte Teil eine neue ID. Zusammenfassen und Teilen laufen nur in der sequentiellen, nach ID sortierten Phase. Lose Gegenstände werden nie zusammengefasst.
- Alle Gegenstände liegen in einer Ressource (`Items`, nach `ItemId` sortiert). Das Inventar einer Person oder eines Objekts ist eine Sicht darauf: alle Posten, deren Ort diese Person oder dieses Objekt ist.
- Der **Eigentümer** ist ein Haushalt oder ein Betrieb, oder er fehlt: Dann ist der Gegenstand herrenlos.

| Ort (`ItemLocation`) | Beispiel | Position |
| --- | --- | --- |
| `Carried { agent, slot }` | Flasche in der Hand, Brot in der Tasche | folgt der Person; `slot` ist linke Hand, rechte Hand, beide Hände oder Tasche |
| `InObject { object }` | Ware in der Auslage, Vorrat im Kühlschrank, Leergut im Pfandautomaten, Müll im Mülleimer | folgt dem Objekt |
| `Loose { room, pose, since }` | Flasche auf dem Gehweg, Karton im Treppenhaus | Raum (`PlaceId`) plus Position und Drehung um die Hochachse; `since` ist der Tick des Ablegens (für die Räumfrist) |

- **Orts- und Eigentumswechsel** laufen über eine einzige Funktion. Sie prüft erst und übernimmt dann; ein abgelehnter Wechsel ändert nichts.
- **Pose:** Die Simulation legt die Pose loser Gegenstände fest und rastet sie beim Übernehmen ein (Position auf 1 cm, Drehung auf 1°). Lose Gegenstände sind passiv: Sie bewegen sich nicht, fallen nicht um und wecken niemanden.
- **Warenerhaltung:** Die Menge je Warentyp, summiert über alle Orte, ändert sich nur durch Erzeugen (Lieferung, Backen, Rest nach Verbrauch), Verbrauchen und Abgänge (Leergut an den Großhandel, Entsorgung, Laufkundschaft, Wegzug). Erzeugungen, Verbrauch und Abgänge führt die Simulation je Warentyp und Grund in Zählern im Zustand; die Prüfung liest nur diese Zähler.

### Warentyp

Warentypen stehen in `goods.ron`. Für Tragen und Pfand kommen optionale Felder dazu:

| Feld | Bedeutung | Beispiel |
| --- | --- | --- |
| `size` | Größenklasse (siehe Tragkapazität) | Dose und 0,5-l-Flasche `Small`, 1,5-l-Flasche `Medium`, Getränkekasten `Bulky` |
| `deposit` | Pfandwert in Cent | Einweg (PET, Dose) 25, Mehrweg-Bierflasche 8, leerer Getränkekasten 150 |
| `remains` | Warentyp, der nach dem Verbrauch bleibt | `beer_bottle` → `beer_bottle_empty` |
| `model` | Modell für die Darstellung | `props/clutter/beer_bottle.glb` |

- Volle und leere Flasche sind verschiedene Warentypen. Der Pfandwert steht am leeren Typ; der volle verweist über `remains` darauf.
- Jeder Warentyp mit Pfandwert bekommt beim Laden den Tag `deposit`.

### Tragkapazität

Die Regeln liegen in `city_sim` und gelten für Spieler und NPCs gleich. Gewicht gibt es in Version 1.0 nicht: Ein Bewegungsmalus würde die gemeinsame Routenfunktion von Bewertung und Ausführung berühren.

| Größenklasse | Volumen | Wohin |
| --- | --- | --- |
| `Small` | 1 | Hand oder Tasche (Dose, 0,5-l-Flasche, Brötchen) |
| `Medium` | 2 | Hand oder Tasche (1,5-l-Flasche, Brot, Ersatzteil) |
| `Large` | – | nur Hand (Werkzeugkasten, Müllsack) |
| `Bulky` | – | nur beide Hände (Getränkekasten, Umzugskarton) |

- Jede Person hat zwei Handplätze. Ein `Bulky`-Gegenstand belegt beide und schließt jeden anderen Gegenstand in der Hand aus; die Tasche bleibt nutzbar.
- Das Taschenvolumen steht an der Person (`CarryCapacity`). Startwerte aus `balance.ron`: 6 für alle, 20 für Rollen mit eigener Ausrüstung (Flaschensammler).
- **Zielplatz:** Er ist Teil des Vertrags. Erlaubt ist jeder freie Platz, der den Gegenstand fasst. NPCs wählen nach einer festen Regel (Tasche, wenn sie passt, sonst eine freie Hand, rechte zuerst); der Spieler wählt über den Intent, Standard ist die Hand. `item.stow` lagert zwischen Hand und Tasche um.
- Mit den Startwerten bringt ein voller Gang mit Flaschen und Dosen (Tasche und beide Hände, ohne Getränkekasten) dem Spieler höchstens 2 €, einem Sammler etwa 5 €.

### Aufheben, Ablegen, Wegwerfen

Gegenstands-Interaktionen stehen wie alle Interaktionen in `interactions.ron`. Ihr Ziel ist ein Gegenstand statt eines Slots. „Eigener Gegenstand" heißt: Eigentum des eigenen Haushalts.

| Interaktion | Bedingungen | Wirkung |
| --- | --- | --- |
| `item.pick_up` | lose oder in einem öffentlichen Mülleimer; ein freier Platz fasst ihn; in Reichweite | Ort wird `Carried`; ein herrenloser Gegenstand wird Eigentum des Haushalts; ein fremder bleibt Eigentum des Eigentümers, und das Nehmen gilt als Diebstahl |
| `item.put_down` | getragen, nicht unbezahlt; Ablagepose gültig | Ort wird `Loose`; Eigentum bleibt |
| `item.discard` | getragen, eigener Gegenstand; Ablagepose gültig | Ort wird `Loose`; der Gegenstand wird herrenlos |
| `item.put_into` | getragen, eigener Gegenstand; Behälter nimmt den Warentyp an und ist nicht voll | Ort wird `InObject`; im öffentlichen Mülleimer herrenlos |
| `item.stow` | getragen; Zielplatz frei und passend | anderer Platz derselben Person (Hand ↔ Tasche) |
| `item.consume` | getragen, eigener Gegenstand | Bedürfnisgewinn des Warentyps; der `remains`-Typ entsteht am selben Platz mit demselben Eigentümer |

- Dauer je Gegenstand wenige Spielsekunden; Animation-Tags `pick_up` und `put_down`.
- **Unbezahlte Ware** gehört dem Betrieb. Sie kann weder abgelegt noch weggeworfen, in einen Behälter gelegt oder verzehrt werden. Zurück geht sie nur über `ReturnGoods`; Ware in der Auslage ist kein loser Gegenstand.
- **Fremde Gegenstände:** Diebstahl hat die Folgen aus „Konsequenzen und Grenzen" und Randfall-Regel 4. NPCs erzeugen für fremde Gegenstände keine Kandidaten.
- **Reservierung:** Wer einen Gegenstand aufheben will, reserviert ihn vor dem Losgehen wie einen Slot; je Agent gibt es weiterhin höchstens eine Reservierung. Konflikte im selben Tick löst dieselbe Auflösungsphase wie bei Slots (früheste geschätzte Ankunft, dann kleinste `AgentId`). Zwei Agenten nehmen nie denselben Gegenstand.
- **Ablagepose:**
  - Spieler: Der Intent trägt eine gewünschte Pose. Die Simulation prüft: höchstens 2 m von der Spielerpose, im aktuellen Raum, auf begehbarer Fläche, nicht in einem Möbel-Grundriss, nicht in einer Türöffnung. Ist sie ungültig, nimmt sie den nächsten gültigen Punkt vor den Füßen; gibt es keinen, lehnt sie mit Begründung ab.
  - NPC in LOD 0: vor den Füßen in Blickrichtung, mit denselben Prüfungen.
  - NPC in LOD 1 und 2: ein Punkt im Grundriss-Rechteck des Raums, gezogen aus dem `agent_rng` des ablegenden Agenten (eigener Strom, Tick eingemischt). Sobald Räume Möbel-Grundrisse kennen, gelten dieselben Prüfungen wie beim Spieler. Orte ohne Grundriss (Außenwelt) nehmen keine losen Gegenstände an.
  - Ungültige Posen aus einem Speicherstand oder nach einer Änderung der Möblierung versetzt die Simulation deterministisch auf den nächsten gültigen Punkt im Raum, beim Laden und nach jeder Möbeländerung.
- **Liegenlassen:** Wegwerfen gibt das Eigentum auf, Abstellen nicht. Ein eigener loser Gegenstand in einem öffentlichen Raum wird nach der Räumfrist herrenlos. Zieht ein Haushalt weg, werden seine losen Gegenstände herrenlos; Getragenes verlässt mit ihm das Viertel (Abgang „Wegzug").
- **Abbruch:** Getragene Gegenstände bleiben beim Agenten. Ein abgebrochener Task lässt nichts fallen; `ReturnGoods` gilt weiter für unbezahlte Ware.

### Pfand

**Kreislauf.** Pfand ist für den Betrieb ein Durchlaufposten:

| Schritt | Gegenstand | Geld | Strom |
| --- | --- | --- | --- |
| 1. Lieferung | Großhandel → Auslage | Betrieb zahlt Einkaufspreis und Pfand an die Außenwelt | `Wholesale`, `Deposit` |
| 2. Kauf | Auslage → Käufer | Käufer zahlt Preis und Pfand in einer Buchung an den Betrieb | im Viertel |
| 3. Trinken | volle Flasche → leere Flasche am selben Ort | – | – |
| 4. Rückgabe | getragen → Pfandautomat | Betrieb zahlt das Pfand an den Rückgeber | im Viertel |
| 5. Abholung | Pfandautomat → Großhandel, bei der nächsten Lieferung | Außenwelt erstattet dem Betrieb das Pfand | `Deposit` |

- **Laufkundschaft:** Neben dem pauschalen Zufluss (siehe Geldflüsse) kauft die Laufkundschaft Getränke je Stück: stündlich während der Öffnungszeiten eine feste Zahl aus dem Bestand, zu Preis (`WalkInCustomers`) und Pfand (`Deposit`). Ein Anteil wird im Viertel getrunken: Die leere Flasche entsteht herrenlos an einem öffentlichen Ort, gewählt aus einer gewichteten Liste (Haltestelle, Gehwege, Hof) mit einem eigenen Zufallsstrom des Betriebs. Der Rest verlässt das Viertel als Abgang „Laufkundschaft". Selten bleibt ein leerer Getränkekasten zurück; auch er kommt aus dem Bestand des Kiosks (mit Pfand geliefert, von der Laufkundschaft mit Pfand gekauft), sonst wären Warenerhaltung und Pfanddeckung verletzt. Liegt der Ort an seiner Obergrenze, kommt die Flasche in einen Mülleimer des Raums, sonst gilt sie als Abgang. Zahl, Anteil und Orte stehen in `balance.ron`; sie sind der wichtigste Regler für das Flaschenangebot, unabhängig von der Zahl der Bewohner.
- **Verfall:** Flaschen, die die Stadtreinigung räumt oder die mit einem Haushalt wegziehen, verlassen das Viertel. Ihr Pfand bleibt beim Großhandel; es gibt keinen Geldfluss.
- **Startbestand:** Leere Flaschen aus einem Szenario oder dem Einschwingen gelten als vor Spielbeginn gekauft.
- **Pfanddeckung:** Jeder Betrieb führt Pfandzähler im Zustand: bei Lieferungen gezahlt, von Käufern eingenommen, am Automaten angenommen (Pfandwert), ausgezahlt, abgeholt (Pfandwert), erstattet. Es gilt: Auszahlungen = Pfandwert der angenommenen Gegenstände; Erstattungen = Pfandwert des abgeholten Leerguts; Σ Erstattungen ≤ Σ bei Lieferungen gezahltes Pfand + Pfandwert des Startbestands. Leergut verlässt den Automaten nur zum Großhandel; dieselbe Flasche wird nie zweimal ausgezahlt. Der Automat zahlt nur aus dem Konto seines Betriebs.

**Pfandautomat** (Smart Object `deposit_machine` im Kiosk):

- `deposit.return` nimmt alle getragenen Gegenstände mit Pfand an, deren Warentyp der Automat kennt, bis zur Restkapazität. Dauer einige Spielsekunden je Gegenstand; Animation-Tag `use_machine`.
- Angenommenes Leergut gehört dem Betrieb des Automaten, bis es bei der Abholung das Viertel verlässt.
- Auszahlung direkt in die Haushaltskasse des Rückgebers; der Bon ist abstrahiert. Ein Pfandbon als Gegenstand, den die Kasse einlöst, ist eine spätere Erweiterung.
- Zugang nur bei geöffnetem Laden. Wer außerhalb sammelt, lagert das Leergut bis dahin, etwa in der eigenen Wohnung.
- **Kapazität:** Sammelbehälter mit Volumen (`Bulky` zählt 6), ausgelegt auf mindestens das Doppelte des erwarteten Leerguts zwischen zwei Abholungen. Ist er voll, setzt der Automat das Flag `full`, und `deposit.return` ist gesperrt („Automat voll"). Geleert wird er bei jeder Lieferung (Schritt 5).
- **Defekt:** Verschleißprofil wie jedes Smart Object. Ein defekter Automat sperrt `deposit.return`, bis er repariert ist.

**Woher die Flaschen kommen:**

- Der Kiosk verkauft Getränke: Wasser (1,5-l-PET, Einweg), Limonade (Dose), Bier (0,5-l-Mehrwegflasche). Durst stillt der Wasserhahn kostenlos; NPCs kaufen Getränke vor allem für Spaß, über einen Einkaufs-Task, und trinken vor dem Kiosk.
- Nach dem Trinken entscheidet eine **Leergut-Regel**, was mit der leeren Flasche passiert. Sie gilt nur für NPCs, ist deterministisch (Persönlichkeit plus `agent_rng`) und hat ihre Gewichte in `balance.ron`:

| Verhalten | Interaktion | begünstigt durch |
| --- | --- | --- |
| behalten und beim nächsten Kioskbesuch zurückgeben | `item.stow` | hohe Sparsamkeit, Platz in der Tasche |
| in den Mülleimer werfen | `item.put_into` | hohe Gewissenhaftigkeit |
| neben den Mülleimer stellen | `item.discard` | mittlere Gewissenhaftigkeit, Mülleimer im Raum |
| liegen lassen | `item.discard` | niedrige Gewissenhaftigkeit und Sparsamkeit |

- Behaltenes Leergut geben NPCs beim nächsten Kioskbesuch als ersten Schritt des Einkaufs zurück.
- **Öffentliche Mülleimer** (Objekttyp `street_trash_can`, vorläufig, Notiz 0086) stehen an Gehwegen und Haltestelle. Ihr Inhalt ist herrenlos. Ist ein Mülleimer voll, stellen NPCs die Flasche daneben.
- **Stadtreinigung:** ein System der Außenwelt ohne Agenten. Sie leert die öffentlichen Mülleimer an festen Wochentagen und räumt täglich um 04:00 herrenlose lose Gegenstände in Außenzonen, die älter als die Räumfrist aus `balance.ron` sind (Startwert 3 Spieltage). Abgang „Entsorgung", kein Geldfluss. Hausmülltonnen im Hof und der Hausmeister (`trash.empty`) kommen mit der Rolle Hausmeister.

**Sammeln:**

- Es gibt drei Wege, alle für jeden Agenten: einzeln aufheben (`item.pick_up`), einen Mülleimer durchsuchen (`trash_bin.search`) und einen Außenbereich absuchen (`area.collect_deposit`). NPCs sammeln über `area.collect_deposit`; der Spieler hebt meist einzeln auf und durchsucht Mülleimer selbst, kann aber auch `area.collect_deposit` automatisch ablaufen lassen.
- `trash_bin.search` (Slot `use`, 20 bis 40 Spielsekunden, Animation-Tag `search_bin`) nimmt herrenlose Gegenstände mit Pfand aus dem Mülleimer, bis kein passender Platz mehr frei ist; der Rest bleibt drin.
- `area.collect_deposit` sitzt an einem Außenbereich-Objekt (je öffentlicher Außenzone eines, Tag `public_outdoor`, zwei Slots, wie der Gehweg-Abschnitt beim Schneeschippen). Es nimmt herrenlose lose Gegenstände mit Pfand und den Inhalt der Mülleimer des Raums, bis die Tasche voll ist. Dauer: Suchzeit je Raum plus feste Zeit je Gegenstand.
- **Beanspruchen:** Beide Interaktionen beanspruchen beim Start in der sequentiellen Phase eine feste Menge Gegenstände bis zum freien Platz, nach `ItemId` sortiert; starten zwei Agenten im selben Tick, geht die kleinere `AgentId` vor. Beanspruchte Gegenstände sind für alle anderen gesperrt. Die Dauer folgt aus der Menge. Bei einem Abbruch gelten die bis dahin aufgehobenen Gegenstände (anteilig nach der vergangenen Zeit, nach `ItemId`) als genommen; der Rest wird frei.

**Flaschensammler:**

- Rolle `bottle_collector` ohne Lohn, mit den Pflichtaufgaben `deposit.collect_round` und `deposit.return_all`. Sie zählt nicht als Erwerbstätigkeit; Pfanderlöse zählen nicht als Einkommen für die Sozialleistung.
- Ein Sammler arbeitet höchstens zwei Blöcke zu je 2 Spielstunden am Tag zu festen Zeiten (Startwert 07–09 und 15–17 Uhr, Montag bis Samstag) und sucht je Runde eine Außenzone ab.
- Sammler wählen den öffentlichen Ort, den sie am längsten nicht besucht haben, nicht den mit den meisten Flaschen. Niemand weiß, wo Flaschen liegen, bevor er hinsieht.
- Sammler sind Konkurrenz für den Spieler: Was ein Sammler nimmt, fehlt dem Spieler. Wie viele Sammler ein Viertel hat, steht in der Viertel-Definition.

```ron
Task(
    id: "deposit.collect_round",
    bind_at_start: { "area": LeastRecentlyVisitedPlace(tag: "public_outdoor") },
    conditions: [ CarryFree(volume: 2) ],
    advertises: { "duty": 35 },
    allowed_in: ["work"],
    steps: [
        GoTo($area),
        Interact(tag: "area.collect_deposit", at: $area),
    ],
    max_duration: Minutes(45),
)

Task(
    id: "deposit.return_all",
    bind_at_start: { "shop": BestPlaceOfType("kiosk") },
    conditions: [ AdmissionOpenOnArrival($shop), InventoryHasTag("deposit") ],
    advertises: { "duty": 30 },
    allowed_in: ["work", "errand"],
    steps: [
        GoTo($shop),
        Interact(id: "deposit.return", at: $shop),
    ],
    max_duration: Minutes(60),
)
```

### LOD, Grenzen und Speicherung

- Lose Gegenstände sind in allen LOD-Stufen derselbe Zustand. In LOD 0 geht ein Agent zur Pose des Gegenstands; in LOD 2 dauert das Aufheben eine feste Zeit je Gegenstand plus eine Suchzeit je Raum; LOD 1 rechnet wie LOD 2 mit interpolierter Position. Der LOD-Äquivalenztest vergleicht das gesammelte Leergut je Sammler.
- Lose Gegenstände erzeugen keine Weckzeiten. Laufkundschaft, Stadtreinigung und Leerung laufen auf absoluten Takten (stündlich, täglich 04:00, feste Wochentage) und arbeiten nach `ItemId` sortiert. Der Ereignissprung bleibt unberührt.
- **Obergrenzen** (Startwerte in `balance.ron`): höchstens 40 lose Gegenstände je öffentlichem Raum, 100 je privatem Raum und 400 in allen öffentlichen Räumen des Viertels. An der Grenze legen NPCs nichts mehr lose ab (Mülleimer oder behalten); der Spieler bekommt die Ablehnung mit Begründung. Die Stadtreinigung räumt bei Überschreitung die ältesten herrenlosen Gegenstände zuerst.
- **Speicherung:** `Items`, der ID-Zähler, Reservierungen und Beanspruchungen von Gegenständen, die Waren- und Pfandzähler und das Besuchsgedächtnis der Sammler gehören zum deterministischen Zustand (Hash, Speicherstand). Einige Hundert lose Gegenstände und einige Tausend Posten in Beständen sind für Speicher und Hash unkritisch.

### Darstellung und Spieler

- Die Brücke zeigt lose Gegenstände in geladenen Gebäuden und Außenzonen als instanzierte Props (`model` des Warentyps) an ihrer Simulations-Pose.
- Getragene Gegenstände des Spielers erscheinen vor der Kamera: in der linken oder rechten Hand, `Bulky` mittig mit beiden Händen. Bis zum Hände-Rig (Phase 3b) ist das nur das Prop.
- **Aufheben:** Raycast vom Fadenkreuz (2 m) auf einen vereinfachten Kollider des Gegenstands; Kontexthinweis mit Pfandwert („Aufheben – Pfand 0,25 €"), ausgegraut mit Begründung („Hände voll"); bei fremden Gegenständen mit Warnung („Gehört jemandem – Diebstahl", im MVP gesperrt).
- **Ablegen:** Das Frontend schlägt per Raycast eine Pose vor (Boden im Blick, höchstens 2 m) und sendet sie mit dem Intent `UseItem`. Die Simulation bestimmt die endgültige Pose.
- **Physik nur zur Darstellung:** Das Frontend darf den Weg von der Hand zur Pose als Fallbewegung zeigen, auch mit Avian. Nach höchstens einer Echtsekunde steht das Prop exakt auf der Simulations-Pose. Physik-Ergebnisse gehen nie in die Simulation zurück. Werfen gibt es in Version 1.0 nicht.
- Mülleimer und Pfandautomat sind normale Interaktionen im Fadenkreuz; die Auszahlung erscheint als Nachricht und im Kontostand.

**Umsetzung:** Simulation in Phase 2a, Darstellung loser Gegenstände in Phase 3a, Hände-Rig mit gehaltenem Gegenstand in Phase 3b, Spieler in Phase 4.

## Randfälle und Rückfallregeln

Lebenssimulationen scheitern an Randfällen, nicht am Normalfall; die Regeln 1 bis 3 sind verbindlich, bevor Phase 2b abgeschlossen wird, Regel 5 folgt mit Phase 3a, Regel 4 mit Phase 4; jede Regel bekommt einen eigenen Szenario-Test.

### 1. Öffnungszeiten und Ladenschluss

- **Letzter Einlass:** 15 Spielminuten vor Ladenschluss (Startwert) schließt die Zugangsregel für neue Kunden; Tasks mit Ankunft danach werden gar nicht erst Kandidaten.
- Wer bereits im Laden ist, darf seinen Task beenden. Das Kassenpersonal bleibt, bis die Schlange leer ist; das verlängert seine Schicht. Gehalten wird ab dem letzten Einlass, solange Kundschaft im Laden, in der Schlange oder an der Kasse ist; Wartende werden auch nach Ladenschluss noch bedient (Notiz 0026).
- Zum Ladenschluss erhalten verbliebene Kunden das Abbruchereignis „Laden schließt": Ware zurücklegen (Rollback `ReturnGoods`), Laden verlassen.
- Niemand wird eingeschlossen: Zugangsregeln gelten nur für das Betreten. Der Weg nach draußen ist für Anwesende immer offen; abgeschlossene Außentüren lassen sich von innen öffnen.
- Stand 2.5 (Notiz 0026): Ein Abbruch durch den Ladenschluss hat keinen Malus. Wer nach Schluss ohne Task im Laden steht, verlässt ihn über den Task `shop.leave`. Die Regel gilt nur für Betriebe; Randfall 3: Fehlt das ganze Personal, öffnet eine Aushilfe (Notiz 0094).

### 2. Haushalts-Koordination

- Gemeinsame Aufgaben (Einkaufen, Kochen, Abwasch, Kinder zur Schule bringen, Miete überweisen) sind **Haushaltsaufgaben** mit genau einer zuständigen Person.
- Das Haushaltssystem verteilt sie bei der Tagesplanung um 04:00 nach Verfügbarkeit im Plan, Rolle und Persönlichkeit und reserviert sie für die zuständige Person.
- Spontaner Bedarf (Kühlschrank leer, Toilette verstopft) erzeugt eine offene Haushaltsaufgabe. Das erste Mitglied, das sie in seiner Aktionswahl beansprucht, bekommt sie; für alle anderen ist sie reserviert. Die Beanspruchung läuft durch dieselbe deterministische Auflösungsphase wie Slot-Reservierungen.
- Erledigt die zuständige Person die Aufgabe nicht in ihrem Zeitfenster, wird sie neu verteilt.
- Der Spieler gehört in Version 1.0 keinem Mehrpersonen-Haushalt an; für ihn entfallen Haushaltsaufgaben.
- Stand 2.6 (Notiz 0027): Haushaltsaufgaben sind „Vorräte einkaufen“ (Kiosk) und „Tafel“; Kochen ist je Person und keine Haushaltsaufgabe. Höchstens eine aktive Aufgabe je Haushalt, höchstens zwei erledigte je Tag. Die Verteilung um 04:00 nutzt keinen Zufall (Verfügbarkeit, Rolle, Gewissenhaftigkeit, `AgentId`); den Task sieht nur die Zuständige. Wer die Frist verpasst oder vor der Zahlung abbricht, bekommt sie an dem Tag nicht noch einmal zugeteilt; eine offene Aufgabe darf auch diese Person nehmen (Notiz 0032).

### 3. Wirtschaftliche Ausfälle und Sackgassen

- **Klare Finanzflüsse:** Betriebe zahlen ihre Löhne selbst; Pendler werden von der Außenwelt bezahlt; Sozialleistungen kommen von der Stadt (siehe Wirtschaft).
- **Betrieb im Minus:** Liegt das Betriebskonto 7 Spieltage unter null, verkürzt der Betrieb seine Öffnungszeiten; nach 21 Spieltagen schließt er, die Angestellten werden arbeitslos, die Ladenfläche wird frei und inseriert.
- **Mittellose Bewohner:** Sozialleistung sichert den Grundbedarf; die Tafel gibt zu festen Zeiten kostenloses Essen aus; die Notunterkunft bietet Schlafplatz und Dusche. Damit bleibt die Szenario-Erwartung zu Hunger auch bei Geldmangel erfüllbar.
  Stand 2.6 (Notiz 0027): Die Tafel gibt Haushalten mit weniger als 50 € je Mitglied in der Kasse Zutaten bis zum Ziel aus (Warenzufluss, kein Geld); Haushalte ohne Wohnung bekommen essfertige Portionen (Notiz 0070). Die Notunterkunft steht auch Haushalten offen, deren Bett oder Bad fehlt oder kaputt ist. Das Szenario „Ohne Geld, 14 Tage“ prüft das Netz.
- **Zahlungsunfähige Mieter:** Mahnwesen und Räumung wie im Kapitel Wirtschaft.
- **Zahlungsunfähige Eigentümer:** Kann ein Eigentümer Grundsteuer oder Kreditraten drei Wochen nicht zahlen, wird das Gebäude zwangsversteigert; laufende Mietverträge gehen auf den Käufer über.
- **Personalausfall:** Ist kein Inhaber einer Pflichtrolle verfügbar (Krankmeldung, nicht erschienen, blockiert), springt eine Aushilfe aus dem Pool der Arbeitslosen ein; der Spieler kann solche Schichten über das Schwarze Brett annehmen. Findet sich innerhalb von 30 Spielminuten niemand, schließt der Betrieb vorübergehend und zeigt „Heute geschlossen".
- **Lieferausfall:** Ausverkaufte Waren verschwinden aus den Kandidaten; Kunden weichen auf andere Läden aus.
- **Handwerker ausgelastet:** Aufträge stehen in einer Warteschlange des Betriebs; die gemeldete Wartezeit fließt in die Task-Bewertung, damit Eigentümer auf Selbstreparatur ausweichen können.

### 4. Der Spieler als Störfaktor

- **Physische Blockade:** Steht der Spieler länger als 120 Ticks (4 Echtsekunden bei 1×) in einem Durchgang, den NPCs passieren wollen, bittet ein NPC per Sprechblase um Platz. Danach behandeln NPCs den Spieler beim Ausweichen als weiches Hindernis und gleiten sichtbar an ihm vorbei, statt festzustecken.
- **Entwendete Arbeitswerkzeuge:** Gegenstände haben Eigentümer. Nimmt der Spieler einen fremden Gegenstand unerlaubt (etwa die Schaufel des Hausmeisters), gilt das als Diebstahl. Der Eigentümer beschafft nach einem Spieltag Ersatz; bis dahin wählt die betroffene Rolle einen Ersatz-Task (Salz streuen statt schippen) oder lässt die Aufgabe aus und meldet sie.
- **Reservierungen:** Der Spieler reserviert Slots und Warteplätze wie jeder NPC. Bleibt er 30 Echtsekunden inaktiv an einem reservierten Slot, verfällt die Reservierung.
- **Möbel als Blockade:** Platzierungen, die Türen, Fluchtwege oder Slots versperren, lehnt die Simulation ab (siehe Einrichten).

### 5. Türen und Innenraumlicht

- **Türen ohne Kollisions-Deadlocks:** Türblätter haben keine Kollision. Türen öffnen sich animiert, sobald ein Agent das Portal-Segment betritt, und schließen sich 2 Echtsekunden nachdem es frei ist. Drehtüren schwingen optisch immer vom Gehenden weg; Läden haben Schiebetüren.
- **Abgeschlossene Türen** blockieren über den Portal-Zustand im Ortsgraph und eine unsichtbare Kollisionsfläche in der Öffnung, nie über das Türblatt.
- **Durchgänge** mit Türen sind Engstellen und werden reserviert (siehe Navigation).
- **Innenraumlicht:** Jeder Raum hat einen Tageslichtanteil von 0 bis 1 aus Fensterfläche und Raumgröße. Licht geht an, wenn der Raum belegt ist und Außenhelligkeit mal Tageslichtanteil unter einer Schwelle liegt. Ein Keller (Anteil 0) ist bei Belegung immer beleuchtet; ein Raum mit großen Fenstern erst in der Dämmerung. Läden sind während der Öffnungszeiten immer beleuchtet. Licht verbraucht Energie und erzeugt Kosten für die Vertragspartei.

### Langzeitzustand

Die Bevölkerung altert nicht, und es gibt weder Geburten noch Todesfälle. Veränderung über Spielmonate entsteht durch Ein- und Auszüge, Beziehungen, Jobwechsel, Betriebsschließungen und -ansiedlungen, Ersparnisse, Verfall und Renovierung sowie die Jahreszeiten.

## Navigation

Navigation läuft zweistufig: Ein Ortsgraph aus Räumen und Türen plant die Route grob und funktioniert für jeden NPC in jeder LOD-Stufe; ein lokales Navmesh plant die Feinbewegung im aktuellen Raum nur für voll simulierte NPCs. Weil der Spieler Möbel umstellt, muss das Navmesh eines Raums zur Laufzeit deterministisch neu aufgebaut werden können. Das Backend steckt hinter einem eigenen Trait.

### Ebene A: Ortsgraph

- A\*-Suche über Räume als Knoten und Türen, Treppen, Hinterhof-Durchgänge, Gehweg-Übergänge und die Tram als Kanten.
- Kantenkosten: Länge, Zustand (geschlossene Tür plus Zeit, abgeschlossene Tür nur mit Schlüssel), Wetter (ungeräumter Gehweg teurer), Gedränge.
- Zugangsregeln werden bei der Suche ausgewertet: Personalräume nur für Personal, Wohnungen nur für Haushalt, Eigentümer und Eingeladene, Läden nur während der Öffnungszeiten, Gebäude mit Hausverbot nie.
- Ergebnis: Folge von Räumen und Portalen. Für abstrakt simulierte NPCs reicht das, um Reisedauer und Ankunft zu berechnen.
- Häufige Routen (Wohnung → Arbeitsplatz) werden pro Agent gecacht und bei Graphänderungen invalidiert.

### Ebene B: Lokales Navmesh

- Ein Navmesh pro Raum (zusammengefasst pro Stockwerk) und eines pro Außen-Chunk.
- Grundlage ist die Kollisionsgeometrie aus Blender; der Import erzeugt die Navmeshes offline und speichert sie als Cache.
- **Laufzeit-Kachelaktualisierung:** Ändert sich die Möblierung eines Raums (Platzierung durch Spieler oder Bewohner-Generator, Renovierung), baut die Simulation nur die Kachel dieses Raums neu auf. Der Neuaufbau ist deterministisch (gleiche Eingabe ergibt bitgleiches Ergebnis), läuft asynchron mit Zielwert unter 50 ms und wird genau 4 Ticks (2 Spielsekunden, bei 1× rund 133 ms) nach dem auslösenden Intent übernommen. NPCs im Raum pausieren ihre Pfadplanung so lange.
- Türen sind Portale zwischen Navmeshes; ihr Zustand wird über den Ortsgraph geregelt, nicht durch Neuberechnung.
- Der NPC plant nur bis zum nächsten Portal; beim Durchschreiten wechselt er auf das Navmesh des nächsten Raums.

### Spieler-Bewegung

Der Spieler bewegt sich nicht über das Navmesh, sondern mit dem kinematischen First-Person-Controller aus `city_physics`. Seine Position geht pro Tick als Intent in die Simulation ein (siehe Persistenz). Aus dieser Pose bestimmt `city_sim` pro Tick deterministisch den aktuellen Raum (`Location` mit `PlaceId`) über die Raumvolumen des Imports; daran hängen Raumtemperatur, Innenraumlicht, Zugangsregeln, Ladenschluss, LOD-Fokus und die Erkennung von Einbrüchen. Manuelle Steuerung gibt es nur bei Zeitfaktor 1×. Für NPCs ist er ein dynamisches Hindernis wie andere Agenten.

### Lokales Ausweichen

- Reziprokes Ausweichen nach dem ORCA-Verfahren nur in offenen Bereichen: Außenzonen, Hinterhöfe, große Räume.
- **Engstellen-Segmente:** Der Import markiert alle Navmesh-Bereiche mit weniger als 2 m Gangbreite (Flure, Treppenhäuser, Ladengänge, Küchen) als Engstelle. Eine Engstelle wird wie eine Tür reserviert: Wer zuerst reserviert, geht; Entgegenkommende warten am Wartepunkt davor.
- Feste Warteplätze (Warteschlangen, Tram-Haltestelle) verhindern Pulkbildung.

### Festhänger-Erkennung (Stuck Recovery)

Jeder Agent in LOD 0 wird auf Fortschritt zum nächsten Wegziel überwacht; die Schwellen sind in Ticks festgelegt und damit deterministisch.

1. **48 Ticks** (1,6 Echtsekunden bei 1×) ohne Fortschritt: seitlichen Ausweichpunkt ansteuern.
2. **96 Ticks:** Kollisionsradius gegenüber anderen Agenten halbieren.
3. **144 Ticks:** Durchgleiten – Agent-zu-Agent-Kollision für diesen Agenten aus, bis er wieder frei ist; optisch kaschiert durch seitliches Drehen.
4. **360 Ticks:** Pfad über eine Alternativroute neu planen oder den Task mit Abbruchgrund „Ziel unerreichbar" beenden (Rollback-Regeln greifen).

Jeder Festhänger ab Stufe 2 erscheint mit Ort im Viertel-Monitor; Häufungsorte zeigen Layout- oder Einrichtungsfehler.

### Treppen

Treppen sind Ortsgraph-Kanten mit eigener Geschwindigkeit (60 % der Gehgeschwindigkeit) und eigener Animation; Treppenhäuser sind Engstellen. Aufzüge gibt es in Altbauten des Viertels in Version 1.0 nicht.

### Abstraktionsschicht

```rust
pub trait NavBackend: Send + Sync + 'static {
    /// Navmesh aus Kollisionsgeometrie erzeugen (Import-Schritt, offline)
    fn build(&self, input: &NavBuildInput, settings: &NavSettings) -> Result<NavMeshData, NavError>;
    /// Eine Raum-Kachel nach Möbeländerung neu aufbauen (Laufzeit, deterministisch)
    fn rebuild_tile(&self, mesh: &mut NavMeshData, tile: TileId, input: &NavBuildInput) -> Result<(), NavError>;
    /// Pfad innerhalb eines Navmeshs bis zu einem Zielpunkt (z. B. Portal)
    fn find_path(&self, mesh: &NavMeshData, from: Vec3, to: Vec3, agent: &AgentShape) -> Option<NavPath>;
    /// Nächsten begehbaren Punkt finden (für Slots, Spawnpunkte, Ladekorrekturen)
    fn nearest_walkable(&self, mesh: &NavMeshData, point: Vec3) -> Option<Vec3>;
}
```

Simulation und Frontend kennen nur diesen Trait. `NavMeshData` ist ein eigenes, serialisierbares Format; das Backend übersetzt intern.

### Spike in Phase 0: Backend-Auswahl

| Kandidat | Ansatz | Stand laut Dokumentation | Zu prüfen |
| --- | --- | --- | --- |
| [vleue\_navigator](https://docs.rs/crate/vleue_navigator/latest) | Polyanya-Pfadsuche, Navmesh aus glTF-Mesh oder Hindernissen | Kompatibilitätstabelle reicht bis Bevy 0.18 | Läuft es mit Bevy 0.20? Kachel-Neuaufbau? Determinismus? |
| [oxidized\_navigation](https://docs.rs/crate/oxidized_navigation) | Recast-artige, kachelbasierte Laufzeit-Erzeugung aus Avian- oder Rapier-Kollidern | Version 0.12 unterstützt Bevy 0.15 | Pflegestand, Portierungsaufwand, Determinismus des Kachelaufbaus |
| Eigenes Binding an recastnavigation | Recast/Detour über FFI, unabhängig von Bevy, kachelbasiert | Industriestandard | Aufwand für Binding und Build auf Windows und Linux, Determinismus |
| Eigene Implementierung | Navmesh aus Bodenflächen minus Möbel-Grundrissen + A\* auf Polygonen | Volle Kontrolle, Räume sind klein und rechtwinklig | Aufwand, Qualität bei Treppen und schrägen Flächen |

**Bewertungskriterien:** Bevy-0.20-tauglich ohne Fork, Unabhängigkeit vom Bevy-Release-Rhythmus, deterministischer Kachel-Neuaufbau unter 50 ms, Offline-Erzeugung mit Cache, Pfadqualität im Testraum mit Möbeln und 1,2 m breitem Flur, Anfragen pro Millisekunde, Lizenz.

**Entscheidungsregel:** Gewinnt kein Kandidat klar, fällt die Wahl auf den Bevy-unabhängigsten Ansatz mit deterministischem Kachelaufbau.

### Performance-Regeln

- Pfadanfragen laufen asynchron auf dem Task-Pool; pro Frame gibt es ein festes Kontingent (Startwert 32 Anfragen).
- NPCs, die auf einen Pfad warten, beginnen eine kurze Übergangsanimation statt stillzustehen.
- Abstrakt simulierte NPCs nutzen nie Ebene B.

## Simulations-LOD

Im kleinen Viertel ist das LOD vor allem ein Werkzeug für Innenräume, Zeitraffer und Außenwelt: Voll simuliert wird das Gebäude des Spielers und seine unmittelbare Umgebung, das übrige sichtbare Viertel läuft vereinfacht, verschlossene Gebäude und die Außenwelt laufen ereignisgetrieben. Alle Stufen nutzen dieselben Verträge und dieselbe Gehgeschwindigkeit in Spielzeit, damit das Ergebnis eines Tages nicht davon abhängt, wo der Spieler hinsieht.

### Die drei Stufen

| Stufe | Wann | Position | Bewegung | Interaktionen | Takt |
| --- | --- | --- | --- | --- | --- |
| LOD 0 – Voll | Gebäude, in dem sich ein Fokuspunkt befindet (alle Stockwerke), plus Außenbereich im Radius von 35 m | Exakte 3D-Position | Navmesh, Engstellen, Ausweichen, Animation | Mit Slots, Animation, laufenden Effekten | Jeder Tick |
| LOD 1 – Vereinfacht | Außenbereich und gestreamte Gebäude bis 80 m | Interpolierte Position entlang der Ortsgraph-Route | Lineare Interpolation zwischen Portalen, keine Animation | Mit Slot-Reservierung, Dauer und Effekten | Alle 40 Ticks (20 Spielsekunden) |
| LOD 2 – Abstrakt | Nicht gestreamte Gebäude, Außenwelt | Nur aktueller Raum | Reisedauer aus dem Ortsgraph, Ankunft als Ereignis | Start und Ende als Ereignisse | Ereignisgetrieben |

- **Budget-Grenze:** höchstens 80 Agenten gleichzeitig in LOD 0 (Startwert). Darüber werden die vom Fokus am weitesten entfernten auf LOD 1 gesetzt.
- Bei 150 bis 300 Bewohnern sind typischerweise 10 bis 40 Agenten in LOD 0, 40 bis 120 in LOD 1, der Rest in LOD 2.

### Ereignisgetriebener Scheduler für LOD 2

- Jeder abstrakte Agent hat einen `next_wake: SimTime`. Alle stehen in einer Prioritätswarteschlange (Binärheap, sortiert nach Weckzeit und `AgentId`).
- Pro Tick werden nur Agenten geweckt, deren Weckzeit erreicht ist.
- Bedürfnisse und Status-Effekte werden beim Wecken analytisch fortgeschrieben (Wert beim letzten Wecken minus Abbaurate mal vergangene Zeit, Status-Multiplikatoren eingerechnet).
- Ressourcen bleiben konsistent: Ein abstrakter Kunde reserviert den Kassen-Slot für die Dauer des Bezahlens, ein abstrakter Bäcker verbraucht Mehl, eine abstrakte Heizung verschleißt.

### Übergänge

**Aufstufen (LOD 2 → 1 → 0):**

1. Laufenden Task und Schritt bestimmen. Ist der Agent an einem Objekt tätig, wird er an dessen Slot gesetzt und die Animation an der Stelle gestartet, die dem Fortschritt entspricht.
2. Ist der Agent unterwegs, wird seine Position auf der Route aus Startzeit und Gehgeschwindigkeit berechnet und auf den nächsten begehbaren Punkt projiziert.
3. Bedürfnisse und Status-Effekte werden auf den aktuellen Stand gebracht.

**Abstufen (LOD 0 → 1 → 2):**

1. Fortschritt der laufenden Interaktion in Restdauer umrechnen.
2. Restweg im Ortsgraph in Restreisezeit umrechnen.
3. `next_wake` setzen und in die Prioritätswarteschlange einreihen.

### Regeln gegen sichtbare Fehler

- **Hysterese:** Aufstufen auf LOD 0 bei 35 m, Abstufen erst bei 45 m; LOD 1 bis 80 m, Abstufen auf LOD 2 bei 95 m.
- **Aufstufen vor Sichtbarkeit:** Ein Gebäude wird aufgestuft, sobald ein Fokuspunkt sein Grundstück oder Treppenhaus betritt, nicht erst an der Wohnungstür.
- **Keine Teleports im Blickfeld:** Weicht eine berechnete Position stark von einer bereits sichtbaren ab, wird der NPC über einige Sekunden an die richtige Stelle geführt.

### LOD-Fokus und Zeitfaktor

- **Fokuspunkte statt Kamera:** Die LOD-Zuweisung hängt nur vom Simulationszustand ab. Fokuspunkte sind die Position des Spieler-Agenten (Intent pro Tick) und im Beobachtermodus ein Beobachter-Fokus, den das Frontend per Intent `SetFocus` setzt, sobald die Kamera die Chunk-Zelle (16 m) wechselt. Damit ist das LOD Teil des deterministischen Verlaufs.

| Zeitfaktor | LOD-Regel | Darstellung |
| --- | --- | --- |
| 1× | LOD 0 im Fokusbereich, sonst wie oben | Volle Darstellung mit Animation |
| 5× | Höchstens LOD 1; der LOD-0-Bereich wird zu LOD 1 | Figuren gleiten entlang ihrer Routen, nur Standposen |
| 20× | LOD 1 im Radius 35 m um den Fokus, sonst LOD 2 | Zeitraffer-Ansicht, Figuren nur in der Nähe |
| 120× | LOD 2 für alle Agenten außer dem Spieler-Agenten (LOD 1) | Schlaf- und Abwesenheitsblende, Uhr läuft sichtbar |

- Der Zeitfaktor ist selbst ein Intent (`SetTimeScale`). Weil die Tick-Länge fest ist, ändert ein Wechsel nur die Ticks pro Echtsekunde und über die Tabelle die LOD-Stufen.

### LOD-Äquivalenztest

Ein automatischer Test simuliert dasselbe Viertel mit demselben Seed zweimal über 14 Spieltage: einmal alle Agenten in LOD 1, einmal alle in LOD 2. Verglichen werden Arbeitsstunden pro Rolle, Mahlzeiten pro Person, Umsatz pro Betrieb, Schlafstunden, Wegzeiten, gezahlte Mieten, Defekte, Mieterzufriedenheit und gesammeltes Leergut je Sammler. Jede Kennzahl darf höchstens 5 % abweichen (Startwert). LOD 0 wird stichprobenartig in kleineren Szenarien gegen LOD 1 geprüft. Weil hier zwei verschiedene Konfigurationen verglichen werden, gilt der Test statistisch, nicht bitgenau (siehe Determinismus).

## Gebäude- und Content-Pipeline

Blender ist der Editor für Gebäude, Wohnungen und Bauelemente; ein Import-Schritt (`city_import`) macht daraus Simulationsdaten, Navmesh-Caches und Render-Szenen. Weil jedes der 25 bis 40 Gebäude begehbar und renovierbar ist, sind Bauelemente, Einheiten und Zustandsstufen Teil der Konventionen.

### Modularer Baukasten

- Grundraster 0,5 m; Wandmodule 1 m und 2 m breit; Stockwerkshöhe 3,2 m (Altbau); Türöffnungen 1 m; Fenster 1 m und 1,5 m.
- Modulfamilien: Außen- und Innenwände, Böden, Decken, Treppenhäuser, Dächer, Fassaden, Schaufenster, Hinterhof-Elemente, Keller.
- Jedes Wand-, Boden- und Fenstermodul ist ein **Bauelement** mit Zustand; Zustandsstufen (gut, abgenutzt, verfallen) werden über Material-Parameter dargestellt (Schmutz, Risse, Abplatzungen, Rost), nicht über getrennte Modelle.
- Möbel und Geräte sind eigenständige Assets mit Kollisionsform, Slots, Smart-Object-Typ und Platzierungsfläche.
- Ein visueller Stil für alle Module (siehe offene Entscheidung „Grafikstil").

### Blender-Konventionen

| Element | Konvention | Custom Property (landet in glTF `extras`) |
| --- | --- | --- |
| Gebäude | Eine `.blend`-Datei pro Gebäude, eine Collection pro Stockwerk | `building_id`, `building_type`, `floors`, `year_built` |
| Einheit | Collection `UNIT_<name>` mit allen Räumen der Wohnung oder Ladenfläche | `unit_id`, `unit_type` (flat, shop, common), `area_m2` |
| Raum | Unsichtbares Volumen-Objekt `ROOM_<name>` | `room_id`, `room_type`, `access`, `capacity`, `heating_zone` |
| Tür / Durchgang | Leeres Objekt `PORTAL_<name>` in der Öffnung | `portal_kind` (door, slide, arch, stairs), `connects` (zwei `room_id`), `lockable` |
| Bauelement | Modul-Instanz aus dem Baukasten | `element_kind` (wall, floor, window, door, pipes), `start_condition` |
| Fest eingebautes Smart Object | Verknüpfte Instanz (Heizkörper, Toilette, Herd, Spüle) | `smart_object` (Typ-ID aus RON), `fixture: true`, `start_condition` |
| Bewegliches Smart Object | Verknüpfte Instanz (Bett, Tisch, Regal) | `smart_object`, `movable: true` |
| Slot | Leeres Objekt als Kind des Props, meist schon im Prop-Asset | `slot_id`, `pose`, `binding` |
| Begehbarer Boden | Kollisions-Mesh `NAV_<name>` | `nav_walkable: true` |
| Kollision | Vereinfachte Mesh-Objekte `COL_<name>` | `collider` mit Wert `box`, `convex` oder `mesh` |
| Außenbereich | Gehweg-Abschnitte und Hofflächen als eigene Objekte | `zone_type` (sidewalk, yard), `snow_zone: true` |

Zu prüfen in Phase 0: ob ein bestehendes Blender-Addon für Bevy-Komponenten (etwa Skein) die Custom Properties komfortabler macht, oder ob ein kleines eigenes Blender-Python-Panel genügt.

### Import-Schritt `city_import`

1. glTF-Dateien einlesen, `extras` auslesen.
2. Einheiten, Räume, Portale, Bauelemente, Smart Objects und Slots extrahieren → **Gebäude-Definition** (RON) mit Ortsgraph-Fragment.
3. Pro Raum den **Tageslichtanteil** aus Fensterfläche und Raumgröße berechnen; **Engstellen** unter 2 m Gangbreite markieren.
4. Navmesh-Kacheln pro Raum erzeugen → **Navmesh-Cache** (binär).
5. Render-Szene ohne Hilfsobjekte erzeugen → **Szene** für `city_view`.
6. **Validator** ausführen; bei Fehlern bricht der Import mit Datei, Objekt und Regel ab.
7. Hash pro Quelldatei speichern; unveränderte Gebäude werden übersprungen.

### Viertel-Layout

- Gebäude werden im Viertelplaner (`city_planner`) auf Parzellen gesetzt; das Layout (`district.ron`) enthält Blöcke, Straßen, Hinterhöfe, Parzellen, Gebäude-Instanzen, Eigentümer und Startzustände.
- **Startzustand pro Gebäude:** ein Verwahrlosungsgrad (0 bis 1), aus dem der Generator die `condition` aller Bauelemente und Smart Objects ableitet, mit Streuung pro Objekt. Kaufbare Bruchbuden entstehen so ohne Handarbeit.
- Außenzonen (Gehwege, Hofflächen) entstehen aus Straßen und Höfen automatisch und werden in den Ortsgraph eingehängt.

### Innenraum-Varianten

- Wohnungen entstehen aus Grundriss-Vorlagen (1-, 2-, 3-Zimmer, Altbau und Hinterhaus) plus Möbel-Sets (Bruchbude, einfach, gemütlich, gehoben).
- Der Bewohner-Generator wählt pro Wohnung Set und Zustand passend zu Haushalt und Einkommen; eingezogene Bewerber bringen ihr Möbel-Set mit, ausziehende nehmen es mit.
- So genügen einige Dutzend Vorlagen und Sets für alle Wohnungen des Viertels.

### Charaktere und Animation

- Ein einheitliches Humanoid-Rig für alle NPCs; Varianten über austauschbare Meshes (Kleidung, Haare), Farben und Proportionen innerhalb fester Grenzen.
- Der Spieler hat in First-Person nur ein Hände-Rig mit gehaltenem Gegenstand; eine vollständige Spielerfigur wird nur für Spiegel und Schatten als einfache Variante gebraucht.
- Animationsbibliothek mit Tags, die den Animation-Tags der Interaktionen entsprechen: `idle`, `walk`, `walk_fast`, `stairs_up`, `stairs_down`, `sit_down`, `sit_idle`, `stand_up`, `talk`, `wave`, `cook`, `eat`, `drink`, `wash`, `sleep`, `scan_items`, `pay_at_counter`, `shovel_snow`, `repair_kneel`, `repair_stand`, `paint_wall`, `carry_box`, `clean`, `pick_up`, `put_down`, `search_bin`, `use_machine`.
- Fehlt eine Animation, spielt das Frontend einen Platzhalter und protokolliert den fehlenden Tag.

### Asset-Quellen und Lizenzen

- Eigene Modelle in Blender für alles Viertelspezifische.
- CC0-Bibliotheken für Props, Texturen und Figurenbasis (zum Beispiel Kenney, Quaternius, Poly Haven).
- Datei `assets/LICENSES.md` mit Herkunft und Lizenz jedes fremden Assets; der Validator prüft, dass jedes Asset eingetragen ist.

### Hot Reload

- RON-Definitionen (Rollen, Interaktionen, Tasks, Objekttypen, Status-Effekte, Balancing-Profil) werden im laufenden Spiel neu geladen.
- Geänderte Gebäude werden nach erneutem Import neu geladen; Agenten im Gebäude werden auf den nächsten gültigen Punkt gesetzt.

## 3D-Frontend in First-Person

Das Frontend (`city_view`) ist eine Bevy-App, die das Viertel in First-Person darstellt und Spielereingaben als Intents an die Simulation zurückgibt. Es schreibt nie direkt in den Simulationszustand; dadurch bleibt die Simulation deterministisch und headless testbar.

### Brücke zwischen Simulation und Darstellung

- Die Simulation lebt in einer eigenen ECS-`World` innerhalb der Bevy-App und wird im `FixedUpdate` getaktet.
- Ein Brückensystem liest pro Tick die Änderungen für alle LOD-0- und LOD-1-Agenten und alle geladenen Gebäude: Positionen, Animation-Tags, Objektzustände, `condition` für Material-Parameter, Licht, Türen, Schneehöhe.
- Für jeden sichtbaren Agenten existiert ein Spiegel-Entity mit Mesh, Skelett und Animationsgraph; es entsteht beim Aufstufen und verschwindet beim Abstufen.
- Spielereingaben werden zu Intents mit Tick-Stempel: `PlayerPose` (Position und Blickrichtung, jeden Tick), `UseInteraction`, `CompleteInteraction`, `AbortInteraction`, `PlaceObject`, `UseItem` (Gegenstand aufheben, ablegen, wegwerfen, umlagern oder in einen Behälter legen; mit gewünschter Ablagepose, Zielplatz oder Zielobjekt), `TalkTo`, `SetFocus`, `SetTimeScale`.

### First-Person-Steuerung

- Kinematischer Charakter-Controller aus `city_physics` (Avian 3D) mit Kapsel 0,6 m × 1,75 m, Gehgeschwindigkeit 1,875 m pro Echtsekunde, Rennen 3,75 m, Treppen ohne Sprung, keine Sprünge im Allgemeinen.
- Der Controller läuft im Frontend in Echtzeit und ist nur bei Zeitfaktor 1× aktiv; seine Pose wird pro Simulations-Tick als Intent übernommen. NPCs sehen den Spieler als dynamisches Hindernis.
- Interaktion über Fadenkreuz und Raycast mit 2 m Reichweite; Kontexthinweis mit Taste, Radialmenü bei mehreren Möglichkeiten, ausgegraute Interaktionen mit Begründung.
- Sichtbar sind Hände und der gehaltene Gegenstand. Handplätze, Tasche und zweihändiges Tragen regelt die Simulation (siehe Gegenstände, Tragen und Pfand).

### Kamera-Modi

- **First-Person** (Standard): Blickfeld 80° bis 90° einstellbar, Kopfwippen abschaltbar.
- **Beobachterkamera:** freies Fliegen durch das Viertel; Bevy bringt seit Version 0.18 eigene Fly- und Pan-Kamera-Controller mit, die als Ausgangspunkt dienen. In diesem Modus steuert die NPC-AI den Spieler-Agenten.

### Streaming und Sichtbarkeit

- Außenhüllen aller Gebäude des Viertels sind immer geladen; bei 25 bis 40 Gebäuden ist das ohne Mesh-Streaming möglich, mit Mesh-LOD-Stufen für Dächer und Fassaden.
- Innenräume werden pro Gebäude geladen: das Gebäude des Spielers, die Nachbargebäude im LOD-1-Radius und Gebäude, deren Schaufenster oder Fenster im Nahbereich einsehbar sind.
- **Sichtbarkeit pro Gebäude und Stockwerk statt Portal-Culling:** Bevy bringt kein Portal-Culling mit, und ein eigenes, frustumbasiertes Portal-Culling über Raumgrenzen samt Schatten, Fenstern und Lichtquellen wäre ein großes Teilprojekt. Innenräume werden deshalb gebäude- und stockwerksweise ein- und ausgeschaltet; darin wirkt das normale Frustum-Culling pro Objekt. Echtes Portal-Culling ist eine Optimierung für Phase 6, falls Messungen sie verlangen.
- Möbel und Props werden instanziert gerendert.

### Aktive Interaktions-UIs

- Jede Interaktion mit Modus `PlayerActive` hat eine eigene kleine UI oder direkte Steuerung (Kochen, Kassieren, Reparieren, Streichen, Boden verlegen, Schneeschippen, Schloss knacken).
- Die UI kennt nur die Vertragsgrenzen aus der Simulation und meldet am Ende `CompleteInteraction { quality, elapsed }`; sie verändert nie selbst den Zustand.
- Jede aktive UI hat einen Knopf „Automatisch ausführen", der in den Modus `PlayerAuto` wechselt.

### Platzierungsmodus

- Möbel und Geräte aus dem Inventar oder Lager werden als Vorschau platziert: Raster 0,25 m, Drehung in 15°-Schritten, farbige Rückmeldung (passt, kollidiert, versperrt Weg).
- Die endgültige Prüfung macht die Simulation beim Intent `PlaceObject`; danach folgt der Neuaufbau der Navmesh-Kachel des Raums.

### HUD und Telefon

- **HUD:** Uhrzeit und Wochentag, Zeitfaktor, Bedürfnisse, Status-Effekte als Symbole mit Intensität, Kontostand, aktueller Task.
- **Telefon:** Nachrichten (Mahnungen, Mängelmeldungen, Bewerbungen, Aufträge, Angebote), Kontakte (Handwerksbetrieb, Makler, Arbeitgeber), Gelegenheitsjobs, Vermieter-Übersicht (Mietverträge, Zufriedenheit, offene Mängel, Einnahmen und Ausgaben pro Haus).
- **Inspektionsmodus:** Blick auf einen NPC oder ein Objekt zeigt Name, Rolle oder Typ, Tätigkeit, Zustand; tiefer nur im Debug-Overlay.
- **Debug-Overlay** mit egui: Ortsgraph, Navmesh, Engstellen, Slots, Reservierungen, LOD-Stufen, Raumtemperaturen.

### NPC-Animation

- Pro Figur ein Animationsgraph mit Fortbewegungs-Blend (stehen, gehen, eilig gehen, Treppe) und einer Ebene für Interaktions-Clips nach Tag.
- Ausrichtung am Slot: Die Figur läuft zum Annäherungspunkt, dreht sich in Slot-Richtung und gleitet die letzten Zentimeter ein, bevor der Clip startet.
- Hand- und Fuß-IK ist für Phase 6 vorgesehen; bis dahin passen die Clips zu den Rastermaßen des Baukastens.

### Licht, Wetter, Atmosphäre

- Sonnenstand und Himmelsfarbe aus der Spielzeit; Jahreszeiten verändern Tageslänge und Farbstimmung.
- Innenraumlicht nach der Regel im Kapitel Randfälle (Tageslichtanteil, Belegung, Öffnungszeiten).
- Schneefall als Partikeleffekt; die Schneeschicht auf Gehwegen, Höfen und Dächern wird per Shader-Parameter aus `snow_depth` gesteuert. Geschippte Flächen sind sichtbar frei.
- Kälte in Räumen wird sichtbar (Atemwolke unter 12 °C), Defekte hörbar (tropfender Hahn, klopfende Heizung).
- Türen öffnen und schließen nach der Regel im Kapitel Randfälle.

### Audio (ab Phase 6)

- Raumabhängige Atmosphäre (Treppenhaus-Hall, Kneipe, Straße, Hinterhof), Schritte je Boden, Interaktions- und Defektgeräusche über Tags wie bei Animationen.

## Dedizierte Tools

Sieben Tools machen das Projekt beherrschbar; das wichtigste ist der Viertel-Monitor, der schon in Phase 1 entsteht und zeigt, was jeder Bewohner tut, warum, und wie es um Geld, Mieten und Gebäude steht. Alle Tools teilen sich die Simulations- und Content-Crates und eine gemeinsame UI-Crate im SPECTRUM-Look; jedes Tool bekommt vor dem Bau eine eigene kurze Spezifikation für die Umsetzung mit Claude Code.

| Tool | Zweck | Technik | Ab Phase |
| --- | --- | --- | --- |
| Viertel-Monitor (`city_monitor`) | Simulation beobachten, verstehen, debuggen | eframe/egui. Phasen 1 bis 3 ausschließlich mit eingebetteter Simulation; Live-Kopplung an das laufende Spiel ab Phase 4 mit eigenem Protokoll | 1 |
| Szenario-Runner (`city_headless`) | Spieltage und ganze Spieljahre headless simulieren, Kennzahlen-Reports, Regressionsvergleich, Balancing-Läufe | Kommandozeile, Ausgabe JSON und CSV | 1 |
| Content-Editor (`city_editor`) | Rollen, Interaktionen, Tasks, Objekttypen, Status-Effekte, Verschleißprofile, Zeitpläne, Balancing-Profil bearbeiten | eframe/egui mit Formularen über RON, Schema-Validierung | 2b |
| Gebäude-Validator | Gebäude, Einheiten und Content auf Regelverstöße prüfen | Bibliothek, aufgerufen von `city_import`, Simulation (Platzierung), Kommandozeile und CI | 2a |
| Slot- und Animations-Vorschau | Prop, Slots und Animations-Clips gemeinsam prüfen | Kleine Bevy-Testszene mit egui-Steuerung | 3b |
| Replay-Viewer | Aufgezeichnete Spielverläufe abspielen und anhalten | Teil des Viertel-Monitors | 4 |
| Viertelplaner (`city_planner`) | Blöcke, Straßen, Höfe, Parzellen, Gebäude, Eigentümer und Verwahrlosungsgrad festlegen; Bewohner und Wohnungsausstattung generieren | eframe/egui, 2D-Draufsicht | 5 |

### Viertel-Monitor im Detail

- **Zeitleiste** mit Pause, Einzelschritt, Zeitfaktor und Sprung zu Uhrzeit.
- **Agentenliste** mit Filtern (Rolle, Gebäude, Bedürfnis kritisch, Status-Effekt, LOD-Stufe, „steckt fest").
- **Tagesablauf eines Agenten** als Gantt-Zeile: geplante Blöcke oben, tatsächliche Tasks darunter.
- **Bedürfnis- und Status-Verläufe** als Linien über den Tag.
- **Entscheidungsprotokoll:** pro Entscheidung die fünf besten Kandidaten mit Teilscores, Status-Einflüssen, Wegkosten und Zufallswurf.
- **Viertelkarte** (2D-Draufsicht) mit Agenten als Punkten, eingefärbt nach Tätigkeit, Bedürfnis oder Status.
- **Gebäude-Ansicht:** Einheiten, Mietverträge, Zufriedenheit, Raumtemperaturen, `condition` und Defekte aller Objekte, offene Mängel mit Alter.
- **Wirtschaft:** Kontostände, Geldflüsse nach Kategorie, Umsatz pro Betrieb, Mieteinnahmen pro Eigentümer, Marktwerte, Geld-Erhaltungsprüfung.
- **Warnungen:** Agent seit mehr als einer Spielstunde im selben Task ohne Erlaubnis, Bedürfnis dauerhaft kritisch, Festhänger ab Stufe 2, Reservierung verfallen, Pfad nicht gefunden, Mangel älter als drei Spieltage, Betrieb im Minus.
- **Ladebericht** nach dem Laden eines Speicherstands mit allen Korrekturen.

**Live-Kopplung (ab Phase 4):** eigenes Protokoll über einen lokalen Socket mit vollständigem Snapshot beim Verbinden, danach Delta-Strom der Events, Gegendruck durch Bündelung pro Spielminute bei hohen Zeitfaktoren und Steuerbefehlen als normale Intents. Bis dahin lädt der Monitor einen Speicherstand oder ein Szenario und simuliert selbst.

### Gebäude-Validator: Regeln

1. Jeder Raum ist vom Gebäudeeingang aus erreichbar.
2. Jedes Portal verbindet genau zwei existierende Räume.
3. Jede Einheit besteht aus zusammenhängenden Räumen und hat genau einen Zugang aus dem Treppenhaus oder von außen.
4. Jede Wohnung hat als Pflichtobjekte Bett oder Schlafplatz, Toilette, Waschgelegenheit, Kochstelle, Wasser und eine Heizquelle; jede Ladenfläche einen Zugang von der Straße.
5. Jeder Slot liegt auf begehbarem Navmesh und hat freien Zugang von mindestens einer Seite.
6. Jeder Smart-Object-Typ und jedes Bauelement existiert in den RON-Definitionen.
7. Jede Interaktion verweist nur auf existierende Animation-Tags, Bedürfnisse, Rollen, Status-Effekte und Gegenstands-Tags.
8. Personalräume sind nur über Räume desselben Betreibers erreichbar.
9. Jeder Betrieb hat alle Objekte, die seine Rollen für ihre Pflichtaufgaben brauchen.
10. **Platzierung:** Türen und Durchgänge bleiben mindestens 0,8 m frei, kein Slot wird unerreichbar, keine Kollision (wird auch zur Laufzeit bei `PlaceObject` geprüft).
11. Jedes fremde Asset steht in `assets/LICENSES.md`.
12. Kapazität jedes Raums ist mit seiner begehbaren Fläche vereinbar.

### Szenario-Runner: Kennzahlen

- Arbeitsstunden pro Rolle, Mahlzeiten und Schlafstunden pro Person, Umsatz und Bestand pro Betrieb.
- Gezahlte und verspätete Mieten, Mietminderungen, Zufriedenheit pro Mietverhältnis, Ein- und Auszüge.
- Defekte pro Objektart, mittlere Reaktionszeit auf Mängel, Handwerker-Auslastung.
- Häufigkeit und Dauer jedes Status-Effekts.
- Geldmenge im Viertel, Preisniveau, Marktwerte; Abweichung über ein Spieljahr.
- Steckende Agenten, abgebrochene Tasks, fehlgeschlagene Pfadsuchen.
- Laufzeit pro simuliertem Tag und Spitzenzeit pro Tick.
- Vergleichsmodus gegen gespeicherte Referenz-Reports; Abweichungen über Schwellwert lassen CI fehlschlagen.

### Gemeinsame Basis

- `city_tools_common`: SPECTRUM-Farben und Typografie, wiederverwendbare Widgets (Zeitleiste, Gantt-Zeile, Agenten-Auswahl, Kartenansicht, Geldfluss-Diagramm).
- Alle Tools lesen dieselben Content-Dateien und nutzen dieselbe Validierung wie das Spiel.

## Persistenz, Determinismus und Replays

Die Simulation ist deterministisch auf derselben Binärdatei und Plattform: Seed plus protokollierte Intents reproduzieren jeden Spielverlauf exakt, auch mit freier Kamera und wechselndem Zeitfaktor. Darauf bauen Speicherstände, Replays, Fehlerberichte und Regressionstests auf.

### Regeln für Determinismus

1. **Fester Zeitschritt in Spielzeit.** Ein Tick ist immer 0,5 Spielsekunden. Simulationslogik hängt nur vom Tick ab, nie von Echtzeit, Framerate oder Zeitfaktor.
2. **Keine Wanduhr** in der Simulation. Jede Zeitangabe ist `SimTime`.
3. **Eigener Zufall pro Agent und Objekt.** Jeder Agent, jedes Smart Object und jeder Haushalt hat einen RNG (zum Beispiel ChaCha8), abgeleitet aus Welt-Seed und stabiler ID. Systeme nutzen nie einen globalen Zufallsgenerator.
4. **Keine Iterationsreihenfolge aus HashMaps** in entscheidungsrelevanter Logik. Wo Reihenfolge zählt: `BTreeMap`, `IndexMap` oder explizit nach ID sortieren.
5. **Query-Ergebnisse von `bevy_ecs` werden nach stabiler ID sortiert.** Die Iterationsreihenfolge folgt der internen Archetype- und Speicherreihenfolge, die sich durch Einfügen oder Entfernen von Komponenten und durch Despawns ändert, und ist damit nicht deterministisch. Jedes System, dessen Ergebnis von der Reihenfolge abhängt (Akkumulation von Fließkommawerten, „wer zuerst kommt", Zufallsziehungen über mehrere Agenten), arbeitet zweiphasig: Eine parallele, nur lesende Phase schreibt Ergebnisse pro Entity in einen Puffer, danach führt eine sequentielle Phase sie nach `AgentId` beziehungsweise `ObjectId` sortiert zusammen. Solche Systeme werden im Code markiert und vom Determinismus-Test abgedeckt.
6. **Explizite Systemreihenfolge** im Scheduler für alle Systeme, die denselben Zustand schreiben.
7. **Parallelität nur für entity-lokale Arbeit.** Alles, was zwischen Agenten konkurriert (Slots, Warteschlangen, Waren, Haushaltsaufgaben, Bewerbungen, Handwerker-Aufträge), läuft durch die sequentielle, nach ID sortierte Auflösungsphase.
8. **Spielerbewegung ist Eingabe.** Der First-Person-Controller läuft im Frontend; seine Pose geht pro Tick als Intent `PlayerPose` in die Simulation und ins Replay. Die Simulation berechnet die Spielerbewegung nicht selbst nach.
9. **LOD ist Eingabe, nicht Beobachtung.** LOD-Wechsel verändern das Timing minimal (eine Navmesh-Route dauert anders als eine interpolierte). Deshalb hängt die LOD-Zuweisung nur von Fokuspunkten ab, die als Intents aufgezeichnet werden (`PlayerPose`, `SetFocus`). Replays sind dadurch bit-identisch, auch wenn der Spieler mit der Beobachterkamera durch das Viertel fliegt.
10. **Navmesh-Neuaufbau ist deterministisch.** Ein Kachel-Neuaufbau nach einer Platzierung wird immer genau 4 Ticks nach dem auslösenden Intent übernommen, nie früher und nie später, unabhängig davon, wann der Hintergrund-Thread tatsächlich fertig ist. Bei 1× stehen dafür rund 133 ms zur Verfügung, gut das Zweieinhalbfache des Zielwerts von 50 ms. Nur wenn ein Aufbau diese Frist überschreitet, wartet die Simulation; das kostet einen Frame-Hänger, aber keinen Determinismus. Platzierungen gibt es nur bei 1× und beim Generieren (headless).
11. **Debug-Daten sind getrennt.** `DecisionLog`, Monitor-Statistiken und Profiling-Daten liegen außerhalb des deterministischen Zustands: Sie werden nicht gehasht, nicht gespeichert und beeinflussen keine Entscheidung.
12. **Fließkomma-Disziplin:** Die Simulation rechnet mit `f32` in festgelegter Reihenfolge; plattformübergreifende Bit-Gleichheit ist ausdrücklich kein Ziel.

**Abgrenzung zum LOD-Äquivalenztest:** Determinismus heißt, dass gleiche Eingaben denselben Verlauf ergeben. Der Äquivalenztest vergleicht dagegen zwei verschiedene Konfigurationen (alle Agenten in LOD 1 gegenüber allen in LOD 2). Kleine Zeitunterschiede schaukeln sich dort zwangsläufig auf; deshalb gilt er nur statistisch mit 5 % Toleranz.

### Speicherstände

- Gespeichert wird nur der deterministische Simulationszustand, inklusive Mietverträgen, Eigentum, Zuständen aller Objekte und Bauelemente, Platzierungen und Status-Effekten. Nicht gespeichert werden Render-Zustand, `DecisionLog`, Monitor-Daten und Caches; das Frontend baut die Darstellung beim Laden neu auf, Navmesh-Kacheln werden aus Cache plus Platzierungen neu erzeugt.
- **Format:** Header (Magic, `save_version`, Spielversion, Seed, Spielzeit, Content-Prüfsumme) plus MessagePack über `rmp-serde` mit Feldnamen, komprimiert mit zstd. Neue optionale Felder mit `#[serde(default)]` brauchen keine Migration. bincode bleibt nur für Navmesh-Caches, die bei Änderungen neu erzeugt und nie migriert werden.
- Jede strukturelle Formatänderung (Umbenennung, geänderte Typen, aufgeteilte Strukturen) erhöht `save_version` und bringt eine Migrationsfunktion von der Vorgängerversion mit.
- Content-Referenzen werden über stabile String-IDs gespeichert, nicht über Indizes.
- **Content- und Layout-Änderungen gegenüber einem Speicherstand** werden beim Laden geprüft und korrigiert:
  - Fehlendes Smart Object, fehlende Interaktion oder fehlender Task: laufende Aktion mit den normalen Rollback-Regeln abbrechen, Reservierungen löschen, Agent auf den nächsten begehbaren Punkt setzen.
  - Fehlender Objekttyp eines vom Spieler platzierten Möbels: das Objekt wird zu einer Kiste mit Erstattungswert im Lager des Eigentümers.
  - Fehlende Rolle: Agent wird arbeitslos und erhält beim nächsten Generatorlauf eine passende Rolle.
  - Unbekannter Gegenstandstyp: Gegenstand wird entfernt und dem Eigentümer zum Kaufpreis erstattet; herrenlose Gegenstände werden ohne Erstattung entfernt.
  - Loser Gegenstand an ungültiger Pose (in einem Möbel, in einer Türöffnung, außerhalb des Raums): Er wird deterministisch auf den nächsten gültigen Punkt im Raum versetzt. Existiert der Raum nicht mehr, kommt er in den Eingangsbereich des Gebäudes.
  - Raum oder Einheit existiert nicht mehr (geändertes Gebäudelayout): Agenten werden in den Eingangsbereich versetzt; betroffene Mietverträge werden zum Wochenende ohne Folgen aufgelöst und die Kaution erstattet.
  - Alle Korrekturen landen in einem Ladebericht, den der Viertel-Monitor anzeigt.
- Debug-Export als RON auf Knopfdruck, um Zustände lesbar zu vergleichen.
- Autosave jeden Spieltag nach Abschluss der Tagesplanung, mit drei rotierenden Plätzen; zusätzlich vor jedem Hauskauf.

### Replays

- Ein Replay besteht aus Verweis auf Speicherstand oder Viertel-Definition, Seed und der Liste aller Intents mit Tick-Stempel.
- Der Replay-Viewer im Viertel-Monitor spielt den Verlauf ab und kann an jedem Tick anhalten.
- Fehlerberichte bestehen aus einer Replay-Datei; ein Fehler ist damit beliebig oft reproduzierbar.

### Determinismus-Prüfung

- Nach jedem Spieltag wird ein Hash über den deterministischen Zustand berechnet und protokolliert.
- CI-Test: dasselbe Szenario zweimal simulieren, Hash-Folgen müssen identisch sein; dazu ein Lauf mit aufgezeichneter, wechselnder Kamerafahrt und Zeitfaktorwechseln.
- Weichen zwei Läufe ab, nennt der Test den ersten abweichenden Tag; ein Debug-Modus hasht dann pro Tick und pro System.

### Einschwingen beim Spielstart

Vorläufig, Frage an Peter: Im MVP beginnt das neue Spiel am Montag, Tag 1, um 07:00, ohne Einschwingen (Notiz 0060). Nach dem MVP gilt: Ein neu generiertes Viertel wird vor dem ersten Spielen headless sieben Spieltage vorsimuliert. Danach haben Vorräte, Beziehungen, Kontostände, Gewohnheiten, Verschleiß und Mieterzufriedenheit plausible Werte.

## Phasenplan mit Meilensteinen

Neun Phasen führen vom leeren Workspace zum lebenden Viertel: Phase 0 bis 2b bauen Simulation und Wirtschaft ohne Spielgrafik, wobei Phase 2a Kern-Interaktion, Wirtschaft und Verfall liefert und Phase 2b Vermieter-Ökonomie, Status-Effekte und Editor. Phase 3a bringt das statische 3D-Viertel mit First-Person-Steuerung, Phase 3b Figuren und Animation, Phase 4 den Mieter-Alltag des Spielers, Phase 5 den Vermieter-Loop und das vollständige Viertel. Jede Phase endet an einem Gate mit prüfbaren Abnahmekriterien; die nächste Phase beginnt erst, wenn alle Kriterien erfüllt sind.

&#91;embedded content: Phasenplan · 9 Phasen, 8 Gates\]

Termine sind bewusst nicht gesetzt; der Umfang jeder Phase ist relativ angegeben (klein, mittel, groß). Nach Phase 1 liegen echte Messwerte vor, mit denen sich die folgenden Phasen zeitlich schätzen lassen.

### Phase 0 – Fundament und Spikes (Umfang: klein)

- Cargo-Workspace mit allen Crates als Gerüst; CI mit Build, Tests, `clippy`, `rustfmt` und dem Abhängigkeits-Check für `city_sim`.
- Bevy 0.20 exakt pinnen, Kompatibilitätsmatrix anlegen.
- **Spike Raum-Zeit-Skala:** Testraum mit 100 m Gehweg, Tür und Ladentheke; Zeitfaktoren 1:10, 1:12 und 1:15 in First-Person und mit NPCs vergleichen, bei festem Tempo in Spielzeit, also mit 1,25, 1,5 und 1,875 m pro Echtsekunde (Notiz 0038).
- **Spike Navigation:** alle Kandidaten an einem Testraum prüfen (zwei Räume, Tür, Möbel, 1,2 m breiter Flur, Treppe), inklusive deterministischem Kachel-Neuaufbau nach dem Verschieben eines Möbels.
- **Spike Blender-Import:** Testwohnung mit `UNIT_`, `ROOM_`, `PORTAL_`, Bauelement, Smart Object und Slot exportieren und alle Custom Properties in Bevy auslesen.
- **Spike First-Person:** kinematischer Controller mit Avian 3D, Treppen, Türen, Raycast-Interaktion auf ein Smart Object.
- **Spike NPC-Animation:** Humanoid-Rig mit Gehen und Sitzen; eine Figur läuft zu einem Stuhl-Slot und setzt sich.
- **Spike Query-Determinismus:** `bevy_ecs`-System mit Despawns und Komponentenwechseln, das die Sortierung nach stabiler ID nachweist.
- Benchmark-Gerüst mit `criterion`, Tracy-Anbindung; Messung des Schedule-Overheads pro Tick und Prototyp des Ereignissprungs.
- Entscheidungen: Projektname, Grafikstil, Repository, Zeitfaktor.

**Abnahmekriterien:**

- [ ] Navigations-Backend entschieden und in `docs/decisions/` begründet
- [ ] Zeitfaktor und Gehgeschwindigkeit entschieden und begründet
- [ ] First-Person-Testraum mit Tür begehbar, Raycast-Interaktion funktioniert, NPC setzt sich auf einen Stuhl
- [ ] CI grün inklusive Abhängigkeits-Check
- [ ] Projektname und Grafikstil festgelegt

### Phase 1 – Headless-Viertel (Umfang: mittel)

- `city_core` mit IDs, `SimTime`, Kalender, `Condition`/`Effect`.
- `city_content` mit Bedürfnissen (inklusive Durst), Rollen, Objekttypen, einfachen Interaktionen und Ein-Schritt-Tasks.
- `city_nav` mit Ortsgraph und A\*; noch kein Navmesh.
- `city_sim` mit Zeit, Bedürfnissen, Tagesplan, Utility-AI, Ausführung, einfachen Reservierungen und Haushalten; alle Agenten ereignisgetrieben (entspricht LOD 2).
- Mini-Viertel als handgeschriebene RON-Datei: 30 NPCs, 6 Gebäude (drei Mietshäuser, Bäckerei, Kiosk, Eckkneipe), Außenwelt mit Arbeitsplätzen und Tram, 4 Rollen (Kassierer, Bäcker, Hausmeister, Pendler).
- `city_headless` mit Kennzahlen-Report.
- `city_monitor` v1, ausschließlich eingebettet: Zeitleiste, Agentenliste, Gantt-Tagesablauf, Bedürfnisverläufe, Entscheidungsprotokoll.
- Tests: Unit, Eigenschaften, Snapshot, Determinismus.

**Abnahmekriterien:**

- [ ] 7 Spieltage headless ohne steckende Agenten
- [ ] Alle Szenario-Erwartungen erfüllt, die Phase-1-Systeme betreffen
- [ ] Jede Entscheidung im Monitor mit Kandidaten und Teilscores nachvollziehbar
- [ ] Determinismus-Test grün
- [ ] Lasttest mit 300 Agenten über 14 Spieltage gemessen und dokumentiert (Grundlage für die Zielgröße)

### Phase 2a – Kern-Interaktion, Wirtschaft und Verfall (Umfang: mittel)

- Task-Schicht mit Bindings, Kompensationen, allen Schrittarten, Kosten- und Dauerschätzung.
- Mehrpersonen-Interaktionen, Warteschlangen, Unterbrechungen mit Prioritäten.
- Inventar mit Eigentümern; Konten, Geldflüsse inklusive Außenwelt, Betriebe mit Löhnen, Beständen und Lieferungen.
- Gegenstände mit Ort (Person, Objekt, lose im Raum), Tragkapazität, Aufheben und Ablegen; Getränke mit Pfand, Pfandautomat, öffentliche Mülleimer, Stadtreinigung, Flaschensammler.
- Raumklima und Heizung, Wetter mit Schnee und Außentemperatur.
- Verschleiß und Defekte aller Smart Objects und Bauelemente, Wartung, Reparatur, Rolle Handwerker mit Aufträgen; Eigentümer beheben Defekte in eigenen Gebäuden.
- Haushalte mit Haushaltskasse und Haushaltsaufgaben.
- Randfall-Regeln 1 (Ladenschluss), 2 (Haushalts-Koordination) und 3 (wirtschaftliche Ausfälle der Betriebe, Sozialleistung, Tafel, Aushilfen).
- Gebäude-Validator mit allen Regeln, die ohne 3D-Daten prüfbar sind.
- Monitor (eingebettet): Wirtschaft, Gebäude-Ansicht mit Zuständen und Defekten, Warnungen.

**Abnahmekriterien:**

- [ ] „Einkaufen mit Kasse" läuft headless wie im Durchspiel; ein Abbruch in jedem einzelnen Schritt gibt die Ware genau einmal zurück
- [ ] Heizungsausfall läuft kausal korrekt bis zur Reparatur: Auskühlung, Defekt, Auftrag an den Handwerker oder Selbstreparatur, Wiederaufheizen
- [ ] Szenario „Schnee": alle Gehwege mit zuständigem Hausmeister bis 08:00 geräumt
- [ ] Geld-Erhaltung über ein Spieljahr (56 Spieltage) mit Betrieben, Löhnen und Außenwelt bestätigt
- [ ] Ein Flaschensammler verdient eine Woche lang Geld mit Pfandflaschen; Geld-Erhaltung, Warenerhaltung und Pfanddeckung halten
- [ ] Szenario-Tests für Ladenschluss, Haushalts-Koordination und Betriebsausfälle grün
- [ ] Validator läuft in CI

### Phase 2b – Vermieter-Ökonomie, Reibung und Editor (Umfang: mittel)

- Mietverträge, Mietzahlung, Mahnwesen, Marktmiete; NPC-Eigentümer und externe Hausverwaltungen.
- Mängelmeldungen der Mieter, Reaktionszeit, Mietminderung.
- `StatusEffects` mit allen Effekten der Version 1.0, für alle Agenten.
- Mieterzufriedenheit mit allen Wirkungen, Auszüge, Zuzug über den Bewerber-Generator, Bewerbungen von Betrieben auf Ladenflächen.
- Randfall-Regel 3 für Mieter und Eigentümer: Zahlungsunfähigkeit, Räumung, Zwangsversteigerung.
- `city_editor` für Rollen, Interaktionen, Tasks, Objekttypen, Status-Effekte, Verschleißprofile, Zeitpläne, Balancing-Profil.
- Monitor (eingebettet): Mietverträge, Zufriedenheit mit Teilfaktoren, Status-Effekte, Kausalketten.

**Abnahmekriterien:**

- [ ] „Heizungsausfall im Winter" läuft als vollständige Kausalkette: Auskühlung, Mängelmeldung, Mietminderung, Erkältung, Krankmeldung, Lohnausfall, verspätete Miete
- [ ] Zahlungsunfähiger Mieter durchläuft Mahnwesen, Räumung und Neuvermietung ohne manuelle Eingriffe
- [ ] Mieterwechsel (Auszug, Inserat, Bewerber, Einzug) läuft ohne manuelle Eingriffe
- [ ] Geld-Erhaltung über ein Spieljahr inklusive Mieten, Grundsteuer und Zwangsversteigerung bestätigt
- [ ] Szenario-Tests für die Randfall-Regeln 1 bis 3 vollständig grün
- [ ] Ein neuer Task und ein neuer Status-Effekt sind vollständig im Content-Editor anlegbar, ohne Rust-Code

### Phase 3a – Statisches 3D-Viertel und First-Person (Umfang: mittel)

- Baukasten-Grundmodule im gewählten Grafikstil, Bauelemente mit Zustandsparametern.
- Drei Gebäude in Blender: Mietshaus mit vier Wohnungen (darunter eine Bruchbude) und Keller, Bäckerei (Verkaufsraum, Backstube, Personalraum), Straßenabschnitt mit Hinterhof.
- `city_import` mit Einheiten, Navmesh-Kacheln, Engstellen, Tageslichtanteil und Validator.
- `city_view` mit Brücke; NPCs als Kapseln mit Blickrichtung und Tätigkeits-Beschriftung.
- Navmesh-Bewegung, Ausweichen in offenen Bereichen, Engstellen-Reservierung, Festhänger-Erkennung, Laufzeit-Kachelaktualisierung.
- First-Person-Controller des Spielers (noch ohne Bedürfnisse), Raycast-Interaktion, Beobachterkamera.
- Lose Gegenstände als Props an ihrer Simulations-Pose; NPCs gehen in LOD 0 zur Pose eines Gegenstands und legen vor den Füßen ab.
- Türen mit Öffnungsanimation, Sichtbarkeit pro Gebäude und Stockwerk, Tageslicht, Debug-Overlay.

**Abnahmekriterien:**

- [ ] „Einkaufen mit Kasse" mit Kapsel-Agenten in 3D von Ankunft bis Bezahlung nachvollziehbar, in First-Person begehbar
- [ ] 7 Spieltage im Mini-Viertel ohne Festhänger über Stufe 3 hinaus
- [ ] Ein umgestelltes Möbel aktualisiert die Navmesh-Kachel deterministisch, NPCs laufen korrekt um
- [ ] Ein geändertes Gebäude lässt sich ohne Nacharbeit neu importieren
- [x] 60 FPS mit allen NPCs des Mini-Viertels in LOD 0 (2026-12-23 auf dem Notebook, `docs/perf/m3.md`; Messung am PC folgt bis zum MVP)

### Phase 3b – Figuren, Animation und Licht (Umfang: mittel)

- Humanoid-Rig und Figurenvarianten; Hände-Rig für die First-Person-Ansicht mit gehaltenem Gegenstand; Ablegen als Fallbewegung (Physik nur zur Darstellung).
- Animationsgraph mit Fortbewegung und Clips für alle Interaktionen aus Phase 2a und 2b.
- Slot-Ausrichtung; Slot- und Animations-Vorschau.
- Innenraumlicht nach Tageslichtanteil, Schneeschicht per Shader, Zustandsstufen der Materialien (Schmutz, Risse, Rost) aus `condition`.

**Abnahmekriterien:**

- [ ] Einkauf, Heizungsreparatur und Schneeschippen mit Figuren, sauber an Slots ausgerichtet
- [ ] Jeder Animation-Tag der Inhalte aus Phase 2a und 2b hat einen Clip; keine Platzhalter mehr
- [ ] Verfall und Renovierung sind am Material sichtbar
- [ ] 60 FPS mit allen NPCs des Mini-Viertels als animierte Figuren

### Phase 4 – Spieler als Mieter (Umfang: groß)

- Spieler-Agent in der Simulation mit Bedürfnissen, Status-Effekten, Inventar, Konto und Mietvertrag für die Startwohnung.
- HUD und Telefon (Nachrichten, Kontakte, Gelegenheitsjobs).
- Aktive Ausführung für Kochen, Kassieren, Reparieren, Schneeschippen, Schloss knacken; automatischer Modus für alles.
- Wege zum Geld: feste Stelle mit Bewerbung, Pendeljob, Gelegenheitsarbeit am Schwarzen Brett, Pfand sammeln, Handel über den Trödelladen.
- Mahnwesen und Räumung für den Spieler, Notunterkunft, Tafel; Konsequenzen für Regelverstöße.
- Zeitraffer-Regeln mit automatischem Ende, Autopilot.
- LOD 0, 1 und 2 mit Übergängen, Hysterese, Budget-Grenze, Fokuspunkten und Zeitfaktor-Regeln; Innenraum-Streaming.
- Speichern und Laden mit MessagePack, Versionierung, Migration und Ladebericht; Autosave.
- Replays und Replay-Viewer; Live-Kopplung des Viertel-Monitors mit eigenem Protokoll.

**Abnahmekriterien:**

- [ ] Ein Testspieler überlebt 14 Spieltage als Mieter nur durch eigene Arbeit und zahlt jede Miete
- [ ] Räumung führt zuverlässig in die Notunterkunft, und der Wiedereinstieg auf Stufe 1 gelingt
- [ ] Ein Arbeitstag als Kassierer ist aktiv und im Autopilot spielbar
- [ ] Replay bleibt bit-identisch, auch mit freier Kamerafahrt und Zeitfaktorwechseln
- [ ] LOD-Äquivalenztest grün; keine sichtbaren Pop-ins in 30 Minuten Testspiel
- [ ] Speicherstand-Rundreise grün; Laden nach entferntem Objekttyp erzeugt einen korrekten Ladebericht
- [ ] Viertel-Monitor verbindet sich live und bleibt bei 120× flüssig

### Phase 5 – Vermieter und vollständiges Viertel (Umfang: groß)

- Immobilienmarkt mit Marktwerten, Verkaufsereignissen, Maklerbüro, Besichtigung und Kauf; Grundsteuer; Bankkredit mit Eigenkapitalprüfung, wöchentlichen Raten und Zwangsversteigerung bei Ausfall.
- Renovierung aller Bauelemente mit Material, Werkzeug und Handwerkeraufträgen.
- Einrichten im Platzierungsmodus mit Laufzeit-Navmesh.
- Vermietung: Inserat, Bewerber, Auswahl, Mietvertrag, Mängelverwaltung auf dem Telefon; Ladenflächen und Betriebsansiedlung.
- Viertelplaner und Generator für Bewohner, Wohnungsausstattung und Verwahrlosungsgrad.
- Ausbau auf die Zielgröße: 25 bis 40 Gebäude, 150 bis 300 Bewohner, mindestens 12 Rollen, Ereignisse (Markttag, Feiertag, Feueralarm, Rohrbruch).
- Performance-Arbeit gegen alle Budgets; Balancing über Jahresläufe.

**Abnahmekriterien:**

- [ ] Ein Testdurchlauf mit beschleunigtem Balancing-Profil führt vom Mieter zum Eigentümer zweier renovierter und vermieteter Häuser
- [ ] Ein vernachlässigtes Haus verliert erwartungsgemäß Mieter und Einnahmen; ein gepflegtes hält sie
- [ ] Zielgröße läuft mit 60 FPS innerhalb aller Budgets; Headless-Spieltag mit 300 Agenten unter 20 Sekunden
- [ ] Ein Spieljahr ohne Verstoß gegen die Szenario-Erwartungen; Preisniveau und Geldmenge schwanken um höchstens 10 %
- [ ] Ein Viertel aus Viertelplaner und Generator ist ohne Handarbeit spielbar

### Phase 6 – Tiefe und Politur (Umfang: offen)

- Beziehungen vertieft: Freundschaften, Verabredungen, Nachbarschaftsereignisse.
- Jahreszeiten mit Regen und Nebel, Audio, Hand- und Fuß-IK, mehr aktive Interaktionen.
- Mehr Variation in Tagesabläufen; Inhalts-Mods über RON-Dateien; echtes Portal-Culling, falls Messungen es verlangen.
- Optional: LLM-gestützte Gespräche als zusätzliche Interaktionsart.

Phase 6 hat kein festes Gate; ihre Ziele werden nach Abschluss von Phase 5 neu priorisiert.

### Arbeitsweise pro Phase

1. Zu Beginn jeder Phase entsteht eine Aufgabenliste mit kleinen, einzeln testbaren Aufgaben, die mit Claude Code abgearbeitet werden.
2. Jede Aufgabe endet mit grünen Tests in CI.
3. Architekturentscheidungen werden als kurze Notiz in `docs/decisions/` festgehalten (Kontext, Entscheidung, Alternativen).
4. Am Ende jeder Phase: Gate-Prüfung, Tracy-Profiling, Aktualisierung von Kompatibilitätsmatrix und dieses Plans.

## Teststrategie und Performance-Budgets

Jede Phase wird durch automatische Tests abgesichert, die in CI bei jedem Commit laufen. Die Performance-Budgets sind Startwerte für den Windows-PC mit RTX 3060 und das Viertel mit bis zu 300 Bewohnern; sie werden in Phase 1 und Phase 5 mit Messungen nachgeschärft.

### Testarten

| Testart | Werkzeug | Was geprüft wird | Ab Phase |
| --- | --- | --- | --- |
| Unit-Tests | `cargo test` | Bedingungen, Effekte, Dringlichkeitskurven, Utility-Scores, Tagesplan-Erzeugung, Ortsgraph-Suche, Marktmiete, Raumklima | 1 |
| Eigenschafts-Tests | `proptest` | Kein Slot doppelt belegt, Bedürfnisse bleiben in 0–100, Geld bleibt erhalten, jeder Gegenstand hat genau einen Ort, ausgezahltes Pfand übersteigt nie den Pfandwert der angenommenen Gegenstände, jede Reservierung wird freigegeben, keine Platzierung versperrt einen Weg oder Slot | 1 |
| Szenario-Tests | `city_headless` | Kleine Viertel über mehrere Tage mit festen Erwartungen (siehe unten) | 1 |
| Snapshot-Tests | `insta` | Tagesabläufe ausgewählter NPCs mit festem Seed; jede Verhaltensänderung wird als Diff sichtbar | 1 |
| Determinismus-Test | `city_headless` | Zwei identische Läufe ergeben identische Zustands-Hashes; zusätzlich mit aufgezeichneter Kamerafahrt und Zeitfaktorwechseln | 1 |
| Kausalketten-Tests | `city_headless` | Heizungsausfall, Personalausfall, Zahlungsunfähigkeit, Betriebsschließung laufen in der erwarteten Reihenfolge ab | 2a (vollständige Mietkette ab 2b) |
| Wirtschafts-Jahresläufe | `city_headless` | Geldmenge, Preisniveau, Leerstand, Zufriedenheit über 56 Spieltage innerhalb von Bändern | 2a |
| Content-Validierung | Gebäude-Validator | Alle Validator-Regeln | 2a |
| Navmesh-Determinismus | `cargo test` | Gleicher Kachel-Neuaufbau ergibt bitgleiches Navmesh | 3a |
| LOD-Äquivalenz | `city_headless` | Kennzahlen bei LOD 1 und LOD 2 weichen höchstens 5 % ab | 4 |
| Speicherstand-Rundreise | `cargo test` | Speichern, Laden, Weitersimulieren ergibt denselben Hash wie ohne Speichern; Ladebericht bei Content-Änderungen | 4 |
| Benchmarks | `criterion` + `city_headless` | Laufzeit pro Tick und pro Spieltag gegen Schwellwerte | 1 |
| Visuelle Stichproben | Slot-Vorschau, manuell | Animationen sitzen an Slots, Materialstufen stimmen | 3b |
| Spieltests | manuell, mit Replay-Aufzeichnung | Spielgefühl der aktiven Interaktionen, Zeitraffer, Progressionstempo | 4 |

### Feste Szenario-Erwartungen

- Kein Agent verbringt mehr als eine Spielstunde im selben Task, ohne dass der Task das erlaubt (Schlaf, Arbeit, Pendelschicht).
- Jeder Erwerbstätige ohne Krankmeldung arbeitet an Arbeitstagen mindestens 90 % seiner Schichtzeit.
- Niemand fällt länger als zwei Spielstunden unter 10 bei Hunger, Durst, Energie oder Blase, auch nicht bei Geldmangel (Tafel, Sozialleistung, Notunterkunft).
- Jeder Betrieb mit verfügbarem Personal öffnet höchstens 5 Spielminuten nach Öffnungszeit.
- Bei Schnee sind alle Gehwege mit zuständigem Hausmeister bis 08:00 geräumt.
- Ein gemeldeter Defekt eines Pflichtobjekts erzeugt ab dem dritten Spieltag die Mietminderung laut Vertrag.
- Kein Kunde ist nach Ladenschluss plus 15 Spielminuten noch im Laden; niemand ist über Nacht eingeschlossen.
- Die Summe allen Geldes im Viertel ändert sich nur um die protokollierten Ströme zur und von der Außenwelt.
- Die Menge jedes Warentyps ändert sich nur durch Erzeugen, Verbrauchen und protokollierte Abgänge; Pfanderstattungen sind durch gezahltes Pfand gedeckt.

### Performance-Budgets (Startwerte)

| Bereich | Budget | Bedingung |
| --- | --- | --- |
| Frame gesamt | 16,6 ms (60 FPS) | Volles Viertel, Spieler in einem belebten Mietshaus, Zeitfaktor 1× |
| Simulation LOD 0 | 2,5 ms pro Frame | Bis 80 Agenten in LOD 0, 30 Ticks pro Echtsekunde |
| Simulation LOD 1 und 2 | 1,0 ms pro Frame im Mittel | Übriges Viertel und Außenwelt |
| Navigation | 1,5 ms pro Frame | Asynchrone Pfadanfragen; Kachel-Neuaufbau unter 50 ms im Hintergrund |
| First-Person-Controller und Physik | 1,0 ms pro Frame | Spieler plus Kollider der geladenen Gebäude |
| Brücke und Animation | 2,5 ms pro Frame | Alle LOD-0- und LOD-1-Figuren |
| Rendering (CPU-Anteil) | restliches Budget | GPU separat über Tracy messen |
| Zeitraffer 120× | mindestens 30 FPS | 3.600 Ticks pro Echtsekunde, nahezu alle Agenten in LOD 2, Ereignissprung aktiv |
| Headless ein Spieltag | höchstens 20 s Echtzeit | 300 Agenten, alle LOD 2 |
| Headless ein Spieljahr | höchstens 20 min Echtzeit | 56 Spieltage, Grundlage der Wirtschafts-Jahresläufe in CI |
| Tick-Spitze | höchstens 8 ms | Auch um 04:00 bei Tagesplanung, Verschleiß und Zufriedenheit aller Agenten |

- Tagesplanung, Verschleiß und Zufriedenheitsbewertung um 04:00 werden über mehrere Ticks verteilt.
- Die CI zählt die Instruktionen für einen Spieltag; mehr als 10 % über dem eingetragenen Sollwert schlägt fehl. Ist die Mehrarbeit gewollt, zieht der Pull Request den Sollwert mit Begründung nach. Dazu prüft sie, dass die Simulation auch mit den Features des Spiels auf einem Thread rechnet. Laufzeiten misst sie nicht, sie schwanken auf den Runnern zu stark (vorläufig, Notiz 0072). Für die Ansicht begrenzt ein Test die Dreiecke der Kulisse je Haus und draußen, ebenfalls mit 10 % über dem Sollwert (vorläufig, Notiz 0072).
- Profiling mit Tracy wird mindestens einmal pro Phase systematisch durchgeführt und unter `docs/perf/` dokumentiert.

## Risiken und Gegenmaßnahmen

Die größten Risiken sind ein Umfang, der durch Mieter-, Immobilien- und Verschleißmechaniken ausufert, eine Wirtschaft, die sich nicht ausbalancieren lässt, und eine Navigationslösung ohne deterministischen Laufzeit-Neuaufbau. Der kleinere Maßstab des Viertels senkt dagegen das Performance-Risiko deutlich. Die Tabelle ist nach Wahrscheinlichkeit mal Auswirkung sortiert.

| Risiko | Wahrscheinlichkeit | Auswirkung | Gegenmaßnahme | Frühwarnzeichen |
| --- | --- | --- | --- | --- |
| Umfang wächst schneller als der Fortschritt (Survival-, Mieter-, Immobilien-, Renovierungs- und Handelsmechaniken) | hoch | hoch | Nicht-Ziele festschreiben, harte Abnahmekriterien pro Phase, neue Ideen nur in eine Ideenliste für Phase 6 | Phase läuft doppelt so lang wie geplant; Arbeit an Mechaniken, die in keiner Phase stehen |
| Wirtschaft und Progression lassen sich nicht ausbalancieren (Inflation, Geldmangel, zu schneller oder zu langsamer Aufstieg) | hoch | hoch | Balancing-Profil in RON, Wirtschafts-Jahresläufe in CI mit Bändern für Geldmenge und Preisniveau, Balancing-Ziele in Spielzeit formuliert, Rückfallnetz aus Sozialleistung und Tafel | Geldmenge driftet über ein Spieljahr mehr als 10 %; erstes Haus im Test nach weniger als 3 oder mehr als 8 Spielwochen |
| Content-Aufwand: alle Gebäude begehbar, renovierbar, mit Zustandsstufen | hoch | hoch | Baukasten, Zustandsstufen über Material-Parameter statt eigener Modelle, Grundriss-Vorlagen und Möbel-Sets, CC0-Assets, Verwahrlosungsgrad per Generator | Mehr Zeit in Blender als im Code über mehrere Wochen |
| Navigations-Backend ohne deterministischen Kachel-Neuaufbau oder nicht Bevy-0.20-tauglich | hoch | hoch | Eigener `NavBackend`-Trait, Spike in Phase 0 mit genau diesem Kriterium, Rückfall auf eigene Implementierung für rechtwinklige Räume | Crate ohne Release seit dem letzten Bevy-Release; Neuaufbau-Hashes weichen ab |
| Kausalketten werden undurchschaubar (Spieler versteht nicht, warum ein Mieter auszieht) | mittel | hoch | Gründe in Nachrichten und Telefon-Übersicht anzeigen (Zufriedenheit mit Teilfaktoren), Viertel-Monitor mit Kausalketten-Ansicht, Kausalketten-Tests | Spieltester können Auszüge oder Mietausfälle nicht erklären |
| Aktive Interaktionen fühlen sich zäh oder repetitiv an | mittel | hoch | Kurze Mini-Interaktionen (wenige Echtsekunden), jederzeit automatischer Modus, Autopilot, Spieltests ab Phase 4 | Spieltester schalten fast alles auf automatisch |
| Bevy-Breaking-Changes | sicher | mittel | Version pinnen, Simulation nur auf `bevy_ecs`, Upgrades nur zwischen Phasen | Benötigtes Feature existiert nur in neuer Version |
| Emergentes Verhalten wirkt langweilig oder absurd | mittel | hoch | Viertel-Monitor mit Entscheidungsprotokoll, Persönlichkeit, Status-Effekte, Ereignisse, Snapshot-Tests | Alle NPCs tun zur selben Zeit dasselbe; NPCs pendeln zwischen zwei Tasks |
| Determinismus bricht durch Parallelität, Query-Reihenfolge oder Navmesh-Neuaufbau | mittel | mittel | Determinismus-Regeln, Sortierung nach stabiler ID, Hash-Test in CI mit Kamerafahrt | Determinismus-Test schlägt sporadisch fehl |
| First-Person-Controller hakt in engen Altbauten (Treppen, Türrahmen, Möbel) | mittel | mittel | Spike in Phase 0, Rastermaße im Baukasten, Kollider vereinfacht | Spieler bleibt an Kanten hängen |
| Animationen passen nicht zu Slots und Geometrie | hoch | mittel | Slot-Vorschau-Tool, Rastermaße, einheitliches Rig | Hände greifen ins Leere, Figuren stehen in Möbeln |
| Fehler an LOD-Übergängen (Pop-in, Inkonsistenz) | mittel | mittel | Hysterese, Aufstufen vor Sichtbarkeit, Äquivalenztest | NPCs tauchen sichtbar auf oder springen |
| Physik-Crate (Avian) hinkt Bevy hinterher | mittel | mittel | Nur über Adapter `city_physics`; Rapier als Ausweichlösung | Wie bei Navigation |
| Ton von Themen wie Sucht und Verschuldung kippt ins Geschmacklose | mittel | niedrig | Ton-Leitfaden: nüchtern bis trocken-humorvoll, keine Verherrlichung, Mechanik statt Moral | Spieltester empfinden Texte als zynisch oder belehrend |
| Performance bei voller Viertelgröße | niedrig | mittel | Simulations-LOD, ereignisgetriebener Scheduler, Benchmarks ab Phase 1 | Tick-Zeit wächst stärker als linear mit der Agentenzahl |
| Motivationsverlust in Infrastrukturphasen | mittel | hoch | Jede Phase endet mit etwas Sichtbarem; Viertel-Monitor macht schon Phase 1 und 2 anschaulich; Phase 3 ist geteilt | Wochen ohne sichtbaren Fortschritt |

### Abbruch- und Umsteuerungskriterien

- Ist nach Phase 0 kein Navigationsweg mit deterministischem Kachel-Neuaufbau gefunden, wird das freie Möblieren auf feste Stellflächen pro Raum reduziert; die Simulation bleibt unverändert.
- Erfüllt Phase 2b die Abnahmekriterien nach dem doppelten geplanten Aufwand nicht, werden Status-Effekte auf Erkältung, Erschöpfung und Verschuldung reduziert und Sucht nach Phase 6 verschoben, bevor weitergebaut wird.
- Bleibt die Wirtschaft in Phase 5 instabil, werden Kredite auf feste Makler-Angebote mit vorgegebener Finanzierung beschränkt und Hauspreise über das Balancing-Profil an den Spielfortschritt gekoppelt.
- Verfehlt Phase 5 die Performance-Budgets, wird die Zahl der Bewohner reduziert statt die Simulationstiefe.

## Offene Entscheidungen

Zwölf Entscheidungen sind noch offen, die Kreditfrage ist entschieden; die ersten fünf beeinflussen Phase 0 und 1 direkt und sollten vor dem Start fallen. Jede hat eine Empfehlung, die gilt, solange nichts anderes entschieden wird.

| Entscheidung | Optionen | Empfehlung | Spätestens vor |
| --- | --- | --- | --- |
| Projektname und Crate-Präfix | frei | Arbeitstitel mit Präfix `city_` bis zur Entscheidung | Phase 0 |
| Grafikstil | realistisch, stilisiert, Low-Poly | Stilisiert mit Material-Parametern für Verfall: senkt Content-Aufwand, passt zu CC0-Bibliotheken | Phase 0 |
| Zeitfaktor | 1:10, 1:12, 1:15 | Vorerst 1:15 (Spieltag 1,6 Echtstunden, Peter, 2026-12-23, Notiz 0038); mit Animationen noch einmal ansehen | Ende Phase 0 |
| Navigations-Backend | siehe Kapitel Navigation | Ergebnis des Spikes; Pflichtkriterium deterministischer Kachel-Neuaufbau | Ende Phase 0 |
| Repository | öffentlich, privat | Privat bis Phase 3b, danach neu bewerten | Phase 0 |
| Setting | Gründerzeit-Altbauviertel, Arbeiterviertel der 1970er, fiktive Stadt | Mitteleuropäisches Altbauviertel der Gegenwart mit Hinterhöfen, Jahreszeiten und Schnee | Phase 1 |
| Kalenderlänge | Jahreszeit 7, 14 oder 28 Spieltage | 14 Spieltage pro Jahreszeit, Spieljahr 56 Spieltage | Phase 1 |
| Endgültige Viertelgröße | 150 bis 300 Bewohner, 25 bis 40 Gebäude | Untergrenze sicher planen, Obergrenze nach Lasttest in Phase 1 und Content-Kapazität | Phase 5 |
| Kredite | keine, einfacher Bankkredit, Hypothek mit Zinsmodell | Entschieden: Bankkredit bis 75 % des Kaufpreises ab Phase 5, feste Rate; Grundlage der Progression | Phase 5 |
| Pendeljob für den Spieler | nicht möglich, als Zeitraffer-Schicht | Als Zeitraffer-Schicht mit Durchschnittsergebnis | Phase 4 |
| Tiefe des Handels | nur Trödelladen, zusätzlich Flohmarkt und Kleinanzeigen | Trödelladen plus Sperrmüll und Reparatur-Aufwertung; Flohmarkt als Ereignis in Phase 6 | Phase 4 |
| Ton bei Sucht und Verschuldung | ernst, satirisch, nüchtern | Nüchtern bis trocken-humorvoll, keine Verherrlichung | Phase 2b |
| Gesprächssystem | Interaktionen mit Effekten, LLM-gestützte Gespräche | Interaktionen mit Effekten; LLM als optionale Erweiterung in Phase 6 | Phase 6 |

## Quellen

- [Bevy 0.20 – Release Notes](https://bevy.org/news/bevy-0-20/) (8. Oktober 2026)
- [Bevy 0.18 – Release Notes](https://bevy.org/news/bevy-0-18/) (13. Januar 2026)
- [Bevy 0.18 Released – GameFromScratch](https://gamefromscratch.com/bevy-0-18-released/) (eingebaute Fly- und Pan-Kameras)
- [Bevy's Sixth Birthday](https://bevy.org/news/bevys-sixth-birthday/) (10. August 2026, Stand Bevy Editor)
- [vleue\_navigator auf docs.rs](https://docs.rs/crate/vleue_navigator/latest)
- [oxidized\_navigation auf docs.rs](https://docs.rs/crate/oxidized_navigation)
