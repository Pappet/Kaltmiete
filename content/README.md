# Content

Alle datengetriebenen Inhalte als RON-Dateien (Leitprinzip 3: neue Inhalte
erfordern keinen neuen Rust-Code). Gelesen werden sie **ausschließlich** über
`city_content`.

| Datei | Inhalt | Ab Phase |
| --- | --- | --- |
| `needs.ron` | Bedürfnisse mit Abbauraten und Startwerten | 0 |
| `calendar.ron` | Wochentage, Feiertage, Jahreszeiten | 1 |
| `roles/` | Rollen und Tagespläne | 1 |
| `names.ron` | Vor- und Familiennamen für die Bewohner-Generierung | 1 |
| `districts/` | Viertel: Gebäude, Räume, Portale, Möblierung, Belegung (siehe `districts/README.md`) | 1 |
| `objects.ron` | Objekttypen mit Slots und Verschleißprofil | 2a |
| `interactions.ron` | Interaktionen (Vertrag für Spieler und NPCs) | 2a |
| `tasks.ron` | Zusammengesetzte Aktionen mit Bindings und Kompensationen (Notiz 0021) | 2a |
| `status_effects/` | Status-Effekte | 2b |
| `balance.ron` | Balancing-Profil (ab Aufgabe 2.4, je Issue ein Abschnitt) | 2a |

Regeln: Dauern immer in Spielzeit, stabile String-IDs (werden in
Speicherständen referenziert), IDs nie umbenennen ohne Migration.
