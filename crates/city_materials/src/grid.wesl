// Das Raster von 64 Texeln je Meter, das Bauflächen und Möbel teilen (Notiz 0069).
const TEXELS: f32 = 64.0;
const TILE: i32 = 320;
const LAST_MIP: i32 = 5;
const NONE: i32 = -1;

// Fläche, auf der das Raster liegt: welche Achse fehlt, und wo sie steht.
struct Plane {
    axis: i32,
    depth: f32,
}

// Ebene zu einer Normalen im Raum der Textur.
fn plane_of(p: vec3<f32>, normal: vec3<f32>) -> Plane {
    // Der kleine Vorrang entscheidet Fasen von genau 45 Grad, sonst wechselt die Achse je Pixel.
    let n = abs(normal) * vec3(1.0, 1.04, 1.02);
    // Knapp über und unter der Fläche dasselbe Texel: Die feste Achse zählt nie mit.
    if n.x > n.y && n.x > n.z {
        return Plane(0, p.x);
    }
    if n.z > n.y {
        return Plane(2, p.z);
    }
    return Plane(1, p.y);
}

fn uv_on(plane: Plane, p: vec3<f32>) -> vec2<f32> {
    if plane.axis == 0 {
        return vec2(p.z, -p.y);
    }
    if plane.axis == 2 {
        return vec2(p.x, -p.y);
    }
    return p.xz;
}

// In der Ferne gröbere Texel statt Flimmern.
fn mip_of(texels_per_pixel: f32) -> i32 {
    return clamp(i32(floor(log2(max(texels_per_pixel * 0.75, 1.0)))), 0, LAST_MIP);
}

fn hash_with(cell: vec2<i32>, salt: i32, seed: i32) -> f32 {
    var n = (bitcast<u32>(cell.x) * 0x9E3779B1u) ^ (bitcast<u32>(cell.y) * 0x85EBCA77u)
        ^ (bitcast<u32>(salt + seed * 131) * 0xC2B2AE3Du);
    n = (n ^ (n >> 15u)) * 0x2C1B3C6Du;
    n = (n ^ (n >> 12u)) * 0x297A2D39u;
    return f32((n ^ (n >> 15u)) >> 8u) / 16777216.0;
}

fn wrap(cell: vec2<i32>, size: i32) -> vec2<i32> {
    return ((cell % size) + size) % size;
}

fn bayer(cell: vec2<i32>) -> f32 {
    let c = vec2<u32>(wrap(cell, 4));
    var table = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0,
    );
    return (table[c.y * 4u + c.x] / 16.0 - 0.47) * 0.45;
}

fn step_of(coarse: vec2<i32>, level: f32) -> i32 {
    return clamp(i32(round(level + bayer(coarse))), 0, 5);
}

// Modelle behalten ihre Farbe, nur in Stufen heller und dunkler.
fn shaded(color: vec3<f32>, coarse: vec2<i32>, level: f32, seed: i32) -> vec3<f32> {
    let grain = (hash_with(coarse, 3, seed) - 0.5) * 0.9;
    let steps = round((level + grain + bayer(coarse) * 0.5) * 2.0) * 0.5;
    return min(color * pow(0.72, -steps), vec3(1.0));
}

// Raumlicht (Notiz 0044) steckt als `emissive` im Material, mit dessen Grundfarbe verrechnet.
// Hier zählt die neue Farbe.
fn relit(emissive: vec4<f32>, before: vec3<f32>, now: vec3<f32>) -> vec4<f32> {
    let tint = select(vec3(1.0), now / max(before, vec3(0.001)), before > vec3(0.001));
    return vec4(emissive.rgb * tint, emissive.a);
}
