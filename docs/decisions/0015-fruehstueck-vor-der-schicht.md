# 0015 – Frühstück vor der Schicht

- **Status:** angenommen
- **Datum:** 2026-12-15
- **Phase:** 1 (M1, Issue #37)
- **Ergänzt durch:** 0016 (Pausen in der Außenwelt ersetzen die Mittagspause),
  0053 (wer vor dem Wecker schon wach ist, beginnt den Morgen mit ihm)

## Kontext

Seit #32 (Notiz 0013) brechen Pendler pünktlich auf, sind dafür aber hungriger.
Der mittlere Hunger über 8 Tage (Seeds 1–3, alle 30 Minuten gemessen) sank von
41,9 auf 33,0, nach #36 (Notiz 0014) lag er bei 32,4. Vor #32 aßen Pendler an
85 % ihrer Arbeitstage zwischen 04:00 und 09:00, danach nur noch an 56 %.

Drei Gründe:

1. **Wecker im Schlafblock:** Der Wecker klingelt um Schichtbeginn minus Weg
   minus 50 Minuten. Bei einem Weg von etwa 23 Minuten ist das vor dem Beginn
   der Morgenroutine im Plan (60 Minuten vor der Schicht). Im harten
   Schlafblock kosten Bad und Essen die harte Strafe, also wartet der Pendler
   untätig.
2. **Zu wenig Zeit:** Bis zum Aufbruch (Schicht minus Weg minus 5 Minuten)
   bleiben gut 30 Minuten. Kochen dauert bis zu 30 Minuten und wird nicht mehr
   angeboten, sobald es über den Aufbruch hinaus liefe (Notiz 0013).
3. **Kein Essen bei der Arbeit:** In der Außenwelt (`work.commuter_shift`, drei
   Abschnitte von 2–4 Stunden) gibt es nichts zu essen. Bei 6 Hunger pro Stunde
   ist der Pendler mittags bei 0 und bleibt dort bis zum Abend.

## Entscheidung

- **Der Wecker beginnt die Morgenroutine.** Liegt ein Beschäftigter nach der
  Weckzeit noch im harten Schlafblock und folgt darauf die Morgenroutine,
  bewertet die Aktionswahl schon nach der Morgenroutine. Die Weckzeit ist
  Aufbruch minus 60 Minuten, also Schichtbeginn minus Weg vom aktuellen Ort
  minus `WAKE_BUFFER_TICKS`. Das Entscheidungsprotokoll zeigt dann den Block
  „Morgen“.
- **Eine Stunde für den Morgen.** `WAKE_BUFFER_TICKS` steigt von 50 auf
  65 Minuten: 5 Minuten Vorlauf und 60 Minuten für Bad und Frühstück. Der
  Puffer allein ändert nichts (Notiz 0013), zusammen mit der vorigen Regel
  verlängert er den Morgen tatsächlich.
- **Mittagspause in der Außenwelt.** `work.commuter_shift` stillt Hunger mit
  3 pro Stunde (`ChangeNeedOverTime`). Über eine Schicht von 8,5 Stunden sind
  das etwa 25 Punkte, ein Imbiss. Die Außenwelt ist abstrakt; wie dort
  gegessen wird, bildet M1 nicht ab.

## Alternativen

- **Morgenroutine im Plan je nach Weg früher beginnen lassen:** Dann müsste
  die Planerzeugung den Weg kennen. Sie hängt heute nur von Seed, ID, Tag und
  Rolle ab. Die Weckzeit in der Bewertung kennt den Weg schon.
- **Nur die Mittagspause:** Hunger 39–41, aber das Frühstück bleibt bei 53 %
  der Arbeitstage. Das verdeckt das Problem am Morgen.
- **Nur Wecker und Morgenroutine:** Frühstück wieder an 85 % der Arbeitstage,
  Hunger aber nur 37. Vor #32 kamen Pendler später los und aßen später; das
  soll nicht zurückkommen.
- **Stärkere Mittagspause (5 pro Stunde):** Hunger 49, satter als Bäcker und
  Verkäufer. Unnötig.

## Folgen

Pendler, Seeds 1–3 (in Klammern Seeds 4–6), Tage 0–7:

| Stand | Frühstück an Arbeitstagen | mittlerer Hunger |
|---|---|---|
| vor #32 | 169 (164) von 198 | 41,9 (42,2) |
| nach #36 | 111 (117) von 198 | 32,4 (32,0) |
| nur Mittagspause 5/h | 108 (104) von 198 | 41,1 (39,4) |
| nur Wecker, Puffer 65 | 169 (170) von 198 | 37,3 (36,5) |
| diese Änderung | 166 (165) von 198 | 43,8 (42,7) |

- Jeder der drei Teile ist nötig: Ohne einen davon fällt
  `commuters_have_breakfast_and_stay_fed` durch (Hunger 37,3 bis 39,3). Seit Notiz
  0016 heißt er `commuters_stay_fed` und prüft nur noch den Hunger.
- Bäcker und Verkäufer profitieren vom längeren Morgen mit. Ihr mittlerer
  Hunger über Tage 0–8 steigt von 39,4 auf 44,1 bzw. von 39,7 auf 42,3.
- Der Schlaf vor der Schicht wird 15 Minuten kürzer. Pünktlichkeit und
  Erschöpfung (#30, #32, #36) bleiben unverändert: über Seeds 1–12 und Tage
  0–8 kommen alle 1332 Schichten pünktlich an, keine ist länger als
  30 Minuten erschöpft.
- Auch Durst fällt während der Außenwelt-Schicht auf 0 (10 pro Stunde). Das
  ist nicht Teil von #37.
