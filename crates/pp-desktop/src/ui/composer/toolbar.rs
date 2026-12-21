
use pp_protocol::types::ConversationId;
use pp_state::{
    AppAction, RoomState, SendMode,
};
use rune::{
    Color, Cursor, El, FileDialogOptions, TextStyle,
    Tx, row, spacer, text,
};
use rune_kit::{Kit, Loader, headless};

use crate::app_state::{DesktopState, DictationTarget, MIC_ARIA_LABEL, MicButtonState, Overlay};
use crate::ext_ui::slots::{
    ExtComposerButton, arranged_composer_slot, extension_composer_items, run_ext_composer_action,
};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};

use super::mode::render_send_mode_segment;
use super::more::{ComposerMoreAction, ComposerMoreEntry, render_more_control};
use super::{has_blocking_attachments, short_model_label};

const TOOLBAR_KEY: &str = "composer-toolbar";
/// Safety buffer so glyph rounding never pushes an item past the toolbar edge.
const TOOLBAR_SLACK: f32 = 4.0;
const ICON_BTN_SIZE: f32 = 28.0;
const ROUND_BTN_SIZE: f32 = 30.0;
const RIGHT_GAP: f32 = 6.0;
/// Floor width for the model name (~8 characters with ellipsis) before other left controls
/// compact or drop to protect the model name.
const MODEL_NAME_MIN_FLOOR: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToolbarForm {
    show_thinking: bool,
    tight: bool,
    show_queue: bool,
    short_compact: bool,
    icon_plan: bool,
    show_ext: bool,
    show_history: bool,
    show_compact: bool,
    show_plan: bool,
    show_caret: bool,
    show_attach: bool,
}

impl ToolbarForm {
    const FULL: Self = Self {
        show_thinking: true,
        tight: false,
        show_queue: true,
        short_compact: false,
        icon_plan: false,
        show_ext: true,
        show_history: true,
        show_compact: true,
        show_plan: true,
        show_caret: true,
        show_attach: true,
    };

    fn toolbar_gap(self) -> f32 {
        if self.tight { 6.0 } else { 8.0 }
    }

    fn left_gap(self) -> f32 {
        if self.tight { 4.0 } else { 6.0 }
    }

    fn chip_px(self) -> f32 {
        if self.tight { 7.0 } else { 10.0 }
    }

    fn chip_gap(self) -> f32 {
        if self.tight { 4.0 } else { 5.0 }
    }
}

struct ToolbarMetrics {
    has_attach: bool,
    has_thinking: bool,
    has_plan: bool,
    has_history: bool,
    has_compact: bool,
    has_queue: bool,
    ext_count: usize,
    name_natural_w: f32,
    name_min_w: f32,
    thinking_text_w: f32,
    dot_text_w: f32,
    plan_full_w: f32,
    compact_full_w: f32,
    compact_short_w: f32,
    queue_w: f32,
    right_w: f32,
}

impl ToolbarMetrics {
    fn has_folded(&self, form: ToolbarForm) -> bool {
        (self.ext_count > 0 && !form.show_ext)
            || (self.has_history && !form.show_history)
            || (self.has_compact && !form.show_compact)
            || (self.has_plan && !form.show_plan)
            || (self.has_attach && !form.show_attach)
    }

    fn toolbar_needed_width(&self, form: ToolbarForm, name_w: f32) -> f32 {
        let mut left_items: Vec<f32> = Vec::with_capacity(6 + self.ext_count);
        if self.has_attach && form.show_attach {
            left_items.push(ICON_BTN_SIZE);
        }

        let chip_gap = form.chip_gap();
        let mut chip_w = form.chip_px() * 2.0 + 2.0 + name_w;
        if form.show_thinking && self.has_thinking {
            chip_w += chip_gap + self.dot_text_w + chip_gap + self.thinking_text_w;
        }
        if form.show_caret {
            chip_w += chip_gap + 12.0;
        }
        left_items.push(chip_w);

        if self.has_plan && form.show_plan {
            left_items.push(if form.icon_plan {
                ICON_BTN_SIZE
            } else {
                self.plan_full_w
            });
        }
        if self.has_history && form.show_history {
            left_items.push(ICON_BTN_SIZE);
        }
        if self.has_compact && form.show_compact {
            left_items.push(if form.short_compact {
                self.compact_short_w
            } else {
                self.compact_full_w
            });
        } else if self.has_queue && form.show_queue {
            left_items.push(self.queue_w);
        }
        if form.show_ext {
            left_items.extend(std::iter::repeat_n(ICON_BTN_SIZE, self.ext_count));
        }
        if self.has_folded(form) {
            left_items.push(ICON_BTN_SIZE);
        }

        let left_w: f32 = left_items.iter().sum::<f32>()
            + form.left_gap() * left_items.len().saturating_sub(1) as f32;
        // Left cluster, spacer, right cluster: two gaps.
        left_w + form.toolbar_gap() * 2.0 + self.right_w + TOOLBAR_SLACK
    }

    fn fit(&self, avail: f32) -> ToolbarForm {
        let mut form = ToolbarForm::FULL;
        if !self.has_thinking {
            form.show_thinking = false;
        } else if self.toolbar_needed_width(form, self.name_natural_w) <= avail {
            return form;
        } else {
            // Model name has priority: drop the thinking level first before shrinking the name
            // or compacting other toolbar controls.
            form.show_thinking = false;
        }

        let steps: &[fn(&mut ToolbarForm)] = &[
            |f| f.tight = true,
            |f| f.show_queue = false,
            |f| f.short_compact = true,
            |f| f.icon_plan = true,
            |f| f.show_ext = false,
            |f| f.show_history = false,
            |f| f.show_compact = false,
            |f| f.show_plan = false,
            |f| f.show_caret = false,
            |f| f.show_attach = false,
        ];

        for apply in steps {
            if self.toolbar_needed_width(form, self.name_min_w) <= avail {
                break;
            }
            apply(&mut form);
        }
        form
    }
}

fn toolbar_width() -> f32 {
    rune::memo::layout_with(TOOLBAR_KEY, |r: [f32; 4]| (r[2] * 2.0).round() / 2.0)
        .or_else(rune::memo::window_width)
        .unwrap_or(f32::INFINITY)
}

fn text_width(s: &str, style: TextStyle) -> f32 {
    rune::text::measure(s, &[], style, None).0
}

fn send_mode_segment_width(active: SendMode, k: &Kit) -> f32 {
    let options: &[(SendMode, &str)] = if active == SendMode::Interrupt {
        &[
            (SendMode::Steer, "Steer"),
            (SendMode::FollowUp, "Queue"),
            (SendMode::Interrupt, "Interrupt"),
        ]
    } else {
        &[(SendMode::Steer, "Steer"), (SendMode::FollowUp, "Queue")]
    };
    let pills: f32 = options
        .iter()
        .map(|&(mode, label)| {
            let style = if mode == active {
                k.ty.small_medium
            } else {
                k.ty.small
            };
            16.0 + text_width(label, style)
        })
        .sum();
    // 2 pt padding each side, 2 pt border safety, 2 pt gap between pills.
    4.0 + 2.0 + 2.0 * options.len().saturating_sub(1) as f32 + pills
}

fn full_model_label(room: &RoomState) -> String {
    if let Some(name) = room
        .agent
        .model_name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        return name.to_string();
    }
    short_model_label(room)
}

pub(super) fn open_attach_file_dialog(room_id: ConversationId, s: &mut DesktopState, tx: &mut Tx) {
    // SI-02: with no file chooser, say so and ask for no dialog.
    if crate::file_dialogs::chooser_available() == Some(false) {
        s.app.push_notice(
            "error",
            format!(
                "{} Drag files into the message box instead.",
                crate::file_dialogs::NO_CHOOSER_NOTICE
            ),
        );
        return;
    }
    tx.open_files(
        FileDialogOptions {
            title: "Attach files".into(),
            ..Default::default()
        },
        move |s: &mut DesktopState, res, _| match res {
            Ok(Some(paths)) => {
                for p in paths {
                    s.enqueue_attachment_upload(room_id, p);
                }
            }
            Ok(None) => {}
            Err(err) => {
                let raw = err.to_string();
                let first = if crate::file_dialogs::is_no_chooser_error(&raw) {
                    crate::file_dialogs::NO_CHOOSER_NOTICE.to_string()
                } else {
                    crate::file_dialogs::refusal_notice("Cannot open the file dialog", &raw)
                };
                s.app.push_notice(
                    "error",
                    format!("{first} Drag files into the message box instead."),
                );
            }
        },
    );
}

fn render_ext_composer_button(
    slot_id: &str,
    ext: &ExtComposerButton,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let fg = if ext.on { t.brand } else { t.muted };
    let tooltip = if ext.module.trim().is_empty() {
        ext.title.clone()
    } else {
        format!("{} ({})", ext.title, ext.module)
    };
    let mut body = row()
        .key(format!("composer-ext-{slot_id}"))
        .help(tooltip)
        .center()
        .size(ICON_BTN_SIZE, ICON_BTN_SIZE)
        .radius(k.ext::<pp_design::DesignTokens>().radius.control)
        .fill(if ext.on {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if ext.on {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .border(
            1.0,
            if ext.on {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .child(icons::svg(ext.icon, 14.5, fg).a11y_hidden());
    if ext.badge.as_deref().is_some_and(|b| !b.is_empty()) {
        body = body.child(
            rune::el()
                .size(5.0, 5.0)
                .radius(t.r_pill)
                .fill(t.brand)
                .a11y_hidden(),
        );
    }

    let action = ext.action.clone();
    let label = if let Some(badge) = ext.badge.as_deref().filter(|b| !b.is_empty()) {
        format!("{}, {badge}", ext.title)
    } else {
        ext.title.clone()
    };

    if ext.toggle {
        sheet_toggle(body, label, None, ext.on, k, move |st: &mut DesktopState| {
            run_ext_composer_action(st, &action);
        })
    } else {
        sheet_button(body, label, false, k, move |st: &mut DesktopState| {
            run_ext_composer_action(st, &action);
        })
    }
}

pub(super) fn render_composer_toolbar(
    s: &DesktopState,
    room: &RoomState,
    room_id: ConversationId,
    is_shell: bool,
    ds: pp_design::Ds<'_>,
    t: &PocketTokens,
) -> El {
    let k = ds.kit;
    let plan_on = room.plan.as_ref().is_some_and(|p| p.on);
    let busy = room.is_busy();
    let sending = s.is_sending(room_id);
    let is_empty = s.composer_edit.text.trim().is_empty();
    let is_subagent = room.header.kind == "subagent";

    let uploading_any = s.pending_attachments.iter().any(|a| a.uploading);
    let error_any = s.pending_attachments.iter().any(|a| a.error.is_some());
    let has_ready_attachments = s.pending_attachments.iter().any(|a| a.uploaded.is_some());
    let blocked_by_attachments = uploading_any || error_any;
    let can_submit = !sending && (!is_empty || has_ready_attachments) && !blocked_by_attachments;

    let model_label = short_model_label(room);
    let thinking = room.agent.thinking_level.trim();
    let has_thinking = !thinking.is_empty() && !thinking.eq_ignore_ascii_case("off");
    let thinking_lower = thinking.to_ascii_lowercase();

    let compact_pct = room.context_percent().filter(|&pct| pct >= 70.0);
    let compact_full_label = compact_pct.map(|pct| format!("Compact · {:.0}%", pct.round()));
    let compact_short_label = compact_pct.map(|pct| format!("{:.0}%", pct.round()));
    let queue_label = (compact_pct.is_none() && !room.inbox.is_empty())
        .then(|| format!("{} queued", room.inbox.len()));

    let mic_state = s.session_mic_button_state(room_id);
    let has_mic = !matches!(mic_state, MicButtonState::Hidden);
    let mic_w = if has_mic {
        ROUND_BTN_SIZE + RIGHT_GAP
    } else {
        0.0
    };

    let name_natural_w = text_width(&model_label, ds.ty.small_medium);
    let eight_char_w = text_width("aaaaaaaa", ds.ty.small_medium).max(MODEL_NAME_MIN_FLOOR);
    let right_w = if busy {
        send_mode_segment_width(s.app.send_mode, k)
            + RIGHT_GAP
            + ROUND_BTN_SIZE
            + RIGHT_GAP
            + mic_w
            + ROUND_BTN_SIZE
    } else {
        mic_w + ROUND_BTN_SIZE
    };

    let arranged = arranged_composer_slot(
        &s.app.composer_order,
        &s.app.composer_hidden,
        extension_composer_items(s),
    );
    let visible_slot_items: Vec<_> = arranged.into_iter().filter(|a| !a.hidden).collect();
    let slot_has = |id: &str| visible_slot_items.iter().any(|a| a.item.id == id);
    let has_attach = slot_has("core:attach");
    let has_plan = !is_subagent && slot_has("core:plan");
    let has_history = slot_has("core:history");
    let has_compact = compact_pct.is_some() && slot_has("core:compact");
    let ext_count = visible_slot_items
        .iter()
        .filter(|a| a.item.ext_button.is_some())
        .count();

    let metrics = ToolbarMetrics {
        has_attach,
        has_thinking,
        has_plan,
        has_history,
        has_compact,
        has_queue: !has_compact && queue_label.is_some(),
        ext_count,
        name_natural_w,
        name_min_w: name_natural_w.min(eight_char_w),
        thinking_text_w: if has_thinking {
            text_width(&thinking_lower, ds.ty.small)
        } else {
            0.0
        },
        dot_text_w: if has_thinking {
            text_width("·", ds.ty.small)
        } else {
            0.0
        },
        plan_full_w: 20.0 + 2.0 + 13.0 + 5.5 + text_width("Plan", k.ty.small_medium),
        compact_full_w: compact_full_label
            .as_deref()
            .map_or(0.0, |lbl| 18.0 + 2.0 + 12.5 + 5.0 + text_width(lbl, k.ty.small_medium)),
        compact_short_w: compact_short_label
            .as_deref()
            .map_or(0.0, |lbl| 14.0 + 2.0 + 12.5 + 4.0 + text_width(lbl, k.ty.small_medium)),
        queue_w: queue_label
            .as_deref()
            .map_or(0.0, |lbl| 16.0 + 2.0 + text_width(lbl, k.ty.small)),
        right_w,
    };
    let form = metrics.fit(toolbar_width());

    // Left controls in arranged composer slot order (P-147), folding overflow into `⋯`
    let mut left = row()
        .key("composer-toolbar-left")
        .items_center()
        .gap(form.left_gap())
        .shrink()
        .min_w(0.0);
    let mut folded_entries: Vec<ComposerMoreEntry> = Vec::new();

    for entry in &visible_slot_items {
        match entry.item.id.as_str() {
            "core:attach" => {
                if form.show_attach {
                    let attach_body = kit_focus_ring(
                        row()
                            .key("composer-attach-btn")
                            .help("Attach files (or drag and drop onto composer)")
                            .cursor(Cursor::Pointer)
                            .hit()
                            .center()
                            .size(ICON_BTN_SIZE, ICON_BTN_SIZE)
                            .radius(ds.tokens.radius.control)
                            .fill(Color::TRANSPARENT)
                            .hover_fill(t.card_raised)
                            .child(icons::svg(&icons::CLIP, 15.0, t.muted).a11y_hidden()),
                        k,
                    );
                    left = left.child(
                        headless::Button::new(attach_body)
                            .label("Attach files")
                            .press_on_return(true)
                            .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                                open_attach_file_dialog(room_id, s, tx);
                            })
                            .build(),
                    );
                } else {
                    folded_entries.push(ComposerMoreEntry {
                        id: "core:attach".to_string(),
                        name: "Attach files".to_string(),
                        icon: &icons::CLIP,
                        toggle: false,
                        on: false,
                        badge: None,
                        action: ComposerMoreAction::Attach(room_id),
                    });
                }
            }
            "core:model" => {
                left = left.child(render_model_chip(
                    room,
                    &model_label,
                    &thinking_lower,
                    has_thinking,
                    form,
                    ds,
                ));
            }
            "core:plan" if !is_subagent => {
                if form.show_plan {
                    let plan_fg = if plan_on { t.brand } else { t.muted };
                    let plan_label = if plan_on {
                        "Plan, plan mode on"
                    } else {
                        "Plan, plan mode off"
                    };
                    let mut plan_btn = row()
                        .key("composer-plan-toggle")
                        .help("Toggle read-only planning mode (/plan)")
                        .radius(ds.tokens.radius.control)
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
                        );

                    if form.icon_plan {
                        plan_btn = plan_btn
                            .center()
                            .size(ICON_BTN_SIZE, ICON_BTN_SIZE)
                            .child(icons::svg(&icons::PLAN, 13.0, plan_fg).a11y_hidden());
                    } else {
                        plan_btn = plan_btn
                            .items_center()
                            .h(ICON_BTN_SIZE)
                            .gap(5.5)
                            .px(10.0)
                            .child(icons::svg(&icons::PLAN, 13.0, plan_fg).a11y_hidden())
                            .child(text("Plan").font(k.ty.small_medium).color(plan_fg));
                    }
                    left = left.child(sheet_toggle(
                        plan_btn,
                        plan_label,
                        None,
                        plan_on,
                        k,
                        move |s: &mut DesktopState| {
                            s.dispatch(AppAction::SetPlan {
                                id: room_id,
                                on: !plan_on,
                            });
                        },
                    ));
                } else {
                    folded_entries.push(ComposerMoreEntry {
                        id: "core:plan".to_string(),
                        name: "Plan".to_string(),
                        icon: &icons::PLAN,
                        toggle: true,
                        on: plan_on,
                        badge: None,
                        action: ComposerMoreAction::TogglePlan {
                            room_id,
                            next_on: !plan_on,
                        },
                    });
                }
            }
            "core:history" => {
                if form.show_history {
                    let history_body = row()
                        .key("composer-history-btn")
                        .help("Prompt history (Ctrl R)")
                        .center()
                        .size(ICON_BTN_SIZE, ICON_BTN_SIZE)
                        .radius(ds.tokens.radius.control)
                        .fill(Color::TRANSPARENT)
                        .hover_fill(t.card_raised)
                        .child(icons::svg(&icons::HISTORY, 14.5, t.muted).a11y_hidden());
                    left = left.child(sheet_button(
                        history_body,
                        "Search prompt history",
                        false,
                        k,
                        |s: &mut DesktopState| {
                            s.open_overlay(Overlay::HistorySearch);
                        },
                    ));
                } else {
                    folded_entries.push(ComposerMoreEntry {
                        id: "core:history".to_string(),
                        name: "Prompt history".to_string(),
                        icon: &icons::HISTORY,
                        toggle: false,
                        on: false,
                        badge: None,
                        action: ComposerMoreAction::HistorySearch,
                    });
                }
            }
            "core:compact" => {
                if let Some(pct) = compact_pct {
                    if form.show_compact {
                        let compact_fg = if pct >= 85.0 { t.err } else { t.warn };
                        let compact_bg = if pct >= 85.0 { t.err_soft } else { t.warn_soft };
                        let (compact_label, compact_px, compact_gap) = if form.short_compact {
                            (compact_short_label.clone().unwrap_or_default(), 7.0, 4.0)
                        } else {
                            (compact_full_label.clone().unwrap_or_default(), 9.0, 5.0)
                        };
                        let compact_a11y = format!("{compact_label} — Compact context");
                        let compact_body = row()
                            .key("composer-compact-pill")
                            .help("Summarize earlier turns to reclaim context window (/compact)")
                            .items_center()
                            .min_w(24.0)
                            .h(ICON_BTN_SIZE)
                            .gap(compact_gap)
                            .px(compact_px)
                            .radius(ds.tokens.radius.control)
                            .fill(compact_bg)
                            .hover_fill(compact_fg.alpha(0.22))
                            .border(1.0, compact_fg.alpha(0.35))
                            .child(icons::svg(&icons::COMPACT, 12.5, compact_fg).a11y_hidden())
                            .child(
                                text(compact_label)
                                    .font(k.ty.small_medium)
                                    .color(compact_fg),
                            );
                        left = left.child(sheet_button(
                            compact_body,
                            compact_a11y,
                            false,
                            k,
                            move |s: &mut DesktopState| {
                                s.dispatch(AppAction::Compact(room_id));
                            },
                        ));
                    } else {
                        folded_entries.push(ComposerMoreEntry {
                            id: "core:compact".to_string(),
                            name: "Compact context".to_string(),
                            icon: &icons::COMPACT,
                            toggle: false,
                            on: false,
                            badge: compact_short_label.clone(),
                            action: ComposerMoreAction::Compact(room_id),
                        });
                    }
                }
            }
            _ => {
                if let Some(ext_btn) = entry.item.ext_button.as_ref() {
                    if form.show_ext {
                        left = left.child(render_ext_composer_button(&entry.item.id, ext_btn, k, t));
                    } else {
                        folded_entries.push(ComposerMoreEntry {
                            id: entry.item.id.clone(),
                            name: ext_btn.title.clone(),
                            icon: ext_btn.icon,
                            toggle: ext_btn.toggle,
                            on: ext_btn.on,
                            badge: ext_btn.badge.clone(),
                            action: ComposerMoreAction::Ext(ext_btn.action.clone()),
                        });
                    }
                }
            }
        }
    }

    if !has_compact
        && let Some(q_label) = queue_label
        && form.show_queue
    {
        left = left.child(
            row()
                .key("composer-queue-badge")
                .items_center()
                .h(24.0)
                .px(8.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(text(q_label).font(k.ty.small).color(t.muted)),
        );
    }

    if !folded_entries.is_empty() {
        left = left.child(render_more_control(s, folded_entries, ICON_BTN_SIZE, k, t));
    } else {
        s.window_ui.more_menu.set(false);
    }

    // Right controls: (when busy: Steer/Queue toggle + circular Stop) + circular coral Send
    let mut right = row()
        .key("composer-toolbar-right")
        .items_center()
        .gap(RIGHT_GAP);

    if busy {
        right = right.child(render_send_mode_segment(s, k, t));

        let stop_body = row()
            .key("composer-stop-btn")
            .help("Stop active generation (Esc twice)")
            .center()
            .size(ROUND_BTN_SIZE, ROUND_BTN_SIZE)
            .radius(t.r_pill)
            .fill(t.err_soft)
            .hover_fill(t.err.alpha(0.24))
            .border(1.0, t.err.alpha(0.42))
            .child(icons::svg(&icons::STOP, 12.0, t.err).a11y_hidden());
        right = right.child(sheet_button(
            stop_body,
            "Stop generation",
            false,
            k,
            move |s: &mut DesktopState| {
                s.dispatch(AppAction::Abort(room_id));
            },
        ));
    }

    if let Some(mic_btn) = render_mic_button(
        "composer-mic-btn",
        mic_state,
        DictationTarget::Session(room_id),
        k,
        t,
    ) {
        right = right.child(mic_btn);
    }

    let send_label = if sending {
        "Sending"
    } else if error_any {
        "Remove or retry failed attachment before sending"
    } else if uploading_any {
        "Waiting for attachments to finish uploading…"
    } else if is_shell {
        "Run shell command"
    } else if busy {
        match s.app.send_mode {
            SendMode::Steer => "Send to steer",
            SendMode::FollowUp => "Send to queue",
            SendMode::Interrupt => "Interrupt and send",
        }
    } else {
        "Send"
    };

    let send_help = if sending {
        "Sending"
    } else if error_any {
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
        "Send (Enter)"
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
    let active_fill = if is_shell { t.warn } else { t.brand_fill };

    let send_btn = row()
        .key("composer-send-btn")
        .motion(crate::ui::motion::control())
        .help(send_help)
        .center()
        .size(ROUND_BTN_SIZE, ROUND_BTN_SIZE)
        .radius(t.r_pill);

    let send_btn = if sending {
        let body = send_btn
            .cursor(Cursor::Default)
            .hit()
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.35))
            .child(crate::ui::motion::glyph(
                Loader::new().size(14.0).color(t.brand).build(k).key("composer-send-loader"),
            ));
        headless::Button::new(body)
            .label(send_label)
            .disabled(true)
            .build()
            .busy(true)
    } else if can_submit {
        let body = kit_focus_ring(
            send_btn
                .cursor(Cursor::Pointer)
                .hit()
                .fill(active_fill)
                .hover_fill(k.on(k.c.submit_hover, active_fill))
                .child(crate::ui::motion::glyph(
                    icons::svg(send_icon, send_icon_size, t.ink_on(active_fill))
                        .key("composer-send-icon")
                        .a11y_hidden(),
                )),
            k,
        );
        headless::Button::new(body)
            .label(send_label)
            .press_on_return(true)
            .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
                if !s.is_sending(room_id) && !has_blocking_attachments(s) {
                    s.submit_composer();
                    s.flush_pending_clipboard(tx);
                }
            })
            .build()
    } else {
        let body = send_btn
            .cursor(if blocked_by_attachments {
                Cursor::NotAllowed
            } else {
                Cursor::Default
            })
            .hit()
            .fill(t.card_raised)
            .border(1.0, if error_any { t.err.alpha(0.4) } else { t.hair })
            .child(crate::ui::motion::glyph(
                icons::svg(
                    send_icon,
                    send_icon_size,
                    if error_any { t.err.alpha(0.7) } else { t.faint },
                )
                .key("composer-send-icon")
                .a11y_hidden(),
            ));
        headless::Button::new(body)
            .label(send_label)
            .disabled(true)
            .build()
    };

    right = right.child(send_btn);

    row()
        .key(TOOLBAR_KEY)
        .w_full()
        .items_center()
        .gap(form.toolbar_gap())
        .pt(6.0)
        .child(left)
        .child(spacer())
        .child(right)
}

pub(crate) fn render_mic_button(
    key: &'static str,
    state: MicButtonState,
    target: DictationTarget,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    match state {
        MicButtonState::Hidden => None,
        MicButtonState::Disabled { title } => {
            let body = row()
                .key(key)
                .help(title)
                .cursor(Cursor::NotAllowed)
                .hit()
                .center()
                .size(ROUND_BTN_SIZE, ROUND_BTN_SIZE)
                .radius(t.r_pill)
                .fill(Color::TRANSPARENT)
                .child(icons::svg(&icons::MIC, 15.0, t.faint).a11y_hidden());
            Some(
                headless::Button::new(body)
                    .label(MIC_ARIA_LABEL)
                    .pressed(false)
                    .disabled(true)
                    .build(),
            )
        }
        MicButtonState::Ready { listening, title } => {
            let (fill, hover_fill, border, icon_fg) = if listening {
                (
                    t.brand_soft,
                    t.brand.alpha(0.24),
                    Some(t.brand.alpha(0.45)),
                    t.brand,
                )
            } else {
                (Color::TRANSPARENT, t.card_raised, None, t.muted)
            };
            let mut body = row()
                .key(key)
                .help(title)
                .cursor(Cursor::Pointer)
                .hit()
                .center()
                .size(ROUND_BTN_SIZE, ROUND_BTN_SIZE)
                .radius(t.r_pill)
                .fill(fill)
                .hover_fill(hover_fill)
                .child(icons::svg(&icons::MIC, 15.0, icon_fg).a11y_hidden());
            if let Some(border_color) = border {
                body = body.border(1.0, border_color);
            }
            let body = kit_focus_ring(body, k);
            Some(
                headless::Button::new(body)
                    .label(MIC_ARIA_LABEL)
                    .pressed(listening)
                    .press_on_return(true)
                    .on_press(move |s: &mut DesktopState| {
                        s.toggle_dictation(target);
                    })
                    .build(),
            )
        }
    }
}

fn render_model_chip(
    room: &RoomState,
    model_label: &str,
    thinking_lower: &str,
    has_thinking: bool,
    form: ToolbarForm,
    ds: pp_design::Ds<'_>,
) -> El {
    let full_label = full_model_label(room);
    let unavailable_label = if room.agent.available { "" } else { ", unavailable" };
    let unavailable_help = if room.agent.available { "" } else { " (unavailable)" };
    let model_suffix = if full_label == model_label {
        "Model".to_string()
    } else {
        format!("Model: {full_label}")
    };
    let chip_label = if has_thinking {
        format!("{model_label} · {thinking_lower} — {model_suffix}{unavailable_label}")
    } else {
        format!("{model_label} — {model_suffix}{unavailable_label}")
    };
    let chip_help = if has_thinking {
        format!(
            "Model and thinking: {full_label}, {thinking_lower}{unavailable_help} (Compare: {})",
            icons::mod_chord("M")
        )
    } else {
        format!(
            "Model and thinking: {full_label}{unavailable_help} (Compare: {})",
            icons::mod_chord("M")
        )
    };

    // TagChip supplies the shrinkable label. Keep QuickAnchor as the only button
    // and use the same horizontal insets that ToolbarMetrics measured.
    let mut chip = pp_design::TagChip::new("composer-model-chip", model_label)
        .build(ds)
        .help(chip_help)
        .h(ICON_BTN_SIZE)
        .gap(form.chip_gap())
        .pl(form.chip_px())
        .pr(form.chip_px())
        .radius(ds.tokens.radius.control)
        .hover_fill(ds.tokens.surface.raised);

    if has_thinking && form.show_thinking {
        chip = chip
            .child(text("·").font(ds.ty.small).color(ds.tokens.ink.faint))
            .child(
                text(thinking_lower)
                    .font(ds.ty.small)
                    .color(ds.tokens.ink.muted),
            );
    }

    if form.show_caret {
        chip = chip.child(
            pp_design::IconId::ChevronDown
                .render(12.0, ds.tokens.ink.muted)
                .a11y_hidden(),
        );
    }

    crate::ui::overlays::QuickAnchor::Composer.trigger(chip, chip_label, ds.kit)
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::ModelRef;
    use rune::{Cx, El, Env, Runtime, col};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::ui::composer::render_composer;

    fn composer_only(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = build_kit_cached_for_state(s);
        let room = s.app.active_room().expect("active room");
        col()
            .key("test-main-col")
            .w_full()
            .child(render_composer(s, room, &k))
    }

    fn run_composer(st: DesktopState, col_w: f32) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, composer_only, (col_w, 400.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn chat_state(busy: bool) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = busy;
        if !busy {
            room.live.generation = None;
            room.live.tools.clear();
        }
        assert_eq!(room.is_busy(), busy);
        st
    }

    fn check_chip_and_toolbar(
        rt: &Runtime<DesktopState>,
        expected_short: &str,
        expected_full_in_meta: &str,
        expected_thinking: &str,
        label: &str,
    ) {
        assert_no_horizontal_overflow(rt, "composer-toolbar", label);

        let bar = rect_of(rt, "composer-toolbar");
        let all = rt.elements();
        let (chip_idx, chip) = all
            .iter()
            .enumerate()
            .find(|(_, e)| !e.exiting && e.key.as_deref() == Some("composer-model-chip"))
            .unwrap_or_else(|| panic!("{label}: composer-model-chip missing"));

        assert!(
            chip.rect[0] >= bar[0] - 0.5 && chip.rect[0] + chip.rect[2] <= bar[0] + bar[2] + 0.5,
            "{label}: chip {:?} overflows toolbar {bar:?}",
            chip.rect
        );

        assert_eq!(
            chip.role, "button",
            "{label}: the chip is the quick trigger"
        );
        assert!(
            chip.focusable,
            "{label}: the model trigger must be tabbable"
        );
        assert!(
            !all.iter()
                .any(|e| !e.exiting && e.parent == Some(chip_idx) && e.focusable),
            "{label}: the model chip must not contain another focus target"
        );
        let acc = chip
            .accessible_name
            .as_deref()
            .or(chip.label.as_deref())
            .unwrap_or("");
        assert!(
            acc.starts_with(expected_short),
            "{label}: accessible name {acc:?} must start with visible short model {expected_short:?}"
        );
        assert!(
            acc.contains(expected_full_in_meta) && acc.contains(expected_thinking),
            "{label}: accessible name {acc:?} must contain {expected_full_in_meta:?} and {expected_thinking:?}"
        );
        let tip = chip.help.as_deref().unwrap_or("");
        assert!(
            tip.contains(expected_full_in_meta) && tip.contains(expected_thinking),
            "{label}: tooltip {tip:?} must contain {expected_full_in_meta:?} and {expected_thinking:?}"
        );

        let children: Vec<_> = all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(chip_idx))
            .collect();
        let name_el = children
            .iter()
            .find(|e| e.text.as_deref() == Some(expected_short))
            .unwrap_or_else(|| panic!("{label}: model name text {expected_short:?} missing"));
        let thinking_el = children
            .iter()
            .find(|e| e.text.as_deref() == Some(expected_thinking));

        if thinking_el.is_some() {
            let expected_vis = format!("{expected_short} · {expected_thinking}");
            assert!(
                acc.starts_with(&expected_vis),
                "{label}: accessible name {acc:?} must start with visible text {expected_vis:?}"
            );
        }

        assert!(
            name_el.rect[2] >= 48.0,
            "{label}: model name width {:.1} pt is below ~8-char floor (chip {:?}, thinking present: {})",
            name_el.rect[2],
            chip.rect,
            thinking_el.is_some()
        );
        assert!(
            name_el.rect[0] + name_el.rect[2] <= chip.rect[0] + chip.rect[2] + 0.5,
            "{label}: model name {:?} runs past chip {:?}",
            name_el.rect,
            chip.rect
        );
        if thinking_el.is_some() {
            assert!(
                !name_el.text_cut,
                "{label}: thinking level stayed visible even though model name was cut (name rect {:?})",
                name_el.rect
            );
        }
    }

    #[test]
    fn b106c_l016_composer_toolbar_fits_and_keeps_model_name_at_narrow_widths() {
        for busy in [false, true] {
            for col_w in [360.0, 408.0, 480.0, 640.0] {
                let rt = run_composer(chat_state(busy), col_w);
                let label = format!("col_w={col_w} busy={busy}");
                check_chip_and_toolbar(&rt, "claude-sonnet-4-6", "Claude Sonnet 4.6", "medium", &label);
            }
        }
    }

    #[test]
    fn b106c_l016_long_model_name_drops_thinking_first_and_truncates_with_min_width() {
        let long_id = "claude-opus-4-6-extended-thinking-preview-2026";
        for busy in [false, true] {
            for col_w in [360.0, 480.0, 640.0] {
                let mut st = chat_state(busy);
                let room = st.app.rooms.get_mut(&101).expect("demo room 101");
                room.agent.model = Some(ModelRef {
                    provider: "anthropic".into(),
                    model_id: format!("anthropic/{long_id}"),
                });
                room.agent.model_name = Some("Claude Opus 4.6 Extended Thinking Preview".into());
                room.agent.thinking_level = "high".into();
                let rt = run_composer(st, col_w);
                let label = format!("long model col_w={col_w} busy={busy}");
                check_chip_and_toolbar(
                    &rt,
                    long_id,
                    "Claude Opus 4.6 Extended Thinking Preview",
                    "high",
                    &label,
                );
            }
        }
    }

    #[test]
    fn b106c_l016_thinking_shows_when_wide_and_drops_before_model_name() {
        // Wide idle composer: both model name and thinking level are visible without truncation.
        let rt_wide = run_composer(chat_state(false), 640.0);
        check_chip_and_toolbar(
            &rt_wide,
            "claude-sonnet-4-6",
            "Claude Sonnet 4.6",
            "medium",
            "wide 640 idle",
        );
        assert!(
            rt_wide
                .elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("medium")),
            "wide 640 idle composer should show the thinking level"
        );

        // Narrow idle composer (360 pt) and narrow busy composer (360 pt): thinking level is
        // dropped, model name stays visible (>= 48 pt, ~8+ chars with ellipsis), and full model
        // + level remain in label/tooltip.
        for busy in [false, true] {
            let rt_narrow = run_composer(chat_state(busy), 360.0);
            let label = format!("narrow 360 busy={busy}");
            check_chip_and_toolbar(
                &rt_narrow,
                "claude-sonnet-4-6",
                "Claude Sonnet 4.6",
                "medium",
                &label,
            );
            assert!(
                !rt_narrow
                    .elements()
                    .iter()
                    .any(|e| !e.exiting && e.text.as_deref() == Some("medium")),
                "{label}: must drop the thinking level to protect the model name"
            );
        }

        // High-context room (>= 70%, showing Compact pill instead of queue badge) also stays
        // overflow-free at 360, 480, and 640 pt.
        for col_w in [360.0, 480.0, 640.0] {
            let mut st = chat_state(true);
            let room = st.app.rooms.get_mut(&101).expect("demo room 101");
            room.agent.context_window = Some(200_000);
            room.stats.context_tokens = Some(164_000); // 82% -> Compact pill
            let rt = run_composer(st, col_w);
            let label = format!("high-context col_w={col_w}");
            check_chip_and_toolbar(
                &rt,
                "claude-sonnet-4-6",
                "Claude Sonnet 4.6",
                "medium",
                &label,
            );
        }
    }

    #[test]
    fn b106c_x36_attach_open_files_error_pushes_notice() {
        let mut st = chat_state(false);
        st.app.notices.clear();
        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }

        rt.try_click("composer-attach-btn")
            .expect("composer-attach-btn clickable");
        rt.frame(2.5);
        assert!(
            rt.file_dialog().is_some(),
            "Attach press must request a file dialog"
        );
        assert!(
            rt.file_dialog_multiple(),
            "Attach press must request multi-file selection"
        );

        rt.refuse_file_dialog("portal unavailable");
        rt.frame(3.0);
        rt.frame(3.5);

        let expected =
            "Cannot open the file dialog: portal unavailable. Drag files into the message box instead.";
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.level == "error" && n.message == expected),
            "expected error notice {expected:?}, got {:?}",
            rt.state
                .app
                .notices
                .iter()
                .map(|n| (&n.level, &n.message))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn t39_x71_composer_sending_state_shows_sending_disables_controls_and_resets_on_accept() {
        use crate::app_state::PendingAttachment;
        use crate::worker::{BackendCommand, BackendEvent};

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();

        st.composer_edit.replace_text("hello server");
        st.submit_composer();
        assert!(st.is_sending(101), "is_sending must be true while awaiting server");

        let mut request_id = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::SubmitWithAttachments {
                id: 101,
                request_id: rid,
                ..
            } = cmd
            {
                request_id = Some(rid);
            }
        }
        let request_id = request_id.expect("expected SubmitWithAttachments command");

        // Present a quote and a pending ready attachment to verify remove buttons are disabled.
        st.app
            .set_quoted_entry(101, Some((7, "quoted line".into())));
        st.pending_attachments.of_mut(101).push(PendingAttachment {
            local_id: 99,
            filename: "later.txt".into(),
            mime: "text/plain".into(),
            size: 12,
            uploading: false,
            error: None,
            uploaded: Some(pp_protocol::UploadedAttachment {
                path: "uploads/101/later.txt".into(),
                name: "later.txt".into(),
                mime: "text/plain".into(),
                size: 12,
            }),
            preview_key: None,
        });

        // No programmatic insert while sending (web composer.js:780).
        st.insert_into_composer("should not insert".into());
        assert_eq!(st.composer_edit.text, "", "insert_into_composer must be ignored while sending");

        let mut rt = run_composer(st, 640.0);
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "sending state at 640");

        let find = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} missing"))
        };

        let send_btn = find(&rt, "composer-send-btn");
        assert_eq!(
            send_btn.accessible_name.as_deref().or(send_btn.label.as_deref()),
            Some("Sending"),
            "composer-send-btn must be named Sending while in-flight"
        );
        assert_eq!(
            send_btn.help.as_deref(),
            Some("Sending"),
            "composer-send-btn tooltip must be Sending with no Enter hint"
        );
        assert!(send_btn.disabled, "composer-send-btn must be disabled while sending");
        assert!(send_btn.busy, "composer-send-btn must report busy while sending");
        assert_eq!(find(&rt, "composer-send-loader").opacity, 1.0);
        assert!(
            !send_btn.focusable,
            "composer-send-btn must not be pressable/focusable while sending"
        );

        let card = find(&rt, "composer-card");
        assert!(card.busy, "composer-card must report busy while sending");

        let quote_dismiss = find(&rt, "composer-quote-dismiss");
        assert!(quote_dismiss.disabled, "quote dismiss button must be disabled while sending");
        let att_remove = find(&rt, "pending-att-remove-99");
        assert!(att_remove.disabled, "attachment remove button must be disabled while sending");

        // Clicking disabled buttons while sending must do nothing.
        let _ = rt.try_click("composer-quote-dismiss");
        let _ = rt.try_click("pending-att-remove-99");
        let _ = rt.try_click("composer-send-btn");
        rt.frame(2.5);
        assert!(
            rt.state.app.quoted_entry_of(101).is_some(),
            "disabled quote dismiss must not clear quote while sending"
        );
        assert_eq!(
            rt.state.pending_attachments.of(101).len(),
            1,
            "disabled attachment remove must not drop chip while sending"
        );
        assert!(
            rx.try_recv().is_err(),
            "clicking disabled send button while sending must not submit again"
        );

        // Once the server accepts the send, Sending clears and Send is restored.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::SubmitAccepted {
                conv_id: 101,
                request_id,
            });
        });
        assert!(!rt.state.is_sending(101));
        rt.frame(0.5);
        rt.frame(0.5);

        let send_btn_after = find(&rt, "composer-send-btn");
        assert_eq!(
            send_btn_after
                .accessible_name
                .as_deref()
                .or(send_btn_after.label.as_deref()),
            Some("Send"),
            "composer-send-btn must return to Send after SubmitAccepted"
        );
        assert!(!send_btn_after.busy);
        assert_eq!(send_btn.rect[2..], send_btn_after.rect[2..]);
        assert_eq!(find(&rt, "composer-send-icon").opacity, 1.0);
        assert!(
            !find(&rt, "composer-quote-dismiss").disabled,
            "quote dismiss must re-enable after SubmitAccepted"
        );
        assert!(
            !find(&rt, "pending-att-remove-99").disabled,
            "attachment remove must re-enable after SubmitAccepted"
        );
    }

    #[inline(never)]
    fn assert_chip_name_matches_visible(col_w: f32, thinking_off: bool, label: &str) {
        let mut st = chat_state(false);
        if thinking_off {
            st.app
                .rooms
                .get_mut(&101)
                .expect("demo room 101")
                .agent
                .thinking_level = "off".into();
        }
        let rt = run_composer(st, col_w);
        let all = rt.elements();
        let (chip_idx, chip) = all
            .iter()
            .enumerate()
            .find(|(_, e)| !e.exiting && e.key.as_deref() == Some("composer-model-chip"))
            .unwrap_or_else(|| panic!("X-231 {label}: composer-model-chip missing"));

        let visible_texts: Vec<&str> = all
            .iter()
            .filter(|e| !e.exiting && e.parent == Some(chip_idx))
            .filter_map(|e| e.text.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .collect();
        let visible_joined = visible_texts.join(" ");
        let acc = chip
            .accessible_name
            .as_deref()
            .or(chip.label.as_deref())
            .unwrap_or("");
        assert!(
            acc.starts_with(&visible_joined),
            "X-231 {label}: accessible name {acc:?} must start with visible text {visible_joined:?}"
        );
        assert!(
            acc.contains("Claude Sonnet 4.6"),
            "X-231 {label}: accessible name {acc:?} must still identify the full model name"
        );
        if !thinking_off {
            assert!(
                acc.contains("medium"),
                "X-231 {label}: accessible name {acc:?} must still include thinking level"
            );
        }

        let mismatches: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("composer-model-chip"))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::LabelInNameMismatch
                        | rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            mismatches.is_empty(),
            "X-231 {label}: composer-model-chip must have zero LabelInNameMismatch/UnnamedControl/FocusRoleMismatch, got: {mismatches:#?}"
        );
    }

    #[test]
    fn t105_x231_chip_name_starts_with_visible_text() {
        assert_chip_name_matches_visible(640.0, false, "wide 640 with thinking");
        assert_chip_name_matches_visible(360.0, false, "narrow 360 thinking hidden");
        assert_chip_name_matches_visible(640.0, true, "wide 640 thinking off");
    }

    fn t121_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn t121_has_kit_focus_ring(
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
                    && t121_color_close(*color, ring_color)
            )
        })
    }

    fn t121_tab_to(rt: &mut Runtime<DesktopState>, key: &str, clock: &mut f64) -> bool {
        for _ in 0..80 {
            rt.key(rune::KeyEvent {
                key: rune::Key::Tab,
                mods: rune::Mods::NONE,
            });
            *clock += 0.25;
            rt.frame(*clock);
            if rt.presented_focus_key() == Some(key) {
                return true;
            }
        }
        false
    }

    fn t121_audit_issues_for(
        rt: &Runtime<DesktopState>,
        label: &str,
        keys: &[&str],
        check_small_target: bool,
    ) -> Vec<String> {
        rt.a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| keys.contains(&k)))
            .filter(|i| {
                matches!(
                    i.rule,
                    rune::A11yAuditRule::UnnamedControl
                        | rune::A11yAuditRule::FocusRoleMismatch
                        | rune::A11yAuditRule::LabelInNameMismatch
                ) || (check_small_target && i.rule == rune::A11yAuditRule::SmallTarget)
            })
            .map(|i| format!("{label}: a11y_audit {i:?}"))
            .collect()
    }

    #[inline(never)]
    fn t121_check_empty_idle_composer() -> Vec<String> {
        let mut failures = Vec::new();
        let st = chat_state(false);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_composer(st, 640.0);
        let mut clock = 2.0;

        failures.extend(t121_audit_issues_for(
            &rt,
            "empty-idle-640",
            &[
                "composer-attach-btn",
                "composer-plan-toggle",
                "composer-send-btn",
            ],
            true,
        ));

        let find = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };

        // 1. Send (empty): disabled button, not a non-focusable hit.
        if let Some(send) = find(&rt, "composer-send-btn") {
            if send.role != "button" {
                failures.push(format!("empty Send role {:?} != button", send.role));
            }
            if !send.disabled {
                failures.push("empty Send must have disabled=true".into());
            }
            if send.focusable {
                failures.push("empty Send must have focusable=false when disabled".into());
            }
            let name = send.accessible_name.or(send.label).unwrap_or_default();
            if name != "Send" {
                failures.push(format!("empty Send name {name:?} != \"Send\""));
            }
        } else {
            failures.push("empty-idle-640: composer-send-btn missing".into());
        }

        // 2. Plan (off): keyboard toggle button whose name starts with "Plan".
        if let Some(plan) = find(&rt, "composer-plan-toggle") {
            if plan.role != "button" {
                failures.push(format!("Plan(off) role {:?} != button", plan.role));
            }
            if !plan.focusable {
                failures.push("Plan(off) must be focusable (keyboard button)".into());
            }
            let name = plan.accessible_name.or(plan.label).unwrap_or_default();
            if name != "Plan, plan mode off" {
                failures.push(format!(
                    "Plan(off) name {name:?} != \"Plan, plan mode off\""
                ));
            }
        } else {
            failures.push("empty-idle-640: composer-plan-toggle missing".into());
        }

        // 3. Attach: keyboard button named "Attach files".
        if let Some(attach) = find(&rt, "composer-attach-btn") {
            if attach.role != "button" {
                failures.push(format!("Attach role {:?} != button", attach.role));
            }
            if !attach.focusable {
                failures.push("Attach must be focusable (keyboard button)".into());
            }
            let name = attach.accessible_name.or(attach.label).unwrap_or_default();
            if name != "Attach files" {
                failures.push(format!("Attach name {name:?} != \"Attach files\""));
            }
        } else {
            failures.push("empty-idle-640: composer-attach-btn missing".into());
        }

        // Tab reaches Plan, paints focus ring, Space toggles plan mode on.
        if !t121_tab_to(&mut rt, "composer-plan-toggle", &mut clock) {
            failures.push(format!(
                "Tab must reach composer-plan-toggle; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused composer-plan-toggle must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let plan_on = rt
                .state
                .app
                .rooms
                .get(&101)
                .and_then(|r| r.plan.as_ref())
                .is_some_and(|p| p.on);
            if !plan_on {
                failures.push("Space on composer-plan-toggle must toggle plan mode on".into());
            }
        }

        // Tab reaches Attach, paints focus ring, Enter opens file dialog.
        if !t121_tab_to(&mut rt, "composer-attach-btn", &mut clock) {
            failures.push(format!(
                "Tab must reach composer-attach-btn; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused composer-attach-btn must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if rt.file_dialog().is_none() {
                failures.push("Enter on composer-attach-btn must request file dialog".into());
            }
        }

        assert_no_horizontal_overflow(&rt, "composer-toolbar", "t121 empty idle 640");
        failures
    }

    #[inline(never)]
    fn t121_check_plan_on_and_ready_send() -> Vec<String> {
        let mut failures = Vec::new();
        let mut st = chat_state(false);
        st.app.rooms.get_mut(&101).expect("demo room 101").plan =
            Some(pp_protocol::types::PlanState {
                on: true,
                by: None,
                at: None,
            });
        st.composer_edit.replace_text("Ready to send");
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_composer(st, 640.0);
        let mut clock = 2.0;

        failures.extend(t121_audit_issues_for(
            &rt,
            "plan-on-ready-send-640",
            &[
                "composer-attach-btn",
                "composer-plan-toggle",
                "composer-send-btn",
            ],
            true,
        ));

        let find = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };

        if let Some(plan) = find(&rt, "composer-plan-toggle") {
            let name = plan.accessible_name.or(plan.label).unwrap_or_default();
            if name != "Plan, plan mode on" {
                failures.push(format!(
                    "Plan(on) name {name:?} != \"Plan, plan mode on\""
                ));
            }
        } else {
            failures.push("plan-on-ready-send-640: composer-plan-toggle missing".into());
        }

        if let Some(send) = find(&rt, "composer-send-btn") {
            if send.role != "button" {
                failures.push(format!("ready Send role {:?} != button", send.role));
            }
            if send.disabled {
                failures.push("ready Send must have disabled=false".into());
            }
            if !send.focusable {
                failures.push("ready Send must be focusable (keyboard button)".into());
            }
        } else {
            failures.push("plan-on-ready-send-640: composer-send-btn missing".into());
        }

        if !t121_tab_to(&mut rt, "composer-send-btn", &mut clock) {
            failures.push(format!(
                "Tab must reach ready composer-send-btn; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused ready composer-send-btn must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if !rt.state.composer_edit.text.is_empty() {
                failures.push(format!(
                    "Enter on focused ready composer-send-btn must submit composer, draft still {:?}",
                    rt.state.composer_edit.text
                ));
            }
        }

        assert_no_horizontal_overflow(&rt, "composer-toolbar", "t121 plan on ready send 640");
        failures
    }

    #[inline(never)]
    fn t121_check_queued_mode_switch() -> Vec<String> {
        let mut failures = Vec::new();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.inbox = vec![
            pp_protocol::types::InboxItem {
                id: 701,
                mode: "followUp".into(),
                by: Some("u-jordan".into()),
                name: Some("Jordan".into()),
                text: Some("Queued follow-up message".into()),
                label: None,
                summary: None,
            },
            pp_protocol::types::InboxItem {
                id: 702,
                mode: "steer".into(),
                by: Some("u-jordan".into()),
                name: Some("Jordan".into()),
                text: Some("Queued steer message".into()),
                label: None,
                summary: None,
            },
        ];
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_composer(st, 640.0);
        let mut clock = 2.0;

        failures.extend(t121_audit_issues_for(
            &rt,
            "queued-mode-640",
            &[
                "inbox-cycle-701",
                "inbox-cycle-702",
                "composer-attach-btn",
                "composer-plan-toggle",
                "composer-send-btn",
            ],
            true,
        ));

        for (key, visible) in [("inbox-cycle-701", "Steer"), ("inbox-cycle-702", "Queue")] {
            let el = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key));
            let Some(el) = el else {
                failures.push(format!("queued-mode-640: {key} missing"));
                continue;
            };
            if el.role != "button" {
                failures.push(format!("{key} role {:?} != button", el.role));
            }
            if !el.focusable {
                failures.push(format!("{key} must be focusable (keyboard button)"));
            }
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            if !name.starts_with(visible) {
                failures.push(format!(
                    "{key} name {name:?} must start with visible text {visible:?}"
                ));
            }
        }

        while rx.try_recv().is_ok() {}
        if !t121_tab_to(&mut rt, "inbox-cycle-701", &mut clock) {
            failures.push(format!(
                "Tab must reach inbox-cycle-701; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused inbox-cycle-701 must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let mut moved = false;
            while let Ok(cmd) = rx.try_recv() {
                if matches!(
                    cmd,
                    crate::worker::BackendCommand::App(pp_state::AppAction::MoveQueued {
                        id: 101,
                        submission_id: 701,
                        mode: pp_state::SendMode::Steer,
                    })
                ) {
                    moved = true;
                }
            }
            if !moved {
                failures.push(
                    "Enter on focused inbox-cycle-701 must dispatch MoveQueued(Steer)".into(),
                );
            }
        }

        assert_no_horizontal_overflow(&rt, "composer-inbox-strip", "t121 queued strip 640");
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "t121 busy toolbar 640");
        failures
    }

    #[inline(never)]
    fn t121_check_narrow_toolbar() -> Vec<String> {
        let rt = run_composer(chat_state(true), 360.0);
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "t121 narrow busy 360");
        t121_audit_issues_for(
            &rt,
            "narrow-busy-360",
            &[
                "composer-attach-btn",
                "composer-plan-toggle",
                "composer-send-btn",
            ],
            true,
        )
    }

    #[test]
    fn t121_x266_composer_controls_pass_audit() {
        let mut failures = Vec::new();
        failures.extend(t121_check_empty_idle_composer());
        failures.extend(t121_check_plan_on_and_ready_send());
        failures.extend(t121_check_queued_mode_switch());
        failures.extend(t121_check_narrow_toolbar());
        assert!(
            failures.is_empty(),
            "X-266 composer control audit failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    #[inline(never)]
    fn t127_busy_compact_state(
        context_tokens: u64,
    ) -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        st.now_secs = 10.0;
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.live.busy = true;
        room.stats.context_tokens = Some(context_tokens);
        room.agent.context_window = Some(200_000);
        (st, rx)
    }

    #[inline(never)]
    fn t127_check_history_compact_stop_wide() -> Vec<String> {
        let mut failures = Vec::new();
        let (st, mut rx) = t127_busy_compact_state(150_000); // 75%
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run_composer(st, 720.0);
        let mut clock = 2.0;

        let all_audit = rt.a11y_audit();
        let target_keys = [
            "composer-history-btn",
            "composer-compact-pill",
            "composer-stop-btn",
        ];
        let wrap_rect = rect_of(&rt, "composer-wrap");
        println!(
            "T-127 wide-720 composer-wrap={wrap_rect:?} total_a11y_audit={}",
            all_audit.len()
        );
        if (wrap_rect[3] - 149.5).abs() > 4.0 {
            failures.push(format!(
                "wide-720 composer height {:.1} changed by more than 4 pt from baseline 149.5",
                wrap_rect[3]
            ));
        }
        for issue in &all_audit {
            println!("  audit: {issue:?}");
        }

        failures.extend(t121_audit_issues_for(
            &rt,
            "t127-wide-720",
            &target_keys,
            true,
        ));

        let find = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };

        for (key, expected_prefix) in [
            ("composer-history-btn", "Search prompt history"),
            ("composer-compact-pill", "Compact · 75%"),
            ("composer-stop-btn", "Stop generation"),
        ] {
            let Some(el) = find(&rt, key) else {
                failures.push(format!("t127-wide-720: {key} missing"));
                continue;
            };
            println!(
                "  el {key}: role={:?} focusable={} rect={:?} acc={:?} label={:?}",
                el.role, el.focusable, el.rect, el.accessible_name, el.label
            );
            if el.role != "button" {
                failures.push(format!("{key} role {:?} != \"button\"", el.role));
            }
            if !el.focusable {
                failures.push(format!("{key} must be focusable (Tab stop)"));
            }
            if el.rect[2] < 24.0 || el.rect[3] < 24.0 {
                failures.push(format!(
                    "{key} rect {:.1}x{:.1} is smaller than 24x24 pt",
                    el.rect[2], el.rect[3]
                ));
            }
            let name = el.accessible_name.or(el.label).unwrap_or_default();
            if !name.starts_with(expected_prefix) {
                failures.push(format!(
                    "{key} name {name:?} must start with {expected_prefix:?}"
                ));
            }
        }

        // 1. Tab reaches composer-history-btn, paints focus ring, Enter opens HistorySearch.
        if !t121_tab_to(&mut rt, "composer-history-btn", &mut clock) {
            failures.push(format!(
                "Tab must reach composer-history-btn; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused composer-history-btn must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            if !matches!(
                rt.state.overlay,
                Some(crate::app_state::Overlay::HistorySearch)
            ) {
                failures.push(format!(
                    "Enter on composer-history-btn must open HistorySearch overlay, got {:?}",
                    rt.state.overlay
                ));
            }
            rt.state.overlay = None;
            clock += 0.25;
            rt.frame(clock);
        }

        // 2. Tab reaches composer-compact-pill, paints focus ring, Space dispatches Compact.
        while rx.try_recv().is_ok() {}
        if !t121_tab_to(&mut rt, "composer-compact-pill", &mut clock) {
            failures.push(format!(
                "Tab must reach composer-compact-pill; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused composer-compact-pill must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Text(" ".into()),
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let mut compacted = false;
            while let Ok(cmd) = rx.try_recv() {
                if matches!(
                    cmd,
                    crate::worker::BackendCommand::App(pp_state::AppAction::Compact(101))
                ) {
                    compacted = true;
                }
            }
            if !compacted {
                failures.push("Space on composer-compact-pill must dispatch Compact(101)".into());
            }
        }

        // 3. Tab reaches composer-stop-btn, paints focus ring, Enter dispatches Abort.
        while rx.try_recv().is_ok() {}
        if !t121_tab_to(&mut rt, "composer-stop-btn", &mut clock) {
            failures.push(format!(
                "Tab must reach composer-stop-btn; focus = {:?}",
                rt.presented_focus_key()
            ));
        } else {
            clock += 0.25;
            if !t121_has_kit_focus_ring(&mut rt, clock, ring_color) {
                failures.push("focused composer-stop-btn must paint kit focus ring".into());
            }
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::NONE,
            });
            clock += 0.25;
            rt.frame(clock);
            let mut aborted = false;
            while let Ok(cmd) = rx.try_recv() {
                if matches!(
                    cmd,
                    crate::worker::BackendCommand::App(pp_state::AppAction::Abort(101))
                ) {
                    aborted = true;
                }
            }
            if !aborted {
                failures.push("Enter on composer-stop-btn must dispatch Abort(101)".into());
            }
        }

        assert_no_horizontal_overflow(&rt, "composer-toolbar", "t127 wide 720");
        failures
    }

    #[inline(never)]
    fn t127_check_compact_short_and_escape_abort() -> Vec<String> {
        let mut failures = Vec::new();
        // Short compact pill form ("85%") at narrower width.
        let (st, _rx) = t127_busy_compact_state(170_000); // 85%
        let rt = run_composer(st, 520.0);
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "t127 short compact 520");
        failures.extend(t121_audit_issues_for(
            &rt,
            "t127-short-520",
            &[
                "composer-history-btn",
                "composer-compact-pill",
                "composer-stop-btn",
            ],
            true,
        ));
        if let Some(pill) = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("composer-compact-pill"))
        {
            if !pill.focusable {
                failures.push("short composer-compact-pill must be focusable".into());
            }
            let name = pill.accessible_name.or(pill.label).unwrap_or_default();
            if !name.contains("85%") {
                failures.push(format!(
                    "short composer-compact-pill name {name:?} must include \"85%\""
                ));
            }
        }

        // Escape twice still aborts active generation when wired through render_root,
        // even while composer-stop-btn has keyboard focus.
        let (st_root, mut rx_root) = t127_busy_compact_state(150_000);
        let mut rt_root = Runtime::new(
            st_root,
            crate::ui::render_root,
            (1200.0, 800.0),
            Env::new(true, 1.0),
        );
        rt_root.on_key = Some(crate::keys::on_key);
        for step in 0..4 {
            rt_root.frame(step as f64 * 0.5);
        }
        let mut root_clock = 2.0;
        let _ = t121_tab_to(&mut rt_root, "composer-stop-btn", &mut root_clock);
        while rx_root.try_recv().is_ok() {}
        rt_root.state.now_secs = 20.0;
        rt_root.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::NONE,
        });
        root_clock += 0.25;
        rt_root.frame(root_clock);
        rt_root.state.now_secs = 20.5;
        rt_root.key(rune::KeyEvent {
            key: rune::Key::Escape,
            mods: rune::Mods::NONE,
        });
        root_clock += 0.25;
        rt_root.frame(root_clock);
        let mut esc_aborted = false;
        while let Ok(cmd) = rx_root.try_recv() {
            if matches!(
                cmd,
                crate::worker::BackendCommand::App(pp_state::AppAction::Abort(101))
            ) {
                esc_aborted = true;
            }
        }
        if !esc_aborted {
            failures.push("Double Escape must still dispatch Abort(101)".into());
        }
        failures
    }

    #[test]
    fn t127_x282_history_compact_stop_are_tab_stops() {
        let mut failures = Vec::new();
        failures.extend(t127_check_history_compact_stop_wide());
        failures.extend(t127_check_compact_short_and_escape_abort());
        assert!(
            failures.is_empty(),
            "X-282 toolbar keyboard button failures ({}):\n- {}",
            failures.len(),
            failures.join("\n- ")
        );
    }

    #[test]
    fn p148_composer_mic_button_visibility_aria_title_and_toggle() {
        use crate::app_state::{MIC_ARIA_LABEL, MIC_TITLE_LISTENING, MIC_TITLE_READY};
        use crate::worker::BackendCommand;
        use pp_protocol::types::{HushStatus, LocalModelStatus};

        fn hush(state: &str, detail: &str) -> HushStatus {
            HushStatus {
                model: LocalModelStatus {
                    state: state.into(),
                    detail: detail.into(),
                    model: "moonshine-base-int8".into(),
                    size_mb: 74,
                    version: Some("0.3.1".into()),
                    latest_version: "0.3.1".into(),
                    update_available: false,
                    update_error: None,
                },
                tier: "lite".into(),
                tiers: Vec::new(),
            }
        }

        let find_opt = |rt: &Runtime<DesktopState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        };

        // 1. Not set up: no mic button.
        let st_missing = chat_state(false);
        let rt_missing = run_composer(st_missing, 640.0);
        assert!(
            find_opt(&rt_missing, "composer-mic-btn").is_none(),
            "P-148: mic button must stay hidden when Hush is not set up"
        );

        // 2. Installing: mic button shown disabled with setup detail title.
        let mut st_inst = chat_state(false);
        st_inst.on_hush_status_loaded(hush("installing", "Downloading the model: 12 of 74 MB…"));
        let rt_inst = run_composer(st_inst, 640.0);
        let mic_inst = find_opt(&rt_inst, "composer-mic-btn").expect("mic button while installing");
        assert!(mic_inst.disabled, "mic button must be disabled while Hush installs");
        assert_eq!(
            mic_inst.accessible_name.as_deref().or(mic_inst.label.as_deref()),
            Some(MIC_ARIA_LABEL)
        );
        assert_eq!(
            mic_inst.help.as_deref(),
            Some("Downloading the model: 12 of 74 MB…")
        );

        // 3. Ready: aria-label "Dictate", title "Dictate with Hush (Alt+V)", >= 24x24 hit target,
        //    clicking toggles to listening state ("Listening: tap to stop (Alt+V)") and shows hint.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st_ready = chat_state(true);
        st_ready.cmd_tx = Some(tx);
        st_ready.app.demo_mode = false;
        st_ready.on_hush_status_loaded(hush("ready", "Set up (v0.3.1)."));
        while rx.try_recv().is_ok() {}

        let mut rt = run_composer(st_ready, 640.0);
        assert_no_horizontal_overflow(&rt, "composer-toolbar", "P-148 ready busy 640");
        let mic = find_opt(&rt, "composer-mic-btn").expect("mic button when Hush ready");
        assert!(!mic.disabled);
        assert!(mic.focusable, "mic button must be keyboard reachable");
        assert!(
            mic.rect[2] >= 24.0 && mic.rect[3] >= 24.0,
            "mic hit target must be >= 24x24 pt, got {:?}",
            mic.rect
        );
        assert_eq!(
            mic.accessible_name.as_deref().or(mic.label.as_deref()),
            Some(MIC_ARIA_LABEL)
        );
        assert_eq!(mic.help.as_deref(), Some(MIC_TITLE_READY));

        // Click starts dictation -> title switches, listening hint appears, StartDictation sent.
        rt.try_click("composer-mic-btn")
            .expect("composer-mic-btn clickable");
        rt.frame(2.5);
        rt.frame(3.0);
        assert!(rt.state.is_dictating_session(101));
        let mic_on = find_opt(&rt, "composer-mic-btn").expect("mic button while listening");
        assert_eq!(mic_on.help.as_deref(), Some(MIC_TITLE_LISTENING));
        assert!(
            find_opt(&rt, "composer-dictation-hint").is_some(),
            "listening hint must show while dictating"
        );
        let a11y = rt.a11y_json();
        assert!(
            a11y.contains("\"Dictate\""),
            "a11y tree must include Dictate button: {a11y}"
        );
        let mut started = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::StartDictation { .. }) {
                started = true;
            }
        }
        assert!(started, "clicking mic must dispatch StartDictation");

        // Second click stops dictation -> StopDictation sent and title reverts.
        rt.try_click("composer-mic-btn")
            .expect("composer-mic-btn clickable to stop");
        rt.frame(3.5);
        rt.frame(4.0);
        assert!(!rt.state.is_dictating_session(101));
        let mic_off = find_opt(&rt, "composer-mic-btn").expect("mic button after stop");
        assert_eq!(mic_off.help.as_deref(), Some(MIC_TITLE_READY));
        let mut stopped = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::StopDictation { .. }) {
                stopped = true;
            }
        }
        assert!(stopped, "second click on mic must dispatch StopDictation");

        // Narrow width (360 pt) with mic visible must not overflow.
        let mut st_narrow = chat_state(true);
        st_narrow.on_hush_status_loaded(hush("ready", "Set up (v0.3.1)."));
        let rt_narrow = run_composer(st_narrow, 360.0);
        assert_no_horizontal_overflow(&rt_narrow, "composer-toolbar", "P-148 ready busy 360");
    }
}
