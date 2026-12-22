use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;

pub const DEFAULT_HOTKEY: &str = "CommandOrControl+E";

static ACCEL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:(?:CommandOrControl|Alt|Shift)\+)+(?:[A-Z0-9]|F[1-9]|F1[0-2])$").unwrap());

static RESERVED: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    [
        "CommandOrControl+C",
        "CommandOrControl+Alt+C",
        "CommandOrControl+V",
        "CommandOrControl+X",
        "CommandOrControl+A",
        "Alt+F4",
    ]
    .into_iter()
    .collect()
});

pub fn reserved_hotkey(k: &str) -> bool {
    RESERVED.contains(k)
}

pub fn valid_hotkey(k: &str) -> bool {
    ACCEL_RE.is_match(k)
        && (k.contains("CommandOrControl") || k.contains("Alt"))
        && !reserved_hotkey(k)
}

pub fn hotkey_text(k: &str) -> String {
    k.replace("CommandOrControl", "Ctrl")
}

/// Converts an Electron-style accelerator (e.g. `CommandOrControl+E`) into `(win32_modifiers, vk_code)`.
#[cfg(windows)]
pub fn parse_win32_hotkey(k: &str) -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_F1,
    };
    let mut mods: u32 = MOD_NOREPEAT;
    let mut vk: Option<u32> = None;
    for part in k.split('+') {
        match part {
            "CommandOrControl" | "Control" | "Ctrl" => mods |= MOD_CONTROL,
            "Alt" => mods |= MOD_ALT,
            "Shift" => mods |= MOD_SHIFT,
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_uppercase() || b.is_ascii_digit() {
                    vk = Some(b as u32);
                } else {
                    return None;
                }
            }
            s if s.starts_with('F') => {
                let n: u32 = s[1..].parse().ok()?;
                if (1..=12).contains(&n) {
                    vk = Some(VK_F1 as u32 + n - 1);
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some((mods, vk?))
}

#[cfg(not(windows))]
pub fn parse_win32_hotkey(_k: &str) -> Option<(u32, u32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_rejects_hotkeys() {
        assert!(valid_hotkey("CommandOrControl+E"));
        assert!(valid_hotkey("Alt+F1"));
        assert!(valid_hotkey("CommandOrControl+Shift+Q"));
        assert!(!valid_hotkey("CommandOrControl+C"));
        assert!(!valid_hotkey("Alt+F4"));
        assert!(!valid_hotkey("Shift+E"));
        assert!(!valid_hotkey("E"));
        assert_eq!(hotkey_text("CommandOrControl+E"), "Ctrl+E");
    }

    #[cfg(windows)]
    #[test]
    fn parses_win32_codes() {
        let (mods, vk) = parse_win32_hotkey("CommandOrControl+E").unwrap();
        assert!(mods != 0);
        assert_eq!(vk, b'E' as u32);
        let (_, f12) = parse_win32_hotkey("Alt+F12").unwrap();
        assert_eq!(f12, 0x7B);
    }
}
