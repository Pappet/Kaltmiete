# 0043 – Zugangssperren für den Spieler

- **Status:** vorgeschlagen
- **Datum:** 2026-12-23
- **Phase:** 3 (M3, Aufgabe 3.8, Issue #123)
- **Bezug:** 0035 (Kollider), 0040 (Protokoll), 0041 (First-Person, Türblätter);
  Issue #114 (Schlösser knacken); Projektplan, „Abgeschlossene Türen“

> **Nachtrag 2026-12-27 (Aufgabe 4.1, Notiz 0050):** Der Spieler ist jetzt ein Agent.
> Seine Türen richten sich nach dessen Zugang (`SimWorld::player_access`), nach einer
> Räumung nach dem Zugang ohne Wohnung (`access::visitor_access`). Die Sperren sind in
> Läufen mit Spieler immer an, ohne Spieler gibt es keine. `--locks`, die Taste `K` und
> `household_access` entfallen; was unten dazu steht, gilt nicht mehr. An der Tabelle der
> Türen ändert sich nichts: Neu gemessen sind am Di um 07:10 21 Türen gesperrt, höchstens
> 22. In Aufnahmeserien mit der Zeile `spieler` gelten die Sperren ebenso.

> **Nachtrag 2026-12-30 (#247, Notiz 0068):** Der Spieler öffnet Türen jetzt mit `E`, nur
> Ladentüren gehen von selbst auf. Dieselbe Fläche hält ihn auch an Türen auf, die nur zu
> sind; dort steht „E öffnen“. Die Zugangsregeln und die Tabelle bleiben.

> **Nachtrag 2027-01-01 (#176):** **Festgelegt (Peter, 2027-01-01):** An einem geschlossenen Laden steht,
> wann er öffnet: „Öffnet 08:00“, „Öffnet morgen 08:00“, „Öffnet Mo 08:00“. An allen anderen gesperrten
> Türen bleibt „Abgeschlossen“. Für heute und morgen gilt der Öffnungsplan der Simulation, mit
> Krankmeldungen und Aushilfen (Notiz 0094), danach die Öffnungszeit. Hat der Betrieb an einem dieser
> beiden Tage trotz Öffnungszeit niemanden und steht keine Öffnung fest, bleibt es bei „Abgeschlossen“.

## Kontext

Bewohner prüfen den Zugang im Ortsgraphen: fremde Wohnung, nur Personal,
Öffnungszeiten. Der Spieler läuft mit einem Körper durch das Viertel, und seine
Türen waren immer offen, auch die der Bäckerei nachts. Der Projektplan will
abgeschlossene Türen über den Portal-Zustand und eine unsichtbare Fläche in der
Öffnung, nie über das Türblatt.

Der Spieler ist bis 4.1 kein Agent. Er hat keinen Haushalt, keine Rolle und
keinen Schlüssel.

**Festgelegt (Peter, 2026-12-21):** In M3 sind die Türen für den Spieler
standardmäßig offen. Sperren gibt es nur mit `--locks` oder Taste `K`, fest an ab
4.1.

**Festgelegt (Peter, 2026-12-22):** Eine gesperrte Tür zeigt in M3 nur
„Abgeschlossen“.

## Entscheidung

### Wer darf durch welche Tür

- `city_sim::access` fragt dieselbe Regel wie für Bewohner
  (`DistrictLayout::can_enter_from`) mit demselben Kontext. Der Spieler zählt als
  **Haushalt der Bruchbude**, ohne Rolle, ohne Auftrag und ohne Mangel. Das Modul
  liest nur; am Verhalten der Simulation ändert sich nichts.
- **Ausnahme (vorläufig, Frage 2):** Wer an einem Ort steht, den er zu keiner
  Uhrzeit betreten dürfte, kommt durch jede Tür hinaus. Ohne sie säße der Spieler im Personalraum der
  Bäckerei fest: Der Weg hinaus führt durch die Backstube, und auch die ist nur
  für Personal. Hinein kommt er mit `K`.
  Nachtrag #189: Aus Personalräumen lässt inzwischen die Regel selbst hinaus, für
  alle (Notiz 0028, Punkt 11). An der Tabelle ändert das nichts.
- In `mini` sperren so höchstens **22 von 61 Türen, alle nur hinein**. Die Tabelle
  aller Türen zu sechs Zeiten ist ein Snapshot des Tests `zugang_spieler`
  (`crates/city_sim/tests/snapshots/`).

| Türen | Zahl | hinein | hinaus |
| --- | --- | --- | --- |
| Häuser, Höfe, eigene Wohnung, Gemeindesaal, Zimmertüren, Notbad, Personalraum | 38 | frei | frei |
| fremde Wohnungen (A 5, B 6, C 3) | 14 | zu | frei |
| Backstube (von der Straße und aus dem Laden), Kiosk-Lager, Schlafsaal | 4 | zu | frei |
| Agentur, Bäckerei, Kiosk, Tafel | 4 | nach Uhrzeit | frei |

Von außen gilt der letzte Einlass, nicht der Ladenschluss: Die Bäckerei ist um
12:50 schon zu, wer drin ist, kommt hinaus.

### Sperrflächen

- In jeder der 60 Öffnungen steht ein unsichtbarer Quader, genau so groß wie ihr
  Lichtraum. Er ist **anfangs abgeschaltet** und wird je Frame vor den festen
  Schritten geschaltet.
- **Je Seite:** Eine Fläche kann nicht nur eine Richtung sperren. Es zählt, auf
  welcher Seite der Tür der Spieler steht. Wer drinnen steht, hat keine Fläche
  vor sich.
- **Nie auf dem Spieler:** Eine Fläche schließt erst, wenn sein Fuß 0,32 m vom
  Lichtraum entfernt ist (halbe Kapsel mit Haut 0,30 m, dazu 2 cm). Das gilt bei
  Ladenschluss, `K` in der Tür, nach dem Zeitraffer und nach der Rückkehr aus dem
  Beobachter. Öffnen geht immer. Eine geschlossene Fläche bleibt zu, auch wenn er
  dagegen drückt.
- Im Beobachter ruht alles. Nach der Rückkehr gilt der neue Stand vor dem ersten
  Schritt.
- **Eine Quelle:** Ob die Fläche wirklich steht, entscheidet auch über Fadenkreuz,
  Kollider-Ansicht (`G`) und darüber, ob das Türblatt für den Spieler aufgeht. Das
  Fadenkreuz widerspricht der Fläche deshalb nie. Das Blatt kann trotzdem noch
  offen stehen (siehe Grenzen).

**Abgeschaltet heißt nicht im Suchbaum** (`switchable_cuboid`). Leere
Kollisionsschichten halten den Spieler auch nicht auf, der Quader bleibt dann aber
in Avians Baum. Der ist dann anders gebaut, und bei Gleichstand kann eine andere
Fläche zuerst zählen: In einem Vorversuch wichen 5 von 251 912 Schritten eines
Irrlaufs ab. In der jetzigen Form wäre es auch mit Schichten keiner, darauf ist
aber kein Verlass. Abgeschaltet sind alle Schritte bitgleich mit einer Welt ohne
Flächen (`offene_sperren_bitgleich`).

### Bild und Bedienung

- Das **Blatt** einer gesperrten Tür öffnet nicht für den Spieler, für Bewohner
  schon, außer für Abgewiesene in LOD 0 (#158, Notiz 0037). Die Fläche bleibt dabei stehen.
- **Nichts schwingt durch ihn hindurch (vorläufig, Frage 1):** Öffnet ein Bewohner,
  schwingt das Blatt vom Spieler davor weg. Steht es schon auf seiner Seite, etwa
  weil er gerade herausgekommen ist, wartet es, bis er weggeht.
- Das **Fadenkreuz** zeigt bis 2 m „Abgeschlossen“, mehr nicht. Blatt und Zarge
  derselben Tür verdecken das nicht, andere Türen schon.
- `--locks` schaltet beim Start ein, `K` in First-Person um. `K` tut im Beobachter
  nichts. Mit `--headless`, `--screenshot` und `--shots` gilt `--locks` nicht, denn
  dort geht niemand.
- **Aufnahmen:** Sperren sind kein Intent. Eine Aufnahme enthält, wo der Spieler
  war, und das reicht zum Nachspielen. `--record` geht deshalb mit `--locks` und
  mit `K`.

## Alternativen

- **Türblätter mit Kollision:** Der Projektplan schließt sie aus. Ein schwingendes
  Blatt schiebt den Spieler oder klemmt ihn ein.
- **Flächen erst beim Einschalten erzeugen und beim Ausschalten löschen:** Beim
  Löschen eines abgeschalteten Kolliders trägt Avian ihn kurz in den Baum ein.
  Umschalten ist einfacher und wirkt sofort.
- **Nur die Türen auf dem Stockwerk des Spielers prüfen:** spart nichts Messbares,
  und auf der Treppe wäre der Stand für einen Moment veraltet.
- **Spieler ohne Haushalt:** Er gälte als wohnungslos, und die Notunterkunft
  stünde ihm offen.

## Grenzen

- **`K` dicht vor der Tür:** Wer weniger als 2 cm vor der Fläche steht und
  einschaltet, findet die Tür offen, bis er einen Schritt zurücktritt. Er kann
  also noch hinein. Hinaus kommt er von dort immer.
- **Offene Tür mit „Abgeschlossen“:** Das Blatt schließt später als die Fläche. So
  lange läuft der Spieler durch eine sichtbar offene Tür gegen nichts:
  - Er kommt heraus: Die Fläche schließt 0,32 m hinter ihm, das Blatt erst 2 s,
    nachdem er 0,9 m weit weg ist. Bleibt er näher stehen, bleibt es offen.
  - Er drückt `K` vor einer offenen Tür, oder ein Laden schließt, während er davor
    steht: noch 2 s.
  - Ein Bewohner geht hindurch: bis 2 s nach ihm.
  - Er kommt auf ein Blatt zu, das gerade auf seiner Seite schließt: Es weicht auf
    die andere Seite aus und steht dort 2 s offen.
- **Kollider-Ansicht (`G`):** Sie zeichnet nur Flächen, die stehen. Deren Kanten
  liegen aber genau auf denen der Wandöffnung und meist hinter der Zarge. Mit
  bloßem Auge sieht man deshalb keinen Unterschied; ob eine Tür gesperrt ist, sagt
  das Fadenkreuz.
- **Gesperrter Durchgangsraum:** Eine Sperre aus der Simulation (`PlaceLocks`) auf
  einem Raum, durch den man aus einem anderen hinaus muss, hielte den Spieler
  dahinter fest. Heute setzen nur Tests solche Sperren.

## Haken für #114 (Schlösser knacken)

`Aim::Locked(portal)` sagt, vor welcher gesperrten Tür der Spieler steht. Der
Kontext kennt schon `unlocked_places`, aber je Ort: Eine geknackte Tür öffnete
alle Türen zu diesem Ort. Soll nur die eine offen sein, braucht #114 einen
Zustand je Portal.

## Offene Fragen

1. **Reicht „Abgeschlossen“, wenn die Tür noch sichtbar offen steht** (Grenzen,
   zweiter Punkt)? Vorläufig ja. Alternativ schlösse die Fläche hinter dem Spieler
   erst mit dem Blatt: Er könnte noch umkehren, solange die Tür offen steht, und
   stünde nie vor einer offenen Tür, die ihn aufhält, außer wenn ein Bewohner sie
   öffnet.
2. **Soll der Spieler als Bewohner der Bruchbude überall hinaus dürfen, auch aus
   Räumen, die nur für Personal sind?** Vorläufig ja, sonst säße er fest.
3. **Soll die Kollider-Ansicht (`G`) gesperrte Türen deutlich markieren**, zum
   Beispiel mit einem Kreuz? Vorläufig nicht, denn das Fadenkreuz sagt es schon.

## Folgen

- Ab 4.1 bekommt der Spieler einen Agenten mit Haushalt. Dann ersetzt dessen
  Kontext `household_access`, und die Sperren sind fest an.
- Wer Orte, Öffnungszeiten oder Zugangsregeln ändert, muss den Snapshot ansehen.
