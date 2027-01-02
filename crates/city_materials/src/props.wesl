// Zustand auf Möbeln und Türen (Notiz 0069, Punkt 10): Auflagen und Maserung über der Farbe
// des Modells. Welche Flecken wann erscheinen, steht fertig in `spots`, je Auflage ein Kanal.
// Mit BINDLESS liegen alle Materialien in gemeinsamen Feldern, und Bevy zeichnet sie gebündelt.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_bindings::mesh,
    mesh_functions::get_local_from_world,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
@if(BINDLESS)
import bevy_render::bindless::{bindless_textures_2d, bindless_textures_2d_array};
@if(BINDLESS && FIELD)
import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_3d};
@if(FIELD)
import super::field::{Grid, field_at, field_column, field_light, field_side};
import super::grid::{
    TEXELS, TILE, NONE, plane_of, uv_on, mip_of, hash_with, wrap, step_of, shaded, relit,
};

// Breite von `spots`, wie `SPOTS` in Rust.
const SPOTS: i32 = 1024;

struct Overlay {
    // Anteil bei Zustand 1 und 0, Helligkeit, Rauheit (negativ = bleibt)
    amount: vec4<f32>,
    // Rampe, Nummer der Auflage
    look: vec4<i32>,
}

struct Prop {
    // Textur, hochkant, Anzahl der Auflagen
    look: vec4<i32>,
    // Stärke der Textur
    strength: vec4<f32>,
    overlays: array<Overlay, 8>,
}

@if(BINDLESS) {
struct Indices {
    prop: u32,
    base: u32,
    spots: u32,
    palette: u32,
    states: u32,
    field: u32,
    field_sampler: u32,
    field_grids: u32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> indices: array<Indices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> props: array<Prop>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> prop: Prop;
@group(constants::MATERIAL_BIND_GROUP) @binding(51) var base_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(52) var spots: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(53) var palette: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(54) var states: texture_2d<f32>;
@if(FIELD)
@group(constants::MATERIAL_BIND_GROUP) @binding(55) var field: texture_3d<f32>;
@if(FIELD)
@group(constants::MATERIAL_BIND_GROUP) @binding(56) var field_sampler: sampler;
@if(FIELD)
@group(constants::MATERIAL_BIND_GROUP) @binding(57) var field_grids: texture_2d<f32>;
}

var<private> slot: u32;

fn look_of() -> vec4<i32> {
    @if(BINDLESS)
    return props[indices[slot].prop].look;
    @else
    return prop.look;
}

fn strength_of() -> f32 {
    @if(BINDLESS)
    return props[indices[slot].prop].strength.x;
    @else
    return prop.strength.x;
}

fn overlay_of(i: i32) -> Overlay {
    @if(BINDLESS)
    return props[indices[slot].prop].overlays[i];
    @else
    return prop.overlays[i];
}

fn base_at(at: vec2<i32>, layer: i32, mip: i32) -> f32 {
    @if(BINDLESS)
    return textureLoad(bindless_textures_2d_array[indices[slot].base], at, layer, mip).r;
    @else
    return textureLoad(base_textures, at, layer, mip).r;
}

fn spots_at(at: vec2<i32>, layer: i32, mip: i32) -> vec4<f32> {
    @if(BINDLESS)
    return textureLoad(bindless_textures_2d_array[indices[slot].spots], at, layer, mip);
    @else
    return textureLoad(spots, at, layer, mip);
}

fn color_of(ramp: i32, step: i32) -> vec3<f32> {
    @if(BINDLESS)
    return textureLoad(bindless_textures_2d[indices[slot].palette], vec2(step, ramp), 0).rgb;
    @else
    return textureLoad(palette, vec2(step, ramp), 0).rgb;
}

fn state_of(owner: vec2<i32>) -> f32 {
    @if(BINDLESS)
    return textureLoad(bindless_textures_2d[indices[slot].states], owner, 0).r;
    @else
    return textureLoad(states, owner, 0).r;
}

@if(FIELD) {
fn field_width() -> u32 {
    @if(BINDLESS)
    return textureDimensions(bindless_textures_2d[indices[slot].field_grids]).x;
    @else
    return textureDimensions(field_grids).x;
}

fn field_size() -> vec3<u32> {
    @if(BINDLESS)
    return textureDimensions(bindless_textures_3d[indices[slot].field]);
    @else
    return textureDimensions(field);
}

fn field_grid(column: i32, row: i32) -> vec4<f32> {
    @if(BINDLESS)
    return textureLoad(bindless_textures_2d[indices[slot].field_grids], vec2(column, row), 0);
    @else
    return textureLoad(field_grids, vec2(column, row), 0);
}

fn field_texel(uvw: vec3<f32>) -> vec3<f32> {
    @if(BINDLESS)
    return textureSampleLevel(
        bindless_textures_3d[indices[slot].field],
        bindless_samplers_filtering[indices[slot].field_sampler],
        uvw,
        0.0,
    ).rgb;
    @else
    return textureSampleLevel(field, field_sampler, uvw, 0.0).rgb;
}

// Wie in `layered.wesl`.
fn field_of(u: f32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let column = field_column(u, field_width());
    let grid = Grid(
        field_grid(column, 0),
        field_grid(column, 1),
        field_grid(column, 2),
    );
    let at = field_at(grid, p, n);
    let size = vec3<f32>(field_size());
    var sum = vec3(0.0);
    for (var axis = 0; axis < 3; axis++) {
        // Gerade Flächen brauchen nur eine Richtung.
        let weight = n[axis] * n[axis];
        if weight > 0.001 {
            let uvw = (at + field_side(grid, axis, n[axis])) / size;
            sum += weight * field_light(field_texel(uvw));
        }
    }
    return sum;
}
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
    var pbr = pbr_input_from_standard_material(in, is_front);
    let base_before = pbr.material.base_color.rgb;

    let texture_from_world = get_local_from_world(in.instance_index);
    let p = (texture_from_world * vec4(in.world_position.xyz, 1.0)).xyz;
    let mip = mip_of(max(length(dpdx(p)), length(dpdy(p))) * TEXELS);
    let look = look_of();

    // Bleibt sauber, etwa Waren und Leuchtendes.
    if look.x != NONE || look.z > 0 {
        let plane = plane_of(p, (texture_from_world * vec4(in.world_normal, 0.0)).xyz);
        let coarse = vec2<i32>(floor(uv_on(plane, p) * TEXELS / f32(1 << u32(mip))));

        var seed = 0;
        var decay = 0.0;
        @if(VERTEX_UVS_B) {
            let owner = vec2<i32>(round(in.uv_b));
            seed = owner.x + owner.y * 211 + 1;
            // Wie `aged` in Rust.
            decay = 1.0 - state_of(owner);
            decay *= decay;
        }

        var level = 0.0;
        if look.x != NONE {
            let at = select(coarse, coarse.yx, look.y == 1 && plane.axis != 1);
            level = (base_at(wrap(at, TILE >> u32(mip)), look.x, mip) * 5.0 - 2.6) * strength_of();
        }

        var ramp = NONE;
        var page = NONE;
        var limits = vec4(1.0);
        let shift = vec2(seed * 89, seed * 53) >> vec2<u32>(u32(mip));
        for (var i = 0; i < look.z; i++) {
            let overlay = overlay_of(i);
            let amount = mix(overlay.amount.x, overlay.amount.y, decay);
            if amount <= 0.0 {
                continue;
            }
            let index = overlay.look.y;
            if index / 4 != page {
                page = index / 4;
                limits = spots_at(wrap(coarse + shift, SPOTS >> u32(mip)), page, mip);
            }
            // 1 heißt: hier nie.
            let limit = limits[index % 4];
            if amount < limit || limit > 0.998 {
                continue;
            }
            if overlay.look.x != NONE {
                ramp = overlay.look.x;
                level = 1.3 + (hash_with(coarse, 40 + index, seed) - 0.35) * 3.6;
            } else {
                level += overlay.amount.z * select(1.0, 1.7, amount * 0.6 >= limit);
            }
            if overlay.amount.w >= 0.0 {
                pbr.material.perceptual_roughness = overlay.amount.w;
            }
        }

        if ramp != NONE {
            pbr.material.metallic = 0.0;
            pbr.material.base_color = vec4(color_of(ramp, step_of(coarse, level)), 1.0);
        } else {
            let color = shaded(base_before, coarse, level, seed);
            pbr.material.base_color = vec4(color, pbr.material.base_color.a);
        }
        pbr.material.emissive =
            relit(pbr.material.emissive, base_before, pbr.material.base_color.rgb);
    }
    @if(FIELD) {
        let light = field_of(in.uv.x, in.world_position.xyz, normalize(pbr.world_normal));
        pbr.material.emissive = vec4(pbr.material.emissive.rgb * light, pbr.material.emissive.a);
    }

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr);
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
