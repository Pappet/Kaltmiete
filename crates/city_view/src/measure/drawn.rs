//! Was die Grafikkarte in einer Szene zu zeichnen hat, je Gruppe (Issue #275).
//!
//! Gezählt wird ein einziges Mal, beim Einlaufen: Im Messfenster kostete es Zeit. Kamera und
//! Viertel stehen in jeder Szene still, nur Bewohner und Türen ändern sich danach noch.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::camera::visibility::{CascadesVisibleEntities, VisibleEntities};
use bevy::core_pipeline::core_3d::{Opaque3d, Transparent3d};
use bevy::ecs::system::SystemParam;
use bevy::pbr::Shadow;
use bevy::prelude::*;
use bevy::render::mesh::{RenderMesh, RenderMeshBufferInfo};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::{BinnedPhaseItem, ViewBinnedRenderPhases, ViewSortedRenderPhases};
use bevy::render::{Render, RenderApp, RenderSystems};
use serde::{Deserialize, Serialize};

/// Alles, was eine Szene in einem Bild zeichnet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// Je Gruppe, nach Namen.
    pub groups: BTreeMap<String, GroupLoad>,
    /// Zeichenaufrufe für deckende und durchsichtige Flächen und für beide Stufen der
    /// Schattenkarte zusammen.
    pub opaque_calls: u32,
    pub transparent_calls: u32,
    pub shadow_calls: u32,
}

/// Meshes und Dreiecke einer Gruppe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupLoad {
    /// Im Sichtkegel der Kamera, auch hinter Wänden.
    pub meshes: u32,
    pub triangles: u32,
    /// Für die Schattenkarte, alle Stufen zusammen.
    pub shadow_meshes: u32,
    pub shadow_triangles: u32,
}

/// Zahlen, die nur das Zeichnen kennt.
#[derive(Clone, Debug, Default)]
struct Counted {
    triangles: HashMap<AssetId<Mesh>, u32>,
    calls: [u32; 3],
}

/// Auftrag an das Zeichnen und seine Antwort.
#[derive(Clone, Debug, Default)]
enum Order {
    #[default]
    Idle,
    Asked,
    Done(Counted),
}

#[derive(Resource, Clone, Default)]
struct Desk(Arc<Mutex<Order>>);

pub fn plugin(app: &mut App) {
    let desk = Desk::default();
    app.insert_resource(desk.clone());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        let count = count
            .after(RenderSystems::Prepare)
            .before(RenderSystems::Render);
        render.insert_resource(desk).add_systems(Render, count);
    }
}

fn binned_calls<T: BinnedPhaseItem>(phases: &ViewBinnedRenderPhases<T>) -> u32 {
    let calls = phases.values().map(|p| {
        let single = p.unbatchable_meshes.values().map(|m| m.entities.len());
        p.multidrawable_meshes.len() + p.batchable_meshes.len() + single.sum::<usize>()
    });
    calls.sum::<usize>() as u32
}

fn count(
    desk: Res<Desk>,
    meshes: Res<RenderAssets<RenderMesh>>,
    opaque: Res<ViewBinnedRenderPhases<Opaque3d>>,
    shadow: Res<ViewBinnedRenderPhases<Shadow>>,
    transparent: Res<ViewSortedRenderPhases<Transparent3d>>,
) {
    let mut order = desk.0.lock().unwrap_or_else(PoisonError::into_inner);
    if !matches!(*order, Order::Asked) {
        return;
    }
    let triangles = meshes.iter().map(|(id, mesh)| {
        let corners = match mesh.buffer_info {
            RenderMeshBufferInfo::Indexed { count, .. } => count,
            RenderMeshBufferInfo::NonIndexed => mesh.vertex_count,
        };
        (id, corners / 3)
    });
    let transparent: usize = transparent.values().map(|p| p.items.len()).sum();
    *order = Order::Done(Counted {
        triangles: triangles.collect(),
        calls: [
            binned_calls(&opaque),
            transparent as u32,
            binned_calls(&shadow),
        ],
    });
}

/// Gruppe nach dem Namen der Entity; was keinen hat, sind vor allem Figuren.
fn group_of(name: Option<&str>) -> &'static str {
    let Some(name) = name else {
        return "Figuren und Übriges";
    };
    match name.split(' ').next().unwrap_or_default() {
        "graubox" => "Graubox",
        "modell" | "schatten" => "Möbel",
        "kulisse" => "Kulisse",
        "tür" | "türblatt" | "zargen" => "Türen",
        _ => "Figuren und Übriges",
    }
}

/// Zählt auf Verlangen.
#[derive(SystemParam)]
pub struct Counting<'w, 's> {
    desk: Res<'w, Desk>,
    cameras: Query<'w, 's, &'static VisibleEntities, With<Camera3d>>,
    lights: Query<'w, 's, &'static CascadesVisibleEntities>,
    meshes: Query<'w, 's, (&'static Mesh3d, Option<&'static Name>)>,
}

impl Counting<'_, '_> {
    /// Gibt den Auftrag, sobald `wanted`, und liefert ein oder zwei Bilder später einmal die
    /// Zahlen. Ohne Zeichnen (Tests) kommt keine Antwort.
    pub fn frame(&self, wanted: bool) -> Option<Drawing> {
        let mut order = self.desk.0.lock().unwrap_or_else(PoisonError::into_inner);
        match std::mem::take(&mut *order) {
            Order::Idle if wanted => *order = Order::Asked,
            Order::Idle => {}
            Order::Asked => *order = Order::Asked,
            Order::Done(counted) => return Some(self.grouped(&counted)),
        }
        None
    }

    fn grouped(&self, counted: &Counted) -> Drawing {
        let [opaque_calls, transparent_calls, shadow_calls] = counted.calls;
        let mut out = Drawing {
            opaque_calls,
            transparent_calls,
            shadow_calls,
            ..default()
        };
        let mut add = |entity: Entity, shadow: bool| {
            let Ok((mesh, name)) = self.meshes.get(entity) else {
                return;
            };
            let triangles = counted.triangles.get(&mesh.id()).copied().unwrap_or(0);
            let group = group_of(name.map(Name::as_str)).to_owned();
            let load = out.groups.entry(group).or_default();
            let (meshes, sum) = match shadow {
                true => (&mut load.shadow_meshes, &mut load.shadow_triangles),
                false => (&mut load.meshes, &mut load.triangles),
            };
            *meshes += 1;
            *sum += triangles;
        };
        let seen = self.cameras.iter().flat_map(|v| v.entities.values());
        seen.flatten().for_each(|&entity| add(entity, false));
        let cascades = self.lights.iter().flat_map(|l| l.entities.values());
        let casters = cascades.flatten().flat_map(|c| &c.entities);
        casters.for_each(|&entity| add(entity, true));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gruppen_nach_namen() {
        for (name, group) in [
            (Some("kulisse house_a 1"), "Kulisse"),
            (Some("kulisse schatten aussen 0"), "Kulisse"),
            (Some("schatten house_a 1"), "Möbel"),
            (Some("türblatt a b"), "Türen"),
            (Some("tram"), "Figuren und Übriges"),
            (None, "Figuren und Übriges"),
        ] {
            assert_eq!(group_of(name), group, "{name:?}");
        }
    }

    /// Ohne Antwort bleibt der Auftrag liegen; mit ihr kommt das Ergebnis einmal.
    #[test]
    fn zaehlt_einmal() {
        #[derive(Resource, Default)]
        struct Got(Vec<Option<Drawing>>);
        let mut app = App::new();
        app.add_plugins(plugin).init_resource::<Got>();
        let mesh = Handle::<Mesh>::default();
        let id = mesh.id();
        let name = Name::new("kulisse house_a 0");
        let mesh = app.world_mut().spawn((name, Mesh3d(mesh))).id();
        let mut seen = VisibleEntities::default();
        seen.entities
            .entry(id_of::<Mesh3d>())
            .or_default()
            .push(mesh);
        app.world_mut().spawn((Camera3d::default(), seen));
        app.add_systems(Update, |counting: Counting, mut got: ResMut<Got>| {
            let wanted = got.0.is_empty();
            got.0.push(counting.frame(wanted));
        });
        app.update();
        app.update();
        let desk = app.world().resource::<Desk>().clone();
        *desk.0.lock().unwrap() = Order::Done(Counted {
            triangles: HashMap::from([(id, 70)]),
            calls: [3, 2, 1],
        });
        app.update();
        app.update();
        let got = &app.world().resource::<Got>().0;
        assert_eq!((&got[0], &got[1], &got[3]), (&None, &None, &None));
        let drawing = got[2].as_ref().unwrap();
        let load = drawing.groups["Kulisse"];
        assert_eq!(
            (load.meshes, load.triangles, load.shadow_meshes),
            (1, 70, 0)
        );
        assert_eq!(drawing.opaque_calls, 3);
    }

    fn id_of<T: 'static>() -> std::any::TypeId {
        std::any::TypeId::of::<T>()
    }
}
