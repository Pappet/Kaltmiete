use bevy::camera::CameraProjection;
use city_content::Registry;
use city_graybox::{DecorPlacement, Furnishing};

use city_graybox::coords::mm_to_meters;

use super::*;
use crate::graybox::Occluders;
use crate::measure::{SCENES, SceneView};
use crate::player::{EYE_HEIGHT, projection};

struct Stage {
    registry: Registry,
    sight: Sight,
    gb: Graybox,
    furnishing: Furnishing,
}

impl Stage {
    fn new() -> Self {
        let registry = crate::walk_tests::registry();
        let (gb, furnishing) = city_graybox::furnish_registry(&registry, "mini").unwrap();
        let (def, layout) = (registry.district("mini"), registry.district_layout("mini"));
        let sight = Sight::new(def.unwrap(), layout.unwrap(), &gb);
        Self {
            registry,
            sight,
            gb,
            furnishing,
        }
    }

    fn place(&self, key: &str) -> PlaceId {
        let layout = self.registry.district_layout("mini").unwrap();
        layout.place_id(key).unwrap()
    }

    /// Was den Blick und die Sonne aufhält, mit allen Decken und ohne Türen.
    fn walls(&self) -> (Occluders, ViewCut) {
        let whole = ViewCut {
            floor: None,
            covers: true,
            levels: Vec::new(),
        };
        let mut world = World::new();
        crate::graybox::spawn(
            &mut world.commands(),
            &mut Assets::default(),
            &mut Assets::default(),
            self.registry.district("mini").unwrap(),
            self.registry.district_layout("mini").unwrap(),
            &self.gb,
            whole.clone(),
            None,
            None,
        );
        world.flush();
        (world.remove_resource().unwrap(), whole)
    }

    /// Alle Möbel und die Kulisse, mit Namen und Ort.
    fn things(&self) -> Vec<(&str, PlaceId, InRoom)> {
        let decor = self.furnishing.decor.iter();
        let decor = decor.map(|d| (d.key.as_str(), d.place, part(d)));
        let boxes = self.furnishing.boxes.iter().map(|b| {
            let hull = [b.min_mm, b.max_mm].map(|c| Vec3::from(c.map(mm_to_meters)));
            let node = b.building.is_some().then_some(b.place);
            let part = InRoom::new(node, (hull[0], hull[1]), false);
            (b.object.as_str(), b.place, part)
        });
        decor.chain(boxes).collect()
    }

    fn doors(&self) -> Vec<Door> {
        let (def, layout) = (
            self.registry.district("mini").unwrap(),
            self.registry.district_layout("mini").unwrap(),
        );
        Doors::new(def, layout, &self.gb).all
    }
}

/// Auge und Bild von dort, 16:9 wie im Spiel.
fn view(eye: Vec3, yaw: f32, pitch: f32) -> (Vec3, Mat4) {
    let Projection::Perspective(mut lens) = projection() else {
        panic!("die Kamera des Spielers ist perspektivisch");
    };
    lens.aspect_ratio = 16.0 / 9.0;
    let turn = Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0);
    let at = Transform::from_translation(eye).with_rotation(turn);
    (eye, lens.get_clip_from_view() * at.to_matrix().inverse())
}

fn part(d: &DecorPlacement) -> InRoom {
    let hull = [d.min_mm, d.max_mm].map(|c| Vec3::from(c.map(mm_to_meters)));
    InRoom::new(
        d.building.is_some().then_some(d.place),
        (hull[0], hull[1]),
        false,
    )
}

impl Sight {
    /// Wie in [`hide`].
    fn shows(&self, seen: &Seen, part: &InRoom) -> bool {
        seen.shows(part.node, part.hull) || !self.holds(part.node, part.hull)
    }
}

/// Blick der Messszene im Treppenhaus.
fn hallway() -> (Vec3, Mat4) {
    let SceneView::FirstPerson { foot, yaw } = SCENES[0].view else {
        panic!("die erste Szene ist First-Person");
    };
    view(foot + Vec3::Y * EYE_HEIGHT, yaw, 0.0)
}

/// Wohin ein Blick frei ist, das gilt als zu sehen: aus jedem Raum in viele Richtungen, zu
/// jedem Möbel und jedem Stück der Kulisse, mit geschlossenen und mit offenen Türen.
#[test]
fn nichts_sichtbares_fehlt() {
    let stage = Stage::new();
    let (walls, whole) = stage.walls();
    let doors = stage.doors();
    let mut eyes: Vec<Vec3> = Vec::new();
    for (rect, floor) in stage.sight.rooms.values() {
        let y = mm_to_meters(floor_elevation_mm(*floor)) + EYE_HEIGHT;
        for (u, v) in [(0.5, 0.5), (0.12, 0.2), (0.9, 0.15), (0.2, 0.9)] {
            let at = |a: i32, b: i32, t: f32| mm_to_meters(a) + t * mm_to_meters(b - a);
            eyes.push(Vec3::new(
                at(rect.x0, rect.x1, u),
                y,
                at(rect.y0, rect.y1, v),
            ));
        }
    }
    // Draußen, auch nah an den Fassaden, und auf halber Treppe.
    for x in 0..11 {
        for z in [-12.5, 0.6, 3.0, 8.0, 12.4] {
            eyes.push(Vec3::new(6.0 * x as f32, EYE_HEIGHT, z));
        }
    }
    eyes.extend((0..6).map(|i| Vec3::new(12.0, 1.9 + 0.5 * i as f32, -4.2)));
    let things = stage.things();
    assert!(things.len() > stage.furnishing.decor.len() + 100);
    let (mut free, mut missing) = (0, 0);
    for (i, eye) in eyes.into_iter().enumerate() {
        for turn in 0..4 {
            let (eye, clip) = view(eye, 90.0 * turn as f32 + 7.0 * i as f32, -15.0);
            let open = (i + turn) % 2 == 0;
            let Some(seen) = stage.sight.seen(eye, clip, |_| !open) else {
                continue;
            };
            for (name, _, part) in &things {
                let shown = stage.sight.shows(&seen, part);
                let (min, max) = part.hull;
                let to = [(min + max) / 2.0, min.lerp(max, 0.95), max.lerp(min, 0.95)];
                for to in to {
                    let at = clip * to.extend(1.0);
                    let framed = at.w > 0.0 && at.xy().abs().max_element() < at.w;
                    let shut = |d: &Door| {
                        let (min, max) = hull_of(&d.opening.clearance());
                        let leaf = !open && shuts(d);
                        leaf && crate::graybox::segment_hits_box(eye, to, min, max)
                    };
                    if framed && !walls.blocks(&whole, eye, to) && !doors.iter().any(shut) {
                        free += 1;
                        if !shown {
                            missing += 1;
                            println!("{name} von {eye} aus, Türen offen: {open}");
                        }
                    }
                }
            }
        }
    }
    println!("{free} freie Blicke");
    assert!(free > 10_000 && missing == 0, "{missing} von {free}");
}

/// Aus dem Flur der Messszene liegt jede Wohnung hinter Wänden und geschlossenen Türen. Geht
/// eine auf, gehört ihr Zimmer ins Bild.
#[test]
fn geschlossene_tueren_verdecken() {
    let stage = Stage::new();
    let (eye, clip) = hallway();
    let seen = stage.sight.seen(eye, clip, |_| true).unwrap();
    let hall = stage.place("a_stairs_0");
    assert!(seen.nodes.contains_key(&Some(hall)) && seen.nodes.contains_key(&None));
    let layout = stage.registry.district_layout("mini").unwrap();
    let all = stage.things();
    for (name, place, _) in all.iter().filter(|t| stage.sight.shows(&seen, &t.2)) {
        let meta = layout.place_meta(*place).unwrap();
        let in_house = meta.building_id.as_deref() == Some("house_a");
        let flat = meta.unit_kind == Some(city_content::UnitKind::Apartment);
        assert!(!(in_house && flat), "{name}");
    }
    let home = stage.place("a_flat_2_room");
    let open = stage.sight.seen(eye, clip, |_| false).unwrap();
    assert!(open.nodes.len() > seen.nodes.len());
    assert!(!seen.nodes.contains_key(&Some(home)));
}

/// Die Sonne scheint nur flach durch einen Raum hindurch, in ein Fenster hinein und zu einem
/// anderen hinaus; eine geschlossene Tür hält sie auf.
#[test]
fn sonne_durch_den_raum() {
    let room = Some(PlaceId(1));
    let gap = |x: f32, door| Gap {
        ends: [None, room],
        axis: 0,
        hull: (Vec3::new(x, 0.9, 1.0), Vec3::new(x + 0.2, 2.1, 2.0)),
        door,
    };
    let sight = |door| Sight {
        gaps: vec![gap(0.0, None), gap(4.0, door)],
        at: [(room, vec![0, 1])].into(),
        ..Sight::default()
    };
    let sun = |down: f32| Vec3::new(1.0, -down, 0.0).normalize();
    let open = sight(None);
    assert!(open.sun_crosses(room, sun(0.25), |_| true));
    assert!(open.sun_crosses(room, -sun(-0.25), |_| true));
    assert!(!open.sun_crosses(room, sun(0.5), |_| true));
    assert!(!sight(Some(7)).sun_crosses(room, sun(0.25), |_| true));
    assert!(sight(Some(7)).sun_crosses(room, sun(0.25), |_| false));
}

/// Ein Stück, das die Sonne trifft und dessen Schatten aus seinem Raum hinausfällt, wirft ihn
/// auch, wenn der Raum nicht zu sehen ist.
#[test]
fn kein_schatten_von_nebenan_fehlt() {
    let stage = Stage::new();
    let (walls, whole) = stage.walls();
    let (mut out, mut missing) = (0, 0);
    for turn in 0..24 {
        for down in [0.15, 0.3, 0.5, 0.8, 1.3, 2.4] {
            let turn = (15.0 * turn as f32 + 3.0).to_radians();
            let sun = Vec3::new(turn.cos(), -down, turn.sin()).normalize();
            let mut casts = BTreeMap::new();
            for (name, place, part) in stage.things() {
                let Some((rect, floor)) = stage.sight.rooms.get(&place) else {
                    continue;
                };
                if !stage.sight.holds(part.node, part.hull) {
                    continue;
                }
                let low = mm_to_meters(floor_elevation_mm(*floor));
                let (min, max) = part.hull;
                for at in [(min + max) / 2.0, min.lerp(max, 0.95), max.lerp(min, 0.95)] {
                    // Knapp hinter der Wand, dem Boden oder der Decke seines Raums.
                    let room = [(rect.x0, rect.x1), (rect.y0, rect.y1)]
                        .map(|(a, b)| (mm_to_meters(a) - 0.15, mm_to_meters(b) + 0.15));
                    let (y0, y1) = (low - 0.15, low + 3.0);
                    let ends = [
                        (at.x, sun.x, room[0]),
                        (at.y, sun.y, (y0, y1)),
                        (at.z, sun.z, room[1]),
                    ];
                    let far = ends.map(|(p, d, (a, b))| (if d > 0.0 { b - p } else { a - p }) / d);
                    let beyond = at + sun * far.into_iter().fold(f32::MAX, f32::min);
                    let free = |to| !walls.blocks(&whole, at, to);
                    if free(at - 100.0 * sun) && free(beyond) {
                        out += 1;
                        let kept = *casts
                            .entry(part.node)
                            .or_insert_with(|| stage.sight.sun_crosses(part.node, sun, |_| false));
                        if !kept {
                            missing += 1;
                            println!("{name}, Sonne {sun}");
                        }
                    }
                }
            }
        }
    }
    println!("{out} Schatten nach nebenan");
    assert!(out > 100 && missing == 0, "{missing} von {out}");
}

/// Steckt das Auge in einem Haus, aber in keinem Raum, wird alles gezeichnet.
#[test]
fn in_der_wand_ist_alles_zu_sehen() {
    let sight = Sight {
        houses: vec![(PlanRect::new(0, 0, 10_000, 10_000), [0, 3_000])],
        ..Sight::default()
    };
    let (eye, clip) = view(Vec3::new(5.0, 1.0, 5.0), 0.0, 0.0);
    assert_eq!(sight.seen(eye, clip, |_| true), None);
    let (eye, clip) = view(Vec3::new(-5.0, 1.0, 5.0), 0.0, 0.0);
    let seen = sight.seen(eye, clip, |_| true).unwrap();
    assert!(seen.nodes.contains_key(&None));
}

/// Im Beobachter bleibt alles, in First-Person fehlt, was hinter der Wand liegt, und der
/// Schnitt behält die Sichtbarkeit für sich.
#[test]
fn nur_mit_allen_stockwerken() {
    let stage = Stage::new();
    let (def, layout) = (
        stage.registry.district("mini").unwrap(),
        stage.registry.district_layout("mini").unwrap(),
    );
    let SceneView::FirstPerson { foot, yaw } = SCENES[0].view else {
        panic!("die erste Szene ist First-Person");
    };
    let mut app = App::new();
    app.add_plugins(SightPlugin)
        .insert_resource(Doors::new(def, layout, &stage.gb))
        .insert_resource(ViewCut {
            floor: None,
            covers: true,
            levels: Vec::new(),
        });
    let at = Transform::from_translation(foot + Vec3::Y * EYE_HEIGHT)
        .with_rotation(Quat::from_rotation_y(yaw.to_radians()));
    app.world_mut().spawn((
        Camera3d::default(),
        projection(),
        at,
        GlobalTransform::from(at),
    ));
    let home = stage.place("a_flat_2_room");
    let piece = stage.furnishing.decor.iter().find(|d| d.place == home);
    let part = part(piece.unwrap());
    let piece = app.world_mut().spawn(part).id();
    // Seinen Schatten kann auch keine Sonne nach draußen tragen, so steil, wie sie steht.
    let steep = GlobalTransform::from(Transform::default().looking_to(Vec3::NEG_Y, Vec3::X));
    app.world_mut().spawn((Sun, steep));
    let shadow = InRoom {
        shadow: true,
        ..part
    };
    let shadow = app.world_mut().spawn(shadow).id();
    app.insert_resource(stage.sight);
    let layers = |app: &mut App| {
        app.update();
        let of = |e| app.world().get::<RenderLayers>(e).unwrap().clone();
        let (seen, cast) = (of(piece), of(shadow));
        assert_eq!(seen == RenderLayers::none(), cast == RenderLayers::none());
        assert!(cast == RenderLayers::none() || cast == RenderLayers::layer(SHADOW_LAYER));
        seen
    };
    assert_eq!(layers(&mut app), RenderLayers::none());
    app.world_mut().resource_mut::<ViewCut>().covers = false;
    assert_eq!(layers(&mut app), RenderLayers::layer(0));
    app.world_mut().resource_mut::<ViewCut>().covers = true;
    assert_eq!(layers(&mut app), RenderLayers::none());
    app.world_mut().resource_mut::<ViewCut>().floor = Some(0);
    assert_eq!(layers(&mut app), RenderLayers::layer(0));
}
