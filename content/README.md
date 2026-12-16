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
| `objects.ron` | Objekttypen mit Slots und Verschleißprofil; Warteschlange (`queue`) mit Warteplätzen als Slots (Notiz 0024); Auslagen, Stehtisch und Kühlschrank (Notiz 0025) | 2a |
| `interactions.ron` | Interaktionen (Vertrag für Spieler und NPCs); mehrere Akteure (`counter.handover`) und Unterbrechbarkeit (`interruptible`) nach Notiz 0024; Waren nehmen, bezahlen, einlagern und essen (Notiz 0025) | 2a |
| `goods.ron` | Warentypen mit Tags, Verkaufs- und Einkaufspreis und Bedürfnisgewinn beim Verzehr; wo Ware liegt und wem sie gehört, ist Zustand der Simulation (Notiz 0025) | 2a |
| `businesses.ron` | Betriebstypen: Sortiment mit Zielbestand und Versorgung (Lieferung oder eigene Herstellung) und Rollen des Personals; Ladeneinheiten verweisen mit `business` darauf (Issue #51) | 2a |
| `tasks.ron` | Zusammengesetzte Aktionen mit Bindings und Kompensationen (Notiz 0021); Schrittart `Queue` (Notiz 0024); Einkaufen mit Kasse `shop.buy_bread` mit `ReturnGoods` (Notiz 0025) | 2a |
| `status_effects/` | Status-Effekte | 2b |
| `balance.ron` | Balancing-Profil: Startguthaben, Sozialleistung, Lohntakt (Notiz 0019); Raumklima mit Außentemperatur-Kurve, Heizen, Wärmeverlust und Komfort (Notiz 0023); Warteschlangen mit Ungeduld und Wartefrist auf Mitakteure (Notiz 0024); Waren mit Nachfüllen bei Bedarf bis 2.5 (Notiz 0025); Betriebe mit letztem Einlass, Toleranz beim Öffnen, Halten des Personals und Laufkundschaft (Issue #51); weitere Abschnitte je Issue | 2a |
| `validation.ron` | Regeln des Content-Validators: Pflicht-Tags je Wohnung, Fläche je Person (Notiz 0020) | 2a |

Regeln: Dauern immer in Spielzeit, stabile String-IDs (werden in
Speicherständen referenziert), IDs nie umbenennen ohne Migration.

Prüfen: `cargo run -p city_headless -- --validate` meldet alle Verstöße
gegen die Regeln des Gebäude-Validators (Notiz 0020), auch in CI.
