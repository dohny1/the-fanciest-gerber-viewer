//! Exact 2D geometry for manufacturing layers.
//!
//! Everything is a polygon with integer nanometre coordinates, so what is drawn, measured and
//! (later) compared is one and the same thing.
//!
//! Orientation matters: solid contours run counter-clockwise and holes clockwise, and areas are
//! filled with the non-zero rule. That way overlapping solids never cancel each other out.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_float::int::angle::Angle;
use i_overlay::mesh::int::outline::offset::IntOutlineOffset;
use i_overlay::mesh::int::style::{IntLineJoin, IntOutlineStyle};
use i_triangle::int::triangulator::IntTriangulator;
use std::f64::consts::PI;

mod build;
mod locate;
pub use locate::Locator;
pub use build::*;

/// Nanometre point.
pub type Pt = IntPoint<i32>;
pub type Contour = Vec<Pt>;
/// Outer contour followed by its holes.
pub type Shape = Vec<Contour>;
pub type Shapes = Vec<Shape>;

pub const NM_PER_MM: f64 = 1.0e6;
/// Largest usable coordinate (the boolean engine's limit): a little over one metre.
pub const MAX_NM: f64 = 1_073_000_000.0;
/// How far a flattened arc may deviate from the true one.
pub const ARC_TOLERANCE_MM: f64 = 0.001;

/// Millimetre point, used while building shapes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

pub fn p(x: f64, y: f64) -> P {
    P { x, y }
}

impl std::ops::Add for P {
    type Output = P;
    fn add(self, o: P) -> P {
        p(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for P {
    type Output = P;
    fn sub(self, o: P) -> P {
        p(self.x - o.x, self.y - o.y)
    }
}
impl P {
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    pub fn angle(self) -> f64 {
        self.y.atan2(self.x)
    }
    pub fn rotated(self, rad: f64) -> P {
        let (s, c) = rad.sin_cos();
        p(self.x * c - self.y * s, self.x * s + self.y * c)
    }
    pub fn to_nm(self) -> Pt {
        let q = |v: f64| (v * NM_PER_MM).round().clamp(-MAX_NM, MAX_NM) as i32;
        Pt::new(q(self.x), q(self.y))
    }
    /// Inside the range the geometry engine can represent?
    pub fn in_range(self) -> bool {
        let ok = |v: f64| v.is_finite() && (v * NM_PER_MM).abs() <= MAX_NM;
        ok(self.x) && ok(self.y)
    }
}

/// Axis-aligned box in nanometres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BBox {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl BBox {
    pub const EMPTY: BBox = BBox {
        min: [i32::MAX; 2],
        max: [i32::MIN; 2],
    };
    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0] || self.min[1] > self.max[1]
    }
    pub fn add(&mut self, q: Pt) {
        self.min = [self.min[0].min(q.x), self.min[1].min(q.y)];
        self.max = [self.max[0].max(q.x), self.max[1].max(q.y)];
    }
    pub fn join(&mut self, o: &BBox) {
        self.min = [self.min[0].min(o.min[0]), self.min[1].min(o.min[1])];
        self.max = [self.max[0].max(o.max[0]), self.max[1].max(o.max[1])];
    }
    pub fn contains(&self, q: Pt) -> bool {
        q.x >= self.min[0] && q.x <= self.max[0] && q.y >= self.min[1] && q.y <= self.max[1]
    }
    pub fn of(contours: &[Contour]) -> BBox {
        let mut b = BBox::EMPTY;
        contours.iter().flatten().for_each(|&q| b.add(q));
        b
    }
    /// Width and height in millimetres.
    pub fn size_mm(&self) -> [f64; 2] {
        if self.is_empty() {
            return [0.0; 2];
        }
        [0, 1].map(|i| (self.max[i] as f64 - self.min[i] as f64) / NM_PER_MM)
    }
    pub fn min_mm(&self) -> P {
        p(self.min[0] as f64 / NM_PER_MM, self.min[1] as f64 / NM_PER_MM)
    }
    pub fn max_mm(&self) -> P {
        p(self.max[0] as f64 / NM_PER_MM, self.max[1] as f64 / NM_PER_MM)
    }
}

/// Twice the signed area; positive means counter-clockwise.
pub fn area2(c: &[Pt]) -> i128 {
    let mut a = 0i128;
    for i in 0..c.len() {
        let (u, v) = (c[i], c[(i + 1) % c.len()]);
        a += u.x as i128 * v.y as i128 - v.x as i128 * u.y as i128;
    }
    a
}

pub fn area_mm2(shapes: &Shapes) -> f64 {
    let a: i128 = shapes.iter().flatten().map(|c| area2(c)).sum();
    a as f64 / 2.0 / (NM_PER_MM * NM_PER_MM)
}

const NONE: &[Contour] = &[];

/// Merge overlapping contours into clean, non-overlapping shapes.
pub fn union(contours: &[Contour]) -> Shapes {
    Overlay::<i32>::from_subj_and_clip(contours, NONE).overlay(OverlayRule::Subject, FillRule::NonZero)
}

pub fn combine(a: &Shapes, b: &[Contour], subtract: bool) -> Shapes {
    let subj: Vec<Contour> = a.iter().flatten().cloned().collect();
    let rule = if subtract { OverlayRule::Difference } else { OverlayRule::Union };
    Overlay::<i32>::from_subj_and_clip(&subj[..], b).overlay(rule, FillRule::NonZero)
}

/// Part of `a` that is also in `b`.
pub fn intersect(a: &Shapes, b: &Shapes) -> Shapes {
    let flat = |s: &Shapes| -> Vec<Contour> { s.iter().flatten().cloned().collect() };
    Overlay::<i32>::from_subj_and_clip(&flat(a)[..], &flat(b)[..])
        .overlay(OverlayRule::Intersect, FillRule::NonZero)
}

pub fn subtract(a: &Shapes, b: &Shapes) -> Shapes {
    let clip: Vec<Contour> = b.iter().flatten().cloned().collect();
    combine(a, &clip, true)
}

/// Moves every edge outwards by `d` nanometres, or inwards when negative.
pub fn grow(s: &Shapes, d: i32) -> Shapes {
    // Sharper corners than 60 degrees are cut off.
    let limit = Angle::from_radians_f64(PI / 3.0).unwrap_or(Angle::from_bits(0));
    let style = IntOutlineStyle::<i32>::new(d).line_join(IntLineJoin::Miter(limit));
    // The only error is a range overflow, which `MAX_NM` keeps out of reach.
    s.outline(&style).unwrap_or_else(|_| s.clone())
}

/// Triangle mesh: points in nanometres and three indices per triangle.
pub fn triangulate(shapes: &Shapes) -> (Vec<Pt>, Vec<u32>) {
    let t = IntTriangulator::<i32, u32>::default().uncheck_triangulate_shapes(shapes);
    (t.points, t.indices)
}

/// Non-zero winding test, which is how every shape here is filled.
pub fn contains(contours: &[Contour], q: Pt) -> bool {
    let mut w = 0;
    for c in contours {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            let side = (b.x as i128 - a.x as i128) * (q.y as i128 - a.y as i128)
                - (q.x as i128 - a.x as i128) * (b.y as i128 - a.y as i128);
            if a.y <= q.y && b.y > q.y && side > 0 {
                w += 1;
            } else if a.y > q.y && b.y <= q.y && side < 0 {
                w -= 1;
            }
        }
    }
    w != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_solids_do_not_cancel() {
        let s = union(&[rect(p(0.0, 0.0), 2.0, 2.0), rect(p(1.0, 0.0), 2.0, 2.0)]);
        assert_eq!(s.len(), 1);
        assert!((area_mm2(&s) - 6.0).abs() < 1e-9);
    }

    #[test]
    fn hole_is_covered_by_another_solid() {
        let ring = vec![circle(p(0.0, 0.0), 2.0), hole(circle(p(0.0, 0.0), 1.0))];
        assert!(!contains(&ring, p(0.0, 0.0).to_nm()));
        let mut both = ring.clone();
        both.push(circle(p(0.0, 0.0), 1.2));
        assert!((area_mm2(&union(&both)) - PI).abs() < 0.01);
    }

    #[test]
    fn subtraction_and_mesh_keep_area() {
        let s = combine(
            &union(&[rect(p(0.0, 0.0), 4.0, 4.0)]),
            &[circle(p(0.0, 0.0), 1.0)],
            true,
        );
        let want = 16.0 - PI / 4.0;
        assert!((area_mm2(&s) - want).abs() < 0.01);
        let (pts, idx) = triangulate(&s);
        let mesh: i128 = idx
            .chunks(3)
            .map(|t| area2(&[pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]]).abs())
            .sum();
        assert!((mesh as f64 / 2e12 - want).abs() < 0.01);
    }

    #[test]
    fn growing_and_shrinking() {
        let ring = vec![rect(p(0.0, 0.0), 10.0, 10.0), hole(rect(p(0.0, 0.0), 4.0, 4.0))];
        let s = union(&ring);
        assert!((area_mm2(&grow(&s, 100_000)) - (10.2f64.powi(2) - 3.8f64.powi(2))).abs() < 0.01);
        assert!((area_mm2(&grow(&s, -100_000)) - (9.8f64.powi(2) - 4.2f64.powi(2))).abs() < 0.01);
    }

    #[test]
    fn stroke_area() {
        // 10 x 0.2 mm track with round ends.
        let s = union(&stroke_line(p(0.0, 0.0), p(10.0, 0.0), 0.2));
        assert!((area_mm2(&s) - (2.0 + PI * 0.01)).abs() < 1e-3);
    }

    #[test]
    fn arc_stroke_area() {
        let full = stroke_arc(p(5.0, 0.0), p(5.0, 0.0), p(0.0, 0.0), true, 0.2);
        assert!((area_mm2(&union(&full)) - 2.0 * PI * 5.0 * 0.2).abs() < 0.01);
        let quarter = stroke_arc(p(5.0, 0.0), p(0.0, 5.0), p(0.0, 0.0), true, 0.2);
        let want = PI / 2.0 * 5.0 * 0.2 + PI * 0.01;
        assert!((area_mm2(&union(&quarter)) - want).abs() < 0.01);
        let rest = stroke_arc(p(5.0, 0.0), p(0.0, 5.0), p(0.0, 0.0), false, 0.2);
        let want = 1.5 * PI * 5.0 * 0.2 + PI * 0.01;
        assert!((area_mm2(&union(&rest)) - want).abs() < 0.02);
    }
}
