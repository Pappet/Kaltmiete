# 0067 – Freizeit der Untätigen, Getränke von Hand, Waschraum, Sofa

- **Status:** vorgeschlagen, zehn Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-30
- **Phase:** 4 (M4, Spieltest 1, Paket B, Issue #246)
- **Ergänzt:** 0017 (Anlass), 0046 (Gegenstände, Frage 18), 0058 (Autopilot)
- **Bezug:** 0012 (Aktionswahl), 0022 (Körperpflege), 0026 (`shop.leave`), 0042 (Ruhepunkte),
  0048 (Balancing), 0050 (Spieler), 0051 (Speicherstand)

## Kontext

Wer keine lohnende Aufgabe findet, blieb bisher stehen, wo die letzte geendet hatte. Das war oft
der Kiosk. Im ersten Spieltest standen dort mit der Zeit viele im Kreis.

**Festgelegt (Peter, 2026-12-30):** Wer nichts zu tun hat, soll verschiedene Sachen machen können:
spazieren, in der Wohnung abhängen oder im Kiosk sein.

Alles Weitere hier ist ein Vorschlag, jede Zahl vorläufig.

## Entscheidung

### Freizeit

- **Nur Wege.** Drei Tasks mit je einem `GoTo`: `pastime.home`, `pastime.walk`, `pastime.shop`. Die
  Simulation startet sie beim Namen wie `shop.leave`, wenn die Aktionswahl nichts mit positivem
  Score findet (`city_sim::pastime`). Am Ziel ist der Bewohner wieder untätig und wählt wie immer.
- **Sie verdrängen deshalb nichts:** Bedürfnis, Schicht, Auftrag, Einkauf und Schlaf gewinnen jede
  Wahl. Neu entschieden wird nach jeder Etappe, spätestens nach 12 Minuten (gemessen).
- **Abschnitte:** Der Tag jedes Bewohners ist in Abschnitte von 60 Minuten geteilt, je Bewohner
  versetzt. Je Abschnitt zieht er mit Gewicht 40 : 30 : 30 zu Hause, spazieren oder Kiosk. Aktivität
  hebt den Spaziergang, Geselligkeit den Kiosk, um höchstens die Hälfte.
- **Abwechslung und Rückkehr:** Zweimal hintereinander gibt es nur „zu Hause“.
- **Spaziergang:** Alle 15 Minuten ist ein anderer Gehweg oder Hof dran, zufällig, nie die Fahrbahn. Er
  geht hin und bleibt, bis die Etappe um ist.
- **Obergrenzen:** 2 Untätige je Laden, 2 je Außenbereich. Wer unterwegs ist, zählt am Ziel.
- **Zu Hause bleibt oder heim geht,** wer außerhalb der Freizeitblöcke untätig ist (nachts, morgens,
  zum Abendessen), wer erkältet oder erschöpft ist und wessen Kiosk zu oder voll ist.
- **Ohne Wohnung** ist der Saal des Gemeindezentrums das Ziel. Wer in der Notunterkunft ist, bleibt.
  Betroffen ist nur der Spieler im Autopilot: Geräumte Bewohner verlassen das Viertel.
- **Stehen bleibt,** wer in der Schicht ist, wer auf ein belegtes Objekt, eine Lieferung oder den
  Automaten wartet und wer bis zum Aufbruch zur Schicht am Ziel nicht mindestens
  30 Minuten bleiben könnte.
- **Kein neuer Zustand.** Was dran ist, folgt aus Seed, ID und Zeit (`determinism::pastime_rng`, über
  `agent_rng`). Der `AgentRng` rückt nicht vor. Alte Spielstände laden, der laufende Task steht wie
  jeder andere darin.
- **Ohne Abschnitt `pastime` in `balance.ron`** (alle Gewichte 0) bleibt jeder stehen wie bisher.
- **Monitor:** `Decision.forced` nennt den Task ohne Bewertung, im Protokoll steht „Freizeit: …“.

### Getränkekühlschrank

- `goods.take_beer`, `_lemonade` und `_water` gelten jetzt auch für den Spieler von Hand. Der leere
  Kasten nicht.
- Bezahlt wird an der Kasse wie jede Ware, mit Pfand (Bier 1,88 €, Limonade 1,75 €, Wasser 1,25 €).
- Getrunken wird am Stehtisch im Kiosk oder in der Bäckerei (`drink.finish_out`, neu, nur für den
  Spieler) oder zu Hause am Kühlschrank (`drink.finish`). Beides steht nur zur Wahl, wenn er ein
  Getränk trägt. Durst steigt um 8, 15 und 25.
- Das Leergut bleibt in der Tasche und geht an den Pfandautomaten (Notiz 0046).

### Waschraum im Gemeindezentrum

- Neuer Raum `community_washroom` (2 × 7 m), im Westen vom Saal abgeteilt, mit Wasserhahn und Dusche. Zugang wie der
  Saal: für alle, ohne Öffnungszeit, geheizt vom Gemeindezentrum.
- In den Saal selbst passt keine Dusche, und das Bad der Notunterkunft bleibt denen, die es brauchen.
  Dort durfte der Spieler schon duschen, weil seine Wohnung keine Dusche hat. Der Weg führt aber
  durch den Schlafsaal, und nichts wies darauf hin.
- Die Startwohnung bleibt ohne Dusche.

### Sofa

`sofa.relax` gibt 8 statt 4 Energie je Stunde. Nach Abzug des Verbrauchs sind das +4 je Stunde, im
Bett sind es +8. Es wirbt weiter nicht mit Energie: Bewohner wählen es wegen Spaß und Komfort, nie
statt Schlaf.

## Messwerte

`mini`, 14 Tage, Seeds 1–3, Stichprobe alle 5 Minuten (`tests/freizeit.rs`):

| | vorher | nachher |
| --- | --- | --- |
| untätig je Bewohner und Tag, ohne Schicht | 2,8 bis 2,9 h | 2,6 bis 2,7 h |
| Freizeitblöcke, untätig oder unterwegs: Kiosk | 21 bis 25 % | 6 bis 7 % |
| Freizeitblöcke: draußen | 3 bis 5 % | 13 bis 15 % |
| Freizeitblöcke: zu Hause | 70 bis 72 % | 72 bis 74 % |
| Freizeitblöcke: auf dem Heimweg oder zum Kiosk | – | 6 % |
| meiste Untätige zugleich im Kiosk | 8 bis 11 | 2 |
| längste Zeit untätig am selben Ort außer Haus | 190 bis 240 min | 55 min |
| über 3 h am selben Ort außer Haus | 6- bis 9-mal | nie |
| längster Gang ohne neue Entscheidung | – | 12 min |
| Bewohner, die alles drei tun | – | 21 bis 23 von 30 |

Pendler, Bäcker und Verkäufer haben wenig freie Zeit bei offenem Kiosk, deshalb tun nicht alle 30 alles.

Waschraum: 36 bis 41 von rund 615 Duschen und 30 bis 35 von rund 900-mal Trinken in 14 Tagen, also
rund 6 und 4 %. Nie waren zwei zugleich untätig dort.

**Verdrängt die Freizeit etwas?** `mini_14_tage`, 48 Seeds, Mittel je Lauf:

| | vorher | nachher |
| --- | --- | --- |
| verletzte Erwartungen | 0 | 0 |
| verfallene Haushaltsaufgaben | 0,79 ± 0,15 | 0,58 ± 0,11 |
| erledigte Haushaltsaufgaben | 44,0 | 42,2 |
| tiefster Hunger eines Tages, im Mittel | 27,1 | 26,9 |
| Getränke der Bewohner | 50,9 | 41,5 |

Mahlzeiten (1,97 und 1,99 je Tag) und Schlaf (14,7 und 14,6 h, zwölf Seeds) bleiben gleich.

Neue Hashes ohne Spieler (Seed 1, `--days 3`, mit und ohne `--nav grid`):
`8a235a93f1df4bcd`, `5d6c1aecf701ea98`, `3ce23a5213ab9001`.

Bisher waren es `b03116d947376148`, `5bf117e410e350be`, `33fc744c5df50829`.

### Was sich dadurch verschiebt

- **Bewohner kaufen rund ein Fünftel weniger Getränke.** Früher standen sie schon im Kiosk, wenn ihnen
  langweilig wurde. Alle Bänder halten (Frage 10).
- **Rechenzeit:** Im Lasttest mit 300 Bewohnern rund 14 % mehr (3,81 → 4,37 s für vier Spieltage), weil
  Untätige öfter unterwegs sind und neu entscheiden. Der längste Tick bleibt bei rund 2 ms, keiner
  liegt über 8 ms.
- **Zufall in den Tests:** Einige Tests hingen an einem bestimmten Tagesablauf. Alle Release-Tests und
  die der Simulation liefen deshalb mit vier Zufallsströmen der Freizeit, nicht nur mit
  `PASTIME_STREAM`. Keine Abweichung zeigt, dass Freizeit etwas verdrängt:
  - Kassieren, Ladenschluss an der Kasse, Vergleich von Spieler und Bewohner, Gegenprobe des
    Testspielers: Die Tests stellen ihre Lage jetzt selbst her. Die Gegenprobe besteht auf den Seeds
    1–3 mit acht Strömen. Zehn Kunden in vier Minuten schaffen sechs von acht, sonst kommen nur neun.
  - Ladenschluss der Bäckerei: Der Spieler mit Stelle geht nach Schluss auf die Personaltoilette und
    quert den Laden. Das gab es schon vorher, auf 2 von 96 Seeds ohne und mit Freizeit.
    *Nachtrag:* behoben mit #252. Schloss der Laden vor seiner Schicht, blieb er nach ihr zum Essen
    oder auf der Toilette. Jetzt geht er mit dem Schichtende.
  - LOD 0: Ein Verkäufer steht drei statt zwei Ticks an der Theke, weil sein nächster Task zweimal
    nicht beginnt.
  - Auf einem Strom gibt auf Seed 2 in einer Woche kein Bewohner Leergut zurück. Das passt dazu, dass
    sie weniger Getränke kaufen (Frage 10).
  - `kasse_mit_schlange` zeigt einen Augenblick und muss nach jeder Änderung neu gestellt werden.

## Alternativen

- **Freizeit als Kandidaten mit kleinem Score:** Sie konkurrierten dann mit Fernsehen, Getränk und
  Aufheben und verschöben jede Auswahl. Obergrenze und Abwechslung bräuchten trotzdem Sonderregeln.
- **Lange Tasks mit Warten am Ziel:** Während eines Tasks entscheidet niemand neu. Er müsste dann von
  jedem Bedürfnis unterbrechbar sein.
- **Drei Orte in einem Gang:** gemessen bis zu 27 Minuten ohne neue Entscheidung, zu lang.
- **Ohne Halt von Ort zu Ort:** gemessen rund ein Zehntel mehr Rechenschritte als jetzt.
- **Auf dem Sofa abhängen statt nur zu Hause sein:** hebt Spaß, Komfort und Energie und senkt damit die
  Käufe am Kiosk. Bewohner sitzen dort ohnehin, sobald Spaß fehlt (Frage 3).
- **Bad der Notunterkunft für alle öffnen:** Dann stünden dort Fremde neben den Betten.

## Folgen

- Zum Ladenschluss steht kaum noch jemand untätig im Laden. Den Kehraus mit `shop.leave` prüfen zwei
  Tests deshalb zusätzlich ohne Freizeit.
- Schlangen an der Kasse sind seltener. Die Vorlage `kasse_mit_schlange` beginnt jetzt am Samstag, Tag 6,
  um 07:51:50 Uhr (*Nachtrag:* seit Notiz 0081 um 07:48:50). `kasse_uebernehmen` ist von Tag 13 auf Tag 20 gerückt: Von den Samstagen des
  Spielmonats hat nur er zehn Kunden in der ersten Stunde.
- Aufnahmen und Hashes von vorher passen nicht mehr.

## Vorläufig, Fragen an Peter

1. **Gewichte 40 : 30 : 30** für zu Hause, spazieren, Kiosk? Empfehlung: im Spiel ansehen, dann drehen.
2. **Obergrenze 2** je Laden und Außenbereich? Empfehlung: so lassen, der Kiosk hat nur 7 × 6 m.
3. **Zu Hause abhängen** heißt vorläufig: in der Wohnung stehen, wenn weder Sofa noch Fernseher lohnt.
   Soll er sich dann aufs Sofa setzen? Empfehlung: ja, aber als eigener Schritt mit neuer Messung.
4. **Spazieren auch abends im Dunkeln,** bis zum Nachtblock gegen 22:30? Empfehlung: so lassen.
5. **Stehtisch als Trinkplatz** im Laden? Trinken vor der Tür wie die Bewohner ginge auch, braucht aber
   eine Wahl am Gegenstand statt am Möbel. Empfehlung: so lassen, bis Aufgabe 4.15 kommt.
6. **Durst:** Wasser bringt 25, der Wasserhahn 55, kostenlos. Soll Gekauftes mehr löschen? Empfehlung:
   eigene Frage ans Balancing, denn es änderte auch, was Bewohner trinken.
7. **Waschraum ohne Öffnungszeit?** Empfehlung: ja, wie der Saal.
8. **Sofa 8 Energie je Stunde?** Empfehlung: so lassen, das Bett erholt doppelt so schnell.
9. **Kranke und Erschöpfte bleiben zu Hause,** auch wenn dort die Heizung kaputt ist. Empfehlung: so
   lassen, Bedürfnisse führen sie weiter hinaus.
10. **Weniger Getränke:** Soll, wer in seiner Freizeit im Kiosk steht, eher etwas kaufen? Empfehlung: ja,
    später mit dem Balancing.
