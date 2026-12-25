# Lizenzen fremder Assets

Herkunft und Lizenz jedes Assets, das nicht aus diesem Projekt stammt. Eigene
Modelle (`assets/sources/**/*.sculta` und die daraus erzeugten GLBs) stehen hier
nicht.

| Paket | Urheber | Quelle | Lizenz | Bezogen | Verwendet für |
| --- | --- | --- | --- | --- | --- |
| Ultimate Modular Men (Feb. 2022) | Quaternius | <https://quaternius.com/packs/ultimatemodularcharacters.html> | CC0 1.0 | 2026-12-24 | Figuren im Spike `spikes/npc_animation` |
| Ultimate Modular Women (Apr. 2022) | Quaternius | <https://quaternius.com/packs/ultimatemodularwomen.html> | CC0 1.0 | 2026-12-24 | Figuren im Spike `spikes/npc_animation` |
| Universal Animation Library (Standard) | Quaternius | <https://quaternius.com/packs/universalanimationlibrary.html> | CC0 1.0 | 2026-12-24 | Clips im Spike `spikes/npc_animation` |
| Universal Animation Library 2 (Standard) | Quaternius | <https://quaternius.com/packs/universalanimationlibrary2.html> | CC0 1.0 | 2026-12-24 | Clips im Spike `spikes/npc_animation` |

CC0 1.0 (<https://creativecommons.org/publicdomain/zero/1.0/>) steht in der
`License.txt` jedes der vier Pakete. Eine Namensnennung ist nicht nötig, hier
steht sie trotzdem.

Die Pakete selbst liegen nicht im Repository; `spikes/npc_animation/build.sh`
erzeugt die Test-Figuren aus den heruntergeladenen ZIPs.
