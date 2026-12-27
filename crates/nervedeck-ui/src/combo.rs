//! Key combinations as they are saved (`ctrl shift s`): recorded from what is pressed, and shown as key caps.

use gpui_kit::Keystroke;
use nervedeck_core::action::is_key;

/// What a key types with Shift, and the key. The engine presses keys as they are on a US keyboard.
const SHIFTED: [(&str, &str); 21] = [
    ("!", "1"), ("@", "2"), ("#", "3"), ("$", "4"), ("%", "5"), ("^", "6"), ("&", "7"), ("*", "8"), ("(", "9"), (")", "0"),
    ("_", "-"), ("+", "="), ("{", "["), ("}", "]"), ("|", "\\"), (":", ";"), ("\"", "'"), ("<", ","), (">", "."), ("?", "/"), ("~", "`"),
];

/// The combination that was pressed. None when the engine has no such key to press.
pub fn combo(pressed: &Keystroke) -> Option<String> {
    let modifiers = pressed.modifiers;
    // GPUI has `!` for Shift and 1, without the Shift.
    let shifted = SHIFTED.iter().find(|(typed, _)| *typed == pressed.key);
    let key = match (shifted, pressed.key.as_str()) {
        (Some((_, key)), _) => key,
        (None, "escape") => "esc",
        (None, "delete") => "del",
        (None, "print") => "printscreen",
        (None, key) => key,
    };
    let system = if cfg!(target_os = "macos") { "cmd" } else { "win" };
    let held = [(modifiers.control, "ctrl"), (modifiers.alt, "alt"), (modifiers.shift || shifted.is_some(), "shift"), (modifiers.platform, system)];
    is_key(key).then(|| held.into_iter().filter_map(|(is, name)| is.then_some(name)).chain([key]).collect::<Vec<_>>().join(" "))
}

/// What is on the caps of its keys.
pub fn caps(combo: &str) -> Vec<String> {
    let cap = |key: &str| match key {
        "ctrl" if cfg!(target_os = "macos") => "⌃".to_owned(),
        "alt" if cfg!(target_os = "macos") => "⌥".to_owned(),
        "shift" if cfg!(target_os = "macos") => "⇧".to_owned(),
        "cmd" | "win" | "meta" if cfg!(target_os = "macos") => "⌘".to_owned(),
        key => key.chars().take(1).flat_map(char::to_uppercase).chain(key.chars().skip(1)).collect(),
    };
    combo.split_whitespace().map(cap).collect()
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;

    use super::*;

    fn pressed(key: &str, modifiers: Modifiers) -> Option<String> {
        combo(&Keystroke { modifiers, key: key.into(), key_char: None })
    }

    #[test]
    fn what_is_pressed_is_what_the_engine_presses() {
        let (ctrl, shift) = (Modifiers { control: true, ..Default::default() }, Modifiers { shift: true, ..Default::default() });
        let all = Modifiers { control: true, alt: true, shift: true, platform: true, function: false };
        let system = if cfg!(target_os = "macos") { "cmd" } else { "win" };
        assert_eq!(pressed("s", all), Some(format!("ctrl alt shift {system} s")));
        assert_eq!(pressed("!", ctrl).as_deref(), Some("ctrl shift 1"), "a key, not what it types");
        assert_eq!(pressed("escape", Modifiers::default()).as_deref(), Some("esc"));
        assert_eq!(pressed("tab", shift).as_deref(), Some("shift tab"));
        assert_eq!(pressed("ö", Modifiers::default()), None);
        assert_eq!(pressed("back", Modifiers::default()), None);
        let named = ["enter", "pageup", "pagedown", "backspace", "delete", "insert", "home", "end", "left", "right", "up", "down", "space", "f1", "f12", ",", ";", "-", "=", "a", "0"];
        for key in named.into_iter().chain(SHIFTED.map(|(typed, _)| typed)) {
            let combo = pressed(key, ctrl).unwrap_or_else(|| panic!("{key} can be pressed"));
            assert!(combo.split(' ').all(is_key), "{combo}");
        }
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn every_key_has_its_cap() {
        assert_eq!(caps("ctrl shift s"), ["Ctrl", "Shift", "S"]);
        assert_eq!(caps("win ."), ["Win", "."]);
        assert!(caps("").is_empty());
    }
}
