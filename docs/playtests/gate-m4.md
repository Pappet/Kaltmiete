# Gate M4: die 12 Kriterien „MVP-Mieter“

Wortlaut der Kriterien: `docs/umsetzungsplan-mvp.md`, Abschnitt 1. Stand 2027-01-02. Peter hat einzelne
Punkte ausprobiert, der Spieltest über drei Tage steht aus.

- **belegt:** Ein Test in der CI zeigt genau das Kriterium.
- **abgenommen:** Der automatische Teil ist belegt, und Peter hat es von Hand ausprobiert.
- **Test da, Abnahme offen:** Der automatische Teil ist belegt, ein Teil braucht Peter.
- **offen:** Es fehlt ein Spieltest oder eine Messung.

| Nr. | Kriterium, kurz | Stand | Was noch fehlt |
| ---: | --- | --- | --- |
| 1 | Neues Spiel in der Bruchbude, alles zu Fuß begehbar | **abgenommen** (Peter, 2027-01-01) | – |
| 2 | Bewohner mit Beschriftung, Entscheidungen im Monitor | Test da, Abnahme offen | fünf Bewohner von Hand (#16, #176) |
| 3 | Einkaufen mit Kasse, Ware genau einmal zurück | **belegt** | – |
| 4 | Feste Stelle, Schicht aktiv oder im Autopilot | **abgenommen** (Peter, 2027-01-01) | – |
| 5 | Schlafen im Zeitraffer, Ende bei Ereignissen | **belegt** | – |
| 6 | Testspieler, 14 Tage von eigener Arbeit, jede Miete | **belegt** | – |
| 7 | Autopilot und NPC sammeln Pfand, Handprobe | **abgenommen** (Peter, 2027-01-01) | – |
| 8 | Mahnung bis Notunterkunft, Tafel und Jobs führen zurück | **belegt** | – |
| 9 | Kaputte Heizung: Kälte, Erkältung, langsame Reparatur | **belegt** | – |
| 10 | Speichern und Laden mit gleichem Hash, Autosave | **belegt** | – |
| 11 | Drei Spieltage von Hand ohne Absturz und Sackgasse | **offen** | der Spieltest |
| 12 | 60 FPS auf dem Windows-PC mit RTX 3060 | **offen** | die Messung |

Auch zu 5, 8, 9 und 10 stehen [P]-Punkte in den Issues (verständlich, stört nicht, ruckelt nicht). Sie gehören
nicht zum Wortlaut des Kriteriums und stehen in der [Checkliste](checkliste.md).

## Belege

Jeder genannte Test ist nachgelesen: Es gibt ihn, und er prüft, was hier steht. Alle laufen in der CI, die
unter `crates/city_headless/tests/` in den Jobs „Simulation“ und „Gates“, die übrigen in „Simulation“ und
„Workspace“.

### 1. Neues Spiel, begehbar

- `city_view`, `tenant_tests::spiel_beginnt_in_der_wohnung`: Aufruf ohne Optionen, Montag 07:00, eigene
  Wohnung, Boden unter den Füßen.
- `city_view`, `tenant_tests::rundgang_mit_ort`: Wohnung, Treppenhaus, Straße, Bäckerei, Kiosk und zurück, mit
  Sperren und Öffnungszeiten.
- `city_view`, `walk_tests`: `mini_rundgang` durch alle Orte, gehend und rennend, dazu `mini_alle_treppen` und
  `mini_alle_tueren`.
- **Von Hand:** Peter kommt überall durch, ohne hängen zu bleiben (Wohnung, Treppenhaus bis in den Keller, Straße,
  Bäckerei, Kiosk).

### 2. Bewohner und Monitor

- `city_scene`, `mini_scene::labels_use_interaction_names`: Die Beschriftung nennt Vornamen und Tätigkeit,
  geprüft an Schlafenden.
- `city_monitor`, `tests::candidate_table_explains_every_decision`: jede Entscheidung aller Bewohner eines
  Tages, Teilscores ergeben die Summe, der Zufallswurf trifft den Gewinner.
- `city_monitor`, `tests::scenarios::autopilot_explains_every_choice`: dasselbe für den Spieler im Autopilot.
- **Zeigt nicht:** ob man es versteht.
- **Grenze:** Der Monitor rechnet sein eigenes Viertel. Spielstände lädt er nicht, und neben dem Spiel läuft
  er nicht mit. Die Entscheidungen des Autopilot sind also in einem Szenario zu sehen, nicht im eigenen Spiel.
  Im Plan kommt die Live-Kopplung „ab Phase 4“ (#60). Ob das fürs Gate genügt, entscheidet Peter.
- Der Wortlaut nennt Kapseln; inzwischen sind es Figuren (Notiz 0056).

### 3. Einkaufen mit Kasse

- **Bewohner:** `city_sim`, `goods::gate_tests`: `gate_1_abort_on_way_to_shop` bis
  `gate_6_abort_during_eat_or_store`, je ein Schritt, und `prop_abort_anywhere` mit zufälligem Zeitpunkt und
  Grund.
- **Spieler:** `city_sim`, `player::shop::tests`: `einkaufen_mit_kasse` und `abbruch_an_jeder_stelle`: beim
  Nehmen, mit der Ware in der Hand, in der Schlange, beim Bezahlen, je mit Abbruch und mit Weggehen.
- **Autopilot:** `city_sim`, `player::autopilot::tests::switching`: `jeder_schritt_des_haushaltseinkaufs` und
  `jeder_schritt_eines_einkaufs_von_hand`: Umschalten in jedem Schritt.

### 4. Feste Stelle

- `kassieren.rs`, `schicht_aktiv_automatisch_und_im_autopilot`: eine Schicht von Hand, mit `K` und im
  Autopilot, Lohn am Montag auf den Cent, Seeds 1 bis 3.
- `stelle.rs`, `acht_wochen_lohn`; `city_sim`, `player::job::tests`: Bewerbung, Schichten, Verwarnungen.
- **Zeigt nicht:** den Weg mit Tasten von der Bewerbung bis zum Lohn in einem Stück. Die Schicht im Test
  beginnt mit fertiger Stelle.
- **Von Hand:** Peter hat an der Kasse der Bäckerei bedient, Ablauf und Lohn passen. Die Schicht im Autopilot hat er
  nicht eigens ausprobiert, sie belegt nur der Test.

### 5. Schlafen im Zeitraffer

- `zeitraffer.rs`: `wecker_haelt_auf_den_tick`; Ende bei `beduerfnis`, `defekt`, `interaktion_zu_ende`, und
  `post_haelt` für Mahnung, zweite Mahnung, Kündigung und Räumung.
- `city_view`, `lapse::tests`: `e_am_bett_stellt_den_wecker`, `nacht_in_zwanzig_sekunden` bei 120×,
  `grund_des_endes`.

### 6. Testspieler

- `testspieler.rs`, `lebt_von_seiner_arbeit`: 15 Tage ab Montag 07:00, Seeds 1 bis 3, beide Mieten voll, Lohn
  für neun Schichten, mit und ohne Gelegenheitsjobs. Die Gegenprobe `erwartungen_schlagen_an` wird ohne Stelle
  rot.
- [Vorprobe](vorprobe-2027-01-01.md), Reihe B: Seeds 1 bis 10.
- **Gilt für** einen Beginn mit heiler Heizung. Wer in der ersten Woche krank wird, braucht Sozialleistung
  (Notiz 0065, Frage 9). Erlaubt sind bis 2 € eigenes Flaschenpfand.

### 7. Pfand

- `pfand_spieler.rs`, `der_autopilot_sammelt_neben_dem_sammler`: an einem einzigen Spieltag aufheben,
  Mülleimer durchsuchen, tragen, zu Hause lagern, abgeben; jede Auszahlung gleich dem Pfandwert und gleich der
  Buchung; der NPC-Sammler verdient daneben. Seeds 1 bis 3.
- `pfand.rs`: der NPC-Sammler allein.
- Von Hand, aber im Test: `spieler.rs`, `flaschen_mit_eingaben`; `city_view`, `carry::tests`:
  `aufheben_und_mit_vorschau_ablegen`, `tasche_mit_allen_griffen`, `einlegen_in_den_muelleimer`.
- **Handprobe:** Aufheben, Tragen, Ablegen und Abgeben am Automaten klappen und fühlen sich direkt an (Peter).

### 8. Räumung und Rückweg

- `raeumung.rs`, `geraeumt_und_zurueck`: Mahnung, zweite Mahnung, Kündigung und Räumung an den Tagen 8, 14, 21
  und 28 (ab 0 gezählt), Schlaf nur in der Notunterkunft, Essen von der Tafel, Geld nur aus Gelegenheitsjobs,
  wieder ein Mietvertrag nach höchstens 28 Tagen. Ohne Sozialleistung, Stelle und Pfand. Seeds 1 bis 3.
- Vorprobe, Reihe D: Seeds 1 bis 10, zurück nach 19 oder 21 Tagen.

### 9. Kaputte Heizung

- `heizung_startwohnung.rs`, `reported_heating_is_repaired_unreported_is_not`: unter 16 °C, Erkältung
  frühestens acht Stunden später, Auftrag erst 20 Stunden nach der Meldung, Reparatur, wieder warm. Gegenprobe
  ohne Meldung: keine Reparatur. Seeds 1 bis 3.
- Repariert wird nur, was der Spieler meldet, von Hand oder im Autopilot.

### 10. Speichern und Laden

- `speicherstand.rs`: ein Test je Szenario, der an vielen Stellen speichert, lädt und bitgleich weiterrechnet;
  `every_situation` mit den schwierigen Lagen; `five_days_of_autosaves`: fünf Tage, drei bleiben, jeder lädt.
- `city_view`, `session::tests`: `autosave_je_spieltag`, `schnell_speichern_und_laden`,
  `schliessen_speichert`.
- Vorprobe, Reihe C: Seeds 1 bis 10.

### 11. Drei Spieltage von Hand

- **Offen.** Protokoll folgt in `docs/playtests/`.
- Vorarbeit: Vorprobe, Reihen A bis C; `city_view`, `act::tests::tag_mit_den_tasten`: ein Tag nur mit Tasten.
- Peter hat am 2026-12-30 schon einmal selbst gespielt (Notiz 0066). Das waren keine drei zusammenhängenden
  Tage.

### 12. Bildrate

- **Offen.** Auf dem Windows-PC mit der RTX 3060 ist nie gemessen worden. Ergebnis kommt nach
  `docs/perf/m4.md`, mit den headless Zeiten.
- Letzte Messung am Notebook (2026-12-31, Commit 15dd882, `docs/perf/m3.md`): 1-%-Tief zwischen 61,4 und 83,8,
  verlangt sind 55. Das ersetzt den PC nicht.
- **Risiko:** Danach kamen Einrichtung, Küchen und Bäder, Lampen, Tram, Möbelvarianten und lose Gegenstände
  dazu. Allein die Kulisse hat rund 731 400 Dreiecke, vor den Küchen und Bädern waren es 557 300 (Notiz 0090).
  Auf einer Grafikkarte ist davon nichts gemessen. Vor dem Spieltest messen lohnt sich also.
