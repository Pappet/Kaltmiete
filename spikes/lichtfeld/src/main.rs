//! Spike zu Notiz 0101: Trägt ein vorab gerechnetes Lichtfeld je Raum und Quelle?
//!
//! Nimmt Wände, Möbelkästen und Lampen von `mini`, verfolgt Strahlen auf der CPU und misst Zeit,
//! Speicher, die Kante zwischen zwei Stockwerken und Licht hinter Wänden. Dazu Bilder: links das
//! Licht von heute (eine Helligkeit je Raum und Richtung), rechts das Feld. Wegwerf-Code.

use city_content::Registry;
use city_graybox::{BoxKind, GrayBox, PlanRect};
use std::{collections::BTreeMap, f32::consts::PI, path::Path, sync::atomic::*, time::Instant};

type V = [f32; 3];
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, s: f32) -> V {
    a.map(|x| x * s)
}
fn had(a: V, b: V) -> V {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn lum(a: V) -> f32 {
    dot(a, [0.2126, 0.7152, 0.0722])
}

/// Zufall aus einer Zahl, damit jeder Lauf dasselbe ergibt.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    fn sphere(&mut self) -> V {
        let (z, a) = (1.0 - 2.0 * self.next(), 2.0 * PI * self.next());
        let r = (1.0 - z * z).max(0.0).sqrt();
        [r * a.cos(), z, r * a.sin()]
    }
}

#[derive(Clone, Copy)]
struct Solid {
    lo: V,
    hi: V,
    color: V,
}

/// Ein einfacher Baum über die Kästen.
struct Tree {
    nodes: Vec<(V, V, u32, u32)>,
    solids: Vec<Solid>,
}

impl Tree {
    fn new(mut solids: Vec<Solid>) -> Self {
        let mut nodes = Vec::new();
        fn build(nodes: &mut Vec<(V, V, u32, u32)>, s: &mut [Solid], first: usize) -> usize {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for b in s.iter() {
                for k in 0..3 {
                    lo[k] = lo[k].min(b.lo[k]);
                    hi[k] = hi[k].max(b.hi[k]);
                }
            }
            let me = nodes.len();
            nodes.push((lo, hi, first as u32, s.len() as u32));
            if s.len() > 4 {
                let k = (0..3)
                    .max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b])))
                    .unwrap();
                s.sort_by(|a, b| (a.lo[k] + a.hi[k]).total_cmp(&(b.lo[k] + b.hi[k])));
                let mid = s.len() / 2;
                let (l, r) = s.split_at_mut(mid);
                build(nodes, l, first);
                let right = build(nodes, r, first + mid);
                nodes[me].2 = right as u32;
                nodes[me].3 = 0;
            }
            me
        }
        build(&mut nodes, &mut solids, 0);
        Self { nodes, solids }
    }
    fn slab(lo: V, hi: V, o: V, inv: V, far: f32) -> Option<(f32, usize)> {
        let (mut t0, mut t1, mut axis) = (0.0f32, far, 3);
        for k in 0..3 {
            let (a, b) = ((lo[k] - o[k]) * inv[k], (hi[k] - o[k]) * inv[k]);
            let (a, b) = (a.min(b), a.max(b));
            if a > t0 {
                t0 = a;
                axis = k;
            }
            t1 = t1.min(b);
        }
        (t0 <= t1).then_some((t0, axis))
    }
    /// Nächster Treffer: Abstand, Normale, Farbe.
    fn hit(&self, o: V, d: V, mut far: f32, any: bool) -> Option<(f32, V, V)> {
        let inv = d.map(|x| 1.0 / if x.abs() < 1e-9 { 1e-9 } else { x });
        let (mut stack, mut top, mut best) = ([0u32; 48], 1, None);
        while top > 0 {
            top -= 1;
            let at = stack[top] as usize;
            let (lo, hi, a, n) = self.nodes[at];
            if Self::slab(lo, hi, o, inv, far).is_none() {
                continue;
            }
            if n == 0 {
                stack[top] = at as u32 + 1;
                stack[top + 1] = a;
                top += 2;
                continue;
            }
            for s in &self.solids[a as usize..(a + n) as usize] {
                if let Some((t, k)) = Self::slab(s.lo, s.hi, o, inv, far)
                    && k < 3
                {
                    let mut normal = [0.0; 3];
                    normal[k] = -d[k].signum();
                    far = t;
                    best = Some((t, normal, s.color));
                    if any {
                        return best;
                    }
                }
            }
        }
        best
    }
    fn inside(&self, p: V) -> bool {
        self.solids
            .iter()
            .any(|s| (0..3).all(|k| s.lo[k] < p[k] && p[k] < s.hi[k]))
    }
}

#[derive(Clone)]
struct Lamp {
    name: String,
    room: usize,
    at: V,
    size: V,
    power: V,
    aim: Option<V>,
    reach: f32,
}

impl Lamp {
    /// Licht an `p`, ohne Cosinus der Fläche; dazu die Richtung zur Lampe.
    fn to(&self, t: &Tree, p: V, r: &mut Rng) -> Option<(V, V)> {
        let q = add(self.at, [0, 1, 2].map(|k| (r.next() - 0.5) * self.size[k]));
        let d = sub(q, p);
        let dist = dot(d, d).sqrt().max(0.05);
        if dist > self.reach {
            return None;
        }
        let d = mul(d, 1.0 / dist);
        let cone = self
            .aim
            .map_or(1.0, |a| ((-dot(d, a) + 0.15) / 1.15).clamp(0.0, 1.0));
        if cone <= 0.0 || t.hit(p, d, dist - 0.02, true).is_some() {
            return None;
        }
        let edge = (1.0 - (dist / self.reach).powi(4)).max(0.0).powi(2);
        Some((mul(self.power, cone * edge / (dist * dist).max(0.04)), d))
    }
}

struct Room {
    key: String,
    lo: V,
    n: [usize; 3],
    step: V,
    first: usize,
    top: f32,
    bottom: f32,
    rect: [f32; 4],
    outdoor: bool,
}

/// Licht je Richtung (−X +X −Y +Y −Z +Z).
type Cube = [V; 6];
const AXES: [V; 6] = [
    [-1., 0., 0.],
    [1., 0., 0.],
    [0., -1., 0.],
    [0., 1., 0.],
    [0., 0., -1.],
    [0., 0., 1.],
];

fn m(x: i32) -> f32 {
    x as f32 / 1000.0
}

fn cut(b: &GrayBox, holes: &[GrayBox]) -> Vec<(V, V)> {
    let mut parts = vec![(b.min_mm, b.max_mm)];
    for h in holes {
        let mut next = Vec::new();
        for (lo, hi) in parts {
            if (0..3).any(|k| h.max_mm[k] <= lo[k] || h.min_mm[k] >= hi[k]) {
                next.push((lo, hi));
                continue;
            }
            let (mut lo, mut hi) = (lo, hi);
            for k in 0..3 {
                if h.min_mm[k] > lo[k] {
                    let mut c = hi;
                    c[k] = h.min_mm[k];
                    next.push((lo, c));
                    lo[k] = h.min_mm[k];
                }
                if h.max_mm[k] < hi[k] {
                    let mut c = lo;
                    c[k] = h.max_mm[k];
                    next.push((c, hi));
                    hi[k] = h.max_mm[k];
                }
            }
        }
        parts = next;
    }
    parts
        .into_iter()
        .map(|(a, b)| (a.map(m), b.map(m)))
        .collect()
}

struct World {
    tree: Tree,
    rooms: Vec<Room>,
    lamps: Vec<Lamp>,
    field: Vec<Vec<(u16, Cube)>>,
    near: Vec<Vec<u16>>,
}

impl World {
    fn room_at(&self, p: V) -> Option<usize> {
        let inside = |r: &Room| {
            p[0] >= r.rect[0] && p[0] <= r.rect[2] && p[2] >= r.rect[1] && p[2] <= r.rect[3]
        };
        self.rooms
            .iter()
            .position(|r| !r.outdoor && inside(r) && p[1] >= r.bottom && p[1] < r.top)
            .or_else(|| self.rooms.iter().position(|r| r.outdoor))
    }
    fn node(&self, r: &Room, i: [usize; 3]) -> V {
        [0, 1, 2].map(|k| r.lo[k] + i[k] as f32 * r.step[k])
    }
    /// Feld an `p` im Gitter von Raum `r`, mit der Stärke jeder Lampe.
    fn light(&self, r: usize, p: V, n: V, level: &[f32]) -> V {
        let r = &self.rooms[r];
        let p = add(p, mul(n, 0.06));
        let f = [0, 1, 2]
            .map(|k| ((p[k] - r.lo[k]) / r.step[k]).clamp(0.0, (r.n[k] - 1) as f32 - 1e-3));
        let mut out = [0.0; 3];
        for c in 0..8usize {
            let bit = [c & 1, c >> 1 & 1, c >> 2 & 1];
            let i = [0, 1, 2].map(|k| (f[k] as usize + bit[k]).min(r.n[k] - 1));
            let w: f32 = (0..3)
                .map(|k| {
                    let t = f[k].fract();
                    if bit[k] == 1 { t } else { 1.0 - t }
                })
                .product();
            for (l, cube) in &self.field[r.first + i[0] + r.n[0] * (i[1] + r.n[1] * i[2])] {
                for (a, e) in AXES.iter().zip(cube) {
                    let k = dot(*a, n).max(0.0);
                    out = add(out, mul(*e, w * k * k * level[*l as usize]));
                }
            }
        }
        out
    }
}

/// Helligkeiten von heute aus `daylight.rs`: Restlicht und Lampe, je Blickrichtung.
const NIGHT: V = [0.28 * 0.694, 0.28 * 0.787, 0.28];
const LAMP: V = [1.56, 1.26, 0.85];
fn shade(n: V) -> f32 {
    if n[1] > 0.5 {
        1.0
    } else if n[1] < -0.5 {
        0.6
    } else if n[2] > 0.5 {
        0.95
    } else if n[2] < -0.5 {
        0.78
    } else if n[0] > 0.5 {
        0.88
    } else {
        0.84
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let args: Vec<String> = std::env::args().collect();
    let cell: f32 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(0.25);
    let rays: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(64);
    let pictures = args.get(3);
    // Nur diese Räume backen, damit Bilder schnell fertig sind.
    let only: Vec<&str> = args
        .get(4)
        .map(|a| a.split(',').collect())
        .unwrap_or_default();
    let reg = Registry::load_dir(root.join("content")).expect("Content");
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").expect("mini");
    let (def, layout) = (
        reg.district("mini").unwrap(),
        reg.district_layout("mini").unwrap(),
    );
    let (spaces, _) = city_graybox::spaces(def, layout);

    let holes: Vec<GrayBox> = gb.windows.iter().map(|w| w.hole()).collect();
    let mut solids = Vec::new();
    for b in &gb.boxes {
        let color = match b.kind {
            BoxKind::Floor if b.building.is_none() => [0.16, 0.16, 0.17],
            BoxKind::Floor => [0.34, 0.27, 0.20],
            BoxKind::Stairs | BoxKind::Landing => [0.36, 0.33, 0.30],
            BoxKind::Ceiling => [0.66, 0.64, 0.60],
            _ => [0.52, 0.50, 0.42],
        };
        let near: &[GrayBox] = if b.kind == BoxKind::Wall { &holes } else { &[] };
        solids.extend(
            cut(b, near)
                .into_iter()
                .map(|(lo, hi)| Solid { lo, hi, color }),
        );
    }
    // Türen zu; die Haustüren bleiben offen, damit man Licht auf den Gehweg fallen sieht.
    for o in &gb.openings {
        if (o.a_key.contains("sidewalk") || o.b_key.contains("sidewalk")) && o.width_mm() > 0 {
            continue;
        }
        let r: PlanRect = o.edge.band(25);
        let y = city_graybox::coords::floor_elevation_mm(o.floor);
        solids.push(Solid {
            lo: [m(r.x0), m(y), m(r.y0)],
            hi: [m(r.x1), m(y + o.height_mm), m(r.y1)],
            color: [0.32, 0.22, 0.14],
        });
    }
    for b in &furn.boxes {
        solids.push(Solid {
            lo: b.min_mm.map(m),
            hi: b.max_mm.map(m),
            color: [0.30, 0.24, 0.20],
        });
    }

    let mut rooms = Vec::new();
    let mut first = 0;
    let (mut x0, mut z0, mut x1, mut z1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut push = |key: &str, rect: [f32; 4], bottom: f32, top: f32, outdoor: bool, cell: f32| {
        let inset = if outdoor { 0.0 } else { 0.12 };
        let lo = [rect[0] + inset, bottom + 0.02, rect[1] + inset];
        let hi = [rect[2] - inset, top - 0.02, rect[3] - inset];
        let n = [0, 1, 2].map(|k| ((hi[k] - lo[k]) / cell).ceil() as usize + 1);
        let step = [0, 1, 2].map(|k| (hi[k] - lo[k]) / (n[k] - 1) as f32);
        rooms.push(Room {
            key: key.into(),
            lo,
            n,
            step,
            first,
            top,
            bottom,
            rect,
            outdoor,
        });
        first += n[0] * n[1] * n[2];
    };
    for s in &spaces {
        let r = [m(s.rect.x0), m(s.rect.y0), m(s.rect.x1), m(s.rect.y1)];
        if s.is_outdoor() {
            x0 = x0.min(r[0]);
            z0 = z0.min(r[1]);
            x1 = x1.max(r[2]);
            z1 = z1.max(r[3]);
        } else {
            let y = m(city_graybox::coords::floor_elevation_mm(s.floor));
            push(&s.key, r, y, y + 3.0, false, cell);
        }
    }
    push("draussen", [x0, z0, x1, z1], 0.0, 12.0, true, cell * 2.0);
    let count = first;
    let index: BTreeMap<String, usize> = rooms
        .iter()
        .enumerate()
        .map(|(i, r)| (r.key.clone(), i))
        .collect();
    let names: BTreeMap<_, _> = spaces.iter().map(|s| (s.place, s.key.clone())).collect();
    let room_of = |p| index.get(&names[&p]).copied().unwrap_or(rooms.len() - 1);

    // Quellen: Lampen und Schilder der Kulisse, dazu Fernseher und Öfen.
    let down = Some([0.0, -1.0, 0.0]);
    let mut lamps = Vec::new();
    for d in &furn.decor {
        let (lo, hi) = (d.min_mm.map(m), d.max_mm.map(m));
        let mid = mul(add(lo, hi), 0.5);
        let (at, size, power, aim, reach) = match d.prop.as_str() {
            "wall_lamp_stairwell" | "cellar_lamp" | "bulkhead_lamp" => {
                (mid, [0.15; 3], [6.0, 4.7, 3.0], None, 12.0)
            }
            "bare_bulb_pendant" => (
                [mid[0], lo[1] - 0.03, mid[2]],
                [0.06; 3],
                [5.0, 3.7, 2.2],
                None,
                9.0,
            ),
            "ceiling_lamp" => (
                [mid[0], lo[1], mid[2]],
                [0.3, 0.05, 0.3],
                [7.0, 5.6, 3.8],
                None,
                9.0,
            ),
            "fluorescent_tube_ceiling" => (
                [mid[0], lo[1] - 0.03, mid[2]],
                sub(hi, lo),
                [5.4, 5.8, 5.5],
                down,
                9.0,
            ),
            "floor_lamp" => (
                [mid[0], hi[1] - 0.15, mid[2]],
                [0.2; 3],
                [2.0, 1.5, 0.9],
                None,
                6.0,
            ),
            "street_lamp" => (
                [mid[0], hi[1] - 0.45, mid[2]],
                [0.3; 3],
                [11.0, 7.6, 3.6],
                down,
                14.0,
            ),
            s if s.starts_with("shop_sign") => (
                [
                    mid[0],
                    mid[1],
                    if mid[2] > 6.0 {
                        lo[2] - 0.1
                    } else {
                        hi[2] + 0.1
                    },
                ],
                [hi[0] - lo[0], 0.3, 0.02],
                [2.6, 2.2, 1.4],
                None,
                7.0,
            ),
            _ => continue,
        };
        lamps.push(Lamp {
            name: d.prop.clone(),
            room: room_of(d.place),
            at,
            size,
            power,
            aim,
            reach,
        });
    }
    for p in &furn.placements {
        let (glow, power) = match p.object_type.as_str() {
            "tv" | "crt_tv" => (0.75, [0.55, 0.8, 1.25]),
            "bakery_oven" => (0.9, [2.2, 0.95, 0.25]),
            _ => continue,
        };
        let Some(r) = p.footprint else { continue };
        let a = f32::from(p.pose.rot).to_radians();
        let front = [a.sin(), 0.0, a.cos()];
        let half = [m(r.width()) / 2.0, 0.0, m(r.depth()) / 2.0];
        let y = m(city_graybox::coords::floor_elevation_mm(p.floor));
        let at = [
            m(r.x0 + r.x1) / 2.0 + front[0] * (half[0] + 0.06),
            y + glow,
            m(r.y0 + r.y1) / 2.0 + front[2] * (half[2] + 0.06),
        ];
        lamps.push(Lamp {
            name: p.object_type.clone(),
            room: room_of(p.place),
            at,
            size: [front[2].abs() * 0.7, 0.35, front[0].abs() * 0.7],
            power,
            aim: Some(front),
            reach: 6.0,
        });
    }
    let boxes = solids.len();
    let tree = Tree::new(solids);
    let buried = lamps
        .iter()
        .filter(|l| tree.inside(l.at))
        .map(|l| l.name.clone())
        .collect::<Vec<_>>();
    let mut w = World {
        tree,
        rooms,
        lamps,
        field: Vec::new(),
        near: Vec::new(),
    };
    // Je Raum nur Lampen, die ihn überhaupt erreichen können.
    w.near = w
        .rooms
        .iter()
        .map(|r| {
            (0..w.lamps.len() as u16)
                .filter(|&l| {
                    let l = &w.lamps[l as usize];
                    let (lo, hi) = (
                        [r.rect[0], r.bottom, r.rect[1]],
                        [r.rect[2], r.top, r.rect[3]],
                    );
                    let gap = [0, 1, 2].map(|k| (lo[k] - l.at[k]).max(l.at[k] - hi[k]).max(0.0));
                    dot(gap, gap).sqrt() < l.reach
                })
                .collect()
        })
        .collect();
    println!(
        "{boxes} Kästen, {} Räume, {} Quellen (in Wänden: {buried:?}), {count} Gitterpunkte",
        w.rooms.len(),
        w.lamps.len()
    );

    // Backen: direktes Licht mit weichem Schatten, dazu zwei Abpraller.
    let start = Instant::now();
    let order: Vec<(usize, [usize; 3])> = w
        .rooms
        .iter()
        .enumerate()
        .flat_map(|(r, room)| {
            let n = room.n;
            (0..n[2]).flat_map(move |z| {
                (0..n[1]).flat_map(move |y| (0..n[0]).map(move |x| (r, [x, y, z])))
            })
        })
        .collect();
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, Option<Vec<(u16, Cube)>>)> = std::thread::scope(|s| {
        let hands: Vec<_> = (0..std::thread::available_parallelism().map_or(1, |n| n.get()))
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let from = next.fetch_add(512, Ordering::Relaxed);
                        if from >= order.len() {
                            return out;
                        }
                        for i in from..(from + 512).min(order.len()) {
                            let (r, at) = order[i];
                            let p = w.node(&w.rooms[r], at);
                            // Das Gitter draußen reicht auch durch die Häuser. Dort gilt es nicht.
                            let hidden = w.rooms[r].outdoor && w.room_at(p) != Some(r);
                            let skip = !only.is_empty()
                                && !only.iter().any(|o| w.rooms[r].key.contains(o));
                            if skip || hidden || w.tree.inside(p) {
                                out.push((i, None));
                                continue;
                            }
                            out.push((i, Some(bake(&w, p, &mut Rng(i as u64 * 7919), rays))));
                        }
                    }
                })
            })
            .collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    done.sort_by_key(|d| d.0);
    // Punkte in Wänden nehmen das Mittel ihrer Nachbarn, sonst fräße ihr Schwarz Ränder.
    let mut field: Vec<Option<Vec<(u16, Cube)>>> = done.into_iter().map(|d| d.1).collect();
    for _ in 0..3 {
        let old = field.clone();
        for (i, &(r, at)) in order.iter().enumerate() {
            if old[i].is_some() {
                continue;
            }
            let n = w.rooms[r].n;
            let stride = [1, n[0], n[0] * n[1]];
            let (mut sum, mut k) = (BTreeMap::<u16, Cube>::new(), 0.0);
            for a in 0..3 {
                for j in [
                    (at[a] > 0).then(|| i - stride[a]),
                    (at[a] + 1 < n[a]).then(|| i + stride[a]),
                ]
                .into_iter()
                .flatten()
                {
                    let Some(there) = &old[j] else { continue };
                    k += 1.0;
                    for (l, c) in there {
                        let to = sum.entry(*l).or_insert([[0.0; 3]; 6]);
                        for (t, v) in to.iter_mut().zip(c) {
                            *t = add(*t, *v);
                        }
                    }
                }
            }
            if k > 0.0 {
                field[i] = Some(
                    sum.into_iter()
                        .map(|(l, c)| (l, c.map(|v| mul(v, 1.0 / k))))
                        .collect(),
                );
            }
        }
    }
    w.field = field.into_iter().map(Option::unwrap_or_default).collect();
    let pairs: usize = w.field.iter().map(Vec::len).sum();
    println!(
        "Backen: {:.1} s auf {} Kernen, Zelle {cell} m, {rays} Strahlen",
        start.elapsed().as_secs_f32(),
        std::thread::available_parallelism().unwrap()
    );
    println!(
        "Textur: {:.1} MB (6 Richtungen, 4 Byte); Beiträge je Quelle: {pairs}, {:.1} MB",
        count as f32 * 24.0 / 1e6,
        pairs as f32 * 28.0 / 1e6
    );
    let most = |f: &dyn Fn(&Room) -> bool| {
        w.rooms
            .iter()
            .filter(|r| f(r))
            .map(|r| {
                let n = r.n[0] * r.n[1] * r.n[2];
                (
                    w.field[r.first..r.first + n]
                        .iter()
                        .map(Vec::len)
                        .sum::<usize>(),
                    n,
                    r.key.clone(),
                )
            })
            .max()
            .unwrap()
    };
    println!(
        "Meiste Beiträge: Raum {:?}, draußen {:?}",
        most(&|r| !r.outdoor),
        most(&|r| r.outdoor)
    );

    checks(&w, &index);
    if let Some(dir) = pictures {
        paint(&w, Path::new(dir));
    }
}

fn bake(w: &World, p: V, r: &mut Rng, rays: usize) -> Vec<(u16, Cube)> {
    let mut sum: BTreeMap<u16, Cube> = BTreeMap::new();
    let mut put = |l: u16, e: V, d: V| {
        let c = sum.entry(l).or_insert([[0.0; 3]; 6]);
        for (to, a) in c.iter_mut().zip(AXES) {
            *to = add(*to, mul(e, dot(d, a).max(0.0)));
        }
    };
    let near = |p: V| w.room_at(p).map_or(&[][..], |r| &w.near[r][..]);
    const SOFT: usize = 8;
    for &l in near(p) {
        for _ in 0..SOFT {
            if let Some((e, d)) = w.lamps[l as usize].to(&w.tree, p, r) {
                put(l, mul(e, 1.0 / SOFT as f32), d);
            }
        }
    }
    for i in 0..rays {
        // An jedem Punkt dieselben Strahlen: Fehler ändern sich dann weich statt als Flecken.
        let (up, turn) = (
            1.0 - 2.0 * (i as f32 + 0.5) / rays as f32,
            i as f32 * 2.399_963,
        );
        let flat = (1.0 - up * up).sqrt();
        let (d, r) = (
            [flat * turn.cos(), up, flat * turn.sin()],
            &mut Rng(i as u64),
        );
        // Kugel gleichmäßig: Eine gleich helle Umgebung ergibt das 4π-Fache ihres Mittels.
        let (mut o, mut way, mut weight) = (p, d, [4.0 / rays as f32; 3]);
        for _ in 0..2 {
            let Some((t, n, color)) = w.tree.hit(o, way, 40.0, false) else {
                break;
            };
            o = add(add(o, mul(way, t)), mul(n, 0.01));
            weight = had(weight, color);
            for &l in near(o) {
                if let Some((e, to)) = w.lamps[l as usize].to(&w.tree, o, r) {
                    put(
                        l,
                        mul(had(e.map(|x| x.min(12.0)), weight), dot(to, n).max(0.0)),
                        d,
                    );
                }
            }
            let s = add(r.sphere(), mul(n, 1.001));
            way = mul(s, 1.0 / dot(s, s).sqrt());
        }
    }
    // Was unter einem Zweihundertstel der Lampe von heute liegt, sieht niemand.
    sum.into_iter()
        .filter(|(_, c)| c.iter().any(|v| lum(*v) > 0.005))
        .collect()
}

fn checks(w: &World, index: &BTreeMap<String, usize>) {
    let on = |keys: &[&str]| -> Vec<f32> {
        w.lamps
            .iter()
            .map(|l| f32::from(keys.contains(&w.rooms[l.room].key.as_str())))
            .collect()
    };
    // Die Kante von heute: Erdgeschoss mit Licht, erster Stock ohne; Wand knapp unter und über 3 m.
    let level = on(&["a_stairs_0"]);
    let (lower, upper) = (index["a_stairs_0"], index["a_stairs_1"]);
    // Im Treppenauge, wo zwischen 2,9 und 3,1 m nichts liegt: Sprung auf Flächen nach Süden.
    let r = &w.rooms[lower];
    let (mut spots, mut old, mut new, mut worst) = (0, 0.0f32, 0.0f32, 0.0f32);
    for i in 0..400 {
        let at = |y| {
            [
                r.rect[0] + 0.15 + (i % 20) as f32 * 0.19,
                y,
                r.rect[1] + 0.15 + (i / 20) as f32 * 0.6,
            ]
        };
        let blocked = w.tree.hit(at(2.85), [0.0, 1.0, 0.0], 0.3, true).is_some();
        if blocked || w.tree.inside(at(2.9)) || w.tree.inside(at(3.1)) {
            continue;
        }
        let south = [0.0, 0.0, 1.0];
        let rest = lum(NIGHT) * shade(south);
        let field = |room, y| rest + lum(w.light(room, at(y), south, &level));
        let (a, b) = (field(lower, 2.9), field(upper, 3.1));
        let jump = a.max(b) / a.min(b);
        spots += 1;
        old += (rest + lum(LAMP) * shade(south)) / rest;
        new += jump;
        worst = worst.max(jump);
    }
    println!(
        "Kante im Treppenauge, {spots} Stellen: heute {:.1}-fach, Feld im Mittel {:.2}-fach, höchstens {worst:.2}-fach",
        old / spots as f32,
        new / spots as f32
    );
    // Licht hinter Wänden: Lampe an, hellster Punkt in Räumen ohne Öffnung dorthin.
    for key in ["a_flat_2_room", "bakehouse"] {
        let level = on(&[key]);
        let mut worst: Vec<(f32, &str)> = w
            .rooms
            .iter()
            .filter(|r| r.key != key)
            .map(|r| {
                let n = r.n[0] * r.n[1] * r.n[2];
                let all = w.field[r.first..r.first + n].iter().map(|f| {
                    f.iter()
                        .map(|(l, c)| level[*l as usize] * lum(c[3]))
                        .sum::<f32>()
                });
                (all.fold(0.0, f32::max), r.key.as_str())
            })
            .collect();
        worst.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!(
            "Licht aus {key} anderswo (Boden, heller als 0): {:.3?}",
            &worst[..3]
        );
    }
}

fn paint(w: &World, dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    // Name, Fuß und Blick wie `fp:`, Räume mit Licht.
    let shots: [(&str, [f32; 5], &[&str]); 6] = [
        (
            "treppe_auge",
            [8.6, 0.0, -10.5, -160.0, 18.0],
            &["a_stairs_0"],
        ),
        (
            "treppe_hinauf",
            [8.7, 0.0, -11.2, -137.0, 28.0],
            &["a_stairs_0"],
        ),
        (
            "treppe_hinunter",
            [8.7, 3.0, -11.3, -128.0, -20.0],
            &["a_stairs_0"],
        ),
        (
            "strasse",
            [12.0, 0.0, 2.2, 232.0, -4.0],
            &["bakery_shop", "kiosk_shop", "a_flat_2_room"],
        ),
        (
            "gehweg",
            [5.0, 0.0, 1.5, -75.0, 0.0],
            &["a_stairs_0", "a_flat_1_living", "a_flat_2_room"],
        ),
        ("backstube", [9.3, 0.0, 19.3, -35.0, -8.0], &[]),
    ];
    for (name, [x, y, z, yaw, pitch], lit) in shots {
        let street = name == "strasse" || name == "gehweg";
        let level: Vec<f32> = w
            .lamps
            .iter()
            .map(|l| {
                let key = w.rooms[l.room].key.as_str();
                let out = l.name == "street_lamp" || l.name.starts_with("shop_sign");
                f32::from(
                    lit.contains(&key)
                        || (street && out)
                        || (name == "backstube" && l.name == "bakery_oven"),
                )
            })
            .collect();
        let (wide, high) = (720usize, 480usize);
        let mut img = vec![0u8; (wide * 2 + 8) * high * 3];
        let (a, b) = (yaw.to_radians(), pitch.to_radians());
        let fwd = [-a.sin() * b.cos(), b.sin(), -a.cos() * b.cos()];
        let right = [a.cos(), 0.0, -a.sin()];
        let up = [a.sin() * b.sin(), b.cos(), a.cos() * b.sin()];
        let eye = [x, y + 1.65, z];
        let rows: Vec<(usize, &mut [u8])> =
            img.chunks_mut((wide * 2 + 8) * 3).enumerate().collect();
        let rows = std::sync::Mutex::new(rows);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    loop {
                        let Some((j, row)) = rows.lock().unwrap().pop() else {
                            return;
                        };
                        for i in 0..wide {
                            let (mut old, mut new) = ([0.0; 3], [0.0; 3]);
                            for k in 0..4 {
                                let u = (i as f32 + 0.25 + 0.5 * (k & 1) as f32
                                    - wide as f32 / 2.0)
                                    / high as f32
                                    * 1.35;
                                let v =
                                    (high as f32 / 2.0 - j as f32 - 0.25 - 0.5 * (k >> 1) as f32)
                                        / high as f32
                                        * 1.35;
                                let d = add(fwd, add(mul(right, u), mul(up, v)));
                                let d = mul(d, 1.0 / dot(d, d).sqrt());
                                let hit = w.tree.hit(eye, d, 200.0, false);
                                let t = hit.map_or(200.0, |h| h.0);
                                // Die Quelle selbst als heller Körper.
                                let glow = w
                                    .lamps
                                    .iter()
                                    .zip(&level)
                                    .filter(|(_, v)| **v > 0.0)
                                    .find_map(|(l, _)| {
                                        let half = [0, 1, 2].map(|k| (l.size[k] / 2.0).max(0.04));
                                        let inv =
                                            d.map(|x| 1.0 / if x.abs() < 1e-9 { 1e-9 } else { x });
                                        Tree::slab(sub(l.at, half), add(l.at, half), eye, inv, t)
                                            .map(|_| mul(l.power, 2.2 / lum(l.power)))
                                    });
                                let (a, b) = match (glow, hit) {
                                    (Some(g), _) => (g, g),
                                    (None, None) => ([0.006, 0.008, 0.018], [0.006, 0.008, 0.018]),
                                    (None, Some((t, n, color))) => {
                                        let p = add(eye, mul(d, t));
                                        let room = w.room_at(add(p, mul(n, 0.12))).unwrap();
                                        let r = &w.rooms[room];
                                        let bright = lit.contains(&r.key.as_str()) && !r.outdoor;
                                        let flat = mul(
                                            add(NIGHT, if bright { LAMP } else { [0.0; 3] }),
                                            shade(n),
                                        );
                                        (
                                            had(color, flat),
                                            had(
                                                color,
                                                add(
                                                    mul(NIGHT, shade(n)),
                                                    w.light(room, p, n, &level),
                                                ),
                                            ),
                                        )
                                    }
                                };
                                old = add(old, mul(a, 0.25));
                                new = add(new, mul(b, 0.25));
                            }
                            for (off, c) in [(0, old), (wide + 8, new)] {
                                for k in 0..3 {
                                    // Belichtung und eine weiche Schulter, dann sRGB.
                                    let v = c[k] * 1.1;
                                    let v = (v * (2.51 * v + 0.03)
                                        / (v * (2.43 * v + 0.59) + 0.14))
                                        .clamp(0.0, 1.0);
                                    row[(off + i) * 3 + k] = (v.powf(1.0 / 2.2) * 255.0) as u8;
                                }
                            }
                        }
                    }
                });
            }
        });
        drop(rows);
        let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
        let mut e = png::Encoder::new(file, (wide * 2 + 8) as u32, high as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&img).unwrap();
    }
}
