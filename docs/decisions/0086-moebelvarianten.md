# 0086 – Möbelvarianten mit eigenem Objekttyp

- **Status:** vorgeschlagen, vier Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2027-01-01
- **Phase:** 4 (Issue #272)
- **Ergänzt:** 0035 (Grundflächen), 0046 (Mülleimer, Frage 17), 0054 (Liegehöhe), 0055 (Möbelmodelle)
- **Bezug:** 0028 (Reparaturen), 0047 (Pflichtobjekte), 0051 (Geänderter Content beim Laden)

## Kontext

Notunterkunft, Bruchbude, Küchen und Straße zeigten dieselben Modelle wie alle anderen Orte. Vier
fertige Modelle sind Varianten von Möbeln, die es schon gibt.

## Entscheidung

**1. Je Variante ein eigener Objekttyp** mit Tags, Interaktionen und Verschleiß des Originals und
eigener, gemessener Grundfläche.

| Typ | statt | wo in `mini` | Stück |
| --- | --- | --- | ---: |
| `bed_metal` | `bed` | Notunterkunft, Bruchbude | 5 |
| `kitchen_sink` | `faucet` | alle Wohnküchen, auch Bruchbude und C3 | 15 |
| `street_trash_can` | `trash_bin` | fünf Gehwege, Haltestelle | 6 |
| `crt_tv` | `tv` | Wohnungen, in denen nur Rentner und Arbeitslose wohnen: A3, A4, B2, B5, C2 | 5 |

- **IDs der Objekte bleiben** (`a_flat_2_faucet`, `trash_bin_a`). Szenarien, Aufnahmen und der Zufall
  je Objekt hängen an ihnen.
- **Interaktionen bleiben** (`faucet.drink`, `trash_bin.search`), also auch ihre Namen im HUD. Die
  Überschrift darüber, Post, Aushänge und Monitor nennen den Namen des Typs: „Küchenspüle ist kaputt“.
  Der Röhrenfernseher heißt dort „Röhren-TV“, das lange Wort passte nicht in die Zeile des Postfachs.
- **Wasserhahn** bleibt in Personalräumen, Werkstatt, Notunterkunft und Waschraum, **Fernseher** bei
  allen mit Arbeit im Haushalt.

**2. Slots stehen passend zum Maß.** An der Spüle steht man vor dem Becken, 0,22 m links der Mitte,
und 0,70 statt 0,60 m vor dem Ursprung, weil sie tiefer ist. Am Papierkorb sind es 0,55 statt 0,70 m.

**3. Das Volumen des Papierkorbs bleibt 40** wie bei der Tonne, damit sich die Pfandmengen nicht
ändern. `trash_bin` bleibt als Typ, steht aber nirgends mehr als Objekt.

**4. Was den Typnamen nennt:** `maintenance.repairs` und `urgent` in `balance.ron`, die Farbe der
Kästen, die Plätze der Figuren und die Quellen für Schmutz in `materials.ron`. Mietminderung und
Zufriedenheit gehen nach Tags und brauchen nichts.

**5. Liegehöhe am Metallbett:** 0,52 m (Kissen; die Decke liegt 0,46 m hoch) statt 0,58 m, und 3 cm
weiter hinten.

## Folgen

- **Verlauf:** Ohne Körper in LOD 0 ändert sich nur der Name des Typs. Die Berichte von 19 Szenarien
  auf je drei Seeds sind vorher und nachher gleich, wenn man die Typnamen zurückübersetzt. Der
  Zustands-Hash ändert sich, weil er den Typnamen enthält. In LOD 0 gehen die Körper andere Wege.
- **Zähler je Typ** (Ausfälle, Meldungen, Reaktionszeit im Report) trennen Wasserhahn und Spüle sowie
  beide Betten.
- **Posen in `mini`:** Der Fernseher neben der Spüle rückt um bis zu 50 cm. Sonst bewegt sich nur, was
  selbst getauscht ist.
- **Ältere Spielstände laden.** Das Objekt steht mit anderem Typ da, also gilt es als entfernt und neu
  aufgestellt (Notiz 0051). Die 31 Möbel stehen mit dem Startzustand aus dem Content da, ein offener
  Defekt daran ist behoben, ein Auftrag dazu endet ohne Kosten. Wer darin schläft, wacht auf. Leergut
  in den sechs Tonnen geht verloren, in den geprüften Ständen höchstens 6 Stück. Alles steht im
  Ladebericht. Geprüft mit 27 Ständen von vor und 56 von
  nach #306.
- **Rechenaufwand:** 1,0 % mehr Instruktionen als main bei gleicher Zahl an Schedule-Läufen. Der
  Katalog schlägt Objekttypen nach ihrem Namen nach und hat vier Einträge mehr.
- **Kulisse nach Vorlagen** (Notiz 0083): kein Stück fällt weg, in den Wohnzimmern rücken einige, weil
  die Spüle breiter ist.
- **Esstische mit 0,9 statt 0,7 m Platz ringsum.** Der Weg vom Herd um den Tisch ins Schlafzimmer war
  in B1 schon vorher so lang, dass der Körper in LOD 0 genau die erlaubten 24 Ticks zu spät kam. Neben
  der Spüle rückte der Tisch um 20 cm, und es wurden 27. Mit 0,9 m sind es auf sechs Seeds höchstens
  16, ohne Tisch wären es 12. Die Grenze im Test bleibt. Alle 13 Tische finden weiter Platz.
  0,8 m hätte dafür auch gereicht, stellt in B2 aber den Wäscheständer in die Raummitte: Beim Rennen
  trägt es den Spieler dann in der Kurve gegen die Sofaseite, und `mini_rundgang` meldet das Abgleiten
  als Hängen.
- **Dreiecke der Möbel in `mini`:** 21 288 mehr, gerechnet aus dem Katalog: Metallbett 9 330,
  Papierkorb 6 048, Spüle 3 030, Röhrenfernseher 2 880. Die Bildrate ist nicht gemessen.

## Alternativen

- **Modell je platziertem Objekt** statt eigener Typen: Grundfläche und Slots hängen am Typ und müssten
  dann auch je Objekt stehen.
- **Den Zustand beim Laden auf den neuen Typ übertragen:** bräuchte eine Liste, welcher Typ welchen
  ersetzt. Lohnt sich erst, wenn es viele Stände gibt, an denen jemand hängt.

## Fragen an Peter

1. **Bruchbude mit Metallbett statt Matratze am Boden?** Vorläufig ja.
2. **Papierkorb an allen sechs Stellen?** Vorläufig ja. Damit wäre auch Frage 17 aus Notiz 0046
   beantwortet.
3. **Röhrenfernseher auf dem Boden?** Das Modell hat kein Möbel darunter, anders als der
   Flachbildschirm. Vorläufig ja, mit den Maßen aus dem Issue. Empfehlung: ein kleiner Tisch im Modell;
   das ändert nur die Höhe und keine Hashes.
4. **Röhrenfernseher nur, wo niemand im Haushalt Arbeit hat?** Vorläufig ja.
