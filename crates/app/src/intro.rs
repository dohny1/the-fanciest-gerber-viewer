//! The start screen's big icon, which begins as a face made of the same parts.
//!
//! It winks, then every part finds its place: the open eye becomes the via, the closed eyelid the track at
//! the top right, and the smile breaks into the red and the blue track.
//!
//! Positions are in the units of `assets/icon.py`, which draws the same icon on a 256 unit square.

use eframe::egui::{
    Align2, Color32, CursorIcon, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, TextFormat, Ui, Vec2,
    emath::{GuiRounding, Rot2}, pos2, text::LayoutJob, vec2,
};
use ribbon::Palette;
use ribbon::theme::{self, Hue};

const RED: Color32 = Color32::from_rgb(240, 82, 70);
const BLUE: Color32 = Color32::from_rgb(70, 138, 246);
const GOLD: Color32 = Color32::from_rgb(246, 190, 82);
const HOLE: Color32 = Color32::from_rgb(15, 20, 28);
const HALO: Color32 = Color32::from_rgb(24, 32, 44);
const TILE: [Color32; 2] = [Color32::from_rgb(34, 46, 62), Color32::from_rgb(20, 26, 36)];

/// Width of the icon on the screen, in points.
const SIZE: f32 = 160.0;
/// Radius of the via's copper and of its hole, in the icon and as an eye.
const RING: [f32; 2] = [58.0, 35.0];
const DRILL: [f32; 2] = [25.0, 18.0];
const CENTRE: Pos2 = pos2(128.0, 128.0);
const EYES: [Pos2; 2] = [pos2(82.0, 98.0), pos2(174.0, 98.0)];

/// Each track as part of the face and in the icon.
const RED_TRACK: [[Pos2; 2]; 3] =
    [[pos2(129.0, 194.0), CENTRE], [pos2(102.0, 194.0), pos2(66.0, 66.0)], [pos2(70.0, 162.0), pos2(66.0, -10.0)]];
const BLUE_TRACK: [[Pos2; 2]; 3] =
    [[pos2(127.0, 194.0), CENTRE], [pos2(154.0, 194.0), pos2(190.0, 190.0)], [pos2(186.0, 162.0), pos2(190.0, 270.0)]];
const LID: [[Pos2; 2]; 4] = [
    [pos2(142.0, 110.0), pos2(128.0, -10.0)],
    [pos2(160.0, 92.0), pos2(128.0, 42.0)],
    [pos2(188.0, 92.0), pos2(214.0, 128.0)],
    [pos2(206.0, 110.0), pos2(270.0, 128.0)],
];
const LAST: [Pos2; 4] = [pos2(-10.0, 128.0), pos2(42.0, 128.0), pos2(128.0, 214.0), pos2(128.0, 270.0)];

/// Tracks that run out of the icon's right side, from its centre in points. The left side mirrors them.
const FAN: [[Vec2; 4]; 4] = [
    [vec2(80.0, -42.0), vec2(112.0, -42.0), vec2(134.0, -64.0), vec2(206.0, -64.0)],
    [vec2(80.0, -14.0), vec2(146.0, -14.0), vec2(164.0, -32.0), vec2(262.0, -32.0)],
    [vec2(80.0, 14.0), vec2(146.0, 14.0), vec2(160.0, 28.0), vec2(230.0, 28.0)],
    [vec2(80.0, 42.0), vec2(112.0, 42.0), vec2(130.0, 60.0), vec2(180.0, 60.0)],
];

/// Seconds until the picture stands still.
const LENGTH: f32 = 2.7;

pub struct Intro {
    at: f32,
    /// Smooth frames in a row and seconds passed since the window opened. The first frames of a program
    /// are slow, so the animation waits for them.
    settled: (u32, f32),
    /// Stand still at this moment, for screenshots.
    #[cfg(feature = "script")]
    pub hold: bool,
}

impl Intro {
    pub fn new(play: bool) -> Intro {
        Intro::from(if play { 0.0 } else { LENGTH })
    }

    pub fn from(at: f32) -> Intro {
        Intro {
            at,
            settled: (0, 0.0),
            #[cfg(feature = "script")]
            hold: false,
        }
    }

    fn advance(&mut self, ui: &Ui) {
        #[cfg(feature = "script")]
        if self.hold {
            return;
        }
        if self.at >= LENGTH {
            return;
        }
        ui.ctx().request_repaint();
        let dt = ui.input(|i| i.stable_dt);
        let (smooth, waited) = &mut self.settled;
        if *smooth < 10 && *waited < 0.7 {
            *smooth = if dt < 0.02 { *smooth + 1 } else { 0 };
            *waited += dt;
        } else {
            self.at += dt.min(0.05);
        }
    }
}

/// How far `t` is from `a` to `b`, 0 to 1.
fn part(t: f32, a: f32, b: f32) -> f32 {
    ((t - a) / (b - a)).clamp(0.0, 1.0)
}

fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// Runs a little past the end and comes back.
fn spring(x: f32) -> f32 {
    let y = x - 1.0;
    1.0 + 2.7 * y * y * y + 1.7 * y * y
}

/// Up and down again.
fn bump(x: f32) -> f32 {
    (x * std::f32::consts::PI).sin()
}

fn lerp(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

/// The icon and the name below it. A click on the icon plays it again.
pub fn show(intro: &mut Intro, ui: &mut Ui, pal: &Palette) {
    intro.advance(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(SIZE, SIZE), Sense::click());
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *intro = Intro::new(true);
        ui.ctx().request_repaint();
    }
    let rect = rect.round_to_pixels(ui.pixels_per_point());
    let pointer = ui.input(|i| i.pointer.latest_pos());
    fan(ui.painter(), rect.center(), intro.at, pal);
    icon(ui.painter(), rect, intro.at, pointer);
    sparkles(ui.painter(), rect.center(), intro.at, pal);
    ui.add_space(12.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    name(ui.painter(), rect, intro.at, pal);
}

/// From icon units to the screen.
struct View {
    centre: Pos2,
    scale: f32,
    turn: Rot2,
}

impl View {
    fn at(&self, q: Pos2) -> Pos2 {
        self.centre + self.turn * (q - CENTRE) * self.scale
    }
}

fn icon(p: &Painter, rect: Rect, t: f32, pointer: Option<Pos2>) {
    let pop = part(t, 0.05, 0.4);
    if pop <= 0.0 {
        return;
    }
    let shut = smooth(part(t, 0.85, 0.95));
    let morph = smooth(part(t, 1.25, 1.8));
    let tilt = smooth(part(t, 0.8, 0.98)) * (1.0 - smooth(part(t, 1.12, 1.38)));
    let jump = bump(part(t, 1.72, 2.0)) * 0.035;
    let v = View {
        centre: rect.center(),
        scale: rect.width() / 248.0 * (spring(pop).max(0.0) + jump),
        turn: Rot2::from_angle(0.13 * tilt),
    };
    let s = v.scale;
    tile(p, &v);
    // Tracks end at the edge of the tile. It stands straight by the time they get there.
    let edge = Rect::from_center_size(v.centre, Vec2::splat(248.0 * s));
    let inside = if tilt > 0.0 { p.clone() } else { p.with_clip_rect(edge.intersect(p.clip_rect())) };
    let p = &inside;

    let under = TILE[0].lerp_to_gamma(TILE[1], 0.5);
    let faint = |c: Color32| under.lerp_to_gamma(c, 0.38);
    let now = |[a, b]: [Pos2; 2]| v.at(a.lerp(b, morph));

    track(p, &LAST.map(|q| v.at(q)), smooth(part(t, 1.6, 2.0)), 14.0 * s, faint(BLUE));
    if shut >= 0.7 {
        track(p, &LID.map(now), 1.0, 14.0 * s, GOLD.lerp_to_gamma(faint(RED), morph));
    }

    // The open eye comes to the middle and grows.
    let grow = spring(part(t, 1.25, 1.85)).max(0.0);
    let open = spring(part(t, 0.22, 0.5)).max(0.0);
    let ring = lerp(RING[1], RING[0], grow) * open;
    let hole = lerp(DRILL[1], DRILL[0], grow) * open;
    let via = v.at(EYES[0].lerp(CENTRE, morph));
    if morph > 0.0 {
        p.circle_filled(via, (ring + 9.0 * morph) * s, HALO);
    }

    // The smile is routed from the middle outwards.
    let drawn = smooth(part(t, 0.28, 0.6));
    let width = lerp(20.0, 34.0, morph) * s;
    track(p, &BLUE_TRACK.map(now), drawn, width, BLUE);
    track(p, &RED_TRACK.map(now), drawn, width, RED);

    // Pupils look at the pointer, and straight ahead for the wink.
    let look = pointer.map_or(Vec2::ZERO, |q| {
        let d = q - v.centre;
        d / d.length().max(1.0) * part(d.length(), 0.0, 120.0) * 9.0 * (1.0 - smooth(part(t, 0.7, 0.82)))
    });
    let eye = |centre: Pos2, ring: f32, hole: f32, lids: f32| {
        ellipse(p, &v, centre, vec2(ring, ring * lids), GOLD);
        let pupil = centre + look * s;
        ellipse(p, &v, pupil, vec2(hole, hole * lids), HOLE);
        let glint = (1.0 - morph) * lids * open;
        let q = pupil + v.turn * vec2(6.0, -7.0) * s;
        p.circle_filled(q, 5.5 * s * glint, Color32::WHITE.gamma_multiply(glint.min(1.0)));
    };
    if shut < 1.0 {
        eye(v.at(EYES[1]), ring, hole, 1.0 - shut);
    }
    // The other eye joins in a little.
    eye(via, ring, hole, 1.0 - 0.14 * shut * (1.0 - morph));

    // Light runs along the tracks, then across the whole icon.
    let run = part(t, 1.8, 2.15);
    if run > 0.0 && run < 1.0 {
        for points in [RED_TRACK, BLUE_TRACK] {
            let q = along(&points.map(|q| q[1]), lerp(0.35, 1.0, run));
            glow(p, v.at(q), 9.0 * s, Color32::WHITE);
        }
    }
    sheen(p, &v, part(t, 2.05, 2.55));
}

/// Outline of the tile, clockwise from the right.
fn outline() -> impl Iterator<Item = Pos2> {
    let c = [vec2(70.0, 70.0), vec2(-70.0, 70.0), vec2(-70.0, -70.0), vec2(70.0, -70.0)];
    (0..4 * 17).map(move |i| {
        let a = ((i / 17) as f32 + (i % 17) as f32 / 16.0) * std::f32::consts::FRAC_PI_2;
        CENTRE + c[i / 17] + 54.0 * Vec2::angled(a)
    })
}

/// Rounded square that gets darker towards the bottom.
fn tile(p: &Painter, v: &View) {
    let mut m = Mesh::default();
    let mut add = |q: Pos2| m.colored_vertex(v.at(q), TILE[0].lerp_to_gamma(TILE[1], part(q.y, 4.0, 252.0)));
    add(CENTRE);
    outline().for_each(&mut add);
    let n = m.vertices.len() as u32 - 1;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(m);
}

/// A slanted band of light that crosses the tile once.
fn sheen(p: &Painter, v: &View, x: f32) {
    if x <= 0.0 || x >= 1.0 {
        return;
    }
    let mid = lerp(-90.0, 346.0, smooth(x));
    let mut m = Mesh::default();
    // Rows across the tile. Each is cut off at the round corners.
    const ROWS: u32 = 62;
    for row in 0..=ROWS {
        let y = 4.0 + row as f32 * 248.0 / ROWS as f32;
        let d = ((y - 128.0).abs() - 70.0).max(0.0);
        let half = 70.0 + (54.0f32 * 54.0 - d * d).max(0.0).sqrt();
        let at = mid - (y - 128.0) * 0.45;
        for k in 0..=8 {
            let x = (at + (k as f32 - 4.0) * 11.0).clamp(128.0 - half, 128.0 + half);
            let light = 1.0 - ((x - at) / 44.0).abs().min(1.0);
            m.colored_vertex(v.at(pos2(x, y)), Color32::WHITE.gamma_multiply(0.34 * smooth(light)));
        }
        if row > 0 {
            for k in 0..8 {
                let b = row * 9 + k;
                m.add_triangle(b - 9, b - 8, b);
                m.add_triangle(b - 8, b, b + 1);
            }
        }
    }
    p.add(m);
}

/// Upright on the tile. The one of egui has visible corners at this size.
fn ellipse(p: &Painter, v: &View, centre: Pos2, radius: Vec2, color: Color32) {
    if radius.min_elem() * v.scale < 0.3 {
        return;
    }
    let point = |i| centre + v.turn * (radius * Vec2::angled(i as f32 / 96.0 * std::f32::consts::TAU)) * v.scale;
    p.add(Shape::convex_polygon((0..96).map(point).collect(), color, Stroke::NONE));
}

fn length(points: &[Pos2]) -> f32 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// The point at the given share of a track's length.
fn along(points: &[Pos2], share: f32) -> Pos2 {
    let mut left = share * length(points);
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        if left <= d {
            return w[0].lerp(w[1], left / d.max(1e-6));
        }
        left -= d;
    }
    points[points.len() - 1]
}

/// The first part of a track, with round corners and ends.
fn track(p: &Painter, points: &[Pos2], share: f32, width: f32, color: Color32) {
    if share <= 0.0 {
        return;
    }
    let mut left = share * length(points);
    p.circle_filled(points[0], width / 2.0, color);
    for w in points.windows(2) {
        let d = w[0].distance(w[1]);
        let end = w[0].lerp(w[1], (left / d.max(1e-6)).min(1.0));
        p.line_segment([w[0], end], Stroke::new(width, color));
        p.circle_filled(end, width / 2.0, color);
        left -= d;
        if left <= 0.0 {
            break;
        }
    }
}

fn glow(p: &Painter, q: Pos2, radius: f32, color: Color32) {
    for (r, a) in [(2.2, 0.10), (1.5, 0.22), (0.7, 0.95)] {
        p.circle_filled(q, radius * r, color.gamma_multiply(a));
    }
}

/// Tracks that leave the icon on both sides, each with a light in front and a via at its end.
fn fan(p: &Painter, centre: Pos2, t: f32, pal: &Palette) {
    for (k, points) in FAN.iter().enumerate() {
        let start = 1.85 + 0.05 * k as f32;
        let x = smooth(part(t, start, start + 0.5));
        if x <= 0.0 {
            continue;
        }
        for (side, tone) in [(-1.0, RED), (1.0, BLUE)] {
            let points = points.map(|d| centre + vec2(d.x * side, d.y * if side < 0.0 { -1.0 } else { 1.0 }));
            let fresh = 1.0 - smooth(part(t, start + 0.3, LENGTH));
            let color = pal.grid_strong.lerp_to_gamma(tone, 0.25 + 0.75 * fresh);
            track(p, &points, x, 2.0, color);
            let end = points[3];
            let pad = spring(part(t, start + 0.42, start + 0.6)).max(0.0);
            if pad > 0.0 {
                p.circle_filled(end, 5.0 * pad, color);
                p.circle_filled(end, 2.2 * pad, pal.canvas);
            }
            if x < 1.0 {
                glow(p, along(&points, x), 3.5, tone);
            }
        }
    }
}

/// A star with four thin points.
fn star(p: &Painter, q: Pos2, size: f32, color: Color32) {
    if size < 0.4 {
        return;
    }
    let mut m = Mesh::default();
    m.colored_vertex(q, color);
    for i in 0..8 {
        let r = if i % 2 == 0 { size } else { size * 0.2 };
        m.colored_vertex(q + r * Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4), color);
        m.add_triangle(0, 1 + i, 1 + (i + 1) % 8);
    }
    p.add(m);
}

fn sparkles(p: &Painter, centre: Pos2, t: f32, pal: &Palette) {
    let gold = pal.tone(Hue::Amber);
    for (i, (angle, far, size)) in
        [(-2.45, 128.0, 9.0), (-0.75, 132.0, 13.0), (0.62, 126.0, 8.0), (2.5, 128.0, 11.0), (-1.2, 112.0, 6.0), (-1.95, 110.0, 7.0)]
            .into_iter()
            .enumerate()
    {
        let x = part(t, 1.78 + 0.05 * i as f32, 2.25 + 0.07 * i as f32);
        let q = centre + Vec2::angled(angle) * lerp(80.0, far, 1.0 - (1.0 - x) * (1.0 - x));
        star(p, q, size * bump(x), gold);
    }
}

/// Writes the name from left to right, led by a small light like that of a photoplotter.
fn name(p: &Painter, rect: Rect, t: f32, pal: &Palette) {
    const WORDS: [&str; 3] = ["The ", "fanciest", " gerber viewer"];
    let x = part(t, 0.9, 1.75);
    if x <= 0.0 {
        return;
    }
    let gold = pal.tone(Hue::Amber);
    // A gleam passes over the gold word.
    let gleam = lerp(-3.0, 11.0, part(t, 2.1, 2.6));
    let layout = |size: f32| {
        let mut job = LayoutJob::default();
        let mut add = |text: &str, color| {
            job.append(text, 0.0, TextFormat::simple(theme::strong(size), color));
        };
        add(WORDS[0], pal.icon);
        for (i, c) in WORDS[1].char_indices() {
            let light = smooth((1.0 - (i as f32 - gleam).abs() / 2.5).max(0.0));
            add(c.encode_utf8(&mut [0; 4]), gold.lerp_to_gamma(Color32::from_rgb(255, 244, 214), light));
        }
        add(WORDS[2], pal.icon);
        p.layout_job(job)
    };
    let mut g = layout(30.0);
    let room = rect.width() - 24.0;
    if g.size().x > room {
        g = layout((30.0 * room / g.size().x).max(12.0));
    }
    let r = Align2::CENTER_CENTER.anchor_size(rect.center(), g.size());
    let head = lerp(r.left(), r.right(), smooth(x));
    let shown = if x < 1.0 { Rect::everything_left_of(head) } else { Rect::EVERYTHING };
    let last = eframe::egui::text::CCursor::new(WORDS[0].len() + WORDS[1].len());
    let corner = r.min + g.pos_from_cursor(last).left_top().to_vec2() + vec2(2.0, 9.0);
    p.with_clip_rect(shown.intersect(p.clip_rect())).galley(r.min, g, pal.icon);
    if x < 1.0 {
        let seen = part(x, 0.0, 0.08) * (1.0 - part(x, 0.9, 1.0));
        glow(p, pos2(head, r.center().y + 2.0), 5.0 * seen, gold);
    }
    star(p, corner, 10.0 * bump(part(t, 2.3, LENGTH)), gold);
}
