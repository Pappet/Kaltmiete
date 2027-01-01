# 0083 – Kulisse: Vorlagen je Raumart

- **Status:** vorgeschlagen, sechs Punkte vorläufig
- **Datum:** 2027-01-01
- **Phase:** 4 (Issue #273)
- **Ergänzt:** 0075 (Kulisse)
- **Ergänzt durch:** 0090 (Küchen und Bäder, Felder `within` und `only_homes`)
- **Berührt:** 0035 (Posen), 0036 (Navigation), 0055 (Möbelmodelle)

## Kontext

Notiz 0075 kennt nur einzelne Einträge mit festen Koordinaten. Für 13 bewohnte Wohnungen wären
das rund 350 Zeilen von Hand. Sie haben fast denselben Grundriss, aber ein bis vier Betten und
gespiegelte Türen. Jedes Möbel mit Funktion, das dazukommt (#272, #274), rückt die anderen und
ließe einen Teil der Koordinaten ungültig werden.

## Entscheidung

**1. Vorlagen neben den Einträgen.** Eine Datei unter `content/decor/<viertel>/` darf neben
`decor` auch `templates` nennen. Eine Vorlage gilt für alle Räume einer Art (`kind`), in
Wohnungen nur für die von Haushalten. Leere Wohnungen und die des Spielers bleiben, wie sie sind.

**2. Gruppen statt Koordinaten.** Eine Gruppe ist ein Prop mit dem, was dazugehört, etwa ein
Tisch mit Stühlen und Tassen. `place` sagt, wo sie hingehört:

| `place` | Platz |
| --- | --- |
| `Wall(near)` | Rücken an der Wand, zuerst in Ecken und neben Möbeln (1 cm Fuge), 0,5 m davor frei |
| `Free(near)` | im Raum, ringsum `clear` frei |
| `Hang(height, near)` | an der Wand; mit `height: 0` daran gelehnt |
| `Window(height)` | vor jedem Fenster |
| `Beside(object, spots)` | am Boden bei jedem Möbel dieses Typs, der erste freie Punkt |
| `OnTop(object, y, spots)` | auf jedem Möbel dieses Typs |

`near` nennt einen Objekttyp: Nahe Plätze kommen zuerst, und fehlt er im Raum, entfällt die
Gruppe. Teile stehen mit `On` auf dem Prop oder mit `y` in einem Fach, mit `Beside` daneben.
Ein Stuhl darf unter seinen Tisch ragen.

**3. Platz zählt, wenn der Validator dort nichts fände.** Die Suche
(`city_graybox::placement::decor::fill`) benutzt dieselben Prüfungen wie die Befunde: Möbel,
Türvorzonen, Freiquadrate, Lichtschalter, Wege zu jedem Slot und Portal. Findet ein Stück keinen
Platz, entfällt es ohne Befund. Zwei Regeln gelten nur für Vorlagen:

- Nichts, was über die Fensterbank ragt, steht näher als 0,6 m vor einem Fenster.
- Es entsteht keine Nische, in der der Spieler stehen kann (Radius 0,28 m), die nächste
  erreichbare Stelle der Navigation aber weiter als 0,4 m weg ist. Sonst spränge sein Körper beim
  Wechsel in den Autopilot. Einzelne Einträge prüft darauf nur `autopilot_lod0`.

**4. Reihenfolge:** Möbel, alle einzelnen Einträge, dann die Vorlagen nach Dateiname, darin die
Gruppen der Reihe nach. Was früher kommt, hat die freie Wahl.

**5. Auswahl aus dem Schlüssel.** Welches der Props, ob überhaupt (`percent`) und welcher von
gleich guten Plätzen folgt aus dem Schlüssel des Raums und der ID der Gruppe (FNV-1a und
SplitMix64, ganze Zahlen). Eine neue Gruppe ändert die Auswahl der anderen nicht, höchstens
ihre Plätze. Uhr und Zufall der Simulation kommen nicht vor.

**6. Zwei neue Lagen für einzelne Einträge:** `OnDecor` stellt etwas auf oder in andere Kulisse,
auch mitten im Raum. `curtain: true` an `OnWall` erlaubt den Platz vor einem Fenster; ein Vorhang
ist nie im Weg.

**7. Vor Bett, Sofa und Toilette bleibt Platz** (Regel 5, für alle Kulisse). Den Möbeln genügt
einer von drei Zugängen (Notiz 0035). Am ersten setzen sich die Figuren aber hin, und dort kniet,
wer das Bett repariert. Kulisse darf ihn deshalb nicht versperren.

**8. Bruchbude von Hand,** karg: Stuhl als Nachttisch mit Tasse, Koffer, offener Karton. Mitte und
Ostwand bleiben frei für Leergut (#177).

## Für die Küchen und Bäder (#274)

Eine eigene Datei mit eigenen Vorlagen genügt, ohne Rust:

- Heißt sie `kuechen_baeder.ron`, kommt sie vor `wohnungen.ron` dran. Dann bekommt die Küche die
  Plätze am Herd, und Regal oder Pflanze weichen aus.
- Küche und Wohnzimmer sind derselbe Raum, also `kind: "living"`. Bäder haben `kind: "bath"`.
- `Wall(near: Some("stove"))` stellt den Unterschrank bündig neben den Herd. Geschirr kommt mit
  `On` darauf, der Hängeschrank mit `Hang(height: 1.45, near: Some("stove"))` darüber und der Topf
  mit `OnTop(object: "stove", y: 0.91, spots: […])` auf den Herd.
- Die Küche der Bruchbude steht von Hand in `a_flat_2.ron`.

Was wo steht, druckt `cargo test -p city_graybox --test wohnungen -- --nocapture`.

## Alternativen

- **Alles von Hand, Koordinaten im Content:** Genau zu steuern, aber jede Änderung an Möbeln
  bricht viele Einträge, und #274 begänne von vorn.
- **Ein Skript erzeugt die Einträge:** Es müsste Möbelposen, Türzonen und Wege noch einmal
  rechnen, und die erzeugte Datei veraltete bei jeder Möbeländerung.
- **Die Automatik der Möbel (Notiz 0035) mitbenutzen:** Sie verteilt auf die leerste Wand und
  kennt weder Gruppen noch Fenster noch Auswahl. Ihre Posen dürfen sich nicht ändern.

## Folgen

- Kein Eintrag nennt mehr, was genau in einer Wohnung steht. Wer ein einzelnes Stück will,
  schreibt einen Eintrag; die Vorlage weicht aus.
- Kommt ein Möbel dazu, kann Kulisse im selben Raum umziehen oder entfallen. Das ändert keinen
  Spielstand, sie steht in keinem.
- Kulisse im Weg ändert die Wege in LOD 0. Ohne Körper bleiben alle Hashes gleich.
- Zahlen zu Dreiecken und Festhängern stehen im Pull Request.

## Fragen an Peter

Alles vorläufig, von der Sitzung entschieden:

1. **Ist es so voll genug,** oder sollen die großen Wohnzimmer mehr bekommen?
2. **Vorhänge** hängen an den meisten freien Fenstern und sind nicht im Weg. In Ordnung?
3. **Getränke und Essen auf Tischen** sind Kulisse. Man kann sie nicht nehmen, und leere Flaschen
   dort bringen kein Pfand. Stört das neben echtem Leergut?
4. **Lampen fehlten** bis #278. Erledigt mit Notiz 0085.
5. **Die Auswahl hängt nur am Raum,** nicht an den Bewohnern. Rentner und Familien richten sich
   also gleich ein.
6. **Nach einem Auszug bleibt die Kulisse stehen,** auch wenn die Wohnung dann leer ist.
