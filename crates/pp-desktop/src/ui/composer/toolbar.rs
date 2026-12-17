
use pp_protocol::types::ConversationId;
use pp_state::{
    AppAction, RoomState, SendMode,
};
use rune::{
    Color, Cursor, El, FileDialogOptions,
    Tx, row, spacer, text,
};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::mode::render_send_mode_segment;
use super::{has_blocking_attachments, short_model_label};

pub(super) fn render_composer_toolbar(
    s: &DesktopState,
    room: &RoomState,
    room_id: ConversationId,
    is_shell: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let plan_on = room.plan.as_ref().is_some_and(|p| p.on);
    let busy = room.is_busy();
    let is_empty = s.composer_edit.text.trim().is_empty();
    let is_subagent = room.header.kind == "subagent";

    let uploading_any = s.pending_attachments.iter().any(|a| a.uploading);
    let error_any = s.pending_attachments.iter().any(|a| a.error.is_some());
    let has_ready_attachments = s.pending_attachments.iter().any(|a| a.uploaded.is_some());
    let blocked_by_attachments = uploading_any || error_any;
    let can_submit = (!is_empty || has_ready_attachments) && !blocked_by_attachments;

    // Left controls: Attach, Model + Thinking pill, Plan pill (non-subagent), History Search, Compact/queue pill
    let mut left = row()
        .key("composer-toolbar-left")
        .items_center()
        .gap(6.0)
        .shrink()
        .min_w(0.0);

    // Attach button
    left = left.child(
        row()
            .key("composer-attach-btn")
            .role("button")
            .label("Attach files")
            .help("Attach files (or drag and drop onto composer)")
            .cursor(Cursor::Pointer)
            .hit()
            .center()
            .size(28.0, 28.0)
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .on_press(move |_s: &mut DesktopState, tx: &mut Tx| {
                tx.open_files(
                    FileDialogOptions {
                        title: "Attach files".into(),
                        ..Default::default()
                    },
                    move |s: &mut DesktopState, res, _| {
                        if let Ok(Some(paths)) = res {
                            for p in paths {
                                s.enqueue_attachment_upload(room_id, p);
                            }
                        }
                    },
                );
            })
            .child(icons::svg(&icons::CLIP, 15.0, t.muted)),
    );

    // Model + Thinking pill
    left = left.child(render_model_chip(room, k, t));

    // Plan mode pill — hidden for subagent rooms (matching Web parity)
    if !is_subagent {
        let plan_fg = if plan_on { t.brand } else { t.muted };
        left = left.child(
            row()
                .key("composer-plan-toggle")
                .role("button")
                .label(if plan_on {
                    "Disable plan mode"
                } else {
                    "Enable plan mode"
                })
                .help("Toggle read-only planning mode (/plan)")
                .cursor(Cursor::Pointer)
                .hit()
                .items_center()
                .h(28.0)
                .gap(5.5)
                .px(10.0)
                .radius(8.0)
                .fill(if plan_on { t.brand_soft } else { t.well })
                .hover_fill(if plan_on {
                    t.brand.alpha(0.22)
                } else {
                    t.card_raised
                })
                .border(
                    1.0,
                    if plan_on {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::SetPlan {
                        id: room_id,
                        on: !plan_on,
                    });
                })
                .child(icons::svg(&icons::PLAN, 13.0, plan_fg))
                .child(text("Plan").font(k.ty.small_medium).color(plan_fg)),
        );
    }

    // History search button
    left = left.child(
        row()
            .key("composer-history-btn")
            .role("button")
            .label("Search prompt history")
            .help("Prompt history (Ctrl R)")
            .cursor(Cursor::Pointer)
            .hit()
            .center()
            .size(28.0, 28.0)
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .on_press(|s: &mut DesktopState| {
                s.open_overlay(Overlay::HistorySearch);
            })
            .child(icons::svg(&icons::HISTORY, 14.5, t.muted)),
    );

    // Compact subtle pill when context >= 70%
    if let Some(pct) = room.context_percent()
        && pct >= 70.0
    {
        let compact_fg = if pct >= 85.0 { t.err } else { t.warn };
        let compact_bg = if pct >= 85.0 { t.err_soft } else { t.warn_soft };
        left = left.child(
            row()
                .key("composer-compact-pill")
                .role("button")
                .label("Compact context")
                .help("Summarize earlier turns to reclaim context window (/compact)")
                .cursor(Cursor::Pointer)
                .hit()
                .items_center()
                .h(28.0)
                .gap(5.0)
                .px(9.0)
                .radius(8.0)
                .fill(compact_bg)
                .hover_fill(compact_fg.alpha(0.22))
                .border(1.0, compact_fg.alpha(0.35))
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::Compact(room_id));
                })
                .child(icons::svg(&icons::COMPACT, 12.5, compact_fg))
                .child(
                    text(format!("Compact · {:.0}%", pct.round()))
                        .font(k.ty.small_medium)
                        .color(compact_fg),
                ),
        );
    } else if !room.inbox.is_empty() {
        left = left.child(
            row()
                .key("composer-queue-badge")
                .items_center()
                .h(24.0)
                .px(8.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(format!("{} queued", room.inbox.len()))
                        .font(k.ty.small)
                        .color(t.muted),
                ),
        );
    }

    // Right controls: (when busy: Steer/Queue toggle + circular Stop) + circular coral Send
    let mut right = row()
        .key("composer-toolbar-right")
        .items_center()
        .gap(6.0);

    if busy {
        right = right.child(render_send_mode_segment(s.app.send_mode, k, t));

        right = right.child(
            row()
                .key("composer-stop-btn")
                .role("button")
                .label("Stop generation")
                .help("Stop active generation (Esc twice)")
                .cursor(Cursor::Pointer)
                .hit()
                .center()
                .size(30.0, 30.0)
                .radius(15.0)
                .fill(t.err_soft)
                .hover_fill(t.err.alpha(0.24))
                .border(1.0, t.err.alpha(0.42))
                .on_press(move |s: &mut DesktopState| {
                    s.dispatch(AppAction::Abort(room_id));
                })
                .child(icons::svg(&icons::STOP, 12.0, t.err)),
        );
    }

    let send_help = if error_any {
        "Remove or retry failed attachment before sending"
    } else if uploading_any {
        "Waiting for attachments to finish uploading…"
    } else if is_shell {
        "Run shell command (Enter)"
    } else if busy {
        match s.app.send_mode {
            SendMode::Steer => "Steer current run (Enter)",
            SendMode::FollowUp => "Queue follow-up message (Enter)",
            SendMode::Interrupt => "Interrupt and send (Enter)",
        }
    } else {
        "Send message (Enter)"
    };

    let send_icon = if is_shell {
        &icons::TERMINAL
    } else {
        &icons::SEND
    };
    let send_icon_size = if is_shell {
        13.5
    } else if busy {
        14.5
    } else {
        15.0
    };
    let active_fill = if is_shell { t.warn } else { t.brand };

    let mut send_btn = row()
        .key("composer-send-btn")
        .role("button")
        .label(send_help)
        .help(send_help)
        .center()
        .size(30.0, 30.0)
        .radius(15.0);

    if can_submit {
        send_btn = send_btn
            .cursor(Cursor::Pointer)
            .hit()
            .fill(active_fill)
            .hover_fill(k.on(k.c.submit_hover, active_fill))
            .on_press(|s: &mut DesktopState| {
                if !has_blocking_attachments(s) {
                    s.submit_composer();
                }
            })
            .child(icons::svg(send_icon, send_icon_size, t.brand_ink));
    } else {
        send_btn = send_btn
            .cursor(if blocked_by_attachments {
                Cursor::NotAllowed
            } else {
                Cursor::Default
            })
            .hit()
            .fill(t.card_raised)
            .border(1.0, if error_any { t.err.alpha(0.4) } else { t.hair })
            .child(icons::svg(
                send_icon,
                send_icon_size,
                if error_any { t.err.alpha(0.7) } else { t.faint },
            ));
    }

    right = right.child(send_btn);

    row()
        .key("composer-toolbar")
        .w_full()
        .items_center()
        .gap(8.0)
        .pt(6.0)
        .child(left)
        .child(spacer())
        .child(right)
}

fn render_model_chip(room: &RoomState, k: &Kit, t: &PocketTokens) -> El {
    let model_label = short_model_label(room);
    let thinking = room.agent.thinking_level.trim();
    let show_thinking = !thinking.is_empty() && !thinking.eq_ignore_ascii_case("off");
    let model_help = format!("Switch model and thinking level ({})", icons::mod_chord("M"));

    let mut chip = row()
        .key("composer-model-chip")
        .role("button")
        .label(format!("Model: {model_label}"))
        .help(model_help)
        .cursor(Cursor::Pointer)
        .hit()
        .items_center()
        .h(28.0)
        .gap(5.0)
        .px(10.0)
        .radius(8.0)
        .fill(t.well)
        .hover_fill(t.card_raised)
        .border(1.0, t.hair)
        .shrink()
        .min_w(0.0)
        .on_press(|s: &mut DesktopState| {
            s.model_filter_edit.clear();
            s.open_overlay(Overlay::ModelPicker);
        })
        .child(
            text(model_label)
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate(),
        );

    if show_thinking {
        chip = chip
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(
                text(thinking.to_ascii_lowercase())
                    .font(k.ty.small)
                    .color(t.muted),
            );
    }

    chip.child(icons::svg(&icons::CHEVRON_DOWN, 12.0, t.muted))
}
