# 0058 – Autopilot des Spielers

- **Status:** vorgeschlagen, in Arbeit, zwölf Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-27
- **Phase:** 4 (M4, Aufgabe 4.5 Teil A, Issue #167)
- **Ergänzt:** 0050 (Der Spieler als Agent)
- **Bezug:** 0051 (Speicherstand), 0057 (Postfach)

## Kontext

Der Spieler ist ein Agent, der nichts selbst wählt (Notiz 0050). Mit dem Autopilot soll er
entscheiden wie ein Bewohner, jederzeit ein- und ausschaltbar. Bisher fragten alle
Sonderregeln nach dem Marker `PlayerControlled`. Damit war nicht zu unterscheiden, ob eine
Regel am Menschen vor dem Bildschirm hängt oder am Mieter.

**Stand:** Gebaut sind Zustand, Schalter und Aktionswahl. Es fehlen Haushaltsaufgaben, das
Weiterlaufen beim Umschalten, der Körper in LOD 0, der Schalter im Szenario und die Ansicht.

## Entscheidung

### Wunsch und Stand

- **Wunsch:** `SimInputs.autopilot`, aus den Intents. Er gilt auch ohne Spieler und wirkt dann
  beim nächsten Einzug. `SimWorld::autopilot()` nennt ihn, ohne lebenden Spieler `false`.
- **Stand:** Komponente `Autopilot { since }` am Spieler, `SimWorld::autopilot_since()`.
- Beide stehen im Speicherstand (alte Stände laden mit „aus“) und im Hash, dort nur, wenn sie
  an sind. Ohne Autopilot ändert sich kein Hash.
- Im Protokoll steht `"autopilot":true` oder `false`.
- Weichen beide ab, rechnet der Ereignissprung den nächsten Tick.

| Intent, in der Reihenfolge des Eingangs | Wunsch danach |
| --- | --- |
| `SetAutopilot(on)` | `on` |
| `PlayerPose` (auch unverändert), `ChooseInteraction`, `AbortInteraction`, `CompleteInteraction` | aus |
| `ReportDefect`, `MarkMessagesRead`, `SetFocus`, `SetTimeScale` | wie vorher |

- `[Pose, an]` im selben Tick: an, die Pose gibt noch den Ort. `[an, Pose]`: aus.
- `[Wahl, an]`: an, die Wahl bekommt `Rejected(AgentBusy)`. Abbruch und Abschluss verfallen.

### Reihenfolge im Tick

`apply_intents` → `release` → `follow_pose` → `engage` → `assign_lod`

- `release` schaltet aus. Bleibt der Autopilot an, verwirft es die Pose. Sonst holte
  `follow_pose` ihn in jedem Tick zurück, auch mitten auf einer Reise.
- `engage` schaltet ein, löscht die Pose und weckt ihn. Er entscheidet im selben Tick, nach
  einem Abbruch im nächsten.

### Tagesplan ohne Rolle

Er plant nach der **Definition** der Rolle `unemployed` (`plan_role`), ohne die Rolle zu haben.
Personal, Sozialleistung und Zähler fragen nach `Role` und sehen ihn nicht. Beim Ausschalten
verschwinden die Pläne; sie hängen nur an Seed, Agent und Tag, ein erneutes Einschalten ergibt
dieselben. Ein Test hält fest, dass die Rolle weder Schichten noch Arbeitsort noch Pflichten hat.

### Sonderregeln: `by_hand` oder Marker

`player::by_hand` heißt: Spieler ohne Autopilot. Diese Regeln gelten **nur von Hand**:

| Stelle | Regel |
| --- | --- |
| `ai.rs` `evaluate`, `pick_one` | keine eigene Wahl |
| `objects.rs` `check_agent_free`, `end_duty_at_block_end`, `clamp_end`; `player::auto_mode` | Modus `PlayerAuto`, kein Kürzen am Blockende |
| `needs.rs` `set_rate_modifier` | kein Wecken bei neuer Rate |
| `events.rs` | kein Ruf |
| `nav/lod.rs` `chosen` | kein Körper |
| `execution.rs` `drop_task`, `enqueue` | Ware bleibt in der Hand, eigene Geduld |
| `business.rs` `closed_for_customer`, `staff_visit_closed`, `unit_customers` | bleibt nach Ladenschluss, zählt nicht als Kunde |
| `goods.rs` `unpaid_without_task` | darf unbezahlt ohne Task tragen |
| `player/shop.rs` `is_shopping`, `player/interact.rs` `act`, `check`, `note_task_event` | Raum verlassen, 30 s Untätigkeit, Wahl und Antworten |

Diese Regeln gelten **auch im Autopilot**, hier bleibt der Marker oder die Ressource `Player`:

| Stelle | Regel und Grund |
| --- | --- |
| `satisfaction.rs` `satisfaction_tick` (`household_of_player`) | keine Zufriedenheit, keine Kündigung durch die KI: unumkehrbar, das entscheidet der Mensch |
| `player.rs` `spawn_player` | kein Wohnkostenanteil, neutrale Persönlichkeit (Notiz 0050) |
| `player/mailbox.rs`, `player/view.rs`, `player/interact.rs` `report` (`household_of_player`, `lives_at`) | Post, Mängelliste und Meldungen betreffen den Mieter |
| `player/interact.rs` `act` (Abfrage) | bearbeitet auch im Autopilot Meldungen |
| `execution.rs` `abort_task` (`is_player`) | gibt alles zurück; ein von Hand begonnenes `shop.checkout` hat keine eigene Rückgabe |
| `player.rs` `follow_pose`, `relink_player`, `player_household`; `player/shop.rs`; `player/autopilot.rs` | finden den Spieler |
| `world.rs`, `save.rs`, `save/classes.rs` | Marker in Hash und Speicherstand |
| `city_headless` `residents_of`, Geld und Sozialleistung im Report, `deposit_report.rs`; `city_monitor` `warnings.rs`, `contracts.rs` (Marker oder `SimWorld::player`, `player_household`) | nicht in Kennzahlen und Warnungen zu Bewohnern |

**Noch offen** und deshalb am Marker, bis der Haushalt dazukommt: `household.rs`
`HouseholdView::of` (`is_player_household`), `pantry_need_of` (`is_player`) und `wake_member`.

`Player` in `city_view` ist ein anderer Typ (die Figur vor der Kamera).

Ohne eigene Regel folgt außerdem:

- Bei der ersten Wahl in seiner Wohnung meldet er offene Mängel wie jeder Mieter.
- Die Haltestelle (`tram.board`) ist im Modus `Npc` nicht gesperrt, aber ohne Rolle wählt er
  sie nie.

### Zwischenstand

- **Jedes Umschalten bricht einen laufenden Task mit `PlayerAborted` ab.** Beim Einschalten
  bekommt der Spieler die Antwort noch, beim Ausschalten nicht: Er hat den Task nicht gewählt.
- Das Einschalten gibt unbezahlte Ware zurück.
- Eine Wahl, die ausschaltet, beginnt sofort, weil der Task schon weg ist. Läuft er künftig
  weiter, wird sie mit `AgentBusy` abgelehnt.
- Haushaltsaufgaben bekommt er noch keine.

### Abweichungen vom Entwurf

- Der Tagesplan entsteht in der vorhandenen Abfrage (`Role` oder `Autopilot`), nicht in einer
  zweiten.
- Im Autopilot bekommt jede Wahl `AgentBusy`, auch die eines unbekannten Objekts.
- „Es gibt einen Spieler“ fragt den `AgentIndex`: Die Ressource `Player` bleibt nach einer
  Räumung stehen.
- `spawn_agent_with_role` und `engage` legen die ersten Pläne mit `DayPlans::from_now` an.

## Tests

`player/autopilot/tests.rs`, `intents.rs`, `save/tests.rs` und `city_save`. Der wichtigste ist der
Zwilling: Der Spieler im Autopilot und ein echter Arbeitsloser mit gleichem Zustand und Zufall
treffen zwei Tage lang dieselben Entscheidungen, mit denselben Task-Ereignissen, Orten und
Zufallszügen aller Agenten. Geld und Vorrat vergleicht er nicht, und der Vorrat reicht, damit
keine Haushaltsaufgabe entsteht; `pantry_need_of` unterscheidet beide noch.

Im Fokus bekommt er im Autopilot schon einen Körper wie jeder Bewohner. Geprüft ist nur, dass er
beim Umschalten kommt und geht, noch nicht der Übergang zwischen Pose und Körper.

## Vorläufig, Fragen an Peter

1. **Umschalten mitten im Tun.** Geplant: Die laufende Interaktion und der Platz in der Schlange
   bleiben, unterwegs bricht der Task ab, danach folgt kein weiterer Schritt. Empfehlung: so.
2. **Unbezahlte Ware in der Hand beim Einschalten** geht zurück ins Regal. Empfehlung: so lassen.
3. **Wohnung kündigen** darf der Autopilot nie. Empfehlung: so lassen.
4. **Ohne Arbeit** plant er wie ein Arbeitsloser, ohne die Rolle zu haben. Empfehlung: so lassen,
   bis #168 ihm eine Stelle gibt.
5. **Aus** geht er durch Gehen, Wählen und Abbrechen, nicht durch Umsehen, Tempo, Meldung oder
   Lesen. Empfehlung: so lassen.
6. **Taste** `P` in beiden Ansichten (geplant). Empfehlung: `P`.
7. **Beobachter:** `Tab` schaltet nichts um (geplant). Empfehlung: so lassen.
8. **Blick:** Die Kamera folgt nur dem Ort, umsehen bleibt frei (geplant). Empfehlung: so lassen.
9. **Einkaufen und Tafel** wie jeder Bewohner. Empfehlung: so lassen.
10. **Angefangener Haushaltseinkauf beim Ausschalten** gilt als erledigt, wenn der Spieler noch
    bezahlt, sonst verfällt er (geplant). Empfehlung: so lassen.
11. **Geduld in der Schlange** beginnt beim Einschalten neu (geplant). Empfehlung: so lassen.
12. **Kennzahlen des Autopilot** gibt es noch nicht, sie kommen mit dem Testspieler (Teil B).
    Empfehlung: so lassen.
