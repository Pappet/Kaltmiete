# 0058 – Autopilot des Spielers

- **Status:** vorgeschlagen, fünfzehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-27
- **Phase:** 4 (M4, Aufgabe 4.5 Teil A, Issue #167)
- **Ergänzt:** 0050 (Der Spieler als Agent)
- **Bezug:** 0051 (Speicherstand), 0057 (Postfach)

## Kontext

Der Spieler ist ein Agent, der nichts selbst wählt (Notiz 0050). Mit dem Autopilot soll er
entscheiden wie ein Bewohner, jederzeit ein- und ausschaltbar. Bisher fragten alle
Sonderregeln nach dem Marker `PlayerControlled`. Damit war nicht zu unterscheiden, ob eine
Regel am Menschen vor dem Bildschirm hängt oder am Mieter.

**Stand:** Teil A ist fertig: Simulation, Körper in LOD 0, Szenario, Monitor und Ansicht. Offen
ist Peters Abnahme. Teil B, der Testspieler mit Arbeit, steht in Notiz 0065: Ohne Stelle bewirbt
sich der Autopilot seitdem. Was hier über ihn ohne Arbeit steht und gemessen ist, gilt, wenn es
keine offene Stelle gibt.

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
- **Getränke:** Von Hand kauft er keine (seit Notiz 0067 doch), der Autopilot schon. Schaltet er zwischen Kasse und
  letztem Schluck aus, trägt er die volle Flasche. Damit sie seine Tasche nicht für immer
  belegt (Notiz 0050), trinkt er sie zu Hause am Kühlschrank aus: `drink.finish`, nur
  `PlayerAuto`. `player_options` nennt es nur, solange er ein Getränk trägt. Das Leergut nimmt
  der Pfandautomat. Alles andere aus der Tasche wird er schon jetzt los.
- **Schlaf:** Es gilt der Weckreiz eines Bewohners. Wer von Hand schläft und schon ausgeruht oder
  hungrig ist, steht beim Einschalten gleich auf.

### Ort und Körper

- **Von Hand** hat er keinen Körper in LOD 0, der Ort folgt aus der Pose (Notiz 0050).
- **Im Autopilot** hat er immer einen, solange es LOD 0 gibt und sein Ort eine Kachel hat, egal
  wie weit der Fokus ist. Die Kamera folgt ihm, sonst spränge das Bild.
- **Einschalten:** Liegt eine Pose vor, entsteht der Körper am Fuß des Spielers (Augen minus
  1,65 m) auf dem nächsten Punkt des Netzes (`lod::promote_at`). Es zählen die Kachel seines Orts,
  die Kacheln, zu denen von dort eine Treppe führt, und der Slot, den er benutzt. Von da geht er
  wie jeder Bewohner zu Slot, Warteplatz oder Standpunkt. Ohne Pose hebt ihn `assign_lod`.
- `engage` nimmt die Pose weg, **bevor** es fragt, ob es LOD 0 gibt. Danach zählt nur `SetFocus`:
  Ohne Fokus entsteht kein Körper. Die Ansicht muss ihn also weiter senden.
- **Ausschalten:** Der Körper verschwindet im selben Tick, der Ort folgt aus der Pose.
- Am Ablauf ändert der Körper nichts, der maskierte Hash bleibt gleich.
- **Versatz** zwischen Fuß und Körper (`LodStats::max_engage_offset_mm`, räumlich): höchstens
  **495 mm** an 19.735 **begehbaren** Punkten (alle Orte im 40-cm-Raster, beide Läufe jeder
  Treppe), 998 davon über 100 mm. Der größte Wert steht an den Ecken der Außenorte, auf den
  Treppen waren es bei der Messung höchstens 385 mm. Die Tests prüfen nur die Grenze von 500 mm.
- Steckt er nach dem Aufstehen noch im Möbel und schaltet dort wieder ein, ist der Weg bis zum
  nächsten Netzpunkt weiter: am Bett 971 mm, am Sofa 431 mm. Die Kamera gleitet hin.

### Szenario und Monitor

- `player: Some((autopilot: true))` setzt den Wunsch beim Einzug, `false` lässt einen vorhandenen
  stehen. Geschrieben wird das Feld nur, wenn es an ist.
- `scenarios/autopilot_8_tage.ron`: `mini`, acht Tage, Heizung der Wohnung ab Start kaputt. Die
  Erwartungen gelten für die Bewohner, den Spieler prüft `city_headless/tests/autopilot.rs`.
- Der Monitor zeigt im Kopf des Spielers „Autopilot seit Tag 1 00:00“ oder „von Hand gesteuert“.
  Entscheidungen, Kandidatentabelle und Gantt kommen aus demselben Protokoll wie bei allen.

| Gemessen, 8 Tage | Seed 1 | Seed 2 | Seed 3 |
| --- | --- | --- | --- |
| Tasks je Tag | 16–29 | 17–31 | 16–30 |
| Hygiene, tiefster Wert (längste Zeit unter 10) | 3,5 (30 min) | 3,7 (25 min) | 3,7 (25 min) |
| Hunger, Durst, Energie, Blase, tiefster Wert | 38,9 | 35,6 | 33,1 |
| Heizung gemeldet / repariert | Tag 1 00:00 / Tag 2 09:03 | Tag 1 00:00 / Tag 2 09:20 | Tag 1 00:00 / Tag 2 09:22 |
| Einkäufe (Summe) | 32 (97,04 €) | 27 (92,13 €) | 38 (109,62 €) |
| Miete an Tag 8 | voll, pünktlich | voll, pünktlich | voll, pünktlich |

### Ansicht (`city_view/src/autopilot.rs`)

- **Umschalten:** `O` in beiden Ansichten. Zu Fuß schalten auch ein neuer Druck auf W, A, S oder D
  und `F` (bricht ab) aus; beides geht auf 1×. Pause und Fenster ohne Fokus: nichts.
- **Keine Pose:** `Clockwork` merkt sich den Wunsch. Beim Senden setzt es ihn selbst, danach liest
  es `SimWorld::autopilot()` nur nach gerechneten Ticks: In einem Bild ohne Tick liegt der Intent
  noch in der Schlange, der alte Wert schaltete ihn wieder aus. Vor `SetAutopilot` geht eine Pose
  hinaus, damit der Körper dort entsteht, wo der Spieler steht.
- **Kamera:** Solange Wunsch und Stand an sind, folgt die Figur in jedem Bild ihrem Körper aus der
  Szene. Den Versatz beim Einschalten (bis 0,5 m) holt sie in 0,25 s oder mehr auf. Weiter als
  6,75 m springt sie.
- **Szene:** Im Autopilot steht der Spieler darin wie jeder Bewohner. Sein Schild beginnt mit
  „Du“, denn er hat keinen Namen. Zu Fuß nimmt ihn `CurrentScene::take_player` nach dem
  Glätten heraus, sonst steckte die Kamera in ihm. Im Beobachter bleibt er eine Kapsel: Ein
  Outfit hängt am Geschlecht (Notiz 0054), und das hat er nicht.
- **Ausschalten:** Er steht, bis die laufende Interaktion endet. Steckt er danach in einem Kollider
  (Bett, Sofa), sucht die Ansicht den nächsten freien Punkt im selben Raum, höchstens 1,5 m weit,
  und gleitet mit 2 m/s dorthin.
- **Zeile unter der Uhr:** „Autopilot · Tätigkeit“, die Tätigkeit aus seinem Schild.
- **Postfach** (Notiz 0057): `P`, Pfeile und Eingabe wirken wie von Hand und schalten nicht aus.
  Meldet er einen Mangel selbst, sagt das keine Meldung in der Bildmitte; im Postfach steht er
  dann als gemeldet.
- **Aufnahmen:** Mit einem Szenario im Autopilot sendet `--shots` keine Pose, `fp:` zeigt dann seine
  Augen; vom Bild zählt nur der Blick.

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
  *Nachtrag:* Seit Notiz 0070 bleibt er im Viertel und der Autopilot an.

### Tagesplan ohne Rolle

Er plant nach der **Definition** der Rolle `unemployed` (`plan_role`), ohne die Rolle zu haben.
Personal und Zähler fragen nach `Role` und sehen ihn nicht. Sozialleistung gilt je Haushalt, er
bekommt sie wie von Hand (Notiz 0050). Beim Ausschalten verschwinden die Pläne; sie hängen nur an
Seed, Agent und Tag, ein erneutes Einschalten ergibt dieselben. Ein Test hält fest, dass die Rolle
weder Schichten noch Arbeitsort noch Pflichten hat.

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
- Der Körper darf auch auf einer Kachel entstehen, zu der eine Treppe führt: Der Ort folgt aus der
  Augenhöhe und wechselt auf der Treppe vor dem Fuß.
- Trifft die Pose keinen Ort, entsteht er am nächsten Punkt des letzten Orts, nicht am Standpunkt.
  Das ist der kleinere Sprung.
- `spawn_agent_with_role` und `engage` legen die ersten Pläne mit `DayPlans::from_now` an.
- Ansicht: `CurrentScene` hält den Spieler nur im Autopilot, `take_player` nimmt ihn zu Fuß heraus,
  statt eines eigenen Felds. Den Versatz beim Einschalten gleicht `autopilot.rs` aus, nicht `glide`.
- Aus Bett und Sofa tritt er nach dem Ausschalten von selbst: `walk_step` allein kommt aus einem
  Kollider nicht sicher heraus.
- Schild und Feld nennen ihn „Du“, `folge:Spieler` folgt ihm in Serien. Beides war nicht verlangt.

## Alternativen

- **Eigene AI für den Spieler:** verworfen, das Issue verlangt dieselbe wie bei Bewohnern.
- **Rolle „arbeitslos“ geben:** Er stünde in den Zählern der Bewohner und müsste sie mit jedem
  Umschalten verlieren. Es reicht, nach ihrer Definition zu planen.
- **Beim Umschalten immer abbrechen:** einfacher, kostet aber Schlaf und den Platz in der
  Schlange. Das Issue verlangt, dass die Interaktion weiterläuft.
- **Körper auch von Hand:** Ein zweiter stünde dem First-Person-Controller im Weg.
- **Autopilot ohne Getränke:** löste die volle Flasche in der Tasche, aber er entschiede dann
  nicht mehr wie ein Bewohner.

## Folgen

- Sonderregeln für den Spieler müssen sich entscheiden: `by_hand` für den Menschen am Bildschirm,
  der Marker für den Mieter.
- Was ein Task von Bewohnern in die Tasche legt, muss der Spieler von Hand loswerden. Das prüft
  `player_can_get_rid_of_what_the_autopilot_takes` am Content.
- **Tempo:** Der Autopilot selbst kennt keine Grenze. Wie schnell es im Spiel gehen darf, regelt
  der Zeitraffer (Notiz 0059).
- Über 1× zieht die Kamera dem Körper nach. Wer in diesem Augenblick ausschaltet, steht dort, wo er
  zu sehen ist. Ist das noch der vorige Raum, bricht eine eben begonnene Interaktion ab. Bei der
  Abnahme mit hohem Tempo darauf achten.
- Dass sich ohne Autopilot kein Hash ändert, ist einmal gegen den Stand davor gemessen. Ein Test
  mit festem Hash bräche bei jeder Regeländerung.
- Offen bleibt der Wohnkostenanteil: Ohne Arbeit trägt sich sein Alltag auf Dauer nicht. Arbeit und
  Testspieler: Notiz 0065.

## Tests

`player/autopilot/tests.rs` mit `tests/switching.rs`, `intents.rs`, `save/tests.rs` und
`city_save`.

- **Zwilling:** Der Spieler im Autopilot und ein echter Arbeitsloser mit gleichem Zustand und
  Zufall treffen bis nach dem ersten Zahltag (Tag 7, 20:00) dieselben Entscheidungen, mit
  denselben Task-Ereignissen, Orten und Zufallszügen aller Agenten, Haushaltsaufgaben, Waren und
  Konten. Ein zweiter Zwilling ohne Rolle, der nur `Autopilot` trägt, zeigt: Marker und
  Ressource `Player` ändern nichts.
- **Umschalten in jedem Schritt** des Haushaltseinkaufs und eines Einkaufs von Hand: im Tick vor,
  an und nach jedem Phasenwechsel und in der Mitte jeder Phase, einmal und mehrfach. Danach zwei
  Stunden weiter: Geld und Ware stimmen, `TaskEnded` und `duplicate` bleiben leer, keine Aufgabe
  in Arbeit ohne Task, kein Slot ohne Inhaber.
- Dieselbe Prüfung bei 200 zufälligen Folgen aus Umschalten, Pose, Wahl und Abbruch und beim
  Ausschalten in jedem Schritt jedes Tasks aus 14 Tagen. Voller Lauf gleich Ereignissprung.
- **Regeln einzeln:** Warten auf Personal und auf ein Objekt, Getränk nach dem Ausschalten bis zur
  leeren Tasche, neue Abbauraten im Schlaf, Wahl eines unbekannten Objekts, keine Bewertung des
  Mietvertrags.
- **Körper** (`city_headless/tests/autopilot_lod0.rs`, Raster-Navigation): Einschalten an jedem Punkt
  von oben (Grenze 500 mm) und im Bett nach dem Aufstehen (Grenze 1 m), Umschalten auf der
  Treppe, der Türschwelle, am Bett und in der Schlange. Zwei Tage mit Körper in jedem Tick: kein
  Schritt über 125 mm, kein Festhänger. Maskierter Hash jeweils gleich dem Lauf ohne Navigation.
- **Szenario:** die Tabelle oben auf den Seeds 1–3, dazu nie an einem Ort ohne Rechteck, alle
  5 Minuten geprüft; voller Lauf gleich Ereignissprung; Kette aus Speicherständen
  (`tests/speicherstand.rs`).
- **Protokoll:** Zwei Tage mit Umschalten durch Schalter, Gehen und Wahl, nachgespielt bitgleich
  (`tests/spieler.rs`).
- **Ansicht** (`city_view/src/autopilot/tests.rs`): Umschalten in Wohnung, Tür und Straße mit 60 und
  144 Hz, höchstens 5,4 cm je Bild (Grenze 0,3 m); keine Pose im Protokoll, auch in Bildern ohne
  Tick; Übernahme aus Bett, Sofa, Toilette, Herd, Schlange und Theke, danach geht er weg; dasselbe
  Weggehen von allen 247 Plätzen des Viertels (aus 105 tritt er heraus); Aufnahme mit Umschalten
  durch Tasten, nachgespielt bitgleich; Postfach öffnen und melden im Autopilot; die Zeile
  braucht auch mit der längsten Tätigkeit höchstens zwei Zeilen.
- **Monitor:** Jeder Task findet seine Entscheidung und umgekehrt, jede Wahl steht in der
  Kandidatentabelle.

## Vorläufig, Fragen an Peter

1. **Umschalten mitten im Tun.** Die laufende Interaktion und der Platz in der Schlange
   bleiben, unterwegs bricht der Task ab, danach folgt kein weiterer Schritt. Empfehlung: so.
2. **Unbezahlte Ware in der Hand beim Einschalten** geht zurück ins Regal, außer an
   der Kasse. Empfehlung: so lassen.
3. **Wohnung kündigen** darf der Autopilot nie. Empfehlung: so lassen.
4. **Ohne Arbeit** plant er wie ein Arbeitsloser, ohne die Rolle zu haben. Empfehlung: so lassen,
   bis #168 ihm eine Stelle gibt. *Nachtrag:* Mit Stelle plant er nach seinen Schichten (Notiz 0063).
5. **Aus** geht er durch Gehen, Wählen und Abbrechen, nicht durch Umsehen, Tempo, Meldung oder
   Lesen. Empfehlung: so lassen.
6. **Taste** `O` in beiden Ansichten, `P` öffnet das Postfach. Empfehlung: `O`.
7. **Beobachter:** `Tab` schaltet nichts um. Das weicht vom Projektplan ab: Dort steuert die KI
   den Spieler im Beobachtermodus immer. Empfehlung: so lassen, sonst steht man nach einem Blick
   von oben woanders. Stimmt Peter zu, ist der Projektplan nachzuführen.
8. **Blick:** Die Kamera folgt nur dem Ort, umsehen bleibt frei. Empfehlung: so lassen.
9. **Einkaufen und Tafel** wie jeder Bewohner. Empfehlung: so lassen.
10. **Angefangener Haushaltseinkauf beim Ausschalten** gilt als erledigt, wenn der Spieler noch
    bezahlt, sonst verfällt er. Empfehlung: so lassen.
11. **Geduld in der Schlange** beginnt beim Einschalten neu. Empfehlung: so lassen.
12. **Kennzahlen des Autopilot:** Geld, Schichten und kritische Stunden des Spielers stehen seit Notiz
    0065 im Report. Empfehlung: so lassen.
13. **Antwort auf eine übernommene Wahl.** Schaltet der Spieler mitten in einer eigenen Wahl ein,
    hört er ihr Ende nicht mehr. Sonst müsste der Task sich merken, wer ihn begonnen hat.
    Empfehlung: so lassen.
14. **Getränk austrinken.** Von Hand trinkt er nur aus, was der Autopilot gekauft hat, zu Hause am
    Kühlschrank. Damit könnte er Getränke auch selbst kaufen (Notiz 0046, Frage 18). Empfehlung:
    Kauf von Hand erst mit 4.15, bis dahin so lassen.
15. **Eigene Meldung des Autopilot.** Meldet er einen Mangel, erfährt der Spieler es nur im
    Postfach. Empfehlung: so lassen, eine Einblendung zu jeder Handlung störte im Zeitraffer.
