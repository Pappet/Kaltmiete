//! Türblätter als Modelle (Notiz 0055). Alle GLBs entstehen im Speicher.

use std::collections::BTreeSet;

use bevy::ecs::system::RunSystemOnce;
use city_graybox::GrayBox;

use super::tests::mini;
use super::*;
use crate::models::tests::{leaf_glb, leaf_set};
use crate::walk_tests::registry;

fn key(d: &Door) -> String {
    format!("{} | {}", d.opening.a_key, d.opening.b_key)
}

/// Jede der 61 Türen hat ihr Blatt. Welche Seite außen ist, hängt nicht daran, wie herum
/// das Portal im Content steht.
#[test]
fn jede_tuer_hat_ihr_blatt() {
    let doors = mini();
    let of = |kind| doors.all.iter().filter(move |d| d.kind == kind);
    let glass: BTreeSet<String> = of(LeafKind::Glass).map(key).collect();
    let want = [
        "a_stairs_0 | backyard",
        "a_stairs_0 | sidewalk_a",
        "agency_office | sidewalk_b",
        "b_stairs_0 | backyard_east",
        "b_stairs_0 | sidewalk_b",
        "bakehouse | sidewalk_d",
        "bakery_shop | sidewalk_d",
        "c_stairs_0 | sidewalk_c",
        "community_hall | sidewalk_e",
        "kiosk_shop | sidewalk_d",
        "pub_taproom | sidewalk_b",
    ];
    assert_eq!(glass, want.map(str::to_owned).into());
    let flats: Vec<&Door> = of(LeafKind::Apartment).collect();
    assert_eq!(flats.len(), 15);
    for d in flats {
        let (inside, outside) = (&d.opening.a_key, &d.opening.b_key);
        assert!(inside.contains("_flat_") && outside.contains("_stairs_"));
        assert_eq!(d.outside, DoorSide::B, "{}", key(d));
    }
    assert_eq!(of(LeafKind::Interior).count(), 64 - 11 - 15);
    let unit = |place: &str| place.rsplit_once('_').map(|(unit, _)| unit.to_owned());
    for d in of(LeafKind::Interior).filter(|d| d.opening.a_key.contains("_flat_")) {
        assert_eq!(unit(&d.opening.a_key), unit(&d.opening.b_key));
    }
    for d in of(LeafKind::Glass) {
        assert_eq!(d.outside, DoorSide::B, "{}", key(d));
    }

    let reg = registry();
    let layout = reg.district_layout("mini").unwrap();
    for d in &doors.all {
        let [a, b] = [d.opening.a, d.opening.b].map(|p| layout.place_meta(p).unwrap());
        let (kind, outside) = LeafKind::between(b, a);
        assert_eq!(kind, d.kind);
        if kind != LeafKind::Interior {
            assert_ne!(outside, d.outside, "{}", key(d));
        }
    }
}

/// Ein Laden, den man vom Hausflur aus betritt: Außen ist der Flur. In `mini` gibt es das
/// noch nicht.
#[test]
fn laden_am_hausflur_hat_glas() {
    let reg = registry();
    let layout = reg.district_layout("mini").unwrap();
    let meta = |place: &str, unit| {
        let meta = layout.place_meta(layout.place_id(place).unwrap()).unwrap();
        assert_eq!(meta.unit_kind, Some(unit));
        meta
    };
    let stairs = meta("a_stairs_0", UnitKind::Common);
    let shop = meta("kiosk_shop", UnitKind::Shop);
    let between = LeafKind::between;
    assert_eq!(between(stairs, shop), (LeafKind::Glass, DoorSide::A));
    assert_eq!(between(shop, stairs), (LeafKind::Glass, DoorSide::B));
}

/// Licht und Vorderseite richten sich nach dem geschlossenen Blatt, wie es auch steht.
#[test]
fn geschlossene_lage_haengt_nicht_am_schwung() {
    let all = mini().all;
    for mut d in all.iter().cloned().chain(every_way(&all[0])) {
        let shut = d.leaf().rotation;
        for swing in [-1.0, 0.0, 0.5] {
            d.state.swing = swing;
            assert_eq!(d.shut(), shut, "{}", key(&d));
        }
    }
}

/// Dieselbe Tür in allen Lagen: beide Wandrichtungen, `a` auf beiden Seiten der Wand,
/// außen auf beiden Seiten.
fn every_way(door: &Door) -> Vec<Door> {
    let mut out = Vec::new();
    for axis in [WallAxis::AlongX, WallAxis::AlongZ] {
        for a_first in [true, false] {
            for outside in [DoorSide::A, DoorSide::B] {
                let mut d = door.clone();
                (d.opening.edge.axis, d.opening.a_first) = (axis, a_first);
                d.outside = outside;
                out.push(d);
            }
        }
    }
    out
}

fn points(mesh: &Mesh) -> Vec<Vec3> {
    let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
    let points = points.as_float3().unwrap().iter();
    points.map(|&p| Vec3::from(p)).collect()
}

/// Die Klinke liegt dem Band gegenüber und bleibt es in jeder Lage, der Spion zeigt nach
/// außen.
#[test]
fn klinke_gegenueber_dem_band_spion_aussen() {
    let models = leaf_set(|kind| Some(leaf_glb(kind)));
    let door = mini().all.into_iter().find(|d| !d.sliding).unwrap();
    let mut mirrored = BTreeSet::new();
    for (i, mut d) in every_way(&door).into_iter().enumerate() {
        let model = d.outward(models.leaf(LeafKind::Apartment).unwrap());
        let by = Vec3::X * (LEAF_WIDTH / 2.0);
        let parts = model.leaf_meshes(by, [0.0; 2], |_, _| [0.0; 2]);
        let find = |is: fn(&crate::models::Surface) -> bool| {
            let (_, _, mesh) = parts.iter().find(|(s, _, _)| is(s)).unwrap();
            points(mesh)
        };
        let peephole = find(|s| s.glow[0] > 0.0);
        let handle = find(|s| s.metallic > 0.5 && s.glow[0] == 0.0);
        let c = d.opening.center();
        let c = Vec3::new(c.x, 0.0, c.z);
        let (along, across) = d.axes();
        for swing in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            d.state.swing = swing;
            let at = d.leaf();
            // Das Band steht am Rand der Öffnung und bewegt sich nicht.
            let hinge = c - along * (LEAF_WIDTH / 2.0);
            assert!(at.translation.with_y(0.0).distance(hinge) < 1e-4, "{i}");
            for &p in &handle {
                let far = (at * p).with_y(0.0).distance(hinge);
                assert!((0.75..LEAF_WIDTH).contains(&far), "{i} {swing}: {far}");
            }
            // Zu beiden Seiten ist eine Klinke.
            let deep = handle.iter().map(|p| p.z);
            assert!(deep.clone().any(|z| z > 0.04) && deep.clone().any(|z| z < -0.04));
        }
        d.state.swing = 0.0;
        let to_outside = match d.outside {
            DoorSide::A => -across,
            DoorSide::B => across,
        };
        for &p in &peephole {
            let out = (d.leaf() * p - c).dot(to_outside);
            assert!(out > LEAF_THICKNESS / 2.0 - 1e-4, "{i}: {out}");
        }
        mirrored.insert(d.plus_z() != d.outside);
        // Gespiegelt liegt außen weiter außen.
        for (_, _, mesh) in &parts {
            let (points, normals) = (points(mesh), mesh.attribute(Mesh::ATTRIBUTE_NORMAL));
            let normals = normals.unwrap().as_float3().unwrap();
            let indices: Vec<usize> = mesh.indices().unwrap().iter().collect();
            for t in indices.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| points[i]);
                let normal = Vec3::from(normals[t[0]]);
                assert!((b - a).cross(c - a).normalize().dot(normal) > 0.999);
            }
        }
    }
    assert_eq!(mirrored.len(), 2, "beide Fälle kommen vor");
}

/// Im Viertel: Von jedem Treppenhaus aus sieht man den Spion.
#[test]
fn spion_im_treppenhaus() {
    let models = leaf_set(|kind| Some(leaf_glb(kind)));
    let mut sides = BTreeSet::new();
    for d in mini().all.iter().filter(|d| d.kind == LeafKind::Apartment) {
        let model = d.outward(models.leaf(d.kind).unwrap());
        let [min, max] = model.hull_of_glow();
        let at = d.leaf() * ((min + max) / 2.0 + Vec3::X * LEAF_WIDTH / 2.0);
        let front = city_core::Vec3::new(at.x, at.y, at.z);
        assert_eq!(d.opening.from_to(front).0, d.opening.b, "{}", key(d));
        sides.insert(d.plus_z() == d.outside);
    }
    assert_eq!(sides.len(), 2, "Wohnungen links und rechts der Treppe");
}

/// Kreuzt sich der Quader mit einer Box? Bis auf 1 mm.
fn overlap([lo, hi]: [Vec3; 2], b: &GrayBox) -> bool {
    let (min, max) = (
        Vec3::from(b.min_mm.map(mm_to_meters)),
        Vec3::from(b.max_mm.map(mm_to_meters)),
    );
    (hi - 0.001).cmpgt(min).all() && (lo + 0.001).cmplt(max).all()
}

/// Klinken ragen bis [`HANDLE_REACH`] vor. Offen steckt trotzdem keine in Wand, Treppe
/// oder Möbel, und keine trifft beim Schwingen die Zarge.
#[test]
fn klinken_treffen_nichts() {
    let reg = registry();
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    for mut door in mini().all.into_iter().filter(|d| !d.sliding) {
        let floor = door.opening.floor;
        let solid = gb.boxes.iter().filter(|b| b.floor == floor);
        let solid: Vec<_> = solid.collect();
        let base = mm_to_meters(floor_elevation_mm(floor));
        for step in -20..=20_i8 {
            door.state.swing = f32::from(step) / 20.0;
            let leaf = door.leaf();
            let corners = [0.7, LEAF_WIDTH - 0.02]
                .into_iter()
                .flat_map(|x| [-HANDLE_REACH, HANDLE_REACH].map(|z| leaf * Vec3::new(x, 0.0, z)));
            let corners: Vec<Vec3> = corners.collect();
            let lo = corners.iter().copied().reduce(Vec3::min).unwrap();
            let hi = corners.iter().copied().reduce(Vec3::max).unwrap();
            let hull = [lo.with_y(base + 0.9), hi.with_y(base + 1.2)];
            for b in &solid {
                assert!(!overlap(hull, b), "{} {step}: {:?}", key(&door), b.kind);
            }
            for b in furn.boxes.iter().filter(|b| b.floor == floor) {
                let (min, max) = (b.min_mm.map(mm_to_meters), b.max_mm.map(mm_to_meters));
                let apart = (hull[1] - 0.001).cmple(min.into()).any()
                    || (hull[0] + 0.001).cmpge(max.into()).any();
                assert!(apart, "{} {step}: {}", key(&door), b.object);
            }
            for [min, max] in door.frame() {
                let apart = (hull[1] - 0.001).cmple(min.into()).any()
                    || (hull[0] + 0.001).cmpge(max.into()).any();
                assert!(apart, "{} {step}: Zarge", key(&door));
            }
        }
    }
}

/// Was von jeder Tür zu sehen ist und was Schatten wirft.
#[derive(Debug, Default, PartialEq)]
struct Seen {
    /// Der alte Quader.
    cuboids: u32,
    /// Teile des Modells.
    parts: u32,
    casters: u32,
}

/// Alle Türen von `mini` mit diesen Modellen, ohne zu zeichnen.
fn spawned(models: ModelSet) -> App {
    let mut app = App::new();
    app.init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<StandardMaterial>>();
    let spawn = move |mut commands: Commands,
                      mut meshes: ResMut<Assets<Mesh>>,
                      mut materials: ResMut<Assets<StandardMaterial>>| {
        let cut = ViewCut {
            floor: Some(1),
            covers: false,
            levels: vec![-1, 0, 1, 2, 3],
        };
        let (meshes, materials, light) = (&mut meshes, &mut materials, LightMap::default());
        super::spawn(
            &mut commands,
            meshes,
            materials,
            (mini(), &models),
            &cut,
            &light,
        );
        commands.insert_resource(cut);
    };
    app.world_mut().run_system_once(spawn).unwrap();
    app
}

fn seen(app: &mut App) -> BTreeMap<usize, Seen> {
    let world = app.world_mut();
    let mut leaves = world.query::<(
        &Leaf,
        &Mesh3d,
        Option<&RenderLayers>,
        Has<NotShadowCaster>,
        Option<&Children>,
    )>();
    let mut parts = world.query::<(&Mesh3d, Has<NotShadowCaster>, Option<&RenderLayers>)>();
    let mut out: BTreeMap<usize, Seen> = BTreeMap::new();
    for (leaf, _, layers, silent, children) in leaves.iter(world) {
        let seen = out.entry(leaf.0).or_default();
        let hidden = layers == Some(&RenderLayers::layer(SHADOW_LAYER));
        assert!(hidden || layers.is_none());
        seen.cuboids += u32::from(!hidden);
        seen.casters += u32::from(!silent);
        for child in children.into_iter().flatten() {
            let (_, silent, layers) = parts.get(world, *child).unwrap();
            assert!(layers.is_none());
            seen.parts += 1;
            seen.casters += u32::from(!silent);
        }
    }
    out
}

/// Nie Quader und Modell zugleich: Fehlt ein GLB oder ist es defekt, bleibt das alte
/// Blatt, sonst sind nur die Teile des Modells zu sehen. Schatten wirft immer genau eine
/// Form. Mit `--kaesten` ist alles wie vorher.
#[test]
fn quader_oder_modell() {
    let kinds: Vec<LeafKind> = mini().all.iter().map(|d| d.kind).collect();
    let some = leaf_set(|kind| match kind {
        LeafKind::Apartment => None,
        LeafKind::Interior => Some(b"glTF".to_vec()),
        LeafKind::Glass => Some(leaf_glb(kind)),
    });
    let all = leaf_set(|kind| Some(leaf_glb(kind)));
    for (models, with) in [
        (ModelSet::default(), &[][..]),
        (some, &[LeafKind::Glass]),
        (all, &LeafKind::ALL),
    ] {
        let mut app = spawned(models);
        let seen = seen(&mut app);
        assert_eq!(seen.len(), 64);
        for (i, seen) in seen {
            let model = with.contains(&kinds[i]);
            let want = Seen {
                cuboids: u32::from(!model),
                parts: if model { 3 } else { 0 },
                casters: 1,
            };
            assert_eq!(seen, want, "{i} {:?}", kinds[i]);
        }
    }
}

/// Gleiches wird geteilt: ein Material je Oberfläche, ein Schatten je Türart. Bei Glas
/// lässt der Schatten die Scheibe frei, sonst ist er der Quader des Blatts.
#[test]
fn schatten_sind_billig_und_geteilt() {
    let mut app = spawned(leaf_set(|kind| Some(leaf_glb(kind))));
    let world = app.world_mut();
    let mut leaves = world.query::<(&Leaf, &Mesh3d)>();
    let mut shadows: BTreeMap<LeafKind, BTreeSet<AssetId<Mesh>>> = BTreeMap::new();
    let doors = world.resource::<Doors>();
    for (leaf, mesh) in leaves.iter(world) {
        let kind = doors.all[leaf.0].kind;
        shadows.entry(kind).or_default().insert(mesh.id());
    }
    let meshes = world.resource::<Assets<Mesh>>();
    for (kind, ids) in &shadows {
        assert_eq!(ids.len(), 1, "{kind:?}");
        let mesh = meshes.get(*ids.first().unwrap()).unwrap();
        let points = points(mesh);
        let (min, max) = points
            .iter()
            .fold((Vec3::MAX, Vec3::MIN), |(a, b), &p| (a.min(p), b.max(p)));
        if *kind == LeafKind::Glass {
            // Das Test-Blatt ist über dem Sockel und den Klinken nur Glas.
            assert!(max.y < 1.1 && min.x < 0.001, "{min} {max}");
        } else {
            assert_eq!([min.to_array(), max.to_array()], LEAF);
            assert_eq!(mesh.indices().unwrap().len(), 36);
        }
    }
    // Vier Oberflächen, die Schatten, Holz und Zarge.
    let materials = world.resource::<Assets<StandardMaterial>>();
    assert_eq!(materials.len(), 4 + 1 + 2);
}

/// Alle Teile folgen dem Blatt: Sie hängen unverschoben daran, beginnen am Band, und
/// verborgen wird es am Stück.
#[test]
fn teile_folgen_dem_blatt() {
    let mut app = spawned(leaf_set(|kind| Some(leaf_glb(kind))));
    let mut opened = mini();
    for door in &mut opened.all {
        door.state.settle(Some(Entry {
            side: DoorSide::A,
            leads: false,
        }));
    }
    app.insert_resource(opened);
    app.world_mut().run_system_once(draw).unwrap();
    let world = app.world_mut();
    let mut leaves = world.query::<(&Leaf, &Transform, &Visibility, &Children)>();
    let mut parts = world.query::<(&Transform, &Visibility, &Mesh3d)>();
    let doors = world.resource::<Doors>();
    let meshes = world.resource::<Assets<Mesh>>();
    let mut hidden = 0;
    for (leaf, at, visible, children) in leaves.iter(world) {
        let door = &doors.all[leaf.0];
        assert_eq!(*at, door.leaf());
        let gone = door.sliding || door.opening.floor > 1;
        assert_eq!(*visible == Visibility::Hidden, gone);
        hidden += u32::from(gone);
        let (mut left, mut right) = (f32::MAX, f32::MIN);
        for child in children {
            let (at, visible, mesh) = parts.get(world, *child).unwrap();
            assert_eq!((*at, *visible), default());
            for p in points(meshes.get(mesh).unwrap()) {
                (left, right) = (left.min(p.x), right.max(p.x));
            }
        }
        assert!(left.abs() < 1e-4 && (right - LEAF_WIDTH).abs() < 1e-4);
    }
    assert!(hidden > 3 && hidden < 60);
}

/// Jedes Dreieck liegt im Licht des Raums, in den es ragt: auch die Unterseite des
/// Drückers. Der Quader und das Modell sind gleich hell.
#[test]
fn licht_wie_beim_quader() {
    let models = leaf_set(|kind| Some(leaf_glb(kind)));
    for d in every_way(&mini().all[0]) {
        let (_, across) = d.axes();
        let model = d.outward(models.leaf(LeafKind::Apartment).unwrap());
        let sides = d.leaf_sides();
        let seen = std::cell::Cell::new(0);
        model.leaf_meshes(Vec3::ZERO, [0.0; 2], |corners, side| {
            let (place, facing) = d.triangle_light(corners, side);
            assert_eq!(Some(facing), sides[side as usize].map(|(_, f)| f));
            // Klinken und Spion stehen ganz vor einer Seite.
            if corners
                .iter()
                .all(|p| p.z.abs() > LEAF_THICKNESS / 2.0 - 1e-4)
                && corners.iter().all(|p| p.z * corners[0].z > 0.0)
            {
                let out = (d.shut() * corners[0]).dot(across);
                let want = if out > 0.0 { d.opening.b } else { d.opening.a };
                assert_eq!(place, want);
                seen.set(seen.get() + 1);
            } else {
                assert_eq!(place, d.opening.a, "Kante");
            }
            [0.0; 2]
        });
        assert!(seen.get() > 20);
    }
}
