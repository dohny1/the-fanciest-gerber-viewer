//! Shortcut hints as printed on the user's keyboard, and shortcuts that work where they say.
//!
//! Letters follow the letter. Digits and brackets follow the place on the keyboard: a Czech
//! keyboard types `+` with the key marked 1, and has Ú and ) where others have [ and ].

use eframe::egui::{Event, InputState, Key};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cap {
    scan: u32,
    plain: Option<char>,
    shifted: Option<char>,
}

pub struct Keyboard {
    layout: usize,
    /// The keys in the places of [ and ], unless this layout needs them for something else.
    brackets: Option<[char; 2]>,
    plus: String,
    minus: String,
}

const OPEN: u32 = 0x1A;
const CLOSE: u32 = 0x1B;

impl Default for Keyboard {
    fn default() -> Self {
        Keyboard { layout: 0, brackets: Some(['[', ']']), plus: "+".into(), minus: "-".into() }
    }
}

impl Keyboard {
    /// Look up the active layout; cheap when it has not changed. Call once per frame.
    pub fn refresh(&mut self) {
        let layout = system::layout();
        if layout != 0 && layout != self.layout {
            *self = Self::from_caps(layout, &system::caps(layout));
        }
    }

    fn from_caps(layout: usize, caps: &[Cap]) -> Self {
        let digit_row = |scan: u32| (0x02..=0x0B).contains(&scan);
        let types = |c: char| caps.iter().any(|k| k.plain == Some(c) && !digit_row(k.scan));
        let at = |scan: u32| caps.iter().find(|k| k.scan == scan).and_then(|k| k.plain);
        let free = |c: &char| !"+-=".contains(*c) && !c.is_ascii_alphanumeric();
        let brackets = at(OPEN).filter(free).zip(at(CLOSE).filter(free));
        let upper = |c: char| c.to_uppercase().next().unwrap_or(c);
        let both = caps.iter().any(|k| k.plain == Some('=') && k.shifted == Some('+'));
        let plus = if types('+') || both { "+" } else if types('=') { "=" } else { "Num +" };
        Keyboard {
            layout,
            brackets: brackets.map(|(a, b)| [upper(a), upper(b)]),
            plus: plus.into(),
            minus: if types('-') { "-" } else { "Num -" }.into(),
        }
    }

    /// What to show for a shortcut written for a US keyboard. `[` and `]` need PageUp and
    /// PageDown as a second shortcut, for layouts without a usable key there.
    pub fn label(&self, key: &str) -> String {
        match (key, self.brackets) {
            ("[", Some([a, _])) => a.to_string(),
            ("]", Some([_, b])) => b.to_string(),
            ("[", None) => "PgUp".into(),
            ("]", None) => "PgDn".into(),
            ("+", _) => self.plus.clone(),
            ("-", _) => self.minus.clone(),
            _ => key.into(),
        }
    }

    /// Make digits and brackets follow their place. Call before looking for shortcuts.
    pub fn place(&self, i: &mut InputState) {
        for e in &mut i.events {
            let Event::Key { key, physical_key: Some(at), .. } = e else { continue };
            // The number pad without Num Lock.
            let moves = matches!(
                key,
                Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Insert | Key::Delete
                    | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
            );
            let digit = matches!(
                at,
                Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6
                    | Key::Num7 | Key::Num8 | Key::Num9
            );
            let bracket = self.brackets.is_some() && matches!(at, Key::OpenBracket | Key::CloseBracket);
            if digit && !moves || bracket {
                *key = *at;
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use super::Cap;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetKeyboardLayout(thread: u32) -> usize;
        fn MapVirtualKeyExW(code: u32, kind: u32, layout: usize) -> u32;
        fn ToUnicodeEx(vk: u32, scan: u32, state: *const u8, out: *mut u16, len: i32, flags: u32, layout: usize) -> i32;
    }

    pub fn layout() -> usize {
        // SAFETY: takes no pointers; 0 is the current thread, the one with the window.
        unsafe { GetKeyboardLayout(0) }
    }

    pub fn caps(layout: usize) -> Vec<Cap> {
        let typed = |scan: u32, shift: bool| {
            let mut state = [0u8; 256];
            if shift {
                state[0x10] = 0x80;
            }
            let mut out = [0u16; 8];
            // SAFETY: the buffers outlive the call and have the sizes it expects. Flag 4 leaves
            // the keyboard state alone, so a waiting accent is not lost.
            let n = unsafe {
                let vk = MapVirtualKeyExW(scan, 3, layout);
                ToUnicodeEx(vk, scan, state.as_ptr(), out.as_mut_ptr(), out.len() as i32, 4, layout)
            };
            // Negative for accents, which are in the buffer all the same.
            (n != 0).then(|| char::decode_utf16([out[0]]).next()?.ok()).flatten().filter(|c| !c.is_control())
        };
        (0x02..=0x35)
            .chain([0x56])
            .map(|scan| Cap { scan, plain: typed(scan, false), shifted: typed(scan, true) })
            .collect()
    }
}

#[cfg(not(windows))]
mod system {
    pub fn layout() -> usize {
        0
    }
    pub fn caps(_: usize) -> Vec<super::Cap> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(caps: &[(u32, char, char)]) -> [String; 4] {
        let caps: Vec<Cap> =
            caps.iter().map(|&(scan, a, b)| Cap { scan, plain: Some(a), shifted: Some(b) }).collect();
        let k = Keyboard::from_caps(1, &caps);
        ["[", "]", "+", "-"].map(|s| k.label(s))
    }

    #[test]
    fn hints_match_the_keyboard() {
        let us = [(0x02, '1', '!'), (0x0C, '-', '_'), (0x0D, '=', '+'), (OPEN, '[', '{'), (CLOSE, ']', '}')];
        assert_eq!(labels(&us), ["[", "]", "+", "-"]);
        // 1 types +, and - is next to the right Shift.
        let czech = [(0x02, '+', '1'), (0x0C, '=', '%'), (0x0D, '´', 'ˇ'), (OPEN, 'ú', '/'), (CLOSE, ')', '('), (0x35, '-', '_')];
        assert_eq!(labels(&czech), ["Ú", ")", "=", "-"]);
        // + is in the place of ], so the layers move to PageUp and PageDown.
        let german = [(0x02, '1', '!'), (0x0C, 'ß', '?'), (OPEN, 'ü', 'Ü'), (CLOSE, '+', '*'), (0x35, '-', '_')];
        assert_eq!(labels(&german), ["PgUp", "PgDn", "+", "-"]);
        // 6 types -.
        let french = [(0x07, '-', '6'), (0x0D, '=', '+'), (OPEN, '^', '¨'), (CLOSE, '$', '£')];
        assert_eq!(labels(&french), ["^", "$", "+", "Num -"]);
    }

    fn press(k: &Keyboard, key: Key, at: Key) -> Key {
        let mut i = InputState::default();
        i.events.push(Event::Key { key, physical_key: Some(at), pressed: true, repeat: false, modifiers: Default::default() });
        k.place(&mut i);
        let Event::Key { key, .. } = i.events[0] else { unreachable!() };
        key
    }

    #[test]
    fn digits_and_brackets_follow_their_place() {
        let k = Keyboard::default();
        assert_eq!(press(&k, Key::Plus, Key::Num1), Key::Num1, "Czech 1 is not zoom in");
        assert_eq!(press(&k, Key::Home, Key::Num7), Key::Home, "number pad without Num Lock");
        assert_eq!(press(&k, Key::Plus, Key::Plus), Key::Plus, "number pad plus");
        assert_eq!(press(&k, Key::Z, Key::Y), Key::Z, "letters follow the letter");
        let german = Keyboard { brackets: None, ..Default::default() };
        assert_eq!(press(&german, Key::Plus, Key::CloseBracket), Key::Plus);
    }
}
