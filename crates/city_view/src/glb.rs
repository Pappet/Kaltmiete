//! Gemeinsames Lesen von GLB-Dateien für Modelle ([`crate::models`]) und Figuren
//! ([`crate::figures`]).
//!
//! Die Dateien liegen nur lokal und können alt, abgebrochen oder falsch gebaut sein.
//! Deshalb gibt hier jeder Fehler einen Grund zurück und keine Panik.

use std::panic::catch_unwind;

use bevy::prelude::*;
use gltf::accessor::{DataType, Dimensions};

/// So tief darf ein Baum aus Knoten sein; die Crate `gltf` prüft nicht auf Kreise.
pub const MAX_DEPTH: usize = 32;

/// Öffnet ein GLB und wertet es mit `parse` aus, das Dokument und Puffer bekommt.
pub fn read<T>(
    bytes: &[u8],
    parse: fn(&gltf::Document, &[u8]) -> Result<T, String>,
) -> Result<T, String> {
    let read = || {
        let (document, blob) = open(bytes).map_err(|e| format!("kein lesbares GLB: {e}"))?;
        parse(&document, &blob)
    };
    // Für Verweise ins Leere, die weder `open` noch die Crate `gltf` bemerkt.
    catch_unwind(read).unwrap_or_else(|_| Err("kein lesbares GLB".into()))
}

fn open(bytes: &[u8]) -> Result<(gltf::Document, Vec<u8>), String> {
    let glb = gltf::binary::Glb::from_slice(bytes).map_err(|e| e.to_string())?;
    let root = gltf::json::Root::from_slice(&glb.json).map_err(|e| e.to_string())?;
    if let Some(what) = dangling(&root) {
        return Err(format!("verweist auf {what}"));
    }
    let document = gltf::Document::from_json(root).map_err(|e| e.to_string())?;
    Ok((document, glb.bin.unwrap_or_default().into_owned()))
}

/// Woran die Crate `gltf` mit einer Panik abbricht: Den Positionen folgt sie schon beim
/// Prüfen, das Ziel eines Clips prüft sie gar nicht.
fn dangling(root: &gltf::json::Root) -> Option<&'static str> {
    use gltf::json::validation::Checked::{Invalid, Valid};
    let positions = Valid(gltf::Semantic::Positions);
    let mut primitives = root.meshes.iter().flat_map(|mesh| &mesh.primitives);
    if primitives.any(|p| {
        let index = p.attributes.get(&positions);
        index.is_some_and(|i| i.value() >= root.accessors.len())
    }) {
        return Some("Positionen, die es nicht gibt");
    }
    let mut targets = root.animations.iter().flat_map(|a| &a.channels);
    targets.find_map(|channel| match &channel.target {
        t if t.node.value() >= root.nodes.len() => Some("einen Knoten, den es nicht gibt"),
        t if t.path == Invalid => Some("eine unbekannte Eigenschaft eines Knotens"),
        _ => None,
    })
}

/// Die Szene, die gilt.
pub fn scene(document: &gltf::Document) -> Result<gltf::Scene<'_>, String> {
    let scene = document.default_scene();
    let scene = scene.or_else(|| document.scenes().next());
    scene.ok_or("keine Szene".into())
}

/// Bytes je Element eines Accessors. Die Leser der Crate `gltf` prüfen die Grenzen nicht
/// alle und brechen bei defekten Dateien mit einer Panik ab.
fn elements<'a>(
    accessor: &gltf::Accessor,
    blob: &'a [u8],
) -> Result<impl Iterator<Item = &'a [u8]> + use<'a>, String> {
    if accessor.sparse().is_some() {
        return Err("dünn besetzt, das kann die Ansicht nicht".into());
    }
    let view = accessor.view().ok_or("ohne Daten")?;
    if !matches!(view.buffer().source(), gltf::buffer::Source::Bin) {
        return Err("Daten liegen nicht in der Datei".into());
    }
    let size = accessor.size();
    let stride = view.stride().unwrap_or(size);
    if stride < size {
        return Err("Elemente überlappen".into());
    }
    let count = accessor.count();
    let data = (|| {
        let view = blob.get(view.offset()..view.offset().checked_add(view.length())?)?;
        let len = count
            .checked_sub(1)?
            .checked_mul(stride)?
            .checked_add(size)?;
        view.get(accessor.offset()..accessor.offset().checked_add(len)?)
    })();
    let data = data.ok_or("Daten reichen über den Puffer hinaus")?;
    Ok(data.chunks(stride).map(move |chunk| &chunk[..size]))
}

fn f32_at(bytes: &[u8]) -> f32 {
    f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn u16_at(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

pub fn vectors(accessor: &gltf::Accessor, blob: &[u8]) -> Result<Vec<Vec3>, String> {
    if (accessor.data_type(), accessor.dimensions()) != (DataType::F32, Dimensions::Vec3) {
        return Err("keine drei Kommazahlen je Ecke".into());
    }
    Ok(floats(accessor, blob)?
        .into_iter()
        .map(Vec3::from)
        .collect())
}

/// `N` Kommazahlen je Element, auch wenn sie als normierte ganze Zahlen abgelegt sind.
pub fn floats<const N: usize>(
    accessor: &gltf::Accessor,
    blob: &[u8],
) -> Result<Vec<[f32; N]>, String> {
    let found = accessor.dimensions().multiplicity();
    if found != N {
        return Err(format!("{found} statt {N} Zahlen je Element"));
    }
    let (size, number): (usize, fn(&[u8]) -> f32) =
        match (accessor.data_type(), accessor.normalized()) {
            (DataType::F32, _) => (4, f32_at),
            (DataType::U8, true) => (1, |b| f32::from(b[0]) / f32::from(u8::MAX)),
            (DataType::U16, true) => (2, |b| f32::from(u16_at(b)) / f32::from(u16::MAX)),
            _ => return Err("keine Kommazahlen".into()),
        };
    let element = |b: &[u8]| std::array::from_fn(|i| number(&b[i * size..]));
    Ok(elements(accessor, blob)?.map(element).collect())
}

/// Vier kleine ganze Zahlen je Element.
pub fn quadruples(accessor: &gltf::Accessor, blob: &[u8]) -> Result<Vec<[u16; 4]>, String> {
    let element: fn(&[u8]) -> [u16; 4] = match (accessor.data_type(), accessor.dimensions()) {
        (DataType::U8, Dimensions::Vec4) => |b| std::array::from_fn(|i| u16::from(b[i])),
        (DataType::U16, Dimensions::Vec4) => |b| std::array::from_fn(|i| u16_at(&b[2 * i..])),
        _ => return Err("keine vier ganzen Zahlen je Ecke".into()),
    };
    Ok(elements(accessor, blob)?.map(element).collect())
}

fn indices(accessor: &gltf::Accessor, blob: &[u8]) -> Result<Vec<u32>, String> {
    let index: fn(&[u8]) -> u32 = match (accessor.data_type(), accessor.dimensions()) {
        (DataType::U8, Dimensions::Scalar) => |b| u32::from(b[0]),
        (DataType::U16, Dimensions::Scalar) => |b| u32::from(u16_at(b)),
        (DataType::U32, Dimensions::Scalar) => |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => return Err("keine ganzen Zahlen".into()),
    };
    Ok(elements(accessor, blob)?.map(index).collect())
}

/// Was `of` aus einem Attribut liest, das es geben muss; `name` steht in der Meldung.
pub fn attribute<T>(
    primitive: &gltf::Primitive,
    (semantic, name): (gltf::Semantic, &str),
    of: impl FnOnce(&gltf::Accessor) -> Result<T, String>,
) -> Result<T, String> {
    let accessor = primitive.get(&semantic).ok_or(format!("ohne {name}"))?;
    of(&accessor).map_err(|e| format!("{name}: {e}"))
}

/// Dreiecke eines Primitivs mit `count` Ecken.
pub fn triangles(
    primitive: &gltf::Primitive,
    count: usize,
    blob: &[u8],
) -> Result<Vec<[u32; 3]>, String> {
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return Err("besteht nicht aus Dreiecken".into());
    }
    let count = u32::try_from(count).map_err(|_| "zu viele Ecken")?;
    let indices = match primitive.indices() {
        Some(accessor) => indices(&accessor, blob).map_err(|e| format!("Indizes: {e}"))?,
        None => (0..count).collect(),
    };
    let (triangles, rest) = indices.as_chunks::<3>();
    if triangles.is_empty() || !rest.is_empty() {
        return Err("keine ganzen Dreiecke".into());
    }
    if let Some(i) = indices.iter().find(|&&i| i >= count) {
        return Err(format!("Index {i} bei {count} Ecken"));
    }
    Ok(triangles.to_vec())
}

/// GLB aus JSON und Puffer, damit Tests beides verderben können.
#[cfg(test)]
pub(crate) fn pack(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
    let pad = |mut data: Vec<u8>, with: u8| {
        data.resize(data.len().next_multiple_of(4), with);
        data
    };
    let chunks = [
        (0x4E4F_534A_u32, pad(json.to_string().into_bytes(), b' ')),
        (0x004E_4942, pad(bin.to_vec(), 0)),
    ];
    let len = 12 + chunks.iter().map(|(_, c)| 8 + c.len()).sum::<usize>();
    let mut out = b"glTF".to_vec();
    out.extend(2_u32.to_le_bytes());
    out.extend((len as u32).to_le_bytes());
    for (kind, data) in chunks {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Was weder `open` noch der Leser bemerkt, darf die Ansicht nicht beenden.
    #[test]
    fn panik_wird_zur_meldung() {
        let glb = pack(&serde_json::json!({ "asset": { "version": "2.0" } }), &[]);
        assert_eq!(read(&glb, |_, _| Ok(1)), Ok(1));
        let caught = read::<()>(&glb, |_, _| panic!("Absicht"));
        assert_eq!(caught, Err("kein lesbares GLB".into()));
    }
}
