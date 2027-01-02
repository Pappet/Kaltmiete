//! Tabelle der Messung als Markdown.

use city_core::TimeScale;
use serde::Serialize;

use super::drawn::GroupLoad;
use super::gpu;
use super::present;
use super::rhythm::{Beat, LONG};
use super::run::ROUNDING;
use super::{
    FULL_SECONDS, Gap, Invalid, MeasureScene, SceneResult, ShownDecor, ShownFigures, ShownModels,
    TARGET_FPS,
};
use crate::bridge::scale_text;

/// Ergebnis oder Grund, warum es fehlt.
pub type Row<'a> = (&'a MeasureScene, Result<SceneResult, Gap>);

/// Was für alle Szenen gilt.
#[derive(Clone, Debug, Serialize)]
pub struct Header {
    /// `JJJJ-MM-TT`.
    pub date: String,
    pub commit: String,
    /// Der Arbeitsbaum weicht vom Commit ab.
    pub dirty: bool,
    pub release: bool,
    pub seconds: u32,
    pub msaa: u32,
    pub shadows: bool,
    /// Nach den Szenen mit festem Licht kommen welche mit Tageslicht.
    pub daylight: bool,
    /// Danach kommen Szenen mit Spiel und Tageslicht.
    pub game: bool,
    /// Mit `--kapseln` gemessen.
    pub capsules: bool,
    /// Schichtmaterial statt einfarbiger Flächen.
    pub layered: bool,
    /// Mit Zeitstempeln der Grafikkarte (`--messen gpu`).
    pub gpu_times: bool,
}

impl Header {
    /// Warum die ganze Messung nicht für das Gate zählt. Hochkant sind Breite und
    /// Höhe vertauscht.
    pub fn void(&self, rows: &[Row]) -> Vec<&'static str> {
        let small = |(s, r): &Row| {
            let r = r.as_ref().ok().filter(|_| s.gate);
            r.is_some_and(|r| {
                let (short, long) = (r.width.min(r.height), r.width.max(r.height));
                long + ROUNDING < 1_920 || short + ROUNDING < 1_080
            })
        };
        let mut why = Vec::new();
        if self.seconds < FULL_SECONDS {
            why.push("Probe");
        }
        if !self.release {
            why.push("kein Release-Build");
        }
        if self.msaa != 4 {
            why.push("ohne MSAA 4");
        }
        if !self.shadows {
            why.push("ohne Schatten");
        }
        if !self.layered {
            why.push("Flächen einfarbig");
        }
        if self.gpu_times {
            why.push("mit GPU-Zeiten, sie kosten selbst Zeit");
        }
        // Kästen und Kapseln sind billiger als Modelle, auch wenn nur eins fehlt.
        let simple = |of: fn(&SceneResult) -> Option<(u32, u32)>| {
            let gate = rows.iter().filter(|(s, _)| s.gate);
            let mut shown = gate.filter_map(|(_, r)| r.as_ref().ok()).map(of);
            shown.any(|m| m.is_none_or(|(loaded, wanted)| loaded < wanted))
        };
        if simple(|r| r.models.map(|m| (m.loaded, m.wanted))) {
            why.push("Möbel als Kästen");
        }
        if simple(|r| r.doors.map(|m| (m.loaded, m.wanted))) {
            why.push("Türen als Quader");
        }
        if simple(|r| r.decor.map(|d| (d.loaded, d.wanted))) {
            why.push("Kulisse unvollständig");
        }
        if simple(|r| r.figures.map(|f| (f.loaded, f.wanted))) {
            why.push("Bewohner als Kapseln");
        }
        if rows.iter().any(small) {
            why.push("kleiner als 1920×1080");
        }
        why
    }
}

impl Invalid {
    pub fn text(self) -> String {
        match self {
            Self::FocusLost => "Fokus verloren".into(),
            Self::Covered => "Fenster verdeckt".into(),
            Self::Resized => "Fenstergröße geändert".into(),
            Self::WrongSize { want: (w, h) } => format!("Fenster nicht {w}×{h} groß"),
            Self::NotFullscreen { screen: (w, h) } => {
                format!("Fenster füllt den Bildschirm ({w}×{h}) nicht")
            }
        }
    }
}

impl Gap {
    pub fn text(self) -> String {
        match self {
            Self::Aborted => "abgebrochen".into(),
            Self::Failed(Some(code)) => format!("Programm endete mit Exit-Code {code}"),
            Self::Failed(None) => "Programm abgestürzt".into(),
            Self::NoResult => "Programm lieferte kein Ergebnis".into(),
            Self::TimedOut => "Programm reagierte nicht mehr".into(),
            Self::NoHook => "übersprungen, Feature `lod0-hook` fehlt".into(),
        }
    }
}

/// Eine Nachkommastelle, abgerundet: 54,96 darf nicht als 55,0 dastehen.
fn floor1(x: f32) -> String {
    format!("{:.1}", (x * 10.0).floor() / 10.0).replace('.', ",")
}

fn ms(x: f32) -> String {
    format!("{x:.1}").replace('.', ",")
}

/// Fremder Text (Grafikkarte, Treiber) in einer Zeile ohne Tabellenzeichen.
fn plain(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").replace('|', "/")
}

/// Verschiedene Werte über alle Ergebnisse, in Reihenfolge.
fn distinct(rows: &[Row], value: impl Fn(&SceneResult) -> String) -> String {
    let mut out: Vec<String> = Vec::new();
    for r in rows.iter().filter_map(|(_, r)| r.as_ref().ok()) {
        let v = value(r);
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out.join(" / ")
}

/// Liegt das Mittel am Bildtakt des Bildschirms, bremst die Bildsperre.
fn capped(r: &SceneResult) -> bool {
    r.refresh_hz
        .is_some_and(|hz| (r.stats.mean_fps - hz).abs() <= 0.01 * hz)
}

fn verdict(scene: &MeasureScene, r: &SceneResult, void: bool) -> &'static str {
    match r {
        _ if !scene.gate => "nur Info",
        _ if void => "zählt nicht",
        r if r.invalid.is_some() => "ungültig",
        r if r.stats.low1_fps >= TARGET_FPS => "ja",
        _ => "nein",
    }
}

fn hints(r: &SceneResult) -> String {
    let mut out: Vec<String> = r.invalid.map(Invalid::text).into_iter().collect();
    if capped(r) {
        out.push("am Bildtakt begrenzt".into());
    }
    if r.unfocused {
        out.push("ohne Fokus gemessen".into());
    }
    if r.refused > 0 {
        out.push(format!("{} Bewohner nicht in LOD 0", r.refused));
    }
    out.join(", ")
}

fn line(scene: &MeasureScene, row: &Result<SceneResult, Gap>, void: bool) -> String {
    let start = format!("| {} | {} |", scene.title, scale_text(scene.scale));
    match row {
        Err(gap) => format!(
            "{start} – | – | – | – | – | – | – | nicht gemessen | {} |",
            gap.text()
        ),
        Ok(r) => format!(
            "{start} {} | {} | {} | {} ms | {} / {} ms | {} | {} | {} | {} |",
            floor1(r.stats.mean_fps),
            floor1(r.stats.low1_fps),
            floor1(r.stats.p99_fps),
            ms(r.stats.worst_ms),
            ms(r.sim_ms_mean),
            ms(r.sim_ms_max),
            ms(r.lod0_mean),
            r.dropped,
            verdict(scene, r, void),
            hints(r)
        ),
    }
}

/// Ergebnis über alle Gate-Szenen in einem Satz.
fn summary(rows: &[Row], void: &[&str]) -> String {
    if !void.is_empty() {
        return format!("zählt nicht für das Gate ({})", void.join(", "));
    }
    let gate = || rows.iter().filter(|(s, _)| s.gate);
    let valid = gate().all(|(_, r)| r.as_ref().is_ok_and(|r| r.invalid.is_none()));
    let missed = |(s, r): &Row| r.as_ref().is_ok_and(|r| verdict(s, r, false) == "nein");
    let met = if gate().any(missed) {
        "nicht erfüllt"
    } else if valid {
        "erfüllt"
    } else {
        "offen, nicht jede Gate-Szene ist gültig gemessen"
    };
    let unfocused = |(_, r): &&Row| r.as_ref().is_ok_and(|r| r.unfocused);
    match gate().filter(unfocused).count() {
        0 => met.into(),
        n => format!("{met} (Gate-Szenen ohne Fokus gemessen: {n})"),
    }
}

fn shown_text(models: Option<ShownModels>, unit: &str, without: &str) -> String {
    let Some(m) = models else {
        return without.into();
    };
    let (loaded, wanted, triangles) = (m.loaded, m.wanted, m.triangles);
    format!("Modelle ({loaded} von {wanted} {unit}, {triangles} Dreiecke)")
}

fn decor_text(decor: Option<ShownDecor>) -> String {
    let Some(d) = decor else {
        return "nur Kästen für das, was im Weg ist".into();
    };
    format!(
        "{} Stücke ({} von {} Props, {} Dreiecke)",
        d.pieces, d.loaded, d.wanted, d.triangles
    )
}

/// Ohne Figuren weiß nur der Aufruf (`capsules`), ob das so gewollt war.
fn figures_text(figures: Option<ShownFigures>, capsules: bool) -> String {
    match figures {
        None if capsules => "Kapseln (`--kapseln`)".into(),
        None => "Kapseln (Modelle fehlen)".into(),
        Some(f) => format!("{} von {} Modellen", f.loaded, f.wanted),
    }
}

/// Eigene Tabelle, denn die Werte sind in jeder Szene andere. Leer, wenn alle Kapseln
/// sind.
fn figures_table(rows: &[Row]) -> String {
    let mut out = String::new();
    for (scene, row) in rows {
        let Some(f) = row.as_ref().ok().and_then(|r| r.figures) else {
            continue;
        };
        let part = |ms: f32| format!("{ms:.2}").replace('.', ",");
        out.push_str(&format!(
            "| {} | {} | {} | {} | {:.0} | {:.0} | {} / {} ms |\n",
            scene.title,
            scale_text(scene.scale),
            ms(f.drawn),
            ms(f.animated),
            f.triangles,
            f.shadow_triangles,
            part(f.pose_ms_mean),
            part(f.pose_ms_p99),
        ));
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\n| Figuren | Tempo | im Bild | animiert | Dreiecke | dazu Schatten | Posen |\n\
         | --- | --- | ---: | ---: | ---: | ---: | ---: |\n{out}\n\
         Figuren, Dreiecke und Posen je Bild, im Mittel. Im Bild: was im Sichtkegel liegt, auch \
         hinter Wänden. Dreiecke: die der Entfernungsstufen, die gezeichnet wurden. Animiert: \
         Figuren, deren Clips ausgewertet wurden; feste Posen zählen nur einmal. Schatten: \
         Dreiecke der groben Formen, je Stufe der Schattenkarte höchstens so viele. Posen: \
         Rechenzeit für Lage und Haltung samt Bevys Animation, Mittel / 99 % aller Bilder. Darin \
         fehlt, was Bevy danach mit den Knochen tut: Lagen weitergeben, Begrenzungen nachführen, \
         Übergabe an die Grafikkarte. Was Figuren insgesamt kosten, zeigt nur der Vergleich mit \
         einer Messung mit `--kapseln`. Wessen Figur fehlt, der ist eine Kapsel und zählt nicht \
         mit.\n"
    )
}

/// Zeit der Grafikkarte je Durchgang. Leer ohne `--messen gpu`.
fn gpu_table(head: &Header, rows: &[Row]) -> String {
    if !head.gpu_times {
        return String::new();
    }
    let two = |x: f32| format!("{x:.2}").replace('.', ",");
    let mut out = String::new();
    for (scene, row) in rows {
        let Some((r, times)) = row
            .as_ref()
            .ok()
            .and_then(|r| Some((r, r.gpu_times.as_ref()?)))
        else {
            continue;
        };
        let start = format!("| {} | {} |", scene.title, scale_text(scene.scale));
        for p in &times.passes {
            let raw = p.name.rsplit('/').next().unwrap_or(&p.name);
            let name = match gpu::title(&p.name) {
                Some(title) => format!("{title} (`{raw}`)"),
                None => format!("`{raw}`"),
            };
            let inside = "↳ ".repeat(p.depth as usize);
            let (mean, p99) = p.ms;
            out.push_str(&format!(
                "{start} {inside}{name} | {} | {} |\n",
                two(mean),
                two(p99)
            ));
        }
        out.push_str(&format!(
            "{start} **Summe, im Mittel von {} ms je Bild** | {} | {} |\n",
            two(1_000.0 / r.stats.mean_fps),
            two(times.sum_ms.0),
            two(times.sum_ms.1),
        ));
    }
    if out.is_empty() {
        return "\n**Keine GPU-Zeiten:** Grafikkarte oder Treiber liefern keine Zeitstempel.\n"
            .into();
    }
    format!(
        "\n| Zeit der Grafikkarte | Tempo | Durchgang | Mittel | 99 % |\n\
         | --- | --- | --- | ---: | ---: |\n{out}\n\
         Millisekunden je Bild, in dem der Durchgang vorkam. ↳: steckt im Durchgang darüber und \
         zählt in der Summe nicht noch einmal. Nicht jeder Durchgang hat Zeitstempel. Liegt die \
         Summe nahe an der Bildzeit, bremst die Grafikkarte, sonst Prozessor, Fenstersystem oder \
         etwas ohne Zeitstempel.\n"
    )
}

/// Die langsamsten Bilder je Szene mit dem, was in ihnen geschah. Leer ohne Ergebnis.
fn slow_table(rows: &[Row]) -> String {
    let mut out = String::new();
    for (scene, row) in rows {
        for f in row.iter().flat_map(|r| &r.slow) {
            let start = format!(
                "| {} | {} | {} | {} ms |",
                scene.title,
                scale_text(scene.scale),
                ms(f.at),
                ms(f.ms)
            );
            let cause = match &f.cause {
                None => " – | – | – | – | – | – | – | – |".into(),
                Some(c) => format!(
                    " {} | {} | {} | {} + {} + {} | {} | {} | {} | {} |",
                    c.clock,
                    ms(c.main_ms),
                    ms(c.tick_ms),
                    ms(c.wait_ms),
                    ms(c.prepare_ms),
                    ms(c.draw_ms),
                    c.pipelines,
                    c.spawns,
                    c.meshes,
                    c.images
                ),
            };
            out.push_str(&format!("{start}{cause}\n"));
        }
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\n| Langsamste Bilder | Tempo | Sekunde | Bild | Uhr | Hauptthread | Takt | Zeichnen | \
         neue Pipelines | Spawns | Meshes | Texturen |\n\
         | --- | --- | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n{out}\n\
         Sekunde: seit Beginn der Messung. Zeiten in Millisekunden. Hauptthread: alles außer dem \
         Zeichnen, samt Takt. Zeichnen: Warten auf ein freies Bild (Fenstersystem oder \
         Grafikkarte) + Vorbereiten + Pipelines übersetzen und abschicken. Der Hauptthread \
         rechnet, während noch das Bild davor gezeichnet wird: Erklärt ist ein Bild, wenn eine \
         der beiden Zeiten fast so lang ist. Sind beide kurz, lag es außerhalb des Programms. \
         Meshes und Texturen: neu oder geändert. Spawns: neue Entities.\n"
    )
}

/// So weit darf die Stelle in der Sekunde zwischen Szenen schwanken und gilt noch als gleich.
const SAME_PHASE: f32 = 0.1;

/// Liegen alle Stellen in der Sekunde beieinander? Auch über den Wechsel der Sekunde hinweg.
fn together(phases: &[f32]) -> bool {
    let near = |a: f32, b: f32| {
        let off = (a - b).rem_euclid(1.0);
        off.min(1.0 - off) <= SAME_PHASE
    };
    phases.iter().all(|&a| phases.iter().all(|&b| near(a, b)))
}

/// Woher der Takt kommt, aus seiner Stelle in den Szenen. Unter drei Szenen kann sie zufällig
/// gleich sein.
fn beat_origin(beats: &[&Beat]) -> &'static str {
    let phases =
        |of: fn(&Beat) -> Option<f32>| -> Vec<f32> { beats.iter().filter_map(|b| of(b)).collect() };
    let (clock, program) = (phases(|b| b.clock_phase), phases(|b| b.program_phase));
    if clock.len() < 3 {
        return "offen, zu wenige Szenen mit einem Takt ganzer Sekunden";
    }
    match (together(&clock), together(&program)) {
        (true, false) => "außerhalb des Programms, denn er folgt der Uhr des Rechners",
        (false, true) => "im Programm, denn er folgt seinem Start",
        _ => "offen, die Stelle in der Sekunde gibt es nicht her",
    }
}

/// Ob lange Bilder einem Takt folgen. Leer, wenn es in keiner Szene lange Bilder gab.
fn rhythm_table(rows: &[Row]) -> String {
    let (mut out, mut beats) = (String::new(), Vec::new());
    for (scene, row) in rows {
        let Some((r, long)) = row.as_ref().ok().and_then(|r| Some((r, r.long.as_ref()?))) else {
            continue;
        };
        if long.count == 0 {
            continue;
        }
        let two = |x: f32| format!("{x:.2}").replace('.', ",");
        let start = format!(
            "| {} | {} | {} | {} ms |",
            scene.title,
            scale_text(scene.scale),
            long.count,
            ms(long.from_ms)
        );
        let rest = match &long.beat {
            None => " keiner | – | – | – | – | – |".into(),
            Some(b) => {
                beats.push(b);
                let phase = |p: Option<f32>| p.map_or("–".into(), two);
                format!(
                    " {} s | {} von {} | {} | {} / {} ms | {} ({}) | {} / {} |",
                    two(b.period),
                    b.hit,
                    b.beats,
                    b.frames,
                    ms(b.ms),
                    b.wait_ms.map_or("–".into(), ms),
                    floor1(b.low1_without),
                    floor1(r.stats.low1_fps),
                    phase(b.clock_phase),
                    phase(b.program_phase),
                )
            }
        };
        out.push_str(&format!("{start}{rest}\n"));
    }
    if out.is_empty() {
        return out;
    }
    let origin = match beats.is_empty() {
        true => String::new(),
        false => format!("\n**Ursache des Takts: {}.**\n", beat_origin(&beats)),
    };
    format!(
        "\n| Lange Bilder | Tempo | Anzahl | ab | Takt | Schläge getroffen | Bilder im Takt | \
         Dauer / davon Warten | 1-%-Tief ohne sie (mit) | Stelle: Uhr / Start |\n\
         | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n{out}{origin}\n\
         Nur ein Hinweis, für das Gate zählt das 1-%-Tief mit allen Bildern. Lang: ab dem \
         {}-Fachen der mittleren Bildzeit (Median). Takt: Abstand, in dem lange Bilder \
         wiederkehren. Warten: auf ein freies Bild von Fenstersystem oder Grafikkarte. Stelle: \
         Nachkommastelle der Sekunde, zur Uhr des Rechners und zum Programmstart. Jede Szene ist \
         ein eigenes Programm: Ist die erste Zahl überall gleich, kommt der Takt von außerhalb, \
         ist es die zweite, aus dem Programm.\n",
        ms(LONG)
    )
}

/// So viel darf das Lichtfeld je Bild kosten (Notiz 0101), in Millisekunden.
const FIELD_BUDGET: f32 = 0.5;

/// Mehrkosten des Lichtfelds je Gate-Szene. Leer, wenn es nicht gemessen wurde.
fn field_table(rows: &[Row]) -> String {
    let mut out = String::new();
    let (mut open, mut over) = (false, false);
    for pair in rows.windows(2) {
        let [(plain, a), (field, b)] = pair else {
            continue;
        };
        if plain.field || !field.field {
            continue;
        }
        let valid = |r: &Result<SceneResult, Gap>| {
            let r = r
                .as_ref()
                .ok()
                .filter(|r| r.invalid.is_none() && !capped(r));
            r.map(|r| r.stats)
        };
        let two = |x: f32| format!("{x:.2}").replace('.', ",");
        let start = format!("| {} | {} |", plain.title, scale_text(plain.scale));
        let (Some(a), Some(b)) = (valid(a), valid(b)) else {
            open = true;
            out.push_str(&format!("{start} – | – | – | – |\n"));
            continue;
        };
        let (before, after) = (1_000.0 / a.mean_fps, 1_000.0 / b.mean_fps);
        over |= after - before > FIELD_BUDGET || b.low1_fps < TARGET_FPS;
        let sign = if after < before { "−" } else { "+" };
        out.push_str(&format!(
            "{start} {} ms | {} ms | {sign}{} ms | {} ({}) |\n",
            two(before),
            two(after),
            two((after - before).abs()),
            floor1(b.low1_fps),
            floor1(a.low1_fps),
        ));
    }
    if out.is_empty() {
        return out;
    }
    let verdict = match (over, open) {
        (true, _) => "nein",
        (false, true) => "offen, nicht jedes Paar ist gültig gemessen",
        (false, false) => "ja",
    };
    format!(
        "\n| Lichtfeld | Tempo | Bild ohne | Bild mit | Mehrkosten | 1-%-Tief mit (ohne) |\n\
         | --- | --- | ---: | ---: | ---: | ---: |\n{out}\n\
         **Mehrkosten höchstens {} ms und 1-%-Tief mindestens {TARGET_FPS:.0} FPS: {verdict}.**\n\n\
         Messprobe zu Notiz 0101. Bild: mittlere Zeit je Bild. Das Feld kommt zur heutigen \
         Lichttextur dazu und ersetzt sie noch nicht, die Zahl ist also eher zu hoch. Figuren \
         lesen es noch nicht.\n",
        ms(FIELD_BUDGET)
    )
}

/// Was ein echtes Spiel kostet: alle Szenen mit dem Hauptthread, denn dort rechnen Spieler,
/// Tageslicht und Protokoll. Leer ohne `--messen spiel`.
fn game_table(rows: &[Row]) -> String {
    if !rows.iter().any(|(s, _)| s.game.is_some()) {
        return String::new();
    }
    let two = |x: f32| format!("{x:.2}").replace('.', ",");
    let mut out = String::new();
    for (scene, row) in rows {
        let target = scene.target_fps();
        let start = format!("| {} | {} |", scene.title, scale_text(scene.scale));
        let rest = match row {
            Ok(r) => {
                let (mean, p99) = r.main_ms.map_or(("–".into(), "–".into()), |(mean, p99)| {
                    (two(mean), two(p99))
                });
                let met = match r.invalid {
                    Some(_) => "ungültig",
                    None if r.stats.low1_fps >= target => "ja",
                    None => "nein",
                };
                format!(
                    "{mean} | {p99} | {} | {target:.0} | {met}",
                    floor1(r.stats.low1_fps)
                )
            }
            Err(_) => format!("– | – | – | {target:.0} | nicht gemessen"),
        };
        out.push_str(&format!("{start} {rest} |\n"));
    }
    format!(
        "\n| Mit und ohne Spiel | Tempo | Hauptthread: Mittel | 99 % | 1-%-Tief | Ziel | geschafft |\n\
         | --- | --- | ---: | ---: | ---: | ---: | --- |\n{out}\n\
         Nur zur Information. Hauptthread: Millisekunden je Bild, alles außer dem Zeichnen, samt \
         Takt. Die Szenen „Spiel“ beginnen ein neues Spiel mit Spieler, Tageslicht, Protokoll und \
         Autosave, die anderen haben nichts davon. Für 120× nennt der Plan 30 FPS als Ziel.\n"
    )
}

/// Was je Szene gezeichnet wird, nach Gruppen. Leer ohne Ergebnis.
fn drawn_table(rows: &[Row]) -> String {
    let mut out = String::new();
    for (scene, row) in rows {
        let Some(d) = row.as_ref().ok().and_then(|r| r.drawing.as_ref()) else {
            continue;
        };
        let mut line = |what: &str, l: &GroupLoad, calls: &str| {
            out.push_str(&format!(
                "| {} | {} | {what} | {} | {} | {} | {} | {calls} |\n",
                scene.title,
                scale_text(scene.scale),
                l.meshes,
                l.triangles,
                l.shadow_meshes,
                l.shadow_triangles,
            ));
        };
        let mut all = GroupLoad::default();
        for (group, l) in &d.groups {
            line(group, l, "");
            all.meshes += l.meshes;
            all.triangles += l.triangles;
            all.shadow_meshes += l.shadow_meshes;
            all.shadow_triangles += l.shadow_triangles;
        }
        let calls = format!(
            "{} / {} / {}",
            d.opaque_calls, d.transparent_calls, d.shadow_calls
        );
        line("**zusammen**", &all, &calls);
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\n| Gezeichnet | Tempo | Gruppe | Meshes | Dreiecke | Schatten: Meshes | Dreiecke | \
         Zeichenaufrufe |\n\
         | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |\n{out}\n\
         Einmal gezählt, beim Einlaufen: was im Sichtkegel liegt, auch hinter Wänden, soweit \
         die Ansicht es nicht weglässt. Schatten: beide Stufen der Schattenkarte zusammen. \
         Zeichenaufrufe: deckend / durchsichtig / Schatten.\n"
    )
}

/// Ganze Tabelle. Nennt weder Rechner noch Nutzer noch Pfade.
pub fn table(head: &Header, rows: &[Row]) -> String {
    let void = head.void(rows);
    let yes = |b: bool| if b { "an" } else { "aus" };
    let refresh = distinct(rows, |r| match r.refresh_hz {
        Some(hz) => format!("{} Hz", ms(hz)),
        None => "unbekannt".into(),
    });
    let x1 = TimeScale::X1.ticks_per_real_second().unwrap_or(0);
    let mut out = format!(
        "# Messung der Bildrate\n\n\
         **1-%-Tief mindestens {TARGET_FPS:.0} FPS in allen Gate-Szenen: {}.**\n\n\
         - Datum: {} (UTC), Commit {}{}, {}-Build\n\
         - Grafik: {}, {}, {}\n\
         - Auflösung: {} echte Pixel, Bildschirm {refresh}\n\
         - Licht {}\n\
         - Flächen: {}\n\
         - Möbel: {}\n\
         - Türen: {}\n\
         - Kulisse: {}\n\
         - Figuren: {}\n\
         - MSAA {}, Schatten {}, VSync aus (angefordert), {} s je Szene, 1× mit {x1} Ticks je Sekunde\n\
         - Bildausgabe: {}\n\n",
        summary(rows, &void),
        head.date,
        head.commit,
        if head.dirty { " (geändert)" } else { "" },
        if head.release { "Release" } else { "Debug" },
        distinct(rows, |r| plain(&r.gpu)),
        distinct(rows, |r| plain(&r.driver)),
        distinct(rows, |r| plain(&r.backend)),
        distinct(rows, |r| format!("{}×{}", r.width, r.height)),
        match (head.daylight, head.game) {
            (true, _) => "fest, in den Szenen „Tageslicht“ nach der Uhr",
            (_, true) => "fest, in den Szenen „Spiel“ nach der Uhr",
            _ => "fest",
        },
        if head.layered {
            "Schichtmaterial"
        } else {
            "Graubox"
        },
        distinct(rows, |r| shown_text(r.models, "Typen", "Kästen")),
        distinct(rows, |r| shown_text(r.doors, "Arten", "Quader")),
        distinct(rows, |r| decor_text(r.decor)),
        distinct(rows, |r| figures_text(r.figures, head.capsules)),
        if head.msaa == 1 {
            "aus".into()
        } else {
            head.msaa.to_string()
        },
        yes(head.shadows),
        head.seconds,
        distinct(rows, |r| present::text(r.present.as_deref())),
    );
    out.push_str(
        "| Szene | Tempo | Mittel | 1-%-Tief | P99 | längstes Bild | Takt je Bild | LOD 0 | \
         verworfen | ≥ 55 | Hinweis |\n\
         | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- |\n",
    );
    for (scene, row) in rows {
        out.push_str(&line(scene, row, !void.is_empty()));
        out.push('\n');
    }
    out.push_str(
        "\nMittel, 1-%-Tief und P99 in Bildern je Sekunde. 1-%-Tief: Mittel der langsamsten \
         1 % aller Bilder. P99: schaffen 99 % aller Bilder. Takt je Bild: Rechenzeit der \
         Simulation, Mittel / höchster Wert. LOD 0: Bewohner auf echten Wegen, im Mittel. \
         Verworfen: nach Hängern ausgelassene Ticks.\n",
    );
    out.push_str(&field_table(rows));
    out.push_str(&game_table(rows));
    out.push_str(&gpu_table(head, rows));
    out.push_str(&slow_table(rows));
    out.push_str(&rhythm_table(rows));
    out.push_str(&drawn_table(rows));
    out.push_str(&figures_table(rows));
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::SCENES;
    use super::super::drawn::Drawing;
    use super::super::gpu::{GpuPass, GpuTimes};
    use super::super::rhythm::LongFrames;
    use super::super::slow::{Cause, SlowFrame};
    use super::*;
    use crate::frames::FrameStats;

    pub fn result(low1_fps: f32) -> SceneResult {
        SceneResult {
            stats: FrameStats {
                frames: 6_000,
                mean_fps: 100.0,
                low1_fps,
                p99_fps: 80.0,
                worst_ms: 21.04,
            },
            sim_ms_mean: 0.4,
            sim_ms_max: 3.0,
            lod0_mean: 6.5,
            dropped: 0,
            refused: 0,
            width: 2_880,
            height: 1_800,
            gpu: "AMD Radeon 890M".into(),
            driver: "radv Mesa 25.3.6".into(),
            backend: "vulkan".into(),
            refresh_hz: Some(120.0),
            unfocused: false,
            invalid: None,
            models: Some(ShownModels {
                loaded: 18,
                wanted: 18,
                triangles: 193_090,
            }),
            doors: Some(ShownModels {
                loaded: 3,
                wanted: 3,
                triangles: 20_000,
            }),
            decor: Some(ShownDecor {
                loaded: 5,
                wanted: 5,
                pieces: 12,
                triangles: 7_000,
            }),
            figures: Some(shown_figures(11, 6.04)),
            slow: Vec::new(),
            long: None,
            drawing: None,
            main_ms: Some((4.0, 6.5)),
            present: Some("Immediate".into()),
            gpu_times: None,
            frames_us: vec![10_000; 3],
            waits_us: vec![None; 3],
        }
    }

    fn shown_figures(loaded: u32, drawn: f32) -> ShownFigures {
        ShownFigures {
            loaded,
            wanted: 11,
            drawn,
            animated: 4.0,
            triangles: 21_000.4,
            shadow_triangles: 3_600.0,
            pose_ms_mean: 0.123,
            pose_ms_p99: 0.456,
        }
    }

    pub fn head() -> Header {
        Header {
            date: "2026-12-23".into(),
            commit: "982d862".into(),
            dirty: false,
            release: true,
            seconds: 60,
            msaa: 4,
            shadows: true,
            daylight: false,
            game: false,
            capsules: false,
            layered: true,
            gpu_times: false,
        }
    }

    fn rows(low1: [f32; 5]) -> Vec<Row<'static>> {
        SCENES.iter().zip(low1.map(|x| Ok(result(x)))).collect()
    }

    /// Zeile der Szene `i` in der Haupttabelle, der ersten.
    fn row(text: &str, i: usize) -> &str {
        let lines = text.lines().skip_while(|l| !l.starts_with("| "));
        let lines: Vec<_> = lines.take_while(|l| l.starts_with("| ")).collect();
        assert_eq!(lines.len(), 2 + SCENES.len(), "{text}");
        lines[2 + i]
    }

    #[test]
    fn table_lists_all_scenes() {
        let text = table(&head(), &rows([60.0; 5]));
        assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        assert!(text.contains("2880×1800 echte Pixel, Bildschirm 120,0 Hz"));
        assert!(text.contains("- Bildausgabe: sofort (Immediate)"));
        assert!(text.contains("MSAA 4, Schatten an, VSync aus (angefordert), 60 s je Szene"));
        assert_eq!(
            row(&text, 1),
            "| Bäckerei zur Öffnung | 1× | 100,0 | 60,0 | 80,0 | 21,0 ms | 0,4 / 3,0 ms | 6,5 | \
             0 | ja |  |"
        );
        assert!(row(&text, 4).contains("| nur Info |"));
        assert!(text.contains("- Flächen: Schichtmaterial\n"), "{text}");
        let gray = Header {
            layered: false,
            ..head()
        };
        let text = table(&gray, &rows([60.0; 5]));
        assert!(text.contains("- Flächen: Graubox\n"), "{text}");
        assert!(text.contains("zählt nicht für das Gate (Flächen einfarbig)"));
    }

    /// Mit Spiel stehen Hauptthread und 1-%-Tief aller Szenen nebeneinander, 120× mit seinem
    /// eigenen Ziel. Fürs Gate ändert das nichts.
    #[test]
    fn spiel_neben_gate() {
        let mut all = rows([60.0; 5]);
        assert!(!table(&head(), &all).contains("Hauptthread: Mittel"));
        let game = super::super::GAME_SCENES.iter();
        all.extend(game.map(|s| (s, Ok(result(40.0)))));
        let text = table(
            &Header {
                game: true,
                ..head()
            },
            &all,
        );
        for line in [
            "| Treppenhaus Haus A, First-Person | 1× | 4,00 | 6,50 | 60,0 | 55 | ja |",
            "| Spiel: Treppenhaus Haus A, 08:00 | 1× | 4,00 | 6,50 | 40,0 | 55 | nein |",
            "| Spiel: Übersicht über 04:00 | 120× | 4,00 | 6,50 | 40,0 | 30 | ja |",
        ] {
            assert!(text.contains(line), "{text}");
        }
        assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        assert!(text.contains("„Spiel“ nach der Uhr"), "{text}");
    }

    /// Die Durchgänge je Szene, innere eingerückt, und die Summe neben der Bildzeit. Ohne
    /// Zeitstempel steht das da, und ohne die Option nichts.
    #[test]
    fn gpu_zeiten_je_durchgang() {
        let timed = Header {
            gpu_times: true,
            ..head()
        };
        let mut all = rows([60.0; 5]);
        assert!(!table(&head(), &all).contains("GPU-Zeiten"));
        let text = table(&timed, &all);
        assert!(text.contains("**Keine GPU-Zeiten:**"), "{text}");
        assert!(text.contains("zählt nicht für das Gate (mit GPU-Zeiten"));
        let pass = |name: &str, depth, mean| GpuPass {
            name: name.into(),
            depth,
            frames: 10,
            ms: (mean, 2.0 * mean),
        };
        all[0].1.as_mut().unwrap().gpu_times = Some(GpuTimes {
            frames: 10,
            passes: vec![
                pass("main_opaque_pass_3d", 0, 4.0),
                pass("x", 0, 1.0),
                pass("x/y", 1, 0.5),
            ],
            sum_ms: (5.0, 9.5),
        });
        let text = table(&timed, &all);
        let title = "| Treppenhaus Haus A, First-Person | 1× |";
        let want = format!(
            "{title} Deckendes (`main_opaque_pass_3d`) | 4,00 | 8,00 |\n\
             {title} `x` | 1,00 | 2,00 |\n\
             {title} ↳ `y` | 0,50 | 1,00 |\n\
             {title} **Summe, im Mittel von 10,00 ms je Bild** | 5,00 | 9,50 |\n"
        );
        assert!(text.contains(&want), "{text}");
        assert!(!text.contains("Keine GPU-Zeiten"));
    }

    /// Jede Szene mit ihren Bildern, auch wenn eine Ursache fehlt. Ohne Bilder entfällt die
    /// Tabelle.
    #[test]
    fn langsamste_bilder_mit_ursache() {
        let mut all = rows([60.0; 5]);
        assert!(!table(&head(), &all).contains("Langsamste Bilder"));
        all[0].1.as_mut().unwrap().slow = vec![
            SlowFrame {
                at: 12.34,
                ms: 41.9,
                cause: Some(Cause {
                    clock: "Di 04:52".into(),
                    main_ms: 3.0,
                    tick_ms: 0.8,
                    wait_ms: 30.4,
                    prepare_ms: 1.5,
                    draw_ms: 38.0,
                    pipelines: 2,
                    spawns: 14,
                    meshes: 1,
                    images: 3,
                }),
            },
            SlowFrame {
                at: 1.0,
                ms: 20.0,
                cause: None,
            },
        ];
        all[1].1 = Err(Gap::Aborted);
        let text = table(&head(), &all);
        let title = "| Treppenhaus Haus A, First-Person | 1× |";
        let first = format!(
            "{title} 12,3 | 41,9 ms | Di 04:52 | 3,0 | 0,8 | 30,4 + 1,5 + 38,0 | 2 | 14 | 1 | 3 |\n"
        );
        let second = format!("{title} 1,0 | 20,0 ms | – | – | – | – | – | – | – | – |\n");
        assert!(text.contains(&(first + &second)), "{text}");
        let columns = |line: &str| line.matches('|').count();
        let table: Vec<_> = text
            .lines()
            .skip_while(|l| !l.starts_with("| Langsamste"))
            .take_while(|l| l.starts_with('|'))
            .map(columns)
            .collect();
        assert_eq!(table, [13; 4], "{text}");
    }

    /// Je Gruppe eine Zeile und eine Summe mit den Zeichenaufrufen.
    #[test]
    fn gezeichnetes_nach_gruppen() {
        let load = |n: u32| GroupLoad {
            meshes: n,
            triangles: 1_000 * n,
            shadow_meshes: 2 * n,
            shadow_triangles: 100 * n,
        };
        let mut all = rows([60.0; 5]);
        all[0].1.as_mut().unwrap().drawing = Some(Drawing {
            groups: [("Kulisse", 30), ("Möbel", 12)]
                .map(|(group, n)| (group.to_owned(), load(n)))
                .into(),
            opaque_calls: 40,
            transparent_calls: 3,
            shadow_calls: 9,
        });
        let text = table(&head(), &all);
        let title = "| Treppenhaus Haus A, First-Person | 1× |";
        let want = format!(
            "{title} Kulisse | 30 | 30000 | 60 | 3000 |  |\n\
             {title} Möbel | 12 | 12000 | 24 | 1200 |  |\n\
             {title} **zusammen** | 42 | 42000 | 84 | 4200 | 40 / 3 / 9 |\n"
        );
        assert!(text.contains(&want), "{text}");
        assert!(!table(&head(), &rows([60.0; 5])).contains("Gezeichnet"));
    }

    /// Der Takt je Szene, und aus seiner Stelle in allen Szenen, woher er kommt. Die Grenze
    /// gilt weiter dem 1-%-Tief mit allen Bildern.
    #[test]
    fn takt_langer_bilder() {
        let beat = |clock_phase, program_phase| Beat {
            period: 1.0,
            hit: 58,
            beats: 60,
            frames: 59,
            ms: 24.0,
            wait_ms: Some(19.5),
            low1_without: 71.04,
            clock_phase: Some(clock_phase),
            program_phase: Some(program_phase),
        };
        let text = |phases: &[(f32, f32)]| {
            let mut all = rows([49.2; 5]);
            for (row, &(clock, program)) in all.iter_mut().zip(phases) {
                row.1.as_mut().unwrap().long = Some(LongFrames {
                    from_ms: 12.4,
                    count: 71,
                    beat: Some(beat(clock, program)),
                });
            }
            table(&head(), &all)
        };
        let clock = text(&[(0.97, 0.1), (0.02, 0.5), (0.99, 0.8)]);
        let line = "| Treppenhaus Haus A, First-Person | 1× | 71 | 12,4 ms | 1,00 s | 58 von 60 | \
                    59 | 24,0 / 19,5 ms | 71,0 (49,2) | 0,97 / 0,10 |\n";
        assert!(clock.contains(line), "{clock}");
        assert!(clock.contains("**Ursache des Takts: außerhalb des Programms"));
        assert!(clock.contains("Gate-Szenen: nicht erfüllt"), "{clock}");
        let columns = clock.lines().skip_while(|l| !l.starts_with("| Lange"));
        let columns: Vec<_> = columns
            .take_while(|l| l.starts_with('|'))
            .map(|l| l.matches('|').count())
            .collect();
        assert_eq!(columns, [11; 5]);
        let inside = text(&[(0.1, 0.97), (0.5, 0.02), (0.8, 0.99)]);
        assert!(inside.contains("**Ursache des Takts: im Programm"));
        for open in [&[(0.1, 0.1), (0.1, 0.1)][..], &[(0.1, 0.1); 3]] {
            assert!(text(open).contains("**Ursache des Takts: offen"));
        }
        assert!(!text(&[]).contains("Lange Bilder"));
    }

    #[test]
    fn table_marks_misses_and_gaps() {
        // Knapp daneben ist „nein“ und steht auch nicht als 55,0 da. Die Szene
        // zur Information zählt nicht mit.
        let mut all = rows([54.96, 55.0, 90.0, 90.0, 20.0]);
        let text = table(&head(), &all);
        assert!(text.contains("nicht erfüllt.**"), "{text}");
        assert!(row(&text, 0).contains("| 54,9 |") && row(&text, 0).contains("| nein |"));
        assert!(row(&text, 1).contains("| ja |"));

        // Eine fehlende oder ungültige Szene steht da und lässt das Gate offen.
        for gap in [Gap::Failed(None), Gap::NoResult, Gap::Aborted] {
            all[0].1 = Err(gap);
            let text = table(&head(), &all);
            assert!(row(&text, 0).contains("| nicht gemessen |"), "{text}");
            assert!(row(&text, 0).contains(&gap.text()));
            assert!(text.contains("offen, "), "{text}");
        }
        all[0].1 = Ok(SceneResult {
            invalid: Some(Invalid::FocusLost),
            ..result(90.0)
        });
        let text = table(&head(), &all);
        assert!(row(&text, 0).contains("| ungültig | Fokus verloren |"));
        assert!(text.contains("offen, "), "{text}");
        // Eine verfehlte Szene entscheidet, auch wenn eine andere fehlt.
        all[2].1 = Ok(result(30.0));
        assert!(table(&head(), &all).contains("nicht erfüllt.**"));
    }

    #[test]
    fn other_conditions_do_not_count() {
        for (head, small, why) in [
            (
                Header {
                    seconds: 5,
                    ..head()
                },
                false,
                "(Probe)",
            ),
            (Header { msaa: 1, ..head() }, false, "(ohne MSAA 4)"),
            (
                Header {
                    shadows: false,
                    ..head()
                },
                false,
                "(ohne Schatten)",
            ),
            (
                Header {
                    release: false,
                    ..head()
                },
                false,
                "(kein Release-Build)",
            ),
            (head(), true, "(kleiner als 1920×1080)"),
        ] {
            let mut all = rows([90.0; 5]);
            if small {
                all[3].1.as_mut().unwrap().height = 720;
            }
            let text = table(&head, &all);
            let summary = format!("zählt nicht für das Gate {why}.**");
            assert!(text.contains(&summary), "{text}");
            assert!((0..4).all(|i| row(&text, i).contains("| zählt nicht |")));
        }
    }

    /// Kästen sind billiger: Auch ein einziges fehlendes Modell zählt nicht. Die Tabelle
    /// sagt immer, was gemessen ist.
    #[test]
    fn kaesten_zaehlen_nicht() {
        let text = table(&head(), &rows([90.0; 5]));
        assert!(
            text.contains("- Möbel: Modelle (18 von 18 Typen, 193090 Dreiecke)\n"),
            "{text}"
        );
        assert!(text.contains("- Türen: Modelle (3 von 3 Arten, 20000 Dreiecke)\n"));
        for (models, what) in [
            (None, "- Möbel: Kästen\n"),
            (
                Some(ShownModels {
                    loaded: 17,
                    wanted: 18,
                    triangles: 9,
                }),
                "- Möbel: Modelle (17 von 18 Typen, 9 Dreiecke)\n",
            ),
        ] {
            let mut all = rows([90.0; 5]);
            for (_, row) in &mut all {
                row.as_mut().unwrap().models = models;
            }
            let text = table(&head(), &all);
            assert!(text.contains(what), "{text}");
            let summary = "zählt nicht für das Gate (Möbel als Kästen).**";
            assert!(text.contains(summary), "{text}");
        }
        for (doors, what) in [
            (None, "- Türen: Quader\n"),
            (
                Some(ShownModels {
                    loaded: 2,
                    wanted: 3,
                    triangles: 9,
                }),
                "- Türen: Modelle (2 von 3 Arten, 9 Dreiecke)\n",
            ),
        ] {
            let mut all = rows([90.0; 5]);
            for (_, row) in &mut all {
                row.as_mut().unwrap().doors = doors;
            }
            let text = table(&head(), &all);
            assert!(text.contains(what), "{text}");
            let summary = "zählt nicht für das Gate (Türen als Quader).**";
            assert!(text.contains(summary), "{text}");
        }
    }

    /// Die Kulisse hat eine eigene Zeile. Fehlt ein Prop, zählt die Messung nicht.
    #[test]
    fn kulisse_steht_in_der_tabelle() {
        let text = table(&head(), &rows([90.0; 5]));
        let line = "- Kulisse: 12 Stücke (5 von 5 Props, 7000 Dreiecke)\n";
        assert!(text.contains(line), "{text}");
        for loaded in [Some(4), None] {
            let mut all = rows([90.0; 5]);
            for (_, row) in &mut all {
                let decor = &mut row.as_mut().unwrap().decor;
                *decor = loaded.map(|loaded| ShownDecor {
                    loaded,
                    ..decor.unwrap()
                });
            }
            let text = table(&head(), &all);
            let summary = "zählt nicht für das Gate (Kulisse unvollständig).**";
            assert!(text.contains(summary), "{text}");
        }
    }

    /// Kapseln sind billiger als Figuren: Mit ihnen zählt die Messung nicht, auch wenn nur
    /// ein Outfit fehlt. Es entscheiden nur Gate-Szenen, die ein Ergebnis haben.
    #[test]
    fn kapseln_zaehlen_nicht() {
        let of = |figures: [Option<ShownFigures>; 5], capsules| {
            let mut all = rows([90.0; 5]);
            for ((_, row), figures) in all.iter_mut().zip(figures) {
                row.as_mut().unwrap().figures = figures;
            }
            table(&Header { capsules, ..head() }, &all)
        };
        let some = |n| Some(shown_figures(n, 6.0));
        let void = "zählt nicht für das Gate (Bewohner als Kapseln).**";
        for (figures, capsules, what, counts) in [
            ([some(11); 5], false, "11 von 11 Modellen", true),
            ([some(10); 5], false, "10 von 11 Modellen", false),
            ([None; 5], false, "Kapseln (Modelle fehlen)", false),
            ([None; 5], true, "Kapseln (`--kapseln`)", false),
        ] {
            let text = of(figures, capsules);
            assert!(text.contains(&format!("- Figuren: {what}\n")), "{text}");
            assert_eq!(text.contains("Gate-Szenen: erfüllt.**"), counts, "{text}");
            assert_eq!(text.contains(void), !counts, "{text}");
            assert_eq!(text.contains("| Figuren |"), figures[0].is_some(), "{text}");
        }
        // Die letzte Szene ist nur zur Information da, jede andere entscheidet.
        for i in 0..5 {
            let mut figures = [some(11); 5];
            figures[i] = None;
            assert_eq!(of(figures, false).contains(void), SCENES[i].gate, "{i}");
        }
    }

    /// Die Werte der Figuren stehen je Szene in einer eigenen Tabelle.
    #[test]
    fn figuren_je_szene() {
        let mut all = rows([90.0; 5]);
        for (i, (_, row)) in all.iter_mut().enumerate() {
            row.as_mut().unwrap().figures = Some(shown_figures(11, 6.04 + i as f32));
        }
        // Eine Szene ohne Ergebnis hat auch hier keine Werte.
        all[1].1 = Err(Gap::NoResult);
        let text = table(&head(), &all);
        let lines: Vec<_> = text.lines().filter(|l| l.ends_with(" ms |")).collect();
        let want = [
            "| Treppenhaus Haus A, First-Person | 1× | 6,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
            "| Übersicht | 5× | 8,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
            "| Übersicht | Max | 9,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
            "| Übersicht, alle Bewohner in LOD 0 | 1× | 10,0 | 4,0 | 21000 | 3600 | 0,12 / 0,46 ms |",
        ];
        assert_eq!(lines, want, "{text}");
        // Die Posenzeit darf nicht als alles gelten, was Figuren kosten.
        assert!(text.contains("Vergleich mit einer Messung mit `--kapseln`"));
    }

    /// 1080p zählt auch gerundet und hochkant. Die Szene zur Information darf
    /// kleiner sein.
    #[test]
    fn small_enough_counts() {
        for size in [(1_919, 1_079), (1_080, 1_920)] {
            let mut all = rows([90.0; 5]);
            for (i, (_, row)) in all.iter_mut().enumerate() {
                let r = row.as_mut().unwrap();
                (r.width, r.height) = if i == 4 { (640, 360) } else { size };
            }
            let text = table(&head(), &all);
            assert!(text.contains("Gate-Szenen: erfüllt.**"), "{text}");
        }
    }

    #[test]
    fn hints_and_foreign_text() {
        let mut all = rows([90.0; 5]);
        all[0].1 = Ok(SceneResult {
            refresh_hz: Some(100.4),
            unfocused: true,
            ..result(90.0)
        });
        all[4].1 = Ok(SceneResult {
            refused: 2,
            gpu: "Karte | mit\nUmbruch".into(),
            ..result(90.0)
        });
        let text = table(&head(), &all);
        assert!(row(&text, 0).ends_with("| ja | am Bildtakt begrenzt, ohne Fokus gemessen |"));
        assert!(text.contains("Gate-Szenen: erfüllt (Gate-Szenen ohne Fokus gemessen: 1).**"));
        assert!(row(&text, 4).ends_with("| nur Info | 2 Bewohner nicht in LOD 0 |"));
        assert!(text.contains("- Grafik: AMD Radeon 890M / Karte / mit Umbruch, radv"));
    }
}
