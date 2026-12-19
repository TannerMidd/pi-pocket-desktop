use pp_protocol::types::{
    ConversationId, DesignArtifactSummary, DesignComment, DesignDetailResponse,
};
use rune::{Align, Color, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, TextArea, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;
use crate::worker::BackendCommand;

use super::format_comments_for_pi;
use super::widgets::{pill_badge, small_action_btn};

pub(super) fn render_comments_tab(
    s: &DesktopState,
    conv_id: ConversationId,
    selected_art: Option<&DesignArtifactSummary>,
    active_version: Option<u32>,
    detail: Option<&DesignDetailResponse>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().min_w(0.0).padding(12.0).gap(10.0);

    let Some(art) = selected_art else {
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(36.0)
                .center()
                .gap(6.0)
                .child(
                    text("No design selected")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text("Select an HTML design artifact to view or leave review comments.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                ),
        );
        return col()
            .key("design-comments-empty-scroll")
            .w_full()
            .min_w(0.0)
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(inner)
            .pocket_scroll_bar(k);
    };

    let ver = active_version.unwrap_or_else(|| art.latest_version());
    let can_edit = s.design_system_can_edit();
    let comments: &[DesignComment] = detail.map_or(&[], |d| d.comments.as_slice());
    let open: Vec<&DesignComment> = comments.iter().filter(|c| !c.is_resolved()).collect();
    let resolved: Vec<&DesignComment> = comments.iter().filter(|c| c.is_resolved()).collect();

    // Top bar with "All done" (batch resolve, P-223) and "Send open comments to Pi"
    let mut top_bar = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            text(format!("{} open · {} resolved", open.len(), resolved.len()))
                .font(k.ty.small_medium)
                .color(t.muted),
        );

    if can_edit && !open.is_empty() {
        let title_owned = if art.title.is_empty() {
            art.id.clone()
        } else {
            art.title.clone()
        };
        let art_id_all = art.id.clone();
        let all_open_ids: Vec<String> = open.iter().map(|c| c.id.clone()).collect();
        let art_id_send = art.id.clone();
        let open_cloned: Vec<DesignComment> = open.iter().map(|c| (*c).clone()).collect();
        let sent_ids_on_send = all_open_ids.clone();

        top_bar = top_bar.child(
            row()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(small_action_btn(
                    "design-comments-resolve-all",
                    &icons::CHECK,
                    "All done",
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.resolve_design_comments_batch(
                            conv_id,
                            art_id_all.clone(),
                            all_open_ids.clone(),
                        );
                    },
                ))
                .child(small_action_btn(
                    "design-send-comments-pi",
                    &icons::SEND,
                    &format!("Send open comments to Pi ({})", open_cloned.len()),
                    true,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        let refs: Vec<&DesignComment> = open_cloned.iter().collect();
                        let msg = format_comments_for_pi(&title_owned, &art_id_send, ver, &refs);
                        st.design
                            .sent_comment_ids
                            .insert((conv_id, art_id_send.clone()), sent_ids_on_send.clone());
                        st.insert_into_composer(msg);
                        st.app.push_notice(
                            "info",
                            format!(
                                "Placed {} open design comment{} in composer",
                                open_cloned.len(),
                                if open_cloned.len() == 1 { "" } else { "s" }
                            ),
                        );
                    },
                )),
        );
    }
    inner = inner.child(top_bar);

    // Post-send inline batch resolve prompt (matching Web docks.js:363-377)
    if can_edit && let Some(sent) = s.design.sent_comment_ids.get(&(conv_id, art.id.clone())) {
        let open_set: std::collections::HashSet<&str> =
            open.iter().map(|c| c.id.as_str()).collect();
        let still_open: Vec<String> = sent
            .iter()
            .filter(|id| open_set.contains(id.as_str()))
            .cloned()
            .collect();
        if !still_open.is_empty() {
            let art_id_mark = art.id.clone();
            inner = inner.child(
                row()
                    .key("design-comments-sent-bar")
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(7.0)
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text(
                            "In your message box. After Pi makes the new version, mark them done.",
                        )
                        .font(k.ty.small)
                        .color(t.muted)
                        .grow(1.0)
                        .fluid()
                        .flow(),
                    )
                    .child(small_action_btn(
                        "design-comments-mark-sent-done",
                        &icons::CHECK,
                        "Mark them done",
                        false,
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            st.resolve_design_comments_batch(
                                conv_id,
                                art_id_mark.clone(),
                                still_open.clone(),
                            );
                        },
                    )),
            );
        }
    }

    // Add Comment Form (steer access only)
    if can_edit {
        let art_id_add = art.id.clone();
        let sel_input = TextInput::new(&s.design.comment_selector_edit)
            .label("CSS target selector")
            .placeholder("CSS target selector (optional, e.g. button.cta or body)")
            .width(None)
            .on_edit(|st: &mut DesktopState| &mut st.design.comment_selector_edit)
            .build(k);

        let body_input = TextArea::new(&s.design.comment_text_edit)
            .label("Comment text")
            .placeholder("Describe what to change on this design…")
            .width(None)
            .max_height(96.0)
            .on_edit(|st: &mut DesktopState| &mut st.design.comment_text_edit)
            .build(k);

        let add_form = col()
            .key("design-add-comment-form")
            .w_full()
            .min_w(0.0)
            .padding(10.0)
            .gap(7.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.hair)
            .child(
                text(format!("New comment on v{ver}"))
                    .font(k.ty.small_medium)
                    .color(t.text),
            )
            .child(sel_input)
            .child(body_input)
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .justify_end()
                    .child(small_action_btn(
                        "design-add-comment-submit",
                        &icons::PLUS,
                        "Add comment",
                        true,
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            let body = st.design.comment_text_edit.text.trim().to_string();
                            if body.is_empty() {
                                st.app
                                    .push_notice("warning", "Write a comment before adding.");
                                return;
                            }
                            let sel = st.design.comment_selector_edit.text.trim().to_string();
                            let selector = (!sel.is_empty()).then_some(sel);
                            st.design.comment_text_edit.clear();
                            st.design.comment_selector_edit.clear();
                            st.send_command(BackendCommand::AddDesignComment {
                                conv_id,
                                artifact_id: art_id_add.clone(),
                                version: ver,
                                text: body,
                                selector,
                            });
                        },
                    )),
            );
        inner = inner.child(add_form);
    } else {
        inner = inner.child(
            text("Read-only. Only people who can steer can add comments.")
                .key("design-comments-readonly")
                .font(k.ty.small)
                .color(t.muted)
                .w_full()
                .flow(),
        );
    }

    // Open comments list
    if open.is_empty() && resolved.is_empty() {
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(24.0)
                .center()
                .gap(4.0)
                .child(
                    text("No comments yet")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text("Leave feedback above, then send all open comments to Pi in one click.")
                        .font(k.ty.small)
                        .color(t.muted)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                ),
        );
    } else {
        for c in &open {
            inner = inner.child(render_comment_card(
                conv_id, &art.id, c, false, can_edit, k, t,
            ));
        }

        if !resolved.is_empty() {
            inner = inner.child(
                text(format!("Resolved ({})", resolved.len()))
                    .font(k.ty.small_medium)
                    .color(t.faint),
            );
            for c in &resolved {
                inner = inner.child(render_comment_card(
                    conv_id, &art.id, c, true, can_edit, k, t,
                ));
            }
        }
    }

    col()
        .key("design-comments-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(inner)
        .pocket_scroll_bar(k)
}

fn render_comment_card(
    conv_id: ConversationId,
    art_id: &str,
    comment: &DesignComment,
    is_resolved: bool,
    can_edit: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let art_toggle = art_id.to_string();
    let cid_toggle = comment.id.clone();
    let art_del = art_id.to_string();
    let cid_del = comment.id.clone();

    let author = if comment.by_name.trim().is_empty() {
        "Reviewer"
    } else {
        comment.by_name.trim()
    };

    let mut head = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(
            text(author)
                .font(k.ty.small_medium)
                .color(t.text)
                .truncate()
                .fluid()
                .max_w(160.0),
        )
        .child(pill_badge(
            format!("v{}", comment.version.max(1)),
            t.muted,
            t.well,
            t.hair,
            k,
            t,
        ));

    if !comment.target.selector.trim().is_empty() {
        head = head.child(
            pill_badge(
                comment.target.selector.trim(),
                t.link,
                t.well,
                t.link.alpha(0.35),
                k,
                t,
            )
            .max_w(180.0),
        );
    }

    head = head.child(el().grow(1.0));
    if can_edit {
        head = head.child(
            row()
                .min_w(0.0)
                .gap(4.0)
                .flex_wrap()
                .items_center()
                .child(small_action_btn(
                    format!("design-comment-toggle-{}", comment.id),
                    &icons::CHECK,
                    if is_resolved { "Reopen" } else { "Resolve" },
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::ToggleDesignComment {
                            conv_id,
                            artifact_id: art_toggle.clone(),
                            comment_id: cid_toggle.clone(),
                            resolved: !is_resolved,
                        });
                    },
                ))
                .child(sheet_button(
                    el().key(format!("design-comment-del-{}", comment.id))
                        .size(26.0, 26.0)
                        .center()
                        .radius(t.r_control)
                        .fill(Color::TRANSPARENT)
                        .hover_fill(t.err_soft)
                        .help("Delete comment")
                        .child(icons::svg(&icons::TRASH, 13.0, t.muted).a11y_hidden()),
                    "Delete comment",
                    false,
                    k,
                    move |st: &mut DesktopState| {
                        st.send_command(BackendCommand::DeleteDesignComment {
                            conv_id,
                            artifact_id: art_del.clone(),
                            comment_id: cid_del.clone(),
                        });
                    },
                )),
        );
    }

    col()
        .key(format!("design-comment-{}", comment.id))
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(6.0)
        .radius(t.r_card)
        .fill(if is_resolved { t.well } else { t.card })
        .border(1.0, t.hair)
        .child(head)
        .child(
            text(&comment.text)
                .font(k.ty.small)
                .color(if is_resolved { t.muted } else { t.body })
                .w_full()
                .flow(),
        )
}
