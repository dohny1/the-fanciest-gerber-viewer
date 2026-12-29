//! Writes a comparison as one self-contained HTML page.

use crate::{Change, Comparison, Level};
use fab_geom::{BBox, Contour, NM_PER_MM, Pt, Shapes, intersect};
use fab_import::Package;
use std::fmt::Write;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decision {
    /// None while nobody has decided.
    pub accepted: Option<bool>,
    pub note: String,
}

/// Pictures make the page large, so only the first changes get one.
const MAX_PICTURES: usize = 150;

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn level_name(l: Level) -> &'static str {
    match l {
        Level::Blocking => "Blocking",
        Level::Review => "Needs review",
        Level::Info => "For information",
    }
}

/// How many changes there are of each level, and how many are decided. Only numbers: what they
/// mean for the order is up to the reader.
fn totals(c: &Comparison, decide: &dyn Fn(&Change) -> Decision) -> (String, String) {
    if c.changes.is_empty() {
        return ("None".into(), "None needed".into());
    }
    let list = |parts: [(usize, &str); 3]| {
        let v: Vec<String> = parts.iter().filter(|p| p.0 > 0).map(|p| format!("{} {}", p.0, p.1)).collect();
        v.join(", ")
    };
    let level = |l: Level| c.changes.iter().filter(|x| x.level == l).count();
    let decided = |d: Option<bool>| c.changes.iter().filter(|x| decide(x).accepted == d).count();
    (
        list([(level(Level::Blocking), "blocking"), (level(Level::Review), "to review"), (level(Level::Info), "for information")]),
        list([(decided(Some(true)), "accepted"), (decided(Some(false)), "rejected"), (decided(None), "open")]),
    )
}

fn path(out: &mut String, shapes: &Shapes, view: &BBox, attributes: &str) {
    if shapes.is_empty() {
        return;
    }
    let _ = write!(out, "<path {attributes} d=\"");
    for c in shapes.iter().flatten() {
        for (i, q) in c.iter().enumerate() {
            // Micrometres from the top left corner.
            let x = (q.x as i64 - view.min[0] as i64) as f64 / 1000.0;
            let y = (view.max[1] as i64 - q.y as i64) as f64 / 1000.0;
            let _ = write!(out, "{}{x:.0} {y:.0}", if i == 0 { 'M' } else { 'L' });
        }
        out.push('Z');
    }
    out.push_str("\"/>");
}

fn picture(c: &Comparison, old: &Package, new: &Package, change: &Change) -> Option<String> {
    let l = &c.layers[change.layer?];
    let b = change.at.first()?;
    if change.at.len() > 1 {
        return None;
    }
    let size = b.size_mm();
    // Some surroundings, but not a whole board for one tiny spot.
    let half = ((size[0].max(size[1]) * 0.8).max(0.6) * NM_PER_MM) as i64;
    let mid = |i: usize| (b.min[i] as i64 + b.max[i] as i64) / 2;
    let clamp = |v: i64| v.clamp(-(fab_geom::MAX_NM as i64), fab_geom::MAX_NM as i64) as i32;
    let mut view = BBox::EMPTY;
    view.add(Pt::new(clamp(mid(0) - half), clamp(mid(1) - half)));
    view.add(Pt::new(clamp(mid(0) + half), clamp(mid(1) + half)));
    let frame: Contour = vec![
        Pt::new(view.min[0], view.min[1]),
        Pt::new(view.max[0], view.min[1]),
        Pt::new(view.max[0], view.max[1]),
        Pt::new(view.min[0], view.max[1]),
    ];
    let frame: Shapes = vec![vec![frame]];
    let cut = |s: &Shapes| {
        let near: Shapes = s
            .iter()
            .filter(|s| {
                let b = BBox::of(s);
                (0..2).all(|i| b.min[i] <= view.max[i] && b.max[i] >= view.min[i])
            })
            .cloned()
            .collect();
        intersect(&near, &frame)
    };
    let base = match (l.new, l.old) {
        (Some(i), _) => cut(&c.placements[c.used].shapes(&new.layers[i].art.shapes)),
        (_, Some(i)) => cut(&old.layers[i].art.shapes),
        _ => return None,
    };
    let w = 2 * half / 1000;
    let mut s = format!("<svg viewBox=\"0 0 {w} {w}\" role=\"img\" aria-label=\"Picture of the change\">");
    path(&mut s, &base, &view, "fill=\"#b9bec6\"");
    path(&mut s, &cut(&l.removed), &view, "class=\"gone\"");
    path(&mut s, &cut(&l.added), &view, "class=\"new\"");
    s.push_str("</svg>");
    Some(s)
}

pub fn html(
    c: &Comparison,
    old: (&Package, &str),
    new: (&Package, &str),
    decide: &dyn Fn(&Change) -> Decision,
) -> String {
    let mut s = String::from(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>Package comparison</title><style>\
        body{font:15px/1.45 'Segoe UI',system-ui,sans-serif;color:#22262b;max-width:1000px;margin:32px auto;padding:0 20px}\
        h1{font-size:25px;margin:0 0 4px}h2{font-size:18px;margin:30px 0 8px}\
        dl{display:grid;grid-template-columns:auto 1fr;gap:2px 14px}dt{color:#6a717b}dd{margin:0}\
        .c{display:flex;gap:16px;border-top:1px solid #dde0e5;padding:10px 0;break-inside:avoid}.c>div{flex:1;min-width:0;overflow-wrap:anywhere}.t{font-weight:600}.d{color:#59606a}\
        svg{width:150px;height:150px;flex:none;border:1px solid #dde0e5;background:#fff}.gone{fill:url(#gone);stroke:#c0392b;stroke-width:1.5;vector-effect:non-scaling-stroke}.new{fill:url(#new);stroke:#1f7a45;stroke-width:1.5;vector-effect:non-scaling-stroke}\
        .key{color:#59606a}@media print{body{margin:0}}</style>\
        <svg style=\"position:absolute;width:0;height:0;border:0\"><defs>\
        <pattern id=\"gone\" width=\".12\" height=\".12\" patternUnits=\"objectBoundingBox\" patternContentUnits=\"objectBoundingBox\"><rect width=\"1\" height=\"1\" fill=\"#e58a80\"/><path d=\"M0 0L.12 .12\" stroke=\"#a52a1c\" stroke-width=\".025\"/></pattern>\
        <pattern id=\"new\" width=\"1\" height=\"1\"><rect width=\"9999\" height=\"9999\" fill=\"#6cc492\"/></pattern></defs></svg>",
    );
    let name = |k: (&Package, &str)| {
        if k.1.starts_with(&k.0.title) { k.1.to_string() } else { format!("{} {}", k.0.title, k.1) }
    };
    let (changes, decisions) = totals(c, decide);
    let _ = write!(
        s,
        "<h1>Package comparison</h1><dl><dt>Original</dt><dd>{}</dd><dt>Changed</dt><dd>{}</dd><dt>Differences</dt><dd>{}</dd><dt>Decisions</dt><dd>{}</dd></dl>",
        escape(&name(old)),
        escape(&name(new)),
        changes,
        decisions
    );
    s.push_str("<h2>How it was compared</h2><ul>");
    for n in &c.notes {
        let _ = write!(s, "<li>{}</li>", escape(n));
    }
    s.push_str("</ul><p class=\"key\">In the pictures, red striped areas were removed, green areas were added and grey is unchanged.</p>");
    let mut pictures = 0;
    for level in [Level::Blocking, Level::Review, Level::Info] {
        let n = c.changes.iter().filter(|x| x.level == level).count();
        if n == 0 {
            continue;
        }
        let _ = write!(s, "<h2>{} ({n})</h2>", level_name(level));
        for x in c.changes.iter().filter(|x| x.level == level) {
            s.push_str("<div class=\"c\">");
            if pictures < MAX_PICTURES {
                if let Some(p) = picture(c, old.0, new.0, x) {
                    s.push_str(&p);
                    pictures += 1;
                }
            }
            let place = x
                .layer
                .map(|l| c.layers[l].role.label())
                .filter(|l| !x.title.starts_with(l.as_str()))
                .map_or(String::new(), |l| l + ": ");
            let _ = write!(
                s,
                "<div><div class=\"t\">{}{}</div><div class=\"d\">{}</div>",
                escape(&place),
                escape(&x.title),
                escape(&x.detail)
            );
            if let Some(b) = x.at.first() {
                let (l, h) = (b.min_mm(), b.max_mm());
                let _ = write!(
                    s,
                    "<div class=\"d\">At {:.3}, {:.3} mm{}</div>",
                    (l.x + h.x) / 2.0,
                    (l.y + h.y) / 2.0,
                    if x.at.len() > 1 { format!(" and {} more places", x.at.len() - 1) } else { String::new() }
                );
            }
            let d = decide(x);
            if let Some(a) = d.accepted {
                let _ = write!(s, "<div><b>{}</b></div>", if a { "Accepted" } else { "Rejected" });
            }
            if !d.note.is_empty() {
                let _ = write!(s, "<div>Note: {}</div>", escape(&d.note));
            }
            s.push_str("</div></div>");
        }
    }
    s.push_str("</html>");
    s
}
