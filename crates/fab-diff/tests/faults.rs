//! Small made-up boards with one planted fault each.

use fab_diff::{Change, Comparison, Level, Options, Topic, compare};
use fab_import::{Package, Progress, load};
use std::path::PathBuf;

/// Moves a point the way a manufacturer may place the board.
type Place = fn(f64, f64) -> (f64, f64);

#[derive(Clone)]
struct Board {
    /// Track ends on the top layer, in millimetres.
    tracks: Vec<[f64; 4]>,
    /// Pads with a plated hole.
    holes: Vec<(f64, f64)>,
    /// Added to every pad and track width.
    grow: f64,
    bottom: bool,
    places: Vec<Place>,
}

fn board() -> Board {
    let holes: Vec<(f64, f64)> = vec![
        (5.0, 5.0), (15.0, 5.0), (31.0, 6.0), (5.0, 12.0), (18.0, 13.0), (33.0, 12.0),
        (7.0, 20.0), (15.5, 21.0), (35.0, 22.0), (11.0, 25.0),
    ];
    Board {
        tracks: vec![[5.0, 5.0, 15.0, 5.0], [5.0, 12.0, 18.0, 13.0], [7.0, 20.0, 15.5, 21.0]],
        holes,
        grow: 0.0,
        bottom: true,
        places: vec![|x, y| (x, y)],
    }
}

fn gerber(function: &str, apertures: &[f64], body: &str) -> String {
    let mut s = format!("%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,{function}*%\n%LPD*%\n");
    for (i, d) in apertures.iter().enumerate() {
        s += &format!("%ADD{}C,{d:.4}*%\n", i + 10);
    }
    s + body + "M02*\n"
}

impl Board {
    fn open(&self, name: &str) -> Package {
        let dir: PathBuf = std::env::temp_dir().join(format!("fab-diff-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = |p: &Place, x: f64, y: f64| {
            let (x, y) = p(x, y);
            format!("X{}Y{}", (x * 1e6).round() as i64, (y * 1e6).round() as i64)
        };
        let (mut top, mut bottom, mut outline) = (String::new(), String::new(), String::from("D10*\nG01*\n"));
        let mut drill = String::from("M48\nMETRIC\nT1C0.500\n%\nG05\nG90\nT1\n");
        for p in &self.places {
            top += "D10*\n";
            bottom += "D10*\n";
            for (x, y) in &self.holes {
                top += &format!("{}D03*\n", at(p, *x, *y));
                bottom += &format!("{}D03*\n", at(p, *x, *y));
                let (x, y) = p(*x, *y);
                drill += &format!("X{x:.4}Y{y:.4}\n");
            }
            top += "D11*\nG01*\n";
            for t in &self.tracks {
                top += &format!("{}D02*\n{}D01*\n", at(p, t[0], t[1]), at(p, t[2], t[3]));
            }
            outline += &format!("{}D02*\n", at(p, 0.0, 0.0));
            for (x, y) in [(40.0, 0.0), (40.0, 28.0), (0.0, 28.0), (0.0, 0.0)] {
                outline += &format!("{}D01*\n", at(p, x, y));
            }
        }
        let sizes = [1.0 + self.grow, 0.2 + self.grow];
        let mut files = vec![
            ("b-F_Cu.gtl", gerber("Copper,L1,Top", &sizes, &top)),
            ("b-Edge_Cuts.gm1", gerber("Profile,NP", &[0.1], &outline)),
            ("b-PTH.drl", drill + "M30\n"),
        ];
        if self.bottom {
            files.push(("b-B_Cu.gbl", gerber("Copper,L2,Bot", &sizes, &bottom)));
        }
        let mut paths = Vec::new();
        for (n, text) in files {
            paths.push(dir.join(n));
            std::fs::write(paths.last().unwrap(), text).unwrap();
        }
        let k = load(&paths, &Progress::default());
        std::fs::remove_dir_all(&dir).unwrap();
        k
    }
}

fn run(name: &str, b: &Board) -> Comparison {
    let (old, new) = (board().open(&format!("{name}-old")), b.open(&format!("{name}-new")));
    let (a, b) = (old.sets()[0].clone(), new.sets()[0].clone());
    let c = compare(&old, &a, &new, &b, &Options::default());
    eprintln!("{name}: {:#?}\n{:?}", c.changes.iter().map(|x| (x.level, &x.title)).collect::<Vec<_>>(), c.notes);
    c
}

fn has<'a>(c: &'a Comparison, l: Level, t: Topic, text: &str) -> &'a Change {
    c.changes
        .iter()
        .find(|x| x.level == l && x.topic == t && x.title.contains(text))
        .unwrap_or_else(|| panic!("no {l:?} {t:?} with {text:?}"))
}

#[test]
fn equal_boards_have_no_changes() {
    assert!(run("equal", &board()).changes.is_empty());
}

#[test]
fn turned_shifted_or_mirrored_boards_are_equal() {
    let ways: [(&str, Place); 3] = [
        ("shifted", |x, y| (x + 101.6, y - 33.02)),
        ("turned", |x, y| (90.0 - y, x + 12.0)),
        ("mirrored", |x, y| (200.0 - x, y)),
    ];
    for (n, p) in ways {
        let c = run(n, &Board { places: vec![p], ..board() });
        assert!(c.changes.is_empty(), "{n}");
    }
}

#[test]
fn cut_track_breaks_a_net() {
    let mut b = board();
    b.tracks[0] = [5.0, 5.0, 9.0, 5.0];
    b.tracks.push([9.4, 5.0, 15.0, 5.0]);
    let c = run("cut", &b);
    has(&c, Level::Blocking, Topic::Nets, "broken into 2 parts");
    has(&c, Level::Review, Topic::Artwork, "Removed");
    assert_eq!(c.changes.len(), 2);
}

#[test]
fn bridge_shorts_two_nets() {
    let mut b = board();
    b.tracks.push([5.0, 5.0, 5.0, 12.0]);
    let c = run("bridge", &b);
    let x = has(&c, Level::Blocking, Topic::Nets, "2 nets are shorted together on L1");
    assert!(x.layer.is_some());
    has(&c, Level::Review, Topic::Artwork, "Added");
    assert_eq!(c.changes.len(), 2);
}

#[test]
fn lost_and_moved_holes() {
    let mut b = board();
    b.holes.pop();
    let c = run("lost", &b);
    has(&c, Level::Blocking, Topic::Drills, "1 hole 0.500 mm missing");
    let mut b = board();
    b.holes[2].0 += 0.05;
    has(&run("moved", &b), Level::Review, Topic::Drills, "1 hole 0.500 mm moved");
}

#[test]
fn growth_for_etching_is_one_finding_per_layer() {
    // Few objects here, so repeat the board's pads to get a realistic number.
    let many = |grow: f64| {
        let mut b = Board { grow, ..board() };
        b.holes.extend((0..30).map(|i| (2.0 + i as f64 * 1.21, 16.5 + (i % 2) as f64 * 1.3)));
        b
    };
    let (old, new) = (many(0.0).open("etch-old"), many(0.03).open("etch-new"));
    let (a, b) = (old.sets()[0].clone(), new.sets()[0].clone());
    let c = compare(&old, &a, &new, &b, &Options::default());
    assert_eq!(c.changes.len(), 2, "{:#?}", c.changes);
    has(&c, Level::Review, Topic::Artwork, "larger on each side");
}

#[test]
fn missing_layer_blocks() {
    let c = run("missing", &Board { bottom: false, ..board() });
    has(&c, Level::Blocking, Topic::Layers, "Bottom copper is missing");
}

#[test]
fn every_board_of_a_panel_is_found() {
    let places: Vec<Place> =
        vec![|x, y| (x, y), |x, y| (x + 45.0, y), |x, y| (x, y + 33.0), |x, y| (x + 45.0, y + 33.0)];
    let c = run("panel", &Board { places, ..board() });
    assert_eq!(c.placements.len(), 4);
    has(&c, Level::Info, Topic::Outline, "Panel with 4 boards");
    assert!(c.changes.iter().all(|x| x.level == Level::Info));
}
