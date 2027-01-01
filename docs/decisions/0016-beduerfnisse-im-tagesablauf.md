# 0016 – Bedürfnisse im Tagesablauf

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 1 (M1, Voraussetzung für #14)
- **Ergänzt durch:** 0025 (Personalessen `staff.meal` im harten Arbeitsblock,
  zählt am Arbeitsort als Schichtzeit), 0022 (`bed.sleep` weckt auch bei Hygiene
  unter 10), 0026 (Schichtverlängerung bis zur
  leeren Schlange), 0032 (Hungerfalle: Weckreiz ohne Ausweg, nicht
  geändert)

## Kontext

Der Szenario-Runner (#14) prüft die feste Szenario-Erwartung aus dem
Projektplan: Niemand liegt länger als zwei Spielstunden unter 10 bei Hunger,
Durst, Energie oder Blase. Im Mini-Viertel (Seed 1, 7 Tage) gab es mit #36 und
#37 noch 334 Verstöße. Zugeordnet nach dem Task, der zum Zeitpunkt des
Verstoßes lief:

| Ursache | Verstöße |
|---|---|
| Schlaf (`bed.sleep`) im Schlaf- oder Nachtblock | 209 |
| Schlaf im Freizeit- oder Abendessenblock | 64 |
| Pendelschicht (`work.commuter_shift`) | 21 |
| Sonstiges, meist auf dem Weg zum Essen oder Trinken | 40 |

Gründe:

1. **Schlaf ist eine Falle.** Im Schlaf sinken alle Bedürfnisse mit voller
   Rate weiter, also Durst 10, Blase 8 und Hunger 6 pro Stunde. Laufende
   Interaktionen werden in M1 nicht unterbrochen (Notiz 0012), also schläft ein
   Bewohner mit Blase 0 stundenlang weiter.
2. **Nachts ist nichts erlaubt.** Im Schlafblock waren nur Interaktionen mit
   dem Tag `sleep` erlaubt, im Nachtblock dazu nur Ruhe, Toilette und Bad.
   Wasser trinken und Essen kosteten die harte Strafe.
3. **Arbeit ohne Pause.** Im Arbeitsblock waren nur Pflichten erlaubt, auch
   kein Glas Wasser.
4. **Die Pendelschicht überzieht.** Ein Abschnitt der Pendelschicht dauert
   2–4 Stunden. Beginnt er kurz vor Feierabend, endet er bis zu drei Stunden
   nach Schichtende. In der Außenwelt gibt es weder Wasser noch Toilette.

## Entscheidung

- **Weckreiz:** Interaktionen bekommen das Content-Feld `wake_below`. Bei
  NPCs endet die Interaktion, bevor eines dieser Bedürfnisse unter den
  angegebenen Wert fiele. Die Zeit dafür wird beim Start aus den Netto-Raten
  berechnet, wie der Wecker, und ist damit deterministisch und im Fast Path
  identisch. Die Bewertung behandelt sie wie den Wecker:
  - Wer schon darunter liegt, bekommt keinen Schlaf angeboten.
  - Unter 60 Minuten bis zum Wecken gilt die harte Strafe.

  `bed.sleep` weckt bei Hunger, Durst oder Blase unter 15.
  *Nachtrag:* Ohne Essen zu Hause wird „wer schon darunter liegt, bekommt
  keinen Schlaf“ zur Falle (#105, Notiz 0032). Der Bewohner bleibt dann
  ohne Schlaf und ohne Essen, und die Energie fällt über Tage. Die Regel
  bleibt unverändert.
  - Die Ausnahme „kein Schlaf ohne Ausweg“ (Entwurf #105, 2A) war
    entworfen: Weckreiz bei Hunger nur, wenn es einen Ausweg gibt.
  - Gebaut wurde sie nicht. Nach dem Samstagsfix und dem Wocheneinkauf
    aus #105 trat der Fall in keinem Messlauf mehr auf, weder in 14 noch
    in 28 Tagen.
  - Das Folge-Issue „kein Schlaf ohne Ausweg“ (#108) ist seit 2027-01-01 als
    überholt geschlossen. Tritt der Fall wieder auf, z. B. mit Ausfällen von Herd
    oder Kühlschrank (#54), kommt ein neues Issue.
- **Langsamer Stoffwechsel im Schlaf:** `bed.sleep` gleicht einen Teil des
  Abbaus aus (Durst +7, Hunger +4, Blase +5 pro Stunde). Netto verliert ein
  Schlafender 3, 2 und 3 pro Stunde. Eine Nacht kostet damit gut 20 Punkte
  statt 50 bis 80.
- **Nachts aufs Klo:** Schlafblock (`sleep`, `bladder`, `thirst`, `eat`) und
  Nachtblock (zusätzlich `rest`, `hygiene`) erlauben Toilette, Wasser und
  Essen. Der Tag `thirst` trägt nur `faucet.drink`. Frühstück beim Bäcker
  (`drink`) bleibt also nachts und während der Arbeit eine Planabweichung.
- **Pausen bei der Arbeit:** Arbeitsblöcke erlauben `bladder` und `thirst`,
  Essen weiterhin nicht.
  *Nachtrag:* Seit Notiz 0025 (#49, Entscheidungen E1 und E2) erlauben sie
  auch das Personalessen im Personalraum (`staff.meal`); es zählt am eigenen
  Arbeitsort als Schichtzeit. Anderes Essen (`eat`) bleibt ausgeschlossen.
- **Feierabend:** Eine Pflicht, die im harten Arbeitsblock beginnt, endet
  spätestens mit ihm (nur NPCs).
  *Nachtrag:* Seit Notiz 0026 (#51) wird Personal eines Betriebs ab dem
  letzten Einlass gehalten, solange Kundschaft im Laden, in der Schlange oder
  an der Kasse ist: Das Ende des Arbeitsblocks im lebenden Tagesplan rückt
  mit, bei der Freigabe kommen die Folgeblöcke des erzeugten Plans zurück.
  `ShiftAttendance` misst die Verlängerung nicht mit.
- **Pausen in der Außenwelt:** `work.commuter_shift` hält Hunger, Durst und
  Blase etwa auf ihrem Stand (+6, +10, +8 pro Stunde, gleich dem Abbau). Die
  Mittagspause aus Notiz 0015 (Hunger +3) geht darin auf.

## Alternativen

- **Schwelle der Erwartung anheben oder Schlaf ausnehmen:** Damit würde der
  Test an das Verhalten angepasst statt umgekehrt. Verworfen.
- **Laufende Interaktionen unterbrechen:** bleibt der allgemeine Weg (Notiz
  0012). Der Weckreiz deckt den häufigsten Fall, den Schlaf, ohne
  Unterbrechungslogik ab.
- **Personaltoilette und Wasser im Kiosk:** Probiert. Für die Erwartung über
  Seeds 1–12 war das nicht nötig, also bleibt das Viertel unverändert.
  Verkäufer gehen zum Trinken nach Hause.
  *Nachtrag:* Seit #115 (Notiz 0039, von Peter am 2026-12-21 festgelegt) stehen Wasserhahn und
  Toilette im Kiosk-Lager. Mit den längeren Wegen nach Haus B fiel die
  Schichtzeit der Verkäufer auf 88–90 % und verletzte auf 9 von 144 Läufen
  (Seeds 1–36) die Schwelle 90 %. Die Schwelle und die Wertung des
  Personalessens (Notiz 0025, E2) bleiben unverändert.

## Folgen

- Szenario „Mini-Viertel, 7 Tage“ ohne Verstoß für die Seeds 1–12.
  `nobody_stays_critical_for_two_hours` prüft die Erwartung für die Seeds 1–3
  in `city_sim`. Jeder Teil außer der Kiosk-Ausstattung ist nötig: Ohne Teil
  fällt der Test durch.
  *Nachtrag:* Seit Notiz 0025 (#49) prüft er die Seeds 1–12.
- Pünktlichkeit und Erschöpfung (#30, #32, #36) bleiben grün. Über Seeds 1–12
  und Tage 0–8 kommen 1332 Schichten pünktlich an, keine ist länger als
  30 Minuten erschöpft.
- Bewohner sind deutlich satter. Mittlerer Hunger über Tage 0–8, Seeds 1–3:
  - Pendler 43,8 → 77,2
  - Bäcker 44,1 → 67,8
  - Verkäufer 42,3 → 66,3
  - Rentner 69 → 84

  Pendler wachen satt auf und frühstücken seltener. Der Test zu #37 prüft
  deshalb nur noch den mittleren Hunger. Dass die Morgenroutine mit dem
  Wecker beginnt, prüft `alarm_starts_the_morning_routine`.
- Rentner und Arbeitslose schlafen weiterhin rund 18 Stunden am Tag, in langen
  Schläfen im Freizeitblock (Notiz 0014). Das bleibt ein eigenes Thema.
- Die Abbauraten und Ausgleiche sind Startwerte. Mit dem Balancing-Profil
  (`balance.ron`) gehören sie dorthin.
