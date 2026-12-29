//! Compares holes one by one, however the files split them up.

use crate::align::{Transform, centre};
use crate::{Change, Level, Topic};
use fab_geom::{BBox, NM_PER_MM, Pt};
use fab_import::{Layer, ObjectKind, Role};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug)]
pub struct Hole {
    /// Index of the file within the drill files of its package.
    pub file: usize,
    pub at: Pt,
    pub bbox: BBox,
    /// Tool diameter in nanometres.
    pub d: i32,
    pub slot: bool,
}

/// All holes of the given drill files.
pub fn holes(files: &[&Layer], t: &Transform) -> Vec<Hole> {
    let mut v = Vec::new();
    for (file, l) in files.iter().enumerate() {
        let start = v.len();
        // Of a milling file only the separate hits are holes; the rest is board edge.
        let milled = l.role == Role::Rout;
        for o in l.art.objects.iter().filter(|o| o.dark && o.kind != ObjectKind::Region) {
            if milled && !matches!(o.kind, ObjectKind::Hole | ObjectKind::Flash) {
                continue;
            }
            let d = o
                .tool
                .and_then(|t| l.art.tools[t as usize].diameter)
                .unwrap_or_else(|| {
                    let s = o.bbox.size_mm();
                    s[0].min(s[1])
                });
            let mut bbox = BBox::EMPTY;
            for q in [o.bbox.min, o.bbox.max] {
                bbox.add(t.apply(Pt::new(q[0], q[1])));
            }
            // A drill hit written as a zero-length line is still a round hole.
            let s = bbox.size_mm();
            let slot = !matches!(o.kind, ObjectKind::Hole | ObjectKind::Flash)
                && (s[0] - d).abs().max((s[1] - d).abs()) > 0.01;
            let d = (d * NM_PER_MM) as i32;
            v.push(Hole { file, at: centre(&bbox), bbox, d, slot });
        }
        let own = v.split_off(start);
        v.extend(join_overlapping(own));
    }
    v
}

/// Manufacturers cut slots as several short strokes or a row of hits. Those are one slot.
fn join_overlapping(mut v: Vec<Hole>) -> Vec<Hole> {
    v.sort_by_key(|h| (h.bbox.min[0], h.bbox.min[1]));
    let mut out: Vec<Hole> = Vec::new();
    let mut live = 0;
    'next: for h in v {
        while live < out.len() && out[live].bbox.max[0] < h.bbox.min[0] {
            live += 1;
        }
        for o in &mut out[live..] {
            let reach = |i: usize| o.bbox.min[i] <= h.bbox.max[i] && h.bbox.min[i] <= o.bbox.max[i];
            // Only strokes in line with each other, so that crossing slots stay apart.
            let across = |b: &BBox, i: usize| b.min[i] / 2 + b.max[i] / 2;
            let in_line = (0..2).any(|i| {
                (across(&o.bbox, i) - across(&h.bbox, i)).abs() < 20_000
                    && (o.bbox.max[i] - o.bbox.min[i] - o.d).abs() < 20_000
            });
            if o.d == h.d && reach(0) && reach(1) && in_line {
                o.bbox.join(&h.bbox);
                o.at = centre(&o.bbox);
                let s = o.bbox.size_mm();
                o.slot = s[0].max(s[1]) - o.d as f64 / NM_PER_MM > 0.01;
                continue 'next;
            }
        }
        out.push(h);
    }
    out
}

pub struct Matched {
    /// Partner in the new package for every old hole.
    pub pairs: Vec<Option<usize>>,
    pub extra: Vec<usize>,
    /// New file that holds most of each old file's holes.
    pub files: Vec<Option<usize>>,
}

const CELL: i32 = 200_000;
/// A hole further away than this is a different hole.
const REACH: i64 = 150_000;

fn dist2(a: Pt, b: Pt) -> i64 {
    let (x, y) = (a.x as i64 - b.x as i64, a.y as i64 - b.y as i64);
    x * x + y * y
}

pub fn pair(old: &[Hole], new: &[Hole], old_files: usize) -> Matched {
    let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, h) in new.iter().enumerate() {
        cells.entry((h.at.x.div_euclid(CELL), h.at.y.div_euclid(CELL))).or_default().push(i);
    }
    let near = |h: &Hole| {
        let (cx, cy) = (h.at.x.div_euclid(CELL), h.at.y.div_euclid(CELL));
        let mut v: Vec<(i64, usize)> = (cx - 1..=cx + 1)
            .flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)))
            .filter_map(|k| cells.get(&k))
            .flatten()
            .map(|&i| (dist2(new[i].at, h.at), i))
            .filter(|c| c.0 <= REACH * REACH)
            .collect();
        v.sort_unstable();
        v
    };
    // Vias of different layer pairs often share a position, so first work out which file
    // became which. Exactly equal sizes and a similar number of holes speak for a file.
    let mut votes: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    let mut count: HashMap<usize, f64> = HashMap::new();
    new.iter().for_each(|h| *count.entry(h.file).or_default() += 1.0);
    let mut total = vec![0.0f64; old_files];
    for h in old {
        total[h.file] += 1.0;
        let mut seen = Vec::new();
        for (_, i) in near(h) {
            if !seen.contains(&new[i].file) {
                seen.push(new[i].file);
                *votes.entry((h.file, new[i].file)).or_default() += 1.0;
            }
        }
    }
    let mut files = vec![None; old_files];
    for (f, slot) in files.iter_mut().enumerate() {
        *slot = votes
            .iter()
            .filter(|(k, _)| k.0 == f)
            .map(|(k, n)| (k.1, n / total[f] + 0.5 * n / count[&k.1]))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|k| k.0);
    }
    let mut pairs = vec![None; old.len()];
    let mut used = vec![false; new.len()];
    for own_file in [true, false] {
        for (i, h) in old.iter().enumerate() {
            if pairs[i].is_some() {
                continue;
            }
            let hit = near(h)
                .into_iter()
                .find(|(_, j)| !used[*j] && (!own_file || files[h.file] == Some(new[*j].file)));
            if let Some((_, j)) = hit {
                pairs[i] = Some(j);
                used[j] = true;
            }
        }
    }
    let extra = (0..new.len()).filter(|i| !used[*i]).collect();
    Matched { pairs, extra, files }
}

fn mm(nm: i32) -> String {
    format!("{:.3}", nm as f64 / NM_PER_MM)
}

fn plating(l: &Layer) -> (Option<bool>, Option<(u32, u32)>) {
    match l.role {
        Role::Drill { plated, span } => (plated, span),
        Role::Rout => (Some(false), None),
        _ => (None, None),
    }
}

fn kind(slot: bool, n: usize) -> &'static str {
    match (slot, n) {
        (true, 1) => "slot",
        (true, _) => "slots",
        (false, 1) => "hole",
        _ => "holes",
    }
}

pub fn compare(
    old_files: &[&Layer],
    new_files: &[&Layer],
    old: &[Hole],
    new: &[Hole],
    m: &Matched,
    inside: &dyn Fn(Pt) -> bool,
    tolerance: i32,
) -> Vec<Change> {
    let mut out = Vec::new();
    let mut push = |level, title: String, detail: String, at: Vec<BBox>| {
        out.push(Change { level, topic: Topic::Drills, layer: None, title, detail, at });
    };

    let mut missing: BTreeMap<(usize, i32, bool), Vec<BBox>> = BTreeMap::new();
    let mut resized: BTreeMap<(usize, i32, i32, bool), Vec<BBox>> = BTreeMap::new();
    let mut moved: BTreeMap<(usize, i32), (Vec<BBox>, f64)> = BTreeMap::new();
    let mut replated: BTreeMap<(usize, usize), Vec<BBox>> = BTreeMap::new();
    let mut reshaped: BTreeMap<usize, Vec<BBox>> = BTreeMap::new();
    for (h, q) in old.iter().zip(&m.pairs) {
        let Some(n) = q.map(|i| &new[i]) else {
            missing.entry((h.file, h.d, h.slot)).or_default().push(h.bbox);
            continue;
        };
        if (h.d - n.d).abs() > tolerance {
            let q = (h.file, h.d, n.d, h.slot);
            resized.entry(q).or_default().push(h.bbox);
        }
        let off = (dist2(h.at, n.at) as f64).sqrt();
        if off > tolerance as f64 {
            let e = moved.entry((h.file, h.d)).or_default();
            e.0.push(h.bbox);
            e.1 = e.1.max(off / NM_PER_MM);
        }
        // Slot length, leaving out what the tool size already explains.
        let len = |x: &Hole| {
            let s = x.bbox.size_mm();
            s[0].max(s[1]) - x.d as f64 / NM_PER_MM
        };
        if h.slot != n.slot || (len(h) - len(n)).abs() * NM_PER_MM > 2.0 * tolerance as f64 {
            reshaped.entry(h.file).or_default().push(h.bbox);
        }
        if let (Some(a), Some(b)) = (plating(old_files[h.file]).0, plating(new_files[n.file]).0) {
            if a != b {
                replated.entry((h.file, n.file)).or_default().push(h.bbox);
            }
        }
    }
    for ((f, d, slot), at) in missing {
        let t = format!("{} {} {} mm missing", at.len(), kind(slot, at.len()), mm(d));
        push(Level::Blocking, t, format!("In {}, no match in the new files", old_files[f].name), at);
    }
    for ((f, g), at) in replated {
        let (a, b) = if plating(old_files[f]).0 == Some(true) {
            ("plated", "non-plated")
        } else {
            ("non-plated", "plated")
        };
        let t = format!("{} {} changed from {a} to {b}", at.len(), kind(false, at.len()));
        let d = format!("{} is now {}", old_files[f].name, new_files[g].name);
        push(Level::Blocking, t, d, at);
    }
    for ((f, a, b, slot), at) in resized {
        let t = format!("{} {} {} → {} mm", at.len(), kind(slot, at.len()), mm(a), mm(b));
        let change = (b - a) as f64 / NM_PER_MM;
        let mut d = format!("{}: {change:+.3} mm", old_files[f].name);
        if change > 0.0 && plating(old_files[f]).0 == Some(true) {
            d += ". Manufacturers often drill plated holes larger to allow for plating.";
        }
        push(Level::Review, t, d, at);
    }
    for ((f, d), (at, far)) in moved {
        let t = format!("{} {} {} mm moved", at.len(), kind(false, at.len()), mm(d));
        push(Level::Review, t, format!("{}: by up to {far:.3} mm", old_files[f].name), at);
    }
    for (f, at) in reshaped {
        let t = format!("{} {} changed length", at.len(), kind(true, at.len()));
        push(Level::Review, t, old_files[f].name.clone(), at);
    }
    let mut added: BTreeMap<(usize, i32, bool, bool), Vec<BBox>> = BTreeMap::new();
    for &i in &m.extra {
        let h = &new[i];
        added.entry((h.file, h.d, h.slot, inside(h.at))).or_default().push(h.bbox);
    }
    for ((f, d, slot, on_board), at) in added {
        let place = if on_board { "" } else { " outside the board" };
        let level = if on_board { Level::Review } else { Level::Info };
        let t = format!("{} extra {} {} mm{place}", at.len(), kind(slot, at.len()), mm(d));
        push(level, t, format!("Only in {}", new_files[f].name), at);
    }
    let mut milled: BTreeMap<(usize, usize), Vec<BBox>> = BTreeMap::new();
    for (h, q) in old.iter().zip(&m.pairs) {
        if let Some(n) = q.map(|q| &new[q]) {
            if new_files[n.file].role == Role::Rout && old_files[h.file].role != Role::Rout {
                milled.entry((h.file, n.file)).or_default().push(h.bbox);
            }
        }
    }
    for ((f, g), at) in milled {
        let t = format!("{} {} moved to the milling file", at.len(), kind(false, at.len()));
        let d = format!("From {} to {}", old_files[f].name, new_files[g].name);
        push(Level::Info, t, d, at);
    }
    // Same holes, but between other layers.
    for (f, g) in m.files.iter().enumerate().filter_map(|(f, g)| g.map(|g| (f, g))) {
        if let (Some(a), Some(b)) = (plating(old_files[f]).1, plating(new_files[g]).1) {
            if a != b {
                let t = format!("Vias L{}–L{} are now L{}–L{}", a.0, a.1, b.0, b.1);
                let at: Vec<BBox> = old
                    .iter()
                    .zip(&m.pairs)
                    .filter(|(h, q)| h.file == f && q.is_some_and(|q| new[q].file == g))
                    .map(|(h, _)| h.bbox)
                    .collect();
                let d = format!("{} has the same holes as {}", new_files[g].name, old_files[f].name);
                push(Level::Blocking, t, d, at);
            }
        }
    }
    out
}
