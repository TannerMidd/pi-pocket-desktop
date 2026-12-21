//! Auxiliary Design Canvas views and docks:
//! - Compare versions side-by-side PNG viewer with swap (P-221)
//! - Deck slide navigation bar & Present in Browser hand-off (P-222)
//! - Native Text edits dock (P-224)
//! - Native Tweaks dock with manifest controls & server persistence (P-225)

use pp_protocol::types::{ConversationId, DesignArtifactSummary};
use rune::{Align, Color, Cursor, El, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};
use serde_json::{Map, Value};

use crate::app_state::{
    DesignCanvasDock, DesignTextEdit, DesignTweakKind, DesignTweakKnob, DesktopState,
    coerce_tweak_value, design_preview_cache_key, format_tweak_display, is_valid_tweak_name,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};

use super::header::design_browser_url;
use super::widgets::{pill_badge, small_action_btn};
use super::{
    format_raw_tweaks_for_pi, format_text_edits_for_pi, format_tweaks_for_pi, parse_hex_color,
};

// ─── P-221: Compare versions (side by side, swap) ───────────────────────────

#[allow(clippy::too_many_arguments)]
pub(super) fn render_compare_view(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &DesignArtifactSummary,
    canvas_bg: Color,
    canvas_fg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut versions: Vec<u32> = art.versions.iter().map(|v| v.version).collect();
    versions.sort_unstable();
    versions.dedup();
    let latest = art.latest_version();
    let left_v = if versions.contains(&s.design.compare.left) {
        s.design.compare.left
    } else {
        versions
            .iter()
            .rev()
            .copied()
            .find(|&v| v != latest)
            .unwrap_or(latest)
    };
    let right_v = if versions.contains(&s.design.compare.right) && s.design.compare.right != left_v
    {
        s.design.compare.right
    } else {
        versions
            .iter()
            .rev()
            .copied()
            .find(|&v| v != left_v)
            .unwrap_or(latest)
    };

    let bar = row()
        .key("design-compare-bar")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            text(format!("Comparing v{left_v} and v{right_v}"))
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(
            row()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(
                    small_action_btn(
                        "design-compare-swap",
                        &icons::RELOAD,
                        "Swap",
                        false,
                        k,
                        t,
                        |st: &mut DesktopState| {
                            st.swap_design_compare();
                        },
                    )
                    .help("Swap the two versions"),
                )
                .child(small_action_btn(
                    "design-compare-close",
                    &icons::CLOSE,
                    "Close compare",
                    false,
                    k,
                    t,
                    |st: &mut DesktopState| {
                        st.close_design_compare();
                    },
                )),
        );

    let left_pane = render_compare_pane(
        s, conv_id, art, "Before", "before", left_v, right_v, &versions, true, canvas_bg,
        canvas_fg, k, t,
    );
    let right_pane = render_compare_pane(
        s, conv_id, art, "After", "after", right_v, left_v, &versions, false, canvas_bg, canvas_fg,
        k, t,
    );

    col()
        .key("design-compare-view")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(bar)
        .child(
            row()
                .key("design-compare-panes")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .child(left_pane)
                .child(right_pane),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_compare_pane(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &DesignArtifactSummary,
    side_label: &str,
    side_key: &str,
    version: u32,
    other_version: u32,
    versions: &[u32],
    is_left: bool,
    canvas_bg: Color,
    canvas_fg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let vp_api = s.design.effective_viewport_api_str();
    let slide = art.is_deck().then_some(s.design.deck_slide.max(1));
    let tweaks = s.design.active_tweaks_value(conv_id, &art.id);
    let cache_key =
        design_preview_cache_key(conv_id, &art.id, version, &vp_api, slide, tweaks.as_ref());

    let mut picker = row()
        .key(format!("design-compare-pick-{side_key}"))
        .role("group")
        .label(format!("Version for {side_label}"))
        .min_w(0.0)
        .gap(4.0)
        .flex_wrap()
        .items_center();

    for &v in versions.iter().rev() {
        let is_sel = v == version;
        let is_other = v == other_version;
        let pill = el()
            .key(format!("design-compare-{side_key}-v{v}"))
            .min_w(26.0)
            .h(24.0)
            .px(7.0)
            .center()
            .radius(t.r_control)
            .fill(if is_sel {
                t.brand_soft
            } else if is_other {
                t.well
            } else {
                t.card
            })
            .border(1.0, if is_sel { t.brand.alpha(0.5) } else { t.hair })
            .child(
                text(format!("v{v}"))
                    .font(TextStyle::new(10.5, 600.0).mono().lh(13.0))
                    .color(if is_sel {
                        t.brand
                    } else if is_other {
                        t.faint
                    } else {
                        t.text
                    }),
            );
        if is_other {
            picker = picker.child(sheet_button(
                pill,
                format!("v{v} ({side_label}, shown on other side)"),
                true,
                k,
                |_| {},
            ));
        } else {
            picker = picker.child(sheet_toggle(
                pill,
                format!("v{v} ({side_label})"),
                None,
                is_sel,
                k,
                move |st: &mut DesktopState| {
                    if is_left {
                        st.set_design_compare_versions(v, other_version);
                    } else {
                        st.set_design_compare_versions(other_version, v);
                    }
                },
            ));
        }
    }

    let head = row()
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(pill_badge(
                    side_label,
                    t.brand,
                    t.brand_soft,
                    t.brand.alpha(0.35),
                    k,
                    t,
                ))
                .child(
                    text(format!("v{version}"))
                        .font(TextStyle::new(11.0, 620.0).mono().lh(14.0))
                        .color(t.text),
                ),
        )
        .child(
            col()
                .key(format!("design-compare-scroll-{side_key}"))
                .w_full()
                .min_w(0.0)
                .max_h(84.0)
                .scroll(rune::ScrollSpec::default())
                .child(picker.w_full())
                .pocket_scroll_bar(k),
        );
    let frame = col().w_full().min_w(0.0).h(300.0).fill(canvas_bg);
    let slot = if is_left {
        crate::app_state::DesignSlot::Before
    } else {
        crate::app_state::DesignSlot::After
    };
    let spec = s.design_artifact_spec(conv_id, art, version, slot);
    let active_frame = s.design.render.frame(&spec);
    let saved = s.decoded_images.get(&cache_key);
    let content = if active_frame.is_none()
        && s.design_render_available()
        && (saved.is_none() || s.design.render.error(&spec).is_none())
    {
        frame
            .fill(t.well)
            .child(super::preview::waiting(s, spec, k, t))
    } else if let Some(img) = active_frame.map(|f| &f.image).or(saved) {
        crate::ui::motion::loaded(
            frame
                .key(format!("design-compare-img-{side_key}-{cache_key}"))
                .padding(8.0)
                .child(super::canvas::preview_image(
                    el().w_full().h_full().min_w(0.0).min_h(0.0),
                    img,
                    s.design.zoom,
                    &format!("design-compare-zoom-{side_key}"),
                    k,
                    t,
                )),
        )
    } else {
        frame.padding(16.0).center().child(
            text(format!(
                "No saved PNG for v{version} at this size. Live preview is unavailable."
            ))
            .font(k.ty.small)
            .color(canvas_fg)
            .w_full()
            .align(Align::Center)
            .flow(),
        )
    };

    col()
        .key(format!("design-compare-pane-{side_key}"))
        .flex_basis(260.0)
        .grow(1.0)
        .fluid()
        .radius(t.r_card)
        .border(1.0, t.hair_strong)
        .clip_rounded(t.r_card)
        .child(head)
        .child(content)
}

// ─── P-222: Deck slides bar & Present in Browser hand-off ───────────────────

pub(super) fn render_deck_bar(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &DesignArtifactSummary,
    active_version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slide = s.design.deck_slide.max(1);
    let total = s
        .design
        .deck_slide_count_by_key
        .get(&(conv_id, art.id.clone(), active_version))
        .copied()
        .filter(|&n| n > 0);
    let can_prev = slide > 1;
    let can_next = total.is_none_or(|n| slide < n);

    let prev_btn = sheet_button(
        el().key("design-deck-prev")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .help("Previous slide")
            .child(
                icons::svg(&icons::BACK, 13.0, if can_prev { t.text } else { t.faint })
                    .a11y_hidden(),
            ),
        "Previous slide",
        !can_prev,
        k,
        move |st: &mut DesktopState| {
            st.select_design_slide(slide.saturating_sub(1));
        },
    );

    let next_btn = sheet_button(
        el().key("design-deck-next")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(t.card_raised)
            .help("Next slide")
            .child(
                icons::svg(
                    &icons::CHEVRON_RIGHT,
                    13.0,
                    if can_next { t.text } else { t.faint },
                )
                .a11y_hidden(),
            ),
        "Next slide",
        !can_next,
        k,
        move |st: &mut DesktopState| {
            st.select_design_slide(slide.saturating_add(1));
        },
    );

    let slide_text = match total {
        Some(n) => format!("Slide {slide} / {n}"),
        None => format!("Slide {slide}"),
    };

    let mut nav = row()
        .min_w(0.0)
        .gap(5.0)
        .flex_wrap()
        .items_center()
        .child(prev_btn)
        .child(
            text(slide_text)
                .key("design-deck-counter")
                .font(TextStyle::new(11.0, 600.0).mono().lh(14.0))
                .color(t.text),
        );

    if let Some(count) = total
        && (2..=12).contains(&count)
    {
        for idx in 1..=count {
            let is_cur = idx == slide;
            let chip = el()
                .key(format!("design-deck-slide-{idx}"))
                .min_w(24.0)
                .h(24.0)
                .px(6.0)
                .center()
                .radius(t.r_control)
                .fill(if is_cur { t.brand_soft } else { t.card })
                .border(1.0, if is_cur { t.brand.alpha(0.5) } else { t.hair })
                .child(
                    text(idx.to_string())
                        .font(TextStyle::new(10.5, 600.0).mono().lh(13.0))
                        .color(if is_cur { t.brand } else { t.muted }),
                );
            nav = nav.child(sheet_toggle(
                chip,
                format!("{idx}, slide {idx}"),
                None,
                is_cur,
                k,
                move |st: &mut DesktopState| {
                    st.select_design_slide(idx);
                },
            ));
        }
    } else if total.is_some_and(|n| n > 12) {
        let key = (conv_id, art.id.clone(), active_version);
        let field_key = key.clone();
        let submit_key = key.clone();
        let empty = TextEdit::default();
        let value = s
            .design
            .review_drafts
            .get(&key)
            .map_or(&empty, |d| &d.slide_number);
        let number = TextInput::new(value)
            .label("Slide number")
            .placeholder("Slide #")
            .width(Some(84.0))
            .on_edit(move |st: &mut DesktopState| {
                &mut st
                    .design
                    .review_drafts
                    .entry(field_key.clone())
                    .or_default()
                    .slide_number
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                st.jump_to_design_slide(&submit_key);
            })
            .build(k)
            .key("design-deck-number");
        nav = nav.child(number).child(small_action_btn(
            "design-deck-go",
            &icons::CHEVRON_RIGHT,
            "Go to slide",
            false,
            k,
            t,
            move |st| st.jump_to_design_slide(&key),
        ));
    }

    nav = nav.child(next_btn);

    let browser_url =
        design_browser_url(&s.app.server_url, conv_id, Some(art), Some(active_version));
    let native_btn = super::widgets::small_action_btn_tx(
        super::present::TRIGGER,
        &icons::EYE,
        "Present",
        true,
        k,
        t,
        super::present::open,
    );
    let present_body = row()
        .key("design-deck-present")
        .min_w(24.0)
        .h(26.0)
        .px(8.5)
        .gap(5.0)
        .items_center()
        .fluid()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .help("Open live full-screen presentation in your browser")
        .hit()
        .child(icons::svg(&icons::EXTERNAL, 12.5, t.muted).a11y_hidden())
        .child(
            text("Present in Browser")
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        );
    let present_btn = headless::Button::new(kit_focus_ring(present_body, k))
        .label("Present in Browser")
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            let Some(url) = browser_url.as_deref() else {
                st.app
                    .push_notice("error", "No valid server address to open in browser.");
                return;
            };
            if let Err(err) = tx.open_url(url) {
                st.app
                    .push_notice("error", format!("Could not open browser: {err}"));
            }
        })
        .build();

    row()
        .key("design-deck-bar")
        .role("group")
        .label("Slides")
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(nav)
        .child(native_btn)
        .child(present_btn)
}

// ─── P-224: Native Text edits dock ──────────────────────────────────────────

pub(super) fn render_text_edits_dock(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &DesignArtifactSummary,
    version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let can_edit = s.design_system_can_edit();
    let edit_key = (conv_id, art.id.clone(), version);
    let edits: &[DesignTextEdit] = s
        .design
        .text_edits_by_key
        .get(&edit_key)
        .map_or(&[], Vec::as_slice);

    let mut header_actions = row().min_w(0.0).gap(6.0).flex_wrap().items_center();
    if can_edit && !edits.is_empty() {
        let discard_key = edit_key.clone();
        header_actions = header_actions.child(small_action_btn(
            "design-edits-discard",
            &icons::TRASH,
            "Discard",
            false,
            k,
            t,
            move |st: &mut DesktopState| {
                if super::can_submit_review(st, &discard_key) {
                    st.design.text_edits_by_key.remove(&discard_key);
                }
            },
        ));
    }
    header_actions = header_actions.child(sheet_button(
        el().key("design-edits-close")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help("Close Text edits")
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
        "Close Text edits",
        false,
        k,
        |st: &mut DesktopState| {
            st.design.canvas_dock = DesignCanvasDock::None;
        },
    ));

    let mut dock = col()
        .key("design-edits-dock")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(
                    row()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::EDIT, 13.5, t.brand).a11y_hidden())
                        .child(text("Text edits").font(k.ty.small_medium).color(t.text))
                        .child(pill_badge(
                            edits.len().to_string(),
                            t.muted,
                            t.well,
                            t.hair,
                            k,
                            t,
                        )),
                )
                .child(header_actions),
        );

    if can_edit {
        let empty = TextEdit::default();
        let draft = s.design.review_drafts.get(&edit_key);
        let submit_key = edit_key.clone();
        let selector_key = edit_key.clone();
        let before_key = edit_key.clone();
        let after_key = edit_key.clone();
        let sel_input = TextInput::new(draft.map_or(&empty, |d| &d.selector))
            .label("Element selector or data-pid")
            .placeholder("Selector or data-pid (e.g. h1.hero or hero-title)")
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                &mut st
                    .design
                    .review_drafts
                    .entry(selector_key.clone())
                    .or_default()
                    .selector
            })
            .build(k)
            .key("design-edit-selector");
        let before_input = TextInput::new(draft.map_or(&empty, |d| &d.before))
            .label("Text before")
            .placeholder("Current text on the page")
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                &mut st
                    .design
                    .review_drafts
                    .entry(before_key.clone())
                    .or_default()
                    .before
            })
            .build(k)
            .key("design-edit-before");
        let after_input = TextInput::new(draft.map_or(&empty, |d| &d.after))
            .label("Text after")
            .placeholder("Replacement text")
            .width(None)
            .on_edit(move |st: &mut DesktopState| {
                &mut st
                    .design
                    .review_drafts
                    .entry(after_key.clone())
                    .or_default()
                    .after
            })
            .build(k)
            .key("design-edit-after");

        dock = dock.child(
            col()
                .key("design-edits-form")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(sel_input)
                .child(before_input)
                .child(after_input)
                .children(
                    s.design
                        .render
                        .live
                        .as_ref()
                        .and_then(|live| live.frame.as_ref())
                        .map(|frame| super::live::text_controls(frame.serial, k, t)),
                )
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .justify_between()
                        .flex_wrap()
                        .gap(6.0)
                        .items_center()
                        .child(
                            text("Choose Pick text in the preview, or enter a target below.")
                                .font(k.ty.small)
                                .color(t.muted)
                                .grow(1.0)
                                .fluid()
                                .flow(),
                        )
                        .child(small_action_btn(
                            "design-edits-add",
                            &icons::PLUS,
                            "Queue edit",
                            false,
                            k,
                            t,
                            move |st: &mut DesktopState| {
                                if !super::can_submit_review(st, &submit_key) {
                                    return;
                                }
                                let draft = st
                                    .design
                                    .review_drafts
                                    .entry(submit_key.clone())
                                    .or_default();
                                let raw_sel = draft.selector.text.trim().to_string();
                                let before = draft.before.text.trim().to_string();
                                let after = draft.after.text.trim().to_string();
                                if before.is_empty() || after.is_empty() {
                                    st.app.push_notice(
                                        "warning",
                                        "Enter both the current text and replacement text.",
                                    );
                                    return;
                                }
                                if before == after {
                                    st.app.push_notice(
                                        "warning",
                                        "Replacement text matches the current text.",
                                    );
                                    return;
                                }
                                let (selector, pid) = if let Some(picked) = draft
                                    .picked
                                    .take()
                                    .filter(|(selector, _)| selector == &raw_sel)
                                {
                                    picked
                                } else if raw_sel.is_empty() {
                                    ("body".to_string(), None)
                                } else if raw_sel
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                                    && !raw_sel.contains('.')
                                {
                                    (format!("[data-pid=\"{raw_sel}\"]"), Some(raw_sel))
                                } else {
                                    (raw_sel, None)
                                };
                                draft.selector.clear();
                                draft.before.clear();
                                draft.after.clear();
                                st.add_design_text_edit_for(
                                    conv_id,
                                    submit_key.1.clone(),
                                    version,
                                    DesignTextEdit {
                                        selector,
                                        pid,
                                        before,
                                        after,
                                    },
                                );
                            },
                        )),
                ),
        );
    } else {
        dock = dock.child(
            text("Nobody has edited text here.")
                .font(k.ty.small)
                .color(t.muted)
                .w_full()
                .flow(),
        );
    }

    if edits.is_empty() {
        dock = dock.child(
            text("No text edits queued for this version.")
                .font(k.ty.small)
                .color(t.faint)
                .w_full()
                .flow(),
        );
    } else {
        for (idx, edit) in edits.iter().enumerate() {
            let mut item = row()
                .key(format!("design-edit-item-{idx}"))
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .gap(8.0)
                .items_start()
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    col()
                        .grow(1.0)
                        .fluid()
                        .gap(2.0)
                        .child(
                            text(&edit.selector)
                                .font(TextStyle::new(10.0, 560.0).mono().lh(13.0))
                                .color(t.link)
                                .truncate()
                                .fluid(),
                        )
                        .child(
                            text(format!("Before: {}", edit.before))
                                .font(k.ty.small)
                                .color(t.muted)
                                .w_full()
                                .flow(),
                        )
                        .child(
                            text(format!("After: {}", edit.after))
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .w_full()
                                .flow(),
                        ),
                );
            if can_edit {
                let rm_key = edit_key.clone();
                let original = edit.clone();
                item = item.child(sheet_button(
                    el().key(format!("design-edit-rm-{idx}"))
                        .size(24.0, 24.0)
                        .center()
                        .radius(t.r_control)
                        .fill(Color::TRANSPARENT)
                        .hover_fill(t.err_soft)
                        .help("Leave this one out of the message")
                        .child(icons::svg(&icons::CLOSE, 12.0, t.muted).a11y_hidden()),
                    "Leave this one out of the message",
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        if super::can_submit_review(st, &rm_key)
                            && let Some(list) = st.design.text_edits_by_key.get_mut(&rm_key)
                            && list.get(idx) == Some(&original)
                        {
                            list.remove(idx);
                        }
                    },
                ));
            }
            dock = dock.child(item);
        }

        if can_edit {
            let title_owned = if art.title.is_empty() {
                art.id.clone()
            } else {
                art.title.clone()
            };
            let aid_apply = art.id.clone();
            let edits_cloned = edits.to_vec();
            let clear_key = edit_key;
            dock = dock.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .justify_end()
                    .child(small_action_btn(
                        "design-edits-apply",
                        &icons::SEND,
                        &format!("Apply {} with Pi", edits_cloned.len()),
                        true,
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            if !super::can_submit_review(st, &clear_key)
                                || st.design.text_edits_by_key.get(&clear_key)
                                    != Some(&edits_cloned)
                            {
                                return;
                            }
                            let msg = format_text_edits_for_pi(
                                &title_owned,
                                &aid_apply,
                                version,
                                &edits_cloned,
                            );
                            st.design.text_edits_by_key.remove(&clear_key);
                            st.insert_into_composer(msg);
                            st.app
                                .push_notice("info", "Placed text edits prompt in composer");
                        },
                    )),
            );
        }
    }

    dock
}

// ─── P-225: Native Tweaks dock (`save_design_tweaks`) ───────────────────────

pub(super) fn render_tweaks_dock(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &DesignArtifactSummary,
    version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let can_edit = s.design_system_can_edit();
    let knobs: &[DesignTweakKnob] = s
        .design
        .tweaks_knobs_by_key
        .get(&(conv_id, art.id.clone(), version))
        .map_or(&[], Vec::as_slice);
    let working: Map<String, Value> = s
        .design
        .tweaks_draft_by_key
        .get(&(conv_id, art.id.clone()))
        .cloned()
        .or_else(|| {
            s.design
                .detail_by_key
                .get(&(conv_id, art.id.clone()))
                .and_then(|d| d.tweaks.as_ref())
                .and_then(Value::as_object)
                .cloned()
        })
        .unwrap_or_default();

    let changed_manifest: Vec<(&DesignTweakKnob, &Value)> = knobs
        .iter()
        .filter_map(|knob| {
            let v = working.get(&knob.name)?;
            (v != &knob.default_value).then_some((knob, v))
        })
        .collect();
    let active_count = if !knobs.is_empty() {
        changed_manifest.len()
    } else {
        working.len()
    };

    let mut head_actions = row().min_w(0.0).gap(6.0).flex_wrap().items_center();
    if can_edit && (!working.is_empty() || active_count > 0) {
        let aid_reset = art.id.clone();
        head_actions = head_actions.child(small_action_btn(
            "design-tweaks-reset",
            &icons::RELOAD,
            "Reset",
            false,
            k,
            t,
            move |st: &mut DesktopState| {
                st.reset_design_tweaks(conv_id, aid_reset.clone());
            },
        ));
    }
    head_actions = head_actions.child(sheet_button(
        el().key("design-tweaks-close")
            .size(26.0, 26.0)
            .center()
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help("Close Tweaks")
            .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden()),
        "Close Tweaks",
        false,
        k,
        |st: &mut DesktopState| {
            st.design.canvas_dock = DesignCanvasDock::None;
        },
    ));

    let mut dock = col()
        .key("design-tweaks-dock")
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .justify_between()
                .child(
                    row()
                        .min_w(0.0)
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::SLIDERS, 13.5, t.brand).a11y_hidden())
                        .child(text("Tweaks").font(k.ty.small_medium).color(t.text))
                        .child(pill_badge(
                            active_count.to_string(),
                            t.muted,
                            t.well,
                            t.hair,
                            k,
                            t,
                        )),
                )
                .child(head_actions),
        );

    if !can_edit {
        dock = dock.child(
            text("Tweaks are for people who can steer the session.")
                .font(k.ty.small)
                .color(t.muted)
                .w_full()
                .flow(),
        );
    }

    if knobs.is_empty() && working.is_empty() {
        let title_ask = if art.title.is_empty() {
            art.id.clone()
        } else {
            art.title.clone()
        };
        let aid_ask = art.id.clone();
        dock = dock.child(
            col()
                .key("design-tweaks-empty")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(
                    text("No tweaks on this design. Tweaks are live controls for colors, spacing, and type.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .flow(),
                )
                .child(if can_edit {
                    row().w_full().min_w(0.0).child(small_action_btn(
                        "design-tweaks-ask-pi",
                        &icons::SPARKLE,
                        "Ask Pi for tweaks",
                        false,
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            st.insert_into_composer(format!(
                                "Add tweaks to {title_ask} (artifact `{aid_ask}`): 3 to 8 knobs for the things I would want to adjust, such as the accent color, spacing, and type size, in the design's tweaks manifest."
                            ));
                            st.app
                                .push_notice("info", "Added tweaks request to composer");
                        },
                    ))
                } else {
                    el()
                }),
        );
    } else if !knobs.is_empty() {
        for knob in knobs {
            let current_val = working
                .get(&knob.name)
                .unwrap_or(&knob.default_value)
                .clone();
            dock = dock.child(render_tweak_knob(
                s,
                conv_id,
                &art.id,
                knob,
                &current_val,
                can_edit,
                k,
                t,
            ));
        }
    } else {
        // Saved tweaks exist even without an HTML manifest: display and allow editing/removal.
        for (name, val) in &working {
            let shown = match val {
                Value::String(s) => s.clone(),
                Value::Bool(b) => if *b { "on" } else { "off" }.to_string(),
                other => other.to_string(),
            };
            let aid_rm = art.id.clone();
            let name_rm = name.clone();
            let mut item = row()
                .key(format!("design-tweak-raw-{name}"))
                .w_full()
                .min_w(0.0)
                .padding(7.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text(name)
                        .font(TextStyle::new(10.5, 600.0).mono().lh(13.0))
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(
                    text(shown)
                        .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            if can_edit {
                item = item.child(sheet_button(
                    el().key(format!("design-tweak-raw-rm-{name}"))
                        .size(24.0, 24.0)
                        .center()
                        .radius(t.r_control)
                        .fill(Color::TRANSPARENT)
                        .hover_fill(t.err_soft)
                        .help(format!("Remove tweak {name}"))
                        .child(icons::svg(&icons::CLOSE, 12.0, t.muted).a11y_hidden()),
                    format!("Remove tweak {name}"),
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        if let Some(m) = st
                            .design
                            .tweaks_draft_by_key
                            .get_mut(&(conv_id, aid_rm.clone()))
                        {
                            m.remove(&name_rm);
                        }
                    },
                ));
            }
            dock = dock.child(item);
        }
    }

    // Custom tweak entry (useful when no manifest was loaded or adding a CSS custom property)
    if can_edit {
        let aid_custom = art.id.clone();
        let name_in = TextInput::new(&s.design.tweaks_custom_name_edit)
            .label("Tweak name")
            .placeholder("CSS var or key (e.g. --color-accent)")
            .width(None)
            .on_edit(|st: &mut DesktopState| &mut st.design.tweaks_custom_name_edit)
            .build(k);
        let val_in = TextInput::new(&s.design.tweaks_custom_value_edit)
            .label("Tweak value")
            .placeholder("Value (e.g. #e85d3c or 16px)")
            .width(None)
            .on_edit(|st: &mut DesktopState| &mut st.design.tweaks_custom_value_edit)
            .build(k);
        dock = dock.child(
            row()
                .key("design-tweaks-custom-add")
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(col().flex_basis(140.0).grow(1.0).fluid().child(name_in))
                .child(col().flex_basis(120.0).grow(1.0).fluid().child(val_in))
                .child(small_action_btn(
                    "design-tweaks-add-btn",
                    &icons::PLUS,
                    "Set",
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        let name = st.design.tweaks_custom_name_edit.text.trim().to_string();
                        let raw_val = st.design.tweaks_custom_value_edit.text.trim().to_string();
                        if !is_valid_tweak_name(&name) {
                            st.app.push_notice(
                                "warning",
                                "Use a CSS property (--name) or word for the tweak name.",
                            );
                            return;
                        }
                        if raw_val.is_empty() {
                            st.app.push_notice("warning", "Enter a tweak value.");
                            return;
                        }
                        let val = if raw_val.eq_ignore_ascii_case("true") {
                            Value::Bool(true)
                        } else if raw_val.eq_ignore_ascii_case("false") {
                            Value::Bool(false)
                        } else if let Ok(n) = raw_val.parse::<i64>() {
                            Value::Number(n.into())
                        } else if let Some(n) = raw_val
                            .parse::<f64>()
                            .ok()
                            .and_then(serde_json::Number::from_f64)
                        {
                            Value::Number(n)
                        } else {
                            Value::String(raw_val)
                        };
                        st.set_design_tweak_value(conv_id, aid_custom.clone(), name, val);
                        st.design.tweaks_custom_name_edit.clear();
                        st.design.tweaks_custom_value_edit.clear();
                    },
                )),
        );
    }

    // Footer actions: Save tweaks (`POST .../tweaks`) & Keep these (prompt to Pi)
    if can_edit && (!working.is_empty() || !knobs.is_empty()) {
        let aid_save = art.id.clone();
        let save_label = if s.design.tweaks_saving {
            "Saving…"
        } else {
            "Save tweaks"
        };
        let mut foot = row()
            .key("design-tweaks-footer")
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap()
            .items_center()
            .justify_between()
            .child(
                text("Private to you until you click \"Keep these\".")
                    .font(k.ty.small)
                    .color(t.muted)
                    .grow(1.0)
                    .fluid()
                    .flow(),
            );

        let mut btns =
            row()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(small_action_btn(
                    "design-tweaks-save",
                    &icons::CHECK,
                    save_label,
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.save_design_tweaks_now(conv_id, aid_save.clone());
                    },
                ));

        if active_count > 0 {
            let title_keep = if art.title.is_empty() {
                art.id.clone()
            } else {
                art.title.clone()
            };
            let aid_keep = art.id.clone();
            let knobs_owned: Vec<DesignTweakKnob> = knobs.to_vec();
            let working_owned = working.clone();
            btns = btns.child(small_action_btn(
                "design-tweaks-keep",
                &icons::SEND,
                &format!("Keep these {active_count}"),
                true,
                k,
                t,
                move |st: &mut DesktopState| {
                    let msg = if !knobs_owned.is_empty() {
                        let pairs: Vec<(&DesignTweakKnob, &Value)> = knobs_owned
                            .iter()
                            .filter_map(|kn| {
                                let v = working_owned.get(&kn.name)?;
                                (v != &kn.default_value).then_some((kn, v))
                            })
                            .collect();
                        format_tweaks_for_pi(&title_keep, &aid_keep, version, &pairs)
                    } else {
                        format_raw_tweaks_for_pi(&title_keep, &aid_keep, version, &working_owned)
                    };
                    st.insert_into_composer(msg);
                    st.app
                        .push_notice("info", "Placed tweaks prompt in composer");
                },
            ));
        }

        foot = foot.child(btns);
        dock = dock.child(foot);
    }

    dock
}

#[allow(clippy::too_many_arguments)]
fn render_tweak_knob(
    s: &DesktopState,
    conv_id: ConversationId,
    art_id: &str,
    knob: &DesignTweakKnob,
    current_val: &Value,
    can_edit: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let disp = format_tweak_display(knob, current_val);
    let head = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .justify_between()
        .child(
            text(&knob.label)
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid(),
        )
        .child(
            text(disp)
                .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                .color(t.muted),
        );

    let aid = art_id.to_string();
    let kname = knob.name.clone();
    let knob_clone = knob.clone();

    let control: El = match &knob.kind {
        DesignTweakKind::Toggle => {
            let on = current_val.as_bool().unwrap_or(false);
            let toggle_body = el()
                .key(format!("design-tweak-toggle-{}", knob.name))
                .min_w(48.0)
                .h(24.0)
                .px(8.0)
                .center()
                .radius(t.r_pill)
                .fill(if on { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if on {
                        t.brand.alpha(0.5)
                    } else {
                        t.hair_strong
                    },
                )
                .child(
                    text(if on { "On" } else { "Off" })
                        .font(k.ty.small_medium)
                        .color(if on { t.brand } else { t.muted }),
                );
            if can_edit {
                sheet_toggle(
                    toggle_body,
                    format!("{}, {}", if on { "On" } else { "Off" }, knob.label),
                    None,
                    on,
                    k,
                    move |st: &mut DesktopState| {
                        st.set_design_tweak_value(
                            conv_id,
                            aid.clone(),
                            kname.clone(),
                            Value::Bool(!on),
                        );
                    },
                )
            } else {
                toggle_body
            }
        }
        DesignTweakKind::Range {
            min,
            max,
            step,
            unit: _,
        } => {
            let cur_num = current_val.as_f64().unwrap_or(*min);
            let min_v = *min;
            let max_v = *max;
            let step_v = *step;
            let aid_dec = aid.clone();
            let kname_dec = kname.clone();
            let knob_dec = knob_clone.clone();
            let aid_inc = aid.clone();
            let kname_inc = kname.clone();
            let knob_inc = knob_clone;
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(sheet_button(
                    el().key(format!("design-tweak-dec-{}", knob.name))
                        .size(26.0, 24.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .hover_fill(t.card_raised)
                        .child(text("−").font(k.ty.small_medium).color(t.text)),
                    format!("Decrease {}", knob.label),
                    !can_edit || cur_num <= min_v,
                    k,
                    move |st: &mut DesktopState| {
                        let next = (cur_num - step_v).clamp(min_v, max_v);
                        if let Some(val) = coerce_tweak_value(&knob_dec, &Value::from(next)) {
                            st.set_design_tweak_value(
                                conv_id,
                                aid_dec.clone(),
                                kname_dec.clone(),
                                val,
                            );
                        }
                    },
                ))
                .child(
                    text(format!("{min_v} … {max_v}"))
                        .font(TextStyle::new(10.0, 480.0).mono().lh(13.0))
                        .color(t.faint)
                        .grow(1.0)
                        .align(Align::Center)
                        .fluid(),
                )
                .child(sheet_button(
                    el().key(format!("design-tweak-inc-{}", knob.name))
                        .size(26.0, 24.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.card)
                        .border(1.0, t.hair_strong)
                        .hover_fill(t.card_raised)
                        .child(text("+").font(k.ty.small_medium).color(t.text)),
                    format!("Increase {}", knob.label),
                    !can_edit || cur_num >= max_v,
                    k,
                    move |st: &mut DesktopState| {
                        let next = (cur_num + step_v).clamp(min_v, max_v);
                        if let Some(val) = coerce_tweak_value(&knob_inc, &Value::from(next)) {
                            st.set_design_tweak_value(
                                conv_id,
                                aid_inc.clone(),
                                kname_inc.clone(),
                                val,
                            );
                        }
                    },
                ))
        }
        DesignTweakKind::Select { options } => {
            let cur_str = current_val.as_str().unwrap_or("");
            let mut pills = row()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .flex_wrap()
                .items_center();
            for (oi, opt) in options.iter().enumerate() {
                let is_sel = opt.value == cur_str;
                let aid_o = aid.clone();
                let kname_o = kname.clone();
                let oval = opt.value.clone();
                let body = el()
                    .key(format!("design-tweak-opt-{}-{oi}", knob.name))
                    .min_w(24.0)
                    .h(24.0)
                    .px(7.0)
                    .center()
                    .radius(t.r_control)
                    .fill(if is_sel { t.brand_soft } else { t.card })
                    .border(1.0, if is_sel { t.brand.alpha(0.5) } else { t.hair })
                    .child(
                        text(&opt.label)
                            .font(if is_sel {
                                k.ty.small_medium
                            } else {
                                k.ty.small
                            })
                            .color(if is_sel { t.brand } else { t.text }),
                    );
                pills = pills.child(if can_edit {
                    sheet_toggle(
                        body,
                        format!("{}, {}", opt.label, knob.label),
                        None,
                        is_sel,
                        k,
                        move |st: &mut DesktopState| {
                            st.set_design_tweak_value(
                                conv_id,
                                aid_o.clone(),
                                kname_o.clone(),
                                Value::String(oval.clone()),
                            );
                        },
                    )
                } else {
                    body
                });
            }
            pills
        }
        DesignTweakKind::Color | DesignTweakKind::Text { .. } => {
            let shown = current_val.as_str().unwrap_or("").to_string();
            let edit_key = (conv_id, aid.clone(), kname.clone());
            let temp;
            let edit = match s.design.tweaks_text_edits.get(&edit_key) {
                Some(e) => e,
                None => {
                    temp = TextEdit::new(&shown);
                    &temp
                }
            };
            let edit_key_ed = edit_key.clone();
            let edit_key_ch = edit_key;
            let aid_ch = aid;
            let kname_ch = kname;
            let swatch = matches!(knob.kind, DesignTweakKind::Color).then(|| {
                let col_val = parse_hex_color(&edit.text)
                    .or_else(|| parse_hex_color(&shown))
                    .unwrap_or(t.card_raised);
                el().size(24.0, 24.0)
                    .radius(t.r_control)
                    .fill(col_val)
                    .border(1.0, t.hair_strong)
            });
            let mut r = row().w_full().min_w(0.0).gap(6.0).items_center();
            if let Some(sw) = swatch {
                r = r.child(sw);
            }
            if can_edit {
                r = r.child(
                    col().grow(1.0).fluid().child(
                        TextInput::new(edit)
                            .label(knob.label.clone())
                            .placeholder("Value")
                            .width(None)
                            .on_edit(move |st: &mut DesktopState| {
                                st.design
                                    .tweaks_text_edits
                                    .entry(edit_key_ed.clone())
                                    .or_insert_with(|| TextEdit::new(&shown))
                            })
                            .on_change(move |st: &mut DesktopState, _tx: &mut Tx| {
                                let typed = st
                                    .design
                                    .tweaks_text_edits
                                    .get(&edit_key_ch)
                                    .map(|e| e.text.clone());
                                if let Some(typed) = typed
                                    && let Some(val) =
                                        coerce_tweak_value(&knob_clone, &Value::String(typed))
                                {
                                    st.set_design_tweak_value(
                                        conv_id,
                                        aid_ch.clone(),
                                        kname_ch.clone(),
                                        val,
                                    );
                                }
                            })
                            .build(k),
                    ),
                );
            }
            r
        }
    };

    col()
        .key(format!("design-tweak-knob-{}", knob.name))
        .w_full()
        .min_w(0.0)
        .padding(8.0)
        .gap(5.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(head)
        .child(control)
}
