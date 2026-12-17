//! Crisp GPU-rasterized Lucide-style vector SVG icons matching Pi Pocket Web (`web/ui.js`).
//! Every icon uses a uniform 24×24 viewBox with clean rounded strokes so toolbar, rail,
//! sidebar, transcript, and composer controls align on a crisp sub-pixel grid without
//! inconsistent Unicode or OS emoji fallback glyphs.
#![allow(dead_code)]

use rune::{Color, El, Icon};

macro_rules! lucide {
    ($ident:ident, $name:literal, $d:literal) => {
        pub static $ident: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!(
                r#"<path d=""#,
                $d,
                r#"" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#
            ),
        };
    };
}

// Core navigation & shell
lucide!(MENU, "menu", "M3 6h18M3 12h18M3 18h18");
lucide!(MORE, "more", "M5 12h.01M12 12h.01M19 12h.01");
lucide!(CLOSE, "close", "M6 6l12 12M18 6L6 18");
lucide!(PLUS, "plus", "M12 5v14M5 12h14");
lucide!(HOME, "home", "M3 11l9-7 9 7M5 10v10h14V10");
lucide!(SIDEBAR, "sidebar", "M4 4h16v16H4zM9 4v16");
lucide!(SPLIT, "split", "M3 5h18v14H3zM12 5v14");
lucide!(GRID, "grid", "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z");
lucide!(TILES, "tiles", "M3 5h12v14H3zM17 5h4v6h-4zM17 13h4v6h-4z");
lucide!(LAYERS, "layers", "M12 3l9 4.5-9 4.5-9-4.5zM3 12l9 4.5 9-4.5M3 16.5l9 4.5 9-4.5");
lucide!(COMMAND, "command", "M9 6a3 3 0 10-3 3h12a3 3 0 10-3-3v12a3 3 0 103-3H6a3 3 0 103 3z");

// Directional & chevrons
lucide!(BACK, "back", "M15 18l-6-6 6-6");
lucide!(ARROW_LEFT, "arrow-left", "M19 12H5M12 19l-7-7 7-7");
lucide!(ARROW_RIGHT, "arrow-right", "M5 12h14M12 5l7 7-7 7");
lucide!(CHEVRON_RIGHT, "chevron-right", "M9 6l6 6-6 6");
lucide!(CHEVRON_DOWN, "chevron-down", "M6 9l6 6 6-6");
lucide!(EXTERNAL, "external", "M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 01-1 1H5a1 1 0 01-1-1V7a1 1 0 011-1h5");
lucide!(ARROW_UP_RIGHT, "arrow-up-right", "M7 17L17 7M8 7h9v9");

// Workspace & tools
lucide!(SEARCH, "search", "M11 18a7 7 0 100-14 7 7 0 000 14zM21 21l-4.3-4.3");
lucide!(FOLDER, "folder", "M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z");
lucide!(FILE, "file", "M14 3H7a2 2 0 00-2 2v14a2 2 0 002 2h10a2 2 0 002-2V8zM14 3v5h5");
lucide!(DIFF, "diff", "M14 3H7a2 2 0 00-2 2v14a2 2 0 002 2h10a2 2 0 002-2V8zM14 3v5h5M9 11.5h6M12 8.5v6M9 17.5h6");
lucide!(FORK, "fork", "M6 3v12M18 9a3 3 0 100-6 3 3 0 000 6zM6 21a3 3 0 100-6 3 3 0 000 6zM18 9a9 9 0 01-9 9");
lucide!(BRANCH, "branch", "M6 3v12M18 9a3 3 0 100-6 3 3 0 000 6zM6 21a3 3 0 100-6 3 3 0 000 6zM18 9a9 9 0 01-9 9");
lucide!(GLOBE, "globe", "M12 21a9 9 0 100-18 9 9 0 000 18zM3.5 9h17M3.5 15h17M12 3a14 14 0 010 18M12 3a14 14 0 000 18");
lucide!(TERMINAL, "terminal", "M4 5h16v14H4zM8 10l2 2-2 2M12 14h4");
lucide!(ARTIFACT, "artifact", "M4 5h16v14H4zM4 9h16M8 5v4");
lucide!(PULSE, "pulse", "M3 12h4l2-6 4 12 2-6h6");
lucide!(TAG, "tag", "M20.6 13.4l-7.2 7.2a2 2 0 01-2.8 0L3 13V4a1 1 0 011-1h9l7.6 7.6a2 2 0 010 2.8zM7.5 7.5h.01");
lucide!(SLIDERS, "sliders", "M4 6h5M13 6h7M9 4v4M4 12h11M19 12h1M15 10v4M4 18h3M11 18h9M7 16v4");
lucide!(SETTINGS, "settings", "M12 15a3 3 0 100-6 3 3 0 000 6zM19.4 15a1.7 1.7 0 00.3 1.8l.1.1a2 2 0 11-2.8 2.8l-.1-.1a1.7 1.7 0 00-1.8-.3 1.7 1.7 0 00-1 1.5V21a2 2 0 11-4 0v-.1a1.7 1.7 0 00-1-1.5 1.7 1.7 0 00-1.8.3l-.1.1a2 2 0 11-2.8-2.8l.1-.1a1.7 1.7 0 00.3-1.8 1.7 1.7 0 00-1.5-1H3a2 2 0 110-4h.1a1.7 1.7 0 001.5-1 1.7 1.7 0 00-.3-1.8l-.1-.1a2 2 0 112.8-2.8l.1.1a1.7 1.7 0 001.8.3h.1a1.7 1.7 0 001-1.5V3a2 2 0 114 0v.1a1.7 1.7 0 001 1.5 1.7 1.7 0 001.8-.3l.1-.1a2 2 0 112.8 2.8l-.1.1a1.7 1.7 0 00-.3 1.8v.1a1.7 1.7 0 001.5 1H21a2 2 0 110 4h-.1a1.7 1.7 0 00-1.5 1z");
lucide!(PALETTE, "palette", "M12 3a9 9 0 100 18c1 0 1.5-.8 1.5-1.5 0-.4-.2-.8-.4-1.1-.3-.3-.4-.7-.4-1.1 0-.8.7-1.5 1.5-1.5H16a5 5 0 005-5c0-4.4-4-7.8-9-7.8zM7.5 12.5h.01M9.5 8h.01M14.5 8h.01M17 11.5h.01");
lucide!(KEYBOARD, "keyboard", "M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M7 14h10");
lucide!(KEY, "key", "M15 7a4 4 0 11-3.9 4.9L3 20v-3h3v-3h3l1.1-1.1A4 4 0 0115 7z");
lucide!(SHIELD, "shield", "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z");
lucide!(SPARKLE, "sparkle", "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z");
lucide!(PIP, "pip", "M12 20a8 8 0 100-16 8 8 0 000 16zM8.5 11a3.5 3.5 0 013.5-3.5");
lucide!(CPU, "cpu", "M7 7h10v10H7zM9 3v4M15 3v4M9 17v4M15 17v4M3 9h4M3 15h4M17 9h4M17 15h4");

// Transcript, composer & collaboration
lucide!(SEND, "send", "M12 19V5M5 12l7-7 7 7");
lucide!(STOP, "stop", "M7 7h10v10H7z");
lucide!(CLIP, "clip", "M21 11.5l-8.6 8.6a5 5 0 01-7.1-7.1l8.6-8.6a3.3 3.3 0 014.7 4.7l-8.6 8.6a1.7 1.7 0 01-2.4-2.4l7.9-7.9");
lucide!(PLAN, "plan", "M6 3h9l4 4v14H6zM9 12h7M9 16h5");
lucide!(CHAT, "chat", "M21 12a8 8 0 01-11.6 7.1L4 20l1-4.6A8 8 0 1121 12z");
lucide!(USERS, "users", "M16 20v-1a4 4 0 00-4-4H6a4 4 0 00-4 4v1M9 11a4 4 0 100-8 4 4 0 000 8zM22 20v-1a4 4 0 00-3-3.9M16 3.1a4 4 0 010 7.8");
lucide!(PIN, "pin", "M9 4h6M10 4v6l-3 4h10l-3-4V4M12 14v6");
lucide!(COPY, "copy", "M9 9h10a1 1 0 011 1v10a1 1 0 01-1 1H9a1 1 0 01-1-1V10a1 1 0 011-1zM5 15H4a1 1 0 01-1-1V4a1 1 0 011-1h10a1 1 0 011 1v1");
lucide!(SMILE, "smile", "M12 21a9 9 0 100-18 9 9 0 000 18zM8.5 14.5a4 4 0 007 0M9 10h.01M15 10h.01");
lucide!(HISTORY, "history", "M3 12a9 9 0 103-6.7L3 8M3 3v5h5M12 7v5l3 2");
lucide!(CLOCK, "clock", "M12 21a9 9 0 100-18 9 9 0 000 18zM12 7v5l3 2");
lucide!(CHECK, "check", "M5 12l5 5L20 7");
lucide!(ALERT, "alert", "M12 21a9 9 0 100-18 9 9 0 000 18zM12 8v5M12 16.5h.01");
lucide!(STAR, "star", "M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z");
lucide!(ARCHIVE, "archive", "M3 4h18v4H3zM5 8v12h14V8M10 12h4");
lucide!(TRASH, "trash", "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6");
lucide!(RELOAD, "reload", "M20 12a8 8 0 11-2.3-5.7M20 4v5h-5");
lucide!(EDIT, "edit", "M12 20h9M16.5 3.5a2.1 2.1 0 013 3L7 19l-4 1 1-4z");
lucide!(EYE, "eye", "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12zM12 15a3 3 0 100-6 3 3 0 000 6z");
lucide!(COMPACT, "compact", "M4 3h16M4 21h16M12 6v5M9 8l3 3 3-3M12 18v-5M9 16l3-3 3 3");
lucide!(HELP, "help", "M12 21a9 9 0 100-18 9 9 0 000 18zM9.2 9.2a3 3 0 015.4 1.8c0 1.8-2.6 2.2-2.6 3.5M12 17.5h.01");
lucide!(BOOK, "book", "M4 5.5A2.5 2.5 0 016.5 3H20v18H6.5A2.5 2.5 0 014 18.5zM4 18.5A2.5 2.5 0 016.5 16H20");
lucide!(WEBHOOK, "webhook", "M18 16.98h-5.99c-1.1 0-1.95.94-2.48 1.9A4 4 0 012 17c.01-.7.2-1.4.57-2M6 17l3.13-5.78c.53-.97.1-2.18-.5-3.1a4 4 0 116.89-4.06M12 6l3.13 5.73C15.66 12.7 16.9 13 18 13a4 4 0 010 8");
lucide!(DOLLAR, "dollar", "M12 2v20M17 5H9.5a3.5 3.5 0 000 7h5a3.5 3.5 0 010 7H6");
lucide!(QR_CODE, "qr-code", "M3 3h6v6H3zM15 3h6v6h-6zM3 15h6v6H3zM15 15h2v2h-2zM19 15h2v2h-2zM15 19h2v2h-2zM19 19h2v2h-2zM17 17h2v2h-2z");
lucide!(SMARTPHONE, "smartphone", "M7 2h10a2 2 0 012 2v16a2 2 0 01-2 2H7a2 2 0 01-2-2V4a2 2 0 012-2zM12 18h.01");

/// Convenience helper returning a crisp GPU-rendered vector icon element.
#[inline]
pub fn svg(glyph: &'static Icon, size: f32, color: Color) -> El {
    rune::icon(glyph, size).color(color)
}

/// Platform-native primary modifier label (`"Ctrl "` on Linux/Windows, `"⌘"` on macOS).
#[cfg(target_os = "macos")]
pub const MOD_KEY: &str = "⌘";
#[cfg(not(target_os = "macos"))]
pub const MOD_KEY: &str = "Ctrl ";

/// Format a shortcut chord with the platform-native modifier (`Ctrl K` on Linux, `⌘K` on macOS).
pub fn mod_chord(key: &str) -> String {
    format!("{MOD_KEY}{key}")
}
