# 0059 – Zeitraffer des Spielers: Warten, Schlafen und wann er endet

- **Status:** vorgeschlagen, 14 Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-27
- **Phase:** 4 (M4, Aufgabe 4.4, Issue #166)
- **Ergänzt:** 0040 (Protokoll und Zeitfaktor), 0050 (Spieler), 0051 (Speicherstand), 0057 (Postfach),
  0058 (Autopilot)
- **Bezug:** 0012 und 0016 (Wecker und Weckreiz der Bewohner)

## Kontext

Der Spieler soll warten und schlafen können, ohne etwas Wichtiges zu verpassen: Der
Zeitraffer endet am gewählten Ziel oder früher, wenn ihn etwas betrifft. Bisher war das
Tempo nur ein Zahlenwert. Bei 120× rechnet ein Bild vier Ticks, bei „Max“ Tausende: Merkte die
Ansicht ein Ereignis erst nach dem Bild, stünde die Welt je nach Bildrate woanders.

Diese Notiz beschreibt Simulation, Takt, Tasten, Anzeige, das Zusammenspiel mit dem Autopilot und die
Aufnahmen.

## Entscheidung

### Zustand und Intent

- `SetLapse(Some(LapseGoal { until }))` beginnt einen Zeitraffer, mit oder ohne Ziel, und ersetzt einen
  laufenden. `SetLapse(None)` beendet ihn, `SetTimeScale(X1)` auch. Ohne lebenden Spieler beginnt keiner.
- Das Tempo setzt weiter nur `SetTimeScale`. Die Simulation begrenzt es nie, sonst liefen alte
  Aufnahmen anders.
- `Lapse` ist Zustand: im Speicherstand, und im Hash, solange einer läuft. Ohne Zeitraffer ändert sich
  kein Hash. `LastHalt` (wann und warum der letzte endete) dient nur Anzeige und Takt, steht in keinem von
  beiden und ist nach dem Laden leer.

### Was ihn beendet

Das letzte System jedes Ticks prüft den Stand, den man nach dem Tick sieht. Bei mehreren Gründen
gilt der erste:

| Rang | Grund | Bedingung |
| ---: | --- | --- |
| 1 | Post | Mahnung, zweite Mahnung, Kündigung, Räumung |
| 2 | Defekt | in der eigenen Wohnung geht etwas kaputt |
| 3 | Zeit | Ziel oder Wecker |
| 4 | Schicht | eine Stunde vor Beginn, mit Arbeitsweg 65 min plus Weg |
| 5 | Tätigkeit (nur von Hand) | was er tat, ist fertig oder abgebrochen |
| 6 | Bedürfnis (nur von Hand) | Dringlichkeit ab 0,8, wie die rote Anzeige |

- Miete, Sozialleistung und Reparatur beenden ihn nicht.
- Was schon beim Beginn kritisch war, zählt nicht mehr. Wer im Vorlauf einer Schicht beginnt, dem
  hält er zu ihrem Beginn (Notiz 0063).
- Beginnt er beim Warten etwas, läuft der Zeitraffer weiter und endet mit der Tätigkeit.
- Verliert er die Wohnung, endet er mit der Nachricht über die Räumung.

**Andockpunkt für #168:** Der Spieler hat noch keine Schichten. Bekommt er `DayPlans` und `Role`, wirkt
die Regel von selbst. Neue Nachrichtenarten müssen sich im `match` entscheiden. *Erledigt:* Verwarnung
und Kündigung halten ihn an, Zusage und Lohn nicht (Notiz 0063).

### Schlaf und Wecker

Schläft er beim Beginn, ist das Ziel der Wecker: Er ersetzt das gezogene Ende von 7 bis 8 h, früher wie
später, höchstens 8 h nach dem Einschlafen. Der Lauf hält bei `until`, im Tick danach ist der Schlaf
fertig. Der Weckreiz der Bewohner gilt für ihn weiterhin nicht. Endet der Zeitraffer früher, schläft er
weiter.

`suggested_alarm` schlägt den Schichtpunkt vor, sonst 07:00, mindestens 30 min entfernt. `max_scale` nennt das
höchste Tempo: im Schlaf 120×, sonst 20×, ohne Spieler unbegrenzt.

### `run_until_halt` neben `run_until`

**Abweichung vom Issue:** Nicht `run_until` hält am Tick, sondern `run_until_halt`. Viele Aufrufer
verlassen sich darauf, dass die Welt danach am Ziel steht: Nachspielen, Fortsetzen eines Stands,
Monitor, Aufnahmen und Hunderte Tests. Ein Nachspielen, das vorher hielte, schöbe Eingaben auf falsche
Ticks. Beide rechnen dieselben Ticks; ein Halt ändert nichts außer `Lapse`, und das in beiden.

### Ereignissprung

Post, Defekt und Tätigkeit entstehen ohnehin in gerechneten Ticks. Ziel, Schichtpunkt und Bedürfnis sagt
der Sprung voraus: Zwischen zwei Ereignissen läuft jedes Bedürfnis in eine Richtung, und die
Dringlichkeit steigt nie mit dem Wert (das verlangt die Content-Prüfung). Er prüft beide Enden und
halbiert dazwischen. Ändert etwas die Welt zwischen zwei Ticks (Testhaken), rechnet er den aktuellen
Tick.

### Takt der Ansicht

Über 1× ruft `Clockwork` `run_until_halt`. Endet der Zeitraffer, verfällt der Rest des Bilds, und für
denselben Tick gehen Fokus und 1× hinaus. Davor steht im Protokoll der Hash, falls einer fällig ist.
Läuft er weiter, begrenzt der Takt das Tempo auf `max_scale`. Bei 1× hält er nichts an: Die Posen des
Bilds sind schon gesendet.

### Warten und Schlafen mit den Tasten

Modul `lapse` in `city_view`, nur in Läufen mit Spieler. Zu Fuß gilt:

| Taste | Wirkung |
| --- | --- |
| `R` | Kasten „Warten“ auf und zu; wer schläft, bekommt „Weiterschlafen“ |
| `E` am Bett (jede Interaktion mit `ends_before_work`) | Kasten „Schlafen“ mit Wecker; nochmal `E` beginnt |
| Pfeil hoch, runter | Ziel um 30 min, auf volle halbe Stunden |
| Eingabe | beginnt: Warten mit 20×, Schlafen mit 120× |
| `1` | auf 1×, beendet |
| `2`, `3` | 5×, 20×: wechselt das Tempo oder beginnt, mit dem Ziel des offenen Kastens oder ohne |
| `4` | 120×, nur im Schlaf und am Kasten „Schlafen“ |
| `5` | nichts, „Max“ gibt es nur im Beobachter |
| W, A, S, D | ein neuer Druck geht auf 1× und beendet, auch im Schlaf; schließt den Kasten |
| Tab | beendet; Tempo und Schlaf bleiben |

- **Nie schneller ohne Halteregeln:** Tempo und `SetLapse` gehen im selben Bild an den Takt und gelten
  ab demselben Tick. Schlafen braucht zwei Schritte: erst die Wahl, und sobald er schläft, den
  Zeitraffer mit Wecker. Lehnt die Simulation die Wahl ab, beginnt nichts.
- **Das Ziel bleibt gestellt.** Solange er schläft, schlägt „Weiterschlafen“ denselben Wecker wieder
  vor, ob ihn etwas geweckt oder jemand `1` gedrückt hat: Der Schlaf endet ohnehin dann. Das gilt auch,
  wenn er schon näher liegt als eine halbe Stunde. Ebenso „Warten“ nach einem Halt. Wer das Warten
  selbst beendet, beginnt wieder bei der nächsten halben Stunde. Das merkt sich nur die Ansicht.
- **In der Pause beginnt nichts.** Das Tempo eines laufenden Zeitraffers wechselt auch dort.
- **Abgleich** wie beim Postfach (Notiz 0057): Läuft in der Simulation ein Zeitraffer, obwohl die
  Ansicht im Beobachter ist oder 1× gilt, sendet sie `SetLapse(None)`, je Tick einmal. Tasten senden es
  nie selbst. So sind auch Tab in der Pause und `1` bei schon geltendem 1× abgedeckt.
- Ohne lebenden Spieler und im Beobachter schalten die Ziffern wie bisher.

**Anzeige:** In der Zeile unter dem Kompass steht „Du wartest bis 09:00“ oder „Du schläfst bis 07:00“,
nach einem Halt sechs Sekunden lang der Grund. Bei Post und Defekt sagt sie nur, dass und warum er
anhält; den Betreff nennt die Einblendung darunter. Endet er durch den Spieler, mit einer Tätigkeit oder
der Räumung, steht dort nichts: Die Meldung in der Mitte genügt. Der Kasten liegt am Platz des
Postfachs, beide schließen einander. Rot ist ein Bedürfnis genau dann, wenn es auch einen Zeitraffer
beendet (`need_is_critical`).

**Zwei Verhaltensänderungen** gegenüber 0050, an den Tests zu sehen:

- **`W` während einer Interaktion** geht auf 1× und beendet damit den Zeitraffer; die Interaktion läuft
  weiter. Bisher wirkte es nicht (`act::tests::beginnen_und_abbrechen`).
- **Schlafen und Warten halten an.** `act::tests::tag_mit_den_tasten` schläft über den Kasten, nach
  jedem Halt weiter, und prüft dessen Grund. In diesem Lauf schläft er durch: Seine Blase war schon
  vorher kritisch. Die Nacht mit Unterbrechungen prüft `lapse::tests::nacht_nachgespielt` und spielt sie
  nach.

### Mit dem Autopilot (Notiz 0058)

- **Halte:** Es zählen nur Post, Defekt, Ziel und Schicht. Dauernd endet eine Tätigkeit, und um seine
  Bedürfnisse kümmert er sich selbst (`player::by_hand`, dieselbe Bedingung für Halt und
  Ereignissprung).
- **Tasten zu Fuß:** `R`, `2` und `3` beginnen wie von Hand, `4` nur, während er schläft. `R` zeigt
  immer „Warten“: Ein Ziel ist im Autopilot kein Wecker, er steht nach eigenen Regeln auf. Danach fällt
  das Tempo von 120× auf 20×, der Zeitraffer läuft weiter.
- **Umschalten** hält nicht an, in beide Richtungen. Mit `O` wartet der Spieler danach von Hand weiter,
  dann gelten wieder alle Gründe. W, A, S, D und `F` schalten aus, gehen auf 1× und beenden damit den
  Zeitraffer.
- **Anzeige:** unter dem Kompass „Zeitraffer bis 09:00“ oder „Zeitraffer“, denn er wartet nicht. Seine
  Tätigkeit steht unter der Uhr.
- **Im Beobachter** gibt es keinen Zeitraffer, der Autopilot läuft dort mit jedem Tempo und ohne Halt.

### Aufnahmen

`--shots` kennt zwei Zeilen mehr (nur nach `spieler`): `warten TAG UHRZEIT ZIELTAG ZIELZEIT` oder
`… offen` sendet `SetLapse`, im Schlaf mit dem Ziel als Wecker. `ruhe TAG UHRZEIT` öffnet den Kasten; er
steht bis zur nächsten Handlung. Die Serie rechnet über das Ende hinweg und schreibt jedes ins Log. Der
Grund steht im Bild, solange er bei 1× stünde: 90 Spielsekunden. `SetTimeScale` sendet eine Serie nie,
unter der Uhr steht „Aufnahme“. `shots/zeitraffer.txt` zeigt beide Kästen, Warten, Schlafen, den Wecker
und eine Mahnung an Tag 9.

### Protokoll

`{"tick":180975,"lapse":{"until":230400}}`, ohne Ziel `{"lapse":{}}`, das Ende `{"lapse":{"off":true}}`.
Dass er von selbst endete, steht nicht darin: Das Nachspielen findet es wieder heraus. Die Formatnummer
bleibt 1, alte Protokolle bleiben lesbar.

MessagePack schreibt Intents mit Namen (Test `lapse_survives_and_is_absent_in_old_states`). Ein Stand
von vorher lädt ohne Zeitraffer.

### Werte in `balance.ron`

| Feld | Wert |
| --- | ---: |
| `player.critical_urgency_milli` | 800 |
| `player.wake_minute` | 420 |
| `player.shift_lead_minutes` | 60 |

## Alternativen

- **`run_until` hält selbst:** siehe oben.
- **Die Ansicht prüft nach jedem Bild:** Der Halt läge je nach Bildrate auf einem anderen Tick.
- **Eigene Intents für Warten und Schlafen:** Ein Ziel genügt. Ob es Wecker ist, weiß die Simulation.
- **Die Simulation begrenzt das Tempo:** Alte Aufnahmen mit „Max“ und Spieler ergäben etwas anderes.

## Vorläufig, Fragen an Peter

1. **Ab wann ist ein Bedürfnis kritisch?** Vorläufig wie die rote Anzeige, auch im Schlaf: Hunger unter
   etwa 23, Durst 28, Energie 20, Blase 21, Hygiene bei 0. Acht Stunden schläft nur durch, wer mit etwa
   Durst über 51, Blase über 45, Hunger über 39 und Hygiene über 24 beginnt, man wird also oft geweckt.
   Alternative: im Schlaf die Schwellen der Bewohner (15, Hygiene 10). Empfehlung: ausprobieren, so
   lassen.
2. **Wecker höchstens 8 h nach dem Einschlafen?** Vorläufig ja, länger erlaubt der Schlaf nicht. Um
   20:00 geht es bis 04:00. Empfehlung: so lassen.
3. **Weckzeit 07:00, mit Arbeit eine Stunde vor der Schicht?** Vorläufig ja. Empfehlung: so lassen.
4. **`R` für Warten, und `E` am Bett öffnet zuerst den Wecker?** Vorläufig ja. Empfehlung: so lassen.
5. **Welche Post beendet ihn?** Vorläufig Mahnungen, Kündigung, Räumung und Defekt; Miete, Sozialleistung und
   Reparatur nicht. Empfehlung: so lassen.
6. **Zu Fuß 120× nur im Schlaf und kein „Max“?** Vorläufig ja, im Beobachter bleibt alles. Der
   Projektplan nennt für Autopilot und Beobachter „bis 20×“. Gebaut ist mehr: im Autopilot 120×, solange
   er schläft, im Beobachter jedes Tempo. Empfehlung: so lassen und die Tabelle im Projektplan
   angleichen.
7. **Gehen und Tab beenden den Zeitraffer, liegen bleibt er bis `F`?** Vorläufig ja. Empfehlung: so lassen.
8. **Wer schon hungrig beginnt, wird deswegen nicht geweckt, auch nicht bei null?** Vorläufig ja, nur
   ein weiteres Bedürfnis beendet ihn. Empfehlung: so lassen.
9. **Endet er im Autopilot mit jeder Tätigkeit oder bei Hunger?** Vorläufig nein, nur bei Post, Defekt,
   Ziel und Schicht. Empfehlung: so lassen.
10. **Warten beginnt mit 20×?** Vorläufig ja, `2` macht daraus 5×. Empfehlung: so lassen.
11. **Genügt am Ende einer Tätigkeit die Meldung „Fertig: …“?** Vorläufig ja. Empfehlung: so lassen.
12. **Vorlauf vor der Schicht?** Die Bewohner stehen 65 min plus Weg vorher auf. Das ist immer früher
    als eine Stunde, `shift_lead_minutes` wirkt also erst über 65. Vorläufig gilt der frühere Zeitpunkt.
    Empfehlung: mit #168 entscheiden, dann gibt es Schichten zum Ausprobieren. Dann auch: Eine Schicht
    am Nachmittag verdrängt den Vorschlag 07:00, bei Beginn um 14:00 schlägt der Kasten die vollen acht
    Stunden vor. Empfehlung dafür: der frühere von beiden.
13. **Beginnt eine Ziffer bei offenem Kasten mit dessen Ziel, am Bett auch `4`, und bestätigt `E` auch
    „Weiterschlafen“?** Vorläufig ja, sonst ginge das eingestellte Ziel stillschweigend verloren.
    Empfehlung: so lassen.
14. **Bleibt das Ziel nach einem Halt vorgeschlagen, der Wecker auch unter einer halben Stunde?**
    Vorläufig ja, sonst schliefe länger als gewollt, wer nur `R` und Eingabe drückt. Empfehlung: so
    lassen.

## Folgen

- Nach dem Laden steht der Takt auf 1×, ein gespeicherter Zeitraffer läuft in der Simulation aber
  weiter. Kommt das Laden in die Ansicht (#172), beendet ihn der Abgleich im ersten Bild.
- Eine neue Interaktion mit `ends_before_work` bekommt Wecker und 120× von selbst.
- Auch ein kurzer Schlaf mit Wecker endet regulär und bringt den ganzen Komfort (+10). Energie steigt
  nur mit der Dauer.
- `content_checksum` ändert sich: Aufnahmen von vorher meldet das Nachspielen als „anderer Content“.
