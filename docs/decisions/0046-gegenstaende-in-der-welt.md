# 0046 – Gegenstände in der Welt und Pfand

- **Status:** vorgeschlagen
- **Datum:** 2026-12-24
- **Phase:** 2 (M2, Aufgabe 2.15, Issue #79)
- **Bezug:** ergänzt 0009 (Reservierungen) und 0025 (Ort-Modell, Waren);
  Projektplan, „Gegenstände, Tragen und Pfand“
- **Stand:** Teil A (Gegenstände in der Welt, Tragen, Räumen), Teil B (Pfand:
  Getränke, Automat, Mülleimer, Laufkundschaft, Bewohner) und Teil C
  (Flaschensammler) sind umgesetzt.

## Kontext

Bisher lag Ware nur in einem Objekt oder in einer unbegrenzten Tasche (Notiz
0025). Für Pfandflaschen auf der Straße, Flaschensammler und später den Spieler
müssen einzelne Gegenstände lose im Raum liegen, aufgehoben, getragen und
abgelegt werden. Gebraucht werden:

- genau ein Ort je Gegenstand, auch lose mit Lage und Zeitpunkt;
- feste Tragregeln für alle, mit Händen und begrenzter Tasche;
- ein Vertrag, der für NPCs und später für den Spieler gilt;
- eine Regel, wer von zweien denselben Gegenstand bekommt;
- eine Räumung, damit liegen Gelassenes nicht endlos anwächst.

Es gelten die Regeln der Notiz 0025: kein Zufall außerhalb der eigenen Ströme,
aller Zustand im Hash, der Ereignissprung liefert dasselbe wie der Lauf Tick
für Tick, Enum-Varianten werden nur angehängt.

## Entscheidung

**Lose Gegenstände (`city_sim::goods::loose`).**

- `ItemLocation::Loose { room, pose, since }`. Die Lage ist auf 1 cm und 1°
  eingerastet und ganzzahlig, `since` ist der Tick des Ablegens. Die Höhe folgt
  aus dem Stockwerk; auf Möbeln liegt nichts.
- Lose Gegenstände sind passiv: keine Weckzeit, keine Bewegung. Ein loser
  Posten und ein Posten in der Hand ist immer ein einzelnes Stück.
- Loses und Herrenloses wird nie zusammengefasst, auch nicht in einem
  Behälter. So trifft eine ID immer genau ein Stück.
- Der Index Raum → Gegenstände ist abgeleitet und steht nicht im Hash.
- Öffentlich ist ein Raum mit Grundriss und Zugang `Public`: Außenzonen,
  Treppenhäuser, Verkaufsräume, auch nach Ladenschluss. Orte ohne Grundriss
  (Außenwelt) nehmen nichts an.

**Tragen (`goods::carry`), gleich für alle.**

| Größe | Tasche (Volumen) | Hand | Behälter (Volumen) |
| --- | --- | --- | --- |
| `Small` | 1 | eine | 1 |
| `Medium` | 2 | eine | 2 |
| `Large` | nein | eine | 4 |
| `Bulky` | nein | beide, sonst nichts in den Händen | 6 |
| ohne Größe | ja, zählt nicht | nein | nein |

- Die Tasche fasst 6, mit Rollen-Ausrüstung (`gear_bag`) 20. Gewicht gibt es
  nicht. Die Tragkapazität folgt aus Rolle und Content und steht nicht im Hash.
- NPCs wählen den Platz an einer einzigen Stelle (`choose_slot`): Tasche, wenn
  es passt, sonst eine freie Hand, die rechte zuerst. Das gilt auch für alle
  Warenwege aus 0025 bis 0028. Bezahlen ändert den Platz nicht.
- Ware mit `remains` hinterlässt beim Verzehr einen Rest am selben Platz mit
  demselben Eigentümer. Die Ladeprüfung lehnt Kreise ab und Reste, die dort
  nicht hinpassen: größer als das Original, oder kleiner als `Bulky` nach
  `Bulky` (beide Hände tragen nur `Bulky`).

**Vertrag.** Sechs Interaktionen, die auf einen Gegenstand statt auf einen Slot
wirken, jede auf ein Stück:

| Interaktion | verlangt | bewirkt |
| --- | --- | --- |
| `item.pick_up` | lose oder im öffentlichen Behälter; herrenlos oder eigen; Platz | getragen, Eigentum des Haushalts |
| `item.put_down` | getragen, nicht unbezahlt; Platz im Raum | lose, Eigentum bleibt |
| `item.discard` | getragen, eigen; Platz im Raum | lose, herrenlos |
| `item.put_into` | getragen, eigen; Behälter nimmt es und ist nicht voll | im Behälter, im öffentlichen herrenlos |
| `item.stow` | getragen; Zielplatz frei | Hand ↔ Tasche |
| `item.consume` | getragen, eigen, verzehrbar | Bedürfnisgewinn, Rest |

- Ein reiner Plan (`item_actions::plan_item`) dient Vertrag, Schätzung und
  Abschluss, wie `plan_effects` bei Waren.
- Unbezahlte Ware ist für alles außer dem Umlagern gesperrt. Zurück geht sie
  weiter genau einmal über `ReturnGoods`, aus jedem Platz.
- Fremdes ist nicht nehmbar und erzeugt keinen Kandidaten. Wer keinen Haushalt
  hat, hebt nichts auf.
- Beim Ablegen kommt die Lage aus einem eigenen Strom je Seed, Tick und Agent,
  gleichverteilt im Grundriss mit 20 cm Rand. Der Zufall des Agenten rückt
  dabei nicht vor. Möbel und Türen prüft erst 3.12.
- Ein Abbruch lässt nichts fallen.

**Reservierung (ergänzt 0009).** Der Schlüssel ist ein Slot **oder** ein
Gegenstand, je Agent bleibt es bei höchstens einer Reservierung.

- Nur `item.pick_up` reserviert, vor dem Losgehen. Die Auflösung ist die der
  Slots: früheste geschätzte Ankunft, dann kleinste `AgentId`.
- Ein Gegenstand kennt keine Belegung. Die Reservierung bleibt deshalb bis zum
  Ende des Aufhebens, mit Verfall 5 Minuten danach.
- Ist der Gegenstand weg oder vergeben, endet der Task mit „Gegenstand nicht
  mehr da“ (`AbortReason::ItemGone`), ohne Malus.
- Ob ein Gegenstand gesperrt ist, sagt überall `item_actions::locked_by`,
  auch bei Ansprüchen auf ganze Mengen.

**Aktionswahl.** Bewohner holen von sich aus nur eigene Gegenstände heim, die
außerhalb ihrer Wohnung an einem ihnen bekannten Ort liegen. Alles andere geht
nur als Schritt einer Aufgabe.

**Liegenlassen und Räumen.**

- An der Obergrenze legt niemand mehr etwas ab: 40 je öffentlichem Raum, 100
  je privatem, 400 in allen öffentlichen zusammen.
- Die **Stadtreinigung** (`city_sim::cleaning`) ist ein System ohne Agenten
  und ohne Geldfluss. Sie läuft täglich um 04:00, auf einem Takt, an dem der
  Ereignissprung ohnehin hält, und zwar in dieser Reihenfolge:
  1. Herrenloses in Außenzonen, das mindestens 3 Spieltage liegt, wird
     geräumt.
  2. Ist ein öffentlicher Raum oder das ganze Viertel über der Grenze, geht
     das älteste Herrenlose zuerst, bei Gleichstand die kleinere ID.
  3. Eigenes, das mindestens 3 Spieltage in einem öffentlichen Raum liegt,
     wird herrenlos.
  4. An den Tagen `bin_days` (Montag, Mittwoch, Freitag) geht der herrenlose
     Inhalt aller öffentlichen Behälter ab.
- Eigenes liegt so nach der Frist noch einen Tag herrenlos, bevor es geräumt
  wird: Wer an Tag 0 vor 04:00 etwas verliert, verliert an Tag 3 das Eigentum
  und an Tag 4 den Gegenstand.
- Was gerade jemand holt oder beansprucht, bleibt liegen und kommt beim nächsten
  Mal dran.
- Geräumtes ist ein Abgang „Entsorgung“ in den Warenzählern.
- Zieht ein Haushalt weg, werden seine losen Gegenstände herrenlos; Getragenes
  und Eingelagertes geht als Abgang „Wegzug“ mit. Einstieg ist
  `goods::depart_with`, das dafür `goods::loose::release_household` ruft.

**Report und Prüfung.** Je Tag `lose_gegenstaende`, `lose_max_je_raum`
(öffentliche Räume) und `lose_herrenlos` am Tagesende, dazu `entsorgt_stueck`
je Ware, wenn etwas geräumt wurde. `ware_ohne_eigentuemer` und
`ItemConservation` nehmen Loses und den Inhalt öffentlicher Behälter aus;
herrenlos getragen oder in einem anderen Objekt bleibt ein Verstoß.

**Pfand (Teil B).**

- Der Pfandwert (`deposit`) steht am leeren Typ. Das volle Getränk erbt ihn
  über `remains`, genau eine Stufe weit (`city_content::unit_deposit`, einzige
  Stelle der Regel). Den Tag `deposit` setzt das Laden. Preis null ist nur mit
  eigenem Pfand erlaubt.
- Ware mit Pfand entsteht nur im Startbestand, durch Lieferung und als Rest.
  Selbst hergestellt, von der Tafel oder im pauschalen Abgang an Laufkundschaft
  gibt es sie nicht (Ladeprüfung), denn dort zahlte niemand das Pfand.
- **Kasse:** `net_price` ist der Preis, `gross_price` Preis und Pfand. Deckung,
  Abbuchung und Anzeige nehmen den Bruttopreis, auch beim Spieler. Bezahlt wird
  in einer Buchung. Der Umsatz (`revenue`) zählt ohne Pfand.
- **Lieferung:** zwei Buchungen an den Großhandel, der Einkaufspreis und das
  Pfand (`FlowCategory::Deposit`, im Report `pfand`). Der Wareneinkauf zählt
  ohne Pfand. Der Startbestand bringt sein Pfand ohne Buchung mit.
- **Zähler je Betrieb** (`DepositCounters`): Pfand aus Startbestand, Lieferung
  und Verkauf, dazu angenommenes und abgeholtes Leergut, je einmal als Pfandwert
  der Gegenstände und als gebuchter Betrag.
- **Erwartung „Pfanddeckung“** (`DepositBacked`), an jedem Tagesende: Je Betrieb
  stimmen Pfandwert und Buchung überein. Über alle Betriebe zusammen erstattet
  der Großhandel höchstens das Pfand, das mit der Ware kam. Je Betrieb wäre das
  falsch, weil eine Flasche an einem anderen Kiosk zurückgehen darf. Aktiv in
  `mini_7_tage` und `mini_14_tage`.

**Pfandautomat (Teil B).**

- Objekttyp `deposit_machine` mit Behälter (Volumen 200, nur Tag `deposit`) und
  der Interaktion `deposit.return` (`Effect::ReturnDeposit`), für Bewohner und
  Spieler. In `mini` steht einer im Kiosk, mit fester Pose an der Ostwand, damit
  sich kein Möbel verschiebt und niemand in der Schlange steht.
- Er nimmt alles eigene, getragene Leergut nach `ItemId`, Stück für Stück, soweit
  es hineinpasst. Der Rest bleibt beim Träger, Kleineres dahinter geht noch. Die
  Ware gehört danach dem Betrieb, der in **einer** Buchung (`DepositPayout`) an
  die Haushaltskasse zahlt; dabei darf er ins Minus.
- **Dauer:** `per_item` je angenommenes Stück zur gezogenen Dauer dazu. Start,
  Schätzung und Anzeige rechnen aus demselben Waren-Plan
  (`goods::extra_ticks`).
- **Gesperrt** ist er kaputt, bei geschlossenem Laden und voll. Ohne freies
  Volumen setzt der Abschluss das Flag `full`; passt nur das getragene Stück
  nicht, lehnt der Vertrag ab. Beides heißt „Automat voll“.
- `item.put_into` nimmt der Automat nicht an: Das Eingelegte bliebe Eigentum des
  Haushalts, ohne Pfand und ohne Abholung.
- **Abholung:** Jede ausgeführte Lieferung nimmt das Leergut mit, je Betrieb und
  Tick einmal (Abgang `Wholesale`), und der Großhandel erstattet das Pfand in
  einer Buchung (`DepositRefund`). Danach ist `full` gelöscht.
- **Bestand:** Der Inhalt zählt weder bei Bestellung und Herstellung noch im
  Report noch im Monitor als Bestand des Betriebs. Automat ist jeder Objekttyp,
  der `ReturnDeposit` anbietet (`business::is_deposit_machine`).
- `full_minutes` zählt die Öffnungsminuten mit vollem Automaten.

**Mülleimer und Beanspruchen (Teil B).**

- Objekttyp `trash_bin` mit öffentlichem Behälter (Volumen 40, nur Tag
  `deposit`) und einem Slot. In `mini` steht je einer an den fünf Gehwegen und
  an der Haltestelle. Der Inhalt ist herrenlos.
- `trash_bin.search` (`Effect::CollectDeposit`), für Bewohner und Spieler: Das
  herrenlose Leergut kommt nach `ItemId`, Stück für Stück, soweit Platz ist, in
  Tasche und Hände und gehört dann dem Haushalt. Was nicht passt, bleibt drin,
  Kleineres dahinter geht noch. Ist nichts drin, lehnt der Vertrag ab („kein
  Pfand darin“). Weitere Waren- oder Geldeffekte daneben lässt die Ladeprüfung
  nicht zu.
- Ein **Anspruch** (`city_sim::goods::ItemClaims`) hält je Agent die Posten fest,
  die sein Plan beim Beginn nennt, bis zum Ende der Interaktion. Eine
  Reservierung reicht dafür nicht: Davon gibt es je Agent nur eine, für ein Ziel.
  `item_actions::locked_by` kennt beides. Wer etwas Beanspruchtes aufheben will,
  bricht nicht dorthin auf („Gegenstand nicht mehr da“) oder bekommt beim Beginn
  eine Absage; ein zweiter Suchender sieht nur den Rest.
- **Abbruch:** Der Agent behält den Anteil der verstrichenen Zeit, abgerundet und
  gezählt in Posten. Das Ende steht nur in der laufenden Interaktion, damit eine
  verkürzte Suche richtig rechnet.
- **Nichts** bringt eine Suche, deren Abschluss scheitert, deren Agent aus der
  Welt verschwindet oder deren Mülleimer beim Laden im Content fehlt.
- `CollectScope::Container` meint den Mülleimer. Das Sammeln an einem ganzen Ort
  (`Place`, Teil C) nutzt denselben Anspruch.

**Getränke am Kiosk und Laufkundschaft (Teil B).**

- Der Kiosk führt Wasser, Limonade, Bier und leere Kästen. Sie liegen im
  Getränkekühlschrank (`drink_cooler`), in `mini` mit fester Pose an der
  Nordwand. `goods.take_water`, `_lemonade`, `_beer` und `_beer_crate` gelten
  nur für Bewohner (Frage 18), die drei Getränke seit Notiz 0067 auch für den Spieler.
- **Verkauf:** Zu jeder vollen Stunde mit offenem Kundenfenster kauft
  Laufkundschaft eine feste Stückzahl je Ware, höchstens den Bestand
  (`walk_in_drinks` in `balance.ron`). Preise (`WalkInDrinks`) und Pfand
  (`WalkInDeposit`) sind zwei Buchungen aus der Außenwelt. Der pauschale Abgang
  um 23:00 bleibt daneben unverändert.
- **Verbleib je Stück:** Ein Teil verlässt das Viertel. Der Rest wird draußen
  getrunken und hinterlässt herrenloses Leergut, lose an einer zufälligen Stelle.
  Ist die Grenze des Raums oder die weltweite erreicht, geht es in den Mülleimer
  dort; fasst der es nicht, verlässt auch dieses Stück das Viertel.
- **Orte** haben ein Gewicht nach ihrer Art, nicht nach ihrer ID: Haltestelle
  (jeder Außenort mit `tram.board`), Gehweg, Hof, Fahrbahn. So gilt der Abschnitt
  für jedes Viertel.
- **Leerer Kasten:** höchstens einer am Tag. Ob und zu welcher Stunde, folgt aus
  Seed, Betrieb, Tag und den festen Öffnungszeiten. Die Fenster des Tages taugen
  dafür nicht: Sie werden bei Personalwechsel neu gebaut, und ein Tag könnte zwei
  Kästen bekommen. Ist dann zu oder keiner da, entfällt er.
- **Zufall:** `business_rng`, zustandslos aus Seed, Strom, Tick und Konto, neben
  `agent_rng` und `object_rng`. Je Stück fallen immer dieselben Würfe in fester
  Reihenfolge (Verbleib, Ort, Lage), auch wenn eine Grenze sie nicht braucht. Der
  Kasten hat einen eigenen Strom. Kein `AgentRng` rückt vor.
- **Report** (`deposit_report.rs`): `getraenke_bewohner`,
  `getraenke_laufkundschaft` (je Ware), `leergut_neu` (je Außenzone, sonst
  `innen`), `leergut_verbleib` (`zurueckgegeben`, `muelleimer`, `daneben`,
  `liegen_gelassen`, `behalten`, `geraeumt`), `pfand_ausgezahlt_cent` (je
  Haushalt, ohne den Spieler), `pfand_erstattet_cent`, `pfand_saldo_cent` und `automat_voll_min`
  (je Betrieb mit Pfandware). Entstehung, Verbleib und Auszahlung meldet die
  Simulation in `EmptiesEvents`, einem Ringpuffer außerhalb von Hash und Stand.
- **Erwartung „Neues Leergut“** (`NewEmpties`): je Öffnungstag eine Spanne neuer
  Stücke, über den Lauf eine Mindestzahl von Außenzonen und von Käufen an der
  Kasse. In `mini_7_tage` 40 bis 80 Stück, vier Zonen und ein Kauf. Fehlt an
  einem Tag eine Stunde Öffnung oder mehr, gilt nur die Obergrenze.

**Bewohner am Kiosk (Teil B).** Drei Aufgaben, alle nur in der Freizeit:

- `kiosk.buy_drink`: getragenes Leergut zurückgeben, falls der Automat es nimmt;
  Getränk nehmen, anstehen, zahlen, vor dem Laden trinken. Welches Getränk,
  entscheidet die Regel `drink`, was mit dem Leergut geschieht, die Regel
  `empties` (beide in `balance.ron`).
  - Beworben wird vor allem Spaß. Durst liegt unter der Hälfte davon
    (`primary_need_share`) und gibt deshalb nie den Anlass; gegen Durst bleibt der
    Wasserhahn. Niemand trinkt zu Hause.
  - Nur mit mindestens 50 € in der Haushaltskasse (Frage 24).
- **Leergut-Regel:** in den Mülleimer, daneben, liegen lassen oder behalten.
  Sparsame behalten öfter, Gewissenhafte nehmen öfter den Mülleimer und lassen
  seltener etwas liegen. Ein voller Mülleimer fällt aus der Wahl. Weggeworfen
  wird immer mit `item.discard`: Was nach `item.put_down` noch dem Haushalt
  gehört, holte der Bewohner gleich wieder heim.
- **Behaltenes** bleibt in der Tasche, höchstens Volumen 4 von 6. Zurück geht es
  mit dem nächsten Getränk oder ab Volumen 3 (`return_empties_from`) mit einem
  eigenen Gang, `deposit.return_own`, der nicht am Geld hängt. Ohne die Schwelle
  brächte jeder die Flasche sofort zurück, und Behalten gäbe es nicht.
- `kiosk.finish_drink`: Bricht der Kauf nach der Kasse ab, trinkt der Bewohner
  die bezahlte Flasche später vor dem Kiosk aus, solange der offen ist. Sonst
  bliebe sie für immer in der Tasche.

**Bausteine für `tasks.ron` (Teil B).**

- `FrontOf(Raumtyp)`: die Außenzone vor dem Laden, den `BestPlaceOfType` fände;
  bei mehreren die mit der kleinsten `PlaceId`.
- `CarriedGoods(Tag)`: der eigene, getragene Posten mit diesem Warentag und der
  kleinsten ID. In einem Untertask zählt auch Ware, die ein früherer Schritt
  nimmt. Nach einer Unterbrechung gilt der Task auch mit einem anderen Posten
  als derselbe.
- `MoneyAtLeast(Betrag)`: Stand der Haushaltskasse. Die Bewertung zieht die
  Preise früherer Schritte ab.
- `WeightedOf(rule, steps)`: zieht unter den ausführbaren Alternativen nach
  Gewichten aus `balance.ron` (`choices`), die von Sparsamkeit und
  Gewissenhaftigkeit abhängen. Sind alle Gewichte 0, gilt die letzte
  ausführbare Alternative; ist keine ausführbar, ist der Vertrag nicht erfüllt.
  - Gezogen wird einmal, beim Erreichen des Schritts. Der Zufall hängt an Seed,
    Beginn des Tasks, Schritt und Agent (`choice_rng`); der `AgentRng` rückt
    nicht vor. Die Wahl steht wie bei `FirstOf` im Rahmen des Tasks, also im
    Hash und im Speicherstand.
  - Die Bewertung zieht nicht. Sie schätzt die erste ausführbare Alternative,
    deshalb steht die teuerste vorn.
  - Nur als direkter Schritt eines Tasks. Die Regel `empties` endet mit `GoTo`,
    damit das Leergut nach dem Trinken immer einen Verbleib hat.
  - `max_empties_volume` setzt das Gewicht auf 0, wenn die Person mit dem neuen
    Stück mehr eigenes Leergut trüge.

**Sammeln in einem Außenbereich (Teil C).**

- Objekttyp `outdoor_area` mit dem Tag `public_outdoor`, zwei Slots, ohne Körper
  und Grundfläche. In `mini` steht einer in jeder der elf Außenzonen, mit fester
  Pose, damit sich kein Möbel verschiebt. Der Validator erlaubt höchstens einen je
  Außenzone und nur bei Zugang `Public`; der Befund läuft unter der Regel „Schema“,
  ohne eigene Nummer. Eine Zone ohne Außenbereich meldet er nicht, sie gehört dann
  nicht zur Runde. Für `mini` prüft der Test `pfand`, dass es elf sind.
- `area.collect_deposit` (`CollectDeposit(from: Place)`), für Bewohner und
  Spieler: nimmt loses und in den Mülleimern des Raums liegendes herrenloses
  Leergut nach `ItemId`, soweit Platz ist, mit dem Anspruch und dem anteiligen
  Abbruch von `trash_bin.search`. Dauer 60 bis 120 Sekunden plus 5 je Stück.
- Anders als am Mülleimer ist **eine vergebliche Suche gültig**. Ihr Anspruch ist
  leer; „ohne Posten“ gilt nur noch beim Mülleimer als beschädigter Stand.
- Zwei Personen können zugleich suchen: `or_slots` nennt weitere Slots, die der
  eine Akteur einer Interaktion nehmen darf. Der erste freie gilt, und wer einen
  reserviert hat, bekommt genau den.
- Fehlt beim Laden ein Mülleimer der Zone, geht die Suche mit dem übrigen Anspruch
  weiter (`ItemClaims::forget`).

**Rolle `bottle_collector` (Teil C).**

- Kein Lohn; das Pfand ist kein Einkommen, die Sozialleistung bleibt gleich. In
  `mini` hat niemand die Rolle; ein Szenario setzt sie ein.
- Zwei Schichten am Tag, Montag bis Samstag 07:00 bis 09:00 und 15:00 bis 17:00.
  Eine Rolle darf dafür mehrere Schichten je Tag haben, nach Abzug der
  Abweichungen mindestens 180 Minuten auseinander. So lange vor der Schicht fällt
  die Entscheidung über eine Krankmeldung, und sie streicht alle Schichten des
  Tages; bei weniger Abstand träfe sie die laufende. Bekommt eine Rolle mit
  mehreren Schichten einmal Lohn, fehlt bei Krankheit am Mittag trotzdem der ganze
  Tageslohn; das ist dann zu regeln.
- `workplace_place` nennt statt eines Arbeitsorts einen Treffpunkt, hier die
  Haltestelle, für Wecker und Aufbruch. Der Kiosk ginge nicht: Dort zählte er als
  Personal. `fixed_hours: false` nimmt ihn aus der Pünktlichkeit
  (`ShiftAttendance`) aus.
- **Pflicht über die Rolle:** Ein Task mit `HasRole` der eigenen Rolle zählt in der
  Schicht überall als Pflicht, nicht nur am Arbeitsort. Der Aufbruch zur Schicht
  gehört dazu: Auf dem Weg zum Treffpunkt sucht er schon (Frage 37).

**Runde und Einlösen (Teil C).**

- `deposit.collect_round`: je Runde ein Außenbereich. Die Quelle
  `LeastRecentlyVisitedPlace(Tag)` nimmt nie besuchte Orte zuerst, dann den
  ältesten Besuch, den kürzesten Weg und die kleinste `PlaceId`; unerreichbare
  fallen aus. Wo Flaschen liegen, weiß der Sammler nicht.
- Das Gedächtnis (`VisitedPlaces`, je Agent Ort und Zeit) bekommt den Eintrag beim
  Beginn der Suche. So zählt auch eine abgebrochene oder vergebliche, und keine Zone
  hält ihn fest.
- `deposit.return_all`: ab Volumen 12, in den letzten 30 Minuten der Schicht schon
  mit einem Stück. Es wirbt mit 120 Pflichtpunkten gegen 40 der Runde. Die Runde
  fällt damit unter die Hälfte des besten Kandidaten und wird nicht mitgelost.
- Wartet er mit Leergut vor geschlossenem Kiosk, sieht er spätestens alle 10 Minuten
  nach. Die drei Werte stehen in `balance.ron` (`collector_*`).

**Kennzahlen und Szenario (Teil C).**

- Je Sammler `sammler_pfand_cent`, `sammler_stunden` (Zeit in beiden Aufgaben samt
  Wegen) und `sammler_stueck`, je Außenzone `sammler_runden`. Ohne Sammler fehlen
  die Zeilen, im JSON auch die Schlüssel.
- `PaidOut` nennt Agent und Pfandwert der angekommenen Stücke, `Collected` jede
  beendete Suche, auch eine vergebliche oder abgebrochene.
- **Erwartung „Ertrag des Sammlers“** (`CollectorIncome`): je Sammler und voller
  Woche eine Spanne. Fällt eine Krankmeldung in die Woche, gilt für ihn nur die
  Obergrenze (Frage 36). Ohne Sammler oder ohne volle Woche ist sie verletzt.
- `member_roles` in einem Szenario ändert die Rolle einzelner Personen eines
  Haushalts, gezählt ab 1; `members` besetzt weiter den ganzen.
- `pfand_7_tage`: Der Alleinstehende in `a_flat_4` ist Sammler statt arbeitslos.
  *Nachtrag (Notiz 0081):* Seitdem wohnt in `mini` fest ein Sammler, in `a_flat_1`. In diesem
  Szenario setzt er aus.
  Der Release-Test `pfand` prüft auf drei Seeds Auszahlung an mindestens fünf der
  sechs Öffnungstage, jede genau eine Buchung in Höhe des Pfandwerts, alle elf
  Außenbereiche und einen nie vollen Automaten.

### Vorläufig umgesetzt, Fragen an Peter

1. **Zählt der Wocheneinkauf in der Tasche?** Vorläufig nein: Lebensmittel und
   Tafelkiste haben keine Größe und belegen kein Volumen. Sonst passte der
   Einkauf aus Notiz 0032 nicht mehr in einen Gang.
2. **Heben Bewohner von sich aus Herrenloses auf?** Vorläufig nein, nur
   Eigenes, das sie draußen vergessen haben. Möglich wäre ein kleiner Anreiz
   für Gewissenhafte („Müll aufheben“).
3. **Wird Eigenes nach der Räumfrist sofort geräumt?** Vorläufig nein: an Tag 3
   herrenlos, am nächsten Morgen geräumt. Einen Tag lang darf es jeder nehmen.
4. **Was passiert mit Herrenlosem in Treppenhäusern, Läden und leeren
   Wohnungen?** Vorläufig bleibt es liegen; in öffentlichen Räumen räumt nur
   die Obergrenze. Möglich wären eine Reinigung auch drinnen und das Räumen der
   Wohnung beim Auszug.
5. **Trägt der Handwerker den Werkzeugkasten immer in der Hand?** Vorläufig ja,
   nach der Größentabelle im Projektplan (`Large`). Mit `Medium` läge er in der
   Tasche. Später lässt sich die Größe nicht folgenlos ändern: Mit `Bulky` oder
   ohne Größe lädt kein Stand mehr, in dem ein Handwerker sein Werkzeug trägt.
6. **Wohin legt ein Bewohner etwas ab, wenn man zusieht (LOD 0)?** Vorläufig
   überall derselbe zufällige Punkt im Raum. „Vor die Füße“ aus dem Projektplan
   kommt mit den Möbelprüfungen in 3.12. **Ersetzt durch Notiz 0092 (Peter, 2027-01-01):** Ein
   Bewohner mit Körper legt vor dessen Füßen ab, und nichts landet mehr in Möbeln.

Beim Bau dazugekommen, ebenfalls vorläufig:

7. **Reicht Vorbeigehen, um einen Ort zu kennen?** Vorläufig nein: Eine Straße
   ist erst bekannt, wenn der Bewohner dort etwas begonnen hat. Eigenes, das er
   dort verliert, holt er deshalb meist nicht heim.
8. **Was passiert, wenn der Behälter beim Einlegen inzwischen voll ist?**
   Vorläufig bricht der Task mit „Bedingung nicht erfüllt“ und Malus ab, und
   der Gegenstand bleibt beim Träger.
9. **Zählt es als Abbruch, wenn der Gegenstand schon beim ersten Schritt
   vergeben ist?** Vorläufig nein: Der Task gilt wie beim Slot als nicht
   begonnen, ohne Ereignis und ohne Malus.
10. **Worauf zeigt eine Aufgabe, wenn sie einen Stapel teilt?** Vorläufig auf
    den Rest, nicht auf das abgelegte Stück.
11. **Räumen Bewohner Heimgeholtes zu Hause ein?** Vorläufig nein, es bleibt in
    der Tasche.
12. **Was wird beim Laden aus Gegenständen in einem Raum, den es nicht mehr
    gibt?** Vorläufig scheitert das Laden und nennt den Ort, wie bei jedem
    anderen fehlenden Ort (Notiz 0051). Möglich wäre, sie als Abgang zu
    streichen und das im Ladebericht zu nennen.

Zum Pfand (Teil B), ebenfalls vorläufig:

13. **Wann wird der Pfandautomat geleert?** Vorläufig mit jeder Lieferung an den
    Laden. Lieferungen kommen fast stündlich, voll ist er also selten lange.
    Möglich wären feste Abholtage oder das Leeren durch das Personal.
14. **Durchsuchen Bewohner Mülleimer?** Vorläufig nein, nur der
    Flaschensammler, und zwar mit der ganzen Zone. `trash_bin.search` nutzt nur
    der Spieler.
15. **Wann werden Mülleimer geleert?** Vorläufig Montag, Mittwoch und Freitag um
    04:00.
16. **Nehmen Mülleimer nur Pfandflaschen an?** Vorläufig ja, anderen Abfall gibt
    es noch nicht.
17. **Welches Modell bekommt der öffentliche Mülleimer?** Vorläufig `trash_bin`,
    wie im Issue. Es zeigt aber eine graue Hausmülltonne (240 l). Der orange
    Straßen-Papierkorb `street_trash_can` passte besser an Gehweg und
    Haltestelle; ändern müssten sich Modell, Grundfläche und Behältervolumen.
    *Nachtrag (2027-01-01):* Vorläufig steht dort jetzt der Papierkorb, als eigener Typ
    `street_trash_can` mit demselben Volumen (Notiz 0086).
18. **Darf der Spieler Getränke kaufen, obwohl er noch nicht trinken kann?**
    Vorläufig nein: Er würde die volle Flasche nie wieder los, sie belegte Tasche
    oder Hand für immer. Mit dem Trinken kommt der Kauf dazu; dafür reicht der
    Modus `PlayerAuto` an den drei Interaktionen.
    *Nachtrag (2026-12-27):* Im Autopilot kauft er Getränke wie ein Bewohner. Was davon beim
    Ausschalten übrig ist, trinkt er von Hand zu Hause aus (`drink.finish`, Notiz 0058). Selbst
    kaufen kann er weiter nicht.
    *Nachtrag (2026-12-30):* Seit Notiz 0067 kauft er sie auch von Hand und trinkt sie am Stehtisch
    oder zu Hause.
19. **Wie viel kauft die Laufkundschaft?** Vorläufig je Stunde 2 Bier, 2 Limonaden
    und 1 Wasser, am Tag also 50 Flaschen. 93 % davon werden im Viertel getrunken.
    Weniger Verkäufe mit höherem Anteil streuen weniger als 70 mit drei Vierteln;
    das hält den unteren Rand aus Frage 21. An drei von zehn Tagen bleibt ein
    leerer Kasten stehen.
20. **Leere Flaschen auf der Fahrbahn?** Vorläufig nein, nur an Haltestelle,
    Gehwegen und in Höfen.
21. **Ist die Menge neuen Leerguts eine Regel im Szenario?** Vorläufig ja, 40 bis
    80 Stück je Öffnungstag und mindestens vier Außenzonen in `mini_7_tage`. Der
    Startwert im Issue war 40 bis 70. Gemessen über 60 Seeds zu 28 Tagen: 41 bis
    71 Stück an 1440 Öffnungstagen, im Mittel 51; ein Tag lag über 70. Der obere
    Rand kommt von den Samstagen, an denen die Bewohner bis zu 25 Getränke kaufen.
    Möglich wäre stattdessen eine Höchstzahl je Person und Tag.
22. **Gilt die Obergrenze von 400 losen Gegenständen für alle Viertel zusammen?**
    Vorläufig ja. Betroffen ist nur der Lasttest mit Kopien: Dort geht das übrige
    Leergut in die Mülleimer oder verlässt das Viertel.
23. **Wohin mit behaltenem Leergut?** Vorläufig in die Tasche, höchstens Volumen
    4, zurück beim nächsten Getränk oder ab Volumen 3 mit einem eigenen Gang.
    Möglich wäre eine Kiste zu Hause. Beide Schwellen greifen in `mini` bisher
    nicht: Über 60 Seeds zu 14 Tagen trug fast nie jemand mehr als ein Stück
    (stündlich gezählt 35 185-mal eines, zweimal zwei, nie drei). Mit Schwelle 1
    kam der eigene Gang in allen 60 Seeds vor. *Nachtrag (#58):* Über 56 Tage
    nachgemessen bleiben die Werte. Keine Schwelle bringt zugleich eigene Gänge
    und längeres Behalten (Notiz 0048, „Leergut“).
24. **Ab welchem Kassenstand kauft jemand ein Getränk?** Vorläufig ab 50 € in der
    Haushaltskasse.
25. **Wo liegt „neben dem Mülleimer“?** Vorläufig irgendwo im selben Außenbereich;
    nur der Report trennt es vom Liegenlassen. Die genaue Lage kommt mit 3.12.
26. **Wie oft bleibt Leergut liegen?** Vorläufig bei durchschnittlicher
    Persönlichkeit 30 % Mülleimer, 10 % daneben, 20 % liegen gelassen und 40 %
    behalten.
27. **Leerer Kasten als eigenes Modell?** Vorläufig `beer_crate_empty` statt des im
    Issue genannten `beer_crate`; das Modell gibt es schon.

Zum Flaschensammler (Teil C), ebenfalls vorläufig:

28. **Darf eine Runde nichts finden?** Vorläufig, Frage an Peter: ja. Er sucht,
    findet nichts, und die Zone gilt als besucht. Gemessen bleiben 65 von 100
    Suchen leer.
29. **Gehören Fahrbahnen zur Runde?** Vorläufig, Frage an Peter: ja, alle elf
    Außenzonen, obwohl auf den drei Fahrbahnen nie Leergut entsteht (Frage 20).
    Ohne sie entfielen drei von elf Wegen.
30. **Wann bringt er Flaschen weg?** Vorläufig, Frage an Peter: ab Volumen 12 von
    20 und in der letzten halben Stunde jeder Schicht auch eine einzelne Flasche.
    Das ergibt sechs bis sieben Gänge am Tag, im Mittel zu 1,45 €. Der Projektplan
    rechnet bei ganz voller Tasche und vollen Händen mit etwa 5 €.
31. **Was tut ein kranker Sammler?** Vorläufig, Frage an Peter: Er bleibt zu Hause
    wie jede Rolle mit Schicht, ohne Ersatz. Wer nur leicht krank ist, sammelt
    weiter und heilt dabei langsamer.
32. **Zählt eigenes Leergut zum Ertrag?** Vorläufig, Frage an Peter: ja, alles, was
    er am Automaten bekommt.
33. **Stimmen Suchzeit und Ertragsband?** Vorläufig, Frage an Peter: 60 bis 120
    Sekunden je Zone, 5 je Stück; Band 20 bis 75 € je Woche aus dem Issue, oben
    also die halbe Sozialleistung. Gemessen 53 bis 61 €, in der Nachprüfung über 24
    Seeds zu 28 Tagen 52 bis 64 €, und rund 2 € je Stunde. Das
    sind 24 % vom Stundenlohn des Verkäufers (520 € für 60 Stunden); der
    Projektplan nennt 20 bis 30 % einer Aushilfe, die es als Rolle noch nicht gibt.
34. **Darf ein einziger Sammler das Viertel leer räumen?** Vorläufig, Frage an
    Peter: ja. Er bringt 97 % des neuen Leerguts zurück; für die Stadtreinigung
    bleibt nichts, für einen sammelnden Spieler nur, was er vor ihm findet. Der
    Projektplan will dem Spieler etwa die Hälfte lassen. Zu klären mit 4.15, etwa
    über kürzere Schichten oder weniger Zonen je Tag.
    *Nachtrag (Notiz 0081):* Neben einem sammelnden Spieler bekommt er rund die Hälfte, ohne
    Änderung an Schichten und Zonen.
35. **Leidet der Spaß des Sammlers zu sehr?** Vorläufig, Frage an Peter: so
    belassen. Spaß liegt bei ihm in der ersten Woche im Mittel 390 Minuten unter
    10, über vier Wochen 580 Minuten je Woche (je Seed 380 bis 840). Bei derselben
    Person ohne Arbeit sind es in beiden Fällen etwa 100.
36. **Gilt der Mindestertrag auch in einer Krankheitswoche?** Vorläufig, Frage an
    Peter: nein, dann gilt nur die Obergrenze. Er bleibt ja zu Hause (Frage 31). Mit
    Erkältung kamen in der Prüfung Wochen mit 0 bis 15 € vor. In `pfand_7_tage` wird
    er nicht krank.
37. **Darf er länger als vier Stunden am Tag sammeln?** Vorläufig, Frage an Peter:
    ja. Der Projektplan nennt höchstens zwei Blöcke zu je zwei Stunden, also 24
    Stunden je Woche; gemessen sind 27 bis 28. Er sucht schon auf dem Weg zum
    Treffpunkt, und eine begonnene Aufgabe läuft nach Schichtende zu Ende. Strenger
    ginge es mit kürzeren Schichten.

## Alternativen

- **Inventar als Komponente je Raum.** Verworfen wie in 0025: Der Ort steht am
  Gegenstand, sonst könnten zwei Listen auseinanderlaufen.
- **Eigene Komponente für Interaktionen mit Gegenständen.** Verworfen: Ob
  jemand beschäftigt ist, lesen viele Stellen an `ActiveInteraction`. Eine
  vergessene zweite wäre ein stiller Determinismusfehler.
- **Gegenstand als Objekt mit einem Slot.** Verworfen: Hunderte Entities mit
  Slots, Verschleiß und Belegung für etwas, das nur einen Ort hat.
- **Räumen und Eigentumsverlust in derselben Nacht.** Dann käme Vergessenes nie
  als Fundsache in Umlauf (Frage 3).
- **Frist je Gegenstand als Ereignis.** Verworfen: Sie bräuchte Weckzeiten für
  Gegenstände; der tägliche Takt reicht.
- **Eigenes über der Obergrenze sofort räumen.** Verworfen: Das nähme jemandem
  Eigentum vor der Frist. Eigenes zählt aber bei der Grenze mit und verdrängt
  Herrenloses.

## Folgen

- **Verhalten in `mini`** (gegen den Stand ohne Pfand, je 28 Tage; Käufe,
  Leergut und Rufe über 60 Seeds, der Rest über acht):
  - Bewohner kaufen im Mittel 4 Getränke je Öffnungstag, samstags 11 und
    höchstens 25. Manche gehen mehrmals hintereinander, in acht Seeds höchstens
    siebenmal am Tag. Eine Höchstzahl je Person gibt es nicht.
  - Unter 10 fallen die Bedürfnisse insgesamt nicht öfter als vorher: Durst
    seltener, Hygiene etwas öfter (170 statt 160 Minuten). Schlaf in der Summe,
    Arbeitszeit und Miete bleiben. Aus dem Hahn trinken die Bewohner knapp 1 %
    seltener.
  - Die Laufzeit steigt nicht. Dafür scheidet ein Kandidat ohne Anlass schon vor
    der Wegschätzung aus (`lacks_occasion`). Die Prüfung spiegelt die
    Bedürfnisse und die Tags mit Planbonus aus `score_task`; ein neuer Tag mit
    Planbonus muss auch dort stehen. Dass beide gleich entscheiden, prüft
    `lacks_occasion_mirrors_the_full_score`.
  - Unterbrechungen nehmen um 10 % zu, vor allem samstags: Das Personal wird
    öfter an die Kasse gerufen.
  - Neues Leergut fällt in acht Außenzonen an, am Tagesende liegen höchstens 210
    Stücke lose. Die Grenze von 40 je Raum wird erreicht, dann nehmen die
    Mülleimer den Rest. Der Automat ist nie voll.
  - `deposit.return_own` und `kiosk.finish_drink` kamen in der Messung nicht vor:
    Behaltenes ging immer mit dem nächsten Getränk zurück (Frage 23).
  - Mit Status-Effekten, über je 40 Seeds von `heizungsausfall`,
    `maengel_7_tage` und `maengel_14_tage`: Zahl der Erkältungen,
    Krankmeldungen, Lohnausfall und Mietzahlungen bleiben, neues Leergut liegt
    bei 41 bis 71 Stück. Kranke gehen etwa so oft zum Kiosk wie Gesunde und
    trinken öfter aus dem Hahn.
- **Der Flaschensammler, gemessen** in `pfand_7_tage` über 20 Seeds zu 7 Tagen und
  acht Seeds zu 28 Tagen, daneben dieselben Seeds mit derselben Person als
  Arbeitslosem:

  | Größe | 7 Tage, 20 Seeds | 28 Tage, 8 Seeds |
  | --- | --- | --- |
  | Ertrag je Woche | 52,86 bis 59,35 €, Mittel 56,24 € | 52,86 bis 60,77 €, Mittel 56,90 € |
  | Stunden je Woche | 27,3 bis 27,7 | 27,2 bis 27,9 |
  | Ertrag je Stunde | 1,91 bis 2,14 € | 1,91 bis 2,20 € |
  | Tage mit Auszahlung | 6 von 6 | 24 von 24 |
  | Suchen, davon vergeblich | 319, 207 | 1254, 804 |
  | Suchen je Außenzone | 27 bis 31 | 112 bis 117 |
  | Neues Leergut, zurückgegeben | 304, 297 | 1216, 1207 |

  - Der Ertrag liegt im Band, kein Content-Wert musste geändert werden. Kein Lauf
    verletzt eine Erwartung, jede Auszahlung gleicht dem Pfandwert, der Automat ist
    nie voll.
  - Die Stunden übersteigen die 24 der Schichten (Frage 37). Leerlauf
    im Dienst höchstens 6 Minuten je Woche, abgebrochene Runden oder Rückgaben
    keine.
  - Die Miete kommt immer pünktlich. Nach 28 Tagen hat er 910 bis 969 € in der
    Kasse, als Arbeitsloser 726 bis 778 €.
  - Hunger, Durst, Energie und Blase fallen nie unter 10. Hygiene liegt in 28 Tagen
    im Mittel 18, höchstens 50 Minuten darunter, als Arbeitsloser nie. Zu Spaß
    siehe Frage 35. Geselligkeit bleibt bei beiden fast immer auf 0; er lebt allein,
    das war schon vorher so.
- **Ohne Sammler ändert sich nichts:** Alle vorhandenen Szenarien liefern dieselben
  Kennzahlen wie vor Teil C. Nur der Hash ist anders, weil elf Objekte
  dazugekommen sind.
- **Im Speicherstand (Notiz 0051):** keine neue Komponente oder Ressource, aber
  in vorhandenen der Ort `Loose` mit dem Typ `LoosePose`, die Handplätze, der
  Schlüssel `ReservationKey` (Slot oder Gegenstand) und das Feld `item` an Ziel
  und laufender Interaktion; ihr Objekt ist bei losen und getragenen
  Gegenständen `ObjectId::NONE`. Raumindex und `CarryCapacity` entstehen beim
  Laden neu, `ItemRules` ist Content. Die Stadtreinigung hat keinen eigenen
  Zustand.
- **Pfand im Speicherstand:** `DepositCounters` ist ein Feld von
  `BusinessCounters` und steht im Hash. Ältere Stände laden es leer.
- **Ansprüche im Speicherstand:** `ItemClaims` ist eine neue Ressource, im Hash
  und im Stand; ältere Stände laden sie leer. Ein Anspruch besteht genau
  dann, wenn der Agent gerade Leergut sammelt. Sammelt er beim Laden nicht, gilt
  der Stand als beschädigt. An einem Außenbereich darf der Anspruch leer sein.
  Mülleimer, die ein älterer Stand nicht kennt, stellt das Laden leer auf.
- **Geänderte Größen beim Laden:** Passt etwas nach einer Änderung am Content
  nicht mehr (Größe einer Ware, Volumen von Tasche oder Behälter, Grundriss),
  scheitert das Laden mit einer Liste. Der Stand gilt dabei nicht als
  beschädigt. Ebenso, wenn Herrenloses in einem Objekt steckt, das kein
  öffentlicher Behälter dafür mehr ist. Wer gerade zu einem geänderten Behälter
  unterwegs ist, bricht ohne Malus ab. Wird der Automat größer, bleibt ein
  voller wie im laufenden Spiel bis zur nächsten Lieferung gesperrt.
- **Spieler** (*Nachtrag:* seit Notiz 0081 mit `UseItem`)**:** Seine Auswahl (Notiz 0050) nennt immer ein Objekt, und kein
  Objekt bietet die sechs Interaktionen an. Er bekommt darauf eine Absage, und
  nichts ändert sich. Der Ablauf selbst kennt seinen Modus schon; es fehlen
  nur eine Auswahl für Gegenstände und das Zielen darauf.
- **Nie Geräumtes:** Herrenloses drinnen bleibt bis zur Obergrenze liegen, in
  privaten Räumen für immer (Frage 4).
- **Ablegen als Schritt einer Aufgabe:** Legt eine Aufgabe draußen etwas mit
  `item.put_down` ab, ist es sofort wieder ein Kandidat zum Heimholen. Die
  Aufgaben rund ums Getränk nehmen deshalb nur `item.discard` und
  `item.put_into`, beides macht herrenlos. Einen Schritt „zu Hause ablegen“ gibt
  es nicht: Heimgeholtes bleibt in der Tasche (Frage 11), Leergut geht zum
  Automaten.
- **Körper beim Zusehen:** Beim Aufheben steht der Körper in LOD 0 am
  Standpunkt im Raum, nicht am Gegenstand, und manchmal noch kurz an einem
  Slot, den er nicht mehr belegt. Beides gehört zum Weg zur Pose in 3.12. Seit
  Notiz 0092 geht er zum Gegenstand.
- **Besuchsgedächtnis im Speicherstand:** `VisitedPlaces` ist eine neue Komponente,
  im Hash und im Stand, nur bei Agenten, die schon eine Runde begonnen haben.
- **Spieler am Außenbereich:** In der Simulation kann er ihn absuchen. Das
  Fadenkreuz trifft ihn nicht, weil er keinen Körper hat; das kommt mit 4.15.
