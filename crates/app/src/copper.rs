//! What the copper consists of: pads, tracks and zones apart, and which net each object is on.
//!
//! Net names come from the gerbers when they have them. Everything else is traced: copper that
//! touches is one piece, and plated holes join the pieces of different layers.

use crate::gpu::Mesh;
use fab_diff::{Transform, drills, nets};
use fab_geom::{BBox, Contour, Pt};
use fab_import::{Artwork, Layer, Object, ObjectKind, Package, Role, Side, tables::sort_key};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

pub const PADS: usize = 0;
pub const TRACKS: usize = 1;
pub const ZONES: usize = 2;
pub const NO_NET: u32 = u32::MAX;

pub struct Parts {
    /// For each object of the layer: pads, tracks or zones.
    pub class: Vec<usize>,
    /// For each object: index into [`Copper::nets`] or [`NO_NET`].
    pub net: Vec<u32>,
    /// By class.
    pub meshes: [Arc<Mesh>; 3],
}

pub struct Net {
    pub name: String,
    pub pads: usize,
    /// Top of the board first.
    pub layers: Vec<usize>,
    pub bbox: BBox,
}

pub struct Copper {
    pub layers: HashMap<usize, Parts>,
    pub nets: Vec<Net>,
    /// Nets worth listing: named ones by name, then traced ones by size.
    pub order: Vec<u32>,
}

/// Pads, tracks or zones. Some programs draw the border of a zone as lines on top of it.
fn classes(art: &Artwork) -> Vec<usize> {
    const CELL: i32 = 200;
    let cell = |x: i64, y: i64| ((x / 2).div_euclid(CELL as i64), (y / 2).div_euclid(CELL as i64));
    let mut borders = HashSet::new();
    for c in art.objects.iter().filter(|o| o.kind == ObjectKind::Region).flat_map(|o| &o.contours) {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            borders.insert(cell(a.x as i64 + b.x as i64, a.y as i64 + b.y as i64));
        }
    }
    let border = |b: &BBox| {
        let (x, y) = cell(b.min[0] as i64 + b.max[0] as i64, b.min[1] as i64 + b.max[1] as i64);
        (-1..=1).any(|i| (-1..=1).any(|k| borders.contains(&(x + i, y + k))))
    };
    let one = |o: &Object| match o.kind {
        ObjectKind::Region if o.pin.is_none() => ZONES,
        ObjectKind::Line if o.pin.is_none() && border(&o.bbox) => ZONES,
        ObjectKind::Line | ObjectKind::Arc if o.pin.is_none() => TRACKS,
        _ => PADS,
    };
    art.objects.iter().map(one).collect()
}

/// Area of some objects, without what was erased from the layer.
fn mesh<'a>(art: &Artwork, objects: impl Iterator<Item = &'a Object>) -> Arc<Mesh> {
    let contours: Vec<Contour> = objects.filter(|o| o.dark).flat_map(|o| o.contours.iter().cloned()).collect();
    let mut s = fab_geom::union(&contours);
    if art.objects.iter().any(|o| !o.dark) {
        s = fab_geom::intersect(&s, &art.shapes);
    }
    Mesh::new(&s)
}

/// Piece of copper an object belongs to, found from points just inside its edge.
fn piece(c: &nets::Copper, layer: u32, o: &Object) -> Option<usize> {
    let v = o.contours.first()?;
    (0..v.len()).step_by((v.len() / 12).max(1)).find_map(|i| {
        let (a, b) = (v[i], v[(i + 1) % v.len()]);
        let (dx, dy) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
        let k = 2000.0 / dx.hypot(dy).max(1.0);
        let at = |a: i32, b: i32, n: f64| ((a as f64 + b as f64) / 2.0 + n * k) as i32;
        c.piece(layer, Pt::new(at(a.x, b.x, -dy), at(a.y, b.y, dx)))
    })
}

fn own_name<'a>(art: &'a Artwork, o: &Object) -> Option<&'a str> {
    let n = art.nets.get(o.net? as usize)?.as_str();
    (!n.is_empty() && n != "N/C").then_some(n)
}

#[derive(PartialEq, Eq, Hash)]
enum Key {
    Name(String),
    Piece(usize),
}

impl Copper {
    /// `layers` are those of the open set, top of the board first.
    pub fn new(pkg: &Package, layers: &[usize]) -> Copper {
        let all = |i: &&usize| pkg.layers[**i].role.is_copper();
        let copper: Vec<usize> = layers.iter().filter(all).copied().collect();
        let inner = |i: &usize| if let Role::Inner(n) = pkg.layers[*i].role { n } else { 1 };
        let last = copper.iter().map(inner).max().unwrap_or(1) + 1;
        let number = |i: usize| match pkg.layers[i].role {
            Role::Copper(Side::Top) => 1,
            Role::Copper(Side::Bottom) => last,
            _ => inner(&i),
        };
        // Two files for one layer cannot be traced as one, so the first counts.
        let mut numbered: BTreeMap<u32, usize> = BTreeMap::new();
        copper.iter().for_each(|i| {
            numbered.entry(number(*i)).or_insert(*i);
        });

        let files: Vec<&Layer> = layers.iter().map(|i| &pkg.layers[*i]).filter(|l| l.role.is_drill()).collect();
        let vias: Vec<nets::Via> = drills::holes(&files, &Transform::IDENTITY)
            .iter()
            .filter_map(|h| match files[h.file].role {
                Role::Drill { plated: Some(false), .. } => None,
                Role::Drill { span, .. } => Some(nets::Via { at: h.at, d: h.d, span: span.unwrap_or((1, last)) }),
                _ => None,
            })
            .filter(|v| v.span.0 <= v.span.1)
            .collect();
        let shapes: Vec<_> = numbered.iter().map(|(n, i)| (*n, &pkg.layers[*i].art.shapes)).collect();
        let traced = nets::Copper::new(&shapes, &vias);

        let pieces: Vec<Vec<Option<usize>>> = copper
            .par_iter()
            .map(|&i| {
                let n = number(i);
                let own = numbered[&n] == i;
                let find = |o: &Object| if own && o.dark { piece(&traced, n, o) } else { None };
                pkg.layers[i].art.objects.par_iter().map(find).collect()
            })
            .collect();

        // Unnamed copper takes the most common name of what it is connected to.
        let mut names: HashMap<usize, BTreeMap<&str, usize>> = HashMap::new();
        for (i, p) in copper.iter().zip(&pieces) {
            let art = &pkg.layers[*i].art;
            for (o, p) in art.objects.iter().zip(p) {
                if let (Some(p), Some(n)) = (p, own_name(art, o)) {
                    *names.entry(*p).or_default().entry(n).or_default() += 1;
                }
            }
        }
        let names: HashMap<usize, &str> =
            names.into_iter().filter_map(|(p, n)| Some((p, n.into_iter().max_by_key(|e| e.1)?.0))).collect();

        #[derive(Default)]
        struct Found {
            name: Option<String>,
            pin: Option<String>,
            pads: HashSet<(i32, i32)>,
            layers: BTreeSet<usize>,
            bbox: Option<BBox>,
        }
        let mut ids: HashMap<Key, u32> = HashMap::new();
        let mut found: Vec<Found> = Vec::new();
        let mut parts = Vec::new();
        for (place, (&i, pieces)) in copper.iter().zip(&pieces).enumerate() {
            let art = &pkg.layers[i].art;
            let class = classes(art);
            let mut net = vec![NO_NET; art.objects.len()];
            for (k, (o, p)) in art.objects.iter().zip(pieces).enumerate().filter(|e| e.1.0.dark) {
                let name = own_name(art, o).or_else(|| names.get(&(*p)?).copied());
                let key = match (name, p) {
                    (Some(n), _) => Key::Name(n.to_string()),
                    (None, Some(p)) => Key::Piece(*p),
                    _ => continue,
                };
                let id = *ids.entry(key).or_insert_with(|| {
                    found.push(Found { name: name.map(str::to_string), ..Found::default() });
                    found.len() as u32 - 1
                });
                net[k] = id;
                let f = &mut found[id as usize];
                f.layers.insert(place);
                f.bbox.get_or_insert(BBox::EMPTY).join(&o.bbox);
                if class[k] == PADS {
                    let c = fab_diff::align::centre(&o.bbox);
                    f.pads.insert((c.x, c.y));
                }
                if f.pin.is_none() {
                    f.pin = o.pin.map(|q| art.pins[q as usize].clone());
                }
            }
            parts.push((i, class, net));
        }
        let mut order: Vec<u32> = (0..found.len() as u32)
            .filter(|i| found[*i as usize].name.is_some() || found[*i as usize].pads.len() > 1)
            .collect();
        order.sort_by_cached_key(|i| {
            let f = &found[*i as usize];
            match &f.name {
                Some(n) => (false, sort_key(n), 0),
                None => (true, sort_key(""), usize::MAX - f.pads.len()),
            }
        });
        let mut nets: Vec<Net> = found
            .into_iter()
            .map(|f| Net {
                name: f.name.or(f.pin.map(|p| format!("At {p}"))).unwrap_or_default(),
                pads: f.pads.len(),
                layers: f.layers.into_iter().map(|p| copper[p]).collect(),
                bbox: f.bbox.unwrap_or(BBox::EMPTY),
            })
            .collect();
        let unnamed: Vec<u32> = order.iter().copied().filter(|i| nets[*i as usize].name.is_empty()).collect();
        for (k, i) in unnamed.into_iter().enumerate() {
            nets[i as usize].name = format!("Unnamed {}", k + 1);
        }
        let layers = parts
            .into_par_iter()
            .map(|(i, class, net)| {
                let art = &pkg.layers[i].art;
                let of = |c: usize| mesh(art, art.objects.iter().zip(&class).filter(|e| *e.1 == c).map(|e| e.0));
                let meshes = [of(PADS), of(TRACKS), of(ZONES)];
                (i, Parts { class, net, meshes })
            })
            .collect();
        Copper { layers, nets, order }
    }

    /// Copper of a net by layer and class.
    pub fn highlight(&self, pkg: &Package, net: u32) -> Vec<(usize, usize, Arc<Mesh>)> {
        let mut jobs = Vec::new();
        for &i in &self.nets[net as usize].layers {
            jobs.extend([ZONES, TRACKS, PADS].map(|c| (i, c)));
        }
        jobs.into_par_iter()
            .filter_map(|(i, c)| {
                let (p, art) = (&self.layers[&i], &pkg.layers[i].art);
                let mine: Vec<&Object> =
                    (0..p.net.len()).filter(|k| p.net[*k] == net && p.class[*k] == c).map(|k| &art.objects[k]).collect();
                (!mine.is_empty()).then(|| (i, c, mesh(art, mine.into_iter())))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.3*%\n%ADD11C,1.6*%\n";

    fn load(name: &str, top: &str, bottom: &str) -> Copper {
        let dir = std::env::temp_dir().join(format!("copper-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |f: &str, t: String| std::fs::write(dir.join(f), t).unwrap();
        put("a.gtl", format!("%TF.FileFunction,Copper,L1,Top*%\n{HEAD}{top}M02*\n"));
        put("a.gbl", format!("%TF.FileFunction,Copper,L2,Bot*%\n{HEAD}{bottom}M02*\n"));
        put("a.drl", "M48\nMETRIC\nT1C0.800\n%\nG90\nT1\nX10.000Y10.000\nM30\n".into());
        let pkg = fab_import::load(&[dir.clone()], &Default::default());
        std::fs::remove_dir_all(&dir).unwrap();
        let layers: Vec<usize> = (0..pkg.layers.len()).collect();
        Copper::new(&pkg, &layers)
    }

    /// Pads at 10,10 and 20,10 with a track, and one pad apart at 30,10.
    const TOP: &str = "D11*\nX10000000Y10000000D03*\nX20000000Y10000000D03*\nX30000000Y10000000D03*\nD10*\nX10000000Y10000000D02*\nX20000000Y10000000D01*\n";
    /// Via pad, and a zone around it with its border drawn as lines.
    const BOTTOM: &str = "D11*\nX10000000Y10000000D03*\nG36*\nX5000000Y5000000D02*\nX15000000Y5000000D01*\nX15000000Y15000000D01*\nX5000000Y15000000D01*\nX5000000Y5000000D01*\nG37*\nD10*\nX5000000Y5000000D02*\nX15000000Y5000000D01*\n";

    #[test]
    fn traces_without_names() {
        let c = load("plain", TOP, BOTTOM);
        assert_eq!(c.order.len(), 1, "one net with several pads");
        let n = &c.nets[c.order[0] as usize];
        assert_eq!((n.pads, n.layers.len()), (2, 2));
        assert_eq!(n.name, "Unnamed 1");
    }

    #[test]
    fn tells_tracks_from_zones() {
        let c = load("classes", TOP, BOTTOM);
        let mut v: Vec<Vec<usize>> = c.layers.values().map(|p| p.class.clone()).collect();
        v.sort();
        assert_eq!(v, [vec![PADS, PADS, PADS, TRACKS], vec![PADS, ZONES, ZONES]]);
    }

    #[test]
    fn unnamed_copper_takes_the_name_it_touches() {
        let c = load("names", &format!("%TO.N,GND*%\n{TOP}"), BOTTOM);
        assert_eq!(c.nets.len(), 1);
        assert_eq!((c.nets[0].name.as_str(), c.nets[0].layers.len()), ("GND", 2));
    }
}
