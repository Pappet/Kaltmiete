# Zufallsspieler vom 2027-01-01

Zu Issue #176. Die [Vorprobe](vorprobe-2027-01-01.md) lief mit dem Autopilot, und der verhält sich vernünftig.
Hier spielt ein Programm, das wahllos abbricht, lädt, kündigt, Ware herumträgt und den Autopilot zappeln lässt.

**Ergebnis: im Spiel kein Fehler gefunden.** Kein Absturz, kein Verlust von Geld oder Ware, keine Sackgasse.

- **Stand:** main mit #331 und #332, Linux-Container, mit eingeschalteten `debug_assert`. Ein Teil
  lief auch nach #328 (Hauskauf), siehe Tabelle.
- **Nicht geprüft:** Windows, echte Grafikkarte, Ton, ob Texte verständlich sind und wie es sich anfühlt.

## Was gelaufen ist

| Lage | Spiele | Dauer je Spiel | Ergebnis |
| --- | ---: | --- | --- |
| zehn Vorlagen aus `scenarios/start/`, je 12 Seeds | 120 | bis 3 Spieltage | alle gut |
| Vertretung im Kiosk hängt aus (Notiz 0094) | 12 | bis 3 Spieltage | alle gut |
| mit Körpern in LOD 0 | 10 | bis 2 Spieltage | alle gut |
| ab dem Tag vor der Räumung | 6 | bis 14 Spieltage | alle gut |
| neues Spiel | 6 | bis 35 Spieltage | alle gut |
| wahllose Tasten im ganzen Programm ohne Bild | 33 | 900 Einfälle | alle gut |

Mit #328:

| Lage | Spiele | Dauer je Spiel | Ergebnis |
| --- | ---: | --- | --- |
| beim Makler mit 1.500 € | 16 | bis 3 Spieltage | alle gut |
| beim Makler mit 1.500 € | 25 | bis 28 Spieltage | alle gut |
| dasselbe mit Raten, die er kaum zahlen kann | 16 | bis 28 Spieltage | alle gut |
| sechs Vorlagen und die Vertretung, je 6 Seeds | 42 | bis 3 Spieltage | alle gut |
| mit Körpern in LOD 0 | 3 | bis 2 Spieltage | alle gut |

Mit der normalen Rate fiel in den 16 ausgezählten langen Spielen keine aus: Mieten und Sozialleistung reichten.
Erst mit 900 € je Woche ging das Haus zurück, in 5 von 6 Käufen. Auch danach kam er wieder auf die Beine. Mit dem
Hauskauf nicht geprüft sind die wahllosen Tasten.

Geprüft wird nach jedem Schritt: Geld, Ware, Pfand, Bedürfnisse, hängende Tätigkeiten, eine Antwort auf jede
Wahl. Am Ende: Nachspielen mit gleichen Hashes, obwohl unterwegs geladen wurde, die Erwartungen für die Bewohner,
und acht Tage Rückweg von Hand und im Autopilot, mit Essen, Trinken, Schlaf und Geld. Bei den Tasten findet er
alle 30 Einfälle nur mit Tasten zurück ins Spiel und kann gehen, und jedes Protokoll spielt gleich nach.

## Alarme, die keine Fehler sind

| Alarm | Ursache |
| --- | --- |
| Verkäufer arbeitet nur 85 bis 89 % der Schicht | Der Spieler steht den ganzen Tag an der Theke (Notiz 0061). |
| Kiosk öffnet erst 09:19 | Er nahm die Vertretung an und kam nicht (Notiz 0094). |
| Bäcker arbeitet nur 68 bis 86 % | Der Spieler hat dort die Stelle (`aushilfe_8_tage.ron`). |
| im Autopilot um 18:15 noch im Kiosk | Er trug die letzte Kiste ins Lager und geht danach. |
| Simulation sieht ihn auf dem Gehweg | Er steht in der Gasse zwischen Haus A und B, die zu keinem Ort gehört (Notiz 0050). |

## Aufgefallen, Entscheidung offen

- **Ohne Wohnung kann er Zutaten kaufen, aber nirgends kochen.** In der Notunterkunft steht kein Herd. Empfehlung:
  so lassen und am Regal darauf hinweisen. Satt wird er mit Tafel und Imbiss.
- **Wer am Samstag nicht einkauft, hungert am Sonntag.** Tafel und Läden haben zu. Empfehlung: so lassen.

## Findet die Suche überhaupt etwas?

Drei eingebaute Fehler prüft die CI mit: ein Cent je Abbruch, ein Laden, das den Autopilot vergisst, und ein
Viertel ohne Essen. Einmalig kamen sechs Fehler in der Simulation dazu. Vier fand die Suche. Nicht gefunden:

- **Weggehen aus der Schlange bricht nicht ab.** Schlangen sind kurz, der Fall kommt zu selten vor.
- **Die alte Pose bleibt nach der Räumung.** Hat wohl keine Folgen, denn die Wohnung ist für ihn gesperrt.

## Selbst suchen

```bash
ZUFALL_SEEDS=1-20 ZUFALL_TAGE=3 ZUFALL_VORLAGE=neues_spiel \
  cargo test --release -p city_headless --test zufallsspieler -- --ignored --nocapture
AFFE_SEEDS=1-10 AFFE_TASTEN=900 cargo test --release -p city_view monkey_tests -- --nocapture
```

Ein Fund in der Simulation steht mit dem kürzesten Weg dorthin in der Ausgabe.
