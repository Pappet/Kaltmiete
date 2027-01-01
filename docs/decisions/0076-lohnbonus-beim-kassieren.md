# 0076 – Lohnbonus fürs Kassieren in der Schicht

- **Status:** vorgeschlagen, zwei Punkte festgelegt, acht vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-31
- **Phase:** 4 (M4, Aufgabe 4.7, Issue #169, Teil B)
- **Ergänzt:** 0045 (Status-Effekte), 0061 (Kassieren), 0063 (Feste Stelle)
- **Bezug:** 0051 (Speicherstand), 0058 (Autopilot), 0066 (Kassieren ohne Zeitlimit)

## Kontext

In der Schicht als Aushilfe kann der Spieler schon kassieren, je Kunde selbst oder mit `K` (Notizen
0061 und 0063). Die Qualität bewirkt aber nichts. Teil B von #169 macht daraus einen kleinen Bonus
auf den Lohn. Seit Notiz 0066 hat das Kassieren kein Zeitlimit (festgelegt von Peter, 2026-12-30). Die
Zeitgrenzen im Issue gelten damit nicht mehr, und auch der Bonus darf nicht am Tempo hängen.

## Entscheidung

### Was ein Kunde zählt

| Kunde | zählt als |
| --- | --- |
| selbst kassiert | Qualität aus dem Wechselgeld (1,0 / 0,8 / 0,6), mal Status-Effekte, mindestens 0,5 |
| mit `K`, im Beobachter, bei höherem Tempo oder im Autopilot | 0,5 |
| abgebrochen, oder das Geld der Kundin reichte nicht | gar nicht |

- Gezählt wird, wenn die Bezahlung **gebucht** ist, und nur in der laufenden Schicht an einer Kasse des
  eigenen Betriebs. Der Vorlauf, der letzte Kunde nach Schichtende und die Kasse aus dem Szenario
  zählen nicht.
- **Status-Effekte:** `work_quality` aus `status_effects.ron` wirkt jetzt hier: Erkältung −30 %,
  Erschöpfung −40 %, beide nacheinander gerechnet. Es gilt, was beim Ende der Bezahlung läuft. Wie
  stark die Erkältung ist, ändert daran nichts. Die Arbeit der Bewohner hat weiter keine Qualität.
- Unter 0,5 fällt kein Kunde. Selbst zu kassieren ist also nie schlechter als `K`, auch krank nicht.

### Der Bonus

**Festgelegt (Peter, 2026-12-31):** Der Lohnbonus beim Kassieren bleibt wie in #292: bis 10 %, kein Abzug,
mit `K` oder Autopilot kein Bonus.

- **Mittelwert der Schicht:** Bei 0,5 gibt es nichts, bei 1,0 `bonus_percent` der offenen Stelle (10 %), dazwischen
  gleichmäßig. Einen Abzug gibt es nicht.
- Er kommt auf den Lohn **dieser** Schicht, auf den Cent gerundet: Eine volle Schicht bringt 53,00 € bis
  58,30 €. Wer nur die halbe Zeit da war, bekommt den Bonus auf den halben Lohn.
- **Kein Tempo:** Weder die Zeit je Kunde noch die Zahl der Kunden zählt.
- Überwiesen wird er montags zusammen mit dem Lohn, vom Konto der Bäckerei. Auch bei einer Kündigung
  mitten in der Schicht bleibt er.
- **Gebucht wird an der Kasse immer der Preis,** gleich bei welcher Qualität.

### Anzeige

Keine neue dauernde Anzeige. Wartet er an der Kasse auf Kundschaft, steht im Kasten „3 bedient · Bonus
bisher 8,5 %“, dazu bei Erkältung oder Erschöpfung „Krank oder erschöpft: Qualität höchstens 70 %“. Das
Ergebnis je Kunde nennt die Qualität, die zählt. Zum Feierabend steht der Bonus in einer eigenen Zeile.
Neue Tasten gibt es nicht.

### Zustand

`Shift` bekommt `served` (Kunden) und `quality` (Summe in Promille). Alte Stände laden ohne beides und
beginnen bei null. Im Hash stehen sie erst ab dem ersten Kunden. Ohne Spieler ändert sich kein Hash
(Seed 1, `--check-determinism --days 3`, mit und ohne `--nav grid`).

## Alternativen

- **Bonus je Kunde:** verworfen. Dann lohnte sich Eile, und genau das soll seit Notiz 0066 nicht sein.
- **Nur selbst kassierte Kunden mitteln:** verworfen. Ein einziger richtiger Kunde und danach der
  Autopilot gäben den vollen Bonus.
- **Status-Effekte auch auf automatische Kunden:** verworfen. Das wäre ein Abzug dafür, krank zu
  arbeiten, und der Mittelwert der eigenen Kunden litte darunter.
- **Abzug für Fehler:** verworfen, das Issue schlägt keinen vor.
- **Eigenes Konto oder eigene Nachricht für den Bonus:** verworfen, er ist Lohn.

## Folgen

- **Deckung:** `walk_in_covers_wages_and_goods` rechnet weiter ohne den Bonus. Mit dem höchsten (26,50 € je
  Woche) und ohne die Marge aus dem Verkauf an die Bewohner fehlten der Bäckerei 13,50 € je Woche. Mehr
  Laufkundschaft änderte jeden Hash ohne Spieler. Gemessen reicht es: Über acht Wochen mit Aushilfe im
  Autopilot (Seed 1, ohne Bonus) wächst ihr Konto von 5000 € auf 6312,90 €, in jeder Woche um mindestens
  132,60 €.
- Ein Betrieb ohne `bonus_percent` zahlt keinen Bonus.

### Geprüft durch Tests

- `city_sim/src/player/job/tests.rs`: Mittelwert, eine halbe Stunde für einen Kunden, Abbruch,
  Lohnlauf, Erkältung und Erschöpfung, Kundin ohne Geld; mit proptest die Grenzen des Bonus sowie
  Dauer, Wertung und Ware bei beliebiger Qualität und Zeit.
- `city_sim/src/save/tests.rs`: Laden mitten im Kunden, während die Mindestdauer nachläuft, und ein Stand
  ohne die neuen Felder.
- `city_headless/tests/kassieren.rs` (Release), Seeds 1–3: eine Schicht von Hand, eine von Hand mit 20
  Spielminuten je Kunde, eine nur mit `K`, eine im Autopilot; Lohn am Montag, Geld- und
  Warenerhaltung, jede Schicht spielt bitgleich nach.
- `city_view`: Texte im Kasten und zum Feierabend.

## Vorläufig, Fragen an Peter

1. **Festgelegt (Peter, 2026-12-31): Höchstens 10 %,** also 5,30 € je Schicht. Wegen der Sozialleistung
   (Notiz 0063, Frage 2) bleibt der Bonus erst ab 150 € Einkommen in der Woche ganz übrig.
2. **Festgelegt (Peter, 2026-12-31): Kein Abzug,** auch nicht für falsches Wechselgeld.
3. **Falsches Wechselgeld** zählt 0,8 bis 1 € daneben, sonst 0,6 (Werte aus Notiz 0061). Empfehlung: so
   lassen. Seit das Rückgeld dasteht, ist der volle Bonus leicht.
4. **Automatisch zählt 0,5 und drückt den Mittelwert.** Wer die Hälfte mit `K` abgibt, bekommt höchstens
   5 %. Festgelegt ist nur, dass es mit `K` oder Autopilot keinen Bonus gibt. Empfehlung: so lassen.
5. **Die Zahl der Kunden zählt nicht.** Wer einen richtig bedient und dann in der Backstube steht, bekommt
   den vollen Bonus. Empfehlung: so lassen, bis es stört; eine Mindestzahl brächte wieder Druck.
6. **Krank oder erschöpft** gehen höchstens 0,7 oder 0,6, also 4 % oder 2 % Bonus, mit beidem keiner.
   Empfehlung: so lassen, dann lohnt sich Schlaf vor der Schicht.
7. **Der letzte Kunde nach 13:00** zählt nicht mehr. Empfehlung: so lassen, wie beim Lohn.
8. **Wer abbricht,** verliert nichts am Bonus. Empfehlung: so lassen.
9. **Bonus bisher** steht beim Warten im Kasten. Empfehlung: so lassen.
10. **Laufkundschaft bleibt bei 290 €,** obwohl sie den höchsten Bonus allein nicht deckt (siehe Folgen).
    Empfehlung: so lassen; beim nächsten Balancing auf 295 € anheben.
