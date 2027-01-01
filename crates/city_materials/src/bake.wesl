// Rechnet Bauflächen in den Atlas (Notiz 0069, Punkt 11): ein Rechteck je Fläche und Stufe,
// ein Byte je Texel. Gelesen wird es in `layered.wesl`.
import super::grid::{Plane, step_of};
import super::layers::{look_at, pack};

struct Job {
    // Ecke und Größe auf der Seite, in Texeln der Stufe
    area: vec4<i32>,
    // Texel der Welt an der Ecke in dieser Stufe, Achse, Stufe
    cell: vec4<i32>,
    // Breite und Höhe der Seite in dieser Stufe, Tiefe der Fläche
    page: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(110) var<storage, read> jobs: array<Job>;

struct Corner {
    @builtin(position) at: vec4<f32>,
    @location(0) @interpolate(flat) job: u32,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) which: u32) -> Corner {
    let job = jobs[which];
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 0.0),
        vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0),
    );
    let texel = vec2<f32>(job.area.xy) + corners[index] * vec2<f32>(job.area.zw);
    let at = texel / job.page.xy * 2.0 - 1.0;
    return Corner(vec4(at.x, -at.y, 0.0, 1.0), which);
}

@fragment
fn fragment(in: Corner) -> @location(0) u32 {
    let job = jobs[in.job];
    let coarse = vec2<i32>(floor(in.at.xy)) - job.area.xy + job.cell.xy;
    let look = look_at(coarse, job.cell.w, Plane(job.cell.z, job.page.z));
    return pack(look, step_of(coarse, look.level));
}
