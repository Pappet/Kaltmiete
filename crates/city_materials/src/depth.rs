//! Tiefe der Wände und Böden vorab (Notiz 0069, Punkt 12).
//!
//! Bevy zeichnet Undurchsichtiges nicht von vorn nach hinten. Im Treppenhaus rechnete die
//! Grafikkarte deshalb jeden Bildpunkt fast dreimal: Räume und Möbel hinter der Wand, dann die
//! Wand. Steht deren Tiefe schon da, verwirft sie das Verdeckte ungerechnet.
//!
//! Anders als Bevys `DepthPrepass` zeichnet das hier nur die Bauflächen, in einem Puffer und
//! ohne Kopie der Tiefentextur.

use std::ops::Range;

use bevy::{
    asset::{embedded_asset, load_embedded_asset},
    camera::visibility::{RenderLayers, VisibilitySystems},
    core_pipeline::{Core3d, Core3dSystems},
    mesh::VertexBufferLayout,
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp, RenderStartup,
        camera::ExtractedCamera,
        diagnostic::RecordDiagnostics,
        render_resource::{binding_types::uniform_buffer, *},
        renderer::{RenderContext, RenderDevice, ViewQuery},
        view::{ViewDepthStencilTexture, ViewUniform, ViewUniformOffset, ViewUniforms},
    },
};

/// Dreiecke aller Bauflächen in der Welt, und welche davon gerade zu sehen sind.
#[derive(Resource, Default)]
pub struct Walls {
    corners: Vec<[f32; 3]>,
    parts: Vec<(Entity, Range<u32>)>,
    shown: Vec<Range<u32>>,
}

impl Walls {
    /// Nimmt ein Mesh auf, das sich nicht mehr bewegt.
    pub(crate) fn add(&mut self, entity: Entity, mesh: &Mesh, place: &GlobalTransform) {
        let positions = mesh.try_attribute(Mesh::ATTRIBUTE_POSITION).ok();
        let positions = positions.and_then(|p| p.as_float3());
        let (Some(positions), Ok(indices)) = (positions, mesh.try_indices()) else {
            return;
        };
        let start = self.corners.len() as u32;
        let at = |i: usize| place.transform_point(positions[i].into()).to_array();
        self.corners.extend(indices.iter().map(at));
        self.parts.push((entity, start..self.corners.len() as u32));
    }

    /// Ecken der Dreiecke einer Baufläche in der Welt, in der Reihenfolge ihres Meshs.
    pub fn corners(&self, entity: Entity) -> Option<&[[f32; 3]]> {
        let (_, part) = self.parts.iter().find(|(e, _)| *e == entity)?;
        self.corners.get(part.start as usize..part.end as usize)
    }

    fn show(&mut self, visible: impl Fn(Entity) -> bool) {
        self.shown.clear();
        for (entity, part) in &self.parts {
            if !visible(*entity) {
                continue;
            }
            match self.shown.last_mut() {
                Some(last) if last.end == part.start => last.end = part.end,
                _ => self.shown.push(part.clone()),
            }
        }
    }
}

#[derive(Resource)]
struct DepthPipeline {
    layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
}

#[derive(Resource, Default)]
struct RenderWalls {
    corners: Option<Buffer>,
    shown: Vec<Range<u32>>,
}

pub(crate) fn build(app: &mut App) {
    embedded_asset!(app, "depth.wesl");
    app.init_resource::<Walls>().add_systems(
        PostUpdate,
        show.after(VisibilitySystems::VisibilityPropagate),
    );
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .init_resource::<RenderWalls>()
        .init_resource::<SpecializedRenderPipelines<DepthPipeline>>()
        .add_systems(RenderStartup, init)
        .add_systems(ExtractSchedule, extract)
        .add_systems(
            Core3d,
            draw.after(Core3dSystems::Prepass)
                .before(Core3dSystems::MainPass),
        );
}

/// Was der Schnitt ausblendet, verdeckt auch nichts.
fn show(mut walls: ResMut<Walls>, parts: Query<(&InheritedVisibility, Option<&RenderLayers>)>) {
    if walls.parts.is_empty() {
        return;
    }
    walls.show(|entity| {
        parts.get(entity).is_ok_and(|(visible, layers)| {
            visible.get() && layers.is_none_or(|l| l.intersects(&RenderLayers::default()))
        })
    });
}

fn init(mut commands: Commands, assets: Res<AssetServer>) {
    commands.insert_resource(DepthPipeline {
        layout: BindGroupLayoutDescriptor::new(
            "wände_tiefe",
            &BindGroupLayoutEntries::single(
                ShaderStages::VERTEX,
                uniform_buffer::<ViewUniform>(true),
            ),
        ),
        shader: load_embedded_asset!(assets.as_ref(), "depth.wesl"),
    });
}

fn extract(
    walls: Extract<Option<Res<Walls>>>,
    mut render: ResMut<RenderWalls>,
    device: Res<RenderDevice>,
) {
    let Some(walls) = walls.as_ref() else { return };
    if render.corners.is_none() && !walls.corners.is_empty() {
        let bytes: Vec<u8> = walls
            .corners
            .iter()
            .flatten()
            .flat_map(|c| c.to_ne_bytes())
            .collect();
        render.corners = Some(device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("wände_tiefe"),
            contents: &bytes,
            usage: BufferUsages::VERTEX,
        }));
    }
    render.shown.clone_from(&walls.shown);
}

impl SpecializedRenderPipeline for DepthPipeline {
    type Key = (u32, TextureFormat);

    fn specialize(&self, (samples, format): Self::Key) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("wände_tiefe".into()),
            layout: vec![self.layout.clone()],
            vertex: VertexState {
                shader: self.shader.clone(),
                entry_point: Some("vertex".into()),
                buffers: vec![VertexBufferLayout::from_vertex_formats(
                    VertexStepMode::Vertex,
                    [VertexFormat::Float32x3],
                )],
                ..default()
            },
            // Wie die Wände selbst: Rückseiten verdecken nichts.
            primitive: PrimitiveState {
                cull_mode: Some(Face::Back),
                ..default()
            },
            depth_stencil: Some(DepthStencilState {
                format,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: default(),
                bias: default(),
            }),
            multisample: MultisampleState {
                count: samples,
                ..default()
            },
            ..default()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw(
    view: ViewQuery<(
        &ExtractedCamera,
        &ViewDepthStencilTexture,
        &ViewUniformOffset,
    )>,
    walls: Res<RenderWalls>,
    pipeline: Res<DepthPipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<DepthPipeline>>,
    cache: Res<PipelineCache>,
    views: Res<ViewUniforms>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (camera, depth, offset) = view.into_inner();
    let (Some(corners), Some(uniforms)) = (&walls.corners, views.uniforms.binding()) else {
        return;
    };
    let key = (depth.texture().sample_count(), depth.texture().format());
    let id = pipelines.specialize(&cache, &pipeline, key);
    let Some(ready) = cache.get_render_pipeline(id) else {
        return;
    };
    let group = device.create_bind_group(
        "wände_tiefe",
        &cache.get_bind_group_layout(&pipeline.layout),
        &BindGroupEntries::single(uniforms),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("wände_tiefe"),
        depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
        ..default()
    });
    let span = diagnostics.pass_span(&mut pass, "walls_depth");
    if let Some(viewport) = &camera.viewport {
        pass.set_camera_viewport(viewport);
    }
    pass.set_render_pipeline(ready);
    pass.set_bind_group(0, &group, &[offset.offset]);
    pass.set_vertex_buffer(0, corners.slice(..));
    for part in &walls.shown {
        pass.draw(part.clone(), 0..1);
    }
    span.end(&mut pass);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Was verborgen ist, fehlt; was hintereinander liegt, wird in einem Zug gezeichnet.
    #[test]
    fn only_shown_walls_hide_what_is_behind() {
        let mut world = World::new();
        let [a, b, c] = [(); 3].map(|()| world.spawn_empty().id());
        let mut walls = Walls::default();
        let cube = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
        for (entity, x) in [(a, 0.0), (b, 5.0), (c, 10.0)] {
            walls.add(entity, &cube, &GlobalTransform::from_xyz(x, 0.0, 0.0));
        }
        assert_eq!(walls.corners.len(), 108);
        assert!(
            walls.corners[36..72]
                .iter()
                .all(|p| (4.5..=5.5).contains(&p[0]))
        );
        walls.show(|_| true);
        assert_eq!(walls.shown, vec![0..108; 1]);
        walls.show(|entity| entity != b);
        assert_eq!(walls.shown, [0..36, 72..108]);
    }
}
