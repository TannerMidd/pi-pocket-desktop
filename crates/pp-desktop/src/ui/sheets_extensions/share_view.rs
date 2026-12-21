//! Share drop-in to gallery sub-view (P-233, mirrors `web/sheets/gallery-share.js`).

use pp_protocol::types::GalleryShareDraft;
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::worker::BackendCommand;

use super::gallery_state::{
    build_share_entry_json, build_share_pr_url, format_bytes, normalize_share_fields,
    share_blocked_reason, validate_share_fields,
};
use super::widgets::{secondary_button, secondary_icon_button, wrapped_text};

/// Renders the Share drop-in sub-view inside the Extensions modal body.
pub(super) fn render_share_view(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let file = s.gallery_ui.share_open.as_deref().unwrap_or("extension.ts");

    let file_reload = file.to_string();
    let back_btn =
        secondary_icon_button("gal-share-back", &icons::BACK, 13.5, "Back", k, t, |st| {
            st.gallery_ui.close_share();
        });
    let reload_btn = secondary_icon_button(
        "gal-share-reload",
        &icons::RELOAD,
        13.0,
        "Recheck",
        k,
        t,
        move |st| {
            st.gallery_ui.share_loading = true;
            st.gallery_ui.share_error = None;
            st.send_command(BackendCommand::LoadGalleryShare {
                file: file_reload.clone(),
            });
        },
    );

    let top_bar = row()
        .key("gal-share-topbar")
        .w_full()
        .px(28.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(back_btn)
        .child(
            text(format!("Share {file}"))
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate()
                .grow(1.0),
        )
        .child(reload_btn);

    let mut content = col()
        .key("gal-share-content")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(24.0)
        .gap(16.0);

    if let Some(err) = s
        .gallery_ui
        .share_error
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        let retry_file = file.to_string();
        content = content.child(
            col()
                .key("gal-share-error")
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(8.0)
                .radius(k.ext::<pp_design::DesignTokens>().radius.card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    text("Could not check drop-in")
                        .font(k.ty.small_medium)
                        .color(t.err),
                )
                .child(wrapped_text(err, k.ty.small, t.err))
                .child(row().items_center().child(secondary_button(
                    "gal-share-retry",
                    "Try again",
                    k,
                    t,
                    move |st| {
                        st.gallery_ui.share_loading = true;
                        st.gallery_ui.share_error = None;
                        st.send_command(BackendCommand::LoadGalleryShare {
                            file: retry_file.clone(),
                        });
                    },
                ))),
        );
    } else if s.gallery_ui.share_loading && s.gallery_ui.share_data.is_none() {
        content = content.child(
            col()
                .key("gal-share-loading")
                .w_full()
                .py(48.0)
                .center()
                .child(text("Checking it…").font(k.ty.ui_medium).color(t.muted)),
        );
    } else if let Some(draft) = s.gallery_ui.share_data.as_ref() {
        content = render_share_form(content, s, draft, k, t);
    }

    col()
        .key("gal-share-view")
        .w_full()
        .h(700.0)
        .shrink()
        .min_h(0.0)
        .child(top_bar)
        .child(
            col()
                .key("gal-share-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .pocket_scroll_bar(k),
        )
}

fn render_share_form(
    mut content: El,
    s: &DesktopState,
    draft: &GalleryShareDraft,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let default_author_name = draft
        .entry
        .get("author")
        .and_then(|a| a.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("");

    let typed = normalize_share_fields(
        &s.gallery_ui.share_repo.text,
        &s.gallery_ui.share_commit.text,
        &s.gallery_ui.share_path.text,
        &s.gallery_ui.share_tags.text,
        &s.gallery_ui.share_github.text,
        &s.gallery_ui.share_author_name.text,
        default_author_name,
        s.gallery_ui.share_name_touched,
    );
    let problems = validate_share_fields(&typed);
    let entry_json = build_share_entry_json(draft, &typed);
    let blocked = share_blocked_reason(draft, &problems);
    let (pr_url, fell_back_to_bare) =
        build_share_pr_url(draft.new_entry_page.as_deref(), &entry_json);

    content = content.child(wrapped_text(
        "Submit via a GitHub pull request. Pi Pocket makes no GitHub API calls.",
        k.ty.small,
        t.muted,
    ));

    // Self-check status card
    if !draft.problems.is_empty() {
        let mut warn_box = col()
            .key("gal-share-problems")
            .w_full()
            .min_w(0.0)
            .padding(11.0)
            .gap(5.0)
            .radius(k.ext::<pp_design::DesignTokens>().radius.card)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.5))
            .child(
                text("Fix these first:")
                    .font(k.ty.small_medium)
                    .color(t.warn),
            );
        for item in &draft.problems {
            warn_box = warn_box.child(wrapped_text(format!("• {item}"), k.ty.small, t.text));
        }
        content = content.child(warn_box);
    } else {
        content = content.child(
            row()
                .key("gal-share-ok")
                .w_full()
                .gap(6.0)
                .items_center()
                .child(icons::svg(&icons::CHECK, 13.5, t.ok))
                .child(
                    text("It stands on its own.")
                        .font(k.ty.small_medium)
                        .color(t.ok),
                ),
        );
    }

    if !draft.notes.is_empty() {
        let mut notes_col = col().key("gal-share-notes").w_full().min_w(0.0).gap(3.0);
        for note in &draft.notes {
            notes_col = notes_col.child(wrapped_text(format!("• {note}"), k.ty.small, t.muted));
        }
        content = content.child(notes_col);
    }

    // Step 1: Files to commit
    let files_arr = draft
        .entry
        .get("files")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut step1 = col()
        .key("gal-share-step1")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            text("1. Put its files on GitHub")
                .font(k.ty.ui_medium)
                .color(t.text),
        )
        .child(wrapped_text(
            "Commit these files to a public GitHub repo (root or one subfolder) with the same names:",
            k.ty.small,
            t.muted,
        ));
    if files_arr.is_empty() {
        step1 = step1.child(wrapped_text(
            "No files detected for this drop-in.",
            k.ty.small,
            t.faint,
        ));
    } else {
        let mut list = col()
            .w_full()
            .min_w(0.0)
            .padding(8.0)
            .gap(4.0)
            .radius(t.r_row)
            .fill(t.well)
            .border(1.0, t.hair);
        for file in files_arr {
            let fname = file.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let size = file.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            list = list.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .child(text(fname).font(k.ty.mono).color(t.text).truncate())
                    .child(text(format_bytes(size)).font(k.ty.small).color(t.muted)),
            );
        }
        step1 = step1.child(list);
    }
    content = content.child(step1);

    // Step 2: Author & GitHub coordinates
    let step2 = col()
        .key("gal-share-step2")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(10.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            text("2. Say where they are")
                .font(k.ty.ui_medium)
                .color(t.text),
        )
        .child(share_input_field(
            "gal-share-repo",
            "Repository",
            "owner/name",
            None,
            &s.gallery_ui.share_repo,
            problems.repo,
            k,
            t,
            |st| &mut st.gallery_ui.share_repo,
        ))
        .child(share_input_field(
            "gal-share-commit",
            "Commit",
            "40 letters and digits",
            Some("Full 40-char SHA (git rev-parse HEAD)."),
            &s.gallery_ui.share_commit,
            problems.commit,
            k,
            t,
            |st| &mut st.gallery_ui.share_commit,
        ))
        .child(share_input_field(
            "gal-share-path",
            "Folder (optional)",
            "extension",
            Some("Leave blank if files are in the repo root."),
            &s.gallery_ui.share_path,
            problems.path,
            k,
            t,
            |st| &mut st.gallery_ui.share_path,
        ))
        .child(share_input_field(
            "gal-share-tags",
            "Tags",
            "usage, limits",
            None,
            &s.gallery_ui.share_tags,
            problems.tags,
            k,
            t,
            |st| &mut st.gallery_ui.share_tags,
        ))
        .child(share_input_field(
            "gal-share-author",
            "Your name",
            "Your name",
            None,
            &s.gallery_ui.share_author_name,
            problems.name,
            k,
            t,
            |st| {
                st.gallery_ui.share_name_touched = true;
                &mut st.gallery_ui.share_author_name
            },
        ))
        .child(share_input_field(
            "gal-share-github",
            "Your GitHub name (optional)",
            "octocat",
            None,
            &s.gallery_ui.share_github,
            problems.github,
            k,
            t,
            |st| &mut st.gallery_ui.share_github,
        ));
    content = content.child(step2);

    // Step 3: Entry JSON + Copy
    let copy_json = entry_json.clone();
    let copy_visual = row()
        .key("gal-share-copy")
        .min_w(24.0)
        .min_h(24.0)
        .px(10.0)
        .py(5.0)
        .gap(5.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .child(icons::svg(&icons::COPY, 12.5, t.muted).a11y_hidden())
        .child(text("Copy").font(k.ty.small_medium).color(t.text));
    let copy_btn =
        headless::Button::new(kit_focus_ring(copy_visual.cursor(Cursor::Pointer).hit(), k))
            .label("Copy entry JSON")
            .press_on_return(true)
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                tx.copy(copy_json.clone());
                st.app.push_notice("info", "Entry copied.");
            })
            .build();

    let step3 = col()
        .key("gal-share-step3")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    text(format!("3. Its entry, entries/{}.json", draft.name))
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate()
                        .grow(1.0),
                )
                .child(copy_btn),
        )
        .child(
            col()
                .key("gal-share-json-scroll")
                .w_full()
                .min_w(0.0)
                .max_h(220.0)
                .padding(10.0)
                .radius(t.r_row)
                .fill(t.desk)
                .border(1.0, t.hair)
                .scroll(ScrollSpec::default())
                .child(
                    el().w_full()
                        .min_w(0.0)
                        .child(text(entry_json).font(k.ty.mono).color(t.body).wrap()),
                )
                .pocket_scroll_bar(k),
        );
    content = content.child(step3);

    // Bottom action bar: Open a pull request + How to submit
    let mut actions = row()
        .key("gal-share-actions")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap();

    if let Some(url) = pr_url.clone() {
        let can_open = blocked.is_none();
        let pr_visual = row()
            .key("gal-share-open-pr")
            .min_w(24.0)
            .min_h(26.0)
            .px(12.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .child(
                text("Open a pull request")
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            )
            .child(icons::svg(&icons::EXTERNAL, 13.0, t.brand_fill_ink).a11y_hidden());
        let pr_btn = if can_open {
            headless::Button::new(kit_focus_ring(pr_visual.cursor(Cursor::Pointer).hit(), k))
                .label("Open a pull request")
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    open_safe_external(st, tx, &url);
                })
                .build()
        } else {
            headless::Button::new(k.disabled_dim(pr_visual, true))
                .label("Open a pull request")
                .disabled(true)
                .build()
        };
        actions = actions.child(pr_btn);
    }

    if let Some(guide_url) = draft
        .contributing_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        let guide_url = guide_url.to_string();
        let guide_visual = row()
            .key("gal-share-guide")
            .min_w(24.0)
            .min_h(26.0)
            .px(11.0)
            .py(6.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("How to submit").font(k.ty.small_medium).color(t.text))
            .child(icons::svg(&icons::EXTERNAL, 12.5, t.muted).a11y_hidden());
        let guide_btn = headless::Button::new(kit_focus_ring(
            guide_visual.cursor(Cursor::Pointer).hit(),
            k,
        ))
        .label("How to submit")
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            open_safe_external(st, tx, &guide_url);
        })
        .build();
        actions = actions.child(guide_btn);
    }

    content = content.child(actions);

    if let Some(reason) = blocked
        && pr_url.is_some()
    {
        content = content
            .child(wrapped_text(reason, k.ty.small, t.muted).key("gal-share-blocked-reason"));
    } else if blocked.is_none() && fell_back_to_bare {
        content = content.child(wrapped_text(
            "Its entry is too long for the link: copy it, and paste it on GitHub's page.",
            k.ty.small,
            t.muted,
        ));
    }

    if draft
        .repo_url
        .as_deref()
        .is_none_or(|u| u.trim().is_empty())
    {
        content = content.child(wrapped_text(
            "This index does not say where to submit: ask whoever keeps it.",
            k.ty.small,
            t.muted,
        ));
    }

    content
}

#[allow(clippy::too_many_arguments)]
fn share_input_field(
    key: &'static str,
    label: &'static str,
    placeholder: &'static str,
    hint: Option<&'static str>,
    edit: &rune::TextEdit,
    problem: Option<&'static str>,
    k: &Kit,
    t: &PocketTokens,
    on_edit: impl Fn(&mut DesktopState) -> &mut rune::TextEdit + 'static,
) -> El {
    let mut field = col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(text(label).font(k.ty.small_medium).color(t.text))
        .child(
            col().w_full().min_w(0.0).child(
                TextInput::new(edit)
                    .placeholder(placeholder)
                    .width(None)
                    .on_edit(on_edit)
                    .build(k),
            ),
        );

    if let Some(msg) = problem
        && !edit.text.is_empty()
    {
        field = field.child(wrapped_text(msg, k.ty.small, t.warn));
    } else if let Some(h) = hint {
        field = field.child(wrapped_text(h, k.ty.small, t.muted));
    }

    field
}

fn open_safe_external(st: &mut DesktopState, tx: &mut Tx, raw_url: &str) {
    let Some(parsed) = crate::links::safe_web_url(raw_url) else {
        st.app
            .push_notice("error", "Could not open link: unsupported URL.");
        return;
    };
    if let Err(err) = tx.open_url(parsed.as_str()) {
        st.app
            .push_notice("error", format!("Could not open link: {err}"));
    }
}
