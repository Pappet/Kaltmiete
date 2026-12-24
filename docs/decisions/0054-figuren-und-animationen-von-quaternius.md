# 0054 – Figuren und Animationen von Quaternius

- **Status:** vorgeschlagen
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
