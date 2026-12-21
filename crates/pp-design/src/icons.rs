//! Lean semantic Lucide-style 24×24 SVG icon registry for Rune primitives.
//!
//! Preserves optical stroke weight (`1.85`), isolated single-segment dot capsules for small
//! 11–13 pt rendering at 1× (`lucide_dotted!`), and `MORE` dot-target scaling without adding
//! any external icon-pack dependency.

use rune::{Color, El, Icon};

/// Base stroke width in 24×24 viewBox units.
pub const LUCIDE_STROKE_WIDTH: f32 = 1.85;

/// Target device-pixel stroke diameter at 1× for dot-only glyphs (`IconId::More`).
const MORE_DOT_TARGET_PX: f32 = 1.9;

/// Standard semantic icon sizes in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IconSize {
    /// 12 pt — compact badges, inline metadata.
    Xs,
    /// 14 pt — buttons, inputs, list rows.
    Sm,
    /// 16 pt — standard toolbar and navigation icons.
    Md,
    /// 20 pt — rail places and section headers.
    Lg,
    /// 24 pt — empty states and hero marks.
    Xl,
    /// Explicit size in logical points.
    Custom(f32),
}

impl IconSize {
    #[inline]
    pub const fn pt(self) -> f32 {
        match self {
            Self::Xs => 12.0,
            Self::Sm => 14.0,
            Self::Md => 16.0,
            Self::Lg => 20.0,
            Self::Xl => 24.0,
            Self::Custom(v) => v,
        }
    }
}

impl From<f32> for IconSize {
    #[inline]
    fn from(v: f32) -> Self {
        Self::Custom(v)
    }
}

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

macro_rules! lucide_dotted {
    ($ident:ident, $name:literal, $outline:literal, $($dot:literal),+ $(,)?) => {
        pub static $ident: Icon = Icon {
            name: $name,
            view: 24.0,
            body: concat!(
                r#"<path d=""#,
                $outline,
                r#"" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
                $(
                    r#"<path d=""#,
                    $dot,
                    r#"" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
                )+
            ),
        };
    };
}

// Core navigation & shell
lucide!(MENU, "menu", "M3 6h18M3 12h18M3 18h18");
lucide!(MORE, "more", "M5 12h.01M12 12h.01M19 12h.01");
lucide!(CLOSE, "close", "M6 6l12 12M18 6L6 18");
lucide!(PLUS, "plus", "M12 5v14M5 12h14");
lucide!(MINUS, "minus", "M5 12h14");
lucide!(HOME, "home", "M3 11l9-7 9 7M5 10v10h14V10");
lucide!(SIDEBAR, "sidebar", "M4 4h16v16H4zM9 4v16");
lucide!(SPLIT, "split", "M3 5h18v14H3zM12 5v14");
lucide!(
    GRID,
    "grid",
    "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z"
);
lucide!(TILES, "tiles", "M3 5h12v14H3zM17 5h4v6h-4zM17 13h4v6h-4z");
lucide!(
    LAYERS,
    "layers",
    "M12 3l9 4.5-9 4.5-9-4.5zM3 12l9 4.5 9-4.5M3 16.5l9 4.5 9-4.5"
);
lucide!(
    COMMAND,
    "command",
    "M9 6a3 3 0 10-3 3h12a3 3 0 10-3-3v12a3 3 0 103-3H6a3 3 0 103 3z"
);

// Directional & chevrons
lucide!(BACK, "back", "M15 18l-6-6 6-6");
lucide!(ARROW_LEFT, "arrow-left", "M19 12H5M12 19l-7-7 7-7");
lucide!(ARROW_RIGHT, "arrow-right", "M5 12h14M12 5l7 7-7 7");
lucide!(CHEVRON_RIGHT, "chevron-right", "M9 6l6 6-6 6");
lucide!(CHEVRON_DOWN, "chevron-down", "M6 9l6 6 6-6");
lucide!(CHEVRON_UP, "chevron-up", "M6 15l6-6 6 6");
lucide!(
    EXTERNAL,
    "external",
    "M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 01-1 1H5a1 1 0 01-1-1V7a1 1 0 011-1h5"
);
lucide!(ARROW_UP_RIGHT, "arrow-up-right", "M7 17L17 7M8 7h9v9");

// Workspace & tools
lucide!(
    SEARCH,
    "search",
    "M11 18a7 7 0 100-14 7 7 0 000 14zM21 21l-4.3-4.3"
);
lucide!(
    FOLDER,
    "folder",
    "M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z"
);
lucide!(
    FILE,
    "file",
    "M14 3H7a2 2 0 00-2 2v14a2 2 0 002 2h10a2 2 0 002-2V8zM14 3v5h5"
);
lucide!(
    DIFF,
    "diff",
    "M14 3H7a2 2 0 00-2 2v14a2 2 0 002 2h10a2 2 0 002-2V8zM14 3v5h5M9 11.5h6M12 8.5v6M9 17.5h6"
);
lucide!(
    FORK,
    "fork",
    "M6 3v12M18 9a3 3 0 100-6 3 3 0 000 6zM6 21a3 3 0 100-6 3 3 0 000 6zM18 9a9 9 0 01-9 9"
);
lucide!(
    BRANCH,
    "branch",
    "M6 3v12M18 9a3 3 0 100-6 3 3 0 000 6zM6 21a3 3 0 100-6 3 3 0 000 6zM18 9a9 9 0 01-9 9"
);
lucide!(
    GLOBE,
    "globe",
    "M12 21a9 9 0 100-18 9 9 0 000 18zM3.5 9h17M3.5 15h17M12 3a14 14 0 010 18M12 3a14 14 0 000 18"
);
lucide!(TERMINAL, "terminal", "M4 5h16v14H4zM8 10l2 2-2 2M12 14h4");
lucide!(ARTIFACT, "artifact", "M4 5h16v14H4zM4 9h16M8 5v4");
lucide!(PULSE, "pulse", "M3 12h4l2-6 4 12 2-6h6");
lucide!(GAUGE, "gauge", "M4 16a8 8 0 1 1 16 0M12 16l4-5");
lucide_dotted!(
    TAG,
    "tag",
    "M20.6 13.4l-7.2 7.2a2 2 0 01-2.8 0L3 13V4a1 1 0 011-1h9l7.6 7.6a2 2 0 010 2.8z",
    "M7.5 7.5h.01",
);
lucide!(
    SLIDERS,
    "sliders",
    "M4 6h5M13 6h7M9 4v4M4 12h11M19 12h1M15 10v4M4 18h3M11 18h9M7 16v4"
);
lucide!(
    SETTINGS,
    "settings",
    "M12 15a3 3 0 100-6 3 3 0 000 6zM19.4 15a1.7 1.7 0 00.3 1.8l.1.1a2 2 0 11-2.8 2.8l-.1-.1a1.7 1.7 0 00-1.8-.3 1.7 1.7 0 00-1 1.5V21a2 2 0 11-4 0v-.1a1.7 1.7 0 00-1-1.5 1.7 1.7 0 00-1.8.3l-.1.1a2 2 0 11-2.8-2.8l.1-.1a1.7 1.7 0 00.3-1.8 1.7 1.7 0 00-1.5-1H3a2 2 0 110-4h.1a1.7 1.7 0 001.5-1 1.7 1.7 0 00-.3-1.8l-.1-.1a2 2 0 112.8-2.8l.1.1a1.7 1.7 0 001.8.3h.1a1.7 1.7 0 001-1.5V3a2 2 0 114 0v.1a1.7 1.7 0 001 1.5 1.7 1.7 0 001.8-.3l.1-.1a2 2 0 112.8 2.8l-.1.1a1.7 1.7 0 00-.3 1.8v.1a1.7 1.7 0 001.5 1H21a2 2 0 110 4h-.1a1.7 1.7 0 00-1.5 1z"
);
lucide_dotted!(
    PALETTE,
    "palette",
    "M12 3a9 9 0 100 18c1 0 1.5-.8 1.5-1.5 0-.4-.2-.8-.4-1.1-.3-.3-.4-.7-.4-1.1 0-.8.7-1.5 1.5-1.5H16a5 5 0 005-5c0-4.4-4-7.8-9-7.8z",
    "M7.5 12.5h.01",
    "M9.5 8h.01",
    "M14.5 8h.01",
    "M17 11.5h.01",
);
lucide_dotted!(
    KEYBOARD,
    "keyboard",
    "M3 6h18v12H3zM7 14h10",
    "M7 10h.01",
    "M11 10h.01",
    "M15 10h.01",
);
lucide!(
    KEY,
    "key",
    "M15 7a4 4 0 11-3.9 4.9L3 20v-3h3v-3h3l1.1-1.1A4 4 0 0115 7z"
);
lucide!(
    SHIELD,
    "shield",
    "M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z"
);
lucide!(
    SPARKLE,
    "sparkle",
    "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z"
);
lucide!(
    PIP,
    "pip",
    "M12 20a8 8 0 100-16 8 8 0 000 16zM8.5 11a3.5 3.5 0 013.5-3.5"
);
lucide!(
    CPU,
    "cpu",
    "M7 7h10v10H7zM9 3v4M15 3v4M9 17v4M15 17v4M3 9h4M3 15h4M17 9h4M17 15h4"
);

// Transcript, composer & collaboration
lucide!(SEND, "send", "M12 19V5M5 12l7-7 7 7");
lucide!(STOP, "stop", "M7 7h10v10H7z");
lucide!(
    MIC,
    "mic",
    "M12 3a3 3 0 00-3 3v6a3 3 0 006 0V6a3 3 0 00-3-3zM19 11a7 7 0 01-14 0M12 18v3"
);
lucide!(
    CLIP,
    "clip",
    "M21 11.5l-8.6 8.6a5 5 0 01-7.1-7.1l8.6-8.6a3.3 3.3 0 014.7 4.7l-8.6 8.6a1.7 1.7 0 01-2.4-2.4l7.9-7.9"
);
lucide!(PLAN, "plan", "M6 3h9l4 4v14H6zM9 12h7M9 16h5");
lucide!(
    CHAT,
    "chat",
    "M21 12a8 8 0 01-11.6 7.1L4 20l1-4.6A8 8 0 1121 12z"
);
lucide!(
    USERS,
    "users",
    "M16 20v-1a4 4 0 00-4-4H6a4 4 0 00-4 4v1M9 11a4 4 0 100-8 4 4 0 000 8zM22 20v-1a4 4 0 00-3-3.9M16 3.1a4 4 0 010 7.8"
);
lucide!(PIN, "pin", "M9 4h6M10 4v6l-3 4h10l-3-4V4M12 14v6");
lucide!(
    COPY,
    "copy",
    "M9 9h10a1 1 0 011 1v10a1 1 0 01-1 1H9a1 1 0 01-1-1V10a1 1 0 011-1zM5 15H4a1 1 0 01-1-1V4a1 1 0 011-1h10a1 1 0 011 1v1"
);
lucide_dotted!(
    SMILE,
    "smile",
    "M12 21a9 9 0 100-18 9 9 0 000 18zM8.5 14.5a4 4 0 007 0",
    "M9 10h.01",
    "M15 10h.01",
);
lucide!(
    HISTORY,
    "history",
    "M3 12a9 9 0 103-6.7L3 8M3 3v5h5M12 7v5l3 2"
);
lucide!(
    CLOCK,
    "clock",
    "M12 21a9 9 0 100-18 9 9 0 000 18zM12 7v5l3 2"
);
lucide!(CHECK, "check", "M5 12l5 5L20 7");
lucide_dotted!(
    ALERT,
    "alert",
    "M12 21a9 9 0 100-18 9 9 0 000 18zM12 8v5",
    "M12 16.5h.01",
);
lucide_dotted!(
    INFO,
    "info",
    "M12 21a9 9 0 100-18 9 9 0 000 18zM12 11v5",
    "M12 8h.01",
);
lucide!(
    STAR,
    "star",
    "M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z"
);
lucide!(ARCHIVE, "archive", "M3 4h18v4H3zM5 8v12h14V8M10 12h4");
lucide!(
    TRASH,
    "trash",
    "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6"
);
lucide!(RELOAD, "reload", "M20 12a8 8 0 11-2.3-5.7M20 4v5h-5");
lucide!(
    EDIT,
    "edit",
    "M12 20h9M16.5 3.5a2.1 2.1 0 013 3L7 19l-4 1 1-4z"
);
lucide!(
    EYE,
    "eye",
    "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12zM12 15a3 3 0 100-6 3 3 0 000 6z"
);
lucide!(
    COMPACT,
    "compact",
    "M4 3h16M4 21h16M12 6v5M9 8l3 3 3-3M12 18v-5M9 16l3-3 3 3"
);
lucide_dotted!(
    HELP,
    "help",
    "M12 21a9 9 0 100-18 9 9 0 000 18zM9.2 9.2a3 3 0 015.4 1.8c0 1.8-2.6 2.2-2.6 3.5",
    "M12 17.5h.01",
);
lucide!(
    BOOK,
    "book",
    "M4 5.5A2.5 2.5 0 016.5 3H20v18H6.5A2.5 2.5 0 014 18.5zM4 18.5A2.5 2.5 0 016.5 16H20"
);
lucide!(
    WEBHOOK,
    "webhook",
    "M18 16.98h-5.99c-1.1 0-1.95.94-2.48 1.9A4 4 0 012 17c.01-.7.2-1.4.57-2M6 17l3.13-5.78c.53-.97.1-2.18-.5-3.1a4 4 0 116.89-4.06M12 6l3.13 5.73C15.66 12.7 16.9 13 18 13a4 4 0 010 8"
);
lucide!(
    DOLLAR,
    "dollar",
    "M12 2v20M17 5H9.5a3.5 3.5 0 000 7h5a3.5 3.5 0 010 7H6"
);
lucide!(
    QR_CODE,
    "qr-code",
    "M3 3h6v6H3zM15 3h6v6h-6zM3 15h6v6H3zM15 15h2v2h-2zM19 15h2v2h-2zM15 19h2v2h-2zM19 19h2v2h-2zM17 17h2v2h-2z"
);
lucide_dotted!(
    SMARTPHONE,
    "smartphone",
    "M7 2h10a2 2 0 012 2v16a2 2 0 01-2 2H7a2 2 0 01-2-2V4a2 2 0 012-2z",
    "M12 18h.01",
);
// Additional web/ui.js canonical icons (0.36.10 parity)
lucide!(REPLY, "reply", "M9 14L4 9l5-5M4 9h10a6 6 0 016 6v4");
lucide!(PAUSE, "pause", "M8 5v14M16 5v14");
lucide!(PLAY, "play", "M7 5l12 7-12 7z");
lucide!(DOWNLOAD, "download", "M12 4v11M7 10l5 5 5-5M5 20h14");
lucide!(UPLOAD, "upload", "M12 15V4M7 9l5-5 5 5M5 20h14");
lucide!(
    SWATCH,
    "swatch",
    "M4 4h7v16H4zM11 9l6-4 3 5-9 6M11 16h9v4h-9"
);
lucide!(
    UNARCHIVE,
    "unarchive",
    "M3 4h18v4H3zM5 8v12h14V8M12 18v-6M9 15l3-3 3 3"
);
lucide_dotted!(
    UNREAD,
    "unread",
    "M3 6h18v12H3zM3 7l9 5 9-5",
    "M20.5 3.5h.01",
);
lucide!(LOGOUT, "logout", "M15 4h4v16h-4M10 8l-4 4 4 4M6 12h10");
lucide!(UNDO, "undo", "M9 14L4 9l5-5M4 9h11a5 5 0 010 10h-4");
lucide!(
    PHONE,
    "phone",
    "M8 3h8a1 1 0 011 1v16a1 1 0 01-1 1H8a1 1 0 01-1-1V4a1 1 0 011-1zM11 18h2"
);
lucide!(
    TABLET,
    "tablet",
    "M5 4h14a1 1 0 011 1v14a1 1 0 01-1 1H5a1 1 0 01-1-1V5a1 1 0 011-1zM11 17h2"
);
lucide!(MONITOR, "monitor", "M3 4h18v12H3zM8 20h8M12 16v4");
lucide!(FIT, "fit", "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5");
lucide!(COLLAPSE, "collapse", "M7 20l5-5 5 5M7 4l5 5 5-5");
lucide!(
    WHEEL,
    "wheel",
    "M12 3a9 9 0 1 0 0 18 9 9 0 1 0 0-18zM12 10a2 2 0 1 0 0 4 2 2 0 1 0 0-4zM3.3 11.2l6.7.6M20.7 11.2l-6.7.6M12 14v6.9"
);

macro_rules! icon_registry {
    ($(($variant:ident, $static_ident:ident, $name:literal, $a11y:literal)),+ $(,)?) => {
        /// Semantic identifier for every icon in Pi Pocket's design system.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum IconId {
            $($variant),+
        }

        impl IconId {
            /// Exhaustive slice of every registered [`IconId`].
            pub const ALL: &'static [IconId] = &[$(IconId::$variant),+];

            /// Canonical kebab-case identifier matching `web/ui.js::iconPath`.
            #[inline]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }

            /// Default human-readable accessible label for standalone icon buttons.
            #[inline]
            pub const fn accessible_name(self) -> &'static str {
                match self {
                    $(Self::$variant => $a11y),+
                }
            }

            /// Static Rune vector [`Icon`] geometry.
            #[inline]
            pub fn glyph(self) -> &'static Icon {
                match self {
                    $(Self::$variant => &$static_ident),+
                }
            }

            /// Looks up an [`IconId`] by canonical kebab-case name (also accepting `web/ui.js` aliases
            /// `"chevron"`, `"down"`, and `"up"`).
            pub fn from_name(name: &str) -> Option<Self> {
                match name.trim() {
                    $($name => Some(Self::$variant),)+
                    "chevron" => Some(Self::ChevronRight),
                    "down" => Some(Self::ChevronDown),
                    "up" => Some(Self::Send),
                    _ => None,
                }
            }

            /// Renders this icon at `size` in `color` with optical stroke safeguards.
            #[inline]
            pub fn render(self, size: impl Into<IconSize>, color: Color) -> El {
                svg(self.glyph(), size.into().pt(), color)
            }
        }
    };
}

icon_registry! {
    (Menu, MENU, "menu", "Menu"),
    (More, MORE, "more", "More options"),
    (Close, CLOSE, "close", "Close"),
    (Plus, PLUS, "plus", "Add"),
    (Minus, MINUS, "minus", "Remove"),
    (Home, HOME, "home", "Home"),
    (Sidebar, SIDEBAR, "sidebar", "Toggle sidebar"),
    (Split, SPLIT, "split", "Split view"),
    (Grid, GRID, "grid", "Grid view"),
    (Tiles, TILES, "tiles", "Tiled layout"),
    (Layers, LAYERS, "layers", "Layers"),
    (Command, COMMAND, "command", "Command palette"),
    (Back, BACK, "back", "Back"),
    (ArrowLeft, ARROW_LEFT, "arrow-left", "Previous"),
    (ArrowRight, ARROW_RIGHT, "arrow-right", "Next"),
    (ChevronRight, CHEVRON_RIGHT, "chevron-right", "Expand"),
    (ChevronDown, CHEVRON_DOWN, "chevron-down", "Collapse"),
    (ChevronUp, CHEVRON_UP, "chevron-up", "Collapse"),
    (External, EXTERNAL, "external", "Open externally"),
    (ArrowUpRight, ARROW_UP_RIGHT, "arrow-up-right", "Open"),
    (Search, SEARCH, "search", "Search"),
    (Folder, FOLDER, "folder", "Folder"),
    (File, FILE, "file", "File"),
    (Diff, DIFF, "diff", "Changes"),
    (Fork, FORK, "fork", "Fork"),
    (Branch, BRANCH, "branch", "Branch"),
    (Globe, GLOBE, "globe", "Browser"),
    (Terminal, TERMINAL, "terminal", "Terminal"),
    (Artifact, ARTIFACT, "artifact", "Artifact"),
    (Pulse, PULSE, "pulse", "Activity"),
    (Gauge, GAUGE, "gauge", "Performance"),
    (Tag, TAG, "tag", "Tag"),
    (Sliders, SLIDERS, "sliders", "Preferences"),
    (Settings, SETTINGS, "settings", "Settings"),
    (Palette, PALETTE, "palette", "Appearance"),
    (Keyboard, KEYBOARD, "keyboard", "Keyboard shortcuts"),
    (Key, KEY, "key", "Key"),
    (Shield, SHIELD, "shield", "Security"),
    (Sparkle, SPARKLE, "sparkle", "Model"),
    (Pip, PIP, "pip", "PiP assistant"),
    (Cpu, CPU, "cpu", "Compute"),
    (Send, SEND, "send", "Send"),
    (Stop, STOP, "stop", "Stop"),
    (Mic, MIC, "mic", "Microphone"),
    (Clip, CLIP, "clip", "Attach"),
    (Plan, PLAN, "plan", "Plan"),
    (Chat, CHAT, "chat", "Chat"),
    (Users, USERS, "users", "People"),
    (Pin, PIN, "pin", "Pin"),
    (Copy, COPY, "copy", "Copy"),
    (Smile, SMILE, "smile", "React"),
    (History, HISTORY, "history", "History"),
    (Clock, CLOCK, "clock", "Schedule"),
    (Check, CHECK, "check", "Confirm"),
    (Alert, ALERT, "alert", "Alert"),
    (Info, INFO, "info", "Information"),
    (Star, STAR, "star", "Favorite"),
    (Archive, ARCHIVE, "archive", "Archive"),
    (Trash, TRASH, "trash", "Delete"),
    (Reload, RELOAD, "reload", "Reload"),
    (Edit, EDIT, "edit", "Edit"),
    (Eye, EYE, "eye", "View"),
    (Compact, COMPACT, "compact", "Compact"),
    (Help, HELP, "help", "Help"),
    (Book, BOOK, "book", "Documentation"),
    (Webhook, WEBHOOK, "webhook", "Webhook"),
    (Dollar, DOLLAR, "dollar", "Spend"),
    (QrCode, QR_CODE, "qr-code", "QR code"),
    (Smartphone, SMARTPHONE, "smartphone", "Mobile device"),
    (Reply, REPLY, "reply", "Reply"),
    (Pause, PAUSE, "pause", "Pause"),
    (Play, PLAY, "play", "Play"),
    (Download, DOWNLOAD, "download", "Download"),
    (Upload, UPLOAD, "upload", "Upload"),
    (Swatch, SWATCH, "swatch", "Color palette"),
    (Unarchive, UNARCHIVE, "unarchive", "Unarchive"),
    (Unread, UNREAD, "unread", "Mark unread"),
    (Logout, LOGOUT, "logout", "Sign out"),
    (Undo, UNDO, "undo", "Undo"),
    (Phone, PHONE, "phone", "Phone preview"),
    (Tablet, TABLET, "tablet", "Tablet preview"),
    (Monitor, MONITOR, "monitor", "Desktop preview"),
    (Fit, FIT, "fit", "Fit to view"),
    (Collapse, COLLAPSE, "collapse", "Collapse all"),
    (Wheel, WHEEL, "wheel", "Take turns"),
}

/// Renders any static Rune [`Icon`] at `size` in `color`, preserving crisp `MORE` dot visibility
/// at small 1× sizes.
#[inline]
pub fn svg(glyph: &'static Icon, size: f32, color: Color) -> El {
    let mut icon = rune::icon(glyph, size).color(color);
    if std::ptr::eq(glyph, &MORE) && size > 0.0 && glyph.view > 0.0 {
        let stroke_px = LUCIDE_STROKE_WIDTH * size / glyph.view;
        if stroke_px < MORE_DOT_TARGET_PX {
            icon = icon.icon_stroke_scale(MORE_DOT_TARGET_PX / stroke_px);
        }
    }
    icon
}
