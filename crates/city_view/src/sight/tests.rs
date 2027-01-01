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
/// jedem Stück der Kulisse, mit geschlossenen und mit offenen Türen.
#[test]
fn nichts_sichtbares_fehlt() {
    let stage = Stage::new();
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
        stage.registry.district("mini").unwrap(),
        stage.registry.district_layout("mini").unwrap(),
        &stage.gb,
        whole.clone(),
        None,
        None,
    );
    world.flush();
    let walls = world.remove_resource::<Occluders>().unwrap();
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
    let (mut free, mut missing) = (0, 0);
    for (i, eye) in eyes.into_iter().enumerate() {
        for turn in 0..4 {
            let (eye, clip) = view(eye, 90.0 * turn as f32 + 7.0 * i as f32, -15.0);
            let open = (i + turn) % 2 == 0;
            let Some(seen) = stage.sight.seen(eye, clip, |_| !open) else {
                continue;
            };
            for d in &stage.furnishing.decor {
                let part = part(d);
                let shown = stage.sight.shows(&seen, &part);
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
                            println!("{} von {eye} aus, Türen offen: {open}", d.key);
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
    let all = stage.furnishing.decor.iter();
    let shown = all.filter(|d| stage.sight.shows(&seen, &part(d)));
    let layout = stage.registry.district_layout("mini").unwrap();
    let in_house = shown.filter(|d| d.building.as_deref() == Some("house_a"));
    for d in in_house {
        let unit = layout.place_meta(d.place).unwrap().unit_kind;
        assert_ne!(unit, Some(city_content::UnitKind::Apartment), "{}", d.key);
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
