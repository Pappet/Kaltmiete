# 0051 – Speichern und Laden

- **Status:** vorgeschlagen
- **Datum:** 2026-12-23
- **Phase:** 4 (M4, Aufgabe 4.10)
- **Bezug:** 0011 (stabile IDs), 0036/0037/0040 (Navigation, Körper, LOD),
  Projektplan „Persistenz, Determinismus und Replays“

## Kontext

Ein Speicherstand muss den ganzen Simulationszustand tragen: Nach dem Laden ist
der Zustands-Hash gleich, und der Weiterlauf ist bitgleich mit dem Lauf ohne
Unterbrechung. `city_save` hat Kopf, Format (MessagePack mit Feldnamen, zstd)
und das Intent-Protokoll, aber noch keinen Zustand.

Drei Dinge machen das schwierig:

1. **Der Hash ist nicht der Zustand.** `ActiveInteraction::started_at`,
   anstehende Intents und die Weckwarteschlange stehen nicht im Hash. Gleicher
   Hash nach dem Laden genügt also nicht als Beweis.
2. **Zustand wächst.** Miete, Status-Effekte, Gegenstände und der Spieler-Agent
   bringen neue Felder, Komponenten und Ressourcen. Vergessenes muss auffallen.
3. **Laufende Nummern.** `PlaceId` ist die Stelle in der sortierten Liste aller
   Orte: Ein neuer Raum verschiebt alle folgenden. Die Nummern der Einheiten,
   `Entity`, Kacheln und Slots gelten ebenso nur in einer Welt.

## Entscheidung

### Gespeichert, abgeleitet, ausgelassen

`city_sim::save` hat einen Typ `SimState` (nur Daten, serde) und zwei Wege:
`SimWorld::snapshot()` zwischen zwei Ticks und `SimWorld::restore()`.

| Klasse | Was |
| --- | --- |
| gespeichert | alle Felder, von denen der Verlauf abhängt: Uhr, Seed, Eingaben und anstehende Intents, je Agent und Objekt seine Komponenten, Reservierungen, Schlangen, Joints, Rufe, Haushalte, Konten, Daueraufträge, Waren, Ansprüche auf Leergut und das Besuchsgedächtnis der Flaschensammler (Notiz 0046), Betriebe, Haushaltsaufgaben, Sozialleistung, Defekte, Aufträge, Mietverträge (Notiz 0031), Zufriedenheit der Mieter (Notiz 0047), Postfach des Spielers (Notiz 0057), Temperaturen, Ortssperren, Weckwarteschlange, Weckzähler |
| gespeichert, obwohl nicht im Hash | Personal und Ort des Handwerksbetriebs, die Einheiten mit möglichem Melder (über ihren Namen) und die Defekte, die auf einen warten (seit Notiz 0031 gleichen beide dem Neubau, sie stehen trotzdem weiter im Stand). Dazu die Reihenfolge der bevölkerten Viertel (neue Ressource `Districts`) |
| neu abgeleitet | Kataloge und Regeln aus dem Content; Indizes (nach Ort, Agent, Objekt, Slot, Verfall); Kundenfenster-Sicht und Fahrplan der Betriebe; Personal je Laden; Zähler der Agenten mit Rolle und in LOD 0; Wärmeverlust der Räume; Navigation |
| ausgelassen | Debug-Daten und Statistik: `DecisionLog`, Task-, Buchungs- und Instandhaltungsereignisse, Zähler von LOD, Navigation und Schedule-Läufen; Testhaken |

Der Zufall eines Agenten oder Objekts steht als Wortposition im Stand; Startwert
und Strom folgen aus Welt-Seed und ID.

Eine feste Reihenfolge der Entities gibt es nicht. Agenten und Objekte entstehen
beim Laden nach ID; dass die Reihenfolge nichts ändert, sichern die
Determinismus-Regeln schon heute zu.

### Vergessenes fällt auf

- **Feld:** Werttypen bekommen `Serialize`/`Deserialize`; ein neues Feld ist
  damit gespeichert. Zusätzlich zählt jeder Typ im Modul `save` alle seine Felder
  auf (Trait `Relink`, der Orte und Entities umschreibt): Ein neues Feld hält den
  Compiler an, bis entschieden ist, ob es auf einen Ort zeigt. Ressourcen mit
  Indizes und die Komponenten werden beim Schreiben ohne `..` zerlegt.
- **Typ:** Eine Tabelle führt jede Komponente und Ressource als gespeichert,
  abgeleitet oder ausgelassen, mit Grund. Ein Test vergleicht sie mit allem, was
  eine Welt nach mehreren Spieltagen registriert hat, und mit den
  `derive(Component)` und `derive(Resource)` im Quelltext. Der zweite Vergleich
  findet auch Typen, die in keinem Testlauf vorkommen.
- **Zur Laufzeit:** Der Kopf trägt den Zustands-Hash beim Speichern. Weicht er
  nach dem Laden bei gleichem Content und ohne Korrektur ab, bricht `city_headless` ab,
  statt einen Stand mit Verlust weiterzuschreiben. Dasselbe geschieht, wenn ein neuerer Programmstand
  mehr in den Hash nimmt; das ist bis 4.14 gewollt.

### Neuen Zustand anmelden

1. Typ in `save/classes.rs` eintragen: gespeichert, abgeleitet oder ausgelassen.
2. Gespeichert: Komponente als Feld in `SavedAgent` (oder `SavedObject`),
   Ressource als Feld in `SimState`; in `snapshot` schreiben, in `fill` bzw.
   `restore_agent` setzen. Abgeleitet: in `restore` neu bauen. Indizes in einer
   gespeicherten Ressource bekommen ein Paar `saved()`/`restored()`.
3. Neue Typen und Felder in `save/relink.rs` aufzählen, auch neue Felder von
   `SimState`; ohne das übersetzt es nicht.
4. In `save::tests::busy_days` so anlegen, dass der Zustand vorkommt. Der Test
   zählt danach je Typ die Entities vor und nach dem Laden. Eine Ressource kommt
   in `same_indexes` dazu; fehlt sie dort, nennt der Test sie.
5. Nennt der Zustand Content über seine ID (Warentyp, Status-Effekt, Rolle), in
   `save/content.rs` prüfen: ablehnen (`check`) oder richten (`uses`,
   `forget_events`). Den Fall in `other_changes_are_refused_by_name` ergänzen.

### Verweise

- Agenten, Objekte, Haushalte, Posten, Defekte und Aufträge haben stabile IDs und
  stehen so im Stand. `Entity` wird nie geschrieben, sondern beim Laden aus der
  ID bestimmt.
- Orte stehen als Nummer im Stand, dazu einmal die Tabelle Nummer →
  `<viertel>/<ort>`. Beim Laden wird jede Nummer über den Namen übersetzt. Das
  erfüllt „stabile String-IDs statt Indizes“, ohne den Namen tausendfach zu
  schreiben.
- Körper in LOD 0 nennen Kacheln und Slots der Nav-Geometrie. Der Stand trägt
  deren Prüfsumme. Passt sie nicht oder ist keine Navigation gesetzt, verlieren
  alle ihren Körper und gehen in LOD 2. Das ändert den Ablauf nicht (0040). Die
  LOD-Zuweisung hebt im nächsten Tick wieder, wer nah genug ist; draußen zwischen
  35 und 45 m bleibt man unten, bis der Fokus näher kommt.

### Datei

`MAGIC`, Version (u32), dann zstd mit Prüfsumme über MessagePack: Kopf, Aufbau,
Zustand. Die Version steht außerhalb, damit eine neuere Datei auch mit geändertem
Kopf einen klaren Fehler gibt.

- **Kopf:** wie bisher, dazu der Zustands-Hash. Er lässt sich allein lesen (Liste
  der Spielstände).
- **Aufbau:** das Szenario als JSON-Wert mit den Werten der Kommandozeile und die
  Navigation. Ohne Intents, wie im Protokoll: Die anstehenden stehen im Zustand.
  Szenarien ändern den Content nach dem Laden (Rollen, Eigentümer, Kopien); ohne
  sie entstünde ein anderer Katalog.
- **Versionen:** `SAVE_VERSION` bleibt 1, es gibt noch keine Datei. Die Version
  wird geprüft, bevor der Zustand gelesen wird; eine neuere oder unbekannte ist
  ein klarer Fehler. Neue Felder tragen `#[serde(default)]`,
  unbekannte in den Hauptstrukturen sind ein Fehler. Eine strukturelle
  Änderung erhöht die Version und bringt eine Funktion mit, die das Dokument der
  Vorgängerversion umschreibt. **Bis zum ersten Spieltest (4.14) gilt Version 1
  als beweglich**, damit die parallelen Aufgaben keine Migrationen für
  Stände schreiben, die niemand hat.
- **Dateisicherheit:** erst vollständig in `<name>.tmp` im selben Ordner
  schreiben, auf den Datenträger zwingen, dann umbenennen. Ein Absturz lässt den
  alten Stand stehen.

### Autosave

Einmal je Spieltag nach Abschluss der Tagesplanung, also ab dem Tick nach dem Bau
des nächsten Betriebstags (04:00:08). Drei Plätze, der neueste ist immer
`autosave_1`: neuen Stand fertig schreiben, 2 → 3, 1 → 2, neu → 1. So braucht die
Reihenfolge keine Uhr und bleibt auch nach dem Laden eines älteren Stands richtig.
Ein Absturz beim Umbenennen lässt höchstens eine Lücke; dann ist der erste
vorhandene Platz der neueste. Ein gescheiterter Autosave ist eine Warnung und
beendet den Lauf nicht. `city_headless` schreibt am ersten Messpunkt danach
(04:10).
Der Autosave vor einem Hauskauf kommt mit dem Hauskauf.

### Geänderter Content

Die Prüfsumme im Kopf entscheidet nur, ob ein Hinweis nötig ist. Geprüft wird
immer, was der Stand braucht:

- **Fehlendes Objekt** (nicht mehr platziert, anderer Ort oder Typ), in dieser
  Reihenfolge: Defekt und Auftrag enden ohne Kosten („anders heil“; die Kennzahlen
  zählen das als Behebung). Wer es nutzt, reserviert hat, dort ansteht, es gebunden
  hat oder unbezahlte Ware daraus trägt, bricht mit den normalen Regeln ab, ohne
  Malus. Rufe und Ereignisse dazu verfallen, die Ware darin geht ab. Dann fällt das
  Objekt weg, und wer am Ort noch ansteht, wird neu geprüft.
- **Neues Objekt:** wird mit seinem Startzustand aufgestellt, ein kaputtes mit
  Defekt. Behält es die ID eines anderen, ist jener Verweis vorher schon getilgt.
- **Geänderter oder fehlender Task, Interaktion:** Der Stand trägt eine Prüfsumme
  jeder Definition, die gerade läuft. Weicht sie ab, bricht der Task ab. Eine
  Schrittnummer in einer geänderten Folge hätte sonst eine andere Bedeutung. Ein
  laufender Auftrag kostet dabei weder Versuch noch Anfahrt. Die Prüfsumme entsteht
  aus der Debug-Ausgabe: Der Anzeigename zählt nicht, aber auch ein neues **Feld** in `TaskDef` oder `Interaction`
  bricht beim ersten Laden danach laufende Tasks ab. Von Objekttypen zählen nur
  Slots, Interaktionen und der Behälter.
- **Objekttyp mit neuem Zustand oder geändertem Verschleiß:** Fehlende Zustände
  bekommen ihren Startwert, der eigene Zufall folgt derselben Regel wie beim
  Aufstellen.
- **Größe, Tasche, Behälter oder Grundriss** (Notiz 0046) lassen einen Gegenstand
  nicht mehr zu: Laden scheitert mit einer Liste, wie bei allem anderen. Das gilt
  auch für Herrenloses in einem Objekt, das kein öffentlicher Behälter dafür mehr
  ist, und für Loses ohne Größe: Beides nähme niemand mehr. Geprüft wird nach den
  Korrekturen; was mit seinem Objekt verschwindet, zählt nicht.
- **Mülleimer fehlt, während jemand die ganze Zone absucht** (Notiz 0046): Sein
  Inhalt geht ab und fällt aus dem Anspruch (`ItemClaims::forget`); die Suche läuft
  weiter.
- **Vergessene Zone:** Einen Außenbereich, den es nicht mehr gibt, streicht das
  Besuchsgedächtnis (`VisitedPlaces`) ohne Eintrag im Ladebericht. Das hilft nur, wenn
  sonst nichts auf ihn zeigt. Liegt dort noch etwas oder war jemand kürzlich da,
  scheitert das Laden wie bei jedem fehlenden Ort.
- **Geänderte Werte eines Status-Effekts** gelten ab dem Laden, ohne Eintrag im
  Ladebericht (Notiz 0045).
- **Alles andere** (Ort, Einheit, Rolle, Ware, Bedürfnis, Betrieb oder Eigentümer fehlt oder
  ist neu, ein genannter Status-Effekt fehlt, eine vermietete Wohnung gehört jemand
  anderem): Laden scheitert mit einer Liste dessen, was nicht passt. Ein neuer Ort, den
  der Stand nicht nennt, stört nicht. Der
  Umsetzungsplan sieht für das MVP nur fehlende Objekte vor.

Jede Korrektur steht im Ladebericht. Ohne Änderung am Content gibt es keine.

### `city_headless`

- `--save DATEI` schreibt den Stand am Laufende, `--autosave ORDNER` je Spieltag.
- `--load DATEI` setzt fort. Szenario, Seed und Navigation kommen aus der Datei;
  erlaubt sind daneben `--days` (letzter Spieltag, gezählt ab Tag 1), `--save`,
  `--autosave` und `--content`. Ausgabe sind die Tageszeilen mit Hash. Report und
  Erwartungen gibt es nicht: Sie zählen ab Tag 1.

## Prüfung

- **Kette:** Ein ununterbrochener Lauf legt an vielen Zeitpunkten einen Stand ab.
  Von jedem wird geladen und bis zum nächsten gerechnet; dort müssen die
  **geschriebenen Bytes** gleich sein, nicht nur der Hash. Einzelne laufen bis zum
  Ende durch, weil ein falscher Index erst später wirken kann.
- **Zeitpunkte:** ein krummes Raster, dazu jeder Tick, an dem eine Lage zum ersten
  Mal auftritt (Kante, Interaktion, Schlange, Warten auf Mitakteure, laufender
  Joint, Ladenschluss, Reparatur, unbezahlte Ware, Körper auf dem Weg …). Der Test
  verlangt, dass jede Lage vorkam. Ladenschluss mit Kundschaft, abgelehnter Ruf und
  `Wait` kommen in den Szenarien nicht vor; ein eigener Test stellt sie nach.
- **Läufe:** alle Szenarien im Ordner, mit und ohne Ereignissprung.
- **Abgeleitetes:** Nach dem Laden gleichen die Indizes denen der alten Welt, ebenso
  jede Komponente direkt: Was schon beim Schreiben fehlt, fehlt in den Bytes beider
  Seiten.
- **Geänderter Content:** Bett, Schlange, Theke und Auslage fehlen mitten in der
  Nutzung oder kommen mit anderem Typ zurück; danach läuft die Welt weiter.
- **Datei:** kein gekipptes Bit und keine Kürzung führt unbemerkt zu anderem
  Inhalt; Rotation mit
  Lücken; Rundreise über die Kommandozeile mit Kopien und Last-Agenten.
- **Verschobene Orte:** Laden mit einem zusätzlichen Viertel vor dem ersten,
  weiterrechnen, zurückübersetzen, vergleichen.

**Gemessen** (Release, Cloud-Container mit 4 Kernen, Tag 4 um 10:00, ohne das
Schreiben auf den Datenträger): Mini-Viertel 13 KB, 0,8 ms zum Schreiben (mit
Zustands-Hash), 2,0 ms zum Laden. Zehn Kopien 101 KB, 7,6 ms und 14,3 ms.

## Alternativen

- **Startstand plus Protokoll nachrechnen.** Kein neues Format, aber das Laden
  dauert so lange wie das Spiel bisher, und jede Regeländerung verwirft alle
  Stände.
- **Eigene Speichertypen als Spiegel aller Zustandstypen.** Trennt Format und Code
  sauber, verdoppelt aber rund sechzig Typen, und ein vergessenes Feld fällt nur
  auf, wenn der Spiegel vollständig zerlegt. Lohnt sich erst mit echten alten
  Ständen; der Weg dorthin bleibt offen.
- **Reflexion über `bevy_reflect`.** Speichert auch Indizes und Debug-Daten und
  zieht eine Abhängigkeit in die Simulation.
- **Alles speichern, auch Indizes.** Einfacher zu laden, aber ein falscher Index
  bliebe für immer im Stand.
- **Bei anderer Prüfsumme das Laden verweigern.** Schon ein Kommentar in
  `balance.ron` änderte sie.

## Offene Fragen an Peter

1. **Geänderter Content jenseits von Objekten:** Laden verweigern mit Liste
   (eingebaut, Empfehlung) oder schon jetzt reparieren (Agenten in den Eingang
   setzen, Rolle verlieren)? Empfehlung: verweigern bis Phase 5.
2. **Ware in einem verschwundenen Möbel:** geht ohne Erstattung verloren und zählt
   als Abgang (eingebaut, Empfehlung), oder zum Kaufpreis erstatten? Der
   Projektplan nennt eine Erstattung nur für unbekannte Warentypen.
3. **Autosave-Zeitpunkt:** täglich kurz nach 04:00 mit drei Plätzen, wie im
   Projektplan. Reicht das für das MVP, oder zusätzlich beim Beenden?

## Folgen

- Wer eine Komponente, eine Ressource oder ein Feld ergänzt, muss sich
  entscheiden: Compiler oder Test halten an, bis der Eintrag steht.
- Varianten von Zustands-Enums und Feldnamen gespeicherter Typen sind jetzt Teil des
  Formats: Varianten nur anhängen, beides nie umbenennen. Eine eingecheckte
  Referenzdatei, die das prüft, lohnt sich erst mit festem Format (ab 4.14).
- Offen: Verliert ein Objekttyp im Content seine Reparierbarkeit, bleibt ein gerade
  kaputtes Objekt nach dem Laden kaputt.
- `city_view` lädt und speichert noch nicht; Menü, Taste und der Neuaufbau der
  Darstellung sind eine eigene Aufgabe (*erledigt*, Notiz 0074). Ebenso die Anzeige des Ladeberichts im
  Viertel-Monitor und der RON-Export zum Vergleichen.
  Protokolle, die an einem Speicherstand beginnen: Notiz 0071.
