//! Grundtexturen und Rauschfelder als Formeln, ohne Bevy.
//!
//! Eine Grundtextur speichert keine Farben, sondern je Texel eine **Helligkeitsstufe** auf
//! einer Rampe und ob das Texel zur Fuge gehört. Die Farbe holt erst der Shader. Deshalb gibt
//! es jede Struktur nur einmal, egal in wie vielen Farben.

use city_content::materials::Pattern;

/// Kantenlänge einer Grundtextur in Texeln: 5 m bei 64 px/m. Teilbar durch alle Musterlängen
/// (Ziegel 16 × 5, Platte 32, Dachziegel 16 × 20, Latte 20).
pub const TILE: usize = 320;
/// Mipstufen einer Grundtextur (320 bis 10 Texel).
pub const MIPS: usize = 6;
/// Kantenlänge der Rauschtextur in Texeln (8 m).
pub const NOISE: usize = 512;
/// Höchste Stufe einer Rampe.
const TOP: f32 = 5.0;

/// Zufallszahl in 0..1 aus Gitterpunkt und Seed.
fn hash(x: usize, y: usize, seed: u32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    (n ^ (n >> 15)) as f32 / u32::MAX as f32
}

/// Kachelbares Rauschen aus `nx` × `ny` Gitterzellen auf `size` × `size` Texeln.
fn add_noise(out: &mut [f32], size: usize, (nx, ny): (usize, usize), seed: u32, amp: f32) {
    let smooth = |f: f32| f * f * (3.0 - 2.0 * f);
    for y in 0..size {
        let v = (y * ny) as f32 / size as f32;
        let (j, fy) = (v as usize, smooth(v.fract()));
        for x in 0..size {
            let u = (x * nx) as f32 / size as f32;
            let (i, fx) = (u as usize, smooth(u.fract()));
            let at = |i: usize, j: usize| hash(i % nx, j % ny, seed);
            let top = at(i, j) + (at(i + 1, j) - at(i, j)) * fx;
            let low = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fx;
            out[y * size + x] += (top + (low - top) * fy) * amp;
        }
    }
}

/// Fraktales Rauschen um 0,5; `cell` ist die gröbste Zelle in Texeln.
fn fbm(size: usize, cell: usize, octaves: u32, gain: f32, seed: u32) -> Vec<f32> {
    let mut out = vec![0.0; size * size];
    let (mut amp, mut sum) = (1.0, 0.0);
    for o in 0..octaves {
        let n = ((size << o) / cell).clamp(1, size);
        add_noise(&mut out, size, (n, n), seed + o * 97, amp);
        sum += amp;
        amp *= gain;
    }
    out.iter_mut().for_each(|v| *v /= sum);
    out
}

/// Ersetzt jeden Wert durch seinen Rang (0..1): Der Anteil unter 0,3 ist dann genau 30 %.
fn rank(field: &[f32]) -> Vec<f32> {
    let mut order: Vec<usize> = (0..field.len()).collect();
    order.sort_by(|&a, &b| field[a].total_cmp(&field[b]).then(a.cmp(&b)));
    let mut out = vec![0.0; field.len()];
    for (r, i) in order.into_iter().enumerate() {
        out[i] = r as f32 / field.len() as f32;
    }
    out
}

/// Rauschtextur RGBA: grobe Flecken, feine Flecken, Läufer, Risse. Ein Effekt greift, wo
/// sein Anteil den Wert erreicht; 255 greift nie.
pub fn noise_rgba() -> Vec<u8> {
    let coarse = rank(&fbm(NOISE, 102, 6, 0.55, 11));
    let fine = rank(&fbm(NOISE, 16, 4, 0.6, 23));
    let mut streak = vec![0.0; NOISE * NOISE];
    add_noise(&mut streak, NOISE, (NOISE / 5, 6), 31, 0.6);
    add_noise(&mut streak, NOISE, (NOISE / 2, 14), 37, 0.4);
    let streak = rank(&streak);
    // Risse liegen dort, wo ein Feld seine Mitte kreuzt, und sind so immer ein Texel breit.
    let line = fbm(NOISE, 85, 5, 0.55, 41);
    let place = rank(&fbm(NOISE, 64, 2, 0.5, 47));
    let byte = |v: f32| (v * 254.0) as u8 + 1;
    let mut out = Vec::with_capacity(NOISE * NOISE * 4);
    for y in 0..NOISE {
        for x in 0..NOISE {
            let i = y * NOISE + x;
            let side = |i: usize| line[i] > 0.5;
            let right = y * NOISE + (x + 1) % NOISE;
            let below = (y + 1) % NOISE * NOISE + x;
            let crack = side(i) != side(right) || side(i) != side(below);
            out.extend([
                byte(coarse[i]),
                byte(fine[i]),
                byte(streak[i]),
                if crack { byte(place[i]).min(254) } else { 255 },
            ]);
        }
    }
    out
}

/// Größe eines Stücks, das als Ganzes fehlen kann.
pub fn piece(pattern: Pattern) -> [u32; 2] {
    match pattern {
        Pattern::Slabs => [32, 32],
        Pattern::RoofTiles => [16, 20],
        Pattern::Brick => [16, 5],
        Pattern::Battens => [TILE as u32, 20],
        Pattern::Cobbles => [10, 10],
        Pattern::Boards => [TILE as u32, 10],
        Pattern::Tiles => [16, 16],
        Pattern::WallTiles => [10, 10],
        Pattern::Checker | Pattern::Parquet => [20, 20],
        Pattern::Panels => [10, TILE as u32],
        _ => [1, 1],
    }
}

/// So weit ist jede zweite Reihe solcher Stücke nach links gerückt.
pub fn row_shift(pattern: Pattern) -> u32 {
    match pattern {
        Pattern::Cobbles => 5,
        _ => 0,
    }
}

/// Stufe (0..5) und Fuge (0 oder 1) aller Texel.
fn levels(pattern: Pattern, seed: u32) -> Vec<(f32, f32)> {
    let grain = fbm(TILE, 3, 1, 0.5, seed + 1);
    let fine = fbm(TILE, 20, 4, 0.6, seed + 2);
    let cloud = fbm(TILE, 80, 4, 0.5, seed + 3);
    let mut out = Vec::with_capacity(TILE * TILE);
    for y in 0..TILE {
        for x in 0..TILE {
            let i = y * TILE + x;
            let (g, f, c) = (grain[i] - 0.5, fine[i] - 0.5, cloud[i] - 0.5);
            out.push(match pattern {
                Pattern::Brick => brick(x, y, g, seed),
                Pattern::PlasterRough => (2.6 + g * 3.2 + f * 3.0, 0.0),
                Pattern::PlasterSmooth => (3.4 + g * 0.9 + c * 2.6, 0.0),
                Pattern::Paint => (3.3 + g * 0.6 + c * 2.0, 0.0),
                Pattern::Slabs => slab(x, y, g, c, seed),
                Pattern::Sand => (2.4 + g * 2.4 + f * 3.0, 0.0),
                Pattern::RoofTiles => roof_tile(x, y, g, seed),
                Pattern::Battens => batten(x, y, g),
                Pattern::Cobbles => cobble(x, y, g, seed),
                Pattern::Asphalt => asphalt(g, f, c),
                Pattern::RoofingFelt => felt(x, y, g, c),
                Pattern::Boards => board(x, y, g, seed),
                Pattern::Tiles => tile(x, y, 16, g, seed),
                Pattern::WallTiles => tile(x, y, 10, g, seed),
                Pattern::Checker => checker(x, y, g, c),
                Pattern::Linoleum => linoleum(x, g, f, c),
                Pattern::Parquet => parquet(x, y, g, seed),
                Pattern::Carpet => (2.6 + g * 3.0 + c * 1.6 + (y % 2) as f32 * 0.5, 0.0),
                Pattern::Terrazzo => terrazzo(x, y, g, seed),
                Pattern::Woodchip => woodchip(x, y, g, c, seed),
                Pattern::Flowers => flowers(x, y, g),
                Pattern::Stripes => stripes(x, g),
                Pattern::Panels => panel(x, y, g, seed),
                Pattern::Grass => grass(x, y, f, c, seed),
                Pattern::Grain => (grain_lines(x, y, f, seed), 0.0),
                Pattern::Weave => (weave(x, y, g, c), 0.0),
                Pattern::Leaves => leaves(x, y, g, seed),
            });
        }
    }
    out
}

/// Kreuzverband im Reichsformat: Läufer 25 × 6,5 cm, Binder halb so lang, 1,5 cm Fuge.
fn brick(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    let row = y / 5;
    let (width, shift) = match row % 4 {
        0 => (16, 0),
        2 => (16, 8),
        _ => (8, 4),
    };
    let u = (x + shift) % TILE;
    let (ix, iy) = (u % width, y % 5);
    if iy == 4 || ix == width - 1 {
        return (1.6 + g * 1.6, 1.0);
    }
    let tone = hash(u / width, row, seed + 7);
    let burnt = if hash(u / width, row, seed + 8) < 0.1 {
        1.2
    } else {
        0.0
    };
    let edge = match iy {
        0 => 0.7,
        3 => -0.5,
        _ => 0.0,
    };
    (1.4 + tone * 2.6 - burnt + edge + g * 1.4, 0.0)
}

/// Gehwegplatten, 50 × 50 cm.
fn slab(x: usize, y: usize, g: f32, c: f32, seed: u32) -> (f32, f32) {
    let (ix, iy) = (x % 32, y % 32);
    if ix == 31 || iy == 31 {
        return (1.6 + g * 2.0, 1.0);
    }
    let tone = hash(x / 32, y / 32, seed + 7) - 0.5;
    let edge = f32::from(u8::from(ix == 0 || iy == 0)) * 0.8
        - f32::from(u8::from(ix == 30 || iy == 30)) * 0.8;
    (2.8 + tone * 1.3 + edge + g * 1.5 + c * 2.0, 0.0)
}

/// Pfannen, 25 cm breit, 31 cm sichtbare Höhe: gewölbt, mit Schatten unter der Kante.
fn roof_tile(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    let (ix, iy) = (x % 16, y % 20);
    if ix == 15 || iy == 0 {
        return (1.0 + g, 1.0);
    }
    let curve = (ix as f32 / 15.0 * std::f32::consts::PI).sin() * 1.8 - 0.9;
    let tone = hash(x / 16, y / 20, seed + 7) - 0.5;
    let edge = match iy {
        1 => -1.2,
        18.. => 0.9,
        _ => 0.0,
    };
    (2.6 + curve + tone * 1.5 + edge + g * 1.1, 0.0)
}

/// Dachlatten mit dunklem Dachraum dazwischen.
fn batten(x: usize, y: usize, g: f32) -> (f32, f32) {
    match y % 20 {
        0 => (4.0 + g, 0.0),
        1..=3 => (2.8 + g * 1.5, 0.0),
        4 => (1.2, 0.0),
        _ if x % 40 < 5 => (1.4 + g, 0.0),
        _ => (1.5 + g * 1.5, 1.0),
    }
}

/// Kopfsteinpflaster, 16 cm: gewölbte Steine mit runden Ecken, reihenweise versetzt.
fn cobble(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    let row = y / 10;
    let u = (x + row % 2 * row_shift(Pattern::Cobbles) as usize) % TILE;
    let (ix, iy) = (u % 10, y % 10);
    let corner = |a: usize| a == 0 || a == 8;
    if ix == 9 || iy == 9 || (corner(ix) && corner(iy)) {
        return (1.0 + g * 1.5, 1.0);
    }
    let tone = hash(u / 10, row, seed + 7) - 0.5;
    let dome = 3.4 - (ix as f32 - 3.2).hypot(iy as f32 - 3.2) * 0.42;
    (dome + tone * 2.0 + g * 1.0, 0.0)
}

/// Asphalt: dunkel, mit hellen Körnern.
fn asphalt(g: f32, f: f32, c: f32) -> (f32, f32) {
    let chip = if g > 0.4 { 1.4 } else { 0.0 };
    (2.2 + g * 1.0 + f * 1.4 + c * 1.6 + chip, 0.0)
}

/// Dachpappe in Bahnen von 1 m mit überlappender Naht.
fn felt(x: usize, y: usize, g: f32, c: f32) -> (f32, f32) {
    let seam = match (y % 64, (x + y / 64 * 130) % TILE) {
        (0, _) | (_, 0) => -1.8,
        (1..=5, _) => 0.9,
        _ => 0.0,
    };
    (2.6 + seam + g * 1.6 + c * 2.0, 0.0)
}

/// Schalbretter, 16 cm breit.
fn board(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    if y.is_multiple_of(10) {
        return (1.0, 1.0);
    }
    let tone = hash(x / 160, y / 10, seed + 7) - 0.5;
    let grain = hash(x / 12, y, seed + 9) - 0.5;
    (2.6 + tone * 1.6 + grain * 1.2 + g * 0.6, 0.0)
}

/// Fliesen mit Glanzkante oben links.
fn tile(x: usize, y: usize, size: usize, g: f32, seed: u32) -> (f32, f32) {
    let (ix, iy) = (x % size, y % size);
    if ix == size - 1 || iy == size - 1 {
        return (1.6 + g * 1.4, 1.0);
    }
    let tone = hash(x / size, y / size, seed + 7) - 0.5;
    let edge = f32::from(u8::from(ix == 0 || iy == 0)) * 0.8
        - f32::from(u8::from(ix == size - 2 || iy == size - 2)) * 0.7;
    (3.5 + tone * 1.0 + edge + g * 0.6, 0.0)
}

/// Schachbrett aus 31-cm-Fliesen.
fn checker(x: usize, y: usize, g: f32, c: f32) -> (f32, f32) {
    let seam = f32::from(u8::from(x.is_multiple_of(20) || y.is_multiple_of(20)));
    let tone = if (x / 20 + y / 20).is_multiple_of(2) {
        4.2
    } else {
        1.4
    };
    (tone - seam * 0.8 + g * 0.8 + c * 1.2, 0.0)
}

/// Linoleum: marmoriert, in Bahnen von 2,5 m.
fn linoleum(x: usize, g: f32, f: f32, c: f32) -> (f32, f32) {
    let seam = if x.is_multiple_of(160) { -1.6 } else { 0.0 };
    // Adern, wo ein Feld seine Mitte kreuzt.
    let vein = if (f + c * 0.5).abs() < 0.025 {
        1.1
    } else {
        0.0
    };
    (2.7 + seam + vein + g * 0.5 + c * 1.8, 0.0)
}

/// Mosaikparkett: Quadrate aus vier Stäben, abwechselnd längs und quer.
fn parquet(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    let (i, j) = (x / 20, y / 20);
    let (across, along) = if (i + j).is_multiple_of(2) {
        (x % 20, y % 20)
    } else {
        (y % 20, x % 20)
    };
    if across.is_multiple_of(5) || along == 0 {
        return (1.3 + g, 0.0);
    }
    let tone = hash(i * 4 + across / 5, j, seed + 7) - 0.5;
    (3.0 + tone * 2.0 + g * 0.9, 0.0)
}

/// Terrazzo: helle und dunkle Splitter in grauem Grund.
fn terrazzo(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    let chip = hash(x / 2, (y + x / 2 % 2) / 2, seed + 7);
    let tone = match chip {
        t if t > 0.84 => 1.6,
        t if t < 0.16 => -1.6,
        _ => 0.0,
    };
    (2.8 + tone + g * 0.7, 0.0)
}

/// Raufaser: einzelne Körner mit Licht oben links und Schatten darunter.
fn woodchip(x: usize, y: usize, g: f32, c: f32, seed: u32) -> (f32, f32) {
    let (i, j) = (x / 5, y / 5);
    let at = |k: u32| (hash(i, j, seed + k) * 3.99) as usize;
    let (px, py) = (at(7), at(8));
    let bump = match (x % 5, y % 5) {
        _ if hash(i, j, seed + 9) > 0.62 => 0.0,
        (a, b) if a == px && b == py => 1.1,
        (a, b) if a == px + 1 && (b == py || b == py + 1) => -0.9,
        _ => 0.0,
    };
    (3.4 + bump + g * 0.4 + c * 1.2, 0.0)
}

/// Blumentapete der Siebziger, 62 cm Rapport, jede zweite Spalte halb versetzt.
/// Die Blüten nehmen die zweite Rampe.
fn flowers(x: usize, y: usize, g: f32) -> (f32, f32) {
    let column = x / 20;
    let v = (y + column % 2 * 20) % 40;
    let (dx, dy) = ((x % 20) as f32 - 9.5, v as f32 - 19.5);
    let (r, angle) = (dx.hypot(dy), dy.atan2(dx));
    let petal = 6.2 + 2.2 * (angle * 5.0).cos();
    match r {
        r if r < 2.2 => (4.6 + g * 0.6, 0.0),
        r if r < petal => (3.4 - (r - 4.0) * 0.25 + g * 0.6, 1.0),
        r if r < petal + 1.3 => (1.2 + g * 0.6, 1.0),
        _ if dx.abs() < 1.0 && dy.abs() > 9.0 => (1.6 + g * 0.6, 0.0),
        _ => (3.6 + g * 0.7, 0.0),
    }
}

/// Streifentapete, 25 cm Rapport.
fn stripes(x: usize, g: f32) -> (f32, f32) {
    match x % 16 {
        0..=4 => (3.0 + g * 0.7, 1.0),
        7 | 13 => (2.2 + g * 0.7, 0.0),
        _ => (3.6 + g * 0.7, 0.0),
    }
}

/// Senkrechte Profilbretter, 16 cm breit, mit Nut.
fn panel(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    let groove = match x % 10 {
        0 => return (0.5 + g, 1.0),
        1 => 1.0,
        9 => -0.9,
        _ => 0.0,
    };
    let tone = hash(x / 10, 0, seed + 7) - 0.5;
    let grain = hash(x, y / 14, seed + 9) - 0.5;
    (2.7 + groove + tone * 1.4 + grain * 1.3 + g * 0.5, 0.0)
}

/// Holzmaserung: lange, leicht wellige Fasern, dazwischen dunkle Poren.
fn grain_lines(x: usize, y: usize, f: f32, seed: u32) -> f32 {
    let row = (y as f32 + f * 5.0).rem_euclid(TILE as f32) as usize;
    let fibre = hash(x / 40, row, seed + 7) - 0.5;
    let pore = if hash(x / 8, row, seed + 8) > 0.9 {
        1.2
    } else {
        0.0
    };
    2.6 + fibre * 2.2 - pore
}

/// Grobes Gewebe, Faden über Faden.
fn weave(x: usize, y: usize, g: f32, c: f32) -> f32 {
    let thread = if (x + y).is_multiple_of(2) { 0.5 } else { -0.5 };
    2.6 + thread + g * 1.2 + c * 1.6
}

/// Wiese im Spätherbst: Halme, ein Teil davon schon trocken (zweite Rampe).
fn grass(x: usize, y: usize, f: f32, c: f32, seed: u32) -> (f32, f32) {
    let shift = (hash(x, 0, seed + 5) * 4.0) as usize;
    let blade = hash(x, (y + shift) % TILE / 4, seed + 7);
    let tip = if (y + shift).is_multiple_of(4) {
        0.9
    } else {
        0.0
    };
    let dry = blade > 0.86 - c * 0.9;
    (1.2 + blade * 2.4 + tip + f * 2.2, f32::from(u8::from(dry)))
}

/// Laub: Blätter liegen kreuz und quer übereinander, dazwischen ist es dunkel.
fn leaves(x: usize, y: usize, g: f32, seed: u32) -> (f32, f32) {
    const CELL: usize = 5;
    let count = TILE / CELL;
    let mut top = (-1.0, 0.3 + g, 0.0);
    for i in 0..9 {
        // Auch Blätter aus den Nachbarfeldern ragen herein; am Rand der Kachel von gegenüber.
        let (cx, cy) = (x / CELL + i % 3, y / CELL + i / 3);
        let (ix, iy) = ((cx + count - 1) % count, (cy + count - 1) % count);
        let random = |salt: u32| hash(ix, iy, seed + salt);
        let middle = |cell: usize, salt: u32| (cell as f32 - 1.0 + random(salt)) * CELL as f32;
        let (dx, dy) = (x as f32 - middle(cx, 7), y as f32 - middle(cy, 8));
        let (sin, cos) = (random(9) * std::f32::consts::PI).sin_cos();
        let (along, across) = (dx * cos + dy * sin, (dy * cos - dx * sin).abs());
        let length = 2.8 + random(10) * 1.4;
        let width = length * 0.55 * (1.0 - (along / length).powi(2));
        let height = random(11);
        if across > width || height < top.0 {
            continue;
        }
        // Mittelrippe hell, der Rand etwas dunkler.
        let rib = f32::from(u8::from(across < 0.5)) * 0.7;
        let edge = f32::from(u8::from(across > width - 0.7)) * 0.8;
        let yellow = f32::from(u8::from(random(12) > 0.65));
        top = (height, 1.4 + random(13) * 2.4 + rib - edge + g, yellow);
    }
    (top.1, top.2)
}

/// Grundtextur als RG-Bytes mit allen Mipstufen hintereinander: Stufe und Fugenanteil.
pub fn texture_rg(pattern: Pattern, seed: u32) -> Vec<u8> {
    let mut level = levels(pattern, seed);
    let mut size = TILE;
    let mut out = Vec::new();
    for mip in 0..MIPS {
        if mip > 0 {
            let half = size / 2;
            level = (0..half * half)
                .map(|i| {
                    let (x, y) = (i % half * 2, i / half * 2);
                    let four = [(0, 0), (1, 0), (0, 1), (1, 1)]
                        .map(|(dx, dy)| level[(y + dy) * size + x + dx]);
                    let mean = |f: fn(&(f32, f32)) -> f32| four.iter().map(f).sum::<f32>() / 4.0;
                    (mean(|t| t.0), mean(|t| t.1))
                })
                .collect();
            size = half;
        }
        for (shade, joint) in &level {
            out.push((shade.clamp(0.0, TOP) / TOP * 255.0) as u8);
            out.push((joint * 255.0) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Pattern; 27] = [
        Pattern::Brick,
        Pattern::PlasterRough,
        Pattern::PlasterSmooth,
        Pattern::Paint,
        Pattern::Slabs,
        Pattern::Sand,
        Pattern::RoofTiles,
        Pattern::Battens,
        Pattern::Cobbles,
        Pattern::Asphalt,
        Pattern::RoofingFelt,
        Pattern::Boards,
        Pattern::Tiles,
        Pattern::WallTiles,
        Pattern::Checker,
        Pattern::Linoleum,
        Pattern::Parquet,
        Pattern::Carpet,
        Pattern::Terrazzo,
        Pattern::Woodchip,
        Pattern::Flowers,
        Pattern::Stripes,
        Pattern::Panels,
        Pattern::Grass,
        Pattern::Leaves,
        Pattern::Grain,
        Pattern::Weave,
    ];

    #[test]
    fn textures_have_all_mips_and_are_deterministic() {
        let texels: usize = (0..MIPS).map(|m| (TILE >> m) * (TILE >> m)).sum();
        for pattern in ALL {
            let data = texture_rg(pattern, 1);
            assert_eq!(data.len(), texels * 2, "{pattern:?}");
            assert_eq!(data, texture_rg(pattern, 1), "{pattern:?}");
        }
    }

    #[test]
    fn pieces_fit_the_tile() {
        for pattern in ALL {
            for side in piece(pattern) {
                assert_eq!(TILE as u32 % side, 0, "{pattern:?}");
            }
        }
    }

    #[test]
    fn noise_share_matches_the_slider() {
        let data = noise_rgba();
        for channel in 0..3 {
            let hits = data.iter().skip(channel).step_by(4);
            let hits = hits.filter(|&&t| f32::from(t) <= 0.3 * 255.0).count();
            let share = hits as f32 / (NOISE * NOISE) as f32;
            assert!((share - 0.3).abs() < 0.01, "Kanal {channel}: {share}");
        }
    }

    #[test]
    fn noise_has_no_seam() {
        // Über den Rand springt das Feld nicht stärker als im Inneren.
        let data = noise_rgba();
        let at = |x: usize, y: usize| i32::from(data[(y * NOISE + x) * 4]);
        let jump =
            |a: usize, b: usize| (0..NOISE).map(|y| (at(a, y) - at(b, y)).abs()).sum::<i32>();
        let inside = jump(NOISE / 2, NOISE / 2 + 1).max(jump(100, 101));
        assert!(jump(NOISE - 1, 0) < inside * 3);
    }
}
