# Content

Alle datengetriebenen Inhalte als RON-Dateien (Leitprinzip 3: neue Inhalte
erfordern keinen neuen Rust-Code). Gelesen werden sie **ausschließlich** über
`city_content`.

| Datei | Inhalt | Ab Phase |
| --- | --- | --- |
| `needs.ron` | Bedürfnisse mit Abbauraten und Startwerten | 0 |
| `calendar.ron` | Wochentage, Feiertage, Jahreszeiten | 1 |
| `roles/` | Rollen und Tagespläne; optional eine Rollen-Ausrüstung mit größerer Tasche (`gear_bag`), ein Treffpunkt statt eines Arbeitsorts (`workplace_place`) und Schichten ohne feste Arbeitszeit (`fixed_hours: false`), beides für den Flaschensammler (Notiz 0046) | 1 |
| `names.ron` | Vor- und Familiennamen für die Bewohner-Generierung | 1 |
| `districts/` | Viertel: Gebäude, Räume, Portale, Möblierung, Belegung; Ladeneinheiten verweisen mit `business` auf einen Betriebstyp (Notiz 0026); Startwerte je Wohnung (`start: (balance, pantry_per_member)`) und Notunterkunft mit `HomelessOrLacking(stay, pass)` (Notiz 0027; siehe `districts/README.md`) | 1 |
| `objects.ron` | Objekttypen mit Slots und Verschleißprofil; Warteschlange (`queue`) mit Warteplätzen als Slots (Notiz 0024); Auslagen, Stehtisch und Kühlschrank (Notiz 0025); die Auslage hat keinen Staff-Slot, Lieferung und Backen legen direkt hinein (Notiz 0026); Kühlschrank mit `pantry.take`, Tafelausgabe `food_bank_counter` (Notiz 0027); Verschleißprofil (`wear`: je Nutzung, je Tag, Ausfallschwelle, Ausfallskala) und Werkbank `craft_bench` des Handwerkers (Notiz 0028); optional ein Behälter für einzelne Gegenstände (`container`: Volumen, angenommene Tags, öffentlich; Notiz 0046); Pfandautomat `deposit_machine`, Mülleimer `trash_bin` und Getränkekühlschrank `drink_cooler` (Notiz 0046); Außenbereich `outdoor_area` (Tag `public_outdoor`) ohne Modell und Grundfläche, höchstens einer je öffentlicher Außenzone (#79); Schwarzes Brett `notice_board`, Palette `delivery_pallet` und Lagerregal `storage_rack` (Tags `gig`, `gig_board`, `gig_pallet`, `gig_rack`), nur für Gelegenheitsjobs (Notiz 0064); Tag `wall_mounted`: Das Modell hängt an der Rückseite der Grundfläche (Notiz 0066) | 2a |
| `interactions.ron` | Interaktionen (Vertrag für Spieler und NPCs); mehrere Akteure (`counter.handover`) und Unterbrechbarkeit (`interruptible`) nach Notiz 0024; Waren nehmen, bezahlen, einlagern und essen (Notiz 0025); Backen erzeugt Ware (`ProduceGoods`), Werkzeug und Ersatzteile nehmen (Notiz 0026); eigene Zutat nehmen (`TakeOwnGoods`), Vorrat einkaufen (`TakeGoodsForPantry`), Tafel (`ReceiveGoods` mit Bedingung `FoodBankEligible`), Kochen mit Zutat (`stove.cook`) (Notiz 0027); Reparaturen `repair.*` mit `MayModify`, Werkzeug, Ersatzteil und `SetCondition`, Bereitschaft `craft.standby`, Schritte `craft.prepare`/`craft.report` ohne Werbung (Notiz 0028); Gegenstands-Interaktionen `item.*` (aufheben, ablegen, wegwerfen, einlegen, umlagern, verzehren): genau ein Effekt auf einen Gegenstand, ein Akteur mit leerem Slot, kein Objekttyp bietet sie an; Bedingungen `ItemOwner` und `CarryFree` (Notiz 0046); Leergut zurückgeben `deposit.return` (`ReturnDeposit`), mit zusätzlicher Dauer je Stück (`per_item`), und aus dem Mülleimer sammeln `trash_bin.search` (`CollectDeposit`) (Notiz 0046); eine ganze Außenzone absammeln `area.collect_deposit` (`CollectDeposit(from: Place)`), auf dem ersten freien Slot aus `slot` und `or_slots` (#79); `goods.take_*` von Essen und Lebensmitteln auch für den Spieler mit `PlayerAuto` (Notiz 0050), Getränke mit Pfand vorerst nur für Bewohner (Notiz 0046); `drink.finish` nur für den Spieler: trinkt am Kühlschrank aus, was der Autopilot gekauft hat (Notiz 0058); Gelegenheitsjobs `gig.*` mit `Gig(Schritt)`, nur für den Spieler, der den Job gerade hat (Notiz 0064) | 2a |
| `goods.ron` | Warentypen mit Tags, Verkaufs- und Einkaufspreis und Bedürfnisgewinn beim Verzehr; wo Ware liegt und wem sie gehört, ist Zustand der Simulation (Notiz 0025); Werkzeug und Ersatzteile für den Kiosk (Notiz 0026); Vorrat (`pantry`) und Zutaten (`ingredient`): `groceries` 2,50 €, `food_parcel` der Tafel ohne Sortiment (Notiz 0027); optional für Gegenstände in der Welt: Größe (`size`), Rest nach dem Verbrauch (`remains`), Modell (`model`, Pflicht mit `size`), Pfandwert am leeren Typ (`deposit`, setzt den Tag `deposit`); Getränke und Leergut (Notiz 0046); Kiste `delivery_crate` (Tag `gig_crate`) ohne Preis für den Kistenjob (Notiz 0064) | 2a |
| `businesses.ron` | Betriebstypen: Sortiment mit Zielbestand und Versorgung (Lieferung oder eigene Herstellung) und Rollen des Personals; offene Stellen für den Spieler mit `openings`, die Rolle dazu steht in `roles.ron` (Notiz 0063); Ladeneinheiten verweisen mit `business` darauf; nur sie sind Betriebe mit Kundenfenster nach Personal, Bestand, Lieferung und Ladenschluss (Notiz 0026); `groceries` im Kiosk (Notiz 0027), Zielbestand 160 (Notiz 0032); Getränke mit Pfand und leere Kästen im Kiosk (Notiz 0046) | 2a |
| `tasks.ron` | Zusammengesetzte Aktionen mit Bindings und Kompensationen (Notiz 0021); Schrittart `Queue` (Notiz 0024); Einkaufen mit Kasse `shop.buy_bread` mit `ReturnGoods` (Notiz 0025); `shop.leave` (Laden verlassen nach Schluss, feste Form, Notiz 0026); Haushaltsaufgaben mit `household: Some(Groceries)` bzw. `Some(FoodBank)` (höchstens ein Task je Art), `food.cook`, `pantry.put_away` (Notiz 0027); Auftrags-Task `craft.job` (`AssignedJob`), Schritt `Order` mit Kompensation `CancelOrder` in `defect.order_repair` (Notiz 0028); bei `item.*` nennt `at` den Gegenstand, beim Einlegen `at` den Behälter und `item` den Gegenstand; Quellen `FrontOf` und `CarriedGoods`, Bedingung `MoneyAtLeast`, gewichtete Wahl `WeightedOf`; Getränk am Kiosk `kiosk.buy_drink`, `kiosk.finish_drink`, Leergut wegbringen `deposit.return_own`; Runde und Einlösen des Flaschensammlers `deposit.collect_round`, `deposit.return_all`, Quelle `LeastRecentlyVisitedPlace` (Notiz 0046); `shop.checkout` (anstehen und bezahlen, für den Spieler, Notiz 0050); Gelegenheitsjobs `gig.*` im Autopilot (Notiz 0064); Freizeit der Untätigen `pastime.*`, feste Form wie `shop.leave` (Notiz 0067) | 2a |
| `status_effects.ron` | Status-Effekte (Notiz 0045): Erkältung und Erschöpfung mit Auslöser, Verlauf der Intensität, Ende (mit `working_percent` langsamer bei der Arbeit), Faktoren auf Abbauraten (`need_decay`, kein Bedürfnis mit `wake_below`) und auf Tags in der Aktionswahl (`utility_by_tag`), Krankmeldung (`sick_leave_from`) und Arbeitsqualität (`work_quality`, ohne Wirkung bis M4); den Lohn bei Krankheit regelt `sick_pay` in `roles.ron` | 2b |
| `balance.ron` | Balancing-Profil: Startguthaben, Sozialleistung, Lohntakt (Notiz 0019); Raumklima mit Außentemperatur-Kurve, Heizen, Wärmeverlust und Komfort (Notiz 0023); Warteschlangen (`queues`) mit Ungeduld und Wartefrist auf Mitakteure (Notiz 0024); Waren (Notiz 0025, seit Notiz 0026 leer); Betriebe mit letztem Einlass, Toleranz beim Öffnen, Halten des Personals und Laufkundschaft (Notiz 0026), dazu deren Getränke mit Pfand (`walk_in_drinks`, Notiz 0046); Haushalt mit Startvorrat, Tagesbedarf, Reserve, Fristen, Vorlauf und Dringlichkeit der Haushaltsaufgaben und Tafel-Schwelle (Notiz 0027); Instandhaltung (`maintenance`): Eigentümer-Politik, Handwerksbetrieb mit Festpreis, Reparaturen je Typ (Notiz 0028); Miete (`rent`) mit Grundpreisen je m², Kaution, Grundbedarf-Rest und Mahnfristen (Notiz 0031); Mietminderung (`rent_reduction`) mit Pflichtobjekten und Sätzen, Zufriedenheit der Mieter (`satisfaction`) mit Gewichten, Tagesschritten und Kündigungsfrist (Notiz 0047); Gegenstände in der Welt (`items`): Taschenvolumen, Räumfrist der Stadtreinigung (täglich 04:00), Leerungstage der Mülleimer (`bin_days`), Obergrenzen loser Gegenstände, Abstand zur Raumkante, Volumen für den eigenen Gang zum Automaten (`return_empties_from`), Schwelle, letzte Minuten und Wiedervorlage des Flaschensammlers (`collector_*`); Gewichte für `WeightedOf` nach Persönlichkeit (`choices`) (Notiz 0046); Aktionswahl (`decision`) mit Punkten für Weg, Geld, Plan, Pflicht und Rufe, Schwellen für Anlass und Auswahl, Vorrang bei kritischem Durst (Notiz 0022) und der Sperre nach einem Abbruch (Notiz 0048); Spieler (`player`) mit Startguthaben und Vorrat (Notiz 0050). Werte außerhalb ihres Bereichs und unbekannte Felder sind Fehler; Gelegenheitsjobs (`gigs`) mit Lohn, Kistenzahl und Frist (Notiz 0064); Freizeit der Untätigen (`pastime`) mit Abschnitten, Gewichten und Obergrenzen (Notiz 0067) | 2a |
| `balance_<name>.ron` | Balance-Profil: nur die Abweichungen von `balance.ron`, erlaubt sind `player.balance` und die Beträge unter `estate`. Ein Szenario wählt es mit `balance: Some("<name>")`, die Kommandozeile mit `--balance <name>` (Notiz 0099) | 5 |
| `decor/<viertel>/` | Kulisse (Notiz 0075): Props ohne Funktion, eine Datei je Raumgruppe, der Name ist frei. Einträge `OnObject`, `OnWall`, `OnCeiling`, `OnFloor`, `Standing`; Beispiel `decor/mini/a_flat_2.ron`; dazu Vorlagen je Raumart (`templates`, Notiz 0083), Beispiel `decor/mini/wohnungen.ron` | 4 |
| `decor/props.ron` | Katalog der Kulisse mit Maßen, erzeugt von `scripts/measure-props.py` | 4 |
| `validation.ron` | Regeln des Content-Validators: Pflicht-Tags je Wohnung, Fläche je Person (Notiz 0020); Pflicht-Tags bestimmen auch, was in einer Wohnung „fehlt“ (`HomelessOrLacking`, Notiz 0027) | 2a |

Regeln: Dauern immer in Spielzeit, stabile String-IDs (werden in
Speicherständen referenziert), IDs nie umbenennen ohne Migration.

Prüfen: `cargo run -p city_headless -- --validate` meldet alle Verstöße
gegen die Regeln des Gebäude-Validators (Notiz 0020), auch in CI.

Möbel (Issue #116): Objekttypen mit Modell tragen in `objects.ron` eine
Grundfläche
`footprint: Some(Footprint(width: …, depth: …, height: …, offset: (x, z)))`
in Metern: Breite entlang x, Tiefe entlang z, Vorderseite nach +z. Breite und
Tiefe müssen größer als 0,1 m sein, sonst kann das Möbel im Raster der
Navigation verschwinden (Issue #140). `height` ist optional (Standard 1,0),
ebenso `offset` (Standard 0): Er nennt die Mitte der Grundfläche gegen den
Objektursprung, für Modelle, die nicht mittig im Ursprung sitzen (Issue #141),
und ist je Achse kleiner als die halbe Seite. Slots messen vom Ursprung. Ein
platziertes Objekt kann in `districts/` eine Pose bekommen:
`pose: Some(PoseDef(x: <m>, y: <m>, rot: 0|90|180|270))`. Sie setzt den
**Objektursprung** (nicht die Mitte der Grundfläche) in Plan-Metern (x Ost,
y Süd) innerhalb des Raum-Rechtecks, `rot` gegen den Uhrzeigersinn von oben
(0: Vorderseite nach Süden, 90: Osten, 180: Norden, 270: Westen); der Versatz
dreht mit. Objekte ohne Pose stellt `city_graybox` automatisch an die
Wände und in den Raum. Posen sind Feinarbeit, der Validator prüft sie wie
die Automatik: keine Möbel in Türvorzonen, auf Treppen oder übereinander,
Freiquadrate (±0,3 m um den Zugangspunkt eines Slots) verschiedener Objekte im
selben Raum ohne Überlappung (Regel 10), jeder Slot von jedem Portal des Orts
erreichbar (Regel 5). Türen und Durchgänge brauchen eine `position`, sonst
Regel 2.

Kulisse (Notiz 0075): Wer Räume einrichtet, legt unter `decor/<viertel>/` eine eigene Datei an:

```ron
DecorFile(
    decor: [
        // x, y (Höhe) und z vom Ursprung des Möbels, Vorderseite +z; rot in ganzen Grad.
        OnObject(prop: "cooking_pot", object: "a_flat_2_stove", x: 0.145, y: 0.91, z: -0.12, rot: 25),
        // along: Mitte im Grundriss (x an Nord- und Südwand, sonst y); height: Unterkante.
        OnWall(prop: "upper_cabinet", room: "a_flat_2_room", wall: South, along: 18.65, height: 1.45),
        OnCeiling(prop: "ceiling_lamp", room: "a_flat_2_room", x: 16, y: -8.5),
        OnFloor(prop: "pizza_box", room: "a_flat_2_room", x: 13.7, y: -10.6, rot: 20),
        Standing(prop: "coat_rack", room: "a_flat_2_room", x: 12.35, y: -7.5, rot: 90),
    ],
)
```

`OnDecor` stellt etwas auf andere Kulisse (`height` ab dem Boden), `curtain: true` an `OnWall` hängt
einen Vorhang vor ein Fenster. Statt einzelner Plätze richtet eine Vorlage alle Räume einer Art ein
und sucht die Plätze selbst (Notiz 0083, Beispiel `decor/mini/wohnungen.ron`):

```ron
DecorFile(
    templates: [
        RoomTemplate(
            kind: "living",
            groups: [
                DecorGroup(
                    id: "esstisch",                    // daraus folgt die Auswahl je Raum
                    props: ["dining_table"],           // eins davon
                    percent: 80,                       // in so vielen von hundert Räumen
                    place: Free(near: Some("stove")),  // oder Wall, Hang, Window, Beside, OnTop
                    clear: 0.7,
                    parts: [
                        Beside(props: ["chair"], x: 0, z: 0.48, rot: 180),
                        On(props: ["coffee_mug", "newspaper"], x: 0.2, z: 0.1, turn: 300),
                    ],
                ),
            ],
        ),
    ],
)
```

`within: Some(0.1)` lässt eine Gruppe weg, wenn sie weiter vom Möbel in `near` entfernt stünde.
`only_homes: true` an der Vorlage nimmt Räume derselben Art außerhalb von Wohnungen aus (Notiz 0090).

IDs, Maße und Dreiecke stehen in `decor/props.ron`. Ein Test begrenzt die Dreiecke je Haus und
draußen (Notiz 0072). Bei Props mit `foot` (Baum, Laterne) ist nur
diese Fläche im Weg, nicht die Krone. Wo die Möbel stehen, zeigt der Snapshot
`mini_placements`. Danach `--validate`, dann im Bild ansehen.
Lampen gehen von selbst mit dem Licht ihres Raums an und aus (Notiz 0085).

Szenarien (`scenarios/`, Format `ScenarioDef` in `city_content`) können
Wohnungen überschreiben (Notiz 0027):
`households: { "<einheit>": (members: Some([...]), balance: Some(<cent>),
pantry_per_member: Some(<portionen>), housing_benefit: Some(false)) }`.
`members` ersetzt die Rollen bei gleicher Anzahl; Einkommen folgt den Rollen,
ein Betrag als Einkommen ist nicht vorgesehen. `housing_benefit: Some(false)`
streicht den Wohnkostenanteil zur Miete (Notiz 0031). Die Überschreibung gilt
vor dem Kopieren des Viertels.
Beispiele: `scenarios/ohne_geld_14_tage.ron`,
`scenarios/zahlungsunfaehiger_mieter.ron`.

Seit #54 (Notiz 0028) überschreiben Szenarien auch platzierte Objekte und
die Politik der Eigentümer: `objects: { "<objekt>": (condition: Some(<0–100>),
broken: Some(true)) }` und `owners: { "<eigentümer>": "<politik>" }`.
Beispiele: `scenarios/maengel_7_tage.ron`, `scenarios/maengel_14_tage.ron`,
`scenarios/heizung_reparatur.ron`, `scenarios/vernachlaessigter_mangel.ron`. Überblick über alle Szenarien im
[README](../README.md#szenarien).

Die Erwartung `Band` (Notiz 0048) hält eine Kennzahl über den ganzen Lauf
zwischen festen Grenzen, die dazugehören:
`Band(metric: <Kennzahl>, min: Some(<n>), max: Some(<n>))`. Eine Grenze darf
fehlen.

| Kennzahl | Bedeutung |
| --- | --- |
| `MoneyGrowthPerWeek` | Wachstum der Geldmenge je Woche in Cent, vom Ende eines Zahltags zum nächsten; braucht mindestens 15 Tage, sonst ist das Band verletzt |
| `Evictions` | Räumungen seit Beginn |
| `TenantMoveOuts` | Auszüge nach Kündigung durch den Mieter seit Beginn |
| `BusinessDaysNegative` | Tage in Folge, an denen ein Betrieb am Tagesende im Minus steht; nur `max` |

Nicht geladen wird ein Band ohne Grenze, mit `min` über `max` oder mit negativer
Grenze (außer beim Geldwachstum). Das Geldwachstum steht in jedem Report als
`geldmenge_woche`.
