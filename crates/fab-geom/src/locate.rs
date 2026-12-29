use crate::{BBox, Pt, Shapes};

/// Answers "which shape is at this point" quickly for non-overlapping shapes.
pub struct Locator {
    y0: i64,
    step: i64,
    /// Edges crossing each horizontal strip, with the shape they belong to.
    strips: Vec<Vec<(Pt, Pt, u32)>>,
}

impl Locator {
    pub fn new(shapes: &Shapes) -> Self {
        let mut b = BBox::EMPTY;
        shapes.iter().flatten().flatten().for_each(|q| b.add(*q));
        if b.is_empty() {
            return Locator { y0: 0, step: 1, strips: Vec::new() };
        }
        let n = 2048i64;
        let step = (b.max[1] as i64 - b.min[1] as i64) / n + 1;
        let y0 = b.min[1] as i64;
        let mut strips = vec![Vec::new(); n as usize];
        for (id, s) in shapes.iter().enumerate() {
            for c in s {
                for i in 0..c.len() {
                    let (u, v) = (c[i], c[(i + 1) % c.len()]);
                    if u.y == v.y {
                        continue;
                    }
                    let lo = (u.y.min(v.y) as i64 - y0) / step;
                    let hi = (u.y.max(v.y) as i64 - y0) / step;
                    for k in lo..=hi {
                        strips[k as usize].push((u, v, id as u32));
                    }
                }
            }
        }
        Locator { y0, step, strips }
    }

    pub fn find(&self, q: Pt) -> Option<u32> {
        let k = q.y as i64 - self.y0;
        if k < 0 {
            return None;
        }
        let strip = self.strips.get((k / self.step) as usize)?;
        // Shapes do not overlap, so the nearest edge to the left decides.
        let mut best: Option<(f64, u32, bool)> = None;
        for &(a, b, id) in strip {
            let up = a.y <= q.y && b.y > q.y;
            let down = a.y > q.y && b.y <= q.y;
            if !(up || down) {
                continue;
            }
            let t = (q.y as f64 - a.y as f64) / (b.y as f64 - a.y as f64);
            let x = a.x as f64 + t * (b.x as f64 - a.x as f64);
            if x <= q.x as f64 && best.is_none_or(|w| x > w.0) {
                best = Some((x, id, down));
            }
        }
        // Solids run counter-clockwise, so an edge going down has the solid on its right.
        best.filter(|w| w.2).map(|w| w.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    #[test]
    fn finds_shapes_and_holes() {
        let s = union(&[
            rect(p(0.0, 0.0), 10.0, 10.0),
            hole(rect(p(0.0, 0.0), 6.0, 6.0)),
            circle(p(0.0, 0.0), 2.0),
            rect(p(20.0, 0.0), 4.0, 4.0),
        ]);
        let l = Locator::new(&s);
        for x in -120..240 {
            for y in [-4.5, -2.0, 0.05, 3.7] {
                let q = p(x as f64 / 10.0 + 0.03, y).to_nm();
                let want = s.iter().position(|c| contains(c, q)).map(|i| i as u32);
                assert_eq!(l.find(q), want, "{q:?}");
            }
        }
    }
}
