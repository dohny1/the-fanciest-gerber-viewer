//! Aperture macros: evaluates the arithmetic and builds the shape.

use fab_geom::{Contour, P, Shapes, circle, combine, contour, hole, p, rect, regular, union};
use gerber_types::{ApertureMacro, MacroBoolean, MacroContent, MacroDecimal, MacroInteger};
use std::collections::HashMap;

struct Env {
    vars: HashMap<u32, f64>,
    unit: f64,
}

/// Recursive-descent evaluator for macro expressions like `$1-2x$3`.
struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    vars: &'a HashMap<u32, f64>,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }
    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.product()?;
        while let Some(c @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.product()?;
            v = if c == b'+' { v + r } else { v - r };
        }
        Ok(v)
    }
    fn product(&mut self) -> Result<f64, String> {
        let mut v = self.atom()?;
        while let Some(c @ (b'x' | b'X' | b'/')) = self.peek() {
            self.i += 1;
            let r = self.atom()?;
            v = if c == b'/' { v / r } else { v * r };
        }
        Ok(v)
    }
    fn atom(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                Ok(-self.atom()?)
            }
            Some(b'+') => {
                self.i += 1;
                self.atom()
            }
            Some(b'(') => {
                self.i += 1;
                let v = self.sum()?;
                if self.peek() != Some(b')') {
                    return Err("missing )".into());
                }
                self.i += 1;
                Ok(v)
            }
            Some(b'$') => {
                self.i += 1;
                let n = self.number()? as u32;
                // The format defines unset variables as zero.
                Ok(self.vars.get(&n).copied().unwrap_or(0.0))
            }
            _ => self.number(),
        }
    }
    fn number(&mut self) -> Result<f64, String> {
        let start = self.i;
        while matches!(self.s.get(self.i), Some(b'0'..=b'9' | b'.')) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| "bad number in macro".to_string())
    }
}

fn eval(expr: &str, vars: &HashMap<u32, f64>) -> Result<f64, String> {
    let mut q = Parser { s: expr.trim().as_bytes(), i: 0, vars };
    let v = q.sum()?;
    if q.peek().is_some() || !v.is_finite() {
        return Err(format!("cannot evaluate macro expression \"{expr}\""));
    }
    Ok(v)
}

impl Env {
    fn num(&self, d: &MacroDecimal) -> Result<f64, String> {
        match d {
            MacroDecimal::Value(v) => Ok(*v),
            MacroDecimal::Variable(n) => Ok(self.vars.get(n).copied().unwrap_or(0.0)),
            MacroDecimal::Expression(e) => eval(e, &self.vars),
        }
    }
    fn len(&self, d: &MacroDecimal) -> Result<f64, String> {
        Ok(self.num(d)? * self.unit)
    }
    fn point(&self, d: &(MacroDecimal, MacroDecimal)) -> Result<P, String> {
        Ok(p(self.len(&d.0)?, self.len(&d.1)?))
    }
    fn exposed(&self, b: &MacroBoolean) -> Result<bool, String> {
        Ok(match b {
            MacroBoolean::Value(v) => *v,
            MacroBoolean::Variable(n) => self.vars.get(n).copied().unwrap_or(0.0) != 0.0,
            MacroBoolean::Expression(e) => eval(e, &self.vars)? != 0.0,
        })
    }
}

fn turned(pts: impl IntoIterator<Item = P>, deg: f64) -> Contour {
    contour(pts.into_iter().map(|q| q.rotated(deg.to_radians())))
}

fn box_points(c: P, w: f64, h: f64) -> [P; 4] {
    let (x, y) = (w / 2.0, h / 2.0);
    [c + p(-x, -y), c + p(x, -y), c + p(x, y), c + p(-x, y)]
}

/// Shape of a macro aperture centred on the origin.
pub fn build(m: &ApertureMacro, args: &[f64], unit: f64) -> Result<Vec<Contour>, String> {
    let mut env = Env {
        vars: args.iter().enumerate().map(|(i, v)| (i as u32 + 1, *v)).collect(),
        unit,
    };
    let mut acc = Shapes::new();
    let mut add = |parts: Vec<Contour>, on: bool| {
        acc = if acc.is_empty() && on { union(&parts) } else { combine(&acc, &parts, !on) };
    };
    for c in &m.content {
        match c {
            MacroContent::Comment(_) => {}
            MacroContent::VariableDefinition(v) => {
                let x = eval(&v.expression, &env.vars)?;
                env.vars.insert(v.number, x);
            }
            MacroContent::Circle(c) => {
                let a = c.angle.as_ref().map_or(Ok(0.0), |a| env.num(a))?;
                let at = env.point(&c.center)?.rotated(a.to_radians());
                add(vec![circle(at, env.len(&c.diameter)?)], env.exposed(&c.exposure)?);
            }
            MacroContent::VectorLine(l) => {
                let (a, b) = (env.point(&l.start)?, env.point(&l.end)?);
                let (d, w) = (b - a, env.len(&l.width)?);
                if d.len() > 0.0 {
                    let n = p(-d.y, d.x);
                    let k = w / 2.0 / d.len();
                    let n = p(n.x * k, n.y * k);
                    let c = turned([a - n, b - n, b + n, a + n], env.num(&l.angle)?);
                    add(vec![c], env.exposed(&l.exposure)?);
                }
            }
            MacroContent::CenterLine(l) => {
                let d = env.point(&l.dimensions)?;
                let c = turned(box_points(env.point(&l.center)?, d.x, d.y), env.num(&l.angle)?);
                add(vec![c], env.exposed(&l.exposure)?);
            }
            MacroContent::Outline(o) => {
                let pts: Result<Vec<P>, String> = o.points.iter().map(|q| env.point(q)).collect();
                add(vec![turned(pts?, env.num(&o.angle)?)], env.exposed(&o.exposure)?);
            }
            MacroContent::Polygon(q) => {
                let n = match &q.vertices {
                    MacroInteger::Value(v) => *v as f64,
                    MacroInteger::Variable(n) => env.vars.get(n).copied().unwrap_or(0.0),
                    MacroInteger::Expression(e) => eval(e, &env.vars)?,
                };
                if !(3.0..=12.0).contains(&n) {
                    return Err(format!("macro polygon with {n} corners"));
                }
                let a = env.num(&q.angle)?.to_radians();
                let at = env.point(&q.center)?.rotated(a);
                let c = regular(at, env.len(&q.diameter)?, n as usize, a);
                add(vec![c], env.exposed(&q.exposure)?);
            }
            MacroContent::Thermal(t) => {
                let (at, a) = (env.point(&t.center)?, env.num(&t.angle)?);
                let (od, id) = (env.len(&t.outer_diameter)?, env.len(&t.inner_diameter)?);
                let gap = env.len(&t.gap)?;
                let c0 = p(0.0, 0.0);
                let mut ring = vec![circle(c0, od)];
                if id > 0.0 {
                    ring.push(hole(circle(c0, id)));
                }
                let cross = [rect(c0, gap, od * 1.1), rect(c0, od * 1.1, gap)];
                let s = combine(&union(&ring), &cross, true);
                add(place(s, at, a), true);
            }
            MacroContent::Moire(o) => {
                let (at, a) = (env.point(&o.center)?, env.num(&o.angle)?);
                let c0 = p(0.0, 0.0);
                let (t, gap) = (env.len(&o.ring_thickness)?, env.len(&o.gap)?);
                let mut parts = Vec::new();
                let mut d = env.len(&o.diameter)?;
                for _ in 0..o.max_rings.min(1000) {
                    if d <= 0.0 {
                        break;
                    }
                    parts.push(circle(c0, d));
                    if d > 2.0 * t {
                        parts.push(hole(circle(c0, d - 2.0 * t)));
                    }
                    d -= 2.0 * (t + gap);
                }
                let (w, l) = (env.len(&o.cross_hair_thickness)?, env.len(&o.cross_hair_length)?);
                if w > 0.0 && l > 0.0 {
                    parts.push(rect(c0, w, l));
                    parts.push(rect(c0, l, w));
                }
                add(place(union(&parts), at, a), true);
            }
        }
    }
    Ok(acc.into_iter().flatten().collect())
}

fn place(s: Shapes, at: P, deg: f64) -> Vec<Contour> {
    s.into_iter()
        .flatten()
        .map(|c| {
            c.into_iter()
                .map(|q| {
                    let q = p(q.x as f64 / fab_geom::NM_PER_MM, q.y as f64 / fab_geom::NM_PER_MM);
                    (q + at).rotated(deg.to_radians()).to_nm()
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        let v = HashMap::from([(1, 2.0), (2, 0.5)]);
        assert_eq!(eval("$1+3x$2", &v), Ok(3.5));
        assert_eq!(eval("-($1-1)/$2", &v), Ok(-2.0));
        assert_eq!(eval("$9", &v), Ok(0.0));
        assert!(eval("1++", &v).is_err());
        assert!(eval("1/0", &v).is_err());
    }
}
