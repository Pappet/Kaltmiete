// Zeichnet nur die Tiefe der Bauflächen (Notiz 0069, Punkt 12).
struct View {
    clip_from_world: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

@vertex
fn vertex(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    var at = view.clip_from_world * vec4(position, 1.0);
    // Ein halbes Promille nach hinten: Die Fläche selbst rundet etwas anders und muss danach
    // noch davor liegen. Nah ist 1, fern ist 0.
    at.z *= 0.9995;
    return at;
}
