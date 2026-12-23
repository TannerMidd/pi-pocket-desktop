mod changes;
mod file_viewer;
pub(crate) use file_viewer::save_session_file;
mod files;
mod header;
pub(crate) mod peeks;
mod people;
mod subagents;
mod widgets;

use pp_state::{InspectorTab, RoomState};
use rune::{El, col, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use self::changes::render_changes_tab;
pub(crate) use self::changes::revert_notice_text;
use self::files::render_files_tab;
use self::header::{
    HeaderCounts, HeaderLayout, header_layout, online_presence_count, render_inspector_header,
};
pub(crate) use self::peeks::peek_agent_ids;
use self::peeks::render_peeks_tab;
use self::people::render_people_tab;
use self::subagents::render_subagents_tab;
pub(crate) use self::widgets::peek_tool_label;

/// How the inspector window sits in the workspace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorFrame {
    /// The width of the window in points.
    pub width: f32,
    /// The window draws over the conversation column (narrow windows), with no frame of
    /// its own but a left edge and a shadow, as the web draws its panels under 1100 px.
    pub overlay: bool,
}

/// What the inspector header shows besides the open tab: which density layout fits in `frame`,
/// and the counts on the tabs. A memo around the inspector keys on it.
pub fn header_version(s: &DesktopState, frame: InspectorFrame) -> (u8, [usize; 4]) {
    let c = HeaderCounts::of(s, s.app.active_room());
    (
        header_layout(s.app.inspector, &c, frame) as u8,
        [c.changes, c.online, c.artifacts, c.running],
    )
}

/// Renders the right-hand inspector window (`Files`, `Changes`, `People`, `Peeks`,
/// `Subagents` / `Running`, `Browser`, `PiP`, `Design`), docked or over the conversation.
pub fn render_inspector(s: &DesktopState, k: &Kit, frame: InspectorFrame) -> El {
    let t = k.ext::<PocketTokens>();
    let room = s.app.active_room();
    let theme_key = s.theme_memo_key();

    let counts = HeaderCounts::of(s, room);
    let header_room_sig = room.map(|r| {
        (
            r.header.id,
            RoomState::changed_files_count(r),
            online_presence_count(r),
            r.artifacts.len(),
        )
    });
    // The header reads only which density layout fits, not the pixel width itself.
    let layout: HeaderLayout = header_layout(s.app.inspector, &counts, frame);
    let header_ver = (
        s.supports_peeks(),
        (
            s.app.action_available("toggle-browser"),
            s.app.action_available("subagents-board"),
        ),
        crate::ui::server_compat::feature_mask(s),
        s.app.inspector as u8,
        counts.running,
        header_room_sig,
        layout,
        theme_key,
    );
    let header = rune::memo("inspector-header", header_ver, || {
        render_inspector_header(s, room, k, &t, &counts, layout)
    });
    let body = match s.app.inspector {
        InspectorTab::Files => render_files_tab(s, room, k, &t),
        InspectorTab::Changes => render_changes_tab(s, room, k, &t),
        InspectorTab::People => render_people_tab(s, room, k, &t),
        InspectorTab::Peeks => render_peeks_tab(s, k, &t),
        InspectorTab::Subagents | InspectorTab::Running => render_subagents_tab(s, room, k, &t),
        InspectorTab::Browser => {
            if let Some(r) = room {
                crate::ui::sheets_tools::render_browser_inspector(s, r, k)
            } else {
                col()
                    .key("browser-no-room")
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(
                        text("Open a session to use Browser panel")
                            .font(k.ty.small)
                            .color(t.muted),
                    )
            }
        }
        InspectorTab::Pip => crate::ui::sheets_tools::render_pip_inspector(s, k),
        InspectorTab::Design => crate::ui::design::render_design_studio(s, k),
        InspectorTab::None => col().grow(1.0).min_h(0.0),
    };

    let window = col()
        .key("inspector-window")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.panel);
    let window = if frame.overlay {
        window
            .border_sides([0.0, 0.0, 0.0, 1.0], t.window_border)
            .box_shadow(t.overlay_shadow(0.0))
            .clip_x()
    } else if s.app.tiling {
        window
            .radius(t.r_window)
            .border(1.0, t.window_border)
            .clip_rounded(t.r_window)
    } else {
        window.border_sides([0.0, 0.0, 0.0, 1.0], t.hair)
    };
    window.child(header).child(body)
}

#[cfg(test)]
mod tests {
    use super::file_viewer::{
        FILE_PREVIEW_MAX_BYTES, FILE_PREVIEW_MAX_LINES, truncate_preview_code,
    };

    #[test]
    fn truncate_preview_code_caps_lines_and_bytes_safely() {
        let small = "fn main() {\n    println!(\"hi\");\n}\n";
        let (out, trunc) = truncate_preview_code(small);
        assert!(!trunc);
        assert_eq!(out, small);

        // Over 350 lines
        let many_lines: String = (1..=400).map(|i| format!("let x_{i} = {i};\n")).collect();
        let (out, trunc) = truncate_preview_code(&many_lines);
        assert!(trunc);
        assert_eq!(out.lines().count(), FILE_PREVIEW_MAX_LINES);

        // Over 24 KB with multi-byte UTF-8 chars on a single line
        let big_utf8 = "🚀".repeat(FILE_PREVIEW_MAX_BYTES / 2);
        let (out, trunc) = truncate_preview_code(&big_utf8);
        assert!(trunc);
        assert!(out.len() <= FILE_PREVIEW_MAX_BYTES);
        assert!(out.is_char_boundary(out.len()));
    }
}
