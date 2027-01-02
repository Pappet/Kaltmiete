# Kompatibilitätsmatrix

Wird bei jedem Bevy-Upgrade und am Ende jeder Phase aktualisiert
(Projektplan, „Versionierungsstrategie“). Bevy-Upgrades nur zwischen Phasen.

| Komponente | Version | Eingebunden über | Hinweis |
| --- | --- | --- | --- |
| Rust | 1.101.0, Edition 2024, MSRV 1.97.1 | `rust-toolchain.toml` | gilt für CI und rustup; ohne rustup zählt die installierte Version, ab der MSRV. MSRV vorgegeben durch Bevy 0.20.1 |
| Bevy | =0.20.1 | `city_view`, `city_physics`, `city_materials` | exakt gepinnt |
| bevy_ecs | =0.20.1 | `city_sim` | einzige Bevy-Crate in der Simulation |
| Avian 3D | =0.8.0 | `city_physics` (Adapter) | Rückfallebene Rapier 3D |
| egui / eframe | =0.38.0 | Tools, `city_tools_common` | eframe-API ab 0.38: `App::ui` statt `App::update` |
| bevy_egui | – | noch nicht eingebunden | 0.43.1 passt zu Bevy 0.20 |
| Navigations-Backend | eigenes Raster, Format-Version 1 | `city_nav_grid` | keine Drittcrate; Notizen 0004 und 0036 |

**Letzte Prüfung:** 2026-12-26 (Ende von M2: alle Versionen unverändert; Clippy
läuft auch mit Rust 1.101). Seit 2026-12-31 steht Rust fest auf 1.101.0. Letzter
dokumentierter Start der Fensterprogramme: 2026-12-19 (Aufgabe 0.2).

## Geprüfte Plattformen

| Datum | OS | CPU / GPU | Rust | Ergebnis |
| --- | --- | --- | --- | --- |
| 2026-12-19 | Fedora Linux 43, Kernel 7.3.4, Wayland | AMD Ryzen AI 9 HX 370, Radeon 890M (integriert), Vulkan über Mesa 25.3.6 (RADV) | 1.99.1 (Fedora-Paket, ohne rustup) | `city_headless`, `city_monitor` und `city_view` starten ohne Fehler; Fenster öffnen sich |

Erster Build auf dieser Maschine (Debug-Profil, leerer `target/`-Ordner bis auf einen
vorherigen Release-Build von `city_headless`): `city_monitor` 2 min 19 s,
danach `city_view` 5 min 05 s. Bevy meldet „GPU clustering“ und „GPU
preprocessing“ als unterstützt.

Auffälligkeiten:

- Unter Fedora fehlen für die Fensterprogramme die Pakete `wayland-devel` und
  `libxkbcommon-devel` (`sudo dnf install wayland-devel libxkbcommon-devel`);
  `alsa-lib-devel`, `systemd-devel` und `pkgconf-pkg-config` waren vorhanden.
- Git LFS ist nicht nötig, solange keine LFS-Dateien im Repository liegen.
- Windows ist noch nicht geprüft; die Abnahme von 0.2 erfolgte auf Peters
  Entscheidung unter Linux.

## `city_view`: Start und Tasten (ab 3.1a)

Start im Repository-Wurzelverzeichnis, weil der Content aus `content/`
geladen wird:

```bash
cargo run --release -p city_view                         # Startmenü: fortsetzen, neues Spiel, laden
cargo run --release -p city_view -- --fp                 # gleich das neue Spiel, ohne Menü und Spielstände
cargo run --release -p city_view -- --beobachter         # Übersicht, alle Stockwerke
cargo run --release -p city_view -- --beobachter --cam haus_a --floor 0
```

Die Tasten hier gelten im Beobachter, die zu Fuß stehen unter „First-Person“.

| Taste | Wirkung |
| --- | --- |
| Pfeiltasten | umsehen, 90° je Sekunde zur Seite und 60° nach oben und unten; geht im Flug und ohne Maus |
| rechte Maustaste halten + Maus | umsehen |
| W A S D | waagerecht über das Viertel, W in Blickrichtung; die Höhe bleibt, auch beim Blick nach unten |
| Q / E | ab / auf; nur diese Tasten ändern die Höhe |
| Umschalt | 4× so schnell; Mausrad: Grundtempo |
| F1–F6 | Kamerapunkte `uebersicht`, `haus_a`, `strasse`, `baeckerei`, `hof`, `treppenhaus` (senkrecht von oben); die Ziffern bleiben für den Zeitfaktor (3.3) frei |
| Bild↓ / Bild↑ (oder V / R) | Stockwerk-Schnitt: alle → 3. OG → … → EG → Keller und zurück |
| C | Decken und Dächer ein- und ausblenden |
| M | Möbel ein- und ausblenden (ab 3.1b), Modelle wie Kästen |
| N | Slot-Marker ein- und ausblenden (ab 3.1b) |
| G | Kollider als Drahtgitter ein- und ausblenden (ab 3.1b) |

Das Grundtempo ist 8 m/s. Über 12 m Höhe wächst es für W A S D mit der Höhe,
höchstens auf das Vierfache ab 48 m: Aus der Übersicht ist man so in zwei
Sekunden am anderen Ende des Viertels. Q und E bleiben beim Grundtempo.

Optionen: `--cam NAME|x,y,z,yaw,pitch` (Meter, Grad; `yaw` 0° = Blick nach
Norden), `--floor N|alle`, `--decken` (Decken und Dächer von Anfang an),
`--size BxH`, `--dichte 1|2` (nur mit `--headless`), `--msaa 1|4`, `--no-shadows`,
`--frames N` (Mindestzahl Frames vor der Aufnahme, höchstens 10 000), `--keine-moebel`,
`--slots`, `--kollider`, `--info` (siehe unten).

**Aufnahme ohne Fenster** (Container, CI; Lavapipe aus `mesa-vulkan-drivers`):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --screenshot bild.png --cam uebersicht --size 1280x720
```

`--dichte 2` rechnet dasselbe Bild mit doppelt so vielen Pixeln je Seite: `--size
1280x720` ergibt 2560 × 1440. Schrift und Anzeige wachsen mit, die Aufteilung bleibt.
Im Fenster bestimmt der Bildschirm die Dichte.

Die Pipelines werden immer synchron kompiliert, und die Aufnahme wartet, bis
3 Frames lang keine Pipeline mehr aussteht. Exit-Code 3, wenn kein Bild
geschrieben wurde (600 Frames über `--frames` hinaus, Render- oder
Schreibfehler) oder wenn weniger als 10 % der Pixel etwas anderes als den
Himmel zeigen (falsche Kamera oder falscher Schnitt; das Bild bleibt zur
Ansicht liegen). Bei falschen Optionen Exit-Code 2. MSAA 8 wird abgelehnt,
weil Lavapipe es nicht kann. Unter Lavapipe dauert ein Bild 2–3 s vom Start
bis zur Datei.

## `city_view`: Simulation, Zeitfaktor und Aufnahmeserie (ab 3.3)

Die Ansicht lädt Content und Szenario wie `city_monitor` und rechnet die
Simulation selbst (Notiz 0034). Das Vorspulen dauert unter einer Sekunde. Das
Spiel läuft im Mini-Viertel (Seed 1), der Spieler wohnt in der
Bruchbude (Notiz 0050):

| Aufruf | Spieler | Beginn |
| --- | --- | --- |
| `city_view` | ja | Startmenü; ein neues Spiel Mo 07:00 (Tag 1), 1×, zu Fuß in der Wohnung |
| `--fp` | ja | dasselbe neue Spiel, ohne Menü und Spielstände |
| dazu `--day`, `--at` oder `--tick` | ja, er zieht erst dann ein | dort, sonst ebenso |
| dazu `--cam`, `--floor` oder ein `--scale` außer 1 | ja | im Beobachter; `Tab` führt zum Spieler |
| `--beobachter` | nein | Di 03:30 (Tag 2), 5×, Übersicht, kurz bevor der Bäcker aufsteht |
| `--scenario DATEI` | nur mit Feld `player` in der Datei | mit ihm zur Zeit aus `start`, sonst wie die erste Zeile; ohne ihn wie `--beobachter` |
| `--messen`, `--screenshot`, `--shots` | nein, auch nicht aus dem Szenario | je Szene, Zeile oder Option |
| `--shots` mit der Zeile `spieler` in der Serie | ja, auch mit `--beobachter` | je Zeile |

Messungen und die übrigen Aufnahmen laufen ohne Spieler, weil er Geld, Ware und Wege der
Bewohner verschieben kann: Werte und Bilder bleiben so mit den alten vergleichbar.

```bash
cargo run --release -p city_view -- --beobachter                                # Di 03:30, 5×
cargo run --release -p city_view -- --beobachter --day 2 --at 04:45 --scale 1   # andere Startzeit, 1×
cargo run --release -p city_view -- --beobachter --cam folge:Peter_Schwarz      # dem Bäcker folgen
cargo run --release -p city_view -- --scenario scenarios/mini_7_tage.ron
```

**Mitten hinein** (Notiz 0060): Diese Vorlagen in `scenarios/start/` rechnen das Viertel ohne
den Spieler bis zu ihrer Zeit vor, dann zieht er ein. Das Terminal zählt die Spieltage mit
(„Vorlauf: Tag 2 von 5 fertig“). Im Runner
dauert er im Release bis Tag 5 unter einer Sekunde, bis Tag 28 gut drei.

```bash
cargo run --release -p city_view -- --scenario scenarios/start/tag_5_18_uhr.ron          # Fr 18:00, Feierabend zu Hause
cargo run --release -p city_view -- --scenario scenarios/start/schichtbeginn.ron         # Di 06:50 vor der Bäckerei, um 07:00 beginnt deine Schicht
cargo run --release -p city_view -- --scenario scenarios/start/bewerbung.ron             # Di 10:00 in der Bäckerei, um die Stelle bewerben
cargo run --release -p city_view -- --scenario scenarios/start/kistenjob.ron             # Mo 08:00 im Gemeindezentrum, gegenüber hängen zwei Jobs aus
cargo run --release -p city_view -- --scenario scenarios/start/kneipe.ron                # So 20:50 vor der Kneipe, hineingehen und am Ausschank bestellen
cargo run --release -p city_view -- --scenario scenarios/start/makler.ron                # Di 10:00 im Maklerbüro mit 1.500 €, Haus C kaufen
cargo run --release -p city_view -- --scenario scenarios/start/eigenes_haus.ron          # Di 09:45 vor Haus C, das dir gehört; mit `M` die leere Wohnung C3 vermieten
cargo run --release -p city_view -- --scenario scenarios/start/kasse_mit_schlange.ron    # Sa 07:48:50 in der Bäckerei, Schlange an der Kasse
cargo run --release -p city_view -- --scenario scenarios/start/zahltag.ron               # Mo 07:55, um 08:00 Löhne und Miete
cargo run --release -p city_view -- --scenario scenarios/start/kalte_wohnung.ron         # Mi 19:00, Heizung kaputt, erkältet
cargo run --release -p city_view -- --scenario scenarios/start/kasse_uebernehmen.ron     # Sa 07:58 hinter der Theke im Kiosk, kassieren
cargo run --release -p city_view -- --scenario scenarios/start/tag_vor_der_raeumung.ron  # So 10:00, gekündigt, Mo 08:00 Räumung
```

`--day`, `--at` und `--tick` verschieben den Einzug, `--record` zeichnet ab dem Einzug auf.

| Taste | Wirkung |
| --- | --- |
| 1 / 2 / 3 / 4 / 5 | Zeitfaktor 1× / 5× / 20× / 120× / Max (als `SetTimeScale`-Intent) |
| Leertaste | Pause und weiter (kein Intent) |
| L | Beschriftungen ein- und ausblenden (Bewohner und Möbel), auch Feld und Linie zum Bewohner im Blick (vorläufig, siehe unten) |
| F | dem Bewohner unter dem Mauszeiger folgen; noch einmal oder neben allen: aufhören |
| T | Tageslicht oder Arbeitslicht, in beiden Ansichten (siehe „Tageslicht“) |
| H / F7 | Liste der Tasten / Werte für die Fehlersuche ein- und ausblenden |
| F1–F6, W A S D Q E | wie oben; beenden auch die Folgekamera |

Beschriftungen sind auch durch Fenster zu lesen, durch Wände nicht (Issue #126).

Weitere Optionen: `--content ORDNER`, `--scenario DATEI` (sonst Mini-Viertel
mit Seed 1), `--day N` und `--at HH:MM[:SS]` oder `--tick N` (Startzeit),
`--scale 1|5|20|120|max`, `--cam folge:NAME[@dx,dy,dz]` (NAME ist ein
Vorname, `Vorname_Nachname` oder eine `AgentId`; bei gleichen Vornamen gilt
die kleinste `AgentId`, die Beschriftung zeigt dann „Peter S.“). Damit bleibt der
Schnitt bei `--floor` und den Bild-Tasten; in der Aufnahmeserie folgt er mit
`auto` dem Agenten.

**Folgen mit `F`:** Mauszeiger auf einen Bewohner, dann `F`. Die Kamera folgt ihm
schräg von oben, und der Schnitt geht mit seinem Stockwerk; Bild↑/↓ wirken
solange nicht. `F`, W A S D Q E und F1–F6 beenden es. Beim Folgen zählt der
Mauszeiger nur bis 2 s nach seiner letzten Bewegung: Wer ihn auf einen anderen
bewegt und gleich `F` drückt, folgt dem; danach gilt wieder der Verfolgte, und
`F` beendet das Folgen, wer auch immer unter dem ruhenden Zeiger vorbeizieht.
Fährt der Verfolgte mit der Tram oder arbeitet auswärts, bleibt die Kamera
stehen, bis er zurück ist. Bei 1× geht er echte Wege (LOD 0), denn der Fokus
liegt auf ihm; Zeigen allein ändert daran nichts. `F` senkte früher den Schnitt,
das macht jetzt `V`. Vorläufig, Fragen an Peter: `V` als Ersatz, die 2 s und ob
das Zeigen am Touchpad gut genug geht.

**Anzeige:** Jede Ecke hat ihre Aufgabe, damit nichts übereinanderliegt.

| Platz | Inhalt |
| --- | --- |
| oben links | Wochentag und Uhrzeit, darunter der Zeitfaktor, im Beobachter der Schnitt, mit Spieler sein Stand (siehe „Handeln“) |
| oben Mitte | Kompass, darunter zu Fuß der Hinweis bei Pause und Zeitraffer und mit Spieler sechs Sekunden lang, warum der Zeitraffer endete, und neue Post |
| oben rechts | Werte für die Fehlersuche, mit `F7` auf und zu, anfangs zu; mit Spieler das Postfach (`P`) oder der Kasten zum Warten und Schlafen, solange einer offen ist statt der Werte |
| unten links | die wichtigsten Tasten; `H` öffnet und schließt die Liste (ohne die Prüftasten `N`, `G` und `X`) |
| unten rechts | Bewohner im Blick (siehe unten) |

**Werte (`F7`):** Bildrate der letzten zehn Sekunden als Mittel und 1-%-Tief (Mittel
der langsamsten 1 % aller Bilder, wie bei `--messen`), zweimal je Sekunde neu;
sichtbare Bewohner, unterwegs, in der Außenwelt; „LOD 0: n“ für Bewohner auf echten
Wegen; Tick. Echte Wege gehen sie bei 1× dort, wo der Beobachter hinsieht oder wen er
verfolgt, und um den Spieler (Notiz 0040). Max rechnet je Frame höchstens 8 ms; nach
einem Hänger werden mehr Ticks als 4 s Echtzeit beim gewählten Zeitfaktor je Frame
verworfen.

**Festhänger** sind Bewohner in LOD 0, die durch eine Wand gingen, versetzt wurden
oder viel zu spät ankamen (Notiz 0042), gezählt seit dem Programmstart. Sobald es
welche gibt, steht ihre Zahl auch bei geschlossenem Feld unter der Uhr:
„Festhänger 2 (F7)“, mit Spieler nur im Feld. Das Feld nennt dazu den letzten: „zuletzt Mira Yılmaz in Bäckerei
EG, Mo 07:12“.

Aufnahmen ohne Spieler zeigen das Wertefeld immer, aber ohne Bildrate und Festhänger;
mit Spieler fehlt es. Tasten zeigt keine Aufnahme.

**Kompass:** Er zeigt in beiden Ansichten und in Aufnahmen, wohin die Kamera blickt,
als Streifen mit den acht Himmelsrichtungen und darunter in Worten, etwa „NO 43°“.
Norden ist −Z: Von der Hauptstraße aus liegen die Häuser A bis C im Norden,
Bäckerei und Kiosk im Süden.

**Bewohner im Blick:** Wer unter dem Mauszeiger steht oder in First-Person im
Fadenkreuz, den beschreibt ein Feld unten rechts; sonst gilt es dem Verfolgten.

```text
Peter Schwarz · Bäcker · LOD 0
Backen (oven.bake) · unterwegs bis 04:57:14
nächster Ort Treppenhaus 1. OG · Ziel Backstube EG
```

Mit Spieler fehlen LOD und ID, solange die Werte (`F7`) zu sind, und unter der offenen Tasche fehlt das
Feld. In Klammern steht die ID des Tasks. „höchstens bis“ heißt: So lange wartet er,
dann gibt er auf. Es zählen nur Bewohner, die zu sehen sind; Wände, Decken und
Türen verdecken, Möbel nicht. Aus der Ferne reicht knapp daneben; dann gilt, wer
im Bild am nächsten am Zeiger ist. `L` schaltet Feld und Linie mit den Namen ab
(vorläufig, Frage an Peter: oder nur die Namen?). In Aufnahmen fehlen beide, außer
mit `--info`: Dann gelten sie dem Bewohner hinter `folge:` oder bei `fp:` dem in
der Bildmitte. In der Messung zählt der Mauszeiger nicht, das Fadenkreuz schon.

Dazu liegt im Beobachter sein Weg als Linie im Viertel, auch durch Wände und Böden zu sehen:
kräftig bis zum Ende der laufenden Kante (in LOD 0 der echte Weg um die Möbel),
blass die Kanten danach. Der blasse Teil ist nur ungefähr, denn die Simulation
plant erst, wenn eine Kante beginnt. Vor der Tram und der Außenwelt endet die
Linie. Vorläufig, Frage an Peter: Platz und Wortlaut des Felds, Farbe der Linie.

**Aufnahmeserie** (Simulation steht zwischen den Bildern, jede Zeile setzt
Zeit, Kamera und Schnitt):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --shots crates/city_view/shots/m3.txt --out bilder/
```

Format je Zeile: `Tag HH:MM[:SS] Kamera Stockwerk Datei.png`, `#` beginnt
einen Kommentar. Kamera ist ein Kamerapunkt, `x,y,z,yaw,pitch`,
`folge:NAME[@dx,dy,dz]` oder `fp:x,y,z,yaw,pitch` (Blick eines Spielers,
siehe unten); Stockwerk ist `alle`, eine Zahl oder `auto` (nur
mit `folge:`). Die Serie „Bäcker-Morgen“ (`shots/m3.txt`, 15 Bilder) dauert
unter Lavapipe etwa 22 s. Exit-Code 3, wenn ein Bild fehlt oder fast nur
Himmel zeigt oder der Bewohner hinter `folge:` zur Aufnahme unsichtbar ist
(Außenwelt, Tram), Exit-Code 2 bei Fehlern in der Datei. Die Uhr steht
während der Aufnahme: Vor jedem Bild rechnet die Simulation bis zur Zeit
der Zeile, die Wanduhr spielt keine Rolle. Die Uhr zeigt dann die Zeit
mit Sekunden. `--day`, `--at`, `--tick` und `--scale` gelten mit `--shots`
nicht und werden abgelehnt.

Die Zeile `lod0 NAME` hebt einen Bewohner für die ganze Serie in LOD 0
(Issue #119): Er geht echte Wege, steht, sitzt oder liegt an den Slots. Das
braucht das Feature `lod0-hook`, sonst endet die Serie mit Exit-Code 2. Ging
ein Körper eine Ersatzstrecke oder wurde er umgesetzt, endet sie mit
Exit-Code 3.

Die Zeile `licht fest` zeigt die ganze Serie im Arbeitslicht, `licht tag` oder keine
Zeile im Licht der Uhr. Die Option `--licht` geht vor.

**Serie mit Spieler** (Notiz 0050): Nach der Zeile `spieler` wohnt er im Viertel wie im
Spiel. `fp:`-Bilder zeigen dann Fadenkreuz, Angebot und was er gerade tut. Dazwischen
kann er handeln:

```text
spieler
wahl 1 07:02 19,0,-7.1,-160,-24 a_flat_2_fridge pantry.take
1 07:02:30 fp:18.5,0,-7,-166,-35 alle angebot.png
wahl 1 07:03 18.5,0,-7,-166,-35 a_flat_2_stove stove.cook
abbruch 1 07:10
postfach 1 07:10:30 auf
melden 1 07:10:40 a_flat_2_radiator
1 07:11 fp:18.5,0,-7,-166,-35 alle danach.png
postfach 1 07:12 zu
1 07:13 fp:18.5,0,-7,-166,-35 alle zu.png
ruhe 1 07:14
1 07:14:10 fp:18.5,0,-7,-166,-35 alle kasten.png
warten 1 07:15 1 07:45
1 07:45:30 fp:18.5,0,-7,-166,-35 alle grund.png
```

`wahl` nennt Tag, Uhrzeit, Fußpunkt mit Blick, Objekt und Interaktion, `abbruch` nur Tag
und Uhrzeit. `melden` meldet einen Mangel seiner Wohnung (im Beispiel muss der Heizkörper
also kaputt sein), `postfach` öffnet das Postfach oder schließt es und markiert dabei
alles als gelesen. `ruhe` öffnet den Kasten zum Warten oder, mit einem Bett im Bild, zum
Schlafen; er steht bis zur nächsten Handlung. `warten` beginnt den Zeitraffer bis zum
genannten Ziel oder mit `offen` ohne eines, im Schlaf stellt es den Wecker. Warum er
endete, steht in Bildern bis anderthalb Minuten Spielzeit danach und im Log. Für beide
muss das Postfach zu sein. `rueckblick Tag Uhrzeit auf|zu` öffnet und schließt den
Tagesrückblick; von selbst kommt er in Bildern nicht. Lehnt die Simulation eine Wahl oder Meldung ab oder antwortet
sie nicht, endet die Serie mit Exit-Code 3, der Zeile und dem Grund. Handlungen und
`fp:`-Bilder brauchen mindestens eine Sekunde Abstand, und nach der letzten Handlung muss
noch ein Bild kommen. `lod0` geht nicht zusammen mit `spieler`. Die Antwort auf `melden`
steht in Bildern bis eine Minute Spielzeit danach, die Einblendung bei neuer Post bis
anderthalb Minuten, so lange wie bei 1×. Andere Meldungen („Fertig: …“) erscheinen nicht.
Bilder ohne `fp:` zeigen den Beobachter ohne Fadenkreuz und Postfach, Kasse und
Bedürfnisse stehen weiter unter der Uhr. Wie im Spiel sind Bewohner nah am Spieler in LOD
0; solche Bilder nur mit Toleranz vergleichen. Der Morgen des Spielers in neun Bildern:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --shots crates/city_view/shots/spieler.txt --dichte 2 --out bilder/
```

Ein Vormittag im Autopilot in sechs Bildern. `folge:Spieler` folgt ihm (nur im
Autopilot, von Hand ist er nicht zu sehen), bei `fp:` zählt nur
der Blick, der Ort ist der seines Körpers:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario scenarios/autopilot_8_tage.ron \
  --shots crates/city_view/shots/autopilot.txt --dichte 2 --out bilder/
```

Bedürfnisse, Postfach, Mangel, Miete und Mahnung in zehn Bildern (`shots/anzeige.txt`, neun
Spieltage, mit eigenem Szenario; in Lavapipe rund sieben Minuten):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario crates/city_view/shots/anzeige.ron \
  --shots crates/city_view/shots/anzeige.txt --dichte 2 --out bilder/
```

Kassieren in vier Bildern (`shots/kasse.txt`, rechnet fünf Spieltage vor). Die Zeile `kasse Tag Uhrzeit
TASTEN` tippt beim Kunden, der gerade bezahlt: `e` Eingabe, `<` `>` Sorte, `+` `-` Stück:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario scenarios/start/kasse_uebernehmen.ron \
  --shots crates/city_view/shots/kasse.txt --dichte 2 --out bilder/
```

Schwarzes Brett, Palette, Kiste in der Hand und Regal in sieben Bildern (`shots/jobs.txt`):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario scenarios/start/kistenjob.ron \
  --shots crates/city_view/shots/jobs.txt --dichte 2 --out bilder/
```

Haus gekauft, Wohnung inseriert, Bewerber verglichen und einem zugesagt, in sieben Bildern
(`shots/vermietung.txt`, mit eigenem Szenario):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario crates/city_view/shots/vermietung.ron \
  --shots crates/city_view/shots/vermietung.txt --size 1280x720 --out bilder/
```

Warten, Schlafen mit Wecker und das Ende mit Grund in sechs Bildern (`shots/zeitraffer.txt`, neun
Spieltage, mit eigenem Szenario; in Lavapipe rund sechs Minuten):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario crates/city_view/shots/zeitraffer.ron \
  --shots crates/city_view/shots/zeitraffer.txt --dichte 2 --out bilder/
```

Der Rückblick nach einem Tag mit Miete und nach einem ruhigen in zwei Bildern
(`shots/rueckblick.txt`, mit eigenem Szenario):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --scenario crates/city_view/shots/rueckblick.ron \
  --shots crates/city_view/shots/rueckblick.txt --dichte 2 --out bilder/
```

Das Menü mit Beispielen (`shots/menue.txt`):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --shots crates/city_view/shots/menue.txt --dichte 2 --out bilder/
```

„Bäcker-Morgen“ in LOD 0 (`shots/m3-lod0.txt`, 20 Bilder):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view --features lod0-hook -- --headless --shots crates/city_view/shots/m3-lod0.txt --out bilder/
```

**Lavapipe** (Container, 2026-12-21; Debug-Build, Abhängigkeiten mit
`opt-level 3`, 1280 × 720, MSAA 4, Schatten an): etwa 90 ms je Frame in der
Übersicht, 110 ms nah an der Bäckerei. Für echte GPUs sagt das nichts; die misst
`--messen` (siehe unten).

## `city_view`: First-Person (ab 3.7)

`Tab` wechselt zwischen Beobachter und Spieler. Das Spiel beginnt zu Fuß in der
Bruchbude, mit `--fp` ohne das Startmenü davor. In Läufen ohne Spieler führen `Tab` und
`--fp` in das Treppenhaus von Haus A vor deren Tür; dort ist dann nichts gesperrt.
Den eigenen Körper sieht man nie, im Beobachter nur im Autopilot (vorläufig, Frage an Peter).
Regeln und Kennwerte stehen in Notiz 0041.

```bash
cargo run --release -p city_view -- --fp                    # Mo 07:00, 1×
cargo run --release -p city_view -- --day 2 --at 07:30      # Bäckerei offen, Kiosk zu
```

| Taste | Beobachter | First-Person |
| --- | --- | --- |
| Tab | zum Spieler (dort, wo er zuletzt stand; der Takt geht auf 1×) | zurück zur alten Kamera mit Schnitt, Decken, Möbeln und Folgeziel; der Takt bleibt |
| Maus | mit rechter Taste umsehen | umsehen; bei freier Maus mit rechter Taste |
| Pfeiltasten | umsehen | umsehen, auch im Gehen und bei freier Maus; der Zeitraffer läuft weiter |
| W A S D | waagerecht über das Viertel | gehen (1,875 m/s, mit `--x1` nach Stufe); schneller als 1× geht ein neuer Druck auf 1× zurück |
| Umschalt | schneller fliegen | rennen (doppelt so schnell) |
| Esc / Linksklick | Menü, nur im Spiel mit Menü / – | schließt erst Kasten, Postfach, Vermietung (davor ihre Frage) oder Tasche, dann öffnet es das Menü; ohne Menü gibt es die Maus frei / Maus wieder fangen. Ohne Fokus ist sie immer frei |
| E, Q, F | fliegen; `F` folgt dem Bewohner unter der Maus | nur im Spiel: gewählte Interaktion beginnen, Tür oder Lichtschalter bedienen, nächste Zeile wählen, abbrechen; `F` legt auch unbezahlte Ware zurück |
| O | nur im Spiel: Autopilot an und aus | wie im Beobachter; aus schalten ihn auch ein neuer Druck auf W A S D und `F` (bricht ab); beides geht auf 1× |
| R | Stockwerk, wie oben | nur im Spiel: Kasten „Warten“ auf und zu (siehe „Zeitraffer“) |
| 1–5 | wie oben | ohne Spieler wie im Beobachter; im Spiel 1× bis 20×, `4` nur im Schlaf, `5` ohne Wirkung (siehe „Zeitraffer“) |
| Leertaste, L, T, N, G, H, F7 | wie oben | wie im Beobachter; bei Zeitraffer und Pause steht der Spieler, umsehen geht |
| P | – | nur im Spiel: Postfach auf und zu; offen wählen Pfeil hoch und runter, Eingabe meldet den gewählten Mangel, `B` zeigt den letzten Rückblick, `U` schaltet ihn beim Aufwachen aus und an |
| M | Möbel | nur im Spiel: Vermietung im eigenen Haus auf und zu; offen wählen Pfeil hoch und runter, Eingabe inseriert oder sagt zu, `Entf` sagt ab, `J` bestätigt (Notiz 0098) |
| Eingabe, Pfeile, K | – | nur an der eigenen Kasse, solange jemand bezahlt (siehe „Kassieren“) |
| F8, F9, F10 | nur im Spiel mit Menü: speichern, Spielstände, Menü (siehe „Spielstände“) | wie im Beobachter |
| X (nur mit `--x1`) | nächste Stufe für 1× | wie im Beobachter |
| Mausrad, F1–F6, Bild↑/↓ (V, ohne Spieler auch R), C | wie oben | ohne Wirkung: Stockwerke, Decken und Möbel sind immer da, wie ihre Kollider |

**Wechsel des Zeitfaktors:** Wer etwas tut, bleibt bei jedem Zeitfaktor an seinem
Platz. Wer im Zeitraffer ankommt oder losgeht, gleitet kurz zwischen Platz und
Weg; bei 120× springt er.

**Am Laptop ohne Maus:** Viele Systeme sperren das Touchpad, solange man tippt.
Dann mit W A S D gehen und mit den Pfeiltasten umsehen; beides geht zugleich, zu
Fuß und im Flug. In der Folgekamera wirkt Umsehen nicht, weder mit den Pfeilen
noch mit der rechten Maustaste; erst W A S D Q E lösen die Kamera.

`--fp` gilt nicht mit `--beobachter`, `--headless`, `--screenshot`, `--shots`, `--cam`,
`--floor` und einem anderen `--scale` als 1. Für Bilder aus Augenhöhe gibt es
in Serien die Kamera `fp:x,y,z,yaw,pitch` mit dem **Fußpunkt** des Spielers:

```text
2 07:05 fp:11.3,0,-8.5,-90,0 alle start.png
```

**Fadenkreuz:** Der Punkt in der Bildmitte wird heller, wenn er ein Möbel, eine
Tür oder einen Lichtschalter trifft (bis 2 m). Durch Wände und Türblätter geht der Blick nicht,
auch nicht durch Fenster: Der Kollider ist dort eine volle Wand. Beschriftungen
dahinter sind trotzdem zu lesen. Am Möbel steht unter dem Punkt sein Name, an einer
gesperrten Tür „Abgeschlossen“, am geschlossenen Laden „Öffnet 08:00“, an anderen und am Schalter, was `E` tut. Ladentüren und
Läufe ohne Spieler zeigen dort nichts. In Pause und Zeitraffer geht das weiter, im Beobachter gibt es keinen
Punkt.

**Handeln** (nur im Spiel): Unter dem Namen steht, was mit dem Möbel geht, mit Preis,
Spieldauer und, wenn es gerade nicht geht, dem Grund. `Q` wählt die Zeile mit dem `>`, `E`
beginnt sie, `F` bricht ab.

- Während einer Interaktion steht der Spieler, umsehen geht. Unter dem Fadenkreuz stehen
  Restzeit und Balken. Wählen und Abbrechen gehen bei jedem Tempo; in der Pause geht nur die Auswahl.
- An der Kasse stellt er sich an. Der Takt geht dafür einmal auf 1×, denn der Platz
  verfällt nach 30 s, in denen er weder geht noch sich umsieht. Gehen ist im Laden erlaubt; wer
  ihn verlässt, verliert Platz und unbezahlte Ware.
- Oben links stehen Kontostand, was er trägt, fünf Bedürfnisse als Balken (voll heißt gut) und
  Status-Effekte mit Restdauer. Knappes ist gelb, Kritisches rot mit „!“ davor. Kästen
  verdecken Schilder ganz, statt sie durchschimmern zu lassen.
- Was nur Personal darf, steht nicht da.

**Kassieren** (nur mit der Vorlage `kasse_uebernehmen`, Notiz 0061): Der Spieler steht hinter der
Theke, `E` übernimmt die Kasse, `F` gibt sie wieder ab. Mit `R` oder `3` wartest du auf Kundschaft;
der Zeitraffer hält, sobald jemand bezahlt.

- Eingabe scannt, nennt dann den Betrag und gibt zuletzt das Wechselgeld heraus. Dafür wählen
  Pfeil links und rechts die Münze oder den Schein, hoch legt ein Stück dazu, runter nimmt es weg.
- `K` gibt den Kunden ab, auch mittendrin. `F` lässt ihn stehen und verlässt die Kasse.
- Du hast beliebig viel Zeit, und wer ansteht, wartet (Notiz 0066). Wie viel zurückgeht, steht da. Bist du
  sehr schnell fertig, läuft der Rest mit 20× nach.
- Falsches Wechselgeld senkt nur die Qualität. Sie bewirkt noch nichts.

**Stelle in der Bäckerei** (Notiz 0063): `E` an der Theke bewirbt dich, solange geöffnet ist. Ab dem
nächsten Arbeitstag hast du Montag bis Freitag von 07:00 bis 13:00 Schicht und darfst ab 06:00 hinein.

- Bezahlt wird die Zeit im Betrieb, 53 € für die ganze Schicht, montags um 08:00.
- `E` an der Theke übernimmt die Kasse wie oben beschrieben. Mit der Schicht endet auch der Dienst.
- Fehlst du mehr als die Hälfte, gibt es eine Verwarnung, mit der dritten ist die Stelle weg.
- Kündigen steht auch an der Theke, `Q` wählt es. Im Autopilot gehst du von selbst zur Schicht.

**Gelegenheitsjobs** (Notiz 0064): Am Schwarzen Brett im Gemeindezentrum hängen jeden Tag bis 20:00
höchstens zwei Jobs für je 20 €. `Q` wählt einen, `E` nimmt ihn an; `P` zeigt danach Ort und Frist.

- Kisten: `E` auf eine Kiste vor dem Kiosk nimmt sie sofort, `E` am Regal im Lager stellt sie ab. Geld gibt
  es für die letzte. `F` stellt eine Kiste zurück. Sonntags gibt es keine.
- Reparatur: `E` am kaputten Möbel in der genannten Wohnung. Werkzeug hast du dabei.
- Zurückgeben geht am Brett und kostet nichts. Im Autopilot machst du die Jobs von selbst.
- Vertretung (Notiz 0094): Fehlt in einem Laden das ganze Personal, hängt auch dessen Schicht aus, bis
  eine Stunde vorher. Geld gibt es am Ende für die Zeit im Laden. Fehlst du 30 Minuten am Stück, macht
  sie jemand anderes. Im Autopilot nimmst du keine an.

**Autopilot** (nur im Spiel, Notiz 0058): `O` schaltet ihn um. Der Spieler lebt dann wie ein
Bewohner ohne Arbeit. Zu Fuß gelten die Tempi des Zeitraffers: bis 20×, im Schlaf 120×. Der hält
dann nur bei dringender Post, einem Defekt, am Ziel und vor der Schicht an, nicht
bei einem Bedürfnis oder am Ende einer Tätigkeit. In der Pause schaltet nichts um.

- Unter der Uhr steht „Autopilot · Schlafen“ oder was er sonst tut. Zu Fuß folgt die Kamera
  ihm, umsehen bleibt frei. Wählen geht nicht. `Tab` schaltet nichts um; im Beobachter steht er
  mit dem Schild „Du“ da wie jeder Bewohner, und W A S D fliegt nur die Kamera.
- Beim Ausschalten steht der Spieler dort, wo sein Körper war. Eine angefangene Interaktion
  läuft weiter, bis sie endet oder er `F` drückt. Steckt er dann in einem Möbel, etwa im Bett,
  tritt er von selbst heraus.
- Trägt er dann noch ein Getränk, trinkt er es am Kühlschrank seiner Wohnung aus („Getränk
  austrinken“). Ohne Getränk steht das nicht im Angebot.
- Mit einem Szenario beginnt er im Autopilot, wenn dort `player: Some((autopilot: true))` steht:
  `cargo run --release -p city_view -- --scenario scenarios/autopilot_8_tage.ron`.

**Zeitraffer** (nur im Spiel, zu Fuß, Notiz 0059): `R` öffnet den Kasten „Warten“, `E` am Bett
den Kasten „Schlafen“ mit Wecker.

- Pfeil hoch und runter stellen das Ziel um eine halbe Stunde. Eingabe beginnt, Warten mit 20×,
  Schlafen mit 120×; am Bett auch ein zweites `E`. `R` schließt den Kasten, Postfach und Kasten schließen
  einander.
- `2` und `3` warten mit 5× und 20×: bis zum Ziel des offenen Kastens, sonst, bis etwas geschieht. Läuft er
  schon, wechseln sie nur das Tempo. `4` gibt es nur im Schlaf und am Kasten „Schlafen“.
- Er endet am Ziel oder wenn dich etwas betrifft: Mahnung, Kündigung, Räumung, ein Defekt in der Wohnung, ein
  Bedürfnis wird rot, eine Tätigkeit ist fertig, später auch vor der Schicht. Was beim Beginn schon rot war,
  zählt nicht. Warum er endete, steht sechs Sekunden unter dem Kompass, nach einer Tätigkeit nur
  „Fertig: …“ in der Bildmitte.
- `1` und ein neuer Druck auf W A S D gehen auf 1× und beenden ihn, `Tab` beendet ihn ohne das Tempo zu ändern. Wer
  schläft, bleibt dabei liegen: `R` öffnet „Weiterschlafen“, `F` steht auf. Umsehen beendet nichts.
- Nach einem Halt schlägt `R` das Ziel oder den Wecker von vorher wieder vor.
- In der Pause beginnt nichts.

**Postfach** (nur im Spiel, zu Fuß): `P` öffnet es rechts. Es zeigt die nächste Miete und
den Rückstand, was in der Wohnung kaputt ist, die Nachrichten, die neueste zuerst, und
Einzelheiten zum gewählten Eintrag.

- Es öffnet auf dem, was am meisten drängt, etwa der Kündigung oder einem ungemeldeten Mangel (Notiz 0057).
- Pfeil hoch und runter wählen; der Blick folgt solange nur links und rechts. Gehen und
  Handeln bleiben möglich. Eingabe meldet den Mangel mit dem `>`.
- `P` oder `Tab` schließt. Dann gelten alle Nachrichten als gelesen; bis dahin steht vor
  neuen ein „•“ und oben links „1 neue Nachricht · P“.
- In der Pause lässt sich lesen, aber weder melden noch zahlen: „Pause – erst mit der Leertaste weiter“.
  Im Zeitraffer geht beides. Derselbe Hinweis kommt in der Pause auch bei `E`, `F`, `I`, `O` und `V`.
- Kommt Post, während das Postfach zu ist, steht sie kurz unter dem Kompass, bei mehreren
  das Dringendste zuerst. Zur Räumung steht nur die Meldung in der Bildmitte.
- Die Miete lässt dir den Grundbedarf: Bleibt sie trotz Geld in der Kasse offen, nennt die
  Nachricht den Betrag.
- Nach der Räumung bleibt es lesbar, zu melden gibt es dann nichts mehr.

**Rückblick** (nur im Spiel, zu Fuß, Notizen 0062 und 0066): Wer nach zusammen mindestens vier
Spielstunden Schlaf zwischen 04:00 und 20:00 aufwacht, sieht einmal am Tag eine Seite mit
Kontostand, Einnahmen und Ausgaben seit dem letzten Rückblick, den Nachrichten aus dieser Zeit und
der nächsten Miete. Wer nachts aufwacht und wach bleibt, sieht sie um 04:00.

- Die Zeit steht. Nach 0,6 Sekunden schließt jede neu gedrückte Taste oder ein Klick und tut sonst
  nichts; Umschalt, Alt, Super und Druck schließen nicht, auch nicht Alt+Tab. Einblendungen warten so lange.
- Im Postfach (`P`) zeigt `B` den letzten noch einmal, `U` schaltet aus und an, ob er von selbst
  kommt. `--ohne-rueckblick` beginnt mit ausgeschaltetem.
- Im Autopilot und im Beobachter kommt er nicht von selbst. Nach einer Räumung kommt ein letzter,
  zu Fuß auch aus dem Autopilot (vorläufig, Frage an Peter).
- Der Kontostand gilt um die genannte Uhrzeit. Beim Nachlesen steht am Ausblick, von wann er ist.

```bash
# Kurz vor Zahltag und Miete einziehen, gleich ins Bett (E, E), nach vier Stunden F oder ausschlafen:
cargo run --release -p city_view -- --scenario scenarios/start/zahltag.ron
```

**Türen** öffnet und schließt der Spieler mit `E`, bis 2 m davor (Notiz 0068). Sie bleiben,
wie er sie lässt; geht ein Bewohner hindurch, schließt der sie. Vor Bewohnern, im Autopilot
und an den Ladentüren zur Straße gehen sie von selbst auf, 0,9 m vor der Tür, und zwei
Sekunden nach dem Letzten zu. Ohne Spieler gilt das in First-Person für alle Türen. In
Bildern mit `fp:…` steht die Tür vor dem Spieler deshalb schon offen.
Durch die Glastüren der Läden und Häuser sieht man hindurch, Fadenkreuz und Beschriftungen
halten sie trotzdem auf (vorläufig, Notiz 0055).

**Sperren** (Notiz 0043) gelten mit Spieler immer; `--locks` und die Taste `K` gibt es
dafür nicht mehr. Er kommt nur hinein, wo er als Mieter der Bruchbude hinein darf. Fremde
Wohnungen und Räume für Personal sind zu, Läden nach Öffnungszeit; an der Tür steht
„Abgeschlossen“ oder an einem Laden, wann er öffnet, auch wenn ihr Blatt noch offen ist, weil gerade jemand hindurchging.
Hinaus geht es immer. Wer beim Ladenschluss in der Tür steht, kommt noch vor und
zurück, sie schließt erst hinter ihm. Bewohner gehen weiter überall durch, wo sie
dürfen. Sperren stehen nicht in der Aufnahme und stören das Nachspielen nicht. Ohne
Spieler ist keine Tür verschlossen, auch die Bäckerei nachts nicht.

Kann das Fenstersystem den Zeiger nicht festhalten, steht eine Warnung im Log.
Ein Klick ins Fenster versucht es erneut; bis dahin dreht sich die Ansicht mit
gedrückter rechter Maustaste. Unter X11 kann das beim Start vorkommen,
solange das Fenster noch nicht zu sehen ist.

## `city_view`: Spielstände (ab 4.10)

`city_view` ohne Angaben zum Beginn startet mit einem Menü und hat Spielstände (Notiz 0074). Alles geht
mit Pfeilen, Eingabe und `Esc`.

| Taste im Spiel | Wirkung |
| --- | --- |
| F8 | speichert sofort, ein Platz je Spiel |
| F9 | Liste der Spielstände, Eingabe lädt |
| F10, Esc | Menü: speichern, laden, neues Spiel, beenden mit und ohne Speichern |

Dazu kommt je Spieltag kurz nach 04:00 ein Autosave auf drei Plätzen, bei jedem Tempo, und beim
Schließen des Fensters ein Stand auf einem eigenen Platz. Die Stände liegen
je Spiel in einem Ordner, unter Linux in `~/.local/share/kaltmiete/spielstaende` (oder unter
`$XDG_DATA_HOME`), unter Windows in `%APPDATA%\Kaltmiete\spielstaende`; `--spielstaende DIR` nimmt einen
anderen:

```bash
cargo run --release -p city_view -- --spielstaende /tmp/kaltmiete   # zum Ausprobieren
```

Neben jedem Stand liegt ein Protokoll der Eingaben ab ihm (`autosave_1.jsonl` zu `autosave_1.kalt`), bis
zum nächsten Stand. Nach dem Laden und im neuen Spiel beginnt es an `sitzung.kalt`; dieser Stand steht
nicht in der Liste. Nach einem Fehler oder Absturz ist das zuletzt geänderte Protokoll das richtige. Es
muss vor dem nächsten Spielen gesichert werden, sonst überschreibt es der nächste Stand:

```bash
cd /tmp/kaltmiete/anna-1 && ls -t *.jsonl | head -1     # das letzte Protokoll
cargo run --release -p city_headless -- --replay /tmp/kaltmiete/anna-1/sitzung.jsonl
cargo run --release -p city_headless -- --replay /tmp/kaltmiete/anna-1/sitzung.jsonl --package fehler_1
```

Lässt sich ein Protokoll nicht schreiben, läuft das Spiel weiter, und unten steht „Mitschreiben
fehlgeschlagen“; der nächste Stand beginnt ein neues.

Im Log steht zu jedem Stand, wie lange er im Bild und beim Schreiben brauchte. Mit `--day`, `--scenario`,
`--beobachter`, `--record` und in Messungen und Aufnahmen gibt es weder Menü noch Stände.

## `city_view`: Fahrt aufzeichnen und nachspielen (ab 3.7)

`--record DATEI` schreibt alle Eingaben und regelmäßig einen Hash der Simulation
auf. Den Befehl zum Nachspielen druckt das Spiel beim Beenden:

```bash
cargo run --release -p city_view -- --day 2 --at 04:40 --record replays/gate.jsonl
cargo run --release -p city_headless -- --replay 'replays/gate.jsonl'
```

- Exit-Code 0 beim Nachspielen heißt: alle Hashes gleich. Das gilt nur mit
  demselben Stand des Repositorys und unverändertem `content/`; am besten
  `git rev-parse --short HEAD` mit notieren.
- Fenster schließen oder Strg+C beenden die Aufnahme vollständig (Strg+C mit
  Exit-Code 1). Nach `kill` oder einem Absturz reicht die Datei bis zum letzten
  regelmäßigen Hash, bei 1× fehlen höchstens 40 s (mit `--x1 20` 60 s).
- Eine vorhandene Datei bleibt unberührt, der Start endet dann mit Exit-Code 2.
  Kommt das Fenster gar nicht erst auf, bleibt eine kurze Datei liegen: löschen
  oder einen anderen Namen nehmen.
- `--record` gilt nicht mit `--headless`, `--screenshot` und `--shots` und nicht
  für Szenarien mit Kopien des Viertels.
- Der Ordner `replays/` steht in `.gitignore`.

## `city_view`: Tempo vergleichen (`--x1`)

Peter hat am 2026-12-23 vorerst 1:15 gewählt (Notiz 0038), das gilt auch ohne
`--x1`. Der Vergleich bleibt, bis die Figuren Animationen haben. `--x1 20`, `24`
oder `30` stellt 1:10, 1:12 oder 1:15 ein, die Taste `X` schaltet unterwegs zur
nächsten Stufe. Bewohner und Spieler gehen dann 1,25, 1,5 oder 1,875 m/s. Unter
der Uhr steht die Stufe: „1× = 1:10, 1,25 m/s“. Ohne `--x1` tut `X` nichts.
In der Pause und bei 5× bis Max wirkt `X` auch, aber erst, wenn 1× wieder läuft.
Bei 5× bis Max nennt nur das Log die neue Stufe, die Anzeige nicht.
`--x1` gilt nicht mit `--headless`, `--screenshot` und `--shots`, wohl aber mit
`--record`.

**Szene:** Dienstag ab 07:33, Seed 1. In Spielzeit läuft sie in allen drei
Stufen gleich ab. „Links“ und „rechts“ gelten mit Blick aus der Haustür von
Haus A.

| Uhr | Was passiert |
| --- | --- |
| 07:33:00 | Start im Treppenhaus. Wer sofort losgeht, ist um 07:34:20 an der Haustür und um 07:35:55 auf dem Gehweg gegenüber |
| 07:34–07:37 | Ingrid kommt auf dem Gehweg gegenüber von links und geht zur Bäckerei. Piotr geht vom Haus aus vorweg über die Straße, dann ihr entgegen nach links |
| 07:36–07:38:30 | Monika geht denselben Weg wie Ingrid, um 07:37 ist sie 6 m links von der Haustür: **neben ihr hergehen** |
| 07:39–07:40 | Ingrid bezahlt |
| 07:40–07:40:50 | Monika bezahlt |
| 07:41:40–07:49 | Anna kommt aus Haus A und geht auf dem Gehweg gegenüber nach links zur Haltestelle |

**1. Dreimal dieselbe Szene,** bis Monika bezahlt hat (31, 39 und 47 s):

```bash
cargo build --release -p city_view
cargo run --release -p city_view -- --beobachter --scale 1 --day 2 --at 07:33 --x1 30   # zuerst das Bekannte
cargo run --release -p city_view -- --beobachter --scale 1 --day 2 --at 07:33 --x1 24
cargo run --release -p city_view -- --beobachter --scale 1 --day 2 --at 07:33 --x1 20
```

Gleich `Tab` drücken: Ohne Spieler steht man im Treppenhaus, und keine Tür ist
gesperrt. Mit Spieler begänne man in der Wohnung und käme später an.

Weg: von der Wohnungstür wegdrehen, durch den Flur zur Haustür (die Treppe
bleibt links) und geradeaus über die Straße. Auf dem Gehweg links Monika
entgegen, mit ihr nach rechts und durch die **rechte** Bäckereitür bis vor die
Theke. Die linke Tür führt in die Backstube.

**2. Direkt umschalten:** Im letzten Fenster um 07:42 hinausgehen, neben Anna zur
Haltestelle (rund 45 m) und alle paar Sekunden `X` drücken. Einmal rennen, einmal
eine Treppe gehen.

**3. Von außen:** `Tab`, `F4` (Kamera Bäckerei), wieder `X`.

Worauf achten:

- **Mein Tempo:** zäh, natürlich oder gehetzt?
- **Die anderen:** Schlendern, gehen oder hasten sie? Ihr Tempo schwankt je
  Wegstück, Monika geht die letzten 12 m vor dem Laden ein Fünftel schneller. Also
  dieselbe Person auf demselben Stück in drei Stufen vergleichen.
- **Kasse:** Kann man dem Bezahlen folgen?
- **Drinnen:** Trifft man bei 1:15 Türen und Treppen noch, auch rennend? Rennend
  rutscht man dort weiter, bis man steht: rund 0,6 m statt 0,4 m bei 1:12. Das
  liegt am eigenen Tempo, nicht an der Uhr (Notiz 0038, Frage 1).
- **Nur rechenbar:** Der Spieltag dauert bei 1:10, 1:12 und 1:15 2,4, 2,0 und 1,6 Stunden.

Der Vergleich braucht eine flüssige Anzeige: Unter 4 Bildern je Sekunde bleibt
der Spieler hinter der Uhr und den Bewohnern zurück.

Beim Betreten der Bäckerei können Untätige bis zu 1 m zur Seite rücken. Das
liegt an ihrem Abstand in LOD 0 (Notiz 0042), nicht an der Stufe.

## `city_view`: Tageslicht (ab 3.11)

Sonne, Himmel und Raumlicht folgen der Uhr (Notiz 0044): Aufgang 07:43, Untergang
16:17, dunkel von 17:00 bis 07:00. In Räumen brennt Licht, wenn jemand wach darin ist
und zu wenig Tageslicht hereinkommt, in Läden zu den Öffnungszeiten. Wer nur hindurchgeht,
macht keins. Der Spieler schaltet es selbst, mit `E` am **Lichtschalter** neben der Tür
(Notiz 0068); Treppenhaus und Keller haben Zeitlicht. Im Autopilot, ohne Spieler und in
Bildern mit `fp:…` macht Licht, wer in First-Person im Raum steht.

- **`--licht fest`** oder Taste **`T`**: Arbeitslicht, zu jeder Uhrzeit gleich hell wie
  vor dem Tageslicht. `T` schaltet auch zurück. Standard ist `--licht tag`.
- Das Spiel beginnt um 07:00, `--beobachter` um 03:30, beides im Dunkeln.
- Bei laufendem „Max“ steht immer das Arbeitslicht, sonst blitzte das Bild im Takt der
  Tage.
- `--no-shadows` passt nur zu `--licht fest`: Bei Tag schiene die Sonne sonst durch
  die Wände.

Die Serie „Tageslicht“ (`shots/licht.txt`, 19 Bilder von 07:30 bis 23:30):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --shots crates/city_view/shots/licht.txt --out bilder/
```

## `city_view`: Bildrate messen (`--messen`)

```bash
cargo build --release -p city_view --features lod0-hook
cargo run --release -p city_view --features lod0-hook -- --messen
```

Fünf Szenen laufen von selbst nacheinander, je 60 s, zusammen etwa sechs
Minuten. Danach steht die Tabelle im Terminal und in `reports/m3-<commit>.md`
(nicht im Repository), daneben alle Bildzeiten in `reports/m3-<commit>.json`. Eine zweite
Messung legt neue Dateien daneben.

| Frage | Befehl (nach `cargo run --release -p city_view --features lod0-hook --`) | Dauer |
| --- | --- | --- |
| Ist das Ziel erreicht? | `--messen` | 6 Minuten |
| Wie stark schwanken die Werte? | `--messen --laeufe 3` | 18 Minuten |
| Was kostet eine Änderung? | `--messen --laeufe 3 --gegen reports/m3-<alter commit>.json` | 18 Minuten |
| Was kostet auf der Grafikkarte wie viel? | `--messen gpu` | 6 Minuten |
| Wie schnell läuft ein echtes Spiel? | `--messen spiel` | 10 Minuten |

**Vorher:** Netzteil anschließen, andere Programme schließen, auch Leisten-Widgets, die
regelmäßig Werte abfragen (GNOME: `gnome-extensions disable argos@pew.worldwidemann.com`). In den
Energieeinstellungen Abschalten, Abdunkeln und Sperren des Bildschirms auf
mindestens zehn Minuten stellen: Das Programm verhindert es nicht, und die
gesperrte Szene wäre ungültig. Dann starten und nichts mehr anfassen.

| Szene | Start (Dienstag) | Tempo | zählt fürs Gate |
| --- | --- | --- | --- |
| Treppenhaus Haus A, First-Person, Blick aus der Ecke an der Hoftür auf Treppe und Flur | 04:49 | 1× | ja |
| Bäckerei zur Öffnung, Schnitt EG | 06:58 | 1× | ja |
| Übersicht | 07:00 | 5× | ja |
| Übersicht | 07:00 | Max | ja |
| Übersicht, alle Bewohner in LOD 0 | 07:00 | 1× | nein, zur Information |

- **Licht:** Alle fünf Szenen laufen mit festem Licht, damit Messungen vergleichbar
  bleiben. `--messen licht` (oder `--messen 60 licht`) misst danach sechs weitere:
  Übersicht 12:00, Übersicht 08:00 und Treppenhaus 08:00 in First-Person, je mit
  Tageslicht und mit festem Licht, zusammen etwa zwölf Minuten. Sie zählen nicht fürs
  Gate. Der Kopf der Tabelle nennt das Licht.
- **Spiel (Issue #370):** `--messen spiel` (oder `--messen 60 spiel`) misst nach den fünf Szenen drei
  weitere zur Information, jede ein neues Spiel mit Spieler, Tageslicht, Protokoll und Autosave:

  | Szene | Start | Tempo | Ziel |
  | --- | --- | --- | --- |
  | Treppenhaus Haus A, dieselbe Stelle wie oben | Mo 08:00 | 1× | 55 FPS |
  | Übersicht über 04:00, mit Tageswechsel und Autosave | Di 00:30 | 120× | 30 FPS |
  | Gang von der Wohnung durchs Treppenhaus und über die Straße in die Bäckerei, hin und zurück | Mo 08:00 | 1× | 55 FPS |

  Das Spiel beginnt sonst um 07:00, aber da ist die Sonne noch nicht aufgegangen und wirft keine
  Schatten. Was das Spiel allein kostet, zeigt der Vergleich mit „Treppenhaus 08:00, Tageslicht“
  aus `--messen licht`.

  Eine eigene Tabelle stellt Hauptthread und 1-%-Tief aller Szenen nebeneinander. Die Stände liegen
  in einem Zwischenordner, der nach der Messung verschwindet; deine Spielstände fasst die Messung
  nicht an. Den Gang läuft der Spieler auf einem festen Weg, die Türen öffnet er wie mit `E`.
- **Lichtfeld (Notiz 0101):** `--messen feld` (oder `--messen 60 feld`) misst stattdessen die vier
  Gate-Szenen je zweimal, ohne und gleich danach mit Lichtfeld, zusammen etwa zehn Minuten. Eine
  eigene Tabelle nennt die Mehrkosten je Bild und ob sie unter 0,5 ms bleiben. `--lichtfeld`
  zeigt dasselbe Licht im Spiel, am besten nachts in einem Flur.
- **Mehrere Läufe:** `--laeufe N` (bis 9) misst alle Szenen N-mal, in der Reihenfolge 1 bis 5 und
  dann wieder von vorn, damit ein warm werdender Rechner alle gleich trifft. Der Bericht enthält
  jeden Lauf ganz und am Ende je Szene den mittleren Lauf mit dem besten und schlechtesten,
  in ms. Fürs Gate muss jeder Lauf das Ziel schaffen.
- **Vergleich:** `--gegen DATEI` nimmt die JSON-Datei einer früheren Messung und nennt am Ende je
  Szene den Unterschied in ms für Mittel, Median und 1-%-Tief (plus heißt langsamer). Die
  Streuung daneben kommt aus den Läufen; ohne mehrere Läufe auf mindestens einer Seite ist
  sie unbekannt. Galten andere Bedingungen (Auflösung, Grafikkarte, Modelle), steht das
  darüber. Eine falsche Datei fällt vor der ersten Szene auf.
- **Eine Warnschwelle gibt es noch nicht** (Issue #369): Sie kommt aus drei Läufen desselben
  Commits auf dem Notebook, mit dem zweiten Befehl der Tabelle oben.
- **Zeit der Grafikkarte (Issue #368):** `--messen gpu` (auch `--messen 60 gpu` und
  `--messen feld gpu`) nennt je Szene, wie lange die Grafikkarte an jedem Durchgang rechnet, im
  Mittel und 99 %, und die Summe neben der Bildzeit. Liegt die Summe nahe an der Bildzeit, bremst
  die Grafikkarte. Die Abfragen kosten selbst etwas, deshalb zählt die Messung nicht fürs Gate,
  und der Bericht heißt `m3-…-gpu.md`. Kann der Treiber keine Zeitabfragen, fehlt nur die Tabelle.
- **JSON:** Kopf wie im Bericht, je Lauf und Szene das Ergebnis, jede Bildzeit (`frames_us`), die
  Wartezeit auf ein freies Bild (`waits_us`, `null` wenn unbekannt), beide in Mikrosekunden, und
  die tatsächliche Bildausgabe (`present`).
- **Ziel:** 1-%-Tief mindestens 55 FPS in den vier Gate-Szenen. Das 1-%-Tief ist
  das Mittel der langsamsten 1 % aller Bilder.
- **Bedingungen:** Release, mindestens 1920 × 1080, MSAA 4, Schatten, volle 60 s.
  Weicht etwas davon ab, steht „zählt nicht“ in der Tabelle. Ohne `--size` läuft
  die Messung im Vollbild in nativer Auflösung, auch ohne Fokus ungedrosselt.
- **VSync** ist als „aus“ angefordert. Die Zeile **Bildausgabe** im Kopf nennt, was der Treiber
  daraus macht: „sofort (Immediate)“ und „Mailbox“ bremsen nicht, „Fifo“ heißt, VSync ist doch
  an. Dann werden die Zahlen schlechter, nie besser, und die Tabelle
  vermerkt „am Bildtakt begrenzt“, wenn das Mittel an der Bildwiederholrate
  liegt und diese bekannt ist.
- `--size 1920x1080` misst in einem Fenster mit so vielen echten Pixeln, für
  den Fall, dass die native Auflösung zu viel ist.
- **Möbel:** Die Tabelle nennt, ob Modelle oder Kästen im Bild waren, und ihre Dreiecke. Fehlt auch nur
  ein Modell oder läuft `--kaesten`, zählt die Messung nicht für das Gate (vorläufig).
  Also vorher `./scripts/build-assets.sh`, auch wenn schon GLBs da sind: Alte Dateien
  erkennt sicher nur die Zahl der Dreiecke (in `mini` 207932, Stand Notiz 0055). Für
  **Türen** gilt dasselbe in einer eigenen Zeile: „3 von 3 Arten, 23460 Dreiecke“. Die
  ersten Türmodelle (#208) meldet schon der Start: „passt nicht zum Türblatt“.
- `--messen 5` ist eine Probe mit 5 s je Szene. `--msaa 1`, `--no-shadows`, `--kaesten` und
  `--kapseln` gehen zur Fehlersuche, `--assets DIR` nennt den Ordner der Modelle.
  Alle anderen Optionen lehnt `--messen` ab.
- **Flächen:** Der Kopf nennt „Schichtmaterial“ oder „Graubox“ (`--graubox` oder Materialdatei
  nicht lesbar). Mit Graubox zählt die Messung nicht für das Gate, und der Bericht heißt
  `m3-…-graubox.md`.
- **Figuren:** Der Kopf nennt, wie viele der 11 Modelle gelesen sind, oder „Kapseln“ mit dem
  Grund: `--kapseln` oder „Modelle fehlen“. Fehlt auch nur eins, zählt die Messung nicht für das
  Gate (vorläufig, Notiz 0056). Also vorher `./scripts/build-figures.sh`. Was fehlt, steht einmal
  vor der ersten Szene im Terminal. Mit Figuren kommt eine zweite Tabelle dazu, je Szene im
  Mittel:
  - **im Bild:** Figuren im Sichtkegel, auch hinter Wänden, und ihre **Dreiecke**, jede in
    der Entfernungsstufe, in der sie gezeichnet wird.
  - **animiert:** Figuren, deren Clips Bevy ausgewertet hat. Außerhalb des Bilds und
    hinter dem Schnitt sind das keine. Feste Posen (Liegen immer,
    alle anderen ab 20×) zählen nur in dem Bild, in dem
    sie sich ändern.
  - **dazu Schatten:** Dreiecke der groben Formen, je Stufe der Schattenkarte höchstens.
  - **Posen:** Rechenzeit für Lage und Haltung samt Bevys Animation, Mittel und 99 %.
    Bevys Anteil ist eher zu hoch, denn was ihn aufhält, zählt mit.

  Die Posenzeit ist nur ein Teil der Kosten. Es fehlt, was Bevy danach mit den Knochen
  tut: Lagen weitergeben, Begrenzungen nachführen, Übergabe an die Grafikkarte. Was
  Figuren insgesamt kosten, zeigt nur der Vergleich zweier Messungen, ohne und mit
  `--kapseln`.

  Wessen Figur fehlt, der ist eine Kapsel und zählt hier nicht.
- **Langsamste Bilder:** Eine eigene Tabelle nennt je Szene die fünf längsten Bilder (Issue #255)
  mit Messsekunde, Uhrzeit im Spiel und dem, was in ihnen geschah:
  - **Hauptthread** und darin der **Takt** der Simulation.
  - **Zeichnen:** Warten auf ein freies Bild + Vorbereiten + Pipelines übersetzen und
    abschicken. Steht rechts viel und daneben eine neue Pipeline, war es das Übersetzen. Steht
    links viel, hielten Fenstersystem oder Grafikkarte noch alle Bilder; welches von beiden,
    sagt die Zahl nicht.
  - **neue Pipelines**, **Spawns** (neue Entities, soweit sie zwei Bilder später noch leben),
    neue oder geänderte **Meshes** und **Texturen**.

  Der Hauptthread rechnet ein Bild, während noch das davor gezeichnet wird. Erklärt ist ein
  langes Bild also, wenn eine der beiden Zeiten fast so lang ist wie das Bild. Sind beide
  kurz, lag es außerhalb: Fenstersystem, Treiber, andere Programme.
  Die Messung setzt dafür je Bild nur ein paar Zeitstempel; Spawns zählt sie erst, wenn ein
  Bild unter die fünf längsten kommt.
- **Lange Bilder im Takt:** Eine weitere Tabelle sagt je Szene, ob lange Bilder (ab dem
  1,5-Fachen der mittleren Bildzeit) in festem Abstand wiederkehren, wie viele es sind, wie lang
  sie auf ein freies Bild warteten und wie hoch das 1-%-Tief ohne sie wäre. Das ist nur ein
  Hinweis: Für das Gate zählt das 1-%-Tief mit allen Bildern.
  - Die **Stelle in der Sekunde** sagt, woher ein Takt kommt, denn jede Szene ist ein eigenes
    Programm. Liegt sie überall gleich zur Uhr des Rechners, kommt er von außerhalb (Leiste,
    Fenstersystem, Überwachung, Treiber). Liegt sie überall gleich zum Programmstart, kommt er
    von innen. Dafür braucht es drei Szenen und einen Abstand von ganzen Sekunden.
  - Gesucht werden Abstände von 0,25 bis 10 s, mit mindestens sechs Schlägen im Messfenster.
- **Gezeichnet:** Die letzte Tabelle zählt je Szene einmal beim Einlaufen Meshes und Dreiecke je
  Gruppe (Graubox, Möbel, Kulisse, Türen, Figuren), auch die für die Schattenkarte, und die
  Zeichenaufrufe. In First-Person fehlen Möbel und Kulisse, die hinter Wänden liegen (Notizen 0055
  und 0075).
- **Fokus:** Die Spielzeit steht, bis das Fenster den Fokus hat. Bekommt es ihn in
  10 s nicht, läuft die Messung trotzdem, mit Vermerk im Ergebnis. Hatte es ihn
  und verliert ihn, ist die Szene ungültig; nur vor dem Messfenster darf er
  binnen 10 s zurückkommen, dann beginnt sie von vorn.
- **Verdeckte Fenster** meldet nur X11 selbst. Unter Wayland und Windows fällt es
  nur auf, wenn dabei der Fokus verloren geht. Steht im Ergebnis „ohne Fokus
  gemessen“, lag das Fenster vielleicht hinter einem anderen.
- **Abbruch:** `Esc` oder das Schließen des Fensters beendet die ganze Messung; die
  Tabelle zeigt, was schon gemessen ist. Strg+C im Terminal beendet sie ohne
  Tabelle. Andere Tasten und die Maus wirken nicht.
- Stürzt eine Szene ab, laufen die übrigen weiter. Die Meldung steht im Terminal,
  in der Tabelle „nicht gemessen“.
- **Exit-Code:** 0, wenn alle Gate-Szenen gültig gemessen sind, in jedem Lauf. 4, wenn dabei
  eine das Ziel verfehlt; zählt die Messung nicht fürs Gate (Probe, `gpu`, Graubox), bleibt es
  bei 0. 1, wenn eine Gate-Szene fehlt oder ungültig ist. 2 bei falschen Optionen oder einer
  falschen Datei hinter `--gegen`.
- Ohne das Feature `lod0-hook` entfällt nur die letzte Szene.
- Die Tabelle nennt Grafikkarte und Treiber, aber weder Rechner noch Nutzer noch
  Pfade.

## `city_view`: Möbel, Slot-Marker und Kollider (ab 3.1b)

Die Möbel kommen aus der automatischen Platzierung in `city_graybox`
(Notiz 0035) und erscheinen als **Modelle** (Notiz 0055), sobald die GLBs gebaut sind:

```bash
./scripts/build-assets.sh          # einmal, und nach jeder Änderung an einer .sculta-Quelle
cargo run --release -p city_view   # nennt beim Start Modelle, die fehlen
```

- Gesucht wird in `assets/` im Workspace, sonst im Startordner; `--assets DIR` nennt
  einen anderen Ordner. Gelesen wird nur beim Start.
- `--kaesten` zeigt alle Möbel als Kästen und die alten einfarbigen Türblätter, auch in Aufnahmen, Serien und `--messen`.
- Fehlt ein GLB oder ist es defekt, bleibt dieser Typ ein Kasten, und beim Start steht
  im Terminal, welcher und warum. Weicht ein Modell mehr als 1 cm von der Grundfläche
  ab, erscheint es trotzdem, mit Meldung; höher darf es sein.
- Türblätter ebenso: Ohne GLB bleibt das einfarbige Blatt. Wohnungstüren haben einen
  Spion, Läden und Haustüren Glas.
- Schatten werfen vergröberte Formen der Modelle. Was dünner als 5 cm ist, wirft oft
  keinen.
- Bedienung, Fadenkreuz und Kollider rechnen weiter mit der Grundfläche: An der offenen
  Dusche oder neben dem Fuß des Stehtischs stößt man an Luft.

Der Kasten ist je Objekt ein Quader in der Farbe seiner Möbelart (Schlafen,
Sanitär, Küche, Sitzen, Laden, Heizung, Straße) mit einer dunklen Leiste oben
an der Vorderseite. Quader, in denen jemand aufrecht steht (Dusche,
Haltestellendach), sind durchscheinend (Notiz 0037). Die Möbel folgen dem
Stockwerk-Schnitt; in der Nähe (bis 15 m) steht der Name des Objekttyps
darüber, geschaltet mit Taste `L`. Eine Möbel-Beschriftung, die die eines Bewohners überdecken würde, entfällt;
Punktobjekte ohne Quader (Warteschlange) sind nur mit den Slot-Markern
beschriftet.

| Taste | Schalter | Wirkung |
| --- | --- | --- |
| M | `--keine-moebel` | Möbel und ihre Beschriftungen aus- und einblenden (Standard: an) |
| N | `--slots` | Slot-Marker: flache Platte mit Nase in Blickrichtung, grau = alle, blau = Personal, grün = Kundschaft; Slots auf einem Objekt (Bett, Sofa) sitzen auf seiner Oberkante (Standard: aus) |
| G | `--kollider` | statische Kollider als Drahtgitter (Avian), nur für die Stockwerke, die der Schnitt zeigt; Treppen als Rampen, Fenster als volle Wand (Standard: aus) |

Die Schalter gelten auch für Aufnahmen und Serien. Die Serie „Möbel“
(`shots/moebel.txt`, 11 Bilder: Übersicht, Haus A bis EG, 1. und 2. OG,
Bäckerwohnung A5 von oben, Bäckerei und Kiosk von oben, Haltestelle,
Treppenhaus A):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --shots crates/city_view/shots/moebel.txt --out bilder/ --slots
```

Die Serie „Möbelmodelle“ (`shots/modelle.txt`, 27 Bilder) zeigt jeden Typ von nahem,
teils mit Bewohnern; mit `--kaesten` dieselben Blicke zum Vergleich:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view --features lod0-hook -- --headless --shots crates/city_view/shots/modelle.txt --out bilder/
```

Die Serie „Türen“ (`shots/tueren.txt`, 19 Bilder) zeigt jede Türart von beiden Seiten, zu
und offen, dazu Läden, Haustür und Treppenhaus; der Aufruf ist derselbe.

**Lavapipe** (Container, ausgelastet, 2026-12-24): Mit Modellen braucht ein Bild der
Übersicht etwa 40 % mehr Rechenzeit als mit Kästen, im Treppenhaus 20 %. Für echte GPUs
sagt das nichts.

## `city_view`: Figuren der Bewohner (ab 3b)

Bewohner erscheinen als **Figuren** im Licht ihres Raums (Notizen 0054 und 0056), sobald die
GLBs gebaut sind:

```bash
./scripts/build-figures.sh         # einmal, braucht Blender und vier Pakete (assets/README.md)
cargo run --release -p city_view   # nennt beim Start Figuren, die fehlen
```

- `--kapseln` zeigt alle Bewohner als Kapseln und liest keine Figuren, auch in Aufnahmen, Serien
  und `--messen`. `--figuren` ist weiter erlaubt und bewirkt nichts. Stehen beide da, gilt
  `--kapseln`.
- **Fehlen alle Figuren,** sind alle Bewohner Kapseln, und das Terminal nennt den Bauaufruf. Ein
  Fehler ist das nicht. Die Bilder sind dieselben wie mit `--kapseln`.
- Fehlt eine Figur oder ist sie defekt, betrifft das nur die Bewohner mit diesem Outfit.
  Fehlen die Clips, betrifft es alle dieses Geschlechts.

- **Bewegung** hängt vom Tempo ab (vorläufig, Frage an Peter):
  - **1×:** Die Schritte passen zum Weg. Niemand läuft: Wer schneller ist als rund 2,5 m/s, geht
    mit 210 Schritten je Minute, und die Füße rutschen. Stehende atmen.
  - **5×:** Die Beine sind langsamer als der Weg, die Füße rutschen.
  - **ab 20×:** feste Posen. Wer geht, gleitet im Schritt erstarrt.
  - **Pause:** Alles steht, auch wer gerade gleitet. Sind alle Bewohner Kapseln,
    gleiten sie in der Pause noch zu Ende.
  - **Aufnahmen:** Dieselbe Uhrzeit zeigt dieselben Posen. Ein Tempo kennen sie nicht, das
    Rutschen sieht man nur im laufenden Spiel.
- **Sitzen und Liegen:** Auf Sofa und Toilette sitzt die Figur, im Bett liegt sie auf der
  Decke. Wie und wo, sagt Notiz 0054.
  - Mit `--kaesten` steckt sie auf Sofa und Toilette bis zum Bauch im Kasten, denn der ist
    so hoch wie die Lehne. Im Bett liegt sie auf dem Kasten.
  - **Hinsetzen und Aufstehen** sieht man bei 1× und in Aufnahmen. Aufgestanden ist die Figur
    genau, wenn die Tätigkeit endet. Bei allen anderen Tempi wechselt die Haltung sofort.
  - Hinlegen und vom Bett Aufstehen haben keine eigene Bewegung (vorläufig, Frage an Peter):
    Bei 1× geht die Haltung in 0,4 s in die andere über.
- **Tätigkeiten** (Tabelle in Notiz 0054, vorläufig, Fragen an Peter): Essen, Trinken, Kochen,
  Bezahlen, ins Regal Greifen und so weiter zeigen eine Geste, die sich nach einer kurzen Pause
  wiederholt. Wer repariert oder Pfand sucht, kniet, am Bett am Fußende. Damit das Bein
  dabei weniger im Boden steckt, steht die Figur je Outfit etwas höher; vorderer Fuß und Knie
  haben bis zu 3 cm Luft (vorläufig, Notiz 0056).
  - Ab 20× gibt es keine Gesten. Knien und verschränkte Arme bleiben als feste Pose.
  - Figuren aus einem älteren Bau haben diese Clips nicht. Dann stehen sie dabei, und das
    Terminal nennt die fehlenden Clips. `./scripts/build-figures.sh` baut sie neu.
- **Hüte und Gegenstände** (vorläufig, Notiz 0079): Bäcker tragen im Laden eine Mütze, Handwerker mit
  Auftrag einen Helm, manche draußen eine Wollmütze. Dazu kommen Schraubenschlüssel und
  Werkzeugkasten, Teller und Gabel, Brot, Getränke und der Einkaufsroller beim Pfandsammeln. Die Modelle
  baut `./scripts/build-assets.sh`; fehlen sie, sagt es der Start, und die Figuren tragen nichts.
- **Entfernung:** Bis 8 m zur Kamera zeigt eine Figur alle Dreiecke, bis 25 m rund 2.000,
  dahinter rund 600. Zurück zur feineren Stufe geht es erst 10 % näher, also unter 7,2 und
  22,5 m. In Aufnahmen zählt allein die Entfernung.
- Den Schatten wirft eine grobe Form der Figur, wie bei den Möbeln, in jeder Entfernung
  dieselbe.
- Vor dem Fernseher steht die Figur mit verschränkten Armen (vorläufig, Frage an Peter),
  denn dort fehlt ein Sitz. In der Dusche steht sie auf dem Boden der Wanne.
- **Wen man nicht sieht, der bewegt sich nicht:** Hinter dem Schnitt und außerhalb des
  Bilds bleibt die letzte Pose, auch in seinem Schatten.
- Namensschild und Fadenkreuz folgen der Figur: im Stehen mit den Maßen der Kapsel, im
  Sitzen und Liegen dem Körper. Über Liegenden steht das Schild über der Körpermitte.
- Die Farbe der Rolle zeigt eine Figur nicht (vorläufig, Frage an Peter).

- Erwartet werden je Outfit eine Datei (`man_casual.glb`, `woman_suit.glb` …, zusammen 11)
  und je Geschlecht eine mit den Clips (`man_clips.glb`, `woman_clips.glb`). Sie entstehen
  aus den Paketen in `assets/LICENSES.md` und liegen nicht im Repository.
- Fehlt in einer Datei nur eine der gröberen Stufen (`lod1`, `lod2`), gilt dafür die
  nächstfeinere, und der Start nennt sie. Ohne `lod0` oder `shadow` ist die Datei defekt.
- `--assets DIR` nennt einen anderen Ordner; die Figuren liegen dort unter `figures/`.

Die Serie „Figuren“ (`shots/figuren.txt`, 23 Bilder) zeigt sie nachts und am Tag, in
hellen und dunklen Räumen und in der Sonne, dazu je einen Mann und eine Frau im Bett, in
der Dusche, auf der Toilette, auf dem Sofa und vor dem Fernseher. Zum Vergleich einmal ohne und einmal mit
`--kapseln` aufnehmen, je in ein eigenes Verzeichnis:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --shots crates/city_view/shots/figuren.txt --out bilder/
```

Die Serie „Entfernungsstufen“ (`shots/figuren_stufen.txt`, 14 Bilder) zeigt eine Liegende,
einen Sitzenden und eine Gehende knapp vor und hinter jeder Grenze. Dazu kommen Übersicht und
Treppenhaus. Dort sieht man nur wenige Bewohner, in der Übersicht die in den obersten
Geschossen. Der Aufruf ist derselbe.

Die Serie „Figuren gehen“ (`shots/figuren_gehen.txt`, 14 Bilder) zeigt Peter Schwarz auf
dem Weg zur Arbeit, in der Wohnung, auf der Treppe und auf der Straße, dann Sandra Krüger in der Sonne, im
Abstand von 2 bis 3 s Spielzeit. Sie braucht zusätzlich `--features lod0-hook`.

Die Serie „Tätigkeiten der Figuren“ (`shots/figuren_taetigkeiten.txt`, 21 Bilder) zeigt je
Tätigkeit ein Bild, mitten in der Geste. Sie braucht ihr eigenes Szenario mit kaputtem Bett,
kaputtem Herd und einer Flaschensammlerin:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless \
  --scenario scenarios/figuren_taetigkeiten.ron \
  --shots crates/city_view/shots/figuren_taetigkeiten.txt --out bilder/
```

Die Serie „Gegenstände an Figuren“ (`shots/figuren_gegenstaende.txt`, 6 Bilder) zeigt
Bäckermütze und Schraubenschlüssel aus der Nähe (Notiz 0079), Teil 2
(`shots/figuren_gegenstaende_2.txt`, 12 Bilder) alles Übrige, mit demselben Szenario:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless \
  --scenario scenarios/figuren_taetigkeiten.ron \
  --shots crates/city_view/shots/figuren_gegenstaende.txt --out bilder/
```

Die Serie „Hinsetzen und Aufstehen“ (`shots/figuren_setzen.txt`, 48 Bilder) zeigt je einen Mann
und eine Frau auf Sofa und Toilette, je sechs Zeitpunkte beim Hinsetzen und beim Aufstehen:

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless \
  --shots crates/city_view/shots/figuren_setzen.txt --out bilder/
```
