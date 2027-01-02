// Schichtmaterial (Notiz 0069) auf einem Mesh. Mit `BAKED` liest es fertige Texel aus dem
// Atlas, sonst rechnet es sie in jedem Bild (Modelle, Schrägen).
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
import super::grid::{TEXELS, NONE, plane_of, uv_on, mip_of, step_of, shaded, relit};
@if(FIELD)
import super::field::{Grid, field_at, field_column, field_light, field_side};
import super::layers::{params, look_at, FIRST_OVERLAY};

@group(constants::MATERIAL_BIND_GROUP) @binding(103) var palette: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var atlas: texture_2d_array<u32>;
@if(FIELD) {
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var field: texture_3d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var field_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var field_grids: texture_2d<f32>;
}

fn color_of(slot: i32, step: i32) -> vec3<f32> {
    return textureLoad(palette, vec2(step, i32(params.slots[slot].x)), 0).rgb;
}

// Licht an `p` für die Blickrichtung `n`, im Raum zur Spalte `u` der Lichttextur.
@if(FIELD)
fn field_of(u: f32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let column = field_column(u, textureDimensions(field_grids).x);
    let grid = Grid(
        textureLoad(field_grids, vec2(column, 0), 0),
        textureLoad(field_grids, vec2(column, 1), 0),
        textureLoad(field_grids, vec2(column, 2), 0),
    );
    let at = field_at(grid, p, n);
    let size = vec3<f32>(textureDimensions(field));
    var sum = vec3(0.0);
    for (var axis = 0; axis < 3; axis++) {
        // Gerade Flächen brauchen nur eine Richtung.
        let weight = n[axis] * n[axis];
        if weight > 0.001 {
            let uvw = (at + field_side(grid, axis, n[axis])) / size;
            sum += weight * field_light(textureSampleLevel(field, field_sampler, uvw, 0.0).rgb);
        }
    }
    return sum;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr = pbr_input_from_standard_material(in, is_front);
    let base_before = pbr.material.base_color.rgb;

    let p = (params.texture_from_world * vec4(in.world_position.xyz, 1.0)).xyz;
    let mip = mip_of(max(length(dpdx(p)), length(dpdy(p))) * TEXELS);

    @if(BAKED) {
        // Die Seiten liegen in einer Spalte untereinander.
        let height = i32(textureDimensions(atlas).y);
        let at = vec2<i32>(floor(in.uv_b));
        let page = at.y / height;
        let texel = vec2(at.x, at.y - page * height) >> vec2<u32>(u32(mip));
        let packed = i32(textureLoad(atlas, texel, page, mip).r);
        let slot = (packed >> 3u) & 15;
        let finish = params.slots[slot];
        let roughness = select(finish.y, finish.z, packed >= 128);
        if roughness >= 0.0 {
            pbr.material.perceptual_roughness = roughness;
        }
        pbr.material.base_color = vec4(color_of(slot, packed & 7), 1.0);
    }
    @if(!BAKED) {
        let plane = plane_of(p, (params.texture_from_world * vec4(in.world_normal, 0.0)).xyz);
        let coarse = vec2<i32>(floor(uv_on(plane, p) * TEXELS / f32(1 << u32(mip))));
        let look = look_at(coarse, mip, plane);
        if look.roughness >= 0.0 {
            pbr.material.perceptual_roughness = look.roughness;
        }
        if look.slot != NONE {
            if look.slot >= FIRST_OVERLAY {
                pbr.material.metallic = 0.0;
            }
            pbr.material.base_color = vec4(color_of(look.slot, step_of(coarse, look.level)), 1.0);
        } else {
            let color = shaded(base_before, coarse, look.level, params.counts.w);
            pbr.material.base_color = vec4(color, pbr.material.base_color.a);
        }
    }
    pbr.material.emissive = relit(pbr.material.emissive, base_before, pbr.material.base_color.rgb);
    @if(FIELD) {
        let light = field_of(in.uv.x, in.world_position.xyz, normalize(pbr.world_normal));
        pbr.material.emissive = vec4(pbr.material.emissive.rgb * light, pbr.material.emissive.a);
    }

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr);
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
