//! Rechnet Bauflächen auf der Grafikkarte in den Atlas ([`crate::atlas`]), mit denselben
//! Formeln wie der Shader der Materialien (`layers.wesl`).

use bevy::{
    asset::{embedded_asset, load_embedded_asset},
    core_pipeline::schedule::camera_driver,
    prelude::*,
    render::{
        Extract, ExtractSchedule, MainWorld, RenderApp, RenderStartup,
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{
                storage_buffer_read_only, texture_2d, texture_2d_array, uniform_buffer,
            },
            *,
        },
        renderer::{RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue},
        texture::GpuImage,
    },
    shader::ShaderDefVal,
};

use crate::{
    Materials, Params,
    atlas::{MIPS, Pages, Rect, WIDTH},
};

/// So viele Texel höchstens je Auftrag an die Grafikkarte. Zu lange Aufträge bricht mancher
/// Treiber ab.
const BATCH: i64 = 24_000_000;

/// Ein Mesh, dessen Rechtecke neu zu rechnen sind.
#[derive(Clone, Debug)]
pub(crate) struct Order {
    pub params: Params,
    pub rects: Vec<Rect>,
}

/// Aufbau wie `Job` in `bake.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, Default)]
struct Job {
    /// Ecke und Größe auf der Seite, in Texeln der Stufe.
    area: IVec4,
    /// Texel der Welt an der Ecke in dieser Stufe, dann Achse und Stufe.
    cell: IVec4,
    /// Breite und Höhe der Seite in dieser Stufe, dann die Tiefe der Fläche.
    page: Vec4,
}

/// Offene Aufträge; sie warten, bis Shader und Texturen da sind.
#[derive(Resource, Default)]
struct Orders {
    open: Vec<Order>,
    pages: Pages,
}

#[derive(Resource)]
struct BakePipeline {
    layout: BindGroupLayoutDescriptor,
    id: CachedRenderPipelineId,
}

#[derive(Resource, Clone)]
struct Textures {
    base: Handle<Image>,
    noise: Handle<Image>,
    atlas: Handle<Image>,
}

pub(crate) fn build(app: &mut App) {
    embedded_asset!(app, "bake.wesl");
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .init_resource::<Orders>()
        .add_systems(RenderStartup, init)
        .add_systems(ExtractSchedule, (extract_textures, extract_orders))
        .add_systems(
            RenderGraph,
            bake.in_set(RenderGraphSystems::Render)
                .before(camera_driver),
        );
}

fn init(mut commands: Commands, assets: Res<AssetServer>, cache: Res<PipelineCache>) {
    let layout = BindGroupLayoutDescriptor::new(
        "schichten_vorab",
        &BindGroupLayoutEntries::with_indices(
            ShaderStages::FRAGMENT,
            (
                (100, uniform_buffer::<Params>(true)),
                (
                    101,
                    texture_2d_array(TextureSampleType::Float { filterable: false }),
                ),
                (
                    102,
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
                (
                    110,
                    storage_buffer_read_only::<Vec<Job>>(false)
                        .visibility(ShaderStages::VERTEX_FRAGMENT),
                ),
            ),
        ),
    );
    let shader = load_embedded_asset!(assets.as_ref(), "bake.wesl");
    // Dieselbe Datei wie im Material, nur an anderer Stelle gebunden.
    let defs = vec![ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), 0)];
    let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("schichten_vorab".into()),
        layout: vec![layout.clone()],
        vertex: VertexState {
            shader: shader.clone(),
            shader_defs: defs.clone(),
            entry_point: Some("vertex".into()),
            ..default()
        },
        fragment: Some(FragmentState {
            shader,
            shader_defs: defs,
            entry_point: Some("fragment".into()),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::R8Uint,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(BakePipeline { layout, id });
}

fn extract_textures(mut commands: Commands, materials: Extract<Option<Res<Materials>>>) {
    if let Some(materials) = materials.as_ref()
        && materials.is_added()
    {
        commands.insert_resource(Textures {
            base: materials.base.clone(),
            noise: materials.noise.clone(),
            atlas: materials.atlas.clone(),
        });
    }
}

fn extract_orders(mut main: ResMut<MainWorld>, mut orders: ResMut<Orders>) {
    if let Some(mut materials) = main.get_resource_mut::<Materials>()
        && !materials.orders.is_empty()
    {
        orders.pages = materials.pages;
        orders.open.append(&mut materials.orders);
    }
}

fn bake(
    mut orders: ResMut<Orders>,
    textures: Option<Res<Textures>>,
    pipeline: Res<BakePipeline>,
    cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    if orders.open.is_empty() {
        return;
    }
    let Some(textures) = textures else { return };
    let [base, noise, atlas] =
        [&textures.base, &textures.noise, &textures.atlas].map(|image| images.get(image));
    let (Some(base), Some(noise), Some(atlas)) = (base, noise, atlas) else {
        return;
    };
    let Some(render) = cache.get_render_pipeline(pipeline.id) else {
        return;
    };
    let pages = orders.pages;
    let mut texels = 0;
    let mut batch = Vec::new();
    let mut batches = Vec::new();
    for order in orders.open.drain(..) {
        texels += order
            .rects
            .iter()
            .map(|r| i64::from(r.size.x) * i64::from(r.size.y))
            .sum::<i64>();
        batch.push(order);
        if texels > BATCH {
            batches.push(std::mem::take(&mut batch));
            texels = 0;
        }
    }
    batches.push(batch);
    let layout = cache.get_bind_group_layout(&pipeline.layout);
    for batch in batches.into_iter().filter(|b| !b.is_empty()) {
        let mut params = DynamicUniformBuffer::<Params>::default();
        let mut jobs = StorageBuffer::<Vec<Job>>::default();
        // Je Seite und Stufe: wessen Werte gelten und welche Aufträge dazugehören.
        let mut draws = std::collections::BTreeMap::<(i32, u32), Vec<(u32, u32)>>::new();
        for order in &batch {
            let offset = params.push(&order.params);
            for rect in &order.rects {
                let page = rect.at.y.div_euclid(pages.height);
                for mip in 0..MIPS {
                    let at = IVec2::new(rect.at.x, rect.at.y - page * pages.height) >> mip;
                    let size = rect.size >> mip;
                    let cell = rect.cell >> mip;
                    let index = jobs.get().len() as u32;
                    jobs.get_mut().push(Job {
                        area: IVec4::new(at.x, at.y, size.x, size.y),
                        cell: IVec4::new(cell.x, cell.y, rect.axis, mip as i32),
                        page: Vec4::new(
                            (WIDTH >> mip) as f32,
                            (pages.height >> mip) as f32,
                            rect.depth,
                            0.0,
                        ),
                    });
                    draws.entry((page, mip)).or_default().push((offset, index));
                }
            }
        }
        params.write_buffer(&device, &queue);
        jobs.write_buffer(&device, &queue);
        let (Some(params), Some(jobs)) = (params.binding(), jobs.binding()) else {
            return;
        };
        let group = device.create_bind_group(
            "schichten_vorab",
            &layout,
            &BindGroupEntries::with_indices((
                (100, params),
                (101, &base.texture_view),
                (102, &noise.texture_view),
                (110, jobs),
            )),
        );
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
            label: Some("schichten_vorab"),
        });
        for ((page, mip), draws) in draws {
            let view = atlas.texture.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_mip_level: mip,
                mip_level_count: Some(1),
                base_array_layer: page as u32,
                array_layer_count: Some(1),
                ..default()
            });
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("schichten_vorab"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..default()
            });
            pass.set_pipeline(render);
            for (offset, index) in draws {
                pass.set_bind_group(0, Some(&*group), &[offset]);
                pass.draw(0..6, index..index + 1);
            }
        }
        queue.submit([encoder.finish()]);
    }
}
