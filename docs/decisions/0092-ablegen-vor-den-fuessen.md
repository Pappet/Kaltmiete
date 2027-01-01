# 0092 – Ablegen vor den Füßen, nie in Möbeln

- **Status:** vorgeschlagen, fünf Punkte vorläufig
- **Datum:** 2027-01-01
- **Phase:** 3 (M3, Aufgabe 3.12, Issue #127, Rest)
- **Bezug:** weicht vorläufig von 0046 (Frage 6) ab; baut auf 0081 (Ablagepose) und 0089 (Ansicht)
  auf; 0075 (Kulisse), 0073 (ein Thread)

## Kontext

Bewohner und Laufkundschaft legten ihre Sachen an einen zufälligen Punkt im Raum. Seit 0089 sieht man
das: Flaschen steckten in Betten und Schränken, und wer vor den Augen des Spielers etwas ablegte, ließ
es drei Meter weiter erscheinen. Nur was der Spieler ablegt, rückte schon auf freien Boden (0081).

## Entscheidung

### Freier Boden für alle (`city_sim::goods::ground`)

- Die Versetzung des Spielers gilt jetzt für **jede** Ablage: Bewohner, Laufkundschaft, Spieler,
  Autopilot. Es gibt nur diese eine Fassung. Gesperrt sind Möbel, Türöffnungen und Treppen, dazu der
  Rand an der Wand. Es gilt der nächste freie Punkt, bei Gleichstand das kleinere x, dann y.
- Die Flächen sind eine abgeleitete Ressource aller bevölkerten Viertel, gebaut beim Bevölkern und beim
  Laden. Sie stehen weder im Hash noch im Spielstand.
- Gezogen wird wie bisher aus `drop_rng`. Versetzt wird danach, die Zufallsfolge bleibt dieselbe.

### Mit Körper vor die Füße (LOD 0)

- Hat der Bewohner einen Körper, legt er **40 cm vor dessen Füßen** ab: in Laufrichtung, am Slot in
  dessen Blickrichtung, sonst zur Raummitte hin, so wie ihn die Ansicht blicken lässt. Auch dieser Punkt
  rückt auf freien Boden, dazu 12 cm neben das, was dort schon liegt. Die Drehung bleibt die gezogene.
- Beim Aufheben geht der Körper zum Gegenstand und bleibt 40 cm davor stehen, auch am Ende einer Reise.
- Alles ist ganzzahlig. Blickrichtungen am Slot runden dafür auf 45°.

### Die Pose hängt damit an der LOD-Stufe

Das ist die Abweichung von 0046: Dort lag Abgelegtes in jeder Stufe am selben Punkt. Ausgenommen sind
**nur x, y und Drehung** dessen, was ein Bewohner mit Körper abgelegt hat. Raum, Zeitpunkt, Eigentümer,
Status und Reihenfolge sind in jeder Stufe gleich.

Nachspielen, Ereignissprung, Speichern und Laden bleiben exakt: Der Fokus kommt aus Intents, und die
Pose steht im Zustand und im vollen Hash.

Der Vergleich mit LOD 2 (`state_hash_masked`) wird dafür nicht gröber. Im Test merkt sich die
Simulation zu jeder solchen Ablage die Pose ohne Körper (`BodyDrops`) und rechnet den maskierten Hash
mit ihr. Im Spiel gibt es diese Liste nicht.

**Kein Bewohner entscheidet nach der Pose.** Sie lesen:

| Stelle | Wofür |
|---|---|
| `player::hands` | Reichweite des Spielers |
| `nav::beside_item` | wohin der Körper in LOD 0 geht |
| `goods::ground::before_feet` | Abstand beim Ablegen in LOD 0 |
| `goods` (Hash, Invarianten, Ladeprüfung) | Zustand, liegt im Raum |
| `city_view`, `city_monitor`, Berichte | Anzeige |

Sammler und Stadtreinigung wählen nach Raum, ID und Liegezeit.

## Alternativen

- **Auch ohne Körper vor die Füße:** In LOD 2 steht niemand an einem Punkt. Man müsste einen erfinden,
  und er passte nach dem Aufstufen doch nicht zum Körper.
- **Nur die Ansicht versetzt:** Dann läge der Gegenstand im Bild woanders als in der Simulation, und der
  Spieler griffe daneben.
- **Den maskierten Vergleich ohne lose Posen rechnen:** einfacher, prüfte aber weniger.

## Folgen

- Die Hashes ändern sich, sobald ein Stück aus einem Möbel rückt, auch ohne LOD 0. In `mini` ist das mit Seed 1 am
  zweiten Tag der Fall. Mit und ohne `--nav grid` sind sie ohne Fokus gleich.
- Jeder Weltaufbau möbliert einmal für die Flächen (`city_graybox::furnish`), bisher nur mit Spieler. Dafür
  flutet die Erreichbarkeitsprüfung beim Platzieren jede zusammenhängende Fläche nur noch einmal statt je Tür,
  mit demselben Ergebnis. Das Versetzen selbst kostet fast nichts.
- Was vor dieser Änderung abgelegt wurde, bleibt in alten Spielständen liegen, wo es liegt.
- **Kulisse zählt weiter nicht** (0075: kein Hash hängt von ihr ab). Auf dem Gehweg kann eine Dose in der
  Telefonzelle landen. Vorschlag für später, ohne Hash: Die Ansicht rückt ein Stück, das in Kulisse steckt,
  an deren Rand. Dann weichen Bild und Griffpunkt um bis zu einen halben Meter ab. Oder der Content stellt
  Kulisse nur, wo niemand ablegt.
- Sammler in einer Außenzone suchen die ganze Zone ab (`area.collect_deposit`) und gehen nicht zu den
  einzelnen Flaschen.

## Vorläufig, Fragen an Peter

1. **Darf die Ablagestelle davon abhängen, ob jemand zusieht?** Vorläufig ja, mit den Grenzen oben.
2. **Sind 40 cm vor den Füßen richtig?** Vorläufig ja, beim Ablegen wie beim Aufheben.
3. **Sind 12 cm Abstand zum Nächsten richtig?** Vorläufig ja. So entstehen Grüppchen statt Stapel.
4. **Soll das Aufheben im selben Raum warten, bis der Körper da ist?** Vorläufig nein. Der Griff dauert
   2 bis 5 Spielsekunden; ist der Weg länger, verschwindet der Gegenstand vor der Ankunft. Warten änderte
   die Dauer und damit den Ablauf je LOD-Stufe.
5. **Darf etwas in der Kulisse stecken?** Vorläufig ja, siehe Folgen.
