//! Finds how the second package has to be moved, turned or mirrored to lie on the first, and
//! how many copies of the board it contains.

use fab_geom::{Contour, NM_PER_MM, P, Pt, Shapes, p};
use std::collections::HashMap;

/// Maps the second package onto the first: mirror, then quarter turns, then shift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform {
    pub mirror: bool,
    /// Quarter turns, counter-clockwise.
    pub turns: u8,
    /// Nanometres.
    pub shift: [i32; 2],
}

impl Transform {
    pub const IDENTITY: Transform = Transform { mirror: false, turns: 0, shift: [0, 0] };

    fn turn(&self, q: Pt) -> (i64, i64) {
        let (mut x, y) = (q.x as i64, q.y as i64);
        if self.mirror {
            x = -x;
        }
        match self.turns {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        }
    }

    pub fn apply(&self, q: Pt) -> Pt {
        let (x, y) = self.turn(q);
        let c = |v: i64| v.clamp(-fab_geom::MAX_NM as i64, fab_geom::MAX_NM as i64) as i32;
        Pt::new(c(x + self.shift[0] as i64), c(y + self.shift[1] as i64))
    }

    /// The point that [`Transform::apply`] moves to `q`.
    pub fn undo(&self, q: Pt) -> Pt {
        let back = Transform { mirror: false, turns: (4 - self.turns % 4) % 4, shift: [0, 0] };
        let q = back.apply(Pt::new(q.x.saturating_sub(self.shift[0]), q.y.saturating_sub(self.shift[1])));
        if self.mirror { Pt::new(-q.x, q.y) } else { q }
    }

    pub fn contour(&self, c: &Contour) -> Contour {
        let mut v: Contour = c.iter().map(|q| self.apply(*q)).collect();
        if self.mirror {
            v.reverse(); // Keep solids solid.
        }
        v
    }

    pub fn shapes(&self, s: &Shapes) -> Shapes {
        if *self == Transform::IDENTITY {
            return s.clone();
        }
        s.iter().map(|s| s.iter().map(|c| self.contour(c)).collect()).collect()
    }

    pub fn describe(&self) -> String {
        let mut v = Vec::new();
        if self.mirror {
            v.push("mirrored".to_string());
        }
        if self.turns != 0 {
            v.push(format!("turned {}°", self.turns as u32 * 90));
        }
        if self.shift != [0, 0] {
            let [x, y] = self.shift.map(|v| v as f64 / NM_PER_MM);
            v.push(format!("shifted by {x:.3}, {y:.3} mm"));
        }
        if v.is_empty() { "same position".into() } else { v.join(", ") }
    }
}

/// Points this close count as the same hole while aligning.
const NEAR: i64 = 60_000;

struct Grid {
    cells: HashMap<(i64, i64), Vec<Pt>>,
}

impl Grid {
    fn new(v: &[Pt]) -> Self {
        let mut cells: HashMap<_, Vec<Pt>> = HashMap::new();
        for q in v {
            let k = ((q.x as i64).div_euclid(NEAR), (q.y as i64).div_euclid(NEAR));
            cells.entry(k).or_default().push(*q);
        }
        Grid { cells }
    }
    fn nearest(&self, q: Pt) -> Option<Pt> {
        let (cx, cy) = ((q.x as i64).div_euclid(NEAR), (q.y as i64).div_euclid(NEAR));
        let mut best: Option<(i64, Pt)> = None;
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                for w in self.cells.get(&(x, y)).into_iter().flatten() {
                    let (dx, dy) = (w.x as i64 - q.x as i64, w.y as i64 - q.y as i64);
                    let d = dx * dx + dy * dy;
                    if d <= NEAR * NEAR && best.is_none_or(|b| d < b.0) {
                        best = Some((d, *w));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }
}

fn distinct(v: &[Pt]) -> Vec<Pt> {
    let mut v = v.to_vec();
    v.sort_by_key(|q| (q.x, q.y));
    v.dedup();
    v
}

/// Every placement of the board in the second package with the share of holes that match.
/// `old` and `new` are hole or pad centres. Empty when there is nothing convincing.
pub fn find(old: &[Pt], new: &[Pt]) -> Vec<(Transform, f64)> {
    let (old, new) = (distinct(old), distinct(new));
    if old.len() < 3 || new.len() < 3 {
        return Vec::new();
    }
    let grid = Grid::new(&old);
    // Count how many of the board's holes have a partner after moving the new ones.
    let score = |t: &Transform| {
        let hits: std::collections::HashSet<(i32, i32)> = new
            .iter()
            .filter_map(|q| grid.nearest(t.apply(*q)))
            .map(|q| (q.x, q.y))
            .collect();
        hits.len() as f64 / old.len() as f64
    };
    let sample: Vec<Pt> = old.iter().step_by(old.len().div_ceil(50)).copied().collect();
    let mut found: Vec<(Transform, f64)> = Vec::new();
    for mirror in [false, true] {
        for turns in 0..4 {
            let base = Transform { mirror, turns, shift: [0, 0] };
            let mut votes: HashMap<(i64, i64), u32> = HashMap::new();
            for q in &new {
                let (x, y) = base.turn(*q);
                for o in &sample {
                    let k = |v: i64| v.div_euclid(NEAR);
                    *votes.entry((k(o.x as i64 - x), k(o.y as i64 - y))).or_default() += 1;
                }
            }
            let mut top: Vec<_> = votes.into_iter().filter(|v| v.1 as usize * 4 >= sample.len()).collect();
            top.sort_by_key(|v| (std::cmp::Reverse(v.1), v.0));
            for ((kx, ky), _) in top.into_iter().take(200) {
                let mut t = base;
                t.shift = [kx, ky].map(|k| (k * NEAR + NEAR / 2) as i32);
                t = refine(&grid, &new, t);
                let s = score(&t);
                if s >= 0.5 && !found.iter().any(|f| same(&f.0, &t)) {
                    found.push((t, s));
                }
            }
        }
    }
    // Symmetric boards fit in several ways: the plainest placement wins a near tie.
    let best = found.iter().map(|f| f.1).fold(0.0, f64::max);
    found.retain(|f| f.1 >= best - 0.05);
    let Some(kind) = found.iter().map(|f| (f.0.mirror, f.0.turns)).min() else {
        return Vec::new();
    };
    found.retain(|f| (f.0.mirror, f.0.turns) == kind);
    found.sort_by_key(|f| (f.0.shift[1], f.0.shift[0]));
    found.reverse();
    found
}

fn same(a: &Transform, b: &Transform) -> bool {
    (a.mirror, a.turns) == (b.mirror, b.turns)
        && (0..2).all(|i| (a.shift[i] as i64 - b.shift[i] as i64).abs() < 5 * NEAR)
}

/// Removes the leftover offset. The median ignores the holes that really moved.
fn refine(grid: &Grid, new: &[Pt], mut t: Transform) -> Transform {
    for _ in 0..3 {
        let mut d: [Vec<i32>; 2] = [Vec::new(), Vec::new()];
        for q in new {
            let q = t.apply(*q);
            if let Some(o) = grid.nearest(q) {
                d[0].push(o.x - q.x);
                d[1].push(o.y - q.y);
            }
        }
        for (i, v) in d.iter_mut().enumerate() {
            if !v.is_empty() {
                v.sort_unstable();
                t.shift[i] += v[v.len() / 2];
            }
        }
    }
    // Unit conversion leaves sub-micron residue, which is not a real shift.
    for i in 0..2 {
        if t.shift[i].abs() < 1000 {
            t.shift[i] = 0;
        }
    }
    t
}

pub fn centre(b: &fab_geom::BBox) -> Pt {
    let (l, h) = (b.min_mm(), b.max_mm());
    P::to_nm(p((l.x + h.x) / 2.0, (l.y + h.y) / 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_reverses_apply() {
        for mirror in [false, true] {
            for turns in 0..4 {
                let t = Transform { mirror, turns, shift: [123, -4567] };
                assert_eq!(t.undo(t.apply(Pt::new(1000, 20))), Pt::new(1000, 20));
            }
        }
    }


    fn holes() -> Vec<Pt> {
        // Deterministic but irregular.
        (0..80u64)
            .map(|i| p((i * 7919 % 997) as f64 / 10.0, (i * 104729 % 613) as f64 / 10.0).to_nm())
            .collect()
    }

    fn invert(t: Transform, v: &[Pt]) -> Vec<Pt> {
        // Undo shift, then turns, then mirror.
        v.iter()
            .map(|q| {
                let q = Pt::new(q.x - t.shift[0], q.y - t.shift[1]);
                let back = Transform { mirror: false, turns: (4 - t.turns) % 4, shift: [0, 0] };
                let q = back.apply(q);
                if t.mirror { Pt::new(-q.x, q.y) } else { q }
            })
            .collect()
    }

    #[test]
    fn recovers_every_orientation() {
        let old = holes();
        for mirror in [false, true] {
            for turns in 0..4 {
                let t = Transform { mirror, turns, shift: [12_345_678, -9_876_543] };
                let mut new = invert(t, &old);
                new.truncate(75); // A few holes are missing.
                let f = find(&old, &new);
                assert_eq!(f.len(), 1);
                assert_eq!(f[0].0, t);
            }
        }
    }

    #[test]
    fn finds_panel_copies() {
        let old = holes();
        let mut new = old.clone();
        for (dx, dy) in [(110.0, 0.0), (0.0, 70.0), (110.0, 70.0)] {
            let d = p(dx, dy).to_nm();
            new.extend(old.iter().map(|q| Pt::new(q.x + d.x, q.y + d.y)));
        }
        assert_eq!(find(&old, &new).len(), 4);
    }
}
