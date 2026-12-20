
use pp_state::{
    AppAction, InspectorTab, PeopleTab, RoomState,
};
use rune::{Color, Cursor, El, Tx, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_toggle};

use super::super::util::{format_clock_hm, truncate_chars};
use super::reactions::{append_reaction_controls, append_reaction_pills};

#[allow(clippy::too_many_arguments)]
pub(super) fn render_answer_actions(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    model: Option<&str>,
    at: Option<u64>,
    full_markdown: String,
    quote_source: String,
    has_ask_someone: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let is_pinned = room.is_pinned_entry(entry_id);
    let my_uid = s.app.user.id.as_str();
    let rx_picker_key = format!("rxpick:{conv_id}:{entry_id}");
    let rx_picker_open = s.app.expanded_tools.contains(&rx_picker_key);

    let mut bar = row()
        .key(format!("{pane_key}-act-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(5.0)
        .pt(3.0)
        .flex_wrap();

    bar = append_reaction_pills(bar, room, conv_id, entry_id, my_uid, pane_key, k, t);
    for item in crate::ui::layout_slots::Group::Reply.visible(s) {
        match item.id {
            "core:time" => {
                if let Some(ts) = at {
                    bar = bar.child(
                        text(format_clock_hm(ts))
                            .key(format!("{pane_key}-act-{entry_id}-ts"))
                            .font(k.ty.small)
                            .color(t.faint),
                    );
                }
            }
            "core:react" => {
                bar = append_reaction_controls(
                    bar,
                    s,
                    conv_id,
                    entry_id,
                    &rx_picker_key,
                    rx_picker_open,
                    pane_key,
                    k,
                    t,
                );
            }
            "core:discuss" => {
                let discuss_quote = if quote_source.is_empty() {
                    format!("Entry #{entry_id}")
                } else {
                    quote_source.clone()
                };
                bar = bar.child(
                    action_icon_btn(
                        format!("{pane_key}-act-{entry_id}-discuss"),
                        "Discuss in People side chat",
                        &icons::CHAT,
                        t.muted,
                        Color::TRANSPARENT,
                        k,
                        t,
                    )
                    .on_press(move |state: &mut DesktopState| {
                        state.app.people_quote = Some((entry_id, discuss_quote.clone()));
                        state.app.people_tab = PeopleTab::Chat;
                        if state.app.inspector != InspectorTab::People {
                            state.open_inspector(InspectorTab::People);
                        }
                    }),
                );
            }
            "core:pin" => {
                let (pin_label, pin_body) = if is_pinned {
                    (
                        "Pinned, unpin message",
                        row()
                            .key(format!("{pane_key}-act-{entry_id}-pin"))
                            .help("Unpin message")
                            .h(24.0)
                            .min_w(24.0)
                            .px(6.0)
                            .items_center()
                            .gap(4.5)
                            .radius(6.0)
                            .fill(t.brand_soft)
                            .hover_fill(t.card_raised)
                            .press_fill(k.c.pressed)
                            .child(icons::svg(&icons::PIN, 13.5, t.brand).a11y_hidden())
                            .child(text("Pinned").font(k.ty.small_medium).color(t.brand)),
                    )
                } else {
                    (
                        "Pin message",
                        row()
                            .key(format!("{pane_key}-act-{entry_id}-pin"))
                            .help("Pin message")
                            .h(24.0)
                            .min_w(24.0)
                            .px(6.0)
                            .center()
                            .radius(6.0)
                            .fill(Color::TRANSPARENT)
                            .hover_fill(t.card_raised)
                            .press_fill(k.c.pressed)
                            .child(icons::svg(&icons::PIN, 13.5, t.muted).a11y_hidden()),
                    )
                };
                bar = bar.child(sheet_toggle(
                    pin_body,
                    pin_label,
                    None,
                    is_pinned,
                    k,
                    move |state: &mut DesktopState| {
                        state.dispatch(AppAction::TogglePin {
                            id: conv_id,
                            entry_id,
                        });
                    },
                ));
            }
            "core:copy" if !full_markdown.is_empty() => {
                let copy_payload = full_markdown.clone();
                bar = bar.child(
                    action_chip_icon(
                        format!("{pane_key}-act-{entry_id}-copy"),
                        "Copy reply as Markdown",
                        "Copy reply as Markdown",
                        &icons::COPY,
                        "Copy",
                        t.muted,
                        Color::TRANSPARENT,
                        k,
                        t,
                    )
                    .on_press(
                        move |state: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(copy_payload.clone());
                            state.app.push_notice("info", "Copied reply");
                        },
                    ),
                );
            }
            "ext:ask-someone:ask" if has_ask_someone && !full_markdown.is_empty() => {
                let first_80 = truncate_chars(
                    &full_markdown
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join(" "),
                    80,
                );
                let prompt = format!(
                    "Use ask_someone to write a question for someone who has not seen this chat, about your answer that starts \"{first_80}\". Give them the background they need to answer."
                );
                bar = bar.child(
                    action_chip_icon(
                        format!("{pane_key}-act-{entry_id}-ask-someone"),
                        "Ask someone, draft a question about this reply",
                        "Draft an Ask Someone question about this reply",
                        &icons::HELP,
                        "Ask someone",
                        t.muted,
                        Color::TRANSPARENT,
                        k,
                        t,
                    )
                    .on_press(move |state: &mut DesktopState| {
                        insert_prompt_at_caret(state, &prompt);
                        state
                            .app
                            .push_notice("info", "Inserted ask_someone prompt in composer");
                    }),
                );
            }
            _ => {}
        }
    }

    // More button -> opens Overlay::MessageActions { entry_id }
    bar = bar.child(
        action_chip_icon(
            format!("{pane_key}-act-{entry_id}-more"),
            "More message actions",
            "More message actions",
            &icons::MORE,
            "More",
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
        .on_press(move |state: &mut DesktopState| {
            state.open_overlay(Overlay::MessageActions { entry_id });
        }),
    );

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        bar = bar.child(el().grow(1.0)).child(
            text(m)
                .key(format!("{pane_key}-act-{entry_id}-model"))
                .font(k.ty.small)
                .color(t.faint)
                .truncate(),
        );
    }

    bar
}

fn insert_prompt_at_caret(state: &mut DesktopState, prompt: &str) {
    let text_len = state.composer_edit.text.len();
    let mut pos = state.composer_edit.focus.min(text_len);
    while pos > 0 && !state.composer_edit.text.is_char_boundary(pos) {
        pos -= 1;
    }
    state.composer_edit.set_selection(pos, pos);

    let before = &state.composer_edit.text[..pos];
    let after = &state.composer_edit.text[pos..];

    let prefix = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else if before.ends_with(char::is_whitespace) {
        ""
    } else if after.is_empty() {
        "\n\n"
    } else {
        " "
    };

    let suffix = if after.is_empty()
        || after.starts_with("\n\n")
        || after.starts_with(char::is_whitespace)
    {
        ""
    } else if before.is_empty() {
        "\n\n"
    } else {
        " "
    };

    let insertion = format!("{prefix}{prompt}{suffix}");
    state.insert_composer_text(&insertion);
}

pub(super) fn action_icon_btn(
    key: String,
    tooltip: &'static str,
    glyph: &'static rune::Icon,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let body = kit_focus_ring(
        row()
            .key(key)
            .help(tooltip)
            .h(24.0)
            .min_w(24.0)
            .px(6.0)
            .center()
            .radius(6.0)
            .fill(bg)
            .hover_fill(t.card_raised)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .hit()
            .child(icons::svg(glyph, 13.5, fg).a11y_hidden()),
        k,
    );
    headless::Button::new(body)
        .label(tooltip)
        .press_on_return(true)
        .build()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn action_chip_icon(
    key: String,
    accessible_name: &'static str,
    tooltip: &'static str,
    glyph: &'static rune::Icon,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let body = kit_focus_ring(
        row()
            .key(key)
            .help(tooltip)
            .h(24.0)
            .min_w(24.0)
            .px(6.0)
            .items_center()
            .gap(4.5)
            .radius(6.0)
            .fill(bg)
            .hover_fill(t.card_raised)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .hit()
            .child(icons::svg(glyph, 13.5, fg).a11y_hidden())
            .child(text(label).font(k.ty.small_medium).color(fg)),
        k,
    );
    headless::Button::new(body)
        .label(accessible_name)
        .press_on_return(true)
        .build()
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        ClientBlock, ClientEntry, ConversationHeader, SessionListItem,
    };
    use pp_state::RoomState;
    use rune::{Env, Runtime};

    use crate::app_state::DesktopState;

    fn make_ask_someone_state(reply_text: &str) -> DesktopState {
        let mut room = RoomState {
            header: ConversationHeader {
                id: 101,
                kind: "session".into(),
                title: "Ask someone test".into(),
                cwd: "/tmp/repo".into(),
                ..ConversationHeader::default()
            },
            ..RoomState::default()
        };
        let entry = ClientEntry::Assistant {
            id: 7,
            blocks: vec![ClientBlock::Text {
                text: reply_text.into(),
            }],
            stop_reason: Some("stop".into()),
            error: None,
            model: Some("claude-sonnet-4-6".into()),
            provider: None,
            at: Some(1_765_970_000_000),
            partial: None,
        };
        room.order.push(7);
        room.entries.insert(7, entry);

        let mut st = DesktopState::new(None, None);
        st.app.user.id = "u-me".into();
        st.app.user.name = "Tester".into();
        st.app.user.role = "owner".into();
        st.app.server_meta.extensions.push("ask-someone.ts".into());
        st.app
            .server_meta
            .extra
            .insert("collab".into(), serde_json::json!(2));
        st.app.sessions.push(SessionListItem {
            id: 101,
            title: Some("Ask someone test".into()),
            cwd: "/tmp/repo".into(),
            ..SessionListItem::default()
        });
        st.app.rooms.insert(101, room);
        st.app.active_session = Some(101);
        st
    }

    fn run_ui(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        for step in 0..3 {
            rt.frame(step as f64 * 0.1);
        }
        rt
    }

    #[test]
    fn layout_slots_reply_updates_memoized_answers_and_keeps_reactions_and_more() {
        use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
        for viewport in [(740.0, 620.0), (1440.0, 900.0)] {
            let mut st = make_ask_someone_state("Existing answer");
            st.app
                .rooms
                .get_mut(&101)
                .unwrap()
                .reactions
                .insert("7".into(), [("👍".into(), vec!["u-me".into()])].into());
            let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(0.25);
            let has = |rt: &Runtime<DesktopState>, key: &str| {
                rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.key.as_deref() == Some(key))
            };
            assert!(has(&rt, "primary-act-7-react"));
            rt.update(|st, _| {
                st.app.reply_layout.order = ["core:copy", "core:more", "core:time"]
                    .map(str::to_string)
                    .to_vec();
                st.app.reply_layout.hidden = ["core:react", "core:more", "ext:ask-someone:ask"]
                    .map(str::to_string)
                    .into();
            });
            rt.frame(0.5);
            rt.frame(0.75);
            assert!(!has(&rt, "primary-act-7-react"));
            assert!(!has(&rt, "primary-act-7-ask-someone"));
            assert!(has(&rt, "primary-act-7-rx-0"));
            assert!(has(&rt, "primary-act-7-more"));
            let copy = rect_of(&rt, "primary-act-7-copy");
            let time = rect_of(&rt, "primary-act-7-ts");
            assert!(copy[0] < time[0] || copy[1] + copy[3] <= time[1]);
            assert_no_horizontal_overflow(&rt, "primary-act-7", "custom reply actions");
            rt.update(|st, _| st.app.reply_layout = Default::default());
            rt.frame(1.0);
            assert!(has(&rt, "primary-act-7-react"));
            assert!(has(&rt, "primary-act-7-ask-someone"));
        }
    }

    #[test]
    fn b107c_p076_ask_someone_inserts_at_caret_keeping_draft() {
        // End of draft: keeps "abc" and appends prompt.
        let mut st = make_ask_someone_state("Migration plan for the SQLite schema.");
        st.composer_edit.replace_text("abc");
        st.app.set_active_draft("abc".into());
        let mut rt = run_ui(st);

        rt.click("primary-act-7-ask-someone");
        rt.frame(0.4);

        let text = rt.state.composer_edit.text.clone();
        assert!(
            text.contains("abc"),
            "P-076: Ask someone must keep existing draft \"abc\", got: {text:?}"
        );
        assert!(
            text.contains("Use ask_someone to write a question"),
            "P-076: Ask someone must insert the prompt, got: {text:?}"
        );
        assert_eq!(rt.state.app.active_draft(), text);

        // Caret in the middle of a draft: inserts between the two halves.
        let mut st_mid = make_ask_someone_state("Migration plan for the SQLite schema.");
        st_mid.composer_edit.replace_text("hello world");
        st_mid.composer_edit.set_selection(6, 6);
        st_mid.app.set_active_draft("hello world".into());
        let mut rt_mid = run_ui(st_mid);

        rt_mid.click("primary-act-7-ask-someone");
        rt_mid.frame(0.4);

        let mid_text = rt_mid.state.composer_edit.text.clone();
        assert!(
            mid_text.starts_with("hello Use ask_someone"),
            "P-076: middle caret insert must preserve prefix, got: {mid_text:?}"
        );
        assert!(
            mid_text.ends_with(" world"),
            "P-076: middle caret insert must preserve suffix, got: {mid_text:?}"
        );

        // Empty draft: inserts cleanly with no leading whitespace.
        let st_empty = make_ask_someone_state("Migration plan for the SQLite schema.");
        let mut rt_empty = run_ui(st_empty);

        rt_empty.click("primary-act-7-ask-someone");
        rt_empty.frame(0.4);

        let empty_text = rt_empty.state.composer_edit.text.clone();
        assert!(
            empty_text.starts_with("Use ask_someone to write a question"),
            "P-076: empty draft insert must start directly with prompt, got: {empty_text:?}"
        );

        // Caret at start: keeps existing text after prompt.
        let mut st_start = make_ask_someone_state("Migration plan for the SQLite schema.");
        st_start.composer_edit.replace_text("abc");
        st_start.composer_edit.set_selection(0, 0);
        st_start.app.set_active_draft("abc".into());
        let mut rt_start = run_ui(st_start);

        rt_start.click("primary-act-7-ask-someone");
        rt_start.frame(0.4);

        let start_text = rt_start.state.composer_edit.text.clone();
        assert!(
            start_text.starts_with("Use ask_someone") && start_text.ends_with("\n\nabc"),
            "P-076: start caret insert must keep existing draft after prompt, got: {start_text:?}"
        );

        // Active selection over draft: collapses to caret so existing draft is never wiped.
        let mut st_sel = make_ask_someone_state("Migration plan for the SQLite schema.");
        st_sel.composer_edit.replace_text("abc");
        st_sel.composer_edit.set_selection(0, 3);
        st_sel.app.set_active_draft("abc".into());
        let mut rt_sel = run_ui(st_sel);

        rt_sel.click("primary-act-7-ask-someone");
        rt_sel.frame(0.4);

        let sel_text = rt_sel.state.composer_edit.text.clone();
        assert!(
            sel_text.starts_with("abc\n\nUse ask_someone"),
            "P-076: active selection must not wipe draft \"abc\", got: {sel_text:?}"
        );
    }

    fn x284_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn x284_has_kit_focus_ring(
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
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && x284_color_close(*color, ring_color)
            )
        })
    }

    #[inline(never)]
    fn x284_check_pin_state(pinned: bool, activate_key: rune::Key, label: &str) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = make_ask_someone_state("Pinned answer body for X-284.");
        st.cmd_tx = Some(tx);
        if pinned && let Some(room) = st.app.rooms.get_mut(&101) {
            room.pins.push(pp_protocol::types::PinItem {
                entry_id: Some(7),
                chat_id: None,
                by: None,
                at: None,
            });
        }
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_ui(st);
        while rx.try_recv().is_ok() {}

        let audit = rt.a11y_audit();

        let pin = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-act-7-pin"))
            .expect("X-284: primary-act-7-pin must render");
        assert_eq!(pin.role, "button", "X-284 ({label}): pin must have role button");
        assert!(pin.focusable, "X-284 ({label}): pin must be a Tab stop");
        assert!(
            pin.rect[2] >= 24.0 && pin.rect[3] >= 24.0,
            "X-284 ({label}): pin must be >= 24x24 pt, got {:.1}x{:.1}",
            pin.rect[2],
            pin.rect[3]
        );
        let name = pin.accessible_name.or(pin.label).unwrap_or_default();
        if pinned {
            assert_eq!(
                name, "Pinned, unpin message",
                "X-284 ({label}): pinned accessible name must be \"Pinned, unpin message\""
            );
        } else {
            assert_eq!(
                name, "Pin message",
                "X-284 ({label}): unpinned accessible name must be \"Pin message\""
            );
        }

        let pin_issues: Vec<_> = audit
            .iter()
            .filter(|i| i.key.as_deref() == Some("primary-act-7-pin"))
            .collect();
        assert!(
            pin_issues.is_empty(),
            "X-284 ({label}): primary-act-7-pin must have zero a11y_audit issues, got {pin_issues:#?}"
        );

        let mut clock = 0.5;
        let mut reached = false;
        for _ in 0..120 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("primary-act-7-pin") {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-284 ({label}): Tab must reach primary-act-7-pin"
        );
        clock += 0.05;
        assert!(
            x284_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-284 ({label}): focused primary-act-7-pin must paint the kit focus ring"
        );

        rt.key(rune::KeyEvent {
            key: activate_key,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);

        let mut toggled = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(pp_state::AppAction::TogglePin {
                    id: 101,
                    entry_id: 7,
                })
            ) {
                toggled = true;
            }
        }
        assert!(
            toggled,
            "X-284 ({label}): activating primary-act-7-pin must dispatch TogglePin"
        );
    }

    #[test]
    fn t128_x284_pin_action_label_in_name() {
        x284_check_pin_state(true, rune::Key::Enter, "pinned-Return");
        x284_check_pin_state(false, rune::Key::Text(" ".into()), "unpinned-Space");
    }

    #[inline(never)]
    fn a11y5_check_action_bar(activate_key: rune::Key, label: &str) {
        let mut st = make_ask_someone_state("Action bar accessibility test reply.");
        if let Some(room) = st.app.rooms.get_mut(&101) {
            let mut by_emoji = std::collections::HashMap::new();
            by_emoji.insert("👍".to_string(), vec!["u-me".to_string()]);
            room.reactions.insert("7".to_string(), by_emoji);
        }
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_ui(st);
        let audit = rt.a11y_audit();

        let keys = [
            "primary-act-7-rx-0",
            "primary-act-7-react",
            "primary-act-7-discuss",
            "primary-act-7-pin",
            "primary-act-7-copy",
            "primary-act-7-ask-someone",
            "primary-act-7-more",
        ];
        for key in keys {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("AY-05 ({label}): expected action button `{key}`"));
            assert_eq!(el.role, "button", "AY-05 ({label}): `{key}` must be role button");
            assert!(el.focusable, "AY-05 ({label}): `{key}` must be a Tab stop");
            assert!(
                el.rect[2] >= 24.0 && el.rect[3] >= 24.0,
                "AY-05 ({label}): `{key}` must be >= 24x24 pt, got {:.1}x{:.1}",
                el.rect[2],
                el.rect[3]
            );
            let issues: Vec<_> = audit
                .iter()
                .filter(|i| i.key.as_deref() == Some(key))
                .collect();
            assert!(
                issues.is_empty(),
                "AY-05 ({label}): `{key}` must have zero a11y_audit issues, got {issues:#?}"
            );
        }

        // Tab to ask-someone and activate it via keyboard.
        let mut clock = 0.5;
        let mut reached = false;
        for _ in 0..160 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("primary-act-7-ask-someone") {
                reached = true;
                break;
            }
        }
        assert!(reached, "AY-05 ({label}): Tab must reach primary-act-7-ask-someone");
        clock += 0.05;
        assert!(
            x284_has_kit_focus_ring(&mut rt, clock, ring_color),
            "AY-05 ({label}): focused primary-act-7-ask-someone must paint the kit focus ring"
        );
        rt.key(rune::KeyEvent {
            key: activate_key.clone(),
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        assert!(
            rt.state.composer_edit.text.contains("Use ask_someone"),
            "AY-05 ({label}): activating primary-act-7-ask-someone must insert prompt"
        );

        // Open reaction picker via keyboard on primary-act-7-react and verify rxopt-0.
        let mut reached_react = false;
        for _ in 0..160 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if rt.presented_focus_key() == Some("primary-act-7-react") {
                reached_react = true;
                break;
            }
        }
        assert!(reached_react, "AY-05 ({label}): Tab must reach primary-act-7-react");
        rt.key(rune::KeyEvent {
            key: activate_key,
            mods: rune::Mods::NONE,
        });
        clock += 0.05;
        rt.frame(clock);
        let rxopt = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("primary-act-7-rxopt-0"))
            .expect("AY-05: activating primary-act-7-react must open quick reaction bar");
        assert_eq!(rxopt.role, "button", "AY-05 ({label}): rxopt-0 must be role button");
        assert!(rxopt.focusable, "AY-05 ({label}): rxopt-0 must be focusable");
        assert!(
            rxopt.rect[2] >= 24.0 && rxopt.rect[3] >= 24.0,
            "AY-05 ({label}): rxopt-0 must be >= 24x24 pt, got {:.1}x{:.1}",
            rxopt.rect[2],
            rxopt.rect[3]
        );
    }

    #[test]
    fn a11y5_answer_actions_and_reactions_are_keyboard_buttons() {
        a11y5_check_action_bar(rune::Key::Enter, "Return");
        a11y5_check_action_bar(rune::Key::Text(" ".into()), "Space");
    }
}

