//! Modelle der Waren, die lose liegen oder in der Hand sein können (Issue #127, Notiz 0089).
//!
//! `GoodsDef::model` nennt das GLB. Gelesen wird es mit den Möbeln beim Start; ohne Datei zeigt
//! [`crate::loose`] einen Quader.

use city_content::{GoodsDef, SERVING_TAG};

use super::*;

/// Was als einzelnes Stück zu sehen ist: was herumliegen kann, und Glas oder Teller vom Tresen in
/// seiner Hand ([`crate::carry`]). Andere Portionsware ohne Größe bleibt in Tasche und Möbel, die
/// Kiste des Kistenjobs zeichnet [`crate::gig_crates`].
fn is_shown(good: &GoodsDef) -> bool {
    let has = |tag: &str| good.tags.iter().any(|t| t == tag);
    (good.size.is_some() || has(SERVING_TAG)) && !has(GIG_CRATE_TAG)
}

impl ModelSet {
    /// Liest die Modelle der Waren; `file` wie bei [`Self::read`]. Waren können sich eine Datei
    /// teilen, sie ist dann nur einmal da und fehlt auch nur einmal.
    pub(super) fn read_goods(
        &mut self,
        registry: &Registry,
        file: impl Fn(&str) -> Result<Option<Vec<u8>>, String>,
        report: &mut Report,
    ) {
        let mut files: BTreeMap<&str, Option<Arc<Model>>> = BTreeMap::new();
        for (id, good) in registry.goods.iter().filter(|(_, g)| is_shown(g)) {
            let Some(path) = good.model.as_deref() else {
                continue;
            };
            let model = files.entry(path).or_insert_with(|| {
                let read = || file(path)?.map(|b| Model::read(&b)).transpose();
                match read() {
                    Ok(Some(model)) => return Some(Arc::new(model)),
                    Ok(None) => report.missing.push(path.to_owned()),
                    Err(e) => report.broken.push(format!("{path}: {e}")),
                }
                None
            });
            if let Some(model) = model {
                self.goods.insert(id.to_string(), model.clone());
            }
        }
    }

    /// Modell einer Ware; ohne bleibt sie ein Quader.
    pub fn good(&self, good: &str) -> Option<&Model> {
        self.goods.get(good).map(Arc::as_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jede Ware mit Größe nennt im Content ein Modell mit Quelle (Issue #271). Eine fehlende
    /// oder defekte Datei wird einmal gemeldet, und die Ware bleibt ein Quader.
    #[test]
    fn waren_haben_ein_modell() {
        let registry = crate::walk_tests::registry();
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sources");
        // Auch die Kiste des Kistenjobs, die `read_carton` liest.
        for good in registry.goods.values().filter(|g| g.size.is_some()) {
            let path = good
                .model
                .as_deref()
                .unwrap_or_else(|| panic!("{}", good.id));
            let source = sources.join(path).with_extension("sculta");
            assert!(source.is_file(), "{}: {}", good.id, source.display());
        }
        let (mut set, mut report) = (ModelSet::default(), Report::default());
        let file = |path: &str| match path {
            "props/clutter/soda_can.glb" => Ok(Some(b"glTF".to_vec())),
            _ => Ok(None),
        };
        set.read_goods(&registry, file, &mut report);
        assert!(set.good("beer_empty").is_none() && set.good("lemonade_empty").is_none());
        let bottles = report.missing.iter().filter(|m| m.contains("beer_bottle"));
        assert_eq!(bottles.count(), 1, "voll und leer teilen sich die Datei");
        assert_eq!(report.broken.len(), 1, "{report:?}");
    }
}
