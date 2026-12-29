//! Shape builders. All inputs are millimetres.

use crate::{ARC_TOLERANCE_MM, Contour, P, area2, p};
use std::f64::consts::{PI, TAU};

/// Segments for a full circle, always a multiple of four so its extents are exact.
fn circle_segments(r: f64) -> usize {
    if r <= ARC_TOLERANCE_MM {
        return 8;
    }
    let n = PI / (1.0 - ARC_TOLERANCE_MM / r).acos();
    ((n / 4.0).ceil() as usize * 4).clamp(12, 1440)
}

/// Round to nanometres, drop repeated points and make the contour a solid.
pub fn contour(pts: impl IntoIterator<Item = P>) -> Contour {
    let mut c: Contour = pts.into_iter().map(P::to_nm).collect();
    c.dedup();
    while c.len() > 1 && c.first() == c.last() {
        c.pop();
    }
    if area2(&c) < 0 {
        c.reverse();
    }
    c
}

/// Turn a solid contour into a hole.
pub fn hole(mut c: Contour) -> Contour {
    c.reverse();
    c
}

pub fn circle(c: P, d: f64) -> Contour {
    regular(c, d, circle_segments(d / 2.0), 0.0)
}

pub fn regular(c: P, d: f64, n: usize, rot: f64) -> Contour {
    contour((0..n).map(|i| {
        let a = rot + TAU * i as f64 / n as f64;
        c + p(a.cos() * d / 2.0, a.sin() * d / 2.0)
    }))
}

pub fn rect(c: P, w: f64, h: f64) -> Contour {
    let (x, y) = (w / 2.0, h / 2.0);
    contour([c + p(-x, -y), c + p(x, -y), c + p(x, y), c + p(-x, y)])
}

pub fn obround(c: P, w: f64, h: f64) -> Contour {
    let d = w.min(h);
    let o = p((w - d) / 2.0, (h - d) / 2.0);
    capsule(c - o, c + o, d)
}

/// Line with round ends as a single convex contour.
pub fn capsule(a: P, b: P, w: f64) -> Contour {
    if (b - a).len() < 1e-9 {
        return circle(a, w);
    }
    let r = w / 2.0;
    let half = circle_segments(r) / 2;
    let dir = (b - a).angle();
    let cap = |c: P, from: f64| {
        (0..=half).map(move |i| {
            let t = from + PI * i as f64 / half as f64;
            c + p(t.cos() * r, t.sin() * r)
        })
    };
    contour(cap(b, dir - PI / 2.0).chain(cap(a, dir + PI / 2.0)))
}

pub fn stroke_line(a: P, b: P, w: f64) -> Vec<Contour> {
    vec![capsule(a, b, w)]
}

/// Area swept by a convex aperture outline (centred on 0,0) moving from `a` to `b`.
pub fn sweep_convex(outline: &[P], a: P, b: P) -> Contour {
    hull(outline.iter().flat_map(|&q| [q + a, q + b]).collect())
}

fn hull(mut v: Vec<P>) -> Contour {
    v.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let cross = |o: P, a: P, b: P| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let half = |it: &mut dyn Iterator<Item = P>| {
        let mut h: Vec<P> = Vec::new();
        for q in it {
            while h.len() >= 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut lower = half(&mut v.iter().copied());
    lower.extend(half(&mut v.iter().rev().copied()));
    contour(lower)
}

/// Signed sweep from `a` to `b` around `c`. Coinciding ends mean a full circle.
pub fn sweep_angle(a: P, b: P, c: P, ccw: bool) -> f64 {
    if (a - b).len() < 1e-9 {
        return if ccw { TAU } else { -TAU };
    }
    let d = ((b - c).angle() - (a - c).angle()).rem_euclid(TAU);
    if ccw { d } else { d - TAU }
}

/// Points along an arc, including both ends exactly as given.
pub fn arc_points(a: P, b: P, c: P, ccw: bool) -> Vec<P> {
    let sweep = sweep_angle(a, b, c, ccw);
    let (r0, r1) = ((a - c).len(), (b - c).len());
    let steps = (circle_segments(r0.max(r1)) as f64 * sweep.abs() / TAU).ceil() as usize;
    let n = steps.max(1);
    let a0 = (a - c).angle();
    let mut v = vec![a];
    v.extend((1..n).map(|i| {
        let t = i as f64 / n as f64;
        // Files round the centre, so the radii differ slightly: blend from one to the other.
        let (r, ang) = (r0 + (r1 - r0) * t, a0 + sweep * t);
        c + p(ang.cos() * r, ang.sin() * r)
    }));
    v.push(b);
    v
}

pub fn stroke_arc(a: P, b: P, c: P, ccw: bool, w: f64) -> Vec<Contour> {
    let r = (a - c).len();
    if r <= w / 2.0 + ARC_TOLERANCE_MM {
        // The inner edge would collapse: a chain of short lines covers the same area.
        let pts = arc_points(a, b, c, ccw);
        return pts.windows(2).map(|s| capsule(s[0], s[1], w)).collect();
    }
    if (a - b).len() < 1e-9 {
        return vec![circle(c, 2.0 * r + w), hole(circle(c, 2.0 * r - w))];
    }
    let offset = |q: P, d: f64| {
        let v = q - c;
        let k = (v.len() + d) / v.len();
        c + p(v.x * k, v.y * k)
    };
    let edge = |d: f64| arc_points(offset(a, d), offset(b, d), c, ccw);
    let band = edge(w / 2.0)
        .into_iter()
        .chain(edge(-w / 2.0).into_iter().rev());
    vec![contour(band), circle(a, w), circle(b, w)]
}
