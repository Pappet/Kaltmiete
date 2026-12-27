# 0058 – Autopilot des Spielers

- **Status:** vorgeschlagen, in Arbeit, dreizehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-27
- **Phase:** 4 (M4, Aufgabe 4.5 Teil A, Issue #167)
- **Ergänzt:** 0050 (Der Spieler als Agent)
- **Bezug:** 0051 (Speicherstand), 0057 (Postfach)

## Kontext

Der Spieler ist ein Agent, der nichts selbst wählt (Notiz 0050). Mit dem Autopilot soll er
entscheiden wie ein Bewohner, jederzeit ein- und ausschaltbar. Bisher fragten alle
Sonderregeln nach dem Marker `PlayerControlled`. Damit war nicht zu unterscheiden, ob eine
Regel am Menschen vor dem Bildschirm hängt oder am Mieter.

**Stand:** Gebaut sind Zustand, Schalter, Aktionswahl, Haushaltsaufgaben und das Umschalten
mitten im Tun, alles in LOD 2. Es fehlen der Übergang zum Körper in LOD 0, der Schalter im
Szenario und die Ansicht.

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

### Umschalten mitten im Tun

| Er … | Aus | An |
| --- | --- | --- |
| nutzt ein Objekt oder wartet dort auf Personal | läuft bis zum Ende des Schritts, danach endet der Task | läuft weiter |
| nimmt von Hand Ware (einzelne Wahl) | – | bricht ab |
| steht an der Kasse an | behält Platz und Ware, bezahlt noch selbst | behält Platz und Ware |
| steht für etwas an, das es von Hand nicht gibt | bricht ab | – |
| ist unterwegs oder wartet auf ein Objekt | bricht ab, er bleibt stehen | – |
| steht untätig da | – | wählt im selben Tick |

- **Aus:** Der Abbruch läuft noch als Autopilot, der Spieler bekommt keine Antwort. Wie ein
  Schritt endet, der weiterläuft, hört er. Eine Wahl wird solange mit `AgentBusy` abgelehnt,
  ein Abbruch wirkt. Der Task endet in `execution::finish_interaction`.
- **An:** Eine Wahl, die weiterläuft, gehört ab jetzt dem Autopilot. Auf ihr `Started` folgt
  dann weder `Finished` noch `Aborted`, und durch den Weckreiz kann sie vor dem genannten
  `ends_at` enden. Die Ansicht darf nach dem Einschalten nicht darauf warten.
- **Unbezahlte Ware:** Beim Einschalten geht sie zurück, außer er steht an der Kasse an oder
  bezahlt gerade. Beim Ausschalten bleibt sie in der Hand, wenn der Schritt weiterläuft; bricht
  der Task ab, geht sie zurück.
- Eine einzelne Wahl trägt keine Rückgabe. Liefe das Nehmen nach dem Einschalten weiter, bliebe
  die Ware ohne Zahlung in der Hand. Deshalb bricht es ab.
- Liegt die letzte Pose vor dem Einschalten in einem anderen Raum, bricht der Task ab wie von
  Hand.
- **Geduld:** Sie beginnt in der Schlange beim Einschalten neu. Beim Ausschalten zählt wieder die
  Untätigkeit, ab dem Umschalten. `renew_patience` setzt Phase, erwartetes Ende und Eintrag in
  der Schlange und weckt ihn für diesen Tick, `advance_queued` plant dann die Grenze.
- **Schlaf:** Es gilt der Weckreiz eines Bewohners. Wer von Hand schläft und schon ausgeruht oder
  hungrig ist, steht beim Einschalten gleich auf.

### Haushaltsaufgaben

- Von Hand bekommt der Haushalt des Spielers keine (Notiz 0050), im Autopilot wie jeder.
- **An:** Verteilt wird um 04:00. Danach legt `household::resume` den heutigen Datensatz an,
  damit der spontane Bedarf nicht bis morgen wartet. Gibt es ihn schon, bleibt gezählt, was
  heute erledigt ist, und nichts ist mehr gesperrt.
- **Aus:** Die Aufgabe verfällt (`NoOneAvailable`). Läuft ihr Task noch weiter, bleibt sie in
  Arbeit, bis er bezahlt oder endet; dann ist sie erledigt oder verfallen.
- Er kauft wie andere auf Vorrat, von Hand nimmt er ein Stück je Wahl.
- Die Zähler der Aufgaben im Report enthalten seinen Haushalt.

### Fremde Orte, Räumung, Mängel

- Schaltet er in einer fremden Wohnung, einem Lager oder einem geschlossenen Laden ein, geht er
  binnen Minuten hinaus. Dafür gibt es keine Regel: Er wählt dort nichts, was ihm nicht zusteht,
  und zu Hause findet er immer etwas. Aus dem geschlossenen Laden schickt ihn `shop.leave`.
- Bei der Räumung verschwindet er wie jeder Bewohner. Der Wunsch bleibt stehen, der Stand nicht.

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
| `household.rs` `HouseholdView::of` (`household_by_hand`), `pantry_need_of`, `wake_member` | keine Haushaltsaufgabe, ein Stück je Wahl, kein Wecken dafür |
| `execution.rs` `finish_interaction` | nach dem Schritt geht nichts von allein weiter |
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

`Player` in `city_view` ist ein anderer Typ (die Figur vor der Kamera).

Ohne eigene Regel folgt außerdem:

- Bei der ersten Wahl in seiner Wohnung meldet er offene Mängel wie jeder Mieter.
- Die Haltestelle (`tram.board`) ist im Modus `Npc` nicht gesperrt, aber ohne Rolle wählt er
  sie nie.

### Abweichungen vom Entwurf

- Der Tagesplan entsteht in der vorhandenen Abfrage (`Role` oder `Autopilot`), nicht in einer
  zweiten.
- Im Autopilot bekommt jede Wahl `AgentBusy`, auch die eines unbekannten Objekts.
- „Es gibt einen Spieler“ fragt den `AgentIndex`: Die Ressource `Player` bleibt nach einer
  Räumung stehen.
- `household_by_hand` fragt nur nach `Autopilot`, nicht nach dem Marker.
- `renew_patience` weckt für jetzt statt zur Grenze: Eine Weckung zur Grenze löschte die schon
  geplante, mit der der Vorderste bedient wird.
- Der Abbruch nach einer Pose in einem anderen Raum steht in `engage`. `player::act` prüft sie
  erst später im Tick, da ist er schon im Autopilot.
- „Jede begonnene Wahl endet mit `Finished` oder `Aborted`“ gilt nicht mehr, wenn der Autopilot
  sie übernimmt. Der Entwurf legte dazu nichts fest.
- Beim Einschalten im Schlaf kommt nur der Weckreiz dazu, nicht die planmäßige Weckzeit.
- `spawn_agent_with_role` und `engage` legen die ersten Pläne mit `DayPlans::from_now` an.

## Tests

`player/autopilot/tests.rs` mit `tests/switching.rs`, `intents.rs`, `save/tests.rs` und
`city_save`.

- **Zwilling:** Der Spieler im Autopilot und ein echter Arbeitsloser mit gleichem Zustand und
  Zufall treffen bis vor den ersten Zahltag (Tag 7, 08:00) dieselben Entscheidungen, mit
  denselben Task-Ereignissen, Orten und Zufallszügen aller Agenten, Haushaltsaufgaben, Waren und
  Konten. Ab dem Zahltag bekommt der Arbeitslose Sozialleistung, der Spieler ohne `Role` nicht.
  Über den Zahltag hinaus (Tag 7, 20:00) vergleicht der zweite Zwilling deshalb mit einem
  Bewohner ohne Rolle, der nur `Autopilot` trägt. Marker und Ressource `Player` ändern nichts.
- **Umschalten in jedem Schritt** des Haushaltseinkaufs und eines Einkaufs von Hand: im Tick vor,
  an und nach jedem Phasenwechsel und in der Mitte jeder Phase, einmal und mehrfach. Danach zwei
  Stunden weiter: Geld und Ware stimmen, `TaskEnded` und `duplicate` bleiben leer, keine Aufgabe
  in Arbeit ohne Task, kein Slot ohne Inhaber.
- Dieselbe Prüfung bei 200 zufälligen Folgen aus Umschalten, Pose, Wahl und Abbruch und beim
  Ausschalten in jedem Schritt jedes Tasks aus 14 Tagen. Voller Lauf gleich Ereignissprung.

Im Fokus bekommt er im Autopilot schon einen Körper wie jeder Bewohner. Geprüft ist nur, dass er
beim Umschalten kommt und geht, noch nicht der Übergang zwischen Pose und Körper.

## Vorläufig, Fragen an Peter

1. **Umschalten mitten im Tun.** Die laufende Interaktion und der Platz in der Schlange
   bleiben, unterwegs bricht der Task ab, danach folgt kein weiterer Schritt. Empfehlung: so.
2. **Unbezahlte Ware in der Hand beim Einschalten** geht zurück ins Regal, außer an
   der Kasse. Empfehlung: so lassen.
3. **Wohnung kündigen** darf der Autopilot nie. Empfehlung: so lassen.
4. **Ohne Arbeit** plant er wie ein Arbeitsloser, ohne die Rolle zu haben. Empfehlung: so lassen,
   bis #168 ihm eine Stelle gibt.
5. **Aus** geht er durch Gehen, Wählen und Abbrechen, nicht durch Umsehen, Tempo, Meldung oder
   Lesen. Empfehlung: so lassen.
6. **Taste** `O` in beiden Ansichten (geplant), `P` öffnet das Postfach. Empfehlung: `O`.
7. **Beobachter:** `Tab` schaltet nichts um (geplant). Empfehlung: so lassen.
8. **Blick:** Die Kamera folgt nur dem Ort, umsehen bleibt frei (geplant). Empfehlung: so lassen.
9. **Einkaufen und Tafel** wie jeder Bewohner. Empfehlung: so lassen.
10. **Angefangener Haushaltseinkauf beim Ausschalten** gilt als erledigt, wenn der Spieler noch
    bezahlt, sonst verfällt er. Empfehlung: so lassen.
11. **Geduld in der Schlange** beginnt beim Einschalten neu. Empfehlung: so lassen.
12. **Kennzahlen des Autopilot** gibt es noch nicht, sie kommen mit dem Testspieler (Teil B).
    Empfehlung: so lassen.
13. **Antwort auf eine übernommene Wahl.** Schaltet der Spieler mitten in einer eigenen Wahl ein,
    hört er ihr Ende nicht mehr. Sonst müsste der Task sich merken, wer ihn begonnen hat.
    Empfehlung: so lassen.
