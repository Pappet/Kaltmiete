//! Modelle, die der Content nennt. Die GLBs liegen nicht im Repository; geprüft wird, dass
//! es zu jedem Pfad eine Quelle gibt, aus der `scripts/build-assets.sh` es baut.

use city_content::Registry;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registry() -> Registry {
    Registry::load_dir(root().join("content")).expect("Content muss laden")
}

/// Was lose liegen oder in der Hand sein kann (Notiz 0046), nennt ein Modell. Ohne `size`
/// ist es Portionsware und erscheint nie einzeln.
#[test]
fn jede_ware_mit_groesse_nennt_ein_modell() {
    let registry = registry();
    let (sized, bulk): (Vec<_>, Vec<_>) = registry.goods.values().partition(|g| g.size.is_some());
    for good in &sized {
        assert!(good.model.is_some(), "`{}` ohne Modell", good.id);
    }
    let bulk: Vec<&str> = bulk.iter().map(|g| g.id.as_str()).collect();
    // Was die Kneipe ausschenkt, verlässt sie nicht (Notiz 0107).
    let (pub_goods, bulk): (Vec<_>, Vec<_>) = bulk.into_iter().partition(|g| g.starts_with("pub_"));
    assert_eq!(pub_goods.len(), 5, "{pub_goods:?}");
    assert_eq!(bulk, ["food_parcel", "groceries", "ready_meal"]);
}

/// Zu jedem Modell aus dem Content gibt es eine Sculta-Quelle, auch zu jedem Prop der
/// Kulisse.
#[test]
fn jedes_modell_hat_eine_quelle() {
    let registry = registry();
    let objects = registry.objects.values().map(|o| o.model.as_str());
    let goods = registry.goods.values().filter_map(|g| g.model.as_deref());
    let props = registry.decor.props.values().map(|p| p.model.as_str());
    let models = objects.filter(|m| !m.is_empty()).chain(goods).chain(props);
    let mut checked = 0;
    for model in models {
        let stem = model.strip_suffix(".glb");
        let stem = stem.unwrap_or_else(|| panic!("`{model}` ist kein GLB"));
        let source = root().join("assets/sources").join(format!("{stem}.sculta"));
        assert!(source.is_file(), "keine Quelle zu `{model}`");
        checked += 1;
    }
    assert!(checked > 200, "nur {checked} Modelle");
}
