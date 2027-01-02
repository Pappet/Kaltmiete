# 0060 – Szenario-Start zu einer festen Zeit

- **Status:** vorgeschlagen, neun Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-28
- **Phase:** 4 (M4, Aufgabe 4.13, Issue #175)
- **Ergänzt:** 0050 (Der Spieler als Agent)
- **Bezug:** 0031 (Miete), 0051 (Speicherstand), 0058 (Autopilot)

## Kontext

Ein Spieltag dauert bei 1× 1,6 Echtstunden. Wer eine Räumung, einen Zahltag oder eine kalte
Wohnung ausprobieren will, braucht einen Start mitten im Geschehen. Bisher entstand der Spieler
bei Tick 0 und stand bis zum Start untätig da: Er wurde hungrig und müde, und ab dem achten Tag
lief seine Miete. Ein Start an Tag 5 zeigte deshalb einen verwahrlosten Mieter.

## Entscheidung

### Der Spieler zieht erst zur Startzeit ein

Ein Szenario nennt mit `start: Some("5 18:00")` Spieltag und Uhrzeit. Bis dahin rechnet das
Viertel headless **ohne** ihn. Dann zieht er mit seinen Startwerten ein, auf demselben Weg wie
sonst bei Tick 0 (`spawn_player`). So läuft im Vorlauf nichts von ihm: keine Bedürfnisse, keine
Miete, keine Heizkosten, kein Zufallszug.

Alle Programme gehen dieselben Schritte: Viertel aufbauen, bis zur Startzeit rechnen, dann
`spawn_player` mit denselben Startwerten. `city_view` und das Nachspielen rufen dafür
`SimWorld::run_to_entry`. Der Lauf mit Report (auch mit Spielständen), die Laufzeitmessung und
`city_monitor` halten im Vorlauf an, um Tages-Hashes, Messwerte oder den Verlauf aufzuzeichnen,
und rufen die Schritte selbst. Tests vergleichen die Hashes beider Wege. Ohne `start` bleibt
alles wie bisher, jeder Hash ist gleich.

*Nachtrag (2027-01-01):* Den Aufbau und den Vorlauf teilen sich die Programme jetzt in `city_run`
(Notiz 0088). Selbst rechnen nur noch der Lauf mit Report und die Laufzeitmessung bis zum Einzug.

### Startwerte

Alles steht im Feld `player`, jeder Eintrag darf fehlen:

| Feld | Bedeutung | Ohne Angabe |
| --- | --- | --- |
| `balance` | Kasse in Cent, als Startguthaben gebucht | 250 € aus `balance.ron` |
| `pantry` | Portionen im Kühlschrank | 3 aus `balance.ron` |
| `needs` | Bedürfnis → 0–100 | wie bei jedem Bewohner beim Einzug |
| `status` | Effekt → Stärke bis 1, etwa `{"cold": 0.3}` | keiner |
| `arrears`, `dunning` | offene Miete in Cent, Mahnstufe `Reminder`, `SecondReminder` oder `Terminated` | keine |
| `place` | Ort im Viertel | seine Wohnung |
| `autopilot` | der Autopilot steuert ihn | aus |
| `till` | Theke, an der er kassieren darf (Notiz 0061) | keine |
| `job` | Ladeneinheit, in der er die offene Stelle hat (Notiz 0063) | keine |
| `house` | Gebäude, das er beim Einzug kauft, bezahlt aus `balance` (Notiz 0098) | keins |

**Mahnstufe:** Die Fristen der Miete zählen ab dem Fälligkeitstag, und der ist immer ein Montag
um 08:00. Aus Startzeit und Stufe folgt er eindeutig: ohne Stufe höchstens einen Tag vorher,
`Reminder` bis 7, `SecondReminder` bis 14, `Terminated` bis 21 Tage. Die nächste Stufe kommt dann
von selbst zur richtigen Zeit. Das Szenario nennt den Tag deshalb nicht.

### Was das Laden ablehnt

Unlesbare Startzeit; `start` ohne `player`; unbekannter Ort, einer ohne Grundriss oder ohne
Zutritt für ihn (fremde Wohnung, Personalraum); unbekanntes Bedürfnis oder unbekannter Effekt;
Werte außerhalb ihres Bereichs; Mahnstufe ohne Rückstand; Rückstand oder Stufe, die es zur
Startzeit noch nicht geben kann (vor Tag 8); ein Haus, das es nicht gibt, das nicht zum Verkauf steht
oder für das das Startgeld nicht reicht; Eingaben des Spielers vor seinem Einzug. Der Runner
lehnt außerdem einen Lauf ab, der vor dem Einzug endet.

### Neues Spiel

`city_view` ohne Optionen lädt `scenarios/start/neues_spiel.ron`: Montag 07:00, 250 €,
3 Portionen, vorläufig ohne die sieben Tage Einschwingen aus dem Projektplan (Frage 9). Dort
und im Umsetzungsplan ist das als vorläufig vermerkt.

### Ansicht

- **Zeit:** Die Kommandozeile geht vor. `--day`, `--at` und `--tick` **verschieben den Einzug**:
  Mit `--day 3` zieht er an Tag 3 ein, mit frischen Startwerten. Fehlt Tag oder Uhrzeit, gilt der
  Teil aus dem Szenario. Szenarien mit Spieler ohne `start` beginnen wie bisher bei Tick 0.
- **Ort:** In der Wohnung beginnt er am festen Punkt, sonst einen Meter vor der ersten Tür des
  Orts. Drinnen sieht er in den Raum, draußen auf die Tür.
- **Terminal:** je Spieltag eine Zeile „Vorlauf: Tag 2 von 5 fertig“, zuletzt „Vorlauf fertig: Der
  Spieler beginnt an Tag 5 um 18:00“. Auch Runner und Monitor schreiben sie, nach stderr.
- Messungen, Einzelbilder und `--beobachter` laufen ohne Spieler und damit ohne `start`.

### Aufnahme, Nachspielen, Speicherstand

- Die Startzeit steht im Szenario und damit im Kopf der Aufnahme, auch wenn die Kommandozeile sie
  verschoben hat. Beim Nachspielen ergibt das denselben Vorlauf. Zeilen vor dem Einzug lehnt es ab.
- Im Vorlauf entsteht kein Autosave: Laden stellt nur wieder her und lässt niemanden einziehen,
  ein solcher Stand bliebe für immer ohne Spieler.
- Startwerte stecken nach dem Einzug im Zustand. Beim Laden werden sie nicht noch einmal geprüft.

### Vorlagen

In `scenarios/start/`. Alle prüfen Geld- und Warenerhaltung.

| Datei | Beginn | Lage |
| --- | --- | --- |
| `neues_spiel` | Mo, Tag 1, 07:00 | der erste Morgen, durstig |
| `tag_5_18_uhr` | Fr, Tag 5, 18:00 | Feierabend im laufenden Viertel |
| `schichtbeginn` | Di, Tag 2, 06:50 | auf dem Gehweg vor der Bäckerei, um 07:00 beginnt seine erste Schicht (Notiz 0063) |
| `bewerbung` | Di, Tag 2, 10:00 | in der Bäckerei, die eine Aushilfe sucht (Notiz 0063) |
| `eigenes_haus` | Di, Tag 2, 09:45 | auf dem Gehweg vor Haus C, das ihm eben gehört; C3 ist leer, um 10:00 kommen nach einem Inserat die ersten Bewerber (Notiz 0098) |
| `kneipe` | So, Tag 7, 20:50 | auf dem Gehweg vor der Kneipe, in der gleich die meisten Gäste sind (Notiz 0108) |
| `kasse_mit_schlange` | Sa, Tag 6, 07:48:50 (bis Notiz 0067 Di, Tag 9, 07:02:30, bis Notiz 0081 Sa 07:51:50) | in der Bäckerei, einer steht an, gleich kommt ein Zweiter |
| `zahltag` | Mo, Tag 8, 07:55 | fünf Minuten vor Löhnen, Sozialleistung und der ersten Miete |
| `kalte_wohnung` | Mi, Tag 3, 19:00 | Heizkörper seit Tag 1 kaputt, er friert und ist leicht erkältet |
| `kasse_uebernehmen` | Sa, Tag 20 (bis Notiz 0067 Tag 13), 07:58 | hinter Theke 1 im Kiosk, der gleich öffnet; er darf kassieren (Notiz 0061) |
| `tag_vor_der_raeumung` | So, Tag 28, 10:00 | 40 €, 378,96 € Rückstand, gekündigt; Montag 08:00 Räumung |

`tag_vor_der_raeumung` geht nicht früher: Die erste Miete ist an Tag 8 fällig, die Räumung kommt
21 Tage danach.

## Alternativen

- **Spieler ab Tick 0 mit angehaltenen Systemen:** verworfen. Bedürfnisse, Miete, Klima, Mängel
  und Autopilot bräuchten je eine Ausnahme, und jede vergessene fiele erst später auf.
- **Spieler ab Tick 0, zur Startzeit überschreiben:** verworfen. Vier Wochen Miete, Mahnungen und
  Verbrauch müssten zurückgenommen werden, und das Viertel hätte sich seinetwegen verändert.
- **Fertige Speicherstände im Repository:** laut Issue ausgeschlossen. Sie veralten mit jeder
  Regeländerung, ein Vorlauf nicht.
- **Fälligkeit des Rückstands als eigenes Feld:** verworfen. Sie folgt aus Stufe und Zeit, ein
  Feld könnte nur widersprechen.
- **Fester Startpunkt je Ort in Koordinaten:** verworfen. Der Punkt an der Tür passt für jeden
  Ort, auch nach einem Umbau des Grundrisses.

## Folgen

- Situationen lassen sich in Sekunden erreichen. Eine neue Vorlage ist eine RON-Datei in
  `scenarios/start/` und je eine Zeile in den Listen der Tests `szenario_start`, `speicherstand`
  und `entry` (Ansicht). Fehlt eine Zeile, werden sie rot.
- Der Spieler ist bei einem späten Start wirklich neu im Viertel. Bis dahin steht seine Wohnung
  leer: Sie ist kühl, und ihre Einrichtung nutzt sich weiter ab. In `tag_vor_der_raeumung` ist
  der Heizkörper deshalb schon kaputt.
- Der Vorlauf wächst mit dem Tag. Ändern sich Regeln des Viertels, verschieben sich Lagen wie die
  Schlange an der Kasse. Dann schlägt der Test an, und die Zeit der Vorlage ist nachzustellen.
- Bedürfnisse des neuen Spiels stehen jetzt als Zahlen in der Vorlage. Ändern sich die
  Abbauraten, bleibt der erste Morgen, wie er ist.

### Messung

Runner im Release mit `--perf days`, lokal auf vier Kernen (2026-12-28). In der CI gibt der Schritt
„Tag 5, 18:00“ den Wert des CI-Rechners aus:

| Vorlage | Vorlauf | Läufe |
| --- | --- | --- |
| `tag_5_18_uhr` | 0,58–0,68 s, Ziel unter 10 s | 5 |
| `tag_vor_der_raeumung` | 3,20–3,27 s | 3 |

Im Debug-Build der Ansicht dauerten neun Tage 7 s und 28 Tage 21 s, einmal gemessen.

### Geprüft durch Tests

- **Nur der Spieler weicht ab** (`city_headless/tests/szenario_start.rs`): Direkt vor dem Einzug
  ist der Hash der eines Laufs ohne Spieler. Danach vergleicht der Test den ganzen Zustand und
  zählt auf, was anders sein darf: sein Agent mit Weckzeit, sein Haushalt mit Kasse, Kaution und
  Vertrag, sein Vorrat mit Zähler und letzter ID, seine Wohnung bei den Mängelmeldungen.
- Gleiches Szenario, gleicher Hash; Geld bleibt ab dem Einzug erhalten.
- Jede Vorlage läuft einen Spieltag mit Raster-Navigation und im Autopilot, und jede Lage stimmt:
  Schlange, Löhne, Temperatur, Räumung.
- Speicherstände ab dem Einzug laufen bitgleich weiter (`tests/speicherstand.rs`, alle Vorlagen);
  Aufnahmen mit spätem Start spielen bitgleich nach, auch aus der Ansicht.
- Ansicht (`city_view/src/entry/tests.rs`): Zeit nach Szenario und Kommandozeile; jede Vorlage
  beginnt am richtigen Ort, er rutscht nicht weg; der Startpunkt jedes erlaubten Orts liegt im
  Raum und neben den Möbeln.
- Monitor: nach dem Einzug derselbe Hash wie auf dem gemeinsamen Weg.

## Vorläufig, Fragen an Peter

1. **Bedürfnisse am ersten Morgen.** Wie bisher ist er um 07:00 durstig (10 von 100) und hungrig
   (38), als wäre er um Mitternacht mit den üblichen 80 eingezogen. Die Werte stehen jetzt fest
   in der Vorlage. Empfehlung: so lassen, dann gibt es gleich etwas zu tun.
2. **Miete nach einem späten Start.** Wer an Tag 5 einzieht, zahlt am Montag, Tag 8, die volle
   Wochenmiete. Empfehlung: so lassen, eine anteilige Miete gibt es auch sonst nicht.
3. **`--day`, `--at`, `--tick` lassen ihn zu dieser Zeit frisch einziehen** statt untätig bis
   dahin zu stehen. Empfehlung: so lassen.
4. **`schichtbeginn` ohne Schicht.** Eine Stelle hat er erst mit #168. Bis dahin steht er zu
   Beginn der Frühschicht vor der Bäckerei. Empfehlung: Vorlage behalten und dann ergänzen.
   *Erledigt* mit Notiz 0063.
5. **`kasse_mit_schlange`** zeigt höchstens zwei Wartende, für knapp zwei Spielminuten, bei 1×
   also rund acht Sekunden. Mehr ergibt das Mini-Viertel dort kaum. Empfehlung: reicht zum Ansehen;
   für längere Schlangen bräuchte es mehr Kundschaft in einem eigenen Szenario.
6. **`tag_vor_der_raeumung` zeigt nur Folgen.** Zahlen verhindert die Räumung nach der Kündigung
   nicht mehr, und was danach kommt, regelt #171. Empfehlung: so lassen.
7. **Startpunkt an der Tür** des Orts, nicht frei wählbar. Empfehlung: so lassen, bis eine Vorlage
   einen genauen Punkt braucht.
8. **Alle Vorlagen im Mini-Viertel mit Seed 1.** Empfehlung: so lassen, dann kennt man die Leute.
9. **Neues Spiel ohne Einschwingen?** Der Projektplan will sieben Spieltage Vorlauf. Empfehlung: im
   MVP weglassen, sonst wäre die erste Miete sofort nah (Frage 6 in #178).
