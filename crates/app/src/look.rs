//! The finished board: laminate, solder mask, plating and print, seen from one side.

use crate::gpu::Mesh;
use eframe::egui::Color32;
use fab_geom::{Pt, Shapes, grow, intersect, subtract, union};
use fab_import::{Package, Role, Side};
use std::sync::Arc;

/// One side of the board. Nothing overlaps what it does not cover in reality.
pub struct Face {
    pub board: Arc<Mesh>,
    pub mask: Arc<Mesh>,
    /// Copper below the mask, which shows through as a lighter tone.
    pub covered: Arc<Mesh>,
    pub plated: Arc<Mesh>,
    pub print: Arc<Mesh>,
}

pub struct Look {
    top: Face,
    bottom: Face,
}

/// Solder mask with its name: over laminate, over copper, and the print that is used on it.
pub struct Mask {
    pub name: &'static str,
    pub base: Color32,
    pub raised: Color32,
    pub print: Color32,
}

const WHITE: Color32 = Color32::from_rgb(238, 239, 234);
const BLACK: Color32 = Color32::from_rgb(28, 28, 30);

pub const MASKS: [Mask; 7] = {
    const fn mask(name: &'static str, a: [u8; 3], b: [u8; 3], print: Color32) -> Mask {
        Mask { name, base: Color32::from_rgb(a[0], a[1], a[2]), raised: Color32::from_rgb(b[0], b[1], b[2]), print }
    }
    [
        mask("Green", [14, 82, 50], [30, 122, 74], WHITE),
        mask("Red", [128, 20, 26], [178, 40, 42], WHITE),
        mask("Blue", [16, 50, 118], [34, 86, 172], WHITE),
        mask("Black", [27, 27, 30], [52, 52, 57], WHITE),
        mask("White", [230, 231, 228], [208, 210, 206], BLACK),
        mask("Purple", [62, 26, 94], [98, 50, 140], WHITE),
        mask("Yellow", [192, 154, 20], [222, 188, 58], BLACK),
    ]
};

pub const LAMINATE: Color32 = Color32::from_rgb(168, 154, 104);
pub const GOLD: Color32 = Color32::from_rgb(222, 182, 92);
pub const TIN: Color32 = Color32::from_rgb(198, 202, 206);

/// The mask ends this far from the board edge, so that a rim of laminate shows.
const RIM: i32 = 100_000;

impl Look {
    /// `layers` are those of the open set.
    pub fn new(pkg: &Package, set: &str, layers: &[usize]) -> Look {
        let of = |want: &dyn Fn(&Role) -> bool| -> Shapes {
            let v = layers.iter().map(|i| &pkg.layers[*i]).filter(|l| want(&l.role));
            let v: Vec<fab_geom::Contour> = v.flat_map(|l| l.art.shapes.iter().flatten().cloned()).collect();
            if v.is_empty() { Shapes::new() } else { union(&v) }
        };
        let area = area(pkg, set, layers);
        let holes = of(&|r| r.is_drill());
        let board = subtract(&area, &holes);
        let inner = subtract(&grow(&area, -RIM), &holes);
        let sheet = Mesh::new(&board);
        let face = |side: Side| {
            let copper = intersect(&of(&|r| *r == Role::Copper(side)), &board);
            let open = of(&|r| *r == Role::Mask(side));
            let print = of(&|r| *r == Role::Silk(side));
            // Without a mask file the board is taken to have none.
            let masked = layers.iter().any(|i| pkg.layers[*i].role == Role::Mask(side));
            let (mask, plated) =
                if masked { (subtract(&inner, &open), intersect(&copper, &open)) } else { (Shapes::new(), copper.clone()) };
            Face {
                board: sheet.clone(),
                covered: Mesh::new(&intersect(&copper, &mask)),
                // Print is left out where it would end up on a pad.
                print: Mesh::new(&intersect(&print, if masked { &mask } else { &board })),
                plated: Mesh::new(&plated),
                mask: Mesh::new(&mask),
            }
        };
        let (top, bottom) = rayon::join(|| face(Side::Top), || face(Side::Bottom));
        Look { top, bottom }
    }

    pub fn face(&self, side: Side) -> &Face {
        match side {
            Side::Top => &self.top,
            Side::Bottom => &self.bottom,
        }
    }
}

/// Inside of the outline with its cutouts, or the extents when it is open or missing.
fn area(pkg: &Package, set: &str, layers: &[usize]) -> Shapes {
    let outline = layers.iter().map(|i| &pkg.layers[*i]).filter(|l| l.role == Role::Outline);
    let bounds = pkg.board_box(set);
    for l in outline {
        let width = l.art.tools.iter().filter(|t| t.strokes > 0).filter_map(|t| t.diameter).fold(0.0, f64::max);
        let Some(s) = fab_diff::area::enclosed(&l.art.shapes, (width * fab_geom::NM_PER_MM) as i32) else { continue };
        // A closed line that is only a detail does not count as the board.
        let whole = bounds.as_ref().is_none_or(|b| {
            let [w, h] = b.size_mm();
            fab_geom::area_mm2(&s) > 0.1 * w * h
        });
        if whole {
            return s;
        }
    }
    let Some(b) = bounds else { return Shapes::new() };
    let corner = |x: usize, y: usize| Pt::new([b.min[0], b.max[0]][x], [b.min[1], b.max[1]][y]);
    vec![vec![vec![corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)]]]
}
