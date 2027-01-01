//! Bausteine des Interaktionsvertrags: Bedingungen und Effekte.
//!
//! Der Vertrag ist für Spieler und NPCs identisch (Leitprinzip 2). Die
//! Varianten hier sind ein erster Ausschnitt aus dem Projektplan
//! (Kapitel „Smart Objects und Interaktionsvertrag“) und werden in
//! Phase 2a erweitert. Neue Varianten nur anhängen, nie umbenennen –
//! Content-Dateien und Speicherstände referenzieren sie über ihren Namen.

use crate::money::{FlowCategory, Money};
use serde::{Deserialize, Serialize};

/// Bedingung, die vor oder während einer Interaktion erfüllt sein muss.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Condition {
    /// Zustandsflag des Objekts ist gesetzt (z. B. `"broken"`).
    ObjectFlag(String),
    /// Akteur trägt einen Gegenstand mit diesem Tag. Neben den Tags der
    /// Warentypen gibt es die vom Status abgeleiteten Tags `unpaid_goods`
    /// (unbezahlte Ware des Betriebs, dem das Objekt gehört) und
    /// `paid_goods` (eigene Ware) (Issue #49). Gilt bei mehreren Akteuren nur
    /// für den ersten.
    InventoryHasTag(String),
    /// Akteur darf das Objekt verändern (Eigentümer, beauftragter Handwerker,
    /// Mieter bei Kleinreparaturen in der eigenen Wohnung).
    MayModify,
    /// Zustandsflag des Objekts ist **nicht** gesetzt (z. B. `"broken"` für normale Nutzung).
    NotObjectFlag(String),
    /// Die Haushaltskasse des Akteurs hält mindestens diesen Betrag
    /// (Entscheidungsnotiz 0019). Ohne Haushaltskasse ist sie nie erfüllt,
    /// außer der Betrag ist null oder kleiner.
    MoneyAtLeast(Money),
    /// Die Haushaltskasse des Akteurs deckt den Preis der getragenen
    /// unbezahlten Ware des Betriebs, dem das Objekt gehört (Issue #49). Gilt
    /// bei mehreren Akteuren nur für den ersten.
    MoneyCoversGoods,
    /// Der Haushalt des Akteurs ist tafelberechtigt: Die Haushaltskasse liegt
    /// unter der Schwelle je Mitglied aus `balance.ron` (`household.
    /// food_bank_threshold_per_member`) mal der Zahl der Mitglieder. Ohne
    /// Haushalt nie (Issue #52). Gilt bei mehreren Akteuren nur für den ersten.
    FoodBankEligible,
    /// Der Akteur kann etwas zusätzlich tragen (Issue #79). `volume` 0: den
    /// Gegenstand, auf den die Interaktion wirkt; sonst muss dieses Volumen
    /// in der Tasche oder eine Hand frei sein.
    CarryFree {
        #[serde(default)]
        volume: u32,
    },
    /// Wem der Gegenstand gehört, auf den die Interaktion wirkt: Einer der
    /// Fälle muss gelten (Issue #79).
    ItemOwner(Vec<ItemOwnership>),
    /// Der Akteur hat diesen Status-Effekt aus `status_effects.ron` (z. B.
    /// `"exhaustion"`, Issue #57). Gilt bei mehreren Akteuren nur für den
    /// ersten.
    HasStatus(String),
    /// Der Haushalt des Akteurs hat eine Wohnung (`true`) oder keine mehr (`false`, nach
    /// einer Räumung; Issue #171, Notiz 0070). Ohne Haushalt nie: Was der Akteur dabei
    /// bekommt, gehörte sonst niemandem.
    Housed(bool),
}

/// Eigentum an einem Gegenstand aus der Sicht des Akteurs (Issue #79).
/// Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemOwnership {
    Ownerless,
    /// Gehört dem Haushalt des Akteurs.
    OwnHousehold,
    /// Gehört einem anderen Haushalt oder einem Betrieb.
    Foreign,
}

/// Wirkung einer abgeschlossenen (oder anteilig abgebrochenen) Interaktion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    /// Verbraucht ein Stück eigener Ware mit diesem Tag (getragen oder im
    /// Objekt); der Bedürfnisgewinn kommt aus dem Warentyp (Issue #49).
    ConsumeTag(String),
    /// Setzt ein Zustandsflag des Objekts.
    SetFlag(String, bool),
    /// Setzt den Zustand (`condition`) des Objekts in den Grenzen `min..=max`;
    /// bei `by_quality` bestimmt die Ausführungsqualität den Punkt.
    SetCondition { min: u8, max: u8, by_quality: bool },
    /// Ändert ein Bedürfnis des Akteurs.
    ChangeNeed(String, i32),
    /// Ändert ein Bedürfnis kontinuierlich während der Interaktion (Punkte pro Spielstunde).
    ChangeNeedOverTime(String, f32),
    /// Überweist `amount` von `from` an `to`, sobald die Interaktion
    /// abgeschlossen ist (Entscheidungsnotiz 0019). Reicht das Guthaben nicht,
    /// wird die Buchung abgelehnt und nichts ändert sich.
    TransferMoney {
        from: MoneyParty,
        to: MoneyParty,
        amount: Money,
    },
    /// Nimmt ein Stück dieses Warentyps unbezahlt aus dem Objekt in die
    /// Tasche (Issue #49). Eigentümer bleibt der Betrieb des Objekts.
    TakeGoods(String),
    /// Bezahlt die getragene unbezahlte Ware des Betriebs, dem das Objekt
    /// gehört, in einer Buchung aus der Haushaltskasse (Issue #49).
    PayForGoods,
    /// Legt eigene getragene Ware mit diesem Tag ins Objekt (Issue #49).
    StoreGoods(String),
    /// Stellt bis zu `qty` Stück dieser Ware für die Auslagen des Betriebs
    /// her, dem das Objekt gehört, höchstens bis zum Zielbestand; die Zutaten
    /// kosten den Einkaufspreis an den Großhandel (Issue #51). Ohne Betrieb
    /// wirkungslos.
    ProduceGoods { good: String, qty: u32 },
    /// Nimmt ein Stück eigener Ware mit diesem Tag aus dem Bestand des
    /// Objekts in die Tasche (z. B. eine Zutat aus dem Kühlschrank).
    /// Eigentümer muss die Haushaltskasse des Akteurs sein (Issue #52).
    TakeOwnGoods(String),
    /// Nimmt unbezahlte Ware `good` für den Vorrat des Haushalts aus der
    /// Auslage in die Tasche, als ein Posten. Menge: der Bedarf des Haushalts
    /// bis zum Ziel der laufenden Haushaltsaufgabe, höchstens
    /// `max_per_member` je Mitglied, der Bestand des Postens und so viel, wie
    /// die Kasse bezahlen kann (Issue #52). Eigentümer bleibt der Betrieb.
    TakeGoodsForPantry { good: String, max_per_member: u32 },
    /// Ware `good` entsteht als Zufluss aus der Außenwelt in der Tasche,
    /// Eigentümer die Haushaltskasse des Akteurs (Tafel). Menge: der Bedarf
    /// des Haushalts bis zum Ziel der Aufgabe, höchstens `per_member` je
    /// Mitglied (Issue #52).
    ReceiveGoods { good: String, per_member: u32 },
    // Gegenstands-Interaktionen (Issue #79): Ziel ist ein Gegenstand statt
    // eines Slots; jeder Effekt wirkt auf ein Stück.
    /// Hebt den losen Gegenstand (oder aus einem öffentlichen Behälter) auf.
    /// Er gehört danach dem Haushalt des Akteurs.
    PickUpItem,
    /// Legt den getragenen Gegenstand lose im Raum ab; mit `give_up` wird er
    /// herrenlos (Wegwerfen).
    PutDownItem { give_up: bool },
    /// Lagert den getragenen Gegenstand zwischen Hand und Tasche um.
    StowItem,
    /// Legt den getragenen Gegenstand in einen Behälter; in einem
    /// öffentlichen wird er herrenlos.
    PutItemInto,
    /// Verbraucht den getragenen Gegenstand. Gewinne und Rest (`remains`)
    /// kommen aus dem Warentyp; der Rest bleibt am selben Platz.
    ConsumeItem,
    /// Setzt beim Akteur den Status-Effekt `status` mit `intensity` (0–1,
    /// Issue #57). Läuft er schon, gilt die höhere Intensität. Gilt bei
    /// mehreren Akteuren nur für den ersten.
    SetStatus { status: String, intensity: f32 },
    /// Gibt eigenes getragenes Leergut am Behälter des Objekts zurück, soweit
    /// es hineinpasst. Es gehört danach dem Betrieb; der zahlt das Pfand an die
    /// Haushaltskasse des Akteurs (Issue #79). `TransferMoney` kennt nur feste
    /// Beträge.
    ReturnDeposit,
    /// Nimmt herrenloses Leergut aus `from`, solange der Akteur es tragen kann.
    /// Es gehört danach seinem Haushalt (Issue #79).
    CollectDeposit { from: CollectScope },
    /// Der Akteur bewirbt sich um die offene Stelle des Betriebs, dem das Objekt gehört, und
    /// bekommt sie, wenn nichts dagegen spricht (Issue #168). Nur für den Spieler.
    ApplyForJob,
    /// Der Akteur kündigt seine Stelle in diesem Betrieb (Issue #168).
    QuitJob,
    /// Ein Schritt eines Gelegenheitsjobs (Issue #170, Notiz 0064). Er geht nur, wenn der
    /// Akteur gerade das Recht dazu hat; das hat höchstens der Spieler.
    Gig(GigStep),
    /// Ein Schritt nach der Räumung (Issue #171, Notiz 0070). Er geht nur, wenn der Akteur
    /// gerade das Recht dazu hat; das hat höchstens der Spieler.
    Lodging(LodgingStep),
    /// Ein Schritt beim Makler (M5, Notiz 0093). Nur für den Spieler.
    Estate(EstateStep),
}

/// Schritte beim Makler. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EstateStep {
    /// Das angebotene Haus kaufen: Anzahlung und Nebenkosten, dann gehört es ihm.
    BuyHouse,
}

/// Schritte nach einer Räumung. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LodgingStep {
    /// Die leere Wohnung per Aushang mieten: Kaution und erste Wochenmiete, dann einziehen.
    Rent,
    /// Die eingelagerten Sachen abholen, soweit er sie tragen kann. Beim ersten Mal kostet
    /// es die Gebühr.
    FetchBelongings,
}

/// Schritte der Gelegenheitsjobs. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GigStep {
    /// Den Kistenjob am Schwarzen Brett annehmen.
    TakeCrates,
    /// Die kleine Reparatur am Schwarzen Brett annehmen.
    TakeRepair,
    /// Den angenommenen Job zurückgeben.
    GiveBack,
    /// Eine Kiste von der Palette in beide Hände nehmen.
    PickUp,
    /// Die Kiste im Objekt abstellen. Mit der letzten gibt es den Lohn.
    Drop,
    /// Das Objekt des angenommenen Jobs reparieren. Der Eigentümer zahlt den Lohn; Zustand
    /// und Flag setzen `SetCondition` und `SetFlag` daneben.
    Repair,
    /// Eine Schicht als Vertretung am Schwarzen Brett annehmen (Notiz 0094). Den Lohn zahlt der
    /// Betrieb am Ende der Schicht.
    TakeShift,
}

/// Wo [`Effect::CollectDeposit`] sucht. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollectScope {
    /// Im Behälter des Objekts.
    Container,
    /// Im ganzen Raum des Objekts: lose Gegenstände und der Inhalt aller
    /// öffentlichen Behälter. Findet sich nichts, geht die Suche leer aus.
    Place,
}

/// Partei eines Geldtransfers im Interaktionsvertrag, relativ zu Akteur und
/// Objekt. Varianten nur anhängen, nie umbenennen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoneyParty {
    /// Haushaltskasse des Akteurs.
    ActorHousehold,
    /// Konto des Betriebs, in dessen Ladeneinheit das Objekt steht.
    ObjectBusiness,
    /// Protokollierter Strom von oder zur Außenwelt.
    OutsideWorld(FlowCategory),
}
