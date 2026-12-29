//! Small vector icons, all drawn to the same rules so they read as one family:
//!
//! - a 24-unit grid with the drawing inside 2..22
//! - one line weight, round ends and slightly rounded corners
//! - neutral outlines, a faint fill for bodies, and the accent only on the part that matters
//!
//! The drawings are in `icon_set.rs`, copied unchanged from the `ribbon-design` skill.
//!
//! Each icon is rendered once per size and color into a texture, with straight edges aligned
//! to whole pixels, so it stays sharp at any display scale.

use std::collections::HashMap;
use std::f32::consts::TAU;

use eframe::egui::{
    self, Color32, ColorImage, Id, Pos2, Rect, Response, Sense, TextureHandle, TextureOptions, Ui,
    pos2, vec2,
};

#[path = "icon_set.rs"]
mod icon_set;
pub use icon_set::Icon;
use icon_set::draw;

/// Icon button: 22×22 hit area, rounded hover background.
pub fn button(ui: &mut Ui, icon: Icon, color: Color32, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let visuals = ui.style().interact(&resp);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4, visuals.bg_fill);
    }
    let c = if resp.hovered() {
        visuals.fg_stroke.color.lerp_to_gamma(color, 0.4)
    } else {
        color
    };
    paint(ui.painter(), icon, rect.shrink(4.0), c);
    resp.on_hover_text(tooltip)
}

/// Icon in a single color.
pub fn paint(p: &egui::Painter, icon: Icon, r: Rect, color: Color32) {
    paint_accent(p, icon, false, r, color, color);
}

/// Icon with its key part in `accent`, and with an amber "changed" dot if `mark`. The transparency of `color` applies to all of it.
pub fn paint_accent(p: &egui::Painter, icon: Icon, mark: bool, r: Rect, color: Color32, accent: Color32) {
    type Cache = HashMap<(Icon, bool, usize, Color32, Color32), TextureHandle>;
    let ppp = p.pixels_per_point();
    let px = (r.width() * ppp).round().max(1.0) as usize;
    let solid = |c: Color32| {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        Color32::from_rgb(r, g, b)
    };
    let (main, accent) = (solid(color), solid(accent));
    let key = (icon, mark, px, main, accent);
    let id = Id::unique("ribbon icons");
    let ctx = p.ctx();
    let known = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).get(&key).cloned());
    let tex = known.unwrap_or_else(|| {
        let t = ctx.load_texture("icon", image(icon, mark, px, ppp, main, accent), TextureOptions::NEAREST);
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(id).insert(key, t.clone()));
        t
    });
    let snap = |v: f32| (v * ppp).round() / ppp;
    let size = tex.size()[0] as f32 / ppp;
    let min = pos2(snap(r.center().x - size / 2.0), snap(r.center().y - size / 2.0));
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(tex.id(), Rect::from_min_size(min, vec2(size, size)), uv, Color32::from_white_alpha(color.a()));
}

/// What a shape is drawn with.
#[derive(Clone, Copy)]
enum Ink {
    Main,
    Accent,
    /// Faint body fill.
    Soft,
    /// Body fill of the part that matters.
    AccentSoft,
    /// Amber, readable on both themes.
    Mark,
    /// Erases what is below, to leave a gap around the mark.
    Cut,
}
use Ink::*;

/// Draws in grid units into a square image.
struct Pen {
    px: usize,
    /// Pixels per grid unit.
    k: f32,
    /// Line width in pixels.
    w: f32,
    main: [f32; 3],
    accent: [f32; 3],
    /// Premultiplied.
    buf: Vec<[f32; 4]>,
}

/// Render an icon about `px` pixels wide. `ppp` is the display scale.
///
/// Lines are whole pixels wide where that is close enough, and the image is odd or even like
/// the line. So a line through the middle is both sharp and exactly centered.
pub fn image(icon: Icon, mark: bool, px: usize, ppp: f32, main: Color32, accent: Color32) -> ColorImage {
    let k = px as f32 / 24.0;
    let w = (1.5 * k / ppp).clamp(1.15, 1.75) * ppp;
    let w = if w > 1.6 { w.round() } else { w };
    let odd = w < 1.6 || w as usize % 2 == 1;
    let px = if odd == (px % 2 == 1) { px } else { px - 1 };
    let rgb = |c: Color32| [c.r(), c.g(), c.b()].map(|v| v as f32 / 255.0);
    let mut pen = Pen {
        px,
        k,
        w,
        main: rgb(main),
        accent: rgb(accent),
        buf: vec![[0.0; 4]; px * px],
    };
    draw(&mut pen, icon);
    if mark {
        let dot = pen.path(&circle(18.5, 16.75, 3.5), true, 0.0);
        pen.ink(&dot, true, true, 1.25 * k, Cut);
        pen.ink(&dot, true, true, 0.0, Mark);
    }
    let pixels = pen
        .buf
        .iter()
        .map(|c| {
            let [r, g, b, a] = c.map(|v| (v * 255.0).round() as u8);
            Color32::from_rgba_premultiplied(r, g, b, a)
        })
        .collect();
    ColorImage::new([px, px], pixels)
}

impl Pen {
    /// To pixels, with horizontal and vertical edges moved onto whole pixels.
    fn place(&self, pts: &[(f32, f32)], closed: bool) -> Vec<Pos2> {
        // From the middle outwards, so that both sides round alike.
        let mid = self.px as f32 / 2.0;
        let at = |v: f32| mid + (v - 12.0) * self.k;
        let mut out: Vec<Pos2> = pts.iter().map(|q| pos2(at(q.0), at(q.1))).collect();
        let snap = |v: f32| mid + (v - mid).round();
        let n = pts.len();
        for i in 0..if closed { n } else { n - 1 } {
            let j = (i + 1) % n;
            if pts[i].1 == pts[j].1 {
                (out[i].y, out[j].y) = (snap(out[i].y), snap(out[j].y));
            }
            if pts[i].0 == pts[j].0 {
                (out[i].x, out[j].x) = (snap(out[i].x), snap(out[j].x));
            }
        }
        out
    }

    fn path(&self, pts: &[(f32, f32)], closed: bool, radius: f32) -> Vec<Pos2> {
        let v = self.place(pts, closed);
        let n = v.len();
        if radius <= 0.0 {
            return v;
        }
        let mut out = Vec::new();
        for i in 0..n {
            if !closed && (i == 0 || i == n - 1) {
                out.push(v[i]);
                continue;
            }
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            let cut = |o: Pos2| b + (o - b) * (radius * self.k / b.distance(o).max(1e-3)).min(0.5);
            let (s, e) = (cut(a), cut(c));
            for j in 0..=6 {
                let t = j as f32 / 6.0;
                out.push(s.lerp(b, t).lerp(b.lerp(e, t), t));
            }
        }
        out
    }

    /// Paint every pixel closer than `grow` to the path, and its inside if `solid`.
    fn ink(&mut self, path: &[Pos2], closed: bool, solid: bool, grow: f32, ink: Ink) {
        let (color, alpha) = match ink {
            Main => (self.main, 1.0),
            Accent => (self.accent, 1.0),
            Soft => (self.main, 0.13),
            AccentSoft => (self.accent, 0.5),
            Mark => ([0.80, 0.50, 0.09], 1.0),
            Cut => ([0.0; 3], 1.0),
        };
        let area = Rect::from_points(path).expand(grow + 1.0);
        let end = |v: f32| (v.ceil().max(0.0) as usize).min(self.px);
        let n = path.len();
        for y in area.top().max(0.0) as usize..end(area.bottom()) {
            for x in area.left().max(0.0) as usize..end(area.right()) {
                let q = pos2(x as f32 + 0.5, y as f32 + 0.5);
                let (mut d, mut inside) = (f32::MAX, false);
                for i in 0..if closed { n } else { n - 1 } {
                    let (a, b) = (path[i], path[(i + 1) % n]);
                    let (ab, aq) = (b - a, q - a);
                    let t = (aq.dot(ab) / ab.length_sq().max(1e-9)).clamp(0.0, 1.0);
                    d = d.min((aq - ab * t).length());
                    if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) / (b.y - a.y) * ab.x {
                        inside = !inside;
                    }
                }
                if solid && inside {
                    d = -d;
                }
                let cover = (grow + 0.5 - d).clamp(0.0, 1.0) * alpha;
                let c = &mut self.buf[y * self.px + x];
                for v in c.iter_mut() {
                    *v *= 1.0 - cover;
                }
                if matches!(ink, Cut) {
                    continue;
                }
                for (v, s) in c.iter_mut().zip([color[0], color[1], color[2], 1.0]) {
                    *v += s * cover;
                }
            }
        }
    }

    /// Open line.
    fn line(&mut self, ink: Ink, radius: f32, pts: &[(f32, f32)]) {
        let p = self.path(pts, false, radius);
        self.ink(&p, false, false, self.w / 2.0, ink);
    }

    /// Closed outline with rounded corners over an optional fill.
    fn shape(&mut self, fill: Option<Ink>, ink: Ink, radius: f32, pts: &[(f32, f32)]) {
        let p = self.path(pts, true, radius);
        if let Some(f) = fill {
            self.ink(&p, true, true, 0.0, f);
        }
        self.ink(&p, true, false, self.w / 2.0, ink);
    }

    fn fill(&mut self, ink: Ink, radius: f32, pts: &[(f32, f32)]) {
        let p = self.path(pts, true, radius);
        self.ink(&p, true, true, 0.0, ink);
    }

}

fn circle(x: f32, y: f32, r: f32) -> Vec<(f32, f32)> {
    // Starts off-axis, so that no edge is exactly level and gets moved to a pixel.
    (0..48)
        .map(|i| {
            let a = (i as f32 + 0.3) * TAU / 48.0;
            (x + r * a.cos(), y + r * a.sin())
        })
        .collect()
}
