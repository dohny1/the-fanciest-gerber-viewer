//! Reads parts lists and pick-and-place files. There is no standard for either, so columns are
//! recognised by their headings and, for files without any, by what the rows look like.

use crate::{Note, Side};
use calamine::{Data, Reader};
use fab_geom::{BBox, NM_PER_MM, Pt};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Bom,
    Placement,
}

/// What a table says about one part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    /// Reference designator such as R12.
    pub name: String,
    pub value: String,
    pub footprint: String,
    /// Order and manufacturer numbers with the heading of their column.
    pub numbers: Vec<(String, String)>,
    /// False when the table says not to fit it.
    pub fitted: bool,
    pub side: Option<Side>,
    pub at: Option<Pt>,
    /// Degrees counter-clockwise.
    pub rotation: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub name: String,
    pub path: String,
    pub kind: TableKind,
    pub parts: Vec<Part>,
    pub notes: Vec<Note>,
    /// Positions as written, kept until the unit is known.
    raw: Vec<Option<(f64, f64)>>,
    unit: Option<Unit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Mm,
    Mil,
    Inch,
}

impl Unit {
    fn mm(self) -> f64 {
        match self {
            Unit::Mm => 1.0,
            Unit::Mil => 0.0254,
            Unit::Inch => 25.4,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Unit::Mm => "millimetres",
            Unit::Mil => "mils",
            Unit::Inch => "inches",
        }
    }
    fn parse(s: &str) -> Option<Unit> {
        match s.trim().trim_matches(|c: char| !c.is_alphabetic()).to_lowercase().as_str() {
            "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Some(Unit::Mm),
            "mil" | "mils" | "thou" => Some(Unit::Mil),
            "in" | "inch" | "inches" => Some(Unit::Inch),
            _ => None,
        }
    }
}

const MAX_BYTES: usize = 32 << 20;
const MAX_PARTS: usize = 200_000;

/// Reads a file as a table of parts, or returns None when it is not one.
pub fn read(path: &str, data: &[u8]) -> Option<Table> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map_or(String::new(), |s| s.1.to_lowercase());
    if data.len() > MAX_BYTES {
        return None;
    }
    let mut t = match ext.as_str() {
        "xls" | "xlsx" | "xlsm" | "ods" => sheets(data)?
            .iter()
            .filter_map(|r| from_rows(r, None))
            .max_by_key(|t| t.parts.len())?,
        "csv" | "tsv" | "txt" | "mnt" | "mnb" | "pos" | "xy" | "rpt" | "bom" | "asc" => {
            let text = decode(data);
            [',', ';', '\t', '|', ' ']
                .iter()
                .filter_map(|d| {
                    let rows = split(&text, *d);
                    let (at, columns) = header(&rows)?;
                    // Fixed columns come last: a sentence can look like a heading too.
                    (*d != ' ' || columns.len() >= 4).then_some((columns.len(), at, rows))
                })
                .reduce(|a, b| if b.0 > a.0 { b } else { a })
                .and_then(|(_, _, rows)| from_rows(&rows, stated_unit(&text)))
                .or_else(|| bare(&text, &ext))?
        }
        _ => return None,
    };
    t.name = name.to_string();
    t.path = path.to_string();
    // A file per side often says which one only in its name.
    if t.kind == TableKind::Placement && t.parts.iter().all(|p| p.side.is_none()) {
        let side = match ext.as_str() {
            "mnt" => Some(Side::Top),
            "mnb" => Some(Side::Bottom),
            _ => words(name).iter().find_map(|w| side_word(w)),
        };
        t.parts.iter_mut().for_each(|p| p.side = side);
    }
    Some(t)
}

fn decode(data: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        let v: Vec<u16> = data[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
        String::from_utf16_lossy(&v)
    };
    match data {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => match std::str::from_utf8(data) {
            Ok(s) => s.to_string(),
            // Old Windows programs: right for µ, Ω is not in there anyway.
            Err(_) => data.iter().map(|b| *b as char).collect(),
        },
    }
}

/// Every sheet of a workbook as rows of text.
fn sheets(data: &[u8]) -> Option<Vec<Vec<Vec<String>>>> {
    if data.starts_with(b"PK") {
        // Small archives can unpack to enormous sheets.
        let mut z = zip::ZipArchive::new(Cursor::new(data)).ok()?;
        let mut total = 0u64;
        for i in 0..z.len() {
            total = total.saturating_add(z.by_index(i).ok()?.size());
        }
        if total > 8 * MAX_BYTES as u64 {
            return None;
        }
    }
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(data)).ok()?;
    let cell = |c: &Data| match c {
        // Whole numbers are stored as fractions, but "10.0" is not what the sheet shows.
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
        c => c.to_string(),
    };
    Some(
        book.worksheets()
            .into_iter()
            .map(|(_, r)| r.rows().take(MAX_PARTS).map(|r| r.iter().map(cell).collect()).collect())
            .collect(),
    )
}

/// Splits text into cells; a space stands for columns padded with blanks.
fn split(text: &str, by: char) -> Vec<Vec<String>> {
    if by == ' ' {
        return text
            .lines()
            .map(|l| l.trim_start_matches('#').split_whitespace().map(unquote).collect())
            .collect();
    }
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        let Some(row) = rows.last_mut() else { break };
        let Some(cell) = row.last_mut() else { break };
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            '"' if quoted => quoted = false,
            // Inside a value it may mean inches.
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            '\r' if !quoted => {}
            '\n' if !quoted => rows.push(vec![String::new()]),
            c if c == by && !quoted => row.push(String::new()),
            c => cell.push(c),
        }
    }
    for c in rows.iter_mut().flatten() {
        *c = c.trim().to_string();
    }
    rows
}

fn unquote(s: &str) -> String {
    s.trim_matches('"').to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Column {
    Name,
    Value,
    Footprint,
    Number,
    Quantity,
    X,
    Y,
    Rotation,
    Side,
    /// "Yes" means leave it out.
    Omit,
    /// "Yes" means fit it.
    Fit,
}

/// Meaning of a heading, and how good a match it is (lower is better).
fn column(heading: &str) -> Option<(Column, u32)> {
    let base = heading.split(['(', '[']).next().unwrap_or(heading);
    let mut s: String = base.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    use Column::*;
    for unit in ["mm", "mils", "mil", "inch"] {
        if let Some(r) = s.strip_suffix(unit).filter(|r| r.ends_with(['x', 'y'])) {
            s = r.to_string();
        }
    }
    let one = |c, rank| Some((c, rank));
    match s.as_str() {
        "designator" | "designators" | "ref" | "refs" | "refdes" | "reference" | "references"
        | "referencedesignator" | "referencedesignators" | "refdesignator" | "location" => one(Name, 0),
        "parts" | "component" | "components" | "name" => one(Name, 1),
        "part" => one(Name, 2),
        "value" | "val" | "partvalue" => one(Value, 0),
        "comment" => one(Value, 1),
        "description" | "device" | "parttype" => one(Value, 2),
        "footprint" | "pcbfootprint" => one(Footprint, 0),
        "package" | "pattern" | "case" | "packagereference" | "footprintname" => one(Footprint, 1),
        "quantity" | "qty" | "amount" | "count" | "qnty" | "qtyperboard" | "ks" => one(Quantity, 0),
        "midx" | "centerx" | "centrex" | "centroidx" => one(X, 0),
        "midy" | "centery" | "centrey" | "centroidy" => one(Y, 0),
        "x" | "posx" | "positionx" | "locationx" | "xpos" | "xcoord" | "symx" => one(X, 1),
        "y" | "posy" | "positiony" | "locationy" | "ypos" | "ycoord" | "symy" => one(Y, 1),
        "refx" => one(X, 2),
        "refy" => one(Y, 2),
        "rotation" | "rot" | "angle" | "orientation" | "rotationccwdeg" | "rotationdeg" => one(Rotation, 0),
        "side" | "layer" | "tb" | "boardside" | "mountside" | "topbottom" => one(Side, 0),
        "dnp" | "dnf" | "dni" | "donotpopulate" | "donotfit" | "donotplace" => one(Omit, 0),
        "fitted" | "fit" | "populate" | "mount" | "assembly" => one(Fit, 0),
        "mpn" | "mfrpart" | "mfgpart" | "orderno" | "ordernumber" | "sku" => one(Number, 0),
        _ => {
            let maker = ["lcsc", "jlcpcb", "digikey", "mouser", "farnell", "tme", "supplier", "vendor"];
            let number = s.contains("partn") || s.ends_with("pn") || s.contains("partno");
            (number || maker.iter().any(|m| s.starts_with(m))).then_some((Number, 0))
        }
    }
}

/// The heading row and the columns found in it.
fn header(rows: &[Vec<String>]) -> Option<(usize, Vec<(usize, Column, u32)>)> {
    let find = |r: &Vec<String>| -> Vec<(usize, Column, u32)> {
        r.iter()
            .enumerate()
            .filter_map(|(i, h)| column(h).map(|(c, rank)| (i, c, rank)))
            .collect()
    };
    let has = |v: &[(usize, Column, u32)], c| v.iter().any(|x| x.1 == c);
    let useful = |v: &Vec<(usize, Column, u32)>| {
        let bom = [Column::Value, Column::Footprint, Column::Number, Column::Quantity];
        has(v, Column::Name)
            && (has(v, Column::X) && has(v, Column::Y) || bom.iter().any(|c| has(v, *c)))
    };
    rows.iter()
        .take(60)
        .enumerate()
        .map(|(i, r)| (i, find(r)))
        .filter(|(_, v)| useful(v))
        // The first of equally good rows.
        .reduce(|a, b| if b.1.len() > a.1.len() { b } else { a })
}

fn stated_unit(text: &str) -> Option<Unit> {
    text.lines().take(60).find_map(|l| {
        let l = l.to_lowercase();
        let at = l.find("unit")?;
        l[at..].split(|c: char| !c.is_alphabetic()).skip(1).find_map(Unit::parse)
    })
}

/// A number with an optional unit; both decimal points and commas occur.
fn number(s: &str) -> Option<(f64, Option<Unit>)> {
    let s = s.trim();
    let end = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+')))
        .unwrap_or(s.len());
    let (n, rest) = s.split_at(end);
    let rest = rest.trim();
    let unit = Unit::parse(rest);
    if unit.is_none() && !rest.is_empty() && rest != "°" && rest != "\"" {
        return None;
    }
    let n = if n.contains('.') { n.replace(',', "") } else { n.replace(',', ".") };
    let v: f64 = n.parse().ok()?;
    v.is_finite().then_some((v, unit.or((rest == "\"").then_some(Unit::Inch))))
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_string).collect()
}

fn side_word(s: &str) -> Option<Side> {
    match s.trim().to_lowercase().as_str() {
        "top" | "t" | "front" | "f" | "f.cu" | "toplayer" | "top layer" | "componentside" => Some(Side::Top),
        "bottom" | "bot" | "b" | "back" | "b.cu" | "bottomlayer" | "bottom layer" => Some(Side::Bottom),
        _ => None,
    }
}

fn yes(s: &str) -> bool {
    !matches!(s.trim().to_lowercase().as_str(), "" | "0" | "no" | "n" | "false" | "-")
}

fn omitted(s: &str) -> bool {
    let w = words(s);
    w.iter().any(|w| matches!(w.as_str(), "dnp" | "dnf" | "dni" | "nofit"))
        || matches!(w.join(" ").as_str(), "do not fit" | "do not populate" | "not fitted" | "not placed")
}

/// "C1, C4-C6" as single names.
pub fn designators(cell: &str) -> Vec<String> {
    let mut s = cell.replace(['–', '—'], "-");
    while s.contains(" -") || s.contains("- ") {
        s = s.replace(" -", "-").replace("- ", "-");
    }
    let parts = |s: &str| -> Option<(String, u32, usize)> {
        let at = s.find(|c: char| c.is_ascii_digit())?;
        let (a, b) = s.split_at(at);
        Some((a.to_string(), b.parse().ok()?, b.len()))
    };
    let mut v = Vec::new();
    for w in s.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')).filter(|w| !w.is_empty()) {
        let range = w.split_once('-').and_then(|(a, b)| Some((parts(a)?, parts(b)?)));
        match range {
            Some(((p, from, width), (q, to, _)))
                if p == q && !p.is_empty() && from < to && to - from < 2000 =>
            {
                v.extend((from..=to).map(|i| format!("{p}{i:0width$}")));
            }
            _ => v.push(w.to_string()),
        }
    }
    v
}

fn from_rows(rows: &[Vec<String>], stated: Option<Unit>) -> Option<Table> {
    let (top, columns) = header(rows)?;
    let best = |c: Column| {
        columns.iter().filter(|x| x.1 == c).min_by_key(|x| (x.2, x.0)).map(|x| x.0)
    };
    let name = best(Column::Name)?;
    let (x, y) = (best(Column::X), best(Column::Y));
    let kind = if x.is_some() && y.is_some() { TableKind::Placement } else { TableKind::Bom };
    let headings = &rows[top];
    let mut unit = stated;
    for i in x.iter().chain(&y) {
        let h = headings[*i].to_lowercase();
        let found = h
            .split(|c: char| !c.is_alphabetic())
            .find_map(Unit::parse)
            .or_else(|| h.ends_with("mm").then_some(Unit::Mm));
        unit = found.or(unit);
    }
    let mut t = Table {
        name: String::new(),
        path: String::new(),
        kind,
        parts: vec![],
        notes: vec![],
        raw: vec![],
        unit,
    };
    let mut odd = Vec::new();
    let mut unread = Vec::new();
    for r in &rows[top + 1..] {
        let cell = |i: Option<usize>| i.and_then(|i| r.get(i)).map_or("", |s| s.trim());
        let names = designators(cell(Some(name)));
        // Notes below the table have text in the first column only.
        if names.is_empty() || r.iter().filter(|c| !c.trim().is_empty()).count() < 2 {
            continue;
        }
        let quantity = number(cell(best(Column::Quantity))).map(|q| q.0);
        if kind == TableKind::Bom && quantity.is_some_and(|q| q != names.len() as f64 && q != 0.0) {
            odd.push(format!(
                "{}: quantity {}, but {} listed",
                names[0],
                quantity.unwrap_or(0.0),
                names.len()
            ));
        }
        let value = cell(best(Column::Value)).to_string();
        let fitted = !(yes(cell(best(Column::Omit))) && best(Column::Omit).is_some())
            && best(Column::Fit).is_none_or(|i| {
                let c = cell(Some(i));
                c.is_empty() || yes(c) && !omitted(c)
            })
            && !omitted(&value);
        let mut raw = None;
        if kind == TableKind::Placement {
            match (number(cell(x)), number(cell(y))) {
                (Some((x, u)), Some((y, w))) => {
                    // A unit in the cell beats everything else.
                    let mm = |v: f64, u: Option<Unit>| u.map_or(v, |u| v * u.mm());
                    raw = Some((mm(x, u), mm(y, w)));
                    if u.or(w).is_some() {
                        t.unit = Some(Unit::Mm);
                    }
                }
                _ => unread.push(names[0].clone()),
            }
        }
        let numbers: Vec<(String, String)> = columns
            .iter()
            .filter(|c| c.1 == Column::Number)
            .map(|c| (headings[c.0].clone(), cell(Some(c.0)).to_string()))
            .filter(|n| !n.1.is_empty())
            .collect();
        for n in names {
            if t.parts.len() >= MAX_PARTS {
                break;
            }
            t.parts.push(Part {
                name: n,
                value: value.clone(),
                footprint: cell(best(Column::Footprint)).to_string(),
                numbers: numbers.clone(),
                fitted,
                side: side_word(cell(best(Column::Side))),
                at: None,
                rotation: number(cell(best(Column::Rotation))).map(|r| r.0),
            });
            t.raw.push(raw);
        }
    }
    if t.parts.is_empty() {
        return None;
    }
    if !odd.is_empty() {
        t.notes.push(Note::warn(format!("Quantities do not fit the designators. {}", short(&odd, 3))));
    }
    if !unread.is_empty() {
        t.notes.push(Note::warn(format!("No position could be read for {}", short(&unread, 6))));
    }
    t.duplicates();
    Some(t)
}

fn short(v: &[String], most: usize) -> String {
    let mut s = v[..v.len().min(most)].join(", ");
    if v.len() > most {
        s += &format!(" and {} more", v.len() - most);
    }
    s
}

/// Eagle and Allegro write "name x y angle ..." without headings.
fn bare(text: &str, ext: &str) -> Option<Table> {
    let mut t = Table {
        name: String::new(),
        path: String::new(),
        kind: TableKind::Placement,
        parts: vec![],
        notes: vec![],
        raw: vec![],
        unit: stated_unit(text),
    };
    let mut other = 0;
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        let w: Vec<&str> = l.split([' ', '\t', ',', ';', '!']).filter(|w| !w.is_empty()).collect();
        let n = |i: usize| w.get(i).and_then(|w| number(w)).filter(|n| n.1.is_none()).map(|n| n.0);
        let named = w.first().is_some_and(|w| w.starts_with(|c: char| c.is_alphabetic()));
        let (true, Some(x), Some(y), Some(turn)) = (named, n(1), n(2), n(3)) else {
            other += 1;
            continue;
        };
        let mut rest = w[4..].to_vec();
        // Allegro marks parts on the bottom with an m for mirrored.
        let mirrored = rest.first() == Some(&"m");
        if mirrored {
            rest.remove(0);
        }
        let footprint = rest.pop().unwrap_or("").to_string();
        t.parts.push(Part {
            name: w[0].to_string(),
            value: rest.join(" "),
            footprint,
            fitted: true,
            side: mirrored.then_some(Side::Bottom),
            rotation: Some(turn),
            ..Default::default()
        });
        t.raw.push(Some((x, y)));
    }
    // A mirrored part means the file covers both sides.
    if t.parts.iter().any(|p| p.side.is_some()) {
        t.parts.iter_mut().for_each(|p| p.side = p.side.or(Some(Side::Top)));
    }
    let sure = matches!(ext, "mnt" | "mnb" | "pos" | "xy") || t.unit.is_some();
    let enough = if sure { 1 } else { 5 };
    (t.parts.len() >= enough && other * 4 <= t.parts.len() + 8).then(|| {
        t.duplicates();
        t
    })
}

impl Table {
    fn duplicates(&mut self) {
        let mut seen = BTreeSet::new();
        let twice: BTreeSet<String> = self
            .parts
            .iter()
            .filter(|p| !seen.insert(p.name.clone()))
            .map(|p| p.name.clone())
            .collect();
        if !twice.is_empty() {
            let v: Vec<String> = twice.into_iter().collect();
            self.notes.push(Note::warn(format!("Listed more than once: {}", short(&v, 8))));
        }
    }

    /// Turns positions into board coordinates, guessing the unit from the board if need be.
    pub(crate) fn settle(&mut self, board: Option<BBox>) {
        if self.kind != TableKind::Placement {
            return;
        }
        let on_board = |u: Unit| {
            let Some(b) = &board else { return 0 };
            let (l, h) = (b.min_mm(), b.max_mm());
            let inside = |q: &&(f64, f64)| {
                let (x, y) = (q.0 * u.mm(), q.1 * u.mm());
                x >= l.x - 1.0 && x <= h.x + 1.0 && y >= l.y - 1.0 && y <= h.y + 1.0
            };
            self.raw.iter().flatten().filter(inside).count()
        };
        let unit = self.unit.unwrap_or_else(|| {
            let known = self.raw.iter().flatten().count();
            let (n, u) = [Unit::Mm, Unit::Mil, Unit::Inch]
                .into_iter()
                .map(|u| (on_board(u), u))
                .reduce(|a, b| if b.0 > a.0 { b } else { a })
                .unwrap_or((0, Unit::Mm));
            let sure = 2 * n > known;
            // Parts near the origin fit in every unit, a board full of them does not.
            let u = if sure { u } else { Unit::Mm };
            self.notes.push(if sure {
                let text = format!("The file does not state its unit. The parts fit the board in {}.", u.name());
                Note::info(text)
            } else {
                Note::warn("The file does not state its unit, so millimetres are assumed")
            });
            u
        });
        let max = fab_geom::MAX_NM as f64;
        for (p, q) in self.parts.iter_mut().zip(&self.raw) {
            p.at = q.map(|(x, y)| {
                let c = |v: f64| (v * unit.mm() * NM_PER_MM).round().clamp(-max, max) as i32;
                Pt::new(c(x), c(y))
            });
        }
    }
}

/// Joins placement files split into one per side.
pub(crate) fn join_sides(tables: Vec<Table>) -> Vec<Table> {
    let key = |t: &Table| -> Option<(String, Vec<String>)> {
        if t.kind != TableKind::Placement {
            return None;
        }
        let one = |p: &Part| p.side == t.parts[0].side && p.side.is_some();
        if !t.parts.iter().all(one) {
            return None;
        }
        let dir = t.path.rsplit_once('/').map_or("", |s| s.0).to_string();
        let mut w = words(&t.name);
        w.retain(|w| side_word(w).is_none() && !matches!(w.as_str(), "mnt" | "mnb"));
        Some((dir, w))
    };
    let mut out: Vec<Table> = Vec::new();
    let mut half: BTreeMap<(String, Vec<String>), usize> = BTreeMap::new();
    for t in tables {
        let k = key(&t);
        let partner = k.as_ref().and_then(|k| half.get(k)).copied();
        if let Some(i) = partner.filter(|i| out[*i].parts[0].side != t.parts[0].side) {
            let a = &mut out[i];
            a.name = format!("{} + {}", a.name, t.name);
            a.parts.extend(t.parts);
            a.raw.extend(t.raw);
            a.notes.extend(t.notes);
            a.unit = a.unit.or(t.unit);
            half.retain(|_, v| *v != i);
            continue;
        }
        if let Some(k) = k {
            half.insert(k, out.len());
        }
        out.push(t);
    }
    out
}

/// Sorts C2 before C10.
pub fn sort_key(name: &str) -> (String, u64, String) {
    let at = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let (a, b) = name.split_at(at);
    let end = b.find(|c: char| !c.is_ascii_digit()).unwrap_or(b.len());
    (a.to_string(), b[..end].parse().unwrap_or(0), b[end..].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(path: &str, text: &str) -> Table {
        let mut t = read(path, text.as_bytes()).unwrap();
        t.settle(None);
        t
    }
    fn mm(p: &Part) -> (f64, f64) {
        let q = p.at.unwrap();
        (q.x as f64 / NM_PER_MM, q.y as f64 / NM_PER_MM)
    }

    #[test]
    fn jlcpcb_pair() {
        let b = read("x/BOM.csv", b"Comment,Designator,Footprint,LCSC Part #\n\"4,7nF/50V\",\"C111,C115\",C0603K,C53987\n").unwrap();
        assert_eq!(b.kind, TableKind::Bom);
        assert_eq!(b.parts.len(), 2);
        assert_eq!(b.parts[1].name, "C115");
        assert_eq!(b.parts[1].value, "4,7nF/50V");
        assert_eq!(b.parts[1].numbers, [("LCSC Part #".to_string(), "C53987".to_string())]);
        let p = placed("CPL.csv", "Designator,Mid X,Mid Y,Layer,Rotation\nC1,9.7489mm,-5.6236mm,Bottom,90\n");
        assert_eq!(p.kind, TableKind::Placement);
        assert_eq!(mm(&p.parts[0]), (9.7489, -5.6236));
        assert_eq!((p.parts[0].side, p.parts[0].rotation), (Some(Side::Bottom), Some(90.0)));
        assert!(p.notes.is_empty());
    }

    #[test]
    fn ranges_quantities_and_semicolons() {
        let t = read("b.csv", "\u{feff}Qty;Part / Value;References;Package\n4;1u;C1, C4-C6;0402\n3;2u;C7 C8;0402\n".as_bytes()).unwrap();
        let v: Vec<&str> = t.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(v, ["C1", "C4", "C5", "C6", "C7", "C8"]);
        assert_eq!(t.notes.len(), 1, "only the second quantity is wrong: {:?}", t.notes);
        assert!(t.notes[0].text.contains("C7"));
        assert_eq!(designators("J1-A"), ["J1-A"]);
    }

    #[test]
    fn units_from_heading_text_and_board() {
        let t = placed("p.csv", "Ref,Side,Center X (mil),Center Y (mil),Rotation\nR1,Front,1000,2000,0\n");
        assert_eq!(mm(&t.parts[0]), (25.4, 50.8));
        let t = placed("p.txt", "UUNITS = MILS\nE100   5000.00   1000.00   0    L0402\nU1   500.00   100.00   270  m  QFN88\n");
        assert_eq!(mm(&t.parts[0]), (127.0, 25.4));
        assert_eq!((t.parts[0].side, t.parts[1].side), (Some(Side::Top), Some(Side::Bottom)));
        assert_eq!(t.parts[1].footprint, "QFN88");
        let mut t = read("p.csv", b"Ref,PosX,PosY,Rot,Side\nR1,1000,1000,0,top\nR2,1500,900,0,top\n").unwrap();
        let mut b = BBox::EMPTY;
        b.add(Pt::new(0, 0));
        b.add(Pt::new(50_000_000, 30_000_000));
        t.settle(Some(b));
        assert_eq!(mm(&t.parts[0]), (25.4, 25.4));
    }

    #[test]
    fn eagle_sides_are_joined() {
        let a = read("d/b.mnt", b"C1 12.30 45.60  90 100n C0603\n").unwrap();
        let b = read("d/b.mnb", b"C2 1.30 5.60  0 10k 1% R0402\n").unwrap();
        assert_eq!(b.parts[0].value, "10k 1%");
        let v = join_sides(vec![a, b]);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].parts[0].side, v[0].parts[1].side), (Some(Side::Top), Some(Side::Bottom)));
    }

    #[test]
    fn parts_not_to_fit() {
        let t = read("b.csv", b"Reference,Value,DNP,Assembly\nR1,1k,False,Fit\nR2,1k,True,\nR3,DNP,,\nR4,1k,,DNP\n").unwrap();
        let v: Vec<bool> = t.parts.iter().map(|p| p.fitted).collect();
        assert_eq!(v, [true, false, false, false]);
    }

    #[test]
    fn prose_is_not_a_table() {
        assert!(read("readme.txt", b"The parts are listed in reference to the value of quality.\nPlease see part 2.\n").is_none());
        assert!(read("a.txt", b"").is_none());
        assert!(read("a.xlsx", b"PK\x03\x04 broken").is_none());
    }
}
