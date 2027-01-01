# Spikes (Phase 0)

Wegwerf-Prototypen zur Klärung technischer Fragen. Jeder Spike endet mit
einer Entscheidungsnotiz in `docs/decisions/`. Code, der weiterlebt, wandert
in die passende Crate.

| Spike | Frage | Ergebnis |
| --- | --- | --- |
| Raum-Zeit-Skala | 1:10, 1:12 oder 1:15 bei gleichem Tempo in Spielzeit? | vorerst 1:15 (Notiz 0038), mit Animationen bestätigt (Notiz 0054) |
| Navigation | Welches Backend erfüllt deterministischen Kachel-Neuaufbau? | eigenes Raster ohne Drittcrate (Notiz 0036) |
| Blender-Import | Kommen alle Custom Properties über glTF `extras` an? | offen |
| First-Person | Kinematischer Controller mit Avian 3D, Treppen, Türen, Raycast | ja, in `city_physics` und `city_view` (Notiz 0041) |
| NPC-Animation | Humanoid-Rig läuft zum Stuhl-Slot und setzt sich | ja, mit Figuren und Clips von Quaternius (Notiz 0054, `npc_animation/`) |
| Lichtfeld | Trägt vorab gerechnetes Licht je Raum und Quelle? | Bild ja, Kosten auf der Grafikkarte offen (Notiz 0101, `lichtfeld/`) |
| Query-Determinismus | Sortierung nach stabiler ID über Archetyp-Wechsel | erster Test in `city_sim::determinism` |
| Schedule-Overhead | Kosten pro Tick, Wirkung des Ereignissprungs | Benchmark `cargo bench -p city_sim` |
