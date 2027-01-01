# 0061 – Der Spieler kassiert

- **Status:** vorgeschlagen, zwölf Punkte vorläufig (siehe Fragen an Peter)
- **Datum:** 2026-12-28
- **Phase:** 4 (M4, Aufgabe 4.7, Issue #169, Teil A: Prototyp)
- **Ergänzt:** 0050 (Der Spieler als Agent)
- **Bezug:** 0024/0025 (Joints und Kasse), 0051 (Speicherstand), 0058 (Autopilot),
  0059 (Zeitraffer), 0060 (Szenario-Start), 0062 (Tagesrückblick)

> **Ergänzt durch Notiz 0066 (2026-12-30):** Kassieren hat kein Zeitlimit mehr, Zeit kostet keine Qualität,
> der Balken entfällt, und das Rückgeld steht da. Damit gelten „Zeit je Kunde“ mit „Zu spät“, die
> Zeile „über der Höchstdauer“ und die Fragen 1 und 7 nicht mehr.

> **Ergänzt durch Notiz 0076 (2026-12-31):** In der Schicht macht die Qualität einen Lohnbonus.

## Kontext

Kassieren ist die erste Interaktion, die der Spieler selbst ausführt. Der Prototyp soll zeigen,
ob das Spaß macht und ob die Zeit je Kunde reicht. Lohn, Stelle und die Wirkung der Qualität
gehören zu Teil B und zu #168; hier entsteht nur eine Zahl zwischen 0,5 und 1.

## Entscheidung

### Der Dienst an der Kasse

- **Recht:** `player: Some((till: Some("kiosk_counter_1")))` im Szenario macht den Spieler an
  genau dieser Theke zum Personal. Mit einer Stelle darf er es in seiner Schicht an jeder Theke
  des Betriebs (Notiz 0063). Er beginnt an ihrem Personalplatz und
  darf den Verkaufsraum auch vor der Öffnung betreten. Trägt er unbezahlte Ware, ist er dort
  Kunde.
- **Übernehmen:** `E` an der Theke belegt den Personalplatz im offenen `checkout.pay`. Er
  bleibt im Dienst, bis er geht: Endet ein Kunde, tritt er im selben Tick wieder an. Er muss
  weder nach einer Frist weichen noch bei leerer Schlange.
- **Personal:** Die Bewohner wissen nichts von ihm. Sein Platz ist belegt, und deshalb ruft die
  Regel „Kunde wartet“ dort niemanden. Steht beim Übernehmen jemand da, gilt der Rang dieser
  Regel: Füllarbeit weicht ohne Malus, eine laufende Bezahlung nicht („besetzt“).
- **Ende des Dienstes:** `F` oder der Autopilot. Gehen kann er im Dienst nicht. Bei `F` bricht ein
  laufender Kunde ab wie bei einem Bewohner, ohne Malus; beim Autopilot läuft er von selbst zu Ende.
- **Ladenschluss:** Wen er gerade bedient, der bezahlt zu Ende, auch wenn kein Personal mehr da
  ist. Wer dann noch ansteht, geht wie sonst.
- **Vor der Öffnung** darf er nur an seine Kasse. Das Regal ist für ihn geschlossen wie für alle.

### Zeit je Kunde

`checkout.pay` dauert 40 bis 90 Spielsekunden, also 80 bis 180 Ticks. Bei 1× (30 Ticks je
Echtsekunde) sind das 2,7 bis 6 Echtsekunden. Mit 50 % Überziehung bleiben **9 Echtsekunden**.
Die rund 11 aus Frage 8 galten für das frühere Tempo von 24 Ticks je Echtsekunde.

- **Fertig:** `CompleteInteraction` klemmt die Zeit auf Mindest- und Höchstdauer. Ist er früher
  fertig, läuft der Rest von selbst mit 20× nach, dann gilt wieder 1×.
  *Nachtrag (2027-01-01, vorläufig):* Drückt er im selben Bild eine Ziffer, gilt sein Tempo und
  nicht die 20×. Was er selbst wählt, geht vor, was das Spiel von sich aus tut. Ein Bild später
  galt das schon immer, denn dann wechselt die Ziffer das laufende Tempo.
- **Zu spät:** Nach dem 1,5-Fachen der Höchstdauer endet die Bezahlung mit Qualität 0,5.
- **Automatisch:** Der neue Intent `AutomateInteraction` geht jederzeit. Dann gilt die Dauer, die
  beim Beginn gezogen wurde, als hätte er sie nie ausgeführt; war sie schon um, endet sie im
  nächsten Tick. Eine Qualität entsteht dabei nicht.
- **Im Beobachter** (`Tab`) fehlen Kasten und Tasten, dort kassiert es automatisch.
- **Unter dem Tagesrückblick** (Notiz 0062) steht die Zeit: Kein Kunde läuft ab, keine Taste kommt
  bis zur Kasse durch.
- **Zeitraffer:** Zwischen zwei Kunden darf er warten. Sobald jemand bezahlt, hält er an (neuer
  Grund `Customer`). Während der Bezahlung beginnt von Hand keiner.

### Ablauf und Qualität

Beides steht als reine Funktionen ohne Bevy in `city_view/src/till_flow.rs`: Posten scannen,
Betrag nennen, Wechselgeld hinlegen und herausgeben. Ein Posten ist ein Scan, auch bei 15 Stück.
Womit jemand bezahlt, folgt aus Preis, Kunde und Beginn: passend oder aufgerundet, und nie so,
dass mehr als drei Stück zurückkommen. Wie viel herauszugeben ist, steht nicht da.

| Was | Qualität |
| --- | --- |
| Wechselgeld stimmt, innerhalb der Höchstdauer | 1,0 |
| bis 1 € daneben | −0,2 |
| mehr daneben | −0,4 |
| über der Höchstdauer | gleichmäßig bis −0,5 an der Grenze |
| weniger als 0,5 | gibt es nicht: Selbst abzuschließen ist nie schlechter, als nichts zu tun |

**Gebucht wird immer der Preis.** Das Wechselgeld bewegt kein Geld, ein Fehler ändert nur die
Qualität.

### Bedienung ohne Maus

| Taste | Solange jemand bezahlt |
| --- | --- |
| Eingabe | nächster Posten, dann Betrag nennen, dann Wechselgeld herausgeben |
| ← → | Münze oder Schein wählen, zu Beginn 1 € |
| ↑ ↓ | ein Stück dazulegen, zurücknehmen |
| `K` | der Rest läuft automatisch |
| `F` | Kasse verlassen, der Kunde bricht ab |

Neu vergeben ist nur `K`. Die Pfeile sehen solange nicht um, `R` und 2 bis 5 ruhen. Ein offenes
Postfach oder der Kasten zum Warten geht zu, wenn jemand bezahlt. Der Kasten der Kasse steht
unter dem Fadenkreuz und zeigt je Schritt nur, was dazugehört; der Balken wird nach der
Höchstdauer gelb.

### Zustand

Gespeichert ist `Till` am Spieler: seine Kasse, ob er im Dienst ist, und zur laufenden Bezahlung
Beginn, gezogenes Ende und ob er sie noch selbst ausführt. Ohne `till` im Szenario fehlt sie, und
kein Hash ändert sich. Wie weit er mit einem Kunden ist, weiß nur die Ansicht: Nach dem Laden
beginnt er bei ihm von vorn, die Zeit läuft weiter.

## Alternativen

- **Eigene Regel für das Personal, solange der Spieler kassiert:** verworfen. Der belegte Platz
  genügt, und der Ablauf der Bewohner bleibt, wie er ist.
- **Je Kunde neu `E`:** verworfen. Zehn Kunden hintereinander wären ein Wettlauf mit dem Personal
  um den freien Platz.
- **Ablauf in der Simulation:** verworfen. Jeder Tastendruck wäre ein Intent und stünde in
  Hash, Speicherstand und Aufnahme, obwohl nur das Ergebnis zählt.
- **Kassenbestand mit falschem Wechselgeld:** verworfen. Das Issue will, dass nur die Qualität
  leidet, und die Geldmenge bliebe sonst nicht erhalten.
- **Jedes Stück einzeln scannen:** verworfen. Bei bis zu 19 Lebensmitteln reichen neun
  Sekunden nicht.
- **Beträge tippen:** verworfen. Die Ziffern 1 bis 5 stellen das Tempo.

## Folgen

- Vorlage `scenarios/start/kasse_uebernehmen.ron`: Samstag, Tag 20 (bis Notiz 0067 Tag 13), 07:58, hinter Theke 1 im
  Kiosk, der um 08:00 öffnet. Die Kundschaft wartet zu Beginn noch nicht, der erste Kunde bezahlt
  gegen 08:11.
- `PlayerOption` sagt mit `serves`, dass er kassiert statt zu bezahlen. Das Angebot heißt dann
  „Kasse übernehmen“.
- Die Aufnahmeserie kennt die Zeile `kasse Tag Uhrzeit TASTEN` (`shots/kasse.txt`).

### Messung

Seed 1, im Runner (2026-12-28). Echtzeit bei 1×, der Rest je Kunde mit 20×:

| Lauf | Kunden an seiner Theke | der zehnte ist fertig nach |
| --- | --- | --- |
| Tag 13, rund 7 s je Kunde | 20 in zwei Spielstunden | 212 s |
| Tag 13, 8 s, reihum gut, mäßig, automatisch, zu spät | 10 in der ersten Spielstunde | 213 s |
| Tag 20 (seit Notiz 0067), 8 s, reihum gut, mäßig, automatisch, trödelnd | 9 in der ersten Spielstunde | der neunte nach 217 s |

Sie kommen nicht als Schlange: Dazwischen liegen 10 bis 38 Echtsekunden, die sich mit `R` oder `3`
vorspulen lassen. An der zweiten Theke kassiert das Personal des Kiosks.

**Tastendrücke je Kunde:** In 14 Tagen lag in jedem Korb genau eine Sorte Ware, das Scannen ist
also immer ein Druck. Passend bezahlt sind es 3, sonst 5 bis 13, im Mittel über die gemessenen
Körbe rund 7 – wenn man ohne Umweg legt. In 6 Sekunden ohne Abzug heißt das gut ein Druck je
Sekunde, im schlechtesten Fall gut zwei, dazu das Kopfrechnen. Ob das reicht, zeigt nur das Spielen.

### Geprüft durch Tests

- `city_sim/src/player/till/tests.rs`: je Regel ein Test, dazu voller Lauf gegen Ereignissprung,
  Speichern mitten im Kunden und beim Warten.
- `city_headless/tests/kassieren.rs` (Release): zehn Kunden aus der Vorlage mit Geld- und
  Warenerhaltung; die Aufnahme spielt bitgleich nach.
- `city_view/src/till_flow/tests.rs`: Ablauf, Stufen, Tastendrücke; mit proptest Qualität über
  Zeit und Fehler, Bezahlbeträge und beliebiges Tippen.
- `city_view/src/till/tests.rs`: mit den Tasten im laufenden Spiel, samt Pause, Postfach,
  Zeitablauf, `K` und Nachspielen.

## Vorläufig, Fragen an Peter

1. **Reichen 9 Echtsekunden je Kunde** (6 ohne Abzug, Frage 8 in #178)? Empfehlung: ausprobieren.
   Wird es zu hektisch, die Überziehung erhöhen, nicht die Dauer des Vertrags; die gilt auch für
   die Bewohner.
2. **Abzüge** −0,2 bis 1 €, −0,4 darüber, Zeit bis −0,5, nie unter 0,5. Empfehlung: so lassen, bis
   die Qualität etwas bewirkt.
3. **Der Rest läuft von selbst mit 20× nach.** Empfehlung: so lassen, sonst wartet man bis zu fünf
   Sekunden auf nichts.
4. **Tasten:** `K` für automatisch, Pfeile und Eingabe für das Geld. Empfehlung: so lassen.
5. **Personal ablösen:** Er darf übernehmen, wenn dort nur gefüllt wird. Empfehlung: ja.
6. **Mehrere gleiche Artikel sind ein Scan.** Empfehlung: ja, wegen der Zeit.
7. **Das gesuchte Wechselgeld steht nicht da,** nur Summe, Bekommenes und Hingelegtes.
   Empfehlung: so lassen; wäre es zu schwer, käme es dazu.
8. **In der Pause** bleiben die Beträge stehen, man kann also in Ruhe rechnen. Empfehlung: so
   lassen.
9. **Vorlage im Kiosk am Samstag** statt in der Bäckerei: Dort kommen werktags nur 6 bis 8 Kunden
   in der Stunde. Empfehlung: so lassen.
10. **Automatisch hat keine Qualität.** Was das für den Lohn heißt, regelt Teil B. Empfehlung:
    dort wie ein Bewohner werten.
11. **Nach Ladenschluss** darf der laufende Kunde bei ihm zu Ende bezahlen, wie beim Personal.
    Empfehlung: so lassen.
12. **Im Beobachter kassiert es automatisch.** Empfehlung: so lassen.
