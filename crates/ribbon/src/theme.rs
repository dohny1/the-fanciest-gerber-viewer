//! Colors, visuals and number formatting.

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

pub const ACCENT: Color32 = Color32::from_rgb(72, 146, 220);
pub const RED: Color32 = Color32::from_rgb(214, 72, 72);
pub const GREEN: Color32 = Color32::from_rgb(86, 170, 112);
pub const WARN: Color32 = Color32::from_rgb(212, 160, 64);

#[derive(Clone, Copy)]
pub struct Palette {
    /// Background of drawings.
    pub canvas: Color32,
    pub grid: Color32,
    pub grid_strong: Color32,
    pub axis_text: Color32,
    pub card: Color32,
    pub card_stroke: Color32,
    pub muted: Color32,
    /// Command bar background (slightly lifted from the panels).
    pub bar: Color32,
    /// Hover fill for flat buttons.
    pub hover: Color32,
    /// Icons and labels on flat buttons.
    pub icon: Color32,
    dark: bool,
}

/// Color families for the key part of icons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hue {
    Blue,
    Teal,
    Green,
    Amber,
    Copper,
    Red,
    Violet,
}

impl Palette {
    /// Color of an icon's key part. All have a similar weight and at least 3:1 on the bar.
    pub fn tone(&self, hue: Hue) -> Color32 {
        let (dark, light) = match hue {
            Hue::Blue => ((92, 160, 236), (36, 108, 196)),
            Hue::Teal => ((70, 182, 180), (14, 132, 134)),
            Hue::Green => ((104, 186, 126), (44, 138, 74)),
            Hue::Amber => ((226, 178, 84), (184, 122, 10)),
            Hue::Copper => ((224, 138, 84), (190, 92, 36)),
            Hue::Red => ((228, 98, 90), (200, 56, 50)),
            Hue::Violet => ((166, 140, 232), (116, 84, 196)),
        };
        let (r, g, b) = if self.dark { dark } else { light };
        Color32::from_rgb(r, g, b)
    }

    /// Quieter, for small icons next to their label.
    pub fn small_tone(&self, hue: Hue) -> Color32 {
        self.tone(hue).lerp_to_gamma(self.icon, 0.25)
    }
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            canvas: Color32::from_rgb(20, 20, 22),
            grid: Color32::from_rgb(36, 36, 40),
            grid_strong: Color32::from_rgb(54, 54, 60),
            axis_text: Color32::from_rgb(150, 150, 158),
            card: Color32::from_rgb(38, 38, 41),
            card_stroke: Color32::from_rgb(52, 52, 57),
            muted: Color32::from_rgb(140, 140, 148),
            bar: Color32::from_rgb(40, 40, 43),
            hover: Color32::from_rgb(56, 56, 61),
            icon: Color32::from_rgb(208, 208, 214),
            dark,
        }
    } else {
        Palette {
            canvas: Color32::from_rgb(255, 255, 255),
            grid: Color32::from_rgb(234, 234, 237),
            grid_strong: Color32::from_rgb(208, 208, 214),
            axis_text: Color32::from_rgb(96, 96, 104),
            card: Color32::from_rgb(255, 255, 255),
            card_stroke: Color32::from_rgb(222, 222, 226),
            muted: Color32::from_rgb(112, 112, 120),
            bar: Color32::from_rgb(250, 250, 250),
            hover: Color32::from_rgb(232, 232, 235),
            icon: Color32::from_rgb(60, 60, 66),
            dark,
        }
    }
}

/// Show the program light or dark, whatever the system does.
///
/// egui keeps a style for each and changes over when the system does, so both are set.
pub fn apply(ctx: &egui::Context, dark: bool) {
    for t in [egui::Theme::Dark, egui::Theme::Light] {
        ctx.set_visuals_of(t, visuals(t == egui::Theme::Dark));
    }
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(7.0, 2.0);
        s.spacing.interact_size.y = 21.0;
    });
}

fn visuals(dark: bool) -> Visuals {
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    let pal = palette(dark);
    if dark {
        v.panel_fill = Color32::from_rgb(30, 30, 32);
        v.window_fill = Color32::from_rgb(38, 38, 41);
        v.extreme_bg_color = Color32::from_rgb(22, 22, 24);
        v.faint_bg_color = Color32::from_rgb(36, 36, 39);
        v.widgets.inactive.bg_fill = Color32::from_rgb(52, 52, 56);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(48, 48, 52);
        v.widgets.hovered.bg_fill = Color32::from_rgb(62, 62, 67);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(58, 58, 63);
        v.widgets.active.bg_fill = Color32::from_rgb(70, 70, 76);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(66, 66, 72);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.card_stroke);
    } else {
        v.panel_fill = Color32::from_rgb(243, 243, 243);
        v.window_fill = Color32::WHITE;
        v.extreme_bg_color = Color32::WHITE;
        v.faint_bg_color = Color32::from_rgb(238, 238, 240);
        // Also the box of a checkbox and the groove of a slider, on their own on a panel.
        v.widgets.inactive.bg_fill = Color32::from_rgb(210, 210, 215);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(234, 234, 237);
        v.widgets.hovered.bg_fill = Color32::from_rgb(196, 196, 202);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(224, 224, 228);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.card_stroke);
    }
    for w in [&mut v.widgets.hovered, &mut v.widgets.active] {
        w.bg_stroke = Stroke::NONE;
        w.expansion = 0.0;
    }
    v.selection.bg_fill = if dark {
        Color32::from_rgb(38, 79, 120)
    } else {
        Color32::from_rgb(204, 228, 247)
    };
    v.selection.stroke = Stroke::new(
        1.0,
        if dark {
            Color32::from_rgb(170, 205, 240)
        } else {
            Color32::from_rgb(0, 84, 160)
        },
    );
    v.hyperlink_color = ACCENT;
    v.window_corner_radius = CornerRadius::same(6);
    v.menu_corner_radius = CornerRadius::same(5);
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(4);
    }
    v.widgets.noninteractive.corner_radius = CornerRadius::same(4);
    v
}

/// "Nice" tick step (1-2-5 series) so that `span/step ≈ target`.
pub fn nice_step(span: f64, target: f64) -> f64 {
    if span <= 0.0 || !span.is_finite() {
        return 1.0;
    }
    let raw = span / target.max(1.0);
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    let m = if n < 1.5 {
        1.0
    } else if n < 3.5 {
        2.0
    } else if n < 7.5 {
        5.0
    } else {
        10.0
    };
    m * mag
}

/// Font family for headings: the interface font in semibold, where the system has one.
pub const STRONG: &str = "strong";

pub fn strong(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(STRONG.into()))
}

/// Use the platform UI font when available and add symbol fallbacks for icons.
pub fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    use std::sync::Arc;
    let mut fonts = FontDefinitions::default();
    let system = system_fonts();
    let mut add = |name: &str, data: Option<FontData>, families: &[FontFamily], first: bool| {
        let Some(data) = data else { return };
        fonts.font_data.insert(name.into(), Arc::new(data));
        for f in families {
            let v = fonts.families.entry(f.clone()).or_default();
            v.insert(if first { 0 } else { v.len() }, name.into());
        }
    };
    let (prop, mono) = (FontFamily::Proportional, FontFamily::Monospace);
    add("ui", system.ui, std::slice::from_ref(&prop), true);
    add("mono", system.mono, std::slice::from_ref(&mono), true);
    for (i, data) in system.symbols.into_iter().enumerate() {
        add(&format!("symbols {i}"), data, &[prop.clone(), mono.clone()], false);
    }
    // The same fallbacks as for everything else, so that no sign is missing in a heading.
    let mut v = fonts.families.get(&prop).cloned().unwrap_or_default();
    if let Some(data) = system.strong {
        fonts.font_data.insert(STRONG.into(), Arc::new(data));
        v.insert(0, STRONG.into());
    }
    fonts.families.insert(FontFamily::Name(STRONG.into()), v);
    ctx.set_fonts(fonts);
}

struct SystemFonts {
    ui: Option<egui::FontData>,
    strong: Option<egui::FontData>,
    mono: Option<egui::FontData>,
    symbols: Vec<Option<egui::FontData>>,
}

#[cfg(windows)]
fn system_fonts() -> SystemFonts {
    let dir = std::env::var("WINDIR")
        .map(|w| format!("{w}/Fonts"))
        .unwrap_or_else(|_| "C:/Windows/Fonts".into());
    let load = |f: &str| std::fs::read(format!("{dir}/{f}")).ok().map(egui::FontData::from_owned);
    SystemFonts {
        ui: load("segoeui.ttf"),
        strong: load("seguisb.ttf"),
        mono: load("CascadiaMono.ttf"),
        symbols: vec![load("seguisym.ttf"), load("seguiemj.ttf")],
    }
}

/// Whatever fontconfig has for the interface; without it, the fonts of egui stay.
#[cfg(not(any(windows, target_os = "macos")))]
fn system_fonts() -> SystemFonts {
    use egui::{FontData, FontTweak, epaint::text::VariationCoords};
    let find = |family: &str, weight: Option<(u32, f32)>| {
        let pattern = weight.map_or(family.to_string(), |w| format!("{family}:weight={}", w.0));
        let out = std::process::Command::new("fc-match").args(["-f", "%{index}|%{variable}|%{file}", &pattern]).output().ok()?;
        let out = String::from_utf8(out.stdout).ok()?;
        let mut parts = out.splitn(3, '|');
        let (index, variable, file) = (parts.next()?.parse::<u32>().ok()?, parts.next()? == "True", parts.next()?);
        let mut font = FontData::from_owned(std::fs::read(file).ok()?);
        // The upper half counts the named styles of a font that has all weights in one file.
        font.index = index & 0xFFFF;
        let Some((_, w)) = weight.filter(|_| variable || index > 0xFFFF) else { return Some(font) };
        Some(font.tweak(FontTweak { coords: VariationCoords::new([(b"wght", w)]), ..Default::default() }))
    };
    // Regular and semibold, as fontconfig counts and as fonts do.
    let (regular, semibold) = ((80, 400.0), (180, 600.0));
    SystemFonts {
        ui: find("system-ui", Some(regular)),
        strong: find("system-ui", Some(semibold)),
        mono: find("monospace", Some(regular)),
        // Many fonts for text have no arrows: → ▲ ▼ ⌀
        symbols: vec![find("sans-serif:charset=2192 25b2 25bc 2300", None)],
    }
}

/// San Francisco is one file with all weights and sizes in it.
#[cfg(target_os = "macos")]
fn system_fonts() -> SystemFonts {
    use egui::{FontData, FontTweak, epaint::text::VariationCoords};
    let load = |f: &str| std::fs::read(format!("/System/Library/Fonts/{f}")).ok();
    let sf = load("SFNS.ttf").map(|b| FontData::from_owned(b).font);
    // The cut for small text is wider and easier to read than the default, which is for titles.
    let cut = |weight: f32| {
        let coords = VariationCoords::new([(b"opsz", 17.0), (b"wght", weight)]);
        sf.clone().map(|f| FontData::from_blob(f, 0).tweak(FontTweak { coords, ..Default::default() }))
    };
    SystemFonts {
        ui: cut(400.0),
        strong: cut(600.0),
        mono: load("SFNSMono.ttf").map(FontData::from_owned),
        symbols: vec![load("Apple Symbols.ttf").map(FontData::from_owned)],
    }
}
