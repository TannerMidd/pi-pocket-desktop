use std::collections::HashMap;

use pp_protocol::types::{ConversationId, SurfaceView};
use pp_state::AppAction;
use pp_state::surfaces_expr::{
    SurfaceScope, compute_scope, eval_expr, format_bytes, read_path, text_of,
};
use rune::{Color, Cursor, El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, mix};
use crate::ui::icons;

/// Maximum recursive layout nesting depth before stopping to guard against cycles.
const MAX_SURFACE_DEPTH: usize = 12;

/// Renders a native Pi Pocket Interactive Surface card inline in the transcript.
///
/// Overlays optimistic pending mutations from `s.surface_pending` via `compute_scope`
/// so checkboxes, pickers, text edits, and computed totals update instantaneously.
pub fn render_surface_card(
    s: &DesktopState,
    conv_id: ConversationId,
    surface: &SurfaceView,
    pane_key: &str,
    k: &Kit,
) -> El {
    let t = k.ext::<PocketTokens>();
    let (effective_data, computed) = compute_scope(surface, s.surface_pending.get(&surface.id));
    let scope = SurfaceScope {
        data: &effective_data,
        computed,
        row: None,
    };

    let ctx = SurfaceRenderCtx {
        state: s,
        conv_id,
        surface,
        scope: &scope,
        pane_key,
        k,
        t: &t,
    };

    let is_open = surface.status == "open";
    let border_color = if is_open && surface.waiting {
        t.brand.alpha(0.55)
    } else {
        t.hair_strong
    };

    let accent_strip = match surface.status.as_str() {
        "open" if surface.waiting => t.brand,
        "open" => t.link,
        "done" => t.ok.alpha(0.75),
        "expired" => t.warn.alpha(0.75),
        _ => t.hair_strong,
    };

    let header = render_surface_header(surface, pane_key, k, &t);

    let body_content = if !surface.root.is_empty() && surface.components.contains_key(&surface.root)
    {
        render_node(&ctx, &surface.root, 0)
    } else {
        col().w_full().min_w(0.0).child(
            text("Empty interactive surface")
                .font(k.ty.small)
                .color(t.muted)
                .wrap(),
        )
    };

    let body = col()
        .key(format!("{pane_key}-surf-{}-body", surface.id))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(10.0)
        .child(body_content);

    let mut card_col = col()
        .key(format!("{pane_key}-surf-{}-inner", surface.id))
        .grow(1.0)
        .min_w(0.0)
        .child(header)
        .child(body);

    if let Some(err) = s.surface_error.get(&surface.id) {
        card_col = card_col.child(
            row()
                .key(format!("{pane_key}-surf-{}-error", surface.id))
                .role("alert")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(9.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(
                    text(err.as_str())
                        .font(k.ty.small)
                        .color(t.err)
                        .wrap(),
                ),
        );
    }

    if let Some(footer_el) = render_surface_footer(surface, pane_key, k, &t) {
        card_col = card_col.child(footer_el);
    }

    let card_title = if surface.title.trim().is_empty() {
        "Interactive Card"
    } else {
        surface.title.trim()
    };
    row()
        .key(format!("{pane_key}-surf-{}", surface.id))
        .role("group")
        .label(format!("Pi's card: {card_title}"))
        .w_full()
        .min_w(0.0)
        .items_stretch()
        .fill(t.card)
        .radius(t.r_card)
        .border(1.0, border_color)
        .clip_rounded(t.r_card)
        .child(
            el().key(format!("{pane_key}-surf-{}-accent", surface.id))
                .w(3.0)
                .fill(accent_strip),
        )
        .child(card_col)
}

struct SurfaceRenderCtx<'a> {
    state: &'a DesktopState,
    conv_id: ConversationId,
    surface: &'a SurfaceView,
    scope: &'a SurfaceScope<'a>,
    pane_key: &'a str,
    k: &'a Kit,
    t: &'a PocketTokens,
}

impl<'a> SurfaceRenderCtx<'a> {
    fn key(&self, comp_id: &str, suffix: &str) -> String {
        if suffix.is_empty() {
            format!("{}-surf-{}-{comp_id}", self.pane_key, self.surface.id)
        } else {
            format!(
                "{}-surf-{}-{comp_id}-{suffix}",
                self.pane_key, self.surface.id
            )
        }
    }

    /// Whether this person may use a control now, and the reason when the role is why not.
    /// The `disabled` expression of the component turns it off too, but with no reason.
    fn control(&self, comp_id: &str, comp: &Value) -> ControlState {
        if !crate::ui::server_compat::server_feature_available(
            self.state,
            crate::ui::server_compat::ServerFeature::Surfaces,
        ) {
            return ControlState {
                enabled: false,
                why: crate::ui::server_compat::feature_needs_version(
                    crate::ui::server_compat::ServerFeature::Surfaces,
                ),
            };
        }
        let mut state = control_state(self.surface, comp_id);
        if state.enabled
            && let Some(disabled_expr) = comp.get("disabled")
            && is_truthy(&eval_expr(disabled_expr, self.scope))
        {
            state.enabled = false;
        }
        state
    }

    /// Whether a request for `key` on this surface is on its way (P-112).
    fn busy(&self, key: &str) -> bool {
        self.state.surface_is_busy(&self.surface.id, key)
    }

    /// The visible line that says why a control is off, or nothing.
    fn why_line(&self, comp_id: &str, why: &str) -> Option<El> {
        (!why.is_empty()).then(|| {
            row()
                .key(self.key(comp_id, "why"))
                .fluid()
                .gap(5.0)
                .items_center()
                .child(icons::svg(&icons::SHIELD, 11.0, self.t.muted))
                .child(text(why).font(self.k.ty.small).color(self.t.muted).flow())
        })
    }
}

/// The state of one control for the person who looks at the card (web: `controlState` in
/// `surfaces-model.js`). The server sends `can` for this person: it holds their role.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ControlState {
    enabled: bool,
    /// Why the control is off, when the role is the reason. Empty when the card has ended (the
    /// footer says so) or when the whole card is closed to this person (the footer says it once).
    why: String,
}

fn control_state(surface: &SurfaceView, comp_id: &str) -> ControlState {
    if surface.status != "open" {
        return ControlState {
            enabled: false,
            why: String::new(),
        };
    }
    if surface.can.get(comp_id).copied() == Some(true) {
        return ControlState {
            enabled: true,
            why: String::new(),
        };
    }
    let why = if locked_for(surface).is_some() {
        String::new()
    } else {
        let own = surface
            .components
            .get(comp_id)
            .and_then(|c| c.get("who"))
            .and_then(Value::as_str);
        format!(
            "Only {} can use this",
            who_word(own.unwrap_or(&surface.who), &surface.by)
        )
    };
    ControlState {
        enabled: false,
        why,
    }
}

/// Who may use a control, as the words of "Only <who> can use this" (web: `whoWord`).
fn who_word(who: &str, by: &str) -> String {
    let by = by.trim();
    match who {
        "requester" if !by.is_empty() => format!("{by} and the owner"),
        "requester" => "the person Pi works for and the owner".to_string(),
        "steer" => "guests who can steer and the owner".to_string(),
        "anyone" => "someone else".to_string(),
        _ => "the owner".to_string(),
    }
}

/// The footer line of an open card that this person cannot use at all (web: `lockedFor`).
fn locked_for(surface: &SurfaceView) -> Option<String> {
    (surface.status == "open" && !surface.can.is_empty() && !surface.can.values().any(|&v| v))
        .then(|| format!("Only {} can use this", who_word(&surface.who, &surface.by)))
}

fn render_surface_header(surface: &SurfaceView, pane_key: &str, k: &Kit, t: &PocketTokens) -> El {
    let title = if surface.title.trim().is_empty() {
        "Interactive Card"
    } else {
        surface.title.as_str()
    };

    let badge = match surface.status.as_str() {
        "open" => {
            let mut pill = row()
                .px(8.0)
                .py(2.5)
                .gap(5.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.35));
            if surface.waiting {
                pill = pill.child(
                    el().key(format!("{pane_key}-surf-{}-waiting-dot", surface.id))
                        .size(5.5, 5.5)
                        .radius(t.r_pill)
                        .fill(t.brand)
                        .outline(3.0, 0.0, t.brand_soft),
                );
            }
            pill.child(
                text("Open")
                    .font(pp_design::TypeScale::chrome().status)
                    .color(t.brand),
            )
        }
        "done" => row()
            .px(8.0)
            .py(2.5)
            .gap(4.5)
            .items_center()
            .radius(t.r_pill)
            .fill(t.ok.alpha(0.14))
            .border(1.0, t.ok.alpha(0.35))
            .child(icons::svg(&icons::CHECK, 11.0, t.ok))
            .child(
                text("Done")
                    .font(pp_design::TypeScale::chrome().status)
                    .color(t.ok),
            ),
        "expired" => row()
            .px(8.0)
            .py(2.5)
            .gap(4.5)
            .items_center()
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.35))
            .child(
                text("Expired")
                    .font(pp_design::TypeScale::chrome().status)
                    .color(t.warn),
            ),
        "closed" => status_pill("Closed", t.muted, t.well, k, t),
        "cancelled" => status_pill("Cancelled", t.muted, t.well, k, t),
        other if !other.is_empty() => status_pill(other, t.muted, t.well, k, t),
        _ => row()
            .px(8.0)
            .py(2.5)
            .items_center()
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.35))
            .child(
                text("Open")
                    .font(pp_design::TypeScale::chrome().status)
                    .color(t.brand),
            ),
    };

    let mut header = row()
        .key(format!("{pane_key}-surf-{}-head", surface.id))
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .fill(if surface.status == "open" && surface.waiting {
            mix(t.card, t.brand, if t.is_light { 0.055 } else { 0.06 })
        } else {
            mix(t.card, t.card_raised, 0.55)
        })
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    header = header.child(
        col().grow(1.0).min_w(0.0).child(
            text(title)
                .font(pp_design::TypeScale::chrome().section)
                .color(t.text)
                .truncate(),
        ),
    );

    if !surface.by.trim().is_empty() {
        header = header.child(
            text(format!("by {}", surface.by.trim()))
                .font(k.ty.small)
                .color(t.muted)
                .truncate(),
        );
    }

    header.child(badge)
}

fn render_surface_footer(
    surface: &SurfaceView,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if surface.status != "open" {
        let note = surface
            .final_note
            .as_ref()
            .and_then(extract_final_note_text)
            .filter(|txt| !txt.eq_ignore_ascii_case(surface.status.as_str()))?;

        let (icon, color) = match surface.status.as_str() {
            "done" => (&icons::CHECK, t.ok),
            "expired" => (&icons::CLOCK, t.warn),
            _ => (&icons::ALERT, t.muted),
        };

        return Some(
            row()
                .key(format!("{pane_key}-surf-{}-foot", surface.id))
                .w_full()
                .px(16.0)
                .py(9.0)
                .gap(7.0)
                .items_center()
                .fill(t.well.alpha(0.65))
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(icons::svg(icon, 12.5, color))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(note).font(k.ty.small).color(color).wrap()),
                ),
        );
    }

    let hint = if let Some(locked) = locked_for(surface) {
        Some((&icons::SHIELD, locked, t.muted))
    } else if surface.waiting {
        Some((
            &icons::SPARKLE,
            "Pi is waiting for you".to_string(),
            t.brand,
        ))
    } else {
        None
    };

    let has_unsupported_ext =
        crate::ext_ui::surfaces::has_unsupported_extension_component(surface);
    if hint.is_none() && !has_unsupported_ext {
        return None;
    }

    let mut foot = row()
        .key(format!("{pane_key}-surf-{}-foot", surface.id))
        .w_full()
        .min_w(0.0)
        .px(16.0)
        .py(9.0)
        .gap(7.0)
        .items_center()
        .flex_wrap()
        .fill(t.well.alpha(0.65))
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    if let Some((icon, msg, color)) = hint {
        foot = foot.child(icons::svg(icon, 12.5, color)).child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(msg).font(k.ty.small).color(color).wrap()),
        );
    } else {
        foot = foot.child(
            col().grow(1.0).min_w(0.0).child(
                text("This card includes an extension component that runs in the web app.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            ),
        );
    }

    if has_unsupported_ext {
        let open_body = row()
            .key(format!("{pane_key}-surf-{}-open-web", surface.id))
            .min_h(24.0)
            .px(9.0)
            .py(4.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card_raised)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .help("Open this session in the web app")
            .child(icons::svg(&icons::ARROW_UP_RIGHT, 11.5, t.link).a11y_hidden())
            .child(
                text(crate::ext_ui::OPEN_IN_WEB_LABEL)
                    .font(k.ty.small_medium)
                    .color(t.text),
            );
        foot = foot.child(crate::ui::sheets_settings::widgets::sheet_button(
            open_body,
            crate::ext_ui::OPEN_IN_WEB_LABEL,
            false,
            k,
            crate::ext_ui::open_in_web_app,
        ));
    }

    Some(foot)
}

fn extract_final_note_text(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Some(obj) = val.as_object() {
        if let Some(s) = obj.get("text").and_then(Value::as_str) {
            let trimmed = s.trim();
            return (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
        if let Some(s) = obj.get("message").and_then(Value::as_str) {
            let trimmed = s.trim();
            return (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
    }
    let fallback = text_of(val);
    let trimmed = fallback.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

// ---------------------------------------------------------------------------
// Recursive Component Tree Renderer (All 12 Built-ins + Extension Fallback)
// ---------------------------------------------------------------------------

fn render_node(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, depth: usize) -> El {
    if depth > MAX_SURFACE_DEPTH {
        return el().key(ctx.key(comp_id, "max-depth"));
    }
    let Some(comp) = ctx.surface.components.get(comp_id) else {
        return el().key(ctx.key(comp_id, "missing"));
    };
    let comp_type = comp.get("type").and_then(Value::as_str).unwrap_or("");

    match comp_type {
        "Column" => render_column(ctx, comp_id, comp, depth),
        "Row" => render_row(ctx, comp_id, comp, depth),
        "Card" => render_card(ctx, comp_id, comp, depth),
        "Text" => render_text(ctx, comp_id, comp),
        "Divider" => render_divider(ctx, comp_id),
        "Image" => render_image(ctx, comp_id, comp),
        "Button" => render_button(ctx, comp_id, comp),
        "CheckBox" => render_checkbox(ctx, comp_id, comp),
        "ChoicePicker" => render_choice_picker(ctx, comp_id, comp),
        "TextField" => render_text_field(ctx, comp_id, comp),
        "Table" => render_table(ctx, comp_id, comp),
        "Status" => render_status(ctx, comp_id, comp),
        _ => {
            if comp_type.starts_with("x.") {
                let ControlState { enabled, why } = ctx.control(comp_id, comp);
                if let Some(rendered) = crate::ext_ui::surfaces::try_render_extension_component(
                    ctx.state,
                    ctx.conv_id,
                    ctx.surface,
                    ctx.scope,
                    comp_id,
                    comp,
                    comp_type,
                    enabled,
                    &why,
                    ctx.pane_key,
                    ctx.k,
                    ctx.t,
                ) {
                    return with_why(ctx, comp_id, rendered, &why);
                }
            }
            render_extension_fallback(ctx, comp_id, comp, comp_type)
        }
    }
}

fn gap_px(comp: &Value) -> f32 {
    match comp.get("gap").and_then(Value::as_str) {
        Some("s") => 4.0,
        Some("l") => 14.0,
        _ => 8.0,
    }
}

fn child_ids(comp: &Value) -> Vec<&str> {
    comp.get("children")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn render_column(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value, depth: usize) -> El {
    let mut node = col()
        .key(ctx.key(comp_id, "col"))
        .w_full()
        .min_w(0.0)
        .gap(gap_px(comp));

    for cid in child_ids(comp) {
        node = node.child(render_node(ctx, cid, depth + 1));
    }
    node
}

fn render_row(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value, depth: usize) -> El {
    let should_wrap = comp.get("wrap").and_then(Value::as_bool).unwrap_or(true);
    let mut node = row()
        .key(ctx.key(comp_id, "row"))
        .w_full()
        .min_w(0.0)
        .gap(gap_px(comp))
        .items_center();

    if should_wrap {
        node = node.flex_wrap();
    }

    for cid in child_ids(comp) {
        node = node.child(render_node(ctx, cid, depth + 1));
    }
    node
}

fn render_card(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value, depth: usize) -> El {
    let mut box_el = col()
        .key(ctx.key(comp_id, "card"))
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(gap_px(comp))
        .fill(ctx.t.card_raised)
        .radius(ctx.t.r_row)
        .border(1.0, ctx.t.hair);

    if let Some(title_val) = comp.get("title") {
        let title_txt = text_of(&eval_expr(title_val, ctx.scope));
        if !title_txt.is_empty() {
            box_el = box_el.child(
                col().w_full().min_w(0.0).child(
                    text(title_txt)
                        .font(ctx.k.ty.small_medium)
                        .color(ctx.t.text)
                        .wrap(),
                ),
            );
        }
    }

    for cid in child_ids(comp) {
        box_el = box_el.child(render_node(ctx, cid, depth + 1));
    }
    box_el
}

fn render_text(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let content = comp
        .get("text")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();

    let (font, color) = match comp.get("style").and_then(Value::as_str) {
        Some("title") => (ctx.k.ty.body_medium, ctx.t.text),
        Some("caption") => (ctx.k.ty.small, ctx.t.muted),
        Some("mono") => (ctx.k.ty.mono, ctx.t.body),
        _ => (ctx.k.ty.ui, ctx.t.body),
    };

    col()
        .key(ctx.key(comp_id, "text"))
        .w_full()
        .min_w(0.0)
        .child(text(content).font(font).color(color).wrap())
}

fn render_divider(ctx: &SurfaceRenderCtx<'_>, comp_id: &str) -> El {
    el().key(ctx.key(comp_id, "div"))
        .w_full()
        .h(1.0)
        .fill(ctx.t.hair)
}

fn render_image(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let url = comp
        .get("url")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();
    let alt = comp
        .get("alt")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();

    if let Some((href, host)) = extract_https_host(&url) {
        let label = if alt.trim().is_empty() {
            format!("Image from {host}")
        } else {
            format!("{} · {host}", alt.trim())
        };
        return link_chip(ctx, ctx.key(comp_id, "img-link"), href, label, &alt);
    }

    let fallback = if !alt.trim().is_empty() {
        format!("[Image] {}", alt.trim())
    } else if url.starts_with("data:image/") {
        "[Embedded image]".to_string()
    } else {
        "An image that cannot be shown".to_string()
    };

    col()
        .key(ctx.key(comp_id, "img-alt"))
        .w_full()
        .min_w(0.0)
        .child(
            text(fallback)
                .font(ctx.k.ty.small)
                .color(ctx.t.muted)
                .wrap(),
        )
}

fn render_button(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let label = comp
        .get("label")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Action".to_string());
    let style = comp
        .get("style")
        .and_then(Value::as_str)
        .unwrap_or("default");

    // Link button (`action.open.url`)
    if let Some(open_obj) = comp.get("action").and_then(|a| a.get("open")) {
        let url_str = open_obj
            .get("url")
            .map(|e| text_of(&eval_expr(e, ctx.scope)))
            .unwrap_or_default();
        if let Some((href, host)) = extract_https_host(&url_str) {
            let visible = format!("Open {host}");
            return link_chip(ctx, ctx.key(comp_id, "open-btn"), href, visible, &label);
        }

        return row()
            .key(ctx.key(comp_id, "open-btn-disabled"))
            .role("button")
            .label(label.clone())
            .disabled(true)
            .px(12.0)
            .py(9.0)
            .radius(ctx.t.r_control)
            .fill(ctx.t.well.alpha(0.5))
            .border(1.0, ctx.t.hair.alpha(0.6))
            .child(
                text(label)
                    .font(ctx.k.ty.small_medium)
                    .color(ctx.t.faint.alpha(0.75)),
            );
    }

    let ControlState { enabled, why } = ctx.control(comp_id, comp);
    let busy = ctx.busy(comp_id);
    let confirm_text = comp
        .get("action")
        .and_then(|a| a.get("event"))
        .and_then(|e| e.get("confirm"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let (fill, border, fg) = button_palette(style, enabled, ctx.t);
    let conv_id = ctx.conv_id;
    let surface_id = ctx.surface.id.clone();
    let comp_id_owned = comp_id.to_string();
    let pv = ctx.surface.pv;
    let confirm_for_press = confirm_text.clone();

    let indicator = if !enabled {
        el().size(14.0, 14.0)
            .radius(ctx.t.r_pill)
            .border(1.25, ctx.t.faint.alpha(0.38))
    } else if style == "primary" {
        el().size(14.0, 14.0)
            .radius(ctx.t.r_pill)
            .border(1.5, ctx.t.brand_fill_ink.alpha(0.85))
            .center()
            .child(
                el().size(5.0, 5.0)
                    .radius(ctx.t.r_pill)
                    .fill(ctx.t.brand_fill_ink),
            )
    } else if style == "danger" {
        el().size(14.0, 14.0)
            .radius(ctx.t.r_pill)
            .border(1.5, ctx.t.err.alpha(0.75))
    } else {
        el().size(14.0, 14.0)
            .radius(ctx.t.r_pill)
            .border(1.5, ctx.t.muted.alpha(0.72))
    };

    let mut btn = row()
        .key(ctx.key(comp_id, "btn"))
        .role("button")
        .label(label.clone())
        .disabled(!enabled)
        .busy(busy)
        .px(12.0)
        .py(9.0)
        .gap(9.0)
        .items_center()
        .radius(ctx.t.r_control)
        .fill(fill)
        .border(1.0, border)
        .child(indicator)
        .child(
            text(&label)
                .font(if enabled {
                    ctx.k.ty.ui_medium
                } else {
                    ctx.k.ty.ui
                })
                .color(fg),
        );

    if enabled {
        let (hover_bg, hover_bd) = match style {
            "primary" => (ctx.t.brand_fill_hover, ctx.t.brand_fill),
            "danger" => (ctx.t.err.alpha(0.22), ctx.t.err.alpha(0.65)),
            _ => (ctx.t.brand_soft, ctx.t.brand.alpha(0.45)),
        };
        btn = btn
            .hover_fill(hover_bg)
            .hover_border(hover_bd)
            .cursor(Cursor::Pointer)
            .hit()
            .focusable(true)
            .on_press(move |st: &mut DesktopState| {
                if let Some(msg) = confirm_for_press.clone() {
                    st.surface_confirm = Some((surface_id.clone(), comp_id_owned.clone(), pv, msg));
                } else {
                    flush_and_dispatch_event(
                        st,
                        conv_id,
                        surface_id.clone(),
                        pv,
                        comp_id_owned.clone(),
                    );
                }
            });
    }

    // Inline confirmation strip if active for this button
    let asking = ctx
        .state
        .surface_confirm
        .as_ref()
        .filter(|(sid, cid, asked_pv, _)| {
            enabled && sid == &ctx.surface.id && cid == comp_id && *asked_pv == ctx.surface.pv
        });

    if !why.is_empty() {
        btn = btn.description(why.clone()).help(why.clone());
    }

    if let Some((_, _, asked_pv, msg)) = asking {
        let asked_pv = *asked_pv;
        let sid_confirm = ctx.surface.id.clone();
        let cid_confirm = comp_id.to_string();
        let (cf_fill, cf_border, cf_fg) = button_palette(style, true, ctx.t);

        let confirm_btn = row()
            .key(ctx.key(comp_id, "confirm-yes"))
            .role("button")
            .label("Yes")
            .px(10.0)
            .py(5.0)
            .radius(ctx.t.r_control)
            .fill(cf_fill)
            .border(1.0, cf_border)
            .cursor(Cursor::Pointer)
            .hit()
            .focusable(true)
            .on_press(move |st: &mut DesktopState| {
                st.surface_confirm = None;
                flush_and_dispatch_event(
                    st,
                    conv_id,
                    sid_confirm.clone(),
                    asked_pv,
                    cid_confirm.clone(),
                );
            })
            .child(text("Yes").font(ctx.k.ty.small_medium).color(cf_fg));

        let cancel_btn = row()
            .key(ctx.key(comp_id, "confirm-cancel"))
            .role("button")
            .label("Cancel")
            .px(10.0)
            .py(5.0)
            .radius(ctx.t.r_control)
            .fill(ctx.t.card)
            .border(1.0, ctx.t.hair_strong)
            .hover_fill(ctx.k.c.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .focusable(true)
            .on_press(|st: &mut DesktopState| {
                st.surface_confirm = None;
            })
            .child(text("Cancel").font(ctx.k.ty.small_medium).color(ctx.t.text));

        let confirm_strip = col()
            .key(ctx.key(comp_id, "confirm-strip"))
            .role("group")
            .label(label)
            .w_full()
            .min_w(0.0)
            .padding(10.0)
            .gap(8.0)
            .radius(ctx.t.r_row)
            .fill(ctx.t.warn_soft)
            .border(1.0, ctx.t.warn.alpha(0.45))
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .child(text(msg).font(ctx.k.ty.small).color(ctx.t.text).wrap()),
            )
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(confirm_btn)
                    .child(cancel_btn),
            );

        return col()
            .key(ctx.key(comp_id, "btn-confirm-wrap"))
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(btn)
            .child(confirm_strip);
    }

    match ctx.why_line(comp_id, &why) {
        Some(why_el) => col()
            .key(ctx.key(comp_id, "btn-cell"))
            .fluid()
            .gap(4.0)
            .child(btn)
            .child(why_el),
        None => btn,
    }
}

/// A chip that opens an `https` address in the system browser (web: an `<a target=_blank>`).
/// `name` is the accessible name; it starts with the visible text.
fn link_chip(
    ctx: &SurfaceRenderCtx<'_>,
    key: String,
    href: String,
    visible: String,
    tip: &str,
) -> El {
    let href_open = href.clone();
    let mut chip = row()
        .key(key)
        .href(href.clone())
        .label(visible.clone())
        .fluid()
        .px(11.0)
        .py(6.0)
        .gap(5.0)
        .items_center()
        .radius(ctx.t.r_pill)
        .fill(ctx.t.card_raised)
        .border(1.0, ctx.t.hair_strong)
        .hover_fill(ctx.k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .focusable(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            if let Err(err) = tx.open_url(&href_open) {
                st.app
                    .push_notice("error", format!("Could not open {href_open}: {err:?}"));
            }
        })
        .child(icons::svg(&icons::ARROW_UP_RIGHT, 12.0, ctx.t.link))
        .child(
            text(visible)
                .font(ctx.k.ty.small_medium)
                .color(ctx.t.link)
                .truncate(),
        );
    let tip = tip.trim();
    chip = chip.help(if tip.is_empty() || tip == href {
        href
    } else {
        format!("{tip}\n{href}")
    });
    chip
}

fn button_palette(style: &str, enabled: bool, t: &PocketTokens) -> (Color, Color, Color) {
    if !enabled {
        return (t.well.alpha(0.50), t.hair.alpha(0.60), t.faint.alpha(0.72));
    }
    match style {
        "primary" => (t.brand_fill, t.brand_fill, t.brand_fill_ink),
        "danger" => (t.err_soft, t.err.alpha(0.48), t.err),
        _ => (t.card_raised, t.hair_strong, t.text),
    }
}

fn render_checkbox(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let bind = comp.get("bind").and_then(Value::as_str).unwrap_or("");
    let label = comp
        .get("label")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();
    let checked = read_path(bind, ctx.scope).as_bool().unwrap_or(false);
    let ControlState { enabled, why } = ctx.control(comp_id, comp);
    let enabled = enabled && !bind.is_empty();

    let conv_id = ctx.conv_id;
    let surface_id = ctx.surface.id.clone();
    let pv = ctx.surface.pv;
    let bind_owned = bind.to_string();

    let busy = ctx.busy(bind);
    let mut item = row()
        .key(ctx.key(comp_id, "chk"))
        .role("checkbox")
        .label(label.clone())
        .checked(checked)
        .disabled(!enabled)
        .busy(busy)
        .w_full()
        .min_w(0.0)
        .px(6.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .radius(ctx.t.r_row)
        .child(checkbox_glyph(checked, enabled, ctx.k, ctx.t))
        .child(
            col().grow(1.0).min_w(0.0).child(
                text(label)
                    .font(ctx.k.ty.ui)
                    .color(if enabled { ctx.t.body } else { ctx.t.faint })
                    .wrap(),
            ),
        );

    if enabled {
        item = item
            .hover_fill(ctx.k.c.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .focusable(true)
            .on_press(move |st: &mut DesktopState| {
                set_surface_value(
                    st,
                    conv_id,
                    surface_id.clone(),
                    pv,
                    bind_owned.clone(),
                    Value::Bool(!checked),
                );
            });
    }

    with_why(ctx, comp_id, item, &why)
}

/// A control with the line under it that says why it is off, when there is one.
fn with_why(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, control: El, why: &str) -> El {
    match ctx.why_line(comp_id, why) {
        Some(why_el) => col()
            .key(ctx.key(comp_id, "cell"))
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(control.description(why.to_string()))
            .child(why_el),
        None => control,
    }
}

#[derive(Clone)]
struct PickerOption {
    label: String,
    value: String,
}

fn parse_picker_options(val: Option<&Value>) -> Vec<PickerOption> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            if let Some(s) = item.as_str() {
                Some(PickerOption {
                    label: s.to_string(),
                    value: s.to_string(),
                })
            } else if let Some(obj) = item.as_object() {
                let value = obj.get("value").map(text_of).unwrap_or_default();
                let label = obj
                    .get("label")
                    .map(text_of)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| value.clone());
                Some(PickerOption { label, value })
            } else {
                None
            }
        })
        .collect()
}

fn render_choice_picker(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let bind = comp.get("bind").and_then(Value::as_str).unwrap_or("");
    let label = comp
        .get("label")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();
    let multiple = comp
        .get("multiple")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let options = parse_picker_options(comp.get("options"));
    let current = read_path(bind, ctx.scope);
    let ControlState { enabled, why } = ctx.control(comp_id, comp);
    let enabled = enabled && !bind.is_empty();
    let group_name = if label.is_empty() {
        "Choices".to_string()
    } else {
        label.clone()
    };

    let busy = ctx.busy(bind);
    let mut wrapper = col()
        .key(ctx.key(comp_id, "picker"))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .busy(busy);

    if !label.is_empty() {
        wrapper = wrapper.child(
            col().w_full().min_w(0.0).child(
                text(label)
                    .font(ctx.k.ty.small_medium)
                    .color(ctx.t.muted)
                    .wrap(),
            ),
        );
    }

    if multiple {
        let selected_set: Vec<String> = current
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let all_values: Vec<String> = options.iter().map(|o| o.value.clone()).collect();

        let mut list = col()
            .key(ctx.key(comp_id, "multi"))
            .role("group")
            .label(group_name)
            .w_full()
            .min_w(0.0)
            .gap(4.0);
        for (idx, opt) in options.iter().enumerate() {
            let is_checked = selected_set.iter().any(|v| v == &opt.value);
            let conv_id = ctx.conv_id;
            let surface_id = ctx.surface.id.clone();
            let pv = ctx.surface.pv;
            let bind_owned = bind.to_string();
            let opt_val = opt.value.clone();
            let current_vals = selected_set.clone();
            let ordered_vals = all_values.clone();

            let mut opt_row = row()
                .key(ctx.key(comp_id, &format!("multi-{idx}")))
                .role("checkbox")
                .label(opt.label.clone())
                .checked(is_checked)
                .disabled(!enabled)
                .w_full()
                .min_w(0.0)
                .px(6.0)
                .py(4.0)
                .gap(8.0)
                .items_center()
                .radius(ctx.t.r_row)
                .child(checkbox_glyph(is_checked, enabled, ctx.k, ctx.t))
                .child(
                    col().grow(1.0).min_w(0.0).child(
                        text(&opt.label)
                            .font(ctx.k.ty.ui)
                            .color(if enabled { ctx.t.body } else { ctx.t.faint })
                            .wrap(),
                    ),
                );

            if enabled {
                opt_row = opt_row
                    .hover_fill(ctx.k.c.hover)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .focusable(true)
                    .on_press(move |st: &mut DesktopState| {
                        let next_arr: Vec<Value> = ordered_vals
                            .iter()
                            .filter(|candidate| {
                                if **candidate == opt_val {
                                    !is_checked
                                } else {
                                    current_vals.iter().any(|v| v == *candidate)
                                }
                            })
                            .map(|v| Value::String(v.clone()))
                            .collect();
                        set_surface_value(
                            st,
                            conv_id,
                            surface_id.clone(),
                            pv,
                            bind_owned.clone(),
                            Value::Array(next_arr),
                        );
                    });
            }
            list = list.child(opt_row);
        }
        wrapper = wrapper.child(list);
    } else {
        let current_str = current.as_str().unwrap_or("");
        let mut pills = row()
            .key(ctx.key(comp_id, "options"))
            .role("radiogroup")
            .label(group_name)
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap()
            .items_center();

        for (idx, opt) in options.iter().enumerate() {
            let active = current_str == opt.value;
            let conv_id = ctx.conv_id;
            let surface_id = ctx.surface.id.clone();
            let pv = ctx.surface.pv;
            let bind_owned = bind.to_string();
            let opt_val = opt.value.clone();

            let (fill, border, fg) = if active {
                if enabled {
                    (ctx.t.brand_soft, ctx.t.brand.alpha(0.55), ctx.t.brand)
                } else {
                    (
                        ctx.t.brand.alpha(0.08),
                        ctx.t.brand.alpha(0.30),
                        ctx.t.brand.alpha(0.75),
                    )
                }
            } else if enabled {
                (ctx.t.card_raised, ctx.t.hair_strong, ctx.t.body)
            } else {
                (
                    ctx.t.well.alpha(0.50),
                    ctx.t.hair.alpha(0.60),
                    ctx.t.faint.alpha(0.72),
                )
            };

            let radio = if active {
                el().size(14.0, 14.0)
                    .radius(ctx.t.r_pill)
                    .fill(if enabled {
                        ctx.t.brand_fill
                    } else {
                        ctx.t.brand_fill.alpha(0.55)
                    })
                    .center()
                    .child(icons::svg(&icons::CHECK, 9.5, ctx.t.brand_fill_ink))
            } else {
                el().size(14.0, 14.0).radius(ctx.t.r_pill).border(
                    1.4,
                    if enabled {
                        ctx.t.muted.alpha(0.72)
                    } else {
                        ctx.t.faint.alpha(0.38)
                    },
                )
            };

            let mut pill = row()
                .key(ctx.key(comp_id, &format!("opt-{idx}")))
                .role("radio")
                .label(opt.label.clone())
                .checked(active)
                .disabled(!enabled)
                .px(12.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .radius(ctx.t.r_control)
                .fill(fill)
                .border(1.0, border)
                .child(radio)
                .child(
                    text(&opt.label)
                        .font(if enabled {
                            ctx.k.ty.small_medium
                        } else {
                            ctx.k.ty.small
                        })
                        .color(fg)
                        .flow(),
                );

            if enabled {
                pill = pill
                    .hover_fill(ctx.t.brand_soft)
                    .hover_border(ctx.t.brand.alpha(0.45))
                    .cursor(Cursor::Pointer)
                    .hit()
                    .focusable(true)
                    .on_press(move |st: &mut DesktopState| {
                        if !active {
                            set_surface_value(
                                st,
                                conv_id,
                                surface_id.clone(),
                                pv,
                                bind_owned.clone(),
                                Value::String(opt_val.clone()),
                            );
                        }
                    });
            }
            pills = pills.child(pill);
        }
        wrapper = wrapper.child(pills);
    }

    if let Some(why_el) = ctx.why_line(comp_id, &why) {
        wrapper = wrapper.child(why_el);
    }
    wrapper
}

fn render_text_field(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let bind = comp.get("bind").and_then(Value::as_str).unwrap_or("");
    let label = comp
        .get("label")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();
    let placeholder = comp
        .get("placeholder")
        .and_then(Value::as_str)
        .unwrap_or("Enter value…");
    let current_val = text_of(&read_path(bind, ctx.scope));
    let ControlState { enabled, why } = ctx.control(comp_id, comp);
    let enabled = enabled && !bind.is_empty();
    let field_name = if label.is_empty() {
        placeholder.to_string()
    } else {
        label.clone()
    };

    let edit_key = format!("{}:{comp_id}", ctx.surface.id);
    let fallback_edit = TextEdit::new(&current_val);
    let edit_ref = ctx
        .state
        .surface_text_edits
        .get(&edit_key)
        .unwrap_or(&fallback_edit);

    let edit_key_for_edit = edit_key.clone();
    let init_for_edit = current_val.clone();

    let conv_id = ctx.conv_id;
    let surface_id_sub = ctx.surface.id.clone();
    let pv = ctx.surface.pv;
    let bind_sub = bind.to_string();
    let edit_key_sub = edit_key.clone();
    let fallback_sub = current_val.clone();

    let mut input = TextInput::new(edit_ref)
        .placeholder(placeholder)
        .label(field_name.clone())
        .width(None)
        .disabled(!enabled);
    if !why.is_empty() {
        input = input.description(why.clone());
    }
    let input_el = input
        .on_edit(move |st: &mut DesktopState| {
            st.surface_text_edits
                .entry(edit_key_for_edit.clone())
                .or_insert_with(|| TextEdit::new(&init_for_edit))
        })
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            let val = st
                .surface_text_edits
                .get(&edit_key_sub)
                .map(|e| e.text.clone())
                .unwrap_or_else(|| fallback_sub.clone());
            set_surface_value(
                st,
                conv_id,
                surface_id_sub.clone(),
                pv,
                bind_sub.clone(),
                Value::String(val),
            );
        })
        .build(ctx.k);

    let surface_id_apply = ctx.surface.id.clone();
    let bind_apply = bind.to_string();
    let edit_key_apply = edit_key.clone();
    let fallback_apply = current_val;

    let mut apply_btn = row()
        .key(ctx.key(comp_id, "apply"))
        .role("button")
        .label(format!("Apply {field_name}"))
        .disabled(!enabled)
        .px(10.0)
        .py(6.0)
        .radius(ctx.t.r_control)
        .fill(if enabled {
            ctx.t.card_raised
        } else {
            ctx.t.card_raised.alpha(0.5)
        })
        .border(
            1.0,
            if enabled {
                ctx.t.hair_strong
            } else {
                ctx.t.hair
            },
        )
        .child(text("Apply").font(ctx.k.ty.small_medium).color(if enabled {
            ctx.t.text
        } else {
            ctx.t.faint
        }));

    if enabled {
        apply_btn = apply_btn
            .hover_fill(ctx.k.c.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .focusable(true)
            .on_press(move |st: &mut DesktopState| {
                let val = st
                    .surface_text_edits
                    .get(&edit_key_apply)
                    .map(|e| e.text.clone())
                    .unwrap_or_else(|| fallback_apply.clone());
                set_surface_value(
                    st,
                    conv_id,
                    surface_id_apply.clone(),
                    pv,
                    bind_apply.clone(),
                    Value::String(val),
                );
            });
    }

    let busy = ctx.busy(bind);
    let mut field = col()
        .key(ctx.key(comp_id, "field"))
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .busy(busy);

    if !label.is_empty() {
        field = field.child(
            col().w_full().min_w(0.0).child(
                text(label)
                    .font(ctx.k.ty.small_medium)
                    .color(ctx.t.muted)
                    .wrap(),
            ),
        );
    }

    field = field.child(
        row()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .items_center()
            .child(
                el().key(ctx.key(comp_id, "input-slot"))
                    .grow(1.0)
                    .min_w(0.0)
                    .child(input_el),
            )
            .child(apply_btn),
    );
    if let Some(why_el) = ctx.why_line(comp_id, &why) {
        field = field.child(why_el);
    }
    field
}

fn render_table(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let rows_path = comp.get("rows").and_then(Value::as_str).unwrap_or("");
    let rows_val = read_path(rows_path, ctx.scope);
    let rows_list = rows_val.as_array();
    let columns = comp
        .get("columns")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let select_field = comp.get("select").and_then(Value::as_str);
    let ControlState { enabled, why } = ctx.control(comp_id, comp);
    let has_controls = select_field.is_some()
        || columns
            .iter()
            .any(|c| c.get("bind").is_some_and(Value::is_string));
    let why = if has_controls { why } else { String::new() };

    let mut table = col()
        .key(ctx.key(comp_id, "table"))
        .w_full()
        .min_w(0.0)
        .radius(ctx.t.r_row)
        .fill(ctx.t.well)
        .border(1.0, ctx.t.hair)
        .clip_rounded(ctx.t.r_row);

    // Header row
    let mut head_row = row()
        .key(ctx.key(comp_id, "thead"))
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .fill(ctx.t.card_raised)
        .border_sides([0.0, 0.0, 1.0, 0.0], ctx.t.hair);

    if select_field.is_some() {
        head_row = head_row.child(el().w(24.0));
    }

    for (c_idx, col_def) in columns.iter().enumerate() {
        let col_label = col_def.get("label").map(text_of).unwrap_or_default();
        head_row = head_row.child(
            col()
                .key(ctx.key(comp_id, &format!("th-{c_idx}")))
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(col_label)
                        .font(ctx.k.ty.small_medium)
                        .color(ctx.t.muted)
                        .truncate(),
                ),
        );
    }
    table = table.child(head_row);

    let Some(list) = rows_list else {
        return table.child(
            col()
                .w_full()
                .py(14.0)
                .center()
                .child(text("No rows").font(ctx.k.ty.small).color(ctx.t.faint)),
        );
    };

    if list.is_empty() {
        return table.child(
            col()
                .w_full()
                .py(14.0)
                .center()
                .child(text("No rows").font(ctx.k.ty.small).color(ctx.t.faint)),
        );
    }

    let trimmed_rows = rows_path.trim_end_matches('/');
    for (r_idx, row_val) in list.iter().enumerate() {
        let row_scope = SurfaceScope {
            data: ctx.scope.data,
            computed: ctx.scope.computed.clone(),
            row: Some(row_val),
        };

        let mut data_row = row()
            .key(ctx.key(comp_id, &format!("tr-{r_idx}")))
            .w_full()
            .px(10.0)
            .py(6.0)
            .gap(8.0)
            .items_center()
            .border_sides(
                if r_idx + 1 < list.len() {
                    [0.0, 0.0, 1.0, 0.0]
                } else {
                    [0.0, 0.0, 0.0, 0.0]
                },
                ctx.t.hair,
            );

        if let Some(sel_key) = select_field {
            let checked = row_val
                .get(sel_key)
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let cell_path = format!("{trimmed_rows}/{r_idx}/{sel_key}");
            let conv_id = ctx.conv_id;
            let surface_id = ctx.surface.id.clone();
            let pv = ctx.surface.pv;

            let busy = ctx.busy(&cell_path);
            let mut pick_cell = row()
                .key(ctx.key(comp_id, &format!("sel-{r_idx}")))
                .role("checkbox")
                .label(format!("Select row {}", r_idx + 1))
                .checked(checked)
                .disabled(!enabled)
                .busy(busy)
                .size(24.0, 24.0)
                .center()
                .child(checkbox_glyph(checked, enabled, ctx.k, ctx.t));

            if enabled {
                pick_cell = pick_cell
                    .cursor(Cursor::Pointer)
                    .hit()
                    .focusable(true)
                    .on_press(move |st: &mut DesktopState| {
                        set_surface_value(
                            st,
                            conv_id,
                            surface_id.clone(),
                            pv,
                            cell_path.clone(),
                            Value::Bool(!checked),
                        );
                    });
            }
            data_row = data_row.child(pick_cell);
        }

        for (c_idx, col_def) in columns.iter().enumerate() {
            let cell_val = if let Some(bind_key) = col_def.get("bind").and_then(Value::as_str) {
                row_val.get(bind_key).cloned().unwrap_or(Value::Null)
            } else if let Some(val_path) = col_def.get("value").and_then(Value::as_str) {
                read_path(val_path, &row_scope)
            } else if let Some(val_expr) = col_def.get("value") {
                eval_expr(val_expr, &row_scope)
            } else {
                Value::Null
            };

            let fmt = col_def
                .get("format")
                .and_then(Value::as_str)
                .unwrap_or("text");
            let formatted = if fmt == "bytes" {
                format_bytes(cell_val.as_f64().unwrap_or(0.0))
            } else {
                text_of(&cell_val)
            };

            let cell_font = if fmt == "bytes" {
                ctx.k.ty.mono
            } else {
                ctx.k.ty.ui_compact
            };

            data_row = data_row.child(
                col()
                    .key(ctx.key(comp_id, &format!("td-{r_idx}-{c_idx}")))
                    .grow(1.0)
                    .min_w(0.0)
                    .child(text(formatted).font(cell_font).color(ctx.t.body).truncate()),
            );
        }

        table = table.child(data_row);
    }

    with_why(ctx, comp_id, table, &why)
}

fn render_status(ctx: &SurfaceRenderCtx<'_>, comp_id: &str, comp: &Value) -> El {
    let raw_state = comp
        .get("state")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_else(|| "idle".to_string());

    let is_running = raw_state == "running";
    let (dot_color, state_word) = match raw_state.as_str() {
        "running" => (ctx.t.brand, "Running"),
        "ok" => (ctx.t.ok, "OK"),
        "warn" => (ctx.t.warn, "Warning"),
        "error" => (ctx.t.err, "Error"),
        _ => (ctx.t.faint, "Idle"),
    };

    let label = comp
        .get("label")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();
    let detail = comp
        .get("detail")
        .map(|e| text_of(&eval_expr(e, ctx.scope)))
        .unwrap_or_default();
    let progress = comp
        .get("progress")
        .and_then(|e| eval_expr(e, ctx.scope).as_f64())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 1.0) as f32);

    let mut status_dot = el()
        .key(ctx.key(comp_id, "status-dot"))
        .size(8.0, 8.0)
        .radius(ctx.t.r_pill)
        .fill(dot_color);
    if is_running {
        status_dot = status_dot.outline(3.0, 0.0, ctx.t.brand_soft);
    }

    let mut top = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(status_dot)
        .child(
            col().grow(1.0).min_w(0.0).child(
                text(if label.is_empty() {
                    state_word.to_string()
                } else {
                    label
                })
                .font(ctx.k.ty.ui_medium)
                .color(ctx.t.text)
                .truncate(),
            ),
        )
        .child(
            text(state_word)
                .font(ctx.k.ty.small_medium)
                .color(dot_color),
        );

    if let Some(frac) = progress {
        top = top.child(
            text(format!("{:.0}%", frac * 100.0))
                .font(ctx.k.ty.mono)
                .color(ctx.t.muted),
        );
    }

    let mut block = col()
        .key(ctx.key(comp_id, "status"))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(top);

    if !detail.is_empty() {
        block = block.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(detail).font(ctx.k.ty.small).color(ctx.t.muted).wrap()),
        );
    }

    if let Some(frac) = progress {
        let track = if frac <= 0.001 {
            el().w_full().h(6.0).radius(ctx.t.r_pill).fill(ctx.t.well)
        } else if frac >= 0.999 {
            el().w_full().h(6.0).radius(ctx.t.r_pill).fill(dot_color)
        } else {
            row()
                .w_full()
                .h(6.0)
                .radius(ctx.t.r_pill)
                .fill(ctx.t.well)
                .clip_rounded(ctx.t.r_pill)
                .child(el().h_full().grow(frac).fill(dot_color))
                .child(el().h_full().grow(1.0 - frac))
        };
        block = block.child(track);
    }

    block
}

fn render_extension_fallback(
    ctx: &SurfaceRenderCtx<'_>,
    comp_id: &str,
    comp: &Value,
    comp_type: &str,
) -> El {
    let fallback_text = ctx
        .surface
        .fallbacks
        .get(comp_id)
        .cloned()
        .unwrap_or_else(|| {
            comp.get("text")
                .or_else(|| comp.get("label"))
                .map(|e| text_of(&eval_expr(e, ctx.scope)))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| comp_type.to_string())
        });

    let note = unsupported_note(comp_type);

    // Only text: the desktop has no renderer for this component, so it offers no control
    // that could fail. The server's text copy of the component says what it holds.
    let mut box_el = col()
        .key(ctx.key(comp_id, "ext-fallback"))
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(6.0)
        .radius(ctx.t.r_row)
        .fill(ctx.t.well.alpha(0.6))
        .border(1.0, ctx.t.hair)
        .child(
            row()
                .key(ctx.key(comp_id, "ext-note"))
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_start()
                .child(icons::svg(&icons::LAYERS, 12.0, ctx.t.muted))
                .child(text(note).font(ctx.k.ty.small).color(ctx.t.muted).flow()),
        );

    let shown = fallback_text.trim();
    if !shown.is_empty() && shown != comp_type {
        box_el = box_el.child(
            col()
                .w_full()
                .min_w(0.0)
                .child(text(shown).font(ctx.k.ty.ui).color(ctx.t.body).wrap()),
        );
    }
    box_el
}

/// The line that names a component the desktop app cannot draw.
fn unsupported_note(comp_type: &str) -> String {
    let comp_type = comp_type.trim();
    if comp_type.is_empty() {
        "The desktop app cannot draw this part of the card: it has no type.".to_string()
    } else if comp_type.starts_with("x.") {
        format!(
            "The desktop app cannot draw the extension component “{comp_type}”. \
             Open this session in the web app to use it."
        )
    } else {
        format!(
            "The desktop app cannot draw the component “{comp_type}”. \
             It may need a newer version of the app."
        )
    }
}

// ---------------------------------------------------------------------------
// State Mutation & Helper Utilities
// ---------------------------------------------------------------------------

fn set_surface_value(
    st: &mut DesktopState,
    conv_id: ConversationId,
    surface_id: String,
    pv: u64,
    path: String,
    value: Value,
) {
    st.surface_pending
        .entry(surface_id.clone())
        .or_default()
        .insert(path.clone(), value.clone());
    st.surface_pending_until
        .entry(surface_id.clone())
        .or_default()
        .remove(&path);
    st.set_surface_busy(&surface_id, &path);
    st.surface_error.remove(&surface_id);
    let mut set = HashMap::new();
    set.insert(path, value);
    st.dispatch(AppAction::ActSurface {
        id: conv_id,
        surface_id,
        pv,
        set: Some(set),
        event: None,
    });
}

fn flush_and_dispatch_event(
    st: &mut DesktopState,
    conv_id: ConversationId,
    surface_id: String,
    pv: u64,
    comp_id: String,
) {
    if st.surface_is_busy(&surface_id, &comp_id) {
        return;
    }
    let mut merged: HashMap<String, Value> = st
        .surface_pending
        .get(&surface_id)
        .cloned()
        .unwrap_or_default();

    // Flush any active TextField drafts belonging to this surface into `set`
    let prefix = format!("{surface_id}:");
    let matching_edits: Vec<(String, String)> = st
        .surface_text_edits
        .iter()
        .filter_map(|(k, edit)| {
            k.strip_prefix(&prefix)
                .map(|cid| (cid.to_string(), edit.text.clone()))
        })
        .collect();

    if !matching_edits.is_empty()
        && let Some(surface) = st
            .app
            .rooms
            .get(&conv_id)
            .and_then(|r| r.surfaces.get(&surface_id))
    {
        for (field_comp_id, draft_text) in matching_edits {
            if let Some(bind_path) = surface
                .components
                .get(&field_comp_id)
                .and_then(|c| c.get("bind"))
                .and_then(Value::as_str)
            {
                merged.insert(bind_path.to_string(), Value::String(draft_text));
            }
        }
    }

    if !merged.is_empty() {
        st.surface_pending
            .entry(surface_id.clone())
            .or_default()
            .extend(merged.clone());
    }

    let set_payload = (!merged.is_empty()).then_some(merged);
    st.set_surface_busy(&surface_id, &comp_id);
    st.surface_error.remove(&surface_id);
    st.dispatch(AppAction::ActSurface {
        id: conv_id,
        surface_id,
        pv,
        set: set_payload,
        event: Some(comp_id),
    });
}

fn is_truthy(val: &Value) -> bool {
    match val {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn extract_https_host(raw: &str) -> Option<(String, String)> {
    let url = crate::links::safe_web_url(raw)?;
    if url.scheme() != "https" {
        return None;
    }
    let host = crate::links::host_label(&url);
    if host.is_empty() {
        return None;
    }
    Some((url.into(), host))
}

fn checkbox_glyph(checked: bool, enabled: bool, k: &Kit, t: &PocketTokens) -> El {
    let fill = if checked {
        if enabled {
            t.brand_fill
        } else {
            t.brand_fill.alpha(0.45)
        }
    } else {
        t.well
    };
    let border = if checked {
        fill
    } else if enabled {
        t.hair_strong
    } else {
        t.hair
    };

    pp_design::Checkbox::indicator_visual(&k.ext::<pp_design::DesignTokens>(), checked, false)
        .size(16.0, 16.0)
        .fill(fill)
        .border(1.0, border)
}

fn status_pill(label: &str, fg: Color, bg: Color, k: &Kit, t: &PocketTokens) -> El {
    el().px(8.0)
        .py(2.5)
        .radius(t.r_pill)
        .fill(bg)
        .border(1.0, t.hair_strong)
        .fluid()
        .child(text(label).font(k.ty.small_medium).color(fg).truncate())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, ElementInfo, Env, Runtime};
    use serde_json::json;

    const ROOM: ConversationId = 101;
    const SID: &str = "s1";
    const IDS: [&str; 7] = ["chk", "pick", "name", "go", "mine", "rows", "chart"];

    /// A card with one of each control, a link, an extension component, and an unknown type.
    fn fixture(can: &[(&str, bool)]) -> SurfaceView {
        let components: HashMap<String, Value> = [
            (
                "root",
                json!({ "type": "Column", "children":
                    ["chk", "pick", "name", "acts", "rows", "chart", "future"] }),
            ),
            (
                "chk",
                json!({ "type": "CheckBox", "label": "Include logs", "bind": "/ok" }),
            ),
            (
                "pick",
                json!({ "type": "ChoicePicker", "label": "Preset", "bind": "/pick",
                         "options": ["Light", "Dark"] }),
            ),
            (
                "name",
                json!({ "type": "TextField", "label": "Name", "bind": "/name" }),
            ),
            (
                "acts",
                json!({ "type": "Row", "children": ["go", "mine", "docs"] }),
            ),
            (
                "go",
                json!({ "type": "Button", "label": "Run", "style": "primary",
                         "action": { "event": { "name": "run", "confirm": "Run it?" } } }),
            ),
            (
                "mine",
                json!({ "type": "Button", "label": "Owner only", "who": "owner",
                         "action": { "event": { "name": "own" } } }),
            ),
            (
                "docs",
                json!({ "type": "Button", "label": "Docs",
                         "action": { "open": { "url": "https://example.com/docs" } } }),
            ),
            (
                "rows",
                json!({ "type": "Table", "rows": "/rows", "select": "picked",
                         "columns": [{ "label": "File", "value": "name" }] }),
            ),
            (
                "chart",
                json!({ "type": "x.acme.Chart", "bind": "/series" }),
            ),
            (
                "future",
                json!({ "type": "Timeline", "text": "Step 1, then step 2" }),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        SurfaceView {
            id: SID.into(),
            title: "Release check".into(),
            status: "open".into(),
            who: "steer".into(),
            by: String::new(),
            call_id: "c1".into(),
            rev: 1,
            pv: 1,
            root: "root".into(),
            components,
            data: json!({ "ok": false, "pick": "Light", "name": "",
                          "rows": [{ "name": "a.rs", "picked": false }] }),
            computed: None,
            waiting: true,
            final_note: None,
            fallbacks: [("chart".to_string(), "Chart: 3 bars".to_string())]
                .into_iter()
                .collect(),
            can: can.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        }
    }

    fn all(can: bool) -> Vec<(&'static str, bool)> {
        IDS.iter().map(|id| (*id, can)).collect()
    }

    fn view(s: &DesktopState, _cx: &mut Cx<DesktopState>) -> El {
        let k = crate::theme_kit::build_kit_cached_for_state(s);
        let surface = &s.app.rooms[&ROOM].surfaces[SID];
        col()
            .key("test-root")
            .w_full()
            .h_full()
            .padding(12.0)
            .child(render_surface_card(s, ROOM, surface, "t", &k))
    }

    fn run(surface: SurfaceView, width: f32) -> Runtime<DesktopState> {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let room = st.app.rooms.get_mut(&ROOM).expect("demo room");
        room.surfaces.clear();
        room.surfaces.insert(SID.into(), surface);
        let mut rt = Runtime::new(st, view, (width, 1400.0), Env::new(true, 1.0));
        for step in 0..3 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn find(rt: &Runtime<DesktopState>, key: &str) -> ElementInfo {
        let full = format!("t-surf-{SID}-{key}");
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(full.as_str()))
            .unwrap_or_else(|| panic!("no element `{full}`"))
    }

    fn texts(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect()
    }

    fn surface_audit(rt: &Runtime<DesktopState>) -> Vec<String> {
        rt.a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("t-surf-")))
            .map(|i| format!("{:?} {:?} {}", i.key, i.rule, i.detail))
            .collect()
    }

    #[test]
    fn owner_sees_live_named_controls() {
        let mut rt = run(fixture(&all(true)), 900.0);

        for (key, role, name) in [
            ("go-btn", "button", "Run"),
            ("mine-btn", "button", "Owner only"),
            ("chk-chk", "checkbox", "Include logs"),
            ("pick-opt-0", "radio", "Light"),
            ("name-apply", "button", "Apply Name"),
            ("rows-sel-0", "checkbox", "Select row 1"),
            ("docs-open-btn", "link", "Open example.com"),
        ] {
            let e = find(&rt, key);
            assert_eq!(e.role, role, "{key}");
            assert_eq!(e.label.as_deref(), Some(name), "{key}");
            assert!(!e.disabled, "{key} must be live for the owner");
        }
        assert!(
            !texts(&rt).iter().any(|t| t.contains("can use this")),
            "no lock text for the owner"
        );
        assert!(texts(&rt).iter().any(|t| t == "Pi is waiting for you"));
        let audit = surface_audit(&rt);
        assert!(audit.is_empty(), "a11y issues: {audit:#?}");

        rt.click(&format!("t-surf-{SID}-chk-chk"));
        assert_eq!(
            rt.state.surface_pending.get(SID).and_then(|p| p.get("/ok")),
            Some(&Value::Bool(true))
        );
        rt.click(&format!("t-surf-{SID}-go-btn"));
        assert!(rt.state.surface_confirm.is_some(), "confirm opens");
        assert_eq!(find(&rt, "go-confirm-yes").label.as_deref(), Some("Yes"));
        assert_eq!(
            find(&rt, "go-confirm-cancel").label.as_deref(),
            Some("Cancel")
        );
    }

    #[test]
    fn viewer_sees_disabled_controls_and_the_reason() {
        let mut rt = run(fixture(&all(false)), 900.0);

        for key in [
            "go-btn",
            "mine-btn",
            "chk-chk",
            "pick-opt-0",
            "name-apply",
            "rows-sel-0",
        ] {
            assert!(find(&rt, key).disabled, "{key} must be off for a viewer");
        }
        assert!(
            texts(&rt)
                .iter()
                .any(|t| t == "Only guests who can steer and the owner can use this"),
            "the footer names who can use the card: {:?}",
            texts(&rt)
        );
        assert!(
            !texts(&rt).iter().any(|t| t == "Pi is waiting for you"),
            "a locked card does not say it waits for this person"
        );
        let audit = surface_audit(&rt);
        assert!(audit.is_empty(), "a11y issues: {audit:#?}");

        let _ = rt.try_click(&format!("t-surf-{SID}-chk-chk"));
        let _ = rt.try_click(&format!("t-surf-{SID}-go-btn"));
        assert!(
            rt.state
                .surface_pending
                .get(SID)
                .is_none_or(HashMap::is_empty)
        );
        assert!(rt.state.surface_confirm.is_none(), "a press does nothing");
    }

    #[test]
    fn one_locked_control_says_why_under_it() {
        let mut can = all(true);
        can.retain(|(id, _)| *id != "mine");
        can.push(("mine", false));
        let rt = run(fixture(&can), 900.0);

        let mine = find(&rt, "mine-btn");
        assert!(mine.disabled);
        assert_eq!(
            mine.description.as_deref(),
            Some("Only the owner can use this")
        );
        assert!(find(&rt, "mine-why").rect[2] > 0.0);
        assert!(!find(&rt, "go-btn").disabled);
        assert!(
            !texts(&rt)
                .iter()
                .any(|t| t.contains("guests who can steer"))
        );
    }

    #[test]
    fn extension_fallback_names_the_component_and_offers_no_control() {
        let rt = run(fixture(&all(true)), 900.0);
        let all_text = texts(&rt);
        assert!(
            all_text
                .iter()
                .any(|t| t
                    .contains("cannot draw the extension component \u{201c}x.acme.Chart\u{201d}")),
            "{all_text:?}"
        );
        assert!(all_text.iter().any(|t| t == "Chart: 3 bars"));
        assert!(
            all_text
                .iter()
                .any(|t| t.contains("cannot draw the component \u{201c}Timeline\u{201d}"))
        );
        assert!(all_text.iter().any(|t| t == "Step 1, then step 2"));

        for part in ["chart", "future"] {
            let prefix = format!("t-surf-{SID}-{part}-");
            let controls: Vec<_> = rt
                .elements()
                .into_iter()
                .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with(&prefix)))
                .filter(|e| e.focusable || matches!(e.role, "button" | "link" | "checkbox"))
                .map(|e| e.key)
                .collect();
            assert!(controls.is_empty(), "{part}: {controls:?}");
        }
    }

    #[test]
    fn narrow_card_keeps_every_part_inside() {
        for (who, surface) in [
            ("owner", fixture(&all(true))),
            ("viewer", fixture(&all(false))),
        ] {
            let rt = run(surface, 360.0);
            crate::text_flow::check::assert_no_horizontal_overflow(&rt, "t-surf-", who);
        }
    }

    /// Prints the role, name, state, and text of each part of the card as owner, viewer, and
    /// with one locked control: `cargo test -p pp-desktop surface_semantics -- --ignored --nocapture`.
    #[test]
    #[ignore = "evidence dump"]
    fn dump_surface_semantics() {
        let mut partly = all(true);
        partly.retain(|(id, _)| *id != "mine");
        partly.push(("mine", false));
        for (who, can) in [
            ("owner", all(true)),
            ("viewer", all(false)),
            ("partly locked", partly),
        ] {
            println!("== {who}");
            let rt = run(fixture(&can), 900.0);
            for e in rt.elements() {
                let Some(key) = e.key.as_deref().and_then(|k| k.strip_prefix("t-surf-s1-")) else {
                    continue;
                };
                if e.exiting || (e.role == "group" && e.label.is_none() && e.text.is_none()) {
                    continue;
                }
                println!(
                    "{key:<22} role={:<10} name={:?} disabled={} focusable={} why={:?} text={:?}",
                    e.role,
                    e.accessible_name.unwrap_or_default(),
                    e.disabled,
                    e.focusable,
                    e.description.unwrap_or_default(),
                    e.text.unwrap_or_default()
                );
            }
            for t in texts(&rt) {
                if t.starts_with("Only ")
                    || t.starts_with("The desktop app")
                    || t.starts_with("Pi is")
                {
                    println!("  line: {t}");
                }
            }
        }
    }

    #[test]
    fn control_state_matches_the_web_rules() {
        let open = fixture(&[("go", true), ("mine", false)]);
        assert_eq!(
            control_state(&open, "go"),
            ControlState {
                enabled: true,
                why: String::new()
            }
        );
        assert_eq!(
            control_state(&open, "mine").why,
            "Only the owner can use this"
        );
        assert_eq!(
            control_state(&open, "chk").why,
            "Only guests who can steer and the owner can use this"
        );

        let locked = fixture(&all(false));
        assert_eq!(
            control_state(&locked, "go").why,
            "",
            "the footer says it once"
        );
        assert!(locked_for(&locked).is_some());

        let mut ended = fixture(&all(true));
        ended.status = "done".into();
        assert!(!control_state(&ended, "go").enabled);
        assert!(locked_for(&ended).is_none());

        assert_eq!(who_word("requester", "Sam"), "Sam and the owner");
        assert_eq!(
            who_word("requester", ""),
            "the person Pi works for and the owner"
        );
        assert_eq!(who_word("anyone", ""), "someone else");
        assert_eq!(who_word("owner", "Sam"), "the owner");
    }

    fn link_card(components: Vec<(&str, Value)>) -> SurfaceView {
        let mut s = fixture(&all(true));
        s.components = components
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        s.fallbacks.clear();
        s
    }

    #[test]
    fn t29_sec14_user_info_and_http_are_refused_for_cards() {
        for bad in [
            "http://example.com/docs",
            "HTTP://example.com/docs",
            "https://user:pass@example.com/docs",
            "https://user@example.com/docs",
            "https://:pass@example.com/docs",
            "https://@example.com/docs",
            "https://example.com/a\x00b",
            "https://example.com/a\tb",
            "https://example.com:99999/docs",
            "javascript:alert(1)",
            "file:///etc/passwd",
        ] {
            assert_eq!(extract_https_host(bad), None, "must refuse {bad:?}");
        }

        assert_eq!(
            extract_https_host("HTTPS://Example.COM/docs"),
            Some((
                "https://example.com/docs".to_string(),
                "example.com".to_string()
            )),
            "uppercase HTTPS must parse and normalize"
        );

        let card = link_card(vec![
            (
                "root",
                json!({
                    "type": "Column",
                    "children": ["btn_http", "btn_userinfo", "btn_upper", "img_http", "img_userinfo"]
                }),
            ),
            (
                "btn_http",
                json!({
                    "type": "Button",
                    "label": "Plain HTTP",
                    "action": { "open": { "url": "http://example.com/docs" } }
                }),
            ),
            (
                "btn_userinfo",
                json!({
                    "type": "Button",
                    "label": "Creds",
                    "action": { "open": { "url": "https://u:p@example.com/docs" } }
                }),
            ),
            (
                "btn_upper",
                json!({
                    "type": "Button",
                    "label": "Upper",
                    "action": { "open": { "url": "HTTPS://Example.COM/docs" } }
                }),
            ),
            (
                "img_http",
                json!({
                    "type": "Image",
                    "url": "http://example.com/pic.png",
                    "alt": "HTTP image"
                }),
            ),
            (
                "img_userinfo",
                json!({
                    "type": "Image",
                    "url": "https://u:p@example.com/pic.png",
                    "alt": "Creds image"
                }),
            ),
        ]);
        let mut rt = run(card, 900.0);

        assert!(find(&rt, "btn_http-open-btn-disabled").disabled);
        assert!(find(&rt, "btn_userinfo-open-btn-disabled").disabled);
        assert!(find(&rt, "img_http-img-alt").rect[2] > 0.0);
        assert!(find(&rt, "img_userinfo-img-alt").rect[2] > 0.0);

        let upper = find(&rt, "btn_upper-open-btn");
        assert_eq!(upper.role, "link");
        assert_eq!(upper.label.as_deref(), Some("Open example.com"));
        rt.click(&format!("t-surf-{SID}-btn_upper-open-btn"));
        assert_eq!(rt.take_url_requests(), ["https://example.com/docs"]);
    }

    #[test]
    fn t29_sec14_punycode_host_label() {
        let (href, host) = extract_https_host("https://\u{0430}pple.com/login")
            .expect("Cyrillic homograph host parses to punycode");
        assert!(host.starts_with("xn--"), "label must be punycode: {host}");
        assert_eq!(host, "xn--pple-43d.com");
        assert_eq!(href, "https://xn--pple-43d.com/login");

        assert_eq!(
            extract_https_host("https://b\u{00fc}cher.example:8443/book"),
            Some((
                "https://xn--bcher-kva.example:8443/book".to_string(),
                "xn--bcher-kva.example:8443".to_string()
            ))
        );
        assert_eq!(
            extract_https_host("https://example.com:443/default-port"),
            Some((
                "https://example.com/default-port".to_string(),
                "example.com".to_string()
            ))
        );
        assert_eq!(
            extract_https_host("https://good.com\\.evil.com/"),
            Some((
                "https://good.com/.evil.com/".to_string(),
                "good.com".to_string()
            ))
        );

        let card = link_card(vec![
            (
                "root",
                json!({
                    "type": "Column",
                    "children": ["homograph", "pic", "slash"]
                }),
            ),
            (
                "homograph",
                json!({
                    "type": "Button",
                    "label": "Sign in",
                    "action": { "open": { "url": "https://\u{0430}pple.com/login" } }
                }),
            ),
            (
                "pic",
                json!({
                    "type": "Image",
                    "url": "https://\u{0430}pple.com/logo.png"
                }),
            ),
            (
                "slash",
                json!({
                    "type": "Button",
                    "label": "Slash",
                    "action": { "open": { "url": "https://good.com\\.evil.com/" } }
                }),
            ),
        ]);
        let mut rt = run(card, 900.0);

        let homograph = find(&rt, "homograph-open-btn");
        assert_eq!(homograph.label.as_deref(), Some("Open xn--pple-43d.com"));
        rt.click(&format!("t-surf-{SID}-homograph-open-btn"));
        assert_eq!(rt.take_url_requests(), ["https://xn--pple-43d.com/login"]);

        let pic = find(&rt, "pic-img-link");
        assert_eq!(pic.label.as_deref(), Some("Image from xn--pple-43d.com"));
        rt.click(&format!("t-surf-{SID}-pic-img-link"));
        assert_eq!(rt.take_url_requests(), ["https://xn--pple-43d.com/logo.png"]);

        let slash = find(&rt, "slash-open-btn");
        assert_eq!(slash.label.as_deref(), Some("Open good.com"));
        rt.click(&format!("t-surf-{SID}-slash-open-btn"));
        assert_eq!(rt.take_url_requests(), ["https://good.com/.evil.com/"]);
    }

    #[test]
    fn p112_pending_value_clears_by_server_rev_not_every_view() {
        let mut rt = run(fixture(&all(true)), 900.0);
        rt.click(&format!("t-surf-{SID}-chk-chk"));
        rt.frame(2.0);
        assert!(rt.state.surface_is_busy(SID, "/ok"));
        assert_eq!(
            rt.state.surface_pending.get(SID).and_then(|p| p.get("/ok")),
            Some(&Value::Bool(true))
        );

        // A view of the old revision keeps the optimistic value.
        rt.update(|st, _| st.prune_surface_pending());
        assert_eq!(
            rt.state.surface_pending.get(SID).and_then(|p| p.get("/ok")),
            Some(&Value::Bool(true)),
            "a view before the server accepted the set must not drop it"
        );

        // The accepted revision has not arrived on the surface yet.
        rt.update(|st, _| {
            st.apply_backend_event(crate::worker::BackendEvent::SurfaceActed {
                conv_id: ROOM,
                surface_id: SID.into(),
                rev: 2,
            });
        });
        assert!(!rt.state.surface_is_busy(SID, "/ok"));
        assert_eq!(
            rt.state.surface_pending.get(SID).and_then(|p| p.get("/ok")),
            Some(&Value::Bool(true)),
            "pending stays until the view reaches the accepted rev"
        );

        // The surface reaches rev 2: the value is cleared.
        rt.update(|st, _| {
            if let Some(room) = st.app.rooms.get_mut(&ROOM)
                && let Some(surface) = room.surfaces.get_mut(SID)
            {
                surface.rev = 2;
            }
            st.prune_surface_pending();
        });
        assert!(
            rt.state
                .surface_pending
                .get(SID)
                .is_none_or(HashMap::is_empty),
            "the server rev clears the pending value"
        );
    }

    #[test]
    fn p112_failed_action_clears_pending_and_shows_error_line() {
        let mut rt = run(fixture(&all(true)), 900.0);
        rt.click(&format!("t-surf-{SID}-chk-chk"));
        rt.frame(2.0);
        assert!(rt.state.surface_pending.contains_key(SID));
        rt.update(|st, _| {
            st.apply_backend_event(crate::worker::BackendEvent::SurfaceActionFailed {
                conv_id: ROOM,
                surface_id: SID.into(),
                error: "That did not work".into(),
            });
        });
        assert!(
            rt.state
                .surface_pending
                .get(SID)
                .is_none_or(HashMap::is_empty),
            "a failed request drops its pending value"
        );
        assert!(!rt.state.surface_is_busy(SID, "/ok"));
        rt.invalidate();
        rt.frame(2.5);
        let err = find(&rt, "error");
        assert_eq!(err.role, "alert");
        assert!(
            texts(&rt)
                .iter()
                .any(|t| t == "That did not work"),
            "the error line shows the failure: {:?}",
            texts(&rt)
        );
    }
}
