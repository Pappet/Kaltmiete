use super::*;
use city_core::hash::splitmix64;
use city_core::{Money, RepairBy, Vec3};
use serde_json::json;

fn header() -> ReplayHeader {
    ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: json!({"name": "Test", "seed": u64::MAX}),
        content_checksum: 0xABCD,
        load_agents: 0,
        nav: "grid".into(),
        start_tick: 7,
        save: None,
    }
}

const HEADER: &str = r#"{"format":1,"scenario":{"name":"Test","seed":18446744073709551615},"content_checksum":"000000000000abcd","load_agents":0,"nav":"grid","start_tick":7}"#;

fn read(text: &str) -> Result<Vec<ReplayLine>, ReplayError> {
    ReplayReader::new(text.as_bytes())?.0.collect()
}

/// Zeilennummer und Grund des Fehlers beim Lesen.
fn line_error(result: Result<Vec<ReplayLine>, ReplayError>) -> (u64, ReplayLineError) {
    match result {
        Err(ReplayError::Line { line, source }) => (line, source),
        other => panic!("Zeilenfehler erwartet, nicht {other:?}"),
    }
}

/// Fehler einer einzelnen Zeile nach dem Kopf und einer gültigen Zeile.
fn entry_error(line: &str) -> ReplayLineError {
    let text = format!("{HEADER}\n{{\"tick\":5,\"scale\":\"X1\"}}\n{line}\n");
    let (number, error) = line_error(read(&text));
    assert_eq!(number, 3, "{line}");
    error
}

fn pose(position: Vec3, yaw: f32, pitch: f32) -> Intent {
    Intent::PlayerPose {
        position,
        yaw,
        pitch,
    }
}

fn goal(until: Option<u64>) -> LapseGoal {
    LapseGoal {
        until: until.map(SimTime),
    }
}

/// Hält das Format fest: Vorhandene Protokolle müssen lesbar bleiben.
#[test]
fn format_ist_festgeschrieben() {
    let intents = [
        (
            180_000,
            Intent::SetFocus {
                position: Vec3::new(10.0, 0.0, -6.0),
            },
        ),
        (180_000, Intent::SetTimeScale(TimeScale::X1)),
        (180_001, pose(Vec3::new(10.0, 1.65, -6.0), 90.0, -2.5)),
        (
            180_002,
            Intent::ChooseInteraction {
                object: ObjectId(17),
                interaction: "sit".into(),
            },
        ),
        (180_900, Intent::AbortInteraction),
        (180_905, Intent::AutomateInteraction),
        (
            180_950,
            Intent::CompleteInteraction {
                quality: 0.85,
                elapsed: 1_200,
            },
        ),
        (180_960, Intent::MarkMessagesRead { up_to: 5 }),
        (
            180_970,
            Intent::ReportDefect {
                object: ObjectId(17),
            },
        ),
        (180_975, Intent::SetLapse(Some(goal(Some(230_400))))),
        (180_976, Intent::SetLapse(Some(goal(None)))),
        (180_977, Intent::SetLapse(None)),
        (180_980, Intent::SetAutopilot(true)),
        (180_990, Intent::SetAutopilot(false)),
        (
            180_991,
            Intent::SwitchLamp {
                place: "a_flat_2_room".into(),
                on: false,
            },
        ),
        (
            180_992,
            Intent::SetDoor {
                from: "a_flat_2_room".into(),
                to: "a_stairs_0".into(),
                open: true,
            },
        ),
        (
            180_993,
            Intent::PayArrears {
                amount: Money(37_896),
            },
        ),
        (
            180_994,
            Intent::UseItem {
                item: ItemId(12),
                action: ItemAction::PutDown {
                    position: Vec3::new(1.5, 0.0, -2.25),
                    yaw: 90.0,
                },
            },
        ),
        (
            180_995,
            Intent::AdvertiseFlat {
                unit: "mini/c_flat_3".into(),
                on: true,
            },
        ),
        (
            180_996,
            Intent::AnswerApplicant {
                applicant: 2,
                accept: true,
            },
        ),
        (
            180_997,
            Intent::DecideRepair {
                object: ObjectId(17),
                by: RepairBy::Craftsman,
            },
        ),
        (180_998, Intent::PayBill { bill: 4 }),
    ]
    .map(|(tick, intent)| (SimTime(tick), intent));
    let mut writer = ReplayWriter::new(Vec::new(), &header()).unwrap();
    for (tick, intent) in &intents {
        writer.intent(*tick, intent).unwrap();
    }
    writer
        .hash(SimTime(181_200), 0xBDEF_DFDB_5BDF_255D)
        .unwrap();
    let text = String::from_utf8(writer.finish().unwrap()).unwrap();
    assert_eq!(
        text,
        format!(
            r#"{HEADER}
{{"tick":180000,"focus":[10000,0,-6000]}}
{{"tick":180000,"scale":"X1"}}
{{"tick":180001,"pose":[10000,1650,-6000,9000,-250]}}
{{"tick":180002,"choose":{{"object":17,"interaction":"sit"}}}}
{{"tick":180900,"abort":true}}
{{"tick":180905,"automate":true}}
{{"tick":180950,"complete":{{"quality":850,"elapsed":1200}}}}
{{"tick":180960,"read":5}}
{{"tick":180970,"report":17}}
{{"tick":180975,"lapse":{{"until":230400}}}}
{{"tick":180976,"lapse":{{}}}}
{{"tick":180977,"lapse":{{"off":true}}}}
{{"tick":180980,"autopilot":true}}
{{"tick":180990,"autopilot":false}}
{{"tick":180991,"lamp":{{"place":"a_flat_2_room","on":false}}}}
{{"tick":180992,"door":{{"from":"a_flat_2_room","to":"a_stairs_0","open":true}}}}
{{"tick":180993,"pay_arrears":37896}}
{{"tick":180994,"item":{{"id":12,"do":{{"put_down":[1500,0,-2250,9000]}}}}}}
{{"tick":180995,"flat":{{"unit":"mini/c_flat_3","on":true}}}}
{{"tick":180996,"applicant":{{"number":2,"accept":true}}}}
{{"tick":180997,"repair":{{"object":17,"by":"craftsman"}}}}
{{"tick":180998,"pay_bill":4}}
{{"tick":181200,"hash":"bdefdfdb5bdf255d"}}
"#
        )
    );

    let (reader, read_header) = ReplayReader::new(text.as_bytes()).unwrap();
    assert_eq!(read_header, header());
    let mut want: Vec<_> = intents
        .into_iter()
        .map(|(tick, intent)| ReplayLine {
            tick,
            entry: ReplayEntry::Intent(intent),
        })
        .collect();
    want.push(ReplayLine {
        tick: SimTime(181_200),
        entry: ReplayEntry::Hash(0xBDEF_DFDB_5BDF_255D),
    });
    assert_eq!(reader.collect::<Result<Vec<_>, _>>().unwrap(), want);
}

/// Gleiche Bits, nicht nur gleiche Werte: Der Zustands-Hash unterscheidet
/// −0,0 von 0,0.
fn bits(intent: &Intent) -> [u32; 5] {
    let Intent::PlayerPose {
        position: p,
        yaw,
        pitch,
    } = *intent
    else {
        panic!("Pose erwartet, nicht {intent:?}");
    };
    [p.x, p.y, p.z, yaw, pitch].map(f32::to_bits)
}

#[test]
fn posen_rundlauf() {
    // Gleichverteilt in [−span, span).
    let mut state = 35;
    let mut random = |span: f32| {
        state = splitmix64(state);
        ((state >> 40) as f32 / (1 << 24) as f32 * 2.0 - 1.0) * span
    };
    let mut raw = Vec::new();
    for yaw in [
        179.996,
        180.0,
        -180.0,
        270.0,
        359.996,
        360.0,
        -0.001,
        f32::MAX,
    ] {
        for pitch in [-0.001, 0.0, 89.0, -90.0] {
            raw.push(pose(Vec3::new(-0.000_4, 8191.999, -8191.999), yaw, pitch));
        }
    }
    while raw.len() < 10_000 {
        let position = Vec3::new(random(8_191.0), random(50.0), random(100.0));
        raw.push(pose(position, random(400.0), random(95.0)));
    }

    // Einmal roh, einmal gerundet geschrieben: gleiche Datei.
    let quantized: Vec<_> = raw.iter().map(|i| i.clone().quantized().unwrap()).collect();
    let write = |intents: &[Intent]| {
        let mut writer = ReplayWriter::new(Vec::new(), &header()).unwrap();
        for (tick, intent) in intents.iter().enumerate() {
            writer.intent(SimTime(tick as u64), intent).unwrap();
        }
        writer.finish().unwrap()
    };
    let file = write(&raw);
    assert_eq!(file, write(&quantized));

    let lines = read(std::str::from_utf8(&file).unwrap()).unwrap();
    assert_eq!(lines.len(), raw.len());
    for ((line, want), raw) in lines.iter().zip(&quantized).zip(&raw) {
        let ReplayEntry::Intent(back) = &line.entry else {
            panic!("Intent erwartet, nicht {line:?}");
        };
        assert_eq!(bits(back), bits(want), "{raw:?}");
        let twice = want.clone().quantized().unwrap();
        assert_eq!(bits(&twice), bits(want), "{raw:?}");
    }
}

#[test]
fn genau_ein_eintrag_je_zeile() {
    assert_eq!(entry_error(r#"{"tick":5}"#), ReplayLineError::EntryCount(0));
    assert_eq!(
        entry_error(r#"{"tick":5,"focus":[0,0,0],"hash":"0000000000000000"}"#),
        ReplayLineError::EntryCount(2)
    );
    assert_eq!(
        entry_error(r#"{"tick":5,"focus":[0,0,0],"scale":"X1","pose":[0,0,0,0,0]}"#),
        ReplayLineError::EntryCount(3)
    );
}

#[test]
fn unlesbare_eintraege() {
    for (line, reason) in [
        (r#"{"tick":5,"fokus":[0,0,0]}"#, "unknown field `fokus`"),
        (r#"{"tick":5,"focus":null,"scale":"X1"}"#, "null"),
        (r#"{"focus":[0,0,0]}"#, "missing field `tick`"),
        (r#"{"tick":5,"tick":6,"scale":"X1"}"#, "duplicate field"),
        (r#"{"tick":-1,"scale":"X1"}"#, "-1"),
        (r#"{"tick":5,"scale":"X7"}"#, "unknown variant `X7`"),
        (r#"{"tick":5,"focus":[0,0]}"#, "invalid length 2"),
        (r#"{"tick":5,"focus":[0.5,0,0]}"#, "floating point"),
        (r#"{"tick":5,"focus":[3000000000,0,0]}"#, "3000000000"),
        (r#"{"tick":5,"pose":[0,0,0,0]}"#, "invalid length 4"),
        (
            r#"{"tick":5,"choose":{"object":1,"interaction":"sit","slot":0}}"#,
            "unknown field `slot`",
        ),
        (r#"{"tick":5,"abort":false}"#, "immer `true`"),
        (r#"{"tick":5,"automate":false}"#, "immer `true`"),
        (
            r#"{"tick":5,"complete":{"quality":1001,"elapsed":1}}"#,
            "über 1000 Promille",
        ),
        (r#"{"tick":5,"read":null}"#, "null"),
        (r#"{"tick":5,"read":-1}"#, "-1"),
        (r#"{"tick":5,"lapse":null}"#, "null"),
        (r#"{"tick":5,"lapse":{"until":null}}"#, "null"),
        (r#"{"tick":5,"lapse":{"off":false}}"#, "immer `true`"),
        (r#"{"tick":5,"lapse":{"until":9,"off":true}}"#, "allein"),
        (r#"{"tick":5,"lapse":{"bis":9}}"#, "unknown field `bis`"),
        (r#"{"tick":5,"hash":"abcd"}"#, "16 Hex-Ziffern"),
        (r#"{"tick":5,"hash":"+bcdef0123456789"}"#, "16 Hex-Ziffern"),
        (r#"{"tick":5,"scale":"X1"} x"#, "trailing characters"),
        (r#"{"tick":5,"sca"#, "EOF"),
        ("", "EOF"),
    ] {
        match entry_error(line) {
            ReplayLineError::Syntax(text) => assert!(text.contains(reason), "{line}: {text}"),
            other => panic!("{line}: {other:?}"),
        }
    }
}

#[test]
fn werte_ausserhalb_des_bereichs() {
    assert_eq!(
        entry_error(r#"{"tick":5,"focus":[0,8192000,0]}"#),
        ReplayLineError::Value(IntentValueError::OutOfRange)
    );
    for pose in ["18000,0", "-18001,0", "0,8901", "0,-8901"] {
        assert_eq!(
            entry_error(&format!(r#"{{"tick":5,"pose":[0,0,0,{pose}]}}"#)),
            ReplayLineError::AngleOutOfRange,
            "{pose}"
        );
    }
    let edge = format!("{HEADER}\n{{\"tick\":5,\"pose\":[0,-8191999,0,-18000,8900]}}\n");
    assert_eq!(read(&edge).unwrap().len(), 1);
}

#[test]
fn ticks_steigen_nie_ab() {
    let descends = ReplayLineError::TickDescends {
        previous: 5,
        tick: 4,
    };
    assert_eq!(entry_error(r#"{"tick":4,"scale":"X1"}"#), descends);

    // Auch der Schreiber nimmt es nicht an, bleibt danach aber brauchbar.
    let mut writer = ReplayWriter::new(Vec::new(), &header()).unwrap();
    writer.hash(SimTime(5), 1).unwrap();
    let error = writer.hash(SimTime(4), 2).unwrap_err();
    let ReplayError::Line { line: 3, source } = error else {
        panic!("Zeile 3 erwartet, nicht {error:?}");
    };
    assert_eq!(source, descends);
    writer.hash(SimTime(5), 3).unwrap();
    let file = writer.finish().unwrap();
    let hashes: Vec<_> = read(std::str::from_utf8(&file).unwrap())
        .unwrap()
        .into_iter()
        .map(|line| line.entry)
        .collect();
    assert_eq!(hashes, [ReplayEntry::Hash(1), ReplayEntry::Hash(3)]);
}

#[test]
fn unbrauchbarer_intent_wird_nicht_geschrieben() {
    let mut writer = ReplayWriter::new(Vec::new(), &header()).unwrap();
    let error = writer
        .intent(SimTime(0), &pose(Vec3::ZERO, f32::NAN, 0.0))
        .unwrap_err();
    let ReplayError::Line { line: 2, source } = error else {
        panic!("Zeile 2 erwartet, nicht {error:?}");
    };
    assert_eq!(source, ReplayLineError::Value(IntentValueError::NotFinite));
    assert_eq!(writer.finish().unwrap(), format!("{HEADER}\n").as_bytes());
}

/// Merkt sich jeden Aufruf am Ausgabestrom.
#[derive(Debug, Default)]
struct Calls {
    writes: Vec<String>,
    flushes: usize,
}

impl Write for Calls {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writes
            .push(String::from_utf8(bytes.to_vec()).expect("UTF-8"));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

/// Ein Puffer dazwischen reicht ganze Zeilen nur weiter, wenn er sie auch
/// ganz bekommt.
#[test]
fn ganze_zeilen_und_leeren_auf_wunsch() {
    let mut writer = ReplayWriter::new(Calls::default(), &header()).unwrap();
    writer
        .intent(SimTime(5), &Intent::SetTimeScale(TimeScale::X1))
        .unwrap();
    writer.hash(SimTime(6), 0xAB).unwrap();
    assert_eq!(writer.out.flushes, 0);
    writer.flush().unwrap();
    assert_eq!(writer.out.flushes, 1);
    writer.hash(SimTime(7), 0xCD).unwrap();
    let calls = writer.finish().unwrap();
    assert_eq!(calls.flushes, 2);
    assert_eq!(
        calls.writes,
        [
            HEADER,
            r#"{"tick":5,"scale":"X1"}"#,
            r#"{"tick":6,"hash":"00000000000000ab"}"#,
            r#"{"tick":7,"hash":"00000000000000cd"}"#,
        ]
        .map(|line| format!("{line}\n"))
    );
}

/// Ein abgebrochenes Protokoll endet nie still: Jeder Schnitt mitten in einer
/// Zeile ist ein Fehler dieser Zeile.
#[test]
fn abgeschnittene_letzte_zeile() {
    let lines = [HEADER, r#"{"tick":5,"scale":"X1"}"#];
    let text = format!("{}\n{}\n", lines[0], lines[1]);
    let whole_lines = [0, lines[0].len() + 1, text.len()];
    for end in (0..text.len()).filter(|end| !whole_lines.contains(end)) {
        let line = if end <= lines[0].len() { 1 } else { 2 };
        assert_eq!(
            line_error(read(&text[..end])),
            (line, ReplayLineError::Truncated),
            "nach {end} Bytes"
        );
    }
    assert_eq!(read(&text).unwrap().len(), 1);
}

#[test]
fn nach_einem_fehler_ist_schluss() {
    let text = format!("{HEADER}\n{{}}\n{{\"tick\":5,\"scale\":\"X1\"}}\n");
    let (mut reader, _) = ReplayReader::new(text.as_bytes()).unwrap();
    assert!(reader.next().unwrap().is_err());
    assert!(reader.next().is_none());
}

#[test]
fn kopf_wird_geprueft() {
    assert_eq!(line_error(read("")), (1, ReplayLineError::MissingHeader));
    // Ein neueres Format meldet seine Version, nicht seine fremden Felder.
    assert_eq!(
        line_error(read("{\"format\":2,\"neu\":true}\n")),
        (1, ReplayLineError::UnknownFormat(2))
    );
    // Der Schreiber legt keinen Kopf an, den der Leser ablehnt.
    let newer = ReplayHeader {
        format: 2,
        ..header()
    };
    let mut file = Vec::new();
    let error = ReplayWriter::new(&mut file, &newer).unwrap_err();
    assert!(matches!(
        error,
        ReplayError::Line {
            line: 1,
            source: ReplayLineError::UnknownFormat(2)
        }
    ));
    assert!(file.is_empty());
    for (from, to, reason) in [
        ("\"nav\":\"grid\",", "", "missing field `nav`"),
        ("\"nav\"", "\"neu\":1,\"nav\"", "unknown field `neu`"),
        ("000000000000abcd", "abcd", "16 Hex-Ziffern"),
    ] {
        match line_error(read(&format!("{}\n", HEADER.replace(from, to)))) {
            (1, ReplayLineError::Syntax(text)) => assert!(text.contains(reason), "{text}"),
            other => panic!("{to}: {other:?}"),
        }
    }
}

/// Intents im Szenario des Kopfs liefen doppelt; leer dürfen sie sein.
#[test]
fn kopf_ohne_szenario_intents() {
    let with = |intents: serde_json::Value| ReplayHeader {
        scenario: json!({"intents": intents}),
        ..header()
    };
    let (_, back) = ReplayReader::new(
        ReplayWriter::new(Vec::new(), &with(json!([])))
            .unwrap()
            .finish()
            .unwrap()
            .as_slice(),
    )
    .unwrap();
    assert_eq!(back, with(json!([])));

    let filled = with(json!([{"TimeScale": {"at": "1 08:00", "scale": "X1"}}]));
    let error = ReplayWriter::new(Vec::new(), &filled).unwrap_err();
    assert!(matches!(
        error,
        ReplayError::Line {
            line: 1,
            source: ReplayLineError::ScenarioIntents
        }
    ));
    let text = format!("{}\n", serde_json::to_string(&filled).unwrap());
    assert_eq!(
        line_error(read(&text)),
        (1, ReplayLineError::ScenarioIntents)
    );
}

#[test]
fn meldung_nennt_die_echte_zeile() {
    let text = format!("{HEADER}\n{{\"tick\":5,\"scale\":\"X7\"}}\n");
    let message = read(&text).unwrap_err().to_string();
    assert!(message.starts_with("Protokoll, Zeile 2: "), "{message}");
    assert!(!message.contains("line 1"), "{message}");
}

fn using(action: ItemAction) -> Intent {
    let item = ItemId(12);
    Intent::UseItem { item, action }
}

/// Zählt die Arten von Intents auf, je mit Beispielen. Eine neue Variante ohne Eintrag
/// bricht den Bau: Das `match` ist erschöpfend.
macro_rules! every_intent {
    ($($kind:pat => [$($sample:expr),+ $(,)?],)+) => {
        fn every_intent() -> Vec<Intent> {
            // Nur für den Compiler.
            fn _listed(intent: &Intent) {
                match intent {
                    $($kind => {})+
                }
            }
            let mut all = Vec::new();
            $(
                let samples = [$($sample),+];
                assert!(samples.iter().all(|s| matches!(s, $kind)), "{}", stringify!($kind));
                all.extend(samples);
            )+
            all
        }
    };
}

every_intent! {
    Intent::PlayerPose { .. } => [pose(Vec3::new(1.5, 1.65, -3.25), 12.34, -56.78)],
    Intent::SetFocus { .. } => [Intent::SetFocus { position: Vec3::new(-1.0, 0.0, 2.001) }],
    Intent::ChooseInteraction { .. } => [Intent::ChooseInteraction {
        object: ObjectId(u32::MAX),
        interaction: "bed.sleep".into(),
    }],
    Intent::SetTimeScale(_) => [
        Intent::SetTimeScale(TimeScale::X1),
        Intent::SetTimeScale(TimeScale::X5),
        Intent::SetTimeScale(TimeScale::X20),
        Intent::SetTimeScale(TimeScale::X120),
        Intent::SetTimeScale(TimeScale::Headless),
    ],
    Intent::AbortInteraction => [Intent::AbortInteraction],
    Intent::CompleteInteraction { .. } => [
        Intent::CompleteInteraction { quality: 0.0, elapsed: 0 },
        Intent::CompleteInteraction { quality: 0.333, elapsed: u64::MAX },
    ],
    Intent::MarkMessagesRead { .. } => [Intent::MarkMessagesRead { up_to: u64::MAX }],
    Intent::ReportDefect { .. } => [Intent::ReportDefect { object: ObjectId(1) }],
    Intent::SetAutopilot(_) => [Intent::SetAutopilot(true), Intent::SetAutopilot(false)],
    Intent::SetLapse(_) => [
        Intent::SetLapse(None),
        Intent::SetLapse(Some(goal(None))),
        Intent::SetLapse(Some(goal(Some(u64::MAX)))),
    ],
    Intent::AutomateInteraction => [Intent::AutomateInteraction],
    Intent::SwitchLamp { .. } => [
        Intent::SwitchLamp { place: "a".into(), on: true },
        Intent::SwitchLamp { place: "a".into(), on: false },
    ],
    Intent::SetDoor { .. } => [
        Intent::SetDoor { from: "a".into(), to: "b".into(), open: true },
        Intent::SetDoor { from: "b".into(), to: "a".into(), open: false },
    ],
    Intent::PayArrears { .. } => [
        Intent::PayArrears { amount: Money(1) },
        Intent::PayArrears { amount: Money(i64::MAX) },
    ],
    Intent::PayBill { .. } => [Intent::PayBill { bill: 0 }, Intent::PayBill { bill: u32::MAX }],
    Intent::DecideRepair { .. } => [
        Intent::DecideRepair { object: ObjectId(1), by: RepairBy::Craftsman },
        Intent::DecideRepair { object: ObjectId(1), by: RepairBy::Myself },
    ],
    Intent::UseItem { .. } => [
        using(ItemAction::PickUp),
        using(ItemAction::PutDown { position: Vec3::new(1.0, 2.0, -3.0), yaw: -90.0 }),
        using(ItemAction::Discard { position: Vec3::new(1.0, 2.0, -3.0), yaw: -90.0 }),
        using(ItemAction::Stow),
        using(ItemAction::PutInto { container: ObjectId(3) }),
        using(ItemAction::Consume),
    ],
    Intent::AdvertiseFlat { .. } => [
        Intent::AdvertiseFlat { unit: "a/b".into(), on: true },
        Intent::AdvertiseFlat { unit: "a/b".into(), on: false },
    ],
    Intent::AnswerApplicant { .. } => [
        Intent::AnswerApplicant { applicant: 1, accept: true },
        Intent::AnswerApplicant { applicant: u32::MAX, accept: false },
    ],
}

/// Jeder Intent übersteht Schreiben und Lesen, einzeln in einer Zeile.
#[test]
fn jeder_intent_hin_und_zurueck() {
    let mut written = std::collections::BTreeSet::new();
    for intent in every_intent() {
        let mut writer = ReplayWriter::new(Vec::new(), &header()).unwrap();
        writer.intent(SimTime(9), &intent).unwrap();
        let text = String::from_utf8(writer.finish().unwrap()).unwrap();
        let want = ReplayLine {
            tick: SimTime(9),
            entry: ReplayEntry::Intent(intent),
        };
        assert_eq!(read(&text).unwrap(), [want], "{text}");
        assert!(
            written.insert(text.clone()),
            "zweimal dieselbe Zeile: {text}"
        );
    }
}

/// Der Verweis auf den Spielstand steht nur im Kopf, wenn es einen gibt.
#[test]
fn kopf_nennt_den_spielstand() {
    let with = ReplayHeader {
        save: Some(SaveRef {
            checksum: 0xAB,
            state_hash: 0xCD,
        }),
        ..header()
    };
    let text = String::from_utf8(
        ReplayWriter::new(Vec::new(), &with)
            .unwrap()
            .finish()
            .unwrap(),
    )
    .unwrap();
    let save = r#""save":{"checksum":"00000000000000ab","state_hash":"00000000000000cd"}"#;
    let line = HEADER.replace(r#""start_tick":7}"#, &format!(r#""start_tick":7,{save}}}"#));
    assert_eq!(text, format!("{line}\n"));
    let (_, back) = ReplayReader::new(text.as_bytes()).unwrap();
    assert_eq!(back, with);

    for (to, reason) in [
        (r#""save":null"#, "null"),
        (r#""save":{"checksum":"00000000000000ab"}"#, "state_hash"),
        (r#""save":{"datei":"x.kalt"}"#, "unknown field `datei`"),
    ] {
        match line_error(read(&text.replace(save, to))) {
            (1, ReplayLineError::Syntax(text)) => assert!(text.contains(reason), "{text}"),
            other => panic!("{to}: {other:?}"),
        }
    }
}
