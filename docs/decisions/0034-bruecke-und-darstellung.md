# 0034 – Brücke und Darstellung in LOD 2

- **Status:** vorgeschlagen
- **Datum:** 2026-12-21
- **Phase:** 3 (M3, Aufgabe 3.3)
- **Bezug:** 0033 (Graubox-Geometrie), 0006 (Ortsgraph), Issue #118; Projektplan
  „im `FixedUpdate` getaktet“ (`projektplan.md:1267`)

## Kontext

Bis 3.1a zeigte `city_view` nur das leere Viertel. Für den ersten sichtbaren
Schnitt von M3 soll die Ansicht dieselbe Simulation rechnen wie
`city_headless` und `city_monitor` und die Bewohner im Viertel zeigen, bevor
es LOD 0 und Raster-Navigation gibt (3.4, 3.5). Dafür braucht es einen Takt,
der vom Zeitfaktor abhängt, eine Darstellung der Agenten in LOD 2 und einen
Aufnahme-Modus, mit dem Peter Bilder ohne eigenen Build sieht.

Die Ansicht darf den Zustand nur lesen. Sie ändert ihn ausschließlich über
Intents, sonst wäre ein Lauf mit Ansicht nicht mehr mit einem Headless-Lauf
vergleichbar.

## Entscheidung

**Laden.** `city_view` lädt Content und Szenario wie `city_monitor`
(`--content`, `--scenario`, sonst das Mini-Viertel mit Seed 1), legt
`SimWorld` als Bevy-Ressource `Sim` an und spult vor dem ersten Frame bis
zur Startzeit vor. Start ist Tag 2 (Dienstag) 03:30 bei 5×; `--day`, `--at`
und `--tick` setzen eine andere Startzeit.

**Takt (E6).** Ein System in `Update` vor allen Darstellungssystemen:

1. Ein Zeitfaktor-Wechsel (Tasten 1–5) geht als
   `push_intent(now, SetTimeScale(s))` an die Simulation. Pause (Leertaste)
   ist kein Intent; ohne Ticks ändert sich der Zustand nicht.
2. Ganzzahliger Akku in Nanosekunden mal Ticks je Sekunde (u128):
   `acc += dt_ns × ticks_per_real_second`, `n = acc / 10⁹`, Rest bleibt
   stehen. Ein f64-Akku käme über 600 Frames auf 239 statt 240 Ticks.
3. `run_until(now + n, true)`; der Rest `acc / 10⁹` ist der Anteil für die
   Darstellung (`scene_time = now − 1 + Anteil`).
4. „Max“ (`TimeScale::Headless`) rechnet in Stücken von 600 Ticks
   (5 Spielminuten), bis 8 ms Wanduhr je Frame verbraucht sind.
5. Höchstens `4 × ticks_per_real_second` Ticks je Frame (4 s Echtzeit,
   bei 1× also 96 Ticks); der Überschuss nach einem Hänger wird verworfen
   und gezählt.

**Abweichung vom Projektplan:** Der Takt läuft in `Update`, nicht im
`FixedUpdate`. Die Tickzahl folgt aus Wanduhr und Zeitfaktor;
`FixedUpdate` bräuchte je Stufe einen eigenen Takt (24 Hz bei 1×, 2880 Hz
bei 120×). Für das Ergebnis ist das gleich, weil der Zustand nur von Ticks
und Intents abhängt. Der Test `bridge_ticks_match_headless` belegt das: Er
fährt die Brücke mit fester Schrittweite durch Max, 1×, 5×, 20× und Pause und
spielt die gesendeten Intents in einer zweiten `SimWorld` mit
`run_until` nach; beide Hashes sind gleich.

**Darstellung in LOD 2 (E4, E5).** `city_scene` liefert je Frame die Posen
(fester Standpunkt je Agent und Ort, Kante als zwei gerade Stücke über den
Portalpunkt). `city_view` hält eine Kapsel je `AgentId` (1,8 m, mit Nase für
die Blickrichtung, Farbe nach Rolle), legt sie beim ersten Erscheinen an,
blendet sie mit dem Stockwerk-Schnitt aus und löscht sie, wenn der Agent aus
`AgentIndex` verschwindet. Tram und Außenwelt bleiben unsichtbar.

**UI (E8).** Bevy-UI mit `UiTargetCamera`, damit Beschriftungen und Overlay
auch im Aufnahme-Bild erscheinen; kein egui im Spiel. Beschriftung
„Vorname · Tätigkeit“ bis 40 m Abstand (statt 30 m, damit die Übersicht über
die Straße noch Namen zeigt), verdeckt durch die gezeigten Graubox-Teile
(Strahl zum Kopf gegen die Boxen), sich überlappende Schilder stapeln nach
oben. Das Overlay oben links zeigt Wochentag, Uhrzeit, Zeitfaktor, Schnitt,
Zähler (sichtbar, unterwegs, Außenwelt), Tick und FPS. Schrift ist Hack aus
`epaint_default_fonts` (schon im Lockfile über egui), weil die eingebaute
Schrift von Bevy nur ASCII kann.

**Aufnahme-Modus (E9).** `--shots DATEI --out ORDNER` nimmt eine Serie auf:
je Zeile Tag, Uhrzeit, Kamera (Kamerapunkt, `x,y,z,yaw,pitch` oder
`folge:NAME[@dx,dy,dz]`), Stockwerk (`alle`, Zahl, `auto` mit Folgekamera)
und Dateiname. Die Simulation steht während der Aufnahme; vor jedem Bild
rechnet sie mit `run_until(…, true)` bis zur Zeile, und das Bild wird erst
nach 3 Frames ohne ausstehende Pipeline geschrieben. Exit-Code 3, wenn ein
Bild fehlt oder fast nur Himmel zeigt. Die Serie „Bäcker-Morgen“ liegt in
`crates/city_view/shots/m3.txt` (15 Bilder, Peter Schwarz von 02:00 bis
07:05). Die Folgekamera gibt es auch interaktiv (`--cam folge:NAME`), sie
endet mit einer Flug- oder Kamerapunkt-Taste.

## Alternativen

- **`FixedUpdate` wie im Projektplan:** ein Takt je Zeitfaktor oder viele
  Ticks je Fixed-Schritt; mehr Aufwand ohne anderes Ergebnis.
- **f64-Akku:** einfacher, verliert aber Ticks (siehe oben) und macht den
  Vergleich mit Headless unscharf.
- **egui für Overlay und Beschriftung:** schneller gebaut, landet aber nicht
  im Aufnahme-Bild und widerspricht 3.9.
- **Start 04:30 (E18):** Der Bäcker mit Seed 1 steht um 03:46 auf und geht
  um 04:47 los. Bei 5× ist eine Sekunde eine Spielminute; ab 03:30 steht er
  nach etwa 16 s auf und bricht nach etwa 77 s auf. Bei 04:30 sähe man
  vom Morgen in der Wohnung nur noch die letzten Minuten.

## Folgen

- Die Simulation bleibt unverändert; Hashes und Snapshots sind gleich.
- Erkenntnisse aus der Serie:
  - Der Treppenabschnitt ist in LOD 2 ein gerader Weg durch die
    Treppengeometrie; zeitweise steckt die Kapsel unter dem Lauf. Weil
    LOD 0 in 3.4 derselben Polylinie folgt, bleibt das offen (F7).
  - Der Umweg über die Straßenmitte (#115, F7) ist deutlich sichtbar: Für
    7 m Querung läuft der Bäcker zur Mitte bei x = 33,5 und zurück.
  - Zwei Bewohner heißen Peter; die Beschriftung zeigt nur Vornamen.
    `folge:` nimmt deshalb auch `Vorname_Nachname` oder eine `AgentId`.
- Der Executor (E17, R1) ist nicht Teil dieses Schnitts; der Test prüft nur
  Takt und Stückelung der Brücke.
- Unter Lavapipe (Software-Vulkan) dauert ein Frame der Ansicht etwa
  90–110 ms; das sagt nichts über echte GPUs. Die 60-FPS-Messung folgt in
  3.9 (F9).
- Aufnahmen in CI (F3) und Begleitdateien mit Pixelprüfung folgen nach der
  Abnahme in einem eigenen PR.
