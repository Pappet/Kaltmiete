use super::super::tests::{block, furnished, glb, light};
use super::*;
use crate::walk_tests::registry;
use city_content::{Occupancy, UnitDef};
use city_graybox::CLEAR_HEIGHT_MM;

/// `mini` nur mit dieser Kulisse.
fn town(text: &str) -> (Registry, Furnishing) {
    let mut registry = registry();
    registry.decor.districts.clear();
    let decor = &mut registry.decor;
    decor.add_str("mini", "decor/mini/test.ron", text).unwrap();
    let furn = furnished(&registry);
    assert_eq!(furn.decor.len(), text.matches("prop:").count());
    (registry, furn)
}

const PIECES: &str = r#"
    OnFloor(prop: "pizza_box", room: "a_flat_2_room", x: 15, y: -8, rot: 30),
    Standing(prop: "coat_rack", room: "a_flat_2_room", x: 17, y: -9, rot: 90),
"#;

/// Jedes Prop als Quader so groß wie im Katalog.
fn solid(registry: &Registry, model: &str) -> Vec<u8> {
    let prop = registry.decor.props.values().find(|p| p.model == model);
    let prop = prop.unwrap();
    let [min, max] = [prop.min_mm, prop.max_mm].map(|c| c.map(mm_to_meters));
    glb(&[block(min, max, 0)])
}

fn set(decor: DecorModels) -> ModelSet {
    ModelSet { decor, ..default() }
}

/// Mit Modell steht jedes Stück an seinem Platz, gedreht und im Licht seines Raums.
#[test]
fn stuecke_stehen_an_ihrem_platz() {
    let (registry, furn) = town(PIECES);
    let (models, notes) = DecorModels::read(&registry, |m| Ok(Some(solid(&registry, m))));
    assert_eq!(notes, [""; 0]);
    assert!(boxes(&furn, &models).is_empty());
    let light = light(&furn);
    for d in &furn.decor {
        let one = Furnishing {
            decor: vec![d.clone()],
            ..default()
        };
        let batches = merge(&one, &models, &light);
        let ((level, ..), (_, shape)) = batches.iter().next().unwrap();
        assert_eq!((batches.len(), *level), (1, (Some("house_a"), 0)));
        let points = shape.positions.iter().map(|&p| Vec3::from(p));
        let [low, high] = points.fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(p), b.max(p)]);
        let [want_low, want_high] = [d.min_mm, d.max_mm].map(|c| Vec3::from(c.map(mm_to_meters)));
        assert!(
            (low - want_low).abs().max_element() < 2e-3,
            "{} {low}",
            d.prop
        );
        assert!(
            (high - want_high).abs().max_element() < 2e-3,
            "{} {high}",
            d.prop
        );
        let up = light.uv(Some(d.place), Facing::Up);
        assert!(shape.uvs.contains(&up), "{}", d.prop);
    }
    let count = set(models).decor_count(&furn).unwrap();
    assert_eq!((count.loaded, count.wanted), (2, 2));
    assert_eq!((count.pieces, count.triangles), (2, 24));
}

/// Ohne GLB und mit `--kaesten` bleibt nur, woran man stößt, und das als Kasten.
#[test]
fn ohne_glb_bleibt_der_kasten() {
    let (registry, furn) = town(PIECES);
    let (models, notes) = DecorModels::read(&registry, |_| Ok(None));
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("coat_rack, pizza_box"), "{notes:?}");
    let count = set(models.clone()).decor_count(&furn).unwrap();
    assert_eq!((count.loaded, count.wanted, count.pieces), (0, 2, 0));
    assert_eq!(ModelSet::default().decor_count(&furn), None);
    for models in [models, DecorModels::default()] {
        assert!(merge(&furn, &models, &light(&furn)).is_empty());
        let boxes = boxes(&furn, &models);
        let [((building, floor), boxes)] = &boxes.iter().collect::<Vec<_>>()[..] else {
            panic!("{boxes:?}");
        };
        assert_eq!((*building, *floor, boxes.len()), (Some("house_a"), 0, 1));
        assert_eq!(boxes[0].1, Some(furn.decor[1].place));
    }
}

/// Defektes und Modelle, die nicht zum Katalog passen, nennt der Start.
#[test]
fn start_meldet_abweichungen() {
    let (registry, _) = town(PIECES);
    let (models, notes) = DecorModels::read(&registry, |m| {
        Ok(Some(match m.contains("coat_rack") {
            true => glb(&[block([-0.3, 0.0, -0.3], [0.3, 1.7, 0.3], 0)]),
            false => b"glTF".to_vec(),
        }))
    });
    assert_eq!((models.by_prop.len(), notes.len()), (1, 2));
    assert!(notes[0].contains("passt nicht zum Katalog"), "{notes:?}");
    assert!(notes[1].contains("kein lesbares GLB"), "{notes:?}");
}

/// Meshes, Schatten und Kästen folgen dem Schnitt und Taste `M`; Schatten wirft nur die grobe
/// Form, und die sieht nur die Sonne.
#[test]
fn folgt_schnitt_und_taste() {
    let (registry, furn) = town(PIECES);
    let read = |m: &str| Ok(m.contains("pizza").then(|| solid(&registry, m)));
    let models = set(DecorModels::read(&registry, read).0);
    let light = light(&furn);
    for (floor, furniture) in [(0, true), (-1, true), (0, false)] {
        let view = FurnitureView {
            furniture,
            slots: false,
        };
        let cut = ViewCut {
            floor: Some(floor),
            covers: false,
            levels: vec![-1, 0, 1, 2],
        };
        let mut world = World::new();
        let (mut meshes, mut materials) = (Assets::default(), Assets::default());
        spawn(
            &mut world.commands(),
            &mut meshes,
            &mut materials,
            &mut Paints::default(),
            (&furn, &models),
            &light,
            (&view, &cut),
        );
        world.flush();
        let mut items = world.query::<(
            &Name,
            &Visibility,
            Has<FurnitureItem>,
            Has<NotShadowCaster>,
            Option<&RenderLayers>,
        )>();
        let mut names = Vec::new();
        for (name, visible, item, no_shadow, layers) in items.iter(&world) {
            assert_eq!(*visible == Visibility::Inherited, floor == 0 && furniture);
            assert!(item, "{name}");
            let coarse = name.contains("schatten");
            assert_eq!(layers.is_some(), coarse, "{name}");
            assert_eq!(no_shadow, name.as_str() == "kulisse house_a 0", "{name}");
            names.push(name.as_str().to_owned());
        }
        names.sort();
        let want = [
            "kulisse house_a 0",
            "kulisse kasten house_a 0",
            "kulisse schatten house_a 0",
        ];
        assert_eq!(names, want);
    }
}

impl ModelSet {
    /// Nur Kulisse: Lampen halb aus Holz und halb leuchtend, alles andere aus Holz.
    pub(crate) fn with_lamps(registry: &Registry) -> Self {
        let read = |m: &str| Ok(Some(half_glowing(registry, m)));
        set(DecorModels::read(registry, read).0)
    }
}

/// Unten Holz, in der oberen Hälfte leuchtend, so groß wie im Katalog.
fn half_glowing(registry: &Registry, model: &str) -> Vec<u8> {
    let prop = registry.decor.props.values().find(|p| p.model == model);
    let prop = prop.unwrap();
    let [min, max] = [prop.min_mm, prop.max_mm].map(|c| c.map(mm_to_meters));
    let middle = (min[1] + max[1]) / 2.0;
    glb(&[
        block(min, [max[0], middle, max[2]], 0),
        block([min[0], middle, min[2]], max, 2),
    ])
}

/// Was im Katalog nach Lampe heißt, geht mit dem Raumlicht.
#[test]
fn jede_lampe_im_katalog_geht_mit_dem_licht() {
    let props = registry().decor.props;
    for id in LAMPS {
        assert!(props.contains_key(id), "{id} fehlt im Katalog");
    }
    let named = |id: &&String| ["lamp", "pendant", "tube"].iter().any(|n| id.contains(n));
    for id in props.keys().filter(named) {
        assert!(LAMPS.contains(&id.as_str()), "{id}");
    }
}

/// Alle Lampen teilen sich ein Material, auch in verschiedenen Räumen. Jede zeigt auf das
/// Leuchten ihres Raums. Andere Dinge mit derselben Oberfläche leuchten weiter immer.
#[test]
fn lampen_teilen_sich_ein_material() {
    let (registry, furn) = town(
        r#"
        OnCeiling(prop: "ceiling_lamp", room: "a_flat_2_room", x: 16, y: -8),
        OnCeiling(prop: "bare_bulb_pendant", room: "a_flat_2_bath", x: 13.5, y: -2.5),
        OnCeiling(prop: "ceiling_lamp", room: "a_flat_3_living", x: 4, y: -8),
        OnFloor(prop: "pizza_box", room: "a_flat_2_room", x: 15, y: -8),
    "#,
    );
    let models = ModelSet::with_lamps(&registry);
    assert_eq!(models.lamps().count(), 1);
    let mut images = Assets::default();
    let places = furn.decor.iter().map(|d| d.place);
    let light = LightMap::with_lamps(&mut images, places, models.lamps());
    for d in &furn.decor {
        let one = Furnishing {
            decor: vec![d.clone()],
            ..default()
        };
        let lamp = LAMPS.contains(&d.prop.as_str());
        let batches = merge(&one, &models.decor, &light);
        let glowing = batches.iter().find(|(_, (s, _))| s.glows());
        let ((.., number), (_, shape)) = glowing.unwrap();
        assert_eq!(*number, lamp.then_some(0), "{}", d.prop);
        let own = light.lamp_uv(0, Some(d.place), Facing::Down);
        assert_eq!(shape.uvs.contains(&own), lamp, "{}", d.prop);
    }
    let mut world = World::new();
    let (mut meshes, mut materials) = (Assets::default(), Assets::default());
    let view = FurnitureView {
        furniture: true,
        slots: false,
    };
    let cut = ViewCut {
        floor: None,
        covers: true,
        levels: vec![-1, 0, 1, 2],
    };
    spawn(
        &mut world.commands(),
        &mut meshes,
        &mut materials,
        &mut Paints::default(),
        (&furn, &models),
        &light,
        (&view, &cut),
    );
    // Holz, Leuchtendes des Pizzakartons, Lampen und Schatten.
    assert_eq!(materials.len(), 4);
}

/// In `mini` hat jeder Raum von Läden, Büro, Gemeindezentrum, Bruchbude und bewohnten Wohnungen
/// eine Lampe, und an keiner hängenden stößt man sich.
#[test]
fn laeden_und_wohnungen_haben_lampen() {
    let registry = registry();
    let furn = furnished(&registry);
    let layout = registry.district_layout("mini").unwrap();
    let units = registry.district("mini").unwrap().buildings.iter();
    let units = units.flat_map(|b| &b.units);
    let lamps = furn.decor.iter();
    let lamps: Vec<_> = lamps.filter(|d| LAMPS.contains(&d.prop.as_str())).collect();
    for d in &lamps {
        let hangs =
            d.max_mm[1] == city_graybox::coords::floor_elevation_mm(d.floor) + CLEAR_HEIGHT_MM;
        assert!(!hangs || !d.blocks, "{} {}", d.file, d.key);
    }
    let with_lamps = ["a_flat_2", "estate_agency", "bakery", "kiosk", "community"];
    let lived_in = |u: &UnitDef| matches!(u.occupancy, Some(Occupancy::Household { .. }));
    let mut rooms = 0;
    for room in units
        .filter(|u| with_lamps.contains(&u.id.as_str()) || lived_in(u))
        .flat_map(|u| &u.rooms)
    {
        let place = layout.place_id(&room.id);
        assert!(lamps.iter().any(|d| Some(d.place) == place), "{}", room.id);
        rooms += 1;
    }
    assert_eq!(rooms, 13 + 3 * 13);
}
