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

**Letzte Prüfung:** 2026-12-08 (Repository angelegt)
