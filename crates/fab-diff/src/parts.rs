//! Parts: where their pads are, what the parts list says and where the placement file puts them.

use crate::align::{self, Transform};
use crate::{Change, LayerPair, Level, Topic};
use fab_geom::{BBox, NM_PER_MM, Pt};
use fab_import::tables::sort_key;
use fab_import::{Package, Part, Role, Side, Table, TableKind};
use std::collections::{BTreeMap, HashMap};

/// Pads of a part: pin name with side, centre and extents.
pub type Pads = BTreeMap<String, (Side, Pt, BBox)>;

/// Pads per part, for gerbers that name their pins.
pub fn pads(k: &Package, set: &str, t: &Transform) -> BTreeMap<String, Pads> {
    let mut v: BTreeMap<String, Pads> = BTreeMap::new();
    for l in k.layers.iter().filter(|l| l.set == set) {
        let Role::Copper(side) = l.role else { continue };
        for o in l.art.objects.iter().filter(|o| o.dark) {
            let named = o.pin.and_then(|i| l.art.pins[i as usize].split_once(" pin "));
            let Some((part, pin)) = named else { continue };
            let mut b = BBox::EMPTY;
            for q in [o.bbox.min, o.bbox.max] {
                b.add(t.apply(Pt::new(q[0], q[1])));
            }
            // The function in brackets may change without the part changing.
            let pin = format!("{} {}", pin.split(" (").next().unwrap_or(pin), side.label());
            v.entry(part.to_string()).or_default().insert(pin, (side, align::centre(&b), b));
        }
    }
    v
}

pub fn extent(q: &Pads) -> BBox {
    let mut b = BBox::EMPTY;
    q.values().for_each(|w| b.join(&w.2));
    b
}

/// Side of a part whose pads are all on one side; none for through-hole parts.
fn pad_side(q: &Pads) -> Option<Side> {
    let first = q.values().next()?.0;
    q.values().all(|w| w.0 == first).then_some(first)
}

fn on(layers: &[LayerPair], side: Side) -> Option<usize> {
    layers.iter().position(|l| l.role == Role::Copper(side))
}

/// Angle between -180 and 180 degrees.
fn wrap(a: f64) -> f64 {
    let d = a.rem_euclid(360.0);
    if d > 180.0 { d - 360.0 } else { d }
}


/// How far the pads of a part moved.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub by: [f64; 2],
    pub turn: f64,
}

/// Moved, turned, added and removed parts according to the copper.
pub fn compare_pads(
    a: &BTreeMap<String, Pads>,
    b: &BTreeMap<String, Pads>,
    layers: &[LayerPair],
    out: &mut Vec<Change>,
) -> HashMap<String, Motion> {
    let mut motions = HashMap::new();
    if a.is_empty() || b.is_empty() {
        return motions;
    }
    let mut push = |title: String, detail: &str, part: &Pads, at: BBox| {
        out.push(Change {
            level: Level::Review,
            topic: Topic::Parts,
            layer: on(layers, pad_side(part).unwrap_or(Side::Top)),
            title,
            detail: detail.into(),
            at: vec![at],
        });
    };
    for (name, q) in a {
        let Some(w) = b.get(name) else {
            push(format!("{name} was removed"), "Its pads are gone", q, extent(q));
            continue;
        };
        let shared: Vec<(Pt, Pt)> =
            q.iter().filter_map(|(k, v)| w.get(k).map(|x| (v.1, x.1))).collect();
        if shared.len() < q.len().max(w.len()) {
            let flipped = pad_side(q).zip(pad_side(w)).filter(|s| s.0 != s.1);
            match flipped {
                Some((_, s)) => {
                    let t = format!("{name} moved to the {} side", s.label().to_lowercase());
                    push(t, "", w, extent(w))
                }
                None => push(format!("{name} has a different set of pads"), "", q, extent(q)),
            }
            continue;
        }
        let mean = |f: &dyn Fn(&(Pt, Pt)) -> Pt| {
            let n = shared.len() as f64 * NM_PER_MM;
            let add = |s: (f64, f64), q: Pt| (s.0 + q.x as f64, s.1 + q.y as f64);
            let (x, y) = shared.iter().map(f).fold((0.0, 0.0), add);
            (x / n, y / n)
        };
        let (c0, c1) = (mean(&|s| s.0), mean(&|s| s.1));
        let by = [c1.0 - c0.0, c1.1 - c0.1];
        let far = by[0].hypot(by[1]);
        // The pin furthest from the centre shows the rotation best.
        let turn = shared
            .iter()
            .map(|s| {
                let v = |q: Pt, c: (f64, f64)| (q.x as f64 / NM_PER_MM - c.0, q.y as f64 / NM_PER_MM - c.1);
                (v(s.0, c0), v(s.1, c1))
            })
            .max_by(|x, y| x.0.0.hypot(x.0.1).total_cmp(&y.0.0.hypot(y.0.1)))
            .filter(|s| s.0.0.hypot(s.0.1) > 0.05)
            .map_or(0.0, |(u, v)| wrap((v.1.atan2(v.0) - u.1.atan2(u.0)).to_degrees()));
        motions.insert(name.clone(), Motion { by, turn });
        let mut did = Vec::new();
        if far > 0.01 {
            did.push(format!("moved {far:.2} mm"));
        }
        if turn.abs() > 0.5 {
            did.push(format!("turned {turn:+.0}°"));
        }
        if !did.is_empty() {
            let mut e = extent(q);
            e.join(&extent(w));
            push(format!("{name} {}", did.join(" and ")), "", w, e);
        }
    }
    for (name, q) in b.iter().filter(|e| !a.contains_key(e.0)) {
        push(format!("{name} was added"), "", q, extent(q));
    }
    motions
}

/// A part as a machine would place it, in board coordinates.
#[derive(Clone, Debug)]
pub struct Placed {
    pub name: String,
    pub at: Pt,
    pub rotation: Option<f64>,
    pub side: Option<Side>,
}

/// Placement of all parts in the coordinates of the gerbers, and what had to be done for it.
/// Placement files often count from another origin than the gerbers.
pub fn place(t: &Table, pads: &BTreeMap<String, Pads>, move_by: &Transform) -> (Vec<Placed>, Option<String>) {
    let both: Vec<(Pt, BBox)> = t
        .parts
        .iter()
        .filter_map(|p| Some((move_by.apply(p.at?), extent(pads.get(&p.name)?))))
        .collect();
    let near = |shift: [i64; 2]| {
        let inside = |(q, b): &&(Pt, BBox)| {
            let v = [q.x as i64 + shift[0], q.y as i64 + shift[1]];
            (0..2).all(|i| v[i] >= b.min[i] as i64 - 200_000 && v[i] <= b.max[i] as i64 + 200_000)
        };
        both.iter().filter(inside).count()
    };
    let mut shift = [0i64; 2];
    let mut note = None;
    if both.len() >= 3 && 2 * near(shift) < both.len() {
        // The usual distance between part and pads tells where the other origin is.
        let mid = |f: &dyn Fn(&(Pt, BBox)) -> i64| {
            let mut v: Vec<i64> = both.iter().map(f).collect();
            v.sort_unstable();
            v[v.len() / 2]
        };
        let s = [
            mid(&|(q, b)| align::centre(b).x as i64 - q.x as i64),
            mid(&|(q, b)| align::centre(b).y as i64 - q.y as i64),
        ];
        if 2 * near(s) >= both.len() {
            shift = s;
            let [x, y] = s.map(|v| v as f64 / NM_PER_MM);
            note = Some(format!("{} counts from another origin and was shifted by {x:.3}, {y:.3} mm", t.name));
        } else {
            note = Some(format!("{} does not fit the pads on the board", t.name));
        }
    }
    let turn = |r: f64| {
        let r = if move_by.mirror { 180.0 - r } else { r };
        wrap(r + 90.0 * move_by.turns as f64).rem_euclid(360.0)
    };
    let v = t
        .parts
        .iter()
        .filter_map(|p| {
            let q = move_by.apply(p.at?);
            let c = |v: i64| v.clamp(-(fab_geom::MAX_NM as i64), fab_geom::MAX_NM as i64) as i32;
            Some(Placed {
                name: p.name.clone(),
                at: Pt::new(c(q.x as i64 + shift[0]), c(q.y as i64 + shift[1])),
                rotation: p.rotation.map(turn),
                side: p.side,
            })
        })
        .collect();
    (v, note)
}

fn names(v: &[String]) -> String {
    let most = 3;
    if v.len() <= most + 1 {
        return v.join(", ");
    }
    format!("{} and {} more", v[..most].join(", "), v.len() - most)
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort_by_key(|n| sort_key(n));
    v
}

/// "Parts: C1, C2" for a finding whose title could not hold them all.
fn full(v: &[String]) -> String {
    if v.len() > 4 { format!(" Parts: {}", v.join(", ")) } else { String::new() }
}

/// A box around a part: its pads, or a spot when those are not known.
fn spot(name: &str, pads: &BTreeMap<String, Pads>, placed: &HashMap<&str, &Placed>) -> Option<BBox> {
    if let Some(q) = pads.get(name) {
        return Some(extent(q));
    }
    let q = placed.get(name)?.at;
    let mut b = BBox::EMPTY;
    for d in [-500_000, 500_000] {
        b.add(Pt::new(q.x.saturating_add(d), q.y.saturating_add(d)));
    }
    Some(b)
}

fn index(v: &[Placed]) -> HashMap<&str, &Placed> {
    v.iter().map(|p| (p.name.as_str(), p)).collect()
}

/// Something that does not fit together within one package.
#[derive(Clone, Debug)]
pub struct Finding {
    pub level: Level,
    pub topic: Topic,
    pub title: String,
    pub detail: String,
    pub parts: Vec<String>,
    pub at: Vec<BBox>,
    pub side: Option<Side>,
}

/// Do the parts list, the placement file and the pads of one package agree?
pub fn check(bom: Option<&Table>, placed: Option<&[Placed]>, pads: &BTreeMap<String, Pads>) -> Vec<Finding> {
    let mut out = Vec::new();
    let empty = HashMap::new();
    let where_ = placed.map(index);
    let spots = |v: &[String]| -> Vec<BBox> {
        v.iter().filter_map(|n| spot(n, pads, where_.as_ref().unwrap_or(&empty))).collect()
    };
    let listed: Option<HashMap<&str, &Part>> =
        bom.map(|b| b.parts.iter().map(|p| (p.name.as_str(), p)).collect());
    let mut group = |topic, title: &dyn Fn(&str) -> String, detail: &str, v: Vec<String>| {
        if v.is_empty() {
            return;
        }
        let v = sorted(v);
        out.push(Finding {
            level: Level::Review,
            topic,
            title: title(&names(&v)),
            detail: format!("{detail}{}", full(&v)),
            at: spots(&v),
            parts: v,
            side: None,
        });
    };
    if let (Some(l), Some(w)) = (&listed, &where_) {
        group(
            Topic::Bom,
            &|n| format!("In the parts list but not placed: {n}"),
            "They have no position in the placement file. Normal for parts soldered by hand.",
            l.values().filter(|p| p.fitted && !w.contains_key(p.name.as_str())).map(|p| p.name.clone()).collect(),
        );
        group(
            Topic::Placement,
            &|n| format!("Placed but not in the parts list: {n}"),
            "The machine has a position for them but no part to fit.",
            w.keys().filter(|n| !l.contains_key(*n)).map(|n| n.to_string()).collect(),
        );
        group(
            Topic::Placement,
            &|n| format!("Placed although marked as not fitted: {n}"),
            "The parts list says to leave them out.",
            w.keys().filter(|n| l.get(*n).is_some_and(|p| !p.fitted)).map(|n| n.to_string()).collect(),
        );
    }
    if pads.is_empty() {
        return out;
    }
    if let Some(l) = &listed {
        group(
            Topic::Bom,
            &|n| format!("In the parts list but not on the board: {n}"),
            "No pads with this name were found in the copper.",
            l.values().filter(|p| p.fitted && !pads.contains_key(&p.name)).map(|p| p.name.clone()).collect(),
        );
    }
    let mut wrong = Vec::new();
    let mut off: Vec<(&Placed, f64)> = Vec::new();
    for p in placed.unwrap_or_default() {
        let Some(q) = pads.get(&p.name) else { continue };
        if let (Some(a), Some(b)) = (p.side, pad_side(q)) {
            if a != b {
                wrong.push(p.name.clone());
            }
        }
        // Outside of its pads by more than a rounding error.
        let b = extent(q);
        let v = [p.at.x, p.at.y];
        let d = [0, 1].map(|i| (b.min[i] as f64 - v[i] as f64).max(v[i] as f64 - b.max[i] as f64).max(0.0));
        let d = d[0].hypot(d[1]) / NM_PER_MM;
        if d > 0.1 {
            off.push((p, d));
        }
    }
    if !wrong.is_empty() {
        let v = sorted(wrong);
        out.push(Finding {
            level: Level::Blocking,
            topic: Topic::Placement,
            title: format!("Placed on the wrong side: {}", names(&v)),
            detail: format!("Their pads are on the other side of the board.{}", full(&v)),
            at: spots(&v),
            parts: v,
            side: None,
        });
    }
    off.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (p, d) in &off {
        let mut b = extent(&pads[&p.name]);
        b.add(p.at);
        out.push(Finding {
            level: Level::Review,
            topic: Topic::Placement,
            title: format!("{} is placed {d:.2} mm outside of its pads", p.name),
            detail: "The placement position should lie between the pads.".into(),
            parts: vec![p.name.clone()],
            at: vec![b],
            side: p.side,
        });
    }
    out
}

/// The same value written differently is not a change.
fn plain(s: &str) -> String {
    let c: Vec<char> = s.trim().chars().collect();
    let mut out = String::new();
    for (i, ch) in c.iter().enumerate() {
        let digit = |k: Option<&char>| k.is_some_and(|c| c.is_ascii_digit());
        match ch {
            ',' if i > 0 && digit(c.get(i - 1)) && digit(c.get(i + 1)) => out.push('.'),
            'µ' | 'μ' => out.push('u'),
            '\u{2126}' => out.push('Ω'),
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ')
                }
            }
            c => out.push(*c),
        }
    }
    out
}

fn show(s: &str) -> &str {
    if s.is_empty() { "nothing" } else { s }
}

/// Everything known about the parts of one package.
pub struct PartData<'a> {
    pub bom: Option<&'a Table>,
    pub placed: Option<Vec<Placed>>,
    pub pads: BTreeMap<String, Pads>,
}

/// Reads parts list and placement of a set and moves them to the original's coordinates.
pub fn gather<'a>(k: &'a Package, set: &str, t: &Transform, which: &str, notes: &mut Vec<String>) -> PartData<'a> {
    let pads = pads(k, set, t);
    let table = k.table(set, TableKind::Placement);
    let bom = k.table(set, TableKind::Bom);
    let placed = table.map(|p| {
        let (v, note) = place(p, &pads, t);
        notes.extend(note.map(|n| format!("{n} ({which})")));
        v
    });
    for x in [bom, table].into_iter().flatten() {
        notes.push(format!("Parts read from {} ({which}): {}", x.name, x.parts.len()));
        let bad = x.notes.iter().filter(|n| n.severity == fab_import::Severity::Warning);
        notes.extend(bad.map(|n| format!("{} ({which}): {}", x.name, n.text)));
    }
    // Many placement files hold the values as well.
    let values = |t: &&Table| t.parts.iter().any(|p| !p.value.is_empty() || !p.numbers.is_empty());
    PartData { bom: bom.or(table.filter(values)), placed, pads }
}

/// Compares parts lists, placements and how they fit the copper.
pub fn compare(
    old: &PartData,
    new: &PartData,
    motions: &HashMap<String, Motion>,
    layers: &[LayerPair],
    out: &mut Vec<Change>,
    notes: &mut Vec<String>,
) {
    let empty = Vec::new();
    let old_at = index(old.placed.as_ref().unwrap_or(&empty));
    let new_at = index(new.placed.as_ref().unwrap_or(&empty));
    let find = |n: &str| spot(n, &new.pads, &new_at).or_else(|| spot(n, &old.pads, &old_at));
    let side_of = |n: &str| {
        let by_pads = new.pads.get(n).or(old.pads.get(n)).and_then(pad_side);
        by_pads.or_else(|| new_at.get(n).or(old_at.get(n)).and_then(|p| p.side))
    };
    let layer = |v: &[String]| {
        let first = side_of(v.first()?)?;
        v.iter().all(|n| side_of(n) == Some(first)).then(|| on(layers, first)).flatten()
    };

    for (what, a, b) in [
        ("parts list", old.bom.is_some(), new.bom.is_some()),
        ("placement file", old.placed.is_some(), new.placed.is_some()),
    ] {
        match (a, b) {
            (true, false) => notes.push(format!("The changed package has no {what}, so it was not compared")),
            (false, true) => notes.push(format!("The original has no {what}, so it was not compared")),
            _ => {}
        }
    }

    if let (Some(a), Some(b)) = (old.bom, new.bom) {
        let map = |t: &'_ Table| -> BTreeMap<String, Part> {
            t.parts.iter().map(|p| (p.name.clone(), p.clone())).collect()
        };
        let (a, b) = (map(a), map(b));
        let on_board = |n: &str| new.pads.contains_key(n);
        // The same edit is usually made to many parts at once.
        let mut edits: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for (n, p) in &a {
            let Some(q) = b.get(n) else {
                let why = if new.pads.is_empty() {
                    ""
                } else if on_board(n) {
                    "Pads are still on the board and would stay empty."
                } else {
                    "Pads are gone too."
                };
                let title = format!("Removed from the parts list ({})", show(&p.value));
                edits.entry((title, why.into())).or_default().push(n.clone());
                continue;
            };
            if p.fitted != q.fitted {
                let t = if q.fitted { "Now fitted" } else { "No longer fitted" };
                edits.entry((t.into(), String::new())).or_default().push(n.clone());
            }
            let mut did = Vec::new();
            if plain(&p.value) != plain(&q.value) {
                did.push(format!("Value {} → {}", show(&p.value), show(&q.value)));
            }
            if plain(&p.footprint) != plain(&q.footprint) {
                did.push(format!("Footprint {} → {}", show(&p.footprint), show(&q.footprint)));
            }
            let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
            for (h, v) in &p.numbers {
                let other = q.numbers.iter().find(|x| same(&x.0, h)).map_or("", |x| x.1.as_str());
                if !same(v, other) {
                    did.push(format!("{h} {} → {}", show(v), show(other)));
                }
            }
            for (h, v) in q.numbers.iter().filter(|x| !p.numbers.iter().any(|y| same(&x.0, &y.0))) {
                did.push(format!("{h} nothing → {v}"));
            }
            if !did.is_empty() {
                let title = did.remove(0);
                edits.entry((title, did.join(", "))).or_default().push(n.clone());
            }
        }
        for (n, q) in b.iter().filter(|e| !a.contains_key(e.0)) {
            let title = format!("Added to the parts list ({})", show(&q.value));
            edits.entry((title, String::new())).or_default().push(n.clone());
        }
        for ((title, detail), v) in edits {
            let v = sorted(v);
            out.push(Change {
                level: Level::Review,
                topic: Topic::Bom,
                layer: layer(&v),
                title: format!("{}: {title}", names(&v)),
                detail: format!("{detail}{}", full(&v)).trim().to_string(),
                at: v.iter().filter_map(|n| find(n)).collect(),
            });
        }
    }

    if let (Some(a), Some(b)) = (&old.placed, &new.placed) {
        compare_places(a, b, old, new, motions, &find, &layer, out, notes);
    }

    // Contradictions inside the new package, unless the old one had the same.
    let of = |s: &PartData| check(s.bom.filter(|b| b.kind == TableKind::Bom), s.placed.as_deref(), &s.pads);
    let before = of(old);
    let mut known = 0;
    for f in of(new) {
        // The distance may differ a little, the kind of finding and the parts may not.
        let kind = |t: &str| t.split(':').next().unwrap_or("").to_string();
        let same = |g: &&Finding| {
            g.parts == f.parts && g.topic == f.topic && (f.parts.len() == 1 && !f.title.contains(':') || kind(&g.title) == kind(&f.title))
        };
        if before.iter().any(|g| same(&g)) {
            known += 1;
            continue;
        }
        out.push(Change {
            level: f.level,
            topic: f.topic,
            layer: layer(&f.parts),
            title: f.title,
            detail: f.detail,
            at: f.at,
        });
    }
    if known > 0 {
        notes.push(format!("{known} contradictions between parts list, placement and pads were already in the original"));
    }
}

#[allow(clippy::too_many_arguments)]
fn compare_places(
    a: &[Placed],
    b: &[Placed],
    old: &PartData,
    new: &PartData,
    motions: &HashMap<String, Motion>,
    find: &dyn Fn(&str) -> Option<BBox>,
    layer: &dyn Fn(&[String]) -> Option<usize>,
    out: &mut Vec<Change>,
    notes: &mut Vec<String>,
) {
    let (from, to) = (index(a), index(b));
    let mut push = |title: String, detail: String, v: Vec<String>, at: Vec<BBox>, level| {
        out.push(Change { level, topic: Topic::Placement, layer: layer(&v), title, detail, at });
    };
    for (x, y, title) in [
        (&from, &to, "Removed from the placement file"),
        (&to, &from, "Added to the placement file"),
    ] {
        let v: Vec<String> = x.keys().filter(|n| !y.contains_key(*n)).map(|n| n.to_string()).collect();
        if !v.is_empty() {
            let v = sorted(v);
            let at = v.iter().filter_map(|n| find(n)).collect();
            push(format!("{title}: {}", names(&v)), full(&v).trim().to_string(), v, at, Level::Review);
        }
    }
    let shared: Vec<(&Placed, &Placed)> =
        a.iter().filter_map(|p| Some((p, *to.get(p.name.as_str())?))).collect();
    // Without pads to go by, a common shift of everything means another origin.
    let mut common = [0.0; 2];
    if (old.pads.is_empty() || new.pads.is_empty()) && shared.len() >= 3 {
        let mid = |f: &dyn Fn(&(&Placed, &Placed)) -> i64| {
            let mut v: Vec<i64> = shared.iter().map(f).collect();
            v.sort_unstable();
            v[v.len() / 2] as f64 / NM_PER_MM
        };
        let m = [mid(&|s| s.1.at.x as i64 - s.0.at.x as i64), mid(&|s| s.1.at.y as i64 - s.0.at.y as i64)];
        let off = |s: &&(&Placed, &Placed)| {
            let d = [s.1.at.x as f64 - s.0.at.x as f64, s.1.at.y as f64 - s.0.at.y as f64];
            (d[0] / NM_PER_MM - m[0]).hypot(d[1] / NM_PER_MM - m[1]) < 0.02
        };
        if m[0].hypot(m[1]) > 0.02 && shared.iter().filter(off).count() * 5 >= shared.len() * 4 {
            common = m;
            push(
                format!("All positions are shifted by {:.3}, {:.3} mm", m[0], m[1]),
                "The placement file counts from another origin. Only what differs beyond that is listed.".into(),
                vec![],
                vec![],
                Level::Review,
            );
        }
    }
    type Key = (Level, String, String);
    let mut groups: BTreeMap<Key, Vec<(String, BBox)>> = BTreeMap::new();
    let mut followed = 0;
    for (p, q) in shared {
        let by = [
            (q.at.x as f64 - p.at.x as f64) / NM_PER_MM - common[0],
            (q.at.y as f64 - p.at.y as f64) / NM_PER_MM - common[1],
        ];
        let far = by[0].hypot(by[1]);
        let turn = p.rotation.zip(q.rotation).map_or(0.0, |(a, b)| wrap(b - a));
        let mut did = Vec::new();
        let mut level = Level::Review;
        let flipped = p.side.zip(q.side).filter(|s| s.0 != s.1);
        if let Some((_, t)) = flipped {
            did.push(format!("moved to the {} side", t.label().to_lowercase()));
        }
        let moved = far > 0.02;
        let turned = turn.abs() > 0.5;
        let pads = motions.get(&p.name);
        let mut why = String::new();
        if let Some(m) = pads {
            let follows = (by[0] - m.by[0]).hypot(by[1] - m.by[1]) < 0.05 && wrap(turn - m.turn).abs() < 1.0;
            let still = m.by[0].hypot(m.by[1]) <= 0.02 && m.turn.abs() <= 0.5;
            if follows && did.is_empty() {
                // Listed once already, as a move of the pads.
                followed += usize::from(moved || turned);
                continue;
            }
            if wrap(turn - m.turn).abs() >= 1.0 {
                let board = if m.turn.abs() > 0.5 { format!("turned {:+.0}°", m.turn) } else { "did not turn".into() };
                let file = if turned { format!("turned {turn:+.0}°") } else { "did not turn".into() };
                why = format!("Pads {board}, placement file {file}. Check pin 1: either one rotation is wrong or it was corrected for the assembler.");
            } else if still {
                why = "Pads did not move.".into();
            } else if !follows {
                why = format!("Pads moved by {:.2} mm.", m.by[0].hypot(m.by[1]));
            }
            if !moved && !turned && did.is_empty() {
                let d = if m.turn.abs() > 0.5 { format!("turned {:+.0}°", m.turn) } else { format!("moved {:.2} mm", m.by[0].hypot(m.by[1])) };
                did.push(format!("{d} on the board but not in the placement file"));
            }
        }
        if moved {
            did.push(format!("moved {far:.2} mm"));
        }
        if turned {
            did.push(format!("turned {turn:+.0}°"));
        }
        if did.is_empty() {
            continue;
        }
        if flipped.is_some() && pads.is_some() {
            why = "Pads stayed on the same side.".into();
            level = Level::Blocking;
        }
        let mut b = find(&p.name).unwrap_or(BBox::EMPTY);
        if moved {
            b.add(p.at);
        }
        b.add(q.at);
        groups.entry((level, did.join(" and "), why)).or_default().push((p.name.clone(), b));
    }
    for ((level, did, why), v) in groups {
        let boxes: HashMap<String, BBox> = v.iter().cloned().collect();
        let v = sorted(v.into_iter().map(|e| e.0).collect());
        let at = v.iter().map(|n| boxes[n]).collect();
        push(format!("{} {did}", names(&v)), format!("{why}{}", full(&v)).trim().to_string(), v, at, level);
    }
    if followed > 0 {
        notes.push(format!("{followed} moved parts have the same move in the placement file"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_import::tables::read;

    /// Parts with two pads 1 mm apart, in a row.
    fn board(turned: &[&str], bottom: &[&str]) -> BTreeMap<String, Pads> {
        let mut v = BTreeMap::new();
        for i in 1..=8 {
            let name = format!("R{i}");
            let (x, y) = (i * 5_000_000, 7_000_000);
            let side = if bottom.contains(&name.as_str()) { Side::Bottom } else { Side::Top };
            let mut q = Pads::new();
            for (pin, s) in [("1", -500_000), ("2", 500_000)] {
                let at = if turned.contains(&name.as_str()) { Pt::new(x, y + s) } else { Pt::new(x + s, y) };
                let mut b = BBox::EMPTY;
                b.add(Pt::new(at.x - 300_000, at.y - 300_000));
                b.add(Pt::new(at.x + 300_000, at.y + 300_000));
                q.insert(format!("{pin} {}", side.label()), (side, at, b));
            }
            v.insert(name, q);
        }
        v
    }

    fn placed(edit: impl Fn(&mut Placed)) -> Vec<Placed> {
        (1..=8)
            .map(|i| {
                let at = Pt::new(i * 5_000_000, 7_000_000);
                let mut p = Placed { name: format!("R{i}"), at, rotation: Some(0.0), side: Some(Side::Top) };
                edit(&mut p);
                p
            })
            .collect()
    }

    fn list(text: &str) -> Table {
        read("bom.csv", format!("Designator,Value,Footprint,DNP\n{text}").as_bytes()).unwrap()
    }

    fn run(b0: &Table, p0: Vec<Placed>, b1: &Table, p1: Vec<Placed>, pads1: BTreeMap<String, Pads>) -> (Vec<(Level, String)>, Vec<String>) {
        let a = PartData { bom: Some(b0), placed: Some(p0), pads: board(&[], &[]) };
        let b = PartData { bom: Some(b1), placed: Some(p1), pads: pads1 };
        let (mut out, mut notes) = (vec![], vec![]);
        let m = compare_pads(&a.pads, &b.pads, &[], &mut out);
        out.clear();
        compare(&a, &b, &m, &[], &mut out, &mut notes);
        let v: Vec<_> = out.into_iter().map(|c| (c.level, c.title)).collect();
        eprintln!("{v:#?}");
        (v, notes)
    }

    #[test]
    fn equal_and_only_written_differently() {
        let a = list("\"R1-R8\",\"4,7 µF\",0402,");
        let b = list("\"R1,R2,R3,R4,R5,R6,R7,R8\",4.7 uF,0402,");
        assert!(run(&a, placed(|_| {}), &b, placed(|_| {}), board(&[], &[])).0.is_empty());
        // Capitals matter: 1m is not 1M.
        let b = list("R1-R8,4.7 UF,0402,");
        assert_eq!(run(&a, placed(|_| {}), &b, placed(|_| {}), board(&[], &[])).0.len(), 1);
    }

    #[test]
    fn edits_to_the_list_are_grouped() {
        let a = list("R1-R8,1k,0402,");
        let b = list("R1-R4,1k,0402,\nR5 R6,2k,0402,\nR7,1k,0402,yes\n");
        let v = run(&a, placed(|_| {}), &b, placed(|_| {}), board(&[], &[])).0;
        let t: Vec<&str> = v.iter().map(|x| x.1.as_str()).collect();
        assert!(t.contains(&"R5, R6: Value 1k → 2k"));
        assert!(t.contains(&"R7: No longer fitted"));
        assert!(t.contains(&"R8: Removed from the parts list (1k)"));
        assert!(t.contains(&"Placed but not in the parts list: R8"));
        assert!(t.contains(&"Placed although marked as not fitted: R7"));
        assert_eq!(v.len(), 5);
    }

    #[test]
    fn rotation_that_the_board_does_not_have() {
        let l = list("R1-R8,1k,0402,");
        let turn = |p: &mut Placed| if p.name == "R3" { p.rotation = Some(90.0) };
        let v = run(&l, placed(|_| {}), &l, placed(turn), board(&[], &[])).0;
        assert_eq!(v, [(Level::Review, "R3 turned +90°".to_string())]);
        let v = run(&l, placed(|_| {}), &l, placed(|_| {}), board(&["R3"], &[])).0;
        assert_eq!(v, [(Level::Review, "R3 turned +90° on the board but not in the placement file".to_string())]);
        // Both turned: listed once, as a change of the board.
        let (v, notes) = run(&l, placed(|_| {}), &l, placed(turn), board(&["R3"], &[]));
        assert!(v.is_empty());
        assert!(notes.iter().any(|n| n.starts_with("1 moved part")));
    }

    #[test]
    fn wrong_side_and_off_its_pads() {
        let l = list("R1-R8,1k,0402,");
        let v = run(&l, placed(|_| {}), &l, placed(|p| if p.name == "R2" { p.side = Some(Side::Bottom) }), board(&[], &[])).0;
        assert!(v.iter().all(|x| x.0 == Level::Blocking) && !v.is_empty());
        let v = run(&l, placed(|_| {}), &l, placed(|p| if p.name == "R2" { p.at.y += 3_000_000 }), board(&[], &[])).0;
        let t: Vec<&str> = v.iter().map(|x| x.1.as_str()).collect();
        assert_eq!(t, ["R2 moved 3.00 mm", "R2 is placed 2.70 mm outside of its pads"]);
    }

    #[test]
    fn another_origin_is_found() {
        let dir = std::env::temp_dir().join(format!("fab-parts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rows: String = (1..=8).map(|i| format!("R{i},{},{},0,Top\n", i * 5 + 100, 57)).collect();
        let f = dir.join("cpl.csv");
        std::fs::write(&f, format!("Designator,Mid X(mm),Mid Y(mm),Rotation,Layer\n{rows}")).unwrap();
        let k = fab_import::load(&[f], &Default::default());
        std::fs::remove_dir_all(&dir).unwrap();
        let (v, note) = place(&k.tables[0], &board(&[], &[]), &Transform::IDENTITY);
        assert_eq!(v[0].at, Pt::new(5_000_000, 7_000_000));
        assert!(note.unwrap().contains("-100.000, -50.000"));
    }
}
