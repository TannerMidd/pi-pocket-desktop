use pp_protocol::types::ConversationId;
use rune::{Color, Cursor, El, Key, KeyEvent, Span, TextStyle, Tx, el, rich, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::{DesktopState, Overlay};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
use crate::worker::BackendCommand;

/// Key of the sidebar search Find-in-session hand-off button (`P-003`).
pub(super) const KEY_FIND_MESSAGES_HANDOFF: &str = "sidebar-search-find-messages";
const TAG_BUTTON_WIDTH: f32 = 26.0;

/// Picks a search placeholder that fits cleanly inside the search field without clipping mid-word
/// (`SA-05`), shortening when tag filter badges or a narrow sidebar shrink the input width.
pub(super) fn search_placeholder(
    sidebar_w: f32,
    tag_filter_count: usize,
    cmd_chord: &str,
    font_size: f32,
) -> &'static str {
    let scale = (font_size / 13.0).max(0.5);
    let tag_w = if tag_filter_count == 0 {
        TAG_BUTTON_WIDTH
    } else {
        42.0 + (tag_filter_count.to_string().len() as f32) * 6.5
    };
    let launcher_w = 16.0 + (cmd_chord.chars().count() as f32) * 6.5;
    let input_chrome = 32.0 * scale;
    let avail = sidebar_w.clamp(220.0, 480.0) - 34.0 - tag_w - launcher_w - input_chrome;

    if avail >= 146.0 * scale {
        "Search titles or folders"
    } else if avail >= 102.0 * scale {
        "Search sessions"
    } else {
        "Search"
    }
}

/// Finds the byte range in `haystack` matching `needle` case-insensitively without slicing on
/// non-char boundaries (`P-001`).
pub(super) fn find_match_byte_range(haystack: &str, needle: &str) -> Option<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() || haystack.is_empty() {
        return None;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let hay_lower = haystack.to_ascii_lowercase();
        let needle_lower = needle.to_ascii_lowercase();
        return hay_lower
            .find(&needle_lower)
            .map(|start| (start, start + needle_lower.len()));
    }

    let needle_lower = needle.to_lowercase();
    if needle_lower.is_empty() {
        return None;
    }
    let mut lower_buf = String::with_capacity(haystack.len());
    let mut byte_map: Vec<(usize, usize)> = Vec::with_capacity(haystack.len());
    for (start, ch) in haystack.char_indices() {
        let end = start + ch.len_utf8();
        for lower_ch in ch.to_lowercase() {
            let mut utf8 = [0u8; 4];
            let encoded = lower_ch.encode_utf8(&mut utf8);
            lower_buf.push_str(encoded);
            for _ in 0..encoded.len() {
                byte_map.push((start, end));
            }
        }
    }

    let pos = lower_buf.find(&needle_lower)?;
    let end_pos = pos + needle_lower.len();
    let orig_start = byte_map.get(pos)?.0;
    let orig_end = byte_map.get(end_pos.checked_sub(1)?)?.1;
    (orig_start < orig_end && orig_end <= haystack.len()).then_some((orig_start, orig_end))
}

/// Renders a session title, highlighting the part that matches the active sidebar search (`P-001`).
pub(super) fn render_highlighted_title(
    title: &str,
    query: &str,
    font: TextStyle,
    color: Color,
    t: &PocketTokens,
) -> El {
    if let Some((start, end)) = find_match_byte_range(title, query) {
        let span = Span::new(start, end)
            .color(t.brand)
            .weight(700.0)
            .underline(t.brand)
            .bg(t.brand_soft, 2.0);
        rich(title, vec![span])
            .font(font)
            .color(color)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate()
    } else {
        text(title)
            .font(font)
            .color(color)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .truncate()
    }
}

/// Hand-off row rendered under sidebar search results when a session is open (`P-003`): opens
/// `Overlay::Find` prefilled with the current sidebar search query.
pub(super) fn render_find_in_session_handoff(
    s: &DesktopState,
    t: &PocketTokens,
    k: &Kit,
) -> Option<El> {
    if s.app.sidebar_search.trim().is_empty() || s.app.active_session.is_none() {
        return None;
    }

    let visual = row()
        .key(KEY_FIND_MESSAGES_HANDOFF)
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.card)
        .border(1.0, t.hair)
        .hover_fill(t.card_raised)
        .help("Search the open session's messages for these words")
        .child(icons::svg(&icons::SEARCH, 12.5, t.brand).a11y_hidden())
        .child(
            text("Search messages in this session")
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        );

    Some(sheet_button(
        visual,
        "Search messages in this session",
        false,
        k,
        |st: &mut DesktopState| {
            let query = st.app.sidebar_search.trim().to_string();
            st.open_find(&query);
        },
    ))
}

pub(super) fn render_search_and_filters(
    s: &DesktopState,
    in_workspace: bool,
    first_visible: Option<(ConversationId, String)>,
    t: &PocketTokens,
    k: &Kit,
    width: f32,
) -> (El, Option<El>) {
    let tag_filter_count = s.app.tag_filter.len();
    let cmd_chord = icons::mod_chord("K");
    let placeholder = search_placeholder(
        width,
        tag_filter_count,
        &cmd_chord,
        k.ty.ui_compact.size,
    );
    let placeholder = if placeholder.ends_with("folders") && in_workspace {
        "Search all sessions"
    } else {
        placeholder
    };
    let has_find_handoff =
        !s.app.sidebar_search.trim().is_empty() && s.app.active_session.is_some();

    let mut search_input = TextInput::new(&s.sidebar_search_edit)
        .plain()
        .placeholder(placeholder)
        .leading_icon(k.glyph.search)
        .leading_icon_size(14.0)
        .width(None)
        .height(32.0)
        .on_edit(|st: &mut DesktopState| &mut st.sidebar_search_edit)
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            st.app.sidebar_search = st.sidebar_search_edit.text.clone();
        })
        .on_key_preview(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd {
                return false;
            }
            match ev.key {
                Key::Down => {
                    if let Some((_, ref target_key)) = first_visible {
                        tx.focus(target_key.clone(), true);
                        tx.scroll_into_view_in("sidebar-sessions-scroll", target_key.clone());
                        true
                    } else if has_find_handoff {
                        tx.focus(KEY_FIND_MESSAGES_HANDOFF, true);
                        tx.scroll_into_view_in(
                            "sidebar-sessions-scroll",
                            KEY_FIND_MESSAGES_HANDOFF,
                        );
                        true
                    } else {
                        false
                    }
                }
                Key::Enter => {
                    // SM-01: let Return reach the focused clear button instead of opening a session.
                    if tx.focused() == Some("sidebar-search-clear") {
                        return false;
                    }
                    if let Some((first_id, ref target_key)) = first_visible {
                        if !st.app.sidebar_search.trim().is_empty() {
                            st.select_session(first_id);
                        } else {
                            tx.focus(target_key.clone(), true);
                            tx.scroll_into_view_in("sidebar-sessions-scroll", target_key.clone());
                        }
                        true
                    } else {
                        !st.app.sidebar_search.trim().is_empty()
                    }
                }
                Key::Escape
                    if !st.sidebar_search_edit.text.is_empty()
                        || !st.app.sidebar_search.is_empty() =>
                {
                    st.sidebar_search_edit.clear();
                    st.app.sidebar_search.clear();
                    if tx.focused() == Some("sidebar-search-clear") {
                        st.sidebar_search_edit.focused = true;
                        tx.focus_in("sidebar-search-input", "input", true);
                    }
                    true
                }
                _ => false,
            }
        });

    if !s.sidebar_search_edit.text.is_empty() {
        let clear_visual = el()
            .key("sidebar-search-clear")
            .size(24.0, 24.0)
            .center()
            .radius(t.r_row)
            .hover_fill(t.card_raised)
            .help("Clear search")
            .child(icons::svg(&icons::CLOSE, 11.5, t.muted).a11y_hidden());
        let clear_btn = headless::Button::new(kit_focus_ring(
            clear_visual.cursor(Cursor::Pointer).hit(),
            k,
        ))
        .label("Clear search")
        .press_on_return(true)
        .on_press(|st: &mut DesktopState, tx: &mut Tx| {
            st.sidebar_search_edit.clear();
            st.app.sidebar_search.clear();
            st.sidebar_search_edit.focused = true;
            tx.focus_in("sidebar-search-input", "input", true);
        })
        .build();
        search_input = search_input.trailing(clear_btn);
    }

    let mut tag_filter_btn = row()
        .key("sidebar-tag-filter-btn")
        .h(26.0)
        .min_w(TAG_BUTTON_WIDTH)
        .px(5.0)
        .gap(4.0)
        .center()
        .radius(t.r_row)
        .fill(if tag_filter_count > 0 { t.brand_soft } else { Color::TRANSPARENT })
        .hover_fill(if tag_filter_count > 0 {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .help("Filter sessions by tags")
        .child(
            icons::svg(
                &icons::TAG,
                13.5,
                if tag_filter_count > 0 {
                    t.brand
                } else {
                    t.muted
                },
            )
            .a11y_hidden(),
        );

    if tag_filter_count > 0 {
        tag_filter_btn = tag_filter_btn.child(
            el().a11y_hidden()
                .px(4.0)
                .py(0.5)
                .radius(t.r_pill)
                .fill(t.brand_fill)
                .child(
                    text(tag_filter_count.to_string())
                        .font(TextStyle::new(9.5, 650.0).mono().lh(11.0))
                        .color(t.brand_fill_ink),
                ),
        );
    }

    // AY-02: a keyboard button (web `search-filter` "Filter by tag, <n>, on").
    let tag_filter_name = match tag_filter_count {
        0 => "Filter by tag".to_string(),
        1 => "Filter by tag, 1 tag on".to_string(),
        n => format!("Filter by tag, {n} tags on"),
    };
    let tag_filter_btn = sheet_button(
        tag_filter_btn,
        tag_filter_name,
        false,
        k,
        |st: &mut DesktopState| {
            if st.app.session_tags.is_empty() {
                st.send_command(BackendCommand::LoadSessionTags);
            }
            st.open_overlay(Overlay::FilterTags);
        },
    );

    // AY-02: a keyboard button whose name starts with its visible chord (web "Open the launcher").
    let launcher_btn = sheet_button(
        el().key("sidebar-launcher-btn")
            .h(24.0)
            .min_w(28.0)
            .px(6.0)
            .center()
            .radius(t.r_row)
            .fill(crate::ui::sidebar_surface(t))
            .hover_fill(t.card_raised)
            .help(format!("Open Command Palette ({cmd_chord})"))
            .child(
                text(cmd_chord.clone())
                    .font(TextStyle::new(10.5, 540.0).mono().lh(14.0))
                    .color(t.muted),
            ),
        format!("{cmd_chord}, Open Command Palette"),
        false,
        k,
        |st: &mut DesktopState| {
            st.open_launcher("");
        },
    );

    let field = row()
        .key("sidebar-search-field")
        .w_full()
        .h(34.0)
        .pr(6.0)
        .gap(3.0)
        .items_center()
        .radius(t.r_control)
        .fill(crate::ui::search_surface(t))
        .border(1.0, if s.sidebar_search_edit.focused { k.c.border_focus } else { t.hair })
        .child(
            row()
                .key("sidebar-search-wrap")
                .grow(1.0)
                .fluid()
                .child(search_input.build(k).key("sidebar-search-input")),
        )
        .children(s.app.action_available("filter-tags").then_some(tag_filter_btn))
        .child(launcher_btn);
    let search_row = row()
        .key("sidebar-search-row")
        .w_full()
        .px(8.0)
        .pb(if s.app.tag_filter.is_empty() { 8.0 } else { 5.0 })
        .child(field);

    // Removable active tag filter pills (AND filter)
    let active_tag_pills = if !s.app.tag_filter.is_empty() {
        let mut pills = row()
            .key("sidebar-active-tag-filters")
            .w_full()
            .px(12.0)
            .pb(7.0)
            .gap(5.0)
            .flex_wrap()
            .items_center();

        for (idx, tag) in s.app.tag_filter.iter().enumerate() {
            let tag_rm = tag.clone();
            let tag_visual = row()
                .key(format!("sb-tag-flt-{idx}-{tag}"))
                .min_w(24.0)
                .min_h(24.0)
                .px(7.0)
                .py(2.0)
                .gap(4.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.45))
                .hover_fill(t.brand.alpha(0.22))
                .shrink()
                .child(
                    text(format!("#{tag}"))
                        .font(k.ty.small_medium)
                        .color(t.brand)
                        .truncate()
                        .fluid(),
                )
                .child(icons::svg(&icons::CLOSE, 10.0, t.brand).a11y_hidden());
            pills = pills.child(sheet_button(
                tag_visual,
                format!("#{tag}, remove filter"),
                false,
                k,
                move |st: &mut DesktopState| {
                    st.app
                        .tag_filter
                        .retain(|x| !x.eq_ignore_ascii_case(&tag_rm));
                    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                    st.save_prefs();
                },
            ));
        }

        if s.app.tag_filter.len() > 1 {
            let clear_visual = row()
                .key("sb-tag-flt-clear")
                .min_w(24.0)
                .min_h(24.0)
                .px(6.0)
                .py(2.0)
                .center()
                .radius(t.r_row)
                .hover_fill(crate::ui::row_hover(t))
                .child(text("Clear").font(k.ty.small).color(t.muted));
            pills = pills.child(sheet_button(
                clear_visual,
                "Clear tag filters",
                false,
                k,
                |st: &mut DesktopState| {
                    st.app.tag_filter.clear();
                    st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
                    st.save_prefs();
                },
            ));
        }
        Some(pills)
    } else {
        None
    };

    (search_row, active_tag_pills)
}

#[cfg(test)]
mod tests {
    use pp_state::SidebarTab;
    use rune::{Env, Key, KeyEvent, Mods, Runtime, TextStyle, el, text};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;

    #[inline(never)]
    fn run_demo(configure: impl FnOnce(&mut DesktopState)) -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        configure(&mut st);
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn step(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn send_key(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        rt.key(KeyEvent { key, mods });
        step(rt, clock);
    }

    fn send_global_key(rt: &mut Runtime<DesktopState>, key: Key, mods: Mods, clock: &mut f64) {
        let ev = KeyEvent { key, mods };
        rt.update(move |st, tx| {
            assert!(crate::keys::on_key(st, &ev, tx), "global shortcut must run");
        });
        step(rt, clock);
    }

    #[inline(never)]
    fn measure_text_width(sample: &str, style: TextStyle) -> f32 {
        fn view(st: &(String, TextStyle), _cx: &mut rune::Cx<(String, TextStyle)>) -> rune::El {
            el().child(text(st.0.as_str()).key("measure").font(st.1))
        }
        let mut rt = Runtime::new(
            (sample.to_string(), style),
            view,
            (800.0, 100.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("measure"))
            .map(|e| e.text_size.map(|sz| sz[0]).unwrap_or(e.rect[2]))
            .unwrap_or(0.0)
    }

    #[inline(never)]
    fn check_placeholder_fits(sidebar_w: f32, tags: Vec<String>, label: &str) {
        let rt = run_demo(|st| {
            st.sidebar_pane.set_width(sidebar_w);
            st.app.tag_filter = tags;
            st.sidebar_search_edit.clear();
            st.app.sidebar_search.clear();
        });
        assert_no_horizontal_overflow(&rt, "sidebar-search-row", label);

        let all = rt.elements();
        let search_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-input"))
            .expect("sidebar-search-input must render");
        let input_el = all
            .iter()
            .find(|e| {
                if e.exiting || e.key.as_deref() != Some("input") {
                    return false;
                }
                let mut cur = e.parent;
                while let Some(p) = cur {
                    if p == search_idx {
                        return true;
                    }
                    cur = all[p].parent;
                }
                false
            })
            .expect("inner input of sidebar-search-input must render");

        let box_w = input_el.rect[2] - input_el.inset[0] - input_el.inset[2];
        let placeholder = input_el
            .accessible_name
            .clone()
            .or_else(|| input_el.label.clone())
            .expect("search input must expose placeholder or accessible name");
        let style = input_el
            .text_style
            .as_ref()
            .map(|ts| TextStyle::new(ts.size, ts.weight).lh(ts.line_height))
            .unwrap_or_else(|| TextStyle::new(13.0, 400.0).lh(16.0));
        let text_w = measure_text_width(&placeholder, style);
        assert!(
            text_w <= box_w + 0.5,
            "SA-05 ({label}): placeholder {placeholder:?} clips in search box (text_w={text_w:.1} > box_w={box_w:.1})"
        );
    }

    #[test]
    fn b226b_sa05_placeholder_fits_without_clipping_with_tag_filter() {
        check_placeholder_fits(300.0, Vec::new(), "default-300-no-tags");
        check_placeholder_fits(300.0, vec!["polish".to_string()], "default-300-one-tag");
        check_placeholder_fits(
            300.0,
            vec!["polish".to_string(), "urgent".to_string()],
            "default-300-two-tags",
        );
        check_placeholder_fits(220.0, vec!["polish".to_string()], "min-220-one-tag");
    }

    #[inline(never)]
    fn check_p002_down_and_esc() {
        let mut rt = run_demo(|st| {
            st.app.sidebar_tab = SidebarTab::Priority;
            st.quiet_expanded = true;
            let sample_word = st
                .app
                .sessions
                .iter()
                .find(|s| !s.is_archived())
                .expect("demo has an active session")
                .display_title()
                .split_whitespace()
                .next()
                .unwrap_or("session")
                .to_string();
            st.sidebar_search_edit.replace_text(&sample_word);
            st.app.sidebar_search = sample_word;
            st.app.multi_selected.insert(101);
        });
        let mut clock = 1.0;

        // Focus search field by clicking it (as a person does)
        rt.click("sidebar-search-input");
        step(&mut rt, &mut clock);
        assert!(
            rt.state.sidebar_search_edit.focused,
            "search input must be focused after click; presented={:?}",
            rt.presented_focus_key()
        );

        // ArrowDown moves focus into the first visible session row in the list
        send_key(&mut rt, Key::Down, Mods::NONE, &mut clock);
        let focused = rt.presented_focus_key().map(str::to_owned);
        assert!(
            focused
                .as_deref()
                .is_some_and(|k| k.starts_with("sess-main-")),
            "P-002: ArrowDown from search input must focus a session row, got {focused:?}"
        );

        // Focus search field again; Escape clears the search without clearing multi_selected
        rt.click("sidebar-search-input");
        step(&mut rt, &mut clock);
        send_key(&mut rt, Key::Escape, Mods::NONE, &mut clock);
        assert!(
            rt.state.sidebar_search_edit.text.is_empty() && rt.state.app.sidebar_search.is_empty(),
            "P-002: Escape on non-empty search input must clear search"
        );
        assert!(
            rt.state.app.multi_selected.contains(&101),
            "P-002: Escape clearing search must not also clear multi_selected"
        );

        // Enter on empty search moves focus into the list without switching session
        let active_before = rt.state.app.active_session;
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        let focused_after_enter = rt.presented_focus_key().map(str::to_owned);
        assert!(
            focused_after_enter
                .as_deref()
                .is_some_and(|k| k.starts_with("sess-main-")),
            "P-002: Enter on empty search must focus first session row, got {focused_after_enter:?}"
        );
        assert_eq!(
            rt.state.app.active_session, active_before,
            "P-002: Enter on empty search focuses the list without switching sessions"
        );
    }

    #[inline(never)]
    fn check_p002_enter_opens_first_match() {
        let mut rt = run_demo(|st| {
            st.app.sidebar_tab = SidebarTab::Priority;
            st.app.active_session = Some(101);
            st.quiet_expanded = true;
            // Search for a session other than 101
            let target = st
                .app
                .sessions
                .iter()
                .find(|s| !s.is_archived() && s.id != 101)
                .expect("demo has another session")
                .clone();
            let q = target.id.to_string();
            st.sidebar_search_edit.replace_text(&q);
            st.app.sidebar_search = q;
        });
        let expected_id = pp_state::filter_sessions(&rt.state.app)
            .first()
            .expect("matching session")
            .id;
        let mut clock = 1.0;

        rt.click("sidebar-search-input");
        step(&mut rt, &mut clock);
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);

        assert_eq!(
            rt.state.app.active_session,
            Some(expected_id),
            "P-002: Enter while searching must open the first matching session"
        );
    }

    #[test]
    fn b226b_p002_down_moves_into_list_and_esc_clears() {
        check_p002_down_and_esc();
        check_p002_enter_opens_first_match();
    }

    #[inline(never)]
    fn check_p003_handoff_opens_find() {
        let mut rt = run_demo(|st| {
            st.app.active_session = Some(101);
            st.sidebar_search_edit.replace_text("migration");
            st.app.sidebar_search = "migration".to_string();
        });
        let mut clock = 1.0;

        assert_no_horizontal_overflow(&rt, "sidebar-panel", "p003-handoff");
        let btn = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-find-messages"))
            .expect("P-003: Search messages in this session button must render while searching with an open session");
        assert!(btn.focusable, "P-003: hand-off button must be focusable");
        assert_eq!(btn.role, "button", "P-003: hand-off must have button role");
        assert_eq!(
            btn.accessible_name.or(btn.label).as_deref(),
            Some("Search messages in this session")
        );

        rt.click("sidebar-search-find-messages");
        step(&mut rt, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::Find),
            "P-003: clicking hand-off must open Overlay::Find"
        );
        assert_eq!(
            rt.state.find_query, "migration",
            "P-003: Overlay::Find must receive the sidebar search query"
        );
    }

    #[inline(never)]
    fn check_p003_hidden_without_open_session_or_query() {
        let rt_home = run_demo(|st| {
            st.app.active_session = None;
            st.sidebar_search_edit.replace_text("migration");
            st.app.sidebar_search = "migration".to_string();
        });
        assert!(
            !rt_home
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-find-messages")),
            "P-003: hand-off must stay hidden when no session is open"
        );

        let rt_empty_query = run_demo(|st| {
            st.app.active_session = Some(101);
            st.sidebar_search_edit.clear();
            st.app.sidebar_search.clear();
        });
        assert!(
            !rt_empty_query
                .elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-find-messages")),
            "P-003: hand-off must stay hidden when search query is empty"
        );
    }

    #[test]
    fn b226b_p003_find_messages_handoff_opens_find_with_query() {
        check_p003_handoff_opens_find();
        check_p003_hidden_without_open_session_or_query();
    }

    #[test]
    fn b226b_x51_alt_number_ignores_search() {
        let mut rt = run_demo(|st| {
            st.app.show_session_tabs = true;
            st.app.active_session = None;
        });
        let ordered_before: Vec<u64> = rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert!(ordered_before.len() >= 2, "demo must have at least 2 sessions");
        let first_id = ordered_before[0];
        let last_id = *ordered_before.last().unwrap();

        let mut clock = 1.0;
        let query = last_id.to_string();
        rt.update(move |st, _| {
            st.sidebar_search_edit.replace_text(&query);
            st.app.sidebar_search = query;
        });
        step(&mut rt, &mut clock);

        // Shortcut order and session tabs ignore sidebar search
        let ordered_during: Vec<u64> = rt
            .state
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            ordered_during, ordered_before,
            "X-51: ordered_sessions_for_shortcuts must ignore sidebar_search"
        );
        let tab_key = format!("session-tab-{first_id}");
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some(tab_key.as_str())),
            "X-51: session tab strip must still show first workspace session during search"
        );

        // Alt+1 selects ordered_before[0], NOT the sole search match last_id
        send_global_key(&mut rt, Key::Text("1".into()), Mods::ALT, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(first_id),
            "X-51: Alt+1 must jump to workspace session #1, ignoring sidebar search"
        );
    }

    #[test]
    fn b226b_p001_search_highlights_title_match() {
        assert_eq!(super::find_match_byte_range("Fix API timeout", "api"), Some((4, 7)));
        assert_eq!(super::find_match_byte_range("Fix API timeout", "  API  "), Some((4, 7)));
        assert_eq!(super::find_match_byte_range("Fix API timeout", ""), None);
        assert_eq!(super::find_match_byte_range("Fix API timeout", "xyz"), None);

        // Non-ASCII case-folding safety (Turkish İ expands in lowercase; must keep valid char bounds)
        let title = "İstanbul API";
        let range = super::find_match_byte_range(title, "api").expect("matches after non-ASCII");
        assert_eq!(&title[range.0..range.1], "API");

        let rt = run_demo(|st| {
            st.app.sidebar_tab = SidebarTab::Priority;
            st.quiet_expanded = true;
            let first = st
                .app
                .sessions
                .iter()
                .find(|s| !s.is_archived())
                .expect("demo session");
            let word = first
                .display_title()
                .split_whitespace()
                .next()
                .unwrap_or("session")
                .to_string();
            st.sidebar_search_edit.replace_text(&word);
            st.app.sidebar_search = word;
        });
        assert_no_horizontal_overflow(&rt, "sidebar-grouped-list", "p001-title-highlight");
    }

    fn a11y20_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y20_has_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    color,
                    ..
                } if *width > 0.0 && a11y20_color_close(*color, ring_color)
            )
        })
    }

    fn a11y20_tab_until_key(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
    ) -> bool {
        for _ in 0..80 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            *clock += 0.05;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    #[test]
    fn the_tag_filter_goes_with_session_tags() {
        let shown = |rt: &Runtime<DesktopState>| {
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("sidebar-tag-filter-btn"))
        };
        let mut rt = run_demo(|_| {});
        assert!(shown(&rt));
        rt.update(|s, _| s.app.server_meta.extensions = vec!["pocket-prompt".into()]);
        for step in 0..4 {
            rt.frame(2.0 + f64::from(step) * 0.5);
        }
        assert!(!shown(&rt));
    }

    #[inline(never)]
    fn check_tag_pill_return_removes_one() -> Vec<String> {
        let mut failures = Vec::new();
        let mut rt = run_demo(|st| {
            st.app.tag_filter = vec!["polish".to_string(), "urgent".to_string()];
        });
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&rt.state)
            .c
            .border_focus;
        let mut clock = 1.0;

        assert_no_horizontal_overflow(&rt, "sidebar-active-tag-filters", "X-299 active tag pills");

        let expected = [
            ("sb-tag-flt-0-polish", "#polish, remove filter"),
            ("sb-tag-flt-1-urgent", "#urgent, remove filter"),
            ("sb-tag-flt-clear", "Clear tag filters"),
        ];
        for (key, want_name) in expected {
            let Some(el) = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            else {
                failures.push(format!("X-299: missing element `{key}`"));
                continue;
            };
            if el.role != "button" {
                failures.push(format!("X-299: `{key}` role must be `button`, got {:?}", el.role));
            }
            if !el.focusable {
                failures.push(format!("X-299: `{key}` must be focusable (Tab stop)"));
            }
            let got_name = el.accessible_name.or(el.label).unwrap_or_default();
            if got_name != want_name {
                failures.push(format!(
                    "X-299: `{key}` name must be {want_name:?}, got {got_name:?}"
                ));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "X-299: `{key}` rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
        }

        for issue in rt.a11y_audit() {
            if issue
                .key
                .as_deref()
                .is_some_and(|k| k.starts_with("sb-tag-flt-") || k == "sidebar-active-tag-filters")
            {
                failures.push(format!(
                    "X-299: a11y audit issue on {:?} ({:?}): {}",
                    issue.key, issue.rule, issue.detail
                ));
            }
        }

        if !a11y20_tab_until_key(&mut rt, "sb-tag-flt-0-polish", &mut clock) {
            failures.push("X-299: Tab did not reach `sb-tag-flt-0-polish`".into());
        } else {
            if !a11y20_has_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-299: focused `sb-tag-flt-0-polish` must paint kit focus ring".into());
            }
            send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
            if rt.state.app.tag_filter != vec!["urgent".to_string()] {
                failures.push(format!(
                    "X-299: Return on `sb-tag-flt-0-polish` must remove `polish`, got {:?}",
                    rt.state.app.tag_filter
                ));
            }
        }

        failures
    }

    #[inline(never)]
    fn check_tag_clear_space_clears_all() -> Vec<String> {
        let mut failures = Vec::new();
        let mut rt = run_demo(|st| {
            st.app.tag_filter = vec!["polish".to_string(), "urgent".to_string()];
        });
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&rt.state)
            .c
            .border_focus;
        let mut clock = 1.0;

        if !a11y20_tab_until_key(&mut rt, "sb-tag-flt-clear", &mut clock) {
            failures.push("X-299: Tab did not reach `sb-tag-flt-clear`".into());
        } else {
            if !a11y20_has_focus_ring(&mut rt, clock, ring_color) {
                failures.push("X-299: focused `sb-tag-flt-clear` must paint kit focus ring".into());
            }
            send_key(&mut rt, Key::Text(" ".into()), Mods::NONE, &mut clock);
            if !rt.state.app.tag_filter.is_empty() {
                failures.push(format!(
                    "X-299: Space on `sb-tag-flt-clear` must clear all tags, got {:?}",
                    rt.state.app.tag_filter
                ));
            }
        }

        failures
    }

    #[test]
    fn a11y20_x299_tag_filter_pills_named_and_tab_stops() {
        let mut failures = Vec::new();
        failures.extend(check_tag_pill_return_removes_one());
        failures.extend(check_tag_clear_space_clears_all());
        assert!(
            failures.is_empty(),
            "A11Y-20 X-299 tag filter pill failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    #[inline(never)]
    fn check_sm01_return_on_search_clear() {
        const TAB_BOUND: usize = 400;
        let mut rt = run_demo(|st| {
            st.apply_scene("home");
            st.app.active_session = None;
            st.app.sidebar_tab = SidebarTab::Recent;
            st.sidebar_search_edit.clear();
            st.app.sidebar_search.clear();
        });
        let mut clock = 1.0;

        let height_before = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-input"))
            .expect("sidebar-search-input must render")
            .rect[3];

        // Set a search query that matches at least one visible session.
        let query = rt
            .state
            .app
            .sessions
            .iter()
            .find(|s| !s.is_archived())
            .expect("demo has an active session")
            .display_title()
            .split_whitespace()
            .next()
            .unwrap_or("session")
            .to_string();
        rt.update(move |st, _| {
            st.sidebar_search_edit.replace_text(&query);
            st.app.sidebar_search = query;
        });
        step(&mut rt, &mut clock);

        assert!(
            !pp_state::filter_sessions(&rt.state.app).is_empty(),
            "SM-01: search query must match at least one session"
        );

        let height_after = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-input"))
            .expect("sidebar-search-input must render")
            .rect[3];
        assert!(
            (height_after - height_before).abs() < 0.1,
            "SM-01: sidebar-search-input height must stay unchanged ({height_before:.1} vs {height_after:.1})"
        );

        let clear_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("sidebar-search-clear"))
            .expect("SM-01: sidebar-search-clear must render when query is non-empty");
        let clear_rect = clear_el.rect;
        assert_eq!(clear_el.role, "button", "SM-01: clear button must have role button");
        assert!(clear_el.focusable, "SM-01: clear button must be focusable");
        let clear_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("sidebar-search-clear"))
            .collect();

        // Focus search field, then Tab onto sidebar-search-clear.
        rt.click("sidebar-search-input");
        step(&mut rt, &mut clock);

        let mut tabs = None;
        for count in 1..=TAB_BOUND {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("sidebar-search-clear") {
                eprintln!("swfix1 sm01 tab_to(sidebar-search-clear): {count} tabs");
                tabs = Some(count);
                break;
            }
        }
        assert!(
            tabs.is_some(),
            "SM-01: Tab must reach sidebar-search-clear within {TAB_BOUND} tabs"
        );

        // Pressing Return on focused sidebar-search-clear must clear the search,
        // open NO session, and move focus back to the search field.
        send_key(&mut rt, Key::Enter, Mods::NONE, &mut clock);
        assert!(
            rt.state.sidebar_search_edit.text.is_empty() && rt.state.app.sidebar_search.is_empty(),
            "SM-01: Return on sidebar-search-clear must clear the search (active_session={:?})",
            rt.state.app.active_session
        );
        assert_eq!(
            rt.state.app.active_session, None,
            "SM-01: Return on sidebar-search-clear must not open the first session"
        );
        assert!(
            rt.state.sidebar_search_edit.focused,
            "SM-01: after clearing, focus must go to the search field (presented={:?})",
            rt.presented_focus_key()
        );
        assert!(
            clear_rect[2] >= 23.9 && clear_rect[3] >= 23.9,
            "SM-01: sidebar-search-clear hit area {:?} must be at least 24x24 pt",
            clear_rect
        );
        assert!(
            clear_issues.is_empty(),
            "SM-01: sidebar-search-clear must have 0 a11y audit issues: {clear_issues:?}"
        );
    }

    #[test]
    fn swfix1_sm01_return_on_search_clear_clears_and_opens_nothing() {
        check_sm01_return_on_search_clear();
    }
}
