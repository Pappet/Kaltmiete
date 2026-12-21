# Kompatibilitätsmatrix

Wird bei jedem Bevy-Upgrade und am Ende jeder Phase aktualisiert
(Projektplan, „Versionierungsstrategie“). Bevy-Upgrades nur zwischen Phasen.

| Komponente | Version | Eingebunden über | Hinweis |
| --- | --- | --- | --- |
| Rust | stable, Edition 2024, MSRV 1.97.1 | `rust-toolchain.toml` | MSRV vorgegeben durch Bevy 0.20.1 |
| Bevy | =0.20.1 | `city_view`, `city_physics` | exakt gepinnt |
| bevy_ecs | =0.20.1 | `city_sim` | einzige Bevy-Crate in der Simulation |
| Avian 3D | =0.8.0 | `city_physics` (Adapter) | Rückfallebene Rapier 3D |
| egui / eframe | =0.38.0 | Tools, `city_tools_common` | eframe-API ab 0.38: `App::ui` statt `App::update` |
| bevy_egui | – | noch nicht eingebunden | 0.43.1 passt zu Bevy 0.20 |
| Navigations-Backend | offen | `city_nav_<backend>` | Ergebnis des Spikes in Phase 0 |

**Letzte Prüfung:** 2026-12-19 (Aufgabe 0.2, lokaler Start der Fensterprogramme)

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
cargo run --release -p city_view                         # Übersicht, alle Stockwerke
cargo run --release -p city_view -- --cam haus_a --floor 0
```

| Taste | Wirkung |
| --- | --- |
| rechte Maustaste halten + Maus | umsehen |
| W A S D | fliegen in Blickrichtung |
| Q / E | ab / auf |
| Umschalt | 4× so schnell; Mausrad: Grundtempo |
| F1–F6 | Kamerapunkte `uebersicht`, `haus_a`, `strasse`, `baeckerei`, `hof`, `treppenhaus` (senkrecht von oben); die Ziffern bleiben für den Zeitfaktor (3.3) frei |
| Bild↓ / Bild↑ (oder F / R) | Stockwerk-Schnitt: alle → 3. OG → … → EG → Keller und zurück |
| C | Decken und Dächer ein- und ausblenden |

Optionen: `--cam NAME|x,y,z,yaw,pitch` (Meter, Grad; `yaw` 0° = Blick nach
Norden), `--floor N|alle`, `--decken` (Decken und Dächer von Anfang an),
`--size BxH`, `--msaa 1|4`, `--no-shadows`, `--frames N` (Mindestzahl Frames
vor der Aufnahme, höchstens 10 000).

**Aufnahme ohne Fenster** (Container, CI; Lavapipe aus `mesa-vulkan-drivers`):

```bash
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json \
  cargo run -p city_view -- --headless --screenshot bild.png --cam uebersicht --size 1280x720
```

Die Pipelines werden immer synchron kompiliert, und die Aufnahme wartet, bis
3 Frames lang keine Pipeline mehr aussteht. Exit-Code 3, wenn kein Bild
geschrieben wurde (600 Frames über `--frames` hinaus, Render- oder
Schreibfehler) oder wenn weniger als 10 % der Pixel etwas anderes als den
Himmel zeigen (falsche Kamera oder falscher Schnitt; das Bild bleibt zur
Ansicht liegen). Bei falschen Optionen Exit-Code 2. MSAA 8 wird abgelehnt,
weil Lavapipe es nicht kann. Unter Lavapipe dauert ein Bild 2–3 s vom Start
bis zur Datei.
