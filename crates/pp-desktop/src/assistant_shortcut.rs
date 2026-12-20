//! Assistant mode hold-to-talk shortcut matching, formatting, and recording
//! (`web/assistant-shortcut.js` parity).

use pp_state::AssistantShortcut;
use rune::{Key, KeyEvent, KeyPlatform, Mods, PhysicalKeyCode, Tx};

/// Resolved shortcut ready for matching and display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedShortcut {
    pub code: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    /// Platform default on non-Windows accepts `Alt+Space` with or without Shift.
    pub any_shift: bool,
}

impl ResolvedShortcut {
    pub fn from_custom(s: &AssistantShortcut) -> Self {
        Self {
            code: s.code.clone(),
            ctrl: s.ctrl,
            alt: s.alt,
            shift: s.shift,
            meta: s.meta,
            any_shift: false,
        }
    }
}

/// Platform default hold-to-talk shortcut (`web/assistant-shortcut.js` `defaultShortcut`).
/// Windows gets `Ctrl+Shift+Space` (Alt+Space opens the Windows window menu); macOS/Linux get
/// `Alt+Space` (`Option+Space` on macOS) with Shift optionally held.
pub fn default_shortcut(platform: KeyPlatform) -> ResolvedShortcut {
    if platform == KeyPlatform::Windows {
        ResolvedShortcut {
            code: "Space".to_string(),
            ctrl: true,
            alt: false,
            shift: true,
            meta: false,
            any_shift: false,
        }
    } else {
        ResolvedShortcut {
            code: "Space".to_string(),
            ctrl: false,
            alt: true,
            shift: false,
            meta: false,
            any_shift: true,
        }
    }
}

/// Returns the user's custom shortcut if valid, otherwise the platform default.
pub fn active_shortcut(
    custom: Option<&AssistantShortcut>,
    platform: KeyPlatform,
) -> ResolvedShortcut {
    match custom.filter(|s| s.is_valid()) {
        Some(own) => ResolvedShortcut::from_custom(own),
        None => default_shortcut(platform),
    }
}

/// Current compiled host platform for display when no `Tx` is available.
pub fn host_key_platform() -> KeyPlatform {
    #[cfg(target_os = "macos")]
    {
        KeyPlatform::Mac
    }
    #[cfg(target_os = "windows")]
    {
        KeyPlatform::Windows
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        KeyPlatform::Linux
    }
}

/// Converts a `PhysicalKeyCode` to its DOM `KeyboardEvent.code` name.
pub fn physical_code_name(code: PhysicalKeyCode) -> Option<&'static str> {
    use PhysicalKeyCode as P;
    Some(match code {
        P::Space => "Space",
        P::Enter => "Enter",
        P::Backspace => "Backspace",
        P::Delete => "Delete",
        P::Insert => "Insert",
        P::Home => "Home",
        P::End => "End",
        P::PageUp => "PageUp",
        P::PageDown => "PageDown",
        P::Tab => "Tab",
        P::Escape => "Escape",
        P::ArrowUp => "ArrowUp",
        P::ArrowDown => "ArrowDown",
        P::ArrowLeft => "ArrowLeft",
        P::ArrowRight => "ArrowRight",
        P::Backquote => "Backquote",
        P::Minus => "Minus",
        P::Equal => "Equal",
        P::BracketLeft => "BracketLeft",
        P::BracketRight => "BracketRight",
        P::Backslash => "Backslash",
        P::Semicolon => "Semicolon",
        P::Quote => "Quote",
        P::Comma => "Comma",
        P::Period => "Period",
        P::Slash => "Slash",
        P::IntlBackslash => "IntlBackslash",
        P::CapsLock => "CapsLock",
        P::NumLock => "NumLock",
        P::ScrollLock => "ScrollLock",
        P::KeyA => "KeyA",
        P::KeyB => "KeyB",
        P::KeyC => "KeyC",
        P::KeyD => "KeyD",
        P::KeyE => "KeyE",
        P::KeyF => "KeyF",
        P::KeyG => "KeyG",
        P::KeyH => "KeyH",
        P::KeyI => "KeyI",
        P::KeyJ => "KeyJ",
        P::KeyK => "KeyK",
        P::KeyL => "KeyL",
        P::KeyM => "KeyM",
        P::KeyN => "KeyN",
        P::KeyO => "KeyO",
        P::KeyP => "KeyP",
        P::KeyQ => "KeyQ",
        P::KeyR => "KeyR",
        P::KeyS => "KeyS",
        P::KeyT => "KeyT",
        P::KeyU => "KeyU",
        P::KeyV => "KeyV",
        P::KeyW => "KeyW",
        P::KeyX => "KeyX",
        P::KeyY => "KeyY",
        P::KeyZ => "KeyZ",
        P::Digit0 => "Digit0",
        P::Digit1 => "Digit1",
        P::Digit2 => "Digit2",
        P::Digit3 => "Digit3",
        P::Digit4 => "Digit4",
        P::Digit5 => "Digit5",
        P::Digit6 => "Digit6",
        P::Digit7 => "Digit7",
        P::Digit8 => "Digit8",
        P::Digit9 => "Digit9",
        P::F1 => "F1",
        P::F2 => "F2",
        P::F3 => "F3",
        P::F4 => "F4",
        P::F5 => "F5",
        P::F6 => "F6",
        P::F7 => "F7",
        P::F8 => "F8",
        P::F9 => "F9",
        P::F10 => "F10",
        P::F11 => "F11",
        P::F12 => "F12",
        P::F13 => "F13",
        P::F14 => "F14",
        P::F15 => "F15",
        P::F16 => "F16",
        P::F17 => "F17",
        P::F18 => "F18",
        P::F19 => "F19",
        P::F20 => "F20",
        P::Numpad0 => "Numpad0",
        P::Numpad1 => "Numpad1",
        P::Numpad2 => "Numpad2",
        P::Numpad3 => "Numpad3",
        P::Numpad4 => "Numpad4",
        P::Numpad5 => "Numpad5",
        P::Numpad6 => "Numpad6",
        P::Numpad7 => "Numpad7",
        P::Numpad8 => "Numpad8",
        P::Numpad9 => "Numpad9",
        P::NumpadAdd => "NumpadAdd",
        P::NumpadSubtract => "NumpadSubtract",
        P::NumpadMultiply => "NumpadMultiply",
        P::NumpadDivide => "NumpadDivide",
        P::NumpadDecimal => "NumpadDecimal",
        P::NumpadEnter => "NumpadEnter",
        P::NumpadEqual => "NumpadEqual",
        P::NumpadComma => "NumpadComma",
        P::ControlLeft => "ControlLeft",
        P::ControlRight => "ControlRight",
        P::AltLeft => "AltLeft",
        P::AltRight => "AltRight",
        P::ShiftLeft => "ShiftLeft",
        P::ShiftRight => "ShiftRight",
        P::SuperLeft => "MetaLeft",
        P::SuperRight => "MetaRight",
        P::Fn => "Fn",
        _ => return None,
    })
}

/// Resolves a DOM `code` string from a Rune `KeyEvent` + `Tx` (preferring layout-independent
/// `Tx::physical_key`, falling back to `Tx::key_base` and logical `ev.key` for headless tests).
pub fn event_code(ev: &KeyEvent, tx: &Tx) -> Option<String> {
    if let Some(code) = tx.physical_key().and_then(physical_code_name) {
        return Some(code.to_string());
    }
    if let Some(base) = tx.key_base()
        && let Some(code) = char_to_code(base)
    {
        return Some(code.to_string());
    }
    logical_key_to_code(&ev.key)
}

fn char_to_code(c: char) -> Option<&'static str> {
    Some(match c.to_ascii_lowercase() {
        ' ' => "Space",
        'a' => "KeyA",
        'b' => "KeyB",
        'c' => "KeyC",
        'd' => "KeyD",
        'e' => "KeyE",
        'f' => "KeyF",
        'g' => "KeyG",
        'h' => "KeyH",
        'i' => "KeyI",
        'j' => "KeyJ",
        'k' => "KeyK",
        'l' => "KeyL",
        'm' => "KeyM",
        'n' => "KeyN",
        'o' => "KeyO",
        'p' => "KeyP",
        'q' => "KeyQ",
        'r' => "KeyR",
        's' => "KeyS",
        't' => "KeyT",
        'u' => "KeyU",
        'v' => "KeyV",
        'w' => "KeyW",
        'x' => "KeyX",
        'y' => "KeyY",
        'z' => "KeyZ",
        '0' => "Digit0",
        '1' => "Digit1",
        '2' => "Digit2",
        '3' => "Digit3",
        '4' => "Digit4",
        '5' => "Digit5",
        '6' => "Digit6",
        '7' => "Digit7",
        '8' => "Digit8",
        '9' => "Digit9",
        '`' | '~' => "Backquote",
        '-' | '_' => "Minus",
        '=' | '+' => "Equal",
        '[' | '{' => "BracketLeft",
        ']' | '}' => "BracketRight",
        '\\' | '|' => "Backslash",
        ';' | ':' => "Semicolon",
        '\'' | '"' => "Quote",
        ',' | '<' => "Comma",
        '.' | '>' => "Period",
        '/' | '?' => "Slash",
        _ => return None,
    })
}

fn logical_key_to_code(key: &Key) -> Option<String> {
    match key {
        Key::Text(t) => {
            let mut chars = t.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                char_to_code(c).map(str::to_string)
            } else {
                None
            }
        }
        Key::Command(c) => char_to_code(*c).map(str::to_string),
        Key::Enter => Some("Enter".to_string()),
        Key::Backspace => Some("Backspace".to_string()),
        Key::Delete => Some("Delete".to_string()),
        Key::Tab => Some("Tab".to_string()),
        Key::Escape => Some("Escape".to_string()),
        Key::Home => Some("Home".to_string()),
        Key::End => Some("End".to_string()),
        Key::PageUp => Some("PageUp".to_string()),
        Key::PageDown => Some("PageDown".to_string()),
        Key::Up => Some("ArrowUp".to_string()),
        Key::Down => Some("ArrowDown".to_string()),
        Key::Left => Some("ArrowLeft".to_string()),
        Key::Right => Some("ArrowRight".to_string()),
        Key::Function(n) if (1..=20).contains(n) => Some(format!("F{n}")),
        _ => None,
    }
}

fn is_modifier_code(code: &str) -> bool {
    matches!(
        code,
        "ControlLeft"
            | "ControlRight"
            | "AltLeft"
            | "AltRight"
            | "ShiftLeft"
            | "ShiftRight"
            | "MetaLeft"
            | "MetaRight"
            | "AltGraph"
            | "Fn"
    )
}

fn alt_active(mods: Mods, alt_graph: bool, platform: KeyPlatform) -> bool {
    if platform == KeyPlatform::Mac {
        mods.alt || alt_graph
    } else {
        mods.alt && !alt_graph
    }
}

/// `true` when `ev` matches `shortcut`'s key code and modifiers.
pub fn matches_shortcut(
    ev: &KeyEvent,
    tx: &Tx,
    shortcut: &ResolvedShortcut,
    platform: KeyPlatform,
) -> bool {
    let Some(code) = event_code(ev, tx) else {
        return false;
    };
    if code != shortcut.code {
        return false;
    }
    let alt_graph = tx.key_modifier_state().alt_graph();
    if platform != KeyPlatform::Mac && alt_graph {
        return false;
    }
    alt_active(ev.mods, alt_graph, platform) == shortcut.alt
        && ev.mods.ctrl == shortcut.ctrl
        && ev.mods.cmd == shortcut.meta
        && (shortcut.any_shift || ev.mods.shift == shortcut.shift)
}

/// `true` when every modifier required by `shortcut` is currently held.
pub fn modifiers_held(
    mods: Mods,
    alt_graph: bool,
    shortcut: &ResolvedShortcut,
    platform: KeyPlatform,
) -> bool {
    (!shortcut.ctrl || mods.ctrl)
        && (!shortcut.alt || alt_active(mods, alt_graph, platform))
        && (!shortcut.shift || mods.shift)
        && (!shortcut.meta || mods.cmd)
}

/// `true` when the key-up event releases `shortcut`'s main key or one of its required modifiers.
pub fn releases_shortcut(
    ev: &KeyEvent,
    tx: &Tx,
    shortcut: &ResolvedShortcut,
    platform: KeyPlatform,
) -> bool {
    let alt_graph = tx.key_modifier_state().alt_graph();
    if let Some(code) = event_code(ev, tx) {
        if code == shortcut.code {
            return true;
        }
        let mod_released = match code.as_str() {
            "ControlLeft" | "ControlRight" => shortcut.ctrl,
            "AltLeft" | "AltRight" => shortcut.alt,
            "ShiftLeft" | "ShiftRight" => shortcut.shift,
            "MetaLeft" | "MetaRight" => shortcut.meta,
            _ => false,
        };
        if mod_released {
            return true;
        }
    }
    !modifiers_held(ev.mods, alt_graph, shortcut, platform)
}

/// Human-readable display name for a DOM key code (`"KeyV"` → `"V"`, `"ArrowUp"` → `"↑"`).
pub fn key_display_name(code: &str) -> String {
    if let Some(rest) = code.strip_prefix("Key")
        && rest.len() == 1
    {
        return rest.to_string();
    }
    if let Some(rest) = code.strip_prefix("Digit")
        && rest.len() == 1
    {
        return rest.to_string();
    }
    if let Some(rest) = code.strip_prefix("Numpad") {
        return format!("Num{rest}");
    }
    match code {
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" | "IntlBackslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        other => other,
    }
    .to_string()
}

/// Keycap names for `shortcut`, modifiers first (`["Ctrl", "Shift", "Space"]`).
pub fn shortcut_keys(shortcut: &ResolvedShortcut, platform: KeyPlatform) -> Vec<String> {
    let mut keys = Vec::with_capacity(5);
    if shortcut.ctrl {
        keys.push("Ctrl".to_string());
    }
    if shortcut.alt {
        keys.push(
            if platform == KeyPlatform::Mac {
                "Option"
            } else {
                "Alt"
            }
            .to_string(),
        );
    }
    if shortcut.shift {
        keys.push("Shift".to_string());
    }
    if shortcut.meta {
        keys.push(
            match platform {
                KeyPlatform::Mac => "Cmd",
                KeyPlatform::Windows => "Win",
                _ => "Meta",
            }
            .to_string(),
        );
    }
    keys.push(key_display_name(&shortcut.code));
    keys
}

/// Formatted shortcut string (`"Alt+Space"`, `"Option+Space"`, `"Ctrl+Shift+Space"`).
pub fn shortcut_text(shortcut: &ResolvedShortcut, platform: KeyPlatform) -> String {
    shortcut_keys(shortcut, platform).join("+")
}

/// Formatted shortcut for the Shortcuts sheet (`"Alt Space or Alt Shift Space"`).
pub fn shortcut_chords(shortcut: &ResolvedShortcut, platform: KeyPlatform) -> String {
    let base = shortcut_keys(shortcut, platform).join(" ");
    if !shortcut.any_shift {
        return base;
    }
    let mut with_shift = shortcut.clone();
    with_shift.shift = true;
    format!(
        "{base} or {}",
        shortcut_keys(&with_shift, platform).join(" ")
    )
}

/// Result of pressing a key while recording a custom Assistant shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordKeyOutcome {
    /// Only a modifier was pressed; keep waiting.
    Pending,
    /// Plain `Escape` cancelled recording.
    Cancel,
    /// The combination is reserved by the app or platform.
    Refused(String),
    /// Accepted shortcut to save.
    Accepted(AssistantShortcut),
}

/// Refusal reason when a key combo conflicts with system/app bindings (`web/assistant-shortcut.js` `refusal`).
pub fn refusal(combo: &AssistantShortcut, platform: KeyPlatform) -> Option<String> {
    let resolved = ResolvedShortcut::from_custom(combo);
    let label = shortcut_text(&resolved, platform);
    let apple = platform == KeyPlatform::Mac;
    let windows = platform == KeyPlatform::Windows;
    let mod_primary = if apple {
        combo.meta && !combo.ctrl
    } else {
        combo.ctrl && !combo.meta
    };
    let only = |ctrl: bool, alt: bool, shift: bool, meta: bool| {
        combo.ctrl == ctrl && combo.alt == alt && combo.shift == shift && combo.meta == meta
    };
    let code = combo.code.as_str();

    if code == "Escape" {
        return Some("Esc closes things in the app.".to_string());
    }
    if code == "Tab" {
        return Some(format!("{label} moves focus or switches tabs and windows."));
    }
    if matches!(code, "CapsLock" | "NumLock" | "ScrollLock") {
        return Some(format!(
            "{} toggles, so it cannot be held.",
            key_display_name(code)
        ));
    }
    if windows && combo.meta {
        return Some("Windows keeps the shortcuts with the Windows key.".to_string());
    }
    if apple && combo.meta {
        return Some("macOS does not report the key coming up while Cmd is held.".to_string());
    }
    if windows && code == "Space" && combo.alt && !combo.ctrl && !combo.meta {
        return Some(format!("Windows opens the window menu on {label}."));
    }
    if code == "Space" && only(true, false, false, false) {
        return Some(format!("Input methods switch on {label}."));
    }
    if only(true, false, false, false) && code == "KeyR" {
        return Some(format!("{label} searches what you sent before."));
    }
    if !apple && only(false, false, true, false) && code == "F10" {
        return Some(format!("{label} opens the context menu."));
    }
    if !apple && only(true, false, false, false) && code == "F4" {
        return Some(format!("{label} closes the tab."));
    }

    if combo.alt && !combo.ctrl && !combo.meta {
        if code.starts_with("Digit") && code != "Digit0" {
            return Some(format!("{label} jumps to a session."));
        }
        let app_alt = match code {
            "KeyA" => Some("opens PiP"),
            "KeyV" => Some("starts dictation"),
            "KeyN" => Some("starts a new session"),
            "KeyB" => Some("opens the browser panel"),
            "KeyE" => Some("opens the Files tile"),
            "KeyP" => Some("shows peek tiles"),
            "KeyT" => Some("shows thinking"),
            "ArrowUp" => Some("goes to the previous session"),
            "ArrowDown" => Some("goes to the next session"),
            _ => None,
        };
        let os_alt = if apple {
            match code {
                "ArrowLeft" | "ArrowRight" => Some("moves by word"),
                "Backspace" | "Delete" => Some("deletes a word"),
                "KeyE" | "KeyI" | "KeyN" | "KeyU" | "Backquote" => Some("types an accent"),
                _ => None,
            }
        } else {
            match code {
                "F4" => Some("closes the window"),
                _ => None,
            }
        };
        if let Some(does) = app_alt.or(os_alt) {
            return Some(format!("{label} {does}."));
        }
    }

    if mod_primary && !combo.alt {
        let mod_letter = if !combo.shift {
            match code {
                "KeyK" => Some("opens the launcher"),
                "KeyB" => Some("folds the sidebar"),
                "KeyF" => Some("finds in this session"),
                "KeyM" => Some("switches the model"),
                "KeyN" => Some("starts a new session"),
                "KeyC" => Some("copies"),
                "KeyV" => Some("pastes"),
                "KeyX" => Some("cuts"),
                "KeyA" => Some("selects all"),
                "KeyZ" => Some("undoes"),
                "KeyY" => Some("redoes"),
                "KeyQ" => Some("quits the app"),
                "KeyW" => Some("closes the window"),
                _ => None,
            }
        } else {
            None
        };
        if let Some(does) = mod_letter {
            return Some(format!("{label} {does}."));
        }
        if code.starts_with("Key") || code.starts_with("Digit") {
            return Some(format!("Text editing and app shortcuts use {label}."));
        }
        if matches!(
            code,
            "Enter"
                | "Backspace"
                | "Delete"
                | "Insert"
                | "ArrowUp"
                | "ArrowDown"
                | "ArrowLeft"
                | "ArrowRight"
                | "Home"
                | "End"
                | "PageUp"
                | "PageDown"
                | "Minus"
                | "Equal"
        ) {
            return Some(format!("{label} edits text, sends, or zooms."));
        }
    }

    if only(false, false, true, false)
        && (code.starts_with("Key")
            || code.starts_with("Digit")
            || matches!(
                code,
                "Space"
                    | "Enter"
                    | "Backspace"
                    | "Delete"
                    | "Insert"
                    | "ArrowUp"
                    | "ArrowDown"
                    | "ArrowLeft"
                    | "ArrowRight"
                    | "Home"
                    | "End"
                    | "PageUp"
                    | "PageDown"
                    | "Backquote"
                    | "Minus"
                    | "Equal"
                    | "BracketLeft"
                    | "BracketRight"
                    | "Backslash"
                    | "Semicolon"
                    | "Quote"
                    | "Comma"
                    | "Period"
                    | "Slash"
                    | "IntlBackslash"
            ))
    {
        return Some(format!("{label} types, edits, or selects text."));
    }

    None
}

/// Evaluates a keydown event while recording a custom shortcut in Settings.
pub fn record_key(ev: &KeyEvent, tx: &Tx, platform: KeyPlatform) -> RecordKeyOutcome {
    let Some(code) = event_code(ev, tx) else {
        return RecordKeyOutcome::Pending;
    };
    if is_modifier_code(&code) {
        return RecordKeyOutcome::Pending;
    }
    let alt_graph = tx.key_modifier_state().alt_graph();
    let shortcut = AssistantShortcut {
        code: code.clone(),
        ctrl: ev.mods.ctrl,
        alt: alt_active(ev.mods, alt_graph, platform),
        shift: ev.mods.shift,
        meta: ev.mods.cmd,
    };
    let plain = !shortcut.ctrl && !shortcut.alt && !shortcut.shift && !shortcut.meta;
    if code == "Escape" && plain {
        return RecordKeyOutcome::Cancel;
    }
    if platform != KeyPlatform::Mac && alt_graph {
        return RecordKeyOutcome::Refused("AltGr types characters. Choose other keys.".to_string());
    }
    if plain {
        return RecordKeyOutcome::Refused(
            match platform {
                KeyPlatform::Mac => "Hold Ctrl, Option, or Shift with the key.",
                KeyPlatform::Windows => "Hold Ctrl, Alt, or Shift with the key.",
                _ => "Hold Ctrl, Alt, Shift, or Meta with the key.",
            }
            .to_string(),
        );
    }
    if let Some(reason) = refusal(&shortcut, platform) {
        return RecordKeyOutcome::Refused(reason);
    }
    RecordKeyOutcome::Accepted(shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_defaults_and_formatting_match_web() {
        let linux = default_shortcut(KeyPlatform::Linux);
        assert_eq!(shortcut_text(&linux, KeyPlatform::Linux), "Alt+Space");
        assert_eq!(
            shortcut_chords(&linux, KeyPlatform::Linux),
            "Alt Space or Alt Shift Space"
        );

        let mac = default_shortcut(KeyPlatform::Mac);
        assert_eq!(shortcut_text(&mac, KeyPlatform::Mac), "Option+Space");
        assert_eq!(
            shortcut_chords(&mac, KeyPlatform::Mac),
            "Option Space or Option Shift Space"
        );

        let win = default_shortcut(KeyPlatform::Windows);
        assert_eq!(
            shortcut_text(&win, KeyPlatform::Windows),
            "Ctrl+Shift+Space"
        );
        assert_eq!(
            shortcut_chords(&win, KeyPlatform::Windows),
            "Ctrl Shift Space"
        );
    }

    #[test]
    fn refusal_blocks_reserved_bindings_and_allows_safe_combos() {
        let esc = AssistantShortcut {
            code: "Escape".into(),
            ctrl: true,
            alt: false,
            shift: false,
            meta: false,
        };
        assert!(refusal(&esc, KeyPlatform::Linux).is_some());

        let alt_v = AssistantShortcut {
            code: "KeyV".into(),
            ctrl: false,
            alt: true,
            shift: false,
            meta: false,
        };
        assert!(
            refusal(&alt_v, KeyPlatform::Linux).is_some_and(|r| r.contains("starts dictation"))
        );

        let alt_space_win = AssistantShortcut {
            code: "Space".into(),
            ctrl: false,
            alt: true,
            shift: false,
            meta: false,
        };
        assert!(refusal(&alt_space_win, KeyPlatform::Windows).is_some());
        assert!(refusal(&alt_space_win, KeyPlatform::Linux).is_none());

        let ctrl_shift_space = AssistantShortcut {
            code: "Space".into(),
            ctrl: true,
            alt: false,
            shift: true,
            meta: false,
        };
        assert!(refusal(&ctrl_shift_space, KeyPlatform::Windows).is_none());
        assert!(refusal(&ctrl_shift_space, KeyPlatform::Linux).is_none());
    }
}
