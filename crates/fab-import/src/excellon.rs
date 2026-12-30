//! Excellon drill reader: round holes, G85 slots and routed slots.

use crate::{Artwork, Note, Object, ObjectKind, Tool};
use fab_geom::{BBox, P, arc_points, capsule, circle, p, stroke_arc};
use std::collections::{BTreeMap, HashMap};

/// How to turn digits without a decimal point into millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub inch: bool,
    pub integers: usize,
    pub decimals: usize,
    /// Leading zeros are written, trailing ones left out (`LZ`).
    pub leading: bool,
}

impl Scale {
    pub fn describe(&self) -> String {
        let u = if self.inch { "inch" } else { "mm" };
        format!("{u}, {}.{} digits", self.integers, self.decimals)
    }
}

/// What the header says. Parts it leaves out are guessed by [`candidates`].
struct Header {
    inch: Option<bool>,
    digits: Option<(usize, usize)>,
    leading: bool,
}

fn header(text: &str) -> Header {
    let mut h = Header { inch: None, digits: None, leading: false };
    for l in text.lines().map(str::trim) {
        if let Some(v) = l.strip_prefix(";FILE_FORMAT=") {
            let mut n = v.split(':').map(|s| s.trim().parse().ok());
            h.digits = n.next().flatten().zip(n.next().flatten());
        }
        let u = l.to_uppercase();
        if u.starts_with("INCH") || u.starts_with("METRIC") {
            h.inch = Some(u.starts_with("INCH"));
            for q in u.split(',').skip(1) {
                match q.trim() {
                    "LZ" => h.leading = true,
                    "TZ" => h.leading = false,
                    // e.g. 000.000
                    f if f.contains('.') && f.bytes().all(|b| b == b'0' || b == b'.') => {
                        h.digits = f.split_once('.').map(|(a, b)| (a.len(), b.len()));
                    }
                    _ => {}
                }
            }
        }
        match l {
            "M71" => h.inch = Some(false),
            // Eagle writes M72 for its inch files.
            "M72" => h.inch = Some(true),
            _ => {}
        }
        if l.starts_with('X') || l.starts_with('Y') {
            break;
        }
    }
    h
}

fn uses_decimal_points(text: &str) -> bool {
    text.lines()
        .map(str::trim)
        .filter(|l| l.starts_with('X') || l.starts_with('Y') || l.starts_with("G00X"))
        .take(50)
        .any(|l| l.contains('.'))
}

/// Possible scales, most likely first. More than one means the file does not say.
pub fn candidates(text: &str) -> Vec<Scale> {
    let h = header(text);
    let units: Vec<bool> = h.inch.map_or(vec![true, false], |u| vec![u]);
    let mut v = Vec::new();
    for inch in units {
        let digits = match h.digits {
            Some(d) => vec![d],
            None if inch => vec![(2, 4), (2, 5), (2, 6), (2, 3)],
            None => vec![(3, 3), (3, 2), (4, 2), (3, 4), (4, 4)],
        };
        for (integers, decimals) in digits {
            v.push(Scale { inch, integers, decimals, leading: h.leading });
        }
    }
    if uses_decimal_points(text) {
        // Digit counts are irrelevant then, only the unit can be open.
        v.dedup_by_key(|s| s.inch);
    }
    v
}

impl Scale {
    fn mm(&self, s: &str) -> Option<f64> {
        let unit = if self.inch { 25.4 } else { 1.0 };
        if s.contains('.') {
            return s.parse::<f64>().ok().map(|v| v * unit);
        }
        let (sign, d) = match s.strip_prefix('-') {
            Some(d) => (-1.0, d),
            None => (1.0, s.trim_start_matches('+')),
        };
        let v: f64 = d.parse().ok()?;
        let decimals = if self.leading {
            // Trailing zeros were dropped: the integer digits always come first.
            d.len() as i32 - self.integers as i32
        } else {
            self.decimals as i32
        };
        Some(sign * v / 10f64.powi(decimals) * unit)
    }
}

/// Splits `X1Y2G85X3` into letter and value pairs.
fn words(l: &str) -> Vec<(char, &str)> {
    let b = l.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        let start = i + 1;
        i = start;
        while i < b.len() && matches!(b[i], b'0'..=b'9' | b'.' | b'-' | b'+') {
            i += 1;
        }
        if c.is_ascii_alphabetic() {
            v.push((c, &l[start..i]));
        }
    }
    v
}

struct Reader {
    scale: Scale,
    art: Artwork,
    index: HashMap<i32, u32>,
    tool: Option<u32>,
    pos: P,
    /// Tool is down and milling.
    cutting: bool,
    routing: bool,
    centre: BBox,
    problems: BTreeMap<String, usize>,
}

pub fn read(text: &str, scale: Scale) -> Artwork {
    let mut r = Reader {
        scale,
        art: Artwork::default(),
        index: HashMap::new(),
        tool: None,
        pos: P::default(),
        cutting: false,
        routing: false,
        centre: BBox::EMPTY,
        problems: BTreeMap::new(),
    };
    let mut in_header = text.lines().take(12).any(|l| l.trim() == "M48");
    let mut ended = false;
    for l in text.lines().map(str::trim) {
        if l.is_empty() {
            continue;
        }
        if let Some(c) = l.strip_prefix(';') {
            if let Some(g) = c.trim().strip_prefix("DRILL file ") {
                r.art.generator = Some(g.split(" date").next().unwrap_or(g).to_string());
            }
            continue;
        }
        if ended {
            break;
        }
        match l {
            "%" | "M95" => in_header = false,
            "M30" | "M00" => ended = true,
            _ if l.starts_with('T') => r.tool_line(l),
            _ if in_header => {}
            _ => r.body(l),
        }
    }
    if !ended {
        r.problem("The file has no end marker, so it may be cut off".into());
    }
    r.art.centre_bbox = (!r.centre.is_empty()).then_some(r.centre);
    for (t, n) in r.problems {
        let times = if n > 1 { format!(" ({n} times)") } else { String::new() };
        r.art.notes.push(Note::warn(t + &times));
    }
    r.art
}

impl Reader {
    fn problem(&mut self, s: String) {
        *self.problems.entry(s).or_default() += 1;
    }

    /// `T1C0.3` defines a tool, `T1` selects it, `T0` puts it away.
    fn tool_line(&mut self, l: &str) {
        let w = words(l);
        let Ok(mut code) = w[0].1.parse::<i32>() else {
            return self.problem(format!("Tool line not understood: {l}"));
        };
        if let Some((_, c)) = w.iter().find(|(c, _)| *c == 'C') {
            // Tool sizes always carry their decimal point.
            let unit = if self.scale.inch { 25.4 } else { 1.0 };
            match c.parse::<f64>() {
                Ok(d) if d > 0.0 => {
                    let d = d * unit;
                    self.index.insert(code, self.art.tools.len() as u32);
                    self.art.tools.push(Tool {
                        code,
                        name: format!("drill {d:.3}"),
                        diameter: Some(d),
                        flashes: 0,
                        strokes: 0,
                    });
                }
                _ => self.problem(format!("Tool T{code} has no valid size")),
            }
        } else {
            // `T0101` selects tool 1 with offset 1.
            if !self.index.contains_key(&code) && w[0].1.len() == 4 {
                code /= 100;
            }
            self.tool = self.index.get(&code).copied();
            self.cutting = false;
            if code != 0 && self.tool.is_none() {
                self.problem(format!("Tool T{code} is used but not defined"));
            }
        }
    }

    fn body(&mut self, l: &str) {
        let w = words(l);
        // These carry coordinates that are no holes.
        let is = |c: char, codes: &[&str]| w.iter().any(|(k, v)| *k == c && codes.contains(v));
        let travel = || w.iter().filter(|(c, _)| matches!(c, 'X' | 'Y')).any(|(_, v)| v.bytes().any(|b| matches!(b, b'1'..=b'9')));
        if is('G', &["92", "93"]) {
            if travel() {
                self.problem("The file moves its zero point (G93), which is not applied, so holes may be out of place".into());
            }
            return;
        }
        if is('M', &["02", "2"]) && travel() {
            return self.problem("The file repeats a pattern of holes (M02), which is not supported, so holes are missing".into());
        }
        let mut target = self.pos;
        let mut slot_from = None;
        let (mut moved, mut arc) = (false, None);
        let (mut offset, mut radius) = (None::<P>, None);
        let mut repeat = None;
        for (c, v) in &w {
            match (c, *v) {
                ('X' | 'Y' | 'I' | 'J' | 'A', v) => {
                    let Some(mm) = self.scale.mm(v) else {
                        return self.problem(format!("Not understood and skipped: {l}"));
                    };
                    match c {
                        'X' => target.x = mm,
                        'Y' => target.y = mm,
                        'I' => offset.get_or_insert(p(0.0, 0.0)).x = mm,
                        'J' => offset.get_or_insert(p(0.0, 0.0)).y = mm,
                        _ => radius = Some(mm),
                    }
                    moved |= matches!(c, 'X' | 'Y');
                }
                ('G', "85") => slot_from = Some(target),
                ('G', "00" | "0") => (self.routing, self.cutting) = (true, false),
                ('G', "01" | "1") => {}
                ('G', "02" | "2") => arc = Some(false),
                ('G', "03" | "3") => arc = Some(true),
                ('G', "05" | "5" | "81") => (self.routing, self.cutting) = (false, false),
                // Absolute mode, cutter compensation off, dwell.
                ('G', "90" | "40" | "04") => {}
                ('M', "15") => self.cutting = true,
                ('M', "16" | "17") => self.cutting = false,
                ('M', _) | ('F' | 'S', _) => {}
                ('R', n) => {
                    repeat = n.parse::<u32>().ok();
                    target = p(0.0, 0.0);
                }
                _ => self.problem(format!("Command {c}{v} is not supported and was skipped")),
            }
        }
        if !moved {
            return;
        }
        if let Some(n) = repeat {
            // `R5X1` drills five more holes, each one step further.
            for _ in 0..n.min(100_000) {
                self.pos = self.pos + target;
                self.hole(self.pos);
            }
            return;
        }
        if !target.in_range() {
            return self.problem("Holes further than a metre from the origin are skipped".into());
        }
        let from = std::mem::replace(&mut self.pos, target);
        if let Some(a) = slot_from {
            self.slot(a, target, None);
        } else if !self.routing {
            self.hole(target);
        } else if self.cutting {
            let centre = arc.and_then(|ccw| match (offset, radius) {
                (Some(o), _) => Some((from + o, ccw)),
                (None, Some(r)) => centre_from_radius(from, target, r, ccw).map(|c| (c, ccw)),
                _ => None,
            });
            if arc.is_some() && centre.is_none() {
                self.problem("A routed arc has no centre and is drawn straight".into());
            }
            self.slot(from, target, centre);
        }
    }

    fn diameter(&mut self) -> Option<(u32, f64)> {
        let t = self
            .tool
            .and_then(|t| self.art.tools[t as usize].diameter.map(|d| (t, d)));
        if t.is_none() {
            self.problem("A hole without a tool was skipped".into());
        }
        t
    }

    fn push(&mut self, kind: ObjectKind, tool: u32, contours: Vec<fab_geom::Contour>) {
        self.art.objects.push(Object {
            kind,
            dark: true,
            bbox: BBox::of(&contours),
            contours,
            tool: Some(tool),
            net: None,
            pin: None,
        });
    }

    fn hole(&mut self, at: P) {
        let Some((t, d)) = self.diameter() else { return };
        self.centre.add(at.to_nm());
        self.art.tools[t as usize].flashes += 1;
        self.push(ObjectKind::Hole, t, vec![circle(at, d)]);
    }

    fn slot(&mut self, a: P, b: P, arc: Option<(P, bool)>) {
        let Some((t, d)) = self.diameter() else { return };
        self.art.tools[t as usize].strokes += 1;
        let (pts, c) = match arc {
            Some((c, ccw)) => (arc_points(a, b, c, ccw), stroke_arc(a, b, c, ccw, d)),
            None => (vec![a, b], vec![capsule(a, b, d)]),
        };
        pts.iter().for_each(|q| self.centre.add(q.to_nm()));
        self.push(ObjectKind::Slot, t, c);
    }
}

/// Centre of the shorter arc with radius `r`.
fn centre_from_radius(a: P, b: P, r: f64, ccw: bool) -> Option<P> {
    let d = b - a;
    let half = d.len() / 2.0;
    if half < 1e-9 || r < half - 1e-6 {
        return None;
    }
    let h = (r * r - half * half).max(0.0).sqrt() / d.len();
    let mid = a + p(d.x / 2.0, d.y / 2.0);
    let n = if ccw { p(-d.y, d.x) } else { p(d.y, -d.x) };
    Some(mid + p(n.x * h, n.y * h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(text: &str) -> Artwork {
        read(text, candidates(text)[0])
    }

    fn ends(a: &Artwork) -> Vec<[f64; 4]> {
        a.objects
            .iter()
            .map(|o| {
                let (l, h) = (o.bbox.min_mm(), o.bbox.max_mm());
                [l.x, l.y, h.x, h.y].map(|v| (v * 1000.0).round() / 1000.0)
            })
            .collect()
    }

    #[test]
    fn kicad_metric() {
        let a = first("M48\nFMAT,2\nMETRIC\nT1C1.000\n%\nG90\nG05\nT1\nX-1.0Y2.5\nX3.0Y2.5G85X5.0Y2.5\nT0\nM30\n");
        assert_eq!(ends(&a), [[-1.5, 2.0, -0.5, 3.0], [2.5, 2.0, 5.5, 3.0]]);
        assert!(a.notes.is_empty(), "{:?}", a.notes);
    }

    #[test]
    fn altium_leading_zeros_and_modal_axes() {
        let t = "M48\n;FILE_FORMAT=2:5\nINCH,LZ\nT1F00S00C0.01000\n%\nT01\nX01Y015\nY02\nM30\n";
        let a = first(t);
        assert_eq!(ends(&a)[0], [25.273, 37.973, 25.527, 38.227]);
        assert_eq!(ends(&a)[1], [25.273, 50.673, 25.527, 50.927]);
    }

    #[test]
    fn routed_slot() {
        let t = "M48\nMETRIC\nT1C1.0\n%\nG05\nT01\nG00X1.0Y1.0\nM15\nG01X4.0\nM16\nM30\n";
        let a = first(t);
        assert_eq!(ends(&a), [[0.5, 0.5, 4.5, 1.5]]);
        assert_eq!(a.objects[0].kind, ObjectKind::Slot);
    }

    #[test]
    fn coordinates_that_are_not_holes() {
        let t = "M48\nMETRIC\nT1C1.0\n%\nG90\nT1\nG93X0Y0\nX5.0Y5.0\nM30\n";
        let a = first(t);
        assert_eq!((a.objects.len(), a.notes.len()), (1, 0));
        let a = first(&t.replace("G93X0Y0", "G93X1.0Y0"));
        assert_eq!((a.objects.len(), a.notes.len()), (1, 1));
        let a = first(&t.replace("M30", "M01\nM02X10.0Y0\nM08\nM30"));
        assert_eq!((a.objects.len(), a.notes.len()), (1, 1));
    }

    #[test]
    fn unknown_digits_offer_choices() {
        assert!(candidates("M48\nINCH,TZ\nT01C.008\n%\nX5057000Y1525750\n").len() > 1);
        assert_eq!(candidates("M48\nMETRIC\nT1C1.0\n%\nX1.0Y1.0\n").len(), 1);
    }
}
