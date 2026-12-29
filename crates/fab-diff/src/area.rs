//! Compares the drawn area of one layer.

use fab_geom::{BBox, Contour, NM_PER_MM, Shape, Shapes, area_mm2, area2, grow, subtract};

pub struct AreaDiff {
    /// In the old layer and further than the tolerance from anything in the new one.
    pub removed: Shapes,
    pub added: Shapes,
    /// Everything grew (or shrank, when negative) by about this much, in millimetres.
    pub uniform: Option<f64>,
}

/// Parts of `a` further than `d` nanometres away from `b`.
fn beyond(a: &Shapes, b: &Shapes, d: i32) -> Shapes {
    far_from(&subtract(a, b), b, d)
}

/// Parts of the raw difference `raw` further than `d` nanometres away from `b`.
fn far_from(raw: &Shapes, b: &Shapes, d: i32) -> Shapes {
    if raw.is_empty() {
        return Vec::new();
    }
    let mut s = subtract(raw, &grow(b, d));
    // Rounding crumbs smaller than the tolerance squared.
    let least = 8 * (d as i128) * (d as i128);
    s.retain(|s| s.iter().map(|c| area2(c)).sum::<i128>() > least);
    s
}

/// Compares two areas. `most_nm` is the largest overall growth that may be reported as one
/// finding instead of a rim around every pad.
pub fn compare(old: &Shapes, new: &Shapes, tolerance: i32, most_nm: i32) -> AreaDiff {
    let mut out = AreaDiff {
        removed: beyond(old, new, tolerance),
        added: beyond(new, old, tolerance),
        uniform: None,
    };
    // Many separate differences in one direction only suggest that the features were resized.
    let (more, fewer) = (out.added.len(), out.removed.len());
    if more.max(fewer) < 20 || more.min(fewer) * 4 > more.max(fewer) {
        return out;
    }
    let growing = more > fewer;
    // Steps of a quarter. A wider allowance never leaves more, so halving finds the smallest
    // growth that explains nearly all of it.
    let mut steps = Vec::new();
    let mut d = tolerance.max(5000);
    while d < most_nm {
        d = ((d + d / 4) / 1000 * 1000).min(most_nm);
        steps.push(d);
    }
    let raw = if growing { subtract(new, old) } else { subtract(old, new) };
    let base = if growing { old } else { new };
    let mut best = None;
    let (mut lo, mut hi) = (0, steps.len());
    while lo < hi {
        let k = (lo + hi) / 2;
        let left = far_from(&raw, base, steps[k]);
        if left.len() * 10 <= more.max(fewer) {
            best = Some((steps[k], left));
            hi = k;
        } else {
            lo = k + 1;
        }
    }
    if let Some((d, left)) = best {
        out.uniform = Some(d as f64 / NM_PER_MM * if growing { 1.0 } else { -1.0 });
        if growing { out.added = left } else { out.removed = left }
    }
    out
}

/// Area enclosed by an outline drawn with lines of the given width, or `None` if it is open.
pub fn enclosed(line: &Shapes, width_nm: i32) -> Option<Shapes> {
    let mut out: Shapes = Vec::new();
    for s in line.iter().filter(|s| s.len() > 1) {
        // Holes run clockwise; turn them into solids and add half the line around them.
        let inner: Vec<Contour> =
            s[1..].iter().map(|c| c.iter().rev().copied().collect()).collect();
        let r = grow(&fab_geom::union(&inner), width_nm / 2);
        // A closed line inside another one is a cutout, and so on.
        out = if out.is_empty() {
            r
        } else {
            let mut x = subtract(&out, &r);
            x.extend(subtract(&r, &out));
            x
        };
    }
    (!out.is_empty()).then_some(out)
}

/// Neighbouring pieces, which belong to one change.
pub struct Cluster {
    pub bbox: BBox,
    pub added: f64,
    pub removed: f64,
    /// A point inside each piece, for finding out what it belongs to.
    pub inside: Vec<fab_geom::Pt>,
}

pub fn clusters(d: &AreaDiff, gap_mm: f64) -> Vec<Cluster> {
    // Pieces whose surroundings touch belong together. Bounding boxes would not do: a rim
    // along the board edge surrounds everything else.
    let all: Shapes = d.added.iter().chain(&d.removed).cloned().collect();
    let around = grow(&all, (gap_mm / 2.0 * NM_PER_MM) as i32);
    let locator = fab_geom::Locator::new(&around);
    let mut out: std::collections::BTreeMap<u32, Cluster> = Default::default();
    let mut alone = u32::MAX;
    for (shapes, is_added) in [(&d.added, true), (&d.removed, false)] {
        for s in shapes {
            let a = area_mm2(&vec![s.clone()]);
            let (added, removed) = if is_added { (a, 0.0) } else { (0.0, a) };
            let inside = interior(s);
            let id = locator.find(inside).unwrap_or_else(|| {
                alone -= 1;
                alone
            });
            let c = Cluster { bbox: BBox::of(s), added, removed, inside: vec![inside] };
            match out.get_mut(&id) {
                None => {
                    out.insert(id, c);
                }
                Some(o) => {
                    o.bbox.join(&c.bbox);
                    o.added += added;
                    o.removed += removed;
                    o.inside.push(inside);
                }
            }
        }
    }
    let mut v: Vec<Cluster> = out.into_values().collect();
    v.sort_by(|a, b| (b.added + b.removed).total_cmp(&(a.added + a.removed)));
    v
}

/// Some point inside a shape: the middle of its largest triangle.
fn interior(s: &Shape) -> fab_geom::Pt {
    let (pts, idx) = fab_geom::triangulate(&vec![s.clone()]);
    idx.chunks(3)
        .map(|t| [pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]])
        .max_by_key(|t| area2(t).abs())
        .map(|t| {
            let m = |f: fn(&fab_geom::Pt) -> i32| (t.iter().map(|q| f(q) as i64).sum::<i64>() / 3) as i32;
            fab_geom::Pt::new(m(|q| q.x), m(|q| q.y))
        })
        .unwrap_or(s[0][0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_geom::{circle, p, rect, union};

    fn pads(grow: f64) -> Shapes {
        let v: Vec<Contour> = (0..100)
            .map(|i| rect(p((i % 10) as f64 * 3.0, (i / 10) as f64 * 3.0), 1.0 + grow, 1.5 + grow))
            .collect();
        union(&v)
    }

    #[test]
    fn tolerance_hides_only_small_differences() {
        let d = compare(&pads(0.0), &pads(0.008), 5000, 100_000);
        assert!(d.added.is_empty() && d.removed.is_empty() && d.uniform.is_none());
        // 4 um rims everywhere must not hide one real change next to them.
        let mut v: Vec<Contour> = pads(0.008).into_iter().flatten().collect();
        v.push(rect(p(0.7, 0.0), 0.5, 0.05));
        let d = compare(&pads(0.0), &union(&v), 5000, 100_000);
        assert_eq!((d.added.len(), d.removed.len()), (1, 0));
    }

    #[test]
    fn uniform_growth_is_one_finding() {
        let d = compare(&pads(0.0), &pads(0.1), 5000, 100_000);
        assert!((0.045..0.07).contains(&d.uniform.unwrap()), "{:?}", d.uniform);
        assert!(d.added.is_empty() && d.removed.is_empty());
        // One pad vanished as well.
        let mut fewer = pads(0.1);
        fewer.pop();
        let d = compare(&pads(0.0), &fewer, 5000, 100_000);
        assert!(d.uniform.is_some());
        assert_eq!((d.added.len(), d.removed.len()), (0, 1));
    }

    #[test]
    fn outline_area_ignores_line_width() {
        let ring = |w: f64| {
            union(&[
                rect(p(0.0, 0.0), 50.0 + w, 30.0 + w),
                fab_geom::hole(rect(p(0.0, 0.0), 50.0 - w, 30.0 - w)),
                rect(p(5.0, 5.0), 4.0 + w, 4.0 + w),
                fab_geom::hole(rect(p(5.0, 5.0), 4.0 - w, 4.0 - w)),
            ])
        };
        for w in [0.05, 0.4] {
            let a = enclosed(&ring(w), (w * NM_PER_MM) as i32).unwrap();
            assert!((area_mm2(&a) - (1500.0 - 16.0)).abs() < 0.01, "{}", area_mm2(&a));
        }
        assert!(enclosed(&pads(0.0), 1000).is_none());
    }

    #[test]
    fn neighbours_form_one_change() {
        let d = AreaDiff {
            added: union(&[circle(p(0.0, 0.0), 0.2), circle(p(0.4, 0.0), 0.2)]),
            removed: union(&[circle(p(9.0, 0.0), 0.2)]),
            uniform: None,
        };
        assert_eq!(clusters(&d, 0.5).len(), 2);
        let rim = AreaDiff {
            added: union(&[
                rect(p(0.0, 0.0), 50.0, 50.0),
                fab_geom::hole(rect(p(0.0, 0.0), 49.0, 49.0)),
                circle(p(1.0, 0.0), 0.2),
            ]),
            removed: union(&[circle(p(1.1, 0.0), 0.2)]),
            uniform: None,
        };
        assert_eq!(clusters(&rim, 0.5).len(), 2);
    }
}
