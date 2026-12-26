# Lizenzen fremder Assets

Herkunft und Lizenz jedes Assets, das nicht aus diesem Projekt stammt. Eigene
Modelle (`assets/sources/**/*.sculta` und die daraus erzeugten GLBs) stehen hier
nicht.

| Paket | Urheber | Quelle | Lizenz | Bezogen | Verwendet für |
| --- | --- | --- | --- | --- | --- |
| Ultimate Modular Men (Feb. 2022) | Quaternius | <https://quaternius.com/packs/ultimatemodularcharacters.html> | CC0 1.0 | 2026-12-24 | Figuren der Ansicht, bearbeitet; Spike `spikes/npc_animation` |
| Ultimate Modular Women (Apr. 2022) | Quaternius | <https://quaternius.com/packs/ultimatemodularwomen.html> | CC0 1.0 | 2026-12-24 | Figuren der Ansicht, bearbeitet; Spike `spikes/npc_animation` |
| Universal Animation Library (Standard) | Quaternius | <https://quaternius.com/packs/universalanimationlibrary.html> | CC0 1.0 | 2026-12-24 | Clips der Ansicht, übertragen; Spike `spikes/npc_animation` |
| Universal Animation Library 2 (Standard) | Quaternius | <https://quaternius.com/packs/universalanimationlibrary2.html> | CC0 1.0 | 2026-12-24 | Clips der Ansicht, übertragen; Spike `spikes/npc_animation` |

CC0 1.0 (<https://creativecommons.org/publicdomain/zero/1.0/>) steht in der
`License.txt` jedes der vier Pakete. Eine Namensnennung ist nicht nötig, hier
steht sie trotzdem.

Bearbeitet heißt: Teile zu einem Mesh zusammengefasst, Materialfarben als
Vertexfarben, Stufen mit weniger Dreiecken, Clips auf das Skelett der Figuren
übertragen. Auch die gebauten GLBs dürfen weitergegeben werden.

Weder die Pakete noch die daraus gebauten Dateien liegen im Repository.
`scripts/build-figures.sh` baut aus den heruntergeladenen ZIPs die Figuren der
Ansicht, `spikes/npc_animation/build.sh` die beiden Test-Figuren des Spikes.
