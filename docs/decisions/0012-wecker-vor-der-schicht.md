# 0012 – Wecker vor der Schicht

- **Status:** vorgeschlagen
- **Datum:** 2026-12-14
- **Phase:** 1 (M1, Issue #30)
- **Ergänzt durch:** 0013 (Aufbruch zur Schicht: Puffer 50 min, Schichtgrenze
  am Aufbruch als Ausschluss statt Strafe), 0014 (Schlafenszeit: Weckzeit des
  Plans als zweiter Wecker), 0015 (Puffer 65 min, mit dem Wecker beginnt die
  Morgenroutine)

## Kontext

Im bevölkerten Mini-Viertel (Notiz 0011) kamen Beschäftigte ab dem zweiten Tag
systematisch zu spät. Gemessen wurde über Seeds 1–3 und Tage 1–8, in Minuten
zwischen dem Beginn des Arbeitsblocks und dem Aufbruch zur ersten
Pflicht-Interaktion:

| Rolle | Median | p90 | Max | > 15 min |
|---|---|---|---|---|
| Bäcker | 42 | 199 | 319 | 33 von 48 |
| Verkäufer | 24 | 173 | 390 | 24 von 42 |
| Pendler | 210 | 360 | 400 | 182 von 198 |

Die Traces zeigten zwei Ursachen:

1. **Schlaf hat eine feste Dauer** (`Range(Hours(7), Hours(8))`). Wer früh ins
   Bett geht, wacht gegen 04:00 im harten Schlafblock auf und schläft dort noch
   einmal 7–8 h, also bis in den Vormittag. Den Tag `rest` aus `bed.sleep` zu
   streichen hilft nicht: Der schädliche Schlaf liegt im Schlafblock, in dem
   `sleep` ohnehin erlaubt ist.
2. **Lange Freizeit kurz vor Schichtbeginn.** Wer pünktlich aufsteht, setzt
   sich zwei Minuten vor Beginn des Arbeitsblocks noch für eine Stunde vor den
   Fernseher (`tv.watch`). Der Pflichtdruck zählt erst im Arbeitsblock
   (Notiz 0007), die weiche Morgenroutine kostet nur 20 Punkte. Laufende
   Interaktionen werden nicht unterbrochen.

Mit nur dem Wecker aus Punkt 1 lag das Maximum noch bei 67 Minuten. 51 von 52
Aufbrüchen über 30 Minuten gingen auf `tv.watch` zurück.

## Entscheidung

**Wecker (Vertragsfeld).** `Interaction` bekommt das Feld
`ends_before_work: bool` (Standard `false`), gesetzt bei `bed.sleep`. Startet
ein NPC eine solche Interaktion, endet sie spätestens zur Weckzeit:

```
Weckzeit = nächster Schichtbeginn − Weg vom Objekt zum Arbeitsplatz − 30 min
ends_at  = min(gezogenes Ende, max(Weckzeit, now + 1))
```

- *Nächster Schichtbeginn* (`DayPlans::next_shift_start`) ist der früheste
  Start eines harten Arbeitsblocks nach `now` in den beiden vorhandenen Plänen.
  Der Plan für morgen entsteht gegen 04:00 des Vortags, also ist er beim
  Schlafengehen immer da. Ein Arbeitsblock um 00:00, der an einen harten
  Arbeitsblock des Vortags anschließt, ist kein neuer Schichtbeginn.
- Ohne Rolle, Arbeitsplatz, Weg oder kommende Schicht gibt es keinen Wecker.
  Das betrifft Rentner, Arbeitslose, Last-Agenten und den Spieler; der Spieler
  ist ohnehin ausgenommen.
- Die Dauer wird weiter aus dem `AgentRng` gezogen; der Wecker kürzt danach.
  Der Zufallsstrom ändert sich also nicht. Eine vorgegebene Dauer (nur Tests)
  wird ebenfalls gekürzt.
- Der Puffer `WAKE_BUFFER_TICKS` (30 min) lässt Zeit für Bad und Frühstück.

**Ein gekürzter Schlaf ist ein frühes Ende, kein Vertragsbruch.** Die
Vertragsdauer bleibt die Dauer, die ohne Wecker gilt. `bed.sleep` ist mit
`Priority(70)` ohnehin unterbrechbar gedacht. Der Wecker ist die erste,
datengetriebene Form dieser Unterbrechung: Er steht vorab fest, deshalb gibt es
keinen Abbruch während der Interaktion und kein neues Ereignis im Zeitplan.

**Schichtgrenze in der Bewertung.** In `score_interaction` gilt als Verstoß
gegen den harten Arbeitsblock (Strafe `plan_penalty_hard`, seit Notiz 0048 in
`balance.ron`, Abschnitt `decision`), was über den nächsten Schichtbeginn hinaus laufen könnte: `now + Weg + Höchstdauer >
Schichtbeginn`. Ausgenommen sind:

- Pflicht-Interaktionen der eigenen Rolle;
- Interaktionen mit Wecker. Sie zählen erst als Verstoß, wenn nach der Ankunft
  weniger als `MIN_ALARM_WINDOW_TICKS` (60 min) bis zum Wecken blieben. So
  legt sich niemand für 15 Minuten ins Bett.

Wer erst nach der Weckzeit ankäme, bekommt eine Interaktion mit Wecker gar
nicht angeboten. Die Strafe allein reichte nicht: Bei Energie nahe 0 bringt
`bed.sleep` rund 100 Punkte, also auch nach Abzug von 60 noch genug. Ohne
Ausschluss würde ein erschöpfter NPC bis Schichtbeginn jeden zweiten Tick für
einen Tick schlafen (`now + 1`). Der Test `no_sleep_offered_after_the_alarm`
sichert das ab; die Klemme auf `now + 1` bleibt nur als Absicherung.

Die Weckzeit in der Bewertung rechnet mit demselben Weg vom Ort des Objekts zum
Arbeitsplatz wie der Start der Interaktion. Sie wird je Ort nur berechnet, wenn
dort ein Objekt eine Interaktion mit Wecker anbietet; so kostet die Bewertung
keine zusätzlichen Wegsuchen für Läden, Bäder und Wohnzimmer.

## Alternativen

- **`rest` aus `bed.sleep` streichen** (Vorschlag im Issue): löst Ursache 1
  nicht, siehe oben. Nickerchen am Nachmittag bleiben erlaubt; sie enden jetzt
  ebenfalls am Wecker, falls noch eine Schicht folgt.
- **Schlafdauer am Ende des Schlafblocks kappen:** Der Schlafblock endet je
  nach Rolle weit vor oder nach dem nötigen Aufbruch, und Rentner haben keinen
  Grund aufzustehen. Die Schicht ist der eigentliche Zwang.
- **Laufende Interaktionen bei Pflichtdruck unterbrechen** (`Priority`
  auswerten): Das ist der allgemeine Weg und kommt später. Es berührt Vertrag,
  Ausführung und Zeitplan (neue Abbruchereignisse) und ist für M1 zu groß.
- **Pflichtdruck schon vor dem Arbeitsblock zählen:** Das würde auch die
  fehlende Vorlaufzeit der Pendler lösen, siehe Folgen. Es ändert aber die
  Aktionswahl aller Beschäftigten und gehört in eine eigene Aufgabe.
- **Feste Dauer per Content kürzen** (z. B. 6–7 h): verschiebt das Problem nur.

## Folgen

- Messung nach der Änderung (gleiche Seeds und Tage, dazu Tag 0):

  | Rolle | Median | p90 | Max | > 15 min |
  |---|---|---|---|---|
  | Bäcker | 0 | 0 | 0 | 0 von 54 |
  | Verkäufer | 0 | 0 | 7 | 0 von 48 |
  | Pendler | 0 | 0 | 23 | 3 von 231 |

  Jeder Bewohner erreicht an jedem Tag mindestens 81 Energie, und kein Schlaf
  ist kürzer als 30 Minuten. Der Test
  `employees_reach_their_shift_and_still_sleep` sichert das über Seeds 1–3 und
  Tage 0–7 ab (Montag bis Montag, mit dem Sonntagsdienst der Bäcker). Er prüft
  „Aufbruch höchstens 30 min nach Schichtbeginn“, „Tagesmaximum der Energie
  mindestens 60“ und „kein Schlaf unter 30 min“.
- **Gelöst in #32 (Notiz 0013): Vorlaufzeit.** Pflichtdruck zählte erst im
  Arbeitsblock (Notiz 0007). Wer einen Weg hatte, brach deshalb frühestens zu
  Schichtbeginn auf und kam um die Wegzeit zu spät; bei Pendlern waren das etwa
  25 Minuten.
- **Bäcker-Energie (#33):** `oven.bake` kostete so viel Energie, dass Bäcker
  gegen Schichtende jeden Tag bei 0 ankamen, auch ausgeschlafen; Verkäufer mit
  `counter.serve` ebenso. Seit #33 kosten beide weniger (−3 und −1). Wer früh
  schlief, wachte nachts auf und legte sich nicht wieder hin, weil Schlaf bei
  hoher Energie kaum Punkte bringt. **Gelöst in #36 (Notiz 0014).**
- Die Schichtgrenze kann Beschäftigte kurz vor der Schicht untätig lassen, wenn
  nichts Kurzes mehr passt. Das ist gewollt.
- Der Wecker gilt nur für NPCs. Für den Spieler entscheidet später die
  Spielsteuerung.
