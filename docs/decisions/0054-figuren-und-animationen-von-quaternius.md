# 0054 – Figuren und Animationen von Quaternius

- **Status:** angenommen
- **Datum:** 2026-12-24
- **Phase:** 0 (Spike NPC-Animation), Umsetzung in 3b

## Kontext

Phase 3b braucht ein Humanoid-Rig, Figurenvarianten und Clips für die
Interaktionen. Peter hat vier CC0-Pakete von Quaternius ausgesucht (Herkunft in
`assets/LICENSES.md`): Ultimate Modular Men und Women sowie Universal Animation
Library 1 und 2, jeweils die freie Fassung.

Offen war, ob die Clips auf die Figuren passen: Die Figuren haben 62 Knochen, die
Bibliothek hat 65 mit anderen Namen, und die Füße der Figuren hängen am `Root`
statt am Schienbein.

## Ergebnis des Spikes

`spikes/npc_animation`: Ein Mann und eine Frau gehen zum Stuhl (`chair.glb`),
drehen sich um, setzen sich, stehen auf und gehen; eine dritte Figur liegt im Bett.
Geprüft an Einzelbildern und am tiefsten Punkt der Meshes, nicht im laufenden
Spiel.

- **Übertragung klappt.** Ein Blender-Skript überträgt die Clips ohne Handarbeit
  (sieben Clips auf zwei Figuren in rund 7 s). Im Stehen und Sitzen liegen die Sohlen
  höchstens 1 cm neben dem Boden, beim Gehen bis 3 cm darunter.
- **Alle Figuren beider Pakete haben dieselben Knochennamen**, aber Männer und
  Frauen andere Beinlängen (Faktor 1,04 und 1,16 zur Bibliothek). Jede Körperform
  braucht deshalb eigene Clips.
- **Gehtempo:** `Walk_Loop` passt zu 0,98 m/s. Für die 1,875 m/s aus Notiz 0038
  läuft der Clip beim Mann 1,85-mal, bei der Frau 1,66-mal so schnell. Der nächste
  Clip `Jog_Fwd_Loop` ist für 5,4 m/s gemacht.
- **Sitzen:** Der Fußpunkt der Figur liegt beim Sitzen rund 0,26 bis 0,29 m vor der
  Stuhlmitte. Das Sofa hat seinen Slot 0,3 m, die Toilette 0,5 m vor der Mitte.
- **Größe:** 5.200 bis 7.700 Dreiecke je Alltagsfigur, 9 bis 13 Materialien
  und damit ebenso viele Teil-Meshes. Die Bildrate mit 30 Figuren ist nicht gemessen.

## Entscheidung

- Die vier Pakete sind die Grundlage für Phase 3b.
- Der MVP-Schnitt bleibt: Bis dahin zeigt `city_view` Kapseln (Notiz 0005).
- Clips werden vorab in Blender übertragen, nicht zur Laufzeit.

### Auswahl

| | Brauchbar | Nicht für das Viertel |
| --- | --- | --- |
| Männer | Casual, Casual 2, Suit, Worker, Farmer, Punk, Beach | Adventurer, King, Spacesuit, Swat, Pferdekopf |
| Frauen | Casual, Formal, Suit, Worker, Punk | Adventurer, Medieval, SciFi, Soldier, Witch |

### Clips je Tätigkeit

| Tag im Content | Clip | |
| --- | --- | --- |
| Gehen, Stehen | `Walk_Loop`, `Idle_Loop` | im Spike geprüft |
| `sit_relax`, `sit_watch`, `toilet_sit` | `Sitting_Enter`, `Sitting_Idle_Loop`, `Sitting_Exit` | im Spike geprüft |
| `sleep_lie` | `LayToIdle`, erstes Bild | Standbild geprüft, Hinlegen fehlt |
| `repair` | `Fixing_Kneeling` | vorhanden, nicht übertragen |
| `pick_up`, `put_down` | `PickUp_Table` | vorhanden, nicht übertragen |
| `eat_stand`, `drink`, `drink_stand` | `Consume` | vorhanden, nicht übertragen |
| `stand_wait` | `Idle_FoldArms_Loop`, `Idle_TalkingPhone_Loop` | vorhanden, nicht übertragen |
| `counter_buy`, `counter_serve` | `Interact`, `Idle_Talking_Loop` | Notbehelf |
| `cook_stand`, `oven_bake`, `wash_stand`, `shower_stand` | `Interact` | Notbehelf, eigener Clip fehlt |

## Alternativen

- **Nur die 24 Clips der Figurenpakete:** passen ohne Übertragung, enthalten aber
  weder Sitzen noch Liegen.
- **Mannequins der Bibliothek:** alle Clips passen direkt, aber ohne Gesicht und
  Kleidung.
- **Übertragen zur Laufzeit:** spart Dateien, bräuchte aber eigenen Code je Bild.

## Folgen

- Es fehlen alte Menschen und Bäcker-Kleidung. Haut, Haare und Kleidung sind
  einfarbige, benannte Materialien und lassen sich umfärben.
- Das Gehtempo bleibt vorerst bei 1,875 m/s. Notiz 0038 wollte es mit Animationen noch
  einmal ansehen; Urteil von Peter (2026-12-24): „Tempo sieht gut aus. Lassen wir
  erst mal so.“
- In Phase 3b zu messen: Bildrate mit 30 Figuren. Falls nötig, Materialien je Figur zu
  einem zusammenfassen.
- Git LFS ist auf Peters Notebook nicht installiert. Die Figuren sind deshalb nicht
  eingecheckt, sondern werden wie die Props per Skript gebaut.

## Nachtrag 2026-12-26: Plätze an Möbeln

`city_view::figures::seats` sagt je Objekttyp und Slot, wo eine Figur sitzt, liegt oder
steht. Die Simulation behält ihre Slots, und es blickt jeder wie sein Slot.

| Möbel | Fußpunkt vor der Mitte, Mann / Frau | Höhe mit Modell / als Kasten |
| --- | ---: | ---: |
| Sofa (Slot 0,30 m) | 0,46 / 0,49 m | Boden |
| Toilette (Slot 0,50 m) | 0,39 / 0,42 m | Boden |
| Bett (Slot in der Mitte) | 0,15 m | 0,58 / 0,92 m |
| Dusche | Mitte | 0,07 m / Boden |
| Fernseher (Slot 1,80 m) | am Slot, stehend | Boden |

- **Gemessen** an den gebauten Modellen: Sofa vorn bis 0,40 m, Sitz 0,445 m hoch;
  Toilette bis 0,30 m, Brille 0,436 m; Decke 0,51 m, Kissen 0,58 m; Wannenboden 0,07 m.
- **Sitzen:** Der Fußpunkt liegt 0,25 m mal Beinfaktor vor der Hüfte, wie im Spike am
  Stuhl. Der Stuhl ist 0,494 m hoch, Sofa und Toilette sind 5 bis 6 cm niedriger. Stehen
  die Füße am Boden, schwebt das Gesäß um so viel. Ob das stört, zeigen erst Bilder mit
  den echten Figuren.
- **Tätigkeit vor Haltung:** Wer das Bett repariert, nutzt den Slot zum Schlafen und liegt
  trotzdem nicht.
- **Zwischen zwei Aufgaben** fehlt der Task einen Tick lang, in LOD 2 springt die Szene
  dafür zum Standpunkt. So lange bleibt die Figur an ihrem Platz, wie sie war.
  Paare wechseln zwischen zwei Schlafblöcken manchmal das Bett. Dann steht die Figur auf
  und gleitet hinüber.
- **Vorläufig, Frage an Peter:** Vor dem Fernseher steht man. Der Slot liegt 1,8 m davor
  frei im Raum, eine sitzende Figur säße in der Luft. Den Sitz müsste der Content
  schaffen.
- **Vorläufig, Frage an Peter:** Schlafende liegen auf der Decke, Duschende tragen
  Kleidung.

## Nachtrag 2026-12-26: Gehen, Stehen und Zeitstufen

`city_view::figures::pose` rechnet je Bild und Bewohner aus, welche Clips er zeigt, mit
Zeit und Gewicht. Bevys Uhr kennt weder unsere Pause noch das Tempo, und Aufnahmen wären
mit ihr nicht wiederholbar.

| Stufe | Verhalten |
| --- | --- |
| Pause | alles steht, auch das Atmen |
| 1× | schrittgenau, Wechsel blenden in 0,2 s über, am Bett in 0,4 s |
| 5× | höchstens 3 Durchläufe je Sekunde (Gehen: viermal so schnell wie der Clip), die Füße rutschen; Wechsel ohne Überblenden |
| ab 20× | feste Posen: Gehen, Stehen, Sitzen, Liegen je ein Bild |
| Aufnahme | allein aus Tick, ID und Strecke, unabhängig von der Stufe |

- **Phase beim Gehen** = im Bild zurückgelegter waagerechter Weg / Schrittlänge. Sie
  zählt in Durchläufen, damit Gehen und Laufen ohne Sprung ineinander übergehen.
  Aufnahmen nehmen die Strecke auf dem laufenden Weg. Sprünge zählen nicht als Weg.
- **Laufen** (`Jog_Fwd_Loop`) ab 2,4 m/s, zurück unter 2,2 m/s. Es zählt das Tempo, das der
  Bewohner bei 1× hat, auf der Treppe entlang der Schräge. Aufnahmen kennen aus einem
  einzelnen Zeitpunkt kein Tempo und zeigen immer Gehen.
- **Stehen und Sitzen** laufen in Echtzeit, je Bewohner versetzt. Liegen ist fest.
- **Kurze Halte bei 5×:** Wer 10 bis 20 s Spielzeit ins Regal greift, steht nach dem
  Gleiten nur noch bis zu 0,035 s, dann geht es weiter. Das sähe wie ein Zucken aus. Bei
  5× hält deshalb für 0,05 s erst der Schritt an, danach steht die Figur. In 50
  Spielstunden in `mini` waren 32 Halte so kurz. Fünf weitere von 0,08 bis 0,15 s bleiben
  als kurzes Stehen sichtbar.
- **Rückt jemand am Platz** weniger als 0,4 m, macht er dafür keinen Schritt.
- **Feste Gehpose:** der Anfang von `Walk_Loop`. Dass die Beine dort am weitesten
  auseinander stehen, ist an den echten Figuren noch nicht geprüft.

**Vorläufig, Frage an Peter:**

- **Zeitraffer:** Bewegte, rutschende Beine bei 5× und feste Posen ab 20×? Der Projektplan
  sieht schon bei 5× nur Standposen vor.
- **Laufen ab 2,4 m/s?** An einem Morgen in `mini` (Di ab 06:30, fünf Minuten bei 1×, alle
  auf echten Wegen) läuft so in 29 % der Bilder, wer unterwegs ist, meist auf kurzen
  Wegen in der Wohnung: Die Simulation gibt dem Weg eine feste Dauer. Bei 2,4 m/s spielt
  der Clip außerdem nur etwa halb so schnell wie gedacht. Eine höhere Schwelle ließe
  dafür die Beine beim Gehen schneller wirbeln.

## Nachtrag 2026-12-26: Bewegung im Bild

Mit `--figuren` bewegen sich die Figuren (`city_view::figures::motion`). Die Ansicht setzt
je Bild Zeit und Gewicht der Clips, Bevy wertet sie nur aus.

- **Eine feste Pose** wertet Bevy einmal aus. Danach laufen keine Clips mehr, und die
  Knochen bleiben, wie sie sind. An einem Morgen in `mini` bei 20× ist das rund 1 % der
  sichtbaren Figuren je Bild, bei 120× sind es 2 %.
- **Ausgewertet wird nur, wen man sehen kann**, bis 2 m neben dem Bildrand. Gerechnet
  wird die Pose für alle: Wer wieder erscheint, zeigt im selben Bild die richtige.
- **Verborgene werfen den Schatten ihrer letzten Pose**, am Tag also auch, wer außerhalb
  des Bilds geht und seinen langen Schatten hineinwirft. In Aufnahmen gilt das nicht, dort
  stimmen alle.
- **Jeder Platz gilt, sobald sein Bewohner dorthin gleitet.** Wer noch gleitet, steht
  oder geht. Am Platz setzt er sich bei 1× hin (Nachtrag „Hinsetzen und Aufstehen“), sonst
  wechselt er die Haltung sofort.
- **Das Licht** richtet sich nach dem Fußpunkt am Boden, nicht nach der Höhe im Bett. Alle
  Plätze liegen im selben Raum wie ihr Slot.

**Vorläufig, Frage an Peter:** Soll außerhalb des Bilds auch bewegt werden, wessen Schatten
man sehen könnte? Empfehlung: erst, wenn es auffällt. Es kostet Rechenzeit für jeden, der
nicht im Bild ist.

## Nachtrag 2026-12-26: Sitzen und Liegen

Mit `--figuren` sitzen Bewohner auf Sofa und Toilette und liegen im Bett, an den Plätzen
aus der Tabelle oben. Schild und Fadenkreuz folgen ihnen (Notiz 0034).

- **Mit gebauten Möbelmodellen** sitzen und liegen die Kunstfiguren auf den Möbeln, nicht
  grob darüber oder darin. Aus der Nähe ist auf der Toilette etwas Luft unter dem Gesäß zu
  sehen. Echte Figuren hat dabei noch niemand gesehen.
- **Der Ursprung im Liegen** muss etwa in der Körpermitte sein, wie bei der Figur im Spike.
  Bei den Kunstfiguren ist er an den Füßen, ihr Kopf ragt deshalb über das Kopfteil. Für
  die Bilder war das korrigiert. Die Tabelle richtet sich nach dem Spike.
- **Mit `--kaesten`** steckt die Figur auf Sofa und Toilette im Kasten. Der ist 0,80 und
  0,84 m hoch, eine Sitzfläche hat er nicht.
- **Reparatur am Bett:** Der Slot liegt mitten im Bett. Die Figur kniet am Fußende
  (Nachtrag „Tätigkeiten“).

**Vorläufig, Fragen an Peter:**

- **Tiefer sitzen?** Sofa und Toilette sind 5 bis 6 cm niedriger als der Stuhl, zu dem der
  Clip passt. Um so viel schwebt das Gesäß, wenn die Füße am Boden stehen. Geplant waren
  höchstens 3 cm Luft am Sitz und höchstens 1 cm zwischen Füßen und Boden. Entweder gilt am
  Sitz also mehr als geplant, oder es braucht eine tiefere Fassung des Clips. Empfehlung:
  erst die Bilder mit den echten Figuren ansehen, die Fassung nur bauen, wenn der Abstand
  auffällt, und sonst die 5 bis 6 cm hinnehmen. An echten Figuren ist keine der beiden
  Grenzen geprüft.
- **Sitzen im Kasten** mit `--kaesten`? Empfehlung: so lassen, die Kästen sind nur Ersatz
  für fehlende Modelle.

## Nachtrag 2026-12-26: Entfernungsstufen

`city_view::figures::levels` wählt je Bild und Figur eine von drei Stufen aus derselben
Datei.

| Stufe | Dreiecke | gröber ab | wieder feiner unter |
| --- | ---: | ---: | ---: |
| voll | alle | 8 m | – |
| mittel | rund 2.000 | 25 m | 7,2 m |
| grob | rund 600 | – | 22,5 m |

- **Entfernung** von der Kamera bis 0,9 m über dem Fußpunkt, auch im Sitzen. Wer
  liegt, dessen Fußpunkt ist auf der Liegefläche. Das Sichtfeld zählt nicht mit.
- **10 % Hysterese**, damit an der Grenze nichts flackert. Aufnahmen kennen kein Bild davor,
  dort zählt allein die Entfernung.
- **Es wechselt nur das Mesh.** Skelett, Pose, Material und Lichtspalte bleiben, die
  Begrenzung folgt weiter dem Skelett. Alle Meshes sind ab dem ersten Bild auf der
  Grafikkarte. Geprüft an 21 Wechseln mit Bildern aus genau dem Bild des Wechsels: Die
  Figuren sind dort schon dieselben wie einige Bilder später.
- **Schatten** wirft in jeder Entfernung dieselbe grobe Form.
- **Fehlt eine gröbere Stufe**, gilt die nächstfeinere. Der Start sagt es.

Dreiecke der Figuren im Sichtkegel, im Mittel je Bild, mit `--messen 5 licht` und Kunstfiguren
(10.824 / 2.000 / 600):

| Szene | Figuren im Bild | nur volle Stufe | mit Stufen |
| --- | ---: | ---: | ---: |
| Treppenhaus 04:49 | 9 | 97.416 | 15.200 |
| Übersicht 07:00 | 18 | 194.832 | 10.800 |
| Übersicht 07:00, alle auf echten Wegen | 29 | 313.896 | 17.400 |
| Treppenhaus 08:00, festes Licht | rund 6 | 69.274 | 11.408 |

Um 08:00 gehen Bewohner durchs Bild, deshalb waren es dort in den beiden Läufen nicht
genau gleich viele. Echte Figuren haben 5.200 bis 7.700 Dreiecke, dort ist der Gewinn kleiner.

Die Rechenzeit der Posen ändert sich nicht. Die Bildrate auf einer Grafikkarte ist nicht
gemessen: **Ob das Treppenhaus mit Figuren 55 FPS im 1-%-Tief hält, ist offen.**

**Starre Hände** (Fingerknochen zu einem festen Teil zusammengefasst) sind nicht gebaut.
38 der 62 Knochen sind Finger. Ohne sie entfielen höchstens rund 60 % der Arbeit je Knochen auf
der CPU, aber kein einziges Dreieck. Die Hände wären dann überall starr, auch aus der Nähe
und beim Greifen. Das Bauskript müsste die Gewichte umlegen. Es lohnt sich nur, wenn eine
Messung mit Figuren zeigt, dass die CPU bremst.

**Vorläufig, Fragen an Peter:**

- **Fällt der Wechsel auf?** Mit den Kunstfiguren kaum, bei 25 m werden Füße und Unterarme
  etwas dünner. Echte Figuren haben mehr Einzelheiten. Empfehlung: die Serie
  `shots/figuren_stufen.txt` mit ihnen ansehen und die Grenzen nur dann verschieben.
- **Hysterese nur auf dem Rückweg?** Gröber wird es genau bei 8 und 25 m, feiner erst bei 7,2
  und 22,5 m. Empfehlung: so lassen, dann stimmen Aufnahmen und Hinweg überein.
- **Starre Hände?** Empfehlung: nein, erst nach der Messung entscheiden.

## Nachtrag 2026-12-26: Tätigkeiten

`city_view::figures::acts` ordnet jedem Animations-Tag des Contents Clip, Zeit und Standort
zu. `scripts/build-figures.sh` überträgt dafür sieben weitere Clips. Mit `--figuren` sind sie zu
sehen. Je Bild gilt: Gehen und Gleiten, dann die Tätigkeit, dann der Platz, sonst Stehen.

| Tag | Clip | dazwischen |
| --- | --- | --- |
| `repair`, `search_ground` | `Fixing_Kneeling`, ohne Pause | – |
| `eat_stand`, `drink_stand` | `Consume` | Stehen |
| `drink` | `Consume`, aus der Hand (`item.consume`) | Stehen |
| `cook_stand`, `oven_bake`, `wash_stand` | `Interact` | Stehen |
| `counter_buy`, `counter_serve` | `Interact` | `Idle_Talking_Loop` |
| `pick_up`, `put_down`, `search_bin` | `PickUp_Table` | Stehen |
| `stand_wait` | `Idle_FoldArms_Loop` oder `Idle_TalkingPhone_Loop`, je Bewohner | – |
| `sit_watch` | `Idle_FoldArms_Loop` | – |
| `sleep_lie`, `sit_relax`, `toilet_sit`, `shower_stand` | sagt der Platz | – |
| `work_abstract` | Stehen, liegt in der Außenwelt | – |

- **Tag vor Haltung:** Wer an einem Slot zum Sitzen oder Liegen etwas anderes tut, steht am
  Zugangspunkt. Das betrifft nur `repair.bed`: Der Handwerker kniet am Fußende und blickt zum
  Bett. In `mini` ist dieser Punkt bei jedem Bett begehbar.
- **Gesten** beginnen, sobald man die Tätigkeit sieht, und wiederholen sich nach 1,5 bis 3,5 s Pause, je
  Bewohner verschieden. Nach der ersten fängt nur noch eine an, die nach Plan auch fertig wird.
- **Folgt eine Tätigkeit gleich auf die nächste,** kennt die Szene dazwischen bis zu zwei Ticks lang
  keine. So lange läuft weiter, was zu sehen war. Danach behält ein Clip ohne Pause seine Stelle.
  Eine Geste, die mittendrin war, endet erst, dann beginnt dieselbe für die neue Tätigkeit. Das
  betrifft vor allem die Verkäufer: Jeder Kunde unterbricht das Bedienen.
  Kommt er, kurz nachdem eine Geste fertig ist, beginnt die nächste sofort. Bei 5× ist das Reden
  dazwischen dann manchmal nur zwei Bilder lang, in 16 Spielstunden in `mini` einmal.
- **Abgebrochen wird eine Geste** nur noch, wenn danach etwas anderes kommt: ein Weg, eine andere
  Geste oder nichts. Bei 1× blendet sie aus, bei 5× endet sie sofort.
- **Kurze Tätigkeiten:** Ins Regal greifen dauert bei 1× oft nur 0,67 bis 1,33 s. Die Geste läuft dann
  schneller, höchstens doppelt so schnell. Reicht auch das nicht, bricht sie bei 1× ab und
  blendet aus. Bei 5× fängt sie nicht erst an, das wäre ein Zucken.
- **Beginn während des Wegs:** Eine Tätigkeit kann schon laufen, während der Körper noch zum
  Slot geht. Die Uhr der Gesten beginnt deshalb erst, wenn er dort ist, mit der Restzeit. An
  der Kasse läge sonst meist die ganze Geste im Weg. In einer Stunde am Morgen in `mini` kam
  der Körper beim Kochen bis zu 2,8 s zu spät, beim Essen 3,7 s und beim Bezahlen 1,6 s.
  Beim Backen und beim Greifen ins Regal gab es keine Verspätung.
- **Ohne Vorgeschichte,** also in Aufnahmen und für alle, die mittendrin in die Szene kommen,
  ist die Ankunft unbekannt. Dort zählt `started_at`. Ein Bild kann deshalb eine andere
  Stelle zeigen als das laufende Spiel.
- **Zeitstufen:** Bei 1× und 5× laufen die Clips in Echtzeit, in der Pause und ab 20× steht
  die Uhr. Ein Wechsel zwischen 1× und 5× ändert das Tempo einer laufenden Geste nicht. Ab
  20× gibt es keine, danach beginnt nach einer Pause eine neue. Aufnahmen rechnen allein aus
  Tick, ID und Tätigkeit.
- **Weg ans Bett und zurück:** In LOD 0 geht der Körper bis zum Slot, das letzte Stück von
  gut 1 m also ins Bett, über die Stelle, an der die Figur kniet. Die Szene nennt dieses Stück
  (`slot_step`, Notiz 0034). So lange bleibt die Figur am Fußende: Auf dem Hinweg steht sie und
  kniet, sobald die Reparatur läuft, auf dem Rückweg steht sie wieder und geht erst dann los.
  Schild und Fadenkreuz folgen ihr. Aufnahmen kennen auf dem Rückweg die Vorgeschichte nicht,
  dort kommt der Handwerker aus dem Bett.
- **Überblenden** wie bei allen Wechseln: nur bei 1×, in 0,2 s. Der ausblendende Clip bleibt
  dabei an seiner letzten Stelle stehen. Soll er währenddessen neu beginnen, wartet er, bis er ganz
  ausgeblendet ist.
- **Aus der Hand** ist nur das Trinken zu sehen. Aufheben, Ablegen und in einen Behälter Legen
  (`item.*`) haben keinen Slot und zeigen nichts, auch wenn ein Behälter im Spiel ist.
- **Fehlt ein Clip,** weil die Figuren aus einem älteren Bau stammen, steht die Figur bei
  dieser Tätigkeit nur (`Idle_Loop`). Eine Zeile je Geschlecht sagt es auf stderr, ebenso einmal je Tag,
  den die Tabelle nicht kennt.
- **Welche Bibliothek welchen Clip enthält,** steht oben nicht und ließ sich ohne die Pakete
  nicht prüfen. Der Bau sucht in beiden, sein Bericht nennt es.

- **Geprüft** ist das nur an Kunstfiguren, deren Clips je Tätigkeit den linken Arm und beim
  Knien die Beine anders stellen. Ob die Hände der echten Figuren Theke, Regal und Wasserhahn
  treffen, ist offen.
- **Nicht zu sehen** sind in `mini` zwei Zeilen: `search_bin` kam auch mit Flaschensammlerin
  nicht vor, und `stand_wait` gehört nur zum Einsteigen in die Tram, das niemand ausführt. Bett
  und Herd gehen selten kaputt; für die Aufnahmen sind sie es im Szenario
  `figuren_taetigkeiten.ron` von Anfang an.

**Vorläufig, Frage an Peter** (gebaut ist jeweils, was hier als Empfehlung steht):

- **Pfand suchen:** Knien am Boden (4 bis 8 s bei 1×), Griff wie auf einen Tisch in den
  Mülleimer, der gut 1 m hoch ist? Einen Clip zum Bücken nennt die Liste oben nicht.
  Empfehlung: so lassen.
- **Gegenstände in der Hand oder am Boden** (`item.*`) zeigen keine Geste. Aufheben und
  Ablegen sind mit 0,13 bis 0,33 s zu kurz. Trinken dauert 8 bis 20 s und zeigt `Consume`,
  ohne Flasche in der Hand. Empfehlung: so lassen.
- **Notbehelfe:** Reicht `Interact` an Herd, Ofen, Wasserhahn und Theke? Empfehlung: ja, bis die
  Bilder mit echten Figuren etwas anderes zeigen.
- **Beginn erst am Slot:** Sollen Gesten warten, bis der Bewohner dasteht, auch wenn die
  Simulation schon weiter ist? Empfehlung: ja.
- **Fernsehen** mit verschränkten Armen, solange es dort keinen Sitz gibt? Empfehlung: ja.

## Nachtrag 2026-12-26: Hinsetzen und Aufstehen

Auf Sofa und Toilette setzt sich die Figur bei 1× mit `Sitting_Enter` hin und steht mit
`Sitting_Exit` auf (`city_view::figures::sitting`).

| Lage | Verhalten |
| --- | --- |
| 1× | setzt sich, sobald sie am Platz steht; Aufstehen endet genau zu `ends_at` |
| zu kurz für beide Clips und 1 s Sitzen dazwischen | nur überblenden, in 0,2 s |
| danach, auch nach einem Abbruch | bleibt höchstens 3 Ticks (0,1 s), wie sie war, und blendet dann in 0,2 s ins Gehen oder Stehen; der alte Clip steht dabei |
| ab 5× | sitzt sofort und bis zum Schluss, ohne Überblenden |
| Wechsel auf 1× | wer schon sitzt, setzt sich nicht noch einmal; Aufstehen kommt noch |
| Wechsel auf 5× | wer schon aufsteht, steht |
| Pause | alles steht |
| Aufnahme, Laden | Stelle im Clip allein aus `started_at`, `ends_at` und Tick |
| Bett | kein Clip, blendet in 0,4 s über, die Höhe ebenso |

- **Die Uhr beginnt mit der Ankunft.** In LOD 0 läuft die Tätigkeit manchmal schon, bevor der
  Körper am Slot ist: An einem Tag in `mini` war das bei 9 von 50 Toilettengängen so, um 1,3 bis
  2,0 s, auf dem Sofa nie. Wer nur `started_at` nähme, zeigte vom Hinsetzen dann nichts mehr. Wer
  so jemanden kurz nach der Ankunft lädt oder aufnimmt, sieht ihn deshalb schon weiter als im
  laufenden Spiel.
- **Am Platz rutscht niemand:** Vom Hinsetzen bis `ends_at` bleibt der Fußpunkt gleich.
- **Losgehen:** Zwischen zwei Aufgaben fehlt die Tätigkeit ein bis zwei Ticks lang. Stünde die Figur
  da schon, müsste das Gehen warten, bis das Stehen eingeblendet ist, und sie rutschte mit stillen
  Beinen los. Deshalb hält sie so lange die letzte Haltung, am Sofa auch, bis der Körper aus dem
  Polster ist. In LOD 0 rutscht sie so an der Toilette im Median 0,19 m statt 0,53 m, höchstens
  0,23 m (24 Gänge in `mini`). Ganz ohne geht es beim Überblenden nicht.
- **Folgt auf einen Abbruch gleich die nächste Tätigkeit am Platz,** setzt sich die Figur weiter hin,
  wo sie war, oder bleibt sitzen. Auf dem Sofa ist das der Normalfall.
- **Nicht ins Polster:** Der Slot des Sofas liegt 16 bis 19 cm hinter dem Fußpunkt. In LOD 0
  bleibt die Figur am Fußpunkt, solange der Körper weiter hinten ist.
- **Umdrehen** vor dem Möbel dauert 0,25 s, auch wenn sich die Lage kaum ändert. Vorher stand sie
  an der Toilette manchmal von einem Bild zum nächsten andersherum. Kapseln betrifft das nicht.
- **Das Schild** sinkt und steigt gleichmäßig mit. Wird nur übergeblendet, auch beim Abbruch,
  springt es wie bisher.

**Was ohne weitere Clips bleibt:**

- Umgedreht wird im Stehen, ohne Schritte.
- In LOD 2 gleitet der Körper in 0,25 s zum Platz, geradeaus und notfalls durch Möbel. Danach
  setzt er sich wie sonst.
- Bricht jemand im Sitzen ab und geht sofort los, ist er 0,2 s lang im Gehen noch halb in der alten
  Haltung. An der Toilette kommt das vor: 6 von 24 gingen nach einem erzwungenen Abbruch sofort los.
  Hat er sich gerade erst hingesetzt und das Bild blendet noch, beginnen die Beine bis zu 0,2 s
  später. Dann rutscht er in LOD 0 rund 0,3 m.
- Ins Bett und heraus geht und sinkt die Figur durch die Decke. Wer in LOD 2 vom Bett weggleitet,
  schwebt dabei kurz.
- Aufnahmen kennen den Platz nicht mehr, wenn jemand gerade vom Sofa weggeht: Dort kommt er aus
  dem Polster.
- Gesehen hat das nur jemand an Kunstfiguren. Ob die Füße der echten Clips stehen bleiben und
  das Gesäß an der Lehne vorbeikommt, ist offen.

**Vorläufig, Fragen an Peter** (gebaut ist die Empfehlung):

- **Zweimal hintereinander ausruhen:** 3 von 8 Mal folgte an diesem Tag auf das Sitzen auf dem
  Sofa sofort ein weiteres. Die Figur steht dann auf und setzt sich gleich wieder. Dass es
  weitergeht, weiß die Szene vor `ends_at` nicht. Empfehlung: so lassen.
- **Bett:** Reicht das Überblenden, oder soll es Clips zum Hinlegen und Aufstehen geben? Empfehlung:
  reicht, bis die Bilder mit echten Figuren stören.

## Nachtrag 2026-12-27: Figuren als Standard

Peter hat alle elf Outfits gebaut, gemessen und angesehen. Seitdem gilt Notiz 0056:

- Figuren sind der Standard. Wo oben „mit `--figuren`“ steht, ist die Option nicht mehr nötig,
  `--kapseln` schaltet zurück.
- **Niemand läuft mehr.** Was oben zu `Jog_Fwd_Loop`, zum Laufen ab 2,4 m/s und zum Wechsel zwischen
  Gehen und Laufen steht, gilt nicht mehr.
- **Beantwortet** sind Bildrate, Füße im Sitzen, „Tiefer sitzen?“, Schrittlänge beim Gehen, „Laufen ab
  2,4 m/s?“, die Sohlen beim Stehen und Gehen und das Aussehen insgesamt („ganz gut“, Peter).
- **Offen bleiben** die Hände an Theke, Regal und Wasserhahn und das Knien an echten Figuren. Alle
  übrigen Fragen oben gelten weiter als vorläufig.

## Nachtrag 2026-12-31: Gegenstände in der Hand

Getrunken und gegessen wird nicht mehr mit leeren Händen, siehe Notiz 0079. Was oben „ohne Flasche in der
Hand“ sagt, gilt nicht mehr.
