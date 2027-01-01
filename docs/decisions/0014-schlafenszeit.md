# 0014 – Schlafenszeit

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 1 (M1, Issue #36, Rest von #33)
- **Ergänzt durch:** 0016 (Weckreiz), 0022 (Notdusche in der Schlafenszeit)

## Kontext

Nach #33 (PR #35) waren über Seeds 1–3 und Tage 0–8 noch 3 von 333 Schichten
länger als 30 Minuten am Stück erschöpft (Energie unter 10). Über Seeds 1–12
waren es 10 von 1332, verteilt auf Bäcker, Verkäufer und Pendler. Alle
begannen die Schicht mit 59–77 Energie.

Der Ablauf war immer derselbe:

1. Der Beschäftigte schläft direkt nach der Schicht 7–8 Stunden, etwa ab
   13:30 oder ab 18:30, im offenen Freizeitblock. Dort ist `bed.sleep` über den
   Tag `rest` erlaubt.
2. Er wacht im harten Nachtblock mit 85–100 Energie auf. `bed.sleep` bringt
   dann kaum noch etwas: Die Dringlichkeit von `energy` liegt zwischen 80 und
   100 nahe 0, und nach einem Gang zur Toilette kostet schon der Rückweg mehr.
3. Er liegt stundenlang untätig wach oder sitzt auf dem Sofa, während die
   Energie mit 4 pro Stunde sinkt.

## Entscheidung

**Schlafenszeit.** Harte Schlaf- und Nachtblöcke sind Schlafenszeit
(`BlockKind::is_bedtime`). Zusammenhängende Blöcke über Mitternacht bilden eine
Schlafenszeit, z. B. Nacht ab 22:30 und Schlaf bis 07:30.

- **Bonus:** In der Schlafenszeit bekommt jede Interaktion mit dem Tag
  `sleep` den Planbonus `PLAN_BONUS_BEDTIME` = 20, auch bei voller Energie. Er
  steht als eigener Teilscore `plan_bonus` im Entscheidungsprotokoll. Wer
  nachts aufwacht, legt sich also wieder hin. Dringendes wie die Blase gewinnt
  weiterhin.
- **Weckzeit des Plans:** Ein Schlaf, der in der Schlafenszeit beginnt, endet
  spätestens an ihrem Ende (`DayPlans::bedtime_end`). Für Beschäftigte gilt
  die frühere der beiden Zeiten: diese oder der Wecker vor der Schicht
  (Notiz 0012).
- **Bewertung:** Die Bewertung behandelt die Weckzeit wie den Wecker. Kein
  Schlaf wird angeboten, wenn man erst nach der Weckzeit ankäme. Unter 60
  Minuten bis zum Wecken gilt die harte Strafe.

Ohne die Weckzeit des Plans würde der Bonus an freien Tagen bis in den Mittag
schlafen lassen: wer um 05:00 aufwacht, legte sich erneut für 7–8 Stunden hin.

## Alternativen

- **Nur Nickerchen am Tag:** Schlaf in offenen Blöcken auf 1–2 Stunden
  begrenzen. Das verschiebt den Hauptschlaf in die Nacht. Wer aber am Tag
  mehrfach nachschläft, liegt nachts trotzdem mit hoher Energie wach. Ohne den
  Bonus bleibt das Wachliegen also; mit ihm ist die Begrenzung für #36 nicht
  nötig.
- **Schlaf endet bei voller Energie:** Das verhindert das nächtliche
  Wachliegen nicht, es macht es eher häufiger.
- **`rest` aus den Nachtblock-Tags nehmen:** Probiert in #33. Das verschob die
  Fälle nur zu anderen Agenten.

## Folgen

Gemessen über Tage 0–8, längste Erschöpfung am Stück während der Schicht:

| Seeds | Schichten | vorher > 30 min | nachher > 30 min | niedrigste Startenergie vorher → nachher |
|---|---|---|---|---|
| 1–6 | 666 | 6 | 0 | 61 → 73 |
| 7–12 | 666 | 4 | 0 | 59 → 73 |

Pünktlichkeit (#30, #32) und Mindestschlafdauer bleiben unverändert.

Mittelwerte je Rolle (Seeds 1–3, Tage 0–8, alle 30 min gemessen):

| Rolle | Schlaf h/Tag | Energie | Hunger |
|---|---|---|---|
| Bäcker | 12,0 → 13,5 | 65,8 → 68,4 | 38,4 → 38,9 |
| Verkäufer | 12,1 → 12,7 | 68,0 → 70,6 | 42,9 → 38,2 |
| Pendler | 13,3 → 13,3 | 69,3 → 70,2 | 31,6 → 30,8 |
| Rentner | 18,0 → 17,8 | 95,4 → 95,5 | 57,0 → 69,4 |
| Arbeitslos | 17,6 → 17,9 | 95,5 → 96,0 | 58,5 → 67,7 |

- Schon vor dieser Änderung schlafen Bewohner sehr lang, Rentner und
  Arbeitslose rund 18 Stunden am Tag. Grund sind 7–8 Stunden lange Schläfe im
  Freizeitblock (Tag `rest`). Das ist die Alternative „Nur Nickerchen am Tag“
  und gehört in ein eigenes Issue.
- Der Bonus ist ein fester Wert. Kommen nachts weitere Pflichten hinzu (z. B.
  Nachtschichten mit Pausen), muss er mit deren Planstrafe abgestimmt werden.
