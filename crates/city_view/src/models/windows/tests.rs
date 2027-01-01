//! Alle GLBs entstehen hier im Speicher; nur `gebaute_rahmen_passen` liest `assets/`, wenn
//! sie gebaut sind.

use city_graybox::Graybox;

use super::*;
use crate::models::tests::{block, glb};
use crate::walk_tests::registry;

fn mini() -> (Graybox, Furnishing, Vec<WindowFrame>, LightMap) {
    let reg = registry();
    let (def, layout) = (
        reg.district("mini").unwrap(),
        reg.district_layout("mini").unwrap(),
    );
    let (gb, furn) = city_graybox::furnish_registry(&reg, "mini").unwrap();
    let (spaces, _) = city_graybox::spaces(def, layout);
    let frames = frames(def, layout, &spaces, &gb.windows, &furn).0;
    let light = LightMap::new(&mut Assets::default(), spaces.iter().map(|s| s.place));
    (gb, furn, frames, light)
}

/// Die Öffnung eines Fensters in der Welt (Meter), ohne die Tiefe der Wand zu verlassen.
fn hole(w: &Window) -> [Vec3; 2] {
    let b = w.hole();
    [b.min_mm, b.max_mm].map(|c| Vec3::from(c.map(mm_to_meters)))
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 2e-3
}

/// Wie ein echtes Modell: Rahmen aus den Leisten, geteilt in außen und innen, mit Bank und Sims.
fn frame_glb(kind: WindowKind) -> Vec<u8> {
    let half = kind.opening().x / 2.0;
    let mut blocks = Vec::new();
    for [x0, y0, x1, y1] in kind.bars() {
        blocks.push(block([x0, y0, 0.0], [x1, y1, 0.04], 0));
        blocks.push(block([x0, y0, -0.04], [x1, y1, 0.0], 3));
    }
    blocks.push(block([-half, 0.0, -0.1], [half, 0.026, -0.04], 0));
    blocks.push(block(
        [-half - 0.04, 0.0, -0.13],
        [half + 0.04, 0.026, -0.1],
        0,
    ));
    blocks.push(block(
        [-half - 0.04, -0.02, 0.1],
        [half + 0.04, 0.018, 0.14],
        0,
    ));
    glb(&blocks)
}

fn models(has: impl Fn(WindowKind) -> bool) -> WindowModels {
    let kind = |path: &str| WindowKind::ALL.into_iter().find(|k| k.path() == path);
    let file = |path: &str| Ok(kind(path).filter(|&k| has(k)).map(frame_glb));
    WindowModels::read(file).0
}

fn points(mesh: &Mesh) -> Vec<Vec3> {
    let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
    let points = points.as_float3().unwrap().iter();
    points.map(|&p| Vec3::from(p)).collect()
}

/// Jedes Fenster hat einen Rahmen, der seine Öffnung genau füllt und nach draußen zeigt.
#[test]
fn jedes_fenster_hat_einen_passenden_rahmen() {
    let (gb, _, frames, _) = mini();
    assert_eq!((frames.len(), gb.windows.len()), (119, 119));
    let rooms: BTreeMap<PlaceId, &str> = (gb.windows.iter())
        .map(|w| (w.place, w.building.as_str()))
        .collect();
    for (w, f) in gb.windows.iter().zip(&frames) {
        let size = f.kind.size();
        assert_eq!(w.edge.to - w.edge.from, size.width_mm, "{w:?}");
        assert_eq!((w.sill_mm, w.top_mm), (size.sill_mm, size.top_mm), "{w:?}");
        assert_eq!(f.building, rooms[&f.place]);
        let corners: Vec<Vec3> = f
            .boxes()
            .flat_map(|(cuboid, _)| cuboid.map(Vec3::from))
            .collect();
        let min = corners.iter().copied().reduce(Vec3::min).unwrap();
        let max = corners.iter().copied().reduce(Vec3::max).unwrap();
        let [low, high] = hole(w);
        // Quer zur Wand ist der Rahmen dünner als sie.
        let deep = turn(f.rot, Vec3::Z).abs() * (HALF_WALL - HALF_DEPTH);
        assert!(near(min, low + deep) && near(max, high - deep), "{w:?}");
    }
}

/// Außen ist die Seite, auf der das Haus aufhört.
#[test]
fn aussen_liegt_kein_raum() {
    let (_, _, frames, _) = mini();
    let reg = registry();
    let spaces = city_graybox::spaces(
        reg.district("mini").unwrap(),
        reg.district_layout("mini").unwrap(),
    )
    .0;
    for f in &frames {
        let room_at = |deep: f32| {
            let p = f.at(Vec3::Z * deep);
            let (x, z) = ((p.x * 1e3).round() as i32, (p.z * 1e3).round() as i32);
            let mut inside = spaces.iter().filter(|s| !s.is_outdoor());
            inside.find(|s| {
                let r = s.rect;
                s.floor == f.floor && r.x0 < x && x < r.x1 && r.y0 < z && z < r.y1
            })
        };
        assert!(room_at(0.2).is_none(), "{f:?}");
        assert_eq!(room_at(-0.2).map(|s| s.place), Some(f.place), "{f:?}");
    }
}

/// Alle Fenster einer Wohnung sind gleich, und jede Art kommt vor. Zweimal gerechnet kommt
/// dasselbe heraus.
#[test]
fn die_art_folgt_aus_dem_ort() {
    let (gb, _, all, _) = mini();
    let reg = registry();
    let layout = reg.district_layout("mini").unwrap();
    let mut of_unit: BTreeMap<String, BTreeSet<WindowKind>> = BTreeMap::new();
    for (w, f) in gb.windows.iter().zip(&all) {
        let meta = layout.place_meta(w.place).unwrap();
        let unit = meta.unit_id.clone().unwrap();
        let home = WindowKind::HOMES.contains(&f.kind);
        assert_eq!(home, meta.unit_kind == Some(UnitKind::Apartment), "{unit}");
        of_unit.entry(unit).or_default().insert(f.kind);
    }
    assert!(
        of_unit.values().all(|kinds| kinds.len() == 1),
        "{of_unit:?}"
    );
    let kinds: BTreeSet<WindowKind> = of_unit.into_values().flatten().collect();
    assert_eq!(kinds, WindowKind::ALL.into());
    let again = mini().2;
    assert!(all.iter().zip(&again).all(|(a, b)| a.kind == b.kind));
}

/// Die Leisten überlappen sich nicht, bleiben in der Öffnung und fassen sie ganz ein.
#[test]
fn leisten_fuellen_den_rand() {
    for kind in WindowKind::ALL {
        let (size, bars) = (kind.opening(), kind.bars());
        for (i, a) in bars.iter().enumerate() {
            assert!(a[0] < a[2] && a[1] < a[3], "{kind:?} {a:?}");
            assert!(a[0] >= -size.x / 2.0 && a[2] <= size.x / 2.0);
            assert!(a[1] >= 0.0 && a[3] <= size.y);
            for b in &bars[i + 1..] {
                let apart = (0..2).any(|k| a[k + 2] <= b[k] + 1e-5 || b[k + 2] <= a[k] + 1e-5);
                assert!(apart, "{kind:?} {a:?} {b:?}");
            }
        }
        let covered = |x: f32, y: f32| {
            let mut all = bars.iter();
            all.any(|b| b[0] <= x && x <= b[2] && b[1] <= y && y <= b[3])
        };
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            let (x, y) = ((t - 0.5) * (size.x - 0.02), 0.01 + t * (size.y - 0.02));
            assert!(covered(x, 0.01) && covered(x, size.y - 0.01), "{kind:?}");
            let side = size.x / 2.0 - 0.01;
            assert!(covered(-side, y) && covered(side, y), "{kind:?}");
        }
        // Dazwischen ist Glas.
        assert!(!covered(0.3, size.y / 2.0), "{kind:?}");
    }
}

/// Nichts ragt in Möbel oder Kulisse: Wo etwas steht, endet die Bank an der Wand.
#[test]
fn baenke_ragen_in_nichts_hinein() {
    let (_, furn, frames, light) = mini();
    let all = models(|_| true);
    let things: Vec<[Vec3; 2]> = (furn.decor.iter().filter(|d| d.prop != CURTAINS))
        .map(|d| [d.min_mm, d.max_mm])
        .chain(furn.placements.iter().filter_map(|p| {
            let (r, y) = (p.footprint?, floor_elevation_mm(p.floor));
            Some([[r.x0, y, r.y0], [r.x1, y + p.height_mm, r.y1]])
        }))
        .map(|c| c.map(|c| Vec3::from(c.map(mm_to_meters))))
        .collect();
    for f in &frames {
        for (_, shape) in merge([(0, f)], &all, &light).into_values() {
            let points: Vec<Vec3> = shape.positions.iter().map(|&p| p.into()).collect();
            for t in shape.indices.chunks(3) {
                let t = [t[0], t[1], t[2]].map(|i| points[i as usize]);
                let (min, max) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                let hit = things.iter().find(|[lo, hi]| {
                    (min + 1e-3).cmplt(*hi).all() && (max - 1e-3).cmpgt(*lo).all()
                });
                assert!(hit.is_none(), "{f:?} {hit:?}");
            }
        }
    }
}

/// Ohne Platz endet die Bank bündig mit der Wand, und nichts ragt seitlich in sie.
#[test]
fn ohne_platz_endet_die_bank_an_der_wand() {
    for kind in WindowKind::ALL {
        let model = Model::read(&frame_glb(kind)).unwrap();
        assert_eq!(misfit(&model, kind), None);
        let size = kind.opening();
        let hull = |noses| {
            let fit = fitted(&model, size, noses);
            let used = fit.parts.iter().flat_map(|p| {
                let corners = p.triangles.iter().flatten();
                corners.map(|&i| p.positions[i as usize])
            });
            used.fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(p), b.max(p)])
        };
        let [min, max] = hull([true, true]);
        assert!(near(min, Vec3::new(-size.x / 2.0 - 0.04, -0.02, -0.13)));
        assert!((max.z - 0.14).abs() < 1e-3);
        let [min, max] = hull([false, false]);
        assert!(min.z >= -0.1001 && max.z <= 0.1001 && min.y >= -1e-4);
        assert!(max.x <= size.x / 2.0 + 1e-4, "{kind:?} {max}");
        let [min, max] = hull([false, true]);
        assert!(min.z >= -0.1001 && max.z > 0.13);
    }
}

/// Weggelassen ist nur, was in der Wand oder zwischen den Hälften steckt.
#[test]
fn verdecktes_fehlt_sonst_nichts() {
    for kind in WindowKind::ALL {
        let model = Model::read(&frame_glb(kind)).unwrap();
        let (size, half) = (kind.opening(), kind.opening().x / 2.0);
        let fit = fitted(&model, size, [true, true]);
        assert!(fit.triangles() < model.triangles());
        for part in &model.parts {
            for t in &part.triangles {
                let c = t.map(|i| part.positions[i as usize]);
                let normal = (c[1] - c[0]).cross(c[2] - c[0]).normalize();
                if !hidden(c, normal, size) {
                    continue;
                }
                // 1 mm vor der Fläche ist Wand oder die andere Hälfte.
                let p = (c[0] + c[1] + c[2]) / 3.0 + normal * 1e-3;
                let in_hole = p.x.abs() < half && p.y > 0.0 && p.y < size.y;
                let wall = p.z.abs() < HALF_WALL && !in_hole;
                let mut bars = kind.bars().into_iter();
                let frame = p.z.abs() < 0.04
                    && bars.any(|b| b[0] <= p.x && p.x <= b[2] && b[1] <= p.y && p.y <= b[3]);
                let other = p.z.abs() < 2e-3 && frame;
                assert!(wall || other, "{kind:?} {c:?}");
            }
        }
    }
}

/// Außen liegt alles im Licht von draußen, innen in dem des Raums: als Modell wie als Quader.
#[test]
fn jede_haelfte_im_licht_ihrer_seite() {
    let (_, _, frames, light) = mini();
    let check = |f: &WindowFrame, points: &[Vec3], uvs: &[[f32; 2]], corners: &[usize]| {
        let mid = corners.iter().map(|&i| points[i]).sum::<Vec3>() / corners.len() as f32;
        let out = (mid - f.origin).dot(turn(f.rot, Vec3::Z));
        let place = (out < 0.0).then_some(f.place);
        let of_place = Facing::ALL.map(|facing| light.uv(place, facing));
        assert!(
            out.abs() > 1e-3 && of_place.contains(&uvs[corners[0]]),
            "{f:?} {out}"
        );
    };
    let all = models(|_| true);
    for f in &frames {
        for (_, shape) in merge([(0, f)], &all, &light).into_values() {
            let points: Vec<Vec3> = shape.positions.iter().map(|&p| p.into()).collect();
            for t in shape.indices.chunks(3) {
                let t: Vec<usize> = t.iter().map(|&i| i as usize).collect();
                check(f, &points, &shape.uvs, &t);
            }
        }
        let mesh = light.sided_mesh(f.boxes());
        let uvs = mesh.attribute(Mesh::ATTRIBUTE_UV_0).unwrap();
        let bevy::mesh::VertexAttributeValues::Float32x2(uvs) = uvs else {
            panic!("UVs fehlen");
        };
        let points = points(&mesh);
        for quad in (0..points.len()).collect::<Vec<_>>().chunks(4) {
            check(f, &points, uvs, quad);
        }
    }
}

/// Jede Ecke nennt ihr Fenster, als Modell wie als Quader: Daran hängt, wie es altert.
#[test]
fn jede_ecke_kennt_ihr_fenster() {
    let (_, _, frames, light) = mini();
    for has in [true, false] {
        let mut world = World::new();
        let set = ModelSet {
            windows: models(|_| has),
            ..default()
        };
        let cut = ViewCut {
            floor: None,
            covers: false,
            levels: Vec::new(),
        };
        let (mut meshes, mut materials) = (Assets::default(), Assets::default());
        let mut commands = world.commands();
        let all = Frames(frames.clone());
        spawn(
            &mut commands,
            &mut meshes,
            &mut materials,
            (all, &set),
            &cut,
            &light,
        );
        world.flush();
        let mut seen = BTreeSet::new();
        for (mesh, _) in world.query::<(&Mesh3d, &Shared)>().iter(&world) {
            let mesh = meshes.get(&mesh.0).unwrap();
            let owners = mesh.attribute(Mesh::ATTRIBUTE_UV_1).unwrap();
            let bevy::mesh::VertexAttributeValues::Float32x2(owners) = owners else {
                panic!("Nummern fehlen");
            };
            let points = points(mesh);
            assert_eq!(points.len(), owners.len());
            for (p, &[i, row]) in points.iter().zip(owners) {
                assert_eq!(row as usize, WINDOW_ROW);
                let f = &frames[i as usize];
                assert!((*p - f.origin).length() < 2.0, "{f:?}");
                seen.insert(i as usize);
            }
        }
        assert_eq!(seen.len(), frames.len());
    }
}

/// Ohne GLB stehen Quader da, mit GLB Modelle mit eigenem Schatten; gemischt geht auch. Alles
/// folgt dem Schnitt.
#[test]
fn mit_und_ohne_modell() {
    let (_, _, frames, light) = mini();
    for (has, drawn, shadows) in [(0, true, false), (1, true, true), (2, false, true)] {
        let mut world = World::new();
        let set = ModelSet {
            windows: models(|k| has == 2 || has == 1 && k == WindowKind::Shop),
            ..default()
        };
        let cut = ViewCut {
            floor: Some(0),
            covers: false,
            levels: vec![0, 1, 2, 3],
        };
        let (mut meshes, mut materials) = (Assets::default(), Assets::default());
        let mut commands = world.commands();
        let at = (&mut meshes, &mut materials);
        spawn(
            &mut commands,
            at.0,
            at.1,
            (Frames(frames.clone()), &set),
            &cut,
            &light,
        );
        world.flush();
        let mut parts = world.query::<(&GrayPart, &Visibility, Has<NotShadowCaster>)>();
        let all: Vec<_> = parts.iter(&world).collect();
        assert!(!all.is_empty());
        for (part, vis, _) in &all {
            assert_eq!(part.look, Look::Window);
            assert_eq!(**vis == Visibility::Inherited, part.floor == 0);
        }
        // Quader werfen ihren Schatten selbst.
        assert_eq!(all.iter().any(|(_, _, quiet)| !quiet), drawn, "{has}");
        let shadow = world.query::<&FrameShadow>().iter(&world).count();
        assert_eq!(shadow > 0, shadows, "{has}");
        world.insert_resource(ViewCut { floor: None, ..cut });
        bevy::ecs::system::RunSystemOnce::run_system_once(&mut world, cut_shadows).unwrap();
        let mut shadows = world.query::<(&FrameShadow, &Visibility)>();
        assert!(
            shadows
                .iter(&world)
                .all(|(_, v)| *v == Visibility::Inherited)
        );
    }
}

/// Fehlt eine Datei oder ist sie defekt, sagt es der Start, und die übrigen bleiben.
#[test]
fn meldet_was_fehlt() {
    let file = |path: &str| match path {
        "props/building/window_shop.glb" => Ok(Some(b"glTF".to_vec())),
        "props/building/window_stairs.glb" => Ok(Some(frame_glb(WindowKind::Shop))),
        "props/building/window_home_bars.glb" => Ok(Some(frame_glb(WindowKind::Bars))),
        _ => Ok(None),
    };
    let (set, notes) = WindowModels::read(file);
    let kinds: Vec<WindowKind> = set.0.keys().copied().collect();
    assert_eq!(kinds, [WindowKind::Bars, WindowKind::Stairs]);
    assert_eq!(notes.len(), 3, "{notes:?}");
    assert!(notes[0].contains("window_stairs.glb: passt nicht in die Öffnung"));
    assert!(notes[1].contains("window_shop.glb"));
    assert!(notes[2].contains("transom") && notes[2].contains("plastic"));
    for kind in WindowKind::ALL {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sources");
        let source = root.join(kind.path()).with_extension("sculta");
        assert!(source.is_file(), "{}", source.display());
    }
}

/// Die echten Modelle, wenn sie gebaut sind: passend, geteilt an der Wandlinie, sparsam.
#[test]
fn gebaute_rahmen_passen() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for kind in WindowKind::ALL {
        let Ok(bytes) = std::fs::read(root.join(kind.path())) else {
            continue;
        };
        let model = Model::read(&bytes).unwrap();
        assert_eq!(misfit(&model, kind), None, "{kind:?}");
        let fit = fitted(&model, kind.opening(), [true, true]);
        assert!(fit.triangles() <= 240, "{kind:?}: {}", fit.triangles());
        for part in &fit.parts {
            assert!(!part.surface.see_through, "die Scheibe steht schon da");
            for t in &part.triangles {
                let z = t.map(|i| part.positions[i as usize].z);
                let one_side = z.iter().all(|&z| z > -FLAT) || z.iter().all(|&z| z < FLAT);
                assert!(one_side, "{kind:?} {z:?}");
            }
        }
    }
}
