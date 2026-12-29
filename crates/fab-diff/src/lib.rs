//! Compares two manufacturing packages.

pub mod align;
pub mod area;
pub mod drills;
pub mod nets;
pub mod parts;
pub mod report;

pub use align::Transform;

use fab_geom::{BBox, Locator, NM_PER_MM, Pt, Shapes, contains, intersect, union};
use fab_import::{Layer, Object, ObjectKind, Package, Role, Side};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How much a change matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The board would probably not work or not fit.
    Blocking,
    /// Someone should look at it.
    Review,
    /// Expected or harmless.
    Info,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Topic {
    Nets,
    Layers,
    Outline,
    Drills,
    Placement,
    Bom,
    Parts,
    Artwork,
}

#[derive(Clone, Debug)]
pub struct Change {
    pub level: Level,
    pub topic: Topic,
    /// Index into [`Comparison::layers`].
    pub layer: Option<usize>,
    pub title: String,
    pub detail: String,
    /// Where it is, in the old package's coordinates.
    pub at: Vec<BBox>,
}

/// One layer in both packages.
pub struct LayerPair {
    pub role: Role,
    /// Index into the package's layers.
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub removed: Shapes,
    pub added: Shapes,
}

pub struct Comparison {
    /// Placements of the board in the new package; more than one means a panel.
    pub placements: Vec<Transform>,
    /// The placement that was compared.
    pub used: usize,
    pub layers: Vec<LayerPair>,
    /// Most serious first.
    pub changes: Vec<Change>,
    /// What was done and what could not be checked.
    pub notes: Vec<String>,
    /// Parts as the original and the changed placement file have them, on the original board.
    pub placed: [Vec<parts::Placed>; 2],
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Differences up to this distance are ignored.
    pub tolerance_mm: f64,
    /// Which board of a panel to compare.
    pub placement: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { tolerance_mm: 0.005, placement: 0 }
    }
}

/// Most changes listed one by one per layer; the rest are summed up in a single entry.
const MAX_LISTED: usize = 200;

/// Compares one set of the old package with one set of the new.
pub fn compare(
    old: &Package,
    old_set: &str,
    new: &Package,
    new_set: &str,
    options: &Options,
) -> Comparison {
    let tolerance = (options.tolerance_mm.clamp(0.0005, 1.0) * NM_PER_MM) as i32;
    let pick = |k: &Package, set: &str| -> Vec<usize> {
        (0..k.layers.len()).filter(|i| k.layers[*i].set == set).collect()
    };
    let (mut oi, mut ni) = (pick(old, old_set), pick(new, new_set));
    let mut notes = Vec::new();
    // Parts lists can be compared on their own.
    let no_layers = oi.is_empty() || ni.is_empty();
    if no_layers {
        (oi, ni) = (vec![], vec![]);
        notes.push("Only parts were compared, because one of the packages has no gerbers".into());
    }
    let mut changes = Vec::new();

    let (placements, used) = if no_layers {
        (vec![Transform::IDENTITY], 0)
    } else {
        place(old, &oi, new, &ni, options, &mut notes)
    };
    let t = placements[used];

    // Work out where the board is, so a panel frame is not reported on every layer.
    let old_box = old.board_box(old_set);
    let new_box = new.board_box(new_set).filter(|_| !no_layers).map(|b| {
        let mut r = BBox::EMPTY;
        r.add(t.apply(Pt::new(b.min[0], b.min[1])));
        r.add(t.apply(Pt::new(b.max[0], b.max[1])));
        r
    });
    let mut board = None;
    if let (Some(a), Some(b)) = (old_box, new_box) {
        let (s, n) = (a.size_mm(), b.size_mm());
        let margin = [
            a.min[0] as i64 - b.min[0] as i64,
            b.max[0] as i64 - a.max[0] as i64,
            a.min[1] as i64 - b.min[1] as i64,
            b.max[1] as i64 - a.max[1] as i64,
        ]
        .map(|v| v as f64 / NM_PER_MM);
        let framed = margin.iter().all(|m| *m > -0.05) && margin.iter().any(|m| *m > 1.0);
        if framed || placements.len() > 1 {
            board = Some(board_area(old, &oi, a));
            changes.push(Change {
                level: Level::Info,
                topic: Topic::Outline,
                layer: None,
                title: if placements.len() > 1 {
                    format!("Panel with {} boards, {:.2} × {:.2} mm", placements.len(), n[0], n[1])
                } else {
                    format!("A frame was added around the board: {:.2} × {:.2} mm", n[0], n[1])
                },
                detail: format!(
                    "The board itself is {:.2} × {:.2} mm. Margins: left {:.2}, right {:.2}, bottom {:.2}, top {:.2} mm. Artwork in the frame is not compared.",
                    s[0], s[1], margin[0], margin[1], margin[2], margin[3]
                ),
                at: vec![b],
            });
        } else if old.has_outline(old_set) && new.has_outline(new_set) {
            let d = [n[0] - s[0], n[1] - s[1]];
            if d.iter().any(|d| d.abs() > 0.02) {
                changes.push(Change {
                    level: Level::Blocking,
                    topic: Topic::Outline,
                    layer: None,
                    title: format!(
                        "Board size changed from {:.2} × {:.2} to {:.2} × {:.2} mm",
                        s[0], s[1], n[0], n[1]
                    ),
                    detail: "Measured between the centres of the outline".into(),
                    at: vec![a],
                });
            }
        }
    }
    let on_board = |q: Pt| board.as_ref().is_none_or(|b| b.iter().any(|s| contains(s, q)));

    // Pair layers by what they are.
    let mut roles: BTreeMap<(u32, u32), (Role, Vec<usize>, Vec<usize>)> = BTreeMap::new();
    for (k, idx, is_old) in [(old, &oi, true), (new, &ni, false)] {
        for &i in idx {
            let role = &k.layers[i].role;
            if role.is_drill() || matches!(role, Role::Drawing | Role::Unknown) {
                continue;
            }
            let e = roles.entry(role.order()).or_insert((role.clone(), vec![], vec![]));
            if is_old { e.1.push(i) } else { e.2.push(i) }
        }
    }
    let mut layers = Vec::new();
    for (role, a, b) in roles.into_values() {
        for i in 0..a.len().max(b.len()) {
            layers.push(LayerPair {
                role: role.clone(),
                old: a.get(i).copied(),
                new: b.get(i).copied(),
                removed: vec![],
                added: vec![],
            });
        }
    }

    // New artwork in the old package's coordinates.
    let moved: Vec<Shapes> = layers
        .par_iter()
        .map(|l| l.new.map_or(vec![], |i| t.shapes(&new.layers[i].art.shapes)))
        .collect();
    let diffs: Vec<Option<area::AreaDiff>> = layers
        .par_iter()
        .zip(&moved)
        .map(|(l, new_shapes)| {
            let old_shapes = &old.layers[l.old?].art.shapes;
            let new_layer = &new.layers[l.new?];
            if l.role == Role::Outline {
                let near = board.as_ref().map(|b| fab_geom::grow(b, 500_000));
                let line = |l: &Layer| {
                    let w = l.art.tools.iter().filter(|t| t.strokes > 0).filter_map(|t| t.diameter);
                    (w.fold(0.0, f64::max) * NM_PER_MM) as i32
                };
                let o = area::enclosed(old_shapes, line(&old.layers[l.old?]));
                let n = area::enclosed(new_shapes, line(new_layer));
                if let (Some(o), Some(mut n)) = (o, n) {
                    if let Some(near) = &near {
                        n = intersect(&n, near);
                        // Counting from a frame inwards, the board is the part left out.
                        let shared = fab_geom::area_mm2(&intersect(&o, &n));
                        if shared < 0.5 * fab_geom::area_mm2(&o) {
                            n = fab_geom::subtract(near, &n);
                        }
                    }
                    return Some(area::compare(&o, &n, tolerance, 0));
                }
            }
            // Copper grows for etching by some hundredths, mask openings by more.
            let most = match l.role {
                Role::Copper(_) | Role::Inner(_) => 60_000,
                Role::Mask(_) => 120_000,
                _ => 0,
            };
            Some(match &board {
                Some(b) if l.role != Role::Outline => {
                    let (o, n) = (intersect(old_shapes, b), intersect(new_shapes, b));
                    area::compare(&o, &n, tolerance, most)
                }
                Some(b) => {
                    // The line itself is half outside the board, so leave it some room.
                    let near = fab_geom::grow(b, 500_000);
                    area::compare(old_shapes, &intersect(new_shapes, &near), tolerance, most)
                }
                None => area::compare(old_shapes, new_shapes, tolerance, most),
            })
        })
        .collect();

    for (n, d) in diffs.into_iter().enumerate() {
        match d {
            Some(d) => {
                layer_changes(n, &layers[n], &d, old, new, &t, &mut changes);
                layers[n].added = d.added;
                layers[n].removed = d.removed;
            }
            None => presence_change(n, &layers[n], old, new, &mut changes),
        }
    }
    order_changes(&layers, old, &moved, board.as_ref(), tolerance, &mut changes);
    let a = parts::gather(old, old_set, &Transform::IDENTITY, "old", &mut notes);
    let b = parts::gather(new, new_set, &t, "new", &mut notes);
    let motions = parts::compare_pads(&a.pads, &b.pads, &layers, &mut changes);
    parts::compare(&a, &b, &motions, &layers, &mut changes, &mut notes);
    let placed = [a.placed.unwrap_or_default(), b.placed.unwrap_or_default()];

    // Holes.
    let files = |k: &'_ Package, idx: &[usize]| -> Vec<usize> {
        let holes = |r: &Role| r.is_drill() || *r == Role::Rout;
        idx.iter().copied().filter(|i| holes(&k.layers[*i].role)).collect()
    };
    let (of, nf) = (files(old, &oi), files(new, &ni));
    let old_files: Vec<&Layer> = of.iter().map(|i| &old.layers[*i]).collect();
    let new_files: Vec<&Layer> = nf.iter().map(|i| &new.layers[*i]).collect();
    let old_holes = drills::holes(&old_files, &Transform::IDENTITY);
    let new_holes = drills::holes(&new_files, &t);
    if new_files.is_empty() && !old_files.is_empty() {
        changes.push(Change {
            level: Level::Blocking,
            topic: Topic::Drills,
            layer: None,
            title: "There are no drill files any more".into(),
            detail: format!("The old package has {} holes", old_holes.len()),
            at: vec![],
        });
    }
    let matched = drills::pair(&old_holes, &new_holes, old_files.len());
    if !new_files.is_empty() {
        changes.extend(drills::compare(
            &old_files, &new_files, &old_holes, &new_holes, &matched, &on_board, tolerance,
        ));
    }

    // Connectivity.
    let deepest = |k: &Package, idx: &[usize]| {
        idx.iter()
            .filter_map(|i| match k.layers[*i].role {
                Role::Inner(n) => Some(n),
                _ => None,
            })
            .max()
            .unwrap_or(1)
    };
    let last = deepest(old, &oi).max(deepest(new, &ni)) + 1;
    let number = |r: &Role| match r {
        Role::Copper(Side::Top) => Some(1),
        Role::Copper(Side::Bottom) => Some(last),
        Role::Inner(n) => Some(*n),
        _ => None,
    };
    let info = |l: &Layer| match l.role {
        Role::Drill { plated, span } => (plated != Some(false), span.unwrap_or((1, last))),
        _ => (false, (1, last)),
    };
    let copper_pads = pads(old, new, &t, &layers, &number);
    if no_layers {
    } else if copper_pads.is_empty() || old_holes.is_empty() || new_holes.is_empty() {
        notes.push("Connections could not be checked: copper or drill files are missing".into());
    } else {
        let old_layers: Vec<(u32, &Shapes)> = layers
            .iter()
            .filter_map(|l| Some((number(&l.role)?, &old.layers[l.old?].art.shapes)))
            .collect();
        let new_layers: Vec<(u32, &Shapes)> = layers
            .iter()
            .zip(&moved)
            .filter_map(|(l, s)| l.new.and(number(&l.role)).map(|n| (n, s)))
            .collect();
        let via = |h: &drills::Hole, span| nets::Via { at: h.at, d: h.d, span };
        let old_vias: Vec<nets::Via> = old_holes
            .iter()
            .filter(|h| info(old_files[h.file]).0)
            .map(|h| via(h, info(old_files[h.file]).1))
            .collect();
        // The fab's files often do not say which layers a hole joins: use the old answer.
        let mut new_vias = Vec::new();
        for (h, q) in old_holes.iter().zip(&matched.pairs) {
            if let Some(q) = q.map(|q| &new_holes[q]) {
                let (plated, span) = match new_files[q.file].role {
                    Role::Drill { plated, .. } => {
                        let i = info(old_files[h.file]);
                        (plated.unwrap_or(i.0), i.1)
                    }
                    _ => info(old_files[h.file]),
                };
                if plated {
                    // Same size as before, because the tool allows for plating.
                    let d = h.d.min(q.d);
                    new_vias.push(nets::Via { at: q.at, d, span });
                }
            }
        }
        for h in matched.extra.iter().map(|i| &new_holes[*i]).filter(|h| on_board(h.at)) {
            let (plated, span) = info(new_files[h.file]);
            if plated {
                new_vias.push(via(h, span));
            }
        }
        let a = nets::Copper::new(&old_layers, &old_vias);
        let b = nets::Copper::new(&new_layers, &new_vias);
        let mut r = nets::compare(&a, &b, &copper_pads);
        for x in &mut r.changes {
            x.layer = x.layer.and_then(|n| {
                layers.iter().position(|l| number(&l.role) == Some(n as u32))
            });
        }
        notes.push(format!(
            "Connections checked: {} pads and vias in {} nets, {} broken or shorted",
            r.pads,
            r.nets,
            r.changes.iter().filter(|c| c.level == Level::Blocking).count()
        ));
        if new_layers.len() < old_layers.len() {
            notes.push("Copper layers are missing, so nets that need them show as broken".into());
        }
        changes.extend(r.changes);
    }

    for (k, idx, which) in [(old, &oi, "old"), (new, &ni, "new")] {
        for l in idx.iter().map(|i| &k.layers[*i]) {
            if l.role == Role::Unknown {
                notes.push(format!("{} in the {which} package was not recognised or compared", l.name));
            }
            for n in l.art.notes.iter().filter(|n| n.severity == fab_import::Severity::Warning) {
                notes.push(format!("{} ({which}): {}", l.name, n.text));
            }
        }
    }
    changes.sort_by_key(|c| (c.level, c.topic, c.layer));
    Comparison { placements, used, layers, changes, notes, placed }
}

/// Finds the board in the new package.
fn place(
    old: &Package,
    oi: &[usize],
    new: &Package,
    ni: &[usize],
    options: &Options,
    notes: &mut Vec<String>,
) -> (Vec<Transform>, usize) {
    let points = |k: &Package, idx: &[usize], want: &dyn Fn(&Role) -> bool| -> Vec<Pt> {
        idx.iter()
            .map(|i| &k.layers[*i])
            .filter(|l| want(&l.role))
            .flat_map(|l| &l.art.objects)
            .filter(|o| matches!(o.kind, ObjectKind::Hole | ObjectKind::Slot | ObjectKind::Flash))
            .map(|o| align::centre(&o.bbox))
            .collect()
    };
    let attempts: [(&str, &dyn Fn(&Role) -> bool); 2] = [
        ("holes", &|r| r.is_drill()),
        ("pads", &|r| matches!(r, Role::Copper(_) | Role::Mask(_))),
    ];
    for (what, want) in attempts {
        let found = align::find(&points(old, oi, want), &points(new, ni, want));
        if !found.is_empty() {
            let used = options.placement.min(found.len() - 1);
            let (t, share) = found[used];
            notes.push(format!(
                "Aligned by {what}: {:.1} % match, {}",
                share * 100.0,
                t.describe()
            ));
            return (found.into_iter().map(|f| f.0).collect(), used);
        }
    }
    notes.push("The packages could not be aligned, so they are compared in place".into());
    (vec![Transform::IDENTITY], 0)
}

/// Area of the board: inside of the outline when it is closed, else its bounding box.
fn board_area(k: &Package, idx: &[usize], b: BBox) -> Shapes {
    let ring = idx
        .iter()
        .map(|i| &k.layers[*i])
        .filter(|l| l.role == Role::Outline)
        .flat_map(|l| &l.art.shapes)
        .filter(|s| s.len() > 1)
        .max_by_key(|s| fab_geom::area2(&s[0]));
    if let Some(s) = ring {
        let r = BBox::of(&s[..1]);
        let near = (0..2).all(|i| {
            r.min[i] <= b.min[i].saturating_add(10_000) && r.max[i] >= b.max[i].saturating_sub(10_000)
        });
        if near {
            return union(&s[..1]);
        }
    }
    let c = vec![
        Pt::new(b.min[0], b.min[1]),
        Pt::new(b.max[0], b.min[1]),
        Pt::new(b.max[0], b.max[1]),
        Pt::new(b.min[0], b.max[1]),
    ];
    vec![vec![c]]
}

fn presence_change(
    n: usize,
    l: &LayerPair,
    old: &Package,
    new: &Package,
    out: &mut Vec<Change>,
) {
    let (level, title, detail) = match (l.old, l.new) {
        (Some(i), None) => {
            let f = &old.layers[i];
            // An empty file carries no information, so losing it changes nothing.
            if f.art.shapes.is_empty() {
                return;
            }
            let level = match l.role {
                Role::Copper(_) | Role::Inner(_) | Role::Mask(_) | Role::Outline => Level::Blocking,
                _ => Level::Review,
            };
            (level, format!("{} is missing", l.role.label()), format!("Was {}", f.name))
        }
        (None, Some(i)) => {
            let level = match l.role {
                Role::Rout => Level::Info,
                _ => Level::Review,
            };
            let name = &new.layers[i].name;
            (level, format!("{} was added", l.role.label()), format!("New file {name}"))
        }
        _ => return,
    };
    out.push(Change { level, topic: Topic::Layers, layer: Some(n), title, detail, at: vec![] });
}

fn describe_object(l: &Layer, o: &Object) -> Option<String> {
    let pin = o.pin.map(|i| l.art.pins[i as usize].as_str());
    let net = o.net.map(|i| l.art.nets[i as usize].as_str());
    match (pin, net) {
        (Some(q), Some(n)) => Some(format!("{q}, net {n}")),
        (Some(q), None) => Some(q.to_string()),
        (None, Some(n)) => Some(format!("net {n}")),
        _ => None,
    }
}

fn layer_changes(
    n: usize,
    l: &LayerPair,
    d: &area::AreaDiff,
    old: &Package,
    new: &Package,
    t: &Transform,
    out: &mut Vec<Change>,
) {
    let (Some(a), Some(b)) = (l.old, l.new) else { return };
    let (a, b) = (&old.layers[a], &new.layers[b]);
    let (level, topic) = match l.role {
        Role::Outline => (Level::Review, Topic::Outline),
        _ => (Level::Review, Topic::Artwork),
    };
    if let Some(u) = d.uniform {
        let how = if u > 0.0 { "larger" } else { "smaller" };
        out.push(Change {
            level: Level::Review,
            topic,
            layer: Some(n),
            title: format!("Features are up to {:.3} mm {how} on each side", u.abs()),
            detail: match l.role {
                Role::Mask(_) => "Mask openings were resized. Only what differs beyond that is listed separately.".into(),
                _ => "Typical etch compensation, but gaps between features shrink by twice as much. Only what differs beyond that is listed separately.".into(),
            },
            at: vec![],
        });
    }
    let c = area::clusters(d, 0.3);
    // Look names up in whichever package has them.
    let mut names: Vec<BTreeSet<String>> = vec![BTreeSet::new(); c.len()];
    let has_names = |l: &Layer| !l.art.nets.is_empty() || !l.art.pins.is_empty();
    if has_names(a) || (has_names(b) && *t == Transform::IDENTITY) {
        for (set, c) in names.iter_mut().zip(&c).take(MAX_LISTED) {
            for q in c.inside.iter().take(8) {
                for l in [a, b].into_iter().filter(|l| has_names(l)) {
                    set.extend(l.art.object_at(*q).and_then(|o| describe_object(l, o)));
                }
            }
        }
    }
    for (c, names) in c.iter().zip(&names).take(MAX_LISTED) {
        let what = match (c.added > 0.0, c.removed > 0.0) {
            (true, false) => "Added",
            (false, true) => "Removed",
            _ => "Changed",
        };
        let s = c.bbox.size_mm();
        let mut title = format!("{what} {:.2} × {:.2} mm", s[0], s[1]);
        if !names.is_empty() {
            let shown: Vec<&str> = names.iter().take(2).map(String::as_str).collect();
            title = format!("{what} at {}", shown.join(" / "));
        }
        let mut parts = Vec::new();
        if c.added > 0.0 {
            parts.push(format!("+{:.4} mm²", c.added));
        }
        if c.removed > 0.0 {
            parts.push(format!("−{:.4} mm²", c.removed));
        }
        let detail = parts.join(", ");
        out.push(Change { level, topic, layer: Some(n), title, detail, at: vec![c.bbox] });
    }
    if c.len() > MAX_LISTED {
        let rest = &c[MAX_LISTED..];
        out.push(Change {
            level,
            topic,
            layer: Some(n),
            title: format!("{} smaller changes", rest.len()),
            detail: "Listed together because there are so many".into(),
            at: rest.iter().map(|c| c.bbox).collect(),
        });
    }
}

/// A layer that differs a lot from its partner may really be another layer.
fn order_changes(
    layers: &[LayerPair],
    old: &Package,
    moved: &[Shapes],
    board: Option<&Shapes>,
    tolerance: i32,
    out: &mut Vec<Change>,
) {
    let changed = |s: &LayerPair| fab_geom::area_mm2(&s.added) + fab_geom::area_mm2(&s.removed);
    let inner: Vec<usize> = (0..layers.len()).filter(|i| layers[*i].role.is_copper()).collect();
    for &i in &inner {
        let (Some(_), Some(o)) = (layers[i].new, layers[i].old) else { continue };
        let own = changed(&layers[i]);
        if own < 0.02 * fab_geom::area_mm2(&old.layers[o].art.shapes) {
            continue;
        }
        let new_shapes = match board {
            Some(b) => intersect(&moved[i], b),
            None => moved[i].clone(),
        };
        let best = inner
            .par_iter()
            .filter(|j| **j != i)
            .filter_map(|&j| {
                // Most layers are ruled out without looking at tolerances.
                let shapes = &old.layers[layers[j].old?].art.shapes;
                let lost = fab_geom::area_mm2(&fab_geom::subtract(shapes, &new_shapes));
                if lost > own * 0.2 {
                    return None;
                }
                let d = area::compare(&old.layers[layers[j].old?].art.shapes, &new_shapes, tolerance, 60_000);
                let a = fab_geom::area_mm2(&d.added) + fab_geom::area_mm2(&d.removed);
                Some((a, j))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((a, j)) = best.filter(|b| b.0 < own * 0.2) {
            // With the wrong layer in place its single differences mean nothing.
            out.retain(|x| x.layer != Some(i) || x.topic != Topic::Artwork);
            out.push(Change {
                level: Level::Blocking,
                topic: Topic::Layers,
                layer: Some(i),
                title: format!(
                    "{} looks like the old {}",
                    layers[i].role.label(),
                    layers[j].role.label()
                ),
                detail: format!("Differs by {a:.1} mm² from that one, but by {own:.1} mm² from the old layer in its own place. Its single differences are not listed."),
                at: vec![],
            });
        }
    }
}

/// Pads and vias of the old copper, used as test points for the connection check.
fn pads(
    old: &Package,
    new: &Package,
    t: &Transform,
    layers: &[LayerPair],
    number: &dyn Fn(&Role) -> Option<u32>,
) -> Vec<nets::Pad> {
    let mut v = Vec::new();
    // With pin names on both sides, parts may move without looking like broken nets.
    let named = |k: &Package, pick: &dyn Fn(&LayerPair) -> Option<usize>| {
        layers.iter().any(|l| {
            l.role.is_copper() && pick(l).is_some_and(|i| !k.layers[i].art.pins.is_empty())
        })
    };
    let by_pin = named(old, &|l| l.old) && named(new, &|l| l.new);
    let short = |s: &str| s.split(" (").next().unwrap_or(s).to_string();
    for l in layers {
        let (Some(i), Some(n)) = (l.old, number(&l.role)) else { continue };
        let art = &old.layers[i].art;
        let mut places: HashMap<String, Vec<Pt>> = HashMap::new();
        if let Some(l) = l.new.filter(|_| by_pin).map(|i| &new.layers[i]) {
            for o in l.art.objects.iter().filter(|o| o.dark) {
                if let Some(q) = o.pin {
                    let at = t.apply(align::centre(&o.bbox));
                    places.entry(short(&l.art.pins[q as usize])).or_default().push(at);
                }
            }
        }
        let locator = Locator::new(&art.shapes);
        let mut seen: HashMap<(i32, i32), usize> = HashMap::new();
        for o in art.objects.iter().filter(|o| o.dark) {
            if o.kind != ObjectKind::Flash && o.pin.is_none() {
                continue;
            }
            let at = align::centre(&o.bbox);
            if locator.find(at).is_none() {
                continue;
            }
            let pin = o.pin.map(|i| art.pins[i as usize].clone());
            let mut new_at = at;
            if by_pin {
                let far = |q: &&Pt| (q.x as i64 - at.x as i64).pow(2) + (q.y as i64 - at.y as i64).pow(2);
                let found = pin.as_ref().and_then(|q| places.get(&short(q)));
                match found.and_then(|v| v.iter().min_by_key(far)) {
                    Some(q) => new_at = *q,
                    None => continue,
                }
            }
            let net = o.net.map(|i| art.nets[i as usize].clone());
            match seen.get(&(at.x, at.y)) {
                Some(&k) => {
                    let q: &mut nets::Pad = &mut v[k];
                    q.pin = q.pin.take().or(pin);
                    q.net = q.net.take().or(net);
                }
                None => {
                    seen.insert((at.x, at.y), v.len());
                    v.push(nets::Pad { layer: n, at, new_at, bbox: o.bbox, pin, net });
                }
            }
        }
    }
    v
}
