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
            | "OtherDrawing" | "Component",
            _,
        ) => Role::Drawing,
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
    if has(&["fab", "asy", "assy", "assembly", "courtyard"]) {
        return Role::Drawing;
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
    let side = if has(&["top", "f", "front"]) {
        Some(Top)
    } else if has(&["bot", "bottom", "b", "back"]) {
        Some(Bottom)
    } else {
        None
    };
    if let Some(s) = side {
        if part(&["mask", "resist"]) {
            return Role::Mask(s);
        }
        if part(&["paste", "stencil", "cream"]) {
            return Role::Paste(s);
        }
        if part(&["silk", "legend", "overlay"]) {
            return Role::Silk(s);
        }
        return Role::Copper(s);
    }
    for t in &tokens {
        // `in1` is the first inner layer, `L02` is the second copper layer.
        if let Some(n) = number_after(t, &["inner", "in"]).filter(|n| *n < 63) {
            return Role::Inner(n + 1);
        }
        if let Some(n) = number_after(t, &["layer", "l"]).filter(|n| (2..64).contains(n)) {
            return Role::Inner(n);
        }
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
        assert_eq!(
            role_from_function("Plated,1,4,PTH"),
            Some(Role::Drill { plated: Some(true), span: Some((1, 4)) })
        );
    }
}
