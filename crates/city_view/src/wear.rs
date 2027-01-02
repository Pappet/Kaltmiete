//! Zustand der Möbel, Türen, Fensterrahmen und Kulisse im Bild (Notiz 0069).
//!
//! Möbel sind je Stockwerk und Material zusammengefasst ([`crate::models`]). Jede Ecke trägt
//! deshalb die Nummer ihres Möbels, und eine kleine Textur nennt zu jeder Nummer den Zustand.
//! Ändert er sich in der Simulation, ändert sich nur ein Texel: Ein repariertes Bett sieht
//! im nächsten Bild besser aus, und kein Mesh wird neu gebaut.

use bevy::prelude::*;
use city_content::DistrictLayout;
use city_content::materials::DistrictFinish;
use city_core::{ObjectId, PlaceId};
use city_graybox::DecorPlacement;
use city_materials::Materials;
use city_sim::{ObjectIndex, ObjectState, object_id};

use crate::bridge::{BridgeSet, Content, Sim};
use crate::doors::{Door, Doors};
use crate::furniture::Furniture;
use crate::models::windows::Frames;

/// Zeilen der Textur.
pub const FURNITURE_ROW: usize = 0;
pub const DOOR_ROW: usize = 1;
pub const WINDOW_ROW: usize = 2;
/// Kulisse. Nummer 0 ist, was draußen steht oder fährt und keine eigene hat, etwa die Tram.
pub const DECOR_ROW: usize = 3;
const ROWS: usize = 4;

/// Wert für `ATTRIBUTE_UV_1` ([`city_materials::Shared`]).
pub fn owner(row: usize, index: usize) -> [f32; 2] {
    [index as f32, row as f32]
}

/// Ein Mesh, das ganz zu einem Ding gehört.
pub fn owned(mesh: Mesh, owner: [f32; 2]) -> Mesh {
    let owners = vec![owner; mesh.count_vertices()];
    mesh.with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, owners)
}

pub struct WearPlugin;

impl Plugin for WearPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostStartup, number)
            .add_systems(Update, show.after(BridgeSet::Tick));
    }
}

/// Was in der Textur steht: Möbel in der Reihenfolge ihrer Platzierung, dann die Türen, die
/// Fenster und die Kulisse.
#[derive(Resource)]
struct Worn {
    furniture: Vec<ObjectId>,
    doors: Vec<f32>,
    windows: Vec<f32>,
    decor: Vec<f32>,
}

impl Worn {
    /// Alle Zeilen gleich lang, der Rest ist in Ordnung.
    fn states(&self, furniture: impl Fn(ObjectId) -> f32) -> (usize, Vec<f32>) {
        let width = self.furniture.len().max(self.doors.len());
        let width = width.max(self.windows.len()).max(self.decor.len()).max(1);
        let mut out = vec![1.0; width * ROWS];
        for (slot, &id) in out.iter_mut().zip(&self.furniture) {
            *slot = furniture(id);
        }
        let fixed = [
            (DOOR_ROW, &self.doors),
            (WINDOW_ROW, &self.windows),
            (DECOR_ROW, &self.decor),
        ];
        for (row, fixed) in fixed {
            out[row * width..][..fixed.len()].copy_from_slice(fixed);
        }
        (width, out)
    }
}

/// Zustand einer Tür: Die schlechtere der beiden Wohnungen zählt.
fn door_state(finish: &DistrictFinish, layout: &DistrictLayout, door: &Door) -> f32 {
    fitting_state(finish, layout, [door.opening.a, door.opening.b])
}

/// Zustand dessen, was fest zwischen oder an diesen Orten sitzt.
fn fitting_state<const N: usize>(
    finish: &DistrictFinish,
    layout: &DistrictLayout,
    places: [PlaceId; N],
) -> f32 {
    let units = places.map(|p| layout.place_meta(p)?.unit_id.as_ref());
    let factors = units
        .into_iter()
        .flatten()
        .filter_map(|u| finish.units.get(u));
    finish.doors * factors.copied().fold(1.0, f32::min)
}

/// Zustand der Kulisse: Sie ist so gepflegt wie die Wohnung, in der sie steht.
fn decor_state(finish: &DistrictFinish, layout: &DistrictLayout, d: &DecorPlacement) -> f32 {
    if d.building.is_none() {
        return finish.outside;
    }
    let unit = layout.place_meta(d.place).and_then(|m| m.unit_id.as_ref());
    finish.furniture * unit.and_then(|u| finish.units.get(u)).unwrap_or(&1.0)
}

fn number(
    mut commands: Commands,
    materials: Res<Materials>,
    content: Res<Content>,
    furniture: Res<Furniture>,
    doors: Res<Doors>,
    windows: Res<Frames>,
) {
    let district = content.district.as_str();
    let finish = &materials.def.district;
    let placements = furniture.0.placements.iter();
    let layout = content.registry.district_layout(district);
    let state = |door| layout.map_or(1.0, |layout| door_state(finish, layout, door));
    let of_window = |p| layout.map_or(1.0, |layout| fitting_state(finish, layout, [p]));
    let decor = |d| layout.map_or(1.0, |layout| decor_state(finish, layout, d));
    commands.insert_resource(Worn {
        furniture: placements.map(|p| object_id(district, &p.object)).collect(),
        doors: doors.all.iter().map(state).collect(),
        // Ein Rahmen ist so alt wie die Türen seiner Wohnung.
        windows: windows.0.iter().map(|w| of_window(w.place)).collect(),
        decor: std::iter::once(finish.outside)
            .chain(furniture.0.decor.iter().map(decor))
            .collect(),
    });
}

fn show(
    worn: Res<Worn>,
    sim: Res<Sim>,
    materials: Res<Materials>,
    mut images: ResMut<Assets<Image>>,
) {
    let best = materials.def.district.furniture;
    let world = sim.0.world();
    let index = world.resource::<ObjectIndex>();
    let (width, states) = worn.states(|id| {
        let entity = index.0.get(&id);
        let state = entity.and_then(|&e| world.get::<ObjectState>(e));
        best * state.map_or(1.0, |s| f32::from(s.condition()) / 100.0)
    });
    materials.set_states(&mut images, width, &states);
}

#[cfg(test)]
mod tests {
    use city_content::materials::MaterialsDef;

    use super::*;
    use crate::doors::tests::mini;
    use crate::player::tests::view_app_with;
    use crate::walk_tests::registry;

    fn materials(images: &mut Assets<Image>) -> Materials {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let def = MaterialsDef::load(root.join("assets/materials/materials.ron")).unwrap();
        Materials::build(def, images)
    }

    /// Der Stuhl in der Bruchbude ist schäbiger als der beim Nachbarn. Draußen gilt ein
    /// eigener Zustand.
    #[test]
    fn kulisse_folgt_ihrer_wohnung() {
        let registry = registry();
        let furn = city_graybox::furnish_registry(&registry, "mini").unwrap().1;
        let layout = registry.district_layout("mini").unwrap();
        let finish = materials(&mut Assets::default()).def.district;
        let worst = |unit: &str| {
            let of = |d: &&DecorPlacement| {
                let meta = layout.place_meta(d.place).unwrap();
                d.building.is_some() && meta.unit_id.as_deref() == Some(unit)
            };
            let states = furn.decor.iter().filter(of);
            let states = states.map(|d| decor_state(&finish, layout, d));
            states.reduce(f32::min).unwrap()
        };
        assert!(worst("a_flat_2") < worst("a_flat_1"));
        assert_eq!(worst("a_flat_1"), finish.furniture);
        let outside = furn.decor.iter().find(|d| d.building.is_none()).unwrap();
        assert_eq!(decor_state(&finish, layout, outside), finish.outside);
    }

    /// Ein Möbel, das in der Simulation verschleißt, tut es auch im Bild, und kein anderes.
    #[test]
    fn zustand_kommt_aus_der_simulation() {
        let furn = city_graybox::furnish_registry(&registry(), "mini")
            .unwrap()
            .1;
        let index = furn
            .placements
            .iter()
            .position(|p| p.object == "a_flat_1_toilet");
        let index = index.expect("Toilette in Wohnung A1");
        let mut app = view_app_with(60.0, false, false, |app| {
            let mut images = Assets::<Image>::default();
            let materials = materials(&mut images);
            app.insert_resource(images)
                .insert_resource(materials)
                .insert_resource(Furniture(furn))
                .insert_resource(mini())
                .init_resource::<Frames>()
                .add_plugins(WearPlugin);
        });
        let states = |app: &App| {
            let images = app.world().resource::<Assets<Image>>();
            app.world().resource::<Materials>().states(images).to_vec()
        };
        app.update();
        let before = states(&app);
        let object = object_id("mini", "a_flat_1_toilet");
        let sim = &mut app.world_mut().resource_mut::<Sim>().0;
        assert!(sim.set_object_condition_for_test(object, 10_000));
        app.update();
        let after = states(&app);
        assert_eq!(before.len(), after.len());
        let changed: Vec<_> = (0..after.len())
            .filter(|&i| before[i] != after[i])
            .collect();
        assert_eq!(changed, [index]);
        assert!(after[index] < before[index] / 5);
    }

    /// Die Türen der Bruchbude sehen schlechter aus als die der anderen Wohnungen.
    #[test]
    fn tueren_wie_ihre_wohnung() {
        let reg = registry();
        let layout = reg.district_layout("mini").unwrap();
        let finish = materials(&mut Assets::default()).def.district;
        let doors = mini();
        let of = |unit: &str| {
            let there = |p| layout.place_meta(p).unwrap().unit_id.as_deref() == Some(unit);
            let door = doors.all.iter();
            let mut door = door.filter(|d| there(d.opening.a) || there(d.opening.b));
            door_state(&finish, layout, door.next().unwrap())
        };
        assert_eq!(of("a_flat_1"), finish.doors);
        assert!(of("a_flat_2") < finish.doors);
    }
}
