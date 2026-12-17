mod changes;
mod file_viewer;
mod files;
mod header;
mod peeks;
mod people;
mod subagents;
mod widgets;

use pp_state::{InspectorTab, RoomState};
use rune::{
    El, col, text,
};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use self::changes::render_changes_tab;
use self::files::render_files_tab;
use self::header::{online_presence_count, render_inspector_header};
use self::peeks::render_peeks_tab;
use self::people::render_people_tab;
use self::subagents::render_subagents_tab;

/// Renders the docked right-hand inspector window (`Files`, `Changes`, `People`, `Peeks`,
/// `Subagents` / `Running`, `Browser`, `PiP`, `Design`).
pub fn render_inspector(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let room = s.app.active_room();
    let theme_key = s.theme_memo_key();

    let header_room_sig = room.map(|r| {
        let running_subagents = r
            .subagents
            .iter()
            .filter(|sub| matches!(sub.derived_state(), "working" | "waiting" | "running"))
            .count();
        (
            r.header.id,
            RoomState::changed_files_count(r),
            online_presence_count(r),
            r.artifacts.len(),
            running_subagents,
        )
    });
    let header_ver = (
        s.app.inspector as u8,
        s.app.sessions_rev,
        header_room_sig,
        theme_key,
    );
    let header = rune::memo("inspector-header-memo", header_ver, || {
        render_inspector_header(s, room, k, &t)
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

    col()
        .key("inspector-window")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(t.panel)
        .radius(t.r_window)
        .border(1.0, t.window_border)
        .clip_rounded(t.r_window)
        .child(header)
        .child(body)
}


#[cfg(test)]
mod tests {
    use super::file_viewer::{FILE_PREVIEW_MAX_BYTES, FILE_PREVIEW_MAX_LINES, truncate_preview_code};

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
