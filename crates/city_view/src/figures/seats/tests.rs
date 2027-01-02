//! Ohne GLB und ohne Bevy-App. Nur [`masse_der_modelle`] liest die Modelle, wenn sie gebaut
//! sind.

use std::collections::BTreeSet;
use std::path::Path;

use city_content::{Registry, SlotPose};
use city_core::SimTime;
use city_scene::{SceneLayout, scene, scene_time};
use city_sim::SimWorld;
use city_sim::scheduler::AgentIndex;

use super::*;
use crate::models::Model;
use crate::walk_tests::registry;

/// Beinfaktoren der Männer und Frauen aus dem Spike (Notiz 0054).
const LEGS: [f32; 2] = [1.042, 1.160];

fn furnished(registry: &Registry) -> Furnishing {
    city_graybox::furnish_registry(registry, "mini").unwrap().1
}

/// Ein Platz an einem Möbel dieser Art in `mini`.
pub fn spot(object: &str, modelled: bool) -> Spot {
    let spots = Spots::new(&furnished(&registry()), |_| modelled);
    *spots
        .seats
        .values()
        .find(|s| s.seat.object == object)
        .unwrap()
}

/// Jeder Slot in `mini`, an dem jemand sitzt, liegt oder duscht, hat einen Eintrag mit dem
/// Tag seiner Tätigkeit. Und jeder Eintrag wird gebraucht.
#[test]
fn jeder_platz_steht_in_der_tabelle() {
    let registry = registry();
    let furnishing = furnished(&registry);
    let mut wanted = BTreeSet::new();
    let mut points = BTreeSet::new();
    for p in &furnishing.placements {
        for s in &p.slots {
            let object = &registry.objects[p.object_type.as_str()];
            let interactions = object.interactions.iter();
            let actors = interactions.flat_map(|id| &registry.interactions[id.as_str()].actors);
            let here = actors.filter(|a| a.slots().any(|slot| slot == s.slot));
            let resting = matches!(s.pose, SlotPose::Sit | SlotPose::Lie);
            for actor in here {
                let tag = actor.animation.as_str();
                let known = SEATS.iter().any(|seat| seat.tag == tag);
                let rests = ["sit", "lie", "shower"].iter().any(|w| tag.contains(w));
                assert_eq!(known, rests, "`{tag}` an {}", p.object);
                if resting || known {
                    // Am Bett arbeitet auch der Handwerker; für ihn gilt der Platz nicht.
                    if tag != "repair" {
                        wanted.insert((p.object_type.clone(), s.slot.clone(), tag.to_owned()));
                    }
                    points.insert(s.point_mm);
                }
            }
        }
    }
    let table = SEATS.map(|s| (s.object.to_owned(), s.slot.to_owned(), s.tag.to_owned()));
    assert_eq!(wanted, BTreeSet::from(table));
    // Jeder Platz hat seinen eigenen Punkt.
    let spots = Spots::new(&furnishing, |_| true);
    assert_eq!(spots.seats.keys().copied().collect::<BTreeSet<_>>(), points);
    assert!(points.len() > 60, "{}", points.len());
}

/// Der Platz liegt vor dem Möbel oder auf ihm, in jeder Drehung, und sitzt gegenüber dem
/// Slot, wie die Tabelle es sagt.
#[test]
fn plaetze_drehen_mit_dem_moebel() {
    let registry = registry();
    let furnishing = furnished(&registry);
    let spots = Spots::new(&furnishing, |_| true);
    // Abstand vor der Mitte: Männer und Frauen.
    let want = |object: &str| match object {
        "sofa" => [0.4605, 0.49],
        "pub_chair" => [0.2805, 0.31],
        "toilet" => [0.3905, 0.42],
        "bed" => [0.15; 2],
        "bed_metal" => [0.12; 2],
        "shower" => [0.0; 2],
        _ => [1.8; 2],
    };
    let mut turns = BTreeSet::new();
    for p in &furnishing.placements {
        for spot in p.slots.iter().filter_map(|s| spots.seats.get(&s.point_mm)) {
            let yaw = p.slots[0].yaw_cdeg as f32 / 100.0;
            // Yaw 0 blickt nach −Z.
            let look = Quat::from_rotation_y(yaw.to_radians()) * Vec3::NEG_Z;
            let away = if p.object_type.ends_with("tv") {
                -1.0
            } else {
                1.0
            };
            assert!((look * away).distance(spot.forward) < 1e-5, "{}", p.object);
            assert_eq!(spot.yaw, yaw);
            for (leg, want) in LEGS.into_iter().zip(want(&p.object_type)) {
                let way = spot.foot(leg) - origin(p);
                assert!(
                    way.distance(spot.forward * want) < 1e-3,
                    "{}: {way}",
                    p.object
                );
            }
            turns.insert((p.object_type.clone(), p.pose.rot));
        }
    }
    assert!(turns.len() > SEATS.len(), "nur eine Drehung: {turns:?}");
}

/// Ohne Modell liegt der Schlafende auf dem Kasten und der Duschende steht am Boden.
#[test]
fn hoehe_als_kasten() {
    for (object, model, boxed) in [
        ("bed", 0.58, 0.92),
        ("bed_metal", 0.52, 0.80),
        ("shower", 0.07, 0.0),
        ("sofa", 0.0, 0.0),
        ("toilet", 0.0, 0.0),
        ("tv", 0.0, 0.0),
        ("crt_tv", 0.0, 0.0),
    ] {
        let heights = [true, false].map(|modelled| spot(object, modelled).height());
        assert_eq!(heights, [model, boxed], "{object}");
    }
    for bed in ["bed", "bed_metal"] {
        let height = registry().objects[bed].footprint.unwrap().height;
        assert_eq!(spot(bed, false).height(), height, "{bed}");
    }
}

/// Der Platz liegt im selben Raum wie sein Slot, also auch in dessen Licht: Das richtet sich
/// nach dem Fußpunkt am Boden. Bis zu 0,2 m weiter vorn könnte schon eine Wand kommen.
#[test]
fn platz_im_raum_des_slots() {
    let mini = Mini::load();
    let mm = |at: Vec3| at.to_array().map(|m| meters_to_mm(f64::from(m)));
    let mut spots = 0;
    for p in &furnished(&mini.registry).placements {
        for spot in p
            .slots
            .iter()
            .filter_map(|s| mini.spots.seats.get(&s.point_mm))
        {
            for leg in LEGS {
                let place = mini.layout.place_at_mm(mm(spot.foot(leg)));
                assert_eq!(place, Some(p.place), "{}", p.object);
                spots += 1;
            }
        }
    }
    assert!(spots > 120, "{spots}");
}

/// Vor jedem Möbel zum Sitzen oder Liegen ist ein Platz im selben Raum, mit Blick zum Möbel.
#[test]
fn vor_jedem_moebel_ist_platz() {
    let mini = Mini::load();
    let mut found = 0;
    for p in &furnished(&mini.registry).placements {
        for s in &p.slots {
            let rests = matches!(s.pose, SlotPose::Sit | SlotPose::Lie);
            let beside = mini.spots.beside.get(&s.point_mm);
            assert_eq!(beside.is_some(), rests, "{}", p.object);
            let Some((_, spot)) = beside else {
                continue;
            };
            let foot = spot.foot(LEGS[0]);
            let at = foot.to_array().map(|m| meters_to_mm(f64::from(m)));
            assert_eq!(mini.layout.place_at_mm(at), Some(p.place), "{}", p.object);
            let away = (origin(p) - foot).normalize();
            assert!(spot.forward.distance(away) < 1e-3, "{}", p.object);
            found += 1;
        }
    }
    assert!(found > 60, "{found}");
}

/// Auf dem festen Stück am Bett bleibt vor dem Bett, wer es repariert, und nur er. Woher der
/// Weggehende kommt, sagt nur die Erinnerung.
#[test]
fn wege_durch_das_bett() {
    let mut mini = Mini::load();
    mini.sim.run_until(SimTime::at(1, 2, 0), true);
    let agents = mini.agents();
    let sleeper = agents.iter().find(|v| v.asleep).unwrap();
    let mut coming = sleeper.clone();
    coming.position.x += 0.3;
    (coming.walked, coming.action) = (Some(4.0), None);
    let step = |tag: &str| {
        let (slot, tag) = (sleeper.position, tag.to_owned());
        Some(SlotStep::Arriving { slot, tag })
    };
    coming.slot_step = step("sleep_lie");
    assert_eq!(mini.spots.follow(None, &coming, LEGS[0], T).spot, None);
    coming.slot_step = step("repair");
    let waits = mini.spots.follow(None, &coming, LEGS[0], T);
    assert!(waits.spot.unwrap().is_beside());
    let mut shown = coming.clone();
    waits.apply(&mut shown, 1.0);
    assert_eq!(shown.walked, None);

    let mut leaving = coming.clone();
    leaving.slot_step = Some(SlotStep::Leaving);
    let left = mini.spots.follow(Some(&waits), &leaving, LEGS[0], T);
    assert_eq!(left.spot, waits.spot);
    assert_eq!(mini.spots.follow(None, &leaving, LEGS[0], T).spot, None);
    let asleep = mini.spots.follow(None, sleeper, LEGS[0], T);
    assert_eq!(
        mini.spots.follow(Some(&asleep), &leaving, LEGS[0], T).spot,
        None
    );
    leaving.slot_step = None;
    assert_eq!(
        mini.spots.follow(Some(&left), &leaving, LEGS[0], T).spot,
        None
    );
}

/// Der Slot des Sofas liegt im Polster, der Fußpunkt davor. Auf dem festen Stück dorthin und
/// zurück bleibt die Figur am Fußpunkt, solange der Körper weiter hinten ist.
#[test]
fn nicht_ins_polster() {
    let mut mini = Mini::load();
    let sitter = loop {
        assert!(mini.sim.now() < SimTime::at(2, 0, 0));
        mini.sim.run_until(mini.sim.now() + 600, true);
        let on_sofa = |v: &AgentVisual| v.action.as_ref().is_some_and(|a| a.tag == "sit_relax");
        if let Some(v) = mini.agents().into_iter().find(on_sofa) {
            break v;
        }
    };
    for leg in LEGS {
        let sits = mini.spots.follow(None, &sitter, leg, T);
        let spot = sits.spot.unwrap();
        let foot = spot.foot(leg);
        let slot = Vec3::new(sitter.position.x, sitter.position.y, sitter.position.z);
        let deep = (foot - slot).dot(spot.forward);
        assert!((0.1..0.25).contains(&deep), "{deep}");
        let (mut comes, mut goes) = (None, Some(sits));
        for mm in 0..400_u16 {
            let out = f32::from(mm) / 1_000.0;
            let mut v = sitter.clone();
            (v.action, v.walked) = (None, Some(0.0));
            v.position.x += spot.forward.x * out;
            v.position.z += spot.forward.z * out;
            let slot = sitter.position;
            let tag = "sit_relax".into();
            for (step, last) in [
                (SlotStep::Arriving { slot, tag }, &mut comes),
                (SlotStep::Leaving, &mut goes),
            ] {
                v.slot_step = Some(step);
                let seen = mini.spots.follow(last.as_ref(), &v, leg, T);
                if (out - deep).abs() > 1e-3 {
                    assert_eq!(seen.spot.is_some(), out < deep, "{out}");
                }
                *last = Some(seen);
            }
        }
    }
}

const T: f64 = 100.0;

/// `mini` am Tag 2 mit allem, was die Szene braucht.
struct Mini {
    registry: Registry,
    layout: SceneLayout,
    sim: SimWorld,
    spots: Spots,
}

impl Mini {
    fn load() -> Self {
        let args = crate::args::parse(std::iter::empty()).unwrap();
        let (content, sim, _) = crate::load(&args, SimTime::at(1, 0, 0)).unwrap();
        let spots = Spots::new(&furnished(&content.registry), |_| true);
        Self {
            registry: content.registry,
            layout: content.layout,
            sim,
            spots,
        }
    }

    fn agents(&self) -> Vec<AgentVisual> {
        let t = scene_time(self.sim.now(), 0.0);
        scene(&self.sim, &self.registry, "mini", &self.layout, t).agents
    }
}

/// Ein Tag in `mini`, in LOD 2 und mit allen in LOD 0: Wer schläft, liegt; wer sitzt, sitzt;
/// wer duscht, steht in der Wanne; alle anderen haben keinen Platz.
#[test]
fn ein_tag_an_den_plaetzen() {
    for full in [false, true] {
        ein_tag(full);
    }
}

fn ein_tag(full: bool) {
    let mut mini = Mini::load();
    let mut used = BTreeSet::new();
    let mut last = BTreeMap::new();
    for _ in 0..24 * 30 {
        if full {
            let index = mini.sim.world().resource::<AgentIndex>();
            for id in index.0.keys().copied().collect::<Vec<_>>() {
                let _ = mini.sim.set_full_for_test(id);
            }
        }
        let to = mini.sim.now() + 2 * SimTime::TICKS_PER_MINUTE;
        mini.sim.run_until(to, true);
        let old = std::mem::take(&mut last);
        for v in mini.agents() {
            let t = to.ticks() as f64;
            let seen = mini.spots.follow(old.get(&v.agent), &v, LEGS[0], t);
            last.insert(v.agent, seen);
            let tag = v.action.as_ref().map(|a| a.tag.as_str());
            let object = v.action.as_ref().and_then(|a| a.object_type.as_deref());
            let here = |s: &&Seat| Some(s.tag) == tag && Some(s.object) == object;
            let want = SEATS.iter().find(here);
            let found = seen.spot.map(|s| s.seat);
            if tag.is_some() {
                assert_eq!(found, want, "{}", v.label);
            }
            // Ohne Task gilt noch der letzte Platz.
            if let Some(spot) = seen.spot.filter(|_| v.state != VisualState::Idle) {
                assert!(v.walked.is_none(), "{}", v.label);
                let foot = spot.foot(LEGS[0]);
                let way = foot - Vec3::new(v.position.x, v.position.y, v.position.z);
                // Am Kneipenstuhl liegt der Slot hinter der Lehne, denn vorn steht der Tisch.
                let reach = if spot.seat.object == "pub_chair" {
                    0.8
                } else {
                    0.2
                };
                assert!(way.y == 0.0 && way.length() < reach, "{}: {way}", v.label);
                used.insert(spot.seat.object);
            }
        }
    }
    // Im Metallbett liegen nur Spieler und Gäste der Notunterkunft, hier also niemand.
    let all = SEATS.iter().map(|s| s.object);
    let residents: BTreeSet<_> = all.filter(|o| *o != "bed_metal").collect();
    assert_eq!(used, residents);
}

/// In der Lücke zwischen zwei Aufgaben fehlt die Tätigkeit: Der Platz bleibt, bis er sich
/// bewegt. Wer das Bett repariert, liegt weder dabei noch danach darin.
#[test]
fn luecke_zwischen_zwei_aufgaben() {
    let mut mini = Mini::load();
    mini.sim.run_until(SimTime::at(1, 2, 0), true);
    let agents = mini.agents();
    let sleeper = agents.iter().find(|v| v.asleep).unwrap();
    let asleep = mini.spots.follow(None, sleeper, LEGS[0], T);
    assert_eq!(asleep.spot.unwrap().stance(), Stance::Lie);

    let mut gap = sleeper.clone();
    gap.action = None;
    assert_eq!(mini.spots.follow(Some(&asleep), &gap, LEGS[0], T), asleep);
    // Ohne Erinnerung (Aufnahme) sagt es die Haltung.
    assert_eq!(mini.spots.follow(None, &gap, LEGS[0], T), asleep);

    // Was woanders galt, zählt hier nicht.
    let mut elsewhere = sleeper.clone();
    elsewhere.position.x += 5.0;
    let elsewhere = mini.spots.follow(None, &elsewhere, LEGS[0], T);
    assert_eq!(elsewhere.spot, None);
    assert_eq!(
        mini.spots.follow(Some(&elsewhere), &gap, LEGS[0], T),
        asleep
    );

    let mut repair = sleeper.clone();
    repair.action.as_mut().unwrap().tag = "repair".into();
    let busy = mini.spots.follow(Some(&asleep), &repair, LEGS[0], T);
    // Er steht davor, auch danach. Ohne Erinnerung sagt es nur die Haltung.
    let beside = busy.spot.unwrap();
    assert!(beside.is_beside() && beside.stance() == Stance::Stand);
    assert_eq!(
        mini.spots.follow(Some(&busy), &gap, LEGS[0], T).spot,
        Some(beside)
    );
    assert_eq!(mini.spots.follow(None, &gap, LEGS[0], T), asleep);
    let mut shown = repair.clone();
    busy.apply(&mut shown, 1.0);
    assert_eq!((shown.yaw, shown.posture), (beside.yaw, Posture::Standing));

    // In LOD 2 springt die Szene in der Lücke zum Standpunkt. Er bleibt zwei Ticks liegen,
    // mit Blick und Haltung, danach steht er dort.
    let mut away = gap.clone();
    (away.position.x, away.yaw) = (away.position.x + 2.0, 12.0);
    (away.state, away.posture) = (VisualState::Idle, Posture::Standing);
    let mut last = asleep;
    for t in [T, T + 0.5, T + 1.9] {
        last = mini.spots.follow(Some(&last), &away, LEGS[0], t);
        assert_eq!(last.spot, asleep.spot);
        let mut shown = away.clone();
        last.apply(&mut shown, 1.0);
        assert_eq!((shown.yaw, shown.posture), (sleeper.yaw, sleeper.posture));
        let mut want = sleeper.clone();
        asleep.apply(&mut want, 1.0);
        assert_eq!(shown.position, want.position);
    }
    assert_eq!(
        mini.spots.follow(Some(&last), &away, LEGS[0], T + 2.0).spot,
        None
    );

    let mut other = away.clone();
    other.place = PlaceId(other.place.raw() + 1);
    assert_eq!(
        mini.spots.follow(Some(&asleep), &other, LEGS[0], T).spot,
        None
    );

    let mut gone = gap.clone();
    gone.walked = Some(0.0);
    assert_eq!(
        mini.spots.follow(Some(&asleep), &gone, LEGS[0], T).spot,
        None
    );
    gone.walked = None;
    gone.position.x += 0.01;
    assert_eq!(
        mini.spots.follow(Some(&asleep), &gone, LEGS[0], T).spot,
        None
    );
}

/// Was die Tabelle über die Modelle annimmt, gegen die gebauten GLBs. Fehlen sie, meldet
/// der Test das und prüft nichts.
#[test]
fn masse_der_modelle() {
    let registry = registry();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut missing = Vec::new();
    for (object, points, height) in [
        // Links und rechts der Fuge zwischen den Kissen.
        (
            "sofa",
            &[(-0.15, 0.2), (0.15, 0.2), (-0.15, 0.0), (0.15, 0.35)][..],
            0.445,
        ),
        // Auf der Brille; dazwischen ist das Loch.
        (
            "toilet",
            &[(-0.15, 0.07), (0.15, 0.07), (-0.15, 0.13), (0.15, 0.13)],
            0.436,
        ),
        // Auf dem Kissen.
        ("bed", &[(0.0, -0.7), (-0.2, -0.7), (0.2, -0.7)], 0.58),
        (
            "bed_metal",
            &[(0.0, -0.73), (-0.2, -0.73), (0.2, -0.73)],
            0.52,
        ),
        ("shower", &[(0.0, 0.0), (-0.15, 0.1), (0.15, 0.1)], 0.07),
    ] {
        let path = assets.join(&registry.objects[object].model);
        let bytes = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(object);
                continue;
            }
            read => read.unwrap(),
        };
        let model = Model::read(&bytes).unwrap();
        let hint = "Mit ./scripts/build-assets.sh neu gebaut?";
        for &(x, z) in points {
            let top = model.top_at(Vec2::new(x, z)).unwrap_or(f32::NAN);
            assert!(
                (top - height).abs() <= 0.02,
                "{object} {x} {z}: {top}. {hint}"
            );
        }
        let seat = SEATS.iter().find(|s| s.object == object).unwrap();
        match seat.stance {
            // Die Unterschenkel stehen knapp vor dem Möbel, nicht darin.
            Stance::Sit => {
                let front = model.hull()[1].z;
                for leg in LEGS {
                    let gap = seat.ahead.unwrap() + HIPS_TO_FOOT * leg - front;
                    assert!((0.05..0.13).contains(&gap), "{object}: {gap}. {hint}");
                }
            }
            Stance::Lie | Stance::Stand => assert_eq!(seat.height[0], height),
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "Übersprungen, ohne Modell: {}. ./scripts/build-assets.sh baut sie.",
            missing.join(", ")
        );
    }
}
