// Schichtmaterial (Notiz 0069) auf einem Mesh. Mit `BAKED` liest es fertige Texel aus dem
// Atlas, sonst rechnet es sie in jedem Bild (Modelle, Schrägen).
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_functions::get_local_from_world,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
import super::layers::{
    params, own, Plane, Look, look_at, step_of, hash, bayer, TEXELS, LAST_MIP, FIRST_OVERLAY, NONE, WET,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(103) var palette: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var states: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var atlas: texture_2d_array<u32>;

fn color_of(slot: i32, step: i32) -> vec3<f32> {
    return textureLoad(palette, vec2(step, i32(params.slots[slot].x)), 0).rgb;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr = pbr_input_from_standard_material(in, is_front);
    let base_before = pbr.material.base_color.rgb;

    var texture_from_world = params.texture_from_world;
    if params.counts.w < 0 {
        // Geteiltes Material: Zustand und Seed stehen an den Ecken.
        texture_from_world = get_local_from_world(in.instance_index);
        @if(VERTEX_UVS_B) {
            let owner = vec2<i32>(round(in.uv_b));
            own(owner.x + owner.y * 211 + 1, 1.0 - textureLoad(states, owner, 0).r);
        }
    }

    let p = (texture_from_world * vec4(in.world_position.xyz, 1.0)).xyz;
    let texels_per_pixel = max(length(dpdx(p)), length(dpdy(p))) * TEXELS;
    // In der Ferne gröbere Texel statt Flimmern.
    let mip = clamp(i32(floor(log2(max(texels_per_pixel * 0.75, 1.0)))), 0, LAST_MIP);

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
        // Der kleine Vorrang entscheidet Fasen von genau 45 Grad, sonst wechselt die Achse je
        // Pixel.
        let n = abs((texture_from_world * vec4(in.world_normal, 0.0)).xyz)
            * vec3(1.0, 1.04, 1.02);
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
        let coarse = vec2<i32>(floor(uv * TEXELS / f32(1 << u32(mip))));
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
            // Modelle behalten ihre Farbe, nur in Stufen heller und dunkler.
            let grain = (hash(coarse, 3) - 0.5) * 0.9;
            let steps = round((look.level + grain + bayer(coarse) * 0.5) * 2.0) * 0.5;
            let shaded = pbr.material.base_color.rgb * pow(0.72, -steps);
            pbr.material.base_color = vec4(min(shaded, vec3(1.0)), pbr.material.base_color.a);
        }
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
