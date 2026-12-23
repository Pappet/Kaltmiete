//! Auf welcher Seite einer Öffnung man steht (`Opening::from_to`).

use city_content::Registry;
use city_core::Vec3;
use city_graybox::coords::meters_to_mm;
use city_graybox::{Space, WallAxis};
use std::path::Path;

/// 0,3 m vor jeder der 60 Öffnungen in `mini` steht man im Rechteck des ersten
/// Orts und will in den zweiten, von der anderen Seite umgekehrt.
#[test]
fn from_to_names_the_space_underfoot() {
    let reg = Registry::load_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content"))
        .expect("Content muss laden und die Validierung bestehen");
    let (def, layout) = (reg.district("mini"), reg.district_layout("mini"));
    let (def, layout) = (def.unwrap(), layout.unwrap());
    let gb = city_graybox::build(def, layout);
    let (spaces, _) = city_graybox::spaces(def, layout);
    assert_eq!(gb.openings.len(), 60);
    let mut a_first = 0;
    for o in &gb.openings {
        let c = o.center();
        for off in [-0.3, 0.3] {
            let foot = match o.edge.axis {
                WallAxis::AlongX => Vec3::new(c.x, c.y, c.z + off),
                WallAxis::AlongZ => Vec3::new(c.x + off, c.y, c.z),
            };
            let (x, z) = (meters_to_mm(foot.x.into()), meters_to_mm(foot.z.into()));
            let under = |s: &&Space| {
                let r = s.rect;
                [o.a, o.b].contains(&s.place) && r.x0 < x && x < r.x1 && r.y0 < z && z < r.y1
            };
            let here: Vec<_> = spaces.iter().filter(under).map(|s| s.place).collect();
            let (from, to) = o.from_to(foot);
            assert_eq!(here, [from], "{} | {}", o.a_key, o.b_key);
            assert_eq!(to, if from == o.a { o.b } else { o.a });
        }
        a_first += usize::from(o.a_first);
    }
    assert!((10..50).contains(&a_first), "beide Fälle: {a_first}");
}
