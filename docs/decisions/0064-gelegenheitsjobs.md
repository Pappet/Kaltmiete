# 0064 – Gelegenheitsjobs am Schwarzen Brett

- **Status:** vorgeschlagen, zwölf Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-29
- **Phase:** 4 (M4, Aufgabe 4.8, Issue #170 Teil A)
- **Ergänzt:** 0028 (Handwerker), 0050 (Der Spieler als Agent), 0058 (Autopilot)
- **Bezug:** 0019 (Geld), 0026 (Lieferung), 0035 (Möbel), 0046 (Tragen), 0051 (Speicherstand),
  0057 (Postfach), 0062 (Tagesrückblick), 0063 (Feste Stelle)

> **Ergänzt durch Notiz 0066 (2026-12-30):** Kisten nimmt der Spieler von Hand sofort auf und stellt sie sofort
> ab. Brett, Regal und Kisten haben Modelle, seit #277 auch die Palette.
>
> **Ergänzt durch Notiz 0094 (2027-01-01):** Teil B, die Vertretung, hängt am selben Brett.

## Kontext

Wer keine Stelle hat, soll jeden Tag etwas verdienen können („Keine Sackgassen“). Zwei Jobs reichen
dafür: Kisten schleppen und eine kleine Reparatur. Nur der Spieler nimmt sie an. Das Viertel darf nicht
darauf angewiesen sein, dass er es tut. Die Zahlen sind Empfehlungen aus Frage 9 in #178. Die
Vertretung in der Bäckerei (Teil B) gehört nicht hierher.

## Entscheidung

### Das Brett

- Es steht im Gemeindezentrum, das immer offen ist. Um 04:00 hängt höchstens ein Job jeder Art aus,
  um 20:00 kommen beide ab. Zieht der Spieler tagsüber ein, hängen sie ab dann. Es gibt keinen Zufall.
- Annehmen und zurückgeben sind Interaktionen am Brett (`gig.*`, je 1 min). Er hat höchstens einen
  Job, auch keinen zweiten derselben Art am selben Tag. Abbrechen kostet nichts. Ist der Aushang weg,
  bevor die Minute um ist, erfährt er das.
- Ob ein Schritt erlaubt ist, steht im Vertrag: `Effect::Gig(…)` trägt den Schritt, `GigRights` am Akteur
  sagt, ob er ihn darf. Türen, Schätzung und Aktionswahl fragen dieselbe Stelle.
- Der Job öffnet ihm das Lager oder die Wohnung mit dem Mangel, bis er fertig oder verfallen ist. Dort
  darf er nur, was zum Job gehört, also weder schlafen noch duschen. Im Autopilot gilt der Ladenschluss
  auch für ihn, außer er arbeitet gerade am Job.

### Kisten

- Sechs Kisten stehen auf einer Palette vor dem Kiosk und sollen ins Regal im Lager. Er trägt eine nach
  der anderen, mit beiden Händen. Es gibt den Job an jedem Tag, an dem der Kiosk öffnet, also nicht sonntags.
- **Die Kisten sind nur Verpackung.** Es sind echte Posten des Ladens, aber ohne Preis. Bestellung,
  Lieferung und Buchung des Ladens (Notiz 0026) laufen wie bisher, ob er trägt oder nicht. Nichts wird
  doppelt gebucht, und kein Regal bleibt leer, weil er nicht kommt.
- Bezahlt wird nach der letzten Kiste, aus der Außenwelt.
- `F` stellt eine Kiste zurück auf die Palette, wenn er sonst nichts tut. Das Zurückgeben des Jobs und
  das Einschalten des Autopilots tun dasselbe. Ablegen oder einlagern kann er sie nirgends. Was
  schon im Regal steht, zählt weiter.
- Um 20:00 holt der Großhandel alle Kisten ab, auch die im Regal.

### Kleine Reparatur

- Es ist der älteste offene, gemeldete Mangel an Heizkörper, Wasserhahn oder Bett. Nicht aus hängt er
  in der Wohnung des Spielers, bei einem Eigentümer, der nie etwas machen lässt oder den Lohn nicht
  hat, und wenn schon ein Handwerker zugeteilt ist.
- Ausgehängt hält er nichts auf: Der Eigentümer bestellt wie immer. Erst mit der Annahme bestellt er
  nicht mehr, und ein Auftrag, der noch in der Schlange steht, wird ohne Kosten zurückgezogen. Der Lohn
  bleibt dafür reserviert.
- Gibt der Spieler zurück oder ist es 20:00, bestellt der Eigentümer im nächsten 5-Minuten-Takt. Der
  Handwerker beginnt nach dem Verfall erst am nächsten Arbeitstag, nach einem Samstag am Montag.
- **Derselbe Mangel hängt danach nie wieder aus** (`GigBoard::passed`). Sonst könnte tägliches Annehmen
  den Handwerker für immer aufhalten, denn jede Annahme zieht seinen Auftrag zurück.
- Den Lohn zahlt der Eigentümer. Werkzeug und Teile sind gestellt. Der Zustand danach ist derselbe wie
  beim Handwerker mit einfacher Qualität (55–95 von 100).

### Geld

20 € je Job, sofort in die Haushaltskasse. Die Kisten zahlt `FlowCategory::OddJobs`, im Report die Zeile
`gelegenheitsjobs`: höchstens 20 € am Tag, denn es gibt höchstens einen Aushang. Im Rückblick steht
„Gelegenheitsjobs“ (`RecapKind::Gig`). Als Einkommen für die Sozialleistung zählt der Lohn nicht, die
rechnet allein mit den Einkommen der Rollen.

### Autopilot

Vier Tasks (`tasks.ron`) führen ihn durch dieselben Schritte. Sie werben mit dem Bedürfnis nach
Haushalt. Eine Kiste fängt er immer an der Palette an. Ein Schritt am Job beginnt nicht,

- solange Hunger, Durst, Blase oder Hygiene unter 30 liegt (`pre_shift_floor`, Notiz 0053) und er
  gerade etwas dagegen tun kann. Kann er das nicht, arbeitet er: Wer Hunger und kein Geld hat, muss es
  verdienen können.
- in der Stunde vor dem Aufbruch zur Schicht. Dort kann er sich danach stundenlang nicht waschen.

Ohne diese Regeln nahm der Job ihm das Waschen: Die Hygiene lag bis 250 min am Stück unter 10.

### Oberfläche

Keine neue dauernde Anzeige.

- Am Brett nennt jede Zeile Arbeit, Ort und Lohn: „Job: 6 Kisten tragen, Kiosk · 20,00 € Lohn“. Eine
  Art, die nicht aushängt, steht gesperrt da, mit der Zeit des nächsten Aushangs. Dort wählt nur `Q`, damit `E` nichts versehentlich beginnt.
- Solange der Job läuft, nennen die Meldungen den nächsten Schritt. An der Palette ohne Job steht, dass
  es ihn am Brett gibt.
- Ort, Frist und fehlende Kisten stehen in der Post, solange der Job läuft. Danach verschwindet der Brief. So
  gibt es höchstens einen, und er verdrängt keine Mahnungen. Im Rückblick bleibt der Lohn.
- Die Kisten sind zu sehen: auf der Palette, im Regal und in seinen Händen.
- Brett, Palette und Regal sind Quader ohne Modell.

### Zustand

| Typ | Inhalt | |
| --- | --- | --- |
| `GigBoard` (neu, Ressource) | Tag des letzten Aushangs, Palette und Regal des Kistenjobs, Mangel der Reparatur, angenommene Art, liegen gelassene Mängel | gespeichert |
| `Items` | Kisten `delivery_crate` | gab es |
| `MessageKind::GigCrates`, `GigRepair` | zwei Arten Post | gespeichert |
| `GigRules`, `GigRights` | Werte aus `balance.ron`, Rechte des Akteurs | abgeleitet |

Wie viele Kisten fehlen, steht nirgends extra: Es sind die auf der Palette und in seiner Hand.
Aushängen und Verfall liegen auf vollen Stunden, die der Ereignissprung ohnehin rechnet.

**Ohne Spieler ändert sich kein Hash.** Das Brett bleibt leer, und Objekte mit dem Tag `gig` zählen nur mit
Spieler zum Zustand; ein Test prüft, dass sie sich ohne ihn nie ändern. Verglichen mit dem Stand davor:
`--check-determinism --days 3` mit und ohne `--nav grid`, `maengel_7_tage`, `pfand_7_tage` und `lod0_3_tage`.

Alte Stände laden mit leerem Brett und bekommen Brett, Palette und Regal aus dem Content; der
nächste Takt hängt die Jobs des Tages aus.

## Alternativen

- **Der Spieler trägt die echte Lieferung:** verworfen. Kommt er nicht, fehlt dem Kiosk Ware, oder es
  bräuchte einen zweiten Weg dafür.
- **Der Aushang hält den Handwerker auf, bis ihn jemand annimmt:** verworfen. Dann warteten Mieter auf einen
  Spieler, der nicht am Brett war.
- **Eine Bedingung `Condition::Gig` im Content:** verworfen. Man könnte sie dort vergessen; am Effekt
  geht das nicht.
- **Geld je Kiste:** verworfen, dann brächte ein halber Job Geld, und die Tagesgrenze wäre schwerer zu sehen.

## Folgen

- `MayModify` ist jetzt mit Spielermodus erlaubt, wenn die Interaktion `Gig(Repair)` trägt.
- Eine Grundfläche ohne Modell gab es bisher nicht (Notiz 0035); die drei neuen Typen haben eine.
- Szenario `gelegenheitsjobs_8_tage` für CI, Vorlage `kistenjob`.

### Messung

Acht Tage im Autopilot, Seeds 1 / 2 / 3, zu Beginn ein kaputter Wasserhahn (2026-12-29):

| Lage | Kisten | Reparatur | Lohn der Stelle | Einkäufe in 7 Tagen |
| --- | --- | --- | --- | --- |
| ohne Stelle | 140 / 140 / 140 € | 20 / 0 / 0 € | – | 87,51 / 92,33 / 92,34 € |
| mit Stelle | 140 / 140 / 140 € | 0 / 0 / 0 € | 265 € | 49,25 / 42,63 / 45,80 € |
| nimmt nichts an | 0 | 0 | – | 0 |

Ohne Stelle verdient er in den ersten sieben Tagen 140 / 120 / 120 € und gibt 87 bis 92 € für Einkäufe
aus. Die Sozialleistung bleibt mit und ohne Jobs bei 150 €. Mit Stelle versäumt er keine Schicht so weit,
dass es eine Verwarnung gibt. Wo 0 € für die Reparatur stehen, war der Handwerker schneller.
Mit Stelle ist er das am ersten Tag immer, weil der Spieler erst nach der Schicht ans Brett geht.

Längste Zeit am Stück mit Hygiene unter 10, Seeds 1–12, höchster Wert:

| Szenario | ohne Jobs | Jobs ohne die Regeln | Jobs mit den Regeln |
| --- | --- | --- | --- |
| `autopilot_8_tage` | 35 min | 250 min | 35 min |
| `aushilfe_8_tage` | 25 min | 160 min | 55 min |
| `gelegenheitsjobs_8_tage` | 60 min | 195 min | 30 min |

Er schafft weiter jeden Kistenjob, an Arbeitstagen bis spätestens 15:14.

### Geprüft durch Tests

- `city_sim/src/player/gig/tests.rs`: Aushang und Verfall über eine Woche, Einzug tagsüber, beide Jobs auf
  den Cent, Abbruch in jedem Schritt, Frist mitten im Schritt, Wegzug, angenommen und nicht gekommen,
  mehrere Tage annehmen und nicht kommen, zu spät angenommen, Post, Ladenschluss, Zugang nur für den Job,
  was als Reparatur aushängt, Übernahme durch den Autopilot, Speicherstand,
  Ereignissprung, Hash.
- `city_sim/src/ai/tests.rs`: Der Job wartet nur, wenn es Abhilfe gibt.
- `city_headless/tests/gelegenheitsjobs.rs` (Release): ohne Stelle, mit Stelle, ohne anzunehmen; je acht Tage auf
  Seeds 1–3 mit Tagesgrenze, Hygiene, Geld- und Warenerhaltung; voller Lauf gegen Ereignissprung.
- `city_sim/src/save/tests.rs`: Stand ohne Brett und Möbel lädt; ohne Palette oder Regal endet der Kistenjob.
- `city_content`: Ladeprüfung der Jobs. `city_view`: Kistenjob mit den Tasten, Texte, Quader der Kisten.

## Vorläufig, Fragen an Peter

1. **20 € je Job.** Empfehlung: so ausprobieren.
2. **Sechs Kisten,** im Spiel rund eine Stunde. Empfehlung: ausprobieren, ob das von Hand zu lang wird.
3. **Beide Jobs gehen am selben Tag** nacheinander, zusammen 40 €. Empfehlung: so lassen.
4. **Frist 20:00.** Empfehlung: so lassen.
5. **Die Kisten sind nur Verpackung.** Empfehlung: so lassen.
6. **Sonntags gibt es keine Kisten,** höchstens eine Reparatur. Empfehlung: so lassen.
7. **Heizkörper, Wasserhahn und Bett** gelten als kleine Reparatur, der Herd nicht. Empfehlung: so lassen.
8. **Der Eigentümer zahlt nur den Lohn,** kein Material. Für ihn ist der Spieler billiger als der
   Handwerker. Empfehlung: für jetzt so lassen.
9. **Wer annimmt und nicht kommt,** lässt einen Mieter bis zum nächsten Arbeitstag warten, einmal je Mangel und
   ohne Folgen. Empfehlung: so lassen, bis es einen Ruf gibt.
10. **`F` stellt die Kiste sofort zurück** auf die Palette, auch von weit weg. Empfehlung: so lassen.
11. **Der Lohn mindert die Sozialleistung nicht,** der Lohn der Stelle schon (Notiz 0063). Empfehlung: so lassen.
12. **Im Autopilot nimmt er jeden Tag an,** was aushängt. Empfehlung: so lassen.
