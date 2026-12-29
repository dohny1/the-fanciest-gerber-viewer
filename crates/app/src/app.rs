//! State of the program and everything a button or key can do.

use crate::doc::{Compared, Comparing, Doc, Loading, Poll};
use crate::gpu::{self, Camera, Mesh};
use eframe::egui::{self, Key, Modifiers, Rect};
use fab_diff::report::Decision;
use fab_diff::{Change, Level, Options, Topic};
use fab_geom::{BBox, Pt};
use fab_import::{Role, Side};
use ribbon::theme;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Prefs {
    pub dark: bool,
    pub compact: bool,
    pub mils: bool,
    /// Parts table open, placement markers shown.
    pub parts: bool,
    pub markers: bool,
    /// Of all layers in the View tab, in percent.
    pub transparency: f32,
    /// Pads, tracks and zones in the X-ray, in percent.
    pub xray: [f32; 3],
    pub tolerance_um: f64,
    /// Decisions per pair of packages, then per change.
    pub reviews: HashMap<String, HashMap<String, (Option<bool>, String)>>,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { dark: true, compact: false, mils: false, parts: false, markers: false, transparency: 20.0, xray: [10.0, 10.0, 75.0], tolerance_um: 5.0, reviews: HashMap::new() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    View,
    Compare,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Differences,
    Swipe,
    SideBySide,
    Blink,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Open,
    OpenFolder,
    AddFiles,
    OpenChanged,
    OpenChangedFolder,
    Swap,
    ShowOther,
    Fit,
    ZoomIn,
    ZoomOut,
    Flip,
    Measure,
    LayersTop,
    LayersBottom,
    LayersCopper,
    LayersDrills,
    LayersAll,
    LayerUp,
    LayerDown,
    Multiview,
    Xray,
    Parts,
    Placement,
    TabView,
    TabCompare,
    Differences,
    Swipe,
    SideBySide,
    Blink,
    Holes,
    NextChange,
    PreviousChange,
    Accept,
    Reject,
    ExportReport,
    Units,
    Theme,
    Compact,
    Search,
    Cancel,
}

use Action::*;

impl Action {
    /// Name, explanation and shortcut.
    pub fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Open => ("Open", "Open a package: zip, gerber, drill, BOM or placement files", "Ctrl+O"),
            OpenFolder => ("Open folder", "Open a folder of manufacturing files", ""),
            AddFiles => ("Add files", "Add files to the open package", ""),
            OpenChanged => ("Open changed", "Open the package to compare with, for example the one the manufacturer sent back", "Ctrl+Shift+O"),
            OpenChangedFolder => ("Changed folder", "Open a folder as the changed package", ""),
            Swap => ("Swap", "Swap the original and the changed package", ""),
            ShowOther => ("Other package", "Switch between the original and the changed package", "Tab"),
            Fit => ("Fit", "Show the whole board", "F"),
            ZoomIn => ("Zoom in", "Closer: show less of the board", "+"),
            ZoomOut => ("Zoom out", "Further away: show more of the board", "-"),
            Flip => ("From below", "Look at the board from below", "X"),
            Measure => ("Measure", "Measure a distance. Snaps to pad centres and edges; hold Alt to place freely", "M"),
            LayersTop => ("Top", "Show the top side", "1"),
            LayersBottom => ("Bottom", "Show the bottom side", "2"),
            LayersCopper => ("Copper", "Show all copper layers", "3"),
            LayersDrills => ("Drills", "Show drills, milling and outline", "4"),
            LayersAll => ("All", "Show every layer", "5"),
            LayerUp => ("Layer up", "Go to the layer above", "["),
            LayerDown => ("Layer down", "Go to the layer below", "]"),
            Multiview => ("Multiview", "Show the selected layers next to each other, and back. Ctrl+click layers in the list to select several", "V"),
            Xray => ("X-ray", "See through all copper layers, with tracks and zones apart. Click copper to follow its net", "Q"),
            Parts => ("Parts list", "Show the table of parts with values, positions and checks", "T"),
            Placement => ("Placement", "Show where the placement file puts the parts and how they are turned", "6"),
            TabView => ("View tab", "Look at one package", ""),
            TabCompare => ("Compare tab", "Compare two packages", ""),
            Differences => ("Differences", "Unchanged grey, removed red, added green", "D"),
            Swipe => ("Swipe", "Original left of the line, changed right of it. Drag the line", "S"),
            SideBySide => ("Side by side", "Both packages next to each other", "E"),
            Blink => ("Blink", "Alternate between the two packages", "B"),
            Holes => ("Holes", "Show the holes of both packages", "H"),
            NextChange => ("Next", "Go to the next change", "N"),
            PreviousChange => ("Previous", "Go to the previous change", "P"),
            Accept => ("Accept", "Accept the selected change", "A"),
            Reject => ("Reject", "Reject the selected change", "R"),
            ExportReport => ("Export report", "Save the comparison and your decisions as a web page", "Ctrl+E"),
            Units => ("Units", "Switch between millimetres and mils", "U"),
            Theme => ("Light or dark", "Switch between light and dark", ""),
            Compact => ("Compact ribbon", "Make the ribbon one row high", "Ctrl+F1"),
            Search => ("Search", "Search every action", "Ctrl+K"),
            Cancel => ("Cancel", "Leave the tool or clear the selection", "Esc"),
        }
    }

    pub const ALL: [Action; 40] = [
        Open, OpenFolder, AddFiles, OpenChanged, OpenChangedFolder, Swap, ShowOther, Fit, ZoomIn,
        ZoomOut, Flip, Measure, LayersTop, LayersBottom, LayersCopper, LayersDrills, LayersAll,
        LayerUp, LayerDown, Multiview, Xray, Parts, Placement, TabView, TabCompare, Differences, Swipe, SideBySide, Blink, Holes,
        NextChange, PreviousChange, Accept, Reject, ExportReport, Units, Theme, Compact, Search,
        Cancel,
    ];

    fn pressed(self, i: &mut egui::InputState) -> bool {
        let keys: &[(Modifiers, Key)] = match self {
            Open => &[(Modifiers::COMMAND, Key::O)],
            OpenChanged => &[(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::O)],
            ShowOther => &[(Modifiers::NONE, Key::Tab)],
            Fit => &[(Modifiers::NONE, Key::F), (Modifiers::NONE, Key::Home)],
            ZoomIn => &[(Modifiers::NONE, Key::Plus), (Modifiers::NONE, Key::Equals)],
            ZoomOut => &[(Modifiers::NONE, Key::Minus)],
            Flip => &[(Modifiers::NONE, Key::X)],
            Measure => &[(Modifiers::NONE, Key::M)],
            LayersTop => &[(Modifiers::NONE, Key::Num1)],
            LayersBottom => &[(Modifiers::NONE, Key::Num2)],
            LayersCopper => &[(Modifiers::NONE, Key::Num3)],
            LayersDrills => &[(Modifiers::NONE, Key::Num4)],
            LayersAll => &[(Modifiers::NONE, Key::Num5)],
            LayerUp => &[(Modifiers::NONE, Key::OpenBracket), (Modifiers::NONE, Key::PageUp)],
            LayerDown => &[(Modifiers::NONE, Key::CloseBracket), (Modifiers::NONE, Key::PageDown)],
            Multiview => &[(Modifiers::NONE, Key::V)],
            Xray => &[(Modifiers::NONE, Key::Q)],
            Parts => &[(Modifiers::NONE, Key::T)],
            Placement => &[(Modifiers::NONE, Key::Num6)],
            Differences => &[(Modifiers::NONE, Key::D)],
            Swipe => &[(Modifiers::NONE, Key::S)],
            SideBySide => &[(Modifiers::NONE, Key::E)],
            Blink => &[(Modifiers::NONE, Key::B)],
            Holes => &[(Modifiers::NONE, Key::H)],
            NextChange => &[(Modifiers::NONE, Key::N)],
            PreviousChange => &[(Modifiers::NONE, Key::P)],
            Accept => &[(Modifiers::NONE, Key::A)],
            Reject => &[(Modifiers::NONE, Key::R)],
            ExportReport => &[(Modifiers::COMMAND, Key::E)],
            Units => &[(Modifiers::NONE, Key::U)],
            Compact => &[(Modifiers::COMMAND, Key::F1)],
            Search => &[(Modifiers::COMMAND, Key::K)],
            Cancel => &[(Modifiers::NONE, Key::Escape)],
            _ => &[],
        };
        keys.iter().any(|(m, k)| i.consume_key(*m, *k))
    }
}

/// An object the user clicked, or a net.
pub struct Picked {
    pub which: usize,
    /// Layer and object, unless the net was chosen in the list.
    pub object: Option<(usize, usize)>,
    /// Index into [`crate::copper::Copper::nets`].
    pub net: Option<u32>,
    /// The object and everything on the same net, by layer and class.
    pub meshes: Vec<(usize, usize, Arc<Mesh>)>,
}

pub struct App {
    pub keyboard: ribbon::keys::Keyboard,
    pub prefs: Prefs,
    /// Original and changed package.
    pub docs: [Option<Doc>; 2],
    /// Package shown in the View tab.
    pub which: usize,
    pub tab: Tab,
    pub mode: Mode,
    /// Every selected layer in a pane of its own.
    pub multi: bool,
    pub xray: bool,
    pub net_filter: String,
    pub scroll_to_net: bool,
    /// Layer whose pane is under the pointer.
    pub pane: Option<usize>,
    pub camera: Camera,
    pub canvas: Rect,
    /// Frames left to keep fitting, because panels settle over a few frames.
    pub fit: u8,
    loading: Option<Loading>,
    /// Files waiting for the current load to finish.
    queue: Vec<(usize, Vec<PathBuf>)>,
    comparing: Option<Comparing>,
    recompare: bool,
    /// Selected change to find again after comparing once more.
    kept: Option<String>,
    pub compared: Option<Compared>,
    /// Layer pair shown in the Compare tab.
    pub pair: usize,
    pub change: Option<usize>,
    pub levels: [bool; 3],
    pub this_layer_only: bool,
    pub scroll_to_change: bool,
    pub placement: usize,
    pub holes: bool,
    pub swipe: f32,
    pub measuring: bool,
    pub measured: Vec<Pt>,
    pub picked: Option<Picked>,
    pub hover: Option<Pt>,
    /// Part selected in the table or on the board.
    pub part: Option<String>,
    pub part_filter: String,
    /// The transparency slider sets the selected layer only.
    pub transparency_own: bool,
    /// Column and whether it runs downwards.
    pub part_sort: (usize, bool),
    pub scroll_to_part: bool,
    /// The whole board is in view and nobody zoomed or moved since.
    pub whole: bool,
    /// Layer pair when the Compare tab was entered.
    entered: Option<usize>,
    pub search: Option<(String, usize)>,
    pub message: Option<(String, bool)>,
    #[cfg(feature = "script")]
    script: crate::script::Script,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, files: Vec<PathBuf>) -> Result<App, String> {
        let state = cc.wgpu_render_state.as_ref().ok_or("No graphics card interface available")?;
        gpu::install(state);
        let mut prefs: Prefs =
            cc.storage.and_then(|s| eframe::get_value(s, "prefs")).unwrap_or_default();
        if !(0.5..=1000.0).contains(&prefs.tolerance_um) {
            prefs.tolerance_um = 5.0;
        }
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, prefs.dark);
        let mut app = App {
            keyboard: Default::default(),
            prefs,
            docs: [None, None],
            which: 0,
            tab: Tab::View,
            mode: Mode::Differences,
            multi: false,
            xray: false,
            net_filter: String::new(),
            scroll_to_net: false,
            pane: None,
            camera: Camera { centre: [0.0; 2], zoom: 5.0, flip: false },
            canvas: Rect::ZERO,
            fit: 3,
            loading: None,
            queue: Vec::new(),
            comparing: None,
            recompare: false,
            kept: None,
            compared: None,
            pair: 0,
            change: None,
            levels: [true; 3],
            this_layer_only: false,
            scroll_to_change: false,
            placement: 0,
            holes: false,
            swipe: 0.5,
            measuring: false,
            measured: Vec::new(),
            picked: None,
            hover: None,
            part: None,
            part_filter: String::new(),
            transparency_own: false,
            part_sort: (0, false),
            scroll_to_part: false,
            whole: true,
            entered: None,
            search: None,
            message: None,
            #[cfg(feature = "script")]
            script: crate::script::Script::from_env(),
        };
        for (i, f) in files.into_iter().take(2).enumerate() {
            app.load(i, vec![f], &cc.egui_ctx);
        }
        Ok(app)
    }

    pub fn doc(&self) -> Option<&Doc> {
        self.docs[self.which].as_ref()
    }
    pub fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.docs[self.which].as_mut()
    }

    pub fn busy(&self) -> Option<(String, Option<f32>)> {
        if let Some(l) = &self.loading {
            use std::sync::atomic::Ordering::Relaxed;
            let (d, t) = (l.progress.done.load(Relaxed), l.progress.total.load(Relaxed));
            let share = (t > 0).then(|| d as f32 / t as f32);
            return Some((format!("Reading files, {d} of {t}"), share));
        }
        self.comparing.as_ref().map(|_| ("Comparing the packages".to_string(), None))
    }

    pub fn load(&mut self, which: usize, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        if self.loading.is_some() {
            self.queue.push((which, paths));
        } else {
            self.loading = Some(Loading::start(which, paths, ctx.clone()));
        }
    }

    pub fn length(&self, mm: f64) -> String {
        if self.prefs.mils { format!("{:.2} mil", mm / 0.0254) } else { format!("{mm:.3} mm") }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(l) = &self.loading {
            let which = l.which;
            match l.poll() {
                Poll::Waiting => ctx.request_repaint_after_secs(0.1),
                Poll::Ready(r) => {
                    self.loading = None;
                    match r {
                        Ok(mut d) => {
                            d.xray(self.xray);
                            self.set_multi(false);
                            self.docs[which] = Some(d);
                            self.measured.clear();
                            // The changed package joins what is open already, so stay there.
                            if which == 0 || self.docs[0].is_none() || self.which == which {
                                self.which = which;
                                self.picked = None;
                                self.part = None;
                                self.fit = 3;
                            }
                            self.placement = 0;
                            self.compared = None;
                            self.recompare = true;
                            if self.docs.iter().all(Option::is_some) {
                                self.pair = usize::MAX;
                                self.tab = Tab::Compare;
                                self.fit = if self.whole { 3 } else { self.fit };
                            }
                        }
                        Err(e) => self.message = Some((e, true)),
                    }
                    if !self.queue.is_empty() {
                        let (which, paths) = self.queue.remove(0);
                        self.load(which, paths, ctx);
                    }
                }
            }
        }
        if let Some(c) = &self.comparing {
            match c.poll() {
                Poll::Waiting => ctx.request_repaint_after_secs(0.1),
                Poll::Ready(r) => {
                    self.comparing = None;
                    match r {
                        // Outdated when the user changed something meanwhile.
                        Ok(_) if self.recompare => {}
                        Ok(c) => {
                            let first = (0..c.c.layers.len())
                                .find(|i| c.c.changes.iter().any(|x| x.layer == Some(*i)))
                                .unwrap_or(0);
                            let fresh = self.pair == usize::MAX;
                            self.compared = Some(c);
                            if fresh {
                                self.pair = self.pair_in_view(true).unwrap_or(first);
                            } else if self.pair >= self.compared.as_ref().map_or(0, |c| c.c.layers.len()) {
                                self.pair = first;
                            }
                            self.entered = Some(self.pair);
                            // The same change as before, when only a setting changed.
                            let key = self.kept.take();
                            self.change = key.and_then(|k| {
                                let c = self.compared.as_ref()?;
                                c.c.changes.iter().position(|x| self.change_key(x) == k)
                            });
                            if self.whole {
                                self.fit = 3;
                            }
                        }
                        Err(e) => self.message = Some((e, true)),
                    }
                }
            }
        }
        if self.recompare && self.loading.is_none() && self.comparing.is_none() {
            self.recompare = false;
            if let [Some(a), Some(b)] = &self.docs {
                let o = Options {
                    tolerance_mm: self.prefs.tolerance_um / 1000.0,
                    placement: self.placement,
                };
                self.comparing = Some(Comparing::start(a, b, o, ctx.clone()));
            }
        }
    }

    pub fn compare_again(&mut self) {
        if let Some(x) = self.change.and_then(|i| self.compared.as_ref()?.c.changes.get(i)) {
            self.kept = Some(self.change_key(x));
        }
        self.compared = None;
        self.change = None;
        self.recompare = true;
    }

    /// Layer pair that shows what is open in the View tab.
    fn pair_in_view(&self, only_chosen: bool) -> Option<usize> {
        let (d, c) = (self.doc()?, self.compared.as_ref()?);
        let pair = |i: usize| c.c.layers.iter().position(|l| (if self.which == 0 { l.old } else { l.new }) == Some(i));
        if let Some(q) = d.active.and_then(pair) {
            return Some(q);
        }
        if only_chosen {
            return None;
        }
        // Stay when the current pair is among the visible layers.
        let shown = |i: &usize| d.visible[*i];
        let now = c.c.layers.get(self.pair).and_then(|l| if self.which == 0 { l.old } else { l.new });
        // The outline is nearly always visible, so it says nothing about what is being looked at.
        let main = |i: &usize| d.pkg.layers[*i].role != Role::Outline && !d.pkg.layers[*i].role.is_drill();
        if now.is_some_and(|i| shown(&i) && main(&i)) {
            return Some(self.pair);
        }
        let v: Vec<usize> = d.layers().into_iter().filter(shown).collect();
        let copper = v.iter().find(|i| d.pkg.layers[**i].role.is_copper());
        copper.or(v.iter().find(|i| main(i))).or(v.first()).and_then(|i| pair(*i))
    }

    /// The View tab may show the changed package, which can lie elsewhere than the original.
    fn move_camera(&mut self, to_original: bool) {
        if self.which == 0 && self.tab != Tab::View {
            return;
        }
        let Some(t) = self.compared.as_ref().map(|c| c.c.placements[c.c.used]) else { return };
        let max = fab_geom::MAX_NM as f64;
        let [x, y] = self.camera.centre.map(|v| v.clamp(-max, max) as i32);
        let q = if to_original { t.apply(Pt::new(x, y)) } else { t.undo(Pt::new(x, y)) };
        self.camera.centre = [q.x as f64, q.y as f64];
    }

    /// Panes of the multiview with their layers, top of the board first. Empty in the normal view.
    pub fn panes(&self) -> Vec<(usize, Rect)> {
        let Some(d) = self.doc().filter(|_| self.multi && self.tab == Tab::View) else { return Vec::new() };
        let v: Vec<usize> = d.layers().into_iter().filter(|i| d.panes.contains(i)).collect();
        let board = d.extent().map_or([1.0; 2], |b| b.size_mm().map(|s| s.max(0.001)));
        let rects = crate::canvas::tile(self.canvas, v.len(), board);
        v.into_iter().zip(rects).collect()
    }

    /// Layers drawn anywhere on the canvas.
    pub fn on_screen(&self) -> Vec<usize> {
        let Some(d) = self.doc() else { return Vec::new() };
        let panes = self.panes();
        let mut v = d.layers();
        v.retain(|i| if panes.is_empty() { d.shown(*i) } else { panes.iter().any(|p| d.drawn(Some(p.0), *i)) });
        v
    }

    pub fn set_multi(&mut self, on: bool) {
        if on == self.multi {
            return;
        }
        if let Some(d) = self.doc_mut() {
            if on {
                d.choose_panes();
                d.before = d.active.take();
            } else {
                d.active = d.before.take();
            }
        }
        self.multi = on;
        self.panes_changed();
    }

    pub fn set_xray(&mut self, on: bool) {
        self.xray = on;
        self.docs.iter_mut().flatten().for_each(|d| d.xray(on));
    }

    /// Highlight a net from the list, or stop when it is highlighted already.
    pub fn pick_net(&mut self, net: u32, look: bool) {
        let which = self.which;
        let same = self.picked.as_ref().is_some_and(|q| q.which == which && q.net == Some(net));
        if same && !look {
            self.picked = None;
            return;
        }
        let Some(d) = self.doc() else { return };
        let Some(c) = d.copper.get() else { return };
        let (meshes, on, b) = (c.highlight(&d.pkg, net), c.nets[net as usize].layers.clone(), c.nets[net as usize].bbox);
        self.part = None;
        self.picked = Some(Picked { which, object: None, net: Some(net), meshes });
        // It may be on hidden layers only.
        let seen = self.on_screen();
        if !on.iter().any(|i| seen.contains(i)) && !self.multi {
            self.set_xray(true);
        }
        if look {
            self.look_at(&b);
        }
    }

    pub fn panes_changed(&mut self) {
        if self.multi && self.doc().is_none_or(|d| d.panes.is_empty()) {
            return self.set_multi(false);
        }
        self.pane = None;
        self.picked = None;
        self.measured.clear();
        if self.whole {
            self.fit = 3;
        }
    }

    fn enter(&mut self, tab: Tab) {
        if self.tab == tab {
            return;
        }
        match tab {
            Tab::Compare => {
                if self.which == 1 {
                    self.move_camera(true);
                }
                if let Some(i) = self.pair_in_view(false) {
                    self.pair = i;
                }
                self.entered = Some(self.pair);
            }
            Tab::View => {
                if self.which == 1 {
                    self.move_camera(false);
                }
                // Follow a layer chosen meanwhile, else leave the visible layers alone.
                let layer = self.compared.as_ref().and_then(|c| c.c.layers.get(self.pair));
                let layer = layer.and_then(|l| if self.which == 0 { l.old } else { l.new });
                if let (true, Some(i)) = (self.entered != Some(self.pair), layer) {
                    self.set_multi(false);
                    if let Some(d) = self.doc_mut() {
                        d.active = Some(i);
                    }
                }
            }
        }
        self.tab = tab;
        self.measured.clear();
        // The panels differ in width, so a fitted board has to be fitted again.
        if self.whole {
            self.fit = 3;
        }
    }

    /// Select a part and bring it into view.
    pub fn show_part(&mut self, name: &str) {
        self.part = Some(name.to_string());
        self.picked = None;
        let Some(b) = self.doc().and_then(|d| d.parts.find(name)).and_then(|r| r.bbox()) else { return };
        let view = self.panes().first().map_or(self.canvas, |p| p.1);
        let (seen, big) = (self.screen_box(view, &b), view.shrink(30.0));
        if !big.contains_rect(seen) || seen.width().max(seen.height()) < 14.0 {
            // Some surroundings help to recognise the place.
            let r = (b.max[0] as i64 - b.min[0] as i64).max(b.max[1] as i64 - b.min[1] as i64).max(1_000_000) as i32;
            let mut w = b;
            for i in 0..2 {
                w.min[i] = w.min[i].saturating_sub(r.saturating_mul(2));
                w.max[i] = w.max[i].saturating_add(r.saturating_mul(2));
            }
            self.look_at(&w);
        }
    }

    fn review_key(&self) -> String {
        let one = |d: &Option<Doc>| {
            d.as_ref().map_or(String::new(), |d| {
                let v: Vec<String> = d.paths.iter().map(|p| p.display().to_string()).collect();
                format!("{} [{}]", v.join(";"), d.set)
            })
        };
        format!("{} -> {}", one(&self.docs[0]), one(&self.docs[1]))
    }

    fn change_key(&self, x: &Change) -> String {
        let l = x.layer.and_then(|l| self.compared.as_ref().map(|c| c.c.layers[l].role.label()));
        // The place tells equal looking changes apart and survives a small shift.
        let at = x.at.first().map(|b| {
            let q = b.min_mm();
            (q.x.round() as i64, q.y.round() as i64)
        });
        format!("{:?} {} {} {at:?}", x.topic, l.unwrap_or_default(), x.title)
    }

    pub fn decision(&self, x: &Change) -> Decision {
        self.prefs
            .reviews
            .get(&self.review_key())
            .and_then(|r| r.get(&self.change_key(x)))
            .map(|(accepted, note)| Decision { accepted: *accepted, note: note.clone() })
            .unwrap_or_default()
    }

    pub fn decide(&mut self, index: usize, d: Decision) {
        let Some(x) = self.compared.as_ref().map(|c| &c.c.changes[index]) else { return };
        let (review, key) = (self.review_key(), self.change_key(x));
        let r = self.prefs.reviews.entry(review).or_default();
        if d == Decision::default() {
            r.remove(&key);
        } else {
            r.insert(key, (d.accepted, d.note));
        }
    }

    /// Changes that pass the filters above the list.
    pub fn listed(&self) -> Vec<usize> {
        let Some(c) = &self.compared else { return Vec::new() };
        (0..c.c.changes.len())
            .filter(|i| {
                let x = &c.c.changes[*i];
                let level = match x.level {
                    Level::Blocking => 0,
                    Level::Review => 1,
                    Level::Info => 2,
                };
                self.levels[level] && (!self.this_layer_only || x.layer == Some(self.pair))
            })
            .collect()
    }

    /// Select a change and look at it.
    pub fn go_to(&mut self, index: usize) {
        let Some(x) = self.compared.as_ref().map(|c| c.c.changes[index].clone()) else { return };
        self.change = Some(index);
        self.scroll_to_change = true;
        if let Some(l) = x.layer {
            self.pair = l;
        }
        if x.topic == Topic::Drills {
            self.holes = true;
        }
        let mut b = BBox::EMPTY;
        x.at.iter().for_each(|a| b.join(a));
        if b.is_empty() {
            self.fit = 3;
        } else {
            self.look_at(&b);
        }
    }

    pub fn look_at(&mut self, b: &BBox) {
        let c = fab_diff::align::centre(b);
        let s = b.size_mm();
        let view = self.panes().first().map_or(self.canvas, |p| p.1);
        let mut w = view.width() as f64;
        if self.tab == Tab::Compare && self.mode == Mode::SideBySide {
            w /= 2.0;
        }
        let h = view.height() as f64;
        self.camera.centre = [c.x as f64, c.y as f64];
        // Leave a margin, and do not magnify a speck beyond recognition.
        let fit = (w / (s[0] * 1.12).max(3.0)).min(h / (s[1] * 1.12).max(3.0));
        self.camera.zoom = fit.max(0.01);
        self.whole = false;
    }

    fn step_change(&mut self, by: isize) {
        let list = self.listed();
        if list.is_empty() {
            return;
        }
        let n = list.len() as isize;
        let at = match self.change.and_then(|c| list.iter().position(|i| *i == c)) {
            Some(i) => (i as isize + by).rem_euclid(n),
            None if by > 0 => 0,
            None => n - 1,
        };
        self.go_to(list[at as usize]);
    }

    fn step_layer(&mut self, by: isize) {
        if self.tab == Tab::Compare {
            if let Some(n) = self.compared.as_ref().map(|c| c.c.layers.len()).filter(|n| *n > 0) {
                self.pair = (self.pair as isize + by).rem_euclid(n as isize) as usize;
            }
        } else if let Some(d) = self.doc_mut() {
            let v = d.layers();
            if v.is_empty() {
                return;
            }
            let at = d.active.and_then(|a| v.iter().position(|i| *i == a));
            let next = at.map_or(0, |i| (i as isize + by).rem_euclid(v.len() as isize) as usize);
            d.active = Some(v[next]);
        }
    }

    pub fn enabled(&self, a: Action) -> bool {
        let both = self.docs.iter().all(Option::is_some);
        match a {
            AddFiles | Fit | ZoomIn | ZoomOut | Flip | Measure | LayersTop | LayersBottom
            | LayersCopper | LayersDrills | LayersAll | Parts | Placement => self.doc().is_some(),
            LayerUp | LayerDown => self.doc().is_some() && !(self.multi && self.tab == Tab::View),
            Multiview => self.doc().is_some_and(|d| d.layers().len() > 1),
            Xray => self.doc().is_some_and(|d| d.layers().iter().any(|i| d.pkg.layers[*i].role.is_copper())),
            ShowOther | Swap | TabCompare => both || a == TabCompare,
            Differences | Swipe | SideBySide | Blink | Holes | NextChange | PreviousChange
            | ExportReport => self.compared.is_some(),
            Accept | Reject => self.change.is_some(),
            _ => true,
        }
    }

    pub fn run(&mut self, a: Action, ctx: &egui::Context) {
        if !self.enabled(a) {
            return;
        }
        let dialog = |title: &str| {
            rfd::FileDialog::new().set_title(title).add_filter(
                "Manufacturing files",
                &["zip", "gbr", "ger", "drl", "xln", "exc", "nc", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "gm1", "gbrjob", "art", "txt", "csv", "xls", "xlsx", "mnt", "mnb", "pos"],
            ).add_filter("All files", &["*"])
        };
        match a {
            Open => {
                if let Some(f) = dialog("Open a package").pick_files() {
                    self.load(0, f, ctx);
                }
            }
            OpenChanged => {
                if let Some(f) = dialog("Open the changed package").pick_files() {
                    self.load(1, f, ctx);
                }
            }
            OpenFolder | OpenChangedFolder => {
                if let Some(f) = rfd::FileDialog::new().set_title("Open a folder").pick_folder() {
                    self.load((a == OpenChangedFolder) as usize, vec![f], ctx);
                }
            }
            AddFiles => {
                if let (Some(d), Some(f)) = (self.doc(), dialog("Add files").pick_files()) {
                    let mut paths = d.paths.clone();
                    paths.extend(f);
                    self.load(self.which, paths, ctx);
                }
            }
            Swap => {
                self.set_multi(false);
                self.docs.swap(0, 1);
                self.picked = None;
                self.fit = 3;
                self.placement = 0;
                self.compare_again();
            }
            ShowOther => {
                let multi = std::mem::take(&mut self.multi);
                if let Some(d) = self.doc_mut().filter(|_| multi) {
                    d.active = d.before.take();
                }
                if self.tab == Tab::View {
                    self.move_camera(self.which == 1);
                }
                // Keep showing the same kinds of layers.
                let kinds = |d: &Doc| -> (Vec<Role>, Option<Role>) {
                    let role = |i: usize| d.pkg.layers[i].role.clone();
                    (d.layers().into_iter().filter(|i| d.visible[*i]).map(role).collect(), d.active.map(role))
                };
                let seen = self.doc().map(kinds);
                let panes: Vec<Role> =
                    self.doc().map_or(vec![], |d| d.panes.iter().map(|i| d.pkg.layers[*i].role.clone()).collect());
                let own: Vec<(Role, f32)> = self.doc().map_or(vec![], |d| {
                    d.layers().into_iter().filter_map(|i| Some((d.pkg.layers[i].role.clone(), d.transparency[i]?))).collect()
                });
                self.which = 1 - self.which;
                if let (Some((v, active)), Some(d)) = (seen, self.doc_mut()) {
                    d.show_only(|r| v.contains(r) || r.is_drill() && v.iter().any(Role::is_drill));
                    for i in d.layers() {
                        let role = &d.pkg.layers[i].role;
                        d.transparency[i] = own.iter().find(|o| o.0 == *role).map(|o| o.1);
                    }
                    d.active = active.and_then(|a| d.layers().into_iter().find(|i| d.pkg.layers[*i].role == a));
                }
                if let Some(d) = self.doc_mut() {
                    d.panes = d.layers();
                    let pkg = d.pkg.clone();
                    d.panes.retain(|i| panes.contains(&pkg.layers[*i].role));
                }
                self.picked = None;
                self.measured.clear();
                if self.whole {
                    self.fit = 3;
                }
                self.set_multi(multi);
            }
            Fit => self.fit = 3,
            ZoomIn => {
                self.whole = false;
                self.camera.zoom = (self.camera.zoom * 1.5).min(crate::canvas::MAX_ZOOM)
            }
            ZoomOut => {
                self.whole = false;
                self.camera.zoom = (self.camera.zoom / 1.5).max(crate::canvas::MIN_ZOOM)
            }
            Flip => self.camera.flip = !self.camera.flip,
            Measure => {
                self.measuring = !self.measuring;
                self.measured.clear();
            }
            LayersTop | LayersBottom | LayersCopper | LayersDrills | LayersAll => {
                self.set_multi(false);
                self.picked = None;
                if let Some(d) = self.doc_mut() {
                    d.active = None;
                    d.panes.clear();
                    d.forget_eyes();
                    d.show_only(|r| match a {
                        LayersTop => *r == Role::Outline || r.is_drill() || r.side() == Some(Side::Top),
                        LayersBottom => *r == Role::Outline || r.is_drill() || r.side() == Some(Side::Bottom),
                        LayersCopper => *r == Role::Outline || r.is_copper(),
                        LayersDrills => matches!(r, Role::Outline | Role::Rout) || r.is_drill(),
                        _ => true,
                    });
                }
                self.enter(Tab::View);
            }
            Parts => {
                self.prefs.parts = !self.prefs.parts || self.tab != Tab::View;
                self.scroll_to_part = true;
                self.enter(Tab::View);
                if self.whole {
                    self.fit = 3;
                }
            }
            Placement => self.prefs.markers = !self.prefs.markers,
            Multiview => {
                let on = !self.multi || self.tab != Tab::View;
                self.enter(Tab::View);
                self.set_multi(on);
            }
            Xray => {
                let on = !self.xray || self.tab != Tab::View;
                self.enter(Tab::View);
                self.set_xray(on);
            }
            LayerUp => self.step_layer(-1),
            LayerDown => self.step_layer(1),
            TabView => self.enter(Tab::View),
            TabCompare => self.enter(Tab::Compare),
            Differences => self.mode = Mode::Differences,
            Swipe => self.mode = Mode::Swipe,
            SideBySide => self.mode = Mode::SideBySide,
            Blink => self.mode = Mode::Blink,
            Holes => self.holes = !self.holes,
            NextChange => self.step_change(1),
            PreviousChange => self.step_change(-1),
            Accept | Reject => {
                if let (Some(i), Some(c)) = (self.change, &self.compared) {
                    let mut d = self.decision(&c.c.changes[i]);
                    let want = Some(a == Accept);
                    if d.accepted == want {
                        d.accepted = None; // Same key again takes it back.
                        self.decide(i, d);
                    } else {
                        d.accepted = want;
                        self.decide(i, d);
                        self.step_change(1);
                    }
                }
            }
            ExportReport => {
                let file = rfd::FileDialog::new()
                    .set_title("Save the report")
                    .set_file_name("comparison.html")
                    .add_filter("Web page", &["html"])
                    .save_file();
                if let Some(f) = file {
                    self.export(&f);
                }
            }
            Units => self.prefs.mils = !self.prefs.mils,
            Theme => {
                self.prefs.dark = !self.prefs.dark;
                theme::apply(ctx, self.prefs.dark);
            }
            Compact => self.prefs.compact = !self.prefs.compact,
            Search => {
                self.search = if self.search.is_some() { None } else { Some(Default::default()) }
            }
            Cancel => {
                if self.search.take().is_none() {
                    if !self.measured.is_empty() {
                        self.measured.clear();
                    } else if self.measuring {
                        self.measuring = false;
                    } else if self.multi && self.tab == Tab::View && self.picked.is_none() && self.part.is_none() {
                        self.set_multi(false);
                    } else {
                        if let (false, Some(d)) = (self.multi, self.doc_mut()) {
                            d.panes.clear();
                        }
                        self.picked = None;
                        self.part = None;
                        self.change = None;
                    }
                }
            }
        }
    }

    pub fn export(&mut self, path: &std::path::Path) {
        let (Some(c), [Some(a), Some(b)]) = (&self.compared, &self.docs) else { return };
        let page = fab_diff::report::html(
            &c.c,
            (&a.pkg, &a.set),
            (&b.pkg, &b.set),
            &|x| self.decision(x),
        );
        self.message = Some(match std::fs::write(path, page) {
            Ok(()) => (format!("Report saved to {}", path.display()), false),
            Err(e) => (format!("The report could not be saved: {e}"), true),
        });
    }

    fn keys(&mut self, ctx: &egui::Context) {
        self.keyboard.refresh();
        ctx.input_mut(|i| self.keyboard.place(i));
        let typing = ctx.egui_wants_keyboard_input();
        for a in Action::ALL {
            // Longer combinations first is not needed: modifiers are matched below.
            if typing && !matches!(a, Search | Cancel) {
                continue;
            }
            if a == Open && ctx.input(|i| i.modifiers.shift) {
                continue;
            }
            if ctx.input_mut(|i| a.pressed(i)) {
                self.run(a, ctx);
            }
        }
    }

    fn dropped(&mut self, ctx: &egui::Context) {
        let files: Vec<PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !files.is_empty() {
            // The second package dropped is the one to compare with.
            let which = if self.tab == Tab::Compare && self.docs[0].is_some() || self.docs[0].is_some() && self.docs[1].is_none() { 1 } else { 0 };
            // Loose tables belong to the package that is open.
            let table = |p: &PathBuf| {
                let e = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
                matches!(e.as_str(), "csv" | "xls" | "xlsx" | "mnt" | "mnb" | "pos")
            };
            let to = if self.tab == Tab::Compare && self.docs[1].is_some() { 1 } else { self.which };
            if let Some(d) = self.docs[to].as_ref().filter(|d| files.iter().all(table) && !d.pkg.layers.is_empty()) {
                let mut paths = d.paths.clone();
                paths.extend(files);
                return self.load(to, paths, ctx);
            }
            self.load(which, files, ctx);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(feature = "script")]
        crate::script::step(self, &ctx);
        self.poll(&ctx);
        self.dropped(&ctx);
        self.keys(&ctx);
        crate::toolbar::show(self, ui);
        crate::panels::status(self, ui);
        match self.tab {
            Tab::View => {
                crate::parts::table(self, ui);
                crate::panels::view(self, ui)
            }
            Tab::Compare => crate::panels::compare(self, ui),
        }
        crate::canvas::show(self, ui);
        crate::toolbar::search(self, &ctx);
        crate::panels::message(self, &ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "prefs", &self.prefs);
    }

    #[cfg(feature = "script")]
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        self.script.feed(input);
    }
}

#[cfg(feature = "script")]
impl App {
    pub fn script(&mut self) -> &mut crate::script::Script {
        &mut self.script
    }
}
