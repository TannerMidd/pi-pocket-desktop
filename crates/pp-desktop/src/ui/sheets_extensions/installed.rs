use pp_protocol::types::{
    ExtensionModuleRow, ExtensionUiModuleInfo, ExtensionsResponse,
};
use pp_state::AppAction;
use rune::{Color, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};

use super::widgets::{is_drop_in, resolve_selected_file, wrapped_text, icon_badge_pill, secondary_button};
use super::inspector::render_inspector_pane;

// ---------------------------------------------------------------------------
// Tab 0: Installed Extensions (2-Pane Split, h(540.0))
// ---------------------------------------------------------------------------

pub(super) fn render_installed_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let Some(ext) = s.app.extensions.as_ref() else {
        return col()
            .key("ext-installed-loading")
            .w_full()
            .h(700.0)
            .shrink()
            .min_h(0.0)
            .center()
            .gap(12.0)
            .child(
                text("Loading installed extensions…")
                    .font(k.ty.ui_medium)
                    .color(t.muted),
            )
            .child(secondary_button(
                "ext-installed-retry",
                "Load extensions",
                k,
                t,
                |st| {
                    st.dispatch(AppAction::LoadExtensions);
                },
            ));
    };

    let left_col = render_module_list_pane(s, ext, k, t);
    let right_col = render_inspector_pane(s, ext, k, t);

    row()
        .key("ext-installed-split")
        .w_full()
        .h(700.0)
        .shrink()
        .min_h(0.0)
        .child(left_col)
        .child(right_col)
}

fn render_module_list_pane(
    s: &DesktopState,
    ext: &ExtensionsResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let search_input = col()
        .key("ext-installed-search-wrap")
        .w_full()
        .child(
            TextInput::new(&s.ext_search_edit)
                .placeholder("Filter extensions…")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.ext_search_edit)
                .build(k),
        );

    let filter_pill = |code: u8, label: &'static str| -> El {
        let active = s.ext_state_filter == code;
        let body = row()
            .key(format!("ext-state-filter-{code}"))
            .min_w(32.0)
            .min_h(32.0)
            .px(12.0)
            .py(5.0)
            .items_center()
            .justify_center()
            .radius(t.r_pill)
            .fill(if active { t.brand_soft } else { t.card })
            .border(
                1.0,
                if active {
                    t.brand.alpha(0.45)
                } else {
                    t.hair
                },
            )
            .hover_fill(if active { t.brand_soft } else { k.c.hover })
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active { t.brand } else { t.muted }),
            );
        sheet_toggle(body, label, None, active, k, move |st: &mut DesktopState| {
            st.ext_state_filter = code;
        })
    };

    let filter_bar = col()
        .key("ext-list-filters")
        .w_full()
        .px(16.0)
        .py(14.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(search_input)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(filter_pill(0, "All"))
                .child(filter_pill(1, "On"))
                .child(filter_pill(2, "Off"))
                .child(el().grow(1.0))
                .child(
                    text(format!("{} total", ext.modules.len()))
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );

    let needle = s.ext_search_edit.text.trim().to_ascii_lowercase();
    let filtered: Vec<&ExtensionModuleRow> = ext
        .modules
        .iter()
        .filter(|m| {
            let state_ok = match s.ext_state_filter {
                1 => m.enabled,
                2 => !m.enabled,
                _ => true,
            };
            if !state_ok {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            m.title.to_ascii_lowercase().contains(&needle)
                || m.file.to_ascii_lowercase().contains(&needle)
                || m.summary.to_ascii_lowercase().contains(&needle)
                || m.source.to_ascii_lowercase().contains(&needle)
        })
        .collect();

    let builtins: Vec<&ExtensionModuleRow> = filtered
        .iter()
        .copied()
        .filter(|m| !is_drop_in(m))
        .collect();
    let dropins: Vec<&ExtensionModuleRow> = filtered
        .iter()
        .copied()
        .filter(|m| is_drop_in(m))
        .collect();

    let selected_file = resolve_selected_file(s, ext);
    let server_ui = &s.app.server_meta.ui;

    let mut list_inner = col().w_full().min_w(0.0).padding(14.0).gap(16.0);
    if let Some(notice) = crate::ext_ui::unseen_unsupported_notice(s) {
        let show_open_web = crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::SignInLink,
        );
        list_inner = list_inner.child(render_unsupported_ui_notice(notice, show_open_web, k, t));
    }

    if filtered.is_empty() {
        list_inner = list_inner.child(
            col().key("ext-list-empty").w_full().py(28.0).center().child(
                text(if ext.modules.is_empty() {
                    "No extensions reported by server"
                } else {
                    "No matching extensions"
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
    } else {
        if !builtins.is_empty() {
            let mut group = col().key("ext-group-builtins").w_full().min_w(0.0).gap(3.0).child(
                row()
                    .w_full()
                    .px(6.0)
                    .pb(2.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text("BUILT-IN")
                            .font(k.ty.small_medium)
                            .color(t.faint),
                    )
                    .child(
                        text(builtins.len().to_string())
                            .font(k.ty.small)
                            .color(t.faint),
                    ),
            );
            for m in builtins {
                let is_sel = selected_file.is_some_and(|sf| sf == m.file.as_str());
                group = group.child(render_module_row(m, is_sel, server_ui, k, t));
            }
            list_inner = list_inner.child(group);
        }

        let mut dropin_group = col().key("ext-group-dropins").w_full().min_w(0.0).gap(3.0).child(
            row()
                .w_full()
                .px(6.0)
                .pb(2.0)
                .items_center()
                .justify_between()
                .child(
                    text("ADDED EXTENSIONS (DROP-INS)")
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(
                    text(dropins.len().to_string())
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
        if dropins.is_empty() {
            let hint = ext
                .drop_ins
                .as_deref()
                .map(|dir| format!("No matching drop-ins in {dir}"))
                .unwrap_or_else(|| "No added drop-in extensions yet.".to_string());
            dropin_group = dropin_group.child(
                col()
                    .key("ext-dropins-empty")
                    .w_full()
                    .px(8.0)
                    .py(8.0)
                    .radius(t.r_row)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .child(wrapped_text(hint, k.ty.small, t.faint)),
            );
        } else {
            for m in dropins {
                let is_sel = selected_file.is_some_and(|sf| sf == m.file.as_str());
                dropin_group = dropin_group.child(render_module_row(m, is_sel, server_ui, k, t));
            }
        }
        list_inner = list_inner.child(dropin_group);
    }

    let scroll_list = col()
        .key("ext-module-list-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    col()
        .key("ext-list-pane")
        .w(310.0)
        .h_full()
        .min_h(0.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.hair)
        .child(filter_bar)
        .child(scroll_list)
}

fn render_unsupported_ui_notice(
    notice: crate::ext_ui::UnsupportedNotice,
    show_open_web: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let title = notice.title();
    let body = notice.body();
    let action_label = notice.action_label();
    let dismiss_label = notice.dismiss_label();
    let notice_for_dismiss = notice;

    let open_btn = sheet_button(
        row()
            .key("ext-unsupported-notice-open-web")
            .min_h(26.0)
            .px(10.0)
            .py(4.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .help("Open Pi Pocket in your browser to use extension screens")
            .child(icons::svg(&icons::EXTERNAL, 12.5, t.brand_fill_ink).a11y_hidden())
            .child(text(action_label).font(k.ty.small_medium).color(t.brand_fill_ink)),
        action_label,
        false,
        k,
        |st: &mut DesktopState| {
            crate::ext_ui::open_in_web_app(st);
        },
    );

    let dismiss_btn = sheet_button(
        row()
            .key("ext-unsupported-notice-dismiss")
            .min_h(26.0)
            .px(10.0)
            .py(4.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .help("Dismiss this notice for this server")
            .child(text(dismiss_label).font(k.ty.small_medium).color(t.text)),
        dismiss_label,
        false,
        k,
        move |st: &mut DesktopState| {
            crate::ext_ui::dismiss_unsupported_notice(st, &notice_for_dismiss);
        },
    );

    col()
        .key("ext-unsupported-ui-notice")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(t.warn_soft)
        .border(1.0, t.warn.alpha(0.45))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_start()
                .child(el().pt(2.0).child(icons::svg(&icons::EXTERNAL, 13.5, t.warn)))
                .child(text(title).font(k.ty.small_medium).color(t.warn).grow(1.0).flow()),
        )
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(body).font(k.ty.small).color(t.text).flow()),
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .flex_wrap()
                .children(show_open_web.then_some(open_btn))
                .child(dismiss_btn),
        )
}

fn render_module_row(
    m: &ExtensionModuleRow,
    selected: bool,
    server_ui: &[ExtensionUiModuleInfo],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let dot_color = if m.error.is_some() {
        t.err
    } else if m.enabled {
        t.ok
    } else {
        t.faint
    };

    let display_title = if m.title.trim().is_empty() {
        m.slug()
    } else {
        m.title.as_str()
    };

    let file_cl = m.file.clone();
    let slug_cl = m.slug().to_string();
    let has_settings = m.has_settings();
    let has_web_only_ui = crate::ext_ui::unsupported_module_for(server_ui, m.slug()).is_some();

    let mut trailing = row().gap(4.0).items_center();
    if m.error.is_some() {
        trailing = trailing.child(
            icon_badge_pill(&icons::ALERT, 12.0, t.err, t.err_soft, t)
                .key(format!("ext-row-err-{}", m.file)),
        );
    }
    if has_web_only_ui {
        trailing = trailing.child(
            icon_badge_pill(&icons::EXTERNAL, 12.0, t.warn, t.warn_soft, t)
                .key(format!("ext-row-web-badge-{}", m.file)),
        );
    }
    if has_settings {
        trailing = trailing.child(
            icon_badge_pill(&icons::SLIDERS, 12.5, t.link, t.card, t)
                .key(format!("ext-row-settings-{}", m.file)),
        );
    }

    let mut labels = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(display_title)
                .key(format!("ext-row-title-{}", m.file))
                .font(k.ty.ui_medium)
                .color(if selected { t.text } else { t.body })
                .truncate(),
        )
        .child(
            text(&m.file)
                .key(format!("ext-row-file-{}", m.file))
                .font(k.ty.mono)
                .color(t.faint)
                .truncate()
                .a11y_hidden(),
        );

    if has_web_only_ui {
        labels = labels.child(
            text(crate::ext_ui::BROWSER_PART_LINE)
                .key(format!("ext-row-web-only-{}", m.file))
                .font(k.ty.small)
                .color(t.warn)
                .truncate()
                .a11y_hidden(),
        );
    }

    let state_word = if m.error.is_some() {
        "error"
    } else if m.enabled {
        "enabled"
    } else {
        "disabled"
    };
    let row_desc = if has_web_only_ui {
        format!("{}, {state_word}, {}", m.file, crate::ext_ui::BROWSER_PART_LINE)
    } else {
        format!("{}, {state_word}", m.file)
    };

    let body = row()
        .key(format!("ext-row-{}", m.file))
        .w_full()
        .min_h(44.0)
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(if selected {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if selected {
                t.brand.alpha(0.45)
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if selected { t.brand_soft } else { k.c.hover })
        .child(
            el().size(8.0, 8.0)
                .radius(t.r_round)
                .fill(dot_color)
                .a11y_hidden(),
        )
        .child(labels)
        .child(trailing.a11y_hidden());

    sheet_button(body, display_title, false, k, move |st: &mut DesktopState| {
        st.app.selected_extension_file = Some(file_cl.clone());
        st.ext_confirm_toggle = None;
        if has_settings {
            st.dispatch(AppAction::LoadExtensionSettings(slug_cl.clone()));
        }
    })
    .description(row_desc)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{ExtensionModuleRow, ExtensionUiModuleInfo, ExtensionsResponse};
    use pp_state::ActiveModal;
    use rune::{Env, Runtime};
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn module_row(file: &str, title: &str, source: &str) -> ExtensionModuleRow {
        ExtensionModuleRow {
            file: file.to_string(),
            title: title.to_string(),
            source: source.to_string(),
            path: None,
            summary: format!("{title} extension summary"),
            enabled: true,
            required: false,
            pip: None,
            extensions: Vec::new(),
            web: None,
            error: None,
        }
    }

    fn extensions_state(
        selected_file: &str,
        role: &str,
        active_session: Option<u64>,
    ) -> (DesktopState, tokio_mpsc::UnboundedReceiver<BackendCommand>) {
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(cmd_tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = role.to_string();
        st.app.active_session = active_session;
        st.app.active_modal = Some(ActiveModal::Extensions);
        st.ext_tab = 0;
        st.app.selected_extension_file = Some(selected_file.to_string());
        st.app.extensions = Some(ExtensionsResponse {
            modules: vec![
                module_row("design.ts", "Design", "built-in"),
                module_row("change-atlas.ts", "Change Atlas", "drop-in"),
            ],
            drop_ins: None,
            guard: Default::default(),
        });
        st.app.server_meta.ui = vec![
            ExtensionUiModuleInfo {
                module: "design".to_string(),
                title: "Design".to_string(),
                url: "/x/design/1/index.js".to_string(),
                tools: Vec::new(),
            },
            ExtensionUiModuleInfo {
                module: "change-atlas".to_string(),
                title: "Change Atlas".to_string(),
                url: "/x/change-atlas/1/index.js".to_string(),
                tools: Vec::new(),
            },
        ];
        (st, cmd_rx)
    }

    #[test]
    fn b222b_extensions_sheet_marks_unsupported_ui_and_open_in_web_passes_a11y() {
        for vp in [(1280.0, 800.0), (900.0, 700.0)] {
            let (st, mut cmd_rx) = extensions_state("change-atlas.ts", "owner", Some(101));
            let mut rt = run(st, vp);

            assert!(
                rt.duplicate_keys().is_empty(),
                "Extensions modal at {vp:?} must have no duplicate keys: {:?}",
                rt.duplicate_keys()
            );
            assert_no_horizontal_overflow(
                &rt,
                "extensions-modal-card",
                &format!("extensions sheet {vp:?}"),
            );

            // Both the list row and the inspector mark the unsupported module.
            let texts: Vec<String> = rt
                .elements()
                .into_iter()
                .filter(|e| !e.exiting)
                .filter_map(|e| e.text)
                .collect();
            assert!(
                texts.iter().any(|t| t == crate::ext_ui::BROWSER_PART_LINE),
                "expected `{}` marker at {vp:?}",
                crate::ext_ui::BROWSER_PART_LINE
            );
            assert!(
                texts.iter().any(|t| t == crate::ext_ui::OPEN_IN_WEB_LABEL),
                "expected `{}` button label at {vp:?}",
                crate::ext_ui::OPEN_IN_WEB_LABEL
            );

            let btn_keys = [
                "ext-unsupported-notice-open-web",
                "ext-unsupported-notice-dismiss",
                "ext-inspector-open-web-change-atlas.ts",
            ];
            for key in btn_keys {
                assert!(
                    rt.elements()
                        .iter()
                        .any(|e| !e.exiting && e.key.as_deref() == Some(key)),
                    "button `{key}` must exist at {vp:?}"
                );
            }

            // A11y audit must report zero issues on the new buttons (name rule, role, target size).
            let a11y_issues: Vec<_> = rt
                .a11y_audit()
                .into_iter()
                .filter(|issue| {
                    issue
                        .key
                        .as_deref()
                        .is_some_and(|k| btn_keys.contains(&k))
                })
                .collect();
            assert!(
                a11y_issues.is_empty(),
                "Open in web app controls failed a11y audit at {vp:?}: {a11y_issues:#?}"
            );

            // Clicking "Open in web app" in the inspector dispatches OpenInWebApp for /s/101.
            rt.click("ext-inspector-open-web-change-atlas.ts");
            rt.frame(2.5);
            let cmd = cmd_rx
                .try_recv()
                .expect("Open in web app click must dispatch BackendCommand::OpenInWebApp");
            assert!(
                matches!(
                    cmd,
                    BackendCommand::OpenInWebApp { ref target, owner: true } if target == "/s/101"
                ),
                "unexpected command: {cmd:?}"
            );
        }

        // Non-owner with no active session targets "/" with owner = false.
        let (st, mut cmd_rx) = extensions_state("change-atlas.ts", "member", None);
        let mut rt = run(st, (1280.0, 800.0));
        rt.click("ext-unsupported-notice-open-web");
        rt.frame(2.5);
        let cmd = cmd_rx
            .try_recv()
            .expect("Notice Open in web app click must dispatch BackendCommand::OpenInWebApp");
        assert!(
            matches!(
                cmd,
                BackendCommand::OpenInWebApp { ref target, owner: false } if target == "/"
            ),
            "unexpected command for non-owner: {cmd:?}"
        );

        // Built-in with a native port ("design") has no unsupported card or Open in web app button.
        let (st, _cmd_rx) = extensions_state("design.ts", "owner", Some(101));
        let rt = run(st, (1280.0, 800.0));
        assert!(
            !rt.elements().iter().any(|e| {
                !e.exiting && e.key.as_deref() == Some("ext-inspector-open-web-design.ts")
            }),
            "native-port module must not show Open in web app in inspector"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("ext-row-web-only-design.ts")),
            "native-port module must not show unsupported marker in list"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("ext-native-port-design.ts")),
            "native-port module should show its desktop screen place"
        );

        // Dismissing the unsupported-UI notice hides it for the rest of this launch.
        let (st, _cmd_rx) = extensions_state("change-atlas.ts", "owner", Some(101));
        let mut rt = run(st, (1280.0, 800.0));
        assert!(rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("ext-unsupported-ui-notice")));
        rt.click("ext-unsupported-notice-dismiss");
        rt.frame(2.5);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("ext-unsupported-ui-notice")),
            "clicking Got it must dismiss the unsupported-UI notice for this launch"
        );
    }

    fn a11y19_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y19_has_kit_focus_ring(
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
                    && a11y19_color_close(*color, ring_color)
            )
        })
    }

    fn a11y19_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn a11y19_tab_to(
        rt: &mut Runtime<DesktopState>,
        target_key: &str,
        clock: &mut f64,
        ring_color: rune::Color,
    ) {
        let mut reached = false;
        for _ in 0..80 {
            a11y19_press_key(rt, rune::Key::Tab, clock);
            if rt.presented_focus_key() == Some(target_key) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-302: Tab must reach `{target_key}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            a11y19_has_kit_focus_ring(rt, *clock, ring_color),
            "X-302: focused `{target_key}` must paint the kit focus ring"
        );
    }

    fn a11y19_assert_button(
        rt: &Runtime<DesktopState>,
        key: &str,
        expected_prefix: &str,
    ) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-302: missing live element `{key}`"));
        assert_eq!(
            el.role, "button",
            "X-302: `{key}` must expose role button, got {:?}",
            el.role
        );
        assert!(
            el.focusable,
            "X-302: `{key}` must be a Tab stop (focusable = true)"
        );
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-302: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_prefix),
            "X-302: `{key}` accessible name {name:?} must start with {expected_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        rune::A11yAuditRule::UnnamedControl
                            | rune::A11yAuditRule::LabelInNameMismatch
                            | rune::A11yAuditRule::SmallTarget
                            | rune::A11yAuditRule::FocusRoleMismatch
                            | rune::A11yAuditRule::UnnamedImage
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-302: `{key}` must have zero a11y audit issues, got: {bad:#?}"
        );
    }

    #[test]
    fn a11y19_x302_extension_rows_and_filters_are_tab_stops() {
        let (mut st, _rx) = extensions_state("design.ts", "owner", Some(101));
        let mut disabled_mod = module_row("quiet-tool.ts", "Quiet Tool", "drop-in");
        disabled_mod.enabled = false;
        st.app
            .extensions
            .as_mut()
            .unwrap()
            .modules
            .push(disabled_mod);
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (1280.0, 800.0));
        let mut clock = 2.0;

        assert_no_horizontal_overflow(&rt, "extensions-modal-card", "X-302 extensions loaded");

        for (key, prefix) in [
            ("ext-state-filter-0", "All"),
            ("ext-state-filter-1", "On"),
            ("ext-state-filter-2", "Off"),
            ("ext-row-design.ts", "Design"),
            ("ext-row-change-atlas.ts", "Change Atlas"),
            ("ext-row-quiet-tool.ts", "Quiet Tool"),
        ] {
            a11y19_assert_button(&rt, key, prefix);
        }

        // Tab to Off filter pill and press Space -> filters to Off (code 2).
        a11y19_tab_to(&mut rt, "ext-state-filter-2", &mut clock, ring_color);
        a11y19_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.ext_state_filter, 2,
            "X-302: Space on `ext-state-filter-2` must switch filter to Off"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("ext-row-quiet-tool.ts")),
            "X-302: Off filter must show disabled extension row"
        );
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("ext-row-design.ts")),
            "X-302: Off filter must hide enabled extension rows"
        );

        // Tab to the disabled extension row and open it with Return.
        a11y19_tab_to(&mut rt, "ext-row-quiet-tool.ts", &mut clock, ring_color);
        a11y19_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.selected_extension_file.as_deref(),
            Some("quiet-tool.ts"),
            "X-302: Return on `ext-row-quiet-tool.ts` must open that extension"
        );

        // Tab back to All filter pill and press Return -> restores all rows.
        a11y19_tab_to(&mut rt, "ext-state-filter-0", &mut clock, ring_color);
        a11y19_press_key(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.ext_state_filter, 0,
            "X-302: Return on `ext-state-filter-0` must restore All filter"
        );

        // Tab to Change Atlas row and open it with Space.
        a11y19_tab_to(&mut rt, "ext-row-change-atlas.ts", &mut clock, ring_color);
        a11y19_press_key(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.selected_extension_file.as_deref(),
            Some("change-atlas.ts"),
            "X-302: Space on `ext-row-change-atlas.ts` must open that extension"
        );
    }
}

