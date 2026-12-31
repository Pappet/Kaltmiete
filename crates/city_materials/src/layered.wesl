// Schichtmaterial (Notiz 0069): Stapel aus Grundtexturen, generische Auflagen und Quellen
// in der Umgebung. Alles rechnet auf einem festen Raster von 64 Texeln je Meter.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_functions::get_local_from_world,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

const TEXELS: f32 = 64.0;
const TILE: i32 = 320;
const NOISE: i32 = 512;
const LAST_MIP: i32 = 5;
const NONE: i32 = -1;

struct Layer {
    // Abtrag, Dicke, Feinheit, frei
    wear: vec4<f32>,
    // Textur, Rampe, Rampe der Fugen, 1 = bricht in Stücken
    look: vec4<i32>,
    // Größe eines Stücks in Texeln, Versatz jeder zweiten Reihe
    piece: vec4<i32>,
}

struct Overlay {
    // Anteil (negativ = haftet nicht), Helligkeit, Rauheit (negativ = bleibt), Feinheit
    amount: vec4<f32>,
    // Anteil bei Zustand 0, falls der Zustand erst an der Ecke steht
    aged: vec4<f32>,
    // Rampe, Verteilung (0 Flecken, 1 Läufer, 2 Risse)
    look: vec4<i32>,
}

struct Source {
    // Ecken in der Welt; w = Reichweite und Form (0 ringsum, 1 darunter, 2 darüber)
    lo: vec4<f32>,
    hi: vec4<f32>,
    // Wirkung je Auflage, dann Abtrag in `wear.x`
    effects_a: vec4<f32>,
    effects_b: vec4<f32>,
    wear: vec4<f32>,
}

struct Params {
    texture_from_world: mat4x4<f32>,
    world_from_texture: mat4x4<f32>,
    // Schichten, Auflagen, Quellen, Seed (negativ = Zustand und Seed stehen an den Ecken)
    counts: vec4<i32>,
    layers: array<Layer, 6>,
    overlays: array<Overlay, 8>,
    sources: array<Source, 24>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> params: Params;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var base_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var noise_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var palette: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var states: texture_2d<f32>;

// Fläche, auf der das Raster liegt: welche Achse fehlt, und wo sie steht.
struct Plane {
    axis: i32,
    depth: f32,
}

// Weniger feine Flecken, je gröber die Texel der Ferne sind. Sonst krisselt es dort.
var<private> calm: f32 = 1.0;
var<private> seed: i32 = 0;

fn hash(cell: vec2<i32>, salt: i32) -> f32 {
    var n = (bitcast<u32>(cell.x) * 0x9E3779B1u) ^ (bitcast<u32>(cell.y) * 0x85EBCA77u)
        ^ (bitcast<u32>(salt + seed * 131) * 0xC2B2AE3Du);
    n = (n ^ (n >> 15u)) * 0x2C1B3C6Du;
    n = (n ^ (n >> 12u)) * 0x297A2D39u;
    return f32((n ^ (n >> 15u)) >> 8u) / 16777216.0;
}

fn wrap(cell: vec2<i32>, size: i32) -> vec2<i32> {
    return ((cell % size) + size) % size;
}

fn noise(cell: vec2<i32>, salt: i32) -> vec4<f32> {
    let shift = vec2(salt * 37 + seed * 89, salt * 91 + seed * 53);
    return textureLoad(noise_texture, wrap(cell + shift, NOISE), 0);
}

// Mischt zwei gleichverteilte Werte so, dass das Ergebnis wieder gleichverteilt ist: Ein
// Anteil von 0,3 trifft dann 30 % der Fläche, egal wie fein die Mischung ist.
fn blend(a: f32, b: f32, share: f32) -> f32 {
    let t = mix(a, b, share);
    let small = min(share, 1.0 - share);
    let large = 1.0 - small;
    if small < 0.001 {
        return t;
    }
    if t < small {
        return t * t / (2.0 * small * large);
    }
    if t > large {
        return 1.0 - (1.0 - t) * (1.0 - t) / (2.0 * small * large);
    }
    return (t - small * 0.5) / large;
}

fn patches(cell: vec2<i32>, coarse_salt: i32, fine_salt: i32, fineness: f32) -> f32 {
    return blend(wide(cell, coarse_salt), noise(cell, fine_salt).g, fineness * calm);
}

// Grobe Flecken ohne sichtbare Wiederholung: Die Rauschtextur kachelt alle 8 m, das zweite,
// dreimal so große Feld aus ihr erst alle 24 m.
fn wide(cell: vec2<i32>, salt: i32) -> f32 {
    let slow = vec2<i32>(floor(vec2<f32>(cell) / 3.0));
    return blend(noise(cell, salt).r, noise(slow, salt + 71).r, 0.45);
}

// Mitte eines Texels in der Welt.
fn world_of(cell: vec2<i32>, plane: Plane) -> vec3<f32> {
    let uv = (vec2<f32>(cell) + 0.5) / TEXELS;
    var p = vec3(uv.x, plane.depth, uv.y);
    if plane.axis == 0 {
        p = vec3(plane.depth, -uv.y, uv.x);
    } else if plane.axis == 2 {
        p = vec3(uv.x, -uv.y, plane.depth);
    }
    return (params.world_from_texture * vec4(p, 1.0)).xyz;
}

// Wie stark eine Quelle an diesem Punkt wirkt, 0..1.
fn reach_of(source: Source, p: vec3<f32>) -> f32 {
    let gap = max(max(source.lo.xyz - p, p - source.hi.xyz), vec3(0.0));
    let reach = source.lo.w;
    if source.hi.w < 0.5 {
        return clamp(1.0 - length(gap) / reach, 0.0, 1.0);
    }
    var along = source.lo.y - p.y;
    if source.hi.w > 1.5 {
        along = p.y - source.hi.y;
    }
    if along < -0.02 {
        return 0.0;
    }
    let side = clamp(1.0 - length(gap.xz) / 0.12, 0.0, 1.0);
    return clamp(1.0 - along / reach, 0.0, 1.0) * side;
}

fn wear_at(p: vec3<f32>) -> f32 {
    var sum = 0.0;
    for (var i = 0; i < params.counts.z; i++) {
        let w = params.sources[i].wear.x;
        if w > 0.0 {
            sum += w * reach_of(params.sources[i], p);
        }
    }
    return sum;
}

// Oberste Schicht, die an diesem Texel noch da ist.
fn top_layer(cell: vec2<i32>, plane: Plane) -> i32 {
    var extra = wear_at(world_of(cell, plane));
    for (var i = 1; i < params.counts.x; i++) {
        let layer = params.layers[i];
        var limit = 0.0;
        var add = extra;
        if layer.look.w == 1 {
            // Das ganze Stück entscheidet gemeinsam, an seiner Mitte.
            let size = layer.piece.xy;
            let row = i32(floor(f32(cell.y) / f32(size.y)));
            let shift = vec2(abs(row % 2) * layer.piece.z, 0);
            let index = vec2<i32>(floor(vec2<f32>(cell + shift) / vec2<f32>(size)));
            let middle = index * size + size / 2 - shift;
            limit = blend(wide(middle, 0), hash(index, 5), layer.wear.z);
            add = wear_at(world_of(middle, plane));
        } else {
            limit = patches(cell, 0, i, layer.wear.z);
        }
        if layer.wear.x + add > 0.0 && layer.wear.x + add >= limit {
            return i - 1;
        }
    }
    return params.counts.x - 1;
}

fn thickness(index: i32) -> f32 {
    return params.layers[max(index, 0)].wear.y;
}

// Licht von links oben: Kanten dicker Schichten leuchten, was darunter liegt, hat Schatten.
fn edge_shade(here: i32, neighbour: i32, lit: f32, dark: f32) -> f32 {
    if neighbour > here {
        return -dark * (0.35 + thickness(neighbour) * 0.65 + thickness(here + 1) * 0.35);
    }
    if neighbour < here {
        return lit * (0.4 + thickness(here) * 0.6);
    }
    return 0.0;
}

fn effect(source: Source, index: i32) -> f32 {
    if index < 4 {
        return source.effects_a[index];
    }
    return source.effects_b[index - 4];
}

fn bayer(cell: vec2<i32>) -> f32 {
    let c = vec2<u32>(wrap(cell, 4));
    var table = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    );
    return (table[c.y * 4u + c.x] / 16.0 - 0.47) * 0.45;
}

fn color_of(ramp: i32, level: f32) -> vec3<f32> {
    let step = clamp(i32(round(level)), 0, 5);
    return textureLoad(palette, vec2(step, ramp), 0).rgb;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr = pbr_input_from_standard_material(in, is_front);
    let base_before = pbr.material.base_color.rgb;

    var texture_from_world = params.texture_from_world;
    seed = params.counts.w;
    var decay = 0.0;
    if seed < 0 {
        texture_from_world = get_local_from_world(in.instance_index);
        seed = 0;
        @if(VERTEX_UVS_B) {
            let owner = vec2<i32>(round(in.uv_b));
            seed = owner.x + owner.y * 211 + 1;
            decay = 1.0 - textureLoad(states, owner, 0).r;
            // Wie `aged` in Rust.
            decay *= decay;
        }
    }

    let p = (texture_from_world * vec4(in.world_position.xyz, 1.0)).xyz;
    // Der kleine Vorrang entscheidet Fasen von genau 45 Grad, sonst wechselt die Achse je Pixel.
    let n = abs((texture_from_world * vec4(in.world_normal, 0.0)).xyz)
        * vec3(1.0, 1.04, 1.02);
    let texels_per_pixel = max(length(dpdx(p)), length(dpdy(p))) * TEXELS;
    // Knapp über und unter der Fläche dasselbe Texel: Die feste Achse zählt nie mit.
    var plane = Plane(1, p.y);
    var uv = p.xz;
    if n.x > n.y && n.x > n.z {
        plane = Plane(0, p.x);
        uv = vec2(p.z, -p.y);
    } else if n.z > n.y {
        plane = Plane(2, p.z);
        uv = vec2(p.x, -p.y);
    }

    // In der Ferne gröbere Texel statt Flimmern.
    let mip = clamp(i32(floor(log2(max(texels_per_pixel * 0.75, 1.0)))), 0, LAST_MIP);
    calm = 1.0 - 0.2 * f32(mip);
    let step = 1 << u32(mip);
    let coarse = vec2<i32>(floor(uv * TEXELS / f32(step)));
    let cell = coarse * step + step / 2;
    let point = world_of(cell, plane);

    var level = 0.0;
    var ramp = NONE;
    let stacked = params.counts.x > 0;
    if stacked {
        let top = top_layer(cell, plane);
        let look = params.layers[top].look;
        let base = textureLoad(base_textures, wrap(coarse, TILE >> u32(mip)), look.x, mip).rg;
        level = base.r * 5.0;
        ramp = look.y;
        if base.g > 0.5 && look.z != NONE {
            ramp = look.z;
        }
        if mip < 3 {
            level += edge_shade(top, top_layer(cell - vec2(0, step), plane), 1.4, 2.4);
            level += edge_shade(top, top_layer(cell - vec2(step, 0), plane), 0.6, 1.1);
        }
    }

    if !stacked && params.layers[0].wear.x > 0.0 {
        let look = params.layers[0].look;
        let at = select(coarse, coarse.yx, look.y == 1 && plane.axis != 1);
        let base = textureLoad(base_textures, wrap(at, TILE >> u32(mip)), look.x, mip).r;
        level = (base * 5.0 - 2.6) * params.layers[0].wear.x;
    }

    for (var i = 0; i < params.counts.y; i++) {
        let overlay = params.overlays[i];
        var amount = mix(overlay.amount.x, overlay.aged.x, decay);
        if amount < 0.0 {
            continue;
        }
        for (var s = 0; s < params.counts.z; s++) {
            let e = effect(params.sources[s], i);
            if e > 0.0 {
                amount += e * reach_of(params.sources[s], point);
            }
        }
        if amount <= 0.0 {
            continue;
        }
        var limit = 0.0;
        if overlay.look.y == 0 {
            limit = patches(cell, 11 + i, 23 + i, overlay.amount.w);
        } else if overlay.look.y == 1 {
            // Waagerecht gibt es keine Läufer, dort werden es Flecken.
            let drops = select(noise(cell, 11 + i).b, noise(cell, 11 + i).g, plane.axis == 1);
            limit = blend(drops, noise(cell, 23 + i).r, 0.35);
        } else {
            limit = noise(cell, 0).a;
            if limit > 0.998 || mip > 1 {
                continue;
            }
        }
        if amount < limit {
            continue;
        }
        if overlay.look.x != NONE {
            ramp = overlay.look.x;
            level = 1.3 + (hash(coarse, 40 + i) - 0.35) * 3.6;
        } else {
            level += overlay.amount.y;
            if amount * 0.6 >= limit {
                level += overlay.amount.y * 0.7;
            }
        }
        if overlay.amount.z >= 0.0 {
            pbr.material.perceptual_roughness = overlay.amount.z;
            if overlay.look.x != NONE {
                pbr.material.metallic = 0.0;
            }
        }
    }

    if ramp != NONE {
        pbr.material.base_color = vec4(color_of(ramp, level + bayer(coarse)), 1.0);
    } else {
        // Modelle behalten ihre Farbe, nur in Stufen heller und dunkler.
        let grain = (hash(coarse, 3) - 0.5) * 0.9;
        let steps = round((level + grain + bayer(coarse) * 0.5) * 2.0) * 0.5;
        let shaded = pbr.material.base_color.rgb * pow(0.72, -steps);
        pbr.material.base_color = vec4(min(shaded, vec3(1.0)), pbr.material.base_color.a);
    }

    // Raumlicht (Notiz 0044) steckt als `emissive` im Material, mit dessen Grundfarbe
    // verrechnet. Hier zählt die Farbe der Schicht.
    let tint = select(
        vec3(1.0),
        pbr.material.base_color.rgb / max(base_before, vec3(0.001)),
        base_before > vec3(0.001),
    );
    pbr.material.emissive = vec4(pbr.material.emissive.rgb * tint, pbr.material.emissive.a);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr);
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
