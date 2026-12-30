//! Works out what a file is. Content decides the format; attributes, then the job file, then
//! names decide which board layer it holds.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Top,
    Bottom,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Top => "Top",
            Side::Bottom => "Bottom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    Copper(Side),
    /// Copper layer number counted from the top, so the first inner layer is 2.
    Inner(u32),
    Mask(Side),
    Paste(Side),
    Silk(Side),
    Outline,
    Drill {
        /// None when the file does not say.
        plated: Option<bool>,
        /// First and last copper layer, when known.
        span: Option<(u32, u32)>,
    },
    /// Milling and board-break features.
    Rout,
    /// Documentation such as drill maps and assembly drawings.
    Drawing,
    Unknown,
}

impl Role {
    pub fn label(&self) -> String {
        match self {
            Role::Copper(s) => format!("{} copper", s.label()),
            Role::Inner(n) => format!("Inner copper L{n}"),
            Role::Mask(s) => format!("{} solder mask", s.label()),
            Role::Paste(s) => format!("{} paste", s.label()),
            Role::Silk(s) => format!("{} silkscreen", s.label()),
            Role::Outline => "Board outline".into(),
            Role::Drill { plated, span } => {
                let mut t = match plated {
                    Some(true) => "Plated drill".to_string(),
                    Some(false) => "Non-plated drill".to_string(),
                    None => "Drill".to_string(),
                };
                if let Some((a, b)) = span {
                    t += &format!(" L{a}–L{b}");
                }
                t
            }
            Role::Rout => "Milling".into(),
            Role::Drawing => "Drawing".into(),
            Role::Unknown => "Unrecognised layer".into(),
        }
    }
    pub fn is_copper(&self) -> bool {
        matches!(self, Role::Copper(_) | Role::Inner(_))
    }
    pub fn is_drill(&self) -> bool {
        matches!(self, Role::Drill { .. })
    }
    pub fn side(&self) -> Option<Side> {
        match self {
            Role::Copper(s) | Role::Mask(s) | Role::Paste(s) | Role::Silk(s) => Some(*s),
            _ => None,
        }
    }
    /// Position in the layer list, top of the board first.
    pub fn order(&self) -> (u32, u32) {
        use Side::*;
        match self {
            Role::Outline => (0, 0),
            Role::Paste(Top) => (1, 0),
            Role::Silk(Top) => (2, 0),
            Role::Mask(Top) => (3, 0),
            Role::Copper(Top) => (4, 0),
            Role::Inner(n) => (5, *n),
            Role::Copper(Bottom) => (6, 0),
            Role::Mask(Bottom) => (7, 0),
            Role::Silk(Bottom) => (8, 0),
            Role::Paste(Bottom) => (9, 0),
            Role::Drill { span, .. } => (10, span.map_or(0, |s| s.0 * 100 + s.1)),
            Role::Rout => (11, 0),
            Role::Drawing => (12, 0),
            Role::Unknown => (13, 0),
        }
    }
}

pub fn looks_like_gerber(text: &str) -> bool {
    let head: String = text.chars().take(20_000).collect();
    let coords = || head.contains("D01*") || head.contains("D02*") || head.contains("D03*");
    head.contains("%FS")
        || head.contains("%MO")
        || head.contains("%ADD")
        || (head.trim_start().starts_with("G04") && coords())
}

pub fn looks_like_excellon(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first: Vec<&str> = lines.by_ref().take(60).collect();
    if !first.iter().take(12).any(|l| *l == "M48" || *l == "%") {
        return false;
    }
    first.iter().any(|l| {
        let b = l.as_bytes();
        b.len() > 2 && b[0] == b'T' && b[1].is_ascii_digit() && l.contains('C')
    })
}

/// The value of `TF.FileFunction`, written either as a command or inside a comment.
pub fn file_function(text: &str) -> Option<String> {
    let i = text.find("TF.FileFunction,")? + "TF.FileFunction,".len();
    let rest = &text[i..];
    let end = rest.find(['*', '\n', '\r']).unwrap_or(rest.len());
    Some(rest[..end].trim().to_string())
}

/// Role from an X2 / job file function such as `Copper,L1,Top`.
pub fn role_from_function(f: &str) -> Option<Role> {
    let parts: Vec<&str> = f.split(',').map(str::trim).collect();
    let side = parts.iter().find_map(|q| match *q {
        "Top" => Some(Side::Top),
        "Bot" => Some(Side::Bottom),
        _ => None,
    });
    let num = |i: usize| {
        parts
            .get(i)
            .and_then(|s| s.trim_start_matches('L').parse::<u32>().ok())
    };
    Some(match (parts[0], side) {
        ("Copper", Some(s)) => Role::Copper(s),
        ("Copper", None) => Role::Inner(num(1)?),
        ("Soldermask" | "SolderMask", Some(s)) => Role::Mask(s),
        ("Paste" | "SolderPaste", Some(s)) => Role::Paste(s),
        ("Legend", Some(s)) => Role::Silk(s),
        ("Profile", _) => Role::Outline,
        ("Plated" | "NonPlated", _) => Role::Drill {
            plated: Some(parts[0] == "Plated"),
            span: num(1).zip(num(2)),
        },
        ("Vcut" | "Depthrout", _) => Role::Rout,
        (
            "Drillmap" | "FabricationDrawing" | "Vcutmap" | "AssemblyDrawing" | "ArrayDrawing"
            | "OtherDrawing" | "Component" | "Other",
            _,
        ) => Role::Drawing,
        // Real layers without a place in the list. Their names mention a side, which must not
        // turn them into copper.
        (
            "Glue" | "Carbonmask" | "Goldmask" | "Heatsinkmask" | "Peelablemask" | "Silvermask"
            | "Tinmask" | "Viafill" | "Viacover" | "Viatenting" | "Pads",
            _,
        ) => Role::Unknown,
        _ => return None,
    })
}

fn number_after(token: &str, prefixes: &[&str]) -> Option<u32> {
    prefixes
        .iter()
        .find_map(|q| token.strip_prefix(q)?.parse().ok())
}

/// Layer pair in names like `vrtani-1+14` or `drill-TOP-IN1`. Such names count inner layers,
/// so 1 is the first inner layer, which is copper layer 2.
fn span_from_name(stem: &str) -> Option<(u32, u32)> {
    let (a, b) = stem
        .rsplit_once('+')
        .or_else(|| stem.rsplit_once("-in").filter(|s| s.0.ends_with("top")))?;
    let start = a.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
    let first = if a.ends_with("top") { 0 } else { a[start..].parse().ok()? };
    let last: u32 = b.trim_start_matches("in").parse().ok()?;
    (first < last && last < 63).then_some((first + 1, last + 1))
}

/// Side named by one word of a file name. Some programs write it together with the layer, as in
/// `TopMask` or `Gerber_BottomSilkscreenLayer`.
fn side_from_word(t: &str) -> Option<Side> {
    const LAYER: [&str; 14] = [
        "copper", "mask", "soldermask", "resist", "solder", "paste", "solderpaste", "pastemask",
        "stencil", "silk", "silkscreen", "overlay", "legend", "",
    ];
    let t = t.strip_suffix("layer").unwrap_or(t);
    [("top", Side::Top), ("bottom", Side::Bottom), ("bot", Side::Bottom)].into_iter().find_map(|(w, s)| {
        let rest = t.strip_prefix(w).or_else(|| t.strip_suffix(w))?;
        LAYER.contains(&rest).then_some(s)
    })
}

/// Inner layer named by one word: `in1` is the first inner layer, `L02` the second copper layer.
fn inner_from_word(t: &str) -> Option<Role> {
    if let Some(n) = number_after(t, &["innerlayer", "inner", "in"]).filter(|n| (1..63).contains(n)) {
        return Some(Role::Inner(n + 1));
    }
    number_after(t, &["layer", "l"]).filter(|n| (2..64).contains(n)).map(Role::Inner)
}

/// Role from the file name alone. `excellon` files are always drills.
pub fn role_from_name(path: &str, excellon: bool) -> Role {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
    let tokens: Vec<&str> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let has = |words: &[&str]| tokens.iter().any(|t| words.contains(t));
    let part = |words: &[&str]| words.iter().any(|w| stem.contains(w));

    let nonplated = part(&["npth", "nonplated", "non-plated", "non_plated", "unplated"]);
    let plated = !nonplated && (has(&["pth", "plated"]) || ext == "pth");
    let plating = if nonplated { Some(false) } else { plated.then_some(true) };
    if excellon {
        return Role::Drill { plated: plating, span: None };
    }

    // Extensions with one accepted meaning.
    use Side::*;
    match ext {
        "gtl" | "cmp" | "top" => return Role::Copper(Top),
        "gbl" | "sol" | "bot" => return Role::Copper(Bottom),
        "gts" | "stc" | "smt" => return Role::Mask(Top),
        "gbs" | "sts" | "smb" => return Role::Mask(Bottom),
        "gto" | "plc" | "plt" => return Role::Silk(Top),
        "gbo" | "pls" | "plb" => return Role::Silk(Bottom),
        "gtp" | "crc" | "tcr" => return Role::Paste(Top),
        "gbp" | "crs" | "bcr" => return Role::Paste(Bottom),
        "gko" | "gm1" | "gml" | "dim" | "oln" => return Role::Outline,
        "mill" | "mil" => return Role::Rout,
        _ => {}
    }
    // KiCad and Altium number inner layers from 1; Eagle uses the board layer number.
    if let Some(n) = number_after(ext, &["gp", "g"]).filter(|n| (1..=62).contains(n)) {
        return Role::Inner(n + 1);
    }
    if let Some(n) = number_after(ext, &["in", "ly"]) {
        return Role::Inner(n);
    }
    // OSH Park counts all copper layers: `.g2l` is the second one.
    if let Some(n) = ext.strip_suffix('l').and_then(|e| number_after(e, &["g"])).filter(|n| (2..=62).contains(n)) {
        return Role::Inner(n);
    }

    // Names. Czech/Slovak words are here because local manufacturers use them.
    if part(&["drl_map", "drillmap", "drill_map", "drill_drawing"]) {
        return Role::Drawing;
    }
    if part(&["drill", "vrtani", "vrtanie", "slots"]) || has(&["drl", "pth", "npth"]) {
        return Role::Drill { plated: plating, span: span_from_name(stem) };
    }
    if part(&["freza", "mustky", "vcut", "v-cut", "milling"]) || has(&["rout", "route", "mill"]) {
        return Role::Rout;
    }
    if has(&["fab", "asy", "assy", "assembly", "courtyard", "crtyd"]) {
        return Role::Drawing;
    }
    if part(&["adhes"]) || tokens.last() == Some(&"glue") {
        return Role::Unknown;
    }
    if part(&["outline", "border", "edge_cuts", "edge.cuts", "profile"]) {
        return Role::Outline;
    }
    match tokens.last().copied().unwrap_or("") {
        "smt" => return Role::Mask(Top),
        "smb" => return Role::Mask(Bottom),
        "spt" => return Role::Paste(Top),
        "spb" => return Role::Paste(Bottom),
        "sst" => return Role::Silk(Top),
        "ssb" => return Role::Silk(Bottom),
        _ => {}
    }
    // KiCad ends with the layer: `front_panel-B_Cu` is the bottom of a board called front panel.
    // A letter after "rev" is not a side.
    let letter = |i: usize| {
        let revision = i > 0 && ["rev", "revision", "ver", "version", "v", "r", "issue"].contains(&tokens[i - 1]);
        match tokens[i] {
            "f" if !revision => Some(Top),
            "b" if !revision => Some(Bottom),
            _ => None,
        }
    };
    let layer = |t: &&str| ["cu", "mask", "paste", "silks", "silkscreen"].contains(t);
    if let Some(i) = tokens.iter().rposition(layer).and_then(|i| i.checked_sub(1)) {
        if let Some(n) = number_after(tokens[i], &["in"]).filter(|n| (1..63).contains(n)) {
            return Role::Inner(n + 1);
        }
        if let Some(s) = letter(i) {
            return match tokens[i + 1] {
                "cu" => Role::Copper(s),
                "mask" => Role::Mask(s),
                "paste" => Role::Paste(s),
                _ => Role::Silk(s),
            };
        }
    }
    // Otherwise words say more than a lone letter, and an inner layer more than the name of a front
    // panel: `front_panel_L3`.
    let order = || (0..tokens.len()).rev();
    let word = |i: usize| match tokens[i] {
        "front" => Some(Top),
        "back" => Some(Bottom),
        _ => None,
    };
    let panel = |i: &usize| tokens.get(i + 1) == Some(&"panel");
    let side = order().find_map(|i| side_from_word(tokens[i])).or_else(|| order().filter(|i| !panel(i)).find_map(word));
    if side.is_none() && let Some(r) = order().find_map(|i| inner_from_word(tokens[i])) {
        return r;
    }
    if let Some(s) = side.or_else(|| order().find_map(word)).or_else(|| order().find_map(letter)) {
        let paste_mask = part(&["pastemask", "paste_mask", "paste-mask", "paste mask"]);
        if part(&["mask", "resist"]) && !paste_mask {
            return Role::Mask(s);
        }
        if part(&["paste", "stencil", "cream"]) {
            return Role::Paste(s);
        }
        // Altium calls the mask "Top Solder".
        if tokens.iter().any(|t| t.ends_with("solder")) {
            return Role::Mask(s);
        }
        if part(&["silk", "legend", "overlay"]) {
            return Role::Silk(s);
        }
        return Role::Copper(s);
    }
    Role::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        use Side::*;
        for (n, want) in [
            ("a/Sensor Board v1.3.smt", Role::Mask(Top)),
            ("Sensor Board v1.3.in3", Role::Inner(3)),
            ("in1.gbr", Role::Inner(2)),
            ("L02.art", Role::Inner(2)),
            ("board-In2_Cu.g2", Role::Inner(3)),
            ("Paste_bot.gbr", Role::Paste(Bottom)),
            ("TOP.gbr", Role::Copper(Top)),
            ("SMB.gbr", Role::Mask(Bottom)),
            ("asy_top.art", Role::Drawing),
            ("FREZA.gbr", Role::Rout),
            ("Border.gbr", Role::Outline),
            ("Radio_WB002_bottom_layer.grb", Role::Copper(Bottom)),
            ("x-F_Mask.gbr", Role::Mask(Top)),
            ("front_panel-B_Cu.gbr", Role::Copper(Bottom)),
            ("front_panel-In1_Cu.gbr", Role::Inner(2)),
            ("board_top_rev_b.gbr", Role::Copper(Top)),
            ("board_top_b.gbr", Role::Copper(Top)),
            ("board_top_rev_b_copper.gbr", Role::Copper(Top)),
            ("board_rev_b-B_Mask.gbr", Role::Mask(Bottom)),
            ("board_in1_rev_b.gbr", Role::Inner(2)),
            ("board_b.gbr", Role::Copper(Bottom)),
            ("x-F_Adhesive.gbr", Role::Unknown),
            ("x-F_CrtYd.gbr", Role::Drawing),
            ("TopMask.gbr", Role::Mask(Top)),
            ("Top Solder.gbr", Role::Mask(Top)),
            ("Gerber_BottomPasteMaskLayer.gbr", Role::Paste(Bottom)),
            ("SilkTop.gbr", Role::Silk(Top)),
            ("Gerber_InnerLayer2.gbr", Role::Inner(3)),
            ("Laptop.gbr", Role::Unknown),
            // Revisions, layer numbers and names of boards are not the side.
            ("board_bottom_rev_f.gbr", Role::Copper(Bottom)),
            ("board-F_Mask_rev_b.gbr", Role::Mask(Top)),
            ("board_rev_b.gbr", Role::Unknown),
            ("board_rev_b_L2.gbr", Role::Inner(2)),
            ("board_L2_b.gbr", Role::Inner(2)),
            ("bottom_L4.gbr", Role::Copper(Bottom)),
            ("top_copper_back_panel.gbr", Role::Copper(Top)),
            ("front_panel_bottom.gbr", Role::Copper(Bottom)),
            ("front_panel_inner1.gbr", Role::Inner(2)),
            ("back_panel_L3.gbr", Role::Inner(3)),
            ("back_copper_L4.gbr", Role::Copper(Bottom)),
            ("front_panel.gbr", Role::Copper(Top)),
            ("soldering_station_top.gbr", Role::Copper(Top)),
            ("glue_gun_top.gbr", Role::Copper(Top)),
            ("toothpaste-F_Mask.gbr", Role::Mask(Top)),
            ("x.G2L", Role::Inner(2)),
        ] {
            assert_eq!(role_from_name(n, false), want, "{n}");
        }
        for (n, span) in [
            ("vrtani-1+14.gbr", Some((2, 15))),
            ("vrtani-TOP-IN1.gbr", Some((1, 2))),
            ("vrtani-THRUHOLE.gbr", None),
        ] {
            assert_eq!(role_from_name(n, false), Role::Drill { plated: None, span }, "{n}");
        }
        assert_eq!(
            role_from_name("PTH_slots.gbr", false),
            Role::Drill { plated: Some(true), span: None }
        );
        assert_eq!(
            role_from_name("b-NPTH.drl", true),
            Role::Drill { plated: Some(false), span: None }
        );
    }

    #[test]
    fn functions() {
        assert_eq!(role_from_function("Copper,L3,Inr"), Some(Role::Inner(3)));
        assert_eq!(role_from_function("SolderMask,Top"), Some(Role::Mask(Side::Top)));
        assert_eq!(role_from_function("Glue,Top"), Some(Role::Unknown));
        assert_eq!(role_from_function("Other,User"), Some(Role::Drawing));
        assert_eq!(
            role_from_function("Plated,1,4,PTH"),
            Some(Role::Drill { plated: Some(true), span: Some((1, 4)) })
        );
    }
}
