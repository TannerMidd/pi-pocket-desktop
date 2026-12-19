//! Tool-call extras rendered directly under a tool step's header (visible folded or open):
//!
//! - Artifact call card (`Open <title> · version N →`, P-098) and SVG artifact preview image
//!   using T-60's `preview_svg` / `finish_svg_rasters` font-aware cache path (P-099).
//! - Memory lesson card showing live lesson text, state (pending / approved / proposal), and
//!   owner-only `Approve` / `Discard` actions (P-096).
//! - Browser `"Watch in the browser [· <address>] →"` button opening the Browser inspector tab
//!   (P-097).

use pp_protocol::types::{ConversationId, MemoryLesson};
use pp_state::{AppAction, InspectorTab, RoomState};
use rune::{Cursor, El, SurfaceFit, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};
use serde_json::Value;

use crate::app_state::{DesktopState, Overlay, has_extension_named};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::overlays_parity::{normalize_artifact_kind, open_artifact_in_viewer};
use crate::worker::BackendCommand;

use super::call_has_clipped_args;

fn kit_focus_ring(content: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(content, fr.width, fr.offset)
}

fn is_artifact_call(lower: &str) -> bool {
    matches!(lower, "artifact" | "artifact_inline")
}

fn parse_version(details: &Value) -> Option<u32> {
    details.get("version").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0)
    })
}

fn looks_like_svg(source: &str) -> bool {
    let trimmed = source.trim_start();
    let head: String = trimmed.chars().take(32).collect();
    let head_lower = head.to_ascii_lowercase();
    if head_lower.starts_with("<svg") {
        return true;
    }
    if head_lower.starts_with("<?xml") {
        let probe: String = trimmed.chars().take(512).collect();
        return probe.to_ascii_lowercase().contains("<svg");
    }
    false
}

fn request_artifact_content_once(
    s: &DesktopState,
    conv_id: ConversationId,
    artifact_id: &str,
    version: u32,
) {
    if s.app.demo_mode {
        return;
    }
    let Some(tx) = &s.cmd_tx else {
        return;
    };
    let cache_key = format!("{conv_id}:{artifact_id}:{version}");
    let img_key = format!("artifact:{cache_key}");
    if s.artifact_contents.contains_key(&cache_key)
        || s.decoded_images.contains_key(&img_key)
        || s.image_fetch_failed.contains(&img_key)
    {
        return;
    }
    let inserted = s
        .image_auto_requested
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(img_key);
    if !inserted {
        return;
    }
    let _ = tx.send(BackendCommand::LoadArtifactContent {
        conv_id,
        artifact_id: artifact_id.to_owned(),
        version: version.to_string(),
    });
}

pub(crate) fn request_memory_once(s: &DesktopState, conv_id: ConversationId) {
    if s.app.demo_mode {
        return;
    }
    let Some(tx) = &s.cmd_tx else {
        return;
    };
    let key = format!("memory-load:{conv_id}");
    let inserted = s
        .image_auto_requested
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key);
    if !inserted {
        return;
    }
    let _ = tx.send(BackendCommand::App(AppAction::LoadMemory {
        id: conv_id,
        pending_all: false,
    }));
}

fn render_link_button<F>(
    btn_key: String,
    visible_text: String,
    accessible_name: String,
    help: String,
    k: &Kit,
    t: &PocketTokens,
    on_press: F,
) -> El
where
    F: Fn(&mut DesktopState) + 'static,
{
    let visual = kit_focus_ring(
        row()
            .key(btn_key.clone())
            .w_fit()
            .max_w_full()
            .fluid()
            .min_h(26.0)
            .min_w(24.0)
            .px(8.0)
            .py(3.0)
            .items_center()
            .radius(t.r_control)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .help(help)
            .hit()
            .child(
                text(visible_text)
                    .key(format!("{btn_key}-lbl"))
                    .font(k.ty.small_medium)
                    .color(t.link)
                    .truncate()
                    .fluid(),
            ),
        k,
    );

    headless::Button::new(visual)
        .label(accessible_name)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

#[allow(clippy::too_many_arguments)]
fn render_artifact_extras(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    call_id: &str,
    stable_id: &str,
    args: &Value,
    details: &Value,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<Vec<El>> {
    let artifact_id = details
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())?;

    let conv_id = room.header.id;
    let session_art = room.artifacts.iter().find(|a| a.id == artifact_id);
    let version = parse_version(details)
        .or_else(|| session_art.map(|a| a.current.max(1)))
        .unwrap_or(1);
    let total_versions = session_art
        .map(|a| a.current.max(a.versions).max(version))
        .unwrap_or(version);
    let title = details
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            session_art
                .map(|a| a.title.trim())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            args.get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(artifact_id);
    let raw_type = session_art
        .map(|a| a.r#type.as_str())
        .filter(|ty| !ty.trim().is_empty())
        .or_else(|| details.get("type").and_then(Value::as_str))
        .or_else(|| args.get("type").and_then(Value::as_str))
        .unwrap_or("html");
    let is_svg = normalize_artifact_kind(raw_type) == "SVG";

    let mut out = Vec::new();

    if is_svg {
        let cache_key = format!("{conv_id}:{artifact_id}:{version}");
        let img_key = format!("artifact:{cache_key}");
        let svg_source = s
            .artifact_contents
            .get(&cache_key)
            .map(String::as_str)
            .or_else(|| {
                (!call_has_clipped_args(room, entry_id, call_id))
                    .then(|| args.get("content").and_then(Value::as_str))
                    .flatten()
                    .filter(|src| looks_like_svg(src))
            })
            .map(ToOwned::to_owned);

        let decoded_key = if s.decoded_images.contains_key(&img_key) {
            Some(img_key.clone())
        } else if s.decoded_images.contains_key(&cache_key) {
            Some(cache_key.clone())
        } else {
            None
        };

        if let Some(active_key) = decoded_key
            && let Some(img) = s.decoded_images.get(&active_key)
        {
            let box_h = img
                .size()
                .filter(|&[w, h]| w > 0 && h > 0)
                .map(|[w, h]| ((h as f32 / w as f32) * 320.0).clamp(72.0, 220.0))
                .unwrap_or(160.0);

            let btn_key = format!("{pane_key}-tc-{stable_id}-art-svg-preview");
            let lb_key = active_key.clone();
            let lb_title = title.to_owned();
            let lb_svg = svg_source.clone();

            let visual = kit_focus_ring(
                el().key(btn_key.clone())
                    .w_full()
                    .max_w(420.0)
                    .min_w(0.0)
                    .h(box_h)
                    .padding(8.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .hover_fill(k.c.hover)
                    .press_fill(k.c.pressed)
                    .cursor(Cursor::Pointer)
                    .help(format!("Preview SVG: {title}"))
                    .hit()
                    .child(
                        el().key(format!("{btn_key}-img"))
                            .w_full()
                            .h_full()
                            .pixels_fit(img.pixels(), SurfaceFit::Fit),
                    ),
                k,
            );

            let preview_btn = headless::Button::new(visual)
                .label(format!("Preview SVG: {title}"))
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState| {
                    if let Some(ref src) = lb_svg
                        && !st.svg_raster_drawn(&lb_key)
                    {
                        st.preview_svg(lb_key.clone(), src);
                    }
                    st.lightbox_image_key = Some(lb_key.clone());
                    st.lightbox_title = lb_title.clone();
                    st.open_overlay(Overlay::ImageLightbox);
                })
                .build();

            out.push(preview_btn);
        } else {
            request_artifact_content_once(s, conv_id, artifact_id, version);
            if let Some(src) = svg_source {
                let btn_key = format!("{pane_key}-tc-{stable_id}-art-svg-preview");
                let lb_key = img_key;
                let lb_title = title.to_owned();
                let visual = kit_focus_ring(
                    row()
                        .key(btn_key.clone())
                        .w_fit()
                        .max_w_full()
                        .min_h(26.0)
                        .min_w(24.0)
                        .px(9.0)
                        .py(4.0)
                        .gap(6.0)
                        .items_center()
                        .radius(t.r_control)
                        .fill(t.well)
                        .border(1.0, t.hair)
                        .hover_fill(k.c.hover)
                        .press_fill(k.c.pressed)
                        .cursor(Cursor::Pointer)
                        .help(format!("Preview SVG: {title}"))
                        .hit()
                        .child(
                            icons::svg(&icons::EYE, 12.5, t.muted)
                                .key(format!("{btn_key}-ico"))
                                .a11y_hidden(),
                        )
                        .child(
                            text(format!("Preview SVG · {title}"))
                                .key(format!("{btn_key}-lbl"))
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .truncate()
                                .fluid(),
                        ),
                    k,
                );
                let preview_btn = headless::Button::new(visual)
                    .label(format!("Preview SVG: {title}"))
                    .press_on_return(true)
                    .on_press(move |st: &mut DesktopState| {
                        st.preview_svg(lb_key.clone(), &src);
                        st.lightbox_image_key = Some(lb_key.clone());
                        st.lightbox_title = lb_title.clone();
                        st.open_overlay(Overlay::ImageLightbox);
                    })
                    .build();
                out.push(preview_btn);
            }
        }
    }

    let visible_text = format!("Open {title} · version {version} →");
    let open_id = artifact_id.to_owned();
    let open_title = title.to_owned();
    let open_type = raw_type.to_owned();
    let open_btn = render_link_button(
        format!("{pane_key}-tc-{stable_id}-art-open"),
        visible_text.clone(),
        visible_text,
        format!("Open artifact {title} at version {version}"),
        k,
        t,
        move |st: &mut DesktopState| {
            open_artifact_in_viewer(
                st,
                conv_id,
                open_id.clone(),
                open_title.clone(),
                open_type.clone(),
                version,
                total_versions,
            );
        },
    );
    out.push(open_btn);

    Some(out)
}

fn lesson_reach(lesson: &MemoryLesson) -> String {
    match lesson.scope.as_str() {
        "everywhere" => "all sessions & PiP".to_owned(),
        "session" => lesson
            .project_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("this session only")
            .to_owned(),
        _ => lesson
            .project_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("this project")
            .to_owned(),
    }
}

struct ActionButtonStyle {
    fill: rune::Color,
    hover_fill: rune::Color,
    ink: rune::Color,
    border: Option<rune::Color>,
}

fn render_lesson_action_button<F>(
    btn_key: String,
    label: &'static str,
    accessible_name: String,
    style: ActionButtonStyle,
    k: &Kit,
    t: &PocketTokens,
    on_press: F,
) -> El
where
    F: Fn(&mut DesktopState) + 'static,
{
    let mut inner = row()
        .key(btn_key.clone())
        .min_h(26.0)
        .min_w(24.0)
        .px(10.0)
        .py(4.0)
        .items_center()
        .radius(t.r_control)
        .fill(style.fill)
        .hover_fill(style.hover_fill)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(
            text(label)
                .key(format!("{btn_key}-lbl"))
                .font(k.ty.small_medium)
                .color(style.ink),
        );

    if let Some(bcol) = style.border {
        inner = inner.border(1.0, bcol);
    }

    let visual = kit_focus_ring(inner, k);
    headless::Button::new(visual)
        .label(accessible_name)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

pub(crate) fn memory_extension_enabled(s: &DesktopState, room: &RoomState) -> bool {
    room.memory.is_some() || has_extension_named(&s.app.server_meta.extensions, "pocket-memory")
}

/// Renders one waiting lesson card for a folded activity group (`FoldedLessons::Card`, P-055).
/// Returns `None` if memory is not loaded yet or the lesson is no longer pending / proposed.
pub(crate) fn render_folded_waiting_lesson_card(
    s: &DesktopState,
    room: &RoomState,
    lesson_id: &str,
    card_key: String,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let mem = room.memory.as_ref()?;
    let lesson = mem.lessons.iter().find(|each| each.id == lesson_id)?;
    if !lesson.pending && lesson.proposal.is_none() {
        return None;
    }
    Some(render_waiting_lesson_card(
        s, room, mem, lesson, card_key, k, t,
    ))
}

#[allow(clippy::too_many_arguments)]
fn render_memory_lesson_card(
    s: &DesktopState,
    room: &RoomState,
    stable_id: &str,
    details: &Value,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let lesson_id = details
        .get("lesson")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())?;

    let conv_id = room.header.id;
    if !memory_extension_enabled(s, room) {
        return None;
    }

    let Some(mem) = room.memory.as_ref() else {
        request_memory_once(s, conv_id);
        return None;
    };

    let is_owner =
        mem.owner && (s.app.user.role.is_empty() || s.app.user.role.eq_ignore_ascii_case("owner"));
    let card_key = format!("{pane_key}-tc-{stable_id}-lesson");

    let Some(lesson) = mem.lessons.iter().find(|each| each.id == lesson_id) else {
        return is_owner.then(|| {
            el().key(card_key)
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(
                    text("No longer in memory.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow(),
                )
        });
    };

    let reach = lesson_reach(lesson);

    // Approved / active lesson in memory.
    if !lesson.pending && lesson.proposal.is_none() {
        let header = row()
            .key(format!("{card_key}-hdr"))
            .w_full()
            .min_w(0.0)
            .items_center()
            .flex_wrap()
            .gaps(4.0, 6.0)
            .child(
                el().key(format!("{card_key}-state"))
                    .px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(t.ok_soft)
                    .child(text("Approved").font(k.ty.small_medium).color(t.ok)),
            )
            .child(
                text(format!("In memory · for {reach}"))
                    .key(format!("{card_key}-meta"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );

        return Some(
            col()
                .key(card_key.clone())
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(header)
                .child(
                    text(&lesson.text)
                        .key(format!("{card_key}-text"))
                        .font(k.ty.small)
                        .color(t.body)
                        .flow()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    }

    Some(render_waiting_lesson_card(
        s, room, mem, lesson, card_key, k, t,
    ))
}

#[allow(clippy::too_many_arguments)]
fn render_waiting_lesson_card(
    s: &DesktopState,
    room: &RoomState,
    mem: &pp_protocol::types::MemoryView,
    lesson: &MemoryLesson,
    card_key: String,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let is_owner =
        mem.owner && (s.app.user.role.is_empty() || s.app.user.role.eq_ignore_ascii_case("owner"));
    let pending_all = mem.pending_all.unwrap_or(false);
    let reach = lesson_reach(lesson);

    // Waiting lesson (new pending lesson, proposed edit, or proposed forget).
    let forgets = !lesson.pending && lesson.proposal.as_ref().and_then(|p| p.forget) == Some(true);
    let replaces = !lesson.pending && !forgets;
    let what = if lesson.pending {
        "A new lesson"
    } else if forgets {
        "Forgetting this lesson"
    } else {
        "New text for this lesson"
    };
    let waiting_for = if is_owner { "you" } else { "the owner" };
    let header_line = format!("{what}, for {reach}, waits for {waiting_for}:");

    let header = row()
        .key(format!("{card_key}-hdr"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .flex_wrap()
        .gaps(4.0, 6.0)
        .child(
            el().key(format!("{card_key}-state"))
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.warn_soft)
                .child(text("Pending").font(k.ty.small_medium).color(t.warn)),
        )
        .child(
            text(header_line)
                .key(format!("{card_key}-what"))
                .font(k.ty.small_medium)
                .color(t.muted)
                .flow(),
        );

    let mut card = col()
        .key(card_key.clone())
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(9.0)
        .gap(8.0)
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.warn.alpha(0.45))
        .child(header);

    if replaces {
        let proposed_text = lesson
            .proposal
            .as_ref()
            .and_then(|p| p.text.as_deref())
            .unwrap_or(&lesson.text);
        card = card.child(
            col()
                .key(format!("{card_key}-diff"))
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text("Now")
                        .key(format!("{card_key}-now-lbl"))
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(
                    text(&lesson.text)
                        .key(format!("{card_key}-now-txt"))
                        .font(k.ty.small)
                        .color(t.muted)
                        .flow()
                        .selectable(true)
                        .selection_color(k.selection()),
                )
                .child(
                    text("New")
                        .key(format!("{card_key}-new-lbl"))
                        .font(k.ty.small_medium)
                        .color(t.faint),
                )
                .child(
                    text(proposed_text)
                        .key(format!("{card_key}-new-txt"))
                        .font(k.ty.small)
                        .color(t.text)
                        .flow()
                        .selectable(true)
                        .selection_color(k.selection()),
                ),
        );
    } else {
        card = card.child(
            text(&lesson.text)
                .key(format!("{card_key}-text"))
                .font(k.ty.small)
                .color(t.text)
                .flow()
                .selectable(true)
                .selection_color(k.selection()),
        );
    }

    if is_owner {
        let (approve_text, approve_forget) = if lesson.pending {
            (Some(lesson.text.clone()), None)
        } else if forgets {
            (None, Some(true))
        } else {
            (lesson.proposal.as_ref().and_then(|p| p.text.clone()), None)
        };

        let lid_approve = lesson.id.clone();
        let approve_btn = render_lesson_action_button(
            format!("{card_key}-approve"),
            "Approve",
            if forgets {
                "Approve: forget this lesson".to_owned()
            } else {
                "Approve lesson".to_owned()
            },
            ActionButtonStyle {
                fill: if forgets { t.err_soft } else { t.brand_fill },
                hover_fill: if forgets {
                    t.err.alpha(0.24)
                } else {
                    t.brand_fill_hover
                },
                ink: if forgets { t.err } else { t.brand_fill_ink },
                border: forgets.then(|| t.err.alpha(0.45)),
            },
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::ApproveMemory {
                    id: conv_id,
                    lesson_id: lid_approve.clone(),
                    text: approve_text.clone(),
                    forget: approve_forget,
                    pending_all,
                });
            },
        );

        let lid_discard = lesson.id.clone();
        let discard_btn = render_lesson_action_button(
            format!("{card_key}-discard"),
            "Discard",
            "Discard lesson".to_owned(),
            ActionButtonStyle {
                fill: t.card,
                hover_fill: k.c.hover,
                ink: t.muted,
                border: Some(t.hair_strong),
            },
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::DiscardMemory {
                    id: conv_id,
                    lesson_id: lid_discard.clone(),
                    pending_all,
                });
            },
        );

        card = card.child(
            row()
                .key(format!("{card_key}-actions"))
                .w_full()
                .min_w(0.0)
                .items_center()
                .flex_wrap()
                .gaps(6.0, 8.0)
                .child(approve_btn)
                .child(discard_btn),
        );
    }

    card
}

fn render_browser_watch(
    s: &DesktopState,
    room: &RoomState,
    stable_id: &str,
    details: Option<&Value>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    if s.app.inspector == InspectorTab::Browser {
        return None;
    }

    let browser_available = match room.browser.as_ref() {
        Some(b) => b.available,
        None => {
            s.app.server_meta.extensions.is_empty()
                || has_extension_named(&s.app.server_meta.extensions, "pocket-browser")
                || s.app.demo_mode
        }
    };
    if !browser_available {
        return None;
    }

    let address = details
        .and_then(|d| d.get("address"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|addr| !addr.is_empty());

    let visible_text = match address {
        Some(addr) => format!("Watch in the browser · {addr} →"),
        None => "Watch in the browser →".to_owned(),
    };
    let help = match address {
        Some(addr) => format!("Open the Browser inspector tab ({addr})"),
        None => "Open the Browser inspector tab".to_owned(),
    };

    Some(render_link_button(
        format!("{pane_key}-tc-{stable_id}-browser-watch"),
        visible_text.clone(),
        visible_text,
        help,
        k,
        t,
        move |st: &mut DesktopState| {
            if st.app.inspector != InspectorTab::Browser {
                st.open_inspector(InspectorTab::Browser);
            }
        },
    ))
}

/// Renders step-level extras right below a tool card header (visible whether the step is folded
/// or open), matching `web/transcript-activity.js:1065-1121`.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_step_extras(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    call_id: &str,
    stable_id: &str,
    lower: &str,
    args: &Value,
    details: Option<&Value>,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let mut children: Vec<El> = Vec::new();

    if lower == "memory"
        && let Some(det) = details
        && let Some(lesson_el) = render_memory_lesson_card(s, room, stable_id, det, pane_key, k, t)
    {
        children.push(lesson_el);
    }

    if is_artifact_call(lower)
        && let Some(det) = details
        && let Some(art_els) = render_artifact_extras(
            s, room, entry_id, call_id, stable_id, args, det, pane_key, k, t,
        )
    {
        children.extend(art_els);
    }

    if lower == "browser"
        && let Some(watch_el) = render_browser_watch(s, room, stable_id, details, pane_key, k, t)
    {
        children.push(watch_el);
    }

    if children.is_empty() {
        return None;
    }

    let mut box_el = col()
        .key(format!("{pane_key}-tc-{stable_id}-extras"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .pt(6.0)
        .pb(8.0)
        .gap(6.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair);

    for child in children {
        box_el = box_el.child(child);
    }

    Some(box_el)
}

#[cfg(test)]
mod tests {
    use pp_protocol::ServerEvent;
    use pp_protocol::types::{
        BrowserState, ClientBlock, ClientEntry, MemoryLesson, MemoryProposal, MemoryView,
        SessionArtifact,
    };
    use pp_state::{AppAction, InspectorTab, ThinkingMode};
    use rune::{
        A11yAuditRule, Color, ElementInfo, Env, Key, KeyEvent, Mods, PaintCommand, Runtime,
    };
    use serde_json::json;
    use tokio::sync::mpsc as tokio_mpsc;

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use crate::worker::{BackendCommand, BackendEvent};

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.25);
        }
        rt
    }

    fn press_at(rt: &mut Runtime<DesktopState>, x: f32, y: f32, now: f64) {
        rt.pointer_move(x, y);
        rt.frame(now);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for step in 0..3 {
            rt.frame(now + 0.05 + step as f64 * 0.05);
        }
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.05;
        rt.frame(*clock);
    }

    fn room_with_tool(
        call_id: &str,
        tool_name: &str,
        args: serde_json::Value,
        result_text: &str,
        details: Option<serde_json::Value>,
        is_error: bool,
        open_card: bool,
    ) -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.thinking_mode = ThinkingMode::Folded;
        st.app.fold_activity = false;
        st.app.inspector = InspectorTab::None;
        st.now_secs = 10.0;

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        let conv = room.header.id;
        room.entries.clear();
        room.order.clear();
        room.history_entries.clear();
        room.approvals.clear();
        room.surfaces.clear();
        room.live_blocks.clear();
        room.live.busy = false;
        room.live.generation = None;
        room.live.tools.clear();
        room.artifacts.clear();
        room.artifacts_ended.clear();
        room.memory = None;
        room.browser = None;

        room.entries.insert(
            1,
            ClientEntry::Assistant {
                id: 1,
                blocks: vec![ClientBlock::ToolCall {
                    id: call_id.to_string(),
                    name: tool_name.to_string(),
                    args,
                    clipped: None,
                    partial: None,
                }],
                stop_reason: Some("toolUse".into()),
                error: None,
                model: Some("claude-sonnet-4-6".into()),
                provider: Some("anthropic".into()),
                at: Some(1_700_000_000_000),
                partial: None,
            },
        );
        room.entries.insert(
            2,
            ClientEntry::ToolResult {
                id: 2,
                call_id: call_id.to_string(),
                name: tool_name.to_string(),
                text: result_text.to_string(),
                is_error,
                at: Some(1_700_000_000_500),
                details,
                clipped: None,
                images: None,
                partial: None,
            },
        );
        room.order = vec![1, 2];
        room.entries_rev = room.entries_rev.wrapping_add(1);

        if open_card {
            st.app.expanded_tools.insert(format!("{conv}:{call_id}"));
        }
        st
    }

    fn find_by_key_suffix<'a>(els: &'a [ElementInfo], suffix: &str) -> Option<&'a ElementInfo> {
        els.iter()
            .find(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.ends_with(suffix)))
    }

    fn find_by_text_contains<'a>(els: &'a [ElementInfo], needle: &str) -> Option<&'a ElementInfo> {
        els.iter()
            .find(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-3
            && (a.g - b.g).abs() < 1e-3
            && (a.b - b.b).abs() < 1e-3
            && (a.a - b.a).abs() < 1e-3
    }

    fn has_kit_focus_ring(rt: &mut Runtime<DesktopState>, clock: f64, ring_color: Color) -> bool {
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

    fn tab_until_key(rt: &mut Runtime<DesktopState>, target_key: &str, clock: &mut f64) -> bool {
        for _ in 0..120 {
            key_press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target_key) {
                return true;
            }
        }
        false
    }

    fn assert_no_unnamed_buttons_with_suffix(rt: &Runtime<DesktopState>, suffix: &str) {
        let issues = rt.a11y_audit();
        let bad: Vec<_> = issues
            .iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                ) && i.key.as_deref().is_some_and(|k| k.ends_with(suffix))
            })
            .collect();
        assert!(bad.is_empty(), "a11y issues on {suffix}: {bad:?}");
    }

    #[test]
    fn b216e_p098_artifact_call_shows_open_and_press_opens_viewer_at_version() {
        let mut st = room_with_tool(
            "c-art-1",
            "artifact",
            json!({ "title": "Architecture Plan", "type": "markdown", "content": "# Plan" }),
            "Published Architecture Plan (v2)",
            Some(json!({ "id": "arch-doc", "title": "Architecture Plan", "version": 2 })),
            false,
            false,
        );
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel();
        st.cmd_tx = Some(cmd_tx);
        st.app.demo_mode = false;
        st.app
            .rooms
            .get_mut(&101)
            .unwrap()
            .artifacts
            .push(SessionArtifact {
                id: "arch-doc".into(),
                title: "Architecture Plan".into(),
                r#type: "markdown".into(),
                versions: 3,
                current: 3,
                updated_at: 1_700_000_000_500,
                ..Default::default()
            });
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = run(st, (960.0, 700.0));
        let els = rt.elements();

        assert!(
            find_by_text_contains(&els, "Open Architecture Plan · version 2 →").is_some(),
            "collapsed artifact call must render 'Open Architecture Plan · version 2 →'"
        );
        let btn = find_by_key_suffix(&els, "-art-open")
            .expect("artifact call must have a keyed Open button");
        let btn_key = btn.key.clone().expect("open button key");
        assert_eq!(btn.role, "button");
        assert!(btn.focusable);
        assert!(
            btn.accessible_name
                .as_deref()
                .or(btn.label.as_deref())
                .is_some_and(|n| n.contains("Architecture Plan") && n.contains("version 2")),
            "accessible name must describe artifact title and version: {btn:?}"
        );
        assert_no_unnamed_buttons_with_suffix(&rt, "-art-open");
        assert_no_horizontal_overflow(&rt, "", "b216e p098 artifact call");

        // Tab to button -> kit focus ring, Return opens viewer at version 2.
        let mut clock = 1.2;
        assert!(
            tab_until_key(&mut rt, &btn_key, &mut clock),
            "Tab must reach the artifact Open button"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "focused artifact Open button must paint the kit focus ring"
        );
        key_press(&mut rt, Key::Enter, &mut clock);

        assert_eq!(rt.state.overlay, Some(Overlay::ArtifactViewer));
        let viewer = rt
            .state
            .artifact_viewer
            .as_ref()
            .expect("ArtifactViewerState must be populated");
        assert_eq!(viewer.artifact_id, "arch-doc");
        assert_eq!(viewer.version, 2);
        assert_eq!(viewer.versions, 3);

        let mut saw_load = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let BackendCommand::LoadArtifactContent {
                conv_id,
                artifact_id,
                version,
            } = cmd
                && conv_id == 101
                && artifact_id == "arch-doc"
                && version == "2"
            {
                saw_load = true;
            }
        }
        assert!(saw_load, "opening artifact must request version 2 content");

        // Close and also verify Space activates the button.
        rt.update(|st, _| {
            st.overlay = None;
            st.artifact_viewer = None;
        });
        clock += 0.1;
        rt.frame(clock);
        assert!(
            tab_until_key(&mut rt, &btn_key, &mut clock),
            "Tab must reach the artifact Open button again"
        );
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::ArtifactViewer),
            "Space must also open the artifact viewer"
        );

        // Long title on legacy `artifact_inline` must not overflow even at narrow width.
        let long_title = "Extremely_Long_Artifact_Title_Without_Spaces_".repeat(4);
        let mut st_long = room_with_tool(
            "c-art-inline",
            "artifact_inline",
            json!({ "title": long_title, "type": "html", "content": "<h1>Hi</h1>" }),
            "Published",
            Some(json!({ "id": "long-art", "title": long_title, "version": 4 })),
            false,
            true,
        );
        st_long.app.sidebar_folded = true;
        let rt_long = run(st_long, (420.0, 680.0));
        assert!(
            find_by_key_suffix(&rt_long.elements(), "-art-open").is_some(),
            "artifact_inline must also show Open button"
        );
        assert!(
            find_by_text_contains(&rt_long.elements(), "<h1>Hi</h1>").is_some(),
            "expanded artifact call must show full content in body_other"
        );
        assert_no_horizontal_overflow(&rt_long, "", "b216e p098 long title narrow");
    }

    #[test]
    fn b216e_p099_svg_artifact_call_shows_preview_and_uses_t60_font_raster_path() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 120" width="240" height="120"><rect width="240" height="120" fill="#1e293b"/><text x="40" y="66" fill="#f8fafc" font-family="sans-serif" font-size="18">Flow SVG</text></svg>"##;
        let mut st = room_with_tool(
            "c-art-svg",
            "artifact",
            json!({ "title": "Flow Diagram", "type": "svg" }),
            "Published Flow Diagram (v1)",
            Some(json!({ "id": "flow-svg", "title": "Flow Diagram", "version": 1 })),
            false,
            false,
        );
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel();
        st.cmd_tx = Some(cmd_tx);
        st.app.demo_mode = false;
        st.app
            .rooms
            .get_mut(&101)
            .unwrap()
            .artifacts
            .push(SessionArtifact {
                id: "flow-svg".into(),
                title: "Flow Diagram".into(),
                r#type: "svg".into(),
                versions: 1,
                current: 1,
                updated_at: 1_700_000_000_500,
                ..Default::default()
            });

        let mut rt = run(st, (960.0, 700.0));

        // First render auto-requests SVG content once.
        let mut load_count = 0usize;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let BackendCommand::LoadArtifactContent {
                conv_id: 101,
                artifact_id,
                version,
            } = cmd
                && artifact_id == "flow-svg"
                && version == "1"
            {
                load_count += 1;
            }
        }
        assert_eq!(
            load_count, 1,
            "SVG artifact call must auto-request LoadArtifactContent once"
        );

        // Deliver ArtifactContentLoaded -> triggers T-60 preview_svg under artifact:101:flow-svg:1.
        rt.update(|st, _| {
            st.apply_backend_event(BackendEvent::ArtifactContentLoaded {
                key: "101:flow-svg:1".into(),
                content: svg.into(),
            });
        });
        let img_key = "artifact:101:flow-svg:1";
        assert!(
            rt.state.decoded_images.contains_key(img_key),
            "ArtifactContentLoaded for SVG must populate decoded_images under {img_key}"
        );

        // Wait for T-60's background font raster job (no wall-time assertion; spin-yield until done).
        while !rt.state.svg_raster_drawn(img_key) {
            std::thread::yield_now();
            rt.update(|st, _| {
                st.finish_svg_rasters();
            });
        }
        rt.frame(1.5);

        let els = rt.elements();
        let preview_btn = find_by_key_suffix(&els, "-art-svg-preview")
            .expect("SVG artifact call must render a preview image button");
        assert_eq!(preview_btn.role, "button");
        assert!(preview_btn.focusable);
        assert!(
            preview_btn.rect[2] > 20.0 && preview_btn.rect[3] > 20.0,
            "SVG preview must have non-zero size: {:?}",
            preview_btn.rect
        );
        assert!(
            preview_btn
                .accessible_name
                .as_deref()
                .or(preview_btn.label.as_deref())
                .is_some_and(|n| n.contains("Flow Diagram")),
            "SVG preview accessible name must name the artifact: {preview_btn:?}"
        );
        assert_no_unnamed_buttons_with_suffix(&rt, "-art-svg-preview");
        assert_no_horizontal_overflow(&rt, "", "b216e p099 svg artifact call");

        // Pressing the preview opens the lightbox for that image key.
        let r = preview_btn.visible;
        press_at(&mut rt, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5, 1.8);
        assert_eq!(rt.state.overlay, Some(Overlay::ImageLightbox));
        assert_eq!(rt.state.lightbox_image_key.as_deref(), Some(img_key));
        assert_eq!(rt.state.lightbox_title, "Flow Diagram");
    }

    fn b216e_p096_make_state(
        owner: bool,
        role: &str,
        pending: bool,
        proposal: Option<MemoryProposal>,
    ) -> DesktopState {
        let mut st = room_with_tool(
            "c-mem-1",
            "memory",
            json!({ "action": "add", "text": "Always run clippy before commit.", "scope": "project" }),
            "Saved lesson (pending approval).",
            Some(json!({ "lesson": "les-1" })),
            false,
            false,
        );
        st.app.user.role = role.into();
        st.app.server_meta.extensions.push("pocket-memory".into());
        st.app.rooms.get_mut(&101).unwrap().memory = Some(MemoryView {
            pending_all: Some(false),
            owner,
            can_write: owner,
            lessons: vec![MemoryLesson {
                id: "les-1".into(),
                text: "Always run clippy before commit.".into(),
                scope: "project".into(),
                project_name: Some("pi-pocket".into()),
                by_pi: true,
                by_name: None,
                pending,
                proposal,
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        });
        st
    }

    /// Part 1 of `b216e_p096_memory_lesson_card_owner_sees_approve_viewer_does_not`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_part_1() {
        // 1. Owner sees pending lesson text, Pending state, Approve & Discard buttons.
        let mut st_owner = b216e_p096_make_state(true, "owner", true, None);
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel();
        st_owner.cmd_tx = Some(cmd_tx);
        st_owner.app.demo_mode = false;
        let ring_color = build_kit_cached_for_state(&st_owner).c.border_focus;
        let mut rt_owner = run(st_owner, (960.0, 700.0));
        let els = rt_owner.elements();

        assert!(
            find_by_text_contains(&els, "Always run clippy before commit.").is_some(),
            "memory call must render the lesson text"
        );
        assert!(
            find_by_text_contains(&els, "Pending").is_some(),
            "pending lesson card must show Pending state"
        );
        let approve_btn = find_by_key_suffix(&els, "-lesson-approve")
            .expect("owner must see Approve button on pending lesson card");
        let approve_key = approve_btn.key.clone().expect("approve key");
        assert_eq!(approve_btn.role, "button");
        assert!(approve_btn.focusable);
        assert!(
            find_by_key_suffix(&els, "-lesson-discard").is_some(),
            "owner must see Discard button on pending lesson card"
        );
        assert_no_unnamed_buttons_with_suffix(&rt_owner, "-lesson-approve");
        assert_no_unnamed_buttons_with_suffix(&rt_owner, "-lesson-discard");
        assert_no_horizontal_overflow(&rt_owner, "", "b216e p096 owner pending lesson");

        // Tab to Approve -> kit focus ring, Return sends ApproveMemory.
        let mut clock = 1.2;
        assert!(
            tab_until_key(&mut rt_owner, &approve_key, &mut clock),
            "Tab must reach the lesson Approve button"
        );
        assert!(
            has_kit_focus_ring(&mut rt_owner, clock, ring_color),
            "focused Approve button must paint the kit focus ring"
        );
        key_press(&mut rt_owner, Key::Enter, &mut clock);

        let mut saw_approve = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            if let BackendCommand::App(AppAction::ApproveMemory {
                id: 101,
                lesson_id,
                text,
                forget,
                pending_all: false,
            }) = cmd
                && lesson_id == "les-1"
                && text.as_deref() == Some("Always run clippy before commit.")
                && forget.is_none()
            {
                saw_approve = true;
            }
        }
        assert!(
            saw_approve,
            "pressing Approve must dispatch AppAction::ApproveMemory with lesson text"
        );

        // Once MemoryLoaded flips pending=false without bumping entries_rev, memo updates to Approved.
        rt_owner.update(|st, _| {
            st.apply_backend_event(BackendEvent::Server(ServerEvent::MemoryLoaded {
                conversation_id: 101,
                view: MemoryView {
                    pending_all: Some(false),
                    owner: true,
                    can_write: true,
                    lessons: vec![MemoryLesson {
                        id: "les-1".into(),
                        text: "Always run clippy before commit.".into(),
                        scope: "project".into(),
                        project_name: Some("pi-pocket".into()),
                        by_pi: true,
                        by_name: None,
                        pending: false,
                        proposal: None,
                        ..MemoryLesson::default()
                    }],
                    ..MemoryView::default()
                },
            }));
        });
        clock += 0.2;
        rt_owner.frame(clock);
        let els_after = rt_owner.elements();
        assert!(
            find_by_text_contains(&els_after, "Approved").is_some(),
            "approved lesson card must show Approved state"
        );
        assert!(
            find_by_key_suffix(&els_after, "-lesson-approve").is_none(),
            "approved lesson card must no longer show Approve button"
        );
    }

    /// Part 2 of `b216e_p096_memory_lesson_card_owner_sees_approve_viewer_does_not`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_part_2() {
        // 2. Viewer sees pending lesson text and state, but NO Approve or Discard buttons.
        let st_viewer = b216e_p096_make_state(false, "viewer", true, None);
        let rt_viewer = run(st_viewer, (960.0, 700.0));
        let els_v = rt_viewer.elements();
        assert!(
            find_by_text_contains(&els_v, "Always run clippy before commit.").is_some(),
            "viewer must still see the lesson text"
        );
        assert!(
            find_by_text_contains(&els_v, "waits for the owner").is_some(),
            "viewer must see 'waits for the owner'"
        );
        assert!(
            find_by_key_suffix(&els_v, "-lesson-approve").is_none(),
            "viewer must NOT see Approve button on pending lesson card"
        );
        assert!(
            find_by_key_suffix(&els_v, "-lesson-discard").is_none(),
            "viewer must NOT see Discard button on pending lesson card"
        );
    }

    /// Part 3 of `b216e_p096_memory_lesson_card_owner_sees_approve_viewer_does_not`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_part_3() {
        // 3. Proposed text replacement shows Now/New and Approve sends proposed text.
        let mut st_prop = b216e_p096_make_state(
            true,
            "owner",
            false,
            Some(MemoryProposal {
                text: Some("Run clippy with -D warnings before commit.".into()),
                forget: None,
                by_pi: true,
                by_name: None,
                ..MemoryProposal::default()
            }),
        );
        let (tx_prop, mut rx_prop) = tokio_mpsc::unbounded_channel();
        st_prop.cmd_tx = Some(tx_prop);
        st_prop.app.demo_mode = false;
        let mut rt_prop = run(st_prop, (960.0, 700.0));
        let els_p = rt_prop.elements();
        assert!(
            find_by_text_contains(&els_p, "Run clippy with -D warnings before commit.").is_some()
        );
        let prop_approve = find_by_key_suffix(&els_p, "-lesson-approve").expect("approve");
        press_at(
            &mut rt_prop,
            prop_approve.visible[0] + prop_approve.visible[2] * 0.5,
            prop_approve.visible[1] + prop_approve.visible[3] * 0.5,
            1.4,
        );
        let mut saw_prop_approve = false;
        while let Ok(cmd) = rx_prop.try_recv() {
            if let BackendCommand::App(AppAction::ApproveMemory {
                id: 101,
                lesson_id,
                text,
                forget: None,
                ..
            }) = cmd
                && lesson_id == "les-1"
                && text.as_deref() == Some("Run clippy with -D warnings before commit.")
            {
                saw_prop_approve = true;
            }
        }
        assert!(
            saw_prop_approve,
            "Approving a text proposal must send the proposed text"
        );
    }

    #[test]
    fn b216e_p096_memory_lesson_card_owner_sees_approve_viewer_does_not() {
        b216e_p096_part_1();
        b216e_p096_part_2();
        b216e_p096_part_3();
    }

    const B216E_P097_SCRIPT: &str =
        "await page.goto('http://127.0.0.1:3000');\nawait page.click('#submit');";

    /// Part 1 of `b216e_p097_browser_call_shows_watch_in_browser_and_opens_inspector`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p097_part_1() {
        let st = room_with_tool(
            "c-browser-1",
            "browser",
            json!({ "script": B216E_P097_SCRIPT }),
            "Clicked #submit",
            Some(json!({ "address": "http://127.0.0.1:3000" })),
            false,
            false,
        );
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;
        let mut rt = run(st, (960.0, 700.0));
        let els = rt.elements();

        assert!(
            find_by_text_contains(&els, "Watch in the browser · http://127.0.0.1:3000 →").is_some(),
            "browser call must show 'Watch in the browser · <address> →'"
        );
        let watch_btn = find_by_key_suffix(&els, "-browser-watch")
            .expect("browser call must have a keyed Watch in the browser button");
        let watch_key = watch_btn.key.clone().expect("watch key");
        assert_eq!(watch_btn.role, "button");
        assert!(watch_btn.focusable);
        assert!(
            watch_btn
                .accessible_name
                .as_deref()
                .or(watch_btn.label.as_deref())
                .is_some_and(|n| n.contains("Watch in the browser")),
            "accessible name must mention Watch in the browser: {watch_btn:?}"
        );
        assert_no_unnamed_buttons_with_suffix(&rt, "-browser-watch");
        assert_no_horizontal_overflow(&rt, "", "b216e p097 browser watch");

        // Tab to Watch button -> kit focus ring, Space opens Browser inspector tab.
        let mut clock = 1.2;
        assert!(
            tab_until_key(&mut rt, &watch_key, &mut clock),
            "Tab must reach the Watch in the browser button"
        );
        assert!(
            has_kit_focus_ring(&mut rt, clock, ring_color),
            "focused Watch button must paint the kit focus ring"
        );
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);

        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::Browser,
            "pressing Watch in the browser must open InspectorTab::Browser"
        );

        // Once the Browser inspector tab is open, the Watch button hides (matching web).
        clock += 0.1;
        rt.frame(clock);
        assert!(
            find_by_key_suffix(&rt.elements(), "-browser-watch").is_none(),
            "Watch in the browser must hide while the Browser inspector tab is open"
        );
    }

    /// Part 2 of `b216e_p097_browser_call_shows_watch_in_browser_and_opens_inspector`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p097_part_2() {
        // When room.browser reports available=false, Watch in the browser is hidden.
        let mut st_unavail = room_with_tool(
            "c-browser-unavail",
            "browser",
            json!({ "script": B216E_P097_SCRIPT }),
            "No browser",
            None,
            false,
            false,
        );
        st_unavail.app.rooms.get_mut(&101).unwrap().browser = Some(BrowserState {
            available: false,
            ..Default::default()
        });
        let rt_unavail = run(st_unavail, (960.0, 700.0));
        assert!(
            find_by_key_suffix(&rt_unavail.elements(), "-browser-watch").is_none(),
            "Watch in the browser must hide when server browser is unavailable"
        );
    }

    /// Part 3 of `b216e_p097_browser_call_shows_watch_in_browser_and_opens_inspector`, in its own
    /// frame so that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p097_part_3() {
        // Opened browser step renders the full multi-line script in body_other.
        let st_open = room_with_tool(
            "c-browser-open",
            "browser",
            json!({ "script": B216E_P097_SCRIPT }),
            "Clicked #submit",
            None,
            false,
            true,
        );
        let rt_open = run(st_open, (960.0, 700.0));
        assert!(
            find_by_text_contains(&rt_open.elements(), "Watch in the browser →").is_some(),
            "browser call without details.address must show 'Watch in the browser →'"
        );
        assert!(
            find_by_text_contains(&rt_open.elements(), "await page.click('#submit');").is_some(),
            "opened browser step must render the full multi-line script, not only line 1"
        );
        assert_no_horizontal_overflow(&rt_open, "", "b216e p097 browser opened script");
    }

    #[test]
    fn b216e_p097_browser_call_shows_watch_in_browser_and_opens_inspector() {
        b216e_p097_part_1();
        b216e_p097_part_2();
        b216e_p097_part_3();
    }

    /// Part 1 of `b216e_p096_memory_forget_discard_missing_and_autoload`, in its own frame so
    /// that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_forget_part_1() {
        // 1. Auto-loads memory once when room.memory is None and pocket-memory is active.
        let mut st_auto = room_with_tool(
            "c-mem-auto",
            "memory",
            json!({ "action": "add" }),
            "Saved lesson.",
            Some(json!({ "lesson": "les-auto" })),
            false,
            false,
        );
        let (tx_auto, mut rx_auto) = tokio_mpsc::unbounded_channel();
        st_auto.cmd_tx = Some(tx_auto);
        st_auto.app.demo_mode = false;
        st_auto
            .app
            .server_meta
            .extensions
            .push("pocket-memory".into());
        let _rt_auto = run(st_auto, (960.0, 700.0));
        let mut loads = 0usize;
        while let Ok(cmd) = rx_auto.try_recv() {
            if matches!(
                cmd,
                BackendCommand::App(AppAction::LoadMemory {
                    id: 101,
                    pending_all: false
                })
            ) {
                loads += 1;
            }
        }
        assert_eq!(
            loads, 1,
            "memory call with room.memory=None must auto-request LoadMemory once"
        );
    }

    /// Part 2 of `b216e_p096_memory_forget_discard_missing_and_autoload`, in its own frame so
    /// that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_forget_part_2() {
        // 2. Forget proposal: Approve sends forget=Some(true), Discard sends DiscardMemory.
        let mut st_forget = room_with_tool(
            "c-mem-forget",
            "memory",
            json!({ "action": "remove" }),
            "Proposed forgetting lesson.",
            Some(json!({ "lesson": "les-f" })),
            false,
            false,
        );
        let (tx_f, mut rx_f) = tokio_mpsc::unbounded_channel();
        st_forget.cmd_tx = Some(tx_f);
        st_forget.app.demo_mode = false;
        st_forget.app.user.role = "owner".into();
        st_forget.app.rooms.get_mut(&101).unwrap().memory = Some(MemoryView {
            pending_all: Some(false),
            owner: true,
            can_write: true,
            lessons: vec![MemoryLesson {
                id: "les-f".into(),
                text: "Old rule to forget.".into(),
                scope: "everywhere".into(),
                project_name: None,
                by_pi: true,
                by_name: None,
                pending: false,
                proposal: Some(MemoryProposal {
                    text: None,
                    forget: Some(true),
                    by_pi: true,
                    by_name: None,
                    ..MemoryProposal::default()
                }),
                ..MemoryLesson::default()
            }],
            ..MemoryView::default()
        });
        let mut rt_f = run(st_forget, (960.0, 700.0));
        let els_f = rt_f.elements();
        assert!(find_by_text_contains(&els_f, "Forgetting this lesson").is_some());
        let approve_f = find_by_key_suffix(&els_f, "-lesson-approve").expect("approve forget");
        assert!(
            approve_f
                .accessible_name
                .as_deref()
                .or(approve_f.label.as_deref())
                .is_some_and(|n| n.contains("forget")),
            "forget Approve accessible name must mention forgetting: {approve_f:?}"
        );
        press_at(
            &mut rt_f,
            approve_f.visible[0] + approve_f.visible[2] * 0.5,
            approve_f.visible[1] + approve_f.visible[3] * 0.5,
            1.4,
        );
        let discard_rect = find_by_key_suffix(&rt_f.elements(), "-lesson-discard")
            .expect("discard")
            .visible;
        press_at(
            &mut rt_f,
            discard_rect[0] + discard_rect[2] * 0.5,
            discard_rect[1] + discard_rect[3] * 0.5,
            1.8,
        );
        let mut saw_forget_approve = false;
        let mut saw_discard = false;
        while let Ok(cmd) = rx_f.try_recv() {
            match cmd {
                BackendCommand::App(AppAction::ApproveMemory {
                    id: 101,
                    lesson_id,
                    text: None,
                    forget: Some(true),
                    pending_all: false,
                }) if lesson_id == "les-f" => saw_forget_approve = true,
                BackendCommand::App(AppAction::DiscardMemory {
                    id: 101,
                    lesson_id,
                    pending_all: false,
                }) if lesson_id == "les-f" => saw_discard = true,
                _ => {}
            }
        }
        assert!(saw_forget_approve, "forget Approve must send forget=true");
        assert!(saw_discard, "Discard must send DiscardMemory");
    }

    /// Part 3 of `b216e_p096_memory_forget_discard_missing_and_autoload`, in its own frame so
    /// that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_forget_part_3() {
        // 3. Missing lesson: owner sees "No longer in memory.".
        let mut st_gone_owner = room_with_tool(
            "c-mem-gone",
            "memory",
            json!({ "action": "add" }),
            "Saved.",
            Some(json!({ "lesson": "les-missing" })),
            false,
            false,
        );
        st_gone_owner.app.user.role = "owner".into();
        st_gone_owner.app.rooms.get_mut(&101).unwrap().memory = Some(MemoryView {
            pending_all: Some(false),
            owner: true,
            can_write: true,
            lessons: Vec::new(),
            ..MemoryView::default()
        });
        let rt_go = run(st_gone_owner, (960.0, 700.0));
        assert!(find_by_text_contains(&rt_go.elements(), "No longer in memory.").is_some());
    }

    /// Part 4 of `b216e_p096_memory_forget_discard_missing_and_autoload`, in its own frame so
    /// that its `DesktopState` and `Runtime` are free when it ends (2 MB test stack).
    #[inline(never)]
    fn b216e_p096_forget_part_4() {
        // 4. Missing lesson: viewer sees nothing.
        let mut st_gone_viewer = room_with_tool(
            "c-mem-gone-v",
            "memory",
            json!({ "action": "add" }),
            "Saved.",
            Some(json!({ "lesson": "les-missing" })),
            false,
            false,
        );
        st_gone_viewer.app.user.role = "viewer".into();
        st_gone_viewer.app.rooms.get_mut(&101).unwrap().memory = Some(MemoryView {
            pending_all: Some(false),
            owner: false,
            can_write: false,
            lessons: Vec::new(),
            ..MemoryView::default()
        });
        let rt_gv = run(st_gone_viewer, (960.0, 700.0));
        assert!(find_by_text_contains(&rt_gv.elements(), "No longer in memory.").is_none());
    }

    #[test]
    fn b216e_p096_memory_forget_discard_missing_and_autoload() {
        b216e_p096_forget_part_1();
        b216e_p096_forget_part_2();
        b216e_p096_forget_part_3();
        b216e_p096_forget_part_4();
    }
}
