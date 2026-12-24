use super::*;
use crate::world::SimWorld;
use std::path::Path;

fn registry() -> Registry {
    Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content")).unwrap()
}

fn required(registry: &Registry) -> Vec<(String, u32)> {
    let sim = SimWorld::new(1, registry);
    let map = sim.world().resource::<RequiredObjects>().0.clone();
    map.into_iter().collect()
}

fn expect(pairs: &[(&str, u32)]) -> Vec<(String, u32)> {
    pairs.iter().map(|(ty, p)| ((*ty).into(), *p)).collect()
}

/// Heizkörper, Wasserhahn und Herd; Bett, Toilette und Dusche nicht (Festlegung 16 aus #61).
#[test]
fn shipped_required_objects() {
    assert_eq!(
        required(&registry()),
        expect(&[("faucet", 20), ("radiator", 40), ("stove", 20)])
    );
}

/// Der Wasserhahn trägt `water` und `washing`, die Dusche nur `washing`: Trägt
/// ein Typ mehrere Pflicht-Tags, gilt der höchste Satz, gleich in welcher
/// Reihenfolge sie stehen.
#[test]
fn highest_rate_of_several_tags_applies() {
    let mut registry = registry();
    for (water, washing, faucet) in [(20, 30, 30), (30, 20, 30)] {
        registry.balance.rent_reduction.required =
            [("water".to_owned(), water), ("washing".to_owned(), washing)].into();
        assert_eq!(
            required(&registry),
            expect(&[("faucet", faucet), ("shower", washing)])
        );
    }
}
