// Lichtfeld (Notiz 0101): wo in der 3D-Textur das Licht an einer Stelle steht. Jeder Raum hat
// darin ein eigenes Gitter, sechs Richtungen übereinander. Aufbau wie `LightField` in Rust.

// Hellster Wert der Textur. Sie speichert die Wurzel, damit dunkle Stellen nicht stufig werden.
const FIELD_MAX: f32 = 4.0;
// So weit vor der Fläche wird gelesen.
const FIELD_LIFT: f32 = 0.06;

struct Grid {
    // Erster Messpunkt in der Welt, Abstand
    origin: vec4<f32>,
    // Erstes Texel
    first: vec4<f32>,
    // Messpunkte je Achse der Welt
    size: vec4<f32>,
}

// Spalte des Raums aus der UV der Lichttextur; `width` ist die Zahl der Räume.
fn field_column(u: f32, width: u32) -> i32 {
    return clamp(i32(floor(u * f32(width))), 0, i32(width) - 1);
}

// Stelle für die Blickrichtung 0 (nach −X) in Texeln. Sie bleibt im Gitter des Raums, damit
// der Filter nie in das eines anderen greift.
fn field_at(grid: Grid, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let at = (p + n * FIELD_LIFT - grid.origin.xyz) / grid.origin.w;
    let inside = clamp(at, vec3(0.0), grid.size.xyz - 1.0) + 0.5;
    return grid.first.xyz + inside.xzy;
}

// Versatz zur Richtung ±`axis`.
fn field_side(grid: Grid, axis: i32, n: f32) -> vec3<f32> {
    return vec3(0.0, 0.0, f32(axis * 2 + select(0, 1, n > 0.0)) * grid.size.y);
}

fn field_light(stored: vec3<f32>) -> vec3<f32> {
    return stored * stored * FIELD_MAX;
}
