# 0094 – Vertretung für ausgefallenes Personal

- **Status:** vorgeschlagen, sechs Punkte festgelegt, sechs vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 4 (M4, Aufgabe 4.8, Issue #170 Teil B)
- **Ergänzt:** 0026 (Betriebe), 0045 (Krankmeldung), 0063 (Feste Stelle), 0064 (Gelegenheitsjobs)
- **Bezug:** 0019 (Geld), 0047 (Auszug der Mieter), 0051 (Speicherstand), 0058 (Autopilot),
  0061 (Kassieren)

## Kontext

Meldet sich das ganze Personal eines Betriebs krank oder zieht es weg, bleibt der Laden zu. Der
Projektplan verlangt eine Aushilfe aus den Arbeitslosen des Viertels (Randfall-Regel 3; #61,
Frage 27), und der Spieler soll solche Schichten am Schwarzen Brett bekommen.

### Wie oft das vorkommt

Gemessen auf main (f616689), 28 Tage, Seeds 1–12, Kiosk und Bäckerei haben je 24 Öffnungstage:

| Lage | Tage ohne Personal |
| --- | --- |
| `mini_56_tage` | 0 |
| `mini_56_tage_gebraucht` (abgenutzte Einrichtung) | 0 |
| Heizung bei beiden Bäckern ab Start kaputt | 0 |
| Heizung bei beiden Verkäufern ab Start kaputt | 0 |
| beide Bäcker, Eigentümer repariert nie | 0 in der Bäckerei, obwohl die Bäcker je Lauf zusammen 11 bis 14 Tage fehlen |
| beide Verkäufer, Eigentümer repariert nie | 13 bis 17 im Kiosk, zusammen 180 |

Im normalen Viertel fällt also nie ein ganzer Betrieb aus: Beide haben zwei Stammkräfte, und fast nie
sind beide zugleich krank. In der letzten Lage sind von den 180 Tagen 96 durch Krankheit (6 bis 10 je
Lauf, höchstens vier Öffnungstage am Stück) und 84 durch den Auszug an Tag 19 (die letzten 7 Öffnungstage, für
immer). Ohne Kiosk hungerten Bewohner: In allen 12 Läufen waren Erwartungen verletzt, 57 bis 116-mal.

## Entscheidung

Alles hier ist eine Empfehlung und vorläufig.

### Wer einspringt und wann

- **Bedingung:** An einem Öffnungstag ist niemand vom Stammpersonal da, weil alle krankgemeldet oder
  weggezogen sind. Fehlt nur einer von zweien, kommt niemand. Ein Betrieb, der nie Personal hatte,
  bekommt auch keine Aushilfe (`baeckerei_ohne_personal` bleibt rot).
- **Wann:** sofort, wenn es feststeht. Bei Krankheit drei Stunden vor der Schicht (Notiz 0045), nach
  einem Auszug im selben Moment und danach jeden Morgen um 04:00 für den nächsten Tag.
- **Vorlauf:** Niemand fängt früher als eine Stunde nach der Anfrage an. Bliebe danach weniger als eine
  Stunde Schicht, kommt für den Tag niemand mehr.
- **Wer:** Arbeitslose aus demselben Viertel, die nicht selbst krank und noch nirgends eingeteilt sind.
  Sie wechseln sich nach Spieltag ab. Der Flaschensammler und Rentner gehören nicht dazu.
- Findet sich niemand, bleibt es bei „heute geschlossen“.
- Fällt die Aushilfe selbst aus (krank vor Beginn, Auszug), sucht der Betrieb wieder.

### Was sie tut und verdient

- Sie arbeitet eine ganze Schicht in der Rolle, die fehlt, mit deren Zeiten, Aufgaben und Rechten. Wer
  schläft, wird dafür rechtzeitig wach. Bleibt Kundschaft nach Ladenschluss, bleibt auch sie.
- **Lohn:** der Anteil dieser Schicht am Wochenlohn der Rolle, nach Anwesenheit in Ticks. Das sind
  86,67 € im Kiosk und 84,53 € in der Bäckerei (werktags). Er kommt am Ende der Schicht vom Konto des
  Betriebs, auch ins Minus. Wer vorher aufhört oder wegzieht, bekommt ihn bis dahin.
- Die Kranken bekommen ihren Lohn weiter (Notiz 0045). Der Betrieb zahlt an diesen Tagen also doppelt.
- Wie bei den Gelegenheitsjobs zählt der Lohn nicht als Einkommen für die Sozialleistung.

### Der Aushang für den Spieler

- Die Schicht hängt am Schwarzen Brett, sobald die Aushilfe eingeteilt ist, bis eine Stunde vor ihrem
  Beginn. **Nimmt sie niemand, geschieht nichts weiter:** Die Aushilfe kommt. Das Viertel hängt nie am
  Spieler.
- **Kiosk:** Er übernimmt die ganze Schicht, und die Aushilfe hat wieder frei. Steht er dort nicht an der
  Kasse, wird niemand bedient.
- **Bäckerei:** Von Hand kann er nicht backen. Deshalb kommt die Aushilfe trotzdem, und er bekommt nur
  die Kasse: die Zeiten und den Lohn der offenen Stelle (07:00–13:00, 53 €). Samstags hat die keine
  Schicht, dann hängt nichts aus.
- **Abbruch:** Zurückgeben geht am Brett, auch mitten in der Schicht. Fehlt er 30 Minuten am Stück, ist
  die Schicht weg (Frist aus dem Projektplan). Beides kostet nichts, er bekommt die gearbeitete Zeit
  bezahlt, und im Kiosk kommt eine Stunde später eine Aushilfe.
- Nur ein Job zugleich, und wer die feste Stelle hat, bekommt keinen Aushang.
- Personalrechte hat er wie bei der Stelle ab einer Stunde vorher (Notiz 0063).
- Der Autopilot nimmt Vertretungen nicht von selbst an. Hat der Spieler eine angenommen, geht er hin.

### Oberfläche

Keine neue Anzeige. Am Brett steht nur dann eine Zeile mehr, wenn es eine Schicht gibt: „Job: Vertretung
08:03–18:03, Kiosk · 86,67 € Lohn“. Meldungen und Post nutzen die Wege aus den Notizen 0063 und 0064.

### Kennzahlen

Je Betrieb und Tag `vertretung_schichten` und `vertretung_lohn_cent`. Die Erwartung „Öffnungszeit“
entschuldigt einen Tag mit krankem Personal nur noch, wenn auch niemand einspringt.

### Zustand

| Typ | Inhalt | |
| --- | --- | --- |
| `Businesses::substitutes` (neu) | je Person höchstens eine Schicht (Betrieb, Rolle, Beginn, Ende, Anwesenheit), verwaiste Betriebe, Zähler | gespeichert |
| `MessageKind::GigShift` | Post zur angenommenen Schicht | gespeichert |
| `BusinessStaff` | enthält Aushilfen für ihre Schicht | abgeleitet |

`Role` bleibt, wie sie ist. `ai::agent_role` liefert für die Dauer der Schicht die Rolle des Betriebs;
Türen, Aktionswahl, Rufe und Ladenschluss fragen dort und brauchen keine Sonderregel. Wochenlohn und neue
Tagespläne folgen der eigenen Rolle.

Alte Stände laden ohne Vertretungen. War ein Betrieb darin schon verwaist, bleibt er zu: Der Stand sagt
nicht, ob es je Personal gab.

## Alternativen

- **Der Aushang hängt zuerst, und nur wenn ihn niemand nimmt, kommt jemand:** verworfen. Öffnung und
  Einkäufe hingen bis kurz vor der Schicht in der Luft, auch ohne Spieler.
- **Die Rolle der Aushilfe für einen Tag austauschen:** verworfen. Fällt der Montag hinein, bekäme sie
  den ganzen Wochenlohn, und der Tagesplan für morgen wäre falsch.
- **Auch bei einem von zwei Ausfällen eine Aushilfe:** verworfen, der Laden ist ja offen.
- **Nach einem Auszug fest einstellen:** gehört zur Neuvermietung und zum Arbeitsmarkt (M5).
- **Fester Tagessatz:** wäre eine Zahl mehr und passte nicht zu Schichten von 5 bis 10 Stunden.

## Folgen

### Messung

Dieselben Läufe mit der Regel, Lage „beide Verkäufer, Eigentümer repariert nie“:

| | vorher | nachher |
| --- | --- | --- |
| Kiosk „heute geschlossen“, Seeds 1–12 | 180 Tage | 0 |
| Kiosk offen je Lauf | 3605–5995 min | 14 290–14 365 min (voll: 14 400) |
| Vertretungen je Lauf | – | 12 bis 18, zusammen 185 |
| Lohn je Lauf | – | 1040 € bis 1560 € |
| Konto des Kiosks an Tag 28, Mittel der beiden mittleren Seeds | 5757,50 € | 9121,31 € |
| Läufe mit verletzten Erwartungen | 12 von 12 | 1 von 12 |

Der eine Verstoß (Seed 1): Die Verkäufer ziehen am Freitag kurz vor der Öffnung aus, und die Aushilfe ist
erst um 08:55 da. Das folgt aus dem Vorlauf von einer Stunde. In den übrigen fünf Lagen gab es vorher und
nachher keinen geschlossenen Tag.

### Andere Szenarien und Hashes

**Ohne Ausfall eines ganzen Betriebs ändert sich nichts.** Verglichen mit main 887cfd5 (mit Notiz 0092)
sind die CSV-Reports aller übrigen Szenarien bis auf die neuen Zeilen byteweise gleich, mit allen
Tages-Hashes: 22 Szenarien auf den Seeds 1–3, beide 56-Tage-Szenarien auf den Seeds 1–3,
`raeumung_spieler` und `last_300` auf Seed 1. Für Seed 1 über drei Tage sind es wie auf main, mit und ohne
`--nav grid`, `9d789c7560283a91` / `e23040d5a8d61df7` / `a35cd15624777309`. Kein Snapshot ändert sich.

Die Messung oben stammt von main f616689; mit eingemischtem main 887cfd5 sind die Werte nachher dieselben.

### Geänderte Tests

Drei Tests stellten „geschlossen“ über fehlendes Personal her. Jetzt käme dort jemand. Sie nehmen deshalb
zusätzlich die Arbeitslosen aus dem Viertel; was sie verlangen, ist gleich.

- `a_closed_shop_sells_nothing` prüft zusätzlich, dass der Kiosk wirklich zu ist.
- `fast_path_matches_full_run_with_sick_staff` läuft zweimal, ohne Arbeitslose und mit Vertretung.
- `bakery_with_all_staff_sick_may_stay_closed` hat ein Gegenstück bekommen, in dem die Bäckerei mit
  Vertretung öffnet.

### Geprüft durch Tests

- `city_sim/src/business/substitute/tests.rs`: Öffnung mit Vertretung in beiden Läden, Lohn, nur ein
  Ausfall, Wegzug (auch krank und mitten in der Schicht), Krankheit der Aushilfe, niemand übrig, nie
  Personal; der Spieler im Kiosk und in der Bäckerei, Abbruch in jedem Schritt, nicht gekommen, krank,
  Rechte, Autopilot; Ereignissprung mit und ohne Spieler, Hash.
- `city_sim/src/save/tests/substitute.rs`: gespeichert vor, in und nach der Schicht und verwaist; Stand von
  vor dieser Notiz.
- `city_headless/tests/vertretung.rs` (Release, Seeds 1–3) und Szenario `vertretung_28_tage` in CI.

## Vorläufig, Fragen an Peter

**Festgelegt (Peter, 2027-01-01):** Die Punkte 1, 2, 4, 6, 8 und 10 bleiben wie gebaut. Punkt 4 kommt nach dem
Spieltest noch einmal dran. Die übrigen sind vorläufig.

1. **Lohn** wie die Rolle, die fehlt (86,67 € und 84,53 €). Für den Spieler sind das im Kiosk gut vier
   Gelegenheitsjobs, aber für zehn Stunden. Empfehlung: so lassen, weil es selten vorkommt.
2. **Der Betrieb zahlt doppelt,** solange die Kranken Lohn bekommen. Empfehlung: so lassen; offen bringt er
   mehr ein, als die Aushilfe kostet.
3. **Der Lohn mindert die Sozialleistung nicht,** wie bei Gelegenheitsjobs. Empfehlung: so lassen.
4. **Aushang bei Krankheit nur nachts:** Gemeldet wird drei Stunden vor der Schicht. Im Kiosk hängt er
   etwa von 05:00 bis 07:00, in der Bäckerei von 02:00 bis 06:00. Der Spieler wird ihn selten sehen. Nach
   einem Auszug hängt er den ganzen Tag vorher. Empfehlung: erst einmal so lassen; sonst müssten sich Kranke
   schon am Vorabend melden, das ändert Notiz 0045.
5. **Kein Hinweis auf den Aushang** außerhalb des Bretts. Empfehlung: beim Spielen prüfen.
6. **In der Bäckerei nur die Kasse.** Empfehlung: so lassen, bis der Spieler backen kann.
7. **Steht der Spieler im Kiosk untätig herum,** wird niemand bedient, und er bekommt trotzdem Lohn, wie
   bei der Stelle (Notiz 0063, Frage 4). Empfehlung: so lassen.
8. **30 Minuten fehlen** kosten die Schicht, ohne weitere Folgen. Empfehlung: so lassen, bis es einen
   Ruf gibt.
9. **Eine Stunde Vorlauf** für die Aushilfe und für den Spieler. Empfehlung: so lassen.
10. **Nach einem Auszug** kommt auf Dauer jeden Tag jemand anderes. Empfehlung: so lassen bis M5.
11. **Abwechselnd nach Spieltag,** nicht nach Eignung oder Geldnot. Empfehlung: so lassen.
12. **Der Autopilot nimmt Vertretungen nicht an.** Empfehlung: so lassen, sonst verschieben sich seine
    Nächte.

Noch nicht geprüft: von Hand gespielt hat es niemand, und Bilder gibt es keine.
