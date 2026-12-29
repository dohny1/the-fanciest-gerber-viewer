//! Connectivity check: did a change break or short anything?
//!
//! Copper areas of a layer that touch are one piece already. Plated holes join pieces of
//! different layers. Pads of the old package are then looked up in both results: pads that were
//! joined must still be joined, and pads that were apart must still be apart.

use crate::{Change, Level, Topic};
use fab_geom::{BBox, Locator, NM_PER_MM, Pt, Shapes, p};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub struct Via {
    pub at: Pt,
    pub d: i32,
    /// First and last copper layer it joins.
    pub span: (u32, u32),
}

pub struct Pad {
    pub layer: u32,
    pub at: Pt,
    /// Where the same pad is in the new package.
    pub new_at: Pt,
    pub bbox: BBox,
    pub pin: Option<String>,
    pub net: Option<String>,
}

/// Copper of one package: joined pieces across all layers.
pub struct Copper {
    locators: BTreeMap<u32, (Locator, usize)>,
    parent: Vec<usize>,
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

impl Copper {
    pub fn new(layers: &[(u32, &Shapes)], vias: &[Via]) -> Self {
        let built: Vec<(u32, Locator)> =
            layers.par_iter().map(|(n, s)| (*n, Locator::new(s))).collect();
        let mut locators = BTreeMap::new();
        let mut total = 0;
        for ((n, l), (_, s)) in built.into_iter().zip(layers) {
            locators.insert(n, (l, total));
            total += s.len();
        }
        let mut c = Copper { locators, parent: (0..total).collect() };
        let touched: Vec<Vec<usize>> = vias.par_iter().map(|v| c.touched(v)).collect();
        for t in touched {
            for w in t.windows(2) {
                let (a, b) = (root(&mut c.parent, w[0]), root(&mut c.parent, w[1]));
                c.parent[a] = b;
            }
        }
        for i in 0..total {
            c.parent[i] = root(&mut c.parent, i);
        }
        c
    }

    /// Pieces the wall of a plated hole touches.
    fn touched(&self, v: &Via) -> Vec<usize> {
        let mut out = Vec::new();
        for (_, (l, base)) in self.locators.range(v.span.0..=v.span.1) {
            let r = v.d as f64 / 2.0;
            let rim = (0..8).map(|i| {
                let (s, c) = (i as f64 * std::f64::consts::FRAC_PI_4).sin_cos();
                Pt::new(v.at.x + (c * r) as i32, v.at.y + (s * r) as i32)
            });
            for q in std::iter::once(v.at).chain(rim) {
                if let Some(i) = l.find(q) {
                    let i = base + i as usize;
                    if !out.contains(&i) {
                        out.push(i);
                    }
                }
            }
        }
        out
    }

    /// Connected copper on one layer alone, without going through holes.
    fn shape(&self, layer: u32, at: Pt) -> Option<u32> {
        self.locators.get(&layer)?.0.find(at)
    }

    pub fn piece(&self, layer: u32, at: Pt) -> Option<usize> {
        let (l, base) = self.locators.get(&layer)?;
        l.find(at).map(|i| self.parent[base + i as usize])
    }
}

/// Most common value.
fn common<'a>(v: impl Iterator<Item = &'a String>) -> Option<String> {
    let mut n: BTreeMap<&String, usize> = BTreeMap::new();
    v.for_each(|s| *n.entry(s).or_default() += 1);
    n.into_iter().max_by_key(|e| e.1).map(|e| e.0.clone())
}

fn name(pads: &[&Pad]) -> String {
    if let Some(n) = common(pads.iter().filter_map(|q| q.net.as_ref())) {
        return n;
    }
    if let Some(n) = pads.iter().find_map(|q| q.pin.as_ref()) {
        return format!("at {n}");
    }
    let q = pads[0].at;
    let q = p(q.x as f64 / NM_PER_MM, q.y as f64 / NM_PER_MM);
    format!("at {:.2}, {:.2}", q.x, q.y)
}

fn listing(pads: &[&Pad]) -> String {
    let mut v: Vec<String> = pads.iter().filter_map(|q| q.pin.clone()).collect();
    v.sort();
    v.dedup();
    let more = v.len().saturating_sub(6);
    v.truncate(6);
    let mut s = v.join(", ");
    if s.is_empty() {
        s = format!("{} pads or vias", pads.len());
    } else if more > 0 {
        s += &format!(" and {more} more");
    }
    s
}

pub struct Outcome {
    pub changes: Vec<Change>,
    pub nets: usize,
    pub pads: usize,
}

pub fn compare(old: &Copper, new: &Copper, pads: &[Pad]) -> Outcome {
    let found: Vec<(Option<usize>, Option<usize>)> = pads
        .par_iter()
        .map(|q| (old.piece(q.layer, q.at), new.piece(q.layer, q.new_at)))
        .collect();
    // Old net -> new net -> pads.
    let mut split: BTreeMap<usize, BTreeMap<usize, Vec<&Pad>>> = BTreeMap::new();
    let mut joined: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut compared = 0;
    for (q, f) in pads.iter().zip(&found) {
        if let (Some(a), Some(b)) = *f {
            compared += 1;
            split.entry(a).or_default().entry(b).or_default().push(q);
            joined.entry(b).or_default().insert(a);
        }
    }
    let boxes = |v: &[&Pad]| v.iter().map(|q| q.bbox).collect::<Vec<_>>();
    let mut changes = Vec::new();
    for parts in split.values().filter(|s| s.len() > 1) {
        let mut parts: Vec<&Vec<&Pad>> = parts.values().collect();
        parts.sort_by_key(|v| std::cmp::Reverse(v.len()));
        let all: Vec<&Pad> = parts.iter().flat_map(|v| v.iter().copied()).collect();
        let cut: Vec<&Pad> = parts[1..].iter().flat_map(|v| v.iter().copied()).collect();
        changes.push(Change {
            level: Level::Blocking,
            topic: Topic::Nets,
            layer: None,
            title: format!("Net {} is broken into {} parts", name(&all), parts.len()),
            detail: format!("No longer connected to the rest: {}", listing(&cut)),
            at: boxes(&cut),
        });
    }
    let mut by_old: HashMap<usize, Vec<&Pad>> = HashMap::new();
    for (q, f) in pads.iter().zip(&found) {
        if let Some(a) = f.0 {
            by_old.entry(a).or_default().push(q);
        }
    }
    for (b, olds) in joined.iter().filter(|j| j.1.len() > 1) {
        let mut nets: Vec<Vec<&Pad>> = olds.iter().map(|a| split[a][b].clone()).collect();
        nets.sort_by_key(|v| std::cmp::Reverse(v.len()));
        let names: Vec<String> = olds.iter().map(|a| name(&by_old[a])).collect();
        let distinct: BTreeSet<&String> = names.iter().collect();
        // A piece of copper that touches pads of two old nets is where the short is.
        let mut touching: BTreeMap<(u32, u32), BTreeMap<usize, Vec<&Pad>>> = BTreeMap::new();
        for (q, f) in pads.iter().zip(&found).filter(|e| e.1.1 == Some(*b)) {
            if let (Some(a), Some(s)) = (f.0, new.shape(q.layer, q.new_at)) {
                touching.entry((q.layer, s)).or_default().entry(a).or_default().push(q);
            }
        }
        touching.retain(|_, v| {
            v.keys().map(|a| name(&by_old[a])).collect::<BTreeSet<_>>().len() > 1
        });
        let on: BTreeSet<u32> = touching.keys().map(|k| k.0).collect();
        let mut contact: Vec<&Pad> = Vec::new();
        for v in touching.values() {
            let most = v.iter().max_by_key(|e| e.1.len()).map(|e| *e.0);
            contact.extend(v.iter().filter(|e| Some(*e.0) != most).flat_map(|e| e.1.iter().copied()));
        }
        let small: Vec<&Pad> = nets[1..].iter().flatten().copied().collect();
        // Parts of one named net that were not connected before are not a short.
        let same = distinct.len() == 1;
        let shown: Vec<&str> = distinct.iter().take(6).map(|s| s.as_str()).collect();
        changes.push(Change {
            level: if same { Level::Info } else { Level::Blocking },
            topic: Topic::Nets,
            // The copper number for now; the caller turns it into an index.
            layer: on.iter().next().map(|l| *l as usize),
            title: if same {
                format!("Separate parts of net {} are now connected", shown[0])
            } else {
                let place = match on.len() {
                    0 => String::new(),
                    1..=3 => {
                        let v: Vec<String> = on.iter().map(|l| format!("L{l}")).collect();
                        format!(" on {}", v.join(", "))
                    }
                    n => format!(" on {n} layers"),
                };
                format!("{} nets are shorted together{place}: {}", distinct.len(), shown.join(", "))
            },
            detail: format!("Involves {}", listing(&small)),
            at: boxes(if contact.is_empty() { &small } else { &contact }),
        });
    }
    Outcome { changes, nets: split.len(), pads: compared }
}
