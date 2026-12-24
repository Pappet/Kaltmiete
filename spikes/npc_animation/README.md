# Spike NPC-Animation

Wegwerf-Code. Ergebnis: `docs/decisions/0054-figuren-und-animationen-von-quaternius.md`.

```bash
./scripts/build-assets.sh              # Stuhl und Bett, falls noch nicht gebaut
./spikes/npc_animation/build.sh        # Figuren aus den ZIPs in ~/Downloads, braucht Blender

# Fenster, der Ablauf wiederholt sich
cargo run --manifest-path spikes/npc_animation/Cargo.toml --target-dir target
# Bildserie ohne Fenster
cargo run --manifest-path spikes/npc_animation/Cargo.toml --target-dir target -- --shots /tmp/bilder
```
