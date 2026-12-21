use std::collections::HashSet;

use pp_protocol::types::{
    Attachment, ClientBlock, ClientEntry, ConversationId, InboxItem, ModelRef, ModelSummary,
};
use pp_state::{AppAction, InspectorTab, RoomState, SendMode};
use rune::{
    Color, Cursor, El, FileDialogOptions, Icon, ScrollSpec, Tx, col, el, row, text,
};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::{DesktopState, DictationTarget};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::markdown::reply_md;
use crate::ui::overlays::THINKING_LEVELS;
use crate::ui::sheets_settings::widgets::{
    badge_pill, choice_pill, compact_btn, danger_compact_icon_btn, format_tokens, kit_focus_ring,
    primary_icon_btn, secondary_btn, secondary_icon_btn, sheet_button, sheet_toggle,
};
use crate::worker::BackendCommand;

// ---------------------------------------------------------------------------
// 10. Docked PiP Meta-Assistant Inspector Panel
// ---------------------------------------------------------------------------

const SCOPE_PIP: &str = "__pip__:panel";
const KEY_CONFIRM_FRESH: &str = "confirm_fresh";
const KEY_MODEL_OPEN: &str = "model_open";
const KEY_MODEL_SHOW_ALL: &str = "model_show_all";

fn pip_flag(s: &DesktopState, key: &str) -> bool {
    s.surface_pending
        .get(SCOPE_PIP)
        .and_then(|m| m.get(key))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn set_pip_flag(st: &mut DesktopState, key: &str, value: bool) {
    st.surface_pending
        .entry(SCOPE_PIP.to_string())
        .or_default()
        .insert(key.to_string(), serde_json::Value::from(value));
}

fn clear_pip_ui(st: &mut DesktopState) {
    st.surface_pending.remove(SCOPE_PIP);
}

/// Strips the `[from: Name] ` prefix the server adds in multi-user rooms (`web/pip.js:657, 1308`).
fn strip_from_prefix(raw: &str) -> &str {
    let Some(rest) = raw.strip_prefix("[from: ") else {
        return raw;
    };
    let Some(close) = rest.find("] ") else {
        return raw;
    };
    let name = &rest[..close];
    if name.is_empty() || name.len() > 60 || name.contains('\n') {
        return raw;
    }
    &rest[close + 2..]
}

fn pending_when(item: &InboxItem, busy: bool) -> &'static str {
    if !busy {
        "Waiting for PiP"
    } else if item.mode == "steer" {
        "PiP reads this at its next pause"
    } else {
        "PiP reads this when it finishes"
    }
}

fn open_pip_full_view(st: &mut DesktopState, pip_id: ConversationId) {
    clear_pip_ui(st);
    if !st.is_pip_board_open() {
        st.pip_float.board_return_session = st.app.active_session;
        st.pip_float.board_return_active = true;
    }
    let was_floating = st.pip_float.open;
    st.pip_float.open = false;
    st.pip_float.drag_origin = None;
    st.pip_float.focus_wanted = false;
    if st.app.inspector == InspectorTab::Pip {
        st.open_inspector(InspectorTab::Pip);
    } else if was_floating {
        st.stop_pip_dictation_if_closed();
        st.dispatch(AppAction::TogglePip(false));
    }
    st.open_pip_conversation_in_main(pip_id);
}

fn resolve_pip_thinking_levels(s: &DesktopState, pip_room: Option<&RoomState>) -> Option<Vec<String>> {
    let agent = pip_room.map(|r| &r.agent)?;
    let current_summary = agent.model.as_ref().and_then(|cm| {
        s.app
            .models
            .iter()
            .find(|m| m.provider == cm.provider && m.id == cm.model_id)
    });

    if let Some(m) = current_summary {
        if !m.reasoning {
            return None;
        }
        if !m.levels.is_empty() {
            return Some(m.levels.clone());
        }
        if let Some(lvls) = agent.levels.as_ref()
            && !lvls.is_empty()
        {
            return Some(lvls.clone());
        }
        return Some(THINKING_LEVELS.iter().map(|s| (*s).to_string()).collect());
    }

    if agent.reasoning == Some(true) {
        if let Some(lvls) = agent.levels.as_ref()
            && !lvls.is_empty()
        {
            return Some(lvls.clone());
        }
        return Some(THINKING_LEVELS.iter().map(|s| (*s).to_string()).collect());
    }

    None
}

#[allow(clippy::too_many_arguments)]
fn pip_header_icon_btn(
    key: &str,
    icon: &'static Icon,
    icon_size: f32,
    label: &str,
    help: &str,
    disabled: bool,
    danger: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .size(26.0, 26.0)
        .center()
        .radius(t.r_control)
        .help(help)
        .fill(if danger { t.err_soft } else { t.card })
        .border(
            1.0,
            if danger {
                t.err.alpha(0.45)
            } else {
                t.hair_strong
            },
        )
        .child(icons::svg(icon, icon_size, if danger { t.err } else { t.muted }).a11y_hidden());
    if !disabled {
        body = body.hover_fill(if danger {
            t.err.alpha(0.22)
        } else {
            k.c.hover
        });
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn pip_context_badge(s: &DesktopState, pip_room: &RoomState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let window = pip_room.agent.context_window.filter(|&w| w > 0)?;
    let used = pip_room.stats.context_tokens?;
    let at = s.app.server_meta.pip_compact_at;
    let limit = if at > 0 { at.min(window) } else { window };
    if limit == 0 {
        return None;
    }
    let pct = (((used as f64) / (limit as f64)) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    let approx = if pip_room.stats.context_estimated == Some(true) {
        "~"
    } else {
        ""
    };
    let (fg, bg) = if pct >= 85 {
        (t.err, t.err_soft)
    } else if pct >= 65 {
        (t.warn, t.warn_soft)
    } else {
        (t.muted, t.well)
    };
    let tip = format!(
        "{approx}{} of {} tokens in PiP's context.",
        format_tokens(used),
        format_tokens(limit)
    );
    Some(
        el().key("pip-context-badge")
            .px(6.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(bg)
            .help(tip)
            .child(
                text(format!("{approx}{pct}%"))
                    .font(k.ty.small.mono())
                    .color(fg),
            ),
    )
}

fn render_pip_model_bar(
    s: &DesktopState,
    pip_id: ConversationId,
    pip_room: Option<&RoomState>,
    disabled: bool,
    open: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let agent = pip_room.map(|r| &r.agent);
    let model_label = agent
        .and_then(|a| a.model_name.as_deref())
        .filter(|n| !n.trim().is_empty())
        .or_else(|| {
            agent
                .and_then(|a| a.model.as_ref())
                .map(|m| m.model_id.as_str())
        })
        .unwrap_or("Choose model");
    let raw_thinking = agent
        .map(|a| a.thinking_level.as_str())
        .unwrap_or("")
        .trim();
    let thinking = (!raw_thinking.is_empty() && raw_thinking != "off").then_some(raw_thinking);
    let unavailable = agent.is_some_and(|a| a.model.is_some() && !a.available);

    let a11y_label = match (thinking, unavailable) {
        (Some(lvl), false) => format!("{model_label} {lvl}, PiP model"),
        (None, true) => format!("{model_label} unavailable, PiP model"),
        (Some(lvl), true) => format!("{model_label} unavailable, PiP model, thinking {lvl}"),
        (None, false) => format!("{model_label}, PiP model"),
    };

    let mut chip_body = row()
        .key("pip-model-btn")
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(if open { t.brand_soft } else { t.well })
        .border(
            1.0,
            if unavailable {
                t.warn.alpha(0.5)
            } else if open {
                t.brand.alpha(0.45)
            } else {
                t.hair
            },
        )
        .help(if disabled {
            "Wait for PiP to finish before changing model or thinking."
        } else {
            "Change PiP's model and thinking level"
        })
        .child(
            icons::svg(&icons::CPU, 12.0, if open { t.brand } else { t.muted }).a11y_hidden(),
        )
        .child(
            text(model_label)
                .font(k.ty.small_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
    if !disabled {
        chip_body = chip_body.hover_fill(if open { t.brand_soft } else { k.c.hover });
    }
    if unavailable {
        chip_body = chip_body.child(badge_pill("unavailable", t.warn, t.warn_soft, k, t));
    } else if let Some(lvl) = thinking {
        chip_body = chip_body.child(badge_pill(lvl, t.brand, t.brand_soft, k, t));
    }
    chip_body = chip_body.child(icons::svg(&icons::CHEVRON_DOWN, 12.0, t.muted).a11y_hidden());

    let model_btn = sheet_button(chip_body, a11y_label, disabled, k, move |st| {
        let was_open = pip_flag(st, KEY_MODEL_OPEN);
        set_pip_flag(st, KEY_MODEL_OPEN, !was_open);
        if !was_open {
            model_filter::clear_search(st);
            set_pip_flag(st, KEY_CONFIRM_FRESH, false);
        }
    });

    let mut bar = row()
        .key(format!("pip-model-bar-{pip_id}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(model_btn);

    if let Some(room) = pip_room
        && let Some(ctx_badge) = pip_context_badge(s, room, k, t)
    {
        bar = bar.child(ctx_badge);
    }

    bar
}

mod model_filter;

fn render_pip_model_picker(
    s: &DesktopState,
    pip_id: ConversationId,
    pip_room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let current_model = pip_room.and_then(|r| r.agent.model.as_ref());
    let current_thinking = pip_room
        .map(|r| r.agent.thinking_level.as_str())
        .filter(|lvl| !lvl.trim().is_empty())
        .unwrap_or("off");

    let mut card = col()
        .key("pip-model-picker")
        .w_full()
        .min_w(0.0)
        .shrink()
        .min_h(0.0)
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .fill(t.card_raised)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    // 1. Thinking level row (when the active PiP model supports reasoning)
    if let Some(levels) = resolve_pip_thinking_levels(s, pip_room) {
        let mut pills = row().w_full().min_w(0.0).gap(4.0).flex_wrap().items_center();
        for lvl in levels {
            let active = current_thinking == lvl;
            let lvl_dispatch = lvl.clone();
            pills = pills.child(choice_pill(
                format!("pip-thinking-{lvl}"),
                &lvl,
                active,
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::ConfigurePip {
                        id: pip_id,
                        model: None,
                        thinking_level: Some(lvl_dispatch.clone()),
                    });
                },
            ));
        }
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(text("Thinking").font(k.ty.small_medium).color(t.muted))
                .child(pills),
        );
    }

    // 2. Models list (deduped, respecting scoped models with toggle)
    let mut seen: HashSet<(&str, &str)> = HashSet::with_capacity(s.app.models.len());
    let mut unique: Vec<&ModelSummary> = Vec::with_capacity(s.app.models.len());
    for m in &s.app.models {
        if seen.insert((m.provider.as_str(), m.id.as_str())) {
            unique.push(m);
        }
    }
    let has_scoped = unique.iter().any(|m| m.scoped == Some(true));
    let show_all = !has_scoped || pip_flag(s, KEY_MODEL_SHOW_ALL);
    let query = model_filter::query(s);
    let visible = model_filter::filter_models(unique, show_all, query, &s.app.favorite_models);

    let mut header = row().w_full().min_w(0.0).gap(6.0).items_center().child(
        el().grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(model_filter::search(s, k)),
    );
    if has_scoped {
        let scope_label = if show_all { "All" } else { "Scoped" };
        let scope_body = row()
            .key("pip-model-scope-toggle")
            .min_h(pp_design::MIN_HIT_TARGET)
            .px(7.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(if show_all { t.brand_soft } else { t.well })
            .border(
                1.0,
                if show_all {
                    t.brand.alpha(0.45)
                } else {
                    t.hair
                },
            )
            .hover_fill(k.c.hover)
            .child(
                text(scope_label)
                    .font(k.ty.small_medium)
                    .color(if show_all { t.brand } else { t.muted }),
            );
        header = header.child(sheet_toggle(
            scope_body,
            if show_all {
                "All models · Show scoped models only"
            } else {
                "Scoped models · Show all models"
            },
            None,
            show_all,
            k,
            |st| {
                let cur = pip_flag(st, KEY_MODEL_SHOW_ALL);
                set_pip_flag(st, KEY_MODEL_SHOW_ALL, !cur);
            },
        ));
    }
    header = header.child(pip_header_icon_btn(
        "pip-model-refresh",
        &icons::RELOAD,
        12.0,
        "Refresh models",
        "Refresh models",
        false,
        false,
        k,
        t,
        |st| {
            st.dispatch(AppAction::RefreshModels);
        },
    ));

    let mut list_col = col().w_full().min_w(0.0).gap(3.0);
    if visible.is_empty() {
        let message = if s.app.models.is_empty() {
            "No models available. Refresh models or configure a provider."
        } else if !show_all {
            "No scoped models match. Switch to All or change your search."
        } else {
            "No matching models. Try another name or provider."
        };
        list_col = list_col.child(text(message).font(k.ty.small).color(t.muted).flow());
    } else {
        for (m, favorite) in visible {
            let is_current = current_model
                .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id);
            let display_name = if m.name.trim().is_empty() {
                m.id.as_str()
            } else {
                m.name.as_str()
            };
            let subtitle = if m.context_window > 0 {
                format!("{} · {}", m.provider, format_tokens(m.context_window))
            } else {
                m.provider.clone()
            };
            let provider_owned = m.provider.clone();
            let model_id_owned = m.id.clone();
            let mut row_body = row()
                .key(format!("pip-model-row-{}-{}", m.provider, m.id))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .px(8.0)
                .py(5.0)
                .gap(6.0)
                .items_center()
                .radius(t.r_row)
                .fill(if is_current { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if is_current {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if is_current { t.brand_soft } else { k.c.hover })
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(display_name)
                                .font(k.ty.small_medium)
                                .color(if is_current { t.brand } else { t.text })
                                .truncate(),
                        )
                        .child(
                            text(subtitle)
                                .font(k.ty.small)
                                .color(t.muted)
                                .truncate(),
                        ),
                );
            if is_current {
                row_body =
                    row_body.child(icons::svg(&icons::CHECK, 12.5, t.brand).a11y_hidden());
            }
            let a11y = format!("{display_name} ({})", m.provider);
            let star = model_filter::star(m, &a11y, favorite, k);
            let select = sheet_button(row_body, a11y, false, k, move |st| {
                if st.pip_conversation_id() != Some(pip_id)
                    || !st
                        .app
                        .models
                        .iter()
                        .any(|m| m.provider == provider_owned && m.id == model_id_owned)
                {
                    return;
                }
                set_pip_flag(st, KEY_MODEL_OPEN, false);
                st.dispatch(AppAction::ConfigurePip {
                    id: pip_id,
                    model: Some(ModelRef {
                        provider: provider_owned.clone(),
                        model_id: model_id_owned.clone(),
                    }),
                    thinking_level: None,
                });
            });
            list_col = list_col.child(
                row()
                    .key(format!("pip-model-item-{}-{}", m.provider, m.id))
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .gap(4.0)
                    .child(select)
                    .child(star),
            );
        }
    }

    let list_scroll = col()
        .key("pip-model-list-scroll")
        .w_full()
        .min_w(0.0)
        .max_h(190.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_col)
        .pocket_scroll_bar(k);

    card.child(header).child(list_scroll)
}

fn render_pip_fresh_confirm(pip_id: ConversationId, k: &Kit, t: &PocketTokens) -> El {
    col()
        .key("pip-fresh-confirm")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        .fill(t.warn_soft)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.warn.alpha(0.35))
        .child(text("Start fresh?").font(k.ty.small_medium).color(t.text))
        .child(
            text("PiP forgets this conversation. You can still read it.")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
        )
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(secondary_btn(
                    "pip-fresh-cancel",
                    "Cancel",
                    k,
                    t,
                    |st| {
                        set_pip_flag(st, KEY_CONFIRM_FRESH, false);
                    },
                ))
                .child(danger_compact_icon_btn(
                    "pip-fresh-confirm-btn",
                    &icons::RELOAD,
                    12.0,
                    "Start fresh",
                    k,
                    t,
                    move |st| {
                        set_pip_flag(st, KEY_CONFIRM_FRESH, false);
                        st.dispatch(AppAction::Reset(pip_id));
                    },
                )),
        )
}

fn render_pip_waiting_strip(
    pip_id: ConversationId,
    waiting_items: &[&InboxItem],
    busy: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut strip = col()
        .key("pip-waiting-strip")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    for item in waiting_items {
        let submission_id = item.id;
        let preview = match item.label.as_deref().filter(|l| !l.trim().is_empty()) {
            Some(label) => match item.summary.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(summary) => format!("▸ {label}: {summary}"),
                None => format!("▸ {label}"),
            },
            None => {
                let cleaned = strip_from_prefix(item.text.as_deref().unwrap_or("")).trim();
                if cleaned.is_empty() {
                    "Queued message".to_string()
                } else {
                    cleaned.to_string()
                }
            }
        };

        let withdraw_btn = compact_btn(
            format!("pip-withdraw-{submission_id}"),
            "Withdraw",
            k,
            t,
            move |st| {
                st.dispatch(AppAction::Withdraw {
                    id: pip_id,
                    submission_id,
                });
            },
        );

        strip = strip.child(
            col()
                .key(format!("pip-pending-{submission_id}"))
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(6.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.card_raised)
                .border(1.0, t.hair)
                .child(text(preview).font(k.ty.small).color(t.text).flow())
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(
                            text(pending_when(item, busy))
                                .font(k.ty.small)
                                .color(t.muted)
                                .grow(1.0)
                                .min_w(0.0)
                                .flow(),
                        )
                        .child(withdraw_btn),
                ),
        );
    }

    strip
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipSurface {
    Docked,
    Floating { narrow: bool },
}

/// Resolved floating PiP geometry for the current viewport (`web/style.css` `.pip-panel` & `web/pip-window.js`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FloatingPipLayout {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub min_w: f32,
    pub max_w: f32,
    pub min_h: f32,
    pub max_h: f32,
    pub base_left: f32,
    pub base_top: f32,
    pub min_left: f32,
    pub max_left: f32,
    pub min_top: f32,
    pub max_top: f32,
    pub narrow: bool,
}

const PIP_NARROW_BREAKPOINT: f32 = 700.0;
const PIP_NARROW_MIN_H: f32 = 420.0;
const PIP_DEFAULT_W: f32 = 420.0;
const PIP_DEFAULT_H: f32 = 560.0;
const PIP_MIN_W: f32 = 340.0;
const PIP_MAX_W: f32 = 800.0;
const PIP_MIN_H: f32 = 320.0;
const PIP_MAX_H: f32 = 900.0;
const PIP_EDGE_MARGIN: f32 = 16.0;

/// Computes the clamped floating PiP rectangle inside `(window_w, window_h)` without modifying
/// saved preferences (`web/pip-window.js`: a smaller viewport never overwrites the preference).
pub(crate) fn compute_floating_pip_rect(
    window_w: f32,
    window_h: f32,
    top_inset: f32,
    saved_size: Option<(f32, f32)>,
    saved_offset: Option<(f32, f32)>,
) -> FloatingPipLayout {
    let top_inset = top_inset.max(0.0);
    if window_w < PIP_NARROW_BREAKPOINT || window_h < PIP_NARROW_MIN_H {
        let width = (window_w - 16.0).max(240.0).min(window_w.max(240.0));
        let avail_h = (window_h - top_inset - 24.0).max(200.0);
        let height = avail_h.min(620.0);
        let left = ((window_w - width) * 0.5).max(8.0);
        let top = (window_h - height - 8.0).max(top_inset + 8.0);
        return FloatingPipLayout {
            left: left.round(),
            top: top.round(),
            width: width.round(),
            height: height.round(),
            min_w: width.round(),
            max_w: width.round(),
            min_h: height.round(),
            max_h: height.round(),
            base_left: left.round(),
            base_top: top.round(),
            min_left: left.round(),
            max_left: left.round(),
            min_top: top.round(),
            max_top: top.round(),
            narrow: true,
        };
    }

    let avail_w = (window_w - 2.0 * PIP_EDGE_MARGIN).max(240.0);
    let avail_h = (window_h - top_inset - 2.0 * PIP_EDGE_MARGIN).max(240.0);
    let max_w = PIP_MAX_W.min(avail_w);
    let max_h = PIP_MAX_H.min(avail_h);
    let min_w = PIP_MIN_W.min(max_w);
    let min_h = PIP_MIN_H.min(max_h);

    let width = saved_size
        .map_or(PIP_DEFAULT_W, |(w, _)| w)
        .clamp(min_w, max_w)
        .round();
    let height = saved_size
        .map_or(PIP_DEFAULT_H.min(avail_h), |(_, h)| h)
        .clamp(min_h, max_h)
        .round();

    let min_left = PIP_EDGE_MARGIN;
    let max_left = (window_w - PIP_EDGE_MARGIN - width).max(min_left);
    let min_top = top_inset + PIP_EDGE_MARGIN;
    let max_top = (window_h - PIP_EDGE_MARGIN - height).max(min_top);

    let base_left = max_left;
    let base_top = max_top;
    let (dx, dy) = saved_offset.unwrap_or((0.0, 0.0));
    let left = (base_left + dx).clamp(min_left, max_left).round();
    let top = (base_top + dy).clamp(min_top, max_top).round();

    FloatingPipLayout {
        left,
        top,
        width,
        height,
        min_w,
        max_w,
        min_h,
        max_h,
        base_left,
        base_top,
        min_left,
        max_left,
        min_top,
        max_top,
        narrow: false,
    }
}

/// Renders the floating PiP corner window (or narrow-viewport bottom sheet with scrim) over the
/// workspace (`web/pip.js` `PipHost` / `PipPanel`, `web/pip-window.js`).
pub fn render_floating_pip_overlay(
    s: &DesktopState,
    k: &Kit,
    window_w: f32,
    window_h: f32,
    top_inset: f32,
) -> Vec<El> {
    let t = k.ext::<PocketTokens>();
    let layout = compute_floating_pip_rect(
        window_w,
        window_h,
        top_inset,
        s.pip_float.size,
        s.pip_float.offset,
    );
    let mut out = Vec::with_capacity(2);

    if layout.narrow {
        out.push(crate::ui::motion::backdrop(
            el().key("pip-float-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(t.desk.alpha(0.55))
                .a11y_hidden(),
        ));
    }

    let body = render_pip_panel(
        s,
        k,
        PipSurface::Floating {
            narrow: layout.narrow,
        },
        Some(layout),
    );

    let mut panel = col()
        .key("pip-floating-panel")
        .role("dialog")
        .label("PiP, your assistant")
        .absolute(layout.left, layout.top)
        .w(layout.width)
        .h(layout.height)
        .min_w(0.0)
        .min_h(0.0)
        .fill(t.panel)
        .radius(t.r_window)
        .border(1.0, t.hair_strong)
        .shadow(
            14.0,
            36.0,
            Color::BLACK.alpha(if t.is_light { 0.18 } else { 0.48 }),
        )
        .clip_rounded(t.r_window)
        .transition(crate::ui::transcript::motion::floating_pip_transition(s))
        .child(body);

    if layout.narrow {
        panel = panel.modal(true, |st: &mut DesktopState| st.close_pip());
    } else {
        // Resize handles on left edge, top edge, and top-left corner (`web/pip-window.js`).
        let left_handle = el()
            .key("pip-float-resize-left")
            .pin(Some(14.0), None, Some(0.0), Some(0.0))
            .w(6.0)
            .cursor(Cursor::ResizeEw)
            .a11y_hidden()
            .on_drag(move |st: &mut DesktopState, drag, tx| {
                tx.instant();
                apply_pip_resize_drag(st, drag.phase, drag.cancelled, -drag.dx, 0.0, layout);
            });
        let top_handle = el()
            .key("pip-float-resize-top")
            .pin(Some(0.0), Some(0.0), None, Some(14.0))
            .h(6.0)
            .cursor(Cursor::ResizeNs)
            .a11y_hidden()
            .on_drag(move |st: &mut DesktopState, drag, tx| {
                tx.instant();
                apply_pip_resize_drag(st, drag.phase, drag.cancelled, 0.0, -drag.dy, layout);
            });
        let corner_handle = el()
            .key("pip-float-resize-corner")
            .pin(Some(0.0), None, None, Some(0.0))
            .size(14.0, 14.0)
            .cursor(Cursor::ResizeNwse)
            .a11y_hidden()
            .on_drag(move |st: &mut DesktopState, drag, tx| {
                tx.instant();
                apply_pip_resize_drag(st, drag.phase, drag.cancelled, -drag.dx, -drag.dy, layout);
            });
        panel = panel
            .child(left_handle)
            .child(top_handle)
            .child(corner_handle);
    }

    out.push(panel);
    out
}

fn apply_pip_resize_drag(
    st: &mut DesktopState,
    phase: rune::Phase,
    cancelled: bool,
    dw: f32,
    dh: f32,
    layout: FloatingPipLayout,
) {
    match phase {
        rune::Phase::Down => {
            let (ox, oy) = st.pip_float.offset.unwrap_or((0.0, 0.0));
            st.pip_float.drag_origin = Some((layout.width, layout.height, ox, oy));
        }
        rune::Phase::Move => {
            if let Some((sw, sh, _, _)) = st.pip_float.drag_origin {
                let nw = (sw + dw).clamp(layout.min_w, layout.max_w).round();
                let nh = (sh + dh).clamp(layout.min_h, layout.max_h).round();
                st.pip_float.size = Some((nw, nh));
            }
        }
        rune::Phase::Up => {
            if let Some((sw, sh, ox, oy)) = st.pip_float.drag_origin.take() {
                if cancelled {
                    st.pip_float.size = Some((sw, sh));
                    st.pip_float.offset = Some((ox, oy));
                } else {
                    let nw = (sw + dw).clamp(layout.min_w, layout.max_w).round();
                    let nh = (sh + dh).clamp(layout.min_h, layout.max_h).round();
                    st.pip_float.size = Some((nw, nh));
                    st.save_prefs();
                }
            }
        }
    }
}

fn apply_pip_move_drag(
    st: &mut DesktopState,
    phase: rune::Phase,
    cancelled: bool,
    dx: f32,
    dy: f32,
    layout: FloatingPipLayout,
) {
    match phase {
        rune::Phase::Down => {
            let cur_ox = layout.left - layout.base_left;
            let cur_oy = layout.top - layout.base_top;
            st.pip_float.drag_origin = Some((layout.width, layout.height, cur_ox, cur_oy));
        }
        rune::Phase::Move => {
            if let Some((_, _, ox, oy)) = st.pip_float.drag_origin {
                let next_left = (layout.base_left + ox + dx).clamp(layout.min_left, layout.max_left);
                let next_top = (layout.base_top + oy + dy).clamp(layout.min_top, layout.max_top);
                st.pip_float.offset = Some((
                    (next_left - layout.base_left).round(),
                    (next_top - layout.base_top).round(),
                ));
            }
        }
        rune::Phase::Up => {
            if let Some((_, _, ox, oy)) = st.pip_float.drag_origin.take() {
                if cancelled {
                    st.pip_float.offset = Some((ox, oy));
                } else {
                    let next_left =
                        (layout.base_left + ox + dx).clamp(layout.min_left, layout.max_left);
                    let next_top =
                        (layout.base_top + oy + dy).clamp(layout.min_top, layout.max_top);
                    st.pip_float.offset = Some((
                        (next_left - layout.base_left).round(),
                        (next_top - layout.base_top).round(),
                    ));
                    st.save_prefs();
                }
            }
        }
    }
}

pub fn render_pip_inspector(s: &DesktopState, k: &Kit) -> El {
    render_pip_panel(s, k, PipSurface::Docked, None)
}

fn render_pip_panel(
    s: &DesktopState,
    k: &Kit,
    surface: PipSurface,
    float_layout: Option<FloatingPipLayout>,
) -> El {
    let t = k.ext::<PocketTokens>();
    let status = s.app.pip_status.as_ref();
    let pip_room = s.app.pip_room.as_deref();
    let pip_id = s.pip_conversation_id();
    let pip_busy =
        status.is_some_and(|p| p.busy) || pip_room.is_some_and(RoomState::is_busy);
    let pip_compacting = pip_room.is_some_and(|r| !r.live.compactions.is_empty());
    let approvals = pip_room.map(|r| r.approvals.as_slice()).unwrap_or(&[]);
    let entries = pip_room.map(RoomState::ordered_entries).unwrap_or_default();
    let has_entries = !entries.is_empty();

    let (dot_color, state_label, state_fg, state_bg) = if !approvals.is_empty() {
        (t.warn, "Needs you", t.warn, t.warn_soft)
    } else if pip_compacting {
        (t.brand, "Compacting", t.brand, t.brand_soft)
    } else if pip_busy {
        (t.brand, "Working", t.brand, t.brand_soft)
    } else if pip_id.is_some() {
        (t.ok, "Ready", t.ok, t.ok_soft)
    } else {
        (t.faint, "Offline", t.muted, t.card_raised)
    };

    let mut title_grip = row()
        .key("pip-header-title")
        .grow(1.0)
        .min_w(0.0)
        .gap(5.0)
        .items_center()
        .child(icons::svg(&icons::PIP, 14.5, dot_color).a11y_hidden())
        .child(
            text("PiP")
                .font(k.ty.ui_medium)
                .color(t.text)
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
        .child(badge_pill(state_label, state_fg, state_bg, k, &t));

    if let Some(layout) = float_layout
        && !layout.narrow
    {
        title_grip = title_grip
            .cursor(Cursor::Grab)
            .help("Drag to move PiP")
            .on_drag(move |st: &mut DesktopState, drag, tx| {
                tx.instant();
                apply_pip_move_drag(st, drag.phase, drag.cancelled, drag.dx, drag.dy, layout);
            });
    }

    let mut status_bar = row()
        .key("pip-status-bar")
        .w_full()
        .min_w(0.0)
        .px(8.0)
        .py(7.0)
        .gap(5.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(title_grip);

    if crate::app_state::assistant_enabled(s) {
        status_bar = status_bar.child(pip_header_icon_btn(
            "pip-assistant-btn",
            &icons::MIC,
            13.0,
            "Assistant mode",
            "Open Assistant voice mode",
            false,
            false,
            k,
            &t,
            |st| {
                st.open_assistant();
            },
        ));
    }

    if let Some(id) = pip_id {
        if pip_busy {
            status_bar = status_bar.child(pip_header_icon_btn(
                "pip-stop-btn",
                &icons::STOP,
                12.0,
                "Stop",
                "Stop PiP",
                false,
                true,
                k,
                &t,
                move |st| {
                    st.dispatch(AppAction::Abort(id));
                },
            ));
        }
        status_bar = status_bar
            .child(pip_header_icon_btn(
                "pip-compact-btn",
                &icons::COMPACT,
                13.0,
                "Compact",
                "Compact older messages",
                pip_busy || pip_compacting || !has_entries,
                false,
                k,
                &t,
                move |st| {
                    set_pip_flag(st, KEY_CONFIRM_FRESH, false);
                    set_pip_flag(st, KEY_MODEL_OPEN, false);
                    st.dispatch(AppAction::Compact(id));
                },
            ))
            .child(pip_header_icon_btn(
                "pip-fresh-btn",
                &icons::RELOAD,
                13.0,
                "Start fresh",
                "Start fresh: PiP forgets this conversation",
                pip_busy || !has_entries,
                false,
                k,
                &t,
                |st| {
                    let was = pip_flag(st, KEY_CONFIRM_FRESH);
                    set_pip_flag(st, KEY_CONFIRM_FRESH, !was);
                    if !was {
                        set_pip_flag(st, KEY_MODEL_OPEN, false);
                    }
                },
            ))
            .child(pip_header_icon_btn(
                "pip-full-view-btn",
                &icons::EXTERNAL,
                13.0,
                "Open full view",
                "Open full view",
                false,
                false,
                k,
                &t,
                move |st| {
                    open_pip_full_view(st, id);
                },
            ));
    } else {
        status_bar = status_bar.child(secondary_icon_btn(
            "pip-start-btn",
            &icons::SPARKLE,
            13.0,
            "Start",
            k,
            &t,
            |st| {
                st.dispatch(AppAction::TogglePip(true));
            },
        ));
    }

    match surface {
        PipSurface::Docked => {
            status_bar = status_bar.child(pip_header_icon_btn(
                "pip-float-btn",
                &icons::TILES,
                13.0,
                "Float PiP",
                "Pop PiP out as a floating window",
                false,
                false,
                k,
                &t,
                |st| {
                    st.open_pip_floating();
                },
            ));
        }
        PipSurface::Floating { .. } => {
            status_bar = status_bar
                .child(pip_header_icon_btn(
                    "pip-dock-btn",
                    &icons::SPLIT,
                    13.0,
                    "Dock PiP in inspector",
                    "Dock PiP in inspector",
                    false,
                    false,
                    k,
                    &t,
                    |st| {
                        st.dock_pip_in_inspector();
                    },
                ))
                .child(pip_header_icon_btn(
                    "pip-close-btn",
                    &icons::CLOSE,
                    13.5,
                    "Close PiP",
                    "Close PiP (Esc)",
                    false,
                    false,
                    k,
                    &t,
                    |st| {
                        st.close_pip();
                    },
                ));
        }
    }

    let model_open = pip_flag(s, KEY_MODEL_OPEN);
    let confirm_fresh = pip_flag(s, KEY_CONFIRM_FRESH);
    let model_disabled = pip_busy || pip_compacting;

    // Conversation feed from `s.app.pip_room` (bounded scroll)
    let inset = if float_layout.is_some_and(|layout| layout.width >= 400.0) {
        24.0
    } else {
        10.0
    };
    let mut feed_inner = col().w_full().min_w(0.0).padding(inset).gap(14.0);
    if let Some(room) = pip_room {
        if entries.is_empty() && room.live_blocks.is_empty() {
            feed_inner = feed_inner.child(
                col().w_full().min_w(0.0).py(32.0).center().child(
                    col().w_full().min_w(0.0).child(
                        text("Ask PiP to coordinate sessions, inspect extensions, or answer meta-questions.")
                            .font(k.ty.small)
                            .color(t.muted)
                            .flow(),
                    ),
                ),
            );
        } else {
            for entry in &entries {
                if let Some(item_el) = render_pip_entry(entry, s, pip_id, k, &t) {
                    feed_inner = feed_inner.child(item_el);
                }
            }
            for (b_idx, blk) in room.live_blocks.iter().enumerate() {
                if let ClientBlock::Text { text: txt } = blk
                    && !txt.trim().is_empty()
                {
                    let md = reply_md(txt, s, pip_id, k)
                        .streaming(true)
                        .key(format!("pip-live-{b_idx}"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .build(k);
                    feed_inner = feed_inner.child(
                        col()
                            .key(format!("pip-live-box-{b_idx}"))
                            .w_full()
                            .min_w(0.0)
                            .padding(8.0)
                            .radius(t.r_row)
                            .fill(t.card)
                            .border(1.0, t.brand.alpha(0.35))
                            .child(md),
                    );
                }
            }
        }
    } else {
        feed_inner = feed_inner.child(
            col().w_full().min_w(0.0).py(36.0).center().gap(8.0).child(
                col().w_full().min_w(0.0).child(
                    text(
                        "PiP is your cross-session meta-assistant. Send a question below to begin.",
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
                ),
            ),
        );
    }

    let feed_scroll = col()
        .key("pip-feed-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::stick_bottom())
        .child(feed_inner)
        .pocket_scroll_bar(k);

    // Waiting (queued) PiP messages owned by this person (P-212)
    let my_id = s.app.user.id.as_str();
    let waiting_items: Vec<&InboxItem> = pip_room
        .map(|r| {
            r.inbox
                .iter()
                .filter(|item| {
                    let mode_ok = item.mode == "steer" || item.mode == "followUp";
                    let owner_ok = match item.by.as_deref() {
                        Some(by) if !my_id.is_empty() => by == my_id,
                        _ => true,
                    };
                    mode_ok && owner_ok
                })
                .collect()
        })
        .unwrap_or_default();

    // Bottom composer
    let pip_placeholder = if s.is_dictating_pip() {
        "Listening…"
    } else {
        "Ask PiP anything…"
    };
    let mut pip_input_builder = TextInput::new(&s.pip_edit)
        .text_style(crate::ui::controls::editor_style(k.ty.ui_compact))
        .placeholder(pip_placeholder)
        .width(None)
        .height(40.0)
        .on_edit(|st: &mut DesktopState| &mut st.pip_edit)
        .on_input_paste(move |st: &mut DesktopState, content, _| {
            if content.files().is_empty() && content.image().is_none() {
                return false; // The PiP editor, not the session composer, owns pasted text.
            }
            if let Some(id) = pip_id.filter(|id| st.pip_conversation_id() == Some(*id)) {
                st.handle_composer_paste(id, content);
            }
            true
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_pip_prompt(st);
        });
    if matches!(surface, PipSurface::Floating { narrow: false })
        && s.app.active_modal.is_none()
        && s.overlay.is_none()
        && !s.app.launcher_open
    {
        pip_input_builder = pip_input_builder.autofocus();
    }
    let pip_input = pip_input_builder.build(k);

    let ask_btn = primary_icon_btn("pip-ask-btn", &icons::SEND, 13.0, "Ask PiP", k, &t, |st| {
        submit_pip_prompt(st);
    });

    let attach_btn = pip_attach_button(pip_id, k, &t);

    let mut composer = row()
        .key("pip-composer")
        .w_full()
        .min_w(0.0)
        .px(inset)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(attach_btn)
        .child(
            el().key("pip-input-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(pip_input),
        );
    if let Some(mic_btn) = crate::ui::composer::render_mic_button(
        "pip-mic-btn",
        s.pip_mic_button_state(),
        DictationTarget::Pip,
        k,
        &t,
    ) {
        composer = composer.child(mic_btn);
    }
    let composer = composer.child(ask_btn);

    let mut root = col()
        .key("pip-inspector")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .child(status_bar);

    if let Some(id) = pip_id {
        root = root.child(render_pip_model_bar(
            s,
            id,
            pip_room,
            model_disabled,
            model_open && !model_disabled,
            k,
            &t,
        ));
        if model_open && !model_disabled {
            root = root.child(render_pip_model_picker(s, id, pip_room, k, &t));
        }
        if confirm_fresh {
            root = root.child(render_pip_fresh_confirm(id, k, &t));
        }
    }

    root = root.child(feed_scroll);

    if let Some(id) = pip_id
        && !waiting_items.is_empty()
    {
        root = root.child(render_pip_waiting_strip(
            id,
            &waiting_items,
            pip_busy,
            k,
            &t,
        ));
    }

    if let Some(id) = pip_id
        && let Some(first_approval) = approvals.first()
    {
        let tool = first_approval.tool.as_str();
        root = root.child(
            row()
                .key("pip-approval-strip")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(6.0)
                .items_center()
                .fill(t.warn_soft)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.warn.alpha(0.35))
                .child(icons::svg(&icons::SHIELD, 13.5, t.warn).a11y_hidden())
                .child(
                    text(format!("PiP waits for your approval: {tool}"))
                        .font(k.ty.small)
                        .color(t.text)
                        .grow(1.0)
                        .min_w(0.0)
                        .flow(),
                )
                .child(compact_btn(
                    "pip-approval-review",
                    "Review",
                    k,
                    &t,
                    move |st| {
                        open_pip_full_view(st, id);
                    },
                )),
        );
    }

    if let Some(id) = pip_id
        && !s.pending_attachments.of(id).is_empty()
    {
        root = root.child(crate::ui::composer::render_attachment_chips_for(
            s,
            id,
            "pip-attachments-row",
            k,
            &t,
        ));
    }

    if let Some(strip) = crate::ui::composer::render_pip_quote_strip(s, k, &t) {
        root = root.child(strip);
    }

    if s.is_dictating_pip() {
        root = root.child(
            crate::ui::waveform::render(s, k)
                .key("pip-dictation-hint")
                .px(10.0)
                .pb(6.0),
        );
    }

    let panel = root.child(composer);
    let Some(id) = pip_id else { return panel };
    panel.on_drop_files(move |st: &mut DesktopState, paths, _| {
        if st.pip_conversation_id() == Some(id) {
            for path in paths {
                st.enqueue_attachment_upload(id, path.clone());
            }
        }
    })
}

fn parse_pip_compact(prompt: &str) -> Option<Option<&str>> {
    let rest = prompt.strip_prefix("/compact")?;
    if rest.is_empty() {
        return Some(None);
    }
    let first = rest.chars().next()?;
    if !first.is_whitespace() {
        return None;
    }
    let focus = rest.trim();
    Some((!focus.is_empty()).then_some(focus))
}

fn pip_attach_button(pip_id: Option<ConversationId>, k: &Kit, t: &PocketTokens) -> El {
    let body = kit_focus_ring(
        row()
            .key("pip-attach-btn")
            .help("Attach files. Images need an image-capable model to be read inline.")
            .cursor(Cursor::Pointer)
            .hit()
            .center()
            .size(28.0, 28.0)
            .radius(8.0)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .child(icons::svg(&icons::CLIP, 15.0, t.muted).a11y_hidden()),
        k,
    );
    let Some(id) = pip_id else {
        return headless::Button::new(k.disabled_dim(body, true))
            .label("Attach files to PiP")
            .disabled(true)
            .build();
    };
    headless::Button::new(body)
        .label("Attach files to PiP")
        .press_on_return(true)
        .on_press(move |s: &mut DesktopState, tx: &mut Tx| {
            if crate::file_dialogs::chooser_available() == Some(false) {
                s.app.push_notice(
                    "error",
                    format!(
                        "{} Drag files into PiP's box instead.",
                        crate::file_dialogs::NO_CHOOSER_NOTICE
                    ),
                );
                return;
            }
            tx.open_files(
                FileDialogOptions {
                    title: "Attach files to PiP".into(),
                    ..Default::default()
                },
                move |s: &mut DesktopState, res, _| match res {
                    Ok(Some(paths)) => {
                        for p in paths {
                            s.enqueue_attachment_upload(id, p);
                        }
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let raw = err.to_string();
                        let first = if crate::file_dialogs::is_no_chooser_error(&raw) {
                            crate::file_dialogs::NO_CHOOSER_NOTICE.to_string()
                        } else {
                            crate::file_dialogs::refusal_notice(
                                "Cannot open the file dialog",
                                &raw,
                            )
                        };
                        s.app.push_notice(
                            "error",
                            format!("{first} Drag files into PiP's box instead."),
                        );
                    }
                },
            );
        })
        .build()
}

fn submit_pip_prompt(st: &mut DesktopState) {
    let prompt = st.pip_edit.text.trim().to_string();
    let pip_id = st.pip_conversation_id();
    let has_ready_attachments = pip_id.is_some_and(|id| {
        st.pending_attachments
            .of(id)
            .iter()
            .any(|a| a.uploaded.is_some())
    });
    if prompt.is_empty() && st.pip_quote.is_none() && !has_ready_attachments {
        return;
    }
    st.stop_dictation_for_target(DictationTarget::Pip, true);

    if let Some(focus) = parse_pip_compact(&prompt) {
        if st.pip_quote.is_some() {
            st.app.push_notice(
                "info",
                "A quote cannot go with a command. Remove the quote to run it.",
            );
            return;
        }
        if let Some(id) = pip_id {
            st.pip_edit.clear();
            match focus {
                Some(instructions) => st.dispatch(AppAction::CompactWithInstructions {
                    id,
                    instructions: Some(instructions.to_string()),
                }),
                None => st.dispatch(AppAction::Compact(id)),
            }
        } else {
            st.dispatch(AppAction::TogglePip(true));
            st.app.push_notice(
                "error",
                "PiP is not ready yet. Try again in a moment.",
            );
        }
        return;
    }

    if let Some(id) = pip_id {
        if st.sending_messages.values().any(|m| m.from_pip) {
            return;
        }
        if st.pending_attachments.of(id).iter().any(|a| a.uploading) {
            return;
        }
        send_pip_message(st, id, prompt, true, SendMode::Steer);
    } else {
        st.dispatch(AppAction::TogglePip(true));
        st.app.push_notice(
            "info",
            "Starting PiP assistant… try sending again in a moment.",
        );
    }
}

/// Slash questions are independent of the panel's unsent draft, passage and uploads.
pub(crate) fn send_pip_message(
    st: &mut DesktopState,
    id: ConversationId,
    prompt: String,
    with_draft: bool,
    mode: SendMode,
) {
    if with_draft {
        st.pip_edit.clear();
    }
    // The quote goes first, with the session it came from (X-289, `web/pip.js` `send`).
    let quote = if with_draft {
        st.take_pip_quote(&prompt)
    } else {
        None
    };
    let (final_text, pip_quote) = match quote {
        Some((text, quote)) => (text, Some(quote)),
        None => (prompt.clone(), None),
    };
    if !st.app.demo_mode && st.cmd_tx.is_some() {
        let pending = if with_draft {
            std::mem::take(st.pending_attachments.of_mut(id))
        } else {
            Vec::new()
        };
        let (sent, kept): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|p| p.uploaded.is_some());
        for p in &sent {
            st.pending_attachments.remove_source_path(p.local_id);
        }
        if with_draft {
            *st.pending_attachments.of_mut(id) = kept;
        }
        let attachments: Vec<Attachment> = sent
            .iter()
            .filter_map(|p| {
                p.uploaded.as_ref().map(|u| Attachment {
                    path: u.path.clone(),
                    name: if u.name.is_empty() {
                        p.filename.clone()
                    } else {
                        u.name.clone()
                    },
                    mime: if u.mime.is_empty() {
                        p.mime.clone()
                    } else {
                        u.mime.clone()
                    },
                    size: u.size,
                })
            })
            .collect();
        let about = pip_quote.as_ref().and_then(|q| q.session);
        let attachment_paths = attachments
            .iter()
            .map(|a| a.path.as_str())
            .collect::<Vec<_>>()
            .join("\u{0}");
        let fingerprint = format!("pip\u{0}{final_text}\u{0}{about:?}\u{0}{attachment_paths}");
        let request_id = match st.retry_requests.remove(&id) {
            Some((kept_fingerprint, kept_id)) if kept_fingerprint == fingerprint => kept_id,
            _ => pp_protocol::PocketClient::new_request_id(),
        };
        st.sending_messages.insert(
            request_id.clone(),
            crate::app_state::SendingMessage {
                conv_id: id,
                text: prompt,
                inline_quotes: Vec::new(),
                quotes: Vec::new(),
                attachments: sent,
                fingerprint,
                from_pip: true,
                pip_quote,
            },
        );
        let command = BackendCommand::SubmitToPip {
            id,
            text: final_text,
            mode,
            about,
            request_id: request_id.clone(),
            attachments,
        };
        if st
            .cmd_tx
            .as_ref()
            .is_none_or(|tx| tx.send(command).is_err())
        {
            st.submit_failed(id, &request_id, "PiP is disconnected");
        }
    } else {
        st.dispatch(AppAction::Submit {
            id,
            text: final_text,
            mode,
        });
    }
}

/// A PiP send did not go (X-297, `web/pip.js:1114-1124`): give its words back to PiP's box
/// (keeping anything typed since) and give its quote back to PiP's strip (unless another quote
/// took its place meanwhile). Says so in an error notice.
pub(crate) fn restore_failed_pip_send(
    st: &mut DesktopState,
    conv_id: ConversationId,
    request_id: &str,
    msg: crate::app_state::SendingMessage,
    error: &str,
) {
    st.retry_requests
        .insert(conv_id, (msg.fingerprint, request_id.to_string()));
    if let Some(quote) = msg.pip_quote
        && st.pip_quote.is_none()
    {
        st.pip_quote = Some(Box::new(quote));
    }
    if !msg.attachments.is_empty() {
        let list = st.pending_attachments.of_mut(conv_id);
        let later = std::mem::replace(list, msg.attachments);
        list.extend(later);
    }
    if !msg.text.is_empty() {
        if st.app.active_session == Some(conv_id) {
            st.restore_words(conv_id, true, &msg.text);
            st.save_current_draft();
        } else if st.pip_edit.text.trim().is_empty() {
            st.pip_edit.replace_text(&msg.text);
        } else {
            let added = format!("{}\n\n", msg.text);
            let (anchor, focus) = (st.pip_edit.anchor, st.pip_edit.focus);
            st.pip_edit.set_selection(0, 0);
            st.pip_edit.insert(&added);
            st.pip_edit
                .set_selection(anchor + added.len(), focus + added.len());
        }
    }
    st.app.push_notice(
        "error",
        format!("Message not sent: {error}. Your message is back in PiP's box."),
    );
}

fn render_pip_entry(
    entry: &ClientEntry,
    s: &DesktopState,
    pip_id: Option<ConversationId>,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    match entry {
        ClientEntry::User {
            id,
            text: msg,
            images,
            ..
        } => {
            let body = strip_from_prefix(msg);
            let attachments = pip_id.and_then(|conv| {
                crate::ui::transcript::render_entry_images(s, conv, *id, *images, body, "pip", k, t)
            });
            let written = if attachments.is_some() {
                crate::ui::transcript::split_attachments(body).0
            } else {
                body
            };
            Some(
                col()
                    .key(format!("pip-u-{id}"))
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .gap(3.0)
                    .radius(t.r_row)
                    .fill(t.card_raised)
                    .border(1.0, t.hair)
                    .child(text("You").font(k.ty.small_medium).color(t.brand))
                    .children(
                        (!written.is_empty())
                            .then(|| text(written).font(k.ty.ui).color(t.text).flow()),
                    )
                    .children(attachments),
            )
        }
        ClientEntry::Assistant {
            id, blocks, error, ..
        } => {
            let mut card = col()
                .key(format!("pip-a-{id}"))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(text("PiP").font(k.ty.small_medium).color(t.spark));

            let mut had_content = false;
            for (idx, blk) in blocks.iter().enumerate() {
                match blk {
                    ClientBlock::Text { text: txt } if !txt.trim().is_empty() => {
                        had_content = true;
                        let md = reply_md(txt.trim(), s, pip_id, k)
                            .key(format!("pip-md-{id}-{idx}"))
                            .selectable(true)
                            .wrap_anywhere(true)
                            .build(k);
                        card = card.child(md);
                    }
                    ClientBlock::ToolCall { name, .. } => {
                        had_content = true;
                        card = card.child(badge_pill(
                            &format!("tool: {name}"),
                            t.muted,
                            t.card_raised,
                            k,
                            t,
                        ));
                    }
                    _ => {}
                }
            }

            if let Some(err_txt) = error
                && !err_txt.trim().is_empty()
            {
                had_content = true;
                card = card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(err_txt).font(k.ty.small).color(t.err).flow()),
                );
            }

            had_content.then_some(card)
        }
        ClientEntry::Reset { id, .. } => Some(
            col()
                .key(format!("pip-reset-{id}"))
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(4.0)
                .child(text("Fresh start").font(k.ty.small).color(t.muted).flow()),
        ),
        ClientEntry::Compaction { id, .. } => Some(
            col()
                .key(format!("pip-compact-{id}"))
                .w_full()
                .min_w(0.0)
                .px(8.0)
                .py(4.0)
                .child(
                    text("Earlier messages summarized")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                ),
        ),
        ClientEntry::Note { id, text: msg, .. } | ClientEntry::TurnNote { id, text: msg, .. }
            if !msg.trim().is_empty() =>
        {
            Some(
                col()
                    .key(format!("pip-note-{id}"))
                    .w_full()
                    .min_w(0.0)
                    .px(8.0)
                    .py(4.0)
                    .child(text(msg).font(k.ty.small).color(t.muted).flow()),
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        AgentConfigView, ClientBlock, ClientEntry, InboxItem, ModelRef, ModelSummary, PipStatus,
        SessionListItem,
    };
    use pp_state::{AppAction, InspectorTab, RoomState};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    use super::{
        PIP_DEFAULT_H, PIP_DEFAULT_W, PIP_EDGE_MARGIN, apply_pip_move_drag, apply_pip_resize_drag,
        compute_floating_pip_rect,
    };

    const PIP_ID: u64 = 77;
    const SESSION_ID: u64 = 101;
    const VIEW: (f32, f32) = (1280.0, 860.0);

    fn pip_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.user.id = "u-owner".to_string();
        st.app.user.name = "Owner".to_string();
        st.app.user.role = "owner".to_string();
        st.app.sessions.push(SessionListItem {
            id: SESSION_ID,
            title: Some("Main work".to_string()),
            cwd: "/tmp/work".to_string(),
            updated_at: 1_765_000_000_000,
            ..Default::default()
        });
        st.app.sessions.push(SessionListItem {
            id: 102,
            title: Some("Other session".to_string()),
            cwd: "/tmp/other".to_string(),
            updated_at: 1_765_000_000_000,
            ..Default::default()
        });
        let mut main_room = RoomState::default();
        main_room.header.id = SESSION_ID;
        main_room.header.title = "Main work".to_string();
        st.app.rooms.insert(SESSION_ID, main_room);
        st.app.active_session = Some(SESSION_ID);

        st.app.models = vec![
            ModelSummary {
                provider: "anthropic".to_string(),
                id: "claude-sonnet-4-6".to_string(),
                name: "Claude Sonnet 4.6".to_string(),
                context_window: 200_000,
                reasoning: true,
                images: true,
                levels: vec![
                    "off".to_string(),
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                ],
                scoped: Some(true),
                sign_in: Some(false),
            },
            ModelSummary {
                provider: "openai".to_string(),
                id: "gpt-5.4".to_string(),
                name: "GPT-5.4".to_string(),
                context_window: 256_000,
                reasoning: true,
                images: true,
                levels: vec!["off".to_string(), "high".to_string()],
                scoped: Some(false),
                sign_in: Some(false),
            },
        ]
        .into();

        st.app.pip_status = Some(PipStatus {
            id: PIP_ID,
            busy: false,
            ended_at: None,
        });

        let mut pip_room = RoomState::default();
        pip_room.header.id = PIP_ID;
        pip_room.header.title = "PiP".to_string();
        pip_room.header.pip = Some(true);
        pip_room.agent = AgentConfigView {
            model: Some(ModelRef {
                provider: "anthropic".to_string(),
                model_id: "claude-sonnet-4-6".to_string(),
            }),
            model_name: Some("Claude Sonnet 4.6".to_string()),
            thinking_level: "medium".to_string(),
            available: true,
            context_window: Some(200_000),
            reasoning: Some(true),
            levels: Some(vec![
                "off".to_string(),
                "low".to_string(),
                "medium".to_string(),
                "high".to_string(),
            ]),
            ..Default::default()
        };
        pip_room.entries.insert(
            1,
            ClientEntry::User {
                id: 1,
                text: "What needs me?".to_string(),
                images: 0,
                from: Some("Owner".to_string()),
                files: None,
                at: None,
                presentation: None,
            },
        );
        pip_room.entries.insert(
            2,
            ClientEntry::Assistant {
                id: 2,
                blocks: vec![ClientBlock::Text {
                    text: format!(
                        "Check [the file](src/app.ts:7) and [Other session](/{}/102).",
                        "s"
                    ),
                }],
                stop_reason: Some("endTurn".to_string()),
                error: None,
                model: Some("claude-sonnet-4-6".to_string()),
                provider: Some("anthropic".to_string()),
                at: None,
                partial: None,
            },
        );
        pip_room.order = vec![1, 2];
        st.app.pip_room = Some(Box::new(pip_room));
        st.app.inspector = InspectorTab::Pip;
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=3 {
            rt.frame(from + step as f64 * 0.1);
        }
    }

    fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[test]
    fn pip_waveform_follows_only_the_listening_composer() {
        use crate::app_state::DictationTarget;
        use crate::text_flow::check::rect_of;

        for floating in [false, true] {
            let (mut st, _rx) = pip_state();
            let mut status = pp_protocol::types::HushStatus::default();
            status.model.state = "ready".into();
            st.on_hush_status_loaded(status);
            if floating {
                st.app.inspector = InspectorTab::None;
                st.open_pip_floating();
            }
            let mut rt = run(st, VIEW);
            let check = |rt: &Runtime<DesktopState>, session: bool, pip: bool| {
                assert!(has_key(rt, "composer-card") && has_key(rt, "pip-composer"));
                assert_eq!(has_key(rt, "composer-dictation-hint"), session);
                assert_eq!(has_key(rt, "pip-dictation-hint"), pip);
                let count = rt
                    .elements()
                    .iter()
                    .filter(|e| !e.exiting && e.key.as_deref() == Some("dictation-waveform"))
                    .count();
                assert_eq!(count, usize::from(session || pip));
            };
            check(&rt, false, false);
            rt.update(|s, _| assert!(s.start_dictation(DictationTarget::Session(SESSION_ID))));
            settle(&mut rt, 2.0);
            check(&rt, true, false);

            rt.try_click("pip-mic-btn").unwrap();
            settle(&mut rt, 2.5);
            assert!(rt.state.is_dictating_pip());
            check(&rt, false, true);
            let hint = rect_of(&rt, "pip-dictation-hint");
            let composer = rect_of(&rt, "pip-composer");
            assert!((hint[1] + hint[3] - composer[1]).abs() < 1.0);
            assert_no_horizontal_overflow(&rt, "pip-dictation-hint", "PiP listening");

            rt.try_click("pip-mic-btn").unwrap();
            settle(&mut rt, 3.0);
            assert!(!rt.state.dictation.is_listening());
            check(&rt, false, false);
        }
    }

    #[test]
    fn pip_follows_streaming_text_only_while_pinned() {
        const FEED: &str = "pip-feed-scroll";
        for floating in [false, true] {
            let (mut st, _rx) = pip_state();
            if floating {
                st.app.inspector = InspectorTab::None;
                st.open_pip_floating();
            }
            let room = st.app.pip_room.as_mut().unwrap();
            for id in 3..30 {
                room.order.push(id);
                room.entries.insert(id, ClientEntry::User {
                    id,
                    text: format!("Question {id}"),
                    images: 0,
                    from: None,
                    files: None,
                    at: None,
                    presentation: None,
                });
            }
            let mut rt = run(st, VIEW);
            let offset = |rt: &Runtime<DesktopState>| rt.scroll_offset_f64(FEED).unwrap().1;
            let max = |rt: &Runtime<DesktopState>| rt.scroll_max_f64(FEED).unwrap().1;
            let initial = max(&rt);
            assert!(initial > 100.0 && (offset(&rt) - initial).abs() < 1.0);
            let stream = |s: &mut DesktopState, lines| {
                s.app.pip_room.as_mut().unwrap().live_blocks = vec![ClientBlock::Text {
                    text: "A longer reply.\n\n".repeat(lines),
                }];
            };
            rt.update(|s, _| stream(s, 6));
            settle(&mut rt, 2.0);
            let grown = max(&rt);
            assert!(grown > initial && (offset(&rt) - grown).abs() < 1.0);

            rt.update(|_, tx| {
                tx.release_stick_bottom(FEED);
                tx.scroll_to_instant(FEED, 0.0, 60.0);
            });
            settle(&mut rt, 2.5);
            rt.update(|s, _| stream(s, 12));
            settle(&mut rt, 3.0);
            assert!(max(&rt) > grown);
            assert!((offset(&rt) - 60.0).abs() < 1.0);
        }
    }

    #[test]
    fn narrow_pip_scrim_uses_the_dialog_fade_unless_motion_is_reduced() {
        for reduced in [false, true] {
            let (mut st, _rx) = pip_state();
            st.app.inspector = InspectorTab::None;
            st.app.motion = pp_state::MotionPref::Auto;
            let mut rt = run(st, (600.0, 720.0));
            rt.set_system_reduced_motion(reduced);
            rt.update(|s, tx| {
                s.open_pip_floating();
                tx.animated();
            });
            rt.frame(0.0);
            let opacity = |rt: &Runtime<DesktopState>| rt.presented("pip-float-scrim").unwrap().1;
            assert_eq!(opacity(&rt) > 0.99, reduced);
            rt.frame(0.17);
            assert_eq!(opacity(&rt), 1.0);
            rt.frame(0.6);
            assert_eq!(rt.next_wake(), None);
        }
    }

    #[test]
    fn b336a_p215_start_fresh_sends_reset() {
        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        assert!(
            has_key(&rt, "pip-fresh-btn"),
            "PiP header must have a Start fresh button"
        );
        assert!(
            !has_key(&rt, "pip-fresh-confirm"),
            "Start fresh confirmation must be hidden before pressing Start fresh"
        );

        rt.click("pip-fresh-btn");
        settle(&mut rt, 2.0);
        assert!(
            has_key(&rt, "pip-fresh-confirm"),
            "pressing Start fresh must open inline confirmation"
        );
        assert!(
            drain(&mut rx).is_empty(),
            "first click on Start fresh must ask for confirmation before sending Reset"
        );

        // Cancel dismisses confirmation without sending Reset.
        rt.click("pip-fresh-cancel");
        settle(&mut rt, 2.2);
        assert!(!has_key(&rt, "pip-fresh-confirm"));
        assert!(drain(&mut rx).is_empty());

        // Re-open and confirm sends AppAction::Reset(PIP_ID).
        rt.click("pip-fresh-btn");
        settle(&mut rt, 2.4);
        assert!(has_key(&rt, "pip-fresh-confirm"));
        rt.click("pip-fresh-confirm-btn");
        settle(&mut rt, 2.5);
        assert!(
            !has_key(&rt, "pip-fresh-confirm"),
            "confirming Start fresh must close the confirmation strip"
        );
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Reset(id)) if *id == PIP_ID)),
            "confirming Start fresh must dispatch AppAction::Reset({PIP_ID}), got: {cmds:?}"
        );
    }

    #[test]
    fn b336a_p212_queued_message_has_withdraw() {
        let (mut st, mut rx) = pip_state();
        if let Some(room) = st.app.pip_room.as_mut() {
            room.live.busy = true;
            room.inbox = vec![
                InboxItem {
                    id: 401,
                    mode: "steer".to_string(),
                    by: Some("u-owner".to_string()),
                    name: Some("Owner".to_string()),
                    text: Some("[from: Owner] Focus on the failing test first".to_string()),
                    label: None,
                    summary: None,
                },
                InboxItem {
                    id: 402,
                    mode: "followUp".to_string(),
                    by: Some("u-other".to_string()),
                    name: Some("Guest".to_string()),
                    text: Some("Someone else's queued note".to_string()),
                    label: None,
                    summary: None,
                },
            ];
        }
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        assert!(
            has_key(&rt, "pip-pending-401"),
            "own queued PiP message must appear in the waiting list"
        );
        assert!(
            !has_key(&rt, "pip-pending-402"),
            "another person's queued message must not show as yours"
        );
        assert!(
            has_key(&rt, "pip-withdraw-401"),
            "queued PiP message must expose a Withdraw button"
        );

        rt.click("pip-withdraw-401");
        settle(&mut rt, 2.0);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::Withdraw {
                    id,
                    submission_id
                }) if *id == PIP_ID && *submission_id == 401
            )),
            "clicking Withdraw must dispatch AppAction::Withdraw for PiP, got: {cmds:?}"
        );
    }

    #[test]
    fn b336a_x61_pip_reply_renders_link_as_link() {
        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        let file_pos = rt.find("src/app.ts:7");
        assert!(
            file_pos.is_some(),
            "X-61: file link in PiP reply must render as a clickable link, not plain text"
        );
        let session_url = format!("/{}/102", "s");
        let session_pos = rt.find(&session_url);
        assert!(
            session_pos.is_some(),
            "X-61: session link in PiP reply must render as a clickable link, not plain text"
        );

        // Clicking the session link switches to session 102 while keeping PiP open.
        let (sx, sy) = session_pos.unwrap();
        rt.pointer_move(sx, sy);
        rt.frame(2.1);
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(2.2);
        assert_eq!(rt.state.app.active_session, Some(102));
        drain(&mut rx);

        // Clicking the file link opens the file in the viewer for PiP's conversation.
        let (x, y) = rt
            .find("src/app.ts:7")
            .expect("file link still visible in PiP");
        rt.pointer_move(x, y);
        rt.frame(2.3);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(2.4);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::ViewFile { id, path, .. })
                    if *id == PIP_ID && path == "src/app.ts"
            )),
            "clicking file link in PiP reply must dispatch ViewFile for PiP, got: {cmds:?}"
        );
    }

    #[test]
    fn b336a_p214_compact_button_and_slash_compact_send_compact() {
        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        assert!(
            has_key(&rt, "pip-compact-btn"),
            "PiP header must have a Compact button"
        );
        rt.click("pip-compact-btn");
        settle(&mut rt, 2.0);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Compact(id)) if *id == PIP_ID)),
            "clicking Compact must dispatch AppAction::Compact({PIP_ID}), got: {cmds:?}"
        );

        // `/compact focus words` in PiP composer dispatches CompactWithInstructions.
        rt.update(|st, _| {
            st.pip_edit.replace_text("/compact keep the release checklist");
            super::submit_pip_prompt(st);
        });
        settle(&mut rt, 2.5);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::CompactWithInstructions { id, instructions })
                    if *id == PIP_ID
                        && instructions.as_deref() == Some("keep the release checklist")
            )),
            "typing `/compact <focus>` must dispatch CompactWithInstructions, got: {cmds:?}"
        );
        assert!(rt.state.pip_edit.text.is_empty());
    }

    #[test]
    fn b336a_p216_model_and_thinking_selector_sends_configure() {
        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        assert!(
            has_key(&rt, "pip-model-btn"),
            "PiP panel must expose a model and thinking button"
        );
        assert!(!has_key(&rt, "pip-model-picker"));
        rt.click("pip-model-btn");
        settle(&mut rt, 2.0);
        assert!(
            has_key(&rt, "pip-model-picker"),
            "clicking PiP model button must open the inline model & thinking selector"
        );

        // Switch thinking level to high.
        assert!(has_key(&rt, "pip-thinking-high"));
        rt.click("pip-thinking-high");
        settle(&mut rt, 2.4);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::ConfigurePip {
                    id,
                    model: None,
                    thinking_level: Some(lvl),
                }) if *id == PIP_ID && lvl == "high"
            )),
            "selecting thinking level must dispatch Configure for PiP, got: {cmds:?}"
        );

        // Toggle "Show all" so unscoped openai/gpt-5.4 is visible, then choose it.
        rt.click("pip-model-scope-toggle");
        settle(&mut rt, 2.8);
        assert!(has_key(&rt, "pip-model-row-openai-gpt-5.4"));
        rt.click("pip-model-row-openai-gpt-5.4");
        settle(&mut rt, 3.2);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::ConfigurePip {
                    id,
                    model: Some(m),
                    thinking_level: None,
                }) if *id == PIP_ID && m.provider == "openai" && m.model_id == "gpt-5.4"
            )),
            "selecting a model must dispatch Configure for PiP, got: {cmds:?}"
        );
        assert!(
            !has_key(&rt, "pip-model-picker"),
            "selecting a model must close the inline picker"
        );
    }

    #[test]
    fn b336a_p217_open_full_view_switches_to_pip_conversation() {
        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        assert!(
            has_key(&rt, "pip-full-view-btn"),
            "PiP header must have an Open full view button"
        );
        rt.click("pip-full-view-btn");
        settle(&mut rt, 2.0);

        assert_eq!(
            rt.state.app.active_session,
            Some(PIP_ID),
            "Open full view must open PiP's conversation in the main transcript"
        );
        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::None,
            "Open full view must close the PiP inspector"
        );
        assert!(
            rt.state
                .app
                .rooms
                .get(&PIP_ID)
                .is_some_and(|r| r.header.pip == Some(true)),
            "Open full view must seed PiP's room in rooms with header.pip = Some(true)"
        );
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(false)))),
            "Open full view must unsubscribe the PiP inspector view, got: {cmds:?}"
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::SwitchSession(Some(id))) if *id == PIP_ID)),
            "Open full view must send SwitchSession(Some({PIP_ID})), got: {cmds:?}"
        );
    }

    #[test]
    fn b336a_pip_layout_has_no_horizontal_overflow_and_buttons_are_accessible() {
        let (mut st, _rx) = pip_state();
        st.inspector_pane.set_width(280.0);
        if let Some(room) = st.app.pip_room.as_mut() {
            room.inbox = vec![InboxItem {
                id: 501,
                mode: "steer".to_string(),
                by: Some("u-owner".to_string()),
                name: Some("Owner".to_string()),
                text: Some(
                    "Please inspect /very/long/unbroken/path/that/cannot/wrap/at/spaces/file_name_long.rs"
                        .to_string(),
                ),
                label: None,
                summary: None,
            }];
            room.stats.context_tokens = Some(48_000);
        }
        let mut rt = run(st, (1120.0, 800.0));
        assert_no_horizontal_overflow(&rt, "pip-inspector", "pip narrow inspector (280pt)");

        // Open confirmation and model picker and re-check horizontal overflow.
        rt.click("pip-fresh-btn");
        settle(&mut rt, 2.0);
        assert_no_horizontal_overflow(
            &rt,
            "pip-inspector",
            "pip narrow inspector with start-fresh confirm",
        );

        rt.click("pip-model-btn");
        settle(&mut rt, 2.5);
        assert_no_horizontal_overflow(
            &rt,
            "pip-inspector",
            "pip narrow inspector with model picker open",
        );

        // Also check busy state at 280pt (Stop + Compact + Start fresh + Open full view in header).
        rt.update(|st, _| {
            if let Some(p) = st.app.pip_status.as_mut() {
                p.busy = true;
            }
        });
        settle(&mut rt, 3.0);
        assert!(has_key(&rt, "pip-stop-btn"));
        assert_no_horizontal_overflow(
            &rt,
            "pip-inspector",
            "pip narrow inspector while busy (4 header action buttons)",
        );
        rt.update(|st, _| {
            if let Some(p) = st.app.pip_status.as_mut() {
                p.busy = false;
            }
        });
        settle(&mut rt, 3.4);

        // Verify T-46 button accessibility on new controls.
        let elements = rt.elements();
        for (key, expected_name) in [
            ("pip-compact-btn", "Compact"),
            ("pip-fresh-btn", "Start fresh"),
            ("pip-full-view-btn", "Open full view"),
            ("pip-withdraw-501", "Withdraw"),
        ] {
            let el = elements
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("expected element with key `{key}`"));
            assert_eq!(el.role, "button", "control `{key}` must expose role=button");
            assert!(el.focusable, "control `{key}` must be keyboard focusable");
            let name = el
                .accessible_name
                .clone()
                .or_else(|| el.label.clone())
                .unwrap_or_default();
            assert_eq!(
                name, expected_name,
                "control `{key}` must expose accessible name `{expected_name}`"
            );
        }
    }

    // ── T-134: failed PiP send gives back words and quote (X-297) ──────────

    fn t134_run_pip_cmd(
        cmd: BackendCommand,
        status: &'static str,
        resp_body: &'static str,
    ) -> (Vec<crate::worker::BackendEvent>, String) {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build current-thread tokio runtime");
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind loopback mock server");
            let addr = listener.local_addr().expect("local addr");
            let req_body = Arc::new(Mutex::new(String::new()));
            let req_body_srv = req_body.clone();
            let server = tokio::spawn(async move {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf: Vec<u8> = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let body = loop {
                        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..end]).to_string();
                            let len = head
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())?
                                })
                                .unwrap_or(0);
                            while buf.len() < end + 4 + len {
                                let n = sock.read(&mut chunk).await.unwrap_or(0);
                                if n == 0 {
                                    break;
                                }
                                buf.extend_from_slice(&chunk[..n]);
                            }
                            let body_end = (end + 4 + len).min(buf.len());
                            break String::from_utf8_lossy(&buf[end + 4..body_end]).to_string();
                        }
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break String::new();
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    };
                    *req_body_srv.lock().unwrap() = body;
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.shutdown().await;
                }
            });

            let url = format!("http://{addr}");
            let client =
                pp_protocol::PocketClient::new(&url, "t134-token").expect("mock client");
            let events: Arc<Mutex<Vec<crate::worker::BackendEvent>>> =
                Arc::new(Mutex::new(Vec::new()));
            let emit: Arc<dyn Fn(crate::worker::BackendEvent) + Send + Sync> = {
                let events = events.clone();
                Arc::new(move |ev| events.lock().unwrap().push(ev))
            };
            let emit_srv: Arc<dyn Fn(pp_protocol::types::ServerEvent) + Send + Sync> = {
                let emit = emit.clone();
                Arc::new(move |sev| emit(crate::worker::BackendEvent::Server(sev)))
            };
            crate::worker::dispatch::execute_command(
                client,
                Some("conn-t134".into()),
                1,
                Arc::new(Mutex::new(HashMap::new())),
                cmd,
                &emit,
                &emit_srv,
            )
            .await;
            let _ = server.await;
            let captured_events = events.lock().unwrap().clone();
            let captured_body = req_body.lock().unwrap().clone();
            (captured_events, captured_body)
        })
    }

    #[inline(never)]
    fn t134_x297_quoted_send_failure_and_retry() {
        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        rt.update(|s, _| {
            s.ask_pip_about("failing passage", Some(SESSION_ID));
            s.pip_edit.replace_text("why did this fail?");
        });
        settle(&mut rt, 2.0);
        assert!(
            has_key(&rt, "pip-quote-strip"),
            "quote strip must be visible before send"
        );

        rt.click("pip-ask-btn");
        settle(&mut rt, 2.5);
        assert!(rt.state.pip_edit.text.is_empty());
        assert!(rt.state.pip_quote.is_none());
        assert!(!has_key(&rt, "pip-quote-strip"));

        let cmds = drain(&mut rx);
        assert_eq!(cmds.len(), 1, "one send command must be emitted: {cmds:?}");
        let (events, first_body) = t134_run_pip_cmd(
            cmds.into_iter().next().unwrap(),
            "500 Internal Server Error",
            r#"{"error":"PiP is overloaded"}"#,
        );
        rt.update(|s, _| {
            for ev in events {
                s.take_backend_event(ev);
            }
        });
        settle(&mut rt, 3.0);

        assert_eq!(
            rt.state.pip_edit.text, "why did this fail?",
            "X-297: failed PiP send must give the typed words back to PiP's box"
        );
        assert_eq!(
            rt.state.pip_quote.as_deref(),
            Some(&crate::app_state::PipQuote {
                text: "failing passage".to_string(),
                session: Some(SESSION_ID),
            }),
            "X-297: failed PiP send must give the quote and its source session back"
        );
        assert!(
            has_key(&rt, "pip-quote-strip"),
            "X-297: quote strip must reappear when the failed send gives the quote back"
        );
        assert_no_horizontal_overflow(
            &rt,
            "pip-inspector",
            "pip inspector after failed send restores quote strip",
        );
        let err_notices: Vec<&str> = rt
            .state
            .app
            .notices
            .iter()
            .filter(|n| n.level == "error")
            .map(|n| n.message.as_str())
            .collect();
        assert_eq!(
            err_notices.len(),
            1,
            "X-297: failed PiP send must show one error notice (no duplicate ActionError): {err_notices:?}"
        );
        assert!(
            err_notices[0].contains("PiP is overloaded"),
            "error notice must explain why the send failed: {:?}",
            err_notices[0]
        );

        // Retrying the restored send succeeds, keeps the box empty, and reuses requestId.
        rt.click("pip-ask-btn");
        settle(&mut rt, 3.5);
        let retry_cmds = drain(&mut rx);
        assert_eq!(retry_cmds.len(), 1);
        let (ok_events, retry_body) = t134_run_pip_cmd(
            retry_cmds.into_iter().next().unwrap(),
            "200 OK",
            r#"{"submissionId":1,"requestId":"ok"}"#,
        );
        rt.update(|s, _| {
            for ev in ok_events {
                s.take_backend_event(ev);
            }
        });
        settle(&mut rt, 4.0);
        assert!(rt.state.pip_edit.text.is_empty());
        assert!(rt.state.pip_quote.is_none());
        let first_json: serde_json::Value =
            serde_json::from_str(&first_body).expect("first submit body JSON");
        let retry_json: serde_json::Value =
            serde_json::from_str(&retry_body).expect("retry submit body JSON");
        assert_eq!(
            first_json.get("requestId"),
            retry_json.get("requestId"),
            "retrying the same failed PiP send should reuse its requestId"
        );
        assert_eq!(
            retry_json.pointer("/about/session").and_then(|v| v.as_u64()),
            Some(SESSION_ID),
            "retried PiP send must still include the restored quote's source session"
        );
    }

    #[inline(never)]
    fn t134_x297_plain_send_failure_and_concurrent_typing() {
        let (mut st, mut rx) = pip_state();
        st.pip_edit.replace_text("plain pip question");
        super::submit_pip_prompt(&mut st);
        assert!(st.pip_edit.text.is_empty());

        // User starts typing a second note while the first send is in flight.
        st.pip_edit.replace_text("typed while sending");

        let cmds = drain(&mut rx);
        assert_eq!(cmds.len(), 1, "one send command must be emitted");
        let (events, _) = t134_run_pip_cmd(
            cmds.into_iter().next().unwrap(),
            "500 Internal Server Error",
            r#"{"error":"Server busy"}"#,
        );
        for ev in events {
            st.take_backend_event(ev);
        }
        assert_eq!(
            st.pip_edit.text, "plain pip question\n\ntyped while sending",
            "X-297: failed plain PiP send must give words back above anything typed since"
        );
        assert!(st.pip_quote.is_none());
    }

    #[inline(never)]
    fn t134_x297_failure_preserves_newer_quote_and_respects_scope_change() {
        let (mut st, mut rx) = pip_state();
        st.ask_pip_about("first passage", Some(SESSION_ID));
        st.pip_edit.replace_text("first question");
        super::submit_pip_prompt(&mut st);
        let cmds = drain(&mut rx);
        assert_eq!(cmds.len(), 1);

        // Another quote took its place meanwhile: giveBackQuote must not overwrite it.
        st.ask_pip_about("newer passage", Some(102));
        let (events, _) = t134_run_pip_cmd(
            cmds.into_iter().next().unwrap(),
            "500 Internal Server Error",
            r#"{"error":"Temporary failure"}"#,
        );
        for ev in events {
            st.take_backend_event(ev);
        }
        assert_eq!(
            st.pip_quote.as_deref(),
            Some(&crate::app_state::PipQuote {
                text: "newer passage".to_string(),
                session: Some(102),
            }),
            "a newer quote placed during send must not be clobbered by a failed older send"
        );
        assert_eq!(st.pip_edit.text, "first question");

        // Scope change while a send is in flight: late failure must not leak words or quote.
        super::submit_pip_prompt(&mut st);
        let cmds2 = drain(&mut rx);
        assert_eq!(cmds2.len(), 1);
        st.forget_server_scope();
        let (late_events, _) = t134_run_pip_cmd(
            cmds2.into_iter().next().unwrap(),
            "500 Internal Server Error",
            r#"{"error":"Old server failed"}"#,
        );
        for ev in late_events {
            st.take_backend_event(ev);
        }
        assert!(
            st.pip_edit.text.is_empty(),
            "late failure after scope change must not leak old words into PiP's box"
        );
        assert!(
            st.pip_quote.is_none(),
            "late failure after scope change must not leak old quote into PiP's strip"
        );
    }

    #[test]
    fn t134_x297_failed_pip_send_gives_back_words_and_quote() {
        t134_x297_quoted_send_failure_and_retry();
        t134_x297_plain_send_failure_and_concurrent_typing();
        t134_x297_failure_preserves_newer_quote_and_respects_scope_change();
    }

    #[inline(never)]
    fn t140_x312_refuses_compact_with_quote_when_ready() {
        let (mut st, mut rx) = pip_state();
        drain(&mut rx);
        st.ask_pip_about("important passage", Some(SESSION_ID));
        st.pip_edit.replace_text("/compact focus on errors");
        let expected_quote = crate::app_state::PipQuote {
            text: "important passage".to_string(),
            session: Some(SESSION_ID),
        };

        super::submit_pip_prompt(&mut st);
        let cmds = drain(&mut rx);
        assert!(
            cmds.is_empty(),
            "T-140 X-312: /compact with a PiP quote must not dispatch any command, got {cmds:?}"
        );
        assert_eq!(
            st.pip_edit.text, "/compact focus on errors",
            "T-140 X-312: refused /compact must keep the words in PiP's box"
        );
        assert_eq!(
            st.pip_quote.as_deref(),
            Some(&expected_quote),
            "T-140 X-312: refused /compact must keep the PiP quote"
        );
        let notice = st
            .app
            .notices
            .last()
            .expect("T-140 X-312: refusing /compact with a quote must push an info notice");
        assert_eq!(notice.level, "info");
        assert_eq!(
            notice.message,
            "A quote cannot go with a command. Remove the quote to run it."
        );

        // Bare `/compact` is refused the same way.
        st.app.notices.clear();
        st.pip_edit.replace_text("/compact");
        super::submit_pip_prompt(&mut st);
        assert!(
            drain(&mut rx).is_empty(),
            "T-140 X-312: bare /compact with a PiP quote must not dispatch any command"
        );
        assert_eq!(st.pip_edit.text, "/compact");
        assert_eq!(st.pip_quote.as_deref(), Some(&expected_quote));
        let notice = st
            .app
            .notices
            .last()
            .expect("T-140 X-312: bare /compact with a quote must push an info notice");
        assert_eq!(notice.level, "info");
        assert_eq!(
            notice.message,
            "A quote cannot go with a command. Remove the quote to run it."
        );

        // Removing the quote lets `/compact` run.
        st.pip_quote = None;
        super::submit_pip_prompt(&mut st);
        let cmds = drain(&mut rx);
        assert!(
            st.pip_edit.text.is_empty(),
            "T-140 X-312: /compact without a quote should clear PiP's box"
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Compact(id)) if *id == PIP_ID)),
            "T-140 X-312: /compact without a quote should dispatch Compact, got {cmds:?}"
        );
    }

    #[inline(never)]
    fn t140_x312_refuses_compact_with_quote_when_offline() {
        let (mut st, mut rx) = pip_state();
        drain(&mut rx);
        st.app.pip_status = None;
        st.app.pip_room = None;
        st.ask_pip_about("offline passage", Some(SESSION_ID));
        st.pip_edit.replace_text("/compact");

        super::submit_pip_prompt(&mut st);
        let cmds = drain(&mut rx);
        assert!(
            cmds.is_empty(),
            "T-140 X-312: offline /compact with a quote must refuse before TogglePip, got {cmds:?}"
        );
        assert_eq!(st.pip_edit.text, "/compact");
        assert!(st.pip_quote.is_some());
        let notice = st
            .app
            .notices
            .last()
            .expect("T-140 X-312: offline /compact with quote must push info notice");
        assert_eq!(notice.level, "info");
        assert_eq!(
            notice.message,
            "A quote cannot go with a command. Remove the quote to run it."
        );
    }

    #[test]
    fn t140_x312_pip_command_with_quote_is_refused() {
        t140_x312_refuses_compact_with_quote_when_ready();
        t140_x312_refuses_compact_with_quote_when_offline();
    }

    #[test]
    fn t140_pip_start_btn_24pt() {
        let (mut st, mut rx) = pip_state();
        st.app.pip_status = None;
        st.app.pip_room = None;
        st.app.inspector = InspectorTab::Pip;
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        let btn = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("pip-start-btn"))
            .expect("T-140: offline PiP panel must render pip-start-btn");
        assert_eq!(btn.role, "button", "T-140: pip-start-btn must be a button");
        assert!(btn.focusable, "T-140: pip-start-btn must be focusable");
        assert!(
            btn.target[2] >= 24.0 && btn.target[3] >= 24.0,
            "T-140: pip-start-btn hit target must be at least 24x24 pt, got {:.1}x{:.1}",
            btn.target[2],
            btn.target[3]
        );
        let small_issue = rt.a11y_audit().into_iter().find(|i| {
            i.rule == rune::A11yAuditRule::SmallTarget && i.key.as_deref() == Some("pip-start-btn")
        });
        assert!(
            small_issue.is_none(),
            "T-140: pip-start-btn must not trigger SmallTarget audit: {small_issue:?}"
        );
        assert_no_horizontal_overflow(&rt, "pip-inspector", "T-140 pip-start-btn offline");

        rt.click("pip-start-btn");
        settle(&mut rt, 3.0);
        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(true)))),
            "T-140: clicking pip-start-btn must dispatch TogglePip(true), got {cmds:?}"
        );
    }
    #[test]
    fn floating_pip_drop_paste_and_entry_image_stay_in_pip() {
        use rune::{ClipboardContent, ClipboardImage};
        let (mut st, mut rx) = pip_state();
        st.app.inspector = InspectorTab::None;
        st.app.pip_mode = pp_state::PipMode::Floating;
        st.app.pip_room.as_mut().unwrap().entries.insert(
            1,
            ClientEntry::User {
                id: 1,
                text: "Look at this".into(),
                images: 1,
                from: None,
                files: None,
                at: None,
                presentation: None,
            },
        );
        let mut rt = run(st, VIEW);
        drain(&mut rx);
        rt.update(|s, _| s.toggle_pip());
        settle(&mut rt, 1.0);
        assert!(has_key(&rt, "pip-eimg-ph-1-0"));
        assert_eq!(
            drain(&mut rx)
                .iter()
                .filter(|cmd| matches!(
                    cmd,
                    BackendCommand::FetchEntryImage {
                        conv_id: PIP_ID,
                        entry_id: 1,
                        index: 0
                    }
                ))
                .count(),
            1
        );
        let image = ClipboardImage::from_rgba(1, 1, &[255, 0, 0, 255]).unwrap();
        let png = image.png().to_vec();
        let key = format!("entry:{PIP_ID}:1:0");
        rt.update(|s, _| s.cache_image_bytes(key.clone(), png.clone()));
        rt.state.decoded_images[&key].wait().unwrap();
        settle(&mut rt, 1.5);
        assert!(has_key(&rt, "pip-eimg-1-0"));
        rt.click("pip-input-slot");
        rt.paste_content(ClipboardContent::new("PiP draft"));
        rt.frame(0.25);
        assert_eq!(rt.state.pip_edit.text, "PiP draft");
        rt.paste_content(ClipboardContent::new("").with_image(image));
        rt.paste_content(ClipboardContent::new("").with_files(vec!["/tmp/pip-paste.txt".into()]));
        settle(&mut rt, 2.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("pip-composer"))
            .unwrap()
            .rect;
        rt.drop_files(
            vec!["/tmp/pip-drop.txt".into()],
            Some((x + w / 2.0, y + h / 2.0)),
        );
        settle(&mut rt, 2.5);
        let paths = drain(&mut rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::UploadAttachment { conv_id, path, .. } => {
                    assert_eq!(conv_id, PIP_ID);
                    Some(path)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(paths.len(), 3, "{paths:?}");
        assert_eq!(std::fs::read(&paths[0]).unwrap(), png);
        let _ = std::fs::remove_file(&paths[0]);
        assert!(paths[1].ends_with("pip-paste.txt") && paths[2].ends_with("pip-drop.txt"));
        assert!(rt.state.pending_attachments.of(SESSION_ID).is_empty());
        assert!(rt.state.composer_edit.text.is_empty());
        assert_eq!(rt.state.pip_edit.text, "PiP draft");
        assert_no_horizontal_overflow(&rt, "pip-inspector", "floating PiP image and uploads");
    }

    #[test]
    fn p213_pip_attach_chips_send_and_restore_on_failure() {
        use std::path::PathBuf;

        use pp_protocol::types::UploadedAttachment;

        use crate::worker::BackendEvent;

        let (st, mut rx) = pip_state();
        let mut rt = run(st, VIEW);
        drain(&mut rx);

        // Attach opens a multi-file dialog owned by the PiP sheet.
        rt.click("pip-attach-btn");
        settle(&mut rt, 1.0);
        assert!(
            rt.file_dialog().is_some(),
            "P-213: PiP attach must open a file dialog"
        );
        assert!(rt.file_dialog_multiple());
        rt.resolve_file_dialog_files(Some(vec![PathBuf::from("/tmp/pip-a.txt")]))
            .expect("answer file dialog");
        settle(&mut rt, 1.5);

        let cmds = drain(&mut rx);
        let upload = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::UploadAttachment {
                    conv_id,
                    local_id,
                    path,
                } if *conv_id == PIP_ID => Some((*local_id, path.clone())),
                _ => None,
            })
            .expect("P-213: attach must upload to PiP's conversation");
        assert_eq!(upload.1, PathBuf::from("/tmp/pip-a.txt"));
        let local_id = upload.0;

        // An attachment still uploading blocks the send.
        rt.update(|s, _| {
            s.pip_edit.replace_text("look at this");
        });
        settle(&mut rt, 2.0);
        rt.click("pip-ask-btn");
        settle(&mut rt, 2.5);
        let cmds = drain(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::SubmitToPip { .. })),
            "P-213: uploading attachment must block the PiP send: {cmds:?}"
        );
        assert_eq!(rt.state.pip_edit.text, "look at this");

        // Upload lands: the chip shows under PiP's feed, not the main composer's list.
        rt.update(move |s, _| {
            s.apply_backend_event(BackendEvent::AttachmentUploaded {
                conv_id: PIP_ID,
                local_id,
                result: Ok(UploadedAttachment {
                    path: "/data/uploads/pip-a.txt".into(),
                    name: "pip-a.txt".into(),
                    mime: "text/plain".into(),
                    size: 5,
                }),
                preview_bytes: None,
            });
        });
        settle(&mut rt, 3.0);
        assert!(has_key(&rt, "pip-attachments-row"));
        assert!(has_key(&rt, "pending-att-remove-1"));

        // Send carries the attachment with PiP's request.
        rt.click("pip-ask-btn");
        settle(&mut rt, 3.5);
        let cmds = drain(&mut rx);
        let (request_id, asked) = cmds
            .iter()
            .find_map(|c| match c {
                BackendCommand::SubmitToPip {
                    id,
                    text,
                    request_id,
                    attachments,
                    ..
                } if *id == PIP_ID => Some((
                    request_id.clone(),
                    (text.clone(), attachments.clone()),
                )),
                _ => None,
            })
            .expect("P-213: PiP send must use SubmitToPip");
        assert_eq!(asked.0, "look at this");
        assert_eq!(asked.1.len(), 1);
        assert_eq!(asked.1[0].path, "/data/uploads/pip-a.txt");
        assert!(
            rt.state.pending_attachments.of(PIP_ID).is_empty(),
            "P-213: sent attachment leaves the PiP chips"
        );
        assert!(!has_key(&rt, "pending-att-remove-1"));

        // A failed send gives the attachment back to PiP's chips.
        rt.update(move |s, _| {
            s.apply_backend_event(BackendEvent::SubmitFailed {
                conv_id: PIP_ID,
                request_id,
                error: "network".into(),
            });
        });
        settle(&mut rt, 4.0);
        let restored = rt.state.pending_attachments.of(PIP_ID);
        assert_eq!(restored.len(), 1, "P-213: failed send restores attachments");
        assert_eq!(
            restored[0].uploaded.as_ref().map(|u| u.path.as_str()),
            Some("/data/uploads/pip-a.txt")
        );
        assert!(has_key(&rt, "pending-att-remove-1"));
    }

    #[test]
    fn alpha7_floating_pip_geometry_clamps_small_viewport_without_overwriting_saved() {
        let wide = compute_floating_pip_rect(1280.0, 800.0, 0.0, None, None);
        assert!(!wide.narrow);
        assert_eq!(wide.width, PIP_DEFAULT_W);
        assert_eq!(wide.height, PIP_DEFAULT_H);
        assert_eq!(wide.left, 1280.0 - PIP_EDGE_MARGIN - PIP_DEFAULT_W);
        assert_eq!(wide.top, 800.0 - PIP_EDGE_MARGIN - PIP_DEFAULT_H);

        // Saved size + drag offset respected on wide viewport.
        let custom = compute_floating_pip_rect(
            1440.0,
            900.0,
            28.0,
            Some((620.0, 680.0)),
            Some((-120.0, -40.0)),
        );
        assert!(!custom.narrow);
        assert_eq!(custom.width, 620.0);
        assert_eq!(custom.height, 680.0);
        assert_eq!(custom.left, custom.base_left - 120.0);
        assert_eq!(custom.top, custom.base_top - 40.0);
        assert!(custom.top >= 28.0 + PIP_EDGE_MARGIN);

        // Oversized saved dimensions & out-of-bounds offset clamp strictly inside a smaller window.
        let compact = compute_floating_pip_rect(
            760.0,
            520.0,
            28.0,
            Some((780.0, 800.0)),
            Some((-2000.0, -2000.0)),
        );
        assert!(!compact.narrow);
        assert!(compact.width <= 760.0 - 2.0 * PIP_EDGE_MARGIN);
        assert!(compact.height <= 520.0 - 28.0 - 2.0 * PIP_EDGE_MARGIN);
        assert_eq!(compact.left, PIP_EDGE_MARGIN);
        assert_eq!(compact.top, 28.0 + PIP_EDGE_MARGIN);

        // Narrow viewport (< 700 pt) switches to bottom-anchored sheet.
        let narrow = compute_floating_pip_rect(
            600.0,
            720.0,
            0.0,
            Some((620.0, 680.0)),
            Some((-100.0, -80.0)),
        );
        assert!(narrow.narrow);
        assert!(narrow.width <= 600.0 - 16.0);
        assert!(narrow.left >= 8.0);
        assert!(narrow.top + narrow.height <= 720.0);

        // Short viewport (< 420 pt) also uses narrow bottom sheet layout.
        let short = compute_floating_pip_rect(1280.0, 380.0, 0.0, None, None);
        assert!(short.narrow);
        assert!(short.top + short.height <= 380.0);
    }

    #[test]
    fn alpha7_floating_pip_open_drag_resize_close_dock_and_a11y() {
        let (mut st, mut rx) = pip_state();
        st.app.inspector = InspectorTab::None;
        st.app.pip_mode = pp_state::PipMode::Floating;

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        settle(&mut rt, 0.25);
        drain(&mut rx);

        // Open floating PiP via toggle_pip (same path as Alt+A, rail button, /pip).
        rt.update(|s, _| s.toggle_pip());
        settle(&mut rt, 1.0);
        assert!(rt.state.pip_float.open);
        assert!(rt.state.is_pip_shown());
        assert_eq!(rt.state.app.inspector, InspectorTab::None);
        assert!(has_key(&rt, "pip-floating-panel"));
        assert!(!has_key(&rt, "pip-float-scrim"), "wide floating PiP has no modal scrim");
        assert!(has_key(&rt, "pip-dock-btn"));
        assert!(has_key(&rt, "pip-close-btn"));
        assert!(has_key(&rt, "pip-float-resize-left"));
        assert!(has_key(&rt, "pip-float-resize-top"));
        assert!(has_key(&rt, "pip-float-resize-corner"));

        let cmds = drain(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(true)))),
            "opening floating PiP must dispatch TogglePip(true): {cmds:?}"
        );

        // Verify dialog role, label, no horizontal overflow, and zero a11y audit issues on PiP controls.
        let dialog = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("pip-floating-panel"))
            .expect("floating PiP panel element");
        assert_eq!(dialog.role, "dialog");
        assert_eq!(dialog.label.as_deref(), Some("PiP, your assistant"));
        assert_no_horizontal_overflow(&rt, "pip-floating-panel", "floating PiP panel");
        let pip_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("pip-"))
            })
            .collect();
        assert!(
            pip_a11y.is_empty(),
            "floating PiP must have zero a11y audit issues, got {pip_a11y:#?}"
        );

        // Exercise resize + move drag helpers (including cancelled drag restoring origin) and persistence.
        let layout = compute_floating_pip_rect(1280.0, 800.0, 0.0, None, None);
        rt.update(|s, _| {
            apply_pip_resize_drag(s, rune::Phase::Down, false, 0.0, 0.0, layout);
            apply_pip_resize_drag(s, rune::Phase::Move, false, 120.0, 80.0, layout);
            apply_pip_resize_drag(s, rune::Phase::Up, false, 120.0, 80.0, layout);
        });
        assert_eq!(
            rt.state.pip_float.size,
            Some((PIP_DEFAULT_W + 120.0, PIP_DEFAULT_H + 80.0))
        );
        // Cancelled resize restores prior size.
        let layout2 = compute_floating_pip_rect(1280.0, 800.0, 0.0, rt.state.pip_float.size, None);
        rt.update(|s, _| {
            apply_pip_resize_drag(s, rune::Phase::Down, false, 0.0, 0.0, layout2);
            apply_pip_resize_drag(s, rune::Phase::Move, false, -100.0, -50.0, layout2);
            apply_pip_resize_drag(s, rune::Phase::Up, true, -100.0, -50.0, layout2);
        });
        assert_eq!(
            rt.state.pip_float.size,
            Some((PIP_DEFAULT_W + 120.0, PIP_DEFAULT_H + 80.0))
        );

        // Move drag updates offset and persists into LocalPrefs.
        rt.update(|s, _| {
            apply_pip_move_drag(s, rune::Phase::Down, false, 0.0, 0.0, layout2);
            apply_pip_move_drag(s, rune::Phase::Move, false, -60.0, -30.0, layout2);
            apply_pip_move_drag(s, rune::Phase::Up, false, -60.0, -30.0, layout2);
        });
        assert_eq!(rt.state.pip_float.offset, Some((-60.0, -30.0)));
        let saved = rt.state.to_local_prefs();
        assert_eq!(
            saved.pip_floating_size,
            Some((PIP_DEFAULT_W + 120.0, PIP_DEFAULT_H + 80.0))
        );
        assert_eq!(saved.pip_floating_offset, Some((-60.0, -30.0)));

        // Dock into inspector -> closes floating overlay and opens InspectorTab::Pip.
        rt.click("pip-dock-btn");
        settle(&mut rt, 1.8);
        assert!(!rt.state.pip_float.open);
        assert_eq!(rt.state.app.inspector, InspectorTab::Pip);
        assert!(!has_key(&rt, "pip-floating-panel"));
        assert!(has_key(&rt, "pip-float-btn"));

        // Float back out from docked inspector -> closes InspectorTab::Pip and opens floating panel.
        rt.click("pip-float-btn");
        settle(&mut rt, 2.5);
        assert!(rt.state.pip_float.open);
        assert_eq!(rt.state.app.inspector, InspectorTab::None);
        assert!(has_key(&rt, "pip-floating-panel"));

        // Close button closes floating PiP and sends TogglePip(false).
        drain(&mut rx);
        rt.click("pip-close-btn");
        settle(&mut rt, 3.2);
        assert!(!rt.state.pip_float.open);
        assert!(!rt.state.is_pip_shown());
        assert!(!has_key(&rt, "pip-floating-panel"));
        assert!(rt.state.pip_float.return_focus_wanted);
        let close_cmds = drain(&mut rx);
        assert!(
            close_cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(false)))),
            "closing floating PiP must dispatch TogglePip(false): {close_cmds:?}"
        );
    }

    #[test]
    fn alpha7_floating_pip_narrow_viewport_scrim_and_reduced_motion_zero_wakes() {
        let (mut st, _rx) = pip_state();
        st.app.inspector = InspectorTab::None;
        st.app.motion = pp_state::MotionPref::Reduced;
        st.pip_float.size = Some((640.0, 700.0));
        st.open_pip_floating();

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (600.0, 720.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(0.016);
        assert!(
            rt.next_wake().is_none(),
            "Reduced motion floating PiP must land immediately with zero wakes"
        );
        assert!(has_key(&rt, "pip-float-scrim"));
        assert!(has_key(&rt, "pip-floating-panel"));
        assert_no_horizontal_overflow(&rt, "pip-floating-panel", "narrow floating PiP sheet");
        assert_eq!(
            rt.state.pip_float.size,
            Some((640.0, 700.0)),
            "narrow viewport clamping must never overwrite remembered floating PiP size"
        );

        let pip_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("pip-"))
            })
            .collect();
        assert!(
            pip_a11y.is_empty(),
            "narrow floating PiP must have zero a11y audit issues, got {pip_a11y:#?}"
        );

        // Clicking the exposed backdrop scrim above the bottom sheet closes narrow floating PiP.
        let panel_rect = crate::text_flow::check::rect_of(&rt, "pip-floating-panel");
        assert!(
            panel_rect[1] > 24.0,
            "narrow bottom sheet must leave visible scrim above it, got top={}",
            panel_rect[1]
        );
        rt.pointer_down(300.0, panel_rect[1] * 0.5);
        rt.pointer_up(300.0, panel_rect[1] * 0.5);
        rt.frame(0.05);
        assert!(!rt.state.pip_float.open);
        assert!(!has_key(&rt, "pip-floating-panel"));
    }

    #[test]
    fn alpha9_pip_board_model_and_thinking_do_not_change_regular_defaults() {
        let (mut st, mut rx) = pip_state();
        st.execute_slash_command("/think high");
        assert!(drain(&mut rx).iter().any(|c| matches!(
            c,
            BackendCommand::App(AppAction::Configure { id: SESSION_ID, .. })
        )));
        st.open_pip_board(false);
        st.app.pip_room = None;
        st.app.pip_status = None;
        st.execute_slash_command("/think high");
        st.execute_slash_command("/model gpt-5.4");
        let cmds = drain(&mut rx);
        assert!(cmds.iter().any(|c| matches!(c,
            BackendCommand::App(AppAction::ConfigurePip { id: PIP_ID, thinking_level: Some(level), .. }) if level == "high")));
        assert!(cmds.iter().any(|c| matches!(c,
            BackendCommand::App(AppAction::ConfigurePip { id: PIP_ID, model: Some(m), .. }) if m.model_id == "gpt-5.4")));
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::Configure { .. })))
        );
    }

    #[test]
    fn alpha9_pip_slash_waits_once_and_restores_in_both_placements() {
        for mode in [pp_state::PipMode::Board, pp_state::PipMode::Floating] {
            let (mut st, mut rx) = pip_state();
            st.app.inspector = InspectorTab::None;
            st.app.pip_mode = mode;
            st.app.pip_room = None;
            let status = st.app.pip_status.take().unwrap();
            st.pip_edit.replace_text("draft");
            st.composer_edit.replace_text("/pip how now?");
            st.submit_composer();
            let cmds = drain(&mut rx);
            assert!(
                cmds.iter()
                    .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(true))))
            );
            assert!(
                !cmds
                    .iter()
                    .any(|c| matches!(c, BackendCommand::SubmitToPip { .. }))
            );
            for _ in 0..2 {
                st.apply_backend_event(BackendEvent::Server(
                    pp_protocol::types::ServerEvent::PipUpdated(Some(status.clone())),
                ));
            }
            assert!(st.execute_slash_command("/pip"));
            assert!(st.is_pip_shown());
            let sends: Vec<_> = drain(&mut rx)
                .into_iter()
                .filter_map(|c| match c {
                    BackendCommand::SubmitToPip {
                        id,
                        text,
                        request_id,
                        about,
                        attachments,
                        ..
                    } => {
                        assert_eq!(id, PIP_ID);
                        assert_eq!(text, "how now?");
                        assert!(about.is_none() && attachments.is_empty());
                        Some(request_id)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(sends.len(), 1);
            st.submit_failed(PIP_ID, &sends[0], "offline");
            let words = if mode == pp_state::PipMode::Board {
                &st.composer_edit.text
            } else {
                &st.pip_edit.text
            };
            assert_eq!(words, "how now?\n\ndraft");
            assert!(st.draft_for(SESSION_ID).is_empty());
        }
    }

    #[test]
    fn alpha9_pip_failed_open_never_sends_on_late_status() {
        let (mut st, mut rx) = pip_state();
        st.app.pip_room = None;
        let status = st.app.pip_status.take();
        st.pip_edit.replace_text("draft");
        st.execute_slash_command("/pip question");
        st.apply_backend_event(BackendEvent::PipOpenFailed);
        st.apply_backend_event(BackendEvent::Server(
            pp_protocol::types::ServerEvent::PipUpdated(status),
        ));
        assert_eq!(st.pip_edit.text, "draft\n\nquestion");
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::SubmitToPip { .. }))
        );
    }

    #[test]
    fn alpha9_pip_draft_and_passage_follow_board_and_failure() {
        let (mut st, mut rx) = pip_state();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: "http://localhost".into(),
        };
        st.app.inspector = InspectorTab::None;
        st.app.pip_mode = pp_state::PipMode::Board;
        st.pip_edit.replace_text("keep this");
        st.composer_edit.replace_text("/pip");
        st.submit_composer();
        assert_eq!(st.composer_edit.text, "keep this");
        st.ask_pip_about("passage", Some(SESSION_ID));
        st.set_pip_mode(pp_state::PipMode::Floating);
        assert_eq!(st.pip_edit.text, "keep this");
        assert!(st.composer_edit.text.is_empty());
        st.set_pip_mode(pp_state::PipMode::Board);
        st.submit_composer();
        let request = drain(&mut rx)
            .into_iter()
            .find_map(|cmd| match cmd {
                BackendCommand::SubmitToPip {
                    id: PIP_ID,
                    text,
                    request_id,
                    about: Some(SESSION_ID),
                    ..
                } => {
                    assert!(text.contains("passage") && text.contains("keep this"));
                    Some(request_id)
                }
                _ => None,
            })
            .unwrap();
        st.set_pip_mode(pp_state::PipMode::Floating);
        st.submit_failed(PIP_ID, &request, "offline");
        assert_eq!(st.pip_edit.text, "keep this");
        assert_eq!(st.pip_quote.as_ref().unwrap().text, "passage");
    }

    #[test]
    fn alpha7_pip_board_mode_open_return_pending_id_and_live_mode_switch() {
        let (mut st, mut rx) = pip_state();
        st.app.inspector = InspectorTab::None;
        st.app.active_session = Some(101);
        st.app.pip_mode = pp_state::PipMode::Board;
        drain(&mut rx);

        // 1. Opening PiP in Board mode opens PiP's conversation in the main pane and remembers 101.
        st.toggle_pip();
        assert!(st.is_pip_board_open());
        assert_eq!(st.app.active_session, Some(PIP_ID));
        assert!(!st.pip_float.open);

        // 2. Closing PiP in Board mode returns to the prior session (101).
        st.toggle_pip();
        assert!(!st.is_pip_board_open());
        assert_eq!(st.app.active_session, Some(101));

        // 3. Pending PiP id: when pip_status and pip_room are not known yet, Board mode asks the
        // server via TogglePip(true) and completes opening as soon as PipUpdated arrives.
        st.app.pip_status = None;
        st.app.pip_room = None;
        st.app.rooms.remove(&PIP_ID);
        drain(&mut rx);
        st.open_pip();
        assert!(st.pip_float.pending_board_open);
        assert!(
            drain(&mut rx)
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::TogglePip(true))))
        );
        st.apply_backend_event(BackendEvent::Server(pp_protocol::types::ServerEvent::PipUpdated(
            Some(PipStatus {
                id: PIP_ID,
                busy: false,
                ended_at: None,
            }),
        )));
        assert!(!st.pip_float.pending_board_open);
        assert!(st.is_pip_board_open());
        assert_eq!(st.app.active_session, Some(PIP_ID));

        // 4. Live mode switch from Appearance: Board -> Floating closes Board (restoring 101) and
        // opens the floating PiP window.
        st.app.active_modal = Some(pp_state::ActiveModal::Appearance);
        st.set_pip_mode(pp_state::PipMode::Floating);
        assert_eq!(st.app.pip_mode, pp_state::PipMode::Floating);
        assert!(st.pip_float.open);
        assert!(!st.is_pip_board_open());
        assert_eq!(st.app.active_session, Some(101));

        // 5. Live mode switch Floating -> Board moves floating PiP into Board while keeping the
        // Appearance modal open (`web/pip.js` `openBoard(true)`).
        st.set_pip_mode(pp_state::PipMode::Board);
        assert_eq!(st.app.pip_mode, pp_state::PipMode::Board);
        assert!(!st.pip_float.open);
        assert!(st.is_pip_board_open());
        assert_eq!(st.app.active_session, Some(PIP_ID));
        assert_eq!(
            st.app.active_modal,
            Some(pp_state::ActiveModal::Appearance),
            "switching Floating -> Board from Appearance must keep the Appearance modal open"
        );

        // 6. Topbar Close PiP (`×`) button renders while PiP Board is open, passes a11y, and
        // closes Board back to the prior session (`web/app.js` `core:pip-close`).
        st.app.active_modal = None;
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        settle(&mut rt, 0.5);
        let close_key = format!("topbar-pip-close-{PIP_ID}");
        assert!(
            has_key(&rt, &close_key),
            "PiP Board topbar must render Close PiP button `{close_key}`"
        );
        let close_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(close_key.as_str()))
            .expect("topbar Close PiP element");
        assert_eq!(close_el.role, "button");
        assert_eq!(
            close_el
                .accessible_name
                .as_deref()
                .or(close_el.label.as_deref()),
            Some("Close PiP")
        );
        rt.click(&close_key);
        settle(&mut rt, 1.2);
        assert!(!rt.state.is_pip_board_open());
        assert_eq!(
            rt.state.app.active_session,
            Some(101),
            "clicking topbar Close PiP must restore the previous session"
        );
    }
}

