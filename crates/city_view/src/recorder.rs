//! `--record DATEI`: schreibt die Fahrt als Intent-Protokoll auf (Format in
//! `city_save::replay`). `city_headless --replay` rechnet sie nach und
//! vergleicht die Zustands-Hashes (Issue #122).
//!
//! Die Aufnahme liest nur das volle Protokoll des Takts ([`Clockwork::log`]) und
//! gibt es in jedem Frame weiter, in derselben Reihenfolge. In die Datei kommt
//! es in Abschnitten, die mit einem Hash enden ([`Sections`]): Stürzt das Programm
//! ab oder ist der Datenträger voll, fehlen höchstens 10 Spielminuten (40 s bei
//! 1×, mit `--x1 20` 60 s), und der Rest lässt sich nachspielen.
//!
//! Am Ende steht immer ein Hash, sonst prüfte das Replay die letzten Ticks
//! nicht. Dafür rechnet die Aufnahme beim Beenden manchmal einen Tick mehr
//! ([`Recorder::close`]); sonst ändert sie an der Simulation nichts.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use bevy::app::OnAppExitSystems;
use bevy::ecs::system::NonSendMarker;
use bevy::prelude::*;
use city_content::ScenarioDef;
use city_core::SimTime;
use city_save::replay::{REPLAY_FORMAT, ReplayError, ReplayHeader, ReplayWriter};
use city_sim::SimWorld;

use crate::bridge::{BridgeSet, Clockwork, Sim};
use crate::intent_log::LogEntry;

/// Ziel der Aufnahme; im Spiel eine Datei.
pub trait Target: Write + Send + Sync {
    /// Behält nur die ersten `len` Bytes.
    fn shorten(&mut self, len: u64) -> io::Result<()>;
}

impl Target for File {
    fn shorten(&mut self, len: u64) -> io::Result<()> {
        self.set_len(len)
    }
}

/// Sammelt einen Abschnitt und schreibt ihn mit `flush` als Ganzes; bei 1× sind
/// das rund 63 KiB von Hash zu Hash. Passt er nicht mehr hinein, kommt sein
/// Anfang wieder weg, denn eine halbe Zeile machte die ganze Datei unlesbar. Ein
/// `BufWriter` taugt dafür nicht: Er schreibt seinen Rest auch beim Aufräumen.
struct Sections {
    out: Box<dyn Target>,
    section: Vec<u8>,
    /// Bytes der fertigen Abschnitte.
    done: u64,
}

impl Write for Sections {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.section.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        let section = std::mem::take(&mut self.section);
        let written = self.out.write_all(&section).and_then(|()| self.out.flush());
        let Err(e) = written else {
            self.done += section.len() as u64;
            return Ok(());
        };
        Err(match self.out.shorten(self.done) {
            Ok(()) => e,
            Err(e2) => io::Error::new(
                e.kind(),
                format!("{e}; die Datei endet mitten in einer Zeile, Kürzen ging nicht: {e2}"),
            ),
        })
    }
}

/// Laufende Aufnahme.
#[derive(Resource)]
pub struct Recorder {
    /// `None` nach dem Ende oder einem Schreibfehler.
    out: Option<ReplayWriter<Sections>>,
    /// Tick der letzten Zeile, und ob sie ein Hash ist.
    last: Option<(SimTime, bool)>,
    /// Tick des letzten Hashes in der Datei.
    saved: SimTime,
    failed: bool,
    start: SimTime,
    path: PathBuf,
    /// Befehl zum Nachspielen, für die Meldung am Ende.
    command: String,
}

/// Befehl, der `path` nachspielt; `content` ist der Wert von `--content`.
pub fn replay_command(path: &Path, content: Option<&Path>) -> String {
    // Einfache Anführungszeichen: Darin gilt für die Shell jedes Zeichen selbst.
    let quoted = |path: &Path| format!("'{}'", path.display().to_string().replace('\'', r"'\''"));
    let content = content.map_or(String::new(), |dir| format!(" --content {}", quoted(dir)));
    let path = quoted(path);
    format!("cargo run --release -p city_headless -- --replay {path}{content}")
}

/// Legt die Datei an, mit ihrem Ordner. Eine vorhandene bleibt, wie sie ist.
pub fn create(path: &Path) -> Result<File, String> {
    let fail = |e| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    File::create_new(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!(
            "{} gibt es schon und bleibt unverändert; bitte einen anderen Namen",
            path.display()
        ),
        _ => fail(e),
    })
}

/// Kopf für eine Fahrt ab `start` in der Welt, die `load` in `main` baut.
///
/// # Errors
/// Szenario mit Kopien des Viertels: Das Replay kennt Navigation nur für ein
/// einzelnes.
pub fn header(
    scenario: &ScenarioDef,
    content_checksum: u64,
    start: SimTime,
) -> Result<ReplayHeader, String> {
    if scenario.copies > 1 {
        return Err(format!(
            "nur mit einem einzelnen Viertel, das Szenario hat {}",
            scenario.copies
        ));
    }
    // Die Intents des Szenarios wendet die Ansicht nicht an.
    let scenario = ScenarioDef {
        intents: Vec::new(),
        ..scenario.clone()
    };
    Ok(ReplayHeader {
        format: REPLAY_FORMAT,
        scenario: serde_json::to_value(scenario).map_err(|e| e.to_string())?,
        content_checksum,
        load_agents: 0,
        nav: "grid".into(),
        start_tick: start.ticks(),
        save: None,
    })
}

impl Recorder {
    /// Schreibt den Kopf und den Hash des ersten Ticks und schaltet das volle
    /// Protokoll ein. Muss vor dem ersten Intent laufen. `command` steht in der
    /// Meldung am Ende ([`replay_command`]).
    ///
    /// # Errors
    /// Auch ein voller Datenträger: Das soll vor der Fahrt auffallen.
    pub fn begin(
        path: &Path,
        command: String,
        out: Box<dyn Target>,
        header: &ReplayHeader,
        clock: &mut Clockwork,
        sim: &mut SimWorld,
    ) -> Result<Self, ReplayError> {
        debug_assert!(clock.log.entries.is_empty(), "vor dem ersten Intent");
        let out = Sections {
            out,
            section: Vec::new(),
            done: 0,
        };
        clock.log.full = true;
        clock.log_hash(sim);
        let mut recorder = Self {
            out: Some(ReplayWriter::new(out, header)?),
            last: None,
            saved: sim.now(),
            failed: false,
            start: sim.now(),
            path: path.to_owned(),
            command,
        };
        recorder.write_log(clock)?;
        Ok(recorder)
    }

    /// Leert das Protokoll in die Datei. Nach einem Fehler endet die Aufnahme,
    /// und das Protokoll wächst nicht mehr mit.
    fn drain(&mut self, clock: &mut Clockwork) {
        if let Err(e) = self.write_log(clock) {
            error!("Aufnahme in {} abgebrochen: {e}", self.path.display());
            (self.out, self.failed) = (None, true);
            clock.log.full = false;
        }
    }

    fn write_log(&mut self, clock: &mut Clockwork) -> Result<(), ReplayError> {
        let Some(out) = &mut self.out else {
            return Ok(());
        };
        for entry in clock.log.entries.drain(..) {
            let (tick, hash) = match entry {
                LogEntry::Intent(tick, intent) => {
                    out.intent(tick, &intent)?;
                    (tick, false)
                }
                LogEntry::Hash(tick, hash) => {
                    out.hash(tick, hash)?;
                    out.flush()?;
                    self.saved = tick;
                    (tick, true)
                }
            };
            self.last = Some((tick, hash));
        }
        Ok(())
    }

    /// Beendet die Aufnahme mit einem Hash und gibt zurück, ob die Datei
    /// vollständig ist. Ein zweiter Aufruf schreibt nichts mehr.
    ///
    /// Ein Hash gilt vor den Intents seines Ticks. Ging für den aktuellen Tick
    /// schon einer hinaus (Zeitfaktor in der Pause gewählt), rechnet die
    /// Simulation deshalb einen Tick weiter.
    fn close(&mut self, clock: &mut Clockwork, sim: &mut SimWorld) -> bool {
        self.drain(clock);
        if self.out.is_some() && self.last != Some((sim.now(), true)) {
            if self.last == Some((sim.now(), false)) {
                // Nicht über den Takt: Der trüge an einem Vielfachen von
                // `HASH_EVERY` selbst einen Hash ein.
                let next = sim.now() + 1;
                sim.run_until(next, true);
            }
            clock.log_hash(sim);
            self.drain(clock);
        }
        // Der letzte Hash hat den letzten Abschnitt schon hinausgeschrieben.
        self.out = None;
        clock.log.full = false;
        let note = match self.failed {
            true => ", danach abgebrochen (Fehler siehe oben)",
            false => "",
        };
        eprintln!(
            "Fahrt in {}: {} Ticks bis {}{note}\nNachspielen: {}",
            self.path.display(),
            self.saved.ticks() - self.start.ticks(),
            city_scene::clock_text(self.saved),
            self.command
        );
        !self.failed
    }
}

/// Schreibt mit, solange die App läuft. Braucht die Ressource [`Recorder`].
pub struct RecorderPlugin;

impl Plugin for RecorderPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, write.after(BridgeSet::Tick))
            // Nach `app.run()` wäre es zu spät, der Aufruf verbraucht die Welt.
            // Fenster zu und Strg+C kommen beide hier an.
            .add_systems(
                Last,
                finish
                    .in_set(OnAppExitSystems)
                    .run_if(on_message::<AppExit>),
            );
    }
}

fn write(mut recorder: ResMut<Recorder>, mut clock: ResMut<Clockwork>) {
    recorder.drain(&mut clock);
}

/// Rechnet vielleicht einen Tick, deshalb wie der Takt im Hauptthread.
fn finish(
    _main_thread: NonSendMarker,
    mut recorder: ResMut<Recorder>,
    mut clock: ResMut<Clockwork>,
    mut sim: ResMut<Sim>,
    mut exit: MessageWriter<AppExit>,
) {
    if !recorder.close(&mut clock, &mut sim.0) {
        // Ein Fehler geht einem Erfolg vor (`App::should_exit`).
        exit.write(AppExit::error());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;
    use crate::focus::FocusWish;
    use crate::intent_log::{HASH_EVERY, ViewPose};
    use crate::player::{EYE_HEIGHT, START_FOOT};
    use crate::walk_tests::registry;
    use city_content::content_checksum;
    use city_core::TimeScale;
    use city_headless::replay::{ReplayReport, replay};
    use city_save::replay::{ReplayEntry, ReplayLine, ReplayReader};
    use city_sim::scheduler::AgentIndex;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// Speicher statt Datei; nach `limit` Bytes ist er voll.
    #[derive(Clone)]
    struct Memory {
        bytes: Arc<Mutex<Vec<u8>>>,
        limit: usize,
    }

    impl Memory {
        fn new(limit: usize) -> Self {
            Self {
                bytes: Arc::default(),
                limit,
            }
        }

        fn lines(&self) -> Vec<ReplayLine> {
            let bytes = self.bytes.lock().unwrap();
            let (lines, _) = ReplayReader::new(bytes.as_slice()).unwrap();
            lines.collect::<Result<_, _>>().unwrap()
        }
    }

    impl Write for Memory {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            // Wie eine Datei: Was noch passt, wird geschrieben.
            let mut bytes = self.bytes.lock().unwrap();
            let n = data.len().min(self.limit - bytes.len());
            if n == 0 && !data.is_empty() {
                return Err(io::ErrorKind::StorageFull.into());
            }
            bytes.extend_from_slice(&data[..n]);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Target for Memory {
        fn shorten(&mut self, len: u64) -> io::Result<()> {
            self.bytes.lock().unwrap().truncate(len as usize);
            Ok(())
        }
    }

    fn sim_at(start: SimTime) -> SimWorld {
        let registry = registry();
        let mut sim = SimWorld::new(1, &registry);
        sim.populate_district(&registry, "mini").unwrap();
        sim.run_until(start, true);
        sim
    }

    fn begin(
        out: &Memory,
        clock: &mut Clockwork,
        sim: &mut SimWorld,
    ) -> Result<Recorder, ReplayError> {
        let scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        let header = header(&scenario, 0, sim.now()).unwrap();
        let (path, out) = (Path::new("speicher"), Box::new(out.clone()));
        Recorder::begin(path, String::new(), out, &header, clock, sim)
    }

    /// Rechnet genau `n` Ticks bei 1×.
    fn ticks(clock: &mut Clockwork, sim: &mut SimWorld, n: u64, pose: Option<&ViewPose>) {
        let end = sim.now() + n;
        while sim.now() < end {
            clock.frame(sim, Duration::from_millis(10), pose);
        }
    }

    const POSE: ViewPose = ViewPose {
        eye: Vec3::new(5.0, 1.65, 6.5),
        yaw_deg: 0.0,
        pitch_deg: 0.0,
    };

    /// Die Datei endet mit einem Hash am letzten Tick, und kein Tick bekommt
    /// zwei. Steht dort schon ein Intent, kommt genau ein Tick dazu.
    #[test]
    fn letzter_hash() {
        for (what, run, intent, more) in [
            ("ohne Intent am letzten Tick", 7, false, 0),
            ("auf einem Hash", HASH_EVERY, false, 0),
            ("sofort beendet", 0, true, 1),
            ("Zeitfaktor in der Pause", 7, true, 1),
            ("einen Tick vor einem Hash", HASH_EVERY - 1, true, 1),
            ("in der Pause auf einem Hash", HASH_EVERY, true, 1),
        ] {
            let start = SimTime::from_ticks(2 * HASH_EVERY);
            let (mut sim, out) = (sim_at(start), Memory::new(usize::MAX));
            let mut clock = Clockwork::new(TimeScale::X1);
            let mut recorder = begin(&out, &mut clock, &mut sim).unwrap();
            clock.set_scale(&mut sim, TimeScale::X1);
            ticks(&mut clock, &mut sim, run, Some(&POSE));
            if intent && run > 0 {
                clock.paused = true;
                clock.request = Some(TimeScale::X5);
                clock.frame(&mut sim, Duration::from_millis(10), Some(&POSE));
            }
            assert_eq!(sim.now(), start + run, "{what}");
            assert!(recorder.close(&mut clock, &mut sim), "{what}");
            assert_eq!(sim.now(), start + run + more, "{what}");
            let lines = out.lines();
            assert!(recorder.close(&mut clock, &mut sim), "{what}");
            assert_eq!(out.lines(), lines, "{what}: zweimal beendet");

            let end = sim.now();
            let last = lines.last().unwrap();
            assert_eq!(last.tick, end, "{what}");
            assert_eq!(last.entry, ReplayEntry::Hash(sim.state_hash()), "{what}");
            let is_hash = |l: &&ReplayLine| matches!(l.entry, ReplayEntry::Hash(_));
            let hashes: Vec<_> = lines.iter().filter(is_hash).map(|l| l.tick).collect();
            let mut want = vec![start];
            if run == HASH_EVERY {
                want.push(start + HASH_EVERY);
            }
            want.extend((want.last() != Some(&end)).then_some(end));
            assert_eq!(hashes, want, "{what}");
            // Hash vor den Intents seines Ticks; dass Ticks nie absteigen, prüft
            // schon der Leser.
            for pair in lines.windows(2) {
                assert!(!is_hash(&&pair[1]) || pair[0].tick < pair[1].tick, "{what}");
            }
        }
    }

    /// Ein voller Datenträger beendet nur die Aufnahme: Die Fahrt geht weiter,
    /// das Protokoll wächst nicht mehr, und das Programm endet mit einem Fehler.
    /// Die Datei behält ihre fertigen Abschnitte und bleibt lesbar.
    #[test]
    fn schreibfehler_beendet_nur_die_aufnahme() {
        let mut sim = sim_at(SimTime::ZERO);
        let mut clock = Clockwork::new(TimeScale::X1);
        // Der erste volle Abschnitt passt hinein, der zweite nur zum Teil.
        let out = Memory::new(100_000);
        let recorder = begin(&out, &mut clock, &mut sim).unwrap();
        assert!(!recorder.failed);
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, RecorderPlugin))
            .insert_resource(recorder)
            .insert_resource(clock)
            .insert_resource(Sim(sim))
            .add_systems(
                Update,
                (|mut clock: ResMut<Clockwork>, mut sim: ResMut<Sim>| {
                    clock.frame(&mut sim.0, Duration::from_secs(1), Some(&POSE));
                })
                .in_set(BridgeSet::Tick),
            );
        let failed = |app: &App| app.world().resource::<Recorder>().failed;
        let mut frames = 0;
        let per_frame = u64::from(TimeScale::X1.ticks_per_real_second().unwrap());
        // Bis zum zweiten Hash.
        let full = 2 * HASH_EVERY / per_frame;
        while !failed(&app) {
            app.update();
            frames += 1;
            assert!(frames <= full, "der Schreiber wird nie voll");
        }
        assert_eq!(frames, full, "geschrieben wird erst am Hash");
        let lines = out.lines();
        let last = lines.last().unwrap();
        assert_eq!(last.tick, SimTime::from_ticks(HASH_EVERY));
        assert!(matches!(last.entry, ReplayEntry::Hash(_)));
        assert!(lines.len() as u64 > HASH_EVERY, "{} Zeilen", lines.len());
        for _ in 0..10 {
            app.update();
        }
        let now = app.world().resource::<Sim>().0.now();
        assert_eq!(
            now.ticks(),
            (full + 10) * per_frame,
            "die Fahrt geht weiter"
        );
        assert!(app.world().resource::<Clockwork>().log.entries.is_empty());
        app.world_mut().write_message(AppExit::Success);
        app.update();
        assert!(app.should_exit().is_some_and(|exit| exit.is_error()));
        assert_eq!(out.lines(), lines);
    }

    /// Kein Platz schon für Kopf und ersten Hash: Die Fahrt beginnt nicht.
    #[test]
    fn voller_datentraeger_beim_start() {
        let mut sim = sim_at(SimTime::ZERO);
        let mut clock = Clockwork::new(TimeScale::X1);
        let out = Memory::new(100);
        assert!(begin(&out, &mut clock, &mut sim).is_err());
        assert!(out.bytes.lock().unwrap().is_empty());
    }

    #[test]
    fn befehl_zum_nachspielen() {
        let command = |path: &str, content: Option<&str>| {
            let all = replay_command(Path::new(path), content.map(Path::new));
            let start = "cargo run --release -p city_headless -- --replay ";
            all.strip_prefix(start).unwrap().to_owned()
        };
        assert_eq!(command("a.jsonl", None), "'a.jsonl'");
        assert_eq!(
            command("mit leer/Peter's.jsonl", Some("mein inhalt")),
            r"'mit leer/Peter'\''s.jsonl' --content 'mein inhalt'"
        );
    }

    /// Überschreibungen des Szenarios kommen über den Kopf ins Replay.
    #[test]
    fn szenario_im_kopf() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"));
        let args = Args {
            scenario: Some(path.join("../../scenarios/heizung_reparatur.ron")),
            ..Args::default()
        };
        let (_, mut sim, scenario) = crate::load(&args, SimTime::at(0, 3, 0)).unwrap();
        let header = header(&scenario, 0, sim.now()).unwrap();
        let (mut clock, out) = (Clockwork::new(TimeScale::X1), Memory::new(usize::MAX));
        let target = Box::new(out.clone());
        let mut recorder = Recorder::begin(
            Path::new("speicher"),
            String::new(),
            target,
            &header,
            &mut clock,
            &mut sim,
        )
        .unwrap();
        clock.set_scale(&mut sim, TimeScale::X1);
        ticks(&mut clock, &mut sim, 50, Some(&POSE));
        assert!(recorder.close(&mut clock, &mut sim));

        let text = String::from_utf8(out.bytes.lock().unwrap().clone()).unwrap();
        let report = replay(text.as_bytes(), registry(), 0).unwrap();
        assert_eq!((report.hashes, report.divergence), (2, None));
        // Gegenprobe: ohne die kaputte Heizung schon am ersten Hash anders.
        let broken = r#""c_flat_1_radiator""#;
        assert!(text.contains(broken));
        let mut lines = text.lines();
        let mut plain: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        plain["scenario"]["objects"] = serde_json::json!({});
        let rest: Vec<_> = lines.collect();
        let forged = format!("{plain}\n{}\n", rest.join("\n"));
        let report = replay(forged.as_bytes(), registry(), 0).unwrap();
        assert_eq!(
            report.divergence.map(|d| d.tick),
            Some(SimTime::at(0, 3, 0))
        );
    }

    #[test]
    fn kopf_nur_fuer_ein_viertel() {
        let mut scenario = ScenarioDef::ad_hoc("mini", 1, 1);
        scenario.copies = 2;
        assert!(header(&scenario, 0, SimTime::ZERO).is_err());
    }

    #[test]
    fn vorhandene_datei_bleibt() {
        let dir = std::env::temp_dir().join(format!("aufnahme-{}", std::process::id()));
        let path = dir.join("neu/fahrt.jsonl");
        drop(create(&path).unwrap());
        std::fs::write(&path, "alt").unwrap();
        assert!(create(&path).unwrap_err().contains("gibt es schon"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "alt");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Weg der Fahrt: Treppenhaus von Haus A, Straße, Bäckerei. `way` von 0 bis 1.
    fn on_the_way(way: f32) -> Vec3 {
        let stops = [
            START_FOOT,
            Vec3::new(10.0, 0.0, 1.5),
            Vec3::new(8.0, 0.0, 6.5),
            Vec3::new(7.0, 0.0, 16.0),
        ];
        let at = way * (stops.len() - 1) as f32;
        let i = (at as usize).min(stops.len() - 2);
        stops[i].lerp(stops[i + 1], at - i as f32)
    }

    /// Eine Fahrt von zwei Minuten in der Welt des Spiels, mit ungleichen Frames
    /// und 1× → 5× → 1×: Die Datei ergibt in `city_headless` dieselben Hashes,
    /// auch während Bewohner in LOD 0 sind.
    ///
    /// Mit `KALTMIETE_FAHRT=DATEI` bleibt die Datei liegen, für einen Lauf mit
    /// dem getrennt gebauten Programm:
    /// `cargo run --release -p city_headless -- --replay DATEI`.
    #[test]
    fn fahrt_datei_replay() {
        let kept = std::env::var_os("KALTMIETE_FAHRT").map(PathBuf::from);
        let path = kept.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("fahrt-{}.jsonl", std::process::id()))
        });
        let args = Args::default();
        let start = SimTime::at(1, 7, 30);
        let (content, mut sim, scenario) = crate::load(&args, start).unwrap();
        let dir = crate::content_dir(&args);
        let checksum = content_checksum(&dir).unwrap();
        let header = header(&scenario, checksum, sim.now()).unwrap();
        let mut clock = Clockwork::new(TimeScale::X1);
        let out = Box::new(create(&path).unwrap());
        let command = replay_command(&path, None);
        let mut recorder =
            Recorder::begin(&path, command, out, &header, &mut clock, &mut sim).unwrap();

        let pose_at = |way: f32, i: u64| ViewPose {
            eye: on_the_way(way) + Vec3::Y * EYE_HEIGHT,
            yaw_deg: 180.004_9 + i as f32 * 0.37,
            pitch_deg: -12.345_6 * (i as f32 * 0.01).sin(),
        };
        clock.focus = FocusWish::at(pose_at(0.0, 0).eye, &content.layout);
        clock.set_scale(&mut sim, TimeScale::X1);
        let in_lod0 = |sim: &SimWorld| {
            let agents = &sim.world().resource::<AgentIndex>().0;
            agents.keys().filter(|&&id| sim.body(id).is_some()).count()
        };
        let mut at_first_hash = None;
        let frame_ms = [16, 17, 8, 33, 7, 250, 16, 41, 5, 100];
        let mut elapsed = 0;
        for i in 0.. {
            // 60 s bei 1× hin, 15 s bei 5× in der Bäckerei, 45 s bei 1× zurück.
            let (scale, way) = match elapsed {
                0..60_000 => (TimeScale::X1, elapsed as f32 / 60_000.0),
                60_000..75_000 => (TimeScale::X5, 1.0),
                _ => (TimeScale::X1, (120_000 - elapsed) as f32 / 45_000.0),
            };
            let pose = pose_at(way, i);
            clock.request = Some(scale);
            clock.focus = FocusWish::at(pose.eye, &content.layout);
            let ms = frame_ms[i as usize % frame_ms.len()];
            clock.frame(&mut sim, Duration::from_millis(ms), Some(&pose));
            recorder.drain(&mut clock);
            assert!(clock.log.entries.is_empty());
            if sim.now() >= start + HASH_EVERY {
                at_first_hash.get_or_insert_with(|| in_lod0(&sim));
            }
            elapsed += ms;
            if elapsed >= 120_000 {
                break;
            }
        }
        assert!(recorder.close(&mut clock, &mut sim));
        // Sonst prüfte die Fahrt nichts.
        let stats = sim.lod_stats();
        println!("{} Ticks, {stats:?}", sim.now().ticks() - start.ticks());
        println!("LOD 0 am ersten Hash nach dem Start: {at_first_hash:?}");
        assert!(stats.promotions > 0 && stats.demotions > 0);
        assert!(at_first_hash > Some(0));

        let text = std::fs::read_to_string(&path).unwrap();
        let replayed = |text: &str| replay(text.as_bytes(), registry(), checksum).unwrap();
        let end = sim.now();
        // Regelmäßige Hashes unterwegs.
        let regular = (end.ticks() - start.ticks()) / HASH_EVERY;
        assert!(regular >= 3, "{regular}");
        let intents = text.lines().count() as u64 - 1 - (1 + regular + 1);
        let want = ReplayReport {
            intents,
            hashes: 1 + regular + 1,
            last_equal: Some(end),
            ..ReplayReport::default()
        };
        assert_eq!(replayed(&text), want);

        // Gegenproben: Der letzte gleiche und der erste ungleiche Hash.
        let first = start + HASH_EVERY;
        let moved = {
            let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
            let last = lines.iter_mut().rfind(|l| l.contains("\"pose\"")).unwrap();
            let mut line: serde_json::Value = serde_json::from_str(last).unwrap();
            let x = &mut line["pose"][0];
            *x = (x.as_i64().unwrap() + 1).into();
            *last = line.to_string();
            lines.join("\n") + "\n"
        };
        let no_nav = text.replace("\"nav\":\"grid\"", "\"nav\":\"off\"");
        let no_focus: String = (text.lines().filter(|l| !l.contains("\"focus\"")))
            .map(|l| format!("{l}\n"))
            .collect();
        for (what, forged, equal, wrong) in [
            (
                "1 mm in der letzten Pose",
                moved,
                start + regular * HASH_EVERY,
                end,
            ),
            ("ohne Navigation", no_nav, start, first),
            ("ohne Fokus", no_focus, start, first),
        ] {
            assert_ne!(forged, text, "{what}");
            let report = replayed(&forged);
            let tick = report.divergence.map(|d| d.tick);
            assert_eq!(
                (report.last_equal, tick),
                (Some(equal), Some(wrong)),
                "{what}"
            );
        }
        match kept {
            Some(path) => println!("Fahrt liegt in {}", path.display()),
            None => std::fs::remove_file(&path).unwrap(),
        }
    }
}
