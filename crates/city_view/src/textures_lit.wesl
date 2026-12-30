import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // Raumlicht (`emissive_texture` über UV0) mit der Albedo-Textur (`base_color` über UV1)
    // multiplizieren, damit Pixeltexturen auch im Schatten und in Innenräumen sichtbar bleiben.
    pbr_input.material.emissive = vec4<f32>(
        pbr_input.material.emissive.rgb * pbr_input.material.base_color.rgb,
        pbr_input.material.emissive.a,
    );

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
