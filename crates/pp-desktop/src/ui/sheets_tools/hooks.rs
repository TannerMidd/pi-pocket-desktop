use pp_protocol::types::{HookTarget, HookView, NewHook, RepoWatchView};
use pp_state::AppAction;
use rune::{Cursor, El, Icon, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, badge_pill_icon, compact_btn, compact_icon_btn, compact_icon_btn_disabled,
    danger_compact_icon_btn, kit_focus_ring, modal_header, segment_item, segmented_container,
    sheet_button, toggle_row,
};
use crate::worker::BackendCommand;

// ---------------------------------------------------------------------------
// 5. Webhooks & Repository Watches Sheet (B2-28a: P-180..P-184)
// ---------------------------------------------------------------------------

const REDACTED_SECRET: &str = "••••••••••••";

/// Builds the full address for a webhook using the server's public base when available, falling
/// back to the connected server URL (matching web `addressOf`).
fn full_hook_address(base: Option<&str>, server_url: &str, hook: &HookView) -> String {
    let origin = base
        .filter(|b| !b.is_empty())
        .unwrap_or(server_url)
        .trim_end_matches('/');
    if origin.is_empty() {
        hook.path.clone()
    } else {
        format!("{origin}{}", hook.path)
    }
}

/// Redacts the secret tail segment of an unsigned hook path so no hook secret is ever displayed on
/// screen; only Copy puts the real address on the clipboard.
fn redact_unsigned_hook_path(path: &str) -> String {
    if let Some((prefix, _tail)) = path.rsplit_once('/') {
        format!("{prefix}/{REDACTED_SECRET}")
    } else {
        REDACTED_SECRET.to_string()
    }
}

/// Display-safe webhook address: signed hooks carry no secret in `path`; unsigned hooks have their
/// secret path segment redacted.
fn display_hook_address(base: Option<&str>, server_url: &str, hook: &HookView) -> String {
    let origin = base
        .filter(|b| !b.is_empty())
        .unwrap_or(server_url)
        .trim_end_matches('/');
    let safe_path = if hook.signed {
        hook.path.clone()
    } else {
        redact_unsigned_hook_path(&hook.path)
    };
    if origin.is_empty() {
        safe_path
    } else {
        format!("{origin}{safe_path}")
    }
}

/// Clears all transient per-row confirmation banners before opening a new one.
fn clear_row_confirms(st: &mut DesktopState) {
    st.hook_confirm_rotate_id = None;
    st.hook_confirm_remove_id = None;
    st.watch_confirm_anyone_id = None;
    st.watch_confirm_remove_id = None;
}

/// Resolves the active non-PiP session id, if any (matching web `here`).
fn active_non_pip_session(s: &DesktopState) -> Option<u64> {
    s.app.active_session.filter(|id| {
        s.app
            .rooms
            .get(id)
            .is_none_or(|r| r.header.pip != Some(true))
    })
}

/// Resolves the effective creation target given the current session, PiP availability, and user
/// selection.
fn resolved_create_target(s: &DesktopState) -> Option<HookTarget> {
    let here = active_non_pip_session(s);
    let pip_ok = s.app.server_meta.pip;
    match (here, pip_ok) {
        (Some(id), true) => {
            if s.hook_create_target_pip {
                Some(HookTarget::Pip)
            } else {
                Some(HookTarget::Session(id))
            }
        }
        (Some(id), false) => Some(HookTarget::Session(id)),
        (None, true) => Some(HookTarget::Pip),
        (None, false) => None,
    }
}

/// Compact button that requires `&mut Tx` (used for clipboard copies). Uses `kit_focus_ring` and
/// `headless::Button` so it matches T-46 semantics (`role="button"`, accessible name, Tab focus
/// ring, Return & Space activation, disabled handling).
#[allow(clippy::too_many_arguments)]
fn copy_icon_btn(
    key: impl Into<String>,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_h(38.0)
        .px(12.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(icons::svg(icon, icon_size, t.muted).a11y_hidden())
        .child(text(label).font(k.ty.small_medium).color(t.text));
    if disabled {
        headless::Button::new(k.disabled_dim(body, true))
            .label(label)
            .disabled(true)
            .build()
    } else {
        body = body.hover_fill(k.c.hover);
        let content = kit_focus_ring(body.cursor(Cursor::Pointer).hit(), k);
        headless::Button::new(content)
            .label(label)
            .press_on_return(true)
            .on_press(on_press)
            .build()
    }
}

/// Primary button with optional disabled state, using `sheet_button`.
fn primary_sheet_btn(
    key: impl Into<String>,
    icon: Option<&'static Icon>,
    label: &str,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key.into())
        .min_h(38.0)
        .px(16.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill);
    if let Some(ic) = icon {
        body = body.child(icons::svg(ic, 13.5, t.brand_fill_ink).a11y_hidden());
    }
    body = body.child(text(label).font(k.ty.small_medium).color(t.brand_fill_ink));
    sheet_button(body, label, disabled, k, on_press)
}

pub fn render_hooks_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let hooks_resp = s.app.hooks.as_ref();
    let base_url = hooks_resp
        .and_then(|h| h.base.as_deref())
        .filter(|b| !b.is_empty());

    let refresh_btn = compact_icon_btn(
        "hook-refresh-btn",
        &icons::RELOAD,
        12.5,
        "Refresh",
        k,
        &t,
        |st| {
            st.dispatch(AppAction::LoadHooks);
        },
    );

    let header = modal_header(
        "hooks",
        &icons::WEBHOOK,
        "Webhooks and watches",
        base_url.or(Some("Webhooks and repository triggers")),
        Some(refresh_btn),
        k,
        &t,
    );

    let steer = s.app.user.role != "viewer";
    let mut body_inner = col().w_full().min_w(0.0).padding(28.0).gap(20.0);

    if steer {
        body_inner = body_inner.child(render_create_form(s, k, &t));
    }

    let hooks_list: &[HookView] = hooks_resp.map_or(&[], |h| h.hooks.as_slice());
    let watches_list: &[RepoWatchView] = hooks_resp.map_or(&[], |h| h.repo_watches.as_slice());

    // Section 1: Webhooks
    let mut hooks_sec = col()
        .key("hooks-section-webhooks")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            text(format!("Webhooks ({})", hooks_list.len()))
                .key("hooks-section-webhooks-title")
                .font(k.ty.small_medium)
                .color(t.muted),
        );
    if hooks_list.is_empty() {
        hooks_sec = hooks_sec.child(
            el().key("hooks-empty")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No webhooks yet.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    } else {
        for (idx, hook) in hooks_list.iter().enumerate() {
            hooks_sec = hooks_sec.child(render_hook_row(idx, hook, base_url, steer, s, k, &t));
        }
    }

    // Section 2: Repository watches
    let mut watches_sec = col()
        .key("hooks-section-watches")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .child(
            text(format!("Repositories watched ({})", watches_list.len()))
                .key("hooks-section-watches-title")
                .font(k.ty.small_medium)
                .color(t.muted),
        );
    if watches_list.is_empty() {
        watches_sec = watches_sec.child(
            el().key("watches-empty")
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No repository watches active.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .flow(),
                ),
        );
    } else {
        for (idx, watch) in watches_list.iter().enumerate() {
            watches_sec = watches_sec.child(render_repo_watch_row(idx, watch, steer, s, k, &t));
        }
    }

    body_inner = body_inner.child(hooks_sec).child(watches_sec);

    // Footer notes (matching web `hooks.js:489-497`)
    let mut footer = col()
        .key("hooks-section-footer")
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(
            text("To watch a repository without a webhook URL, ask PiP.")
                .key("hooks-footer-pip-hint")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    if base_url.is_none() && !s.app.server_url.is_empty() {
        footer = footer.child(
            text(format!(
                "Webhook URLs use {} and must be reachable externally.",
                s.app.server_url
            ))
            .key("hooks-footer-origin-hint")
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
        );
    }
    body_inner = body_inner.child(footer);

    let scroll_body = col()
        .key("hooks-list-scroll")
        .label("Webhooks and watches")
        .w_full()
        .min_w(0.0)
        .h(600.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .pocket_scroll_bar(k);

    col()
        .key("hooks-modal-card")
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(scroll_body)
}

fn render_create_form(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let here_id = active_non_pip_session(s);
    let pip_ok = s.app.server_meta.pip;
    let target = resolved_create_target(s);

    let name_input = TextInput::new(&s.hook_name_edit)
        .placeholder("Deploys")
        .width(None)
        .height(40.0)
        .on_edit(|st: &mut DesktopState| &mut st.hook_name_edit)
        .build(k);

    let instr_input = TextInput::new(&s.hook_instructions_edit)
        .placeholder("When a deploy fails, find out why and fix it. Ignore the ones that pass.")
        .width(None)
        .height(40.0)
        .on_edit(|st: &mut DesktopState| &mut st.hook_instructions_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_new_hook(st);
        })
        .build(k);

    let signed = s.hook_create_signed;
    let anyone = s.hook_create_anyone;

    let posted_by = col()
        .key("hook-form-posted")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(text("Posted by").font(k.ty.small_medium).color(t.muted))
        .child(
            row().w_full().min_w(0.0).flex_wrap().items_center().child(
                segmented_container(t)
                    .child(segment_item(
                        "hook-mode-github",
                        "GitHub",
                        signed,
                        k,
                        t,
                        |st| {
                            st.hook_create_signed = true;
                        },
                    ))
                    .child(segment_item(
                        "hook-mode-other",
                        "Another service",
                        !signed,
                        k,
                        t,
                        |st| {
                            st.hook_create_signed = false;
                        },
                    )),
            ),
        )
        .child(
            text(if signed {
                "Signed with a separate secret."
            } else {
                "Secret is in the URL; anyone with it can message Pi as you."
            })
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
        );

    let mut form = col()
        .key("hook-create-form")
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(16.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong);

    if target.is_none() {
        return form.child(
            text("Open a session to create a new webhook.")
                .key("hook-form-no-target")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        );
    }

    form = form
        .child(
            col()
                .key("hook-form-name")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(text("Name").font(k.ty.small_medium).color(t.muted))
                .child(el().key("hook-name-slot").w_full().min_w(0.0).child(name_input)),
        )
        .child(
            col()
                .key("hook-form-instr")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(
                    text("What Pi should do with each post")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(
                    el().key("hook-instr-slot")
                        .w_full()
                        .min_w(0.0)
                        .child(instr_input),
                ),
        )
        .child(posted_by);

    if signed {
        let anyone_desc = if anyone {
            "Issues, PRs, and comments from strangers on GitHub can reach Pi."
        } else {
            "Off: only repository writers can trigger this (requires gh push access)."
        };
        form = form.child(toggle_row(
            "hook-create-anyone",
            "Allow posts from anyone outside the repository",
            anyone_desc,
            anyone,
            k,
            t,
            |st| {
                st.hook_create_anyone = !st.hook_create_anyone;
            },
        ));
    }

    if here_id.is_some() && pip_ok {
        let target_is_pip = s.hook_create_target_pip;
        form = form.child(
            col()
                .key("hook-form-target")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(text("Sends to").font(k.ty.small_medium).color(t.muted))
                .child(
                    row().w_full().min_w(0.0).flex_wrap().items_center().child(
                        segmented_container(t)
                            .child(segment_item(
                                "hook-target-session",
                                "This session",
                                !target_is_pip,
                                k,
                                t,
                                |st| {
                                    st.hook_create_target_pip = false;
                                },
                            ))
                            .child(segment_item(
                                "hook-target-pip",
                                "PiP",
                                target_is_pip,
                                k,
                                t,
                                |st| {
                                    st.hook_create_target_pip = true;
                                },
                            )),
                    ),
                ),
        );
    } else {
        let target_summary = match target {
            Some(HookTarget::Pip) => "Sends to: PiP".to_string(),
            Some(HookTarget::Session(_)) => s
                .app
                .active_room()
                .map(|r| format!("Sends to: {}", r.display_title()))
                .unwrap_or_else(|| "Sends to: This session".to_string()),
            None => String::new(),
        };
        if !target_summary.is_empty() {
            form = form.child(
                text(target_summary)
                    .key("hook-form-target-summary")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
    }

    let can_create =
        target.is_some() && !s.hook_name_edit.text.trim().is_empty() && !s.hook_creating;
    let create_label = if s.hook_creating {
        "Making…"
    } else {
        "Make webhook"
    };
    let create_btn = primary_sheet_btn(
        "hook-create-btn",
        Some(&icons::PLUS),
        create_label,
        !can_create,
        k,
        t,
        |st| {
            submit_new_hook(st);
        },
    );

    form.child(
        row()
            .key("hook-form-submit")
            .w_full()
            .min_w(0.0)
            .justify_end()
            .items_center()
            .child(create_btn),
    )
}

fn submit_new_hook(st: &mut DesktopState) {
    if st.hook_creating {
        return;
    }
    let Some(target) = resolved_create_target(st) else {
        return;
    };
    let name = st.hook_name_edit.text.trim().to_string();
    if name.is_empty() {
        return;
    }
    let instructions = st.hook_instructions_edit.text.trim().to_string();
    let signed = st.hook_create_signed;
    let anyone = signed && st.hook_create_anyone;
    st.hook_creating = true;
    st.send_command(BackendCommand::CreateHookWith(NewHook {
        target,
        name,
        instructions,
        signed,
        anyone,
    }));
}

fn submit_edit_hook(st: &mut DesktopState, hook_id: String) {
    if st.hook_edit_saving_id.is_some() {
        return;
    }
    let instructions = st.hook_edit_instructions.text.clone();
    st.hook_edit_saving_id = Some(hook_id.clone());
    st.send_command(BackendCommand::UpdateHookInstructions {
        hook_id,
        instructions,
    });
}

fn hook_usage_text(count: u32) -> String {
    match count {
        0 => "no posts yet".to_string(),
        1 => "1 post".to_string(),
        n => format!("{n} posts"),
    }
}

fn render_hook_row(
    idx: usize,
    hook: &HookView,
    base_url: Option<&str>,
    steer: bool,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let full_addr = full_hook_address(base_url, &s.app.server_url, hook);
    let shown_addr = display_hook_address(base_url, &s.app.server_url, hook);
    let is_fresh = s.hook_fresh_id.as_deref() == Some(hook.id.as_str());
    let is_editing = s.hook_editing_id.as_deref() == Some(hook.id.as_str());
    let is_saving = s.hook_edit_saving_id.as_deref() == Some(hook.id.as_str());
    let is_rotating = s.hook_rotating_id.as_deref() == Some(hook.id.as_str());
    let confirm_rotate = s.hook_confirm_rotate_id.as_deref() == Some(hook.id.as_str());
    let confirm_remove = s.hook_confirm_remove_id.as_deref() == Some(hook.id.as_str());

    let mut head_row = row()
        .key(format!("hook-head-{idx}-{}", hook.id))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(
            el().grow(1.0).min_w(0.0).child(
                text(&hook.name)
                    .font(k.ty.ui_medium)
                    .color(t.text)
                    .flow(),
            ),
        );
    if hook.pip {
        head_row = head_row.child(badge_pill("to PiP", t.spark, t.card_raised, k, t));
    } else if !hook.target_title.is_empty() {
        head_row = head_row.child(
            row()
                .gap(4.0)
                .items_center()
                .fluid()
                .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.muted).a11y_hidden())
                .child(
                    text(&hook.target_title)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        );
    }

    let mut card = col()
        .key(format!("hook-row-{idx}-{}", hook.id))
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(if is_fresh { t.brand_soft } else { t.card })
        .border(
            1.0,
            if is_fresh {
                t.brand.alpha(0.45)
            } else {
                t.hair_strong
            },
        )
        .child(head_row);

    // Inline prompt editor or current instructions
    if is_editing {
        let hid_submit = hook.id.clone();
        let hid_save = hook.id.clone();
        let edit_input = TextInput::new(&s.hook_edit_instructions)
            .placeholder("Leave empty for default instructions.")
            .width(None)
            .height(40.0)
            .on_edit(|st: &mut DesktopState| &mut st.hook_edit_instructions)
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                submit_edit_hook(st, hid_submit.clone());
            })
            .build(k);

        let cancel_btn = compact_icon_btn_disabled(
            format!("hook-edit-cancel-{idx}-{}", hook.id),
            &icons::CLOSE,
            12.0,
            "Cancel",
            is_saving,
            k,
            t,
            |st| {
                st.hook_editing_id = None;
            },
        );
        let save_btn = primary_sheet_btn(
            format!("hook-edit-save-{idx}-{}", hook.id),
            Some(&icons::CHECK),
            if is_saving { "Saving…" } else { "Save" },
            is_saving,
            k,
            t,
            move |st| {
                submit_edit_hook(st, hid_save.clone());
            },
        );

        card = card.child(
            col()
                .key(format!("hook-edit-box-{idx}-{}", hook.id))
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(6.0)
                .radius(t.r_card)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text("What Pi should do with each post")
                        .font(k.ty.small_medium)
                        .color(t.muted),
                )
                .child(
                    el().key(format!("hook-edit-slot-{idx}-{}", hook.id))
                        .w_full()
                        .min_w(0.0)
                        .child(edit_input),
                )
                .child(
                    text("Leave empty for default instructions.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                )
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .justify_end()
                        .items_center()
                        .child(cancel_btn)
                        .child(save_btn),
                ),
        );
    } else if !hook.instructions.is_empty() {
        card = card.child(
            text(&hook.instructions)
                .key(format!("hook-instr-text-{idx}-{}", hook.id))
                .font(k.ty.small)
                .color(t.body)
                .flow(),
        );
    }

    // Address line (redacted for unsigned hooks) + masked Secret line for signed hooks.
    // Raw hook secrets are NEVER rendered on screen; only Copy puts them on the clipboard.
    card = card.child(
        text(shown_addr)
            .key(format!("hook-addr-text-{idx}-{}", hook.id))
            .font(k.ty.mono)
            .color(t.link)
            .flow(),
    );

    if hook.signed {
        card = card.child(
            text(format!("Secret: {REDACTED_SECRET}"))
                .key(format!("hook-secret-text-{idx}-{}", hook.id))
                .font(k.ty.mono)
                .color(t.muted)
                .flow(),
        );
    }

    // One-time fresh banner after creating or rotating a hook (never displays raw secret).
    if is_fresh {
        let fresh_hint = if hook.signed {
            if s.hook_fresh_rotated {
                "New secret ready. Use Copy secret to paste it into GitHub's Secret."
            } else {
                "GitHub: Settings → Webhooks → Add webhook (application/json). Use Copy address and Copy secret."
            }
        } else if s.hook_fresh_rotated {
            "New address ready. Use Copy address to update whatever posts to it."
        } else {
            "Use Copy address for whatever posts to it. Keep it secret."
        };
        let dismiss_btn = compact_btn(
            format!("hook-fresh-dismiss-{idx}-{}", hook.id),
            "Done",
            k,
            t,
            |st| {
                st.hook_fresh_id = None;
                st.hook_fresh_rotated = false;
            },
        );
        card = card.child(
            row()
                .key(format!("hook-fresh-banner-{idx}-{}", hook.id))
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.brand.alpha(0.35))
                .child(
                    el().grow(1.0).min_w(0.0).child(
                        text(fresh_hint)
                            .font(k.ty.small)
                            .color(t.text)
                            .flow(),
                    ),
                )
                .child(dismiss_btn),
        );
    }

    // Status pills (matching web `hooks.js:75-79`)
    let mut status_row = row()
        .key(format!("hook-status-{idx}-{}", hook.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(badge_pill(
            if hook.signed {
                "GitHub, signed"
            } else {
                "secret in the address"
            },
            if hook.signed { t.brand } else { t.muted },
            if hook.signed {
                t.brand_soft
            } else {
                t.card_raised
            },
            k,
            t,
        ));
    if hook.anyone {
        status_row = status_row.child(badge_pill("from anyone", t.warn, t.warn_soft, k, t));
    }
    status_row = status_row.child(badge_pill(
        &hook_usage_text(hook.count),
        t.muted,
        t.card_raised,
        k,
        t,
    ));
    card = card.child(status_row);

    // Row actions: Copy address, Copy secret (signed only), Edit prompt, New secret, Remove
    let addr_for_copy = full_addr;
    let addr_notice = if hook.signed {
        "Address copied: GitHub's Payload URL."
    } else {
        "Address copied. Keep it secret: anyone with it can message Pi."
    };
    let copy_addr_btn = copy_icon_btn(
        format!("hook-copy-addr-{idx}-{}", hook.id),
        &icons::COPY,
        12.0,
        "Copy address",
        false,
        k,
        t,
        move |st, tx| {
            tx.copy(addr_for_copy.clone());
            st.app.push_notice("info", addr_notice);
        },
    );

    let mut actions = row()
        .key(format!("hook-actions-{idx}-{}", hook.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(copy_addr_btn);

    if hook.signed {
        let secret_opt = hook
            .secret
            .clone()
            .filter(|sec| !sec.is_empty());
        let secret_missing = secret_opt.is_none();
        let copy_secret_btn = copy_icon_btn(
            format!("hook-copy-secret-{idx}-{}", hook.id),
            &icons::KEY,
            12.0,
            "Copy secret",
            secret_missing,
            k,
            t,
            move |st, tx| {
                if let Some(sec) = secret_opt.as_ref() {
                    tx.copy(sec.clone());
                    st.app
                        .push_notice("info", "Secret copied: GitHub's Secret.");
                }
            },
        );
        actions = actions.child(copy_secret_btn);
    }

    if steer {
        if !is_editing {
            let hid_edit = hook.id.clone();
            let cur_instr = hook.instructions.clone();
            actions = actions.child(compact_icon_btn_disabled(
                format!("hook-edit-{idx}-{}", hook.id),
                &icons::EDIT,
                12.0,
                "Edit prompt",
                is_rotating,
                k,
                t,
                move |st| {
                    clear_row_confirms(st);
                    st.hook_editing_id = Some(hid_edit.clone());
                    *st.hook_edit_instructions = TextEdit::new(&cur_instr);
                },
            ));
        }

        let hid_rot = hook.id.clone();
        actions = actions.child(compact_icon_btn_disabled(
            format!("hook-rotate-{idx}-{}", hook.id),
            &icons::RELOAD,
            12.0,
            if is_rotating {
                "Rotating…"
            } else {
                "New secret"
            },
            is_saving || is_rotating,
            k,
            t,
            move |st| {
                clear_row_confirms(st);
                st.hook_confirm_rotate_id = Some(hid_rot.clone());
            },
        ));

        let hid_rm = hook.id.clone();
        actions = actions.child(danger_compact_icon_btn(
            format!("hook-rm-{idx}-{}", hook.id),
            &icons::TRASH,
            12.0,
            "Remove",
            k,
            t,
            move |st| {
                clear_row_confirms(st);
                st.hook_confirm_remove_id = Some(hid_rm.clone());
            },
        ));
    }

    card = card.child(actions);

    // Inline rotate confirmation (P-183)
    if confirm_rotate {
        let where_hint = if hook.signed {
            "Paste the new one into GitHub's Secret for it."
        } else {
            "Give the new address to whatever posts to it."
        };
        let msg = format!(
            "A new secret for “{}”: posts with the old one stop getting in. {where_hint}",
            hook.name
        );
        let hid_go = hook.id.clone();
        card = card.child(
            col()
                .key(format!("hook-rotate-confirm-box-{idx}-{}", hook.id))
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.42))
                .child(text(msg).font(k.ty.small).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .justify_end()
                        .items_center()
                        .child(compact_btn(
                            format!("hook-rotate-cancel-{idx}-{}", hook.id),
                            "Cancel",
                            k,
                            t,
                            |st| {
                                st.hook_confirm_rotate_id = None;
                            },
                        ))
                        .child(primary_sheet_btn(
                            format!("hook-rotate-confirm-{idx}-{}", hook.id),
                            Some(&icons::RELOAD),
                            "Confirm new secret",
                            is_rotating,
                            k,
                            t,
                            move |st| {
                                st.hook_confirm_rotate_id = None;
                                st.hook_rotating_id = Some(hid_go.clone());
                                st.send_command(BackendCommand::RotateHookSecret {
                                    hook_id: hid_go.clone(),
                                });
                            },
                        )),
                ),
        );
    }

    // Inline remove confirmation
    if confirm_remove {
        let msg = format!(
            "Remove the webhook “{}”? Posts to its address stop reaching Pi.",
            hook.name
        );
        let hid_go = hook.id.clone();
        card = card.child(
            col()
                .key(format!("hook-rm-confirm-box-{idx}-{}", hook.id))
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.42))
                .child(text(msg).font(k.ty.small).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .justify_end()
                        .items_center()
                        .child(compact_btn(
                            format!("hook-rm-cancel-{idx}-{}", hook.id),
                            "Cancel",
                            k,
                            t,
                            |st| {
                                st.hook_confirm_remove_id = None;
                            },
                        ))
                        .child(danger_compact_icon_btn(
                            format!("hook-rm-confirm-{idx}-{}", hook.id),
                            &icons::TRASH,
                            12.0,
                            "Confirm remove",
                            k,
                            t,
                            move |st| {
                                st.hook_confirm_remove_id = None;
                                st.dispatch(AppAction::RemoveHook(hid_go.clone()));
                            },
                        )),
                ),
        );
    }

    card
}

fn render_repo_watch_row(
    idx: usize,
    watch: &RepoWatchView,
    steer: bool,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let confirm_anyone = s.watch_confirm_anyone_id.as_deref() == Some(watch.id.as_str());
    let confirm_remove = s.watch_confirm_remove_id.as_deref() == Some(watch.id.as_str());

    let mut head_row = row()
        .key(format!("watch-head-{idx}-{}", watch.id))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(
            el().grow(1.0).min_w(0.0).child(
                text(&watch.repo)
                    .font(k.ty.ui_medium)
                    .color(t.text)
                    .flow(),
            ),
        );
    if watch.pip {
        head_row = head_row.child(badge_pill("to PiP", t.spark, t.card_raised, k, t));
    } else if !watch.target_title.is_empty() {
        head_row = head_row.child(
            row()
                .gap(4.0)
                .items_center()
                .fluid()
                .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.muted).a11y_hidden())
                .child(
                    text(&watch.target_title)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        );
    }

    let mut chips = row()
        .key(format!("watch-chips-{idx}-{}", watch.id))
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .flex_wrap()
        .items_center();
    if !watch.branch.is_empty() {
        chips = chips.child(badge_pill_icon(
            &icons::BRANCH,
            11.5,
            &watch.branch,
            t.link,
            t.card_raised,
            k,
            t,
        ));
    }
    for ev in &watch.events {
        chips = chips.child(badge_pill(ev, t.brand, t.brand_soft, k, t));
    }
    if let Some(label) = watch.label.as_deref().filter(|l| !l.is_empty()) {
        chips = chips.child(badge_pill(
            &format!("label {label}"),
            t.muted,
            t.card_raised,
            k,
            t,
        ));
    }
    if watch.assigned == Some(true) {
        chips = chips.child(badge_pill("assigned to you", t.muted, t.card_raised, k, t));
    }
    let count_label = if watch.count == 0 {
        "nothing sent yet".to_string()
    } else {
        format!("{} sent", watch.count)
    };
    chips = chips.child(badge_pill(&count_label, t.muted, t.card_raised, k, t));
    if watch.errors > 0 {
        chips = chips.child(badge_pill(
            &format!("{} err", watch.errors),
            t.err,
            t.err_soft,
            k,
            t,
        ));
    }

    let mut card = col()
        .key(format!("watch-row-{idx}-{}", watch.id))
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(head_row)
        .child(chips);

    if !watch.instructions.is_empty() {
        card = card.child(
            text(&watch.instructions)
                .key(format!("watch-instr-{idx}-{}", watch.id))
                .font(k.ty.small)
                .color(t.body)
                .flow(),
        );
    }

    if let Some(note) = watch.note.as_deref().filter(|n| !n.is_empty()) {
        let prefix = if watch.errors > 0 {
            "last look failed"
        } else {
            "waiting"
        };
        card = card.child(
            text(format!("{prefix}: {note}"))
                .key(format!("watch-note-{idx}-{}", watch.id))
                .font(k.ty.small)
                .color(if watch.errors > 0 { t.err } else { t.muted })
                .flow(),
        );
    }

    // P-184: "Allow anyone's comments" switch
    if steer {
        let wid_toggle = watch.id.clone();
        let currently_on = watch.anyone;
        card = card.child(toggle_row(
            format!("watch-anyone-{idx}-{}", watch.id),
            "Allow anyone's comments",
            "From anyone, not only the repository's people",
            currently_on,
            k,
            t,
            move |st| {
                clear_row_confirms(st);
                if currently_on {
                    st.send_command(BackendCommand::SetRepoWatchAnyone {
                        watch_id: wid_toggle.clone(),
                        anyone: false,
                    });
                } else {
                    st.watch_confirm_anyone_id = Some(wid_toggle.clone());
                }
            },
        ));

        if confirm_anyone {
            let dest = if watch.pip { "PiP" } else { "Pi" };
            let msg = format!(
                "Let anyone's issues and PRs on {} reach {dest}? Strangers' words then come with your instructions.",
                watch.repo
            );
            let wid_go = watch.id.clone();
            card = card.child(
                col()
                    .key(format!("watch-anyone-confirm-box-{idx}-{}", watch.id))
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(8.0)
                    .radius(t.r_card)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.42))
                    .child(text(msg).font(k.ty.small).color(t.text).flow())
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(6.0)
                            .justify_end()
                            .items_center()
                            .child(compact_btn(
                                format!("watch-anyone-cancel-{idx}-{}", watch.id),
                                "Cancel",
                                k,
                                t,
                                |st| {
                                    st.watch_confirm_anyone_id = None;
                                },
                            ))
                            .child(primary_sheet_btn(
                                format!("watch-anyone-confirm-{idx}-{}", watch.id),
                                None,
                                "Allow anyone",
                                false,
                                k,
                                t,
                                move |st| {
                                    st.watch_confirm_anyone_id = None;
                                    st.send_command(BackendCommand::SetRepoWatchAnyone {
                                        watch_id: wid_go.clone(),
                                        anyone: true,
                                    });
                                },
                            )),
                    ),
            );
        }

        let wid_rm = watch.id.clone();
        card = card.child(
            row()
                .key(format!("watch-actions-{idx}-{}", watch.id))
                .w_full()
                .min_w(0.0)
                .justify_end()
                .items_center()
                .child(danger_compact_icon_btn(
                    format!("watch-rm-{idx}-{}", watch.id),
                    &icons::TRASH,
                    12.0,
                    "Remove",
                    k,
                    t,
                    move |st| {
                        clear_row_confirms(st);
                        st.watch_confirm_remove_id = Some(wid_rm.clone());
                    },
                )),
        );

        if confirm_remove {
            let msg = format!(
                "Stop watching {}? Nothing more comes from it.",
                watch.repo
            );
            let wid_go = watch.id.clone();
            card = card.child(
                col()
                    .key(format!("watch-rm-confirm-box-{idx}-{}", watch.id))
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(8.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.42))
                    .child(text(msg).font(k.ty.small).color(t.text).flow())
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(6.0)
                            .justify_end()
                            .items_center()
                            .child(compact_btn(
                                format!("watch-rm-cancel-{idx}-{}", watch.id),
                                "Cancel",
                                k,
                                t,
                                |st| {
                                    st.watch_confirm_remove_id = None;
                                },
                            ))
                            .child(danger_compact_icon_btn(
                                format!("watch-rm-confirm-{idx}-{}", watch.id),
                                &icons::TRASH,
                                12.0,
                                "Stop watching",
                                k,
                                t,
                                move |st| {
                                    st.watch_confirm_remove_id = None;
                                    st.dispatch(AppAction::RemoveRepoWatch(wid_go.clone()));
                                },
                            )),
                    ),
            );
        }
    }

    card
}

#[cfg(test)]
mod b228a_tests {
    use pp_protocol::types::{HookTarget, HookView, HooksResponse, RepoWatchView};
    use pp_state::ActiveModal;
    use rune::{Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn collect_texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn press_key_el(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) {
        for _ in 0..8 {
            let target = find_el(rt, key);
            let scroller = find_el(rt, "hooks-list-scroll");
            let [sx, sy, sw, sh] = scroller.rect;
            let [_tx, ty, _tw, th] = target.rect;
            let cx = sx + sw * 0.5;
            let cy = sy + sh * 0.5;
            if ty + th > sy + sh - 4.0 {
                let delta = (ty + th) - (sy + sh - 32.0);
                rt.wheel(cx, cy, -delta.max(80.0));
                *clock += 0.1;
                settle(rt, *clock);
                *clock += 0.5;
            } else if ty < sy + 4.0 {
                let delta = (sy + 32.0) - ty;
                rt.wheel(cx, cy, delta.max(80.0));
                *clock += 0.1;
                settle(rt, *clock);
                *clock += 0.5;
            } else {
                break;
            }
        }
        rt.click(key);
        *clock += 0.25;
        settle(rt, *clock);
        *clock += 1.0;
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && color_close(*color, ring_color)
            )
        })
    }

    fn sample_signed_hook() -> HookView {
        HookView {
            id: "h-signed".into(),
            name: "GitHub CI".into(),
            instructions: "Check failing jobs".into(),
            target: json!(1),
            target_title: "Main session".into(),
            pip: false,
            path: "/hook/h-signed".into(),
            count: 2,
            signed: true,
            anyone: false,
            secret: Some("mock-signed-secret-alpha".into()),
            by: Some("u1".into()),
            created_at: Some(1_700_000_000_000),
            last_at: Some(1_700_000_100_000),
        }
    }

    fn sample_unsigned_hook() -> HookView {
        HookView {
            id: "h-unsigned".into(),
            name: "Deploy ping".into(),
            instructions: String::new(),
            target: json!(1),
            target_title: "Main session".into(),
            pip: false,
            path: "/hook/h-unsigned/mock-url-secret-beta".into(),
            count: 0,
            signed: false,
            anyone: false,
            secret: None,
            by: Some("u1".into()),
            created_at: Some(1_700_000_000_000),
            last_at: None,
        }
    }

    fn sample_watch(anyone: bool) -> RepoWatchView {
        RepoWatchView {
            id: "w-1".into(),
            repo: "octo/pocket".into(),
            events: vec!["issues".into(), "ci".into()],
            branch: "main".into(),
            target_title: "Triage".into(),
            count: 3,
            errors: 0,
            anyone,
            instructions: "Summarize new bug reports".into(),
            label: Some("bug".into()),
            assigned: Some(true),
            target: Some(1),
            pip: false,
            by: Some("u1".into()),
            by_pi: true,
            created_at: Some(1_700_000_000_000),
            last_at: Some(1_700_000_200_000),
            note: None,
        }
    }

    fn hooks_state(
        hooks: Vec<HookView>,
        watches: Vec<RepoWatchView>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.role = "owner".into();
        st.app.active_session = Some(1);
        st.app.server_meta.pip = true;
        st.app.active_modal = Some(ActiveModal::Hooks);
        st.app.hooks = Some(HooksResponse {
            base: Some("https://hooks.example.test".into()),
            hooks,
            repo_watches: watches,
        });
        (st, rx)
    }

    #[test]
    fn b228a_p181_signed_hook_shows_secret_label_two_copy_buttons_and_never_displays_secret() {
        let (st, _rx) = hooks_state(vec![sample_signed_hook(), sample_unsigned_hook()], vec![]);
        let mut rt = run(st);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);

        let texts = collect_texts(&rt);
        assert!(
            texts.iter().any(|t| t.contains("Secret:")),
            "P-181: signed hook row must show a Secret: line; saw {texts:?}"
        );
        assert_eq!(
            texts.iter().filter(|t| t.as_str() == "Copy address").count(),
            2,
            "both hooks show Copy address"
        );
        assert_eq!(
            texts.iter().filter(|t| t.as_str() == "Copy secret").count(),
            1,
            "only the signed hook shows Copy secret"
        );
        assert!(
            texts.iter().all(|t| !t.contains("mock-signed-secret-alpha")),
            "hook secret must never be rendered in UI text"
        );
        assert!(
            texts.iter().all(|t| !t.contains("mock-url-secret-beta")),
            "unsigned hook URL secret segment must never be rendered in UI text"
        );

        let mut clock = 3.0;
        // Copy address (signed)
        press_key_el(&mut rt, "hook-copy-addr-0-h-signed", &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("https://hooks.example.test/hook/h-signed")
        );
        assert_eq!(
            rt.state.app.notices.last().unwrap().message,
            "Address copied: GitHub's Payload URL."
        );

        // Copy secret (signed): puts secret on clipboard only; notice does not include secret
        press_key_el(&mut rt, "hook-copy-secret-0-h-signed", &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("mock-signed-secret-alpha")
        );
        let secret_notice = &rt.state.app.notices.last().unwrap().message;
        assert_eq!(secret_notice, "Secret copied: GitHub's Secret.");
        assert!(!secret_notice.contains("mock-signed-secret-alpha"));

        // Copy address (unsigned): puts real URL on clipboard only; notice does not include secret
        press_key_el(&mut rt, "hook-copy-addr-1-h-unsigned", &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("https://hooks.example.test/hook/h-unsigned/mock-url-secret-beta")
        );
        let unsigned_notice = &rt.state.app.notices.last().unwrap().message;
        assert_eq!(
            unsigned_notice,
            "Address copied. Keep it secret: anyone with it can message Pi."
        );
        assert!(!unsigned_notice.contains("mock-url-secret-beta"));
    }

    #[test]
    fn b228a_p182_inline_edit_instructions_dispatches_and_updates() {
        let (st, mut rx) = hooks_state(vec![sample_signed_hook()], vec![]);
        let mut rt = run(st);
        let mut clock = 3.0;

        press_key_el(&mut rt, "hook-edit-0-h-signed", &mut clock);
        assert_eq!(
            rt.state.hook_editing_id.as_deref(),
            Some("h-signed"),
            "Edit prompt opens inline editor"
        );
        assert_eq!(rt.state.hook_edit_instructions.text, "Check failing jobs");

        rt.update(|s, _| {
            s.hook_edit_instructions
                .replace_text("Inspect failed checks only.");
        });
        settle(&mut rt, clock);
        clock += 1.0;

        press_key_el(&mut rt, "hook-edit-save-0-h-signed", &mut clock);
        let mut dispatched = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            dispatched.push(cmd);
        }
        assert!(
            dispatched.iter().any(|c| matches!(
                c,
                BackendCommand::UpdateHookInstructions {
                    hook_id,
                    instructions
                } if hook_id == "h-signed" && instructions == "Inspect failed checks only."
            )),
            "expected UpdateHookInstructions command, got {dispatched:?}"
        );

        // Server response omits target_title and pip; state must preserve them and close editor
        let mut updated = sample_signed_hook();
        updated.instructions = "Inspect failed checks only.".into();
        updated.target_title.clear();
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::HookUpdated(updated));
        });
        settle(&mut rt, clock);

        assert_eq!(rt.state.hook_editing_id, None);
        let saved = &rt.state.app.hooks.as_ref().unwrap().hooks[0];
        assert_eq!(saved.instructions, "Inspect failed checks only.");
        assert_eq!(saved.target_title, "Main session");
        assert!(
            collect_texts(&rt)
                .iter()
                .any(|t| t == "Inspect failed checks only."),
            "updated instructions must render on the hook row"
        );
    }

    #[test]
    fn b228a_p180_create_form_signed_anyone_and_pip_target() {
        let (st, mut rx) = hooks_state(vec![], vec![]);
        let mut rt = run(st);
        let mut clock = 3.0;

        // Default is GitHub signed=true, anyone=false, target=This session
        assert!(rt.state.hook_create_signed);
        assert!(!rt.state.hook_create_anyone);
        assert!(!rt.state.hook_create_target_pip);

        // Turn on anyone, select PiP target, fill name & instructions, submit
        press_key_el(&mut rt, "hook-create-anyone", &mut clock);
        assert!(rt.state.hook_create_anyone);
        press_key_el(&mut rt, "hook-target-pip", &mut clock);
        assert!(rt.state.hook_create_target_pip);

        rt.update(|s, _| {
            s.hook_name_edit.replace_text("PR Triage");
            s.hook_instructions_edit
                .replace_text("Review incoming PRs");
        });
        settle(&mut rt, clock);
        clock += 1.0;

        press_key_el(&mut rt, "hook-create-btn", &mut clock);
        let cmd = rx.try_recv().expect("CreateHookWith command");
        match cmd {
            BackendCommand::CreateHookWith(h) => {
                assert_eq!(h.target, HookTarget::Pip);
                assert_eq!(h.name, "PR Triage");
                assert_eq!(h.instructions, "Review incoming PRs");
                assert!(h.signed);
                assert!(h.anyone);
            }
            other => panic!("expected CreateHookWith, got {other:?}"),
        }

        // Complete creation, then switch to "Another service" and verify signed=false, anyone=false
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::HookCreated(sample_signed_hook()));
        });
        settle(&mut rt, clock);
        clock += 1.0;

        press_key_el(&mut rt, "hook-create-anyone", &mut clock);
        press_key_el(&mut rt, "hook-mode-other", &mut clock);
        press_key_el(&mut rt, "hook-target-session", &mut clock);
        rt.update(|s, _| {
            s.hook_name_edit.replace_text("Deploy ping");
        });
        settle(&mut rt, clock);
        clock += 1.0;

        press_key_el(&mut rt, "hook-create-btn", &mut clock);
        let cmd = rx.try_recv().expect("second CreateHookWith command");
        match cmd {
            BackendCommand::CreateHookWith(h) => {
                assert_eq!(h.target, HookTarget::Session(1));
                assert_eq!(h.name, "Deploy ping");
                assert!(!h.signed);
                assert!(!h.anyone, "unsigned hooks must never send anyone=true");
            }
            other => panic!("expected CreateHookWith, got {other:?}"),
        }
    }

    #[test]
    fn b228a_p183_rotate_secret_requires_confirm_and_shows_once_without_leaking_secret() {
        let (st, mut rx) = hooks_state(vec![sample_signed_hook()], vec![]);
        let mut rt = run(st);
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        let mut clock = 3.0;

        // First press arms confirmation; does not dispatch yet
        press_key_el(&mut rt, "hook-rotate-0-h-signed", &mut clock);
        assert!(
            rx.try_recv().is_err(),
            "New secret must require confirmation before rotating"
        );
        assert_eq!(
            rt.state.hook_confirm_rotate_id.as_deref(),
            Some("h-signed")
        );

        // Confirm dispatches RotateHookSecret
        press_key_el(&mut rt, "hook-rotate-confirm-0-h-signed", &mut clock);
        let cmd = rx.try_recv().expect("RotateHookSecret command");
        assert!(matches!(
            cmd,
            BackendCommand::RotateHookSecret { ref hook_id } if hook_id == "h-signed"
        ));

        // Apply rotated response: fresh banner shows once, secret is NEVER shown in text or notice
        let mut rotated = sample_signed_hook();
        rotated.secret = Some("mock-rotated-secret-gamma".into());
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::HookRotated(rotated));
        });
        settle(&mut rt, clock);
        clock += 1.0;

        let texts = collect_texts(&rt);
        assert!(
            texts.iter().any(|t| t.contains("New secret ready")),
            "expected one-time fresh banner after rotate"
        );
        assert!(
            texts.iter().all(|t| !t.contains("mock-rotated-secret-gamma")),
            "rotated secret must never appear in UI text"
        );
        assert!(
            !rt.state
                .app
                .notices
                .last()
                .unwrap()
                .message
                .contains("mock-rotated-secret-gamma"),
            "rotated secret must never appear in notices"
        );

        // Copy secret puts the NEW secret on the clipboard
        press_key_el(&mut rt, "hook-copy-secret-0-h-signed", &mut clock);
        assert_eq!(
            board.text().as_deref().map(String::as_str),
            Some("mock-rotated-secret-gamma")
        );

        // Dismiss clears the one-time banner
        press_key_el(&mut rt, "hook-fresh-dismiss-0-h-signed", &mut clock);
        assert_eq!(rt.state.hook_fresh_id, None);
    }

    #[test]
    fn b228a_p184_repo_watch_anyone_toggle_confirms_on_and_dispatches_off() {
        let (st, mut rx) = hooks_state(vec![], vec![sample_watch(false)]);
        let mut rt = run(st);
        let mut clock = 3.0;

        // Turning ON asks for confirmation first
        press_key_el(&mut rt, "watch-anyone-0-w-1", &mut clock);
        assert!(
            rx.try_recv().is_err(),
            "turning on allow-anyone must confirm first"
        );
        assert_eq!(rt.state.watch_confirm_anyone_id.as_deref(), Some("w-1"));

        press_key_el(&mut rt, "watch-anyone-confirm-0-w-1", &mut clock);
        let cmd = rx.try_recv().expect("SetRepoWatchAnyone(true)");
        assert!(matches!(
            cmd,
            BackendCommand::SetRepoWatchAnyone {
                ref watch_id,
                anyone: true
            } if watch_id == "w-1"
        ));

        // Now mark watch.anyone = true and toggle OFF: dispatches immediately with no confirm
        rt.update(|s, _| {
            s.app.hooks.as_mut().unwrap().repo_watches[0].anyone = true;
        });
        settle(&mut rt, clock);
        clock += 1.0;

        press_key_el(&mut rt, "watch-anyone-0-w-1", &mut clock);
        let cmd = rx.try_recv().expect("SetRepoWatchAnyone(false)");
        assert!(matches!(
            cmd,
            BackendCommand::SetRepoWatchAnyone {
                ref watch_id,
                anyone: false
            } if watch_id == "w-1"
        ));
    }

    #[test]
    fn b228a_t46_hooks_sheet_controls_have_button_role_focus_ring_and_no_overflow() {
        let mut long_hook = sample_signed_hook();
        long_hook.name = "very-long-webhook-name-without-spaces-for-overflow-verification-1234567890"
            .into();
        long_hook.instructions =
            "Check every deployment failure across https://example.invalid/super/long/unbroken/path/segment/to/verify/wrapping"
                .into();
        long_hook.target_title =
            "VeryLongTargetSessionTitleThatShouldTruncateCleanlyWithoutOverflow".into();
        let mut long_watch = sample_watch(true);
        long_watch.repo = "organization-with-a-very-long-name/repository-with-a-very-long-slug".into();
        long_watch.note = Some(
            "waiting on https://api.github.com/repos/organization-with-a-very-long-name/repository-with-a-very-long-slug/issues"
                .into(),
        );

        let (mut st, _rx) = hooks_state(vec![long_hook, sample_unsigned_hook()], vec![long_watch]);
        st.hook_name_edit.replace_text("Ready");
        let focus_ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st);

        // Layout invariant: zero horizontal overflows
        assert_no_horizontal_overflow(
            &rt,
            "hooks-modal-card",
            "hooks modal with long server text",
        );

        // T-46 accessibility: every button, toggle, segment, and close button has role="button",
        // accessible name, and focusable=true
        let expected_controls = [
            ("hooks-close", "Close"),
            ("hook-refresh-btn", "Refresh"),
            ("hook-mode-github", "GitHub"),
            ("hook-mode-other", "Another service"),
            (
                "hook-create-anyone",
                "Allow posts from anyone outside the repository",
            ),
            ("hook-target-session", "This session"),
            ("hook-target-pip", "PiP"),
            ("hook-create-btn", "Make webhook"),
            ("hook-copy-addr-0-h-signed", "Copy address"),
            ("hook-copy-secret-0-h-signed", "Copy secret"),
            ("hook-edit-0-h-signed", "Edit prompt"),
            ("hook-rotate-0-h-signed", "New secret"),
            ("hook-rm-0-h-signed", "Remove"),
            ("watch-anyone-0-w-1", "Allow anyone's comments"),
            ("watch-rm-0-w-1", "Remove"),
        ];
        for (key, expected_label) in expected_controls {
            let el = find_el(&rt, key);
            assert_eq!(
                el.role, "button",
                "T-46: `{key}` must expose role=button"
            );
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name, expected_label,
                "T-46: `{key}` must expose accessible name `{expected_label}`"
            );
            assert!(el.focusable, "T-46: `{key}` must be focusable");
        }

        // Tabbing into the sheet paints the kit focus ring
        let mut clock = 3.0;
        let mut saw_ring = false;
        for _ in 0..8 {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            clock += 0.05;
            rt.frame(clock);
            if has_kit_focus_ring(&mut rt, clock, focus_ring_color) {
                saw_ring = true;
                break;
            }
        }
        assert!(
            saw_ring,
            "T-46: Tabbing through Hooks sheet controls must paint the kit focus ring"
        );
    }
}
