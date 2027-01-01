use std::path::Path;

use super::*;

fn materials() -> Materials {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let def = MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap();
    Materials::build(def, &mut Assets::default())
}

fn app() -> App {
    let mut app = App::new();
    app.init_resource::<Assets<StandardMaterial>>()
        .init_resource::<Assets<LayeredMaterial>>()
        .insert_resource(materials())
        .add_systems(Update, (dress_models, update_materials).chain());
    app
}

fn params(app: &App, part: Entity) -> Params {
    let handle = app.world().get::<MeshMaterial3d<LayeredMaterial>>(part);
    let assets = app.world().resource::<Assets<LayeredMaterial>>();
    let material = assets.get(&handle.unwrap().0).unwrap();
    material.extension.params.clone()
}

fn amount(m: &Materials, params: &Params, overlay: &str) -> f32 {
    params.overlays[index_of(&m.def.overlays, overlay) as usize]
        .amount
        .x
}

fn bin(x: f32) -> (Source, GlobalTransform) {
    let source = Source {
        kind: "trash_bin".into(),
        min: Vec3::new(-0.3, 0.0, -0.3),
        max: Vec3::new(0.3, 1.0, 0.3),
        zone: Zone::default(),
    };
    (source, GlobalTransform::from_xyz(x, 0.0, 0.0))
}

fn unit_box() -> Aabb {
    Aabb::from_min_max(Vec3::splat(-0.5), Vec3::splat(0.5))
}

#[test]
fn every_surface_kind_has_its_own_stack() {
    let m = materials();
    let count = |id: &str| {
        let part = Layered::new(Kind::Surface(id.into()), 0.5, 1);
        m.params(&part, &GlobalTransform::IDENTITY, &[]).counts.x
    };
    assert_eq!(count("altbau_wall"), 5);
    assert_eq!(count("sidewalk"), 2);
    assert_eq!(count("tiled_roof"), 2);
}

#[test]
fn rust_sticks_to_iron_but_not_to_wood() {
    let m = materials();
    let of = |name: &str| {
        let part = Layered::new(Kind::Prop(name.into()), 0.0, 1);
        m.params(&part, &GlobalTransform::IDENTITY, &[])
    };
    assert!(amount(&m, &of("cast_iron"), "rust") > 0.5);
    assert!(amount(&m, &of("oak_wood"), "rust") < 0.0);
    assert_eq!(of("cast_iron").counts.x, 0, "Modelle haben keinen Stapel");
}

#[test]
fn worse_condition_means_more_wear() {
    let m = materials();
    let wear = |condition| m.layers("altbau_wall", condition)[4].wear.x;
    assert!(wear(1.0) < wear(0.5) && wear(0.5) < wear(0.0));
}

#[test]
fn moving_a_source_updates_only_what_it_reaches() {
    let mut app = app();
    let ground = |x| {
        (
            Layered::new(Kind::Surface("sidewalk".into()), 1.0, 1),
            GlobalTransform::from_xyz(x, 0.0, 0.0),
            unit_box(),
        )
    };
    let near = app.world_mut().spawn(ground(0.0)).id();
    let far = app.world_mut().spawn(ground(10.0)).id();
    let source = app.world_mut().spawn(bin(0.0)).id();
    app.update();
    assert_eq!(params(&app, near).counts.z, 1);
    assert_eq!(params(&app, far).counts.z, 0);

    app.world_mut().entity_mut(source).insert(bin(10.0).1);
    app.update();
    assert_eq!(params(&app, near).counts.z, 0);
    assert_eq!(params(&app, far).counts.z, 1);

    app.world_mut().despawn(source);
    app.update();
    assert_eq!(params(&app, far).counts.z, 0);
}

#[test]
fn sources_stay_in_their_zone() {
    let mut app = app();
    let mut wall = |zone| {
        let mut part = Layered::new(Kind::Surface("sidewalk".into()), 1.0, 1);
        part.zone = zone;
        let part = (part, GlobalTransform::IDENTITY, unit_box());
        app.world_mut().spawn(part).id()
    };
    let (here, next_door) = (wall(Zone(0)), wall(Zone(7)));
    app.world_mut().spawn(bin(0.0));
    app.update();
    assert_eq!(params(&app, here).counts.z, 1);
    assert_eq!(params(&app, next_door).counts.z, 0);
}

#[test]
fn model_parts_get_their_material_name_and_ignore_their_own_dirt() {
    let mut app = app();
    let model = LayeredModel {
        condition: 0.2,
        seed: 3,
    };
    let owner = app.world_mut().spawn((model, bin(0.0))).id();
    let part = (
        GltfMaterialName("cast_iron".into()),
        Mesh3d(Handle::default()),
        GlobalTransform::IDENTITY,
        ChildOf(owner),
    );
    let part = app.world_mut().spawn(part).id();
    app.update();
    let layered = app.world().get::<Layered>(part).unwrap();
    assert_eq!(layered.kind, Kind::Prop("cast_iron".into()));
    assert_eq!(params(&app, part).counts.z, 0);
}

#[test]
fn too_many_sources_keep_the_nearest() {
    let mut app = app();
    let part = app
        .world_mut()
        .spawn((
            Layered::new(Kind::Surface("sidewalk".into()), 1.0, 1),
            GlobalTransform::IDENTITY,
            unit_box(),
        ))
        .id();
    for i in 0..40 {
        app.world_mut().spawn(bin(1.5 - i as f32 * 0.02));
    }
    app.update();
    let params = params(&app, part);
    assert_eq!(params.counts.z as usize, MAX_SOURCES);
    assert!(params.sources.iter().all(|s| s.lo.x < 1.1));
}

#[test]
fn rotated_box_grows_to_its_hull() {
    let turned = Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_4));
    let (lo, hi) = world_box(&turned.into(), Vec3::splat(-1.0), Vec3::splat(1.0));
    assert!((hi.x - 2f32.sqrt()).abs() < 1e-5 && (lo.y + 1.0).abs() < 1e-5);
}

/// Rückt die Tonne weg, rechnet die Grafikkarte nur die Fläche neu, die sie berührt hat. Zwei
/// gleiche Flächen teilen sich ein Material.
#[test]
fn only_touched_surfaces_are_baked_again() {
    let mut app = App::new();
    app.init_resource::<Assets<StandardMaterial>>()
        .init_resource::<Assets<LayeredMaterial>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<depth::Walls>()
        .insert_resource(materials())
        .add_systems(Update, (lay_out, update_materials).chain());
    let mut ground = |x| {
        let mesh = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        let part = Layered::new(Kind::Surface("sidewalk".into()), 1.0, 1);
        let place = GlobalTransform::from_xyz(x, 0.0, 0.0);
        let entity = app
            .world_mut()
            .spawn((part, Mesh3d(mesh.clone()), place, unit_box()));
        (entity.id(), mesh)
    };
    let [near, far] = [ground(0.0), ground(10.0)];
    let source = app.world_mut().spawn(bin(0.0)).id();
    let orders = |app: &mut App| {
        app.update();
        std::mem::take(&mut app.world_mut().resource_mut::<Materials>().orders)
    };
    let sources = |orders: &[Order]| orders.iter().map(|o| o.params.counts.z).collect::<Vec<_>>();
    assert_eq!(sources(&orders(&mut app)), [1, 0]);
    let shared = [&near, &far].map(|(entity, mesh)| {
        let meshes = app.world().resource::<Assets<Mesh>>();
        let corners = meshes.get(mesh).unwrap().attribute(Mesh::ATTRIBUTE_UV_1);
        assert_eq!(corners.unwrap().len(), 24);
        let material = app.world().get::<MeshMaterial3d<LayeredMaterial>>(*entity);
        material.unwrap().0.clone()
    });
    assert_eq!(shared[0], shared[1]);
    assert!(orders(&mut app).is_empty(), "nichts geändert");

    app.world_mut().entity_mut(source).insert(bin(30.0).1);
    let again = orders(&mut app);
    assert_eq!(sources(&again), [0]);
    let rects = &app.world().get::<Baked>(near.0).unwrap().rects;
    assert_eq!(&again[0].rects, rects);
}
